//! Every backup that ran (`src/pages/LogsPage.tsx`). The chosen one's details are under the list.

use mitsuami::prelude::*;
use resty_core::types::{BackupHistoryEntry, BackupWarning, CANCELLED_BACKUP_ERROR};

use crate::host::Event;
use crate::logic::format;
use crate::state::backend::{Loaded, call, listen, load};
use crate::state::nav::{Nav, Route};
use crate::ui::{dialog, dialog_buttons, empty_state, error_text, list_page, one_line, row_key, verdict, warnings_list};

pub fn page() -> impl View {
    let nav = use_store::<Nav>();
    let entries: Loaded<Vec<BackupHistoryEntry>> = load(|c| c.list_backup_history());
    listen(move |event| {
        if matches!(event, Event::HistoryUpdated) {
            entries.reload();
        }
    });
    let (selected, clearing) = (signal(Vec::<String>::new()), signal(None::<()>));
    let chosen = computed(move || {
        let key = selected.with(|s| s.first().cloned())?;
        entries.get().iter().find(|e| row_key(*e) == key).map(row_key)
    });
    let find = move |key: &str| entries.get_untracked().into_iter().find(|e| row_key(e) == key);
    let none = move || entries.get().is_empty();
    let browse = move |entry: BackupHistoryEntry| {
        if let Some(snapshot_id) = entry.snapshot_id {
            nav.go(Route::Browse { repo_id: entry.repo_id, snapshot_id, folder: None });
        }
    };
    let number = |n: u64| Text::new(format::count(n)).max_lines(1);
    let table = Table::new(move || entries.get(), row_key)
        .column(
            TableColumn::new("Result", |e: BackupHistoryEntry| {
                let (icon, color, word) = verdict(&e);
                let why = e.error.clone().unwrap_or_default();
                Row::new().gap(Spacing::Xs).align(Align::Center).tooltip(why).children((Icon::new(icon).color(color), one_line(word.into())))
            })
            .width(130),
        )
        .column(TableColumn::new("Date", |e: BackupHistoryEntry| Text::new(format::date(e.started_at)).max_lines(1)).width(190))
        .column(TableColumn::new("Plan", |e: BackupHistoryEntry| one_line(e.plan_name.unwrap_or_else(|| "Manual".into()))).expand())
        .column(TableColumn::new("Repository", |e: BackupHistoryEntry| one_line(e.repo_name.unwrap_or(e.repo_id))).expand())
        .column(TableColumn::new("Duration", |e: BackupHistoryEntry| Text::new(format::precise_duration(e.duration_seconds)).max_lines(1)).width(80))
        .column(TableColumn::new("New", move |e: BackupHistoryEntry| number(e.files_new)).width(64))
        .column(TableColumn::new("Changed", move |e: BackupHistoryEntry| number(e.files_changed)).width(76))
        .column(TableColumn::new("Added", |e: BackupHistoryEntry| Text::new(format::bytes(e.bytes_added)).max_lines(1)).width(84))
        .selected(selected)
        .on_activate(move |key: String| {
            if let Some(entry) = find(&key) {
                browse(entry);
            }
        })
        .hidden(none)
        .a11y_label("Backup Logs")
        .estimated_row_height(32)
        .grow(1.0)
        .basis(0);
    list_page(
        "Backup Logs",
        "History of all backup runs.",
        Button::new("Clear Logs…").enabled(move || !none()).on_click(move || clearing.set(Some(()))),
        (
            Show::new(move || entries.error().is_some(), move || Text::new(move || entries.error().unwrap_or_default()).color(Color::Error)),
            Show::new(move || entries.is_ready() && none(), || {
                empty_state("No backup history", "Backup logs will appear here after you run a backup.", ())
            }),
            table,
            For::new(
                move || chosen.get().into_iter().collect::<Vec<_>>(),
                String::clone,
                move |key| match find(&key) {
                    Some(entry) => details(entry, browse),
                    None => Column::new(),
                },
            ),
            clear_dialog(clearing, entries),
        ),
    )
}

/// The error or the warnings, whole, and the way to the snapshot.
fn details(entry: BackupHistoryEntry, browse: impl Fn(BackupHistoryEntry) + 'static) -> Container {
    let snapshot = entry.snapshot_id.clone();
    let error = entry.error.clone().filter(|e| e != CANCELLED_BACKUP_ERROR);
    let (count, missing) = (entry.warning_count, entry.missing_source_count);
    let warnings: Option<Resource<Vec<BackupWarning>, String>> = (error.is_none() && count > 0).then(|| {
        let id = entry.id.clone();
        resource(move || {
            let id = id.clone();
            call(move |c| c.get_backup_warnings(id))
        })
    });
    let full_access = load(|c| Ok(c.check_full_disk_access().map(|s| !s.supported || s.granted).unwrap_or(true)));
    let warnings = warnings.map(|warnings| {
        Show::new(move || !warnings.loading() && full_access.is_ready(), move || {
            // None if they can't be read: the count is still worth telling.
            warnings_list(&untrack(|| warnings.data()).unwrap_or_default(), count, missing, None, full_access.get_untracked())
        })
    });
    let link = snapshot.map(|id| {
        Row::new().child(Button::new(format!("Browse Snapshot {}", &id[..id.len().min(8)])).on_click(move || browse(entry.clone())))
    });
    Column::new().gap(Spacing::Sm).children((
        Separator::new(),
        error.map(|e| ScrollView::new().max_height(200).child(Text::new(e).color(Color::Error).text_style(TextStyle::Monospace).selectable(true))),
        warnings,
        link,
    ))
}

const DAY: i64 = 86400;

fn clear_dialog(subject: Signal<Option<()>>, entries: Loaded<Vec<BackupHistoryEntry>>) -> impl View {
    let busy = signal(false);
    dialog(|()| "Clear Logs".into(), subject, move || busy.get_untracked(), move |()| {
        // Set as it opens, so nothing ages past it between the count and the delete.
        let opened = format::now();
        let cutoffs = [Some(opened - 30 * DAY), Some(opened - 14 * DAY), None];
        let count = move |i: usize| {
            let all = entries.get();
            cutoffs[i].map_or(all.len(), |before| all.iter().filter(|e| e.started_at < before).count()) as u64
        };
        let (choice, error) = (signal(Some(1usize)), signal(String::new()));
        let chosen = move || count(choice.get().unwrap_or(1));
        let options = move || {
            let names = ["Older than 30 days", "Older than 14 days", "All logs"];
            names.iter().enumerate().map(|(i, name)| format!("{name} ({})", format::count(count(i)))).collect::<Vec<_>>()
        };
        let clear = move || {
            let before = cutoffs[choice.get_untracked().unwrap_or(1)];
            busy.set(true);
            spawn_local(async move {
                let result = call(move |c| c.delete_backup_history(before)).await;
                busy.set(false);
                match result {
                    Ok(_) => {
                        entries.reload();
                        subject.set(None);
                    }
                    Err(e) => error.set(e),
                }
            });
        };
        (
            RadioGroup::new("Which logs to delete").options(options).bind(choice),
            Text::new(
                "This can't be undone. Your snapshots aren't affected. A plan with no logs left will show “Last run: Never”.",
            ),
            error_text(error),
            dialog_buttons((
                Button::new("Cancel").role(ButtonRole::Cancel).enabled(move || !busy.get()).on_click(move || subject.set(None)),
                Button::new(move || format!("Delete {}", format::plural_of(chosen(), "Entry", "Entries")))
                    .role(ButtonRole::Destructive)
                    .enabled(move || !busy.get() && chosen() > 0)
                    .on_click(clear),
            )),
        )
    })
}
