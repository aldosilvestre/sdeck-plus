//! The Studio body: one model's complete editor under the header. The tree sidebar, the canvas
//! with the deck and the step panel of the chosen control sit side by side, so actions drag from
//! the panel's picker straight onto the deck.
//!
//! Each part lives in its own module and hands back a small struct of the widgets the rest needs,
//! so a part can be re-parented or replaced alone: [`sidebar::Sidebar`] (built and fed by the
//! feature runtime), [`canvas::Canvas`] and [`panel::Panel`] (with the footer buttons and strip
//! pictures of [`inspector`], the step panel's footer and pictures, and the picker entries of
//! [`library`]).
//!
//! # Order
//!
//! `build_body` keeps the order the body was always built in, because signal handlers run in the
//! order they were connected and a few builders have effects beyond their own widgets:
//!
//! - The editor ([`BindingUi`]) is loaded before `FeatureRuntime::new`, which connects its own
//!   handlers to the editor's pickers (the control and number pickers among them).
//! - The control picker's handlers run in this order: the runtime's, then `connect_selection`'s
//!   (it reloads the editor); the number picker's: the runtime's, then `connect_selection`'s.
//!   Reloading the editor first saves what was typed for the control it showed (`autosave`), so
//!   the edit carries its own control.
//! - `FeatureRuntime::new` builds the sidebar, the breadcrumb and the guide, fills them from the
//!   stores and attaches the editor's autosave to the runtime, so an edit of a form built
//!   earlier saves nothing until then. The action picker reports its edits from
//!   `connect_selection`, after the form of the chosen action is shown, so autosave reads that
//!   form and not the one it replaced.
//! - The heading and the strip's picture controls are made before the canvas: the preview
//!   follows them.
//! - `PreviewWiring::connect` runs once the canvas exists.
//! - The step panel is built after the canvas, whose preview it reads, and it watches the editor
//!   from then on.

pub(crate) mod action_card;
pub(crate) mod breadcrumb;
mod canvas;
pub(crate) mod control_preview;
pub(crate) mod guide;
pub(crate) mod idle_panel;
mod inspector;
mod library;
pub(crate) mod manage_plugins;
pub(crate) mod obs_settings;
pub(crate) mod page_minis;
mod panel;
mod profiles;
pub(crate) mod removal_summary;
pub(super) mod sidebar;
pub(crate) mod steps;
pub(crate) mod text_options;
pub(crate) mod tree_menus;

pub(crate) use panel::Panel;
#[cfg(test)]
pub(crate) use steps::{PANEL_MIN_WIDTH, PANEL_WIDTH};

use crate::{
    action_form, autosave, button_text_editor, control_heading,
    feature_runtime::{self, PluginSidebars},
    ui, ArtworkUi, BindingUi, Body, BodyHost, LayerCommand, PreviewWiring,
};
use gtk::{prelude::*, ApplicationWindow, Box as GtkBox, Label, Orientation};
use sdeck_plus::{binding_editor::ControlKind, layers::LayerStore};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::mpsc,
};

/// The picker entry of the action a drop assigned, to remember it as chosen.
pub(crate) fn picker_entry_id(action: &crate::action_catalog::CatalogAction) -> String {
    library::entry_id(action)
}

/// The picker entry of dial preset `index`.
pub(crate) fn preset_entry_id(index: usize) -> String {
    library::entry_id_of_preset(index)
}

pub(super) fn build_body(
    window: ApplicationWindow,
    layers: Rc<RefCell<LayerStore>>,
    artwork: ArtworkUi,
    layer_sender: mpsc::Sender<LayerCommand>,
    host: BodyHost<'_>,
    send_initial: bool,
) -> Body {
    let BodyHost {
        toast,
        shell,
        plugins,
        guide_dismissed,
    } = host;
    let updating_layers = Rc::new(Cell::new(false));
    report_conflicts(&layers, &toast);
    // What is switched off while the stores are replaced or written elsewhere.
    let editing = GtkBox::new(Orientation::Vertical, 0);

    let page_picker = profiles::PagePicker::new(&layers);
    let binding_ui = binding_editor(&layers, &page_picker, plugins, &toast);
    let feature_runtime = feature_runtime::FeatureRuntime::new(
        layers.clone(),
        binding_ui.clone(),
        artwork.clone(),
        layer_sender.clone(),
        updating_layers.clone(),
    );
    feature_runtime.share_guide_dismissal(guide_dismissed);
    stop_on_shutdown(&window, &feature_runtime);

    // Names the control being edited; the preview follows it.
    let heading = Label::new(Some(&control_heading(ControlKind::Button, Some(1))));
    heading.add_css_class("control-heading");
    let appearance =
        inspector::Appearance::new(&window, layers.borrow().model(), &artwork, &feature_runtime);
    let text_editor = button_text_editor::ButtonTextEditor::new(&artwork, &binding_ui.autosave);
    *artwork.text_editor.borrow_mut() = Rc::downgrade(&text_editor);
    text_editor.attach_image_controls(&window);
    let actions =
        inspector::Actions::new(&layers, &artwork, &binding_ui, &feature_runtime, &window);
    page_picker.connect(
        &layers,
        &feature_runtime,
        &binding_ui,
        &artwork,
        &updating_layers,
    );
    connect_selection(&layers, &binding_ui);

    // Sidebar, canvas and step panel side by side, so actions drag straight onto the deck. The
    // side panels keep their width at every window size; the canvas takes the rest and its
    // preview shrinks to fit.
    let canvas = canvas::Canvas::new(
        &layers,
        &binding_ui,
        &artwork,
        &feature_runtime,
        &appearance.target_picker,
        &heading,
    );
    {
        let wiring = PreviewWiring {
            ui: binding_ui.clone(),
            layers: layers.clone(),
            artwork: artwork.clone(),
            runtime: feature_runtime.clone(),
            text_editor: text_editor.clone(),
            root: shell.downgrade(),
            heading: heading.clone(),
            target_picker: appearance.target_picker.clone(),
        };
        wiring.connect(&canvas.preview);
    }
    let panel = panel::Panel::new(panel::Parts {
        ui: binding_ui.clone(),
        layers: layers.clone(),
        artwork: artwork.clone(),
        runtime: feature_runtime.clone(),
        deck: Rc::downgrade(&canvas.preview),
        editor: text_editor.clone(),
        heading,
        appearance: appearance.root.clone(),
        target_picker: appearance.target_picker.clone(),
        remove: actions.remove,
        test: actions.test,
    });
    // Enter in a binding's field, and leaving it, save what is typed there.
    autosave::install_flush_controllers(
        &binding_ui.autosave,
        &window,
        &[panel.root.clone().upcast()],
    );
    let body = GtkBox::new(Orientation::Horizontal, 0);
    body.set_vexpand(true);
    body.add_css_class("configuration-grid");
    if let Some(sidebar) = feature_runtime.sidebar_root() {
        body.append(&sidebar);
    }
    body.append(&canvas.root);
    body.append(&panel.root);
    // The panels never pan or scroll as a whole: panning cut the side panels at the window
    // edges (L-sidebars). Without scrollbars this frame's minimum is the panels' minimum, so
    // the window cannot get smaller than the shrunk preview and the step panel.
    let content_scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vscrollbar_policy(gtk::PolicyType::Never)
        .hexpand(true)
        .vexpand(true)
        .child(&body)
        .build();
    content_scroll.add_css_class("content-scroll");
    editing.set_vexpand(true);
    editing.append(&content_scroll);
    profile_keys(&editing, &feature_runtime);
    // The banner lies over the editor, so it takes no room and is not switched off with it.
    let layered = gtk::Overlay::new();
    layered.set_child(Some(&editing));
    layered.add_overlay(&feature_runtime.configuration_banner());
    let root = GtkBox::new(Orientation::Vertical, 0);
    root.append(&layered);

    // All thirteen pictures are registered independently of the shared editor.
    // A session whose device is not there has nothing to send yet.
    artwork.refresh_with(false, send_initial);
    Body {
        root,
        editing,
        touch_status: canvas.preview.touch_status().clone(),
        preview: canvas.preview,
        feature_runtime,
        #[cfg(test)]
        content_scroll,
        _text_editor: text_editor,
        _panel: panel,
        #[cfg(test)]
        layer_picker: page_picker.picker,
        #[cfg(test)]
        binding_ui,
        #[cfg(test)]
        artwork_section: appearance.root,
        #[cfg(test)]
        target_picker: appearance.target_picker,
    }
}

/// Ctrl+Page Up and Ctrl+Page Down show the previous and the next profile while the keyboard is
/// anywhere in the body.
fn profile_keys(root: &GtkBox, feature_runtime: &feature_runtime::FeatureRuntime) {
    let actions = gtk::gio::SimpleActionGroup::new();
    let shortcuts = gtk::ShortcutController::new();
    for (name, forward, trigger) in [
        ("previous", false, "<Control>Page_Up|<Control>KP_Page_Up"),
        ("next", true, "<Control>Page_Down|<Control>KP_Page_Down"),
    ] {
        let action = gtk::gio::SimpleAction::new(name, None);
        let runtime = feature_runtime.clone();
        action.connect_activate(move |_, _| runtime.step_profile(forward));
        actions.add_action(&action);
        shortcuts.add_shortcut(gtk::Shortcut::new(
            gtk::ShortcutTrigger::parse_string(trigger),
            Some(gtk::NamedAction::new(&format!("profiles.{name}"))),
        ));
    }
    root.insert_action_group("profiles", Some(&actions));
    root.add_controller(shortcuts);
}

/// The toast about the stores' conflicts: rows removed, or rows kept from a newer version.
fn report_conflicts(layers: &RefCell<LayerStore>, toast: &ui::Toast) {
    let conflicts = layers.borrow().conflicts().to_vec();
    let kept = conflicts.iter().filter(|conflict| conflict.kept).count();
    let removed = conflicts.len() - kept;
    if removed > 0 {
        toast.show(
            &format!(
                "Configuration conflicts: {removed} button setting(s) were removed. Details are in {} in the configuration folder.",
                sdeck_plus::layers::CONFLICT_LOG
            ),
            true,
        );
    } else if kept > 0 {
        toast.show(
            &format!(
                "{kept} button setting(s) were written by a newer version and are kept unchanged. Details are in {} in the configuration folder.",
                sdeck_plus::layers::CONFLICT_LOG
            ),
            false,
        );
    }
}

/// The editor of the selected control: its pickers and fields, set up for the shown model.
fn binding_editor(
    layers: &Rc<RefCell<LayerStore>>,
    page_picker: &profiles::PagePicker,
    plugins: Option<&PluginSidebars>,
    toast: &ui::Toast,
) -> BindingUi {
    let (layer_picker, layer_model) = (&page_picker.picker, &page_picker.model);
    // Indexes follow `BindingUi::control_kind`.
    let control_model = gtk::StringList::new(&[
        "Button",
        "Encoder",
        "Touchpad",
        "Touch button",
        "Info window",
        "Background",
    ]);
    let control_picker = gtk::DropDown::new(Some(control_model.clone()), gtk::Expression::NONE);
    let control_number_model = gtk::StringList::new(&["1", "2", "3", "4", "5", "6", "7", "8"]);
    let control_number_picker =
        gtk::DropDown::new(Some(control_number_model.clone()), gtk::Expression::NONE);
    let event_model = gtk::StringList::new(&["Press"]);
    let event_picker = gtk::DropDown::new(Some(event_model.clone()), gtk::Expression::NONE);
    let action_model = gtk::StringList::new(&[
        "Go to profile or page",
        "Run command",
        "Open application",
        "Shortcut",
        "Send named event",
        "More actions",
        "Play sound",
        "None",
    ]);
    let action_picker = gtk::DropDown::new(Some(action_model.clone()), gtk::Expression::NONE);
    action_picker.set_selected(7);
    // The basic action fields are shared with the step form of a multi action.
    let action_form::CoreFields {
        layer_target_model,
        layer_target_picker,
        text_entry,
        application_entry,
        args_view,
        super_mod,
        shift_mod,
        ctrl_mod,
        alt_mod,
        layer_target_row,
        text_row,
        application_row,
        args_row,
        modifier_row,
    } = action_form::CoreFields::new(&layers.borrow().names());
    let binding_status = Label::new(Some("Select a physical control to inspect its binding."));
    binding_status.add_css_class("binding-status");
    binding_status.set_xalign(0.0);
    binding_status.set_ellipsize(gtk::pango::EllipsizeMode::End);
    binding_status.set_max_width_chars(32);
    binding_status.connect_label_notify(|label| label.set_tooltip_text(Some(&label.text())));

    let binding_ui = BindingUi::new(
        layer_picker.clone(),
        layer_model.clone(),
        control_picker,
        control_number_picker,
        control_number_model,
        event_picker,
        event_model,
        action_picker,
        layer_target_picker,
        layer_target_model,
        text_entry,
        application_entry,
        args_view,
        super_mod,
        shift_mod,
        ctrl_mod,
        alt_mod,
        binding_status,
        layer_target_row,
        text_row,
        application_row,
        args_row,
        modifier_row,
        toast.clone(),
    );
    // The step dialog of a multi action offers this store's pages and the session's plugins.
    binding_ui
        .feature_editor
        .set_step_context(layers, &binding_ui.plugins);
    // Everything below, summaries included, describes the model of these stores.
    // Before the editor, the presets and the picker are built from the plugins. A body
    // built without a window around it (tests) loads a temporary root itself.
    if let Some(plugins) = plugins {
        plugins.attach(&binding_ui.plugins);
    }
    binding_ui.set_model(layers.borrow().model());
    binding_ui.refresh_layer_targets(&layers.borrow().names());
    binding_ui.name_destinations(&layers.borrow().page_names());
    binding_ui.update_for_control(false);
    binding_ui.update_action_visibility();
    binding_ui.load_selected_binding(layers);
    binding_ui.refresh_summaries(layers);
    binding_ui
}

/// Cancels what runs on its own, and stops the information worker, when the application shuts
/// down.
fn stop_on_shutdown(window: &ApplicationWindow, feature_runtime: &feature_runtime::FeatureRuntime) {
    if let Some(app) = window.application() {
        let cleanup = feature_runtime.clone();
        app.connect_shutdown(move |_| {
            // Nothing is saved after the worker is gone; what was typed went before it.
            cleanup.ui().autosave.detach();
            cleanup.cancel_key_holds();
            cleanup.cancel_timer();
            cleanup.stop_info_worker();
        });
    }
}

/// The selection pickers reload the editor.
fn connect_selection(layers: &Rc<RefCell<LayerStore>>, binding_ui: &BindingUi) {
    {
        let layers = layers.clone();
        let ui = binding_ui.clone();
        ui.control_picker.clone().connect_selected_notify(move |_| {
            ui.reset_hold_mode();
            ui.update_for_control(true);
            ui.load_selected_binding(&layers);
        });
    }
    {
        let layers = layers.clone();
        let ui = binding_ui.clone();
        ui.control_number_picker
            .clone()
            .connect_selected_notify(move |_| {
                ui.reset_hold_mode();
                ui.load_selected_binding(&layers);
            });
    }
    {
        let layers = layers.clone();
        let ui = binding_ui.clone();
        ui.hold_toggle.clone().connect_toggled(move |_| {
            if !ui.hold_reset.get() {
                ui.load_selected_binding(&layers);
            }
        });
    }
    {
        let layers = layers.clone();
        let ui = binding_ui.clone();
        ui.event_picker
            .clone()
            .connect_selected_notify(move |_| ui.load_selected_binding(&layers));
    }
    // The picker shows the form of the chosen action, then reports the edit.
    binding_ui.connect_action_picker();
}
