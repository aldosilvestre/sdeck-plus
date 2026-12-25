//! The sidebar footer's plugins and OBS: what its rows say, and what its popovers ask for.

use super::FeatureRuntime;
use crate::{
    plugin_ui::manage,
    studio::{
        manage_plugins::{
            Activity, PluginEntry, PluginIntent, PluginsData, RequirementEntry, SkippedFolder,
        },
        obs_settings::{ObsIntent, ObsOutcome},
    },
    LayerCommand,
};
use gtk::{glib, prelude::*};
use sdeck_plus::obs::ObsConfig;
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
        manage::add(
            &self.ui.plugins,
            self.window().as_ref(),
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
                if let Err(error) = manage::set_enabled(&hub, &id, enabled) {
                    if let Some(navigation) = self.navigation() {
                        navigation
                            .plugins
                            .set_activity(Activity::Failed(error.clone()));
                    }
                    self.report(&error, true);
                }
            }
            // The preset's page listed everything it creates: it was the confirmation.
            PluginIntent::ApplyPreset { plugin, preset } => {
                manage::apply_preset(&hub, &plugin, &preset);
            }
            PluginIntent::AddPlugin => self.add_plugin(),
            PluginIntent::UpdatePlugins => {
                manage::update(&hub);
                if let Some(navigation) = self.navigation() {
                    navigation
                        .plugins
                        .set_activity(Activity::Succeeded("Plugins updated.".into()));
                }
            }
            PluginIntent::Remove { id } => {
                if let Some(navigation) = self.navigation() {
                    manage::remove(&hub, navigation.sidebar.footer().plugins_anchor(), &id);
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
        // Settings left unfinished that the plugins can no longer complete are dropped for what
        // the control holds.
        if self.ui.plugin_editor.lost_draft() || self.ui.info_plugin_editor.lost_draft() {
            self.ui.load_selected_binding(&self.layers);
        }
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

    /// The installed plugins as the popover shows them. Lists and looks commands up again;
    /// runs nothing.
    fn plugins_data(&self) -> PluginsData {
        let hub = &self.ui.plugins;
        let root = hub.root();
        let plugins = hub
            .plugins()
            .into_iter()
            .map(|(manifest, enabled)| PluginEntry {
                folder: root
                    .as_ref()
                    .map(|root| root.join(&manifest.id).display().to_string()),
                config_folder: manage::config_folder(hub, &manifest.id)
                    .map(|folder| folder.display().to_string()),
                requirements: manage::requirements(hub, &manifest.id)
                    .into_iter()
                    .map(|(requirement, missing)| RequirementEntry {
                        requirement,
                        missing,
                    })
                    .collect(),
                presets: manage::presets(hub, &manifest.id),
                id: manifest.id,
                name: manifest.name,
                version: manifest.version,
                enabled,
            })
            .collect();
        PluginsData {
            plugins,
            problems: manage::problems(hub),
            skipped: manage::skipped(hub)
                .into_iter()
                .map(|(folder, reason)| SkippedFolder { folder, reason })
                .collect(),
            root: root.map(|root| root.display().to_string()),
            removable: manage::removable(hub),
        }
    }
}
