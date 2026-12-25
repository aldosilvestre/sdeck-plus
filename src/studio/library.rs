//! What step 1's picker lists for the control being edited: every built-in action of the
//! catalogue by category, the installed plugins' actions and, on a dial, the dial presets. What
//! fits the control is suggested first and what was chosen lately next. An entry that cannot be
//! chosen says why under its name.

use super::steps::{DragProvider, EntryIcon, EntryTone, Group, PickerData, PickerEntry};
use crate::{
    action_catalog::{CatalogAction, NONE_PICKER},
    binding_icon, dial_presets,
    feature_editor::choice::Choice,
    plugin_ui,
};
use gtk::{glib, prelude::*};
use sdeck_plus::{
    binding_editor::{ControlKind, EventKind},
    binding_icons::{BindingIcon, IconCategory},
    device_model::DeviceModel,
};
use std::rc::Rc;

/// The basic action types, at their row of the editor's action picker.
pub(super) const BASIC: [&str; 5] = [
    "Go to profile or page",
    "Run command",
    "Open application",
    "Shortcut",
    "Send named event",
];

/// The names of the More action categories, by [`Choice::category`].
const CATEGORIES: [&str; 5] = ["System", "Multimedia", "Organization", "Device", "OBS"];

/// Multimedia is long: media transport, the speakers, the microphone, then files. Each group
/// starts at the choice given.
const MULTIMEDIA: [(Choice, &str); 4] = [
    (Choice::PlayPause, "Media"),
    (Choice::VolumeUp, "Output (speakers, headphones)"),
    (Choice::InputVolumeUp, "Input (microphone)"),
    (Choice::PlayAudio, "Files"),
];

/// The name of the action that does nothing.
pub(super) const NONE: &str = "None";

/// What a picker entry stands for.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Pick {
    Action(CatalogAction),
    /// A dial preset, by its index in [`dial_presets::rows`].
    Preset(usize),
}

/// The control the picker is filled for.
#[derive(Clone, Copy)]
pub(super) struct Control {
    pub(super) model: &'static DeviceModel,
    pub(super) kind: ControlKind,
    pub(super) event: EventKind,
}

/// The id of the entry of `action`.
pub(super) fn entry_id(action: &CatalogAction) -> String {
    match (&action.feature, &action.plugin) {
        (_, Some((plugin, id))) => format!("plugin:{plugin}\u{1}{id}"),
        (Some(choice), None) => format!(
            "choice:{}",
            Choice::ALL
                .iter()
                .position(|each| each == choice)
                .unwrap_or_default()
        ),
        (None, None) => format!("type:{}", action.picker),
    }
}

/// The id of dial preset `index`'s entry.
pub(super) fn entry_id_of_preset(index: usize) -> String {
    format!("preset:{index}")
}

fn choice_id(choice: Choice) -> String {
    entry_id(&CatalogAction::feature(choice))
}

/// What the entry `id` stands for.
pub(super) fn parse(id: &str) -> Option<Pick> {
    let (kind, rest) = id.split_once(':')?;
    Some(match kind {
        "type" => Pick::Action(CatalogAction::basic(rest.parse().ok()?)),
        "choice" => Pick::Action(CatalogAction::feature(
            *Choice::ALL.get(rest.parse::<usize>().ok()?)?,
        )),
        "plugin" => {
            let (plugin, action) = rest.split_once('\u{1}')?;
            Pick::Action(CatalogAction::plugin(plugin, action))
        }
        "preset" => Pick::Preset(rest.parse().ok()?),
        _ => return None,
    })
}

/// Lets rows be dragged onto the deck, carrying what the drop targets take.
pub(super) fn drag_provider() -> DragProvider {
    Rc::new(|id| {
        let value: glib::Value = match parse(id)? {
            Pick::Action(action) => action.to_value(),
            Pick::Preset(index) => dial_presets::DialPreset(index).to_value(),
        };
        Some(gtk::gdk::ContentProvider::for_value(&value))
    })
}

/// The icon of the action type or choice `action` stands for.
pub(super) fn icon_of(action: &CatalogAction) -> BindingIcon {
    match (action.feature, &action.plugin) {
        (_, Some(_)) => BindingIcon::Plugin,
        (Some(choice), None) => choice.binding_icon(),
        (None, None) => BindingIcon::for_action_type(action.picker),
    }
}

/// The colour family of `icon`, as the deck's own.
pub(super) fn tone(icon: BindingIcon) -> EntryTone {
    match icon.category() {
        IconCategory::Media => EntryTone::Media,
        IconCategory::System => EntryTone::System,
        IconCategory::Obs | IconCategory::Alert => EntryTone::Obs,
        IconCategory::Monitor | IconCategory::Navigation => EntryTone::Device,
        _ => EntryTone::Default,
    }
}

pub(super) fn entry_icon(icon: BindingIcon) -> EntryIcon {
    EntryIcon::Widget(Rc::new(move || binding_icon::binding_icon(icon).upcast()))
}

/// Where the choice is filed: its category, and its group inside Multimedia.
pub(super) fn category(choice: Choice) -> (&'static str, Option<&'static str>) {
    let name = CATEGORIES
        .get(choice.category() as usize)
        .copied()
        .unwrap_or("More actions");
    let group = (choice.category() == 1).then(|| {
        let at = |wanted: Choice| Choice::ALL.iter().position(|each| *each == wanted);
        let own = at(choice);
        MULTIMEDIA
            .iter()
            .rev()
            .find(|(first, _)| at(*first) <= own)
            .map_or("Media", |(_, group)| *group)
    });
    (name, group)
}

fn entry(action: CatalogAction, label: &str, group: Group) -> PickerEntry {
    let icon = icon_of(&action);
    PickerEntry::new(entry_id(&action), label, group)
        .icon(entry_icon(icon))
        .tone(tone(icon))
}

/// Everything the picker offers `control`, with `recent` the ids chosen lately (newest first).
pub(super) fn picker_data(
    control: Control,
    hub: &plugin_ui::PluginHub,
    recent: &[String],
) -> PickerData {
    let Control { model, kind, event } = control;
    let mut entries = Vec::new();
    if kind == ControlKind::Encoder && model.dials > 0 {
        for (index, row) in dial_presets::rows().into_iter().enumerate() {
            entries.push(
                PickerEntry::new(entry_id_of_preset(index), row.label, Group::DialPresets)
                    .detail(row.summary)
                    .icon(entry_icon(row.icon))
                    .tone(tone(row.icon)),
            );
        }
    }
    let basic = || Group::Category("Basic".to_owned());
    // A key press or hold is cleared with Remove; a dial, a gesture or a touch button can also
    // store "None", which stops what an empty event would do.
    if kind != ControlKind::Button {
        entries.push(
            entry(CatalogAction::basic(NONE_PICKER), NONE, basic())
                .detail("Do nothing when this is used"),
        );
    }
    for (picker, label) in (0..).zip(BASIC) {
        entries.push(entry(CatalogAction::basic(picker), label, basic()));
    }
    let control_of = plugin_ui::plugin_control(kind, event);
    for (number, name) in (0..).zip(CATEGORIES) {
        for choice in Choice::ALL.into_iter().filter(|choice| {
            choice.category() == number
                && (kind == ControlKind::Touch
                    || !matches!(
                        choice,
                        Choice::NextTouchscreenPage | Choice::PreviousTouchscreenPage
                    ))
        }) {
            let mut item = entry(
                CatalogAction::feature(choice),
                choice.label(),
                Group::Category(name.to_owned()),
            );
            if let (_, Some(group)) = category(choice) {
                item = item.subgroup(group);
            }
            if choice == Choice::Multi && kind != ControlKind::Button {
                item = item.disabled("Multi action runs only from a key press or a key hold.");
            }
            entries.push(item);
        }
    }
    for (manifest, enabled) in hub.plugins() {
        for action in &manifest.actions {
            let mut item = entry(
                CatalogAction::plugin(&manifest.id, &action.id),
                &action.name,
                Group::Plugin(manifest.name.clone()),
            );
            if !enabled {
                item = item.disabled("Enable this plugin to assign its actions.");
            } else if !action.controls.contains(&control_of) {
                item = item.disabled("This action does not support the selected control.");
            }
            entries.push(item);
        }
    }
    let none = entry_id(&CatalogAction::basic(NONE_PICKER));
    let basic_id = |picker| entry_id(&CatalogAction::basic(picker));
    let suggested = match kind {
        ControlKind::Button => vec![
            basic_id(3),
            basic_id(2),
            choice_id(Choice::PlayPause),
            basic_id(0),
        ],
        ControlKind::Encoder => vec![none],
        ControlKind::Touch => vec![
            none,
            choice_id(Choice::NextTouchscreenPage),
            choice_id(Choice::PreviousTouchscreenPage),
            choice_id(Choice::PlayPause),
        ],
        ControlKind::TouchButton => vec![
            none,
            choice_id(Choice::NextPage),
            choice_id(Choice::PreviousPage),
            choice_id(Choice::ParentFolder),
        ],
        ControlKind::Window | ControlKind::Background => Vec::new(),
    };
    PickerData {
        entries,
        suggested,
        recent: recent.to_vec(),
    }
}

/// What tells two pickers' contents apart, so the list is only laid out again when it changes.
pub(super) fn signature(data: &PickerData) -> String {
    let entries: Vec<String> = data
        .entries
        .iter()
        .map(|entry| {
            format!(
                "{}\u{2}{}\u{2}{}",
                entry.id,
                entry.label,
                entry.reason().unwrap_or_default()
            )
        })
        .collect();
    format!(
        "{}\u{3}{}\u{3}{}",
        entries.join("\u{4}"),
        data.suggested.join(","),
        data.recent.join(",")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_entry_id_stands_for_its_action_again() {
        let actions = [
            CatalogAction::basic(0),
            CatalogAction::basic(NONE_PICKER),
            CatalogAction::feature(Choice::ChapterMarker),
            CatalogAction::plugin("demo", "send:now"),
        ];
        for action in actions {
            assert_eq!(parse(&entry_id(&action)), Some(Pick::Action(action)));
        }
        assert_eq!(parse(&entry_id_of_preset(5)), Some(Pick::Preset(5)));
        assert_eq!(parse("choice:999"), None);
        assert_eq!(parse("nothing"), None);
    }

    #[test]
    fn multimedia_choices_fall_in_their_groups() {
        for (choice, group) in [
            (Choice::PlayPause, "Media"),
            (Choice::Previous, "Media"),
            (Choice::VolumeUp, "Output (speakers, headphones)"),
            (Choice::SetAudioOutput, "Output (speakers, headphones)"),
            (Choice::InputVolumeUp, "Input (microphone)"),
            (Choice::SetAudioInput, "Input (microphone)"),
            (Choice::PlayAudio, "Files"),
            (Choice::StopAudio, "Files"),
        ] {
            assert_eq!(category(choice), ("Multimedia", Some(group)), "{choice:?}");
        }
        assert_eq!(category(Choice::Multi), ("System", None));
    }
}
