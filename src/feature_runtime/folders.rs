//! Folder edits from the tree: create one on a page, rename it, or save "open this folder" on a
//! control of the page it hangs from. Removing one is in `pages`, with the other removals.

use super::FeatureRuntime;
use sdeck_plus::{features::FeatureAction, layers::Action, organization::NavigationAction};

impl FeatureRuntime {
    /// A folder on `page` with one blank page. The screen stays where it was; the tree opens the
    /// page so the folder shows.
    pub(super) fn create_folder(&self, page: &str, name: &str) -> Result<(), String> {
        let shown = self.layers.borrow().active() == page;
        let result = self.edit_organization(shown, |organization, layers| {
            organization
                .create_folder_on(layers, page, name)
                .map(|_| ())
        });
        match &result {
            Ok(()) => {
                if let Some(navigation) = self.navigation() {
                    navigation.sidebar.open_page(page);
                }
                self.report("Folder created.", false);
            }
            Err(message) => self.report(&format!("Could not create folder: {message}"), true),
        }
        result
    }

    pub(super) fn rename_folder(&self, page: &str, old: &str, new: &str) -> Result<(), String> {
        let shown = self.layers.borrow().active() == page;
        let result = self.edit_organization(shown, |organization, layers| {
            organization.rename_folder_on(layers, page, old, new)
        });
        match &result {
            Ok(()) => self.report("Folder renamed.", false),
            Err(message) => self.report(&format!("Could not rename folder: {message}"), true),
        }
        result
    }

    /// Saves "open the folder `name`" on the selected control, without opening it. The folder
    /// hangs from `page`, which must be on screen: the link opens a folder of its own page.
    pub(super) fn link_folder(&self, page: &str, name: &str) {
        // What was typed for the control is saved first, so the link is not overwritten by it.
        self.flush_autosave();
        if self.layers.borrow().active() != page {
            self.report("Could not link folder: open its page first.", true);
            return;
        }
        if let Some(refusal) = self.binding_save_refusal() {
            self.ui.error(refusal.message());
            return;
        }
        let result =
            self.ui
                .selected_layer_and_trigger(&self.layers)
                .and_then(|(layer, trigger)| {
                    let action = Action::Feature(FeatureAction::Navigation(
                        NavigationAction::OpenFolder(name.to_owned()),
                    ));
                    let mut layers = self.layers.borrow_mut();
                    layers
                        .bind(&layer, trigger, action)
                        .map_err(|error| error.to_string())?;
                    Ok(layers.clone())
                });
        match result {
            Ok(snapshot) => {
                // The link replaces what an unfinished form was for.
                self.ui.autosave.discard_draft();
                self.ui.load_selected_binding(&self.layers);
                self.ui.refresh_summaries(&self.layers);
                if self.save_binding(snapshot) {
                    self.report("Folder linked to the selected control; saving…", false);
                }
            }
            Err(message) => self.report(&format!("Could not link folder: {message}"), true),
        }
    }
}
