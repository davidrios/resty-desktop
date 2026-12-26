//! Running a plan. The dialog only watches a run in the core's queue: closing it stops nothing.

use std::time::Duration;

use mitsuami::prelude::*;
use resty_core::types::{BackupPlan, QueueSnapshot, QueuedView, Repository, RetentionSkipReason, RunPhase, RunResult, RunStatus, RunningView, TaskOrigin, has_effective_retention};

use crate::logic::activity::plan_run;
use crate::logic::format;
use crate::logic::plan::{effective_patterns, retention_lines};
use crate::state::activity::Tasks;
use crate::state::backend::{Loaded, call, load};
use crate::ui::{APPEND_ONLY_RETENTION, caption, detail, dialog, dialog_buttons, error_text, files_done, outcome, swap, warnings_list};

/// Where the run is.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Stage {
    /// Not asked for yet.
    Asking,
    /// Asked for, and not in the queue's news yet.
    Starting,
    Queued,
    Running(Phase),
    Over,
}

/// `RunPhase`, as part of a key.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Phase {
    Backup,
    Retention,
    Waiting,
}

pub fn backup_dialog(subject: Signal<Option<BackupPlan>>, repos: Loaded<Vec<Repository>>) -> impl View {
    dialog(|p: &BackupPlan| format!("Backup: {}", p.name), subject, || false, move |plan| {
        let tasks = use_store::<Tasks>();
        let error = signal(String::new());
        let (submitting, stopping) = (signal(false), signal(None::<Stage>));
        // One this plan already has, from here or from a schedule.
        let run = signal(tasks.queue.with_untracked(|q| q.as_ref().and_then(|q| plan_run(q, &plan.id))));
        {
            let id = plan.id.clone();
            effect(move || {
                let there = tasks.queue.with(|q| q.as_ref().and_then(|q| plan_run(q, &id)));
                if run.with_untracked(Option::is_none) && there.is_some() {
                    run.set(there);
                }
            });
        }
        let result = move || run.with(|id| tasks.results.with(|r| r.iter().find(|r| Some(&r.operation_id) == id.as_ref()).cloned()));
        let queue = move || tasks.queue.get();
        let stage = move || {
            let Some(id) = run.get() else { return Stage::Asking };
            if result().is_some() {
                return Stage::Over;
            }
            match queue() {
                Some(QueueSnapshot { running: Some(r), .. }) if r.info.operation_id == id => Stage::Running(match r.phase {
                    RunPhase::Backup => Phase::Backup,
                    RunPhase::Retention => Phase::Retention,
                    RunPhase::WaitingForRepo => Phase::Waiting,
                }),
                Some(q) if q.queued.iter().any(|r| r.info.operation_id == id) => Stage::Queued,
                _ => Stage::Starting,
            }
        };
        // Also "Run Next": a plan a schedule queued moves ahead, under the same id.
        let start = {
            let id = plan.id.clone();
            move || {
                let id = id.clone();
                submitting.set(true);
                error.set(String::new());
                spawn_local(async move {
                    match call(move |c| c.run_backup(id)).await {
                        Ok(id) => run.set(Some(id)),
                        Err(e) => error.set(e),
                    }
                    submitting.set(false);
                });
            }
        };
        let stop = move || {
            let Some(id) = run.get_untracked() else { return };
            stopping.set(Some(untrack(stage)));
            spawn_local(async move {
                let asked = call(move |c| {
                    c.cancel_backup(id);
                    Ok(())
                });
                if let Err(e) = asked.await {
                    // Nothing stopped, so it can be asked again.
                    stopping.set(None);
                    error.set(e);
                }
            });
        };
        let full_access = load(|c| Ok(c.check_full_disk_access().map(|s| !s.supported || s.granted).unwrap_or(true)));
        let close = move || subject.set(None);
        let summary = summary(&plan, &repos.get_untracked());
        let retains = plan.retention.as_ref().is_some_and(has_effective_retention);
        let body = swap(stage, move |stage| {
            let column = Column::new().gap(Spacing::Md);
            let stop_button = move |name: &'static str| {
                let title = move || if stopping.get() == Some(stage) { "Stopping…" } else { name }.to_owned();
                Button::new(title).role(ButtonRole::Destructive).enabled(move || stopping.get() != Some(stage)).on_click(stop)
            };
            let cancel = |name: &str| Button::new(name).role(ButtonRole::Cancel).on_click(close);
            match stage {
                Stage::Asking => {
                    let busy = move || queue().is_some_and(|q| q.running.is_some() || !q.queued.is_empty());
                    let ahead = move || match queue().and_then(|q| q.running) {
                        Some(r) => format!("{} is backing up. This one will be added to the queue.", r.info.plan_name),
                        None => "Other backups are waiting. This one will be added to the queue.".into(),
                    };
                    column.children((
                        Show::new(busy, move || caption(ahead)),
                        error_text(error),
                        dialog_buttons((
                            cancel("Cancel"),
                            Button::new(move || if busy() { "Add to Queue" } else { "Start Backup" }.to_owned())
                                .role(ButtonRole::Default)
                                .enabled(move || !submitting.get())
                                .on_click(start.clone()),
                        )),
                    ))
                }
                Stage::Starting => column.children((Text::new("Starting…"), dialog_buttons(cancel("Close")))),
                Stage::Queued => {
                    let place = move || {
                        let q = queue()?;
                        let at = run.with(|id| q.queued.iter().position(|r| Some(&r.info.operation_id) == id.as_ref()))?;
                        let QueuedView { priority, .. } = q.queued[at];
                        Some((at + usize::from(q.running.is_some()), priority))
                    };
                    let status = move || {
                        let (ahead, priority) = place().unwrap_or((0, true));
                        format!("This plan is already queued{}. {ahead} ahead.", if priority { "" } else { " by a schedule" })
                    };
                    let behind = move || place().is_some_and(|(_, priority)| !priority);
                    let start = start.clone();
                    column.children((
                        Text::new(status),
                        error_text(error),
                        dialog_buttons((
                            stop_button("Remove from Queue"),
                            cancel("Close"),
                            Show::new(behind, move || {
                                Button::new("Run Next").role(ButtonRole::Default).enabled(move || !submitting.get()).on_click(start.clone())
                            }),
                        )),
                    ))
                }
                Stage::Running(phase) => {
                    let by_schedule = move || {
                        queue().and_then(|q| q.running).is_some_and(|r| r.info.origin == TaskOrigin::Scheduler)
                    };
                    let scheduled = untrack(by_schedule);
                    let button = match phase {
                        Phase::Backup if scheduled => Some(stop_button("Stop Scheduled Backup")),
                        Phase::Backup => Some(stop_button("Stop Backup")),
                        Phase::Waiting => Some(stop_button("Skip Retention")),
                        Phase::Retention => None,
                    };
                    column.children((
                        scheduled.then(|| caption("This plan is already running from a schedule.")),
                        progress(tasks, phase),
                        error_text(error),
                        dialog_buttons((button, cancel("Close"))),
                    ))
                }
                Stage::Over => {
                    let result = untrack(result).expect("it's over once there's a result");
                    column.children((
                        verdict(result, retains, full_access.get_untracked()),
                        dialog_buttons(cancel("Close")),
                    ))
                }
            }
        });
        (summary, Separator::new(), body)
    })
}

fn summary(plan: &BackupPlan, repos: &[Repository]) -> impl View + use<> {
    let repo = repos.iter().find(|r| r.id == plan.repo_id).map_or("Unknown repository", |r| &r.name);
    let exclusions = effective_patterns(&plan.excludes);
    let markers = effective_patterns(&plan.exclude_if_present) + usize::from(plan.exclude_caches);
    let rows = [
        ("Repository", Some(repo.to_owned())),
        ("Sources", Some(format::plan_sources(plan))),
        ("Exclusions", (exclusions > 0).then(|| format::plural(exclusions as u64, "rule"))),
        ("Marker files", (markers > 0).then(|| markers.to_string())),
        ("Pack size", plan.pack_size.map(|n| format!("{n} MiB"))),
        // The core passes these to restic on Windows only.
        ("Cloud-only files", (cfg!(windows) && plan.exclude_cloud_files).then(|| "Skipped".into())),
        ("VSS snapshot", (cfg!(windows) && plan.use_fs_snapshot).then(|| "On".into())),
        ("Retention", plan.retention.as_ref().map(retention_lines).filter(|r| !r.is_empty())),
    ];
    let rows: Vec<_> = rows.into_iter().filter_map(|(label, value)| value.map(|value| detail(label, value))).collect();
    Column::new().gap(Spacing::Xs).children(rows)
}

fn progress(tasks: Tasks, phase: Phase) -> impl View {
    // The run's own clock: restic's stops with its last status line.
    let second = signal(0u64);
    spawn_local(async move {
        loop {
            sleep(Duration::from_secs(1)).await;
            second.update(|n| *n += 1);
        }
    });
    let running = move || tasks.queue.with(|q| q.as_ref().and_then(|q| q.running.clone()));
    let now = move || {
        let RunningView { info, .. } = running()?;
        tasks.backup_progress.get().filter(|(id, _)| *id == info.operation_id).map(|(_, p)| p)
    };
    let files = move || match now() {
        Some(p) => files_done(p.items_done, p.items_total),
        None if phase == Phase::Backup => "Starting…".into(),
        None => "Backup saved".into(),
    };
    let time = move || {
        second.get();
        match now().and_then(|p| p.seconds_remaining) {
            Some(left) if phase == Phase::Backup => format!("~{} remaining", format::duration(left)),
            _ => {
                let since = running().map_or(0, |r| format::now() - r.started_at);
                format!("{} elapsed", format::duration(since.max(0) as u64))
            }
        }
    };
    let fraction = move || now().and_then(|p| p.percent_done).unwrap_or(if phase == Phase::Backup { 0.0 } else { 1.0 });
    let doing = move || match phase {
        Phase::Retention => "Applying retention rules…".into(),
        Phase::Waiting => "Waiting for the repository to be free…".into(),
        Phase::Backup => now().and_then(|p| p.current_files?.into_iter().next()).unwrap_or_else(|| "Backing up…".into()),
    };
    Column::new().gap(Spacing::Xs).children((
        Row::new().justify(Justify::SpaceBetween).children((Text::new(files), caption(time))),
        Progress::new("Backup progress").value(fraction),
        caption(doing).max_lines(1).truncation(Truncation::Middle),
    ))
}

/// How it went. `retains` says whether the plan has retention to speak of.
fn verdict(result: RunResult, retains: bool, full_access: bool) -> impl View {
    let column = Column::new().gap(Spacing::Sm);
    let retention = result.retention_error.map(|e| {
        Text::new(format!("Backup succeeded, but retention was not applied: {e}")).color(Color::Error).selectable(true)
    });
    match (result.status, result.outcome) {
        (RunStatus::Cancelled, _) => column.child(Text::new("Backup cancelled.")),
        (RunStatus::Completed, Some(o)) if o.warning_count > 0 => {
            let what = if o.missing_source_count > 0 { "Backup incomplete: source path missing" } else { "Backup completed with warnings" };
            let skipped = o.retention_skipped_reason.filter(|_| retains);
            column.children((
                outcome(false, what),
                caption("A snapshot was saved."),
                warnings_list(&o.warnings, o.warning_count, o.missing_source_count, skipped, full_access),
                retention,
            ))
        }
        (RunStatus::Completed, o) => {
            let append_only = retains && o.is_some_and(|o| o.retention_skipped_reason == Some(RetentionSkipReason::AppendOnly));
            column.children((outcome(true, "Backup completed successfully"), append_only.then(|| caption(APPEND_ONLY_RETENTION)), retention))
        }
        (RunStatus::Failed, _) => column.children((
            outcome(false, "Backup failed"),
            ScrollView::new().max_height(240).child(Text::new(result.error.unwrap_or_default()).selectable(true)),
        )),
    }
}
