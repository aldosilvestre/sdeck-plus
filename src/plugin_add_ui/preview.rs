//! The preview card of a valid candidate: what the plugin offers, shown before anything is
//! installed.
use super::{chip, clean, flowing, icon_chip, messages::format_size, TEXT_CHARS};
use crate::plugin_ui::control_name;
use gtk::{prelude::*, Box as GtkBox, Label, Orientation};
use sdeck_plus::plugins::{PluginPreview, PluginSource};

/// A collapsible block of the preview card: a title with a count pill over its content.
fn section(title: &str, count: &str, expanded: bool, content: &GtkBox) -> gtk::Expander {
    let heading = GtkBox::new(Orientation::Horizontal, 8);
    let name = Label::new(Some(title));
    name.add_css_class("plugin-section-title");
    let pill = Label::new(Some(count));
    pill.add_css_class("plugin-count");
    heading.append(&name);
    heading.append(&pill);
    content.set_margin_top(4);
    let expander = gtk::Expander::builder()
        .label_widget(&heading)
        .child(content)
        .expanded(expanded)
        .build();
    expander.add_css_class("plugin-section");
    expander.update_property(&[gtk::accessible::Property::Label(&format!(
        "{title}, {count}"
    ))]);
    expander
}

fn stat(name: &str, value: &Label) -> GtkBox {
    let cell = GtkBox::new(Orientation::Vertical, 2);
    cell.add_css_class("plugin-stat");
    let caption = Label::builder().label(name).xalign(0.0).build();
    caption.add_css_class("plugin-stat-name");
    value.set_xalign(0.0);
    cell.append(&caption);
    cell.append(value);
    cell
}

fn action_rows(preview: &PluginPreview) -> GtkBox {
    let rows = GtkBox::new(Orientation::Vertical, 0);
    rows.add_css_class("plugin-rows");
    for action in &preview.actions {
        let row = GtkBox::new(Orientation::Vertical, 2);
        row.add_css_class("plugin-row");
        let line = GtkBox::new(Orientation::Horizontal, 12);
        let name = flowing(&action.name);
        name.add_css_class("plugin-row-name");
        line.append(&name);
        let controls = GtkBox::new(Orientation::Horizontal, 4);
        controls.set_valign(gtk::Align::Center);
        for control in &action.controls {
            controls.append(&chip(control_name(*control), &["plugin-mono"]));
        }
        line.append(&controls);
        row.append(&line);
        if !action.settings.is_empty() {
            let settings: Vec<String> = action
                .settings
                .iter()
                .map(|s| {
                    format!(
                        "{} ({}{})",
                        s.label,
                        s.kind,
                        if s.required { ", required" } else { "" }
                    )
                })
                .collect();
            let line = flowing(&format!("Settings: {}", settings.join(", ")));
            line.add_css_class("helper");
            row.append(&line);
        }
        rows.append(&row);
    }
    rows
}

/// The requirements list and whether a required command is missing (which opens the section).
fn requirement_rows(preview: &PluginPreview) -> (GtkBox, bool) {
    let rows = GtkBox::new(Orientation::Vertical, 0);
    rows.add_css_class("plugin-rows");
    let mut required_missing = false;
    for entry in &preview.requirements {
        let requirement = &entry.requirement;
        let mut text = format!("{}: {}", requirement.kind.as_str(), requirement.name);
        if let Some(version) = &requirement.version {
            text.push_str(&format!(" {version}"));
        }
        if requirement.optional {
            text.push_str(" (optional)");
        }
        let row = GtkBox::new(Orientation::Horizontal, 12);
        row.add_css_class("plugin-row");
        row.append(&flowing(&text));
        // Only commands are looked up on PATH, so only they can be reported found or missing.
        let status = if requirement.kind.as_str() != "command" {
            let (holder, _) = icon_chip("dialog-information-symbolic", "Not checked", &["dim"]);
            holder.set_tooltip_text(Some("Only commands are looked up on PATH."));
            holder
        } else if !entry.missing {
            icon_chip("object-select-symbolic", "Found", &["ok"]).0
        } else if requirement.optional {
            icon_chip(
                "dialog-information-symbolic",
                "Optional, not found",
                &["dim"],
            )
            .0
        } else {
            if !required_missing {
                // The row the dialog scrolls into view.
                row.add_css_class("plugin-missing-row");
            }
            required_missing = true;
            let (holder, label) = icon_chip(
                "window-close-symbolic",
                &format!("Missing: {}", requirement.name),
                &["bad"],
            );
            label.set_accessible_role(gtk::AccessibleRole::Alert);
            holder
        };
        status.set_valign(gtk::Align::Center);
        row.append(&status);
        rows.append(&row);
    }
    (rows, required_missing)
}

/// The first row of the card that reports a missing required command, if any.
pub(super) fn with_missing_row(root: &impl IsA<gtk::Widget>) -> Option<gtk::Widget> {
    let mut stack = vec![root.as_ref().clone()];
    while let Some(widget) = stack.pop() {
        if widget.has_css_class("plugin-missing-row") {
            return Some(widget);
        }
        let mut child = widget.last_child();
        while let Some(next) = child {
            child = next.prev_sibling();
            stack.push(next);
        }
    }
    None
}

/// What a valid candidate offers, shown before anything is installed.
pub(super) fn preview_card(preview: &PluginPreview) -> GtkBox {
    let card = GtkBox::new(Orientation::Vertical, 12);
    card.add_css_class("card");
    card.add_css_class("plugin-preview");
    card.set_accessible_role(gtk::AccessibleRole::Group);
    card.update_property(&[gtk::accessible::Property::Label("Plugin preview")]);

    let name = clean(&preview.name);
    let letter = name
        .chars()
        .find(|c| !c.is_whitespace())
        .map_or_else(|| "?".to_owned(), |c| c.to_uppercase().collect());
    let tile = Label::new(Some(&letter));
    tile.add_css_class("plugin-monogram");
    tile.set_valign(gtk::Align::Center);
    tile.set_halign(gtk::Align::Center);
    tile.set_accessible_role(gtk::AccessibleRole::Presentation);
    let title = Label::builder()
        .label(&name)
        .xalign(0.0)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .max_width_chars(TEXT_CHARS / 2)
        .tooltip_text(&name)
        .accessible_role(gtk::AccessibleRole::Heading)
        .build();
    title.add_css_class("control-heading");
    let (source_text, source_icon) = match &preview.source {
        PluginSource::Folder(_) => ("Folder", "folder-symbolic"),
        PluginSource::Repository(_) => ("Repository", "folder-remote-symbolic"),
    };
    let meta = GtkBox::new(Orientation::Horizontal, 6);
    meta.add_css_class("plugin-meta");
    // Long values shorten instead of widening the dialog; the full text is the tooltip.
    for text in [
        format!("v{}", preview.version),
        format!("id {}", preview.id),
    ] {
        let label = chip(&text, &["plugin-mono"]);
        label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        label.set_max_width_chars(TEXT_CHARS / 2);
        label.set_tooltip_text(Some(&clean(&text)));
        meta.append(&label);
    }
    meta.append(&icon_chip(source_icon, source_text, &["plugin-pill"]).0);
    let identity = GtkBox::new(Orientation::Vertical, 6);
    identity.set_hexpand(true);
    identity.set_valign(gtk::Align::Center);
    identity.append(&title);
    identity.append(&meta);
    let head = GtkBox::new(Orientation::Horizontal, 14);
    head.append(&tile);
    head.append(&identity);
    card.append(&head);

    let source = clean(&preview.source.to_string());
    let address = flowing(&source);
    address.add_css_class("helper");
    address.set_tooltip_text(Some(&source));
    card.append(&address);

    let stats = GtkBox::new(Orientation::Horizontal, 0);
    stats.set_homogeneous(true);
    stats.add_css_class("plugin-stats");
    stats.set_accessible_role(gtk::AccessibleRole::Group);
    stats.update_property(&[gtk::accessible::Property::Label("At a glance")]);
    let value = |text: &str| {
        let label = Label::new(Some(text));
        label.add_css_class("plugin-stat-value");
        label
    };
    let commit = match &preview.commit {
        Some(commit) => {
            let label = value(&commit.chars().take(10).collect::<String>());
            label.add_css_class("plugin-mono");
            label
        }
        None => {
            let label = value("n/a");
            label.add_css_class("dim");
            label
        }
    };
    stats.append(&stat("Files", &value(&preview.file_count.to_string())));
    stats.append(&stat("Size", &value(&format_size(preview.total_bytes))));
    stats.append(&stat("Commit", &commit));
    stats.append(&stat("Actions", &value(&preview.actions.len().to_string())));
    card.append(&stats);

    // A missing required command is what needs attention, so the actions make room for it.
    let required_missing = preview
        .requirements
        .iter()
        .any(|entry| entry.missing && !entry.requirement.optional);
    card.append(&section(
        "Actions",
        &preview.actions.len().to_string(),
        !required_missing,
        &action_rows(preview),
    ));
    if !preview.requirements.is_empty() {
        let (rows, _) = requirement_rows(preview);
        let commands = preview
            .requirements
            .iter()
            .filter(|entry| entry.requirement.kind.as_str() == "command");
        let total = commands.clone().count();
        let found = commands.filter(|entry| !entry.missing).count();
        let count = if total == 0 {
            "not checked".to_owned()
        } else {
            format!("{found} of {total} found")
        };
        if preview.requirements.iter().any(|entry| entry.missing) {
            let note = flowing(
                "A missing command does not stop the install; the plugin will fail until it is installed.",
            );
            note.add_css_class("helper");
            note.set_margin_top(6);
            let body = GtkBox::new(Orientation::Vertical, 0);
            body.append(&rows);
            body.append(&note);
            card.append(&section("Requirements", &count, required_missing, &body));
        } else {
            card.append(&section("Requirements", &count, false, &rows));
        }
    }
    card
}
