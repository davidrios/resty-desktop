//! Creating, opening, copying and editing a repository: one form.

use mitsuami::prelude::*;
use resty_core::Core;
use resty_core::types::{NewRepoInput, Repository, detect_kind, is_remote, supports_append_only, supports_insecure_tls};

use crate::logic::repo::{
    Credentials, apply_append_only_probe, clean_credentials, local_path_error, local_path_example, unique_copy_name,
};
use crate::state::backend::{Loaded, run};
use crate::ui::{
    CredentialFields, append_only_option, caption, dialog, dialog_buttons, insecure_tls_option, labeled, message, pick_folder,
};

#[derive(Clone)]
pub enum Editing {
    /// `restic init` somewhere new.
    Create,
    /// One that exists already.
    Open,
    /// `Open`, filled in from another.
    Duplicate(Repository),
    Edit(Repository),
}

impl Editing {
    fn source(&self) -> Option<&Repository> {
        match self {
            Editing::Duplicate(repo) | Editing::Edit(repo) => Some(repo),
            _ => None,
        }
    }

    fn title(&self) -> &'static str {
        match self {
            Editing::Create => "Create New Repository",
            Editing::Open => "Open Existing Repository",
            Editing::Duplicate(_) => "Duplicate Repository Configuration",
            Editing::Edit(_) => "Edit Repository",
        }
    }
}

/// What the stored password and credentials are. Nothing is saved from a form whose secrets
/// didn't load: its empty fields would overwrite them.
#[derive(Clone, PartialEq)]
enum Secrets {
    Loading,
    Failed,
    /// As stored, to tell what changed.
    Loaded { password: String, credentials: Credentials },
}

#[derive(Clone, Copy)]
struct Form {
    name: Signal<String>,
    remote: Signal<bool>,
    path: Signal<String>,
    password: Signal<String>,
    no_password: Signal<bool>,
    read_only: Signal<bool>,
    insecure_tls: Signal<bool>,
    append_only: Signal<bool>,
    prune_after_retention: Signal<bool>,
    credentials: Signal<Credentials>,
}

/// The form's values, checked and ready to send.
struct Values {
    name: String,
    path: String,
    password: String,
    read_only: bool,
    insecure_tls: bool,
    append_only: bool,
    defer_prune: bool,
    credentials: Credentials,
}

pub fn repo_editor(subject: Signal<Option<Editing>>, repos: Loaded<Vec<Repository>>) -> impl View {
    let saving = signal(false);
    dialog(|e: &Editing| e.title().into(), subject, move || saving.get_untracked(), move |editing| {
        form(editing, subject, repos, saving)
    })
}

fn form(editing: Editing, subject: Signal<Option<Editing>>, repos: Loaded<Vec<Repository>>, saving: Signal<bool>) -> impl Children {
    let source = editing.source().cloned();
    let (is_edit, is_create) = (matches!(editing, Editing::Edit(_)), matches!(editing, Editing::Create));
    let from = |get: fn(&Repository) -> bool| signal(source.as_ref().is_some_and(get));
    let name = match &editing {
        Editing::Duplicate(repo) => unique_copy_name(&repo.name, &repos.get_untracked().into_iter().map(|r| r.name).collect::<Vec<_>>()),
        Editing::Edit(repo) => repo.name.clone(),
        _ => String::new(),
    };
    let form = Form {
        name: signal(name),
        remote: from(|r| is_remote(&r.path)),
        path: signal(source.as_ref().map(|r| r.path.clone()).unwrap_or_default()),
        password: signal(String::new()),
        no_password: signal(false),
        read_only: from(|r| r.read_only),
        insecure_tls: from(|r| r.insecure_tls),
        append_only: from(|r| r.append_only),
        prune_after_retention: signal(!source.as_ref().is_some_and(|r| r.defer_prune)),
        credentials: signal(Vec::new()),
    };
    // What the last test or save had to say.
    let result = signal(None::<(bool, String)>);
    let testing = signal(false);
    let secrets = signal(match source {
        Some(_) => Secrets::Loading,
        None => Secrets::Loaded { password: String::new(), credentials: Vec::new() },
    });
    if let Some(repo) = &source {
        load_secrets(form, repo.id.clone(), secrets, result);
    }
    // A result is about the values it was made from.
    watch(
        move || (form.path.get(), form.password.get(), form.read_only.get(), form.insecure_tls.get(), form.credentials.get()),
        move |_, _| {
            if !testing.get_untracked() && matches!(secrets.get_untracked(), Secrets::Loaded { .. }) {
                result.set(None);
            }
        },
    );
    let stored_path = source.as_ref().map(|r| r.path.clone());
    let save = {
        let (editing, stored_path) = (editing.clone(), stored_path.clone());
        move || {
            let Secrets::Loaded { password, credentials } = secrets.get_untracked() else { return };
            if saving.get_untracked() {
                return;
            }
            let values = match form.values(stored_path.as_deref(), true) {
                Ok(values) => values,
                Err(e) => return result.set(Some((false, e))),
            };
            if let Editing::Edit(repo) = &editing
                && detect_kind(&values.path) != detect_kind(&repo.path)
                && !credentials.is_empty()
            {
                return result.set(Some((
                    false,
                    "This path looks like a different kind of backend than the one this repo's stored credentials were \
                     entered for. Clear the stored credentials first, or create a new repository entry instead."
                        .into(),
                )));
            }
            let editing = editing.clone();
            saving.set(true);
            spawn_local(async move {
                let saved = match editing {
                    Editing::Edit(repo) => run(|c| update(c, repo, values, password, credentials)).await,
                    Editing::Create => run(|c| add(c, values, true)).await,
                    Editing::Open | Editing::Duplicate(_) => run(|c| add(c, values, false)).await,
                };
                saving.set(false);
                // Also after an error: an edit's steps are saved one by one.
                repos.reload();
                match saved {
                    Ok(()) => subject.set(None),
                    Err(e) => result.set(Some((false, e))),
                }
            });
        }
    };
    let test = move || {
        let values = match form.values(stored_path.as_deref(), false) {
            Ok(values) => values,
            Err(e) => return result.set(Some((false, e))),
        };
        testing.set(true);
        result.set(None);
        spawn_local(async move {
            let (tested, append_only) = test_connection(values).await;
            if let Some(on) = append_only {
                form.append_only.set(on);
            }
            result.set(Some(match tested {
                Ok(message) => (true, message),
                Err(e) => (false, e),
            }));
            testing.set(false);
        });
    };
    let ready = move || matches!(secrets.get(), Secrets::Loaded { .. }) && !saving.get();
    let action = match editing {
        Editing::Create => "Create",
        Editing::Open => "Open",
        Editing::Duplicate(_) => "Duplicate",
        Editing::Edit(_) => "Save",
    };
    // A repository with no password can't be given one here, or the other way round: that needs
    // another `restic init`.
    let stays_passwordless = move || is_edit && form.no_password.get();
    (
        Column::new().gap(Spacing::Md).children((
            labeled("Name", TextInput::new().a11y_label("Name").placeholder("e.g. Home Backup").bind(form.name).on_submit(save.clone())),
            location(form, !is_edit),
            Show::new(stays_passwordless, || caption("No repository password (--insecure-no-password)")).fallback(move || {
                labeled(
                    "Repository password",
                    PasswordInput::new().a11y_label("Repository password").bind(form.password).enabled(move || !form.no_password.get()),
                )
            }),
            (!is_edit && !is_create).then(|| {
                Checkbox::new("No password (--insecure-no-password)").bind(form.no_password)
            }),
            (!is_create).then(|| Checkbox::new("Read-only repository (--no-lock)").bind(form.read_only)),
            insecure_tls_option(form.path, form.insecure_tls),
            (!is_create).then(|| append_only_option(form.path, form.append_only)),
            is_edit.then(|| {
                Checkbox::new("Prune after retention (forget --prune)").bind(form.prune_after_retention).enabled(move || !form.read_only.get())
            }),
        )),
        Show::new(move || result.with(Option::is_some), move || {
            message(
                if untrack(|| result.with(|r| r.as_ref().is_some_and(|r| r.0))) { Color::Success } else { Color::Error },
                move || result.get().map(|r| r.1).unwrap_or_default(),
            )
        }),
        dialog_buttons((
            (!is_create).then(|| {
                Button::new(move || if testing.get() { "Testing…" } else { "Test Connection" }.to_owned())
                    .enabled(move || ready() && !testing.get())
                    .on_click(test)
            }),
            Row::new().grow(1.0),
            Button::new("Cancel").role(ButtonRole::Cancel).enabled(move || !saving.get()).on_click(move || subject.set(None)),
            Button::new(action).role(ButtonRole::Default).enabled(ready).on_click(save),
        )),
    )
}

/// Where it is: a folder, or a URL with its credentials. An existing repository stays the kind
/// it is.
fn location(form: Form, can_switch: bool) -> impl View {
    let kind = move || {
        let switch = move |index: usize| {
            batch(|| {
                form.remote.set(index == 1);
                form.path.set(String::new());
                form.credentials.set(Vec::new());
            });
        };
        labeled(
            "Repository Location",
            Select::new("Repository Location").options(["Local Path", "Remote URL"]).selected(move || usize::from(form.remote.get())).on_change(switch),
        )
    };
    let browse = move || {
        spawn_local(async move {
            if let Some(folder) = pick_folder(form.path.get_untracked()).await {
                form.path.set(folder);
            }
        });
    };
    let local = move || {
        Row::new().gap(Spacing::Sm).align(Align::Center).children((
            TextInput::new().a11y_label("Folder path").placeholder(local_path_example()).bind(form.path).grow(1.0).min_width(0),
            Button::new("Browse…").on_click(browse),
        ))
    };
    let remote = move || {
        (
            TextInput::new()
                .a11y_label("Repository URL")
                .placeholder("s3:s3.amazonaws.com/bucket, sftp:user@host:/path or rest:https://host:8000/repo")
                .bind(form.path),
            CredentialFields::new().path(form.path).rows(form.credentials),
        )
    };
    Column::new().gap(Spacing::Sm).children((can_switch.then(kind), Show::new(form.remote, remote).fallback(local)))
}

/// Loads both secrets or neither.
fn load_secrets(form: Form, id: String, secrets: Signal<Secrets>, result: Signal<Option<(bool, String)>>) {
    let remote = form.remote.get_untracked();
    spawn_local(async move {
        let loaded = run(|c| async move { Ok((c.get_repo_password(id.clone()).await?, c.get_repo_credentials(id).await?)) }).await;
        match loaded {
            Ok((password, credentials)) => batch(|| {
                form.password.set(password.clone());
                form.no_password.set(password.is_empty());
                // A local path has no fields to show or change them in.
                if remote {
                    form.credentials.set(credentials.clone());
                }
                let credentials = if remote { credentials } else { Vec::new() };
                secrets.set(Secrets::Loaded { password, credentials });
            }),
            Err(_) => {
                secrets.set(Secrets::Failed);
                let message = "Couldn't load this repository's saved password and credentials. Close and reopen this \
                               dialog before saving — saving now could overwrite them.";
                result.set(Some((false, message.into())));
            }
        }
    });
}

impl Form {
    /// The values, or what's missing or wrong. A path left as it's stored is taken as it is:
    /// one saved before the rules can still be renamed or tested.
    fn values(&self, stored_path: Option<&str>, need_name: bool) -> Result<Values, String> {
        let (typed, remote) = (self.path.get_untracked(), self.remote.get_untracked());
        let path = if stored_path == Some(typed.as_str()) { typed } else { typed.trim().to_owned() };
        let name = self.name.get_untracked();
        let password = if self.no_password.get_untracked() { String::new() } else { self.password.get_untracked() };
        let mut missing = Vec::new();
        if need_name && name.trim().is_empty() {
            missing.push("Name");
        }
        if path.is_empty() {
            missing.push(if remote { "Repository URL" } else { "Folder" });
        }
        if password.is_empty() && !self.no_password.get_untracked() {
            missing.push("Repository password");
        }
        if !missing.is_empty() {
            let fields = if missing.len() == 1 { "field" } else { "fields" };
            return Err(format!("Missing required {fields}: {}.", missing.join(", ")));
        }
        if !remote
            && stored_path != Some(path.as_str())
            && let Some(error) = local_path_error(&path)
        {
            return Err(error);
        }
        Ok(Values {
            name: name.trim().to_owned(),
            password,
            read_only: self.read_only.get_untracked(),
            insecure_tls: supports_insecure_tls(&path) && self.insecure_tls.get_untracked(),
            append_only: supports_append_only(&path) && self.append_only.get_untracked(),
            defer_prune: !self.prune_after_retention.get_untracked(),
            credentials: clean_credentials(&self.credentials.get_untracked()),
            path,
        })
    }
}

/// Tests the connection, then asks a REST server whether it's append-only: the message, and
/// what the append-only box should say. The probe never fails the test, and a read-only
/// repository isn't probed, as it takes a DELETE.
async fn test_connection(v: Values) -> (Result<String, String>, Option<bool>) {
    let (path, credentials) = (v.path.clone(), v.credentials.clone());
    let tested = run(|c| async move { c.test_repo_connection(path, v.password, v.read_only, v.insecure_tls, credentials).await }).await;
    if let Err(e) = tested {
        return (Err(e), None);
    }
    let mut message = "Connection successful — repository is accessible.".to_owned();
    if v.read_only || !supports_append_only(&v.path) {
        return (Ok(message), None);
    }
    let probed = run(|c| async move { c.detect_append_only(v.path, v.insecure_tls, v.credentials).await }).await;
    let Ok(probe) = probed else { return (Ok(message), None) };
    let (append_only, note) = apply_append_only_probe(&probe, v.append_only);
    if let Some(note) = note {
        message = format!("{message}\n{note}");
    }
    (Ok(message), Some(append_only))
}

async fn add(core: Core, v: Values, init: bool) -> Result<(), String> {
    let id = uuid::Uuid::new_v4().to_string();
    let remote = is_remote(&v.path);
    let input = NewRepoInput {
        id: id.clone(),
        name: v.name,
        path: v.path,
        password: v.password,
        read_only: v.read_only,
        insecure_tls: v.insecure_tls,
        append_only: v.append_only,
        credentials: v.credentials,
    };
    if init {
        core.init_repo(input).await?;
    } else {
        core.add_repo(input).await?;
        if v.defer_prune {
            // It's added: failing here would invite adding it twice.
            let _ = core.update_repo_defer_prune(id.clone(), true).await;
        }
    }
    if !remote {
        // Its snapshots and size, for when it's looked at. Nobody waits for them.
        let warm = core.clone();
        resty_core::rt::spawn(async move {
            let _ = warm.refresh_snapshots(id.clone()).await;
            let _ = warm.refresh_repo_stats(id).await;
        });
    }
    Ok(())
}

/// Saves what changed, one thing at a time.
async fn update(core: Core, was: Repository, v: Values, password: String, credentials: Credentials) -> Result<(), String> {
    let id = move || was.id.clone();
    if v.name != was.name {
        core.rename_repo(id(), v.name).await?;
    }
    if v.path != was.path {
        core.update_repo_path(id(), v.path.clone()).await?;
    }
    let new_password = (v.password != password).then_some(v.password);
    // Only a remote path shows its credentials, so only then can they have been changed.
    let new_credentials = (is_remote(&v.path) && v.credentials != credentials).then_some(v.credentials);
    if new_password.is_some() || new_credentials.is_some() {
        core.update_repo_secrets(id(), new_password, new_credentials).await?;
    }
    if v.read_only != was.read_only {
        core.update_repo_read_only(id(), v.read_only).await?;
    }
    if v.insecure_tls != was.insecure_tls {
        core.update_repo_insecure_tls(id(), v.insecure_tls).await?;
    }
    if v.append_only != was.append_only {
        core.update_repo_append_only(id(), v.append_only).await?;
    }
    // Its box is disabled for a read-only repository, which keeps the choice it had.
    if !v.read_only && v.defer_prune != was.defer_prune {
        core.update_repo_defer_prune(id(), v.defer_prune).await?;
    }
    Ok(())
}
