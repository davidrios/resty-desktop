//! What the commands take and return, and the few rules a frontend needs to agree with them on
//! (which backend a path is, which repositories are remote, what counts as a retention rule).

pub use crate::backup_queue::{
    QueueSnapshot, QueuedView, RunInfo, RunPhase, RunResult, RunStatus, RunningView, QUEUE_EVENT, RUN_FINISHED_EVENT,
};
pub use crate::cache_warmer::is_remote;
pub use crate::commands::auth::AutoUnlockResult;
pub use crate::commands::backends::{detect_kind, supports_append_only, BackendKind};
pub use crate::commands::backup_plan::DefaultRetention;
pub use crate::commands::browse::{
    ActiveIndexBatchStatus, FileEntry, IndexProgress, IndexStartOutcome, RepoFileHit, RestoreProgress,
    INDEX_BATCH_ALREADY_ACTIVE_ERROR,
};
pub use crate::commands::cache::{
    BackupHistoryEntry, BackupPlan, DbSize, ExcludeFile, PlanLastRun, PlanWebhook, Repository, RetentionPolicy,
    Schedule, WebhookProvider, WebhookStages,
};
pub use crate::commands::notify::NotificationSettings;
pub use crate::commands::purge::{
    CheckedSet, PurgeCheck, PurgeOutcome, PurgeSummary, SkippedRule, TouchedSnapshot,
};
pub use crate::commands::repo::{
    insecure_tls_conflict, supports_insecure_tls, CheckResult, FullDiskAccessStatus, NewRepoInput, ResticStats,
};
pub use crate::commands::rest_probe::{AppendOnlyProbe, ProbeStatus};
pub use crate::commands::snapshot::{
    has_effective_retention, BackupOutcome, BackupWarning, DiffEntry, DiffResult, RetentionSkipReason, Snapshot,
    SnapshotStats, CANCELLED_BACKUP_ERROR, MAX_PACK_SIZE_MIB, MIN_PACK_SIZE_MIB, MIRROR_ALREADY_ACTIVE_ERROR,
};
pub use crate::commands::transfer::{ExportSummary, ImportPreview};
pub use crate::commands::webhook::{WebhookPreview, PLACEHOLDERS as WEBHOOK_PLACEHOLDERS};
pub use crate::tasks::{TaskEvent, TaskKind, TaskOrigin, TaskPhase, TaskProgress, TASK_EVENT};
