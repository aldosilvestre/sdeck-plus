//! Modal windows of the guided overlays: the task window (a review or a long job) and the
//! decision about something destructive or replaced.
use super::*;

pub(crate) const DECISION_WIDTH: i32 = 400;
pub(crate) const TASK_WIDTH: i32 = 560;
/// The tallest a task window grows before its body scrolls.
const TASK_HEIGHT: i32 = 640;
/// Left free between a dialog and the height of the window under it.
const WINDOW_MARGIN: i32 = 24;
/// What a decision draws around its detail: title row, action row, gaps and padding.
const DECISION_CHROME: i32 = 170;

/// A modal task window; clones share it.
#[derive(Clone)]
pub(crate) struct Dialog {
    pub(crate) window: gtk::Window,
    pub(crate) frame: Frame,
}

impl Dialog {
    /// A window 560px wide over `parent`, its header as the title bar (so it can still be
    /// dragged by it). The caller adds its close button, its body and its actions.
    pub(crate) fn task(parent: Option<&gtk::Window>, title: &str) -> Self {
        let window = gtk::Window::builder()
            .title(title)
            .modal(true)
            .resizable(false)
            .default_width(TASK_WIDTH)
            .build();
        window.set_transient_for(parent);
        window.add_css_class("guided-dialog");
        track_motion(&window);
        let frame = Frame::new(title, gtk::AccessibleRole::Group);
        frame.root.remove(&frame.header.root);
        let handle = gtk::WindowHandle::new();
        handle.add_css_class("overlay-titlebar");
        handle.set_child(Some(&frame.header.root));
        window.set_titlebar(Some(&handle));
        frame.root.set_width_request(TASK_WIDTH);
        window.set_child(Some(&frame.root));
        let escape = gtk::EventControllerKey::new();
        escape.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = window.downgrade();
        escape.connect_key_pressed(move |_, key, _, _| {
            if key != gtk::gdk::Key::Escape {
                return glib::Propagation::Proceed;
            }
            if let Some(window) = weak.upgrade() {
                window.close();
            }
            glib::Propagation::Stop
        });
        window.add_controller(escape);
        Self { window, frame }
    }

    /// How tall the window may be, title bar included.
    pub(crate) fn height_bound(&self) -> i32 {
        bound(self.window.transient_for().as_ref(), TASK_HEIGHT)
    }

    /// Bounds the body by the height of the window it sits over. Call it after changing what
    /// is pinned above the action row.
    pub(crate) fn fit(&self) {
        // The header is the title bar, which the theme may make taller than the header itself.
        let height = |widget: &gtk::Widget| widget.measure(Orientation::Vertical, TASK_WIDTH).1;
        let theme = self.window.titlebar().map_or(0, |bar| {
            height(&bar) - height(self.frame.header.root.upcast_ref())
        });
        self.frame.fit(TASK_WIDTH, self.height_bound() - theme);
    }
}

/// `most`, or less when the window under the dialog is shorter.
fn bound(parent: Option<&gtk::Window>, most: i32) -> i32 {
    parent
        .map(|parent| parent.height())
        .filter(|height| *height > 0)
        .map_or(most, |height| most.min(height - WINDOW_MARGIN))
}

/// A question about something destructive or replaced: its title names the target, and the
/// focus starts on Cancel.
pub(crate) struct Decision<'a> {
    pub(crate) title: &'a str,
    /// What goes with it.
    pub(crate) detail: &'a str,
    /// The verb of the action, such as "Delete page".
    pub(crate) confirm: &'a str,
    pub(crate) tone: Tone,
    pub(crate) icon: &'a str,
}

impl Decision<'_> {
    /// The dialog, still to be presented. Only `ResponseType::Accept` means go ahead.
    pub(crate) fn dialog(&self, parent: Option<&gtk::Window>) -> gtk::Dialog {
        let dialog = gtk::Dialog::builder()
            .title(self.title)
            .modal(true)
            .destroy_with_parent(true)
            .resizable(false)
            .accessible_role(gtk::AccessibleRole::AlertDialog)
            .build();
        dialog.set_transient_for(parent);
        style_dialog(&dialog);
        dialog.add_css_class("guided-decision");
        track_motion(&dialog);
        let content = dialog.content_area();
        // 14px of the dialog's own padding on each side.
        content.set_size_request(DECISION_WIDTH - 28, -1);
        let head = GtkBox::new(Orientation::Horizontal, 10);
        let icon = Image::from_icon_name(self.icon);
        icon.set_pixel_size(20);
        icon.set_accessible_role(gtk::AccessibleRole::Presentation);
        icon.add_css_class("overlay-icon");
        icon.add_css_class(self.tone.class());
        icon.set_valign(gtk::Align::Start);
        head.append(&icon);
        let title = flowing(self.title, gtk::AccessibleRole::Heading);
        title.add_css_class("dialog-title");
        head.append(&title);
        content.append(&head);
        let detail = flowing(self.detail, gtk::AccessibleRole::Label);
        detail.add_css_class("helper");
        let scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height((bound(parent, TASK_HEIGHT) - DECISION_CHROME).max(MIN_BODY))
            .child(&detail)
            .build();
        content.append(&scroller);
        dialog.update_property(&[gtk::accessible::Property::Description(self.detail)]);
        let cancel = super::super::dismiss_button(&dialog, "Cancel", gtk::ResponseType::Cancel);
        let confirm = dialog.add_button(self.confirm, gtk::ResponseType::Accept);
        confirm.add_css_class(match self.tone {
            Tone::Warning | Tone::Error => "destructive-action",
            _ => "suggested-action",
        });
        // Nothing is lost by pressing Enter.
        dialog.set_default_response(gtk::ResponseType::Cancel);
        dialog.connect_map(move |_| {
            cancel.grab_focus();
        });
        dialog
    }
}
