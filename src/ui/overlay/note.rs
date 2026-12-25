//! Inline notes and banners: a soft, evenly bordered box with a 16px icon that carries the tone,
//! or a spinner while something runs.
use super::*;

#[derive(Clone)]
pub(crate) struct Note {
    pub(crate) root: GtkBox,
    pub(crate) icon: Image,
    pub(crate) spinner: gtk::Spinner,
    pub(crate) title: Label,
    pub(crate) message: Label,
    text: GtkBox,
    actions: GtkBox,
}

impl Note {
    /// A note in `tone`, with an optional bold title over its words. An error is announced.
    pub(crate) fn new(tone: Tone, title: Option<&str>, message: &str) -> Self {
        let role = match (tone, title) {
            (Tone::Error, _) => gtk::AccessibleRole::Alert,
            (_, Some(_)) => gtk::AccessibleRole::Note,
            (_, None) => gtk::AccessibleRole::Status,
        };
        Self::build(tone, role, title, message)
    }

    /// A window banner: a problem with nothing to decide, told until it is dismissed. Errors
    /// and warnings are announced.
    pub(crate) fn banner(tone: Tone, message: &str) -> Self {
        let role = match tone {
            Tone::Error | Tone::Warning => gtk::AccessibleRole::Alert,
            _ => gtk::AccessibleRole::Status,
        };
        let note = Self::build(tone, role, None, message);
        note.root.add_css_class("window-banner");
        note
    }

    /// A note about work in progress: a spinner in place of the icon.
    pub(crate) fn busy(message: &str) -> Self {
        let note = Self::build(Tone::Info, gtk::AccessibleRole::Status, None, message);
        note.icon.set_visible(false);
        note.spinner.set_visible(true);
        note.spinner.set_spinning(true);
        // One line beside its action.
        note.spinner.set_valign(gtk::Align::Center);
        note.text.set_valign(gtk::Align::Center);
        note
    }

    fn build(tone: Tone, role: gtk::AccessibleRole, title: Option<&str>, message: &str) -> Self {
        let root = GtkBox::builder()
            .orientation(Orientation::Horizontal)
            .spacing(8)
            .accessible_role(role)
            .build();
        root.add_css_class("overlay-note");
        root.add_css_class(tone.class());
        let icon = tone_icon(tone);
        root.append(&icon);
        let spinner = gtk::Spinner::new();
        spinner.set_valign(gtk::Align::Start);
        spinner.set_visible(false);
        root.append(&spinner);
        let text = GtkBox::new(Orientation::Vertical, 2);
        text.set_hexpand(true);
        let heading = flowing(title.unwrap_or_default(), gtk::AccessibleRole::Label);
        heading.add_css_class("overlay-note-title");
        heading.set_visible(title.is_some());
        let body = flowing(message, gtk::AccessibleRole::Label);
        text.append(&heading);
        text.append(&body);
        root.append(&text);
        let actions = GtkBox::new(Orientation::Horizontal, 6);
        root.append(&actions);
        Self {
            root,
            icon,
            spinner,
            title: heading,
            message: body,
            text,
            actions,
        }
    }

    pub(crate) fn add_action(&self, button: &Button) {
        self.actions.append(button);
    }

    /// An `×` that hides the note.
    pub(crate) fn dismiss_button(&self) -> Button {
        let dismiss = super::super::icon_button("window-close-symbolic", "Dismiss");
        dismiss.add_css_class("overlay-close");
        dismiss.set_valign(gtk::Align::Start);
        let weak = self.root.downgrade();
        dismiss.connect_clicked(move |_| {
            if let Some(root) = weak.upgrade() {
                root.set_visible(false);
            }
        });
        self.actions.append(&dismiss);
        dismiss
    }

    /// Shortens the note to one line, its title and `message`, for a window short of height.
    pub(crate) fn set_one_line(&self, message: &str) {
        self.text.set_orientation(Orientation::Horizontal);
        self.text.set_spacing(4);
        self.title.set_wrap(false);
        self.title.set_max_width_chars(-1);
        self.title.set_hexpand(false);
        self.message.set_wrap(false);
        self.message.set_ellipsize(gtk::pango::EllipsizeMode::End);
        self.message.set_text(&format!("\u{b7} {message}"));
        self.message.set_tooltip_text(Some(message));
    }
}

/// The 16px symbolic icon that alone carries a note's tone.
fn tone_icon(tone: Tone) -> Image {
    let icon = Image::from_icon_name(tone.icon());
    icon.set_pixel_size(16);
    icon.set_valign(gtk::Align::Start);
    icon.add_css_class("overlay-note-icon");
    icon.set_accessible_role(gtk::AccessibleRole::Presentation);
    icon
}

/// Puts `label` in a note where it stands, keeping its words and its visibility.
pub(crate) fn note_around(tone: Tone, label: &Label) -> GtkBox {
    let row = GtkBox::new(Orientation::Horizontal, 8);
    row.add_css_class("overlay-note");
    row.add_css_class(tone.class());
    row.append(&tone_icon(tone));
    let parent = label.parent().and_downcast::<GtkBox>();
    let before = label.prev_sibling();
    if let Some(parent) = &parent {
        parent.remove(label);
    }
    row.append(label);
    if let Some(parent) = &parent {
        parent.insert_child_after(&row, before.as_ref());
    }
    // The row is the box now.
    label.remove_css_class("profile-note");
    label
        .bind_property("visible", &row, "visible")
        .sync_create()
        .build();
    row
}
