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
    glib, prelude::*, Application, ApplicationWindow, Box as GtkBox, Button, Entry, Label,
    Orientation, Picture, TextView,
};
#[cfg(test)]
use gtk::{CheckButton, FileChooserAction, ResponseType};
#[cfg(test)]
use sdeck_plus::binding_editor::{control_has_event, events_for_control, existing_action};
#[cfg(test)]
use sdeck_plus::event_api::ConnectionState;
use sdeck_plus::event_api::{self, ArtworkCommand, MonitorEvent};
use std::thread;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::mpsc,
    time::Duration,
};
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
mod timer_artwork;
mod tray;
mod tray_preference;
mod tray_startup;
mod ui;
mod update_check;
mod update_install;
mod update_preference;
mod virtual_deck_ui;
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
use artwork_ui::{ArtworkUi, ChooserOwner};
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

/// One session's action worker: stopped and joined at shutdown.
struct LayerWorker {
    sender: mpsc::Sender<LayerCommand>,
    handle: thread::JoinHandle<()>,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

#[derive(Default)]
struct DeviceLifecycle {
    hid: Option<event_api::HidController>,
    polling: Option<glib::SourceId>,
    /// One per session, in the order the sessions were built.
    workers: Vec<LayerWorker>,
    /// One plugin worker per session; stopped together, then joined with a bounded wait.
    plugin_workers: Vec<plugin_runtime::PluginWorker>,
    focus: Option<sdeck_plus::app_focus::FocusObserver>,
}

impl DeviceLifecycle {
    fn shutdown(&mut self) {
        if let Some(mut focus) = self.focus.take() {
            focus.stop();
        }
        for worker in &self.workers {
            worker
                .stop
                .store(true, std::sync::atomic::Ordering::Release);
            if let Err(error) = worker.sender.send(LayerCommand::Shutdown) {
                eprintln!("Layer shutdown delivery failed: {error}");
            }
        }
        for worker in &self.plugin_workers {
            worker.request_stop();
        }
        if let Some(hid) = &self.hid {
            hid.request_stop();
        }
        if let Some(source) = self.polling.take() {
            source.remove();
        }
        // Blanks every device, then ends the hub and its routers.
        if let Some(mut hid) = self.hid.take() {
            hid.shutdown();
        }
        for worker in self.workers.drain(..) {
            if worker.handle.join().is_err() {
                eprintln!("Layer worker panicked during shutdown");
            }
        }
        for mut worker in self.plugin_workers.drain(..) {
            if !worker.shutdown() {
                eprintln!("A plugin request was still running at shutdown");
            }
        }
    }
}

fn install_device_cleanup(app: &Application, lifecycle: Rc<RefCell<DeviceLifecycle>>) {
    app.connect_shutdown(move |_| lifecycle.borrow_mut().shutdown());
}

/// The sessions whose pending edits must be saved, as they are built.
type Flushers = Rc<RefCell<Vec<feature_runtime::FeatureRuntime>>>;

/// Save every session's pending edit: before the window hides and before the app closes, so
/// what was typed last is not lost with the window.
fn flush_all(flushers: &Flushers) {
    let all: Vec<_> = flushers.borrow().clone();
    for session in all {
        session.flush_autosave();
    }
}

/// The application is quitting: leave every session's configuration on disk as it shows it.
fn close_all(flushers: &Flushers) {
    let all: Vec<_> = flushers.borrow().clone();
    for session in all {
        session.close_session();
    }
}

/// The virtual deck's way into the HID hub the window owns.
struct LifecycleHub(std::rc::Weak<RefCell<DeviceLifecycle>>);

impl virtual_deck_ui::DeckHub for LifecycleHub {
    fn attach(&self, deck: event_api::VirtualDeck) -> Result<(), String> {
        let closed = || "Could not attach the Virtual Deck: the device monitor is closed.";
        let lifecycle = self.0.upgrade().ok_or_else(closed)?;
        let lifecycle = lifecycle.try_borrow().map_err(|_| closed())?;
        lifecycle
            .hid
            .as_ref()
            .ok_or_else(closed)?
            .attach_virtual(deck);
        Ok(())
    }

    fn detach(&self) {
        // At quit the hub has already unplugged it.
        if let Some(lifecycle) = self.0.upgrade() {
            if let Ok(lifecycle) = lifecycle.try_borrow() {
                if let Some(hid) = &lifecycle.hid {
                    hid.detach_virtual();
                }
            }
        }
    }
}

fn configuration_window(app: &Application) -> Option<ApplicationWindow> {
    app.windows()
        .into_iter()
        .find(|window| window.widget_name() == "configuration")
        .and_then(|window| window.downcast::<ApplicationWindow>().ok())
}

fn build_ui(app: &Application) {
    build_ui_with_visibility(app, true);
}

fn keep_running_on_close(app: &Application) -> bool {
    app.action_state("keep-running")
        .and_then(|state| state.get::<bool>())
        .unwrap_or(false)
}

fn configure_window_close(window: &ApplicationWindow, app: &Application) {
    window.set_hide_on_close(keep_running_on_close(app));
    window.connect_close_request(glib::clone!(
        #[weak]
        app,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |window| {
            if keep_running_on_close(&app) {
                window.set_visible(false);
            } else {
                app.quit();
            }
            glib::Propagation::Stop
        }
    ));
}

/// What the window talks to; tests replace it so neither the real data
/// directories nor a real device are touched.
struct AppEnvironment {
    roots: std::io::Result<feature_runtime::SessionRoots>,
    /// Starts whatever feeds connection events and receives artwork.
    start_monitor: Box<dyn FnOnce(mpsc::Sender<MonitorEvent>) -> event_api::HidController>,
    update_preference: std::io::Result<std::path::PathBuf>,
    /// Follow the focused application in the compositor.
    observe_focus: bool,
    /// Ask Hyprland to float the window each time it is mapped.
    float_window: bool,
}

impl AppEnvironment {
    fn system() -> Self {
        Self {
            roots: feature_runtime::SessionRoots::system(),
            start_monitor: Box::new(event_api::start_hid_monitor),
            update_preference: update_preference::path(),
            observe_focus: true,
            float_window: true,
        }
    }
}

fn build_ui_with_visibility(app: &Application, visible: bool) {
    build_ui_in(app, visible, AppEnvironment::system);
}

/// [`build_ui_with_visibility`] over `environment`, built only when a new
/// window is needed. Returns the model session of a window that was built.
fn build_ui_in(
    app: &Application,
    visible: bool,
    environment: impl FnOnce() -> AppEnvironment,
) -> Option<Rc<feature_runtime::ModelSession>> {
    if let Some(window) = configuration_window(app) {
        app.activate_action("check-updates-on-open", None);
        if visible {
            window.present();
        }
        return None;
    }
    let AppEnvironment {
        roots,
        start_monitor,
        update_preference,
        observe_focus,
        float_window,
    } = environment();
    let window = ApplicationWindow::builder()
        .application(app)
        .name("configuration")
        .title(APP_NAME)
        .default_width(DEFAULT_WIDTH)
        .default_height(DEFAULT_HEIGHT)
        .build();
    // Connected before the close handler, which may stop the signal: closing the window, which
    // hides it or quits, first saves what was typed last.
    let flushers = Flushers::default();
    {
        let flushers = flushers.clone();
        window.connect_close_request(move |_| {
            flush_all(&flushers);
            glib::Propagation::Proceed
        });
    }
    // Then asks before closing loses what the disk has not taken.
    close_guard::install(app, &window, flushers.clone());
    configure_window_close(&window, app);
    if float_window {
        // Once per map: first show and every show again from the tray; never
        // on resize. The worker does the IPC, so the callback returns at once.
        window.connect_map(|_| {
            sdeck_plus::window_float::spawn(APP_ID, APP_NAME, (DEFAULT_WIDTH, DEFAULT_HEIGHT));
        });
    }
    // A configuration that cannot be opened fills the window; there is no editor behind it.
    let unavailable = |error: &feature_runtime::OpenError, folder: Option<&std::path::Path>| {
        let (title, detail) = open_failure_state(error);
        let banners = studio::banners::Banners::new();
        banners.set_content(&studio::startup_state::view(title, &detail, folder));
        install_style(&window);
        window.set_child(Some(&banners));
        window.present();
    };
    let roots = match roots {
        Ok(roots) => roots,
        Err(error) => {
            unavailable(&feature_runtime::OpenError::Layers(error), None);
            return None;
        }
    };
    // The model used last; a damaged preference falls back to the Stream Deck +
    // and is reported, never replaced.
    let (model, preference_error) = match device_preference::load_from(&roots.preference) {
        Ok(model) => (model, None),
        Err(error) => (
            sdeck_plus::device_model::DeviceModel::default_model(),
            Some(error),
        ),
    };
    // Validate before starting either worker: failure cannot leave an orphan.
    let opened = match feature_runtime::open_session(model, &roots) {
        Ok(opened) => opened,
        Err(error) => {
            unavailable(&error, Some(&roots.root_for(model)));
            return None;
        }
    };
    let (sender, receiver) = mpsc::channel();
    let hid = start_monitor(sender.clone());
    let lifecycle = Rc::new(RefCell::new(DeviceLifecycle {
        hid: Some(hid),
        ..DeviceLifecycle::default()
    }));
    // Before the hub and the workers stop: the last edit is queued while the layer worker still
    // takes it, and it writes it as it closes.
    {
        let flushers = flushers.clone();
        app.connect_shutdown(move |_| close_all(&flushers));
    }
    install_device_cleanup(app, lifecycle.clone());

    let toast = ui::Toast::new();
    let header = build_header(&window);
    // The header menu's virtual deck: off on every launch; its settings (the
    // port only) live in the config folder, beside device.json, and its
    // password only in the panel's memory, for this run.
    let virtual_deck = virtual_deck_ui::VirtualDeckPanel::new(
        virtual_deck_ui::Environment {
            config_dir: roots
                .preference
                .parent()
                .map(std::path::Path::to_path_buf)
                .ok_or_else(|| "The configuration folder is unknown.".to_string()),
            bind: virtual_deck_ui::LAN,
            hub: Rc::new(LifecycleHub(Rc::downgrade(&lifecycle))),
            open: virtual_deck_ui::browser_opener(),
        },
        header.virtual_badge.clone(),
        Some(toast.clone()),
    );
    header.configuration_menu.attach_virtual_deck(&virtual_deck);
    // After the hub's own cleanup (connected above): stop the server, join the glue.
    app.connect_shutdown(move |_| virtual_deck.shutdown());
    // Only the shown session's size counts, as it did with one session.
    let stack = gtk::Stack::builder()
        .hhomogeneous(false)
        .vhomogeneous(false)
        .vexpand(true)
        .css_classes(["session-stack"])
        .build();
    // Under the header, the window's banners over the shown session.
    let banners = studio::banners::Banners::new();
    banners.set_content(&stack);
    let shell = shell_box();
    shell.append(&header.root);
    shell.append(&banners);
    let viewport = shell_viewport(&shell);
    let plugins = feature_runtime::PluginSidebars::new(&roots);
    // A dismissed empty page guide stays dismissed in every session until the app closes.
    let guide_dismissed = Rc::new(Cell::new(false));
    let factory: feature_runtime::SessionFactory = Box::new({
        let window = window.downgrade();
        let lifecycle = Rc::downgrade(&lifecycle);
        let toast = toast.clone();
        let shell = shell.downgrade();
        let labels = (header.status.clone(), header.connection_detail.clone());
        let plugins = plugins.clone();
        let flushers = flushers.clone();
        let banners = banners.clone();
        move |model, opened, send_initial| {
            let ((window, lifecycle), shell) = window
                .upgrade()
                .zip(lifecycle.upgrade())
                .zip(shell.upgrade())
                .ok_or("the window is closing")?;
            build_session(
                &SessionHost {
                    window: &window,
                    lifecycle: &lifecycle,
                    toast: &toast,
                    shell: &shell,
                    banners: &banners,
                    labels: (&labels.0, &labels.1),
                    plugins: &plugins,
                    flushers: &flushers,
                    guide_dismissed: &guide_dismissed,
                },
                model,
                opened,
                send_initial,
            )
        }
    });
    let first = match factory(model, opened, true) {
        Ok(created) => created,
        Err(error) => {
            lifecycle.borrow_mut().shutdown();
            window.set_child(Some(&Label::new(Some(&format!(
                "Could not start action worker: {error}"
            )))));
            window.present();
            return None;
        }
    };
    let feature_runtime::Created {
        session: first,
        artwork_error,
    } = first;
    if let Some(panel) = header.update_panel.borrow_mut().take() {
        update_check::install(app, &header.configuration_menu, panel, update_preference);
    }
    let registry = feature_runtime::ModelSession::new(
        roots,
        feature_runtime::SharedHeader {
            status: header.status.clone(),
            detail: header.connection_detail.clone(),
            menu: header.configuration_menu.clone(),
            help: header.setup_help.clone(),
        },
        stack,
        window.upcast_ref(),
        toast.clone(),
        factory,
        &plugins,
        first,
    );
    if observe_focus {
        let focus_output = sender.clone();
        match sdeck_plus::app_focus::FocusObserver::start(move |result| {
            let _ = focus_output.send(MonitorEvent::ApplicationFocus(result));
        }) {
            Ok(observer) => lifecycle.borrow_mut().focus = Some(observer),
            Err(error) => registry.focus_changed(Err(error.to_string())),
        }
    }
    install_style(&window);
    window.set_child(Some(&toast.wrap(&viewport)));
    if visible {
        window.present();
    }
    // Told in the window, which is shown for them when it started in the tray.
    if let Some(error) = artwork_error {
        studio::banners::alert(&window, Tone::Error, &error);
    }
    if let Some(error) = preference_error {
        studio::banners::alert(&window, Tone::Warning, &format!("Could not read the last-used device model: {error}. Showing the Stream Deck + instead. The file was not changed; repair or remove device.json in the configuration folder."));
    }
    let polled = registry.clone();
    lifecycle.borrow_mut().polling = Some(glib::timeout_add_local(
        Duration::from_millis(40),
        move || {
            polled.pump(&receiver);
            glib::ControlFlow::Continue
        },
    ));
    Some(registry)
}

/// What building a session needs from the window it joins.
struct SessionHost<'a> {
    window: &'a ApplicationWindow,
    lifecycle: &'a Rc<RefCell<DeviceLifecycle>>,
    toast: &'a ui::Toast,
    /// What a key swap in progress makes insensitive.
    shell: &'a GtkBox,
    /// Where the window tells what needs no decision.
    banners: &'a studio::banners::Banners,
    /// The window's connection status and detail labels.
    labels: (&'a Label, &'a Label),
    /// What each session's plugin sidebar is wired to as it is built.
    plugins: &'a feature_runtime::PluginSidebars,
    /// Where each session registers what saves its pending edit.
    flushers: &'a Flushers,
    /// Whether the empty page guide was dismissed, shared by every session.
    guide_dismissed: &'a Rc<Cell<bool>>,
}

/// One model's session: its action worker, channel, stores and editor. Its
/// pictures and controls are addressed to the model, so they reach the right
/// devices whichever session the window shows.
fn build_session(
    host: &SessionHost,
    model: &'static sdeck_plus::device_model::DeviceModel,
    opened: feature_runtime::OpenedSession,
    send_initial: bool,
) -> Result<feature_runtime::Created, String> {
    let feature_runtime::OpenedSession {
        layers,
        artwork: opened_artwork,
        organization,
        obs,
    } = opened;
    let layers = Rc::new(RefCell::new(layers));
    let (events, receiver) = mpsc::channel();
    let (artwork_sender, device_sender) = host
        .lifecycle
        .borrow()
        .hid
        .as_ref()
        .map(|hid| hid.model_senders(model))
        .ok_or("the device monitor is closed")?;
    let (layer_sender, layer_receiver) = mpsc::channel::<LayerCommand>();
    let layer_stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let layer_root = layers.borrow().root().to_owned();
    let worker = {
        let (results, stop) = (events.clone(), layer_stop.clone());
        thread::Builder::new()
            .name("layer-worker".into())
            .spawn(move || {
                feature_runtime::run_worker_at(layer_receiver, results, stop, Some(layer_root));
            })
            .map_err(|error| error.to_string())?
    };
    host.lifecycle.borrow_mut().workers.push(LayerWorker {
        sender: layer_sender.clone(),
        handle: worker,
        stop: layer_stop,
    });

    let (store, artwork_error) = match opened_artwork {
        Ok(store) => (Some(store), None),
        Err(error) => (None, Some(format!("Could not open or migrate artwork: {error}. Artwork writes and layer removal are disabled. Check permissions and repair the artwork manifest/assets in the app data directory, then restart. Original files have not been replaced."))),
    };
    let artwork = ArtworkUi {
        store: Rc::new(RefCell::new(store)),
        layers: layers.clone(),
        pictures: Rc::new(RefCell::new(Vec::new())),
        output: artwork_sender,
        last_layer: Rc::new(RefCell::new(None)),
        chooser_owners: Rc::new(RefCell::new(std::collections::BTreeMap::new())),
        selected_target: Rc::new(Cell::new(ArtworkTarget::Keypad(1))),
        text_editor: Rc::new(RefCell::new(std::rc::Weak::new())),
        info: Rc::default(),
    };
    let body = studio::build_body(
        host.window.clone(),
        layers,
        artwork.clone(),
        layer_sender,
        BodyHost {
            toast: host.toast.clone(),
            shell: host.shell,
            banners: host.banners,
            plugins: Some(host.plugins),
            guide_dismissed: host.guide_dismissed,
        },
        send_initial,
    );
    // Editing is switched off on the body's editor alone: the header stays usable, and the
    // banner over the editor can be read.
    body.feature_runtime
        .attach_configuration_root(body.editing.upcast_ref());
    match body.feature_runtime.start_plugins(&events) {
        Ok(Some(worker)) => host.lifecycle.borrow_mut().plugin_workers.push(worker),
        Ok(None) => {}
        Err(error) => eprintln!("Could not start the plugin worker: {error}"),
    }
    match body.feature_runtime.start_plugin_values(&events) {
        Ok(Some(worker)) => host.lifecycle.borrow_mut().plugin_workers.push(worker),
        Ok(None) => {}
        Err(error) => eprintln!("Could not start the plugin value worker: {error}"),
    }
    body.feature_runtime
        .configure(organization, obs, device_sender, events);
    let surface = EventSurface::new(host.labels, host.toast, &body, &artwork);
    host.flushers
        .borrow_mut()
        .push(body.feature_runtime.clone());
    Ok(feature_runtime::Created {
        session: feature_runtime::Session::new(model, body, surface, receiver),
        artwork_error,
    })
}

// One window around a single model's editor, as the tests build it: no HID,
// action workers, disk reads or presentation.
#[cfg(test)]
struct MonitorWidgets {
    root: clamp::Clamp,
    /// The frame of the three panels (see `Body::content_scroll`); it never scrolls.
    scroller: gtk::ScrolledWindow,
    toast: ui::Toast,
    status: Label,
    connection_detail: Label,
    #[cfg(test)]
    layer_picker: gtk::DropDown,
    #[cfg(test)]
    binding_ui: BindingUi,
    #[cfg(test)]
    help_menu: gtk::MenuButton,
    #[cfg(test)]
    artwork_section: GtkBox,
    #[cfg(test)]
    target_picker: gtk::DropDown,
    preview: Rc<preview::PreviewView>,
    touch_status: Label,
    // What the first model's preview showed, for tests of the Stream Deck +
    // preview; the live widgets are always `preview`'s.
    #[cfg(test)]
    key_labels: Vec<Label>,
    #[cfg(test)]
    encoder_labels: Vec<Label>,
    #[cfg(test)]
    key_widgets: Vec<gtk::Widget>,
    #[cfg(test)]
    encoder_widgets: Vec<gtk::Widget>,
    #[cfg(test)]
    zone_widgets: Vec<gtk::Widget>,
    feature_runtime: feature_runtime::FeatureRuntime,
    // Keep the weakly referenced editor callbacks alive with the monitor widgets.
    _text_editor: Rc<button_text_editor::ButtonTextEditor>,
    _panel: Rc<studio::Panel>,
    _configuration_menu: configuration_menu::ConfigurationMenu,
}

/// The panels meet the window edges. Individual tools provide their own padding.
fn shell_box() -> GtkBox {
    let root = GtkBox::new(Orientation::Vertical, 0);
    root.add_css_class("app-shell");
    ui::track_motion(&root);
    root
}

/// The window's fixed frame: the header, the sidebar, the canvas and the step panel never
/// scroll as a whole; each scrolls inside itself (see `studio::build_body`). It fills the window up to
/// SHELL_MAX_WIDTH.
fn shell_viewport(shell: &GtkBox) -> clamp::Clamp {
    clamp::Clamp::new(shell, SHELL_MAX_WIDTH)
}

/// One model's complete editor: everything below the header.
struct Body {
    root: GtkBox,
    /// The editor inside `root`: everything but the banner that says why it does not respond.
    editing: GtkBox,
    preview: Rc<preview::PreviewView>,
    touch_status: Label,
    feature_runtime: feature_runtime::FeatureRuntime,
    /// The frame of the panels. It never scrolls: the window cannot get smaller than
    /// the panels, and each panel scrolls inside itself.
    #[cfg(test)]
    content_scroll: gtk::ScrolledWindow,
    // Keep the weakly referenced editor callbacks alive with the body.
    _text_editor: Rc<button_text_editor::ButtonTextEditor>,
    _panel: Rc<studio::Panel>,
    #[cfg(test)]
    layer_picker: gtk::DropDown,
    #[cfg(test)]
    binding_ui: BindingUi,
    #[cfg(test)]
    #[cfg(test)]
    artwork_section: GtkBox,
    #[cfg(test)]
    target_picker: gtk::DropDown,
}

#[cfg(test)]
fn build_widgets(
    window: ApplicationWindow,
    layers: Rc<RefCell<LayerStore>>,
    artwork: ArtworkUi,
    layer_sender: mpsc::Sender<LayerCommand>,
) -> MonitorWidgets {
    let toast = ui::Toast::new();
    let header = build_header(&window);
    header.setup_help.follow(layers.borrow().model());
    let shell = shell_box();
    let banners = studio::banners::Banners::new();
    let body = studio::build_body(
        window,
        layers,
        artwork,
        layer_sender,
        BodyHost {
            toast: toast.clone(),
            shell: &shell,
            banners: &banners,
            plugins: None,
            guide_dismissed: &Rc::default(),
        },
        true,
    );
    header.configuration_menu.bind(body.feature_runtime.clone());
    banners.set_content(&body.root);
    shell.append(&header.root);
    shell.append(&banners);
    let viewport = shell_viewport(&shell);
    body.feature_runtime
        .attach_configuration_root(viewport.upcast_ref());
    let Body {
        content_scroll,
        preview,
        touch_status,
        feature_runtime,
        _text_editor,
        _panel,
        #[cfg(test)]
        layer_picker,
        #[cfg(test)]
        binding_ui,
        #[cfg(test)]
        artwork_section,
        #[cfg(test)]
        target_picker,
        ..
    } = body;
    MonitorWidgets {
        root: viewport,
        scroller: content_scroll,
        toast,
        status: header.status,
        connection_detail: header.connection_detail,
        #[cfg(test)]
        layer_picker,
        #[cfg(test)]
        binding_ui,
        #[cfg(test)]
        help_menu: header.help_menu,
        #[cfg(test)]
        artwork_section,
        #[cfg(test)]
        target_picker,
        touch_status,
        #[cfg(test)]
        key_labels: preview.key_labels(),
        #[cfg(test)]
        encoder_labels: preview.dial_labels(),
        #[cfg(test)]
        key_widgets: preview.key_widgets(),
        #[cfg(test)]
        encoder_widgets: preview.dial_widgets(),
        #[cfg(test)]
        zone_widgets: preview.zone_widgets(),
        preview,
        feature_runtime,
        _text_editor,
        _panel,
        _configuration_menu: header.configuration_menu,
    }
}

/// The shared window parts a body is built into.
struct BodyHost<'a> {
    toast: ui::Toast,
    shell: &'a GtkBox,
    /// Where the window tells what needs no decision.
    banners: &'a studio::banners::Banners,
    /// Whether the empty page guide was dismissed, shared by every session.
    guide_dismissed: &'a Rc<Cell<bool>>,
    /// What the plugin sidebar is wired to before anything is built from it; a body built
    /// without a window around it (tests) has none and loads no plugins.
    plugins: Option<&'a feature_runtime::PluginSidebars>,
}

/// Adds the app's style to the window's display, once: it belongs to the display, and every
/// further copy would make every later change of style slower.
fn install_style(window: &ApplicationWindow) {
    thread_local! {
        static INSTALLED: Cell<bool> = const { Cell::new(false) };
    }
    if INSTALLED.replace(true) {
        return;
    }
    let provider = gtk::CssProvider::new();
    provider.connect_parsing_error(|_, section, error| {
        eprintln!("GTK CSS parse error at {section:?}: {error}");
    });
    provider.load_from_data(include_str!("ui.css"));
    let display = gtk::prelude::WidgetExt::display(window);
    gtk::style_context_add_provider_for_display(
        &display,
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
    install_light_overrides(&display);
}

/// Overrides the dark palette whenever the host GTK theme is not dark.
fn install_light_overrides(display: &gtk::gdk::Display) {
    let provider = gtk::CssProvider::new();
    provider.connect_parsing_error(|_, section, error| {
        eprintln!("GTK CSS parse error at {section:?}: {error}");
    });
    provider.load_from_data(include_str!("ui-light.css"));
    let settings = gtk::Settings::for_display(display);
    let display = display.clone();
    let sync = Rc::new(move |settings: &gtk::Settings| {
        let dark = settings.is_gtk_application_prefer_dark_theme()
            || settings
                .gtk_theme_name()
                .is_some_and(|name| name.to_lowercase().contains("dark"));
        gtk::style_context_remove_provider_for_display(&display, &provider);
        if !dark {
            gtk::style_context_add_provider_for_display(
                &display,
                &provider,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
            );
        }
    });
    sync(&settings);
    for property in ["gtk-theme-name", "gtk-application-prefer-dark-theme"] {
        let sync = sync.clone();
        settings.connect_notify_local(Some(property), move |settings, _| sync(settings));
    }
}

#[cfg(test)]
mod tests;
