//! Restoring: a whole snapshot, or files and folders out of one. The dialog stays until it's
//! done, as its result is only told here.

use mitsuami::prelude::*;
use resty_core::types::RestoreProgress;

use crate::host::Event;
use crate::logic::format;
use crate::state::backend::{call, listen, run};
use crate::ui::{caption, dialog, dialog_buttons, error_text, files_done, outcome, target_folder};

/// What to restore, and out of which snapshot.
#[derive(Clone)]
pub struct Restore {
    pub repo_id: String,
    pub snapshot_id: String,
    pub what: What,
}

#[derive(Clone, PartialEq)]
pub enum What {
    Everything,
    /// Paths in the snapshot, one after another.
    Paths(Vec<String>),
}

fn short(id: &str) -> &str {
    &id[..id.len().min(8)]
}

pub fn restore_dialog(subject: Signal<Option<Restore>>) -> impl View {
    let busy = signal(false);
    let title = |r: &Restore| if r.what == What::Everything { "Restore Snapshot" } else { "Restore" }.to_owned();
    dialog(title, subject, move || busy.get_untracked(), move |restore| {
        let (folder, contents_only) = (signal(String::new()), signal(true));
        let (error, done) = (signal(String::new()), signal(false));
        let progress = signal(None::<RestoreProgress>);
        // How many of the paths are restored.
        let restored = signal(0usize);
        spawn_local(async move {
            if let Ok(path) = call(|c| c.get_restore_path()).await {
                folder.set(path);
            }
        });
        listen(move |event| {
            if let Event::RestoreProgress(now) = event {
                progress.set(Some(now.clone()));
            }
        });
        let everything = restore.what == What::Everything;
        let question = match &restore.what {
            What::Everything => format!("Restore all files from snapshot {} to a target folder.", short(&restore.snapshot_id)),
            What::Paths(paths) => match paths.as_slice() {
                [path] => format!("Restore “{path}” to a target folder."),
                paths => format!("Restore {} items to a target folder.", paths.len()),
            },
        };
        let count = match &restore.what {
            What::Everything => 0,
            What::Paths(paths) => paths.len(),
        };
        let start = move || {
            let (restore, target, strip) = (restore.clone(), folder.get_untracked(), contents_only.get_untracked());
            batch(|| {
                error.set(String::new());
                progress.set(None);
                restored.set(0);
                busy.set(true);
            });
            spawn_local(async move {
                let Restore { repo_id, snapshot_id, what } = restore;
                let result = match what {
                    What::Everything => run(|c| async move { c.restore_snapshot(repo_id, snapshot_id, target).await }).await,
                    What::Paths(paths) => {
                        let mut result = Ok(());
                        for path in paths {
                            let (repo, snapshot, target) = (repo_id.clone(), snapshot_id.clone(), target.clone());
                            result = run(|c| async move { c.restore_path(repo, snapshot, path, target, strip).await }).await;
                            if result.is_err() {
                                break;
                            }
                            restored.update(|n| *n += 1);
                        }
                        result
                    }
                };
                batch(|| {
                    busy.set(false);
                    match result {
                        Ok(()) => done.set(true),
                        Err(e) if e.to_lowercase().contains("cancelled") => error.set(
                            "The restore was stopped before completing. Files already written were left in place; the \
                             rest were not restored."
                                .into(),
                        ),
                        Err(e) => error.set(e),
                    }
                });
            });
        };
        let stop = || {
            spawn_local(async {
                let _ = run(|c| async move { c.cancel_restore().await }).await;
            });
        };
        // Only a whole snapshot's restore says how far it is; paths are counted.
        let fraction = move || match (everything, progress.get()) {
            (true, Some(p)) => Some(p.percent_done),
            (false, _) if count > 1 => Some(restored.get() as f64 / count as f64),
            _ => None,
        };
        let status = move || match (everything, progress.get()) {
            (true, Some(p)) => format!(
                "{} · {} / {}",
                files_done(Some(p.files_restored), Some(p.total_files)),
                format::bytes(p.bytes_restored),
                format::bytes(p.total_bytes)
            ),
            (false, _) if count > 1 => format!("Restored {} of {count}", restored.get()),
            _ => "Restoring…".into(),
        };
        Show::new(done, move || {
            (
                outcome(true, "Restore complete"),
                Text::new(format!("Restored to {}.", folder.get_untracked())).selectable(true),
                dialog_buttons(Button::new("Close").role(ButtonRole::Cancel).on_click(move || subject.set(None))),
            )
        })
        .fallback(move || {
            (
                Text::new(question.clone()),
                caption("Only files that conflict with the restored content will be overwritten; other files in the target are left untouched."),
                target_folder(folder),
                (!everything).then(|| {
                    Checkbox::new("Restore only the item itself (skip the original path structure)").bind(contents_only).enabled(move || !busy.get())
                }),
                error_text(error),
                Show::new(busy, move || {
                    Column::new().gap(Spacing::Xs).children((
                        Progress::new("Restoring").value(move || fraction().unwrap_or(0.0)).indeterminate(move || fraction().is_none()),
                        caption(status),
                    ))
                }),
                dialog_buttons((
                    Show::new(move || busy.get() && everything, move || Button::new("Stop").on_click(stop)),
                    Button::new("Cancel").role(ButtonRole::Cancel).enabled(move || !busy.get()).on_click(move || subject.set(None)),
                    Button::new("Restore")
                        .role(ButtonRole::Default)
                        .enabled(move || !busy.get() && folder.with(|f| !f.trim().is_empty()))
                        .on_click(start.clone()),
                )),
            )
        })
    })
}
