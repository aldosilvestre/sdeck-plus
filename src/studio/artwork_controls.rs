//! The strip picture controls and the keypad background's removal, and what a preview's
//! controls are connected to.

use crate::{
    action_catalog, binding_icon, button_swap, button_text_editor, control_name, dial_presets,
    feature_runtime, labeled, preview, replace_string_list, studio,
    ui::{self, overlay::Tone},
    ArtworkUi, BindingUi,
};
use gtk::{
    glib, prelude::*, ApplicationWindow, Box as GtkBox, Button, FileChooserAction,
    FileChooserNative, Label, Orientation, Picture, ResponseType,
};
use sdeck_plus::{
    binding_editor::ControlKind,
    binding_icons::BindingIcon,
    layers::{LayerStore, Trigger},
    local_artwork::ArtworkTarget,
};
use std::{cell::RefCell, rc::Rc};

/// Remove the keypad background of keypad page `layer` (the Stream Deck
/// Classic's) as one step of the history: the toast offers Undo, which puts the
/// same picture back unless the page got another background since.
pub(crate) fn remove_keypad_background(
    artwork: &ArtworkUi,
    ui: &BindingUi,
    runtime: &feature_runtime::FeatureRuntime,
    layer: &str,
) {
    // An import or a key swap is writing the pictures.
    if let Some(refusal) = runtime.binding_save_refusal() {
        ui.error(refusal.message());
        return;
    }
    let target = ArtworkTarget::TouchStripBackground;
    let owner = artwork
        .layers
        .borrow()
        .artwork_owner(layer, target)
        .to_owned();
    let has_background = match artwork.store.borrow().as_ref() {
        Some(store) => store.assigned_path_in_layer(&owner, target).is_some(),
        None => {
            ui.error("Artwork storage is unavailable; repair it and restart.");
            return;
        }
    };
    if !has_background {
        ui.report("This page has no background.", false);
        return;
    }
    let removed = ui
        .autosave
        .edit_artwork(&owner, target, "Background removed.", true, |store| {
            store.clear_in_layer(&owner, target)
        });
    match removed {
        Ok(_) => ui.status.set_text(""),
        Err(error) => ui.error(&format!("Could not remove the background: {error}")),
    }
}

pub(crate) fn register_picture(artwork: &ArtworkUi, target: ArtworkTarget, picture: &Picture) {
    artwork
        .pictures
        .borrow_mut()
        .push((target, picture.clone()));
}

pub(crate) fn connect_artwork_selection(
    button: &Button,
    picker: &gtk::DropDown,
    artwork: &ArtworkUi,
    target: ArtworkTarget,
) {
    let (picker, artwork) = (picker.clone(), artwork.clone());
    button.connect_clicked(move |_| {
        let targets = appearance_targets(&artwork.layers.borrow());
        match targets.iter().position(|item| *item == target) {
            Some(index) => picker.set_selected(index as u32),
            // Keys are not in the picker; their right-click menu reads this target.
            None => {
                artwork.selected_target.set(target);
                if let Some(editor) = artwork.text_editor.borrow().upgrade() {
                    editor.load_context(false);
                }
            }
        }
    });
}

/// Everything a preview's controls are connected to, again after each rebuild.
pub(crate) struct PreviewWiring {
    pub(crate) ui: BindingUi,
    pub(crate) layers: Rc<RefCell<LayerStore>>,
    pub(crate) artwork: ArtworkUi,
    pub(crate) runtime: feature_runtime::FeatureRuntime,
    pub(crate) text_editor: Rc<button_text_editor::ButtonTextEditor>,
    pub(crate) root: glib::WeakRef<GtkBox>,
    pub(crate) heading: Label,
    pub(crate) target_picker: gtk::DropDown,
}

impl PreviewWiring {
    pub(crate) fn connect(&self, view: &preview::PreviewView) {
        let keys = view.key_widgets();
        if let Some(root) = self.root.upgrade() {
            button_swap::connect(&keys, &self.artwork, &self.runtime, &root);
        }
        {
            // Right-click selects the key like a left click would, unless it already is.
            let ui = self.ui.clone();
            let artwork = self.artwork.clone();
            let weak_keys: Vec<_> = keys.iter().map(ObjectExt::downgrade).collect();
            self.text_editor.connect_context_menu(
                &keys,
                Rc::new(move |index| {
                    let number = (index + 1) as u8;
                    let current = ui.control_kind() == ControlKind::Button
                        && ui.control_number() == Some(number);
                    if !current {
                        if let Some(button) = weak_keys
                            .get(index)
                            .and_then(glib::WeakRef::upgrade)
                            .and_then(|key| key.downcast::<Button>().ok())
                        {
                            button.emit_clicked();
                        }
                    }
                    artwork.selected_target.get() == ArtworkTarget::Keypad(number)
                }),
            );
        }
        let model = view.model();
        self.follow_model(model);
        // Every key and dial of the model takes catalog and preset drops.
        if let Some(widgets) = view.catalog_widgets() {
            let ui = self.ui.clone();
            action_catalog::connect_drops(
                &widgets,
                &self.ui,
                &self.layers,
                &self.heading,
                Rc::new(move |action| ui.used(&studio::picker_entry_id(action))),
            );
            if model.dials > 0 {
                let target = dial_presets::PresetTarget {
                    ui: self.ui.clone(),
                    layers: self.layers.clone(),
                    heading: self.heading.clone(),
                    runtime: self.runtime.clone(),
                    artwork: self.artwork.clone(),
                };
                let ui = self.ui.clone();
                dial_presets::connect_drops(
                    &widgets,
                    target,
                    Rc::new(move |preset| ui.used(&studio::preset_entry_id(preset))),
                );
            }
        }
    }

    /// The strip picture picker lists the strip and the sections of the model.
    fn follow_model(&self, model: &'static sdeck_plus::device_model::DeviceModel) {
        let Some(list) = self
            .target_picker
            .model()
            .and_then(|model| model.downcast::<gtk::StringList>().ok())
        else {
            return;
        };
        let names: Vec<String> = {
            let layers = self.layers.borrow();
            if layers.model().id == model.id {
                // The shown touch page's merged sections are listed once.
                appearance_names(&layers)
            } else {
                ArtworkTarget::touch_for(model)
                    .into_iter()
                    .map(|target| touch_target_label(model, target))
                    .collect()
            }
        };
        let shown: Vec<String> = (0..list.n_items())
            .filter_map(|index| list.string(index).map(|name| name.to_string()))
            .collect();
        if shown != names {
            replace_string_list(&list, &names);
            self.target_picker.set_selected(0);
        }
    }
}

fn touch_target_label(
    model: &sdeck_plus::device_model::DeviceModel,
    target: ArtworkTarget,
) -> String {
    match target {
        ArtworkTarget::Keypad(key) => format!("Key {key}"),
        ArtworkTarget::TouchStripBackground if model.has_info_window() => "Info window".into(),
        ArtworkTarget::TouchStripBackground if model.has_keypad_background() => "Background".into(),
        ArtworkTarget::TouchStripBackground => "Touch strip background".into(),
        ArtworkTarget::EncoderZone(zone) => control_name(ControlKind::Touch, Some(zone)),
    }
}

/// The strip picture picker's targets on the shown touch page: the strip and
/// its sections, a merged section once (as its first section) and none of
/// the sections a merge takes in.
pub(crate) fn appearance_targets(layers: &LayerStore) -> Vec<ArtworkTarget> {
    let merged = layers.merged_sections(layers.active());
    ArtworkTarget::touch_for(layers.model())
        .into_iter()
        .filter(|target| match target {
            ArtworkTarget::EncoderZone(zone) => {
                !merged.iter().any(|span| span.absorbed().contains(zone))
            }
            _ => true,
        })
        .collect()
}

/// A target's name in the strip picture picker: a merged section names the
/// sections it covers ("Touch sections 2–3").
pub(crate) fn appearance_label(layers: &LayerStore, target: ArtworkTarget) -> String {
    match target {
        ArtworkTarget::EncoderZone(zone) => match layers.merged_section(layers.active(), zone) {
            Some(span) => format!("Touch sections {}–{}", span.first, span.last),
            None => touch_target_label(layers.model(), target),
        },
        _ => touch_target_label(layers.model(), target),
    }
}

/// The strip picture picker's names for the shown touch page.
fn appearance_names(layers: &LayerStore) -> Vec<String> {
    appearance_targets(layers)
        .into_iter()
        .map(|target| appearance_label(layers, target))
        .collect()
}

/// Make the strip picture picker list the targets of the shown touch page after
/// its merges changed, keeping the chosen target: a section a merge took in
/// becomes the merge, a key (chosen from the preview, never listed) stays.
pub(crate) fn refresh_appearance_targets(picker: &gtk::DropDown, artwork: &ArtworkUi) {
    let Some(list) = picker
        .model()
        .and_then(|model| model.downcast::<gtk::StringList>().ok())
    else {
        return;
    };
    let (targets, names, chosen) = {
        let layers = artwork.layers.borrow();
        let chosen = match artwork.selected_target.get() {
            ArtworkTarget::EncoderZone(zone) => {
                ArtworkTarget::EncoderZone(layers.section_span(layers.active(), zone).first)
            }
            other => other,
        };
        (
            appearance_targets(&layers),
            appearance_names(&layers),
            chosen,
        )
    };
    let shown: Vec<String> = (0..list.n_items())
        .filter_map(|index| list.string(index).map(|name| name.to_string()))
        .collect();
    if shown == names {
        return;
    }
    let previous = artwork.selected_target.get();
    replace_string_list(&list, &names);
    let index = targets.iter().position(|target| *target == chosen);
    picker.set_selected(index.unwrap_or(0) as u32);
    let chosen = match (index, chosen) {
        (Some(_), chosen) | (None, chosen @ ArtworkTarget::Keypad(_)) => chosen,
        (None, _) => targets
            .first()
            .copied()
            .unwrap_or(ArtworkTarget::TouchStripBackground),
    };
    artwork.selected_target.set(chosen);
    if chosen != previous {
        if let Some(editor) = artwork.text_editor.borrow().upgrade() {
            editor.load_context(false);
        }
    }
}

pub(crate) fn add_artwork_controls(
    parent: &GtkBox,
    window: &ApplicationWindow,
    artwork: &ArtworkUi,
) -> gtk::DropDown {
    let targets = gtk::StringList::new(
        &appearance_names(&artwork.layers.borrow())
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
    );
    let picker = gtk::DropDown::new(Some(targets), gtk::Expression::NONE);
    picker.add_css_class("artwork-target");
    let layers = artwork.layers.clone();
    let target_layers = artwork.layers.clone();
    let marker_layers = artwork.layers.clone();
    binding_icon::target_dropdown(
        &picker,
        Rc::new(move || appearance_targets(&target_layers.borrow())),
        Rc::new(move |target| {
            let layers = layers.borrow();
            let layer = layers.active();
            let action = match target {
                ArtworkTarget::Keypad(key) => layers.binding(layer, &Trigger::KeyPress(key)),
                ArtworkTarget::EncoderZone(zone) => layers
                    .binding(layer, &Trigger::ZoneTap(zone))
                    .or_else(|| layers.binding(layer, &Trigger::ZonePress(zone))),
                ArtworkTarget::TouchStripBackground => None,
            }?;
            let icon = BindingIcon::for_action(&action);
            icon.shown_on_controls().then(|| {
                let pages = layers.page_names();
                (
                    icon,
                    sdeck_plus::binding_editor::action_caption(&action, &pages),
                )
            })
        }),
        Rc::new(move || {
            let layers = marker_layers.borrow();
            (
                layers.model(),
                layers.merged_sections(layers.active()).to_vec(),
            )
        }),
    );
    parent.append(&labeled("Artwork target (active page)", &picker));
    let artwork_selection = artwork.clone();
    picker.connect_selected_notify(move |picker| {
        let targets = appearance_targets(&artwork_selection.layers.borrow());
        if let Some(target) = targets.get(picker.selected() as usize) {
            artwork_selection.selected_target.set(*target);
            if let Some(editor) = artwork_selection.text_editor.borrow().upgrade() {
                editor.load_context(false);
            }
        }
    });
    let controls = GtkBox::new(Orientation::Horizontal, 4);
    controls.add_css_class("artwork-controls");
    let choose = ui::button("image-x-generic-symbolic", "Image…");
    choose.set_tooltip_text(Some(
        "Choose an image for the current keypad or profile touchscreen page",
    ));
    let clear = ui::button("edit-clear-symbolic", "Clear");
    clear.set_tooltip_text(Some(
        "Clear the image on the current keypad or profile touchscreen page",
    ));
    controls.append(&choose);
    controls.append(&clear);
    parent.append(&controls);

    let available = artwork.store.borrow().is_some();
    choose.set_sensitive(available);
    clear.set_sensitive(available);
    // Weak: the window holds these buttons, so a strong one would keep both for good.
    choose.connect_clicked(glib::clone!(
        #[weak]
        window,
        #[strong]
        artwork,
        move |_| choose_artwork_image(&window, &artwork)
    ));
    clear.connect_clicked(glib::clone!(
        #[weak]
        window,
        #[strong]
        artwork,
        move |_| clear_artwork_image(&window, &artwork)
    ));
    picker
}

/// Ask for an image and assign it to the selected control.
pub(crate) fn choose_artwork_image(parent_window: &ApplicationWindow, artwork_ref: &ArtworkUi) {
    let owner = artwork_ref.capture_owner();
    let chooser = FileChooserNative::new(
        Some("Choose artwork"),
        Some(parent_window),
        FileChooserAction::Open,
        Some("Open"),
        Some("Cancel"),
    );
    let image_filter = gtk::FileFilter::new();
    image_filter.set_name(Some("PNG, JPG/JPEG and GIF images"));
    image_filter.add_mime_type("image/png");
    image_filter.add_mime_type("image/jpeg");
    image_filter.add_mime_type("image/gif");
    chooser.add_filter(&image_filter);
    let supported_filter = gtk::FileFilter::new();
    supported_filter.set_name(Some("All supported image formats"));
    supported_filter.add_pixbuf_formats();
    chooser.add_filter(&supported_filter);
    let artwork = artwork_ref.clone();
    let error_parent = parent_window.clone();
    // A native chooser is not a widget, so nothing else keeps it: dropped here, it would close
    // as soon as it opened. It holds itself until it answers.
    let held = RefCell::new(Some(chooser.clone()));
    chooser.connect_response(move |dialog, response| {
        if response == ResponseType::Accept {
            if let Some(path) = dialog.file().and_then(|file| file.path()) {
                if let Err(error) = artwork.import(&owner, &path) {
                    show_artwork_error(&error_parent, &format!("Could not assign image: {error}"));
                }
            }
        }
        dialog.destroy();
        held.take();
    });
    chooser.show();
}

/// Remove the image of the selected control on the active page.
pub(crate) fn clear_artwork_image(parent_window: &ApplicationWindow, artwork: &ArtworkUi) {
    let target = artwork.selected_target.get();
    let layer = {
        let layers = artwork.layers.borrow();
        layers.artwork_owner(layers.active(), target).to_owned()
    };
    let cleared = match artwork.autosave() {
        Some(autosave) => autosave.edit_artwork(&layer, target, "Saved", false, |store| {
            store.clear_in_layer(&layer, target)
        }),
        None => artwork
            .store
            .borrow_mut()
            .as_mut()
            .ok_or_else(|| "Artwork storage is unavailable".to_owned())
            .and_then(|store| {
                store
                    .clear_in_layer(&layer, target)
                    .map_err(|error| error.to_string())
            })
            .map(|()| false),
    };
    match cleared {
        Ok(true) => {}
        Ok(false) => artwork.refresh(true),
        Err(error) => {
            show_artwork_error(parent_window, &format!("Could not clear artwork: {error}"))
        }
    }
}

/// A picture that could not be assigned or cleared: a banner in the window, never a dialog.
pub(crate) fn show_artwork_error(window: &impl IsA<gtk::Window>, message: &str) {
    studio::banners::alert(window, Tone::Error, message);
}
