//! What's running, kept up to date from the core's events whichever page shows.

use std::collections::HashMap;
use std::time::Duration;

use mitsuami::prelude::*;
use resty_core::types::{BackupHistoryEntry, IndexProgress, QueueSnapshot, RunResult, TaskKind, TaskPhase, TaskProgress};

use super::backend::{call, listen, run};
use crate::host::Event;
use crate::logic::activity::{Activity, add_result, is_newer};

#[derive(Debug, Clone, PartialEq)]
pub struct Upcoming {
    pub schedule: String,
    pub plans: Vec<String>,
    pub at: i64,
}

#[derive(Clone, Copy)]
pub struct Tasks {
    pub activity: Signal<Activity>,
    /// The backup lane: what's running, and what waits behind it.
    pub queue: Signal<Option<QueueSnapshot>>,
    /// The last progress heard, and the run it's of.
    pub backup_progress: Signal<Option<(String, TaskProgress)>>,
    pub results: Signal<Vec<RunResult>>,
    /// Background indexing, while it's on and behind.
    pub indexing: Signal<Option<IndexProgress>>,
    /// "Refresh Stats" over every repository: how many are done, of how many.
    pub refreshing_all: Signal<Option<(usize, usize)>>,
    pub upcoming: Signal<Vec<Upcoming>>,
    pub recent: Signal<Vec<BackupHistoryEntry>>,
    pub repo_names: Signal<HashMap<String, String>>,
    /// Changes every minute, so times like "3 hours ago" stay true.
    pub minute: Signal<u64>,
    /// The panel shows.
    pub shown: Signal<bool>,
}

impl Store for Tasks {
    fn create() -> Tasks {
        let tasks = Tasks {
            activity: signal(Activity::default()),
            queue: signal(None),
            backup_progress: signal(None),
            results: signal(Vec::new()),
            indexing: signal(None),
            refreshing_all: signal(None),
            upcoming: signal(Vec::new()),
            recent: signal(Vec::new()),
            repo_names: signal(HashMap::new()),
            minute: signal(0),
            shown: signal(false),
        };
        listen(move |event| tasks.hear(event));
        tasks.reload();
        spawn_local(async move {
            loop {
                sleep(Duration::from_secs(60)).await;
                tasks.minute.update(|n| *n += 1);
            }
        });
        tasks
    }
}

impl Tasks {
    /// Reads again what events only say has changed: at the start, and after unlocking.
    pub fn reload(&self) {
        let tasks = *self;
        self.reload_indexing();
        self.reload_upcoming();
        self.reload_recent();
        self.spawn(async move {
            if let Ok(queue) = call(|c| Ok(c.get_backup_queue())).await {
                tasks.take_queue(queue);
            }
        });
    }

    fn hear(&self, event: &Event) {
        match event {
            Event::Task(ev) => {
                let mut activity = self.activity.get_untracked();
                if activity.apply(ev) {
                    self.name_repo(&ev.repo_id);
                    self.activity.set(activity);
                }
                if let (TaskKind::Backup, TaskPhase::Progress, Some(progress)) = (ev.kind, ev.phase, &ev.progress) {
                    self.backup_progress.set(Some((ev.operation_id.clone(), progress.clone())));
                }
                if ev.kind == TaskKind::Index && matches!(ev.phase, TaskPhase::Finished | TaskPhase::Failed) {
                    self.reload_indexing();
                }
            }
            Event::Queue(queue) => self.take_queue(queue.clone()),
            Event::RunFinished(result) => self.results.update(|results| add_result(results, result.clone())),
            Event::SnapshotsRefreshed(_) => self.reload_indexing(),
            Event::SchedulesChanged => self.reload_upcoming(),
            Event::HistoryUpdated => self.reload_recent(),
            Event::Notify { title, body } => {
                let shown = notify(Notification::new(title.clone()).body(body.clone()));
                // Turned off by the user, or nowhere to show it.
                spawn_local(async move {
                    let _ = shown.await;
                });
            }
            Event::RestoreProgress(_) => {}
        }
    }

    fn take_queue(&self, queue: QueueSnapshot) {
        if self.queue.with_untracked(|current| is_newer(current.as_ref(), &queue)) {
            self.queue.set(Some(queue));
        }
    }

    /// Events carry a repository's id only.
    fn name_repo(&self, id: &str) {
        if id.is_empty() || self.repo_names.with_untracked(|names| names.contains_key(id)) {
            return;
        }
        let names = self.repo_names;
        self.spawn(async move {
            if let Ok(repos) = call(|c| c.list_repos()).await {
                names.set(repos.into_iter().map(|r| (r.id, r.name)).collect());
            }
        });
    }

    fn reload_indexing(&self) {
        let indexing = self.indexing;
        self.spawn(async move {
            let progress = match call(|c| c.get_auto_indexing()).await {
                Ok(true) => run(|c| async move { c.get_index_progress().await }).await.ok(),
                _ => None,
            };
            indexing.set(progress.filter(|p| p.total > p.cached));
        });
    }

    fn reload_upcoming(&self) {
        let upcoming = self.upcoming;
        self.spawn(async move {
            let Ok((schedules, plans)) = call(|c| Ok((c.list_schedules()?, c.list_backup_plans()?))).await else {
                return;
            };
            let name = |id: &String| plans.iter().find(|p| p.id == *id).map_or_else(|| id.clone(), |p| p.name.clone());
            let mut next: Vec<Upcoming> = schedules
                .iter()
                .filter(|s| s.enabled)
                .filter_map(|s| {
                    let plans = s.plan_ids.iter().map(name).collect();
                    s.next_run_at.map(|at| Upcoming { schedule: s.name.clone(), plans, at })
                })
                .collect();
            next.sort_by_key(|u| u.at);
            next.truncate(3);
            upcoming.set(next);
        });
    }

    fn reload_recent(&self) {
        let recent = self.recent;
        self.spawn(async move {
            if let Ok(mut entries) = call(|c| c.list_backup_history()).await {
                entries.truncate(3);
                recent.set(entries);
            }
        });
    }

    /// How many tasks run or wait, for the panel's button. Refreshing every repository's stats
    /// is one task, though each repository's refresh is an operation too.
    pub fn count(&self) -> usize {
        let queue = self.queue.with(|q| q.as_ref().map_or(0, |q| usize::from(q.running.is_some()) + q.queued.len()));
        let (rows, stats) = self.activity.with(|a| (a.rows().len(), a.stats_refreshing()));
        let stats = if self.refreshing_all.with(Option::is_some) { 1 } else { stats };
        queue + rows + stats + usize::from(self.indexing.with(Option::is_some))
    }

    /// Refreshes every repository's stats, one after another: each is a restic process.
    pub fn refresh_all_stats(&self, repo_ids: Vec<String>) {
        if self.refreshing_all.with_untracked(Option::is_some) {
            return;
        }
        let refreshing = self.refreshing_all;
        self.spawn(async move {
            let total = repo_ids.len();
            for (done, id) in repo_ids.into_iter().enumerate() {
                refreshing.set(Some((done, total)));
                // A failure is marked on the repository, from its event.
                let _ = run(|c| async move { c.refresh_repo_stats(id).await }).await;
            }
            refreshing.set(None);
        });
    }
}
