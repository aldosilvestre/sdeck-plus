//! Popovers of the guided overlays: one of three widths, attached to the widget that opened it,
//! bounded by the window, with the focus taken in on open and given back on close.
use super::*;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

/// Free space kept between a popover and the window's edges.
const MARGIN: i32 = 8;
/// A side with at least this much room keeps the popover where it was asked for.
const COMFORTABLE: i32 = 260;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Width {
    /// Menus: 260px.
    Small,
    /// Forms: 340px.
    Medium,
    /// Lists and references: 400px.
    Large,
}

impl Width {
    pub(crate) fn pixels(self) -> i32 {
        match self {
            Self::Small => 260,
            Self::Medium => 340,
            Self::Large => 400,
        }
    }
}

/// One popover of the app; clones share it.
#[derive(Clone)]
pub(crate) struct Popover {
    pub(crate) widget: gtk::Popover,
    pub(crate) frame: Frame,
    state: Rc<State>,
}

struct State {
    trigger: glib::WeakRef<gtk::Widget>,
    width: Width,
    side: Cell<gtk::PositionType>,
    initial: RefCell<Option<glib::WeakRef<gtk::Widget>>>,
    /// Where the focus was before the popover took it.
    back: RefCell<Option<glib::WeakRef<gtk::Widget>>>,
}

impl Popover {
    /// A popover of `trigger`, which stays its parent. It autohides; [`Self::widget`] can turn
    /// that off for a form that opens a file chooser.
    pub(crate) fn new(trigger: &impl IsA<gtk::Widget>, width: Width, title: &str) -> Self {
        let widget = gtk::Popover::new();
        widget.set_has_arrow(false);
        widget.add_css_class("guided-popover");
        track_motion(&widget);
        widget.update_property(&[gtk::accessible::Property::Label(title)]);
        let frame = Frame::new(title, gtk::AccessibleRole::Group);
        frame.root.set_width_request(width.pixels() - 2);
        widget.set_child(Some(&frame.root));
        widget.set_parent(trigger);
        // A popover set on a plain widget must leave it before the widget is finalized.
        let weak = widget.downgrade();
        trigger.connect_destroy(move |_| {
            if let Some(widget) = weak.upgrade() {
                widget.unparent();
            }
        });
        let state = Rc::new(State {
            trigger: trigger.as_ref().downgrade(),
            width,
            side: Cell::new(gtk::PositionType::Bottom),
            initial: RefCell::default(),
            back: RefCell::default(),
        });
        dismiss_on_escape(&widget);
        keep_tab_inside(&widget);
        let closed = state.clone();
        widget.connect_closed(move |widget| {
            let (widget, state) = (widget.clone(), closed.clone());
            // GTK moves the focus itself while it hides a popover, so this comes after.
            glib::idle_add_local_once(move || give_focus_back(&widget, &state));
        });
        Self {
            widget,
            frame,
            state,
        }
    }

    pub(crate) fn set_subtitle(&self, subtitle: &str) {
        self.frame.header.set_subtitle(Some(subtitle));
        self.widget
            .update_property(&[gtk::accessible::Property::Description(subtitle)]);
    }

    /// The side of the trigger to open on, when the window has room for it.
    pub(crate) fn set_side(&self, side: gtk::PositionType) {
        self.state.side.set(side);
    }

    /// What takes the focus on open instead of the first control of the body.
    pub(crate) fn set_initial_focus(&self, widget: &impl IsA<gtk::Widget>) {
        *self.state.initial.borrow_mut() = Some(widget.as_ref().downgrade());
    }

    /// Opens beside the trigger, no taller than the room there, and takes the focus.
    pub(crate) fn open(&self) {
        let Some(trigger) = self.state.trigger.upgrade() else {
            return;
        };
        if !self.widget.get_visible() {
            if let Some(window) = trigger.root().and_downcast::<gtk::Window>() {
                *self.state.back.borrow_mut() =
                    gtk::prelude::GtkWindowExt::focus(&window).map(|focus| focus.downgrade());
                let (side, room) = room(&trigger, &window, self.state.side.get());
                self.widget.set_position(side);
                // The popover's 1px edge is around the frame.
                self.frame.fit(self.state.width.pixels() - 2, room - 2);
            }
        }
        self.widget.popup();
        self.focus_in();
    }

    pub(crate) fn close(&self) {
        self.widget.popdown();
    }

    fn focus_in(&self) {
        let initial = self.state.initial.borrow().clone();
        if initial
            .and_then(|widget| widget.upgrade())
            .is_some_and(|widget| widget.grab_focus())
        {
            return;
        }
        for part in [&self.frame.top, &self.frame.body, &self.frame.footer.root] {
            if focus_first(part.upcast_ref()) {
                return;
            }
        }
    }
}

/// Gives the focus to the first control under `widget` that takes it. A `GtkBox` does not pass
/// `grab_focus` on, and `child_focus` needs an allocation nothing has right after `popup`.
fn focus_first(widget: &gtk::Widget) -> bool {
    if !widget.get_visible() || !widget.is_sensitive() {
        return false;
    }
    if widget.is_focusable() && widget.grab_focus() {
        return true;
    }
    let mut child = widget.first_child();
    while let Some(current) = child {
        if focus_first(&current) {
            return true;
        }
        child = current.next_sibling();
    }
    false
}

/// The side to open on and the height there is for it: the side asked for while it is
/// comfortable or the larger one, else the opposite side. Beside the trigger the whole window's
/// height is there.
fn room(
    trigger: &gtk::Widget,
    window: &gtk::Window,
    side: gtk::PositionType,
) -> (gtk::PositionType, i32) {
    use gtk::PositionType::{Bottom, Top};
    let whole = window.height() - 2 * MARGIN;
    if !matches!(side, Top | Bottom) {
        return (side, whole);
    }
    let Some(bounds) = trigger.compute_bounds(window) else {
        return (side, whole);
    };
    let below = window.height() - (bounds.y() + bounds.height()).ceil() as i32 - MARGIN;
    let above = bounds.y().floor() as i32 - MARGIN;
    let (asked, other, opposite) = match side {
        Top => (above, below, Bottom),
        _ => (below, above, Top),
    };
    if asked >= COMFORTABLE || asked >= other {
        (side, asked)
    } else {
        (opposite, other)
    }
}

/// Escape closes the popover, with autohide or without it.
fn dismiss_on_escape(popover: &gtk::Popover) {
    let escape = gtk::ShortcutController::new();
    escape.add_shortcut(gtk::Shortcut::new(
        gtk::ShortcutTrigger::parse_string("Escape"),
        Some(gtk::CallbackAction::new(|widget, _| {
            if let Some(popover) = widget.downcast_ref::<gtk::Popover>() {
                popover.popdown();
            }
            glib::Propagation::Stop
        })),
    ));
    popover.add_controller(escape);
}

/// Tab and Shift+Tab go round the popover's own controls, also while it does not autohide.
fn keep_tab_inside(popover: &gtk::Popover) {
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let weak = popover.downgrade();
    keys.connect_key_pressed(move |_, key, _, modifiers| {
        let backward = match key {
            gtk::gdk::Key::Tab => modifiers.contains(gtk::gdk::ModifierType::SHIFT_MASK),
            gtk::gdk::Key::ISO_Left_Tab => true,
            _ => return glib::Propagation::Proceed,
        };
        let Some(popover) = weak.upgrade() else {
            return glib::Propagation::Proceed;
        };
        let window = popover.root().and_downcast::<gtk::Window>();
        let types_tabs = window
            .as_ref()
            .and_then(gtk::prelude::GtkWindowExt::focus)
            .and_downcast::<gtk::TextView>()
            .is_some_and(|text| text.accepts_tab());
        let (Some(window), Some(content), false) = (window, popover.child(), types_tabs) else {
            return glib::Propagation::Proceed;
        };
        let direction = if backward {
            gtk::DirectionType::TabBackward
        } else {
            gtk::DirectionType::TabForward
        };
        if !content.child_focus(direction) {
            // Past the end: start again from the other one.
            gtk::prelude::GtkWindowExt::set_focus(&window, None::<&gtk::Widget>);
            content.child_focus(direction);
        }
        glib::Propagation::Stop
    });
    popover.add_controller(keys);
}

/// Returns the focus to where it was, unless something else has taken it meanwhile (such as the
/// popover a menu row opened).
fn give_focus_back(popover: &gtk::Popover, state: &State) {
    if popover.get_visible() {
        return;
    }
    let back = state.back.take().and_then(|widget| widget.upgrade());
    let trigger = state.trigger.upgrade();
    let Some(window) = popover.root().and_downcast::<gtk::Window>() else {
        return;
    };
    let taken = gtk::prelude::GtkWindowExt::focus(&window).is_some_and(|focus| {
        !(focus.is_ancestor(popover)
            || focus == *popover.upcast_ref::<gtk::Widget>()
            || Some(&focus) == trigger.as_ref())
    });
    if taken {
        return;
    }
    if !back.is_some_and(|widget| widget.is_mapped() && widget.grab_focus()) {
        if let Some(trigger) = trigger {
            trigger.grab_focus();
        }
    }
}
