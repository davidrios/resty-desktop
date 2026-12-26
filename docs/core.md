# The core and the Tauri shell

Read this before: touching `crates/resty-core`, adding a command, or changing `src-tauri`.

| | |
|---|---|
| `crates/resty-core` | Everything that isn't a window: SQLite, restic calls, encryption, the backup lane, schedules, cache sweeps. No Tauri. |
| `src-tauri` + `src/` | The Tauri app. `ipc.rs` exposes the core's commands to the web view, one line each; `lib.rs` has the menu, tray, window and plugins. |

## The core

- **`Core::open(host, dirs)`** opens the database and manages all shared state. `spawn_background()`
  starts the lane and the sweeps; `shut_down()` records waiting backups as cancelled.
- **`api.rs`** has every command as a method on `Core`: the Rust twin of `src/lib/invoke.ts`.
- **`Host`** is what the app provides: `emit` (events for the web view), `notify`, `version`, and the
  login entry.
- **`host::AppHandle`/`State`** mirror the Tauri types the command code was written against, so that
  code moved with few changes and `git log --follow` still works on it.
- **`rt`** is the one tokio runtime. The Tauri app points `tauri::async_runtime` at it.
- **`types.rs`** is the public surface. `commands` is private.

## Adding a command

1. The function in `crates/resty-core/src/commands/*.rs`, taking `State<'_, …>`.
2. A method in `crates/resty-core/src/api.rs`; any new type in `types.rs`.
3. A wrapper in `src-tauri/src/ipc.rs`, its name in `generate_handler!` (`lib.rs`), and a typed
   wrapper in `src/lib/invoke.ts`.
4. Consume it from a page.

The core is in `src-tauri`'s Cargo workspace, so there is one `Cargo.lock` and one `target/`.
