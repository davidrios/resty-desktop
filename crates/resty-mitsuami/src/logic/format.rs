//! Display formatters (`src/lib/format.ts`). Dates and numbers are written by the platform.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use mitsuami::core::l10n::{DateTimeFormat, DateTimeStyle, NumberFormat, format_date_time, format_number};
use resty_core::types::{BackupPlan, DbSize, ResticStats};

const KB: f64 = 1024.0;

pub fn bytes(n: u64) -> String {
    let b = n as f64;
    match b {
        b if b < KB => format!("{n} B"),
        b if b < KB.powi(2) => format!("{:.1} KB", b / KB),
        b if b < KB.powi(3) => format!("{:.1} MB", b / KB.powi(2)),
        b if b < KB.powi(4) => format!("{:.2} GB", b / KB.powi(3)),
        b => format!("{:.2} TB", b / KB.powi(4)),
    }
}

/// Like `bytes`, with a dash for a missing or zero size.
pub fn size(n: Option<u64>) -> String {
    match n {
        None | Some(0) => "—".into(),
        Some(n) => bytes(n),
    }
}

pub fn count(n: u64) -> String {
    format_number(n as f64, &NumberFormat::default())
}

/// `3 snapshots`, `1 snapshot`.
pub fn plural(n: u64, word: &str) -> String {
    format!("{} {word}{}", count(n), if n == 1 { "" } else { "s" })
}

/// `plural` for words an "s" doesn't make plural.
pub fn plural_of(n: u64, one: &str, many: &str) -> String {
    format!("{} {}", count(n), if n == 1 { one } else { many })
}

/// What Settings says about the database's size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DbSizeHint {
    /// Compressing gives back a meaningful share, and needs this much free disk while it runs.
    Compress { reclaimable: u64, needed: u64 },
    /// Big, but all live index data: compressing won't help.
    Large,
}

const DB_COMPRESS_MIN_BYTES: u64 = 100 * 1024 * 1024;
const DB_LARGE_BYTES: u64 = 1024 * 1024 * 1024;

pub fn db_size_hint(size: &DbSize) -> Option<DbSizeHint> {
    let (total, reclaimable) = (size.total_bytes, size.reclaimable_bytes);
    if reclaimable >= DB_COMPRESS_MIN_BYTES && reclaimable as f64 >= total as f64 * 0.1 {
        return Some(DbSizeHint::Compress { reclaimable, needed: total.saturating_sub(reclaimable) });
    }
    (total >= DB_LARGE_BYTES).then_some(DbSizeHint::Large)
}

/// A repository's size: the stored size first when it's known, else the restore size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoSize {
    pub primary: String,
    pub secondary: String,
    pub tooltip: String,
}

pub fn repo_size(stats: &ResticStats) -> RepoSize {
    let snapshots = plural(stats.snapshots_count, "snapshot");
    let Some(raw) = stats.raw_size else {
        return RepoSize { primary: bytes(stats.total_size), secondary: snapshots, tooltip: String::new() };
    };
    let saving = if stats.total_size > 0 { (1.0 - raw as f64 / stats.total_size as f64).max(0.0) } else { 0.0 };
    let total = bytes(stats.total_size);
    RepoSize {
        primary: bytes(raw),
        secondary: format!("{total} · {snapshots}"),
        tooltip: format!(
            "Stored {} of {total} restorable — {:.0}% saved by compression + deduplication.",
            bytes(raw),
            saving * 100.0
        ),
    }
}

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

fn system_time(unix: i64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(unix.max(0) as u64)
}

/// Unix seconds as a date and time.
pub fn date(unix: i64) -> String {
    let format = DateTimeFormat { date: Some(DateTimeStyle::Short), time: Some(DateTimeStyle::Medium) };
    format_date_time(system_time(unix), &format)
}

/// Seconds since the epoch of restic's RFC 3339 times, whatever their offset.
pub fn parse_time(rfc3339: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(rfc3339).ok().map(|t| t.timestamp())
}

/// restic's time as a date and time, or as it is if it can't be read.
pub fn date_of(rfc3339: &str) -> String {
    parse_time(rfc3339).map_or_else(|| rfc3339.to_owned(), date)
}

/// restic's time as a date only, for file listings.
pub fn day_of(rfc3339: &str) -> String {
    let format = DateTimeFormat { date: Some(DateTimeStyle::Short), time: None };
    parse_time(rfc3339).map_or_else(|| rfc3339.to_owned(), |t| format_date_time(system_time(t), &format))
}

pub fn timestamp(unix: Option<i64>) -> String {
    match unix {
        None | Some(0) => "Never".into(),
        Some(t) => date(t),
    }
}

pub fn duration(secs: u64) -> String {
    match secs {
        s if s < 60 => format!("{s}s"),
        s if s < 3600 => format!("{}m {}s", s / 60, s % 60),
        s => format!("{}h {}m", s / 3600, (s % 3600) / 60),
    }
}

/// `duration`, with tenths under a minute.
pub fn precise_duration(secs: f64) -> String {
    if secs < 60.0 { format!("{secs:.1}s") } else { duration(secs as u64) }
}

/// `in 3 hours`, `10 min ago`.
pub fn relative(unix: i64) -> String {
    relative_to(unix, now())
}

fn relative_to(unix: i64, now: i64) -> String {
    let (future, abs) = (unix >= now, (unix - now).unsigned_abs());
    let round = |unit: u64| (abs + unit / 2) / unit;
    let (amount, unit) = match abs {
        a if a < 60 => return if future { "in under a minute" } else { "just now" }.into(),
        a if a < 3600 => (round(60), "min"),
        a if a < 86400 => (round(3600), "hour"),
        _ => (round(86400), "day"),
    };
    let unit = format!("{unit}{}", if amount == 1 { "" } else { "s" });
    if future { format!("in {amount} {unit}") } else { format!("{amount} {unit} ago") }
}

/// An enabled schedule whose time has passed, waiting for the scheduler to pick it up.
pub fn is_overdue(unix: Option<i64>) -> bool {
    unix.is_some_and(|t| t != 0 && t <= now())
}

/// Up to `limit` lines, then how many more there are: for tooltips.
pub fn capped_lines(items: &[String], limit: usize) -> String {
    let mut lines: Vec<String> = items.iter().take(limit).cloned().collect();
    if items.len() > limit {
        lines.push(format!("+{} more", items.len() - limit));
    }
    lines.join("\n")
}

/// `3 paths`, `2 paths · 1 list file`.
pub fn plan_sources(plan: &BackupPlan) -> String {
    let (paths, lists) = (plan.paths.len() as u64, plan.files_from.len() as u64);
    let mut parts = Vec::new();
    if paths > 0 || lists == 0 {
        parts.push(plural(paths, "path"));
    }
    if lists > 0 {
        parts.push(plural(lists, "list file"));
    }
    parts.join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_pick_a_unit() {
        assert_eq!(bytes(0), "0 B");
        assert_eq!(bytes(1023), "1023 B");
        assert_eq!(bytes(1536), "1.5 KB");
        assert_eq!(bytes(5 * 1024 * 1024), "5.0 MB");
        assert_eq!(bytes(3 * 1024 * 1024 * 1024 / 2), "1.50 GB");
        assert_eq!(bytes(2 * 1024u64.pow(4)), "2.00 TB");
        assert_eq!(size(None), "—");
        assert_eq!(size(Some(0)), "—");
        assert_eq!(size(Some(1)), "1 B");
    }

    #[test]
    fn durations() {
        assert_eq!(duration(5), "5s");
        assert_eq!(duration(125), "2m 5s");
        assert_eq!(duration(3661), "1h 1m");
        assert_eq!(precise_duration(5.25), "5.2s");
        assert_eq!(precise_duration(125.9), "2m 5s");
    }

    #[test]
    fn relative_times_round_to_the_unit() {
        let now = 1_000_000;
        assert_eq!(relative_to(now, now), "in under a minute");
        assert_eq!(relative_to(now - 30, now), "just now");
        assert_eq!(relative_to(now - 60, now), "1 min ago");
        assert_eq!(relative_to(now - 600, now), "10 mins ago");
        assert_eq!(relative_to(now + 3 * 3600, now), "in 3 hours");
        assert_eq!(relative_to(now + 4 * 86400, now), "in 4 days");
        assert_eq!(relative_to(now - 86400, now), "1 day ago");
    }

    #[test]
    fn the_stored_size_leads_when_known() {
        let mut stats = ResticStats {
            total_size: 1000,
            total_file_count: 1,
            snapshots_count: 1,
            raw_size: None,
            cached_at: None,
        };
        assert_eq!(repo_size(&stats).primary, "1000 B");
        assert_eq!(repo_size(&stats).secondary, "1 snapshot");
        assert_eq!(repo_size(&stats).tooltip, "");
        stats.raw_size = Some(250);
        stats.snapshots_count = 2;
        let size = repo_size(&stats);
        assert_eq!((size.primary.as_str(), size.secondary.as_str()), ("250 B", "1000 B · 2 snapshots"));
        assert!(size.tooltip.contains("75% saved"), "{}", size.tooltip);
        // Metadata can outweigh the data in a tiny repository: never a negative saving.
        stats.raw_size = Some(5000);
        assert!(repo_size(&stats).tooltip.contains("0% saved"));
    }

    #[test]
    fn the_database_hint_needs_a_meaningful_share() {
        let mb = 1024 * 1024;
        let hint = |total_bytes, reclaimable_bytes| db_size_hint(&DbSize { total_bytes, reclaimable_bytes });
        assert_eq!(hint(500 * mb, 99 * mb), None);
        assert_eq!(hint(500 * mb, 200 * mb), Some(DbSizeHint::Compress { reclaimable: 200 * mb, needed: 300 * mb }));
        // 100 MB of 2 GB is under a tenth.
        assert_eq!(hint(2048 * mb, 100 * mb), Some(DbSizeHint::Large));
        assert_eq!(hint(2048 * mb, 0), Some(DbSizeHint::Large));
    }

    #[test]
    fn long_lists_are_capped() {
        let items: Vec<String> = (1..=4).map(|n| n.to_string()).collect();
        assert_eq!(capped_lines(&items, 5), "1\n2\n3\n4");
        assert_eq!(capped_lines(&items, 2), "1\n2\n+2 more");
    }

    #[test]
    fn times_keep_their_instant_across_offsets() {
        assert_eq!(parse_time("2026-01-01T00:00:00Z"), parse_time("2026-01-01T02:00:00+02:00"));
        assert_eq!(parse_time("2026-01-01T00:00:00.123456789-03:00"), Some(1767236400));
        assert_eq!(parse_time("nonsense"), None);
        assert_eq!(date_of("nonsense"), "nonsense");
    }
}
