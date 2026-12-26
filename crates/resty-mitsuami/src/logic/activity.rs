//! What's running in the background, from the `task` events (`src/lib/activity.tsx`).
//!
//! The web frontend has a reducer per kind of operation. Every kind has the same life (queued,
//! started, progress, over), so here one list of operations follows them all, and the panel
//! picks out the kinds it shows.

use std::collections::VecDeque;

use resty_core::types::{QueueSnapshot, RunResult, TaskEvent, TaskKind, TaskOrigin, TaskPhase};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Operation {
    pub id: String,
    pub kind: TaskKind,
    pub repo_id: String,
    /// The snapshot indexed, or the plan purged or applied; `None` for an "Index All" batch.
    pub target: Option<String>,
    /// Waiting for its turn behind another.
    pub queued: bool,
    pub done: u64,
    /// 0 while unknown.
    pub total: u64,
    /// The repository a prune-all is on, or `prune` for a purge reclaiming space.
    pub label: Option<String>,
}

impl Operation {
    /// How far along, from 0 to 1; `None` while there's nothing to measure.
    pub fn fraction(&self) -> Option<f64> {
        (self.total > 0).then(|| (self.done as f64 / self.total as f64).min(1.0))
    }

    /// "Index All": one operation over many snapshots, each of which is an operation too.
    pub fn is_index_batch(&self) -> bool {
        self.kind == TaskKind::Index && self.target.is_none()
    }
}

/// How an operation ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum End {
    Finished,
    Cancelled,
    Failed(String),
}

#[derive(Debug, Clone, Default)]
pub struct Activity {
    pub operations: Vec<Operation>,
    /// Repositories whose last stats refresh failed.
    pub stats_failed: Vec<String>,
    ended: VecDeque<(Operation, End)>,
}

/// Enough for any dialog still waiting for its operation's end.
const ENDED_KEPT: usize = 50;

/// The operations the panel or a dialog shows. Restore, copy and the like have dialogs that stay
/// open until they're done, and background indexing has its own total (`Core::get_index_progress`).
/// A snapshot's own stats are read by the dialog that asked, not marked on its repository.
fn is_tracked(ev: &TaskEvent) -> bool {
    match ev.kind {
        TaskKind::Index => ev.origin == TaskOrigin::Manual,
        TaskKind::Stats => ev.target_id.is_none(),
        TaskKind::Prune
        | TaskKind::Purge
        | TaskKind::PurgeCheck
        | TaskKind::Cleanup
        | TaskKind::Mirror
        | TaskKind::Retention => true,
        _ => false,
    }
}

impl Activity {
    /// Follows one event. False if it changed nothing.
    pub fn apply(&mut self, ev: &TaskEvent) -> bool {
        if !is_tracked(ev) {
            return false;
        }
        let at = self.operations.iter().position(|op| op.id == ev.operation_id);
        match ev.phase {
            TaskPhase::Pending | TaskPhase::Started => {
                let queued = ev.phase == TaskPhase::Pending;
                if ev.kind == TaskKind::Stats {
                    self.stats_failed.retain(|id| *id != ev.repo_id);
                }
                match at {
                    Some(at) => self.operations[at].queued = queued,
                    None => self.operations.push(Operation {
                        id: ev.operation_id.clone(),
                        kind: ev.kind,
                        repo_id: ev.repo_id.clone(),
                        target: ev.target_id.clone(),
                        queued,
                        done: 0,
                        total: 0,
                        label: None,
                    }),
                }
                true
            }
            TaskPhase::Progress => {
                let (Some(at), Some(progress)) = (at, &ev.progress) else { return false };
                let op = &mut self.operations[at];
                op.done = progress.items_done.unwrap_or(op.done);
                op.total = progress.items_total.unwrap_or(op.total);
                if progress.label.is_some() {
                    op.label.clone_from(&progress.label);
                }
                true
            }
            // The Stop button that asked shows it.
            TaskPhase::Cancelling => false,
            TaskPhase::Finished | TaskPhase::Cancelled | TaskPhase::Failed => {
                let Some(at) = at else { return false };
                let op = self.operations.remove(at);
                let end = match ev.phase {
                    TaskPhase::Finished => End::Finished,
                    TaskPhase::Cancelled => End::Cancelled,
                    _ => End::Failed(ev.error.clone().unwrap_or_else(|| "The operation failed.".into())),
                };
                if op.kind == TaskKind::Stats && matches!(end, End::Failed(_)) {
                    self.stats_failed.push(op.repo_id.clone());
                }
                self.ended.push_back((op, end));
                if self.ended.len() > ENDED_KEPT {
                    self.ended.pop_front();
                }
                true
            }
        }
    }

    pub fn of_kind(&self, kind: TaskKind) -> impl Iterator<Item = &Operation> {
        self.operations.iter().filter(move |op| op.kind == kind)
    }

    pub fn is_refreshing_stats(&self, repo_id: &str) -> bool {
        self.of_kind(TaskKind::Stats).any(|op| op.repo_id == repo_id)
    }

    /// How the operation ended, once it has.
    pub fn end_of(&self, operation_id: &str) -> Option<&End> {
        self.ended.iter().find(|(op, _)| op.id == operation_id).map(|(_, end)| end)
    }

    /// The operation of this kind that last ended for `target`, and how.
    pub fn last_end(&self, kind: TaskKind, target: &str) -> Option<(&str, &End)> {
        let is_it = |op: &Operation| op.kind == kind && op.target.as_deref() == Some(target);
        self.ended.iter().rev().find(|(op, _)| is_it(op)).map(|(op, end)| (op.id.as_str(), end))
    }

    /// The operations worth a row. A batch's own snapshots look just like a single "Index
    /// Snapshot", so those of a repository with a batch are left to its row, and stats refreshes
    /// share one.
    pub fn rows(&self) -> Vec<Operation> {
        let batched = |repo: &str| self.operations.iter().any(|op| op.is_index_batch() && op.repo_id == repo);
        let shows = |op: &&Operation| match op.kind {
            TaskKind::Stats => false,
            TaskKind::Index => op.is_index_batch() || !batched(&op.repo_id),
            _ => true,
        };
        self.operations.iter().filter(shows).cloned().collect()
    }

    /// How many repositories' stats are being refreshed.
    pub fn stats_refreshing(&self) -> usize {
        let mut repos: Vec<&str> = self.of_kind(TaskKind::Stats).map(|op| op.repo_id.as_str()).collect();
        repos.sort_unstable();
        repos.dedup();
        repos.len()
    }
}

/// Whichever snapshot of the backup lane is newer: one read on demand can come after a live one.
pub fn is_newer(current: Option<&QueueSnapshot>, next: &QueueSnapshot) -> bool {
    current.is_none_or(|current| next.revision > current.revision)
}

/// This plan's run in the lane, running or waiting.
pub fn plan_run(queue: &QueueSnapshot, plan_id: &str) -> Option<String> {
    let running = queue.running.iter().map(|r| &r.info);
    let mut runs = running.chain(queue.queued.iter().map(|q| &q.info));
    runs.find(|run| run.plan_id == plan_id).map(|run| run.operation_id.clone())
}

const RESULTS_KEPT: usize = 20;

/// Keeps the latest results, for dialogs opened on a run that's over.
pub fn add_result(results: &mut Vec<RunResult>, result: RunResult) {
    results.retain(|r| r.operation_id != result.operation_id);
    results.push(result);
    if results.len() > RESULTS_KEPT {
        results.remove(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn event(kind: &str, phase: &str, id: &str, target: Option<&str>) -> TaskEvent {
        serde_json::from_value(json!({
            "operationId": id, "kind": kind, "phase": phase, "repoId": "repo", "targetId": target,
            "origin": "manual", "at": 0
        }))
        .unwrap()
    }

    fn progress(kind: &str, id: &str, done: u64, total: u64, label: Option<&str>) -> TaskEvent {
        let mut ev = event(kind, "progress", id, None);
        ev.progress = serde_json::from_value(json!({ "itemsDone": done, "itemsTotal": total, "label": label })).ok();
        ev
    }

    fn after(events: &[TaskEvent]) -> Activity {
        let mut activity = Activity::default();
        for ev in events {
            activity.apply(ev);
        }
        activity
    }

    #[test]
    fn an_operation_queues_runs_advances_and_ends() {
        let mut a = after(&[event("index", "pending", "b", None)]);
        assert!(a.operations[0].queued && a.operations[0].is_index_batch());
        a.apply(&event("index", "started", "b", None));
        assert!(!a.operations[0].queued);
        assert_eq!(a.operations[0].fraction(), None);
        a.apply(&progress("index", "b", 1, 4, None));
        assert_eq!(a.operations[0].fraction(), Some(0.25));
        assert_eq!(a.end_of("b"), None);
        a.apply(&event("index", "finished", "b", None));
        assert!(a.operations.is_empty());
        assert_eq!(a.end_of("b"), Some(&End::Finished));
    }

    #[test]
    fn events_of_unknown_operations_change_nothing() {
        let mut a = after(&[event("mirror", "started", "m", None)]);
        for ev in [
            event("mirror", "finished", "other", None),
            progress("mirror", "other", 1, 2, None),
            event("mirror", "cancelling", "m", None),
            event("backup", "started", "x", Some("plan")),
            event("restore", "started", "x", None),
        ] {
            assert!(!a.apply(&ev), "{ev:?}");
        }
        assert_eq!(a.operations.len(), 1);
    }

    #[test]
    fn background_indexing_and_a_snapshots_own_stats_arent_operations() {
        let mut background = event("index", "started", "i", Some("snap"));
        background.origin = TaskOrigin::Background;
        let a = after(&[background, event("stats", "started", "s", Some("snap"))]);
        assert!(a.operations.is_empty());
    }

    #[test]
    fn a_failed_refresh_is_marked_until_the_next_try() {
        let mut a = after(&[event("stats", "started", "1", None), event("stats", "failed", "1", None)]);
        assert_eq!(a.stats_failed, ["repo"]);
        assert!(!a.is_refreshing_stats("repo"));
        a.apply(&event("stats", "started", "2", None));
        assert!(a.stats_failed.is_empty() && a.is_refreshing_stats("repo"));
        a.apply(&event("stats", "cancelled", "2", None));
        assert!(a.stats_failed.is_empty());
    }

    #[test]
    fn refreshes_of_one_repository_count_once_and_have_no_rows() {
        let a = after(&[event("stats", "started", "1", None), event("stats", "started", "2", None)]);
        assert_eq!(a.stats_refreshing(), 1);
        assert!(a.rows().is_empty());
    }

    #[test]
    fn a_batchs_own_snapshots_are_left_to_its_row() {
        let snapshot = event("index", "started", "s", Some("snap"));
        assert_eq!(after(std::slice::from_ref(&snapshot)).rows().len(), 1);
        for phase in ["pending", "started"] {
            let rows = after(&[event("index", phase, "b", None), snapshot.clone()]).rows();
            assert_eq!(rows.iter().map(|op| op.id.as_str()).collect::<Vec<_>>(), ["b"]);
        }
    }

    #[test]
    fn mirrors_into_one_repository_stay_apart() {
        let mut a = after(&[event("mirror", "started", "1", None), event("mirror", "pending", "2", None)]);
        a.apply(&event("mirror", "cancelled", "1", None));
        assert_eq!(a.operations.len(), 1);
        assert_eq!((a.end_of("1"), a.end_of("2")), (Some(&End::Cancelled), None));
    }

    #[test]
    fn a_prunes_label_stays_until_the_next() {
        let a = after(&[
            event("prune", "started", "p", None),
            progress("prune", "p", 0, 2, Some("Home")),
            progress("prune", "p", 1, 2, None),
        ]);
        assert_eq!(a.operations[0].label.as_deref(), Some("Home"));
    }

    #[test]
    fn the_last_end_is_by_kind_and_target() {
        let mut failed = event("retention", "failed", "2", Some("plan"));
        failed.error = Some("locked".into());
        let a = after(&[
            event("retention", "started", "1", Some("plan")),
            event("retention", "finished", "1", Some("plan")),
            event("retention", "started", "2", Some("plan")),
            failed,
        ]);
        assert_eq!(a.last_end(TaskKind::Retention, "plan"), Some(("2", &End::Failed("locked".into()))));
        assert_eq!(a.last_end(TaskKind::Retention, "other"), None);
        assert_eq!(a.last_end(TaskKind::Purge, "plan"), None);
    }

    fn queue(revision: u64) -> QueueSnapshot {
        let run = |id: &str, plan: &str| json!({ "operationId": id, "planId": plan, "planName": plan, "repoId": "r", "origin": "manual", "scheduleId": null });
        let mut running = run("1", "a");
        running["phase"] = json!("backup");
        running["startedAt"] = json!(0);
        let mut queued = run("2", "b");
        queued["priority"] = json!(true);
        serde_json::from_value(json!({ "revision": revision, "running": running, "queued": [queued] })).unwrap()
    }

    #[test]
    fn only_a_newer_queue_is_taken() {
        assert!(is_newer(None, &queue(0)));
        assert!(is_newer(Some(&queue(1)), &queue(2)));
        assert!(!is_newer(Some(&queue(2)), &queue(2)));
        assert!(!is_newer(Some(&queue(2)), &queue(1)));
    }

    #[test]
    fn a_plans_run_is_found_running_or_waiting() {
        assert_eq!(plan_run(&queue(1), "a").as_deref(), Some("1"));
        assert_eq!(plan_run(&queue(1), "b").as_deref(), Some("2"));
        assert_eq!(plan_run(&queue(1), "c"), None);
    }

    #[test]
    fn old_results_are_let_go() {
        let result = |id: usize| -> RunResult {
            serde_json::from_value(json!({
                "operationId": id.to_string(), "planId": "p", "status": "completed", "outcome": null, "error": null,
                "retentionError": null
            }))
            .unwrap()
        };
        let mut results = Vec::new();
        for id in 0..25 {
            add_result(&mut results, result(id));
        }
        add_result(&mut results, result(24));
        assert_eq!(results.len(), RESULTS_KEPT);
        assert_eq!(results[0].operation_id, "5");
    }
}
