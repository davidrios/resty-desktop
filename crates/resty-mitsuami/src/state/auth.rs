//! Locked or not (`src/App.tsx`).

use mitsuami::prelude::*;

use super::backend::{call, core, run};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Auth {
    Loading,
    /// First launch, or after a reset: a master password to make.
    Setup,
    Locked,
    /// macOS is about to ask for the saved key, as the app was updated.
    UpdateNotice,
    Unlocked,
}

/// What a running purge refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    Lock,
    Quit,
}

#[derive(Clone, Copy)]
pub struct Session {
    pub auth: Signal<Auth>,
    /// Why the unlock screen shows although unlocking is automatic.
    pub notice: Signal<Option<&'static str>>,
    pub refused: Signal<Option<Refused>>,
    /// The unlock screen's "Reset Application" dialog shows.
    pub asked_to_reset: Signal<Option<()>>,
    /// The app keeps running in the tray when its window closes.
    pub tray: Signal<bool>,
    /// The window's `open`.
    pub window_open: Signal<bool>,
    pub window: NodeRef,
}

impl Store for Session {
    fn create() -> Session {
        Session {
            auth: signal(Auth::Loading),
            notice: signal(None),
            refused: signal(None),
            asked_to_reset: signal(None),
            tray: signal(false),
            window_open: signal(true),
            window: node_ref(),
        }
    }
}

impl Session {
    pub fn is_unlocked(&self) -> bool {
        self.auth.get() == Auth::Unlocked
    }

    /// Finds out which screen to start on, unlocking by itself where that's set up.
    pub fn start(&self) {
        let session = *self;
        self.spawn(async move {
            // A database that can't say is treated as new, which can't harm it: setting up over
            // an existing password is refused.
            if !call(|c| c.is_app_setup()).await.unwrap_or(false) {
                session.enter(Auth::Setup);
            } else if call(|c| c.auto_unlock_needs_prompt_warning()).await.unwrap_or(false) {
                session.enter(Auth::UpdateNotice);
            } else {
                session.auto_unlock().await;
            }
        });
    }

    pub fn spawn_auto_unlock(&self) {
        let session = *self;
        self.spawn(async move { session.auto_unlock().await });
    }

    async fn auto_unlock(self) {
        let result = run(|c| async move { c.try_auto_unlock().await }).await;
        let reason = match &result {
            Ok(result) if result.unlocked => return self.enter(Auth::Unlocked),
            Ok(result) => result.reason.as_str(),
            Err(_) => "denied",
        };
        self.notice.set(match reason {
            "denied" => Some(
                "Automatic unlock couldn't access your keychain. Enter your master password to continue.",
            ),
            "stale" => Some(
                "Your saved key is no longer valid and has been removed. Enter your master password to continue.",
            ),
            _ => None,
        });
        self.enter(Auth::Locked);
    }

    /// Moves to `auth`. Until the first unlock, anything that needs the user brings up a window
    /// that a login launch left hidden.
    fn enter(&self, auth: Auth) {
        if auth != Auth::Unlocked {
            self.window_open.set(true);
        }
        self.auth.set(auth);
    }

    pub fn unlocked(&self) {
        self.notice.set(None);
        self.auth.set(Auth::Unlocked);
    }

    /// After a reset: everything is gone, the tray setting with it.
    pub fn was_reset(&self) {
        self.tray.set(false);
        self.notice.set(None);
        self.auth.set(Auth::Setup);
    }

    /// Locks. From the tray, a hidden window stays hidden.
    pub fn lock(&self) {
        let session = *self;
        self.spawn(async move {
            match call(|c| c.lock_app()).await {
                Ok(()) => {
                    session.notice.set(None);
                    session.auth.set(Auth::Locked);
                }
                Err(_) if core().is_purging() => session.refuse(Refused::Lock),
                Err(e) => eprintln!("could not lock: {e}"),
            }
        });
    }

    fn refuse(&self, what: Refused) {
        self.show_window();
        self.refused.set(Some(what));
    }

    pub fn show_window(&self) {
        self.window_open.set(true);
        self.window.present();
    }

    /// The close button: to the tray, or out.
    pub fn close_window(&self) {
        if self.tray.get_untracked() { self.window_open.set(false) } else { self.quit() }
    }

    /// Quits, unless a purge is running. Backups still waiting are recorded as cancelled.
    pub fn quit(&self) {
        let core = core();
        if core.is_purging() {
            return self.refuse(Refused::Quit);
        }
        core.shut_down();
        quit();
    }
}
