//! The plan editor's and list's rules (`src/lib/utils.ts`, `src/lib/purge.tsx`).

use std::cmp::Ordering;

use resty_core::types::{BackupPlan, MAX_PACK_SIZE_MIB, MIN_PACK_SIZE_MIB, RetentionPolicy};

/// macOS folders restic can't read without Full Disk Access.
pub fn needs_full_disk_access(path: &str) -> bool {
    let under = |root: &str| path == root || path.strip_prefix(root).is_some_and(|rest| rest.starts_with('/'));
    path.contains("/Library/") || path.ends_with("/Library") || ["/System", "/private", "/var"].into_iter().any(under)
}

pub fn is_permission_warning(message: &str) -> bool {
    let message = message.to_lowercase();
    ["permission denied", "operation not permitted", "access is denied"].iter().any(|m| message.contains(m))
}

/// Every local file restic reads for this plan: its sources and both kinds of list file.
pub fn read_paths(plan: &BackupPlan) -> impl Iterator<Item = &str> {
    let excludes = plan.exclude_files.iter().map(|f| f.path.as_str());
    plan.paths.iter().chain(&plan.files_from).map(String::as_str).chain(excludes)
}

/// How many entries of a pattern list say something: not blank, not a comment.
pub fn effective_patterns(patterns: &[String]) -> usize {
    patterns.iter().map(|p| p.trim()).filter(|p| !p.is_empty() && !p.starts_with('#')).count()
}

/// Only patterns and pattern files can be applied to snapshots that already exist.
pub fn has_purge_rules(plan: &BackupPlan) -> bool {
    effective_patterns(&plan.excludes) > 0 || plan.exclude_files.iter().any(|f| !f.path.trim().is_empty())
}

/// Blank is restic's default. Whole numbers in restic's range only.
pub fn parse_pack_size(input: &str) -> Result<Option<u32>, String> {
    let input = input.trim();
    if input.is_empty() {
        return Ok(None);
    }
    digits(input).filter(|n| (MIN_PACK_SIZE_MIB..=MAX_PACK_SIZE_MIB).contains(n)).map(Some).ok_or_else(|| {
        format!("Pack size must be a whole number between {MIN_PACK_SIZE_MIB} and {MAX_PACK_SIZE_MIB} MiB.")
    })
}

/// A bandwidth limit in KiB/s; blank is unlimited.
pub fn parse_limit(input: &str) -> Result<Option<u32>, String> {
    let input = input.trim();
    if input.is_empty() {
        return Ok(None);
    }
    digits(input).map(Some).ok_or_else(|| "Bandwidth limits must be whole numbers of KiB/s.".into())
}

fn digits(s: &str) -> Option<u32> {
    s.bytes().all(|b| b.is_ascii_digit()).then(|| s.parse().ok()).flatten()
}

/// The five retention fields as typed; blank is unset.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RetentionFields(pub [String; 5]);

impl RetentionFields {
    /// Each field's label and unit, in order.
    pub const ROWS: [(&str, &str); 5] = [
        ("Keep last", "snapshots"),
        ("Keep daily", "days"),
        ("Keep weekly", "weeks"),
        ("Keep monthly", "months"),
        ("Keep yearly", "years"),
    ];

    pub fn of(policy: Option<&RetentionPolicy>) -> RetentionFields {
        let text = |n: Option<u32>| n.map(|n| n.to_string()).unwrap_or_default();
        RetentionFields(policy.map(counts).unwrap_or_default().map(text))
    }

    pub fn is_blank(&self) -> bool {
        self.0.iter().all(|s| s.trim().is_empty())
    }

    /// `None` with every field blank. A 0 is an error rather than a dead rule: it means "unset"
    /// throughout the app.
    pub fn parse(&self) -> Result<Option<RetentionPolicy>, String> {
        if self.is_blank() {
            return Ok(None);
        }
        let mut counts = [None; 5];
        for (count, text) in counts.iter_mut().zip(&self.0) {
            let text = text.trim();
            if !text.is_empty() {
                *count = Some(digits(text).filter(|n| *n >= 1).ok_or(
                    "Retention counts must be whole numbers of at least 1 — leave a field blank to disable it.",
                )?);
            }
        }
        let [keep_last, keep_daily, keep_weekly, keep_monthly, keep_yearly] = counts;
        Ok(Some(RetentionPolicy { keep_last, keep_daily, keep_weekly, keep_monthly, keep_yearly, keep_tags: vec![] }))
    }
}

fn counts(p: &RetentionPolicy) -> [Option<u32>; 5] {
    [p.keep_last, p.keep_daily, p.keep_weekly, p.keep_monthly, p.keep_yearly]
}

/// `last 5 · 7d · 4w`, for the plan list.
pub fn retention_summary(policy: &RetentionPolicy) -> Option<String> {
    let units = ["", "d", "w", "mo", "y"];
    let mut parts: Vec<String> = counts(policy)
        .into_iter()
        .zip(units)
        .filter_map(|(n, unit)| n.map(|n| if unit.is_empty() { format!("last {n}") } else { format!("{n}{unit}") }))
        .collect();
    if !policy.keep_tags.is_empty() {
        parts.push(format!("always keep {}", policy.keep_tags.join(", ")));
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// One rule a line, for the dialogs.
pub fn retention_lines(policy: &RetentionPolicy) -> String {
    let units = ["", " daily", " weekly", " monthly", " yearly"];
    let mut lines: Vec<String> = counts(policy)
        .into_iter()
        .zip(units)
        .filter_map(|(n, unit)| n.map(|n| if unit.is_empty() { format!("keep last {n}") } else { format!("keep {n}{unit}") }))
        .collect();
    if !policy.keep_tags.is_empty() {
        lines.push(format!("always keep tagged {}", policy.keep_tags.join(", ")));
    }
    lines.join("\n")
}

/// Adds the "always keep" tags. They only exempt snapshots, so a count is required; and one of
/// the plan's own tags is on every snapshot it looks at, so it would silently keep them all.
pub fn with_keep_tags(
    policy: Option<RetentionPolicy>,
    keep_tags: Vec<String>,
    plan_tags: &[String],
) -> Result<Option<RetentionPolicy>, String> {
    if keep_tags.is_empty() {
        return Ok(policy);
    }
    let policy =
        policy.ok_or("Set at least one retention count to use \"Always keep\" tags, or remove them.")?;
    if let Some(own) = keep_tags.iter().find(|t| plan_tags.contains(t)) {
        return Err(format!(
            "\"{own}\" is one of this plan's own tags, so keeping it would keep every snapshot. Use a different tag."
        ));
    }
    Ok(Some(RetentionPolicy { keep_tags, ..policy }))
}

/// Adds what's typed in a tag box: comma-separated, trimmed, no duplicates.
pub fn merge_tags(tags: &[String], input: &str) -> Vec<String> {
    let typed = input.split(',').map(str::trim).filter(|t| !t.is_empty()).map(str::to_owned);
    unique(tags.iter().cloned().chain(typed))
}

pub fn unique(items: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for item in items {
        if !out.contains(&item) {
            out.push(item);
        }
    }
    out
}

/// De-duplicated, in the order people read: digit runs compare as numbers.
pub fn sort_paths(paths: Vec<String>) -> Vec<String> {
    let mut paths = unique(paths);
    paths.sort_by(|a, b| compare_names(a, b));
    paths
}

/// Case-insensitive, `disk2` before `disk10`.
pub fn compare_names(a: &str, b: &str) -> Ordering {
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(c), Some(d)) if c.is_ascii_digit() && d.is_ascii_digit() => {
                let (m, n) = (take_digits(&mut x), take_digits(&mut y));
                let order = m.len().cmp(&n.len()).then_with(|| m.cmp(&n));
                if order != Ordering::Equal {
                    return order;
                }
            }
            (Some(c), Some(d)) => {
                let order = c.to_lowercase().cmp(d.to_lowercase());
                if order != Ordering::Equal {
                    return order;
                }
                x.next();
                y.next();
            }
        }
    }
}

/// A run of digits without its leading zeros, so a longer one is a larger number.
fn take_digits(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> String {
    let mut run = String::new();
    while let Some(c) = chars.next_if(char::is_ascii_digit) {
        run.push(c);
    }
    run.trim_start_matches('0').to_owned()
}

/// The plan list's filter: a part of its name, repository, tags, sources or list files.
pub fn matches_filter(plan: &BackupPlan, repo_name: &str, filter: &str) -> bool {
    let filter = filter.trim().to_lowercase();
    let has = |text: &str| text.to_lowercase().contains(&filter);
    filter.is_empty()
        || has(&plan.name)
        || has(repo_name)
        || plan.tags.iter().chain(&plan.paths).chain(&plan.files_from).any(|v| has(v))
}

/// The Expert box's text as patterns.
pub fn patterns_of(text: &str) -> Vec<String> {
    text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).map(str::to_owned).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    fn plan() -> BackupPlan {
        serde_json::from_value(serde_json::json!({
            "id": "p", "name": "Documents", "repoId": "r", "paths": ["/home/ann/docs"], "tags": ["Daily"], "excludes": []
        }))
        .unwrap()
    }

    #[test]
    fn protected_folders() {
        for path in ["/Users/a/Library", "/Users/a/Library/Mail", "/System", "/private/etc", "/var/db"] {
            assert!(needs_full_disk_access(path), "{path}");
        }
        for path in ["/Users/a/LibraryBooks", "/Systems", "/variable", "/home"] {
            assert!(!needs_full_disk_access(path), "{path}");
        }
    }

    #[test]
    fn pack_sizes_are_whole_and_in_range() {
        assert_eq!(parse_pack_size("  "), Ok(None));
        assert_eq!(parse_pack_size(" 64 "), Ok(Some(64)));
        for bad in ["3", "129", "12.5", "1e2", "-4", "x"] {
            assert!(parse_pack_size(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn retention_counts_are_whole_and_at_least_one() {
        let fields = |last: &str| RetentionFields([last.into(), String::new(), "4".into(), String::new(), String::new()]);
        assert_eq!(RetentionFields::default().parse().unwrap(), None);
        let policy = fields(" 5 ").parse().unwrap().unwrap();
        assert_eq!((policy.keep_last, policy.keep_daily, policy.keep_weekly), (Some(5), None, Some(4)));
        for bad in ["0", "-1", "1.5", "1e2", "x"] {
            assert!(fields(bad).parse().is_err(), "{bad}");
        }
        assert_eq!(RetentionFields::of(Some(&policy)), fields("5"));
    }

    #[test]
    fn keep_tags_need_a_count_and_not_the_plans_own() {
        let policy = RetentionFields(["1".into(), String::new(), String::new(), String::new(), String::new()]).parse().unwrap();
        assert!(with_keep_tags(None, strings(&["keep"]), &[]).is_err());
        assert!(with_keep_tags(policy.clone(), strings(&["daily"]), &strings(&["daily"])).is_err());
        assert_eq!(with_keep_tags(None, vec![], &[]).unwrap(), None);
        let kept = with_keep_tags(policy, strings(&["keep"]), &strings(&["daily"])).unwrap().unwrap();
        assert_eq!(kept.keep_tags, ["keep"]);
        assert_eq!(retention_summary(&kept).unwrap(), "last 1 · always keep keep");
    }

    #[test]
    fn tags_merge_without_duplicates() {
        assert_eq!(merge_tags(&strings(&["a"]), " b, a ,, c "), ["a", "b", "c"]);
        assert_eq!(merge_tags(&strings(&["a"]), "  "), ["a"]);
    }

    #[test]
    fn paths_sort_with_numbers_as_numbers() {
        assert_eq!(sort_paths(strings(&["/disk10", "/disk2", "/Alpha", "/beta", "/disk2"])), ["/Alpha", "/beta", "/disk2", "/disk10"]);
        assert_eq!(compare_names("a01", "a1"), Ordering::Less, "ties fall back to the text");
    }

    #[test]
    fn plans_are_found_by_any_of_their_words() {
        let mut p = plan();
        p.files_from = strings(&["/etc/list.txt"]);
        for filter in ["", "  ", "docum", "NAS", "daily", "ann/docs", "LIST.txt"] {
            assert!(matches_filter(&p, "My NAS", filter), "{filter}");
        }
        assert!(!matches_filter(&p, "My NAS", "photos"));
    }

    #[test]
    fn purging_needs_a_rule_it_can_apply() {
        let mut p = plan();
        p.exclude_caches = true;
        p.exclude_if_present = strings(&[".nobackup"]);
        p.excludes = strings(&["  ", "# comment"]);
        assert!(!has_purge_rules(&p));
        p.excludes.push("*.log".into());
        assert!(has_purge_rules(&p));
    }

    #[test]
    fn expert_text_drops_blanks_and_comments() {
        assert_eq!(patterns_of("*.log\n\n  # note\n node_modules/ \n"), ["*.log", "node_modules/"]);
    }
}
