//! A form field: its label above, the control, a help line and its error below.
use super::*;

#[derive(Clone)]
pub(crate) struct Field {
    pub(crate) root: GtkBox,
    pub(crate) label: Label,
    control: gtk::Widget,
    help: Label,
    /// The error line: an icon and the message.
    pub(crate) error: GtkBox,
    pub(crate) message: Label,
}

impl Field {
    pub(crate) fn new(caption: &str, control: &impl IsA<gtk::Widget>) -> Self {
        let root = GtkBox::new(Orientation::Vertical, 4);
        root.add_css_class("overlay-field");
        let label = flowing(caption, gtk::AccessibleRole::Label);
        label.add_css_class("overlay-field-label");
        let control = control.as_ref().clone();
        label.set_mnemonic_widget(Some(&control));
        control.update_relation(&[gtk::accessible::Relation::LabelledBy(&[label.upcast_ref()])]);
        root.append(&label);
        root.append(&control);
        let error = GtkBox::new(Orientation::Horizontal, 6);
        error.add_css_class("overlay-field-error");
        error.set_visible(false);
        let icon = Image::from_icon_name(Tone::Error.icon());
        icon.set_pixel_size(16);
        icon.set_valign(gtk::Align::Start);
        icon.set_accessible_role(gtk::AccessibleRole::Presentation);
        error.append(&icon);
        let message = flowing("", gtk::AccessibleRole::Alert);
        error.append(&message);
        root.append(&error);
        let help = flowing("", gtk::AccessibleRole::Label);
        help.add_css_class("overlay-field-help");
        help.set_visible(false);
        root.append(&help);
        Self {
            root,
            label,
            control,
            help,
            error,
            message,
        }
    }

    pub(crate) fn set_help(&self, help: Option<&str>) {
        self.help.set_text(help.unwrap_or_default());
        self.help.set_visible(help.is_some());
    }

    /// Shows `message` under the control and marks the control invalid; `None` clears both.
    pub(crate) fn set_error(&self, message: Option<&str>) {
        self.message.set_text(message.unwrap_or_default());
        self.error.set_visible(message.is_some());
        if message.is_some() {
            self.control.add_css_class("overlay-invalid");
            self.control.update_state(&[gtk::accessible::State::Invalid(
                gtk::AccessibleInvalidState::True,
            )]);
            self.control
                .update_relation(&[gtk::accessible::Relation::DescribedBy(&[self
                    .message
                    .upcast_ref()])]);
        } else {
            self.control.remove_css_class("overlay-invalid");
            self.control.reset_state(gtk::AccessibleState::Invalid);
            self.control
                .reset_relation(gtk::AccessibleRelation::DescribedBy);
        }
    }
}
