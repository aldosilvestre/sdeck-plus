//! Public-API tests for standalone plugin values: a value with its own `settings` is queried and
//! stored without any action. Only generated `/bin/sh` fixtures are ever executed, and every
//! request they receive is logged, so each test can prove no `invoke` ever reached the plugin.

use sdeck_plus::{
    info::InformationBinding,
    layers::{LayerStore, Trigger},
    plugins::{
        InvokeOptions, PluginBinding, PluginDisplay, PluginError, PluginRegistry,
        PluginValueBinding, QueryOutcome, Settings,
    },
};
use serde_json::{json, Value};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

struct Root(PathBuf);

impl Root {
    fn new() -> Self {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("sdeck-standalone-{}-{n}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn plugin(&self) -> PathBuf {
        self.0.join("demo")
    }

    /// Every request line the plugin received, oldest first.
    fn requests(&self) -> Vec<Value> {
        fs::read_to_string(self.plugin().join("requests.log"))
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    fn count(&self, kind: &str) -> usize {
        self.requests()
            .iter()
            .filter(|request| request["type"] == kind)
            .count()
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

static SPAWN_LOCK: Mutex<()> = Mutex::new(());

fn manifest() -> Value {
    json!({
        "id": "demo", "version": "1.0.0", "protocol_version": 1, "name": "Demo",
        "executable": "run",
        "values": [
            {"id": "gauge", "label": "Gauge", "refresh_seconds": 2,
             "settings": [
                {"type": "integer", "id": "zone", "label": "Zone", "min": 0, "max": 9, "default": 1},
                {"type": "text", "id": "name", "label": "Name", "max_length": 8}
             ]},
            {"id": "plain", "label": "Plain"},
            {"id": "brightness", "label": "Brightness", "refresh_seconds": 30,
             "settings": [{"type": "boolean", "id": "own", "label": "Own"}]}
        ],
        "actions": [
            {"id": "show", "name": "Show", "controls": ["key"], "display": "brightness",
             "settings": [{"type": "integer", "id": "zone", "label": "Zone", "min": 0, "max": 9, "default": 2}]},
            {"id": "set", "name": "Set", "controls": ["key"]}
        ]
    })
}

/// A plugin that logs every request line and answers a query with `Zone <zone>` (the zone it
/// was sent), an invoke with a plain success.
const SCRIPT: &str = r#"read line
printf '%s\n' "$line" >> requests.log
id=$(printf '%s' "$line" | sed 's/.*"request_id":"\([^"]*\)".*/\1/')
case "$line" in
  *'"type":"query"'*)
    zone=$(printf '%s' "$line" | sed -n 's/.*"zone":\([0-9]*\).*/\1/p')
    printf '{"protocol_version":1,"request_id":"%s","ok":true,"value":{"headline":"Zone %s","level":%s}}\n' "$id" "${zone:-none}" "${zone:-0}"
    ;;
  *) printf '{"protocol_version":1,"request_id":"%s","ok":true}\n' "$id" ;;
esac"#;

fn install(root: &Root, enabled: bool) -> PluginRegistry {
    let _guard = SPAWN_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = root.plugin();
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("manifest.json"), manifest().to_string()).unwrap();
    fs::write(dir.join("run"), format!("#!/bin/sh\n{SCRIPT}\n")).unwrap();
    fs::set_permissions(dir.join("run"), fs::Permissions::from_mode(0o755)).unwrap();
    let mut registry = PluginRegistry::open(&root.0);
    if enabled {
        registry.set_enabled("demo", true).unwrap();
    }
    registry
}

fn options() -> InvokeOptions {
    InvokeOptions::new("q-1").timeout(Duration::from_secs(10))
}

fn settings(value: Value) -> Settings {
    value.as_object().cloned().unwrap()
}

fn gauge(settings_value: Value) -> PluginValueBinding {
    PluginValueBinding::new("demo", "gauge", settings(settings_value))
}

fn query_value(
    registry: &PluginRegistry,
    binding: &PluginValueBinding,
) -> Result<QueryOutcome, PluginError> {
    let _guard = SPAWN_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    registry.query_value(binding, &options())
}

// ---- the query request ---------------------------------------------------------------------

#[test]
fn a_standalone_value_is_queried_with_its_own_settings_and_nothing_is_invoked() {
    let root = Root::new();
    let registry = install(&root, true);
    let outcome = query_value(&registry, &gauge(json!({"zone": 7, "name": "left"}))).unwrap();
    assert_eq!(
        outcome,
        QueryOutcome {
            headline: "Zone 7".into(),
            detail: None,
            level: Some(7)
        }
    );
    assert_eq!(
        root.requests(),
        vec![json!({
            "protocol_version": 1, "type": "query", "request_id": "q-1",
            "value": "gauge", "settings": {"zone": 7, "name": "left"}
        })],
        "the wire format is the existing query: a value, its settings and no action"
    );
    assert_eq!(root.count("invoke"), 0);
}

#[test]
fn the_value_settings_get_their_defaults_before_the_plugin_sees_them() {
    let root = Root::new();
    let registry = install(&root, true);
    query_value(&registry, &gauge(json!({}))).unwrap();
    assert_eq!(root.requests()[0]["settings"], json!({"zone": 1}));
}

#[test]
fn two_bindings_of_one_value_send_their_own_settings() {
    let root = Root::new();
    let registry = install(&root, true);
    let first = query_value(&registry, &gauge(json!({"zone": 3}))).unwrap();
    let second = query_value(&registry, &gauge(json!({"zone": 8}))).unwrap();
    assert_eq!(
        (first.headline.as_str(), second.headline.as_str()),
        ("Zone 3", "Zone 8")
    );
    let sent: Vec<Value> = root
        .requests()
        .into_iter()
        .map(|request| request["settings"].clone())
        .collect();
    assert_eq!(sent, vec![json!({"zone": 3}), json!({"zone": 8})]);
    assert_eq!(root.count("invoke"), 0);
}

#[test]
fn settings_that_do_not_fit_the_value_are_refused_before_anything_runs() {
    let root = Root::new();
    let registry = install(&root, true);
    for bad in [
        json!({"unknown": 1}),
        json!({"zone": 10}),
        json!({"zone": -1}),
        json!({"zone": "3"}),
        json!({"zone": 1.5}),
        json!({"name": "far too long"}),
        json!({"name": 4}),
    ] {
        let result = query_value(&registry, &gauge(bad.clone()));
        assert!(
            matches!(result, Err(PluginError::InvalidSettings(_))),
            "{bad}: {result:?}"
        );
    }
    assert!(root.requests().is_empty(), "no process was started");
}

#[test]
fn only_a_declared_value_with_settings_is_standalone() {
    let root = Root::new();
    let registry = install(&root, true);
    for value in ["nope", "plain", "set", "show"] {
        let binding = PluginValueBinding::new("demo", value, Settings::new());
        let result = query_value(&registry, &binding);
        assert_eq!(
            result,
            Err(PluginError::UnknownValue {
                plugin: "demo".into(),
                value: value.into()
            }),
            "{value}"
        );
    }
    assert_eq!(
        PluginError::UnknownValue {
            plugin: "demo".into(),
            value: "plain".into()
        }
        .to_string(),
        "plugin `demo` has no standalone value `plain`"
    );
    assert!(root.requests().is_empty());
}

#[test]
fn a_disabled_or_missing_plugin_is_never_started() {
    let root = Root::new();
    let registry = install(&root, false);
    assert_eq!(
        query_value(&registry, &gauge(json!({}))),
        Err(PluginError::Disabled("demo".into()))
    );
    let ghost = PluginValueBinding::new("ghost", "gauge", Settings::new());
    assert_eq!(
        query_value(&registry, &ghost),
        Err(PluginError::Missing("ghost".into()))
    );
    assert!(root.requests().is_empty());
}

// ---- values reached through an action keep working -----------------------------------------

#[test]
fn an_actions_display_still_sends_the_actions_settings_not_the_values() {
    let root = Root::new();
    let registry = install(&root, true);
    let show = PluginBinding::new("demo", "show", Settings::new());
    let outcome = {
        let _guard = SPAWN_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        registry.query(&show, &options()).unwrap()
    };
    assert_eq!(outcome.headline, "Zone 2");
    assert_eq!(
        root.requests(),
        vec![json!({
            "protocol_version": 1, "type": "query", "request_id": "q-1",
            "value": "brightness", "settings": {"zone": 2}
        })]
    );
    // An action without a display is still refused before anything runs.
    let set = PluginBinding::new("demo", "set", Settings::new());
    assert_eq!(
        registry.query(&set, &options()),
        Err(PluginError::NoDisplay {
            plugin: "demo".into(),
            action: "set".into()
        })
    );
    assert_eq!(root.requests().len(), 1);
}

#[test]
fn query_display_asks_for_whichever_value_the_display_names() {
    let root = Root::new();
    let registry = install(&root, true);
    let run = |display: PluginDisplay| {
        let _guard = SPAWN_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        registry.query_display(&display, &options())
    };
    let by_action = run(PluginDisplay::Action(PluginBinding::new(
        "demo",
        "show",
        settings(json!({"zone": 4})),
    )))
    .unwrap();
    let by_value = run(PluginDisplay::Value(gauge(json!({"zone": 5})))).unwrap();
    assert_eq!(
        (by_action.headline.as_str(), by_value.headline.as_str()),
        ("Zone 4", "Zone 5")
    );
    let values: Vec<_> = root.requests().iter().map(|r| r["value"].clone()).collect();
    assert_eq!(values, vec![json!("brightness"), json!("gauge")]);
    assert_eq!(root.count("invoke"), 0);
    assert_eq!(PluginDisplay::from(gauge(json!({}))).plugin_id(), "demo");
    assert_eq!(
        PluginDisplay::from(PluginBinding::new("other", "show", Settings::new())).plugin_id(),
        "other"
    );
}

// ---- the stored binding --------------------------------------------------------------------

#[test]
fn a_value_binding_is_plain_data_checked_without_the_plugin() {
    assert!(gauge(json!({"zone": 7, "name": "x", "on": true}))
        .validate()
        .is_ok());
    for bad in [
        PluginValueBinding::new("Bad", "gauge", Settings::new()),
        PluginValueBinding::new("demo", "Bad Id", Settings::new()),
        PluginValueBinding::new("demo", "", Settings::new()),
        gauge(json!({"zone": 1.5})),
        gauge(json!({"nested": {"a": 1}})),
        gauge(json!({"Bad": 1})),
        gauge(json!({"text": "x".repeat(1025)})),
    ] {
        assert!(bad.validate().is_err(), "{bad:?}");
    }
    let many: serde_json::Map<String, Value> =
        (0..17).map(|i| (format!("f{i}"), json!(i))).collect();
    assert!(PluginValueBinding::new("demo", "gauge", many)
        .validate()
        .is_err());
    // Its stored JSON names the value, never an action, and rejects unknown keys.
    assert_eq!(
        serde_json::to_value(gauge(json!({"zone": 7}))).unwrap(),
        json!({"plugin_id": "demo", "value_id": "gauge", "settings": {"zone": 7}})
    );
    assert!(serde_json::from_value::<PluginValueBinding>(
        json!({"plugin_id": "demo", "value_id": "gauge", "action_id": "x"})
    )
    .is_err());
}

fn information(zone: u64) -> InformationBinding {
    InformationBinding::PluginValue {
        binding: gauge(json!({ "zone": zone })),
    }
}

#[test]
fn two_keys_keep_the_same_value_with_distinct_settings_and_no_action() {
    let root = Root::new();
    let mut store = LayerStore::open_at(&root.0).unwrap();
    store
        .set_information("Base", &Trigger::KeyPress(1), Some(information(3)))
        .unwrap();
    store
        .set_information("Base", &Trigger::KeyPress(2), Some(information(8)))
        .unwrap();
    store
        .set_information("Base", &Trigger::ZoneTap(1), Some(information(5)))
        .unwrap();
    store.persist().unwrap();
    let reloaded = LayerStore::open_at(&root.0).unwrap();
    assert!(reloaded.conflicts().is_empty() && reloaded.diagnostics().is_empty());
    for (trigger, zone) in [
        (Trigger::KeyPress(1), 3),
        (Trigger::KeyPress(2), 8),
        (Trigger::ZoneTap(1), 5),
    ] {
        assert_eq!(
            reloaded.information("Base", &trigger),
            Some(information(zone))
        );
        assert_eq!(reloaded.binding("Base", &trigger), None);
        assert_eq!(reloaded.info_source("Base", &trigger), None);
    }
    assert!(reloaded.info_sources().is_empty());
}

#[test]
fn a_standalone_value_is_stored_as_info2_and_a_plugin_action_display_keeps_its_row() {
    let root = Root::new();
    let mut store = LayerStore::open_at(&root.0).unwrap();
    store
        .set_information("Base", &Trigger::KeyPress(1), Some(information(3)))
        .unwrap();
    store
        .set_information(
            "Base",
            &Trigger::KeyPress(2),
            Some(InformationBinding::Plugin {
                binding: PluginBinding::new("demo", "show", settings(json!({"zone": 1}))),
            }),
        )
        .unwrap();
    store.persist().unwrap();
    let text = fs::read_to_string(root.0.join("layers.conf")).unwrap();
    let json_of = |row: &str| -> Value {
        let hex = row.rsplit('\t').next().unwrap();
        let bytes: Vec<u8> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect();
        serde_json::from_slice(&bytes).unwrap()
    };
    let rows: Vec<_> = text.lines().filter(|l| l.starts_with("info2\t")).collect();
    assert_eq!(rows.len(), 2, "{text}");
    assert_eq!(
        json_of(rows[0]),
        json!({"kind": "plugin_value",
               "binding": {"plugin_id": "demo", "value_id": "gauge", "settings": {"zone": 3}}})
    );
    assert_eq!(
        json_of(rows[1]),
        json!({"kind": "plugin",
               "binding": {"plugin_id": "demo", "action_id": "show", "settings": {"zone": 1}}}),
        "an information binding reached through an action is stored exactly as before"
    );
}

#[test]
fn an_invalid_value_binding_is_refused_and_leaves_the_store_unchanged() {
    let root = Root::new();
    let mut store = LayerStore::open_at(&root.0).unwrap();
    store
        .set_information("Base", &Trigger::KeyPress(1), Some(information(3)))
        .unwrap();
    for bad in [
        InformationBinding::PluginValue {
            binding: PluginValueBinding::new("Bad Id", "gauge", Settings::new()),
        },
        InformationBinding::PluginValue {
            binding: gauge(json!({"nested": [1]})),
        },
    ] {
        assert!(store
            .set_information("Base", &Trigger::KeyPress(1), Some(bad))
            .is_err());
        assert_eq!(
            store.information("Base", &Trigger::KeyPress(1)),
            Some(information(3))
        );
    }
    // Not a control that shows information.
    assert!(store
        .set_information("Base", &Trigger::KeyHold(1), Some(information(1)))
        .is_err());
    assert_eq!(store.information("Base", &Trigger::KeyHold(1)), None);
}

#[test]
fn a_row_of_an_information_kind_this_build_does_not_know_is_still_kept() {
    let root = Root::new();
    let mut store = LayerStore::open_at(&root.0).unwrap();
    store
        .set_information("Base", &Trigger::KeyPress(1), Some(information(3)))
        .unwrap();
    store.persist().unwrap();
    let path = root.0.join("layers.conf");
    // A newer build's kind, hex of {"kind":"plugin_value_v9","binding":{}}.
    let future: String =
        r#"{"kind":"plugin_value_v9","binding":{}}"#.bytes().map(|b| format!("{b:02x}")).collect();
    let mut text = fs::read_to_string(&path).unwrap();
    text.push_str(&format!("info2\t42617365\tk:2\t{future}\n"));
    fs::write(&path, text).unwrap();
    let reloaded = LayerStore::open_at(&root.0).unwrap();
    assert_eq!(
        reloaded.information("Base", &Trigger::KeyPress(1)),
        Some(information(3))
    );
    reloaded.persist().unwrap();
    let rewritten = fs::read_to_string(&path).unwrap();
    assert!(rewritten.contains(&future), "{rewritten}");
}
