//! A backup that saved its snapshot but couldn't read everything
//! (`src/components/BackupWarningsList.tsx`).

use mitsuami::prelude::*;
use resty_core::types::{BackupWarning, RetentionSkipReason};

use super::caption;
use crate::logic::plan::is_permission_warning;

pub const APPEND_ONLY_RETENTION: &str =
    "Retention was not applied: this repository is on an append-only server, which refuses to delete snapshots.";

/// Missing sources first and stronger: a whole source is absent, not a file or two. `skipped` is
/// known only for a run just seen. `can_read_all` is false on a Mac without Full Disk Access.
pub fn warnings_list(
    warnings: &[BackupWarning],
    count: u64,
    missing_count: u64,
    skipped: Option<RetentionSkipReason>,
    can_read_all: bool,
) -> impl View + use<> {
    let (missing, unreadable): (Vec<_>, Vec<_>) = warnings.iter().partition(|w| w.missing_source);
    let mut parts: Vec<Text> = Vec::new();
    if !missing.is_empty() {
        let what = if missing_count == 1 {
            "Source path missing — this was not backed up:".to_owned()
        } else {
            format!("{missing_count} source paths missing — these were not backed up:")
        };
        parts.push(Text::new(what).color(Color::Warning).weight(FontWeight::Semibold));
        parts.extend(missing.iter().map(|w| item(w.item.clone())));
    }
    if !unreadable.is_empty() {
        parts.push(Text::new("Files that could not be read:").color(Color::Warning));
        parts.extend(unreadable.iter().map(|w| {
            item(if w.item.is_empty() { w.message.clone() } else { format!("{} — {}", w.item, w.message) })
        }));
    }
    let hidden = count.saturating_sub(warnings.len() as u64);
    if warnings.is_empty() && count > 0 {
        parts.push(caption("Details are not available for this run."));
    } else if hidden > 0 {
        parts.push(caption(format!("…and {hidden} more not shown")));
    }
    match skipped {
        Some(RetentionSkipReason::MissingSource) => parts.push(Text::new(
            "Retention was skipped because a source path was missing. It will run after the next complete backup.",
        )),
        Some(RetentionSkipReason::AppendOnly) => parts.push(Text::new(APPEND_ONLY_RETENTION)),
        None => {}
    }
    if !can_read_all && warnings.iter().any(|w| is_permission_warning(&w.message)) {
        parts.push(caption(
            "Some paths require Full Disk Access. Go to System Settings → Privacy & Security → Full Disk Access and \
             add Resty Desktop.",
        ));
    }
    ScrollView::new().max_height(240).child(Column::new().gap(Spacing::Xs).children(parts))
}

fn item(text: String) -> Text {
    Text::new(text).text_style(TextStyle::Monospace).selectable(true)
}
