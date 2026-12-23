//! The popovers and confirmations of the tree (odd/tasks/guided-workspace.md S1, S6, S9, after
//! design/guided-overlays): the name of a new or renamed page or folder, a new profile with its
//! application rule, a profile's automatic switching, and the question before a removal.
//!
//! The forms hold no store: the window says what each one shows and does the work when the user
//! submits it. Each keeps one popover, opened beside the row it is about, which keeps what was
//! typed when the window loses the focus ([`Popover::set_form`]).

use super::removal_summary::RemovalSummary;
use crate::ui::{
    self,
    overlay::{Decision, Field, Popover, Tone, Width},
};
use gtk::{prelude::*, Button, CheckButton, Entry, Label};
use std::{
    cell::RefCell,
    rc::{Rc, Weak},
};

pub(crate) const RETURN_OPTION_LABEL: &str = "Return to the previous profile when focus leaves";
const APPLICATION_LABEL: &str = "Auto-switch application (optional)";
const APPLICATION_PLACEHOLDER: &str = "Window class or executable";
const APPLICATION_HELP: &str = "Enter a window class or executable, such as kitty or firefox. This profile is selected when that application has focus; it does not launch the application. Leave empty for manual selection. All profiles stay visible in the sidebar. Base is always available and cannot have an application rule.";

/// Why a typed name cannot be used yet; `None` says nothing and only keeps the button off.
pub(crate) type Refusal = Option<String>;
type Check = Box<dyn Fn(&str) -> Result<(), Refusal>>;
type Submit = Box<dyn Fn(&str) -> Result<(), String>>;

/// One use of the name form.
pub(crate) struct NameRequest {
    pub(crate) title: String,
    pub(crate) subtitle: Option<String>,
    pub(crate) label: &'static str,
    pub(crate) placeholder: &'static str,
    pub(crate) initial: String,
    pub(crate) confirm: &'static str,
    /// Checked while typing; without one the name is only checked when it is submitted.
    pub(crate) check: Option<Check>,
    /// Does it; `Err` is shown under the field and the form stays open.
    pub(crate) submit: Submit,
}

struct NameParts {
    popover: Popover,
    field: Field,
    entry: Entry,
    confirm: Button,
    request: RefCell<Option<Rc<NameRequest>>>,
}

/// The one-field form: a new page or folder, or a new name for one.
#[derive(Clone)]
pub(crate) struct NameForm(Rc<NameParts>);

/// The dismissal and the primary action of `popover`.
fn actions(popover: &Popover, caption: &str) -> Button {
    let cancel = popover.frame.footer.cancel("Cancel");
    let close = popover.closer();
    cancel.connect_clicked(move |_| close());
    let primary = Button::with_label(caption);
    primary.add_css_class("suggested-action");
    popover.frame.footer.primary(&primary);
    primary
}

impl NameForm {
    /// A form whose popover belongs to `parent`.
    pub(crate) fn new(parent: &impl IsA<gtk::Widget>) -> Self {
        let popover = Popover::new(parent, Width::Medium, "Name");
        popover.set_form();
        popover.set_side(gtk::PositionType::Right);
        popover.widget.add_css_class("tree-name-form");
        let entry = Entry::builder().hexpand(true).build();
        let field = Field::new("Name", &entry);
        popover.frame.body.append(&field.root);
        popover.set_initial_focus(&entry);
        let confirm = actions(&popover, "Save");
        let parts = Rc::new(NameParts {
            popover,
            field,
            entry,
            confirm,
            request: RefCell::default(),
        });
        let weak = Rc::downgrade(&parts);
        parts.entry.connect_changed(move |_| {
            if let Some(parts) = weak.upgrade() {
                parts.check();
            }
        });
        let weak = Rc::downgrade(&parts);
        parts
            .entry
            .connect_activate(move |_| NameParts::submit_weak(&weak));
        let weak = Rc::downgrade(&parts);
        parts
            .confirm
            .connect_clicked(move |_| NameParts::submit_weak(&weak));
        Self(parts)
    }

    /// Opens the form beside `anchor`, filled as `request` says.
    pub(crate) fn open(&self, anchor: &impl IsA<gtk::Widget>, request: NameRequest) {
        let parts = &self.0;
        parts.request.replace(None);
        parts.popover.set_title(&request.title);
        parts
            .popover
            .frame
            .header
            .set_subtitle(request.subtitle.as_deref());
        parts.field.label.set_text(request.label);
        parts.entry.set_placeholder_text(Some(request.placeholder));
        parts.entry.set_text(&request.initial);
        parts.field.set_error(None);
        parts.confirm.set_label(request.confirm);
        parts.confirm.set_sensitive(true);
        parts.request.replace(Some(Rc::new(request)));
        // A name that is still empty says nothing: only the button waits for it.
        parts.check();
        parts.popover.set_anchor(anchor);
        parts.popover.open();
        parts.entry.select_region(0, -1);
    }

    #[cfg(test)]
    pub(crate) fn popover(&self) -> &gtk::Popover {
        &self.0.popover.widget
    }
}

impl NameParts {
    fn current(&self) -> Option<Rc<NameRequest>> {
        self.request.borrow().clone()
    }

    fn check(&self) {
        let Some(request) = self.current() else {
            return;
        };
        let Some(check) = &request.check else {
            self.field.set_error(None);
            return;
        };
        let checked = check(&self.entry.text());
        self.confirm.set_sensitive(checked.is_ok());
        self.field.set_error(checked.err().flatten().as_deref());
    }

    fn submit_weak(parts: &Weak<Self>) {
        if let Some(parts) = parts.upgrade() {
            parts.submit();
        }
    }

    fn submit(&self) {
        let Some(request) = self.current() else {
            return;
        };
        let text = self.entry.text();
        if let Some(Err(refusal)) = request.check.as_ref().map(|check| check(&text)) {
            self.field.set_error(refusal.as_deref());
            return;
        }
        match (request.submit)(&text) {
            Ok(()) => self.popover.close(),
            Err(message) => self.field.set_error(Some(&message)),
        }
    }
}

/// Creates a profile from its name and rule; `Err` is shown in the form.
type Create = Box<dyn Fn(&str, &str, bool) -> Result<(), String>>;

struct ProfileParts {
    popover: Popover,
    name: Entry,
    name_field: Field,
    application: Entry,
    returns: CheckButton,
    create: Button,
    /// The names that are taken.
    taken: RefCell<Vec<String>>,
    submit: Create,
}

/// The New profile form: the name and, optionally, the application that selects it.
#[derive(Clone)]
pub(crate) struct NewProfileForm(Rc<ProfileParts>);

/// The application entry, its help and the return option, appended to `popover`'s body.
fn rule_fields(popover: &Popover) -> (Entry, Field, CheckButton) {
    let application = Entry::builder()
        .placeholder_text(APPLICATION_PLACEHOLDER)
        .hexpand(true)
        .build();
    let field = Field::new(APPLICATION_LABEL, &application);
    ui::field_help(&field.root, "Automatic switching help", APPLICATION_HELP);
    popover.frame.body.append(&field.root);
    let returns = CheckButton::new();
    let text = Label::new(Some(RETURN_OPTION_LABEL));
    text.set_wrap(true);
    text.set_max_width_chars(30);
    text.set_xalign(0.0);
    returns.set_child(Some(&text));
    returns.set_sensitive(false);
    returns.set_tooltip_text(Some(
        "Needs an application above. While that application has focus this profile is shown; when focus moves to something that matches no profile, the profile that was shown before comes back instead of Base.",
    ));
    popover.frame.body.append(&returns);
    (application, field, returns)
}

impl NewProfileForm {
    pub(crate) fn new(
        parent: &impl IsA<gtk::Widget>,
        submit: impl Fn(&str, &str, bool) -> Result<(), String> + 'static,
    ) -> Self {
        let popover = Popover::new(parent, Width::Medium, "New profile");
        popover.set_form();
        popover.set_side(gtk::PositionType::Right);
        popover.widget.add_css_class("tree-new-profile");
        popover.set_subtitle("Create a separate, empty set of bindings and artwork.");
        let name = Entry::builder()
            .placeholder_text("New profile name")
            .hexpand(true)
            .build();
        let name_field = Field::new("Profile name", &name);
        name_field.set_help(Some(
            "The new profile starts empty. Add pages and folders from the tree after creating it.",
        ));
        popover.frame.body.append(&name_field.root);
        popover.set_initial_focus(&name);
        let (application, _, returns) = rule_fields(&popover);
        let create = actions(&popover, "Create profile");
        let parts = Rc::new(ProfileParts {
            popover,
            name,
            name_field,
            application,
            returns,
            create,
            taken: RefCell::default(),
            submit: Box::new(submit),
        });
        for entry in [&parts.name, &parts.application] {
            let weak = Rc::downgrade(&parts);
            entry.connect_changed(move |_| {
                if let Some(parts) = weak.upgrade() {
                    parts.check();
                }
            });
            let weak = Rc::downgrade(&parts);
            entry.connect_activate(move |_| {
                if let Some(parts) = weak.upgrade() {
                    parts.submit();
                }
            });
        }
        let weak = Rc::downgrade(&parts);
        parts.create.connect_clicked(move |_| {
            if let Some(parts) = weak.upgrade() {
                parts.submit();
            }
        });
        Self(parts)
    }

    /// Opens an empty form beside `anchor`; `taken` are the names that exist.
    pub(crate) fn open(&self, anchor: &impl IsA<gtk::Widget>, taken: Vec<String>) {
        let parts = &self.0;
        parts.taken.replace(taken);
        parts.name.set_text("");
        parts.application.set_text("");
        parts.returns.set_active(false);
        parts.check();
        parts.popover.set_anchor(anchor);
        parts.popover.open();
    }

    #[cfg(test)]
    pub(crate) fn popover(&self) -> &gtk::Popover {
        &self.0.popover.widget
    }
}

impl ProfileParts {
    /// The typed name, when a profile can be created with it.
    fn usable_name(&self) -> Option<String> {
        let name = self.name.text().trim().to_owned();
        (!name.is_empty() && !self.taken.borrow().contains(&name)).then_some(name)
    }

    fn check(&self) {
        let typed = self.name.text().trim().to_owned();
        let taken = self.taken.borrow().contains(&typed);
        self.name_field.set_error(
            taken
                .then(|| format!("A profile named {typed} already exists."))
                .as_deref(),
        );
        self.create.set_sensitive(self.usable_name().is_some());
        self.returns
            .set_sensitive(!self.application.text().trim().is_empty());
    }

    fn submit(&self) {
        let Some(name) = self.usable_name() else {
            return;
        };
        let application = self.application.text();
        let returns = !application.trim().is_empty() && self.returns.is_active();
        match (self.submit)(&name, &application, returns) {
            Ok(()) => self.popover.close(),
            Err(message) => self.name_field.set_error(Some(&message)),
        }
    }
}

/// What a profile's rule is now.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Rule {
    pub(crate) profile: String,
    pub(crate) application: String,
    pub(crate) returns: bool,
}

impl Rule {
    fn state(&self) -> &'static str {
        match (self.application.is_empty(), self.returns) {
            (true, _) => "Manual selection — no application rule.",
            (false, true) => {
                "Automatic switching enabled; the previous profile returns when focus leaves."
            }
            (false, false) => "Automatic switching enabled.",
        }
    }
}

struct RuleParts {
    popover: Popover,
    application: Entry,
    returns: CheckButton,
    note: Label,
    save: Button,
    stored: RefCell<Rule>,
    submit: Box<dyn Fn(Rule)>,
}

/// The automatic switching of one profile.
#[derive(Clone)]
pub(crate) struct RuleForm(Rc<RuleParts>);

impl RuleForm {
    /// `submit` gets the rule to store; the window answers with [`Self::saved`] and
    /// [`Self::set_note`].
    pub(crate) fn new(parent: &impl IsA<gtk::Widget>, submit: impl Fn(Rule) + 'static) -> Self {
        let popover = Popover::new(parent, Width::Medium, "Automatic switching");
        popover.set_form();
        popover.set_side(gtk::PositionType::Right);
        popover.widget.add_css_class("tree-focus-rule");
        let (application, _, returns) = rule_fields(&popover);
        popover.set_initial_focus(&application);
        let note = ui::helper("");
        popover.frame.body.append(&note);
        let save = actions(&popover, "Save changes");
        let parts = Rc::new(RuleParts {
            popover,
            application,
            returns,
            note,
            save,
            stored: RefCell::default(),
            submit: Box::new(submit),
        });
        let weak = Rc::downgrade(&parts);
        parts.application.connect_changed(move |_| {
            if let Some(parts) = weak.upgrade() {
                parts.check();
            }
        });
        let weak = Rc::downgrade(&parts);
        parts.returns.connect_toggled(move |_| {
            if let Some(parts) = weak.upgrade() {
                parts.check();
            }
        });
        let weak = Rc::downgrade(&parts);
        parts.application.connect_activate(move |_| {
            if let Some(parts) = weak.upgrade() {
                parts.submit();
            }
        });
        let weak = Rc::downgrade(&parts);
        parts.save.connect_clicked(move |_| {
            if let Some(parts) = weak.upgrade() {
                parts.submit();
            }
        });
        Self(parts)
    }

    /// Opens beside `anchor` with the stored rule of a profile.
    pub(crate) fn open(&self, anchor: &impl IsA<gtk::Widget>, rule: Rule) {
        let parts = &self.0;
        parts
            .popover
            .set_subtitle(&format!("Profile \u{201c}{}\u{201d}", rule.profile));
        let (application, returns) = (rule.application.clone(), rule.returns);
        let state = rule.state();
        parts.stored.replace(rule);
        parts.application.set_text(&application);
        parts.returns.set_active(returns);
        ui::clear_feedback(&parts.note);
        parts.note.set_text(state);
        parts.check();
        parts.popover.set_anchor(anchor);
        parts.popover.open();
    }

    /// `rule` is now what is stored.
    pub(crate) fn saved(&self, rule: Rule) {
        self.0.stored.replace(rule);
        self.0.check();
    }

    /// How a save goes, or why it cannot.
    pub(crate) fn set_note(&self, message: &str, failed: bool) {
        self.0.note.set_text(message);
        ui::feedback(&self.0.note, failed);
    }

    #[cfg(test)]
    pub(crate) fn popover(&self) -> &gtk::Popover {
        &self.0.popover.widget
    }
}

impl RuleParts {
    /// The rule as the form has it.
    fn typed(&self) -> Rule {
        let application = self.application.text().trim().to_owned();
        // The option only exists next to an application rule.
        let returns = !application.is_empty() && self.returns.is_active();
        Rule {
            profile: self.stored.borrow().profile.clone(),
            application,
            returns,
        }
    }

    fn check(&self) {
        self.returns
            .set_sensitive(!self.application.text().trim().is_empty());
        let changed = self.typed() != *self.stored.borrow();
        self.save.set_sensitive(changed);
    }

    fn submit(&self) {
        let rule = self.typed();
        if rule != *self.stored.borrow() {
            (self.submit)(rule);
        }
    }
}

/// The blocking question before a removal, with the focus on Cancel; `confirmed` runs only when
/// the destructive button is pressed.
pub(crate) fn confirm_removal(
    parent: Option<&gtk::Window>,
    summary: &RemovalSummary,
    confirmed: impl Fn() + 'static,
) -> gtk::Dialog {
    let dialog = Decision {
        title: &summary.title,
        detail: &summary.detail,
        confirm: summary.action,
        tone: Tone::Error,
        icon: "user-trash-symbolic",
    }
    .dialog(parent);
    dialog.add_css_class("removal-confirmation");
    dialog.connect_response(move |dialog, response| {
        if response == gtk::ResponseType::Accept {
            confirmed();
        }
        dialog.destroy();
    });
    dialog.present();
    dialog
}
