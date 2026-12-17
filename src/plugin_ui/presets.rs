//! Plugin presets in a plugin's sidebar item (odd/tasks/plugin-presets.md S7, S8, S13): each
//! preset of an installed, enabled plugin with its description and an "Apply…" button. A preset
//! that uses a control the session's model lacks cannot be applied and says which. Apply asks
//! first, stating the new pages and every binding; only the confirmation creates them, through
//! the session's organization edit, on copies of the stores. Browsing, enabling and opening the
//! confirmation never change anything.

use super::{BindingState, HubState, PluginHub};
use gtk::{glib, prelude::*, Box as GtkBox, Button, Label, Orientation, ResponseType};
use sdeck_plus::device_model::DeviceModel;
use sdeck_plus::layers::LayerStore;
use sdeck_plus::organization::{
    describe_missing_controls, missing_preset_controls, AppliedPreset, MissingControl,
    Organization, PresetPlan,
};
use sdeck_plus::plugins::{PluginManifest, PluginPreset, PresetSlot};
use std::{
    cell::{Cell, RefCell},
    io,
    rc::{Rc, Weak},
};

/// The caption of each preset's button.
pub(crate) const APPLY: &str = "Apply…";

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

/// Lets the plugin sidebar of `ui` apply presets to `runtime`'s session through `change`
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
    /// The session presets are applied to; the sidebar lists presets only once it has one.
    pub(crate) fn set_preset_host(&self, host: Host) {
        *self.0.preset_host.borrow_mut() = Some(host);
    }

    fn preset_host(&self) -> Option<Host> {
        self.0.preset_host.borrow().clone()
    }

    /// The open preset confirmation, if any.
    #[cfg(test)]
    pub(crate) fn preset_confirmation_for_test(&self) -> Option<gtk::MessageDialog> {
        self.0.preset_confirmation.borrow().clone()
    }
}

/// "Needs controls the Stream Deck Classic lacks: dial 1 and a touch strip."
fn unavailable(model: &DeviceModel, missing: &[MissingControl]) -> String {
    format!(
        "Needs controls the {} lacks: {}.",
        model.name,
        describe_missing_controls(missing)
    )
}

/// The presets block of one plugin's sidebar item: `None` when the plugin is disabled, has no
/// presets or no session can take them.
pub(crate) fn section(hub: &PluginHub, manifest: &PluginManifest, enabled: bool) -> Option<GtkBox> {
    if !enabled || manifest.presets().is_empty() {
        return None;
    }
    let model = hub.preset_host()?.model.get();
    let block = GtkBox::new(Orientation::Vertical, 6);
    block.add_css_class("plugin-presets");
    block.append(&crate::ui::helper("Presets"));
    for preset in manifest.presets() {
        let row = GtkBox::new(Orientation::Vertical, 2);
        row.add_css_class("plugin-preset");
        let name = Label::builder()
            .label(&preset.name)
            .wrap(true)
            .xalign(0.0)
            .max_width_chars(38)
            .build();
        row.append(&name);
        if let Some(description) = &preset.description {
            row.append(&crate::ui::helper(description));
        }
        let apply = crate::ui::button("list-add-symbolic", APPLY);
        apply.set_halign(gtk::Align::Start);
        apply.update_property(&[gtk::accessible::Property::Label(&format!(
            "Apply preset {}",
            preset.name
        ))]);
        row.append(&apply);
        let missing = missing_preset_controls(model, preset);
        if missing.is_empty() {
            apply.set_tooltip_text(Some(
                "Create new pages with this preset. You confirm first.",
            ));
            let (hub, plugin, id) = (hub.clone(), manifest.id.clone(), preset.id.clone());
            apply.connect_clicked(move |button| confirm(&hub, button, &plugin, &id));
        } else {
            let text = unavailable(model, &missing);
            apply.set_sensitive(false);
            apply.set_tooltip_text(Some(&text));
            row.append(&crate::ui::helper(&text));
        }
        block.append(&row);
    }
    Some(block)
}

/// What `plan` creates, in one sentence.
fn what_is_created(plan: &PresetPlan) -> String {
    let touch = if plan.touch_page {
        " and a new touch page"
    } else {
        ""
    };
    format!(
        "Creates a new keypad page \u{201c}{}\u{201d}{touch} in profile \u{201c}{}\u{201d}. No existing page is changed.",
        plan.page_name, plan.profile
    )
}

/// One line per merge and per binding: "Sections 1-2 become one section", "Key 1: Mute",
/// "Dial 1 turn: Volume", "Sections 1-2 tap: Show".
fn binding_lines(manifest: &PluginManifest, preset: &PluginPreset) -> Vec<String> {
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

/// Opens the single confirmation for preset `preset_id` of `plugin_id`; nothing changes until
/// the user confirms.
fn confirm(hub: &PluginHub, anchor: &Button, plugin_id: &str, preset_id: &str) {
    let Some(host) = hub.preset_host() else {
        return;
    };
    let Some(manifest) = hub.manifest(plugin_id).map(|(manifest, _)| manifest) else {
        return;
    };
    let Some(preset) = manifest.preset(preset_id).cloned() else {
        return;
    };
    let plan = match plan(&host, &preset) {
        Ok(plan) => plan,
        Err(error) => {
            (host.report)(
                &format!(
                    "Could not apply preset \u{201c}{}\u{201d}: {error}",
                    preset.name
                ),
                true,
            );
            return;
        }
    };
    close_confirmation(&hub.0);
    let dialog = gtk::MessageDialog::builder()
        .modal(true)
        .destroy_with_parent(true)
        .message_type(gtk::MessageType::Question)
        .text(format!("Apply \u{201c}{}\u{201d}?", preset.name))
        .secondary_text(what_is_created(&plan))
        .build();
    if let Some(parent) = anchor.root().and_downcast::<gtk::Window>() {
        dialog.set_transient_for(Some(&parent));
    }
    crate::ui::style_confirm_dialog(&dialog);
    dialog.set_default_size(440, -1);
    crate::ui::dismiss_button(dialog.upcast_ref(), "Cancel", ResponseType::Cancel);
    dialog
        .add_button("Apply", ResponseType::Accept)
        .add_css_class("suggested-action");
    dialog.set_default_response(ResponseType::Cancel);
    if let Some(area) = dialog.message_area().downcast_ref::<GtkBox>() {
        area.append(&crate::ui::helper("It binds:"));
        for line in binding_lines(&manifest, &preset) {
            area.append(&crate::ui::helper(&line));
        }
    }
    let weak: Weak<HubState> = Rc::downgrade(&hub.0);
    let (plugin, id) = (plugin_id.to_owned(), preset_id.to_owned());
    dialog.connect_response(move |dialog, response| {
        if let Some(state) = weak.upgrade() {
            let current = state.preset_confirmation.borrow().as_ref() == Some(dialog);
            if current {
                state.preset_confirmation.borrow_mut().take();
                if response == ResponseType::Accept {
                    apply(&PluginHub(state), &plugin, &id);
                }
            }
        }
        dialog.destroy();
    });
    let weak: Weak<HubState> = Rc::downgrade(&hub.0);
    dialog.connect_close_request(move |dialog| {
        if let Some(state) = weak.upgrade() {
            if state.preset_confirmation.borrow().as_ref() == Some(dialog) {
                state.preset_confirmation.borrow_mut().take();
            }
        }
        glib::Propagation::Proceed
    });
    hub.0.preset_confirmation.replace(Some(dialog.clone()));
    dialog.present();
}

/// Destroys the open confirmation, if any.
pub(super) fn close_confirmation(state: &HubState) {
    let open = state.preset_confirmation.borrow_mut().take();
    if let Some(dialog) = open {
        dialog.destroy();
    }
}

/// The user confirmed: checks the plugin, the preset and every binding against the installed
/// plugins again, then creates the pages through the session's edit.
fn apply(hub: &PluginHub, plugin_id: &str, preset_id: &str) {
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
