//! What this app remembers about itself, in a small file beside the database: where its window
//! was, and whether the browser shows hidden files. The Tauri app keeps its own elsewhere.

use std::path::PathBuf;
use std::time::Duration;

use mitsuami::prelude::*;
use serde::{Deserialize, Serialize};

const FILE: &str = "native-window.json";

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    /// Width and height, in points.
    size: Option<(f32, f32)>,
    /// Where the platform says: an x and y only it understands.
    position: Option<(f32, f32)>,
    maximized: bool,
    show_hidden_files: bool,
}

#[derive(Clone, Copy)]
pub struct Prefs {
    pub frame: Signal<Option<WindowFrame>>,
    pub maximized: Signal<bool>,
    pub show_hidden_files: Signal<bool>,
}

impl Prefs {
    /// Reads the file in `folder` and keeps it up to date. With no folder, nothing is kept.
    pub fn load(folder: Option<PathBuf>) -> Prefs {
        let path = folder.map(|folder| folder.join(FILE));
        let saved: Saved = path
            .as_ref()
            .and_then(|path| std::fs::read(path).ok())
            .and_then(|json| serde_json::from_slice(&json).ok())
            .unwrap_or_default();
        let frame = saved.size.map(|(width, height)| WindowFrame {
            size: Size::new(width, height),
            position: saved.position.map(|(x, y)| Point::new(x, y)),
        });
        let prefs = Prefs {
            frame: signal(frame),
            maximized: signal(saved.maximized),
            show_hidden_files: signal(saved.show_hidden_files),
        };
        if let Some(path) = path {
            prefs.keep(path);
        }
        prefs
    }

    fn keep(self, path: PathBuf) {
        let now = move || {
            let frame = self.frame.get();
            Saved {
                size: frame.map(|f| (f.size.width, f.size.height)),
                position: frame.and_then(|f| f.position).map(|p| (p.x, p.y)),
                maximized: self.maximized.get(),
                show_hidden_files: self.show_hidden_files.get(),
            }
        };
        let waiting = signal(None::<TaskHandle>);
        watch(now, move |saved: &Saved, _| {
            // A window being dragged changes many times a second.
            if let Some(waiting) = waiting.get_untracked() {
                waiting.cancel();
            }
            let (path, saved) = (path.clone(), saved.clone());
            waiting.set(Some(spawn_local(async move {
                sleep(Duration::from_millis(500)).await;
                let json = serde_json::to_vec(&saved).expect("plain data");
                // Best effort: forgetting where the window was isn't worth a message.
                let _ = spawn_blocking(move || std::fs::write(path, json)).await;
            })));
        });
    }
}
