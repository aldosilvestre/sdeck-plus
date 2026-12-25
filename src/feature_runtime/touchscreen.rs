//! The touchscreen page controls, shown in step 2 of the step panel for touch and dial controls.
use super::*;
use sdeck_plus::features::TouchscreenAction;

#[derive(Clone)]
pub(super) struct TouchscreenControls {
    pub(super) root: GtkBox,
    model: gtk::StringList,
    picker: gtk::DropDown,
    previous: Button,
    next: Button,
    create: Button,
    delete: Button,
    updating: Rc<Cell<bool>>,
}
impl TouchscreenControls {
    pub(super) fn new() -> Self {
        // The label, then the page and its buttons: together they are wider than the panel.
        let root = GtkBox::new(Orientation::Vertical, 4);
        root.set_tooltip_text(Some("Touchscreen pages include their dials; keypad pages and folders are unchanged. Edge indicators show available pages; assign swipe actions separately."));
        let model = gtk::StringList::new(&[]);
        let picker = gtk::DropDown::new(Some(model.clone()), gtk::Expression::NONE);
        picker.update_property(&[gtk::accessible::Property::Label("Touchscreen page")]);
        let previous = crate::ui::icon_button("go-previous-symbolic", "Previous touchscreen page");
        let next = crate::ui::icon_button("go-next-symbolic", "Next touchscreen page");
        let create = crate::ui::icon_button("list-add-symbolic", "New touchscreen page");
        let delete = crate::ui::icon_button("user-trash-symbolic", "Delete touchscreen page");
        let label = Label::new(Some("Touch page"));
        label.set_xalign(0.0);
        root.append(&label);
        let row = GtkBox::new(Orientation::Horizontal, 4);
        picker.set_hexpand(true);
        row.append(&picker);
        for button in [&previous, &next, &create, &delete] {
            row.append(button);
        }
        root.append(&row);
        root.set_visible(false);
        Self {
            root,
            model,
            picker,
            previous,
            next,
            create,
            delete,
            updating: Rc::new(Cell::new(false)),
        }
    }
    pub(super) fn bind(&self, runtime: &FeatureRuntime) {
        for (button, action) in [
            (&self.previous, TouchscreenAction::PreviousPage),
            (&self.next, TouchscreenAction::NextPage),
        ] {
            let runtime = runtime.clone();
            button.connect_clicked(move |_| runtime.navigate_touchscreen(action));
        }
        let callback = runtime.clone();
        self.create.connect_clicked(move |_| {
            let Some(profile) = callback.touchscreen_profile() else { return; };
            callback.cancel_key_holds();
            let result = callback.layers.borrow_mut().create_touchscreen_page(&profile);
            match result {
                Ok(_) => {
                    callback.refresh_selection();
                    callback.persist(callback.layers.borrow().clone());
                    callback.report("Touchscreen page created. Configure its dials, gestures and artwork independently.", false);
                }
                Err(error) => callback.report(&format!("Could not create touchscreen page: {error}"), true),
            }
        });
        let callback = runtime.clone();
        self.delete
            .connect_clicked(move |_| callback.confirm_touchscreen_removal());
        let callback = runtime.clone();
        let updating = self.updating.clone();
        self.picker.connect_selected_notify(move |picker| {
            if updating.get() {
                return;
            }
            let Some(profile) = callback.touchscreen_profile() else {
                return;
            };
            let owner = callback
                .layers
                .borrow()
                .touchscreen_pages(&profile)
                .get(picker.selected() as usize)
                .cloned();
            if let Some(owner) = owner {
                // GTK can deliver coalesced selection notifications after the
                // model-refresh guard has cleared. Do not refresh an already
                // selected owner: replacing the model here would notify again.
                let already_selected = {
                    let layers = callback.layers.borrow();
                    layers.touchscreen_owner(layers.active()) == Some(owner.as_str())
                };
                if already_selected {
                    return;
                }
                callback.cancel_key_holds();
                if callback
                    .layers
                    .borrow_mut()
                    .select_touchscreen_page(&profile, &owner)
                {
                    callback.refresh_selection();
                    callback.persist(callback.layers.borrow().clone());
                }
            }
        });
        let callback = runtime.clone();
        runtime
            .ui
            .control_picker
            .connect_selected_notify(move |_| callback.refresh_touchscreen_controls());
    }
}
impl FeatureRuntime {
    pub(crate) fn touchscreen_controls(&self) -> &GtkBox {
        &self.touchscreen_controls.root
    }

    fn touchscreen_profile(&self) -> Option<String> {
        Some(
            self.organization
                .borrow()
                .as_ref()?
                .profile_for_key(self.layers.borrow().active()),
        )
    }
    pub(super) fn refresh_touchscreen_controls(&self) {
        let controls = &self.touchscreen_controls;
        let profile = self.touchscreen_profile();
        let layers = self.layers.borrow();
        let pages = profile
            .as_deref()
            .map(|profile| layers.touchscreen_pages(profile))
            .unwrap_or_default();
        let selected = pages
            .iter()
            .position(|owner| Some(owner.as_str()) == layers.touchscreen_owner(layers.active()))
            .unwrap_or(0);
        controls.updating.set(true);
        let labels = (1..=pages.len())
            .map(|number| format!("Page {number}"))
            .collect::<Vec<_>>();
        crate::replace_string_list(&controls.model, &labels);
        controls.picker.set_selected(selected as u32);
        controls.previous.set_sensitive(selected > 0);
        controls.next.set_sensitive(selected + 1 < pages.len());
        controls
            .create
            .set_sensitive(!pages.is_empty() && pages.len() < 64);
        controls.delete.set_sensitive(pages.len() > 1);
        // Touch pages hold the strip and the dials: a model with neither has none to offer.
        let model = layers.model();
        controls.root.set_visible(
            (model.has_touch() || model.dials > 0)
                && matches!(
                    self.ui.control_kind(),
                    crate::ControlKind::Touch | crate::ControlKind::Encoder
                )
                && !pages.is_empty(),
        );
        controls.updating.set(false);
    }
    fn confirm_touchscreen_removal(&self) {
        let Some(parent) = self
            .touchscreen_controls
            .root
            .root()
            .and_then(|root| root.downcast::<gtk::Window>().ok())
        else {
            return;
        };
        let Some(profile) = self.touchscreen_profile() else {
            return;
        };
        let (owner, number) = {
            let layers = self.layers.borrow();
            let Some(owner) = layers.touchscreen_owner(layers.active()).map(str::to_owned) else {
                return;
            };
            let number = layers
                .touchscreen_pages(&profile)
                .iter()
                .position(|page| *page == owner)
                .map_or(1, |index| index + 1);
            (owner, number)
        };
        let dialog = crate::ui::delete_confirmation(
            &parent,
            &format!("Touchscreen page {number}"),
            "Its bindings and artwork go with it. This cannot be undone.",
        );
        let callback = self.clone();
        dialog.connect_response(move |dialog, response| {
            if response == gtk::ResponseType::Accept {
                match callback.remove_touchscreen_page(&profile, &owner) {
                    Ok(()) => callback.report("Touchscreen page deleted.", false),
                    Err(error) => callback
                        .report(&format!("Could not delete touchscreen page: {error}"), true),
                }
            }
            dialog.close();
        });
        dialog.present();
    }
    fn remove_touchscreen_page(&self, profile: &str, owner: &str) -> Result<(), String> {
        // What was typed is saved before the page it belongs to goes.
        self.flush_autosave();
        let mut layers = self.layers.borrow().clone();
        layers
            .remove_touchscreen_page(profile, owner)
            .map_err(|error| error.to_string())?;
        self.artwork.remove_layers(&[owner.to_owned()])?;
        self.cancel_key_holds();
        *self.layers.borrow_mut() = layers;
        self.forget_layers(&[owner.to_owned()]);
        self.refresh_selection();
        self.persist(self.layers.borrow().clone());
        Ok(())
    }
    pub(super) fn navigate_touchscreen(&self, action: TouchscreenAction) {
        let Some(profile) = self.touchscreen_profile() else {
            self.report("Touchscreen navigation is unavailable.", true);
            return;
        };
        self.cancel_key_holds();
        let changed = self
            .layers
            .borrow_mut()
            .step_touchscreen_page(&profile, action == TouchscreenAction::NextPage);
        if changed {
            self.refresh_selection();
            self.persist(self.layers.borrow().clone());
            self.report(
                "Touchscreen page selected; keypad page and folder unchanged.",
                false,
            );
        } else {
            self.report("No matching touchscreen page in this profile.", false);
        }
    }
}
