//! What managing the installed plugins does, without any widget of its own: the data the plugin
//! popover's pages show and the actions its controls ask for. Listing and reading run nothing;
//! each action is the same one the app has always done.

use super::{presets, remove, PluginHub};
use gtk::prelude::*;
use sdeck_plus::{organization::missing_preset_controls, plugins::Requirement};
use std::path::PathBuf;

/// One preset of an installed plugin, and what applying it would do, as the popover shows them.
pub(crate) use crate::studio::manage_plugins::{PresetEntry as Preset, PresetOutcome as Outcome};

/// The presets of plugin `id`, each with what it would do now; none while no session can apply
/// them. Reads only.
pub(crate) fn presets(hub: &PluginHub, id: &str) -> Vec<Preset> {
    let (Some(host), Some((manifest, _))) = (hub.preset_host(), hub.manifest(id)) else {
        return Vec::new();
    };
    let model = host.model();
    manifest
        .presets()
        .iter()
        .map(|preset| {
            let missing = missing_preset_controls(model, preset);
            let outcome = if missing.is_empty() {
                match presets::would_create(&host, preset) {
                    Ok(sentence) => Outcome::Creates(sentence),
                    Err(error) => Outcome::Failed(error),
                }
            } else {
                Outcome::Lacks {
                    model: model.name.to_owned(),
                    reason: presets::unavailable(model, &missing),
                }
            };
            Preset {
                id: preset.id.clone(),
                name: preset.name.clone(),
                description: preset.description.clone(),
                outcome,
                binds: presets::binding_lines(&manifest, preset),
            }
        })
        .collect()
}

/// Applies preset `preset` of plugin `id` as new pages, after checking the plugin again; the
/// outcome is reported on the session's status line.
pub(crate) fn apply_preset(hub: &PluginHub, id: &str, preset: &str) {
    presets::apply(hub, id, preset);
}

/// Opens the Add plugin window over `parent`; `installed` hears of a finished install.
pub(crate) fn add(
    hub: &PluginHub,
    parent: Option<&gtk::Window>,
    installed: crate::plugin_add_ui::Notify,
) {
    crate::plugin_add_ui::open(parent, hub, installed);
}

/// Reads the plugins folder again; nothing runs.
pub(crate) fn update(hub: &PluginHub) {
    hub.rescan();
}

/// Turns plugin `id` on or off and saves the choice.
///
/// # Errors
/// Why the choice could not be saved.
pub(crate) fn set_enabled(hub: &PluginHub, id: &str, enabled: bool) -> Result<(), String> {
    hub.set_enabled(id, enabled)
}

/// Whether this session can remove plugins.
pub(crate) fn removable(hub: &PluginHub) -> bool {
    hub.removal_host().is_some()
}

/// Asks before removing plugin `id` over `anchor`'s window, then removes it.
pub(crate) fn remove(hub: &PluginHub, anchor: &impl IsA<gtk::Widget>, id: &str) {
    remove::confirm(hub, anchor, id);
}

/// Plugin `id`'s config folder, when something is there; `None` too while this session cannot
/// remove plugins, which is what asks for it.
pub(crate) fn config_folder(hub: &PluginHub, id: &str) -> Option<PathBuf> {
    remove::existing_config_folder(&hub.removal_host()?, id)
}

/// What plugin `id` declares it needs, each with whether its command was looked up and not
/// found (only commands are looked up). Looks up commands again on every call; runs nothing.
pub(crate) fn requirements(hub: &PluginHub, id: &str) -> Vec<(Requirement, bool)> {
    let Some((manifest, _)) = hub.manifest(id) else {
        return Vec::new();
    };
    let missing = manifest.missing_commands();
    manifest
        .requirements
        .iter()
        .map(|requirement| (requirement.clone(), missing.contains(&requirement)))
        .collect()
}

/// An unusable `plugins.json`, in words.
pub(crate) fn problems(hub: &PluginHub) -> Vec<String> {
    hub.problems()
}

/// The plugin folders that could not be loaded, each with why.
pub(crate) fn skipped(hub: &PluginHub) -> Vec<(String, String)> {
    hub.skipped()
}
