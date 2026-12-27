//! The widgets of the header menu's Virtual Deck section, the switch row and the details under
//! it, and how they are built.
use super::{
    qr, PasswordForm, CHANGE_WAIT, CHANGE_WARNING, NO_VIEWERS, QR_SIZE, SESSION_PASSWORD,
    SWITCH_TIP, TITLE, VIEWER_ROWS, VIEWER_ROW_HEIGHT,
};
use crate::ui::{
    self,
    overlay::{note_around, Note, Tone},
};
use gtk::{prelude::*, Box as GtkBox, Button, Label, Orientation};
use std::rc::Rc;

/// Every widget of the menu section.
pub(crate) struct Widgets {
    /// The switch row, which the menu pins under its own rows.
    pub(crate) row: GtkBox,
    /// The details under the switch, which the menu scrolls.
    pub(crate) section: GtkBox,
    pub(crate) switch: gtk::Switch,
    /// What the switch is doing, in words, under the name.
    pub(super) state_line: Label,
    /// Why turning on (or opening the browser) failed.
    pub(crate) feedback: Label,
    pub(crate) first_time: GtkBox,
    /// "Set a password for this session…"; it never changes, so only tests read it.
    #[cfg(test)]
    pub(crate) first_notice: Label,
    pub(crate) first_form: PasswordForm,
    pub(crate) running: GtkBox,
    pub(crate) qr: qr::QrView,
    pub(crate) address: Label,
    pub(crate) copy: Button,
    pub(crate) open: Button,
    pub(crate) change: Button,
    pub(crate) change_form: PasswordForm,
    pub(crate) port: gtk::Entry,
    pub(crate) port_feedback: Label,
    /// Why nothing about the server can change for a moment.
    pub(super) restarting: GtkBox,
    pub(crate) viewers_heading: Label,
    pub(crate) viewers: gtk::ListBox,
    pub(crate) viewers_scroll: gtk::ScrolledWindow,
    pub(crate) no_viewers: Label,
}

/// A wrapping feedback line, hidden until it has something to say.
fn feedback_line() -> Label {
    let label = Label::builder()
        .accessible_role(gtk::AccessibleRole::Alert)
        .hexpand(true)
        .build();
    label.set_xalign(0.0);
    label.set_wrap(true);
    label.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    label.set_max_width_chars(38);
    label.set_visible(false);
    label
}

/// A monospace chip at most `characters` wide that wraps anywhere and can be
/// selected for copying.
fn chip(characters: i32) -> Label {
    let label = Label::new(None);
    label.add_css_class("reference-chip");
    label.set_xalign(0.0);
    label.set_wrap(true);
    label.set_wrap_mode(gtk::pango::WrapMode::Char);
    label.set_max_width_chars(characters);
    label.set_selectable(true);
    label
}

/// "Password" and "Port" headings, one width so their values line up.
fn row_heading(text: &str) -> Label {
    let label = Label::new(Some(text));
    label.add_css_class("section-label");
    label.set_xalign(0.0);
    label.set_size_request(70, -1);
    label
}

pub(super) fn build_widgets() -> Widgets {
    let row = GtkBox::new(Orientation::Horizontal, 10);
    row.add_css_class("virtual-deck-row");
    let icon = gtk::Image::from_icon_name("input-dialpad-symbolic");
    icon.set_pixel_size(16);
    icon.set_accessible_role(gtk::AccessibleRole::Presentation);
    row.append(&icon);
    let names = GtkBox::new(Orientation::Vertical, 0);
    names.set_hexpand(true);
    let title = Label::new(Some(TITLE));
    title.add_css_class("virtual-deck-title");
    title.set_xalign(0.0);
    names.append(&title);
    let state_line = Label::builder()
        .label("Off")
        .xalign(0.0)
        .accessible_role(gtk::AccessibleRole::Status)
        .build();
    state_line.add_css_class("virtual-deck-state");
    names.append(&state_line);
    row.append(&names);
    let switch = gtk::Switch::new();
    switch.set_valign(gtk::Align::Center);
    switch.set_tooltip_text(Some(SWITCH_TIP));
    switch.update_property(&[
        gtk::accessible::Property::Label(TITLE),
        gtk::accessible::Property::Description(SWITCH_TIP),
    ]);
    row.append(&switch);

    let section = GtkBox::new(Orientation::Vertical, 12);
    section.add_css_class("virtual-deck");
    let feedback = feedback_line();
    section.append(&feedback);
    note_around(Tone::Error, &feedback);

    // First time in this session: no password yet. The notice informs; it is
    // no warning, since nothing went wrong.
    let first_time = GtkBox::new(Orientation::Vertical, 10);
    let first_notice = Label::new(Some(SESSION_PASSWORD));
    first_notice.add_css_class("helper");
    first_notice.set_xalign(0.0);
    first_notice.set_wrap(true);
    first_notice.set_max_width_chars(38);
    first_time.append(&first_notice);
    let first_form = PasswordForm::new("Save and turn on", None);
    first_time.append(&first_form.root);
    first_time.set_visible(false);
    section.append(&first_time);

    // On: address, password, port and viewers.
    let running = GtkBox::new(Orientation::Vertical, 12);
    let address_row = GtkBox::new(Orientation::Horizontal, 12);
    let qr = qr::QrView::new(QR_SIZE);
    address_row.append(&qr.area);
    let address_column = GtkBox::new(Orientation::Vertical, 6);
    address_column.set_valign(gtk::Align::Center);
    address_column.set_hexpand(true);
    // Beside the QR code: "http://192.168.100.200:65535/" fits on one line.
    let address = chip(30);
    address_column.append(&address);
    let address_actions = GtkBox::new(Orientation::Horizontal, 6);
    let copy = ui::button("edit-copy-symbolic", "Copy");
    copy.set_tooltip_text(Some("Copy the address"));
    copy.update_property(&[gtk::accessible::Property::Label("Copy the address")]);
    let open = ui::button("web-browser-symbolic", "Open");
    open.set_tooltip_text(Some("Open the address in the browser"));
    open.update_property(&[gtk::accessible::Property::Label(
        "Open the address in the browser",
    )]);
    address_actions.append(&copy);
    address_actions.append(&open);
    address_column.append(&address_actions);
    address_row.append(&address_column);
    running.append(&address_row);

    let password_row = GtkBox::new(Orientation::Horizontal, 8);
    password_row.append(&row_heading("Password"));
    let set = Label::new(Some("Set"));
    set.add_css_class("helper");
    set.set_xalign(0.0);
    set.set_hexpand(true);
    password_row.append(&set);
    let change = Button::with_label("Change…");
    change.set_tooltip_text(Some("Change the password; every viewer is disconnected"));
    password_row.append(&change);
    running.append(&password_row);
    let change_form = PasswordForm::new("Change password", Some(CHANGE_WARNING));
    change_form.root.add_css_class("virtual-deck-subform");
    change_form.root.set_visible(false);
    running.append(&change_form.root);

    let port_row = GtkBox::new(Orientation::Horizontal, 8);
    let port_heading = row_heading("Port");
    port_row.append(&port_heading);
    let port = gtk::Entry::builder()
        .input_purpose(gtk::InputPurpose::Digits)
        .max_length(5)
        .width_chars(6)
        .max_width_chars(6)
        .tooltip_text("1024 to 65535; press Enter to restart the server on it")
        .build();
    port.update_property(&[gtk::accessible::Property::Label("Port")]);
    port_heading.set_mnemonic_widget(Some(&port));
    port_row.append(&port);
    let applies = Label::new(Some("Press Enter to restart the server on it."));
    applies.add_css_class("overlay-field-help");
    applies.set_xalign(0.0);
    applies.set_wrap(true);
    applies.set_max_width_chars(28);
    applies.set_hexpand(true);
    port_row.append(&applies);
    running.append(&port_row);
    // Why the port was not taken, under its row.
    let port_error = GtkBox::new(Orientation::Horizontal, 6);
    port_error.add_css_class("overlay-field-error");
    let error_icon = gtk::Image::from_icon_name("dialog-error-symbolic");
    error_icon.set_pixel_size(16);
    error_icon.set_valign(gtk::Align::Start);
    error_icon.set_accessible_role(gtk::AccessibleRole::Presentation);
    port_error.append(&error_icon);
    let port_feedback = feedback_line();
    port_error.append(&port_feedback);
    port_feedback
        .bind_property("visible", &port_error, "visible")
        .sync_create()
        .build();
    running.append(&port_error);
    let restarting = Note::busy(CHANGE_WAIT).root;
    restarting.set_visible(false);
    running.append(&restarting);

    let viewers_heading = Label::new(Some("Viewers (0)"));
    viewers_heading.add_css_class("overlay-field-label");
    viewers_heading.set_xalign(0.0);
    running.append(&viewers_heading);
    let viewers = gtk::ListBox::new();
    viewers.set_selection_mode(gtk::SelectionMode::None);
    viewers.add_css_class("folder-list");
    viewers.add_css_class("virtual-deck-viewers");
    viewers.update_property(&[gtk::accessible::Property::Label("Viewers")]);
    let viewers_scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vscrollbar_policy(gtk::PolicyType::Automatic)
        .propagate_natural_height(true)
        .max_content_height(VIEWER_ROWS * VIEWER_ROW_HEIGHT + 2)
        .child(&viewers)
        .build();
    viewers_scroll.set_visible(false);
    running.append(&viewers_scroll);
    let no_viewers = Label::new(Some(NO_VIEWERS));
    no_viewers.add_css_class("helper");
    no_viewers.set_xalign(0.0);
    running.append(&no_viewers);
    running.set_visible(false);
    section.append(&running);
    // The details show only around something: off, the menu ends at the switch.
    let sync = {
        let parts = [
            feedback.clone().upcast::<gtk::Widget>().downgrade(),
            first_time.clone().upcast::<gtk::Widget>().downgrade(),
            running.clone().upcast::<gtk::Widget>().downgrade(),
        ];
        let section = section.downgrade();
        Rc::new(move || {
            if let Some(section) = section.upgrade() {
                let shown = parts
                    .iter()
                    .filter_map(|part| part.upgrade())
                    .any(|part| part.get_visible());
                section.set_visible(shown);
            }
        })
    };
    sync();
    for part in [
        feedback.upcast_ref::<gtk::Widget>(),
        first_time.upcast_ref(),
        running.upcast_ref(),
    ] {
        let sync = sync.clone();
        part.connect_visible_notify(move |_| sync());
    }

    Widgets {
        row,
        section,
        switch,
        state_line,
        feedback,
        first_time,
        #[cfg(test)]
        first_notice,
        first_form,
        running,
        qr,
        address,
        copy,
        open,
        change,
        change_form,
        port,
        port_feedback,
        restarting,
        viewers_heading,
        viewers,
        viewers_scroll,
        no_viewers,
    }
}
