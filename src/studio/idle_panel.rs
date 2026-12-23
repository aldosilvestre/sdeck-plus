//! What the right column shows with no control selected: what to click on the shown model and
//! the three steps that follow, in the artboard's words
//! (`design/ui-refresh-2026/03-guided-workspace.html`). Guidance only: nothing here takes focus.

// TEMPORARY (T6 wiring): the window does not use this yet. Remove when it does.
#![allow(dead_code)]

use super::steps::{Step, PANEL_MIN_WIDTH};
use gtk::{prelude::*, Box as GtkBox, Label, Orientation};
use sdeck_plus::device_model::DeviceModel;

/// What each step is for, in the order of [`Step::ALL`].
const STEP_TEXTS: [&str; 3] = [
    "Pick an action from the list: Basic, System, Multimedia, Organization, Device or OBS.",
    "Button text, an image or live information on the key.",
    "Press or hold 2 seconds, and an optional return to a page.",
];

/// The column. Cheap to clone: clones share one widget.
#[derive(Clone)]
pub(crate) struct IdlePanel {
    root: gtk::ScrolledWindow,
    intro: Label,
}

impl IdlePanel {
    pub(crate) fn new(model: &DeviceModel) -> Self {
        let title = Label::builder()
            .label("Select a control")
            .xalign(0.0)
            .wrap(true)
            .accessible_role(gtk::AccessibleRole::Heading)
            .build();
        title.add_css_class("idle-title");
        let intro = text("idle-intro");
        let steps = GtkBox::builder()
            .orientation(Orientation::Vertical)
            .spacing(10)
            .accessible_role(gtk::AccessibleRole::List)
            .build();
        steps.add_css_class("idle-steps");
        for (index, (step, explanation)) in Step::ALL.into_iter().zip(STEP_TEXTS).enumerate() {
            let number = Label::new(Some(&(index + 1).to_string()));
            number.add_css_class("idle-number");
            number.set_valign(gtk::Align::Start);
            let name = text("idle-step-title");
            name.set_label(step.title());
            let explained = text("idle-step-text");
            explained.set_label(explanation);
            let words = GtkBox::new(Orientation::Vertical, 0);
            words.set_hexpand(true);
            words.append(&name);
            words.append(&explained);
            let row = GtkBox::builder()
                .orientation(Orientation::Horizontal)
                .spacing(10)
                .accessible_role(gtk::AccessibleRole::ListItem)
                .build();
            row.append(&number);
            row.append(&words);
            steps.append(&row);
        }
        let column = GtkBox::new(Orientation::Vertical, 12);
        column.add_css_class("idle-flow");
        column.append(&title);
        column.append(&intro);
        column.append(&steps);
        // A short window scrolls the guidance instead of growing for it.
        let root = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vscrollbar_policy(gtk::PolicyType::Automatic)
            .propagate_natural_height(true)
            .width_request(PANEL_MIN_WIDTH)
            .hexpand(false)
            .vexpand(true)
            .child(&column)
            .build();
        root.add_css_class("idle-panel");
        let panel = Self { root, intro };
        panel.set_model(model);
        panel
    }

    /// The column, to put where the step panel is.
    pub(crate) fn widget(&self) -> &gtk::Widget {
        self.root.upcast_ref()
    }

    /// Names the controls of `model`.
    pub(crate) fn set_model(&self, model: &DeviceModel) {
        self.intro.set_label(&format!(
            "Click {} on the deck. Then follow three steps.",
            controls(model)
        ));
    }
}

/// A wrapping line of the column, which asks for no more width than the column has.
fn text(class: &str) -> Label {
    let label = Label::builder()
        .xalign(0.0)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .max_width_chars(32)
        .build();
    label.add_css_class(class);
    label
}

/// What `model` offers to click, as one phrase: "a key, a touch section or a dial".
fn controls(model: &DeviceModel) -> String {
    let mut named: Vec<&str> = [
        (model.keys() > 0, "a key"),
        (model.has_touch(), "a touch section"),
        (model.dials > 0, "a dial"),
        (model.touch_buttons > 0, "a touch button"),
        (model.has_info_window(), "the info window"),
        (model.has_keypad_background(), "the background"),
    ]
    .into_iter()
    .filter_map(|(has, name)| has.then_some(name))
    .collect();
    match named.pop() {
        Some(last) if named.is_empty() => last.to_owned(),
        Some(last) => format!("{} or {last}", named.join(", ")),
        None => "a control".to_owned(),
    }
}
