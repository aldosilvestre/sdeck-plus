//! `Organization::tree()`: the whole profile > page > folder > page structure in one call,
//! read-only, through the public API only.

use sdeck_plus::{
    layers::LayerStore,
    organization::{
        Crumb, FocusRule, Organization, OrganizationTree, PageNames, TreeFolder, TreePage,
        TreeProfile,
    },
};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

struct Fixture {
    root: PathBuf,
    layers: LayerStore,
    organization: Organization,
}

impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!(
            "sdeck-organization-tree-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        let layers = LayerStore::open_at(&root).unwrap();
        let organization = Organization::open_at(&root, &layers).unwrap();
        Self {
            root,
            layers,
            organization,
        }
    }

    /// A new root profile (its own layer, adopted by `sync`).
    fn profile(&mut self, name: &str) {
        self.layers.create(name).unwrap();
        self.organization.sync(&self.layers);
    }

    fn select(&mut self, key: &str) {
        assert!(self.layers.select(key), "{key} must exist");
    }

    fn page(&mut self) -> String {
        self.organization.create_page(&mut self.layers).unwrap()
    }

    fn named_page(&mut self, name: &str) -> String {
        self.organization
            .create_named_page(&mut self.layers, name)
            .unwrap()
    }

    fn folder(&mut self, name: &str) -> String {
        self.organization
            .create_folder(&mut self.layers, name)
            .unwrap()
    }

    fn tree(&self) -> OrganizationTree {
        self.organization.tree()
    }

    fn files(&self) -> Vec<(String, Vec<u8>)> {
        let mut files: Vec<_> = fs::read_dir(&self.root)
            .unwrap()
            .map(|entry| {
                let entry = entry.unwrap();
                (
                    entry.file_name().to_string_lossy().into_owned(),
                    fs::read(entry.path()).unwrap_or_default(),
                )
            })
            .collect();
        files.sort();
        files
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn page(key: &str, name: &str, number: u16, folders: Vec<TreeFolder>) -> TreePage {
    TreePage {
        key: key.into(),
        name: name.into(),
        number,
        folders,
    }
}

fn folder(name: &str, pages: Vec<TreePage>) -> TreeFolder {
    TreeFolder {
        name: name.into(),
        pages,
    }
}

fn profile_named<'a>(tree: &'a OrganizationTree, name: &str) -> &'a TreeProfile {
    tree.profiles
        .iter()
        .find(|profile| profile.name == name)
        .unwrap_or_else(|| panic!("profile {name} must be in the tree"))
}

fn collect_page_keys(pages: &[TreePage], keys: &mut Vec<String>) {
    for page in pages {
        keys.push(page.key.clone());
        collect_folder_keys(&page.folders, keys);
    }
}

fn collect_folder_keys(folders: &[TreeFolder], keys: &mut Vec<String>) {
    for folder in folders {
        collect_page_keys(&folder.pages, keys);
    }
}

/// Every layer key in the tree, sorted, duplicates kept.
fn page_keys(tree: &OrganizationTree) -> Vec<String> {
    let mut keys = Vec::new();
    for profile in &tree.profiles {
        collect_page_keys(&profile.pages, &mut keys);
        collect_folder_keys(&profile.loose_folders, &mut keys);
    }
    keys.sort();
    keys
}

#[test]
fn base_only_has_one_profile_with_one_page() {
    let f = Fixture::new();
    assert_eq!(
        f.tree(),
        OrganizationTree {
            profiles: vec![TreeProfile {
                name: "Base".into(),
                key: "Base".into(),
                is_base: true,
                focus_rule: None,
                pages: vec![page("Base", "Page 1", 1, vec![])],
                loose_folders: vec![],
            }]
        }
    );
}

#[test]
fn profiles_come_in_the_stored_order_with_base_first() {
    let mut f = Fixture::new();
    for name in ["Zoom", "Alpha", "Studio"] {
        f.profile(name);
    }
    let names: Vec<_> = f.tree().profiles.into_iter().map(|p| p.name).collect();
    assert_eq!(names, f.organization.profiles());
    assert_eq!(names, ["Base", "Alpha", "Studio", "Zoom"]);
}

#[test]
fn each_profile_carries_its_key_and_whether_it_is_base() {
    let mut f = Fixture::new();
    f.profile("Studio");
    let tree = f.tree();
    let facts: Vec<_> = tree
        .profiles
        .iter()
        .map(|p| (p.name.as_str(), p.key.as_str(), p.is_base))
        .collect();
    assert_eq!(facts, [("Base", "Base", true), ("Studio", "Studio", false)]);
}

#[test]
fn a_profile_key_is_the_one_that_selects_the_profile() {
    let mut f = Fixture::new();
    f.profile("Studio");
    f.select("Studio");
    f.page();
    let tree = f.tree();
    assert_eq!(
        profile_named(&tree, "Studio").key,
        f.organization.profile_key("Studio").unwrap()
    );
}

#[test]
fn focus_rules_report_the_application_and_whether_it_returns_to_the_previous_profile() {
    let mut f = Fixture::new();
    for name in ["Studio", "Zoom", "Manual"] {
        f.profile(name);
    }
    f.organization
        .set_profile_application("Studio", "obs")
        .unwrap();
    f.organization
        .set_profile_application("Zoom", "zoom")
        .unwrap();
    f.organization
        .set_profile_returns_to_previous("Zoom", true)
        .unwrap();
    let tree = f.tree();
    let rules: Vec<_> = tree
        .profiles
        .iter()
        .map(|p| (p.name.as_str(), p.focus_rule.clone()))
        .collect();
    assert_eq!(
        rules,
        [
            ("Base", None),
            ("Manual", None),
            (
                "Studio",
                Some(FocusRule {
                    application: "obs".into(),
                    returns_to_previous: false
                })
            ),
            (
                "Zoom",
                Some(FocusRule {
                    application: "zoom".into(),
                    returns_to_previous: true
                })
            ),
        ]
    );
}

#[test]
fn pages_follow_their_page_number_not_their_key() {
    let mut f = Fixture::new();
    let zulu = f.named_page("Zulu");
    let alpha = f.named_page("Alpha");
    let tree = f.tree();
    assert_eq!(
        profile_named(&tree, "Base").pages,
        [
            page("Base", "Page 1", 1, vec![]),
            page(&zulu, "Zulu", 2, vec![]),
            page(&alpha, "Alpha", 3, vec![]),
        ]
    );
}

#[test]
fn removed_page_slots_stay_gaps_and_renamed_pages_show_their_display_name() {
    let mut f = Fixture::new();
    let second = f.page();
    let third = f.page();
    let fourth = f.page();
    f.select(&fourth);
    f.organization.rename_page(&f.layers, "Mixer").unwrap();
    f.select(&third);
    f.organization.remove_page(&mut f.layers).unwrap();
    let tree = f.tree();
    let shown: Vec<_> = profile_named(&tree, "Base")
        .pages
        .iter()
        .map(|p| (p.key.as_str(), p.name.as_str(), p.number))
        .collect();
    assert_eq!(
        shown,
        [
            ("Base", "Page 1", 1),
            (second.as_str(), "Page 2", 2),
            (fourth.as_str(), "Mixer", 4),
        ]
    );
}

#[test]
fn folders_hang_from_their_parent_page_recursively() {
    let mut f = Fixture::new();
    let second = f.page();
    let tools_in_second = f.folder("Tools");
    let tools_second = f.page();
    let deep = f.folder("Deep");
    f.select("Base");
    let tools_in_base = f.folder("Tools");
    assert_eq!(
        profile_named(&f.tree(), "Base").pages,
        [
            page(
                "Base",
                "Page 1",
                1,
                vec![folder(
                    "Tools",
                    vec![page(&tools_in_base, "Page 1", 1, vec![])]
                )]
            ),
            page(
                &second,
                "Page 2",
                2,
                vec![folder(
                    "Tools",
                    vec![
                        page(&tools_in_second, "Page 1", 1, vec![]),
                        page(
                            &tools_second,
                            "Page 2",
                            2,
                            vec![folder("Deep", vec![page(&deep, "Page 1", 1, vec![])])]
                        ),
                    ]
                )]
            ),
        ]
    );
}

#[test]
fn sibling_folders_are_listed_by_name() {
    let mut f = Fixture::new();
    let zoo = f.folder("Zoo");
    f.select("Base");
    let apps = f.folder("Apps");
    let tree = f.tree();
    assert_eq!(
        profile_named(&tree, "Base").pages[0].folders,
        [
            folder("Apps", vec![page(&apps, "Page 1", 1, vec![])]),
            folder("Zoo", vec![page(&zoo, "Page 1", 1, vec![])]),
        ]
    );
}

#[test]
fn a_folder_reports_the_page_that_enters_it() {
    let mut f = Fixture::new();
    let first = f.folder("Tools");
    f.page();
    let tree = f.tree();
    assert_eq!(
        profile_named(&tree, "Base").pages[0].folders[0].entry_key(),
        Some(first.as_str())
    );
}

#[test]
fn a_profile_lists_only_its_own_pages_and_folders() {
    let mut f = Fixture::new();
    f.profile("Studio");
    f.select("Studio");
    let studio_page = f.page();
    let studio_folder = f.folder("Scenes");
    let tree = f.tree();
    assert_eq!(
        (
            profile_named(&tree, "Base").pages.len(),
            profile_named(&tree, "Studio").pages.clone()
        ),
        (
            1,
            vec![
                page("Studio", "Page 1", 1, vec![]),
                page(
                    &studio_page,
                    "Page 2",
                    2,
                    vec![folder(
                        "Scenes",
                        vec![page(&studio_folder, "Page 1", 1, vec![])]
                    )]
                ),
            ]
        )
    );
}

#[test]
fn every_layer_appears_exactly_once() {
    let mut f = Fixture::new();
    f.profile("Studio");
    f.page();
    f.folder("A");
    f.page();
    f.folder("B");
    f.select("Studio");
    f.folder("C");
    let mut expected = f.layers.names();
    expected.sort();
    assert_eq!(page_keys(&f.tree()), expected);
}

#[test]
fn path_to_lists_the_profile_pages_and_folders_down_to_the_page() {
    let mut f = Fixture::new();
    let second = f.page();
    let tools_first = f.folder("Tools");
    let tools_second = f.page();
    let deep = f.folder("Deep");
    let path = f.tree().path_to(&deep);
    assert_eq!(
        path,
        Some(vec![
            Crumb::Profile {
                name: "Base".into(),
                key: "Base".into()
            },
            Crumb::Page {
                name: "Page 2".into(),
                key: second
            },
            Crumb::Folder {
                name: "Tools".into(),
                key: tools_first
            },
            Crumb::Page {
                name: "Page 2".into(),
                key: tools_second
            },
            Crumb::Folder {
                name: "Deep".into(),
                key: deep.clone()
            },
            Crumb::Page {
                name: "Page 1".into(),
                key: deep
            },
        ])
    );
}

#[test]
fn path_to_a_first_page_is_the_profile_then_the_page() {
    let f = Fixture::new();
    assert_eq!(
        f.tree().path_to("Base"),
        Some(vec![
            Crumb::Profile {
                name: "Base".into(),
                key: "Base".into()
            },
            Crumb::Page {
                name: "Page 1".into(),
                key: "Base".into()
            },
        ])
    );
}

#[test]
fn path_to_works_in_every_profile() {
    let mut f = Fixture::new();
    f.profile("Studio");
    f.select("Studio");
    let page_key = f.page();
    let path = f.tree().path_to(&page_key).unwrap();
    assert_eq!(
        path.first(),
        Some(&Crumb::Profile {
            name: "Studio".into(),
            key: "Studio".into()
        })
    );
}

#[test]
fn path_to_an_unknown_key_is_none() {
    let f = Fixture::new();
    assert_eq!(f.tree().path_to("Nope"), None);
}

#[test]
fn crumbs_expose_their_label_and_target_key() {
    let crumb = Crumb::Folder {
        name: "Tools".into(),
        key: "Base / Tools / Page 1".into(),
    };
    assert_eq!(
        (crumb.label(), crumb.key()),
        ("Tools", "Base / Tools / Page 1")
    );
}

#[test]
fn a_folder_whose_parent_page_was_deleted_is_listed_once_under_its_profile() {
    let mut f = Fixture::new();
    let second = f.page();
    let orphan = f.folder("Tools");
    f.layers.remove(&second).unwrap();
    f.organization.sync(&f.layers);
    let tree = f.tree();
    let base = profile_named(&tree, "Base");
    assert_eq!(
        (&base.pages, &base.loose_folders),
        (
            &vec![page("Base", "Page 1", 1, vec![])],
            &vec![folder("Tools", vec![page(&orphan, "Page 1", 1, vec![])])]
        )
    );
}

#[test]
fn the_path_to_a_page_in_a_detached_folder_starts_at_its_profile() {
    let mut f = Fixture::new();
    let second = f.page();
    let orphan = f.folder("Tools");
    f.layers.remove(&second).unwrap();
    f.organization.sync(&f.layers);
    assert_eq!(
        f.tree().path_to(&orphan),
        Some(vec![
            Crumb::Profile {
                name: "Base".into(),
                key: "Base".into()
            },
            Crumb::Folder {
                name: "Tools".into(),
                key: orphan.clone()
            },
            Crumb::Page {
                name: "Page 1".into(),
                key: orphan
            },
        ])
    );
}

#[test]
fn descendants_of_a_detached_folder_stay_below_it() {
    let mut f = Fixture::new();
    let second = f.page();
    let tools = f.folder("Tools");
    let deep = f.folder("Deep");
    f.layers.remove(&second).unwrap();
    f.organization.sync(&f.layers);
    let tree = f.tree();
    assert_eq!(
        profile_named(&tree, "Base").loose_folders,
        [folder(
            "Tools",
            vec![page(
                &tools,
                "Page 1",
                1,
                vec![folder("Deep", vec![page(&deep, "Page 1", 1, vec![])])]
            )]
        )]
    );
}

#[test]
fn a_profile_whose_own_pages_are_gone_still_lists_its_folder() {
    let mut f = Fixture::new();
    f.profile("Studio");
    f.select("Studio");
    let orphan = f.folder("Scenes");
    f.layers.remove("Studio").unwrap();
    f.organization.sync(&f.layers);
    let tree = f.tree();
    let studio = profile_named(&tree, "Studio");
    assert_eq!(
        (
            &studio.key,
            &studio.pages,
            page_keys(&tree).contains(&orphan)
        ),
        (&orphan, &vec![], true)
    );
}

#[test]
fn a_layer_removed_before_sync_still_appears_once() {
    let mut f = Fixture::new();
    let second = f.page();
    f.layers.remove(&second).unwrap();
    let occurrences = page_keys(&f.tree())
        .iter()
        .filter(|key| **key == second)
        .count();
    assert_eq!(occurrences, 1);
}

#[test]
fn calling_tree_leaves_the_stored_files_unchanged() {
    let mut f = Fixture::new();
    f.profile("Studio");
    f.page();
    f.folder("Tools");
    f.organization
        .set_profile_application("Studio", "obs")
        .unwrap();
    f.layers.persist().unwrap();
    f.organization.persist().unwrap();
    let before = f.files();
    f.tree();
    f.tree();
    assert_eq!(f.files(), before);
}

#[test]
fn calling_tree_leaves_the_organization_and_the_selection_unchanged() {
    let mut f = Fixture::new();
    f.profile("Studio");
    f.page();
    f.folder("Tools");
    let before = format!("{:?}", f.organization);
    let active = f.layers.active().to_owned();
    f.tree();
    assert_eq!(
        (format!("{:?}", f.organization), f.layers.active()),
        (before, active.as_str())
    );
}

#[test]
fn two_calls_give_equal_trees_and_a_change_makes_them_differ() {
    let mut f = Fixture::new();
    let first = f.tree();
    let again = f.tree();
    f.page();
    assert_eq!((first == again, first == f.tree()), (true, false));
}

/// The name and the full label of each page in `keys`.
fn shown<'a>(names: &'a PageNames, keys: &[&'a str]) -> Vec<(&'a str, &'a str)> {
    keys.iter()
        .map(|key| (names.name(key), names.label(key)))
        .collect()
}

#[test]
fn a_page_is_named_by_its_own_name_behind_its_profile_and_folders() {
    let mut f = Fixture::new();
    // Created unnamed and named afterwards: its layer key still reads "Base / Page 2".
    let power = f.page();
    assert_eq!(power, "Base / Page 2");
    f.organization
        .rename_page_at(&f.layers, &power, "Power Menu")
        .unwrap();
    f.select("Base");
    let sounds = f.folder("sonidos");
    f.organization
        .rename_page_at(&f.layers, &sounds, "Pagina 1")
        .unwrap();
    f.profile("OBS");
    let names = f.organization.page_names();
    assert_eq!(
        shown(&names, &["Base", &power, &sounds, "OBS"]),
        [
            // A page without a name is its number, behind its profile even when it is the
            // profile's first page.
            ("Page 1", "Base / Page 1"),
            ("Power Menu", "Base / Power Menu"),
            ("Pagina 1", "Base / sonidos / Pagina 1"),
            ("Page 1", "OBS / Page 1"),
        ]
    );
}

#[test]
fn pages_of_a_profile_that_share_a_name_carry_their_number() {
    let mut f = Fixture::new();
    f.profile("OBS");
    f.select("OBS");
    f.organization.rename_page(&f.layers, "Scenes").unwrap();
    let second = f.named_page("Scenes");
    let third = f.named_page("Mics");
    f.organization
        .rename_page_at(&f.layers, "Base", "Scenes")
        .unwrap();
    // Each profile counts its own names.
    assert_eq!(
        shown(
            &f.organization.page_names(),
            &["OBS", &second, &third, "Base"]
        ),
        [
            ("Scenes (1)", "OBS / Scenes (1)"),
            ("Scenes (2)", "OBS / Scenes (2)"),
            ("Mics", "OBS / Mics"),
            ("Scenes", "Base / Scenes"),
        ]
    );
    let plan = f.organization.page_removal(&f.layers, &second).unwrap();
    assert_eq!(plan.name, "Scenes (2)");
    // Another folder of the same profile counts too.
    f.select("Base");
    let folder = f.folder("Tools");
    f.organization
        .rename_page_at(&f.layers, &folder, "Scenes")
        .unwrap();
    assert_eq!(
        shown(&f.organization.page_names(), &["Base", &folder]),
        [
            ("Scenes (1)", "Base / Scenes (1)"),
            ("Scenes (1)", "Base / Tools / Scenes (1)"),
        ]
    );
}

#[test]
fn a_number_is_not_added_to_a_name_that_already_says_it() {
    let mut f = Fixture::new();
    // What the rename form offers back, saved unchanged.
    f.organization.rename_page(&f.layers, "Page 1").unwrap();
    let second = f.page();
    f.select("Base");
    let third = f.named_page("Page 2");
    f.select("Base");
    let folder = f.folder("Tools");
    assert_eq!(
        shown(
            &f.organization.page_names(),
            &["Base", &second, &third, &folder]
        ),
        [
            ("Page 1", "Base / Page 1"),
            ("Page 2", "Base / Page 2"),
            ("Page 2 (3)", "Base / Page 2 (3)"),
            ("Page 1", "Base / Tools / Page 1"),
        ]
    );
}

#[test]
fn folders_of_one_name_on_two_pages_are_told_apart_by_the_page_that_holds_them() {
    let mut f = Fixture::new();
    let second = f.page();
    f.select("Base");
    let first_sounds = f.folder("sonidos");
    f.select(&second);
    let second_sounds = f.folder("sonidos");
    let names = f.organization.page_names();
    assert_eq!(
        shown(&names, &[&first_sounds, &second_sounds]),
        [
            ("Page 1", "Base / Page 1 / sonidos / Page 1"),
            ("Page 1", "Base / Page 2 / sonidos / Page 1"),
        ]
    );
}

#[test]
fn renaming_a_page_renames_it_everywhere_and_keeps_its_layer_key() {
    let mut f = Fixture::new();
    let second = f.page();
    let keys = f.layers.names();
    f.organization
        .rename_page_at(&f.layers, &second, "Power Menu")
        .unwrap();
    assert_eq!(
        f.organization.page_names().label(&second),
        "Base / Power Menu"
    );
    f.organization
        .rename_page_at(&f.layers, &second, "Lights")
        .unwrap();
    assert_eq!(f.organization.page_names().label(&second), "Base / Lights");
    assert_eq!(f.layers.names(), keys);
    // What is no page of the organization reads as itself.
    let names = f.organization.page_names();
    assert_eq!(
        (names.name("@touchscreen:2"), names.label("Gone")),
        ("@touchscreen:2", "Gone")
    );
}
