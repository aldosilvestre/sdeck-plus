//! The guided workspace's step panel and inline action picker, each built alone in a test window
//! and checked through what it shows and what it reports.
use super::*;
use crate::studio::steps::{
    ActionPicker, EntryIcon, EntryTone, EventChoice, EventsLayout, FooterSlot, Group, PickerData,
    PickerEntry, StatusTone, Step, StepPanel, StepState, PANEL_MIN_WIDTH, PANEL_WIDTH,
    PICKER_LIST_HEIGHT,
};
use gtk::glib::translate::IntoGlib;
use std::time::Instant;

/// A window of a given size holding one widget, styled as the app styles its own.
struct Stage(ApplicationWindow);

impl Stage {
    fn new(child: &impl IsA<gtk::Widget>, width: i32, height: i32) -> Self {
        gtk::Settings::default()
            .expect("GTK settings")
            .set_gtk_enable_animations(false);
        let window = ApplicationWindow::builder()
            .default_width(width)
            .default_height(height)
            .build();
        install_style(&window);
        window.set_child(Some(child));
        window.present();
        let mapped = window.clone();
        pump_until("the window to map", move || {
            mapped.is_mapped() && mapped.width() > 0
        });
        let stage = Self(window);
        stage.settle();
        stage
    }

    /// Waits for layout to catch up with what the test changed.
    fn settle(&self) {
        for _ in 0..4 {
            wait_for_frame(&self.0);
        }
    }

    fn focus(&self) -> Option<gtk::Widget> {
        gtk::prelude::GtkWindowExt::focus(&self.0)
    }

    /// Whether the keyboard focus is `widget` or something inside it.
    fn focus_is_in(&self, widget: &impl IsA<gtk::Widget>) -> bool {
        self.focus()
            .is_some_and(|focus| focus == *widget.as_ref() || focus.is_ancestor(widget))
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        self.0.destroy();
    }
}

/// Runs the main loop until `done` holds; a wake-up source keeps it from blocking.
fn pump_until(what: &str, done: impl Fn() -> bool) {
    let wake = glib::timeout_add_local(Duration::from_millis(10), || glib::ControlFlow::Continue);
    let started = Instant::now();
    while !done() {
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "timed out waiting for {what}"
        );
        glib::MainContext::default().iteration(true);
    }
    wake.remove();
}

/// `root` and everything under it, in tree order.
fn tree(root: &gtk::Widget) -> Vec<gtk::Widget> {
    let mut found = vec![root.clone()];
    let mut child = root.first_child();
    while let Some(next) = child {
        found.extend(tree(&next));
        child = next.next_sibling();
    }
    found
}

fn with_class(root: &gtk::Widget, class: &str) -> Vec<gtk::Widget> {
    tree(root)
        .into_iter()
        .filter(|widget| widget.has_css_class(class))
        .collect()
}

fn one(root: &gtk::Widget, class: &str) -> gtk::Widget {
    let mut found = with_class(root, class);
    assert_eq!(found.len(), 1, "exactly one .{class}");
    found.remove(0)
}

fn of_type<T: IsA<gtk::Widget>>(root: &gtk::Widget) -> Vec<T> {
    tree(root)
        .into_iter()
        .filter_map(|widget| widget.downcast::<T>().ok())
        .collect()
}

fn text_of(widget: &gtk::Widget) -> String {
    widget
        .clone()
        .downcast::<Label>()
        .expect("a label")
        .text()
        .to_string()
}

/// `widget`'s top and bottom in `area`'s coordinates.
fn span(widget: &impl IsA<gtk::Widget>, area: &impl IsA<gtk::Widget>) -> (f32, f32) {
    let bounds = widget
        .as_ref()
        .compute_bounds(area)
        .expect("widgets of one tree");
    (bounds.y(), bounds.y() + bounds.height())
}

fn inside(widget: &impl IsA<gtk::Widget>, area: &impl IsA<gtk::Widget>) -> bool {
    let (top, bottom) = span(widget, area);
    top >= -0.5 && bottom <= area.as_ref().height() as f32 + 0.5
}

fn press(widget: &impl IsA<gtk::Widget>, key: gtk::gdk::Key) -> bool {
    let controller = widget
        .as_ref()
        .observe_controllers()
        .snapshot()
        .into_iter()
        .find_map(|controller| controller.downcast::<gtk::EventControllerKey>().ok())
        .expect("a key controller");
    controller.emit_by_name::<bool>(
        "key-pressed",
        &[&key.into_glib(), &0u32, &gtk::gdk::ModifierType::empty()],
    )
}

/// A column of `count` buttons, standing for a step's form.
fn form(count: usize) -> GtkBox {
    let column = GtkBox::new(Orientation::Vertical, 8);
    for index in 0..count {
        column.append(&Button::with_label(&format!("Field {index}")));
    }
    column
}

fn face() -> GtkBox {
    let face = GtkBox::new(Orientation::Vertical, 0);
    face.set_size_request(112, 112);
    face.add_css_class("key-surface");
    face
}

fn key_events() -> Vec<EventChoice> {
    vec![
        EventChoice::new("press", "Press"),
        EventChoice::new("hold", "Hold 2 seconds"),
    ]
}

fn dial_events() -> Vec<EventChoice> {
    vec![
        EventChoice::new("press", "Press"),
        EventChoice::new("cw", "Turn right").with_icon("object-rotate-right-symbolic"),
        EventChoice::new("ccw", "Turn left").with_icon("object-rotate-left-symbolic"),
    ]
}

fn gesture_events() -> Vec<EventChoice> {
    [
        "Tap",
        "Long press",
        "Swipe left",
        "Swipe right",
        "Swipe up",
        "Swipe down",
        "Drag",
    ]
    .into_iter()
    .map(|name| EventChoice::new(name, name))
    .collect()
}

fn headers(panel: &StepPanel) -> Vec<Button> {
    with_class(panel.widget(), "step-header")
        .into_iter()
        .map(|widget| widget.downcast::<Button>().expect("a header button"))
        .collect()
}

/// What the badge of a step shows now: its number, or the name of its mark.
fn badge(panel: &StepPanel, step: usize) -> String {
    let header: gtk::Widget = headers(panel)[step].clone().upcast();
    let badge = one(&header, "step-badge");
    let shown = tree(&badge)
        .into_iter()
        .filter(|widget| widget.is_child_visible() && widget.is_mapped())
        .find_map(|widget| {
            if let Ok(label) = widget.clone().downcast::<Label>() {
                return Some(label.text().to_string());
            }
            let image = widget.downcast::<gtk::Image>().ok()?;
            image.icon_name().map(|name| name.to_string())
        });
    shown.expect("something in the badge")
}

type Log<T> = Rc<RefCell<Vec<T>>>;

fn log_toggles(panel: &StepPanel) -> Log<(Step, bool)> {
    let log: Log<(Step, bool)> = Rc::default();
    let sink = log.clone();
    panel.connect_step_toggled(move |step, open| sink.borrow_mut().push((step, open)));
    log
}

fn log_events(panel: &StepPanel) -> Log<String> {
    let log: Log<String> = Rc::default();
    let sink = log.clone();
    panel.connect_event_changed(move |id| sink.borrow_mut().push(id.to_owned()));
    log
}

#[test]
fn steps_open_one_at_a_time_and_report_it() {
    run_gtk_test(|| {
        let panel = StepPanel::new();
        for (step, name) in Step::ALL.into_iter().zip(["a", "b", "c"]) {
            panel.content(step).append(&Label::new(Some(name)));
        }
        let toggles = log_toggles(&panel);
        let stage = Stage::new(panel.widget(), 340, 836);
        let shown = |step| panel.content(step).first_child().unwrap().is_mapped();
        assert_eq!(panel.open_step(), None);
        assert!(
            !Step::ALL.into_iter().any(shown),
            "every step starts closed"
        );

        panel.set_step_open(Step::Action, true);
        stage.settle();
        assert_eq!(panel.open_step(), Some(Step::Action));
        assert!(panel.is_step_open(Step::Action) && shown(Step::Action));
        assert!(!shown(Step::Looks) && !shown(Step::Timing));

        // The user opens another step: the first one closes.
        headers(&panel)[1].emit_clicked();
        stage.settle();
        assert_eq!(panel.open_step(), Some(Step::Looks));
        assert!(shown(Step::Looks) && !shown(Step::Action));

        // And closes it again.
        headers(&panel)[1].emit_clicked();
        stage.settle();
        assert_eq!(panel.open_step(), None);
        assert!(!Step::ALL.into_iter().any(shown));
        assert_eq!(
            *toggles.borrow(),
            [
                (Step::Action, true),
                (Step::Action, false),
                (Step::Looks, true),
                (Step::Looks, false),
            ]
        );
    });
}

#[test]
fn hidden_steps_are_not_shown_and_the_rest_are_renumbered() {
    run_gtk_test(|| {
        let panel = StepPanel::new();
        let toggles = log_toggles(&panel);
        let stage = Stage::new(panel.widget(), 340, 836);
        let numbers = || Step::ALL.map(|step| panel.step_number(step));
        assert_eq!(numbers(), [1, 2, 3]);
        assert_eq!(badge(&panel, 2), "3");

        // An open step that the control does not support closes and goes away.
        panel.set_step_open(Step::Looks, true);
        panel.set_step_visible(Step::Looks, false);
        stage.settle();
        assert!(!panel.is_step_visible(Step::Looks));
        assert!(!headers(&panel)[1].is_mapped());
        assert_eq!(panel.open_step(), None);
        assert_eq!(panel.step_number(Step::Timing), 2);
        assert_eq!(badge(&panel, 2), "2");
        assert_eq!(
            *toggles.borrow(),
            [(Step::Looks, true), (Step::Looks, false)]
        );

        // A hidden step cannot be opened.
        panel.set_step_open(Step::Looks, true);
        assert!(!panel.is_step_open(Step::Looks));
        assert_eq!(toggles.borrow().len(), 2);

        // A window or a background shows only the step it supports.
        panel.set_step_visible(Step::Timing, false);
        panel.set_step_visible(Step::Looks, true);
        panel.set_step_visible(Step::Action, false);
        stage.settle();
        assert_eq!(panel.step_number(Step::Looks), 1);
        assert_eq!(badge(&panel, 1), "1");
        assert!(headers(&panel)[1].is_mapped());
        assert!(!headers(&panel)[0].is_mapped() && !headers(&panel)[2].is_mapped());

        panel.set_step_visible(Step::Action, true);
        panel.set_step_visible(Step::Timing, true);
        assert_eq!(numbers(), [1, 2, 3]);
    });
}

#[test]
fn a_step_shows_its_state_and_one_line_summary() {
    run_gtk_test(|| {
        let panel = StepPanel::new();
        let stage = Stage::new(panel.widget(), 340, 836);
        panel.set_step_summary(Step::Action, "Shortcut Ctrl + Alt + P");
        panel.set_step_state(Step::Action, StepState::Done);
        panel.set_step_state(Step::Looks, StepState::Attention);
        stage.settle();
        assert_eq!(badge(&panel, 0), "object-select-symbolic");
        assert_eq!(badge(&panel, 1), "dialog-warning-symbolic");
        assert_eq!(badge(&panel, 2), "3");
        assert_eq!(panel.step_state(Step::Action), StepState::Done);
        assert_eq!(panel.step_summary(Step::Action), "Shortcut Ctrl + Alt + P");
        let header: gtk::Widget = headers(&panel)[0].clone().upcast();
        let summary = one(&header, "step-summary");
        assert!(summary.is_mapped());
        assert_eq!(text_of(&summary), "Shortcut Ctrl + Alt + P");
        assert_eq!(text_of(&one(&header, "step-title")), "What it does");

        panel.set_step_state(Step::Action, StepState::Todo);
        panel.set_step_summary(Step::Action, "");
        stage.settle();
        assert_eq!(badge(&panel, 0), "1");
        assert!(!summary.is_mapped());
    });
}

#[test]
fn closing_a_step_keeps_the_keyboard_on_its_header() {
    run_gtk_test(|| {
        let panel = StepPanel::new();
        let entry = Entry::new();
        panel.content(Step::Looks).append(&entry);
        let stage = Stage::new(panel.widget(), 340, 836);
        panel.set_step_open(Step::Looks, true);
        stage.settle();
        entry.grab_focus();
        assert!(stage.focus_is_in(&entry));
        panel.set_step_open(Step::Looks, false);
        stage.settle();
        assert_eq!(stage.focus(), Some(headers(&panel)[1].clone().upcast()));
    });
}

#[test]
fn opening_a_step_scrolls_it_into_view_and_leaves_the_focus() {
    run_gtk_test(|| {
        let panel = StepPanel::new();
        panel.set_preview(Some(face().upcast_ref()));
        panel.set_title("Key 1");
        panel.set_events(key_events(), Some("press"));
        panel.content(Step::Action).append(&form(14));
        panel.content(Step::Looks).append(&form(3));
        panel.content(Step::Timing).append(&form(2));
        let remove = Button::with_label("Remove");
        panel.set_footer_widget(FooterSlot::Remove, Some(remove.upcast_ref()));
        let stage = Stage::new(panel.widget(), 340, 480);
        let scroll = one(panel.widget(), "step-scroll");
        remove.grab_focus();
        let row = |step: usize| with_class(panel.widget(), "step")[step].clone();

        // The last step: all of it fits, so all of it shows.
        panel.set_step_open(Step::Timing, true);
        let (area, last) = (scroll.clone(), row(2));
        pump_until("the last step to scroll into view", move || {
            inside(&last, &area) && last.height() > 60
        });
        assert_eq!(stage.focus(), Some(remove.clone().upcast()));

        // A step taller than the panel: its header goes to the top.
        panel.set_step_open(Step::Action, true);
        let (area, first) = (scroll.clone(), row(0));
        pump_until("the tall step to start at the top", move || {
            first.height() > area.height() && span(&first, &area).0.abs() <= 1.0
        });
        assert_eq!(stage.focus(), Some(remove.clone().upcast()));
    });
}

#[test]
fn events_are_segments_that_report_the_users_choice() {
    run_gtk_test(|| {
        let panel = StepPanel::new();
        let chosen = log_events(&panel);
        // Two and three events still fit the narrow column.
        let stage = Stage::new(panel.widget(), PANEL_MIN_WIDTH, 836);
        let segments = || {
            with_class(panel.widget(), "event-segment")
                .into_iter()
                .map(|widget| widget.downcast::<gtk::ToggleButton>().unwrap())
                .collect::<Vec<_>>()
        };
        let checked = || {
            segments()
                .iter()
                .map(|segment| segment.is_active())
                .collect::<Vec<_>>()
        };
        for (events, count) in [(key_events(), 2), (dial_events(), 3)] {
            panel.set_events(events, None);
            stage.settle();
            assert_eq!(panel.events_layout(), EventsLayout::Segments);
            assert_eq!(segments().len(), count);
            assert!(segments().iter().all(|segment| segment.is_mapped()));
        }
        assert_eq!(panel.active_event().as_deref(), Some("press"));
        assert_eq!(checked(), [true, false, false]);
        assert!(chosen.borrow().is_empty(), "loading reports nothing");

        segments()[2].emit_clicked();
        assert_eq!(panel.active_event().as_deref(), Some("ccw"));
        assert_eq!(checked(), [false, false, true]);
        // Choosing the chosen one again keeps it and reports nothing more.
        segments()[2].emit_clicked();
        assert_eq!(checked(), [false, false, true]);
        assert_eq!(*chosen.borrow(), ["ccw"]);

        assert!(panel.set_active_event("cw"));
        assert!(!panel.set_active_event("nothing"));
        assert_eq!(checked(), [false, true, false]);
        assert_eq!(*chosen.borrow(), ["ccw"], "the caller's choice is silent");

        // One event or none: nothing to choose, nothing shown.
        panel.set_events(vec![EventChoice::new("tap", "Tap")], None);
        stage.settle();
        assert_eq!(panel.events_layout(), EventsLayout::Hidden);
        assert!(!segments().iter().any(|segment| segment.is_mapped()));
        assert!(!of_type::<gtk::DropDown>(panel.widget())
            .iter()
            .any(|dropdown| dropdown.is_mapped()));
    });
}

#[test]
fn events_that_do_not_fit_become_a_drop_down() {
    run_gtk_test(|| {
        let panel = StepPanel::new();
        let chosen = log_events(&panel);
        let stage = Stage::new(panel.widget(), 340, 836);
        panel.set_events(gesture_events(), Some("Swipe left"));
        stage.settle();
        assert_eq!(panel.events_layout(), EventsLayout::Dropdown);
        let dropdown = one(panel.widget(), "event-dropdown")
            .downcast::<gtk::DropDown>()
            .unwrap();
        assert!(dropdown.is_mapped());
        assert!(!with_class(panel.widget(), "event-segment")
            .iter()
            .any(|segment| segment.is_mapped()));
        assert_eq!(dropdown.selected(), 2);
        assert!(chosen.borrow().is_empty());

        dropdown.set_selected(5);
        assert_eq!(panel.active_event().as_deref(), Some("Swipe down"));
        assert_eq!(*chosen.borrow(), ["Swipe down"]);

        panel.set_events(key_events(), None);
        stage.settle();
        assert_eq!(panel.events_layout(), EventsLayout::Segments);
        assert!(!dropdown.is_mapped());
        assert_eq!(*chosen.borrow(), ["Swipe down"]);
    });
}

#[test]
fn arrow_keys_move_between_the_segments() {
    run_gtk_test(|| {
        let panel = StepPanel::new();
        let chosen = log_events(&panel);
        panel.set_events(dial_events(), Some("press"));
        let stage = Stage::new(panel.widget(), 340, 836);
        let group = one(panel.widget(), "event-segments");
        let segments = with_class(panel.widget(), "event-segment");
        assert!(press(&group, gtk::gdk::Key::Right));
        assert_eq!(panel.active_event().as_deref(), Some("cw"));
        assert!(stage.focus_is_in(&segments[1]));
        assert!(press(&group, gtk::gdk::Key::End));
        assert!(press(&group, gtk::gdk::Key::Right), "the last one stays");
        assert_eq!(panel.active_event().as_deref(), Some("ccw"));
        assert!(press(&group, gtk::gdk::Key::Home));
        assert!(press(&group, gtk::gdk::Key::Left));
        assert_eq!(panel.active_event().as_deref(), Some("press"));
        assert!(!press(&group, gtk::gdk::Key::a));
        assert_eq!(*chosen.borrow(), ["cw", "ccw", "press"]);
    });
}

#[test]
fn the_footer_stays_visible_at_480_px_and_the_steps_scroll() {
    run_gtk_test(|| {
        let panel = StepPanel::new();
        panel.set_preview(Some(face().upcast_ref()));
        panel.set_title("Key 1");
        panel.set_summary("Press · Shortcut Ctrl + Alt + P");
        panel.set_events(key_events(), None);
        for step in Step::ALL {
            panel.content(step).append(&form(10));
        }
        let buttons = ["Remove", "Undo", "Test action"].map(Button::with_label);
        for (slot, button) in [FooterSlot::Remove, FooterSlot::Undo, FooterSlot::Test]
            .into_iter()
            .zip(&buttons)
        {
            panel.set_footer_widget(slot, Some(button.upcast_ref()));
        }
        panel.set_status("Autosaved", StatusTone::Ok);
        let stage = Stage::new(panel.widget(), 340, 480);
        assert_eq!(stage.0.height(), 480, "the panel does not grow the window");
        // The smallest window is about 437px tall, header included.
        let (minimum, _, _, _) = panel
            .widget()
            .measure(Orientation::Vertical, PANEL_MIN_WIDTH);
        assert!(minimum <= 320, "the panel needs {minimum}px");
        let status = one(panel.widget(), "step-status");
        let scroll = one(panel.widget(), "step-scroll")
            .downcast::<gtk::ScrolledWindow>()
            .unwrap();
        for step in Step::ALL {
            panel.set_step_open(step, true);
            stage.settle();
            let window = stage.0.clone();
            assert!(inside(&status, &window), "status with {step:?} open");
            for button in &buttons {
                assert!(button.is_mapped() && inside(button, &window));
            }
            let adjustment = scroll.vadjustment();
            assert!(adjustment.upper() > adjustment.page_size() + 1.0);
        }
    });
}

#[test]
fn the_footer_holds_the_status_and_the_callers_buttons() {
    run_gtk_test(|| {
        let panel = StepPanel::new();
        let stage = Stage::new(panel.widget(), 340, 836);
        let footer = one(panel.widget(), "step-footer");
        let row = one(panel.widget(), "step-status-row");
        let status = one(panel.widget(), "step-status");
        assert!(!row.is_mapped(), "no status, no status line");
        assert!(of_type::<Button>(&footer).is_empty());

        for (tone, class, icon) in [
            (
                StatusTone::Ok,
                "step-status-ok",
                Some("object-select-symbolic"),
            ),
            (
                StatusTone::Warning,
                "step-status-warning",
                Some("dialog-warning-symbolic"),
            ),
            (
                StatusTone::Error,
                "step-status-error",
                Some("dialog-error-symbolic"),
            ),
            (StatusTone::Neutral, "", None),
        ] {
            panel.set_status("Type a shortcut to save it.", tone);
            stage.settle();
            assert!(row.is_mapped());
            assert_eq!(panel.status(), "Type a shortcut to save it.");
            assert_eq!(text_of(&status), "Type a shortcut to save it.");
            for other in ["step-status-ok", "step-status-warning", "step-status-error"] {
                assert_eq!(row.has_css_class(other), other == class);
            }
            let shown = of_type::<gtk::Image>(&row)
                .into_iter()
                .find(|image| image.is_mapped())
                .and_then(|image| image.icon_name());
            assert_eq!(shown.as_deref(), icon);
        }
        panel.set_status("", StatusTone::Neutral);
        stage.settle();
        assert!(!row.is_mapped());

        let [remove, undo, test] = ["Remove", "Undo", "Test action"].map(Button::with_label);
        panel.set_footer_widget(FooterSlot::Test, Some(test.upcast_ref()));
        panel.set_footer_widget(FooterSlot::Remove, Some(remove.upcast_ref()));
        panel.set_footer_widget(FooterSlot::Undo, Some(undo.upcast_ref()));
        stage.settle();
        let captions: Vec<_> = of_type::<Button>(&footer)
            .iter()
            .filter(|button| button.is_mapped())
            .filter_map(|button| button.label())
            .collect();
        assert_eq!(captions, ["Remove", "Undo", "Test action"]);
        panel.set_footer_widget(FooterSlot::Undo, None);
        stage.settle();
        assert!(!undo.is_mapped() && undo.parent().is_none());
        assert!(remove.is_mapped() && test.is_mapped());
    });
}

#[test]
fn the_callers_widgets_cannot_stretch_the_panels_sections() {
    run_gtk_test(|| {
        let panel = StepPanel::new();
        let preview = face();
        preview.set_vexpand(true);
        panel.set_preview(Some(preview.upcast_ref()));
        let content = form(1);
        content.set_vexpand(true);
        panel.content(Step::Action).append(&content);
        panel.set_step_open(Step::Action, true);
        let stage = Stage::new(panel.widget(), 340, 836);
        for class in ["step-preview", "step-list"] {
            let section = one(panel.widget(), class);
            // The border box: `height()` leaves the section's own padding and border out.
            let drawn = section.compute_bounds(&section).unwrap().height();
            let (_, natural, _, _) = section.measure(Orientation::Vertical, -1);
            assert!(
                drawn <= natural as f32 + 0.5,
                ".{class} is {drawn} tall and needs {natural}"
            );
        }
        drop(stage);
    });
}

#[test]
fn the_footers_buttons_end_the_line_and_wrap_when_they_do_not_fit() {
    run_gtk_test(|| {
        let panel = StepPanel::new();
        let slots = [FooterSlot::Remove, FooterSlot::Undo, FooterSlot::Test];
        let buttons = ["Remove", "Undo", "Test action"].map(Button::with_label);
        for (slot, button) in slots.into_iter().zip(&buttons) {
            panel.set_footer_widget(slot, Some(button.upcast_ref()));
        }
        let stage = Stage::new(panel.widget(), 340, 836);
        let actions = one(panel.widget(), "step-actions");
        let area = |button: &Button| button.compute_bounds(&actions).unwrap();
        let [remove, undo, test] = buttons.each_ref().map(area);
        assert_eq!((remove.y(), undo.y()), (test.y(), test.y()), "one line");
        assert!(remove.x() + remove.width() <= undo.x());
        assert!(undo.x() + undo.width() <= test.x());
        let right = test.x() + test.width();
        assert!((right - actions.width() as f32).abs() <= 1.0, "at the end");
        assert!(undo.x() - (remove.x() + remove.width()) <= 8.0, "together");

        for button in &buttons {
            button.set_label(&format!("{} of this control", button.label().unwrap()));
        }
        stage.settle();
        assert_eq!(panel.widget().width(), PANEL_WIDTH);
        let [remove, _, test] = buttons.each_ref().map(area);
        assert!(test.y() >= remove.y() + remove.height(), "a second line");
        for button in &buttons {
            assert!(button.is_mapped() && inside(button, &stage.0));
            let bounds = area(button);
            assert!(bounds.x() >= -0.5);
            assert!(bounds.x() + bounds.width() <= actions.width() as f32 + 0.5);
        }
    });
}

#[test]
fn the_panel_keeps_the_artboard_width_whatever_the_names_are() {
    run_gtk_test(|| {
        let panel = StepPanel::new();
        let long = "An extraordinarily long name that nobody would ever type ".repeat(3);
        panel.set_preview(Some(face().upcast_ref()));
        panel.set_title(&long);
        panel.set_summary(&long);
        panel.set_status(&long, StatusTone::Warning);
        for step in Step::ALL {
            panel.set_step_summary(step, &long);
        }
        panel.set_events(
            vec![
                EventChoice::new("one", long.clone()),
                EventChoice::new("two", long.clone()),
            ],
            None,
        );
        let picker = ActionPicker::new();
        picker.set_data(PickerData {
            entries: vec![
                PickerEntry::new("long", long.clone(), Group::Plugin(long.clone()))
                    .detail(long.clone()),
            ],
            suggested: vec!["long".into()],
            ..Default::default()
        });
        panel.content(Step::Action).append(picker.widget());
        panel.set_step_open(Step::Action, true);

        // The deck takes spare width; the panel takes its own, and no more.
        let deck = GtkBox::new(Orientation::Vertical, 0);
        deck.set_hexpand(true);
        let body = GtkBox::new(Orientation::Horizontal, 0);
        body.append(&deck);
        body.append(panel.widget());
        let stage = Stage::new(&body, 900, 836);
        assert_eq!(panel.widget().width(), PANEL_WIDTH);
        let (minimum, natural, _, _) = panel.widget().measure(Orientation::Horizontal, -1);
        assert_eq!((minimum, natural), (PANEL_MIN_WIDTH, PANEL_WIDTH));
        assert_eq!(panel.events_layout(), EventsLayout::Dropdown);
        for (class, full) in [
            ("step-caption-title", long.as_str()),
            ("step-caption-summary", long.as_str()),
            ("step-status", long.as_str()),
        ] {
            let tooltip = one(panel.widget(), class).tooltip_text();
            assert_eq!(tooltip.as_deref(), Some(full), ".{class} says it whole");
        }

        let hint = one(panel.widget(), "picker-hint").tooltip_text();
        assert_eq!(
            hint.map(|text| text.to_string()),
            Some(format!("Plugin · {long}")),
            "a row's group hint says it whole"
        );

        // At the smallest window the panel gives up width, never below the artboard's narrow
        // column.
        deck.set_size_request(900 - PANEL_MIN_WIDTH, -1);
        stage.settle();
        assert_eq!(panel.widget().width(), PANEL_MIN_WIDTH);
    });
}

fn category(name: &str) -> Group {
    Group::Category(name.to_owned())
}

/// A little of everything the picker can list.
fn entries() -> PickerData {
    PickerData {
        entries: vec![
            PickerEntry::new("go", "Go to profile or page", category("Basic"))
                .icon(EntryIcon::Named("go-next-symbolic".into())),
            PickerEntry::new("shortcut", "Shortcut", category("Basic")).keywords(["hotkey"]),
            PickerEntry::new("multi", "Multi action", category("System"))
                .disabled("Only a key press or hold can run it."),
            PickerEntry::new("up", "Volume up", category("Multimedia")).subgroup("Output"),
            PickerEntry::new("mic", "Input volume up", category("Multimedia")).subgroup("Input"),
            PickerEntry::new("hello", "Say hello", Group::Plugin("Hello".into())),
            PickerEntry::new("preset", "Volume", Group::DialPresets)
                .detail("Turn: volume · Press: mute"),
        ],
        suggested: vec!["shortcut".into(), "gone".into()],
        recent: vec!["hello".into(), "up".into()],
    }
}

/// A picker over `data` in its own window, and what it reports.
struct Picked {
    picker: ActionPicker,
    stage: Stage,
    chosen: Log<String>,
    cancelled: Rc<Cell<u32>>,
}

impl Picked {
    fn new(data: PickerData) -> Self {
        let picker = ActionPicker::new();
        picker.set_data(data);
        let chosen: Log<String> = Rc::default();
        let sink = chosen.clone();
        picker.connect_chosen(move |id| sink.borrow_mut().push(id.to_owned()));
        let cancelled = Rc::new(Cell::new(0));
        let count = cancelled.clone();
        picker.connect_cancelled(move || count.set(count.get() + 1));
        let stage = Stage::new(picker.widget(), 340, 836);
        Self {
            picker,
            stage,
            chosen,
            cancelled,
        }
    }

    fn list(&self) -> gtk::ListBox {
        of_type::<gtk::ListBox>(self.picker.widget()).remove(0)
    }

    fn search(&self) -> gtk::SearchEntry {
        of_type::<gtk::SearchEntry>(self.picker.widget()).remove(0)
    }

    fn rows(&self) -> Vec<gtk::Widget> {
        with_class(self.picker.widget(), "picker-row")
    }

    /// The headings (in capitals, with a "# " mark) and names, in the order they are listed.
    fn listing(&self) -> Vec<String> {
        tree(self.list().upcast_ref())
            .into_iter()
            .filter_map(|widget| {
                if widget.has_css_class("picker-group") {
                    Some(format!("# {}", text_of(&widget)))
                } else {
                    widget
                        .has_css_class("picker-name")
                        .then(|| text_of(&widget))
                }
            })
            .collect()
    }

    fn active(&self) -> Option<String> {
        let row: gtk::Widget = self.list().selected_row()?.upcast();
        Some(text_of(&one(&row, "picker-name")))
    }

    fn chip(&self, label: &str) -> gtk::ToggleButton {
        with_class(self.picker.widget(), "picker-chip")
            .into_iter()
            .map(|widget| widget.downcast::<gtk::ToggleButton>().unwrap())
            .find(|chip| chip.label().as_deref() == Some(label))
            .unwrap_or_else(|| panic!("no chip {label}"))
    }

    fn key(&self, key: gtk::gdk::Key) -> bool {
        press(&self.search(), key)
    }

    fn mapped(&self, class: &str) -> bool {
        one(self.picker.widget(), class).is_mapped()
    }
}

#[test]
fn entries_are_grouped_after_what_is_suggested_and_recent() {
    run_gtk_test(|| {
        let picked = Picked::new(entries());
        assert_eq!(
            picked.listing(),
            [
                "# SUGGESTED",
                "Shortcut",
                "# RECENT",
                "Say hello",
                "Volume up",
                "# BASIC",
                "Go to profile or page",
                "Shortcut",
                "# SYSTEM",
                "Multi action",
                "# MULTIMEDIA · OUTPUT",
                "Volume up",
                "# MULTIMEDIA · INPUT",
                "Input volume up",
                "# PLUGIN · HELLO",
                "Say hello",
                "# DIAL PRESETS",
                "Volume",
            ]
        );
        let chips: Vec<_> = with_class(picked.picker.widget(), "picker-chip")
            .into_iter()
            .filter_map(|chip| chip.downcast::<gtk::ToggleButton>().unwrap().label())
            .collect();
        assert_eq!(
            chips,
            [
                "All",
                "Basic",
                "System",
                "Multimedia",
                "Plugins",
                "Dial presets"
            ]
        );
        assert!(picked.chip("All").is_active());
        assert!(picked.chosen.borrow().is_empty(), "loading chooses nothing");
    });
}

#[test]
fn chips_narrow_the_list_to_one_kind() {
    run_gtk_test(|| {
        let picked = Picked::new(entries());
        picked.chip("Multimedia").set_active(true);
        assert_eq!(
            picked.listing(),
            [
                "# MULTIMEDIA · OUTPUT",
                "Volume up",
                "# MULTIMEDIA · INPUT",
                "Input volume up"
            ]
        );
        assert!(!picked.chip("All").is_active());
        picked.chip("Plugins").set_active(true);
        assert_eq!(picked.listing(), ["# PLUGIN · HELLO", "Say hello"]);
        picked.chip("Dial presets").set_active(true);
        assert_eq!(picked.listing(), ["# DIAL PRESETS", "Volume"]);

        // The search stays inside the chip.
        picked.chip("Plugins").set_active(true);
        picked.picker.set_query("volume");
        picked.stage.settle();
        assert!(picked.listing().is_empty());
        assert_eq!(
            text_of(&one(picked.picker.widget(), "picker-empty-text")),
            "No action matches “volume” in Plugins."
        );
        picked.picker.reset();
        assert!(picked.chip("All").is_active());
        assert_eq!(picked.picker.query(), "");
        assert_eq!(picked.listing().len(), 18);
    });
}

#[test]
fn the_wheel_moves_through_chips_that_do_not_fit() {
    run_gtk_test(|| {
        let picked = Picked::new(entries());
        let scroll = one(picked.picker.widget(), "picker-chips-scroll")
            .downcast::<gtk::ScrolledWindow>()
            .unwrap();
        let adjustment = scroll.hadjustment();
        assert!(adjustment.upper() > adjustment.page_size() + 1.0);
        let wheel = scroll
            .observe_controllers()
            .snapshot()
            .into_iter()
            .filter_map(|c| c.downcast::<gtk::EventControllerScroll>().ok())
            .find(|c| c.flags() == gtk::EventControllerScrollFlags::VERTICAL)
            .expect("a wheel controller");
        let turn = |dy: f64| wheel.emit_by_name::<bool>("scroll", &[&0.0f64, &dy]);
        assert!(turn(1.0));
        assert!(adjustment.value() > 0.0);
        assert!(turn(-1.0));
        assert_eq!(adjustment.value(), 0.0);
        // At either end the wheel is left to the panel's own scroller.
        assert!(!turn(-1.0));
        adjustment.set_value(adjustment.upper());
        assert!(!turn(1.0));
    });
}

#[test]
fn an_entrys_icon_takes_the_tone_of_its_family() {
    run_gtk_test(|| {
        let tones = [
            (EntryTone::Default, None),
            (EntryTone::Media, Some("picker-tone-media")),
            (EntryTone::System, Some("picker-tone-system")),
            (EntryTone::Obs, Some("picker-tone-obs")),
            (EntryTone::Device, Some("picker-tone-device")),
        ];
        let picked = Picked::new(PickerData {
            entries: tones
                .iter()
                .enumerate()
                .map(|(index, (tone, _))| {
                    let id = format!("t{index}");
                    PickerEntry::new(id.clone(), id, category("Basic"))
                        .icon(EntryIcon::Widget(Rc::new(|| {
                            Label::new(Some("*")).upcast()
                        })))
                        .tone(*tone)
                })
                .collect(),
            ..Default::default()
        });
        for (row, (_, class)) in picked.rows().iter().zip(tones) {
            let icon = one(row, "picker-icon");
            assert!(icon.first_child().is_some(), "the caller's widget");
            for (_, other) in tones {
                let Some(other) = other else { continue };
                assert_eq!(icon.has_css_class(other), Some(other) == class);
            }
        }
    });
}

#[test]
fn search_ranks_what_it_finds_and_says_when_nothing_matches() {
    run_gtk_test(|| {
        let picked = Picked::new(entries());
        // Names first, then what only the group, detail or keywords mention.
        picked.picker.set_query("volume");
        assert_eq!(
            picked.listing(),
            ["# RESULTS", "Volume up", "Input volume up", "Volume"]
        );
        picked.picker.set_query("VOLUME UP");
        assert_eq!(
            picked.listing(),
            ["# RESULTS", "Volume up", "Input volume up"]
        );
        picked.picker.set_query("hotkey");
        assert_eq!(picked.listing(), ["# RESULTS", "Shortcut"]);
        picked.picker.set_query("hello");
        assert_eq!(picked.listing(), ["# RESULTS", "Say hello"]);

        picked.picker.set_query("zzz");
        picked.stage.settle();
        assert!(picked.listing().is_empty());
        assert!(picked.mapped("picker-empty"));
        assert!(!picked.mapped("picker-scroll"));
        assert_eq!(
            text_of(&one(picked.picker.widget(), "picker-empty-text")),
            "No action matches “zzz”."
        );
        assert!(picked.key(gtk::gdk::Key::Return), "Enter does nothing here");
        assert!(picked.chosen.borrow().is_empty());

        one(picked.picker.widget(), "picker-clear")
            .downcast::<Button>()
            .unwrap()
            .emit_clicked();
        picked.stage.settle();
        assert_eq!(picked.picker.query(), "");
        assert!(!picked.mapped("picker-empty"));
        assert_eq!(picked.listing().len(), 18);
        assert!(picked.stage.focus_is_in(&picked.search()));
    });
}

#[test]
fn the_keyboard_walks_the_list_and_chooses_once() {
    run_gtk_test(|| {
        let picked = Picked::new(entries());
        use gtk::gdk::Key;
        picked.picker.focus_search();
        picked.picker.set_query("volume");
        assert_eq!(picked.active().as_deref(), Some("Volume up"));
        assert!(picked.key(Key::Down));
        assert_eq!(picked.active().as_deref(), Some("Input volume up"));
        assert!(picked.key(Key::Down));
        assert!(picked.key(Key::Down), "the last row stays active");
        assert_eq!(picked.active().as_deref(), Some("Volume"));
        assert!(picked.key(Key::Up));
        assert!(picked.stage.focus_is_in(&picked.search()));
        assert!(picked.key(Key::Return));
        assert_eq!(*picked.chosen.borrow(), ["mic"]);

        // The pointer chooses too, once per click.
        picked.rows()[0].activate();
        assert_eq!(*picked.chosen.borrow(), ["mic", "up"]);

        // Escape clears the search, then reports a cancel.
        assert!(picked.key(Key::Escape));
        assert_eq!(picked.picker.query(), "");
        assert_eq!(picked.cancelled.get(), 0);
        assert!(picked.key(Key::Escape));
        assert_eq!(picked.cancelled.get(), 1);
        assert_eq!(*picked.chosen.borrow(), ["mic", "up"]);
        assert!(!picked.key(Key::a), "letters go to the search");
    });
}

#[test]
fn the_caller_may_replace_the_list_from_inside_a_choice() {
    run_gtk_test(|| {
        let picked = Picked::new(entries());
        let picker = picked.picker.clone();
        picked.picker.connect_chosen(move |_| {
            picker.reset();
            picker.set_data(many(3));
        });
        picked.rows()[0].activate();
        picked.stage.settle();
        assert_eq!(*picked.chosen.borrow(), ["shortcut"]);
        assert_eq!(picked.rows().len(), 3);
    });
}

#[test]
fn a_disabled_entry_says_why_and_is_never_chosen() {
    run_gtk_test(|| {
        let picked = Picked::new(entries());
        picked.picker.set_query("multi action");
        let row = picked.rows()[0].clone();
        let detail = one(&row, "picker-reason");
        assert!(detail.is_mapped());
        assert_eq!(text_of(&detail), "Only a key press or hold can run it.");
        assert!(row.has_css_class("picker-disabled"));
        let notice = one(picked.picker.widget(), "picker-notice");
        assert!(!notice.is_visible());

        assert!(picked.key(gtk::gdk::Key::Return));
        assert!(picked.chosen.borrow().is_empty());
        assert!(notice.is_visible());
        assert_eq!(
            text_of(&notice),
            "Multi action: Only a key press or hold can run it."
        );
        picked.picker.set_query("shortcut");
        assert!(!notice.is_visible(), "the notice goes with its row");
        picked.picker.set_query("multi action");
        picked.rows()[0].activate();
        assert!(picked.chosen.borrow().is_empty());
        assert!(one(picked.picker.widget(), "picker-notice").is_visible());
    });
}

#[test]
fn rows_can_be_dragged_only_through_the_callers_provider() {
    run_gtk_test(|| {
        let picked = Picked::new(entries());
        let drag = |row: &gtk::Widget| {
            row.observe_controllers()
                .snapshot()
                .into_iter()
                .find_map(|controller| controller.downcast::<gtk::DragSource>().ok())
                .expect("a drag source")
                .emit_by_name::<Option<gtk::gdk::ContentProvider>>("prepare", &[&0.0f64, &0.0f64])
        };
        let grips = || {
            with_class(picked.picker.widget(), "picker-grip")
                .iter()
                .filter(|grip| grip.is_visible())
                .count()
        };
        picked.picker.set_query("volume up");
        assert!(drag(&picked.rows()[0]).is_none());
        assert_eq!(grips(), 0);

        let asked: Log<String> = Rc::default();
        let sink = asked.clone();
        picked.picker.set_drag_provider(Some(Rc::new(move |id| {
            sink.borrow_mut().push(id.to_owned());
            Some(gtk::gdk::ContentProvider::for_value(&id.to_value()))
        })));
        assert_eq!(grips(), 2);
        assert!(drag(&picked.rows()[0]).is_some());
        assert_eq!(*asked.borrow(), ["up"]);

        picked.picker.set_query("multi action");
        assert_eq!(grips(), 0);
        assert!(drag(&picked.rows()[0]).is_none());
        assert_eq!(*asked.borrow(), ["up"], "a disabled row is not asked for");

        picked.picker.set_drag_provider(None);
        picked.picker.set_query("volume up");
        assert_eq!(grips(), 0);
        assert!(drag(&picked.rows()[0]).is_none());
        assert!(picked.chosen.borrow().is_empty());
    });
}

fn many(count: usize) -> PickerData {
    PickerData {
        entries: (0..count)
            .map(|index| {
                let group = if index < count / 2 { "Basic" } else { "System" };
                PickerEntry::new(
                    format!("id{index}"),
                    format!("Action number {index}"),
                    category(group),
                )
            })
            .collect(),
        ..Default::default()
    }
}

#[test]
fn a_list_of_150_entries_stays_bounded_and_follows_the_keyboard() {
    run_gtk_test(|| {
        let picked = Picked::new(many(150));
        let scroll = one(picked.picker.widget(), "picker-scroll");
        assert_eq!(picked.rows().len(), 150);
        assert!(scroll.height() <= PICKER_LIST_HEIGHT + 2);
        assert!(scroll.height() >= PICKER_LIST_HEIGHT - 2);
        use gtk::gdk::Key;
        for _ in 0..30 {
            picked.key(Key::Down);
        }
        for _ in 0..10 {
            picked.key(Key::Page_Down);
        }
        picked.stage.settle();
        assert_eq!(picked.active().as_deref(), Some("Action number 80"));
        let row = picked.list().selected_row().unwrap();
        assert!(inside(&row, &scroll), "the active row is in view");
        for _ in 0..40 {
            picked.key(Key::Page_Up);
        }
        picked.stage.settle();
        let first = picked.list().selected_row().unwrap();
        assert!(inside(&first, &scroll));
        assert!(
            inside(
                &one(picked.picker.widget(), "picker-list")
                    .first_child()
                    .unwrap(),
                &scroll
            ),
            "with the heading of the first section"
        );
        picked.key(Key::Down);
        picked.key(Key::Return);
        assert_eq!(*picked.chosen.borrow(), ["id1"]);
    });
}

#[test]
fn a_short_panel_does_not_squeeze_the_pickers_list() {
    run_gtk_test(|| {
        let panel = StepPanel::new();
        panel.set_preview(Some(face().upcast_ref()));
        panel.set_title("Key 1");
        panel.set_events(key_events(), None);
        let picker = ActionPicker::new();
        picker.set_data(many(150));
        panel.content(Step::Action).append(picker.widget());
        panel.set_step_open(Step::Action, true);
        let stage = Stage::new(panel.widget(), 340, 480);
        let scroll = one(picker.widget(), "picker-scroll");
        assert!(
            scroll.height() >= PICKER_LIST_HEIGHT - 2,
            "the list keeps its height ({}) and the panel scrolls",
            scroll.height()
        );
        assert_eq!(stage.0.height(), 480);
    });
}

#[test]
fn the_parts_carry_accessible_roles() {
    run_gtk_test(|| {
        use gtk::AccessibleRole as Role;
        let panel = StepPanel::new();
        panel.set_events(key_events(), None);
        let picker = ActionPicker::new();
        picker.set_data(entries());
        panel.content(Step::Action).append(picker.widget());
        let role = |class: &str| one(panel.widget(), class).accessible_role();
        assert_eq!(role("step-panel"), Role::Group);
        assert_eq!(role("step-caption-title"), Role::Heading);
        assert_eq!(role("event-segments"), Role::RadioGroup);
        assert_eq!(role("step-status"), Role::Status);
        assert_eq!(role("step-actions"), Role::Toolbar);
        assert_eq!(role("picker-list"), Role::ListBox);
        assert_eq!(role("picker-chips"), Role::RadioGroup);
        assert_eq!(role("picker-notice"), Role::Status);
        let all = |class: &str, expected: Role| {
            let found = with_class(panel.widget(), class);
            assert!(!found.is_empty(), ".{class}");
            assert!(found.iter().all(|w| w.accessible_role() == expected));
        };
        all("event-segment", Role::Radio);
        all("picker-chip", Role::Radio);
        all("picker-row", Role::Option);
        all("picker-group", Role::Heading);
    });
}

/// The picker's entries as wiring would build them: the library's own categories, names, icons
/// and tones, then a plugin and the dial presets.
fn library_entries(dial: bool) -> PickerData {
    use crate::feature_editor::choice::Choice;
    let icon = |icon: BindingIcon| {
        EntryIcon::Widget(Rc::new(move || {
            crate::binding_icon::binding_icon(icon).upcast()
        }))
    };
    let mut entries: Vec<PickerEntry> = [
        "Go to profile or page",
        "Run command",
        "Open application",
        "Shortcut",
        "Send named event",
    ]
    .into_iter()
    .enumerate()
    .map(|(index, name)| {
        PickerEntry::new(name, name, category("Basic"))
            .icon(icon(BindingIcon::for_action_type(index as u32)))
    })
    .collect();
    let families = [
        ("System", EntryTone::System),
        ("Multimedia", EntryTone::Media),
        ("Organization", EntryTone::Default),
        ("Device", EntryTone::Device),
        ("OBS", EntryTone::Obs),
    ];
    for (number, (family, tone)) in families.into_iter().enumerate() {
        for choice in Choice::ALL
            .into_iter()
            .filter(|choice| choice.category() == number as u32)
        {
            let mut entry = PickerEntry::new(choice.label(), choice.label(), category(family))
                .icon(icon(choice.binding_icon()))
                .tone(tone);
            if !dial && choice.label() == "Alternate shortcuts" {
                entry = entry.disabled("Only a dial can use this.");
            }
            entries.push(entry);
        }
    }
    entries.push(
        PickerEntry::new(
            "hello",
            "Say hello to whoever is watching the stream right now",
            Group::Plugin("Hello".into()),
        )
        .icon(icon(BindingIcon::Plugin)),
    );
    let presets = [
        ("Volume", "Turn: volume · Press: mute"),
        ("Microphone", "Turn: input volume · Press: mute microphone"),
    ]
    .map(|(name, summary)| {
        PickerEntry::new(format!("preset:{name}"), name, Group::DialPresets)
            .detail(summary)
            .icon(icon(BindingIcon::for_action_type(3)))
    });
    if dial {
        entries.splice(0..0, presets);
    }
    PickerData {
        entries,
        suggested: vec!["Shortcut".into(), "Run command".into()],
        recent: vec!["Mute".into()],
    }
}

/// A large preview of a key, as the window would copy it from the deck.
fn key_face(icon: BindingIcon, caption: &str) -> gtk::Widget {
    let glyph = crate::binding_icon::binding_icon(icon);
    glyph.set_content_width(48);
    glyph.set_content_height(48);
    let column = GtkBox::new(Orientation::Vertical, 6);
    column.set_valign(gtk::Align::Center);
    column.append(&glyph);
    let label = Label::new(Some(caption));
    label.add_css_class("control-tile");
    column.append(&label);
    let face = GtkBox::new(Orientation::Vertical, 0);
    face.set_size_request(112, 112);
    face.set_valign(gtk::Align::Center);
    face.add_css_class("key-surface");
    column.set_vexpand(true);
    column.set_hexpand(true);
    face.append(&column);
    face.upcast()
}

/// A panel as the wired window would fill it for one control, with its footer.
fn filled_panel() -> (StepPanel, [Button; 3]) {
    let panel = StepPanel::new();
    let remove = Button::with_label("Remove");
    remove.add_css_class("flat");
    remove.add_css_class("destructive-action");
    let undo = Button::with_label("Undo");
    undo.add_css_class("flat");
    let test = Button::with_label("Test action");
    let buttons = [remove, undo, test];
    for (slot, button) in [FooterSlot::Remove, FooterSlot::Undo, FooterSlot::Test]
        .into_iter()
        .zip(&buttons)
    {
        panel.set_footer_widget(slot, Some(button.upcast_ref()));
    }
    panel.set_status("Autosaved", StatusTone::Ok);
    (panel, buttons)
}

fn heading(panel: &StepPanel, control: &str, summary: &str) {
    panel.set_title(control);
    panel.set_summary(summary);
}

#[test]
fn step_panel_captures_when_a_qa_directory_is_set() {
    if std::env::var_os("STREAMDECK_STEPS_QA_DIR").is_none() {
        return;
    }
    run_gtk_test(|| {
        let directory =
            std::path::PathBuf::from(std::env::var_os("STREAMDECK_STEPS_QA_DIR").unwrap());
        std::fs::create_dir_all(&directory).unwrap();
        crate::app_icon::register().unwrap();
        let settings = gtk::Settings::default().unwrap();
        for (theme_suffix, theme, dark) in
            [("dark", "Adwaita-dark", true), ("light", "Adwaita", false)]
        {
            settings.set_gtk_theme_name(Some(theme));
            settings.set_gtk_application_prefer_dark_theme(dark);
            let shot = |panel: &StepPanel, name: &str, width: i32, height: i32| {
                let stage = Stage::new(panel.widget(), width, height);
                // Let an opened step finish scrolling into view.
                for _ in 0..3 {
                    stage.settle();
                }
                super::documentation_screenshots::save(
                    &directory,
                    stage.0.upcast_ref(),
                    &format!("{name}-{theme_suffix}"),
                );
                stage.0.set_child(None::<&gtk::Widget>);
            };

            // An empty key: step 1 with the inline picker.
            let (panel, buttons) = filled_panel();
            panel.set_preview(Some(&key_face(BindingIcon::Generic, "Key 1")));
            heading(&panel, "Key 1", "Press · not assigned");
            panel.set_events(key_events(), None);
            let picker = ActionPicker::new();
            picker.set_data(library_entries(false));
            picker.set_placeholder("Search actions for Key 1");
            picker.set_drag_provider(Some(Rc::new(|_| None)));
            panel.content(Step::Action).append(picker.widget());
            panel.set_step_summary(Step::Action, "Not chosen yet");
            panel.set_step_summary(Step::Looks, "No text or picture yet");
            panel.set_step_summary(Step::Timing, "Press");
            panel.set_step_open(Step::Action, true);
            buttons[0].set_sensitive(false);
            buttons[1].set_sensitive(false);
            buttons[2].set_sensitive(false);
            shot(&panel, "1-key-picker", 340, 836);
            picker.set_query("vol");
            shot(&panel, "2-key-search", 340, 836);
            picker.set_query("teleport");
            shot(&panel, "3-key-no-match", 340, 836);
            picker.set_query("alternate");
            picker.widget().first_child().unwrap().grab_focus();
            shot(&panel, "4-key-disabled", 340, 836);
            // The smallest window the panels allow leaves about this much.
            picker.reset();
            let stage = Stage::new(panel.widget(), 318, 437);
            panel.set_step_open(Step::Action, false);
            panel.set_step_open(Step::Action, true);
            for _ in 0..6 {
                stage.settle();
            }
            super::documentation_screenshots::save(
                &directory,
                stage.0.upcast_ref(),
                &format!("5-key-picker-narrow-{theme_suffix}"),
            );
            stage.0.set_child(None::<&gtk::Widget>);

            // A key with its action: the caller's own form, then the look of the key.
            let (panel, _) = filled_panel();
            panel.set_preview(Some(&key_face(BindingIcon::for_action_type(3), "Play")));
            heading(&panel, "Key 1", "Press · Shortcut Ctrl + Alt + P");
            panel.set_events(key_events(), None);
            let text = Entry::new();
            text.set_text("Play");
            let looks = panel.content(Step::Looks);
            looks.append(&labeled("Button text", &text));
            let picture = GtkBox::new(Orientation::Horizontal, 8);
            picture.append(&Button::with_label("Image…"));
            let clear = Button::with_label("Clear image");
            clear.set_sensitive(false);
            picture.append(&clear);
            looks.append(&picture);
            looks.append(&CheckButton::with_label("Show live information on the key"));
            panel.set_step_summary(Step::Action, "Shortcut Ctrl + Alt + P");
            panel.set_step_state(Step::Action, StepState::Done);
            panel.set_step_summary(Step::Looks, "Text “Play”");
            panel.set_step_state(Step::Looks, StepState::Done);
            panel.set_step_summary(Step::Timing, "Press");
            panel.set_step_state(Step::Timing, StepState::Done);
            panel.set_step_open(Step::Looks, true);
            shot(&panel, "6-key-looks", 340, 836);

            // A dial: three events, no "How it looks", a missing value.
            let (panel, _) = filled_panel();
            panel.set_preview(Some(&key_face(BindingIcon::Brightness, "Dial 2")));
            heading(&panel, "Dial 2", "Turn right · not assigned");
            panel.set_events(dial_events(), Some("cw"));
            panel.set_step_visible(Step::Looks, false);
            let picker = ActionPicker::new();
            picker.set_data(library_entries(true));
            picker.set_placeholder("Search actions for Dial 2");
            panel.content(Step::Action).append(picker.widget());
            panel.set_step_summary(Step::Action, "Not chosen yet");
            panel.set_step_state(Step::Action, StepState::Attention);
            panel.set_step_summary(Step::Timing, "Clockwise");
            panel.set_status(
                "Choose an action to save it. The previous one stays active.",
                StatusTone::Warning,
            );
            panel.set_step_open(Step::Action, true);
            shot(&panel, "7-dial-presets", 340, 836);

            // A touch section: more gestures than segments fit.
            let (panel, _) = filled_panel();
            panel.set_preview(Some(&key_face(BindingIcon::PlayPause, "Section 4")));
            heading(&panel, "Touch section 4", "Tap · Play / pause");
            panel.set_events(gesture_events(), Some("Tap"));
            panel.set_step_summary(Step::Action, "Play / pause");
            panel.set_step_state(Step::Action, StepState::Done);
            panel.set_step_summary(Step::Looks, "Live: built-in information");
            panel.set_step_summary(Step::Timing, "Tap");
            let timing = panel.content(Step::Timing);
            timing.append(&CheckButton::with_label("Return to a page afterwards"));
            panel.set_step_open(Step::Timing, true);
            shot(&panel, "8-section-gestures", 340, 836);
        }
    });
}

/// What one turn of the wheel over `widget` reaches: the scroll controllers from the window down
/// to it (capture), then from it up, until one takes the turn.
fn wheel(widget: &gtk::Widget, turn: f64) {
    let mut chain = vec![widget.clone()];
    while let Some(parent) = chain.last().and_then(|widget| widget.parent()) {
        chain.push(parent);
    }
    let capture = chain.iter().rev().map(|widget| (widget, true));
    let bubble = chain.iter().map(|widget| (widget, false));
    for (widget, capturing) in capture.chain(bubble) {
        let listed = widget.observe_controllers();
        let taken = (0..listed.n_items())
            .filter_map(|index| {
                listed
                    .item(index)
                    .and_downcast::<gtk::EventControllerScroll>()
            })
            .filter(|controller| {
                (controller.propagation_phase() == gtk::PropagationPhase::Capture) == capturing
            })
            .any(|controller| controller.emit_by_name::<bool>("scroll", &[&0.0f64, &turn]));
        if taken {
            return;
        }
    }
}

#[test]
fn the_wheel_over_the_pinned_preview_scrolls_the_steps() {
    run_gtk_test(|| {
        let panel = StepPanel::new();
        let face = Label::new(Some("face"));
        panel.set_preview(Some(face.upcast_ref()));
        let tall = GtkBox::new(Orientation::Vertical, 0);
        tall.set_size_request(-1, 900);
        panel.content(Step::Action).append(&tall);
        // A tall window: the preview stands above the scroller.
        let stage = Stage::new(panel.widget(), 340, 700);
        let pinned = |widget: &Label| {
            std::iter::successors(widget.parent(), |parent| parent.parent())
                .any(|parent| parent.has_css_class("step-pin"))
        };
        {
            let face = face.clone();
            pump_until("the preview to stand above", move || pinned(&face));
        }
        panel.set_step_open(Step::Action, true);
        stage.settle();
        let steps = one(panel.widget(), "step-scroll")
            .downcast::<gtk::ScrolledWindow>()
            .unwrap();
        let place = steps.vadjustment();
        {
            let place = place.clone();
            pump_until("the steps to overflow", move || {
                place.upper() > place.page_size() + 1.0
            });
        }
        stage.settle();
        place.set_value(0.0);
        wheel(face.upcast_ref(), 1.0);
        assert!(
            place.value() > 0.0,
            "the wheel over the preview scrolls the steps"
        );
        wheel(face.upcast_ref(), -50.0);
        assert_eq!(place.value(), 0.0, "and back, never past the top");
    });
}
