//! Every command a frontend can run, as methods on [`Core`].
//!
//! The Rust counterpart of the web frontend's `src/lib/invoke.ts`: each method hands a command
//! function the shared state it needs. The Tauri app's `ipc.rs` exposes these one by one to the
//! web view; the native app calls them directly.
//!
//! Synchronous methods touch the database, and a few run restic: a frontend must keep them off
//! its UI thread.

use std::collections::HashMap;

use crate::backup_queue::QueueSnapshot;
use crate::commands::auth::AutoUnlockResult;
use crate::commands::backup_plan::DefaultRetention;
use crate::commands::browse::{ActiveIndexBatchStatus, FileEntry, IndexProgress, IndexStartOutcome, RepoFileHit};
use crate::commands::cache::{BackupHistoryEntry, BackupPlan, DbSize, PlanLastRun, Repository, RetentionPolicy, Schedule, WebhookProvider};
use crate::commands::notify::NotificationSettings;
use crate::commands::purge::{CheckedSet, PurgeCheck, PurgeOutcome, PurgeSummary};
use crate::commands::repo::{CheckResult, FullDiskAccessStatus, NewRepoInput, ResticStats};
use crate::commands::rest_probe::AppendOnlyProbe;
use crate::commands::snapshot::{BackupWarning, DiffResult, Snapshot, SnapshotStats};
use crate::commands::transfer::{ExportSummary, ImportPreview};
use crate::commands::webhook::WebhookPreview;
use crate::commands::{auth, backup_plan, browse, cache, notify, purge, repo, rest_probe, schedule, snapshot, transfer, webhook};
use crate::Core;

impl Core {
    // ── Auth ──
    pub fn is_app_setup(&self) -> Result<bool, String> {
        auth::is_app_setup(self.state())
    }

    pub async fn setup_master_password(&self, password: String) -> Result<(), String> {
        auth::setup_master_password(self.state(), self.state(), password).await
    }

    pub async fn unlock_app(&self, password: String) -> Result<(), String> {
        auth::unlock_app(self.app(), self.state(), self.state(), password).await
    }

    pub fn lock_app(&self) -> Result<(), String> {
        auth::lock_app(self.app(), self.state())
    }

    pub async fn change_master_password(&self, old_password: String, new_password: String) -> Result<(), String> {
        auth::change_master_password(self.app(), self.state(), self.state(), old_password, new_password).await
    }

    pub fn reset_app(&self) -> Result<(), String> {
        auth::reset_app(self.app(), self.state(), self.state())
    }

    pub fn get_auto_unlock(&self) -> Result<bool, String> {
        auth::get_auto_unlock(self.state())
    }

    pub fn get_auto_unlock_supported(&self) -> bool {
        auth::get_auto_unlock_supported()
    }

    pub async fn set_auto_unlock(&self, value: bool) -> Result<(), String> {
        auth::set_auto_unlock(self.app(), self.state(), self.state(), value).await
    }

    pub fn auto_unlock_needs_prompt_warning(&self) -> Result<bool, String> {
        auth::auto_unlock_needs_prompt_warning(self.app(), self.state())
    }

    pub async fn try_auto_unlock(&self) -> Result<AutoUnlockResult, String> {
        auth::try_auto_unlock(self.app(), self.state(), self.state()).await
    }


    // ── Repositories and app settings ──
    pub fn list_repos(&self) -> Result<Vec<Repository>, String> {
        repo::list_repos(self.state())
    }

    pub async fn add_repo(&self, input: NewRepoInput) -> Result<(), String> {
        repo::add_repo(self.state(), self.state(), input).await
    }

    pub async fn remove_repo(&self, repo_id: String) -> Result<(), String> {
        repo::remove_repo(self.app(), repo_id).await
    }

    pub async fn rename_repo(&self, repo_id: String, new_name: String) -> Result<(), String> {
        repo::rename_repo(self.state(), repo_id, new_name).await
    }

    pub async fn update_repo_path(&self, repo_id: String, new_path: String) -> Result<(), String> {
        repo::update_repo_path(self.state(), repo_id, new_path).await
    }

    pub async fn update_repo_defer_prune(&self, repo_id: String, defer_prune: bool) -> Result<(), String> {
        repo::update_repo_defer_prune(self.state(), repo_id, defer_prune).await
    }

    pub async fn update_repo_read_only(&self, repo_id: String, read_only: bool) -> Result<(), String> {
        repo::update_repo_read_only(self.state(), repo_id, read_only).await
    }

    pub async fn update_repo_insecure_tls(&self, repo_id: String, insecure_tls: bool) -> Result<(), String> {
        repo::update_repo_insecure_tls(self.state(), repo_id, insecure_tls).await
    }

    pub async fn update_repo_append_only(&self, repo_id: String, append_only: bool) -> Result<(), String> {
        repo::update_repo_append_only(self.state(), repo_id, append_only).await
    }

    pub async fn get_repo_password(&self, repo_id: String) -> Result<String, String> {
        repo::get_repo_password(self.state(), self.state(), repo_id).await
    }

    pub async fn get_repo_credentials(&self, repo_id: String) -> Result<Vec<(String, String)>, String> {
        repo::get_repo_credentials(self.state(), self.state(), repo_id).await
    }

    pub async fn update_repo_secrets(&self, repo_id: String, password: Option<String>, credentials: Option<Vec<(String, String)>>) -> Result<(), String> {
        repo::update_repo_secrets(self.state(), self.state(), repo_id, password, credentials).await
    }

    pub async fn init_repo(&self, input: NewRepoInput) -> Result<(), String> {
        repo::init_repo(self.state(), self.state(), input).await
    }

    pub async fn test_repo_connection(&self, path: String, password: String, read_only: bool, insecure_tls: bool, credentials: Vec<(String, String)>) -> Result<(), String> {
        repo::test_repo_connection(self.app(), self.state(), path, password, read_only, insecure_tls, credentials).await
    }

    pub fn get_repo_stats(&self, repo_id: String) -> Result<ResticStats, String> {
        repo::get_repo_stats(self.state(), repo_id)
    }

    pub async fn refresh_repo_stats(&self, repo_id: String) -> Result<ResticStats, String> {
        repo::refresh_repo_stats(self.app(), self.state(), self.state(), self.state(), repo_id).await
    }

    pub async fn check_repo(&self, repo_id: String) -> Result<CheckResult, String> {
        repo::check_repo(self.app(), self.state(), self.state(), self.state(), repo_id).await
    }

    pub fn get_restic_path(&self) -> Result<String, String> {
        repo::get_restic_path(self.state())
    }

    pub fn set_restic_path(&self, path: String) -> Result<(), String> {
        repo::set_restic_path(self.state(), path)
    }

    pub fn get_compression(&self) -> Result<String, String> {
        repo::get_compression(self.state())
    }

    pub fn set_compression(&self, value: String) -> Result<(), String> {
        repo::set_compression(self.state(), value)
    }

    pub fn get_restore_path(&self) -> Result<String, String> {
        repo::get_restore_path(self.app(), self.state())
    }

    pub fn get_app_data_excludes(&self) -> Vec<String> {
        repo::get_app_data_excludes(self.app())
    }

    pub fn set_restore_path(&self, path: String) -> Result<(), String> {
        repo::set_restore_path(self.state(), path)
    }

    pub fn get_restic_version(&self) -> Result<String, String> {
        repo::get_restic_version(self.state())
    }

    pub async fn prune_all_repos(&self) -> Result<(), String> {
        repo::prune_all_repos(self.app(), self.state(), self.state(), self.state(), self.state()).await
    }

    pub async fn prune_repo(&self, repo_id: String) -> Result<(), String> {
        repo::prune_repo(self.app(), self.state(), self.state(), self.state(), self.state(), repo_id).await
    }

    pub fn get_tray_enabled(&self) -> Result<bool, String> {
        repo::get_tray_enabled(self.state())
    }

    pub fn set_tray_enabled(&self, value: bool) -> Result<(), String> {
        repo::set_tray_enabled(self.state(), value)
    }

    pub fn get_tray_warning(&self) -> &'static str {
        repo::get_tray_warning()
    }

    pub fn get_launch_at_login(&self) -> Result<bool, String> {
        repo::get_launch_at_login(self.app())
    }

    pub fn set_launch_at_login(&self, value: bool) -> Result<(), String> {
        repo::set_launch_at_login(self.app(), value)
    }

    pub fn get_launch_at_login_warning(&self) -> &'static str {
        repo::get_launch_at_login_warning()
    }

    pub fn get_remote_auto_refresh(&self) -> Result<bool, String> {
        repo::get_remote_auto_refresh(self.state())
    }

    pub fn set_remote_auto_refresh(&self, value: bool) -> Result<(), String> {
        repo::set_remote_auto_refresh(self.state(), value)
    }

    pub fn get_auto_indexing(&self) -> Result<bool, String> {
        repo::get_auto_indexing(self.state())
    }

    pub fn set_auto_indexing(&self, value: bool) -> Result<(), String> {
        repo::set_auto_indexing(self.state(), value)
    }

    pub async fn cancel_prune(&self) -> Result<(), String> {
        repo::cancel_prune(self.app(), self.state()).await
    }

    pub fn check_full_disk_access(&self) -> Result<FullDiskAccessStatus, String> {
        repo::check_full_disk_access()
    }

    pub fn open_full_disk_access_settings(&self) -> Result<(), String> {
        repo::open_full_disk_access_settings()
    }


    // ── Append-only probe ──
    pub async fn detect_append_only(&self, path: String, insecure_tls: bool, credentials: Vec<(String, String)>) -> Result<AppendOnlyProbe, String> {
        rest_probe::detect_append_only(path, insecure_tls, credentials).await
    }


    // ── Notification settings ──
    pub fn get_notification_settings(&self) -> Result<NotificationSettings, String> {
        notify::get_notification_settings(self.state())
    }

    pub fn set_notification_settings(&self, value: NotificationSettings) -> Result<(), String> {
        notify::set_notification_settings(self.state(), value)
    }


    // ── Webhooks ──
    pub async fn test_webhook(&self, url: String, provider: WebhookProvider, template: Option<String>) -> Result<(), String> {
        webhook::test_webhook(url, provider, template).await
    }

    pub fn preview_webhook(&self, provider: WebhookProvider, template: Option<String>) -> Result<WebhookPreview, String> {
        webhook::preview_webhook(provider, template)
    }


    // ── Purge excluded files ──
    pub async fn get_purge_summary(&self, plan_id: String) -> Result<PurgeSummary, String> {
        purge::get_purge_summary(self.state(), self.state(), self.state(), plan_id).await
    }

    pub async fn check_purge(&self, plan_id: String) -> Result<PurgeCheck, String> {
        purge::check_purge(self.app(), self.state(), self.state(), self.state(), self.state(), plan_id).await
    }

    pub async fn run_purge(&self, plan_id: String, checked: Option<CheckedSet>, prune: bool) -> Result<PurgeOutcome, String> {
        purge::run_purge(self.app(), self.state(), self.state(), self.state(), self.state(), plan_id, checked, prune).await
    }

    pub async fn cancel_purge(&self) -> Result<(), String> {
        purge::cancel_purge(self.app(), self.state()).await
    }


    // ── Snapshots and backups ──
    pub async fn list_snapshots(&self, repo_id: String) -> Result<Vec<Snapshot>, String> {
        snapshot::list_snapshots(self.state(), repo_id).await
    }

    pub async fn refresh_snapshots(&self, repo_id: String) -> Result<Vec<Snapshot>, String> {
        snapshot::refresh_snapshots(self.state(), self.state(), self.state(), repo_id).await
    }

    pub async fn delete_snapshot(&self, repo_id: String, snapshot_ids: Vec<String>, prune: bool) -> Result<(), String> {
        snapshot::delete_snapshot(self.app(), self.state(), self.state(), self.state(), repo_id, snapshot_ids, prune).await
    }

    pub async fn tag_snapshot(&self, repo_id: String, snapshot_id: String, add_tags: Vec<String>, remove_tags: Vec<String>) -> Result<(), String> {
        snapshot::tag_snapshot(self.app(), self.state(), self.state(), self.state(), repo_id, snapshot_id, add_tags, remove_tags).await
    }

    pub async fn diff_snapshots(&self, repo_id: String, snapshot_a: String, snapshot_b: String) -> Result<DiffResult, String> {
        snapshot::diff_snapshots(self.app(), self.state(), self.state(), self.state(), repo_id, snapshot_a, snapshot_b).await
    }

    pub async fn get_snapshot_stats(&self, repo_id: String, snapshot_id: String) -> Result<SnapshotStats, String> {
        snapshot::get_snapshot_stats(self.app(), self.state(), self.state(), self.state(), repo_id, snapshot_id).await
    }

    pub fn run_backup(&self, plan_id: String) -> Result<String, String> {
        snapshot::run_backup(self.app(), self.state(), self.state(), self.state(), plan_id)
    }

    pub fn cancel_backup(&self, operation_id: String) {
        snapshot::cancel_backup(self.app(), self.state(), operation_id)
    }

    pub fn get_backup_queue(&self) -> QueueSnapshot {
        snapshot::get_backup_queue(self.state())
    }

    pub async fn copy_snapshot(&self, src_repo_id: String, dest_repo_id: String, snapshot_id: String) -> Result<(), String> {
        snapshot::copy_snapshot(self.app(), self.state(), self.state(), self.state(), self.state(), src_repo_id, dest_repo_id, snapshot_id).await
    }

    pub async fn cancel_copy(&self) -> Result<(), String> {
        snapshot::cancel_copy(self.app(), self.state()).await
    }

    pub async fn mirror_repo(&self, src_repo_id: String, dest_repo_id: String) -> Result<String, String> {
        snapshot::mirror_repo(self.app(), self.state(), self.state(), self.state(), src_repo_id, dest_repo_id).await
    }

    pub fn cancel_mirror(&self, operation_id: String) -> Result<(), String> {
        snapshot::cancel_mirror(self.app(), self.state(), operation_id)
    }

    pub async fn unlock_repo(&self, repo_id: String) -> Result<(), String> {
        snapshot::unlock_repo(self.app(), self.state(), self.state(), repo_id).await
    }

    pub async fn forget_by_plan(&self, repo_id: String, plan_id: Option<String>, tags: Vec<String>, paths: Vec<String>, retention: RetentionPolicy) -> Result<String, String> {
        snapshot::forget_by_plan(self.app(), repo_id, plan_id, tags, paths, retention).await
    }


    // ── Browse, restore and index ──
    pub async fn list_files(&self, repo_id: String, snapshot_id: String, path: Option<String>) -> Result<Vec<FileEntry>, String> {
        browse::list_files(self.app(), self.state(), self.state(), self.state(), repo_id, snapshot_id, path).await
    }

    pub async fn restore_path(&self, repo_id: String, snapshot_id: String, include_path: String, target_dir: String, strip_leading_path: bool) -> Result<(), String> {
        browse::restore_path(self.app(), self.state(), self.state(), self.state(), repo_id, snapshot_id, include_path, target_dir, strip_leading_path).await
    }

    pub async fn restore_snapshot(&self, repo_id: String, snapshot_id: String, target_dir: String) -> Result<(), String> {
        browse::restore_snapshot(self.app(), self.state(), self.state(), self.state(), self.state(), repo_id, snapshot_id, target_dir).await
    }

    pub async fn cancel_restore(&self) -> Result<(), String> {
        browse::cancel_restore(self.app(), self.state()).await
    }

    pub async fn index_snapshot(&self, repo_id: String, snapshot_id: String) -> Result<IndexStartOutcome, String> {
        browse::index_snapshot(self.app(), self.state(), self.state(), self.state(), repo_id, snapshot_id).await
    }

    pub async fn index_snapshots_batch(&self, repo_id: String, snapshot_ids: Vec<String>) -> Result<(), String> {
        browse::index_snapshots_batch(self.app(), self.state(), self.state(), self.state(), repo_id, snapshot_ids).await
    }

    pub fn cancel_index_batch(&self, operation_id: String) -> Result<(), String> {
        browse::cancel_index_batch(self.app(), self.state(), operation_id)
    }

    pub fn get_active_index_batch(&self, repo_id: String) -> Result<Option<ActiveIndexBatchStatus>, String> {
        browse::get_active_index_batch(self.state(), repo_id)
    }

    pub async fn search_snapshot_files(&self, repo_id: String, snapshot_id: String, query: String) -> Result<Vec<FileEntry>, String> {
        browse::search_snapshot_files(self.app(), self.state(), repo_id, snapshot_id, query).await
    }

    pub async fn search_repo_files(&self, repo_id: String, query: String) -> Result<Vec<RepoFileHit>, String> {
        browse::search_repo_files(self.app(), repo_id, query).await
    }

    pub fn get_snapshot_index_status(&self, repo_id: String) -> Result<HashMap<String, String>, String> {
        browse::get_snapshot_index_status(self.state(), repo_id)
    }

    pub fn clear_snapshot_index(&self, repo_id: String, snapshot_id: String) -> Result<(), String> {
        browse::clear_snapshot_index(self.state(), repo_id, snapshot_id)
    }

    pub async fn get_index_progress(&self) -> Result<IndexProgress, String> {
        browse::get_index_progress(self.app()).await
    }


    // ── Backup plans ──
    pub fn list_backup_plans(&self) -> Result<Vec<BackupPlan>, String> {
        backup_plan::list_backup_plans(self.state())
    }

    pub fn save_backup_plan(&self, plan: BackupPlan) -> Result<(), String> {
        backup_plan::save_backup_plan(self.state(), plan)
    }

    pub fn remove_backup_plan(&self, plan_id: String) -> Result<(), String> {
        backup_plan::remove_backup_plan(self.state(), plan_id)
    }

    pub fn get_default_retention(&self) -> Result<DefaultRetention, String> {
        backup_plan::get_default_retention(self.state())
    }

    pub fn set_default_retention(&self, value: DefaultRetention) -> Result<(), String> {
        backup_plan::set_default_retention(self.state(), value)
    }


    // ── Schedules ──
    pub fn list_schedules(&self) -> Result<Vec<Schedule>, String> {
        schedule::list_schedules(self.state())
    }

    pub fn save_schedule(&self, schedule: Schedule) -> Result<(), String> {
        schedule::save_schedule(self.app(), self.state(), schedule)
    }

    pub fn remove_schedule(&self, schedule_id: String) -> Result<(), String> {
        schedule::remove_schedule(self.app(), self.state(), schedule_id)
    }

    pub fn toggle_schedule(&self, schedule_id: String, enabled: bool) -> Result<(), String> {
        schedule::toggle_schedule(self.app(), self.state(), schedule_id, enabled)
    }

    pub fn describe_cron_expr(&self, cron_expr: String) -> String {
        schedule::describe_cron_expr(cron_expr)
    }


    // ── Cache and history ──
    pub async fn clear_browse_cache(&self) -> Result<DbSize, String> {
        cache::clear_browse_cache(self.app()).await
    }

    pub async fn clean_cache(&self) -> Result<(u64, DbSize), String> {
        cache::clean_cache(self.app()).await
    }

    pub async fn stop_cleanup(&self) -> Result<(), String> {
        cache::stop_cleanup(self.app(), self.state()).await
    }

    pub fn get_db_size(&self) -> Result<DbSize, String> {
        cache::get_db_size(self.state())
    }

    pub async fn compress_database(&self) -> Result<DbSize, String> {
        cache::compress_database(self.app()).await
    }

    pub fn list_backup_history(&self) -> Result<Vec<BackupHistoryEntry>, String> {
        cache::list_backup_history(self.state())
    }

    pub fn delete_backup_history(&self, before: Option<i64>) -> Result<usize, String> {
        cache::delete_backup_history(self.app(), self.state(), before)
    }

    pub fn get_backup_warnings(&self, history_id: String) -> Result<Vec<BackupWarning>, String> {
        cache::get_backup_warnings(self.state(), history_id)
    }

    pub fn list_plan_last_runs(&self) -> Result<Vec<PlanLastRun>, String> {
        cache::list_plan_last_runs(self.state())
    }


    // ── Import and export ──
    pub fn export_data(&self, out_path: String, export_password: Option<String>) -> Result<ExportSummary, String> {
        transfer::export_data(self.app(), self.state(), self.state(), out_path, export_password)
    }

    pub fn preview_import(&self, file_path: String, export_password: Option<String>) -> Result<ImportPreview, String> {
        transfer::preview_import(file_path, export_password)
    }

    pub fn import_data(&self, file_path: String, export_password: Option<String>) -> Result<ExportSummary, String> {
        transfer::import_data(self.state(), self.state(), file_path, export_password)
    }

    pub fn preview_backrest_import(&self, file_path: String) -> Result<ImportPreview, String> {
        transfer::preview_backrest_import(file_path)
    }

    pub fn import_backrest_config(&self, file_path: String) -> Result<ExportSummary, String> {
        transfer::import_backrest_config(self.state(), self.state(), file_path)
    }
}
