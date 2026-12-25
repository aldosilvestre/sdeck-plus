//! One realized row of the tree. The list recycles these, so [`RowView::render`] sets every
//! part for whatever the row shows now.

use super::{model::NodeData, PageMini};
use gtk::{glib, prelude::*, Box as GtkBox, Image, Label, Orientation};
use std::{cell::RefCell, rc::Rc};

pub(super) struct RowView {
    pub(super) expander: gtk::TreeExpander,
    /// What a click on selects.
    pub(super) content: GtkBox,
    icon: Image,
    mini: gtk::DrawingArea,
    picture: Rc<RefCell<PageMini>>,
    name: Label,
    detail: Label,
    pub(super) more: gtk::MenuButton,
    shown: RefCell<Option<NodeData>>,
    /// Follows the arrow while bound, for assistive technology.
    watched: RefCell<Option<(gtk::TreeListRow, glib::SignalHandlerId)>>,
}

impl RowView {
    pub(super) fn new() -> Self {
        let icon = Image::new();
        icon.set_pixel_size(16);
        icon.add_css_class("sidebar-icon");
        let picture: Rc<RefCell<PageMini>> = Rc::default();
        let mini = gtk::DrawingArea::builder()
            .accessible_role(gtk::AccessibleRole::Presentation)
            .valign(gtk::Align::Center)
            .build();
        mini.add_css_class("sidebar-mini");
        let drawn = picture.clone();
        mini.set_draw_func(move |_, cr, width, height| drawn.borrow().draw(cr, width, height));

        let text = |class: &str| {
            let label = Label::new(None);
            label.set_xalign(0.0);
            label.set_ellipsize(gtk::pango::EllipsizeMode::End);
            // A deep row keeps a few letters and ellipsizes the rest; the tooltip has it all.
            label.set_width_chars(3);
            label.add_css_class(class);
            label
        };
        let (name, detail) = (text("sidebar-name"), text("sidebar-detail"));
        let words = GtkBox::new(Orientation::Vertical, 0);
        words.set_hexpand(true);
        words.set_valign(gtk::Align::Center);
        words.append(&name);
        words.append(&detail);

        let content = GtkBox::new(Orientation::Horizontal, 8);
        content.add_css_class("sidebar-row");
        content.set_hexpand(true);
        content.append(&icon);
        content.append(&mini);
        content.append(&words);

        let more = gtk::MenuButton::builder()
            .icon_name("view-more-symbolic")
            .valign(gtk::Align::Center)
            .build();
        more.set_has_frame(false);
        more.add_css_class("sidebar-more");

        let line = GtkBox::new(Orientation::Horizontal, 2);
        line.append(&content);
        line.append(&more);
        let expander = gtk::TreeExpander::new();
        // The list's row holds the focus and the accessible facts, not the expander inside it.
        expander.set_focusable(false);
        // One indent per level, so the guide lines match; a row without an arrow makes its own
        // room for one (see `bind`).
        expander.set_indent_for_icon(false);
        expander.set_child(Some(&line));
        Self {
            expander,
            content,
            icon,
            mini,
            picture,
            name,
            detail,
            more,
            shown: RefCell::default(),
            watched: RefCell::default(),
        }
    }

    /// The list's own row widget, which takes the keyboard focus (see [`row_of`]).
    pub(super) fn row(&self) -> Option<gtk::Widget> {
        row_of(&self.expander)
    }

    pub(super) fn more_has_focus(&self) -> bool {
        self.more
            .root()
            .and_then(|root| root.focus())
            .is_some_and(|focus| {
                focus == *self.more.upcast_ref::<gtk::Widget>() || focus.is_ancestor(&self.more)
            })
    }

    pub(super) fn bind(&self, row: &gtk::TreeListRow) {
        self.unbind();
        self.expander.set_list_row(Some(row));
        set_class(&self.content, "sidebar-leaf", !row.is_expandable());
        let expander = self.expander.downgrade();
        let handler = row.connect_expanded_notify(move |row| {
            if let Some(widget) = expander.upgrade().and_then(|expander| row_of(&expander)) {
                tell_open(&widget, row);
            }
        });
        self.watched.replace(Some((row.clone(), handler)));
    }

    pub(super) fn unbind(&self) {
        if let Some((row, handler)) = self.watched.take() {
            row.disconnect(handler);
        }
        self.more.popdown();
        self.more.set_popover(gtk::Popover::NONE);
        // The expander must not follow a tree row once its list row can be gone.
        self.expander.set_list_row(None);
        self.shown.take();
    }

    /// Shows `data`, doing nothing when the row already does.
    pub(super) fn render(&self, data: &NodeData) {
        if self.shown.borrow().as_ref() == Some(data) {
            return;
        }
        self.name.set_text(data.title());
        // A number that tells two pages apart ends the name: the cut then goes in the middle.
        self.name.set_ellipsize(if data.title().ends_with(')') {
            gtk::pango::EllipsizeMode::Middle
        } else {
            gtk::pango::EllipsizeMode::End
        });
        let detail = data.detail();
        self.detail.set_visible(!detail.is_empty());
        self.detail.set_text(&detail);

        let icon = match data {
            NodeData::Profile { .. } => Some("view-paged-symbolic"),
            NodeData::Folder { .. } => Some("folder-symbolic"),
            NodeData::NewPage { .. } => Some("list-add-symbolic"),
            NodeData::Page { .. } => None,
        };
        self.icon.set_visible(icon.is_some());
        self.icon.set_icon_name(icon);
        set_class(
            &self.icon,
            "sidebar-folder-icon",
            matches!(data, NodeData::Folder { .. }),
        );
        set_class(
            &self.content,
            "sidebar-new-page",
            matches!(data, NodeData::NewPage { .. }),
        );

        let picture = match data {
            NodeData::Page { mini, .. } => mini.clone(),
            _ => PageMini::default(),
        };
        let (width, height) = picture.size();
        self.mini.set_content_width(width);
        self.mini.set_content_height(height);
        self.mini.set_visible(width > 0);
        self.picture.replace(picture);
        self.mini.queue_draw();

        self.more
            .set_visible(!matches!(data, NodeData::NewPage { .. }));
        let options = format!("Options for {}", data.subject());
        self.more.set_tooltip_text(Some(&options));
        self.more
            .update_property(&[gtk::accessible::Property::Label(&options)]);
        self.content.set_tooltip_text(Some(&data.tooltip()));
        self.shown.replace(Some(data.clone()));
        self.decorate();
    }

    /// The highlight and the accessible facts, which belong to the list's row widget. Run again
    /// when the row comes into the window.
    pub(super) fn decorate(&self) {
        let (Some(row), shown) = (self.row(), self.shown.borrow()) else {
            return;
        };
        let (Some(data), Some(list_row)) = (shown.as_ref(), self.expander.list_row()) else {
            return;
        };
        let active = matches!(data, NodeData::Page { active: true, .. });
        set_class(&row, "sidebar-active", active);
        set_class(
            &row,
            "sidebar-current-profile",
            matches!(data, NodeData::Profile { current: true, .. }),
        );
        let level = i32::try_from(list_row.depth()).map_or(i32::MAX, |depth| depth + 1);
        row.update_property(&[
            gtk::accessible::Property::Label(&data.accessible()),
            gtk::accessible::Property::Level(level),
        ]);
        row.update_state(&[gtk::accessible::State::Selected(Some(active))]);
        tell_open(&row, &list_row);
    }
}

/// The list's row widget around `expander`.
///
/// `None` until the row is in the window. The list binds a new row before it adopts the row
/// widget, which is still floating then: a reference taken at that point sinks it, and dropping
/// the reference destroys the widget under the list.
fn row_of(expander: &gtk::TreeExpander) -> Option<gtk::Widget> {
    expander.root()?;
    expander.parent()
}

/// Whether the row is open, for assistive technology; a row without an arrow says neither.
fn tell_open(widget: &gtk::Widget, row: &gtk::TreeListRow) {
    let open = row.is_expandable().then(|| row.is_expanded());
    widget.update_state(&[gtk::accessible::State::Expanded(open)]);
}

fn set_class(widget: &impl IsA<gtk::Widget>, class: &str, on: bool) {
    if on {
        widget.add_css_class(class);
    } else {
        widget.remove_css_class(class);
    }
}
