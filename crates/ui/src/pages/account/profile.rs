//! The Profile section, where `/account` lands: your public profile as
//! others see it (`ProfileCard`), with every part editable in place.
//!
//! The photo is a plain multipart post (file bytes don't fit server
//! functions), which comes back as `/account?notice=<slug>`. The username,
//! bio and links save together through server functions.

use dioxus::prelude::*;
use uuid::Uuid;

use super::{AccountContext, use_account};
use models::{
    account::{AVATAR_MAX_BYTES, AvatarNotice},
    matching::MyProfile,
    onboarding::Intent,
    user::{ProfileInput, PublicUser, User, link_domain},
};
use crate::{
    Route,
    components::{
        Avatar, Dropdown, ErrorLine, FormStatus, LinkIcon, PostForm, ProfileCard, StatusLine,
        icon::{self, Icon},
        joined, use_mutation,
    },
    error_text,
};

#[component]
pub fn Account(notice: String) -> Element {
    let AccountContext { user, .. } = use_account();

    rsx! {
        header { class: "account-section-head",
            h1 { "Profile" }
            p {
                "This is how others see you. "
                span { class: "for-mouse", "Click" }
                span { class: "for-touch", "Tap" }
                " your photo, name, bio or links to change them."
            }
        }
        MatchCardPanel {}
        ProfileEditor { user, notice: AvatarNotice::from_slug(&notice) }
    }
}

/// Your Find people profile: what it says, the way back to `/welcome` to
/// change or finish it, and whether you're shown. Only for people who said
/// they're here to find others, or who have filled any of it in; nobody
/// else is asked.
#[component]
fn MatchCardPanel() -> Element {
    let mut mine = use_resource(|| async { api::matching::my_match_card().await.ok().flatten() });
    let save = use_mutation();
    let Some(Some(MyProfile { card, intent })) = mine.read().clone() else {
        return rsx! {};
    };
    let (ready, listed) = (card.is_ready(), card.is_listed());
    if !listed && intent != Some(Intent::FindPeople) {
        return rsx! {};
    }
    let open = card.open_to_partner;
    let (works_on, good_at) = (card.works_on.clone(), card.good_at.clone());
    let toggle_open = move |_| {
        let mut changed = card.clone();
        changed.open_to_partner = !open;
        save.run(api::matching::save_match_card(changed), move |_| mine.restart());
    };

    rsx! {
        section { class: if ready { "match-panel card" } else { "match-panel card match-panel-incomplete" },
            div { class: "match-panel-head",
                h2 { if listed { "Your Find people profile" } else { "You're not in Find people yet" } }
                Link { class: if ready { "button button-ghost" } else { "button button-primary" }, to: Route::Welcome { notice: String::new() },
                    if ready { "Edit" } else { "Finish your profile" }
                }
            }
            if !works_on.is_empty() || !good_at.is_empty() {
                dl { class: "person-answers",
                    if !works_on.is_empty() {
                        dt { "Wants to work on" }
                        dd { "{works_on}" }
                    }
                    if !good_at.is_empty() {
                        dt { "Good at" }
                        dd { "{good_at}" }
                    }
                }
            }
            if !ready {
                p { class: "match-panel-next", "Say who you are, what you want to work on and what you're good at, so the right people find you." }
            }
            label { class: "match-panel-open",
                input { r#type: "checkbox", checked: open, disabled: save.busy(), onchange: toggle_open }
                span { "Show me in Find people" }
            }
            ErrorLine { error: save.error() }
        }
    }
}

#[component]
fn ProfileEditor(user: Signal<User>, notice: Option<AvatarNotice>) -> Element {
    let mut username = use_signal(|| user.read().username.clone().unwrap_or_default());
    let mut bio = use_signal(|| user.read().bio.clone().unwrap_or_default());
    let mut links = use_signal(|| user.read().social_links.clone());
    let mut status = use_signal(|| FormStatus::Idle);

    let draft = move || {
        let mut input = ProfileInput { bio: bio(), social_links: links() };
        input.normalize();
        input
    };
    // What would change on save, against what's saved.
    let changes = move || {
        let saved = user.read();
        let name = username.read().trim().to_owned();
        let name_changed = name != saved.username.as_deref().unwrap_or("");
        let input = draft();
        let about_changed = (input.bio().map(str::to_owned), &input.social_links) != (saved.bio.clone(), &saved.social_links);
        (name_changed.then_some(name), about_changed.then_some(input))
    };

    let current = user.read().clone();
    let unchanged = changes() == (None, None);
    let saving = status() == FormStatus::Saving;
    let bio_len = bio.read().trim().chars().count();
    let full = links.read().len() >= ProfileInput::MAX_LINKS;
    let max_mb = AVATAR_MAX_BYTES / (1024 * 1024);

    let save = move |_| {
        let (name, about) = changes();
        // Checked here too so typos get an answer without a round trip; the
        // server has the final say (and knows which names are taken).
        if let Some(name) = &name
            && let Err(err) = User::validate_username(name)
        {
            status.set(FormStatus::Failed(err));
            return;
        }
        if let Some(input) = &about
            && let Err(err) = input.validate()
        {
            status.set(FormStatus::Failed(err));
            return;
        }
        status.set(FormStatus::Saving);
        spawn(async move {
            if let Some(name) = name {
                match api::account::set_username(name).await {
                    Ok(updated) => {
                        username.set(updated.username.clone().unwrap_or_default());
                        user.set(updated);
                    }
                    Err(err) => return status.set(FormStatus::Failed(error_text(&err))),
                }
            }
            if let Some(input) = about {
                match api::account::set_profile(input).await {
                    Ok(updated) => {
                        bio.set(updated.bio.clone().unwrap_or_default());
                        links.set(updated.social_links.clone());
                        user.set(updated);
                    }
                    Err(err) => return status.set(FormStatus::Failed(error_text(&err))),
                }
            }
            status.set(FormStatus::Saved("Saved."));
        });
    };

    let mut edited = move || status.set(FormStatus::Idle);

    // Server rendering writes a textarea's value as an attribute, which
    // browsers ignore, and hydrating doesn't set it either; so once the page
    // is live, put the saved bio in.
    use_effect(move || {
        let eval = document::eval(
            "const bio = await dioxus.recv(); const el = document.getElementById('bio'); if (el && !el.value) el.value = bio;",
        );
        let _ = eval.send(bio.peek().clone());
    });
    let handle = PublicUser::from(current.clone()).handle();

    rsx! {
        ProfileCard {
            avatar: rsx! {
                PhotoEditor { user_id: current.id, url: current.avatar_url.clone() }
            },
            name: rsx! {
                input {
                    id: "username",
                    class: "profile-name-input",
                    name: "username",
                    autocomplete: "username",
                    placeholder: "Pick a username",
                    "aria-label": "Username",
                    title: "{User::MIN_USERNAME} to {User::MAX_USERNAME} letters, numbers, _ or -",
                    minlength: "{User::MIN_USERNAME}",
                    maxlength: "{User::MAX_USERNAME}",
                    pattern: "[A-Za-z0-9_\\-]+",
                    value: "{username}",
                    oninput: move |evt| {
                        username.set(evt.value());
                        edited();
                    },
                }
            },
            meta: rsx! {
                span { "{joined(current.created_at)}" }
            },
            bio: rsx! {
                textarea {
                    id: "bio",
                    class: "profile-bio-input",
                    name: "bio",
                    rows: "3",
                    maxlength: "{ProfileInput::MAX_BIO}",
                    placeholder: "Add a bio: what you're into, what you're good at, what you'd like to build.",
                    "aria-label": "Bio",
                    value: "{bio}",
                    oninput: move |evt| {
                        bio.set(evt.value());
                        edited();
                    },
                }
                span { class: "profile-bio-count", "{bio_len} / {ProfileInput::MAX_BIO}" }
            },
            links: rsx! {
                ul { class: "profile-links profile-links-edit", "aria-label": "Links",
                    for (i, link) in links.read().iter().cloned().enumerate() {
                        li { key: "{i}", class: "profile-link-edit",
                            // Icons show once a link is saved: that's what
                            // puts its site on the list icons are looked up for.
                            LinkIcon {
                                domain: current.social_links.contains(&link).then(|| link_domain(&link)).flatten(),
                                size: 16,
                            }
                            input {
                                r#type: "text",
                                inputmode: "url",
                                autocomplete: "url",
                                maxlength: "{ProfileInput::MAX_LINK}",
                                placeholder: "github.com/you",
                                "aria-label": "Link {i + 1}",
                                value: "{link}",
                                oninput: move |evt| {
                                    links.write()[i] = evt.value();
                                    edited();
                                },
                            }
                            button {
                                class: "tag-remove",
                                r#type: "button",
                                title: "Remove link",
                                "aria-label": "Remove link {i + 1}",
                                onclick: move |_| {
                                    links.write().remove(i);
                                    edited();
                                },
                                "×"
                            }
                        }
                    }
                    li {
                        button {
                            class: "profile-link-add",
                            r#type: "button",
                            disabled: full,
                            title: if full { "That's the most links a profile can have" } else { "Add a link" },
                            "aria-label": "Add a link",
                            onclick: move |_| {
                                links.write().push(String::new());
                                edited();
                            },
                            span { "aria-hidden": "true", "+" }
                            if links.read().is_empty() { " Add a link" }
                        }
                    }
                }
            },
            actions: rsx! {
                Link { class: "button button-ghost button-small", to: Route::Profile { handle }, "View as others see it" }
            },
        }

        if let Some(notice) = notice {
            p {
                class: if notice.is_error() { "form-error" } else { "form-saved" },
                role: if notice.is_error() { "alert" } else { "status" },
                "{notice.message()}"
            }
        }

        div { class: "profile-editor-foot",
            p { class: "form-hint",
                "Photos: JPEG, PNG, WebP or GIF, up to {max_mb} MB, cropped to a square.\n Links: your GitHub, LinkedIn, portfolio or anything else, up to {ProfileInput::MAX_LINKS}."
            }
        }
        StatusLine { status }
        div { class: "account-actions",
            button {
                class: "button button-primary",
                r#type: "button",
                disabled: saving || unchanged,
                onclick: save,
                if saving { "Saving…" } else { "Save profile" }
            }
            if !unchanged && !saving {
                button {
                    class: "button button-ghost",
                    r#type: "button",
                    onclick: move |_| {
                        let saved = user.read().clone();
                        username.set(saved.username.unwrap_or_default());
                        bio.set(saved.bio.unwrap_or_default());
                        links.set(saved.social_links);
                        edited();
                    },
                    "Discard changes"
                }
            }
        }
    }
}

/// Your photo, which changes it when clicked. With a photo, clicking opens a
/// menu: upload a new one or remove it. Without one there's nothing to
/// remove, so clicking goes straight to picking a file.
///
/// Both are plain posts (`PostForm`), and the server redirects back here.
/// Picking a file uploads it straight away. "Upload photo" is a `<label>`
/// for the file input, not a button that clicks it from a script, so the
/// browser (and the apps' web views) open the file picker without asking
/// whether a person really clicked.
#[component]
fn PhotoEditor(user_id: Uuid, url: Option<String>) -> Element {
    let has_photo = url.is_some();
    let photo = rsx! {
        Avatar { user_id, url, size: 96 }
        span { class: "profile-photo-overlay", "Change" }
    };

    rsx! {
        div { class: "profile-photo",
            if has_photo {
                Dropdown {
                    id: "avatar-menu",
                    class: "profile-photo-edit",
                    label: "Change your photo",
                    trigger: photo,
                    label {
                        class: "dropdown-item",
                        r#for: "avatar-file",
                        role: "menuitem",
                        tabindex: "0",
                        onclick: move |_| close_menu(),
                        // A label doesn't answer the keyboard on its own.
                        onkeydown: move |evt: KeyboardEvent| {
                            if evt.key() == Key::Named(NamedKey::Enter) || evt.key() == Key::Character(" ".into()) {
                                evt.prevent_default();
                                close_menu();
                                document::eval("document.getElementById('avatar-file').click()");
                            }
                        },
                        Icon { paths: icon::IMAGE, size: 16 }
                        "Upload photo"
                    }
                    PostForm { class: "profile-photo-remove", action: "/api/account/avatar/remove",
                        button {
                            class: "dropdown-item dropdown-item-danger",
                            r#type: "submit",
                            role: "menuitem",
                            onclick: move |_| close_menu(),
                            Icon { paths: icon::TRASH, size: 16 }
                            "Remove photo"
                        }
                    }
                }
            } else {
                label { class: "profile-photo-edit", r#for: "avatar-file", title: "Add a photo", {photo} }
            }
            PostForm { id: "avatar-form", action: "/api/account/avatar", multipart: true,
                input {
                    id: "avatar-file",
                    class: "profile-photo-input",
                    r#type: "file",
                    name: "avatar",
                    accept: "image/jpeg,image/png,image/webp,image/gif",
                    "aria-label": "Add a photo",
                    // With a photo, the menu's "Upload photo" is the way in.
                    tabindex: if has_photo { "-1" },
                    onchange: move |_| {
                        document::eval("document.getElementById('avatar-form').requestSubmit()");
                    },
                }
            }
        }
    }
}

/// Closes the photo menu once something in it is chosen.
fn close_menu() {
    document::eval("document.getElementById('avatar-menu')?.hidePopover()");
}
