//! The parts of the step panel that act on the stores: the footer's Test action and Remove
//! buttons, and step 2's pictures of the touch strip and its sections, the information window or
//! the keypad background.

use crate::{
    add_artwork_controls, autosave, binding_identity, binding_tool,
    feature_runtime::{CommitError, FeatureRuntime},
    remove_keypad_background, ui, ArtworkUi, BindingUi,
};
use gtk::{prelude::*, ApplicationWindow, Box as GtkBox, Button, Label, Orientation};
use sdeck_plus::{binding_editor::ControlKind, device_model::DeviceModel, layers::LayerStore};
use std::{cell::RefCell, rc::Rc};

/// Step 2's picture controls for what is not a key.
pub(super) struct Appearance {
    pub(super) root: GtkBox,
    /// The picker of the strip and its sections.
    pub(super) target_picker: gtk::DropDown,
}

impl Appearance {
    pub(super) fn new(
        window: &ApplicationWindow,
        model: &'static DeviceModel,
        artwork: &ArtworkUi,
        feature_runtime: &FeatureRuntime,
    ) -> Self {
        let root = GtkBox::new(Orientation::Vertical, 4);
        root.add_css_class("appearance-section");
        let heading = Label::new(Some(if model.has_info_window() {
            "Window picture"
        } else if model.has_keypad_background() {
            "Background picture"
        } else {
            "Artwork and touch sections"
        }));
        heading.add_css_class("text-options-label");
        heading.set_xalign(0.0);
        root.append(&heading);
        let content = GtkBox::new(Orientation::Vertical, 8);
        let target_picker = add_artwork_controls(&content, window, artwork);
        feature_runtime.attach_appearance_targets(&target_picker);
        let hint = Label::new(Some(if model.has_info_window() {
            "Each keypad page has its own window picture and live information."
        } else if model.has_keypad_background() {
            "Each keypad page has its own background, shown behind every key without a picture of its own."
        } else {
            "Touchscreen pages belong to the profile, independently of keypad pages and folders."
        }));
        hint.add_css_class("muted");
        hint.set_xalign(0.0);
        hint.set_wrap(true);
        hint.set_max_width_chars(32);
        content.append(&hint);
        root.append(&content);
        root.set_visible(false);
        Self {
            root,
            target_picker,
        }
    }
}

/// The footer's buttons.
pub(super) struct Actions {
    pub(super) remove: Button,
    pub(super) test: Button,
}

impl Actions {
    pub(super) fn new(
        layers: &Rc<RefCell<LayerStore>>,
        artwork: &ArtworkUi,
        binding_ui: &BindingUi,
        feature_runtime: &FeatureRuntime,
        window: &ApplicationWindow,
    ) -> Self {
        let remove = ui::button("sdeck-remove-symbolic", "Remove");
        remove.set_tooltip_text(Some(
            "Remove binding\nDeletes the whole control's configuration: every event, page return and live information. Its text and picture stay. Undo brings it back.",
        ));
        remove.update_property(&[gtk::accessible::Property::Label("Remove binding")]);
        remove.add_css_class("destructive-action");
        remove.add_css_class("remove-binding");
        remove.add_css_class("flat");
        let test = binding_tool(
            "media-playback-start-symbolic",
            "Test action",
            "Runs the saved action now. Saving a binding never runs it.",
        );
        {
            let ui = binding_ui.clone();
            let layers = layers.clone();
            let runtime = feature_runtime.clone();
            test.connect_clicked(move |_| {
                // What runs is what is saved: the edit typed so far is saved first, and a form
                // that cannot be saved refuses, saying inline what is missing.
                if let Err(message) = ui.autosave.ready_to_test() {
                    ui.status.set_text(&message);
                    return;
                }
                match ui.selected_layer_and_trigger(&layers) {
                    Ok((layer, trigger)) => {
                        // The saved action, as the form shows it: a sound or a file by its
                        // real path, not through the app's link to it.
                        let (action, page_return) = {
                            let store = layers.borrow();
                            (
                                store.binding(&layer, &trigger).map(|action| {
                                    sdeck_plus::asset_links::unlink_action(store.root(), &action)
                                }),
                                store.page_return(&layer, &trigger),
                            )
                        };
                        if let Some(action) = action {
                            runtime.execute_with_return(
                                binding_identity(&layer, &trigger),
                                action,
                                page_return,
                            );
                        }
                    }
                    Err(error) => ui.error(&error),
                }
            });
        }
        {
            let layers = layers.clone();
            let runtime = feature_runtime.clone();
            let ui = binding_ui.clone();
            let artwork = artwork.clone();
            remove.connect_clicked(move |_| {
                // Remove acts on what is saved: the edit typed so far is saved first.
                ui.autosave.flush();
                match ui.selected_layer_and_control(&layers) {
                    // The keypad background's only configuration is its picture, on
                    // the shown page like Image… and Clear.
                    Ok((_, ControlKind::Background, _)) => {
                        let page = layers.borrow().active().to_owned();
                        remove_keypad_background(&artwork, &ui, &runtime, &page);
                    }
                    Ok((page, control, number)) => {
                        let empty = layers
                            .borrow()
                            .snapshot_control(&page, control, number)
                            .is_ok_and(|snapshot| snapshot.is_empty());
                        if empty {
                            ui.report("No binding exists for that control.", false);
                            return;
                        }
                        // The whole control goes, whichever of its events is selected, and the
                        // history takes it back like any other edit.
                        let committed =
                            runtime.commit_recorded_edit(&page, control, number, |store| {
                                store.unbind_control(&page, control, number).map(|_| ())
                            });
                        match committed {
                            Ok(((), id, edit)) => {
                                // An unfinished form goes with the control it was for.
                                ui.autosave.discard_draft();
                                let step = ui.autosave.recorded(edit, id, true);
                                // The form shows what is stored now: nothing.
                                ui.load_selected_binding(&layers);
                                // Only the toast confirms the removal. Loading the form records
                                // a status here: the status is left empty.
                                ui.status.set_text("");
                                ui::clear_feedback(&ui.status);
                                ui.refresh_summaries(&layers);
                                artwork.refresh(true);
                                ui.autosave
                                    .offer("Control configuration removed.", step, false);
                            }
                            Err(CommitError::Refused(refusal)) => ui.error(refusal.message()),
                            Err(CommitError::Invalid(error)) => {
                                ui.error(&format!("Could not remove binding: {error}"));
                            }
                        }
                    }
                    Err(error) => ui.error(&error),
                }
            });
        }
        // Ctrl+Z undoes outside text fields.
        autosave::install_shortcut(&binding_ui.autosave, window);
        Self { remove, test }
    }
}
