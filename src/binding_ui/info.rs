//! The editor's live information form: when a control can show information, and reading and
//! filling its fields.

use super::BindingUi;
use crate::{descendant_label, feature_runtime, info_tooltip, labeled, plugin_ui};
use gtk::{prelude::*, Box as GtkBox, CheckButton, Entry, Orientation};
use sdeck_plus::binding_editor::{ControlKind, EventKind};

/// The live information form's widgets, under the names the editor keeps them by.
pub(super) struct InfoForm {
    pub(super) info_toggle: CheckButton,
    pub(super) info_kind: gtk::DropDown,
    pub(super) info_source: gtk::DropDown,
    pub(super) info_source_row: GtkBox,
    pub(super) info_location: Entry,
    pub(super) info_row: GtkBox,
    pub(super) info_location_row: GtkBox,
    pub(super) info_plugin_editor: plugin_ui::PluginEditor,
    pub(super) info_obs: feature_runtime::obs_sources::ObsSourcePicker,
}

impl InfoForm {
    /// Build the form, hidden; the fields its choices need appear as they are made.
    pub(super) fn new(plugins: &plugin_ui::PluginHub) -> Self {
        let info_toggle = CheckButton::with_label("Show live information on the key");
        // The caption wraps so the narrow catalog column is not pinned by its width.
        if let Some(label) = descendant_label(info_toggle.upcast_ref()) {
            label.set_wrap(true);
            label.set_xalign(0.0);
        }
        // `set_model` names the controls of the model the editor describes.
        info_toggle.set_tooltip_text(Some(&info_tooltip(&sdeck_plus::device_model::PLUS)));
        let labels: Vec<&str> = sdeck_plus::info::InfoSource::ALL
            .iter()
            .map(|source| source.label())
            .collect();
        let info_kind = gtk::DropDown::from_strings(&[
            "Built-in information",
            "Plugin display value",
            "OBS audio signal meter",
            "OBS source volume",
        ]);
        let info_source = gtk::DropDown::from_strings(&labels);
        let info_source_row = labeled("Information to show", &info_source);
        let info_location = Entry::builder()
            .placeholder_text("Madrid or 40.4,-3.7")
            .hexpand(true)
            .build();
        let info_location_row = labeled(
            "Weather location (city or latitude,longitude)",
            &info_location,
        );
        info_location_row.set_visible(false);
        let info_plugin_editor = plugin_ui::PluginEditor::new_information(plugins);
        let info_obs = feature_runtime::obs_sources::ObsSourcePicker::new();
        let info_row = GtkBox::new(Orientation::Vertical, 12);
        info_row.append(&labeled("Information type", &info_kind));
        info_row.append(&info_source_row);
        info_row.append(&info_location_row);
        info_row.append(&*info_plugin_editor);
        info_row.append(info_obs.row());
        info_row.set_visible(false);
        let refresh_info = {
            let toggle = info_toggle.clone();
            let kind = info_kind.clone();
            let source = info_source.clone();
            let source_row = info_source_row.clone();
            let row = info_row.clone();
            let location = info_location_row.clone();
            let plugin = info_plugin_editor.clone();
            let obs = info_obs.row().clone();
            move || {
                let on = toggle.is_active() && toggle.get_visible();
                row.set_visible(on);
                let selected = kind.selected();
                source_row.set_visible(on && selected == 0);
                location.set_visible(
                    on && selected == 0
                        && sdeck_plus::info::InfoSource::ALL.get(source.selected() as usize)
                            == Some(&sdeck_plus::info::InfoSource::Weather),
                );
                plugin.set_visible(on && selected == 1);
                // The meter and the volume choose their source from the same dropdown.
                obs.set_visible(on && matches!(selected, 2 | 3));
            }
        };
        let refresh = refresh_info.clone();
        info_toggle.connect_toggled(move |_| refresh());
        let refresh = refresh_info.clone();
        info_source.connect_selected_notify(move |_| refresh());
        info_kind.connect_selected_notify(move |_| refresh_info());
        Self {
            info_toggle,
            info_kind,
            info_source,
            info_source_row,
            info_location,
            info_row,
            info_location_row,
            info_plugin_editor,
            info_obs,
        }
    }
}

impl BindingUi {
    /// Keys, dials, a tap or hold on one touch section and the information
    /// window can show information; a touch button has no display.
    fn info_supported(&self) -> bool {
        match self.control_kind() {
            ControlKind::Button => !self.hold_toggle.is_active(),
            ControlKind::Encoder | ControlKind::Window => true,
            ControlKind::TouchButton | ControlKind::Background => false,
            ControlKind::Touch => {
                matches!(
                    self.event_kind(),
                    EventKind::TouchTap | EventKind::TouchPress
                ) && self.control_number().is_some_and(|number| number > 0)
            }
        }
    }

    fn update_info_visibility(&self) {
        let supported = self.info_supported();
        self.info_toggle.set_visible(supported);
        let on = supported && self.info_toggle.is_active();
        self.info_row.set_visible(on);
        let kind = self.info_kind.selected();
        self.info_source_row.set_visible(on && kind == 0);
        self.info_location_row.set_visible(
            on && kind == 0
                && sdeck_plus::info::InfoSource::ALL.get(self.info_source.selected() as usize)
                    == Some(&sdeck_plus::info::InfoSource::Weather),
        );
        self.info_plugin_editor.set_visible(on && kind == 1);
        self.info_obs.row().set_visible(on && matches!(kind, 2 | 3));
    }

    pub(crate) fn info_from_widgets(
        &self,
    ) -> Result<Option<sdeck_plus::layers::DisplayBinding>, String> {
        if !self.info_supported() || !self.info_toggle.is_active() {
            return Ok(None);
        }
        match self.info_kind.selected() {
            0 => {
                let index = usize::try_from(self.info_source.selected())
                    .map_err(|_| "Select information to show.")?;
                let source = sdeck_plus::info::InfoSource::ALL
                    .get(index)
                    .copied()
                    .ok_or("Select information to show.")?;
                Ok(Some(sdeck_plus::layers::DisplayBinding::Source(source)))
            }
            1 => {
                // Read to be saved: what it shows is the control's from now on.
                self.info_plugin_editor.claim();
                self.info_plugin_editor
                    .display()
                    .map(|display| match display {
                        sdeck_plus::plugins::PluginDisplay::Action(binding) => {
                            sdeck_plus::layers::DisplayBinding::Plugin(binding)
                        }
                        sdeck_plus::plugins::PluginDisplay::Value(binding) => {
                            sdeck_plus::layers::DisplayBinding::PluginValue(binding)
                        }
                    })
                    .map(Some)
            }
            kind @ (2 | 3) => {
                let input = self.info_obs.chosen();
                if input.is_empty() {
                    return Err("Choose an OBS audio source.".into());
                }
                sdeck_plus::obs::ObsAction::ToggleMute(input.clone())
                    .validate()
                    .map_err(|error| error.to_string())?;
                Ok(Some(if kind == 2 {
                    sdeck_plus::layers::DisplayBinding::ObsMeter { input }
                } else {
                    sdeck_plus::layers::DisplayBinding::ObsVolume { input }
                }))
            }
            _ => Err("Select a valid information type.".into()),
        }
    }

    pub(super) fn populate_info(
        &self,
        value: Option<sdeck_plus::layers::DisplayBinding>,
        location: &str,
    ) {
        let _quiet = self.autosave.quiet();
        let selected = value.is_some();
        match value {
            Some(sdeck_plus::layers::DisplayBinding::Source(source)) => {
                self.info_kind.set_selected(0);
                let index = sdeck_plus::info::InfoSource::ALL
                    .iter()
                    .position(|candidate| *candidate == source)
                    .and_then(|index| u32::try_from(index).ok())
                    .unwrap_or(0);
                self.info_source.set_selected(index);
                self.info_plugin_editor.reset();
                self.info_obs.choose("");
            }
            Some(sdeck_plus::layers::DisplayBinding::Plugin(binding)) => {
                self.info_kind.set_selected(1);
                self.info_plugin_editor.populate(&binding);
                self.info_obs.choose("");
            }
            Some(sdeck_plus::layers::DisplayBinding::PluginValue(binding)) => {
                self.info_kind.set_selected(1);
                self.info_plugin_editor
                    .populate_display(&sdeck_plus::plugins::PluginDisplay::Value(binding));
                self.info_obs.choose("");
            }
            Some(sdeck_plus::layers::DisplayBinding::ObsMeter { input }) => {
                self.info_kind.set_selected(2);
                self.info_plugin_editor.reset();
                self.info_obs.choose(&input);
            }
            Some(sdeck_plus::layers::DisplayBinding::ObsVolume { input }) => {
                self.info_kind.set_selected(3);
                self.info_plugin_editor.reset();
                self.info_obs.choose(&input);
            }
            None => {
                self.info_kind.set_selected(0);
                self.info_source.set_selected(0);
                self.info_plugin_editor.reset();
                self.info_obs.choose("");
            }
        }
        self.info_location.set_text(location);
        self.info_toggle.set_active(selected);
        self.update_info_visibility();
    }
}
