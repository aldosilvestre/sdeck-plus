use sdeck_plus::{
    binding_editor::{
        action_from_fields, control_has_event, events_for_control, existing_action,
        format_application_args, trigger_from_selection_for, ActionKind, ControlKind, EventKind,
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

impl BindingUi {
    /// Keys, dials, a tap or hold on one touch section and the information
    /// window can show information; a touch button has no display.
    fn info_supported(&self) -> bool {
        match self.control_kind() {
            ControlKind::Button => !self.hold_toggle.is_active(),
            ControlKind::Encoder | ControlKind::Window => true,
            ControlKind::TouchButton | ControlKind::Background => false,
            ControlKind::Touch => {
                matches!(
                    self.event_kind(),
                    EventKind::TouchTap | EventKind::TouchPress
                ) && self.control_number().is_some_and(|number| number > 0)
            }
        }
    }

    fn update_info_visibility(&self) {
        let supported = self.info_supported();
        self.info_toggle.set_visible(supported);
        let on = supported && self.info_toggle.is_active();
        self.info_row.set_visible(on);
        let kind = self.info_kind.selected();
        self.info_source_row.set_visible(on && kind == 0);
        self.info_location_row.set_visible(
            on && kind == 0
                && sdeck_plus::info::InfoSource::ALL.get(self.info_source.selected() as usize)
                    == Some(&sdeck_plus::info::InfoSource::Weather),
        );
        self.info_plugin_editor.set_visible(on && kind == 1);
        self.info_obs.row().set_visible(on && matches!(kind, 2 | 3));
    }

    fn info_from_widgets(&self) -> Result<Option<sdeck_plus::layers::DisplayBinding>, String> {
        if !self.info_supported() || !self.info_toggle.is_active() {
            return Ok(None);
        }
        match self.info_kind.selected() {
            0 => {
                let index = usize::try_from(self.info_source.selected())
                    .map_err(|_| "Select information to show.")?;
                let source = sdeck_plus::info::InfoSource::ALL
                    .get(index)
                    .copied()
                    .ok_or("Select information to show.")?;
                Ok(Some(sdeck_plus::layers::DisplayBinding::Source(source)))
            }
            1 => {
                // Read to be saved: what it shows is the control's from now on.
                self.info_plugin_editor.claim();
                self.info_plugin_editor
                    .display()
                    .map(|display| match display {
                        sdeck_plus::plugins::PluginDisplay::Action(binding) => {
                            sdeck_plus::layers::DisplayBinding::Plugin(binding)
                        }
                        sdeck_plus::plugins::PluginDisplay::Value(binding) => {
                            sdeck_plus::layers::DisplayBinding::PluginValue(binding)
                        }
                    })
                    .map(Some)
            }
            kind @ (2 | 3) => {
                let input = self.info_obs.chosen();
                if input.is_empty() {
                    return Err("Choose an OBS audio source.".into());
                }
                sdeck_plus::obs::ObsAction::ToggleMute(input.clone())
                    .validate()
                    .map_err(|error| error.to_string())?;
                Ok(Some(if kind == 2 {
                    sdeck_plus::layers::DisplayBinding::ObsMeter { input }
                } else {
                    sdeck_plus::layers::DisplayBinding::ObsVolume { input }
                }))
            }
            _ => Err("Select a valid information type.".into()),
        }
    }

    fn populate_info(&self, value: Option<sdeck_plus::layers::DisplayBinding>, location: &str) {
        let _quiet = self.autosave.quiet();
        let selected = value.is_some();
        match value {
            Some(sdeck_plus::layers::DisplayBinding::Source(source)) => {
                self.info_kind.set_selected(0);
                let index = sdeck_plus::info::InfoSource::ALL
                    .iter()
                    .position(|candidate| *candidate == source)
                    .and_then(|index| u32::try_from(index).ok())
                    .unwrap_or(0);
                self.info_source.set_selected(index);
                self.info_plugin_editor.reset();
                self.info_obs.choose("");
            }
            Some(sdeck_plus::layers::DisplayBinding::Plugin(binding)) => {
                self.info_kind.set_selected(1);
                self.info_plugin_editor.populate(&binding);
                self.info_obs.choose("");
            }
            Some(sdeck_plus::layers::DisplayBinding::PluginValue(binding)) => {
                self.info_kind.set_selected(1);
                self.info_plugin_editor
                    .populate_display(&sdeck_plus::plugins::PluginDisplay::Value(binding));
                self.info_obs.choose("");
            }
            Some(sdeck_plus::layers::DisplayBinding::ObsMeter { input }) => {
                self.info_kind.set_selected(2);
                self.info_plugin_editor.reset();
                self.info_obs.choose(&input);
            }
            Some(sdeck_plus::layers::DisplayBinding::ObsVolume { input }) => {
                self.info_kind.set_selected(3);
                self.info_plugin_editor.reset();
                self.info_obs.choose(&input);
            }
            None => {
                self.info_kind.set_selected(0);
                self.info_source.set_selected(0);
                self.info_plugin_editor.reset();
                self.info_obs.choose("");
            }
        }
        self.info_location.set_text(location);
        self.info_toggle.set_active(selected);
        self.update_info_visibility();
    }

    fn reset_hold_mode(&self) {
        self.hold_reset.set(true);
        self.hold_toggle.set_active(false);
        self.hold_reset.set(false);
    }

    fn update_for_control(&self, reset_event: bool) {
        let _batch = self.batch();
        let _quiet = self.autosave.quiet();
        self.hold_toggle
            .set_visible(self.control_kind() == ControlKind::Button);
        // The window's option names it; every other control keeps its wording.
        if let Some(label) = descendant_label(self.info_toggle.upcast_ref()) {
            label.set_text(if self.control_kind() == ControlKind::Window {
                "Show live information on the window"
            } else {
                "Show live information on the key"
            });
        }
        let previous_event = dropdown_value(&self.event_model, self.event_picker.selected());
        let control = self.control_kind();
        let numbers: Vec<String> = match control {
            ControlKind::Button => self
                .model
                .get()
                .key_numbers()
                .map(|n| n.to_string())
                .collect(),
            ControlKind::Encoder => self
                .model
                .get()
                .dial_numbers()
                .map(|n| n.to_string())
                .collect(),
            // "Any" is the whole strip; the numbers are its sections.
            ControlKind::Touch => std::iter::once("Any".to_owned())
                .chain(self.model.get().zone_numbers().map(|n| n.to_string()))
                .collect(),
            ControlKind::TouchButton => self
                .model
                .get()
                .touch_button_numbers()
                .map(|n| n.to_string())
                .collect(),
            ControlKind::Window | ControlKind::Background => vec!["1".to_owned()],
        };
        replace_choices(
            &self.control_number_picker,
            &self.control_number_model,
            &numbers,
        );
        let events: Vec<String> = events_for_control(control)
            .into_iter()
            .map(event_label)
            .map(str::to_owned)
            .collect();
        replace_choices(&self.event_picker, &self.event_model, &events);
        if reset_event {
            self.event_picker.set_selected(0);
        } else if let Some(previous) = previous_event {
            select_string_or_first(&self.event_model, &self.event_picker, &previous);
        } else {
            self.event_picker.set_selected(0);
        }
    }

    fn select_control(
        &self,
        control: ControlKind,
        number: Option<u8>,
        reset_event: bool,
    ) -> Result<(), String> {
        // The catalog reselects its target before applying an action. Rebuilding
        // the number model for the same key emits selection notifications that
        // reset hold mode, incorrectly replacing the short action instead.
        if control == ControlKind::Button
            && self.control_kind() == control
            && self.control_number() == number
        {
            return Ok(());
        }
        let number = match control {
            ControlKind::Button => {
                let number = number.ok_or_else(|| "Select a key number.".to_string())?;
                if !self.model.get().is_valid_key(number) {
                    return Err(format!(
                        "key number must be 1 through {}",
                        self.model.get().keys()
                    ));
                }
                number
            }
            ControlKind::Encoder => {
                let model = self.model.get();
                if model.dials == 0 {
                    return Err(format!("the {} has no dials", model.name));
                }
                let number = number.ok_or_else(|| "Select a dial number.".to_string())?;
                if !self.model.get().is_valid_dial(number) {
                    return Err(format!(
                        "dial number must be 1 through {}",
                        self.model.get().dials
                    ));
                }
                number
            }
            ControlKind::Touch => {
                let model = self.model.get();
                if !model.has_touch() {
                    return Err(format!("the {} has no touch strip", model.name));
                }
                let number = number.unwrap_or(0);
                if number > self.model.get().zones() {
                    return Err(format!(
                        "touch section must be 0 (whole strip) through {}",
                        self.model.get().zones()
                    ));
                }
                number
            }
            ControlKind::TouchButton => {
                let model = self.model.get();
                if model.touch_buttons == 0 {
                    return Err(format!("the {} has no touch buttons", model.name));
                }
                let number = number.ok_or_else(|| "Select a touch button number.".to_string())?;
                if !model.is_valid_touch_button(number) {
                    return Err(format!(
                        "touch button number must be 1 through {}",
                        model.touch_buttons
                    ));
                }
                number
            }
            ControlKind::Window => {
                let model = self.model.get();
                if !model.has_info_window() {
                    return Err(format!("the {} has no information window", model.name));
                }
                let number = number.unwrap_or(1);
                if number != 1 {
                    return Err(format!("the {} has one information window", model.name));
                }
                number
            }
            ControlKind::Background => {
                let model = self.model.get();
                if !model.has_keypad_background() {
                    return Err(format!("the {} has no keypad background", model.name));
                }
                let number = number.unwrap_or(1);
                if number != 1 {
                    return Err(format!("the {} has one keypad background", model.name));
                }
                number
            }
        };
        self.apply_control(control, number, reset_event);
        Ok(())
    }

    /// Put the editor on a control that exists, rebuilding the number list.
    fn apply_control(&self, control: ControlKind, number: u8, reset_event: bool) {
        let _batch = self.batch();
        self.control_picker.set_selected(match control {
            ControlKind::Button => 0,
            ControlKind::Encoder => 1,
            ControlKind::Touch => 2,
            ControlKind::TouchButton => 3,
            ControlKind::Window => 4,
            ControlKind::Background => 5,
        });
        self.update_for_control(reset_event);
        self.control_number_picker
            .set_selected(u32::from(match control {
                ControlKind::Button
                | ControlKind::Encoder
                | ControlKind::TouchButton
                | ControlKind::Window
                | ControlKind::Background => number - 1,
                ControlKind::Touch => number,
            }));
        // The event kept from the control before may be one this one does not have.
        if !control_has_event(control, number, self.event_kind()) {
            self.event_picker.set_selected(0);
        }
    }

    fn update_selection_summary(&self) {
        let selected = self.action_picker.selected();
        let summary = match self.control_kind() {
            ControlKind::Background => "Keypad artwork".to_owned(),
            ControlKind::Window => "Picture and live information".to_owned(),
            _ => {
                let event =
                    if self.hold_toggle.is_active() && self.control_kind() == ControlKind::Button {
                        "Hold"
                    } else {
                        event_label(self.event_kind())
                    };
                let action = if selected == 5 {
                    self.feature_editor
                        .selected_label()
                        .unwrap_or("More actions")
                        .into()
                } else {
                    self.action_picker
                        .selected_item()
                        .and_downcast::<gtk::StringObject>()
                        .map(|value| value.string())
                        .unwrap_or_default()
                };
                format!("{event} · {action}")
            }
        };
        self.selection_summary.set_text(&summary);
    }

    fn update_action_visibility(&self) {
        let _batch = self.batch();
        // Showing the form for the chosen action sets fields: not an edit by itself.
        let _quiet = self.autosave.quiet();
        let kind = self.action_kind();
        self.update_selection_summary();
        self.return_toggle.set_visible(kind != ActionKind::None);
        self.return_row
            .set_visible(kind != ActionKind::None && self.return_toggle.is_active());
        self.feature_editor
            .show_direct_sound(self.action_picker.selected() == 6);
        action_form::show_guidance(&self.action_guidance, kind);
        // "Do nothing" needs no explaining on a key, the information window
        // or the keypad background, whose selectors are hidden.
        let idle_key = kind == ActionKind::None
            && matches!(
                self.control_kind(),
                ControlKind::Button | ControlKind::Window | ControlKind::Background
            );
        self.action_guidance
            .set_visible(!matches!(kind, ActionKind::Extended | ActionKind::Plugin) && !idle_key);
        self.feature_editor
            .root
            .set_visible(matches!(kind, ActionKind::Extended));
        self.plugin_editor
            .set_visible(matches!(kind, ActionKind::Plugin));
        self.sync_plugin_control();
        self.core_fields().show(kind);
        self.tell(EditorChange::Shown);
    }

    /// The basic action fields, as shared with the step form of a multi action.
    fn core_fields(&self) -> action_form::CoreFields {
        action_form::CoreFields {
            layer_target_model: self.layer_target_model.clone(),
            layer_target_picker: self.layer_target_picker.clone(),
            text_entry: self.text_entry.clone(),
            application_entry: self.application_entry.clone(),
            args_view: self.args_view.clone(),
            super_mod: self.super_mod.clone(),
            shift_mod: self.shift_mod.clone(),
            ctrl_mod: self.ctrl_mod.clone(),
            alt_mod: self.alt_mod.clone(),
            layer_target_row: self.layer_target_row.clone(),
            text_row: self.text_row.clone(),
            application_row: self.application_row.clone(),
            args_row: self.args_row.clone(),
            modifier_row: self.modifier_row.clone(),
        }
    }

    /// The destination pickers show what `pages` calls each layer key they hold.
    fn name_destinations(&self, pages: &PageNames) {
        let _quiet = self.autosave.quiet();
        bound_page_picker(&self.layer_target_picker, pages);
        bound_page_picker(&self.return_target, pages);
    }

    fn refresh_layer_targets(&self, names: &[String]) {
        // Refilling the page lists moves the pickers: that is not an edit.
        let _quiet = self.autosave.quiet();
        replace_string_list(&self.layer_target_model, names);
        self.layer_target_picker.set_selected(0);
        replace_string_list(&self.return_model, names);
        self.return_target.set_selected(0);
    }

    /// Adds the "Plugin action" row once a plugin exists or a plugin binding is shown, so
    /// an installation without plugins offers no empty choice.
    fn ensure_plugin_row(&self) {
        add_plugin_row(&self.action_picker);
    }

    /// Tells the plugin editor and sidebar which control (and event) is being edited.
    fn sync_plugin_control(&self) {
        self.plugins.set_control(Some(plugin_ui::plugin_control(
            self.control_kind(),
            self.event_kind(),
        )));
    }

    fn load_selected_binding(&self, layers: &RefCell<LayerStore>) {
        let _batch = self.batch();
        self.fill_from_selection(layers);
        self.tell(EditorChange::Shown);
    }

    fn fill_from_selection(&self, layers: &RefCell<LayerStore>) {
        // A section has no gesture of the whole strip: the form of one would edit what the
        // section does not own, unseen under Tap and Hold. Choosing Tap loads it again.
        if self.control_kind() == ControlKind::Touch
            && self.control_number().is_some_and(|number| {
                !control_has_event(ControlKind::Touch, number, self.event_kind())
            })
        {
            self.event_picker.set_selected(0);
        }
        // What was typed for the control the form shows now is saved to it before the form
        // shows another; a draft that cannot be saved is dropped, and the status says so.
        self.autosave.leave();
        self.autosave.filled(self.selection());
        // Loading fills the form: nothing in it is an edit, so nothing here saves.
        let _quiet = self.autosave.quiet();
        self.sync_plugin_control();
        self.feature_editor
            .set_touchscreen(self.control_kind() == ControlKind::Touch);
        // A key press or a key hold: the only events a multi action runs from.
        self.feature_editor
            .set_key_trigger(self.control_kind() == ControlKind::Button);
        self.clear_action_fields();
        // The keypad background has no binding: no action field applies.
        if self.control_kind() == ControlKind::Background {
            self.populate_action(&Action::None);
            self.status
                .set_text("Choose the page's background in How it looks.");
            self.mark_clean();
            return;
        }
        let (layer, trigger) = match self.selected_layer_and_trigger(layers) {
            Ok(selection) => selection,
            Err(error) if error.contains("does not exist on the") => {
                self.status.set_text(&error);
                self.mark_clean();
                return;
            }
            Err(_) => {
                self.status.set_text("Select a valid control event.");
                self.mark_clean();
                return;
            }
        };
        let (action, information) = {
            let store = layers.borrow();
            (
                existing_action(&store, &layer, &trigger),
                store.display_binding(&layer, &trigger),
            )
        };
        let has_information = information.is_some();
        self.populate_info(
            information,
            &sdeck_plus::info::load_location(layers.borrow().root()).unwrap_or_default(),
        );
        match action {
            Some(action) => {
                // The editor names the real file, not our link to it.
                let action =
                    sdeck_plus::asset_links::unlink_action(layers.borrow().root(), &action);
                self.populate_action(&action);
                self.populate_return(layers.borrow().page_return(&layer, &trigger));
                self.status.set_text("Binding loaded for editing.");
            }
            None => {
                self.populate_action(&Action::None);
                self.populate_return(None);
                self.status.set_text(if has_information {
                    "Information binding loaded for editing."
                } else {
                    "No binding exists for that control event."
                });
            }
        }
        self.update_action_visibility();
        self.mark_clean();
    }

    /// Snapshot of every editable field, compared with the last loaded or saved state.
    fn fingerprint(&self) -> String {
        let buffer = self.args_view.buffer();
        [
            self.hold_toggle.is_active().to_string(),
            self.action_picker.selected().to_string(),
            self.layer_target_picker.selected().to_string(),
            self.text_entry.text().to_string(),
            self.application_entry.text().to_string(),
            buffer
                .text(&buffer.start_iter(), &buffer.end_iter(), false)
                .to_string(),
            self.shortcut_modifiers().join("+"),
            self.return_toggle.is_active().to_string(),
            self.return_target.selected().to_string(),
            self.return_seconds.text().to_string(),
            self.info_toggle.is_active().to_string(),
            self.info_kind.selected().to_string(),
            self.info_source.selected().to_string(),
            self.info_location.text().to_string(),
            self.info_obs.chosen(),
            // Like the plugin action below: the plugin list can change under an idle editor, so
            // only a plugin value the user is choosing counts.
            if self.info_toggle.is_active() && self.info_kind.selected() == 1 {
                self.info_plugin_editor.snapshot()
            } else {
                String::new()
            },
            self.feature_editor.snapshot(),
            // The plugin list can change under an idle editor; only a plugin draft counts.
            if self.action_kind() == ActionKind::Plugin {
                self.plugin_editor.snapshot()
            } else {
                String::new()
            },
        ]
        .join("\u{1f}")
    }

    /// Treat the current fields as saved: later edits are measured against them.
    fn mark_clean(&self) {
        *self.baseline.borrow_mut() = Some(self.fingerprint());
    }

    /// The fields hold an edit that is not on disk (its write failed): they read as changed,
    /// so nothing treats them as saved.
    fn mark_unsaved(&self) {
        // A fingerprint joins every field with a separator, so no editor state equals this.
        *self.baseline.borrow_mut() = Some(String::from("unsaved"));
    }

    fn on_edited(&self, kind: autosave::EditKind) {
        self.update_shortcut_preview();
        self.autosave.edited(kind);
    }

    /// True when an editor field differs from the binding last loaded or saved: an edit that
    /// waits for its pause, cannot be saved yet, or whose write failed.
    #[cfg(test)]
    fn is_dirty(&self) -> bool {
        self.baseline
            .borrow()
            .as_ref()
            .is_some_and(|saved| *saved != self.fingerprint())
    }

    fn update_shortcut_preview(&self) {
        let text = if self.action_kind() == ActionKind::Shortcut {
            action_form::chord_preview(&self.shortcut_modifiers(), &self.text_entry.text())
        } else {
            String::new()
        };
        self.shortcut_preview.set_text(&text);
        self.shortcut_preview.set_visible(!text.is_empty());
    }

    /// Every field of the form reports its edits to autosave: free text after a pause (or
    /// Enter, or leaving the field), everything else at once. The action picker is connected
    /// by [`Self::connect_action_picker`], after the handler that shows its form.
    fn connect_dirty_tracking(&self) {
        use autosave::EditKind::{Choice, Text};
        let notify = {
            let ui = self.clone();
            move |kind| ui.on_edited(kind)
        };
        let entered = {
            let autosave = self.autosave.clone();
            move || {
                autosave.flush();
            }
        };
        self.core_fields()
            .connect_edited(notify.clone(), entered.clone());
        for entry in [&self.return_seconds, &self.info_location] {
            let notify = notify.clone();
            entry.connect_changed(move |_| notify(Text));
            let entered = entered.clone();
            entry.connect_activate(move |_| entered());
        }
        for picker in [&self.return_target, &self.info_source, &self.info_kind] {
            let notify = notify.clone();
            picker.connect_selected_notify(move |_| notify(Choice));
        }
        for check in [&self.return_toggle, &self.info_toggle] {
            let notify = notify.clone();
            check.connect_toggled(move |_| notify(Choice));
        }
        self.info_plugin_editor.connect_edited(notify.clone());
        let obs_notify = notify.clone();
        self.info_obs.connect_changed(move || obs_notify(Choice));
        self.plugin_editor.connect_edited(notify.clone());
        let ui = self.clone();
        self.feature_editor.connect_edited(move |kind| {
            if ui.action_picker.selected() == 5 {
                ui.update_selection_summary();
            }
            notify(kind);
            ui.tell(EditorChange::Shown);
        });
    }

    /// The action picker reports its edits once its form shows the chosen action, so what is
    /// read is the form of that action, not the one it replaced.
    fn connect_action_picker(&self) {
        let ui = self.clone();
        self.action_picker.connect_selected_notify(move |_| {
            ui.update_action_visibility();
            ui.on_edited(autosave::EditKind::Choice);
        });
    }

    /// Selected control number; 0 means the whole touch strip.
    fn control_number(&self) -> Option<u8> {
        let value = dropdown_value(
            &self.control_number_model,
            self.control_number_picker.selected(),
        )?;
        if value == "Any" {
            Some(0)
        } else {
            value.parse().ok()
        }
    }

    fn selected_layer_and_control(
        &self,
        layers: &RefCell<LayerStore>,
    ) -> Result<(String, ControlKind, u8), String> {
        let layer = dropdown_value(&self.layer_model, self.layer_picker.selected())
            .ok_or_else(|| "Select a profile or page.".to_string())?;
        if !layers.borrow().layers().contains_key(&layer) {
            return Err("Selected profile or page no longer exists.".into());
        }
        let number = self
            .control_number()
            .ok_or_else(|| "Select a control number.".to_string())?;
        Ok((layer, self.control_kind(), number))
    }

    fn selected_layer_and_trigger(
        &self,
        layers: &RefCell<LayerStore>,
    ) -> Result<(String, Trigger), String> {
        let layer = dropdown_value(&self.layer_model, self.layer_picker.selected())
            .ok_or_else(|| "Select a profile or page.".to_string())?;
        if !layers.borrow().layers().contains_key(&layer) {
            return Err("Selected profile or page no longer exists.".into());
        }
        let number = self
            .control_number()
            .ok_or_else(|| "Select a control number.".to_string())?;
        if let Some(error) = sdeck_plus::binding_editor::control_number_error(
            self.model.get(),
            self.control_kind(),
            number,
        ) {
            return Err(error);
        }
        let trigger = if self.control_kind() == ControlKind::Button {
            sdeck_plus::key_hold_editor::key_trigger_for(
                self.model.get(),
                number,
                self.hold_toggle.is_active(),
            )
        } else {
            trigger_from_selection_for(
                self.model.get(),
                self.control_kind(),
                number,
                self.event_kind(),
            )
        }
        .map_err(|error| error.0)?;
        let owner = layers
            .borrow()
            .binding_layer(&layer, &trigger)
            .map(|data| data.name.clone())
            .unwrap_or(layer);
        Ok((owner, trigger))
    }

    fn binding_from_widgets(
        &self,
        layers: &RefCell<LayerStore>,
    ) -> Result<(String, Trigger, Action), String> {
        let (layer, trigger) = self.selected_layer_and_trigger(layers)?;
        // The information window runs nothing; its entry carries what it shows.
        if trigger == Trigger::Window {
            return Ok((layer, trigger, Action::None));
        }
        if matches!(self.action_kind(), ActionKind::Plugin) {
            self.plugin_editor.claim();
            return Ok((
                layer,
                trigger,
                Action::Feature(sdeck_plus::features::FeatureAction::Plugin(
                    self.plugin_editor.binding()?,
                )),
            ));
        }
        if matches!(self.action_kind(), ActionKind::Extended) {
            return Ok((
                layer,
                trigger,
                Action::Feature(self.feature_editor.parse()?),
            ));
        }
        let action = {
            let store = layers.borrow();
            self.core_fields().action(&store, self.action_kind())?
        };
        Ok((layer, trigger, action))
    }

    fn page_return_from_widgets(&self) -> Result<Option<sdeck_plus::layers::PageReturn>, String> {
        if self.action_kind() == ActionKind::None || !self.return_toggle.is_active() {
            return Ok(None);
        }
        let layer = dropdown_value(&self.return_model, self.return_target.selected())
            .ok_or("Select the page to return to.")?;
        let seconds = self
            .return_seconds
            .text()
            .parse()
            .map_err(|error| format!("Return delay in seconds: {error}"))?;
        let value = sdeck_plus::layers::PageReturn { layer, seconds };
        value.validate().map_err(|error| error.to_string())?;
        Ok(Some(value))
    }

    fn populate_return(&self, value: Option<sdeck_plus::layers::PageReturn>) {
        let _quiet = self.autosave.quiet();
        match &value {
            Some(value) => select_string(&self.return_model, &self.return_target, &value.layer),
            None => self.return_target.set_selected(0),
        }
        self.return_seconds
            .set_text(&value.as_ref().map_or(60, |value| value.seconds).to_string());
        self.return_toggle.set_active(value.is_some());
    }

    fn clear_action_fields(&self) {
        let _batch = self.batch();
        let _quiet = self.autosave.quiet();
        self.populate_info(None, "");
        self.populate_return(None);
        self.feature_editor.reset();
        self.plugin_editor.reset();
        self.core_fields().clear();
    }

    fn populate_action(&self, action: &Action) {
        let _batch = self.batch();
        let _quiet = self.autosave.quiet();
        match action {
            Action::None => self.action_picker.set_selected(7),
            Action::Feature(sdeck_plus::features::FeatureAction::Plugin(binding)) => {
                self.ensure_plugin_row();
                self.action_picker.set_selected(plugin_ui::PLUGIN_PICKER);
                self.plugin_editor.populate(binding);
            }
            Action::Feature(feature) => {
                self.action_picker.set_selected(
                    if matches!(
                        feature,
                        sdeck_plus::features::FeatureAction::Desktop(
                            sdeck_plus::desktop_actions::DesktopAction::PlayAudio { .. }
                        )
                    ) {
                        6
                    } else {
                        5
                    },
                );
                self.feature_editor.populate(feature);
            }
            basic => {
                if let Some(index) = action_form::core_index(basic) {
                    self.action_picker.set_selected(index);
                }
                self.core_fields().populate(basic);
            }
        }
        self.update_action_visibility();
    }

    fn control_kind(&self) -> ControlKind {
        match self.control_picker.selected() {
            1 => ControlKind::Encoder,
            2 => ControlKind::Touch,
            3 => ControlKind::TouchButton,
            4 => ControlKind::Window,
            5 => ControlKind::Background,
            _ => ControlKind::Button,
        }
    }

    fn event_kind(&self) -> EventKind {
        let label = dropdown_value(&self.event_model, self.event_picker.selected())
            .unwrap_or_else(|| "Press".into());
        if label == "Press" && matches!(self.control_kind(), ControlKind::Encoder) {
            EventKind::EncoderPress
        } else {
            event_from_label(&label)
        }
    }

    fn action_kind(&self) -> ActionKind {
        match self.action_picker.selected() {
            1 => ActionKind::RunCommand,
            2 => ActionKind::OpenApplication,
            3 => ActionKind::Shortcut,
            4 => ActionKind::EmitLegacy,
            5 | 6 => ActionKind::Extended,
            7 => ActionKind::None,
            plugin_ui::PLUGIN_PICKER => ActionKind::Plugin,
            _ => ActionKind::MoveToLayer,
        }
    }

    fn shortcut_modifiers(&self) -> Vec<String> {
        self.core_fields().modifiers()
    }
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
