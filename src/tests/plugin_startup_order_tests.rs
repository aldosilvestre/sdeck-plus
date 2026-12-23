//! The installed plugins as the REAL app reads them (odd/tasks/plugin-sidebar-style.md
//! S9.4 (L24) and odd/tasks/plugin-remove.md S3): the plugin folders and `plugins.json` are on
//! disk in the data root BEFORE the window and its model session exist, as for a person who
//! installed plugins and starts the app; the window reads them as it is built, and nothing here
//! loads, rescans or presses Update plugins afterwards. Every other plugin UI test installs its
//! plugins after the session has started, which hides anything that is wired to the session
//! late: removing, applying presets and the picker's actions must work at once.
//!
//! The fixture is one enabled plugin with two presets (Demo), one disabled plugin with a preset
//! (Lights) and one enabled plugin without any (Mixer), in the scratch data dir of
//! `model_session_tests::start`. Their executables would leave a marker if anything ran them.
use super::model_session_tests::{start, wait_until, Harness};
use super::plugin_remove_ui_tests::{confirmations_of, plugins_root};
use super::preview_model_tests::descendants_of;
use super::*;
use crate::plugin_ui::manage;
use sdeck_plus::{
    device_model::{DeviceModel, CLASSIC, PLUS},
    plugins::PluginRegistry,
};
use std::{os::unix::fs::PermissionsExt, path::Path};

const DEMO: &str = "demo";
const LIGHTS: &str = "lights";
const MIXER: &str = "mixer";

/// What each plugin of the fixture looks like in the library: its name, whether it is enabled
/// and the names of its presets.
const PLUGINS: [(&str, &str, bool, &[&str]); 3] = [
    (DEMO, "Demo", true, &["Starter", "Second"]),
    (LIGHTS, "Lights", false, &["Evening"]),
    (MIXER, "Mixer", true, &[]),
];

fn write_plugin(root: &Path, id: &str, name: &str, presets: &[&str]) {
    let dir = root.join(id);
    std::fs::create_dir_all(&dir).unwrap();
    let presets: Vec<_> = presets
        .iter()
        .enumerate()
        .map(|(index, preset)| {
            serde_json::json!({
                "id": preset.to_lowercase(), "name": preset,
                "keys": [{"key": index + 1, "action": "act"}]
            })
        })
        .collect();
    let mut manifest = serde_json::json!({
        "id": id, "version": "1.0.0", "protocol_version": 1, "name": name,
        "executable": "run",
        "actions": [{"id": "act", "name": "Act", "controls": ["key"]}]
    });
    if !presets.is_empty() {
        manifest["presets"] = presets.into();
    }
    std::fs::write(dir.join("manifest.json"), manifest.to_string()).unwrap();
    std::fs::write(dir.join("run"), "#!/bin/sh\ntouch ran.marker\n").unwrap();
    std::fs::set_permissions(dir.join("run"), std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// The plugins on disk before the window exists: folders and `plugins.json`.
fn prepare(roots: &feature_runtime::SessionRoots) {
    let plugins = plugins_root(roots);
    for (id, name, _, presets) in PLUGINS {
        write_plugin(&plugins, id, name, presets);
    }
    let mut registry = PluginRegistry::open(&plugins);
    for (id, _, enabled, _) in PLUGINS {
        if enabled {
            registry.set_enabled(id, true).unwrap();
        }
    }
}

fn hub_of(harness: &Harness, model: &DeviceModel) -> plugin_ui::PluginHub {
    harness
        .session
        .runtime_of(model)
        .expect("the model has a session")
        .binding_ui()
        .plugins
        .clone()
}

fn ran(harness: &Harness) -> bool {
    PLUGINS.iter().any(|(id, ..)| {
        plugins_root(&harness.roots)
            .join(id)
            .join("ran.marker")
            .exists()
    })
}

/// The stack page of `model`'s session: everything its editor shows.
fn session_page(harness: &Harness, model: &'static DeviceModel) -> gtk::Widget {
    let pages: Vec<gtk::Widget> = descendants_of::<gtk::Stack>(harness.window.upcast_ref())
        .iter()
        .filter_map(|stack| stack.child_by_name(model.id))
        .collect();
    assert_eq!(pages.len(), 1, "{}'s session has one page", model.name);
    pages[0].clone()
}

/// The names of the plugin actions the picker of `page` lists, each with whether it is offered.
fn plugin_rows(page: &gtk::Widget) -> Vec<(String, bool)> {
    descendants_of::<gtk::ListBoxRow>(page)
        .into_iter()
        .filter(|row| row.has_css_class("picker-row"))
        .map(|row| {
            let name = descendants_of::<Label>(row.upcast_ref())
                .into_iter()
                .find(|label| label.has_css_class("picker-name"))
                .expect("a row's name")
                .text()
                .to_string();
            (name, !row.has_css_class("picker-disabled"))
        })
        .filter(|(name, _)| name == "Act")
        .collect()
}

/// What a person can do in `model`'s session right after the window opened, with no Update
/// plugins pressed: every plugin can be removed and lists its presets, and the picker lists its
/// action, dimmed while it is off.
fn assert_ready_as_opened(harness: &Harness, model: &'static DeviceModel) {
    super::wait_for_frame(&harness.window);
    let hub = hub_of(harness, model);
    assert!(manage::removable(&hub), "{}", model.name);
    for (id, name, _, presets) in PLUGINS {
        let listed = manage::presets(&hub, id);
        let names: Vec<&str> = listed.iter().map(|preset| preset.name.as_str()).collect();
        assert_eq!(names, presets, "{}: {name}'s presets", model.name);
        assert!(
            listed
                .iter()
                .all(|preset| matches!(preset.outcome, manage::Outcome::Creates(_))),
            "{}: {name}: {listed:?}",
            model.name
        );
    }
    assert_eq!(
        plugin_rows(&session_page(harness, model)),
        [
            ("Act".to_owned(), true),
            ("Act".to_owned(), false),
            ("Act".to_owned(), true)
        ],
        "{}: Demo, Lights (off), Mixer",
        model.name
    );
    assert!(!ran(harness), "nothing ran a plugin");
}

/// Removes plugin `id` through `model`'s session and its confirmation, and waits for the
/// removal to be reported.
fn remove_through(harness: &Harness, model: &'static DeviceModel, id: &str) {
    manage::remove(&hub_of(harness, model), &harness.window, id);
    let open = confirmations_of(&harness.window);
    assert_eq!(open.len(), 1, "one confirmation");
    open[0].response(gtk::ResponseType::Accept);
    let session = harness.session.clone();
    wait_until("the removal to be reported", move || {
        session
            .runtime()
            .binding_ui()
            .status
            .text()
            .starts_with("Removed")
    });
    assert!(
        !plugins_root(&harness.roots).join(id).exists(),
        "{id}'s folder is gone"
    );
}

#[test]
fn plugins_on_disk_before_the_window_opens_can_be_removed_and_applied_without_update_plugins() {
    run_gtk_test(|| {
        let Some(harness) = start("plugin-startup-order", prepare) else {
            return;
        };
        let hub = hub_of(&harness, &PLUS);
        assert_eq!(
            hub.plugins().len(),
            PLUGINS.len(),
            "the window read the plugins as it was built"
        );
        assert_ready_as_opened(&harness, &PLUS);

        // A preset applies to the session built at startup.
        let pages = || harness.session.runtime().layers().borrow().layers().len();
        let before = pages();
        manage::apply_preset(&hub, DEMO, "starter");
        assert_eq!(pages(), before + 1, "the preset's page");

        // Removing works at once: the removal host reaches the session.
        remove_through(&harness, &PLUS, LIGHTS);
        assert!(hub.manifest(LIGHTS).is_none());
        assert!(manage::removable(&hub));
        assert!(!ran(&harness));
    });
}

#[test]
fn a_session_built_later_for_another_model_can_remove_and_apply_without_update_plugins() {
    run_gtk_test(|| {
        let Some(harness) = start("plugin-startup-order-later", prepare) else {
            return;
        };
        harness.show_model(&CLASSIC);
        assert_eq!(harness.session.session_count(), 2);
        let hub = hub_of(&harness, &CLASSIC);
        assert_eq!(
            hub.plugins().len(),
            PLUGINS.len(),
            "the Classic's window read the plugins as its session was built"
        );
        assert_ready_as_opened(&harness, &CLASSIC);

        // A removal from the Classic reaches the first session too.
        let plus = hub_of(&harness, &PLUS);
        assert!(manage::removable(&plus));
        remove_through(&harness, &CLASSIC, MIXER);
        assert!(hub.manifest(MIXER).is_none());
        assert!(
            plus.manifest(MIXER).is_none(),
            "the + session rescanned too"
        );
        assert!(!ran(&harness));
    });
}

/// A scratch plugins folder with the fixture's plugins, removed when dropped.
struct Scratch(std::path::PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("sdeck-startup-order-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        for (id, name, enabled, presets) in PLUGINS {
            write_plugin(&path, id, name, presets);
            if enabled {
                PluginRegistry::open(&path).set_enabled(id, true).unwrap();
            }
        }
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A removal side that never removes anything: the tests only look at the sidebar it enables.
struct Nothing;

impl plugin_ui::remove::Remover for Nothing {
    fn count(
        &self,
        _: &str,
    ) -> Result<sdeck_plus::layers::PluginBindingCounts, plugin_ui::remove::BindingsError> {
        Ok(Default::default())
    }

    fn config_dir(&self) -> Result<std::path::PathBuf, String> {
        Err("no config folder".into())
    }

    fn remove_bindings(
        &self,
        _: &str,
    ) -> Result<plugin_ui::remove::BindingsRemoved, plugin_ui::remove::BindingsError> {
        Err(plugin_ui::remove::BindingsError::Refused {
            model: "test",
            error: "nothing is removed".into(),
        })
    }

    fn finished(&self, _: &str) {}

    fn report(&self, _: &str, _: bool) {}
}

#[test]
fn attaching_a_host_asks_for_a_rebuild_only_once_plugins_are_loaded() {
    let scratch = Scratch::new("attach-notifies");
    let preset_host = || {
        plugin_ui::presets::Host::new(
            Rc::new(Cell::new(&PLUS)),
            Rc::new(|_| Err("no session".to_owned())),
            Rc::new(|_, _| {}),
        )
    };
    let hub = plugin_ui::PluginHub::default();
    let rebuilds = Rc::new(Cell::new(0));
    let counter = rebuilds.clone();
    hub.on_change(move || {
        counter.set(counter.get() + 1);
        true
    });
    // Nothing is built from the plugins before the first load: the load builds them.
    hub.set_removal_host(plugin_ui::remove::Host::new(Rc::new(Nothing)));
    hub.set_preset_host(preset_host());
    assert_eq!(
        rebuilds.get(),
        0,
        "no plugin was loaded, nothing to rebuild"
    );
    hub.load(scratch.0.clone());
    assert_eq!(rebuilds.get(), 1, "the load");

    // Once loaded, a host that arrives late rebuilds the items, once each.
    hub.set_removal_host(plugin_ui::remove::Host::new(Rc::new(Nothing)));
    assert_eq!(rebuilds.get(), 2, "the removal host");
    hub.set_preset_host(preset_host());
    assert_eq!(rebuilds.get(), 3, "the preset host");
}
