//! The organization operations addressed by layer key: what the sidebar asks for names a page,
//! folder or profile that is not necessarily the active one. Each has the rules, names and error
//! messages of the active-page function and, through the public API only, leaves the same files.

use gtk::gdk_pixbuf::{Colorspace, Pixbuf};
use sdeck_plus::{
    button_text::ButtonText,
    device_model::{DeviceModel, CLASSIC, NEO, PLUS},
    features::{FeatureAction, MultiStep},
    info::InfoSource,
    layers::{Action, LayerStore, PageReturn, Trigger},
    local_artwork::{ArtworkContents, ArtworkStore, ArtworkTarget},
    organization::{NavigationAction, Organization, RemovalPlan, RemovalTarget, RemovedPage},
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
    model: &'static DeviceModel,
    layers: LayerStore,
    organization: Organization,
}

impl Fixture {
    fn new() -> Self {
        Self::of(&PLUS)
    }

    fn of(model: &'static DeviceModel) -> Self {
        let mut f = Self::without_touch_pages(model);
        f.initialize_touch_pages();
        f
    }

    /// A store from before touch pages: every control is on its keypad page.
    fn without_touch_pages(model: &'static DeviceModel) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!(
            "sdeck-organization-by-key-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        let layers = LayerStore::open_at_model(&root, model).unwrap();
        let organization = Organization::open_at(&root, &layers).unwrap();
        Self {
            root,
            model,
            layers,
            organization,
        }
    }

    fn initialize_touch_pages(&mut self) {
        let mut artwork = self.artwork();
        self.layers
            .initialize_touchscreens(&self.organization, &mut artwork)
            .unwrap();
    }

    fn artwork(&self) -> ArtworkStore {
        ArtworkStore::open_at_for_layer_model(&self.root, None, self.model).unwrap()
    }

    /// A source picture outside the store's own folders.
    fn picture(&self) -> PathBuf {
        let image = Pixbuf::new(Colorspace::Rgb, false, 8, 8, 8).unwrap();
        image.fill(0xc81e_28ff);
        let path = self.root.join("source.png");
        image.savev(&path, "png", &[]).unwrap();
        path
    }

    /// A new top-level page of `profile` with nothing on it.
    fn bare_page(&mut self, profile: &str) -> String {
        let key = self
            .organization
            .create_page_in_profile(&mut self.layers, profile, Some("Bare"))
            .unwrap();
        self.sync_touch();
        key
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
            target: RemovalTarget::Page,
            name: "Second".into(),
            pages: vec![
                removed("Base / Tools / Page 2", "Second"),
                removed("Base / Tools / Deep / Page 1", "Page 1"),
            ],
            folders: vec!["Deep".into()],
            bindings: 3,
            touch_pages: vec![],
            touch_bindings: 0,
            live_info: 0,
            kept_rows: 0,
            emptied_profile: None,
            focus_rule: None,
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
            target: RemovalTarget::Folder,
            name: "Tools".into(),
            pages: vec![
                removed("Base / Tools / Page 1", "Page 1"),
                removed("Base / Tools / Page 2", "Page 2"),
                removed("Base / Tools / Deep / Page 1", "Page 1"),
            ],
            folders: vec!["Tools".into(), "Deep".into()],
            bindings: 4,
            touch_pages: vec![],
            touch_bindings: 0,
            live_info: 0,
            kept_rows: 0,
            emptied_profile: None,
            focus_rule: None,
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
            target: RemovalTarget::Profile,
            name: "Studio".into(),
            pages: vec![
                removed("Studio", "Page 1"),
                removed("Studio / Scenes / Page 1", "Page 1"),
                removed("Studio / Page 2", "Page 2"),
            ],
            folders: vec!["Scenes".into()],
            bindings: 2,
            touch_pages: f.layers.touchscreen_pages("Studio"),
            touch_bindings: 1,
            live_info: 0,
            kept_rows: 0,
            // The profile itself is what was asked to go.
            emptied_profile: None,
            focus_rule: Some("obs".into()),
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

    assert_eq!((plan.bindings, plan.live_info), (0, 1));
}

#[test]
fn removing_a_folder_from_inside_it_returns_to_a_page_that_is_not_base() {
    let mut f = Fixture::populated();
    f.select("Studio / Scenes / Page 1");
    f.organization
        .remove_folder_on(&mut f.layers, "Studio", "Scenes")
        .unwrap();
    assert_eq!(f.layers.active(), "Studio");
}

#[test]
fn a_page_created_in_a_profile_is_top_level_even_when_a_folder_key_sorts_first() {
    let mut f = Fixture::new();
    f.layers.create("Z").unwrap();
    f.organization.sync(&f.layers);
    let inside = f
        .organization
        .create_folder_on(&mut f.layers, "Z", "F")
        .unwrap();
    let top = f
        .organization
        .create_page_in_profile(&mut f.layers, "Z", None)
        .unwrap();
    f.layers.remove("Z").unwrap();
    f.organization.sync(&f.layers);
    assert!(inside < top);
    let made = f
        .organization
        .create_page_in_profile(&mut f.layers, "Z", None)
        .unwrap();
    f.select(&made);
    assert!(f.organization.current(&f.layers).folder.is_empty());
}

#[test]
fn a_profile_plan_lists_the_folders_whose_page_is_already_gone() {
    let mut f = Fixture::populated();
    f.layers.remove("Studio").unwrap();
    let plan = f.organization.profile_removal(&f.layers, "Studio").unwrap();
    assert_eq!(plan.folders, ["Scenes"]);
    assert!(plan
        .pages
        .iter()
        .any(|page| page.key == "Studio / Scenes / Page 1"));
}

fn text(value: &str) -> ButtonText {
    ButtonText {
        text: value.into(),
        ..ButtonText::default()
    }
}

fn contents(pictures: usize, texts: usize) -> ArtworkContents {
    ArtworkContents { pictures, texts }
}

#[test]
fn the_pictures_and_texts_of_what_goes_are_counted() {
    let mut f = Fixture::populated();
    let bare = f.bare_page("Studio");
    let touch = f.layers.touchscreen_pages("Studio").remove(0);
    let picture = f.picture();
    let mut artwork = f.artwork();
    for (layer, target) in [
        (bare.as_str(), ArtworkTarget::Keypad(1)),
        (bare.as_str(), ArtworkTarget::Keypad(2)),
        (touch.as_str(), ArtworkTarget::TouchStripBackground),
        (touch.as_str(), ArtworkTarget::EncoderZone(1)),
        // A page that stays.
        ("Base", ArtworkTarget::Keypad(1)),
    ] {
        artwork.assign_in_layer(layer, target, &picture).unwrap();
    }
    artwork
        .set_button_text_in_layer(&bare, ArtworkTarget::Keypad(3), text("Hi"))
        .unwrap();

    let page = f.organization.page_removal(&f.layers, &bare).unwrap();
    let profile = f.organization.profile_removal(&f.layers, "Studio").unwrap();

    assert_eq!(page.bindings, 0);
    assert_eq!(
        artwork.contents_of(&f.layers, &page.owners()),
        contents(2, 1)
    );
    assert_eq!(
        artwork.contents_of(&f.layers, &profile.owners()),
        contents(4, 1)
    );
}

#[test]
fn the_classic_keypad_background_counts_as_a_picture() {
    let mut f = Fixture::of(&CLASSIC);
    let bare = f.bare_page("Base");
    let picture = f.picture();
    let mut artwork = f.artwork();
    for target in [
        ArtworkTarget::TouchStripBackground,
        ArtworkTarget::Keypad(15),
    ] {
        artwork.assign_in_layer(&bare, target, &picture).unwrap();
    }

    let plan = f.organization.page_removal(&f.layers, &bare).unwrap();

    assert_eq!(
        artwork.contents_of(&f.layers, &plan.owners()),
        contents(2, 0)
    );
}

#[test]
fn the_neo_window_counts_as_live_information_and_a_picture_not_as_an_action() {
    let mut f = Fixture::of(&NEO);
    let bare = f.bare_page("Base");
    f.bind(&bare, Trigger::Window, Action::None);
    f.layers
        .set_info(&bare, &Trigger::Window, Some(InfoSource::Clock))
        .unwrap();
    let picture = f.picture();
    let mut artwork = f.artwork();
    artwork
        .assign_in_layer(&bare, ArtworkTarget::TouchStripBackground, &picture)
        .unwrap();

    let plan = f.organization.page_removal(&f.layers, &bare).unwrap();

    assert_eq!((plan.bindings, plan.live_info), (0, 1));
    assert_eq!(
        artwork.contents_of(&f.layers, &plan.owners()),
        contents(1, 0)
    );
}

#[test]
fn live_information_without_an_action_is_counted_apart_from_the_bindings() {
    let mut f = Fixture::populated();
    let bare = f.bare_page("Base");
    let clock = Some(InfoSource::Clock);
    f.layers
        .set_info(&bare, &Trigger::KeyPress(1), clock)
        .unwrap();
    // Information with an action is part of that binding.
    f.bind(&bare, Trigger::KeyPress(2), emit("x"));
    f.layers
        .set_info(&bare, &Trigger::KeyPress(2), clock)
        .unwrap();
    // "None" does nothing, unless it goes to another page afterwards.
    f.bind(&bare, Trigger::KeyPress(3), Action::None);
    f.bind(&bare, Trigger::KeyPress(4), Action::None);
    f.layers
        .set_return(
            &bare,
            &Trigger::KeyPress(4),
            Some(PageReturn {
                layer: "Base".into(),
                seconds: 3,
            }),
        )
        .unwrap();
    f.layers
        .set_info("Studio", &Trigger::ZoneTap(2), clock)
        .unwrap();

    let page = f.organization.page_removal(&f.layers, &bare).unwrap();
    let profile = f.organization.profile_removal(&f.layers, "Studio").unwrap();

    assert_eq!((page.bindings, page.live_info), (2, 1));
    // The Studio profile's touch page shows one reading.
    assert_eq!((profile.touch_bindings, profile.live_info), (1, 1));
}

#[test]
fn settings_a_newer_build_wrote_are_counted_on_the_pages_that_go() {
    let mut f = Fixture::populated();
    // Make one binding of "Base / Tools / Page 2" a kind this build does not know.
    let path = f.root.join("layers.conf");
    let row = format!(
        "binding\t{}\t",
        "Base / Tools / Page 2"
            .bytes()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    );
    let mut replaced = false;
    let newer: String = fs::read_to_string(&path)
        .unwrap()
        .lines()
        .map(|line| match line.rsplit_once('\t') {
            Some((start, _)) if !replaced && line.starts_with(&row) => {
                replaced = true;
                format!("{start}\tteleport:00\n")
            }
            _ => format!("{line}\n"),
        })
        .collect();
    fs::write(&path, newer).unwrap();
    f.layers = LayerStore::open_at(&f.root).unwrap();

    let folder = f
        .organization
        .folder_removal(&f.layers, "Base", "Tools")
        .unwrap();
    let other = f
        .organization
        .page_removal(&f.layers, "Base / Page 2")
        .unwrap();

    assert_eq!((folder.bindings, folder.kept_rows), (3, 1));
    assert_eq!(other.kept_rows, 0);
}

#[test]
fn deleting_the_only_page_of_a_profile_reports_the_profile_its_rule_and_its_touch_page() {
    let mut f = Fixture::populated();
    f.layers.create("Solo").unwrap();
    f.organization.sync(&f.layers);
    f.sync_touch();
    f.organization
        .set_profile_application("Solo", "mpv")
        .unwrap();

    let only = f.organization.page_removal(&f.layers, "Solo").unwrap();
    let one_of_two = f
        .organization
        .page_removal(&f.layers, "Studio / Page 2")
        .unwrap();

    assert_eq!(
        (only.emptied_profile, only.focus_rule, only.touch_pages),
        (
            Some("Solo".into()),
            Some("mpv".into()),
            f.layers.touchscreen_pages("Solo")
        )
    );
    assert_eq!(
        (
            one_of_two.emptied_profile,
            one_of_two.focus_rule,
            one_of_two.touch_pages
        ),
        (None, None, vec![])
    );
}

#[test]
fn what_the_touch_page_migration_left_behind_is_counted_once() {
    let mut f = Fixture::without_touch_pages(&PLUS);
    f.layers.create("Studio").unwrap();
    f.organization.sync(&f.layers);
    f.bind("Studio", Trigger::ZoneTap(1), emit("touch"));
    f.layers
        .set_info("Studio", &Trigger::ZoneTap(2), Some(InfoSource::Clock))
        .unwrap();
    f.bind(
        "Base",
        Trigger::ZoneTap(1),
        Action::SwitchLayer("Studio".into()),
    );
    let picture = f.picture();
    f.artwork()
        .assign_in_layer("Studio", ArtworkTarget::EncoderZone(3), &picture)
        .unwrap();
    // The touch pages copy these rows; the keypad pages keep their old ones, unused.
    f.initialize_touch_pages();

    let plan = f.organization.profile_removal(&f.layers, "Studio").unwrap();

    assert_eq!(
        (
            plan.bindings,
            plan.touch_bindings,
            plan.live_info,
            plan.links
        ),
        (0, 1, 1, 1)
    );
    assert_eq!(
        f.artwork().contents_of(&f.layers, &plan.owners()),
        contents(1, 0)
    );
}
