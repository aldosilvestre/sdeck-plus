//! The event selector under the preview: a segmented control with one segment per event (two for
//! a key, three for a dial) that falls back to a drop-down when the segments do not fit the
//! width the panel has, as the touch strip's seven gestures never do.
use gtk::{glib, prelude::*, Box as GtkBox, Orientation};
use std::{cell::Cell, cell::RefCell, rc::Rc};

/// One event a control can be set for: "Press", "Hold 2 seconds", "Turn right", "Swipe left".
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct EventChoice {
    /// What the caller recognises the event by; it is what a change reports.
    pub(crate) id: String,
    /// The segment's caption; a long one ellipsizes in a segment and shows whole in a tooltip.
    pub(crate) label: String,
    /// The segment's tooltip; the label when absent.
    pub(crate) tooltip: Option<String>,
    /// A themed icon shown before the caption.
    pub(crate) icon: Option<String>,
}

impl EventChoice {
    pub(crate) fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            tooltip: None,
            icon: None,
        }
    }

    pub(crate) fn with_tooltip(mut self, tooltip: impl Into<String>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    pub(crate) fn with_icon(mut self, icon: impl Into<String>) -> Self {
        self.icon = Some(icon.into());
        self
    }
}

/// How the selector shows the events right now.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EventsLayout {
    /// Fewer than two events: there is nothing to choose, so nothing is shown.
    Hidden,
    /// One segment per event.
    Segments,
    /// The segments did not fit: a drop-down lists the events.
    Dropdown,
}

mod strip {
    //! Shows the segments when they fit the width it is given and the drop-down when they do not.
    use gtk::{glib, prelude::*, subclass::prelude::*};

    mod imp {
        use super::*;
        use std::cell::{Cell, RefCell};

        #[derive(Default)]
        pub struct EventStrip {
            pub(super) segments: RefCell<Option<gtk::Widget>>,
            pub(super) dropdown: RefCell<Option<gtk::Widget>>,
            pub(super) dropped: Cell<bool>,
        }

        #[glib::object_subclass]
        impl ObjectSubclass for EventStrip {
            const NAME: &'static str = "SdeckEventStrip";
            type Type = super::EventStrip;
            type ParentType = gtk::Widget;
        }

        impl ObjectImpl for EventStrip {
            fn dispose(&self) {
                for child in [self.segments.take(), self.dropdown.take()]
                    .into_iter()
                    .flatten()
                {
                    child.unparent();
                }
            }
        }

        impl WidgetImpl for EventStrip {
            fn request_mode(&self) -> gtk::SizeRequestMode {
                gtk::SizeRequestMode::HeightForWidth
            }

            fn measure(
                &self,
                orientation: gtk::Orientation,
                _for_size: i32,
            ) -> (i32, i32, i32, i32) {
                let (Some(segments), Some(dropdown)) = (
                    self.segments.borrow().clone(),
                    self.dropdown.borrow().clone(),
                ) else {
                    return (0, 0, -1, -1);
                };
                if orientation == gtk::Orientation::Horizontal {
                    // As narrow as the drop-down, as wide as the segments like to be.
                    let (narrow, _, _, _) = dropdown.measure(orientation, -1);
                    let (_, wide, _, _) = segments.measure(orientation, -1);
                    return (narrow, wide.max(narrow), -1, -1);
                }
                // Both modes are as tall as the taller one, so a change of mode moves nothing.
                let (a_min, a_nat, _, _) = segments.measure(orientation, -1);
                let (b_min, b_nat, _, _) = dropdown.measure(orientation, -1);
                (a_min.max(b_min), a_nat.max(b_nat), -1, -1)
            }

            fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
                let (Some(segments), Some(dropdown)) = (
                    self.segments.borrow().clone(),
                    self.dropdown.borrow().clone(),
                ) else {
                    return;
                };
                // Fit is judged on what the captions need in full: the segments' minimum is
                // only what is left of them once they are all cut short.
                let (_, needed, _, _) = segments.measure(gtk::Orientation::Horizontal, -1);
                let dropped = needed > width;
                self.dropped.set(dropped);
                segments.set_child_visible(!dropped);
                dropdown.set_child_visible(dropped);
                let shown = if dropped { &dropdown } else { &segments };
                shown.allocate(width, height, baseline, None);
            }
        }
    }

    glib::wrapper! {
        pub struct EventStrip(ObjectSubclass<imp::EventStrip>)
            @extends gtk::Widget,
            @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
    }

    impl EventStrip {
        pub(super) fn new(
            segments: &impl IsA<gtk::Widget>,
            dropdown: &impl IsA<gtk::Widget>,
        ) -> Self {
            let strip: Self = glib::Object::new();
            segments.set_parent(&strip);
            dropdown.set_parent(&strip);
            let imp = strip.imp();
            imp.segments.replace(Some(segments.clone().upcast()));
            imp.dropdown.replace(Some(dropdown.clone().upcast()));
            strip
        }

        /// Whether the drop-down is showing instead of the segments.
        #[cfg(test)]
        pub(super) fn dropped(&self) -> bool {
            self.imp().dropped.get()
        }
    }
}

/// The drop-down's rows: a long event name is cut short instead of widening the panel.
fn names() -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(|_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let label = gtk::Label::new(None);
        label.set_xalign(0.0);
        label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        item.set_child(Some(&label));
    });
    factory.connect_bind(|_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let (Some(label), Some(name)) = (
            item.child().and_downcast::<gtk::Label>(),
            item.item().and_downcast::<gtk::StringObject>(),
        ) else {
            return;
        };
        label.set_text(&name.string());
        label.set_tooltip_text(Some(&name.string()));
    });
    factory
}

/// What hears the id of the event the user chose.
type Changed = Rc<dyn Fn(&str)>;

struct Inner {
    strip: strip::EventStrip,
    segments: GtkBox,
    dropdown: gtk::DropDown,
    choices: RefCell<Vec<EventChoice>>,
    buttons: RefCell<Vec<gtk::ToggleButton>>,
    active: Cell<Option<usize>>,
    /// Set while the selector updates its own widgets, so they report nothing.
    quiet: Cell<bool>,
    changed: RefCell<Vec<Changed>>,
}

/// The segmented event control, with its drop-down fallback.
#[derive(Clone)]
pub(super) struct EventSelector {
    inner: Rc<Inner>,
}

impl EventSelector {
    pub(super) fn new() -> Self {
        let segments = GtkBox::builder()
            .orientation(Orientation::Horizontal)
            .accessible_role(gtk::AccessibleRole::RadioGroup)
            .build();
        segments.add_css_class("event-segments");
        segments.add_css_class("linked");
        segments.update_property(&[gtk::accessible::Property::Label("Event")]);
        let dropdown = gtk::DropDown::new(None::<gtk::StringList>, gtk::Expression::NONE);
        dropdown.set_factory(Some(&names()));
        dropdown.add_css_class("event-dropdown");
        dropdown.update_property(&[gtk::accessible::Property::Label("Event")]);
        let strip = strip::EventStrip::new(&segments, &dropdown);
        strip.set_visible(false);
        let inner = Rc::new(Inner {
            strip,
            segments,
            dropdown,
            choices: RefCell::default(),
            buttons: RefCell::default(),
            active: Cell::new(None),
            quiet: Cell::new(false),
            changed: RefCell::default(),
        });
        let weak = Rc::downgrade(&inner);
        inner.dropdown.connect_selected_notify(move |dropdown| {
            let Some(inner) = weak.upgrade() else { return };
            if inner.quiet.get() || dropdown.selected() == gtk::INVALID_LIST_POSITION {
                return;
            }
            inner.select(dropdown.selected() as usize, true);
        });
        let keys = gtk::EventControllerKey::new();
        let weak = Rc::downgrade(&inner);
        keys.connect_key_pressed(move |_, key, _, _| {
            let Some(inner) = weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            let (Some(current), count) = (inner.active.get(), inner.choices.borrow().len()) else {
                return glib::Propagation::Proceed;
            };
            let target = match key {
                gtk::gdk::Key::Left | gtk::gdk::Key::Up => current.saturating_sub(1),
                gtk::gdk::Key::Right | gtk::gdk::Key::Down => (current + 1).min(count - 1),
                gtk::gdk::Key::Home => 0,
                gtk::gdk::Key::End => count - 1,
                _ => return glib::Propagation::Proceed,
            };
            inner.select(target, true);
            if let Some(button) = inner.buttons.borrow().get(target) {
                button.grab_focus();
            }
            glib::Propagation::Stop
        });
        inner.segments.add_controller(keys);
        Self { inner }
    }

    pub(super) fn widget(&self) -> &gtk::Widget {
        self.inner.strip.upcast_ref()
    }

    /// Replaces the events. `active` names the one shown as chosen; without it, or when it names
    /// nothing, the first is. Nothing is reported: loading a control is not a change.
    pub(super) fn set_events(&self, choices: Vec<EventChoice>, active: Option<&str>) {
        let inner = &self.inner;
        let current = active
            .and_then(|id| choices.iter().position(|choice| choice.id == id))
            .or((!choices.is_empty()).then_some(0));
        // The same events again only need the chosen one shown.
        if *inner.choices.borrow() == choices {
            inner.active.set(current);
            inner.apply();
            return;
        }
        inner.quiet.set(true);
        while let Some(child) = inner.segments.first_child() {
            inner.segments.remove(&child);
        }
        // A new list, not the old one rewritten: a drop-down that is never opened keeps every
        // row its list dropped, so each rewrite would cost more than the last.
        let labels: Vec<&str> = choices.iter().map(|choice| choice.label.as_str()).collect();
        inner
            .dropdown
            .set_model(Some(&gtk::StringList::new(&labels)));
        let mut buttons = Vec::with_capacity(choices.len());
        for (index, choice) in choices.iter().enumerate() {
            let button = gtk::ToggleButton::builder()
                .accessible_role(gtk::AccessibleRole::Radio)
                .hexpand(true)
                .build();
            button.add_css_class("event-segment");
            let line = GtkBox::new(Orientation::Horizontal, 5);
            line.set_halign(gtk::Align::Center);
            if let Some(icon) = &choice.icon {
                let image = gtk::Image::from_icon_name(icon);
                image.set_pixel_size(16);
                line.append(&image);
            }
            let caption = gtk::Label::new(Some(&choice.label));
            caption.set_ellipsize(gtk::pango::EllipsizeMode::End);
            line.append(&caption);
            button.set_child(Some(&line));
            button.set_tooltip_text(Some(choice.tooltip.as_deref().unwrap_or(&choice.label)));
            button.update_property(&[gtk::accessible::Property::Label(&choice.label)]);
            let weak = Rc::downgrade(inner);
            button.connect_toggled(move |button| {
                let Some(inner) = weak.upgrade() else { return };
                if inner.quiet.get() {
                    return;
                }
                if button.is_active() {
                    inner.select(index, true);
                } else {
                    // Choosing the chosen segment again keeps it chosen.
                    inner.apply();
                }
            });
            inner.segments.append(&button);
            buttons.push(button);
        }
        inner.strip.set_visible(choices.len() >= 2);
        *inner.choices.borrow_mut() = choices;
        *inner.buttons.borrow_mut() = buttons;
        inner.active.set(current);
        inner.apply();
        inner.quiet.set(false);
    }

    /// Shows `id` as chosen, reporting nothing. `false` when there is no such event.
    #[cfg(test)]
    pub(super) fn set_active(&self, id: &str) -> bool {
        let Some(index) = self
            .inner
            .choices
            .borrow()
            .iter()
            .position(|choice| choice.id == id)
        else {
            return false;
        };
        self.inner.active.set(Some(index));
        self.inner.apply();
        true
    }

    #[cfg(test)]
    pub(super) fn active(&self) -> Option<String> {
        let index = self.inner.active.get()?;
        self.inner
            .choices
            .borrow()
            .get(index)
            .map(|choice| choice.id.clone())
    }

    #[cfg(test)]
    pub(super) fn layout(&self) -> EventsLayout {
        if self.inner.choices.borrow().len() < 2 {
            EventsLayout::Hidden
        } else if self.inner.strip.dropped() {
            EventsLayout::Dropdown
        } else {
            EventsLayout::Segments
        }
    }

    pub(super) fn connect_changed(&self, handler: impl Fn(&str) + 'static) {
        self.inner.changed.borrow_mut().push(Rc::new(handler));
    }
}

impl Inner {
    /// The user chose event `index`.
    fn select(&self, index: usize, report: bool) {
        let changed = self.active.get() != Some(index);
        self.active.set(Some(index));
        self.apply();
        if !(report && changed) {
            return;
        }
        let Some(id) = self.choices.borrow().get(index).map(|c| c.id.clone()) else {
            return;
        };
        let handlers = self.changed.borrow().clone();
        for handler in handlers {
            handler(&id);
        }
    }

    /// Shows `active` in both controls. Only the chosen segment is a tab stop (the arrow keys
    /// move between segments), as in any radio group.
    fn apply(&self) {
        let was_quiet = self.quiet.replace(true);
        let active = self.active.get();
        for (index, button) in self.buttons.borrow().iter().enumerate() {
            let chosen = active == Some(index);
            button.set_active(chosen);
            button.set_can_focus(chosen);
            button.update_state(&[gtk::accessible::State::Checked(if chosen {
                gtk::AccessibleTristate::True
            } else {
                gtk::AccessibleTristate::False
            })]);
        }
        if let Some(index) = active {
            self.dropdown.set_selected(index as u32);
        }
        self.quiet.set(was_quiet);
    }
}
