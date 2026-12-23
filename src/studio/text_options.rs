//! [`TextOptions`]: the button text of step 2 "How it looks" with every option of today's
//! editor in plain sight (position, alignment, orientation, font and size), after
//! `design/ui-refresh-2026/03-guided-workspace.html`. It is a standalone component: it takes
//! and reports plain [`ButtonText`] values, holds no store and draws nothing on the device.
//!
//! - [`TextOptions::show`] loads a control and reports nothing. It replaces the whole form, so
//!   call it when the selected control changes and after the session's Undo, not to echo a
//!   value the form itself reported.
//! - [`TextOptions::connect_edited`] reports each new value: an [`EditKind::Choice`] is saved
//!   at once, [`EditKind::Typing`] after a short pause.
//! - [`TextOptions::connect_typing_finished`] says to save what is pending now: Ctrl+Enter
//!   (Enter adds a line), Enter in the size field, or leaving either field. It also precedes a
//!   choice made while typing is pending, so each gets its own Undo step.
//!
//! An empty value means "remove the text"; blank text is reported as empty, as today's editor
//! never saves it. While something is invalid the form says so beside the field and reports
//! nothing, so the previous value stays active.
//!
//! # Wiring
//!
//! Not connected to the window yet. It goes in `StepPanel::content(Step::Looks)`, for keys
//! only, with one component per model (the overflow warning depends on the key size). The
//! picture controls of today's editor are not part of it. The caller saves through
//! `ArtworkStore::edit_control` (with `set_button_text_in_layer` inside), pushes the returned
//! edit on the session's `UndoHistory`, and must save a pending value to the control it was
//! typed for before it shows another one. There is no colour option: `ButtonText` stores none.

// TEMPORARY (T7 wiring): the component is not used by the window yet. Remove this attribute when
// the window is wired to it.
#![allow(dead_code)]

mod fonts;
mod segmented;

use crate::{button_text_editor::text_fits_for, ui};
use fonts::FontField;
use gtk::{glib, prelude::*, Box as GtkBox, Image, Label, Orientation};
use sdeck_plus::{
    button_text::{ButtonText, HorizontalAlignment, TextOrientation, VerticalAlignment},
    device_model::DeviceModel,
};
use segmented::{segment, Segmented};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

/// The width of the column of row labels ("Orientation", "Font", "Size (px)").
const LABEL_WIDTH: i32 = 72;

/// How an edit is to be saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EditKind {
    /// A choice or a toggle: at once.
    Choice,
    /// Free text being typed: after a short pause, never on each keystroke.
    Typing,
}

/// What hears a new value.
type Edited = Rc<dyn Fn(&ButtonText, EditKind)>;

struct Inner {
    model: &'static DeviceModel,
    root: GtkBox,
    input: gtk::TextView,
    placeholder: Label,
    remove: gtk::Button,
    text_error: Label,
    reason: Label,
    /// Everything that styles the text; disabled while there is none.
    style: GtkBox,
    position: Segmented<VerticalAlignment>,
    alignment: Segmented<HorizontalAlignment>,
    orientation: Segmented<TextOrientation>,
    font: FontField,
    size: gtk::Entry,
    smaller: gtk::Button,
    larger: gtk::Button,
    size_error: Label,
    overflow: GtkBox,
    /// The last size the field held that is within the limits.
    good_size: Cell<u16>,
    /// The value last shown or reported.
    reported: RefCell<ButtonText>,
    /// Whether something typed was reported and not yet finished.
    typing: Cell<bool>,
    /// Set while the form updates its own widgets, so they report nothing.
    quiet: Cell<bool>,
    edited: RefCell<Vec<Edited>>,
    finished: RefCell<Vec<Rc<dyn Fn()>>>,
}

/// The button text and its options. Cheap to clone: clones share one form.
///
/// Keep it (or a clone) for as long as its widget is shown: the widgets hold no strong reference
/// back, so once the last clone is gone they stop reporting.
#[derive(Clone)]
pub(crate) struct TextOptions {
    inner: Rc<Inner>,
}

/// Whether [`ButtonText`] accepts this size: its own limits, so they are not repeated here.
fn size_is_valid(font_size: u16) -> bool {
    ButtonText {
        font_size,
        ..ButtonText::default()
    }
    .validate()
    .is_ok()
}

/// Whether [`ButtonText`] accepts this text.
fn text_is_valid(text: &str) -> bool {
    ButtonText {
        text: text.to_owned(),
        ..ButtonText::default()
    }
    .validate()
    .is_ok()
}

/// A row's caption. It is not related to the control: every control has its own name, and a
/// relation would replace it (the font button would lose the family it shows).
fn field_label(text: &str) -> Label {
    let label = Label::new(Some(text));
    label.add_css_class("text-options-label");
    label.set_xalign(0.0);
    label
}

/// Tells assistive technology whether `field` is wrong, and which shown note is about it.
fn describe(field: &impl IsA<gtk::Accessible>, invalid: bool, note: Option<&Label>) {
    if invalid {
        field.update_state(&[gtk::accessible::State::Invalid(
            gtk::AccessibleInvalidState::True,
        )]);
    } else {
        field.reset_state(gtk::AccessibleState::Invalid);
    }
    match note {
        Some(note) => {
            field.update_relation(&[gtk::accessible::Relation::DescribedBy(&[note.upcast_ref()])])
        }
        None => field.reset_relation(gtk::AccessibleRelation::DescribedBy),
    }
}

/// A line of small text under a field, hidden until it applies.
fn note(class: &str, part: &str, text: &str) -> Label {
    let label = Label::builder()
        .label(text)
        .xalign(0.0)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .max_width_chars(24)
        .visible(false)
        .build();
    label.add_css_class(class);
    label.add_css_class(part);
    label
}

fn position_control() -> Segmented<VerticalAlignment> {
    let segments = [
        (VerticalAlignment::Top, "Top"),
        (VerticalAlignment::Center, "Middle"),
        (VerticalAlignment::Bottom, "Bottom"),
    ]
    .map(|(value, name)| {
        let button = segment(name);
        button.set_label(name);
        (value, button)
    });
    Segmented::new("text-options-position", "Text position", segments.into())
}

fn alignment_control() -> Segmented<HorizontalAlignment> {
    let segments = [
        (HorizontalAlignment::Left, "Align left", "left"),
        (HorizontalAlignment::Center, "Align center", "center"),
        (HorizontalAlignment::Right, "Align right", "right"),
    ]
    .map(|(value, name, side)| {
        let button = segment(name);
        let icon = Image::from_icon_name(&format!("format-justify-{side}-symbolic"));
        icon.set_pixel_size(16);
        button.set_child(Some(&icon));
        button.set_tooltip_text(Some(name));
        (value, button)
    });
    Segmented::new("text-options-alignment", "Text alignment", segments.into())
}

/// "Ab", upright or turned a quarter clockwise, as vertical text reads on the key.
fn orientation_glyph(turned: bool) -> gtk::DrawingArea {
    let glyph = gtk::DrawingArea::builder()
        .content_width(18)
        .content_height(18)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .build();
    glyph.set_draw_func(move |glyph, context, width, height| {
        let layout = glyph.create_pango_layout(Some("Ab"));
        let mut font = gtk::pango::FontDescription::new();
        font.set_weight(gtk::pango::Weight::Bold);
        font.set_absolute_size(12.0 * f64::from(gtk::pango::SCALE));
        layout.set_font_description(Some(&font));
        let (ink, _) = layout.pixel_extents();
        let color = glyph.style_context().color();
        context.set_source_rgba(
            color.red().into(),
            color.green().into(),
            color.blue().into(),
            color.alpha().into(),
        );
        context.translate(f64::from(width) / 2.0, f64::from(height) / 2.0);
        if turned {
            context.rotate(std::f64::consts::FRAC_PI_2);
        }
        context.move_to(
            -f64::from(ink.x()) - f64::from(ink.width()) / 2.0,
            -f64::from(ink.y()) - f64::from(ink.height()) / 2.0,
        );
        pangocairo::functions::show_layout(context, &layout);
    });
    glyph
}

fn orientation_control() -> Segmented<TextOrientation> {
    let segments = [
        (TextOrientation::Horizontal, "Horizontal", "Horizontal text"),
        (
            TextOrientation::Vertical,
            "Vertical",
            "Vertical text, rotated 90 degrees clockwise",
        ),
    ]
    .map(|(value, name, tooltip)| {
        let button = segment(name);
        button.set_child(Some(&orientation_glyph(value == TextOrientation::Vertical)));
        button.set_tooltip_text(Some(tooltip));
        (value, button)
    });
    Segmented::new(
        "text-options-orientation",
        "Text orientation",
        segments.into(),
    )
}

impl TextOptions {
    /// The form of a key of `model`, showing no text.
    pub(crate) fn new(model: &'static DeviceModel) -> Self {
        let root = GtkBox::new(Orientation::Vertical, 10);
        root.add_css_class("text-options");

        // The text, with "Remove text" beside its label.
        let input = gtk::TextView::builder()
            .wrap_mode(gtk::WrapMode::WordChar)
            .accepts_tab(false)
            .left_margin(10)
            .right_margin(10)
            .top_margin(6)
            .bottom_margin(6)
            .build();
        input.add_css_class("text-options-input");
        input.update_property(&[gtk::accessible::Property::Label("Button text")]);
        let remove = gtk::Button::with_label("Remove text");
        for class in ["flat", "destructive-action", "text-options-remove"] {
            remove.add_css_class(class);
        }
        let label = field_label("Button text");
        label.set_hexpand(true);
        let header = GtkBox::new(Orientation::Horizontal, 8);
        header.append(&label);
        header.append(&remove);
        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .min_content_height(54)
            .max_content_height(96)
            .propagate_natural_height(true)
            .child(&input)
            .build();
        scroll.add_css_class("text-options-text");
        scroll.set_overflow(gtk::Overflow::Hidden);
        let placeholder = Label::builder()
            .label("New lines supported")
            .halign(gtk::Align::Start)
            .valign(gtk::Align::Start)
            .can_target(false)
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        placeholder.add_css_class("text-options-placeholder");
        let typing_area = gtk::Overlay::new();
        typing_area.set_child(Some(&scroll));
        typing_area.add_overlay(&placeholder);
        let text_error = note(
            "text-options-error",
            "text-options-text-error",
            "Text is too long (2048 bytes at most)",
        );
        let reason = note(
            "text-options-note",
            "text-options-reason",
            "Type some text to set its position and style.",
        );
        let field = GtkBox::new(Orientation::Vertical, 4);
        field.append(&header);
        field.append(&typing_area);
        field.append(&text_error);
        field.append(&reason);
        root.append(&field);

        // Position and alignment, each under its label.
        let style = GtkBox::new(Orientation::Vertical, 10);
        style.add_css_class("text-options-style");
        let position = position_control();
        let alignment = alignment_control();
        for (title, group) in [
            ("Position", position.widget()),
            ("Alignment", alignment.widget()),
        ] {
            let field = GtkBox::new(Orientation::Vertical, 4);
            field.append(&field_label(title));
            field.append(group);
            style.append(&field);
        }

        // Orientation, font and size, each beside its label.
        let orientation = orientation_control();
        let font = FontField::new();
        let size = gtk::Entry::builder()
            .width_chars(3)
            .max_width_chars(3)
            .width_request(64)
            .xalign(0.5)
            .input_purpose(gtk::InputPurpose::Digits)
            .build();
        size.add_css_class("text-options-size");
        size.update_property(&[gtk::accessible::Property::Label("Size in pixels")]);
        let smaller = ui::icon_button("list-remove-symbolic", "Smaller text");
        smaller.add_css_class("text-options-smaller");
        let larger = ui::icon_button("list-add-symbolic", "Larger text");
        larger.add_css_class("text-options-larger");
        let stepper = GtkBox::new(Orientation::Horizontal, 4);
        stepper.append(&smaller);
        stepper.append(&size);
        stepper.append(&larger);
        let size_error = note(
            "text-options-error",
            "text-options-size-error",
            "Size must be from 6 to 120 px",
        );
        let grid = gtk::Grid::builder()
            .column_spacing(8)
            .row_spacing(10)
            .build();
        let rows: [(&str, &gtk::Widget); 3] = [
            ("Orientation", orientation.widget().upcast_ref()),
            ("Font", font.widget().upcast_ref()),
            ("Size (px)", stepper.upcast_ref()),
        ];
        for (row, (title, control)) in (0..).zip(rows) {
            let label = field_label(title);
            label.set_width_request(LABEL_WIDTH);
            control.set_hexpand(true);
            grid.attach(&label, 0, row, 1, 1);
            grid.attach(control, 1, row, 1, 1);
        }
        grid.attach(&size_error, 1, 3, 1, 1);
        style.append(&grid);

        let warning = Image::from_icon_name("dialog-warning-symbolic");
        warning.set_valign(gtk::Align::Start);
        warning.set_accessible_role(gtk::AccessibleRole::Presentation);
        let message = note(
            "text-options-warning",
            "text-options-overflow-text",
            "Text does not fit; try a smaller size",
        );
        message.set_visible(true);
        // One line when it fits: it wraps only in a narrower form.
        message.set_max_width_chars(40);
        message.set_hexpand(true);
        let overflow = GtkBox::builder()
            .orientation(Orientation::Horizontal)
            .spacing(6)
            .accessible_role(gtk::AccessibleRole::Status)
            .visible(false)
            .build();
        overflow.add_css_class("text-options-warning");
        overflow.add_css_class("text-options-overflow");
        overflow.append(&warning);
        overflow.append(&message);
        style.append(&overflow);
        root.append(&style);

        let inner = Rc::new(Inner {
            model,
            root,
            input,
            placeholder,
            remove,
            text_error,
            reason,
            style,
            position,
            alignment,
            orientation,
            font,
            size,
            smaller,
            larger,
            size_error,
            overflow,
            good_size: Cell::new(ButtonText::default().font_size),
            reported: RefCell::default(),
            typing: Cell::new(false),
            quiet: Cell::new(false),
            edited: RefCell::default(),
            finished: RefCell::default(),
        });
        Inner::connect(&inner);
        let options = Self { inner };
        options.show(None);
        options
    }

    /// The form, to put in step 2.
    pub(crate) fn widget(&self) -> &gtk::Widget {
        self.inner.root.upcast_ref()
    }

    /// Loads a control's text and options, the defaults for a control without any. Reports
    /// nothing and forgets what was typed and not finished, so save that first.
    pub(crate) fn show(&self, value: Option<&ButtonText>) {
        let inner = &self.inner;
        let value = value.cloned().unwrap_or_default();
        inner.typing.set(false);
        inner.quiet.set(true);
        let buffer = inner.input.buffer();
        // Ctrl+Z in the field must not bring back another control's text.
        buffer.begin_irreversible_action();
        if inner.text() != value.text {
            buffer.set_text(&value.text);
        }
        buffer.end_irreversible_action();
        inner.set_size_text(value.font_size);
        inner.good_size.set(value.font_size);
        inner.position.set(value.vertical_alignment);
        inner.alignment.set(value.horizontal_alignment);
        inner.orientation.set(value.orientation);
        inner.font.set(&value.font_family);
        inner.reported.replace(value);
        inner.refresh();
        inner.quiet.set(false);
    }

    /// The value in the form, `None` while something in it is invalid.
    pub(crate) fn value(&self) -> Option<ButtonText> {
        self.inner.value()
    }

    /// Reports each new value the user makes, and how to save it.
    pub(crate) fn connect_edited(&self, handler: impl Fn(&ButtonText, EditKind) + 'static) {
        self.inner.edited.borrow_mut().push(Rc::new(handler));
    }

    /// Reports that what was typed is finished and is to be saved now.
    pub(crate) fn connect_typing_finished(&self, handler: impl Fn() + 'static) {
        self.inner.finished.borrow_mut().push(Rc::new(handler));
    }
}

impl Inner {
    fn connect(inner: &Rc<Self>) {
        let weak = Rc::downgrade(inner);
        inner.input.buffer().connect_changed(move |_| {
            let Some(inner) = weak.upgrade() else { return };
            if inner.quiet.get() {
                return;
            }
            // A wrong size cannot be corrected once the options are disabled.
            if inner.text().trim().is_empty() && inner.parsed_size().is_none() {
                inner.quiet.set(true);
                inner.set_size_text(inner.good_size.get());
                inner.quiet.set(false);
            }
            inner.report(EditKind::Typing);
        });
        let weak = Rc::downgrade(inner);
        inner.size.connect_changed(move |_| {
            let Some(inner) = weak.upgrade() else { return };
            if !inner.quiet.get() {
                inner.report(EditKind::Typing);
            }
        });
        let weak = Rc::downgrade(inner);
        inner.size.connect_activate(move |_| {
            if let Some(inner) = weak.upgrade() {
                inner.finish();
            }
        });
        for field in [
            inner.input.upcast_ref::<gtk::Widget>(),
            inner.size.upcast_ref(),
        ] {
            let focus = gtk::EventControllerFocus::new();
            let weak = Rc::downgrade(inner);
            focus.connect_leave(move |_| {
                if let Some(inner) = weak.upgrade() {
                    inner.finish();
                }
            });
            field.add_controller(focus);
        }
        inner.connect_keys();
        let weak = Rc::downgrade(inner);
        inner.remove.connect_clicked(move |_| {
            if let Some(inner) = weak.upgrade() {
                inner.remove_text();
            }
        });
        for (button, delta) in [(&inner.smaller, -1), (&inner.larger, 1)] {
            let weak = Rc::downgrade(inner);
            button.connect_clicked(move |_| {
                if let Some(inner) = weak.upgrade() {
                    inner.step(delta);
                }
            });
        }
        let chosen = || {
            let weak = Rc::downgrade(inner);
            move || {
                if let Some(inner) = weak.upgrade() {
                    inner.choose();
                }
            }
        };
        inner.position.connect_chosen(chosen());
        inner.alignment.connect_chosen(chosen());
        inner.orientation.connect_chosen(chosen());
        inner.font.connect_chosen(chosen());
    }

    /// Ctrl+Enter finishes the text (plain Enter adds a line); Up and Down step the size.
    fn connect_keys(self: &Rc<Self>) {
        let keys = gtk::EventControllerKey::new();
        keys.set_name(Some("text-options-finish"));
        // Before the text view, which would add a line.
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, modifiers| {
            let enter = matches!(key, gtk::gdk::Key::Return | gtk::gdk::Key::KP_Enter);
            match weak.upgrade() {
                Some(inner)
                    if enter && modifiers.contains(gtk::gdk::ModifierType::CONTROL_MASK) =>
                {
                    inner.finish();
                    glib::Propagation::Stop
                }
                _ => glib::Propagation::Proceed,
            }
        });
        self.input.add_controller(keys);
        let keys = gtk::EventControllerKey::new();
        keys.set_name(Some("text-options-step"));
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, _| {
            let delta = match key {
                gtk::gdk::Key::Up => 1,
                gtk::gdk::Key::Down => -1,
                _ => return glib::Propagation::Proceed,
            };
            if let Some(inner) = weak.upgrade() {
                inner.step(delta);
            }
            glib::Propagation::Stop
        });
        self.size.add_controller(keys);
    }

    fn text(&self) -> String {
        let buffer = self.input.buffer();
        buffer
            .text(&buffer.start_iter(), &buffer.end_iter(), true)
            .to_string()
    }

    /// The size in the field, when it is one within the limits.
    fn parsed_size(&self) -> Option<u16> {
        let size = self.size.text().trim().parse().ok()?;
        size_is_valid(size).then_some(size)
    }

    fn set_size_text(&self, size: u16) {
        self.size.set_text(&size.to_string());
    }

    fn value(&self) -> Option<ButtonText> {
        let text = self.text();
        let value = ButtonText {
            // Blank text is no text: today's editor never saves it.
            text: if text.trim().is_empty() {
                String::new()
            } else {
                text
            },
            font_family: self.font.get(),
            font_size: self.parsed_size()?,
            orientation: self.orientation.get(),
            horizontal_alignment: self.alignment.get(),
            vertical_alignment: self.position.get(),
        };
        value.validate().is_ok().then_some(value)
    }

    /// Everything that follows the fields: what is enabled, the notes and the warnings.
    fn refresh(&self) {
        let text = self.text();
        let blank = text.trim().is_empty();
        let size = self.parsed_size();
        if let Some(size) = size {
            self.good_size.set(size);
        }
        self.placeholder.set_visible(text.is_empty());
        self.remove.set_visible(!text.is_empty());
        self.reason.set_visible(blank);
        self.style.set_sensitive(!blank);
        let text_wrong = !text_is_valid(&text);
        self.text_error.set_visible(text_wrong);
        let note = if text_wrong {
            Some(&self.text_error)
        } else {
            blank.then_some(&self.reason)
        };
        describe(&self.input, text_wrong, note);
        self.size_error.set_visible(size.is_none());
        describe(
            &self.size,
            size.is_none(),
            size.is_none().then_some(&self.size_error),
        );
        if size.is_some() {
            self.size.remove_css_class("text-options-invalid");
        } else {
            self.size.add_css_class("text-options-invalid");
        }
        let overflows = self
            .value()
            .is_some_and(|value| !text_fits_for(self.model, &value));
        self.overflow.set_visible(overflows);
    }

    /// Reports the form's value when it is valid and is not the one already known.
    fn report(&self, kind: EditKind) {
        self.refresh();
        let Some(value) = self.value() else { return };
        if *self.reported.borrow() == value {
            return;
        }
        self.reported.replace(value.clone());
        self.typing.set(kind == EditKind::Typing);
        let handlers = self.edited.borrow().clone();
        for handler in handlers {
            handler(&value, kind);
        }
    }

    fn finish(&self) {
        if self.typing.replace(false) {
            let handlers = self.finished.borrow().clone();
            for handler in handlers {
                handler();
            }
        }
    }

    /// A choice: what was typed before it is finished first.
    fn choose(&self) {
        self.finish();
        self.report(EditKind::Choice);
    }

    /// One step from the size in the field, or from the last good one when it is wrong.
    fn step(&self, delta: i16) {
        let size = self.parsed_size().unwrap_or_else(|| self.good_size.get());
        let next = size
            .checked_add_signed(delta)
            .filter(|&next| size_is_valid(next))
            .unwrap_or(size);
        self.quiet.set(true);
        self.set_size_text(next);
        self.quiet.set(false);
        self.choose();
    }

    fn remove_text(&self) {
        self.finish();
        self.quiet.set(true);
        let buffer = self.input.buffer();
        // A user action, so Ctrl+Z in the field still brings the text back.
        buffer.begin_user_action();
        buffer.delete(&mut buffer.start_iter(), &mut buffer.end_iter());
        buffer.end_user_action();
        if self.parsed_size().is_none() {
            self.set_size_text(self.good_size.get());
        }
        self.quiet.set(false);
        self.report(EditKind::Choice);
        // The link hides itself; the focus goes where the text was.
        self.input.grab_focus();
    }
}
