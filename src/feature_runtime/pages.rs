//! Choosing, creating, renaming and removing profiles and pages from the tree. Every edit saves
//! what was typed first, works on a page it names rather than on the one on screen, and saves
//! both stores together.
//!
//! Which profile counts as the user's own choice (`manual_profile`: focus rules leave it alone
//! until an application matches again) changes only when the screen does: choosing what to show,
//! editing what is shown, or an edit that moves the screen elsewhere. Renaming or removing
//! something off screen leaves automatic switching as it was.

use super::FeatureRuntime;
use crate::studio::{removal_summary::removal_summary, tree_menus, tree_menus::Rule};
use sdeck_plus::{layers::LayerStore, organization::Organization};
use std::io;

const WRITES_DISABLED: &str = "Organization writes are disabled.";
const ARTWORK_GONE: &str = "Artwork storage is unavailable; repair it and restart.";

#[derive(Clone)]
pub(super) enum Removal {
    Page(String),
    Folder { page: String, name: String },
    Profile(String),
}

impl FeatureRuntime {
    /// The profile of the page on screen; `None` while the organization cannot be used.
    pub(super) fn shown_profile(&self) -> Option<String> {
        self.organization
            .borrow()
            .as_ref()
            .map(|organization| organization.profile_for_key(self.layers.borrow().active()))
    }

    pub(super) fn is_shown(&self, page: &str) -> bool {
        self.layers.borrow().active() == page
    }

    /// Shows the page `key`. A page of another profile is that profile chosen by hand.
    pub(super) fn show_page(&self, key: &str) {
        if self.is_shown(key) {
            return;
        }
        self.flush_keeping_choice();
        let before = self.shown_profile();
        self.cancel_key_holds();
        if !self.layers.borrow_mut().select(key) {
            self.report("Could not open that page: it is no longer available.", true);
            return;
        }
        if self.shown_profile() != before {
            self.chosen_by_hand();
        }
        self.refresh_selection();
        self.persist(self.layers.borrow().clone());
    }

    fn chosen_by_hand(&self) {
        self.manual_profile.set(true);
        self.focus_memory.borrow_mut().user_chose_a_profile();
    }

    /// Shows `profile` where it was left, as choosing it by hand.
    pub(super) fn choose_profile(&self, profile: &str) {
        self.chosen_by_hand();
        self.select_profile(profile);
    }

    /// The next or previous profile of the list, going round at its ends.
    pub(crate) fn step_profile(&self, forward: bool) {
        let Some(profiles) = self
            .organization
            .borrow()
            .as_ref()
            .map(Organization::profiles)
        else {
            return;
        };
        let shown = self.shown_profile();
        let Some(at) = profiles
            .iter()
            .position(|name| Some(name) == shown.as_ref())
        else {
            return;
        };
        let last = profiles.len().saturating_sub(1);
        let next = match (forward, at) {
            (true, at) if at == last => 0,
            (true, at) => at + 1,
            (false, 0) => last,
            (false, at) => at - 1,
        };
        if let Some(profile) = profiles.get(next).filter(|_| next != at) {
            self.choose_profile(profile);
        }
    }

    /// [`Self::edit_organization`] for an edit of what is on screen (a plugin preset).
    pub(super) fn change_organization(
        &self,
        edit: impl FnOnce(&mut Organization, &mut LayerStore) -> io::Result<()>,
    ) -> Result<(), String> {
        self.edit_organization(true, edit)
    }

    /// Applies `edit` to copies of the stores and keeps them only when it succeeds. `shown`
    /// says the edit is about the page or profile on screen.
    pub(super) fn edit_organization(
        &self,
        shown: bool,
        edit: impl FnOnce(&mut Organization, &mut LayerStore) -> io::Result<()>,
    ) -> Result<(), String> {
        // What was typed is saved before the pages it belongs to change.
        self.flush_keeping_choice();
        let mut organization = self.organization.borrow().clone().ok_or(WRITES_DISABLED)?;
        let mut layers = self.layers.borrow().clone();
        edit(&mut organization, &mut layers).map_err(|error| error.to_string())?;
        layers
            .sync_touchscreen_profiles(&organization)
            .map_err(|error| error.to_string())?;
        let removed: Vec<_> = self
            .layers
            .borrow()
            .configurations()
            .filter(|configuration| !layers.has_configuration_owner(&configuration.name))
            .map(|configuration| configuration.name.clone())
            .collect();
        if !removed.is_empty() {
            self.artwork.remove_layers(&removed)?;
        }
        self.cancel_key_holds();
        let moved = self.layers.borrow().active() != layers.active();
        *self.layers.borrow_mut() = layers;
        *self.organization.borrow_mut() = Some(organization);
        if shown || moved {
            self.manual_profile.set(true);
        }
        if !removed.is_empty() {
            self.forget_layers(&removed);
        }
        self.refresh_selection();
        self.persist(self.layers.borrow().clone());
        Ok(())
    }

    /// A new page after the pages of the folder that holds `beside`, shown at once.
    pub(super) fn create_page(&self, beside: &str, name: &str) -> Result<(), String> {
        let before = self.shown_profile();
        self.edit_organization(true, |organization, layers| {
            let key = organization.create_page_beside(layers, beside, Some(name))?;
            layers.select(&key);
            Ok(())
        })?;
        if self.shown_profile() != before {
            self.chosen_by_hand();
        }
        self.report("Page created.", false);
        Ok(())
    }

    pub(super) fn rename_page(&self, key: &str, name: &str, shown: bool) -> Result<(), String> {
        let shown = shown || self.is_shown(key);
        self.edit_organization(shown, |organization, layers| {
            organization.rename_page_at(layers, key, name)?;
            // It was on screen when its name was asked for: saving shows it again, even if a
            // late focus event moved the screen meanwhile.
            if shown {
                layers.select(key);
            }
            Ok(())
        })?;
        self.report("Page renamed.", false);
        Ok(())
    }

    /// A new profile with its own empty page, and the application that selects it, if any.
    pub(super) fn create_profile(
        &self,
        name: &str,
        application: &str,
        returns: bool,
    ) -> Result<(), String> {
        self.flush_keeping_choice();
        let mut layers = self.layers.borrow().clone();
        if let Err(error) = layers.create(name) {
            let message = if layers.names().iter().any(|taken| taken == name) {
                format!("A profile named {name} already exists.")
            } else if error.to_string().contains("limit") {
                "Profile limit reached. Delete a profile to create another.".to_owned()
            } else {
                format!("Could not create profile: {error}")
            };
            self.report(&message, true);
            return Err(message);
        }
        let mut organization = self.organization.borrow().clone().ok_or(WRITES_DISABLED)?;
        organization.sync(&layers);
        if !application.trim().is_empty() {
            organization
                .set_profile_application(name, application)
                .and_then(|()| organization.set_profile_returns_to_previous(name, returns))
                .map_err(|error| error.to_string())?;
        }
        layers
            .sync_touchscreen_profiles(&organization)
            .map_err(|error| error.to_string())?;
        layers.select(name);
        self.cancel_key_holds();
        *self.layers.borrow_mut() = layers;
        *self.organization.borrow_mut() = Some(organization);
        self.chosen_by_hand();
        self.refresh_selection();
        self.save_profile(self.layers.borrow().clone());
        Ok(())
    }

    /// Stores the automatic switching of one profile, shown or not.
    pub(super) fn save_focus_rule(&self, rule: Rule) {
        self.flush_keeping_choice();
        let Some(mut organization) = self.organization.borrow().clone() else {
            return;
        };
        let stored = organization
            .set_profile_application(&rule.profile, &rule.application)
            .and_then(|()| {
                organization.set_profile_returns_to_previous(&rule.profile, rule.returns)
            });
        let Some(navigation) = self.navigation() else {
            return;
        };
        match stored {
            Ok(()) => {
                let shown = self.shown_profile().as_deref() == Some(rule.profile.as_str());
                *self.organization.borrow_mut() = Some(organization);
                navigation.rule.saved(rule);
                self.store_profile(self.layers.borrow().clone(), shown);
            }
            Err(error) => navigation.rule.set_note(&error.to_string(), true),
        }
    }

    /// Asks before a removal, naming everything that goes with it.
    pub(super) fn confirm_removal(&self, target: Removal) {
        let Some(navigation) = self.navigation() else {
            return;
        };
        // What was typed is saved first, so the question counts it.
        self.flush_keeping_choice();
        let summary = {
            let Some(mut organization) = self.organization.borrow().clone() else {
                return;
            };
            let layers = self.layers.borrow();
            organization.sync(&layers);
            let plan = match &target {
                Removal::Page(key) => organization.page_removal(&layers, key),
                Removal::Folder { page, name } => organization.folder_removal(&layers, page, name),
                Removal::Profile(name) => organization.profile_removal(&layers, name),
            };
            // The pictures and texts are counted before anything is removed.
            match (plan, self.artwork.store.borrow().as_ref()) {
                (Ok(plan), Some(artwork)) => Ok(removal_summary(
                    &plan,
                    artwork.contents_of(&layers, &plan.owners()),
                )),
                (Ok(_), None) => Err(ARTWORK_GONE.to_owned()),
                (Err(error), _) => Err(error.to_string()),
            }
        };
        match summary {
            Ok(summary) => {
                let runtime = self.clone();
                let _dialog =
                    tree_menus::confirm_removal(self.window().as_ref(), &summary, move || {
                        runtime.remove(&target)
                    });
                #[cfg(test)]
                navigation.removal.replace(Some(_dialog));
                let _ = navigation;
            }
            Err(message) => self.report(&format!("Could not delete: {message}"), true),
        }
    }

    fn remove(&self, target: &Removal) {
        let shown = match target {
            Removal::Page(key) => self.is_shown(key),
            Removal::Folder { page, .. } => self.is_shown(page),
            Removal::Profile(name) => self.shown_profile().as_deref() == Some(name.as_str()),
        };
        let result = self.edit_organization(shown, |organization, layers| match target {
            Removal::Page(key) => organization.remove_page_at(layers, key),
            Removal::Folder { page, name } => organization.remove_folder_on(layers, page, name),
            Removal::Profile(name) => organization.remove_profile(layers, name),
        });
        match result {
            Ok(()) => self.report("Deleted.", false),
            Err(message) => self.report(&format!("Could not delete: {message}"), true),
        }
    }
}
