//! The schedules (`src/pages/SchedulesPage.tsx`).

use mitsuami::core::services::MenuEntries;
use mitsuami::prelude::*;
use resty_core::types::{BackupPlan, Repository, Schedule};

use crate::host::Event;
use crate::logic::format;
use crate::state::activity::Tasks;
use crate::state::auth::Session;
use crate::state::backend::{Loaded, attempt_each, call, listen, load};
use crate::state::nav::{Nav, Route, SettingsAction};
use crate::ui::{attempt, banner, caption, confirm, empty_state, error_text, icons, list_page, more_button, one_line, row_key, selected_items};

#[derive(Clone, Copy)]
struct Page {
    nav: Nav,
    tasks: Tasks,
    schedules: Loaded<Vec<Schedule>>,
    /// To tell a schedule that will fail: its plans, and their repositories.
    plans: Loaded<Vec<BackupPlan>>,
    repos: Loaded<Vec<Repository>>,
    selected: Signal<Vec<String>>,
    error: Signal<String>,
}

impl Page {
    fn edit(&self, id: String) {
        self.nav.go(Route::ScheduleEdit { id: Some(id) });
    }

    fn delete(self, schedules: Vec<Schedule>) {
        spawn_local(async move {
            let message = "This removes the schedule only — backup plans are not affected.";
            let title = match schedules.as_slice() {
                [one] => format!("Delete “{}”?", one.name),
                many => format!("Delete {} schedules?", many.len()),
            };
            if confirm(title, message, "Delete").await {
                let result = attempt_each(schedules, |c, s| c.remove_schedule(s.id)).await;
                self.error.set(result.err().unwrap_or_default());
            }
        });
    }

    fn has_read_only_repo(&self, schedule: &Schedule) -> bool {
        let (plans, repos) = (self.plans.get(), self.repos.get());
        let repo_of = |id: &String| plans.iter().find(|p| p.id == *id).map(|p| &p.repo_id);
        schedule.plan_ids.iter().filter_map(repo_of).any(|repo| repos.iter().any(|r| r.id == *repo && r.read_only))
    }
}

pub fn page() -> impl View {
    let (nav, session) = (use_store::<Nav>(), use_store::<Session>());
    let page = Page {
        nav,
        tasks: use_store(),
        schedules: load(|c| c.list_schedules()),
        plans: load(|c| c.list_backup_plans()),
        repos: load(|c| c.list_repos()),
        selected: signal(Vec::new()),
        error: signal(String::new()),
    };
    // Saved, deleted, or run: its next time moved.
    listen(move |event| {
        if matches!(event, Event::SchedulesChanged) {
            page.schedules.reload();
        }
    });
    let none = move || page.schedules.get().is_empty();
    let chosen = move || untrack(|| selected_items(page.schedules.get(), &page.selected.get()));
    list_page(
        "Schedules",
        "Automate backup plans on a recurring schedule.",
        (
            Button::new("Delete…").hidden(none).enabled(move || !page.selected.with(Vec::is_empty)).on_click(move || page.delete(chosen())),
            Button::new("New Schedule…").button_style(ButtonStyle::Prominent).on_click(move || nav.go(Route::ScheduleEdit { id: None })),
        ),
        (
            error_text(page.error),
            Show::new(move || !session.tray.get(), move || {
                banner(
                    icons::warning(),
                    Color::Warning,
                    "System tray is disabled. Schedules will not run while the app window is closed.",
                    Button::new("Open Settings").on_click(move || nav.open(Route::Settings(SettingsAction::None))),
                )
            }),
            Show::new(move || page.schedules.is_ready() && none(), || {
                empty_state("No schedules", "Create a schedule to automatically run backup plans at set times.", ())
            }),
            List::new(move || page.schedules.get(), row_key, move |s| row(page, s))
                .selected(page.selected)
                .selection_mode(SelectionMode::Multiple)
                .on_activate(move |key| {
                    if let Some(s) = page.schedules.get_untracked().iter().find(|s| row_key(*s) == key) {
                        page.edit(s.id.clone());
                    }
                })
                .hidden(none)
                .list_style(ListStyle::Framed)
                .a11y_label("Schedules")
                .estimated_row_height(72)
                .grow(1.0)
                .basis(0),
        ),
    )
}

fn menu(page: Page, schedule: &Schedule) -> impl MenuEntries + 'static {
    let (id, schedule) = (schedule.id.clone(), schedule.clone());
    (
        MenuItem::new("Edit Schedule").on_select(move || page.edit(id.clone())),
        MenuSeparator,
        MenuItem::new("Delete…").on_select(move || page.delete(vec![schedule.clone()])),
    )
}

fn row(page: Page, schedule: Schedule) -> impl View {
    let details = format!("{} · {}", schedule.cron_expr, format::plural(schedule.plan_ids.len() as u64, "plan"));
    let (enabled, last, next) = (schedule.enabled, schedule.last_run_at, schedule.next_run_at);
    let times = move || {
        // Overdue comes with the clock, not with a change.
        page.tasks.minute.get();
        let next = match next {
            _ if !enabled => "—".into(),
            next if format::is_overdue(next) => "Overdue — running soon".into(),
            next => format::timestamp(next),
        };
        format!("Last run: {} · Next run: {next}", format::timestamp(last))
    };
    let fails = {
        let schedule = schedule.clone();
        move || page.has_read_only_repo(&schedule)
    };
    let toggle = {
        let id = schedule.id.clone();
        move |on| {
            let id = id.clone();
            attempt(page.error, async move {
                let result = call(move |c| c.toggle_schedule(id, on)).await;
                // Also after an error, so the switch shows what's stored.
                page.schedules.reload();
                result
            });
        }
    };
    Row::new()
        .gap(Spacing::Md)
        .align(Align::Center)
        .padding_x(Spacing::Md)
        .padding_y(Spacing::Sm)
        .context_menu(menu(page, &schedule))
        .children((
            Icon::new(icons::schedule()).color(Color::SecondaryLabel),
            Column::new().grow(1.0).shrink(1.0).basis(0).min_width(0).children((
                one_line(schedule.name.clone()).weight(FontWeight::Semibold),
                caption(details).max_lines(1),
                caption(times).max_lines(1),
                Show::new(fails, || {
                    caption("One of this schedule's plans targets a read-only repository — that backup will fail.").color(Color::Warning)
                }),
            )),
            Switch::new(format!("{} enabled", schedule.name)).checked(enabled).on_change(toggle),
            more_button(&schedule.name).menu(menu(page, &schedule)),
        ))
}
