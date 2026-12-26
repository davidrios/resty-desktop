//! What the core needs from the program it runs in, and nothing about which one that is.
//!
//! Two frontends drive this crate: the Tauri app (`src-tauri`, a web view) and the native one
//! (`crates/resty-mitsuami`). Each implements [`Host`] and hands it to `Core::open`. Commands
//! reach shared state and send events through [`AppHandle`], whose `state`/`emit` mirror the
//! Tauri calls this code was written against.

use std::any::{type_name, Any, TypeId};
use std::collections::HashMap;
use std::ops::Deref;
use std::path::PathBuf;
use std::sync::Arc;

use serde::Serialize;

/// The frontend's side of the contract. Called from any thread.
pub trait Host: Send + Sync + 'static {
    /// Hands an event to the UI. Event names and payload shapes are the ones the web frontend
    /// listens for (`task`, `backup:queue`, `snapshots:refreshed`, ...).
    fn emit(&self, event: &str, payload: serde_json::Value);
    /// Shows a desktop notification. Best-effort: a failure must not surface.
    fn notify(&self, title: &str, body: &str);
    /// The app's version, as shown to the user and written into export bundles.
    fn version(&self) -> String;
    fn launch_at_login_enabled(&self) -> Result<bool, String>;
    fn enable_launch_at_login(&self) -> Result<(), String>;
    fn disable_launch_at_login(&self) -> Result<(), String>;
}

/// The app's folders. `None` where the platform couldn't resolve one.
#[derive(Debug, Clone, Default)]
pub struct AppDirs {
    pub home: Option<PathBuf>,
    pub data: Option<PathBuf>,
    pub local_data: Option<PathBuf>,
    pub cache: Option<PathBuf>,
}

/// Shared state, borrowed from the app for as long as the handle lives.
pub struct State<'r, T: Send + Sync + 'static>(&'r T);

impl<'r, T: Send + Sync + 'static> State<'r, T> {
    pub fn inner(&self) -> &'r T {
        self.0
    }
}

impl<T: Send + Sync + 'static> Clone for State<'_, T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: Send + Sync + 'static> Copy for State<'_, T> {}

impl<T: Send + Sync + 'static> Deref for State<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        self.0
    }
}

type StateMap = HashMap<TypeId, Box<dyn Any + Send + Sync>>;

struct Inner {
    host: Box<dyn Host>,
    dirs: AppDirs,
    states: StateMap,
}

/// Cheap to clone; every clone is the same app.
#[derive(Clone)]
pub struct AppHandle(Arc<Inner>);

impl AppHandle {
    /// Panics if `T` was never managed, which is a programming error: `Core::open` manages
    /// every state before the first handle exists.
    pub fn state<T: Send + Sync + 'static>(&self) -> State<'_, T> {
        self.try_state().unwrap_or_else(|| panic!("state {} is not managed", type_name::<T>()))
    }

    pub fn try_state<T: Send + Sync + 'static>(&self) -> Option<State<'_, T>> {
        self.0.states.get(&TypeId::of::<T>())?.downcast_ref().map(State)
    }

    pub fn emit(&self, event: &str, payload: impl Serialize) -> Result<(), String> {
        let payload = serde_json::to_value(payload).map_err(|e| e.to_string())?;
        self.0.host.emit(event, payload);
        Ok(())
    }

    pub fn host(&self) -> &dyn Host {
        &*self.0.host
    }

    pub fn dirs(&self) -> &AppDirs {
        &self.0.dirs
    }
}

/// Collects the states, then becomes the handle: nothing can be managed once it is shared.
pub(crate) struct AppBuilder(Inner);

impl AppBuilder {
    pub fn new(host: impl Host, dirs: AppDirs) -> Self {
        Self(Inner { host: Box::new(host), dirs, states: HashMap::new() })
    }

    pub fn manage<T: Send + Sync + 'static>(mut self, state: T) -> Self {
        self.0.states.insert(TypeId::of::<T>(), Box::new(state));
        self
    }

    pub fn build(self) -> AppHandle {
        AppHandle(Arc::new(self.0))
    }
}
