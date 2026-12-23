//! The step panel in the real window (odd/tasks/guided-workspace.md T6 and T7: S2, S4, S5, S6,
//! S7, S8). The window is built over scratch stores; layer writes and device pictures go to
//! channels, so no device, layer worker or user file is involved. Controls are chosen on the
//! deck, events on the segments under the large preview, actions in the inline picker, and text
//! and pictures in step 2, all as a person would.
use super::preview_model_tests::{descendants_of, model_fixture, ModelFixture};
use super::*;
use sdeck_plus::{
    button_text::{ButtonText, VerticalAlignment},
    desktop_actions::{DesktopAction, MediaCommand},
    device_model::{DeviceModel, CLASSIC, NEO, PLUS, PLUS_XL},
    features::FeatureAction,
    plugins::{PluginBinding, PluginRegistry, Settings},
    preview_layout::ControlRef,
};
use std::{os::unix::fs::PermissionsExt, path::PathBuf};

use feature_editor::choice::Choice;

// ---------------------------------------------------------------------------------------------
// Finding the panel's widgets, as a person would.

pub(super) fn root(f: &ModelFixture) -> gtk::Widget {
    f.widgets.root.clone().upcast()
}

pub(super) fn everything(within: &gtk::Widget) -> Vec<gtk::Widget> {
    descendants_of::<gtk::Widget>(within)
}

pub(super) fn with_class(within: &gtk::Widget, class: &str) -> Vec<gtk::Widget> {
    everything(within)
        .into_iter()
        .filter(|widget| widget.has_css_class(class))
        .collect()
}

pub(super) fn one(f: &ModelFixture, class: &str) -> gtk::Widget {
    let found = with_class(&root(f), class);
    assert_eq!(found.len(), 1, "one .{class}");
    found[0].clone()
}

pub(super) fn labels(within: &gtk::Widget) -> Vec<Label> {
    everything(within)
        .into_iter()
        .filter_map(|widget| widget.downcast::<Label>().ok())
        .collect()
}

pub(super) fn label_texts(within: &gtk::Widget) -> Vec<String> {
    labels(within)
        .iter()
        .map(|label| label.text().to_string())
        .collect()
}

/// Run the main loop until `done`, bounded.
pub(super) fn run_until(what: &str, done: impl Fn() -> bool) {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let context = glib::MainContext::default();
    // Only wakes the loop up: below idle priority, so a `done` slower than the interval cannot
    // keep the window's own idle work from ever running.
    let pulse = glib::timeout_add_local_full(Duration::from_millis(5), glib::Priority::LOW, || {
        glib::ControlFlow::Continue
    });
    while !done() {
        assert!(std::time::Instant::now() < deadline, "timed out: {what}");
        context.iteration(true);
    }
    pulse.remove();
}

pub(super) fn click_control(f: &ModelFixture, control: ControlRef) {
    f.widgets
        .preview
        .control(control)
        .unwrap_or_else(|| panic!("{control:?} is on the deck"))
        .downcast::<Button>()
        .unwrap()
        .emit_clicked();
}

pub(super) fn segments(f: &ModelFixture) -> Vec<(String, gtk::ToggleButton)> {
    with_class(&root(f), "event-segment")
        .into_iter()
        .filter_map(|widget| widget.downcast::<gtk::ToggleButton>().ok())
        .map(|button| (label_texts(button.upcast_ref()).join(" "), button.clone()))
        .collect()
}

pub(super) fn choose_segment(f: &ModelFixture, caption: &str) {
    let found = segments(f);
    let (_, button) = found
        .iter()
        .find(|(text, _)| text == caption)
        .unwrap_or_else(|| panic!("no event {caption}: {:?}", captions(&found)));
    button.set_active(true);
}

pub(super) fn captions(found: &[(String, gtk::ToggleButton)]) -> Vec<String> {
    found.iter().map(|(text, _)| text.clone()).collect()
}

/// The step headers shown, by title, with whether each is open.
pub(super) fn steps(f: &ModelFixture) -> Vec<(String, bool)> {
    with_class(&root(f), "step")
        .into_iter()
        .filter(|step| step.get_visible())
        .map(|step| {
            let title = with_class(&step, "step-title")[0]
                .clone()
                .downcast::<Label>()
                .unwrap()
                .text()
                .to_string();
            (title, step.has_css_class("step-open"))
        })
        .collect()
}

pub(super) fn step_names(f: &ModelFixture) -> Vec<String> {
    steps(f).into_iter().map(|(title, _)| title).collect()
}

pub(super) fn open_step(f: &ModelFixture, title: &str) {
    if steps(f).iter().any(|(name, open)| name == title && *open) {
        return;
    }
    let header = with_class(&root(f), "step-header")
        .into_iter()
        .find(|header| label_texts(header).iter().any(|text| text == title))
        .unwrap_or_else(|| panic!("no step {title}"));
    header.downcast::<Button>().unwrap().emit_clicked();
}

pub(super) fn picker(f: &ModelFixture) -> gtk::Widget {
    one(f, "action-picker")
}

/// The picker's choosable rows: (name, row).
pub(super) fn rows(f: &ModelFixture) -> Vec<(String, gtk::ListBoxRow)> {
    with_class(&picker(f), "picker-row")
        .into_iter()
        .filter_map(|widget| widget.downcast::<gtk::ListBoxRow>().ok())
        .map(|row| {
            let name = with_class(row.upcast_ref(), "picker-name")[0]
                .clone()
                .downcast::<Label>()
                .unwrap()
                .text()
                .to_string();
            (name, row)
        })
        .collect()
}

pub(super) fn row(f: &ModelFixture, name: &str) -> gtk::ListBoxRow {
    rows(f)
        .into_iter()
        .find(|(label, _)| label == name)
        .unwrap_or_else(|| panic!("no picker row {name}"))
        .1
}

/// The names listed under the picker's `title` heading.
pub(super) fn section(f: &ModelFixture, title: &str) -> Vec<String> {
    let list = with_class(&picker(f), "picker-list")[0]
        .clone()
        .downcast::<gtk::ListBox>()
        .unwrap();
    let mut under = false;
    let mut names = Vec::new();
    let mut child = list.first_child();
    while let Some(row) = child {
        child = row.next_sibling();
        if row.has_css_class("picker-heading-row") {
            under = label_texts(&row).iter().any(|text| text == title);
        } else if under && row.has_css_class("picker-row") {
            names.push(label_texts(&with_class(&row, "picker-name")[0]).join(""));
        }
    }
    names
}

/// Choose an action in the picker, as activating its row does.
pub(super) fn choose(f: &ModelFixture, name: &str) {
    let row = row(f, name);
    let list = row.parent().and_downcast::<gtk::ListBox>().unwrap();
    list.emit_by_name::<()>("row-activated", &[&row]);
}

/// The picker's headings, in order.
pub(super) fn headings(f: &ModelFixture) -> Vec<String> {
    with_class(&picker(f), "picker-group")
        .into_iter()
        .filter_map(|widget| widget.downcast::<Label>().ok())
        .map(|label| label.text().to_string())
        .collect()
}

pub(super) fn card_name(f: &ModelFixture) -> Option<String> {
    let card = one(f, "action-card");
    card.is_mapped().then(|| {
        with_class(&card, "action-card-name")[0]
            .clone()
            .downcast::<Label>()
            .unwrap()
            .text()
            .to_string()
    })
}

pub(super) fn footer(f: &ModelFixture, caption: &str) -> Button {
    everything(&root(f))
        .into_iter()
        .filter_map(|widget| widget.downcast::<Button>().ok())
        .find(|button| button_caption(button).as_deref() == Some(caption))
        .unwrap_or_else(|| panic!("no {caption} button"))
}

pub(super) fn text_view(f: &ModelFixture) -> gtk::TextView {
    one(f, "text-options-input")
        .downcast::<gtk::TextView>()
        .unwrap()
}

pub(super) fn typed(view: &gtk::TextView) -> String {
    let buffer = view.buffer();
    buffer
        .text(&buffer.start_iter(), &buffer.end_iter(), true)
        .to_string()
}

pub(super) fn stored_text(f: &ModelFixture, page: &str, key: u8) -> Option<ButtonText> {
    f.artwork
        .store
        .borrow()
        .as_ref()
        .unwrap()
        .button_text_in_layer(page, ArtworkTarget::Keypad(key))
        .cloned()
}

pub(super) fn text_of(f: &ModelFixture, key: u8) -> String {
    stored_text(f, "Base", key)
        .map(|text| text.text)
        .unwrap_or_default()
}

pub(super) fn status(f: &ModelFixture) -> String {
    f.widgets.binding_ui.autosave.status().text().to_string()
}

pub(super) fn history(f: &ModelFixture) -> usize {
    f.widgets.binding_ui.autosave.history_len()
}

pub(super) fn key_picture(f: &ModelFixture, key: u8) -> Picture {
    f.artwork
        .pictures
        .borrow()
        .iter()
        .find(|(target, _)| *target == ArtworkTarget::Keypad(key))
        .unwrap()
        .1
        .clone()
}

pub(super) fn pixels(picture: &Picture) -> Vec<u8> {
    let texture = picture
        .paintable()
        .unwrap()
        .downcast::<gtk::gdk::Texture>()
        .unwrap();
    let mut pixels = vec![0; texture.width() as usize * texture.height() as usize * 4];
    texture.download(&mut pixels, texture.width() as usize * 4);
    pixels
}

pub(super) fn save(commands: &ModelFixture) {
    while commands.requests.as_ref().unwrap().try_recv().is_ok() {}
}

pub(super) fn binding(f: &ModelFixture, layer: &str, trigger: &Trigger) -> Option<Action> {
    let store = f.layers.borrow();
    store
        .binding(layer, trigger)
        .map(|action| sdeck_plus::asset_links::unlink_action(store.root(), &action))
}

pub(super) fn picture_file(tag: &str, color: u32) -> PathBuf {
    let path = std::env::temp_dir().join(format!("step-panel-{tag}-{}.png", std::process::id()));
    let image =
        gtk::gdk_pixbuf::Pixbuf::new(gtk::gdk_pixbuf::Colorspace::Rgb, false, 8, 16, 16).unwrap();
    image.fill(color);
    image.savev(&path, "png", &[]).unwrap();
    path
}

// ---------------------------------------------------------------------------------------------
// Behaviour.

#[test]
fn the_window_shows_the_step_panel_instead_of_the_library_and_the_inspector() {
    run_gtk_test(|| {
        let Some(f) = model_fixture("step-panel-present", &PLUS, |_, _| {}) else {
            return;
        };
        let panel = one(&f, "step-panel");
        let canvas = one(&f, "studio-canvas");
        let panel_bounds = panel.compute_bounds(&root(&f)).unwrap();
        let canvas_bounds = canvas.compute_bounds(&root(&f)).unwrap();
        assert!(panel_bounds.x() >= canvas_bounds.x() + canvas_bounds.width() - 1.0);
        for class in ["action-catalog", "settings-sidebar", "editor-card"] {
            assert!(with_class(&root(&f), class).is_empty(), ".{class} is gone");
        }
        for heading in ["Action library", "Inspector"] {
            assert!(
                !label_texts(&root(&f)).iter().any(|text| text == heading),
                "{heading} is gone"
            );
        }
        assert_eq!(
            step_names(&f),
            ["What it does", "How it looks", "When it runs"]
        );
        assert_eq!(captions(&segments(&f)), ["Press", "Hold 2 seconds"]);
        for caption in ["Remove", "Undo", "Test action"] {
            assert!(footer(&f, caption).is_mapped(), "{caption}");
        }
        // The key is empty: step 1 is open on the picker.
        assert!(picker(&f).is_mapped());
        assert_eq!(card_name(&f), None);
    });
}

#[test]
fn each_control_shows_only_the_steps_and_events_it_has() {
    run_gtk_test(|| {
        let cases: [(&'static DeviceModel, ControlRef, &[&str], &[&str]); 7] = [
            (
                &PLUS,
                ControlRef::Dial(1),
                &["What it does", "How it looks", "When it runs"],
                &["Press", "Turn right", "Turn left"],
            ),
            (
                &PLUS,
                ControlRef::Zone(2),
                &["What it does", "How it looks", "When it runs"],
                &["Tap", "Hold"],
            ),
            (
                &PLUS,
                ControlRef::Strip,
                &["What it does", "How it looks", "When it runs"],
                &[
                    "Tap",
                    "Hold",
                    "Flick",
                    "Swipe left",
                    "Swipe right",
                    "Swipe up",
                    "Swipe down",
                ],
            ),
            (&NEO, ControlRef::Window, &["How it looks"], &[]),
            (
                &NEO,
                ControlRef::TouchButton(1),
                &["What it does", "When it runs"],
                &[],
            ),
            (&CLASSIC, ControlRef::Background, &["How it looks"], &[]),
            (
                &CLASSIC,
                ControlRef::Key(3),
                &["What it does", "How it looks", "When it runs"],
                &["Press", "Hold 2 seconds"],
            ),
        ];
        for (model, control, expected_steps, expected_events) in cases {
            let Some(f) = model_fixture("step-panel-steps", model, |_, _| {}) else {
                return;
            };
            click_control(&f, control);
            assert_eq!(step_names(&f), expected_steps, "{} {control:?}", model.id);
            let shown: Vec<_> = segments(&f)
                .into_iter()
                .filter(|(_, button)| button.get_visible())
                .map(|(text, _)| text)
                .collect();
            // With one event there is nothing to choose.
            if expected_events.is_empty() {
                assert!(
                    !segments(&f).iter().any(|(_, button)| button.is_mapped()),
                    "{control:?}"
                );
            } else {
                assert_eq!(shown, expected_events, "{control:?}");
            }
            assert!(
                steps(&f).iter().any(|(_, open)| *open),
                "a step is open for {control:?}"
            );
        }
    });
}

#[test]
fn choosing_an_action_shows_its_card_and_form_and_change_brings_the_picker_back() {
    run_gtk_test(|| {
        let Some(f) = model_fixture("step-panel-card", &PLUS, |_, _| {}) else {
            return;
        };
        save(&f);
        choose(&f, "Run command");
        let ui = &f.widgets.binding_ui;
        assert_eq!(card_name(&f).as_deref(), Some("Run command"));
        assert!(!picker(&f).is_mapped(), "the card replaces the picker");
        assert!(ui.text_row.is_mapped(), "with the action's form");
        assert!(status(&f).starts_with("Not saved yet: "), "{}", status(&f));
        assert_eq!(binding(&f, "Base", &Trigger::KeyPress(1)), None);
        ui.text_entry.set_text("make");
        commit_edits(ui);
        assert_eq!(
            binding(&f, "Base", &Trigger::KeyPress(1)),
            Some(Action::Command("make".into()))
        );
        one(&f, "action-card-change")
            .downcast::<Button>()
            .unwrap()
            .emit_clicked();
        assert!(picker(&f).is_mapped());
        assert!(!ui.text_row.is_mapped(), "the form waits for the choice");
        choose(&f, "Play / pause");
        assert_eq!(card_name(&f).as_deref(), Some("Play / pause"));
        assert_eq!(
            binding(&f, "Base", &Trigger::KeyPress(1)),
            Some(Action::Feature(FeatureAction::Desktop(
                sdeck_plus::desktop_actions::DesktopAction::Media(
                    sdeck_plus::desktop_actions::MediaCommand::PlayPause
                )
            )))
        );
        // Saving never runs an action.
        assert!(!f
            .requests
            .as_ref()
            .unwrap()
            .try_iter()
            .any(|command| matches!(command, LayerCommand::Execute { .. })));
    });
}

#[test]
fn disabled_entries_say_why_and_cannot_be_chosen() {
    run_gtk_test(|| {
        let Some(f) = model_fixture("step-panel-disabled", &PLUS, |_, _| {}) else {
            return;
        };
        click_control(&f, ControlRef::Dial(2));
        let multi = row(&f, "Multi action");
        assert!(multi.has_css_class("picker-disabled"));
        assert!(label_texts(multi.upcast_ref())
            .iter()
            .any(|text| text == "Multi action runs only from a key press or a key hold."));
        choose(&f, "Multi action");
        assert_eq!(card_name(&f), None);
        assert_eq!(binding(&f, "Base", &Trigger::EncoderPress(2)), None);
        // A key takes it, and dial presets are offered on a dial only.
        assert!(rows(&f).iter().any(|(name, _)| name == "Volume"));
        assert_eq!(
            headings(&f).first().map(String::as_str),
            Some("DIAL PRESETS")
        );
        click_control(&f, ControlRef::Key(2));
        assert!(!row(&f, "Multi action").has_css_class("picker-disabled"));
        assert!(!rows(&f).iter().any(|(name, _)| name == "Volume"));
    });
}

#[test]
fn the_picker_suggests_actions_for_the_control_and_remembers_recent_ones() {
    run_gtk_test(|| {
        let Some(f) = model_fixture("step-panel-recent", &PLUS, |_, _| {}) else {
            return;
        };
        assert_eq!(headings(&f).first().map(String::as_str), Some("SUGGESTED"));
        assert!(section(&f, "SUGGESTED").contains(&"Shortcut".to_owned()));
        assert!(!headings(&f).iter().any(|title| title == "RECENT"));
        choose(&f, "Set brightness");
        choose(&f, "Wake device");
        click_control(&f, ControlRef::Key(2));
        assert_eq!(section(&f, "RECENT"), ["Wake device", "Set brightness"]);
    });
}

#[test]
fn dragging_a_row_onto_a_key_assigns_it_and_a_dial_asks_which_event() {
    run_gtk_test(|| {
        let Some(f) = model_fixture("step-panel-drag", &PLUS, |_, _| {}) else {
            return;
        };
        save(&f);
        let value = drag_value(&row(&f, "Play / pause"));
        assert!(drop_on(&f, ControlRef::Key(4), &value));
        let play = Action::Feature(FeatureAction::Desktop(
            sdeck_plus::desktop_actions::DesktopAction::Media(
                sdeck_plus::desktop_actions::MediaCommand::PlayPause,
            ),
        ));
        assert_eq!(
            binding(&f, "Base", &Trigger::KeyPress(4)),
            Some(play.clone())
        );
        assert_eq!(f.widgets.binding_ui.control_number(), Some(4));
        assert_eq!(card_name(&f).as_deref(), Some("Play / pause"));
        // A dial has three events: the drop asks which one.
        let value = drag_value(&row(&f, "Mute"));
        assert!(drop_on(&f, ControlRef::Dial(3), &value));
        assert_eq!(binding(&f, "Base", &Trigger::EncoderClockwise(3)), None);
        let dial = f.widgets.preview.control(ControlRef::Dial(3)).unwrap();
        everything(&dial)
            .into_iter()
            .filter_map(|widget| widget.downcast::<Button>().ok())
            .find(|button| button.label().as_deref() == Some("Turn clockwise"))
            .expect("event choice")
            .emit_clicked();
        assert!(matches!(
            binding(&f, "Base", &Trigger::EncoderClockwise(3)),
            Some(Action::Feature(FeatureAction::Desktop(_)))
        ));
    });
}

/// What dragging `row` carries.
pub(super) fn drag_value(row: &gtk::ListBoxRow) -> glib::Value {
    let controllers = row.observe_controllers();
    let source = (0..controllers.n_items())
        .find_map(|index| controllers.item(index)?.downcast::<gtk::DragSource>().ok())
        .expect("the row drags");
    let provider = source
        .emit_by_name::<Option<gtk::gdk::ContentProvider>>("prepare", &[&0.0f64, &0.0f64])
        .expect("a payload");
    provider.value(provider.formats().types()[0]).unwrap()
}

pub(super) fn drop_on(f: &ModelFixture, control: ControlRef, value: &glib::Value) -> bool {
    let widget = f.widgets.preview.control(control).unwrap();
    let controllers = widget.observe_controllers();
    let target = (0..controllers.n_items())
        .filter_map(|index| controllers.item(index)?.downcast::<gtk::DropTarget>().ok())
        .find(|target| {
            target
                .formats()
                .is_some_and(|formats| formats.contains_type(value.type_()))
        })
        .expect("drop target");
    target.emit_by_name::<bool>(
        "drop",
        &[&glib::BoxedValue(value.clone()), &0.0f64, &0.0f64],
    )
}

#[test]
fn exact_dial_ticks_are_a_read_only_note_in_step_three() {
    run_gtk_test(|| {
        let Some(f) = model_fixture("step-panel-exact", &PLUS, |store, _| {
            store
                .bind("Base", Trigger::Rotation(1, -2), Action::Emit("old".into()))
                .unwrap();
        }) else {
            return;
        };
        click_control(&f, ControlRef::Dial(1));
        open_step(&f, "When it runs");
        let note = one(&f, "step-exact-ticks").downcast::<Label>().unwrap();
        assert!(note.is_mapped());
        assert!(
            note.text().contains("Exact -2 ticks: Emit old"),
            "{}",
            note.text()
        );
        click_control(&f, ControlRef::Dial(2));
        assert!(!note.is_visible());
    });
}

#[test]
fn an_empty_page_reached_by_navigation_shows_the_guidance_until_a_control_is_chosen() {
    run_gtk_test(|| {
        let Some(f) = model_fixture("step-panel-idle", &PLUS, |store, _| {
            store.create("Studio").unwrap();
            store
                .bind("Base", Trigger::KeyPress(2), Action::Emit("kept".into()))
                .unwrap();
        }) else {
            return;
        };
        assert!(with_class(&root(&f), "idle-panel")
            .iter()
            .all(|idle| !idle.is_mapped()));
        f.widgets
            .feature_runtime
            .execute("test".into(), Action::SwitchLayer("Studio".into()));
        let idle = one(&f, "idle-panel");
        assert!(idle.is_mapped(), "the empty page guides");
        assert!(label_texts(&idle)
            .iter()
            .any(|text| text == "Select a control"));
        let key = f.widgets.preview.control(ControlRef::Key(1)).unwrap();
        assert!(
            !key.has_css_class("control-selected"),
            "nothing is selected"
        );
        // Undo and the status stay reachable; with nothing selected there is nothing to remove
        // or test.
        assert!(footer(&f, "Undo").is_mapped());
        assert!(!footer(&f, "Remove").is_sensitive());
        assert!(!footer(&f, "Test action").is_sensitive());
        click_control(&f, ControlRef::Key(1));
        assert!(footer(&f, "Remove").is_sensitive());
        assert!(footer(&f, "Test action").is_sensitive());
        assert!(!idle.is_mapped());
        assert!(key.has_css_class("control-selected"));
        assert!(picker(&f).is_mapped());
        // A page with something on it selects a control at once.
        f.widgets
            .feature_runtime
            .execute("test".into(), Action::SwitchLayer("Base".into()));
        assert!(!idle.is_mapped());
    });
}

#[test]
fn button_text_saves_after_a_pause_as_one_step_and_undo_takes_it_back() {
    run_gtk_test(|| {
        let Some(f) = model_fixture("step-panel-text", &PLUS, |_, _| {}) else {
            return;
        };
        let ui = &f.widgets.binding_ui;
        ui.autosave.set_pause(Duration::from_millis(20));
        open_step(&f, "How it looks");
        let view = text_view(&f);
        assert!(view.is_mapped());
        view.buffer().set_text("Pl");
        assert_eq!(text_of(&f, 1), "", "a keystroke saves nothing");
        assert_eq!(
            pixels(&key_picture(&f, 1)).len(),
            120 * 120 * 4,
            "the draft shows on the deck"
        );
        run_until("the pause saves", || text_of(&f, 1) == "Pl");
        view.buffer().set_text("Play");
        run_until("the pause saves again", || text_of(&f, 1) == "Play");
        assert_eq!(history(&f), 1, "one burst is one step");
        assert_eq!(status(&f), "Autosaved");
        assert_eq!(f.widgets.toast.action.label().as_deref(), Some("Undo"));
        footer(&f, "Undo").emit_clicked();
        assert_eq!(text_of(&f, 1), "");
        assert_eq!(typed(&view), "", "the form shows what is stored");
        assert_eq!(history(&f), 0);
    });
}

#[test]
fn choices_save_at_once_and_each_is_its_own_step() {
    run_gtk_test(|| {
        let Some(f) = model_fixture("step-panel-choices", &PLUS, |_, images| {
            images
                .set_button_text_in_layer(
                    "Base",
                    ArtworkTarget::Keypad(1),
                    ButtonText {
                        text: "Go".into(),
                        ..ButtonText::default()
                    },
                )
                .unwrap();
        }) else {
            return;
        };
        open_step(&f, "How it looks");
        let position = one(&f, "text-options-position");
        let top = everything(&position)
            .into_iter()
            .filter_map(|widget| widget.downcast::<gtk::ToggleButton>().ok())
            .next()
            .unwrap();
        top.set_active(true);
        assert_eq!(
            stored_text(&f, "Base", 1).unwrap().vertical_alignment,
            VerticalAlignment::Top
        );
        assert_eq!(history(&f), 1);
        one(&f, "text-options-larger")
            .downcast::<Button>()
            .unwrap()
            .emit_clicked();
        assert_eq!(history(&f), 2);
        footer(&f, "Undo").emit_clicked();
        footer(&f, "Undo").emit_clicked();
        assert_eq!(
            stored_text(&f, "Base", 1).unwrap(),
            ButtonText {
                text: "Go".into(),
                ..ButtonText::default()
            }
        );
    });
}

#[test]
fn text_picture_and_action_edits_share_one_history() {
    run_gtk_test(|| {
        let red = picture_file("shared-red", 0xff0000ff);
        let Some(f) = model_fixture("step-panel-shared", &PLUS, |_, images| {
            images
                .assign_in_layer("Base", ArtworkTarget::Keypad(1), &red)
                .unwrap();
        }) else {
            return;
        };
        let asset = f
            .artwork
            .store
            .borrow()
            .as_ref()
            .unwrap()
            .assigned_path_in_layer("Base", ArtworkTarget::Keypad(1))
            .unwrap();
        choose(&f, "Play / pause");
        open_step(&f, "How it looks");
        text_view(&f).buffer().set_text("Play");
        f.widgets.binding_ui.autosave.flush();
        footer(&f, "Clear image").emit_clicked();
        assert!(!asset.exists(), "the picture file goes");
        assert_eq!(history(&f), 3);
        // Newest first: the picture, the text, the action.
        footer(&f, "Undo").emit_clicked();
        assert!(asset.exists(), "the picture comes back under its name");
        footer(&f, "Undo").emit_clicked();
        assert_eq!(text_of(&f, 1), "");
        assert!(binding(&f, "Base", &Trigger::KeyPress(1)).is_some());
        footer(&f, "Undo").emit_clicked();
        assert_eq!(binding(&f, "Base", &Trigger::KeyPress(1)), None);
        let _ = std::fs::remove_file(red);
    });
}

#[test]
fn undo_refuses_to_overwrite_a_later_change_of_the_text() {
    run_gtk_test(|| {
        let Some(f) = model_fixture("step-panel-conflict", &PLUS, |_, _| {}) else {
            return;
        };
        open_step(&f, "How it looks");
        text_view(&f).buffer().set_text("Mine");
        f.widgets.binding_ui.autosave.flush();
        f.artwork
            .store
            .borrow_mut()
            .as_mut()
            .unwrap()
            .set_button_text_in_layer(
                "Base",
                ArtworkTarget::Keypad(1),
                ButtonText {
                    text: "Theirs".into(),
                    ..ButtonText::default()
                },
            )
            .unwrap();
        footer(&f, "Undo").emit_clicked();
        assert_eq!(text_of(&f, 1), "Theirs");
        assert_eq!(
            status(&f),
            "Cannot undo: this control was changed after that edit."
        );
        assert_eq!(history(&f), 0, "it can never be undone now");
    });
}

#[test]
fn a_pending_text_is_saved_to_its_key_before_anything_else_is_shown() {
    run_gtk_test(|| {
        let Some(f) = model_fixture("step-panel-pending", &PLUS, |store, _| {
            store.create("Studio").unwrap();
        }) else {
            return;
        };
        open_step(&f, "How it looks");
        text_view(&f).buffer().set_text("One");
        click_control(&f, ControlRef::Key(2));
        assert_eq!(text_of(&f, 1), "One");
        open_step(&f, "How it looks");
        assert_eq!(typed(&text_view(&f)), "");
        text_view(&f).buffer().set_text("Two");
        click_control(&f, ControlRef::Dial(1));
        assert_eq!(text_of(&f, 2), "Two");
        click_control(&f, ControlRef::Key(3));
        open_step(&f, "How it looks");
        text_view(&f).buffer().set_text("Three");
        f.widgets
            .feature_runtime
            .execute("test".into(), Action::SwitchLayer("Studio".into()));
        assert_eq!(text_of(&f, 3), "Three");
        assert_eq!(stored_text(&f, "Studio", 3), None);
        click_control(&f, ControlRef::Key(4));
        open_step(&f, "How it looks");
        text_view(&f).buffer().set_text("Four");
        let export = std::env::temp_dir().join(format!(
            "step-panel-export-{}.sdeck-plus.json",
            std::process::id()
        ));
        f.widgets.feature_runtime.export_configuration(export);
        assert_eq!(
            stored_text(&f, "Studio", 4).map(|t| t.text),
            Some("Four".into())
        );
        assert_eq!(history(&f), 4);
    });
}

#[test]
fn removing_the_page_drops_its_text_steps() {
    run_gtk_test(|| {
        let Some(f) = model_fixture("step-panel-removed-page", &PLUS, |_, _| {}) else {
            return;
        };
        open_step(&f, "How it looks");
        text_view(&f).buffer().set_text("Kept");
        f.widgets.binding_ui.autosave.flush();
        let runtime = f.widgets.feature_runtime.clone();
        super::tree_support::open_row(&runtime, "New page");
        super::tree_support::submit_name(&runtime, "Scratch");
        click_control(&f, ControlRef::Key(1));
        open_step(&f, "How it looks");
        text_view(&f).buffer().set_text("Gone");
        f.widgets.binding_ui.autosave.flush();
        assert_eq!(history(&f), 2);
        super::tree_support::run_shown(&runtime, "Delete page\u{2026}");
        super::tree_support::question(&runtime).response(gtk::ResponseType::Accept);
        assert_eq!(history(&f), 1);
        footer(&f, "Undo").emit_clicked();
        assert_eq!(text_of(&f, 1), "");
    });
}

#[test]
fn after_a_key_swap_the_steps_of_other_keys_still_undo() {
    run_gtk_test(|| {
        let Some(mut f) = model_fixture("step-panel-swap", &PLUS, |_, _| {}) else {
            return;
        };
        open_step(&f, "How it looks");
        text_view(&f).buffer().set_text("First");
        f.widgets.binding_ui.autosave.flush();
        click_control(&f, ControlRef::Key(5));
        open_step(&f, "How it looks");
        text_view(&f).buffer().set_text("Fifth");
        f.widgets.binding_ui.autosave.flush();
        let requests = f.requests.take().unwrap();
        while requests.try_recv().is_ok() {}
        assert!(f.widgets.feature_runtime.swap_keys("Base", 5, 6));
        let (worker, commands) = mpsc::channel();
        for command in requests.try_iter() {
            worker.send(command).unwrap();
        }
        worker.send(LayerCommand::Shutdown).unwrap();
        let (events, results) = mpsc::channel();
        feature_runtime::run_worker_at(
            commands,
            events,
            std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            Some(f.layers.borrow().root().to_owned()),
        );
        let Some(MonitorEvent::KeySwapResult {
            layer,
            first,
            second,
            result,
        }) = results
            .try_iter()
            .find(|event| matches!(event, MonitorEvent::KeySwapResult { .. }))
        else {
            panic!("the swap answers");
        };
        f.widgets
            .feature_runtime
            .complete_key_swap(&layer, first, second, result);
        assert_eq!(text_of(&f, 6), "Fifth");
        // Key 5's step cannot apply to the keys that traded places; key 1's still does.
        footer(&f, "Undo").emit_clicked();
        assert_eq!(text_of(&f, 6), "Fifth");
        footer(&f, "Undo").emit_clicked();
        assert_eq!(text_of(&f, 1), "");
    });
}

#[test]
fn the_keys_menu_opens_step_two_with_the_text_field_focused() {
    run_gtk_test(|| {
        let Some(f) = model_fixture("step-panel-menu", &PLUS, |_, _| {}) else {
            return;
        };
        let key = f.widgets.preview.control(ControlRef::Key(3)).unwrap();
        let controllers = key.observe_controllers();
        (0..controllers.n_items())
            .filter_map(|index| {
                controllers
                    .item(index)?
                    .downcast::<gtk::GestureClick>()
                    .ok()
            })
            .find(|gesture| gesture.button() == 3)
            .expect("right-click")
            .emit_by_name::<()>("pressed", &[&1i32, &4.0f64, &4.0f64]);
        assert_eq!(f.widgets.binding_ui.control_number(), Some(3));
        let entry = everything(&key)
            .into_iter()
            .filter_map(|widget| widget.downcast::<Button>().ok())
            .find(|button| button_caption(button).as_deref() == Some("Add text and image…"))
            .expect("context menu entry");
        entry.emit_clicked();
        let view = text_view(&f);
        run_until("the text field has the focus", || {
            view.is_mapped()
                && gtk::prelude::GtkWindowExt::focus(&f.window).as_ref() == Some(view.upcast_ref())
        });
        assert!(steps(&f).contains(&("How it looks".into(), true)));
    });
}

#[test]
fn a_touch_section_offers_its_picture_page_and_merge_controls_in_step_two() {
    run_gtk_test(|| {
        let Some(f) = model_fixture("step-panel-section", &PLUS, |store, images| {
            let organization = sdeck_plus::organization::Organization::in_memory(store);
            store
                .initialize_touchscreens(&organization, images)
                .unwrap();
        }) else {
            return;
        };
        click_control(&f, ControlRef::Zone(2));
        open_step(&f, "How it looks");
        let looks = with_class(&root(&f), "step").into_iter().nth(1).unwrap();
        let shown: Vec<String> = everything(&looks)
            .into_iter()
            .filter_map(|widget| widget.downcast::<Button>().ok())
            .filter(|button| button.is_mapped())
            .filter_map(|button| button_caption(&button).map(|text| text.to_string()))
            .collect();
        for expected in [
            "Image…",
            "Clear",
            "New touchscreen page",
            "Merge with next",
            "Split",
        ] {
            assert!(
                shown.iter().any(|text| text == expected),
                "{expected}: {shown:?}"
            );
        }
        assert!(f.widgets.binding_ui.info_toggle.is_mapped());
        click_control(&f, ControlRef::Dial(1));
        open_step(&f, "How it looks");
        assert!(label_texts(&root(&f))
            .iter()
            .any(|text| text.starts_with("Dials have no picture")));
    });
}

#[test]
fn the_strip_caption_selects_the_whole_strip_with_every_gesture() {
    run_gtk_test(|| {
        for model in [&PLUS, &PLUS_XL] {
            let Some(f) = model_fixture("step-panel-strip", model, |_, _| {}) else {
                return;
            };
            let caption = one(&f, "strip-caption");
            assert!(caption.is_focusable(), "reachable with the keyboard");
            let controllers = caption.observe_controllers();
            (0..controllers.n_items())
                .filter_map(|index| {
                    controllers
                        .item(index)?
                        .downcast::<gtk::GestureClick>()
                        .ok()
                })
                .next()
                .expect("a click")
                .emit_by_name::<()>("released", &[&1i32, &4.0f64, &4.0f64]);
            assert_eq!(f.widgets.binding_ui.control_kind(), ControlKind::Touch);
            assert_eq!(f.widgets.binding_ui.control_number(), Some(0));
            assert_eq!(
                label_texts(&one(&f, "step-caption-title")),
                ["Touch strip"],
                "{}",
                model.id
            );
            assert_eq!(
                captions(&segments(&f)),
                [
                    "Tap",
                    "Hold",
                    "Flick",
                    "Swipe left",
                    "Swipe right",
                    "Swipe up",
                    "Swipe down"
                ]
            );
        }
    });
}

#[test]
fn an_event_with_no_binding_offers_none_first_and_keys_do_not() {
    run_gtk_test(|| {
        let Some(f) = model_fixture("step-panel-none", &NEO, |_, _| {}) else {
            return;
        };
        assert!(!rows(&f).iter().any(|(name, _)| name == "None"), "a key");
        click_control(&f, ControlRef::TouchButton(1));
        assert_eq!(rows(&f)[0].0, "None");
        choose(&f, "None");
        assert_eq!(
            binding(&f, "Base", &Trigger::TouchButton(1)),
            Some(Action::None),
            "stored: it does nothing"
        );
        footer(&f, "Remove").emit_clicked();
        assert_eq!(binding(&f, "Base", &Trigger::TouchButton(1)), None);
        let Some(f) = model_fixture("step-panel-none-strip", &PLUS, |_, _| {}) else {
            return;
        };
        // A dial lists its presets first; None leads what is suggested for it.
        click_control(&f, ControlRef::Dial(1));
        assert_eq!(section(&f, "SUGGESTED"), ["None"]);
        click_control(&f, ControlRef::Strip);
        choose_segment(&f, "Swipe left");
        assert_eq!(rows(&f)[0].0, "None");
        choose(&f, "None");
        let left = Trigger::TouchSwipe(sdeck_plus::layers::SwipeDirection::Left);
        let owner = f
            .layers
            .borrow()
            .binding_layer("Base", &left)
            .unwrap()
            .name
            .clone();
        assert_eq!(binding(&f, &owner, &left), Some(Action::None));
    });
}

#[test]
fn remove_keeps_the_keys_text_and_picture() {
    run_gtk_test(|| {
        let red = picture_file("remove-red", 0xff0000ff);
        let Some(f) = model_fixture("step-panel-remove", &PLUS, |store, images| {
            store
                .bind("Base", Trigger::KeyPress(1), Action::Emit("x".into()))
                .unwrap();
            images
                .assign_in_layer("Base", ArtworkTarget::Keypad(1), &red)
                .unwrap();
            images
                .set_button_text_in_layer(
                    "Base",
                    ArtworkTarget::Keypad(1),
                    ButtonText {
                        text: "Kept".into(),
                        ..ButtonText::default()
                    },
                )
                .unwrap();
        }) else {
            return;
        };
        footer(&f, "Remove").emit_clicked();
        assert_eq!(binding(&f, "Base", &Trigger::KeyPress(1)), None);
        assert_eq!(text_of(&f, 1), "Kept");
        assert!(f
            .artwork
            .store
            .borrow()
            .as_ref()
            .unwrap()
            .assigned_path_in_layer("Base", ArtworkTarget::Keypad(1))
            .is_some());
        let _ = std::fs::remove_file(red);
    });
}

#[test]
fn live_information_covers_dials_keys_types_and_the_weather_location() {
    run_gtk_test(|| {
        let Some(f) = model_fixture("step-panel-information", &PLUS, |_, _| {}) else {
            return;
        };
        let ui = &f.widgets.binding_ui;
        click_control(&f, ControlRef::Dial(2));
        open_step(&f, "How it looks");
        assert!(ui.info_toggle.is_mapped());
        ui.info_toggle.set_active(true);
        assert!(ui.info_kind.is_mapped(), "the type list");
        commit_edits(ui);
        let owner = f
            .layers
            .borrow()
            .binding_layer("Base", &Trigger::EncoderPress(2))
            .unwrap()
            .name
            .clone();
        assert!(f
            .layers
            .borrow()
            .display_binding(&owner, &Trigger::EncoderPress(2))
            .is_some());
        click_control(&f, ControlRef::Key(2));
        open_step(&f, "How it looks");
        ui.info_toggle.set_active(true);
        assert!(ui.info_kind.is_mapped(), "keys choose the type too");
        ui.info_source.set_selected(
            sdeck_plus::info::InfoSource::ALL
                .iter()
                .position(|source| *source == sdeck_plus::info::InfoSource::Weather)
                .unwrap() as u32,
        );
        assert!(ui.info_location.is_mapped());
    });
}

#[test]
fn a_section_and_the_strip_clear_their_pictures_from_step_two() {
    run_gtk_test(|| {
        let red = picture_file("strip-red", 0xff0000ff);
        let Some(f) = model_fixture("step-panel-strip-clear", &PLUS, |_, images| {
            images
                .assign_in_layer("Base", ArtworkTarget::EncoderZone(2), &red)
                .unwrap();
        }) else {
            return;
        };
        click_control(&f, ControlRef::Zone(2));
        open_step(&f, "How it looks");
        footer(&f, "Clear").emit_clicked();
        let owner = f
            .layers
            .borrow()
            .artwork_owner("Base", ArtworkTarget::EncoderZone(2))
            .to_owned();
        assert!(f
            .artwork
            .store
            .borrow()
            .as_ref()
            .unwrap()
            .assigned_path_in_layer(&owner, ArtworkTarget::EncoderZone(2))
            .is_none());
        footer(&f, "Undo").emit_clicked();
        assert!(f
            .artwork
            .store
            .borrow()
            .as_ref()
            .unwrap()
            .assigned_path_in_layer(&owner, ArtworkTarget::EncoderZone(2))
            .is_some());
        let _ = std::fs::remove_file(red);
    });
}

// ---------------------------------------------------------------------------------------------
// Every action of the catalogue, for every event kind and model.

/// A temporary plugins folder with one enabled plugin whose action fits every control.
struct Plugins(PathBuf);

impl Plugins {
    fn new(tag: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("step-panel-plugins-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dir = root.join("demo");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("manifest.json"),
            r#"{"id":"demo","version":"1.0.0","protocol_version":1,"name":"Demo","executable":"run",
                "actions":[{"id":"ping","name":"Ping the desk",
                "controls":["key","dial_turn","dial_press","touch"],"settings":[]}]}"#,
        )
        .unwrap();
        std::fs::write(dir.join("run"), "#!/bin/sh\ntouch ran.marker\n").unwrap();
        std::fs::set_permissions(dir.join("run"), std::fs::Permissions::from_mode(0o755)).unwrap();
        PluginRegistry::open(&root)
            .set_enabled("demo", true)
            .unwrap();
        Self(root)
    }
}

impl Drop for Plugins {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// What the test chooses and what it expects stored.
#[derive(Clone)]
enum Entry_ {
    Basic(u32, &'static str),
    Feature(Choice),
    Plugin,
    Nothing,
}

impl Entry_ {
    fn label(&self) -> &'static str {
        match self {
            Self::Basic(_, label) => label,
            Self::Feature(choice) => choice.label(),
            Self::Plugin => "Ping the desk",
            Self::Nothing => "None",
        }
    }
}

/// The catalogue for a control: what the picker must offer it.
fn catalogue(control: ControlKind) -> Vec<Entry_> {
    let mut entries: Vec<Entry_> = [
        "Go to profile or page",
        "Run command",
        "Open application",
        "Shortcut",
        "Send named event",
    ]
    .into_iter()
    .enumerate()
    .map(|(index, label)| Entry_::Basic(index as u32, label))
    .collect();
    entries.extend(
        Choice::ALL
            .into_iter()
            .filter(|choice| {
                control == ControlKind::Touch
                    || !matches!(
                        choice,
                        Choice::NextTouchscreenPage | Choice::PreviousTouchscreenPage
                    )
            })
            .filter(|choice| control == ControlKind::Button || *choice != Choice::Multi)
            .map(Entry_::Feature),
    );
    entries.push(Entry_::Plugin);
    if !matches!(control, ControlKind::Button) {
        entries.push(Entry_::Nothing);
    }
    entries
}

/// A valid value of each More action, by its label.
fn examples() -> std::collections::HashMap<&'static str, FeatureAction> {
    let editor = feature_editor::FeatureEditor::new();
    editor.set_touchscreen(true);
    editor.set_key_trigger(true);
    let mut found = std::collections::HashMap::new();
    for action in feature_editor::examples().into_iter().chain([
        FeatureAction::Touchscreen(sdeck_plus::features::TouchscreenAction::NextPage),
        FeatureAction::Touchscreen(sdeck_plus::features::TouchscreenAction::PreviousPage),
        FeatureAction::Multi {
            steps: vec![sdeck_plus::features::MultiStep::Action(Action::Emit(
                "step".into(),
            ))],
        },
    ]) {
        editor.populate(&action);
        let label = editor.selected_label().expect("a choice");
        found.entry(label).or_insert(action);
    }
    found
}

/// Fill the form of the chosen entry as a person would, and return what must be stored.
fn edit(
    f: &ModelFixture,
    entry: &Entry_,
    examples: &std::collections::HashMap<&str, FeatureAction>,
) -> Action {
    let ui = &f.widgets.binding_ui;
    match entry {
        Entry_::Basic(0, _) => {
            ui.layer_target_picker.set_selected(1);
            Action::SwitchLayer("Studio".into())
        }
        Entry_::Basic(1, _) => {
            ui.text_entry.set_text("make all");
            Action::Command("make all".into())
        }
        Entry_::Basic(2, _) => {
            ui.application_entry.set_text("/usr/bin/true");
            Action::Launch {
                executable: "/usr/bin/true".into(),
                args: Vec::new(),
            }
        }
        Entry_::Basic(3, _) => {
            ui.text_entry.set_text("CTRL + D");
            Action::Shortcut {
                modifiers: vec!["CTRL".into()],
                key: "D".into(),
            }
        }
        Entry_::Basic(_, _) => {
            ui.text_entry.set_text("ping");
            Action::Emit("ping".into())
        }
        Entry_::Feature(choice) => {
            let action = examples[choice.label()].clone();
            ui.feature_editor.populate(&action);
            Action::Feature(action)
        }
        Entry_::Plugin => Action::Feature(FeatureAction::Plugin(PluginBinding::new(
            "demo",
            "ping",
            Settings::new(),
        ))),
        Entry_::Nothing => Action::None,
    }
}

/// The events of a control of `model`, as (deck control, segment caption, trigger).
fn events(model: &DeviceModel) -> Vec<(ControlRef, ControlKind, Option<&'static str>, Trigger)> {
    use sdeck_plus::layers::SwipeDirection as S;
    let mut events = vec![
        (
            ControlRef::Key(1),
            ControlKind::Button,
            Some("Press"),
            Trigger::KeyPress(1),
        ),
        (
            ControlRef::Key(1),
            ControlKind::Button,
            Some("Hold 2 seconds"),
            Trigger::KeyHold(1),
        ),
    ];
    if model.dials > 0 {
        for (caption, trigger) in [
            ("Press", Trigger::EncoderPress(1)),
            ("Turn right", Trigger::EncoderClockwise(1)),
            ("Turn left", Trigger::EncoderCounterClockwise(1)),
        ] {
            events.push((
                ControlRef::Dial(1),
                ControlKind::Encoder,
                Some(caption),
                trigger,
            ));
        }
    }
    if model.has_touch() {
        for (caption, trigger) in [
            ("Tap", Trigger::ZoneTap(2)),
            ("Hold", Trigger::ZonePress(2)),
        ] {
            events.push((
                ControlRef::Zone(2),
                ControlKind::Touch,
                Some(caption),
                trigger,
            ));
        }
        for (control, tap, press) in [(ControlRef::Strip, Trigger::TouchTap, Trigger::TouchPress)] {
            for (caption, trigger) in [
                ("Tap", tap.clone()),
                ("Hold", press.clone()),
                ("Flick", Trigger::TouchFlick),
                ("Swipe left", Trigger::TouchSwipe(S::Left)),
                ("Swipe right", Trigger::TouchSwipe(S::Right)),
                ("Swipe up", Trigger::TouchSwipe(S::Up)),
                ("Swipe down", Trigger::TouchSwipe(S::Down)),
            ] {
                events.push((control, ControlKind::Touch, Some(caption), trigger));
            }
        }
    }
    if model.touch_buttons > 0 {
        events.push((
            ControlRef::TouchButton(1),
            ControlKind::TouchButton,
            None,
            Trigger::TouchButton(1),
        ));
    }
    events
}

/// Printed before each step when `SDECK_TRACE_STEPS` is set, so a run that stops says where.
fn trace(step: &str) {
    if std::env::var_os("SDECK_TRACE_STEPS").is_some() {
        eprintln!("step: {step}");
    }
}

fn enumerate(model: &'static DeviceModel) {
    let plugins = Plugins::new(model.id);
    let Some(f) = model_fixture(
        &format!("step-panel-all-{}", model.id),
        model,
        |store, _| {
            store.create("Studio").unwrap();
        },
    ) else {
        return;
    };
    f.widgets.binding_ui.plugins.load(plugins.0.clone());
    let examples = examples();
    let started = std::time::Instant::now();
    let mut stored = 0;
    for (control, kind, caption, trigger) in events(model) {
        click_control(&f, control);
        if let Some(caption) = caption {
            choose_segment(&f, caption);
        }
        for entry in catalogue(kind) {
            let name = entry.label();
            let context = format!("{}: {name} on {control:?} {caption:?}", model.id);
            trace(&context);
            let found = row(&f, name);
            assert!(!found.has_css_class("picker-disabled"), "{context}");
            choose(&f, name);
            if !matches!(entry, Entry_::Nothing) {
                assert_eq!(card_name(&f).as_deref(), Some(name), "{context}");
            }
            let expected = edit(&f, &entry, &examples);
            commit_edits(&f.widgets.binding_ui);
            let owner = f
                .layers
                .borrow()
                .binding_layer("Base", &trigger)
                .map(|layer| layer.name.clone())
                .unwrap_or_else(|| "Base".into());
            let actual = binding(&f, &owner, &trigger);
            match (&expected, actual) {
                (Action::None, actual) => {
                    assert!(actual.is_none_or(|a| a == Action::None), "{context}")
                }
                (expected, actual) => assert_eq!(actual.as_ref(), Some(expected), "{context}"),
            }
            stored += 1;
            save(&f);
        }
    }
    // Dial presets: each one is found on a dial and sets its events.
    if model.dials > 0 {
        click_control(&f, ControlRef::Dial(1));
        for name in [
            "Volume",
            "Microphone",
            "Brightness",
            "Tracks",
            "Scroll",
            "Pages",
        ] {
            trace(&format!("{}: preset {name}", model.id));
            choose(&f, name);
            assert!(
                binding(
                    &f,
                    &f.layers
                        .borrow()
                        .binding_layer("Base", &Trigger::EncoderClockwise(1))
                        .map(|layer| layer.name.clone())
                        .unwrap_or_else(|| "Base".into()),
                    &Trigger::EncoderClockwise(1)
                )
                .is_some(),
                "{}: preset {name}",
                model.id
            );
            stored += 1;
        }
    }
    eprintln!(
        "{}: {stored} choices stored in {:?}",
        model.id,
        started.elapsed()
    );
}

#[test]
fn every_catalogue_action_is_chosen_edited_and_stored_on_the_plus() {
    run_gtk_test(|| enumerate(&PLUS));
}

#[test]
fn every_catalogue_action_is_chosen_edited_and_stored_on_the_plus_xl() {
    run_gtk_test(|| enumerate(&PLUS_XL));
}

#[test]
fn every_catalogue_action_is_chosen_edited_and_stored_on_the_classic() {
    run_gtk_test(|| enumerate(&CLASSIC));
}

#[test]
fn every_catalogue_action_is_chosen_edited_and_stored_on_the_neo() {
    run_gtk_test(|| enumerate(&NEO));
}

#[test]
fn every_catalogue_action_is_chosen_edited_and_stored_on_the_xl_mini_and_virtual_deck() {
    run_gtk_test(|| {
        for model in DeviceModel::connectable()
            .filter(|model| !matches!(model.id, "plus" | "plus-xl" | "classic" | "neo"))
        {
            enumerate(model);
        }
    });
}

/// Runs `batch` over and over and fails once it takes clearly longer than it did at first: what
/// a list of a drop-down nobody opens keeps would make every later change slower.
fn stays_as_quick(what: &str, batch: impl Fn()) {
    let timed = || {
        let started = std::time::Instant::now();
        batch();
        let taken = started.elapsed();
        trace(&format!("30 {what} in {taken:?}"));
        taken
    };
    let median = |mut times: [Duration; 3]| {
        times.sort();
        times[1]
    };
    timed();
    let first = median([timed(), timed(), timed()]);
    for _ in 0..20 {
        let now = timed();
        // Stop early: a slowdown that keeps growing would take many minutes to finish.
        assert!(
            now < first * 3,
            "30 {what} took {first:?} at first and already {now:?}"
        );
    }
    let last = median([timed(), timed(), timed()]);
    eprintln!("30 {what}: {first:?} at first, {last:?} after 700 more");
    // A steady cost keeps the two within the noise of a busy machine.
    assert!(
        last < first * 17 / 10,
        "30 {what} took {first:?} at first and {last:?} after 700 more"
    );
}

/// Picking controls stays as quick after hundreds of picks as at the start: the drop-downs
/// behind the panel are never opened, and GTK keeps every row such a list drops, so each
/// change of their contents would cost more than the one before (the app would end up
/// frozen for seconds on every click).
#[test]
fn picking_controls_again_and_again_does_not_get_slower() {
    run_gtk_test(|| {
        let Some(f) = model_fixture("step-panel-churn", &PLUS, |store, images| {
            let organization = sdeck_plus::organization::Organization::in_memory(store);
            store
                .initialize_touchscreens(&organization, images)
                .unwrap();
        }) else {
            return;
        };
        let controls = [ControlRef::Key(1), ControlRef::Dial(1), ControlRef::Zone(2)];
        // Each pick changes the kind of control, so the events and the control numbers change.
        stays_as_quick("picks", || {
            for pick in 0..30 {
                click_control(&f, controls[pick % controls.len()]);
                while gtk::glib::MainContext::default().iteration(false) {}
            }
        });
    });
}

/// The same for choosing actions: the "More actions" list behind the form changes with every
/// category, and its icon rows kept a handler for each one ever built.
#[test]
fn choosing_actions_again_and_again_does_not_get_slower() {
    run_gtk_test(|| {
        let Some(f) = model_fixture("step-panel-action-churn", &PLUS, |_, _| {}) else {
            return;
        };
        let actions = ["Mute", "Start recording", "Next page"];
        stays_as_quick("actions", || {
            for pick in 0..30 {
                choose(&f, actions[pick % actions.len()]);
                while gtk::glib::MainContext::default().iteration(false) {}
                save(&f);
            }
        });
    });
}

/// Opt-in captures of the real window for visual review against the artboard:
/// `STREAMDECK_STEP_PANEL_QA_DIR` names the folder; unset = no files written. Every model, dark
/// and light, at the default and the smallest window, with each step open.
#[test]
fn step_panel_captures_when_explicitly_requested() {
    run_gtk_test(|| {
        let Some(directory) = std::env::var_os("STREAMDECK_STEP_PANEL_QA_DIR") else {
            return;
        };
        let directory = PathBuf::from(directory);
        std::fs::create_dir_all(&directory).unwrap();
        crate::app_icon::register().unwrap();
        for dark in [true, false] {
            let _look = super::preview_model_tests::ExplicitLook::apply_with(dark);
            let theme = if dark { "dark" } else { "light" };
            for model in DeviceModel::supported() {
                capture_model(&directory, model, theme);
            }
        }
    });
}

fn capture_model(directory: &std::path::Path, model: &'static DeviceModel, theme: &str) {
    let picture = picture_file("capture", 0x2a6fdbff);
    let source = picture.clone();
    let Some(f) = model_fixture(
        &format!("step-panel-shots-{}", model.id),
        model,
        |store, images| {
            let organization = sdeck_plus::organization::Organization::in_memory(store);
            store
                .initialize_touchscreens(&organization, images)
                .unwrap();
            store.create("Studio").unwrap();
            store
                .bind(
                    "Base",
                    Trigger::KeyPress(1),
                    Action::Shortcut {
                        modifiers: vec!["CTRL".into(), "SHIFT".into()],
                        key: "M".into(),
                    },
                )
                .unwrap();
            images
                .assign_in_layer("Base", ArtworkTarget::Keypad(1), &source)
                .unwrap();
            images
                .set_button_text_in_layer(
                    "Base",
                    ArtworkTarget::Keypad(1),
                    ButtonText {
                        text: "Mute".into(),
                        font_size: 26,
                        ..ButtonText::default()
                    },
                )
                .unwrap();
            if model.dials > 0 {
                for (trigger, command) in [
                    (Trigger::EncoderClockwise(1), MediaCommand::VolumeUp),
                    (
                        Trigger::EncoderCounterClockwise(1),
                        MediaCommand::VolumeDown,
                    ),
                    (Trigger::EncoderPress(1), MediaCommand::Mute),
                ] {
                    let action =
                        Action::Feature(FeatureAction::Desktop(DesktopAction::Media(command)));
                    store.bind("Base", trigger, action).unwrap();
                }
            }
        },
    ) else {
        return;
    };
    // A window takes its size when first shown: a 1x1 one gives the smallest the panels allow,
    // so the body leaves the fixture's fixed stage for a new window.
    let stage = f
        .window
        .child()
        .and_downcast::<gtk::Fixed>()
        .expect("the stage");
    let smallest = ApplicationWindow::builder()
        .default_width(1)
        .default_height(1)
        .build();
    for size in ["default", "smallest"] {
        let window = if size == "smallest" {
            stage.remove(&f.widgets.root);
            f.widgets.root.set_size_request(-1, -1);
            smallest.set_child(Some(&f.widgets.root));
            smallest.present();
            &smallest
        } else {
            &f.window
        };
        for _ in 0..10 {
            wait_for_frame(window);
        }
        let shoot = |name: &str, size: &str| {
            for _ in 0..3 {
                wait_for_frame(window);
            }
            rendered_texture(window, window)
                .save_to_png(directory.join(format!("{}-{theme}-{size}-{name}.png", model.id)))
                .unwrap();
        };
        let step = |title: &str| {
            super::studio_sidebar_tests::open_step_in(window.upcast_ref(), title);
        };
        click_control(&f, ControlRef::Key(2));
        step("What it does");
        shoot("key-picker", size);
        click_control(&f, ControlRef::Key(1));
        step("What it does");
        shoot("key-card", size);
        step("How it looks");
        shoot("key-looks", size);
        step("When it runs");
        shoot("key-timing", size);
        if model.dials > 0 {
            click_control(&f, ControlRef::Dial(1));
            step("What it does");
            shoot("dial-card", size);
            click_control(&f, ControlRef::Dial(2));
            step("What it does");
            shoot("dial-picker", size);
        }
        if model.has_touch() {
            click_control(&f, ControlRef::Strip);
            step("How it looks");
            shoot("strip-looks", size);
            click_control(&f, ControlRef::Zone(2));
            step("What it does");
            shoot("zone-action", size);
        }
        if model.touch_buttons > 0 {
            click_control(&f, ControlRef::TouchButton(1));
            step("What it does");
            shoot("touch-button", size);
        }
        if model.has_info_window() {
            click_control(&f, ControlRef::Window);
            step("How it looks");
            shoot("window", size);
        }
        if model.has_keypad_background() {
            click_control(&f, ControlRef::Background);
            step("How it looks");
            shoot("background", size);
        }
    }
    // An empty page reached by navigation shows the guidance.
    smallest.set_child(None::<&gtk::Widget>);
    smallest.destroy();
    f.widgets
        .root
        .set_size_request(DEFAULT_WIDTH, DEFAULT_HEIGHT);
    stage.put(&f.widgets.root, 0.0, 0.0);
    let index = crate::layer_index(&f.layers, "Studio");
    f.widgets.binding_ui.layer_picker.set_selected(index);
    for _ in 0..3 {
        wait_for_frame(&f.window);
    }
    rendered_texture(&f.window, &f.window)
        .save_to_png(directory.join(format!("{}-{theme}-default-idle.png", model.id)))
        .unwrap();
    let _ = std::fs::remove_file(picture);
}

/// The footer's three buttons stay on one line at the smallest window, so they take no more of
/// its short height than one row.
#[test]
fn the_footer_buttons_share_one_line_at_the_smallest_window() {
    run_gtk_test(|| {
        let Some(f) = super::studio_sidebar_tests::studio_window(&PLUS, None) else {
            return;
        };
        wait_for_frame(&f.window);
        let window: gtk::Widget = f.window.clone().upcast();
        let tops: Vec<i32> = ["Remove", "Undo", "Test action"]
            .into_iter()
            .map(|caption| {
                let button = descendants_of::<Button>(&window)
                    .into_iter()
                    .find(|button| {
                        button.is_mapped() && button_caption(button).as_deref() == Some(caption)
                    })
                    .unwrap_or_else(|| panic!("no {caption} button"));
                button.compute_bounds(&window).unwrap().y() as i32
            })
            .collect();
        assert!(
            tops.iter().all(|top| *top == tops[0]),
            "one line: {tops:?} at width {}",
            f.window.width()
        );
    });
}

// ---- Undo across kinds of edit, failures and swaps ----

/// Key 1 as the store has it: its press action, its text and whether it has a picture.
fn key_state(f: &ModelFixture) -> (Option<Action>, String, bool) {
    (
        binding(f, "Base", &Trigger::KeyPress(1)),
        text_of(f, 1),
        f.artwork
            .store
            .borrow()
            .as_ref()
            .unwrap()
            .assigned_path_in_layer("Base", ArtworkTarget::Keypad(1))
            .is_some(),
    )
}

#[test]
fn fifty_mixed_steps_undo_in_order() {
    run_gtk_test(|| {
        let red = picture_file("panel-red", 0xff0000ff);
        let Some(f) = model_fixture("panel-cap", &PLUS, |_, _| {}) else {
            return;
        };
        let ui = f.widgets.binding_ui.clone();
        ui.autosave.set_pause(Duration::from_secs(60));
        choose(&f, "Run command");
        let mut states = vec![key_state(&f)];
        let base = history(&f);
        for i in 0..24 {
            ui.text_entry.set_text(&format!("cmd{i}"));
            ui.autosave.flush();
            states.push(key_state(&f));
            open_step(&f, "How it looks");
            text_view(&f).buffer().set_text(&format!("t{i}"));
            ui.autosave.flush();
            states.push(key_state(&f));
            if i % 2 == 0 {
                ui.autosave
                    .edit_artwork("Base", ArtworkTarget::Keypad(1), "Saved", false, |s| {
                        s.assign_in_layer("Base", ArtworkTarget::Keypad(1), &red)
                            .map(drop)
                    })
                    .unwrap();
            } else {
                ui.autosave
                    .edit_artwork("Base", ArtworkTarget::Keypad(1), "Saved", false, |s| {
                        s.clear_in_layer("Base", ArtworkTarget::Keypad(1))
                    })
                    .unwrap();
            }
            states.push(key_state(&f));
            open_step(&f, "What it does");
        }
        assert!(states.len() - 1 + base > 50);
        assert_eq!(history(&f), 50);
        let n = states.len() - 1;
        for k in 1..=50 {
            footer(&f, "Undo").emit_clicked();
            assert_eq!(key_state(&f), states[n - k], "after {k} undos");
        }
        assert_eq!(history(&f), 0);
        let _ = std::fs::remove_file(red);
    });
}

#[test]
fn stored_none_is_undone() {
    run_gtk_test(|| {
        let Some(f) = model_fixture("panel-none", &NEO, |_, _| {}) else {
            return;
        };
        click_control(&f, ControlRef::TouchButton(1));
        choose(&f, "None");
        assert_eq!(
            binding(&f, "Base", &Trigger::TouchButton(1)),
            Some(Action::None)
        );
        assert_eq!(history(&f), 1);
        footer(&f, "Undo").emit_clicked();
        assert_eq!(binding(&f, "Base", &Trigger::TouchButton(1)), None);
    });
}

#[test]
fn pending_text_orders_with_other_edits() {
    run_gtk_test(|| {
        let red = picture_file("panel-order", 0x00ff00ff);
        let Some(f) = model_fixture("panel-order", &PLUS, |_, images| {
            images
                .assign_in_layer("Base", ArtworkTarget::Keypad(1), &red)
                .unwrap();
        }) else {
            return;
        };
        let ui = f.widgets.binding_ui.clone();
        ui.autosave.set_pause(Duration::from_secs(60));
        open_step(&f, "How it looks");
        // pending text then picture removal
        text_view(&f).buffer().set_text("Pending");
        footer(&f, "Clear image").emit_clicked();
        assert_eq!(history(&f), 2);
        footer(&f, "Undo").emit_clicked();
        assert_eq!(
            (text_of(&f, 1).as_str(), key_state(&f).2),
            ("Pending", true)
        );
        // pending text then Undo takes back only the pending one
        text_view(&f).buffer().set_text("Pending more");
        footer(&f, "Undo").emit_clicked();
        assert_eq!(text_of(&f, 1), "Pending");
        assert_eq!(typed(&text_view(&f)), "Pending");
        // None/Remove after pending text keeps order
        open_step(&f, "What it does");
        choose(&f, "Play / pause");
        open_step(&f, "How it looks");
        text_view(&f).buffer().set_text("Later");
        footer(&f, "Remove").emit_clicked();
        assert_eq!(
            (binding(&f, "Base", &Trigger::KeyPress(1)), text_of(&f, 1)),
            (None, "Later".into())
        );
        footer(&f, "Undo").emit_clicked();
        assert!(binding(&f, "Base", &Trigger::KeyPress(1)).is_some());
        assert_eq!(text_of(&f, 1), "Later");
        footer(&f, "Undo").emit_clicked();
        assert_eq!(text_of(&f, 1), "Pending");
        let _ = std::fs::remove_file(red);
    });
}

#[test]
fn bursts_do_not_join_across_kinds() {
    run_gtk_test(|| {
        let Some(f) = model_fixture("panel-burst", &PLUS, |_, _| {}) else {
            return;
        };
        let ui = f.widgets.binding_ui.clone();
        ui.autosave.set_pause(Duration::from_millis(20));
        choose(&f, "Run command");
        let start = history(&f);
        ui.text_entry.set_text("a");
        run_until("cmd", || {
            binding(&f, "Base", &Trigger::KeyPress(1)) == Some(Action::Command("a".into()))
        });
        open_step(&f, "How it looks");
        text_view(&f).buffer().set_text("x");
        run_until("text", || text_of(&f, 1) == "x");
        open_step(&f, "What it does");
        ui.text_entry.set_text("ab");
        run_until("cmd2", || {
            binding(&f, "Base", &Trigger::KeyPress(1)) == Some(Action::Command("ab".into()))
        });
        open_step(&f, "How it looks");
        text_view(&f).buffer().set_text("xy");
        run_until("text2", || text_of(&f, 1) == "xy");
        assert_eq!(history(&f) - start, 4);
        footer(&f, "Undo").emit_clicked();
        assert_eq!(text_of(&f, 1), "x");
        assert_eq!(
            binding(&f, "Base", &Trigger::KeyPress(1)),
            Some(Action::Command("ab".into()))
        );
        footer(&f, "Undo").emit_clicked();
        assert_eq!(
            binding(&f, "Base", &Trigger::KeyPress(1)),
            Some(Action::Command("a".into()))
        );
    });
}

#[test]
fn swap_saves_pending_text_and_refuses_artwork_undo_while_running() {
    run_gtk_test(|| {
        let Some(mut f) = model_fixture("panel-swap", &PLUS, |_, _| {}) else {
            return;
        };
        f.widgets
            .binding_ui
            .autosave
            .set_pause(Duration::from_secs(60));
        open_step(&f, "How it looks");
        text_view(&f).buffer().set_text("First");
        f.widgets.binding_ui.autosave.flush();
        click_control(&f, ControlRef::Key(5));
        open_step(&f, "How it looks");
        text_view(&f).buffer().set_text("Fifth");
        let requests = f.requests.take().unwrap();
        while requests.try_recv().is_ok() {}
        assert!(f.widgets.feature_runtime.swap_keys("Base", 5, 6));
        assert_eq!(text_of(&f, 5), "Fifth");
        let steps = history(&f);
        assert_eq!(steps, 2);
        footer(&f, "Undo").emit_clicked();
        assert_eq!(
            (history(&f), text_of(&f, 5)),
            (2, "Fifth".into()),
            "refused while swapping"
        );
    });
}

#[test]
fn failed_text_write_is_reported_and_leaves_no_step() {
    run_gtk_test(|| {
        let Some(f) = model_fixture("panel-fail", &PLUS, |_, _| {}) else {
            return;
        };
        let ui = f.widgets.binding_ui.clone();
        open_step(&f, "How it looks");
        text_view(&f).buffer().set_text("Kept");
        ui.autosave.flush();
        let dir = f.artwork.store.borrow().as_ref().unwrap().root().to_owned();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o500)).unwrap();
        text_view(&f).buffer().set_text("Lost?");
        ui.autosave.flush();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(text_of(&f, 1), "Kept");
        assert_eq!(history(&f), 1);
        assert!(
            status(&f).starts_with("Could not save text"),
            "{}",
            status(&f)
        );
        click_control(&f, ControlRef::Key(2));
        click_control(&f, ControlRef::Key(1));
    });
}

fn swap_keys_while(
    f: &mut ModelFixture,
    first: u8,
    second: u8,
    during: impl FnOnce(&ModelFixture),
) {
    let requests = f.requests.take().unwrap();
    while requests.try_recv().is_ok() {}
    assert!(f.widgets.feature_runtime.swap_keys("Base", first, second));
    during(f);
    let (worker, commands) = mpsc::channel();
    for command in requests.try_iter() {
        worker.send(command).unwrap();
    }
    worker.send(LayerCommand::Shutdown).unwrap();
    let (events, results) = mpsc::channel();
    feature_runtime::run_worker_at(
        commands,
        events,
        std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        Some(f.layers.borrow().root().to_owned()),
    );
    let Some(MonitorEvent::KeySwapResult {
        layer,
        first,
        second,
        result,
    }) = results
        .try_iter()
        .find(|event| matches!(event, MonitorEvent::KeySwapResult { .. }))
    else {
        panic!("the swap answers");
    };
    f.widgets
        .feature_runtime
        .complete_key_swap(&layer, first, second, result);
}

#[test]
fn text_typed_while_a_swap_runs_is_saved_or_reported() {
    run_gtk_test(|| {
        // Another key than the swapped ones: saved when the swap ends.
        let Some(mut f) = model_fixture("panel-held", &PLUS, |_, _| {}) else {
            return;
        };
        f.widgets
            .binding_ui
            .autosave
            .set_pause(Duration::from_secs(60));
        open_step(&f, "How it looks");
        swap_keys_while(&mut f, 5, 6, |f| {
            text_view(f).buffer().set_text("Held");
            f.widgets.binding_ui.autosave.flush();
            assert_eq!(text_of(f, 1), "");
        });
        assert_eq!(text_of(&f, 1), "Held");
        assert_eq!(typed(&text_view(&f)), "Held");
        assert_eq!(history(&f), 1);

        // A swapped key whose content changes: the text is not applied, and said so.
        let Some(mut f) = model_fixture("panel-held2", &PLUS, |_, images| {
            images
                .set_button_text_in_layer(
                    "Base",
                    ArtworkTarget::Keypad(2),
                    ButtonText {
                        text: "Two".into(),
                        ..ButtonText::default()
                    },
                )
                .unwrap();
        }) else {
            return;
        };
        f.widgets
            .binding_ui
            .autosave
            .set_pause(Duration::from_secs(60));
        open_step(&f, "How it looks");
        swap_keys_while(&mut f, 1, 2, |f| {
            text_view(f).buffer().set_text("Mine");
            f.widgets.binding_ui.autosave.flush();
        });
        assert_eq!(text_of(&f, 1), "Two");
        assert!(status(&f).starts_with("Not saved: Key 1"), "{}", status(&f));
    });
}

#[test]
fn hiding_the_window_saves_pending_button_text() {
    run_gtk_test(|| {
        use super::model_session_tests::start;
        let Some(harness) = start("panel-hide-text", |_| {}) else {
            return;
        };
        let runtime = harness.session.runtime();
        let ui = runtime.binding_ui().clone();
        ui.autosave.set_pause(Duration::from_secs(60));
        let view = with_class(harness.window.upcast_ref(), "text-options-input")[0]
            .clone()
            .downcast::<gtk::TextView>()
            .unwrap();
        view.buffer().set_text("Hidden");
        assert!(ui.autosave.is_waiting());
        harness.window.emit_by_name::<bool>("close-request", &[]);
        let stored = runtime
            .artwork()
            .store
            .borrow()
            .as_ref()
            .unwrap()
            .button_text_in_layer("Base", ArtworkTarget::Keypad(1))
            .map(|t| t.text.clone());
        assert_eq!(stored, Some("Hidden".to_owned()));
    });
}

#[test]
fn failed_artwork_undo_stays_on_offer() {
    run_gtk_test(|| {
        let Some(f) = model_fixture("panel-undofail", &PLUS, |_, _| {}) else {
            return;
        };
        open_step(&f, "How it looks");
        text_view(&f).buffer().set_text("Kept");
        f.widgets.binding_ui.autosave.flush();
        let dir = f.artwork.store.borrow().as_ref().unwrap().root().to_owned();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o500)).unwrap();
        footer(&f, "Undo").emit_clicked();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!((history(&f), text_of(&f, 1)), (1, "Kept".into()));
        assert!(status(&f).starts_with("Could not undo"), "{}", status(&f));
        footer(&f, "Undo").emit_clicked();
        assert_eq!((history(&f), text_of(&f, 1)), (0, String::new()));
    });
}

#[test]
fn text_typed_while_an_import_runs_is_saved_after_it_or_reported() {
    run_gtk_test(|| {
        let Some(f) = model_fixture("panel-import", &PLUS, |_, _| {}) else {
            return;
        };
        let ui = f.widgets.binding_ui.clone();
        let runtime = f.widgets.feature_runtime.clone();
        ui.autosave.set_pause(Duration::from_secs(60));
        let root = f.layers.borrow().root().to_path_buf();
        let import = || runtime.import_configuration(root.join("bundle.sdeck-plus.json"));
        open_step(&f, "How it looks");

        // The import fails, so nothing was replaced: what was typed meanwhile is saved.
        import();
        text_view(&f).buffer().set_text("During");
        assert_eq!(ui.autosave.flush(), autosave::Flush::Held);
        assert_eq!(text_of(&f, 1), "", "the stores are not touched");
        assert!(status(&f).starts_with("Not saved yet"), "{}", status(&f));
        runtime.complete_configuration_import(&root, Err("unreadable".into()));
        assert_eq!(text_of(&f, 1), "During");
        assert_eq!(typed(&text_view(&f)), "During");
        assert_eq!(history(&f), 1);

        // The import brings another text for the key: it wins, and the typed one is reported.
        import();
        text_view(&f).buffer().set_text("Mine");
        assert_eq!(ui.autosave.flush(), autosave::Flush::Held);
        ArtworkStore::open_at_for_layer_model(&root, Some("Base"), &PLUS)
            .unwrap()
            .set_button_text_in_layer(
                "Base",
                ArtworkTarget::Keypad(1),
                ButtonText {
                    text: "Imported".into(),
                    ..ButtonText::default()
                },
            )
            .unwrap();
        runtime.complete_configuration_import(&root, Ok(None));
        assert_eq!(text_of(&f, 1), "Imported");
        assert_eq!(typed(&text_view(&f)), "Imported");
        assert!(status(&f).contains("was not applied"), "{}", status(&f));
    });
}

// ---------------------------------------------------------------------------------------------
// The large preview stays in view while the steps scroll, in windows at least 640 px tall
// (`design/ui-refresh-2026/03-guided-workspace.html`, `@media (min-height: 640px)`).

use super::studio_sidebar_tests::{studio_window, StudioWindow};

/// The window's preview card and the scroller of the panel.
fn preview_and_scroller(f: &StudioWindow) -> (gtk::Widget, gtk::ScrolledWindow) {
    let window: gtk::Widget = f.window.clone().upcast();
    let preview = with_class(&window, "step-preview").remove(0);
    let scroller = with_class(&window, "step-scroll")
        .remove(0)
        .downcast::<gtk::ScrolledWindow>()
        .expect("the panel's scroller");
    (preview, scroller)
}

/// Key 1 of `f` with its long step 2 open, so the steps need scrolling.
fn key_with_text_options(f: &StudioWindow) {
    f.widgets
        .preview
        .control(ControlRef::Key(1))
        .expect("key 1")
        .downcast::<Button>()
        .unwrap()
        .emit_clicked();
    assert!(super::studio_sidebar_tests::open_step(f, "How it looks"));
    for _ in 0..4 {
        wait_for_frame(&f.window);
    }
}

fn pinned(f: &StudioWindow) -> bool {
    let (preview, scroller) = preview_and_scroller(f);
    !preview.is_ancestor(&scroller)
}

fn bounds_in_window(f: &StudioWindow, widget: &gtk::Widget) -> gtk::graphene::Rect {
    widget.compute_bounds(&f.window).expect("bounds")
}

fn scroll_to(f: &StudioWindow, scroller: &gtk::ScrolledWindow, fraction: f64) {
    let adjustment = scroller.vadjustment();
    adjustment.set_value((adjustment.upper() - adjustment.page_size()).max(0.0) * fraction);
    wait_for_frame(&f.window);
}

/// Opt-in picture (STREAMDECK_STEP_PANEL_QA_DIR) of the window as a check sees it.
fn keep(f: &StudioWindow, name: &str) {
    let Some(directory) = std::env::var_os("STREAMDECK_STEP_PANEL_QA_DIR") else {
        return;
    };
    let directory = PathBuf::from(directory);
    std::fs::create_dir_all(&directory).unwrap();
    for _ in 0..3 {
        wait_for_frame(&f.window);
    }
    rendered_texture(&f.window, &f.window)
        .save_to_png(directory.join(format!("{name}.png")))
        .unwrap();
}

#[test]
fn the_preview_stays_in_view_while_the_steps_scroll_in_windows_at_least_640_tall() {
    run_gtk_test(|| {
        let _look = std::env::var_os("STREAMDECK_STEP_PANEL_QA_DIR")
            .map(|_| super::preview_model_tests::ExplicitLook::apply_with(true));
        for (model, height) in [
            (&PLUS, DEFAULT_HEIGHT),
            (&PLUS, 640),
            (&PLUS_XL, DEFAULT_HEIGHT),
            (&NEO, 640),
        ] {
            let what = format!("{} at {height}", model.id);
            let Some(f) = studio_window(model, Some((DEFAULT_WIDTH, height))) else {
                return;
            };
            key_with_text_options(&f);
            run_until(&format!("{what}: the preview is pinned"), || pinned(&f));
            wait_for_frame(&f.window);
            assert_eq!(f.window.height(), height, "{what}");
            let (preview, scroller) = preview_and_scroller(&f);
            let adjustment = scroller.vadjustment();
            assert!(
                adjustment.upper() > adjustment.page_size() + 1.0,
                "{what}: the steps need scrolling"
            );
            scroll_to(&f, &scroller, 0.0);
            keep(&f, &format!("{}-{height}-top", model.id));
            let top = bounds_in_window(&f, &preview);
            let area = bounds_in_window(&f, scroller.upcast_ref());
            assert!(
                top.y() >= 0.0 && top.y() + top.height() <= area.y() + 0.5,
                "{what}: the preview {top:?} is not above the steps {area:?}"
            );
            // Whole: a click near its top and near its bottom edge both land in the preview.
            for y in [top.y() + 6.0, top.y() + top.height() - 6.0] {
                let x = top.x() + top.width() / 2.0;
                let hit = f
                    .window
                    .pick(f64::from(x), f64::from(y), gtk::PickFlags::DEFAULT)
                    .expect("something is there");
                assert!(
                    hit == preview || hit.is_ancestor(&preview),
                    "{what}: the preview is cut at y {y}"
                );
            }
            scroll_to(&f, &scroller, 1.0);
            assert!(adjustment.value() > 0.0, "{what}");
            assert_eq!(
                bounds_in_window(&f, &preview),
                top,
                "{what}: the preview moved with the steps"
            );
            assert!(preview.is_mapped(), "{what}");
            keep(&f, &format!("{}-{height}-scrolled", model.id));
        }
    });
}

#[test]
fn the_preview_scrolls_with_the_steps_below_640() {
    run_gtk_test(|| {
        let _look = std::env::var_os("STREAMDECK_STEP_PANEL_QA_DIR")
            .map(|_| super::preview_model_tests::ExplicitLook::apply_with(true));
        for (model, size) in [
            (&PLUS, Some((DEFAULT_WIDTH, 639))),
            (&PLUS, None),
            (&NEO, None),
        ] {
            let what = format!("{} at {size:?}", model.id);
            let Some(f) = studio_window(model, size) else {
                return;
            };
            key_with_text_options(&f);
            assert!(f.window.height() < 640, "{what}: {}", f.window.height());
            assert!(!pinned(&f), "{what}: the preview is pinned");
            let (preview, scroller) = preview_and_scroller(&f);
            scroll_to(&f, &scroller, 0.0);
            let top = bounds_in_window(&f, &preview).y();
            keep(&f, &format!("{}-{}-top", model.id, f.window.height()));
            scroll_to(&f, &scroller, 1.0);
            keep(&f, &format!("{}-{}-scrolled", model.id, f.window.height()));
            let moved = top - bounds_in_window(&f, &preview).y();
            assert!(
                (f64::from(moved) - scroller.vadjustment().value()).abs() <= 1.0,
                "{what}: the preview moved {moved} of {}",
                scroller.vadjustment().value()
            );
        }
    });
}

#[test]
fn resizing_across_640_moves_the_preview_and_keeps_the_keyboard_on_it() {
    run_gtk_test(|| {
        let Some(f) = studio_window(&PLUS, Some((DEFAULT_WIDTH, DEFAULT_HEIGHT))) else {
            return;
        };
        key_with_text_options(&f);
        run_until("the preview is pinned", || pinned(&f));
        let (preview, _) = preview_and_scroller(&f);
        // The chosen segment, which is the one the keyboard reaches.
        let segment = with_class(&preview, "event-segment").remove(0);
        assert!(segment.grab_focus());
        for (height, stays) in [(600, false), (DEFAULT_HEIGHT, true), (600, false)] {
            f.window.set_default_size(DEFAULT_WIDTH, height);
            run_until(&format!("the window is {height} tall"), || {
                f.window.height() == height && pinned(&f) == stays
            });
            wait_for_frame(&f.window);
            assert_eq!(
                gtk::prelude::GtkWindowExt::focus(&f.window),
                Some(segment.clone()),
                "at {height}"
            );
            assert!(preview.is_mapped(), "at {height}");
        }
    });
}

/// The steps keep a usable height, and an opened step shows its header and the start of its
/// content, at the default window and at the smallest window of every model.
#[test]
fn the_steps_keep_a_usable_height_at_the_default_and_smallest_window_of_every_model() {
    run_gtk_test(|| {
        let mut short = Vec::new();
        for model in DeviceModel::connectable() {
            // The smallest window is as tall as the deck needs, about 300 px on the Mini.
            for (size, least) in [(Some((DEFAULT_WIDTH, DEFAULT_HEIGHT)), 400), (None, 120)] {
                let Some(f) = studio_window(model, size) else {
                    return;
                };
                key_with_text_options(&f);
                if size.is_some() {
                    run_until("the preview is pinned", || pinned(&f));
                    wait_for_frame(&f.window);
                }
                let (preview, scroller) = preview_and_scroller(&f);
                let height = scroller.height();
                eprintln!(
                    "{} {}x{}: steps {height} px, preview {} px",
                    model.id,
                    f.window.width(),
                    f.window.height(),
                    preview.height()
                );
                if height < least {
                    short.push(format!(
                        "{} at {}: {height} < {least}",
                        model.id,
                        f.window.height()
                    ));
                }
                for title in ["What it does", "How it looks", "When it runs"] {
                    assert!(super::studio_sidebar_tests::open_step(&f, title));
                    let window: gtk::Widget = f.window.clone().upcast();
                    let step = with_class(&window, "step-open").remove(0);
                    let what = format!("{} at {}: {title}", model.id, f.window.height());
                    // The opened step is scrolled to: its header and 60 px of content show.
                    run_until(&what, || {
                        let step = bounds_in_window(&f, &step);
                        let area = bounds_in_window(&f, scroller.upcast_ref());
                        step.y() >= area.y() - 1.0
                            && step.y() + step.height().min(108.0) <= area.y() + area.height() + 1.0
                    });
                }
            }
        }
        assert!(short.is_empty(), "{short:#?}");
    });
}
