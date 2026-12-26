//! A module per page, and the dialogs with a life of their own.

pub mod about;
pub mod auth;
mod backup;
mod browse;
mod diff;
mod index_all;
mod logs;
mod mirror;
mod plan_edit;
mod plans;
mod prune;
pub mod purge;
mod repo_editor;
mod repositories;
mod restore;
mod retention;
mod schedule_edit;
mod schedules;
mod search;
mod settings;
mod snapshots;
mod transfer;
mod webhook;

use crate::app::AnyPage;
use crate::state::nav::Route;

pub fn page(route: Route) -> AnyPage {
    match route {
        Route::Repositories { create } => AnyPage::new(repositories::page(create)),
        Route::Snapshots { repo_id } => AnyPage::new(snapshots::page(repo_id)),
        Route::Browse { repo_id, snapshot_id, folder } => AnyPage::new(browse::page(repo_id, snapshot_id, folder)),
        Route::Search { repo_id, snapshot, query } => AnyPage::new(search::snapshot_page(repo_id, snapshot, query)),
        Route::RepoSearch { repo_id, query } => AnyPage::new(search::repo_page(repo_id, query)),
        Route::Diff { repo_id, older, newer } => AnyPage::new(diff::page(repo_id, older, newer)),
        Route::Plans => AnyPage::new(plans::page()),
        Route::PlanEdit { id, copy_of } => AnyPage::new(plan_edit::page(id, copy_of)),
        Route::Schedules => AnyPage::new(schedules::page()),
        Route::ScheduleEdit { id } => AnyPage::new(schedule_edit::page(id)),
        Route::Logs => AnyPage::new(logs::page()),
        Route::Settings(action) => AnyPage::new(settings::page(action)),
        Route::About => AnyPage::new(about::page()),
    }
}
