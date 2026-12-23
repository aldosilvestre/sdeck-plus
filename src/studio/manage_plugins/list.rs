//! The list page: what is wrong, one card per plugin, and the skipped folders.

use super::{
    details_key, switch_key, Inner, Page, PluginEntry, PluginIntent, PluginsData, PresetEntry,
    PresetOutcome, KEY, SKIPPED,
};
use crate::plugin_ui::{presets, remove};
use crate::ui::overlay::{Note, Tone};
use gtk::{pango, prelude::*, Box as GtkBox, Button, Image, Label, Orientation};
use std::rc::Rc;

/// What a disabled plugin's card says.
const TRUST_NOTE: &str = "Only enable plugins you trust.";

pub(super) fn build(inner: &Rc<Inner>, data: &PluginsData, body: &GtkBox) {
    for problem in &data.problems {
        body.append(&Note::new(Tone::Error, None, problem).root);
    }
    if data.plugins.is_empty() {
        body.append(&empty(data));
    }
    for plugin in &data.plugins {
        body.append(&card(inner, plugin, data.removable));
    }
    if !data.skipped.is_empty() {
        body.append(&skipped_row(inner, data.skipped.len()));
    }
}

/// Text that wraps to the width it is given instead of asking for more.
pub(super) fn text(content: &str, class: &str) -> Label {
    let label = Label::new(Some(content));
    label.set_xalign(0.0);
    label.set_wrap(true);
    label.set_wrap_mode(pango::WrapMode::WordChar);
    label.set_max_width_chars(32);
    label.set_hexpand(true);
    label.add_css_class(class);
    label
}

/// One line that is cut rather than widening the popover; the tooltip has it whole.
fn cut(content: &str) -> Label {
    let label = Label::new(Some(content));
    label.set_xalign(0.0);
    label.set_hexpand(true);
    label.set_ellipsize(pango::EllipsizeMode::End);
    label.set_max_width_chars(16);
    label
}

fn empty(data: &PluginsData) -> GtkBox {
    let empty = GtkBox::new(Orientation::Vertical, 6);
    empty.add_css_class("manage-empty");
    let icon = Image::from_icon_name("application-x-addon-symbolic");
    icon.set_pixel_size(28);
    icon.set_accessible_role(gtk::AccessibleRole::Presentation);
    empty.append(&icon);
    let title = Label::new(Some("No plugins yet"));
    title.add_css_class("manage-empty-title");
    empty.append(&title);
    let hint = match &data.root {
        Some(root) => format!(
            "Use Add plugin\u{2026}, or copy a plugin folder into {root} and use Update plugins."
        ),
        None => "Use Add plugin\u{2026} to add one.".to_owned(),
    };
    let hint = text(&hint, "helper");
    hint.set_xalign(0.5);
    hint.set_justify(gtk::Justification::Center);
    empty.append(&hint);
    empty
}

/// A quiet 28px icon button of a card: `tooltip` explains it, `name` is its accessible name.
fn tool(icon: &str, tooltip: &str, name: &str) -> Button {
    let button = Button::from_icon_name(icon);
    button.add_css_class("flat");
    button.add_css_class("plugin-tool");
    button.set_valign(gtk::Align::Center);
    button.set_tooltip_text(Some(tooltip));
    button.update_property(&[gtk::accessible::Property::Label(name)]);
    button
}

fn on_click(inner: &Rc<Inner>, button: &Button, action: impl Fn(&Rc<Inner>) + 'static) {
    let weak = Rc::downgrade(inner);
    button.connect_clicked(move |_| {
        if let Some(inner) = weak.upgrade() {
            action(&inner);
        }
    });
}

/// A plugin: its name, the control row (switch, state, Details, Remove), the trust note while it
/// is off and its presets.
fn card(inner: &Rc<Inner>, plugin: &PluginEntry, removable: bool) -> GtkBox {
    let lacks = plugin.lacks_a_required_command();
    let mut name = plugin.name.clone();
    if !plugin.enabled {
        name.push_str(", off");
    }
    if lacks {
        name.push_str(", a required command is missing");
    }
    let card = GtkBox::builder()
        .orientation(Orientation::Vertical)
        .spacing(4)
        .accessible_role(gtk::AccessibleRole::Group)
        .build();
    card.add_css_class("manage-plugin");
    card.update_property(&[gtk::accessible::Property::Label(&name)]);
    card.append(&title(plugin, lacks));
    card.append(&controls(inner, plugin, removable, lacks));
    if !plugin.enabled {
        card.append(&text(TRUST_NOTE, "manage-muted"));
    }
    if !plugin.presets.is_empty() {
        let group = text(presets::BINDINGS, "manage-group");
        card.append(&group);
        for preset in &plugin.presets {
            card.append(&preset_row(inner, plugin, preset));
        }
    }
    card
}

fn title(plugin: &PluginEntry, lacks: bool) -> GtkBox {
    let title = GtkBox::new(Orientation::Horizontal, 8);
    let initial: String = plugin
        .name
        .chars()
        .next()
        .map(|first| first.to_uppercase().collect())
        .unwrap_or_default();
    let tile = Label::builder()
        .label(initial)
        .valign(gtk::Align::Center)
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    tile.add_css_class("manage-plugin-tile");
    title.append(&tile);
    let name = cut(&plugin.name);
    name.add_css_class("manage-plugin-name");
    name.set_tooltip_text(Some(&plugin.name));
    title.append(&name);
    if lacks {
        let missing: Vec<String> = plugin
            .requirements
            .iter()
            .filter(|entry| entry.missing && !entry.requirement.optional)
            .map(|entry| super::pages::requirement_name(&entry.requirement))
            .collect();
        let noun = if missing.len() == 1 {
            "command"
        } else {
            "commands"
        };
        let mark = Image::from_icon_name("dialog-warning-symbolic");
        mark.add_css_class("plugin-warning-mark");
        mark.set_tooltip_text(Some(&format!(
            "Missing {noun}: {}. Open Details to see the requirements.",
            missing.join(", ")
        )));
        title.append(&mark);
    }
    title
}

fn controls(inner: &Rc<Inner>, plugin: &PluginEntry, removable: bool, lacks: bool) -> GtkBox {
    let controls = GtkBox::new(Orientation::Horizontal, 6);
    let switch = gtk::Switch::new();
    // Set before connecting: showing what is so is not a change.
    switch.set_active(plugin.enabled);
    switch.set_valign(gtk::Align::Center);
    switch.set_widget_name(&switch_key(&plugin.id));
    switch.set_tooltip_text(Some(if plugin.enabled {
        "On: its actions can run. Click to turn it off."
    } else {
        "Off: nothing of it runs. Click to turn it on."
    }));
    switch.update_property(&[gtk::accessible::Property::Label(&format!(
        "Enable {}",
        plugin.name
    ))]);
    let (weak, id) = (Rc::downgrade(inner), plugin.id.clone());
    switch.connect_active_notify(move |switch| {
        if let Some(inner) = weak.upgrade() {
            (inner.emit)(PluginIntent::SetEnabled {
                id: id.clone(),
                enabled: switch.is_active(),
            });
        }
    });
    controls.append(&switch);
    // The switch already tells assistive technology its state.
    let state = Label::builder()
        .label(if plugin.enabled { "On" } else { "Off" })
        .xalign(0.0)
        .hexpand(true)
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    state.add_css_class("plugin-state");
    if !plugin.enabled {
        state.add_css_class("off");
    }
    controls.append(&state);

    let mut name = format!("Details of {}", plugin.name);
    if lacks {
        name.push_str(", a required command is missing");
    }
    let details = tool(
        "help-about-symbolic",
        "Details\nSafety, version, folder and requirements.",
        &name,
    );
    if lacks {
        details.add_css_class("plugin-warning");
    }
    let key = details_key(&plugin.id);
    details.set_widget_name(&key);
    let id = plugin.id.clone();
    on_click(inner, &details, move |inner| {
        inner.go_to(Page::Details(id.clone()), key.clone());
    });
    controls.append(&details);

    if removable {
        let remove = tool(
            "user-trash-symbolic",
            &format!(
                "{}\nDeletes this plugin, its config folder and every binding that uses it, on every Stream Deck. You confirm first.",
                remove::REMOVE
            ),
            &format!("Remove plugin {}", plugin.name),
        );
        remove.add_css_class("destructive-action");
        remove.set_widget_name(&format!("{KEY}remove:{}", plugin.id));
        let id = plugin.id.clone();
        on_click(inner, &remove, move |inner| {
            inner.close_and_emit(PluginIntent::Remove { id: id.clone() });
        });
        controls.append(&remove);
    }
    controls
}

/// A preset: its name and Apply…, both leading to its page. Apply… is insensitive when the
/// preset cannot be applied now; the page says why in words.
fn preset_row(inner: &Rc<Inner>, plugin: &PluginEntry, preset: &PresetEntry) -> GtkBox {
    let row = GtkBox::new(Orientation::Horizontal, 6);
    row.add_css_class("manage-preset");
    if !plugin.enabled {
        row.add_css_class("off");
    }
    let icon = Image::from_icon_name("view-grid-symbolic");
    icon.add_css_class("plugin-binding-icon");
    icon.set_accessible_role(gtk::AccessibleRole::Presentation);
    row.append(&icon);

    let lacking = match &preset.outcome {
        PresetOutcome::Lacks { model, .. } => Some(model.as_str()),
        PresetOutcome::Creates(_) | PresetOutcome::Failed(_) => None,
    };
    let name = Button::new();
    name.set_child(Some(&cut(&preset.name)));
    name.add_css_class("flat");
    name.add_css_class("manage-preset-name");
    name.set_hexpand(true);
    let (tooltip, accessible) = match lacking {
        Some(model) => {
            row.add_css_class("unavailable");
            (
                format!("Not available on the {model}"),
                format!("{}, not available on the {model}", preset.name),
            )
        }
        None => ("What it binds".to_owned(), preset.name.clone()),
    };
    name.set_tooltip_text(Some(&tooltip));
    name.update_property(&[gtk::accessible::Property::Label(&accessible)]);

    // A control the model lacks is permanent, so it is told before the plugin being off.
    let blocked = match &preset.outcome {
        PresetOutcome::Lacks { reason, .. } | PresetOutcome::Failed(reason) => {
            Some(reason.as_str())
        }
        PresetOutcome::Creates(_) => (!plugin.enabled).then_some(presets::ENABLE_TO_APPLY),
    };
    let apply = Button::with_label(presets::APPLY);
    apply.add_css_class("manage-apply");
    apply.set_valign(gtk::Align::Center);
    apply.set_tooltip_text(Some(&match blocked {
        Some(reason) => reason.to_owned(),
        None => format!(
            "{}\nCreates new pages with these bindings. You confirm first.",
            presets::APPLY
        ),
    }));
    apply.update_property(&[gtk::accessible::Property::Label(&format!(
        "Apply preset {}",
        preset.name
    ))]);
    apply.set_sensitive(blocked.is_none());

    for (button, kind) in [(&name, "preset"), (&apply, "apply")] {
        let key = format!("{KEY}{kind}:{}:{}", plugin.id, preset.id);
        button.set_widget_name(&key);
        let page = Page::Preset {
            plugin: plugin.id.clone(),
            preset: preset.id.clone(),
        };
        on_click(inner, button, move |inner| {
            inner.go_to(page.clone(), key.clone());
        });
        row.append(button);
    }
    row
}

/// The one row standing for every skipped folder.
fn skipped_row(inner: &Rc<Inner>, count: usize) -> Button {
    let title = super::pages::skipped_title(count);
    let line = GtkBox::new(Orientation::Horizontal, 8);
    let warning = Image::from_icon_name("dialog-warning-symbolic");
    warning.add_css_class("plugin-warning-mark");
    line.append(&warning);
    line.append(&cut(&title));
    line.append(&Image::from_icon_name("go-next-symbolic"));
    let row = Button::new();
    row.set_child(Some(&line));
    row.add_css_class("flat");
    row.add_css_class("manage-skipped");
    row.set_widget_name(SKIPPED);
    row.set_tooltip_text(Some(if count == 1 {
        "Show why it was skipped"
    } else {
        "Show why they were skipped"
    }));
    row.update_property(&[gtk::accessible::Property::Label(&title)]);
    on_click(inner, &row, |inner| {
        inner.go_to(Page::Skipped, SKIPPED.to_owned());
    });
    row
}
