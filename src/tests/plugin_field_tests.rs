//! A plugin's setting fields are kept and refilled while what the plugin offers stays the
//! same, because some input method modules never free a text field that has been on screen.
//! Refilled, they behave as new ones: each control shows and keeps only its own values.
use super::action_catalog_tests::catalog_fixture;
use super::autosave_tests::Rig;
use super::plugin_ui_tests::enable;
use super::preview_model_tests::descendants_of;
use super::*;
use crate::plugin_ui::{manage, PluginEditor};
use sdeck_plus::{
    features::FeatureAction,
    info::InformationBinding,
    plugins::{PluginBinding, PluginValueBinding, Settings},
};
use std::os::unix::fs::PermissionsExt;

/// The manifest of the plugin "Desk": two actions whose settings have the same names, one
/// action without settings and one standalone value. `channel` labels the first text field.
fn manifest(version: &str, channel: &str) -> String {
    format!(
        r#"{{"id":"desk","version":"{version}","protocol_version":1,"name":"Desk","executable":"run",
        "actions":[
          {{"id":"send","name":"Send","controls":["key"],"settings":[
            {{"type":"text","id":"channel","label":"{channel}","required":true,"max_length":32}},
            {{"type":"integer","id":"level","label":"Level","min":0,"max":255,"default":10}},
            {{"type":"boolean","id":"loud","label":"Loud"}}]}},
          {{"id":"post","name":"Post","controls":["key"],"settings":[
            {{"type":"text","id":"channel","label":"Post to","max_length":32,"default":"news"}},
            {{"type":"integer","id":"level","label":"Volume","min":0,"max":255,"default":50}},
            {{"type":"boolean","id":"loud","label":"Loud","default":true}}]}},
          {{"id":"plain","name":"Plain","controls":["key"]}}],
        "values":[{{"id":"reading","label":"Reading","settings":[
            {{"type":"integer","id":"zone","label":"Zone","min":0,"max":9,"default":1}}]}}]}}"#
    )
}

/// A scratch plugin folder holding "Desk".
struct Desk(std::path::PathBuf);

impl Desk {
    fn new(tag: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("sdeck-plugin-fields-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("desk")).unwrap();
        std::fs::write(root.join("desk/run"), "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(
            root.join("desk/run"),
            std::fs::Permissions::from_mode(0o755),
        )
        .unwrap();
        let desk = Self(root);
        desk.declare("1.0.0", "Channel");
        desk
    }

    fn declare(&self, version: &str, channel: &str) {
        std::fs::write(
            self.0.join("desk/manifest.json"),
            manifest(version, channel),
        )
        .unwrap();
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn settings(json: serde_json::Value) -> Settings {
    json.as_object().cloned().expect("settings are an object")
}

fn action(name: &str, values: serde_json::Value) -> Action {
    Action::Feature(FeatureAction::Plugin(PluginBinding::new(
        "desk",
        name,
        settings(values),
    )))
}

/// What key 3 and key 4 hold: the same action with other values, but the same number.
fn three() -> Action {
    action(
        "send",
        serde_json::json!({"channel": "three", "level": 10, "loud": false}),
    )
}

fn four() -> Action {
    action(
        "send",
        serde_json::json!({"channel": "three!", "level": 10, "loud": true}),
    )
}

/// The window with "Desk" on: keys 3 and 4 send, key 5 posts, key 6 is plain, keys 7 and 8
/// show the reading of a zone, keys 1 and 2 use no plugin.
fn desk_fixture(tag: &str, check: impl FnOnce(&Rig, &Desk)) {
    catalog_fixture(tag, |widgets, layers, requests| {
        let desk = Desk::new(tag);
        {
            let mut store = layers.borrow_mut();
            let five = action(
                "post",
                serde_json::json!({"channel": "five", "level": 10, "loud": false}),
            );
            for (key, bound) in [
                (3, three()),
                (4, four()),
                (5, five),
                (6, action("plain", serde_json::json!({}))),
            ] {
                store.bind("Base", Trigger::KeyPress(key), bound).unwrap();
            }
            for (key, zone) in [(7, 3), (8, 8)] {
                let binding = PluginValueBinding::new(
                    "desk",
                    "reading",
                    settings(serde_json::json!({ "zone": zone })),
                );
                store
                    .set_information(
                        "Base",
                        &Trigger::KeyPress(key),
                        Some(InformationBinding::PluginValue { binding }),
                    )
                    .unwrap();
            }
            store.persist().unwrap();
        }
        widgets.binding_ui.plugins.load(desk.0.clone());
        enable(widgets, "Desk");
        check(&Rig::new(widgets, layers, requests), &desk);
    });
}

/// The setting fields in `editor`, in order.
fn fields(editor: &PluginEditor) -> Vec<gtk::Widget> {
    descendants_of::<gtk::Widget>(editor.upcast_ref())
        .into_iter()
        .filter(|widget| {
            widget.is::<Entry>() || widget.is::<gtk::SpinButton>() || widget.is::<CheckButton>()
        })
        .collect()
}

/// What `editor` shows: each field's label, which also names it, and what it holds.
fn shown(editor: &PluginEditor) -> Vec<(String, String)> {
    fields(editor)
        .into_iter()
        .map(|field| {
            let label = field
                .prev_sibling()
                .and_downcast::<Label>()
                .expect("a field has its label above");
            assert_eq!(
                label.mnemonic_widget().as_ref(),
                Some(&field),
                "it names it"
            );
            let value = if let Some(entry) = field.downcast_ref::<Entry>() {
                entry.text().to_string()
            } else if let Some(spin) = field.downcast_ref::<gtk::SpinButton>() {
                spin.text().to_string()
            } else {
                let check = field.downcast_ref::<CheckButton>().expect("a check box");
                check.is_active().to_string()
            };
            (label.text().to_string(), value)
        })
        .collect()
}

fn pairs(values: &[(&str, &str)]) -> Vec<(String, String)> {
    values
        .iter()
        .map(|(label, value)| ((*label).to_owned(), (*value).to_owned()))
        .collect()
}

fn entry(rig: &Rig) -> Entry {
    descendants_of::<Entry>(rig.ui().plugin_editor.upcast_ref()).remove(0)
}

fn spin(rig: &Rig) -> gtk::SpinButton {
    descendants_of::<gtk::SpinButton>(rig.ui().plugin_editor.upcast_ref()).remove(0)
}

/// The text widget a field types into.
fn text_of(field: &impl IsA<gtk::Editable>) -> gtk::Text {
    field
        .delegate()
        .and_downcast::<gtk::Text>()
        .expect("a field's text")
}

/// Types `words` at the end of `field`, as a user does, so that the field can undo it.
fn type_at_end(field: &impl IsA<gtk::Editable>, words: &str) {
    field.set_position(-1);
    text_of(field).emit_by_name::<()>("insert-at-cursor", &[&words]);
}

/// Ctrl+Z inside `field`.
fn undo_in(field: &impl IsA<gtk::Editable>) {
    let _ = gtk::prelude::WidgetExt::activate_action(&text_of(field), "text.undo", None);
}

/// Every plugin setting field seen on screen while each control is selected once.
fn visit_every_control(rig: &Rig, seen: &mut Vec<gtk::Widget>) {
    for key in [3, 4, 5, 6, 1, 7, 8, 2] {
        rig.select_key(key);
        for editor in [&rig.ui().plugin_editor, &rig.ui().info_plugin_editor] {
            for field in fields(editor) {
                if !seen.contains(&field) {
                    seen.push(field);
                }
            }
        }
    }
}

#[test]
fn selecting_controls_over_and_over_builds_no_new_plugin_field() {
    run_gtk_test(|| {
        desk_fixture("plugin-fields-count", |rig, _| {
            // Held strongly, so that a field built again cannot pass for the one before.
            let mut seen = Vec::new();
            visit_every_control(rig, &mut seen);
            visit_every_control(rig, &mut seen);
            let built = seen.len();
            for _ in 0..3 {
                visit_every_control(rig, &mut seen);
            }
            assert_eq!(seen.len(), built, "fields built by selecting again");
            // Three fields of each of the two actions and the value's one.
            assert_eq!(built, 7);
        });
    });
}

#[test]
fn each_control_shows_its_own_values_and_showing_them_saves_nothing() {
    run_gtk_test(|| {
        desk_fixture("plugin-fields-values", |rig, _| {
            let action_fields = &rig.ui().plugin_editor;
            let information = &rig.ui().info_plugin_editor;
            for _ in 0..2 {
                rig.select_key(3);
                assert_eq!(
                    shown(action_fields),
                    pairs(&[("Channel", "three"), ("Level", "10"), ("Loud", "false")])
                );
                rig.select_key(4);
                assert_eq!(
                    shown(action_fields),
                    pairs(&[("Channel", "three!"), ("Level", "10"), ("Loud", "true")])
                );
                rig.select_key(5);
                assert_eq!(
                    shown(action_fields),
                    pairs(&[("Post to", "five"), ("Volume", "10"), ("Loud", "false")])
                );
                rig.select_key(7);
                assert_eq!(shown(information), pairs(&[("Zone", "3")]));
                rig.select_key(8);
                assert_eq!(shown(information), pairs(&[("Zone", "8")]));
            }
            assert!(rig.requests.try_recv().is_err(), "nothing is written");
            assert_eq!(rig.ui().autosave.history_len(), 0, "nothing to undo");
            assert!(!rig.ui().autosave.is_waiting());
            assert!(!rig.ui().is_dirty());
        });
    });
}

#[test]
fn what_is_typed_is_saved_to_the_control_it_was_typed_for() {
    run_gtk_test(|| {
        desk_fixture("plugin-fields-typed", |rig, _| {
            rig.select_key(3);
            entry(rig).set_text("typed");
            // Typed, without Enter and without leaving the field: the number the field holds
            // is still the one both controls share.
            spin(rig).set_text("42");
            rig.select_key(4);
            rig.answer();
            let typed = action(
                "send",
                serde_json::json!({"channel": "typed", "level": 42, "loud": false}),
            );
            assert_eq!(rig.stored(3), Some(typed.clone()));
            assert_eq!(rig.stored(4), Some(four()));
            assert_eq!(
                shown(&rig.ui().plugin_editor),
                pairs(&[("Channel", "three!"), ("Level", "10"), ("Loud", "true")])
            );
            // A number out of range is nobody's value, and stays behind all the same.
            rig.select_key(3);
            spin(rig).set_text("999");
            rig.select_key(4);
            rig.answer();
            assert_eq!(spin(rig).text(), "10");
            assert_eq!(rig.stored(3), Some(typed));
            assert_eq!(rig.stored(4), Some(four()));
        });
    });
}

#[test]
fn undo_in_a_field_never_brings_back_what_another_control_held() {
    run_gtk_test(|| {
        desk_fixture("plugin-fields-undo", |rig, _| {
            // Key 1 holds exactly what key 5 will hold once typed. Both use the plugin's
            // second action, whose fields nothing refills between one control and the other.
            let held = action(
                "post",
                serde_json::json!({"channel": "five!", "level": 100, "loud": false}),
            );
            {
                let mut store = rig.layers.borrow_mut();
                store
                    .bind("Base", Trigger::KeyPress(1), held.clone())
                    .unwrap();
                store.persist().unwrap();
            }
            rig.select_key(5);
            // The field's own undo works while its control is on screen.
            type_at_end(&entry(rig), "?");
            undo_in(&entry(rig));
            assert_eq!(entry(rig).text(), "five");
            type_at_end(&entry(rig), "!");
            type_at_end(&spin(rig), "0");
            rig.select_key(1);
            rig.answer();
            assert_eq!(rig.stored(5), Some(held.clone()), "typed for key 5");
            let as_stored = pairs(&[("Post to", "five!"), ("Volume", "100"), ("Loud", "false")]);
            assert_eq!(shown(&rig.ui().plugin_editor), as_stored);
            undo_in(&entry(rig));
            undo_in(&spin(rig));
            assert_eq!(shown(&rig.ui().plugin_editor), as_stored);
            assert!(!rig.ui().autosave.is_waiting(), "nothing was edited");
            rig.ui().autosave.flush();
            assert!(rig.requests.try_recv().is_err());
            assert_eq!(rig.stored(1), Some(held));
        });
    });
}

/// A field refilled with the text it already shows (none) is not rewritten by GTK, so what it
/// could undo stays unless it is forgotten.
#[test]
fn undo_in_an_empty_field_never_brings_back_what_was_erased_for_another_control() {
    run_gtk_test(|| {
        desk_fixture("plugin-fields-erased", |rig, _| {
            let ui = rig.ui();
            // Keys 1 and 2 use no plugin: each starts with the same empty field.
            rig.select_key(1);
            ui.action_picker.set_selected(plugin_ui::PLUGIN_PICKER);
            type_at_end(&entry(rig), "secret");
            text_of(&entry(rig))
                .emit_by_name::<()>("delete-from-cursor", &[&gtk::DeleteType::Chars, &-6i32]);
            assert_eq!(entry(rig).text(), "");
            rig.select_key(2);
            rig.answer();
            ui.action_picker.set_selected(plugin_ui::PLUGIN_PICKER);
            undo_in(&entry(rig));
            assert_eq!(entry(rig).text(), "");
            ui.autosave.flush();
            rig.answer();
            assert_eq!(rig.stored(1), None);
            assert_eq!(rig.stored(2), Some(Action::Command("original".into())));
        });
    });
}

#[test]
fn the_keyboard_goes_to_the_first_field_of_the_control_shown_next() {
    run_gtk_test(|| {
        desk_fixture("plugin-fields-focus", |rig, _| {
            let editor = &rig.ui().plugin_editor;
            let window = rig
                .widgets
                .root
                .root()
                .and_downcast::<gtk::Window>()
                .expect("the body is in its window");
            // The field with the keyboard, by its place in the form, after `key` comes up
            // without a click, as when the device changes what is shown.
            let type_on_into = |from: u8, key: u32, field: usize| {
                rig.select_key(from);
                wait_for_frame(&window);
                assert!(fields(editor)[field].grab_focus());
                rig.ui().control_number_picker.set_selected(key - 1);
                wait_for_frame(&window);
                let focus = gtk::prelude::GtkWindowExt::focus(&window);
                fields(editor).iter().position(|field| {
                    focus
                        .as_ref()
                        .is_some_and(|focus| focus == field || focus.is_ancestor(field))
                })
            };
            for (key, label) in [(4, "three!"), (5, "five")] {
                assert_eq!(type_on_into(3, key, 2), Some(0), "key {key}");
                // All selected, as in a field just reached.
                assert_eq!(entry(rig).text(), label);
                let end = i32::try_from(label.len()).unwrap();
                assert_eq!(entry(rig).selection_bounds(), Some((0, end)));
            }
            assert_eq!(type_on_into(3, 6, 0), None, "a control without fields");
            // A number typed and not yet taken stays with its key.
            rig.select_key(3);
            wait_for_frame(&window);
            assert!(spin(rig).grab_focus());
            spin(rig).set_text("42");
            rig.ui().control_number_picker.set_selected(3);
            wait_for_frame(&window);
            assert_eq!(spin(rig).text(), "10");
            rig.answer();
            let typed = action(
                "send",
                serde_json::json!({"channel": "three", "level": 42, "loud": false}),
            );
            assert_eq!(rig.stored(3), Some(typed));
            assert_eq!(rig.stored(4), Some(four()));
        });
    });
}

#[test]
fn a_missing_value_belongs_to_the_control_on_screen() {
    run_gtk_test(|| {
        desk_fixture("plugin-fields-missing", |rig, _| {
            rig.select_key(3);
            entry(rig).set_text("");
            rig.ui().autosave.flush();
            assert!(rig.ui().plugin_editor.binding().is_err());
            assert!(rig.line().contains("channel"), "{}", rig.line());
            rig.select_key(4);
            // Leaving says which control kept what it had; the form on screen is complete.
            assert!(
                rig.line().contains("Key 3 keeps its previous binding"),
                "{}",
                rig.line()
            );
            assert_eq!(entry(rig).text(), "three!");
            assert!(rig.ui().plugin_editor.binding().is_ok());
            rig.select_key(3);
            assert_eq!(entry(rig).text(), "three", "the draft was dropped");
            assert!(rig.ui().plugin_editor.binding().is_ok());
            assert!(rig.requests.try_recv().is_err());
            assert_eq!(rig.stored(3), Some(three()));
            assert_eq!(rig.stored(4), Some(four()));
        });
    });
}

#[test]
fn another_action_shows_its_own_fields_and_values() {
    run_gtk_test(|| {
        desk_fixture("plugin-fields-actions", |rig, _| {
            let editor = &rig.ui().plugin_editor;
            let choose = |index: u32| {
                descendants_of::<gtk::DropDown>(editor.upcast_ref())[1].set_selected(index);
            };
            // Key 5 first, so that the fields of "Post" hold its values.
            rig.select_key(5);
            rig.select_key(3);
            choose(1);
            assert_eq!(
                shown(editor),
                pairs(&[("Post to", "news"), ("Volume", "50"), ("Loud", "true")])
            );
            rig.answer();
            let posted = action(
                "post",
                serde_json::json!({"channel": "news", "level": 50, "loud": true}),
            );
            assert_eq!(rig.stored(3), Some(posted.clone()));
            // Back to "Send": its defaults, not what key 3 held before or key 4 holds.
            choose(0);
            assert_eq!(
                shown(editor),
                pairs(&[("Channel", ""), ("Level", "10"), ("Loud", "false")])
            );
            rig.select_key(4);
            assert_eq!(
                shown(editor),
                pairs(&[("Channel", "three!"), ("Level", "10"), ("Loud", "true")])
            );
            rig.select_key(5);
            assert_eq!(
                shown(editor),
                pairs(&[("Post to", "five"), ("Volume", "10"), ("Loud", "false")])
            );
            rig.answer();
            assert_eq!(rig.stored(3), Some(posted));
            assert_eq!(rig.stored(4), Some(four()));
        });
    });
}

#[test]
fn fields_are_built_again_when_what_the_plugin_offers_changes() {
    run_gtk_test(|| {
        desk_fixture("plugin-fields-changes", |rig, desk| {
            let editor = &rig.ui().plugin_editor;
            let hub = &rig.ui().plugins;
            rig.select_key(3);
            let mut seen = fields(editor);
            // Each change shows fields none of which was there before.
            let mut rebuilt = |what: &str| {
                let now = fields(editor);
                assert_eq!(now.len(), 3, "{what}");
                assert!(now.iter().all(|field| !seen.contains(field)), "{what}");
                seen.extend(now);
            };
            desk.declare("1.0.1", "Channel");
            hub.rescan();
            rebuilt("another version");
            desk.declare("1.0.1", "Room");
            hub.rescan();
            rebuilt("other definitions");
            assert_eq!(
                shown(editor),
                pairs(&[("Room", "three"), ("Level", "10"), ("Loud", "false")])
            );
            manage::set_enabled(hub, "desk", false).unwrap();
            rebuilt("turned off");
            manage::set_enabled(hub, "desk", true).unwrap();
            rebuilt("turned on again");
            std::fs::remove_file(desk.0.join("desk/manifest.json")).unwrap();
            hub.rescan();
            assert!(fields(editor).is_empty(), "removed");
            desk.declare("1.0.1", "Room");
            hub.rescan();
            assert!(rig.requests.try_recv().is_err(), "nothing is written");
            assert_eq!(rig.stored(3), Some(three()));
        });
    });
}
