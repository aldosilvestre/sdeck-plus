//! How a page is named wherever it is chosen or named: by its own name, not by its layer key.
//!
//! The layer key is what stores hold and never changes; [`Organization::page_names`] says what to
//! show for it. A page without a name is "Page N". Pages of one profile that share a name carry
//! their number too, and two folders of one name on different pages are told apart by the page
//! that holds them, so no two pages read the same.

use super::{Organization, View};
use std::collections::{BTreeMap, BTreeSet};

/// The names of every page, by layer key. A key that names no page reads as itself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PageNames(BTreeMap<String, PageName>);

#[derive(Clone, Debug, PartialEq, Eq)]
struct PageName {
    name: String,
    label: String,
}

impl PageNames {
    /// The page `key` by itself: "Power Menu".
    pub fn name<'a>(&'a self, key: &'a str) -> &'a str {
        self.0.get(key).map_or(key, |page| &page.name)
    }

    /// The page `key` behind its profile and folders: "Base / Power Menu".
    pub fn label<'a>(&'a self, key: &'a str) -> &'a str {
        self.0.get(key).map_or(key, |page| &page.label)
    }
}

impl Organization {
    /// The name the page `key` has by itself, as a rename form holds it: without the number that
    /// tells it apart. `None` for a key that names no page.
    pub fn own_page_name(&self, key: &str) -> Option<String> {
        self.views.get(key).map(View::page_name)
    }

    /// What to show for every page now; see [`PageNames`].
    pub fn page_names(&self) -> PageNames {
        let mut shared: BTreeMap<(&str, String), usize> = BTreeMap::new();
        for view in self.views.values() {
            *shared.entry((&view.profile, view.page_name())).or_default() += 1;
        }
        let mut pages: Vec<(&String, &View, String)> = self
            .views
            .iter()
            .map(|(key, view)| {
                let name = view.page_name();
                let number = format!("Page {}", view.page);
                let alone = shared.get(&(view.profile.as_str(), name.clone())) == Some(&1);
                // A name that already says the number is not followed by it again.
                let name = if alone || name == number {
                    name
                } else {
                    format!("{name} ({})", view.page)
                };
                (key, view, name)
            })
            .collect();
        // Pages that hold folders come first: the folders' labels may need theirs.
        pages.sort_by_key(|(key, view, _)| (view.folder.len(), view.page, *key));
        let mut plain: BTreeMap<String, usize> = BTreeMap::new();
        for (_, view, name) in &pages {
            *plain
                .entry(label(&view.profile, &view.folder, name))
                .or_default() += 1;
        }
        let mut names = BTreeMap::new();
        let mut taken = BTreeSet::new();
        for (key, view, name) in pages {
            let mut full = label(&view.profile, &view.folder, &name);
            if plain.get(&full).is_some_and(|count| *count > 1) {
                let holder: Option<&PageName> = view
                    .parent_page
                    .as_ref()
                    .and_then(|parent| names.get(parent));
                if let (Some(holder), Some(folder)) = (holder, view.folder.last()) {
                    full = label(&holder.label, std::slice::from_ref(folder), &name);
                }
            }
            // Only damaged metadata still reads alike here.
            let mut unique = full.clone();
            let mut copy = 1usize;
            while !taken.insert(unique.clone()) {
                copy += 1;
                unique = format!("{full} ({copy})");
            }
            names.insert(
                key.clone(),
                PageName {
                    name,
                    label: unique,
                },
            );
        }
        PageNames(names)
    }
}

fn label(front: &str, folders: &[String], name: &str) -> String {
    std::iter::once(front)
        .chain(folders.iter().map(String::as_str))
        .chain([name])
        .collect::<Vec<_>>()
        .join(" / ")
}
