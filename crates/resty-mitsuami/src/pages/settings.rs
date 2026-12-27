//! Settings (`src/pages/SettingsPage.tsx`). Switches save as they're flipped; what's typed is
//! saved with its card's button. There is no theme to choose: the app looks as the desktop does.

use std::time::Duration;

use mitsuami::prelude::*;
use resty_core::Core;
use resty_core::types::{DbSize, DefaultRetention, NotificationSettings, TaskKind, has_effective_retention};

use super::prune::prune_all_dialog;
use super::transfer::transfer_group;
use crate::app::ResticChecks;
use crate::logic::format::{self, DbSizeHint, db_size_hint};
use crate::logic::plan::RetentionFields;
use crate::state::activity::Tasks;
use crate::state::auth::Session;
use crate::state::backend::{call, load, run};
use crate::state::nav::SettingsAction;
use crate::ui::{
    RetentionInputs, caption, error_text, form_page, labeled, message, pick_folder, row_line, setting_switch, spinner,
};

pub fn page(action: SettingsAction) -> impl View {
    form_page(
        "Settings",
        "Configure Resty Desktop behavior",
        (
            running(),
            notifications(),
            default_retention(),
            restic(),
            full_disk_access(),
            master_password(),
            transfer_group(action),
            prune_all(),
            cache(),
        ),
    )
}

/// `true` for a moment: "Saved".
#[derive(Clone, Copy)]
struct Flash(Signal<String>);

impl Flash {
    fn new() -> Flash {
        Flash(signal(String::new()))
    }

    fn show(&self, text: impl Into<String>) {
        let (shown, text) = (self.0, text.into());
        shown.set(text.clone());
        spawn_local(async move {
            sleep(Duration::from_secs(3)).await;
            // Not another shown since.
            if shown.get_untracked() == text {
                shown.set(String::new());
            }
        });
    }

    fn view(&self) -> impl View {
        let shown = self.0;
        message(Color::Success, move || shown.get())
    }
}

/// A switch under what it does, saved as it's flipped and put back if that fails.
fn toggle(
    name: &str,
    what: impl IntoValue<String>,
    value: Signal<bool>,
    enabled: impl IntoValue<bool>,
    error: Signal<String>,
    save: impl Fn(&Core, bool) -> Result<(), String> + Copy + Send + 'static,
) -> impl View {
    let flip = move |on: bool| {
        value.set(on);
        error.set(String::new());
        spawn_local(async move {
            if let Err(e) = call(move |c| save(c, on)).await {
                value.set(!on);
                error.set(e);
            }
        });
    };
    switch_row(name, what, value, enabled, flip)
}

fn switch_row(
    name: &str,
    what: impl IntoValue<String>,
    value: Signal<bool>,
    enabled: impl IntoValue<bool>,
    flip: impl Fn(bool) + 'static,
) -> impl View {
    Row::new().gap(Spacing::Md).align(Align::Center).children((
        Column::new().grow(1.0).shrink(1.0).basis(0).children((Text::new(name), caption(what))),
        setting_switch(name).checked(value).enabled(enabled).on_change(flip),
    ))
}

/// Reads a setting into a signal that starts as `T`'s default.
fn setting<T: Clone + Default + Send + 'static>(read: impl Fn(&Core) -> Result<T, String> + Clone + Send + 'static) -> Signal<T> {
    let value = signal(T::default());
    spawn_local(async move {
        if let Ok(read) = call(read).await {
            value.set(read);
        }
    });
    value
}

fn running() -> impl View {
    let session = use_store::<Session>();
    let error = signal(String::new());
    let login = setting(|c| c.get_launch_at_login());
    let (unlock, indexing, remote) =
        (setting(|c| c.get_auto_unlock()), setting(|c| c.get_auto_indexing()), setting(|c| c.get_remote_auto_refresh()));
    let core = crate::state::backend::core();
    let (tray_warning, login_warning) = (core.get_tray_warning(), core.get_launch_at_login_warning());
    // Turning the tray on or off ends launching at login: off, so nothing stays that can't be
    // seen here; on, so it starts from what's shown.
    let flip_tray = move |on: bool| {
        session.tray.set(on);
        error.set(String::new());
        spawn_local(async move {
            if let Err(e) = call(move |c| c.set_tray_enabled(on)).await {
                session.tray.set(!on);
                return error.set(e);
            }
            if let Err(e) = call(|c| c.set_launch_at_login(false)).await {
                error.set(e);
            }
            // As the system has it, whatever came of that.
            login.set(call(|c| c.get_launch_at_login()).await.unwrap_or(false));
        });
    };
    let flip_unlock = move |on: bool| {
        unlock.set(on);
        error.set(String::new());
        spawn_local(async move {
            if let Err(e) = run(|c| async move { c.set_auto_unlock(on).await }).await {
                // Turning it off always does; the error is that the key couldn't be deleted.
                unlock.set(false);
                error.set(e);
            }
        });
    };
    let tray_text = format!(
        "When enabled, closing the window keeps the app running in the system tray instead of quitting — scheduled backups run \
         whenever the app is unlocked, tray icon or not. {tray_warning}"
    );
    let login_text = move || {
        let how = if unlock.get() {
            "It starts hidden in the tray and scheduled backups resume immediately — open it from the tray icon."
        } else {
            "The app opens to the unlock screen; scheduled backups resume once you unlock it."
        };
        if session.tray.get() {
            format!("{how} {login_warning}")
        } else {
            "Requires the tray setting above — without it, closing the window quits the app.".into()
        }
    };
    Group::new().title("Running").gap(Spacing::Lg).children((
        switch_row("Keep app running in tray when window is closed", tray_text, session.tray, true, flip_tray),
        Show::new(move || !session.tray.get(), || caption("Warning: scheduled backups will not run while the app is closed.").color(Color::Warning)),
        row_line(),
        toggle("Start Resty Desktop at login", login_text, login, session.tray, error, |c, on| c.set_launch_at_login(on)),
        core.get_auto_unlock_supported().then(row_line).flatten(),
        core.get_auto_unlock_supported().then(|| {
            switch_row(
                "Unlock automatically at startup",
                "Your master key is stored in your system's credential manager so Resty can unlock itself at startup — including \
                 scheduled backups after a login launch. Anyone who can log into this computer will be able to use your \
                 repositories without the master password. If your credential manager is locked or unavailable when Resty starts, \
                 it falls back to asking for your master password.",
                unlock,
                true,
                flip_unlock,
            )
        }),
        row_line(),
        toggle(
            "Automatic background file indexing",
            "Pre-indexes file listings for every snapshot so browsing is instant. When disabled, file listings are still cached \
             on-demand the first time you browse a snapshot.",
            indexing,
            true,
            error,
            |c, on| c.set_auto_indexing(on),
        ),
        row_line(),
        toggle(
            "Auto-refresh data for remote repositories",
            "Remote repositories are refreshed and cached automatically, the same as local ones. Off by default, as it may incur \
             bandwidth charges with your cloud provider. Refreshing stats by hand always includes remote repositories.",
            remote,
            true,
            error,
            |c, on| c.set_remote_auto_refresh(on),
        ),
        error_text(error),
    ))
}

fn notifications() -> impl View {
    let error = signal(String::new());
    let value = signal(None::<NotificationSettings>);
    // Set while one save runs: the next sends whatever is set by then, all in one go.
    let (saving, dirty) = (signal(false), signal(false));
    let read = move || async move {
        if let Ok(read) = call(|c| c.get_notification_settings()).await
            && !dirty.get_untracked()
        {
            value.set(Some(read));
        }
    };
    spawn_local(read());
    let save = move || {
        dirty.set(true);
        if saving.get_untracked() {
            return;
        }
        saving.set(true);
        spawn_local(async move {
            while dirty.get_untracked() {
                dirty.set(false);
                let Some(now) = value.get_untracked() else { break };
                if let Err(e) = call(move |c| c.set_notification_settings(now)).await {
                    error.set(e);
                    // What's stored, unless something newer is waiting to be.
                    read().await;
                }
            }
            saving.set(false);
        });
    };
    let choice = move |name: &str, why: &str, get: fn(&NotificationSettings) -> bool, set: fn(&mut NotificationSettings, bool)| {
        Checkbox::new(name)
            .tooltip(why)
            .enabled(move || value.with(Option::is_some))
            .checked(move || value.with(|v| v.as_ref().is_some_and(get)))
            .on_change(move |on| {
                value.update(|v| {
                    if let Some(v) = v {
                        set(v, on);
                    }
                });
                save();
            })
    };
    Group::new().title("Notifications").gap(Spacing::Sm).children((
        caption(
            "Choose which desktop notifications appear for backups — manual and scheduled alike. Muting a category only hides the \
             notification; the backup still shows up in Logs and the Activity panel either way.",
        ),
        choice("Backup started", "", |v| v.started, |v, on| v.started = on),
        choice("Success (files changed)", "", |v| v.success_changed, |v, on| v.success_changed = on),
        choice("Success (no files changed)", "", |v| v.success_unchanged, |v, on| v.success_unchanged = on),
        choice(
            "Warnings",
            "Backups that saved a snapshot but couldn't read some files, or skipped a missing source path.",
            |v| v.warnings,
            |v, on| v.warnings = on,
        ),
        choice("Failures", "Includes cancelled backups.", |v| v.failures, |v, on| v.failures = on),
        error_text(error),
    ))
}

fn default_retention() -> impl View {
    let error = signal(String::new());
    // As stored. The switch waits for it: it saves it, so before that it would save nothing.
    let stored = signal(None::<DefaultRetention>);
    let fields = signal(RetentionFields::default());
    let (enabled, saving) = (signal(false), signal(false));
    let saved = Flash::new();
    let show = move |d: DefaultRetention| {
        batch(|| {
            enabled.set(d.enabled);
            fields.set(RetentionFields::of(Some(&d.policy)));
            stored.set(Some(d));
        });
    };
    spawn_local(async move {
        match call(|c| c.get_default_retention()).await {
            Ok(d) => show(d),
            Err(e) => error.set(e),
        }
    });
    let store = move |next: DefaultRetention, done: &'static str| {
        let Some(before) = stored.get_untracked() else { return };
        error.set(String::new());
        saving.set(true);
        let sent = DefaultRetention { enabled: next.enabled, policy: next.policy.clone() };
        spawn_local(async move {
            let result = call(move |c| c.set_default_retention(sent)).await;
            saving.set(false);
            match result {
                Ok(()) => {
                    show(next);
                    saved.show(done);
                }
                Err(e) => {
                    enabled.set(before.enabled);
                    error.set(e);
                }
            }
        });
    };
    // With the stored values, never ones half typed.
    let flip = move |on: bool| {
        if let Some(d) = stored.get_untracked() {
            enabled.set(on);
            store(DefaultRetention { enabled: on, policy: d.policy }, "");
        }
    };
    let save = move || match fields.with_untracked(RetentionFields::parse) {
        Ok(policy) => store(DefaultRetention { enabled: true, policy: policy.unwrap_or_default() }, "Saved"),
        Err(e) => error.set(e),
    };
    let no_rules = move || stored.with(|s| s.as_ref().is_some_and(|d| !has_effective_retention(&d.policy)));
    Group::new().title("Default Retention Policy").gap(Spacing::Md).children((
        Row::new().gap(Spacing::Md).align(Align::Center).children((
            Column::new().grow(1.0).shrink(1.0).basis(0).children((
                Text::new("Pre-fill new backup plans with a retention policy"),
                caption(
                    "Applies only when you create a backup plan — existing plans are never changed. Leave it off to start every plan \
                     with no retention, which is restic's own default.",
                ),
            )),
            setting_switch("Pre-fill new backup plans with a retention policy")
                .checked(enabled)
                .enabled(move || stored.with(Option::is_some) && !saving.get())
                .on_change(flip),
        )),
        Show::new(enabled, move || {
            Column::new().gap(Spacing::Sm).children((
                RetentionInputs::new().value(fields),
                Show::new(no_rules, || caption("No rules set — new plans will start with no retention.")),
                Row::new().gap(Spacing::Sm).align(Align::Center).children((
                    Button::new("Save Default").enabled(move || !saving.get()).on_click(save),
                    saved.view(),
                )),
            ))
        }),
        error_text(error),
    ))
}

const COMPRESSION: [(&str, &str); 5] = [
    ("auto", "auto — default, balanced compression"),
    ("off", "off — no compression, fastest"),
    ("fastest", "fastest — minimal compression, low CPU"),
    ("better", "better — more compression, more CPU"),
    ("max", "max — maximum compression, highest CPU"),
];

fn restic() -> impl View {
    let checks = use_store::<ResticChecks>().0;
    let error = signal(String::new());
    let (path, compression, folder) =
        (setting(|c| c.get_restic_path()), setting(|c| c.get_compression()), setting(|c| c.get_restore_path()));
    let saving = signal(false);
    let saved = Flash::new();
    let version = resource_on(move || checks.get(), |_| call(|c| c.get_restic_version()));
    let missing = move || version.with_error(|e| e.is_some());
    let save = move || {
        let (path, compression, folder) = (path.get_untracked(), compression.get_untracked(), folder.get_untracked());
        error.set(String::new());
        saving.set(true);
        spawn_local(async move {
            let result = call(move |c| {
                c.set_restic_path(path)?;
                c.set_compression(compression)?;
                c.set_restore_path(folder)
            })
            .await;
            saving.set(false);
            // The path may be saved though something after it wasn't.
            checks.update(|n| *n += 1);
            match result {
                Ok(()) => saved.show("Saved"),
                Err(e) => error.set(e),
            }
        });
    };
    let browse = move || {
        spawn_local(async move {
            if let Some(picked) = pick_folder(folder.get_untracked()).await {
                folder.set(picked);
            }
        });
    };
    Group::new().title("Restic and Restores").gap(Spacing::Md).children((
        labeled(
            "Restic Binary Path",
            (
                caption("Path to the restic executable. Defaults to restic (must be on PATH)."),
                TextInput::new().a11y_label("Restic Binary Path").placeholder("restic").bind(path),
                Show::new(missing, move || Text::new(move || version.error().unwrap_or_default()).color(Color::Error))
                    .fallback(move || caption(move || version.data().unwrap_or_default().trim().to_owned())),
                Show::new(missing, || {
                    caption(
                        "Restic must be installed separately, from restic.net or your package manager: brew install restic (macOS), \
                         apt install restic (Debian, Ubuntu), scoop install restic (Windows). If it's installed but still not \
                         found, restart Resty Desktop or enter its full path here.",
                    )
                    .selectable(true)
                }),
            ),
        ),
        labeled(
            "Backup Compression",
            (
                caption("The RESTIC_COMPRESSION level applied to all future backups."),
                Select::new("Backup Compression")
                    .options(COMPRESSION.map(|(_, name)| name))
                    .selected(move || compression.with(|c| COMPRESSION.iter().position(|(v, _)| v == c)).unwrap_or(0))
                    .on_change(move |i| compression.set(COMPRESSION[i].0.into())),
            ),
        ),
        labeled(
            "Default Restore Path",
            (
                caption("Pre-filled target folder when restoring. You can still change it per restore."),
                Row::new().gap(Spacing::Sm).align(Align::Center).children((
                    TextInput::new().a11y_label("Default Restore Path").placeholder("Select a folder…").bind(folder).grow(1.0).min_width(0),
                    Button::new("Browse…").on_click(browse),
                )),
            ),
        ),
        error_text(error),
        Row::new().gap(Spacing::Sm).align(Align::Center).children((
            Button::new("Save Settings").enabled(move || !saving.get()).on_click(save),
            saved.view(),
        )),
    ))
}

/// macOS only.
fn full_disk_access() -> impl View {
    let access = load(|c| Ok(Some(c.check_full_disk_access()?)));
    let granted = move || access.get().is_some_and(|a| a.granted);
    let open = || {
        spawn_local(async {
            let _ = call(|c| c.open_full_disk_access_settings()).await;
        });
    };
    let status = move || {
        if granted() {
            "Full Disk Access is enabled.".to_owned()
        } else {
            "Full Disk Access is not enabled. Open System Settings → Privacy & Security → Full Disk Access and add Resty Desktop to \
             avoid permission errors when backing up protected directories."
                .into()
        }
    };
    Show::new(move || access.get().is_some_and(|a| a.supported), move || {
        Group::new().title("Full Disk Access").gap(Spacing::Sm).children((
            caption(
                "Backing up protected directories like ~/Library, /System, and /private requires Full Disk Access. After an app \
                 update, macOS may revoke this grant and you'll need to re-add Resty Desktop.",
            ),
            Text::new(status).color(move || if granted() { Color::Success } else { Color::Warning }),
            Row::new().gap(Spacing::Sm).children((
                Button::new("Open Full Disk Access Settings").on_click(open),
                Button::new("Re-check").on_click(move || access.reload()),
            )),
        ))
    })
}

fn master_password() -> impl View {
    let (old, new, again) = (signal(String::new()), signal(String::new()), signal(String::new()));
    let (error, busy) = (signal(String::new()), signal(false));
    let changed = Flash::new();
    let change = move || {
        let (from, to) = (old.get_untracked(), new.get_untracked());
        if to.chars().count() < 8 {
            return error.set("New password must be at least 8 characters.".into());
        }
        if to != again.get_untracked() {
            return error.set("New passwords do not match.".into());
        }
        error.set(String::new());
        busy.set(true);
        spawn_local(async move {
            let result = run(|c| async move { c.change_master_password(from, to).await }).await;
            busy.set(false);
            match result {
                Ok(()) => {
                    batch(|| [old, new, again].into_iter().for_each(|field| field.set(String::new())));
                    changed.show("Password changed");
                }
                Err(e) => error.set(e),
            }
        });
    };
    let field = |name: &'static str, value: Signal<String>| labeled(name, PasswordInput::new().a11y_label(name).bind(value).on_submit(change));
    Group::new().title("Master Password").gap(Spacing::Md).children((
        caption(
            "Change the master password used to encrypt your repository credentials. All stored passwords are re-encrypted \
             immediately.",
        ),
        field("Current Password", old),
        field("New Password", new),
        field("Confirm New Password", again),
        error_text(error),
        Row::new().gap(Spacing::Sm).align(Align::Center).children((
            Button::new("Change Password").enabled(move || !busy.get()).on_click(change),
            changed.view(),
        )),
    ))
}

fn prune_all() -> impl View {
    let asking = signal(None::<usize>);
    let ask = move || {
        spawn_local(async move {
            let left_out = call(|c| Ok(c.list_repos()?.iter().filter(|r| r.read_only || r.append_only).count())).await;
            asking.set(Some(left_out.unwrap_or(0)));
        });
    };
    Group::new().title("Prune Repositories").gap(Spacing::Sm).children((
        caption(
            "Remove orphaned data from all repositories. This cleans up pack files not referenced by any snapshot, such as leftovers \
             from interrupted backups or manually forgotten snapshots.",
        ),
        Row::new().child(Button::new("Prune All Repositories…").on_click(ask)),
        prune_all_dialog(asking),
    ))
}

/// Something done to the database: what to say of it, and the size it left.
type CacheWork = std::pin::Pin<Box<dyn Future<Output = Result<(String, DbSize), String>>>>;

fn cache() -> impl View {
    let tasks = use_store::<Tasks>();
    let (error, busy) = (signal(String::new()), signal(false));
    let size = signal(None::<DbSize>);
    let done = Flash::new();
    spawn_local(async move {
        size.set(call(|c| c.get_db_size()).await.ok());
    });
    let cleaning = move || tasks.activity.with(|a| a.of_kind(TaskKind::Cleanup).next().map(|op| (op.done, op.fraction().unwrap_or(0.0))));
    let start = move |work: CacheWork| {
        busy.set(true);
        error.set(String::new());
        spawn_local(async move {
            let result = work.await;
            busy.set(false);
            match result {
                Ok((what, now)) => {
                    size.set(Some(now));
                    done.show(what);
                }
                Err(e) => error.set(e),
            }
        });
    };
    let clean = move || {
        start(Box::pin(async {
            let (removed, size) = run(|c| async move { c.clean_cache().await }).await?;
            let what = match removed {
                0 => "No orphaned entries".into(),
                n => format!("Removed {}", format::plural_of(n, "orphaned entry", "orphaned entries")),
            };
            Ok((what, size))
        }));
    };
    let clear = move || start(Box::pin(async { Ok(("Cleared".into(), run(|c| async move { c.clear_browse_cache().await }).await?)) }));
    let compress = move || start(Box::pin(async { Ok(("Compressed".into(), run(|c| async move { c.compress_database().await }).await?)) }));
    let current = move || {
        let Some(size) = size.get() else { return String::new() };
        let reclaimable = match size.reclaimable_bytes {
            0 => String::new(),
            n => format!(" · {} reclaimable", format::bytes(n)),
        };
        format!("Current DB Size: {}{reclaimable}", format::bytes(size.total_bytes))
    };
    let hint = move || match size.with(|s| s.as_ref().and_then(db_size_hint)) {
        Some(DbSizeHint::Compress { reclaimable, needed }) => format!(
            "Compress Database can reclaim about {}. It needs about {} of free disk space while it runs and pauses other app activity \
             until it finishes.",
            format::bytes(reclaimable),
            format::bytes(needed)
        ),
        Some(DbSizeHint::Large) => "This size is indexed file data, so Compress Database won't shrink it. Turning off auto-indexing, or \
                                    indexing only the snapshots you need to browse or search, keeps it smaller."
            .into(),
        None => String::new(),
    };
    let button = |name: &str, act: Box<dyn Fn()>| Button::new(name).enabled(move || !busy.get() && cleaning().is_none()).on_click(act);
    Group::new().title("Application Cache").gap(Spacing::Sm).children((
        caption(
            "Snapshot listings and repository stats are cached locally to speed up navigation. Clean Orphaned Data removes only \
             entries left behind by deleted repositories and forgotten snapshots, Clear All Cache wipes everything (rebuilt on next \
             use, run Compress Database afterward to reclaim the freed space), and Compress Database reclaims disk space left behind \
             by deleted rows without removing any data.",
        ),
        Row::new().gap(Spacing::Sm).wrap().align(Align::Center).children((
            button("Clean Orphaned Data", Box::new(clean)),
            button("Clear All Cache", Box::new(clear)),
            button("Compress Database", Box::new(compress)),
            Show::new(busy, || spinner("Working")),
            done.view(),
        )),
        Show::new(move || cleaning().is_some(), move || {
            Column::new().children((
                Progress::new("Cleaning up cache").value(move || cleaning().map_or(0.0, |c| c.1)),
                caption(move || format!("{} orphaned entries removed", format::count(cleaning().map_or(0, |c| c.0)))),
            ))
        }),
        error_text(error),
        caption(current),
        message(Color::SecondaryLabel, hint),
    ))
}
