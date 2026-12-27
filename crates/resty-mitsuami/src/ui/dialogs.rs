//! Dialogs: the app's own windows, and the platform's.

use std::path::PathBuf;

use mitsuami::prelude::*;

const MACOS: bool = cfg!(target_os = "macos");

/// A modal window on this one, shown while `subject` holds something: what it's about. While
/// `busy` says so, it can't be dismissed. Its content is built when it opens.
pub fn dialog<T: Clone + 'static, V: Children>(
    title: impl Fn(&T) -> String + 'static,
    subject: Signal<Option<T>>,
    busy: impl Fn() -> bool + 'static,
    content: impl Fn(T) -> V + 'static,
) -> impl View {
    // Kept while the window goes, so its title doesn't change on the way out.
    let title = {
        let last = signal(String::new());
        effect(move || {
            if let Some(text) = subject.with(|s| s.as_ref().map(&title)) {
                last.set(text);
            }
        });
        last
    };
    Window::new(title)
        .size(WindowSize::FollowHeight(520.0))
        .modal(Modality::Window)
        .resizable(false)
        .open(move || subject.with(Option::is_some))
        .on_close_request(move || {
            if !busy() {
                subject.set(None);
            }
        })
        .content(move || {
            let content = subject.get_untracked().map(&content);
            // A dialog is a sheet there, which has no title bar to show the title in.
            let heading = MACOS.then(|| Text::new(title).text_style(TextStyle::Headline));
            Column::new()
                .padding(if MACOS { Spacing::Xl } else { Spacing::Lg })
                .gap(Spacing::Md)
                .children((heading, content.map(Slot::new).unwrap_or_default()))
        })
}

/// The row of buttons that ends a dialog.
pub fn dialog_buttons(buttons: impl Children) -> impl View {
    Row::new().justify(Justify::End).align(Align::Center).gap(Spacing::Sm).padding_top(Spacing::Sm).children(buttons)
}

/// Asks before something that can't be taken back; `action` names it on the button.
pub async fn confirm(title: String, message: &str, action: &str) -> bool {
    let asked = Alert::new(title)
        .message(message)
        .destructive_button(action)
        .button("Cancel")
        .style(AlertStyle::Warning);
    alert(asked).await == 0
}

fn text(path: PathBuf) -> String {
    path.to_string_lossy().into_owned()
}

/// A folder the user picks, starting in `from` if it's there.
pub async fn pick_folder(from: String) -> Option<String> {
    let mut request = OpenFile::new().directories();
    if !from.is_empty() {
        request = request.start_folder(from);
    }
    open_file(request).await?.pop().map(text)
}

/// Files, or folders, the user picks: one or more.
pub async fn pick_files(folders: bool) -> Vec<String> {
    let request = OpenFile::new().multiple();
    let request = if folders { request.directories() } else { request };
    open_file(request).await.unwrap_or_default().into_iter().map(text).collect()
}

pub async fn pick_json(kind: &str) -> Option<String> {
    open_file(OpenFile::new().filter(FileFilter::new(kind, ["json"]))).await?.pop().map(text)
}

pub async fn save_json(kind: &str, name: &str) -> Option<String> {
    save_file(SaveFile::new().name(name).filter(FileFilter::new(kind, ["json"]))).await.map(text)
}
