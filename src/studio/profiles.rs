//! The profile part of the Studio: the picker and the New profile form the editor reads, the two
//! profile dialogs with the OBS menu and the connection badge that sit beside the profile tabs,
//! and the handlers that follow a profile change.
//!
//! The profile tabs themselves belong to the feature runtime; this module only fills their
//! action widgets and opens the dialogs.

use crate::{
    bound_layer_picker, feature_runtime::FeatureRuntime, labeled, layer_index, new_profile_tooltip,
    replace_string_list, select_layer, ui, ArtworkUi, BindingUi,
};
use gtk::{prelude::*, ApplicationWindow, Box as GtkBox, Button, Entry, Label, Orientation};
use sdeck_plus::layers::LayerStore;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

/// The profile picker and the form that creates a profile.
pub(super) struct ProfileForm {
    /// The picker the editor reads the selected profile from.
    pub(super) picker: gtk::DropDown,
    pub(super) model: gtk::StringList,
    name: Entry,
    /// Creating a profile writes the organization, so a body without one switches it off.
    pub(super) create: Button,
    error: Label,
    /// The body of the New profile dialog.
    form: GtkBox,
}

impl ProfileForm {
    pub(super) fn new(layers: &Rc<RefCell<LayerStore>>) -> Self {
        let layer_model = gtk::StringList::new(&[]);
        for name in layers.borrow().names() {
            layer_model.append(&name);
        }
        let layer_picker = gtk::DropDown::new(Some(layer_model.clone()), gtk::Expression::NONE);
        bound_layer_picker(&layer_picker);
        layer_picker.set_hexpand(true);
        layer_picker.set_enable_search(true);
        let selected = layers
            .borrow()
            .names()
            .iter()
            .position(|n| n == layers.borrow().active())
            .unwrap_or(0);
        layer_picker.set_selected(selected as u32);
        let layer_name = Entry::builder()
            .placeholder_text("New profile name")
            .width_chars(16)
            .hexpand(true)
            .build();
        let create_layer = ui::button("list-add-symbolic", "Create profile");
        create_layer.add_css_class("suggested-action");
        let creation = GtkBox::new(Orientation::Vertical, 12);
        let name_row = labeled("Profile name", &layer_name);
        ui::field_help(
            &name_row,
            "New profile help",
            "Create a separate set of bindings and artwork. The new profile starts empty. Add pages and folders from the page bar after creating it.",
        );
        creation.append(&name_row);
        let creation_error = ui::helper("");
        creation_error.set_visible(false);
        creation.append(&creation_error);
        let error = creation_error.downgrade();
        let known = layers.clone();
        let create = create_layer.downgrade();
        layer_name.connect_changed(move |name| {
            let (Some(error), Some(create)) = (error.upgrade(), create.upgrade()) else {
                return;
            };
            let value = name.text();
            let value = value.trim();
            let duplicate = known.borrow().names().iter().any(|n| n == value);
            create.set_sensitive(!value.is_empty() && !duplicate);
            error.set_visible(duplicate);
            if duplicate {
                error.set_text(&format!("A profile named {value} already exists."));
                ui::feedback(&error, true);
            }
        });
        create_layer.set_sensitive(false);
        Self {
            picker: layer_picker,
            model: layer_model,
            name: layer_name,
            create: create_layer,
            error: creation_error,
            form: creation,
        }
    }

    /// Choosing a profile selects its layer and saves the choice.
    pub(super) fn connect_picker(
        &self,
        layers: &Rc<RefCell<LayerStore>>,
        feature_runtime: &FeatureRuntime,
        binding_ui: &BindingUi,
        artwork: &ArtworkUi,
        updating_layers: &Rc<Cell<bool>>,
    ) {
        let layer_picker = &self.picker;
        let layers = layers.clone();
        let runtime = feature_runtime.clone();
        let ui = binding_ui.clone();
        let artwork = artwork.clone();
        let updating_layers = updating_layers.clone();
        layer_picker.connect_selected_notify(move |picker| {
            if updating_layers.get() {
                return;
            }
            let index = picker.selected() as usize;
            runtime.cancel_key_holds();
            if let Some(snapshot) = select_layer(&layers, index) {
                runtime.persist(snapshot);
            }
            ui.load_selected_binding(&layers);
            ui.refresh_summaries(&layers);
            artwork.refresh(false);
        });
    }

    /// Create profile adds it, selects it and goes on to its Edit profile dialog.
    pub(super) fn connect_create(
        &self,
        rail: &Rail,
        layers: &Rc<RefCell<LayerStore>>,
        feature_runtime: &FeatureRuntime,
        binding_ui: &BindingUi,
        artwork: &ArtworkUi,
        updating_layers: &Rc<Cell<bool>>,
    ) {
        let (layer_name, layer_model, layer_picker) = (&self.name, &self.model, &self.picker);
        let (create_layer, creation_error) = (&self.create, self.error.clone());
        let (new_dialog, edit_dialog) = (&rail.new_dialog, &rail.edit_dialog);
        let layers = layers.clone();
        let name = layer_name.clone();
        let model = layer_model.clone();
        let picker = layer_picker.clone();
        let runtime = feature_runtime.clone();
        let ui = binding_ui.clone();
        let artwork = artwork.clone();
        let updating_layers = updating_layers.clone();
        let dialogs = [new_dialog.downgrade(), edit_dialog.downgrade()];
        create_layer.connect_clicked(move |_| {
            let value = name.text().to_string();
            let trimmed = value.trim().to_owned();
            let result = layers.borrow_mut().create(&value);
            if let Err(error) = result {
                let message = if layers.borrow().names().contains(&trimmed) {
                    format!("A profile named {trimmed} already exists.")
                } else if error.to_string().contains("limit") {
                    "Profile limit reached. Delete a profile to create another.".to_owned()
                } else {
                    format!("Could not create profile: {error}")
                };
                creation_error.set_text(&message);
                creation_error.set_visible(true);
                ui::feedback(&creation_error, true);
                runtime.report(&message, true);
            } else {
                name.set_text("");
                creation_error.set_visible(false);
                let names = layers.borrow().names();
                // Keep picker indices aligned with LayerStore's sorted names.
                updating_layers.set(true);
                replace_string_list(&model, &names);
                ui.refresh_layer_targets(&names);
                let index = layer_index(&layers, &trimmed);
                picker.set_selected(index);
                updating_layers.set(false);
                runtime.cancel_key_holds();
                if let Some(snapshot) = select_layer(&layers, index as usize) {
                    runtime.save_profile(snapshot);
                    runtime.edit_profile(&trimmed);
                }
                ui.load_selected_binding(&layers);
                ui.refresh_summaries(&layers);
                artwork.refresh(false);
                name.set_text("");
                // Creation returns to editing the new profile.
                if let [Some(new), Some(edit)] = dialogs.each_ref().map(|dialog| dialog.upgrade()) {
                    new.close();
                    edit.present();
                }
            }
        });
    }
}

/// What the profile bar leaves behind: the two dialogs, kept for the length of the build, as the
/// body held them, because only weak references to them are stored.
pub(super) struct Rail {
    new_dialog: gtk::Window,
    edit_dialog: gtk::Window,
    #[cfg(test)]
    pub(super) obs_menu: gtk::MenuButton,
}

impl Rail {
    /// The profile tabs' two action widgets (New profile at the left; OBS and the connection
    /// badge at the right) and the dialogs they open.
    pub(super) fn new(
        window: &ApplicationWindow,
        layers: &Rc<RefCell<LayerStore>>,
        feature_runtime: &FeatureRuntime,
        form: &ProfileForm,
        connection_badge: &Label,
    ) -> Self {
        let layer_row = GtkBox::new(Orientation::Horizontal, 10);
        let (creation, create_layer, layer_name) =
            (form.form.clone(), form.create.clone(), form.name.clone());
        let creation_error_view = form.error.clone();
        // Each profile form lives in its own modal dialog; the rail opens them.
        let edit_dialog = ui::profile_dialog(
            window,
            "Edit profile",
            "Choose a profile to edit its automatic switching.",
            feature_runtime.management(),
            "Cancel",
            Some(feature_runtime.profile_save_button()),
        );
        feature_runtime.attach_profile_editor(&edit_dialog);
        let new_dialog = ui::profile_dialog(
            window,
            "New profile",
            "Create a separate, empty set of bindings and artwork.",
            &creation,
            "Cancel",
            Some(&create_layer),
        );
        {
            // A closed (cancelled or dismissed) draft never lingers into the next opening.
            let name = layer_name.clone();
            let error = creation_error_view.clone();
            new_dialog.connect_hide(move |_| {
                name.set_text("");
                error.set_visible(false);
            });
        }
        // Integration settings are global, not part of every action's form.
        let obs_popover = ui::form_popover(
            "OBS Studio",
            Some("Address and password used for OBS actions."),
            &ui::panel_body(&feature_runtime.obs_panel),
        );
        feature_runtime.obs_panel.set_expanded(true);
        let obs_menu = ui::menu_button("camera-video-symbolic", "OBS", &obs_popover);
        obs_menu.set_has_frame(false);
        layer_row.append(&obs_menu);
        let rail_status = ui::mirror_badge(connection_badge);
        rail_status.set_margin_bottom(0);
        rail_status.set_valign(gtk::Align::Center);
        layer_row.append(&rail_status);
        {
            let what =
                "OBS: set the address and password used to connect to OBS Studio for OBS actions.";
            if let Some(content) = obs_menu.child() {
                content.set_halign(gtk::Align::Start);
            }
            obs_menu.set_tooltip_text(Some(what));
            obs_menu.update_property(&[gtk::accessible::Property::Description(what)]);
        }
        let new_profile = ui::icon_button("list-add-symbolic", "New profile");
        new_profile.set_has_frame(false);
        new_profile.add_css_class("rail-new-profile");
        new_profile.add_css_class("flat");
        new_profile.set_halign(gtk::Align::End);
        new_profile.set_valign(gtk::Align::Center);
        {
            let what = new_profile_tooltip(layers.borrow().model());
            new_profile.set_tooltip_text(Some(&what));
            new_profile.update_property(&[gtk::accessible::Property::Description(&what)]);
        }
        {
            // The only New profile control.
            let dialog = new_dialog.downgrade();
            new_profile.connect_clicked(move |_| {
                if let Some(dialog) = dialog.upgrade() {
                    dialog.present();
                }
            });
        }
        let profiles_heading = ui::rail_heading("PROFILES");
        profiles_heading.set_valign(gtk::Align::Center);
        let profiles_row = GtkBox::new(Orientation::Horizontal, 0);
        profiles_row.add_css_class("rail-profiles-row");
        profiles_row.append(&profiles_heading);
        profiles_row.append(&new_profile);
        let profiles = feature_runtime.profile_tabs();
        profiles.set_action_widget(&profiles_row, gtk::PackType::Start);
        profiles.set_action_widget(&layer_row, gtk::PackType::End);
        Self {
            new_dialog,
            edit_dialog,
            #[cfg(test)]
            obs_menu,
        }
    }
}
