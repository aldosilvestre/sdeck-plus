use sdeck_plus::{
    binding_editor::{
        action_from_fields, format_application_args, ActionKind, ControlKind, EventKind,
    },
    binding_icons::BindingIcon,
    layers::{Action, LayerStore, Trigger},
    local_artwork::ArtworkTarget,
    organization::PageNames,
};
#[cfg(test)]
use sdeck_plus::{
    layers::SectionSpan, local_artwork::ArtworkStore, preview_layout::ControlRef, protocol,
};

use gtk::{
    glib, prelude::*, Application, Box as GtkBox, Button, Entry, Label, Orientation, Picture,
    TextView,
};
#[cfg(test)]
use gtk::{ApplicationWindow, CheckButton, FileChooserAction, ResponseType};
#[cfg(test)]
use sdeck_plus::binding_editor::{control_has_event, events_for_control, existing_action};
use sdeck_plus::event_api::ArtworkCommand;
#[cfg(test)]
use sdeck_plus::event_api::ConnectionState;
#[cfg(test)]
use sdeck_plus::event_api::{self, MonitorEvent};
#[cfg(test)]
use std::thread;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
#[cfg(test)]
use std::{sync::mpsc, time::Duration};
use ui::overlay::Tone;

mod action_catalog;
mod action_form;
mod app_icon;
mod artwork_ui;
mod autosave;
mod autostart;
mod binding_ui;
mod button_swap;
mod button_text_editor;
mod close_guard;
mod configuration_menu;
mod device_preference;
mod dial_presets;
mod event_surface;
mod feature_editor;
mod feature_runtime;
mod form_widgets;
mod layer_commands;
mod multi_editor;
mod plugin_add_ui;
mod plugin_runtime;
mod plugin_ui;
mod shortcut_reference;
mod studio;
mod style;
mod timer_artwork;
mod tray;
mod tray_preference;
mod tray_startup;
mod ui;
mod update_check;
mod update_install;
mod update_preference;
mod virtual_deck_ui;
mod window;
// Layout containers live beside ui.rs but are mounted here, because the
// ui_showcase example includes ui.rs by path.
#[path = "ui/binding_icon.rs"]
mod binding_icon;
#[path = "ui/clamp.rs"]
mod clamp;
#[path = "ui/preview.rs"]
mod preview;
#[path = "ui/scaled_bin.rs"]
mod scaled_bin;
#[path = "ui/stable_width.rs"]
mod stable_width;

#[cfg(test)]
use artwork_ui::{
    assign_chooser_artwork, desired_artwork_commands, remove_layer_with_artwork, set_picture_path,
    touch_strip_commands,
};
use artwork_ui::{target_action, ArtworkUi, ChooserOwner};
use binding_ui::{BindingUi, EditorChange};
use event_surface::EventSurface;
#[cfg(test)]
use event_surface::{
    dial_totals, flash, flash_zones, set_active, set_pressed, start_event_updates,
};
use form_widgets::{
    add_plugin_row, artwork_picture, binding_tool, bound_layer_picker, bound_page_picker, card,
    control_heading, control_name, descendant_label, dropdown_value, event_from_label, event_label,
    form_heading, labeled, modifier_toggle, replace_choices, replace_string_list, select_string,
    select_string_or_first, set_choices, set_selected_control,
};
#[cfg(test)]
use layer_commands::{
    bind_selected_layer, execute_layer_action, matching_action, parse_action, parse_trigger,
    remove_selected_layer, run_layer_action,
};
use layer_commands::{
    binding_identity, checked_layer_store, execute_layer_action_for, execute_layer_step_for,
    layer_index, matching_binding, open_failure_state, select_layer, LayerCommand,
};
#[cfg(test)]
use studio::artwork_controls::show_artwork_error;
use studio::artwork_controls::{
    add_artwork_controls, appearance_label, appearance_targets, choose_artwork_image,
    clear_artwork_image, connect_artwork_selection, refresh_appearance_targets, register_picture,
    remove_keypad_background, PreviewWiring,
};
use studio::header::{
    build_header, info_tooltip, new_profile_tooltip, show_connected_devices, show_connection_state,
    SetupHelp,
};
use style::install_style;
use window::{
    build_ui, build_ui_with_visibility, configuration_window, keep_running_on_close, Body,
    BodyHost, Flushers,
};
#[cfg(test)]
use window::{
    build_ui_in, build_widgets, configure_window_close, install_device_cleanup, AppEnvironment,
    DeviceLifecycle, LayerWorker, MonitorWidgets,
};

const APP_ID: &str = "dev.streamdeck.EventMonitor";
const APP_NAME: &str = "sdeck-plus";
/// The window's default size. The width is the 1120px it had before the panels beside the
/// preview got their fixed widths, plus 30px of room for them.
const DEFAULT_WIDTH: i32 = 1150;
const DEFAULT_HEIGHT: i32 = 884;
/// Scale the preview uniformly without stretching it across wide displays.
const PREVIEW_MAX_SCALE: f64 = 1.35;
/// In small windows the preview shrinks, down to this scale, so the step panel beside it keeps
/// its narrowest width.
const PREVIEW_MIN_SCALE: f64 = 0.6;
/// Action icon drawn on a preview knob face.
const DIAL_ICON_SIZE: i32 = sdeck_plus::preview_layout::DIAL_ICON_PX;
/// Widest configuration shell before it centers.
const SHELL_MAX_WIDTH: i32 = 1272;

fn main() -> glib::ExitCode {
    let app = Application::builder().application_id(APP_ID).build();
    app.add_main_option(
        "background",
        glib::Char::from(b'b'),
        glib::OptionFlags::NONE,
        glib::OptionArg::None,
        "Start hidden; wait up to 10 seconds for the tray, otherwise open configuration",
        None,
    );
    let background = Rc::new(Cell::new(false));
    let option = background.clone();
    app.connect_handle_local_options(move |_, options| {
        option.set(options.contains("background"));
        -1
    });
    let tray_error = Rc::new(RefCell::new(None));
    let startup_error = tray_error.clone();
    app.connect_startup(move |app| {
        if let Err(error) = app_icon::register().and_then(|()| tray::install(app)) {
            eprintln!("Could not start system tray: {error}");
            *startup_error.borrow_mut() = Some(error.to_string());
        }
    });
    let first_activation = Cell::new(true);
    app.connect_activate(move |app| {
        // Only the first activation honors the flag and the saved preference;
        // launching again while running opens the window.
        let hidden = background.replace(false) | tray_preference::start_in_tray();
        let hidden = first_activation.replace(false) && hidden;
        let visible = !hidden || tray_error.borrow().is_some();
        build_ui_with_visibility(app, visible);
        if let Some(error) = tray_error.borrow_mut().take() {
            if let Some(window) = configuration_window(app) {
                studio::banners::alert(&window, Tone::Warning, &format!("System tray unavailable: {error}. Enable a StatusNotifier tray in your desktop and restart. Closing this window will exit the application."));
            }
        }
    });
    let restart = Rc::new(Cell::new(false));
    let requested = restart.clone();
    let action = gtk::gio::SimpleAction::new("restart-after-update", None);
    action.set_enabled(false);
    action.connect_activate(glib::clone!(
        #[weak]
        app,
        move |_, _| {
            requested.set(true);
            close_guard::quit(&app);
        }
    ));
    app.add_action(&action);
    // A quit the user called off must not leave the next one restarting.
    let called_off = gtk::gio::SimpleAction::new(close_guard::CANCELLED_ACTION, None);
    let requested = restart.clone();
    called_off.connect_activate(move |_, _| requested.set(false));
    app.add_action(&called_off);
    let executable = std::env::current_exe();
    update_install::after_run(
        &restart,
        move || {
            let result = app.run();
            // Shutdown handlers have joined HID and update workers. Drop the application
            // before launching, so the replacement cannot attach to this bus owner.
            drop(app);
            result
        },
        || {
            let result = executable.and_then(|path| update_install::spawn_replacement(&path));
            if let Err(error) = result {
                eprintln!("Could not restart sdeck-plus: {error}");
            }
        },
    )
}

#[cfg(test)]
mod tests;
