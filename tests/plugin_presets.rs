//! Public-API tests for plugin presets: the optional manifest field `presets` (ready-made layouts
//! of the plugin's own actions on keys, dials and touch sections), its validation and the typed
//! bindings a preset yields. Nothing is executed and no preset is ever applied here.

use sdeck_plus::device_model::DeviceModel;
use sdeck_plus::plugins::{
    PluginBinding, PluginControl, PluginError, PluginManifest, PluginRegistry, PresetBounds,
    PresetSlot, Settings, MAX_PRESETS,
};
use serde_json::{json, Value};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

/// A change applied to one preset's JSON.
type Edit = fn(&mut Value);

fn base() -> Value {
    json!({
        "id": "demo", "version": "1.0.0", "protocol_version": 1, "name": "Demo",
        "executable": "run",
        "actions": [
            {"id": "mute", "name": "Mute", "controls": ["key", "dial_press", "touch"]},
            {"id": "volume", "name": "Volume", "controls": ["dial_turn"],
             "settings": [{"type": "integer", "id": "step", "label": "Step",
                           "min": 1, "max": 10, "default": 2}]},
            {"id": "show", "name": "Show", "controls": ["touch"],
             "settings": [{"type": "text", "id": "label", "label": "Label", "required": true}]}
        ]
    })
}

fn streaming() -> Value {
    json!({
        "id": "streaming", "name": "Streaming", "description": "Mute and volume",
        "keys": [{"key": 1, "action": "mute"}, {"key": 36, "action": "mute", "settings": {}}],
        "dials": [
            {"dial": 1, "turn": {"action": "volume", "settings": {"step": 5}},
             "press": {"action": "mute"}},
            {"dial": 6, "turn": {"action": "volume"}}
        ],
        "touch": {
            "merge": [[1, 2]],
            "sections": [
                {"section": 1, "tap": {"action": "show", "settings": {"label": "Live"}},
                 "press": {"action": "mute"}},
                {"section": 6, "tap": {"action": "mute"}}
            ]
        }
    })
}

fn with_presets(presets: Value) -> Value {
    let mut manifest = base();
    manifest["presets"] = presets;
    manifest
}

/// A manifest with one preset that binds key 1 to `mute` plus whatever `edit` changes.
fn with_preset(edit: impl FnOnce(&mut Value)) -> Value {
    let mut preset = json!({"id": "p", "name": "P", "keys": [{"key": 1, "action": "mute"}]});
    edit(&mut preset);
    with_presets(json!([preset]))
}

fn parse(manifest: &Value) -> Result<PluginManifest, PluginError> {
    PluginManifest::parse(manifest.to_string().as_bytes())
}

fn accepted(manifest: &Value) -> PluginManifest {
    parse(manifest).unwrap_or_else(|error| panic!("expected a valid manifest, got {error}"))
}

fn rejection(manifest: &Value) -> String {
    match parse(manifest) {
        Err(PluginError::InvalidManifest(message)) => message,
        other => panic!("expected InvalidManifest, got {other:?}"),
    }
}

fn assert_rejected(manifest: &Value, needles: &[&str]) {
    let message = rejection(manifest);
    for needle in needles {
        assert!(
            message.contains(needle),
            "`{message}` does not mention `{needle}`"
        );
    }
}

fn settings(value: Value) -> Settings {
    value.as_object().cloned().unwrap()
}

// ---- accepted presets -------------------------------------------------------------------------

#[test]
fn a_valid_preset_is_accepted_and_yields_typed_bindings_with_defaults_filled() {
    let parsed = accepted(&with_presets(json!([streaming()])));
    assert_eq!(parsed.presets().len(), 1);
    let preset = parsed.preset("streaming").expect("the preset by id");
    assert_eq!(preset.name, "Streaming");
    assert_eq!(preset.description.as_deref(), Some("Mute and volume"));
    assert_eq!(preset.merges(), &[(1, 2)]);
    assert!(parsed.preset("other").is_none());

    let bindings = preset.bindings("demo");
    let expected = vec![
        (
            PresetSlot::Key(1),
            PluginBinding::new("demo", "mute", Settings::new()),
        ),
        (
            PresetSlot::Key(36),
            PluginBinding::new("demo", "mute", Settings::new()),
        ),
        (
            PresetSlot::DialTurn(1),
            PluginBinding::new("demo", "volume", settings(json!({"step": 5}))),
        ),
        (
            PresetSlot::DialPress(1),
            PluginBinding::new("demo", "mute", Settings::new()),
        ),
        (
            PresetSlot::DialTurn(6),
            PluginBinding::new("demo", "volume", settings(json!({"step": 2}))),
        ),
        (
            PresetSlot::SectionTap(1),
            PluginBinding::new("demo", "show", settings(json!({"label": "Live"}))),
        ),
        (
            PresetSlot::SectionPress(1),
            PluginBinding::new("demo", "mute", Settings::new()),
        ),
        (
            PresetSlot::SectionTap(6),
            PluginBinding::new("demo", "mute", Settings::new()),
        ),
    ];
    assert_eq!(bindings, expected);
    for (slot, binding) in &bindings {
        binding
            .validate()
            .unwrap_or_else(|error| panic!("{slot}: {error}"));
        let action = parsed.action(&binding.action_id).unwrap();
        assert!(action.controls.contains(&slot.control()), "{slot}");
    }
}

#[test]
fn slots_name_their_control_and_read_as_text() {
    for (slot, control, text) in [
        (PresetSlot::Key(3), PluginControl::Key, "key 3"),
        (
            PresetSlot::DialTurn(2),
            PluginControl::DialTurn,
            "dial 2 turn",
        ),
        (
            PresetSlot::DialPress(2),
            PluginControl::DialPress,
            "dial 2 press",
        ),
        (
            PresetSlot::SectionTap(4),
            PluginControl::Touch,
            "section 4 tap",
        ),
        (
            PresetSlot::SectionPress(4),
            PluginControl::Touch,
            "section 4 press",
        ),
    ] {
        assert_eq!(slot.control(), control, "{text}");
        assert_eq!(slot.to_string(), text);
    }
}

#[test]
fn the_generic_bounds_are_the_largest_of_every_model() {
    let largest = |f: fn(&DeviceModel) -> u8| DeviceModel::connectable().map(f).max().unwrap();
    let bounds = PresetBounds::of_all_models();
    assert_eq!(bounds.keys, largest(DeviceModel::keys));
    assert_eq!(bounds.dials, largest(|model| model.dials));
    assert_eq!(bounds.sections, largest(DeviceModel::zones));
    // The Stream Deck + XL has the most keys (36), dials (6) and touch sections (6) today.
    assert_eq!((bounds.keys, bounds.dials, bounds.sections), (36, 6, 6));
}

#[test]
fn each_part_of_a_preset_is_optional_but_a_preset_binds_something() {
    accepted(&with_preset(|_| {}));
    accepted(&with_preset(|p| {
        p.as_object_mut().unwrap().remove("keys");
        p["dials"] = json!([{"dial": 2, "press": {"action": "mute"}}]);
    }));
    accepted(&with_preset(|p| {
        p.as_object_mut().unwrap().remove("keys");
        p["touch"] = json!({"sections": [{"section": 3, "press": {"action": "mute"}}]});
    }));
    // A merge without a binding on it is fine while something else is bound.
    let merged = accepted(&with_preset(|p| p["touch"] = json!({"merge": [[1, 6]]})));
    assert_eq!(merged.presets()[0].merges(), &[(1, 6)]);
    assert_eq!(merged.presets()[0].bindings("demo").len(), 1);

    for empty in [
        json!({"id": "p", "name": "P"}),
        json!({"id": "p", "name": "P", "keys": [], "dials": [], "touch": {}}),
        json!({"id": "p", "name": "P", "touch": {"merge": [[1, 2]], "sections": []}}),
    ] {
        assert_rejected(
            &with_presets(json!([empty])),
            &["preset `p`", "binds nothing"],
        );
    }
    assert_rejected(
        &with_preset(|p| p["dials"] = json!([{"dial": 1}])),
        &["preset `p`", "dial 1 has no turn or press"],
    );
    assert_rejected(
        &with_preset(|p| p["touch"] = json!({"sections": [{"section": 2}]})),
        &["preset `p`", "section 2 has no tap or press"],
    );
}

#[test]
fn a_manifest_without_presets_is_unchanged_and_serializes_without_the_key() {
    let parsed = accepted(&base());
    assert!(parsed.presets().is_empty());
    assert!(parsed.preset("streaming").is_none());
    let text = serde_json::to_string(&parsed).unwrap();
    assert!(!text.contains("presets"), "{text}");
    let empty = accepted(&with_presets(json!([])));
    assert_eq!(empty, parsed, "an empty list is the same as no list");
}

// ---- rejected presets -------------------------------------------------------------------------

#[test]
fn unknown_fields_are_rejected_at_every_level() {
    let cases: [Edit; 6] = [
        |p| p["extra"] = json!(1),
        |p| p["keys"][0]["extra"] = json!(1),
        |p| p["dials"] = json!([{"dial": 1, "press": {"action": "mute", "extra": 1}}]),
        |p| p["dials"] = json!([{"dial": 1, "press": {"action": "mute"}, "extra": 1}]),
        |p| p["touch"] = json!({"merge": [], "extra": 1}),
        |p| p["touch"] = json!({"sections": [{"section": 1, "tap": {"action": "mute"}, "x": 1}]}),
    ];
    for edit in cases {
        assert_rejected(&with_preset(edit), &["unknown field"]);
    }
}

#[test]
fn a_preset_names_only_actions_of_its_own_manifest() {
    assert_rejected(
        &with_preset(|p| p["keys"][0]["action"] = json!("nope")),
        &["preset `p`", "key 1", "unknown action `nope`"],
    );
    assert_rejected(
        &with_preset(|p| p["dials"] = json!([{"dial": 2, "turn": {"action": "other:volume"}}])),
        &["dial 2 turn", "unknown action `other:volume`"],
    );
    assert_rejected(
        &with_preset(|p| {
            p["touch"] = json!({"sections": [{"section": 1, "press": {"action": "command"}}]})
        }),
        &["section 1 press", "unknown action `command`"],
    );
}

#[test]
fn each_binding_needs_an_action_that_supports_its_control() {
    let cases: [(Edit, &[&str]); 5] = [
        (
            |p| p["keys"][0]["action"] = json!("volume"),
            &["key 1", "`volume`", "`key`"],
        ),
        (
            |p| p["dials"] = json!([{"dial": 1, "turn": {"action": "mute"}}]),
            &["dial 1 turn", "`mute`", "`dial_turn`"],
        ),
        (
            |p| p["dials"] = json!([{"dial": 1, "press": {"action": "volume"}}]),
            &["dial 1 press", "`volume`", "`dial_press`"],
        ),
        (
            |p| p["touch"] = json!({"sections": [{"section": 1, "tap": {"action": "volume"}}]}),
            &["section 1 tap", "`volume`", "`touch`"],
        ),
        (
            |p| p["touch"] = json!({"sections": [{"section": 1, "press": {"action": "volume"}}]}),
            &["section 1 press", "`volume`", "`touch`"],
        ),
    ];
    for (edit, needles) in cases {
        let mut all = vec!["preset `p`", "does not support"];
        all.extend_from_slice(needles);
        assert_rejected(&with_preset(edit), &all);
    }
}

#[test]
fn settings_are_validated_against_the_action_form() {
    let cases: [(Edit, &str); 4] = [
        (
            |p| p["keys"][0]["settings"] = json!({"x": 1}),
            "unknown setting `x`",
        ),
        (
            |p| {
                p["dials"] =
                    json!([{"dial": 1, "turn": {"action": "volume", "settings": {"step": 11}}}])
            },
            "field `step` must be between 1 and 10",
        ),
        (
            |p| p["touch"] = json!({"sections": [{"section": 1, "tap": {"action": "show"}}]}),
            "field `label` is required",
        ),
        (
            |p| {
                p["touch"] = json!({"sections": [{"section": 1,
                    "tap": {"action": "show", "settings": {"label": 7}}}]})
            },
            "field `label` has the wrong type",
        ),
    ];
    for (edit, needle) in cases {
        assert_rejected(&with_preset(edit), &["preset `p`", needle]);
    }
}

#[test]
fn numbers_stay_within_the_generic_bounds() {
    for (edit, needle) in [
        (
            json!({"keys": [{"key": 0, "action": "mute"}]}),
            "key 0 is out of range 1-36",
        ),
        (
            json!({"keys": [{"key": 37, "action": "mute"}]}),
            "key 37 is out of range 1-36",
        ),
        (
            json!({"dials": [{"dial": 0, "press": {"action": "mute"}}]}),
            "dial 0 is out of range 1-6",
        ),
        (
            json!({"dials": [{"dial": 7, "press": {"action": "mute"}}]}),
            "dial 7 is out of range 1-6",
        ),
        (
            json!({"touch": {"sections": [{"section": 0, "tap": {"action": "mute"}}]}}),
            "section 0 is out of range 1-6",
        ),
        (
            json!({"touch": {"sections": [{"section": 7, "tap": {"action": "mute"}}]}}),
            "section 7 is out of range 1-6",
        ),
    ] {
        let mut preset = json!({"id": "p", "name": "P"});
        for (key, value) in edit.as_object().unwrap() {
            preset[key] = value.clone();
        }
        assert_rejected(&with_presets(json!([preset])), &["preset `p`", needle]);
    }
    rejection(&with_preset(|p| p["keys"][0]["key"] = json!(300)));
    rejection(&with_preset(|p| p["keys"][0]["key"] = json!(-1)));
}

#[test]
fn a_control_is_listed_once_per_preset() {
    assert_rejected(
        &with_preset(|p| {
            p["keys"] = json!([{"key": 4, "action": "mute"}, {"key": 4, "action": "mute"}])
        }),
        &["preset `p`", "key 4 is listed twice"],
    );
    assert_rejected(
        &with_preset(|p| {
            p["dials"] = json!([{"dial": 2, "press": {"action": "mute"}},
                                {"dial": 2, "turn": {"action": "volume"}}])
        }),
        &["preset `p`", "dial 2 is listed twice"],
    );
    assert_rejected(
        &with_preset(|p| {
            p["touch"] = json!({"sections": [{"section": 3, "tap": {"action": "mute"}},
                                             {"section": 3, "press": {"action": "mute"}}]})
        }),
        &["preset `p`", "section 3 is listed twice"],
    );
}

#[test]
fn merges_are_ordered_spans_inside_the_strip_that_never_overlap() {
    for span in [json!([2, 2]), json!([3, 1]), json!([0, 2]), json!([5, 7])] {
        let manifest = with_preset(|p| p["touch"] = json!({"merge": [span.clone()]}));
        assert_rejected(&manifest, &["preset `p`", "1 <= first < last <= 6"]);
    }
    for spans in [
        json!([[1, 3], [3, 4]]),
        json!([[2, 5], [1, 2]]),
        json!([[1, 4], [2, 3]]),
    ] {
        let manifest = with_preset(|p| p["touch"] = json!({"merge": spans.clone()}));
        assert_rejected(&manifest, &["preset `p`", "overlap"]);
    }
    for bad_shape in [json!([[1, 2, 3]]), json!([[1]]), json!([1, 2])] {
        rejection(&with_preset(|p| {
            p["touch"] = json!({"merge": bad_shape.clone()})
        }));
    }
    let adjacent = accepted(&with_preset(|p| {
        p["touch"] = json!({"merge": [[4, 6], [1, 3]]})
    }));
    assert_eq!(adjacent.presets()[0].merges(), &[(4, 6), (1, 3)]);
}

#[test]
fn a_section_inside_a_merge_is_bound_through_the_first_section_of_the_span() {
    for inside in [2, 3] {
        let manifest = with_preset(|p| {
            p["touch"] = json!({"merge": [[1, 3]],
                                "sections": [{"section": inside, "tap": {"action": "mute"}}]})
        });
        assert_rejected(
            &manifest,
            &[
                "preset `p`",
                &format!("section {inside} is inside merged sections 1-3"),
                "bind section 1",
            ],
        );
    }
    let fine = accepted(&with_preset(|p| {
        p["touch"] = json!({"merge": [[1, 3]], "sections": [
            {"section": 1, "tap": {"action": "mute"}},
            {"section": 4, "press": {"action": "mute"}}
        ]})
    }));
    let slots: Vec<PresetSlot> = fine.presets()[0]
        .bindings("demo")
        .into_iter()
        .map(|(slot, _)| slot)
        .collect();
    assert_eq!(
        slots,
        [
            PresetSlot::Key(1),
            PresetSlot::SectionTap(1),
            PresetSlot::SectionPress(4)
        ]
    );
}

#[test]
fn preset_ids_names_descriptions_and_counts_are_bounded() {
    let many = |n: usize| {
        Value::Array(
            (0..n)
                .map(|i| json!({"id": format!("p{i}"), "name": "P", "keys": [{"key": 1, "action": "mute"}]}))
                .collect(),
        )
    };
    assert_eq!(MAX_PRESETS, 8);
    assert_eq!(
        accepted(&with_presets(many(MAX_PRESETS))).presets().len(),
        8
    );
    assert_rejected(
        &with_presets(many(MAX_PRESETS + 1)),
        &["more than 8 presets"],
    );

    assert_rejected(
        &with_presets(json!([
            {"id": "p", "name": "A", "keys": [{"key": 1, "action": "mute"}]},
            {"id": "p", "name": "B", "keys": [{"key": 2, "action": "mute"}]}
        ])),
        &["duplicate preset id `p`"],
    );
    for bad in ["", "Bad", "has space", &"a".repeat(49)] {
        let manifest = with_preset(|p| p["id"] = json!(bad));
        assert_rejected(&manifest, &["invalid id"]);
    }
    accepted(&with_preset(|p| p["id"] = json!("a".repeat(48))));
    accepted(&with_preset(|p| p["name"] = json!("x".repeat(64))));
    for name in [
        String::new(),
        " ".into(),
        "x".repeat(65),
        "tab\there".into(),
    ] {
        let manifest = with_preset(|p| p["name"] = json!(name));
        assert_rejected(&manifest, &["preset `p`", "1-64 printable characters"]);
    }
    accepted(&with_preset(|p| p["description"] = json!("d".repeat(256))));
    assert_rejected(
        &with_preset(|p| p["description"] = json!("d".repeat(257))),
        &["preset `p`", "description exceeds 256 characters"],
    );
    rejection(&with_preset(|p| {
        p.as_object_mut().unwrap().remove("name");
    }));
}

// ---- in the registry --------------------------------------------------------------------------

struct Root(PathBuf);

impl Root {
    fn new() -> Self {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("sdeck-presets-{}-{n}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn install(&self, manifest: &Value) {
        let dir = self.0.join("demo");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("manifest.json"), manifest.to_string()).unwrap();
        let run = dir.join("run");
        fs::write(&run, "#!/bin/sh\nexit 1\n").unwrap();
        fs::set_permissions(&run, fs::Permissions::from_mode(0o755)).unwrap();
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn the_registry_lists_a_plugin_with_a_bad_preset_as_a_problem_and_keeps_good_ones() {
    let root = Root::new();
    root.install(&with_preset(|p| p["keys"][0]["action"] = json!("nope")));
    let registry = PluginRegistry::open(&root.0);
    assert!(registry.plugin("demo").is_none());
    assert_eq!(registry.problems().len(), 1);
    let problem = registry.problems()[0].error.to_string();
    assert!(
        problem.starts_with("invalid plugin manifest: preset `p`"),
        "{problem}"
    );
    assert!(problem.contains("unknown action `nope`"), "{problem}");

    root.install(&with_presets(json!([streaming()])));
    let registry = PluginRegistry::open(&root.0);
    assert!(registry.problems().is_empty(), "{:?}", registry.problems());
    let plugin = registry.plugin("demo").expect("valid plugin");
    assert_eq!(plugin.presets().len(), 1);
    assert!(
        !registry.is_enabled("demo"),
        "presets never enable a plugin"
    );
}
