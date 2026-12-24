//! Autosave: the window saves what is edited as it is edited, to the control it was typed
//! for, and Undo takes it back (odd/tasks/guided-workspace.md T3, S4, S5, S8).
//!
//! The fixtures run the production window over scratch stores. [`Rig::answer`] stands in for
//! the layer worker: it writes what the window queued to the disk, as the worker does, and
//! reports the result, so a test decides when a write finishes and whether it fails. The
//! tests that need the real worker, a second device or the app closing use the model session
//! harness. Waits end on real conditions with a bounded watchdog, never on a fixed sleep.
use super::action_catalog_tests::{catalog_drop, catalog_fixture, collect_catalog_buttons};
use super::dial_action_tests::catalog_row;
use super::dial_preset_tests::preset_drop;
use super::model_session_tests::{start, stored_binding, wait_until};
use super::plugin_ui_tests::{enable, PluginRoot};
use super::preview_model_tests::{descendants_of, model_fixture};
use super::tree_support;
use super::*;
use autosave::{Flush, HISTORY_LIMIT};
use feature_runtime::FeatureRuntime;
use sdeck_plus::{
    desktop_actions::{DesktopAction, MediaCommand},
    device_model::{DeviceModel, PLUS, PLUS_XL},
    features::{FeatureAction, TouchscreenAction},
    info::InfoSource,
    layers::PageReturn,
    preview_layout::ControlRef,
};

fn emit(text: &str) -> Action {
    Action::Emit(text.into())
}

fn command(text: &str) -> Action {
    Action::Command(text.into())
}

fn media(command: MediaCommand) -> Action {
    Action::Feature(FeatureAction::Desktop(DesktopAction::Media(command)))
}

/// What the store holds, kept rows and touch pages included.
fn held(layers: &Rc<RefCell<LayerStore>>) -> String {
    format!("{:?}", layers.borrow())
}

/// Run the main loop until `done` holds, with a watchdog that fails the test instead of
/// hanging. The pause timer and the watchdog are what wake the loop.
pub(super) fn run_until(what: &str, done: impl Fn() -> bool) {
    let context = glib::MainContext::default();
    let expired = Rc::new(Cell::new(false));
    let flag = expired.clone();
    let watchdog = glib::timeout_add_local_once(Duration::from_secs(10), move || flag.set(true));
    while !done() && !expired.get() {
        context.iteration(true);
    }
    if !expired.get() {
        watchdog.remove();
    }
    assert!(done(), "timed out waiting for {what}");
}

/// What the layer worker did with the commands the window queued.
#[derive(Default)]
pub(super) struct Worked {
    /// Binding writes answered.
    writes: usize,
    /// Everything that would have run an action: saving and undoing never do.
    executed: Vec<String>,
}

/// The window over `catalog_fixture`'s stores (key 2 holds the command "original"), with the
/// layer worker played by the test.
pub(super) struct Rig<'a> {
    pub(super) widgets: &'a MonitorWidgets,
    pub(super) layers: &'a Rc<RefCell<LayerStore>>,
    pub(super) requests: &'a mpsc::Receiver<LayerCommand>,
}

impl<'a> Rig<'a> {
    pub(super) fn new(
        widgets: &'a MonitorWidgets,
        layers: &'a Rc<RefCell<LayerStore>>,
        requests: &'a mpsc::Receiver<LayerCommand>,
    ) -> Self {
        Self {
            widgets,
            layers,
            requests,
        }
    }

    pub(super) fn ui(&self) -> &BindingUi {
        &self.widgets.binding_ui
    }

    pub(super) fn runtime(&self) -> &FeatureRuntime {
        &self.widgets.feature_runtime
    }

    pub(super) fn toast(&self) -> &ui::Toast {
        &self.widgets.toast
    }

    pub(super) fn select_key(&self, number: u8) {
        key_button(&self.widgets.key_labels[usize::from(number) - 1]).emit_clicked();
    }

    /// Type "Send named event" with `text`, as a user does: the choice first, then the text.
    fn type_event(&self, text: &str) {
        self.ui().action_picker.set_selected(4);
        self.ui().text_entry.set_text(text);
    }

    /// Write every queued binding save to the disk and report the result, as the worker does.
    pub(super) fn answer(&self) -> Worked {
        let mut worked = Worked::default();
        for command in self.requests.try_iter().collect::<Vec<_>>() {
            match command {
                LayerCommand::SaveBinding(store, organization) => {
                    let result = store
                        .persist()
                        .and_then(|()| organization.map_or(Ok(()), |value| value.persist()))
                        .map_err(|error| error.to_string());
                    self.runtime().binding_save_answered(result);
                    worked.writes += 1;
                }
                LayerCommand::Reconcile {
                    store,
                    organization,
                    ..
                } => {
                    let result = store
                        .persist()
                        .and_then(|()| organization.map_or(Ok(()), |value| value.persist()))
                        .map_err(|error| error.to_string());
                    self.runtime()
                        .closing_save_answered(result, Vec::new(), None);
                }
                LayerCommand::Execute { binding_id, .. }
                | LayerCommand::ExecuteStep { binding_id, .. } => worked.executed.push(binding_id),
                _ => {}
            }
        }
        worked
    }

    pub(super) fn stored(&self, key: u8) -> Option<Action> {
        self.layers
            .borrow()
            .binding("Base", &Trigger::KeyPress(key))
    }

    fn on_disk(&self, key: u8) -> Option<Action> {
        LayerStore::open_at(self.layers.borrow().root())
            .unwrap()
            .binding("Base", &Trigger::KeyPress(key))
    }

    pub(super) fn find_button(&self, caption: &str) -> Option<Button> {
        let mut buttons = Vec::new();
        collect_catalog_buttons(self.widgets.root.upcast_ref(), &mut buttons);
        buttons
            .into_iter()
            .find(|button| button_caption(button).as_deref() == Some(caption))
    }

    pub(super) fn button(&self, caption: &str) -> Button {
        self.find_button(caption)
            .unwrap_or_else(|| panic!("{caption} button"))
    }

    fn click(&self, caption: &str) {
        self.button(caption).emit_clicked();
    }

    fn window(&self) -> ApplicationWindow {
        self.widgets
            .root
            .root()
            .and_downcast::<ApplicationWindow>()
            .expect("the body is in its window")
    }

    /// Give `widget` the keyboard focus, as clicking or tabbing to it does.
    fn focus(&self, widget: &impl IsA<gtk::Widget>) {
        assert!(widget.grab_focus(), "the widget takes the focus");
    }

    /// Accept the confirmation that is on screen.
    fn accept_confirmation(&self) {
        current_dialog().response(ResponseType::Accept);
    }

    /// The line under the form.
    pub(super) fn line(&self) -> String {
        self.ui().autosave.status().text().to_string()
    }

    fn steps(&self) -> usize {
        self.ui().autosave.history_len()
    }

    /// Key 1 edited to `text` and left pending: typed, not yet saved.
    fn pending_on_key_one(&self, text: &str) {
        self.select_key(1);
        let before = self.stored(1);
        self.type_event(text);
        assert!(
            self.ui().autosave.is_waiting(),
            "the edit waits for its pause"
        );
        assert_eq!(self.stored(1), before, "nothing is saved while typing");
    }

    pub(super) fn root(&self) -> std::path::PathBuf {
        self.layers.borrow().root().to_path_buf()
    }

    /// The artwork half of the session, as its event handling sees it.
    pub(super) fn artwork(&self) -> ArtworkUi {
        self.runtime().artwork().clone()
    }
}

/// Create the folder "Audio" on the page in view and return the folder menu's command that
/// links it to the selected control.
pub(super) fn audio_folder(runtime: &FeatureRuntime) -> Button {
    let page = runtime
        .organization_snapshot()
        .current(&runtime.layers().borrow())
        .page_name;
    tree_support::run(runtime, &page, "New folder on this page\u{2026}");
    tree_support::submit_name(runtime, "Audio");
    let menu = tree_support::menu_of(runtime, "Audio");
    let (_, link) = tree_support::commands(&menu)
        .into_iter()
        .find(|(caption, _)| caption.starts_with("Link to "))
        .expect("the folder's Link command");
    menu.popdown();
    link
}

fn no_dialog() -> bool {
    gtk::Window::toplevels()
        .snapshot()
        .into_iter()
        .filter_map(|window| window.downcast::<gtk::MessageDialog>().ok())
        .all(|dialog| !dialog.is_visible())
}

// --- Loading ------------------------------------------------------------------------------

/// Bindings of every kind on controls every model has, so that loading has something to fill.
fn bind_everything(store: &mut LayerStore) {
    let model = store.model();
    store
        .bind(
            "Base",
            Trigger::KeyPress(1),
            // A legacy key name: showing it must not rewrite it as a shortcut.
            Action::KeyPress {
                key: "return".into(),
            },
        )
        .unwrap();
    store
        .bind("Base", Trigger::KeyPress(2), command("echo kept"))
        .unwrap();
    store
        .set_return(
            "Base",
            &Trigger::KeyPress(2),
            Some(PageReturn {
                layer: "Base".into(),
                seconds: 30,
            }),
        )
        .unwrap();
    store
        .bind("Base", Trigger::KeyPress(3), emit("named"))
        .unwrap();
    store
        .set_info("Base", &Trigger::KeyPress(3), Some(InfoSource::Weather))
        .unwrap();
    if model.dials > 0 {
        store
            .bind(
                "Base",
                Trigger::EncoderClockwise(1),
                media(MediaCommand::Mute),
            )
            .unwrap();
    }
}

#[test]
fn loading_or_refreshing_a_form_never_saves_for_any_control_of_any_model() {
    run_gtk_test(|| {
        for model in DeviceModel::connectable() {
            let Some(mut fixture) = model_fixture("autosave-load", model, |store, _| {
                bind_everything(store);
                store.persist().unwrap();
            }) else {
                return;
            };
            let requests = fixture.requests.take().unwrap();
            let widgets = &fixture.widgets;
            let layers = &fixture.layers;
            let ui = &widgets.binding_ui;
            let name = model.name;
            let store = held(layers);
            let file = std::fs::read(layers.borrow().root().join("layers.conf")).ok();
            assert!(file.is_some(), "{name}: the store is on disk");
            let line = ui.autosave.status().text().to_string();
            let mut controls: Vec<(ControlKind, u8)> = (1..=model.keys())
                .map(|key| (ControlKind::Button, key))
                .chain(
                    model
                        .dial_numbers()
                        .map(|dial| (ControlKind::Encoder, dial)),
                )
                .chain(
                    model
                        .touch_button_numbers()
                        .map(|number| (ControlKind::TouchButton, number)),
                )
                .collect();
            if model.has_touch() {
                controls.extend((0..=model.zones()).map(|zone| (ControlKind::Touch, zone)));
            }
            if model.has_info_window() {
                controls.push((ControlKind::Window, 1));
            }
            if model.has_keypad_background() {
                controls.push((ControlKind::Background, 1));
            }
            for (control, number) in controls {
                ui.select_control(control, Some(number), true).unwrap();
                for event in 0..ui.event_model.n_items() {
                    ui.event_picker.set_selected(event);
                    ui.load_selected_binding(layers);
                }
                if control == ControlKind::Button {
                    // Holding a key shows its other binding.
                    ui.hold_toggle.set_active(true);
                    ui.hold_toggle.set_active(false);
                }
            }
            // Refreshing the lists the form is made of is not an edit either.
            let names = layers.borrow().names();
            ui.refresh_layer_targets(&names);
            ui.update_for_control(false);
            ui.set_model(model);
            ui.update_action_visibility();
            assert!(
                requests.try_iter().all(|command| !matches!(
                    command,
                    LayerCommand::SaveBinding(..)
                        | LayerCommand::Persist(..)
                        | LayerCommand::Execute { .. }
                )),
                "{name}: loading queued a write"
            );
            assert_eq!(held(layers), store, "{name}: the store changed");
            assert_eq!(
                std::fs::read(layers.borrow().root().join("layers.conf")).ok(),
                file,
                "{name}: layers.conf is as it was, byte for byte"
            );
            assert_eq!(ui.autosave.history_len(), 0, "{name}: nothing to undo");
            assert!(!ui.autosave.has_unsaved(), "{name}");
            assert_eq!(ui.autosave.status().text(), line, "{name}");
            assert!(!ui.autosave.undo_button().is_sensitive(), "{name}");
        }
    });
}

// --- What saves when ----------------------------------------------------------------------

#[test]
fn choices_toggles_modifiers_and_dropdowns_save_at_once() {
    run_gtk_test(|| {
        catalog_fixture("autosave-choices", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let ui = rig.ui();
            rig.select_key(3);
            // A dropdown: "Go to profile or page" with its first page is complete.
            ui.action_picker.set_selected(0);
            assert_eq!(rig.stored(3), Some(Action::SwitchLayer("Base".into())));
            // A dropdown inside the form.
            ui.layer_target_picker.set_selected(1);
            assert_eq!(rig.stored(3), Some(Action::SwitchLayer("Studio".into())));
            // A modifier on a shortcut.
            ui.action_picker.set_selected(3);
            ui.text_entry.set_text("k");
            ui.autosave.flush();
            ui.ctrl_mod.set_active(true);
            assert_eq!(
                rig.stored(3),
                Some(Action::Shortcut {
                    modifiers: vec!["CTRL".into()],
                    key: "K".into()
                })
            );
            // A toggle: a page to return to afterwards.
            ui.return_toggle.set_active(true);
            assert_eq!(
                layers.borrow().page_return("Base", &Trigger::KeyPress(3)),
                Some(PageReturn {
                    layer: "Base".into(),
                    seconds: 60
                })
            );
            // Live information.
            ui.info_toggle.set_active(true);
            assert!(layers
                .borrow()
                .display_binding("Base", &Trigger::KeyPress(3))
                .is_some());
            let worked = rig.answer();
            assert!(worked.writes >= 5, "each choice queued its own write");
            assert!(worked.executed.is_empty(), "saving never runs an action");
            assert!(matches!(rig.on_disk(3), Some(Action::Shortcut { .. })));
        })
    });
}

#[test]
fn typed_text_saves_after_a_pause_and_never_repaints_per_keystroke() {
    run_gtk_test(|| {
        let Some(mut fixture) = model_fixture("autosave-pause", &PLUS, |_, _| {}) else {
            return;
        };
        let requests = fixture.requests.take().unwrap();
        let ui = &fixture.widgets.binding_ui;
        let layers = &fixture.layers;
        ui.autosave.set_pause(Duration::from_millis(40));
        ui.select_control(ControlKind::Button, Some(1), true)
            .unwrap();
        ui.load_selected_binding(layers);
        ui.action_picker.set_selected(4);
        let repaints = || {
            fixture
                .hardware
                .try_iter()
                .filter(|command| matches!(command, ArtworkCommand::Replace(_)))
                .count()
        };
        repaints();
        for text in ["s", "st", "stu", "studio"] {
            ui.text_entry.set_text(text);
            assert!(ui.autosave.is_waiting(), "{text}: the edit waits");
            assert!(requests.try_recv().is_err(), "{text}: nothing is queued");
            assert_eq!(layers.borrow().binding("Base", &Trigger::KeyPress(1)), None);
        }
        assert_eq!(repaints(), 0, "no picture is sent per keystroke");
        let watched = layers.clone();
        run_until("the pause to end", move || {
            watched
                .borrow()
                .binding("Base", &Trigger::KeyPress(1))
                .is_some()
        });
        assert_eq!(
            layers.borrow().binding("Base", &Trigger::KeyPress(1)),
            Some(emit("studio"))
        );
        assert!(!ui.autosave.is_waiting());
        let saves = requests
            .try_iter()
            .filter(|command| matches!(command, LayerCommand::SaveBinding(..)))
            .count();
        assert_eq!(saves, 1, "the word is one write");
        assert_eq!(
            repaints(),
            1,
            "the pictures are sent once, when it is saved"
        );
    });
}

/// The controller one form-wide handler of autosave is, found above the typed fields.
fn form_controller<T: IsA<gtk::EventController> + IsA<glib::Object>>(
    ui: &BindingUi,
    name: &str,
) -> T {
    let mut widget = Some(ui.text_entry.clone().upcast::<gtk::Widget>());
    while let Some(current) = widget {
        let controllers = current.observe_controllers();
        let found = (0..controllers.n_items()).find_map(|index| {
            let controller = controllers.item(index)?.downcast::<T>().ok()?;
            (controller.name().as_deref() == Some(name)).then_some(controller)
        });
        if let Some(found) = found {
            return found;
        }
        widget = current.parent();
    }
    panic!("the form has no {name} controller");
}

#[test]
fn enter_and_leaving_the_field_save_typed_text_without_waiting() {
    run_gtk_test(|| {
        catalog_fixture("autosave-enter", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let ui = rig.ui();
            // Enter in the field.
            rig.pending_on_key_one("by enter");
            ui.text_entry.emit_activate();
            assert_eq!(rig.stored(1), Some(emit("by enter")));
            // Enter reaches the form's key handler, which saves before the field acts on it.
            rig.select_key(3);
            rig.type_event("by key");
            ui.text_entry.grab_focus();
            let keys: gtk::EventControllerKey = form_controller(ui, "autosave-enter");
            keys.emit_by_name::<bool>(
                "key-pressed",
                &[
                    &gtk::gdk::Key::Return,
                    &13u32,
                    &gtk::gdk::ModifierType::empty(),
                ],
            );
            assert_eq!(rig.stored(3), Some(emit("by key")));
            // Focus leaving the form.
            rig.select_key(4);
            ui.action_picker.set_selected(4);
            rig.focus(&ui.text_entry);
            ui.text_entry.set_text("by focus");
            assert!(ui.autosave.is_waiting());
            rig.focus(&rig.button("Test action"));
            assert_eq!(rig.stored(4), Some(emit("by focus")));
            assert!(!ui.autosave.is_waiting());
            assert_eq!(rig.answer().writes, 3);
        })
    });
}

#[test]
fn enter_in_a_multi_line_field_adds_a_line_and_saves_nothing() {
    run_gtk_test(|| {
        catalog_fixture("autosave-newline", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let ui = rig.ui();
            rig.select_key(3);
            ui.action_picker.set_selected(2);
            ui.application_entry.set_text("app");
            ui.autosave.flush();
            ui.args_view.buffer().set_text("one");
            assert!(ui.autosave.is_waiting());
            ui.args_view.grab_focus();
            let keys: gtk::EventControllerKey = form_controller(ui, "autosave-enter");
            keys.emit_by_name::<bool>(
                "key-pressed",
                &[
                    &gtk::gdk::Key::Return,
                    &13u32,
                    &gtk::gdk::ModifierType::empty(),
                ],
            );
            assert!(ui.autosave.is_waiting(), "Enter belongs to the text there");
        })
    });
}

// --- A typed edit goes to the control it was typed for ------------------------------------

#[test]
fn a_typed_edit_is_saved_before_the_selection_moves() {
    run_gtk_test(|| {
        catalog_fixture("autosave-selection", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let ui = rig.ui();
            // Another key on the preview.
            rig.pending_on_key_one("one");
            rig.select_key(2);
            assert_eq!(rig.stored(1), Some(emit("one")));
            assert_eq!(
                rig.stored(2),
                Some(command("original")),
                "key 2 is untouched"
            );
            assert_eq!(ui.control_number(), Some(2));
            assert_eq!(ui.text_entry.text(), "original");
            // Another number in the picker.
            rig.pending_on_key_one("two");
            ui.control_number_picker.set_selected(4);
            assert_eq!(rig.stored(1), Some(emit("two")));
            // Another kind of control.
            rig.pending_on_key_one("three");
            ui.control_picker.set_selected(1);
            assert_eq!(rig.stored(1), Some(emit("three")));
            assert_eq!(
                rig.stored(5),
                None,
                "it did not land on the newly shown control"
            );
            assert!(no_dialog(), "nothing asks");
            let worked = rig.answer();
            assert!(worked.executed.is_empty());
        })
    });
}

#[test]
fn a_typed_edit_is_saved_before_the_event_or_the_hold_changes() {
    run_gtk_test(|| {
        catalog_fixture("autosave-event", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let ui = rig.ui();
            // A dial's events.
            ui.select_control(ControlKind::Encoder, Some(1), true)
                .unwrap();
            ui.load_selected_binding(layers);
            rig.type_event("pressed");
            ui.event_picker.set_selected(1);
            assert_eq!(
                layers.borrow().binding("Base", &Trigger::EncoderPress(1)),
                Some(emit("pressed")),
                "the press, not the clockwise turn the picker moved to"
            );
            assert_eq!(
                layers
                    .borrow()
                    .binding("Base", &Trigger::EncoderClockwise(1)),
                None
            );
            // A key's hold.
            rig.select_key(1);
            rig.type_event("tapped");
            ui.hold_toggle.set_active(true);
            assert_eq!(
                rig.stored(1),
                Some(emit("tapped")),
                "the press, not the hold"
            );
            assert_eq!(layers.borrow().binding("Base", &Trigger::KeyHold(1)), None);
        })
    });
}

#[test]
fn a_typed_edit_is_saved_before_the_page_the_profile_or_the_focus_changes() {
    run_gtk_test(|| {
        catalog_fixture("autosave-navigation", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let ui = rig.ui();
            let runtime = rig.runtime();
            // A page change.
            rig.pending_on_key_one("on base");
            runtime.execute("go".into(), Action::SwitchLayer("Studio".into()));
            assert_eq!(layers.borrow().active(), "Studio");
            assert_eq!(rig.stored(1), Some(emit("on base")));
            assert_eq!(
                layers.borrow().binding("Studio", &Trigger::KeyPress(1)),
                None,
                "not the page that came into view"
            );
            // A profile chosen in the tree.
            tree_support::choose_profile(runtime, "Base");
            assert_eq!(layers.borrow().active(), "Base");
            rig.pending_on_key_one("again");
            tree_support::choose_profile(runtime, "Studio");
            assert_eq!(layers.borrow().active(), "Studio");
            assert_eq!(rig.stored(1), Some(emit("again")));
            assert_eq!(ui.text_entry.text(), "");
        })
    });
}

#[test]
fn a_focus_switch_saves_the_pending_edit_without_making_the_profile_manual() {
    run_gtk_test(|| {
        catalog_fixture("autosave-focus", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let runtime = rig.runtime();
            // Studio is selected by the application "studio-app" having focus.
            tree_support::run(runtime, "Studio", "Automatic switching\u{2026}");
            let rule = runtime.rule_form().popover().clone();
            tree_support::entries(&rule)[0].set_text("studio-app");
            tree_support::primary(&rule).emit_clicked();
            rule.popdown();
            let focused = |class: &str| {
                Ok(Some(sdeck_plus::app_focus::FocusedApplication {
                    window_class: class.into(),
                    executable: None,
                }))
            };
            rig.pending_on_key_one("typed");
            runtime.focus_changed(focused("studio-app"));
            assert_eq!(
                layers.borrow().active(),
                "Studio",
                "focus picked the profile"
            );
            assert_eq!(
                rig.stored(1),
                Some(emit("typed")),
                "saved to the page it was typed on"
            );
            // Saving was not the user choosing Studio: focus leaving returns to Base.
            runtime.focus_changed(Ok(None));
            assert_eq!(layers.borrow().active(), "Base");
        })
    });
}

#[test]
fn test_action_import_export_and_key_swap_save_the_pending_edit_first() {
    run_gtk_test(|| {
        catalog_fixture("autosave-operations", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let runtime = rig.runtime();
            let ui = rig.ui();
            // Export: the bundle is written from a store that holds the edit.
            rig.pending_on_key_one("exported");
            runtime.export_configuration(rig.root().join("out.sdeck-plus.json"));
            assert_eq!(rig.stored(1), Some(emit("exported")));
            let commands: Vec<_> = requests.try_iter().collect();
            let saved_at = commands
                .iter()
                .position(|command| matches!(command, LayerCommand::SaveBinding(..)))
                .expect("the edit was queued");
            let export_at = commands
                .iter()
                .position(|command| matches!(command, LayerCommand::ExportConfiguration { .. }))
                .expect("the export was queued");
            assert!(
                saved_at < export_at,
                "the edit is written before the export"
            );
            if let LayerCommand::ExportConfiguration { store, .. } = &commands[export_at] {
                assert_eq!(
                    store.binding("Base", &Trigger::KeyPress(1)),
                    Some(emit("exported"))
                );
            }
            runtime.complete_configuration_export(
                &rig.root().join("out.sdeck-plus.json"),
                Err("test".into()),
            );
            // Import.
            rig.pending_on_key_one("imported");
            runtime.import_configuration(rig.root().join("in.sdeck-plus.json"));
            let commands: Vec<_> = requests.try_iter().collect();
            let saved_at = commands
                .iter()
                .position(|command| matches!(command, LayerCommand::SaveBinding(..)))
                .expect("the edit was queued before the import");
            let import_at = commands
                .iter()
                .position(|command| matches!(command, LayerCommand::ImportConfiguration { .. }))
                .expect("the import was queued");
            assert!(saved_at < import_at);
            assert_eq!(rig.stored(1), Some(emit("imported")));
            runtime.complete_configuration_import(&rig.root(), Err("test".into()));
            while requests.try_recv().is_ok() {}
            // Key swap: the key's binding moves with the key after it was saved.
            rig.pending_on_key_one("swapped");
            assert!(runtime.swap_keys("Base", 1, 3));
            let commands: Vec<_> = requests.try_iter().collect();
            let saved_at = commands
                .iter()
                .position(|command| matches!(command, LayerCommand::SaveBinding(..)))
                .expect("the edit was queued before the swap");
            let swap_at = commands
                .iter()
                .position(|command| matches!(command, LayerCommand::SwapKeys { .. }))
                .expect("the swap was queued");
            assert!(saved_at < swap_at);
            if let LayerCommand::SwapKeys { store, .. } = &commands[swap_at] {
                assert_eq!(
                    store.binding("Base", &Trigger::KeyPress(1)),
                    Some(emit("swapped"))
                );
            }
            runtime.complete_key_swap("Base", 1, 3, Err("test".into()));
            // Test action: the saved action runs, after the edit is saved.
            while requests.try_recv().is_ok() {}
            rig.select_key(4);
            ui.action_picker.set_selected(1);
            ui.text_entry.set_text("echo tested");
            rig.click("Test action");
            assert_eq!(rig.stored(4), Some(command("echo tested")));
            let commands: Vec<_> = requests.try_iter().collect();
            let saved_at = commands
                .iter()
                .position(|command| matches!(command, LayerCommand::SaveBinding(..)))
                .expect("saved first");
            let ran_at = commands
                .iter()
                .position(|command| {
                    matches!(command, LayerCommand::Execute { action, .. }
                        if *action == command_of("echo tested"))
                })
                .expect("the saved action ran");
            assert!(saved_at < ran_at);
        })
    });
}

fn command_of(text: &str) -> Action {
    command(text)
}

#[test]
fn an_assignment_from_the_library_and_a_dial_preset_save_the_pending_edit_first() {
    run_gtk_test(|| {
        catalog_fixture("autosave-library", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            rig.pending_on_key_one("before the drop");
            assert!(catalog_drop(widgets, "Mute", 2));
            assert_eq!(rig.stored(1), Some(emit("before the drop")));
            assert_eq!(rig.stored(3), Some(media(MediaCommand::Mute)));
            rig.select_key(1);
            rig.type_event("before the preset");
            assert!(preset_drop(widgets, "Volume", 0));
            assert_eq!(rig.stored(1), Some(emit("before the preset")));
            assert_eq!(
                layers
                    .borrow()
                    .binding("Base", &Trigger::EncoderClockwise(1)),
                Some(media(MediaCommand::VolumeUp))
            );
            assert!(rig.answer().executed.is_empty(), "assigning never runs");
        })
    });
}

// --- Forms that cannot be saved ------------------------------------------------------------

#[test]
fn an_unfinished_form_keeps_the_old_binding_and_leaving_it_drops_the_draft() {
    run_gtk_test(|| {
        catalog_fixture("autosave-unfinished", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let ui = rig.ui();
            rig.select_key(2);
            assert_eq!(ui.text_entry.text(), "original");
            ui.text_entry.set_text("");
            let line = rig.line();
            assert!(line.starts_with("Not saved yet: "), "{line}");
            assert!(ui.autosave.status().has_css_class("feedback-warning"));
            assert_eq!(
                rig.stored(2),
                Some(command("original")),
                "the old binding stays"
            );
            assert!(requests.try_recv().is_err(), "nothing is written");
            assert!(ui.is_dirty());
            assert!(!ui.autosave.is_waiting(), "there is nothing to wait for");
            // Leaving drops the draft, without a prompt, and says the old binding stays.
            rig.select_key(1);
            assert!(no_dialog());
            assert_eq!(rig.stored(2), Some(command("original")));
            let line = rig.line();
            assert!(line.contains("keeps its previous binding"), "{line}");
            assert!(line.contains("Key 2"), "{line}");
            assert!(requests.try_recv().is_err());
            rig.select_key(2);
            assert_eq!(ui.text_entry.text(), "original", "the draft is gone");
            assert!(!ui.is_dirty());
        })
    });
}

#[test]
fn a_form_that_becomes_valid_saves_and_one_typed_back_to_the_stored_binding_does_not() {
    run_gtk_test(|| {
        catalog_fixture("autosave-valid", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let ui = rig.ui();
            rig.select_key(3);
            ui.action_picker.set_selected(1);
            assert!(rig.line().starts_with("Not saved yet: "));
            ui.text_entry.set_text("echo ok");
            ui.autosave.flush();
            assert_eq!(rig.stored(3), Some(command("echo ok")));
            assert!(!rig.line().starts_with("Not saved yet"));
            while requests.try_recv().is_ok() {}
            // Typing the same text again changes nothing, so nothing is written.
            ui.text_entry.set_text("echo oops");
            ui.text_entry.set_text("echo ok");
            assert!(!ui.autosave.is_waiting(), "back to what is stored");
            ui.autosave.flush();
            assert!(requests.try_recv().is_err());
            assert_eq!(rig.steps(), 1);
        })
    });
}

#[test]
fn test_action_runs_what_is_saved_and_refuses_a_form_that_cannot_be_saved() {
    run_gtk_test(|| {
        catalog_fixture("autosave-test-action", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let ui = rig.ui();
            rig.select_key(2);
            while requests.try_recv().is_ok() {}
            // Valid: runs the saved action.
            rig.click("Test action");
            let ran: Vec<_> = requests
                .try_iter()
                .filter_map(|command| match command {
                    LayerCommand::Execute { action, .. } => Some(action),
                    _ => None,
                })
                .collect();
            assert_eq!(ran, [command("original")]);
            // Invalid: refuses, with the inline message, and the saved action does not run.
            ui.text_entry.set_text("");
            rig.click("Test action");
            assert!(rig.line().starts_with("Not saved yet: "), "{}", rig.line());
            assert!(
                requests.try_iter().all(|queued| !matches!(
                    queued,
                    LayerCommand::Execute { .. } | LayerCommand::SaveBinding(..)
                )),
                "nothing ran and nothing was saved"
            );
            assert_eq!(rig.stored(2), Some(command("original")));
        })
    });
}

#[test]
fn a_catalog_assignment_saves_at_once_and_one_that_needs_input_activates_once_valid() {
    run_gtk_test(|| {
        catalog_fixture("autosave-catalog", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let ui = rig.ui();
            // A drop.
            assert!(catalog_drop(widgets, "Play / pause", 2));
            assert_eq!(rig.stored(3), Some(media(MediaCommand::PlayPause)));
            assert_eq!(rig.steps(), 1);
            // A click on the selected control.
            rig.select_key(4);
            catalog_row(widgets, "Mute").emit_clicked();
            assert_eq!(rig.stored(4), Some(media(MediaCommand::Mute)));
            assert_eq!(rig.steps(), 2);
            // An action that needs input shows its form and says what is missing.
            while requests.try_recv().is_ok() {}
            assert!(catalog_drop(widgets, "Run command", 4));
            assert_eq!(rig.stored(5), None, "nothing is active yet");
            assert!(rig.line().starts_with("Not saved yet: "), "{}", rig.line());
            assert_eq!(ui.action_kind(), ActionKind::RunCommand);
            assert!(requests.try_recv().is_err());
            ui.text_entry.set_text("echo input");
            ui.autosave.flush();
            assert_eq!(rig.stored(5), Some(command("echo input")));
            // Every assignment is one step of the history, and Undo takes them back in order.
            assert_eq!(rig.steps(), 3);
            ui.autosave.undo_button().emit_clicked();
            assert_eq!(rig.stored(5), None);
            ui.autosave.undo_button().emit_clicked();
            assert_eq!(rig.stored(4), None);
            ui.autosave.undo_button().emit_clicked();
            assert_eq!(rig.stored(3), None);
            assert!(!ui.autosave.undo_button().is_sensitive());
            assert!(
                rig.answer().executed.is_empty(),
                "assigning and undoing never run"
            );
        })
    });
}

// --- Undo -----------------------------------------------------------------------------------

#[test]
fn typing_a_word_is_one_history_step_and_one_saved_toast() {
    run_gtk_test(|| {
        catalog_fixture("autosave-burst", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let ui = rig.ui();
            ui.autosave.set_pause(Duration::from_millis(30));
            rig.select_key(3);
            ui.action_picker.set_selected(4);
            ui.text_entry.set_text("hel");
            let watched = layers.clone();
            run_until("the first save", move || {
                watched
                    .borrow()
                    .binding("Base", &Trigger::KeyPress(3))
                    .is_some()
            });
            rig.answer();
            assert_eq!(rig.toast().label.text(), "Saved");
            assert!(rig.toast().action.is_visible());
            assert_eq!(rig.toast().action.label().as_deref(), Some("Undo"));
            assert_eq!(rig.line(), "Autosaved");
            // The word goes on after the pause: the same step, and no second toast.
            rig.toast().root.set_reveal_child(false);
            ui.text_entry.set_text("hello");
            let watched = layers.clone();
            run_until("the second save", move || {
                watched.borrow().binding("Base", &Trigger::KeyPress(3)) == Some(emit("hello"))
            });
            rig.answer();
            assert_eq!(rig.steps(), 1, "typing a word is one step");
            assert!(
                !rig.toast().root.reveals_child(),
                "the toast is once per burst"
            );
            // Enter ends the burst: the next word is a step of its own.
            ui.text_entry.emit_activate();
            ui.text_entry.set_text("hello world");
            ui.autosave.flush();
            assert_eq!(rig.steps(), 2);
            rig.answer();
            // Undo takes back one step at a time, each to what it found.
            ui.autosave.undo_button().emit_clicked();
            assert_eq!(rig.stored(3), Some(emit("hello")));
            ui.autosave.undo_button().emit_clicked();
            assert_eq!(rig.stored(3), None, "the whole word goes in one step");
            assert!(!ui.autosave.undo_button().is_sensitive());
            let worked = rig.answer();
            assert!(worked.executed.is_empty(), "undoing runs nothing");
            assert_eq!(rig.on_disk(3), None);
        })
    });
}

#[test]
fn the_toasts_undo_takes_the_edit_back_and_the_button_follows_the_history() {
    run_gtk_test(|| {
        catalog_fixture("autosave-toast-undo", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let ui = rig.ui();
            rig.select_key(3);
            ui.action_picker.set_selected(0);
            assert!(!rig.toast().root.reveals_child(), "nothing is saved yet");
            rig.answer();
            assert!(rig.toast().root.reveals_child());
            assert!(ui.autosave.undo_button().is_sensitive());
            rig.toast().action.emit_clicked();
            assert_eq!(rig.stored(3), None);
            assert!(!ui.autosave.undo_button().is_sensitive());
            assert!(!rig.toast().root.reveals_child());
            // The form shows what the control holds again.
            assert_eq!(ui.action_kind(), ActionKind::None);
        })
    });
}

#[test]
fn undo_refuses_when_the_control_changed_since_and_changes_nothing() {
    run_gtk_test(|| {
        catalog_fixture("autosave-conflict", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let ui = rig.ui();
            rig.select_key(3);
            rig.type_event("mine");
            ui.autosave.flush();
            rig.answer();
            // The control is changed behind the history's back.
            layers
                .borrow_mut()
                .bind("Base", Trigger::KeyPress(3), emit("someone else"))
                .unwrap();
            let before = held(layers);
            ui.autosave.undo_button().emit_clicked();
            assert_eq!(held(layers), before, "nothing changed");
            assert_eq!(rig.stored(3), Some(emit("someone else")));
            assert!(
                rig.line().contains("changed after that edit"),
                "{}",
                rig.line()
            );
            assert!(rig.toast().label.text().contains("changed after that edit"));
            assert!(rig.toast().tone.has_css_class("feedback-error"));
            assert!(requests.try_recv().is_err(), "no write was queued");
            assert!(
                !ui.autosave.undo_button().is_sensitive(),
                "the step is spent"
            );
        })
    });
}

#[test]
fn the_history_keeps_fifty_edits() {
    run_gtk_test(|| {
        catalog_fixture("autosave-cap", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let ui = rig.ui();
            rig.select_key(3);
            ui.action_picker.set_selected(4);
            for number in 0..HISTORY_LIMIT + 10 {
                ui.text_entry.set_text(&number.to_string());
                ui.autosave.flush();
            }
            assert_eq!(rig.steps(), HISTORY_LIMIT);
            rig.answer();
            for _ in 0..HISTORY_LIMIT {
                ui.autosave.undo_button().emit_clicked();
            }
            assert!(
                !ui.autosave.undo_button().is_sensitive(),
                "all fifty are taken back"
            );
            // The ten oldest are gone: the control holds the value that came before the fifty.
            assert_eq!(rig.stored(3), Some(emit("9")));
            ui.autosave.undo_button().emit_clicked();
            assert_eq!(rig.stored(3), Some(emit("9")));
        })
    });
}

#[test]
fn a_failed_write_is_reported_never_shown_as_saved_and_leaves_no_step() {
    run_gtk_test(|| {
        catalog_fixture("autosave-failure", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let ui = rig.ui();
            rig.select_key(3);
            // The disk refuses: layers.conf is a directory.
            let path = layers.borrow().root().join("layers.conf");
            let original = std::fs::read(&path).unwrap();
            std::fs::remove_file(&path).unwrap();
            std::fs::create_dir(&path).unwrap();
            rig.type_event("lost");
            ui.autosave.flush();
            assert_eq!(rig.steps(), 1, "while the write is on its way");
            assert!(rig.line() != "Autosaved", "not saved yet: {}", rig.line());
            rig.answer();
            assert_eq!(rig.steps(), 0, "its step went away");
            assert!(!ui.autosave.undo_button().is_sensitive());
            let line = rig.line();
            assert!(line.starts_with("Could not save binding: "), "{line}");
            assert!(line.contains("Key 3"), "names the control: {line}");
            assert_ne!(line, "Autosaved");
            assert!(rig.toast().tone.has_css_class("feedback-error"));
            assert!(
                !rig.toast().action.is_visible(),
                "no Undo for what was not saved"
            );
            assert_eq!(rig.stored(3), None, "memory does not run ahead of the disk");
            assert!(ui.is_dirty(), "the form does not claim it is saved");
            assert_eq!(ui.text_entry.text(), "lost", "the typed edit is kept");
            // With the disk back, editing again saves and reads as saved.
            std::fs::remove_dir(&path).unwrap();
            std::fs::write(&path, original).unwrap();
            ui.text_entry.set_text("kept");
            ui.autosave.flush();
            rig.answer();
            assert_eq!(rig.line(), "Autosaved");
            assert_eq!(rig.on_disk(3), Some(emit("kept")));
            assert_eq!(rig.steps(), 1);
        })
    });
}

#[test]
fn remove_acts_at_once_and_undo_goes_through_the_same_history() {
    run_gtk_test(|| {
        catalog_fixture("autosave-remove", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let ui = rig.ui();
            rig.select_key(3);
            rig.type_event("edited");
            ui.autosave.flush();
            rig.select_key(2);
            rig.click("Remove");
            assert_eq!(rig.stored(2), None, "removed at once");
            assert_eq!(rig.steps(), 2, "the edit and the removal");
            assert_eq!(rig.toast().label.text(), "Control configuration removed.");
            assert!(rig.toast().action.is_visible());
            // The Undo button takes the removal back first (the latest step), then the edit.
            ui.autosave.undo_button().emit_clicked();
            assert_eq!(rig.stored(2), Some(command("original")));
            assert_eq!(rig.stored(3), Some(emit("edited")));
            ui.autosave.undo_button().emit_clicked();
            assert_eq!(rig.stored(3), None);
            // A removal pending text is saved first: Remove acts on what is saved.
            rig.select_key(2);
            ui.text_entry.set_text("typed last");
            rig.click("Remove");
            assert_eq!(rig.stored(2), None);
            ui.autosave.undo_button().emit_clicked();
            assert_eq!(rig.stored(2), Some(command("typed last")));
            assert!(
                rig.answer().executed.is_empty(),
                "removing and undoing never run"
            );
        })
    });
}

#[test]
fn a_background_success_never_erases_the_saved_toast() {
    run_gtk_test(|| {
        catalog_fixture("autosave-toast", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let ui = rig.ui();
            rig.select_key(3);
            ui.action_picker.set_selected(0);
            rig.answer();
            let toast = rig.toast();
            assert_eq!(toast.label.text(), "Saved");
            assert!(toast.action.is_visible());
            // Other results arriving in the background: a write nobody asked the form for, a
            // profile save, a success of any kind.
            let snapshot = layers.borrow().clone();
            assert!(rig.runtime().save_binding(snapshot));
            rig.answer();
            toast.show_background("Profile saved successfully.", false);
            assert_eq!(toast.label.text(), "Saved");
            assert!(toast.action.is_visible(), "Undo is still on offer");
            // A failure always shows.
            toast.show_background("Could not save profile", true);
            assert_eq!(toast.label.text(), "Could not save profile");
            assert!(!toast.action.is_visible());
        })
    });
}

#[test]
fn ctrl_z_undoes_only_when_focus_is_not_in_a_text_field() {
    run_gtk_test(|| {
        catalog_fixture("autosave-ctrl-z", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let ui = rig.ui();
            let window = widgets
                .root
                .root()
                .and_downcast::<ApplicationWindow>()
                .expect("the body is in its window");
            let shortcut = || {
                let controllers = window.observe_controllers();
                (0..controllers.n_items())
                    .find_map(|index| {
                        controllers
                            .item(index)?
                            .downcast::<gtk::ShortcutController>()
                            .ok()
                    })
                    .and_then(|controller| controller.item(0)?.downcast::<gtk::Shortcut>().ok())
                    .expect("the window has the Undo shortcut")
            };
            rig.select_key(3);
            ui.action_picker.set_selected(0);
            rig.answer();
            assert_eq!(rig.steps(), 1);
            // In a text field the field keeps Ctrl+Z.
            ui.text_entry.grab_focus();
            assert!(autosave::focus_is_in_text(&window));
            let handled = shortcut().action().unwrap().activate(
                gtk::ShortcutActionFlags::empty(),
                &window,
                None,
            );
            assert!(!handled, "the shortcut stays out of the way");
            assert_eq!(rig.steps(), 1);
            assert!(rig.stored(3).is_some());
            // Elsewhere it undoes.
            key_button(&widgets.key_labels[0]).grab_focus();
            assert!(!autosave::focus_is_in_text(&window));
            let handled = shortcut().action().unwrap().activate(
                gtk::ShortcutActionFlags::empty(),
                &window,
                None,
            );
            assert!(handled);
            assert_eq!(rig.stored(3), None);
            assert_eq!(rig.steps(), 0);
            // Undo has nothing left, and says so.
            ui.autosave.undo();
            assert_eq!(rig.line(), "Nothing to undo.");
        })
    });
}

// --- An import or a key swap in flight ----------------------------------------------------

#[test]
fn an_edit_refused_by_an_import_waits_for_it_and_saves_when_it_ends() {
    run_gtk_test(|| {
        catalog_fixture("autosave-import-retry", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let ui = rig.ui();
            let runtime = rig.runtime();
            rig.select_key(3);
            ui.action_picker.set_selected(4);
            rig.answer();
            runtime.import_configuration(rig.root().join("bundle.sdeck-plus.json"));
            while requests.try_recv().is_ok() {}
            let before = held(layers);
            ui.text_entry.set_text("during the import");
            assert_eq!(ui.autosave.flush(), Flush::Held);
            assert_eq!(held(layers), before, "the stores are not touched");
            assert!(requests.try_recv().is_err(), "nothing is queued");
            assert!(ui.status.text().contains("import is in progress"));
            assert!(rig.line().starts_with("Not saved yet"), "{}", rig.line());
            assert!(ui.is_dirty(), "the edit is still pending");
            // The import fails: nothing changed, so the edit saves.
            runtime.complete_configuration_import(&rig.root(), Err("test".into()));
            assert_eq!(rig.stored(3), Some(emit("during the import")));
            assert!(matches!(
                requests.try_recv(),
                Ok(LayerCommand::SaveBinding(..))
            ));
            assert!(!ui.is_dirty());
        })
    });
}

#[test]
fn an_edit_an_import_made_stale_is_reported_not_lost_silently() {
    run_gtk_test(|| {
        catalog_fixture("autosave-import-stale", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let ui = rig.ui();
            let runtime = rig.runtime();
            rig.select_key(3);
            ui.action_picker.set_selected(4);
            rig.answer();
            runtime.import_configuration(rig.root().join("bundle.sdeck-plus.json"));
            while requests.try_recv().is_ok() {}
            ui.text_entry.set_text("mine");
            assert_eq!(ui.autosave.flush(), Flush::Held);
            // The import installs a configuration in which key 3 holds something else.
            let root = rig.root();
            let mut imported = LayerStore::open_at(&root).unwrap();
            imported
                .bind("Base", Trigger::KeyPress(3), emit("imported"))
                .unwrap();
            imported.persist().unwrap();
            runtime.complete_configuration_import(&root, Ok(None));
            assert_eq!(rig.stored(3), Some(emit("imported")), "the import wins");
            assert!(
                rig.toast()
                    .label
                    .text()
                    .contains("Key 3 changed while the import ran"),
                "{}",
                rig.toast().label.text()
            );
            assert!(rig.toast().tone.has_css_class("feedback-error"));
            assert!(rig.line().contains("was not applied"), "{}", rig.line());
            assert!(requests
                .try_iter()
                .all(|command| !matches!(command, LayerCommand::SaveBinding(..))));
        })
    });
}

#[test]
fn a_dial_preset_refused_by_an_import_changes_nothing_and_says_why() {
    run_gtk_test(|| {
        catalog_fixture("autosave-preset-refused", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let ui = rig.ui();
            let runtime = rig.runtime();
            runtime.import_configuration(rig.root().join("bundle.sdeck-plus.json"));
            while requests.try_recv().is_ok() {}
            let before = held(layers);
            assert!(!preset_drop(widgets, "Volume", 0), "the drop is refused");
            assert_eq!(held(layers), before, "the store is unchanged");
            assert!(requests.try_recv().is_err(), "nothing is queued");
            let message = rig.toast().label.text().to_string();
            assert!(message.contains("import is in progress"), "{message}");
            assert!(
                !message.contains("worker"),
                "the clear message is kept: {message}"
            );
            assert!(ui.status.text().contains("import is in progress"));
            assert!(rig.toast().tone.has_css_class("feedback-error"));
            assert_eq!(rig.steps(), 0);
            runtime.complete_configuration_import(&rig.root(), Err("test".into()));
            assert!(
                preset_drop(widgets, "Volume", 0),
                "it works again once the import ends"
            );
        })
    });
}

#[test]
fn a_preset_that_fails_midway_leaves_the_store_unchanged() {
    run_gtk_test(|| {
        catalog_fixture("autosave-preset-invalid", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let ui = rig.ui();
            // The page the preset is for goes away behind the form's back.
            let names = layers.borrow().names();
            assert!(names.contains(&"Studio".to_owned()));
            rig.select_key(1);
            select_string(&ui.layer_model, &ui.layer_picker, "Studio");
            layers.borrow_mut().remove("Studio").unwrap();
            let before = held(layers);
            assert!(!preset_drop(widgets, "Volume", 0));
            assert_eq!(held(layers), before);
            assert!(rig
                .toast()
                .label
                .text()
                .starts_with("Could not assign Volume: "));
            assert!(rig.toast().tone.has_css_class("feedback-error"));
        })
    });
}

// --- Leaving a field, and an unfinished form that stays --------------------------------------

#[test]
fn leaving_a_field_saves_it_without_waiting_for_the_pause() {
    run_gtk_test(|| {
        catalog_fixture("autosave-leave-field", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let ui = rig.ui();
            // From one field to the next one inside the form.
            rig.select_key(3);
            ui.action_picker.set_selected(2);
            rig.focus(&ui.application_entry);
            ui.application_entry.set_text("firefox");
            assert!(ui.autosave.is_waiting());
            rig.focus(&ui.args_view);
            assert!(!ui.autosave.is_waiting(), "leaving the field saves");
            assert!(
                format!("{:?}", rig.stored(3)).contains("firefox"),
                "{:?}",
                rig.stored(3)
            );
            // A live information field, in step 2.
            rig.select_key(4);
            ui.info_toggle.set_active(true);
            let weather = InfoSource::ALL
                .iter()
                .position(|source| *source == InfoSource::Weather)
                .unwrap();
            ui.info_source.set_selected(u32::try_from(weather).unwrap());
            let mut page = ui.info_location.clone().upcast::<gtk::Widget>();
            while let Some(parent) = page.parent() {
                if let Some(tabs) = parent.downcast_ref::<gtk::Stack>() {
                    tabs.set_visible_child(&page);
                }
                page = parent;
            }
            wait_for_frame(&rig.window());
            rig.focus(&ui.info_location);
            ui.info_location.set_text("Madrid");
            assert!(ui.autosave.is_waiting());
            rig.focus(&key_button(&widgets.key_labels[3]));
            assert!(!ui.autosave.is_waiting(), "leaving the field saves");
            assert_eq!(
                sdeck_plus::info::load_location(&rig.root()).as_deref(),
                Some("Madrid")
            );
        })
    });
}

#[test]
fn leaving_the_form_keeps_the_unfinished_edit_and_test_action_still_refuses() {
    run_gtk_test(|| {
        catalog_fixture("autosave-leave-unfinished", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let ui = rig.ui();
            rig.select_key(2);
            rig.focus(&ui.text_entry);
            ui.text_entry.set_text("");
            assert!(rig.line().starts_with("Not saved yet: "), "{}", rig.line());
            while requests.try_recv().is_ok() {}
            // A click on Test action takes the focus out of the form first, on the same control.
            let test = rig.button("Test action");
            rig.focus(&test);
            test.emit_clicked();
            assert!(rig.line().starts_with("Not saved yet: "), "{}", rig.line());
            assert!(
                requests.try_iter().all(|queued| !matches!(
                    queued,
                    LayerCommand::Execute { .. } | LayerCommand::SaveBinding(..)
                )),
                "nothing ran and nothing was saved"
            );
            assert_eq!(rig.stored(2), Some(command("original")));
            assert_eq!(
                ui.text_entry.text(),
                "",
                "the form still shows what was typed"
            );
        })
    });
}

#[test]
fn a_field_signal_between_a_picker_move_and_the_reload_writes_nowhere() {
    run_gtk_test(|| {
        catalog_fixture("autosave-stale-signal", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let ui = rig.ui();
            ui.select_control(ControlKind::Encoder, Some(1), true)
                .unwrap();
            ui.load_selected_binding(layers);
            ui.action_picker.set_selected(4);
            let before = held(layers);
            {
                // The picker shows the clockwise turn already; the form still shows the press.
                let _frozen = ui.event_picker.freeze_notify();
                ui.event_picker.set_selected(1);
                ui.text_entry.set_text("from the old form");
            }
            ui.autosave.flush();
            assert_eq!(
                layers
                    .borrow()
                    .binding("Base", &Trigger::EncoderClockwise(1)),
                None,
                "what the old form reported is not the turn's"
            );
            assert_eq!(held(layers), before);
        })
    });
}

#[test]
fn a_number_typed_into_a_plugin_field_is_saved_like_any_other_number() {
    run_gtk_test(|| {
        catalog_fixture("autosave-plugin-number", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let ui = rig.ui();
            let root = PluginRoot::new("autosave-number");
            ui.plugins.load(root.0.clone());
            enable(widgets, "Demo");
            assert!(catalog_drop(widgets, "Send message", 2));
            ui.plugin_editor.set_text("channel", "general");
            ui.autosave.flush();
            rig.answer();
            let level = || match rig.stored(3) {
                Some(Action::Feature(FeatureAction::Plugin(binding))) => {
                    binding.settings["level"].clone()
                }
                other => panic!("{other:?}"),
            };
            assert_eq!(level(), 10);
            // Looking at it again writes nothing.
            rig.select_key(1);
            rig.select_key(3);
            assert!(requests.try_recv().is_err());
            let spin = descendants_of::<gtk::SpinButton>(ui.plugin_editor.upcast_ref())
                .pop()
                .expect("the integer field");
            // Typed, without Enter and without leaving the field.
            spin.set_text("42");
            assert!(ui.autosave.is_waiting(), "the number waits for its pause");
            ui.autosave.flush();
            assert_eq!(level(), 42);
            assert!(!root.ran());
        })
    });
}

// --- Edits held back, and edits whose target goes away ----------------------------------------

#[test]
fn every_edit_held_by_a_key_swap_is_saved_when_it_ends_and_a_newer_one_supersedes() {
    run_gtk_test(|| {
        catalog_fixture("autosave-held", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let ui = rig.ui();
            let runtime = rig.runtime();
            rig.select_key(3);
            ui.action_picker.set_selected(4);
            rig.select_key(5);
            ui.action_picker.set_selected(4);
            assert!(runtime.swap_keys("Base", 1, 2));
            while requests.try_recv().is_ok() {}
            // Key 5: typed, then taken back to what it holds: nothing left to apply.
            ui.text_entry.set_text("taken back");
            assert_eq!(ui.autosave.flush(), Flush::Held);
            ui.action_picker.set_selected(7);
            // Key 3 and then key 4: two edits, both held.
            rig.select_key(3);
            ui.action_picker.set_selected(4);
            ui.text_entry.set_text("three");
            assert_eq!(ui.autosave.flush(), Flush::Held);
            rig.select_key(4);
            ui.action_picker.set_selected(0);
            assert!(
                requests.try_recv().is_err(),
                "nothing is queued during the swap"
            );
            assert_eq!(rig.stored(3), None);
            runtime.complete_key_swap("Base", 1, 2, Err("test".into()));
            assert_eq!(rig.stored(3), Some(emit("three")));
            assert_eq!(rig.stored(4), Some(Action::SwitchLayer("Base".into())));
            assert_eq!(rig.stored(5), None, "the superseded text is not applied");
        })
    });
}

/// A window over a + whose profile has its touch pages, as every session opens them.
fn with_touch_pages(tag: &str, check: impl FnOnce(&Rig<'_>)) {
    let Some(mut fixture) = model_fixture(tag, &PLUS, |store, images| {
        let organization = sdeck_plus::organization::Organization::in_memory(store);
        store
            .initialize_touchscreens(&organization, images)
            .unwrap();
    }) else {
        return;
    };
    let requests = fixture.requests.take().unwrap();
    check(&Rig::new(&fixture.widgets, &fixture.layers, &requests));
}

/// Select dial 1, as a click on it does.
fn select_dial(rig: &Rig<'_>) {
    rig.ui()
        .select_control(ControlKind::Encoder, Some(1), true)
        .unwrap();
    rig.ui().load_selected_binding(rig.layers);
}

/// The touch page in view.
fn touch_page(rig: &Rig<'_>) -> String {
    rig.layers
        .borrow()
        .touchscreen_owner("Base")
        .expect("the + has touch pages")
        .to_owned()
}

#[test]
fn a_dial_edit_held_by_a_key_swap_stays_on_its_touch_page_after_the_page_changed() {
    run_gtk_test(|| {
        with_touch_pages("autosave-held-touch", |rig| {
            let ui = rig.ui();
            let runtime = rig.runtime();
            let turn_page = |action| {
                runtime.execute(
                    "page".into(),
                    Action::Feature(FeatureAction::Touchscreen(action)),
                );
            };
            select_dial(rig);
            let first = touch_page(rig);
            rig.click("New touchscreen page");
            turn_page(TouchscreenAction::PreviousPage);
            assert_eq!(touch_page(rig), first);
            ui.action_picker.set_selected(4);
            assert!(runtime.swap_keys("Base", 1, 2));
            ui.text_entry.set_text("first page");
            assert_eq!(ui.autosave.flush(), Flush::Held);
            turn_page(TouchscreenAction::NextPage);
            assert_ne!(touch_page(rig), first);
            runtime.complete_key_swap("Base", 1, 2, Err("test".into()));
            let press = Trigger::EncoderPress(1);
            assert_eq!(
                rig.layers.borrow().binding(&first, &press),
                Some(emit("first page"))
            );
            assert_eq!(
                rig.layers.borrow().binding("Base", &press),
                None,
                "not the page in view"
            );
            assert_eq!(ui.autosave.history_len(), 1, "and it can be undone");
            ui.autosave.undo_button().emit_clicked();
            assert_eq!(rig.layers.borrow().binding(&first, &press), None);
        });
    });
}

#[test]
fn deleting_the_page_of_a_pending_edit_saves_it_first_and_reports_no_failure() {
    run_gtk_test(|| {
        with_touch_pages("autosave-delete-page", |rig| {
            let ui = rig.ui();
            select_dial(rig);
            let first = touch_page(rig);
            rig.click("New touchscreen page");
            assert_ne!(touch_page(rig), first);
            rig.type_event("gone with its page");
            assert!(ui.autosave.is_waiting());
            rig.click("Delete touchscreen page");
            rig.accept_confirmation();
            assert_eq!(touch_page(rig), first, "the page is deleted");
            assert!(!ui.autosave.has_unsaved());
            let toast = rig.toast().label.text();
            assert!(!toast.contains("Could not save"), "{toast}");
            assert!(!rig.line().contains("Could not"), "{}", rig.line());
        });
    });
}

#[test]
fn linking_a_folder_is_not_overwritten_by_the_pending_text() {
    run_gtk_test(|| {
        catalog_fixture("autosave-link", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let link = audio_folder(rig.runtime());
            rig.pending_on_key_one("typed before linking");
            link.emit_clicked();
            assert_eq!(
                rig.stored(1),
                Some(Action::Feature(FeatureAction::Navigation(
                    sdeck_plus::organization::NavigationAction::OpenFolder("Audio".into())
                )))
            );
        })
    });
}

// --- What the toast offers ----------------------------------------------------------------------

#[test]
fn an_undo_closes_the_toast_that_still_offered_it_and_no_other_offer() {
    run_gtk_test(|| {
        catalog_fixture("autosave-undone-toast", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let ui = rig.ui();
            rig.select_key(3);
            ui.action_picker.set_selected(0);
            rig.answer();
            assert!(rig.toast().offers_action());
            // The panel's button, with the "Saved" toast still up.
            ui.autosave.undo_button().emit_clicked();
            assert!(!rig.toast().offers_action(), "nothing stale is offered");
            assert!(!rig.toast().root.reveals_child());
            // Another offer, the only Undo of what it removed, is left alone.
            ui.action_picker.set_selected(0);
            rig.answer();
            rig.toast()
                .show_with_action("Background removed.", "Undo", Rc::new(|| {}));
            ui.autosave.undo_button().emit_clicked();
            assert_eq!(rig.stored(3), None);
            assert_eq!(rig.toast().label.text(), "Background removed.");
            assert!(rig.toast().offers_action());
        })
    });
}

#[test]
fn undo_before_the_disk_answers_offers_no_undo_for_another_edit() {
    run_gtk_test(|| {
        catalog_fixture("autosave-early-undo", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let ui = rig.ui();
            rig.select_key(3);
            ui.action_picker.set_selected(0);
            rig.answer();
            rig.toast().root.set_reveal_child(false);
            rig.select_key(4);
            ui.action_picker.set_selected(0);
            // Taken back before the write is answered: there is nothing new to offer Undo for.
            ui.autosave.undo_button().emit_clicked();
            assert_eq!(rig.stored(4), None);
            rig.answer();
            assert!(
                !rig.toast().offers_action(),
                "that Undo would take back key 3: {}",
                rig.toast().label.text()
            );
            assert_eq!(rig.stored(3), Some(Action::SwitchLayer("Base".into())));
        })
    });
}

#[test]
fn a_profile_saved_in_the_background_never_erases_the_saved_toast() {
    run_gtk_test(|| {
        let Some(mut fixture) = model_fixture("autosave-profile-toast", &PLUS, |_, _| {}) else {
            return;
        };
        let requests = fixture.requests.take().unwrap();
        let ui = &fixture.widgets.binding_ui;
        ui.select_control(ControlKind::Button, Some(1), true)
            .unwrap();
        ui.load_selected_binding(&fixture.layers);
        ui.action_picker.set_selected(0);
        for command in requests.try_iter().collect::<Vec<_>>() {
            if matches!(command, LayerCommand::SaveBinding(..)) {
                fixture
                    .widgets
                    .feature_runtime
                    .binding_save_answered(Ok(()));
            }
        }
        let toast = &fixture.widgets.toast;
        assert_eq!(toast.label.text(), "Saved");
        EventSurface {
            status: fixture.widgets.status.clone(),
            connection_detail: fixture.widgets.connection_detail.clone(),
            toast: toast.clone(),
            feature_runtime: fixture.widgets.feature_runtime.clone(),
            preview: fixture.widgets.preview.clone(),
            touch_status: fixture.widgets.touch_status.clone(),
            artwork: fixture.artwork.clone(),
            ticks: dial_totals(),
        }
        .apply_all(vec![MonitorEvent::ProfileSaveResult(Ok(()))], true);
        assert_eq!(toast.label.text(), "Saved");
        assert!(toast.offers_action(), "Undo is still on offer");
    });
}

// --- Failed writes: memory, disk and the message agree --------------------------------------

/// The real layer worker on its own thread, given one queued command at a time, so a test
/// decides which write meets a working disk. Its answers reach the window as they do in the app.
struct DiskWorker {
    commands: mpsc::Sender<LayerCommand>,
    events: mpsc::Receiver<MonitorEvent>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl DiskWorker {
    fn start() -> Self {
        let (commands, receiver) = mpsc::channel();
        let (output, events) = mpsc::channel();
        let thread = std::thread::spawn(move || {
            feature_runtime::run_worker(receiver, output, Default::default());
        });
        Self {
            commands,
            events,
            thread: Some(thread),
        }
    }

    /// Write `command` and hand its answer to the window; every write here answers.
    fn write(&self, rig: &Rig<'_>, command: LayerCommand) {
        self.commands.send(command).unwrap();
        let event = self
            .events
            .recv_timeout(Duration::from_secs(10))
            .expect("the worker answers");
        let widgets = rig.widgets;
        EventSurface {
            status: widgets.status.clone(),
            connection_detail: widgets.connection_detail.clone(),
            toast: widgets.toast.clone(),
            feature_runtime: widgets.feature_runtime.clone(),
            preview: widgets.preview.clone(),
            touch_status: widgets.touch_status.clone(),
            artwork: rig.artwork(),
            ticks: dial_totals(),
        }
        .apply_all(vec![event], true);
    }

    /// Write the next queued command.
    fn next(&self, rig: &Rig<'_>, what: &str) {
        let command = rig
            .requests
            .try_recv()
            .unwrap_or_else(|_| panic!("{what} is queued"));
        self.write(rig, command);
    }
}

impl Drop for DiskWorker {
    fn drop(&mut self) {
        let _ = self.commands.send(LayerCommand::Shutdown);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// `layers.conf` made unwritable while this lives; it holds what it held again afterwards.
struct Blocked {
    path: std::path::PathBuf,
    previous: Vec<u8>,
}

impl Blocked {
    fn layers(rig: &Rig<'_>) -> Self {
        let path = rig.root().join("layers.conf");
        let previous = std::fs::read(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        std::fs::write(path.join("sentinel"), b"keep").unwrap();
        Self { path, previous }
    }
}

impl Drop for Blocked {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.path).unwrap();
        std::fs::write(&self.path, &self.previous).unwrap();
    }
}

fn assert_memory_is_disk(rig: &Rig<'_>, keys: &[u8]) {
    for &key in keys {
        assert_eq!(
            rig.stored(key),
            rig.on_disk(key),
            "key {key}: memory and disk"
        );
    }
}

/// Key 3 and then key 4 given an action, as two queued writes.
fn two_queued_writes(rig: &Rig<'_>) {
    rig.select_key(3);
    rig.ui().action_picker.set_selected(0);
    rig.select_key(4);
    rig.ui().action_picker.set_selected(0);
}

#[test]
fn the_message_after_failed_writes_names_what_kept_its_previous_settings() {
    run_gtk_test(|| {
        catalog_fixture("autosave-recovered", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let worker = DiskWorker::start();
            two_queued_writes(&rig);
            {
                let _disk = Blocked::layers(&rig);
                worker.next(&rig, "the first write");
            }
            worker.next(&rig, "the second write");
            worker.next(&rig, "the closing write");
            assert!(requests.try_recv().is_err(), "one closing write only");
            assert_eq!(rig.stored(3), None, "the failed edit is taken back");
            assert!(rig.stored(4).is_some());
            assert_memory_is_disk(&rig, &[3, 4]);
            let message = rig.toast().label.text().to_string();
            assert!(message.starts_with("Could not save binding: "), "{message}");
            assert!(
                message.ends_with("Key 3 keeps its previous settings."),
                "{message}"
            );
            assert!(rig.toast().tone.has_css_class("feedback-error"));
            assert_eq!(rig.line(), message);
        })
    });
}

#[test]
fn a_disk_that_refuses_the_closing_write_is_shown_as_it_is() {
    run_gtk_test(|| {
        catalog_fixture("autosave-refusing", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let worker = DiskWorker::start();
            two_queued_writes(&rig);
            {
                let _disk = Blocked::layers(&rig);
                worker.next(&rig, "the first write");
            }
            // This one saves both edits, the failed one with it.
            worker.next(&rig, "the second write");
            {
                let _disk = Blocked::layers(&rig);
                worker.next(&rig, "the closing write");
            }
            assert!(requests.try_recv().is_err(), "the retrying is bounded");
            assert_memory_is_disk(&rig, &[3, 4]);
            assert!(rig.stored(3).is_some(), "the app shows what the file holds");
            let message = rig.toast().label.text().to_string();
            assert!(message.contains("The disk still refuses"), "{message}");
            assert!(rig.toast().tone.has_css_class("feedback-error"));
        })
    });
}

/// Three queued writes, two of one key and one of another, with every subset of them failing
/// and the closing write failing or not: what the app shows is what the disk holds, and a key is
/// named as keeping its previous settings exactly when it does not hold what was last chosen.
#[test]
fn whatever_writes_fail_memory_disk_and_message_agree() {
    run_gtk_test(|| {
        for case in 0..16_u8 {
            let fails = |write: u8| case & (1 << write) != 0;
            catalog_fixture("autosave-subsets", |widgets, layers, requests| {
                let rig = Rig::new(widgets, layers, requests);
                let ui = rig.ui();
                let worker = DiskWorker::start();
                rig.select_key(3);
                ui.action_picker.set_selected(0);
                ui.layer_target_picker.set_selected(1);
                rig.select_key(4);
                ui.action_picker.set_selected(0);
                let intended = [rig.stored(3), rig.stored(4)];
                for write in 0..3 {
                    let _disk = fails(write).then(|| Blocked::layers(&rig));
                    worker.next(&rig, "a queued write");
                }
                while let Ok(closing) = requests.try_recv() {
                    let _disk = fails(3).then(|| Blocked::layers(&rig));
                    worker.write(&rig, closing);
                }
                assert_memory_is_disk(&rig, &[3, 4]);
                if (0..3).any(fails) {
                    let message = rig.toast().label.text().to_string();
                    if message.contains("keep") && !message.contains("refuses") {
                        for (key, intended) in [3, 4].into_iter().zip(&intended) {
                            assert_eq!(
                                message.contains(&format!("Key {key}")),
                                rig.stored(key) != *intended,
                                "case {case}: {message}"
                            );
                        }
                    } else if !message.contains("refuses") {
                        assert_eq!([rig.stored(3), rig.stored(4)], intended, "case {case}");
                    }
                }
            });
        }
    });
}

#[test]
fn an_edit_made_after_a_control_was_taken_back_is_not_reported_as_lost() {
    run_gtk_test(|| {
        catalog_fixture("autosave-retaken", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let worker = DiskWorker::start();
            two_queued_writes(&rig);
            {
                let _disk = Blocked::layers(&rig);
                worker.next(&rig, "the first write");
            }
            assert_eq!(rig.stored(3), None, "taken back");
            // Chosen again before the queue drained.
            rig.select_key(3);
            rig.ui().action_picker.set_selected(0);
            worker.next(&rig, "the second write");
            worker.next(&rig, "the choice made again");
            worker.next(&rig, "the closing write");
            assert!(rig.stored(3).is_some());
            assert_memory_is_disk(&rig, &[3, 4]);
            let message = rig.toast().label.text().to_string();
            assert!(!message.contains("Key 3"), "{message}");
        })
    });
}

#[test]
fn an_edit_queued_behind_a_refused_closing_write_is_not_overwritten_by_the_disk() {
    run_gtk_test(|| {
        catalog_fixture("autosave-overtaken", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let worker = DiskWorker::start();
            two_queued_writes(&rig);
            {
                let _disk = Blocked::layers(&rig);
                worker.next(&rig, "the first write");
            }
            worker.next(&rig, "the second write");
            let closing = requests.try_recv().expect("the closing write is queued");
            // Chosen while the closing write is on its way: another page than the file holds.
            rig.select_key(3);
            rig.ui().action_picker.set_selected(0);
            rig.ui().layer_target_picker.set_selected(1);
            let chosen = rig.stored(3);
            assert_eq!(chosen, Some(Action::SwitchLayer("Studio".into())));
            {
                let _disk = Blocked::layers(&rig);
                worker.write(&rig, closing);
            }
            assert_eq!(rig.stored(3), chosen, "the newer choice stays");
            while let Ok(command) = requests.try_recv() {
                worker.write(&rig, command);
            }
            assert_eq!(rig.stored(3), chosen);
            assert_memory_is_disk(&rig, &[3, 4]);
        })
    });
}

#[test]
fn a_key_swap_started_before_a_refused_closing_write_still_ends_with_memory_on_disk() {
    run_gtk_test(|| {
        catalog_fixture("autosave-swap-overtaken", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let worker = DiskWorker::start();
            two_queued_writes(&rig);
            {
                let _disk = Blocked::layers(&rig);
                worker.next(&rig, "the first write");
            }
            worker.next(&rig, "the second write");
            let closing = requests.try_recv().expect("the closing write is queued");
            // The swap takes its copy of the store before the closing write has answered.
            assert!(rig.runtime().swap_keys("Base", 1, 2));
            let swap = requests.try_recv().expect("the swap is queued");
            {
                let _disk = Blocked::layers(&rig);
                worker.write(&rig, closing);
            }
            worker.write(&rig, swap);
            while let Ok(command) = requests.try_recv() {
                worker.write(&rig, command);
            }
            assert_memory_is_disk(&rig, &[1, 2, 3, 4]);
        })
    });
}

#[test]
fn a_failed_write_behind_no_edit_is_reconciled_too() {
    run_gtk_test(|| {
        catalog_fixture("autosave-persist-failure", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let worker = DiskWorker::start();
            layers.borrow().persist().unwrap();
            // Navigating saves the page in view, outside any edit.
            rig.runtime()
                .execute("go".into(), Action::SwitchLayer("Studio".into()));
            {
                let _disk = Blocked::layers(&rig);
                worker.next(&rig, "the page write");
            }
            let message = rig.toast().label.text().to_string();
            assert!(message.starts_with("Could not save layer"), "{message}");
            assert!(rig.toast().tone.has_css_class("feedback-error"));
            worker.next(&rig, "the closing write");
            // Nothing on screen still claims a failure.
            let header = widgets.connection_detail.text();
            assert!(!header.contains("Could not save"), "{header}");
            assert_eq!(LayerStore::open_at(rig.root()).unwrap().active(), "Studio");
            assert_eq!(rig.toast().label.text(), "Saved");
            assert!(!rig.toast().tone.has_css_class("feedback-error"));
        })
    });
}

/// Choose the weather for `city` with the widgets, the switch last: one write holds it all.
fn choose_weather(ui: &BindingUi, city: &str) {
    ui.info_source.set_selected(weather_index());
    ui.info_location.set_text(city);
    ui.info_toggle.set_active(true);
}

#[test]
fn a_failed_write_puts_the_weather_location_back() {
    run_gtk_test(|| {
        catalog_fixture("autosave-location", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let ui = rig.ui();
            layers.borrow().persist().unwrap();
            rig.select_key(3);
            // The first location ever.
            choose_weather(ui, "Madrid");
            assert_eq!(location(&rig).as_deref(), Some("Madrid"), "saved");
            {
                let _disk = Blocked::layers(&rig);
                rig.answer();
            }
            assert_eq!(location(&rig), None, "there was no location before");
            rig.answer();
            // A change of a saved one.
            rig.select_key(4);
            choose_weather(ui, "Lima");
            rig.answer();
            assert_eq!(location(&rig).as_deref(), Some("Lima"));
            rig.select_key(5);
            choose_weather(ui, "Quito");
            assert_eq!(location(&rig).as_deref(), Some("Quito"), "saved");
            {
                let _disk = Blocked::layers(&rig);
                rig.answer();
            }
            assert_eq!(location(&rig).as_deref(), Some("Lima"), "put back");
        })
    });
}

#[test]
fn a_location_stays_with_a_failed_edit_that_a_later_write_saves() {
    run_gtk_test(|| {
        catalog_fixture("autosave-location-standing", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let ui = rig.ui();
            layers.borrow().persist().unwrap();
            let worker = DiskWorker::start();
            rig.select_key(3);
            choose_weather(ui, "Madrid");
            // A second edit of the key stands on the first while that one fails.
            ui.action_picker.set_selected(0);
            {
                let _disk = Blocked::layers(&rig);
                worker.next(&rig, "the first write");
            }
            worker.next(&rig, "the second write");
            worker.next(&rig, "the closing write");
            assert_eq!(
                layers.borrow().info_source("Base", &Trigger::KeyPress(3)),
                Some(InfoSource::Weather),
                "the weather is on the key"
            );
            assert_eq!(
                sdeck_plus::info::load_location(&rig.root()).as_deref(),
                Some("Madrid")
            );
        })
    });
}

#[test]
fn a_refused_write_that_changed_nothing_claims_nothing_is_missing_from_the_file() {
    run_gtk_test(|| {
        catalog_fixture("autosave-nothing-missing", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            layers.borrow().persist().unwrap();
            let worker = DiskWorker::start();
            rig.select_key(3);
            rig.ui().action_picker.set_selected(0);
            worker.next(&rig, "a write that works");
            {
                let _disk = Blocked::layers(&rig);
                let same = layers.borrow().clone();
                rig.runtime().persist(same);
                worker.next(&rig, "a write that changes nothing");
                worker.next(&rig, "the closing write");
                assert!(
                    rig.line()
                        .ends_with("so the app shows what the file holds."),
                    "{}",
                    rig.line()
                );
                assert_eq!(rig.runtime().lost_on_close(), Vec::<String>::new());
                // Nothing is written again to make a later "Autosaved" true.
                rig.select_key(4);
                rig.ui().autosave.flush();
                rig.runtime().catch_up_disk();
                assert!(rig.requests.try_recv().is_err(), "nothing is behind");
            }
        })
    });
}

#[test]
fn two_refused_location_writes_go_back_to_what_was_there_before_the_first() {
    run_gtk_test(|| {
        catalog_fixture("autosave-location-two", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let ui = rig.ui();
            layers.borrow().persist().unwrap();
            let worker = DiskWorker::start();
            rig.select_key(3);
            choose_weather(ui, "Madrid");
            rig.select_key(4);
            choose_weather(ui, "Lima");
            {
                let _disk = Blocked::layers(&rig);
                // The first failure waits: the later location stands on its location.
                worker.next(&rig, "the first write");
                worker.next(&rig, "the second write");
                worker.next(&rig, "the closing write");
            }
            assert_eq!(location(&rig), None, "there was none before either");
            for key in [3, 4] {
                assert_eq!(
                    layers.borrow().info_source("Base", &Trigger::KeyPress(key)),
                    None,
                    "key {key}"
                );
            }
        })
    });
}

#[test]
fn a_location_written_for_a_save_that_cannot_be_queued_is_put_back() {
    run_gtk_test(|| {
        let file = newer_build_file();
        let Some(mut plain) = plain("location-unqueued", &file) else {
            return;
        };
        let ui = plain.widgets.binding_ui.clone();
        let root = plain.layers.borrow().root().to_path_buf();
        sdeck_plus::info::save_location(&root, "Lima").unwrap();
        ui.select_control(ControlKind::Button, Some(3), true)
            .unwrap();
        ui.load_selected_binding(&plain.layers);
        // The layer worker is gone.
        plain.requests = mpsc::channel().1;
        choose_weather(&ui, "Quito");
        let line = ui.autosave.status().text().to_string();
        assert!(line.contains("saving worker is unavailable"), "{line}");
        assert_eq!(
            sdeck_plus::info::load_location(&root).as_deref(),
            Some("Lima")
        );
        assert_eq!(
            plain
                .layers
                .borrow()
                .info_source("Base", &Trigger::KeyPress(3)),
            None
        );
    });
}

// --- Undo from the toast ----------------------------------------------------------------------

#[test]
fn a_refused_undo_keeps_offering_itself_in_the_toast() {
    run_gtk_test(|| {
        catalog_fixture("autosave-refused-undo", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let runtime = rig.runtime();
            rig.select_key(3);
            rig.ui().action_picker.set_selected(0);
            rig.answer();
            let saved = rig.stored(3);
            assert!(runtime.swap_keys("Base", 1, 2));
            while requests.try_recv().is_ok() {}
            rig.toast().action.emit_clicked();
            assert_eq!(rig.stored(3), saved, "nothing changed");
            assert!(requests.try_recv().is_err());
            let message = rig.toast().label.text().to_string();
            assert!(message.contains("key swap is in progress"), "{message}");
            assert!(rig.toast().offers_action(), "Undo is still offered");
            assert!(rig.toast().action.is_visible());
            assert_eq!(rig.toast().action.label().as_deref(), Some("Undo"));
            runtime.complete_key_swap("Base", 1, 2, Err("test".into()));
            rig.ui().autosave.undo_button().emit_clicked();
            assert_eq!(rig.stored(3), None);
        })
    });
}

#[test]
fn the_toasts_undo_takes_back_what_it_announced_and_nothing_else() {
    run_gtk_test(|| {
        catalog_fixture("autosave-toast-step", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let ui = rig.ui();
            rig.select_key(2);
            rig.click("Remove");
            assert_eq!(rig.toast().label.text(), "Control configuration removed.");
            // Something else is typed while that toast is still up.
            rig.select_key(3);
            rig.type_event("typed since");
            rig.toast().action.emit_clicked();
            assert_eq!(rig.stored(2), Some(command("original")), "the removal");
            assert_eq!(rig.stored(3), Some(emit("typed since")), "not the typing");
            assert_eq!(ui.autosave.history_len(), 1);
            assert!(rig.answer().executed.is_empty());
        })
    });
}

#[test]
fn a_removal_is_refused_while_a_key_swap_runs() {
    run_gtk_test(|| {
        catalog_fixture("autosave-remove-refused", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            rig.select_key(2);
            assert!(rig.runtime().swap_keys("Base", 3, 4));
            while requests.try_recv().is_ok() {}
            rig.click("Remove");
            assert_eq!(rig.stored(2), Some(command("original")));
            assert!(requests.try_recv().is_err());
            assert!(rig.toast().label.text().contains("key swap is in progress"));
            assert_eq!(rig.steps(), 0);
        })
    });
}

#[test]
fn removing_the_background_is_refused_while_a_key_swap_runs() {
    run_gtk_test(|| {
        let picture = std::env::temp_dir().join(format!(
            "sdeck-autosave-background-{}.png",
            std::process::id()
        ));
        let image =
            gtk::gdk_pixbuf::Pixbuf::new(gtk::gdk_pixbuf::Colorspace::Rgb, false, 8, 480, 272)
                .unwrap();
        image.fill(0x3366ffff);
        image.savev(&picture, "png", &[]).unwrap();
        let background = ArtworkTarget::TouchStripBackground;
        let source = picture.clone();
        let Some(mut fixture) = model_fixture(
            "autosave-background-refused",
            &sdeck_plus::device_model::CLASSIC,
            move |_, images| {
                images.assign_in_layer("Base", background, &source).unwrap();
            },
        ) else {
            return;
        };
        let requests = fixture.requests.take().unwrap();
        let rig = Rig::new(&fixture.widgets, &fixture.layers, &requests);
        rig.ui()
            .select_control(ControlKind::Background, Some(1), true)
            .unwrap();
        rig.ui().load_selected_binding(&fixture.layers);
        let assigned = || {
            fixture
                .artwork
                .store
                .borrow()
                .as_ref()
                .unwrap()
                .assigned_path_in_layer("Base", background)
        };
        let before = assigned();
        assert!(before.is_some());
        assert!(rig.runtime().swap_keys("Base", 1, 2));
        rig.click("Remove");
        assert_eq!(assigned(), before, "the background stays");
        assert!(rig.toast().label.text().contains("key swap is in progress"));
        rig.runtime()
            .complete_key_swap("Base", 1, 2, Err("test".into()));
        // Its Undo is refused the same way, and stays on offer.
        rig.click("Remove");
        assert_eq!(assigned(), None);
        assert!(rig.runtime().swap_keys("Base", 1, 2));
        rig.toast().action.emit_clicked();
        assert_eq!(assigned(), None, "nothing is restored during the swap");
        assert!(rig.toast().offers_action(), "Undo is still offered");
        assert!(rig.toast().label.text().contains("key swap is in progress"));
        rig.runtime()
            .complete_key_swap("Base", 1, 2, Err("test".into()));
        rig.toast().action.emit_clicked();
        assert!(assigned().is_some(), "restored once the swap ended");
        let _ = std::fs::remove_file(picture);
    });
}

#[test]
fn linking_a_folder_is_refused_while_a_key_swap_runs() {
    run_gtk_test(|| {
        catalog_fixture("autosave-link-refused", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let runtime = rig.runtime();
            let folder = audio_folder(runtime);
            rig.select_key(3);
            assert!(runtime.swap_keys("Base", 1, 2));
            while requests.try_recv().is_ok() {}
            let before = held(layers);
            folder.emit_clicked();
            assert_eq!(held(layers), before, "nothing is linked");
            assert!(requests.try_recv().is_err());
            assert!(rig.toast().label.text().contains("key swap is in progress"));
        })
    });
}

#[test]
fn removing_a_control_and_undoing_it_keeps_the_rows_of_newer_builds() {
    run_gtk_test(|| {
        let file = newer_build_file();
        let Some(plain) = plain("remove-newer-rows", &file) else {
            return;
        };
        let rig = Rig::new(&plain.widgets, &plain.layers, &plain.requests);
        let write = || {
            rig.answer();
            std::fs::read_to_string(plain.root.join("layers/layers.conf")).unwrap()
        };
        // Key 5 holds only a newer build's action.
        for key in [1, 5] {
            rig.select_key(key);
            rig.click("Remove");
            let removed = write();
            let base = format!("\t42617365\tk:{key}\t");
            assert!(!removed.contains(&base), "{removed}");
            rig.ui().autosave.undo_button().emit_clicked();
            assert_eq!(write(), file, "key {key}: byte for byte");
        }
    });
}

// --- A removed page's name is free again --------------------------------------------------------

#[test]
fn undo_never_lands_on_a_page_that_reused_a_removed_pages_name() {
    run_gtk_test(|| {
        with_touch_pages("autosave-reused-touch-page", |rig| {
            let ui = rig.ui();
            select_dial(rig);
            let first = touch_page(rig);
            rig.click("New touchscreen page");
            let second = touch_page(rig);
            assert_ne!(first, second);
            rig.type_event("on the second page");
            ui.autosave.flush();
            rig.click("Remove");
            assert_eq!(rig.toast().label.text(), "Control configuration removed.");
            rig.click("Delete touchscreen page");
            rig.accept_confirmation();
            assert!(!rig.toast().offers_action(), "its Undo went with the page");
            rig.click("New touchscreen page");
            assert_eq!(touch_page(rig), second, "the name is used again");
            assert_eq!(ui.autosave.history_len(), 0);
            assert!(!ui.autosave.undo_button().is_sensitive());
            ui.autosave.undo();
            assert_eq!(
                rig.layers
                    .borrow()
                    .binding(&second, &Trigger::EncoderPress(1)),
                None,
                "the new page stays empty"
            );
        });
    });
}

#[test]
fn removing_a_profile_or_importing_clears_the_history() {
    run_gtk_test(|| {
        catalog_fixture("autosave-history-cleared", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let ui = rig.ui();
            let runtime = rig.runtime();
            // A removal on the Studio profile, which is then deleted.
            runtime.execute("go".into(), Action::SwitchLayer("Studio".into()));
            rig.select_key(1);
            ui.action_picker.set_selected(0);
            rig.answer();
            rig.click("Remove");
            tree_support::run(runtime, "Studio", "Delete profile\u{2026}");
            rig.accept_confirmation();
            assert!(!layers.borrow().layers().contains_key("Studio"));
            assert_eq!(ui.autosave.history_len(), 0, "cleared with the profile");
            layers.borrow_mut().create("Studio").unwrap();
            ui.autosave.undo();
            assert_eq!(
                layers.borrow().binding("Studio", &Trigger::KeyPress(1)),
                None
            );
            // An import replaces what the history was about.
            rig.select_key(3);
            ui.action_picker.set_selected(0);
            rig.answer();
            assert_eq!(rig.steps(), 1);
            runtime.import_configuration(rig.root().join("bundle.sdeck-plus.json"));
            assert!(runtime.complete_configuration_import(&rig.root(), Ok(None)));
            assert_eq!(rig.steps(), 0);
            assert!(!ui.autosave.undo_button().is_sensitive());
        })
    });
}

// --- The file ---------------------------------------------------------------------------

/// A window over a store whose `layers.conf` holds rows a newer build wrote.
struct Plain {
    root: std::path::PathBuf,
    layers: Rc<RefCell<LayerStore>>,
    window: ApplicationWindow,
    widgets: MonitorWidgets,
    requests: mpsc::Receiver<LayerCommand>,
}

impl Drop for Plain {
    fn drop(&mut self) {
        self.window.destroy();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn hex(text: &str) -> String {
    text.bytes().map(|byte| format!("{byte:02x}")).collect()
}

/// A `layers.conf` in the order the store writes it, with rows this build does not know.
fn newer_build_file() -> String {
    let future = format!(
        "feature-v1:{}",
        hex(r#"{"FutureKind":{"plugin_id":"x","action_id":"y","settings":{}}}"#)
    );
    format!(
        "streamdeck-layers-v1\nactive\t42617365\nlayer\t42617365\n\
         binding\t42617365\tk:1\tcommand:72756e\n\
         info\t42617365\tk:1\tfuture-source\n\
         binding\t42617365\tk:5\t{future}\n\
         binding\t42617365\tk:6\tplugin-v1:7a\n\
         layer\t4f74686572\nbinding\t4f74686572\tk:2\temit:61\n\
         binding\t4f74686572\tk:5\t{future}\n"
    )
}

fn plain(tag: &str, file: &str) -> Option<Plain> {
    if !init_gtk_for_test() {
        return None;
    }
    let root = std::env::temp_dir().join(format!(
        "sdeck-autosave-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(root.join("layers")).unwrap();
    std::fs::write(root.join("layers/layers.conf"), file).unwrap();
    let store = LayerStore::open_at(root.join("layers")).unwrap();
    let images = ArtworkStore::open_at_for_layer(root.join("artwork"), Some("Base")).unwrap();
    let layers = Rc::new(RefCell::new(store));
    let (output, _hardware) = mpsc::channel();
    let artwork = ArtworkUi {
        store: Rc::new(RefCell::new(Some(images))),
        layers: layers.clone(),
        pictures: Rc::default(),
        output,
        last_layer: Rc::default(),
        chooser_owners: Rc::default(),
        selected_target: Rc::new(Cell::new(ArtworkTarget::Keypad(1))),
        text_editor: Rc::default(),
        info: Rc::default(),
    };
    let window = ApplicationWindow::builder()
        .default_width(1100)
        .default_height(900)
        .build();
    install_style(&window);
    let (commands, requests) = mpsc::channel();
    let widgets = build_widgets(window.clone(), layers.clone(), artwork, commands);
    window.set_child(Some(&widgets.root));
    window.present();
    wait_for_frame(&window);
    Some(Plain {
        root,
        layers,
        window,
        widgets,
        requests,
    })
}

#[test]
fn rows_from_newer_builds_and_untouched_controls_keep_byte_identical_files() {
    run_gtk_test(|| {
        let file = newer_build_file();
        let Some(plain) = plain("newer-rows", &file) else {
            return;
        };
        let path = plain.root.join("layers/layers.conf");
        let ui = &plain.widgets.binding_ui;
        let layers = &plain.layers;
        // Looking at every key, event and page writes nothing.
        for key in 1..=8 {
            ui.select_control(ControlKind::Button, Some(key), true)
                .unwrap();
            ui.load_selected_binding(layers);
            ui.hold_toggle.set_active(true);
            ui.hold_toggle.set_active(false);
        }
        assert!(plain.requests.try_recv().is_err(), "nothing was queued");
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            file,
            "byte for byte"
        );
        // An edit of another control writes the rows this build does not know as they were.
        ui.select_control(ControlKind::Button, Some(3), true)
            .unwrap();
        ui.load_selected_binding(layers);
        ui.action_picker.set_selected(4);
        ui.text_entry.set_text("new");
        ui.autosave.flush();
        let LayerCommand::SaveBinding(store, _) = plain.requests.try_recv().unwrap() else {
            panic!("the edit is saved");
        };
        store.persist().unwrap();
        let written = std::fs::read_to_string(&path).unwrap();
        for line in file.lines() {
            assert!(
                written.lines().any(|written| written == line),
                "{line} survives"
            );
        }
        assert!(written.contains("emit:6e6577"), "and the edit is there");
        // Editing the control a kept row belongs to keeps that row too.
        ui.select_control(ControlKind::Button, Some(1), true)
            .unwrap();
        ui.load_selected_binding(layers);
        ui.text_entry.set_text("go");
        ui.autosave.flush();
        let LayerCommand::SaveBinding(store, _) = plain.requests.try_recv().unwrap() else {
            panic!("the edit is saved");
        };
        store.persist().unwrap();
        let written = std::fs::read_to_string(&path).unwrap();
        for line in file.lines().filter(|line| !line.contains("command:72756e")) {
            assert!(
                written.lines().any(|written| written == line),
                "{line} survives"
            );
        }
        assert!(written.contains("command:676f"), "{written}");
    });
}

// --- The window ---------------------------------------------------------------------------

#[test]
fn a_device_switch_saves_the_edit_of_the_session_it_leaves() {
    run_gtk_test(|| {
        let Some(harness) = start("autosave-device", |_| {}) else {
            return;
        };
        let plus = harness.session.runtime();
        let ui = plus.binding_ui().clone();
        ui.select_control(ControlKind::Button, Some(1), true)
            .unwrap();
        ui.load_selected_binding(plus.layers());
        ui.action_picker.set_selected(4);
        ui.text_entry.set_text("before the switch");
        assert!(ui.autosave.is_waiting());
        harness.connect(&PLUS_XL);
        harness.wait_for_model(&PLUS_XL);
        assert!(!ui.autosave.is_waiting());
        assert_eq!(
            plus.layers()
                .borrow()
                .binding("Base", &Trigger::KeyPress(1)),
            Some(emit("before the switch"))
        );
        let root = harness.root(&PLUS);
        wait_until("the + root to hold the edit", move || {
            stored_binding(&root, &PLUS, 1)
        });
        assert!(
            harness
                .session
                .runtime()
                .binding_ui()
                .autosave
                .history_len()
                == 0,
            "the XL session has its own history"
        );
    });
}

#[test]
fn closing_the_app_with_an_edit_pending_saves_it() {
    run_gtk_test(|| {
        let Some(harness) = start("autosave-close", |_| {}) else {
            return;
        };
        let runtime = harness.session.runtime();
        let ui = runtime.binding_ui().clone();
        ui.select_control(ControlKind::Button, Some(2), true)
            .unwrap();
        ui.load_selected_binding(runtime.layers());
        ui.action_picker.set_selected(4);
        ui.text_entry.set_text("last words");
        assert!(ui.autosave.is_waiting());
        // The app quits: the layer worker writes what it was last given as it stops.
        harness.app.emit_by_name::<()>("shutdown", &[]);
        let stored = LayerStore::open_at_model(harness.root(&PLUS), &PLUS)
            .unwrap()
            .binding("Base", &Trigger::KeyPress(2));
        assert_eq!(stored, Some(emit("last words")));
    });
}

#[test]
fn hiding_the_window_to_the_tray_saves_the_pending_edit() {
    run_gtk_test(|| {
        let Some(harness) = start("autosave-hide", |_| {}) else {
            return;
        };
        let runtime = harness.session.runtime();
        let ui = runtime.binding_ui().clone();
        ui.select_control(ControlKind::Button, Some(2), true)
            .unwrap();
        ui.load_selected_binding(runtime.layers());
        ui.action_picker.set_selected(4);
        ui.text_entry.set_text("hidden");
        assert!(ui.autosave.is_waiting());
        harness.window.emit_by_name::<bool>("close-request", &[]);
        assert_eq!(
            runtime
                .layers()
                .borrow()
                .binding("Base", &Trigger::KeyPress(2)),
            Some(emit("hidden"))
        );
        // The layer worker's answer is the signal that it wrote the file: only then read it.
        let answered = runtime.clone();
        wait_until("the worker's answer", move || !answered.writes_pending());
        assert!(stored_binding(&harness.root(&PLUS), &PLUS, 2), "on disk");
    });
}

#[test]
fn clicking_a_key_in_the_preview_saves_the_edit_typed_for_the_key_before() {
    run_gtk_test(|| {
        let Some(harness) = start("autosave-preview", |_| {}) else {
            return;
        };
        let runtime = harness.session.runtime();
        let ui = runtime.binding_ui().clone();
        let preview = runtime.preview().expect("the preview");
        let click = |key: u8| {
            preview
                .control(ControlRef::Key(key))
                .unwrap()
                .downcast::<Button>()
                .unwrap()
                .emit_clicked();
        };
        click(1);
        ui.action_picker.set_selected(4);
        ui.text_entry.set_text("on the disk");
        click(2);
        let root = harness.root(&PLUS);
        wait_until("the edit on disk", move || stored_binding(&root, &PLUS, 1));
        assert_eq!(ui.control_number(), Some(2));
    });
}

/// Opt-in captures for review: `STREAMDECK_AUTOSAVE_QA_DIR=<dir>` writes the window after an
/// edit, with its toast, line and Undo button, and after Undo. Unset, nothing is written.
#[test]
fn autosave_captures_when_explicitly_requested() {
    run_gtk_test(|| {
        let Some(directory) = std::env::var_os("STREAMDECK_AUTOSAVE_QA_DIR") else {
            return;
        };
        let directory = std::path::PathBuf::from(directory);
        std::fs::create_dir_all(&directory).unwrap();
        let Some(mut fixture) = model_fixture("autosave-capture", &PLUS, |_, _| {}) else {
            return;
        };
        let requests = fixture.requests.take().unwrap();
        let rig = Rig::new(&fixture.widgets, &fixture.layers, &requests);
        // The toast lies over the window's content, as in the app.
        let window = fixture.window.clone();
        let stage = window.child().unwrap();
        window.set_child(None::<&gtk::Widget>);
        let shown = rig.toast().wrap(&stage);
        window.set_child(Some(&shown));
        let save = |name: &str| {
            wait_for_frame(&window);
            rendered_texture(&window, &shown)
                .save_to_png(directory.join(name))
                .unwrap();
        };
        rig.select_key(1);
        catalog_row(&fixture.widgets, "Play / pause").emit_clicked();
        rig.answer();
        save("after-edit.png");
        rig.ui().autosave.undo_button().emit_clicked();
        rig.answer();
        save("after-undo.png");
    });
}

// --- Audio devices ------------------------------------------------------------------------------

/// The audio device picker on screen: the output one or the input one.
fn audio_picker(rig: &Rig<'_>) -> gtk::DropDown {
    descendants_of::<gtk::DropDown>(rig.widgets.root.upcast_ref())
        .into_iter()
        .find(|picker| {
            picker.is_mapped()
                && picker
                    .model()
                    .and_downcast::<gtk::StringList>()
                    .and_then(|model| model.string(0))
                    .is_some_and(|item| item == "Rotate")
        })
        .expect("an audio device picker is on screen")
}

#[test]
fn choosing_an_audio_device_is_saved() {
    run_gtk_test(|| {
        catalog_fixture("autosave-audio", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let audio = |action| Action::Feature(FeatureAction::Desktop(action));
            for (key, stored, rotation) in [
                (
                    3,
                    DesktopAction::SetAudioOutput {
                        name: "speakers".into(),
                    },
                    DesktopAction::CycleAudioOutput,
                ),
                (
                    5,
                    DesktopAction::SetAudioInput {
                        name: "microphone".into(),
                    },
                    DesktopAction::CycleAudioInput,
                ),
            ] {
                layers
                    .borrow_mut()
                    .bind("Base", Trigger::KeyPress(key), audio(stored.clone()))
                    .unwrap();
                rig.select_key(key);
                audio_picker(&rig).set_selected(0);
                assert_eq!(rig.stored(key), Some(audio(rotation)), "saved on choice");
                assert!(!rig.ui().is_dirty());
                rig.ui().autosave.undo();
                assert_eq!(rig.stored(key), Some(audio(stored)), "and undone");
            }
        })
    });
}

// --- Folder links ---------------------------------------------------------------------------

/// Have the worker write a page write now and wait for it. A page write that succeeds is not
/// answered, so it is sent as one that is: the disk is not blocked before it was made.
fn write_page(worker: &DiskWorker, command: LayerCommand) {
    let LayerCommand::Persist(store, organization) = command else {
        panic!("a page write");
    };
    let (done, saved) = mpsc::channel();
    worker
        .commands
        .send(LayerCommand::PersistReported {
            store,
            organization,
            done,
        })
        .unwrap();
    let wait = Duration::from_secs(10);
    assert_eq!(saved.recv_timeout(wait), Ok(Ok(())));
    // The answer the window would hear, which it did not ask for here.
    worker
        .events
        .recv_timeout(wait)
        .expect("the worker answers");
}

fn opens_audio_folder() -> Action {
    Action::Feature(FeatureAction::Navigation(
        sdeck_plus::organization::NavigationAction::OpenFolder("Audio".into()),
    ))
}

#[test]
fn a_folder_link_the_disk_refuses_twice_is_not_shown_as_saved() {
    run_gtk_test(|| {
        catalog_fixture("autosave-link-refusing", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let worker = DiskWorker::start();
            rig.select_key(3);
            let link = audio_folder(rig.runtime());
            for command in requests.try_iter() {
                write_page(&worker, command);
            }
            rig.select_key(3);
            link.emit_clicked();
            for _ in 0..2 {
                let _disk = Blocked::layers(&rig);
                while let Ok(command) = requests.try_recv() {
                    worker.write(&rig, command);
                }
            }
            assert_memory_is_disk(&rig, &[3]);
            assert_eq!(rig.stored(3), None, "the link is taken back");
            assert_eq!(rig.steps(), 0, "nothing to undo");
        })
    });
}

#[test]
fn linking_a_folder_is_one_step_that_undo_takes_back() {
    run_gtk_test(|| {
        catalog_fixture("autosave-link-undo", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let link = audio_folder(rig.runtime());
            rig.select_key(2);
            link.emit_clicked();
            assert_eq!(rig.stored(2), Some(opens_audio_folder()));
            assert_eq!(rig.steps(), 1);
            rig.answer();
            assert_eq!(rig.toast().label.text(), "Saved");
            assert!(rig.toast().offers_action());
            rig.ui().autosave.undo();
            assert_eq!(rig.stored(2), Some(command("original")));
            assert!(rig.answer().executed.is_empty());
            assert_eq!(rig.on_disk(2), Some(command("original")));
        })
    });
}

// --- Undo of the weather location ---------------------------------------------------------------

fn weather_index() -> u32 {
    let index = InfoSource::ALL
        .iter()
        .position(|source| *source == InfoSource::Weather)
        .unwrap();
    u32::try_from(index).unwrap()
}

/// Show the weather for `city` on the selected key, as a user does.
fn show_weather(ui: &BindingUi, city: &str) {
    ui.info_toggle.set_active(true);
    ui.info_source.set_selected(weather_index());
    ui.info_location.set_text(city);
    ui.autosave.flush();
}

fn location(rig: &Rig<'_>) -> Option<String> {
    sdeck_plus::info::load_location(&rig.root())
}

#[test]
fn undo_takes_back_a_weather_location_change() {
    run_gtk_test(|| {
        catalog_fixture("autosave-weather-undo", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let ui = rig.ui();
            rig.select_key(3);
            rig.type_event("x");
            ui.autosave.flush();
            show_weather(ui, "London");
            rig.answer();
            rig.select_key(4);
            ui.action_picker.set_selected(0);
            rig.answer();
            rig.select_key(3);
            ui.info_location.set_text("Paris");
            ui.autosave.flush();
            rig.answer();
            ui.autosave.undo();
            rig.answer();
            assert_eq!(location(&rig).as_deref(), Some("London"));
            assert!(rig.stored(4).is_some(), "the unrelated edit stays");
            assert_eq!(ui.info_location.text(), "London", "the form follows");
        })
    });
}

#[test]
fn a_location_typed_across_pauses_is_one_step_and_a_later_change_of_it_blocks_the_earlier_undo() {
    run_gtk_test(|| {
        catalog_fixture("autosave-weather-burst", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let ui = rig.ui();
            rig.select_key(3);
            show_weather(ui, "Lima");
            rig.answer();
            ui.autosave.set_pause(Duration::from_millis(1));
            let before = rig.steps();
            // Only the location changes, saved twice by a pause in the middle of typing it.
            for text in ["Lon", "London"] {
                ui.info_location.set_text(text);
                run_until("the pause", || !ui.autosave.is_waiting());
                assert_eq!(location(&rig).as_deref(), Some(text));
            }
            rig.answer();
            assert_eq!(rig.steps(), before + 1, "typing the location is one step");
            assert!(rig.toast().offers_action());
            // Another key shows the weather too, somewhere else. Not answered yet, so the
            // toast still offers the step that typed London.
            rig.select_key(4);
            show_weather(ui, "Paris");
            let store = held(layers);
            rig.toast().action.emit_clicked();
            assert_eq!(location(&rig).as_deref(), Some("Paris"), "nothing changed");
            assert_eq!(held(layers), store);
            assert!(rig.line().contains("weather location"), "{}", rig.line());
            // The later changes undone first, the earlier one applies again.
            ui.autosave.undo();
            assert_eq!(location(&rig).as_deref(), Some("London"));
            ui.autosave.undo();
            ui.autosave.undo();
            assert_eq!(rig.stored(4), None, "key 4 shows nothing again");
            assert_eq!(location(&rig).as_deref(), Some("London"));
            ui.autosave.undo();
            assert_eq!(location(&rig).as_deref(), Some("Lima"));
            ui.autosave.undo();
            assert_eq!(location(&rig), None, "there was none before the first");
            assert!(rig.answer().executed.is_empty());
        })
    });
}

#[test]
fn a_location_only_change_the_disk_refuses_is_put_back_and_leaves_no_step() {
    run_gtk_test(|| {
        catalog_fixture("autosave-weather-refused", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let ui = rig.ui();
            let worker = DiskWorker::start();
            rig.select_key(3);
            show_weather(ui, "Lima");
            while let Ok(command) = requests.try_recv() {
                worker.write(&rig, command);
            }
            let before = rig.steps();
            ui.info_location.set_text("Quito");
            ui.autosave.flush();
            {
                let _disk = Blocked::layers(&rig);
                worker.next(&rig, "the location");
            }
            worker.next(&rig, "the closing write");
            assert_eq!(location(&rig).as_deref(), Some("Lima"));
            assert_eq!(rig.steps(), before, "no step for what was not saved");
        })
    });
}

// --- A burst with failed writes ------------------------------------------------------------------

/// Type `texts` as a named event on key 3 with a pause after each: one step, a write per text.
fn burst_on_key_three(rig: &Rig<'_>, texts: &[&str]) {
    rig.ui().autosave.set_pause(Duration::from_millis(1));
    rig.select_key(3);
    rig.ui().action_picker.set_selected(4);
    for text in texts {
        rig.ui().text_entry.set_text(text);
        run_until("the pause", || !rig.ui().autosave.is_waiting());
    }
}

#[test]
fn a_burst_with_two_failed_writes_can_still_be_undone() {
    run_gtk_test(|| {
        catalog_fixture("autosave-burst-failed", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let worker = DiskWorker::start();
            burst_on_key_three(&rig, &["a", "ab", "abc"]);
            worker.next(&rig, "a");
            {
                let _disk = Blocked::layers(&rig);
                worker.next(&rig, "ab");
                worker.next(&rig, "abc");
            }
            while let Ok(command) = requests.try_recv() {
                worker.write(&rig, command);
            }
            assert_eq!(rig.stored(3), Some(emit("a")));
            rig.ui().autosave.undo();
            assert_eq!(rig.stored(3), None, "Undo takes back the saved text");
        })
    });
}

#[test]
fn an_edit_that_took_a_failed_one_with_it_leaves_the_earlier_step_undoable() {
    run_gtk_test(|| {
        catalog_fixture("autosave-burst-overtaken", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let worker = DiskWorker::start();
            // Two writes of one burst, then a choice of its own on the same key.
            burst_on_key_three(&rig, &["a", "ab"]);
            rig.ui().action_picker.set_selected(0);
            worker.next(&rig, "a");
            {
                let _disk = Blocked::layers(&rig);
                worker.next(&rig, "ab");
                worker.next(&rig, "the choice");
            }
            while let Ok(command) = requests.try_recv() {
                worker.write(&rig, command);
            }
            assert_eq!(rig.stored(3), Some(emit("a")));
            rig.ui().autosave.undo();
            assert_eq!(rig.stored(3), None, "{}", rig.line());
        })
    });
}

// --- Unwinding, and writes that overtake the closing one ------------------------------------------

#[test]
fn two_failed_writes_of_one_control_go_back_to_before_the_first() {
    run_gtk_test(|| {
        catalog_fixture("autosave-unwind", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let worker = DiskWorker::start();
            rig.select_key(3);
            rig.ui().action_picker.set_selected(0);
            rig.ui().layer_target_picker.set_selected(1);
            {
                let _disk = Blocked::layers(&rig);
                worker.next(&rig, "the first write");
                worker.next(&rig, "the second write");
            }
            worker.next(&rig, "the closing write");
            assert_eq!(rig.stored(3), None, "nothing of either edit stays");
            assert_eq!(rig.on_disk(3), None);
        })
    });
}

/// Run what is left of the queue as the worker does: a page write answers only when it fails.
fn drain(rig: &Rig<'_>, worker: &DiskWorker) {
    while let Ok(command) = rig.requests.try_recv() {
        if let LayerCommand::Persist(store, organization) = command {
            store.persist().unwrap();
            organization
                .map_or(Ok(()), |value| value.persist())
                .unwrap();
        } else if !matches!(command, LayerCommand::Execute { .. }) {
            worker.write(rig, command);
        }
    }
}

#[test]
fn navigation_behind_a_refused_closing_write_keeps_memory_on_disk() {
    run_gtk_test(|| {
        catalog_fixture(
            "autosave-navigation-overtakes",
            |widgets, layers, requests| {
                let rig = Rig::new(widgets, layers, requests);
                let worker = DiskWorker::start();
                two_queued_writes(&rig);
                {
                    let _disk = Blocked::layers(&rig);
                    worker.next(&rig, "the first write");
                }
                worker.next(&rig, "the second write");
                let closing = requests.try_recv().expect("the closing write");
                rig.runtime()
                    .execute("go".into(), Action::SwitchLayer("Studio".into()));
                {
                    let _disk = Blocked::layers(&rig);
                    worker.write(&rig, closing);
                }
                drain(&rig, &worker);
                assert_memory_is_disk(&rig, &[3, 4]);
            },
        )
    });
}

#[test]
fn a_key_swap_behind_a_failed_write_and_a_refused_closing_write_keeps_memory_on_disk() {
    run_gtk_test(|| {
        catalog_fixture("autosave-swap-moves", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let worker = DiskWorker::start();
            layers.borrow().persist().unwrap();
            rig.select_key(3);
            rig.ui().action_picker.set_selected(0);
            let edit = requests.try_recv().expect("the edit is queued");
            // Swapped before the write answers.
            assert!(rig.runtime().swap_keys("Base", 3, 4));
            let swap = requests.try_recv().expect("the swap is queued");
            {
                let _disk = Blocked::layers(&rig);
                worker.write(&rig, edit);
            }
            worker.write(&rig, swap);
            while let Ok(command) = requests.try_recv() {
                let _disk = Blocked::layers(&rig);
                worker.write(&rig, command);
            }
            assert_memory_is_disk(&rig, &[3, 4]);
        })
    });
}

#[test]
fn an_export_behind_a_refused_closing_write_keeps_memory_on_disk() {
    run_gtk_test(|| {
        catalog_fixture("autosave-export-overtakes", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let worker = DiskWorker::start();
            two_queued_writes(&rig);
            {
                let _disk = Blocked::layers(&rig);
                worker.next(&rig, "the first write");
            }
            worker.next(&rig, "the second write");
            let closing = requests.try_recv().expect("the closing write");
            let bundle = rig.root().join("export.sdeck-plus.json");
            rig.runtime().export_configuration(bundle);
            let export = requests.try_recv().expect("the export");
            {
                let _disk = Blocked::layers(&rig);
                worker.write(&rig, closing);
            }
            worker.write(&rig, export);
            while let Ok(command) = requests.try_recv() {
                worker.write(&rig, command);
            }
            assert_memory_is_disk(&rig, &[3, 4]);
        })
    });
}

// --- A disk that refuses changes no edit tracks ---------------------------------------------------

/// With every write refused, nothing shown may claim to be what the file holds.
fn refuse_everything(rig: &Rig<'_>, worker: &DiskWorker) -> String {
    let _disk = Blocked::layers(rig);
    while let Ok(command) = rig.requests.try_recv() {
        worker.write(rig, command);
    }
    let message = rig.toast().label.text().to_string();
    assert!(message.contains("refuses"), "{message}");
    assert!(
        !message.contains("shows what the file holds"),
        "the app shows what the file does not: {message}"
    );
    assert_eq!(rig.line(), message);
    message
}

#[test]
fn a_page_added_while_the_disk_refuses_is_not_claimed_to_be_in_the_file() {
    run_gtk_test(|| {
        catalog_fixture("autosave-refused-page", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let worker = DiskWorker::start();
            rig.select_key(3);
            rig.ui().action_picker.set_selected(0);
            audio_folder(rig.runtime());
            assert!(layers.borrow().names().len() > 2, "the page was added");
            refuse_everything(&rig, &worker);
        })
    });
}

#[test]
fn a_profile_save_the_disk_refuses_is_not_claimed_to_be_in_the_file() {
    run_gtk_test(|| {
        catalog_fixture("autosave-refused-profile", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let worker = DiskWorker::start();
            rig.select_key(3);
            rig.ui().action_picker.set_selected(0);
            layers.borrow_mut().create("Another").unwrap();
            rig.runtime().save_profile(layers.borrow().clone());
            refuse_everything(&rig, &worker);
        })
    });
}

#[test]
fn a_section_split_while_the_disk_refuses_is_not_claimed_to_be_in_the_file() {
    run_gtk_test(|| {
        let Some(mut fixture) = model_fixture("autosave-refused-split", &PLUS, |store, images| {
            let organization = sdeck_plus::organization::Organization::in_memory(store);
            store
                .initialize_touchscreens(&organization, images)
                .unwrap();
            let owner = store.touchscreen_owner("Base").unwrap().to_owned();
            store.merge_sections(&owner, 1, 2).unwrap();
            store.persist().unwrap();
        }) else {
            return;
        };
        let requests = fixture.requests.take().unwrap();
        let rig = Rig::new(&fixture.widgets, &fixture.layers, &requests);
        let worker = DiskWorker::start();
        rig.select_key(3);
        rig.ui().action_picker.set_selected(0);
        rig.ui()
            .select_control(ControlKind::Touch, Some(1), true)
            .unwrap();
        rig.ui().load_selected_binding(rig.layers);
        rig.click("Split");
        assert!(
            rig.layers.borrow().merged_sections("Base").is_empty(),
            "split"
        );
        refuse_everything(&rig, &worker);
    });
}

/// The closing write reads the disk for the touch page an edit was stored on: when the page in
/// view has moved on and the file has not, the page shown now is not overwritten.
#[test]
fn a_touch_page_switch_the_disk_refused_never_costs_the_shown_page_its_bindings() {
    run_gtk_test(|| {
        with_touch_pages("autosave-refused-touch-switch", |rig| {
            let ui = rig.ui();
            let worker = DiskWorker::start();
            select_dial(rig);
            let first = touch_page(rig);
            rig.click("New touchscreen page");
            let second = touch_page(rig);
            ui.action_picker.set_selected(4);
            ui.text_entry.set_text("on the second page");
            ui.autosave.flush();
            let press = Trigger::EncoderPress(1);
            // Everything queued so far reaches the disk, which shows the first page again.
            rig.runtime().execute(
                "page".into(),
                Action::Feature(FeatureAction::Touchscreen(TouchscreenAction::PreviousPage)),
            );
            while let Ok(command) = rig.requests.try_recv() {
                if matches!(command, LayerCommand::Persist(..)) {
                    write_page(&worker, command);
                } else {
                    worker.write(rig, command);
                }
            }
            // An edit of the first page's dial that the disk refuses...
            ui.action_picker.set_selected(4);
            ui.text_entry.set_text("on the first page");
            ui.autosave.flush();
            {
                let _disk = Blocked::layers(rig);
                worker.next(rig, "the edit");
            }
            let closing = rig.requests.try_recv().expect("the closing write");
            // ...and a switch to the second page it refuses too.
            rig.runtime().execute(
                "page".into(),
                Action::Feature(FeatureAction::Touchscreen(TouchscreenAction::NextPage)),
            );
            {
                let _disk = Blocked::layers(rig);
                worker.write(rig, closing);
                while let Ok(command) = rig.requests.try_recv() {
                    worker.write(rig, command);
                }
            }
            assert_eq!(touch_page(rig), second);
            assert_eq!(
                rig.layers.borrow().binding(&second, &press),
                Some(emit("on the second page")),
                "the page in view keeps its binding"
            );
            assert_eq!(rig.layers.borrow().binding(&first, &press), None);
        });
    });
}

// --- A failed write leaves the edit pending ---------------------------------------------------

/// Key 3 typed as `text` and saved, with the disk refusing the write.
fn lose_on_key_three(rig: &Rig<'_>, text: &str) {
    rig.select_key(3);
    rig.type_event(text);
    rig.ui().autosave.flush();
    let _disk = Blocked::layers(rig);
    rig.answer();
}

#[test]
fn an_edit_whose_write_failed_stays_pending_and_enter_saves_it() {
    run_gtk_test(|| {
        catalog_fixture("autosave-retry-enter", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            layers.borrow().persist().unwrap();
            lose_on_key_three(&rig, "lost");
            assert_eq!(rig.stored(3), None, "taken back");
            assert_eq!(rig.ui().text_entry.text(), "lost", "the form keeps it");
            assert!(rig.ui().autosave.has_unsaved(), "and it is still pending");
            assert!(!rig.ui().autosave.is_waiting(), "no timer retries it");
            rig.ui().text_entry.emit_activate();
            rig.answer();
            assert_eq!(rig.stored(3), Some(emit("lost")));
            assert_eq!(rig.on_disk(3), Some(emit("lost")));
            assert_eq!(rig.line(), "Autosaved");
            assert_eq!(rig.steps(), 1);
        })
    });
}

#[test]
fn leaving_a_control_saves_again_the_edit_whose_write_failed() {
    run_gtk_test(|| {
        catalog_fixture("autosave-retry-leave", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            layers.borrow().persist().unwrap();
            lose_on_key_three(&rig, "lost");
            rig.select_key(4);
            rig.answer();
            assert_eq!(rig.stored(3), Some(emit("lost")));
            assert_eq!(rig.on_disk(3), Some(emit("lost")));
            assert!(!rig.ui().autosave.has_unsaved());
        })
    });
}

#[test]
fn test_action_saves_a_failed_edit_again_and_runs_what_is_shown() {
    run_gtk_test(|| {
        catalog_fixture("autosave-retry-test", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            layers.borrow().persist().unwrap();
            rig.select_key(3);
            rig.ui().action_picker.set_selected(1);
            rig.ui().text_entry.set_text("echo before");
            rig.ui().autosave.flush();
            rig.answer();
            rig.ui().text_entry.set_text("echo shown");
            rig.ui().autosave.flush();
            {
                let _disk = Blocked::layers(&rig);
                rig.answer();
            }
            assert_eq!(rig.stored(3), Some(command("echo before")));
            rig.click("Test action");
            let ran: Vec<Action> = requests
                .try_iter()
                .filter_map(|command| match command {
                    LayerCommand::Execute { action, .. } => Some(action),
                    _ => None,
                })
                .collect();
            assert_eq!(ran, [command("echo shown")]);
            assert_eq!(rig.stored(3), Some(command("echo shown")));
        })
    });
}

#[test]
fn test_action_runs_nothing_while_what_is_shown_cannot_be_saved() {
    run_gtk_test(|| {
        catalog_fixture("autosave-retry-refused", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            layers.borrow().persist().unwrap();
            rig.select_key(3);
            rig.type_event("before");
            rig.ui().autosave.flush();
            rig.answer();
            // The weather location cannot be written, so nothing of the form is saved.
            std::fs::create_dir(rig.root().join("info.json.tmp")).unwrap();
            rig.ui().info_source.set_selected(weather_index());
            rig.ui().info_location.set_text("Oslo");
            rig.ui().info_toggle.set_active(true);
            assert!(rig.line().contains("weather location"), "{}", rig.line());
            assert!(rig.ui().autosave.has_unsaved(), "still pending");
            rig.click("Test action");
            assert!(rig.answer().executed.is_empty(), "nothing else ran");
            assert!(rig.line().contains("weather location"), "{}", rig.line());
            std::fs::remove_dir(rig.root().join("info.json.tmp")).unwrap();
            rig.ui().autosave.flush();
            assert_eq!(
                layers.borrow().info_source("Base", &Trigger::KeyPress(3)),
                Some(InfoSource::Weather),
                "saved once the disk takes it"
            );
        })
    });
}

#[test]
fn a_failed_edit_is_not_saved_again_onto_the_key_a_swap_put_there() {
    run_gtk_test(|| {
        catalog_fixture("autosave-retry-swap", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let worker = DiskWorker::start();
            layers.borrow().persist().unwrap();
            rig.select_key(2);
            rig.type_event("new");
            rig.ui().autosave.flush();
            let edit = requests.try_recv().expect("the edit is queued");
            assert!(rig.runtime().swap_keys("Base", 2, 4));
            let swap = requests.try_recv().expect("the swap is queued");
            {
                let _disk = Blocked::layers(&rig);
                worker.write(&rig, edit);
            }
            worker.write(&rig, swap);
            while let Ok(command) = requests.try_recv() {
                worker.write(&rig, command);
            }
            rig.ui().autosave.flush();
            while let Ok(command) = requests.try_recv() {
                worker.write(&rig, command);
            }
            assert_eq!(rig.stored(2), None, "key 2 is what key 4 was");
            assert_memory_is_disk(&rig, &[2, 4]);
            assert!(!rig.ui().autosave.has_unsaved());
        })
    });
}

#[test]
fn the_form_follows_the_store_when_the_disk_refuses_a_removal_or_an_undo() {
    run_gtk_test(|| {
        catalog_fixture("autosave-reload-failed", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            layers.borrow().persist().unwrap();
            rig.select_key(2);
            rig.click("Remove");
            {
                let _disk = Blocked::layers(&rig);
                rig.answer();
            }
            assert_eq!(rig.stored(2), Some(command("original")), "it came back");
            assert_eq!(rig.ui().text_entry.text(), "original", "and is shown");
            assert!(rig.line().starts_with("Could not save"), "{}", rig.line());
            rig.answer();
            rig.select_key(3);
            rig.type_event("kept");
            rig.ui().autosave.flush();
            rig.answer();
            rig.ui().autosave.undo();
            assert_eq!(rig.ui().text_entry.text(), "");
            {
                let _disk = Blocked::layers(&rig);
                rig.answer();
            }
            assert_eq!(rig.stored(3), Some(emit("kept")), "it came back");
            assert_eq!(rig.ui().text_entry.text(), "kept", "and is shown");
        })
    });
}

#[test]
fn the_line_says_saving_until_the_last_queued_write_answers() {
    run_gtk_test(|| {
        catalog_fixture("autosave-line-pending", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let worker = DiskWorker::start();
            two_queued_writes(&rig);
            worker.next(&rig, "the first write");
            assert_eq!(rig.line(), "Saving…");
            worker.next(&rig, "the second write");
            assert_eq!(rig.line(), "Autosaved");
        })
    });
}

// --- Quitting ----------------------------------------------------------------------------------

/// The application quits: each session saves what it must, and the worker, told to stop, gets
/// what is still queued, `queued` first.
fn quit(rig: &Rig<'_>, queued: Vec<LayerCommand>) {
    rig.runtime().close_session();
    let (commands, receiver) = mpsc::channel();
    let (output, _events) = mpsc::channel();
    for command in queued.into_iter().chain(rig.requests.try_iter()) {
        commands.send(command).unwrap();
    }
    commands.send(LayerCommand::Shutdown).unwrap();
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    std::thread::spawn(move || feature_runtime::run_worker(receiver, output, stop))
        .join()
        .unwrap();
}

/// Have the worker write `command` without the window hearing the answer.
fn write_unheard(worker: &DiskWorker, command: LayerCommand) {
    worker.commands.send(command).unwrap();
    worker
        .events
        .recv_timeout(Duration::from_secs(10))
        .expect("the worker answers");
}

#[test]
fn quitting_after_a_refused_write_does_not_save_what_was_taken_back() {
    run_gtk_test(|| {
        catalog_fixture("autosave-quit-taken-back", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let worker = DiskWorker::start();
            layers.borrow().persist().unwrap();
            two_queued_writes(&rig);
            {
                let _disk = Blocked::layers(&rig);
                worker.next(&rig, "the first write");
            }
            assert_eq!(rig.stored(3), None, "taken back");
            quit(&rig, Vec::new());
            assert_eq!(rig.on_disk(3), None, "the file holds what was shown");
            assert_memory_is_disk(&rig, &[3, 4]);
        })
    });
}

#[test]
fn quitting_writes_again_what_an_unanswered_write_lost() {
    run_gtk_test(|| {
        catalog_fixture("autosave-quit-unanswered", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let worker = DiskWorker::start();
            layers.borrow().persist().unwrap();
            rig.select_key(3);
            rig.ui().action_picker.set_selected(0);
            {
                let _disk = Blocked::layers(&rig);
                write_unheard(&worker, requests.try_recv().expect("the write"));
            }
            quit(&rig, Vec::new());
            assert_memory_is_disk(&rig, &[3]);
            assert!(rig.on_disk(3).is_some());
        })
    });
}

#[test]
fn quitting_during_a_key_swap_keeps_a_refused_edit_out_of_the_file() {
    run_gtk_test(|| {
        for swapped_before_quitting in [false, true] {
            catalog_fixture("autosave-quit-swap", |widgets, layers, requests| {
                let rig = Rig::new(widgets, layers, requests);
                let worker = DiskWorker::start();
                layers.borrow().persist().unwrap();
                rig.select_key(3);
                rig.ui().action_picker.set_selected(0);
                let edit = requests.try_recv().expect("the edit is queued");
                assert!(rig.runtime().swap_keys("Base", 2, 4));
                let swap = requests.try_recv().expect("the swap is queued");
                {
                    let _disk = Blocked::layers(&rig);
                    worker.write(&rig, edit);
                }
                assert_eq!(rig.stored(3), None, "taken back");
                if swapped_before_quitting {
                    write_unheard(&worker, swap);
                    rig.runtime().close_session();
                    for command in requests.try_iter() {
                        worker.commands.send(command).unwrap();
                    }
                    drop(worker);
                } else {
                    quit(&rig, vec![swap]);
                }
                let disk = LayerStore::open_at(rig.root()).unwrap();
                let key = |number| disk.binding("Base", &Trigger::KeyPress(number));
                let case = swapped_before_quitting;
                assert_eq!(key(3), None, "{case}: the refused edit stays out");
                assert_eq!(key(2), None, "{case}: the keys are swapped");
                assert_eq!(key(4), Some(command("original")), "{case}");
            });
        }
    });
}

// --- History after a refused closing write -----------------------------------------------------

#[test]
fn undo_follows_the_file_after_a_refused_closing_write() {
    run_gtk_test(|| {
        catalog_fixture("autosave-history-disk", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let worker = DiskWorker::start();
            layers.borrow().persist().unwrap();
            two_queued_writes(&rig);
            {
                let _disk = Blocked::layers(&rig);
                worker.next(&rig, "the first write");
            }
            worker.next(&rig, "the second write");
            {
                let _disk = Blocked::layers(&rig);
                worker.next(&rig, "the closing write");
            }
            assert!(rig.stored(3).is_some(), "the file holds the first edit");
            assert_eq!(rig.steps(), 2, "so it can be undone");
            rig.ui().autosave.undo();
            rig.ui().autosave.undo();
            assert_eq!([rig.stored(3), rig.stored(4)], [None, None]);
        })
    });
}

#[test]
fn an_undo_the_file_holds_leaves_the_history() {
    run_gtk_test(|| {
        catalog_fixture("autosave-history-undone", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let worker = DiskWorker::start();
            layers.borrow().persist().unwrap();
            rig.select_key(3);
            rig.ui().action_picker.set_selected(0);
            worker.next(&rig, "the edit");
            rig.ui().autosave.undo();
            rig.select_key(4);
            rig.ui().action_picker.set_selected(0);
            {
                let _disk = Blocked::layers(&rig);
                worker.next(&rig, "the undo");
            }
            assert!(rig.stored(3).is_some(), "the undo is taken back");
            // This one carries the undo to the file.
            worker.next(&rig, "the second edit");
            {
                let _disk = Blocked::layers(&rig);
                worker.next(&rig, "the closing write");
            }
            assert_eq!(rig.stored(3), None, "the file holds it undone");
            assert_eq!(rig.steps(), 1, "only the second edit is left");
            rig.ui().autosave.undo();
            assert_eq!(rig.stored(4), None, "{}", rig.line());
        })
    });
}

// --- A held edit and an imported weather location ----------------------------------------------

#[test]
fn an_edit_held_during_an_import_keeps_the_location_the_import_brought() {
    run_gtk_test(|| {
        catalog_fixture("autosave-held-location", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let ui = rig.ui();
            let runtime = rig.runtime();
            let root = rig.root();
            for (typed, applied) in [(None, true), (Some("Typed"), false)] {
                sdeck_plus::info::save_location(&root, "Before").unwrap();
                layers
                    .borrow_mut()
                    .bind("Base", Trigger::KeyPress(3), emit("named"))
                    .unwrap();
                layers
                    .borrow_mut()
                    .set_info("Base", &Trigger::KeyPress(3), Some(InfoSource::Weather))
                    .unwrap();
                rig.select_key(4);
                rig.select_key(3);
                runtime.import_configuration(root.join("bundle.sdeck-plus.json"));
                while requests.try_recv().is_ok() {}
                if let Some(typed) = typed {
                    ui.info_location.set_text(typed);
                }
                ui.text_entry.set_text("mine");
                assert_eq!(ui.autosave.flush(), Flush::Held);
                // The import wrote its location, then failed: the bindings are as they were.
                sdeck_plus::info::save_location(&root, "Imported").unwrap();
                runtime.complete_configuration_import(&root, Err("no".into()));
                assert_eq!(
                    sdeck_plus::info::load_location(&root).as_deref(),
                    Some("Imported"),
                    "{typed:?}"
                );
                assert_eq!(
                    rig.stored(3) == Some(emit("mine")),
                    applied,
                    "{typed:?}: {}",
                    rig.line()
                );
                if !applied {
                    assert!(rig.line().contains("location"), "{}", rig.line());
                }
                while requests.try_recv().is_ok() {}
            }
        })
    });
}

#[test]
fn undo_gives_up_an_edit_that_was_never_saved_and_takes_back_the_saved_one() {
    run_gtk_test(|| {
        catalog_fixture("autosave-retry-undo", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            layers.borrow().persist().unwrap();
            rig.select_key(3);
            rig.type_event("saved");
            rig.ui().autosave.flush();
            rig.answer();
            lose_on_key_three(&rig, "never");
            rig.answer();
            rig.ui().autosave.undo();
            assert_eq!(rig.stored(3), None, "the saved edit is taken back");
            assert_eq!(rig.ui().text_entry.text(), "", "the form shows it");
            assert!(!rig.ui().autosave.has_unsaved());
            rig.answer();
            assert_eq!(rig.on_disk(3), None);
        })
    });
}

#[test]
fn after_a_removal_the_form_shows_that_the_control_does_nothing() {
    run_gtk_test(|| {
        catalog_fixture("autosave-removed-form", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let ui = rig.ui();
            rig.select_key(3);
            ui.action_picker.set_selected(0);
            rig.answer();
            rig.click("Remove");
            assert_eq!(rig.stored(3), None);
            let shown = ui.binding_from_widgets(layers).map(|(_, _, action)| action);
            assert_eq!(shown, Ok(Action::None), "the form shows what is stored");
            assert_eq!(rig.toast().label.text(), "Control configuration removed.");
            assert_eq!(ui.status.text(), "", "only the toast confirms it");
        })
    });
}

// --- One history over bindings, texts and pictures, and writes that fail -----------------------

/// artwork.conf made unwritable while this lives: a folder stands where its temporary goes.
struct BlockedArtwork(std::path::PathBuf);

impl BlockedArtwork {
    fn new(rig: &Rig<'_>) -> Self {
        let root = rig
            .artwork()
            .store
            .borrow()
            .as_ref()
            .unwrap()
            .root()
            .to_path_buf();
        let path = root.join("artwork.conf.tmp");
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for BlockedArtwork {
    fn drop(&mut self) {
        std::fs::remove_dir(&self.0).unwrap();
    }
}

/// The button text field of step 2.
fn text_field(rig: &Rig<'_>) -> gtk::TextView {
    descendants_of::<gtk::TextView>(rig.widgets._text_editor.root.upcast_ref()).remove(0)
}

fn type_label(rig: &Rig<'_>, text: &str) {
    text_field(rig).buffer().set_text(text);
}

fn shown_label(rig: &Rig<'_>) -> String {
    let buffer = text_field(rig).buffer();
    buffer
        .text(&buffer.start_iter(), &buffer.end_iter(), true)
        .to_string()
}

/// The button text stored for `key` of the first page.
fn label_of(rig: &Rig<'_>, key: u8) -> String {
    rig.artwork()
        .store
        .borrow()
        .as_ref()
        .unwrap()
        .button_text_in_layer("Base", ArtworkTarget::Keypad(key))
        .map(|value| value.text.clone())
        .unwrap_or_default()
}

/// Wait for the pause of what was typed last.
fn pause(rig: &Rig<'_>) {
    let autosave = rig.ui().autosave.clone();
    run_until("the pause", move || !autosave.is_waiting());
}

#[test]
fn a_burst_whose_only_write_failed_does_not_join_an_earlier_step() {
    run_gtk_test(|| {
        catalog_fixture("autosave-burst-failed", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            layers.borrow().persist().unwrap();
            rig.ui().autosave.set_pause(Duration::from_millis(1));
            rig.select_key(1);
            rig.type_event("a");
            rig.ui().autosave.flush();
            rig.answer();
            // Typing on: the one write of this burst fails and is taken back.
            rig.ui().text_entry.set_text("ab");
            pause(&rig);
            {
                let _disk = Blocked::layers(&rig);
                rig.answer();
            }
            rig.answer();
            assert_eq!(rig.stored(1), Some(emit("a")));
            let steps = rig.steps();
            // Typing further leaves a step of its own, not part of the finished "a".
            rig.ui().text_entry.set_text("abc");
            pause(&rig);
            rig.answer();
            assert_eq!(rig.steps(), steps + 1);
            rig.ui().autosave.undo();
            assert_eq!(rig.stored(1), Some(emit("a")));
        })
    });
}

#[test]
fn a_button_text_that_could_not_be_written_stays_in_its_field_and_saves_again() {
    run_gtk_test(|| {
        catalog_fixture("autosave-text-retry", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            rig.ui().autosave.set_pause(Duration::from_millis(1));
            rig.select_key(1);
            type_label(&rig, "Old");
            rig.ui().autosave.flush();
            {
                let _disk = BlockedArtwork::new(&rig);
                type_label(&rig, "New");
                pause(&rig);
                assert!(
                    rig.line().starts_with("Could not save text"),
                    "{}",
                    rig.line()
                );
                assert_eq!(label_of(&rig, 1), "Old");
                assert_eq!(shown_label(&rig), "New", "what was typed stays");
                assert!(rig.ui().autosave.has_unsaved());
                assert!(!rig.ui().autosave.is_waiting(), "no pause tries it again");
                assert_eq!(rig.ui().autosave.flush(), Flush::Dropped, "still failing");
                assert_eq!(shown_label(&rig), "New");
            }
            assert_eq!(rig.ui().autosave.flush(), Flush::Saved);
            assert_eq!(label_of(&rig, 1), "New");
            assert_eq!(rig.line(), "Autosaved");
            rig.ui().autosave.undo();
            assert_eq!(label_of(&rig, 1), "Old");
            assert_eq!(shown_label(&rig), "Old");
        })
    });
}

#[test]
fn a_failed_button_text_is_given_up_with_a_message_when_another_key_is_shown() {
    run_gtk_test(|| {
        catalog_fixture("autosave-text-left", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            rig.select_key(1);
            type_label(&rig, "Old");
            rig.ui().autosave.flush();
            let _disk = BlockedArtwork::new(&rig);
            type_label(&rig, "New");
            rig.ui().autosave.flush();
            rig.select_key(2);
            let line = rig.line();
            assert!(
                line.starts_with("Not saved: ") && line.ends_with("Key 1 keeps its previous text."),
                "{line}"
            );
            assert!(!rig.ui().autosave.has_unsaved());
            assert_eq!(shown_label(&rig), "");
            rig.select_key(1);
            assert_eq!(shown_label(&rig), "Old", "the field shows what is stored");
        })
    });
}

/// A dial keeps the key's text form loaded: what was given up must not stay in it.
#[test]
fn a_failed_button_text_given_up_from_a_dial_is_not_left_in_the_keys_field() {
    run_gtk_test(|| {
        catalog_fixture("autosave-text-dial", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            rig.select_key(1);
            type_label(&rig, "Old");
            rig.ui().autosave.flush();
            let _disk = BlockedArtwork::new(&rig);
            type_label(&rig, "New");
            rig.ui().autosave.flush();
            select_dial(&rig);
            assert!(!rig.ui().autosave.has_unsaved());
            rig.select_key(1);
            assert_eq!(shown_label(&rig), "Old");
        })
    });
}

#[test]
fn undo_gives_up_a_failed_button_text_and_takes_back_the_step_before_it() {
    run_gtk_test(|| {
        catalog_fixture("autosave-text-undo", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            rig.select_key(1);
            type_label(&rig, "Old");
            rig.ui().autosave.flush();
            {
                let _disk = BlockedArtwork::new(&rig);
                type_label(&rig, "New");
                rig.ui().autosave.flush();
            }
            rig.ui().autosave.undo();
            assert_eq!(label_of(&rig, 1), "", "not saved first and then undone");
            assert_eq!(shown_label(&rig), "");
            assert!(!rig.ui().autosave.has_unsaved());
        })
    });
}

#[test]
fn choosing_a_picture_saves_a_failed_button_text_first() {
    run_gtk_test(|| {
        catalog_fixture("autosave-text-picture", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            rig.select_key(1);
            {
                let _disk = BlockedArtwork::new(&rig);
                type_label(&rig, "New");
                rig.ui().autosave.flush();
            }
            let artwork = rig.artwork();
            let picture = super::studio_step_panel_tests::picture_file("retry", 0xff00_00ff);
            let owner = artwork.capture_owner();
            artwork.import(&owner, &picture).unwrap();
            std::fs::remove_file(picture).unwrap();
            assert_eq!(label_of(&rig, 1), "New");
            assert!(!rig.ui().autosave.has_unsaved());
            // Two steps, the picture the latest.
            rig.ui().autosave.undo();
            assert_eq!(label_of(&rig, 1), "New");
            rig.ui().autosave.undo();
            assert_eq!(label_of(&rig, 1), "");
        })
    });
}

#[test]
fn a_failed_none_chosen_over_nothing_is_saved_again() {
    run_gtk_test(|| {
        catalog_fixture("autosave-none-retry", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            layers.borrow().persist().unwrap();
            rig.select_key(4);
            rig.ui().autosave.commit_none();
            assert_eq!(rig.stored(4), Some(Action::None));
            {
                let _disk = Blocked::layers(&rig);
                rig.answer();
            }
            rig.answer();
            assert_eq!(rig.stored(4), None, "taken back");
            assert!(rig.ui().autosave.has_unsaved(), "and still pending");
            rig.ui().autosave.flush();
            rig.answer();
            assert_eq!(rig.stored(4), Some(Action::None));
            assert_eq!(rig.on_disk(4), Some(Action::None));
        })
    });
}

#[test]
fn none_chosen_during_a_key_swap_is_stored_when_it_ends() {
    run_gtk_test(|| {
        catalog_fixture("autosave-none-held", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            rig.select_key(4);
            assert!(rig.runtime().swap_keys("Base", 1, 3));
            rig.ui().autosave.commit_none();
            assert_eq!(rig.stored(4), None, "held");
            rig.runtime()
                .complete_key_swap("Base", 1, 3, Err("test".into()));
            assert_eq!(rig.stored(4), Some(Action::None));
        })
    });
}

#[test]
fn autosaved_is_not_said_while_an_unfinished_command_waits() {
    run_gtk_test(|| {
        catalog_fixture("autosave-line-waits", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            rig.select_key(1);
            rig.ui().action_picker.set_selected(1);
            type_label(&rig, "Label");
            rig.ui().autosave.flush();
            assert_eq!(label_of(&rig, 1), "Label");
            assert!(rig.line().starts_with("Not saved yet: "), "{}", rig.line());
        })
    });
}

#[test]
fn a_step_put_back_after_a_failed_undo_keeps_its_place_in_the_history() {
    run_gtk_test(|| {
        catalog_fixture("autosave-undo-order", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            layers.borrow().persist().unwrap();
            rig.select_key(3);
            rig.ui().action_picker.set_selected(0);
            rig.answer();
            rig.ui().autosave.undo();
            // Edited before the disk answers the Undo, which then fails.
            rig.select_key(1);
            type_label(&rig, "Later");
            rig.ui().autosave.flush();
            {
                let _disk = Blocked::layers(&rig);
                rig.answer();
            }
            rig.answer();
            let bound = Some(Action::SwitchLayer("Base".into()));
            assert_eq!(rig.stored(3), bound, "the Undo did not hold");
            assert_eq!(rig.steps(), 2);
            rig.ui().autosave.undo();
            assert_eq!(label_of(&rig, 1), "", "the latest edit goes first");
            assert_eq!(rig.stored(3), bound);
            rig.ui().autosave.undo();
            assert_eq!(rig.stored(3), None);
        })
    });
}

#[test]
fn edits_held_during_a_key_swap_are_saved_in_the_order_made() {
    run_gtk_test(|| {
        catalog_fixture("autosave-held-order", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            assert!(rig.runtime().swap_keys("Base", 1, 3));
            rig.select_key(4);
            rig.ui().action_picker.set_selected(0);
            rig.select_key(5);
            type_label(&rig, "Text");
            assert_eq!(rig.ui().autosave.flush(), Flush::Held);
            rig.runtime()
                .complete_key_swap("Base", 1, 3, Err("test".into()));
            assert_eq!(label_of(&rig, 5), "Text");
            rig.ui().autosave.undo();
            assert_eq!(label_of(&rig, 5), "", "the text was typed last");
            assert!(rig.stored(4).is_some());
        })
    });
}

/// Keys 1 and 3 hold the same artwork, none, so only the swap itself says that what was typed
/// was for the key that is now third.
#[test]
fn a_key_swap_gives_up_a_button_text_that_could_not_be_written() {
    run_gtk_test(|| {
        catalog_fixture("autosave-text-swap", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            layers.borrow().persist().unwrap();
            let worker = DiskWorker::start();
            rig.select_key(1);
            {
                let _disk = BlockedArtwork::new(&rig);
                type_label(&rig, "New");
                rig.ui().autosave.flush();
                assert!(rig.runtime().swap_keys("Base", 1, 3));
            }
            worker.next(&rig, "the swap");
            assert!(!rig.ui().autosave.has_unsaved(), "given up with the swap");
            assert_eq!(
                label_of(&rig, 1),
                "",
                "nothing typed lands on the other key"
            );
            assert_eq!(label_of(&rig, 3), "");
            assert_eq!(shown_label(&rig), "");
        })
    });
}

/// A page change that failed leaves the file behind the window; a button text is written apart
/// from it, so saving one says nothing about that change until the file holds it too.
#[test]
fn autosaved_is_not_said_over_a_change_the_file_still_lacks() {
    run_gtk_test(|| {
        catalog_fixture("autosave-behind", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            layers.borrow().persist().unwrap();
            // A change outside any edit of a control, whose write the disk refuses twice.
            layers
                .borrow_mut()
                .bind("Base", Trigger::KeyPress(6), emit("page change"))
                .unwrap();
            {
                let _disk = Blocked::layers(&rig);
                rig.runtime().layer_save_failed("No space");
                rig.answer();
            }
            assert_eq!(rig.on_disk(6), None);
            rig.select_key(1);
            type_label(&rig, "Label");
            rig.ui().autosave.flush();
            assert_ne!(rig.line(), "Autosaved", "key 6 is not in the file yet");
            rig.answer();
            assert_eq!(rig.on_disk(6), Some(emit("page change")));
            assert_eq!(rig.line(), "Autosaved");
        })
    });
}

// --- Gestures of the whole strip, and the sections that do not have them ------------------------

/// Select the strip (number 0) or one of its sections and choose `event`, as the picker does.
fn choose_touch_event(rig: &Rig<'_>, number: u8, event: &str) {
    rig.ui()
        .select_control(ControlKind::Touch, Some(number), true)
        .unwrap();
    rig.ui().load_selected_binding(rig.layers);
    let index = (0..rig.ui().event_model.n_items())
        .find(|i| {
            rig.ui()
                .event_model
                .string(*i)
                .is_some_and(|name| name == event)
        })
        .expect("the event is offered");
    rig.ui().event_picker.set_selected(index);
}

fn swipe_up() -> Trigger {
    Trigger::TouchSwipe(sdeck_plus::layers::SwipeDirection::Up)
}

#[test]
fn a_gesture_of_the_strip_is_its_own_undo_step() {
    run_gtk_test(|| {
        with_touch_pages("autosave-gesture-undo", |rig| {
            rig.select_key(3);
            rig.type_event("key three");
            rig.ui().autosave.flush();
            rig.answer();
            choose_touch_event(rig, 0, "Swipe up");
            rig.type_event("swiped");
            rig.ui().autosave.flush();
            rig.answer();
            assert_eq!(rig.steps(), 2);
            rig.ui().autosave.undo();
            rig.answer();
            assert_eq!(rig.stored(3), Some(emit("key three")));
            assert_eq!(rig.layers.borrow().binding("Base", &swipe_up()), None);
        })
    });
}

#[test]
fn a_refused_gesture_of_the_strip_is_told_truthfully() {
    run_gtk_test(|| {
        with_touch_pages("autosave-gesture-fail", |rig| {
            let worker = DiskWorker::start();
            rig.layers.borrow().persist().unwrap();
            choose_touch_event(rig, 0, "Swipe up");
            rig.ui().action_picker.set_selected(0);
            {
                let _disk = Blocked::layers(rig);
                worker.next(rig, "the edit");
                while let Ok(command) = rig.requests.try_recv() {
                    worker.write(rig, command);
                }
            }
            let disk = LayerStore::open_at(rig.layers.borrow().root()).unwrap();
            assert_eq!(
                rig.layers.borrow().binding("Base", &swipe_up()),
                disk.binding("Base", &swipe_up()),
                "{}",
                rig.line()
            );
        })
    });
}

#[test]
fn remove_on_the_strip_takes_its_gestures_and_no_section_and_undo_brings_them_back() {
    run_gtk_test(|| {
        with_touch_pages("autosave-gesture-remove", |rig| {
            choose_touch_event(rig, 2, "Tap");
            rig.type_event("section two");
            choose_touch_event(rig, 0, "Swipe up");
            rig.type_event("swiped");
            rig.ui().autosave.flush();
            rig.answer();
            rig.click("Remove");
            rig.answer();
            let tap = Trigger::ZoneTap(2);
            assert_eq!(rig.layers.borrow().binding("Base", &swipe_up()), None);
            assert_eq!(
                rig.layers.borrow().binding("Base", &tap),
                Some(emit("section two"))
            );
            rig.ui().autosave.undo();
            rig.answer();
            assert_eq!(
                rig.layers.borrow().binding("Base", &swipe_up()),
                Some(emit("swiped"))
            );
        })
    });
}

#[test]
fn a_section_never_takes_a_gesture_of_the_whole_strip() {
    run_gtk_test(|| {
        with_touch_pages("autosave-section-gesture", |rig| {
            // However the event is chosen: by the picker while a section is shown, or by the
            // section being chosen while a gesture of the strip is shown.
            choose_touch_event(rig, 2, "Swipe up");
            assert_eq!(
                rig.ui()
                    .event_model
                    .string(rig.ui().event_picker.selected()),
                Some("Tap".into())
            );
            choose_touch_event(rig, 0, "Swipe up");
            rig.ui().control_number_picker.set_selected(3);
            assert_eq!(
                rig.ui()
                    .event_model
                    .string(rig.ui().event_picker.selected()),
                Some("Tap".into())
            );
            rig.type_event("section three");
            rig.ui().autosave.flush();
            rig.answer();
            assert_eq!(
                rig.layers.borrow().binding("Base", &Trigger::ZoneTap(3)),
                Some(emit("section three"))
            );
            assert_eq!(rig.layers.borrow().binding("Base", &swipe_up()), None);
        })
    });
}

#[test]
fn a_commit_that_reaches_past_its_control_is_refused_and_queues_nothing() {
    run_gtk_test(|| {
        with_touch_pages("autosave-outside", |rig| {
            let before = held(rig.layers);
            let refused =
                rig.runtime()
                    .commit_recorded_edit("Base", ControlKind::Touch, 2, |store| {
                        // What the edit wrote beside the store goes back too.
                        sdeck_plus::info::save_location(store.root(), "Oslo")?;
                        store.bind("Base", swipe_up(), emit("swipe"))
                    });
            assert_eq!(location(rig), None);
            assert!(
                matches!(refused, Err(feature_runtime::CommitError::Invalid(_))),
                "{refused:?}"
            );
            assert_eq!(held(rig.layers), before);
            assert!(rig.requests.try_recv().is_err(), "nothing was queued");
        })
    });
}

// --- The weather location, the file and the bundle ----------------------------------------------

fn information_file(rig: &Rig<'_>) -> Option<String> {
    std::fs::read_to_string(rig.root().join("info.json")).ok()
}

/// Export the session's stores and import the bundle into a fresh folder, which is returned.
fn export_and_import(rig: &Rig<'_>, tag: &str) -> std::path::PathBuf {
    let scratch = std::env::temp_dir().join(format!("sdeck-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).unwrap();
    let bundle = scratch.join("bundle.json");
    sdeck_plus::config_bundle::export_for(&rig.root(), &bundle, rig.ui().model.get())
        .expect("export works");
    let imported = scratch.join("imported");
    sdeck_plus::config_bundle::import_for(&bundle, &imported, rig.ui().model.get())
        .expect("import works");
    imported
}

#[test]
fn export_works_after_the_first_weather_location_is_undone_or_fails() {
    run_gtk_test(|| {
        catalog_fixture("autosave-weather-export", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            layers.borrow().persist().unwrap();
            let ui = rig.ui();
            rig.select_key(3);
            choose_weather(ui, "London");
            ui.autosave.flush();
            rig.answer();
            ui.autosave.undo();
            rig.answer();
            assert_eq!(information_file(&rig), None, "there was no file before");
            export_and_import(&rig, "v4-undo");
            // The same after a failed write puts it back.
            rig.select_key(4);
            choose_weather(ui, "Lima");
            ui.autosave.flush();
            {
                let _disk = Blocked::layers(&rig);
                rig.answer();
            }
            rig.answer();
            assert_eq!(location(&rig), None);
            export_and_import(&rig, "v4-failed");
        })
    });
}

#[test]
fn a_disk_left_behind_is_told_with_what_is_at_risk() {
    run_gtk_test(|| {
        catalog_fixture("autosave-at-risk", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let worker = DiskWorker::start();
            layers.borrow().persist().unwrap();
            // A write the worker makes: it knows what the file holds from then on.
            rig.select_key(3);
            rig.ui().action_picker.set_selected(0);
            worker.next(&rig, "the edit");
            let snapshot = {
                let mut store = layers.borrow_mut();
                store.create("Extra").unwrap();
                store.clone()
            };
            rig.runtime().persist(snapshot);
            {
                let _disk = Blocked::layers(&rig);
                worker.next(&rig, "the page");
                worker.next(&rig, "the closing write");
            }
            let message = rig.toast().label.text();
            assert!(message.contains("may not be in the file"), "{message}");
            // The page behind its profile, as it is named wherever it is chosen.
            assert!(
                message.contains("the new page \u{201c}Extra / Page 1\u{201d}"),
                "{message}"
            );
            assert!(!message.contains("Key 3"), "it is in the file: {message}");
        })
    });
}

#[test]
fn a_profile_the_disk_did_not_take_is_written_again_or_named() {
    run_gtk_test(|| {
        catalog_fixture("autosave-profile", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let worker = DiskWorker::start();
            layers.borrow().persist().unwrap();
            rig.select_key(3);
            rig.ui().action_picker.set_selected(0);
            worker.next(&rig, "the edit");
            let create = |name: &str| {
                let snapshot = {
                    let mut store = layers.borrow_mut();
                    store.create(name).unwrap();
                    store.clone()
                };
                rig.runtime().save_profile(snapshot);
            };
            let on_disk = |name: &str| {
                LayerStore::open_at(rig.root())
                    .unwrap()
                    .names()
                    .contains(&name.to_owned())
            };
            // The disk refuses once: the profile is written again.
            create("Travel");
            {
                let _disk = Blocked::layers(&rig);
                worker.next(&rig, "the profile");
            }
            worker.next(&rig, "the write that closes it");
            assert!(on_disk("Travel"), "{}", rig.line());
            // It keeps refusing: what is only in the window is named.
            create("Painting");
            {
                let _disk = Blocked::layers(&rig);
                worker.next(&rig, "the profile");
                worker.next(&rig, "the write that closes it");
            }
            let message = rig.toast().label.text();
            assert!(message.contains("may not be in the file"), "{message}");
            // Painting's page, behind its profile; Travel is in the file and is not listed.
            let named = "may not be in the file: the new page \u{201c}Painting / Page 1\u{201d}.";
            assert!(message.ends_with(named), "{message}");
            assert_ne!(rig.line(), "Autosaved");
        })
    });
}

/// The folder of the session refuses new files and removals while this lives.
struct ReadOnly(std::path::PathBuf);

impl ReadOnly {
    fn new(rig: &Rig<'_>) -> Self {
        use std::os::unix::fs::PermissionsExt;
        let root = rig.root();
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o500)).unwrap();
        Self(root)
    }
}

impl Drop for ReadOnly {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o700));
    }
}

#[test]
fn an_undo_whose_location_cannot_be_written_stays_on_offer() {
    run_gtk_test(|| {
        catalog_fixture("autosave-location-undo", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            layers.borrow().persist().unwrap();
            let ui = rig.ui();
            rig.select_key(3);
            choose_weather(ui, "London");
            ui.autosave.flush();
            rig.answer();
            {
                let _disk = ReadOnly::new(&rig);
                ui.autosave.undo();
                assert!(rig.line().contains("Could not undo"), "{}", rig.line());
                assert_eq!(rig.steps(), 1, "it is not lost");
                assert_eq!(location(&rig).as_deref(), Some("London"));
                assert_eq!(
                    layers.borrow().info_source("Base", &Trigger::KeyPress(3)),
                    Some(InfoSource::Weather)
                );
            }
            ui.autosave.undo();
            rig.answer();
            assert_eq!(location(&rig), None);
            assert_eq!(
                layers.borrow().info_source("Base", &Trigger::KeyPress(3)),
                None
            );
        })
    });
}

#[test]
fn whatever_event_is_chosen_the_form_edits_the_control_shown_on_every_model() {
    run_gtk_test(|| {
        for model in DeviceModel::connectable() {
            let Some(fixture) = model_fixture("autosave-triggers", model, |store, images| {
                let organization = sdeck_plus::organization::Organization::in_memory(store);
                store
                    .initialize_touchscreens(&organization, images)
                    .unwrap();
            }) else {
                return;
            };
            let ui = &fixture.widgets.binding_ui;
            let layers = &fixture.layers;
            let mut controls: Vec<(ControlKind, u8)> = model
                .key_numbers()
                .map(|n| (ControlKind::Button, n))
                .collect();
            controls.extend(model.dial_numbers().map(|n| (ControlKind::Encoder, n)));
            if model.has_touch() {
                controls.push((ControlKind::Touch, 0));
                controls.extend(model.zone_numbers().map(|n| (ControlKind::Touch, n)));
            }
            controls.extend(
                model
                    .touch_button_numbers()
                    .map(|n| (ControlKind::TouchButton, n)),
            );
            if model.has_info_window() {
                controls.push((ControlKind::Window, 1));
            }
            for (control, number) in controls {
                ui.select_control(control, Some(number), true).unwrap();
                ui.load_selected_binding(layers);
                // Every entry of the list, offered for this control or not, and a key's hold.
                for index in 0..ui.event_model.n_items() {
                    for hold in [false, true] {
                        ui.hold_toggle.set_active(hold);
                        ui.event_picker.set_selected(index);
                        let (_, trigger) = ui.selected_layer_and_trigger(layers).unwrap();
                        let (page, kind, shown) = ui.selected_layer_and_control(layers).unwrap();
                        assert_eq!((kind, shown), (control, number), "{}", model.id);
                        let snapshot = sdeck_plus::binding_editor::control_triggers(
                            &layers.borrow(),
                            &page,
                            kind,
                            shown,
                        )
                        .unwrap();
                        assert!(
                            snapshot.contains(&trigger),
                            "{}: {kind:?} {shown} would edit {trigger:?}",
                            model.id
                        );
                    }
                }
            }
        }
    });
}
