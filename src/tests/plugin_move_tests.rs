//! A change of the installed plugins (one turned off, removed, updated, or read again) never
//! changes what a control is bound to, neither shown nor stored: the form keeps the control's
//! plugin, action and settings, says it is unavailable as it does when the control is selected
//! again, and only choosing another plugin or action replaces it.
use super::action_catalog_tests::{catalog_drop, catalog_fixture};
use super::autosave_tests::Rig;
use super::dial_action_tests::{choose_event, drop_on_dial};
use super::multi_action_editor_tests::editor;
use super::plugin_ui_tests::enable;
use super::preview_model_tests::model_fixture;
use super::*;
use crate::action_form::STEP_PLUGIN;
use crate::plugin_ui::{manage, PluginEditor};
use sdeck_plus::{
    device_model::PLUS,
    features::{FeatureAction, MultiStep},
    info::InfoSource,
    layers::DisplayBinding,
    organization::Organization,
    plugins::{PluginBinding, PluginValueBinding, Settings},
};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

/// What a form says of a control bound to the disabled plugin "Alpha".
const DISABLED: &str = "Plugin \"Alpha\" is disabled. The binding and its settings are kept; turn it on under Plugins to use it.";

/// Every action a manifest of [`Shelf`] may declare.
const SEND: &str = "send";
const STRICT: &str = "strict";
const STRIP_ONLY: &str = "strip";

/// A scratch plugin folder holding "Alpha" and "Beta", which offer actions of the same ids, so
/// an editor that fell back to the other plugin would find "the same" action there.
struct Shelf(PathBuf);

/// What one plugin of the shelf declares.
#[derive(Clone, Copy)]
struct Declared<'a> {
    version: &'a str,
    /// The action ids offered.
    actions: &'a [&'a str],
    /// The label and kind of `send`'s setting.
    channel: &'a str,
}

const FIRST: Declared<'static> = Declared {
    version: "1.0.0",
    actions: &[SEND, STRICT],
    channel: r#"{"type":"text","id":"channel","label":"Channel","max_length":32}"#,
};

impl Shelf {
    fn new(tag: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("sdeck-plugin-move-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let shelf = Self(root);
        shelf.install("alpha", "Alpha", FIRST);
        shelf.install("beta", "Beta", FIRST);
        shelf
    }

    fn install(&self, id: &str, name: &str, declared: Declared) {
        let dir = self.0.join(id);
        std::fs::create_dir_all(&dir).unwrap();
        let actions: Vec<String> = declared
            .actions
            .iter()
            .map(|&action| {
                let (title, setting) = match action {
                    SEND => ("Send", declared.channel),
                    STRICT => (
                        "Strict",
                        r#"{"type":"text","id":"room","label":"Room","required":true,"max_length":32}"#,
                    ),
                    other => (
                        other,
                        r#"{"type":"text","id":"other","label":"Other","max_length":32}"#,
                    ),
                };
                let controls = if action == STRIP_ONLY {
                    r#""touch""#
                } else {
                    r#""key","dial_turn","dial_press","touch""#
                };
                format!(
                    r#"{{"id":"{action}","name":"{title} {name}","display":"level",
                    "controls":[{controls}],"settings":[{setting}]}}"#
                )
            })
            .collect();
        std::fs::write(
            dir.join("manifest.json"),
            format!(
                r#"{{"id":"{id}","version":"{}","protocol_version":1,"name":"{name}",
                "executable":"run","actions":[{}],
                "values":[{{"id":"level","label":"Level of {name}"}},
                  {{"id":"reading","label":"Reading of {name}","settings":[
                    {{"type":"integer","id":"zone","label":"Zone","min":0,"max":9,"default":1}}]}}]}}"#,
                declared.version,
                actions.join(",")
            ),
        )
        .unwrap();
        std::fs::write(dir.join("run"), "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(dir.join("run"), std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// Takes plugin `id`'s folder away, as removing it by hand does.
    fn uninstall(&self, id: &str) {
        std::fs::remove_dir_all(self.0.join(id)).unwrap();
    }

    /// Loads the shelf into `ui` and turns both plugins on.
    fn load(&self, widgets: &MonitorWidgets) {
        widgets.binding_ui.plugins.load(self.0.clone());
        enable(widgets, "Alpha");
        enable(widgets, "Beta");
    }
}

impl Drop for Shelf {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Lets the window finish what a plugin change started.
fn settle() {
    let context = glib::MainContext::default();
    for _ in 0..500 {
        if !context.iteration(false) {
            break;
        }
    }
}

/// "Update plugins".
fn reread(ui: &BindingUi) {
    manage::update(&ui.plugins);
    settle();
}

fn turn(ui: &BindingUi, id: &str, on: bool) {
    manage::set_enabled(&ui.plugins, id, on).unwrap();
    settle();
}

fn settings(json: serde_json::Value) -> Settings {
    json.as_object().cloned().expect("settings are an object")
}

fn binding(plugin: &str, action: &str, values: serde_json::Value) -> Action {
    Action::Feature(FeatureAction::Plugin(PluginBinding::new(
        plugin,
        action,
        settings(values),
    )))
}

fn information(plugin: &str, action: &str, values: serde_json::Value) -> DisplayBinding {
    DisplayBinding::Plugin(PluginBinding::new(plugin, action, settings(values)))
}

/// The plugin an action is bound to.
fn plugin_of(action: Option<&Action>) -> Option<&str> {
    match action {
        Some(Action::Feature(FeatureAction::Plugin(binding))) => Some(&binding.plugin_id),
        _ => None,
    }
}

/// What the two lists of a form show when no plugin or action is chosen in them.
fn nothing_chosen(editor: &PluginEditor) -> bool {
    let plugin = editor.selected_labels().0;
    plugin.as_deref() == Some("Choose a plugin") && !editor.action_list_shown()
}

/// What the editor shows: the two lists, the notice and what it would save.
fn shown(editor: &PluginEditor) -> String {
    format!(
        "{:?} {:?} {:?}",
        editor.selected_labels(),
        editor.notice(),
        editor.display()
    )
}

/// The layer file, as written.
fn file(rig: &Rig) -> String {
    std::fs::read_to_string(rig.root().join("layers.conf")).unwrap()
}

/// Every row of `before` is still in the file, byte for byte.
fn assert_rows_kept(rig: &Rig, before: &str) {
    let after = file(rig);
    for row in before.lines() {
        assert!(
            after.lines().any(|kept| kept == row),
            "the row {row:?} is gone:\n{after}"
        );
    }
}

/// Gives key 3 an action beside its information, an edit that is not about the plugin.
fn give_event(rig: &Rig) {
    let ui = rig.ui();
    ui.action_picker.set_selected(4);
    ui.text_entry.set_text("unrelated");
    ui.autosave.flush();
    rig.answer();
    assert_eq!(rig.stored(3), Some(Action::Emit("unrelated".into())));
}

/// Turns on "Return to page", an edit that is not about the plugin, and writes it.
fn return_to_page(rig: &Rig) {
    let ui = rig.ui();
    ui.return_toggle.set_active(true);
    ui.autosave.flush();
    rig.answer();
}

/// How many writes of the stores the window queued since the last look.
fn saves(requests: &mpsc::Receiver<LayerCommand>) -> usize {
    requests
        .try_iter()
        .filter(|command| matches!(command, LayerCommand::SaveBinding(..)))
        .count()
}

fn fixture(tag: &str, check: impl FnOnce(&Rig, &Shelf)) {
    catalog_fixture(tag, |widgets, layers, requests| {
        let shelf = Shelf::new(tag);
        shelf.load(widgets);
        check(&Rig::new(widgets, layers, requests), &shelf);
    });
}

/// Key 3 shows information the editor was just given: `send` of Alpha.
fn give_information(rig: &Rig) {
    let ui = rig.ui();
    rig.select_key(3);
    ui.info_toggle.set_active(true);
    ui.info_kind.set_selected(1);
    ui.info_plugin_editor.select("alpha", SEND);
    ui.info_plugin_editor.set_text("channel", "mine");
    ui.autosave.flush();
    rig.answer();
}

/// Key 3 runs the action the editor was just given: `send` of Alpha.
fn give_action(rig: &Rig) {
    let ui = rig.ui();
    rig.select_key(3);
    ui.action_picker.set_selected(plugin_ui::PLUGIN_PICKER);
    ui.plugin_editor.select("alpha", SEND);
    ui.plugin_editor.set_text("channel", "secret-of-alpha");
    ui.autosave.flush();
    rig.answer();
}

fn shown_information(rig: &Rig, key: u8) -> Option<DisplayBinding> {
    rig.layers
        .borrow()
        .display_binding("Base", &Trigger::KeyPress(key))
}

#[test]
fn a_disabled_plugin_keeps_the_information_it_was_just_given() {
    run_gtk_test(|| {
        fixture("info", |rig, _| {
            let ui = rig.ui();
            give_information(rig);
            let stored = Some(information(
                "alpha",
                SEND,
                serde_json::json!({"channel": "mine"}),
            ));
            assert_eq!(shown_information(rig, 3), stored);
            let before = file(rig);
            turn(ui, "alpha", false);
            assert_eq!(file(rig), before, "turning a plugin off writes no binding");
            assert!(
                nothing_chosen(&ui.info_plugin_editor),
                "{}",
                shown(&ui.info_plugin_editor)
            );
            assert_eq!(ui.info_plugin_editor.notice(), DISABLED);
            // Unrelated edits of the same key: its action, and a return.
            give_event(rig);
            return_to_page(rig);
            assert_eq!(
                shown_information(rig, 3),
                stored,
                "information stays Alpha's"
            );
            assert!(ui.return_toggle.is_active());
            assert!(rig
                .layers
                .borrow()
                .page_return("Base", &Trigger::KeyPress(3))
                .is_some());
            assert_rows_kept(rig, &before);
        });
    });
}

#[test]
fn a_removed_plugin_keeps_the_action_it_was_just_given() {
    run_gtk_test(|| {
        fixture("action", |rig, shelf| {
            let ui = rig.ui();
            give_action(rig);
            let stored = rig.stored(3);
            assert_eq!(plugin_of(stored.as_ref()), Some("alpha"));
            let before = file(rig);
            shelf.uninstall("alpha");
            reread(ui);
            assert_eq!(file(rig), before, "reading the plugins writes no binding");
            assert!(
                nothing_chosen(&ui.plugin_editor),
                "{}",
                shown(&ui.plugin_editor)
            );
            assert_eq!(
                ui.plugin_editor.notice(),
                "Plugin \"alpha\" is not installed. The saved action \"send\" and its settings are kept; install the plugin and use Update plugins, or choose another action."
            );
            return_to_page(rig);
            assert_eq!(rig.stored(3), stored, "the action stays Alpha's");
            assert_rows_kept(rig, &before);
        });
    });
}

#[test]
fn an_update_that_drops_the_action_keeps_it() {
    run_gtk_test(|| {
        fixture("update", |rig, shelf| {
            let ui = rig.ui();
            give_action(rig);
            let stored = rig.stored(3);
            let before = file(rig);
            shelf.install(
                "alpha",
                "Alpha",
                Declared {
                    version: "2.0.0",
                    actions: &["post", STRICT],
                    ..FIRST
                },
            );
            reread(ui);
            assert_eq!(file(rig), before);
            assert!(
                nothing_chosen(&ui.plugin_editor),
                "{}",
                shown(&ui.plugin_editor)
            );
            assert_eq!(
                ui.plugin_editor.notice(),
                "\"alpha/send\" is not available for the selected control or plugin. The saved settings are kept until you choose another action."
            );
            return_to_page(rig);
            assert_eq!(rig.stored(3), stored);
            assert_rows_kept(rig, &before);
        });
    });
}

#[test]
fn a_value_typed_and_not_yet_saved_goes_to_the_plugin_it_was_typed_for() {
    run_gtk_test(|| {
        fixture("pending", |rig, shelf| {
            let ui = rig.ui();
            give_action(rig);
            ui.plugin_editor.set_text("channel", "typed-for-alpha");
            assert!(ui.autosave.is_waiting());
            shelf.uninstall("alpha");
            reread(ui);
            return_to_page(rig);
            rig.select_key(4);
            rig.answer();
            assert_eq!(
                rig.stored(3),
                Some(binding(
                    "alpha",
                    SEND,
                    serde_json::json!({"channel": "typed-for-alpha"})
                ))
            );
            assert!(rig
                .layers
                .borrow()
                .page_return("Base", &Trigger::KeyPress(3))
                .is_some());
        });
    });
}

#[test]
fn the_form_says_what_the_control_says_when_it_is_selected_again() {
    run_gtk_test(|| {
        fixture("reselect", |rig, shelf| {
            let ui = rig.ui();
            let same = |editor: &PluginEditor| {
                let live = shown(editor);
                rig.select_key(4);
                rig.select_key(3);
                assert_eq!(shown(editor), live);
                live
            };
            give_information(rig);
            turn(ui, "alpha", false);
            same(&ui.info_plugin_editor);
            turn(ui, "alpha", true);
            ui.info_toggle.set_active(false);
            ui.autosave.flush();
            rig.answer();
            give_action(rig);
            // Turned off, the action stays chosen, marked.
            turn(ui, "alpha", false);
            assert!(same(&ui.plugin_editor).contains("Alpha (disabled)"));
            turn(ui, "alpha", true);
            // An update whose settings no longer fit what is stored.
            shelf.install(
                "alpha",
                "Alpha",
                Declared {
                    version: "2.0.0",
                    channel: r#"{"type":"integer","id":"channel","label":"Channel","min":0,"max":9}"#,
                    ..FIRST
                },
            );
            reread(ui);
            assert!(same(&ui.plugin_editor).contains("do not fit"));
            shelf.uninstall("alpha");
            reread(ui);
            assert!(same(&ui.plugin_editor).contains("not installed"));
            return_to_page(rig);
            assert_eq!(
                rig.stored(3),
                Some(binding(
                    "alpha",
                    SEND,
                    serde_json::json!({"channel": "secret-of-alpha"})
                ))
            );
        });
    });
}

/// Turned off, a plugin is named as disabled; one that is gone, or an action an update
/// dropped, keeps its own message. Whether the control runs an action or shows information.
#[test]
fn a_disabled_plugin_is_said_to_be_disabled_for_an_action_and_for_information() {
    run_gtk_test(|| {
        fixture("disabled", |rig, shelf| {
            let ui = rig.ui();
            give_action(rig);
            give_information(rig);
            let both = |action: &str, info: &str| {
                for again in [false, true] {
                    assert_eq!(ui.plugin_editor.notice(), action, "selected again: {again}");
                    assert_eq!(
                        ui.info_plugin_editor.notice(),
                        info,
                        "selected again: {again}"
                    );
                    rig.select_key(4);
                    rig.select_key(3);
                }
            };
            turn(ui, "alpha", false);
            both(DISABLED, DISABLED);
            // A standalone value says the same.
            turn(ui, "alpha", true);
            rig.select_key(4);
            ui.info_toggle.set_active(true);
            ui.info_kind.set_selected(1);
            ui.info_plugin_editor.select_value("alpha", "reading");
            ui.autosave.flush();
            rig.answer();
            turn(ui, "alpha", false);
            assert_eq!(ui.info_plugin_editor.notice(), DISABLED);
            rig.select_key(3);
            // An update that drops the action, installed disabled as a replacement is.
            shelf.install(
                "alpha",
                "Alpha",
                Declared {
                    version: "2.0.0",
                    actions: &["post"],
                    ..FIRST
                },
            );
            reread(ui);
            let dropped = "\"alpha/send\" is not available for the selected control or plugin. The saved settings are kept until you choose another action.";
            both(dropped, dropped);
            shelf.uninstall("alpha");
            reread(ui);
            let removed = "Plugin \"alpha\" is not installed. The saved action \"send\" and its settings are kept; install the plugin and use Update plugins, or choose another action.";
            both(removed, removed);
        });
    });
}

#[test]
fn a_dial_and_the_strip_keep_their_plugin() {
    run_gtk_test(|| {
        fixture("dial", |rig, shelf| {
            let ui = rig.ui();
            let controls = [
                (ControlKind::Encoder, 1, 0, Trigger::EncoderPress(1)),
                (ControlKind::Encoder, 2, 1, Trigger::EncoderClockwise(2)),
                (ControlKind::Touch, 2, 0, Trigger::ZoneTap(2)),
                (ControlKind::Touch, 0, 0, Trigger::TouchTap),
            ];
            let select = |control, number, event| {
                ui.select_control(control, Some(number), true).unwrap();
                ui.event_picker.set_selected(event);
                ui.load_selected_binding(rig.layers);
            };
            // A dial's and a section's bindings are kept on the touch page in view.
            let stored = |trigger: &Trigger| {
                let store = rig.layers.borrow();
                let owner = store.binding_layer("Base", trigger)?.name.clone();
                store.binding(&owner, trigger)
            };
            for (control, number, event, trigger) in &controls {
                select(*control, *number, *event);
                ui.action_picker.set_selected(plugin_ui::PLUGIN_PICKER);
                ui.plugin_editor.select("alpha", SEND);
                ui.autosave.flush();
                rig.answer();
                assert_eq!(
                    plugin_of(stored(trigger).as_ref()),
                    Some("alpha"),
                    "{trigger:?}"
                );
            }
            for (control, number, event, trigger) in &controls {
                select(*control, *number, *event);
                assert_eq!(
                    ui.plugin_editor.selected_labels().0.as_deref(),
                    Some("Alpha")
                );
                let before = stored(trigger);
                let rows = file(rig);
                // Chosen since the form was loaded, as an assignment from the library is.
                ui.plugin_editor.select("alpha", SEND);
                turn(ui, "alpha", false);
                assert!(
                    ui.plugin_editor.selected_labels().0.as_deref() == Some("Alpha (disabled)"),
                    "{trigger:?}: {}",
                    shown(&ui.plugin_editor)
                );
                turn(ui, "alpha", true);
                ui.plugin_editor.select("alpha", SEND);
                let folder = shelf.0.join("alpha");
                let aside = shelf.0.with_extension("aside");
                std::fs::rename(&folder, &aside).unwrap();
                reread(ui);
                assert!(
                    ui.plugin_editor.notice().contains("not installed"),
                    "{trigger:?}"
                );
                return_to_page(rig);
                assert_eq!(stored(trigger), before, "{trigger:?}");
                assert_rows_kept(rig, &rows);
                std::fs::rename(&aside, &folder).unwrap();
                reread(ui);
            }
        });
    });
}

#[test]
fn a_merged_section_keeps_its_plugin_action_and_information() {
    run_gtk_test(|| {
        let Some(f) = model_fixture("plugin-move-merged", &PLUS, |store, images| {
            let organization = Organization::in_memory(store);
            store
                .initialize_touchscreens(&organization, images)
                .unwrap();
            store.merge_sections("Base", 1, 2).unwrap();
            store.persist().unwrap();
        }) else {
            return;
        };
        let shelf = Shelf::new("merged");
        shelf.load(&f.widgets);
        let rig = Rig::new(&f.widgets, &f.layers, f.requests.as_ref().unwrap());
        let ui = rig.ui();
        ui.select_control(ControlKind::Touch, Some(1), true)
            .unwrap();
        ui.load_selected_binding(&f.layers);
        ui.action_picker.set_selected(plugin_ui::PLUGIN_PICKER);
        ui.plugin_editor.select("alpha", SEND);
        ui.info_toggle.set_active(true);
        ui.info_kind.set_selected(1);
        ui.info_plugin_editor.select("alpha", SEND);
        ui.autosave.flush();
        rig.answer();
        let held = || {
            let store = f.layers.borrow();
            (
                store.binding("Base", &Trigger::ZoneTap(1)),
                store.display_binding("Base", &Trigger::ZoneTap(1)),
            )
        };
        let before = held();
        assert_eq!(plugin_of(before.0.as_ref()), Some("alpha"));
        assert!(
            matches!(&before.1, Some(DisplayBinding::Plugin(shown)) if shown.plugin_id == "alpha")
        );
        shelf.uninstall("alpha");
        reread(ui);
        assert!(ui.plugin_editor.notice().contains("not installed"));
        assert!(ui
            .info_plugin_editor
            .display()
            .is_ok_and(|display| matches!(
                display,
                sdeck_plus::plugins::PluginDisplay::Action(kept) if kept.plugin_id == "alpha"
            )));
        return_to_page(&rig);
        assert_eq!(held(), before);
    });
}

#[test]
fn an_action_dragged_from_the_picker_stays_its_plugins() {
    run_gtk_test(|| {
        fixture("drag", |rig, shelf| {
            let ui = rig.ui();
            assert!(catalog_drop(rig.widgets, "Send Alpha", 2));
            rig.answer();
            let stored = rig.stored(3);
            assert_eq!(plugin_of(stored.as_ref()), Some("alpha"));
            turn(ui, "alpha", false);
            assert_eq!(
                ui.plugin_editor.selected_labels().0.as_deref(),
                Some("Alpha (disabled)")
            );
            turn(ui, "alpha", true);
            shelf.uninstall("alpha");
            reread(ui);
            assert!(
                nothing_chosen(&ui.plugin_editor),
                "{}",
                shown(&ui.plugin_editor)
            );
            return_to_page(rig);
            assert_eq!(rig.stored(3), stored);

            assert!(drop_on_dial(rig.widgets, "Send Beta", 0));
            choose_event(rig.widgets, 0, "Press");
            rig.answer();
            let press = rig
                .layers
                .borrow()
                .binding("Base", &Trigger::EncoderPress(1));
            assert_eq!(plugin_of(press.as_ref()), Some("beta"));
            shelf.uninstall("beta");
            shelf.install("alpha", "Alpha", FIRST);
            reread(ui);
            assert!(ui
                .plugin_editor
                .notice()
                .contains("\"beta\" is not installed"));
            ui.autosave.flush();
            rig.answer();
            assert_eq!(
                rig.layers
                    .borrow()
                    .binding("Base", &Trigger::EncoderPress(1)),
                press
            );
        });
    });
}

#[test]
fn a_plugin_that_returns_makes_the_form_whole_again() {
    run_gtk_test(|| {
        fixture("return", |rig, shelf| {
            let ui = rig.ui();
            give_action(rig);
            give_information(rig);
            let action = shown(&ui.plugin_editor);
            let info = shown(&ui.info_plugin_editor);
            let before = file(rig);
            shelf.uninstall("alpha");
            reread(ui);
            assert!(
                nothing_chosen(&ui.plugin_editor),
                "{}",
                shown(&ui.plugin_editor)
            );
            assert!(
                nothing_chosen(&ui.info_plugin_editor),
                "{}",
                shown(&ui.info_plugin_editor)
            );
            shelf.install("alpha", "Alpha", FIRST);
            reread(ui);
            assert_eq!(shown(&ui.plugin_editor), action);
            assert_eq!(shown(&ui.info_plugin_editor), info);
            assert!(ui.plugin_editor.action_list_shown());
            assert!(ui.info_plugin_editor.action_list_shown());
            assert_eq!(
                ui.plugin_editor.field_values(),
                settings(serde_json::json!({"channel": "secret-of-alpha"}))
            );
            assert_eq!(
                ui.info_plugin_editor.field_values(),
                settings(serde_json::json!({"channel": "mine"}))
            );
            ui.autosave.flush();
            rig.answer();
            assert_eq!(file(rig), before);
        });
    });
}

#[test]
fn a_standalone_value_just_chosen_is_kept() {
    run_gtk_test(|| {
        fixture("value", |rig, shelf| {
            let ui = rig.ui();
            rig.select_key(3);
            ui.info_toggle.set_active(true);
            ui.info_kind.set_selected(1);
            ui.info_plugin_editor.select_value("alpha", "reading");
            ui.autosave.flush();
            rig.answer();
            let stored = Some(DisplayBinding::PluginValue(PluginValueBinding::new(
                "alpha",
                "reading",
                settings(serde_json::json!({"zone": 1})),
            )));
            assert_eq!(shown_information(rig, 3), stored);
            shelf.uninstall("alpha");
            reread(ui);
            give_event(rig);
            assert_eq!(shown_information(rig, 3), stored);
        });
    });
}

#[test]
fn a_setting_changed_since_the_control_was_loaded_survives_the_plugin_turning_off() {
    run_gtk_test(|| {
        fixture("edited", |rig, shelf| {
            let ui = rig.ui();
            give_information(rig);
            give_action(rig);
            // Loaded from the store, then changed and saved.
            rig.select_key(4);
            rig.select_key(3);
            ui.info_plugin_editor.set_text("channel", "changed");
            ui.plugin_editor.set_text("channel", "changed too");
            ui.autosave.flush();
            rig.answer();
            turn(ui, "alpha", false);
            return_to_page(rig);
            shelf.uninstall("alpha");
            reread(ui);
            ui.return_toggle.set_active(false);
            ui.autosave.flush();
            rig.answer();
            assert_eq!(
                shown_information(rig, 3),
                Some(information(
                    "alpha",
                    SEND,
                    serde_json::json!({"channel": "changed"})
                ))
            );
            assert_eq!(
                rig.stored(3),
                Some(binding(
                    "alpha",
                    SEND,
                    serde_json::json!({"channel": "changed too"})
                ))
            );
        });
    });
}

#[test]
fn settings_left_unfinished_when_the_plugin_goes_are_refused_and_the_stored_binding_stays() {
    run_gtk_test(|| {
        fixture("unfinished", |rig, shelf| {
            let ui = rig.ui();
            rig.select_key(3);
            ui.action_picker.set_selected(plugin_ui::PLUGIN_PICKER);
            ui.plugin_editor.select("alpha", STRICT);
            ui.plugin_editor.set_text("room", "kitchen");
            ui.autosave.flush();
            rig.answer();
            let stored = rig.stored(3);
            assert_eq!(plugin_of(stored.as_ref()), Some("alpha"));
            // The required room is cleared: the previous binding stays active.
            ui.plugin_editor.set_text("room", "");
            assert!(rig.line().starts_with("Not saved yet: "), "{}", rig.line());
            shelf.uninstall("alpha");
            reread(ui);
            assert!(
                rig.line().starts_with("Not saved: ") && rig.line().contains("Key 3"),
                "{}",
                rig.line()
            );
            assert_eq!(
                ui.plugin_editor.notice(),
                "Plugin \"alpha\" is not installed. The saved action \"strict\" and its settings are kept; install the plugin and use Update plugins, or choose another action."
            );
            return_to_page(rig);
            assert_eq!(rig.stored(3), stored);
            assert!(rig
                .layers
                .borrow()
                .page_return("Base", &Trigger::KeyPress(3))
                .is_some());

            // A draft never stored: the key shows what it holds.
            assert!(catalog_drop(rig.widgets, "Strict Beta", 1));
            assert!(rig.line().starts_with("Not saved yet: "), "{}", rig.line());
            shelf.uninstall("beta");
            reread(ui);
            assert_eq!(ui.action_kind(), ActionKind::RunCommand);
            assert_eq!(ui.text_entry.text(), "original");
            assert!(rig.line().starts_with("Not saved: "), "{}", rig.line());
            ui.autosave.flush();
            rig.answer();
            assert_eq!(rig.stored(2), Some(Action::Command("original".into())));
        });
    });
}

#[test]
fn an_unfinished_form_survives_a_change_that_leaves_its_plugin_in_place() {
    run_gtk_test(|| {
        fixture("stays", |rig, shelf| {
            let ui = rig.ui();
            rig.select_key(2);
            ui.action_picker.set_selected(plugin_ui::PLUGIN_PICKER);
            ui.plugin_editor.select("alpha", STRICT);
            let held = rig.stored(2);
            shelf.uninstall("beta");
            reread(ui);
            turn(ui, "alpha", false);
            turn(ui, "alpha", true);
            assert_eq!(
                ui.plugin_editor.selected_labels(),
                (Some("Alpha".into()), Some("Strict Alpha".into()))
            );
            assert_eq!(rig.stored(2), held);
            ui.plugin_editor.set_text("room", "hall");
            ui.autosave.flush();
            rig.answer();
            assert_eq!(
                rig.stored(2),
                Some(binding(
                    "alpha",
                    STRICT,
                    serde_json::json!({"room": "hall"})
                ))
            );
        });
    });
}

#[test]
fn a_form_nobody_uses_follows_the_installed_plugins() {
    run_gtk_test(|| {
        fixture("unused", |rig, shelf| {
            let ui = rig.ui();
            // Key 2 runs a command: neither plugin form is in use.
            rig.select_key(2);
            shelf.uninstall("alpha");
            reread(ui);
            ui.action_picker.set_selected(plugin_ui::PLUGIN_PICKER);
            assert_eq!(
                ui.plugin_editor.selected_labels(),
                (Some("Beta".into()), Some("Send Beta".into()))
            );
            ui.info_toggle.set_active(true);
            ui.info_kind.set_selected(1);
            assert_eq!(
                ui.info_plugin_editor.selected_labels().0.as_deref(),
                Some("Beta")
            );
        });
    });
}

#[test]
fn a_chosen_plugin_without_an_action_is_not_replaced_when_it_goes() {
    run_gtk_test(|| {
        fixture("no-action", |rig, shelf| {
            let ui = rig.ui();
            shelf.install(
                "beta",
                "Beta",
                Declared {
                    version: "2.0.0",
                    actions: &[STRIP_ONLY],
                    ..FIRST
                },
            );
            reread(ui);
            rig.select_key(2);
            ui.action_picker.set_selected(plugin_ui::PLUGIN_PICKER);
            ui.autosave.flush();
            rig.answer();
            ui.plugin_editor.choose_plugin("Beta");
            let stored = rig.stored(2);
            shelf.uninstall("beta");
            reread(ui);
            assert!(
                nothing_chosen(&ui.plugin_editor),
                "{}",
                shown(&ui.plugin_editor)
            );
            // Read again, the choice is still open: no other plugin takes it.
            reread(ui);
            assert!(
                nothing_chosen(&ui.plugin_editor),
                "{}",
                shown(&ui.plugin_editor)
            );
            return_to_page(rig);
            assert_eq!(rig.stored(2), stored);
        });
    });
}

fn multi(steps: Vec<MultiStep>) -> Action {
    Action::Feature(FeatureAction::Multi { steps })
}

#[test]
fn a_stored_multi_action_keeps_its_plugin_step() {
    run_gtk_test(|| {
        let steps = vec![
            MultiStep::Action(binding("alpha", SEND, serde_json::json!({"channel": "a"}))),
            MultiStep::Wait { milliseconds: 500 },
        ];
        let stored = multi(steps.clone());
        let Some(editor) = editor("plugin-move-multi", |store| {
            store
                .bind("Base", Trigger::KeyPress(3), stored.clone())
                .unwrap();
        }) else {
            return;
        };
        let shelf = Shelf::new("multi");
        shelf.load(&editor.widgets);
        let ui = editor.ui();
        editor.select_key(3);
        turn(ui, "alpha", false);
        shelf.uninstall("alpha");
        reread(ui);
        ui.return_toggle.set_active(true);
        ui.autosave.flush();
        assert_eq!(editor.stored(&Trigger::KeyPress(3)), Some(stored.clone()));
        assert_eq!(editor.list().steps(), steps);
    });
}

#[test]
fn a_step_being_edited_keeps_its_plugin() {
    run_gtk_test(|| {
        let steps = vec![MultiStep::Action(binding(
            "alpha",
            SEND,
            serde_json::json!({"channel": "a"}),
        ))];
        let Some(editor) = editor("plugin-move-step", |store| {
            store
                .bind("Base", Trigger::KeyPress(3), multi(steps.clone()))
                .unwrap();
        }) else {
            return;
        };
        let shelf = Shelf::new("step");
        shelf.load(&editor.widgets);
        let ui = editor.ui();
        editor.select_key(3);
        // A new step chosen in the open form, then its plugin goes.
        editor.list().add_step.emit_clicked();
        let dialog = editor.dialog();
        dialog.form.picker.set_selected(STEP_PLUGIN);
        dialog.form.plugin.select("alpha", SEND);
        dialog.form.plugin.set_text("channel", "b");
        turn(ui, "alpha", false);
        shelf.uninstall("alpha");
        reread(ui);
        assert!(
            nothing_chosen(&dialog.form.plugin),
            "{}",
            shown(&dialog.form.plugin)
        );
        assert!(dialog
            .form
            .plugin
            .notice()
            .contains("\"alpha\" is not installed"));
        dialog.primary.emit_clicked();
        let added = MultiStep::Action(binding("alpha", SEND, serde_json::json!({"channel": "b"})));
        assert_eq!(editor.list().steps(), [steps[0].clone(), added.clone()]);
        assert_eq!(
            editor.stored(&Trigger::KeyPress(3)),
            Some(multi(vec![steps[0].clone(), added.clone()]))
        );
        // A step with its required setting left empty is refused.
        shelf.install("alpha", "Alpha", FIRST);
        reread(ui);
        editor.list().add_step.emit_clicked();
        let dialog = editor.dialog();
        dialog.form.picker.set_selected(STEP_PLUGIN);
        turn(ui, "alpha", true);
        dialog.form.plugin.select("alpha", STRICT);
        shelf.uninstall("alpha");
        reread(ui);
        dialog.primary.emit_clicked();
        assert_eq!(editor.list().steps(), [steps[0].clone(), added]);
    });
}

#[test]
fn information_kinds_that_need_no_plugin_are_left_alone() {
    run_gtk_test(|| {
        fixture("source", |rig, shelf| {
            let ui = rig.ui();
            rig.select_key(3);
            ui.info_toggle.set_active(true);
            ui.info_kind.set_selected(0);
            let index = InfoSource::ALL
                .iter()
                .position(|source| *source == InfoSource::Cpu)
                .unwrap();
            ui.info_source.set_selected(index as u32);
            ui.autosave.flush();
            rig.answer();
            shelf.uninstall("alpha");
            reread(ui);
            return_to_page(rig);
            assert_eq!(
                shown_information(rig, 3),
                Some(DisplayBinding::Source(InfoSource::Cpu))
            );
        });
    });
}

#[test]
fn choosing_any_plugin_replaces_an_unavailable_one_the_first_listed_too() {
    run_gtk_test(|| {
        fixture("choose", |rig, shelf| {
            let ui = rig.ui();
            give_action(rig);
            give_information(rig);
            shelf.uninstall("alpha");
            reread(ui);
            assert!(nothing_chosen(&ui.plugin_editor));
            // Beta is the only plugin left: choosing it must replace Alpha.
            ui.plugin_editor.choose_plugin("Beta");
            ui.autosave.flush();
            rig.answer();
            assert_eq!(
                rig.stored(3),
                Some(binding("beta", SEND, serde_json::json!({})))
            );
            assert_eq!(
                shown_information(rig, 3),
                Some(information(
                    "alpha",
                    SEND,
                    serde_json::json!({"channel": "mine"})
                ))
            );
            ui.info_plugin_editor.choose_plugin("Beta");
            ui.autosave.flush();
            rig.answer();
            assert_eq!(
                shown_information(rig, 3),
                Some(information("beta", SEND, serde_json::json!({})))
            );
        });
    });
}

#[test]
fn a_touchscreen_page_change_dragged_onto_a_key_or_a_dial_stores_nothing() {
    run_gtk_test(|| {
        catalog_fixture("touch-drop", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let ui = rig.ui();
            ui.select_control(ControlKind::Touch, Some(0), true)
                .unwrap();
            ui.load_selected_binding(layers);
            settle();
            let before = file(&rig);
            for caption in ["Next touchscreen page", "Previous touchscreen page"] {
                catalog_drop(widgets, caption, 1);
                assert!(saves(requests) == 0, "{caption} saved");
                assert_eq!(
                    widgets.toast.label.text(),
                    format!("{caption} cannot be assigned to a key.")
                );
                assert_eq!(rig.stored(2), Some(Action::Command("original".into())));
                drop_on_dial(widgets, caption, 0);
                choose_event(widgets, 0, "Press");
                assert!(saves(requests) == 0, "{caption} saved");
                assert_eq!(
                    widgets.toast.label.text(),
                    format!("{caption} cannot be assigned to a dial press.")
                );
            }
            assert_eq!(file(&rig), before);
        });
    });
}

#[test]
fn a_hidden_information_form_never_hands_one_plugins_settings_to_another() {
    run_gtk_test(|| {
        fixture("hidden-info", |rig, _| {
            let ui = rig.ui();
            give_information(rig);
            ui.info_toggle.set_active(false);
            ui.autosave.flush();
            rig.answer();
            turn(ui, "alpha", false);
            ui.info_toggle.set_active(true);
            ui.autosave.flush();
            rig.answer();
            let now = format!("{:?}", shown_information(rig, 3));
            assert!(!now.contains("mine"), "{now}");
        });
    });
}

#[test]
fn a_hidden_action_form_never_hands_one_plugins_settings_to_another() {
    run_gtk_test(|| {
        fixture("hidden-action", |rig, shelf| {
            let ui = rig.ui();
            give_action(rig);
            ui.action_picker.set_selected(4);
            ui.text_entry.set_text("x");
            ui.autosave.flush();
            rig.answer();
            shelf.uninstall("alpha");
            reread(ui);
            ui.action_picker.set_selected(plugin_ui::PLUGIN_PICKER);
            ui.autosave.flush();
            rig.answer();
            let now = format!("{:?}", rig.stored(3));
            assert!(!now.contains("secret-of-alpha"), "{now}");
        });
    });
}

/// What showing a form again looks like once its plugin cannot be used: no plugin chosen and
/// the reason, and nothing written over what the control holds until one is chosen.
#[test]
fn a_form_shown_again_names_its_unusable_plugin_and_stores_nothing_until_one_is_chosen() {
    run_gtk_test(|| {
        fixture("shown-again", |rig, shelf| {
            let ui = rig.ui();
            let refused = |why: &str| format!("Not saved yet: {}", why.trim_end_matches('.'));
            give_information(rig);
            ui.info_toggle.set_active(false);
            turn(ui, "alpha", false);
            ui.info_toggle.set_active(true);
            assert!(nothing_chosen(&ui.info_plugin_editor));
            assert_eq!(ui.info_plugin_editor.notice(), DISABLED);
            assert_eq!(rig.line(), refused(DISABLED));
            // Read again, another edit of the key waits for the choice too.
            reread(ui);
            let before = rig.stored(3);
            ui.action_picker.set_selected(4);
            ui.text_entry.set_text("y");
            ui.autosave.flush();
            rig.answer();
            assert_eq!(rig.stored(3), before);
            assert_eq!(shown_information(rig, 3), None);
            ui.action_picker.set_selected(7);
            // Turned on again, the form is whole; turning it on wrote nothing.
            turn(ui, "alpha", true);
            assert_eq!(
                ui.info_plugin_editor.field_values(),
                settings(serde_json::json!({"channel": "mine"}))
            );
            assert_eq!(shown_information(rig, 3), None);

            // The action: another kind stored, then its plugin removed.
            ui.info_toggle.set_active(false);
            give_action(rig);
            ui.action_picker.set_selected(4);
            ui.text_entry.set_text("x");
            ui.autosave.flush();
            rig.answer();
            shelf.uninstall("alpha");
            reread(ui);
            ui.action_picker.set_selected(plugin_ui::PLUGIN_PICKER);
            let gone = "Plugin \"alpha\" is not installed. The saved action \"send\" and its settings are kept; install the plugin and use Update plugins, or choose another action.";
            assert!(nothing_chosen(&ui.plugin_editor));
            assert_eq!(ui.plugin_editor.notice(), gone);
            assert_eq!(rig.line(), refused(gone));
            assert_eq!(rig.stored(3), Some(Action::Emit("x".into())));
            ui.plugin_editor.choose_plugin("Beta");
            ui.autosave.flush();
            rig.answer();
            assert_eq!(
                rig.stored(3),
                Some(binding("beta", SEND, serde_json::json!({})))
            );
        });
    });
}

/// A choice that could not be saved over the plugin binding leaves the control holding it: the
/// form goes back to that binding as selecting the control again does.
#[test]
fn a_form_shown_again_keeps_the_binding_its_control_still_holds() {
    run_gtk_test(|| {
        fixture("still-held", |rig, shelf| {
            let ui = rig.ui();
            give_action(rig);
            let stored = rig.stored(3);
            ui.action_picker.set_selected(4);
            ui.text_entry.set_text("");
            shelf.uninstall("alpha");
            reread(ui);
            ui.action_picker.set_selected(plugin_ui::PLUGIN_PICKER);
            assert!(
                ui.plugin_editor.notice().contains("not installed"),
                "{} {:?}",
                shown(&ui.plugin_editor),
                ui.action_picker.selected()
            );
            assert!(!rig.line().starts_with("Not saved"), "{}", rig.line());
            return_to_page(rig);
            assert_eq!(rig.stored(3), stored);
        });
    });
}

#[test]
fn a_form_nobody_used_starts_from_the_new_plugins_own_defaults() {
    run_gtk_test(|| {
        catalog_fixture("own-defaults", |widgets, layers, requests| {
            let shelf = Shelf::new("own-defaults");
            let with_default = |text: &str| {
                format!(
                    r#"{{"type":"text","id":"channel","label":"Channel","max_length":32,"default":"{text}"}}"#
                )
            };
            for (id, name) in [("alpha", "Alpha"), ("beta", "Beta")] {
                let channel = with_default(&format!("from-{id}"));
                shelf.install(
                    id,
                    name,
                    Declared {
                        channel: &channel,
                        ..FIRST
                    },
                );
            }
            shelf.load(widgets);
            let rig = Rig::new(widgets, layers, requests);
            let ui = rig.ui();
            // Key 2 runs a command: its plugin forms hold nothing of its own.
            rig.select_key(2);
            shelf.uninstall("alpha");
            reread(ui);
            ui.action_picker.set_selected(plugin_ui::PLUGIN_PICKER);
            ui.autosave.flush();
            rig.answer();
            assert_eq!(
                ui.plugin_editor.field_values(),
                settings(serde_json::json!({"channel": "from-beta"}))
            );
            assert_eq!(
                rig.stored(2),
                Some(binding(
                    "beta",
                    SEND,
                    serde_json::json!({"channel": "from-beta"})
                ))
            );
        });
    });
}

/// A plugin the control was given without being picked in its list, by switching information
/// on or choosing the plugin kind, is the control's plugin all the same.
#[test]
fn a_plugin_taken_by_default_and_saved_is_the_controls_too() {
    run_gtk_test(|| {
        fixture("saved-default", |rig, shelf| {
            let ui = rig.ui();
            rig.select_key(3);
            ui.info_toggle.set_active(true);
            ui.info_kind.set_selected(1);
            ui.autosave.flush();
            rig.answer();
            assert!(matches!(
                shown_information(rig, 3),
                Some(DisplayBinding::Plugin(shown)) if shown.plugin_id == "alpha"
            ));
            ui.info_toggle.set_active(false);
            turn(ui, "alpha", false);
            ui.info_toggle.set_active(true);
            assert!(nothing_chosen(&ui.info_plugin_editor));
            assert_eq!(shown_information(rig, 3), None);

            turn(ui, "alpha", true);
            ui.info_toggle.set_active(false);
            rig.select_key(4);
            ui.action_picker.set_selected(plugin_ui::PLUGIN_PICKER);
            ui.autosave.flush();
            rig.answer();
            assert_eq!(plugin_of(rig.stored(4).as_ref()), Some("alpha"));
            ui.action_picker.set_selected(4);
            ui.text_entry.set_text("x");
            ui.autosave.flush();
            rig.answer();
            shelf.uninstall("alpha");
            reread(ui);
            ui.action_picker.set_selected(plugin_ui::PLUGIN_PICKER);
            ui.autosave.flush();
            rig.answer();
            assert!(nothing_chosen(&ui.plugin_editor));
            assert_eq!(rig.stored(4), Some(Action::Emit("x".into())));
        });
    });
}

/// Settings left unfinished in a form that is not on screen take nothing from what is being
/// typed instead.
#[test]
fn a_hidden_unfinished_form_leaves_what_is_being_typed_alone() {
    run_gtk_test(|| {
        fixture("hidden-unfinished", |rig, shelf| {
            let ui = rig.ui();
            rig.select_key(2);
            ui.action_picker.set_selected(plugin_ui::PLUGIN_PICKER);
            ui.autosave.flush();
            rig.answer();
            let stored = rig.stored(2);
            ui.plugin_editor.select("alpha", STRICT);
            ui.text_entry.set_text("");
            ui.action_picker.set_selected(4);
            shelf.uninstall("alpha");
            reread(ui);
            assert_eq!(
                ui.action_picker.selected(),
                4,
                "the form is not loaded again"
            );
            assert_eq!(rig.stored(2), stored);
            ui.text_entry.set_text("typed");
            ui.autosave.flush();
            rig.answer();
            assert_eq!(rig.stored(2), Some(Action::Emit("typed".into())));
        });
    });
}

/// Switching information off and on puts back the binding the user was looking at, even one
/// already marked as unusable: it was never anyone else's.
#[test]
fn a_binding_seen_as_unusable_comes_back_when_information_is_switched_off_and_on() {
    run_gtk_test(|| {
        fixture("seen-unusable", |rig, _| {
            let ui = rig.ui();
            give_information(rig);
            let stored = shown_information(rig, 3);
            let off_and_on = || {
                ui.info_toggle.set_active(false);
                assert_eq!(shown_information(rig, 3), None);
                ui.info_toggle.set_active(true);
                ui.autosave.flush();
                rig.answer();
                assert_eq!(shown_information(rig, 3), stored);
            };
            // Turned off while on screen.
            turn(ui, "alpha", false);
            off_and_on();
            // Loaded as unusable.
            rig.select_key(4);
            rig.select_key(3);
            off_and_on();
        });
    });
}
