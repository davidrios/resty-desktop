//! Indexing every snapshot of a repository, to search and browse them at once. One batch runs
//! at a time, in the background, so the dialog can be closed.

use mitsuami::prelude::*;
use resty_core::types::{INDEX_BATCH_ALREADY_ACTIVE_ERROR, Repository};

use crate::logic::activity::{End, Operation};
use crate::logic::format;
use crate::state::activity::Tasks;
use crate::state::backend::{call, run};
use crate::ui::{caption, dialog, dialog_buttons, outcome, swap};

#[derive(Clone, PartialEq, Eq, Hash)]
enum Stage {
    Starting,
    NothingToDo,
    Queued,
    Running,
    /// How many of its snapshots are indexed now, of how many.
    Ended { indexed: usize, of: usize, stopped: bool },
    Failed(String),
}

/// The batch of a repository, queued or running. There's one at most.
pub fn batch_of(tasks: Tasks, repo_id: &str) -> Option<Operation> {
    tasks.activity.with(|a| a.operations.iter().find(|op| op.is_index_batch() && op.repo_id == repo_id).cloned())
}

pub fn index_all_dialog(subject: Signal<Option<Repository>>) -> impl View {
    dialog(|_: &Repository| "Index All Snapshots".into(), subject, || false, move |repo| {
        let tasks = use_store::<Tasks>();
        let settled = signal(None::<Stage>);
        let targets = signal(Vec::<String>::new());
        let current = {
            let id = repo.id.clone();
            computed(move || batch_of(tasks, &id))
        };
        // Before the batch starts, so even one that's over at once is seen to end.
        let id = repo.id.clone();
        watch(
            move || current.with(|op| op.as_ref().map(|op| op.id.clone())),
            move |now, before| {
                if let (None, Some(ended)) = (now, before) {
                    count_indexed(tasks, id.clone(), ended.clone(), targets, settled);
                }
            },
        );
        start(repo.id, targets, settled);
        let stage = move || {
            settled.get().unwrap_or_else(|| match current.get() {
                Some(op) if op.queued => Stage::Queued,
                Some(_) => Stage::Running,
                None => Stage::Starting,
            })
        };
        let stop = move || {
            if let Some(op) = current.get_untracked() {
                spawn_local(async move {
                    // If it can't be asked, it goes on, and the dialog with it.
                    let _ = call(move |c| c.cancel_index_batch(op.id)).await;
                });
            }
        };
        swap(stage, move |stage| {
            let close = || Button::new("Close").role(ButtonRole::Cancel).on_click(move || subject.set(None));
            let column = Column::new().gap(Spacing::Md);
            match stage {
                Stage::Starting => column.children((Text::new("Starting…"), Progress::new("Starting"), dialog_buttons(close()))),
                Stage::NothingToDo => column.children((Text::new("All snapshots are already indexed."), dialog_buttons(close()))),
                Stage::Queued => column.children((
                    Text::new("Queued — waiting for other indexing to finish…"),
                    caption(
                        "Only one repository is indexed at a time. This batch will start automatically as soon as the one \
                         ahead of it finishes.",
                    ),
                    dialog_buttons((Button::new("Stop").on_click(stop), close())),
                )),
                Stage::Running => {
                    let done = move || current.with(|op| op.as_ref().map_or((0, 0), |op| (op.done, op.total)));
                    column.children((
                        Text::new(move || format!("Indexing {} of {} snapshots…", done().0, done().1)),
                        Progress::new("Indexing").value(move || done().0 as f64 / done().1.max(1) as f64),
                        caption(
                            "Snapshots are indexed one at a time. You can close this and keep browsing — indexing \
                             continues in the background.",
                        ),
                        dialog_buttons((Button::new("Stop").on_click(stop), close())),
                    ))
                }
                Stage::Ended { indexed, of, stopped: true } => column.children((
                    Text::new(format!("Stopped after {indexed} of {of} snapshots.")),
                    caption("The remaining snapshots were not indexed. You can resume later from this repository."),
                    dialog_buttons(close()),
                )),
                Stage::Ended { indexed, of, stopped: false } => {
                    let failed = of - indexed;
                    let retry = (failed > 0).then(|| {
                        caption(format!("{failed} failed and can be retried individually from the Snapshots page."))
                    });
                    column.children((
                        outcome(failed == 0, "Indexing complete"),
                        Text::new(format!("Indexed {indexed} of {}.", format::plural(of as u64, "snapshot"))),
                        retry,
                        dialog_buttons(close()),
                    ))
                }
                Stage::Failed(e) => column.children((outcome(false, "Failed to start indexing"), Text::new(e), dialog_buttons(close()))),
            }
        })
    })
}

/// Starts a batch over what isn't indexed, or follows the one there is.
fn start(repo_id: String, targets: Signal<Vec<String>>, settled: Signal<Option<Stage>>) {
    spawn_local(async move {
        let id = repo_id.clone();
        let found = run(|c| async move {
            if let Some(active) = c.get_active_index_batch(id.clone())? {
                return Ok((active.target_ids, true));
            }
            let status = c.get_snapshot_index_status(id.clone())?;
            let done = |id: &String| matches!(status.get(id).map(String::as_str), Some("complete" | "in_progress"));
            let snapshots = c.list_snapshots(id).await?;
            Ok((snapshots.into_iter().map(|s| s.id).filter(|id| !done(id)).collect::<Vec<_>>(), false))
        })
        .await;
        let started = match found {
            Ok((ids, _)) if ids.is_empty() => return settled.set(Some(Stage::NothingToDo)),
            Ok((ids, active)) => {
                targets.set(ids.clone());
                if active { Ok(()) } else { run(|c| async move { c.index_snapshots_batch(repo_id, ids).await }).await }
            }
            Err(e) => Err(e),
        };
        match started {
            Err(e) if e != INDEX_BATCH_ALREADY_ACTIVE_ERROR => settled.set(Some(Stage::Failed(e))),
            // One started elsewhere meanwhile is as good: it's the one the dialog follows.
            _ => {}
        }
    });
}

/// The batch is over: how much of it got indexed is in the index itself.
fn count_indexed(tasks: Tasks, repo_id: String, operation: String, targets: Signal<Vec<String>>, settled: Signal<Option<Stage>>) {
    let stopped = tasks.activity.with_untracked(|a| matches!(a.end_of(&operation), Some(End::Cancelled)));
    spawn_local(async move {
        let status = call(move |c| c.get_snapshot_index_status(repo_id)).await.unwrap_or_default();
        let targets = targets.get_untracked();
        let indexed = targets.iter().filter(|id| status.get(*id).is_some_and(|s| s == "complete")).count();
        settled.set(Some(Stage::Ended { indexed, of: targets.len(), stopped }));
    });
}
