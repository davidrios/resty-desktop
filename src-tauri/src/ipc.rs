//! The commands the web frontend invokes (`src/lib/invoke.ts`), each a one-line call into
//! `resty-core`. No logic here: it belongs in `crates/resty-core/src/commands/`.
//!
//! `(async)` on a synchronous command keeps it off the main thread (lock, backup start and stop
//! write the history of cancelled backups).

use std::collections::HashMap;

use resty_core::types::{
    ActiveIndexBatchStatus, AppendOnlyProbe, AutoUnlockResult, BackupHistoryEntry, BackupPlan,
    BackupWarning, CheckResult, CheckedSet, DbSize, DefaultRetention, DiffResult, ExportSummary,
    FileEntry, FullDiskAccessStatus, ImportPreview, IndexProgress, IndexStartOutcome, NewRepoInput,
    NotificationSettings, PlanLastRun, PurgeCheck, PurgeOutcome, PurgeSummary, QueueSnapshot,
    RepoFileHit, Repository, ResticStats, RetentionPolicy, Schedule, Snapshot, SnapshotStats,
    WebhookPreview, WebhookProvider,
};
use resty_core::Core;
use tauri::State;

// ── Auth ──
#[tauri::command]
pub fn is_app_setup(core: State<'_, Core>) -> Result<bool, String> {
    core.is_app_setup()
}

#[tauri::command]
pub async fn setup_master_password(core: State<'_, Core>, password: String) -> Result<(), String> {
    core.setup_master_password(password).await
}

#[tauri::command]
pub async fn unlock_app(core: State<'_, Core>, password: String) -> Result<(), String> {
    core.unlock_app(password).await
}

#[tauri::command(async)]
pub fn lock_app(core: State<'_, Core>) -> Result<(), String> {
    core.lock_app()
}

#[tauri::command]
pub async fn change_master_password(core: State<'_, Core>, old_password: String, new_password: String) -> Result<(), String> {
    core.change_master_password(old_password, new_password).await
}

#[tauri::command]
pub fn reset_app(core: State<'_, Core>) -> Result<(), String> {
    core.reset_app()
}

#[tauri::command]
pub fn get_auto_unlock(core: State<'_, Core>) -> Result<bool, String> {
    core.get_auto_unlock()
}

#[tauri::command]
pub fn get_auto_unlock_supported(core: State<'_, Core>) -> bool {
    core.get_auto_unlock_supported()
}

#[tauri::command]
pub async fn set_auto_unlock(core: State<'_, Core>, value: bool) -> Result<(), String> {
    core.set_auto_unlock(value).await
}

#[tauri::command]
pub fn auto_unlock_needs_prompt_warning(core: State<'_, Core>) -> Result<bool, String> {
    core.auto_unlock_needs_prompt_warning()
}

#[tauri::command]
pub async fn try_auto_unlock(core: State<'_, Core>) -> Result<AutoUnlockResult, String> {
    core.try_auto_unlock().await
}


// ── Repositories and app settings ──
#[tauri::command]
pub fn list_repos(core: State<'_, Core>) -> Result<Vec<Repository>, String> {
    core.list_repos()
}

#[tauri::command]
pub async fn add_repo(core: State<'_, Core>, input: NewRepoInput) -> Result<(), String> {
    core.add_repo(input).await
}

#[tauri::command]
pub async fn remove_repo(core: State<'_, Core>, repo_id: String) -> Result<(), String> {
    core.remove_repo(repo_id).await
}

#[tauri::command]
pub async fn rename_repo(core: State<'_, Core>, repo_id: String, new_name: String) -> Result<(), String> {
    core.rename_repo(repo_id, new_name).await
}

#[tauri::command]
pub async fn update_repo_path(core: State<'_, Core>, repo_id: String, new_path: String) -> Result<(), String> {
    core.update_repo_path(repo_id, new_path).await
}

#[tauri::command]
pub async fn update_repo_defer_prune(core: State<'_, Core>, repo_id: String, defer_prune: bool) -> Result<(), String> {
    core.update_repo_defer_prune(repo_id, defer_prune).await
}

#[tauri::command]
pub async fn update_repo_read_only(core: State<'_, Core>, repo_id: String, read_only: bool) -> Result<(), String> {
    core.update_repo_read_only(repo_id, read_only).await
}

#[tauri::command]
pub async fn update_repo_insecure_tls(core: State<'_, Core>, repo_id: String, insecure_tls: bool) -> Result<(), String> {
    core.update_repo_insecure_tls(repo_id, insecure_tls).await
}

#[tauri::command]
pub async fn update_repo_append_only(core: State<'_, Core>, repo_id: String, append_only: bool) -> Result<(), String> {
    core.update_repo_append_only(repo_id, append_only).await
}

#[tauri::command]
pub async fn get_repo_password(core: State<'_, Core>, repo_id: String) -> Result<String, String> {
    core.get_repo_password(repo_id).await
}

#[tauri::command]
pub async fn get_repo_credentials(core: State<'_, Core>, repo_id: String) -> Result<Vec<(String, String)>, String> {
    core.get_repo_credentials(repo_id).await
}

#[tauri::command]
pub async fn update_repo_secrets(core: State<'_, Core>, repo_id: String, password: Option<String>, credentials: Option<Vec<(String, String)>>) -> Result<(), String> {
    core.update_repo_secrets(repo_id, password, credentials).await
}

#[tauri::command]
pub async fn init_repo(core: State<'_, Core>, input: NewRepoInput) -> Result<(), String> {
    core.init_repo(input).await
}

#[tauri::command]
pub async fn test_repo_connection(core: State<'_, Core>, path: String, password: String, read_only: bool, insecure_tls: bool, credentials: Vec<(String, String)>) -> Result<(), String> {
    core.test_repo_connection(path, password, read_only, insecure_tls, credentials).await
}

#[tauri::command]
pub fn get_repo_stats(core: State<'_, Core>, repo_id: String) -> Result<ResticStats, String> {
    core.get_repo_stats(repo_id)
}

#[tauri::command]
pub async fn refresh_repo_stats(core: State<'_, Core>, repo_id: String) -> Result<ResticStats, String> {
    core.refresh_repo_stats(repo_id).await
}

#[tauri::command]
pub async fn check_repo(core: State<'_, Core>, repo_id: String) -> Result<CheckResult, String> {
    core.check_repo(repo_id).await
}

#[tauri::command]
pub fn get_restic_path(core: State<'_, Core>) -> Result<String, String> {
    core.get_restic_path()
}

#[tauri::command]
pub fn set_restic_path(core: State<'_, Core>, path: String) -> Result<(), String> {
    core.set_restic_path(path)
}

#[tauri::command]
pub fn get_compression(core: State<'_, Core>) -> Result<String, String> {
    core.get_compression()
}

#[tauri::command]
pub fn set_compression(core: State<'_, Core>, value: String) -> Result<(), String> {
    core.set_compression(value)
}

#[tauri::command]
pub fn get_restore_path(core: State<'_, Core>) -> Result<String, String> {
    core.get_restore_path()
}

#[tauri::command]
pub fn get_app_data_excludes(core: State<'_, Core>) -> Vec<String> {
    core.get_app_data_excludes()
}

#[tauri::command]
pub fn set_restore_path(core: State<'_, Core>, path: String) -> Result<(), String> {
    core.set_restore_path(path)
}

#[tauri::command]
pub fn get_restic_version(core: State<'_, Core>) -> Result<String, String> {
    core.get_restic_version()
}

#[tauri::command]
pub async fn prune_all_repos(core: State<'_, Core>) -> Result<(), String> {
    core.prune_all_repos().await
}

#[tauri::command]
pub async fn prune_repo(core: State<'_, Core>, repo_id: String) -> Result<(), String> {
    core.prune_repo(repo_id).await
}

#[tauri::command]
pub fn get_tray_enabled(core: State<'_, Core>) -> Result<bool, String> {
    core.get_tray_enabled()
}

#[tauri::command]
pub fn set_tray_enabled(core: State<'_, Core>, value: bool) -> Result<(), String> {
    core.set_tray_enabled(value)
}

#[tauri::command]
pub fn get_tray_warning(core: State<'_, Core>) -> &'static str {
    core.get_tray_warning()
}

#[tauri::command]
pub fn get_launch_at_login(core: State<'_, Core>) -> Result<bool, String> {
    core.get_launch_at_login()
}

#[tauri::command]
pub fn set_launch_at_login(core: State<'_, Core>, value: bool) -> Result<(), String> {
    core.set_launch_at_login(value)
}

#[tauri::command]
pub fn get_launch_at_login_warning(core: State<'_, Core>) -> &'static str {
    core.get_launch_at_login_warning()
}

#[tauri::command]
pub fn get_remote_auto_refresh(core: State<'_, Core>) -> Result<bool, String> {
    core.get_remote_auto_refresh()
}

#[tauri::command]
pub fn set_remote_auto_refresh(core: State<'_, Core>, value: bool) -> Result<(), String> {
    core.set_remote_auto_refresh(value)
}

#[tauri::command]
pub fn get_auto_indexing(core: State<'_, Core>) -> Result<bool, String> {
    core.get_auto_indexing()
}

#[tauri::command]
pub fn set_auto_indexing(core: State<'_, Core>, value: bool) -> Result<(), String> {
    core.set_auto_indexing(value)
}

#[tauri::command]
pub async fn cancel_prune(core: State<'_, Core>) -> Result<(), String> {
    core.cancel_prune().await
}

#[tauri::command]
pub fn check_full_disk_access(core: State<'_, Core>) -> Result<FullDiskAccessStatus, String> {
    core.check_full_disk_access()
}

#[tauri::command]
pub fn open_full_disk_access_settings(core: State<'_, Core>) -> Result<(), String> {
    core.open_full_disk_access_settings()
}


// ── Append-only probe ──
#[tauri::command]
pub async fn detect_append_only(core: State<'_, Core>, path: String, insecure_tls: bool, credentials: Vec<(String, String)>) -> Result<AppendOnlyProbe, String> {
    core.detect_append_only(path, insecure_tls, credentials).await
}


// ── Notification settings ──
#[tauri::command]
pub fn get_notification_settings(core: State<'_, Core>) -> Result<NotificationSettings, String> {
    core.get_notification_settings()
}

#[tauri::command]
pub fn set_notification_settings(core: State<'_, Core>, value: NotificationSettings) -> Result<(), String> {
    core.set_notification_settings(value)
}


// ── Webhooks ──
#[tauri::command]
pub async fn test_webhook(core: State<'_, Core>, url: String, provider: WebhookProvider, template: Option<String>) -> Result<(), String> {
    core.test_webhook(url, provider, template).await
}

#[tauri::command]
pub fn preview_webhook(core: State<'_, Core>, provider: WebhookProvider, template: Option<String>) -> Result<WebhookPreview, String> {
    core.preview_webhook(provider, template)
}


// ── Purge excluded files ──
#[tauri::command]
pub async fn get_purge_summary(core: State<'_, Core>, plan_id: String) -> Result<PurgeSummary, String> {
    core.get_purge_summary(plan_id).await
}

#[tauri::command]
pub async fn check_purge(core: State<'_, Core>, plan_id: String) -> Result<PurgeCheck, String> {
    core.check_purge(plan_id).await
}

#[tauri::command]
pub async fn run_purge(core: State<'_, Core>, plan_id: String, checked: Option<CheckedSet>, prune: bool) -> Result<PurgeOutcome, String> {
    core.run_purge(plan_id, checked, prune).await
}

#[tauri::command]
pub async fn cancel_purge(core: State<'_, Core>) -> Result<(), String> {
    core.cancel_purge().await
}


// ── Snapshots and backups ──
#[tauri::command]
pub async fn list_snapshots(core: State<'_, Core>, repo_id: String) -> Result<Vec<Snapshot>, String> {
    core.list_snapshots(repo_id).await
}

#[tauri::command]
pub async fn refresh_snapshots(core: State<'_, Core>, repo_id: String) -> Result<Vec<Snapshot>, String> {
    core.refresh_snapshots(repo_id).await
}

#[tauri::command]
pub async fn delete_snapshot(core: State<'_, Core>, repo_id: String, snapshot_ids: Vec<String>, prune: bool) -> Result<(), String> {
    core.delete_snapshot(repo_id, snapshot_ids, prune).await
}

#[tauri::command]
pub async fn tag_snapshot(core: State<'_, Core>, repo_id: String, snapshot_id: String, add_tags: Vec<String>, remove_tags: Vec<String>) -> Result<(), String> {
    core.tag_snapshot(repo_id, snapshot_id, add_tags, remove_tags).await
}

#[tauri::command]
pub async fn diff_snapshots(core: State<'_, Core>, repo_id: String, snapshot_a: String, snapshot_b: String) -> Result<DiffResult, String> {
    core.diff_snapshots(repo_id, snapshot_a, snapshot_b).await
}

#[tauri::command]
pub async fn get_snapshot_stats(core: State<'_, Core>, repo_id: String, snapshot_id: String) -> Result<SnapshotStats, String> {
    core.get_snapshot_stats(repo_id, snapshot_id).await
}

#[tauri::command(async)]
pub fn run_backup(core: State<'_, Core>, plan_id: String) -> Result<String, String> {
    core.run_backup(plan_id)
}

#[tauri::command(async)]
pub fn cancel_backup(core: State<'_, Core>, operation_id: String) {
    core.cancel_backup(operation_id)
}

#[tauri::command]
pub fn get_backup_queue(core: State<'_, Core>) -> QueueSnapshot {
    core.get_backup_queue()
}

#[tauri::command]
pub async fn copy_snapshot(core: State<'_, Core>, src_repo_id: String, dest_repo_id: String, snapshot_id: String) -> Result<(), String> {
    core.copy_snapshot(src_repo_id, dest_repo_id, snapshot_id).await
}

#[tauri::command]
pub async fn cancel_copy(core: State<'_, Core>) -> Result<(), String> {
    core.cancel_copy().await
}

#[tauri::command]
pub async fn mirror_repo(core: State<'_, Core>, src_repo_id: String, dest_repo_id: String) -> Result<String, String> {
    core.mirror_repo(src_repo_id, dest_repo_id).await
}

#[tauri::command]
pub fn cancel_mirror(core: State<'_, Core>, operation_id: String) -> Result<(), String> {
    core.cancel_mirror(operation_id)
}

#[tauri::command]
pub async fn unlock_repo(core: State<'_, Core>, repo_id: String) -> Result<(), String> {
    core.unlock_repo(repo_id).await
}

#[tauri::command]
pub async fn forget_by_plan(core: State<'_, Core>, repo_id: String, plan_id: Option<String>, tags: Vec<String>, paths: Vec<String>, retention: RetentionPolicy) -> Result<String, String> {
    core.forget_by_plan(repo_id, plan_id, tags, paths, retention).await
}


// ── Browse, restore and index ──
#[tauri::command]
pub async fn list_files(core: State<'_, Core>, repo_id: String, snapshot_id: String, path: Option<String>) -> Result<Vec<FileEntry>, String> {
    core.list_files(repo_id, snapshot_id, path).await
}

#[tauri::command]
pub async fn restore_path(core: State<'_, Core>, repo_id: String, snapshot_id: String, include_path: String, target_dir: String, strip_leading_path: bool) -> Result<(), String> {
    core.restore_path(repo_id, snapshot_id, include_path, target_dir, strip_leading_path).await
}

#[tauri::command]
pub async fn restore_snapshot(core: State<'_, Core>, repo_id: String, snapshot_id: String, target_dir: String) -> Result<(), String> {
    core.restore_snapshot(repo_id, snapshot_id, target_dir).await
}

#[tauri::command]
pub async fn cancel_restore(core: State<'_, Core>) -> Result<(), String> {
    core.cancel_restore().await
}

#[tauri::command]
pub async fn index_snapshot(core: State<'_, Core>, repo_id: String, snapshot_id: String) -> Result<IndexStartOutcome, String> {
    core.index_snapshot(repo_id, snapshot_id).await
}

#[tauri::command]
pub async fn index_snapshots_batch(core: State<'_, Core>, repo_id: String, snapshot_ids: Vec<String>) -> Result<(), String> {
    core.index_snapshots_batch(repo_id, snapshot_ids).await
}

#[tauri::command]
pub fn cancel_index_batch(core: State<'_, Core>, operation_id: String) -> Result<(), String> {
    core.cancel_index_batch(operation_id)
}

#[tauri::command]
pub fn get_active_index_batch(core: State<'_, Core>, repo_id: String) -> Result<Option<ActiveIndexBatchStatus>, String> {
    core.get_active_index_batch(repo_id)
}

#[tauri::command]
pub async fn search_snapshot_files(core: State<'_, Core>, repo_id: String, snapshot_id: String, query: String) -> Result<Vec<FileEntry>, String> {
    core.search_snapshot_files(repo_id, snapshot_id, query).await
}

#[tauri::command]
pub async fn search_repo_files(core: State<'_, Core>, repo_id: String, query: String) -> Result<Vec<RepoFileHit>, String> {
    core.search_repo_files(repo_id, query).await
}

#[tauri::command]
pub fn get_snapshot_index_status(core: State<'_, Core>, repo_id: String) -> Result<HashMap<String, String>, String> {
    core.get_snapshot_index_status(repo_id)
}

#[tauri::command]
pub fn clear_snapshot_index(core: State<'_, Core>, repo_id: String, snapshot_id: String) -> Result<(), String> {
    core.clear_snapshot_index(repo_id, snapshot_id)
}

#[tauri::command]
pub async fn get_index_progress(core: State<'_, Core>) -> Result<IndexProgress, String> {
    core.get_index_progress().await
}


// ── Backup plans ──
#[tauri::command]
pub fn list_backup_plans(core: State<'_, Core>) -> Result<Vec<BackupPlan>, String> {
    core.list_backup_plans()
}

#[tauri::command]
pub fn save_backup_plan(core: State<'_, Core>, plan: BackupPlan) -> Result<(), String> {
    core.save_backup_plan(plan)
}

#[tauri::command]
pub fn remove_backup_plan(core: State<'_, Core>, plan_id: String) -> Result<(), String> {
    core.remove_backup_plan(plan_id)
}

#[tauri::command]
pub fn get_default_retention(core: State<'_, Core>) -> Result<DefaultRetention, String> {
    core.get_default_retention()
}

#[tauri::command]
pub fn set_default_retention(core: State<'_, Core>, value: DefaultRetention) -> Result<(), String> {
    core.set_default_retention(value)
}


// ── Schedules ──
#[tauri::command]
pub fn list_schedules(core: State<'_, Core>) -> Result<Vec<Schedule>, String> {
    core.list_schedules()
}

#[tauri::command]
pub fn save_schedule(core: State<'_, Core>, schedule: Schedule) -> Result<(), String> {
    core.save_schedule(schedule)
}

#[tauri::command]
pub fn remove_schedule(core: State<'_, Core>, schedule_id: String) -> Result<(), String> {
    core.remove_schedule(schedule_id)
}

#[tauri::command]
pub fn toggle_schedule(core: State<'_, Core>, schedule_id: String, enabled: bool) -> Result<(), String> {
    core.toggle_schedule(schedule_id, enabled)
}

#[tauri::command]
pub fn describe_cron_expr(core: State<'_, Core>, cron_expr: String) -> String {
    core.describe_cron_expr(cron_expr)
}


// ── Cache and history ──
#[tauri::command]
pub async fn clear_browse_cache(core: State<'_, Core>) -> Result<DbSize, String> {
    core.clear_browse_cache().await
}

#[tauri::command]
pub async fn clean_cache(core: State<'_, Core>) -> Result<(u64, DbSize), String> {
    core.clean_cache().await
}

#[tauri::command]
pub async fn stop_cleanup(core: State<'_, Core>) -> Result<(), String> {
    core.stop_cleanup().await
}

#[tauri::command]
pub fn get_db_size(core: State<'_, Core>) -> Result<DbSize, String> {
    core.get_db_size()
}

#[tauri::command]
pub async fn compress_database(core: State<'_, Core>) -> Result<DbSize, String> {
    core.compress_database().await
}

#[tauri::command]
pub fn list_backup_history(core: State<'_, Core>) -> Result<Vec<BackupHistoryEntry>, String> {
    core.list_backup_history()
}

#[tauri::command]
pub fn delete_backup_history(core: State<'_, Core>, before: Option<i64>) -> Result<usize, String> {
    core.delete_backup_history(before)
}

#[tauri::command]
pub fn get_backup_warnings(core: State<'_, Core>, history_id: String) -> Result<Vec<BackupWarning>, String> {
    core.get_backup_warnings(history_id)
}

#[tauri::command]
pub fn list_plan_last_runs(core: State<'_, Core>) -> Result<Vec<PlanLastRun>, String> {
    core.list_plan_last_runs()
}


// ── Import and export ──
#[tauri::command]
pub fn export_data(core: State<'_, Core>, out_path: String, export_password: Option<String>) -> Result<ExportSummary, String> {
    core.export_data(out_path, export_password)
}

#[tauri::command]
pub fn preview_import(core: State<'_, Core>, file_path: String, export_password: Option<String>) -> Result<ImportPreview, String> {
    core.preview_import(file_path, export_password)
}

#[tauri::command]
pub fn import_data(core: State<'_, Core>, file_path: String, export_password: Option<String>) -> Result<ExportSummary, String> {
    core.import_data(file_path, export_password)
}

#[tauri::command]
pub fn preview_backrest_import(core: State<'_, Core>, file_path: String) -> Result<ImportPreview, String> {
    core.preview_backrest_import(file_path)
}

#[tauri::command]
pub fn import_backrest_config(core: State<'_, Core>, file_path: String) -> Result<ExportSummary, String> {
    core.import_backrest_config(file_path)
}
