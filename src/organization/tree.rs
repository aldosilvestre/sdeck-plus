//! Read-only snapshot of the whole profile > page > folder > page structure.
//!
//! [`Organization::tree`] describes the stored metadata for a sidebar in one call: it never
//! touches the disk, never changes the organization and never panics on odd data. Every layer
//! key the organization knows appears exactly once. Call [`Organization::sync`] first so layers
//! deleted behind its back disappear from the tree.

use super::{Organization, PageNames, View};
use crate::layers::DEFAULT_LAYER;
use std::collections::{BTreeMap, BTreeSet};

/// Every profile with its pages and folders.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrganizationTree {
    /// In the order of [`Organization::profiles`]: Base first, then by name.
    pub profiles: Vec<TreeProfile>,
}

/// One profile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeProfile {
    pub name: String,
    /// The layer key that selects the profile ([`Organization::profile_key`]).
    pub key: String,
    pub is_base: bool,
    pub focus_rule: Option<FocusRule>,
    /// The profile's top-level pages by page number.
    pub pages: Vec<TreePage>,
    /// Folders with no parent page left in this profile to hang from (the page was deleted, or
    /// the stored parents form a loop), with everything below them. Empty for healthy data.
    pub loose_folders: Vec<TreeFolder>,
}

/// The application a profile switches in for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FocusRule {
    pub application: String,
    /// Whether the profile gives the screen back to the one it replaced instead of Base.
    pub returns_to_previous: bool,
}

/// One page, which is one layer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreePage {
    /// The layer key that selects the page.
    pub key: String,
    /// What to show for the page; see [`PageNames`].
    pub name: String,
    /// The stored page number in its folder; deleted slots stay gaps.
    pub number: u16,
    /// The folders that hang from this page, by name.
    pub folders: Vec<TreeFolder>,
}

/// A folder and its pages by page number.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeFolder {
    pub name: String,
    pub pages: Vec<TreePage>,
}

impl TreeFolder {
    /// The layer key of the page that enters the folder (its first page).
    pub fn entry_key(&self) -> Option<&str> {
        self.pages.first().map(|page| page.key.as_str())
    }
}

/// One step of the path to a page, for a breadcrumb.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Crumb {
    Profile { name: String, key: String },
    Page { name: String, key: String },
    Folder { name: String, key: String },
}

impl Crumb {
    /// What to show for this step.
    pub fn label(&self) -> &str {
        match self {
            Self::Profile { name, .. } | Self::Page { name, .. } | Self::Folder { name, .. } => {
                name
            }
        }
    }

    /// The layer key to select when this step is chosen: the profile's, the page's, or the
    /// folder's entry page.
    pub fn key(&self) -> &str {
        match self {
            Self::Profile { key, .. } | Self::Page { key, .. } | Self::Folder { key, .. } => key,
        }
    }
}

impl OrganizationTree {
    /// The steps from a profile down to the page `key`, the page itself last: profile, then
    /// page, folder, page... Folders without a parent page start right after the profile.
    /// `None` when the key is not in the tree.
    pub fn path_to(&self, key: &str) -> Option<Vec<Crumb>> {
        self.profiles.iter().find_map(|profile| {
            let mut trail = vec![Crumb::Profile {
                name: profile.name.clone(),
                key: profile.key.clone(),
            }];
            (walk_pages(&profile.pages, key, &mut trail)
                || walk_folders(&profile.loose_folders, key, &mut trail))
            .then_some(trail)
        })
    }
}

// Recursion depth is the tree's own depth, which `Organization::tree` bounds: each folder of
// the stored data is placed once.
fn walk_pages(pages: &[TreePage], key: &str, trail: &mut Vec<Crumb>) -> bool {
    for page in pages {
        trail.push(Crumb::Page {
            name: page.name.clone(),
            key: page.key.clone(),
        });
        if page.key == key || walk_folders(&page.folders, key, trail) {
            return true;
        }
        trail.pop();
    }
    false
}

fn walk_folders(folders: &[TreeFolder], key: &str, trail: &mut Vec<Crumb>) -> bool {
    for folder in folders {
        trail.push(Crumb::Folder {
            name: folder.name.clone(),
            key: folder.entry_key().unwrap_or_default().to_owned(),
        });
        if walk_pages(&folder.pages, key, trail) {
            return true;
        }
        trail.pop();
    }
    false
}

impl Organization {
    /// The whole structure in one call, read-only. See the module documentation.
    pub fn tree(&self) -> OrganizationTree {
        let mut by_profile: BTreeMap<&str, Vec<Entry<'_>>> = BTreeMap::new();
        for (key, view) in &self.views {
            by_profile
                .entry(view.profile.as_str())
                .or_default()
                .push(Entry { key, view });
        }
        let names = self.page_names();
        let profiles = self
            .profiles()
            .into_iter()
            .map(|name| {
                let entries = by_profile.remove(name.as_str()).unwrap_or_default();
                self.profile_tree(name, entries, &names)
            })
            .collect();
        OrganizationTree { profiles }
    }

    fn profile_tree(
        &self,
        name: String,
        entries: Vec<Entry<'_>>,
        names: &PageNames,
    ) -> TreeProfile {
        let page_keys: BTreeSet<&str> = entries.iter().map(|entry| entry.key).collect();
        let mut roots = Vec::new();
        let mut grouped: BTreeMap<(Option<&str>, &[String]), Vec<Entry<'_>>> = BTreeMap::new();
        for entry in entries {
            if entry.view.folder.is_empty() {
                roots.push(entry);
            } else {
                grouped
                    .entry((
                        entry.view.parent_page.as_deref(),
                        entry.view.folder.as_slice(),
                    ))
                    .or_default()
                    .push(entry);
            }
        }
        roots.sort_by_key(Entry::order);
        let groups: Vec<Group<'_>> = grouped
            .into_iter()
            .map(|((parent, path), mut pages)| {
                pages.sort_by_key(Entry::order);
                Group {
                    parent,
                    name: path.last().map_or("", String::as_str),
                    pages,
                }
            })
            .collect();
        let mut children: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
        for (index, group) in groups.iter().enumerate() {
            if let Some(parent) = group.parent {
                children.entry(parent).or_default().push(index);
            }
        }
        let anchored: Vec<bool> = groups
            .iter()
            .map(|group| group.parent.is_some_and(|key| page_keys.contains(key)))
            .collect();
        let mut builder = Builder {
            placed: vec![false; groups.len()],
            groups,
            children,
            names,
        };
        let pages = roots.into_iter().map(|root| builder.page(root)).collect();
        let mut loose_folders = Vec::new();
        // Folders whose parent page is gone (or was never in this profile), with their
        // descendants.
        for (index, anchored) in anchored.into_iter().enumerate() {
            if !anchored {
                loose_folders.extend(builder.folder(index));
            }
        }
        // Whatever is still unplaced hangs in a loop of parents: break it at the first folder.
        for index in 0..builder.groups.len() {
            loose_folders.extend(builder.folder(index));
        }
        TreeProfile {
            key: self.profile_key(&name).unwrap_or_else(|| name.clone()),
            is_base: name == DEFAULT_LAYER,
            focus_rule: self
                .profile_application(&name)
                .map(|application| FocusRule {
                    application: application.to_owned(),
                    returns_to_previous: self.profile_returns_to_previous(&name),
                }),
            name,
            pages,
            loose_folders,
        }
    }
}

#[derive(Clone, Copy)]
struct Entry<'a> {
    key: &'a str,
    view: &'a View,
}

impl<'a> Entry<'a> {
    fn order(&self) -> (u16, &'a str) {
        (self.view.page, self.key)
    }
}

/// The pages of one folder as stored: same profile, folder path and parent page.
struct Group<'a> {
    parent: Option<&'a str>,
    name: &'a str,
    pages: Vec<Entry<'a>>,
}

struct Builder<'a> {
    groups: Vec<Group<'a>>,
    /// Group indexes by parent page key, in folder-name order.
    children: BTreeMap<&'a str, Vec<usize>>,
    placed: Vec<bool>,
    names: &'a PageNames,
}

impl<'a> Builder<'a> {
    fn page(&mut self, entry: Entry<'a>) -> TreePage {
        let folders = self
            .children
            .get(entry.key)
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|index| self.folder(index))
            .collect();
        TreePage {
            key: entry.key.to_owned(),
            name: self.names.name(entry.key).to_owned(),
            number: entry.view.page,
            folders,
        }
    }

    /// Build the folder once; `None` when it was already placed elsewhere. Each folder is built
    /// at most once, which bounds the recursion by the number of folders.
    fn folder(&mut self, index: usize) -> Option<TreeFolder> {
        if std::mem::replace(self.placed.get_mut(index)?, true) {
            return None;
        }
        let group = self.groups.get(index)?;
        let (name, entries) = (group.name.to_owned(), group.pages.clone());
        let pages = entries.into_iter().map(|entry| self.page(entry)).collect();
        Some(TreeFolder { name, pages })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// (key, profile, folder path, page number, parent page): metadata as it could be found
    /// on disk or left behind by a layer deleted behind the organization's back.
    type Row<'a> = (&'a str, &'a str, &'a [&'a str], u16, Option<&'a str>);

    fn organization(rows: &[Row<'_>]) -> Organization {
        let views = rows
            .iter()
            .map(|&(key, profile, folder, page, parent)| {
                (
                    key.to_owned(),
                    View {
                        profile: profile.to_owned(),
                        folder: folder.iter().map(|name| (*name).to_owned()).collect(),
                        page,
                        page_name: None,
                        parent_page: parent.map(str::to_owned),
                    },
                )
            })
            .collect();
        Organization {
            root: None,
            views,
            profile_applications: BTreeMap::new(),
            profile_returns: BTreeSet::new(),
        }
    }

    fn keys(tree: &OrganizationTree) -> Vec<String> {
        fn pages(pages: &[TreePage], keys: &mut Vec<String>) {
            for page in pages {
                keys.push(page.key.clone());
                folders(&page.folders, keys);
            }
        }
        fn folders(list: &[TreeFolder], keys: &mut Vec<String>) {
            for folder in list {
                pages(&folder.pages, keys);
            }
        }
        let mut keys = Vec::new();
        for profile in &tree.profiles {
            pages(&profile.pages, &mut keys);
            folders(&profile.loose_folders, &mut keys);
        }
        keys.sort();
        keys
    }

    fn stored_keys(organization: &Organization) -> Vec<String> {
        organization.views.keys().cloned().collect()
    }

    #[test]
    fn folders_whose_parents_form_a_loop_appear_once_each() {
        let organization = organization(&[
            ("P", "P", &[], 1, None),
            ("a", "P", &["F"], 1, Some("b")),
            ("b", "P", &["G"], 1, Some("a")),
        ]);
        assert_eq!(keys(&organization.tree()), stored_keys(&organization));
    }

    #[test]
    fn a_loop_of_folders_is_broken_at_the_first_one_in_stored_order() {
        // G hangs from page a and sorts before F, which hangs from page b: G opens the loose
        // folder, F nests under G's page b, and G is not placed again under F's page a.
        let organization = organization(&[
            ("P", "P", &[], 1, None),
            ("a", "P", &["F"], 1, Some("b")),
            ("b", "P", &["G"], 1, Some("a")),
        ]);
        let page = |key: &str, folders| TreePage {
            key: key.into(),
            name: "Page 1".into(),
            number: 1,
            folders,
        };
        let expected = vec![TreeFolder {
            name: "G".into(),
            pages: vec![page(
                "b",
                vec![TreeFolder {
                    name: "F".into(),
                    pages: vec![page("a", vec![])],
                }],
            )],
        }];
        assert_eq!(organization.tree().profiles[0].loose_folders, expected);
    }

    #[test]
    fn a_folder_whose_parent_is_one_of_its_own_pages_appears_once() {
        let organization = organization(&[
            ("P", "P", &[], 1, None),
            ("a", "P", &["F"], 1, Some("b")),
            ("b", "P", &["F"], 2, Some("b")),
        ]);
        assert_eq!(keys(&organization.tree()), stored_keys(&organization));
    }

    #[test]
    fn a_parent_in_another_profile_leaves_the_folder_loose_in_its_own_profile() {
        let organization = organization(&[
            ("P", "P", &[], 1, None),
            ("Q", "Q", &[], 1, None),
            ("f", "Q", &["F"], 1, Some("P")),
        ]);
        let tree = organization.tree();
        let loose: Vec<_> = tree
            .profiles
            .iter()
            .map(|profile| (profile.name.as_str(), profile.loose_folders.len()))
            .collect();
        assert_eq!(loose, [("P", 0), ("Q", 1)]);
    }

    #[test]
    fn a_folder_page_without_a_parent_is_loose() {
        let organization = organization(&[("P", "P", &[], 1, None), ("f", "P", &["F"], 1, None)]);
        assert_eq!(organization.tree().profiles[0].loose_folders.len(), 1);
    }

    #[test]
    fn a_top_level_page_that_names_a_parent_is_still_a_top_level_page() {
        let organization = organization(&[("P", "P", &[], 1, Some("elsewhere"))]);
        assert_eq!(organization.tree().profiles[0].pages.len(), 1);
    }

    #[test]
    fn pages_sharing_a_number_are_all_listed_by_key() {
        let organization = organization(&[
            ("P", "P", &[], 1, None),
            ("b", "P", &[], 2, None),
            ("a", "P", &[], 2, None),
        ]);
        let tree = organization.tree();
        let order: Vec<_> = tree.profiles[0]
            .pages
            .iter()
            .map(|page| page.key.as_str())
            .collect();
        assert_eq!(order, ["P", "a", "b"]);
    }

    #[test]
    fn a_chain_as_deep_as_the_layer_limit_is_built_and_found() {
        let names: Vec<String> = (0..63).map(|depth| format!("k{depth}")).collect();
        let paths: Vec<Vec<&str>> = (0..63)
            .map(|depth| names[..=depth].iter().map(String::as_str).collect())
            .collect();
        let parents: Vec<&str> = std::iter::once("P")
            .chain(names.iter().map(String::as_str))
            .collect();
        let mut rows: Vec<Row<'_>> = vec![("P", "P", &[], 1, None)];
        rows.extend(
            names
                .iter()
                .zip(&paths)
                .zip(&parents)
                .map(|((key, path), parent)| {
                    (key.as_str(), "P", path.as_slice(), 1, Some(*parent))
                }),
        );
        let organization = organization(&rows);
        let tree = organization.tree();
        assert_eq!(
            (
                keys(&tree),
                tree.path_to("k62").map(|path| path.len()),
                tree.profiles[0].loose_folders.len()
            ),
            (stored_keys(&organization), Some(2 + 2 * 63), 0)
        );
    }

    #[test]
    fn a_path_through_a_loop_is_finite() {
        let organization = organization(&[
            ("P", "P", &[], 1, None),
            ("a", "P", &["F"], 1, Some("b")),
            ("b", "P", &["G"], 1, Some("a")),
        ]);
        let tree = organization.tree();
        assert_eq!(
            (tree.path_to("a").is_some(), tree.path_to("b").is_some()),
            (true, true)
        );
    }
}
