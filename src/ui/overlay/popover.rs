//! Popovers of the guided overlays: one of three widths, attached to the widget that opened it,
//! bounded by the window, with the focus taken in on open and given back on close. A Wayland
//! compositor may dismiss any popup when its window loses the focus, so one that does not autohide
//! comes back with the focus, until it is closed for good. A form, which holds typed text, is such
//! a popover ([`Popover::set_form`]).
use super::*;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

/// Free space kept between a popover and the window's edges.
const MARGIN: i32 = 8;
/// A side with at least this much room keeps the popover where it was asked for.
const COMFORTABLE: i32 = 260;
/// How long a window may keep the focus after a popover that does not autohide was hidden by
/// something else, before that no longer counts as a dismissal for losing it.
const FOCUS_GRACE: Duration = Duration::from_secs(1);
/// The name of the controller a form puts on its window to hear a click elsewhere.
const ELSEWHERE: &str = "form-click-elsewhere";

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
    frame: Frame,
    trigger: glib::WeakRef<gtk::Widget>,
    width: Width,
    side: Cell<gtk::PositionType>,
    initial: RefCell<Option<glib::WeakRef<gtk::Widget>>>,
    /// The widget inside the parent that the popover opens beside, when not the parent itself.
    anchor: RefCell<Option<glib::WeakRef<gtk::Widget>>>,
    /// Where the focus was before the popover took it.
    back: RefCell<Option<glib::WeakRef<gtk::Widget>>>,
    /// Set while the app itself closes the popover, to tell that from the compositor doing it.
    closing: Cell<bool>,
    /// What waits to bring the popover back while it is set aside.
    aside: RefCell<Option<Aside>>,
    /// Who hears that the popover was closed for good.
    dismissed: RefCell<Vec<Rc<dyn Fn()>>>,
    /// Holds typed text: see [`Popover::set_form`].
    form: Cell<bool>,
    /// The form's window is watched for clicks and for losing the focus.
    watched: Cell<bool>,
    /// The window lost the focus while the form was open: the next press in it comes back.
    away: Cell<bool>,
    /// What last had the focus inside the form, for it to return there.
    typing: RefCell<Option<glib::WeakRef<gtk::Widget>>>,
}

/// A popover set aside: the window watched for its focus.
struct Aside {
    window: glib::WeakRef<gtk::Window>,
    handler: glib::SignalHandlerId,
    /// Running while the window still has the focus: unless it loses it first, the popover is
    /// closed for good. `None` once the focus has left.
    grace: Option<glib::SourceId>,
}

impl Popover {
    /// A popover of `trigger`, which stays its parent. It autohides; [`Self::widget`] can turn
    /// that off for a form that opens a file chooser, which then stays open until it is closed
    /// here, returning after a compositor dismisses it.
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
            frame: frame.clone(),
            trigger: trigger.as_ref().downgrade(),
            width,
            side: Cell::new(gtk::PositionType::Bottom),
            initial: RefCell::default(),
            anchor: RefCell::default(),
            back: RefCell::default(),
            closing: Cell::new(false),
            aside: RefCell::default(),
            dismissed: RefCell::default(),
            form: Cell::new(false),
            watched: Cell::new(false),
            away: Cell::new(false),
            typing: RefCell::default(),
        });
        dismiss_on_escape(&widget, &state);
        keep_tab_inside(&widget);
        let closed = state.clone();
        widget.connect_closed(move |widget| {
            if !set_aside(widget, &closed) {
                closed_for_good(widget, &closed);
            }
        });
        Self {
            widget,
            frame,
            state,
        }
    }

    /// Marks it as a form, whose typed text must not be lost by leaving the window for a moment,
    /// for instance to copy a password from another one. It does not autohide, so it comes back
    /// when a compositor dismisses it with the window's focus. Inside the window it closes as
    /// any popover does: Escape, its own controls, or a click elsewhere, which does nothing else.
    /// The first click back in a window that had lost the focus never closes it.
    pub(crate) fn set_form(&self) {
        self.widget.set_autohide(false);
        self.state.form.set(true);
    }

    pub(crate) fn set_title(&self, title: &str) {
        self.frame.header.title.set_text(title);
        self.widget
            .update_property(&[gtk::accessible::Property::Label(title)]);
    }

    /// Opens beside `anchor`, a widget inside the popover's parent, instead of the parent. A
    /// plain widget such as a label never positions its popover again; a box does.
    pub(crate) fn set_anchor(&self, anchor: &impl IsA<gtk::Widget>) {
        *self.state.anchor.borrow_mut() = Some(anchor.as_ref().downgrade());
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

    /// Bounds it by the room beside its anchor again, for content that changed while it is open.
    pub(crate) fn refit(&self) {
        if let Some(parent) = self.state.trigger.upgrade() {
            place(&self.widget, &self.state, &parent);
        }
    }

    /// Opens beside the trigger, no taller than the room there, and takes the focus.
    pub(crate) fn open(&self) {
        let Some(parent) = self.state.trigger.upgrade() else {
            return;
        };
        self.state.forget_aside();
        if !self.widget.get_visible() {
            if let Some(window) = parent.root().and_downcast::<gtk::Window>() {
                *self.state.back.borrow_mut() =
                    gtk::prelude::GtkWindowExt::focus(&window).map(|focus| focus.downgrade());
            }
            place(&self.widget, &self.state, &parent);
        }
        self.state.typing.take();
        self.widget.popup();
        self.state.away.set(false);
        if self.state.form.get() {
            watch_window(&self.widget, &self.state);
        }
        focus_in(&self.state);
    }

    /// Whether something other than the app hid it, without autohide, and it may still come back.
    pub(crate) fn is_set_aside(&self) -> bool {
        self.state.aside.borrow().is_some()
    }

    /// Run `notify` whenever the popover is closed for good: by the app, Escape or autohide, or
    /// by a dismissal it does not come back from. Setting it aside is not closing it.
    pub(crate) fn connect_dismissed(&self, notify: impl Fn() + 'static) {
        self.state.dismissed.borrow_mut().push(Rc::new(notify));
    }

    /// Closes it. The focus goes back where it was if the popover had it.
    pub(crate) fn close(&self) {
        dismiss(&self.widget, &self.state);
    }

    /// [`Self::close`] for one of the popover's own controls to call, without keeping it alive.
    pub(crate) fn closer(&self) -> impl Fn() + 'static {
        let widget = self.widget.downgrade();
        let state = Rc::downgrade(&self.state);
        move || {
            if let (Some(widget), Some(state)) = (widget.upgrade(), state.upgrade()) {
                dismiss(&widget, &state);
            }
        }
    }
}

impl State {
    fn anchor(&self) -> Option<gtk::Widget> {
        self.anchor
            .borrow()
            .as_ref()
            .and_then(|anchor| anchor.upgrade())
    }

    /// Stops waiting to bring the popover back; whether it was waiting.
    fn forget_aside(&self) -> bool {
        let Some(aside) = self.aside.take() else {
            return false;
        };
        if let Some(grace) = aside.grace {
            grace.remove();
        }
        if let Some(window) = aside.window.upgrade() {
            window.disconnect(aside.handler);
        }
        true
    }

    /// The window lost the focus: the popover set aside is to come back with it.
    fn focus_left(&self) {
        let grace = self
            .aside
            .borrow_mut()
            .as_mut()
            .and_then(|a| a.grace.take());
        if let Some(grace) = grace {
            grace.remove();
        }
    }

    /// Whether `focus` is on the menu button that shows this popover: GTK moves it there as the
    /// popover closes, which is no one else taking it.
    fn on_menu_button(&self, focus: &gtk::Widget) -> bool {
        self.trigger
            .upgrade()
            .filter(|trigger| trigger.is::<gtk::MenuButton>())
            .is_some_and(|button| focus.is_ancestor(&button))
    }

    fn notify_dismissed(&self) {
        let listeners = self.dismissed.borrow().clone();
        for notify in listeners {
            notify();
        }
    }
}

/// What follows a close that is final.
fn closed_for_good(popover: &gtk::Popover, state: &Rc<State>) {
    state.notify_dismissed();
    let (widget, state) = (popover.clone(), state.clone());
    // Closed by GTK (a click outside): should it leave the focus nowhere, after it has finished
    // moving it, it goes back.
    glib::idle_add_local_once(move || {
        let nobody_took_it =
            focused(&widget).is_none_or(|f| inside(&f, &widget) || state.on_menu_button(&f));
        if !widget.get_visible() && nobody_took_it {
            give_focus_back(&widget, &state);
        }
    });
}

/// Points the popover beside its anchor and bounds its height by the room there.
fn place(popover: &gtk::Popover, state: &State, parent: &gtk::Widget) {
    let anchor = state.anchor().unwrap_or_else(|| parent.clone());
    let beside = anchor
        .compute_bounds(parent)
        .filter(|_| &anchor != parent)
        .map(|bounds| {
            gtk::gdk::Rectangle::new(
                bounds.x() as i32,
                bounds.y() as i32,
                bounds.width() as i32,
                bounds.height() as i32,
            )
        });
    popover.set_pointing_to(beside.as_ref());
    if let Some(window) = parent.root().and_downcast::<gtk::Window>() {
        let (side, room) = room(&anchor, &window, state.side.get());
        popover.set_position(side);
        // The popover's 1px edge is around the frame.
        state.frame.fit(state.width.pixels() - 2, room - 2);
    }
}

/// Gives the focus to what asked for it, else to the first control of the popover.
fn focus_in(state: &State) {
    let frame = &state.frame;
    let initial = state.initial.borrow().clone();
    if !initial
        .and_then(|widget| widget.upgrade())
        .is_some_and(|widget| widget.grab_focus())
    {
        for part in [&frame.top, &frame.body, &frame.footer.root] {
            if focus_first(part.upcast_ref()) {
                break;
            }
        }
    }
    // GTK may have focused a selectable label on the way, which selects its text.
    deselect(frame.root.upcast_ref());
}

/// A popover that does not autohide stays open until the app closes it. When it is closed by
/// something else, as a Wayland compositor does to the popups of a window losing the focus to a
/// file chooser, it waits for the window and comes back as it was. The compositor's dismissal
/// may arrive while the window still reports the focus, so then the window has [`FOCUS_GRACE`]
/// to lose it, or the popover stays closed.
fn set_aside(popover: &gtk::Popover, state: &Rc<State>) -> bool {
    let Some(window) = popover.root().and_downcast::<gtk::Window>() else {
        return false;
    };
    if state.closing.get() || popover.is_autohide() {
        return false;
    }
    let (weak, waiting) = (popover.downgrade(), Rc::downgrade(state));
    let handler = window.connect_is_active_notify(move |window| {
        if !window.is_active() {
            if let Some(state) = waiting.upgrade() {
                state.focus_left();
            }
            return;
        }
        let (weak, waiting) = (weak.clone(), waiting.clone());
        // On the window's next frame: a window shown again is not configured before it, and a
        // popup of an unconfigured window stalls GDK's Wayland backend.
        window.add_tick_callback(move |window, _| {
            if let (Some(popover), Some(state)) = (weak.upgrade(), waiting.upgrade()) {
                if window.is_active() {
                    come_back(&popover, &state);
                }
            }
            glib::ControlFlow::Break
        });
    });
    let grace = window.is_active().then(|| await_focus_loss(popover, state));
    state.forget_aside();
    *state.aside.borrow_mut() = Some(Aside {
        window: window.downgrade(),
        handler,
        grace,
    });
    true
}

/// Closes the popover set aside for good, unless the window loses the focus within the grace.
fn await_focus_loss(popover: &gtk::Popover, state: &Rc<State>) -> glib::SourceId {
    let (popover, state) = (popover.downgrade(), Rc::downgrade(state));
    // Low priority: what the compositor already sent is handled first, however late this runs.
    glib::timeout_add_local_full(FOCUS_GRACE, glib::Priority::LOW, move || {
        if let (Some(popover), Some(state)) = (popover.upgrade(), state.upgrade()) {
            // This source is ending, so it must not be removed.
            if let Some(aside) = state.aside.borrow_mut().as_mut() {
                aside.grace = None;
            }
            state.forget_aside();
            closed_for_good(&popover, &state);
        }
        glib::ControlFlow::Break
    })
}

/// What autohide does for a press elsewhere, without what it does to a window losing the focus:
/// the window of an open form is watched for both, and for where the typing is.
fn watch_window(popover: &gtk::Popover, state: &Rc<State>) {
    let Some(window) = popover.root().and_downcast::<gtk::Window>() else {
        return;
    };
    if state.watched.replace(true) {
        return;
    }
    let (weak, held) = (popover.downgrade(), Rc::downgrade(state));
    window.connect_is_active_notify(move |window| {
        let (Some(popover), Some(state)) = (weak.upgrade(), held.upgrade()) else {
            return;
        };
        if !window.is_active() && (popover.get_visible() || state.aside.borrow().is_some()) {
            state.away.set(true);
        }
    });
    let (weak, held) = (popover.downgrade(), Rc::downgrade(state));
    window.connect_focus_widget_notify(move |window| {
        let (Some(popover), Some(state)) = (weak.upgrade(), held.upgrade()) else {
            return;
        };
        let focus = gtk::prelude::GtkWindowExt::focus(window);
        if let Some(focus) = focus.filter(|focus| focus.is_ancestor(&popover)) {
            state.typing.replace(Some(focus.downgrade()));
        }
    });
    let press = gtk::GestureClick::new();
    press.set_name(Some(ELSEWHERE));
    press.set_button(0);
    // Before every control, so that a press that closes the form does nothing else.
    press.set_propagation_phase(gtk::PropagationPhase::Capture);
    let (weak, held) = (popover.downgrade(), Rc::downgrade(state));
    press.connect_pressed(move |press, _, _, _| {
        if let (Some(popover), Some(state)) = (weak.upgrade(), held.upgrade()) {
            pressed_in_window(press, &popover, &state);
        }
    });
    window.add_controller(press);
}

/// A press in the window of a form. On the form, or on a popup opened from it, it is the form's.
/// Elsewhere it closes the form, unless it is the one that comes back to the window: that one
/// leaves the form, which may still be on its way back, as it was. Either way it stops here.
fn pressed_in_window(press: &gtk::GestureClick, popover: &gtk::Popover, state: &State) {
    let coming_back = state.away.replace(false);
    let surface = press.current_event().and_then(|event| event.surface());
    let window = popover.root().and_downcast::<gtk::Window>();
    // A press on a popup reports the popup's surface, not the window's.
    if surface.is_some() && surface != window.and_then(|window| window.surface()) {
        return;
    }
    let shown = popover.get_visible();
    if coming_back && (shown || state.aside.borrow().is_some()) {
        press.set_state(gtk::EventSequenceState::Claimed);
    } else if shown {
        press.set_state(gtk::EventSequenceState::Claimed);
        dismiss(popover, state);
    }
}

/// Opens a popover that was set aside as it was, unless it was closed or opened since.
fn come_back(popover: &gtk::Popover, state: &State) {
    if state.aside.borrow().is_none() {
        return;
    }
    state.forget_aside();
    let Some(parent) = state.trigger.upgrade() else {
        return;
    };
    // A form keeps what was typed: without what it opened beside, it opens beside its parent.
    if state.form.get() && state.anchor().is_some_and(|anchor| !anchor.is_mapped()) {
        state.anchor.take();
    }
    // What it opened beside may be hidden by now: then this close was the final one.
    if state.anchor().unwrap_or_else(|| parent.clone()).is_mapped() {
        place(popover, state, &parent);
        popover.popup();
        if !resume_typing(popover, state) {
            focus_in(state);
        }
    } else {
        state.notify_dismissed();
    }
}

/// Puts the keyboard back where it was in a form that returns; whether it could. An entry keeps
/// its caret: taking the focus anew would select its text, for what is pasted next to replace.
fn resume_typing(popover: &gtk::Popover, state: &State) -> bool {
    // The borrow ends here: taking the focus reports it, which writes it down again.
    let typing = state
        .typing
        .borrow()
        .as_ref()
        .and_then(|typing| typing.upgrade());
    let Some(widget) = typing.filter(|widget| widget.is_ancestor(popover)) else {
        return false;
    };
    match widget.downcast_ref::<gtk::Text>() {
        Some(text) => text.grab_focus_without_selecting(),
        None => widget.grab_focus(),
    }
}

/// Clears what is selected in the selectable labels under `widget`.
fn deselect(widget: &gtk::Widget) {
    if let Some(label) = widget.downcast_ref::<Label>() {
        if label.is_selectable() {
            label.select_region(0, 0);
        }
        return;
    }
    let mut child = widget.first_child();
    while let Some(current) = child {
        deselect(&current);
        child = current.next_sibling();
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
fn dismiss_on_escape(popover: &gtk::Popover, state: &Rc<State>) {
    let escape = gtk::ShortcutController::new();
    let state = Rc::downgrade(state);
    escape.add_shortcut(gtk::Shortcut::new(
        gtk::ShortcutTrigger::parse_string("Escape"),
        Some(gtk::CallbackAction::new(move |widget, _| {
            if let (Some(popover), Some(state)) =
                (widget.downcast_ref::<gtk::Popover>(), state.upgrade())
            {
                dismiss(popover, &state);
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
        let focus = window.as_ref().and_then(gtk::prelude::GtkWindowExt::focus);
        // A popover or a list opened from inside this one keeps its own Tab, and a text view
        // that types tabs keeps it too.
        let nested = focus
            .as_ref()
            .and_then(|focus| focus.ancestor(gtk::Popover::static_type()))
            .is_some_and(|inner| {
                inner != *popover.upcast_ref::<gtk::Widget>() && inner.is_ancestor(&popover)
            });
        let types_tabs = focus
            .and_downcast::<gtk::TextView>()
            .is_some_and(|text| text.accepts_tab());
        let (Some(window), Some(content), false) = (window, popover.child(), nested || types_tabs)
        else {
            return glib::Propagation::Proceed;
        };
        // Taking the key here skips GTK's own handling, which is what shows the focus ring.
        gtk::prelude::GtkWindowExt::set_focus_visible(&window, true);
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

fn focused(popover: &gtk::Popover) -> Option<gtk::Widget> {
    let window = popover.root().and_downcast::<gtk::Window>()?;
    gtk::prelude::GtkWindowExt::focus(&window)
}

fn inside(focus: &gtk::Widget, popover: &gtk::Popover) -> bool {
    focus == popover.upcast_ref::<gtk::Widget>() || focus.is_ancestor(popover)
}

/// Closes the popover. Whether it had the focus is asked first, since GTK moves it while hiding:
/// if it had, the focus returns where it was; if something else had it, such as the popover a
/// menu row opened or the key just clicked, it is left alone.
fn dismiss(popover: &gtk::Popover, state: &State) {
    // Set aside, it is hidden already and will not report `closed` again.
    let was_aside = state.forget_aside();
    let had_focus = focused(popover).is_some_and(|focus| inside(&focus, popover));
    state.closing.set(true);
    popover.popdown();
    state.closing.set(false);
    if had_focus {
        give_focus_back(popover, state);
    }
    if was_aside {
        state.notify_dismissed();
    }
}

fn give_focus_back(popover: &gtk::Popover, state: &State) {
    let back = state.back.take().and_then(|widget| widget.upgrade());
    if !back.is_some_and(|widget| {
        !inside(&widget, popover) && widget.is_mapped() && widget.grab_focus()
    }) {
        if let Some(widget) = state.anchor().or_else(|| state.trigger.upgrade()) {
            widget.grab_focus();
        }
    }
}
