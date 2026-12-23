//! Multi action editor (feature task T4): the numbered step list in More actions, each step's
//! menu, the Add/Edit step popover, waits, Save and the dedicated icon. Editing a step never
//! runs it.
use super::dial_action_tests::{catalog_row, choose_event, drop_on_dial};
use super::overlay_tests::{dismissed_before_the_focus_leaves, give_back, take_focus, wait_until};
use super::preview_model_tests::descendants_of;
use super::shortcut_reference_tests::open_reference;
use super::*;
use sdeck_plus::{
    binding_icons::BindingIcon,
    desktop_actions::DesktopAction,
    features::{FeatureAction, MultiStep},
};

fn multi(steps: Vec<MultiStep>) -> Action {
    Action::Feature(FeatureAction::Multi { steps })
}

fn step(action: Action) -> MultiStep {
    MultiStep::Action(action)
}

fn wait(milliseconds: u32) -> MultiStep {
    MultiStep::Wait { milliseconds }
}

/// Production widgets whose layer commands and device pictures the test keeps.
pub(super) struct Editor {
    root: std::path::PathBuf,
    pub(super) window: ApplicationWindow,
    pub(super) widgets: MonitorWidgets,
    layers: Rc<RefCell<LayerStore>>,
    artwork: ArtworkUi,
    requests: mpsc::Receiver<LayerCommand>,
    hardware: mpsc::Receiver<ArtworkCommand>,
}

impl Drop for Editor {
    fn drop(&mut self) {
        self.window.destroy();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

pub(super) fn editor(tag: &str, setup: impl FnOnce(&mut LayerStore)) -> Option<Editor> {
    editor_sized(tag, (DEFAULT_WIDTH, DEFAULT_HEIGHT), setup)
}

/// [`editor`] in a window that opens at `size`: a Wayland compositor that has configured a
/// window ignores a smaller default size asked for later.
fn editor_sized(
    tag: &str,
    size: (i32, i32),
    setup: impl FnOnce(&mut LayerStore),
) -> Option<Editor> {
    if !init_gtk_for_test() {
        return None;
    }
    gtk::Settings::default()
        .unwrap()
        .set_gtk_enable_animations(false);
    let (root, mut store, images, _) = artwork_fixture(tag);
    setup(&mut store);
    store.persist().unwrap();
    let layers = Rc::new(RefCell::new(store));
    let (output, hardware) = mpsc::channel();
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
    let (commands, requests) = mpsc::channel();
    let window = ApplicationWindow::builder()
        .default_width(size.0)
        .default_height(size.1)
        .build();
    install_style(&window);
    let widgets = build_widgets(window.clone(), layers.clone(), artwork.clone(), commands);
    window.set_child(Some(&widgets.root));
    window.present();
    wait_for_frame(&window);
    while requests.try_recv().is_ok() {}
    Some(Editor {
        root,
        window,
        widgets,
        layers,
        artwork,
        requests,
        hardware,
    })
}

impl Editor {
    pub(super) fn ui(&self) -> &BindingUi {
        &self.widgets.binding_ui
    }

    pub(super) fn list(&self) -> multi_editor::StepList {
        self.ui()
            .feature_editor
            .steps()
            .expect("the binding editor owns a step list")
            .clone()
    }

    pub(super) fn dialog(&self) -> multi_editor::StepDialog {
        self.list().dialog().expect("a step popover was opened")
    }

    /// The step popover while it is open.
    pub(super) fn open_popover(&self) -> Option<gtk::Popover> {
        descendants_of::<gtk::Popover>(self.list().root().upcast_ref())
            .into_iter()
            .find(|popover| popover.has_css_class("step-popover") && popover.is_visible())
    }

    pub(super) fn popover(&self) -> gtk::Popover {
        self.open_popover().expect("the step popover is open")
    }

    /// The error the open popover announces, if it shows one.
    fn step_error(&self) -> Option<String> {
        descendants_of::<Label>(self.open_popover()?.upcast_ref())
            .into_iter()
            .find(|label| {
                label.accessible_role() == gtk::AccessibleRole::Alert && label.is_visible()
            })
            .map(|label| label.text().to_string())
    }

    pub(super) fn focus(&self) -> Option<gtk::Widget> {
        gtk::prelude::GtkWindowExt::focus(&self.window)
    }

    pub(super) fn select_key(&self, number: usize) {
        key_button(&self.widgets.key_labels[number - 1]).emit_clicked();
        assert_eq!(self.ui().control_kind(), ControlKind::Button);
        assert_eq!(self.ui().control_number(), Some(number as u8));
    }

    fn save(&self) {
        commit_edits(self.ui());
    }

    fn toast(&self) -> String {
        self.widgets.toast.label.text().to_string()
    }

    /// The line under the form.
    fn line(&self) -> String {
        self.ui().autosave.status().text().to_string()
    }

    pub(super) fn summaries(&self) -> Vec<String> {
        self.list()
            .rows()
            .iter()
            .map(|row| row.summary.text().to_string())
            .collect()
    }

    /// What the store holds for `trigger` now.
    pub(super) fn stored(&self, trigger: &Trigger) -> Option<Action> {
        self.layers.borrow().binding("Base", trigger)
    }

    /// The binding of `trigger` in each save sent since the last call, oldest first.
    pub(super) fn saves(&self, trigger: &Trigger) -> Vec<Option<Action>> {
        self.commands()
            .into_iter()
            .filter_map(|command| match command {
                LayerCommand::SaveBinding(snapshot, _) => Some(snapshot.binding("Base", trigger)),
                _ => None,
            })
            .collect()
    }

    /// Every command the editor sent since the last call; none of them may run an action.
    fn commands(&self) -> Vec<LayerCommand> {
        let commands: Vec<_> = self.requests.try_iter().collect();
        for command in &commands {
            assert!(
                !matches!(
                    command,
                    LayerCommand::Execute { .. } | LayerCommand::ExecuteStep { .. }
                ),
                "editing or saving must never run an action"
            );
        }
        commands
    }

    /// The stored binding after the saved snapshot is written and read back from disk.
    fn reloaded(&self, trigger: &Trigger) -> Option<Action> {
        let snapshot = self
            .commands()
            .into_iter()
            .rev()
            .find_map(|command| match command {
                LayerCommand::SaveBinding(snapshot, _) => Some(snapshot),
                _ => None,
            })
            .expect("saving enqueues the store");
        snapshot.persist().unwrap();
        let reloaded = LayerStore::open_at(self.root.join("layers")).unwrap();
        reloaded.binding("Base", trigger)
    }
}

/// The button of a step's row carrying `class`: the step itself or its menu.
fn step_button(row: &multi_editor::StepRow, class: &str) -> Button {
    descendants_of::<Button>(row.root.upcast_ref())
        .into_iter()
        .find(|button| button.has_css_class(class))
        .unwrap_or_else(|| panic!("no .{class} in the step's row"))
}

/// The texts of every label under `widget`, in order.
fn texts(widget: &gtk::Widget) -> Vec<String> {
    let mut found = Vec::new();
    if let Some(label) = widget.downcast_ref::<Label>() {
        found.push(label.text().to_string());
    }
    let mut child = widget.first_child();
    while let Some(current) = child {
        found.extend(texts(&current));
        child = current.next_sibling();
    }
    found
}

fn icon_ids(widget: &gtk::Widget) -> Vec<String> {
    let mut found = Vec::new();
    let mut pending = vec![widget.clone()];
    while let Some(current) = pending.pop() {
        if let Some(area) = current.downcast_ref::<gtk::DrawingArea>() {
            if area.has_css_class("binding-icon") && area.is_visible() {
                found.push(area.widget_name().to_string());
            }
        }
        let mut child = current.last_child();
        while let Some(next) = child {
            child = next.prev_sibling();
            pending.push(next);
        }
    }
    found
}

fn entry_with_placeholder(widget: &gtk::Widget, placeholder: &str) -> Entry {
    let mut entries = Vec::new();
    collect_entries(widget, &mut entries);
    entries
        .into_iter()
        .find(|entry| entry.placeholder_text().as_deref() == Some(placeholder))
        .unwrap_or_else(|| panic!("entry {placeholder}"))
}

/// Opens Add step and fills the action form with the given type and text.
fn add_text_step(editor: &Editor, picker: u32, text: &str) {
    editor.list().add_step.emit_clicked();
    let dialog = editor.dialog();
    assert!(
        editor.open_popover().is_some(),
        "Add step opens the popover"
    );
    dialog.form.picker.set_selected(picker);
    dialog.form.core.text_entry.set_text(text);
    dialog.primary.emit_clicked();
}

fn add_wait(editor: &Editor, value: &str, seconds: bool) {
    editor.list().add_wait.emit_clicked();
    let dialog = editor.dialog();
    dialog.wait_value.set_text(value);
    dialog.wait_unit.set_selected(u32::from(seconds));
    dialog.primary.emit_clicked();
}

#[test]
fn multi_action_is_offered_only_for_key_press_and_key_hold() {
    run_gtk_test(|| {
        let Some(editor) = editor("multi-offered", |_| {}) else {
            return;
        };
        let ui = editor.ui();
        assert!(
            ui.feature_editor.offered().contains(&"Multi action"),
            "a key press offers Multi action"
        );
        ui.hold_toggle.set_active(true);
        assert!(
            ui.feature_editor.offered().contains(&"Multi action"),
            "a key hold offers Multi action"
        );
        ui.hold_toggle.set_active(false);
        ui.select_control(ControlKind::Encoder, Some(1), true)
            .unwrap();
        for event in 0..3 {
            ui.event_picker.set_selected(event);
            assert!(
                !ui.feature_editor.offered().contains(&"Multi action"),
                "dial event {event} does not offer it"
            );
        }
        ui.select_control(ControlKind::Touch, Some(0), true)
            .unwrap();
        let touch = ui.feature_editor.offered();
        assert!(!touch.contains(&"Multi action"), "the touch strip does not");
        assert!(
            touch.contains(&"Next touchscreen page"),
            "touch keeps its own choices"
        );
        // Dragged from a key's catalog onto a dial it is refused like an unfit plugin
        // action: the editor stays on the key and nothing is stored or sent.
        ui.select_control(ControlKind::Button, Some(1), true)
            .unwrap();
        assert!(drop_on_dial(&editor.widgets, "Multi action", 0));
        choose_event(&editor.widgets, 0, "Press");
        assert_eq!(
            editor.toast(),
            "Multi action cannot be assigned to a dial press."
        );
        assert_eq!(ui.control_kind(), ControlKind::Button);
        assert!(!editor.list().root().is_mapped(), "no step list was opened");
        assert_eq!(
            editor
                .layers
                .borrow()
                .binding("Base", &Trigger::EncoderPress(1)),
            None
        );
        assert!(!editor
            .commands()
            .iter()
            .any(|command| matches!(command, LayerCommand::SaveBinding(..))));
        // On a key the catalog shows the empty step list as a draft.
        catalog_row(&editor.widgets, "Multi action").emit_clicked();
        assert_eq!(ui.action_kind(), ActionKind::Extended);
        assert!(
            editor.list().root().is_mapped(),
            "the step list replaces the fields"
        );
        assert!(editor.list().rows().is_empty());
        assert!(editor.list().add_step.is_mapped() && editor.list().add_wait.is_mapped());
        assert_eq!(
            editor
                .layers
                .borrow()
                .binding("Base", &Trigger::KeyPress(1)),
            None
        );
        assert!(
            editor.commands().is_empty(),
            "choosing Multi writes nothing"
        );
    });
}

#[test]
fn adding_an_action_step_and_a_wait_then_saving_stores_the_exact_multi_action() {
    run_gtk_test(|| {
        let Some(editor) = editor("multi-add-save", |_| {}) else {
            return;
        };
        let ui = editor.ui();
        catalog_row(&editor.widgets, "Multi action").emit_clicked();
        assert!(ui.is_dirty(), "a multi action with no steps is not saved");
        add_text_step(&editor, 1, "echo one");
        assert!(editor.open_popover().is_none(), "Add closes the popover");
        add_wait(&editor, "2", true);
        add_text_step(&editor, 4, "lights");
        assert_eq!(
            editor.summaries(),
            ["Run echo one", "Wait 2 s", "Emit lights"]
        );
        let numbers: Vec<String> = editor
            .list()
            .rows()
            .iter()
            .map(|row| row.number.text().to_string())
            .collect();
        assert_eq!(numbers, ["1", "2", "3"]);
        let expected = multi(vec![
            step(Action::Command("echo one".into())),
            wait(2000),
            step(Action::Emit("lights".into())),
        ]);
        // Each step is saved as it is added.
        assert_eq!(
            editor
                .layers
                .borrow()
                .binding("Base", &Trigger::KeyPress(1)),
            Some(expected.clone())
        );
        assert!(!ui.is_dirty(), "saving makes the list the new baseline");
        assert_eq!(editor.reloaded(&Trigger::KeyPress(1)), Some(expected));
    });
}

#[test]
fn up_down_and_remove_reorder_and_delete_steps() {
    run_gtk_test(|| {
        let saved = multi(vec![
            step(Action::Command("a".into())),
            wait(100),
            step(Action::Command("b".into())),
        ]);
        let Some(editor) = editor("multi-reorder", |store| {
            store.bind("Base", Trigger::KeyPress(2), saved).unwrap();
        }) else {
            return;
        };
        editor.select_key(2);
        let ui = editor.ui();
        assert!(!ui.is_dirty());
        let rows = editor.list().rows();
        assert!(!rows[0].up.is_sensitive(), "the first step cannot move up");
        assert!(
            !rows[2].down.is_sensitive(),
            "the last step cannot move down"
        );
        for (button, name) in [
            (&rows[0].down, "Move down"),
            (&rows[1].up, "Move up"),
            (&rows[1].edit, "Edit step"),
            (&rows[1].remove, "Remove step"),
        ] {
            let tip = button.tooltip_text().unwrap();
            let (title, explanation) = tip.split_once('\n').expect("two-line tooltip");
            assert_eq!(title, name);
            assert!(explanation.contains("step 2") || explanation.contains("step 1"));
            assert!(
                button.has_css_class("overlay-row"),
                "{name} is a row of a menu"
            );
            assert_eq!(texts(button.upcast_ref()), [name]);
        }
        // A tool that cannot be used says why, in words.
        assert_eq!(
            texts(rows[0].up.upcast_ref()),
            ["Move up", "Already the first step."]
        );
        assert_eq!(
            texts(rows[2].down.upcast_ref()),
            ["Move down", "Already the last step."]
        );
        assert!(rows[1].remove.has_css_class("destructive"));
        // The four tools are behind each step's one menu button, under the step's name.
        for (number, (row, summary)) in
            (1..).zip(rows.iter().zip(["Run a", "Wait 100 ms", "Run b"]))
        {
            let more = step_button(row, "multi-step-more");
            super::accessible_name::assert_label(&more, &format!("Step {number} options"));
            let menu = descendants_of::<gtk::Popover>(more.upcast_ref())
                .into_iter()
                .next()
                .expect("the step's menu");
            assert!(!menu.is_visible());
            for tool in [&row.up, &row.down, &row.edit, &row.remove] {
                assert!(tool.is_ancestor(&menu));
            }
            assert!(texts(menu.upcast_ref()).contains(&format!("Step {number} \u{b7} {summary}")));
            more.emit_clicked();
            assert!(menu.is_visible(), "the button opens it");
            menu.popdown();
        }
        rows[0].down.emit_clicked();
        assert_eq!(editor.summaries(), ["Wait 100 ms", "Run a", "Run b"]);
        let moved = step_button(&editor.list().rows()[1], "multi-step-more");
        assert_eq!(
            editor.focus().as_ref(),
            Some(moved.upcast_ref()),
            "the focus follows the moved step"
        );
        assert_eq!(
            editor
                .layers
                .borrow()
                .binding("Base", &Trigger::KeyPress(2)),
            Some(multi(vec![
                wait(100),
                step(Action::Command("a".into())),
                step(Action::Command("b".into())),
            ])),
            "reordering is saved at once"
        );
        editor.list().rows()[2].up.emit_clicked();
        assert_eq!(editor.summaries(), ["Wait 100 ms", "Run b", "Run a"]);
        editor.list().rows()[0].remove.emit_clicked();
        assert_eq!(editor.summaries(), ["Run b", "Run a"]);
        let numbers: Vec<String> = editor
            .list()
            .rows()
            .iter()
            .map(|row| row.number.text().to_string())
            .collect();
        assert_eq!(numbers, ["1", "2"]);
        assert_eq!(
            editor.reloaded(&Trigger::KeyPress(2)),
            Some(multi(vec![
                step(Action::Command("b".into())),
                step(Action::Command("a".into())),
            ]))
        );
    });
}

#[test]
fn edit_loads_a_step_into_the_dialog_and_saves_its_changes() {
    run_gtk_test(|| {
        let Some(editor) = editor("multi-edit", |store| {
            store
                .bind(
                    "Base",
                    Trigger::KeyPress(2),
                    multi(vec![
                        step(Action::Command("echo one".into())),
                        wait(2000),
                        step(Action::Emit("lights".into())),
                    ]),
                )
                .unwrap();
        }) else {
            return;
        };
        editor.select_key(2);
        editor.list().rows()[0].edit.emit_clicked();
        let dialog = editor.dialog();
        assert!(editor.open_popover().is_some());
        assert_eq!(dialog.title.text(), "Edit step");
        assert_eq!(button_caption(&dialog.primary).as_deref(), Some("Save"));
        assert_eq!(texts(dialog.cancel.upcast_ref()), ["Cancel", "Esc"]);
        assert!(dialog.form.root.is_visible() && !dialog.wait_box.is_visible());
        assert_eq!(dialog.form.picker.selected(), 1);
        assert_eq!(dialog.form.core.text_entry.text(), "echo one");
        dialog.form.core.text_entry.set_text("echo two");
        dialog.primary.emit_clicked();
        assert!(editor.open_popover().is_none());
        assert_eq!(editor.summaries()[0], "Run echo two");
        assert!(!editor.ui().is_dirty(), "a step edit is saved at once");
        // A wait opens with its own number and unit.
        editor.list().rows()[1].edit.emit_clicked();
        let dialog = editor.dialog();
        assert_eq!(dialog.title.text(), "Edit wait");
        assert!(dialog.wait_box.is_visible() && !dialog.form.root.is_visible());
        assert_eq!(dialog.wait_value.text(), "2");
        assert_eq!(dialog.wait_unit.selected(), 1, "2000 ms shows as 2 s");
        dialog.wait_value.set_text("750");
        dialog.wait_unit.set_selected(0);
        dialog.primary.emit_clicked();
        assert_eq!(editor.summaries()[1], "Wait 750 ms");
        let edited = Some(multi(vec![
            step(Action::Command("echo two".into())),
            wait(750),
            step(Action::Emit("lights".into())),
        ]));
        assert_eq!(editor.reloaded(&Trigger::KeyPress(2)), edited);
        // Cancel keeps the step as it was. The step itself opens its popover too, and gets the
        // focus back.
        let third = step_button(&editor.list().rows()[2], "multi-step-open");
        third.grab_focus();
        third.emit_clicked();
        let dialog = editor.dialog();
        assert_eq!(dialog.title.text(), "Edit step");
        assert_eq!(dialog.form.picker.selected(), 4);
        dialog.form.core.text_entry.set_text("other");
        dialog.cancel.emit_clicked();
        assert!(editor.open_popover().is_none());
        assert_eq!(editor.focus().as_ref(), Some(third.upcast_ref()));
        assert_eq!(editor.summaries()[2], "Emit lights");
        assert!(
            editor.commands().is_empty(),
            "a cancelled step sends nothing"
        );
        assert_eq!(
            editor
                .layers
                .borrow()
                .binding("Base", &Trigger::KeyPress(2)),
            edited
        );
    });
}

#[test]
fn a_saved_multi_action_fills_the_step_list_when_its_key_is_selected() {
    run_gtk_test(|| {
        let saved = multi(vec![
            step(Action::Command("echo one".into())),
            wait(2000),
            step(Action::Emit("lights".into())),
        ]);
        let held = multi(vec![step(Action::Emit("held".into()))]);
        let (stored, stored_hold) = (saved.clone(), held.clone());
        let Some(editor) = editor("multi-populate", move |store| {
            store.bind("Base", Trigger::KeyPress(2), stored).unwrap();
            store
                .bind("Base", Trigger::KeyHold(3), stored_hold)
                .unwrap();
        }) else {
            return;
        };
        let ui = editor.ui();
        editor.select_key(2);
        assert_eq!(ui.action_kind(), ActionKind::Extended);
        assert!(editor.list().root().is_mapped());
        assert_eq!(
            editor.summaries(),
            ["Run echo one", "Wait 2 s", "Emit lights"]
        );
        let icons: Vec<Vec<String>> = editor
            .list()
            .rows()
            .iter()
            .map(|row| icon_ids(row.root.upcast_ref()))
            .collect();
        assert_eq!(icons, [["command"], ["timer"], ["named-event"]]);
        assert!(!ui.is_dirty(), "loading leaves the editor clean");
        assert_eq!(ui.binding_from_widgets(&editor.layers).unwrap().2, saved);
        // Another key empties the list; the hold of key 3 shows its own steps.
        editor.select_key(1);
        assert!(!editor.list().root().is_mapped());
        assert!(editor.list().rows().is_empty());
        editor.select_key(3);
        ui.hold_toggle.set_active(true);
        assert_eq!(editor.summaries(), ["Emit held"]);
        assert_eq!(ui.binding_from_widgets(&editor.layers).unwrap().2, held);
        assert!(!ui.is_dirty());
    });
}

#[test]
fn save_refuses_an_invalid_step_list_and_stores_nothing() {
    run_gtk_test(|| {
        let Some(editor) = editor("multi-invalid", |store| {
            store
                .bind(
                    "Base",
                    Trigger::KeyPress(1),
                    Action::Command("original".into()),
                )
                .unwrap();
        }) else {
            return;
        };
        let ui = editor.ui();
        let original = Some(Action::Command("original".into()));
        catalog_row(&editor.widgets, "Multi action").emit_clicked();
        assert_eq!(
            editor.line(),
            "Not saved yet: A multi action needs 1 to 16 steps"
        );
        add_wait(&editor, "500", false);
        assert_eq!(
            editor.line(),
            "Not saved yet: A multi action needs at least one action step"
        );
        assert_eq!(
            editor
                .layers
                .borrow()
                .binding("Base", &Trigger::KeyPress(1)),
            original,
            "the old binding stays until the list is valid"
        );
        editor.list().rows()[0].remove.emit_clicked();
        // Go to profile or page is offered, but only the last step may change the page.
        editor.list().add_step.emit_clicked();
        let dialog = editor.dialog();
        dialog.form.picker.set_selected(0);
        select_string(
            &dialog.form.core.layer_target_model,
            &dialog.form.core.layer_target_picker,
            "Studio",
        );
        dialog.primary.emit_clicked();
        assert!(
            editor.open_popover().is_none(),
            "a page step is accepted here"
        );
        // One page step is a valid list: it is saved.
        let page_only = Some(multi(vec![step(Action::SwitchLayer("Studio".into()))]));
        assert_eq!(
            editor
                .layers
                .borrow()
                .binding("Base", &Trigger::KeyPress(1)),
            page_only
        );
        editor.commands();
        add_text_step(&editor, 1, "after");
        assert_eq!(editor.summaries(), ["Go to Studio", "Run after"]);
        assert_eq!(
            editor.line(),
            "Not saved yet: Step 1: Go to profile or page can only be the last step"
        );
        assert_eq!(
            editor
                .layers
                .borrow()
                .binding("Base", &Trigger::KeyPress(1)),
            page_only,
            "an invalid list is never stored"
        );
        assert!(ui.is_dirty(), "the refused draft stays for correction");
        assert!(!editor
            .commands()
            .iter()
            .any(|command| matches!(command, LayerCommand::SaveBinding(..))));
        // Moving the page change last makes it valid.
        editor.list().rows()[0].down.emit_clicked();
        assert_eq!(
            editor.reloaded(&Trigger::KeyPress(1)),
            Some(multi(vec![
                step(Action::Command("after".into())),
                step(Action::SwitchLayer("Studio".into())),
            ]))
        );
    });
}

#[test]
fn the_step_form_offers_no_none_multi_timer_or_touchscreen_actions() {
    run_gtk_test(|| {
        let Some(editor) = editor("multi-step-form", |_| {}) else {
            return;
        };
        catalog_row(&editor.widgets, "Multi action").emit_clicked();
        wait_for_frame(&editor.window);
        let windows = gtk::Window::toplevels().n_items();
        editor.list().add_step.emit_clicked();
        let dialog = editor.dialog();
        assert_eq!(dialog.title.text(), "Add step");
        assert_eq!(button_caption(&dialog.primary).as_deref(), Some("Add"));
        // The shared popover beside its button: no window, one action row of Cancel then Add.
        let popover = editor.popover();
        assert_eq!(gtk::Window::toplevels().n_items(), windows, "no window");
        assert!(popover.has_css_class("guided-popover"));
        assert_eq!(popover.position(), gtk::PositionType::Left);
        let button = editor
            .list()
            .add_step
            .compute_bounds(editor.list().root())
            .unwrap();
        let (set, pointing) = popover.pointing_to();
        assert!(set && (pointing.y() - button.y() as i32).abs() <= 1);
        // A file chooser of the step's form must not dismiss it: no autohide, and a modal
        // window over the app, as a chooser is, leaves it open.
        assert!(!popover.is_autohide());
        let chooser = gtk::Window::builder()
            .modal(true)
            .transient_for(&editor.window)
            .build();
        chooser.present();
        wait_for_frame(&chooser);
        chooser.destroy();
        assert!(editor.open_popover().is_some());
        assert!(dialog.primary.has_css_class("suggested-action"));
        assert_eq!(dialog.cancel.parent(), dialog.primary.parent());
        assert_eq!(
            dialog.cancel.next_sibling().as_ref(),
            Some(dialog.primary.upcast_ref())
        );
        let model = dialog.form.picker.model().unwrap();
        let types: Vec<String> = (0..model.n_items())
            .map(|index| {
                model
                    .item(index)
                    .and_downcast::<gtk::StringObject>()
                    .unwrap()
                    .string()
                    .to_string()
            })
            .collect();
        assert_eq!(
            types,
            [
                "Go to profile or page",
                "Run command",
                "Open application",
                "Shortcut",
                "Send named event",
                "More actions",
                "Play sound",
            ]
        );
        let offered = dialog.form.feature.offered();
        for absent in [
            "Multi action",
            "Start timer",
            "Cancel timer",
            "Next touchscreen page",
            "Previous touchscreen page",
        ] {
            assert!(!offered.contains(&absent), "{absent} is not a step");
        }
        for present in [
            "Next page",
            "Go to page",
            "Type text",
            "Play / pause",
            "Switch scene",
        ] {
            assert!(offered.contains(&present), "{present} is a step");
        }
        // A More actions step is built by the same feature form.
        dialog.form.picker.set_selected(5);
        assert!(dialog.form.feature.root.is_visible());
        dialog
            .form
            .feature
            .populate(&FeatureAction::Desktop(DesktopAction::Website {
                url: "https://example.com".into(),
            }));
        dialog.primary.emit_clicked();
        assert!(editor.open_popover().is_none());
        assert_eq!(editor.summaries(), ["Website https://example.com"]);
    });
}

#[test]
fn waits_convert_their_unit_and_refuse_lengths_outside_10_ms_to_60_s() {
    run_gtk_test(|| {
        let Some(editor) = editor("multi-wait", |_| {}) else {
            return;
        };
        catalog_row(&editor.widgets, "Multi action").emit_clicked();
        add_text_step(&editor, 1, "go");
        add_wait(&editor, "2", true);
        add_wait(&editor, "1.5", true);
        add_wait(&editor, "250", false);
        assert_eq!(
            editor.ui().feature_editor.steps().unwrap().steps(),
            [
                step(Action::Command("go".into())),
                wait(2000),
                wait(1500),
                wait(250),
            ]
        );
        assert_eq!(
            editor.summaries()[1..],
            ["Wait 2 s", "Wait 1500 ms", "Wait 250 ms"]
        );
        for (value, seconds, message) in [
            ("5", false, "Step 5: a wait must last 10 ms to 60 seconds"),
            ("61", true, "Step 5: a wait must last 10 ms to 60 seconds"),
            (
                "60001",
                false,
                "Step 5: a wait must last 10 ms to 60 seconds",
            ),
            ("abc", false, "Step 5: enter how long to wait, as a number"),
            ("", true, "Step 5: enter how long to wait, as a number"),
        ] {
            editor.list().add_wait.emit_clicked();
            let dialog = editor.dialog();
            dialog.wait_value.set_text(value);
            dialog.wait_unit.set_selected(u32::from(seconds));
            assert!(
                editor.popover().is_autohide(),
                "a wait opens no file chooser"
            );
            dialog.primary.emit_clicked();
            assert!(
                editor.open_popover().is_some(),
                "{value:?} keeps the popover open"
            );
            assert_eq!(editor.step_error().as_deref(), Some(message), "{value:?}");
            // Under the field it is about.
            let alert = descendants_of::<Label>(editor.popover().upcast_ref())
                .into_iter()
                .find(|label| label.text() == message)
                .unwrap();
            let top = |widget: &gtk::Widget| widget.compute_bounds(&dialog.wait_box).unwrap().y();
            wait_for_frame(&editor.popover());
            assert!(top(alert.upcast_ref()) > top(dialog.wait_value.upcast_ref()));
            assert_eq!(editor.list().rows().len(), 4, "{value:?} adds nothing");
            dialog.cancel.emit_clicked();
        }
        // The bounds themselves are accepted.
        add_wait(&editor, "10", false);
        add_wait(&editor, "60", true);
        let steps = editor.ui().feature_editor.steps().unwrap().steps();
        assert_eq!(steps[4..], [wait(10), wait(60_000)]);
    });
}

#[test]
fn multi_actions_draw_their_own_icon_on_keys_and_in_menus() {
    run_gtk_test(|| {
        if init_gtk_for_test() {
            app_icon::register().unwrap();
        }
        let saved = multi(vec![step(Action::Command("make".into())), wait(100)]);
        let stored = saved.clone();
        let Some(editor) = editor("multi-icon", move |store| {
            store.bind("Base", Trigger::KeyPress(2), stored).unwrap();
        }) else {
            return;
        };
        assert_eq!(BindingIcon::for_action(&saved), BindingIcon::Multi);
        assert_eq!(BindingIcon::Multi.id(), "multi");
        let theme = gtk::IconTheme::for_display(&gtk::prelude::WidgetExt::display(&editor.window));
        assert!(
            theme.has_icon("sdeck-multi-symbolic"),
            "bundled icon is registered"
        );
        let row = catalog_row(&editor.widgets, "Multi action");
        assert_eq!(icon_ids(row.upcast_ref()), ["multi"]);
        catalog_row(&editor.widgets, "Multi action").emit_clicked();
        let ui = editor.ui();
        // A key has no Action selector: the guidance beside the description names the action,
        // and the step list heading carries the bundled symbolic icon.
        assert!(icon_ids(ui.feature_editor.root.upcast_ref()).contains(&"multi".to_owned()));
        let heading_icon = editor
            .list()
            .root()
            .first_child()
            .and_then(|row| row.first_child())
            .and_downcast::<gtk::Image>()
            .expect("step list heading icon");
        assert_eq!(
            heading_icon.icon_name().as_deref(),
            Some("sdeck-multi-symbolic")
        );
        assert_eq!(
            ui.feature_editor.selected_icon(),
            Some(BindingIcon::Multi),
            "the closed Action button follows the selected icon"
        );
        // The key and the device picture draw it.
        editor.artwork.refresh(true);
        let snapshot = editor
            .hardware
            .try_iter()
            .filter_map(|command| match command {
                ArtworkCommand::Replace(commands) => Some(commands),
                _ => None,
            })
            .last()
            .expect("a device snapshot");
        assert!(snapshot.iter().any(|command| matches!(
            command,
            ArtworkCommand::ComposeIcon {
                target: ArtworkTarget::Keypad(2),
                icon: BindingIcon::Multi,
                ..
            }
        )));
    });
}

#[test]
fn a_step_key_name_error_names_the_step() {
    run_gtk_test(|| {
        let Some(editor) = editor("multi-key-error", |_| {}) else {
            return;
        };
        let ui = editor.ui();
        // A legacy key name the parser no longer knows, loaded as it was stored.
        ui.populate_action(&multi(vec![
            step(Action::Command("x".into())),
            step(Action::KeyPress {
                key: "XF86Unsupported".into(),
            }),
        ]));
        // Any edit of the list reads it whole: moving the step and back names it where it is.
        editor.list().rows()[0].down.emit_clicked();
        editor.list().rows()[1].up.emit_clicked();
        editor.save();
        assert!(
            editor
                .line()
                .starts_with("Not saved yet: Step 2: Unsupported physical key"),
            "{}",
            editor.line()
        );
        assert_eq!(
            editor
                .layers
                .borrow()
                .binding("Base", &Trigger::KeyPress(1)),
            None
        );
        // The dialog names the step it is adding.
        add_text_step(&editor, 3, "XF86Unsupported");
        let dialog = editor.dialog();
        assert!(editor.open_popover().is_some());
        let error = editor.step_error().expect("an error");
        assert!(
            error.starts_with("Step 3: Unsupported physical key"),
            "{error}"
        );
        assert_eq!(editor.list().rows().len(), 2);
        dialog.cancel.emit_clicked();
    });
}

#[test]
fn single_action_editor_flows_still_save_as_before() {
    run_gtk_test(|| {
        let Some(editor) = editor("multi-preserve", |_| {}) else {
            return;
        };
        let ui = editor.ui();
        // A shortcut from the catalog, typed with a modifier.
        catalog_row(&editor.widgets, "Shortcut").emit_clicked();
        assert_eq!(ui.action_kind(), ActionKind::Shortcut);
        assert!(ui.text_row.is_mapped() && ui.modifier_row.is_mapped());
        ui.text_entry.set_text("d");
        ui.ctrl_mod.set_active(true);
        assert_eq!(ui.shortcut_preview.text(), "Presses Ctrl + D");
        editor.save();
        assert_eq!(
            editor.reloaded(&Trigger::KeyPress(1)),
            Some(Action::Shortcut {
                modifiers: vec!["CTRL".into()],
                key: "D".into()
            })
        );
        // A More actions desktop action on another key.
        editor.select_key(2);
        catalog_row(&editor.widgets, "Open website").emit_clicked();
        assert!(
            !editor.list().root().is_mapped(),
            "no step list for a single action"
        );
        entry_with_placeholder(ui.feature_editor.root.upcast_ref(), "https://example.com")
            .set_text("https://example.org/docs");
        editor.save();
        assert_eq!(
            editor.reloaded(&Trigger::KeyPress(2)),
            Some(Action::Feature(FeatureAction::Desktop(
                DesktopAction::Website {
                    url: "https://example.org/docs".into()
                }
            )))
        );
        // An application with arguments on a key.
        editor.select_key(3);
        catalog_row(&editor.widgets, "Open application").emit_clicked();
        assert!(ui.application_row.is_mapped() && ui.args_row.is_mapped());
        ui.application_entry.set_text("/usr/bin/env");
        ui.args_view.buffer().set_text("FOO=1\n\\empty");
        editor.save();
        assert_eq!(
            editor.reloaded(&Trigger::KeyPress(3)),
            Some(Action::Launch {
                executable: "/usr/bin/env".into(),
                args: vec!["FOO=1".into(), String::new()],
            })
        );
        // A dial keeps its Action selector and the command field's own label.
        ui.select_control(ControlKind::Encoder, Some(1), true)
            .unwrap();
        ui.event_picker.set_selected(1);
        ui.action_picker.set_selected(1);
        let label = ui.text_row.first_child().and_downcast::<Label>().unwrap();
        assert_eq!(label.text(), "Shell command");
        assert_eq!(
            ui.text_entry.placeholder_text().as_deref(),
            Some("Shell command run with /bin/sh -c")
        );
        ui.text_entry.set_text("ls");
        editor.save();
        assert_eq!(
            editor.reloaded(&Trigger::EncoderClockwise(1)),
            Some(Action::Command("ls".into()))
        );
        // A destination page from the Go to profile or page selector.
        ui.action_picker.set_selected(0);
        assert!(ui.layer_target_row.is_mapped() && !ui.text_row.is_mapped());
        select_string(&ui.layer_target_model, &ui.layer_target_picker, "Studio");
        editor.save();
        assert_eq!(
            editor.reloaded(&Trigger::EncoderClockwise(1)),
            Some(Action::SwitchLayer("Studio".into()))
        );
    });
}

/// The popover does not block the window as the dialog did: selecting another control, even one
/// with the same steps, closes it and changes nothing.
#[test]
fn selecting_another_control_closes_the_step_popover_without_a_change() {
    run_gtk_test(|| {
        let steps = multi(vec![step(Action::Command("a".into())), wait(100)]);
        let stored = steps.clone();
        let Some(editor) = editor("multi-selection", move |store| {
            store
                .bind("Base", Trigger::KeyPress(2), stored.clone())
                .unwrap();
            store.bind("Base", Trigger::KeyPress(3), stored).unwrap();
        }) else {
            return;
        };
        editor.select_key(2);
        editor.list().rows()[1].edit.emit_clicked();
        editor.dialog().wait_value.set_text("5");
        assert!(editor.open_popover().is_some());
        let third = key_button(&editor.widgets.key_labels[2]);
        third.grab_focus();
        third.emit_clicked();
        assert!(
            editor.open_popover().is_none(),
            "it closes with its control"
        );
        assert_eq!(
            editor.focus().as_ref(),
            Some(third.upcast_ref()),
            "the key clicked keeps the focus"
        );
        // A late Add or Save from the closed popover does nothing.
        editor.dialog().primary.emit_clicked();
        assert_eq!(editor.summaries(), ["Run a", "Wait 100 ms"]);
        assert!(!editor.ui().is_dirty());
        assert!(editor.commands().is_empty());
        for key in [2, 3] {
            assert_eq!(
                editor
                    .layers
                    .borrow()
                    .binding("Base", &Trigger::KeyPress(key)),
                Some(steps.clone())
            );
        }
    });
}

#[test]
fn the_step_popover_fits_the_smallest_window_and_hosts_the_key_reference() {
    run_gtk_test(|| {
        let Some(editor) = editor_sized("multi-small", (935, 480), |_| {}) else {
            return;
        };
        catalog_row(&editor.widgets, "Multi action").emit_clicked();
        for _ in 0..10 {
            wait_for_frame(&editor.window);
        }
        assert!(editor.window.height() <= 500, "{}", editor.window.height());
        let add = editor.list().add_step.clone();
        add.grab_focus();
        add.emit_clicked();
        let popover = editor.popover();
        let dialog = editor.dialog();
        // The longest basic form.
        dialog.form.picker.set_selected(2);
        wait_for_frame(&popover);
        wait_for_frame(&popover);
        let content = popover.child().expect("content");
        assert_eq!(content.width() + 2, 340, "the popover keeps its width");
        assert!(
            content.height() <= editor.window.height() - 16,
            "{} tall in {}",
            content.height(),
            editor.window.height()
        );
        assert!(dialog.primary.is_mapped(), "its actions stay in view");
        let focus = editor.focus().expect("focus");
        assert!(focus.is_ancestor(&popover), "the focus is in the popover");

        // The key reference opens from the form, and closing it leaves the step there.
        dialog.form.picker.set_selected(3);
        assert!(dialog
            .form
            .guidance
            .emit_by_name::<bool>("activate-link", &[&"shortcut-reference"]));
        let reference = open_reference(popover.upcast_ref()).expect("the reference");
        reference.popdown();
        assert!(editor.open_popover().is_some());

        dialog.cancel.grab_focus();
        dialog.cancel.emit_clicked();
        assert!(editor.open_popover().is_none());
        assert_eq!(editor.focus().as_ref(), Some(add.upcast_ref()));
        assert!(editor.commands().is_empty());
    });
}

#[test]
fn add_step_again_keeps_the_open_form_and_focuses_it() {
    run_gtk_test(|| {
        let Some(editor) = editor("multi-add-again", |_| {}) else {
            return;
        };
        catalog_row(&editor.widgets, "Multi action").emit_clicked();
        let add = editor.list().add_step.clone();
        add.emit_clicked();
        let dialog = editor.dialog();
        dialog.form.picker.set_selected(1);
        dialog.form.core.text_entry.set_text("echo typed");
        // A real click focuses the button before it is taken.
        add.grab_focus();
        add.emit_clicked();
        let popover = editor.popover();
        assert_eq!(dialog.form.picker.selected(), 1);
        assert_eq!(dialog.form.core.text_entry.text(), "echo typed");
        assert!(
            editor
                .focus()
                .is_some_and(|focus| focus.is_ancestor(&popover)),
            "the form takes the focus"
        );
        assert!(editor.summaries().is_empty());

        // Cancel drops what was typed: the next Add step starts afresh.
        dialog.cancel.emit_clicked();
        add.emit_clicked();
        assert_eq!(dialog.form.picker.selected(), 3);
        assert_eq!(dialog.form.core.text_entry.text(), "");

        // Opening, typing in and cancelling a step form write nothing.
        dialog.cancel.emit_clicked();
        let key = Trigger::KeyPress(1);
        assert!(editor.commands().is_empty());
        assert_eq!(editor.stored(&key), None);

        // Each step is saved once, as it is added.
        add_text_step(&editor, 1, "one");
        add_text_step(&editor, 1, "two");
        let one = step(Action::Command("one".into()));
        let added = Some(multi(vec![
            one.clone(),
            step(Action::Command("two".into())),
        ]));
        assert_eq!(editor.saves(&key), [Some(multi(vec![one])), added.clone()]);
        assert_eq!(editor.stored(&key), added);

        // Opening the step being edited again keeps the change too; another step replaces it.
        let open = |index: usize| step_button(&editor.list().rows()[index], "multi-step-open");
        open(0).emit_clicked();
        dialog.form.core.text_entry.set_text("changed");
        open(0).emit_clicked();
        assert_eq!(dialog.form.core.text_entry.text(), "changed");
        open(1).emit_clicked();
        assert_eq!(dialog.form.core.text_entry.text(), "two");
        assert_eq!(editor.summaries(), ["Run one", "Run two"]);
        assert!(editor.commands().is_empty(), "no Save was pressed");
        assert_eq!(editor.stored(&key), added);
    });
}

/// The row menus stay usable while a step form that does not autohide is open: what it saves
/// must still be the step it was opened for.
#[test]
fn an_open_edit_follows_its_step_when_the_list_changes() {
    run_gtk_test(|| {
        let steps = multi(vec![
            step(Action::Command("a".into())),
            wait(100),
            step(Action::Command("c".into())),
        ]);
        let Some(editor) = editor("multi-follow", move |store| {
            store.bind("Base", Trigger::KeyPress(2), steps).unwrap();
        }) else {
            return;
        };
        editor.select_key(2);
        let key = Trigger::KeyPress(2);
        let command = |name: &str| step(Action::Command(name.into()));
        editor.list().rows()[2].edit.emit_clicked();
        let dialog = editor.dialog();
        dialog.form.core.text_entry.set_text("changed");
        // Removing and moving steps save at once, without what the open form holds.
        editor.list().rows()[0].remove.emit_clicked();
        assert!(editor.open_popover().is_some());
        assert_eq!(
            dialog.subtitle.text(),
            "Changes step 2. Saving it here does not run it."
        );
        assert_eq!(
            editor.saves(&key),
            [Some(multi(vec![wait(100), command("c")]))]
        );
        editor.list().rows()[1].up.emit_clicked();
        assert_eq!(
            dialog.subtitle.text(),
            "Changes step 1. Saving it here does not run it."
        );
        assert_eq!(
            editor.saves(&key),
            [Some(multi(vec![command("c"), wait(100)]))]
        );
        dialog.primary.emit_clicked();
        assert_eq!(editor.summaries(), ["Run changed", "Wait 100 ms"]);
        let saved = Some(multi(vec![command("changed"), wait(100)]));
        assert_eq!(editor.saves(&key), std::slice::from_ref(&saved));
        assert_eq!(editor.stored(&key), saved);

        // Removing the step being edited closes its form, and a late Save changes nothing. A
        // list with no action left is unfinished: the previous binding stays.
        editor.list().rows()[0].edit.emit_clicked();
        editor.list().rows()[0].remove.emit_clicked();
        assert!(editor.open_popover().is_none());
        dialog.primary.emit_clicked();
        assert_eq!(editor.summaries(), ["Wait 100 ms"]);
        assert_eq!(
            editor.line(),
            "Not saved yet: A multi action needs at least one action step"
        );
        assert!(editor.commands().is_empty());
        assert_eq!(editor.stored(&key), saved);

        // A form that adds a step counts the steps that are left.
        editor.list().add_step.emit_clicked();
        editor.list().rows()[0].remove.emit_clicked();
        assert_eq!(
            dialog.subtitle.text(),
            "Step 1 starts after the step before it finishes. Adding it does not run it."
        );
        assert_eq!(
            editor.line(),
            "Not saved yet: A multi action needs 1 to 16 steps"
        );
        assert!(editor.commands().is_empty());
        assert_eq!(editor.stored(&key), saved);
    });
}

/// The Add step form with a command typed, open in an active window.
fn typed_step(editor: &Editor) -> gtk::Popover {
    wait_until("the window to be active", || editor.window.is_active());
    catalog_row(&editor.widgets, "Multi action").emit_clicked();
    editor.list().add_step.emit_clicked();
    let popover = editor.popover();
    wait_until("the step form", || popover.is_mapped());
    let dialog = editor.dialog();
    dialog.form.picker.set_selected(1);
    dialog.form.core.text_entry.set_text("echo typed");
    popover
}

/// Wait long enough for a popover that was going to come back with its window to have done so.
fn after_the_return(window: &ApplicationWindow) {
    wait_for_frame(window);
    wait_for_frame(window);
}

#[test]
fn a_step_form_dismissed_before_the_focus_leaves_comes_back_and_saves_nothing() {
    run_gtk_test(|| {
        let Some(editor) = editor("multi-dismissed", |_| {}) else {
            return;
        };
        let popover = typed_step(&editor);
        let key = Trigger::KeyPress(1);
        dismissed_before_the_focus_leaves(&popover, &editor.window);
        let other = take_focus(&editor.window);
        give_back(&editor.window, &other);
        wait_until("the step form to return", || popover.is_mapped());
        let dialog = editor.dialog();
        assert_eq!(dialog.title.text(), "Add step");
        assert_eq!(dialog.form.picker.selected(), 1);
        assert_eq!(dialog.form.core.text_entry.text(), "echo typed");
        // Coming back saves and runs nothing.
        assert!(editor.commands().is_empty());
        assert_eq!(editor.stored(&key), None);
        dialog.primary.emit_clicked();
        let added = Some(multi(vec![step(Action::Command("echo typed".into()))]));
        assert_eq!(editor.saves(&key), std::slice::from_ref(&added));
        assert_eq!(editor.stored(&key), added);
    });
}

#[test]
fn a_dismissed_step_form_stays_closed_once_its_step_or_control_is_gone() {
    run_gtk_test(|| {
        let steps = multi(vec![
            step(Action::Command("a".into())),
            step(Action::Command("b".into())),
        ]);
        let stored = steps.clone();
        let Some(editor) = editor("multi-dismissed-gone", move |store| {
            store.bind("Base", Trigger::KeyPress(2), stored).unwrap();
        }) else {
            return;
        };
        wait_until("the window to be active", || editor.window.is_active());
        editor.select_key(2);
        let key = Trigger::KeyPress(2);
        let left = Some(multi(vec![step(Action::Command("b".into()))]));
        // The edited step is removed.
        editor.list().rows()[0].edit.emit_clicked();
        let popover = editor.popover();
        wait_until("the step form", || popover.is_mapped());
        let dialog = editor.dialog();
        dialog.form.core.text_entry.set_text("changed");
        dismissed_before_the_focus_leaves(&popover, &editor.window);
        editor.list().rows()[0].remove.emit_clicked();
        assert_eq!(editor.saves(&key), std::slice::from_ref(&left));
        let other = take_focus(&editor.window);
        give_back(&editor.window, &other);
        after_the_return(&editor.window);
        assert!(editor.open_popover().is_none());
        dialog.primary.emit_clicked();
        // Another control is chosen.
        editor.list().rows()[0].edit.emit_clicked();
        let popover = editor.popover();
        wait_until("the step form", || popover.is_mapped());
        dialog.form.core.text_entry.set_text("changed");
        dismissed_before_the_focus_leaves(&popover, &editor.window);
        editor.select_key(1);
        let other = take_focus(&editor.window);
        give_back(&editor.window, &other);
        after_the_return(&editor.window);
        assert!(editor.open_popover().is_none());
        dialog.primary.emit_clicked();
        assert!(editor.commands().is_empty());
        assert_eq!(editor.stored(&key), left);
    });
}

#[test]
fn a_step_form_hidden_while_its_window_keeps_the_focus_is_closed_for_good() {
    run_gtk_test(|| {
        let Some(editor) = editor("multi-hidden", |_| {}) else {
            return;
        };
        let popover = typed_step(&editor);
        let dialog = editor.dialog();
        // Asked for again while it may still come back, it keeps what was typed.
        dismissed_before_the_focus_leaves(&popover, &editor.window);
        editor.list().add_step.emit_clicked();
        wait_until("the step form", || popover.is_mapped());
        assert_eq!(dialog.form.core.text_entry.text(), "echo typed");
        // The focus never leaves: it is closed, as a cancelled form is.
        dismissed_before_the_focus_leaves(&popover, &editor.window);
        wait_until("it to be closed for good", || {
            !dialog.popover.is_set_aside()
        });
        dialog.primary.emit_clicked();
        assert!(editor.commands().is_empty(), "a late Add does nothing");
        assert_eq!(editor.stored(&Trigger::KeyPress(1)), None);
        editor.list().add_step.emit_clicked();
        assert_eq!(dialog.form.picker.selected(), 3);
        assert_eq!(dialog.form.core.text_entry.text(), "");
    });
}

/// Opt-in captures for review: `STREAMDECK_MULTI_QA_DIR=<dir>` writes the editor with a
/// four-step multi action and the Edit step dialog. Unset, nothing is written.
#[test]
fn multi_action_editor_captures_when_explicitly_requested() {
    let Some(directory) = std::env::var_os("STREAMDECK_MULTI_QA_DIR") else {
        return;
    };
    let directory = std::path::PathBuf::from(directory);
    std::fs::create_dir_all(&directory).unwrap();
    run_gtk_test(move || {
        if !init_gtk_for_test() {
            return;
        }
        app_icon::register().unwrap();
        let Some(editor) = editor("multi-capture", |store| {
            store
                .bind(
                    "Base",
                    Trigger::KeyPress(1),
                    multi(vec![
                        step(Action::Shortcut {
                            modifiers: vec!["CTRL".into()],
                            key: "S".into(),
                        }),
                        wait(500),
                        step(Action::Command("notify-send Saved".into())),
                        step(Action::SwitchLayer("Studio".into())),
                    ]),
                )
                .unwrap();
        }) else {
            return;
        };
        editor.select_key(1);
        // The list is part of the step panel, whose own scroller brings it into view.
        let list = editor.list().root().clone();
        let mut panel = list.parent();
        let mut scroller = None;
        while let Some(widget) = panel.clone() {
            if widget.has_css_class("step-panel") {
                break;
            }
            scroller = scroller.or_else(|| widget.clone().downcast::<gtk::ScrolledWindow>().ok());
            panel = widget.parent();
        }
        let panel = panel.expect("the step panel");
        let scroller = scroller.expect("the panel's scroller");
        wait_for_frame(&editor.window);
        let content = scroller.child().expect("what scrolls");
        let bounds = list.compute_bounds(&content).unwrap();
        scroller.vadjustment().set_value(f64::from(bounds.y()));
        wait_for_frame(&editor.window);
        rendered_texture(&editor.window, &panel)
            .save_to_png(directory.join("multi-action-editor.png"))
            .unwrap();
        let save = |widget: &gtk::Widget, name: &str| {
            wait_for_frame(widget);
            wait_for_frame(widget);
            rendered_texture(&editor.window, widget)
                .save_to_png(directory.join(name))
                .unwrap();
        };
        let settings = gtk::Settings::default().unwrap();
        for (variant, dark) in [("dark", true), ("light", false)] {
            settings.set_gtk_theme_name(Some(if dark { "Adwaita-dark" } else { "Adwaita" }));
            settings.set_gtk_application_prefer_dark_theme(dark);
            let more = step_button(&editor.list().rows()[1], "multi-step-more");
            more.emit_clicked();
            let menu = descendants_of::<gtk::Popover>(more.upcast_ref()).remove(0);
            save(
                menu.upcast_ref(),
                &format!("multi-action-step-menu-{variant}.png"),
            );
            menu.popdown();
            editor.list().rows()[2].edit.emit_clicked();
            save(
                editor.popover().upcast_ref(),
                &format!("multi-action-step-popover-{variant}.png"),
            );
            editor.dialog().cancel.emit_clicked();
            editor.list().add_wait.emit_clicked();
            editor.dialog().wait_value.set_text("90000");
            editor.dialog().primary.emit_clicked();
            save(
                editor.popover().upcast_ref(),
                &format!("multi-action-wait-popover-{variant}.png"),
            );
            editor.dialog().cancel.emit_clicked();
        }
    });
}
