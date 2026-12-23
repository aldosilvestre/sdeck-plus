//! Step 3's line about the shown profile's automatic switching: the sidebar's words for the rule
//! ("Auto · kitty" or "Manual") and the way to the popover that edits it.

use super::sidebar::rule_words;
use crate::ui;
use gtk::{prelude::*, Box as GtkBox, Button, Label, Orientation};
use sdeck_plus::organization::TreeProfile;
use std::{cell::RefCell, rc::Rc};

pub(crate) struct RuleLine {
    root: GtkBox,
    value: Label,
    note: Label,
    link: Button,
    /// The profile shown, which the link's popover is for.
    profile: Rc<RefCell<String>>,
}

impl RuleLine {
    /// `open` gets the name of the profile whose rule is to be edited.
    pub(crate) fn new(open: impl Fn(String) + 'static) -> Self {
        let root = GtkBox::new(Orientation::Vertical, 2);
        root.add_css_class("profile-rule");
        root.set_visible(false);
        let heading = Label::new(Some("Automatic switching"));
        heading.set_xalign(0.0);
        heading.add_css_class("text-options-label");
        root.append(&heading);
        let line = GtkBox::new(Orientation::Horizontal, 10);
        let value = Label::new(None);
        value.set_xalign(0.0);
        value.set_hexpand(true);
        value.set_ellipsize(gtk::pango::EllipsizeMode::End);
        value.add_css_class("profile-rule-value");
        line.append(&value);
        let link = Button::with_label("Change rule\u{2026}");
        link.add_css_class("overlay-link");
        link.add_css_class("profile-rule-link");
        link.set_valign(gtk::Align::Center);
        line.append(&link);
        root.append(&line);
        let note = ui::helper("Base has no application rule.");
        note.add_css_class("profile-rule-note");
        root.append(&note);
        let profile = Rc::new(RefCell::new(String::new()));
        let shown = profile.clone();
        link.connect_clicked(move |_| {
            // Not held while the popover opens: opening it may show another rule.
            let name = shown.borrow().clone();
            open(name);
        });
        Self {
            root,
            value,
            note,
            link,
            profile,
        }
    }

    pub(crate) fn widget(&self) -> &gtk::Widget {
        self.root.upcast_ref()
    }

    /// Shows the rule of `profile`; nothing without one (no usable organization).
    pub(crate) fn show(&self, profile: Option<&TreeProfile>) {
        let Some(profile) = profile else {
            self.root.set_visible(false);
            return;
        };
        let words = rule_words(profile.focus_rule.as_ref());
        self.value.set_text(&words);
        self.value.set_tooltip_text(Some(&words));
        self.note.set_visible(profile.is_base);
        self.link.set_visible(!profile.is_base);
        let what = format!("Change the automatic switching of profile {}", profile.name);
        self.link.set_tooltip_text(Some(&what));
        self.link
            .update_property(&[gtk::accessible::Property::Label(&what)]);
        self.profile.borrow_mut().clone_from(&profile.name);
        self.root.set_visible(true);
    }
}
