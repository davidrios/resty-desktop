//! Copying every snapshot of a repository to another. It's queued and goes on in the
//! background, so the dialog can be hidden.

use mitsuami::prelude::*;
use resty_core::types::{MIRROR_ALREADY_ACTIVE_ERROR, Repository};

use crate::logic::activity::End;
use crate::state::activity::Tasks;
use crate::state::backend::{Loaded, call, run};
use crate::ui::{RepoPicker, dialog, dialog_buttons, error_text, outcome, swap};

/// Where the dialog is, from its operation: ids match however many mirrors run.
#[derive(Clone, PartialEq, Eq, Hash)]
enum Stage {
    Choosing,
    Queued,
    Copying,
    Done,
    Cancelled,
    Failed(String),
}

pub fn mirror_dialog(subject: Signal<Option<Repository>>, repos: Loaded<Vec<Repository>>) -> impl View {
    dialog(|_: &Repository| "Mirror Repository".into(), subject, || false, move |source| {
        let tasks = use_store::<Tasks>();
        let (chosen, error) = (signal(String::new()), signal(String::new()));
        let operation = signal(None::<String>);
        let stage = move || {
            let Some(id) = operation.get() else { return Stage::Choosing };
            tasks.activity.with(|a| match a.end_of(&id) {
                Some(End::Finished) => Stage::Done,
                Some(End::Cancelled) => Stage::Cancelled,
                Some(End::Failed(e)) => Stage::Failed(e.clone()),
                None if a.operations.iter().any(|op| op.id == id && op.queued) => Stage::Queued,
                None => Stage::Copying,
            })
        };
        let hide = move || subject.set(None);
        let start = {
            let from = source.id.clone();
            move || {
                let (from, to) = (from.clone(), chosen.get_untracked());
                error.set(String::new());
                spawn_local(async move {
                    match run(|c| async move { c.mirror_repo(from, to).await }).await {
                        Ok(id) => operation.set(Some(id)),
                        Err(e) if e == MIRROR_ALREADY_ACTIVE_ERROR => {
                            error.set("This source is already mirroring to that destination.".into());
                        }
                        Err(e) => error.set(e),
                    }
                });
            }
        };
        let cancel = move || {
            if let Some(id) = operation.get_untracked() {
                spawn_local(async move {
                    let _ = call(move |c| c.cancel_mirror(id)).await;
                });
            }
        };
        let all = repos.get_untracked();
        let destination = {
            let all = all.clone();
            move || {
                let id = chosen.get_untracked();
                all.iter().find(|r| r.id == id).map(|r| r.name.clone()).unwrap_or_default()
            }
        };
        swap(stage, move |stage| {
            let close = |name: &str| dialog_buttons(Button::new(name).role(ButtonRole::Cancel).on_click(hide));
            let (from, to) = (source.name.clone(), destination());
            let column = Column::new().gap(Spacing::Md);
            match stage {
                Stage::Choosing => column.children((
                    Text::new(format!(
                        "Copy all snapshots from “{from}” into another repository. Snapshots that already exist in the \
                         destination are skipped."
                    )),
                    RepoPicker::new().label("Destination Repository").repos(all.clone()).source(source.clone()).chosen(chosen).enabled(true),
                    error_text(error),
                    dialog_buttons((
                        Button::new("Cancel").role(ButtonRole::Cancel).on_click(hide),
                        Button::new("Mirror").role(ButtonRole::Default).enabled(move || chosen.with(|c| !c.is_empty())).on_click(start.clone()),
                    )),
                )),
                Stage::Queued | Stage::Copying => {
                    let doing = if stage == Stage::Queued { "Waiting in queue…" } else { "Copying snapshots…" };
                    column.children((
                        Text::new(format!("Copying all snapshots from “{from}” to “{to}”.")),
                        Text::new(doing),
                        Progress::new(doing),
                        dialog_buttons((
                            Button::new("Cancel Mirror").on_click(cancel),
                            Button::new("Hide").role(ButtonRole::Cancel).tooltip("Keep mirroring in the background").on_click(hide),
                        )),
                    ))
                }
                Stage::Done => column.children((
                    outcome(true, "Mirror complete"),
                    Text::new(format!("All snapshots from “{from}” have been copied to “{to}”.")),
                    close("Close"),
                )),
                Stage::Cancelled => column.children((Text::new("Mirror was cancelled."), close("Close"))),
                Stage::Failed(e) => column.children((outcome(false, "Mirror failed"), Text::new(e).selectable(true), close("Close"))),
            }
        })
    })
}
