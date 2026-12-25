//! One collapsible step of the panel: a header button (number, check or attention mark, title,
//! one-line summary, chevron) above a body the caller fills.
use gtk::{prelude::*, Box as GtkBox, Button, Image, Label, Orientation};
use std::cell::{Cell, RefCell};

/// The three steps of a control, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Step {
    /// 1 What it does: the action, with its form.
    Action,
    /// 2 How it looks: button text, picture, live information.
    Looks,
    /// 3 When it runs: hold, return to a page, app focus.
    Timing,
}

impl Step {
    pub(crate) const ALL: [Step; 3] = [Step::Action, Step::Looks, Step::Timing];

    /// The step's heading, as the artboard words it.
    pub(crate) fn title(self) -> &'static str {
        match self {
            Step::Action => "What it does",
            Step::Looks => "How it looks",
            Step::Timing => "When it runs",
        }
    }

    pub(super) fn index(self) -> usize {
        match self {
            Step::Action => 0,
            Step::Looks => 1,
            Step::Timing => 2,
        }
    }
}

/// What a step's badge shows: its number, a check once it is settled, or an attention mark when
/// it needs something from the user.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum StepState {
    #[default]
    Todo,
    Done,
    Attention,
}

pub(super) struct StepRow {
    pub(super) step: Step,
    pub(super) root: GtkBox,
    pub(super) header: Button,
    badge: gtk::Stack,
    number: Label,
    title: Label,
    summary: Label,
    chevron: Image,
    pub(super) revealer: gtk::Revealer,
    pub(super) body: GtkBox,
    state: Cell<StepState>,
    open: Cell<bool>,
    shown: Cell<bool>,
    position: Cell<usize>,
    summary_text: RefCell<String>,
}

impl StepRow {
    pub(super) fn new(step: Step) -> Self {
        let root = GtkBox::new(Orientation::Vertical, 0);
        root.add_css_class("step");
        let number = Label::new(Some(&(step.index() + 1).to_string()));
        number.add_css_class("step-number");
        let done = Image::from_icon_name("object-select-symbolic");
        done.set_pixel_size(14);
        let attention = Image::from_icon_name("dialog-warning-symbolic");
        attention.set_pixel_size(14);
        let badge = gtk::Stack::builder().hhomogeneous(true).build();
        badge.add_named(&number, Some("number"));
        badge.add_named(&done, Some("done"));
        badge.add_named(&attention, Some("attention"));
        let mark = GtkBox::new(Orientation::Horizontal, 0);
        mark.add_css_class("step-badge");
        mark.set_halign(gtk::Align::Center);
        mark.set_valign(gtk::Align::Center);
        mark.append(&badge);
        let title = Label::new(Some(step.title()));
        title.add_css_class("step-title");
        title.set_xalign(0.0);
        title.set_ellipsize(gtk::pango::EllipsizeMode::End);
        let summary = Label::new(None);
        summary.add_css_class("step-summary");
        summary.set_xalign(0.0);
        summary.set_ellipsize(gtk::pango::EllipsizeMode::End);
        let text = GtkBox::new(Orientation::Vertical, 0);
        text.set_hexpand(true);
        text.set_valign(gtk::Align::Center);
        text.append(&title);
        text.append(&summary);
        let chevron = Image::from_icon_name("pan-down-symbolic");
        chevron.add_css_class("step-chevron");
        let line = GtkBox::new(Orientation::Horizontal, 10);
        line.append(&mark);
        line.append(&text);
        line.append(&chevron);
        let header = Button::new();
        header.add_css_class("step-header");
        header.set_child(Some(&line));
        let body = GtkBox::new(Orientation::Vertical, 10);
        body.add_css_class("step-body");
        body.update_property(&[gtk::accessible::Property::Label(step.title())]);
        let revealer = gtk::Revealer::builder()
            .transition_type(gtk::RevealerTransitionType::SlideDown)
            .transition_duration(140)
            .child(&body)
            .build();
        header.update_relation(&[gtk::accessible::Relation::Controls(&[
            body.upcast_ref::<gtk::Accessible>()
        ])]);
        root.append(&header);
        root.append(&revealer);
        let row = Self {
            step,
            root,
            header,
            badge,
            number,
            title,
            summary,
            chevron,
            revealer,
            body,
            state: Cell::new(StepState::Todo),
            open: Cell::new(false),
            shown: Cell::new(true),
            position: Cell::new(step.index() + 1),
            summary_text: RefCell::default(),
        };
        row.paint();
        row
    }

    pub(super) fn is_open(&self) -> bool {
        self.open.get()
    }

    pub(super) fn is_shown(&self) -> bool {
        self.shown.get()
    }

    #[cfg(test)]
    pub(super) fn state(&self) -> StepState {
        self.state.get()
    }

    /// The number the badge shows: the step's place among the steps that are shown.
    #[cfg(test)]
    pub(super) fn position(&self) -> usize {
        self.position.get()
    }

    #[cfg(test)]
    pub(super) fn summary(&self) -> String {
        self.summary_text.borrow().clone()
    }

    pub(super) fn set_summary(&self, text: &str) {
        *self.summary_text.borrow_mut() = text.to_owned();
        self.summary.set_text(text);
        self.summary.set_visible(!text.is_empty());
        self.summary
            .set_tooltip_text((!text.is_empty()).then_some(text));
        self.paint();
    }

    pub(super) fn set_state(&self, state: StepState) {
        self.state.set(state);
        self.paint();
    }

    /// Opens or closes the body. A focused widget inside a body that closes would lose the
    /// focus with it, so the focus moves to this step's own header first.
    pub(super) fn set_open(&self, open: bool) {
        if !open && self.has_focus_inside() {
            self.header.grab_focus();
        }
        self.open.set(open);
        self.revealer.set_reveal_child(open);
        self.paint();
    }

    pub(super) fn set_shown(&self, shown: bool) {
        if !shown && self.open.get() {
            self.set_open(false);
        }
        self.shown.set(shown);
        self.root.set_visible(shown);
    }

    /// Records where the step stands among the shown steps; `last` drops the divider under it.
    pub(super) fn set_position(&self, position: usize, last: bool) {
        self.position.set(position);
        self.number.set_text(&position.to_string());
        if last {
            self.root.add_css_class("step-last");
        } else {
            self.root.remove_css_class("step-last");
        }
        self.paint();
    }

    fn has_focus_inside(&self) -> bool {
        let Some(window) = self.root.root().and_downcast::<gtk::Window>() else {
            return false;
        };
        let Some(focus) = gtk::prelude::GtkWindowExt::focus(&window) else {
            return false;
        };
        focus.is_ancestor(&self.body)
    }

    fn paint(&self) {
        let open = self.open.get();
        let state = self.state.get();
        for (class, on) in [
            ("step-open", open),
            ("step-done", state == StepState::Done),
            ("step-attention", state == StepState::Attention),
        ] {
            if on {
                self.root.add_css_class(class);
            } else {
                self.root.remove_css_class(class);
            }
        }
        self.badge.set_visible_child_name(match state {
            StepState::Todo => "number",
            StepState::Done => "done",
            StepState::Attention => "attention",
        });
        self.chevron.set_icon_name(Some(if open {
            "pan-up-symbolic"
        } else {
            "pan-down-symbolic"
        }));
        self.header
            .update_state(&[gtk::accessible::State::Expanded(Some(open))]);
        let mut name = format!("Step {}: {}", self.position.get(), self.title.text());
        let summary = self.summary_text.borrow();
        if !summary.is_empty() {
            name.push_str(". ");
            name.push_str(&summary);
        }
        match state {
            StepState::Todo => {}
            StepState::Done => name.push_str(". Done"),
            StepState::Attention => name.push_str(". Needs your attention"),
        }
        self.header
            .update_property(&[gtk::accessible::Property::Label(&name)]);
    }
}
