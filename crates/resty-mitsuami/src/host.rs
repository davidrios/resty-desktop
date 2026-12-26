//! This app's side of the core's `Host`: events cross to the UI thread, and the login entry is
//! the one the Tauri app writes.

use auto_launch::{AutoLaunch, AutoLaunchBuilder};
use resty_core::FROM_AUTOSTART_ARG;
use resty_core::host::{AppDirs, Host};
use resty_core::types::{
    QUEUE_EVENT, QueueSnapshot, RUN_FINISHED_EVENT, RestoreProgress, RunResult, TASK_EVENT, TaskEvent,
};
use serde::de::DeserializeOwned;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

/// What the core tells the UI.
#[derive(Debug, Clone)]
pub enum Event {
    Task(TaskEvent),
    Queue(QueueSnapshot),
    RunFinished(RunResult),
    RestoreProgress(RestoreProgress),
    /// A repository's snapshot list changed in the background.
    SnapshotsRefreshed(String),
    SchedulesChanged,
    HistoryUpdated,
    /// A desktop notification to show: only the UI thread can.
    Notify { title: String, body: String },
}

impl Event {
    fn parse(name: &str, payload: serde_json::Value) -> Option<Event> {
        fn read<T: DeserializeOwned>(payload: serde_json::Value) -> Option<T> {
            serde_json::from_value(payload).ok()
        }
        match name {
            TASK_EVENT => read(payload).map(Event::Task),
            QUEUE_EVENT => read(payload).map(Event::Queue),
            RUN_FINISHED_EVENT => read(payload).map(Event::RunFinished),
            "restore:progress" => read(payload).map(Event::RestoreProgress),
            "snapshots:refreshed" => {
                payload.get("repoId").and_then(|id| id.as_str()).map(|id| Event::SnapshotsRefreshed(id.to_owned()))
            }
            "schedules:changed" => Some(Event::SchedulesChanged),
            "backup:history-updated" => Some(Event::HistoryUpdated),
            _ => None,
        }
    }
}

pub struct NativeHost {
    events: UnboundedSender<Event>,
    login: Result<AutoLaunch, String>,
}

impl NativeHost {
    /// The host, and the end the UI reads its events from.
    pub fn new() -> (NativeHost, UnboundedReceiver<Event>) {
        let (events, receiver) = unbounded_channel();
        (NativeHost { events, login: login_entry() }, receiver)
    }

    fn login(&self) -> Result<&AutoLaunch, String> {
        self.login.as_ref().map_err(Clone::clone)
    }
}

/// The entry that starts the app at login. Named as the Tauri app names it, so there is only
/// ever one, for whichever of the two was asked last.
fn login_entry() -> Result<AutoLaunch, String> {
    // In an AppImage the running file is in a mount that goes with the process.
    let exe = match std::env::var_os("APPIMAGE") {
        Some(image) => image.into(),
        None => std::env::current_exe().map_err(|e| e.to_string())?,
    };
    AutoLaunchBuilder::new()
        .set_app_name("resty-desktop")
        .set_app_path(&exe.display().to_string())
        .set_use_launch_agent(true)
        .set_args(&[FROM_AUTOSTART_ARG])
        .build()
        .map_err(|e| e.to_string())
}

impl Host for NativeHost {
    fn emit(&self, event: &str, payload: serde_json::Value) {
        if let Some(event) = Event::parse(event, payload) {
            // The UI is gone only as the app ends.
            let _ = self.events.send(event);
        }
    }

    fn notify(&self, title: &str, body: &str) {
        let _ = self.events.send(Event::Notify { title: title.into(), body: body.into() });
    }

    fn version(&self) -> String {
        version()
    }

    fn launch_at_login_enabled(&self) -> Result<bool, String> {
        self.login()?.is_enabled().map_err(|e| e.to_string())
    }

    fn enable_launch_at_login(&self) -> Result<(), String> {
        self.login()?.enable().map_err(|e| e.to_string())
    }

    fn disable_launch_at_login(&self) -> Result<(), String> {
        self.login()?.disable().map_err(|e| e.to_string())
    }
}

/// The version both apps are released as: `tauri.conf.json`'s, the only one there is.
pub fn version() -> String {
    const CONFIG: &str = include_str!("../../../src-tauri/tauri.conf.json");
    let config: serde_json::Value = serde_json::from_str(CONFIG).expect("tauri.conf.json is JSON");
    config["version"].as_str().unwrap_or_default().to_owned()
}

/// The folders Tauri resolves for the same identifier, so both apps have one database.
pub fn app_dirs() -> AppDirs {
    let own = |dir: Option<std::path::PathBuf>| dir.map(|d| d.join(resty_core::IDENTIFIER));
    AppDirs {
        home: dirs::home_dir(),
        data: own(dirs::data_dir()),
        local_data: own(dirs::data_local_dir()),
        cache: own(dirs::cache_dir()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_version_is_the_tauri_apps() {
        assert_eq!(version().split('.').count(), 3, "{}", version());
    }

    #[test]
    fn events_are_read_and_unknown_ones_dropped() {
        assert!(matches!(Event::parse("schedules:changed", json!(null)), Some(Event::SchedulesChanged)));
        let refreshed = Event::parse("snapshots:refreshed", json!({ "repoId": "r" }));
        assert!(matches!(refreshed, Some(Event::SnapshotsRefreshed(id)) if id == "r"));
        assert!(Event::parse("menu:settings", json!(null)).is_none());
        assert!(Event::parse(TASK_EVENT, json!({ "kind": "nonsense" })).is_none());
    }
}
