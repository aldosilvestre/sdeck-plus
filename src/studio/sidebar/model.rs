//! The sidebar's rows as plain data, built from the organization tree: what each row says, with
//! no widget in sight.

use super::PageMini;
use sdeck_plus::organization::{FocusRule, OrganizationTree, TreeFolder, TreePage, TreeProfile};
use std::collections::BTreeMap;

/// What makes a row the same row after an update.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum NodeId {
    Profile(String),
    /// By layer key, which a rename keeps.
    Page(String),
    /// By the layer key of its first page, which a rename keeps.
    Folder(String),
    NewPage(String),
}

/// What a row shows and what its commands name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum NodeData {
    Profile {
        name: String,
        is_base: bool,
        rule: Option<FocusRule>,
        /// It holds the active page.
        current: bool,
    },
    Page {
        profile: String,
        key: String,
        name: String,
        mini: PageMini,
        active: bool,
    },
    Folder {
        profile: String,
        /// The page it hangs from; a folder that lost its page has none.
        owner: Option<String>,
        name: String,
        /// The key of its first page.
        entry: String,
        pages: usize,
    },
    /// The "New page" row at the end of a profile.
    NewPage {
        profile: String,
        /// A page in the folder the new page goes to.
        beside: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Node {
    pub(super) id: NodeId,
    pub(super) data: NodeData,
    pub(super) children: Vec<Node>,
}

impl Node {
    /// Whether the row has an arrow to open it.
    pub(super) fn expandable(&self) -> bool {
        match self.data {
            NodeData::Profile { .. } | NodeData::Folder { .. } => true,
            NodeData::Page { .. } => !self.children.is_empty(),
            NodeData::NewPage { .. } => false,
        }
    }
}

impl NodeData {
    pub(super) fn title(&self) -> &str {
        match self {
            Self::Profile { name, .. } | Self::Page { name, .. } | Self::Folder { name, .. } => {
                name
            }
            Self::NewPage { .. } => "New page",
        }
    }

    /// The line under the title; empty for the "New page" row.
    pub(super) fn detail(&self) -> String {
        match self {
            Self::Profile { rule, .. } => rule_words(rule.as_ref()),
            Self::Page { mini, .. } => match mini.used() {
                0 => "Empty page".into(),
                1 => "1 key".into(),
                keys => format!("{keys} keys"),
            },
            Self::Folder { pages: 1, .. } => "Folder · 1 page".into(),
            Self::Folder { pages, .. } => format!("Folder · {pages} pages"),
            Self::NewPage { .. } => String::new(),
        }
    }

    /// What assistive technology reads for the row.
    pub(super) fn accessible(&self) -> String {
        match self {
            Self::Profile {
                name,
                rule,
                current,
                ..
            } => {
                let rule = rule.as_ref().map_or_else(
                    || "manual".to_owned(),
                    |rule| format!("switches in for {}", rule.application),
                );
                let current = if *current { ", current profile" } else { "" };
                format!("Profile {name}, {rule}{current}")
            }
            Self::Page { name, active, .. } => {
                let keys = self.detail().to_lowercase();
                let active = if *active { ", current page" } else { "" };
                format!("Page {name}, {keys}{active}")
            }
            Self::Folder { name, pages, .. } => {
                let noun = if *pages == 1 { "page" } else { "pages" };
                format!("Folder {name}, {pages} {noun}")
            }
            Self::NewPage { profile, .. } => format!("New page in {profile}"),
        }
    }

    /// The whole name, which the row may have cut, and what it says under it.
    pub(super) fn tooltip(&self) -> String {
        match self {
            Self::Profile {
                name,
                rule: Some(rule),
                ..
            } if rule.returns_to_previous => format!(
                "{name}\n{}, then returns to the previous profile",
                self.detail()
            ),
            Self::NewPage { .. } => self.accessible(),
            _ => format!("{}\n{}", self.title(), self.detail()),
        }
    }

    /// The row in the words of its menu button: "page Everyday".
    pub(super) fn subject(&self) -> String {
        let kind = match self {
            Self::Profile { .. } => "profile",
            Self::Page { .. } => "page",
            Self::Folder { .. } => "folder",
            Self::NewPage { .. } => "row",
        };
        format!("{kind} {}", self.title())
    }
}

/// A profile's automatic switching in a few words: "Auto · kitty", or "Manual" without a rule.
pub(crate) fn rule_words(rule: Option<&FocusRule>) -> String {
    rule.map_or_else(
        || "Manual".into(),
        |rule| format!("Auto · {}", rule.application),
    )
}

/// The rows to open so the page `active` shows: its profile, its pages and its folders.
pub(super) fn ancestors(tree: &OrganizationTree, active: &str) -> Vec<NodeId> {
    use sdeck_plus::organization::Crumb;
    let mut path: Vec<NodeId> = tree
        .path_to(active)
        .unwrap_or_default()
        .iter()
        .map(|crumb| match crumb {
            Crumb::Profile { name, .. } => NodeId::Profile(name.clone()),
            Crumb::Page { key, .. } => NodeId::Page(key.clone()),
            Crumb::Folder { key, .. } => NodeId::Folder(key.clone()),
        })
        .collect();
    path.pop();
    path
}

/// The profile that holds the page `key`.
pub(super) fn profile_of<'a>(tree: &'a OrganizationTree, key: &str) -> Option<&'a TreeProfile> {
    let path = tree.path_to(key)?;
    let name = path.first()?.label();
    tree.profiles.iter().find(|profile| profile.name == name)
}

/// The page a new top-level page of `profile` goes beside.
pub(super) fn top_page(profile: &TreeProfile) -> &str {
    profile
        .pages
        .first()
        .map_or(profile.key.as_str(), |page| page.key.as_str())
}

/// The rows of the whole tree. A page without a miniature in `minis` reads empty.
pub(super) fn build(
    tree: &OrganizationTree,
    minis: &BTreeMap<String, PageMini>,
    active: &str,
) -> Vec<Node> {
    let current = profile_of(tree, active).map(|profile| profile.name.as_str());
    tree.profiles
        .iter()
        .map(|profile| {
            let builder = Builder {
                minis,
                active,
                profile: &profile.name,
            };
            let mut children: Vec<Node> = profile
                .pages
                .iter()
                .map(|page| builder.page(page))
                .collect();
            children.extend(
                profile
                    .loose_folders
                    .iter()
                    .filter_map(|folder| builder.folder(folder, None)),
            );
            children.push(Node {
                id: NodeId::NewPage(profile.name.clone()),
                data: NodeData::NewPage {
                    profile: profile.name.clone(),
                    beside: top_page(profile).to_owned(),
                },
                children: Vec::new(),
            });
            Node {
                id: NodeId::Profile(profile.name.clone()),
                data: NodeData::Profile {
                    name: profile.name.clone(),
                    is_base: profile.is_base,
                    rule: profile.focus_rule.clone(),
                    current: current == Some(profile.name.as_str()),
                },
                children,
            }
        })
        .collect()
}

struct Builder<'a> {
    minis: &'a BTreeMap<String, PageMini>,
    active: &'a str,
    profile: &'a str,
}

// The recursion is as deep as the tree, which `Organization::tree` bounds.
impl Builder<'_> {
    fn page(&self, page: &TreePage) -> Node {
        Node {
            id: NodeId::Page(page.key.clone()),
            data: NodeData::Page {
                profile: self.profile.to_owned(),
                key: page.key.clone(),
                name: page.name.clone(),
                mini: self.minis.get(&page.key).cloned().unwrap_or_default(),
                active: page.key == self.active,
            },
            children: page
                .folders
                .iter()
                .filter_map(|folder| self.folder(folder, Some(&page.key)))
                .collect(),
        }
    }

    /// A folder without pages does not exist in the store, so none is listed.
    fn folder(&self, folder: &TreeFolder, owner: Option<&str>) -> Option<Node> {
        let entry = folder.entry_key()?.to_owned();
        Some(Node {
            id: NodeId::Folder(entry.clone()),
            data: NodeData::Folder {
                profile: self.profile.to_owned(),
                owner: owner.map(str::to_owned),
                name: folder.name.clone(),
                entry,
                pages: folder.pages.len(),
            },
            children: folder.pages.iter().map(|page| self.page(page)).collect(),
        })
    }
}
