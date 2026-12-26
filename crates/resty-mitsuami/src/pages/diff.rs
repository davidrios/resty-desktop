//! What changed between two snapshots (`src/pages/DiffPage.tsx`).

use mitsuami::prelude::*;
use resty_core::types::{DiffResult, Snapshot};

use super::restore::{Restore, What, restore_dialog};
use crate::logic::difftree::{Change, Node, children};
use crate::logic::format;
use crate::state::backend::run;
use crate::ui::{caption, empty_state, icons, list_page, one_line, waiting};

fn color(change: Change) -> Color {
    match change {
        Change::Added => Color::Success,
        Change::Removed => Color::Error,
        Change::Modified => Color::Warning,
        Change::Mixed => Color::SecondaryLabel,
    }
}

pub fn page(repo_id: String, older: Snapshot, newer: Snapshot) -> impl View {
    let (folder, selected) = (signal(String::new()), signal(Vec::<String>::new()));
    let restoring = signal(None::<Restore>);
    let diff: Resource<DiffResult, String> = {
        let (repo, a, b) = (repo_id.clone(), older.id.clone(), newer.id.clone());
        resource(move || {
            let (repo, a, b) = (repo.clone(), a.clone(), b.clone());
            run(|c| async move { c.diff_snapshots(repo, a, b).await })
        })
    };
    let nodes = computed(move || diff.with_data(|d| d.map(|d| children(&d.entries, &folder.get())).unwrap_or_default()));
    let total = move || diff.with_data(|d| d.map_or(0, |d| u64::from(d.total_added + d.total_removed + d.total_modified)));
    let go = move |to: String| {
        batch(|| {
            selected.set(Vec::new());
            folder.set(to);
        });
    };
    let summary = move || {
        diff.with_data(|d| {
            let Some(d) = d else { return String::new() };
            let parts = [(d.total_added, '+', "added"), (d.total_removed, '−', "removed"), (d.total_modified, '~', "modified")];
            let parts: Vec<String> = parts.iter().filter(|p| p.0 > 0).map(|(n, sign, what)| format!("{sign}{n} {what}")).collect();
            if parts.is_empty() { "No differences".into() } else { parts.join("   ") }
        })
    };
    let truncated = move || {
        if diff.with_data(|d| d.is_some_and(|d| d.truncated)) {
            format!(
                "Showing the first 500 of {} changes. The file tree below is partial — navigate into folders to explore \
                 what's visible.",
                format::count(total())
            )
        } else {
            String::new()
        }
    };
    let crumbs = For::new(
        move || {
            let here = folder.get();
            let mut crumbs = vec![("root".to_owned(), String::new())];
            let mut at = String::new();
            for name in here.split('/').filter(|s| !s.is_empty()) {
                at = format!("{at}/{name}");
                crumbs.push((name.to_owned(), at.clone()));
            }
            crumbs
        },
        |c| c.clone(),
        move |(name, path)| {
            let here = path.clone();
            Row::new().align(Align::Center).children((
                (!path.is_empty()).then(|| caption("/")),
                Button::new(name).button_style(ButtonStyle::Borderless).enabled(move || folder.with(|f| *f != here)).on_click(move || go(path.clone())),
            ))
        },
    );
    // What was removed is only in the older one.
    let restore = {
        let (older, newer) = (older.id.clone(), newer.id.clone());
        move |node: Node| {
            let snapshot_id = if node.change == Change::Removed { older.clone() } else { newer.clone() };
            restoring.set(Some(Restore { repo_id: repo_id.clone(), snapshot_id, what: What::Paths(vec![node.path]) }));
        }
    };
    let cell = move |node: &Node, content: Container| {
        let (node, restore) = (node.clone(), restore.clone());
        content.align(Align::Center).context_menu(MenuItem::new("Restore…").on_select(move || restore(node.clone())))
    };
    let name_cell = cell.clone();
    let table = Table::new(nodes, |n: &Node| format!("{}:{:?}", n.path, n.change))
        .column(
            TableColumn::new("Name", move |n: Node| {
                let icon = if n.is_dir { icons::folder() } else { icons::file() };
                let content = Row::new().gap(Spacing::Sm).children((
                    Icon::new(icon).color(if n.is_dir { Color::Accent } else { Color::SecondaryLabel }),
                    one_line(n.name.clone()).grow(1.0).basis(0),
                ));
                name_cell(&n, content)
            })
            .expand(),
        )
        .column(TableColumn::new("Change", move |n: Node| cell(&n, Row::new().child(Text::new(n.change.label()).color(color(n.change)).max_lines(1)))).width(130))
        .selected(selected)
        .on_activate(move |key| {
            let node = untrack(|| nodes.with(|all| all.iter().find(|n| n.is_dir && key == format!("{}:{:?}", n.path, n.change)).cloned()));
            if let Some(node) = node {
                go(node.path);
            }
        })
        .hidden(move || total() == 0)
        .a11y_label("Changes")
        .estimated_row_height(32)
        .grow(1.0)
        .basis(0);
    list_page(
        "Snapshot Diff",
        format!("{} ({}) → {} ({})", older.short_id, format::date_of(&older.time), newer.short_id, format::date_of(&newer.time)),
        (),
        (
            Show::new(move || diff.loading(), || waiting("Running diff…")),
            Show::new(move || diff.with_error(|e| e.is_some()), move || Text::new(move || diff.error().unwrap_or_default()).color(Color::Error).selectable(true)),
            Text::new(summary).hidden(move || total() == 0),
            crate::ui::message(Color::Warning, truncated),
            Row::new().wrap().align(Align::Center).hidden(move || total() == 0).child(crumbs),
            Show::new(move || diff.with_data(|d| d.is_some()) && total() == 0, || {
                empty_state("No differences", "These two snapshots are identical.", ())
            }),
            table,
            restore_dialog(restoring),
        ),
    )
}
