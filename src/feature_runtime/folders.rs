//! Folder edits from the tree: create one on a page, rename it, or save "open this folder" on a
//! control of the page it hangs from. Removing one is in `pages`, with the other removals.

use super::{CommitError, FeatureRuntime};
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

    /// Saves "open the folder `name`" on the selected control, without opening it, as one tracked
    /// edit of that control like any other: Undo takes it back, and a write that fails does too.
    /// The folder hangs from `page`, which must be on screen: the link opens a folder of its own
    /// page.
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
        let selected = self
            .ui
            .selected_layer_and_control(&self.layers)
            .and_then(|control| {
                let trigger = self.ui.selected_layer_and_trigger(&self.layers)?;
                Ok((control, trigger))
            });
        let ((owner, control, number), (layer, trigger)) = match selected {
            Ok(selected) => selected,
            Err(message) => {
                self.report(&format!("Could not link folder: {message}"), true);
                return;
            }
        };
        let action = Action::Feature(FeatureAction::Navigation(NavigationAction::OpenFolder(
            name.to_owned(),
        )));
        let committed = self.commit_recorded_edit(&owner, control, number, |store| {
            store.bind(&layer, trigger, action)
        });
        match committed {
            Ok(((), id, edit)) => {
                // The link replaces what an unfinished form was for.
                self.ui.autosave.discard_draft();
                self.ui.autosave.recorded(edit, id, false);
                self.ui.load_selected_binding(&self.layers);
                self.ui.refresh_summaries(&self.layers);
                self.artwork.refresh(true);
                self.report("Folder linked to the selected control; saving…", false);
            }
            Err(CommitError::Refused(refusal)) => self.ui.error(refusal.message()),
            Err(CommitError::Invalid(error)) => {
                self.report(&format!("Could not link folder: {error}"), true);
            }
        }
    }
}
