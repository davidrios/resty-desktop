//! Applying a plan's retention on its own. It goes on if the dialog is closed.

use mitsuami::prelude::*;
use resty_core::types::{BackupPlan, Repository, TaskKind};

use crate::logic::activity::End;
use crate::logic::plan::retention_lines;
use crate::state::activity::Tasks;
use crate::state::backend::{Loaded, run};
use crate::ui::{caption, detail, dialog, dialog_buttons, outcome, swap, waiting};

#[derive(Clone, PartialEq, Eq, Hash)]
enum Stage {
    Asking,
    Running,
    Done,
    Failed(String),
}

pub fn retention_dialog(subject: Signal<Option<BackupPlan>>, repos: Loaded<Vec<Repository>>) -> impl View {
    dialog(|p: &BackupPlan| format!("Apply Retention: {}", p.name), subject, || false, move |plan| {
        let tasks = use_store::<Tasks>();
        // One that ended before the dialog opened says nothing about this one.
        let earlier = tasks.activity.with_untracked(|a| a.last_end(TaskKind::Retention, &plan.id).map(|(id, _)| id.to_owned()));
        // What the call itself said, for a failure before there was an operation.
        let (asked, answer) = (signal(false), signal(None::<Result<(), String>>));
        let id = plan.id.clone();
        let stage = move || {
            let ended = tasks.activity.with(|a| {
                let (id, end) = a.last_end(TaskKind::Retention, &id)?;
                (Some(id) != earlier.as_deref()).then(|| end.clone())
            });
            let running = tasks.activity.with(|a| a.of_kind(TaskKind::Retention).any(|op| op.target.as_ref() == Some(&id)));
            match (ended, answer.get()) {
                (Some(End::Failed(e)), _) | (_, Some(Err(e))) => Stage::Failed(e),
                (Some(_), _) | (_, Some(Ok(()))) => Stage::Done,
                _ if running || asked.get() => Stage::Running,
                _ => Stage::Asking,
            }
        };
        let repo = repos.get_untracked().into_iter().find(|r| r.id == plan.repo_id);
        let deferred = repo.as_ref().is_some_and(|r| r.defer_prune);
        let rules = plan.retention.as_ref().map(retention_lines).unwrap_or_default();
        let warning = if deferred {
            "Runs restic forget with the plan's retention rules. Snapshots outside the policy will be permanently removed. \
             Pruning is deferred for this repository; storage is reclaimed the next time you prune it."
        } else {
            "Runs restic forget --prune with the plan's retention rules. Snapshots outside the policy will be permanently \
             removed."
        };
        let start = move || {
            let BackupPlan { id, repo_id, tags, paths, retention: Some(policy), .. } = plan.clone() else { return };
            asked.set(true);
            spawn_local(async move {
                let result = run(|c| async move { c.forget_by_plan(repo_id, Some(id), tags, paths, policy).await }).await;
                answer.set(Some(result.map(|_| ())));
            });
        };
        let close = move |name: &str| Button::new(name).role(ButtonRole::Cancel).on_click(move || subject.set(None));
        (
            detail("Repository", repo.map_or_else(|| "Unknown repository".into(), |r| r.name)),
            detail("Retention", rules),
            Text::new(warning),
            swap(stage, move |stage| {
                let start = start.clone();
                let column = Column::new().gap(Spacing::Md);
                match stage {
                    Stage::Asking => column.child(dialog_buttons((
                        close("Cancel"),
                        Button::new("Apply Retention").role(ButtonRole::Destructive).on_click(start),
                    ))),
                    Stage::Running => column.children((
                        waiting("Applying retention policy…"),
                        caption("You can close this window. Retention keeps running and appears in the Activity panel."),
                        dialog_buttons(close("Hide")),
                    )),
                    Stage::Done => column.children((outcome(true, "Retention policy applied successfully"), dialog_buttons(close("Close")))),
                    Stage::Failed(e) => column.children((
                        outcome(false, "Retention failed"),
                        Text::new(e).selectable(true),
                        dialog_buttons(close("Close")),
                    )),
                }
            }),
        )
    })
}
