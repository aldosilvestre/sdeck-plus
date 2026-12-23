//! The Inspector: the selected control's heading and summary, the action form, the options, the
//! Appearance section, the autosave line and the Undo, Test action and Remove binding buttons.
//! The form saves as it is edited (see `autosave`); Undo stands where Save binding stood.

use crate::{
    add_artwork_controls, autosave, binding_identity, binding_tool, button_text_editor, card,
    control_heading,
    feature_runtime::{CommitError, FeatureRuntime},
    inspector_heading, labeled, remove_keypad_background, stable_width, studio_heading, ui,
    ArtworkUi, BindingUi, INSPECTOR_WIDTH,
};
use gtk::{prelude::*, ApplicationWindow, Box as GtkBox, Label, Orientation};
use sdeck_plus::{binding_editor::ControlKind, layers::LayerStore};
use std::{cell::RefCell, rc::Rc};

pub(super) struct Inspector {
    /// The panel, at its fixed width, in the grid's last column.
    pub(super) root: stable_width::StableWidth,
    /// The action's fields and options.
    pub(super) form: GtkBox,
    /// Names the control being edited; the preview and the catalog follow it.
    pub(super) heading: Label,
    /// The Appearance section's picker of the strip and its sections.
    pub(super) target_picker: gtk::DropDown,
    pub(super) text_editor: Rc<button_text_editor::ButtonTextEditor>,
    #[cfg(test)]
    pub(super) artwork_section: gtk::Expander,
}

impl Inspector {
    /// Builds the panel and wires its buttons. `toast` carries Undo for a removed binding.
    pub(super) fn new(
        window: &ApplicationWindow,
        layers: &Rc<RefCell<LayerStore>>,
        artwork: &ArtworkUi,
        binding_ui: &BindingUi,
        feature_runtime: &FeatureRuntime,
        toast: &ui::Toast,
    ) -> Self {
        let settings_card = card();
        settings_card.add_css_class("editor-card");
        let settings_heading = Label::new(Some(&control_heading(ControlKind::Button, Some(1))));
        settings_heading.add_css_class("section-label");
        settings_heading.add_css_class("control-heading");
        settings_heading.set_xalign(0.0);
        settings_heading.set_hexpand(true);
        settings_heading.set_ellipsize(gtk::pango::EllipsizeMode::End);
        settings_heading.connect_label_notify(|heading| {
            heading.set_tooltip_text(Some(&heading.text()));
        });
        settings_card.append(&studio_heading("Inspector"));
        let selection = GtkBox::new(Orientation::Horizontal, 10);
        selection.add_css_class("inspector-selection");
        selection.append(&binding_ui.inspector_icon);
        let details = GtkBox::new(Orientation::Vertical, 4);
        details.append(&settings_heading);
        details.append(&binding_ui.inspector_summary);
        selection.append(&details);
        settings_card.append(&selection);
        let form = GtkBox::new(Orientation::Vertical, 10);
        form.set_hexpand(true);
        settings_card.set_spacing(12);
        settings_card.set_hexpand(false);
        let selector_row = GtkBox::new(Orientation::Vertical, 10);
        selector_row.append(&labeled("Event", &binding_ui.event_picker));
        selector_row.append(&labeled("Action", &binding_ui.action_picker));
        // A key has one event and takes its action from the catalog, so only
        // dials and the touch strip show these selectors.
        selector_row.set_visible(false);
        form.append(&selector_row);
        form.append(&binding_ui.hold_toggle);
        form.append(&binding_ui.action_guidance);
        form.append(&binding_ui.layer_target_row);
        let action_fields = binding_ui
            .core_fields()
            .adaptive_fields(&binding_ui.action_picker);
        form.append(&action_fields);
        form.append(&binding_ui.feature_editor.root);
        form.append(&*binding_ui.plugin_editor);
        let options_heading = inspector_heading("Options");
        binding_ui
            .return_toggle
            .bind_property("visible", &options_heading, "visible")
            .sync_create()
            .build();
        form.append(&options_heading);
        form.append(&binding_ui.return_toggle);
        form.append(&binding_ui.return_row);
        let remove_binding = binding_tool(
            "sdeck-remove-symbolic",
            "Remove binding",
            "Deletes the whole control's configuration: every event, page return and live information. Undo brings it back.",
        );
        remove_binding.add_css_class("destructive-action");
        remove_binding.add_css_class("remove-binding");
        let test_action = binding_tool(
            "media-playback-start-symbolic",
            "Test action",
            "Runs the saved action now. Saving a binding never runs it.",
        );
        let binding_actions = GtkBox::new(Orientation::Vertical, 8);
        binding_actions.add_css_class("inspector-actions");
        // Undo stands where Save binding stood: nothing is saved by hand any more.
        binding_actions.append(binding_ui.autosave.undo_button());
        binding_actions.append(&test_action);
        binding_actions.append(&remove_binding);
        let artwork_content = GtkBox::new(Orientation::Vertical, 12);
        let target_picker = add_artwork_controls(&artwork_content, window, artwork);
        feature_runtime.attach_appearance_targets(&target_picker);
        let text_editor = button_text_editor::ButtonTextEditor::new(artwork);
        *artwork.text_editor.borrow_mut() = Rc::downgrade(&text_editor);
        text_editor.follow_page_label(&feature_runtime.indicator);
        text_editor.attach_image_controls(window);
        let appearance = GtkBox::new(Orientation::Vertical, 4);
        appearance.add_css_class("appearance-section");
        // Keys are styled from their right-click menu and dials have no artwork,
        // so only the touch strip and its sections (or the information window)
        // show this section.
        appearance.set_visible(false);
        appearance.append(&gtk::Separator::new(Orientation::Horizontal));
        let appearance_heading = inspector_heading("Appearance");
        appearance_heading.set_hexpand(true);
        let appearance_tools = GtkBox::new(Orientation::Horizontal, 12);
        appearance_tools.append(&appearance_heading);
        appearance.append(&appearance_tools);
        let editor = Rc::downgrade(&text_editor);
        let appearance_weak = appearance.downgrade();
        let selector_row_weak = selector_row.downgrade();
        let feature_editor = binding_ui.feature_editor.clone();
        // The initial control is a key.
        feature_editor.set_pickers_hidden(true);
        binding_ui
            .control_picker
            .connect_selected_notify(move |picker| {
                if let Some(row) = selector_row_weak.upgrade() {
                    // A key takes its action from the catalog; the information
                    // window (4) and the keypad background (5) take none.
                    row.set_visible(!matches!(picker.selected(), 0 | 4 | 5));
                }
                feature_editor.set_pickers_hidden(picker.selected() == 0);
                if let Some(editor) = editor.upgrade() {
                    editor.set_control_available(picker.selected() == 0);
                }
                if let Some(appearance) = appearance_weak.upgrade() {
                    // Only the touch strip and its sections, the information
                    // window or the keypad background have artwork to set here.
                    appearance.set_visible(matches!(picker.selected(), 2 | 4 | 5));
                }
            });
        let window_model = layers.borrow().model().has_info_window();
        let background_model = layers.borrow().model().has_keypad_background();
        let artwork_section = gtk::Expander::new(Some(if window_model {
            "Window picture"
        } else if background_model {
            "Background picture"
        } else {
            "Artwork and touch zones"
        }));
        artwork_section.set_child(Some(&artwork_content));
        appearance.append(&artwork_section);
        form.append(&appearance);
        let layer_hint = Label::new(Some(if window_model {
            "Each keypad page has its own window picture and live information."
        } else if background_model {
            "Each keypad page has its own background, shown behind every key without a picture of its own."
        } else {
            "Touchscreen pages belong to the profile, independently of keypad pages and folders."
        }));
        layer_hint.add_css_class("muted");
        layer_hint.set_xalign(0.0);
        layer_hint.set_wrap(true);
        layer_hint.set_max_width_chars(32);
        artwork_content.append(&layer_hint);
        {
            let ui = binding_ui.clone();
            let layers = layers.clone();
            let runtime = feature_runtime.clone();
            test_action.connect_clicked(move |_| {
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
            let toast = toast.clone();
            remove_binding.connect_clicked(move |_| {
                // Remove acts on what is saved: the edit typed so far is saved first.
                ui.autosave.flush();
                match ui.selected_layer_and_control(&layers) {
                    // The keypad background's only configuration is its picture, on
                    // the shown page like Image… and Clear.
                    Ok((_, ControlKind::Background, _)) => {
                        // An import or a key swap is writing the pictures.
                        if let Some(refusal) = runtime.binding_save_refusal() {
                            ui.error(refusal.message());
                            return;
                        }
                        let page = layers.borrow().active().to_owned();
                        remove_keypad_background(&artwork, &ui, &toast, &runtime, &page);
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
        form.set_margin_end(16);
        // Let GTK allocate all remaining height to the form, keeping its actions fixed. The form
        // scrolls vertically only: sideways it always shows whole.
        let settings_scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vscrollbar_policy(gtk::PolicyType::Automatic)
            .vexpand(true)
            .hexpand(true)
            .child(&form)
            .build();
        settings_scroll.add_css_class("settings-scroll");
        settings_card.append(&settings_scroll);
        // What autosave says about the form: Autosaved, or what is missing.
        let autosave_line = binding_ui.autosave.status();
        autosave_line.set_margin_end(16);
        settings_card.append(autosave_line);
        settings_card.append(&binding_actions);
        let inspector = stable_width::StableWidth::fixed(&settings_card, INSPECTOR_WIDTH);
        inspector.set_vexpand(true);
        Self {
            root: inspector,
            form,
            heading: settings_heading,
            target_picker,
            text_editor,
            #[cfg(test)]
            artwork_section,
        }
    }
}
