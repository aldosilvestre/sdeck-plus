//! The installed plugins in the window: what managing them lists and does
//! (`plugin_ui::manage`, shown by the sidebar footer's popover), and their actions in the step
//! panel's picker, forms and bindings.
use super::preview_model_tests::descendants_of;
use super::*;
use crate::plugin_ui::manage;
use action_catalog_tests::{catalog_drop, catalog_fixture, set_search_text};
use sdeck_plus::{features::FeatureAction, plugins::PluginBinding};
use std::os::unix::fs::PermissionsExt;

/// A temporary plugin folder with two valid plugins and one malformed one. The executables
/// would leave a marker if anything ever ran them.
pub(super) struct PluginRoot(pub(super) std::path::PathBuf);

impl PluginRoot {
    pub(super) fn new(tag: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("sdeck-plugin-ui-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for (id, name, actions) in [
            (
                "demo",
                "Demo",
                r#"[{"id":"send","name":"Send message","description":"Sends one message.",
                    "controls":["key","dial_press"],
                    "settings":[
                      {"type":"text","id":"channel","label":"Channel","required":true,"max_length":32},
                      {"type":"integer","id":"level","label":"Level","min":0,"max":255,"default":10},
                      {"type":"boolean","id":"loud","label":"Loud"}]}]"#,
            ),
            (
                "lights",
                "Lights",
                r#"[{"id":"toggle","name":"Toggle lights","controls":["key"],"settings":[]}]"#,
            ),
        ] {
            let dir = root.join(id);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(
                dir.join("manifest.json"),
                format!(
                    r#"{{"id":"{id}","version":"1.0.0","protocol_version":1,"name":"{name}","executable":"run","actions":{actions}}}"#
                ),
            )
            .unwrap();
            std::fs::write(dir.join("run"), "#!/bin/sh\ntouch ran.marker\n").unwrap();
            std::fs::set_permissions(dir.join("run"), std::fs::Permissions::from_mode(0o755))
                .unwrap();
        }
        std::fs::create_dir_all(root.join("broken")).unwrap();
        std::fs::write(root.join("broken/manifest.json"), "{not json").unwrap();
        Self(root)
    }

    pub(super) fn ran(&self) -> bool {
        ["demo", "lights"]
            .iter()
            .any(|id| self.0.join(id).join("ran.marker").exists())
    }
}

impl Drop for PluginRoot {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The names and rows of the step panel's picker, in the order listed.
pub(super) fn picker_rows(widgets: &MonitorWidgets) -> Vec<(String, gtk::ListBoxRow)> {
    descendants_of::<gtk::ListBoxRow>(widgets.root.upcast_ref())
        .into_iter()
        .filter(|row| row.has_css_class("picker-row"))
        .map(|row| {
            let name = descendants_of::<Label>(row.upcast_ref())
                .into_iter()
                .find(|label| label.has_css_class("picker-name"))
                .expect("a row's name");
            (name.text().to_string(), row)
        })
        .collect()
}

pub(super) fn picker_row(widgets: &MonitorWidgets, name: &str) -> gtk::ListBoxRow {
    picker_rows(widgets)
        .into_iter()
        .find(|(label, _)| label == name)
        .unwrap_or_else(|| panic!("no picker row {name}"))
        .1
}

/// Whether the picker offers `name` for the selected control: listed, and not dimmed.
fn offered(widgets: &MonitorWidgets, name: &str) -> bool {
    !picker_row(widgets, name).has_css_class("picker-disabled")
}

/// The picker's headings, in order.
fn picker_headings(widgets: &MonitorWidgets) -> Vec<String> {
    descendants_of::<Label>(widgets.root.upcast_ref())
        .into_iter()
        .filter(|label| label.has_css_class("picker-group"))
        .map(|label| label.text().to_string())
        .collect()
}

fn picker_search(widgets: &MonitorWidgets) -> gtk::SearchEntry {
    descendants_of::<gtk::SearchEntry>(widgets.root.upcast_ref())
        .into_iter()
        .find(|search| search.has_css_class("picker-search"))
        .expect("the picker's search")
}

fn save_binding(widgets: &MonitorWidgets) {
    commit_edits(&widgets.binding_ui);
}

/// The id of the installed plugin called `name`.
fn id_of(widgets: &MonitorWidgets, name: &str) -> String {
    widgets
        .binding_ui
        .plugins
        .plugins()
        .into_iter()
        .find(|(manifest, _)| manifest.name == name)
        .unwrap_or_else(|| panic!("no plugin {name}"))
        .0
        .id
}

/// Turns plugin `name` on, as its switch does.
pub(super) fn enable(widgets: &MonitorWidgets, name: &str) {
    manage::set_enabled(&widgets.binding_ui.plugins, &id_of(widgets, name), true).unwrap();
}

fn enabled_of(widgets: &MonitorWidgets, id: &str) -> Option<bool> {
    widgets
        .binding_ui
        .plugins
        .manifest(id)
        .map(|(_, enabled)| enabled)
}

#[test]
fn installed_plugins_skipped_folders_and_problems_are_listed_for_managing() {
    run_gtk_test(|| {
        catalog_fixture("plugin-manage-list", |widgets, _layers, _requests| {
            let root = PluginRoot::new("manage-list");
            let hub = &widgets.binding_ui.plugins;
            assert!(picker_headings(widgets)
                .iter()
                .all(|heading| !heading.starts_with("Plugin")));
            let choices = || widgets.binding_ui.action_picker.model().unwrap().n_items();
            assert_eq!(choices(), 8, "no plugin choice without plugins");
            hub.load(root.0.clone());
            assert_eq!(choices(), 9, "the plugin choice follows the first plugin");
            let listed: Vec<(String, bool)> = hub
                .plugins()
                .into_iter()
                .map(|(manifest, enabled)| (manifest.name, enabled))
                .collect();
            assert_eq!(
                listed,
                [("Demo".to_owned(), false), ("Lights".to_owned(), false)]
            );
            assert!(manage::problems(hub).is_empty());
            // Nothing can remove plugins here (no session of the app's): none is offered.
            assert!(!manage::removable(hub));
            let skipped = manage::skipped(hub);
            assert_eq!(skipped.len(), 1, "{skipped:?}");
            assert_eq!(skipped[0].0, "broken");
            assert!(
                skipped[0].1.starts_with("Invalid plugin manifest: "),
                "{skipped:?}"
            );
            // Disabled actions are listed but dimmed, and nothing has been enabled or run.
            assert!(!offered(widgets, "Send message"));
            assert!(!root.ran());
            // A plugin added later appears after Update plugins.
            let extra = root.0.join("extra");
            std::fs::create_dir_all(&extra).unwrap();
            std::fs::write(
                extra.join("manifest.json"),
                r#"{"id":"extra","version":"1","protocol_version":1,"name":"Extra","executable":"run","actions":[{"id":"a","name":"Extra action","controls":["key"]}]}"#,
            )
            .unwrap();
            std::fs::write(extra.join("run"), "#!/bin/sh\n").unwrap();
            std::fs::set_permissions(extra.join("run"), std::fs::Permissions::from_mode(0o755))
                .unwrap();
            assert!(picker_rows(widgets)
                .iter()
                .all(|(name, _)| name != "Extra action"));
            manage::update(hub);
            assert!(!offered(widgets, "Extra action"), "listed, off");
            assert!(!root.ran());
        })
    });
}

#[test]
fn add_plugin_opens_one_dialog() {
    run_gtk_test(|| {
        catalog_fixture("plugin-add-one", |widgets, _layers, _requests| {
            let hub = &widgets.binding_ui.plugins;
            let parent = widgets
                .root
                .root()
                .and_downcast::<gtk::Window>()
                .expect("the window");
            let add = || manage::add(hub, Some(&parent), Rc::new(|_, _| {}));
            assert!(plugin_add_ui::current(hub).is_none());
            add();
            let dialog = plugin_add_ui::current(hub).expect("dialog opened");
            add();
            let again = plugin_add_ui::current(hub).expect("still open");
            assert_eq!(dialog.window(), again.window(), "one instance at a time");
            assert!(
                dialog.window().transient_for().is_some(),
                "app is the parent"
            );
            let titled = gtk::Window::list_toplevels()
                .into_iter()
                .filter_map(|window| window.downcast::<gtk::Window>().ok())
                .filter(|w| w.is_visible() && w.title().as_deref() == Some("Add plugin"))
                .count();
            assert_eq!(titled, 1);
            dialog.window().close();
        })
    });
}

#[test]
fn the_picker_lists_plugin_actions_after_the_built_in_categories() {
    run_gtk_test(|| {
        catalog_fixture("plugin-picker-order", |widgets, _layers, _requests| {
            let built_in = picker_headings(widgets);
            let root = PluginRoot::new("picker-order");
            widgets.binding_ui.plugins.load(root.0.clone());
            let after = picker_headings(widgets);
            assert!(after.starts_with(&built_in), "built-in order unchanged");
            assert_eq!(
                &after[built_in.len()..],
                ["PLUGIN · DEMO", "PLUGIN · LIGHTS"],
                "{after:?}"
            );
        })
    });
}

#[test]
fn searching_the_picker_filters_plugin_and_built_in_actions() {
    run_gtk_test(|| {
        catalog_fixture("plugin-search", |widgets, _layers, _requests| {
            let root = PluginRoot::new("search");
            widgets.binding_ui.plugins.load(root.0.clone());
            let search = picker_search(widgets);
            let names = || -> Vec<String> {
                picker_rows(widgets)
                    .into_iter()
                    .map(|(name, _)| name)
                    .collect()
            };
            // Typing over existing text first clears it, which emits at once: go through empty.
            let search_for = |text: &str| {
                if !search.text().is_empty() {
                    set_search_text(&search, "");
                }
                set_search_text(&search, text);
            };
            let all = names();
            search_for("toggle lights");
            assert_eq!(names(), ["Toggle lights"]);
            search_for("run command");
            assert_eq!(names(), ["Run command"]);
            search_for("no action is called like this");
            assert!(names().is_empty());
            assert!(descendants_of::<Label>(widgets.root.upcast_ref())
                .iter()
                .any(|label| label.text().starts_with("No action matches")));
            set_search_text(&search, "");
            assert_eq!(names(), all);
        })
    });
}

#[test]
fn enabling_is_explicit_saved_and_never_runs_the_plugin() {
    run_gtk_test(|| {
        catalog_fixture("plugin-enable", |widgets, _layers, _requests| {
            let root = PluginRoot::new("enable");
            let hub = &widgets.binding_ui.plugins;
            hub.load(root.0.clone());
            assert!(!root.0.join("plugins.json").exists(), "nothing enabled yet");
            manage::set_enabled(hub, "demo", true).unwrap();
            assert_eq!(enabled_of(widgets, "demo"), Some(true));
            assert_eq!(enabled_of(widgets, "lights"), Some(false));
            let state = std::fs::read_to_string(root.0.join("plugins.json")).unwrap();
            assert!(
                state.contains("demo") && !state.contains("lights"),
                "{state}"
            );
            assert!(offered(widgets, "Send message"));
            manage::set_enabled(hub, "demo", false).unwrap();
            assert_eq!(enabled_of(widgets, "demo"), Some(false));
            assert!(!offered(widgets, "Send message"));
            assert!(!root.ran());
        })
    });
}

#[test]
fn a_refused_enable_in_the_window_leaves_the_switch_off_and_the_state_file_as_it_was() {
    run_gtk_test(|| {
        catalog_fixture("plugin-refused", |widgets, _layers, _requests| {
            let root = PluginRoot::new("refused");
            std::fs::write(root.0.join("plugins.json"), "{broken").unwrap();
            widgets.binding_ui.plugins.load(root.0.clone());
            let runtime = &widgets.feature_runtime;
            runtime.sidebar_footer().plugins_anchor().emit_clicked();
            let popover = runtime.manage_plugins_popover().popover().clone();
            assert!(popover.is_visible(), "the footer opens the plugins");
            let switch = || {
                descendants_of::<gtk::Switch>(popover.upcast_ref())
                    .into_iter()
                    .find(|switch| switch.widget_name() == "mp:switch:demo")
                    .expect("Demo's switch")
            };
            // The unusable file is announced, in the popover.
            let announced = |part: &str| {
                descendants_of::<GtkBox>(popover.upcast_ref())
                    .into_iter()
                    .filter(|note| {
                        note.accessible_role() == gtk::AccessibleRole::Alert && note.is_visible()
                    })
                    .any(|note| {
                        descendants_of::<Label>(note.upcast_ref())
                            .iter()
                            .any(|label| label.text().contains(part))
                    })
            };
            assert!(announced("plugins.json"), "the state error is an alert");
            assert!(!switch().is_active());
            switch().set_active(true);
            // The list is shown again from the registry once the main loop is idle.
            super::model_session_tests::wait_until("the switch to turn back", {
                let popover = popover.clone();
                move || {
                    descendants_of::<gtk::Switch>(popover.upcast_ref())
                        .into_iter()
                        .find(|switch| switch.widget_name() == "mp:switch:demo")
                        .is_some_and(|switch| !switch.is_active() && !switch.state())
                }
            });
            assert!(announced("invalid plugin state"), "the refusal is said");
            assert!(runtime.status.text().contains("invalid plugin state"));
            assert_eq!(enabled_of(widgets, "demo"), Some(false));
            assert_eq!(
                std::fs::read(root.0.join("plugins.json")).unwrap(),
                b"{broken"
            );
            assert!(!root.ran());
        })
    });
}

#[test]
fn update_plugins_in_the_popover_reads_the_folder_again_and_says_so() {
    run_gtk_test(|| {
        catalog_fixture("plugin-updated", |widgets, _layers, _requests| {
            let root = PluginRoot::new("updated");
            widgets.binding_ui.plugins.load(root.0.clone());
            let runtime = &widgets.feature_runtime;
            runtime.sidebar_footer().plugins_anchor().emit_clicked();
            let popover = runtime.manage_plugins_popover().popover().clone();
            let added = root.0.join("later");
            std::fs::create_dir_all(&added).unwrap();
            std::fs::copy(root.0.join("demo/run"), added.join("run")).unwrap();
            std::fs::write(
                added.join("manifest.json"),
                r#"{"id":"later","version":"1.0.0","protocol_version":1,"name":"Later",
                    "executable":"run","actions":[{"id":"go","name":"Go","controls":["key"]}]}"#,
            )
            .unwrap();
            let update = descendants_of::<Button>(popover.upcast_ref())
                .into_iter()
                .find(|button| button.widget_name() == "mp:update")
                .expect("Update plugins");
            update.emit_clicked();
            super::model_session_tests::wait_until("the new plugin to be listed", {
                let popover = popover.clone();
                move || {
                    descendants_of::<Label>(popover.upcast_ref())
                        .iter()
                        .any(|label| label.text() == "Later")
                }
            });
            assert!(descendants_of::<Label>(popover.upcast_ref())
                .iter()
                .any(|label| label.text() == "Plugins updated."));
            assert!(!root.ran());
        })
    });
}

#[test]
fn an_invalid_enabled_state_is_reported_and_blocks_enabling() {
    run_gtk_test(|| {
        catalog_fixture("plugin-state", |widgets, _layers, _requests| {
            let root = PluginRoot::new("state");
            std::fs::write(root.0.join("plugins.json"), "{broken").unwrap();
            let hub = &widgets.binding_ui.plugins;
            hub.load(root.0.clone());
            let problems = manage::problems(hub);
            assert!(
                problems.iter().any(|text| text.contains("plugins.json")),
                "{problems:?}"
            );
            let refused = manage::set_enabled(hub, "demo", true).unwrap_err();
            assert!(refused.contains("invalid plugin state"), "{refused}");
            assert_eq!(enabled_of(widgets, "demo"), Some(false));
            assert_eq!(
                std::fs::read(root.0.join("plugins.json")).unwrap(),
                b"{broken"
            );
            // Built-in actions are unaffected.
            assert!(offered(widgets, "Play / pause"));
        })
    });
}

#[test]
fn loading_or_enabling_a_plugin_leaves_an_idle_editor_clean_but_a_chosen_plugin_value_counts() {
    run_gtk_test(|| {
        catalog_fixture("plugin-idle-clean", |widgets, layers, _requests| {
            let ui = &widgets.binding_ui;
            ui.mark_clean();
            let root = PluginRoot::new("idle-clean");
            ui.plugins.load(root.0.clone());
            enable(widgets, "Demo");
            // The information selector now lists the enabled plugin, but nobody chose it.
            assert!(
                !ui.is_dirty(),
                "a plugin list change is not an unsaved edit while no information is shown"
            );
            // Choosing plugin information is an edit.
            ui.info_toggle.set_active(true);
            ui.mark_clean();
            ui.info_kind.set_selected(1);
            assert!(ui.is_dirty(), "choosing plugin information is an edit");
            // The plugin offers no display value yet, so nothing of it is saved; going back to
            // the built-in information is what the key holds.
            ui.info_kind.set_selected(0);
            assert!(!ui.is_dirty(), "back to what is saved");
            assert_eq!(
                layers.borrow().info_source("Base", &Trigger::KeyPress(1)),
                Some(sdeck_plus::info::InfoSource::ALL[0])
            );
        })
    });
}

#[test]
fn assigning_a_plugin_action_shows_a_generic_form_and_saving_never_runs_it() {
    run_gtk_test(|| {
        catalog_fixture("plugin-assign", |widgets, layers, requests| {
            let root = PluginRoot::new("assign");
            let ui = &widgets.binding_ui;
            ui.plugins.load(root.0.clone());
            enable(widgets, "Demo");
            while requests.try_recv().is_ok() {}
            assert!(
                catalog_drop(widgets, "Send message", 1),
                "{}",
                ui.status.text()
            );
            assert_eq!(ui.action_kind(), ActionKind::Plugin);
            assert!(ui.plugin_editor.is_visible());
            assert!(!ui.feature_editor.root.is_visible());
            assert_eq!(ui.plugin_editor.field_count(), 3);
            assert_eq!(ui.plugin_editor.integer_range("level"), Some((0.0, 255.0)));
            // The draft is not saved or run until the user saves.
            assert_eq!(
                layers.borrow().binding("Base", &Trigger::KeyPress(2)),
                Some(Action::Command("original".into()))
            );
            assert!(requests.try_recv().is_err());
            let missing = ui.binding_from_widgets(layers).unwrap_err();
            assert!(missing.contains("channel"), "{missing}");
            ui.plugin_editor.set_text("channel", "general");
            save_binding(widgets);
            let mut saved = false;
            while let Ok(command) = requests.try_recv() {
                match command {
                    LayerCommand::SaveBinding(..) => saved = true,
                    LayerCommand::Execute { .. } => panic!("saving must not execute"),
                    _ => {}
                }
            }
            assert!(saved);
            let Some(Action::Feature(FeatureAction::Plugin(binding))) =
                layers.borrow().binding("Base", &Trigger::KeyPress(2))
            else {
                panic!("a plugin binding is stored");
            };
            assert_eq!(binding.plugin_id, "demo");
            assert_eq!(binding.settings["channel"], "general");
            assert_eq!(binding.settings["level"], 10);
            assert!(!root.ran());
        })
    });
}

#[test]
fn actions_are_filtered_by_the_selected_control() {
    run_gtk_test(|| {
        catalog_fixture("plugin-filter", |widgets, _layers, _requests| {
            let root = PluginRoot::new("filter");
            let ui = &widgets.binding_ui;
            ui.plugins.load(root.0.clone());
            enable(widgets, "Demo");
            enable(widgets, "Lights");
            assert!(offered(widgets, "Toggle lights"));
            ui.select_control(ControlKind::Encoder, Some(1), true)
                .unwrap();
            ui.update_action_visibility();
            wait_for_frame(&widgets.root);
            // Dial press fits Send message; Toggle lights is key-only.
            assert!(!offered(widgets, "Toggle lights"));
            ui.action_picker.set_selected(plugin_ui::PLUGIN_PICKER);
            ui.update_action_visibility();
            assert_eq!(ui.plugin_editor.action_labels(), ["Send message"]);
            ui.event_picker.set_selected(1);
            ui.update_action_visibility();
            assert!(
                ui.plugin_editor.action_labels().is_empty(),
                "dial turn fits neither"
            );
            assert!(ui.plugin_editor.binding().is_err());
            ui.select_control(ControlKind::Button, Some(1), true)
                .unwrap();
            ui.update_action_visibility();
            wait_for_frame(&widgets.root);
            assert!(offered(widgets, "Toggle lights"));
            assert_eq!(ui.plugin_editor.action_labels().len(), 1);
        })
    });
}

#[test]
fn a_binding_for_a_missing_plugin_is_kept_verbatim_through_edit_and_save() {
    run_gtk_test(|| {
        catalog_fixture("plugin-missing", |widgets, layers, _requests| {
            let ui = &widgets.binding_ui;
            let root = PluginRoot::new("missing");
            ui.plugins.load(root.0.clone());
            let ghost = Action::Feature(FeatureAction::Plugin(PluginBinding::new(
                "ghost",
                "wave",
                serde_json::json!({"who": "everyone"})
                    .as_object()
                    .cloned()
                    .unwrap(),
            )));
            layers
                .borrow_mut()
                .bind("Base", Trigger::KeyPress(3), ghost.clone())
                .unwrap();
            ui.select_control(ControlKind::Button, Some(3), true)
                .unwrap();
            ui.load_selected_binding(layers);
            assert_eq!(ui.action_kind(), ActionKind::Plugin);
            assert!(
                ui.plugin_editor.notice().contains("not installed"),
                "{}",
                ui.plugin_editor.notice()
            );
            assert!(!ui.is_dirty());
            assert_eq!(ui.binding_from_widgets(layers).unwrap().2, ghost);
            // Another option of the key saves it again, with the binding kept as it was.
            ui.return_toggle.set_active(true);
            save_binding(widgets);
            let store = layers.borrow();
            assert!(store.page_return("Base", &Trigger::KeyPress(3)).is_some());
            assert_eq!(store.binding("Base", &Trigger::KeyPress(3)), Some(ghost));
        })
    });
}

#[test]
fn plugin_actions_run_on_the_plugin_worker_and_never_the_layer_worker() {
    run_gtk_test(|| {
        catalog_fixture("plugin-run", |widgets, _layers, requests| {
            let root = PluginRoot::new("run");
            let ui = &widgets.binding_ui;
            let runtime = &widgets.feature_runtime;
            ui.plugins.load(root.0.clone());
            let action = Action::Feature(FeatureAction::Plugin(PluginBinding::new(
                "demo",
                "send",
                serde_json::json!({"channel": "general"})
                    .as_object()
                    .cloned()
                    .unwrap(),
            )));
            runtime.execute("key".into(), action.clone());
            assert_eq!(runtime.status.text(), "Plugin actions are unavailable.");
            let (events, results) = mpsc::channel();
            let mut worker = runtime
                .start_plugins(&events)
                .unwrap()
                .expect("a loaded root has a worker");
            ui.plugins.set_enabled("demo", true).unwrap();
            while requests.try_recv().is_ok() {}
            runtime.execute("key".into(), action);
            assert!(
                runtime.status.text().contains("queued"),
                "{}",
                runtime.status.text()
            );
            while let Ok(command) = requests.try_recv() {
                assert!(
                    !matches!(command, LayerCommand::Execute { .. }),
                    "plugins must not use the layer worker"
                );
            }
            // The fixture prints no protocol response, so the worker reports a failure.
            let MonitorEvent::LayerError(message) = results
                .recv_timeout(Duration::from_secs(10))
                .expect("a plugin result")
            else {
                panic!("a failed plugin is reported as a layer error");
            };
            assert!(
                message.contains("demo/send") && message.contains("request"),
                "{message}"
            );
            assert!(worker.shutdown());
        })
    });
}

fn demo_binding(level: u64) -> PluginBinding {
    PluginBinding::new(
        "demo",
        "send",
        serde_json::json!({"channel": "general", "level": level, "loud": false})
            .as_object()
            .cloned()
            .unwrap(),
    )
}

#[test]
fn a_saved_binding_whose_plugin_disappears_on_rescan_is_kept_until_another_action_is_chosen() {
    run_gtk_test(|| {
        catalog_fixture("plugin-rescan-gone", |widgets, _layers, _requests| {
            let root = PluginRoot::new("rescan-gone");
            let ui = &widgets.binding_ui;
            ui.plugins.load(root.0.clone());
            let saved = demo_binding(42);
            ui.plugin_editor.populate(&saved);
            assert_eq!(ui.plugin_editor.binding().unwrap(), saved);
            std::fs::remove_dir_all(root.0.join("demo")).unwrap();
            ui.plugins.rescan();
            assert_eq!(ui.plugin_editor.binding().unwrap(), saved);
            assert!(ui.plugin_editor.snapshot().starts_with("kept:demo/send"));
            assert!(
                ui.plugin_editor.notice().contains("not installed"),
                "{}",
                ui.plugin_editor.notice()
            );
            ui.plugin_editor.select("lights", "toggle");
            let chosen = ui.plugin_editor.binding().unwrap();
            assert_eq!(
                (chosen.plugin_id.as_str(), chosen.action_id.as_str()),
                ("lights", "toggle")
            );
        })
    });
}

#[test]
fn a_saved_binding_whose_action_or_settings_stop_fitting_on_rescan_is_kept_verbatim() {
    run_gtk_test(|| {
        catalog_fixture("plugin-rescan-changed", |widgets, _layers, _requests| {
            let root = PluginRoot::new("rescan-changed");
            let ui = &widgets.binding_ui;
            ui.plugins.load(root.0.clone());
            let saved = demo_binding(200);
            ui.plugin_editor.populate(&saved);
            assert_eq!(ui.plugin_editor.binding().unwrap(), saved);
            let manifest = root.0.join("demo/manifest.json");
            let original = std::fs::read_to_string(&manifest).unwrap();
            std::fs::write(&manifest, original.replace("\"max\":255", "\"max\":50")).unwrap();
            ui.plugins.rescan();
            assert_eq!(ui.plugin_editor.binding().unwrap(), saved);
            assert!(ui.plugin_editor.snapshot().starts_with("kept:demo/send"));
            assert!(!ui.plugin_editor.notice().is_empty());
            // The action disappears entirely while another one stays installed.
            std::fs::write(
                &manifest,
                original.replace("\"id\":\"send\"", "\"id\":\"other\""),
            )
            .unwrap();
            ui.plugins.rescan();
            assert_eq!(ui.plugin_editor.binding().unwrap(), saved);
            assert!(!ui.plugin_editor.notice().is_empty());
        })
    });
}

#[test]
fn a_rescan_keeps_the_users_edits_while_the_saved_binding_is_still_available() {
    run_gtk_test(|| {
        catalog_fixture("plugin-rescan-valid", |widgets, _layers, _requests| {
            let root = PluginRoot::new("rescan-valid");
            let ui = &widgets.binding_ui;
            ui.plugins.load(root.0.clone());
            ui.plugin_editor.populate(&demo_binding(42));
            ui.plugin_editor.set_text("channel", "edited");
            ui.plugins.rescan();
            let binding = ui.plugin_editor.binding().unwrap();
            assert_eq!(binding.settings["channel"], "edited");
            assert_eq!(binding.settings["level"], 42);
            assert!(!ui.plugin_editor.snapshot().starts_with("kept:"));
        })
    });
}

/// Rewrites the `demo` plugin's manifest so it declares `requirements`.
fn declare(root: &PluginRoot, requirements: &str) {
    let path = root.0.join("demo/manifest.json");
    let text = std::fs::read_to_string(&path).unwrap();
    let text = match text.find(",\"requirements\"") {
        Some(at) => format!("{}}}", &text[..at]),
        None => text,
    };
    let text = text.trim_end().trim_end_matches('}').to_owned();
    std::fs::write(path, format!("{text},\"requirements\":{requirements}}}")).unwrap();
}

/// Whether each requirement of `demo` was looked up and not found, by name.
fn missing(widgets: &MonitorWidgets) -> Vec<(String, bool)> {
    manage::requirements(&widgets.binding_ui.plugins, "demo")
        .into_iter()
        .map(|(requirement, missing)| (requirement.name, missing))
        .collect()
}

#[test]
fn a_missing_required_command_is_found_without_blocking_anything() {
    run_gtk_test(|| {
        catalog_fixture("plugin-requires", |widgets, _layers, _requests| {
            let root = PluginRoot::new("requires");
            declare(
                &root,
                r#"[{"kind":"command","name":"sdeck-absent-tool","version":">= 3.9","description":"Does the work"},
                    {"kind":"command","name":"sdeck-absent-extra","optional":true},
                    {"kind":"command","name":"sh"},
                    {"kind":"service","name":"bluetooth"},
                    {"kind":"file","name":"token","optional":true}]"#,
            );
            let hub = &widgets.binding_ui.plugins;
            hub.load(root.0.clone());
            assert_eq!(
                missing(widgets),
                [
                    ("sdeck-absent-tool".to_owned(), true),
                    ("sdeck-absent-extra".to_owned(), true),
                    ("sh".to_owned(), false),
                    ("bluetooth".to_owned(), false),
                    ("token".to_owned(), false),
                ]
            );
            assert!(manage::requirements(hub, "lights").is_empty());
            // Missing requirements block neither enabling nor assigning.
            enable(widgets, "Demo");
            assert_eq!(enabled_of(widgets, "demo"), Some(true));
            assert!(offered(widgets, "Send message"));
            assert!(!root.ran());
        })
    });
}

#[test]
fn the_requirements_are_rechecked_on_every_rescan_and_run_nothing() {
    run_gtk_test(|| {
        catalog_fixture("plugin-requires-rescan", |widgets, _layers, _requests| {
            let root = PluginRoot::new("requires-rescan");
            declare(&root, r#"[{"kind":"command","name":"sdeck-absent-tool"}]"#);
            let hub = &widgets.binding_ui.plugins;
            hub.load(root.0.clone());
            assert_eq!(missing(widgets), [("sdeck-absent-tool".to_owned(), true)]);
            declare(&root, r#"[{"kind":"command","name":"sh"}]"#);
            manage::update(hub);
            assert_eq!(missing(widgets), [("sh".to_owned(), false)]);
            declare(&root, "[]");
            manage::update(hub);
            assert!(missing(widgets).is_empty());
            assert!(!root.ran());
        })
    });
}

#[test]
fn a_preset_applied_creates_its_page_through_the_session() {
    run_gtk_test(|| {
        catalog_fixture("plugin-preset", |widgets, layers, requests| {
            let root = PluginRoot::new("preset");
            // Demo gains a keys-only preset.
            let path = root.0.join("demo/manifest.json");
            let mut manifest: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            manifest["presets"] = serde_json::json!([{
                "id": "desk", "name": "Desk", "description": "Two channels",
                "keys": [
                    {"key": 1, "action": "send", "settings": {"channel": "general"}},
                    {"key": 2, "action": "send", "settings": {"channel": "random"}}
                ]
            }]);
            std::fs::write(&path, manifest.to_string()).unwrap();
            let hub = &widgets.binding_ui.plugins;
            hub.load(root.0.clone());
            enable(widgets, "Demo");
            let keys_before: Vec<String> = layers.borrow().layers().keys().cloned().collect();
            let base_before = layers.borrow().layers()["Base"].bindings.clone();
            while requests.try_recv().is_ok() {}
            let presets = manage::presets(hub, "demo");
            assert_eq!(presets.len(), 1);
            assert_eq!(presets[0].name, "Desk");
            assert!(
                matches!(&presets[0].outcome, manage::Outcome::Creates(sentence) if sentence.contains("\u{201c}Desk\u{201d}")),
                "{:?}",
                presets[0].outcome
            );
            assert_eq!(presets[0].binds.len(), 2, "{:?}", presets[0].binds);
            assert_eq!(
                layers.borrow().layers().keys().cloned().collect::<Vec<_>>(),
                keys_before,
                "reading the presets changes nothing"
            );
            assert!(requests.try_recv().is_err(), "nothing is saved for it");
            manage::apply_preset(hub, "demo", "desk");

            let store = layers.borrow().clone();
            let page = store.active().to_owned();
            assert!(!keys_before.contains(&page), "a new page is shown");
            assert_eq!(store.layers()["Base"].bindings, base_before);
            match store.binding(&page, &Trigger::KeyPress(1)) {
                Some(Action::Feature(FeatureAction::Plugin(binding))) => {
                    assert_eq!(
                        (binding.plugin_id.as_str(), binding.action_id.as_str()),
                        ("demo", "send")
                    );
                    assert_eq!(binding.settings["channel"], "general");
                }
                other => panic!("key 1 holds {other:?}"),
            }
            let organization = widgets.feature_runtime.organization_snapshot();
            let view = organization.current(&store);
            assert_eq!(
                (view.profile.as_str(), view.page_name.as_str()),
                ("Base", "Desk")
            );
            let (saved, metadata) = requests
                .try_iter()
                .find_map(|command| match command {
                    LayerCommand::Persist(store, Some(metadata)) => Some((store, metadata)),
                    _ => None,
                })
                .expect("the session saves the new page with its organization");
            assert!(saved.layers().contains_key(&page));
            assert_eq!(metadata.profile_for_key(&page), "Base");
            assert!(!root.ran());
        })
    });
}

/// odd/tasks/plugin-remove.md S7: hubs given the app's slot (one per model's session) take one
/// add/remove slot, and a refused request learns what holds it. No display is needed.
#[test]
fn hubs_given_the_apps_slot_install_replace_and_remove_one_at_a_time() {
    use crate::plugin_ui::{PluginHub, PluginSlot, SlotWork};
    let (plus, classic, alone) = (
        PluginHub::default(),
        PluginHub::default(),
        PluginHub::default(),
    );
    let slot = PluginSlot::default();
    plus.share_slot(&slot);
    classic.share_slot(&slot);

    let removal = plus.try_begin(SlotWork::Removal).expect("free");
    assert_eq!(
        classic.try_begin(SlotWork::Install).err(),
        Some(SlotWork::Removal)
    );
    assert_eq!(
        plus.try_begin(SlotWork::Removal).err(),
        Some(SlotWork::Removal)
    );
    assert!(
        alone.try_begin_install().is_some(),
        "a hub without the app's slot keeps its own"
    );
    drop(removal);

    let install = classic.try_begin(SlotWork::Install).expect("free");
    assert_eq!(
        plus.try_begin(SlotWork::Removal).err(),
        Some(SlotWork::Install)
    );
    drop(install);
    assert!(plus.try_begin_install().is_some(), "free again");
}
