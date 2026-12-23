//! The canvas: the page bar (arrows, page title, page controls and the model's name) above the
//! hardware preview, with the touch strip's and the sections' toolbars below it.

use crate::{card, feature_runtime::FeatureRuntime, preview, ArtworkUi, BindingUi};
use gtk::{prelude::*, Box as GtkBox, Label, Orientation};
use sdeck_plus::layers::LayerStore;
use std::{cell::RefCell, rc::Rc};

pub(super) struct Canvas {
    /// The page bar, the preview and the strip's toolbars, one above the other.
    pub(super) root: GtkBox,
    pub(super) preview: Rc<preview::PreviewView>,
}

impl Canvas {
    /// The preview follows `heading`, which names the control the Inspector edits, and
    /// the Appearance `target_picker`.
    pub(super) fn new(
        layers: &Rc<RefCell<LayerStore>>,
        binding_ui: &BindingUi,
        artwork: &ArtworkUi,
        feature_runtime: &FeatureRuntime,
        target_picker: &gtk::DropDown,
        settings_heading: &Label,
    ) -> Self {
        let layer_card = card();
        layer_card.add_css_class("navigation-card");
        layer_card.set_spacing(8);
        // The page arrows lead the page title; page management and the model's name share the
        // second row. Both rows stay narrow enough for the side panels in small windows.
        let page_title = GtkBox::new(Orientation::Horizontal, 12);
        page_title.append(feature_runtime.page_navigation());
        feature_runtime.indicator.set_hexpand(true);
        feature_runtime.indicator.add_css_class("canvas-title");
        page_title.append(&feature_runtime.indicator);
        layer_card.append(&page_title);
        let navigation_row = GtkBox::new(Orientation::Horizontal, 8);
        navigation_row.append(feature_runtime.controls());
        let model_name = Label::new(Some(&layers.borrow().model().name.to_uppercase()));
        model_name.add_css_class("model-name");
        model_name.set_hexpand(true);
        model_name.set_xalign(1.0);
        model_name.set_ellipsize(gtk::pango::EllipsizeMode::End);
        navigation_row.append(&model_name);
        layer_card.append(&navigation_row);
        // The chassis is built from the shown model's layout and rebuilt inside its
        // card when the model changes; see ui/preview.rs.
        let preview =
            preview::PreviewView::new(binding_ui, layers, artwork, target_picker, settings_heading);
        feature_runtime.attach_preview(&preview);
        let workspace = GtkBox::new(Orientation::Vertical, 8);
        workspace.add_css_class("studio-canvas");
        workspace.set_hexpand(true);
        workspace.append(&layer_card);
        workspace.append(preview.widget());
        // These two toolbars act on the preview's touch strip and exceed
        // the reading width of the inspector on small screens.
        for tools in [
            feature_runtime.touchscreen_controls(),
            feature_runtime.section_controls(),
        ] {
            tools.set_halign(gtk::Align::Center);
            workspace.append(tools);
        }
        Self {
            root: workspace,
            preview,
        }
    }
}
