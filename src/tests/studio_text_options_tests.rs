//! Step 2's text controls (`studio::text_options`), built alone in a test window and checked
//! through what they show and what they report.
use super::accessible_name::assert_label;
use super::*;
use crate::studio::steps::{Step, StepPanel, PANEL_MIN_WIDTH};
use crate::studio::text_options::{EditKind, TextOptions};
use gtk::glib::translate::IntoGlib;
use gtk::{gdk, ToggleButton};
use sdeck_plus::button_text::{
    ButtonText, HorizontalAlignment, TextOrientation, VerticalAlignment,
};
use sdeck_plus::device_model::{DeviceModel, MINI, PLUS};
use std::time::Instant;

const POSITION: &str = "text-options-position";
const ALIGNMENT: &str = "text-options-alignment";
const ORIENTATION: &str = "text-options-orientation";
const ROTATED: &str = "Vertical text, rotated 90 degrees clockwise";
const REASON: &str = "Type some text to set its position and style.";
const SIZE_ERROR: &str = "Size must be from 6 to 120 px";
const TEXT_ERROR: &str = "Text is too long (2048 bytes at most)";
const OVERFLOW: &str = "Text does not fit; try a smaller size";
/// What the step body leaves a form at the panel's narrow width (see `ui.css`, `.step-body`).
const FORM_WIDTH: i32 = 266;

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

    fn focus_is_in(&self, widget: &impl IsA<gtk::Widget>) -> bool {
        gtk::prelude::GtkWindowExt::focus(&self.0)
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

fn one(root: &gtk::Widget, class: &str) -> gtk::Widget {
    let mut found: Vec<gtk::Widget> = tree(root)
        .into_iter()
        .filter(|widget| widget.has_css_class(class))
        .collect();
    assert_eq!(found.len(), 1, "exactly one .{class}");
    found.remove(0)
}

fn of_type<T: IsA<gtk::Widget>>(root: &gtk::Widget) -> Vec<T> {
    tree(root)
        .into_iter()
        .filter_map(|widget| widget.downcast::<T>().ok())
        .collect()
}

/// What names a segment: its caption, or the tooltip of one drawn as an icon.
fn caption(button: &ToggleButton) -> String {
    button
        .label()
        .or_else(|| button.tooltip_text())
        .expect("a segment is named")
        .to_string()
}

fn key_on(
    widget: &impl IsA<gtk::Widget>,
    controller: &str,
    key: gdk::Key,
    modifiers: gdk::ModifierType,
) -> bool {
    widget
        .as_ref()
        .observe_controllers()
        .snapshot()
        .into_iter()
        .filter_map(|item| item.downcast::<gtk::EventControllerKey>().ok())
        .find(|item| item.name().as_deref() == Some(controller))
        .unwrap_or_else(|| panic!("no key controller {controller}"))
        .emit_by_name::<bool>("key-pressed", &[&key.into_glib(), &0u32, &modifiers])
}

/// What the component reported, in order.
#[derive(Clone, Debug, PartialEq)]
enum Report {
    Choice(ButtonText),
    Typing(ButtonText),
    Finished,
}

struct Form {
    stage: Stage,
    options: TextOptions,
    /// Somewhere else for the keyboard focus to go.
    elsewhere: Button,
    reports: Rc<RefCell<Vec<Report>>>,
}

impl Form {
    fn new() -> Self {
        Self::of(&PLUS)
    }

    fn of(model: &'static DeviceModel) -> Self {
        let options = TextOptions::new(model);
        let reports = Rc::new(RefCell::new(Vec::new()));
        let log = reports.clone();
        options.connect_edited(move |value, kind| {
            log.borrow_mut().push(match kind {
                EditKind::Choice => Report::Choice(value.clone()),
                EditKind::Typing => Report::Typing(value.clone()),
            });
        });
        let log = reports.clone();
        options.connect_typing_finished(move || log.borrow_mut().push(Report::Finished));
        let column = GtkBox::new(Orientation::Vertical, 8);
        column.append(options.widget());
        let elsewhere = Button::with_label("Elsewhere");
        column.append(&elsewhere);
        let stage = Stage::new(&column, FORM_WIDTH, 800);
        Self {
            stage,
            options,
            elsewhere,
            reports,
        }
    }

    fn take(&self) -> Vec<Report> {
        std::mem::take(&mut *self.reports.borrow_mut())
    }

    fn part(&self, class: &str) -> gtk::Widget {
        one(self.options.widget(), class)
    }

    fn input(&self) -> TextView {
        self.part("text-options-input")
            .downcast()
            .expect("a text view")
    }

    fn text(&self) -> String {
        let buffer = self.input().buffer();
        buffer
            .text(&buffer.start_iter(), &buffer.end_iter(), true)
            .to_string()
    }

    /// Types `text` at the cursor, as the user does.
    fn type_text(&self, text: &str) {
        self.input().buffer().insert_at_cursor(text);
    }

    /// Deletes the last `count` characters, or all of them.
    fn erase(&self, count: Option<i32>) {
        let buffer = self.input().buffer();
        let mut end = buffer.end_iter();
        let mut start = match count {
            Some(count) => {
                let mut start = buffer.end_iter();
                start.backward_chars(count);
                start
            }
            None => buffer.start_iter(),
        };
        buffer.delete(&mut start, &mut end);
    }

    fn size(&self) -> Entry {
        self.part("text-options-size").downcast().expect("an entry")
    }

    fn button(&self, class: &str) -> Button {
        self.part(class).downcast().expect("a button")
    }

    fn label(&self, class: &str) -> Label {
        self.part(class).downcast().expect("a label")
    }

    fn segments(&self, group: &str) -> Vec<ToggleButton> {
        of_type(&self.part(group))
    }

    fn segment(&self, group: &str, name: &str) -> ToggleButton {
        self.segments(group)
            .into_iter()
            .find(|button| caption(button) == name)
            .unwrap_or_else(|| panic!("no segment {name} in {group}"))
    }

    /// The names of the chosen segments of a group (always exactly one).
    fn chosen(&self, group: &str) -> Vec<String> {
        self.segments(group)
            .iter()
            .filter(|button| button.is_active())
            .map(caption)
            .collect()
    }

    /// The names of the segments the keyboard can stop at.
    fn tab_stops(&self, group: &str) -> Vec<String> {
        self.segments(group)
            .iter()
            .filter(|button| button.can_focus())
            .map(caption)
            .collect()
    }

    fn font_button(&self) -> gtk::MenuButton {
        self.part("text-options-font")
            .downcast()
            .expect("a menu button")
    }

    fn font_name(&self) -> String {
        self.label("text-options-font-name").text().to_string()
    }
}

/// Every option differs from the default.
fn rich() -> ButtonText {
    ButtonText {
        text: "Go\nlive".into(),
        font_family: "Serif".into(),
        font_size: 40,
        orientation: TextOrientation::Vertical,
        horizontal_alignment: HorizontalAlignment::Right,
        vertical_alignment: VerticalAlignment::Bottom,
    }
}

fn plain(text: &str) -> ButtonText {
    ButtonText {
        text: text.into(),
        ..ButtonText::default()
    }
}

fn with(mut value: ButtonText, change: impl FnOnce(&mut ButtonText)) -> ButtonText {
    change(&mut value);
    value
}

fn assert_shows(form: &Form, value: &ButtonText) {
    assert_eq!(form.text(), value.text);
    assert_eq!(
        form.chosen(POSITION),
        [match value.vertical_alignment {
            VerticalAlignment::Top => "Top",
            VerticalAlignment::Center => "Middle",
            VerticalAlignment::Bottom => "Bottom",
        }]
    );
    assert_eq!(
        form.chosen(ALIGNMENT),
        [match value.horizontal_alignment {
            HorizontalAlignment::Left => "Align left",
            HorizontalAlignment::Center => "Align center",
            HorizontalAlignment::Right => "Align right",
        }]
    );
    assert_eq!(
        form.chosen(ORIENTATION),
        [match value.orientation {
            TextOrientation::Horizontal => "Horizontal text",
            TextOrientation::Vertical => ROTATED,
        }]
    );
    assert_eq!(form.font_name(), value.font_family);
    assert_eq!(form.size().text(), value.font_size.to_string());
    assert_eq!(form.options.value().as_ref(), Some(value));
}

/// Whether assistive technology is told that `field` is wrong, with words that say why.
fn assert_invalid(field: &impl IsA<gtk::Accessible>, invalid: bool) {
    assert_eq!(
        gtk::test_accessible_has_state(field, gtk::AccessibleState::Invalid),
        invalid,
        "invalid state"
    );
}

fn is_described(field: &impl IsA<gtk::Accessible>) -> bool {
    gtk::test_accessible_has_relation(field, gtk::AccessibleRelation::DescribedBy)
}

/// Every control of the style options, which are disabled together.
fn assert_options_enabled(form: &Form, enabled: bool) {
    let mut controls: Vec<gtk::Widget> = [POSITION, ALIGNMENT, ORIENTATION]
        .into_iter()
        .flat_map(|group| form.segments(group))
        .map(|button| button.upcast())
        .collect();
    controls.push(form.font_button().upcast());
    controls.push(form.size().upcast());
    controls.push(form.part("text-options-smaller"));
    controls.push(form.part("text-options-larger"));
    for control in controls {
        assert_eq!(control.is_sensitive(), enabled, "{control:?}");
        assert!(control.is_mapped(), "options stay in sight: {control:?}");
    }
    assert_eq!(form.label("text-options-reason").is_mapped(), !enabled);
    assert!(form.input().is_sensitive(), "the text can always be typed");
}

#[test]
fn show_loads_every_option_and_reports_nothing() {
    run_gtk_test(|| {
        let form = Form::new();
        // Before anything is shown: the defaults of a key without text.
        assert_eq!(form.options.value(), Some(ButtonText::default()));
        assert_options_enabled(&form, false);

        form.options.show(Some(&rich()));
        form.stage.settle();
        assert_shows(&form, &rich());
        assert_options_enabled(&form, true);
        assert!(form.button("text-options-remove").is_mapped());
        assert!(
            !form.input().buffer().can_undo(),
            "no undo back into another control's text"
        );

        let other = with(plain("Mute"), |text| {
            text.font_size = 12;
            text.vertical_alignment = VerticalAlignment::Top;
            text.horizontal_alignment = HorizontalAlignment::Left;
        });
        form.options.show(Some(&other));
        assert_shows(&form, &other);

        form.options.show(None);
        form.stage.settle();
        assert_shows(&form, &ButtonText::default());
        assert_options_enabled(&form, false);
        assert_eq!(form.label("text-options-reason").text(), REASON);
        assert!(!form.button("text-options-remove").is_mapped());
        assert_eq!(form.take(), []);
    });
}

#[test]
fn a_choice_is_reported_at_once_with_every_other_option_kept() {
    run_gtk_test(|| {
        let form = Form::new();
        form.options.show(Some(&rich()));
        let mut expected = rich();
        for (name, vertical) in [
            ("Top", VerticalAlignment::Top),
            ("Middle", VerticalAlignment::Center),
            ("Bottom", VerticalAlignment::Bottom),
        ] {
            form.segment(POSITION, name).emit_clicked();
            expected.vertical_alignment = vertical;
            assert_eq!(form.take(), [Report::Choice(expected.clone())]);
            assert_eq!(form.chosen(POSITION), [name]);
        }
        for (name, horizontal) in [
            ("Align left", HorizontalAlignment::Left),
            ("Align center", HorizontalAlignment::Center),
            ("Align right", HorizontalAlignment::Right),
        ] {
            form.segment(ALIGNMENT, name).emit_clicked();
            expected.horizontal_alignment = horizontal;
            assert_eq!(form.take(), [Report::Choice(expected.clone())]);
            assert_eq!(form.chosen(ALIGNMENT), [name]);
        }
        for (name, orientation) in [
            ("Horizontal text", TextOrientation::Horizontal),
            (ROTATED, TextOrientation::Vertical),
        ] {
            form.segment(ORIENTATION, name).emit_clicked();
            expected.orientation = orientation;
            assert_eq!(form.take(), [Report::Choice(expected.clone())]);
            assert_eq!(form.chosen(ORIENTATION), [name]);
        }
        // Choosing what is chosen changes nothing and keeps it chosen.
        form.segment(POSITION, "Bottom").emit_clicked();
        assert_eq!(form.chosen(POSITION), ["Bottom"]);
        assert_eq!(form.take(), []);
        assert_eq!(form.options.value(), Some(expected));
    });
}

#[test]
fn the_stepper_and_the_arrow_keys_change_the_size_within_its_limits() {
    run_gtk_test(|| {
        let form = Form::new();
        form.options.show(Some(&rich()));
        let size = |size| with(rich(), |text| text.font_size = size);
        let (smaller, larger) = (
            form.button("text-options-smaller"),
            form.button("text-options-larger"),
        );
        larger.emit_clicked();
        assert_eq!(form.take(), [Report::Choice(size(41))]);
        assert_eq!(form.size().text(), "41");
        smaller.emit_clicked();
        assert_eq!(form.take(), [Report::Choice(size(40))]);
        let step = |key| {
            key_on(
                &form.size(),
                "text-options-step",
                key,
                gdk::ModifierType::empty(),
            )
        };
        assert!(step(gdk::Key::Up));
        assert!(step(gdk::Key::Down));
        assert_eq!(
            form.take(),
            [Report::Choice(size(41)), Report::Choice(size(40))]
        );
        assert!(!step(gdk::Key::Left), "the cursor keys stay the field's");

        for (limit, button) in [(120, &larger), (6, &smaller)] {
            form.options.show(Some(&size(limit)));
            button.emit_clicked();
            assert_eq!(form.size().text(), limit.to_string());
            assert_eq!(form.take(), [], "nothing past {limit}");
        }
    });
}

#[test]
fn typing_is_reported_as_typing_and_finishes_on_ctrl_enter_or_leaving() {
    run_gtk_test(|| {
        let form = Form::new();
        form.options.show(None);
        form.input().grab_focus();
        form.type_text("Play");
        assert_eq!(form.take(), [Report::Typing(plain("Play"))]);
        assert_options_enabled(&form, true);

        let finish = |key, modifiers| key_on(&form.input(), "text-options-finish", key, modifiers);
        let control = gdk::ModifierType::CONTROL_MASK;
        // Enter is left to the text view, which adds a line.
        assert!(!finish(gdk::Key::Return, gdk::ModifierType::empty()));
        assert_eq!(form.take(), []);
        form.type_text("\nNow");
        assert_eq!(form.take(), [Report::Typing(plain("Play\nNow"))]);
        // Ctrl+Enter finishes and adds no line.
        assert!(finish(gdk::Key::Return, control));
        assert_eq!(form.take(), [Report::Finished]);
        assert_eq!(form.text(), "Play\nNow");
        assert!(finish(gdk::Key::KP_Enter, control));
        assert_eq!(form.take(), [], "nothing was typed since");
        form.elsewhere.grab_focus();
        assert_eq!(form.take(), [], "nothing was typed since");

        form.input().grab_focus();
        form.type_text("!");
        assert_eq!(form.take(), [Report::Typing(plain("Play\nNow!"))]);
        form.elsewhere.grab_focus();
        assert_eq!(form.take(), [Report::Finished]);

        let size = |size| with(plain("Play\nNow!"), |text| text.font_size = size);
        form.size().grab_focus();
        form.size().set_text("30");
        assert_eq!(form.take(), [Report::Typing(size(30))]);
        form.size().emit_by_name::<()>("activate", &[]);
        assert_eq!(form.take(), [Report::Finished]);
        form.size().set_text("31");
        assert_eq!(form.take(), [Report::Typing(size(31))]);
        form.elsewhere.grab_focus();
        assert_eq!(form.take(), [Report::Finished]);

        // The caller saves what is pending before showing another control: nothing is left.
        form.input().grab_focus();
        form.type_text("?");
        assert_eq!(form.take().len(), 1);
        form.options.show(None);
        form.elsewhere.grab_focus();
        assert_eq!(form.take(), []);
    });
}

#[test]
fn a_choice_first_finishes_what_was_typed() {
    run_gtk_test(|| {
        let form = Form::new();
        form.options.show(None);
        form.input().grab_focus();
        form.type_text("Go");
        assert_eq!(form.take(), [Report::Typing(plain("Go"))]);
        form.segment(POSITION, "Top").emit_clicked();
        let top = with(plain("Go"), |text| {
            text.vertical_alignment = VerticalAlignment::Top
        });
        assert_eq!(form.take(), [Report::Finished, Report::Choice(top)]);
    });
}

#[test]
fn without_text_the_options_stay_disabled_and_keep_their_values() {
    run_gtk_test(|| {
        let form = Form::new();
        form.options.show(Some(&rich()));
        let empty = with(rich(), |text| text.text.clear());
        form.erase(None);
        form.stage.settle();
        assert_eq!(form.take(), [Report::Typing(empty.clone())]);
        assert_options_enabled(&form, false);
        assert_eq!(form.label("text-options-reason").text(), REASON);
        assert!(is_described(&form.input()), "why the options are off");
        assert_shows(&form, &empty);
        assert!(!form.button("text-options-remove").is_mapped());

        // Blank text is no text: nothing new to save.
        form.type_text("  \n ");
        assert_eq!(form.take(), []);
        assert_options_enabled(&form, false);
        // With text again the kept values are reported with it.
        form.type_text("Hi");
        assert_eq!(
            form.take(),
            [Report::Typing(
                with(rich(), |text| text.text = "  \n Hi".into())
            )]
        );
        assert_options_enabled(&form, true);

        // A size left wrong cannot be corrected once disabled, so it returns to the last one.
        form.options.show(Some(&rich()));
        form.size().set_text("999");
        assert!(form.label("text-options-size-error").is_visible());
        form.erase(None);
        assert_eq!(form.size().text(), "40");
        assert!(!form.label("text-options-size-error").is_visible());
        assert_eq!(form.take(), [Report::Typing(empty)]);

        // On a key that never had text, blank text is not worth saving either.
        form.options.show(None);
        form.type_text(" ");
        assert_eq!(form.take(), []);
    });
}

#[test]
fn remove_text_is_a_choice_that_keeps_the_style() {
    run_gtk_test(|| {
        let form = Form::new();
        form.options.show(Some(&rich()));
        form.stage.settle();
        let remove = form.button("text-options-remove");
        assert_eq!(remove.label().as_deref(), Some("Remove text"));
        remove.grab_focus();
        remove.emit_clicked();
        form.stage.settle();
        let empty = with(rich(), |text| text.text.clear());
        assert_eq!(form.take(), [Report::Choice(empty.clone())]);
        assert_shows(&form, &empty);
        assert_options_enabled(&form, false);
        assert!(!remove.is_mapped());
        assert!(
            form.stage.focus_is_in(&form.input()),
            "the focus does not vanish with the link"
        );
        form.elsewhere.grab_focus();
        assert_eq!(form.take(), []);
    });
}

#[test]
fn a_size_out_of_range_shows_an_error_and_reports_nothing() {
    run_gtk_test(|| {
        let form = Form::new();
        form.options.show(Some(&rich()));
        let error = form.label("text-options-size-error");
        assert!(!error.is_mapped());
        assert_invalid(&form.size(), false);
        assert!(!is_described(&form.size()));
        for bad in ["5", "121", "200", "", "abc", "-3", "4.5"] {
            form.size().set_text(bad);
            form.stage.settle();
            assert!(error.is_mapped(), "{bad:?}");
            assert_eq!(error.text(), SIZE_ERROR);
            assert_eq!(form.options.value(), None, "{bad:?}");
            assert_eq!(form.size().text(), bad, "what was typed stays");
            assert_invalid(&form.size(), true);
            assert!(is_described(&form.size()));
        }
        // The form stays invalid: neither a choice nor the text is reported.
        form.segment(POSITION, "Top").emit_clicked();
        form.type_text("!");
        form.size().emit_by_name::<()>("activate", &[]);
        assert_eq!(form.take(), []);
        assert_eq!(form.chosen(POSITION), ["Top"]);

        let fixed = |size| {
            with(rich(), |text| {
                text.text = "Go\nlive!".into();
                text.vertical_alignment = VerticalAlignment::Top;
                text.font_size = size;
            })
        };
        form.size().set_text("6");
        assert!(!error.is_visible());
        assert_invalid(&form.size(), false);
        assert!(!is_described(&form.size()));
        assert_eq!(form.take(), [Report::Typing(fixed(6))]);
        form.size().set_text("120");
        assert_eq!(form.take(), [Report::Typing(fixed(120))]);

        // The stepper starts again from the last good size.
        form.size().set_text("x");
        form.button("text-options-smaller").emit_clicked();
        assert_eq!(form.size().text(), "119");
        assert!(!error.is_visible());
        assert_eq!(form.take().last(), Some(&Report::Choice(fixed(119))));

        // Another control never inherits the error.
        form.size().set_text("1");
        form.options.show(Some(&rich()));
        assert!(!error.is_visible());
    });
}

#[test]
fn text_over_the_limit_shows_an_error_and_reports_nothing() {
    run_gtk_test(|| {
        let form = Form::new();
        form.options.show(None);
        let full = "é".repeat(1024);
        form.type_text(&full);
        assert_eq!(form.take(), [Report::Typing(plain(&full))]);
        let error = form.label("text-options-text-error");
        assert!(!error.is_visible());
        assert_invalid(&form.input(), false);
        assert!(!is_described(&form.input()));
        form.type_text("x");
        form.stage.settle();
        assert!(error.is_mapped());
        assert_invalid(&form.input(), true);
        assert!(is_described(&form.input()));
        assert_eq!(error.text(), TEXT_ERROR);
        assert_eq!(form.options.value(), None);
        form.segment(POSITION, "Top").emit_clicked();
        assert_eq!(form.take(), [Report::Finished], "only what was good");

        // Back within the limit: the position chosen meanwhile is reported with the text.
        form.erase(Some(1));
        assert!(!error.is_visible());
        assert_invalid(&form.input(), false);
        assert!(!is_described(&form.input()));
        assert_eq!(
            form.take(),
            [Report::Typing(with(plain(&full), |text| {
                text.vertical_alignment = VerticalAlignment::Top
            }))]
        );
    });
}

#[test]
fn the_overflow_warning_follows_the_text_its_size_and_the_key() {
    run_gtk_test(|| {
        let form = Form::new();
        let mute = |size| with(plain("Mute"), |text| text.font_size = size);
        form.options.show(Some(&mute(18)));
        let warning = form.part("text-options-overflow");
        let message = || {
            of_type::<Label>(&warning)
                .iter()
                .map(|label| label.text().to_string())
                .collect::<String>()
        };
        assert!(!warning.is_visible());
        form.size().set_text("60");
        form.stage.settle();
        assert!(warning.is_mapped());
        assert_eq!(message(), OVERFLOW);
        assert_eq!(form.take(), [Report::Typing(mute(60))], "only informs");
        form.size().set_text("18");
        assert!(!warning.is_visible());
        form.options.show(Some(&mute(60)));
        assert!(warning.is_visible(), "a stored value that does not fit");
        form.options.show(None);
        assert!(!warning.is_visible());
        form.options
            .show(Some(&plain("One\nTwo\nThree\nFour\nFive")));
        assert!(warning.is_visible(), "five lines are too tall at 24 px");

        // The key of each model has its own size.
        let size = (6..=120)
            .find(|&size| {
                button_text_editor::text_fits_for(&PLUS, &mute(size))
                    && !button_text_editor::text_fits_for(&MINI, &mute(size))
            })
            .expect("a size that fits a + key and not a Mini key");
        for (model, warned) in [(&PLUS, false), (&MINI, true)] {
            let form = Form::of(model);
            form.options.show(Some(&mute(size)));
            assert_eq!(
                form.part("text-options-overflow").is_visible(),
                warned,
                "{}",
                model.name
            );
        }
    });
}

#[test]
fn arrow_keys_move_and_choose_inside_each_segmented_control() {
    run_gtk_test(|| {
        let form = Form::new();
        let start = with(rich(), |text| {
            text.vertical_alignment = VerticalAlignment::Top
        });
        form.options.show(Some(&start));
        form.stage.settle();
        for group in [POSITION, ALIGNMENT, ORIENTATION] {
            assert_eq!(
                form.tab_stops(group),
                form.chosen(group),
                "one tab stop per group"
            );
        }
        let top = form.segment(POSITION, "Top");
        top.grab_focus();
        let press = |group: &str, key| {
            key_on(
                &form.part(group),
                "text-options-arrows",
                key,
                gdk::ModifierType::empty(),
            )
        };
        let mut expected = start;
        use gdk::Key;
        use VerticalAlignment::{Bottom, Center, Top};
        for (key, name, vertical) in [
            (Key::Right, "Middle", Center),
            (Key::Down, "Bottom", Bottom),
            (Key::Right, "Top", Top),
            (Key::Left, "Bottom", Bottom),
            (Key::Up, "Middle", Center),
            (Key::Home, "Top", Top),
            (Key::End, "Bottom", Bottom),
        ] {
            assert!(press(POSITION, key));
            expected.vertical_alignment = vertical;
            assert_eq!(form.take(), [Report::Choice(expected.clone())], "{name}");
            assert_eq!(form.chosen(POSITION), [name]);
            assert_eq!(form.tab_stops(POSITION), [name]);
            assert!(
                form.stage.focus_is_in(&form.segment(POSITION, name)),
                "{name}"
            );
        }
        assert!(press(POSITION, Key::End));
        assert_eq!(form.take(), [], "already there");
        assert!(!press(POSITION, Key::a));

        assert!(press(ALIGNMENT, Key::Left));
        expected.horizontal_alignment = HorizontalAlignment::Center;
        assert_eq!(form.take(), [Report::Choice(expected.clone())]);
        assert!(press(ORIENTATION, Key::Right));
        expected.orientation = TextOrientation::Horizontal;
        assert_eq!(form.take(), [Report::Choice(expected)]);
    });
}

/// The font list of an open popover.
struct Fonts {
    popover: gtk::Popover,
    search: gtk::SearchEntry,
    list: gtk::ListView,
}

impl Fonts {
    fn open(form: &Form) -> Self {
        let button = form.font_button();
        button.popup();
        let popover = button.popover().expect("a font popover");
        let mapped = popover.clone();
        pump_until("the font list to open", move || mapped.is_mapped());
        let root: gtk::Widget = popover.clone().upcast();
        Self {
            search: of_type(&root).remove(0),
            list: of_type(&root).remove(0),
            popover,
        }
    }

    fn names(&self) -> Vec<String> {
        let model = self.list.model().expect("a model");
        (0..model.n_items())
            .map(|index| {
                model
                    .item(index)
                    .and_downcast::<gtk::StringObject>()
                    .expect("font names")
                    .string()
                    .to_string()
            })
            .collect()
    }

    fn selected(&self) -> Option<String> {
        let model = self
            .list
            .model()
            .and_downcast::<gtk::SingleSelection>()
            .expect("a single selection");
        model
            .selected_item()
            .and_downcast::<gtk::StringObject>()
            .map(|name| name.string().to_string())
    }

    fn key(&self, key: gdk::Key) -> bool {
        key_on(
            &self.search,
            "text-options-font-keys",
            key,
            gdk::ModifierType::empty(),
        )
    }

    fn enter(&self) {
        self.search.emit_by_name::<()>("activate", &[]);
    }
}

#[test]
fn the_font_is_chosen_from_a_searchable_list_in_a_popover() {
    run_gtk_test(|| {
        let form = Form::new();
        form.options.show(Some(&rich()));
        form.stage.settle();
        let fonts = Fonts::open(&form);
        let all = fonts.names();
        for family in ["Monospace", "Sans", "Serif"] {
            assert!(all.iter().any(|name| name == family), "{family} is listed");
        }
        let mut sorted = all.clone();
        sorted.sort_by_key(|name| name.to_lowercase());
        assert_eq!(all, sorted);
        assert_eq!(fonts.selected().as_deref(), Some("Serif"));

        fonts.search.set_text("MONO");
        let found = fonts.names();
        assert!(!found.is_empty() && found.len() < all.len());
        assert!(found
            .iter()
            .all(|name| name.to_lowercase().contains("mono")));
        assert_eq!(fonts.selected().as_ref(), found.first());
        assert!(fonts.key(gdk::Key::Down));
        assert_eq!(fonts.selected().as_ref(), found.get(1).or(found.first()));
        assert!(fonts.key(gdk::Key::Up));
        assert_eq!(fonts.selected().as_ref(), found.first());
        assert_eq!(form.take(), [], "moving through the list chooses nothing");

        fonts.enter();
        let chosen = with(rich(), |text| text.font_family = found[0].clone());
        assert_eq!(form.take(), [Report::Choice(chosen.clone())]);
        assert!(!fonts.popover.is_visible());
        assert_shows(&form, &chosen);
        assert_label(&form.font_button(), &format!("Font: {}", found[0]));

        // Reopened: the whole list again, with the font in use selected.
        let fonts = Fonts::open(&form);
        assert_eq!(fonts.search.text(), "");
        assert_eq!(fonts.names(), all);
        assert_eq!(fonts.selected().as_ref(), found.first());
        fonts.search.set_text("no font is called this");
        assert!(fonts.names().is_empty());
        let empty = one(fonts.popover.upcast_ref(), "text-options-fonts-empty");
        assert!(empty.is_visible());
        fonts.enter();
        assert!(fonts.popover.is_visible(), "there is nothing to choose");
        assert!(fonts.key(gdk::Key::Escape));
        assert!(!fonts.popover.is_visible());
        assert_eq!(form.take(), []);

        // A click on a row.
        let fonts = Fonts::open(&form);
        let sans = all.iter().position(|name| name == "Sans").expect("Sans");
        fonts
            .list
            .emit_by_name::<()>("activate", &[&u32::try_from(sans).unwrap()]);
        assert_eq!(
            form.take(),
            [Report::Choice(
                with(rich(), |text| text.font_family = "Sans".into())
            )]
        );
        assert!(!fonts.popover.is_visible());

        // Choosing the font in use changes nothing.
        let fonts = Fonts::open(&form);
        fonts.enter();
        assert!(!fonts.popover.is_visible());
        assert_eq!(form.take(), []);
    });
}

#[test]
fn the_form_fits_the_narrow_step_panel_with_long_names_and_errors() {
    run_gtk_test(|| {
        let options = TextOptions::new(&PLUS);
        let panel = StepPanel::new();
        panel.content(Step::Looks).append(options.widget());
        panel.set_step_open(Step::Looks, true);
        let stage = Stage::new(panel.widget(), PANEL_MIN_WIDTH, 900);
        let family = "An Extraordinarily Long Font Family Name That Goes On And On Condensed";
        options.show(Some(&ButtonText {
            text: "Supercalifragilisticexpialidocious_and_on_without_any_break".into(),
            font_family: family.into(),
            font_size: 120,
            ..rich()
        }));
        let root = options.widget();
        let check = |what: &str| {
            stage.settle();
            assert_eq!(panel.widget().width(), PANEL_MIN_WIDTH, "{what}");
            let (minimum, ..) = root.measure(Orientation::Horizontal, -1);
            assert!(minimum <= FORM_WIDTH, "{what}: needs {minimum} px");
            for widget in tree(root).into_iter().filter(|widget| widget.is_mapped()) {
                let bounds = widget.compute_bounds(root).expect("one tree");
                assert!(
                    bounds.x() >= -0.5 && bounds.x() + bounds.width() <= root.width() as f32 + 0.5,
                    "{what}: {widget:?} {:?} spans {}..{} of {}",
                    widget.css_classes(),
                    bounds.x(),
                    bounds.x() + bounds.width(),
                    root.width()
                );
            }
        };
        check("warning");
        let name = one(root, "text-options-font-name")
            .downcast::<Label>()
            .unwrap();
        assert!(name.layout().is_ellipsized());
        assert_eq!(name.tooltip_text().as_deref(), Some(family));
        one(root, "text-options-size")
            .downcast::<Entry>()
            .unwrap()
            .set_text("99999999");
        check("size error");
        options.show(Some(&plain(&"word ".repeat(500))));
        check("text error");
        options.show(None);
        check("no text");
    });
}

#[test]
fn every_control_carries_its_role_and_name() {
    run_gtk_test(|| {
        let form = Form::new();
        form.options.show(Some(&rich()));
        form.stage.settle();
        for (group, label, names) in [
            (POSITION, "Text position", &["Top", "Middle", "Bottom"][..]),
            (
                ALIGNMENT,
                "Text alignment",
                &["Align left", "Align center", "Align right"],
            ),
            (ORIENTATION, "Text orientation", &["Horizontal", "Vertical"]),
        ] {
            let widget = form.part(group);
            assert_eq!(widget.accessible_role(), gtk::AccessibleRole::RadioGroup);
            assert_label(&widget, label);
            let segments = form.segments(group);
            assert_eq!(segments.len(), names.len());
            for (segment, name) in segments.iter().zip(names) {
                assert_eq!(segment.accessible_role(), gtk::AccessibleRole::Radio);
                assert_label(segment, name);
            }
        }
        assert_label(&form.input(), "Button text");
        assert_label(&form.size(), "Size in pixels");
        assert_label(&form.button("text-options-smaller"), "Smaller text");
        assert_label(&form.button("text-options-larger"), "Larger text");
        assert_label(&form.font_button(), "Font: Serif");
        // A caption related to a control would replace these names (the font family with it).
        let named: [gtk::Widget; 6] = [
            form.input().upcast(),
            form.part(POSITION),
            form.part(ALIGNMENT),
            form.part(ORIENTATION),
            form.font_button().upcast(),
            form.size().upcast(),
        ];
        for control in named {
            assert!(
                !gtk::test_accessible_has_relation(&control, gtk::AccessibleRelation::LabelledBy),
                "{control:?}"
            );
        }
        assert!(
            !form.input().accepts_tab(),
            "Tab moves on instead of typing a tab"
        );
    });
}

/// Manual captures of the component in the step panel, dark and light:
/// `STREAMDECK_GUIDED_TEXT_QA_DIR=<dir>`.
#[test]
fn text_options_captures_when_a_qa_directory_is_set() {
    if std::env::var_os("STREAMDECK_GUIDED_TEXT_QA_DIR").is_none() {
        return;
    }
    run_gtk_test(|| {
        let directory =
            std::path::PathBuf::from(std::env::var_os("STREAMDECK_GUIDED_TEXT_QA_DIR").unwrap());
        std::fs::create_dir_all(&directory).unwrap();
        crate::app_icon::register().unwrap();
        let settings = gtk::Settings::default().unwrap();
        for (suffix, theme, dark) in [("dark", "Adwaita-dark", true), ("light", "Adwaita", false)] {
            settings.set_gtk_theme_name(Some(theme));
            settings.set_gtk_application_prefer_dark_theme(dark);
            let options = TextOptions::new(&PLUS);
            let panel = StepPanel::new();
            panel.content(Step::Looks).append(options.widget());
            panel.set_step_summary(Step::Looks, "Text “Next”");
            panel.set_step_open(Step::Looks, true);
            let stage = Stage::new(panel.widget(), PANEL_MIN_WIDTH, 884);
            let shot = |name: &str| {
                for _ in 0..3 {
                    stage.settle();
                }
                super::documentation_screenshots::save(
                    &directory,
                    stage.0.upcast_ref(),
                    &format!("{name}-{suffix}"),
                );
            };
            let size = || {
                one(options.widget(), "text-options-size")
                    .downcast::<Entry>()
                    .unwrap()
            };
            options.show(Some(&with(plain("Next"), |text| {
                text.vertical_alignment = VerticalAlignment::Bottom;
                text.font_size = 22;
            })));
            shot("1-text");
            options.show(Some(&with(plain("Play\nNow"), |text| {
                text.font_size = 64;
                text.orientation = TextOrientation::Vertical;
                text.horizontal_alignment = HorizontalAlignment::Left;
                text.font_family = "An Extraordinarily Long Font Family Name That Goes On".into();
            })));
            shot("2-overflow-long-font");
            options.show(None);
            shot("3-empty");
            options.show(Some(&plain("Go")));
            size().set_text("200");
            shot("4-size-error");
            options.show(Some(&plain("Go")));
            let input = one(options.widget(), "text-options-input");
            input.grab_focus();
            stage.0.set_focus_visible(true);
            shot("5-focus-text");
            let position = one(options.widget(), POSITION);
            of_type::<ToggleButton>(&position)[1].grab_focus();
            stage.0.set_focus_visible(true);
            shot("6-focus-segment");
            let button = one(options.widget(), "text-options-font")
                .downcast::<gtk::MenuButton>()
                .unwrap();
            button.popup();
            let popover = button.popover().unwrap();
            let mapped = popover.clone();
            pump_until("the font list to open", move || mapped.is_mapped());
            for _ in 0..3 {
                stage.settle();
            }
            super::documentation_screenshots::save(
                &directory,
                popover.upcast_ref(),
                &format!("7-font-list-{suffix}"),
            );
            popover.popdown();
            stage.0.set_child(None::<&gtk::Widget>);
        }
    });
}
