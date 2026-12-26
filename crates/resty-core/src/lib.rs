//! Resty Desktop without a window: the database, the restic calls, the backup lane and the
//! background sweeps. The Tauri app (`src-tauri` + `src/`) is its frontend.
//!
//! A frontend implements [`Host`], opens the [`Core`] and starts its background loops:
//!
//! ```ignore
//! let core = Core::open(host, dirs)?;
//! core.spawn_background();
//! core.run_backup(plan_id)?;          // commands are methods (api.rs)
//! ```

mod api;
mod backup_queue;
mod cache_warmer;
mod commands;
pub mod host;
#[cfg(test)]
mod restic_live;
pub mod rt;
mod scheduler;
mod startup;
mod tasks;
pub mod types;

use host::{AppBuilder, AppDirs, AppHandle, Host, State};
use rusqlite::Connection;

use backup_queue::BackupQueue;
use commands::cache::{
    AppDb, CleanupHandle, CopyHandle, IndexHandle, MasterKey, MirrorHandle, PruneHandle, PurgeHandle, RestoreHandle,
};
use commands::repo_locks::RepoLocks;

pub use startup::FROM_AUTOSTART_ARG;

/// The running app. Cheap to clone.
#[derive(Clone)]
pub struct Core(AppHandle);

impl Core {
    /// Opens the database in `dirs.data` and sets up every shared state.
    pub fn open(host: impl Host, dirs: AppDirs) -> Result<Core, String> {
        let data = dirs.data.clone().ok_or("Could not determine the app's data folder")?;
        std::fs::create_dir_all(&data).map_err(|e| format!("Could not create {}: {e}", data.display()))?;
        #[cfg(unix)]
        startup::restrict_to_owner(&data);
        let db_path = data.join("app_data.db");
        let conn = Connection::open(&db_path).map_err(|e| e.to_string())?;
        AppDb::init_schema(&conn).map_err(|e| e.to_string())?;

        let app = AppBuilder::new(host, dirs)
            .manage(AppDb::new(conn, db_path))
            .manage(MasterKey::new())
            .manage(CopyHandle::new())
            .manage(MirrorHandle::new())
            .manage(BackupQueue::new())
            .manage(PruneHandle::new())
            .manage(PurgeHandle::new())
            .manage(CleanupHandle::new())
            .manage(RestoreHandle::new())
            .manage(IndexHandle::new())
            .manage(RepoLocks::new())
            .build();
        Ok(Core(app))
    }

    /// Starts the backup lane and the cache sweeps. Call once.
    pub fn spawn_background(&self) {
        scheduler::spawn(self.app());
        cache_warmer::spawn(self.app());
    }

    /// Records the backups still waiting as cancelled. Call as the app exits.
    pub fn shut_down(&self) {
        scheduler::cancel_all_queued(&self.0);
    }

    /// Quitting now would interrupt a purge, or its dry run. A frontend refuses to quit and says why.
    pub fn is_purging(&self) -> bool {
        self.state::<PurgeHandle>().is_running()
    }

    pub fn is_locked(&self) -> bool {
        self.state::<MasterKey>().is_locked()
    }

    fn app(&self) -> AppHandle {
        self.0.clone()
    }

    fn state<T: Send + Sync + 'static>(&self) -> State<'_, T> {
        self.0.state()
    }
}
