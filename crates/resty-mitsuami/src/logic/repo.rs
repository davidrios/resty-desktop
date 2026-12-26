//! The repository dialogs' rules: credentials, inline logins, paths (`src/lib/backends.ts`,
//! `src/lib/utils.ts`). Which backend a path is comes from the core.

use resty_core::types::{AppendOnlyProbe, BackendKind, ProbeStatus, detect_kind};

pub type Credentials = Vec<(String, String)>;

pub const REST_USERNAME: &str = "RESTIC_REST_USERNAME";
pub const REST_PASSWORD: &str = "RESTIC_REST_PASSWORD";

pub const APPEND_ONLY_TITLE: &str =
    "This repository is on an append-only server — existing snapshots can't be deleted or modified";
pub const READ_ONLY_TITLE: &str = "This repository is read-only";

/// The variables most repositories of this kind need, as a hint.
pub fn common_credential_keys(path: &str) -> Option<&'static str> {
    match detect_kind(path) {
        BackendKind::S3 => Some("AWS_ACCESS_KEY_ID, AWS_SECRET_ACCESS_KEY"),
        BackendKind::B2 => Some("B2_ACCOUNT_ID, B2_ACCOUNT_KEY"),
        _ => None,
    }
}

/// Where a `rest:` URL's authority ends, and its last `@` if a login is before it.
fn userinfo(path: &str) -> Option<(Option<usize>, usize)> {
    let url = path.strip_prefix("rest:")?;
    let lower = url.to_ascii_lowercase();
    let scheme = ["https://", "http://"].into_iter().find(|s| lower.starts_with(s)).map_or(0, str::len);
    let rest = &url[scheme..];
    // At 0 there's no login before it, and restic still reads the stored one.
    let at = rest.rfind('@').filter(|at| *at > 0)?;
    Some((rest.find(['/', '?', '#']), at))
}

/// Go's URL parser ends the login at the first `/`, `?` or `#`, so one inside a password breaks it.
pub fn has_broken_rest_login(path: &str) -> bool {
    userinfo(path).is_some_and(|(end, at)| end.is_some_and(|end| at > end))
}

/// restic reads the login variables only when the URL has no login of its own.
pub fn has_inline_rest_login(path: &str) -> bool {
    userinfo(path).is_some()
}

pub fn is_rest_login_key(key: &str) -> bool {
    matches!(key.trim(), REST_USERNAME | REST_PASSWORD)
}

pub fn credential(rows: &Credentials, key: &str) -> String {
    rows.iter().find(|(k, _)| k.trim() == key).map(|(_, v)| v.clone()).unwrap_or_default()
}

/// Sets one variable, leaving the others; an empty value removes its row.
pub fn set_credential(rows: &mut Credentials, key: &str, value: String) {
    if value.is_empty() {
        rows.retain(|(k, _)| k.trim() != key);
    } else if let Some(row) = rows.iter_mut().find(|(k, _)| k.trim() == key) {
        row.1 = value;
    } else {
        rows.push((key.to_owned(), value));
    }
}

/// The rows to save: trimmed, without the unnamed. A server password is kept as typed, since
/// spaces can be part of it.
pub fn clean_credentials(rows: &Credentials) -> Credentials {
    rows.iter()
        .map(|(k, v)| (k.trim().to_owned(), v))
        .filter(|(k, _)| !k.is_empty())
        .map(|(k, v)| {
            let v = if k == REST_PASSWORD { v.clone() } else { v.trim().to_owned() };
            (k, v)
        })
        .collect()
}

/// What a probe changes in the form: the checkbox, and a line to add to the test's message. It
/// only ever ticks the box, as the user may know of a proxy the probe can't see.
pub fn apply_append_only_probe(probe: &AppendOnlyProbe, current: bool) -> (bool, Option<String>) {
    match probe.status {
        ProbeStatus::AppendOnly => (
            true,
            (!current).then(|| {
                "Append-only server detected: deleting or modifying snapshots (forget, prune, tag, retention) will \
                 be disabled for this repository."
                    .into()
            }),
        ),
        ProbeStatus::NotAppendOnly => (
            current,
            current.then(|| {
                "The server allows deletes, so it doesn't look append-only. The append-only setting was left on; \
                 untick it if that's no longer wanted."
                    .into()
            }),
        ),
        ProbeStatus::Undetermined => (current, Some(format!("Append-only check skipped: {}", probe.detail))),
    }
}

pub fn local_path_example() -> &'static str {
    if cfg!(windows) { "C:\\Backups\\repo" } else { "/path/to/repo" }
}

/// Why a typed local path can't be used. It must be absolute; whether it exists isn't checked.
pub fn local_path_error(path: &str) -> Option<String> {
    local_path_error_on(path, cfg!(windows))
}

fn local_path_error_on(path: &str, windows: bool) -> Option<String> {
    let b = path.as_bytes();
    let absolute = if windows {
        path.starts_with("\\\\") || (b.len() > 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'/' | b'\\'))
    } else {
        path.starts_with('/')
    };
    (!absolute).then(|| format!("Enter a full path, such as {}", local_path_example()))
}

/// `base (copy)`, then `base (copy 2)`, whichever isn't taken.
pub fn unique_copy_name(base: &str, existing: &[String]) -> String {
    let taken = |name: &String| existing.contains(name);
    let first = format!("{base} (copy)");
    if !taken(&first) {
        return first;
    }
    (2..).map(|n| format!("{base} (copy {n})")).find(|name| !taken(name)).expect("one number is free")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_login_is_broken_when_the_authority_ends_inside_it() {
        assert!(!has_broken_rest_login("rest:https://user:pass@host/"));
        assert!(has_broken_rest_login("rest:https://user:pa/ss@host/"));
        assert!(has_broken_rest_login("rest:HTTPS://user:pa#ss@host/"));
        assert!(has_broken_rest_login("rest:https://user:pa?ss@host"));
        assert!(!has_broken_rest_login("rest:https://host/repo"));
        assert!(!has_broken_rest_login("s3:https://user:pa/ss@host/"));
    }

    #[test]
    fn an_inline_login_needs_something_before_the_at() {
        assert!(has_inline_rest_login("rest:https://user@host/"));
        assert!(has_inline_rest_login("rest:http://user:pass@host/"));
        assert!(!has_inline_rest_login("rest:https://@host/"));
        assert!(!has_inline_rest_login("rest:https://host/"));
        assert!(!has_inline_rest_login("/local/a@b"));
    }

    #[test]
    fn credentials_are_set_in_place_and_removed_when_emptied() {
        let mut rows: Credentials = vec![("OTHER".into(), "x".into())];
        set_credential(&mut rows, REST_USERNAME, "ann".into());
        set_credential(&mut rows, REST_USERNAME, "bob".into());
        assert_eq!(rows, [("OTHER".into(), "x".into()), (REST_USERNAME.into(), "bob".into())]);
        assert_eq!(credential(&rows, REST_USERNAME), "bob");
        set_credential(&mut rows, REST_USERNAME, String::new());
        assert_eq!(rows.len(), 1);
    }

    #[test]
    fn cleaning_keeps_a_server_passwords_spaces() {
        let rows = vec![
            (" AWS_ACCESS_KEY_ID ".into(), " id ".into()),
            (" ".into(), "dropped".into()),
            (REST_PASSWORD.into(), " pw ".into()),
        ];
        assert_eq!(
            clean_credentials(&rows),
            [("AWS_ACCESS_KEY_ID".into(), "id".into()), (REST_PASSWORD.into(), " pw ".into())]
        );
    }

    #[test]
    fn a_probe_only_ever_ticks_the_box() {
        let probe = |status| AppendOnlyProbe { status, detail: "timed out".into() };
        assert!(matches!(apply_append_only_probe(&probe(ProbeStatus::AppendOnly), false), (true, Some(_))));
        assert_eq!(apply_append_only_probe(&probe(ProbeStatus::AppendOnly), true), (true, None));
        assert!(matches!(apply_append_only_probe(&probe(ProbeStatus::NotAppendOnly), true), (true, Some(_))));
        assert_eq!(apply_append_only_probe(&probe(ProbeStatus::NotAppendOnly), false), (false, None));
        let (kept, note) = apply_append_only_probe(&probe(ProbeStatus::Undetermined), true);
        assert!(kept && note.unwrap().contains("timed out"));
    }

    #[test]
    fn local_paths_must_be_absolute() {
        assert_eq!(local_path_error_on("/backups", false), None);
        assert!(local_path_error_on("~/backups", false).is_some());
        assert!(local_path_error_on("backups", false).is_some());
        assert_eq!(local_path_error_on("C:\\b", true), None);
        assert_eq!(local_path_error_on("\\\\server\\share", true), None);
        assert!(local_path_error_on("C:b", true).is_some());
        assert!(local_path_error_on("\"C:\\b\"", true).is_some());
    }

    #[test]
    fn copies_are_numbered_past_the_taken_names() {
        let taken = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        assert_eq!(unique_copy_name("Home", &taken(&["Home"])), "Home (copy)");
        assert_eq!(unique_copy_name("Home", &taken(&["Home (copy)", "Home (copy 2)"])), "Home (copy 3)");
    }
}
