//! The Action library: the toolbar (Add plugin, Update plugins) above the Actions, Dials and
//! Binding tabs, in a panel of one fixed width.

use crate::{
    card, descendant_label, plugin_add_ui, plugin_ui, stable_width, studio_heading, ui, BindingUi,
    LIBRARY_GUTTER, LIBRARY_WIDTH,
};
use gtk::{prelude::*, Box as GtkBox, Orientation};
use sdeck_plus::layers::LayerStore;
use std::{cell::RefCell, rc::Rc};

pub(super) struct Library {
    /// The panel, at its fixed width, in the sidebar column of the grid.
    pub(super) root: GtkBox,
    /// The pages the catalog and the dial presets are rebuilt into: their drop targets sit on
    /// preview controls that a model change replaces.
    pub(super) actions_page: GtkBox,
    pub(super) dials_page: GtkBox,
    /// The live information fields of the selected control's binding.
    pub(super) binding_page: GtkBox,
}

impl Library {
    /// The Actions and Dials pages start empty: `PreviewWiring` fills them from the preview.
    pub(super) fn new(layers: &Rc<RefCell<LayerStore>>, binding_ui: &BindingUi) -> Self {
        let binding_buttons = GtkBox::new(Orientation::Horizontal, 8);
        binding_buttons.append(&studio_heading("Action library"));
        let plugin_installed: plugin_add_ui::Notify = {
            let ui = binding_ui.clone();
            Rc::new(move |message, failed| ui.report(message, failed))
        };
        binding_buttons.append(&plugin_ui::add_button(
            &binding_ui.plugins,
            plugin_installed,
        ));
        binding_buttons.append(&plugin_ui::rescan_button(&binding_ui.plugins));
        let binding_toolbar = GtkBox::new(Orientation::Vertical, 8);
        binding_toolbar.add_css_class("binding-toolbar");
        binding_toolbar.set_margin_end(LIBRARY_GUTTER);
        binding_toolbar.append(&binding_buttons);
        let sidebar = GtkBox::new(Orientation::Vertical, 0);
        sidebar.set_hexpand(false);
        sidebar.add_css_class("settings-sidebar");
        let side_panel = card();
        side_panel.add_css_class("action-catalog");
        side_panel.set_vexpand(true);
        side_panel.set_hexpand(false);
        let tabs = gtk::Stack::builder()
            .vhomogeneous(false)
            .hhomogeneous(true)
            .build();
        // Pages the catalog and the dial presets are rebuilt into, because their
        // drop targets sit on preview controls that a model change replaces.
        let actions_page = GtkBox::new(Orientation::Vertical, 0);
        let dials_page = GtkBox::new(Orientation::Vertical, 0);
        // The Dials and Binding pages scroll in the tabs' scroller, so they keep the gutter their
        // scrollbar lives in; the Actions list keeps it inside its own scroller (action_catalog).
        dials_page.set_margin_end(LIBRARY_GUTTER);
        tabs.add_titled(&actions_page, Some("actions"), "Actions");
        let dials_tab = tabs.add_titled(&dials_page, Some("dials"), "Dials");
        // Only a model with dials has a Dials tab (and presets to fill it).
        dials_tab.set_visible(layers.borrow().model().dials > 0);
        let binding_page = GtkBox::new(Orientation::Vertical, 12);
        binding_page.set_margin_end(LIBRARY_GUTTER);
        binding_page.append(&ui::helper(
            "Options of the selected control's binding. They save as you change them.",
        ));
        binding_page.append(&binding_ui.info_toggle);
        binding_page.append(&binding_ui.info_row);
        let unavailable = ui::helper("Live information is not available for this control event.");
        binding_ui
            .info_toggle
            .bind_property("visible", &unavailable, "visible")
            .sync_create()
            .invert_boolean()
            .build();
        binding_page.append(&unavailable);
        tabs.add_titled(&binding_page, Some("binding"), "Binding");
        let switcher = gtk::StackSwitcher::builder().stack(&tabs).build();
        switcher.add_css_class("sidebar-tabs");
        switcher.set_margin_end(LIBRARY_GUTTER);
        // The tab captions may ellipsize, so the catalog keeps its fixed width.
        let mut tab = switcher.first_child();
        while let Some(button) = tab {
            if let Some(label) = descendant_label(&button) {
                label.set_ellipsize(gtk::pango::EllipsizeMode::End);
            }
            tab = button.next_sibling();
        }
        side_panel.append(&binding_toolbar);
        side_panel.append(&switcher);
        // The tabs scroll vertically only: sideways they always show whole.
        let tab_scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vscrollbar_policy(gtk::PolicyType::Automatic)
            .vexpand(true)
            .child(&tabs)
            .build();
        tab_scroll.add_css_class("library-scroll");
        side_panel.append(&tab_scroll);
        // Each side panel keeps one width whatever it shows: neither the height the grid allocates
        // nor the natural width of a tab, a form or a long name changes it (see stable_width).
        let library = stable_width::StableWidth::fixed(&side_panel, LIBRARY_WIDTH);
        library.set_vexpand(true);
        sidebar.append(&library);
        Self {
            root: sidebar,
            actions_page,
            dials_page,
            binding_page,
        }
    }
}
