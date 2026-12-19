//! The Action library's plugin items as the REAL app builds them (odd/tasks/plugin-sidebar-style.md
//! S9.4 (L23, L24) and odd/tasks/plugin-remove.md S3; the user's fourth report that the Remove
//! control never shows: opening an item must show the trash beside Details). The plugin folders and `plugins.json` are on disk in the data root BEFORE the window
//! and its model session exist, as for a person who installed plugins and starts the app; the
//! window reads them as it is built, and nothing here loads, rescans or presses Update plugins
//! afterwards. Every other plugin UI test installs its plugins after the session has started,
//! which hides any control that is wired to the session late.
//!
//! The fixture is one enabled plugin with two presets (Demo), one disabled plugin with a preset
//! (Lights) and one enabled plugin without any (Mixer), in the scratch data dir of
//! `model_session_tests::start`. Their executables would leave a marker if anything ran them.
use super::model_session_tests::{start, wait_until, Harness};
use super::plugin_remove_ui_tests::{
    children_of, click_lands_on, confirmations_of, controls_of, descendants, header_of,
    in_viewport, library_of, open_item, plugins_root, preface_in, remove_button_in, revealer_of,
    session_page,
};
use super::*;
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

/// The preset Apply buttons of an item, in order.
fn apply_buttons(item: &GtkBox) -> Vec<Button> {
    let mut buttons: Vec<Button> = Vec::new();
    descendants(item.upcast_ref(), &mut buttons);
    buttons
        .into_iter()
        .filter(|button| button.has_css_class("plugin-apply"))
        .collect()
}

/// What a person sees in `page`, `model`'s session, right after the window opened, with no
/// Update plugins pressed: every plugin's header row is plain, opening an item shows its switch,
/// its state, Details and the trash right after Details (a click on it opens the confirmation),
/// and presets show Apply buttons that open their confirmation.
fn assert_sidebar_as_opened(harness: &Harness, page: &gtk::Widget, model: &DeviceModel) {
    let window: &gtk::Widget = harness.window.upcast_ref();
    super::wait_for_frame(&harness.window);
    let first = preface_in(page, "Demo")
        .unwrap_or_else(|| panic!("{}: the library lists no item for Demo", model.name));
    // The Plugins group sits below the built-in categories: scroll to it, as a person does.
    let adjustment = library_of(&first).vadjustment();
    adjustment.set_value(adjustment.upper() - adjustment.page_size());
    super::wait_for_frame(&harness.window);
    for (_, name, enabled, presets) in PLUGINS {
        let item = preface_in(page, name)
            .unwrap_or_else(|| panic!("{}: the library lists no item for {name}", model.name));
        // Built with the item at startup, with no Update plugins pressed; shown once it is open.
        let remove = remove_button_in(page, name).unwrap_or_else(|| {
            panic!(
                "{}: {name}'s item has no trash button (the Remove control)",
                model.name
            )
        });
        let header = header_of(&item);
        assert_eq!(
            header.parent().as_ref(),
            Some(item.upcast_ref()),
            "{name}: the header row is the plain header, no trash laid over it"
        );
        assert!(
            remove.is_ancestor(&revealer_of(&item)) && !remove.is_ancestor(&header),
            "{name}: the trash is in the body, not on the header row"
        );
        assert!(
            !remove.is_mapped(),
            "{}: {name}: a closed item shows no trash",
            model.name
        );

        // Opening the item shows its switch, its state, Details and, after Details, the trash.
        open_item(harness, &item);
        assert!(revealer_of(&item).reveals_child(), "{name}: opened");
        let parts = children_of(&controls_of(&item));
        let kinds: Vec<String> = parts
            .iter()
            .map(|part| part.type_().name().to_owned())
            .collect();
        assert_eq!(
            kinds,
            ["GtkSwitch", "GtkLabel", "GtkMenuButton", "GtkButton"],
            "{}: {name}'s control row",
            model.name
        );
        let switch = parts[0].clone().downcast::<gtk::Switch>().unwrap();
        assert_eq!(switch.is_active(), enabled, "{name}: its state");
        super::accessible_name::assert_label(&switch, &format!("Enable {name}"));
        assert_eq!(
            parts[1].downcast_ref::<Label>().map(|label| label.text()),
            Some(if enabled { "On" } else { "Off" }.into()),
            "{name}: the state label"
        );
        assert!(
            parts[2]
                .tooltip_text()
                .is_some_and(|tip| tip.lines().next() == Some("Details")),
            "{}: {name}'s Details button",
            model.name
        );
        assert_eq!(
            parts[3],
            remove.clone().upcast::<gtk::Widget>(),
            "{name}: the trash right after Details"
        );
        assert!(
            remove.is_mapped(),
            "{}: {name}: the trash is mapped once the item is open",
            model.name
        );
        assert!(
            remove.width() > 0 && remove.height() > 0,
            "{name}: it has a size"
        );
        assert!(
            in_viewport(window, &item, &remove),
            "{}: {name}: the trash is in the library's viewport",
            model.name
        );
        super::accessible_name::assert_label(&remove, &format!("Remove plugin {name}"));
        assert!(
            click_lands_on(window, &remove),
            "{}: a click on {name}'s trash reaches it",
            model.name
        );

        // A click opens the confirmation and changes nothing; Cancel closes it; the item stays.
        remove.emit_clicked();
        let open = confirmations_of(&harness.window);
        assert_eq!(open.len(), 1, "{name}: one confirmation");
        assert_eq!(
            open[0].text().as_deref(),
            Some(format!("Remove \u{201c}{name}\u{201d}?").as_str())
        );
        open[0].response(gtk::ResponseType::Cancel);
        assert!(confirmations_of(&harness.window).is_empty());
        assert!(revealer_of(&item).reveals_child(), "{name}: still open");

        let applies = apply_buttons(&item);
        assert_eq!(
            applies.len(),
            presets.len(),
            "{}: {name}'s Apply buttons",
            model.name
        );
        for (apply, preset) in applies.iter().zip(presets) {
            super::accessible_name::assert_label(apply, &format!("Apply preset {preset}"));
            assert_eq!(apply.is_sensitive(), enabled, "{name}: {preset}");
            if !enabled {
                assert_eq!(
                    apply.tooltip_text().as_deref(),
                    Some("Enable the plugin to apply.")
                );
            }
        }
        if let (true, Some(apply), Some(preset)) = (enabled, applies.first(), presets.first()) {
            apply.emit_clicked();
            let open = confirmations_of(&harness.window);
            assert_eq!(open.len(), 1, "{name}: Apply asks first");
            assert_eq!(
                open[0].text().as_deref(),
                Some(format!("Apply \u{201c}{preset}\u{201d}?").as_str())
            );
            open[0].response(gtk::ResponseType::Cancel);
            assert!(confirmations_of(&harness.window).is_empty());
        }
        header.emit_clicked();
        assert!(!revealer_of(&item).reveals_child(), "{name}: closed again");
    }
    assert!(!ran(harness), "nothing ran a plugin");
}

/// Removes `name` (id `id`) from `page`'s sidebar through its trash button and confirmation, and
/// waits for the removal to be reported.
fn remove_through_the_sidebar(harness: &Harness, page: &gtk::Widget, id: &str, name: &str) {
    let item = preface_in(page, name).unwrap_or_else(|| panic!("{name} has an item"));
    open_item(harness, &item);
    remove_button_in(page, name)
        .unwrap_or_else(|| panic!("{name} has a trash button"))
        .emit_clicked();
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
        "{name}'s folder is gone"
    );
}

#[test]
fn plugins_on_disk_before_the_window_opens_show_remove_and_apply_without_update_plugins() {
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
        // Built once, with everything the items need: no later rebuild is what shows the trash.
        assert_eq!(hub.item_builds(), PLUGINS.len(), "each item was built once");

        assert_sidebar_as_opened(&harness, harness.window.upcast_ref(), &PLUS);
        assert_eq!(
            hub.item_builds(),
            PLUGINS.len(),
            "browsing the items rebuilt none"
        );

        // The Remove of an item built at startup works: the removal host reaches the sessions.
        let page = session_page(&harness, &PLUS);
        remove_through_the_sidebar(&harness, &page, LIGHTS, "Lights");
        assert!(preface_in(&page, "Lights").is_none(), "its item is gone");
        for name in ["Demo", "Mixer"] {
            assert!(
                remove_button_in(&page, name).is_some(),
                "{name} still has its trash after the rescan"
            );
        }
        assert!(!ran(&harness));
    });
}

#[test]
fn a_session_built_later_for_another_model_shows_remove_and_apply_without_update_plugins() {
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
        assert_eq!(hub.item_builds(), PLUGINS.len(), "each item was built once");

        let page = session_page(&harness, &CLASSIC);
        assert_sidebar_as_opened(&harness, &page, &CLASSIC);
        assert_eq!(hub.item_builds(), PLUGINS.len(), "none was rebuilt");

        // The first session still has them, and a removal from the Classic's item reaches it.
        let plus = session_page(&harness, &PLUS);
        for name in ["Demo", "Lights", "Mixer"] {
            assert!(
                remove_button_in(&plus, name).is_some(),
                "the + session's {name} has its trash too"
            );
        }
        remove_through_the_sidebar(&harness, &page, MIXER, "Mixer");
        assert!(preface_in(&page, "Mixer").is_none());
        assert!(
            preface_in(&plus, "Mixer").is_none(),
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
fn a_removal_host_attached_after_the_items_were_built_builds_them_again_with_the_trash() {
    run_gtk_test(|| {
        action_catalog_tests::catalog_fixture("plugin-late-removal", |widgets, _, _| {
            let scratch = Scratch::new("late-removal");
            let hub = &widgets.binding_ui.plugins;
            let root: &gtk::Widget = widgets.root.upcast_ref();
            hub.load(scratch.0.clone());
            assert_eq!(hub.item_builds(), PLUGINS.len(), "built by the load");
            for (_, name, ..) in PLUGINS {
                assert!(preface_in(root, name).is_some(), "{name} is listed");
                assert!(
                    remove_button_in(root, name).is_none(),
                    "{name}: no removal host yet, so no trash"
                );
            }
            // The user opened Demo's item meanwhile.
            let demo = preface_in(root, "Demo").unwrap();
            header_of(&demo).emit_clicked();
            assert!(revealer_of(&demo).reveals_child());

            hub.set_removal_host(plugin_ui::remove::Host::new(Rc::new(Nothing)));

            assert_eq!(
                hub.item_builds(),
                2 * PLUGINS.len(),
                "the items were built once more, not twice"
            );
            for (_, name, ..) in PLUGINS {
                let remove = remove_button_in(root, name)
                    .unwrap_or_else(|| panic!("{name}: the trash appeared"));
                super::accessible_name::assert_label(&remove, &format!("Remove plugin {name}"));
                // Right after Details in the item's control row, not on its header.
                let item = preface_in(root, name).unwrap();
                let parts = children_of(&controls_of(&item));
                assert_eq!(parts.len(), 4, "{name}: switch, state, Details, trash");
                assert_eq!(
                    parts[3],
                    remove.clone().upcast::<gtk::Widget>(),
                    "{name}: the trash is the control row's last control"
                );
                assert_eq!(
                    parts[2].type_().name(),
                    "GtkMenuButton",
                    "{name}: after Details"
                );
                assert_eq!(header_of(&item).parent().as_ref(), Some(item.upcast_ref()));
            }
            super::wait_for_frame(&widgets.root);
            assert!(
                remove_button_in(root, "Demo").unwrap().is_mapped(),
                "Demo's trash is shown: its item is open"
            );
            let demo = preface_in(root, "Demo").unwrap();
            assert!(
                revealer_of(&demo).reveals_child(),
                "Demo's item is still open after the rebuild"
            );
            let lights = preface_in(root, "Lights").unwrap();
            assert!(!revealer_of(&lights).reveals_child(), "Lights stays closed");
        });
    });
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
