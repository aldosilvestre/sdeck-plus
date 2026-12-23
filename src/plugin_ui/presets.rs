//! Plugin presets (odd/tasks/plugin-presets.md S7, S8, S13): what applying one would create or
//! why it cannot, what it binds, and applying it through the session's organization edit, on
//! copies of the stores. A preset that uses a control the session's model lacks cannot be
//! applied and says which. Only applying changes anything; the preset's page in the plugin
//! popover is the confirmation.

use super::{BindingState, PluginHub};
use sdeck_plus::device_model::DeviceModel;
use sdeck_plus::layers::LayerStore;
use sdeck_plus::organization::{
    describe_missing_controls, AppliedPreset, MissingControl, Organization, PresetPlan,
};
use sdeck_plus::plugins::{PluginManifest, PluginPreset, PresetSlot};
use std::{
    cell::{Cell, RefCell},
    io,
    rc::Rc,
};

/// The plugin popover's Apply button.
// TEMPORARY (T5 wiring): the merged sidebar popover shows these.
#[allow(dead_code)]
pub(crate) const APPLY: &str = "Apply…";

/// The label of a plugin's group of presets.
#[allow(dead_code)]
pub(crate) const BINDINGS: &str = "Bindings";

/// Why Apply is off while the plugin is off.
#[allow(dead_code)]
pub(crate) const ENABLE_TO_APPLY: &str = "Enable the plugin to apply.";

/// An edit of a session's organization and layers.
pub(crate) type Edit = Box<dyn FnOnce(&mut Organization, &mut LayerStore) -> io::Result<()>>;
/// Runs an [`Edit`] on a session (see [`Host`]).
pub(crate) type Change = Rc<dyn Fn(Edit) -> Result<(), String>>;
/// Shows an outcome; `true` for a failure.
pub(crate) type Report = Rc<dyn Fn(&str, bool)>;

/// Where a session applies presets.
#[derive(Clone)]
pub(crate) struct Host {
    /// The session's model: decides which presets fit.
    model: Rc<Cell<&'static DeviceModel>>,
    /// Runs an [`Edit`] the way `FeatureRuntime::change_organization` does: on copies of the
    /// session's stores, kept and saved (paired layers save, then the organization) only when
    /// the edit succeeds. An edit that fails changes nothing, so an edit that only reads and
    /// then declines is how the confirmation learns what would be created.
    change: Change,
    /// Shows an outcome; `true` for a failure.
    report: Report,
}

impl Host {
    pub(crate) fn new(
        model: Rc<Cell<&'static DeviceModel>>,
        change: Change,
        report: Report,
    ) -> Self {
        Self {
            model,
            change,
            report,
        }
    }
}

/// Lets the plugins of `ui` apply presets to `runtime`'s session through `change`
/// (`FeatureRuntime::change_organization`); outcomes are reported on the runtime's status line.
pub(crate) fn attach(
    ui: &crate::BindingUi,
    runtime: &crate::feature_runtime::FeatureRuntime,
    change: impl Fn(Edit) -> Result<(), String> + 'static,
) {
    let runtime = runtime.clone();
    ui.plugins.set_preset_host(Host::new(
        ui.model.clone(),
        Rc::new(change),
        Rc::new(move |message, failed| runtime.report(message, failed)),
    ));
}

impl PluginHub {
    /// The session presets are applied to; presets are listed only once it has one.
    pub(crate) fn set_preset_host(&self, host: Host) {
        *self.0.preset_host.borrow_mut() = Some(host);
        self.attached();
    }

    pub(super) fn preset_host(&self) -> Option<Host> {
        self.0.preset_host.borrow().clone()
    }
}

/// "Needs controls the Stream Deck Classic lacks: dial 1 and a touch strip."
pub(super) fn unavailable(model: &DeviceModel, missing: &[MissingControl]) -> String {
    format!(
        "Needs controls the {} lacks: {}.",
        model.name,
        describe_missing_controls(missing)
    )
}

impl Host {
    pub(super) fn model(&self) -> &'static DeviceModel {
        self.model.get()
    }
}

/// What Apply would create now; nothing is changed to learn it.
pub(super) fn would_create(host: &Host, preset: &PluginPreset) -> Result<String, String> {
    plan(host, preset).map(|plan| {
        format!(
            "Apply creates {}. No existing page is changed.",
            created(&plan)
        )
    })
}

/// "a new keypad page “Streaming” and a new touch page in profile “Base”".
fn created(plan: &PresetPlan) -> String {
    let touch = if plan.touch_page {
        " and a new touch page"
    } else {
        ""
    };
    format!(
        "a new keypad page \u{201c}{}\u{201d}{touch} in profile \u{201c}{}\u{201d}",
        plan.page_name, plan.profile
    )
}

/// One line per merge and per binding: "Sections 1-2 become one section", "Key 1: Mute",
/// "Dial 1 turn: Volume", "Sections 1-2 tap: Show".
pub(super) fn binding_lines(manifest: &PluginManifest, preset: &PluginPreset) -> Vec<String> {
    let merges = preset.merges();
    let section = |n: u8| match merges.iter().find(|(first, _)| *first == n) {
        Some((first, last)) => format!("Sections {first}-{last}"),
        None => format!("Section {n}"),
    };
    let mut lines: Vec<String> = merges
        .iter()
        .map(|(first, last)| format!("Sections {first}-{last} become one section"))
        .collect();
    for (slot, binding) in preset.bindings(&manifest.id) {
        let place = match slot {
            PresetSlot::Key(n) => format!("Key {n}"),
            PresetSlot::DialTurn(n) => format!("Dial {n} turn"),
            PresetSlot::DialPress(n) => format!("Dial {n} press"),
            PresetSlot::SectionTap(n) => format!("{} tap", section(n)),
            PresetSlot::SectionPress(n) => format!("{} press", section(n)),
        };
        let action = manifest
            .action(&binding.action_id)
            .map_or(binding.action_id.as_str(), |action| action.name.as_str());
        lines.push(format!("{place}: {action}"));
    }
    lines
}

/// What applying would create now, learned through an edit that only reads and then declines.
fn plan(host: &Host, preset: &PluginPreset) -> Result<PresetPlan, String> {
    let found = Rc::new(RefCell::new(None));
    let slot = found.clone();
    let preset = preset.clone();
    let declined = (host.change)(Box::new(move |organization, layers| {
        *slot.borrow_mut() = Some(organization.plan_plugin_preset(layers, &preset));
        Err(io::Error::new(io::ErrorKind::Interrupted, "only looking"))
    }));
    let looked = found.borrow_mut().take();
    match looked {
        Some(Ok(plan)) => Ok(plan),
        Some(Err(error)) => Err(error.to_string()),
        None => Err(declined.err().unwrap_or_default()),
    }
}

/// The user asked to apply: checks the plugin, the preset and every binding against the
/// installed plugins again, then creates the pages through the session's edit.
pub(super) fn apply(hub: &PluginHub, plugin_id: &str, preset_id: &str) {
    let Some(host) = hub.preset_host() else {
        return;
    };
    let (manifest, preset) = match checked(hub, plugin_id, preset_id) {
        Ok(found) => found,
        Err(message) => {
            (host.report)(&message, true);
            return;
        }
    };
    let created: Rc<RefCell<Option<AppliedPreset>>> = Rc::default();
    let slot = created.clone();
    let (id, placed) = (manifest.id.clone(), preset.clone());
    let result = (host.change)(Box::new(move |organization, layers| {
        *slot.borrow_mut() = Some(organization.apply_plugin_preset(layers, &id, &placed)?);
        Ok(())
    }));
    let applied = created.borrow_mut().take();
    match (result, applied) {
        (Ok(()), Some(applied)) => {
            let touch = if applied.touch_page.is_some() {
                " and a new touch page"
            } else {
                ""
            };
            (host.report)(
                &format!(
                    "Preset \u{201c}{}\u{201d} applied: new page \u{201c}{}\u{201d}{touch}.",
                    preset.name, applied.page_name
                ),
                false,
            );
        }
        (Err(error), _) => (host.report)(
            &format!(
                "Could not apply preset \u{201c}{}\u{201d}: {error}",
                preset.name
            ),
            true,
        ),
        (Ok(()), None) => {}
    }
}

/// The installed, enabled plugin and its preset, each binding still valid for it.
fn checked(
    hub: &PluginHub,
    plugin_id: &str,
    preset_id: &str,
) -> Result<(PluginManifest, PluginPreset), String> {
    let (manifest, enabled) = hub.manifest(plugin_id).ok_or_else(|| {
        format!("Plugin \u{201c}{plugin_id}\u{201d} is not installed. Nothing was applied.")
    })?;
    if !enabled {
        return Err(format!(
            "Enable {} to apply its presets. Nothing was applied.",
            manifest.name
        ));
    }
    let preset = manifest.preset(preset_id).cloned().ok_or_else(|| {
        format!(
            "{} no longer offers this preset. Nothing was applied.",
            manifest.name
        )
    })?;
    for (slot, binding) in preset.bindings(&manifest.id) {
        match hub.binding_state(&binding) {
            BindingState::Available => {}
            state => {
                return Err(format!(
                    "Could not apply preset \u{201c}{}\u{201d}: {slot}: {}",
                    preset.name,
                    match state {
                        BindingState::Invalid(error) => error,
                        _ => format!("\u{201c}{}\u{201d} is not available", binding.action_id),
                    }
                ))
            }
        }
    }
    Ok((manifest, preset))
}

#[cfg(test)]
mod tests;
