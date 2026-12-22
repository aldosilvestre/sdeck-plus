//! Live plugin values: a value that refreshes on its own interval while a control shows it, and
//! a standalone value with its own settings. Nothing here needs a display: the refresh is driven
//! by an injected clock (`plugin_refresh_tick(now)`), answers are applied the way the window's
//! event loop applies them, and the queries run on the real query worker, either against the
//! `demo` fixture (`plugin_value_tests::ValuePlugin`, a `/bin/sh` script that logs every request)
//! or against an in-process stand-in that can be held open.
use super::plugin_value_tests::{bare_ui, composed, with_session, ValuePlugin};
use super::*;
use crate::feature_runtime::plugin_values::{Shown, ValueCatalog};
use crate::plugin_runtime::{
    spawn, spawn_queries_for_root, spawn_queries_with, PluginWorker, QueryRequest, QuerySender,
    Rejected, PERIODIC_LIMIT, QUERY_CAPACITY, QUEUE_CAPACITY,
};
use sdeck_plus::{
    features::FeatureAction,
    info::{Glyph, InfoSource, InfoValue, InformationBinding},
    plugins::{
        PluginBinding, PluginDisplay, PluginError, PluginValueBinding, QueryOutcome, Settings,
    },
};
use std::collections::{BTreeMap, BTreeSet};
use std::os::unix::fs::PermissionsExt;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use std::time::Instant;

const BOUND: Duration = Duration::from_secs(10);

fn seconds(n: u64) -> Duration {
    Duration::from_secs(n)
}

fn settings(zone: u64) -> Settings {
    serde_json::json!({ "zone": zone })
        .as_object()
        .cloned()
        .unwrap()
}

fn gauge(zone: u64) -> PluginValueBinding {
    PluginValueBinding::new("demo", "gauge", settings(zone))
}

fn steady(zone: u64) -> PluginValueBinding {
    PluginValueBinding::new("demo", "steady", settings(zone))
}

fn tick_action(zone: u64) -> PluginBinding {
    PluginBinding::new("demo", "tick", settings(zone))
}

fn value(binding: PluginValueBinding) -> Option<InformationBinding> {
    Some(InformationBinding::PluginValue { binding })
}

/// Shows `binding` as information on `key`, with no action.
fn show_value(artwork: &ArtworkUi, layer: &str, key: u8, binding: PluginValueBinding) {
    artwork
        .layers
        .borrow_mut()
        .set_information(layer, &Trigger::KeyPress(key), value(binding))
        .unwrap();
}

fn hub_over(plugin: &ValuePlugin) -> plugin_ui::PluginHub {
    let hub = plugin_ui::PluginHub::default();
    hub.load(plugin.0.clone());
    hub
}

/// What the app does with the hub's list when it changes (the listener of
/// `start_plugin_values`, minus the timer, which needs the GTK main loop).
fn follow(artwork: &ArtworkUi, hub: &plugin_ui::PluginHub) {
    artwork.set_plugin_displays(hub.display_actions());
    artwork.set_plugin_values(hub.value_catalog());
}

/// A scratch plugins folder whose `demo` plugin has `manifest` and a script that answers nothing
/// (a plugin that is only declared, never run).
struct Declared(std::path::PathBuf);

impl Declared {
    fn new(tag: &str, manifest: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("sdeck-declared-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dir = root.join("demo");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("manifest.json"), manifest).unwrap();
        std::fs::write(dir.join("run"), "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(dir.join("run"), std::fs::Permissions::from_mode(0o755)).unwrap();
        sdeck_plus::plugins::PluginRegistry::open(&root)
            .set_enabled("demo", true)
            .unwrap();
        Self(root)
    }
}

impl Drop for Declared {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

// ---- the stand-in query worker -------------------------------------------------------------

/// Everything an in-process query worker saw, and the gate that holds its answers.
struct Probe {
    /// `value:<id>` or `action:<id>` with the settings asked, oldest first.
    asked: Mutex<Vec<(String, serde_json::Value)>>,
    /// While set, answers are errors.
    fail: AtomicBool,
    gate: Mutex<Option<mpsc::Receiver<()>>>,
    started: Mutex<mpsc::Sender<()>>,
}

impl Probe {
    fn run(&self, name: String, settings: &Settings) -> Result<QueryOutcome, PluginError> {
        let number = {
            let mut asked = self.asked.lock().unwrap();
            asked.push((name.clone(), serde_json::Value::Object(settings.clone())));
            asked.len()
        };
        let _ = self.started.lock().unwrap().send(());
        if let Some(gate) = self.gate.lock().unwrap().as_ref() {
            let _ = gate.recv_timeout(BOUND);
        }
        if self.fail.load(Ordering::Acquire) {
            return Err(PluginError::Reported("offline".into()));
        }
        Ok(QueryOutcome {
            headline: format!("{name}#{number}"),
            detail: None,
            level: None,
        })
    }
}

/// A query worker whose answers are decided by the test. With `gated`, each query waits for a
/// message on `open` before it answers, so a query can be held outstanding.
struct Standin {
    probe: Arc<Probe>,
    events: mpsc::Receiver<MonitorEvent>,
    started: mpsc::Receiver<()>,
    open: mpsc::Sender<()>,
    sender: QuerySender,
    worker: PluginWorker,
}

impl Standin {
    fn new(gated: bool) -> Self {
        let (started_tx, started) = mpsc::channel();
        let (open, gate) = mpsc::channel();
        let probe = Arc::new(Probe {
            asked: Mutex::default(),
            fail: AtomicBool::new(false),
            gate: Mutex::new(gated.then_some(gate)),
            started: Mutex::new(started_tx),
        });
        let (results, events) = mpsc::channel();
        let (actions, values) = (probe.clone(), probe.clone());
        let (sender, worker) = spawn_queries_with(
            Box::new(move |binding, _| {
                actions.run(format!("action:{}", binding.action_id), &binding.settings)
            }),
            Box::new(move |binding, _| {
                values.run(format!("value:{}", binding.value_id), &binding.settings)
            }),
            results,
        )
        .unwrap();
        Self {
            probe,
            events,
            started,
            open,
            sender,
            worker,
        }
    }

    fn asked(&self) -> Vec<String> {
        self.probe
            .asked
            .lock()
            .unwrap()
            .iter()
            .map(|(name, settings)| format!("{name} {settings}"))
            .collect()
    }

    /// Applies one answer the way the window's event loop does.
    fn apply_next(&self, artwork: &ArtworkUi) {
        let MonitorEvent::PluginValue {
            layer,
            target,
            binding,
            result,
        } = self.events.recv_timeout(BOUND).expect("an answer")
        else {
            panic!("only answers are expected");
        };
        artwork.update_plugin_value(layer, target, binding, result);
    }

    /// Waits until the worker ran everything queued before this call and applies every answer.
    /// The worker answers in order, so a request of an unrelated page that is answered last
    /// proves nothing else waits.
    fn settle(&self, artwork: &ArtworkUi) {
        let request = QueryRequest {
            layer: "Barrier".into(),
            target: ArtworkTarget::Keypad(1),
            binding: PluginDisplay::Value(steady(9)),
        };
        self.sender.submit(request).unwrap();
        loop {
            let event = self.events.recv_timeout(BOUND).expect("an answer");
            let MonitorEvent::PluginValue {
                layer,
                target,
                binding,
                result,
            } = event
            else {
                panic!("only answers are expected");
            };
            let last = layer == "Barrier";
            artwork.update_plugin_value(layer, target, binding, result);
            if last {
                break;
            }
        }
    }

    fn wait_started(&self) {
        self.started.recv_timeout(BOUND).expect("a query started");
    }

    fn finish(mut self) {
        // Let a held query go so the worker can end.
        for _ in 0..=QUERY_CAPACITY {
            let _ = self.open.send(());
        }
        assert!(self.worker.shutdown());
    }
}

fn live(artwork: &ArtworkUi, standin: &Standin) {
    artwork.set_plugin_queries(standin.sender.clone());
    artwork.set_plugin_refresh_live(true);
}

// ---- what the plugins declare ---------------------------------------------------------------

#[test]
fn the_catalog_lists_only_enabled_standalone_values_and_the_refresh_of_what_they_show() {
    let plugin = ValuePlugin::new("catalog");
    let hub = hub_over(&plugin);
    assert_eq!(
        hub.value_catalog(),
        ValueCatalog::default(),
        "nothing is enabled yet"
    );
    plugin.enable();
    hub.rescan();
    let catalog = hub.value_catalog();
    let id = |name: &str| ("demo".to_owned(), name.to_owned());
    assert_eq!(
        catalog.standalone,
        BTreeSet::from([id("gauge"), id("steady")]),
        "a value without `settings` is reached only through an action"
    );
    assert_eq!(catalog.value_refresh.get(&id("gauge")), Some(&2));
    assert_eq!(catalog.value_refresh.get(&id("steady")), None);
    assert_eq!(
        catalog.action_refresh,
        BTreeMap::from([(id("tick"), 1)]),
        "the action that displays `ticker` refreshes at its interval; actions with other displays do not"
    );
    assert!(catalog.refreshes());
    hub.set_enabled("demo", false).unwrap();
    assert_eq!(hub.value_catalog(), ValueCatalog::default());
}

#[test]
fn plugins_that_declare_no_refresh_have_nothing_to_refresh() {
    let declared = Declared::new(
        "old",
        r#"{"id":"demo","version":"1.0.0","protocol_version":1,"name":"Demo","executable":"run",
            "values":[{"id":"level","label":"Level"}],
            "actions":[{"id":"show","name":"Show","controls":["key"],"display":"level"}]}"#,
    );
    let hub = plugin_ui::PluginHub::default();
    hub.load(declared.0.clone());
    let catalog = hub.value_catalog();
    assert_eq!(catalog, ValueCatalog::default());
    assert!(!catalog.refreshes());
    assert_eq!(
        hub.display_actions(),
        BTreeSet::from([("demo".to_owned(), "show".to_owned())])
    );
}

// ---- standalone values on controls ----------------------------------------------------------

#[test]
fn standalone_values_show_on_their_controls_with_the_settings_of_each_control() {
    let plugin = ValuePlugin::new("targets");
    plugin.enable();
    let (root, artwork, _hardware) = bare_ui("live-targets");
    show_value(&artwork, "Base", 1, gauge(3));
    show_value(&artwork, "Base", 2, gauge(8));
    artwork
        .layers
        .borrow_mut()
        .set_information("Base", &Trigger::ZoneTap(1), value(steady(5)))
        .unwrap();
    assert!(
        artwork.shown_targets("Base").is_empty(),
        "no plugin is known yet"
    );
    follow(&artwork, &hub_over(&plugin));
    assert_eq!(
        artwork.shown_targets("Base"),
        vec![
            (ArtworkTarget::Keypad(1), Shown::PluginValue(gauge(3))),
            (ArtworkTarget::Keypad(2), Shown::PluginValue(gauge(8))),
            (ArtworkTarget::EncoderZone(1), Shown::PluginValue(steady(5))),
        ]
    );
    assert_eq!(
        artwork.plugin_targets("Base"),
        vec![],
        "plugin_targets lists only the values of actions"
    );
    for key in [1, 2] {
        assert_eq!(
            artwork
                .layers
                .borrow()
                .binding("Base", &Trigger::KeyPress(key)),
            None,
            "no action exists for an information-only value"
        );
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_value_that_a_plugin_no_longer_offers_on_its_own_is_kept_but_never_shown_or_asked() {
    let plugin = ValuePlugin::new("not-standalone");
    plugin.enable();
    let (root, artwork, hardware) = bare_ui("live-not-standalone");
    // `ticker` has no settings, so it is reached only through an action's display.
    show_value(
        &artwork,
        "Base",
        1,
        PluginValueBinding::new("demo", "ticker", Settings::new()),
    );
    follow(&artwork, &hub_over(&plugin));
    assert!(artwork.shown_targets("Base").is_empty());
    artwork.update_plugin_value(
        "Base".into(),
        ArtworkTarget::Keypad(1),
        PluginValueBinding::new("demo", "ticker", Settings::new()),
        Ok(QueryOutcome {
            headline: "1".into(),
            detail: None,
            level: None,
        }),
    );
    assert!(composed(&hardware).is_empty());
    assert!(artwork
        .layers
        .borrow()
        .information("Base", &Trigger::KeyPress(1))
        .is_some());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_standalone_value_is_drawn_on_its_key_from_its_answer_and_an_action_display_wins_nothing_over_it(
) {
    let plugin = ValuePlugin::new("drawn");
    plugin.enable();
    let (root, artwork, hardware) = bare_ui("live-drawn");
    // Key 1 has an action that displays another value, and a standalone value chosen on top: the
    // explicit information choice is what the key shows.
    artwork
        .layers
        .borrow_mut()
        .bind(
            "Base",
            Trigger::KeyPress(1),
            Action::Feature(FeatureAction::Plugin(tick_action(1))),
        )
        .unwrap();
    show_value(&artwork, "Base", 1, gauge(4));
    follow(&artwork, &hub_over(&plugin));
    assert_eq!(
        artwork.shown_targets("Base"),
        vec![(ArtworkTarget::Keypad(1), Shown::PluginValue(gauge(4)))]
    );
    artwork.update_plugin_value(
        "Base".into(),
        ArtworkTarget::Keypad(1),
        gauge(4),
        Ok(QueryOutcome {
            headline: "Gauge 4".into(),
            detail: Some("zone four".into()),
            level: Some(4),
        }),
    );
    assert_eq!(
        composed(&hardware),
        vec![(
            ArtworkTarget::Keypad(1),
            InfoValue {
                level: Some(4),
                detail: "zone four".into(),
                ..InfoValue::text(Glyph::None, "Gauge 4")
            }
        )]
    );
    // An answer for the action's value (the control no longer shows it) is dropped.
    artwork.update_plugin_value(
        "Base".into(),
        ArtworkTarget::Keypad(1),
        tick_action(1),
        Ok(QueryOutcome {
            headline: "tick".into(),
            detail: None,
            level: None,
        }),
    );
    assert!(composed(&hardware).is_empty());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn built_in_information_on_a_key_is_untouched_by_the_plugin_values() {
    let plugin = ValuePlugin::new("builtin");
    plugin.enable();
    let (root, artwork, _hardware) = bare_ui("live-builtin");
    artwork
        .layers
        .borrow_mut()
        .set_info("Base", &Trigger::KeyPress(1), Some(InfoSource::Clock))
        .unwrap();
    show_value(&artwork, "Base", 2, gauge(1));
    follow(&artwork, &hub_over(&plugin));
    assert_eq!(
        artwork.shown_targets("Base"),
        vec![
            (ArtworkTarget::Keypad(1), Shown::Info(InfoSource::Clock)),
            (ArtworkTarget::Keypad(2), Shown::PluginValue(gauge(1))),
        ]
    );
    std::fs::remove_dir_all(root).unwrap();
}

// ---- the plugin is really asked: the demo script, the real worker --------------------------

/// A real query worker over the demo plugin's folder, answers applied by the test.
struct Live {
    events: mpsc::Receiver<MonitorEvent>,
    worker: PluginWorker,
}

impl Live {
    fn start(artwork: &ArtworkUi, plugin: &ValuePlugin) -> Self {
        let (results, events) = mpsc::channel();
        let (sender, worker) = spawn_queries_for_root(plugin.0.clone(), results).unwrap();
        artwork.set_plugin_queries(sender);
        artwork.set_plugin_refresh_live(true);
        Self { events, worker }
    }

    fn apply(&self, artwork: &ArtworkUi, answers: usize) {
        for _ in 0..answers {
            let MonitorEvent::PluginValue {
                layer,
                target,
                binding,
                result,
            } = self.events.recv_timeout(BOUND).expect("an answer")
            else {
                panic!("only answers are expected");
            };
            artwork.update_plugin_value(layer, target, binding, result);
        }
    }

    fn finish(mut self) {
        assert!(self.worker.shutdown());
    }
}

#[test]
fn a_value_that_refreshes_is_asked_again_while_it_is_visible_and_nothing_is_ever_invoked() {
    let plugin = ValuePlugin::new("refresh-live");
    plugin.enable();
    let (root, artwork, hardware) = bare_ui("live-refresh");
    show_value(&artwork, "Base", 1, gauge(3));
    show_value(&artwork, "Base", 2, gauge(8));
    follow(&artwork, &hub_over(&plugin));
    let live = Live::start(&artwork, &plugin);
    let t0 = Instant::now();
    artwork.request_plugin_values_at("Base", None, t0);
    live.apply(&artwork, 2);
    assert_eq!(plugin.calls("query"), 2);
    let heads: Vec<_> = composed(&hardware)
        .into_iter()
        .map(|(target, value)| (target, value.headline))
        .collect();
    assert!(
        heads.contains(&(ArtworkTarget::Keypad(1), "gauge 3".into()))
            && heads.contains(&(ArtworkTarget::Keypad(2), "gauge 8".into())),
        "{heads:?}"
    );
    // `gauge` refreshes every 2 s: one second later nothing is asked, at two seconds both are.
    artwork.plugin_refresh_tick(t0 + seconds(1));
    artwork.plugin_refresh_tick(t0 + Duration::from_millis(1999));
    assert_eq!(plugin.calls("query"), 2);
    artwork.plugin_refresh_tick(t0 + seconds(2));
    live.apply(&artwork, 2);
    assert_eq!(plugin.calls("query"), 4);
    artwork.plugin_refresh_tick(t0 + seconds(3));
    assert_eq!(
        plugin.calls("query"),
        4,
        "the interval counts from the last query"
    );
    artwork.plugin_refresh_tick(t0 + seconds(4));
    live.apply(&artwork, 2);
    let requests = plugin.requests();
    assert_eq!(requests.len(), 6);
    for request in &requests {
        assert_eq!(request["type"], "query");
        assert_eq!(request["value"], "gauge", "{request}");
        assert!(request.get("action").is_none());
    }
    let zones: BTreeSet<u64> = requests
        .iter()
        .map(|request| request["settings"]["zone"].as_u64().unwrap())
        .collect();
    assert_eq!(
        zones,
        BTreeSet::from([3, 8]),
        "each key sends its own settings"
    );
    assert_eq!(plugin.calls("invoke"), 0, "no action ran at any time");
    live.finish();
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn an_action_that_displays_a_refreshing_value_refreshes_with_the_actions_settings() {
    let plugin = ValuePlugin::new("refresh-action");
    plugin.enable();
    let (root, artwork, _hardware) = bare_ui("live-refresh-action");
    artwork
        .layers
        .borrow_mut()
        .bind(
            "Base",
            Trigger::KeyPress(1),
            Action::Feature(FeatureAction::Plugin(tick_action(6))),
        )
        .unwrap();
    follow(&artwork, &hub_over(&plugin));
    let live = Live::start(&artwork, &plugin);
    let t0 = Instant::now();
    artwork.request_plugin_values_at("Base", None, t0);
    live.apply(&artwork, 1);
    artwork.plugin_refresh_tick(t0 + seconds(1));
    live.apply(&artwork, 1);
    let requests = plugin.requests();
    assert_eq!(requests.len(), 2, "{requests:?}");
    for request in &requests {
        assert_eq!(request["value"], "ticker");
        assert_eq!(request["settings"], serde_json::json!({"zone": 6}));
    }
    assert_eq!(plugin.calls("invoke"), 0);
    live.finish();
    std::fs::remove_dir_all(root).unwrap();
}

// ---- without refresh_seconds nothing changes ------------------------------------------------

#[test]
fn a_value_without_refresh_seconds_is_asked_only_when_shown_or_after_its_plugin_ran_an_action() {
    let plugin = ValuePlugin::new("no-refresh");
    plugin.enable();
    let (root, artwork, _hardware) = bare_ui("live-no-refresh");
    show_value(&artwork, "Base", 1, steady(2));
    artwork
        .layers
        .borrow_mut()
        .bind(
            "Base",
            Trigger::KeyPress(2),
            Action::Feature(FeatureAction::Plugin(PluginBinding::new(
                "demo",
                "show",
                settings(1),
            ))),
        )
        .unwrap();
    follow(&artwork, &hub_over(&plugin));
    let standin = Standin::new(false);
    live(&artwork, &standin);
    let t0 = Instant::now();
    artwork.request_plugin_values_at("Base", None, t0);
    standin.settle(&artwork);
    assert_eq!(
        standin.asked(),
        vec![
            r#"value:steady {"zone":2}"#,
            r#"action:show {"zone":1}"#,
            r#"value:steady {"zone":9}"#,
        ],
        "shown once each (and the barrier that proves the queue is empty)"
    );
    for hours in 1..=3 {
        artwork.plugin_refresh_tick(t0 + Duration::from_secs(3600 * hours));
    }
    standin.settle(&artwork);
    assert_eq!(standin.asked().len(), 4, "only the barrier again");
    // A finished action of that plugin asks again, one of another plugin asks nobody.
    artwork.plugin_finished("other");
    standin.settle(&artwork);
    assert_eq!(standin.asked().len(), 5);
    artwork.plugin_finished("demo");
    standin.settle(&artwork);
    assert_eq!(standin.asked().len(), 8, "both controls and the barrier");
    standin.finish();
    std::fs::remove_dir_all(root).unwrap();
}

// ---- when the refresh stops -----------------------------------------------------------------

#[test]
fn a_page_change_stops_the_refresh_of_the_page_that_was_left() {
    let plugin = ValuePlugin::new("page");
    plugin.enable();
    let (root, artwork, _hardware) = bare_ui("live-page");
    show_value(&artwork, "Base", 1, gauge(1));
    show_value(&artwork, "Studio", 2, gauge(2));
    follow(&artwork, &hub_over(&plugin));
    let standin = Standin::new(false);
    live(&artwork, &standin);
    let t0 = Instant::now();
    artwork.request_plugin_values_at("Base", None, t0);
    standin.settle(&artwork);
    assert_eq!(standin.asked().len(), 2, "key 1 and the barrier");
    assert!(artwork.layers.borrow_mut().select("Studio"));
    // The page that was left is not asked, the new one is seeded at its first tick and asked
    // one interval later; coming back is the page being shown again, which asks at once.
    artwork.plugin_refresh_tick(t0 + seconds(2));
    standin.settle(&artwork);
    assert_eq!(standin.asked().len(), 3, "only the barrier");
    artwork.plugin_refresh_tick(t0 + seconds(4));
    standin.settle(&artwork);
    assert_eq!(
        standin.asked().last().map(String::as_str),
        Some(r#"value:steady {"zone":9}"#)
    );
    assert_eq!(
        standin.asked()[3],
        r#"value:gauge {"zone":2}"#,
        "the Studio key, one interval after it was first seen"
    );
    assert!(artwork.layers.borrow_mut().select("Base"));
    artwork.plugin_refresh_tick(t0 + seconds(5));
    standin.settle(&artwork);
    assert_eq!(
        standin.asked().len(),
        6,
        "key 2 is not asked on Base, key 1 is scheduled afresh: only the barrier"
    );
    standin.finish();
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_control_showing_the_same_value_on_two_pages_is_scheduled_afresh_when_its_page_returns() {
    let plugin = ValuePlugin::new("two-pages");
    plugin.enable();
    let (root, artwork, _hardware) = bare_ui("live-two-pages");
    show_value(&artwork, "Base", 1, gauge(1));
    show_value(&artwork, "Studio", 1, gauge(1));
    follow(&artwork, &hub_over(&plugin));
    let standin = Standin::new(false);
    live(&artwork, &standin);
    let t0 = Instant::now();
    artwork.request_plugin_values_at("Base", None, t0);
    standin.settle(&artwork);
    assert_eq!(standin.asked().len(), 2, "key 1 and the barrier");
    // A tick on the other page forgets what Base had scheduled, even for the same control and
    // value; coming back is a first sight, so nothing is asked before a whole interval passed.
    assert!(artwork.layers.borrow_mut().select("Studio"));
    artwork.plugin_refresh_tick(t0 + seconds(1));
    assert!(artwork.layers.borrow_mut().select("Base"));
    artwork.plugin_refresh_tick(t0 + seconds(10));
    standin.settle(&artwork);
    assert_eq!(standin.asked().len(), 3, "only the barrier");
    artwork.plugin_refresh_tick(t0 + seconds(12));
    standin.settle(&artwork);
    assert_eq!(standin.asked()[3], r#"value:gauge {"zone":1}"#);
    standin.finish();
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn removing_the_binding_or_changing_what_a_control_shows_stops_or_restarts_its_refresh() {
    let plugin = ValuePlugin::new("binding");
    plugin.enable();
    let (root, artwork, _hardware) = bare_ui("live-binding");
    show_value(&artwork, "Base", 1, gauge(1));
    follow(&artwork, &hub_over(&plugin));
    let standin = Standin::new(false);
    live(&artwork, &standin);
    let t0 = Instant::now();
    artwork.request_plugin_values_at("Base", None, t0);
    standin.settle(&artwork);
    assert_eq!(standin.asked().len(), 2);
    // Another setting is another binding: its first tick only schedules it afresh.
    show_value(&artwork, "Base", 1, gauge(5));
    artwork.plugin_refresh_tick(t0 + seconds(2));
    standin.settle(&artwork);
    assert_eq!(standin.asked().len(), 3, "only the barrier");
    artwork.plugin_refresh_tick(t0 + seconds(4));
    standin.settle(&artwork);
    assert_eq!(standin.asked()[3], r#"value:gauge {"zone":5}"#);
    // The binding is removed: nothing is asked any more.
    artwork
        .layers
        .borrow_mut()
        .set_information("Base", &Trigger::KeyPress(1), None)
        .unwrap();
    let before = standin.asked().len();
    for step in 1..=5 {
        artwork.plugin_refresh_tick(t0 + seconds(4 + 2 * step));
    }
    standin.settle(&artwork);
    assert_eq!(standin.asked().len(), before + 1, "only the barrier");
    standin.finish();
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn disabling_or_removing_the_plugin_stops_the_refresh_without_starting_it() {
    for remove in [false, true] {
        let plugin = ValuePlugin::new(if remove { "removed" } else { "disabled" });
        plugin.enable();
        let (root, artwork, _hardware) = bare_ui("live-plugin-gone");
        show_value(&artwork, "Base", 1, gauge(1));
        let hub = hub_over(&plugin);
        follow(&artwork, &hub);
        let live = Live::start(&artwork, &plugin);
        let t0 = Instant::now();
        artwork.request_plugin_values_at("Base", None, t0);
        live.apply(&artwork, 1);
        assert_eq!(plugin.calls("query"), 1);
        if remove {
            std::fs::remove_dir_all(plugin.0.join("demo")).unwrap();
            hub.rescan();
            artwork.forget_plugin_values("demo");
        } else {
            hub.set_enabled("demo", false).unwrap();
        }
        follow(&artwork, &hub);
        for step in 1..=3 {
            artwork.plugin_refresh_tick(t0 + seconds(2 * step));
        }
        assert!(
            live.events
                .recv_timeout(Duration::from_millis(300))
                .is_err(),
            "nothing was asked, so nothing answered"
        );
        if !remove {
            assert_eq!(plugin.calls("query"), 1, "the plugin was not started again");
            // Enabling it again shows the value once more, at once, and refreshing resumes.
            hub.set_enabled("demo", true).unwrap();
            follow(&artwork, &hub);
            let t1 = t0 + seconds(60);
            artwork.request_plugin_values_at("Base", None, t1);
            live.apply(&artwork, 1);
            artwork.plugin_refresh_tick(t1 + seconds(2));
            live.apply(&artwork, 1);
            assert_eq!(plugin.calls("query"), 3);
        }
        live.finish();
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[test]
fn nothing_is_refreshed_without_a_connected_device_and_it_resumes_when_one_connects() {
    let plugin = ValuePlugin::new("device");
    plugin.enable();
    let (root, artwork, _hardware) = bare_ui("live-device");
    show_value(&artwork, "Base", 1, gauge(1));
    follow(&artwork, &hub_over(&plugin));
    let standin = Standin::new(false);
    live(&artwork, &standin);
    let t0 = Instant::now();
    artwork.request_plugin_values_at("Base", None, t0);
    artwork.set_plugin_refresh_live(false);
    standin.settle(&artwork);
    assert_eq!(standin.asked().len(), 2);
    for step in 1..=3 {
        artwork.plugin_refresh_tick(t0 + seconds(2 * step));
    }
    standin.settle(&artwork);
    assert_eq!(standin.asked().len(), 3, "only the barrier");
    // A device connects: the session resends its picture, which asks at once, then ticks go on.
    artwork.set_plugin_refresh_live(true);
    let t1 = t0 + seconds(100);
    artwork.request_plugin_values_at("Base", None, t1);
    standin.settle(&artwork);
    artwork.plugin_refresh_tick(t1 + seconds(1));
    artwork.plugin_refresh_tick(t1 + seconds(2));
    standin.settle(&artwork);
    assert_eq!(
        standin
            .asked()
            .iter()
            .filter(|a| a.starts_with("value:gauge"))
            .count(),
        3,
        "{:?}",
        standin.asked()
    );
    standin.finish();
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn once_the_session_has_ended_a_tick_asks_nobody_and_does_not_fail() {
    let plugin = ValuePlugin::new("ended");
    plugin.enable();
    let (root, artwork, _hardware) = bare_ui("live-ended");
    show_value(&artwork, "Base", 1, gauge(1));
    follow(&artwork, &hub_over(&plugin));
    let mut standin = Standin::new(false);
    live(&artwork, &standin);
    let t0 = Instant::now();
    assert!(standin.worker.shutdown());
    assert!(standin.sender.is_stopped());
    artwork.plugin_refresh_tick(t0 + seconds(10));
    artwork.plugin_refresh_tick(t0 + seconds(20));
    assert!(standin.asked().is_empty());
    assert_eq!(standin.sender.waiting(), 0);
    std::fs::remove_dir_all(root).unwrap();
}

// ---- presses are never starved --------------------------------------------------------------

#[test]
fn a_control_is_never_asked_again_while_its_previous_query_is_outstanding() {
    let plugin = ValuePlugin::new("outstanding");
    plugin.enable();
    let (root, artwork, _hardware) = bare_ui("live-outstanding");
    show_value(&artwork, "Base", 1, gauge(1));
    show_value(&artwork, "Base", 2, gauge(2));
    follow(&artwork, &hub_over(&plugin));
    let standin = Standin::new(true);
    live(&artwork, &standin);
    let t0 = Instant::now();
    artwork.request_plugin_values_at("Base", None, t0);
    standin.wait_started();
    // Key 1's query is running and held; key 2's waits behind it.
    assert_eq!(standin.asked().len(), 1);
    assert_eq!(standin.sender.waiting(), 1);
    for step in 1..=10 {
        artwork.plugin_refresh_tick(t0 + seconds(2 * step));
    }
    assert_eq!(standin.asked().len(), 1, "no second query started");
    assert_eq!(
        standin.sender.waiting(),
        1,
        "and none was queued behind the held ones"
    );
    // Both answers arrive; the next tick asks each control once.
    standin.open.send(()).unwrap();
    standin.apply_next(&artwork);
    standin.open.send(()).unwrap();
    standin.apply_next(&artwork);
    artwork.plugin_refresh_tick(t0 + seconds(22));
    standin.open.send(()).unwrap();
    standin.apply_next(&artwork);
    standin.open.send(()).unwrap();
    standin.apply_next(&artwork);
    assert_eq!(standin.asked().len(), 4, "{:?}", standin.asked());
    standin.finish();
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_busy_query_queue_skips_the_tick_instead_of_piling_up_and_presses_still_run() {
    let plugin = ValuePlugin::new("busy");
    plugin.enable();
    let (root, artwork, _hardware) = bare_ui("live-busy");
    for key in 1..=8 {
        show_value(&artwork, "Base", key, gauge(u64::from(key)));
    }
    follow(&artwork, &hub_over(&plugin));
    let standin = Standin::new(true);
    live(&artwork, &standin);
    // Hold the worker on one query and fill the queue up to the periodic limit with queries the
    // app asked for on other grounds (a page change, a finished action).
    let on_demand = |n: usize| QueryRequest {
        layer: format!("Elsewhere {n}"),
        target: ArtworkTarget::Keypad(1),
        binding: PluginDisplay::Value(steady(1)),
    };
    standin.sender.submit(on_demand(0)).unwrap();
    standin.wait_started();
    for n in 1..=PERIODIC_LIMIT {
        standin.sender.submit(on_demand(n)).unwrap();
    }
    assert_eq!(standin.sender.waiting(), PERIODIC_LIMIT);
    assert_eq!(
        standin.sender.submit_periodic(on_demand(1_000)),
        Err(Rejected::Busy),
        "a periodic query is not admitted into a queue that is half full"
    );
    // Eight controls come due on every tick, none of them has a query outstanding: the busy
    // queue refuses each one, and nothing piles up however many ticks pass.
    let t0 = Instant::now();
    artwork.plugin_refresh_tick(t0);
    for step in 1..=20 {
        artwork.plugin_refresh_tick(t0 + seconds(2 * step));
    }
    assert_eq!(
        standin.sender.waiting(),
        PERIODIC_LIMIT,
        "no tick queued a query"
    );
    assert_eq!(standin.asked().len(), 1);

    // A press is another worker with another queue: all of its queue is admitted and it runs
    // while every query is held.
    let (results, events) = mpsc::channel();
    let (press, mut presses) = spawn(
        Box::new(|_, _| {
            Ok(sdeck_plus::plugins::InvokeOutcome {
                request_id: String::new(),
                message: Some("done".into()),
                diagnostics: String::new(),
            })
        }),
        results,
    )
    .unwrap();
    for _ in 0..QUEUE_CAPACITY {
        press
            .submit(&PluginBinding::new("demo", "plain", Settings::new()))
            .unwrap();
    }
    let mut finished = 0;
    while finished < QUEUE_CAPACITY {
        if let MonitorEvent::PluginFinished { .. } = events.recv_timeout(BOUND).unwrap() {
            finished += 1;
        }
    }
    assert!(presses.shutdown());

    // The queue drains (the held query and the 32 behind it, then what comes next); the next
    // tick asks every control once.
    for _ in 0..2 * QUERY_CAPACITY {
        standin.open.send(()).unwrap();
    }
    standin.settle(&artwork);
    let before = standin.asked().len();
    artwork.plugin_refresh_tick(t0 + seconds(42));
    standin.settle(&artwork);
    let asked = standin.asked();
    assert_eq!(
        asked[before..]
            .iter()
            .filter(|ask| ask.starts_with("value:gauge"))
            .count(),
        8,
        "{asked:?}"
    );
    standin.finish();
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_request_covered_by_an_identical_one_already_waiting_never_leaves_its_control_outstanding() {
    let plugin = ValuePlugin::new("covered");
    plugin.enable();
    let (root, artwork, _hardware) = bare_ui("live-covered");
    show_value(&artwork, "Base", 1, gauge(1));
    follow(&artwork, &hub_over(&plugin));
    let standin = Standin::new(true);
    live(&artwork, &standin);
    // The worker is busy, so the page is asked for twice while its first request still waits
    // (a page change right before an action of the plugin finished): the second is covered by
    // the first and adds no answer.
    standin
        .sender
        .submit(QueryRequest {
            layer: "Elsewhere".into(),
            target: ArtworkTarget::Keypad(1),
            binding: PluginDisplay::Value(steady(1)),
        })
        .unwrap();
    standin.wait_started();
    let t0 = Instant::now();
    artwork.request_plugin_values_at("Base", None, t0);
    artwork.request_plugin_values_at("Base", None, t0);
    assert_eq!(
        standin.sender.waiting(),
        1,
        "one request for the key, not two"
    );
    for _ in 0..2 {
        standin.open.send(()).unwrap();
        standin.apply_next(&artwork);
    }
    assert_eq!(standin.asked().len(), 2);
    // One answer settled the control: the next tick asks it again.
    artwork.plugin_refresh_tick(t0 + seconds(2));
    standin.open.send(()).unwrap();
    standin.apply_next(&artwork);
    assert_eq!(
        standin.asked()[2],
        r#"value:gauge {"zone":1}"#,
        "{:?}",
        standin.asked()
    );
    standin.finish();
    std::fs::remove_dir_all(root).unwrap();
}

// ---- failures -------------------------------------------------------------------------------

#[test]
fn a_failed_query_shows_the_unavailable_picture_and_is_asked_again_only_at_the_next_tick() {
    let plugin = ValuePlugin::new("failure");
    plugin.enable();
    let (root, artwork, hardware) = bare_ui("live-failure");
    show_value(&artwork, "Base", 1, gauge(1));
    follow(&artwork, &hub_over(&plugin));
    let standin = Standin::new(false);
    live(&artwork, &standin);
    standin.probe.fail.store(true, Ordering::Release);
    let t0 = Instant::now();
    artwork.request_plugin_values_at("Base", None, t0);
    standin.settle(&artwork);
    assert_eq!(
        standin.asked().len(),
        2,
        "the key and the barrier: no retry on the spot"
    );
    let unavailable = InfoValue {
        inactive: true,
        ..InfoValue::text(Glyph::None, "--")
    };
    assert_eq!(
        composed(&hardware).last(),
        Some(&(ArtworkTarget::Keypad(1), unavailable.clone()))
    );
    artwork.plugin_refresh_tick(t0 + Duration::from_millis(1999));
    standin.settle(&artwork);
    assert_eq!(standin.asked().len(), 3, "still only the barrier");
    // The plugin recovers: the next tick draws its value.
    standin.probe.fail.store(false, Ordering::Release);
    artwork.plugin_refresh_tick(t0 + seconds(2));
    standin.settle(&artwork);
    assert_eq!(
        composed(&hardware)
            .last()
            .map(|(_, value)| value.headline.clone()),
        Some("value:gauge#4".to_owned())
    );
    standin.finish();
    std::fs::remove_dir_all(root).unwrap();
}

// ---- the window: the Binding editor and the refresh timer (need a display) ------------------

#[test]
fn the_information_selector_lists_standalone_values_after_the_displays_and_keeps_each_keys_settings(
) {
    run_gtk_test(|| {
        with_session(
            "live-editor",
            true,
            |_| {},
            |session| {
                let ui = &session.binding_ui;
                let editor = &ui.info_plugin_editor;
                ui.select_control(ControlKind::Button, Some(1), true)
                    .unwrap();
                ui.info_toggle.set_active(true);
                ui.info_kind.set_selected(1);
                assert_eq!(
                    editor.action_labels(),
                    [
                        "Show level",
                        "Show status",
                        "Show ticker",
                        "Gauge",
                        "Steady"
                    ],
                    "the displays of actions keep their place; values that stand alone follow"
                );
                // Key 1 shows the gauge with zone 3, key 2 the same value with zone 8.
                for (key, zone) in [(1, 3), (2, 8)] {
                    ui.select_control(ControlKind::Button, Some(key), true)
                        .unwrap();
                    ui.load_selected_binding(&session.layers);
                    ui.info_toggle.set_active(true);
                    ui.info_kind.set_selected(1);
                    editor.select_value("demo", "gauge");
                    editor.set_integer("zone", zone);
                    let info = ui.info_from_widgets().unwrap();
                    assert_eq!(
                        info,
                        Some(sdeck_plus::layers::DisplayBinding::PluginValue(gauge(
                            zone as u64
                        )))
                    );
                    session
                        .layers
                        .borrow_mut()
                        .set_display("Base", &Trigger::KeyPress(key), info)
                        .unwrap();
                }
                // Reading each key back shows its own settings.
                for (key, zone) in [(1, 3), (2, 8)] {
                    ui.select_control(ControlKind::Button, Some(key), true)
                        .unwrap();
                    ui.load_selected_binding(&session.layers);
                    assert_eq!(ui.info_kind.selected(), 1);
                    assert_eq!(
                        ui.info_from_widgets().unwrap(),
                        Some(sdeck_plus::layers::DisplayBinding::PluginValue(gauge(
                            zone as u64
                        )))
                    );
                    assert_eq!(
                        session
                            .layers
                            .borrow()
                            .binding("Base", &Trigger::KeyPress(key)),
                        None,
                        "no action was needed"
                    );
                }
                // An action's display is still chosen and saved as before.
                ui.select_control(ControlKind::Button, Some(3), true)
                    .unwrap();
                ui.load_selected_binding(&session.layers);
                ui.info_toggle.set_active(true);
                ui.info_kind.set_selected(1);
                editor.select("demo", "show");
                assert_eq!(
                    ui.info_from_widgets().unwrap(),
                    Some(sdeck_plus::layers::DisplayBinding::Plugin(
                        sdeck_plus::plugins::PluginBinding::new("demo", "show", settings(1))
                    ))
                );
                assert_eq!(session.plugin.calls("invoke"), 0);
            },
        )
    });
}

#[test]
fn a_saved_value_the_plugin_stopped_offering_is_kept_and_named_in_the_editor() {
    run_gtk_test(|| {
        with_session(
            "live-editor-gone",
            true,
            |layers| {
                layers
                    .set_information(
                        "Base",
                        &Trigger::KeyPress(1),
                        value(PluginValueBinding::new("demo", "retired", settings(1))),
                    )
                    .unwrap();
            },
            |session| {
                let ui = &session.binding_ui;
                ui.select_control(ControlKind::Button, Some(1), true)
                    .unwrap();
                ui.load_selected_binding(&session.layers);
                assert_eq!(ui.info_kind.selected(), 1);
                let editor = &ui.info_plugin_editor;
                assert!(
                    editor.notice().contains("demo/retired"),
                    "{}",
                    editor.notice()
                );
                assert_eq!(
                    ui.info_from_widgets().unwrap(),
                    Some(sdeck_plus::layers::DisplayBinding::PluginValue(
                        PluginValueBinding::new("demo", "retired", settings(1))
                    )),
                    "what the plugin no longer offers is kept verbatim until another choice"
                );
            },
        )
    });
}

#[test]
fn the_session_asks_a_refreshing_value_again_from_its_timer_and_stops_with_its_plugin() {
    run_gtk_test(|| {
        with_session(
            "live-timer",
            true,
            |layers| {
                layers
                    .set_information("Base", &Trigger::KeyPress(1), value(gauge(3)))
                    .unwrap();
                layers
                    .set_information("Base", &Trigger::KeyPress(2), value(steady(7)))
                    .unwrap();
            },
            |session| {
                let (first, second) = (ArtworkTarget::Keypad(1), ArtworkTarget::Keypad(2));
                assert_eq!(
                    session.latest(first).map(|value| value.headline),
                    Some("...".into()),
                    "the placeholder comes first"
                );
                session.await_headline(first, "gauge 3");
                session.await_headline(second, "steady 7");
                assert_eq!(session.plugin.calls("query"), 2);
                assert!(
                    session.artwork.plugin_refresh_timer_running(),
                    "a plugin that declares refresh_seconds has its timer"
                );
                // The refresh needs a connected device; the clock is the test's.
                session.artwork.set_plugin_refresh_live(true);
                session
                    .artwork
                    .plugin_refresh_tick(Instant::now() + seconds(3600));
                session
                    .artwork
                    .plugin_refresh_tick(Instant::now() + seconds(7200));
                let started = Instant::now();
                while session.plugin.calls("query") < 3 {
                    assert!(started.elapsed() < BOUND, "the gauge was not asked again");
                    glib::MainContext::default().iteration(false);
                }
                glib::MainContext::default().iteration(false);
                assert_eq!(
                    session
                        .plugin
                        .requests()
                        .iter()
                        .filter(|request| request["value"] == "steady")
                        .count(),
                    1,
                    "a value without refresh_seconds is not asked again"
                );
                assert_eq!(session.plugin.calls("invoke"), 0);
                // Disabling the plugin ends the refresh and its timer, and hides the value.
                session.hub.set_enabled("demo", false).unwrap();
                assert!(!session.artwork.plugin_refresh_timer_running());
                assert!(session.artwork.shown_targets("Base").is_empty());
                let asked = session.plugin.calls("query");
                session
                    .artwork
                    .plugin_refresh_tick(Instant::now() + seconds(10_800));
                assert_eq!(session.plugin.calls("query"), asked);
                // Enabling it again brings the timer and the values back.
                session.hub.set_enabled("demo", true).unwrap();
                assert!(session.artwork.plugin_refresh_timer_running());
                session.await_headline(first, "gauge 3");
            },
        )
    });
}

#[test]
fn the_action_editor_offers_actions_only_and_the_information_editor_offers_both() {
    run_gtk_test(|| {
        let plugin = ValuePlugin::new("live-action-editor");
        plugin.enable();
        let hub = hub_over(&plugin);
        let actions = plugin_ui::PluginEditor::new(&hub);
        let information = plugin_ui::PluginEditor::new_information(&hub);
        assert_eq!(
            actions.action_labels(),
            ["Show level", "Show status", "Show ticker", "Plain"],
            "every action of the plugin, in manifest order, and no value"
        );
        assert_eq!(
            information.action_labels(),
            [
                "Show level",
                "Show status",
                "Show ticker",
                "Gauge",
                "Steady"
            ]
        );
        // An action is still chosen, drafted and read back with its defaults.
        actions.select("demo", "show");
        assert_eq!(
            actions.binding(),
            Ok(PluginBinding::new("demo", "show", settings(1)))
        );
        let saved = PluginBinding::new("demo", "show", settings(7));
        actions.populate(&saved);
        assert_eq!(actions.binding(), Ok(saved));
        // Nothing the plugin no longer offers is dropped: it is kept as it was saved.
        let retired = PluginBinding::new("demo", "retired", settings(2));
        actions.populate(&retired);
        assert_eq!(actions.binding(), Ok(retired));
        information.select_value("demo", "steady");
        assert_eq!(information.display(), Ok(PluginDisplay::Value(steady(1))));
        assert!(
            information.binding().is_err(),
            "a standalone value is not an action binding"
        );
        drop(plugin);
    });
}

#[test]
fn an_action_and_a_standalone_value_with_the_same_id_stay_two_different_choices() {
    run_gtk_test(|| {
        let declared = Declared::new(
            "same-id",
            r#"{"id":"demo","version":"1.0.0","protocol_version":1,"name":"Demo","executable":"run",
                "values":[{"id":"level","label":"Level","settings":[]}],
                "actions":[{"id":"level","name":"Show","controls":["key"],"display":"level"}]}"#,
        );
        let hub = plugin_ui::PluginHub::default();
        hub.load(declared.0.clone());
        let editor = plugin_ui::PluginEditor::new_information(&hub);
        assert_eq!(editor.action_labels(), ["Show", "Level"]);
        let action = PluginDisplay::Action(PluginBinding::new("demo", "level", Settings::new()));
        let value = PluginDisplay::Value(PluginValueBinding::new("demo", "level", Settings::new()));
        editor.select("demo", "level");
        assert_eq!(editor.display(), Ok(action.clone()));
        editor.select_value("demo", "level");
        assert_eq!(editor.display(), Ok(value.clone()));
        // Each saved choice reopens as itself, and the two never read as the same draft.
        editor.populate_display(&action);
        let as_action = editor.snapshot();
        assert_eq!(editor.display(), Ok(action));
        editor.populate_display(&value);
        assert_eq!(editor.display(), Ok(value));
        assert_ne!(editor.snapshot(), as_action);
    });
}
