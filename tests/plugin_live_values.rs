//! Public-API tests for live plugin values: the optional `refresh_seconds` and `settings` keys of
//! a manifest `values` entry. Only manifests are parsed here; nothing is executed. Every check
//! reads the parsed manifest through its serialized form, which is also what a saved plugin list
//! and the validator show.

use sdeck_plus::plugins::{PluginBinding, PluginError, PluginManifest, Settings};
use serde_json::{json, Value};

fn zone_field() -> Value {
    json!({"type": "integer", "id": "zone", "label": "Zone", "min": 0, "max": 9, "default": 1})
}

/// [`zone_field`] as the registry serializes it (the defaults it filled in are written out).
fn zone_field_shown() -> Value {
    let mut field = zone_field();
    field["required"] = json!(false);
    field
}

fn manifest() -> Value {
    json!({
        "id": "demo", "version": "1.0.0", "protocol_version": 1, "name": "Demo",
        "executable": "run",
        "values": [
            {"id": "brightness", "label": "Brightness"},
            {"id": "clock", "label": "Clock", "refresh_seconds": 5, "settings": [zone_field()]}
        ],
        "actions": [
            {"id": "show", "name": "Show", "controls": ["key", "touch"], "display": "brightness"}
        ]
    })
}

/// The manifest with `value` as its only value (so no action displays one).
fn with_value(value: Value) -> Value {
    let mut m = manifest();
    m["values"] = json!([value]);
    m["actions"][0].as_object_mut().unwrap().remove("display");
    m
}

fn parse(manifest: &Value) -> Result<PluginManifest, PluginError> {
    PluginManifest::parse(manifest.to_string().as_bytes())
}

fn rejection(manifest: Value) -> String {
    match parse(&manifest) {
        Err(PluginError::InvalidManifest(message)) => message,
        other => panic!("expected InvalidManifest for {manifest}, got {other:?}"),
    }
}

/// The parsed manifest as the JSON the registry shows and stores.
fn shown(manifest: &Value) -> Value {
    serde_json::to_value(parse(manifest).unwrap()).unwrap()
}

// ---- acceptance -----------------------------------------------------------------------------

#[test]
fn a_value_may_declare_a_refresh_interval_and_its_own_settings() {
    let parsed = shown(&manifest());
    let clock = &parsed["values"][1];
    assert_eq!(clock["id"], "clock");
    assert_eq!(clock["refresh_seconds"], 5);
    assert_eq!(clock["settings"], json!([zone_field_shown()]));
    // A value that declares neither shows neither.
    let brightness = parsed["values"][0].as_object().unwrap();
    assert!(
        !brightness.contains_key("refresh_seconds"),
        "{brightness:?}"
    );
    assert!(!brightness.contains_key("settings"), "{brightness:?}");
}

#[test]
fn the_refresh_interval_accepts_every_whole_number_of_seconds_from_1_to_3600() {
    for seconds in [1, 2, 59, 60, 3599, 3600] {
        let parsed = shown(&with_value(
            json!({"id": "clock", "label": "Clock", "refresh_seconds": seconds}),
        ));
        assert_eq!(parsed["values"][0]["refresh_seconds"], seconds);
    }
}

#[test]
fn a_value_with_an_empty_settings_list_is_still_standalone() {
    let with_none = shown(&with_value(json!({"id": "clock", "label": "Clock"})));
    assert!(!with_none["values"][0]
        .as_object()
        .unwrap()
        .contains_key("settings"));
    let empty = shown(&with_value(
        json!({"id": "clock", "label": "Clock", "settings": []}),
    ));
    assert_eq!(empty["values"][0]["settings"], json!([]));
}

#[test]
fn a_value_that_stands_alone_may_also_be_displayed_by_an_action() {
    let mut both = manifest();
    both["actions"][0]["display"] = json!("clock");
    let parsed = shown(&both);
    assert_eq!(parsed["actions"][0]["display"], "clock");
    assert_eq!(parsed["values"][1]["settings"], json!([zone_field_shown()]));
}

#[test]
fn a_value_takes_at_most_sixteen_setting_fields() {
    let fields = |n: usize| {
        Value::Array(
            (0..n)
                .map(|i| json!({"type": "boolean", "id": format!("f{i}"), "label": "F"}))
                .collect(),
        )
    };
    let value = |n: usize| json!({"id": "clock", "label": "Clock", "settings": fields(n)});
    assert!(parse(&with_value(value(16))).is_ok());
    let message = rejection(with_value(value(17)));
    assert!(
        message.contains("clock") && message.contains("16"),
        "{message}"
    );
}

// ---- rejections -----------------------------------------------------------------------------

#[test]
fn a_refresh_interval_outside_1_to_3600_is_rejected_and_names_the_range() {
    for seconds in [0u64, 3601, 7200, 86_400] {
        let message = rejection(with_value(
            json!({"id": "clock", "label": "Clock", "refresh_seconds": seconds}),
        ));
        assert!(
            message.contains("clock")
                && message.contains("refresh_seconds")
                && message.contains("1")
                && message.contains("3600"),
            "{seconds}: {message}"
        );
    }
}

#[test]
fn a_refresh_interval_must_be_an_integer() {
    for bad in [
        json!(-1),
        json!(-3600),
        json!(1.5),
        json!(5.0),
        json!(1e3),
        json!("5"),
        json!(true),
        json!([5]),
        json!({"seconds": 5}),
        json!(u64::MAX),
    ] {
        rejection(with_value(
            json!({"id": "clock", "label": "Clock", "refresh_seconds": bad}),
        ));
    }
}

#[test]
fn unknown_keys_are_still_rejected_next_to_the_new_ones() {
    for extra in ["refresh", "interval", "refresh_ms", "extra", "Settings"] {
        let mut value = json!({"id": "clock", "label": "Clock", "refresh_seconds": 5});
        value[extra] = json!(1);
        let message = rejection(with_value(value));
        assert!(message.contains(extra), "{extra}: {message}");
    }
    // Inside a value's setting field, as in an action's.
    let mut field = zone_field();
    field["extra"] = json!(true);
    rejection(with_value(
        json!({"id": "clock", "label": "Clock", "settings": [field]}),
    ));
    // And at the top of the manifest.
    let mut top = manifest();
    top["refresh_seconds"] = json!(5);
    rejection(top);
}

#[test]
fn a_values_settings_follow_the_rules_of_an_actions_settings() {
    let bad_fields = [
        json!({"type": "integer", "id": "zone", "label": "Zone", "min": 9, "max": 0}),
        json!({"type": "integer", "id": "zone", "label": "Zone", "min": 0, "max": 9, "default": 10}),
        json!({"type": "integer", "id": "zone", "label": "Zone", "min": 0}),
        json!({"type": "text", "id": "name", "label": "Name", "max_length": 0}),
        json!({"type": "text", "id": "name", "label": "Name", "max_length": 1025}),
        json!({"type": "text", "id": "name", "label": "Name", "max_length": 4, "default": "toolong"}),
        json!({"type": "boolean", "id": "Loud", "label": "Loud"}),
        json!({"type": "boolean", "id": "loud", "label": ""}),
        json!({"type": "float", "id": "x", "label": "X"}),
        json!({"id": "x", "label": "X"}),
    ];
    for field in bad_fields {
        rejection(with_value(
            json!({"id": "clock", "label": "Clock", "settings": [field]}),
        ));
    }
    for not_a_list in [json!({}), json!("zone"), json!(1), json!(true)] {
        rejection(with_value(
            json!({"id": "clock", "label": "Clock", "settings": not_a_list}),
        ));
    }
}

#[test]
fn duplicate_ids_are_rejected_for_values_and_for_the_fields_of_a_value() {
    let message = rejection({
        let mut m = manifest();
        m["values"] = json!([
            {"id": "clock", "label": "A", "refresh_seconds": 5},
            {"id": "clock", "label": "B", "settings": []}
        ]);
        m
    });
    assert!(
        message.contains("duplicate") && message.contains("clock"),
        "{message}"
    );
    let message = rejection(with_value(json!({
        "id": "clock", "label": "Clock",
        "settings": [zone_field(), zone_field()]
    })));
    assert!(
        message.contains("duplicate") && message.contains("zone"),
        "{message}"
    );
    // The same field id on two different values is fine: each value has its own form.
    let mut two = manifest();
    two["values"] = json!([
        {"id": "a", "label": "A", "settings": [zone_field()]},
        {"id": "b", "label": "B", "settings": [zone_field()]}
    ]);
    two["actions"][0]["display"] = json!("a");
    assert!(parse(&two).is_ok());
}

// ---- existing manifests behave as before ----------------------------------------------------

#[test]
fn values_without_the_new_keys_parse_and_serialize_exactly_as_before() {
    let mut old = manifest();
    old["values"] = json!([
        {"id": "brightness", "label": "Brightness"},
        {"id": "status", "label": "Status"}
    ]);
    let parsed = parse(&old).unwrap();
    let text = serde_json::to_string(&parsed).unwrap();
    assert!(!text.contains("refresh_seconds"), "{text}");
    assert_eq!(
        serde_json::to_value(&parsed).unwrap()["values"],
        old["values"],
        "a value serializes as the two keys it was declared with"
    );
    assert_eq!(
        parse(&serde_json::from_str(&text).unwrap()).unwrap(),
        parsed
    );
}

#[test]
fn the_template_manifest_still_validates_without_the_new_keys_in_its_actions() {
    let text = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("examples/plugin-template/manifest.json"),
    )
    .unwrap();
    let parsed = PluginManifest::parse(text.as_bytes()).unwrap();
    assert_eq!(parsed.id, "hello");
    assert!(parsed.action("say-hello").is_some());
    let shown = serde_json::to_value(&parsed).unwrap();
    // Whatever the template declares, the actions and presets keep their keys.
    assert!(shown["actions"][0].get("refresh_seconds").is_none());
    assert_eq!(shown["presets"][0]["id"], "greetings");
}

// ---- what the new keys share with actions is unchanged --------------------------------------

fn action_manifest() -> Value {
    let mut m = manifest();
    m["actions"][0]["settings"] = json!([
        {"type": "integer", "id": "zone", "label": "Zone", "min": 0, "max": 9, "default": 2},
        {"type": "text", "id": "name", "label": "Name", "max_length": 4, "required": true},
        {"type": "boolean", "id": "loud", "label": "Loud", "default": false}
    ]);
    m
}

fn settings(value: Value) -> Settings {
    value.as_object().cloned().unwrap()
}

#[test]
fn an_actions_settings_are_validated_and_defaulted_exactly_as_before() {
    let parsed = parse(&action_manifest()).unwrap();
    let action = parsed.action("show").unwrap();
    assert_eq!(
        action.validate_settings(&settings(json!({"name": "ab"}))),
        Ok(settings(json!({"zone": 2, "name": "ab", "loud": false})))
    );
    for (bad, expected) in [
        (json!({"name": "ab", "extra": 1}), "unknown setting `extra`"),
        (json!({}), "field `name` is required"),
        (json!({"name": "  "}), "field `name` is required"),
        (
            json!({"name": "abcde"}),
            "field `name` exceeds 4 characters",
        ),
        (
            json!({"name": "a\nb"}),
            "field `name` contains control characters",
        ),
        (
            json!({"name": "ab", "zone": 10}),
            "field `zone` must be between 0 and 9",
        ),
        (
            json!({"name": "ab", "zone": 1.5}),
            "field `zone` must be an integer",
        ),
        (
            json!({"name": "ab", "zone": "3"}),
            "field `zone` has the wrong type",
        ),
        (
            json!({"name": "ab", "loud": 1}),
            "field `loud` has the wrong type",
        ),
    ] {
        assert_eq!(
            action.validate_settings(&settings(bad.clone())),
            Err(PluginError::InvalidSettings(expected.into())),
            "{bad}"
        );
    }
}

#[test]
fn an_action_manifest_keeps_its_field_count_and_duplicate_messages() {
    let fields = |n: usize| {
        Value::Array(
            (0..n)
                .map(|i| json!({"type": "boolean", "id": format!("f{i}"), "label": "F"}))
                .collect(),
        )
    };
    let mut seventeen = manifest();
    seventeen["actions"][0]["settings"] = fields(17);
    assert_eq!(
        rejection(seventeen),
        "action `show` has more than 16 fields"
    );
    let mut sixteen = manifest();
    sixteen["actions"][0]["settings"] = fields(16);
    assert!(parse(&sixteen).is_ok());
    let mut twice = manifest();
    twice["actions"][0]["settings"] = json!([zone_field(), zone_field()]);
    assert_eq!(rejection(twice), "duplicate field id `zone` in `show`");
}

#[test]
fn a_stored_action_binding_is_checked_without_its_manifest_as_before() {
    assert_eq!(
        PluginBinding::new("demo", "show", Settings::new()).validate(),
        Ok(())
    );
    let invalid = |message: &str| Err(PluginError::InvalidSettings(message.to_owned()));
    assert_eq!(
        PluginBinding::new("Demo", "show", Settings::new()).validate(),
        invalid("plugin id: invalid id `Demo`")
    );
    assert_eq!(
        PluginBinding::new("demo", "Show", Settings::new()).validate(),
        invalid("action id: invalid id `Show`")
    );
    assert_eq!(
        PluginBinding::new("demo", "show", settings(json!({"a": {"b": 1}}))).validate(),
        invalid("setting `a` must be text up to 1024 characters, an integer or a boolean")
    );
    assert_eq!(
        PluginBinding::new("demo", "show", settings(json!({"a": 1.5}))).validate(),
        invalid("setting `a` must be text up to 1024 characters, an integer or a boolean")
    );
    let many: Settings = (0..17).map(|i| (format!("f{i}"), json!(i))).collect();
    assert_eq!(
        PluginBinding::new("demo", "show", many).validate(),
        invalid("more than 16 settings")
    );
}
