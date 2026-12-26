//! Pruning one repository, or every one of them. It goes on in the background, so the dialog
//! can be hidden, and shows it again when it's reopened.

use mitsuami::prelude::*;
use resty_core::types::{Repository, TaskKind};

use crate::logic::activity::{End, Operation};
use crate::state::activity::Tasks;
use crate::state::backend::run;
use crate::ui::{caption, dialog, dialog_buttons, outcome, swap};

/// Prune is one at a time app-wide.
fn running(tasks: Tasks) -> Option<Operation> {
    tasks.activity.with(|a| a.of_kind(TaskKind::Prune).next().cloned())
}

#[derive(Clone, PartialEq, Eq, Hash)]
enum Stage {
    Asking,
    Running,
    Done,
    Cancelled,
    Failed(String),
}

impl From<Result<(), String>> for End {
    fn from(result: Result<(), String>) -> End {
        match result {
            Ok(()) => End::Finished,
            Err(e) if e == "Cancelled" => End::Cancelled,
            Err(e) => End::Failed(e),
        }
    }
}

pub fn prune_dialog(subject: Signal<Option<Repository>>) -> impl View {
    prune(
        subject,
        |repo: &Repository| format!("Prune: {}", repo.name),
        |op, repo| op.repo_id == repo.id,
        |repo| {
            format!(
                "Remove unreferenced data from “{}”? This frees disk space by deleting pack files that are no longer \
                 referenced by any snapshot.",
                repo.name
            )
        },
        |repo| format!("Unreferenced data has been removed from “{}”.", repo.name),
        "Prune",
        |repo| Box::pin(run(|c| async move { c.prune_repo(repo.id).await })),
    )
}

/// Every writable repository. The subject is how many are left out: read-only, append-only.
pub fn prune_all_dialog(subject: Signal<Option<usize>>) -> impl View {
    let skipped = |n: usize, what: &str| match n {
        0 => String::new(),
        1 => format!(" 1 read-only or append-only repository {what}."),
        n => format!(" {n} read-only or append-only repositories {what}."),
    };
    prune(
        subject,
        |_| "Prune All Repositories".into(),
        |op, _| op.repo_id.is_empty(),
        move |n| {
            format!(
                "This permanently removes unreferenced data from every writable repository — pack files not tied to any \
                 snapshot. It cannot be undone.{}",
                skipped(*n, "excluded and will not be pruned")
            )
        },
        move |n| format!("All writable repositories have been pruned.{}", skipped(*n, "skipped")),
        "Prune All",
        |_| Box::pin(run(|c| async move { c.prune_all_repos().await })),
    )
}

type Pruning = std::pin::Pin<Box<dyn Future<Output = Result<(), String>>>>;

fn prune<T: Clone + 'static>(
    subject: Signal<Option<T>>,
    title: impl Fn(&T) -> String + 'static,
    is_this: impl Fn(&Operation, &T) -> bool + Copy + 'static,
    question: impl Fn(&T) -> String + Copy + 'static,
    done: impl Fn(&T) -> String + Copy + 'static,
    action: &'static str,
    start: impl Fn(T) -> Pruning + Copy + 'static,
) -> impl View {
    let tasks = use_store::<Tasks>();
    // The page's: what waits for the prune outlives a hidden dialog.
    let page = Owner::current().expect("a page is built in a scope");
    let started = signal(false);
    dialog(title, subject, || false, move |of| {
        let end = signal(None::<End>);
        let stage = {
            let of = of.clone();
            move || match end.get() {
                Some(End::Finished) => Stage::Done,
                Some(End::Cancelled) => Stage::Cancelled,
                Some(End::Failed(e)) => Stage::Failed(e),
                None if started.get() || running(tasks).is_some_and(|op| is_this(&op, &of)) => Stage::Running,
                None => Stage::Asking,
            }
        };
        let hide = move || subject.set(None);
        let stopping = signal(false);
        swap(stage, move |stage| {
            let close = || dialog_buttons(Button::new("Close").role(ButtonRole::Cancel).on_click(hide));
            let column = Column::new().gap(Spacing::Md);
            match stage {
                Stage::Asking => {
                    let subject = of.clone();
                    let go = move || {
                        started.set(true);
                        let pruning = start(subject.clone());
                        page.with(|| {
                            spawn_local(async move {
                                let result = pruning.await;
                                batch(|| {
                                    started.set(false);
                                    if end.is_alive() {
                                        end.set(Some(result.into()));
                                    }
                                });
                            })
                        });
                    };
                    column.children((
                        Text::new(question(&of)),
                        dialog_buttons((
                            Button::new("Cancel").role(ButtonRole::Cancel).on_click(hide),
                            Button::new(action).role(ButtonRole::Destructive).on_click(go),
                        )),
                    ))
                }
                Stage::Running => {
                    let status = move || match running(tasks) {
                        Some(op) if op.total > 0 => {
                            format!("Pruning {} ({} of {})…", op.label.unwrap_or_default(), (op.done + 1).min(op.total), op.total)
                        }
                        _ => "Pruning…".into(),
                    };
                    let stop = move || {
                        stopping.set(true);
                        spawn_local(async move {
                            // Nothing stopped: it can be asked again.
                            if run(|c| async move { c.cancel_prune().await }).await.is_err() {
                                stopping.set(false);
                            }
                        });
                    };
                    column.children((
                        Text::new(status),
                        Progress::new("Pruning")
                            .value(move || running(tasks).and_then(|op| op.fraction()).unwrap_or(0.0))
                            .indeterminate(move || running(tasks).and_then(|op| op.fraction()).is_none()),
                        caption("You can hide this. Pruning keeps running and appears in the Activity panel."),
                        dialog_buttons((
                            Button::new(move || if stopping.get() { "Stopping…" } else { "Stop" }.to_owned()).enabled(move || !stopping.get()).on_click(stop),
                            Button::new("Hide").role(ButtonRole::Cancel).on_click(hide),
                        )),
                    ))
                }
                Stage::Done => column.children((outcome(true, "Prune complete"), Text::new(done(&of)), close())),
                Stage::Cancelled => column.children((Text::new("Prune was cancelled."), close())),
                Stage::Failed(e) => column.children((outcome(false, "Prune failed"), Text::new(e).selectable(true), close())),
            }
        })
    })
}
