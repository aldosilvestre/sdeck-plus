use super::{
    action, invalid, page_name, LayerStore, NavigationAction, Organization, View, OWNER_GONE,
    PAGE_GONE,
};
use crate::{features::FeatureAction, layers::Action};
use std::{collections::BTreeSet, io};

/// Whether `action` opens the folder `name`.
fn opens_folder(action: &Action, name: &str) -> bool {
    matches!(action,
        Action::Feature(FeatureAction::Navigation(NavigationAction::OpenFolder(folder))) if folder == name)
}

impl Organization {
    /// Sorted direct child folders belonging to the selected page.
    pub fn folders(&self, layers: &LayerStore) -> Vec<String> {
        self.folders_on(layers, layers.active())
    }

    /// Sorted direct child folders of the page `page`.
    pub fn folders_on(&self, layers: &LayerStore, page: &str) -> Vec<String> {
        self.views
            .iter()
            .filter(|(key, view)| {
                layers.layers().contains_key(*key) && view.parent_page.as_deref() == Some(page)
            })
            .filter_map(|(_, view)| view.folder.last().cloned())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }

    /// Rename the selected page without changing its layer key or coordinates.
    ///
    /// # Errors
    /// Rejects blank names, control characters and names longer than 64 bytes
    /// before changing metadata. Surrounding spaces are trimmed.
    pub fn rename_page(&mut self, layers: &LayerStore, name: &str) -> io::Result<()> {
        self.rename_page_at(layers, layers.active(), name)
    }

    /// [`Self::rename_page`] for the page `key`.
    ///
    /// # Errors
    /// The same as [`Self::rename_page`], and an unknown `key`; nothing changes then.
    pub fn rename_page_at(&mut self, layers: &LayerStore, key: &str, name: &str) -> io::Result<()> {
        let name = page_name(name)?;
        let mut view = self.page_view(layers, key, PAGE_GONE)?;
        view.page_name = Some(name);
        self.views.insert(key.to_owned(), view);
        Ok(())
    }

    /// Remove the selected page and its owned descendants.
    ///
    /// # Errors
    /// Base is protected. Errors leave both stores unchanged.
    pub fn remove_page(&mut self, layers: &mut LayerStore) -> io::Result<()> {
        let active = layers.active().to_owned();
        self.remove_page_at(layers, &active)
    }

    /// Remove the page `key` and its owned descendants. The selection moves only when it goes
    /// with them: to the nearest page of `key`'s folder, else to the page that holds it, else
    /// to another page of the profile, else to Base.
    ///
    /// # Errors
    /// Base is protected and `key` must exist. Errors leave both stores unchanged.
    pub fn remove_page_at(&mut self, layers: &mut LayerStore, key: &str) -> io::Result<()> {
        if key == crate::layers::DEFAULT_LAYER {
            return Err(invalid("Base page is protected"));
        }
        let target = self.page_view(layers, key, PAGE_GONE)?;
        let removed = self.descendants([key.to_owned()]);
        let selection = removed
            .contains(layers.active())
            .then(|| self.selection_after(layers, &target, &removed));
        self.remove_views(layers, &removed)?;
        if let Some(selection) = selection {
            layers.select(&selection);
        }
        Ok(())
    }

    fn selection_after(
        &self,
        layers: &LayerStore,
        target: &View,
        removed: &BTreeSet<String>,
    ) -> String {
        let survives = |key: &str| !removed.contains(key) && layers.layers().contains_key(key);
        self.views
            .iter()
            .filter(|(key, view)| survives(key) && view.same_folder(target))
            .min_by_key(|(_, view)| (view.page.abs_diff(target.page), view.page))
            .map(|(key, _)| key.clone())
            .or_else(|| target.parent_page.clone().filter(|key| survives(key)))
            .or_else(|| {
                self.views
                    .iter()
                    .filter(|(key, view)| survives(key) && view.profile == target.profile)
                    .min_by_key(|(_, view)| (view.folder.len(), view.page))
                    .map(|(key, _)| key.clone())
            })
            .unwrap_or_else(|| crate::layers::DEFAULT_LAYER.to_owned())
    }

    /// The pages of the folder `name` that hangs from `page`.
    fn folder_pages(&self, layers: &LayerStore, page: &str, name: &str) -> Vec<String> {
        self.views
            .iter()
            .filter(|(key, view)| {
                layers.layers().contains_key(*key)
                    && view.parent_page.as_deref() == Some(page)
                    && view.folder.last().is_some_and(|folder| folder == name)
            })
            .map(|(key, _)| key.clone())
            .collect()
    }

    /// Remove only the selected page's named child folder and its descendants.
    ///
    /// The owner page's bindings that open the folder are removed; a multi
    /// action loses only that step, unless it leaves no action step.
    ///
    /// # Errors
    /// Invalid or missing local folder names leave both stores unchanged.
    pub fn remove_folder(&mut self, layers: &mut LayerStore, name: &str) -> io::Result<()> {
        let active = layers.active().to_owned();
        self.remove_folder_on(layers, &active, name)
    }

    /// [`Self::remove_folder`] for the folder `name` that hangs from `page`. The selection moves
    /// only when it is inside the folder, to `page`.
    ///
    /// # Errors
    /// The same as [`Self::remove_folder`], and an unknown `page`; both stores stay unchanged.
    pub fn remove_folder_on(
        &mut self,
        layers: &mut LayerStore,
        page: &str,
        name: &str,
    ) -> io::Result<()> {
        action::validate_folder(name)?;
        self.page_view(layers, page, OWNER_GONE)?;
        let children = self.folder_pages(layers, page, name);
        if children.is_empty() {
            return Err(invalid("unknown local folder"));
        }
        let opens = |action: &Action| opens_folder(action, name);
        let links: Vec<_> = layers
            .layers()
            .get(page)
            .ok_or_else(|| invalid("unknown owning page"))?
            .bindings
            .iter()
            .filter(|(_, action)| action.leaves().into_iter().any(opens))
            .map(|(trigger, action)| (trigger.clone(), action.clone().without_steps(opens)))
            .collect();
        let removed = self.descendants(children);
        let inside = removed.contains(layers.active());
        // Stage the link cleanup so any error leaves both stores unchanged.
        let mut updated = layers.clone();
        for (trigger, kept) in links {
            match kept {
                Some(action) => updated.bind_configuration(page, trigger, action)?,
                None => {
                    updated.unbind(page, &trigger)?;
                }
            }
        }
        self.remove_views(&mut updated, &removed)?;
        if inside {
            updated.select(page);
        }
        *layers = updated;
        Ok(())
    }

    /// Rename the selected page's direct child folder `old` to `new`.
    ///
    /// Layer keys stay unchanged (like `rename_page`). The folder's pages, the
    /// folder path of every descendant and the owner page's `OpenFolder(old)`
    /// bindings, multi action steps included, move to the new name. Renaming
    /// to the same name is a no-op.
    ///
    /// # Errors
    /// Invalid names, unknown local folders and names already used by another
    /// folder of the selected page leave both stores unchanged.
    pub fn rename_folder(
        &mut self,
        layers: &mut LayerStore,
        old: &str,
        new: &str,
    ) -> io::Result<()> {
        let active = layers.active().to_owned();
        self.rename_folder_on(layers, &active, old, new)
    }

    /// [`Self::rename_folder`] for the folder `old` that hangs from `page`.
    ///
    /// # Errors
    /// The same as [`Self::rename_folder`], and an unknown `page`; both stores stay unchanged.
    pub fn rename_folder_on(
        &mut self,
        layers: &mut LayerStore,
        page: &str,
        old: &str,
        new: &str,
    ) -> io::Result<()> {
        action::validate_folder(new)?;
        self.page_view(layers, page, OWNER_GONE)?;
        let children = self.folder_pages(layers, page, old);
        let Some(depth) = children.first().map(|key| self.views[key].folder.len() - 1) else {
            return Err(invalid("unknown local folder"));
        };
        if old == new {
            return Ok(());
        }
        if self
            .folders_on(layers, page)
            .iter()
            .any(|folder| folder == new)
        {
            return Err(invalid("folder already exists"));
        }
        // Stage both stores so any error leaves them untouched.
        let mut views = self.views.clone();
        for key in self.descendants(children) {
            if let Some(segment) = views
                .get_mut(&key)
                .and_then(|view| view.folder.get_mut(depth))
                .filter(|segment| *segment == old)
            {
                new.clone_into(segment);
            }
        }
        super::storage::validate(&views)?;
        let mut updated = layers.clone();
        let opens = |action: &Action| opens_folder(action, old);
        let links: Vec<_> = layers
            .layers()
            .get(page)
            .ok_or_else(|| invalid("unknown owning page"))?
            .bindings
            .iter()
            .filter(|(_, action)| action.leaves().into_iter().any(opens))
            .map(|(trigger, action)| (trigger.clone(), action.clone()))
            .collect();
        for (trigger, action) in links {
            let action = action.map_leaves(|leaf| {
                if opens(&leaf) {
                    Action::Feature(FeatureAction::Navigation(NavigationAction::OpenFolder(
                        new.to_owned(),
                    )))
                } else {
                    leaf
                }
            });
            updated.bind_configuration(page, trigger, action)?;
        }
        *layers = updated;
        self.views = views;
        Ok(())
    }

    /// Remove all pages and folders belonging to a profile.
    ///
    /// # Errors
    /// Base and unknown profiles are rejected without changing either store.
    pub fn remove_profile(&mut self, layers: &mut LayerStore, profile: &str) -> io::Result<()> {
        if profile == crate::layers::DEFAULT_LAYER {
            return Err(invalid("Base profile is protected"));
        }
        let removed: BTreeSet<_> = layers
            .layers()
            .keys()
            .filter(|key| self.profile_for_key(key) == profile)
            .cloned()
            .collect();
        if removed.is_empty() {
            return Err(invalid("unknown profile"));
        }
        self.remove_views(layers, &removed)
    }

    fn descendants(&self, roots: impl IntoIterator<Item = String>) -> BTreeSet<String> {
        let mut removed: BTreeSet<_> = roots.into_iter().collect();
        loop {
            let before = removed.len();
            for (key, view) in &self.views {
                if view
                    .parent_page
                    .as_ref()
                    .is_some_and(|owner| removed.contains(owner))
                {
                    removed.insert(key.clone());
                }
            }
            if removed.len() == before {
                return removed;
            }
        }
    }

    fn remove_views(
        &mut self,
        layers: &mut LayerStore,
        removed: &BTreeSet<String>,
    ) -> io::Result<()> {
        if removed.contains(crate::layers::DEFAULT_LAYER) {
            return Err(invalid("Base page is protected"));
        }
        // Stage LayerStore removal so its binding cleanup and any error are atomic.
        let mut updated = layers.clone();
        for key in removed {
            updated.remove(key)?;
        }
        *layers = updated;
        self.sync(layers);
        Ok(())
    }
}
