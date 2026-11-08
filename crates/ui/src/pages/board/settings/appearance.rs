//! The Appearance tab: the board's picture (in place of its initials),
//! its tile color, its accent theme and what's behind its panes, a pattern,
//! a gradient or a picture of its own. Each pick saves straight away and
//! shows at once, here and in the board switcher.

use dioxus::prelude::*;

use super::{Notice, capitalized, use_settings};
use crate::{
    components::{
        BoardTile, Mutation,
        icon::{self, Icon},
        take_picked_files,
    },
    error_text,
    pages::board::use_board,
    shell::use_my_boards,
};
use models::{
    board::{BoardBackground, BoardImageKind, BoardLook, BoardTheme, TILE_COLORS, tile_color},
    post::POST_IMAGE_MAX_BYTES,
};

#[component]
pub(super) fn Appearance() -> Element {
    let ctx = use_board();
    let shared = use_settings();
    let my_boards = use_my_boards();
    let board = ctx.id();
    let look = use_signal(|| shared.settings.peek().look.clone());
    let mut error = use_signal(|| None::<String>);
    let saved = use_signal(|| None::<String>);
    let name = ctx.board.read().name.clone();

    // Saves the color, theme and background together, and shows them
    // everywhere at once (rolled back if the save fails).
    let save = move |next: BoardLook| {
        let mut look = look;
        let before = look.peek().clone();
        look.set(next.clone());
        let mut shared_board = ctx.board;
        shared_board.write().look = next.clone();
        error.set(None);
        spawn(async move {
            match api::boards::set_board_look(board, next.color, next.theme, next.background).await {
                Ok(()) => my_boards.refresh(),
                Err(err) => {
                    look.set(before.clone());
                    shared_board.write().look = before;
                    error.set(Some(capitalized(&error_text(&err))));
                }
            }
        });
    };

    let current = look();
    let shown_color = tile_color(board, current.color);
    rsx! {
        section { class: "card settings-section",
            h2 { "Picture" }
            p { class: "settings-hint", "Shown in place of the board's initials, wherever the board shows up." }
            div { class: "bs-picture",
                BoardTile { id: board, name: name.clone(), size: 64, image: current.image_url.clone(), color: current.color }
                ImageUpload { kind: BoardImageKind::Icon, look, error }
            }
        }

        section { class: "card settings-section",
            h2 { "Tile color" }
            p { class: "settings-hint",
                if current.image_url.is_some() { "Behind the initials if you take the picture down." } else { "Behind the board's initials." }
            }
            div { class: "bs-swatches", role: "radiogroup", "aria-label": "Tile color",
                button {
                    class: if current.color.is_none() { "bs-swatch-button bs-on" } else { "bs-swatch-button" },
                    r#type: "button",
                    role: "radio",
                    "aria-checked": current.color.is_none(),
                    title: "Picked for you",
                    onclick: {
                        let mut save = save;
                        move |_| save(BoardLook { color: None, ..look.cloned() })
                    },
                    span { class: "bs-swatch bs-swatch-auto", "Auto" }
                }
                for color in 0..TILE_COLORS {
                    button {
                        key: "{color}",
                        class: if current.color == Some(color) { "bs-swatch-button bs-on" } else { "bs-swatch-button" },
                        r#type: "button",
                        role: "radio",
                        "aria-checked": current.color == Some(color),
                        "aria-label": "Color {color + 1}",
                        onclick: {
                            let mut save = save;
                            move |_| save(BoardLook { color: Some(color), ..look.cloned() })
                        },
                        span { class: "bs-swatch board-tile-{color}",
                            if current.color.is_none() && shown_color == color { "·" }
                        }
                    }
                }
            }
        }

        section { class: "card settings-section",
            h2 { "Theme" }
            p { class: "settings-hint", "The accent color inside the board: buttons, links and what's selected." }
            div { class: "bs-swatches", role: "radiogroup", "aria-label": "Theme",
                for theme in BoardTheme::ALL {
                    button {
                        key: "{theme.slug()}",
                        class: if current.theme == theme { "bs-swatch-button bs-on" } else { "bs-swatch-button" },
                        r#type: "button",
                        role: "radio",
                        "aria-checked": current.theme == theme,
                        onclick: {
                            let mut save = save;
                            move |_| save(BoardLook { theme, ..look.cloned() })
                        },
                        span { class: "bs-theme bs-swatch", "data-board-theme": theme.slug() }
                        span { class: "bs-swatch-label", "{theme.label()}" }
                    }
                }
            }
        }

        section { class: "card settings-section",
            h2 { "Background" }
            p { class: "settings-hint", "Behind the board's pages, lists and chat. A picture is veiled so what's on top stays easy to read." }
            div { class: "bs-swatches", role: "radiogroup", "aria-label": "Background",
                for background in BoardBackground::PRESETS {
                    button {
                        key: "{background.slug()}",
                        class: if current.background == background { "bs-swatch-button bs-on" } else { "bs-swatch-button" },
                        r#type: "button",
                        role: "radio",
                        "aria-checked": current.background == background,
                        onclick: {
                            let mut save = save;
                            move |_| save(BoardLook { background, ..look.cloned() })
                        },
                        span { class: "bs-swatch bs-swatch-wide", "data-board-bg": background.slug() }
                        span { class: "bs-swatch-label", "{background.label()}" }
                    }
                }
                if let Some(url) = current.background_url.clone() {
                    button {
                        class: if current.background == BoardBackground::Image { "bs-swatch-button bs-on" } else { "bs-swatch-button" },
                        r#type: "button",
                        role: "radio",
                        "aria-checked": current.background == BoardBackground::Image,
                        onclick: {
                            let mut save = save;
                            move |_| save(BoardLook { background: BoardBackground::Image, ..look.cloned() })
                        },
                        span { class: "bs-swatch bs-swatch-wide", "data-board-bg": "image", style: "--board-bg-image: url(\"{url}\");" }
                        span { class: "bs-swatch-label", "Picture" }
                    }
                }
            }
            ImageUpload { kind: BoardImageKind::Background, look, error }
            Notice { saved, error }
        }
    }
}

/// Upload (or replace) and take down one of the board's pictures.
#[component]
fn ImageUpload(kind: BoardImageKind, look: Signal<BoardLook>, error: Signal<Option<String>>) -> Element {
    let ctx = use_board();
    let my_boards = use_my_boards();
    let board = ctx.id();
    let mut look = look;
    // Its error shows under the whole tab's.
    let upload = Mutation { busy: use_signal(|| false), error };
    let failed = |err: HttpError| Some(capitalized(&error_text(&err)));
    // Bumped after every pick, so the input comes back empty and picking
    // the same file again still counts.
    let mut picks = use_signal(|| 0u32);
    let max_mb = POST_IMAGE_MAX_BYTES / (1024 * 1024);
    let has = match kind {
        BoardImageKind::Icon => look.read().image_url.is_some(),
        BoardImageKind::Background => look.read().background_url.is_some(),
    };
    let label = match (kind, has) {
        (BoardImageKind::Icon, false) => "Upload a picture",
        (BoardImageKind::Icon, true) => "Replace",
        (BoardImageKind::Background, false) => "Upload a background picture",
        (BoardImageKind::Background, true) => "Replace the picture",
    };
    let input_id = format!("board-image-{}", kind.slug());

    let apply = move |url: Option<String>| {
        let mut next = look.peek().clone();
        match kind {
            BoardImageKind::Icon => next.image_url = url,
            BoardImageKind::Background => {
                next.background = match (&url, next.background) {
                    (Some(_), _) => BoardBackground::Image,
                    (None, BoardBackground::Image) => BoardBackground::None,
                    (None, other) => other,
                };
                next.background_url = url;
            }
        }
        look.set(next.clone());
        let mut shared = ctx.board;
        shared.write().look = next;
        my_boards.refresh();
    };

    let pick = move |event: FormEvent| {
        take_picked_files(&event, move |files| {
            let Some(file) = files.into_iter().next() else {
                return;
            };
            if file.size() > POST_IMAGE_MAX_BYTES as u64 {
                upload.fail(format!("That file is too big; pictures can be up to {max_mb} MB."));
                picks += 1;
                return;
            }
            upload.clear();
            let mut apply = apply;
            let call = async move {
                let result = api::boards::upload_board_image(board, kind.slug().to_owned(), file.into()).await;
                picks += 1;
                result
            };
            upload.run_with(call, move |url| apply(Some(url)), failed);
        })
    };
    let remove = move |_| {
        upload.clear();
        let mut apply = apply;
        upload.run_with(api::boards::remove_board_image(board, kind.slug().to_owned()), move |()| apply(None), failed);
    };

    rsx! {
        div { class: "bs-upload",
            label { class: "button button-ghost button-small bs-upload-button", r#for: "{input_id}",
                Icon { paths: icon::IMAGE, size: 14 }
                if upload.busy() { "Uploading…" } else { "{label}" }
            }
            input {
                key: "{picks}",
                id: "{input_id}",
                class: "bs-file",
                r#type: "file",
                accept: "image/jpeg,image/png,image/webp,image/gif",
                disabled: upload.busy(),
                onchange: pick,
            }
            if has {
                button { class: "button button-ghost button-small", r#type: "button", disabled: upload.busy(), onclick: remove, "Remove" }
            }
            span { class: "form-hint bs-upload-hint", "JPEG, PNG, WebP or GIF, up to {max_mb} MB." }
        }
    }
}
