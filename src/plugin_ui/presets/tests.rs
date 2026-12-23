//! Plugin presets as the plugin popover asks for them (odd/tasks/plugin-presets.md S7, S8,
//! S13): what each would create or why it cannot, what it binds, and applying it. The session is
//! a test `Host` over real stores in a scratch root that edits copies, keeps them only when the
//! edit succeeds and then saves them like the layer worker (paired layers save, then
//! organization.json), as `FeatureRuntime::change_organization` does. The popover is the merged
//! sidebar's (`studio::manage_plugins`), with its own tests.

use super::super::manage::{self, Outcome, Preset};
use super::*;
use sdeck_plus::device_model::{CLASSIC, PLUS};
use sdeck_plus::layers::{Action, Trigger};
use sdeck_plus::local_artwork::ArtworkStore;
use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn scratch(tag: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "sdeck-plugin-presets-ui-{tag}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

/// A plugin folder with one plugin, "Demo", that declares three presets. Its executable would
/// leave a marker if anything ran it.
struct Plugins(PathBuf);

impl Plugins {
    fn new() -> Self {
        let root = scratch("plugins");
        let dir = root.join("demo");
        std::fs::create_dir_all(&dir).unwrap();
        let manifest = serde_json::json!({
            "id": "demo", "version": "1.0.0", "protocol_version": 1, "name": "Demo",
            "executable": "run",
            "actions": [
                {"id": "mute", "name": "Mute", "controls": ["key", "dial_press", "touch"]},
                {"id": "volume", "name": "Volume", "controls": ["dial_turn"],
                 "settings": [{"type": "integer", "id": "step", "label": "Step",
                               "min": 1, "max": 10, "default": 2}]},
                {"id": "show", "name": "Show", "controls": ["touch"]}
            ],
            "presets": [
                {"id": "streaming", "name": "Streaming", "description": "Mute and volume",
                 "keys": [{"key": 1, "action": "mute"}, {"key": 8, "action": "mute"}],
                 "dials": [{"dial": 1, "turn": {"action": "volume", "settings": {"step": 5}},
                            "press": {"action": "mute"}}],
                 "touch": {"merge": [[1, 2]],
                           "sections": [{"section": 1, "tap": {"action": "show"},
                                         "press": {"action": "mute"}},
                                        {"section": 4, "tap": {"action": "mute"}}]}},
                {"id": "keys", "name": "Keys", "keys": [{"key": 2, "action": "mute"}]},
                {"id": "wide", "name": "Wide", "keys": [{"key": 36, "action": "mute"}],
                 "dials": [{"dial": 6, "press": {"action": "mute"}}],
                 "touch": {"merge": [[5, 6]]}}
            ]
        });
        std::fs::write(dir.join("manifest.json"), manifest.to_string()).unwrap();
        std::fs::write(dir.join("run"), "#!/bin/sh\ntouch ran.marker\n").unwrap();
        std::fs::set_permissions(dir.join("run"), std::fs::Permissions::from_mode(0o755)).unwrap();
        Self(root)
    }

    fn ran(&self) -> bool {
        self.0.join("demo/ran.marker").exists()
    }
}

impl Drop for Plugins {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

type Reports = Rc<RefCell<Vec<(String, bool)>>>;

/// One session's stores at a scratch data root, saved once, with existing content on Base and
/// its touch page.
struct Session {
    root: PathBuf,
    model: Rc<Cell<&'static DeviceModel>>,
    stores: Rc<RefCell<(Organization, LayerStore)>>,
    commits: Rc<Cell<usize>>,
    reports: Reports,
}

const FILES: [&str; 3] = ["layers.conf", "touchscreen.json", "organization.json"];

/// The stores at `root` as a session opens them, touch pages included.
fn open_stores(root: &Path, model: &'static DeviceModel) -> (LayerStore, Organization) {
    let mut layers = LayerStore::open_at_model(root, model).unwrap();
    assert!(
        layers.diagnostics().is_empty(),
        "{:?}",
        layers.diagnostics()
    );
    let organization = Organization::open_at(root, &layers).unwrap();
    let mut artwork =
        ArtworkStore::open_at_for_layer_model(root, Some(layers.active()), model).unwrap();
    layers
        .initialize_touchscreens(&organization, &mut artwork)
        .unwrap();
    (layers, organization)
}

impl Session {
    fn new(model: &'static DeviceModel) -> Self {
        let root = scratch("session");
        let (mut layers, organization) = open_stores(&root, model);
        layers
            .bind("Base", Trigger::KeyPress(1), Action::Emit("kept".into()))
            .unwrap();
        if model.has_touch() {
            layers
                .bind("Base", Trigger::ZoneTap(1), Action::Emit("tap".into()))
                .unwrap();
        }
        layers.persist().unwrap();
        organization.persist().unwrap();
        Self {
            root,
            model: Rc::new(Cell::new(model)),
            stores: Rc::new(RefCell::new((organization, layers))),
            commits: Rc::default(),
            reports: Rc::default(),
        }
    }

    fn host(&self) -> Host {
        let stores = self.stores.clone();
        let commits = self.commits.clone();
        let reports = self.reports.clone();
        Host::new(
            self.model.clone(),
            Rc::new(move |edit: Edit| {
                let (mut organization, mut layers) = stores.borrow().clone();
                edit(&mut organization, &mut layers).map_err(|error| error.to_string())?;
                layers
                    .sync_touchscreen_profiles(&organization)
                    .map_err(|error| error.to_string())?;
                layers
                    .persist()
                    .and_then(|()| organization.persist())
                    .map_err(|error| error.to_string())?;
                *stores.borrow_mut() = (organization, layers);
                commits.set(commits.get() + 1);
                Ok(())
            }),
            Rc::new(move |message: &str, failed| {
                reports.borrow_mut().push((message.to_owned(), failed));
            }),
        )
    }

    fn files(&self) -> Vec<Vec<u8>> {
        FILES
            .iter()
            .map(|name| std::fs::read(self.root.join(name)).unwrap())
            .collect()
    }

    fn keys(&self) -> Vec<String> {
        self.stores.borrow().1.layers().keys().cloned().collect()
    }

    fn last_report(&self) -> Option<(String, bool)> {
        self.reports.borrow().last().cloned()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// A hub over `plugins` that applies presets to `session`, with Demo enabled or not.
fn hub(plugins: &Plugins, session: &Session, enabled: bool) -> PluginHub {
    let hub = PluginHub::default();
    hub.load(plugins.0.clone());
    hub.set_enabled("demo", enabled).unwrap();
    hub.set_preset_host(session.host());
    hub
}

/// Demo's presets by name, as the popover lists them.
fn presets(hub: &PluginHub) -> BTreeMap<String, Preset> {
    manage::presets(hub, "demo")
        .into_iter()
        .map(|preset| (preset.name.clone(), preset))
        .collect()
}

const WIDE_ON_PLUS: &str =
    "Needs controls the Stream Deck + lacks: key 36, dial 6 and touch sections 5-6.";

/// layers.conf rows per layer (hex name), as written.
fn rows_by_layer(text: &[u8]) -> BTreeMap<String, Vec<String>> {
    let mut rows: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for line in String::from_utf8(text.to_vec()).unwrap().lines() {
        let mut fields = line.split('\t');
        if let (Some(kind), Some(layer)) = (fields.next(), fields.next()) {
            if kind != "active" {
                rows.entry(layer.to_owned())
                    .or_default()
                    .push(line.to_owned());
            }
        }
    }
    rows
}

/// touchscreen.json pages by owner, as JSON text.
fn touch_pages(bytes: &[u8]) -> BTreeMap<String, String> {
    let document: serde_json::Value = serde_json::from_slice(bytes).unwrap();
    document["profiles"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|profile| profile["pages"].as_array().unwrap().iter())
        .map(|page| {
            (
                page["owner"].as_str().unwrap().to_owned(),
                serde_json::to_string_pretty(page).unwrap(),
            )
        })
        .collect()
}

fn path(root: &Path, name: &str) -> PathBuf {
    root.join(name)
}

#[test]
fn only_an_enabled_plugin_can_apply_its_presets_and_browsing_applies_nothing() {
    let plugins = Plugins::new();
    let session = Session::new(&PLUS);
    let before = session.files();

    // A disabled plugin still lists its presets, and applying one is refused.
    let disabled = hub(&plugins, &session, false);
    assert_eq!(
        presets(&disabled)
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        ["Keys", "Streaming", "Wide"]
    );
    // A preset this model can never take keeps saying so: enabling would not help.
    assert_eq!(
        presets(&disabled)["Wide"].outcome,
        Outcome::Lacks {
            model: "Stream Deck +".to_owned(),
            reason: WIDE_ON_PLUS.to_owned()
        }
    );
    manage::apply_preset(&disabled, "demo", "keys");
    assert_eq!(
        session.last_report(),
        Some((
            "Enable Demo to apply its presets. Nothing was applied.".to_owned(),
            true
        ))
    );
    assert_eq!(session.files(), before, "a disabled plugin applies nothing");
    assert_eq!(session.commits.get(), 0);

    let enabled = hub(&plugins, &session, true);
    let listed = presets(&enabled);
    assert_eq!(
        listed["Streaming"].description.as_deref(),
        Some("Mute and volume")
    );
    // A hub without a session lists no presets.
    let alone = PluginHub::default();
    alone.load(plugins.0.clone());
    alone.set_enabled("demo", true).unwrap();
    assert!(manage::presets(&alone, "demo").is_empty());
    assert_eq!(session.files(), before, "reading applies nothing");
    assert_eq!(session.commits.get(), 0);
    assert!(!plugins.ran());
}

#[test]
fn a_preset_using_controls_the_model_lacks_cannot_be_applied_and_says_which() {
    let plugins = Plugins::new();
    for (model, unavailable, message, available) in [
        (&PLUS, "Wide", WIDE_ON_PLUS, ["Streaming", "Keys"]),
        (
            &CLASSIC,
            "Streaming",
            "Needs controls the Stream Deck Classic lacks: dial 1 and a touch strip.",
            ["Keys", "Keys"],
        ),
    ] {
        let session = Session::new(model);
        let hub = hub(&plugins, &session, true);
        let listed = presets(&hub);
        assert_eq!(
            listed[unavailable].outcome,
            Outcome::Lacks {
                model: model.name.to_owned(),
                reason: message.to_owned()
            },
            "{unavailable} on {}",
            model.name
        );
        for name in available {
            assert!(
                matches!(listed[name].outcome, Outcome::Creates(_)),
                "{name} on {}",
                model.name
            );
        }
        assert_eq!(session.commits.get(), 0);
    }
}

#[test]
fn a_presets_page_says_what_apply_would_create_and_binds_and_changes_nothing() {
    let plugins = Plugins::new();
    let session = Session::new(&PLUS);
    let hub = hub(&plugins, &session, true);
    let before = session.files();
    let listed = presets(&hub);
    for (name, expected) in [
        (
            "Streaming",
            "Apply creates a new keypad page \u{201c}Streaming\u{201d} and a new touch page in profile \u{201c}Base\u{201d}. No existing page is changed.",
        ),
        (
            "Keys",
            "Apply creates a new keypad page \u{201c}Keys\u{201d} in profile \u{201c}Base\u{201d}. No existing page is changed.",
        ),
    ] {
        assert_eq!(listed[name].outcome, Outcome::Creates(expected.to_owned()));
    }
    assert_eq!(
        listed["Streaming"].binds,
        [
            "Touch sections 1-2 become one section",
            "Key 1: Mute",
            "Key 8: Mute",
            "Dial 1 turn: Volume",
            "Dial 1 press: Mute",
            "Touch sections 1-2 tap: Show",
            "Touch sections 1-2 press: Mute",
            "Touch section 4 tap: Mute",
        ]
    );
    assert_eq!(session.files(), before, "looking changes nothing");
    assert_eq!(session.commits.get(), 0);
    assert!(session.reports.borrow().is_empty());
    assert!(!plugins.ran());
}

#[test]
fn the_report_names_the_new_page_with_its_number_when_the_profile_has_a_namesake() {
    let plugins = Plugins::new();
    let session = Session::new(&PLUS);
    {
        // In another folder, so the new page takes the preset's name unchanged.
        let (organization, layers) = &mut *session.stores.borrow_mut();
        let inside = organization
            .create_folder_on(layers, "Base", "Tools")
            .unwrap();
        organization
            .rename_page_at(layers, &inside, "Streaming")
            .unwrap();
        assert!(layers.select("Base"));
    }
    let hub = hub(&plugins, &session, true);

    manage::apply_preset(&hub, "demo", "streaming");

    assert_eq!(
        session.last_report(),
        Some((
            "Preset \u{201c}Streaming\u{201d} applied: new page \u{201c}Streaming (2)\u{201d} and a new touch page.".to_owned(),
            false
        ))
    );
}

#[test]
fn applying_creates_the_new_pages_and_leaves_the_existing_ones_alone() {
    let plugins = Plugins::new();
    let session = Session::new(&PLUS);
    let hub = hub(&plugins, &session, true);
    let before = session.files();
    let keys_before = session.keys();

    manage::apply_preset(&hub, "demo", "streaming");

    assert_eq!(session.commits.get(), 1);
    assert_eq!(
        session.last_report(),
        Some((
            "Preset \u{201c}Streaming\u{201d} applied: new page \u{201c}Streaming\u{201d} and a new touch page.".to_owned(),
            false
        ))
    );
    let after = session.files();
    // Exactly one new keypad page, named after the preset, selected, in the profile.
    let mut new_keys = session.keys();
    new_keys.retain(|key| !keys_before.contains(key));
    assert_eq!(new_keys.len(), 1);
    let page = new_keys[0].clone();
    let (reopened, organization) = open_stores(&session.root, &PLUS);
    assert_eq!(reopened.active(), page);
    let view = organization.current(&reopened);
    assert_eq!(
        (view.profile.as_str(), view.page_name.as_str()),
        ("Base", "Streaming")
    );
    let owner = reopened
        .touchscreen_owner(&page)
        .expect("a touch page")
        .to_owned();
    let binding = |owner: &str, trigger| match reopened.binding(owner, &trigger) {
        Some(Action::Feature(sdeck_plus::features::FeatureAction::Plugin(binding))) => {
            Some(binding.action_id)
        }
        _ => None,
    };
    assert_eq!(
        binding(&page, Trigger::KeyPress(1)).as_deref(),
        Some("mute")
    );
    assert_eq!(
        binding(&page, Trigger::KeyPress(8)).as_deref(),
        Some("mute")
    );
    assert_eq!(
        binding(&owner, Trigger::EncoderClockwise(1)).as_deref(),
        Some("volume")
    );
    assert_eq!(
        binding(&owner, Trigger::EncoderCounterClockwise(1)).as_deref(),
        Some("volume")
    );
    assert_eq!(
        binding(&owner, Trigger::EncoderPress(1)).as_deref(),
        Some("mute")
    );
    assert_eq!(
        binding(&owner, Trigger::ZoneTap(1)).as_deref(),
        Some("show")
    );
    assert_eq!(
        binding(&owner, Trigger::ZonePress(1)).as_deref(),
        Some("mute")
    );
    assert_eq!(
        binding(&owner, Trigger::ZoneTap(4)).as_deref(),
        Some("mute")
    );
    assert_eq!(reopened.merged_sections(&owner).len(), 1);
    // Existing pages are byte-for-byte what they were.
    let (rows_before, rows_after) = (rows_by_layer(&before[0]), rows_by_layer(&after[0]));
    for (layer, rows) in &rows_before {
        assert_eq!(&rows_after[layer], rows, "layer {layer}");
    }
    assert_eq!(rows_after.len(), rows_before.len() + 1);
    let (pages_before, pages_after) = (touch_pages(&before[1]), touch_pages(&after[1]));
    for (page, json) in &pages_before {
        assert_eq!(&pages_after[page], json, "touch page {page}");
    }
    assert_eq!(pages_after.len(), pages_before.len() + 1);
    assert!(pages_after.contains_key(&owner));

    // A second Apply picks a free name, as its page says.
    assert!(matches!(
        &presets(&hub)["Streaming"].outcome,
        Outcome::Creates(sentence) if sentence.contains("\u{201c}Streaming 2\u{201d}")
    ));
    manage::apply_preset(&hub, "demo", "streaming");
    assert_eq!(
        session
            .stores
            .borrow()
            .0
            .current(&session.stores.borrow().1)
            .page_name,
        "Streaming 2"
    );
    assert!(!plugins.ran());
}

/// The preset page was read a while ago: applying it checks the plugin, the preset and every
/// binding against what is installed now.
#[test]
fn the_plugin_is_checked_again_when_the_preset_is_applied() {
    let plugins = Plugins::new();
    let session = Session::new(&PLUS);
    let hub = hub(&plugins, &session, true);
    let before = session.files();
    let manifest = plugins.0.join("demo/manifest.json");
    let original = std::fs::read_to_string(&manifest).unwrap();
    assert!(matches!(
        presets(&hub)["Streaming"].outcome,
        Outcome::Creates(_)
    ));
    let refused = |expected: &str| {
        manage::apply_preset(&hub, "demo", "streaming");
        assert_eq!(
            session.last_report(),
            Some((expected.to_owned(), true)),
            "{expected}"
        );
        assert_eq!(session.files(), before);
        assert_eq!(session.commits.get(), 0);
    };

    // Turned off meanwhile.
    hub.set_enabled("demo", false).unwrap();
    refused("Enable Demo to apply its presets. Nothing was applied.");
    hub.set_enabled("demo", true).unwrap();

    // The preset is gone after an update.
    let mut changed: serde_json::Value = serde_json::from_str(&original).unwrap();
    changed["presets"]
        .as_array_mut()
        .unwrap()
        .retain(|preset| preset["id"] != "streaming");
    std::fs::write(&manifest, changed.to_string()).unwrap();
    hub.rescan();
    hub.set_enabled("demo", true).unwrap();
    refused("Demo no longer offers this preset. Nothing was applied.");

    // The plugin itself is gone.
    std::fs::remove_dir_all(plugins.0.join("demo")).unwrap();
    hub.rescan();
    refused("Plugin \u{201c}demo\u{201d} is not installed. Nothing was applied.");
}

#[test]
fn a_failure_while_applying_or_saving_leaves_both_stores_unchanged() {
    let plugins = Plugins::new();
    // Building fails: the profile already has its 64 touch pages.
    let session = Session::new(&PLUS);
    {
        let (organization, layers) = &mut *session.stores.borrow_mut();
        while layers.create_touchscreen_page("Base").is_ok() {}
        layers.persist().unwrap();
        organization.persist().unwrap();
    }
    let first = hub(&plugins, &session, true);
    let before = session.files();
    let keys = session.keys();
    manage::apply_preset(&first, "demo", "streaming");
    assert_eq!(
        session.last_report(),
        Some((
            "Could not apply preset \u{201c}Streaming\u{201d}: touchscreen page limit reached"
                .to_owned(),
            true
        ))
    );
    assert_eq!(session.files(), before);
    assert_eq!(session.keys(), keys);
    assert_eq!(session.commits.get(), 0);

    // Saving fails: nothing of the preset reaches either file.
    let session = Session::new(&PLUS);
    let second = hub(&plugins, &session, true);
    let before = session.files();
    std::fs::create_dir(path(&session.root, "touchscreen.json.tmp")).unwrap();
    manage::apply_preset(&second, "demo", "streaming");
    let (message, failed) = session.last_report().expect("a report");
    assert!(failed);
    assert!(
        message.starts_with("Could not apply preset \u{201c}Streaming\u{201d}: "),
        "{message}"
    );
    assert_eq!(session.files(), before);
    assert_eq!(session.commits.get(), 0);
    std::fs::remove_dir(path(&session.root, "touchscreen.json.tmp")).unwrap();
}

#[test]
fn applying_a_preset_the_model_lacks_changes_nothing() {
    for (model, preset) in [(&PLUS, "wide"), (&CLASSIC, "streaming")] {
        let plugins = Plugins::new();
        let session = Session::new(model);
        let hub = hub(&plugins, &session, true);
        let before = session.files();
        manage::apply_preset(&hub, "demo", preset);
        assert!(session.last_report().unwrap().1, "reported as a failure");
        assert_eq!(session.files(), before);
        assert_eq!(session.commits.get(), 0);
    }
}
