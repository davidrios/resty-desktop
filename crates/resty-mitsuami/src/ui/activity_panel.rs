//! What's running, what's next and what just ran (`src/components/ActivityPanel.tsx`): a pane
//! beside the page, shown from the toolbar.

use std::collections::HashSet;

use mitsuami::prelude::*;
use resty_core::types::{BackupHistoryEntry, CANCELLED_BACKUP_ERROR, QueuedView, RunPhase, RunningView, TaskKind};

use super::{caption, icon_button, icons, one_line};
use crate::logic::activity::Operation;
use crate::logic::format;
use crate::state::activity::{Tasks, Upcoming};
use crate::state::backend::{call, run};

/// Stops asked for and not over yet, by run and phase or by operation: ids are never reused.
type Stopping = Signal<HashSet<String>>;

#[component]
pub fn ActivityPanel() -> impl View {
    let tasks = use_store::<Tasks>();
    let stopping: Stopping = signal(HashSet::new());
    let running = move || tasks.queue.with(|q| q.as_ref().and_then(|q| q.running.clone()));
    let rows = move |queued: bool| {
        move || tasks.activity.with(|a| a.rows().into_iter().filter(|op| op.queued == queued).map(|op| op.id).collect::<Vec<_>>())
    };
    let waiting = move || tasks.queue.with(|q| q.as_ref().map(|q| q.queued.clone()).unwrap_or_default());
    let any_waiting = move || !waiting().is_empty() || !rows(true)().is_empty();
    let none_running = move || tasks.count() == 0;
    view! {
        <ScrollView width=300 shrink=0.0 a11y_label="Task Activity">
            <Column padding=Spacing::Md gap=Spacing::Lg>
                <Column gap=Spacing::Md>
                    {section("Active Tasks")}
                    <Show when=none_running>{caption("Nothing running in the background right now.")}</Show>
                    <Show when=move || tasks.indexing.with(Option::is_some)>{indexing(tasks)}</Show>
                    // Again for each run; what changes in one is followed inside.
                    <For each=move || running().map(|r| r.info.operation_id).into_iter().collect::<Vec<_>>()
                        key=|id: &String| id.clone() let:_id>
                        {backup(tasks, stopping)}
                    </For>
                    <For each=rows(false) key=|id: &String| id.clone() let:id>{operation(tasks, stopping, id)}</For>
                    <Show when=move || tasks.refreshing_all.with(Option::is_some) || tasks.activity.with(|a| a.stats_refreshing() > 0)>
                        {stats(tasks)}
                    </Show>
                </Column>
                <Show when=any_waiting>
                    <Column gap=Spacing::Sm>
                        {section("Up Next")}
                        <For each=waiting key=|r: &QueuedView| r.info.operation_id.clone() let:run>
                            {queued_backup(run, stopping)}
                        </For>
                        <For each=rows(true) key=|id: &String| id.clone() let:id>{operation(tasks, stopping, id)}</For>
                    </Column>
                </Show>
                <Column gap=Spacing::Sm>
                    {section("Upcoming Tasks")}
                    <Show when=move || tasks.upcoming.with(Vec::is_empty)>{caption("No enabled schedules due.")}</Show>
                    <For each=tasks.upcoming key=|u: &Upcoming| (u.schedule.clone(), u.plans.clone(), u.at) let:next>
                        {upcoming(tasks, next)}
                    </For>
                </Column>
                <Column gap=Spacing::Sm>
                    {section("Recent Logs")}
                    <Show when=move || tasks.recent.with(Vec::is_empty)>{caption("No backups have run yet.")}</Show>
                    <For each=tasks.recent key=|e: &BackupHistoryEntry| e.id.clone() let:entry>{recent(tasks, entry)}</For>
                </Column>
            </Column>
        </ScrollView>
    }
}

fn section(title: &'static str) -> Text {
    Text::new(title).text_style(TextStyle::Headline)
}

/// Marks `key` as stopping and asks for it. If asking fails nothing stops, so it can be asked again.
fn stop(stopping: Stopping, key: String, ask: impl Future<Output = Result<(), String>> + 'static) {
    stopping.update(|s| {
        s.insert(key.clone());
    });
    spawn_local(async move {
        if ask.await.is_err() {
            stopping.update(|s| {
                s.remove(&key);
            });
        }
    });
}

fn is_stopping(stopping: Stopping, key: &str) -> bool {
    stopping.with(|s| s.contains(key))
}

/// A task: its title, a button to stop it, how far it is, and what it's doing.
fn task(
    title: impl IntoValue<String>,
    action: impl Children,
    fraction: impl Fn() -> Option<f64> + Clone + 'static,
    status: impl IntoValue<String>,
) -> impl View {
    let title = title.into_value();
    let known = fraction.clone();
    Column::new().gap(Spacing::Xs).children((
        Row::new().gap(Spacing::Sm).align(Align::Center).children((
            Text::new(title.clone()).max_lines(1).tooltip(title.clone()).grow(1.0).shrink(1.0).basis(0),
            Row::new().children(action),
        )),
        Progress::new(title)
            .value(move || fraction().unwrap_or(0.0))
            .indeterminate(move || known().is_none()),
        caption(status),
    ))
}

fn indexing(tasks: Tasks) -> impl View {
    let progress = move || tasks.indexing.get().map_or((0, 0), |p| (p.cached, p.total));
    let fraction = move || {
        let (cached, total) = progress();
        Some(cached as f64 / total.max(1) as f64)
    };
    let status = move || {
        let (cached, total) = progress();
        format!("{} / {} indexed", format::count(cached), format::count(total))
    };
    task("Indexing snapshots", (), fraction, status)
}

fn backup(tasks: Tasks, stopping: Stopping) -> impl View {
    let run = computed(move || {
        let run = tasks.queue.with(|q| q.as_ref().and_then(|q| q.running.clone()));
        run.map(|RunningView { info, phase, .. }| (info.operation_id, info.plan_name, phase))
    });
    let phase = move || run.with(|r| r.as_ref().map(|r| r.2));
    // By phase too, so a Stop during the backup doesn't disable Skip Retention later.
    let key = move || run.with(|r| r.as_ref().map(|(id, _, phase)| format!("{id}:{phase:?}")).unwrap_or_default());
    let progress = move || {
        let id = run.with(|r| r.as_ref().map(|r| r.0.clone()));
        tasks.backup_progress.with(|p| p.as_ref().filter(|(of, _)| Some(of) == id.as_ref()).map(|(_, p)| p.clone()))
    };
    let ask = move || {
        if let Some((id, _, _)) = run.get_untracked() {
            stop(stopping, untrack(key), call(move |c| {
                c.cancel_backup(id);
                Ok(())
            }));
        }
    };
    let can_ask = move || !is_stopping(stopping, &key());
    let actions = (
        Show::new(
            move || phase() == Some(RunPhase::Backup),
            move || icon_button(icons::stop(), "Stop").enabled(can_ask).on_click(ask),
        ),
        Show::new(
            move || phase() == Some(RunPhase::WaitingForRepo),
            move || Button::new("Skip Retention").enabled(can_ask).on_click(ask),
        ),
    );
    let fraction = move || match progress().and_then(|p| p.percent_done) {
        Some(done) => Some(done),
        None if phase() == Some(RunPhase::Backup) => Some(0.0),
        None => Some(1.0),
    };
    let status = move || match phase() {
        Some(RunPhase::Retention) => "Applying retention rules…".into(),
        Some(RunPhase::WaitingForRepo) => "Waiting for the repository to be free…".into(),
        _ if is_stopping(stopping, &key()) => "Stopping…".into(),
        _ => progress().map_or_else(|| "Starting…".into(), |p| files_done(p.items_done, p.items_total)),
    };
    task(move || run.with(|r| r.as_ref().map(|r| r.1.clone()).unwrap_or_default()), actions, fraction, status)
}

pub fn files_done(done: Option<u64>, total: Option<u64>) -> String {
    format!("{} / {} files", format::count(done.unwrap_or(0)), format::count(total.unwrap_or(0)))
}

fn operation(tasks: Tasks, stopping: Stopping, id: String) -> impl View {
    let find = {
        let id = id.clone();
        computed(move || tasks.activity.with(|a| a.operations.iter().find(|op| op.id == id).cloned()))
    };
    let title = move || {
        let Some(op) = find.get() else { return String::new() };
        let repo = tasks.repo_names.with(|names| names.get(&op.repo_id).cloned());
        let of = |what: &str| repo.as_ref().map_or_else(|| what.to_owned(), |repo| format!("{what} — {repo}"));
        match op.kind {
            TaskKind::Index => match &op.target {
                Some(snapshot) => of(&format!("Indexing snapshot {}", &snapshot[..snapshot.len().min(8)])),
                None => of("Indexing snapshots"),
            },
            TaskKind::Mirror => repo.map_or_else(|| "Mirroring".into(), |repo| format!("Mirroring to {repo}")),
            TaskKind::Prune => "Pruning repositories".into(),
            TaskKind::PurgeCheck => of("Checking excluded files"),
            TaskKind::Purge => of("Purging excluded files"),
            TaskKind::Cleanup => "Cleaning up cache".into(),
            _ => of("Applying retention rules"),
        }
    };
    let action = {
        let op = find.get_untracked();
        let id = id.clone();
        op.filter(can_stop).map(|op| {
            let key = id.clone();
            icon_button(icons::stop(), "Stop")
                .enabled(move || !is_stopping(stopping, &key))
                .on_click(move || stop_operation(stopping, op.kind, id.clone()))
        })
    };
    let status = move || {
        let Some(op) = find.get() else { return String::new() };
        if is_stopping(stopping, &op.id) { "Stopping…".into() } else { status_of(&op) }
    };
    let fraction = move || {
        let op = find.get()?;
        if op.queued {
            return Some(0.0);
        }
        if op.label.as_deref() == Some("prune") { None } else { op.fraction() }
    };
    task(title, action, fraction, status)
}

/// A single snapshot's index and a retention run can't be stopped; a purge is stopped from its
/// own dialog, which is always up while it runs.
fn can_stop(op: &Operation) -> bool {
    op.is_index_batch() || matches!(op.kind, TaskKind::Mirror | TaskKind::Prune | TaskKind::Cleanup)
}

fn stop_operation(stopping: Stopping, kind: TaskKind, id: String) {
    let key = id.clone();
    match kind {
        TaskKind::Index => stop(stopping, key, call(move |c| c.cancel_index_batch(id))),
        TaskKind::Mirror => stop(stopping, key, call(move |c| c.cancel_mirror(id))),
        TaskKind::Prune => stop(stopping, key, run(|c| async move { c.cancel_prune().await })),
        TaskKind::Cleanup => stop(stopping, key, run(|c| async move { c.stop_cleanup().await })),
        _ => {}
    }
}

fn status_of(op: &Operation) -> String {
    if op.queued {
        return "Queued".into();
    }
    let of = |what: &str| format!("{} / {} {what}", format::count(op.done), format::count(op.total));
    match (op.kind, op.total) {
        (TaskKind::Cleanup, _) => format!("{} orphaned entries removed", format::count(op.done)),
        (TaskKind::Purge, _) if op.label.as_deref() == Some("prune") => "Reclaiming space…".into(),
        (TaskKind::Prune, 0) => "Pruning…".into(),
        (TaskKind::Purge | TaskKind::PurgeCheck, 0) => "Preparing…".into(),
        (TaskKind::Mirror, _) => "Mirroring…".into(),
        (_, 0) => String::new(),
        (TaskKind::Prune, _) => of("repos"),
        _ => of("snapshots"),
    }
}

/// The repositories being refreshed: how far along all of them are, or how many at once.
fn stats(tasks: Tasks) -> impl View {
    let title = move || match tasks.refreshing_all.get() {
        Some((done, total)) => format!("Refreshing stats — {} of {total} repositories", done + 1),
        None => {
            let n = tasks.activity.with(|a| a.stats_refreshing()) as u64;
            format!("Refreshing stats — {}", format::plural_of(n, "repository", "repositories"))
        }
    };
    let fraction = move || tasks.refreshing_all.get().map(|(done, total)| done as f64 / total.max(1) as f64);
    task(title, (), fraction, "")
}

fn queued_backup(run: QueuedView, stopping: Stopping) -> impl View {
    let (id, key) = (run.info.operation_id.clone(), format!("{}:queued", run.info.operation_id));
    let (shown, asked) = (key.clone(), key.clone());
    Row::new().gap(Spacing::Sm).align(Align::Center).children((
        one_line(run.info.plan_name).grow(1.0).basis(0),
        caption(move || if is_stopping(stopping, &shown) { "Stopping…" } else { "Queued" }.to_owned()),
        icon_button(icons::stop(), "Stop").enabled(move || !is_stopping(stopping, &asked)).on_click(move || {
            let id = id.clone();
            stop(stopping, key.clone(), call(move |c| {
                c.cancel_backup(id);
                Ok(())
            }));
        }),
    ))
}

fn upcoming(tasks: Tasks, next: Upcoming) -> impl View {
    let plans = if next.plans.is_empty() { "No plans".to_owned() } else { next.plans.join(", ") };
    let all = format::capped_lines(&next.plans, 5);
    let when = move || {
        tasks.minute.get();
        let when = if format::is_overdue(Some(next.at)) { "Running soon".into() } else { format::relative(next.at) };
        format!("{plans} · {when}")
    };
    Column::new().children((one_line(next.schedule), caption(when).max_lines(1).tooltip(all)))
}

/// How a run went, as its icon, colour and word.
pub fn verdict(entry: &BackupHistoryEntry) -> (&'static str, Color, &'static str) {
    match &entry.error {
        Some(error) if error == CANCELLED_BACKUP_ERROR => (icons::cancelled(), Color::SecondaryLabel, "Cancelled"),
        Some(_) => (icons::error(), Color::Error, "Failed"),
        None if entry.missing_source_count > 0 => (icons::warning(), Color::Warning, "Incomplete"),
        None if entry.warning_count > 0 => (icons::warning(), Color::Warning, "Completed with warnings"),
        None => (icons::ok(), Color::Success, "Completed"),
    }
}

fn recent(tasks: Tasks, entry: BackupHistoryEntry) -> impl View {
    let (icon, color, word) = verdict(&entry);
    let failed = entry.error.clone().filter(|e| e != CANCELLED_BACKUP_ERROR).unwrap_or_default();
    let name = entry.plan_name.clone().unwrap_or_else(|| "Manual".into());
    let when = move || {
        tasks.minute.get();
        format!("{word}, {}", format::relative(entry.started_at))
    };
    Row::new().gap(Spacing::Sm).children((
        Icon::new(icon).color(color).label(word),
        Column::new().grow(1.0).shrink(1.0).basis(0).children((
            one_line(format!("{name} · {}", format::bytes(entry.bytes_added))),
            caption(when).tooltip(failed),
        )),
    ))
}
