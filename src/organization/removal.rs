//! What a removal would take, so a confirmation can name it before anything happens.
//!
//! A plan runs the removal itself on copies of both stores and reports what differs, so it
//! cannot disagree with it, and it is refused exactly when the removal would be. Pictures and
//! button texts belong to the artwork store:
//! [`crate::local_artwork::ArtworkStore::contents_of`] counts those of [`RemovalPlan::owners`].
//!
//! Only rows in use are counted. The touch pages took copies of the keypad pages' touch
//! controls, and what was left behind on the keypad pages is never shown.

use super::{LayerStore, Organization, TreeFolder, TreePage, PAGE_GONE};
use crate::layers::{Action, Layer, Trigger};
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

/// What was asked to go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RemovalTarget {
    Page,
    Folder,
    Profile,
}

/// Everything a removal takes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemovalPlan {
    pub target: RemovalTarget,
    /// The display name of that page, folder or profile.
    pub name: String,
    /// Every keypad page that goes, in the order of [`Organization::tree`].
    pub pages: Vec<RemovedPage>,
    /// The names of the folders that go (all their pages do), in the same order.
    pub folders: Vec<String>,
    /// The control events on those pages that do something: an action other than "None", or
    /// a page to go to afterwards.
    pub bindings: usize,
    /// The touch pages that go, with their profile.
    pub touch_pages: Vec<String>,
    /// [`Self::bindings`] of those touch pages.
    pub touch_bindings: usize,
    /// The control events, on the pages and touch pages that go, that show live information
    /// and do nothing else; the information window's is one.
    pub live_info: usize,
    /// Settings of the pages that go which a newer version wrote and this one keeps unread,
    /// as [`LayerStore::conflicts`] listed them when the store was loaded. It can still count
    /// one that was overwritten since, never miss one.
    pub kept_rows: usize,
    /// The profile that goes because its last page does; `None` when the profile is what was
    /// asked to go.
    pub emptied_profile: Option<String>,
    /// The application of the automatic switching rule that goes with a profile.
    pub focus_rule: Option<String>,
    /// Bindings on pages that stay which go, or change, because they lead to something removed.
    pub links: usize,
}

impl RemovalPlan {
    /// The names of every page and touch page that goes: what the stores keep rows under.
    pub fn owners(&self) -> Vec<String> {
        self.pages
            .iter()
            .map(|page| page.key.clone())
            .chain(self.touch_pages.iter().cloned())
            .collect()
    }
}

impl Organization {
    /// What [`Self::remove_page_at`] would take.
    ///
    /// # Errors
    /// Those of [`Self::remove_page_at`]. Nothing is changed either way.
    pub fn page_removal(&self, layers: &LayerStore, key: &str) -> io::Result<RemovalPlan> {
        self.page_view(layers, key, PAGE_GONE)?;
        let name = self.page_names().name(key).to_owned();
        self.plan(layers, RemovalTarget::Page, name, |organization, layers| {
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
        let target = RemovalTarget::Folder;
        self.plan(layers, target, name.to_owned(), |organization, layers| {
            organization.remove_folder_on(layers, page, name)
        })
    }

    /// What [`Self::remove_profile`] would take, its touch pages included.
    ///
    /// # Errors
    /// Those of [`Self::remove_profile`]. Nothing is changed either way.
    pub fn profile_removal(&self, layers: &LayerStore, profile: &str) -> io::Result<RemovalPlan> {
        let target = RemovalTarget::Profile;
        self.plan(
            layers,
            target,
            profile.to_owned(),
            |organization, layers| organization.remove_profile(layers, profile),
        )
    }

    fn plan(
        &self,
        layers: &LayerStore,
        target: RemovalTarget,
        name: String,
        remove: impl FnOnce(&mut Organization, &mut LayerStore) -> io::Result<()>,
    ) -> io::Result<RemovalPlan> {
        let mut organization = self.clone();
        let mut after = layers.clone();
        remove(&mut organization, &mut after)?;
        // Touch pages follow their profiles, as they do when the window applies a removal.
        after.sync_touchscreen_profiles(&organization)?;
        // As things are now, layers the organization has not adopted yet included.
        let mut before = self.clone();
        before.sync(layers);
        let mut plan = RemovalPlan {
            target,
            name,
            pages: Vec::new(),
            folders: Vec::new(),
            bindings: 0,
            touch_pages: Vec::new(),
            touch_bindings: 0,
            live_info: 0,
            kept_rows: 0,
            emptied_profile: None,
            focus_rule: None,
            links: 0,
        };
        let stays: BTreeMap<&str, &Layer> = after
            .configurations()
            .map(|configuration| (configuration.name.as_str(), configuration))
            .collect();
        for configuration in layers.configurations() {
            if let Some(now) = stays.get(configuration.name.as_str()) {
                plan.links += changed_bindings(layers, configuration, now);
                continue;
            }
            let (bindings, live_info) = contents(layers, configuration);
            plan.live_info += live_info;
            if layers.layers().contains_key(&configuration.name) {
                plan.bindings += bindings;
            } else {
                plan.touch_pages.push(configuration.name.clone());
                plan.touch_bindings += bindings;
            }
        }
        let gone = |key: &str| !after.layers().contains_key(key);
        for profile in before.tree().profiles {
            list_pages(&profile.pages, &gone, &mut plan);
            list_folders(&profile.loose_folders, &gone, &mut plan);
        }
        plan.kept_rows = layers
            .conflicts()
            .iter()
            .filter(|row| row.kept && layers.layers().contains_key(&row.layer) && gone(&row.layer))
            .count();
        let remaining = organization.profiles();
        let emptied = before
            .profiles()
            .into_iter()
            .find(|profile| !remaining.contains(profile));
        if let Some(profile) = emptied {
            plan.focus_rule = before.profile_application(&profile).map(str::to_owned);
            if target != RemovalTarget::Profile {
                plan.emptied_profile = Some(profile);
            }
        }
        Ok(plan)
    }
}

/// Whether the row `configuration` holds for `trigger` is the one the control uses, not one
/// left behind when the touch pages took over.
fn in_use(layers: &LayerStore, configuration: &Layer, trigger: &Trigger) -> bool {
    layers
        .binding_layer(&configuration.name, trigger)
        .is_some_and(|owner| owner.name == configuration.name)
}

/// Whether the control does something on `trigger`: it has an action, or a page to go to
/// afterwards. The information window's stored "none" is neither.
fn runs(configuration: &Layer, trigger: &Trigger) -> bool {
    *trigger != Trigger::Window
        && configuration.bindings.get(trigger).is_some_and(|action| {
            *action != Action::None || configuration.returns.contains_key(trigger)
        })
}

/// The control events of `configuration` that do something, and those that only show live
/// information.
fn contents(layers: &LayerStore, configuration: &Layer) -> (usize, usize) {
    let used = |trigger: &&Trigger| in_use(layers, configuration, trigger);
    let bindings = configuration
        .bindings
        .keys()
        .filter(used)
        .filter(|trigger| runs(configuration, trigger))
        .count();
    let live_info = configuration
        .displays
        .keys()
        .filter(used)
        .filter(|trigger| !runs(configuration, trigger))
        .count();
    (bindings, live_info)
}

/// The control events of a page that stays whose action, page return or information differs.
fn changed_bindings(layers: &LayerStore, before: &Layer, after: &Layer) -> usize {
    before
        .bindings
        .keys()
        .chain(before.returns.keys())
        .chain(before.displays.keys())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .filter(|trigger| in_use(layers, before, trigger))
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
