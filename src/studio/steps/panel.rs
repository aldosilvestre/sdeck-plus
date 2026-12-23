//! The step panel: a live preview with its event selector, three collapsible steps and a footer.
//! In a tall window the preview stays above the scroller of the steps; in a short one it scrolls
//! with them.
#[cfg(test)]
use super::events::EventsLayout;
use super::{
    events::{EventChoice, EventSelector},
    frame::WidthRange,
    scroll,
    step::{Step, StepRow, StepState},
    wrap::EndRow,
    PANEL_MIN_WIDTH, PANEL_WIDTH,
};
use gtk::{glib, prelude::*, Box as GtkBox, Image, Label, Orientation};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

/// The three places of the footer that hold what the caller already has: its buttons.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FooterSlot {
    Remove,
    Undo,
    Test,
}

impl FooterSlot {
    const ALL: [FooterSlot; 3] = [FooterSlot::Remove, FooterSlot::Undo, FooterSlot::Test];

    fn index(self) -> usize {
        match self {
            FooterSlot::Remove => 0,
            FooterSlot::Undo => 1,
            FooterSlot::Test => 2,
        }
    }
}

/// How the status line reads: a mark and a tone, never colour alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StatusTone {
    /// Plain text, no mark.
    Neutral,
    /// A check: "Autosaved".
    Ok,
    /// A warning mark: something is missing, the previous binding stays active.
    Warning,
    /// An error mark: a failed save.
    Error,
}

/// From this window height the preview stays in view while the steps scroll under it; below
/// it, the preview scrolls with them (the artboard's `@media (min-height: 640px)`).
const PIN_PREVIEW_FROM: i32 = 640;

/// How far one unit of a touchpad's scroll moves the steps, as a scrolled window moves.
const SURFACE_STEP: f64 = 2.5;

/// The body's pages.
const STEPS: &str = "steps";
const IDLE: &str = "idle";

/// What hears a step that opened (`true`) or closed.
type Toggled = Rc<dyn Fn(Step, bool)>;

struct Inner {
    frame: WidthRange,
    /// The steps, or what the caller shows while no control is chosen.
    body: gtk::Stack,
    /// The preview with its caption and events: in `pin` or at the top of `flow`.
    preview: GtkBox,
    /// Above the steps' scroller, shown only while the preview stands there.
    pin_area: gtk::ScrolledWindow,
    pin: GtkBox,
    /// What the steps' scroller shows.
    flow: GtkBox,
    pinned: Cell<bool>,
    scroll: gtk::ScrolledWindow,
    face: GtkBox,
    title: Label,
    summary: Label,
    events: EventSelector,
    steps: Vec<StepRow>,
    /// Which opened step still has its scroll into view to run (the latest one wins).
    ticket: Rc<Cell<u32>>,
    toggled: RefCell<Vec<Toggled>>,
    status_row: GtkBox,
    status_icon: Image,
    status: Label,
    slots: Vec<GtkBox>,
}

/// The right-hand column of the guided workspace. Cheap to clone: clones share one panel.
///
/// Keep it (or a clone) for as long as its widget is shown: the widgets hold no strong reference
/// back, so once the last clone is gone the headers and segments stop answering.
#[derive(Clone)]
pub(crate) struct StepPanel {
    inner: Rc<Inner>,
}

impl StepPanel {
    pub(crate) fn new() -> Self {
        let root = GtkBox::builder()
            .orientation(Orientation::Vertical)
            .accessible_role(gtk::AccessibleRole::Group)
            .build();
        root.add_css_class("step-panel");
        root.update_property(&[gtk::accessible::Property::Label("Control settings")]);

        // The live preview of the control with its caption and events.
        let face = GtkBox::new(Orientation::Horizontal, 0);
        face.add_css_class("step-face");
        face.set_halign(gtk::Align::Center);
        let title = Label::builder()
            .xalign(0.5)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .accessible_role(gtk::AccessibleRole::Heading)
            .build();
        title.add_css_class("step-caption-title");
        let summary = Label::builder()
            .xalign(0.5)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        summary.add_css_class("step-caption-summary");
        let caption = GtkBox::new(Orientation::Vertical, 0);
        caption.append(&title);
        caption.append(&summary);
        let events = EventSelector::new();
        let preview = GtkBox::new(Orientation::Vertical, 10);
        preview.add_css_class("step-preview");
        preview.append(&face);
        preview.append(&caption);
        preview.append(events.widget());
        // Set, not left to the children: a caller's expanding widget must not stretch the card
        // or the steps over the panel's spare height.
        preview.set_vexpand(false);

        // The steps, one bordered list.
        let list = GtkBox::new(Orientation::Vertical, 0);
        list.add_css_class("step-list");
        list.set_vexpand(false);
        list.set_overflow(gtk::Overflow::Hidden);
        let steps: Vec<StepRow> = Step::ALL.into_iter().map(StepRow::new).collect();
        for row in &steps {
            list.append(&row.root);
        }
        let flow = GtkBox::new(Orientation::Vertical, 12);
        flow.add_css_class("step-flow");
        flow.append(&preview);
        flow.append(&list);
        // Where the preview stands in a tall window. It takes the height it needs there, but
        // adds nothing to the smallest height the window allows.
        let pin = GtkBox::new(Orientation::Vertical, 0);
        pin.add_css_class("step-pin");
        let pin_area = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vscrollbar_policy(gtk::PolicyType::External)
            .propagate_natural_height(true)
            .child(&pin)
            .visible(false)
            .build();
        // The scroller of the steps (and, in a short window, of the preview); the footer is
        // outside it. Its viewport gives the content its natural height: with the minimum (the
        // default), a short panel would squeeze the lists inside the steps instead of
        // scrolling.
        let viewport = gtk::Viewport::builder()
            .vscroll_policy(gtk::ScrollablePolicy::Natural)
            .child(&flow)
            .build();
        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vscrollbar_policy(gtk::PolicyType::Automatic)
            .vexpand(true)
            .min_content_height(96)
            .child(&viewport)
            .build();
        scroll.add_css_class("step-scroll");

        forward_wheel(&pin_area, &scroll);

        // The footer: a status line above the caller's buttons, which end the line under it and
        // wrap when they do not fit.
        let status_icon = Image::new();
        status_icon.set_pixel_size(14);
        // What is missing must be readable: the status wraps before it is cut.
        let status = Label::builder()
            .xalign(0.0)
            .hexpand(true)
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .lines(3)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .accessible_role(gtk::AccessibleRole::Status)
            .build();
        status.add_css_class("step-status");
        let status_row = GtkBox::new(Orientation::Horizontal, 6);
        status_row.add_css_class("step-status-row");
        status_row.append(&status_icon);
        status_row.append(&status);
        status_row.set_visible(false);
        let actions = EndRow::new();
        actions.add_css_class("step-actions");
        actions.update_property(&[gtk::accessible::Property::Label("Control actions")]);
        let mut slots = Vec::new();
        for _ in FooterSlot::ALL {
            let slot = GtkBox::new(Orientation::Horizontal, 0);
            slot.set_visible(false);
            actions.append(&slot);
            slots.push(slot);
        }
        let footer = GtkBox::new(Orientation::Vertical, 4);
        footer.add_css_class("step-footer");
        footer.append(&status_row);
        footer.append(&actions);

        let body = gtk::Stack::builder()
            .hhomogeneous(false)
            .vhomogeneous(false)
            .vexpand(true)
            .build();
        let page = GtkBox::new(Orientation::Vertical, 0);
        page.append(&pin_area);
        page.append(&scroll);
        body.add_named(&page, Some(STEPS));
        // Draws nothing: it reports when the height of the body, and so of the window, changes.
        let probe = gtk::DrawingArea::builder()
            .can_target(false)
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        let watched = gtk::Overlay::new();
        watched.set_child(Some(&body));
        watched.add_overlay(&probe);
        root.append(&watched);
        root.append(&footer);
        let frame = WidthRange::new(&root, PANEL_MIN_WIDTH, PANEL_WIDTH);
        let inner = Rc::new(Inner {
            frame,
            body,
            preview,
            pin_area,
            pin,
            flow,
            pinned: Cell::new(false),
            scroll,
            face,
            title,
            summary,
            events,
            steps,
            ticket: Rc::default(),
            toggled: RefCell::default(),
            status_row,
            status_icon,
            status,
            slots,
        });
        for row in &inner.steps {
            let (weak, step) = (Rc::downgrade(&inner), row.step);
            row.header.connect_clicked(move |_| {
                if let Some(inner) = weak.upgrade() {
                    let open = !inner.row(step).is_open();
                    inner.set_open(step, open);
                }
            });
        }
        inner.renumber();
        let weak = Rc::downgrade(&inner);
        probe.connect_resize(move |probe, _, _| {
            let Some(inner) = weak.upgrade() else { return };
            if tall_window(probe) == inner.pinned.get() {
                return;
            }
            // Not while the panel is being laid out: moving the preview asks for a new layout.
            let (weak, probe) = (Rc::downgrade(&inner), probe.downgrade());
            glib::idle_add_local_once(move || {
                if let (Some(inner), Some(probe)) = (weak.upgrade(), probe.upgrade()) {
                    inner.pin_preview(tall_window(&probe));
                }
            });
        });
        Self { inner }
    }

    /// The panel, to put in the window's right column. It asks for 340 px, and 318 px when the
    /// window is short of room.
    pub(crate) fn widget(&self) -> &gtk::Widget {
        self.inner.frame.upcast_ref()
    }

    // --- With no control chosen ---

    /// What stands in the steps' place while no control is chosen; the footer stays.
    pub(crate) fn set_idle_view(&self, view: &gtk::Widget) {
        if let Some(old) = self.inner.body.child_by_name(IDLE) {
            self.inner.body.remove(&old);
        }
        self.inner.body.add_named(view, Some(IDLE));
    }

    /// Shows the idle view, or the control's preview and steps.
    pub(crate) fn show_idle(&self, idle: bool) {
        self.inner
            .body
            .set_visible_child_name(if idle { IDLE } else { STEPS });
    }

    // --- The preview and its caption ---

    /// The large live preview: any widget, centred. `None` empties the slot.
    pub(crate) fn set_preview(&self, preview: Option<&gtk::Widget>) {
        let face = &self.inner.face;
        while let Some(child) = face.first_child() {
            face.remove(&child);
        }
        if let Some(preview) = preview {
            face.append(preview);
        }
    }

    /// The control's name ("Key 1"), under the preview.
    pub(crate) fn set_title(&self, text: &str) {
        self.inner.title.set_text(text);
        self.inner.title.set_tooltip_text(Some(text));
    }

    /// What the title says on hover, such as where the control is.
    pub(crate) fn set_title_tooltip(&self, text: &str) {
        self.inner.title.set_tooltip_text(Some(text));
    }

    /// One line under the title: the event and what it does.
    pub(crate) fn set_summary(&self, text: &str) {
        self.inner.summary.set_text(text);
        self.inner.summary.set_tooltip_text(Some(text));
        self.inner.summary.set_visible(!text.is_empty());
    }

    // --- Events ---

    /// Replaces the events under the preview; `active` is the one shown as chosen. Nothing is
    /// reported. With fewer than two events there is nothing to choose and nothing is shown.
    pub(crate) fn set_events(&self, events: Vec<EventChoice>, active: Option<&str>) {
        self.inner.events.set_events(events, active);
    }

    /// Shows `id` as the chosen event, reporting nothing. `false` for an unknown event.
    #[cfg(test)]
    pub(crate) fn set_active_event(&self, id: &str) -> bool {
        self.inner.events.set_active(id)
    }

    #[cfg(test)]
    pub(crate) fn active_event(&self) -> Option<String> {
        self.inner.events.active()
    }

    /// How the events show now: segments, a drop-down when they do not fit, or not at all.
    #[cfg(test)]
    pub(crate) fn events_layout(&self) -> EventsLayout {
        self.inner.events.layout()
    }

    /// Reports the id of the event the user chose (not one set by the caller).
    pub(crate) fn connect_event_changed(&self, handler: impl Fn(&str) + 'static) {
        self.inner.events.connect_changed(handler);
    }

    // --- Steps ---

    /// Where a step's widgets go: the caller appends its existing forms here.
    pub(crate) fn content(&self, step: Step) -> &GtkBox {
        &self.inner.row(step).body
    }

    /// Shows or hides a step the control does or does not support. The steps that stay are
    /// numbered 1, 2, ... in order. Hiding an open step closes it.
    pub(crate) fn set_step_visible(&self, step: Step, visible: bool) {
        if !visible {
            // Closed while it is still shown, so it is reported like any other closing.
            self.inner.set_open(step, false);
        }
        self.inner.row(step).set_shown(visible);
        self.inner.renumber();
    }

    pub(crate) fn is_step_visible(&self, step: Step) -> bool {
        self.inner.row(step).is_shown()
    }

    /// The number a step's badge reads now.
    #[cfg(test)]
    pub(crate) fn step_number(&self, step: Step) -> usize {
        self.inner.row(step).position()
    }

    /// The one line under a step's title.
    pub(crate) fn set_step_summary(&self, step: Step, text: &str) {
        self.inner.row(step).set_summary(text);
    }

    #[cfg(test)]
    pub(crate) fn step_summary(&self, step: Step) -> String {
        self.inner.row(step).summary()
    }

    pub(crate) fn set_step_state(&self, step: Step, state: StepState) {
        self.inner.row(step).set_state(state);
    }

    #[cfg(test)]
    pub(crate) fn step_state(&self, step: Step) -> StepState {
        self.inner.row(step).state()
    }

    /// Opens or closes a step. Opening one closes the others (one step at a time, as in the
    /// artboard) and scrolls it into view once it has its size; it never moves the keyboard
    /// focus.
    pub(crate) fn set_step_open(&self, step: Step, open: bool) {
        self.inner.set_open(step, open);
    }

    #[cfg(test)]
    pub(crate) fn is_step_open(&self, step: Step) -> bool {
        self.inner.row(step).is_open()
    }

    /// The step that is open, if any.
    pub(crate) fn open_step(&self) -> Option<Step> {
        self.inner
            .steps
            .iter()
            .find(|row| row.is_open())
            .map(|row| row.step)
    }

    /// Reports a step that opened or closed, whether the user or the caller did it.
    #[cfg(test)]
    pub(crate) fn connect_step_toggled(&self, handler: impl Fn(Step, bool) + 'static) {
        self.inner.toggled.borrow_mut().push(Rc::new(handler));
    }

    // --- Footer ---

    /// The status line: what happened to the last edit. Empty text hides the line.
    pub(crate) fn set_status(&self, text: &str, tone: StatusTone) {
        let inner = &self.inner;
        inner.status.set_text(text);
        inner
            .status
            .set_tooltip_text((!text.is_empty()).then_some(text));
        inner.status_row.set_visible(!text.is_empty());
        for (class, on) in [
            ("step-status-ok", tone == StatusTone::Ok),
            ("step-status-warning", tone == StatusTone::Warning),
            ("step-status-error", tone == StatusTone::Error),
        ] {
            if on {
                inner.status_row.add_css_class(class);
            } else {
                inner.status_row.remove_css_class(class);
            }
        }
        match match tone {
            StatusTone::Neutral => None,
            StatusTone::Ok => Some("object-select-symbolic"),
            StatusTone::Warning => Some("dialog-warning-symbolic"),
            StatusTone::Error => Some("dialog-error-symbolic"),
        } {
            Some(icon) => {
                inner.status_icon.set_icon_name(Some(icon));
                inner.status_icon.set_visible(true);
            }
            None => inner.status_icon.set_visible(false),
        }
    }

    #[cfg(test)]
    pub(crate) fn status(&self) -> String {
        self.inner.status.text().to_string()
    }

    /// Puts the caller's button in a footer slot (replacing what was there); `None` empties the
    /// slot, and an empty slot takes no room.
    pub(crate) fn set_footer_widget(&self, slot: FooterSlot, widget: Option<&gtk::Widget>) {
        let holder = &self.inner.slots[slot.index()];
        while let Some(child) = holder.first_child() {
            holder.remove(&child);
        }
        if let Some(widget) = widget {
            holder.append(widget);
        }
        holder.set_visible(widget.is_some());
    }
}

impl Inner {
    fn row(&self, step: Step) -> &StepRow {
        &self.steps[step.index()]
    }

    /// Puts the preview above the steps' scroller, or back at the top of what scrolls.
    fn pin_preview(&self, pin: bool) {
        if self.pinned.replace(pin) == pin {
            return;
        }
        // Moving a widget takes the keyboard focus away from it.
        let focus = self
            .preview
            .root()
            .and_then(|window| window.focus())
            .filter(|focus| focus.is_ancestor(&self.preview));
        if pin {
            self.pin_area.set_visible(true);
            self.flow.remove(&self.preview);
            self.pin.append(&self.preview);
            self.flow.add_css_class("step-flow-pinned");
        } else {
            self.pin.remove(&self.preview);
            self.flow.prepend(&self.preview);
            self.flow.remove_css_class("step-flow-pinned");
            self.pin_area.set_visible(false);
        }
        match focus {
            Some(focus) => {
                // The preview is at the top of what scrolls: show it.
                self.scroll.vadjustment().set_value(0.0);
                focus.grab_focus();
            }
            // The steps have more or less room now: keep the open one in view.
            None => {
                if let Some(row) = self.steps.iter().find(|row| row.is_open()) {
                    self.reveal(row);
                }
            }
        }
    }

    fn reveal(&self, row: &StepRow) {
        scroll::reveal_when_laid_out(
            &self.scroll,
            row.root.upcast_ref(),
            &row.revealer,
            &self.ticket,
        );
    }

    fn set_open(&self, step: Step, open: bool) {
        let row = self.row(step);
        if !row.is_shown() || row.is_open() == open {
            return;
        }
        if open {
            for other in self.steps.iter().filter(|other| other.is_open()) {
                other.set_open(false);
                self.report(other.step, false);
            }
        }
        row.set_open(open);
        self.report(step, open);
        if open {
            self.reveal(row);
        }
    }

    fn report(&self, step: Step, open: bool) {
        let handlers = self.toggled.borrow().clone();
        for handler in handlers {
            handler(step, open);
        }
    }

    /// Numbers the shown steps 1, 2, ... and drops the divider under the last of them.
    fn renumber(&self) {
        let shown: Vec<&StepRow> = self.steps.iter().filter(|row| row.is_shown()).collect();
        for (index, row) in shown.iter().enumerate() {
            row.set_position(index + 1, index + 1 == shown.len());
        }
    }
}

/// The pinned preview is outside what scrolls: a wheel turned over it scrolls the steps, as it
/// does where the preview scrolls with them. In the rare window too short for the preview
/// itself, the wheel scrolls the preview.
fn forward_wheel(pinned: &gtk::ScrolledWindow, steps: &gtk::ScrolledWindow) {
    let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
    wheel.set_propagation_phase(gtk::PropagationPhase::Capture);
    let (pinned_weak, steps) = (pinned.downgrade(), steps.downgrade());
    wheel.connect_scroll(move |wheel, _, turn| {
        let (Some(pinned), Some(steps)) = (pinned_weak.upgrade(), steps.upgrade()) else {
            return glib::Propagation::Proceed;
        };
        let own = pinned.vadjustment();
        if own.upper() > own.page_size() + 0.5 {
            return glib::Propagation::Proceed;
        }
        let place = steps.vadjustment();
        // GTK's own step for a wheel click grows with the height scrolled.
        let step = match wheel.unit() {
            gtk::gdk::ScrollUnit::Surface => SURFACE_STEP,
            _ => place.page_size().powf(2.0 / 3.0),
        };
        place.set_value(place.value() + turn * step);
        glib::Propagation::Stop
    });
    pinned.add_controller(wheel);
}

/// Whether the window holding `widget` is tall enough to keep the preview in view.
fn tall_window(widget: &impl IsA<gtk::Widget>) -> bool {
    widget
        .root()
        .is_some_and(|window| window.height() >= PIN_PREVIEW_FROM)
}
