//! Calls into the core, off the UI thread, and its events, on it.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::future::Future;
use std::rc::Rc;

use mitsuami::prelude::*;
use resty_core::{Core, rt};
use tokio::sync::mpsc::UnboundedReceiver;

use crate::host::Event;

type Listener = Rc<dyn Fn(&Event)>;

/// The core and its events, `provide`d in the app's scope.
#[derive(Clone)]
pub struct Backend {
    pub core: Core,
    listeners: Rc<RefCell<BTreeMap<u64, Listener>>>,
}

impl Backend {
    pub fn new(core: Core) -> Backend {
        Backend { core, listeners: Rc::default() }
    }

    /// Hands the core's events to whoever listens, for as long as the app runs. Call in the
    /// app's scope.
    pub fn pump(&self, mut events: UnboundedReceiver<Event>) {
        let backend = self.clone();
        spawn_local(async move {
            while let Some(event) = events.recv().await {
                // Copied out: a listener can add or drop others.
                let listeners: Vec<Listener> = backend.listeners.borrow().values().cloned().collect();
                batch(|| listeners.iter().for_each(|listener| listener(&event)));
            }
        });
    }
}

fn backend() -> Backend {
    inject::<Backend>().expect("a Backend is provided in the app's scope")
}

/// The core itself, for what's instant and touches no database.
pub fn core() -> Core {
    backend().core
}

/// Runs a synchronous command on a worker thread. The command goes on if the caller goes away.
pub fn call<T: Send + 'static>(
    command: impl FnOnce(&Core) -> Result<T, String> + Send + 'static,
) -> impl Future<Output = Result<T, String>> {
    let core = core();
    let task = rt::spawn_blocking(move || command(&core));
    async move { task.await.unwrap_or_else(|e| Err(e.to_string())) }
}

/// Runs an async command on the core's runtime, as `call` does.
pub fn run<T, F>(command: impl FnOnce(Core) -> F) -> impl Future<Output = Result<T, String>>
where
    T: Send + 'static,
    F: Future<Output = Result<T, String>> + Send + 'static,
{
    let task = rt::spawn(command(core()));
    async move { task.await.unwrap_or_else(|e| Err(e.to_string())) }
}

/// Calls `listener` with every event until this scope goes.
pub fn listen(listener: impl Fn(&Event) + 'static) {
    let listeners = backend().listeners;
    let scope = Owner::current().expect("listen is called in a scope");
    let id = listeners.borrow().last_key_value().map_or(0, |(id, _)| id + 1);
    let in_scope = move |event: &Event| {
        // Dropped by a listener before it, for this same event.
        if scope.is_alive() {
            scope.with(|| listener(event));
        }
    };
    listeners.borrow_mut().insert(id, Rc::new(in_scope));
    on_cleanup(move || {
        listeners.borrow_mut().remove(&id);
    });
}

/// Loads `command`'s result now, into a signal, and again on each `reload`.
pub struct Loaded<T: 'static> {
    resource: Resource<T, String>,
}

impl<T: 'static> Clone for Loaded<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: 'static> Copy for Loaded<T> {}

pub fn load<T: Send + 'static>(
    command: impl Fn(&Core) -> Result<T, String> + Clone + Send + 'static,
) -> Loaded<T> {
    Loaded { resource: resource(move || call(command.clone())) }
}

impl<T: Clone + Default + 'static> Loaded<T> {
    /// The last value loaded; the default until there's one.
    pub fn get(&self) -> T {
        self.resource.data().unwrap_or_default()
    }

    pub fn get_untracked(&self) -> T {
        untrack(|| self.get())
    }

    pub fn is_ready(&self) -> bool {
        self.resource.with_data(|d| d.is_some())
    }

    pub fn error(&self) -> Option<String> {
        self.resource.error()
    }

    pub fn reload(&self) {
        self.resource.refetch();
    }
}

/// Runs a command on each item in turn, on a worker thread, up to the first that fails.
pub fn attempt_each<T: Send + 'static>(
    items: Vec<T>,
    command: impl Fn(&Core, T) -> Result<(), String> + Send + 'static,
) -> impl Future<Output = Result<(), String>> {
    call(move |c| items.into_iter().try_for_each(|item| command(c, item)))
}
