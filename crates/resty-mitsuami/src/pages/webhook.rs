//! A plan's webhooks: requests sent as its backups start and end.

use mitsuami::prelude::*;
use resty_core::types::{PlanWebhook, WEBHOOK_PLACEHOLDERS, WebhookPreview, WebhookProvider, WebhookStages};

use crate::state::backend::{call, run};
use crate::ui::{caption, dialog, dialog_buttons, icon_button, icons, labeled, message, one_line};

const PROVIDERS: [(WebhookProvider, &str); 5] = [
    (WebhookProvider::Generic, "Generic JSON"),
    (WebhookProvider::Discord, "Discord"),
    (WebhookProvider::Slack, "Slack"),
    (WebhookProvider::Teams, "Teams"),
    (WebhookProvider::Custom, "Custom JSON"),
];

/// What a new custom webhook starts with; the web frontend's, which a test in the core renders.
const DEFAULT_TEMPLATE: &str =
    r#"{"event": "{eventName}", "plan": "{planName}", "repo": "{repoName}", "durationSeconds": {durationSeconds}}"#;

fn provider_name(provider: WebhookProvider) -> &'static str {
    PROVIDERS.iter().find(|(p, _)| *p == provider).map_or("", |(_, name)| name)
}

pub fn is_web_url(url: &str) -> bool {
    let url = url.trim();
    url.starts_with("http://") || url.starts_with("https://")
}

fn stage_names(stages: &WebhookStages) -> Vec<&'static str> {
    let named = [(stages.started, "Backup started"), (stages.completed, "Success"), (stages.failed, "Failures")];
    named.into_iter().filter(|(on, _)| *on).map(|(_, name)| name).collect()
}

/// The list, and the dialog that adds to it and changes it.
pub fn webhooks_group(webhooks: Signal<Vec<PlanWebhook>>) -> impl View {
    let editing = signal(None::<PlanWebhook>);
    let new = move || {
        editing.set(Some(PlanWebhook {
            id: uuid::Uuid::new_v4().to_string(),
            url: String::new(),
            provider: WebhookProvider::Generic,
            stages: WebhookStages { started: false, completed: true, failed: true },
            template: None,
        }));
    };
    let row = move |hook: PlanWebhook| {
        let (id, edited) = (hook.id.clone(), hook.clone());
        let when = match stage_names(&hook.stages) {
            names if names.is_empty() => caption("No stages selected — never fires.").color(Color::Warning),
            names => caption(format!("{} · On {}", provider_name(hook.provider), names.join(", "))),
        };
        Row::new().gap(Spacing::Sm).align(Align::Center).children((
            Column::new().grow(1.0).shrink(1.0).basis(0).min_width(0).children((one_line(hook.url.clone()), when)),
            Button::new("Edit…").a11y_label(format!("Edit webhook {}", hook.url)).on_click(move || editing.set(Some(edited.clone()))),
            icon_button(icons::remove(), &format!("Remove webhook {}", hook.url))
                .on_click(move || webhooks.update(|w| w.retain(|w| w.id != id))),
        ))
    };
    Group::new().title("Webhooks (optional)").gap(Spacing::Sm).children((
        message(Color::SecondaryLabel, move || {
            if webhooks.with(Vec::is_empty) {
                "No webhooks. Add a URL to be notified via Discord, Slack, or any HTTP endpoint.".into()
            } else {
                String::new()
            }
        }),
        For::new(webhooks, crate::ui::row_key, row),
        Row::new().child(Button::new("Add Webhook…").on_click(new)),
        webhook_dialog(editing, webhooks),
    ))
}

fn webhook_dialog(subject: Signal<Option<PlanWebhook>>, webhooks: Signal<Vec<PlanWebhook>>) -> impl View {
    let exists = move |id: &str| webhooks.with_untracked(|w| w.iter().any(|w| w.id == id));
    let title = move |w: &PlanWebhook| if exists(&w.id) { "Edit Webhook" } else { "Add Webhook" }.to_owned();
    dialog(title, subject, || false, move |hook| {
        let url = signal(hook.url.clone());
        let provider = signal(hook.provider);
        let stages = signal(hook.stages);
        // A preset turned into a custom one starts from what works.
        let template = signal(hook.template.clone().unwrap_or_else(|| DEFAULT_TEMPLATE.into()));
        let is_custom = move || provider.get() == WebhookProvider::Custom;
        let own_template = move || is_custom().then(|| template.get());
        // What the last test or save had to say, about the values it was made from.
        let notice = signal(None::<(bool, String)>);
        watch(move || (url.get(), own_template(), provider.get() as usize), move |_, _| notice.set(None));
        let testing = signal(false);
        // Rendered by what sends it, so the two can't differ.
        let preview: Resource<WebhookPreview, String> = resource_on(
            move || (provider.get(), own_template()),
            |(provider, template)| call(move |c| c.preview_webhook(provider, template)),
        );
        let new = !exists(&hook.id);
        let save = move || {
            let entered = url.with_untracked(|u| u.trim().to_owned());
            let custom = untrack(is_custom);
            let problem = if !is_web_url(&entered) {
                Some("Webhook URL must start with http:// or https://.".to_owned())
            } else if custom && template.with_untracked(|t| t.trim().is_empty()) {
                Some("Custom JSON webhooks need a JSON body template.".into())
            } else if custom && untrack(|| preview.loading()) {
                // The verdict there is may be on what the template was.
                Some("Validating template — try saving again in a moment.".into())
            } else {
                untrack(|| preview.error()).filter(|_| custom)
            };
            if let Some(problem) = problem {
                return notice.set(Some((false, problem)));
            }
            let saved = PlanWebhook {
                id: hook.id.clone(),
                url: entered,
                provider: provider.get_untracked(),
                stages: stages.get_untracked(),
                template: untrack(own_template),
            };
            webhooks.update(|all| match all.iter_mut().find(|w| w.id == saved.id) {
                Some(existing) => *existing = saved,
                None => all.push(saved),
            });
            subject.set(None);
        };
        let test = move || {
            let (url, provider, template) = (url.get_untracked().trim().to_owned(), provider.get_untracked(), untrack(own_template));
            testing.set(true);
            spawn_local(async move {
                let result = run(|c| async move { c.test_webhook(url, provider, template).await }).await;
                testing.set(false);
                notice.set(Some(match result {
                    Ok(()) => (true, "Webhook delivered — check the target service.".into()),
                    Err(e) => (false, e),
                }));
            });
        };
        let stage = move |name: &str, why: &str, get: fn(&WebhookStages) -> bool, set: fn(&mut WebhookStages, bool)| {
            Checkbox::new(name).tooltip(why).checked(move || stages.with(get)).on_change(move |on| stages.update(|s| set(s, on)))
        };
        let placeholders = WEBHOOK_PLACEHOLDERS.iter().map(|p| format!("{{{p}}}")).collect::<Vec<_>>().join(" ");
        (
            labeled("Endpoint URL", TextInput::new().a11y_label("Endpoint URL").placeholder("https://discord.com/api/webhooks/…").input_purpose(InputPurpose::Url).bind(url)),
            labeled(
                "Payload Format",
                Select::new("Payload Format")
                    .options(PROVIDERS.map(|(_, name)| name))
                    .selected(move || PROVIDERS.iter().position(|(p, _)| *p == provider.get()).unwrap_or(0))
                    .on_change(move |i| provider.set(PROVIDERS[i].0)),
            ),
            labeled(
                "Trigger Stages",
                Row::new().gap(Spacing::Md).children((
                    stage("Backup started", "", |s| s.started, |s, on| s.started = on),
                    stage(
                        "Success",
                        "Fires for both changed and unchanged runs. The payload includes file counts if you need to filter downstream.",
                        |s| s.completed,
                        |s, on| s.completed = on,
                    ),
                    stage(
                        "Failures",
                        "Unlike Settings' Failures notification, this does not fire for a backup you cancelled yourself.",
                        |s| s.failed,
                        |s, on| s.failed = on,
                    ),
                )),
            ),
            Show::new(is_custom, move || {
                (
                    caption(format!("JSON body sent on each trigger — placeholders: {placeholders}")),
                    TextArea::new().a11y_label("JSON body template").bind(template).lines(4).text_style(TextStyle::Monospace),
                )
            }),
            Text::new("Request body preview"),
            message(Color::Error, move || preview.error().unwrap_or_default()),
            message(Color::Warning, move || {
                let unknown = preview.with_data(|p| p.map(|p| p.unknown_placeholders.join(" ")).unwrap_or_default());
                if unknown.is_empty() { unknown } else { format!("Unknown placeholders (sent literally): {unknown}") }
            }),
            preview_text(preview, stages),
            Show::new(move || notice.with(Option::is_some), move || {
                let ok = untrack(|| notice.with(|n| n.as_ref().is_some_and(|n| n.0)));
                message(if ok { Color::Success } else { Color::Error }, move || notice.get().map(|n| n.1).unwrap_or_default())
            }),
            dialog_buttons((
                Button::new(move || if testing.get() { "Sending…" } else { "Send Test" }.to_owned()).enabled(move || !testing.get()).on_click(test),
                Row::new().grow(1.0),
                Button::new("Cancel").role(ButtonRole::Cancel).on_click(move || subject.set(None)),
                Button::new(if new { "Add Webhook" } else { "Save Changes" }).role(ButtonRole::Default).on_click(save),
            )),
        )
    })
}

/// The body for each stage that fires.
fn preview_text(preview: Resource<WebhookPreview, String>, stages: Signal<WebhookStages>) -> impl View {
    let text = move || {
        let stages = stages.get();
        preview.with_data(|p| {
            let Some(p) = p else { return String::new() };
            let bodies = [(stages.started, "Backup started", &p.started), (stages.completed, "Success", &p.completed), (stages.failed, "Failures", &p.failed)];
            let bodies: Vec<String> = bodies.into_iter().filter(|b| b.0).map(|(_, name, body)| format!("{name}\n{body}")).collect();
            if bodies.is_empty() { "No stages selected — this webhook never fires.".into() } else { bodies.join("\n\n") }
        })
    };
    TextArea::new().a11y_label("Request body preview").value(text).read_only(true).lines(6).text_style(TextStyle::Monospace)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_web_urls_are_webhooks() {
        assert!(is_web_url(" https://example.com/hook "));
        assert!(is_web_url("http://localhost:8080"));
        assert!(!is_web_url("example.com"));
        assert!(!is_web_url("ftp://example.com"));
    }

    #[test]
    fn stages_are_named_in_order() {
        assert_eq!(stage_names(&WebhookStages { started: true, completed: false, failed: true }), ["Backup started", "Failures"]);
    }
}
