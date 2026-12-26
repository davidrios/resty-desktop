//! Removing files a plan excludes from the snapshots it has already made
//! (`src/components/PurgeDialog.tsx`). It runs in the foreground: while it does, the dialog
//! can't be closed, and the app can't be locked or quit. Its state is the app's, not a page's,
//! so nothing can take the Stop button away.

use mitsuami::prelude::*;
use resty_core::types::{BackupPlan, CheckedSet, PurgeCheck, PurgeOutcome, PurgeSummary, Repository, SkippedRule, TaskKind};

use crate::logic::format;
use crate::state::activity::Tasks;
use crate::state::backend::run;
use crate::ui::{caption, dialog, dialog_buttons, outcome, swap, waiting};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Stage {
    Loading,
    Ready,
    Checking,
    Report,
    Purging,
    Done,
    Failed,
}

#[derive(Clone, Copy)]
pub struct Purge {
    subject: Signal<Option<(BackupPlan, Repository)>>,
    stage: Signal<Stage>,
    summary: Signal<Option<std::rc::Rc<PurgeSummary>>>,
    check: Signal<Option<std::rc::Rc<PurgeCheck>>>,
    outcome: Signal<Option<std::rc::Rc<PurgeOutcome>>>,
    error: Signal<String>,
    stopping: Signal<bool>,
    /// Prune afterwards.
    reclaim: Signal<bool>,
    /// Never remembered: going without the preview is a choice made each time.
    skip_check: Signal<bool>,
}

impl Store for Purge {
    fn create() -> Purge {
        Purge {
            subject: signal(None),
            stage: signal(Stage::Loading),
            summary: signal(None),
            check: signal(None),
            outcome: signal(None),
            error: signal(String::new()),
            stopping: signal(false),
            reclaim: signal(true),
            skip_check: signal(false),
        }
    }
}

impl Purge {
    pub fn open(&self, plan: BackupPlan, repo: Repository) {
        let purge = *self;
        let id = plan.id.clone();
        batch(|| {
            self.stage.set(Stage::Loading);
            self.check.set(None);
            self.reclaim.set(!repo.defer_prune);
            self.skip_check.set(false);
            self.subject.set(Some((plan, repo)));
        });
        self.spawn(async move {
            match run(|c| async move { c.get_purge_summary(id).await }).await {
                Ok(summary) => {
                    purge.summary.set(Some(summary.into()));
                    purge.stage.set(Stage::Ready);
                }
                Err(e) => purge.fail(e),
            }
        });
    }

    fn fail(&self, error: String) {
        self.error.set(error);
        self.stage.set(Stage::Failed);
    }

    fn plan_id(&self) -> String {
        self.subject.with_untracked(|s| s.as_ref().map(|(plan, _)| plan.id.clone()).unwrap_or_default())
    }

    fn is_running(&self) -> bool {
        matches!(self.stage.get_untracked(), Stage::Checking | Stage::Purging)
    }

    fn start_check(&self) {
        let (purge, id) = (*self, self.plan_id());
        self.stopping.set(false);
        self.stage.set(Stage::Checking);
        self.spawn(async move {
            match run(|c| async move { c.check_purge(id).await }).await {
                Ok(check) => {
                    purge.check.set(Some(check.into()));
                    purge.stage.set(Stage::Report);
                }
                // It changed nothing, so it's back to where it was asked for.
                Err(e) if e == "Cancelled" => purge.stage.set(Stage::Ready),
                Err(e) => purge.fail(e),
            }
        });
    }

    /// The real run, on what the check found, or on everything if it was skipped.
    fn start(&self) {
        let (purge, id, prune) = (*self, self.plan_id(), self.reclaim.get_untracked());
        let checked = self
            .check
            .get_untracked()
            .map(|c| CheckedSet { snapshot_ids: c.changed_ids.clone(), fingerprint: c.fingerprint.clone() });
        self.stopping.set(false);
        self.stage.set(Stage::Purging);
        self.spawn(async move {
            match run(|c| async move { c.run_purge(id, checked, prune).await }).await {
                Ok(outcome) => {
                    purge.outcome.set(Some(outcome.into()));
                    purge.stage.set(Stage::Done);
                }
                Err(e) if e == "Cancelled" => purge.fail("Stopped before anything was changed.".into()),
                Err(e) => purge.fail(e),
            }
        });
    }

    fn stop(&self) {
        let purge = *self;
        self.stopping.set(true);
        self.spawn(async move {
            if run(|c| async move { c.cancel_purge().await }).await.is_err() {
                purge.stopping.set(false);
            }
        });
    }

    fn close(&self) {
        self.subject.set(None);
    }
}

#[component]
pub fn PurgeDialog() -> impl View {
    let purge = use_store::<Purge>();
    let title = |(plan, _): &(BackupPlan, Repository)| format!("Purge excluded files: {}", plan.name);
    dialog(title, purge.subject, move || purge.is_running(), move |(_, repo)| {
        swap(move || purge.stage.get(), move |stage| {
            let column = Column::new().gap(Spacing::Md);
            let close = move |name: &str| Button::new(name).role(ButtonRole::Cancel).on_click(move || purge.close());
            match stage {
                Stage::Loading => column.children((waiting("Reading the plan's snapshots…"), dialog_buttons(close("Cancel")))),
                Stage::Ready => column.children(ready(purge, &repo)),
                Stage::Checking | Stage::Purging => column.children(progress(purge, stage)),
                Stage::Report => column.children(report(purge)),
                Stage::Done => column.children((done(purge), dialog_buttons(close("Done")))),
                Stage::Failed => column.children((
                    ScrollView::new().max_height(300).child(Text::new(purge.error).color(Color::Error).selectable(true)),
                    dialog_buttons(close("Close")),
                )),
            }
        })
    })
}

/// Lines in a box that scrolls past a few of them.
fn lines(lines: Vec<String>) -> impl View {
    let text = lines.join("\n");
    ScrollView::new().max_height(160).child(Text::new(text).text_style(TextStyle::Monospace).selectable(true))
}

fn skipped_rules(title: &str, rules: Vec<&SkippedRule>) -> Option<impl View + use<>> {
    let rules: Vec<String> = rules.into_iter().map(|r| format!("{} — {}", r.rule, r.reason)).collect();
    (!rules.is_empty()).then(|| Column::new().children((Text::new(title), caption(rules.join("\n")))))
}

fn reclaim_box(purge: Purge) -> impl View {
    Column::new().children((
        Checkbox::new("Reclaim space").bind(purge.reclaim),
        caption(
            "Without this, the removed data stays in the repository until the next prune. Needed to truly erase a leaked \
             secret. May be slow and cost money on cloud storage.",
        ),
    ))
}

fn ready(purge: Purge, repo: &Repository) -> impl Children + use<> {
    let summary = purge.summary.get_untracked().expect("ready once it's read");
    let scoped = format::plural(summary.scoped_count.into(), "snapshot");
    let (partly, not): (Vec<_>, Vec<_>) = summary.skipped.iter().partition(|r| r.partial);
    let blocked = summary.blocked_reason.clone();
    let can_run = blocked.is_none();
    let any = summary.scoped_count > 0;
    let options = can_run.then(|| {
        let scope = format!(
            "{scoped} of this plan (of {} in the repository).{}",
            format::count(summary.total_count.into()),
            if summary.scope_kind == "paths" {
                " Matched by source folders, so snapshots taken before this plan's folders changed aren't included."
            } else {
                ""
            }
        );
        Column::new().gap(Spacing::Md).children((
            Text::new(scope),
            Text::new(
                "• This can't be undone.\n• It may take a long time, and the app stays on this dialog until it's done.\n• \
                 Backups to this repository will fail while files are being removed.\n• Copies and mirrors in other \
                 repositories keep the data.\n• If this is a leaked secret, rotate it as well.",
            )
            .color(Color::Warning),
            reclaim_box(purge),
            Checkbox::new("Skip dry run").bind(purge.skip_check),
            Show::new(purge.skip_check, move || {
                Text::new(format!("Files matching these rules will be permanently removed from {scoped} without a preview."))
                    .color(Color::Error)
            }),
        ))
    });
    let go = move || {
        // A check made before going back isn't what's asked for now.
        purge.check.set(None);
        if purge.skip_check.get_untracked() { purge.start() } else { purge.start_check() }
    };
    (
        Text::new(format!(
            "Removes files matching this plan's exclude rules from the snapshots it has already made in “{}”.",
            repo.name
        )),
        (!summary.rules.is_empty()).then(|| Column::new().children((Text::new("Rules to apply"), lines(summary.rules.clone())))),
        skipped_rules("Partly applied", partly),
        skipped_rules("Not applied", not),
        blocked.map(|why| Text::new(why).color(Color::Warning)),
        options,
        dialog_buttons((
            Button::new("Cancel").role(ButtonRole::Cancel).on_click(move || purge.close()),
            can_run.then(|| {
                Button::new(move || if purge.skip_check.get() { "Purge Now" } else { "Check" }.to_owned())
                    .role(move || if purge.skip_check.get() { ButtonRole::Destructive } else { ButtonRole::Default })
                    .enabled(any)
                    .on_click(go)
            }),
        )),
    )
}

fn progress(purge: Purge, stage: Stage) -> impl Children + use<> {
    let tasks = use_store::<Tasks>();
    let kind = if stage == Stage::Checking { TaskKind::PurgeCheck } else { TaskKind::Purge };
    let now = move || tasks.activity.with(|a| a.of_kind(kind).next().cloned());
    let pruning = move || now().is_some_and(|op| op.label.as_deref() == Some("prune"));
    let fraction = move || if pruning() { None } else { now().and_then(|op| op.fraction()) };
    let status = move || {
        if purge.stopping.get() {
            return "Stopping…".into();
        }
        match now() {
            _ if pruning() => "Reclaiming space…".into(),
            Some(op) if op.total > 0 => {
                let verb = if stage == Stage::Checking { "Checked" } else { "Purged" };
                format!("{verb} {} of {}", op.done, format::plural(op.total, "snapshot"))
            }
            _ if stage == Stage::Purging => "Waiting for the repository…".into(),
            _ => "Preparing…".into(),
        }
    };
    (
        Progress::new("Purge").value(move || fraction().unwrap_or(0.0)).indeterminate(move || fraction().is_none()),
        Text::new(status),
        dialog_buttons(Button::new("Stop").enabled(move || !purge.stopping.get()).on_click(move || purge.stop())),
    )
}

fn report(purge: Purge) -> impl Children + use<> {
    let check = purge.check.get_untracked().expect("there's a report once it's checked");
    let (changed, scanned) = (check.changed_ids.len() as u64, format::plural(check.scanned.into(), "snapshot"));
    let and_more = |lines: &mut Vec<String>, total: u64| {
        let more = total.saturating_sub(lines.len() as u64);
        if more > 0 {
            lines.push(format!("and {} more", format::count(more)));
        }
    };
    let details = (changed > 0).then(|| {
        let mut newest = check.changed_snapshots.clone();
        newest.sort_by_key(|s| std::cmp::Reverse(format::parse_time(&s.time)));
        let mut snapshots: Vec<String> = newest
            .iter()
            .map(|s| {
                let fate = if s.emptied { "  would be deleted" } else { "" };
                format!("{}  {}{fate}", s.short_id, if s.time.is_empty() { String::new() } else { format::date_of(&s.time) })
            })
            .collect();
        and_more(&mut snapshots, changed);
        let mut files = check.removed_paths.clone();
        and_more(&mut files, check.removed_total);
        let emptied = (check.emptied > 0).then(|| {
            Text::new(format!("{} would become empty and be deleted.", format::plural(check.emptied.into(), "snapshot")))
                .color(Color::Warning)
        });
        Column::new().gap(Spacing::Sm).children((
            Text::new("Snapshots that would change"),
            lines(snapshots),
            emptied,
            Text::new("Files that would be removed"),
            lines(files),
            reclaim_box(purge),
            Text::new("This can't be undone.").color(Color::Warning),
        ))
    });
    let what = if changed == 0 {
        format!("Nothing in {scanned} matches these rules.")
    } else {
        format!("{} of {scanned} would change.", format::count(changed))
    };
    let close = if changed == 0 { "Close" } else { "Cancel" };
    (
        Text::new(what).text_style(TextStyle::Headline),
        details,
        dialog_buttons((
            Button::new(close).role(ButtonRole::Cancel).on_click(move || purge.close()),
            (changed > 0).then(|| Button::new("Purge").role(ButtonRole::Destructive).on_click(move || purge.start())),
        )),
    )
}

fn done(purge: Purge) -> impl View {
    let o = purge.outcome.get_untracked().expect("there's an outcome once it's done");
    let snapshots = |n: u32| format::plural(n.into(), "snapshot");
    let mut what = if o.changed == 0 {
        "Nothing matched, so no snapshots were changed.".to_owned()
    } else {
        format!("Removed from {}.", snapshots(o.changed))
    };
    if o.pruned {
        what.push_str(" Space reclaimed.");
    }
    let mut notes = Vec::new();
    if o.emptied > 0 {
        notes.push(format!("{} became empty and {} deleted.", snapshots(o.emptied), if o.emptied == 1 { "was" } else { "were" }));
    }
    if o.skipped_missing > 0 {
        notes.push(format!("{} no longer existed.", format::plural(o.skipped_missing.into(), "checked snapshot")));
    }
    let prune_failed = o.prune_error.as_ref().map(|e| {
        Column::new().children((
            Text::new(format!("Space not reclaimed: {e}")).color(Color::Error).selectable(true),
            caption(
                "Purging again won't retry this. Use Prune on the Repositories page. A normal prune may leave a little \
                 removed data behind; restic prune --max-unused 0 removes all of it.",
            ),
        ))
    });
    Column::new().gap(Spacing::Sm).children((
        outcome(o.prune_error.is_none(), what),
        (!notes.is_empty()).then(|| Text::new(notes.join("\n"))),
        prune_failed,
    ))
}
