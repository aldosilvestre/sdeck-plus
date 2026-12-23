//! The organization operations addressed by layer key: what the sidebar asks for names a page,
//! folder or profile that is not necessarily the active one. Each has the rules, names and error
//! messages of the active-page function and, through the public API only, leaves the same files.

use sdeck_plus::{
    features::{FeatureAction, MultiStep},
    info::InfoSource,
    layers::{Action, LayerStore, PageReturn, Trigger},
    local_artwork::ArtworkStore,
    organization::{NavigationAction, Organization, RemovalPlan, RemovedPage},
};
use std::{
    fs, io,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

const GONE: &str = "The page is no longer available.";
const OWNER_GONE: &str = "The owning page is no longer available.";
const BAD_PAGE_NAME: &str = "page name must contain 1-64 bytes and no control characters";
const BAD_FOLDER_NAME: &str = "folder names must be 1-64 printable characters without separators";
const FULL: &str = "duplicate layer or layer limit reached";

struct Fixture {
    root: PathBuf,
    layers: LayerStore,
    organization: Organization,
}

impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!(
            "sdeck-organization-by-key-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        let mut layers = LayerStore::open_at(&root).unwrap();
        let organization = Organization::open_at(&root, &layers).unwrap();
        let mut artwork = ArtworkStore::open_at_for_layer(&root, None).unwrap();
        layers
            .initialize_touchscreens(&organization, &mut artwork)
            .unwrap();
        Self {
            root,
            layers,
            organization,
        }
    }

    /// Two profiles with folders two deep, links between them and bindings on keys and touch.
    ///
    /// Base: "Base" (folders "Tools" and "Other"), "Base / Page 2".
    /// "Tools": two pages, the second with the folder "Deep".
    /// Studio: "Studio" (folder "Scenes"), "Studio / Page 2".
    fn populated() -> Self {
        let mut f = Self::new();
        f.layers.create("Studio").unwrap();
        f.organization.sync(&f.layers);
        f.sync_touch();
        f.organization
            .set_profile_application("Studio", "obs")
            .unwrap();

        f.page(); // Base / Page 2
        f.select("Base");
        f.folder("Tools"); // Base / Tools / Page 1
        f.page(); // Base / Tools / Page 2
        f.folder("Deep"); // Base / Tools / Deep / Page 1
        f.select("Base");
        f.folder("Other"); // Base / Other / Page 1
        f.select("Studio");
        f.page(); // Studio / Page 2
        f.select("Studio");
        f.folder("Scenes"); // Studio / Scenes / Page 1

        f.bind("Base", Trigger::KeyPress(1), open_folder("Tools"));
        f.bind(
            "Base",
            Trigger::KeyPress(2),
            Action::Feature(FeatureAction::Multi {
                steps: vec![
                    MultiStep::Action(emit("first")),
                    MultiStep::Action(open_folder("Tools")),
                ],
            }),
        );
        f.bind(
            "Base",
            Trigger::KeyPress(3),
            Action::SwitchLayer("Base / Tools / Deep / Page 1".into()),
        );
        f.bind("Base / Page 2", Trigger::KeyPress(1), emit("two"));
        f.layers
            .set_return(
                "Base / Page 2",
                &Trigger::KeyPress(1),
                Some(PageReturn {
                    layer: "Base / Tools / Page 1".into(),
                    seconds: 5,
                }),
            )
            .unwrap();
        f.bind("Base / Tools / Page 1", Trigger::KeyPress(1), emit("a"));
        f.bind("Base / Tools / Page 2", Trigger::KeyPress(1), emit("b"));
        f.bind("Base / Tools / Page 2", Trigger::KeyHold(2), emit("c"));
        f.bind(
            "Base / Tools / Deep / Page 1",
            Trigger::KeyPress(1),
            emit("d"),
        );
        f.bind("Studio", Trigger::KeyPress(1), emit("e"));
        f.bind("Studio / Scenes / Page 1", Trigger::KeyPress(1), emit("f"));
        // A touch control of the Studio profile's touch page.
        f.bind("Studio", Trigger::ZoneTap(1), emit("touch"));
        f.select("Base");
        f.persist();
        f
    }

    fn select(&mut self, key: &str) {
        assert!(self.layers.select(key), "{key} must exist");
    }

    fn page(&mut self) -> String {
        let key = self.organization.create_page(&mut self.layers).unwrap();
        self.sync_touch();
        key
    }

    fn folder(&mut self, name: &str) -> String {
        let key = self
            .organization
            .create_folder(&mut self.layers, name)
            .unwrap();
        self.sync_touch();
        key
    }

    fn bind(&mut self, layer: &str, trigger: Trigger, action: Action) {
        self.layers.bind(layer, trigger, action).unwrap();
    }

    fn sync_touch(&mut self) {
        self.layers
            .sync_touchscreen_profiles(&self.organization)
            .unwrap();
    }

    fn persist(&mut self) {
        self.sync_touch();
        self.layers.persist().unwrap();
        self.organization.persist().unwrap();
    }

    fn files(&self) -> Vec<(String, Vec<u8>)> {
        let mut files: Vec<_> = fs::read_dir(&self.root)
            .unwrap()
            .map(|entry| entry.unwrap())
            .filter(|entry| entry.path().is_file())
            .map(|entry| {
                (
                    entry.file_name().to_string_lossy().into_owned(),
                    fs::read(entry.path()).unwrap(),
                )
            })
            .collect();
        files.sort();
        files
    }

    /// Everything an operation could change, in memory and on disk.
    fn state(&self) -> (String, String, String, Vec<(String, Vec<u8>)>) {
        let layers: Vec<_> = self.layers.configurations().collect();
        (
            format!("{:?}", self.organization),
            format!("{layers:?}"),
            self.layers.active().to_owned(),
            self.files(),
        )
    }

    fn keys(&self) -> Vec<String> {
        self.layers.layers().keys().cloned().collect()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn emit(name: &str) -> Action {
    Action::Emit(name.into())
}

fn open_folder(name: &str) -> Action {
    Action::Feature(FeatureAction::Navigation(NavigationAction::OpenFolder(
        name.into(),
    )))
}

fn failed<T: std::fmt::Debug>(result: io::Result<T>) -> (io::ErrorKind, String) {
    let error = result.unwrap_err();
    (error.kind(), error.to_string())
}

fn invalid(message: &str) -> (io::ErrorKind, String) {
    (io::ErrorKind::InvalidInput, message.into())
}

fn not_found(message: &str) -> (io::ErrorKind, String) {
    (io::ErrorKind::NotFound, message.into())
}

/// Runs the active-page operation with `target` selected in one store and the by-key one with
/// `elsewhere` selected in another. The by-key one must leave the selection on `elsewhere`; with
/// the same page selected afterwards, both leave the same bytes.
fn assert_parity<A: std::fmt::Debug + PartialEq>(
    target: &str,
    elsewhere: &str,
    active_page: impl FnOnce(&mut Organization, &mut LayerStore) -> io::Result<A>,
    by_key: impl FnOnce(&mut Organization, &mut LayerStore) -> io::Result<A>,
) {
    let mut old = Fixture::populated();
    let mut new = Fixture::populated();
    old.select(target);
    new.select(elsewhere);

    let expected = active_page(&mut old.organization, &mut old.layers).unwrap();
    let got = by_key(&mut new.organization, &mut new.layers).unwrap();

    assert_eq!(got, expected);
    assert_eq!(new.layers.active(), elsewhere, "the selection must stay");
    let selected = old.layers.active().to_owned();
    new.select(&selected);
    old.persist();
    new.persist();
    assert_eq!(new.files(), old.files());
}

#[test]
fn creating_beside_a_page_leaves_the_files_that_creating_a_page_on_it_does() {
    for target in ["Base", "Base / Tools / Page 1", "Studio / Scenes / Page 1"] {
        assert_parity(
            target,
            "Base / Page 2",
            |o, l| o.create_page(l),
            |o, l| o.create_page_beside(l, target, None),
        );
    }
}

#[test]
fn creating_a_named_page_beside_a_page_matches_creating_a_named_page() {
    assert_parity(
        "Base / Tools / Page 2",
        "Studio",
        |o, l| o.create_named_page(l, "  Mixer "),
        |o, l| o.create_page_beside(l, "Base / Tools / Page 2", Some("  Mixer ")),
    );
}

#[test]
fn creating_in_a_profile_adds_a_top_level_page_after_the_last_one() {
    assert_parity(
        "Studio",
        "Base / Tools / Deep / Page 1",
        |o, l| o.create_page(l),
        |o, l| o.create_page_in_profile(l, "Studio", None),
    );
    assert_parity(
        "Base",
        "Studio",
        |o, l| o.create_named_page(l, "Late"),
        |o, l| o.create_page_in_profile(l, "Base", Some("Late")),
    );
}

#[test]
fn a_page_created_in_a_profile_keeps_the_gaps_of_removed_slots() {
    let mut f = Fixture::populated();
    f.organization
        .create_page_in_profile(&mut f.layers, "Base", None)
        .unwrap(); // Page 3
    f.organization
        .remove_page_at(&mut f.layers, "Base / Page 2")
        .unwrap();

    let key = f
        .organization
        .create_page_in_profile(&mut f.layers, "Base", None)
        .unwrap();

    assert_eq!(key, "Base / Page 4");
}

#[test]
fn creating_a_folder_on_a_page_matches_creating_it_from_that_page() {
    for target in ["Base / Page 2", "Base / Tools / Page 1", "Studio"] {
        assert_parity(
            target,
            "Base",
            |o, l| o.create_folder(l, "New"),
            |o, l| o.create_folder_on(l, target, "New"),
        );
    }
}

#[test]
fn renaming_a_page_by_key_matches_renaming_the_active_page() {
    for target in ["Base", "Base / Tools / Deep / Page 1", "Studio / Page 2"] {
        assert_parity(
            target,
            "Base / Page 2",
            |o, l| o.rename_page(l, " Everyday "),
            |o, l| o.rename_page_at(l, target, " Everyday "),
        );
    }
}

#[test]
fn renaming_a_folder_on_a_page_matches_renaming_it_from_that_page() {
    assert_parity(
        "Base",
        "Studio",
        |o, l| o.rename_folder(l, "Tools", "Kit"),
        |o, l| o.rename_folder_on(l, "Base", "Tools", "Kit"),
    );
}

#[test]
fn the_folders_of_a_page_are_listed_without_selecting_it() {
    let mut f = Fixture::populated();
    f.select("Studio");

    assert_eq!(
        (
            f.organization.folders_on(&f.layers, "Base"),
            f.organization.folders_on(&f.layers, "Base / Page 2"),
            f.organization.folders_on(&f.layers, "Unknown"),
        ),
        (vec!["Other".to_owned(), "Tools".to_owned()], vec![], vec![])
    );
}

#[test]
fn removing_a_page_by_key_matches_removing_the_active_page() {
    for target in [
        "Base / Page 2",
        "Base / Tools / Page 2",
        "Base / Tools / Deep / Page 1",
        "Studio / Page 2",
    ] {
        let mut old = Fixture::populated();
        let mut new = Fixture::populated();
        old.select(target);
        new.select("Studio");

        old.organization.remove_page(&mut old.layers).unwrap();
        new.organization
            .remove_page_at(&mut new.layers, target)
            .unwrap();

        assert_eq!(new.layers.active(), "Studio", "{target}");
        let selected = old.layers.active().to_owned();
        new.select(&selected);
        old.persist();
        new.persist();
        assert_eq!(new.files(), old.files(), "{target}");
    }
}

#[test]
fn removing_the_page_that_holds_the_selection_picks_what_removing_it_would_pick() {
    // The selection is the target itself, or a page under it.
    for (target, active) in [
        ("Base / Page 2", "Base / Page 2"),
        ("Base / Tools / Page 2", "Base / Tools / Deep / Page 1"),
        ("Studio / Page 2", "Studio / Page 2"),
    ] {
        let mut old = Fixture::populated();
        let mut new = Fixture::populated();
        old.select(target);
        new.select(active);

        old.organization.remove_page(&mut old.layers).unwrap();
        new.organization
            .remove_page_at(&mut new.layers, target)
            .unwrap();

        assert_eq!(new.layers.active(), old.layers.active(), "{target}");
        old.persist();
        new.persist();
        assert_eq!(new.files(), old.files(), "{target}");
    }
}

#[test]
fn removing_a_folder_on_a_page_matches_removing_it_from_that_page() {
    let mut old = Fixture::populated();
    let mut new = Fixture::populated();
    old.select("Base");
    new.select("Studio");

    old.organization
        .remove_folder(&mut old.layers, "Tools")
        .unwrap();
    new.organization
        .remove_folder_on(&mut new.layers, "Base", "Tools")
        .unwrap();

    assert_eq!(new.layers.active(), "Studio");
    new.select("Base");
    old.persist();
    new.persist();
    assert_eq!(new.files(), old.files());
}

#[test]
fn removing_the_folder_that_holds_the_selection_goes_back_to_its_page() {
    let mut f = Fixture::populated();
    f.select("Base / Tools / Deep / Page 1");

    f.organization
        .remove_folder_on(&mut f.layers, "Base", "Tools")
        .unwrap();

    assert_eq!(f.layers.active(), "Base");
}

#[test]
fn base_is_protected_from_removal_by_key() {
    let mut f = Fixture::populated();
    f.select("Studio");
    let before = f.state();

    assert_eq!(
        [
            failed(f.organization.remove_page_at(&mut f.layers, "Base")),
            failed(f.organization.page_removal(&f.layers, "Base")),
            failed(f.organization.remove_profile(&mut f.layers, "Base")),
            failed(f.organization.profile_removal(&f.layers, "Base")),
        ],
        [
            invalid("Base page is protected"),
            invalid("Base page is protected"),
            invalid("Base profile is protected"),
            invalid("Base profile is protected"),
        ]
    );
    assert_eq!(f.state(), before);
}

#[test]
fn a_page_that_is_not_there_is_refused_and_changes_nothing() {
    let mut f = Fixture::populated();
    let touch_page = f.layers.touchscreen_pages("Studio").remove(0);
    let before = f.state();

    for key in ["Nope", "", touch_page.as_str()] {
        let results = [
            failed(f.organization.create_page_beside(&mut f.layers, key, None)),
            failed(f.organization.rename_page_at(&f.layers, key, "Name")),
            failed(f.organization.remove_page_at(&mut f.layers, key)),
            failed(f.organization.page_removal(&f.layers, key)),
        ];
        assert_eq!(results, std::array::from_fn(|_| not_found(GONE)), "{key}");

        let owned = [
            failed(f.organization.create_folder_on(&mut f.layers, key, "New")),
            failed(
                f.organization
                    .rename_folder_on(&mut f.layers, key, "Tools", "Kit"),
            ),
            failed(f.organization.remove_folder_on(&mut f.layers, key, "Tools")),
            failed(f.organization.folder_removal(&f.layers, key, "Tools")),
        ];
        assert_eq!(
            owned,
            std::array::from_fn(|_| not_found(OWNER_GONE)),
            "{key}"
        );
    }
    assert_eq!(f.state(), before);
}

#[test]
fn refusals_say_what_the_active_page_functions_say_and_change_nothing() {
    let mut f = Fixture::populated();
    f.select("Studio");
    let before = f.state();
    let long = "a".repeat(65);
    let page = "Base / Page 2";

    for name in ["", "  ", "Mix\n", long.as_str()] {
        assert_eq!(
            [
                failed(
                    f.organization
                        .create_page_beside(&mut f.layers, page, Some(name))
                ),
                failed(
                    f.organization
                        .create_page_in_profile(&mut f.layers, "Base", Some(name))
                ),
            ],
            [invalid(BAD_PAGE_NAME), invalid(BAD_PAGE_NAME)],
            "{name:?}"
        );
        assert_eq!(
            failed(f.organization.rename_page_at(&f.layers, page, name)),
            invalid(BAD_PAGE_NAME),
            "{name:?}"
        );
    }
    for name in ["", "..", "a/b", " a", long.as_str()] {
        assert_eq!(
            [
                failed(f.organization.create_folder_on(&mut f.layers, page, name)),
                failed(
                    f.organization
                        .rename_folder_on(&mut f.layers, "Base", "Tools", name)
                ),
                failed(f.organization.remove_folder_on(&mut f.layers, "Base", name)),
                failed(f.organization.folder_removal(&f.layers, "Base", name)),
            ],
            std::array::from_fn(|_| invalid(BAD_FOLDER_NAME)),
            "{name:?}"
        );
    }
    assert_eq!(
        [
            failed(
                f.organization
                    .create_folder_on(&mut f.layers, "Base", "Tools")
            ),
            failed(
                f.organization
                    .rename_folder_on(&mut f.layers, "Base", "Tools", "Other")
            ),
        ],
        [
            invalid("folder already exists"),
            invalid("folder already exists")
        ]
    );
    // "Deep" hangs from another page than Base.
    assert_eq!(
        [
            failed(
                f.organization
                    .rename_folder_on(&mut f.layers, "Base", "Deep", "Kit")
            ),
            failed(
                f.organization
                    .remove_folder_on(&mut f.layers, "Base", "Deep")
            ),
            failed(f.organization.folder_removal(&f.layers, "Base", "Deep")),
        ],
        std::array::from_fn(|_| invalid("unknown local folder"))
    );
    assert_eq!(
        [
            failed(
                f.organization
                    .create_page_in_profile(&mut f.layers, "Nope", None)
            ),
            failed(f.organization.profile_removal(&f.layers, "Nope")),
        ],
        [invalid("unknown profile"), invalid("unknown profile")]
    );
    assert_eq!(f.state(), before);
}

#[test]
fn the_layer_limit_refuses_every_creation_by_key_without_changes() {
    let mut f = Fixture::populated();
    for number in f.keys().len()..64 {
        f.layers.create(&format!("Legacy {number}")).unwrap();
    }
    f.organization.sync(&f.layers);
    f.persist();
    f.select("Studio");
    let before = f.state();

    assert_eq!(
        [
            failed(
                f.organization
                    .create_page_beside(&mut f.layers, "Base / Page 2", None)
            ),
            failed(
                f.organization
                    .create_page_in_profile(&mut f.layers, "Base", Some("x"))
            ),
            failed(
                f.organization
                    .create_folder_on(&mut f.layers, "Base", "Full")
            ),
        ],
        std::array::from_fn(|_| invalid(FULL))
    );
    assert_eq!(f.state(), before);
}

#[test]
fn a_layer_added_outside_the_organization_is_addressed_as_its_own_root() {
    let mut old = Fixture::populated();
    let mut new = Fixture::populated();
    old.layers.create("Loose").unwrap();
    new.layers.create("Loose").unwrap();
    old.select("Loose");

    let expected = old.organization.create_page(&mut old.layers).unwrap();
    let got = new
        .organization
        .create_page_beside(&mut new.layers, "Loose", None)
        .unwrap();

    assert_eq!(got, expected);
    assert_eq!(new.layers.active(), "Base");
}

fn removed(key: &str, name: &str) -> RemovedPage {
    RemovedPage {
        key: key.into(),
        name: name.into(),
    }
}

#[test]
fn a_page_removal_plan_lists_the_page_its_folders_and_their_bindings() {
    let mut f = Fixture::populated();
    f.organization
        .rename_page_at(&f.layers, "Base / Tools / Page 2", "Second")
        .unwrap();
    // The removed page and the one with the deepest folder: nested folders go with it.
    let plan = f
        .organization
        .page_removal(&f.layers, "Base / Tools / Page 2")
        .unwrap();

    assert_eq!(
        plan,
        RemovalPlan {
            name: "Second".into(),
            pages: vec![
                removed("Base / Tools / Page 2", "Second"),
                removed("Base / Tools / Deep / Page 1", "Page 1"),
            ],
            folders: vec!["Deep".into()],
            bindings: 3,
            touch_pages: 0,
            touch_bindings: 0,
            // Base key 3 switches to the deep page.
            links: 1,
        }
    );
}

#[test]
fn removing_the_only_page_of_a_folder_takes_the_folder_with_it() {
    let f = Fixture::populated();

    let plan = f
        .organization
        .page_removal(&f.layers, "Base / Tools / Deep / Page 1")
        .unwrap();

    assert_eq!(
        (plan.name.as_str(), plan.folders),
        ("Page 1", vec!["Deep".to_owned()])
    );
}

#[test]
fn a_folder_removal_plan_lists_everything_below_the_folder_and_the_links_to_it() {
    let f = Fixture::populated();

    let plan = f
        .organization
        .folder_removal(&f.layers, "Base", "Tools")
        .unwrap();

    assert_eq!(
        plan,
        RemovalPlan {
            name: "Tools".into(),
            pages: vec![
                removed("Base / Tools / Page 1", "Page 1"),
                removed("Base / Tools / Page 2", "Page 2"),
                removed("Base / Tools / Deep / Page 1", "Page 1"),
            ],
            folders: vec!["Tools".into(), "Deep".into()],
            bindings: 4,
            touch_pages: 0,
            touch_bindings: 0,
            // Base keys 1 and 2 open the folder, key 3 switches into it, and Page 2 returns
            // to it.
            links: 4,
        }
    );
}

#[test]
fn a_profile_removal_plan_counts_its_pages_folders_and_touch_pages() {
    let f = Fixture::populated();

    let plan = f.organization.profile_removal(&f.layers, "Studio").unwrap();

    assert_eq!(
        plan,
        RemovalPlan {
            name: "Studio".into(),
            pages: vec![
                removed("Studio", "Page 1"),
                removed("Studio / Scenes / Page 1", "Page 1"),
                removed("Studio / Page 2", "Page 2"),
            ],
            folders: vec!["Scenes".into()],
            bindings: 2,
            touch_pages: 1,
            touch_bindings: 1,
            links: 0,
        }
    );
}

#[test]
fn making_a_removal_plan_changes_nothing() {
    let mut f = Fixture::populated();
    f.select("Base / Tools / Page 1");
    let before = f.state();

    f.organization
        .page_removal(&f.layers, "Base / Page 2")
        .unwrap();
    f.organization
        .folder_removal(&f.layers, "Base", "Tools")
        .unwrap();
    f.organization.profile_removal(&f.layers, "Studio").unwrap();

    assert_eq!(f.state(), before);
}

#[test]
fn a_removal_takes_exactly_what_its_plan_listed() {
    let keys = Fixture::populated().keys();
    for key in keys.iter().filter(|key| *key != "Base") {
        let mut f = Fixture::populated();
        let plan = f.organization.page_removal(&f.layers, key).unwrap();

        f.organization.remove_page_at(&mut f.layers, key).unwrap();
        f.sync_touch();

        let mut gone: Vec<_> = keys
            .iter()
            .filter(|key| !f.layers.layers().contains_key(*key))
            .cloned()
            .collect();
        gone.sort();
        let mut listed: Vec<_> = plan.pages.into_iter().map(|page| page.key).collect();
        listed.sort();
        assert_eq!(listed, gone, "{key}");
    }
}

#[test]
fn live_information_is_not_counted_as_a_binding_in_a_plan() {
    let mut f = Fixture::populated();
    f.layers
        .set_info(
            "Studio / Page 2",
            &Trigger::KeyPress(4),
            Some(InfoSource::ALL[0]),
        )
        .unwrap();

    let plan = f
        .organization
        .page_removal(&f.layers, "Studio / Page 2")
        .unwrap();

    assert_eq!(plan.bindings, 0);
}
