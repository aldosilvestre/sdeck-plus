//! The action form's fields: showing the ones the chosen action needs, reading them into a
//! binding, filling them from one, and reporting their edits to autosave.

use super::{BindingUi, EditorChange};
use crate::{
    action_form, add_plugin_row, autosave, bound_layer_picker, bound_page_picker, dropdown_value,
    labeled, plugin_ui, replace_string_list, select_string,
};
use gtk::{prelude::*, Box as GtkBox, CheckButton, Entry, Orientation};
use sdeck_plus::{
    binding_editor::{ActionKind, ControlKind},
    layers::{Action, LayerStore, Trigger},
    organization::PageNames,
};
use std::cell::RefCell;

/// The widgets of "Return to a page afterwards", under the names the editor keeps them by.
pub(super) struct ReturnRow {
    pub(super) return_toggle: CheckButton,
    pub(super) return_target: gtk::DropDown,
    pub(super) return_model: gtk::StringList,
    pub(super) return_seconds: Entry,
    pub(super) return_row: GtkBox,
}

impl ReturnRow {
    /// Build the toggle and its row, hidden until the toggle is on.
    pub(super) fn new() -> Self {
        let return_toggle = CheckButton::with_label("Return to a page afterwards");
        return_toggle.set_tooltip_text(Some(
            "After this action runs, move once to the page you choose.",
        ));
        let return_model = gtk::StringList::new(&[]);
        let return_target = gtk::DropDown::new(Some(return_model.clone()), gtk::Expression::NONE);
        bound_layer_picker(&return_target);
        let return_seconds = Entry::builder()
            .text("60")
            .placeholder_text("90")
            .width_chars(8)
            .build();
        let return_row = GtkBox::new(Orientation::Vertical, 12);
        return_row.append(&labeled(
            "Return to (profile, folder or page)",
            &return_target,
        ));
        return_row.append(&labeled(
            "After how many seconds (1–86400)",
            &return_seconds,
        ));
        return_row.set_visible(false);
        let row = return_row.clone();
        return_toggle.connect_toggled(move |toggle| row.set_visible(toggle.is_active()));
        Self {
            return_toggle,
            return_target,
            return_model,
            return_seconds,
            return_row,
        }
    }
}

impl BindingUi {
    pub(crate) fn update_action_visibility(&self) {
        let _batch = self.batch();
        // Showing the form for the chosen action sets fields: not an edit by itself.
        let _quiet = self.autosave.quiet();
        let kind = self.action_kind();
        self.update_selection_summary();
        self.return_toggle.set_visible(kind != ActionKind::None);
        self.return_row
            .set_visible(kind != ActionKind::None && self.return_toggle.is_active());
        self.feature_editor
            .show_direct_sound(self.action_picker.selected() == 6);
        action_form::show_guidance(&self.action_guidance, kind);
        // "Do nothing" needs no explaining on a key, the information window
        // or the keypad background, whose selectors are hidden.
        let idle_key = kind == ActionKind::None
            && matches!(
                self.control_kind(),
                ControlKind::Button | ControlKind::Window | ControlKind::Background
            );
        self.action_guidance
            .set_visible(!matches!(kind, ActionKind::Extended | ActionKind::Plugin) && !idle_key);
        self.feature_editor
            .root
            .set_visible(matches!(kind, ActionKind::Extended));
        self.plugin_editor
            .set_visible(matches!(kind, ActionKind::Plugin));
        self.sync_plugin_control();
        self.core_fields().show(kind);
        self.tell(EditorChange::Shown);
    }

    /// The basic action fields, as shared with the step form of a multi action.
    pub(crate) fn core_fields(&self) -> action_form::CoreFields {
        action_form::CoreFields {
            layer_target_model: self.layer_target_model.clone(),
            layer_target_picker: self.layer_target_picker.clone(),
            text_entry: self.text_entry.clone(),
            application_entry: self.application_entry.clone(),
            args_view: self.args_view.clone(),
            super_mod: self.super_mod.clone(),
            shift_mod: self.shift_mod.clone(),
            ctrl_mod: self.ctrl_mod.clone(),
            alt_mod: self.alt_mod.clone(),
            layer_target_row: self.layer_target_row.clone(),
            text_row: self.text_row.clone(),
            application_row: self.application_row.clone(),
            args_row: self.args_row.clone(),
            modifier_row: self.modifier_row.clone(),
        }
    }

    /// The destination pickers show what `pages` calls each layer key they hold.
    pub(crate) fn name_destinations(&self, pages: &PageNames) {
        let _quiet = self.autosave.quiet();
        bound_page_picker(&self.layer_target_picker, pages);
        bound_page_picker(&self.return_target, pages);
    }

    pub(crate) fn refresh_layer_targets(&self, names: &[String]) {
        // Refilling the page lists moves the pickers: that is not an edit.
        let _quiet = self.autosave.quiet();
        replace_string_list(&self.layer_target_model, names);
        self.layer_target_picker.set_selected(0);
        replace_string_list(&self.return_model, names);
        self.return_target.set_selected(0);
    }

    /// Adds the "Plugin action" row once a plugin exists or a plugin binding is shown, so
    /// an installation without plugins offers no empty choice.
    pub(crate) fn ensure_plugin_row(&self) {
        add_plugin_row(&self.action_picker);
    }

    /// Snapshot of every editable field, compared with the last loaded or saved state.
    pub(crate) fn fingerprint(&self) -> String {
        let buffer = self.args_view.buffer();
        [
            self.hold_toggle.is_active().to_string(),
            self.action_picker.selected().to_string(),
            self.layer_target_picker.selected().to_string(),
            self.text_entry.text().to_string(),
            self.application_entry.text().to_string(),
            buffer
                .text(&buffer.start_iter(), &buffer.end_iter(), false)
                .to_string(),
            self.shortcut_modifiers().join("+"),
            self.return_toggle.is_active().to_string(),
            self.return_target.selected().to_string(),
            self.return_seconds.text().to_string(),
            self.info_toggle.is_active().to_string(),
            self.info_kind.selected().to_string(),
            self.info_source.selected().to_string(),
            self.info_location.text().to_string(),
            self.info_obs.chosen(),
            // Like the plugin action below: the plugin list can change under an idle editor, so
            // only a plugin value the user is choosing counts.
            if self.info_toggle.is_active() && self.info_kind.selected() == 1 {
                self.info_plugin_editor.snapshot()
            } else {
                String::new()
            },
            self.feature_editor.snapshot(),
            // The plugin list can change under an idle editor; only a plugin draft counts.
            if self.action_kind() == ActionKind::Plugin {
                self.plugin_editor.snapshot()
            } else {
                String::new()
            },
        ]
        .join("\u{1f}")
    }

    /// Treat the current fields as saved: later edits are measured against them.
    pub(crate) fn mark_clean(&self) {
        *self.baseline.borrow_mut() = Some(self.fingerprint());
    }

    /// The fields hold an edit that is not on disk (its write failed): they read as changed,
    /// so nothing treats them as saved.
    pub(crate) fn mark_unsaved(&self) {
        // A fingerprint joins every field with a separator, so no editor state equals this.
        *self.baseline.borrow_mut() = Some(String::from("unsaved"));
    }

    fn on_edited(&self, kind: autosave::EditKind) {
        self.update_shortcut_preview();
        self.autosave.edited(kind);
    }

    /// True when an editor field differs from the binding last loaded or saved: an edit that
    /// waits for its pause, cannot be saved yet, or whose write failed.
    #[cfg(test)]
    pub(crate) fn is_dirty(&self) -> bool {
        self.baseline
            .borrow()
            .as_ref()
            .is_some_and(|saved| *saved != self.fingerprint())
    }

    fn update_shortcut_preview(&self) {
        let text = if self.action_kind() == ActionKind::Shortcut {
            action_form::chord_preview(&self.shortcut_modifiers(), &self.text_entry.text())
        } else {
            String::new()
        };
        self.shortcut_preview.set_text(&text);
        self.shortcut_preview.set_visible(!text.is_empty());
    }

    /// Every field of the form reports its edits to autosave: free text after a pause (or
    /// Enter, or leaving the field), everything else at once. The action picker is connected
    /// by [`Self::connect_action_picker`], after the handler that shows its form.
    pub(super) fn connect_dirty_tracking(&self) {
        use autosave::EditKind::{Choice, Text};
        let notify = {
            let ui = self.clone();
            move |kind| ui.on_edited(kind)
        };
        let entered = {
            let autosave = self.autosave.clone();
            move || {
                autosave.flush();
            }
        };
        self.core_fields()
            .connect_edited(notify.clone(), entered.clone());
        for entry in [&self.return_seconds, &self.info_location] {
            let notify = notify.clone();
            entry.connect_changed(move |_| notify(Text));
            let entered = entered.clone();
            entry.connect_activate(move |_| entered());
        }
        for picker in [&self.return_target, &self.info_source, &self.info_kind] {
            let notify = notify.clone();
            picker.connect_selected_notify(move |_| notify(Choice));
        }
        for check in [&self.return_toggle, &self.info_toggle] {
            let notify = notify.clone();
            check.connect_toggled(move |_| notify(Choice));
        }
        self.info_plugin_editor.connect_edited(notify.clone());
        let obs_notify = notify.clone();
        self.info_obs.connect_changed(move || obs_notify(Choice));
        self.plugin_editor.connect_edited(notify.clone());
        let ui = self.clone();
        self.feature_editor.connect_edited(move |kind| {
            if ui.action_picker.selected() == 5 {
                ui.update_selection_summary();
            }
            notify(kind);
            ui.tell(EditorChange::Shown);
        });
    }

    /// The action picker reports its edits once its form shows the chosen action, so what is
    /// read is the form of that action, not the one it replaced.
    pub(crate) fn connect_action_picker(&self) {
        let ui = self.clone();
        self.action_picker.connect_selected_notify(move |_| {
            ui.update_action_visibility();
            ui.on_edited(autosave::EditKind::Choice);
        });
    }

    pub(crate) fn binding_from_widgets(
        &self,
        layers: &RefCell<LayerStore>,
    ) -> Result<(String, Trigger, Action), String> {
        let (layer, trigger) = self.selected_layer_and_trigger(layers)?;
        // The information window runs nothing; its entry carries what it shows.
        if trigger == Trigger::Window {
            return Ok((layer, trigger, Action::None));
        }
        if matches!(self.action_kind(), ActionKind::Plugin) {
            self.plugin_editor.claim();
            return Ok((
                layer,
                trigger,
                Action::Feature(sdeck_plus::features::FeatureAction::Plugin(
                    self.plugin_editor.binding()?,
                )),
            ));
        }
        if matches!(self.action_kind(), ActionKind::Extended) {
            return Ok((
                layer,
                trigger,
                Action::Feature(self.feature_editor.parse()?),
            ));
        }
        let action = {
            let store = layers.borrow();
            self.core_fields().action(&store, self.action_kind())?
        };
        Ok((layer, trigger, action))
    }

    pub(crate) fn page_return_from_widgets(
        &self,
    ) -> Result<Option<sdeck_plus::layers::PageReturn>, String> {
        if self.action_kind() == ActionKind::None || !self.return_toggle.is_active() {
            return Ok(None);
        }
        let layer = dropdown_value(&self.return_model, self.return_target.selected())
            .ok_or("Select the page to return to.")?;
        let seconds = self
            .return_seconds
            .text()
            .parse()
            .map_err(|error| format!("Return delay in seconds: {error}"))?;
        let value = sdeck_plus::layers::PageReturn { layer, seconds };
        value.validate().map_err(|error| error.to_string())?;
        Ok(Some(value))
    }

    pub(super) fn populate_return(&self, value: Option<sdeck_plus::layers::PageReturn>) {
        let _quiet = self.autosave.quiet();
        match &value {
            Some(value) => select_string(&self.return_model, &self.return_target, &value.layer),
            None => self.return_target.set_selected(0),
        }
        self.return_seconds
            .set_text(&value.as_ref().map_or(60, |value| value.seconds).to_string());
        self.return_toggle.set_active(value.is_some());
    }

    pub(crate) fn clear_action_fields(&self) {
        let _batch = self.batch();
        let _quiet = self.autosave.quiet();
        self.populate_info(None, "");
        self.populate_return(None);
        self.feature_editor.reset();
        self.plugin_editor.reset();
        self.core_fields().clear();
    }

    pub(crate) fn populate_action(&self, action: &Action) {
        let _batch = self.batch();
        let _quiet = self.autosave.quiet();
        match action {
            Action::None => self.action_picker.set_selected(7),
            Action::Feature(sdeck_plus::features::FeatureAction::Plugin(binding)) => {
                self.ensure_plugin_row();
                self.action_picker.set_selected(plugin_ui::PLUGIN_PICKER);
                self.plugin_editor.populate(binding);
            }
            Action::Feature(feature) => {
                self.action_picker.set_selected(
                    if matches!(
                        feature,
                        sdeck_plus::features::FeatureAction::Desktop(
                            sdeck_plus::desktop_actions::DesktopAction::PlayAudio { .. }
                        )
                    ) {
                        6
                    } else {
                        5
                    },
                );
                self.feature_editor.populate(feature);
            }
            basic => {
                if let Some(index) = action_form::core_index(basic) {
                    self.action_picker.set_selected(index);
                }
                self.core_fields().populate(basic);
            }
        }
        self.update_action_visibility();
    }

    pub(crate) fn action_kind(&self) -> ActionKind {
        match self.action_picker.selected() {
            1 => ActionKind::RunCommand,
            2 => ActionKind::OpenApplication,
            3 => ActionKind::Shortcut,
            4 => ActionKind::EmitLegacy,
            5 | 6 => ActionKind::Extended,
            7 => ActionKind::None,
            plugin_ui::PLUGIN_PICKER => ActionKind::Plugin,
            _ => ActionKind::MoveToLayer,
        }
    }

    pub(crate) fn shortcut_modifiers(&self) -> Vec<String> {
        self.core_fields().modifiers()
    }
}
