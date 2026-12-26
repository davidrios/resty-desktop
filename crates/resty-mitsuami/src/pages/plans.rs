//! The backup plans, and running them (`src/pages/BackupPlansPage.tsx`).

use std::collections::HashMap;

use mitsuami::core::services::MenuEntries;
use mitsuami::prelude::*;
use resty_core::types::{BackupPlan, CANCELLED_BACKUP_ERROR, PlanLastRun, Repository, TaskKind, has_effective_retention};

use super::backup::backup_dialog;
use super::purge::Purge;
use super::retention::retention_dialog;
use crate::host::Event;
use crate::logic::activity::plan_run;
use crate::logic::format;
use crate::logic::plan::{effective_patterns, has_purge_rules, matches_filter, needs_full_disk_access, read_paths, retention_summary};
use crate::logic::repo::APPEND_ONLY_TITLE;
use crate::state::activity::Tasks;
use crate::state::backend::{Loaded, attempt_each, call, listen, load};
use crate::state::nav::{Nav, Route};
use crate::ui::{badge, caption, confirm, empty_state, error_text, icon_button, icons, list_page, more_button, one_line, row_key, selected_items};

#[derive(Clone, Copy)]
struct Page {
    nav: Nav,
    tasks: Tasks,
    plans: Loaded<Vec<BackupPlan>>,
    repos: Loaded<Vec<Repository>>,
    last_runs: Loaded<HashMap<String, PlanLastRun>>,
    selected: Signal<Vec<String>>,
    error: Signal<String>,
    backing_up: Signal<Option<BackupPlan>>,
    retaining: Signal<Option<BackupPlan>>,
}

impl Page {
    fn repo(&self, plan: &BackupPlan) -> Option<Repository> {
        self.repos.get().into_iter().find(|r| r.id == plan.repo_id)
    }

    fn repo_name(&self, plan: &BackupPlan) -> String {
        self.repo(plan).map_or_else(|| "Unknown repository".into(), |r| r.name)
    }

    /// Why a backup can't run. One whose repository is gone fails with a better message itself.
    fn cant_run(&self, plan: &BackupPlan) -> Option<&'static str> {
        self.repo(plan).filter(|r| r.read_only).map(|_| "This plan's repository is read-only")
    }

    /// Why snapshots can't be deleted. An append-only server still takes backups.
    fn cant_delete(&self, plan: &BackupPlan) -> Option<&'static str> {
        self.cant_run(plan).or_else(|| self.repo(plan).filter(|r| r.append_only).map(|_| APPEND_ONLY_TITLE))
    }

    fn edit(&self, plan: &BackupPlan) {
        self.nav.go(Route::PlanEdit { id: Some(plan.id.clone()), copy_of: None });
    }

    /// Opens the plan's run, after saying what macOS won't let restic read.
    fn run(self, plan: BackupPlan) {
        spawn_local(async move {
            let access = call(|c| c.check_full_disk_access()).await;
            let blocked = access.is_ok_and(|a| a.supported && !a.granted) && read_paths(&plan).any(needs_full_disk_access);
            if blocked {
                let asked = Alert::new("Full Disk Access Not Detected")
                    .message(
                        "This plan includes protected paths (e.g. ~/Library), but Full Disk Access isn't granted — the backup \
                         may skip or fail on those paths. To fix this, grant Full Disk Access to Resty Desktop in System \
                         Settings → Privacy & Security → Full Disk Access, then relaunch the app.",
                    )
                    .button("Run Anyway")
                    .button("Cancel")
                    .style(AlertStyle::Warning);
                if alert(asked).await != 0 {
                    return;
                }
            }
            self.backing_up.set(Some(plan));
        });
    }

    fn delete(self, plans: Vec<BackupPlan>) {
        spawn_local(async move {
            let (title, message) = match plans.as_slice() {
                [plan] => (
                    format!("Delete “{}”?", plan.name),
                    "This only removes the plan definition — existing snapshots are not affected.".to_owned(),
                ),
                many => {
                    // The filter can hide some of them.
                    let names: Vec<String> = many.iter().map(|p| p.name.clone()).collect();
                    let names = format::capped_lines(&names, 10);
                    let message = format!("This only removes the plan definitions — existing snapshots are not affected.\n\n{names}");
                    (format!("Delete {} backup plans?", many.len()), message)
                }
            };
            if confirm(title, &message, "Delete").await {
                let result = attempt_each(plans, |c, plan| c.remove_backup_plan(plan.id)).await;
                self.error.set(result.err().unwrap_or_default());
                self.plans.reload();
            }
        });
    }
}

pub fn page() -> impl View {
    let page = Page {
        nav: use_store(),
        tasks: use_store(),
        plans: load(|c| c.list_backup_plans()),
        repos: load(|c| c.list_repos()),
        last_runs: load(|c| Ok(c.list_plan_last_runs()?.into_iter().map(|r| (r.plan_id.clone(), r)).collect())),
        selected: signal(Vec::new()),
        error: signal(String::new()),
        backing_up: signal(None),
        retaining: signal(None),
    };
    listen(move |event| {
        if matches!(event, Event::HistoryUpdated) {
            page.last_runs.reload();
        }
    });
    let query = signal(String::new());
    let shown = move || {
        let query = query.get();
        let mut plans = page.plans.get();
        plans.retain(|p| matches_filter(p, &page.repo_name(p), &query));
        plans
    };
    let none = move || page.plans.get().is_empty();
    let chosen = move || untrack(|| selected_items(page.plans.get(), &page.selected.get()));
    let new = move || page.nav.go(Route::PlanEdit { id: None, copy_of: None });
    let actions = (
        SearchInput::new()
            .placeholder("Filter plans…")
            .a11y_label("Filter plans")
            .value(query)
            .on_search(move |q| query.set(q))
            .hidden(none)
            .width(200),
        Button::new("Delete…").hidden(none).enabled(move || !page.selected.with(Vec::is_empty)).on_click(move || page.delete(chosen())),
        Button::new("New Plan…").button_style(ButtonStyle::Prominent).on_click(new),
    );
    list_page(
        "Backup Plans",
        "Define and run backup configurations.",
        actions,
        (
            error_text(page.error),
            Show::new(move || page.plans.is_ready() && none(), || {
                empty_state("No backup plans", "Create a backup plan to define what to back up and where.", ())
            }),
            Show::new(move || !none() && shown().is_empty(), || empty_state("No matching plans", "No backup plans match your filter.", ())),
            List::new(shown, row_key, move |plan| row(page, plan))
                .selected(page.selected)
                .selection_mode(SelectionMode::Multiple)
                .on_activate(move |key| {
                    if let Some(plan) = page.plans.get_untracked().iter().find(|p| row_key(*p) == key) {
                        page.edit(plan);
                    }
                })
                .hidden(move || shown().is_empty())
                .list_style(ListStyle::Framed)
                .a11y_label("Backup Plans")
                .estimated_row_height(80)
                .grow(1.0)
                .basis(0),
            backup_dialog(page.backing_up, page.repos),
            retention_dialog(page.retaining, page.repos),
        ),
    )
}

fn plan_menu(page: Page, plan: &BackupPlan) -> impl MenuEntries + 'static {
    let with = |act: fn(Page, BackupPlan)| {
        let plan = plan.clone();
        move || act(page, plan.clone())
    };
    let (runs, retains, purges) = (plan.clone(), plan.clone(), plan.clone());
    let can_purge = has_purge_rules(plan);
    (
        MenuItem::new("Edit Plan").on_select(with(|p, plan| p.edit(&plan))),
        MenuItem::new("Duplicate Plan…").on_select(with(|p, plan| p.nav.go(Route::PlanEdit { id: None, copy_of: Some(plan.id) }))),
        MenuSeparator,
        MenuItem::new("Run Backup…").enabled(move || page.cant_run(&runs).is_none()).on_select(with(|p, plan| p.run(plan))),
        retention_of(plan).then(|| {
            MenuItem::new("Apply Retention Rules…")
                .enabled(move || page.cant_delete(&retains).is_none())
                .on_select(with(|p, plan| p.retaining.set(Some(plan))))
        }),
        MenuItem::new("Purge Excluded Files…")
            .enabled(move || can_purge && page.repo(&purges).is_some() && page.cant_delete(&purges).is_none())
            .on_select(with(|p, plan| {
                if let Some(repo) = untrack(|| p.repo(&plan)) {
                    use_store::<Purge>().open(plan, repo);
                }
            })),
        MenuSeparator,
        MenuItem::new("Delete…").on_select(with(|p, plan| {
            let chosen = untrack(|| selected_items(p.plans.get(), &p.selected.get()));
            p.delete(if chosen.iter().any(|c| c.id == plan.id) { chosen } else { vec![plan] });
        })),
    )
}

fn retention_of(plan: &BackupPlan) -> bool {
    plan.retention.as_ref().is_some_and(has_effective_retention)
}

fn row(page: Page, plan: BackupPlan) -> impl View {
    let run = {
        let (plan, blocked, why) = (plan.clone(), plan.clone(), plan.clone());
        icon_button(icons::run(), "Run backup now")
            .enabled(move || page.cant_run(&blocked).is_none())
            .tooltip(move || page.cant_run(&why).unwrap_or("Run backup now").to_owned())
            .on_click(move || page.run(plan.clone()))
    };
    let more = more_button(&plan.name).menu(plan_menu(page, &plan));
    let details = {
        let plan = plan.clone();
        let more = plan_details(&plan);
        move || format!("{} · {more}", page.repo_name(&plan))
    };
    let retention = plan.retention.as_ref().and_then(retention_summary).map(|r| caption(format!("Retention: {r}")).max_lines(1));
    let menu = plan_menu(page, &plan);
    Row::new().gap(Spacing::Md).align(Align::Center).padding_x(Spacing::Md).padding_y(Spacing::Sm).context_menu(menu).children((
        Icon::new(icons::plan()).color(Color::SecondaryLabel),
        Column::new().grow(1.0).shrink(1.0).basis(0).min_width(0).children((
            Row::new().gap(Spacing::Sm).align(Align::Center).children((
                one_line(plan.name.clone()).weight(FontWeight::Semibold),
                doing(page, plan.id.clone()),
            )),
            caption(details).max_lines(1),
            retention,
            last_run(page, plan.id),
        )),
        Row::new().align(Align::Center).children((run, more)),
    ))
}

/// What's happening to the plan now.
fn doing(page: Page, id: String) -> impl View {
    let state = move || {
        let running = page.tasks.queue.with(|q| {
            let q = q.as_ref()?;
            let is_running = q.running.as_ref().is_some_and(|r| r.info.plan_id == id);
            plan_run(q, &id).map(|_| if is_running { "Running" } else { "Queued" })
        });
        let retaining = page.tasks.activity.with(|a| a.of_kind(TaskKind::Retention).any(|op| op.target.as_ref() == Some(&id)));
        [running, retaining.then_some("Applying retention")].into_iter().flatten().collect::<Vec<_>>()
    };
    For::new(state, |s| *s, |s| badge(s, Color::Accent, ""))
}

/// Its sources, exclusions and tags.
fn plan_details(plan: &BackupPlan) -> String {
    let markers = effective_patterns(&plan.exclude_if_present) + usize::from(plan.exclude_caches);
    let excluded = [
        (effective_patterns(&plan.excludes), "exclusion"),
        (plan.exclude_files.len(), "exclude file"),
        (markers, "marker file"),
    ];
    let excluded: Vec<String> = excluded.into_iter().filter(|(n, _)| *n > 0).map(|(n, what)| format::plural(n as u64, what)).collect();
    let parts = [format::plan_sources(plan), excluded.join(", "), plan.tags.join(", ")];
    parts.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" · ")
}

/// Nothing until it's known: "Never" is an answer.
fn last_run(page: Page, id: String) -> impl View {
    let run = computed(move || {
        let runs = page.last_runs.is_ready().then(|| page.last_runs.get())?;
        Some(runs.get(&id).map(|r| (r.started_at, r.error.clone(), r.warning_count, r.missing_source_count)))
    });
    let text = move || {
        page.tasks.minute.get();
        match run.get() {
            None => String::new(),
            Some(None) => "Last run: Never".into(),
            Some(Some((at, error, warnings, missing))) => {
                let how = match error {
                    Some(e) if e == CANCELLED_BACKUP_ERROR => " · Cancelled",
                    Some(_) => " · Failed",
                    None if missing > 0 => " · Incomplete",
                    None if warnings > 0 => " · Warnings",
                    None => "",
                };
                format!("Last run: {}{how}", format::relative(at))
            }
        }
    };
    let color = move || match run.get().flatten() {
        Some((_, Some(e), ..)) if e != CANCELLED_BACKUP_ERROR => Color::Error,
        Some((_, None, warnings, _)) if warnings > 0 => Color::Warning,
        _ => Color::SecondaryLabel,
    };
    let when = move || run.get().flatten().map(|r| format::date(r.0)).unwrap_or_default();
    caption(text).color(color).tooltip(when).max_lines(1)
}
