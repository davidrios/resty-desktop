//! Finding files by name, in one snapshot (`src/pages/SearchPage.tsx`) or in every indexed one
//! of a repository (`src/pages/RepoSearchPage.tsx`).

use mitsuami::prelude::*;
use resty_core::types::{FileEntry, IndexStartOutcome, RepoFileHit, Repository, Snapshot, TaskKind, TaskPhase};

use super::index_all::{batch_of, index_all_dialog};
use crate::host::Event;
use crate::logic::format;
use crate::state::activity::Tasks;
use crate::state::backend::{listen, load, run};
use crate::state::nav::{Nav, Route};
use crate::ui::{caption, empty_state, error_text, icons, list_page, spinner, waiting};

/// As many as the core gives.
const MOST: usize = 200;

/// A file found, and the newest snapshot it's in.
#[derive(Debug, Clone)]
struct Hit {
    snapshot_id: String,
    /// Named in a repository's results only.
    snapshot: Option<String>,
    name: String,
    path: String,
    is_dir: bool,
    size: Option<u64>,
    mtime: Option<String>,
}

impl Hit {
    fn in_snapshot(snapshot_id: &str, e: FileEntry) -> Hit {
        let is_dir = e.entry_type == "dir";
        Hit { snapshot_id: snapshot_id.into(), snapshot: None, name: e.name, path: e.path, is_dir, size: e.size, mtime: e.mtime }
    }

    fn in_repo(h: RepoFileHit) -> Hit {
        let is_dir = h.entry_type == "dir";
        let snapshot = Some(h.snapshot_short_id);
        Hit { snapshot_id: h.snapshot_id, snapshot, name: h.name, path: h.path, is_dir, size: h.size, mtime: h.mtime }
    }

    /// The folder to open to see it.
    fn folder(&self) -> Option<String> {
        if self.is_dir {
            return Some(self.path.clone());
        }
        self.path.rsplit_once('/').map(|(folder, _)| folder.to_owned()).filter(|f| !f.is_empty())
    }
}

/// The field and what it found. `search` gets the text; `again` is read to search anew when
/// more is indexed; `remember` keeps the text for coming back.
fn results(
    query: Signal<String>,
    hint: &'static str,
    again: impl Fn() + 'static,
    search: impl Fn(String) -> Found + 'static,
    open: impl Fn(Hit) + Clone + 'static,
) -> impl View {
    let found: Resource<Vec<Hit>, String> = resource_on(
        move || {
            again();
            query.get()
        },
        move |text| -> Found { if text.trim().is_empty() { Box::pin(async { Ok(Vec::new()) }) } else { search(text) } },
    );
    let field = node_ref();
    field.focus();
    let blank = move || query.with(|q| q.trim().is_empty());
    let hits = move || found.data().unwrap_or_default();
    let count = move || found.with_data(|d| d.map_or(0, Vec::len));
    let none = move || !blank() && !found.loading() && found.with_error(|e| e.is_none()) && count() == 0;
    let summary = move || match count() {
        _ if blank() => hint.to_owned(),
        MOST => format!("Showing first {MOST} matches"),
        n => format::plural(n as u64, "result"),
    };
    let row = {
        let open = open.clone();
        move |hit: Hit| hit_row(hit, open.clone())
    };
    let key = |h: &Hit| format!("{}:{}", h.snapshot_id, h.path);
    let selected = signal(Vec::<String>::new());
    Column::new().grow(1.0).basis(0).min_height(0).gap(Spacing::Sm).children((
        Row::new().gap(Spacing::Sm).align(Align::Center).children((
            // Its `search` waits for a pause in the typing, as the platform does.
            SearchInput::new()
                .placeholder("Search by file name or path…")
                .a11y_label("Search files")
                .value(query)
                .on_search(move |text| query.set(text))
                .node_ref(field)
                .grow(1.0),
            Show::new(move || found.loading(), || spinner("Searching…")),
        )),
        caption(summary),
        Show::new(move || found.with_error(|e| e.is_some()), move || Text::new(move || found.error().unwrap_or_default()).color(Color::Error)),
        Show::new(none, move || empty_state(move || format!("No files matching “{}”", query.get()), "", ())),
        List::new(hits, key, row)
            .selected(selected)
            .on_activate(move |chosen| {
                if let Some(hit) = untrack(hits).into_iter().find(|h| key(h) == chosen) {
                    open(hit);
                }
            })
            .hidden(move || count() == 0 || blank())
            .list_style(ListStyle::Framed)
            .a11y_label("Results")
            .estimated_row_height(44)
            .grow(1.0)
            .basis(0),
    ))
}

type Found = std::pin::Pin<Box<dyn Future<Output = Result<Vec<Hit>, String>>>>;

fn hit_row(hit: Hit, open: impl Fn(Hit) + 'static) -> impl View {
    let icon = if hit.is_dir { icons::folder() } else { icons::file() };
    let modified = hit.mtime.as_deref().map_or_else(|| "—".into(), format::date_of);
    let details = [hit.snapshot.clone(), Some(format::size(hit.size)), Some(modified)];
    let details = details.into_iter().flatten().collect::<Vec<_>>().join(" · ");
    let shown = hit.clone();
    Row::new()
        .gap(Spacing::Sm)
        .align(Align::Center)
        .padding_x(Spacing::Md)
        .padding_y(Spacing::Xs)
        .context_menu(MenuItem::new("Show in Snapshot").on_select(move || open(shown.clone())))
        .children((
            Icon::new(icon).color(Color::SecondaryLabel),
            Column::new().grow(1.0).shrink(1.0).basis(0).min_width(0).children((
                Text::new(hit.name.clone()).max_lines(1),
                caption(hit.path.clone()).max_lines(1).truncation(Truncation::Middle).tooltip(hit.path),
            )),
            caption(details).max_lines(1).shrink(0.0).tooltip("Double-click to show it in its snapshot"),
        ))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Index {
    Checking,
    Missing,
    Building,
    Ready,
}

pub fn snapshot_page(repo_id: String, snapshot: Snapshot, query: String) -> impl View {
    let nav = use_store::<Nav>();
    let (index, error) = (signal(Index::Checking), signal(String::new()));
    let query = signal(query);
    let check = {
        let (repo, id) = (repo_id.clone(), snapshot.id.clone());
        move || {
            let (repo, id) = (repo.clone(), id.clone());
            spawn_local(async move {
                let status = run(|c| async move { c.get_snapshot_index_status(repo) }).await.unwrap_or_default();
                index.set(match status.get(&id).map(String::as_str) {
                    Some("complete") => Index::Ready,
                    Some("in_progress") => Index::Building,
                    _ => Index::Missing,
                });
            });
        }
    };
    check();
    listen({
        let id = snapshot.id.clone();
        move |event| {
            if let Event::Task(ev) = event
                && ev.kind == TaskKind::Index
                && ev.target_id.as_ref() == Some(&id)
            {
                match ev.phase {
                    TaskPhase::Finished => index.set(Index::Ready),
                    TaskPhase::Failed => {
                        error.set("Indexing failed. Try again.".into());
                        index.set(Index::Missing);
                    }
                    _ => {}
                }
            }
        }
    });
    let build = {
        let (repo, id) = (repo_id.clone(), snapshot.id.clone());
        move || {
            let (repo, id) = (repo.clone(), id.clone());
            error.set(String::new());
            index.set(Index::Building);
            spawn_local(async move {
                match run(|c| async move { c.index_snapshot(repo, id).await }).await {
                    // Its end comes as an event.
                    Ok(IndexStartOutcome::Started | IndexStartOutcome::AlreadyRunning) => {}
                    Ok(IndexStartOutcome::AlreadyIndexed) => index.set(Index::Ready),
                    Ok(IndexStartOutcome::NotListed) => {
                        error.set("Snapshot is no longer available. Refresh the snapshot list.".into());
                        index.set(Index::Missing);
                    }
                    Err(e) => {
                        error.set(e);
                        index.set(Index::Missing);
                    }
                }
            });
        }
    };
    let subtitle = format!("{} · {}", snapshot.short_id, format::date_of(&snapshot.time));
    list_page("Search Files", subtitle, (), crate::ui::swap(move || index.get(), move |state| {
        let (repo, snapshot) = (repo_id.clone(), snapshot.clone());
        let page = Column::new().grow(1.0).basis(0).min_height(0);
        match state {
            Index::Checking => page.child(waiting("Checking index status…")),
            Index::Building => page.child(empty_state(
                "Building file index…",
                "This may take a moment depending on how many files are in the snapshot. You can go elsewhere — indexing \
                 continues in the background.",
                Progress::new("Building file index").width(240),
            )),
            Index::Missing => page.children((
                error_text(error),
                empty_state(
                    "Snapshot not indexed",
                    "File search requires an index. Indexing reads the snapshot's file list once and stores it locally — it \
                     may take a moment for large snapshots.",
                    Button::new("Index Now").button_style(ButtonStyle::Prominent).on_click(build.clone()),
                ),
            )),
            Index::Ready => {
                let (searched, id) = (repo.clone(), snapshot.id.clone());
                page.child(results(
                    query,
                    "Type to search across all files in this snapshot",
                    || {},
                    move |text| {
                        let (repo, id, of) = (searched.clone(), id.clone(), id.clone());
                        let found = run(|c| async move { c.search_snapshot_files(repo, id, text).await });
                        Box::pin(async move { Ok(found.await?.into_iter().map(|e| Hit::in_snapshot(&of, e)).collect()) })
                    },
                    move |hit| {
                        nav.remember(Route::Search { repo_id: repo.clone(), snapshot: snapshot.clone(), query: query.get_untracked() });
                        nav.go(Route::Browse { repo_id: repo.clone(), snapshot_id: hit.snapshot_id.clone(), folder: hit.folder() });
                    },
                ))
            }
        }
    }))
}

pub fn repo_page(repo_id: String, query: String) -> impl View {
    let (nav, tasks) = (use_store::<Nav>(), use_store::<Tasks>());
    let query = signal(query);
    let indexing = signal(None::<Repository>);
    let id = repo_id.clone();
    let repo = load(move |c| Ok(c.list_repos()?.into_iter().find(|r| r.id == id)));
    // Indexed, and in all.
    let counts: Resource<(usize, usize), String> = {
        let id = repo_id.clone();
        resource(move || {
            let id = id.clone();
            run(|c| async move {
                let status = c.get_snapshot_index_status(id.clone())?;
                let snapshots = c.list_snapshots(id).await?;
                let indexed = snapshots.iter().filter(|s| status.get(&s.id).is_some_and(|s| s == "complete")).count();
                Ok((indexed, snapshots.len()))
            })
        })
    };
    listen({
        let id = repo_id.clone();
        move |event| {
            if let Event::Task(ev) = event
                && ev.kind == TaskKind::Index
                && ev.phase == TaskPhase::Finished
                && ev.repo_id == id
            {
                counts.refetch();
            }
        }
    });
    let indexed = computed(move || counts.with_data(|c| c.map(|c| c.0)));
    let index_all = move || indexing.set(repo.get_untracked());
    let batch = {
        let id = repo_id.clone();
        move || match batch_of(tasks, &id) {
            Some(op) if op.queued => " · queued…",
            Some(_) => " · indexing…",
            None => "",
        }
    };
    let coverage = move || {
        let (indexed, all) = counts.data().unwrap_or_default();
        format!("Searching {indexed} of {all} snapshots{}", batch())
    };
    let state = computed(move || match indexed.get() {
        None if counts.with_error(|e| e.is_some()) => Index::Missing,
        None => Index::Checking,
        Some(0) => Index::Missing,
        Some(_) => Index::Ready,
    });
    let partial = move || counts.with_data(|c| c.is_some_and(|(indexed, all)| indexed < all));
    let page = crate::ui::swap(move || state.get(), move |state| {
        let page = Column::new().grow(1.0).basis(0).min_height(0).gap(Spacing::Sm);
        match state {
            Index::Checking | Index::Building => page.child(waiting("Checking index status…")),
            Index::Missing => page.child(empty_state(
                "No snapshots indexed yet",
                "Repository search requires at least one indexed snapshot. Indexing reads each snapshot's file list once and \
                 stores it locally — it may take a moment for large repositories.",
                Button::new("Index All Snapshots")
                    .button_style(ButtonStyle::Prominent)
                    .enabled(move || counts.with_data(|c| c.is_some_and(|c| c.1 > 0)))
                    .on_click(index_all),
            )),
            Index::Ready => {
                let (searched, from) = (repo_id.clone(), repo_id.clone());
                let coverage = coverage.clone();
                page.children((
                    Show::new(partial, move || {
                        Row::new().gap(Spacing::Sm).align(Align::Center).children((
                            caption(coverage.clone()),
                            Button::new("Index All…").button_style(ButtonStyle::Borderless).on_click(index_all),
                        ))
                    }),
                    results(
                        query,
                        "Type to search across all indexed snapshots in this repository",
                        // More snapshots, more files.
                        move || {
                            indexed.get();
                        },
                        move |text| {
                            let repo = searched.clone();
                            let found = run(|c| async move { c.search_repo_files(repo, text).await });
                            Box::pin(async move { Ok(found.await?.into_iter().map(Hit::in_repo).collect()) })
                        },
                        move |hit| {
                            nav.remember(Route::RepoSearch { repo_id: from.clone(), query: query.get_untracked() });
                            nav.go(Route::Browse { repo_id: from.clone(), snapshot_id: hit.snapshot_id.clone(), folder: hit.folder() });
                        },
                    ),
                ))
            }
        }
    });
    let title = move || repo.get().map(|r| r.name).unwrap_or_default();
    let subtitle = move || format!("{} · each match shows the most recent snapshot that contains it.", title());
    list_page("Search Repository", subtitle, (), (page, index_all_dialog(indexing)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hit_opens_the_folder_its_in() {
        let hit = |path: &str, is_dir| Hit {
            snapshot_id: "s".into(),
            snapshot: None,
            name: String::new(),
            path: path.into(),
            is_dir,
            size: None,
            mtime: None,
        };
        assert_eq!(hit("/home/ann/a.txt", false).folder().as_deref(), Some("/home/ann"));
        assert_eq!(hit("/home/ann", true).folder().as_deref(), Some("/home/ann"));
        assert_eq!(hit("/a.txt", false).folder(), None);
    }
}
