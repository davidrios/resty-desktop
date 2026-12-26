//! The repositories, and everything done to one (`src/pages/RepositoriesPage.tsx`).

use std::collections::HashMap;

use mitsuami::core::services::MenuEntries;
use mitsuami::prelude::*;
use resty_core::types::{CheckResult, Repository, ResticStats, TaskKind, TaskPhase, is_remote};

use super::repo_editor::{Editing, repo_editor};
use super::{index_all, mirror, prune};
use crate::host::Event;
use crate::logic::format;
use crate::state::activity::Tasks;
use crate::state::backend::{Loaded, call, listen, load, run};
use crate::state::nav::{Nav, Route};
use crate::ui::{
    attempt, caption, confirm, dialog, dialog_buttons, empty_state, error_text, icon_button, icons, list_page, more_button,
    one_line, outcome, repo_badges, row_key, waiting,
};

/// The page's state, which every row's commands act on.
#[derive(Clone, Copy)]
struct Page {
    nav: Nav,
    tasks: Tasks,
    repos: Loaded<Vec<Repository>>,
    /// `None` where stats can't be read; absent until they are.
    stats: Signal<HashMap<String, Option<ResticStats>>>,
    error: Signal<String>,
    editing: Signal<Option<Editing>>,
    checking: Signal<Option<Check>>,
    mirroring: Signal<Option<Repository>>,
    pruning: Signal<Option<Repository>>,
    indexing: Signal<Option<Repository>>,
}

pub fn page(create: bool) -> impl View {
    let page = Page {
        nav: use_store(),
        tasks: use_store(),
        repos: load(|c| c.list_repos()),
        stats: signal(HashMap::new()),
        error: signal(String::new()),
        editing: signal(create.then_some(Editing::Create)),
        checking: signal(None),
        mirroring: signal(None),
        pruning: signal(None),
        indexing: signal(None),
    };
    // From the cache only: stats are refreshed when asked.
    watch(move || page.repos.get().into_iter().map(|r| r.id).collect::<Vec<_>>(), move |ids, _| {
        ids.iter().for_each(|id| page.read_stats(id.clone()));
    });
    listen(move |event| {
        if let Event::Task(ev) = event
            && ev.phase == TaskPhase::Finished
        {
            match ev.kind {
                TaskKind::Stats if ev.target_id.is_none() => page.read_stats(ev.repo_id.clone()),
                // When it was last pruned.
                TaskKind::Prune | TaskKind::Purge => page.repos.reload(),
                _ => {}
            }
        }
    });
    let refreshing_all = move || page.tasks.refreshing_all.get();
    let none = move || page.repos.get().is_empty();
    let refresh_label = move || match refreshing_all() {
        Some((done, total)) => format!("Refreshing… ({}/{total})", done + 1),
        None => "Refresh Stats".into(),
    };
    let actions = (
        Button::new(refresh_label)
            .hidden(none)
            .enabled(move || refreshing_all().is_none())
            .on_click(move || page.tasks.refresh_all_stats(page.repos.get_untracked().into_iter().map(|r| r.id).collect())),
        Button::new("Open Existing…").on_click(move || page.editing.set(Some(Editing::Open))),
        Button::new("New Repository…").button_style(ButtonStyle::Prominent).on_click(move || page.editing.set(Some(Editing::Create))),
    );
    let selected = signal(Vec::<String>::new());
    let open = move |key: String| {
        if let Some(repo) = page.repos.get_untracked().iter().find(|r| row_key(*r) == key) {
            page.nav.go(Route::Snapshots { repo_id: repo.id.clone() });
        }
    };
    list_page(
        "Repositories",
        "Manage your Restic backup repositories",
        actions,
        (
            error_text(page.error),
            Show::new(
                move || page.repos.is_ready() && none(),
                move || empty_state("No repositories yet", "Create a new repository or open an existing one.", ()),
            )
            .fallback(move || {
                List::new(move || page.repos.get(), row_key, move |repo| row(page, repo))
                    .selected(selected)
                    .on_activate(open)
                    .list_style(ListStyle::Framed)
                    .a11y_label("Repositories")
                    .estimated_row_height(64)
                    .grow(1.0)
                    .basis(0)
            }),
            repo_editor(page.editing, page.repos),
            check_dialog(page.checking),
            mirror::mirror_dialog(page.mirroring, page.repos),
            prune::prune_dialog(page.pruning),
            index_all::index_all_dialog(page.indexing),
        ),
    )
}

impl Page {
    fn read_stats(&self, id: String) {
        let stats = self.stats;
        spawn_local(async move {
            let read = {
                let id = id.clone();
                call(move |c| c.get_repo_stats(id)).await.ok()
            };
            stats.update(|stats| {
                stats.insert(id, read);
            });
        });
    }

    fn is_busy(&self, repo_id: &str) -> bool {
        self.tasks.refreshing_all.with(Option::is_some) || self.tasks.activity.with(|a| a.is_refreshing_stats(repo_id))
    }

    fn refresh(&self, id: String) {
        // How it went is on the row, from the task's events.
        spawn_local(async move {
            let _ = run(|c| async move { c.refresh_repo_stats(id).await }).await;
        });
    }

    /// Whether this can be copied anywhere.
    fn has_destination(&self, id: &str) -> bool {
        self.repos.get().iter().any(|r| r.id != id && !r.read_only)
    }

    fn remove(&self, repo: Repository) {
        let page = *self;
        spawn_local(async move {
            let message = "This only removes it from the list — the repository data on disk is not deleted.";
            if confirm(format!("Remove “{}”?", repo.name), message, "Remove").await {
                attempt(page.error, async move {
                    run(|c| async move { c.remove_repo(repo.id).await }).await?;
                    page.repos.reload();
                    Ok(())
                });
            }
        });
    }
}

/// Everything a repository's menu does, from its row or its button.
fn repo_menu(page: Page, repo: &Repository) -> impl MenuEntries + 'static {
    let id = move || repo.id.clone();
    let with = |set: fn(Page, Repository)| {
        let repo = repo.clone();
        move || set(page, repo.clone())
    };
    let (busy, destination) = (id(), id());
    (
        MenuItem::new("Open Snapshots").on_select(with(|p, r| p.nav.go(Route::Snapshots { repo_id: r.id }))),
        MenuItem::new("Search Files…").on_select(with(|p, r| p.nav.go(Route::RepoSearch { repo_id: r.id, query: String::new() }))),
        MenuItem::new("Index All Snapshots…").on_select(with(|p, r| p.indexing.set(Some(r)))),
        MenuSeparator,
        MenuItem::new("Refresh Stats").enabled(move || !page.is_busy(&busy)).on_select(with(|p, r| p.refresh(r.id))),
        MenuItem::new("Check Repository").on_select(with(|p, r| p.checking.set(Some(Check::start(r))))),
        MenuItem::new("Edit…").on_select(with(|p, r| p.editing.set(Some(Editing::Edit(r))))),
        MenuItem::new("Duplicate Configuration…").on_select(with(|p, r| p.editing.set(Some(Editing::Duplicate(r))))),
        MenuItem::new("Mirror…").enabled(move || page.has_destination(&destination)).on_select(with(|p, r| p.mirroring.set(Some(r)))),
        MenuItem::new("Prune…").enabled(!repo.read_only && !repo.append_only).on_select(with(|p, r| p.pruning.set(Some(r)))),
        MenuSeparator,
        MenuItem::new("Remove…").on_select(with(|p, r| p.remove(r))),
    )
}

fn row(page: Page, repo: Repository) -> impl View {
    let (busy, id) = (repo.id.clone(), repo.id.clone());
    let refresh = icon_button(icons::refresh(), "Refresh stats").enabled(move || !page.is_busy(&busy)).on_click(move || page.refresh(id.clone()));
    let more = more_button(&repo.name).menu(repo_menu(page, &repo));
    Row::new()
        .gap(Spacing::Md)
        .align(Align::Center)
        .padding_x(Spacing::Md)
        .padding_y(Spacing::Sm)
        .context_menu(repo_menu(page, &repo))
        .children((
            Icon::new(icons::repository()).color(Color::SecondaryLabel),
            Column::new().grow(1.0).shrink(1.0).basis(0).min_width(0).children((
                Row::new().gap(Spacing::Sm).align(Align::Center).child(one_line(repo.name.clone()).weight(FontWeight::Semibold)).children(repo_badges(&repo)),
                caption(repo.path.clone()).max_lines(1).truncation(Truncation::Middle).tooltip(repo.path.clone()),
            )),
            stats(page, repo),
            Row::new().align(Align::Center).children((refresh, more)),
        ))
}

fn stats(page: Page, repo: Repository) -> impl View {
    let (id, failed_id, refreshed_id) = (repo.id.clone(), repo.id.clone(), repo.id.clone());
    let read = computed(move || {
        page.stats.with(|stats| stats.get(&id).map(|s| s.as_ref().map(|s| (format::repo_size(s), s.cached_at))))
    });
    let remote = is_remote(&repo.path);
    let primary = move || match read.get() {
        Some(Some((size, _))) => size.primary,
        Some(None) if page.tasks.activity.with(|a| a.is_refreshing_stats(&refreshed_id)) => "loading…".into(),
        Some(None) if !remote => "unavailable".into(),
        _ => "—".into(),
    };
    let about = move || read.get().flatten();
    let deferred = repo.defer_prune && !repo.read_only;
    let when = move || {
        page.tasks.minute.get();
        let refreshed = about().and_then(|(_, at)| at).map(|at| format!("Refreshed {}", format::relative(at)));
        let failed = page.tasks.activity.with(|a| a.stats_failed.contains(&failed_id)).then(|| "refresh failed".to_owned());
        let pruned = deferred.then(|| {
            repo.last_pruned_at.map_or_else(|| "Not pruned yet".into(), |at| format!("Pruned {}", format::relative(at)))
        });
        [refreshed, failed, pruned].into_iter().flatten().collect::<Vec<_>>().join(" · ")
    };
    Column::new().align(Align::End).shrink(0.0).children((
        Text::new(primary).tooltip(move || about().map(|(size, _)| size.tooltip).unwrap_or_default()),
        caption(move || about().map(|(size, _)| size.secondary).unwrap_or_default()),
        caption(when),
    ))
}

/// A check of a repository, running or done.
#[derive(Clone)]
pub struct Check {
    name: String,
    /// `None` while it runs.
    result: Signal<Option<CheckResult>>,
}

impl Check {
    /// Starts one, which this scope (the page) waits for.
    pub fn start(repo: Repository) -> Check {
        let result = signal(None);
        spawn_local(async move {
            let checked = run(|c| async move { c.check_repo(repo.id).await }).await;
            result.set(Some(checked.unwrap_or_else(|e| CheckResult { success: false, errors: vec![e], duration_seconds: 0.0 })));
        });
        Check { name: repo.name, result }
    }
}

pub fn check_dialog(subject: Signal<Option<Check>>) -> impl View {
    let running = move || subject.with_untracked(|s| s.as_ref().is_some_and(|c| c.result.with_untracked(Option::is_none)));
    dialog(|c: &Check| format!("Check: {}", c.name), subject, running, move |check| {
        let result = check.result;
        let done = move || result.with(Option::is_some);
        Show::new(done, move || {
            let CheckResult { success, errors, duration_seconds } = result.get_untracked().expect("shown once done");
            let ok = success && errors.is_empty();
            (
                outcome(ok, if ok { "No errors found" } else { "Errors found" }),
                (!errors.is_empty()).then(|| {
                    TextArea::new().value(errors.join("\n")).read_only(true).lines(8).text_style(TextStyle::Monospace).a11y_label("Errors")
                }),
                caption(format!("Completed in {duration_seconds:.1}s")),
                dialog_buttons(Button::new("Close").role(ButtonRole::Cancel).on_click(move || subject.set(None))),
            )
        })
        .fallback(|| waiting("Checking repository…"))
    })
}
