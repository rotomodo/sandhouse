//! Labels, Linear style: colored chips on rows, cards and an item's page;
//! the picker that puts them on an item (`LabelSelect`, which can also make
//! a new one from what's typed); and the dialog where editors rename,
//! recolor and delete a todo board's (`LabelsDialog`).

use dioxus::prelude::*;
use uuid::Uuid;

use super::{ItemsCtx, use_items};
use crate::{
    components::{
        Dropdown, DropdownAction, DropdownLabel, DropdownToggle, ErrorLine, PopoverDialog,
        icon::{self, Icon},
    },
    error_text,
};
use models::work_item::{Label, LabelColor, LabelInput};

/// The dialog's id; one per page.
pub(super) const DIALOG: &str = "wi-labels";

/// A label as a small colored chip: its dot and name.
#[component]
pub(in crate::pages::board) fn LabelChip(label: Label) -> Element {
    rsx! {
        span { class: "wi-label wi-label-{label.color.slug()}", title: "{label.name}",
            span { class: "wi-label-dot", "aria-hidden": "true" }
            span { class: "wi-label-name", "{label.name}" }
        }
    }
}

/// `ids`' labels, in the order the todo board lists them (by name).
pub(in crate::pages::board) fn labels_of(labels: &[Label], ids: &[Uuid]) -> Vec<Label> {
    labels.iter().filter(|label| ids.contains(&label.id)).cloned().collect()
}

/// Makes label `name` on todo board `space`, in the next color round the
/// palette, and returns the todo board's labels and the new one's id.
pub(in crate::pages::board) async fn create_label(
    board: Uuid,
    space: Uuid,
    name: String,
    taken: usize,
) -> Result<(Vec<Label>, Uuid), String> {
    let input = LabelInput { name, color: LabelColor::next_after(taken) }.trimmed();
    input.validate()?;
    let name = input.name.to_lowercase();
    let labels = api::work_items::create_label(board, space, input).await.map_err(|err| error_text(&err))?;
    let id =
        labels.iter().find(|label| label.name.to_lowercase() == name).map(|label| label.id).ok_or("it vanished")?;
    Ok((labels, id))
}

/// An item's labels as a pill: their chips (or a tag, with none) opening a
/// menu where each can be ticked on or off, found by typing, and a new one
/// made from what's typed. `labels` are its todo board's; `on_labels` takes
/// them as they are after one's made here.
#[component]
pub(in crate::pages::board) fn LabelSelect(
    board: Uuid,
    space: Uuid,
    value: Vec<Uuid>,
    labels: Vec<Label>,
    onchange: EventHandler<Vec<Uuid>>,
    on_labels: EventHandler<Vec<Label>>,
    /// The item's number, for the menu's name in a list of many.
    number: Option<i32>,
    /// Just the chips, and nothing at all with none (on rows and cards).
    #[props(default)]
    compact: bool,
) -> Element {
    let mut query = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let chosen = labels_of(&labels, &value);
    let typed = query.read().trim().to_owned();
    let lower = typed.to_lowercase();
    let found: Vec<Label> =
        labels.iter().filter(|label| lower.is_empty() || label.name.to_lowercase().contains(&lower)).cloned().collect();
    let exact = labels.iter().any(|label| label.name.to_lowercase() == lower);
    let id = match number {
        Some(number) => format!("wi-labels-{number}"),
        None => "wi-labels-menu".to_owned(),
    };
    let names = if chosen.is_empty() {
        "None".to_owned()
    } else {
        chosen.iter().map(|label| label.name.as_str()).collect::<Vec<_>>().join(", ")
    };
    let label = match number {
        Some(number) => format!("Labels of #{number}: {names}"),
        None => format!("Labels: {names}"),
    };
    let toggle = use_callback({
        let value = value.clone();
        move |id: Uuid| {
            let mut next = value.clone();
            match next.iter().position(|other| *other == id) {
                Some(at) => {
                    next.remove(at);
                }
                None => next.push(id),
            }
            onchange.call(next);
        }
    });
    let create = use_callback({
        let value = value.clone();
        let taken = labels.len();
        move |_: ()| {
            let name = query.read().trim().to_owned();
            if name.is_empty() || busy() {
                return;
            }
            busy.set(true);
            let value = value.clone();
            spawn(async move {
                match create_label(board, space, name, taken).await {
                    Ok((labels, id)) => {
                        on_labels.call(labels);
                        let mut next = value;
                        next.push(id);
                        onchange.call(next);
                        query.set(String::new());
                        error.set(None);
                    }
                    Err(err) => error.set(Some(err)),
                }
                busy.set(false);
            });
        }
    });
    if compact && chosen.is_empty() {
        return rsx! {};
    }
    let first = found.first().map(|label| label.id);
    let exact_id = found.iter().find(|label| label.name.to_lowercase() == lower).map(|label| label.id);

    rsx! {
        Dropdown {
            id,
            class: if compact { "wi-pill wi-pill-labels wi-pill-labels-compact" } else { "wi-pill wi-pill-labels" },
            label,
            trigger: rsx! {
                if chosen.is_empty() {
                    Icon { paths: icon::TAG, size: 14 }
                    span { class: "wi-pill-text", "No labels" }
                } else {
                    for label in chosen.clone() {
                        LabelChip { key: "{label.id}", label }
                    }
                }
            },
            input {
                class: "input wi-labels-search",
                r#type: "text",
                value: "{query}",
                placeholder: if labels.is_empty() { "New label name" } else { "Find or add a label" },
                maxlength: LabelInput::MAX_NAME as i64,
                "aria-label": "Find or add a label",
                oninput: move |event| query.set(event.value()),
                onkeydown: {
                    let typed = typed.clone();
                    move |event: KeyboardEvent| {
                        if event.key() == Key::Named(NamedKey::Enter) {
                            event.prevent_default();
                            match (exact_id, first) {
                                // One by that name: tick it.
                                (Some(id), _) => {
                                    toggle(id);
                                    query.set(String::new());
                                }
                                (None, _) if !typed.is_empty() => create(()),
                                (None, Some(id)) => toggle(id),
                                _ => {}
                            }
                        }
                    }
                },
            }
            if !found.is_empty() {
                DropdownLabel { "Labels" }
            }
            for found_label in found {
                DropdownToggle {
                    key: "{found_label.id}",
                    on: value.contains(&found_label.id),
                    onclick: {
                        let id = found_label.id;
                        move |_| toggle(id)
                    },
                    span { class: "wi-label-dot wi-label-{found_label.color.slug()}", "aria-hidden": "true" }
                    span { class: "dropdown-item-text", "{found_label.name}" }
                }
            }
            if !typed.is_empty() && !exact {
                DropdownToggle { on: false, onclick: move |_| create(()),
                    Icon { paths: icon::PLUS, size: 16 }
                    span { class: "dropdown-item-text",
                        if busy() { "Adding…" } else { "Add “{typed}”" }
                    }
                }
            }
            ErrorLine { error: error(), class: "wi-quick-error wi-labels-error" }
            if try_use_context::<ItemsCtx>().is_some_and(|ctx| ctx.can_edit) {
                DropdownAction { onclick: move |_| crate::components::popover::show(DIALOG),
                    Icon { paths: icon::GEAR, size: 16 }
                    span { class: "dropdown-item-text", "Manage labels…" }
                }
            }
        }
    }
}

impl ItemsCtx {
    /// Saves a label's name and color, and takes in the list the server
    /// sends back.
    async fn save_label(mut self, id: Uuid, input: LabelInput) -> Result<(), String> {
        let input = input.trimmed();
        input.validate()?;
        let saved = api::work_items::update_label(self.board, id, input).await.map_err(|err| error_text(&err))?;
        self.labels.set(saved);
        Ok(())
    }

    /// Deletes a label, and takes it off the items here too.
    async fn delete_label(mut self, id: Uuid) -> Result<(), String> {
        let left = api::work_items::delete_label(self.board, id).await.map_err(|err| error_text(&err))?;
        self.labels.set(left);
        for item in self.items.write().iter_mut() {
            item.labels.retain(|label| *label != id);
        }
        self.filters.write().labels.retain(|label| *label != id);
        Ok(())
    }

    /// Adds a label from the dialog.
    async fn add_label(mut self, name: String) -> Result<(), String> {
        let taken = self.labels.peek().len();
        let (labels, _) = create_label(self.board, self.space, name, taken).await?;
        self.labels.set(labels);
        Ok(())
    }
}

/// The todo board's labels: add, rename, recolor, delete.
#[component]
pub(super) fn LabelsDialog() -> Element {
    let ctx = use_items();
    let labels = ctx.labels.read().clone();
    let items = ctx.items.read().clone();
    let mut draft = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);

    let add = move |event: FormEvent| {
        event.prevent_default();
        let name = draft.read().trim().to_owned();
        if name.is_empty() || busy() {
            return;
        }
        busy.set(true);
        spawn(async move {
            match ctx.add_label(name).await {
                Ok(()) => {
                    draft.set(String::new());
                    error.set(None);
                }
                Err(err) => error.set(Some(err)),
            }
            busy.set(false);
        });
    };

    rsx! {
        PopoverDialog { id: DIALOG, class: "space-dialog wi-labels-dialog", title: "Labels",
            if !labels.is_empty() {
                ul { class: "wi-labels-list",
                    for label in labels {
                        LabelRow {
                            key: "{label.id}",
                            uses: items.iter().filter(|item| item.labels.contains(&label.id)).count(),
                            label,
                        }
                    }
                }
            }
            form { class: "wi-labels-add", onsubmit: add,
                input {
                    class: "input",
                    r#type: "text",
                    value: "{draft}",
                    placeholder: "New label",
                    maxlength: LabelInput::MAX_NAME as i64,
                    "aria-label": "New label",
                    oninput: move |event| draft.set(event.value()),
                }
                button { class: "button button-primary button-small", r#type: "submit", disabled: busy(),
                    Icon { paths: icon::PLUS, size: 16 }
                    if busy() { "Adding…" } else { "Add" }
                }
            }
            ErrorLine { error: error(), class: "wi-quick-error" }
        }
    }
}

/// A label in the dialog: its color (a menu of them), its name (a box that
/// saves on leaving it), how many items carry it, and Delete (which asks
/// first).
#[component]
fn LabelRow(label: Label, uses: usize) -> Element {
    let ctx = use_items();
    let id = label.id;
    let mut name = use_signal(|| label.name.clone());
    let mut asking = use_signal(|| false);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let color = label.color;
    let saved_name = label.name.clone();

    let save = move |input: LabelInput| {
        spawn(async move {
            if let Err(err) = ctx.save_label(id, input).await {
                error.set(Some(err));
            } else {
                error.set(None);
            }
        });
    };

    rsx! {
        li { class: "wi-labels-row",
            Dropdown {
                id: format!("wi-label-color-{id}"),
                class: "wi-label-swatch-button",
                label: format!("Color of “{}”: {}", label.name, color.label()),
                trigger: rsx! { span { class: "wi-label-dot wi-label-{color.slug()}" } },
                for choice in LabelColor::ALL {
                    crate::components::DropdownItem {
                        key: "{choice.slug()}",
                        selected: choice == color,
                        onclick: {
                            move |_| {
                                if choice != color {
                                    save(LabelInput { name: name.peek().clone(), color: choice });
                                }
                            }
                        },
                        span { class: "wi-label-dot wi-label-{choice.slug()}", "aria-hidden": "true" }
                        span { class: "dropdown-item-text", "{choice.label()}" }
                    }
                }
            }
            input {
                class: "input wi-labels-name",
                r#type: "text",
                value: "{name}",
                maxlength: LabelInput::MAX_NAME as i64,
                "aria-label": "Name of “{label.name}”",
                oninput: move |event| name.set(event.value()),
                onkeydown: move |event| {
                    if event.key() == Key::Named(NamedKey::Enter) {
                        event.prevent_default();
                        document::eval("document.activeElement?.blur()");
                    }
                },
                onblur: {
                    move |_| {
                        let typed = name.read().trim().to_owned();
                        if typed.is_empty() {
                            name.set(saved_name.clone());
                        } else if typed != saved_name {
                            save(LabelInput { name: typed, color });
                        }
                    }
                },
            }
            span { class: "wi-labels-uses", if uses == 1 { "1 item" } else { "{uses} items" } }
            if asking() {
                button {
                    class: "button button-danger button-small",
                    r#type: "button",
                    disabled: busy(),
                    onclick: move |_| {
                        busy.set(true);
                        spawn(async move {
                            if let Err(err) = ctx.delete_label(id).await {
                                error.set(Some(err));
                                asking.set(false);
                            }
                            busy.set(false);
                        });
                    },
                    if busy() { "Deleting…" } else { "Delete" }
                }
                button { class: "button button-ghost button-small", r#type: "button", onclick: move |_| asking.set(false), "Cancel" }
            } else {
                button {
                    class: "wi-icon-button wi-delete",
                    r#type: "button",
                    title: "Delete “{label.name}”",
                    "aria-label": "Delete “{label.name}”",
                    onclick: move |_| asking.set(true),
                    Icon { paths: icon::TRASH, size: 14 }
                }
            }
            ErrorLine { error: error(), class: "wi-quick-error" }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn label(n: u128, name: &str) -> Label {
        Label { id: Uuid::from_u128(n), space_id: Uuid::nil(), name: name.into(), color: LabelColor::Red }
    }

    #[test]
    fn an_items_labels_keep_the_boards_order() {
        let labels = [label(1, "Bug"), label(2, "Design"), label(3, "Docs")];
        let names: Vec<String> =
            labels_of(&labels, &[Uuid::from_u128(3), Uuid::from_u128(1)]).into_iter().map(|label| label.name).collect();
        assert_eq!(names, ["Bug", "Docs"]);
        assert!(labels_of(&labels, &[Uuid::from_u128(9)]).is_empty());
    }
}
