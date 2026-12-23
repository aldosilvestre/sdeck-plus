use super::{folder_panel::FolderCommand, pages::Removal, CommitError, FeatureRuntime};
use sdeck_plus::{features::FeatureAction, layers::Action, organization::NavigationAction};

impl FeatureRuntime {
    /// Route a "Page folders" popover command; store changes go through
    /// `change_organization` so layers and organization save together.
    pub(super) fn folder_command(&self, command: FolderCommand) -> Result<(), String> {
        match command {
            FolderCommand::Create(name) => self.create_folder(&name),
            FolderCommand::Open(name) => {
                self.page_controls.folder_menu.popdown();
                self.navigate(&NavigationAction::OpenFolder(name));
                Ok(())
            }
            FolderCommand::Link(name) => {
                self.link_folder(name);
                Ok(())
            }
            FolderCommand::Rename { old, new } => {
                let result = self.change_organization(|organization, layers| {
                    organization.rename_folder(layers, &old, &new)
                });
                match &result {
                    Ok(()) => self.report("Folder renamed.", false),
                    Err(message) => {
                        self.report(&format!("Could not rename folder: {message}"), true);
                    }
                }
                result
            }
            FolderCommand::Delete(name) => {
                let page = self.layers.borrow().active().to_owned();
                self.page_controls.folder_menu.popdown();
                self.confirm_removal(Removal::Folder { page, name });
                Ok(())
            }
        }
    }

    /// Create a child folder of the selected page and stay on that page, so
    /// the popover lists the new folder.
    fn create_folder(&self, name: &str) -> Result<(), String> {
        let result = self.change_organization(|organization, layers| {
            let owner = layers.active().to_owned();
            organization.create_folder(layers, name)?;
            layers.select(&owner);
            Ok(())
        });
        match &result {
            Ok(()) => self.report("Folder created.", false),
            Err(message) => self.report(&format!("Could not create folder: {message}"), true),
        }
        result
    }

    /// Link folder `name` to the selected control as one tracked edit of it, like any other:
    /// Undo takes it back, and a write that fails does too.
    fn link_folder(&self, name: String) {
        // What was typed for the control is saved first, so the link is not overwritten by it.
        self.flush_autosave();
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
        let ((page, control, number), (layer, trigger)) = match selected {
            Ok(selected) => selected,
            Err(message) => {
                self.report(&format!("Could not link folder: {message}"), true);
                return;
            }
        };
        let action = Action::Feature(FeatureAction::Navigation(NavigationAction::OpenFolder(
            name,
        )));
        let committed = self.commit_recorded_edit(&page, control, number, |store| {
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
