//! The other pages of the popover: a plugin's details, a preset and the skipped folders. Each
//! fills the body and returns its heading; `None` when what it was about is gone.

use super::list::text;
use super::{PluginEntry, PluginsData, PresetEntry, PresetOutcome, RequirementEntry};
use crate::plugin_ui::{presets, UNTRUSTED_WARNING};
use crate::ui::overlay::{Note, Tone};
use gtk::{prelude::*, Box as GtkBox, Label, Orientation};
use sdeck_plus::plugins::{Requirement, RequirementKind};

pub(super) struct Heading {
    pub(super) title: String,
    pub(super) subtitle: Option<String>,
    /// Whether the page's Apply can be used; `None` on a page without it.
    pub(super) apply: Option<bool>,
}

fn find<'a>(data: &'a PluginsData, id: &str) -> Option<&'a PluginEntry> {
    data.plugins.iter().find(|plugin| plugin.id == id)
}

/// A requirement's name with its version, as in "relayd >= 2.1".
pub(super) fn requirement_name(requirement: &Requirement) -> String {
    match &requirement.version {
        Some(version) => format!("{} {version}", requirement.name),
        None => requirement.name.clone(),
    }
}

/// The untrusted-code warning, the version, ID and folders, and every declared requirement with
/// whether it was found.
pub(super) fn details(data: &PluginsData, id: &str, body: &GtkBox) -> Option<Heading> {
    let plugin = find(data, id)?;
    let warning = Note::new(Tone::Warning, None, UNTRUSTED_WARNING);
    warning.icon.set_icon_name(Some("security-high-symbolic"));
    body.append(&warning.root);

    let facts = gtk::Grid::new();
    facts.set_column_spacing(8);
    facts.set_row_spacing(6);
    // Paths are set in monospace.
    let rows = [
        ("Version", Some(&plugin.version), "manage-fact"),
        ("ID", Some(&plugin.id), "manage-fact"),
        ("Folder", plugin.folder.as_ref(), "manage-path"),
        (
            "Config folder",
            plugin.config_folder.as_ref(),
            "manage-path",
        ),
    ];
    for (row, (key, value, class)) in (0..).zip(rows) {
        let Some(value) = value else { continue };
        let key = Label::new(Some(key));
        key.set_xalign(0.0);
        key.set_valign(gtk::Align::Start);
        key.add_css_class("manage-muted");
        facts.attach(&key, 0, row, 1, 1);
        facts.attach(&text(value, class), 1, row, 1, 1);
    }
    body.append(&facts);

    if !plugin.requirements.is_empty() {
        body.append(&gtk::Separator::new(Orientation::Horizontal));
        body.append(&text("Requirements", "manage-heading"));
        let list = GtkBox::new(Orientation::Vertical, 10);
        for entry in &plugin.requirements {
            list.append(&requirement(entry));
        }
        body.append(&list);
    }
    Some(Heading {
        title: plugin.name.clone(),
        subtitle: Some("Plugin details".to_owned()),
        apply: None,
    })
}

/// Its name and version, Found / Missing / Optional, not found / Not checked (only commands are
/// looked up), its kind, how to fix a missing required command, and its description as the
/// row's tooltip.
fn requirement(entry: &RequirementEntry) -> GtkBox {
    let requirement = &entry.requirement;
    let row = GtkBox::new(Orientation::Vertical, 2);
    row.set_tooltip_text(requirement.description.as_deref());
    let line = GtkBox::new(Orientation::Horizontal, 8);
    line.append(&text(&requirement_name(requirement), "manage-requirement"));
    let command = requirement.kind == RequirementKind::Command;
    let (words, tone) = match (command, entry.missing, requirement.optional) {
        (false, ..) => ("Not checked", "unchecked"),
        (true, false, _) => ("Found", "found"),
        (true, true, true) => ("Optional, not found", "unchecked"),
        (true, true, false) => ("Missing", "missing"),
    };
    let status = Label::new(Some(words));
    status.add_css_class("manage-pill");
    status.add_css_class(tone);
    status.set_valign(gtk::Align::Start);
    if !command {
        status.set_tooltip_text(Some("Only commands are looked up on PATH."));
    }
    line.append(&status);
    row.append(&line);
    let mut kind = capitalized(requirement.kind.as_str());
    if requirement.optional {
        kind.push_str(" \u{b7} optional");
    }
    row.append(&text(&kind, "manage-kind"));
    if tone == "missing" {
        row.append(&text(
            "Not found on PATH. Install it, then press Update plugins.",
            "manage-muted",
        ));
    }
    row
}

fn capitalized(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// A preset: its description, what applying it creates or why it cannot, and every merge and
/// binding. The page's Apply is the only confirmation.
pub(super) fn preset(
    data: &PluginsData,
    plugin: &str,
    preset: &str,
    body: &GtkBox,
) -> Option<Heading> {
    let plugin = find(data, plugin)?;
    let preset: &PresetEntry = plugin.presets.iter().find(|entry| entry.id == preset)?;
    if let Some(description) = &preset.description {
        body.append(&text(description, "manage-fact"));
    }
    let note = |tone, words: &str| body.append(&Note::new(tone, None, words).root);
    let apply = match &preset.outcome {
        PresetOutcome::Lacks { reason, .. } => {
            note(Tone::Warning, reason);
            false
        }
        PresetOutcome::Failed(reason) => {
            note(Tone::Error, reason);
            false
        }
        PresetOutcome::Creates(sentence) => {
            note(Tone::Info, sentence);
            if !plugin.enabled {
                note(Tone::Warning, presets::ENABLE_TO_APPLY);
            }
            plugin.enabled
        }
    };
    let binds = GtkBox::new(Orientation::Vertical, 2);
    binds.append(&text("It binds:", "manage-muted"));
    for line in &preset.binds {
        binds.append(&text(&format!("\u{2022} {line}"), "manage-fact"));
    }
    body.append(&binds);
    Some(Heading {
        title: preset.name.clone(),
        subtitle: Some(format!("Preset of {}", plugin.name)),
        apply: Some(apply),
    })
}

/// "1 plugin folder skipped".
pub(super) fn skipped_title(count: usize) -> String {
    if count == 1 {
        "1 plugin folder skipped".to_owned()
    } else {
        format!("{count} plugin folders skipped")
    }
}

/// Every skipped folder with why it was skipped, and what to do.
pub(super) fn skipped(data: &PluginsData, body: &GtkBox) -> Option<Heading> {
    if data.skipped.is_empty() {
        return None;
    }
    let one = data.skipped.len() == 1;
    for skipped in &data.skipped {
        let entry = GtkBox::new(Orientation::Vertical, 2);
        entry.append(&text(&skipped.folder, "manage-folder"));
        entry.append(&text(&skipped.reason, "manage-muted"));
        body.append(&entry);
    }
    let fix = if one {
        "Fix its manifest, then press Update plugins."
    } else {
        "Fix each manifest, then press Update plugins."
    };
    let hint = match (&data.root, one) {
        (Some(root), true) => format!("This folder is in {root}. {fix}"),
        (Some(root), false) => format!("These folders are in {root}. {fix}"),
        (None, _) => fix.to_owned(),
    };
    body.append(&text(&hint, "helper"));
    Some(Heading {
        title: skipped_title(data.skipped.len()),
        subtitle: None,
        apply: None,
    })
}
