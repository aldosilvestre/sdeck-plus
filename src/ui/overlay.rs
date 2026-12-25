//! The one anatomy of the guided overlays (design/guided-overlays): popovers, task dialogs and
//! decisions share a header, a body that scrolls within the window's height, whatever stays
//! pinned above the action row, and that row itself (a note, Cancel with its `Esc` hint, at most
//! one primary action). Fields, inline notes and menu rows complete them.
//!
//! The submodules are mounted with `#[path]` because `examples/ui_showcase.rs` mounts `ui.rs`
//! that way too.
// The app's surfaces adopt these builders one by one, and `ui_showcase` uses none of them.
#![allow(dead_code, unused_imports)]

use super::{add_key_hint, style_dialog, track_motion};
use gtk::{glib, prelude::*, Box as GtkBox, Button, Image, Label, Orientation};

#[path = "overlay/dialog.rs"]
mod dialog;
#[path = "overlay/field.rs"]
mod field;
#[path = "overlay/menu.rs"]
pub(crate) mod menu;
#[path = "overlay/note.rs"]
mod note;
#[path = "overlay/popover.rs"]
mod popover;

pub(crate) use dialog::{Decision, Dialog, TASK_WIDTH};
pub(crate) use field::{ErrorLine, Field};
pub(crate) use note::{note_around, Note};
pub(crate) use popover::{Popover, Width};

/// The least height the scrolling body keeps, however small the window.
const MIN_BODY: i32 = 80;
/// The natural width of wrapping text, in characters. It asks for no more than the narrowest
/// overlay holds, yet is wide enough for GTK to measure a title bar, which it does without
/// telling it the window's width.
const FLOWING_CHARS: i32 = 32;

/// What a note or an icon tile is about. The tone colours a 16px icon and a soft fill; the words
/// always say what happened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tone {
    Neutral,
    Info,
    Success,
    Warning,
    Error,
}

impl Tone {
    /// The CSS class that carries the tone.
    pub(crate) fn class(self) -> &'static str {
        match self {
            Self::Neutral => "neutral",
            Self::Info => "info",
            Self::Success => "success",
            Self::Warning => "warning",
            Self::Error => "error",
        }
    }

    pub(crate) fn icon(self) -> &'static str {
        match self {
            Self::Neutral | Self::Info => "dialog-information-symbolic",
            Self::Success => "object-select-symbolic",
            Self::Warning => "dialog-warning-symbolic",
            Self::Error => "dialog-error-symbolic",
        }
    }
}

/// Text that wraps to the width it is given instead of asking for more.
fn flowing(text: &str, role: gtk::AccessibleRole) -> Label {
    Label::builder()
        .label(text)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .xalign(0.0)
        .max_width_chars(FLOWING_CHARS)
        .hexpand(true)
        .accessible_role(role)
        .build()
}

/// The title and the optional subtitle at the top of an overlay.
#[derive(Clone)]
pub(crate) struct Header {
    pub(crate) root: GtkBox,
    pub(crate) title: Label,
    pub(crate) subtitle: Label,
}

impl Header {
    fn new(title: &str) -> Self {
        let root = GtkBox::new(Orientation::Horizontal, 8);
        root.add_css_class("overlay-header");
        let text = GtkBox::new(Orientation::Vertical, 2);
        text.set_hexpand(true);
        text.set_valign(gtk::Align::Center);
        let title = flowing(title, gtk::AccessibleRole::Heading);
        title.add_css_class("overlay-title");
        let subtitle = flowing("", gtk::AccessibleRole::Label);
        subtitle.add_css_class("overlay-subtitle");
        subtitle.set_visible(false);
        text.append(&title);
        text.append(&subtitle);
        root.append(&text);
        Self {
            root,
            title,
            subtitle,
        }
    }

    pub(crate) fn set_subtitle(&self, subtitle: Option<&str>) {
        self.subtitle.set_text(subtitle.unwrap_or_default());
        self.subtitle.set_visible(subtitle.is_some());
    }

    /// A quiet close button at the end of the header.
    pub(crate) fn close_button(&self) -> Button {
        let close = super::icon_button("window-close-symbolic", "Close");
        close.add_css_class("overlay-close");
        close.set_valign(gtk::Align::Center);
        self.root.append(&close);
        close
    }
}

/// The action row: a note at its start, then Cancel and at most one primary action at its end.
#[derive(Clone)]
pub(crate) struct Footer {
    pub(crate) root: GtkBox,
    /// What the primary action still needs, beside the buttons.
    pub(crate) note: Label,
    actions: GtkBox,
}

impl Footer {
    fn new() -> Self {
        let root = GtkBox::new(Orientation::Horizontal, 8);
        root.add_css_class("overlay-footer");
        root.set_visible(false);
        let note = Label::new(None);
        note.add_css_class("overlay-footnote");
        note.set_xalign(0.0);
        note.set_ellipsize(gtk::pango::EllipsizeMode::End);
        note.set_visible(false);
        root.append(&note);
        let actions = GtkBox::new(Orientation::Horizontal, 8);
        actions.set_hexpand(true);
        actions.set_halign(gtk::Align::End);
        root.append(&actions);
        Self {
            root,
            note,
            actions,
        }
    }

    pub(crate) fn set_note(&self, note: Option<&str>) {
        self.note.set_text(note.unwrap_or_default());
        self.note.set_visible(note.is_some());
        if note.is_some() {
            self.root.set_visible(true);
        }
    }

    /// The dismissal, with its `Esc` hint; it comes first.
    pub(crate) fn cancel(&self, caption: &str) -> Button {
        let button = Button::with_label(caption);
        add_key_hint(button.upcast_ref(), "Esc");
        self.actions.prepend(&button);
        self.root.set_visible(true);
        button
    }

    /// The one primary (or destructive) action, last.
    pub(crate) fn primary(&self, button: &Button) {
        self.actions.append(button);
        self.root.set_visible(true);
    }
}

/// The parts of an overlay, top to bottom. Callers fill `body`, and `top` or `bottom` with what
/// must stay in place while the body scrolls.
#[derive(Clone)]
pub(crate) struct Frame {
    pub(crate) root: GtkBox,
    pub(crate) header: Header,
    /// Pinned under the header, such as a search entry. Hidden until something is added.
    pub(crate) top: GtkBox,
    pub(crate) scroller: gtk::ScrolledWindow,
    pub(crate) body: GtkBox,
    /// Pinned above the action row, such as a note. Hidden until something is added.
    pub(crate) bottom: GtkBox,
    pub(crate) footer: Footer,
}

impl Frame {
    fn new(title: &str, body_role: gtk::AccessibleRole) -> Self {
        let root = GtkBox::new(Orientation::Vertical, 0);
        root.add_css_class("overlay-frame");
        let header = Header::new(title);
        let pinned = |class: &str| {
            let area = GtkBox::new(Orientation::Vertical, 8);
            area.add_css_class(class);
            area.set_visible(false);
            area
        };
        let top = pinned("overlay-top");
        let bottom = pinned("overlay-bottom");
        let body = GtkBox::builder()
            .orientation(Orientation::Vertical)
            .spacing(12)
            .accessible_role(body_role)
            .build();
        body.add_css_class("overlay-body");
        let scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vscrollbar_policy(gtk::PolicyType::Automatic)
            .propagate_natural_height(true)
            .vexpand(true)
            .child(&body)
            .build();
        let footer = Footer::new();
        // The action row is ruled off only while the body scrolls under it.
        let weak = root.downgrade();
        scroller.vadjustment().connect_changed(move |adjustment| {
            let Some(root) = weak.upgrade() else { return };
            if adjustment.upper() > adjustment.page_size() + 0.5 {
                root.add_css_class("overlay-scrolls");
            } else {
                root.remove_css_class("overlay-scrolls");
            }
        });
        root.append(&header.root);
        root.append(&top);
        root.append(&scroller);
        root.append(&bottom);
        root.append(&footer.root);
        Self {
            root,
            header,
            top,
            scroller,
            body,
            bottom,
            footer,
        }
    }

    pub(crate) fn pin_top(&self, widget: &impl IsA<gtk::Widget>) {
        self.top.append(widget);
        self.top.set_visible(true);
    }

    pub(crate) fn pin_bottom(&self, widget: &impl IsA<gtk::Widget>) {
        self.bottom.append(widget);
        self.bottom.set_visible(true);
    }

    /// Takes away what was pinned above the action row.
    pub(crate) fn clear_bottom(&self) {
        while let Some(child) = self.bottom.first_child() {
            self.bottom.remove(&child);
        }
        self.bottom.set_visible(false);
    }

    /// Bounds the scrolling body so that the whole overlay, `width` wide, is at most `height`
    /// tall.
    pub(crate) fn fit(&self, width: i32, height: i32) {
        let fixed: i32 = [
            &self.header.root,
            &self.top,
            &self.bottom,
            &self.footer.root,
        ]
        .into_iter()
        // The part's own flag: a popover's parts are not "visible" before it opens.
        .filter(|part| part.get_visible())
        .map(|part| part.measure(Orientation::Vertical, width).1)
        .sum();
        self.scroller
            .set_max_content_height((height - fixed).max(MIN_BODY));
    }
}
