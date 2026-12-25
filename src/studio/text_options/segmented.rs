//! A segmented control: linked toggles of which exactly one is chosen, read as a radio group.
//! Only the chosen segment is a tab stop; the arrow keys (which wrap, as in the artboard), Home
//! and End move to a segment and choose it.
use gtk::{glib, prelude::*, Box as GtkBox, Orientation, ToggleButton};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

/// What hears that the user chose another segment.
type Chosen = Rc<dyn Fn()>;

struct Inner<T> {
    root: GtkBox,
    segments: Vec<(T, ToggleButton)>,
    chosen: Cell<usize>,
    /// Set while the control updates its own toggles, so they report nothing.
    quiet: Cell<bool>,
    handler: RefCell<Option<Chosen>>,
}

pub(super) struct Segmented<T>(Rc<Inner<T>>);

/// A segment named `name` for assistive technology; the caller gives it its face.
pub(super) fn segment(name: &str) -> ToggleButton {
    let button = ToggleButton::builder()
        .accessible_role(gtk::AccessibleRole::Radio)
        .hexpand(true)
        .build();
    button.add_css_class("text-options-segment");
    button.update_property(&[gtk::accessible::Property::Label(name)]);
    button
}

impl<T: Copy + PartialEq + 'static> Segmented<T> {
    /// `segments` in reading order, at least one; the first is chosen until [`Self::set`].
    pub(super) fn new(class: &str, name: &str, segments: Vec<(T, ToggleButton)>) -> Self {
        let root = GtkBox::builder()
            .orientation(Orientation::Horizontal)
            .homogeneous(true)
            .accessible_role(gtk::AccessibleRole::RadioGroup)
            .build();
        for class in ["linked", "text-options-segments", class] {
            root.add_css_class(class);
        }
        root.update_property(&[gtk::accessible::Property::Label(name)]);
        for (_, button) in &segments {
            root.append(button);
        }
        let inner = Rc::new(Inner {
            root,
            segments,
            chosen: Cell::new(0),
            quiet: Cell::new(false),
            handler: RefCell::default(),
        });
        for (index, (_, button)) in inner.segments.iter().enumerate() {
            let weak = Rc::downgrade(&inner);
            button.connect_toggled(move |button| {
                let Some(inner) = weak.upgrade() else { return };
                if inner.quiet.get() {
                    return;
                }
                if button.is_active() {
                    inner.choose(index);
                } else {
                    // Choosing the chosen segment again keeps it chosen.
                    inner.apply();
                }
            });
        }
        let keys = gtk::EventControllerKey::new();
        keys.set_name(Some("text-options-arrows"));
        let weak = Rc::downgrade(&inner);
        keys.connect_key_pressed(move |_, key, _, _| {
            let Some(inner) = weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            let (current, count) = (inner.chosen.get(), inner.segments.len());
            let target = match key {
                gtk::gdk::Key::Left | gtk::gdk::Key::Up => (current + count - 1) % count,
                gtk::gdk::Key::Right | gtk::gdk::Key::Down => (current + 1) % count,
                gtk::gdk::Key::Home => 0,
                gtk::gdk::Key::End => count - 1,
                _ => return glib::Propagation::Proceed,
            };
            inner.choose(target);
            inner.segments[target].1.grab_focus();
            glib::Propagation::Stop
        });
        inner.root.add_controller(keys);
        inner.apply();
        Self(inner)
    }

    pub(super) fn widget(&self) -> &GtkBox {
        &self.0.root
    }

    pub(super) fn get(&self) -> T {
        self.0.segments[self.0.chosen.get()].0
    }

    /// Shows `value` as chosen, reporting nothing.
    pub(super) fn set(&self, value: T) {
        if let Some(index) = self.0.segments.iter().position(|(own, _)| *own == value) {
            self.0.chosen.set(index);
            self.0.apply();
        }
    }

    /// Hears each change the user makes (never one made by [`Self::set`]).
    pub(super) fn connect_chosen(&self, handler: impl Fn() + 'static) {
        self.0.handler.replace(Some(Rc::new(handler)));
    }
}

impl<T> Inner<T> {
    fn choose(&self, index: usize) {
        let changed = self.chosen.replace(index) != index;
        self.apply();
        if changed {
            let handler = self.handler.borrow().clone();
            if let Some(handler) = handler {
                handler();
            }
        }
    }

    fn apply(&self) {
        let was_quiet = self.quiet.replace(true);
        for (index, (_, button)) in self.segments.iter().enumerate() {
            let chosen = self.chosen.get() == index;
            button.set_active(chosen);
            button.set_can_focus(chosen);
            button.update_state(&[gtk::accessible::State::Checked(if chosen {
                gtk::AccessibleTristate::True
            } else {
                gtk::AccessibleTristate::False
            })]);
        }
        self.quiet.set(was_quiet);
    }
}
