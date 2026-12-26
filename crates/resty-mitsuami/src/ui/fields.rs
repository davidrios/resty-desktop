//! Parts of forms used in more than one.

use mitsuami::prelude::*;
use resty_core::types::{BackendKind, Repository, detect_kind, insecure_tls_conflict, supports_append_only, supports_insecure_tls};

use super::{caption, dialogs::pick_folder, icon_button, icons, message};
use crate::logic::plan::RetentionFields;
use crate::logic::repo::{
    Credentials, REST_PASSWORD, REST_USERNAME, common_credential_keys, credential, has_broken_rest_login,
    has_inline_rest_login, is_rest_login_key, set_credential,
};

/// A control under its label.
pub fn labeled(label: impl Into<String>, control: impl Children) -> impl View {
    Column::new().gap(Spacing::Xs).child(Text::new(label.into())).children(control)
}

/// A short number typed as text (blank means something), between its label and unit.
pub fn number_field(label: &str, unit: &str, value: Signal<String>, placeholder: &str) -> impl View {
    Row::new().gap(Spacing::Sm).align(Align::Center).children((
        Text::new(label).width(120),
        TextInput::new().a11y_label(label).placeholder(placeholder).bind(value).width(96),
        caption(unit),
    ))
}

/// The five retention counts.
#[component]
pub fn RetentionInputs(value: Signal<RetentionFields>) -> impl View {
    let rows = RetentionFields::ROWS.into_iter().enumerate().map(|(i, (label, unit))| {
        Row::new().gap(Spacing::Sm).align(Align::Center).children((
            Text::new(label).width(120),
            TextInput::new()
                .a11y_label(label)
                .placeholder("—")
                .value(move || value.with(|v| v.0[i].clone()))
                .on_input(move |text| value.update(|v| v.0[i] = text))
                .width(96),
            caption(unit),
        ))
    });
    Column::new().gap(Spacing::Sm).children(rows.collect::<Vec<_>>())
}

/// A list of texts, each with a button to remove it: paths, patterns, tags.
#[component]
pub fn TextList(items: Signal<Vec<String>>, #[prop(into)] empty: String) -> impl View {
    view! {
        <Column gap=Spacing::Xs>
            <For each=items key=|item: &String| item.clone() let:item>
                {text_row(item, items)}
            </For>
            {message(Color::SecondaryLabel, move || {
                if items.with(Vec::is_empty) { empty.clone() } else { String::new() }
            })}
        </Column>
    }
}

fn text_row(item: String, items: Signal<Vec<String>>) -> impl View {
    let remove = item.clone();
    Row::new().gap(Spacing::Sm).align(Align::Center).children((
        Text::new(item.clone()).text_style(TextStyle::Monospace).max_lines(1).truncation(Truncation::Middle).tooltip(item.clone()).grow(1.0).shrink(1.0).basis(0),
        icon_button(icons::remove(), &format!("Remove {item}")).on_click(move || items.update(|items| items.retain(|i| *i != remove))),
    ))
}

/// Chooses another repository to copy to: writable, and not one whose certificate checks the
/// copy would turn off.
#[component]
pub fn RepoPicker(
    #[prop(into)] label: String,
    /// Every repository.
    repos: Vec<Repository>,
    source: Repository,
    /// The chosen one's id; empty for none yet.
    chosen: Signal<String>,
    enabled: Value<bool>,
) -> impl View {
    let candidates: Vec<Repository> = repos.into_iter().filter(|r| r.id != source.id && !r.read_only).collect();
    let conflicts = |r: &Repository| insecure_tls_conflict((&source.path, source.insecure_tls), (&r.path, r.insecure_tls));
    let (blocked, usable): (Vec<_>, Vec<_>) = candidates.into_iter().partition(conflicts);
    let mut names = vec!["Select a repository…".to_owned()];
    names.extend(usable.iter().map(|r| format!("{} — {}", r.name, r.path)));
    let ids: Vec<String> = usable.into_iter().map(|r| r.id).collect();
    let picked = ids.clone();
    let blocked: Vec<String> = blocked.into_iter().map(|r| r.name).collect();
    Column::new().gap(Spacing::Xs).children((
        Text::new(label.clone()),
        Select::new(label)
            .options(names)
            .selected(move || chosen.with(|id| ids.iter().position(|i| i == id)).map_or(0, |i| i + 1))
            .on_change(move |i| chosen.set(i.checked_sub(1).and_then(|i| picked.get(i).cloned()).unwrap_or_default()))
            .enabled(enabled),
        (!blocked.is_empty()).then(|| {
            caption(format!(
                "Not available, because TLS certificate verification differs between the two: {}.",
                blocked.join(", ")
            ))
        }),
    ))
}

/// The folder to restore into: typed or picked.
pub fn target_folder(folder: Signal<String>) -> impl View {
    let browse = move || {
        spawn_local(async move {
            if let Some(picked) = pick_folder(folder.get_untracked()).await {
                folder.set(picked);
            }
        });
    };
    Row::new().gap(Spacing::Sm).align(Align::Center).children((
        TextInput::new().a11y_label("Target folder").placeholder("Select a target folder…").bind(folder).grow(1.0).min_width(0),
        Button::new("Browse…").on_click(browse),
    ))
}

/// "Skip TLS certificate verification", for the paths it means something for.
pub fn insecure_tls_option(path: Signal<String>, checked: Signal<bool>) -> impl View {
    Show::new(
        move || path.with(|p| supports_insecure_tls(p.trim())),
        move || {
            Column::new().gap(Spacing::Xs).children((
                Checkbox::new("Skip TLS certificate verification (--insecure-tls)").bind(checked).tooltip(
                    "Without this option restic refuses to connect to a server whose certificate it can't verify, \
                     such as a NAS with a self-signed certificate. The connection stays encrypted, but restic no \
                     longer checks who it is talking to, so anyone able to intercept your network traffic could \
                     impersonate the server.",
                ),
                message(Color::Error, move || {
                    if checked.get() {
                        "Insecure: the server's identity will not be verified. Prefer adding its certificate, or the \
                         CA that signed it, to your operating system's certificate store."
                            .into()
                    } else {
                        String::new()
                    }
                }),
            ))
        },
    )
}

/// "Append-only server", for the paths it means something for.
pub fn append_only_option(path: Signal<String>, checked: Signal<bool>) -> impl View {
    Show::new(
        move || path.with(|p| supports_append_only(p.trim())),
        move || {
            Checkbox::new("Append-only server (rest-server --append-only)").bind(checked).tooltip(
                "The server accepts new backups but refuses to delete or modify existing data. With this on, deleting \
                 or tagging snapshots, retention and prune are disabled for this repository. Backups, restores, \
                 browsing and copying into it still work. Test Connection detects it.",
            )
        },
    )
}

/// A remote repository's credentials: a server's login, or variables by name.
#[component]
pub fn CredentialFields(path: Signal<String>, rows: Signal<Credentials>) -> impl View {
    let is_rest = computed(move || path.with(|p| detect_kind(p.trim())) == BackendKind::Rest);
    let warning = move || {
        let path = path.get();
        if has_broken_rest_login(path.trim()) {
            "A /, @, ?, or # in the username or password breaks restic's URL parsing. Remove them from the URL and \
             enter them as Server username / Server password below instead (or percent-encode them — / → %2F)."
                .into()
        } else if has_inline_rest_login(path.trim()) && rows.with(|r| r.iter().any(|(k, _)| !k.trim().is_empty())) {
            "This URL already contains a username/password, so restic will use those and ignore the credentials below."
                .into()
        } else {
            String::new()
        }
    };
    let login = move || {
        let value = |key: &'static str| move || rows.with(|r| credential(r, key));
        let set = |key: &'static str| move |text: String| rows.update(|r| set_credential(r, key, text));
        Column::new().gap(Spacing::Sm).children((
            labeled("Server username", TextInput::new().a11y_label("Server username").value(value(REST_USERNAME)).on_input(set(REST_USERNAME))),
            labeled("Server password", PasswordInput::new().a11y_label("Server password").value(value(REST_PASSWORD)).on_input(set(REST_PASSWORD))),
        ))
    };
    // By place: a row keeps its fields while its name is typed.
    let places = move || {
        rows.with(|r| (0..r.len()).filter(|i| !(is_rest.get() && is_rest_login_key(&r[*i].0))).collect::<Vec<_>>())
    };
    let row = move |i: usize| {
        let field = move |f: fn(&(String, String)) -> &String| move || rows.with(|r| r.get(i).map(f).cloned().unwrap_or_default());
        Row::new().gap(Spacing::Sm).align(Align::Center).children((
            TextInput::new()
                .a11y_label("Variable name")
                .placeholder("ENV_VAR_NAME")
                .value(field(|r| &r.0))
                .on_input(move |text| rows.update(|r| r[i].0 = text))
                .grow(1.0)
                .min_width(0),
            PasswordInput::new()
                .a11y_label("Variable value")
                .placeholder("value")
                .value(field(|r| &r.1))
                .on_input(move |text| rows.update(|r| r[i].1 = text))
                .grow(1.0)
                .min_width(0),
            icon_button(icons::remove(), "Remove credential").on_click(move || {
                rows.update(|r| {
                    r.remove(i);
                })
            }),
        ))
    };
    Column::new().gap(Spacing::Sm).children((
        message(Color::Warning, warning),
        Text::new("Credentials (optional)"),
        Show::new(is_rest, login).fallback(move || {
            message(Color::SecondaryLabel, move || {
                path.with(|p| common_credential_keys(p.trim())).unwrap_or_default().into()
            })
        }),
        For::new(places, |i| *i, row),
        Show::new(
            move || !is_rest.get(),
            move || {
                Row::new().child(
                    Button::new("Add Credential").on_click(move || rows.update(|r| r.push(Default::default()))),
                )
            },
        ),
    ))
}

/// A tag or pattern box: what's typed is added on Return or with the button.
pub fn add_box(name: &'static str, placeholder: &str, typed: Signal<String>, add: impl Fn() + Clone + 'static) -> impl View {
    let submit = add.clone();
    Row::new().gap(Spacing::Sm).align(Align::Center).children((
        TextInput::new().a11y_label(name).placeholder(placeholder).bind(typed).on_submit(submit).grow(1.0).min_width(0),
        Button::new("Add").a11y_label(format!("Add {}", name.to_lowercase())).on_click(add),
    ))
}
