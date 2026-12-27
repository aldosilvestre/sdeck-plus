//! The control and event the editor is on: choosing them, naming them in words, and loading
//! what they hold into the form.

use super::{BindingUi, EditorChange};
use crate::{
    descendant_label, dropdown_value, event_from_label, event_label, plugin_ui, replace_choices,
    select_string_or_first,
};
use gtk::prelude::*;
use sdeck_plus::{
    binding_editor::{
        control_has_event, events_for_control, existing_action, trigger_from_selection_for,
        ControlKind, EventKind,
    },
    layers::{Action, LayerStore, Trigger},
};
use std::cell::RefCell;

impl BindingUi {
    pub(crate) fn reset_hold_mode(&self) {
        self.hold_reset.set(true);
        self.hold_toggle.set_active(false);
        self.hold_reset.set(false);
    }

    pub(crate) fn update_for_control(&self, reset_event: bool) {
        let _batch = self.batch();
        let _quiet = self.autosave.quiet();
        self.hold_toggle
            .set_visible(self.control_kind() == ControlKind::Button);
        // The window's option names it; every other control keeps its wording.
        if let Some(label) = descendant_label(self.info_toggle.upcast_ref()) {
            label.set_text(if self.control_kind() == ControlKind::Window {
                "Show live information on the window"
            } else {
                "Show live information on the key"
            });
        }
        let previous_event = dropdown_value(&self.event_model, self.event_picker.selected());
        let control = self.control_kind();
        let numbers: Vec<String> = match control {
            ControlKind::Button => self
                .model
                .get()
                .key_numbers()
                .map(|n| n.to_string())
                .collect(),
            ControlKind::Encoder => self
                .model
                .get()
                .dial_numbers()
                .map(|n| n.to_string())
                .collect(),
            // "Any" is the whole strip; the numbers are its sections.
            ControlKind::Touch => std::iter::once("Any".to_owned())
                .chain(self.model.get().zone_numbers().map(|n| n.to_string()))
                .collect(),
            ControlKind::TouchButton => self
                .model
                .get()
                .touch_button_numbers()
                .map(|n| n.to_string())
                .collect(),
            ControlKind::Window | ControlKind::Background => vec!["1".to_owned()],
        };
        replace_choices(
            &self.control_number_picker,
            &self.control_number_model,
            &numbers,
        );
        let events: Vec<String> = events_for_control(control)
            .into_iter()
            .map(event_label)
            .map(str::to_owned)
            .collect();
        replace_choices(&self.event_picker, &self.event_model, &events);
        if reset_event {
            self.event_picker.set_selected(0);
        } else if let Some(previous) = previous_event {
            select_string_or_first(&self.event_model, &self.event_picker, &previous);
        } else {
            self.event_picker.set_selected(0);
        }
    }

    pub(crate) fn select_control(
        &self,
        control: ControlKind,
        number: Option<u8>,
        reset_event: bool,
    ) -> Result<(), String> {
        // The catalog reselects its target before applying an action. Rebuilding
        // the number model for the same key emits selection notifications that
        // reset hold mode, incorrectly replacing the short action instead.
        if control == ControlKind::Button
            && self.control_kind() == control
            && self.control_number() == number
        {
            return Ok(());
        }
        let number = match control {
            ControlKind::Button => {
                let number = number.ok_or_else(|| "Select a key number.".to_string())?;
                if !self.model.get().is_valid_key(number) {
                    return Err(format!(
                        "key number must be 1 through {}",
                        self.model.get().keys()
                    ));
                }
                number
            }
            ControlKind::Encoder => {
                let model = self.model.get();
                if model.dials == 0 {
                    return Err(format!("the {} has no dials", model.name));
                }
                let number = number.ok_or_else(|| "Select a dial number.".to_string())?;
                if !self.model.get().is_valid_dial(number) {
                    return Err(format!(
                        "dial number must be 1 through {}",
                        self.model.get().dials
                    ));
                }
                number
            }
            ControlKind::Touch => {
                let model = self.model.get();
                if !model.has_touch() {
                    return Err(format!("the {} has no touch strip", model.name));
                }
                let number = number.unwrap_or(0);
                if number > self.model.get().zones() {
                    return Err(format!(
                        "touch section must be 0 (whole strip) through {}",
                        self.model.get().zones()
                    ));
                }
                number
            }
            ControlKind::TouchButton => {
                let model = self.model.get();
                if model.touch_buttons == 0 {
                    return Err(format!("the {} has no touch buttons", model.name));
                }
                let number = number.ok_or_else(|| "Select a touch button number.".to_string())?;
                if !model.is_valid_touch_button(number) {
                    return Err(format!(
                        "touch button number must be 1 through {}",
                        model.touch_buttons
                    ));
                }
                number
            }
            ControlKind::Window => {
                let model = self.model.get();
                if !model.has_info_window() {
                    return Err(format!("the {} has no information window", model.name));
                }
                let number = number.unwrap_or(1);
                if number != 1 {
                    return Err(format!("the {} has one information window", model.name));
                }
                number
            }
            ControlKind::Background => {
                let model = self.model.get();
                if !model.has_keypad_background() {
                    return Err(format!("the {} has no keypad background", model.name));
                }
                let number = number.unwrap_or(1);
                if number != 1 {
                    return Err(format!("the {} has one keypad background", model.name));
                }
                number
            }
        };
        self.apply_control(control, number, reset_event);
        Ok(())
    }

    /// Put the editor on a control that exists, rebuilding the number list.
    fn apply_control(&self, control: ControlKind, number: u8, reset_event: bool) {
        let _batch = self.batch();
        self.control_picker.set_selected(match control {
            ControlKind::Button => 0,
            ControlKind::Encoder => 1,
            ControlKind::Touch => 2,
            ControlKind::TouchButton => 3,
            ControlKind::Window => 4,
            ControlKind::Background => 5,
        });
        self.update_for_control(reset_event);
        self.control_number_picker
            .set_selected(u32::from(match control {
                ControlKind::Button
                | ControlKind::Encoder
                | ControlKind::TouchButton
                | ControlKind::Window
                | ControlKind::Background => number - 1,
                ControlKind::Touch => number,
            }));
        // The event kept from the control before may be one this one does not have.
        if !control_has_event(control, number, self.event_kind()) {
            self.event_picker.set_selected(0);
        }
    }

    pub(super) fn update_selection_summary(&self) {
        let selected = self.action_picker.selected();
        let summary = match self.control_kind() {
            ControlKind::Background => "Keypad artwork".to_owned(),
            ControlKind::Window => "Picture and live information".to_owned(),
            _ => {
                let event =
                    if self.hold_toggle.is_active() && self.control_kind() == ControlKind::Button {
                        "Hold"
                    } else {
                        event_label(self.event_kind())
                    };
                let action = if selected == 5 {
                    self.feature_editor
                        .selected_label()
                        .unwrap_or("More actions")
                        .into()
                } else {
                    self.action_picker
                        .selected_item()
                        .and_downcast::<gtk::StringObject>()
                        .map(|value| value.string())
                        .unwrap_or_default()
                };
                format!("{event} · {action}")
            }
        };
        self.selection_summary.set_text(&summary);
    }

    /// Tells the plugin editor and sidebar which control (and event) is being edited.
    pub(super) fn sync_plugin_control(&self) {
        self.plugins.set_control(Some(plugin_ui::plugin_control(
            self.control_kind(),
            self.event_kind(),
        )));
    }

    pub(crate) fn load_selected_binding(&self, layers: &RefCell<LayerStore>) {
        let _batch = self.batch();
        self.fill_from_selection(layers);
        self.tell(EditorChange::Shown);
    }

    fn fill_from_selection(&self, layers: &RefCell<LayerStore>) {
        // A section has no gesture of the whole strip: the form of one would edit what the
        // section does not own, unseen under Tap and Hold. Choosing Tap loads it again.
        if self.control_kind() == ControlKind::Touch
            && self.control_number().is_some_and(|number| {
                !control_has_event(ControlKind::Touch, number, self.event_kind())
            })
        {
            self.event_picker.set_selected(0);
        }
        // What was typed for the control the form shows now is saved to it before the form
        // shows another; a draft that cannot be saved is dropped, and the status says so.
        self.autosave.leave();
        self.autosave.filled(self.selection());
        // Loading fills the form: nothing in it is an edit, so nothing here saves.
        let _quiet = self.autosave.quiet();
        self.sync_plugin_control();
        self.feature_editor
            .set_touchscreen(self.control_kind() == ControlKind::Touch);
        // A key press or a key hold: the only events a multi action runs from.
        self.feature_editor
            .set_key_trigger(self.control_kind() == ControlKind::Button);
        self.clear_action_fields();
        // The keypad background has no binding: no action field applies.
        if self.control_kind() == ControlKind::Background {
            self.populate_action(&Action::None);
            self.status
                .set_text("Choose the page's background in How it looks.");
            self.mark_clean();
            return;
        }
        let (layer, trigger) = match self.selected_layer_and_trigger(layers) {
            Ok(selection) => selection,
            Err(error) if error.contains("does not exist on the") => {
                self.status.set_text(&error);
                self.mark_clean();
                return;
            }
            Err(_) => {
                self.status.set_text("Select a valid control event.");
                self.mark_clean();
                return;
            }
        };
        let (action, information) = {
            let store = layers.borrow();
            (
                existing_action(&store, &layer, &trigger),
                store.display_binding(&layer, &trigger),
            )
        };
        let has_information = information.is_some();
        self.populate_info(
            information,
            &sdeck_plus::info::load_location(layers.borrow().root()).unwrap_or_default(),
        );
        match action {
            Some(action) => {
                // The editor names the real file, not our link to it.
                let action =
                    sdeck_plus::asset_links::unlink_action(layers.borrow().root(), &action);
                self.populate_action(&action);
                self.populate_return(layers.borrow().page_return(&layer, &trigger));
                self.status.set_text("Binding loaded for editing.");
            }
            None => {
                self.populate_action(&Action::None);
                self.populate_return(None);
                self.status.set_text(if has_information {
                    "Information binding loaded for editing."
                } else {
                    "No binding exists for that control event."
                });
            }
        }
        self.update_action_visibility();
        self.mark_clean();
    }

    /// Selected control number; 0 means the whole touch strip.
    pub(crate) fn control_number(&self) -> Option<u8> {
        let value = dropdown_value(
            &self.control_number_model,
            self.control_number_picker.selected(),
        )?;
        if value == "Any" {
            Some(0)
        } else {
            value.parse().ok()
        }
    }

    pub(crate) fn selected_layer_and_control(
        &self,
        layers: &RefCell<LayerStore>,
    ) -> Result<(String, ControlKind, u8), String> {
        let layer = dropdown_value(&self.layer_model, self.layer_picker.selected())
            .ok_or_else(|| "Select a profile or page.".to_string())?;
        if !layers.borrow().layers().contains_key(&layer) {
            return Err("Selected profile or page no longer exists.".into());
        }
        let number = self
            .control_number()
            .ok_or_else(|| "Select a control number.".to_string())?;
        Ok((layer, self.control_kind(), number))
    }

    pub(crate) fn selected_layer_and_trigger(
        &self,
        layers: &RefCell<LayerStore>,
    ) -> Result<(String, Trigger), String> {
        let layer = dropdown_value(&self.layer_model, self.layer_picker.selected())
            .ok_or_else(|| "Select a profile or page.".to_string())?;
        if !layers.borrow().layers().contains_key(&layer) {
            return Err("Selected profile or page no longer exists.".into());
        }
        let number = self
            .control_number()
            .ok_or_else(|| "Select a control number.".to_string())?;
        if let Some(error) = sdeck_plus::binding_editor::control_number_error(
            self.model.get(),
            self.control_kind(),
            number,
        ) {
            return Err(error);
        }
        let trigger = if self.control_kind() == ControlKind::Button {
            sdeck_plus::key_hold_editor::key_trigger_for(
                self.model.get(),
                number,
                self.hold_toggle.is_active(),
            )
        } else {
            trigger_from_selection_for(
                self.model.get(),
                self.control_kind(),
                number,
                self.event_kind(),
            )
        }
        .map_err(|error| error.0)?;
        let owner = layers
            .borrow()
            .binding_layer(&layer, &trigger)
            .map(|data| data.name.clone())
            .unwrap_or(layer);
        Ok((owner, trigger))
    }

    pub(crate) fn control_kind(&self) -> ControlKind {
        match self.control_picker.selected() {
            1 => ControlKind::Encoder,
            2 => ControlKind::Touch,
            3 => ControlKind::TouchButton,
            4 => ControlKind::Window,
            5 => ControlKind::Background,
            _ => ControlKind::Button,
        }
    }

    pub(crate) fn event_kind(&self) -> EventKind {
        let label = dropdown_value(&self.event_model, self.event_picker.selected())
            .unwrap_or_else(|| "Press".into());
        if label == "Press" && matches!(self.control_kind(), ControlKind::Encoder) {
            EventKind::EncoderPress
        } else {
            event_from_label(&label)
        }
    }
}
