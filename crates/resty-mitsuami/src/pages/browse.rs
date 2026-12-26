//! The files in a snapshot, a folder at a time (`src/pages/BrowsePage.tsx`).

use mitsuami::prelude::*;
use resty_core::types::{FileEntry, Snapshot};

use super::restore::{Restore, What, restore_dialog};
use crate::logic::format;
use crate::logic::plan::compare_names;
use crate::state::backend::run;
use crate::state::nav::{Nav, Route};
use crate::state::prefs::Prefs;
use crate::ui::{caption, empty_state, icons, list_page, one_line, waiting};

#[derive(Clone, Copy, PartialEq)]
enum By {
    Name,
    Size,
    Modified,
}

fn is_dir(entry: &FileEntry) -> bool {
    entry.entry_type == "dir"
}

/// The folder `path` is in; `None` is the snapshot's root.
fn parent(path: &str) -> Option<String> {
    path.trim_end_matches('/').rsplit_once('/').map(|(folder, _)| folder.to_owned()).filter(|folder| !folder.is_empty())
}

/// The folders from the root down to `path`: each one's name and where it is.
fn breadcrumbs(path: Option<&str>) -> Vec<(String, Option<String>)> {
    let mut crumbs = vec![("root".to_owned(), None)];
    let mut at = String::new();
    for name in path.unwrap_or_default().split('/').filter(|s| !s.is_empty()) {
        at = format!("{at}/{name}");
        crumbs.push((name.to_owned(), Some(at.clone())));
    }
    crumbs
}

pub fn page(repo_id: String, snapshot_id: String, folder: Option<String>) -> impl View {
    let nav = use_store::<Nav>();
    let hidden = inject::<Prefs>().expect("preferences are provided").show_hidden_files;
    let folder = signal(folder);
    let (selected, sort) = (signal(Vec::<String>::new()), signal(Sort::ascending(By::Name)));
    let restoring = signal(None::<Restore>);
    let listing: Resource<Vec<FileEntry>, String> = {
        let (repo, snapshot) = (repo_id.clone(), snapshot_id.clone());
        // Going to another folder drops the one still being read.
        resource_on(
            move || folder.get(),
            move |folder| {
                let (repo, snapshot) = (repo.clone(), snapshot.clone());
                run(|c| async move { c.list_files(repo, snapshot, folder).await })
            },
        )
    };
    let about: Resource<(String, Option<Snapshot>), String> = {
        let (repo, id) = (repo_id.clone(), snapshot_id.clone());
        resource(move || {
            let (repo, id) = (repo.clone(), id.clone());
            run(|c| async move {
                let name = c.list_repos()?.into_iter().find(|r| r.id == repo).map(|r| r.name).unwrap_or_default();
                Ok((name, c.list_snapshots(repo).await?.into_iter().find(|s| s.id == id)))
            })
        })
    };
    let entries = computed(move || {
        let hidden = hidden.get();
        let mut entries = listing.data().unwrap_or_default();
        entries.retain(|e| hidden || !e.name.starts_with('.'));
        sorted(entries, sort.get())
    });
    let go = move |to: Option<String>| {
        batch(|| {
            selected.set(Vec::new());
            folder.set(to);
        });
    };
    let restore = {
        let (repo_id, snapshot_id) = (repo_id.clone(), snapshot_id.clone());
        move |paths: Vec<String>| {
            restoring.set(Some(Restore { repo_id: repo_id.clone(), snapshot_id: snapshot_id.clone(), what: What::Paths(paths) }));
        }
    };
    let search = {
        let repo_id = repo_id.clone();
        move || {
            if let Some((_, Some(snapshot))) = untrack(|| about.data()) {
                nav.go(Route::Search { repo_id: repo_id.clone(), snapshot, query: String::new() });
            }
        }
    };
    let subtitle = {
        let id = snapshot_id.clone();
        move || match about.data() {
            Some((repo, Some(s))) => {
                let tags = s.tags.unwrap_or_default().iter().map(|t| format!(" · {t}")).collect::<String>();
                format!("{repo} · {} · {}{tags}", s.short_id, format::date_of(&s.time))
            }
            _ => id.clone(),
        }
    };
    let restore_selected = restore.clone();
    let actions = (
        Checkbox::new("Show hidden files").bind(hidden),
        Button::new("Search…").icon(icons::search()).on_click(search),
        Button::new("Restore…").enabled(move || !selected.with(Vec::is_empty)).on_click(move || restore_selected(selected.get_untracked())),
    );
    let crumbs = move || {
        For::new(
            move || breadcrumbs(folder.get().as_deref()),
            |crumb| crumb.clone(),
            move |(name, path)| {
                let here = path.clone();
                Row::new().align(Align::Center).children((
                    path.is_some().then(|| caption("/")),
                    Button::new(name)
                        .button_style(ButtonStyle::Borderless)
                        .enabled(move || folder.with(|f| *f != here))
                        .on_click(move || go(path.clone())),
                ))
            },
        )
    };
    let failed = move || listing.with_error(|e| e.is_some()) && !listing.loading();
    let empty = move || !listing.loading() && !failed() && entries.with(Vec::is_empty);
    let table = Table::new(entries, |e: &FileEntry| e.path.clone())
        .column(
            TableColumn::new("Name", {
                let restore = restore.clone();
                move |e: FileEntry| {
                    let icon = if is_dir(&e) { icons::folder() } else { icons::file() };
                    let content = Row::new().gap(Spacing::Sm).align(Align::Center).children((
                        Icon::new(icon).color(if is_dir(&e) { Color::Accent } else { Color::SecondaryLabel }),
                        one_line(e.name.clone()).grow(1.0).basis(0),
                    ));
                    cell(e.path, content, selected, restore.clone())
                }
            })
            .expand()
            .sort_key(By::Name),
        )
        .column(
            TableColumn::new("Size", {
                let restore = restore.clone();
                move |e: FileEntry| {
                    let size = if is_dir(&e) { "—".into() } else { format::size(e.size) };
                    cell(e.path, Text::new(size).max_lines(1), selected, restore.clone())
                }
            })
            .width(110)
            .sort_key(By::Size),
        )
        .column(
            TableColumn::new("Modified", move |e: FileEntry| {
                let day = e.mtime.as_deref().map_or_else(|| "—".into(), format::day_of);
                cell(e.path, Text::new(day).max_lines(1), selected, restore.clone())
            })
            .width(130)
            .sort_key(By::Modified),
        )
        .sort(sort)
        .selected(selected)
        .selection_mode(SelectionMode::Multiple)
        .on_activate(move |path| {
            if untrack(|| entries.with(|e| e.iter().any(|e| e.path == path && is_dir(e)))) {
                go(Some(path));
            }
        })
        .on_key(Key::Backspace, move || {
            if let Some(here) = folder.get_untracked() {
                go(parent(&here));
            }
        })
        .hidden(move || failed() || empty())
        .a11y_label("Files")
        .estimated_row_height(32)
        .grow(1.0)
        .basis(0);
    list_page(
        "Browse Snapshot",
        subtitle,
        actions,
        (
            Row::new().wrap().align(Align::Center).children((crumbs(), Show::new(move || listing.loading(), || waiting("Loading…")))),
            Show::new(failed, move || Text::new(move || listing.error().unwrap_or_default()).color(Color::Error).selectable(true)),
            Show::new(empty, || empty_state("Empty folder", "There's nothing to show here.", ())),
            table,
            restore_dialog(restoring),
        ),
    )
}

/// A cell, with its row's menu, which takes the whole selection when the row is in it.
fn cell(path: String, content: impl View, selected: Signal<Vec<String>>, restore: impl Fn(Vec<String>) + 'static) -> impl View {
    let targets = move || {
        let chosen = selected.get_untracked();
        restore(if chosen.contains(&path) { chosen } else { vec![path.clone()] });
    };
    Row::new().align(Align::Center).context_menu(MenuItem::new("Restore…").on_select(targets)).child(content)
}

/// Folders first, whichever way the rest is sorted.
fn sorted(mut entries: Vec<FileEntry>, sort: Sort<By>) -> Vec<FileEntry> {
    entries.sort_by(|a, b| {
        let by_name = || compare_names(&a.name, &b.name);
        let order = match sort.by {
            By::Name => by_name(),
            By::Size => a.size.cmp(&b.size).then_with(by_name),
            By::Modified => {
                let time = |e: &FileEntry| e.mtime.as_deref().and_then(format::parse_time);
                time(a).cmp(&time(b)).then_with(by_name)
            }
        };
        let order = if sort.order == SortOrder::Descending { order.reverse() } else { order };
        is_dir(b).cmp(&is_dir(a)).then(order)
    });
    entries
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, kind: &str, size: u64) -> FileEntry {
        FileEntry { name: name.into(), path: format!("/{name}"), entry_type: kind.into(), size: Some(size), mtime: None, mode: None }
    }

    #[test]
    fn folders_stay_first_either_way() {
        let all = vec![entry("b.txt", "file", 1), entry("z", "dir", 0), entry("A.txt", "file", 2), entry("c", "dir", 0)];
        let names = |sort| sorted(all.clone(), sort).into_iter().map(|e| e.name).collect::<Vec<_>>();
        assert_eq!(names(Sort::ascending(By::Name)), ["c", "z", "A.txt", "b.txt"]);
        assert_eq!(names(Sort::descending(By::Name)), ["z", "c", "b.txt", "A.txt"]);
        assert_eq!(names(Sort::descending(By::Size)), ["z", "c", "A.txt", "b.txt"]);
    }

    #[test]
    fn the_way_down_and_up() {
        assert_eq!(breadcrumbs(None), [("root".into(), None)]);
        let crumbs = breadcrumbs(Some("/home/ann"));
        assert_eq!(crumbs[1..], [("home".into(), Some("/home".into())), ("ann".into(), Some("/home/ann".into()))]);
        assert_eq!(parent("/home/ann").as_deref(), Some("/home"));
        assert_eq!(parent("/home"), None);
    }
}
