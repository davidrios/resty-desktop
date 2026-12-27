//! Setting the master password, unlocking with it, and starting over
//! (`src/pages/AuthPage.tsx`).

use mitsuami::prelude::*;

use crate::state::auth::{Auth, Session};
use crate::state::backend::{call, run};
use crate::ui::{caption, dialog, dialog_buttons, error_text, labeled, spinner};

/// The window's content while it isn't unlocked.
pub fn screen(auth: Auth) -> impl View {
    let session = use_store::<Session>();
    let content = Column::new().width(360).gap(Spacing::Lg);
    let content = match auth {
        Auth::Loading | Auth::Unlocked => content.align(Align::Center).child(spinner("Loading…")),
        Auth::Setup => content.child(password_form(session, true)),
        Auth::Locked => content.children((password_form(session, false), forgot(session))),
        Auth::UpdateNotice => content.children((
            Text::new("Resty Desktop was updated").text_style(TextStyle::Title),
            Text::new(
                "macOS will ask for permission to read your saved key. Choose Always Allow so you aren't asked again \
                 until the next update.",
            ),
            Button::new("Continue").role(ButtonRole::Default).on_click(move || session.spawn_auto_unlock()),
        )),
    };
    Column::new().grow(1.0).justify(Justify::Center).align(Align::Center).padding(Spacing::Xl).children((
        content,
        reset_dialog(session),
    ))
}

fn password_form(session: Session, setup: bool) -> impl View {
    let (password, again) = (signal(String::new()), signal(String::new()));
    let (error, busy) = (signal(String::new()), signal(false));
    let field = node_ref();
    field.focus();
    let submit = move || {
        if busy.get_untracked() {
            return;
        }
        let entered = password.get_untracked();
        if setup && entered.chars().count() < 8 {
            return error.set("Master password must be at least 8 characters.".into());
        }
        if setup && entered != again.get_untracked() {
            return error.set("Passwords do not match.".into());
        }
        error.set(String::new());
        busy.set(true);
        spawn_local(async move {
            let result = if setup {
                run(|c| async move { c.setup_master_password(entered).await }).await
            } else {
                run(|c| async move { c.unlock_app(entered).await }).await
            };
            busy.set(false);
            match result {
                Ok(()) => session.unlocked(),
                Err(e) => error.set(e),
            }
        });
    };
    let (title, what, action) = if setup {
        ("Set Up Resty Desktop", "Create a master password to encrypt your repository credentials.", "Create & Unlock")
    } else {
        ("Welcome Back", "Enter your master password to unlock.", "Unlock")
    };
    Column::new().gap(Spacing::Md).children((
        Text::new(title).text_style(TextStyle::Title),
        caption(what),
        Show::new(
            move || !setup && session.notice.with(Option::is_some),
            move || Text::new(move || session.notice.get().unwrap_or_default().to_owned()).color(Color::Warning),
        ),
        labeled("Master Password", PasswordInput::new().a11y_label("Master Password").bind(password).node_ref(field).on_submit(submit)),
        setup.then(|| {
            labeled("Confirm Password", PasswordInput::new().a11y_label("Confirm Password").bind(again).on_submit(submit))
        }),
        error_text(error),
        Button::new(action).role(ButtonRole::Default).enabled(move || !busy.get()).on_click(submit),
        setup.then(|| {
            caption(
                "Your master password encrypts all repository passwords using Argon2id + AES-256-GCM. It is never \
                 stored — if forgotten, the app must be reset.",
            )
        }),
    ))
}

fn forgot(session: Session) -> impl View {
    Row::new().justify(Justify::Center).child(
        Button::new("Forgot your password?").button_style(ButtonStyle::Borderless).on_click(move || ask_to_reset(session)),
    )
}

/// Asks, on the unlock screen, whether to wipe everything.
pub fn ask_to_reset(session: Session) {
    session.asked_to_reset.set(Some(()));
}

fn reset_dialog(session: Session) -> impl View {
    let (busy, error) = (signal(false), signal(String::new()));
    dialog(|()| "Reset Application".into(), session.asked_to_reset, move || busy.get_untracked(), move |()| {
        let typed = signal(String::new());
        error.set(String::new());
        let reset = move || {
            busy.set(true);
            session.spawn(async move {
                let result = call(|c| c.reset_app()).await;
                busy.set(false);
                match result {
                    Ok(()) => {
                        session.asked_to_reset.set(None);
                        session.was_reset();
                    }
                    Err(e) => error.set(e),
                }
            });
        };
        (
            Text::new(
                "This will permanently delete all saved repositories, backup plans, app settings and cached snapshot \
                 data.",
            ),
            caption("Your actual restic repositories and their data on disk are not affected."),
            labeled("Type RESET to confirm.", TextInput::new().a11y_label("Type RESET to confirm").placeholder("RESET").bind(typed)),
            error_text(error),
            dialog_buttons((
                Button::new("Cancel").role(ButtonRole::Cancel).enabled(move || !busy.get()).on_click(move || session.asked_to_reset.set(None)),
                Button::new("Reset App")
                    .role(ButtonRole::Destructive)
                    .enabled(move || !busy.get() && typed.with(|t| t == "RESET"))
                    .on_click(reset),
            )),
        )
    })
}
