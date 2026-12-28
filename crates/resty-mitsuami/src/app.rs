//! The window and what's around the pages: sidebar, toolbar, menus, tray (`src/App.tsx`,
//! `src/components/Sidebar.tsx`, and the native half of `src-tauri/src/lib.rs`).

use std::path::PathBuf;

use mitsuami::prelude::*;
use resty_core::{Core, FROM_AUTOSTART_ARG};
use tokio::sync::mpsc::UnboundedReceiver;

use crate::host::{Event, NativeHost, app_dirs};
use crate::pages::{self, purge};
use crate::state::activity::Tasks;
use crate::state::auth::{Auth, Refused, Session};
use crate::state::backend::{Backend, call};
use crate::state::nav::{Nav, Route, Section, SettingsAction};
use crate::state::prefs::Prefs;
use crate::ui::{ActivityPanel, banner, icons, spinner, swap};

pub const NAME: &str = "Resty Desktop";
/// The oldest restic everything works with: 0.17.
const MIN_RESTIC: (u32, u32) = (0, 17);

const ICON: &[u8] = include_bytes!("../../../src-tauri/icons/128x128.png");
/// macOS tints it for the menu bar; elsewhere the tray shows the app's own icon.
#[cfg(target_os = "macos")]
const TRAY_ICON: &[u8] = include_bytes!("../../../src-tauri/icons/tray-icon.png");
#[cfg(not(target_os = "macos"))]
const TRAY_ICON: &[u8] = include_bytes!("../../../src-tauri/icons/32x32.png");

/// Asks the Windows app only whether it can run here: it answers with its exit code, 0 for yes.
/// The installer (`packaging/windows.nsi`) does, to choose between this app and the Tauri one.
#[cfg(windows)]
const CHECK_WINUI_ARG: &str = "--check-winui";

/// Ends the app where WinUI can't run, saying what to do. The installer asks the same question, so
/// running it again puts the Tauri app here instead.
#[cfg(windows)]
fn require_winui() {
    let available = mitsuami::winui::runtime_available();
    if std::env::args().any(|arg| arg == CHECK_WINUI_ARG) {
        std::process::exit(if available { 0 } else { 1 });
    }
    if !available {
        mitsuami::fatal_error(
            "Resty Desktop can't start",
            "The Windows App Runtime, which this version needs, is missing or doesn't work on this PC.\n\n\
             Run the Resty Desktop installer again. It repairs this, or installs the version that doesn't \
             need it. Your repositories, plans and history are kept.\n\n\
             https://github.com/nraboy/resty-desktop/releases",
        );
        std::process::exit(1);
    }
}

/// Runs the app until it quits.
pub fn run() {
    #[cfg(windows)]
    require_winui();
    // Beside the caption buttons, as in File Explorer, not on a row of its own.
    #[cfg(windows)]
    mitsuami::winui::set_toolbar_place(mitsuami::winui::ToolbarPlace::InTitleBar(mitsuami::winui::ToolbarAlign::End));
    App::new()
        // Not the Tauri app's id: on Linux it's how the desktop tells the two windows apart.
        .id("com.nraboy.restydesktop.native")
        .name(NAME)
        .icon(AppIcon::bytes(ICON))
        .single_instance()
        .runs_without_windows()
        // Runs only in the first instance; a second hands over its launch and ends.
        .open(|| {
            let (host, events) = NativeHost::new();
            let dirs = app_dirs();
            let prefs = dirs.data.clone();
            match Core::open(host, dirs) {
                Ok(core) => main_window(core, events, prefs),
                Err(error) => {
                    eprintln!("{error}");
                    mitsuami::fatal_error("Resty Desktop can't start", &error);
                    std::process::exit(1);
                }
            }
        })
        .run();
}

/// Sets up the app's state around `core`, and its window. `prefs` is where the window's place
/// is kept.
fn main_window(core: Core, events: UnboundedReceiver<Event>, prefs: Option<PathBuf>) -> Window {
    core.migrate_autostart_args();
    core.spawn_background();
    let backend = Backend::new(core.clone());
    provide(backend.clone());
    provide(Prefs::load(prefs));
    start(&backend, events);

    let session = use_store::<Session>();
    session.tray.set(core.tray_on());
    session.window_open.set(!core.starts_hidden());
    install_tray(session);
    // Launched again by hand. The login entry's launch isn't someone asking for the window.
    on_reopen(move |reopen| {
        if !reopen.args().iter().any(|arg| arg == FROM_AUTOSTART_ARG) {
            session.show_window();
        }
    });

    let prefs = inject::<Prefs>().expect("provided above");
    Window::new(NAME)
        .size(Size::new(1180.0, 760.0))
        .min_size(Size::new(760.0, 480.0))
        .placement(Placement::Centred)
        .frame(prefs.frame)
        .maximized(prefs.maximized)
        .open(session.window_open)
        .on_close_request(move || session.close_window())
        .node_ref(session.window)
        .content(Shell::new)
}

/// Starts listening to the core, and finds out which screen to show. A `Backend` and `Prefs` are
/// provided in the app's scope by then.
pub fn start(backend: &Backend, events: UnboundedReceiver<Event>) {
    backend.pump(events);
    // Made now, to hear everything from the start.
    use_store::<Tasks>();
    use_store::<Session>().start();
}

/// The tray's icon while the setting is on. Its menu says when the app is locked, as few Linux
/// desktops show tooltips.
fn install_tray(session: Session) {
    let nav = use_store::<Nav>();
    let locked = move || !session.is_unlocked();
    let tray = move || {
        TrayIcon::new(NAME)
            .icon(AppIcon::bytes(TRAY_ICON))
            .tooltip(move || if locked() { format!("{NAME} — Locked") } else { NAME.into() })
            .menu(Menu::new("").children((
                MenuItem::new("Locked").enabled(false).visible(locked),
                MenuItem::new("Open").on_select(move || session.show_window()),
                MenuItem::new("Settings").visible(move || !locked()).on_select(move || {
                    nav.open(Route::Settings(SettingsAction::None));
                    session.show_window();
                }),
                // Leaves a hidden window hidden.
                MenuItem::new("Lock Now").visible(move || !locked()).on_select(move || session.lock()),
                MenuSeparator,
                MenuItem::new(format!("Quit {NAME}")).on_select(move || session.quit()),
            )))
    };
    // The icon goes with the scope it's set in.
    effect(move || {
        if session.tray.get() {
            untrack(|| set_tray(tray()));
        }
    });
}

/// The window's content: the unlock screen, or the app.
#[component]
pub fn Shell() -> impl View {
    let session = use_store::<Session>();
    watch_refusals(session);
    view! {
        <Column grow=1.0>
            {menu_bar(session)}
            {swap(move || session.auth.get(), move |auth| match auth {
                Auth::Unlocked => AnyPage::new(Main::new()),
                auth => AnyPage::new(pages::auth::screen(auth)),
            })}
        </Column>
    }
}

/// A view of any type, for matches whose arms differ.
pub struct AnyPage(mitsuami::core::AnyView);

impl AnyPage {
    pub fn new(view: impl View) -> AnyPage {
        AnyPage(mitsuami::core::AnyView::new(view))
    }
}

impl View for AnyPage {
    fn build(self, ui: &Ui) -> NodeId {
        self.0.build(ui)
    }
}

/// Tells the user why the app won't lock or quit.
fn watch_refusals(session: Session) {
    effect(move || {
        let Some(refused) = session.refused.get() else { return };
        let what = if refused == Refused::Quit { "quit" } else { "lock" };
        spawn_local(async move {
            let message = format!("A purge is running. Stop it or wait for it to finish, then {what}.");
            alert(Alert::new(format!("Can't {what} right now")).message(message).button("OK")).await;
            session.refused.set(None);
        });
    });
}

/// The window's menus. Windows has none: everything is in the sidebar and toolbar, and a menu
/// bar would sit against them in the window.
fn menu_bar(session: Session) -> impl Children {
    let nav = use_store::<Nav>();
    let unlocked = move || session.is_unlocked();
    let open = move |route: Route| move || nav.open(route.clone());
    let github = || {
        let opened = launch_url(pages::about::REPOSITORY_URL);
        spawn_local(async move {
            let _ = opened.await;
        });
    };
    let bar = MenuBar::new()
        .menu(Menu::new("File").children((
            MenuItem::new("New Repository…").shortcut(Shortcut::primary('n')).visible(unlocked).on_select(open(Route::Repositories { create: true })),
            MenuItem::new("New Backup Plan…").shortcut(Shortcut::primary('n').shift()).visible(unlocked).on_select(open(Route::PlanEdit { id: None, copy_of: None })),
            MenuSeparator,
            MenuItem::new("Import…").visible(unlocked).on_select(open(Route::Settings(SettingsAction::Import))),
            MenuItem::new("Export…").visible(unlocked).on_select(open(Route::Settings(SettingsAction::Export))),
            MenuSeparator,
            MenuItem::new("Reset Application…").visible(move || session.auth.get() == Auth::Locked).on_select(move || pages::auth::ask_to_reset(session)),
            MenuItem::new("Lock Now").shortcut(Shortcut::primary('l')).visible(unlocked).on_select(move || session.lock()),
            MenuItem::new("Settings…").role(MenuRole::Settings).shortcut(Shortcut::primary(',')).visible(unlocked).on_select(open(Route::Settings(SettingsAction::None))),
            MenuItem::new(format!("Quit {NAME}")).role(MenuRole::Quit).shortcut(Shortcut::primary('q')).on_select(move || session.quit()),
        )))
        .menu(Menu::new("Help").children((
            MenuItem::new(format!("About {NAME}")).role(MenuRole::About).visible(unlocked).on_select(open(Route::About)),
            MenuItem::new("Source on GitHub").on_select(github),
        )));
    if cfg!(windows) { None } else { Some(bar) }
}

/// Everything there is once unlocked.
#[component]
fn Main() -> impl View {
    let (nav, tasks) = (use_store::<Nav>(), use_store::<Tasks>());
    // What changed while locked was read without a key.
    tasks.reload();
    view! {
        <Column grow=1.0>
            {sidebar(nav)}
            {toolbar(nav, tasks)}
            <ResticBanners/>
            <Row grow=1.0 basis=0 min_height=0>
                <Column grow=1.0 shrink=1.0 basis=0 min_width=0>
                    // A page per visit, each with a state of its own.
                    <For each=move || vec![nav.current()] key=|visit: &crate::state::nav::Visit| visit.id let:visit>
                        {pages::page(visit.route)}
                    </For>
                </Column>
                <Show when=tasks.shown>
                    <Separator orientation=Orientation::Vertical/>
                    <ActivityPanel/>
                </Show>
            </Row>
            <purge::PurgeDialog/>
        </Column>
    }
}

fn sidebar(nav: Nav) -> impl View {
    let section = signal(untrack(|| nav.current().route.section()));
    watch(move || nav.current().route.section(), move |now, _| section.set(*now));
    watch(
        move || section.get(),
        move |picked, _| {
            // Only the user's choice: following the page isn't one.
            if untrack(|| nav.current().route.section()) != *picked {
                nav.open_section(*picked);
            }
        },
    );
    let item = |title: &str, section: Section, icon: &'static str| SidebarItem::new(title, section).icon(icon);
    let sidebar = Sidebar::new(section)
        .children((
            item("Repositories", Section::Repositories, icons::repository()),
            item("Backup Plans", Section::Plans, icons::plan()),
            item("Schedules", Section::Schedules, icons::schedule()),
            item("Logs", Section::Logs, icons::logs()),
            item("Settings", Section::Settings, icons::settings()),
            item("About", Section::About, icons::about()),
        ))
        // The section's own page again, from one of the pages under it.
        .on_activate(move |section| nav.open_section(section));
    #[cfg(target_os = "macos")]
    let sidebar = sidebar.native(crate::ui::macos::sidebar_width());
    sidebar
}

fn toolbar(nav: Nav, tasks: Tasks) -> impl View {
    let session = use_store::<Session>();
    let running = move || match tasks.count() {
        0 => "No background activity".to_owned(),
        1 => "1 task running".to_owned(),
        n => format!("{n} tasks running"),
    };
    view! {
        <Toolbar>
            <Show when=move || nav.can_go_back()>
                <Button icon=icons::back() icon_only=true button_style=ButtonStyle::Borderless tooltip="Back"
                    @click=move || nav.back()>"Back"</Button>
            </Show>
            <Show when=move || tasks.count().gt(&0)>{spinner("Background activity")}</Show>
            <ToggleButton icon=icons::activity() icon_only=true button_style=ButtonStyle::Borderless
                tooltip=running bind=tasks.shown>{move || format!("Activity: {}", running())}</ToggleButton>
            <Button icon=icons::lock() icon_only=true button_style=ButtonStyle::Borderless tooltip="Lock Now"
                @click=move || session.lock()>"Lock Now"</Button>
        </Toolbar>
    }
}

/// Changes when the restic path is saved, to check again.
#[derive(Clone, Copy)]
pub struct ResticChecks(pub Signal<u64>);

impl Store for ResticChecks {
    fn create() -> ResticChecks {
        ResticChecks(signal(0))
    }
}

/// Says when restic can't run, or is too old. The first isn't dismissible: nothing works
/// without it, and it goes by itself once restic runs.
#[component]
fn ResticBanners() -> impl View {
    let nav = use_store::<Nav>();
    let checks = use_store::<ResticChecks>().0;
    let version = resource_on(move || checks.get(), |_| call(|c| c.get_restic_version()));
    let dismissed = signal(false);
    let too_old = move || version.data().as_deref().and_then(restic_version).is_some_and(|v| v < MIN_RESTIC);
    // It may just have been installed, from the browser this window lost its focus to.
    let viewport_active = move || version.with_error(|e| e.is_some());
    spawn_local(async move {
        loop {
            sleep(std::time::Duration::from_secs(10)).await;
            if untrack(viewport_active) {
                version.refetch();
            }
        }
    });
    view! {
        <Column>
            <Show when=move || version.with_error(|e| e.is_some())>
                {banner(icons::error(), Color::Error, move || version.error().unwrap_or_default(),
                    Button::new("Open Settings").on_click(move || nav.open(Route::Settings(SettingsAction::None))))}
            </Show>
            <Show when=move || too_old() && !dismissed.get()>
                {banner(icons::warning(), Color::Warning,
                    "For the best experience, upgrade to restic 0.17 or newer. Some retention and grouping features \
                     may not work correctly on older versions.",
                    Button::new("Dismiss").on_click(move || dismissed.set(true)))}
            </Show>
        </Column>
    }
}

/// `restic 0.17.3 compiled with …` as (0, 17).
fn restic_version(text: &str) -> Option<(u32, u32)> {
    let mut parts = text.split_once("restic ")?.1.split(['.', ' ', '-']);
    Some((parts.next()?.parse().ok()?, parts.next()?.parse().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resticss_version_is_read_from_its_first_words() {
        assert_eq!(restic_version("restic 0.17.3 compiled with go1.23 on linux/amd64"), Some((0, 17)));
        assert_eq!(restic_version("restic 1.0-dev (compiled manually)"), Some((1, 0)));
        assert_eq!(restic_version("bash: restic: command not found"), None);
        assert!((0, 16) < MIN_RESTIC && (1, 0) > MIN_RESTIC);
    }
}
