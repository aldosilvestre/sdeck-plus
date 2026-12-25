//! Small widget building blocks of the editor: form rows and pickers, control and event
//! names, and the picture, card, caption and tool button helpers.

use crate::{plugin_ui, ui};
use gtk::{prelude::*, Box as GtkBox, Button, Label, Orientation, Picture};
use sdeck_plus::{
    binding_editor::{ControlKind, EventKind},
    organization::PageNames,
};
use std::rc::Rc;

/// Appends the "Plugin action" choice once; it is always the row after "None".
pub(crate) fn add_plugin_row(picker: &gtk::DropDown) {
    if let Some(model) = picker
        .model()
        .and_then(|model| model.downcast::<gtk::StringList>().ok())
        .filter(|model| model.n_items() == plugin_ui::PLUGIN_PICKER)
    {
        model.append("Plugin action");
    }
}

// Layer names remain lossless in the model/editor; they must not resize the canvas.
pub(crate) fn bound_layer_picker(picker: &gtk::DropDown) {
    let factory = picker_entries(gtk::pango::EllipsizeMode::End, 18, str::to_owned);
    picker.set_factory(Some(&factory));
    picker.set_list_factory(Some(&factory));
}

/// A destination picker: its model holds layer keys, its entries show what `pages` calls them.
/// Set again when the names change. The page's own name ends the text, so a line that is too
/// long loses its middle; the list has room for longer ones than the closed button.
pub(crate) fn bound_page_picker(picker: &gtk::DropDown, pages: &PageNames) {
    let pages = Rc::new(pages.clone());
    let entries = |widest| {
        let pages = pages.clone();
        picker_entries(gtk::pango::EllipsizeMode::Middle, widest, move |key| {
            pages.label(key).to_owned()
        })
    };
    picker.set_factory(Some(&entries(18)));
    picker.set_list_factory(Some(&entries(40)));
}

/// One line per string of a picker's model, as `shown` words it, at most `widest` characters.
fn picker_entries(
    ellipsize: gtk::pango::EllipsizeMode,
    widest: i32,
    shown: impl Fn(&str) -> String + 'static,
) -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(move |_, object| {
        let item = object.downcast_ref::<gtk::ListItem>().unwrap();
        let label = Label::new(None);
        label.set_xalign(0.0);
        label.set_ellipsize(ellipsize);
        label.set_width_chars(14);
        label.set_max_width_chars(widest);
        item.set_child(Some(&label));
    });
    factory.connect_bind(move |_, object| {
        let item = object.downcast_ref::<gtk::ListItem>().unwrap();
        let value = item
            .item()
            .unwrap()
            .downcast::<gtk::StringObject>()
            .unwrap();
        let label = item.child().unwrap().downcast::<Label>().unwrap();
        let text = shown(&value.string());
        label.set_text(&text);
        label.set_tooltip_text(Some(&text));
    });
    factory
}

/// A shortcut modifier as a named toggle; it joins a linked row in the editor.
pub(crate) fn modifier_toggle(name: &str) -> gtk::ToggleButton {
    let toggle = gtk::ToggleButton::with_label(name);
    toggle.set_tooltip_text(Some(&format!("Hold {name} with the key")));
    toggle
}

/// Small section heading inside a form.
pub(crate) fn form_heading(text: &str) -> Label {
    let heading = Label::new(Some(text));
    heading.set_xalign(0.0);
    heading.add_css_class("form-heading");
    heading
}

pub(crate) fn labeled(label: &str, child: &impl IsA<gtk::Widget>) -> GtkBox {
    let row = GtkBox::new(Orientation::Vertical, 4);
    let label = Label::new(Some(label));
    label.set_wrap(true);
    label.set_max_width_chars(32);
    label.add_css_class("muted");
    label.add_css_class("field-label");
    label.set_xalign(0.0);
    label.set_mnemonic_widget(Some(child));
    child
        .as_ref()
        .update_relation(&[gtk::accessible::Relation::LabelledBy(&[label.upcast_ref()])]);
    row.append(&label);
    row.append(child);
    row
}

/// [`replace_string_list`] for a list that changes with every control picked. A drop-down that
/// is never opened keeps every row its list drops, so each change would cost more than the last;
/// detached while its list is rewritten, it starts clean. The selection ends on the first value,
/// as when the rows are replaced one by one.
pub(crate) fn replace_choices(picker: &gtk::DropDown, model: &gtk::StringList, values: &[String]) {
    picker.set_model(None::<&gtk::StringList>);
    replace_string_list(model, values);
    picker.set_model(Some(model));
}

/// Gives `picker`, whose list nobody else reads, the list `labels`: a new one when it differs,
/// since a drop-down that is never opened keeps each row its list drops (see
/// [`replace_string_list`]).
pub(crate) fn set_choices(picker: &gtk::DropDown, labels: &[&str]) {
    let held = picker
        .model()
        .and_downcast::<gtk::StringList>()
        .is_some_and(|model| {
            model.n_items() as usize == labels.len()
                && (0..)
                    .zip(labels)
                    .all(|(index, label)| model.string(index).is_some_and(|held| held == *label))
        });
    if !held {
        picker.set_model(Some(&gtk::StringList::new(labels)));
    }
}

/// Rewrites `model` to hold `values`. A list that holds them already is left alone (every
/// caller sets the selection itself): a drop-down that is never opened keeps each row its list
/// drops, so writing the same rows again and again would cost more every time.
pub(crate) fn replace_string_list(model: &gtk::StringList, values: &[String]) {
    let held = model.n_items() as usize == values.len()
        && (0..).zip(values).all(|(index, value)| {
            model
                .string(index)
                .is_some_and(|held| held == value.as_str())
        });
    if held {
        return;
    }
    while model.n_items() > 0 {
        model.remove(0);
    }
    for value in values {
        model.append(value);
    }
}

pub(crate) fn dropdown_value(model: &gtk::StringList, selected: u32) -> Option<String> {
    model.string(selected).map(|value| value.to_string())
}

pub(crate) fn select_string(model: &gtk::StringList, picker: &gtk::DropDown, value: &str) {
    for index in 0..model.n_items() {
        if model.string(index).as_deref() == Some(value) {
            picker.set_selected(index);
            return;
        }
    }
}

pub(crate) fn select_string_or_first(model: &gtk::StringList, picker: &gtk::DropDown, value: &str) {
    select_string(model, picker, value);
    if picker.selected() >= model.n_items()
        || model.string(picker.selected()).as_deref() != Some(value)
    {
        picker.set_selected(0);
    }
}

/// The one name of a control, on the deck and in the step panel: "Key 1", "Touch section 2".
/// Number 0 of a touch control, or none, is the whole strip.
pub(crate) fn control_name(control: ControlKind, number: Option<u8>) -> String {
    match control {
        ControlKind::Button => format!("Key {}", number.unwrap_or(1)),
        ControlKind::Encoder => format!("Dial {}", number.unwrap_or(1)),
        ControlKind::Touch => match number {
            Some(zone @ 1..) => format!("Touch section {zone}"),
            _ => "Touch strip".into(),
        },
        ControlKind::TouchButton => format!("Touch button {}", number.unwrap_or(1)),
        ControlKind::Window => "Info window".into(),
        ControlKind::Background => "Background".into(),
    }
}

pub(crate) fn control_heading(control: ControlKind, number: Option<u8>) -> String {
    format!("Configuring: {}", control_name(control, number))
}

pub(crate) fn set_selected_control(widgets: &[gtk::Widget], selected_index: usize) {
    for (index, widget) in widgets.iter().enumerate() {
        if index == selected_index {
            widget.add_css_class("control-selected");
        } else {
            widget.remove_css_class("control-selected");
        }
    }
}

pub(crate) fn event_label(event: EventKind) -> &'static str {
    match event {
        EventKind::ButtonPress | EventKind::EncoderPress => "Press",
        EventKind::EncoderClockwise => "Clockwise",
        EventKind::EncoderCounterClockwise => "Counterclockwise",
        EventKind::TouchTap => "Tap",
        EventKind::TouchPress => "Press and hold",
        EventKind::TouchFlick => "Generic swipe/flick",
        EventKind::TouchSwipeLeft => "Swipe left",
        EventKind::TouchSwipeRight => "Swipe right",
        EventKind::TouchSwipeUp => "Swipe up",
        EventKind::TouchSwipeDown => "Swipe down",
        EventKind::Display => "Display",
    }
}

pub(crate) fn event_from_label(label: &str) -> EventKind {
    match label {
        "Display" => EventKind::Display,
        "Clockwise" => EventKind::EncoderClockwise,
        "Counterclockwise" => EventKind::EncoderCounterClockwise,
        "Tap" => EventKind::TouchTap,
        "Press and hold" => EventKind::TouchPress,
        "Generic swipe/flick" => EventKind::TouchFlick,
        "Swipe left" => EventKind::TouchSwipeLeft,
        "Swipe right" => EventKind::TouchSwipeRight,
        "Swipe up" => EventKind::TouchSwipeUp,
        "Swipe down" => EventKind::TouchSwipeDown,
        "Press" => EventKind::ButtonPress,
        _ => EventKind::ButtonPress,
    }
}

// GTK's cover fit mirrors the device's aspect-preserving center crop.
pub(crate) fn artwork_picture() -> Picture {
    let picture = Picture::new();
    picture.set_can_shrink(true);
    picture.set_hexpand(true);
    picture.set_vexpand(true);
    picture.set_content_fit(gtk::ContentFit::Cover);
    picture
}

pub(crate) fn card() -> GtkBox {
    let panel = GtkBox::new(Orientation::Vertical, 4);
    panel.add_css_class("card");
    panel
}

/// The caption label inside a stack-switcher button.
pub(crate) fn descendant_label(widget: &gtk::Widget) -> Option<Label> {
    if let Ok(label) = widget.clone().downcast::<Label>() {
        return Some(label);
    }
    let mut child = widget.first_child();
    while let Some(next) = child {
        if let Some(found) = descendant_label(&next) {
            return Some(found);
        }
        child = next.next_sibling();
    }
    None
}

/// The visible caption and the tooltip identify the same action.
pub(crate) fn binding_tool(icon: &str, name: &str, explanation: &str) -> Button {
    let button = ui::button(icon, name);
    button.set_tooltip_text(Some(&format!("{name}\n{explanation}")));
    button
}
