//! A repository's snapshots (`src/pages/SnapshotsPage.tsx`), in the platform's table: rows are
//! selected as it selects them, one or several, and commands act on the selection.

use std::collections::HashMap;

use mitsuami::core::services::MenuEntries;
use mitsuami::prelude::*;
use resty_core::types::{IndexStartOutcome, Repository, Snapshot, SnapshotStats, TaskKind, TaskPhase, is_remote};

use super::repositories::{Check, check_dialog};
use super::restore::{Restore, What, restore_dialog};
use crate::host::Event;
use crate::logic::format;
use crate::logic::repo::{APPEND_ONLY_TITLE, READ_ONLY_TITLE};
use crate::state::backend::{Loaded, call, listen, load, run};
use crate::state::nav::{Nav, Route};
use crate::ui::{
    RepoPicker, attempt, banner, caption, detail, dialog, dialog_buttons, empty_state, error_text, icons, labeled,
    list_page, one_line, outcome, repo_badges, row_key, selected_items, spinner, waiting,
};

#[derive(Clone, Copy, PartialEq)]
enum By {
    Date,
    Host,
    Size,
}

#[derive(Clone, Copy)]
struct Page {
    nav: Nav,
    repo_id: Signal<String>,
    repos: Loaded<Vec<Repository>>,
    snapshots: Signal<Vec<Snapshot>>,
    index: Signal<HashMap<String, String>>,
    selected: Signal<Vec<String>>,
    error: Signal<String>,
    /// Reading the list from the repository, rather than from what's cached.
    refreshing: Signal<bool>,
    deleting: Signal<Option<Vec<Snapshot>>>,
    copying: Signal<Option<Vec<Snapshot>>>,
    tagging: Signal<Option<Snapshot>>,
    restoring: Signal<Option<Restore>>,
    comparing: Signal<Option<Snapshot>>,
    measuring: Signal<Option<Snapshot>>,
    checking: Signal<Option<Check>>,
}

impl Page {
    fn id(&self) -> String {
        self.repo_id.get_untracked()
    }

    fn repo(&self) -> Option<Repository> {
        let id = self.repo_id.get();
        self.repos.get().into_iter().find(|r| r.id == id)
    }

    /// Why existing snapshots can't be deleted or tagged here.
    fn cant_modify(&self) -> Option<&'static str> {
        let repo = self.repo()?;
        if repo.read_only { Some(READ_ONLY_TITLE) } else { repo.append_only.then_some(APPEND_ONLY_TITLE) }
    }

    fn can_copy(&self) -> bool {
        let id = self.repo_id.get();
        self.repos.get().iter().any(|r| r.id != id && !r.read_only)
    }

    fn take(&self, snapshots: Vec<Snapshot>) {
        self.snapshots.set(snapshots);
    }

    /// Shows what's cached, then what the repository has, unless it's remote and those are only
    /// read when asked.
    fn open(self) {
        spawn_local(async move {
            let id = self.id();
            let cached = {
                let id = id.clone();
                run(|c| async move { c.list_snapshots(id).await }).await
            };
            if let Ok(cached) = cached {
                self.take(cached);
            }
            self.read_index();
            let reads_itself = {
                let id = id.clone();
                call(move |c| {
                    let remote = c.list_repos()?.iter().any(|r| r.id == id && is_remote(&r.path));
                    Ok(!remote || c.get_remote_auto_refresh()?)
                })
            };
            if reads_itself.await.unwrap_or(false) {
                // In the background: what's cached stays, with no error over it.
                let _ = self.read().await;
            }
            self.refreshing.set(false);
        });
    }

    async fn read(self) -> Result<(), String> {
        let id = self.id();
        self.refreshing.set(true);
        let read = run(|c| async move { c.refresh_snapshots(id).await }).await;
        self.refreshing.set(false);
        self.take(read?);
        Ok(())
    }

    fn refresh(self) {
        attempt(self.error, self.read());
    }

    fn read_index(self) {
        spawn_local(async move {
            let id = self.id();
            if let Ok(status) = call(move |c| c.get_snapshot_index_status(id)).await {
                self.index.set(status);
            }
        });
    }

    fn start_index(self, snapshot: Snapshot) {
        attempt(self.error, async move {
            let (repo, id) = (self.id(), snapshot.id.clone());
            let outcome = run(|c| async move { c.index_snapshot(repo, id).await }).await?;
            self.read_index();
            match outcome {
                // It's in the Activity panel from here.
                IndexStartOutcome::Started | IndexStartOutcome::AlreadyIndexed | IndexStartOutcome::AlreadyRunning => Ok(()),
                IndexStartOutcome::NotListed => Err(format!(
                    "Snapshot {} is no longer in this repository. Refresh the snapshot list.",
                    snapshot.short_id
                )),
            }
        });
    }

    fn clear_index(self, id: String) {
        attempt(self.error, async move {
            let repo = self.id();
            let cleared = call(move |c| c.clear_snapshot_index(repo, id)).await;
            self.read_index();
            cleared
        });
    }

    fn browse(&self, snapshot: &Snapshot) {
        self.nav.go(Route::Browse { repo_id: self.id(), snapshot_id: snapshot.id.clone(), folder: None });
    }

    fn unlock(self) {
        spawn_local(async move {
            let asked = Alert::new("Unlock Repository")
                .message(
                    "Removes locks restic considers stale: older than 30 minutes, or left by a process on this computer \
                     that no longer exists. Locks held by running operations are not removed.",
                )
                .button("Unlock")
                .button("Cancel");
            if alert(asked).await == 0 {
                let id = self.id();
                attempt(self.error, run(|c| async move { c.unlock_repo(id).await }));
            }
        });
    }
}

pub fn page(repo_id: String) -> impl View {
    let page = Page {
        nav: use_store(),
        repo_id: signal(repo_id),
        repos: load(|c| c.list_repos()),
        snapshots: signal(Vec::new()),
        index: signal(HashMap::new()),
        selected: signal(Vec::new()),
        error: signal(String::new()),
        refreshing: signal(true),
        deleting: signal(None),
        copying: signal(None),
        tagging: signal(None),
        restoring: signal(None),
        comparing: signal(None),
        measuring: signal(None),
        checking: signal(None),
    };
    page.open();
    listen(move |event| match event {
        Event::Task(ev) if ev.kind == TaskKind::Index && matches!(ev.phase, TaskPhase::Finished | TaskPhase::Failed) => page.read_index(),
        // A backup, or another computer's, seen in the background.
        Event::SnapshotsRefreshed(id) if *id == page.id() => spawn_ignored(async move {
            let id = page.id();
            if let Ok(snapshots) = run(|c| async move { c.list_snapshots(id).await }).await {
                page.take(snapshots);
            }
        }),
        _ => {}
    });
    let (query, sort) = (signal(String::new()), signal(Sort::descending(By::Date)));
    let shown = computed(move || shown(page.snapshots.get(), &query.get(), sort.get()));
    let chosen = move || selected_items(page.snapshots.get(), &page.selected.get());
    let chosen_now = move || untrack(chosen);
    let some = move || !page.selected.with(Vec::is_empty);
    let deletable = move || some() && page.cant_modify().is_none();
    let actions = (
        Show::new(page.refreshing, || spinner("Updating")),
        SearchInput::new().placeholder("Filter snapshots…").a11y_label("Filter snapshots").value(query).on_search(move |q| query.set(q)).width(200),
        Button::new("Refresh").enabled(move || !page.refreshing.get()).on_click(move || page.refresh()),
        MenuButton::new("Repository").menu((
            MenuItem::new("Check").on_select(move || page.checking.set(untrack(|| page.repo()).map(Check::start))),
            MenuItem::new("Unlock…").enabled(move || page.repo().is_some_and(|r| !r.read_only)).on_select(move || page.unlock()),
            MenuItem::new("Search Files…").on_select(move || page.nav.go(Route::RepoSearch { repo_id: page.id(), query: String::new() })),
        )),
        Button::new("Copy…").enabled(move || some() && page.can_copy()).on_click(move || page.copying.set(Some(chosen_now()))),
        Button::new("Delete…")
            .enabled(deletable)
            .tooltip(move || page.cant_modify().unwrap_or_default().to_owned())
            .on_click(move || page.deleting.set(Some(chosen_now()))),
    );
    let name = move || page.repo().map(|r| r.name).unwrap_or_default();
    let count = move || {
        let (all, picked) = (page.snapshots.with(Vec::len) as u64, page.selected.with(Vec::len));
        let all = format::plural(all, "snapshot");
        if picked > 1 { format!("{all} · {picked} selected") } else { all }
    };
    let manual_only = move || page.repo().is_some_and(|r| is_remote(&r.path));
    let auto_refresh = load(|c| c.get_remote_auto_refresh());
    let empty = move || shown.with(Vec::is_empty) && !page.refreshing.get();
    list_page(
        "Snapshots",
        move || format!("{} · {}", name(), count()),
        actions,
        (
            For::new(move || page.repo().into_iter().collect::<Vec<_>>(), row_key, |repo| {
                Row::new().gap(Spacing::Sm).children(repo_badges(&repo))
            }),
            Show::new(move || manual_only() && auto_refresh.is_ready() && !auto_refresh.get(), || {
                banner(
                    icons::warning(),
                    Color::Warning,
                    "Remote repositories don't auto-refresh — click Refresh to load the latest snapshots, or enable \
                     auto-refresh in Settings.",
                    (),
                )
            }),
            error_text(page.error),
            Show::new(empty, move || {
                if untrack(|| page.snapshots.with(Vec::is_empty)) {
                    empty_state("No snapshots", "Run a backup to create the first snapshot.", ())
                } else {
                    empty_state("No matching snapshots", "No snapshots match your filter.", ())
                }
            }),
            table(page, shown, sort).hidden(empty),
            delete_dialog(page),
            copy_dialog(page),
            tag_dialog(page),
            compare_dialog(page),
            stats_dialog(page),
            restore_dialog(page.restoring),
            check_dialog(page.checking),
        ),
    )
}

/// Runs `task` in this scope.
fn spawn_ignored(task: impl Future<Output = ()> + 'static) {
    spawn_local(task);
}

/// The snapshots to list: those with the query in their id, host, tags or paths, in order.
fn shown(mut snapshots: Vec<Snapshot>, query: &str, sort: Sort<By>) -> Vec<Snapshot> {
    let query = query.trim().to_lowercase();
    let has = |text: &String| text.to_lowercase().contains(&query);
    snapshots.retain(|s| {
        query.is_empty() || has(&s.short_id) || has(&s.hostname) || s.tags.iter().flatten().any(has) || s.paths.iter().any(has)
    });
    match sort.by {
        By::Date => snapshots.sort_by_cached_key(|s| format::parse_time(&s.time)),
        By::Host => snapshots.sort_by_cached_key(|s| s.hostname.to_lowercase()),
        By::Size => snapshots.sort_by_key(|s| s.size),
    }
    if sort.order == SortOrder::Descending {
        snapshots.reverse();
    }
    snapshots
}

fn table(page: Page, shown: Computed<Vec<Snapshot>>, sort: Signal<Sort<By>>) -> Table<Snapshot, String> {
    let cell = move |snapshot: &Snapshot, text: Text| Row::new().align(Align::Center).context_menu(menu(page, snapshot)).child(text);
    Table::new(shown, row_key)
        .column(TableColumn::new("ID", move |s: Snapshot| cell(&s, Text::new(s.short_id.clone()).text_style(TextStyle::Monospace))).width(96))
        .column(TableColumn::new("Date", move |s: Snapshot| cell(&s, Text::new(format::date_of(&s.time)).max_lines(1))).width(180).sort_key(By::Date))
        .column(TableColumn::new("Host", move |s: Snapshot| cell(&s, one_line(s.hostname.clone()))).width(110).sort_key(By::Host))
        .column(
            TableColumn::new("Size", move |s: Snapshot| {
                let why = "Bytes restic processed when this snapshot was created. Snapshot Stats reports restore size, which can differ.";
                cell(&s, Text::new(format::size(s.size)).max_lines(1).tooltip(why))
            })
            .width(80)
            .sort_key(By::Size),
        )
        .column(
            TableColumn::new("Paths", move |s: Snapshot| {
                let text = match s.paths.as_slice() {
                    [path] => path.clone(),
                    paths => format::plural(paths.len() as u64, "path"),
                };
                cell(&s, Text::new(text).max_lines(1).truncation(Truncation::Middle).tooltip(format::capped_lines(&s.paths, 5)).shrink(1.0).min_width(0))
            })
            .expand(),
        )
        .column(TableColumn::new("Tags", move |s: Snapshot| cell(&s, one_line(s.tags.clone().unwrap_or_default().join(", ")))).width(120))
        .sort(sort)
        .selected(page.selected)
        .selection_mode(SelectionMode::Multiple)
        .on_activate(move |key| {
            if let Some(snapshot) = shown.get_untracked().iter().find(|s| row_key(*s) == key) {
                page.browse(snapshot);
            }
        })
        .on_key(Key::Delete, move || {
            let chosen = untrack(|| selected_items(page.snapshots.get(), &page.selected.get()));
            if !chosen.is_empty() && untrack(|| page.cant_modify().is_none()) {
                page.deleting.set(Some(chosen));
            }
        })
        .a11y_label("Snapshots")
        .estimated_row_height(32)
        .grow(1.0)
        .basis(0)
}

/// A snapshot's menu. Copy and Delete take the whole selection when it's in it.
fn menu(page: Page, snapshot: &Snapshot) -> impl MenuEntries + 'static {
    let with = |act: fn(Page, Snapshot)| {
        let snapshot = snapshot.clone();
        move || act(page, snapshot.clone())
    };
    fn targets(page: Page, snapshot: Snapshot) -> Vec<Snapshot> {
        let chosen = untrack(|| selected_items(page.snapshots.get(), &page.selected.get()));
        if chosen.iter().any(|s| s.id == snapshot.id) { chosen } else { vec![snapshot] }
    }
    let modifiable = move || page.cant_modify().is_none();
    let (status_id, id) = (snapshot.id.clone(), snapshot.id.clone());
    let status = computed(move || page.index.with(|i| i.get(&status_id).cloned()).unwrap_or_default());
    let tags = snapshot.tags.clone().unwrap_or_default();
    let untag: Vec<MenuItem> = tags
        .into_iter()
        .map(|tag| {
            let (title, id) = (tag.clone(), snapshot.id.clone());
            MenuItem::new(title).on_select(move || change_tags(page, id.clone(), vec![], vec![tag.clone()]))
        })
        .collect();
    (
        MenuItem::new("Browse Files").on_select(with(|p, s| p.browse(&s))),
        MenuItem::new("Search Files…").on_select(with(|p, s| {
            p.nav.go(Route::Search { repo_id: p.id(), snapshot: s, query: String::new() });
        })),
        MenuItem::new("Restore…").on_select(with(|p, s| {
            p.restoring.set(Some(Restore { repo_id: p.id(), snapshot_id: s.id, what: What::Everything }));
        })),
        MenuItem::new("Copy to Repository…").enabled(move || page.can_copy()).on_select(with(|p, s| p.copying.set(Some(targets(p, s))))),
        MenuItem::new("Add Tag…").enabled(modifiable).on_select(with(|p, s| p.tagging.set(Some(s)))),
        (!untag.is_empty()).then(|| Menu::new("Remove Tag").visible(modifiable).children(untag)),
        MenuItem::new("Compare with…").enabled(move || page.snapshots.with(|s| s.len() > 1)).on_select(with(|p, s| p.comparing.set(Some(s)))),
        MenuSeparator,
        (
            MenuItem::new("Index Snapshot")
                .visible(move || status.get() != "complete")
                .enabled(move || status.get() != "in_progress")
                .on_select(with(|p, s| p.start_index(s))),
            MenuItem::new("Remove Index").visible(move || status.get() == "complete").on_select(move || page.clear_index(id.clone())),
            MenuItem::new("Snapshot Stats").on_select(with(|p, s| p.measuring.set(Some(s)))),
        ),
        MenuSeparator,
        MenuItem::new("Delete…").enabled(modifiable).on_select(with(|p, s| p.deleting.set(Some(targets(p, s))))),
    )
}

/// restic writes a tagged snapshot anew, under another id, so the list is read again.
fn change_tags(page: Page, id: String, add: Vec<String>, remove: Vec<String>) {
    attempt(page.error, async move {
        let repo = page.id();
        run(|c| async move { c.tag_snapshot(repo, id, add, remove).await }).await?;
        page.read().await
    });
}

fn delete_dialog(page: Page) -> impl View {
    let busy = signal(false);
    dialog(|_: &Vec<Snapshot>| "Delete Snapshots".into(), page.deleting, move || busy.get_untracked(), move |snapshots| {
        // As the repository prefers; the user can still say otherwise here.
        let prune = signal(!untrack(|| page.repo()).is_some_and(|r| r.defer_prune));
        let error = signal(String::new());
        let ids: Vec<String> = snapshots.iter().map(|s| s.id.clone()).collect();
        let delete = move || {
            let (repo, ids, prune) = (page.id(), ids.clone(), prune.get_untracked());
            busy.set(true);
            error.set(String::new());
            spawn_local(async move {
                // One restic call: it checks every id before removing any.
                let result = run(|c| async move { c.delete_snapshot(repo, ids, prune).await }).await;
                busy.set(false);
                match result {
                    Ok(()) => {
                        page.selected.set(Vec::new());
                        let _ = page.read().await;
                        page.deleting.set(None);
                    }
                    Err(e) => error.set(e),
                }
            });
        };
        let what = match snapshots.as_slice() {
            [one] => format!("Delete snapshot {} of {}? This cannot be undone.", one.short_id, format::date_of(&one.time)),
            many => format!("Delete {} snapshots? This cannot be undone.", many.len()),
        };
        // The filter can hide some of what's selected, so they're all named.
        let names: Vec<String> = snapshots.iter().map(|s| format!("{}  {}", s.short_id, format::date_of(&s.time))).collect();
        (
            Text::new(what),
            (names.len() > 1).then(|| caption(format::capped_lines(&names, 10)).text_style(TextStyle::Monospace)),
            Checkbox::new("Also run restic prune after forgetting").bind(prune).enabled(move || !busy.get()),
            error_text(error),
            Show::new(busy, || (Text::new("Deleting…"), Progress::new("Deleting"))),
            dialog_buttons((
                Button::new("Cancel").role(ButtonRole::Cancel).enabled(move || !busy.get()).on_click(move || page.deleting.set(None)),
                Button::new("Delete").role(ButtonRole::Destructive).enabled(move || !busy.get()).on_click(delete),
            )),
        )
    })
}

/// Copies snapshots one after another, until the last or a Stop.
fn copy_dialog(page: Page) -> impl View {
    let busy = signal(false);
    dialog(|_: &Vec<Snapshot>| "Copy Snapshots".into(), page.copying, move || busy.get_untracked(), move |snapshots| {
        let Some(source) = untrack(|| page.repo()) else { return Slot::default() };
        let (chosen, error) = (signal(String::new()), signal(String::new()));
        let (copied, done, stopped) = (signal(0usize), signal(false), signal(false));
        let total = snapshots.len();
        let ids: Vec<String> = snapshots.into_iter().map(|s| s.id).collect();
        let copy = move || {
            let (from, to, ids) = (page.id(), chosen.get_untracked(), ids.clone());
            batch(|| {
                busy.set(true);
                stopped.set(false);
                copied.set(0);
                error.set(String::new());
            });
            spawn_local(async move {
                let mut result = Ok(());
                for id in ids {
                    if stopped.get_untracked() {
                        break;
                    }
                    let (from, to) = (from.clone(), to.clone());
                    result = run(|c| async move { c.copy_snapshot(from, to, id).await }).await;
                    if result.is_err() {
                        break;
                    }
                    copied.update(|n| *n += 1);
                }
                busy.set(false);
                match result {
                    Err(e) if !e.contains("cancelled") => error.set(e),
                    Ok(()) if copied.get_untracked() == total => done.set(true),
                    _ => error.set(format!(
                        "Stopped after {} of {total}. Any partially transferred data will remain as unreferenced blobs until \
                         you run restic prune on the destination. You may also need to unlock that repository.",
                        copied.get_untracked()
                    )),
                }
            });
        };
        let stop = move || {
            stopped.set(true);
            spawn_local(async {
                let _ = run(|c| async move { c.cancel_copy().await }).await;
            });
        };
        let what = format::plural(total as u64, "snapshot");
        let repos = page.repos.get_untracked();
        let close = move || page.copying.set(None);
        let asked = what.clone();
        Slot::new(
            Show::new(done, move || {
                (
                    outcome(true, "Copy complete"),
                    Text::new(format!("Copied {what}.")),
                    dialog_buttons(Button::new("Close").role(ButtonRole::Cancel).on_click(close)),
                )
            })
            .fallback(move || {
                (
                    Text::new(format!(
                        "Copy {asked} to another repository. Only data not already present in the destination will be transferred."
                    )),
                    RepoPicker::new().label("Destination repository").repos(repos.clone()).source(source.clone()).chosen(chosen).enabled(move || !busy.get()),
                    error_text(error),
                    Show::new(busy, move || {
                        (
                            Text::new(move || format!("Copying snapshot {} of {total} — this may take a while…", (copied.get() + 1).min(total))),
                            Progress::new("Copying").value(move || copied.get() as f64 / total as f64).indeterminate(total == 1),
                        )
                    }),
                    dialog_buttons((
                        Show::new(busy, move || Button::new("Stop").enabled(move || !stopped.get()).on_click(stop)),
                        Button::new("Cancel").role(ButtonRole::Cancel).enabled(move || !busy.get()).on_click(close),
                        Button::new("Copy")
                            .role(ButtonRole::Default)
                            .enabled(move || !busy.get() && chosen.with(|c| !c.is_empty()))
                            .on_click(copy.clone()),
                    )),
                )
            }),
        )
    })
}

fn tag_dialog(page: Page) -> impl View {
    let busy = signal(false);
    dialog(|_: &Snapshot| "Add Tag".into(), page.tagging, move || busy.get_untracked(), move |snapshot| {
        let (tag, error) = (signal(String::new()), signal(String::new()));
        let id = snapshot.id.clone();
        let add = move || {
            let (repo, id, tag) = (page.id(), id.clone(), tag.get_untracked().trim().to_owned());
            if tag.is_empty() || busy.get_untracked() {
                return;
            }
            busy.set(true);
            spawn_local(async move {
                let result = run(|c| async move { c.tag_snapshot(repo, id, vec![tag], vec![]).await }).await;
                if result.is_ok() {
                    let _ = page.read().await;
                }
                busy.set(false);
                match result {
                    Ok(()) => page.tagging.set(None),
                    Err(e) => error.set(e),
                }
            });
        };
        (
            labeled(
                format!("Tag for snapshot {}", snapshot.short_id),
                TextInput::new().a11y_label("Tag").placeholder("e.g. weekly").bind(tag).on_submit(add.clone()),
            ),
            error_text(error),
            dialog_buttons((
                Button::new("Cancel").role(ButtonRole::Cancel).enabled(move || !busy.get()).on_click(move || page.tagging.set(None)),
                Button::new("Add")
                    .role(ButtonRole::Default)
                    .enabled(move || !busy.get() && tag.with(|t| !t.trim().is_empty()))
                    .on_click(add),
            )),
        )
    })
}

fn compare_dialog(page: Page) -> impl View {
    dialog(|_: &Snapshot| "Compare Snapshots".into(), page.comparing, || false, move |snapshot| {
        let mut all = page.snapshots.get_untracked();
        all.sort_by_cached_key(|s| std::cmp::Reverse(format::parse_time(&s.time)));
        let at = all.iter().position(|s| s.id == snapshot.id).unwrap_or(0);
        let others: Vec<Snapshot> = all.into_iter().filter(|s| s.id != snapshot.id).collect();
        // The one just before it, or after it for the oldest.
        let chosen = signal(at.min(others.len().saturating_sub(1)));
        let names: Vec<String> = others.iter().map(|s| format!("{} — {} — {}", s.short_id, format::date_of(&s.time), s.hostname)).collect();
        let label = format!("Compare {} against", snapshot.short_id);
        let compare = move || {
            let Some(other) = others.get(chosen.get_untracked()).cloned() else { return };
            let (older, newer) = if format::parse_time(&snapshot.time) <= format::parse_time(&other.time) {
                (snapshot.clone(), other)
            } else {
                (other, snapshot.clone())
            };
            page.comparing.set(None);
            page.nav.go(Route::Diff { repo_id: page.id(), older, newer });
        };
        (
            labeled(label.clone(), Select::new(label).options(names).bind(chosen)),
            dialog_buttons((
                Button::new("Cancel").role(ButtonRole::Cancel).on_click(move || page.comparing.set(None)),
                Button::new("Compare").role(ButtonRole::Default).on_click(compare),
            )),
        )
    })
}

fn stats_dialog(page: Page) -> impl View {
    dialog(|s: &Snapshot| format!("Snapshot Stats: {}", s.short_id), page.measuring, || false, move |snapshot| {
        let stats: Resource<SnapshotStats, String> = resource(move || {
            let (repo, id) = (page.id(), snapshot.id.clone());
            run(|c| async move { c.get_snapshot_stats(repo, id).await })
        });
        let size = move || stats.with_data(|s| s.map(|s| format::bytes(s.total_size)).unwrap_or_default());
        let files = move || stats.with_data(|s| s.map(|s| format::count(s.total_file_count)).unwrap_or_default());
        (
            Show::new(move || stats.loading(), || waiting("Running restic stats…")),
            Show::new(move || stats.with_error(|e| e.is_some()), move || Text::new(move || stats.error().unwrap_or_default()).color(Color::Error)),
            Show::new(move || stats.with_data(|s| s.is_some()), move || {
                (
                    detail("Total size", size),
                    detail("File count", files),
                    caption("Size reflects all data in this snapshot, including data shared with other snapshots."),
                )
            }),
            dialog_buttons(Button::new("Close").role(ButtonRole::Cancel).on_click(move || page.measuring.set(None))),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(id: &str, time: &str, host: &str, size: Option<u64>, tags: &[&str]) -> Snapshot {
        Snapshot {
            id: id.into(),
            short_id: id.into(),
            time: time.into(),
            hostname: host.into(),
            username: None,
            paths: vec![format!("/home/{host}")],
            tags: Some(tags.iter().map(|t| t.to_string()).collect()),
            size,
        }
    }

    fn ids(list: &[Snapshot]) -> Vec<&str> {
        list.iter().map(|s| s.id.as_str()).collect()
    }

    #[test]
    fn they_sort_by_instant_and_filter_by_any_word() {
        let all = vec![
            // An hour later than "b", though its text sorts first.
            snapshot("a", "2026-01-01T01:00:00-02:00", "Laptop", Some(1), &["Daily"]),
            snapshot("b", "2026-01-01T02:00:00Z", "server", None, &[]),
        ];
        assert_eq!(ids(&shown(all.clone(), "", Sort::descending(By::Date))), ["a", "b"]);
        assert_eq!(ids(&shown(all.clone(), "", Sort::ascending(By::Size))), ["b", "a"]);
        assert_eq!(ids(&shown(all.clone(), "", Sort::ascending(By::Host))), ["a", "b"]);
        for query in ["daily", "LAPTOP", "home/lap", " a "] {
            assert_eq!(ids(&shown(all.clone(), query, Sort::descending(By::Date)))[0], "a", "{query}");
        }
        assert!(shown(all, "nothing", Sort::descending(By::Date)).is_empty());
    }

    #[test]
    fn selected_rows_are_found_by_what_they_show() {
        let all = vec![snapshot("a", "", "x", None, &[]), snapshot("b", "", "x", None, &[])];
        let keys: std::collections::HashSet<String> = all.iter().map(row_key).collect();
        assert_eq!(keys.len(), 2);
        assert_eq!(ids(&selected_items(all.clone(), &[row_key(&all[1])])), ["b"]);
    }
}
