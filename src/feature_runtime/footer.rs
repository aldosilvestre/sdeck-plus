//! The sidebar footer's plugins and OBS: what its rows say, and what its popovers ask for.

use super::FeatureRuntime;
use crate::{
    plugin_ui::{presets, remove},
    studio::{
        manage_plugins::{
            Activity, PluginEntry, PluginIntent, PluginsData, PresetEntry, PresetOutcome,
            RequirementEntry, SkippedFolder,
        },
        obs_settings::{ObsIntent, ObsOutcome},
    },
    LayerCommand,
};
use gtk::{glib, prelude::*};
use sdeck_plus::{
    obs::ObsConfig,
    organization::missing_preset_controls,
    plugins::{missing_commands, PluginManifest, PluginPreset},
};
use std::rc::Rc;

/// What the status line's OBS sentences mean for the OBS form; other messages mean nothing to it.
fn obs_outcome(message: &str) -> Option<ObsOutcome> {
    if message.starts_with("OBS connected") {
        Some(ObsOutcome::Connected(message.to_owned()))
    } else if message.starts_with("OBS connection failed") {
        Some(ObsOutcome::ConnectionFailed(message.to_owned()))
    } else if message == "OBS settings saved." {
        Some(ObsOutcome::Saved)
    } else if message.starts_with("OBS settings save failed") {
        Some(ObsOutcome::SaveFailed(message.to_owned()))
    } else {
        None
    }
}

impl FeatureRuntime {
    /// Loaded or reloaded OBS settings, for the footer row and its form.
    pub(super) fn show_obs_config(&self, config: std::io::Result<ObsConfig>) {
        if let Some(navigation) = self.navigation() {
            navigation.obs.set_config(config);
            navigation.sidebar.footer().set_obs(navigation.obs.state());
        }
    }

    /// Tells the OBS form how its request ended, when `message` says so.
    pub(super) fn show_obs_outcome(&self, message: &str) {
        let (Some(navigation), Some(outcome)) = (self.navigation(), obs_outcome(message)) else {
            return;
        };
        navigation.obs.set_outcome(outcome);
        navigation.sidebar.footer().set_obs(navigation.obs.state());
    }

    pub(super) fn obs_intent(&self, intent: ObsIntent) {
        if !self.obs_valid.get() {
            return;
        }
        let (command, failed): (_, fn(String) -> ObsOutcome) = match intent {
            ObsIntent::Test(config) => {
                (LayerCommand::ObsProbe(config), ObsOutcome::ConnectionFailed)
            }
            ObsIntent::Save(config) => (LayerCommand::ObsSave(config), ObsOutcome::SaveFailed),
        };
        if let Err(error) = self.send_command(command) {
            if let Some(navigation) = self.navigation() {
                navigation.obs.set_outcome(failed(error.clone()));
            }
            self.report(&error, true);
        }
    }

    pub(super) fn add_plugin(&self) {
        let ui = self.ui.clone();
        crate::plugin_add_ui::open(
            self.window().as_ref(),
            &self.ui.plugins,
            Rc::new(move |message, failed| ui.report(message, failed)),
        );
    }

    pub(super) fn manage_plugins(&self) {
        if let Some(navigation) = self.navigation() {
            navigation.plugins.set_data(self.plugins_data());
            navigation.plugins.open();
        }
    }

    pub(super) fn plugin_intent(&self, intent: PluginIntent) {
        let hub = self.ui.plugins.clone();
        match intent {
            PluginIntent::SetEnabled { id, enabled } => {
                if let Err(error) = hub.set_enabled(&id, enabled) {
                    if let Some(navigation) = self.navigation() {
                        navigation
                            .plugins
                            .set_activity(Activity::Failed(error.clone()));
                    }
                    self.report(&error, true);
                }
            }
            // The preset's page listed everything it creates: it was the confirmation.
            PluginIntent::ApplyPreset { plugin, preset } => presets::apply(&hub, &plugin, &preset),
            PluginIntent::AddPlugin => self.add_plugin(),
            PluginIntent::UpdatePlugins => hub.rescan(),
            PluginIntent::Remove { id } => {
                if let Some(navigation) = self.navigation() {
                    remove::confirm(&hub, navigation.sidebar.footer().plugins_anchor(), &id);
                }
            }
        }
    }

    /// The footer's count, and the open popover, once the main loop is idle: the change may come
    /// from one of the popover's own switches.
    pub(super) fn schedule_plugins_refresh(&self) {
        let runtime = self.clone();
        glib::idle_add_local_once(move || runtime.refresh_plugins());
    }

    pub(super) fn refresh_plugins(&self) {
        let Some(navigation) = self.navigation() else {
            return;
        };
        let installed = self.ui.plugins.plugins();
        let enabled = installed.iter().filter(|(_, enabled)| *enabled).count();
        navigation
            .sidebar
            .footer()
            .set_plugins(enabled, installed.len());
        if navigation.plugins.popover().is_visible() {
            navigation.plugins.set_data(self.plugins_data());
        }
    }

    /// The registry as the popover shows it. Reads only.
    fn plugins_data(&self) -> PluginsData {
        let hub = &self.ui.plugins;
        let root = hub.root();
        let removal = hub.removal_host();
        let plugins = hub
            .plugins()
            .into_iter()
            .map(|(manifest, enabled)| {
                let absent = missing_commands(&manifest.requirements);
                PluginEntry {
                    folder: root
                        .as_ref()
                        .map(|root| root.join(&manifest.id).display().to_string()),
                    config_folder: removal
                        .as_ref()
                        .and_then(|host| remove::existing_config_folder(host, &manifest.id))
                        .map(|folder| folder.display().to_string()),
                    requirements: manifest
                        .requirements
                        .iter()
                        .map(|requirement| RequirementEntry {
                            requirement: requirement.clone(),
                            missing: absent.contains(&requirement),
                        })
                        .collect(),
                    presets: if hub.preset_host().is_some() {
                        manifest
                            .presets()
                            .iter()
                            .map(|preset| self.preset_entry(&manifest, preset))
                            .collect()
                    } else {
                        Vec::new()
                    },
                    id: manifest.id,
                    name: manifest.name,
                    version: manifest.version,
                    enabled,
                }
            })
            .collect();
        PluginsData {
            plugins,
            problems: hub.problems(),
            skipped: hub
                .skipped()
                .into_iter()
                .map(|(folder, reason)| SkippedFolder { folder, reason })
                .collect(),
            root: root.map(|root| root.display().to_string()),
            removable: removal.is_some(),
        }
    }

    /// What one preset would do on the shown model, planned without changing anything.
    fn preset_entry(&self, manifest: &PluginManifest, preset: &PluginPreset) -> PresetEntry {
        let layers = self.layers.borrow();
        let model = layers.model();
        let missing = missing_preset_controls(model, preset);
        let outcome = if missing.is_empty() {
            match self.organization.borrow().as_ref() {
                Some(organization) => match organization.plan_plugin_preset(&layers, preset) {
                    Ok(plan) => PresetOutcome::Creates(presets::what_is_created(&plan)),
                    Err(error) => PresetOutcome::Failed(error.to_string()),
                },
                None => PresetOutcome::Failed("Organization writes are disabled.".into()),
            }
        } else {
            PresetOutcome::Lacks {
                model: model.name.to_owned(),
                reason: presets::unavailable(model, &missing),
            }
        };
        PresetEntry {
            id: preset.id.clone(),
            name: preset.name.clone(),
            description: preset.description.clone(),
            outcome,
            binds: presets::binding_lines(manifest, preset),
        }
    }
}
