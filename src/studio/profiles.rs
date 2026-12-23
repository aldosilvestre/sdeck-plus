//! The picker the editor reads the selected page from, and what follows a change of it. The
//! tree is how a page is chosen; this picker stands in for it while the organization cannot be
//! used.

use crate::{
    bound_layer_picker, feature_runtime::FeatureRuntime, select_layer, ArtworkUi, BindingUi,
};
use gtk::prelude::*;
use sdeck_plus::layers::LayerStore;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

/// The page picker of the editor.
pub(super) struct PagePicker {
    /// The picker the editor reads the selected page from.
    pub(super) picker: gtk::DropDown,
    pub(super) model: gtk::StringList,
}

impl PagePicker {
    pub(super) fn new(layers: &Rc<RefCell<LayerStore>>) -> Self {
        let layer_model = gtk::StringList::new(&[]);
        for name in layers.borrow().names() {
            layer_model.append(&name);
        }
        let layer_picker = gtk::DropDown::new(Some(layer_model.clone()), gtk::Expression::NONE);
        bound_layer_picker(&layer_picker);
        layer_picker.set_hexpand(true);
        layer_picker.set_enable_search(true);
        let selected = layers
            .borrow()
            .names()
            .iter()
            .position(|n| n == layers.borrow().active())
            .unwrap_or(0);
        layer_picker.set_selected(selected as u32);
        Self {
            picker: layer_picker,
            model: layer_model,
        }
    }

    /// Choosing a page selects its layer and saves the choice.
    pub(super) fn connect(
        &self,
        layers: &Rc<RefCell<LayerStore>>,
        feature_runtime: &FeatureRuntime,
        binding_ui: &BindingUi,
        artwork: &ArtworkUi,
        updating_layers: &Rc<Cell<bool>>,
    ) {
        let layers = layers.clone();
        let runtime = feature_runtime.clone();
        let ui = binding_ui.clone();
        let artwork = artwork.clone();
        let updating_layers = updating_layers.clone();
        self.picker.connect_selected_notify(move |picker| {
            if updating_layers.get() {
                return;
            }
            let index = picker.selected() as usize;
            runtime.cancel_key_holds();
            if let Some(snapshot) = select_layer(&layers, index) {
                runtime.persist(snapshot);
            }
            ui.load_selected_binding(&layers);
            ui.refresh_summaries(&layers);
            artwork.refresh(false);
        });
    }
}
