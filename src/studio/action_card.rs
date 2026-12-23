//! The chosen action in step 1 of the step panel: its icon, name and category, "Change" to show
//! the picker and, when it cannot run now, why.
//!
//! It knows no store or plugin: the caller says what the action is and, if it is unavailable,
//! the reason (a plugin removed or disabled, a missing file, a setting written by a newer
//! version). "Change" only reports; the caller swaps the card for the picker.

// TEMPORARY (T6 wiring): the window does not use this yet. Remove when it does.
#![allow(dead_code)]

use super::steps::{EntryIcon, EntryTone};
use gtk::{prelude::*, Box as GtkBox, Button, Image, Label, Orientation};

/// The size a line glyph or a themed icon is drawn at on the card.
const ICON_PX: i32 = 20;
/// The classes an [`EntryTone`] colours an icon with, as in the picker.
const TONE_CLASSES: [&str; 4] = [
    "picker-tone-media",
    "picker-tone-system",
    "picker-tone-obs",
    "picker-tone-device",
];

/// The action a control has.
#[derive(Clone, Default)]
pub(crate) struct ChosenAction {
    pub(crate) icon: EntryIcon,
    pub(crate) tone: EntryTone,
    pub(crate) name: String,
    /// Where it comes from: "Basic", "Multimedia · Microphone", "Plugin · Hello".
    pub(crate) category: String,
    /// Why it cannot run now; `None` while it can.
    pub(crate) unavailable: Option<String>,
}

/// The card. Cheap to clone: clones share one widget.
#[derive(Clone)]
pub(crate) struct ActionCard {
    root: GtkBox,
    icon: GtkBox,
    name: Label,
    category: Label,
    change: Button,
    problem: GtkBox,
    reason: Label,
}

impl ActionCard {
    pub(crate) fn new() -> Self {
        let root = GtkBox::builder()
            .orientation(Orientation::Vertical)
            .accessible_role(gtk::AccessibleRole::Group)
            .build();
        root.add_css_class("action-card");
        let icon = GtkBox::new(Orientation::Horizontal, 0);
        icon.add_css_class("picker-icon");
        icon.add_css_class("action-card-icon");
        icon.set_valign(gtk::Align::Center);
        let line = |class: &str| {
            let label = Label::new(None);
            label.add_css_class(class);
            label.set_xalign(0.0);
            label.set_ellipsize(gtk::pango::EllipsizeMode::End);
            // A long name asks for no width of its own; the card's width decides the cut.
            label.set_max_width_chars(16);
            label
        };
        let name = line("action-card-name");
        let category = line("action-card-category");
        let text = GtkBox::new(Orientation::Vertical, 0);
        text.set_hexpand(true);
        text.set_valign(gtk::Align::Center);
        text.append(&name);
        text.append(&category);
        let change = Button::with_label("Change");
        change.add_css_class("action-card-change");
        change.set_valign(gtk::Align::Center);
        change.set_tooltip_text(Some("Choose another action"));
        change.update_property(&[gtk::accessible::Property::Label("Change action")]);
        let header = GtkBox::new(Orientation::Horizontal, 10);
        header.append(&icon);
        header.append(&text);
        header.append(&change);

        let mark = Image::from_icon_name("dialog-warning-symbolic");
        mark.set_pixel_size(16);
        mark.set_valign(gtk::Align::Start);
        let heading = Label::new(Some("Unavailable"));
        heading.add_css_class("action-card-problem-title");
        heading.set_xalign(0.0);
        let reason = Label::builder()
            .xalign(0.0)
            .hexpand(true)
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .max_width_chars(30)
            .build();
        reason.add_css_class("action-card-reason");
        let words = GtkBox::new(Orientation::Vertical, 2);
        words.append(&heading);
        words.append(&reason);
        let problem = GtkBox::new(Orientation::Horizontal, 8);
        problem.add_css_class("action-card-problem");
        problem.append(&mark);
        problem.append(&words);
        problem.set_visible(false);

        root.append(&header);
        root.append(&problem);
        Self {
            root,
            icon,
            name,
            category,
            change,
            problem,
            reason,
        }
    }

    /// The card, for step 1's content.
    pub(crate) fn widget(&self) -> &gtk::Widget {
        self.root.upcast_ref()
    }

    /// Shows `action`.
    pub(crate) fn set_action(&self, action: &ChosenAction) {
        self.set_icon(&action.icon, action.tone);
        for (label, text) in [
            (&self.name, &action.name),
            (&self.category, &action.category),
        ] {
            label.set_text(text);
            label.set_tooltip_text(Some(text));
            label.set_visible(!text.is_empty());
        }
        let mut spoken = format!("Action: {}", action.name);
        if !action.category.is_empty() {
            spoken.push_str(", ");
            spoken.push_str(&action.category);
        }
        self.problem.set_visible(action.unavailable.is_some());
        match &action.unavailable {
            Some(reason) => {
                self.reason.set_text(reason);
                self.root.add_css_class("action-card-unavailable");
                spoken.push_str(". Unavailable: ");
                spoken.push_str(reason);
            }
            None => {
                self.reason.set_text("");
                self.root.remove_css_class("action-card-unavailable");
            }
        }
        self.root
            .update_property(&[gtk::accessible::Property::Label(&spoken)]);
    }

    fn set_icon(&self, icon: &EntryIcon, tone: EntryTone) {
        while let Some(old) = self.icon.first_child() {
            self.icon.remove(&old);
        }
        for class in TONE_CLASSES {
            self.icon.remove_css_class(class);
        }
        let class = match tone {
            EntryTone::Default => None,
            EntryTone::Media => Some(TONE_CLASSES[0]),
            EntryTone::System => Some(TONE_CLASSES[1]),
            EntryTone::Obs => Some(TONE_CLASSES[2]),
            EntryTone::Device => Some(TONE_CLASSES[3]),
        };
        if let Some(class) = class {
            self.icon.add_css_class(class);
        }
        match icon {
            EntryIcon::None => {}
            EntryIcon::Named(name) => {
                let image = Image::from_icon_name(name);
                image.set_pixel_size(ICON_PX);
                self.icon.append(&image);
            }
            EntryIcon::Widget(build) => {
                let built = build();
                if let Some(area) = built.downcast_ref::<gtk::DrawingArea>() {
                    area.set_content_width(ICON_PX);
                    area.set_content_height(ICON_PX);
                }
                self.icon.append(&built);
            }
        }
        self.icon.set_visible(self.icon.first_child().is_some());
    }

    /// Reports that the user asked to choose another action.
    pub(crate) fn connect_change(&self, handler: impl Fn() + 'static) {
        self.change.connect_clicked(move |_| handler());
    }

    /// Puts the keyboard focus on "Change", for when the picker closes.
    pub(crate) fn focus_change(&self) {
        self.change.grab_focus();
    }
}
