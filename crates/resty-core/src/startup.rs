//! What happens once per launch, whichever frontend it is.

use std::fs::{File, OpenOptions, TryLockError};
use std::path::Path;

use crate::commands::cache::AppDb;
use crate::Core;

/// Written into the OS autostart entry, so a login launch is distinguishable from a hand launch.
pub const FROM_AUTOSTART_ARG: &str = "--from-autostart";

/// `Core::open`'s error when another process, of either frontend, has the database.
pub const ALREADY_RUNNING: &str = "Resty Desktop is already running. Quit it before starting this one.";

/// Takes the data folder for this process. Each frontend already keeps itself to one instance;
/// this is what keeps the two of them apart. A file system that can't lock doesn't stop the app.
pub(crate) fn lock_data_dir(dir: &Path) -> Result<File, String> {
    let path = dir.join("app.lock");
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .map_err(|e| format!("Could not open {}: {e}", path.display()))?;
    match file.try_lock() {
        Err(TryLockError::WouldBlock) => Err(ALREADY_RUNNING.to_string()),
        Err(TryLockError::Error(e)) => {
            eprintln!("could not lock {}: {e}", path.display());
            Ok(file)
        }
        Ok(()) => Ok(file),
    }
}

/// A login launch starts hidden only when all three are on: the OS-autostart marker, the tray
/// setting (there is otherwise no icon to bring the window back), and auto-unlock (otherwise
/// the app would sit locked and invisible doing nothing — the exact failure mode the old
/// "never launch hidden" decision existed to prevent). See docs/decisions.md. Pulled out as its
/// own function specifically so it's unit-testable —
/// don't drop any of the three conditions without updating `should_start_hidden_requires_all_three`.
fn should_start_hidden(from_autostart: bool, tray_on: bool, auto_unlock_on: bool) -> bool {
    from_autostart && tray_on && auto_unlock_on
}

impl Core {
    /// Whether closing the window hides it to the tray. Off if the setting can't be read.
    pub fn tray_on(&self) -> bool {
        self.setting_is_on("tray_enabled")
    }

    /// Whether this launch keeps its window hidden: see `should_start_hidden`.
    pub fn starts_hidden(&self) -> bool {
        // Only the OS autostart entry carries this arg.
        let from_autostart = std::env::args().any(|a| a == FROM_AUTOSTART_ARG);
        should_start_hidden(from_autostart, self.tray_on(), self.setting_is_on("auto_unlock"))
    }

    /// One-shot re-registration: entries written by an older build carry no
    /// `--from-autostart`, so a hidden start would never trigger for existing users.
    /// Enabling truncates and rewrites the plist / Run value / .desktop file with the
    /// current args. Guarded on being enabled so this never *creates* an entry, and —
    /// on Windows — never resurrects one the user switched off in Task Manager
    /// (the check there ANDs the Run value with the StartupApproved flag). The
    /// migrated flag is only written when the rewrite actually lands, so a
    /// Task-Manager-disabled user who re-enables later still gets migrated then.
    pub fn migrate_autostart_args(&self) {
        let db = self.state::<AppDb>();
        let host = self.0.host();
        if db.get_setting("autostart_args_migrated", "0").unwrap_or_default() != "1"
            && host.launch_at_login_enabled().unwrap_or(false)
            && host.enable_launch_at_login().is_ok()
        {
            let _ = db.set_setting("autostart_args_migrated", "1");
        }
    }

    fn setting_is_on(&self, key: &str) -> bool {
        self.state::<AppDb>().get_setting(key, "false").is_ok_and(|v| v == "true")
    }
}

/// The database holds file names, repo paths and webhook URLs: keep other local users out.
/// Best-effort, so an unusual filesystem doesn't stop the app from starting.
#[cfg(unix)]
pub(crate) fn restrict_to_owner(dir: &std::path::Path) {
    use std::os::unix::fs::PermissionsExt;
    if let Err(e) = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)) {
        eprintln!("could not restrict {}: {e}", dir.display());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Pins the "all three required" rule — see should_start_hidden's doc comment. Each of the
    // seven non-all-true combinations must stay false; only from_autostart && tray_on &&
    // auto_unlock_on may start hidden.
    #[test]
    fn should_start_hidden_requires_all_three() {
        assert!(should_start_hidden(true, true, true));
        assert!(!should_start_hidden(false, true, true));
        assert!(!should_start_hidden(true, false, true));
        assert!(!should_start_hidden(true, true, false));
        assert!(!should_start_hidden(false, false, true));
        assert!(!should_start_hidden(false, true, false));
        assert!(!should_start_hidden(true, false, false));
        assert!(!should_start_hidden(false, false, false));
    }

    #[test]
    fn a_data_folder_belongs_to_one_opener_at_a_time() {
        let dir = std::env::temp_dir().join(format!("resty-lock-{}", crate::tasks::new_operation_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let held = lock_data_dir(&dir).unwrap();
        assert_eq!(lock_data_dir(&dir).unwrap_err(), ALREADY_RUNNING);
        drop(held);
        assert!(lock_data_dir(&dir).is_ok());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn data_dir_is_restricted_to_its_owner() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("resty-perm-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        super::restrict_to_owner(&dir);
        let mode = std::fs::metadata(&dir).unwrap().permissions().mode();
        std::fs::remove_dir(&dir).unwrap();
        assert_eq!(mode & 0o777, 0o700);
    }
}
