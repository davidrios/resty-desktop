//! Resty Desktop's native frontend, on [mitsuami](https://mitsuami.roboport.com.br): the
//! platform's own controls over `resty-core`, the backend it shares with the Tauri app.
//!
//! - `logic`: what pages compute, without widgets; ported from `src/lib`.
//! - `state`: the core's calls and events, the session, navigation, running tasks.
//! - `ui`: pieces pages share. `pages`: a module per page.
//!
//! See docs/native.md.

pub mod app;
pub mod host;
mod logic;
mod pages;
pub mod state;
mod ui;

pub use app::run;
