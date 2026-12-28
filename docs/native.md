# Two frontends, one core

Read this before: touching `crates/`, adding a command, or changing what a page does.

| | |
|---|---|
| `crates/resty-core` | Everything that isn't a window: SQLite, restic calls, encryption, the backup lane, schedules, cache sweeps. No Tauri. |
| `src-tauri` + `src/` | The Tauri app. `ipc.rs` exposes the core's commands to the web view, one line each; `lib.rs` has the menu, tray, window and plugins. |
| `crates/resty-mitsuami` | The native app, on [mitsuami](https://mitsuami.roboport.com.br): GTK 4 or Kirigami on Linux, AppKit, WinUI 3. |

## The core

- **`Core::open(host, dirs)`** opens the database and manages all shared state. `spawn_background()`
  starts the lane and the sweeps; `shut_down()` records waiting backups as cancelled.
- **`api.rs`** has every command as a method on `Core`: the Rust twin of `src/lib/invoke.ts`.
- **`Host`** is what a frontend provides: `emit` (the same event names and payloads the web frontend
  listens for), `notify`, `version`, and the login entry.
- **`host::AppHandle`/`State`** mirror the Tauri types the command code was written against, so that
  code moved with few changes, and upstream changes to it still merge (git follows the renames).
- **`rt`** is the one tokio runtime. The Tauri app points `tauri::async_runtime` at it.
- **`types.rs`** is the public surface. `commands` is private.

## Adding a command

1. The function in `crates/resty-core/src/commands/*.rs`, taking `State<'_, …>`.
2. A method in `crates/resty-core/src/api.rs`; any new type in `types.rs`.
3. For the web app: a wrapper in `src-tauri/src/ipc.rs`, its name in `generate_handler!`
   (`lib.rs`), and a typed wrapper in `src/lib/invoke.ts`.
4. The native app calls the method: `run(|c| async move { c.thing().await })`, or `call(|c| c.thing())`
   for a synchronous one. Both keep it off the UI thread.

## Rules that keep the two in step

- **One database, one process.** Both apps use the same data folder, login entry and keychain entry.
  `Core::open` takes `app.lock` there and fails with `ALREADY_RUNNING` if the other has it: two
  schedulers would run every backup, and its retention, twice. Don't remove it.
- **`src-tauri` and `resty-mitsuami` can't share a Cargo workspace.** WebKitGTK's gtk-rs (0.18) and
  GTK 4's (0.22) both declare `links = "glib-2.0"`. The core belongs to `src-tauri`'s workspace.
- **Pure frontend logic exists twice**: `src/lib/*.ts`, and `crates/resty-mitsuami/src/logic/` with
  its tests ported. Sharing it would mean WebAssembly in the web build. Change a rule in both.
  Which backend a path is, TLS conflicts and what counts as a retention rule come from the core.

## Where the native app differs, on purpose

- Lists and tables are the platform's: rows are selected natively (so there's no "Select Multiple"
  mode), double-click or Enter opens, headers sort, and nothing is paginated.
- Dialogs are modal windows; simple confirmations are the platform's alerts.
- On macOS the sidebar gets a minimum width and spinners and Settings' switches are the small ones
  (`ui/macos.rs`), a list row's buttons have space between them, a dialog shows its title in its content,
  as sheets have no title bar, and lines separate the switches in a group, as in System Settings.
- It follows the desktop's light or dark appearance; there is no theme setting.
- Activity is a pane opened from the toolbar.
- `logic/activity.rs` has one reducer for every kind of operation, where `activity.tsx` has one each.
- A new repository password is saved as typed. The web edit dialog trims it.

## Running and testing

```bash
npm run native         # run it (Rust 1.95+, GTK 4.10+, libadwaita 1.4+)
npm run test:native    # unit tests and the end-to-end tests, headless
cd crates/resty-mitsuami && MITSUAMI_NATIVE=1 cargo test --test app      # the same on real widgets
cargo run --no-default-features --features kde                           # Kirigami
```

`tests/app.rs` drives the real UI over the real core and a real restic. It must never turn on the
tray, launching at login or automatic unlocking: those reach the user's own login entry and keychain.

CI lints and tests it headless on Ubuntu 24.04 (`tests/ci/run-native-tests.sh`); 22.04, where
the other tests run, has GTK 4.6.

## Packaging

`release.yml` ships the native app, built by `crates/resty-mitsuami/packaging/`:

| | |
|---|---|
| `linux.sh` | `.deb` and `.rpm` (nfpm) and an AppImage (linuxdeploy), for x86_64 and arm64. Built on Ubuntu 24.04, so they need glibc 2.39: Ubuntu 22.04 and Debian 12 are too old. |
| `macos.sh` | The app bundle in a `.dmg`, Apple silicon. Signed and notarized with the `MACOS_*` repository secrets, or ad hoc without them. |
| `windows.nsi` | One installer with both apps, for the current user. |

- **The Windows installer picks the app.** On Windows 11 24H2 or later it installs the Windows App Runtime,
  then runs the native app with `--check-winui`. If that answers yes it installs the native app, otherwise
  the Tauri one (and WebView2 where that's missing). The app makes the same check as it starts, and its
  error says to run the installer again, which then installs the Tauri app. Keep the two the same check.
- **Win32 isn't used** instead of the Tauri app: mitsuami 2.7's `win32` backend has no tray, no
  notifications, no single instance, and no `ToggleButton`, `SearchInput` or `RadioGroup`.
- **Packages keep the Tauri packages' identity**: package name, executable (`resty-desktop`), bundle id,
  Windows folder and registry keys. So an update replaces the old app, and its login entry still works.
  The exception is the old `.msi`, which installed for the whole PC: it has to be uninstalled by hand.
