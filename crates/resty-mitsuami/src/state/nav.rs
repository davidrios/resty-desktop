//! Where the user is, and the way back.

use mitsuami::prelude::*;
use resty_core::types::Snapshot;

/// The sidebar's items.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Repositories,
    Plans,
    Schedules,
    Logs,
    Settings,
    About,
}

/// What Settings opens on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsAction {
    #[default]
    None,
    Import,
    Export,
}

/// A page, with what it was opened on.
#[derive(Debug, Clone)]
pub enum Route {
    Repositories { create: bool },
    Snapshots { repo_id: String },
    Browse { repo_id: String, snapshot_id: String, folder: Option<String> },
    /// Searches one snapshot; `query` is what was typed before going to a result.
    Search { repo_id: String, snapshot: Snapshot, query: String },
    RepoSearch { repo_id: String, query: String },
    Diff { repo_id: String, older: Snapshot, newer: Snapshot },
    Plans,
    /// `id` of `None` is a new plan, a copy of `copy_of` if that's set.
    PlanEdit { id: Option<String>, copy_of: Option<String> },
    Schedules,
    ScheduleEdit { id: Option<String> },
    Logs,
    Settings(SettingsAction),
    About,
}

impl Route {
    pub fn section(&self) -> Section {
        match self {
            Route::Repositories { .. }
            | Route::Snapshots { .. }
            | Route::Browse { .. }
            | Route::Search { .. }
            | Route::RepoSearch { .. }
            | Route::Diff { .. } => Section::Repositories,
            Route::Plans | Route::PlanEdit { .. } => Section::Plans,
            Route::Schedules | Route::ScheduleEdit { .. } => Section::Schedules,
            Route::Logs => Section::Logs,
            Route::Settings(_) => Section::Settings,
            Route::About => Section::About,
        }
    }

    fn top(section: Section) -> Route {
        match section {
            Section::Repositories => Route::Repositories { create: false },
            Section::Plans => Route::Plans,
            Section::Schedules => Route::Schedules,
            Section::Logs => Route::Logs,
            Section::Settings => Route::Settings(SettingsAction::None),
            Section::About => Route::About,
        }
    }
}

/// A visit to a page. Two visits to one route are two pages, each with a state of its own.
#[derive(Debug, Clone)]
pub struct Visit {
    pub id: u64,
    pub route: Route,
}

#[derive(Clone, Copy)]
pub struct Nav {
    visits: Signal<Vec<Visit>>,
    next: Signal<u64>,
}

impl Store for Nav {
    fn create() -> Nav {
        let nav = Nav { visits: signal(Vec::new()), next: signal(0) };
        nav.open(Route::Repositories { create: false });
        nav
    }
}

impl Nav {
    fn visit(&self, route: Route) -> Visit {
        let id = self.next.get_untracked();
        self.next.set(id + 1);
        Visit { id, route }
    }

    pub fn current(&self) -> Visit {
        self.visits.with(|v| v.last().expect("there's always a page").clone())
    }

    /// Starts over at `route`: a section, a menu's command.
    pub fn open(&self, route: Route) {
        self.visits.set(vec![self.visit(route)]);
    }

    pub fn open_section(&self, section: Section) {
        self.open(Route::top(section));
    }

    /// Goes to `route`, with this page to come back to.
    pub fn go(&self, route: Route) {
        let visit = self.visit(route);
        self.visits.update(|v| v.push(visit));
    }

    pub fn can_go_back(&self) -> bool {
        self.visits.with(|v| v.len() > 1)
    }

    pub fn back(&self) {
        if untrack(|| self.can_go_back()) {
            self.visits.update(|v| {
                v.pop();
            });
        }
    }

    /// What this page is opened on when it's come back to. It stays as it is meanwhile.
    pub fn remember(&self, route: Route) {
        // Same id: the page isn't built again.
        self.visits.update(|v| v.last_mut().expect("there's always a page").route = route);
    }
}
