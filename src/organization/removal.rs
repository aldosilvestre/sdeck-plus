//! What a removal would take, so a confirmation can name it before anything happens.
//!
//! A plan runs the removal itself on copies of both stores and reports what differs, so it
//! cannot disagree with it, and it is refused exactly when the removal would be.

use super::{LayerStore, Organization, TreeFolder, TreePage, PAGE_GONE};
use crate::layers::Layer;
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};

/// One page a removal takes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemovedPage {
    /// Its layer key.
    pub key: String,
    /// Its display name.
    pub name: String,
}

/// Everything a removal takes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemovalPlan {
    /// The display name of what was asked to go: the page, folder or profile.
    pub name: String,
    /// Every keypad page that goes, in the order of [`Organization::tree`].
    pub pages: Vec<RemovedPage>,
    /// The names of the folders that go (all their pages do), in the same order.
    pub folders: Vec<String>,
    /// The action bindings on the keypad pages that go.
    pub bindings: usize,
    /// The touch pages that go: those of a profile that goes.
    pub touch_pages: usize,
    /// The action bindings on those touch pages.
    pub touch_bindings: usize,
    /// Bindings on pages that stay which go, or change, because they lead to something removed.
    pub links: usize,
}

impl Organization {
    /// What [`Self::remove_page_at`] would take.
    ///
    /// # Errors
    /// Those of [`Self::remove_page_at`]. Nothing is changed either way.
    pub fn page_removal(&self, layers: &LayerStore, key: &str) -> io::Result<RemovalPlan> {
        let name = self.page_view(layers, key, PAGE_GONE)?.page_name();
        self.plan(layers, name, |organization, layers| {
            organization.remove_page_at(layers, key)
        })
    }

    /// What [`Self::remove_folder_on`] would take.
    ///
    /// # Errors
    /// Those of [`Self::remove_folder_on`]. Nothing is changed either way.
    pub fn folder_removal(
        &self,
        layers: &LayerStore,
        page: &str,
        name: &str,
    ) -> io::Result<RemovalPlan> {
        self.plan(layers, name.to_owned(), |organization, layers| {
            organization.remove_folder_on(layers, page, name)
        })
    }

    /// What [`Self::remove_profile`] would take, its touch pages included.
    ///
    /// # Errors
    /// Those of [`Self::remove_profile`]. Nothing is changed either way.
    pub fn profile_removal(&self, layers: &LayerStore, profile: &str) -> io::Result<RemovalPlan> {
        self.plan(layers, profile.to_owned(), |organization, layers| {
            organization.remove_profile(layers, profile)
        })
    }

    fn plan(
        &self,
        layers: &LayerStore,
        name: String,
        remove: impl FnOnce(&mut Organization, &mut LayerStore) -> io::Result<()>,
    ) -> io::Result<RemovalPlan> {
        let mut organization = self.clone();
        let mut after = layers.clone();
        remove(&mut organization, &mut after)?;
        // Touch pages follow their profiles, as they do when the window applies a removal.
        after.sync_touchscreen_profiles(&organization)?;
        let mut plan = RemovalPlan {
            name,
            pages: Vec::new(),
            folders: Vec::new(),
            bindings: 0,
            touch_pages: 0,
            touch_bindings: 0,
            links: 0,
        };
        let stays: BTreeMap<&str, &Layer> = after
            .configurations()
            .map(|configuration| (configuration.name.as_str(), configuration))
            .collect();
        for configuration in layers.configurations() {
            match stays.get(configuration.name.as_str()) {
                Some(now) => plan.links += changed_bindings(configuration, now),
                None if layers.layers().contains_key(&configuration.name) => {
                    plan.bindings += configuration.bindings.len();
                }
                None => {
                    plan.touch_pages += 1;
                    plan.touch_bindings += configuration.bindings.len();
                }
            }
        }
        let mut synced = self.clone();
        synced.sync(layers);
        let gone = |key: &str| !after.layers().contains_key(key);
        for profile in synced.tree().profiles {
            list_pages(&profile.pages, &gone, &mut plan);
            list_folders(&profile.loose_folders, &gone, &mut plan);
        }
        Ok(plan)
    }
}

/// The controls' events of a page that stays whose action, page return or information differs.
fn changed_bindings(before: &Layer, after: &Layer) -> usize {
    before
        .bindings
        .keys()
        .chain(before.returns.keys())
        .chain(before.displays.keys())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .filter(|trigger| {
            before.bindings.get(trigger) != after.bindings.get(trigger)
                || before.returns.get(trigger) != after.returns.get(trigger)
                || before.displays.get(trigger) != after.displays.get(trigger)
        })
        .count()
}

// The recursion is as deep as the tree, which `Organization::tree` bounds.
fn list_pages(pages: &[TreePage], gone: &impl Fn(&str) -> bool, plan: &mut RemovalPlan) {
    for page in pages {
        if gone(&page.key) {
            plan.pages.push(RemovedPage {
                key: page.key.clone(),
                name: page.name.clone(),
            });
        }
        list_folders(&page.folders, gone, plan);
    }
}

fn list_folders(folders: &[TreeFolder], gone: &impl Fn(&str) -> bool, plan: &mut RemovalPlan) {
    for folder in folders {
        if folder.pages.iter().all(|page| gone(&page.key)) {
            plan.folders.push(folder.name.clone());
        }
        list_pages(&folder.pages, gone, plan);
    }
}
