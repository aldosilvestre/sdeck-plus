//! The "New password" and "Repeat it" form, used for the session's first password and for
//! Change…; it never stores, logs or writes what is typed.
use super::{MISMATCH, PASSWORD_RULE};
use crate::ui::overlay::{Field, Note, Tone};
use gtk::{glib, prelude::*, Box as GtkBox, Button, Label, Orientation};
use std::cell::Cell;

/// A "New password" and "Repeat it" pair with their errors and buttons.
pub(crate) struct PasswordForm {
    pub(crate) root: GtkBox,
    pub(crate) new: gtk::PasswordEntry,
    pub(crate) repeat: gtk::PasswordEntry,
    new_field: Field,
    repeat_field: Field,
    /// Why the whole request failed, above the buttons.
    pub(super) failure: Note,
    pub(crate) cancel: Button,
    pub(crate) submit: Button,
    spinner: gtk::Spinner,
    /// Counts the times the form was emptied, so that a password derived for
    /// what it held before changes nothing.
    pub(super) round: Cell<u64>,
}

impl PasswordForm {
    /// `warning` is what the action costs: it is written above the buttons and
    /// `submit` is then drawn as destructive.
    pub(super) fn new(submit: &str, warning: Option<&str>) -> Self {
        let root = GtkBox::new(Orientation::Vertical, 10);
        let new = password_entry("New password");
        let repeat = password_entry("Repeat it");
        let new_field = Field::new("New password", &new);
        new_field.set_help(Some(PASSWORD_RULE));
        let repeat_field = Field::new("Repeat it", &repeat);
        root.append(&new_field.root);
        root.append(&repeat_field.root);
        if let Some(warning) = warning {
            root.append(&Note::new(Tone::Warning, None, warning).root);
        }
        let failure = Note::new(Tone::Error, None, "");
        failure.root.set_visible(false);
        root.append(&failure.root);
        let actions = GtkBox::new(Orientation::Horizontal, 8);
        actions.set_halign(gtk::Align::End);
        let cancel = Button::with_label("Cancel");
        let content = GtkBox::new(Orientation::Horizontal, 8);
        let spinner = gtk::Spinner::new();
        spinner.set_visible(false);
        content.append(&spinner);
        content.append(&Label::new(Some(submit)));
        let button = Button::builder().child(&content).build();
        button.update_property(&[gtk::accessible::Property::Label(submit)]);
        button.add_css_class(if warning.is_some() {
            "destructive-action"
        } else {
            "suggested-action"
        });
        let submit = button;
        actions.append(&cancel);
        actions.append(&submit);
        root.append(&actions);
        // Enter in either field submits, as the primary button would.
        for entry in [&new, &repeat] {
            let submit = submit.downgrade();
            entry.connect_activate(move |_| {
                if let Some(submit) = submit.upgrade() {
                    if submit.is_sensitive() {
                        submit.emit_clicked();
                    }
                }
            });
        }
        Self {
            root,
            new,
            repeat,
            new_field,
            repeat_field,
            failure,
            cancel,
            submit,
            spinner,
            round: Cell::new(0),
        }
    }

    pub(super) fn texts(&self) -> (String, String) {
        (self.new.text().to_string(), self.repeat.text().to_string())
    }

    pub(super) fn clear(&self) {
        self.round.set(self.round.get() + 1);
        self.new.set_text("");
        self.repeat.set_text("");
        self.clear_errors();
        self.set_busy(false);
    }

    pub(super) fn clear_errors(&self) {
        self.new_field.set_error(None);
        self.repeat_field.set_error(None);
        self.failure.root.set_visible(false);
    }

    /// A password that was not accepted: said under the field it is about,
    /// which takes the focus.
    pub(super) fn show_refusal(&self, message: &str) {
        let (field, entry) = if message == MISMATCH {
            (&self.repeat_field, &self.repeat)
        } else {
            (&self.new_field, &self.new)
        };
        field.set_error(Some(message));
        entry.grab_focus();
    }

    /// Anything else that stopped the request.
    pub(super) fn show_failure(&self, message: &str) {
        self.failure.message.set_text(message);
        self.failure.root.set_visible(true);
    }

    /// While the verifier is derived nothing in the form can be used.
    pub(super) fn set_busy(&self, busy: bool) {
        for widget in [
            self.new.upcast_ref::<gtk::Widget>(),
            self.repeat.upcast_ref(),
            self.cancel.upcast_ref(),
            self.submit.upcast_ref(),
        ] {
            widget.set_sensitive(!busy);
        }
        self.spinner.set_visible(busy);
        self.spinner.set_spinning(busy);
    }

    pub(super) fn open(&self) {
        self.clear();
        self.root.set_visible(true);
        self.new.grab_focus();
        bring_into_view(&self.root);
    }
}

/// Scrolls `form` into the menu's view once it has its place: the focus alone does not move the
/// view to a form that was just opened, or whose menu was just reopened.
pub(super) fn bring_into_view(form: &GtkBox) {
    let frames = Cell::new(0);
    form.add_tick_callback(move |form, _| {
        // The first frame may still hold the place the form had before.
        frames.set(frames.get() + 1);
        // Closed again, or never given a place: nothing to scroll to.
        if !form.is_visible() || frames.get() > 30 {
            return glib::ControlFlow::Break;
        }
        if frames.get() < 2 || form.height() == 0 {
            return glib::ControlFlow::Continue;
        }
        let scroller = form
            .ancestor(gtk::ScrolledWindow::static_type())
            .and_downcast::<gtk::ScrolledWindow>();
        if let Some(scroller) = scroller {
            let content = scroller
                .child()
                .and_downcast::<gtk::Viewport>()
                .and_then(|viewport| viewport.child());
            if let Some(bounds) = content.and_then(|content| form.compute_bounds(&content)) {
                scroller.vadjustment().clamp_page(
                    f64::from(bounds.y()),
                    f64::from(bounds.y() + bounds.height()),
                );
            }
        }
        glib::ControlFlow::Break
    });
}

/// What a hidden password shows per character: a bullet, lighter than GTK's
/// default large disc.
pub(crate) const HIDDEN_CHAR: char = '\u{2022}';

fn password_entry(name: &str) -> gtk::PasswordEntry {
    let entry = gtk::PasswordEntry::builder().show_peek_icon(true).build();
    entry.add_css_class("virtual-deck-password");
    let mut child = entry.first_child();
    while let Some(widget) = child {
        if let Some(text) = widget.downcast_ref::<gtk::Text>() {
            text.set_invisible_char(HIDDEN_CHAR);
        }
        child = widget.next_sibling();
    }
    entry.update_property(&[gtk::accessible::Property::Label(name)]);
    entry
}
