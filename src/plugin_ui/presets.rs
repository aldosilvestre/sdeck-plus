//! Plugin presets in a plugin's sidebar item (odd/tasks/plugin-presets.md S7, S8, S13), listed
//! as its "Bindings" group (odd/tasks/plugin-sidebar-style.md S4, S6, S9.5): each preset of an
//! installed plugin is a row with a keypad-page icon and its name, which opens a popover with its
//! description and what Apply would create, and an Apply icon button. While the plugin is off the
//! group is dimmed and Apply is insensitive ("Enable the plugin to apply."); a preset that uses a
//! control the session's model lacks cannot be applied and says which. Apply asks first,
//! stating the new pages and every binding; only the confirmation creates them, through the
//! session's organization edit, on copies of the stores. Browsing, enabling, opening the popover
//! and opening the confirmation never change anything.

use super::{BindingState, HubState, PluginHub};
use gtk::{glib, prelude::*, Box as GtkBox, Button, Image, Label, Orientation, ResponseType};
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

/// The first tooltip line of each preset's Apply button.
pub(crate) const APPLY: &str = "Apply…";

/// The label of a plugin item's group of presets.
pub(crate) const BINDINGS: &str = "Bindings";

/// The tooltip of Apply while the plugin is off.
pub(crate) const ENABLE_TO_APPLY: &str = "Enable the plugin to apply.";

/// What Apply creates, when the session cannot say exactly.
const CREATES_PAGES: &str =
    "Apply creates new pages with these bindings. No existing page is changed.";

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
    /// Items built before it was set are built again (`PluginHub::attached`).
    pub(crate) fn set_preset_host(&self, host: Host) {
        *self.0.preset_host.borrow_mut() = Some(host);
        self.attached();
    }

    pub(crate) fn preset_host(&self) -> Option<Host> {
        self.0.preset_host.borrow().clone()
    }

    /// The open preset confirmation, if any.
    #[cfg(test)]
    pub(crate) fn preset_confirmation_for_test(&self) -> Option<gtk::MessageDialog> {
        self.0.preset_confirmation.borrow().clone()
    }
}

/// "Needs controls the Stream Deck Classic lacks: dial 1 and a touch strip."
pub(crate) fn unavailable(model: &DeviceModel, missing: &[MissingControl]) -> String {
    format!(
        "Needs controls the {} lacks: {}.",
        model.name,
        describe_missing_controls(missing)
    )
}

/// The "Bindings" group of one plugin's sidebar item: `None` when the plugin has no presets or no
/// session can take them. While the plugin is off the group is dimmed and no Apply works. Its
/// rows are never dragged: a preset is applied.
pub(crate) fn section(hub: &PluginHub, manifest: &PluginManifest, enabled: bool) -> Option<GtkBox> {
    if manifest.presets().is_empty() {
        return None;
    }
    let model = hub.preset_host()?.model.get();
    let block = GtkBox::new(Orientation::Vertical, 2);
    block.add_css_class("plugin-presets");
    if !enabled {
        block.add_css_class("off");
    }
    block.append(&super::group_label(BINDINGS));
    for preset in manifest.presets() {
        let missing = missing_preset_controls(model, preset);
        // A control the model lacks is permanent, so it is told before the plugin being off.
        let reason = (!missing.is_empty()).then(|| unavailable(model, &missing));
        let row = GtkBox::new(Orientation::Horizontal, 4);
        row.add_css_class("plugin-preset");
        if reason.is_some() {
            row.add_css_class("unavailable");
        }
        if !enabled {
            row.add_css_class("off");
        }
        row.append(&name_button(
            hub,
            manifest,
            preset,
            model,
            reason.as_deref(),
            enabled,
        ));
        let tooltip = reason.clone().unwrap_or_else(|| {
            if enabled {
                format!("{APPLY}\nCreates new pages with these bindings. You confirm first.")
            } else {
                ENABLE_TO_APPLY.to_owned()
            }
        });
        let apply = super::tool_button(
            "document-new-symbolic",
            &tooltip,
            &format!("Apply preset {}", preset.name),
        );
        apply.add_css_class("plugin-apply");
        if reason.is_some() || !enabled {
            apply.set_sensitive(false);
        } else {
            let (hub, plugin, id) = (hub.clone(), manifest.id.clone(), preset.id.clone());
            apply.connect_clicked(move |button| confirm(&hub, button, &plugin, &id));
        }
        row.append(&apply);
        block.append(&row);
    }
    Some(block)
}

/// A preset's name with its keypad-page icon; it opens a popover with the description and either
/// what Apply would create (worked out each time it opens, changing nothing) or why it cannot,
/// and, while the plugin is off, that it must be enabled first.
fn name_button(
    hub: &PluginHub,
    manifest: &PluginManifest,
    preset: &PluginPreset,
    model: &DeviceModel,
    reason: Option<&str>,
    enabled: bool,
) -> gtk::MenuButton {
    let content = GtkBox::new(Orientation::Horizontal, 10);
    let icon = Image::from_icon_name("view-grid-symbolic");
    icon.add_css_class("plugin-binding-icon");
    content.append(&icon);
    let label = Label::new(Some(&preset.name));
    label.set_xalign(0.0);
    label.set_hexpand(true);
    label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    content.append(&label);
    let mut parts: Vec<gtk::Widget> = Vec::new();
    if let Some(description) = &preset.description {
        parts.push(super::legend_text(description).upcast());
    }
    let creates = super::muted_legend(CREATES_PAGES);
    match reason {
        Some(reason) => parts.push(super::legend_lead("dialog-warning-symbolic", reason).upcast()),
        None => parts.push(creates.clone().upcast()),
    }
    if reason.is_none() && !enabled {
        parts.push(super::muted_legend(ENABLE_TO_APPLY).upcast());
    }
    let popover = super::legend_popover(&preset.name, &parts);
    if reason.is_none() {
        let (hub, plugin, id) = (hub.clone(), manifest.id.clone(), preset.id.clone());
        popover.connect_show(move |_| creates.set_text(&would_create(&hub, &plugin, &id)));
    }
    let name = gtk::MenuButton::new();
    name.set_child(Some(&content));
    name.set_popover(Some(&popover));
    name.set_hexpand(true);
    name.add_css_class("plugin-binding-name");
    let (tooltip, accessible) = match reason {
        Some(_) => (
            format!("Not available on the {}", model.name),
            format!("{}, not available on the {}", preset.name, model.name),
        ),
        None => ("What it binds".to_owned(), preset.name.clone()),
    };
    name.set_tooltip_text(Some(&tooltip));
    name.update_property(&[gtk::accessible::Property::Label(&accessible)]);
    name
}

/// What Apply would create now, as the popover says it; nothing is changed to learn it.
fn would_create(hub: &PluginHub, plugin_id: &str, preset_id: &str) -> String {
    let preset = hub
        .manifest(plugin_id)
        .and_then(|(manifest, _)| manifest.preset(preset_id).cloned());
    match (hub.preset_host(), preset) {
        (Some(host), Some(preset)) => match plan(&host, &preset) {
            Ok(plan) => format!(
                "Apply creates {}. No existing page is changed.",
                created(&plan)
            ),
            Err(_) => CREATES_PAGES.to_owned(),
        },
        _ => CREATES_PAGES.to_owned(),
    }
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

/// What `plan` creates, in one sentence.
pub(crate) fn what_is_created(plan: &PresetPlan) -> String {
    format!("Creates {}. No existing page is changed.", created(plan))
}

/// One line per merge and per binding: "Sections 1-2 become one section", "Key 1: Mute",
/// "Dial 1 turn: Volume", "Sections 1-2 tap: Show".
pub(crate) fn binding_lines(manifest: &PluginManifest, preset: &PluginPreset) -> Vec<String> {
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
pub(crate) fn apply(hub: &PluginHub, plugin_id: &str, preset_id: &str) {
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
