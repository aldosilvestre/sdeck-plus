//! The window's state when a configuration cannot be opened at start-up
//! (design/guided-overlays, "Start-up error"): what failed, which file to repair and where it
//! is, filling the window. There is no editor behind it, and nothing is written.

use crate::{clamp, ui::overlay::Tone};
use gtk::{prelude::*, Box as GtkBox, Image, Label, Orientation};
use std::path::Path;

/// The widest the card gets.
const CARD_WIDTH: i32 = 560;

/// The card with `title`, `detail` and, when it is known, the `folder` that holds the files.
/// A window too short for it scrolls.
pub(crate) fn view(title: &str, detail: &str, folder: Option<&Path>) -> gtk::Widget {
    let card = GtkBox::builder()
        .orientation(Orientation::Vertical)
        .spacing(10)
        .valign(gtk::Align::Center)
        .accessible_role(gtk::AccessibleRole::Alert)
        .css_classes(["startup-card"])
        .build();
    card.update_property(&[
        gtk::accessible::Property::Label(title),
        gtk::accessible::Property::Description(detail),
    ]);

    let icon = Image::from_icon_name("dialog-warning-symbolic");
    icon.set_pixel_size(20);
    icon.set_halign(gtk::Align::Start);
    icon.add_css_class("overlay-icon");
    icon.add_css_class(Tone::Error.class());
    icon.set_accessible_role(gtk::AccessibleRole::Presentation);
    card.append(&icon);

    card.append(&words(title, "startup-title", gtk::AccessibleRole::Heading));
    card.append(&words(detail, "startup-detail", gtk::AccessibleRole::Label));
    if let Some(folder) = folder {
        let chip = words(
            &shown_folder(folder),
            "startup-folder",
            gtk::AccessibleRole::Label,
        );
        chip.add_css_class("reference-chip");
        card.append(&chip);
    }

    gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .hexpand(true)
        .vexpand(true)
        .child(&clamp::Clamp::new(&card, CARD_WIDTH))
        .css_classes(["startup-state"])
        .build()
        .upcast()
}

/// Text that wraps in the card and can be copied with the pointer; it takes no focus, so
/// nothing opens selected.
fn words(text: &str, class: &str, role: gtk::AccessibleRole) -> Label {
    Label::builder()
        .label(text)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .xalign(0.0)
        .max_width_chars(64)
        .selectable(true)
        .focusable(false)
        .accessible_role(role)
        .css_classes([class])
        .build()
}

/// The folder as a path with the home folder written `~`, ending in `/`.
fn shown_folder(folder: &Path) -> String {
    let home = std::env::var_os("HOME").filter(|home| !home.is_empty());
    match home.and_then(|home| folder.strip_prefix(home).ok().map(Path::to_path_buf)) {
        Some(rest) => format!("~/{}/", rest.display()),
        None => format!("{}/", folder.display()),
    }
}
