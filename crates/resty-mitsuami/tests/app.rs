//! The app as its user has it, over the real core and a real restic, in a folder of its own.
//! Headless by default; `MITSUAMI_NATIVE=1` runs the same tests on the platform's controls.
//! Without restic installed, the tests that need it pass without running.
//!
//! Nothing here turns on the tray, launching at login or unlocking by itself: those reach the
//! user's own login entries and keychain.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use mitsuami::prelude::*;
use mitsuami_test::prelude::*;
use resty_core::Core;
use resty_core::host::AppDirs;
use resty_mitsuami::app::{self, Shell};
use resty_mitsuami::host::NativeHost;
use resty_mitsuami::state::{backend::Backend, prefs::Prefs};

const PASSWORD: &str = "correct horse";

/// A folder with the app's data in it, gone with the test.
struct Home(PathBuf);

impl Home {
    fn new(test: &str) -> Home {
        let dir = std::env::temp_dir().join(format!("resty-native-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // SAFETY: tests run one at a time on this thread, before the core starts any restic.
        unsafe { std::env::set_var("RESTIC_CACHE_DIR", dir.join("restic-cache")) };
        Home(dir)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    fn text(&self, name: &str) -> String {
        self.path(name).display().to_string()
    }

    fn dirs(&self) -> AppDirs {
        let dir = |name: &str| Some(self.path(name));
        AppDirs { home: dir("home"), data: dir("data"), local_data: dir("data"), cache: dir("cache") }
    }

    /// Opens the app on this folder, and gives its core.
    fn open(&self, app: &TestApp) -> Core {
        let (host, events) = NativeHost::new();
        let core = Core::open(host, self.dirs()).unwrap();
        core.spawn_background();
        let backend = Backend::new(core.clone());
        app.provide(backend.clone());
        app.provide(Owner::new_root().with(|| Prefs::load(None)));
        app.mount(move || {
            app::start(&backend, events);
            Shell::new()
        });
        core
    }

    /// Files to back up.
    fn write_documents(&self) {
        std::fs::create_dir_all(self.path("documents/letters")).unwrap();
        std::fs::write(self.path("documents/report.txt"), "quarterly").unwrap();
        std::fs::write(self.path("documents/letters/ann.txt"), "dear ann").unwrap();
        std::fs::write(self.path("documents/debug.log"), "noise").unwrap();
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn has_restic() -> bool {
    let found = Command::new("restic").arg("version").stdout(Stdio::null()).status().is_ok_and(|s| s.success());
    if !found {
        eprintln!("restic isn't installed; skipping");
    }
    found
}

fn button(name: &str) -> Query {
    by_role(Role::Button, name)
}

async fn click(app: &TestApp, name: &str) {
    app.expect(button(name)).to_be_enabled().await;
    app.get(button(name)).click().await;
}

/// Lets background work land. The app's own tasks never end (it listens to the core for as long
/// as it runs), so they can't be waited out.
async fn pause(app: &TestApp) {
    std::thread::sleep(Duration::from_millis(100));
    app.settle().await;
}

/// Waits for what the core or restic takes a while to do.
async fn wait_for(app: &TestApp, query: Query) {
    for _ in 0..100 {
        app.settle().await;
        if app.get(query.clone()).exists() {
            return;
        }
        pause(app).await;
    }
    let seen: Vec<String> = app.a11y_tree().walk().into_iter().filter_map(|n| n.name.clone()).collect();
    panic!("never saw {query}, only {seen:#?}");
}

async fn set_up(app: &TestApp) {
    wait_for(app, by_text("Set Up Resty Desktop")).await;
    app.get_by_label("Master Password").fill(PASSWORD).await;
    app.get_by_label("Confirm Password").fill(PASSWORD).await;
    click(app, "Create & Unlock").await;
    wait_for(app, by_text("No repositories yet")).await;
}

/// Goes to one of the sidebar's pages.
async fn go(app: &TestApp, section: &str) {
    app.get_by_role(Role::ListItem, section).select().await;
}

async fn create_repository(app: &TestApp, home: &Home, name: &str) {
    click(app, "New Repository…").await;
    app.get_by_label("Name").fill(name).await;
    app.get_by_label("Folder path").fill(&home.text(name)).await;
    app.get_by_label("Repository password").fill("repo secret").await;
    click(app, "Create").await;
    wait_for(app, by_label(format!("Actions for {name}"))).await;
}

fn files_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> =
        std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

#[mitsuami_test::test]
async fn the_master_password_is_set_checked_and_asked_for_again(app: TestApp) {
    let home = Home::new("auth");
    let core = home.open(&app);
    wait_for(&app, by_text("Set Up Resty Desktop")).await;

    app.get_by_label("Master Password").fill("short").await;
    click(&app, "Create & Unlock").await;
    app.expect(by_text("Master password must be at least 8 characters.")).to_exist().await;
    app.get_by_label("Master Password").fill(PASSWORD).await;
    app.get_by_label("Confirm Password").fill("something else").await;
    click(&app, "Create & Unlock").await;
    app.expect(by_text("Passwords do not match.")).to_exist().await;
    app.get_by_label("Confirm Password").fill(PASSWORD).await;
    click(&app, "Create & Unlock").await;
    wait_for(&app, by_text("No repositories yet")).await;
    assert!(!core.is_locked());

    click(&app, "Lock Now").await;
    wait_for(&app, by_text("Welcome Back")).await;
    assert!(core.is_locked());
    app.get_by_label("Master Password").fill("wrong password").await;
    click(&app, "Unlock").await;
    pause(&app).await;
    assert!(core.is_locked());
    app.get_by_label("Master Password").fill(PASSWORD).await;
    click(&app, "Unlock").await;
    wait_for(&app, by_text("No repositories yet")).await;
}

#[mitsuami_test::test]
async fn a_repository_needs_its_fields_and_a_full_path(app: TestApp) {
    let home = Home::new("fields");
    home.open(&app);
    set_up(&app).await;
    click(&app, "Open Existing…").await;
    click(&app, "Open").await;
    app.expect(by_text("Missing required fields: Name, Folder, Repository password.")).to_exist().await;
    app.get_by_label("Name").fill("Home").await;
    app.get_by_label("Repository password").fill("x").await;
    app.get_by_label("Folder path").fill("~/backups").await;
    click(&app, "Open").await;
    let example = if cfg!(windows) { "C:\\Backups\\repo" } else { "/path/to/repo" };
    app.expect(by_text(format!("Enter a full path, such as {example}"))).to_exist().await;

    // A server has a login in place of a list of variables, and an insecure option.
    app.get_by_label("Repository Location").select_option("Remote URL").await;
    app.get_by_label("Repository URL").fill("rest:https://ann:pa/ss@nas/").await;
    app.expect(by_label("Server username")).to_exist().await;
    app.expect(by_label("Append-only server (rest-server --append-only)")).to_exist().await;
    app.expect(by_label("Skip TLS certificate verification (--insecure-tls)")).to_exist().await;
    app.get_by_label("Repository URL").fill("s3:s3.amazonaws.com/bucket").await;
    app.expect(by_label("Server username")).not_to_exist().await;
    app.expect(by_text("AWS_ACCESS_KEY_ID, AWS_SECRET_ACCESS_KEY")).to_exist().await;
}

#[mitsuami_test::test]
async fn a_backup_is_made_browsed_and_restored(app: TestApp) {
    if !has_restic() {
        return;
    }
    let home = Home::new("backup");
    let core = home.open(&app);
    home.write_documents();
    set_up(&app).await;
    create_repository(&app, &home, "Archive").await;

    // A plan for the documents, without their logs, that keeps one snapshot.
    go(&app, "Backup Plans").await;
    wait_for(&app, by_text("No backup plans")).await;
    click(&app, "New Plan…").await;
    wait_for(&app, by_label("Plan Name")).await;
    click(&app, "Create Plan").await;
    app.expect(by_text("Plan name is required.")).to_exist().await;
    app.get_by_label("Plan Name").fill("Documents").await;
    click(&app, "Add Folders…").await;
    app.services().take_open_file().expect("a folder dialog").respond(Some(vec![home.path("documents")]));
    pause(&app).await;
    app.get_by_label("Exclude pattern").fill("*.log").await;
    click(&app, "Add exclude pattern").await;
    app.get_by_label("Keep last").fill("0").await;
    click(&app, "Create Plan").await;
    app.expect(by_text("Retention counts must be whole numbers of at least 1 — leave a field blank to disable it."))
        .to_exist()
        .await;
    app.get_by_label("Keep last").fill("1").await;
    click(&app, "Create Plan").await;
    wait_for(&app, by_text("Last run: Never")).await;
    let plan = core.list_backup_plans().unwrap().remove(0);
    assert_eq!(plan.paths, [home.text("documents")]);
    assert!(plan.excludes.contains(&"*.log".to_owned()));
    assert!(plan.excludes.contains(&home.text("data")), "the app's own folders are excluded: {:?}", plan.excludes);
    assert_eq!(plan.retention.unwrap().keep_last, Some(1));

    // Twice, so retention has one to forget.
    for _ in 0..2 {
        click(&app, "Run backup now").await;
        click(&app, "Start Backup").await;
        wait_for(&app, by_text("Backup completed successfully")).await;
        click(&app, "Close").await;
    }

    go(&app, "Repositories").await;
    wait_for(&app, by_label("Actions for Archive")).await;
    app.get_by_label("Actions for Archive").choose_menu_item(&["Open Snapshots"]).await;
    let snapshots = core.list_repos().unwrap().remove(0).id;
    let snapshots = resty_core::rt::handle().block_on(core.list_snapshots(snapshots)).unwrap();
    assert_eq!(snapshots.len(), 1, "retention kept the last");
    let short_id = snapshots[0].short_id.clone();
    wait_for(&app, by_role(Role::Cell, &short_id)).await;

    // Down to the file, and out of the snapshot.
    app.get_by_role(Role::Cell, &short_id).click().await;
    let parts = home.text("documents");
    for folder in parts.split(['/', '\\']).map(|p| p.trim_end_matches(':')).filter(|p| !p.is_empty()) {
        wait_for(&app, by_role(Role::Cell, folder)).await;
        app.get_by_role(Role::Cell, folder).click().await;
    }
    wait_for(&app, by_role(Role::Cell, "report.txt")).await;
    app.expect(by_role(Role::Cell, "letters")).to_exist().await;
    app.expect(by_role(Role::Cell, "debug.log")).not_to_exist().await;
    app.get_by_role(Role::Cell, "report.txt").choose_menu_item(&["Restore…"]).await;
    app.get_by_label("Target folder").fill(&home.text("restored")).await;
    click(&app, "Restore").await;
    wait_for(&app, by_text("Restore complete")).await;
    assert_eq!(files_in(&home.path("restored")), ["report.txt"]);
    assert_eq!(std::fs::read_to_string(home.path("restored/report.txt")).unwrap(), "quarterly");
}

#[mitsuami_test::test]
async fn files_are_found_once_indexed(app: TestApp) {
    if !has_restic() {
        return;
    }
    let home = Home::new("search");
    let core = home.open(&app);
    home.write_documents();
    set_up(&app).await;
    create_repository(&app, &home, "Archive").await;
    let repo = core.list_repos().unwrap().remove(0);
    restic_backup(&repo.path, &home.path("documents"));
    resty_core::rt::handle().block_on(core.refresh_snapshots(repo.id)).unwrap();

    app.get_by_label("Actions for Archive").choose_menu_item(&["Search Files…"]).await;
    wait_for(&app, by_text("No snapshots indexed yet")).await;
    click(&app, "Index All Snapshots").await;
    wait_for(&app, by_text("Indexing complete")).await;
    app.expect(by_text("Indexed 1 of 1 snapshot.")).to_exist().await;
    click(&app, "Close").await;
    wait_for(&app, by_label("Search files")).await;
    app.get_by_label("Search files").fill("ann").await;
    app.get_by_label("Search files").press(Key::Enter).await;
    wait_for(&app, by_text("ann.txt")).await;
    app.expect(by_text("report.txt")).not_to_exist().await;
    app.get_by_text("ann.txt").choose_menu_item(&["Show in Snapshot"]).await;
    wait_for(&app, by_role(Role::Cell, "ann.txt")).await;
    // Back to the same search.
    click(&app, "Back").await;
    wait_for(&app, by_text("ann.txt")).await;
    app.expect(by_label("Search files")).to_have_value("ann").await;
}

/// A backup made by restic itself, as another computer's would be.
fn restic_backup(repo: &str, source: &Path) {
    let status = Command::new("restic")
        .args(["-r", repo, "backup"])
        .arg(source)
        .env("RESTIC_PASSWORD", "repo secret")
        .stdout(Stdio::null())
        .status()
        .unwrap();
    assert!(status.success());
}

#[mitsuami_test::test]
async fn schedules_are_written_and_switched_off(app: TestApp) {
    if !has_restic() {
        return;
    }
    let home = Home::new("schedule");
    let core = home.open(&app);
    set_up(&app).await;
    create_repository(&app, &home, "Archive").await;
    let mut plan: resty_core::types::BackupPlan = serde_json::from_value(serde_json::json!({
        "id": "plan", "name": "Documents", "repoId": core.list_repos().unwrap()[0].id, "paths": ["/x"], "tags": [], "excludes": []
    }))
    .unwrap();
    plan.tags.push("daily".into());
    core.save_backup_plan(plan).unwrap();

    go(&app, "Schedules").await;
    wait_for(&app, by_text("No schedules")).await;
    click(&app, "New Schedule…").await;
    wait_for(&app, by_label("Schedule Name")).await;
    app.get_by_label("Schedule Name").fill("Nightly").await;
    app.get_by_role(Role::Checkbox, "Documents").check().await;
    app.get_by_label("Frequency").select_option("Weekly").await;
    app.get_by_label("Day of Week").select_option("Friday").await;
    app.expect(by_text("cron: 00 02 * * 5")).to_exist().await;
    // Written by hand, it starts from what was picked.
    app.get_by_role(Role::Checkbox, "Write a cron expression").check().await;
    app.expect(by_label("Cron expression")).to_have_value("00 02 * * 5").await;
    app.get_by_label("Cron expression").fill("*/20 3 * * *").await;
    click(&app, "Create Schedule").await;
    wait_for(&app, by_role(Role::Switch, "Nightly enabled")).await;
    let saved = core.list_schedules().unwrap().remove(0);
    assert_eq!((saved.cron_expr.as_str(), saved.plan_ids.len(), saved.enabled), ("*/20 3 * * *", 1, true));
    assert!(saved.next_run_at.is_some());

    app.get_by_role(Role::Switch, "Nightly enabled").uncheck().await;
    pause(&app).await;
    assert!(!core.list_schedules().unwrap()[0].enabled);

    app.get_by_label("Actions for Nightly").choose_menu_item(&["Delete…"]).await;
    app.services().take_alert().expect("it asks first").respond(1);
    pause(&app).await;
    assert_eq!(core.list_schedules().unwrap().len(), 1, "cancelled");
    app.get_by_label("Actions for Nightly").choose_menu_item(&["Delete…"]).await;
    app.services().take_alert().expect("it asks first").respond(0);
    wait_for(&app, by_text("No schedules")).await;
}

#[mitsuami_test::test]
async fn every_page_opens(app: TestApp) {
    let home = Home::new("pages");
    home.open(&app);
    set_up(&app).await;
    for (section, words) in [
        ("Backup Plans", "No backup plans"),
        ("Schedules", "No schedules"),
        ("Logs", "No backup history"),
        ("Settings", "Save Settings"),
        ("About", "GitHub repository"),
        ("Repositories", "No repositories yet"),
    ] {
        go(&app, section).await;
        wait_for(&app, by_text(words)).await;
    }
    app.get_by_label("Activity: No background activity").click().await;
    app.expect(by_text("Nothing running in the background right now.")).to_exist().await;
}

#[mitsuami_test::test]
async fn sections_fill_the_width_of_their_page(app: TestApp) {
    let home = Home::new("sections");
    home.open(&app);
    set_up(&app).await;
    app.resize(1400.0, 800.0).await;
    for (page, sections) in [
        ("Settings", ["Notifications", "Master Password", "Application Cache"]),
        ("About", ["The project", "Source code", "Maintainer"]),
    ] {
        go(&app, page).await;
        for section in sections {
            wait_for(&app, by_role(Role::Group, section)).await;
            let area = app.get(Query::Role(Role::ScrollArea, None)).frame();
            let frame = app.get_by_role(Role::Group, section).frame();
            let (left, right) = (frame.x() - area.x(), area.max_x() - frame.max_x());
            assert!((left - right).abs() < 1.0, "{page}, {section}: {frame:?} in {area:?}");
        }
    }
}

/// The content height of the window `query` is in, and where what it finds ends.
fn window_height_and_end(app: &TestApp, query: Query) -> (f32, f32) {
    let found = app.get(query);
    let window = app.ui().window_of(found.id()).expect("in a window");
    (app.ui().window_size(window).expect("sized").height, found.frame().max_y())
}

/// On AppKit a dialog kept the height its window was made with (mitsuami 2.6).
#[mitsuami_test::test]
async fn a_dialog_is_as_tall_as_its_content(app: TestApp) {
    let home = Home::new("dialog-height");
    home.open(&app);
    set_up(&app).await;
    click(&app, "New Repository…").await;
    pause(&app).await;
    let (local, end) = window_height_and_end(&app, button("Create"));
    assert!((0.0..40.0).contains(&(local - end)), "{local} tall, its buttons end at {end}");
    // A URL has more fields.
    app.get_by_label("Repository Location").select_option("Remote URL").await;
    app.get_by_label("Repository URL").fill("rest:https://nas/").await;
    pause(&app).await;
    let (remote, end) = window_height_and_end(&app, button("Create"));
    assert!((0.0..40.0).contains(&(remote - end)), "{remote} tall, its buttons end at {end}");
    assert!(remote > local, "{remote} after {local}");
}

/// A sheet has no title bar, so a dialog's title is in its content there.
#[cfg(target_os = "macos")]
#[mitsuami_test::test]
async fn a_dialog_shows_its_title_on_macos(app: TestApp) {
    let home = Home::new("dialog-title");
    home.open(&app);
    set_up(&app).await;
    click(&app, "New Repository…").await;
    app.expect(by_text("Create New Repository")).to_exist().await;
}

mitsuami_test::main!();
