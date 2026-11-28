use dioxus::prelude::*;
use uuid::Uuid;

/// For users without a photo; each user always gets the same one.
pub(super) const INSECTS: [Asset; 16] = [
    asset!("/assets/avatars/ant.svg"),
    asset!("/assets/avatars/bee.svg"),
    asset!("/assets/avatars/blue-moth.svg"),
    asset!("/assets/avatars/chafer-beetle.svg"),
    asset!("/assets/avatars/dragonfly.svg"),
    asset!("/assets/avatars/fly.svg"),
    asset!("/assets/avatars/grasshopper.svg"),
    asset!("/assets/avatars/ladybug.svg"),
    asset!("/assets/avatars/longhorn-beetle.svg"),
    asset!("/assets/avatars/red-butterfly.svg"),
    asset!("/assets/avatars/rhinoceros-beetle.svg"),
    asset!("/assets/avatars/stag-beetle.svg"),
    asset!("/assets/avatars/swallowtail-butterfly.svg"),
    asset!("/assets/avatars/wasp.svg"),
    asset!("/assets/avatars/weevil.svg"),
    asset!("/assets/avatars/yellow-butterfly.svg"),
];

/// The same insects, in the same order, walking in place (or flapping, the
/// ones drawn without legs), for `Loading`. Made from these by
/// `build/walkers/rig.py`.
pub(super) const WALKERS: [Asset; 16] = [
    asset!("/assets/walkers/ant.svg"),
    asset!("/assets/walkers/bee.svg"),
    asset!("/assets/walkers/blue-moth.svg"),
    asset!("/assets/walkers/chafer-beetle.svg"),
    asset!("/assets/walkers/dragonfly.svg"),
    asset!("/assets/walkers/fly.svg"),
    asset!("/assets/walkers/grasshopper.svg"),
    asset!("/assets/walkers/ladybug.svg"),
    asset!("/assets/walkers/longhorn-beetle.svg"),
    asset!("/assets/walkers/red-butterfly.svg"),
    asset!("/assets/walkers/rhinoceros-beetle.svg"),
    asset!("/assets/walkers/stag-beetle.svg"),
    asset!("/assets/walkers/swallowtail-butterfly.svg"),
    asset!("/assets/walkers/wasp.svg"),
    asset!("/assets/walkers/weevil.svg"),
    asset!("/assets/walkers/yellow-butterfly.svg"),
];

fn insect(user_id: Uuid) -> Asset {
    INSECTS[(user_id.as_u128() % INSECTS.len() as u128) as usize]
}

/// Where `user_id`'s insect is, for avatars drawn outside Dioxus (others'
/// carets, js/src/shared/carets.js) to fall back on as `Avatar` does.
pub(crate) fn insect_src(user_id: Uuid) -> String {
    insect(user_id).to_string()
}

/// A round user photo: `url` (their Google photo or an upload), or their
/// insect when there's none or it fails to load.
#[component]
pub fn Avatar(user_id: Uuid, url: Option<String>, size: u32) -> Element {
    let mut failed = use_signal(|| false);
    // A new URL (say, just uploaded) deserves a fresh try.
    use_effect(use_reactive!(|url| {
        let _ = url;
        failed.set(false);
    }));

    let src = match &url {
        Some(url) if !failed() => url.clone(),
        _ => insect(user_id).to_string(),
    };

    rsx! {
        img {
            class: "avatar-img",
            src,
            alt: "",
            width: "{size}",
            height: "{size}",
            // Google refuses some photo requests that carry a referrer.
            referrerpolicy: "no-referrer",
            onerror: move |_| failed.set(true),
        }
    }
}
