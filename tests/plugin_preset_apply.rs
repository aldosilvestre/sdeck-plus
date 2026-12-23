//! Applying a plugin preset to the stores (odd/tasks/plugin-presets.md S7, S13), through the
//! public library API: a new keypad page named after the preset and, for dial or touch content,
//! a new touch page with its merges; existing pages never change; a preset that does not fit the
//! model, an error while building and a failed save leave everything as it was.

use sdeck_plus::{
    device_model::{DeviceModel, CLASSIC, NEO, PLUS, PLUS_XL},
    features::FeatureAction,
    layers::{Action, LayerStore, SectionSpan, Trigger},
    local_artwork::ArtworkStore,
    organization::{
        describe_missing_controls, missing_preset_controls, preset_needs_touch_page,
        MissingControl, Organization, PresetPlan,
    },
    plugins::{PluginBinding, PluginManifest, PluginPreset, Settings},
};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

static NEXT: AtomicUsize = AtomicUsize::new(0);

struct Fixture(PathBuf);
impl Fixture {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "sdeck-preset-apply-{}-{name}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn read(&self, name: &str) -> Vec<u8> {
        fs::read(self.0.join(name)).unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Stores of `model` at `root` with initialized touch pages, as a session opens them.
fn stores(root: &Path, model: &'static DeviceModel) -> (LayerStore, Organization) {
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

/// The worker's save: the paired layers.conf + touchscreen.json save, then organization.json.
fn save(layers: &LayerStore, organization: &Organization) -> std::io::Result<()> {
    layers.persist()?;
    organization.persist()
}

/// Existing content on Base and its touch page that a preset must never touch.
fn seed(layers: &mut LayerStore, organization: &mut Organization) {
    let base = layers.active().to_owned();
    layers
        .bind(&base, Trigger::KeyPress(1), Action::Emit("kept".into()))
        .unwrap();
    if layers.model().has_touch() {
        layers
            .bind(&base, Trigger::ZoneTap(1), Action::Emit("tap".into()))
            .unwrap();
        layers
            .bind(&base, Trigger::EncoderPress(1), Action::Emit("dial".into()))
            .unwrap();
    }
    organization.sync(layers);
}

fn manifest(presets: Value) -> PluginManifest {
    let manifest = json!({
        "id": "demo", "version": "1.0.0", "protocol_version": 1, "name": "Demo",
        "executable": "run",
        "actions": [
            {"id": "mute", "name": "Mute", "controls": ["key", "dial_press", "touch"]},
            {"id": "volume", "name": "Volume", "controls": ["dial_turn"],
             "settings": [{"type": "integer", "id": "step", "label": "Step",
                           "min": 1, "max": 10, "default": 2}]},
            {"id": "show", "name": "Show", "controls": ["touch"],
             "settings": [{"type": "text", "id": "label", "label": "Label", "required": true}]}
        ],
        "presets": presets
    });
    PluginManifest::parse(manifest.to_string().as_bytes()).expect("valid manifest")
}

fn presets() -> PluginManifest {
    manifest(json!([
        {"id": "streaming", "name": "Streaming", "description": "Mute and volume",
         "keys": [{"key": 1, "action": "mute"}, {"key": 8, "action": "mute"}],
         "dials": [{"dial": 1, "turn": {"action": "volume", "settings": {"step": 5}},
                    "press": {"action": "mute"}}],
         "touch": {"merge": [[1, 2]],
                   "sections": [{"section": 1, "tap": {"action": "show", "settings": {"label": "Live"}},
                                 "press": {"action": "mute"}},
                                {"section": 4, "tap": {"action": "mute"}}]}},
        {"id": "keys", "name": "Keys", "keys": [{"key": 1, "action": "mute"}]},
        {"id": "wide", "name": "Wide", "keys": [{"key": 36, "action": "mute"}],
         "dials": [{"dial": 6, "press": {"action": "mute"}}],
         "touch": {"merge": [[5, 6]]}}
    ]))
}

fn preset(manifest: &PluginManifest, id: &str) -> PluginPreset {
    manifest.preset(id).expect("declared preset").clone()
}

fn plugin(action: &str, settings: Value) -> Option<Action> {
    let settings: Settings = serde_json::from_value(settings).unwrap();
    Some(Action::Feature(FeatureAction::Plugin(PluginBinding::new(
        "demo", action, settings,
    ))))
}

/// layers.conf rows per layer name (hex), as written.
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

/// touchscreen.json pages by owner, each as the exact JSON text the file holds for it.
fn touch_pages(bytes: &[u8]) -> BTreeMap<String, String> {
    let document: Value = serde_json::from_slice(bytes).unwrap();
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

fn hex(text: &str) -> String {
    text.bytes().map(|byte| format!("{byte:02x}")).collect()
}

#[test]
fn applying_creates_a_new_keypad_and_touch_page_with_the_bindings_and_merges() {
    let fixture = Fixture::new("apply");
    let (mut layers, mut organization) = stores(&fixture.0, &PLUS);
    seed(&mut layers, &mut organization);
    let keypad_before: Vec<String> = layers.layers().keys().cloned().collect();
    let touch_before = layers.touchscreen_pages("Base");
    let base_before = layers.layers()["Base"].bindings.clone();
    let first_touch = touch_before[0].clone();
    let touch_bindings_before = [Trigger::ZoneTap(1), Trigger::EncoderPress(1)]
        .map(|trigger| layers.binding(&first_touch, &trigger));
    let manifest = presets();
    let streaming = preset(&manifest, "streaming");

    let plan = organization
        .plan_plugin_preset(&layers, &streaming)
        .unwrap();
    assert_eq!(
        plan,
        PresetPlan {
            profile: "Base".into(),
            page_name: "Streaming".into(),
            touch_page: true,
        }
    );
    let applied = organization
        .apply_plugin_preset(&mut layers, "demo", &streaming)
        .unwrap();

    assert_eq!(applied.page_name, "Streaming");
    let owner = applied.touch_page.clone().expect("a new touch page");
    // Exactly one new keypad page and one new touch page, both selected, in the profile.
    let mut keypad_after: Vec<String> = layers.layers().keys().cloned().collect();
    keypad_after.retain(|key| !keypad_before.contains(key));
    assert_eq!(keypad_after, vec![applied.page.clone()]);
    let mut touch_after = touch_before.clone();
    touch_after.push(owner.clone());
    assert_eq!(layers.touchscreen_pages("Base"), touch_after);
    assert_eq!(layers.active(), applied.page);
    assert_eq!(
        layers.touchscreen_owner(&applied.page),
        Some(owner.as_str())
    );
    let view = organization.current(&layers);
    assert_eq!(
        (view.profile.as_str(), view.page_name.as_str(), view.page),
        ("Base", "Streaming", 2)
    );
    // Keys on the keypad page; dials, merges and sections on the touch page.
    assert_eq!(
        layers.binding(&applied.page, &Trigger::KeyPress(1)),
        plugin("mute", json!({}))
    );
    assert_eq!(
        layers.binding(&applied.page, &Trigger::KeyPress(8)),
        plugin("mute", json!({}))
    );
    assert_eq!(layers.binding(&applied.page, &Trigger::KeyPress(2)), None);
    assert_eq!(
        layers.merged_sections(&owner),
        [SectionSpan { first: 1, last: 2 }]
    );
    for trigger in [
        Trigger::EncoderClockwise(1),
        Trigger::EncoderCounterClockwise(1),
    ] {
        assert_eq!(
            layers.binding(&owner, &trigger),
            plugin("volume", json!({"step": 5})),
            "a dial turn goes on both directions"
        );
    }
    assert_eq!(
        layers.binding(&owner, &Trigger::EncoderPress(1)),
        plugin("mute", json!({}))
    );
    assert_eq!(
        layers.binding(&owner, &Trigger::ZoneTap(1)),
        plugin("show", json!({"label": "Live"}))
    );
    assert_eq!(
        layers.binding(&owner, &Trigger::ZonePress(1)),
        plugin("mute", json!({}))
    );
    assert_eq!(
        layers.binding(&owner, &Trigger::ZoneTap(4)),
        plugin("mute", json!({}))
    );
    assert_eq!(layers.binding(&owner, &Trigger::ZoneTap(3)), None);
    // The existing keypad page and touch page keep exactly what they had.
    assert_eq!(layers.layers()["Base"].bindings, base_before);
    assert_eq!(
        [Trigger::ZoneTap(1), Trigger::EncoderPress(1)]
            .map(|trigger| layers.binding(&first_touch, &trigger)),
        touch_bindings_before
    );
    assert!(layers.merged_sections(&first_touch).is_empty());
}

#[test]
fn existing_pages_stay_byte_for_byte_identical_on_disk() {
    let fixture = Fixture::new("bytes");
    let (mut layers, mut organization) = stores(&fixture.0, &PLUS);
    seed(&mut layers, &mut organization);
    organization
        .create_named_page(&mut layers, "Second")
        .unwrap();
    layers
        .bind(
            "Base / Second",
            Trigger::KeyPress(3),
            Action::Emit("two".into()),
        )
        .unwrap();
    layers.select("Base");
    save(&layers, &organization).unwrap();
    let rows_before = rows_by_layer(&fixture.read("layers.conf"));
    let pages_before = touch_pages(&fixture.read("touchscreen.json"));
    let views_before: Value = serde_json::from_slice(&fixture.read("organization.json")).unwrap();

    let manifest = presets();
    let applied = organization
        .apply_plugin_preset(&mut layers, "demo", &preset(&manifest, "streaming"))
        .unwrap();
    save(&layers, &organization).unwrap();

    let rows_after = rows_by_layer(&fixture.read("layers.conf"));
    for (layer, rows) in &rows_before {
        assert_eq!(&rows_after[layer], rows, "rows of layer {layer}");
    }
    assert_eq!(
        rows_after
            .keys()
            .filter(|key| !rows_before.contains_key(*key))
            .collect::<Vec<_>>(),
        vec![&hex(&applied.page)]
    );
    let pages_after = touch_pages(&fixture.read("touchscreen.json"));
    for (owner, page) in &pages_before {
        assert_eq!(&pages_after[owner], page, "touch page {owner}");
    }
    assert_eq!(pages_after.len(), pages_before.len() + 1);
    assert!(pages_after.contains_key(applied.touch_page.as_deref().unwrap()));
    let views_after: Value = serde_json::from_slice(&fixture.read("organization.json")).unwrap();
    let before = views_before.as_object().unwrap();
    let after = views_after.as_object().unwrap();
    assert!(before["views"]
        .as_object()
        .unwrap()
        .contains_key("Base / Second"));
    for (field, value) in before {
        if let (Some(old), Some(new)) = (value.as_object(), after[field].as_object()) {
            for (key, entry) in old {
                assert_eq!(&new[key], entry, "{field}.{key}");
            }
        }
    }
    // The saved pages load back with the preset's name, profile and bindings.
    let reopened = LayerStore::open_at_model(&fixture.0, &PLUS).unwrap();
    let organization = Organization::open_at(&fixture.0, &reopened).unwrap();
    assert_eq!(organization.profile_for_key(&applied.page), "Base");
    assert_eq!(reopened.active(), applied.page);
    assert_eq!(organization.current(&reopened).page_name, "Streaming");
    assert_eq!(
        reopened.binding(&applied.page, &Trigger::KeyPress(8)),
        plugin("mute", json!({}))
    );
}

#[test]
fn a_keys_only_preset_creates_only_a_keypad_page() {
    let fixture = Fixture::new("keys");
    let (mut layers, mut organization) = stores(&fixture.0, &PLUS);
    seed(&mut layers, &mut organization);
    let touch_before = layers.touchscreen_pages("Base");
    let selected_before = layers.touchscreen_owner("Base").map(str::to_owned);
    let manifest = presets();
    let keys = preset(&manifest, "keys");
    assert!(!preset_needs_touch_page(&keys));
    assert!(preset_needs_touch_page(&preset(&manifest, "streaming")));

    let applied = organization
        .apply_plugin_preset(&mut layers, "demo", &keys)
        .unwrap();

    assert_eq!(applied.touch_page, None);
    assert_eq!(layers.touchscreen_pages("Base"), touch_before);
    assert_eq!(
        layers.touchscreen_owner(&applied.page).map(str::to_owned),
        selected_before,
        "the profile keeps its selected touch page"
    );
    assert_eq!(
        layers.binding(&applied.page, &Trigger::KeyPress(1)),
        plugin("mute", json!({}))
    );
}

#[test]
fn a_taken_name_gets_the_next_free_number_in_the_folder() {
    let fixture = Fixture::new("names");
    let (mut layers, mut organization) = stores(&fixture.0, &PLUS);
    organization
        .create_named_page(&mut layers, "Streaming")
        .unwrap();
    let manifest = presets();
    let streaming = preset(&manifest, "streaming");
    let keys = preset(&manifest, "keys");

    let second = organization
        .apply_plugin_preset(&mut layers, "demo", &streaming)
        .unwrap();
    assert_eq!(second.page_name, "Streaming 2");
    assert_eq!(organization.current(&layers).page_name, "Streaming 2");
    let third = organization
        .apply_plugin_preset(&mut layers, "demo", &streaming)
        .unwrap();
    assert_eq!(third.page_name, "Streaming 3");
    let plain = organization
        .apply_plugin_preset(&mut layers, "demo", &keys)
        .unwrap();
    assert_eq!(plain.page_name, "Keys");
    // A name at the 64-byte limit is shortened to make room for the number, on a character
    // boundary.
    let long = "é".repeat(40);
    let named = manifest_named(&long);
    let named = preset(&named, "named");
    let first = organization
        .apply_plugin_preset(&mut layers, "demo", &named)
        .unwrap();
    assert_eq!(first.page_name, "é".repeat(32));
    let again = organization
        .apply_plugin_preset(&mut layers, "demo", &named)
        .unwrap();
    assert_eq!(again.page_name, format!("{} 2", "é".repeat(31)));
    assert!(again.page_name.len() <= 64);
}

fn manifest_named(name: &str) -> PluginManifest {
    manifest(json!([{"id": "named", "name": name, "keys": [{"key": 2, "action": "mute"}]}]))
}

#[test]
fn a_preset_the_model_cannot_hold_says_which_controls_and_changes_nothing() {
    let manifest = presets();
    let streaming = preset(&manifest, "streaming");
    let wide = preset(&manifest, "wide");
    assert_eq!(
        missing_preset_controls(&CLASSIC, &streaming),
        [MissingControl::Dial(1), MissingControl::TouchStrip]
    );
    assert_eq!(
        describe_missing_controls(&missing_preset_controls(&CLASSIC, &streaming)),
        "dial 1 and a touch strip"
    );
    assert_eq!(
        missing_preset_controls(&PLUS, &wide),
        [
            MissingControl::Key(36),
            MissingControl::Dial(6),
            MissingControl::Section(5),
            MissingControl::Section(6),
        ]
    );
    assert_eq!(
        describe_missing_controls(&missing_preset_controls(&PLUS, &wide)),
        "key 36, dial 6 and touch sections 5-6"
    );
    // The Neo's window takes no touch: touch content needs a touch strip.
    assert!(missing_preset_controls(&NEO, &wide).contains(&MissingControl::TouchStrip));
    assert!(missing_preset_controls(&PLUS_XL, &wide).is_empty());
    assert!(missing_preset_controls(&CLASSIC, &preset(&manifest, "keys")).is_empty());
    assert_eq!(
        describe_missing_controls(&[
            MissingControl::Key(9),
            MissingControl::Key(10),
            MissingControl::Key(11),
            MissingControl::Key(20),
        ]),
        "keys 9-11, 20"
    );

    for (model, preset, message) in [
        (
            &CLASSIC,
            &streaming,
            "the preset needs controls the Stream Deck Classic lacks: dial 1 and a touch strip",
        ),
        (
            &PLUS,
            &wide,
            "the preset needs controls the Stream Deck + lacks: key 36, dial 6 and touch sections 5-6",
        ),
    ] {
        let fixture = Fixture::new("missing");
        let (mut layers, mut organization) = stores(&fixture.0, model);
        seed(&mut layers, &mut organization);
        save(&layers, &organization).unwrap();
        let files = ["layers.conf", "organization.json"].map(|name| fixture.read(name));
        let keys: Vec<String> = layers.layers().keys().cloned().collect();
        let view = organization.current(&layers);
        assert_eq!(
            organization
                .plan_plugin_preset(&layers, preset)
                .unwrap_err()
                .to_string(),
            message
        );
        let error = organization
            .apply_plugin_preset(&mut layers, "demo", preset)
            .unwrap_err();
        assert_eq!(error.to_string(), message);
        assert_eq!(layers.layers().keys().cloned().collect::<Vec<_>>(), keys);
        assert_eq!(organization.current(&layers), view);
        save(&layers, &organization).unwrap();
        assert_eq!(
            ["layers.conf", "organization.json"].map(|name| fixture.read(name)),
            files
        );
    }
    // On a model that has the controls, the wide preset applies, merge included.
    let fixture = Fixture::new("wide");
    let (mut layers, mut organization) = stores(&fixture.0, &PLUS_XL);
    let applied = organization
        .apply_plugin_preset(&mut layers, "demo", &wide)
        .unwrap();
    assert_eq!(
        layers.merged_sections(applied.touch_page.as_deref().unwrap()),
        [SectionSpan { first: 5, last: 6 }]
    );
}

#[test]
fn an_error_while_building_leaves_both_stores_unchanged() {
    let fixture = Fixture::new("limit");
    let (mut layers, mut organization) = stores(&fixture.0, &PLUS);
    seed(&mut layers, &mut organization);
    // Fill the profile's touch pages to their limit, so the new touch page cannot be made
    // after the keypad page already was (on the copy).
    while layers.create_touchscreen_page("Base").is_ok() {}
    let selected = layers.touchscreen_owner("Base").map(str::to_owned);
    let keys: Vec<String> = layers.layers().keys().cloned().collect();
    let active = layers.active().to_owned();
    let view = organization.current(&layers);
    let manifest = presets();

    let error = organization
        .apply_plugin_preset(&mut layers, "demo", &preset(&manifest, "streaming"))
        .unwrap_err();

    assert_eq!(error.to_string(), "touchscreen page limit reached");
    assert_eq!(layers.layers().keys().cloned().collect::<Vec<_>>(), keys);
    assert_eq!(layers.active(), active);
    assert_eq!(
        layers.touchscreen_owner("Base").map(str::to_owned),
        selected
    );
    assert_eq!(organization.current(&layers), view);
    assert_eq!(organization.profile_key("Base"), Some("Base".to_owned()));
}

#[test]
fn a_failed_save_leaves_both_files_unchanged() {
    // `touchscreen.json.tmp` blocks the touch page stage (nothing written);
    // `layers.conf.tmp` blocks the layers stage after the touch page was staged.
    for obstacle in ["touchscreen.json.tmp", "layers.conf.tmp"] {
        let fixture = Fixture::new("save");
        let (mut layers, mut organization) = stores(&fixture.0, &PLUS);
        seed(&mut layers, &mut organization);
        save(&layers, &organization).unwrap();
        let names = ["layers.conf", "touchscreen.json", "organization.json"];
        let before = names.map(|name| fixture.read(name));
        let manifest = presets();
        let applied = organization
            .apply_plugin_preset(&mut layers, "demo", &preset(&manifest, "streaming"))
            .unwrap();
        fs::create_dir(fixture.0.join(obstacle)).unwrap();

        assert!(save(&layers, &organization).is_err(), "{obstacle}");

        assert_eq!(names.map(|name| fixture.read(name)), before, "{obstacle}");
        let reopened = LayerStore::open_at_model(&fixture.0, &PLUS).unwrap();
        assert!(!reopened.layers().contains_key(&applied.page));
        // Once the obstacle is gone, the same stores save.
        fs::remove_dir(fixture.0.join(obstacle)).unwrap();
        save(&layers, &organization).unwrap();
        let reopened = LayerStore::open_at_model(&fixture.0, &PLUS).unwrap();
        assert!(reopened.layers().contains_key(&applied.page));
    }
}
