//! Pieces the pages share. Controls are the platform's own; what's here is how this app
//! arranges them.

mod activity_panel;
mod dialogs;
mod fields;
pub mod icons;
#[cfg(target_os = "macos")]
pub mod macos;
mod warnings;

pub use activity_panel::{ActivityPanel, files_done, verdict};
pub use dialogs::{confirm, dialog, dialog_buttons, pick_files, pick_folder, pick_json, save_json};
pub use fields::{
    CredentialFields, RepoPicker, RetentionInputs, TextList, add_box, append_only_option, insecure_tls_option, labeled,
    number_field, target_folder,
};
pub use warnings::{APPEND_ONLY_RETENTION, warnings_list};

use std::fmt::Debug;

use mitsuami::prelude::*;
use resty_core::types::Repository;

use crate::logic::repo::APPEND_ONLY_TITLE;

/// What identifies a row: everything it shows. A row is built once per key, so one whose data
/// changed is another row.
pub fn row_key<T: Debug>(item: &T) -> String {
    format!("{item:?}")
}

/// The items of `all` whose rows are selected.
pub fn selected_items<T: Clone + Debug>(all: Vec<T>, selected: &[String]) -> Vec<T> {
    all.into_iter().filter(|item| selected.contains(&row_key(item))).collect()
}

/// Shows `render(key)`, built again whenever `key` changes: a `Show` for more than two states.
pub fn swap<K, V>(key: impl Fn() -> K + 'static, render: impl Fn(K) -> V + 'static) -> impl View
where
    K: Clone + Eq + std::hash::Hash + 'static,
    V: View,
{
    For::new(move || vec![key()], K::clone, render)
}

/// A page that scrolls as a whole: settings, forms.
pub fn form_page(title: impl IntoValue<String>, subtitle: impl IntoValue<String>, children: impl Children) -> impl View {
    ScrollView::new().grow(1.0).basis(0).min_height(0).child(
        Column::new().padding(Spacing::Xl).gap(Spacing::Lg).child(heading(title, subtitle, ())).children(children),
    )
}

/// The line between a group's rows on macOS; elsewhere the space between them does.
pub fn row_line() -> Option<Separator> {
    cfg!(target_os = "macos").then(Separator::new)
}

/// A page around a list or table, which scrolls by itself.
pub fn list_page(
    title: impl IntoValue<String>,
    subtitle: impl IntoValue<String>,
    actions: impl Children,
    children: impl Children,
) -> impl View {
    Column::new()
        .grow(1.0)
        .basis(0)
        .min_height(0)
        .padding(Spacing::Lg)
        .gap(Spacing::Md)
        .child(heading(title, subtitle, actions))
        .children(children)
}

fn heading(title: impl IntoValue<String>, subtitle: impl IntoValue<String>, actions: impl Children) -> impl View {
    Row::new().gap(Spacing::Md).align(Align::Center).wrap().children((
        Column::new().grow(1.0).shrink(1.0).basis(240).children((
            Text::new(title).text_style(TextStyle::Title).max_lines(1),
            caption(subtitle),
        )),
        Row::new().gap(Spacing::Sm).align(Align::Center).children(actions),
    ))
}

/// Secondary text: explanations, details.
pub fn caption(text: impl IntoValue<String>) -> Text {
    Text::new(text).text_style(TextStyle::Caption).color(Color::SecondaryLabel)
}

/// One line that gives way to what's beside it, with the whole text in a tooltip.
pub fn one_line(text: String) -> Text {
    Text::new(text.clone()).max_lines(1).tooltip(text).shrink(1.0).min_width(0)
}

/// A word or two about a row, in the colour that says how it matters.
pub fn badge(text: &str, color: Color, tooltip: &str) -> Text {
    Text::new(text).text_style(TextStyle::Caption).color(color).weight(FontWeight::Semibold).max_lines(1).tooltip(tooltip).shrink(0.0)
}

/// What's particular about a repository.
pub fn repo_badges(repo: &Repository) -> Vec<Text> {
    let mut badges = Vec::new();
    if repo.read_only {
        let why = "Every restic call uses --no-lock; writing operations are disabled.";
        badges.push(badge("Read-only", Color::Warning, why));
    }
    if repo.append_only {
        badges.push(badge("Append-only", Color::Accent, APPEND_ONLY_TITLE));
    }
    if repo.insecure_tls {
        let why = "TLS certificate verification is turned off for this repository (--insecure-tls).";
        badges.push(badge("Insecure TLS", Color::Error, why));
    }
    if repo.defer_prune && !repo.read_only {
        let why = "Retention only forgets snapshots; run Prune… to reclaim storage.";
        badges.push(badge("Prune deferred", Color::SecondaryLabel, why));
    }
    badges
}

/// Text in `color` while there's any.
pub fn message(color: Color, text: impl Fn() -> String + Clone + 'static) -> impl View {
    let shown = text.clone();
    Show::new(move || !shown().is_empty(), move || Text::new(text.clone()).color(color).selectable(true))
}

/// An error, while there is one.
pub fn error_text(error: Signal<String>) -> impl View {
    message(Color::Error, move || error.get())
}

/// A message with an icon, across a page.
pub fn banner(icon: &'static str, color: Color, text: impl IntoValue<String>, action: impl Children) -> impl View {
    Row::new().gap(Spacing::Sm).align(Align::Center).padding_x(Spacing::Lg).padding_y(Spacing::Sm).children((
        Icon::new(icon).color(color),
        Text::new(text).grow(1.0).shrink(1.0).basis(0),
        Row::new().gap(Spacing::Sm).children(action),
    ))
}

/// What a page shows in place of an empty list.
pub fn empty_state(title: impl IntoValue<String>, description: impl IntoValue<String>, action: impl Children) -> impl View {
    Column::new().grow(1.0).justify(Justify::Center).align(Align::Center).gap(Spacing::Sm).padding(Spacing::Xl).children((
        Text::new(title).text_style(TextStyle::Headline).text_align(TextAlign::Center),
        caption(description).text_align(TextAlign::Center),
        Row::new().padding_top(Spacing::Sm).children(action),
    ))
}

/// A spinner as small as a line of text, which only AppKit's isn't already.
pub fn spinner(label: impl IntoValue<String>) -> Spinner {
    let spinner = Spinner::new(label);
    #[cfg(target_os = "macos")]
    let spinner = spinner.native(macos::small_spinner());
    spinner
}

/// A setting's switch.
pub fn setting_switch(name: &str) -> Switch {
    let switch = Switch::new(name);
    #[cfg(target_os = "macos")]
    let switch = switch.native(macos::small_switch());
    switch
}

/// A spinner and what it's waiting for.
pub fn waiting(text: impl IntoValue<String>) -> impl View {
    let text = text.into_value();
    Row::new().gap(Spacing::Sm).align(Align::Center).children((spinner(text.clone()), caption(text)))
}

/// An icon and a line that says how something went.
pub fn outcome(ok: bool, text: impl IntoValue<String>) -> impl View {
    let (icon, color) = if ok { (icons::ok(), Color::Success) } else { (icons::error(), Color::Error) };
    Row::new().gap(Spacing::Sm).align(Align::Center).children((
        Icon::new(icon).color(color),
        Text::new(text).text_style(TextStyle::Headline).grow(1.0).shrink(1.0).basis(0),
    ))
}

/// A label and its value on a line, for summaries.
pub fn detail(label: &str, value: impl IntoValue<String>) -> impl View {
    Row::new().gap(Spacing::Md).children((
        caption(label).width(120).shrink(0.0),
        Text::new(value).grow(1.0).shrink(1.0).basis(0).selectable(true),
    ))
}

/// A button that shows only its icon, saying its name when hovered.
pub fn icon_button(icon: &'static str, name: &str) -> Button {
    Button::new(name).icon(icon).icon_only(true).button_style(ButtonStyle::Borderless).tooltip(name)
}

/// A row's menu, on a button at its end: the same commands as its context menu.
pub fn more_button(name: &str) -> MenuButton {
    MenuButton::new(format!("Actions for {name}"))
        .icon(icons::more())
        .icon_only(true)
        .button_style(ButtonStyle::Borderless)
}

/// The buttons that end a list's row. AppKit's have no room of their own around their icons.
pub fn row_buttons(buttons: impl Children) -> impl View {
    let row = Row::new().align(Align::Center).children(buttons);
    if cfg!(target_os = "macos") { row.gap(Spacing::Md) } else { row }
}

/// Starts a command, showing its error in `error` if it fails.
pub fn attempt(error: Signal<String>, command: impl Future<Output = Result<(), String>> + 'static) {
    error.set(String::new());
    spawn_local(async move {
        if let Err(e) = command.await {
            error.set(e);
        }
    });
}
