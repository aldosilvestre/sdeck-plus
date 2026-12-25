//! Menus of the guided overlays: rows with an icon, a shortcut hint and, when they cannot be
//! used, the reason in words.
use super::*;

/// One row of a menu.
pub(crate) struct Row<'a> {
    pub(crate) icon: &'a str,
    pub(crate) caption: &'a str,
    /// A real keyboard shortcut of the action.
    pub(crate) hint: Option<&'a str>,
    /// Why the row cannot be used; `None` when it can.
    pub(crate) unavailable: Option<&'a str>,
    pub(crate) destructive: bool,
}

pub(crate) fn row(row: &Row) -> Button {
    let button = Button::builder()
        .accessible_role(gtk::AccessibleRole::MenuItem)
        .build();
    button.add_css_class("overlay-row");
    button.set_has_frame(false);
    let line = GtkBox::new(Orientation::Horizontal, 10);
    let icon = Image::from_icon_name(row.icon);
    icon.set_pixel_size(16);
    icon.set_accessible_role(gtk::AccessibleRole::Presentation);
    line.append(&icon);
    let text = GtkBox::new(Orientation::Vertical, 0);
    text.set_hexpand(true);
    text.set_valign(gtk::Align::Center);
    let caption = Label::new(Some(row.caption));
    caption.set_xalign(0.0);
    text.append(&caption);
    // Said in words under the caption: a greyed row alone does not explain itself.
    if let Some(reason) = row.unavailable {
        let why = flowing(reason, gtk::AccessibleRole::Label);
        why.add_css_class("overlay-row-reason");
        text.append(&why);
        button.set_sensitive(false);
        button.update_property(&[gtk::accessible::Property::Description(reason)]);
    }
    line.append(&text);
    if let Some(hint) = row.hint {
        let key = Label::new(Some(hint));
        key.add_css_class("key-hint");
        key.set_valign(gtk::Align::Center);
        line.append(&key);
        button.update_property(&[gtk::accessible::Property::KeyShortcuts(hint)]);
    }
    if row.destructive {
        button.add_css_class("destructive");
    }
    button.set_child(Some(&line));
    button.update_property(&[gtk::accessible::Property::Label(row.caption)]);
    button
}

/// A menu of `sections` of rows divided by hairlines, under an optional line naming what the
/// rows act on. Taking a row closes it.
pub(crate) fn menu(
    trigger: &impl IsA<gtk::Widget>,
    label: &str,
    context: Option<&str>,
    sections: &[&[Button]],
) -> Popover {
    let popover = Popover::new(trigger, Width::Small, label);
    popover.widget.add_css_class("overlay-menu");
    popover.frame.header.root.set_visible(false);
    let body = &popover.frame.body;
    body.set_spacing(0);
    move_with_arrows(body);
    if let Some(context) = context {
        let line = flowing(context, gtk::AccessibleRole::Label);
        line.add_css_class("overlay-context");
        body.append(&line);
    }
    for (index, section) in sections.iter().enumerate() {
        if index > 0 {
            body.append(&gtk::Separator::new(Orientation::Horizontal));
        }
        for row in *section {
            body.append(row);
            let close = popover.closer();
            row.connect_clicked(move |_| close());
        }
    }
    popover
}

/// Up and Down go round the rows that can be used; Home and End jump to the ends. The keys of
/// another control of `body` are left to it.
pub(crate) fn move_with_arrows(body: &GtkBox) {
    let keys = gtk::EventControllerKey::new();
    let weak = body.downgrade();
    keys.connect_key_pressed(move |_, key, _, _| {
        let Some(body) = weak.upgrade() else {
            return glib::Propagation::Proceed;
        };
        let mut rows = Vec::new();
        let mut child = body.first_child();
        while let Some(widget) = child {
            child = widget.next_sibling();
            if widget.is::<Button>() && widget.is_sensitive() {
                rows.push(widget);
            }
        }
        let at = rows.iter().position(|row| row.has_focus());
        if at.is_none() && body.focus_child().is_some() {
            return glib::Propagation::Proceed;
        }
        let last = rows.len().saturating_sub(1);
        let to = match key {
            gtk::gdk::Key::Down => at.map_or(0, |at| if at >= last { 0 } else { at + 1 }),
            gtk::gdk::Key::Up => at.map_or(last, |at| at.checked_sub(1).unwrap_or(last)),
            gtk::gdk::Key::Home => 0,
            gtk::gdk::Key::End => last,
            _ => return glib::Propagation::Proceed,
        };
        if let Some(row) = rows.get(to) {
            row.grab_focus();
            // Taking the key here skips GTK's own handling, which is what shows the focus ring.
            if let Some(window) = row.root().and_downcast::<gtk::Window>() {
                gtk::prelude::GtkWindowExt::set_focus_visible(&window, true);
            }
        }
        glib::Propagation::Stop
    });
    body.add_controller(keys);
}
