//! Exporting everything to a file, and importing one (`src/components/ImportExportCard.tsx`).

use mitsuami::prelude::*;
use resty_core::types::ImportPreview;

use crate::logic::format::plural_of;
use crate::state::backend::call;
use crate::state::nav::SettingsAction;
use crate::ui::{caption, dialog, dialog_buttons, error_text, labeled, outcome, pick_json, save_json, waiting};

const EXPORT_FILES: &str = "Resty Desktop Export";

fn contents(repos: u32, plans: u32, schedules: u32) -> String {
    [
        plural_of(repos.into(), "repository", "repositories"),
        plural_of(plans.into(), "backup plan", "backup plans"),
        plural_of(schedules.into(), "schedule", "schedules"),
    ]
    .join(", ")
}

pub fn transfer_group(action: SettingsAction) -> impl View {
    let exporting = signal(None::<bool>);
    let importing = signal((action == SettingsAction::Import).then_some(()));
    // A passphrase is for the repositories' secrets: with none, there's nothing to protect.
    let export = move || {
        spawn_local(async move {
            let has_repos = call(|c| Ok(!c.list_repos()?.is_empty())).await;
            exporting.set(Some(has_repos.unwrap_or(true)));
        });
    };
    if action == SettingsAction::Export {
        export();
    }
    Group::new().title("Import & Export").gap(Spacing::Sm).children((
        caption(
            "Save a full snapshot of your repositories, backup plans, and schedules to a file, or restore one on another \
             installation. Repository passwords and any stored backend credentials (e.g. cloud account keys) are encrypted with an \
             export passphrase you choose.",
        ),
        Row::new().gap(Spacing::Sm).children((
            Button::new("Export…").on_click(export),
            Button::new("Import…").on_click(move || importing.set(Some(()))),
        )),
        export_dialog(exporting),
        import_dialog(importing),
    ))
}

fn export_dialog(subject: Signal<Option<bool>>) -> impl View {
    let busy = signal(false);
    dialog(|_: &bool| "Export Data".into(), subject, move || busy.get_untracked(), move |has_repos| {
        let (passphrase, again) = (signal(String::new()), signal(String::new()));
        let (error, done) = (signal(String::new()), signal(String::new()));
        let export = move || {
            let entered = passphrase.get_untracked();
            if has_repos && entered.chars().count() < 8 {
                return error.set("Export passphrase must be at least 8 characters.".into());
            }
            if has_repos && entered != again.get_untracked() {
                return error.set("Passphrases do not match.".into());
            }
            error.set(String::new());
            spawn_local(async move {
                let Some(path) = save_json(EXPORT_FILES, "resty-export.json").await else { return };
                busy.set(true);
                let result = call(move |c| c.export_data(path, has_repos.then_some(entered))).await;
                busy.set(false);
                match result {
                    Ok(s) => done.set(format!("Exported {}", contents(s.repos, s.plans, s.schedules))),
                    Err(e) => error.set(e),
                }
            });
        };
        let secrets = move || {
            Column::new().gap(Spacing::Sm).children((
                caption(
                    "Choose an export passphrase to encrypt your repository passwords and any stored backend credentials — treat the \
                     exported file with the same care as those secrets. You will need this passphrase again to import.",
                ),
                labeled("Export Passphrase", PasswordInput::new().a11y_label("Export Passphrase").bind(passphrase)),
                labeled("Confirm Passphrase", PasswordInput::new().a11y_label("Confirm Passphrase").bind(again)),
            ))
        };
        let close = move || subject.set(None);
        Show::new(move || done.with(|d| !d.is_empty()), move || {
            (outcome(true, done.get_untracked()), dialog_buttons(Button::new("Close").role(ButtonRole::Cancel).on_click(close)))
        })
        .fallback(move || {
            (
                Text::new("This exports everything — all repositories, backup plans, and schedules — to a single file."),
                has_repos.then(secrets),
                (!has_repos).then(|| caption("No passphrase is needed because there are no repository passwords to protect.")),
                error_text(error),
                dialog_buttons((
                    Button::new("Cancel").role(ButtonRole::Cancel).enabled(move || !busy.get()).on_click(close),
                    Button::new("Choose File & Export").role(ButtonRole::Default).enabled(move || !busy.get()).on_click(export),
                )),
            )
        })
    })
}

fn import_dialog(subject: Signal<Option<()>>) -> impl View {
    let busy = signal(false);
    dialog(|()| "Import Data".into(), subject, move || busy.get_untracked(), move |()| {
        // Resty's own export, or a Backrest config: read by different code, so a file picked for
        // one is dropped with it.
        let backrest = signal(false);
        let (file, passphrase) = (signal(String::new()), signal(String::new()));
        let preview = signal(None::<ImportPreview>);
        let (error, done) = (signal(String::new()), signal(String::new()));
        let switch = move |index: usize| {
            batch(|| {
                backrest.set(index == 1);
                file.set(String::new());
                passphrase.set(String::new());
                preview.set(None);
                error.set(String::new());
            });
        };
        let choose = move || {
            spawn_local(async move {
                let from_backrest = backrest.get_untracked();
                let Some(path) = pick_json(if from_backrest { "Backrest Config" } else { EXPORT_FILES }).await else { return };
                batch(|| {
                    file.set(path.clone());
                    passphrase.set(String::new());
                    preview.set(None);
                    error.set(String::new());
                });
                let read = call(move |c| if from_backrest { c.preview_backrest_import(path) } else { c.preview_import(path, None) });
                match read.await {
                    Ok(p) => preview.set(Some(p)),
                    Err(e) => error.set(e),
                }
            });
        };
        let needs_passphrase = move || preview.with(|p| p.as_ref().is_some_and(|p| p.requires_password));
        let import = move || {
            let (path, from_backrest) = (file.get_untracked(), backrest.get_untracked());
            let secret = untrack(needs_passphrase).then(|| passphrase.get_untracked());
            if secret.as_ref().is_some_and(String::is_empty) {
                return error.set("Enter the export passphrase.".into());
            }
            error.set(String::new());
            busy.set(true);
            spawn_local(async move {
                let result = call(move |c| if from_backrest { c.import_backrest_config(path) } else { c.import_data(path, secret) }).await;
                busy.set(false);
                match result {
                    Ok(s) => done.set(format!("Imported {} as new copies", contents(s.repos, s.plans, s.schedules))),
                    Err(e) => error.set(e),
                }
            });
        };
        let found = move || {
            let holds = move || preview.with(|p| p.as_ref().map(|p| contents(p.repos, p.plans, p.schedules)).unwrap_or_default());
            Column::new().gap(Spacing::Sm).children((
                Text::new(move || format!("This file contains {}.", holds())),
                caption(
                    "Repository and backup paths are imported exactly as stored and may not exist on this machine — review them after \
                     importing. Schedules are imported disabled so backups don't fire until you re-enable them. Everything is \
                     imported as new copies with fresh identifiers; existing data is left untouched.",
                ),
                Show::new(backrest, || {
                    caption(
                        "Backrest has features Resty Desktop doesn't, so not everything will carry over — the core repositories, plans, \
                         and schedules above will be imported.",
                    )
                }),
                Show::new(needs_passphrase, move || {
                    labeled("Export Passphrase", PasswordInput::new().a11y_label("Export Passphrase").bind(passphrase).on_submit(import))
                }),
            ))
        };
        let close = move || subject.set(None);
        Show::new(move || done.with(|d| !d.is_empty()), move || {
            (outcome(true, done.get_untracked()), dialog_buttons(Button::new("Close").role(ButtonRole::Cancel).on_click(close)))
        })
        .fallback(move || {
            (
                labeled("Import from", Select::new("Import from").options(["Resty Desktop", "Backrest (config.json)"]).selected(move || usize::from(backrest.get())).on_change(switch)),
                Row::new().gap(Spacing::Sm).align(Align::Center).children((
                    TextInput::new().a11y_label("File to import").placeholder("Select a file…").value(file).read_only(true).grow(1.0).min_width(0),
                    Button::new("Browse…").enabled(move || !busy.get()).on_click(choose),
                )),
                Show::new(move || preview.with(Option::is_some), found),
                Show::new(busy, || waiting("Importing…")),
                error_text(error),
                dialog_buttons((
                    Button::new("Cancel").role(ButtonRole::Cancel).enabled(move || !busy.get()).on_click(close),
                    Button::new("Import").role(ButtonRole::Default).enabled(move || !busy.get() && preview.with(Option::is_some)).on_click(import),
                )),
            )
        })
    })
}
