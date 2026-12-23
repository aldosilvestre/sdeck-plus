//! The canvas: the breadcrumb, the guide of an empty page and the status line above the hardware
//! preview.

use super::{sidebar::SIDEBAR_WIDTH, steps::PANEL_MIN_WIDTH};
use crate::{
    feature_runtime::FeatureRuntime,
    preview,
    ui::overlay::{Note, Tone},
    ArtworkUi, BindingUi,
};
use gtk::{prelude::*, Box as GtkBox, Label, Orientation};
use sdeck_plus::layers::LayerStore;
use std::{cell::RefCell, rc::Rc};

/// The smallest the deck's column gets: what is left of a 935x480 window beside the sidebar, the
/// narrowest step panel and the header. The path with its position, the guide, the status line and
/// the popovers keep their room in it, and the smallest window is the same for every model (S7).
const MIN_WIDTH: i32 = 935 - SIDEBAR_WIDTH - PANEL_MIN_WIDTH;
const MIN_HEIGHT: i32 = 425;

pub(super) struct Canvas {
    /// The page header, the status line and the preview, one above the other.
    pub(super) root: GtkBox,
    pub(super) preview: Rc<preview::PreviewView>,
}

impl Canvas {
    /// The preview follows `heading`, which names the control the step panel edits, and
    /// the strip's picture `target_picker`.
    pub(super) fn new(
        layers: &Rc<RefCell<LayerStore>>,
        binding_ui: &BindingUi,
        artwork: &ArtworkUi,
        feature_runtime: &FeatureRuntime,
        target_picker: &gtk::DropDown,
        settings_heading: &Label,
    ) -> Self {
        // The chassis is built from the shown model's layout and rebuilt inside its
        // card when the model changes; see ui/preview.rs.
        let preview =
            preview::PreviewView::new(binding_ui, layers, artwork, target_picker, settings_heading);
        feature_runtime.attach_preview(&preview);
        let workspace = GtkBox::new(Orientation::Vertical, 8);
        workspace.add_css_class("studio-canvas");
        workspace.set_hexpand(true);
        workspace.set_size_request(MIN_WIDTH, MIN_HEIGHT);
        for header in feature_runtime.page_header() {
            workspace.append(&header);
        }
        workspace.append(&status_line(
            &feature_runtime.status,
            &feature_runtime.timer_status,
        ));
        workspace.append(preview.widget());
        Self {
            root: workspace,
            preview,
        }
    }
}

/// The one line above the deck, fed by the runtime's `status` and `timer` labels: a failure,
/// which stays until dismissed; the latest outcome of an action or a move; the running timer.
/// It takes no room while it has nothing to say.
fn status_line(status: &Label, timer: &Label) -> GtkBox {
    let line = GtkBox::new(Orientation::Horizontal, 10);
    line.add_css_class("status-line");
    line.set_visible(false);
    let error = Note::new(Tone::Error, None, "");
    error.root.add_css_class("status-line-error");
    error.root.set_visible(false);
    error.root.set_hexpand(true);
    let outcome = message_label("status-line-outcome");
    outcome.set_hexpand(true);
    let countdown = message_label("status-line-timer");
    for label in [&error.message, &outcome] {
        label.set_wrap(false);
        label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        label.set_max_width_chars(24);
    }
    error.dismiss_button();
    line.append(&error.root);
    line.append(&outcome);
    line.append(&countdown);

    let shown = {
        let (line, note) = (line.downgrade(), error.root.downgrade());
        let (outcome, countdown) = (outcome.downgrade(), countdown.downgrade());
        Rc::new(move || {
            let (Some(line), Some(note), Some(outcome), Some(countdown)) = (
                line.upgrade(),
                note.upgrade(),
                outcome.upgrade(),
                countdown.upgrade(),
            ) else {
                return;
            };
            line.set_visible(
                note.get_visible() || outcome.get_visible() || countdown.get_visible(),
            );
        })
    };
    let changed = shown.clone();
    error.root.connect_visible_notify(move |_| changed());

    let message = {
        let (root, words) = (error.root.downgrade(), error.message.downgrade());
        let (outcome, shown) = (outcome.downgrade(), shown.clone());
        Rc::new(move |status: &Label| {
            let (Some(root), Some(words), Some(outcome)) =
                (root.upgrade(), words.upgrade(), outcome.upgrade())
            else {
                return;
            };
            let text = status.text();
            if text.is_empty() {
                root.set_visible(false);
                say(&outcome, "", false);
            } else if status.has_css_class("feedback-error") {
                words.set_text(&text);
                words.set_tooltip_text(Some(&text));
                root.set_visible(true);
                // The message was first taken for an outcome, before its tone was set.
                if outcome.text() == text {
                    say(&outcome, "", false);
                }
            } else {
                say(&outcome, &text, status.has_css_class("feedback-success"));
            }
            shown();
        })
    };
    let told = message.clone();
    status.connect_label_notify(move |status| told(status));
    status.connect_css_classes_notify(move |status| message(status));

    let ticking = countdown.downgrade();
    let tick = Rc::new(move |timer: &Label| {
        let Some(countdown) = ticking.upgrade() else {
            return;
        };
        let succeeded = timer.has_css_class("feedback-success");
        say(&countdown, &timer.text(), succeeded);
        shown();
    });
    let told = tick.clone();
    timer.connect_label_notify(move |timer| told(timer));
    timer.connect_css_classes_notify(move |timer| tick(timer));
    line
}

fn message_label(class: &str) -> Label {
    let label = Label::builder()
        .xalign(0.0)
        .accessible_role(gtk::AccessibleRole::Status)
        .visible(false)
        .build();
    label.add_css_class(class);
    label
}

/// Puts `text` in a part of the status line; an empty one takes no room.
fn say(label: &Label, text: &str, succeeded: bool) {
    label.set_text(text);
    label.set_tooltip_text(Some(text).filter(|text| !text.is_empty()));
    if succeeded {
        label.add_css_class("succeeded");
    } else {
        label.remove_css_class("succeeded");
    }
    label.set_visible(!text.is_empty());
}
