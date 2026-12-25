//! The editor's live information form: when a control can show information, and reading and
//! filling its fields.

use super::BindingUi;
use gtk::prelude::*;
use sdeck_plus::binding_editor::{ControlKind, EventKind};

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
