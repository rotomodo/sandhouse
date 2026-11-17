//! The Integrations tab: the board's webhooks (`models::webhook`), which
//! let other apps post in its text channels. Those whose role has
//! `Permission::Integrations` make, rename, move and delete them here, and
//! see a webhook's address once, when it's made or given a new one.

use dioxus::prelude::*;
use uuid::Uuid;

use super::capitalized;
use crate::{
    components::{ConfirmAction, ErrorLine, LoadingInline, ago, use_mutation},
    error_text,
    pages::board::use_board,
};
use models::{
    channel::{Channel, ChannelKind},
    webhook::{MadeWebhook, Webhook, WebhookInput},
};

#[component]
pub(super) fn Integrations() -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let mut webhooks =
        use_resource(move || async move { api::webhooks::list_webhooks(board).await.map_err(|err| error_text(&err)) });
    let mut made = use_signal(|| None::<MadeWebhook>);
    let channels: Vec<Channel> = ctx
        .nav
        .read()
        .channels
        .iter()
        .filter(|channel| channel.kind == ChannelKind::Text && !channel.is_chat)
        .cloned()
        .collect();

    let on_made = move |fresh: MadeWebhook| {
        made.set(Some(fresh));
        webhooks.restart();
    };
    let list = match &*webhooks.read() {
        None => rsx! { p { class: "settings-hint", LoadingInline {} } },
        Some(Err(err)) => rsx! { p { class: "form-error", "Couldn't load the webhooks: {err}" } },
        Some(Ok(list)) if list.is_empty() => rsx! { p { class: "settings-hint", "No webhooks yet." } },
        Some(Ok(list)) => rsx! {
            ul { class: "bs-posts",
                for webhook in list.clone() {
                    WebhookRow {
                        key: "{webhook.id}",
                        board,
                        webhook,
                        channels: channels.clone(),
                        on_change: move |_| webhooks.restart(),
                        on_made,
                    }
                }
            }
        },
    };

    rsx! {
        if let Some(fresh) = made() {
            Made { made: fresh, on_done: move |_| made.set(None) }
        }
        section { class: "card settings-section",
            h2 { "Webhooks" }
            p { class: "settings-hint",
                "Let other apps post in a channel: alerts, deploys, anything that can send to a Discord or Slack webhook."
            }
            {list}
        }
        section { class: "card settings-section",
            h2 { "New webhook" }
            if channels.is_empty() {
                p { class: "settings-hint", "Add a text channel first." }
            } else {
                NewWebhook { board, channels, on_made }
            }
        }
    }
}

/// A webhook's address, just made, shown once.
#[component]
fn Made(made: MadeWebhook, on_done: EventHandler<()>) -> Element {
    let mut copied = use_signal(|| false);
    let url = made.url.clone();
    rsx! {
        section { class: "card settings-section token-created", role: "status",
            h2 { "Address for {made.webhook.name}" }
            p { class: "settings-hint", "Copy it now; it won't be shown again. Anyone with it can post as this webhook." }
            pre { class: "token-code token-secret", code { "{made.url}" } }
            p { class: "settings-hint", "For Slack's format, add " code { "/slack" } " to the end." }
            div { class: "token-actions",
                button {
                    class: "button button-primary button-small",
                    r#type: "button",
                    onclick: move |_| {
                        let url = url.clone();
                        spawn(async move {
                            copied.set(crate::components::share::copy_text(&url).await);
                        });
                    },
                    if copied() { "Copied" } else { "Copy" }
                }
                button { class: "button button-ghost button-small", r#type: "button", onclick: move |_| on_done.call(()), "Done" }
            }
        }
    }
}

/// The form for a name and a channel, to make a webhook or change one.
#[component]
fn WebhookFields(
    name: Signal<String>,
    channel: Signal<Option<Uuid>>,
    channels: Vec<Channel>,
    id: &'static str,
) -> Element {
    let mut name = name;
    let mut channel = channel;
    rsx! {
        label { r#for: "{id}-name", "Name" }
        input {
            id: "{id}-name",
            r#type: "text",
            maxlength: WebhookInput::MAX_NAME as i64,
            placeholder: "Uptime alerts",
            autocomplete: "off",
            value: "{name}",
            oninput: move |event| name.set(event.value()),
        }
        label { r#for: "{id}-channel", "Posts in" }
        select {
            id: "{id}-channel",
            onchange: move |event| channel.set(event.value().parse().ok()),
            for each in channels {
                option { key: "{each.id}", value: "{each.id}", selected: channel() == Some(each.id), "#{each.name}" }
            }
        }
    }
}

/// What's filled in, checked: the input to send, or why not.
fn checked(name: Signal<String>, channel: Signal<Option<Uuid>>) -> Result<WebhookInput, String> {
    let channel_id = (*channel.peek()).ok_or_else(|| "Pick a channel.".to_owned())?;
    WebhookInput { channel_id, name: name.peek().clone() }.clean().map_err(|err| capitalized(&err.0))
}

#[component]
fn NewWebhook(board: Uuid, channels: Vec<Channel>, on_made: EventHandler<MadeWebhook>) -> Element {
    let mut name = use_signal(String::new);
    let first = channels.first().map(|channel| channel.id);
    let channel = use_signal(|| first);
    let make = use_mutation();

    let submit = move |event: FormEvent| {
        event.prevent_default();
        let input = match checked(name, channel) {
            Ok(input) => input,
            Err(why) => return make.fail(why),
        };
        make.clear();
        make.run(api::webhooks::create_webhook(board, input), move |fresh| {
            name.set(String::new());
            on_made.call(fresh);
        });
    };

    rsx! {
        form { class: "form token-form", onsubmit: submit, novalidate: true,
            WebhookFields { name, channel, channels, id: "new-webhook" }
            ErrorLine { error: make.error() }
            div {
                button { class: "button button-primary", r#type: "submit", disabled: make.busy(),
                    if make.busy() { "Adding…" } else { "Add webhook" }
                }
            }
        }
    }
}

#[component]
fn WebhookRow(
    board: Uuid,
    webhook: Webhook,
    channels: Vec<Channel>,
    on_change: EventHandler<()>,
    on_made: EventHandler<MadeWebhook>,
) -> Element {
    let id = webhook.id;
    let mut editing = use_signal(|| false);
    let mut name = use_signal(|| webhook.name.clone());
    let channel = use_signal(|| Some(webhook.channel_id));
    let save = use_mutation();
    let reset = use_mutation();
    let delete = use_mutation();

    let channel_name = channels
        .iter()
        .find(|each| each.id == webhook.channel_id)
        .map_or_else(|| "a channel you're not in".to_owned(), |each| format!("#{}", each.name));
    let by = webhook.created_by.as_ref().map(|user| format!(" · added by {}", user.display_name())).unwrap_or_default();
    let used = webhook.last_used_at.map_or_else(|| "never used".to_owned(), |at| format!("used {}", ago(at)));

    if editing() {
        let submit = move |event: FormEvent| {
            event.prevent_default();
            let input = match checked(name, channel) {
                Ok(input) => input,
                Err(why) => return save.fail(why),
            };
            save.clear();
            save.run(api::webhooks::update_webhook(board, id, input), move |_| {
                editing.set(false);
                on_change.call(());
            });
        };
        return rsx! {
            li { class: "bs-post",
                form { class: "form token-form bs-webhook-edit", onsubmit: submit, novalidate: true,
                    WebhookFields { name, channel, channels, id: "edit-webhook" }
                    ErrorLine { error: save.error() }
                    div { class: "token-actions",
                        button { class: "button button-primary button-small", r#type: "submit", disabled: save.busy(), "Save" }
                        button { class: "button button-ghost button-small", r#type: "button", onclick: move |_| editing.set(false), "Cancel" }
                    }
                }
            }
        };
    }

    let original = webhook.name.clone();
    rsx! {
        li { class: "bs-post",
            div { class: "bs-post-text",
                span { class: "bs-post-title", "{webhook.name}" }
                span { class: "bs-post-meta", "Posts in {channel_name}{by} · {used}" }
            }
            div { class: "bs-post-actions",
                button {
                    class: "button button-ghost button-small",
                    r#type: "button",
                    onclick: move |_| {
                        name.set(original.clone());
                        editing.set(true);
                    },
                    "Edit"
                }
                ConfirmAction {
                    mutation: reset,
                    prompt: "The old address stops working.",
                    label: "New address",
                    danger: false,
                    on_confirm: move |_| reset.run(api::webhooks::reset_webhook(board, id), move |fresh| on_made.call(fresh)),
                    "New address"
                }
                ConfirmAction {
                    mutation: delete,
                    prompt: "Delete it? What it posted stays.",
                    label: "Delete",
                    on_confirm: move |_| delete.run(api::webhooks::delete_webhook(board, id), move |()| on_change.call(())),
                    "Delete"
                }
            }
            ErrorLine { error: reset.error().or(delete.error()) }
        }
    }
}
