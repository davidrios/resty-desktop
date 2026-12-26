//! Making or changing a schedule (`src/pages/ScheduleEditPage.tsx`).

use mitsuami::prelude::*;
use resty_core::types::{BackupPlan, Repository, Schedule};

use crate::logic::cron::{self, Frequency, Simple};
use crate::logic::format;
use crate::state::backend::{call, load};
use crate::state::nav::{Nav, Section};
use crate::ui::{caption, confirm, error_text, form_page, labeled, message, waiting};

const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

/// The minutes offered: every five, and the schedule's own if it's another.
fn minutes(own: u32) -> Vec<u32> {
    let mut minutes: Vec<u32> = (0..60).step_by(5).collect();
    if !minutes.contains(&own) {
        minutes.push(own);
        minutes.sort_unstable();
    }
    minutes
}

pub fn page(id: Option<String>) -> impl View {
    let title = if id.is_some() { "Edit Schedule" } else { "New Schedule" };
    let stored = load(move |c| {
        let schedule = match &id {
            Some(id) => c.list_schedules()?.into_iter().find(|s| s.id == *id),
            None => None,
        };
        Ok(Some((c.list_backup_plans()?, c.list_repos()?, schedule)))
    });
    let failed = move || stored.error().unwrap_or_default();
    form_page(
        title,
        "Define when to automatically run backup plans.",
        (
            message(Color::Error, failed),
            Show::new(move || stored.is_ready(), move || {
                let (plans, repos, schedule) = stored.get_untracked().expect("shown once it's loaded");
                form(plans, repos, schedule)
            })
            .fallback(|| waiting("Loading…")),
        ),
    )
}

fn form(plans: Vec<BackupPlan>, repos: Vec<Repository>, stored: Option<Schedule>) -> impl View {
    let nav = use_store::<Nav>();
    let name = signal(stored.as_ref().map(|s| s.name.clone()).unwrap_or_default());
    let chosen = signal(stored.as_ref().map(|s| s.plan_ids.clone()).unwrap_or_default());
    let enabled = signal(stored.as_ref().is_none_or(|s| s.enabled));
    let expr = stored.as_ref().map(|s| s.cron_expr.clone());
    let simple = signal(expr.as_deref().and_then(cron::parse).unwrap_or_default());
    let expert = signal(expr.as_deref().is_some_and(|e| cron::parse(e).is_none()));
    let typed = signal(expr.unwrap_or_default());
    let (error, saving) = (signal(String::new()), signal(false));
    let effective = move || if expert.get() { typed.get().trim().to_owned() } else { simple.with(cron::build) };

    let id = stored.as_ref().map(|s| s.id.clone());
    let save = {
        let id = id.clone();
        move || {
            let schedule = Schedule {
                id: id.clone().unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
                name: name.get_untracked().trim().to_owned(),
                plan_ids: chosen.get_untracked(),
                cron_expr: untrack(effective),
                enabled: enabled.get_untracked(),
                last_run_at: None,
                next_run_at: None,
                created_at: format::now(),
            };
            let missing = if schedule.name.is_empty() {
                Some("Schedule name is required.")
            } else if schedule.plan_ids.is_empty() {
                Some("Select at least one backup plan.")
            } else if schedule.cron_expr.is_empty() {
                Some("A schedule expression is required.")
            } else {
                None
            };
            if let Some(missing) = missing {
                return error.set(missing.into());
            }
            error.set(String::new());
            saving.set(true);
            spawn_local(async move {
                let result = call(move |c| c.save_schedule(schedule)).await;
                saving.set(false);
                match result {
                    Ok(()) => nav.open_section(Section::Schedules),
                    Err(e) => error.set(e),
                }
            });
        }
    };
    let delete = id.map(|id| {
        let ask = move || {
            let id = id.clone();
            spawn_local(async move {
                let message = "This removes the schedule only — backup plans are not affected.";
                if confirm(format!("Delete “{}”?", name.get_untracked()), message, "Delete").await {
                    match call(move |c| c.remove_schedule(id)).await {
                        Ok(()) => nav.open_section(Section::Schedules),
                        Err(e) => error.set(e),
                    }
                }
            });
        };
        Button::new("Delete Schedule…").on_click(ask)
    });
    Column::new().gap(Spacing::Lg).children((
        labeled("Schedule Name", TextInput::new().a11y_label("Schedule Name").placeholder("e.g. Nightly Backups").bind(name)),
        plan_boxes(plans, repos, chosen),
        when(expert, simple, typed, effective),
        Column::new().gap(Spacing::Xs).children((
            Checkbox::new("Enabled").bind(enabled),
            caption(
                "Schedule will run automatically when active. If a run is missed while the app is closed, it runs once \
                 automatically the next time the app is started and unlocked.",
            ),
        )),
        error_text(error),
        Row::new().gap(Spacing::Sm).children((
            delete,
            Row::new().grow(1.0),
            Button::new("Cancel").enabled(move || !saving.get()).on_click(move || nav.open_section(Section::Schedules)),
            Button::new(if stored.is_some() { "Save Changes" } else { "Create Schedule" })
                .role(ButtonRole::Default)
                .enabled(move || !saving.get())
                .on_click(save),
        )),
    ))
}

fn plan_boxes(plans: Vec<BackupPlan>, repos: Vec<Repository>, chosen: Signal<Vec<String>>) -> impl View {
    let read_only: Vec<String> = plans
        .iter()
        .filter(|p| repos.iter().any(|r| r.id == p.repo_id && r.read_only))
        .map(|p| p.id.clone())
        .collect();
    let empty = plans.is_empty().then(|| caption("No backup plans exist yet. Create one first."));
    let boxes: Vec<_> = plans
        .into_iter()
        .map(|plan| {
            let details = format!("{}{}", format::plan_sources(&plan), if read_only.contains(&plan.id) { " · read-only repository" } else { "" });
            let (id, shown) = (plan.id.clone(), plan.id);
            let toggle = move |on| {
                chosen.update(|chosen| {
                    chosen.retain(|c| *c != id);
                    if on {
                        chosen.push(id.clone());
                    }
                });
            };
            Column::new().children((
                Checkbox::new(plan.name).checked(move || chosen.with(|c| c.contains(&shown))).on_change(toggle),
                caption(details).padding_start(Spacing::Indent),
            ))
        })
        .collect();
    let warning = move || {
        if chosen.with(|c| c.iter().any(|id| read_only.contains(id))) {
            "One or more of the selected plans target a read-only repository — every time this schedule runs, those plans' \
             backups will fail (the rest of the schedule still runs normally), until you either pick a different repository \
             for them or clear their read-only flag on Repositories."
                .into()
        } else {
            String::new()
        }
    };
    Group::new().title("Backup Plans").gap(Spacing::Sm).children(empty).children(boxes).child(message(Color::Warning, warning))
}

/// How often: picked, or written as cron writes it.
fn when(
    expert: Signal<bool>,
    simple: Signal<Simple>,
    typed: Signal<String>,
    effective: impl Fn() -> String + Copy + 'static,
) -> impl View {
    let switch = move |on: bool| {
        if on {
            typed.set(untrack(effective));
        } else if let Some(same) = cron::parse(&typed.get_untracked()) {
            simple.set(same);
        }
        expert.set(on);
    };
    let words: Resource<String, String> = resource_on(
        move || (expert.get(), typed.get()),
        |(expert, expr)| call(move |c| Ok(if expert && !expr.trim().is_empty() { c.describe_cron_expr(expr) } else { String::new() })),
    );
    let by_hand = move || {
        Column::new().gap(Spacing::Sm).children((
            TextInput::new().a11y_label("Cron expression").placeholder("0 2 * * *").bind(typed),
            caption("5-field format: minute hour day-of-month month day-of-week"),
            message(Color::SecondaryLabel, move || words.data().unwrap_or_default()),
        ))
    };
    Group::new().title("Schedule").gap(Spacing::Md).children((
        Checkbox::new("Write a cron expression").checked(expert).on_change(switch),
        Show::new(expert, by_hand).fallback(move || picked(simple, effective)),
    ))
}

fn picked(simple: Signal<Simple>, effective: impl Fn() -> String + 'static) -> impl View {
    let is = move |f: Frequency| move || simple.with(|s| s.frequency == f);
    let minutes = minutes(simple.with_untracked(|s| s.minute));
    let two_digits = |n: &u32| format!("{n:02}");
    let names: Vec<String> = minutes.iter().map(two_digits).collect();
    let at = {
        let minutes = minutes.clone();
        move || simple.with(|s| minutes.iter().position(|m| *m == s.minute).unwrap_or(0))
    };
    let row = |label: &str, control: Select| Row::new().gap(Spacing::Sm).align(Align::Center).children((Text::new(label).width(160), control));
    Column::new().gap(Spacing::Sm).children((
        row(
            "Frequency",
            Select::new("Frequency")
                .options(Frequency::ALL.map(Frequency::label))
                .selected(move || simple.with(|s| Frequency::ALL.iter().position(|f| *f == s.frequency).unwrap_or(0)))
                .on_change(move |i| simple.update(|s| s.frequency = Frequency::ALL[i])),
        ),
        Show::new(is(Frequency::Weekly), move || {
            row(
                "Day of Week",
                Select::new("Day of Week")
                    .options(DAYS)
                    // 7 is Sunday too.
                    .selected(move || simple.with(|s| s.day_of_week as usize % 7))
                    .on_change(move |i| simple.update(|s| s.day_of_week = i as u32)),
            )
        }),
        Show::new(is(Frequency::Monthly), move || {
            // Every month has 28 days; a schedule already on a later one keeps it.
            let last = simple.with_untracked(|s| s.day_of_month).max(28);
            row(
                "Day of Month",
                Select::new("Day of Month")
                    .options((1..=last).map(|d| d.to_string()).collect::<Vec<_>>())
                    .selected(move || simple.with(|s| s.day_of_month.max(1) as usize - 1))
                    .on_change(move |i| simple.update(|s| s.day_of_month = i as u32 + 1)),
            )
        }),
        Show::new(move || !is(Frequency::Hourly)(), move || {
            row(
                "Hour",
                Select::new("Hour")
                    .options((0..24).map(|h: u32| two_digits(&h)).collect::<Vec<_>>())
                    .selected(move || simple.with(|s| s.hour as usize))
                    .on_change(move |i| simple.update(|s| s.hour = i as u32)),
            )
        }),
        row(
            "Minutes past the hour",
            Select::new("Minutes past the hour").options(names).selected(at).on_change(move |i| simple.update(|s| s.minute = minutes[i])),
        ),
        caption(move || format!("cron: {}", effective())),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_schedules_own_minute_is_among_those_offered() {
        assert_eq!(minutes(10).len(), 12);
        assert_eq!(minutes(7)[..3], [0, 5, 7]);
    }
}
