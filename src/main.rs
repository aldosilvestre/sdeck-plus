use sdeck_plus::{
    binding_editor::{
        action_from_fields, control_summary, events_for_control, existing_action,
        format_application_args, trigger_from_selection_for, ActionKind, ControlKind, EventKind,
    },
    binding_icons::BindingIcon,
    layers::{Action, LayerStore, RemovedBinding, SectionSpan, Trigger},
    local_artwork::{ArtworkStore, ArtworkTarget},
    preview_layout::ControlRef,
    protocol,
};

use feature_runtime::plugin_values::Shown;
use gtk::{
    glib, prelude::*, Application, ApplicationWindow, Box as GtkBox, Button, CheckButton, Entry,
    FileChooserAction, FileChooserNative, Label, Orientation, Picture, ResponseType, TextView,
};
use sdeck_plus::event_api::{self, ArtworkCommand, ConnectionState, MonitorEvent};
use std::thread;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::mpsc,
    time::Duration,
};

mod action_catalog;
mod action_form;
mod app_icon;
mod autostart;
mod button_swap;
mod button_text_editor;
mod configuration_menu;
mod device_preference;
mod dial_presets;
mod feature_editor;
mod feature_runtime;
mod multi_editor;
mod plugin_add_ui;
mod plugin_runtime;
mod plugin_ui;
mod shortcut_reference;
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

const APP_ID: &str = "dev.streamdeck.EventMonitor";
const APP_NAME: &str = "sdeck-plus";
/// The window's default size. The width is the 1120px it had before the Action library got its
/// scrollbar gutter, plus that gutter and 10px: the preview beside the library keeps the room it
/// had and gains a little (odd/tasks/plugin-sidebar-style.md S10).
const DEFAULT_WIDTH: i32 = 1150;
const DEFAULT_HEIGHT: i32 = 884;
/// Scale the preview uniformly without stretching it across wide displays.
const PREVIEW_MAX_SCALE: f64 = 1.35;
/// In small windows the preview shrinks, down to this scale, so the Action library and the
/// Inspector beside it always keep their full width (L-sidebars).
const PREVIEW_MIN_SCALE: f64 = 0.6;
/// The empty strip at the right of the Action library's content that its scrollbars live in
/// (odd/tasks/plugin-sidebar-style.md S10). The scrollbars overlay the content they scroll: 6px
/// wide at rest and 16px while the pointer is on one (Adwaita), so a row, grip, count or chevron
/// at the right edge was under the bar and a click there went to the bar. The strip is the bar's
/// widest width and 4px more (the list's rows, with 2px of padding of their own, end 6px from
/// the widest bar). Everything in the panel ends at the strip's left edge, so the content aligns;
/// the scrollers' bars sit in the strip.
/// `tests/library_gutter_tests.rs` measures it against the real scrollbars.
const LIBRARY_GUTTER: i32 = 20;
/// The Action library's width, border included, at every window size and whatever tab or
/// content it shows (L-inspector-width): the 250px its content has always had plus the
/// scrollbar gutter.
const LIBRARY_WIDTH: i32 = 250 + LIBRARY_GUTTER;
/// The Inspector's width, border included, at every window size and whatever is selected:
/// forms wrap, ellipsize or scroll vertically inside it (L-inspector-width).
const INSPECTOR_WIDTH: i32 = 298;
/// Action icon drawn on a preview knob face.
const DIAL_ICON_SIZE: i32 = sdeck_plus::preview_layout::DIAL_ICON_PX;
/// Widest configuration shell before it centers.
const SHELL_MAX_WIDTH: i32 = 1272;

enum LayerCommand {
    Persist(LayerStore, Option<sdeck_plus::organization::Organization>),
    /// Save like `Persist`, then answer on `done`: a plugin removal deletes the plugin's files
    /// only once this save succeeded.
    PersistReported {
        store: LayerStore,
        organization: Option<sdeck_plus::organization::Organization>,
        done: mpsc::Sender<Result<(), String>>,
    },
    SaveBinding(LayerStore, Option<sdeck_plus::organization::Organization>),
    SaveProfile(LayerStore, Option<sdeck_plus::organization::Organization>),
    SwapKeys {
        store: LayerStore,
        artwork_root: std::path::PathBuf,
        layer: String,
        first: u8,
        second: u8,
    },
    /// Save a merge of touch sections `first` to `last` of touch page
    /// `layer` like `Persist`, answered with `MonitorEvent::SectionMergeResult`.
    SaveMerge {
        store: LayerStore,
        organization: Option<sdeck_plus::organization::Organization>,
        layer: String,
        first: u8,
        last: u8,
    },
    Execute {
        binding_id: String,
        action: Action,
    },
    /// One step of a multi action; its end is reported with `step`.
    ExecuteStep {
        binding_id: String,
        action: Action,
        step: u64,
    },
    /// A dial turned on an OBS source's volume: the change in decibels (the step once per
    /// tick, signed). The worker adds up the turns that wait together into one change per
    /// source before it asks OBS, so a fast spin is a few requests, not one per tick.
    ObsVolumeTurn {
        input: String,
        delta_db: f64,
    },
    ObsSave(sdeck_plus::obs::ObsConfig),
    ObsProbe(sdeck_plus::obs::ObsConfig),
    ExportConfiguration {
        store: LayerStore,
        organization: Option<sdeck_plus::organization::Organization>,
        destination: std::path::PathBuf,
    },
    ImportConfiguration {
        root: std::path::PathBuf,
        source: std::path::PathBuf,
    },
    Shutdown,
}

/// The window text and the dialog message when a model's stores could not be opened at startup.
/// Nothing is saved over what is on disk, so the message names the file to look at: a damaged
/// or newer `touchscreen.json` is not a `layers.conf` problem.
fn open_failure_dialog(error: &feature_runtime::OpenError) -> (&'static str, String) {
    use feature_runtime::OpenError;
    let (error, layers, touchscreen) = match error {
        OpenError::Layers(error) => {
            // Anything that did not come from the store's diagnostics (an unreadable data
            // directory, a failed read) is the layer configuration, as it always was.
            let found = error
                .get_ref()
                .and_then(|inner| inner.downcast_ref::<StoreDiagnostics>());
            let (layers, touchscreen) =
                found.map_or((true, false), |found| (found.layers, found.touchscreen));
            (error, layers, touchscreen)
        }
        OpenError::Touchscreens(error) => {
            return (
                "Touchscreen configuration unavailable. Writes are disabled.",
                format!("Could not initialize touchscreen pages: {error}. Original configurations have been retained; repair the app data directory and restart."),
            );
        }
    };
    match (layers, touchscreen) {
        (false, true) => (
            "Touchscreen configuration unavailable. Writes are disabled.",
            format!("Could not open the touchscreen configuration: {error}. Check permissions and repair touchscreen.json in the app data directory (or update sdeck-plus if it was written by a newer version), then restart. No fallback will be saved."),
        ),
        (true, true) => (
            "Configuration unavailable. Writes are disabled.",
            format!("Could not open layer configuration: {error}. Check permissions and repair layers.conf and touchscreen.json in the app data directory (or update sdeck-plus if touchscreen.json was written by a newer version), then restart. No fallback will be saved."),
        ),
        (_, false) => (
            "Configuration unavailable. Writes are disabled.",
            format!("Could not open layer configuration: {error}. Check permissions and repair layers.conf in the app data directory, then restart. No fallback will be saved."),
        ),
    }
}

/// What `checked_layer_store` found wrong, kept inside its `io::Error` (whose text is unchanged)
/// so the start-up dialog can tell which file to name.
#[derive(Debug)]
struct StoreDiagnostics {
    text: String,
    /// `layers.conf` has a diagnostic.
    layers: bool,
    /// `touchscreen.json` could not be used.
    touchscreen: bool,
}

impl std::fmt::Display for StoreDiagnostics {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.text)
    }
}

impl std::error::Error for StoreDiagnostics {}

fn checked_layer_store(store: LayerStore) -> std::io::Result<LayerStore> {
    if store.diagnostics().is_empty() {
        Ok(store)
    } else {
        let touchscreen = store.touchscreen_invalid();
        Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            StoreDiagnostics {
                text: store.diagnostics().join("; "),
                // The touchscreen failure is one of the diagnostics; any other is layers.conf's.
                layers: store.diagnostics().len() > usize::from(touchscreen),
                touchscreen,
            },
        ))
    }
}

#[cfg(test)]
fn execute_layer_action(
    executor: &mut sdeck_plus::layers::ActionExecutor<
        impl sdeck_plus::layers::ProcessRunner,
        impl sdeck_plus::layers::KeyboardSender,
    >,
    action: &Action,
    output: &mpsc::Sender<MonitorEvent>,
) {
    execute_layer_action_for(executor, None, "", action, output);
}

fn execute_layer_action_for(
    executor: &mut sdeck_plus::layers::ActionExecutor<
        impl sdeck_plus::layers::ProcessRunner,
        impl sdeck_plus::layers::KeyboardSender,
    >,
    root: Option<&std::path::Path>,
    binding_id: &str,
    action: &Action,
    output: &mpsc::Sender<MonitorEvent>,
) {
    let result = run_layer_action(executor, root, binding_id, action);
    let succeeded = result.is_ok();
    let event = match result {
        Ok(()) => MonitorEvent::AppEvent {
            name: "Action dispatched.".into(),
        },
        Err(error) => MonitorEvent::LayerError(format!("Could not execute layer action: {error}")),
    };
    if let Err(error) = output.send(event) {
        eprintln!("Action result delivery failed: {error}");
    }
    if succeeded {
        if let Err(error) = output.send(MonitorEvent::ActionDispatched) {
            eprintln!("Action completion delivery failed: {error}");
        }
    }
}

/// One step of a multi action: its end, success or error, is reported with the
/// step's token instead of a status, so the sequence starts the next step.
fn execute_layer_step_for(
    executor: &mut sdeck_plus::layers::ActionExecutor<
        impl sdeck_plus::layers::ProcessRunner,
        impl sdeck_plus::layers::KeyboardSender,
    >,
    root: Option<&std::path::Path>,
    binding_id: &str,
    action: &Action,
    step: u64,
    output: &mpsc::Sender<MonitorEvent>,
) {
    let result = run_layer_action(executor, root, binding_id, action);
    let succeeded = result.is_ok();
    let finished = MonitorEvent::StepFinished {
        step,
        result: result.map_err(|error| error.to_string()),
    };
    if let Err(error) = output.send(finished) {
        eprintln!("Step result delivery failed: {error}");
    }
    if succeeded {
        if let Err(error) = output.send(MonitorEvent::ActionDispatched) {
            eprintln!("Action completion delivery failed: {error}");
        }
    }
}

fn run_layer_action(
    executor: &mut sdeck_plus::layers::ActionExecutor<
        impl sdeck_plus::layers::ProcessRunner,
        impl sdeck_plus::layers::KeyboardSender,
    >,
    root: Option<&std::path::Path>,
    binding_id: &str,
    action: &Action,
) -> std::io::Result<()> {
    match action {
        Action::Feature(sdeck_plus::features::FeatureAction::Obs(action)) => {
            feature_runtime::active_root(root)
                .and_then(|root| sdeck_plus::obs::ObsConfig::load_at(&root))
                .and_then(|config| sdeck_plus::obs::Client::new(config).execute(action))
        }
        _ => executor.execute_for(binding_id, action),
    }
}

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
                show_artwork_error(&window, &format!("System tray unavailable: {error}. Enable a StatusNotifier tray in your desktop and restart. Closing this window will exit the application."));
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
            app.quit();
        }
    ));
    app.add_action(&action);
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
    configure_window_close(&window, app);
    if float_window {
        // Once per map: first show and every show again from the tray; never
        // on resize. The worker does the IPC, so the callback returns at once.
        window.connect_map(|_| {
            sdeck_plus::window_float::spawn(APP_ID, APP_NAME, (DEFAULT_WIDTH, DEFAULT_HEIGHT));
        });
    }
    let unavailable = |label: &str, message: &str| {
        window.set_child(Some(&Label::new(Some(label))));
        window.present();
        show_artwork_error(&window, message);
    };
    let roots = match roots {
        Ok(roots) => roots,
        Err(error) => {
            let (label, message) = open_failure_dialog(&feature_runtime::OpenError::Layers(error));
            unavailable(label, &message);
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
            let (label, message) = open_failure_dialog(&error);
            unavailable(label, &message);
            return None;
        }
    };
    let (sender, receiver) = mpsc::channel();
    let hid = start_monitor(sender.clone());
    let lifecycle = Rc::new(RefCell::new(DeviceLifecycle {
        hid: Some(hid),
        ..DeviceLifecycle::default()
    }));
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
    let shell = shell_box();
    shell.append(&header.root);
    shell.append(&stack);
    let viewport = shell_viewport(&shell);
    let plugins = feature_runtime::PluginSidebars::new(&roots);
    let factory: feature_runtime::SessionFactory = Box::new({
        let window = window.clone();
        let lifecycle = Rc::downgrade(&lifecycle);
        let toast = toast.clone();
        let shell = shell.downgrade();
        let labels = (header.status.clone(), header.connection_detail.clone());
        let plugins = plugins.clone();
        move |model, opened, send_initial| {
            let (lifecycle, shell) = lifecycle
                .upgrade()
                .zip(shell.upgrade())
                .ok_or("the window is closing")?;
            build_session(
                &SessionHost {
                    window: &window,
                    lifecycle: &lifecycle,
                    toast: &toast,
                    shell: &shell,
                    labels: (&labels.0, &labels.1),
                    plugins: &plugins,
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
            selector: header.selector.clone(),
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
    if let Some(error) = artwork_error {
        show_artwork_error(&window, &error);
    }
    if let Some(error) = preference_error {
        show_artwork_error(&window, &format!("Could not read the last-used device model: {error}. Showing the Stream Deck + instead. The file was not changed; repair or remove device.json in the configuration folder."));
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
    /// The window's connection status and detail labels.
    labels: (&'a Label, &'a Label),
    /// What each session's plugin sidebar is wired to as it is built.
    plugins: &'a feature_runtime::PluginSidebars,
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
    let body = build_body(
        host.window.clone(),
        layers,
        artwork.clone(),
        layer_sender,
        BodyHost {
            toast: host.toast.clone(),
            shell: host.shell,
            connection_badge: host.labels.0,
            plugins: Some(host.plugins),
        },
        send_initial,
    );
    // Editing is switched off on the body alone: the header stays usable.
    body.feature_runtime
        .attach_configuration_root(body.root.upcast_ref());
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
    if !body.feature_runtime.organization_available() {
        for button in &body.organization_writes {
            button.set_sensitive(false);
        }
    }
    let surface = EventSurface::new(host.labels, host.toast, &body, &artwork);
    Ok(feature_runtime::Created {
        session: feature_runtime::Session::new(model, body, surface, receiver),
        artwork_error,
    })
}

/// The 'Current' selector: which connected Stream Deck the window configures.
/// It is only there while two or more models are connected; the session lists
/// the models and positions it.
#[derive(Clone)]
struct ModelSelector {
    root: GtkBox,
    dropdown: gtk::DropDown,
    names: gtk::StringList,
    /// The models the drop-down lists, in order.
    entries: Rc<RefCell<Vec<&'static sdeck_plus::device_model::DeviceModel>>>,
}

impl ModelSelector {
    fn new() -> Self {
        let names = gtk::StringList::new(&[]);
        let dropdown = gtk::DropDown::new(Some(names.clone()), gtk::Expression::NONE);
        dropdown.update_property(&[gtk::accessible::Property::Label("Current device")]);
        dropdown.set_tooltip_text(Some("Choose the Stream Deck to configure"));
        let caption = Label::new(Some("Current"));
        caption.add_css_class("muted");
        let root = GtkBox::new(Orientation::Horizontal, 6);
        root.add_css_class("model-selector");
        root.set_valign(gtk::Align::Center);
        root.append(&caption);
        root.append(&dropdown);
        root.set_visible(false);
        dropdown.set_focusable(false);
        Self {
            root,
            dropdown,
            names,
            entries: Rc::default(),
        }
    }

    /// List `connected`, select `shown` and appear only with a choice to make.
    fn set_entries(
        &self,
        connected: &[&'static sdeck_plus::device_model::DeviceModel],
        shown: &sdeck_plus::device_model::DeviceModel,
    ) {
        if *self.entries.borrow() != connected {
            let names: Vec<&str> = connected.iter().map(|model| model.name).collect();
            self.names.splice(0, self.names.n_items(), &names);
            *self.entries.borrow_mut() = connected.to_vec();
        }
        if let Some(index) = connected.iter().position(|model| *model == shown) {
            self.dropdown.set_selected(index as u32);
        }
        let visible = connected.len() >= 2;
        self.root.set_visible(visible);
        self.dropdown.set_focusable(visible);
    }
}

// One window around a single model's editor, as the tests build it: no HID,
// action workers, disk reads or presentation.
#[cfg(test)]
struct MonitorWidgets {
    root: clamp::Clamp,
    /// The frame of the three panels (see `Body::content_scroll`); it never scrolls.
    scroller: gtk::ScrolledWindow,
    toast: ui::Toast,
    binding_status: Label,
    status: Label,
    connection_detail: Label,
    #[cfg(test)]
    layer_picker: gtk::DropDown,
    #[cfg(test)]
    binding_ui: BindingUi,
    #[cfg(test)]
    obs_menu: gtk::MenuButton,
    #[cfg(test)]
    help_menu: gtk::MenuButton,
    #[cfg(test)]
    artwork_section: gtk::Expander,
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
    organization_writes: Vec<Button>,
    // Keep the weakly referenced editor callbacks alive with the monitor widgets.
    _text_editor: Rc<button_text_editor::ButtonTextEditor>,
    _configuration_menu: configuration_menu::ConfigurationMenu,
}

/// What belongs to the window rather than to a model: the title, the
/// connection status, the 'Current' selector, the update indicator and the menus.
struct Header {
    root: GtkBox,
    status: Label,
    /// "Virtual Deck on · N viewers" while the Virtual Deck is on.
    virtual_badge: Label,
    connection_detail: Label,
    selector: ModelSelector,
    configuration_menu: configuration_menu::ConfigurationMenu,
    setup_help: SetupHelp,
    update_panel: RefCell<Option<update_check::Panel>>,
    #[cfg(test)]
    help_menu: gtk::MenuButton,
}

fn build_header(window: &ApplicationWindow) -> Header {
    let header = GtkBox::new(Orientation::Horizontal, 10);
    header.add_css_class("studio-header");
    let logo = gtk::Image::from_icon_name(APP_NAME);
    logo.set_pixel_size(26);
    header.append(&logo);
    let title_row = GtkBox::new(Orientation::Horizontal, 12);
    header.append(&title_row);
    let title = Label::new(Some("SDECK-PLUS"));
    title.add_css_class("title");
    title.set_xalign(0.0);
    title.set_hexpand(false);
    title.set_valign(gtk::Align::Center);
    title_row.append(&title);
    let connection_detail = Label::new(None);
    connection_detail.set_hexpand(true);
    connection_detail.set_xalign(1.0);
    connection_detail.set_ellipsize(gtk::pango::EllipsizeMode::End);
    connection_detail.add_css_class("muted");
    title_row.append(&connection_detail);
    // The badge itself lives in the profile bar (see `build_body`); this label stays the
    // source of truth the connection code writes to, so it is kept but not shown.
    let status = Label::new(None);
    status.add_css_class("status");
    status.set_visible(false);
    title_row.append(&status);
    // Shown by the virtual deck while it is on, in the badge style, violet.
    let virtual_badge = Label::new(None);
    virtual_badge.add_css_class("status");
    virtual_badge.add_css_class("status-virtual");
    virtual_badge.set_valign(gtk::Align::Center);
    virtual_badge.set_visible(false);
    title_row.append(&virtual_badge);
    let selector = ModelSelector::new();
    let help_body = GtkBox::new(Orientation::Vertical, 16);
    let mut steps = Vec::new();
    for (icon, title, explanation) in [
        ("input-gaming-symbolic", "1. Select a control", HELP_SELECT),
        ("preferences-system-symbolic", "2. Configure an action", HELP_CONFIGURE),
        ("document-save-symbolic", "3. Save or test", "Save binding stores your configuration. Test action runs it immediately. Artwork is configured separately."),
        ("view-grid-symbolic", "Touch strip pages", "Touchscreen pages belong to the profile. Select the touch strip to add or choose a Touch page. Swiping left or right changes page unless you bind those swipes to something else."),
    ] {
        let step = GtkBox::new(Orientation::Vertical, 8);
        step.append(&ui::section_heading(icon, title));
        let text = ui::helper(explanation);
        step.append(&text);
        help_body.append(&step);
        steps.push((step, text));
    }
    // The steps that name controls follow the shown model (see `SetupHelp::follow`).
    let setup_help = SetupHelp {
        select: steps[0].1.clone(),
        configure: steps[1].1.clone(),
        touch_pages: steps[3].0.clone(),
    };
    let configuration_menu = configuration_menu::ConfigurationMenu::new(window, &help_body);
    let update_panel = update_check::Panel::new();
    configuration_menu.add_updates(&update_panel.body);
    update_panel.indicator.set_valign(gtk::Align::Center);
    title_row.append(&update_panel.indicator);
    selector.root.set_valign(gtk::Align::Center);
    title_row.append(&selector.root);
    // The one Menu button stays here for every model shown: far right, level with the title.
    let help_menu = configuration_menu.button().clone();
    help_menu.set_halign(gtk::Align::End);
    help_menu.set_valign(gtk::Align::Center);
    title_row.append(&help_menu);

    show_connection_state(
        &status,
        &connection_detail,
        &ConnectionState::Searching,
        None,
    );
    Header {
        root: header,
        status,
        virtual_badge,
        connection_detail,
        selector,
        configuration_menu,
        setup_help,
        update_panel: RefCell::new(Some(update_panel)),
        #[cfg(test)]
        help_menu,
    }
}

/// Setup help, step 1, for a model with dials and a touch strip.
const HELP_SELECT: &str = "Click a key, dial or the touch strip on the preview. Dials have separate press and rotation events.";
/// Setup help, step 2, for a model with dials.
const HELP_CONFIGURE: &str = "Drag an action from the Action library onto a key or dial. For a dial, choose clockwise, counterclockwise or press. Actions without parameters save on drop. Otherwise, complete the settings in the Inspector and choose Save binding. You can also click an action for the selected key or dial. For touch events, use the Action selector in the Inspector.";

/// The steps of the setup help that name the shown model's controls.
#[derive(Clone)]
struct SetupHelp {
    select: Label,
    configure: Label,
    /// The touch strip pages step, shown only for a model with a touch strip.
    touch_pages: GtkBox,
}

impl SetupHelp {
    /// Describe only the controls `model` has; the Stream Deck + text is unchanged.
    fn follow(&self, model: &sdeck_plus::device_model::DeviceModel) {
        self.select.set_text(&help_select(model));
        self.configure.set_text(&help_configure(model));
        self.touch_pages.set_visible(model.has_touch());
    }
}

/// `parts` as a sentence lists them: "a", "a <conjunction> b", "a, b <conjunction> c".
fn word_list(parts: &[&str], conjunction: &str) -> String {
    match parts {
        [] => String::new(),
        [only] => (*only).to_owned(),
        [first @ .., last] => format!("{} {conjunction} {last}", first.join(", ")),
    }
}

fn help_select(model: &sdeck_plus::device_model::DeviceModel) -> String {
    if model.dials > 0 && model.has_touch() {
        return HELP_SELECT.to_owned();
    }
    let mut parts = vec!["a key"];
    if model.dials > 0 {
        parts.push("a dial");
    }
    if model.has_touch() {
        parts.push("the touch strip");
    }
    if model.has_info_window() {
        parts.push("the info window");
    }
    if model.touch_buttons > 0 {
        parts.push("a touch button");
    }
    if model.has_keypad_background() {
        parts.push("the background");
    }
    let mut text = format!("Click {} on the preview.", word_list(&parts, "or"));
    if model.dials > 0 {
        text.push_str(" Dials have separate press and rotation events.");
    }
    text
}

fn help_configure(model: &sdeck_plus::device_model::DeviceModel) -> String {
    if model.dials > 0 {
        return HELP_CONFIGURE.to_owned();
    }
    let mut text = "Drag an action from the Action library onto a key. Actions without parameters save on drop. Otherwise, complete the settings in the Inspector and choose Save binding. You can also click an action for the selected key.".to_owned();
    if model.has_touch() || model.touch_buttons > 0 {
        text.push_str(" For touch events, use the Action selector in the Inspector.");
    }
    text
}

/// The New profile tooltip, naming what a profile of `model` holds.
fn new_profile_tooltip(model: &sdeck_plus::device_model::DeviceModel) -> String {
    let mut parts = vec!["keys"];
    if model.dials > 0 {
        parts.push("dials");
    }
    parts.push("pages");
    if model.has_touch() {
        parts.push("touch strip");
    }
    if model.touch_buttons > 0 {
        parts.push("touch buttons");
    }
    format!(
        "New profile: add a profile with its own {}.",
        word_list(&parts, "and")
    )
}

/// The live-information tooltip: only a model with dials and a touch strip
/// draws a dial's or a touch section's information on a section.
fn info_tooltip(model: &sdeck_plus::device_model::DeviceModel) -> String {
    const WHAT: &str = "Replaces the image with a live picture, such as the volume or the time.";
    if model.dials > 0 && model.has_touch() {
        format!("{WHAT} Dials, and a tap or hold on a touch section, draw it on that section.")
    } else {
        WHAT.to_owned()
    }
}

/// The panels meet the window edges. Individual tools provide their own padding.
fn shell_box() -> GtkBox {
    let root = GtkBox::new(Orientation::Vertical, 0);
    root.add_css_class("app-shell");
    ui::track_motion(&root);
    root
}

/// The window's fixed frame: the header, the profile bar and the three panels never scroll;
/// each panel scrolls inside itself (see `build_body`). It fills the window up to
/// SHELL_MAX_WIDTH.
fn shell_viewport(shell: &GtkBox) -> clamp::Clamp {
    clamp::Clamp::new(shell, SHELL_MAX_WIDTH)
}

/// One model's complete editor: everything below the header.
struct Body {
    root: GtkBox,
    binding_status: Label,
    preview: Rc<preview::PreviewView>,
    touch_status: Label,
    feature_runtime: feature_runtime::FeatureRuntime,
    organization_writes: Vec<Button>,
    /// The frame of the three panels. It never scrolls: the window cannot get smaller than
    /// the panels, and each panel scrolls inside itself.
    #[cfg(test)]
    content_scroll: gtk::ScrolledWindow,
    // Keep the weakly referenced editor callbacks alive with the body.
    _text_editor: Rc<button_text_editor::ButtonTextEditor>,
    #[cfg(test)]
    layer_picker: gtk::DropDown,
    #[cfg(test)]
    binding_ui: BindingUi,
    #[cfg(test)]
    obs_menu: gtk::MenuButton,
    #[cfg(test)]
    artwork_section: gtk::Expander,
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
    let body = build_body(
        window,
        layers,
        artwork,
        layer_sender,
        BodyHost {
            toast: toast.clone(),
            shell: &shell,
            connection_badge: &header.status,
            plugins: None,
        },
        true,
    );
    header.configuration_menu.bind(body.feature_runtime.clone());
    shell.append(&header.root);
    shell.append(&body.root);
    let viewport = shell_viewport(&shell);
    body.feature_runtime
        .attach_configuration_root(viewport.upcast_ref());
    let Body {
        content_scroll,
        binding_status,
        preview,
        touch_status,
        feature_runtime,
        organization_writes,
        _text_editor,
        #[cfg(test)]
        layer_picker,
        #[cfg(test)]
        binding_ui,
        #[cfg(test)]
        obs_menu,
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
        binding_status,
        status: header.status,
        connection_detail: header.connection_detail,
        #[cfg(test)]
        layer_picker,
        #[cfg(test)]
        binding_ui,
        #[cfg(test)]
        obs_menu,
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
        organization_writes,
        _text_editor,
        _configuration_menu: header.configuration_menu,
    }
}

/// The shared window parts a body is built into.
struct BodyHost<'a> {
    toast: ui::Toast,
    shell: &'a GtkBox,
    /// The header's connection label, which the rail's badge mirrors.
    connection_badge: &'a Label,
    /// What the plugin sidebar is wired to before anything is built from it; a body built
    /// without a window around it (tests) has none and loads no plugins.
    plugins: Option<&'a feature_runtime::PluginSidebars>,
}

fn build_body(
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
        connection_badge,
        plugins,
    } = host;
    let updating_layers = Rc::new(Cell::new(false));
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
    let root = GtkBox::new(Orientation::Vertical, 0);

    let layer_card = card();
    layer_card.add_css_class("navigation-card");
    layer_card.set_spacing(8);
    let layer_row = GtkBox::new(Orientation::Horizontal, 10);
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
    let layer_name = Entry::builder()
        .placeholder_text("New profile name")
        .width_chars(16)
        .hexpand(true)
        .build();
    let create_layer = ui::button("list-add-symbolic", "Create profile");
    create_layer.add_css_class("suggested-action");
    let creation = GtkBox::new(Orientation::Vertical, 12);
    let name_row = labeled("Profile name", &layer_name);
    ui::field_help(&name_row, "New profile help",
        "Create a separate set of bindings and artwork. The new profile starts empty. Add pages and folders from the page bar after creating it.");
    creation.append(&name_row);
    let creation_error = ui::helper("");
    creation_error.set_visible(false);
    creation.append(&creation_error);
    let creation_error_view = creation_error.clone();
    let error = creation_error.downgrade();
    let known = layers.clone();
    let create = create_layer.downgrade();
    layer_name.connect_changed(move |name| {
        let (Some(error), Some(create)) = (error.upgrade(), create.upgrade()) else {
            return;
        };
        let value = name.text();
        let value = value.trim();
        let duplicate = known.borrow().names().iter().any(|n| n == value);
        create.set_sensitive(!value.is_empty() && !duplicate);
        error.set_visible(duplicate);
        if duplicate {
            error.set_text(&format!("A profile named {value} already exists."));
            ui::feedback(&error, true);
        }
    });
    create_layer.set_sensitive(false);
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
    let save_binding = binding_tool(
        "sdeck-save-symbolic",
        "Save binding",
        "Saves this control's binding without running the action.",
    );
    save_binding.add_css_class("suggested-action");
    let remove_binding = binding_tool(
        "sdeck-remove-symbolic",
        "Remove binding",
        "Deletes the whole control's configuration: every event, page return and live information. You can undo it right after.",
    );
    remove_binding.add_css_class("destructive-action");
    remove_binding.add_css_class("remove-binding");
    let control_number_row = labeled("Number", &control_number_picker);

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
        control_number_row,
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
        .set_step_context(&layers, &binding_ui.plugins);
    // Everything below, summaries included, describes the model of these stores.
    // Before the editor, the presets and the Action library are built from the plugins. A body
    // built without a window around it (tests) loads a temporary root itself.
    if let Some(plugins) = plugins {
        plugins.attach(&binding_ui.plugins);
    }
    binding_ui.set_model(layers.borrow().model());
    binding_ui.refresh_layer_targets(&layers.borrow().names());
    binding_ui.update_for_control(false);
    binding_ui.update_action_visibility();
    binding_ui.load_selected_binding(&layers);
    binding_ui.refresh_summaries(&layers);
    let feature_runtime = feature_runtime::FeatureRuntime::new(
        layers.clone(),
        binding_ui.clone(),
        artwork.clone(),
        layer_sender.clone(),
        updating_layers.clone(),
    );
    // Each profile form lives in its own modal dialog; the rail opens them.
    let edit_dialog = ui::profile_dialog(
        &window,
        "Edit profile",
        "Choose a profile to edit its automatic switching.",
        feature_runtime.management(),
        "Cancel",
        Some(feature_runtime.profile_save_button()),
    );
    feature_runtime.attach_profile_editor(&edit_dialog);
    let new_dialog = ui::profile_dialog(
        &window,
        "New profile",
        "Create a separate, empty set of bindings and artwork.",
        &creation,
        "Cancel",
        Some(&create_layer),
    );
    {
        // A closed (cancelled or dismissed) draft never lingers into the next opening.
        let name = layer_name.clone();
        let error = creation_error_view.clone();
        new_dialog.connect_hide(move |_| {
            name.set_text("");
            error.set_visible(false);
        });
    }
    // Integration settings are global, not part of every action's form.
    let obs_popover = ui::form_popover(
        "OBS Studio",
        Some("Address and password used for OBS actions."),
        &ui::panel_body(&feature_runtime.obs_panel),
    );
    feature_runtime.obs_panel.set_expanded(true);
    let obs_menu = ui::menu_button("camera-video-symbolic", "OBS", &obs_popover);
    obs_menu.set_has_frame(false);
    layer_row.append(&obs_menu);
    let rail_status = ui::mirror_badge(connection_badge);
    rail_status.set_margin_bottom(0);
    rail_status.set_valign(gtk::Align::Center);
    layer_row.append(&rail_status);
    {
        let what =
            "OBS: set the address and password used to connect to OBS Studio for OBS actions.";
        if let Some(content) = obs_menu.child() {
            content.set_halign(gtk::Align::Start);
        }
        obs_menu.set_tooltip_text(Some(what));
        obs_menu.update_property(&[gtk::accessible::Property::Description(what)]);
    }
    let new_profile = ui::icon_button("list-add-symbolic", "New profile");
    new_profile.set_has_frame(false);
    new_profile.add_css_class("rail-new-profile");
    new_profile.add_css_class("flat");
    new_profile.set_halign(gtk::Align::End);
    new_profile.set_valign(gtk::Align::Center);
    {
        let what = new_profile_tooltip(layers.borrow().model());
        new_profile.set_tooltip_text(Some(&what));
        new_profile.update_property(&[gtk::accessible::Property::Description(&what)]);
    }
    {
        // The only New profile control.
        let dialog = new_dialog.downgrade();
        new_profile.connect_clicked(move |_| {
            if let Some(dialog) = dialog.upgrade() {
                dialog.present();
            }
        });
    }
    let profiles_heading = ui::rail_heading("PROFILES");
    profiles_heading.set_valign(gtk::Align::Center);
    let profiles_row = GtkBox::new(Orientation::Horizontal, 0);
    profiles_row.add_css_class("rail-profiles-row");
    profiles_row.append(&profiles_heading);
    profiles_row.append(&new_profile);
    let profiles = feature_runtime.profile_tabs();
    profiles.set_action_widget(&profiles_row, gtk::PackType::Start);
    profiles.set_action_widget(&layer_row, gtk::PackType::End);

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
    if let Some(app) = window.application() {
        let cleanup = feature_runtime.clone();
        app.connect_shutdown(move |_| {
            cleanup.cancel_key_holds();
            cleanup.cancel_timer();
            cleanup.stop_info_worker();
        });
    }

    let settings_card = card();
    settings_card.add_css_class("editor-card");
    let settings_heading = Label::new(Some(&control_heading(ControlKind::Button, Some(1))));
    settings_heading.add_css_class("section-label");
    settings_heading.add_css_class("control-heading");
    settings_heading.set_xalign(0.0);
    settings_heading.set_hexpand(true);
    settings_heading.set_ellipsize(gtk::pango::EllipsizeMode::End);
    settings_heading.connect_label_notify(|heading| {
        heading.set_tooltip_text(Some(&heading.text()));
    });
    settings_card.append(&studio_heading("Inspector"));
    let selection = GtkBox::new(Orientation::Horizontal, 10);
    selection.add_css_class("inspector-selection");
    selection.append(&binding_ui.inspector_icon);
    let details = GtkBox::new(Orientation::Vertical, 4);
    details.append(&settings_heading);
    details.append(&binding_ui.inspector_summary);
    selection.append(&details);
    settings_card.append(&selection);
    let form = GtkBox::new(Orientation::Vertical, 10);
    form.set_hexpand(true);
    settings_card.set_spacing(12);
    settings_card.set_hexpand(false);
    let selector_row = GtkBox::new(Orientation::Vertical, 10);
    selector_row.append(&labeled("Event", &binding_ui.event_picker));
    selector_row.append(&labeled("Action", &binding_ui.action_picker));
    // A key has one event and takes its action from the catalog, so only
    // dials and the touch strip show these selectors.
    selector_row.set_visible(false);
    form.append(&selector_row);
    form.append(&binding_ui.hold_toggle);
    form.append(&binding_ui.action_guidance);
    form.append(&binding_ui.layer_target_row);
    let action_fields = binding_ui
        .core_fields()
        .adaptive_fields(&binding_ui.action_picker);
    form.append(&action_fields);
    form.append(&binding_ui.feature_editor.root);
    form.append(&*binding_ui.plugin_editor);
    let options_heading = inspector_heading("Options");
    binding_ui
        .return_toggle
        .bind_property("visible", &options_heading, "visible")
        .sync_create()
        .build();
    form.append(&options_heading);
    form.append(&binding_ui.return_toggle);
    form.append(&binding_ui.return_row);
    let binding_buttons = GtkBox::new(Orientation::Horizontal, 8);
    let test_action = binding_tool(
        "media-playback-start-symbolic",
        "Test action",
        "Runs this action now. Saving a binding never runs it.",
    );
    let binding_actions = GtkBox::new(Orientation::Vertical, 8);
    binding_actions.add_css_class("inspector-actions");
    binding_actions.append(&save_binding);
    binding_actions.append(&test_action);
    binding_actions.append(&remove_binding);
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
    let artwork_content = GtkBox::new(Orientation::Vertical, 12);
    let target_picker = add_artwork_controls(&artwork_content, &window, &artwork);
    feature_runtime.attach_appearance_targets(&target_picker);
    let text_editor = button_text_editor::ButtonTextEditor::new(&artwork);
    *artwork.text_editor.borrow_mut() = Rc::downgrade(&text_editor);
    text_editor.follow_page_label(&feature_runtime.indicator);
    text_editor.attach_image_controls(&window);
    let appearance = GtkBox::new(Orientation::Vertical, 4);
    appearance.add_css_class("appearance-section");
    // Keys are styled from their right-click menu and dials have no artwork,
    // so only the touch strip and its sections (or the information window)
    // show this section.
    appearance.set_visible(false);
    appearance.append(&gtk::Separator::new(Orientation::Horizontal));
    let appearance_heading = inspector_heading("Appearance");
    appearance_heading.set_hexpand(true);
    let appearance_tools = GtkBox::new(Orientation::Horizontal, 12);
    appearance_tools.append(&appearance_heading);
    appearance.append(&appearance_tools);
    let editor = Rc::downgrade(&text_editor);
    let appearance_weak = appearance.downgrade();
    let selector_row_weak = selector_row.downgrade();
    let feature_editor = binding_ui.feature_editor.clone();
    // The initial control is a key.
    feature_editor.set_pickers_hidden(true);
    binding_ui
        .control_picker
        .connect_selected_notify(move |picker| {
            if let Some(row) = selector_row_weak.upgrade() {
                // A key takes its action from the catalog; the information
                // window (4) and the keypad background (5) take none.
                row.set_visible(!matches!(picker.selected(), 0 | 4 | 5));
            }
            feature_editor.set_pickers_hidden(picker.selected() == 0);
            if let Some(editor) = editor.upgrade() {
                editor.set_control_available(picker.selected() == 0);
            }
            if let Some(appearance) = appearance_weak.upgrade() {
                // Only the touch strip and its sections, the information
                // window or the keypad background have artwork to set here.
                appearance.set_visible(matches!(picker.selected(), 2 | 4 | 5));
            }
        });
    let window_model = layers.borrow().model().has_info_window();
    let background_model = layers.borrow().model().has_keypad_background();
    let artwork_section = gtk::Expander::new(Some(if window_model {
        "Window picture"
    } else if background_model {
        "Background picture"
    } else {
        "Artwork and touch zones"
    }));
    artwork_section.set_child(Some(&artwork_content));
    appearance.append(&artwork_section);
    form.append(&appearance);
    let layer_hint = Label::new(Some(if window_model {
        "Each keypad page has its own window picture and live information."
    } else if background_model {
        "Each keypad page has its own background, shown behind every key without a picture of its own."
    } else {
        "Touchscreen pages belong to the profile, independently of keypad pages and folders."
    }));
    layer_hint.add_css_class("muted");
    layer_hint.set_xalign(0.0);
    layer_hint.set_wrap(true);
    layer_hint.set_max_width_chars(32);
    artwork_content.append(&layer_hint);
    {
        let ui = binding_ui.clone();
        let layers = layers.clone();
        let runtime = feature_runtime.clone();
        test_action.connect_clicked(move |_| {
            match ui
                .binding_from_widgets(&layers)
                .and_then(|binding| ui.page_return_from_widgets().map(|page| (binding, page)))
            {
                Ok(((layer, trigger, action), page_return)) => runtime.execute_with_return(
                    binding_identity(&layer, &trigger),
                    action,
                    page_return,
                ),
                Err(error) => ui.error(&error),
            }
        });
    }
    {
        let layers = layers.clone();
        let runtime = feature_runtime.clone();
        let ui = binding_ui.clone();
        let artwork = artwork.clone();
        let updating_layers = updating_layers.clone();
        layer_picker.connect_selected_notify(move |picker| {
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
    {
        let layers = layers.clone();
        let name = layer_name.clone();
        let model = layer_model.clone();
        let picker = layer_picker.clone();
        let runtime = feature_runtime.clone();
        let ui = binding_ui.clone();
        let artwork = artwork.clone();
        let updating_layers = updating_layers.clone();
        let dialogs = [new_dialog.downgrade(), edit_dialog.downgrade()];
        create_layer.connect_clicked(move |_| {
            let value = name.text().to_string();
            let trimmed = value.trim().to_owned();
            let result = layers.borrow_mut().create(&value);
            if let Err(error) = result {
                let message = if layers.borrow().names().contains(&trimmed) {
                    format!("A profile named {trimmed} already exists.")
                } else if error.to_string().contains("limit") {
                    "Profile limit reached. Delete a profile to create another.".to_owned()
                } else {
                    format!("Could not create profile: {error}")
                };
                creation_error.set_text(&message);
                creation_error.set_visible(true);
                ui::feedback(&creation_error, true);
                runtime.report(&message, true);
            } else {
                name.set_text("");
                creation_error.set_visible(false);
                let names = layers.borrow().names();
                // Keep picker indices aligned with LayerStore's sorted names.
                updating_layers.set(true);
                replace_string_list(&model, &names);
                ui.refresh_layer_targets(&names);
                let index = layer_index(&layers, &trimmed);
                picker.set_selected(index);
                updating_layers.set(false);
                runtime.cancel_key_holds();
                if let Some(snapshot) = select_layer(&layers, index as usize) {
                    runtime.save_profile(snapshot);
                    runtime.edit_profile(&trimmed);
                }
                ui.load_selected_binding(&layers);
                ui.refresh_summaries(&layers);
                artwork.refresh(false);
                name.set_text("");
                // Creation returns to editing the new profile.
                if let [Some(new), Some(edit)] = dialogs.each_ref().map(|dialog| dialog.upgrade()) {
                    new.close();
                    edit.present();
                }
            }
        });
    }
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
    {
        let ui = binding_ui.clone();
        ui.action_picker
            .clone()
            .connect_selected_notify(move |_| ui.update_action_visibility());
    }
    {
        let layers = layers.clone();
        let runtime = feature_runtime.clone();
        let ui = binding_ui.clone();
        let artwork = artwork.clone();
        save_binding.connect_clicked(move |_| {
            match ui
                .binding_from_widgets(&layers)
                .and_then(|binding| ui.page_return_from_widgets().map(|page| (binding, page)))
                .and_then(|(binding, page)| {
                    ui.info_from_widgets().map(|info| (binding, page, info))
                }) {
                Ok(((layer, trigger, action), page_return, info)) => {
                    if matches!(
                        &info,
                        Some(sdeck_plus::layers::DisplayBinding::Source(
                            sdeck_plus::info::InfoSource::Weather
                        ))
                    ) {
                        let saved = sdeck_plus::info::save_location(
                            layers.borrow().root(),
                            &ui.info_location.text(),
                        );
                        if let Err(error) = saved {
                            ui.error(&format!("Could not save weather location: {error}"));
                            return;
                        }
                    }
                    let snapshot = {
                        let mut store = layers.borrow_mut();
                        // Sounds and files are kept as app-owned links, never as the real path.
                        let root = store.root().to_path_buf();
                        // The information window runs nothing but keeps its own entry; a key or dial that
                        // only shows information has no action.
                        let no_action =
                            action == Action::None && info.is_some() && trigger != Trigger::Window;
                        let action = sdeck_plus::asset_links::link_action(&root, action);
                        action
                            .and_then(|action| {
                                if no_action {
                                    store.unbind_action(&layer, &trigger).map(|_| ())
                                } else {
                                    store.bind(&layer, trigger.clone(), action).map(|_| ())
                                }
                            })
                            .and_then(|_| store.set_return(&layer, &trigger, page_return))
                            .and_then(|_| store.set_display(&layer, &trigger, info))
                            .map(|_| store.clone())
                    };
                    match snapshot {
                        Ok(snapshot) => {
                            ui.mark_clean();
                            if runtime.save_binding(snapshot) {
                                ui.status.set_text("Binding updated; saving to disk…");
                            } else {
                                ui.error("Could not save binding: saving worker is unavailable.");
                            }
                            ui.refresh_summaries(&layers);
                            artwork.refresh(true);
                        }
                        Err(error) => ui.error(&format!("Could not save binding: {error}")),
                    }
                }
                Err(error) => ui.error(&error),
            }
        });
    }
    {
        let layers = layers.clone();
        let runtime = feature_runtime.clone();
        let ui = binding_ui.clone();
        let artwork = artwork.clone();
        let toast = toast.clone();
        remove_binding.connect_clicked(move |_| match ui.selected_layer_and_control(&layers) {
            // The keypad background's only configuration is its picture, on
            // the shown page like Image… and Clear.
            Ok((_, ControlKind::Background, _)) => {
                let page = layers.borrow().active().to_owned();
                remove_keypad_background(&artwork, &ui, &toast, &page);
            }
            Ok((layer, control, number)) => {
                // The whole control goes, whichever of its events is selected.
                let result = {
                    let mut store = layers.borrow_mut();
                    store
                        .unbind_control(&layer, control, number)
                        .map(|removed| (removed, store.clone()))
                };
                match result {
                    Ok((removed, snapshot)) if !removed.is_empty() => {
                        runtime.persist(snapshot);
                        ui.clear_action_fields();
                        ui.mark_clean();
                        // Only the toast confirms the removal. Clearing the fields may have
                        // recorded "Unsaved changes." here: the status is left empty.
                        ui.status.set_text("");
                        ui::clear_feedback(&ui.status);
                        ui.refresh_summaries(&layers);
                        artwork.refresh(true);
                        toast.show_with_action(
                            "Control configuration removed.",
                            "Undo",
                            undo_removal(removed, &layers, &runtime, &ui, &artwork),
                        );
                    }
                    Ok(_) => ui.report("No binding exists for that control.", false),
                    Err(error) => ui.error(&format!("Could not remove binding: {error}")),
                }
            }
            Err(error) => ui.error(&error),
        });
    }
    let feedback = GtkBox::new(Orientation::Horizontal, 8);
    feature_runtime.status.set_hexpand(true);
    feedback.append(&feature_runtime.status);
    feedback.append(&feature_runtime.timer_status);
    root.append(&feedback);
    feedback.set_visible(false);
    for changing in [&feature_runtime.status, &feature_runtime.timer_status] {
        let feedback = feedback.downgrade();
        let status = feature_runtime.status.clone();
        let timer = feature_runtime.timer_status.clone();
        changing.connect_visible_notify(move |_| {
            if let Some(feedback) = feedback.upgrade() {
                feedback.set_visible(status.get_visible() || timer.get_visible());
            }
        });
    }

    // Library, canvas and inspector side by side, so actions drag straight onto the deck.
    // The side panels keep their width at every window size; the canvas takes the rest and
    // its preview shrinks to fit.
    let body = GtkBox::new(Orientation::Horizontal, 0);
    body.set_vexpand(true);
    body.add_css_class("configuration-grid");
    let sidebar = GtkBox::new(Orientation::Vertical, 0);
    sidebar.set_hexpand(false);
    sidebar.add_css_class("settings-sidebar");
    // The chassis is built from the shown model's layout and rebuilt inside its
    // card when the model changes; see ui/preview.rs.
    let preview = preview::PreviewView::new(
        &binding_ui,
        &layers,
        &artwork,
        &target_picker,
        &settings_heading,
    );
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
    form.set_margin_end(16);
    // Let GTK allocate all remaining height to the form, keeping its actions fixed. The form
    // scrolls vertically only: sideways it always shows whole.
    let settings_scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vscrollbar_policy(gtk::PolicyType::Automatic)
        .vexpand(true)
        .hexpand(true)
        .child(&form)
        .build();
    settings_scroll.add_css_class("settings-scroll");
    settings_card.append(&settings_scroll);
    settings_card.append(&binding_actions);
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
    {
        let wiring = PreviewWiring {
            ui: binding_ui.clone(),
            layers: layers.clone(),
            artwork: artwork.clone(),
            runtime: feature_runtime.clone(),
            text_editor: text_editor.clone(),
            root: shell.downgrade(),
            heading: settings_heading.clone(),
            save: save_binding.clone(),
            target_picker: target_picker.clone(),
            actions_page,
            dials_page,
            catalog: action_catalog::CatalogMemory::default(),
        };
        wiring.connect(&preview);
    }
    let binding_page = GtkBox::new(Orientation::Vertical, 12);
    binding_page.set_margin_end(LIBRARY_GUTTER);
    binding_page.append(&ui::helper(
        "Options saved with the selected control's binding. Use Save binding to apply them.",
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
    let inspector = stable_width::StableWidth::fixed(&settings_card, INSPECTOR_WIDTH);
    inspector.set_vexpand(true);
    body.append(&sidebar);
    body.append(&workspace);
    body.append(&inspector);
    // The panels never pan or scroll as a whole: panning cut the side panels at the window
    // edges (L-sidebars). Without scrollbars this frame's minimum is the panels' minimum, so
    // the window cannot get smaller than the library, the shrunk preview and the inspector.
    let content_scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vscrollbar_policy(gtk::PolicyType::Never)
        .hexpand(true)
        .vexpand(true)
        .child(&body)
        .build();
    content_scroll.add_css_class("content-scroll");
    let content_column = GtkBox::new(Orientation::Vertical, 0);
    content_column.set_hexpand(true);
    content_column.set_vexpand(true);
    content_column.append(&content_scroll);
    feature_runtime.attach_profile_content(&content_column);
    root.set_vexpand(true);
    root.append(feature_runtime.profile_tabs());

    // All thirteen pictures are registered independently of the shared editor.
    // A session whose device is not there has nothing to send yet.
    artwork.refresh_with(false, send_initial);
    Body {
        root,
        binding_status: binding_ui.status.clone(),
        touch_status: preview.touch_status().clone(),
        preview,
        feature_runtime,
        organization_writes: vec![create_layer],
        #[cfg(test)]
        content_scroll,
        _text_editor: text_editor,
        #[cfg(test)]
        layer_picker,
        #[cfg(test)]
        binding_ui,
        #[cfg(test)]
        obs_menu,
        #[cfg(test)]
        artwork_section,
        #[cfg(test)]
        target_picker,
    }
}

/// One running total per dial of the widest supported model.
fn dial_totals() -> RefCell<Vec<i64>> {
    let dials = sdeck_plus::device_model::DeviceModel::supported()
        .map(|model| usize::from(model.dials))
        .max()
        .unwrap_or_default();
    RefCell::new(vec![0; dials])
}

/// The toast's Undo for a Remove. It puts `removed` back once, into the profiles and pages
/// that owned it, whatever is selected by then; restoring never overwrites a later edit.
/// Dropping it, when its toast closes or another message replaces it, releases the bindings.
fn undo_removal(
    removed: Vec<RemovedBinding>,
    layers: &Rc<RefCell<LayerStore>>,
    runtime: &feature_runtime::FeatureRuntime,
    ui: &BindingUi,
    artwork: &ArtworkUi,
) -> Rc<dyn Fn()> {
    let pending = Cell::new(Some(removed));
    let (layers, runtime, ui, artwork) =
        (layers.clone(), runtime.clone(), ui.clone(), artwork.clone());
    Rc::new(move || {
        let Some(removed) = pending.take() else {
            return;
        };
        let snapshot = {
            let mut store = layers.borrow_mut();
            store.restore_removed(&removed).map(|_| store.clone())
        };
        match snapshot {
            Ok(snapshot) => {
                let saving = runtime.save_binding(snapshot);
                ui.load_selected_binding(&layers);
                ui.refresh_summaries(&layers);
                artwork.refresh(true);
                if saving {
                    ui.status.set_text("Binding restored; saving to disk…");
                } else {
                    ui.error("Could not save binding: saving worker is unavailable.");
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                // The removal can no longer be undone safely; keep the user's edits.
                ui.error("Cannot undo: this control was changed after it was removed.");
            }
            Err(error) => {
                // Restoring checks against the current configuration (a deleted page, say):
                // the same Undo would fail again, so it is not offered twice.
                ui.error(&format!("Could not restore binding: {error}"));
            }
        }
    })
}

/// Remove the keypad background of keypad page `layer` (the Stream Deck
/// Classic's), with the toast's Undo, which puts the same picture back once
/// unless the page got another background since.
fn remove_keypad_background(artwork: &ArtworkUi, ui: &BindingUi, toast: &ui::Toast, layer: &str) {
    let target = ArtworkTarget::TouchStripBackground;
    let owner = artwork
        .layers
        .borrow()
        .artwork_owner(layer, target)
        .to_owned();
    let removed = {
        let mut store = artwork.store.borrow_mut();
        let Some(store) = store.as_mut() else {
            ui.error("Artwork storage is unavailable; repair it and restart.");
            return;
        };
        let Some(path) = store.assigned_path_in_layer(&owner, target) else {
            ui.report("This page has no background.", false);
            return;
        };
        // The picture's bytes are kept for Undo: clearing deletes the asset.
        std::fs::read(&path)
            .map_err(|error| error.to_string())
            .and_then(|bytes| {
                store
                    .clear_in_layer(&owner, target)
                    .map(|()| bytes)
                    .map_err(|error| error.to_string())
            })
            .map(|bytes| {
                let extension = path
                    .extension()
                    .and_then(|extension| extension.to_str())
                    .unwrap_or_default()
                    .to_owned();
                (bytes, extension)
            })
    };
    match removed {
        Ok((bytes, extension)) => {
            artwork.refresh(true);
            ui.status.set_text("");
            let pending = Cell::new(Some((bytes, extension)));
            let (artwork, ui) = (artwork.clone(), ui.clone());
            toast.show_with_action(
                "Background removed.",
                "Undo",
                Rc::new(move || {
                    let Some((bytes, extension)) = pending.take() else {
                        return;
                    };
                    let restored = {
                        let mut store = artwork.store.borrow_mut();
                        match store.as_mut() {
                            None => Err("Artwork storage is unavailable.".to_owned()),
                            // Undo never replaces a background chosen since.
                            Some(store)
                                if store.assigned_path_in_layer(&owner, target).is_some() =>
                            {
                                Err(
                                    "Cannot undo: the background was changed after it was removed."
                                        .to_owned(),
                                )
                            }
                            Some(_) if !artwork.layers.borrow().has_configuration_owner(&owner) => {
                                Err(
                                    "Could not restore the background: its page no longer exists."
                                        .to_owned(),
                                )
                            }
                            Some(store) => store
                                .assign_bytes_in_layer(&owner, target, &bytes, &extension)
                                .map(|_| ())
                                .map_err(|error| {
                                    format!("Could not restore the background: {error}")
                                }),
                        }
                    };
                    match restored {
                        Ok(()) => {
                            artwork.refresh(true);
                            ui.report("Background restored.", false);
                        }
                        Err(error) => ui.error(&error),
                    }
                }),
            );
        }
        Err(error) => ui.error(&format!("Could not remove the background: {error}")),
    }
}

/// What a model's events are applied to: its editor, the preview that mirrors
/// the device, and the window's connection labels.
struct EventSurface {
    status: Label,
    connection_detail: Label,
    toast: ui::Toast,
    binding_status: Label,
    feature_runtime: feature_runtime::FeatureRuntime,
    preview: Rc<preview::PreviewView>,
    touch_status: Label,
    artwork: ArtworkUi,
    organization_writes: Vec<Button>,
    ticks: RefCell<Vec<i64>>,
}

impl EventSurface {
    fn new(header: (&Label, &Label), toast: &ui::Toast, body: &Body, artwork: &ArtworkUi) -> Self {
        Self {
            status: header.0.clone(),
            connection_detail: header.1.clone(),
            toast: toast.clone(),
            binding_status: body.binding_status.clone(),
            feature_runtime: body.feature_runtime.clone(),
            preview: body.preview.clone(),
            touch_status: body.touch_status.clone(),
            artwork: artwork.clone(),
            organization_writes: body.organization_writes.clone(),
            ticks: dial_totals(),
        }
    }

    /// Apply a batch: focus changes first, so everything after them already
    /// sees the focused application.
    fn apply_all(&self, events: Vec<MonitorEvent>, accepts_input: bool) {
        for event in &events {
            if let MonitorEvent::ApplicationFocus(result) = event {
                self.feature_runtime.focus_changed(result.clone());
            }
        }
        for event in events {
            self.apply(event, accepts_input);
        }
    }

    /// One event, except focus (see [`Self::apply_all`]). Connection reports
    /// are only handled here for a window that serves a single model; the
    /// session registry handles them itself.
    fn apply(&self, message: MonitorEvent, accepts_input: bool) {
        let Self {
            status,
            connection_detail,
            toast,
            binding_status,
            feature_runtime,
            preview,
            touch_status,
            artwork,
            organization_writes,
            ticks,
        } = self;
        match message {
            MonitorEvent::ApplicationFocus(_) => {}
            MonitorEvent::Heartbeat => {}
            MonitorEvent::ActionDispatched => {
                feature_runtime.sync_info_from(&artwork.layers.borrow());
            }
            MonitorEvent::ConfigurationExportResult { path, result } => {
                let failed = result.is_err();
                feature_runtime.complete_configuration_export(&path, result);
                toast.show(&feature_runtime.status.text(), failed);
            }
            MonitorEvent::ConfigurationImportResult { root, result } => {
                let imported = feature_runtime.complete_configuration_import(&root, result);
                if imported {
                    for button in organization_writes {
                        button.set_sensitive(true);
                    }
                }
                toast.show(&feature_runtime.status.text(), !imported);
            }
            MonitorEvent::KeySwapResult {
                layer,
                first,
                second,
                result,
            } => {
                feature_runtime.complete_key_swap(&layer, first, second, result);
            }
            MonitorEvent::SectionMergeResult {
                layer,
                first,
                last,
                result,
            } => {
                feature_runtime.complete_section_merge(&layer, first, last, result);
            }
            MonitorEvent::Connection(state) => {
                if !state.is_connected() {
                    feature_runtime.cancel_key_holds();
                }
                let connected = show_connection_state(status, connection_detail, &state, None);
                if connected {
                    artwork.refresh(true);
                }
            }
            MonitorEvent::Input { event, .. } => {
                if accepts_input {
                    feature_runtime.execute_input(&event);
                }
                match event {
                    protocol::Event::Key { index, pressed } => {
                        if let Some(label) = preview.key_label(index) {
                            label.set_text(&format!(
                                "KEY {} · {}",
                                index + 1,
                                if pressed { "PRESSED" } else { "IDLE" }
                            ));
                            set_active(&label, pressed);
                        }
                        // A touch button is reported as an index after the keys.
                        let widget = match preview.model().touch_button_at(index) {
                            Some(number) => preview.control(ControlRef::TouchButton(number)),
                            None => control_at(preview, ControlRef::Key, index),
                        };
                        if let Some(widget) = widget {
                            set_pressed(&widget, pressed);
                        }
                    }
                    protocol::Event::EncoderButton { index, pressed } => {
                        if let Some(label) = preview.dial_label(index) {
                            label.set_text(&format!(
                                "DIAL {}\n{} · {} ticks",
                                index + 1,
                                if pressed { "PRESSED" } else { "IDLE" },
                                ticks.borrow().get(index).copied().unwrap_or_default()
                            ));
                            set_active(&label, pressed);
                        }
                        if let Some(widget) = control_at(preview, ControlRef::Dial, index) {
                            set_pressed(&widget, pressed);
                        }
                    }
                    protocol::Event::Rotation {
                        index,
                        ticks: delta,
                    } => {
                        let mut totals = ticks.borrow_mut();
                        let total = totals.get_mut(index).map(|total| {
                            *total += i64::from(delta);
                            *total
                        });
                        if let Some(label) = preview.dial_label(index) {
                            label.set_text(&format!(
                                "DIAL {}\n{} ticks · {delta:+}",
                                index + 1,
                                total.unwrap_or_default()
                            ));
                        }
                        if let Some(widget) = control_at(preview, ControlRef::Dial, index) {
                            flash(&widget, "control-rotated");
                        }
                    }
                    protocol::Event::TouchTap { x, y } => {
                        touch_status.set_text(&format!("TAP     ·     X {x}   /   Y {y}"));
                        flash_zones_in(
                            preview.model().zone_px().0,
                            &preview.zone_widgets(),
                            &active_merges(&artwork.layers),
                            x,
                            x,
                        );
                    }
                    protocol::Event::TouchPress { x, y } => {
                        touch_status.set_text(&format!("PRESS & HOLD     ·     X {x}   /   Y {y}"));
                        flash_zones_in(
                            preview.model().zone_px().0,
                            &preview.zone_widgets(),
                            &active_merges(&artwork.layers),
                            x,
                            x,
                        );
                    }
                    protocol::Event::TouchFlick {
                        start_x,
                        start_y,
                        end_x,
                        end_y,
                    } => {
                        touch_status.set_text(&format!(
                            "FLICK     ·     ({start_x}, {start_y})  →  ({end_x}, {end_y})"
                        ));
                        flash_zones_in(
                            preview.model().zone_px().0,
                            &preview.zone_widgets(),
                            &active_merges(&artwork.layers),
                            start_x.min(end_x),
                            start_x.max(end_x),
                        );
                    }
                }
            }
            MonitorEvent::ArtworkResult { target, result, .. } => match result {
                Ok(()) => {}
                Err(error) => {
                    connection_detail.set_text(&format!(
                        "Artwork update failed for {target:?} (local assignment retained): {error}",
                    ));
                }
            },
            MonitorEvent::DeviceResult { action, result, .. } => match result {
                Ok(()) => {
                    feature_runtime.report(&format!("Device: {} applied.", action.summary()), false)
                }
                Err(error) => feature_runtime.report(
                    &format!("Device: {} failed: {error}", action.summary()),
                    true,
                ),
            },
            MonitorEvent::AppEvent { name } => feature_runtime.report(&name, false),
            MonitorEvent::Info { source, value } => artwork.update_info(source, value),
            MonitorEvent::PluginValue {
                layer,
                target,
                binding,
                result,
            } => artwork.update_plugin_value(layer, target, binding, result),
            MonitorEvent::PluginFinished { plugin_id } => artwork.plugin_finished(&plugin_id),
            MonitorEvent::StepFinished { step, result } => {
                feature_runtime.step_finished(step, result);
            }
            MonitorEvent::BindingSaveResult(result) => {
                let (message, failed) = match result {
                    Ok(()) => ("Binding saved successfully.".to_owned(), false),
                    Err(error) => (format!("Could not save binding: {error}"), true),
                };
                binding_status.set_text(&message);
                ui::feedback(binding_status, failed);
                toast.show(&message, failed);
            }
            MonitorEvent::ProfileSaveResult(result) => {
                let (message, failed) = match result {
                    Ok(()) => ("Profile saved successfully.".to_owned(), false),
                    Err(error) => (format!("Could not save profile: {error}"), true),
                };
                feature_runtime.report_profile_save(&message, failed);
                toast.show(&message, failed);
            }
            MonitorEvent::LayerError(error) => {
                connection_detail.set_text(&error);
                feature_runtime.report(&error, true);
            }
        }
    }
}

/// [`EventSurface`] polling for a window whose model never changes.
#[cfg(test)]
fn start_event_updates(
    widgets: MonitorWidgets,
    receiver: mpsc::Receiver<MonitorEvent>,
    _layers: Rc<RefCell<LayerStore>>,
    artwork: ArtworkUi,
    _layer_sender: mpsc::Sender<LayerCommand>,
    _app_event_sender: mpsc::Sender<MonitorEvent>,
) -> glib::SourceId {
    // The tests' first-model snapshots must not keep the first preview alive.
    let widgets = {
        let mut widgets = widgets;
        widgets.key_labels.clear();
        widgets.encoder_labels.clear();
        widgets.key_widgets.clear();
        widgets.encoder_widgets.clear();
        widgets.zone_widgets.clear();
        widgets
    };
    let surface = EventSurface {
        status: widgets.status.clone(),
        connection_detail: widgets.connection_detail.clone(),
        toast: widgets.toast.clone(),
        binding_status: widgets.binding_status.clone(),
        feature_runtime: widgets.feature_runtime.clone(),
        preview: widgets.preview.clone(),
        touch_status: widgets.touch_status.clone(),
        artwork,
        organization_writes: widgets.organization_writes.clone(),
        ticks: dial_totals(),
    };
    glib::timeout_add_local(Duration::from_millis(40), move || {
        // The widgets live as long as the polling does.
        let _ = &widgets;
        surface.apply_all(receiver.try_iter().collect(), true);
        surface.feature_runtime.poll_key_holds();
        glib::ControlFlow::Continue
    })
}

#[derive(Clone)]
struct BindingUi {
    layer_picker: gtk::DropDown,
    layer_model: gtk::StringList,
    control_picker: gtk::DropDown,
    control_number_picker: gtk::DropDown,
    control_number_model: gtk::StringList,
    event_picker: gtk::DropDown,
    event_model: gtk::StringList,
    action_picker: gtk::DropDown,
    layer_target_picker: gtk::DropDown,
    layer_target_model: gtk::StringList,
    text_entry: Entry,
    application_entry: Entry,
    args_view: TextView,
    super_mod: gtk::ToggleButton,
    shift_mod: gtk::ToggleButton,
    ctrl_mod: gtk::ToggleButton,
    alt_mod: gtk::ToggleButton,
    status: Label,
    control_number_row: GtkBox,
    layer_target_row: GtkBox,
    text_row: GtkBox,
    application_row: GtkBox,
    args_row: GtkBox,
    modifier_row: GtkBox,
    feature_editor: feature_editor::FeatureEditor,
    /// The session's view of installed plugins and the form for their actions.
    plugins: plugin_ui::PluginHub,
    plugin_editor: plugin_ui::PluginEditor,
    action_guidance: Label,
    hold_toggle: CheckButton,
    hold_reset: Rc<Cell<bool>>,
    return_toggle: CheckButton,
    return_target: gtk::DropDown,
    return_model: gtk::StringList,
    return_seconds: Entry,
    return_row: GtkBox,
    info_toggle: CheckButton,
    info_kind: gtk::DropDown,
    info_source: gtk::DropDown,
    info_source_row: GtkBox,
    info_location: Entry,
    info_row: GtkBox,
    info_location_row: GtkBox,
    info_plugin_editor: plugin_ui::PluginEditor,
    /// The OBS audio source both OBS information types choose from (never typed).
    info_obs: feature_runtime::obs_sources::ObsSourcePicker,
    /// The model the preview shows; the slots below follow it.
    model: Rc<Cell<&'static sdeck_plus::device_model::DeviceModel>>,
    // The keys, then the touch strip, then the dials (`summary` finds one by control).
    summaries: preview::ModelSlots<Label>,
    /// Short assigned-action captions drawn under the preview dials.
    dial_legends: preview::ModelSlots<Label>,
    /// The caption's action icon, drawn on each preview knob (preview-only).
    dial_icons: preview::ModelSlots<gtk::DrawingArea>,
    /// Swipe, tap and hold badges in the preview strip's header line.
    gesture_badges: GtkBox,
    shortcut_preview: Label,
    inspector_icon: gtk::DrawingArea,
    inspector_summary: Label,
    /// Fingerprint of the editor as last loaded or saved; `None` until the first load.
    baseline: std::rc::Rc<RefCell<Option<String>>>,
    /// Where results and errors show: the editor has no inline message line.
    toast: ui::Toast,
}

impl BindingUi {
    #[allow(clippy::too_many_arguments)]
    fn new(
        layer_picker: gtk::DropDown,
        layer_model: gtk::StringList,
        control_picker: gtk::DropDown,
        control_number_picker: gtk::DropDown,
        control_number_model: gtk::StringList,
        event_picker: gtk::DropDown,
        event_model: gtk::StringList,
        action_picker: gtk::DropDown,
        layer_target_picker: gtk::DropDown,
        layer_target_model: gtk::StringList,
        text_entry: Entry,
        application_entry: Entry,
        args_view: TextView,
        super_mod: gtk::ToggleButton,
        shift_mod: gtk::ToggleButton,
        ctrl_mod: gtk::ToggleButton,
        alt_mod: gtk::ToggleButton,
        status: Label,
        control_number_row: GtkBox,
        layer_target_row: GtkBox,
        text_row: GtkBox,
        application_row: GtkBox,
        args_row: GtkBox,
        modifier_row: GtkBox,
        toast: ui::Toast,
    ) -> Self {
        // The closed button names the chosen More action instead of "•••";
        // menu rows keep one icon per action type.
        let more_icon = Rc::new(Cell::new(BindingIcon::More));
        let closed_more = more_icon.clone();
        binding_icon::icon_dropdown_with(
            &action_picker,
            Rc::new(move |position| match position {
                5 => closed_more.get(),
                _ => BindingIcon::for_action_type(position),
            }),
            Rc::new(BindingIcon::for_action_type),
        );
        status.connect_label_notify(ui::clear_feedback);
        let action_guidance = ui::helper("");
        shortcut_reference::connect(&action_guidance);
        let return_toggle = CheckButton::with_label("Return to a page afterwards");
        return_toggle.set_tooltip_text(Some(
            "After this action runs, move once to the page you choose.",
        ));
        let return_model = gtk::StringList::new(&[]);
        let return_target = gtk::DropDown::new(Some(return_model.clone()), gtk::Expression::NONE);
        bound_layer_picker(&return_target);
        let return_seconds = Entry::builder()
            .text("60")
            .placeholder_text("90")
            .width_chars(8)
            .build();
        let return_row = GtkBox::new(Orientation::Vertical, 12);
        return_row.append(&labeled(
            "Return to (profile, folder or page)",
            &return_target,
        ));
        return_row.append(&labeled(
            "After how many seconds (1–86400)",
            &return_seconds,
        ));
        return_row.set_visible(false);
        let row = return_row.clone();
        return_toggle.connect_toggled(move |toggle| row.set_visible(toggle.is_active()));
        let plugins = plugin_ui::PluginHub::default();
        let info_toggle = CheckButton::with_label("Show live information on the key");
        // The caption wraps so the narrow catalog column is not pinned by its width.
        if let Some(label) = descendant_label(info_toggle.upcast_ref()) {
            label.set_wrap(true);
            label.set_xalign(0.0);
        }
        // `set_model` names the controls of the model the editor describes.
        info_toggle.set_tooltip_text(Some(&info_tooltip(&sdeck_plus::device_model::PLUS)));
        let labels: Vec<&str> = sdeck_plus::info::InfoSource::ALL
            .iter()
            .map(|source| source.label())
            .collect();
        let info_kind = gtk::DropDown::from_strings(&[
            "Built-in information",
            "Plugin display value",
            "OBS audio signal meter",
            "OBS source volume",
        ]);
        let info_source = gtk::DropDown::from_strings(&labels);
        let info_source_row = labeled("Information to show", &info_source);
        let info_location = Entry::builder()
            .placeholder_text("Madrid or 40.4,-3.7")
            .hexpand(true)
            .build();
        let info_location_row = labeled(
            "Weather location (city or latitude,longitude)",
            &info_location,
        );
        info_location_row.set_visible(false);
        let info_plugin_editor = plugin_ui::PluginEditor::new_information(&plugins);
        let info_obs = feature_runtime::obs_sources::ObsSourcePicker::new();
        let info_row = GtkBox::new(Orientation::Vertical, 12);
        info_row.append(&labeled("Information type", &info_kind));
        info_row.append(&info_source_row);
        info_row.append(&info_location_row);
        info_row.append(&*info_plugin_editor);
        info_row.append(info_obs.row());
        info_row.set_visible(false);
        let refresh_info = {
            let toggle = info_toggle.clone();
            let kind = info_kind.clone();
            let source = info_source.clone();
            let source_row = info_source_row.clone();
            let row = info_row.clone();
            let location = info_location_row.clone();
            let plugin = info_plugin_editor.clone();
            let obs = info_obs.row().clone();
            move || {
                let on = toggle.is_active() && toggle.get_visible();
                row.set_visible(on);
                let selected = kind.selected();
                source_row.set_visible(on && selected == 0);
                location.set_visible(
                    on && selected == 0
                        && sdeck_plus::info::InfoSource::ALL.get(source.selected() as usize)
                            == Some(&sdeck_plus::info::InfoSource::Weather),
                );
                plugin.set_visible(on && selected == 1);
                // The meter and the volume choose their source from the same dropdown.
                obs.set_visible(on && matches!(selected, 2 | 3));
            }
        };
        let refresh = refresh_info.clone();
        info_toggle.connect_toggled(move |_| refresh());
        let refresh = refresh_info.clone();
        info_source.connect_selected_notify(move |_| refresh());
        info_kind.connect_selected_notify(move |_| refresh_info());
        let shortcut_preview = Label::new(None);
        shortcut_preview.add_css_class("muted");
        shortcut_preview.set_xalign(0.0);
        shortcut_preview.set_visible(false);
        modifier_row.append(&shortcut_preview);
        let ui = Self {
            layer_picker,
            layer_model,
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
            status,
            control_number_row,
            layer_target_row,
            text_row,
            application_row,
            args_row,
            modifier_row,
            feature_editor: feature_editor::FeatureEditor::new(),
            plugin_editor: plugin_ui::PluginEditor::new(&plugins),
            plugins,
            action_guidance,
            hold_toggle: sdeck_plus::key_hold_editor::hold_toggle(),
            hold_reset: Rc::new(Cell::new(false)),
            return_toggle,
            return_target,
            return_model,
            return_seconds,
            return_row,
            info_toggle,
            info_kind,
            info_source,
            info_source_row,
            info_location,
            info_row,
            info_location_row,
            info_plugin_editor,
            info_obs,
            model: Rc::new(Cell::new(&sdeck_plus::device_model::PLUS)),
            summaries: preview::ModelSlots::new(
                (0..preview::widest(|model| {
                    model.keys() + 1 + model.dials + model.touch_buttons
                }))
                    .map(|_| {
                        let label = Label::new(None);
                        label.add_css_class("muted");
                        label.set_xalign(0.0);
                        label.set_ellipsize(gtk::pango::EllipsizeMode::End);
                        label.set_width_chars(10);
                        label.set_max_width_chars(12);
                        label.set_tooltip_text(Some(
                            "Assignments in the selected page. CW = clockwise; CCW = counterclockwise. Exact ticks are legacy overrides. Select an event for full action details.",
                        ));
                        label
                    })
                    .collect(),
                13,
            ),
            dial_legends: preview::ModelSlots::new(
                (0..preview::widest(|model| model.dials))
                    .map(|_| {
                        let label = Label::new(None);
                        label.add_css_class("dial-legend");
                        label.set_ellipsize(gtk::pango::EllipsizeMode::End);
                        label.set_max_width_chars(12);
                        label.set_visible(false);
                        label
                    })
                    .collect(),
                4,
            ),
            gesture_badges: {
                let row = GtkBox::new(Orientation::Horizontal, 4);
                row.add_css_class("gesture-badges");
                row.set_valign(gtk::Align::Center);
                row
            },
            dial_icons: preview::ModelSlots::new(
                (0..preview::widest(|model| model.dials))
                    .map(|_| {
                        let icon = binding_icon::binding_icon(BindingIcon::Generic);
                        icon.add_css_class("dial-icon");
                        icon.set_size_request(DIAL_ICON_SIZE, DIAL_ICON_SIZE);
                        icon.set_can_target(false);
                        icon.set_visible(false);
                        icon
                    })
                    .collect(),
                4,
            ),
            shortcut_preview,
            inspector_icon: binding_icon::binding_icon(BindingIcon::NoAction),
            inspector_summary: Label::new(None),
            baseline: std::rc::Rc::new(RefCell::new(None)),
            toast,
        };
        ui.inspector_icon.set_size_request(28, 28);
        ui.inspector_summary.add_css_class("muted");
        ui.inspector_summary.set_xalign(0.0);
        ui.inspector_summary
            .set_ellipsize(gtk::pango::EllipsizeMode::End);
        ui.inspector_summary
            .connect_label_notify(|label| label.set_tooltip_text(Some(&label.text())));
        ui.connect_dirty_tracking();
        let weak = ui.action_picker.downgrade();
        let hub = ui.plugins.clone();
        ui.plugins.on_change(move || {
            let Some(picker) = weak.upgrade() else {
                return false;
            };
            if !hub.plugins().is_empty() {
                add_plugin_row(&picker);
            }
            true
        });
        let picker = ui.action_picker.downgrade();
        ui.feature_editor.connect_icon_changed(move |icon| {
            let icon = icon.unwrap_or(BindingIcon::More);
            more_icon.set(icon);
            if let Some(picker) = picker.upgrade().filter(|picker| picker.selected() == 5) {
                binding_icon::set_closed_icon(&picker, icon);
            }
        });
        ui
    }

    /// Show a result in the toast: a success closes itself, a failure stays until dismissed.
    /// `status` keeps a copy as the editor's state; it is never shown in the window.
    fn report(&self, message: &str, failed: bool) {
        self.status.set_text(message);
        ui::feedback(&self.status, failed);
        self.toast.show(message, failed);
    }

    fn error(&self, message: &str) {
        self.report(message, true);
    }

    /// Make the summaries, dial captions and control numbers describe `model`.
    fn set_model(&self, model: &'static sdeck_plus::device_model::DeviceModel) {
        self.model.set(model);
        self.info_toggle
            .set_tooltip_text(Some(&info_tooltip(model)));
        self.summaries.set_shown(usize::from(
            model.keys() + 1 + model.dials + model.touch_buttons,
        ));
        self.dial_legends.set_shown(usize::from(model.dials));
        self.dial_icons.set_shown(usize::from(model.dials));
        // Slots of a wider model stay empty until a model uses them again.
        for label in self
            .dial_legends
            .all()
            .iter()
            .skip(usize::from(model.dials))
        {
            label.set_visible(false);
        }
        for icon in self.dial_icons.all().iter().skip(usize::from(model.dials)) {
            icon.set_visible(false);
        }
    }

    /// The summary label of `control` on the shown model.
    fn summary(&self, control: sdeck_plus::preview_layout::ControlRef) -> Option<&Label> {
        use sdeck_plus::preview_layout::ControlRef;
        let model = self.model.get();
        let keys = usize::from(model.keys());
        // Keys, the strip, the dials, then the touch buttons.
        let dials = usize::from(model.dials);
        let index = match control {
            ControlRef::Key(number) if model.is_valid_key(number) => usize::from(number) - 1,
            // The strip's slot describes the information window on a model with one.
            ControlRef::Strip if model.has_touch() => keys,
            ControlRef::Window if model.has_info_window() => keys,
            // The keypad background has no strip beside it to share the slot with.
            ControlRef::Background if model.has_keypad_background() => keys,
            ControlRef::Dial(number) if model.is_valid_dial(number) => keys + usize::from(number),
            ControlRef::TouchButton(number) if model.is_valid_touch_button(number) => {
                keys + dials + usize::from(number)
            }
            _ => return None,
        };
        self.summaries.get(index)
    }

    /// The preview control the editor is on, if the shown model has it.
    fn selected_control(&self) -> Option<sdeck_plus::preview_layout::ControlRef> {
        preview::control_of(self.control_kind(), self.control_number()?)
    }

    fn refresh_summaries(&self, layers: &RefCell<LayerStore>) {
        // Snapshot text before setting GTK properties, which can invoke callbacks.
        let texts = {
            let store = layers.borrow();
            let layer = dropdown_value(&self.layer_model, self.layer_picker.selected())
                .unwrap_or_else(|| store.active().to_owned());
            let model = self.model.get();
            let keys = usize::from(model.keys());
            let dials = usize::from(model.dials);
            let summaries = (0..keys + 1 + dials + usize::from(model.touch_buttons))
                .map(|index| {
                    let (control, number) = if index < keys {
                        (ControlKind::Button, index + 1)
                    } else if index == keys && model.has_info_window() {
                        (ControlKind::Window, 1)
                    } else if index == keys && model.has_keypad_background() {
                        (ControlKind::Background, 1)
                    } else if index == keys {
                        (ControlKind::Touch, 0)
                    } else if index <= keys + dials {
                        (ControlKind::Encoder, index - keys)
                    } else {
                        (ControlKind::TouchButton, index - keys - dials)
                    };
                    control_summary(&store, &layer, control, number as u8)
                })
                .collect::<Vec<_>>();
            let legends = model
                .dial_numbers()
                .map(|dial| {
                    sdeck_plus::binding_editor::dial_action(&store, &layer, dial).map(|action| {
                        (
                            sdeck_plus::binding_editor::dial_legend(&store, &layer, dial)
                                .unwrap_or_default(),
                            BindingIcon::for_saved_action(&action),
                        )
                    })
                })
                .collect::<Vec<_>>();
            let gestures = sdeck_plus::binding_editor::strip_gestures(&store, &layer);
            (summaries, legends, gestures)
        };
        let (texts, legends, gestures) = texts;
        while let Some(child) = self.gesture_badges.first_child() {
            self.gesture_badges.remove(&child);
        }
        for gesture in &gestures {
            self.gesture_badges.append(&binding_icon::gesture_badge(
                gesture.gesture.icon(),
                gesture.icon,
                &gesture.description(),
                gesture.default,
            ));
        }
        for (label, text) in self.summaries.iter().zip(texts) {
            label.set_text(&text.replace('\n', " · "));
            label.set_tooltip_text(Some(&text));
        }
        for ((label, icon), legend) in self.dial_legends.iter().zip(&self.dial_icons).zip(legends) {
            let text = legend.as_ref().map(|(text, _)| text.as_str());
            label.set_text(text.unwrap_or_default());
            label.set_tooltip_text(text);
            label.set_visible(legend.is_some());
            match legend
                .map(|(_, icon)| icon)
                .filter(|icon| icon.shown_on_controls())
            {
                Some(shown) => {
                    binding_icon::set_binding_icon(icon, shown);
                    icon.set_visible(true);
                }
                None => icon.set_visible(false),
            }
        }
    }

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
            1 => self
                .info_plugin_editor
                .display()
                .map(|display| match display {
                    sdeck_plus::plugins::PluginDisplay::Action(binding) => {
                        sdeck_plus::layers::DisplayBinding::Plugin(binding)
                    }
                    sdeck_plus::plugins::PluginDisplay::Value(binding) => {
                        sdeck_plus::layers::DisplayBinding::PluginValue(binding)
                    }
                })
                .map(Some),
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
        replace_string_list(&self.control_number_model, &numbers);
        self.control_number_row.set_visible(true);
        let events: Vec<String> = events_for_control(control)
            .into_iter()
            .map(event_label)
            .map(str::to_owned)
            .collect();
        replace_string_list(&self.event_model, &events);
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
                let number = number.ok_or_else(|| "Select a button number.".to_string())?;
                if !self.model.get().is_valid_key(number) {
                    return Err(format!(
                        "button number must be 1 through {}",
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
                let number = number.ok_or_else(|| "Select an encoder number.".to_string())?;
                if !self.model.get().is_valid_dial(number) {
                    return Err(format!(
                        "encoder number must be 1 through {}",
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
    }

    fn update_inspector_summary(&self) {
        let selected = self.action_picker.selected();
        let icon = if selected == 5 {
            self.feature_editor
                .selected_icon()
                .unwrap_or(BindingIcon::More)
        } else {
            BindingIcon::for_action_type(selected)
        };
        if self.inspector_icon.widget_name() != icon.id() {
            binding_icon::set_binding_icon(&self.inspector_icon, icon);
        }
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
        self.inspector_summary.set_text(&summary);
    }

    fn update_action_visibility(&self) {
        let kind = self.action_kind();
        self.update_inspector_summary();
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

    fn refresh_layer_targets(&self, names: &[String]) {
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
                .set_text("Choose the page's background under Appearance.");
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

    fn on_edited(&self) {
        self.update_shortcut_preview();
        if self.is_dirty() {
            self.status.set_text("Unsaved changes.");
            // Set after the text: any status change clears earlier feedback tones.
            self.status.add_css_class("feedback-warning");
        }
    }

    /// True when an editor field differs from the binding last loaded or saved.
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

    fn connect_dirty_tracking(&self) {
        let notify = {
            let ui = self.clone();
            move || ui.on_edited()
        };
        for entry in [
            &self.text_entry,
            &self.application_entry,
            &self.return_seconds,
            &self.info_location,
        ] {
            let notify = notify.clone();
            entry.connect_changed(move |_| notify());
        }
        for picker in [
            &self.action_picker,
            &self.layer_target_picker,
            &self.return_target,
            &self.info_source,
            &self.info_kind,
        ] {
            let notify = notify.clone();
            picker.connect_selected_notify(move |_| notify());
        }
        for toggle in [
            &self.super_mod,
            &self.shift_mod,
            &self.ctrl_mod,
            &self.alt_mod,
        ] {
            let notify = notify.clone();
            toggle.connect_toggled(move |_| notify());
        }
        for check in [&self.return_toggle, &self.info_toggle] {
            let notify = notify.clone();
            check.connect_toggled(move |_| notify());
        }
        self.info_plugin_editor.connect_changed(notify.clone());
        self.info_obs.connect_changed(notify.clone());
        let args_notify = notify.clone();
        self.args_view
            .buffer()
            .connect_changed(move |_| args_notify());
        self.plugin_editor.connect_changed(notify.clone());
        let ui = self.clone();
        self.feature_editor.connect_changed(move || {
            if ui.action_picker.selected() == 5 {
                ui.update_inspector_summary();
            }
            notify();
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
        match &value {
            Some(value) => select_string(&self.return_model, &self.return_target, &value.layer),
            None => self.return_target.set_selected(0),
        }
        self.return_seconds
            .set_text(&value.as_ref().map_or(60, |value| value.seconds).to_string());
        self.return_toggle.set_active(value.is_some());
    }

    fn clear_action_fields(&self) {
        self.populate_info(None, "");
        self.populate_return(None);
        self.feature_editor.reset();
        self.plugin_editor.reset();
        self.core_fields().clear();
    }

    fn populate_action(&self, action: &Action) {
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

/// Appends the "Plugin action" choice once; it is always the row after "None".
fn add_plugin_row(picker: &gtk::DropDown) {
    if let Some(model) = picker
        .model()
        .and_then(|model| model.downcast::<gtk::StringList>().ok())
        .filter(|model| model.n_items() == plugin_ui::PLUGIN_PICKER)
    {
        model.append("Plugin action");
    }
}

// Layer names remain lossless in the model/editor; they must not resize the canvas.
fn bound_layer_picker(picker: &gtk::DropDown) {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(|_, object| {
        let item = object.downcast_ref::<gtk::ListItem>().unwrap();
        let label = Label::new(None);
        label.set_xalign(0.0);
        label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        label.set_width_chars(14);
        label.set_max_width_chars(18);
        item.set_child(Some(&label));
    });
    factory.connect_bind(|_, object| {
        let item = object.downcast_ref::<gtk::ListItem>().unwrap();
        let value = item
            .item()
            .unwrap()
            .downcast::<gtk::StringObject>()
            .unwrap();
        let label = item.child().unwrap().downcast::<Label>().unwrap();
        label.set_text(&value.string());
        label.set_tooltip_text(Some(&value.string()));
    });
    picker.set_factory(Some(&factory));
    picker.set_list_factory(Some(&factory));
}

/// A shortcut modifier as a named toggle; it joins a linked row in the editor.
fn modifier_toggle(name: &str) -> gtk::ToggleButton {
    let toggle = gtk::ToggleButton::with_label(name);
    toggle.set_tooltip_text(Some(&format!("Hold {name} with the key")));
    toggle
}

/// Small section heading inside the inspector (Options, Appearance).
fn inspector_heading(text: &str) -> Label {
    let heading = Label::new(Some(text));
    heading.set_xalign(0.0);
    heading.add_css_class("inspector-heading");
    heading
}

fn labeled(label: &str, child: &impl IsA<gtk::Widget>) -> GtkBox {
    let row = GtkBox::new(Orientation::Vertical, 4);
    let label = Label::new(Some(label));
    label.set_wrap(true);
    label.set_max_width_chars(32);
    label.add_css_class("muted");
    label.add_css_class("field-label");
    label.set_xalign(0.0);
    label.set_mnemonic_widget(Some(child));
    child
        .as_ref()
        .update_relation(&[gtk::accessible::Relation::LabelledBy(&[label.upcast_ref()])]);
    row.append(&label);
    row.append(child);
    row
}

fn replace_string_list(model: &gtk::StringList, values: &[String]) {
    while model.n_items() > 0 {
        model.remove(0);
    }
    for value in values {
        model.append(value);
    }
}

fn dropdown_value(model: &gtk::StringList, selected: u32) -> Option<String> {
    model.string(selected).map(|value| value.to_string())
}

fn select_string(model: &gtk::StringList, picker: &gtk::DropDown, value: &str) {
    for index in 0..model.n_items() {
        if model.string(index).as_deref() == Some(value) {
            picker.set_selected(index);
            return;
        }
    }
}

fn select_string_or_first(model: &gtk::StringList, picker: &gtk::DropDown, value: &str) {
    select_string(model, picker, value);
    if picker.selected() >= model.n_items()
        || model.string(picker.selected()).as_deref() != Some(value)
    {
        picker.set_selected(0);
    }
}

fn control_heading(control: ControlKind, number: Option<u8>) -> String {
    match control {
        ControlKind::Button => format!("Configuring: Key {}", number.unwrap_or(1)),
        ControlKind::Encoder => format!("Configuring: Dial {}", number.unwrap_or(1)),
        ControlKind::Touch => match number {
            Some(zone @ 1..) => format!("Configuring: Touchpad section {zone}"),
            _ => "Configuring: Touchpad".into(),
        },
        ControlKind::TouchButton => {
            format!("Configuring: Touch button {}", number.unwrap_or(1))
        }
        ControlKind::Window => "Configuring: Info window".into(),
        ControlKind::Background => "Configuring: Background".into(),
    }
}

fn set_selected_control(widgets: &[gtk::Widget], selected_index: usize) {
    for (index, widget) in widgets.iter().enumerate() {
        if index == selected_index {
            widget.add_css_class("control-selected");
        } else {
            widget.remove_css_class("control-selected");
        }
    }
}

/// Selecting another control reloads the editor, so unsaved edits need a choice first.
fn confirm_discard(anchor: &Button, proceed: Rc<dyn Fn()>) {
    let Some(parent) = anchor
        .root()
        .and_then(|root| root.downcast::<gtk::Window>().ok())
    else {
        proceed();
        return;
    };
    confirm_discard_in(
        &parent,
        "You edited this binding without saving it. Selecting another control discards those edits.",
        proceed,
        Rc::new(|| {}),
    );
}

/// Ask whether to discard unsaved edits: `proceed` on Discard, else `cancel`.
fn confirm_discard_in(
    parent: &gtk::Window,
    explanation: &str,
    proceed: Rc<dyn Fn()>,
    cancel: Rc<dyn Fn()>,
) {
    let dialog = gtk::MessageDialog::builder()
        .transient_for(parent)
        .modal(true)
        .destroy_with_parent(true)
        .message_type(gtk::MessageType::Question)
        .text("Discard unsaved changes?")
        .secondary_text(explanation)
        .build();
    ui::style_confirm_dialog(&dialog);
    ui::add_key_hint(
        &dialog.add_button("Keep editing", gtk::ResponseType::Cancel),
        "Esc",
    );
    dialog
        .add_button("Discard changes", gtk::ResponseType::Accept)
        .add_css_class("destructive-action");
    dialog.set_default_response(gtk::ResponseType::Cancel);
    dialog.connect_response(move |dialog, response| {
        dialog.close();
        if response == gtk::ResponseType::Accept {
            proceed();
        } else {
            cancel();
        }
    });
    dialog.present();
}

fn event_label(event: EventKind) -> &'static str {
    match event {
        EventKind::ButtonPress | EventKind::EncoderPress => "Press",
        EventKind::EncoderClockwise => "Clockwise",
        EventKind::EncoderCounterClockwise => "Counterclockwise",
        EventKind::TouchTap => "Tap",
        EventKind::TouchPress => "Press and hold",
        EventKind::TouchFlick => "Generic swipe/flick",
        EventKind::TouchSwipeLeft => "Swipe left",
        EventKind::TouchSwipeRight => "Swipe right",
        EventKind::TouchSwipeUp => "Swipe up",
        EventKind::TouchSwipeDown => "Swipe down",
        EventKind::Display => "Display",
    }
}

fn event_from_label(label: &str) -> EventKind {
    match label {
        "Display" => EventKind::Display,
        "Clockwise" => EventKind::EncoderClockwise,
        "Counterclockwise" => EventKind::EncoderCounterClockwise,
        "Tap" => EventKind::TouchTap,
        "Press and hold" => EventKind::TouchPress,
        "Generic swipe/flick" => EventKind::TouchFlick,
        "Swipe left" => EventKind::TouchSwipeLeft,
        "Swipe right" => EventKind::TouchSwipeRight,
        "Swipe up" => EventKind::TouchSwipeUp,
        "Swipe down" => EventKind::TouchSwipeDown,
        "Press" => EventKind::ButtonPress,
        _ => EventKind::ButtonPress,
    }
}

fn select_layer(layers: &RefCell<LayerStore>, index: usize) -> Option<LayerStore> {
    let name = {
        let store = layers.borrow();
        store.names().get(index).cloned()
    }?;
    let mut store = layers.borrow_mut();
    if store.select(&name) {
        Some(store.clone())
    } else {
        None
    }
}

fn binding_identity(layer: &str, trigger: &Trigger) -> String {
    format!("{}:{layer}:{trigger:?}", layer.len())
}

fn matching_binding(
    layers: &RefCell<LayerStore>,
    event: &protocol::Event,
) -> Option<(String, Action, Option<sdeck_plus::layers::PageReturn>)> {
    let store = layers.borrow();
    store.matching_binding(event).map(|(trigger, action)| {
        let page_return = store.page_return(store.active(), &trigger);
        (
            binding_identity(
                store
                    .binding_layer(store.active(), &trigger)
                    .map_or(store.active(), |data| data.name.as_str()),
                &trigger,
            ),
            action,
            page_return,
        )
    })
}

#[cfg(test)]
fn matching_action(layers: &RefCell<LayerStore>, event: &protocol::Event) -> Option<Action> {
    let action = {
        let store = layers.borrow();
        store.matching_action(event)
    };
    action
}

fn layer_index(layers: &RefCell<LayerStore>, target: &str) -> u32 {
    let index = {
        let store = layers.borrow();
        store
            .names()
            .iter()
            .position(|name| name == target)
            .unwrap_or(0)
    };
    index as u32
}

#[cfg(test)]
fn bind_selected_layer(
    layers: &RefCell<LayerStore>,
    index: usize,
    trigger: Trigger,
    action: Action,
) -> Option<LayerStore> {
    let name = {
        let store = layers.borrow();
        store.names().get(index).cloned()
    }?;
    let mut store = layers.borrow_mut();
    if store.bind(&name, trigger, action).is_ok() {
        Some(store.clone())
    } else {
        None
    }
}

#[cfg(test)]
fn remove_selected_layer(layers: &RefCell<LayerStore>, index: usize) -> Option<LayerStore> {
    let name = {
        let store = layers.borrow();
        store.names().get(index).cloned()
    }?;
    let mut store = layers.borrow_mut();
    if store.remove(&name).unwrap_or(false) {
        Some(store.clone())
    } else {
        None
    }
}

struct ChooserOwner {
    target: ArtworkTarget,
    name: String,
    incarnation: Rc<()>,
}

#[derive(Clone)]
struct ArtworkUi {
    store: Rc<RefCell<Option<ArtworkStore>>>,
    layers: Rc<RefCell<LayerStore>>,
    pictures: Rc<RefCell<Vec<(ArtworkTarget, Picture)>>>,
    output: mpsc::Sender<ArtworkCommand>,
    last_layer: Rc<RefCell<Option<String>>>,
    chooser_owners: Rc<RefCell<std::collections::BTreeMap<String, Rc<()>>>>,
    selected_target: Rc<Cell<ArtworkTarget>>,
    text_editor: Rc<RefCell<std::rc::Weak<button_text_editor::ButtonTextEditor>>>,
    /// Latest reading of every live information source.
    info: Rc<RefCell<InfoState>>,
}

/// Latest reading of every live information source (the map it derefs to),
/// plus the preview's scrolling Now playing titles.
#[derive(Default)]
struct InfoState {
    values: std::collections::BTreeMap<sdeck_plus::info::InfoSource, sdeck_plus::info::InfoValue>,
    obs_meters: std::collections::BTreeMap<String, sdeck_plus::info::InfoValue>,
    /// Latest fader reading of every OBS source a key, section or window shows the volume of.
    obs_volumes: std::collections::BTreeMap<String, sdeck_plus::info::InfoValue>,
    marquee: PreviewMarquee,
    countdown: Option<timer_artwork::CountdownArtwork>,
    plugin: feature_runtime::plugin_values::PluginValues,
    /// Whether the last picture snapshot sent a keypad background (the Stream
    /// Deck Classic's), which the next page without one must clear.
    keypad_background_sent: bool,
}

impl std::ops::Deref for InfoState {
    type Target =
        std::collections::BTreeMap<sdeck_plus::info::InfoSource, sdeck_plus::info::InfoValue>;

    fn deref(&self) -> &Self::Target {
        &self.values
    }
}

impl std::ops::DerefMut for InfoState {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.values
    }
}

/// Preview pictures whose title scrolls, redrawn by one ~10 fps GTK timeout
/// that exists only while at least one title scrolls.
#[derive(Default)]
struct PreviewMarquee {
    running: std::collections::HashMap<ArtworkTarget, PreviewTitle>,
    timer: Option<glib::SourceId>,
}

struct PreviewTitle {
    value: sdeck_plus::info::InfoValue,
    /// Title and column widths from `info_render::marquee_extent`.
    extent: (f64, f64),
    started: std::time::Instant,
    /// Whole-pixel offset last drawn.
    offset: f64,
}

impl ArtworkUi {
    /// Keys, touch sections and the information window that show live
    /// information on `layer`.
    fn info_targets(&self, layer: &str) -> Vec<(ArtworkTarget, sdeck_plus::info::InfoSource)> {
        let store = self.layers.borrow();
        let model = store.model();
        let keys = model.key_numbers().filter_map(|key| {
            let source = store.info_source(layer, &Trigger::KeyPress(key))?;
            Some((ArtworkTarget::Keypad(key), source))
        });
        let zones = model.zone_numbers().filter_map(|zone| {
            let source = store.zone_info_source(layer, zone)?;
            Some((ArtworkTarget::EncoderZone(zone), source))
        });
        // The Neo's window shows the keypad page's own choice.
        let window = model
            .has_info_window()
            .then(|| store.info_source(layer, &Trigger::Window))
            .flatten()
            .map(|source| (ArtworkTarget::TouchStripBackground, source));
        keys.chain(zones).chain(window).collect()
    }

    fn info_value(&self, source: sdeck_plus::info::InfoSource) -> sdeck_plus::info::InfoValue {
        self.info
            .borrow()
            .get(&source)
            .cloned()
            .unwrap_or_else(|| source.placeholder())
    }

    /// The target's own artwork, drawn under its live picture.
    fn info_background(&self, layer: &str, target: ArtworkTarget) -> Option<std::path::PathBuf> {
        let layers = self.layers.borrow();
        let owner = layers.artwork_owner(layer, target);
        self.store
            .borrow()
            .as_ref()?
            .assigned_path_in_layer(owner, target)
    }

    /// The share of the page's keypad background (the Stream Deck Classic's)
    /// that a key without artwork of its own shows, as a path the picture
    /// functions take like artwork (see `image_output::keypad_background_crop`).
    fn key_backdrop(&self, layer: &str, target: ArtworkTarget) -> Option<std::path::PathBuf> {
        let ArtworkTarget::Keypad(key) = target else {
            return None;
        };
        let model = self.layers.borrow().model();
        if !model.has_keypad_background() || self.info_background(layer, target).is_some() {
            return None;
        }
        let background = self.info_background(layer, ArtworkTarget::TouchStripBackground)?;
        sdeck_plus::image_output::keypad_background_crop(model, &background, key)
    }

    /// What `target` draws over: its own artwork, else a key's share of the
    /// page's keypad background, else the default image of the enabled
    /// plugin action it stands for (never stored).
    fn drawn_background(&self, layer: &str, target: ArtworkTarget) -> Option<std::path::PathBuf> {
        self.info_background(layer, target)
            .or_else(|| self.key_backdrop(layer, target))
            .or_else(|| self.plugin_image(layer, target))
    }

    /// The keypad background (the Stream Deck Classic's) covers the whole LCD,
    /// keys included, so it goes before every key of `commands`. A page
    /// without one clears the device's only after a background was sent, so
    /// a Classic that never shows one gets key pictures only.
    fn keypad_background_first(&self, commands: &mut Vec<ArtworkCommand>, send: bool) {
        let position = commands.iter().position(|command| {
            matches!(
                command,
                ArtworkCommand::Assign {
                    target: ArtworkTarget::TouchStripBackground,
                    ..
                }
            )
        });
        let mut info = self.info.borrow_mut();
        let command = match position.map(|at| commands.remove(at)) {
            Some(assign) => assign,
            None if info.keypad_background_sent => ArtworkCommand::Clear {
                target: ArtworkTarget::TouchStripBackground,
            },
            None => return,
        };
        let assigned = matches!(command, ArtworkCommand::Assign { .. });
        commands.insert(0, command);
        if send {
            info.keypad_background_sent = assigned;
        }
    }

    /// The sections that carry the previous/next page indicators on `layer`:
    /// the first and the last of the shown model, or the merged sections
    /// that start at the first or end at the last (by their first section).
    fn indicator_zones(&self, layer: &str) -> Vec<u8> {
        let layers = self.layers.borrow();
        let zones = layers.model().zones();
        if zones == 0 {
            return Vec::new();
        }
        let mut ends = vec![layers.section_span(layer, 1).first];
        let last = layers.section_span(layer, zones).first;
        if !ends.contains(&last) {
            ends.push(last);
        }
        ends
    }

    fn indicated_zone(&self, layer: &str, zone: u8) -> bool {
        let (previous, next) = self.layers.borrow().section_indicators(layer, zone);
        previous || next
    }

    /// The merge touch section `target` of `layer` is part of, if any.
    fn merged_span(&self, layer: &str, target: ArtworkTarget) -> Option<SectionSpan> {
        let ArtworkTarget::EncoderZone(zone) = target else {
            return None;
        };
        self.layers.borrow().merged_section(layer, zone)
    }

    /// `command` as the device draws it on `layer`: a touch section command
    /// of a merge's first section draws the whole merge
    /// (`ArtworkCommand::Merged`), and the sections a merge takes in draw
    /// nothing of their own (`None`). Everything else is unchanged.
    fn merged_command(&self, layer: &str, command: ArtworkCommand) -> Option<ArtworkCommand> {
        let zone = match &command {
            ArtworkCommand::Assign {
                target: ArtworkTarget::EncoderZone(zone),
                ..
            }
            | ArtworkCommand::Clear {
                target: ArtworkTarget::EncoderZone(zone),
            }
            | ArtworkCommand::ComposeInfo {
                target: ArtworkTarget::EncoderZone(zone),
                ..
            }
            | ArtworkCommand::ComposeIcon {
                target: ArtworkTarget::EncoderZone(zone),
                ..
            }
            | ArtworkCommand::ComposeTouchscreenZone { zone, .. } => *zone,
            _ => return Some(command),
        };
        match self.layers.borrow().merged_section(layer, zone) {
            None => Some(command),
            Some(span) if span.first == zone => Some(ArtworkCommand::Merged {
                last: span.last,
                command: Box::new(command),
            }),
            Some(_) => None,
        }
    }

    /// [`Self::merged_command`] for every command of a snapshot.
    fn merged_commands(&self, layer: &str, commands: Vec<ArtworkCommand>) -> Vec<ArtworkCommand> {
        if self.layers.borrow().merged_sections(layer).is_empty() {
            return commands;
        }
        commands
            .into_iter()
            .filter_map(|command| self.merged_command(layer, command))
            .collect()
    }

    /// Send one picture command for `layer` to the device.
    fn send_merged(&self, layer: &str, command: ArtworkCommand) {
        if let Some(command) = self.merged_command(layer, command) {
            let _ = self.output.send(command);
        }
    }

    fn touchscreen_zone_command(&self, layer: &str, zone: u8) -> ArtworkCommand {
        let (previous, next) = self.layers.borrow().touchscreen_navigation(layer);
        let shown = self.zone_shown(layer, zone);
        ArtworkCommand::ComposeTouchscreenZone {
            zone,
            path: self.drawn_background(layer, ArtworkTarget::EncoderZone(zone)),
            strip_path: self.info_background(layer, ArtworkTarget::TouchStripBackground),
            value: shown
                .map(|shown| self.shown_value(layer, ArtworkTarget::EncoderZone(zone), &shown)),
            previous,
            next,
        }
    }

    fn info_command(
        &self,
        layer: &str,
        target: ArtworkTarget,
        source: sdeck_plus::info::InfoSource,
    ) -> ArtworkCommand {
        self.shown_command(layer, target, &Shown::Info(source))
    }

    fn shown_command(&self, layer: &str, target: ArtworkTarget, shown: &Shown) -> ArtworkCommand {
        if let ArtworkTarget::EncoderZone(zone) = target {
            if self.indicated_zone(layer, zone) {
                return self.touchscreen_zone_command(layer, zone);
            }
        }
        self.info_value_command(layer, target, self.shown_value(layer, target, shown))
    }

    fn info_value_command(
        &self,
        layer: &str,
        target: ArtworkTarget,
        value: sdeck_plus::info::InfoValue,
    ) -> ArtworkCommand {
        ArtworkCommand::ComposeInfo {
            target,
            path: self.drawn_background(layer, target),
            strip_path: if matches!(target, ArtworkTarget::EncoderZone(_)) {
                self.info_background(layer, ArtworkTarget::TouchStripBackground)
            } else {
                None
            },
            value,
        }
    }

    /// Redraw keys and touch sections that show information over their own
    /// artwork; the sections go last so they draw over the strip background.
    fn with_info(&self, layer: &str, commands: Vec<ArtworkCommand>) -> Vec<ArtworkCommand> {
        let targets = self.shown_targets(layer);
        let shown = |target: &ArtworkTarget| targets.iter().any(|(shown, _)| shown == target);
        let info = |wanted: fn(&ArtworkTarget) -> bool| -> Vec<ArtworkCommand> {
            targets
                .iter()
                .filter(|(target, _)| wanted(target))
                .map(|(target, shown)| self.shown_command(layer, *target, shown))
                .collect()
        };
        let mut other = Vec::new();
        let mut touch = Vec::new();
        for command in commands {
            let target = match &command {
                ArtworkCommand::Assign { target, .. } | ArtworkCommand::Clear { target } => *target,
                ArtworkCommand::ComposeButton { key, .. } => ArtworkTarget::Keypad(*key),
                _ => {
                    other.push(command);
                    continue;
                }
            };
            if shown(&target) {
                continue;
            }
            if matches!(target, ArtworkTarget::Keypad(_)) {
                other.push(command);
            } else {
                touch.push(command);
            }
        }
        other.extend(info(|target| matches!(target, ArtworkTarget::Keypad(_))));
        other.extend(touch);
        other.extend(info(|target| {
            matches!(target, ArtworkTarget::EncoderZone(_))
        }));
        // An information window draws its reading over its own picture.
        other.extend(info(|target| {
            *target == ArtworkTarget::TouchStripBackground
        }));
        for zone in self.indicator_zones(layer) {
            if self.indicated_zone(layer, zone) {
                other.retain(|command| !matches!(command,
                    ArtworkCommand::Assign { target: ArtworkTarget::EncoderZone(shown), .. }
                    | ArtworkCommand::Clear { target: ArtworkTarget::EncoderZone(shown) }
                    | ArtworkCommand::ComposeInfo { target: ArtworkTarget::EncoderZone(shown), .. }
                    | ArtworkCommand::ComposeTouchscreenZone { zone: shown, .. } if *shown == zone
                ));
                other.push(self.touchscreen_zone_command(layer, zone));
            }
        }
        self.with_countdown(layer, self.with_icons(layer, other))
    }

    /// Replace the pictures of keys and touch sections without artwork by
    /// their binding icon, exactly where the preview shows one. Keys keep
    /// their position in the snapshot; sections go after the strip
    /// background, and an indicated section's icon command carries its page
    /// indicators instead of a separate indicator command.
    fn with_icons(&self, layer: &str, mut commands: Vec<ArtworkCommand>) -> Vec<ArtworkCommand> {
        let strip_path = self.info_background(layer, ArtworkTarget::TouchStripBackground);
        let model = self.layers.borrow().model();
        for target in model
            .key_numbers()
            .map(ArtworkTarget::Keypad)
            .chain(model.zone_numbers().map(ArtworkTarget::EncoderZone))
        {
            let Some(icon) = self.control_icon(layer, target) else {
                continue;
            };
            let text = self
                .store
                .borrow()
                .as_ref()
                .and_then(|store| store.button_text_in_layer(layer, target).cloned());
            if icon.icon != BindingIcon::MissingFile
                && !sdeck_plus::binding_icons::key_has_room(text.as_ref())
            {
                continue;
            }
            let command = ArtworkCommand::ComposeIcon {
                target,
                icon: icon.icon,
                caption: icon.caption,
                text,
                path: icon.background,
                strip_path: matches!(target, ArtworkTarget::EncoderZone(_))
                    .then(|| strip_path.clone())
                    .flatten(),
                previous: icon.previous,
                next: icon.next,
            };
            let replaced = commands.iter().position(|existing| match existing {
                ArtworkCommand::Assign { target: shown, .. }
                | ArtworkCommand::Clear { target: shown } => *shown == target,
                ArtworkCommand::ComposeButton { key, .. } => target == ArtworkTarget::Keypad(*key),
                ArtworkCommand::ComposeTouchscreenZone { zone, .. } => {
                    target == ArtworkTarget::EncoderZone(*zone)
                }
                _ => false,
            });
            match replaced {
                Some(index) => commands[index] = command,
                None => commands.push(command),
            }
        }
        commands
    }

    /// Draw the same picture in the window's preview of `target`.
    fn paint_info_preview(&self, target: ArtworkTarget, value: &sdeck_plus::info::InfoValue) {
        self.paint_info_preview_at(target, value, std::time::Instant::now());
    }

    /// [`Self::paint_info_preview`] as of `now`: a scrolling title is drawn at
    /// its marquee phase, and keeps scrolling until something else shows.
    fn paint_info_preview_at(
        &self,
        target: ArtworkTarget,
        value: &sdeck_plus::info::InfoValue,
        now: std::time::Instant,
    ) {
        let layer = self.layers.borrow().active().to_owned();
        let model = self.layers.borrow().model();
        let extent = match target {
            ArtworkTarget::Keypad(_) => {
                sdeck_plus::info_render::marquee_extent_for(model, value, None)
            }
            ArtworkTarget::EncoderZone(zone) => {
                let layers = self.layers.borrow();
                sdeck_plus::info_render::marquee_extent_span_for(
                    model,
                    value,
                    layers.section_span(&layer, zone),
                    layers.section_indicators(&layer, zone),
                )
            }
            ArtworkTarget::TouchStripBackground if model.has_info_window() => {
                sdeck_plus::info_render::window_marquee_extent(model, value)
            }
            ArtworkTarget::TouchStripBackground => return,
        };
        let elapsed = self.preview_marquee_phase(target, value, extent, now);
        if let ArtworkTarget::EncoderZone(zone) = target {
            if self.indicated_zone(&layer, zone) {
                self.paint_touchscreen_zone(&layer, zone, Some(value), elapsed);
                return;
            }
        }
        let background = self.drawn_background(&layer, target);
        let image = match target {
            ArtworkTarget::Keypad(_) => sdeck_plus::info_render::compose_info_image_for(
                model,
                value,
                background.as_deref(),
                elapsed,
            ),
            ArtworkTarget::EncoderZone(zone) => sdeck_plus::info_render::compose_span_image_for(
                model,
                self.layers.borrow().section_span(&layer, zone),
                value,
                background.as_deref(),
                (false, false),
                elapsed,
            ),
            ArtworkTarget::TouchStripBackground => {
                sdeck_plus::info_render::compose_window_image_for(
                    model,
                    value,
                    background.as_deref(),
                    elapsed,
                )
            }
        };
        match image {
            Ok(image) => {
                let pictures = self.pictures.borrow();
                if let Some((_, picture)) = pictures.iter().find(|(shown, _)| *shown == target) {
                    picture.set_paintable(Some(&gtk::gdk::Texture::for_pixbuf(&image)));
                    picture.set_visible(true);
                }
            }
            Err(error) => eprintln!("Could not draw live information preview: {error}"),
        }
    }

    /// Follow the title `target` now shows, scrolling over `extent` (see
    /// `info_render::marquee_extent_for`): start or keep its marquee (and
    /// the timer) when it scrolls, forget it otherwise. Returns its phase.
    fn preview_marquee_phase(
        &self,
        target: ArtworkTarget,
        value: &sdeck_plus::info::InfoValue,
        extent: Option<(f64, f64)>,
        now: std::time::Instant,
    ) -> Duration {
        let mut info = self.info.borrow_mut();
        let marquee = &mut info.marquee;
        let Some(extent) = extent else {
            marquee.running.remove(&target);
            return Duration::ZERO;
        };
        let title = marquee
            .running
            .entry(target)
            .and_modify(|title| {
                if title.value != *value || title.extent != extent {
                    title.value = value.clone();
                    title.extent = extent;
                    title.started = now;
                }
            })
            .or_insert_with(|| PreviewTitle {
                value: value.clone(),
                extent,
                started: now,
                offset: 0.0,
            });
        let elapsed = now.saturating_duration_since(title.started);
        title.offset = sdeck_plus::info_render::marquee_offset(extent.0, extent.1, elapsed).round();
        let idle = marquee.timer.is_none();
        drop(info);
        if idle {
            let ui = self.clone();
            let timer = glib::timeout_add_local(Duration::from_millis(100), move || {
                ui.tick_preview_marquee(std::time::Instant::now())
            });
            self.info.borrow_mut().marquee.timer = Some(timer);
        }
        elapsed
    }

    /// Redraw the preview titles whose position moved by `now`. The timer
    /// stops once no title scrolls or their window is gone.
    fn tick_preview_marquee(&self, now: std::time::Instant) -> glib::ControlFlow {
        let layer = self.layers.borrow().active().to_owned();
        let shown = self.shown_targets(&layer);
        let running: Vec<_> = self
            .info
            .borrow()
            .marquee
            .running
            .iter()
            .map(|(target, title)| (*target, title.extent, title.started, title.offset))
            .collect();
        for (target, (full, column), started, offset) in running {
            let alive = self
                .pictures
                .borrow()
                .iter()
                .any(|(shown, picture)| *shown == target && picture.root().is_some());
            let source = shown
                .iter()
                .find(|(shown, _)| *shown == target)
                .map(|(_, source)| source);
            match source.filter(|_| alive && !self.countdown_shows(&layer, target)) {
                Some(source) => {
                    let elapsed = now.saturating_duration_since(started);
                    let moved =
                        sdeck_plus::info_render::marquee_offset(full, column, elapsed).round();
                    // A window hidden in the tray keeps its pictures; skip
                    // drawing them until they are shown again.
                    let visible = self
                        .pictures
                        .borrow()
                        .iter()
                        .any(|(shown, picture)| *shown == target && picture.is_mapped());
                    if visible && moved != offset {
                        self.paint_info_preview_at(
                            target,
                            &self.shown_value(&layer, target, source),
                            now,
                        );
                    }
                }
                None => {
                    self.info.borrow_mut().marquee.running.remove(&target);
                }
            }
        }
        let mut info = self.info.borrow_mut();
        if info.marquee.running.is_empty() {
            // Returning Break removes the source; only forget its id.
            info.marquee.timer = None;
            glib::ControlFlow::Break
        } else {
            glib::ControlFlow::Continue
        }
    }

    fn paint_touchscreen_zone(
        &self,
        layer: &str,
        zone: u8,
        value: Option<&sdeck_plus::info::InfoValue>,
        elapsed: Duration,
    ) {
        let target = ArtworkTarget::EncoderZone(zone);
        let background = self.drawn_background(layer, target);
        let (previous, next) = self.layers.borrow().touchscreen_navigation(layer);
        let icon = value
            .is_none()
            .then(|| self.control_icon(layer, target))
            .flatten();
        let model = self.layers.borrow().model();
        let span = self.layers.borrow().section_span(layer, zone);
        match sdeck_plus::image_output::compose_touchscreen_span_for(
            model,
            span,
            background.as_deref(),
            value,
            (previous, next),
            elapsed,
        )
        .and_then(|indicators| match &icon {
            // The page indicators still paint last, over the binding icon.
            Some(icon) => with_icon_under(icon, &indicators),
            None => Ok(indicators),
        }) {
            Ok(image) => {
                if let Some((_, picture)) = self
                    .pictures
                    .borrow()
                    .iter()
                    .find(|(shown, _)| *shown == target)
                {
                    picture.set_paintable(Some(&gtk::gdk::Texture::for_pixbuf(&image)));
                    picture.set_visible(true);
                }
            }
            Err(error) => eprintln!("Could not draw touchscreen page indicator: {error}"),
        }
    }

    fn paint_navigation_previews(&self, layer: &str) {
        for zone in self.indicator_zones(layer) {
            // Information previews already paint their indicators with their value.
            if self.indicated_zone(layer, zone) && self.zone_shown(layer, zone).is_none() {
                self.paint_touchscreen_zone(layer, zone, None, Duration::ZERO);
            }
        }
    }

    fn paint_info_previews(&self, layer: &str) {
        for (target, shown) in self.shown_targets(layer) {
            if !self.countdown_shows(layer, target) {
                self.paint_info_preview(target, &self.shown_value(layer, target, &shown));
            }
        }
        self.paint_countdown_preview(layer);
    }

    /// Store a new reading and redraw only what shows it, on the device and in the window.
    fn update_info(
        &self,
        source: sdeck_plus::info::InfoSource,
        value: sdeck_plus::info::InfoValue,
    ) {
        let previous = self.info.borrow_mut().insert(source, value.clone());
        if previous.as_ref() == Some(&value) {
            return;
        }
        let layer = self.layers.borrow().active().to_owned();
        for (target, shown) in self.info_targets(&layer) {
            if shown == source && !self.countdown_shows(&layer, target) {
                self.paint_info_preview(target, &value);
                self.send_merged(&layer, self.info_command(&layer, target, source));
            }
        }
    }

    fn capture_owner(&self) -> ChooserOwner {
        let name = {
            let layers = self.layers.borrow();
            layers
                .artwork_owner(layers.active(), self.selected_target.get())
                .to_owned()
        };
        let incarnation = self
            .chooser_owners
            .borrow_mut()
            .entry(name.clone())
            .or_insert_with(|| Rc::new(()))
            .clone();
        ChooserOwner {
            target: self.selected_target.get(),
            name,
            incarnation,
        }
    }

    #[cfg(test)]
    fn remove_layer(&self, index: usize) -> Result<Option<LayerStore>, String> {
        let name = self.layers.borrow().names().get(index).cloned();
        let removed = remove_layer_with_artwork(&self.layers, &mut self.store.borrow_mut(), index)?;
        if removed.is_some() {
            if let Some(name) = name {
                // Open choosers retain the old token; recreation gets a new one.
                self.chooser_owners.borrow_mut().remove(&name);
            }
        }
        Ok(removed)
    }

    fn remove_layers(&self, names: &[String]) -> Result<(), String> {
        self.store
            .borrow_mut()
            .as_mut()
            .ok_or("Artwork storage is unavailable; repair it and restart.")?
            .remove_layers(names)
            .map_err(|error| error.to_string())?;
        self.chooser_owners
            .borrow_mut()
            .retain(|name, _| !names.contains(name));
        Ok(())
    }

    fn refresh(&self, force: bool) {
        self.refresh_with(force, true);
    }

    /// Repaint the preview; `send` also pushes the pictures to the device.
    fn refresh_with(&self, force: bool, send: bool) {
        let layer = self.layers.borrow().active().to_owned();
        // The touchscreen page on a touch strip; the keypad page itself for
        // an information window (the Neo's).
        let touch_owner = self
            .layers
            .borrow()
            .artwork_owner(&layer, ArtworkTarget::TouchStripBackground)
            .to_owned();
        let (previous, next) = self.layers.borrow().touchscreen_navigation(&layer);
        let cache_key = format!("{}:{layer}:{touch_owner}:{previous}:{next}", layer.len());
        if !force && self.last_layer.borrow().as_deref() == Some(&cache_key) {
            return;
        }
        let (paths, commands) = {
            let store = self.store.borrow();
            let Some(store) = store.as_ref() else {
                return;
            };
            let paths = self
                .pictures
                .borrow()
                .iter()
                .map(|(target, picture)| {
                    (
                        (*target, self.merged_span(&layer, *target)),
                        picture.clone(),
                        self.drawn_background(&layer, *target),
                        store.button_text_in_layer(&layer, *target).cloned(),
                        self.control_icon(&layer, *target),
                    )
                })
                .collect::<Vec<_>>();
            (
                paths,
                desired_artwork_commands_for_owners(store, &layer, &touch_owner, &|target| {
                    self.plugin_image(&layer, target)
                }),
            )
        };
        let mut commands = self.merged_commands(&layer, self.with_info(&layer, commands));
        let model = self.layers.borrow().model();
        if model.has_keypad_background() {
            self.keypad_background_first(&mut commands, send);
        }
        preview::show_merged_sections(
            model,
            &self.pictures.borrow(),
            self.layers.borrow().merged_sections(&layer),
        );
        for (target, picture, path, text, icon) in paths {
            set_button_picture(model, target, &picture, path, text.as_ref(), icon.as_ref());
        }
        self.paint_info_previews(&layer);
        self.paint_navigation_previews(&layer);
        if send {
            let _ = self.output.send(ArtworkCommand::Replace(commands));
        }
        *self.last_layer.borrow_mut() = Some(cache_key);
        self.request_plugin_values(&layer, None);
        if let Some(editor) = self.text_editor.borrow().upgrade() {
            editor.load_context(false);
            editor.refresh_preview();
        }
    }

    /// The binding icon a key or touch section shows on `layer` when it has
    /// no artwork of its own and no live information (an idle timer key also
    /// shows it over its artwork). Derived at render time from the binding;
    /// it is never written into the artwork stores.
    fn control_icon(&self, layer: &str, target: ArtworkTarget) -> Option<ControlIcon> {
        let action = self.control_action(layer, target)?;
        let icon = BindingIcon::for_saved_action(&action);
        let artwork = self.info_background(layer, target);
        let backdrop = self.key_backdrop(layer, target);
        // A plugin's default image fills a control without either, like
        // artwork of its own.
        let plugin_picture = backdrop.is_none() && self.plugin_image(layer, target).is_some();
        // A missing file is an error to show over the control's own picture,
        // and a timer key draws its icon over its artwork so it stays
        // recognizable; every other icon only fills a control that has none.
        let over_artwork = icon == BindingIcon::Timer && matches!(target, ArtworkTarget::Keypad(_));
        let own_picture = icon != BindingIcon::MissingFile
            && !over_artwork
            && (artwork.is_some() || plugin_picture);
        if !icon.shown_on_controls() || own_picture || self.shows_info(layer, target) {
            return None;
        }
        let (previous, next) = match target {
            ArtworkTarget::EncoderZone(zone) => {
                self.layers.borrow().section_indicators(layer, zone)
            }
            _ => (false, false),
        };
        Some(ControlIcon {
            model: self.layers.borrow().model(),
            target,
            span: self.merged_span(layer, target),
            icon,
            caption: if icon == BindingIcon::MissingFile {
                "Missing file".to_owned()
            } else {
                sdeck_plus::binding_editor::action_caption(&action)
            },
            previous,
            next,
            // A key without artwork draws over its share of the page's
            // keypad background (the Classic's), if any.
            background: artwork.filter(|_| over_artwork).or(backdrop),
        })
    }

    /// The action a key or touch section stands for on `layer`: a key's
    /// press, a section's tap, else its hold. Its binding icon and its
    /// plugin's default image follow it.
    fn control_action(&self, layer: &str, target: ArtworkTarget) -> Option<Action> {
        let layers = self.layers.borrow();
        match target {
            ArtworkTarget::Keypad(key) => layers.binding(layer, &Trigger::KeyPress(key)),
            ArtworkTarget::EncoderZone(zone) => layers
                .binding(layer, &Trigger::ZoneTap(zone))
                .or_else(|| layers.binding(layer, &Trigger::ZonePress(zone))),
            ArtworkTarget::TouchStripBackground => None,
        }
    }

    /// The 120x120 key picture for `text` as the key shows it: over its own
    /// artwork, else over its binding icon tile (when the text leaves room for
    /// the icon; a timer key's tile keeps its artwork), else on the neutral
    /// black key. Also returns whether the key shows anything. Derived when
    /// drawing; nothing is stored.
    fn key_text_image(
        &self,
        layer: &str,
        target: ArtworkTarget,
        text: &sdeck_plus::button_text::ButtonText,
    ) -> Result<(gtk::gdk_pixbuf::Pixbuf, bool), String> {
        let path = self.drawn_background(layer, target);
        let icon = self.control_icon(layer, target);
        let over_artwork = icon.as_ref().is_some_and(ControlIcon::shown_over_artwork);
        if path.is_none() || over_artwork {
            if let Some(icon) = icon {
                if let Some(image) = icon.compose(Some(text))? {
                    return Ok((image, true));
                }
            }
        }
        let shown = path.is_some() || !text.text.is_empty();
        let model = self.layers.borrow().model();
        let image =
            sdeck_plus::image_output::compose_button_image_for(model, path.as_deref(), text)?;
        Ok((image, shown))
    }

    /// Whether `target` shows live information on `layer`.
    fn shows_info(&self, layer: &str, target: ArtworkTarget) -> bool {
        self.shown_targets(layer)
            .iter()
            .any(|(shown, _)| *shown == target)
    }

    fn restore_button_preview(&self, target: &ArtworkTarget) {
        let layer = self.layers.borrow().active().to_owned();
        if let Some((_, shown)) = self
            .shown_targets(&layer)
            .into_iter()
            .find(|(shown, _)| shown == target)
        {
            self.paint_info_preview(*target, &self.shown_value(&layer, *target, &shown));
            return;
        }
        let text = {
            let store = self.store.borrow();
            let Some(store) = store.as_ref() else {
                return;
            };
            store.button_text_in_layer(&layer, *target).cloned()
        };
        let path = self.drawn_background(&layer, *target);
        let icon = self.control_icon(&layer, *target);
        let model = self.layers.borrow().model();
        let span = self.merged_span(&layer, *target);
        for (picture_target, picture) in self.pictures.borrow().iter() {
            if picture_target == target {
                set_button_picture(
                    model,
                    (*target, span),
                    picture,
                    path.clone(),
                    text.as_ref(),
                    icon.as_ref(),
                );
            }
        }
        if !matches!(target, ArtworkTarget::Keypad(_)) {
            self.paint_navigation_previews(&layer);
        }
    }

    fn import(&self, owner: &ChooserOwner, path: &std::path::Path) -> Result<(), String> {
        let current = self
            .chooser_owners
            .borrow()
            .get(&owner.name)
            .is_some_and(|incarnation| Rc::ptr_eq(incarnation, &owner.incarnation));
        if !current {
            return Err(format!("The chooser's layer '{}' was removed or replaced. Close it and choose an image for an existing layer.", owner.name));
        }
        assign_chooser_artwork(
            &self.layers,
            &mut self.store.borrow_mut(),
            &owner.name,
            owner.target,
            path,
        )?;
        let active = {
            let layers = self.layers.borrow();
            layers.artwork_owner(layers.active(), owner.target) == owner.name
        };
        if active {
            self.refresh(true);
        }
        Ok(())
    }
}

/// A binding icon derived for one key or touch section without artwork.
#[derive(Clone, Debug, PartialEq)]
struct ControlIcon {
    /// The model whose key size the picture is composed for.
    model: &'static sdeck_plus::device_model::DeviceModel,
    target: ArtworkTarget,
    /// The merge a touch section `target` is the first of: its picture is
    /// drawn at the merged width.
    span: Option<SectionSpan>,
    icon: BindingIcon,
    caption: String,
    /// A page indicator paints at this section's outer left/right edge.
    previous: bool,
    next: bool,
    /// The key's own artwork (or its share of the page's keypad background),
    /// drawn under the icon instead of black.
    background: Option<std::path::PathBuf>,
}

impl ControlIcon {
    /// Whether the icon shows even though the control has artwork of its
    /// own: a missing file's cross replaces it, a timer icon draws over it.
    fn shown_over_artwork(&self) -> bool {
        self.icon == BindingIcon::MissingFile || self.background.is_some()
    }

    /// The key image or transparent touch-section foreground, or `None` when
    /// user button text leaves no room for an icon.
    fn compose(
        &self,
        text: Option<&sdeck_plus::button_text::ButtonText>,
    ) -> Result<Option<gtk::gdk_pixbuf::Pixbuf>, String> {
        match self.target {
            ArtworkTarget::Keypad(_) => sdeck_plus::binding_icons::compose_key_image_over_for(
                self.model,
                self.icon,
                &self.caption,
                text,
                self.background.as_deref(),
            ),
            ArtworkTarget::EncoderZone(zone) => sdeck_plus::binding_icons::compose_span_image_for(
                self.model,
                self.span.unwrap_or(SectionSpan::single(zone)),
                self.icon,
                &self.caption,
                self.previous,
                self.next,
            )
            .map(Some),
            ArtworkTarget::TouchStripBackground => Ok(None),
        }
    }
}

/// Composite a touch section's foreground (transparent apart from its page
/// indicators) over that section's binding icon.
fn with_icon_under(
    icon: &ControlIcon,
    foreground: &gtk::gdk_pixbuf::Pixbuf,
) -> Result<gtk::gdk_pixbuf::Pixbuf, String> {
    let Some(base) = icon.compose(None)? else {
        return Ok(foreground.clone());
    };
    foreground.composite(
        &base,
        0,
        0,
        base.width(),
        base.height(),
        0.0,
        0.0,
        1.0,
        1.0,
        gtk::gdk_pixbuf::InterpType::Nearest,
        255,
    );
    Ok(base)
}

/// `span` is the merge a touch section `target` is the first of: an SVG is
/// then drawn at the merged width.
fn set_button_picture(
    model: &sdeck_plus::device_model::DeviceModel,
    (target, span): (ArtworkTarget, Option<SectionSpan>),
    picture: &Picture,
    path: Option<std::path::PathBuf>,
    text: Option<&sdeck_plus::button_text::ButtonText>,
    icon: Option<&ControlIcon>,
) {
    let over_artwork = icon.is_some_and(ControlIcon::shown_over_artwork);
    if path.is_none() || over_artwork {
        match icon.map(|icon| icon.compose(text)).transpose() {
            Ok(Some(Some(image))) => {
                picture.set_paintable(Some(&gtk::gdk::Texture::for_pixbuf(&image)));
                picture.set_visible(true);
                return;
            }
            Ok(_) => {}
            Err(error) => eprintln!("Could not compose binding icon preview: {error}"),
        }
    }
    match (text, path) {
        (Some(text), path) => {
            match sdeck_plus::image_output::compose_button_image_for(model, path.as_deref(), text) {
                Ok(image) => {
                    picture.set_paintable(Some(&gtk::gdk::Texture::for_pixbuf(&image)));
                    picture.set_visible(true);
                }
                Err(error) => eprintln!("Could not compose button preview: {error}"),
            }
        }
        // An SVG is drawn at the control's size, as the device draws it.
        (None, Some(svg)) if sdeck_plus::image_output::is_svg(&svg) => {
            picture.set_filename(None::<&std::path::Path>);
            let cover = match span {
                Some(span) => sdeck_plus::image_output::cover_span_picture_for(model, span, &svg),
                None => sdeck_plus::image_output::cover_picture_for(model, target, &svg),
            };
            match cover {
                Ok(image) => picture.set_paintable(Some(&gtk::gdk::Texture::for_pixbuf(&image))),
                Err(error) => eprintln!("Could not draw SVG preview {}: {error}", svg.display()),
            }
            picture.set_visible(true);
        }
        (None, path) => set_picture_path(picture, path),
    }
}

fn set_picture_path(picture: &Picture, path: Option<std::path::PathBuf>) {
    // A key's share of a keypad background is no file: it is cut from the
    // background's picture.
    if let Some(share) = path
        .as_deref()
        .filter(|path| sdeck_plus::image_output::is_keypad_background_crop(path))
    {
        picture.set_filename(None::<&std::path::Path>);
        match sdeck_plus::image_output::decode_picture(share) {
            Ok(frame) => picture.set_paintable(Some(&gtk::gdk::Texture::for_pixbuf(&frame))),
            Err(error) => eprintln!("Could not draw a key's share of the background: {error}"),
        }
        picture.set_visible(true);
        return;
    }
    picture.set_filename(path.as_deref());
    if let Some(path) = &path {
        // Use the same first-frame decoder as the hardware image pipeline.
        match gtk::gdk_pixbuf::Pixbuf::from_file(path) {
            Ok(frame) => picture.set_paintable(Some(&gtk::gdk::Texture::for_pixbuf(&frame))),
            Err(error) => eprintln!(
                "Could not decode artwork preview {}: {error}",
                path.display()
            ),
        }
    }
    picture.set_visible(path.is_some());
}

fn assign_chooser_artwork(
    layers: &RefCell<LayerStore>,
    store: &mut Option<ArtworkStore>,
    owner: &str,
    target: ArtworkTarget,
    path: &std::path::Path,
) -> Result<(), String> {
    if !layers.borrow().has_configuration_owner(owner) {
        return Err(format!("The chooser's layer '{owner}' was removed. Close it and choose an image for an existing layer."));
    }
    store
        .as_mut()
        .ok_or("Artwork storage is unavailable; repair it and restart.")?
        .assign_in_layer(owner, target, path)
        .map_err(|error| error.to_string())?;
    Ok(())
}

#[cfg(test)]
fn remove_layer_with_artwork(
    layers: &RefCell<LayerStore>,
    artwork: &mut Option<ArtworkStore>,
    index: usize,
) -> Result<Option<LayerStore>, String> {
    let name = layers.borrow().names().get(index).cloned();
    let Some(name) = name.filter(|name| name != "Base") else {
        return Ok(None);
    };
    artwork
        .as_mut()
        .ok_or("Artwork storage is unavailable; repair it and restart.")?
        .remove_layer(&name)
        .map_err(|error| error.to_string())?;
    Ok(remove_selected_layer(layers, index))
}

fn register_picture(artwork: &ArtworkUi, target: ArtworkTarget, picture: &Picture) {
    artwork
        .pictures
        .borrow_mut()
        .push((target, picture.clone()));
}

fn connect_artwork_selection(
    button: &Button,
    picker: &gtk::DropDown,
    artwork: &ArtworkUi,
    target: ArtworkTarget,
) {
    let (picker, artwork) = (picker.clone(), artwork.clone());
    button.connect_clicked(move |_| {
        let targets = appearance_targets(&artwork.layers.borrow());
        match targets.iter().position(|item| *item == target) {
            Some(index) => picker.set_selected(index as u32),
            // Keys are not in the picker; their right-click menu reads this target.
            None => {
                artwork.selected_target.set(target);
                if let Some(editor) = artwork.text_editor.borrow().upgrade() {
                    editor.load_context(false);
                }
            }
        }
    });
}

fn studio_heading(text: &str) -> Label {
    let heading = Label::builder()
        .label(text)
        .accessible_role(gtk::AccessibleRole::Heading)
        .hexpand(true)
        .xalign(0.0)
        .build();
    heading.add_css_class("studio-heading");
    heading
}

/// The visible caption and the tooltip identify the same action.
fn binding_tool(icon: &str, name: &str, explanation: &str) -> Button {
    let button = ui::button(icon, name);
    button.set_tooltip_text(Some(&format!("{name}\n{explanation}")));
    button
}

/// Everything a preview's controls are connected to, again after each rebuild.
struct PreviewWiring {
    ui: BindingUi,
    layers: Rc<RefCell<LayerStore>>,
    artwork: ArtworkUi,
    runtime: feature_runtime::FeatureRuntime,
    text_editor: Rc<button_text_editor::ButtonTextEditor>,
    root: glib::WeakRef<GtkBox>,
    heading: Label,
    save: Button,
    target_picker: gtk::DropDown,
    actions_page: GtkBox,
    dials_page: GtkBox,
    /// The catalog's search and open categories survive a model change.
    catalog: action_catalog::CatalogMemory,
}

impl PreviewWiring {
    fn connect(&self, view: &preview::PreviewView) {
        let keys = view.key_widgets();
        if let Some(root) = self.root.upgrade() {
            button_swap::connect(&keys, &self.artwork, &self.runtime, &root);
        }
        {
            // Right-click selects the key like a left click would, unless it already is.
            let ui = self.ui.clone();
            let artwork = self.artwork.clone();
            let weak_keys: Vec<_> = keys.iter().map(ObjectExt::downgrade).collect();
            self.text_editor.connect_context_menu(
                &keys,
                Rc::new(move |index| {
                    let number = (index + 1) as u8;
                    let current = ui.control_kind() == ControlKind::Button
                        && ui.control_number() == Some(number);
                    if !current {
                        if let Some(button) = weak_keys
                            .get(index)
                            .and_then(glib::WeakRef::upgrade)
                            .and_then(|key| key.downcast::<Button>().ok())
                        {
                            button.emit_clicked();
                        }
                    }
                    artwork.selected_target.get() == ArtworkTarget::Keypad(number)
                }),
            );
        }
        let model = view.model();
        self.follow_model(model);
        // Every key and dial of the model takes catalog and preset drops.
        if let Some(widgets) = view.catalog_widgets() {
            replace_page(
                &self.actions_page,
                &action_catalog::connect(
                    widgets.clone(),
                    &self.catalog,
                    &self.ui,
                    &self.layers,
                    &self.heading,
                    &self.save,
                ),
            );
            if model.dials > 0 {
                replace_page(
                    &self.dials_page,
                    &dial_presets::connect(
                        widgets,
                        &self.ui,
                        &self.layers,
                        &self.heading,
                        &self.runtime,
                        &self.artwork,
                    ),
                );
            }
        }
    }

    /// The Appearance picker lists the strip and the sections of the model.
    fn follow_model(&self, model: &'static sdeck_plus::device_model::DeviceModel) {
        let Some(list) = self
            .target_picker
            .model()
            .and_then(|model| model.downcast::<gtk::StringList>().ok())
        else {
            return;
        };
        let names: Vec<String> = {
            let layers = self.layers.borrow();
            if layers.model().id == model.id {
                // The shown touch page's merged sections are listed once.
                appearance_names(&layers)
            } else {
                ArtworkTarget::touch_for(model)
                    .into_iter()
                    .map(|target| touch_target_label(model, target))
                    .collect()
            }
        };
        let shown: Vec<String> = (0..list.n_items())
            .filter_map(|index| list.string(index).map(|name| name.to_string()))
            .collect();
        if shown != names {
            replace_string_list(&list, &names);
            self.target_picker.set_selected(0);
        }
    }
}

/// Make `child` the only content of `page`.
fn replace_page(page: &GtkBox, child: &GtkBox) {
    while let Some(old) = page.first_child() {
        page.remove(&old);
    }
    page.append(child);
}

fn touch_target_label(
    model: &sdeck_plus::device_model::DeviceModel,
    target: ArtworkTarget,
) -> String {
    match target {
        ArtworkTarget::Keypad(key) => format!("Key {key}"),
        ArtworkTarget::TouchStripBackground if model.has_info_window() => "Info window".into(),
        ArtworkTarget::TouchStripBackground if model.has_keypad_background() => "Background".into(),
        ArtworkTarget::TouchStripBackground => "Touch strip background".into(),
        ArtworkTarget::EncoderZone(zone) => format!("Touch zone {zone}"),
    }
}

/// The Appearance picker's targets on the shown touch page: the strip and
/// its sections, a merged section once (as its first section) and none of
/// the sections a merge takes in.
fn appearance_targets(layers: &LayerStore) -> Vec<ArtworkTarget> {
    let merged = layers.merged_sections(layers.active());
    ArtworkTarget::touch_for(layers.model())
        .into_iter()
        .filter(|target| match target {
            ArtworkTarget::EncoderZone(zone) => {
                !merged.iter().any(|span| span.absorbed().contains(zone))
            }
            _ => true,
        })
        .collect()
}

/// A target's name in the Appearance picker: a merged section names the
/// sections it covers ("Touch zones 2–3").
fn appearance_label(layers: &LayerStore, target: ArtworkTarget) -> String {
    match target {
        ArtworkTarget::EncoderZone(zone) => match layers.merged_section(layers.active(), zone) {
            Some(span) => format!("Touch zones {}–{}", span.first, span.last),
            None => touch_target_label(layers.model(), target),
        },
        _ => touch_target_label(layers.model(), target),
    }
}

/// The Appearance picker's names for the shown touch page.
fn appearance_names(layers: &LayerStore) -> Vec<String> {
    appearance_targets(layers)
        .into_iter()
        .map(|target| appearance_label(layers, target))
        .collect()
}

/// Make the Appearance picker list the targets of the shown touch page after
/// its merges changed, keeping the chosen target: a section a merge took in
/// becomes the merge, a key (chosen from the preview, never listed) stays.
fn refresh_appearance_targets(picker: &gtk::DropDown, artwork: &ArtworkUi) {
    let Some(list) = picker
        .model()
        .and_then(|model| model.downcast::<gtk::StringList>().ok())
    else {
        return;
    };
    let (targets, names, chosen) = {
        let layers = artwork.layers.borrow();
        let chosen = match artwork.selected_target.get() {
            ArtworkTarget::EncoderZone(zone) => {
                ArtworkTarget::EncoderZone(layers.section_span(layers.active(), zone).first)
            }
            other => other,
        };
        (
            appearance_targets(&layers),
            appearance_names(&layers),
            chosen,
        )
    };
    let shown: Vec<String> = (0..list.n_items())
        .filter_map(|index| list.string(index).map(|name| name.to_string()))
        .collect();
    if shown == names {
        return;
    }
    let previous = artwork.selected_target.get();
    replace_string_list(&list, &names);
    let index = targets.iter().position(|target| *target == chosen);
    picker.set_selected(index.unwrap_or(0) as u32);
    let chosen = match (index, chosen) {
        (Some(_), chosen) | (None, chosen @ ArtworkTarget::Keypad(_)) => chosen,
        (None, _) => targets
            .first()
            .copied()
            .unwrap_or(ArtworkTarget::TouchStripBackground),
    };
    artwork.selected_target.set(chosen);
    if chosen != previous {
        if let Some(editor) = artwork.text_editor.borrow().upgrade() {
            editor.load_context(false);
        }
    }
}

fn add_artwork_controls(
    parent: &GtkBox,
    window: &ApplicationWindow,
    artwork: &ArtworkUi,
) -> gtk::DropDown {
    let targets = gtk::StringList::new(
        &appearance_names(&artwork.layers.borrow())
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
    );
    let picker = gtk::DropDown::new(Some(targets), gtk::Expression::NONE);
    picker.add_css_class("artwork-target");
    let layers = artwork.layers.clone();
    let target_layers = artwork.layers.clone();
    let marker_layers = artwork.layers.clone();
    binding_icon::target_dropdown(
        &picker,
        Rc::new(move || appearance_targets(&target_layers.borrow())),
        Rc::new(move |target| {
            let layers = layers.borrow();
            let layer = layers.active();
            let action = match target {
                ArtworkTarget::Keypad(key) => layers.binding(layer, &Trigger::KeyPress(key)),
                ArtworkTarget::EncoderZone(zone) => layers
                    .binding(layer, &Trigger::ZoneTap(zone))
                    .or_else(|| layers.binding(layer, &Trigger::ZonePress(zone))),
                ArtworkTarget::TouchStripBackground => None,
            }?;
            let icon = BindingIcon::for_action(&action);
            icon.shown_on_controls()
                .then(|| (icon, sdeck_plus::binding_editor::action_caption(&action)))
        }),
        Rc::new(move || {
            let layers = marker_layers.borrow();
            (
                layers.model(),
                layers.merged_sections(layers.active()).to_vec(),
            )
        }),
    );
    parent.append(&labeled("Artwork target (active page)", &picker));
    let artwork_selection = artwork.clone();
    picker.connect_selected_notify(move |picker| {
        let targets = appearance_targets(&artwork_selection.layers.borrow());
        if let Some(target) = targets.get(picker.selected() as usize) {
            artwork_selection.selected_target.set(*target);
            if let Some(editor) = artwork_selection.text_editor.borrow().upgrade() {
                editor.load_context(false);
            }
        }
    });
    let controls = GtkBox::new(Orientation::Horizontal, 4);
    controls.add_css_class("artwork-controls");
    let choose = ui::button("image-x-generic-symbolic", "Image…");
    choose.set_tooltip_text(Some(
        "Choose an image for the current keypad or profile touchscreen page",
    ));
    let clear = ui::button("edit-clear-symbolic", "Clear");
    clear.set_tooltip_text(Some(
        "Clear the image on the current keypad or profile touchscreen page",
    ));
    controls.append(&choose);
    controls.append(&clear);
    parent.append(&controls);

    let available = artwork.store.borrow().is_some();
    choose.set_sensitive(available);
    clear.set_sensitive(available);
    let (parent_window, artwork_ref) = (window.clone(), artwork.clone());
    choose.connect_clicked(move |_| choose_artwork_image(&parent_window, &artwork_ref));
    let (parent_window, artwork_ref) = (window.clone(), artwork.clone());
    clear.connect_clicked(move |_| clear_artwork_image(&parent_window, &artwork_ref));
    picker
}

/// Ask for an image and assign it to the selected control.
fn choose_artwork_image(parent_window: &ApplicationWindow, artwork_ref: &ArtworkUi) {
    let owner = artwork_ref.capture_owner();
    let chooser = FileChooserNative::new(
        Some("Choose artwork"),
        Some(parent_window),
        FileChooserAction::Open,
        Some("Open"),
        Some("Cancel"),
    );
    let image_filter = gtk::FileFilter::new();
    image_filter.set_name(Some("PNG, JPG/JPEG and GIF images"));
    image_filter.add_mime_type("image/png");
    image_filter.add_mime_type("image/jpeg");
    image_filter.add_mime_type("image/gif");
    chooser.add_filter(&image_filter);
    let supported_filter = gtk::FileFilter::new();
    supported_filter.set_name(Some("All supported image formats"));
    supported_filter.add_pixbuf_formats();
    chooser.add_filter(&supported_filter);
    let artwork = artwork_ref.clone();
    let error_parent = parent_window.clone();
    chooser.connect_response(move |dialog, response| {
        if response == ResponseType::Accept {
            if let Some(path) = dialog.file().and_then(|file| file.path()) {
                if let Err(error) = artwork.import(&owner, &path) {
                    show_artwork_error(&error_parent, &format!("Could not assign image: {error}"));
                }
            }
        }
    });
    chooser.show();
}

/// Remove the image of the selected control on the active page.
fn clear_artwork_image(parent_window: &ApplicationWindow, artwork: &ArtworkUi) {
    let layer = {
        let layers = artwork.layers.borrow();
        layers
            .artwork_owner(layers.active(), artwork.selected_target.get())
            .to_owned()
    };
    let cleared = {
        let mut store = artwork.store.borrow_mut();
        store
            .as_mut()
            .ok_or_else(|| "Artwork storage is unavailable".to_owned())
            .and_then(|store| {
                store
                    .clear_in_layer(&layer, artwork.selected_target.get())
                    .map_err(|error| error.to_string())
            })
    };
    match cleared {
        Ok(()) => artwork.refresh(true),
        Err(error) => {
            show_artwork_error(parent_window, &format!("Could not clear artwork: {error}"))
        }
    }
}

#[cfg(test)]
fn desired_artwork_commands(store: &ArtworkStore, layer: &str) -> Vec<ArtworkCommand> {
    desired_artwork_commands_for_owners(store, layer, layer, &|_| None)
}

/// `plugin_image` gives the default image of the enabled plugin action a key
/// or touch section stands for, shown where it has no picture of its own.
fn desired_artwork_commands_for_owners(
    store: &ArtworkStore,
    layer: &str,
    touch_owner: &str,
    plugin_image: &dyn Fn(ArtworkTarget) -> Option<std::path::PathBuf>,
) -> Vec<ArtworkCommand> {
    let model = store.model();
    // The page's keypad background (the Stream Deck Classic's): sent whole,
    // and each key without artwork of its own shows its share of it. A page
    // without one plans none (see `ArtworkUi::keypad_background_first`).
    let background = model
        .has_keypad_background()
        .then(|| store.assigned_path_in_layer(touch_owner, ArtworkTarget::TouchStripBackground))
        .flatten();
    let mut commands = Vec::new();
    if let Some(path) = &background {
        commands.push(ArtworkCommand::Assign {
            target: ArtworkTarget::TouchStripBackground,
            path: path.clone(),
        });
    }
    commands.extend(model.key_numbers().map(|key| {
        let target = ArtworkTarget::Keypad(key);
        let path = store
            .assigned_path_in_layer(layer, target)
            .or_else(|| {
                background.as_deref().and_then(|background| {
                    sdeck_plus::image_output::keypad_background_crop(model, background, key)
                })
            })
            .or_else(|| plugin_image(target));
        if let Some(text) = store.button_text_in_layer(layer, target) {
            return ArtworkCommand::ComposeButton {
                key,
                path,
                text: text.clone(),
            };
        }
        match path {
            Some(path) => ArtworkCommand::Assign { target, path },
            None => ArtworkCommand::Clear { target },
        }
    }));
    commands.extend(touch_strip_commands(store, touch_owner, plugin_image));
    commands
}

/// The strip (or the Neo's window) and its sections; nothing for a model
/// without such a display, whose device would refuse the picture. A section
/// without artwork shows its `plugin_image`, if any.
fn touch_strip_commands(
    store: &ArtworkStore,
    layer: &str,
    plugin_image: &dyn Fn(ArtworkTarget) -> Option<std::path::PathBuf>,
) -> Vec<ArtworkCommand> {
    let mut commands = Vec::new();
    if !store.model().has_strip() {
        return commands;
    }
    let background = store.assigned_path_in_layer(layer, ArtworkTarget::TouchStripBackground);
    match background {
        Some(path) => commands.push(ArtworkCommand::Assign {
            target: ArtworkTarget::TouchStripBackground,
            path,
        }),
        None => commands.push(ArtworkCommand::Clear {
            target: ArtworkTarget::TouchStripBackground,
        }),
    }
    for zone in store.model().zone_numbers() {
        let target = ArtworkTarget::EncoderZone(zone);
        let path = store
            .assigned_path_in_layer(layer, target)
            .or_else(|| plugin_image(target));
        if let Some(path) = path {
            commands.push(ArtworkCommand::Assign { target, path });
        }
    }
    commands
}

fn show_artwork_error(window: &impl IsA<gtk::Window>, message: &str) {
    let dialog = gtk::MessageDialog::builder()
        .transient_for(window)
        .modal(true)
        .message_type(gtk::MessageType::Error)
        .text(message)
        .build();
    ui::style_confirm_dialog(&dialog);
    ui::dismiss_button(dialog.upcast_ref(), "Close", gtk::ResponseType::Close);
    dialog.set_default_response(gtk::ResponseType::Close);
    dialog.connect_response(|dialog, _| dialog.close());
    dialog.show();
}

/// Presents the device connection in plain language: a semantic badge plus a
/// short next step. Technical identifiers and worker diagnostics stay in the
/// tooltip. `last` is the model that was connected last, when there was one.
/// Returns whether the device is connected.
fn show_connection_state(
    status: &Label,
    detail: &Label,
    state: &ConnectionState,
    last: Option<&'static sdeck_plus::device_model::DeviceModel>,
) -> bool {
    use sdeck_plus::device_model::DeviceModel;
    let usb_ids = |pids: String| format!("USB device VID 0FD9 / PID {pids}");
    let every_model = || {
        usb_ids(
            DeviceModel::supported()
                .map(|model| model.pid_list(", "))
                .collect::<Vec<_>>()
                .join(", "),
        )
    };
    // The virtual deck has no USB ids: the app serves it in a web page.
    let usb_id = |model: Option<&DeviceModel>| match model {
        Some(model) if model.is_virtual() => virtual_deck_line(model),
        Some(model) => usb_ids(model.pid_list(" or ")),
        None => every_model(),
    };
    let name = last.map_or("Stream Deck", |model| model.name);
    // Six model names do not fit the header: the tooltip lists the ids.
    let not_connected = "No Stream Deck connected — plug one in".to_owned();
    let (badge, tone, text, hint) = match state {
        ConnectionState::Searching => (
            "Not connected",
            "status-idle",
            not_connected,
            format!("Looking for the {}", every_model()),
        ),
        // Discovery reports a missing device as unavailable on every retry.
        ConnectionState::Unavailable(reason) if reason.starts_with("Device not found") => (
            "Not connected",
            "status-idle",
            not_connected,
            reason.clone(),
        ),
        ConnectionState::Unavailable(reason) => (
            "Unavailable",
            "status-error",
            format!("{name} found but unavailable — hover for details"),
            format!("{reason}\n{}", usb_id(last)),
        ),
        ConnectionState::Disconnected { reason, model, .. } if model.is_virtual() => (
            "Disconnected",
            "status-idle",
            format!("{} turned off — turn it on from the Menu", model.name),
            format!("{reason}\n{}", virtual_deck_line(model)),
        ),
        ConnectionState::Disconnected { reason, .. } => (
            "Disconnected",
            "status-idle",
            format!("{name} disconnected — plug it back in"),
            format!("{reason}\n{}", usb_id(last)),
        ),
        ConnectionState::Connected { model, .. } if model.is_virtual() => (
            "Connected",
            "status-online",
            virtual_deck_line(model),
            format!(
                "{} connected — {} are live\n{} · web page input and artwork active",
                model.name,
                model.live_controls(),
                virtual_deck_line(model)
            ),
        ),
        ConnectionState::Connected { model, .. } => (
            "Connected",
            "status-online",
            format!(
                "{} connected — {} are live",
                model.name,
                model.live_controls()
            ),
            format!("{} · HID input and artwork active", usb_id(Some(model))),
        ),
    };
    paint_status(status, detail, (badge, tone), &text, &hint);
    state.is_connected()
}

/// "Virtual Deck — served at http://192.168.1.50:8765/" while the Virtual
/// Deck is on, in place of USB ids (the model's name, L50).
fn virtual_deck_line(model: &sdeck_plus::device_model::DeviceModel) -> String {
    match virtual_deck_ui::served_at() {
        Some(url) => format!("{} — served at {url}", model.name),
        None => format!("{} — served by this app in a web page", model.name),
    }
}

fn paint_status(
    status: &Label,
    detail: &Label,
    (badge, tone): (&str, &str),
    text: &str,
    hint: &str,
) {
    status.set_text(badge);
    for class in ["status-idle", "status-online", "status-error"] {
        status.remove_css_class(class);
    }
    status.add_css_class(tone);
    detail.set_text(text);
    for label in [status, detail] {
        label.set_tooltip_text(Some(hint));
    }
}

/// The header while several devices are connected: each model once, with a
/// count when two units of one model are plugged in.
fn show_connected_devices(
    status: &Label,
    detail: &Label,
    models: &[&'static sdeck_plus::device_model::DeviceModel],
) {
    // Supported order, whichever plugged in first; the virtual deck comes last.
    let grouped: Vec<(&'static sdeck_plus::device_model::DeviceModel, usize)> =
        sdeck_plus::device_model::DeviceModel::connectable()
            .filter_map(|model| {
                let count = models.iter().filter(|known| **known == model).count();
                (count > 0).then_some((model, count))
            })
            .collect();
    let names: Vec<String> = grouped
        .iter()
        .map(|(model, count)| match count {
            1 => model.name.to_owned(),
            count => format!("{} x{count}", model.name),
        })
        .collect();
    let list = match names.as_slice() {
        [] => String::new(),
        [only] => only.clone(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    };
    let pids: Vec<String> = grouped
        .iter()
        .filter(|(model, _)| !model.is_virtual())
        .map(|(model, _)| model.pid_list(" or "))
        .collect();
    let connected: Vec<_> = grouped.iter().map(|(model, _)| *model).collect();
    let text = format!(
        "{list} connected — {} are live",
        sdeck_plus::device_model::DeviceModel::live_controls_of(&connected)
    );
    // The line may be ellipsized: the tooltip carries the whole sentence.
    let mut hint = text.clone();
    if !pids.is_empty() {
        hint.push_str(&format!(
            "\nUSB device VID 0FD9 / PID {} · HID input and artwork active",
            pids.join(" and ")
        ));
    }
    for (model, _) in grouped.iter().filter(|(model, _)| model.is_virtual()) {
        hint.push('\n');
        hint.push_str(&virtual_deck_line(model));
    }
    paint_status(status, detail, ("Connected", "status-online"), &text, &hint);
}

/// The preview control for the zero-based input `index`, if the shown model
/// has it; input from controls it lacks is ignored.
fn control_at(
    preview: &preview::PreviewView,
    control: fn(u8) -> ControlRef,
    index: usize,
) -> Option<gtk::Widget> {
    let number = u8::try_from(index.checked_add(1)?).ok()?;
    preview.control(control(number))
}

fn set_pressed(widget: &gtk::Widget, pressed: bool) {
    if pressed {
        widget.add_css_class("control-pressed");
    } else {
        widget.remove_css_class("control-pressed");
    }
}

/// Briefly highlights a control for momentary input such as rotation or taps.
fn flash(widget: &gtk::Widget, class: &'static str) {
    widget.add_css_class(class);
    let widget = widget.downgrade();
    glib::timeout_add_local_once(Duration::from_millis(300), move || {
        if let Some(widget) = widget.upgrade() {
            widget.remove_css_class(class);
        }
    });
}

/// Flash the sections the touch from `from_x` to `to_x` crosses; sections the
/// preview has no widget for are ignored. A touch on a section of a merge
/// flashes the merge: the widget of its first section, which covers it.
fn flash_zones_in(
    zone_width: u32,
    zones: &[gtk::Widget],
    merged: &[SectionSpan],
    from_x: u16,
    to_x: u16,
) {
    let width = zone_width.max(1);
    let last = zones.len().saturating_sub(1);
    let section =
        |x: u16| usize::try_from(u32::from(x) / width).map_or(last, |zone| zone.min(last));
    let mut flashed = None;
    for zone in section(from_x)..=section(to_x) {
        let number = u8::try_from(zone + 1).unwrap_or(u8::MAX);
        let shown = merged
            .iter()
            .find(|span| span.contains(number))
            .map_or(number, |span| span.first);
        if flashed == Some(shown) {
            continue;
        }
        flashed = Some(shown);
        if let Some(widget) = zones.get(usize::from(shown) - 1) {
            flash(widget, "control-touched");
        }
    }
}

/// [`flash_zones_in`] for the Stream Deck +'s 200 px sections, none merged.
#[cfg(test)]
fn flash_zones(zones: &[gtk::Widget], from_x: u16, to_x: u16) {
    flash_zones_in(
        sdeck_plus::device_model::PLUS.zone_px().0,
        zones,
        &[],
        from_x,
        to_x,
    );
}

/// The merged touch sections of the page `layers` shows.
fn active_merges(layers: &RefCell<LayerStore>) -> Vec<SectionSpan> {
    let layers = layers.borrow();
    layers.merged_sections(layers.active()).to_vec()
}

fn set_active(label: &Label, active: bool) {
    // Hidden key/dial labels retain state; their surface renders the live highlight.
    if !label.is_visible() {
        if let Some(surface) = label.parent() {
            if active {
                surface.add_css_class("control-active");
            } else {
                surface.remove_css_class("control-active");
            }
        }
    }
    if active {
        label.add_css_class("control-active");
    } else {
        label.remove_css_class("control-active");
    }
}

#[cfg(test)]
fn parse_trigger(value: &str) -> Result<Trigger, ()> {
    let parts: Vec<_> = value.trim().split(':').collect();
    match parts.as_slice() {
        ["k", n] => n.parse::<u8>().map(Trigger::KeyPress).map_err(|_| ()),
        ["b", n] => n.parse::<u8>().map(Trigger::EncoderPress).map_err(|_| ()),
        ["r", n, "+"] => Ok(Trigger::EncoderClockwise(n.parse().map_err(|_| ())?)),
        ["r", n, "-"] => Ok(Trigger::EncoderCounterClockwise(n.parse().map_err(|_| ())?)),
        ["r", n, ticks] => Ok(Trigger::Rotation(
            n.parse().map_err(|_| ())?,
            ticks.parse().map_err(|_| ())?,
        )),
        ["tap"] => Ok(Trigger::TouchTap),
        ["press"] => Ok(Trigger::TouchPress),
        ["flick"] => Ok(Trigger::TouchFlick),
        ["swipe", "left"] => Ok(Trigger::TouchSwipe(
            sdeck_plus::layers::SwipeDirection::Left,
        )),
        ["swipe", "right"] => Ok(Trigger::TouchSwipe(
            sdeck_plus::layers::SwipeDirection::Right,
        )),
        ["swipe", "up"] => Ok(Trigger::TouchSwipe(sdeck_plus::layers::SwipeDirection::Up)),
        ["swipe", "down"] => Ok(Trigger::TouchSwipe(
            sdeck_plus::layers::SwipeDirection::Down,
        )),
        _ => Err(()),
    }
}

#[cfg(test)]
fn parse_action(value: &str) -> Result<Action, ()> {
    let value = value.trim();
    if let Some(target) = value.strip_prefix("switch:") {
        return Ok(Action::SwitchLayer(target.trim().to_owned()));
    }
    if let Some(name) = value.strip_prefix("emit:") {
        return Ok(Action::Emit(name.to_owned()));
    }
    if let Some(command) = value.strip_prefix("launch:") {
        let mut parts = command.split('|');
        let executable = parts.next().filter(|s| !s.is_empty()).ok_or(())?;
        return Ok(Action::Launch {
            executable: executable.into(),
            args: parts.map(str::to_owned).collect(),
        });
    }
    if let Some(command) = value.strip_prefix("command:") {
        return Ok(Action::Command(command.to_owned()));
    }
    if let Some(key) = value.strip_prefix("key:") {
        return Ok(Action::KeyPress {
            key: key.trim().to_owned(),
        });
    }
    if let Some(shortcut) = value.strip_prefix("shortcut:") {
        let (modifiers, key) = shortcut.split_once(':').ok_or(())?;
        let modifiers = modifiers
            .split('+')
            .map(str::trim)
            .filter(|modifier| !modifier.is_empty())
            .map(str::to_owned)
            .collect();
        return Ok(Action::Shortcut {
            modifiers,
            key: key.trim().to_owned(),
        });
    }
    Err(())
}

// GTK's cover fit mirrors the device's aspect-preserving center crop.
fn artwork_picture() -> Picture {
    let picture = Picture::new();
    picture.set_can_shrink(true);
    picture.set_hexpand(true);
    picture.set_vexpand(true);
    picture.set_content_fit(gtk::ContentFit::Cover);
    picture
}

fn card() -> GtkBox {
    let panel = GtkBox::new(Orientation::Vertical, 4);
    panel.add_css_class("card");
    panel
}

/// The caption label inside a stack-switcher button.
fn descendant_label(widget: &gtk::Widget) -> Option<Label> {
    if let Ok(label) = widget.clone().downcast::<Label>() {
        return Some(label);
    }
    let mut child = widget.first_child();
    while let Some(next) = child {
        if let Some(found) = descendant_label(&next) {
            return Some(found);
        }
        child = next.next_sibling();
    }
    None
}

fn install_style(window: &ApplicationWindow) {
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
mod tests {
    use super::*;
    use sdeck_plus::layers::SwipeDirection;
    use std::sync::Mutex;
    pub(crate) mod accessible_name;
    mod action_catalog_tests;
    mod asset_link_save_tests;
    mod audit_layout_tests;
    mod binding_icon_tests;
    mod binding_toolbar_tests;
    mod button_swap_tests;
    mod button_system_tests;
    mod button_text_popup_tests;
    mod catalog_beside_preview_tests;
    mod catalog_overwrite_tests;
    mod classic_background_ui_tests;
    mod configuration_transfer_tests;
    mod confirm_menu_tests;
    mod control_feedback_tests;
    mod control_remove_tests;
    mod device_roots_tests;
    mod dial_action_tests;
    mod dial_preset_tests;
    mod documentation_screenshots;
    mod feedback_banner_tests;
    mod folder_panel_tests;
    mod hover_help_tests;
    mod key_hold_integration_tests;
    mod key_hold_ui_tests;
    mod library_gutter_tests;
    mod live_info_tests;
    mod merged_sections_editor_tests;
    mod merged_sections_tests;
    mod mixed_model_tests;
    mod model_sections_tests;
    mod model_selector_tests;
    mod model_session_tests;
    mod multi_action_catalog_tests;
    mod multi_action_editor_tests;
    mod multi_action_runtime_tests;
    mod multimedia_action_tests;
    mod neo_window_ui_tests;
    mod obs_dial_tests;
    mod obs_fake;
    mod obs_source_tests;
    mod open_failure_message_tests;
    mod organize_popover_tests;
    mod page_return_tests;
    mod page_ui_tests;
    mod plugin_add_ui_tests;
    mod plugin_image_tests;
    mod plugin_live_value_tests;
    mod plugin_remove_ui_tests;
    mod plugin_section_capture_tests;
    mod plugin_startup_order_tests;
    mod plugin_ui_tests;
    mod plugin_value_tests;
    mod popup_design_tests;
    mod preview_layout_tests;
    mod preview_model_tests;
    #[path = "profile_manager_tests.rs"]
    mod profile_manager_tests;
    mod profile_organize_dialog_tests;
    mod profile_row_tests;
    mod rail_tests;
    #[path = "shortcut_reference_tests.rs"]
    mod shortcut_reference_tests;
    mod shortcut_table_tests;
    mod simulated_device_tests;
    mod studio_sidebar_tests;
    mod timer_countdown_tests;
    mod timer_notification_tests;
    mod touch_button_ui_tests;
    mod touchscreen_tests;
    mod tray_startup;
    mod two_device_tests;
    mod type_text_keys_tests;
    mod ui_refresh_tests;
    mod update_check;
    mod update_install;
    mod virtual_background_preview_tests;
    mod virtual_deck_ui_tests;
    mod volume_step_tests;
    mod xl_editor_tests;
    mod xl_event_safety_tests;

    include!("button_text_editor_tests.rs");

    fn run_gtk_test(test: fn()) {
        if std::env::var_os("DISPLAY").is_none() && std::env::var_os("WAYLAND_DISPLAY").is_none() {
            return;
        }
        // A mutex serializes calls but libtest still gives each test a new thread.
        // gtk-rs dispatches the entire body to one owner and resumes panics here.
        gtk::test_synced(test);
    }

    #[test]
    fn gtk_dispatch_preserves_owner_and_propagates_panics() {
        run_gtk_test(|| assert!(gtk::is_initialized_main_thread()));
        if std::env::var_os("DISPLAY").is_none() && std::env::var_os("WAYLAND_DISPLAY").is_none() {
            return;
        }
        let owner = gtk::test_synced(|| thread::current().id());
        let panic = std::panic::catch_unwind(|| run_gtk_test(|| panic!("GTK test sentinel")))
            .expect_err("GTK assertions must fail the calling test");
        assert_eq!(panic.downcast_ref::<&str>(), Some(&"GTK test sentinel"));
        let next_owner = thread::spawn(|| gtk::test_synced(|| thread::current().id()))
            .join()
            .unwrap();
        assert_eq!(owner, next_owner, "a panic must not poison later dispatch");
    }

    fn init_gtk_for_test() -> bool {
        if std::env::var_os("DISPLAY").is_none() && std::env::var_os("WAYLAND_DISPLAY").is_none() {
            return false;
        }
        gtk::init().expect("GTK initialization failed despite an advertised display");
        true
    }

    fn test_binding_ui() -> Option<BindingUi> {
        if !init_gtk_for_test() {
            return None;
        }
        // Pixel assertions inspect final states, not theme transition timing.
        gtk::Settings::default()
            .expect("GTK settings")
            .set_gtk_enable_animations(false);
        let layer_model = gtk::StringList::new(&["Base"]);
        let layer_picker = gtk::DropDown::new(Some(layer_model.clone()), gtk::Expression::NONE);
        let control_model = gtk::StringList::new(&[
            "Button",
            "Encoder",
            "Touchpad",
            "Touch button",
            "Info window",
        ]);
        let control_picker = gtk::DropDown::new(Some(control_model), gtk::Expression::NONE);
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
        let action_picker = gtk::DropDown::new(Some(action_model), gtk::Expression::NONE);
        action_picker.set_selected(7);
        let layer_target_model = gtk::StringList::new(&["Base"]);
        let layer_target_picker =
            gtk::DropDown::new(Some(layer_target_model.clone()), gtk::Expression::NONE);
        let text_entry = Entry::new();
        let application_entry = Entry::new();
        let args_view = TextView::new();
        let [ctrl_mod, alt_mod, shift_mod, super_mod] =
            ["Ctrl", "Alt", "Shift", "Super"].map(modifier_toggle);
        let control_number_row = labeled("Number", &control_number_picker);
        let layer_target_row = labeled("Destination profile or page", &layer_target_picker);
        let text_row = labeled("Command / key / shortcut key / event name", &text_entry);
        let application_row = labeled("Application executable", &application_entry);
        let args_scroller = gtk::ScrolledWindow::builder().child(&args_view).build();
        let args_row = labeled("Application arguments", &args_scroller);
        let modifier_buttons = GtkBox::new(Orientation::Horizontal, 8);
        modifier_buttons.append(&super_mod);
        modifier_buttons.append(&shift_mod);
        modifier_buttons.append(&ctrl_mod);
        modifier_buttons.append(&alt_mod);
        let modifier_row = labeled("Shortcut modifiers", &modifier_buttons);
        Some(BindingUi::new(
            layer_picker,
            layer_model,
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
            Label::new(None),
            control_number_row,
            layer_target_row,
            text_row,
            application_row,
            args_row,
            modifier_row,
            ui::Toast::new(),
        ))
    }

    #[test]
    fn binding_editor_hides_labeled_rows_for_inactive_controls_and_actions() {
        run_gtk_test(assert_binding_editor_hides_labeled_rows);
    }

    fn assert_binding_editor_hides_labeled_rows() {
        let Some(ui) = test_binding_ui() else {
            assert!(
                std::env::var_os("DISPLAY").is_none()
                    && std::env::var_os("WAYLAND_DISPLAY").is_none(),
                "GTK initialization failed despite an advertised display session"
            );
            eprintln!("skipping GTK widget visibility test: no display session available");
            return;
        };
        let mut lifecycle = DeviceLifecycle::default();
        let fired = Rc::new(Cell::new(false));
        let callback_fired = fired.clone();
        lifecycle.polling = Some(glib::idle_add_local(move || {
            callback_fired.set(true);
            glib::ControlFlow::Continue
        }));
        let app = Application::new(None::<&str>, gtk::gio::ApplicationFlags::NON_UNIQUE);
        app.register(None::<&gtk::gio::Cancellable>).unwrap();
        app_icon::register().unwrap();
        assert!(
            gtk::IconTheme::for_display(&gtk::gdk::Display::default().unwrap()).has_icon(APP_NAME)
        );
        let icon = app_icon::tray_pixmap().unwrap();
        assert_eq!(
            (icon.width, icon.height, icon.data.len()),
            (64, 64, 64 * 64 * 4)
        );
        let window = ApplicationWindow::builder().application(&app).build();
        let lifecycle = Rc::new(RefCell::new(lifecycle));
        install_device_cleanup(&app, lifecycle.clone());
        let quit = gtk::gio::SimpleAction::new("quit", None);
        quit.connect_activate(glib::clone!(
            #[weak]
            app,
            move |_, _| app.quit()
        ));
        app.add_action(&quit);
        let close_preference = tray::install_close_preference(&app, true);
        window.set_widget_name("configuration");
        configure_window_close(&window, &app);
        window.present();
        // These calls must reuse the existing window, before configuration I/O
        // or worker startup. No device or user configuration is accessed here.
        build_ui(&app);
        build_ui(&app);
        assert_eq!(app.windows().len(), 1);
        assert!(lifecycle.borrow().polling.is_some());
        window.close();
        assert!(!window.is_visible());
        assert!(lifecycle.borrow().polling.is_some());
        build_ui(&app);
        assert!(window.is_visible());
        assert_eq!(app.windows().len(), 1);
        tray::apply_close_preference(&app, &close_preference, false);
        assert!(!window.hides_on_close());
        assert!(!keep_running_on_close(&app));
        tray::apply_close_preference(&app, &close_preference, true);
        assert!(window.hides_on_close());
        let preference_root =
            std::env::temp_dir().join(format!("sdeck-tray-gtk-{}", std::process::id()));
        std::fs::create_dir(&preference_root).unwrap();
        let preference_path = preference_root.join("tray.json");
        std::fs::write(&preference_path, b"malformed").unwrap();
        assert!(
            tray::save_close_preference(&app, &close_preference, &preference_path, false).is_err()
        );
        assert!(keep_running_on_close(&app));
        assert!(window.hides_on_close());
        assert_eq!(std::fs::read(&preference_path).unwrap(), b"malformed");
        std::fs::remove_file(&preference_path).unwrap();
        std::fs::write(preference_path.with_extension("json.tmp"), b"occupied").unwrap();
        assert!(
            tray::save_close_preference(&app, &close_preference, &preference_path, false).is_err()
        );
        assert!(keep_running_on_close(&app));
        assert!(window.hides_on_close());
        std::fs::remove_file(preference_path.with_extension("json.tmp")).unwrap();
        tray::save_close_preference(&app, &close_preference, &preference_path, false).unwrap();
        assert!(!keep_running_on_close(&app));
        assert!(!window.hides_on_close());
        assert!(!tray_preference::load(&preference_path).unwrap());
        tray::save_close_preference(&app, &close_preference, &preference_path, true).unwrap();
        std::fs::remove_dir_all(preference_root).unwrap();
        tray::show_about(&app);
        tray::show_about(&app);
        assert_eq!(app.windows().len(), 2);
        if let Some(directory) = std::env::var_os("STREAMDECK_TRAY_QA_DIR") {
            let directory = std::path::PathBuf::from(directory);
            std::fs::create_dir_all(&directory).unwrap();
            let settings = gtk::Settings::default().unwrap();
            let original = settings.is_gtk_application_prefer_dark_theme();
            let original_theme = settings.gtk_theme_name();
            let about = app
                .windows()
                .into_iter()
                .find(|dialog| dialog.widget_name() == "about")
                .unwrap();
            for (name, dark) in [("light", false), ("dark", true)] {
                settings.set_gtk_theme_name(Some(if dark { "Adwaita-dark" } else { "Adwaita" }));
                settings.set_gtk_application_prefer_dark_theme(dark);
                rendered_texture(&window, &about)
                    .save_to_png(directory.join(format!("about-{name}.png")))
                    .unwrap();
            }
            settings.set_gtk_application_prefer_dark_theme(original);
            settings.set_gtk_theme_name(original_theme.as_deref());
        }
        window.close();
        build_ui_with_visibility(&app, false);
        assert!(!window.is_visible());
        build_ui(&app);
        assert!(window.is_visible());
        assert_eq!(app.windows().len(), 2);
        for dialog in app.windows() {
            if dialog.widget_name() == "about" {
                dialog.close();
            }
        }
        let hold = app.hold();
        let (shutdown_sent, shutdown_received) = mpsc::channel();
        app.connect_shutdown(move |_| shutdown_sent.send(()).unwrap());
        let (worker_sent, worker_received) = mpsc::channel();
        let (layer_sender, layer_receiver) = mpsc::channel();
        lifecycle.borrow_mut().workers.push(LayerWorker {
            sender: layer_sender,
            stop: Default::default(),
            handle: thread::spawn(move || {
                assert!(matches!(
                    layer_receiver.recv().unwrap(),
                    LayerCommand::Shutdown
                ));
                worker_sent.send(()).unwrap();
            }),
        });
        let timed_out = Rc::new(Cell::new(false));
        let deadline_hit = timed_out.clone();
        let deadline_app = app.clone();
        let deadline = glib::timeout_add_local_once(Duration::from_secs(5), move || {
            deadline_hit.set(true);
            deadline_app.quit();
        });
        app.connect_activate(glib::clone!(
            #[weak]
            window,
            #[strong]
            lifecycle,
            #[strong]
            close_preference,
            move |app| {
                window.close();
                assert!(!window.is_visible());
                assert!(lifecycle.borrow().polling.is_some());
                let app = app.clone();
                let lifecycle = lifecycle.clone();
                let close_preference = close_preference.clone();
                let window = window.clone();
                glib::idle_add_local_once(move || {
                    assert!(lifecycle.borrow().polling.is_some());
                    tray::apply_close_preference(&app, &close_preference, false);
                    build_ui(&app);
                    assert!(window.is_visible());
                    assert!(!window.hides_on_close());
                    window.close();
                });
            }
        ));
        assert_eq!(app.run_with_args::<&str>(&[]), glib::ExitCode::SUCCESS);
        assert!(!timed_out.get(), "close must quit even with a tray hold");
        deadline.remove();
        shutdown_received
            .recv_timeout(Duration::from_secs(1))
            .unwrap();
        worker_received
            .recv_timeout(Duration::from_secs(1))
            .unwrap();
        drop(hold);
        assert!(lifecycle.borrow().polling.is_none());
        assert!(lifecycle.borrow().hid.is_none());
        while glib::MainContext::default().pending() {
            glib::MainContext::default().iteration(false);
        }
        eprintln!("GTK lifecycle cleanup executed: checked close retained polling; reopening reused window; unchecked close quit with hold and joined worker; shutdown removed polling (poll fired: {})", fired.get());
        let fallback = Application::new(None::<&str>, gtk::gio::ApplicationFlags::NON_UNIQUE);
        fallback.register(None::<&gtk::gio::Cancellable>).unwrap();
        let fallback_window = ApplicationWindow::builder().application(&fallback).build();
        configure_window_close(&fallback_window, &fallback);
        assert!(!fallback_window.hides_on_close());
        let fallback_hold = fallback.hold();
        let (fallback_sent, fallback_received) = mpsc::channel();
        fallback.connect_shutdown(move |_| fallback_sent.send(()).unwrap());
        fallback.connect_activate(move |_| {
            fallback_window.present();
            fallback_window.close();
        });
        let fallback_timed_out = Rc::new(Cell::new(false));
        let expired = fallback_timed_out.clone();
        let fallback_app = fallback.clone();
        let deadline = glib::timeout_add_local_once(Duration::from_secs(5), move || {
            expired.set(true);
            fallback_app.quit();
        });
        assert_eq!(fallback.run_with_args::<&str>(&[]), glib::ExitCode::SUCCESS);
        assert!(
            !fallback_timed_out.get(),
            "unavailable tray must quit on close"
        );
        deadline.remove();
        fallback_received
            .recv_timeout(Duration::from_secs(1))
            .unwrap();
        drop(fallback_hold);
        eprintln!("GTK tray-unavailable close quit despite application hold");
        assert_shortcut_only_menu(&ui);
        ui.action_picker.set_selected(5);
        ui.update_action_visibility();
        ui.feature_editor.assert_roundtrips();
        assert!(ui.feature_editor.root.is_visible());
        assert!(!ui.layer_target_row.is_visible());
        assert!(!ui.text_row.is_visible());
        assert!(!ui.application_row.is_visible());
        assert!(!ui.args_row.is_visible());
        assert!(!ui.modifier_row.is_visible());
        assert_legacy_keys_load_without_rewriting_and_save_as_shortcuts(&ui);
        assert_unsaved_edits_are_flagged_and_shortcut_is_previewed(&ui);
        assert_discard_prompt_guards_unsaved_edits();
        ui.control_picker.set_selected(2);
        ui.update_for_control(true);
        assert!(ui.control_number_row.is_visible());
        assert_eq!(ui.control_number_model.n_items(), 5);
        ui.control_number_picker.set_selected(0);
        assert_eq!(ui.control_number(), Some(0));
        ui.control_number_picker.set_selected(4);
        assert_eq!(ui.control_number(), Some(4));
        ui.control_number_picker.set_selected(0);

        ui.action_picker.set_selected(0);
        ui.update_action_visibility();
        assert!(ui.layer_target_row.is_visible());
        assert!(!ui.text_row.is_visible());
        assert!(!ui.application_row.is_visible());
        assert!(!ui.args_row.is_visible());
        assert!(!ui.modifier_row.is_visible());

        ui.action_picker.set_selected(2);
        ui.update_action_visibility();
        assert!(!ui.layer_target_row.is_visible());
        assert!(!ui.text_row.is_visible());
        assert!(ui.application_row.is_visible());
        assert!(ui.args_row.is_visible());
        assert!(!ui.modifier_row.is_visible());

        assert_physical_shortcut_widgets(&ui);
        shortcut_reference_tests::assert_reference_dialog();
        profile_organize_dialog_tests::assert_compact_profile_manager();
        control_feedback_tests::assert_control_feedback();
        assert_profile_tabs_and_focus();
        assert_return_to_previous_profile();
        assert_binding_save_toasts();
        assert_select_control_validates_ranges_and_preserves_valid_events();
        assert_direct_button_click_selects_button_8_and_loads_existing_assignment();
        assert_direct_selection_css_is_distinct_from_live_active_state();
        let picture = Picture::new();
        set_picture_path(&picture, Some(std::path::PathBuf::from("previous.png")));
        assert!(picture.is_visible());
        set_picture_path(&picture, None);
        assert!(!picture.is_visible());
        assert!(picture.file().is_none());
        assert_gif_artwork_preview();
        assert_artwork_refresh_switch_and_reconnect();
        assert_button_text_editor();
        eprintln!("GTK artwork preview assertions executed");
        assert_summaries_refresh_for_binding_and_layer_changes(&ui);
        eprintln!("GTK assertions executed: selection, styles, summaries and refresh paths");
        assert!(ui.summaries[0].text().contains("Unassigned"));
        assert_production_layout_fits();
    }

    fn collect_check_buttons(widget: &gtk::Widget, found: &mut Vec<gtk::CheckButton>) {
        if let Some(check) = widget.downcast_ref::<gtk::CheckButton>() {
            found.push(check.clone());
        }
        let mut child = widget.first_child();
        while let Some(current) = child {
            child = current.next_sibling();
            collect_check_buttons(&current, found);
        }
    }

    fn profile_picker(manager: &GtkBox) -> gtk::DropDown {
        let mut child = manager.first_child();
        while let Some(widget) = child {
            if let Some(row) = widget.downcast_ref::<GtkBox>() {
                if row
                    .first_child()
                    .and_then(|child| child.downcast::<Label>().ok())
                    .is_some_and(|label| label.text() == "Profile to edit")
                {
                    return row
                        .last_child()
                        .and_then(|child| child.downcast::<gtk::DropDown>().ok())
                        .unwrap();
                }
            }
            child = widget.next_sibling();
        }
        panic!("the profile picker is part of the Edit profile panel");
    }

    fn profile_names(picker: &gtk::DropDown) -> Vec<String> {
        let model = picker.model().unwrap();
        (0..model.n_items())
            .map(|index| {
                model
                    .item(index)
                    .unwrap()
                    .downcast::<gtk::StringObject>()
                    .unwrap()
                    .string()
                    .to_string()
            })
            .collect()
    }

    fn assert_return_to_previous_profile() {
        let (root, mut store, artwork_store, _) = artwork_fixture("profile-return");
        for name in ["Studio", "Music"] {
            if !store.layers().contains_key(name) {
                store.create(name).unwrap();
            }
        }
        store.select("Base");
        let layers = Rc::new(RefCell::new(store));
        let window = ApplicationWindow::builder()
            .default_width(DEFAULT_WIDTH)
            .default_height(DEFAULT_HEIGHT)
            .build();
        install_style(&window);
        let (output, _device) = mpsc::channel();
        let artwork = ArtworkUi {
            store: Rc::new(RefCell::new(Some(artwork_store))),
            layers: layers.clone(),
            pictures: Rc::new(RefCell::new(Vec::new())),
            output,
            last_layer: Rc::new(RefCell::new(None)),
            chooser_owners: Rc::new(RefCell::new(std::collections::BTreeMap::new())),
            selected_target: Rc::new(Cell::new(ArtworkTarget::Keypad(1))),
            text_editor: Rc::new(RefCell::new(std::rc::Weak::new())),
            info: Rc::default(),
        };
        let (requests, commands) = mpsc::channel();
        let widgets = build_widgets(window.clone(), layers.clone(), artwork, requests);
        window.set_child(Some(&widgets.root));
        window.present();
        let runtime = &widgets.feature_runtime;
        let tabs = runtime.profile_tabs();
        let picker = profile_picker(runtime.management());
        assert_eq!(profile_names(&picker), ["Base", "Music", "Studio"]);
        let mut buttons = Vec::new();
        collect_layout_buttons(widgets.root.upcast_ref(), &mut buttons);
        for body in profile_dialog_bodies(&window) {
            collect_layout_buttons(&body, &mut buttons);
        }
        let save = buttons
            .iter()
            .find(|button| button_caption(button).as_deref() == Some("Save changes"))
            .unwrap();
        let mut entries = Vec::new();
        collect_entries(widgets.root.upcast_ref(), &mut entries);
        for body in profile_dialog_bodies(&window) {
            collect_entries(&body, &mut entries);
        }
        let application = entries
            .iter()
            .find(|entry| entry.placeholder_text().as_deref() == Some("Window class or executable"))
            .unwrap();
        let mut checks = Vec::new();
        collect_check_buttons(widgets.root.upcast_ref(), &mut checks);
        for body in profile_dialog_bodies(&window) {
            collect_check_buttons(&body, &mut checks);
        }
        let check = checks
            .iter()
            .find(|check| {
                check
                    .child()
                    .and_then(|child| child.downcast::<Label>().ok())
                    .is_some_and(|label| label.text() == feature_runtime::RETURN_OPTION_LABEL)
            })
            .expect("the return option sits in the Edit profile panel");
        let saved_organization = || {
            let mut saved = None;
            while let Ok(command) = commands.try_recv() {
                if let LayerCommand::SaveProfile(_, Some(organization)) = command {
                    saved = Some(organization);
                }
            }
            saved.expect("Save changes persists the organization")
        };

        // Base can never have the option; a profile needs text in the application field first.
        picker.set_selected(0);
        assert!(!check.is_sensitive(), "Base has no application rule");
        picker.set_selected(2);
        assert_eq!(application.text(), "");
        assert!(!check.is_sensitive(), "no application, no option");
        assert!(!save.is_sensitive());
        application.set_text("ui_showcase");
        assert!(check.is_sensitive(), "text in the application enables it");
        assert!(save.is_sensitive());
        application.set_text("   ");
        assert!(!check.is_sensitive(), "blank text does not count");
        application.set_text("ui_showcase");
        check.set_active(true);
        save.emit_clicked();
        assert!(saved_organization().profile_returns_to_previous("Studio"));
        assert!(!save.is_sensitive(), "saved: nothing left to save");
        check.set_active(false);
        assert!(save.is_sensitive(), "the option alone is a change");
        check.set_active(true);
        assert!(!save.is_sensitive(), "back to the saved state");
        picker.set_selected(1);
        assert!(
            !check.is_active() && !check.is_sensitive(),
            "Music has no rule"
        );
        picker.set_selected(2);
        assert!(check.is_active() && check.is_sensitive(), "Studio keeps it");

        // From Music, the application shows Studio; leaving it brings Music back, not Base.
        let ui_showcase = sdeck_plus::app_focus::FocusedApplication {
            window_class: "dev.streamdeck.UiShowcase".into(),
            executable: Some("ui_showcase".into()),
        };
        let other = sdeck_plus::app_focus::FocusedApplication {
            window_class: "other-app".into(),
            executable: None,
        };
        let active_profile = || {
            let layers = layers.borrow();
            let active = layers.active().to_owned();
            active
        };
        tabs.set_current_page(Some(1));
        assert_eq!(active_profile(), "Music");
        runtime.focus_changed(Ok(Some(ui_showcase.clone())));
        assert_eq!(active_profile(), "Studio");
        runtime.focus_changed(Ok(Some(other.clone())));
        assert_eq!(active_profile(), "Music", "back to where the user was");
        runtime.focus_changed(Ok(Some(sdeck_plus::app_focus::FocusedApplication {
            window_class: "another".into(),
            executable: None,
        })));
        assert_eq!(active_profile(), "Music", "and it stays there");
        // Without a previous profile (started on Base) it is Base again.
        tabs.set_current_page(Some(0));
        runtime.focus_changed(Ok(Some(ui_showcase.clone())));
        assert_eq!(active_profile(), "Studio");
        runtime.focus_changed(Err("test unavailable".into()));
        assert_eq!(active_profile(), "Base");
        // A tab the user clicks while the application is focused is kept.
        tabs.set_current_page(Some(1));
        runtime.focus_changed(Ok(Some(ui_showcase.clone())));
        assert_eq!(active_profile(), "Studio");
        tabs.set_current_page(Some(0));
        runtime.focus_changed(Ok(Some(other.clone())));
        assert_eq!(active_profile(), "Base");
        // A tab picked by hand while the application is shown is where the user is after leaving,
        // and the next visit remembers that tab, not the profile of an earlier visit.
        runtime.focus_changed(Ok(Some(ui_showcase.clone())));
        assert_eq!(active_profile(), "Studio");
        tabs.set_current_page(Some(1));
        runtime.focus_changed(Ok(Some(other.clone())));
        assert_eq!(active_profile(), "Music", "the user's own tab stays");
        runtime.focus_changed(Ok(Some(ui_showcase.clone())));
        assert_eq!(active_profile(), "Studio");
        runtime.focus_changed(Ok(Some(other.clone())));
        assert_eq!(active_profile(), "Music", "remembered from this visit");
        tabs.set_current_page(Some(0));

        // Turned off, leaving goes to Base as it always did.
        picker.set_selected(2);
        check.set_active(false);
        save.emit_clicked();
        assert!(!saved_organization().profile_returns_to_previous("Studio"));
        tabs.set_current_page(Some(1));
        runtime.focus_changed(Ok(Some(ui_showcase)));
        assert_eq!(active_profile(), "Studio");
        runtime.focus_changed(Ok(Some(other)));
        assert_eq!(active_profile(), "Base");

        // Clearing the application removes the option with it.
        check.set_active(true);
        application.set_text("");
        assert!(!check.is_sensitive());
        save.emit_clicked();
        assert!(!saved_organization().profile_returns_to_previous("Studio"));
        window.destroy();
        std::fs::remove_dir_all(root).unwrap();
        eprintln!("GTK return-to-previous option executed: enablement, saving and focus behaviour");
    }

    fn assert_profile_tabs_and_focus() {
        let (root, mut store, artwork_store, _) = artwork_fixture("profile-focus");
        if !store.layers().contains_key("Studio") {
            store.create("Studio").unwrap();
        }
        store.select("Base");
        let layers = Rc::new(RefCell::new(store));
        let window = ApplicationWindow::builder()
            .default_width(DEFAULT_WIDTH)
            .default_height(DEFAULT_HEIGHT)
            .build();
        install_style(&window);
        let (output, _device) = mpsc::channel();
        let artwork = ArtworkUi {
            store: Rc::new(RefCell::new(Some(artwork_store))),
            layers: layers.clone(),
            pictures: Rc::new(RefCell::new(Vec::new())),
            output,
            last_layer: Rc::new(RefCell::new(None)),
            chooser_owners: Rc::new(RefCell::new(std::collections::BTreeMap::new())),
            selected_target: Rc::new(Cell::new(ArtworkTarget::Keypad(1))),
            text_editor: Rc::new(RefCell::new(std::rc::Weak::new())),
            info: Rc::default(),
        };
        let (requests, commands) = mpsc::channel();
        let widgets = build_widgets(window.clone(), layers.clone(), artwork, requests);
        window.set_child(Some(&widgets.root));
        window.present();
        let runtime = &widgets.feature_runtime;
        let tabs = runtime.profile_tabs();
        assert_eq!(tabs.n_pages(), 2);
        tabs.set_current_page(Some(1));
        assert_eq!(layers.borrow().active(), "Studio");
        let mut buttons = Vec::new();
        collect_layout_buttons(widgets.root.upcast_ref(), &mut buttons);
        for body in profile_dialog_bodies(&window) {
            collect_layout_buttons(&body, &mut buttons);
        }
        let button = |caption: &str| {
            buttons
                .iter()
                .find(|button| button_caption(button).as_deref() == Some(caption))
                .unwrap()
        };
        button("New page").emit_clicked();
        let dialog = current_dialog();
        assert_eq!(
            layers.borrow().active(),
            "Studio",
            "opening must not create a page"
        );
        page_dialog_entry(&dialog).set_text("Studio tools");
        dialog.response(ResponseType::Accept);
        let studio_page = layers.borrow().active().to_owned();
        assert_ne!(studio_page, "Studio");
        assert_eq!(tabs.n_pages(), 2, "pages must not become profile tabs");
        tabs.set_current_page(Some(0));
        assert_eq!(layers.borrow().active(), "Base");
        tabs.set_current_page(Some(1));
        assert_eq!(layers.borrow().active(), studio_page);
        let manager = runtime.management();
        let mut child = manager.first_child();
        let mut picker = None;
        while let Some(widget) = child {
            if let Some(row) = widget.downcast_ref::<GtkBox>() {
                if row
                    .first_child()
                    .and_then(|child| child.downcast::<Label>().ok())
                    .is_some_and(|label| label.text() == "Profile to edit")
                {
                    picker = row
                        .last_child()
                        .and_then(|child| child.downcast::<gtk::DropDown>().ok());
                }
            }
            child = widget.next_sibling();
        }
        let picker = picker.unwrap();
        let mut entries = Vec::new();
        collect_entries(manager.upcast_ref(), &mut entries);
        let application = entries
            .iter()
            .find(|entry| entry.placeholder_text().as_deref() == Some("Window class or executable"))
            .unwrap();
        picker.set_selected(0);
        assert!(
            !application.is_sensitive(),
            "Base must remain unconditional"
        );
        picker.set_selected(1);
        application.set_text("ui_showcase");
        button("Save changes").emit_clicked();
        assert_eq!(tabs.n_pages(), 2, "configured profiles must stay visible");
        assert_eq!(layers.borrow().active(), studio_page);
        assert!(
            application.is_sensitive(),
            "associated profiles remain configurable"
        );
        let mut saved = None;
        while let Ok(command) = commands.try_recv() {
            if let LayerCommand::SaveProfile(snapshot, Some(organization)) = command {
                saved = Some((snapshot, organization));
            }
        }
        let (snapshot, organization) = saved.unwrap();
        assert_eq!(
            organization.profile_application("Studio"),
            Some("ui_showcase")
        );
        assert_eq!(snapshot.active(), studio_page);
        let focus = sdeck_plus::app_focus::FocusedApplication {
            window_class: "dev.streamdeck.UiShowcase".into(),
            executable: Some("ui_showcase".into()),
        };
        runtime.focus_changed(Ok(Some(focus.clone())));
        assert_eq!(tabs.n_pages(), 2);
        assert_eq!(layers.borrow().active(), studio_page);
        for (caption, invalid) in [
            ("New page", false),
            ("New page", true),
            ("Rename page", false),
            ("Rename page", true),
        ] {
            runtime.focus_changed(Ok(Some(focus.clone())));
            while commands.try_recv().is_ok() {}
            button(caption).emit_clicked();
            let dialog = current_dialog();
            if invalid {
                page_dialog_entry(&dialog).set_text("");
                dialog.response(ResponseType::Accept);
                assert!(dialog.is_visible());
            }
            dialog.response(ResponseType::Cancel);
            assert!(
                commands.try_recv().is_err(),
                "cancel/invalid input must not persist"
            );
            runtime.focus_changed(Ok(Some(sdeck_plus::app_focus::FocusedApplication {
                window_class: "kitty".into(),
                executable: Some("kitty".into()),
            })));
            assert_eq!(
                layers.borrow().active(),
                "Base",
                "canceled name edits must preserve automatic focus selection"
            );
        }
        runtime.focus_changed(Ok(Some(focus.clone())));
        tabs.set_current_page(Some(0));
        runtime.focus_changed(Ok(Some(focus.clone())));
        assert_eq!(
            layers.borrow().active(),
            "Base",
            "duplicate focus must preserve manual choice"
        );
        runtime.focus_changed(Ok(None));
        assert_eq!(tabs.n_pages(), 2, "focus changes must not remove tabs");
        tabs.set_current_page(Some(1));
        assert_eq!(
            layers.borrow().active(),
            studio_page,
            "associated tabs remain manually selectable without focus"
        );
        runtime.focus_changed(Ok(Some(sdeck_plus::app_focus::FocusedApplication {
            window_class: "unrelated-app".into(),
            executable: None,
        })));
        assert_eq!(
            layers.borrow().active(),
            studio_page,
            "unrelated focus must not discard a manually selected editing page"
        );
        widgets.binding_ui.action_picker.set_selected(4);
        widgets.binding_ui.text_entry.set_text("manual-page-save");
        button("Save binding").emit_clicked();
        assert_eq!(layers.borrow().active(), studio_page);
        assert_eq!(tabs.current_page(), Some(1));
        let saved = commands
            .try_iter()
            .find_map(|command| match command {
                LayerCommand::SaveBinding(snapshot, _) => Some(snapshot),
                _ => None,
            })
            .unwrap();
        assert_eq!(saved.active(), studio_page);
        assert_eq!(
            saved.layers()[&studio_page].bindings[&Trigger::KeyPress(1)],
            Action::Emit("manual-page-save".into())
        );
        tabs.set_current_page(Some(0));
        runtime.execute(
            "blocked-switch".into(),
            Action::SwitchLayer(studio_page.clone()),
        );
        assert_eq!(layers.borrow().active(), studio_page);
        runtime.focus_changed(Ok(Some(focus)));
        assert_eq!(layers.borrow().active(), studio_page);
        runtime.focus_changed(Err("test unavailable".into()));
        assert_eq!(tabs.n_pages(), 2);
        assert_eq!(layers.borrow().active(), "Base");
        picker.set_selected(1);
        application.set_text("unsaved-app");
        runtime.focus_changed(Ok(Some(sdeck_plus::app_focus::FocusedApplication {
            window_class: "other-app".into(),
            executable: None,
        })));
        assert_eq!(
            application.text(),
            "unsaved-app",
            "focus refresh must preserve the application draft"
        );
        application.set_text("");
        button("Save changes").emit_clicked();
        assert_eq!(tabs.n_pages(), 2);
        let mut entries = Vec::new();
        collect_entries(widgets.root.upcast_ref(), &mut entries);
        for body in profile_dialog_bodies(&window) {
            collect_entries(&body, &mut entries);
        }
        let name = entries
            .iter()
            .find(|entry| entry.placeholder_text().as_deref() == Some("New profile name"))
            .unwrap();
        name.set_text("Manual");
        button("Create profile").emit_clicked();
        assert_eq!(tabs.n_pages(), 3);
        assert_eq!(layers.borrow().active(), "Manual");
        assert_eq!(
            picker
                .selected_item()
                .unwrap()
                .downcast::<gtk::StringObject>()
                .unwrap()
                .string(),
            "Manual"
        );
        runtime.focus_changed(Ok(None));
        assert_eq!(tabs.n_pages(), 3);
        assert!(layers.borrow().layers().contains_key("Manual"));
        window.destroy();
        std::fs::remove_dir_all(root).unwrap();
        eprintln!("GTK profile tabs executed: saved creation, grouped pages, persistent tabs, manual selection and drafts across focus changes");
    }

    fn assert_binding_save_toasts() {
        let (root, store, artwork_store, _) = artwork_fixture("save-toast");
        let layers = Rc::new(RefCell::new(store));
        let window = ApplicationWindow::builder()
            .default_width(DEFAULT_WIDTH)
            .default_height(DEFAULT_HEIGHT)
            .build();
        install_style(&window);
        let (artwork_output, _artwork_events) = mpsc::channel();
        let artwork = ArtworkUi {
            store: Rc::new(RefCell::new(Some(artwork_store))),
            layers: layers.clone(),
            pictures: Rc::new(RefCell::new(Vec::new())),
            output: artwork_output,
            last_layer: Rc::new(RefCell::new(None)),
            chooser_owners: Rc::new(RefCell::new(std::collections::BTreeMap::new())),
            selected_target: Rc::new(Cell::new(ArtworkTarget::Keypad(1))),
            text_editor: Rc::new(RefCell::new(std::rc::Weak::new())),
            info: Rc::default(),
        };
        let (commands, requests) = mpsc::channel();
        let (output, events) = mpsc::channel();
        let widgets = build_widgets(
            window.clone(),
            layers.clone(),
            artwork.clone(),
            commands.clone(),
        );
        let ui = widgets.binding_ui.clone();
        let toast = widgets.toast.clone();
        let viewport = widgets.root.clone();
        let tabs = widgets.feature_runtime.profile_tabs().clone();
        let surface = toast.wrap(&viewport);
        let stage = gtk::Fixed::new();
        stage.put(&surface, 0.0, 0.0);
        surface.set_size_request(DEFAULT_WIDTH, DEFAULT_HEIGHT);
        window.set_child(Some(&stage));
        let (device, _device_requests) = mpsc::channel();
        widgets.feature_runtime.configure(
            sdeck_plus::organization::Organization::open_at(
                layers.borrow().root(),
                &layers.borrow(),
            ),
            Ok(sdeck_plus::obs::ObsConfig::default()),
            device,
            output.clone(),
        );
        key_button(&widgets.key_labels[0]).emit_clicked();
        ui.action_picker.set_selected(4);
        ui.text_entry.set_text("toast-test");
        let mut buttons = Vec::new();
        collect_layout_buttons(viewport.upcast_ref(), &mut buttons);
        for body in profile_dialog_bodies(&window) {
            collect_layout_buttons(&body, &mut buttons);
        }
        let save = buttons
            .iter()
            .find(|button| button_caption(button).as_deref() == Some("Save binding"))
            .unwrap();
        let create_profile = buttons
            .iter()
            .find(|button| button_caption(button).as_deref() == Some("Create profile"))
            .unwrap();
        let save_profile = buttons
            .iter()
            .find(|button| button_caption(button).as_deref() == Some("Save changes"))
            .unwrap();
        let mut entries = Vec::new();
        collect_entries(viewport.upcast_ref(), &mut entries);
        for body in profile_dialog_bodies(&window) {
            collect_entries(&body, &mut entries);
        }
        let profile_name = entries
            .iter()
            .find(|entry| entry.placeholder_text().as_deref() == Some("New profile name"))
            .unwrap();
        let profile_application = entries
            .iter()
            .find(|entry| entry.placeholder_text().as_deref() == Some("Window class or executable"))
            .unwrap();
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let worker_output = output.clone();
        let worker =
            thread::spawn(move || feature_runtime::run_worker(requests, worker_output, stop));
        let polling = start_event_updates(
            widgets,
            events,
            layers.clone(),
            artwork,
            commands.clone(),
            output,
        );
        window.present();
        wait_for_frame(&window);
        let directory = std::env::var_os("STREAMDECK_QA_DIR").map(std::path::PathBuf::from);
        let path = layers.borrow().root().join("layers.conf");
        for scenario in 0..5 {
            let profile = scenario >= 2;
            let failed = scenario == 1 || scenario == 4;
            let metadata_path = layers.borrow().root().join("organization.json");
            let metadata_before = std::fs::read(&metadata_path).ok();
            if failed {
                std::fs::rename(&path, path.with_extension("backup")).unwrap();
                std::fs::create_dir(&path).unwrap();
                std::fs::write(path.join("sentinel"), b"keep").unwrap();
            }
            toast.root.set_reveal_child(false);
            if scenario == 2 {
                profile_name.set_text("Saved profile");
            } else if scenario == 3 {
                profile_application.set_text("ui_showcase");
            } else if scenario == 4 {
                profile_application.set_text("firefox");
            }
            // Subscribe before clicking, then wait for the actual worker result.
            let loop_ = glib::MainLoop::new(None, false);
            let arrived = Rc::new(Cell::new(false));
            let received = arrived.clone();
            let done = loop_.clone();
            let signal = toast.root.connect_reveal_child_notify(move |root| {
                if root.reveals_child() {
                    received.set(true);
                    done.quit();
                }
            });
            let timed_out = Rc::new(Cell::new(false));
            let flag = timed_out.clone();
            let done = loop_.clone();
            let timeout = glib::timeout_add_local_once(Duration::from_secs(5), move || {
                flag.set(true);
                done.quit();
            });
            match scenario {
                0 | 1 => save.emit_clicked(),
                2 => create_profile.emit_clicked(),
                3 | 4 => save_profile.emit_clicked(),
                _ => unreachable!(),
            }
            assert!(
                !toast.root.reveals_child(),
                "queued saves must not report success"
            );
            if !arrived.get() {
                loop_.run();
            }
            toast.root.disconnect(signal);
            if !timed_out.get() {
                timeout.remove();
            }
            assert!(arrived.get(), "save result did not reach the toast");
            assert_eq!(toast.tone.has_css_class("feedback-error"), failed);
            if failed {
                assert_eq!(std::fs::read(path.join("sentinel")).unwrap(), b"keep");
                assert_eq!(std::fs::read(&metadata_path).ok(), metadata_before);
                std::fs::remove_dir_all(&path).unwrap();
                std::fs::rename(path.with_extension("backup"), &path).unwrap();
            } else {
                let reopened = LayerStore::open_at(layers.borrow().root()).unwrap();
                assert_eq!(
                    reopened.layers()["Base"].bindings[&Trigger::KeyPress(1)],
                    Action::Emit("toast-test".into())
                );
                if profile {
                    assert!(reopened.layers().contains_key("Saved profile"));
                    let metadata = sdeck_plus::organization::Organization::open_at(
                        layers.borrow().root(),
                        &reopened,
                    )
                    .unwrap();
                    assert_eq!(
                        metadata.profile_application("Saved profile"),
                        if scenario == 3 {
                            Some("ui_showcase")
                        } else {
                            None
                        }
                    );
                }
            }
            for (width, height) in [(1000, 700), (640, 480)] {
                surface.set_size_request(width, height);
                wait_for_frame(&surface);
                surface.allocate(width, height, -1, None);
                let before = (viewport.width(), viewport.height());
                let texture = rendered_texture(&window, &surface);
                assert_eq!((texture.width(), texture.height()), (width, height));
                assert_eq!((viewport.width(), viewport.height()), before);
                let bounds = toast.root.compute_bounds(&surface).unwrap();
                assert!(bounds.x() >= 0.0 && bounds.y() >= 0.0);
                assert!(bounds.x() + bounds.width() <= width as f32 + 1.0);
                assert!(bounds.y() + bounds.height() <= height as f32 + 1.0);
                if let Some(directory) = &directory {
                    texture
                        .save_to_png(
                            directory.join(format!("save-result-{scenario}-{width}x{height}.png")),
                        )
                        .unwrap();
                }
                if scenario == 3 {
                    // The rail opens the profile forms in modal dialogs: each shows its primary
                    // button completely, with no scrolling.
                    for (command, button, file) in [
                        ("New profile", create_profile, "profile-create-panel"),
                        ("Edit profile", save_profile, "profile-save-panel"),
                    ] {
                        if command == "New profile" {
                            rail_tests::new_profile_button_in(&tabs).emit_clicked();
                        } else {
                            profile_row_tests::edit_button_in(&tabs, "Saved profile")
                                .emit_clicked();
                        }
                        let dialog = button.root().and_downcast::<gtk::Window>().unwrap();
                        assert!(dialog.is_visible() && dialog.is_modal());
                        wait_for_frame(&dialog);
                        let content = dialog.child().unwrap();
                        let bounds = button.compute_bounds(&content).unwrap();
                        assert!(bounds.y() >= 0.0);
                        assert!(bounds.y() + bounds.height() <= content.height() as f32 + 1.0);
                        if let Some(directory) = &directory {
                            rendered_texture(&dialog, &content)
                                .save_to_png(directory.join(format!("{file}-{width}x{height}.png")))
                                .unwrap();
                        }
                        dialog.close();
                    }
                }
            }
        }
        let saved = std::fs::read(&path).unwrap();
        ui.action_picker.set_selected(1);
        ui.update_action_visibility();
        ui.text_entry.set_text("");
        save.emit_clicked();
        assert!(toast.root.reveals_child());
        assert!(toast.tone.has_css_class("feedback-error"));
        assert_eq!(std::fs::read(&path).unwrap(), saved);
        commands.send(LayerCommand::Shutdown).unwrap();
        worker.join().unwrap();
        ui.text_entry.set_text("toast-test");
        save.emit_clicked();
        assert!(toast.root.reveals_child());
        assert!(toast.tone.has_css_class("feedback-error"));
        assert_eq!(std::fs::read(&path).unwrap(), saved);
        ui::assert_toast_lifecycle(&toast);
        polling.remove();
        window.destroy();
        std::fs::remove_dir_all(root).unwrap();
        eprintln!("GTK save toast executed: binding and profile creation/modification, real disk success/error, reopen, validation, closed worker, timer and dismissal");
    }

    #[test]
    fn keyboard_worker_failure_reports_layer_error_without_process_fallback() {
        struct NoProcess;
        impl sdeck_plus::layers::ProcessRunner for NoProcess {
            fn run(&mut self, _: &[String]) -> std::io::Result<()> {
                panic!("keyboard action must not execute a process");
            }
        }
        struct DeniedKeyboard;
        impl sdeck_plus::layers::KeyboardSender for DeniedKeyboard {
            fn send(&mut self, _: &sdeck_plus::keyboard::Chord) -> std::io::Result<()> {
                Err(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "Could not open /dev/uinput: access denied",
                ))
            }
        }
        let mut executor = sdeck_plus::layers::ActionExecutor::new(NoProcess, DeniedKeyboard);
        let (output, receiver) = mpsc::channel();
        execute_layer_action(
            &mut executor,
            &Action::Shortcut {
                modifiers: vec![],
                key: "CTRL + D".into(),
            },
            &output,
        );
        let MonitorEvent::LayerError(error) = receiver.try_recv().unwrap() else {
            panic!("expected the existing LayerError boundary");
        };
        assert!(error.contains("Could not execute layer action"));
        assert!(error.contains("/dev/uinput: access denied"));
    }

    #[test]
    fn explicit_shutdown_ends_worker_even_with_live_channel_senders() {
        // Given: a real, lazy worker and a sender retained by UI closures.
        let (sender, receiver) = mpsc::channel();
        let retained_sender = sender.clone();
        let (output, _events) = mpsc::channel();
        let (finished, completion) = mpsc::channel();
        let worker = thread::spawn(move || {
            feature_runtime::run_worker(receiver, output, Default::default());
            finished.send(()).unwrap();
        });
        // When: close explicitly requests shutdown.
        sender.send(LayerCommand::Shutdown).unwrap();
        // Then: the executor drops before the retained sender disappears.
        completion.recv_timeout(Duration::from_secs(3)).unwrap();
        worker.join().unwrap();
        assert!(retained_sender.send(LayerCommand::Shutdown).is_err());
    }

    #[test]
    fn worker_toggle_identity_is_independent_for_equal_actions() {
        use sdeck_plus::desktop_actions::DesktopAction;
        use sdeck_plus::features::FeatureAction;
        struct NoProcess;
        impl sdeck_plus::layers::ProcessRunner for NoProcess {
            fn run(&mut self, _: &[String]) -> std::io::Result<()> {
                panic!("toggle cannot spawn a process");
            }
        }
        struct Recorder(std::sync::Arc<Mutex<Vec<String>>>);
        impl sdeck_plus::layers::KeyboardSender for Recorder {
            fn send(&mut self, chord: &sdeck_plus::keyboard::Chord) -> std::io::Result<()> {
                self.0.lock().unwrap().push(format!("{chord:?}"));
                Ok(())
            }
        }
        // Given: equal toggle actions on two distinct physical bindings.
        let recorded = std::sync::Arc::new(Mutex::new(Vec::new()));
        let mut executor =
            sdeck_plus::layers::ActionExecutor::new(NoProcess, Recorder(recorded.clone()));
        let action = Action::Feature(FeatureAction::Desktop(DesktopAction::ShortcutToggle {
            first: "CTRL+A".into(),
            second: "CTRL+B".into(),
        }));
        let first = binding_identity("Base", &Trigger::KeyPress(1));
        let second = binding_identity("Base", &Trigger::KeyPress(2));
        let (output, events) = mpsc::channel();
        // When: both bindings are explicitly executed twice.
        for identity in [&first, &second, &first, &second] {
            execute_layer_action_for(&mut executor, None, identity, &action, &output);
            assert!(matches!(
                events.try_recv().unwrap(),
                MonitorEvent::AppEvent { name } if name == "Action dispatched."
            ));
            assert!(matches!(
                events.try_recv().unwrap(),
                MonitorEvent::ActionDispatched
            ));
            assert!(matches!(events.try_recv(), Err(mpsc::TryRecvError::Empty)));
        }
        // Then: each binding begins with the first chord and advances independently.
        let chord = |text| {
            format!(
                "{:?}",
                sdeck_plus::keyboard::parse_chord(&[], text).unwrap()
            )
        };
        assert_eq!(
            *recorded.lock().unwrap(),
            [
                chord("CTRL+A"),
                chord("CTRL+A"),
                chord("CTRL+B"),
                chord("CTRL+B")
            ]
        );
    }

    #[test]
    fn shutdown_preserves_latest_metadata_snapshot_without_queued_effects() {
        use sdeck_plus::organization::Organization;
        // Given: a saved page snapshot followed by a queued effect, during close.
        let root = std::env::temp_dir().join(format!(
            "streamdeck-shutdown-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut store = LayerStore::open_at(&root).unwrap();
        let mut organization = Organization::open_at(&root, &store).unwrap();
        organization.create_page(&mut store).unwrap();
        let (sender, receiver) = mpsc::channel();
        sender
            .send(LayerCommand::Persist(
                store.clone(),
                Some(organization.clone()),
            ))
            .unwrap();
        store
            .bind(
                store.active().to_owned().as_str(),
                Trigger::KeyPress(1),
                Action::Emit("closing-save".into()),
            )
            .unwrap();
        organization.rename_page(&store, "Closing page").unwrap();
        sender
            .send(LayerCommand::SaveBinding(store, Some(organization)))
            .unwrap();
        sender
            .send(LayerCommand::Execute {
                binding_id: "cancelled".into(),
                action: Action::Emit("cancelled".into()),
            })
            .unwrap();
        sender.send(LayerCommand::Shutdown).unwrap();
        let (output, events) = mpsc::channel();
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        // When: the real worker drains shutdown state.
        feature_runtime::run_worker(receiver, output, stop);
        // Then: metadata and selected layer persist, without admitting the effect.
        let store = LayerStore::open_at(&root).unwrap();
        assert_eq!(
            Organization::open_at(&root, &store)
                .unwrap()
                .current(&store)
                .page,
            2
        );
        assert!(events.try_recv().is_err());
        assert_eq!(
            store.layers()[store.active()].bindings[&Trigger::KeyPress(1)],
            Action::Emit("closing-save".into())
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    fn assert_shortcut_only_menu(ui: &BindingUi) {
        let model = ui.action_picker.model().unwrap();
        let labels: Vec<_> = (0..model.n_items())
            .map(|index| {
                model
                    .item(index)
                    .unwrap()
                    .downcast::<gtk::StringObject>()
                    .unwrap()
                    .string()
                    .to_string()
            })
            .collect();
        assert_eq!(
            labels,
            [
                "Go to profile or page",
                "Run command",
                "Open application",
                "Shortcut",
                "Send named event",
                "More actions",
                "Play sound",
                "None",
            ]
        );
        for (index, kind) in [
            ActionKind::MoveToLayer,
            ActionKind::RunCommand,
            ActionKind::OpenApplication,
            ActionKind::Shortcut,
            ActionKind::EmitLegacy,
            ActionKind::Extended,
            ActionKind::Extended,
            ActionKind::None,
        ]
        .into_iter()
        .enumerate()
        {
            ui.action_picker.set_selected(index as u32);
            assert_eq!(ui.action_kind(), kind);
            ui.update_action_visibility();
            assert_eq!(ui.layer_target_row.is_visible(), index == 0);
            assert_eq!(ui.application_row.is_visible(), index == 2);
            assert_eq!(ui.args_row.is_visible(), index == 2);
            assert_eq!(ui.modifier_row.is_visible(), index == 3);
            assert_eq!(ui.text_row.is_visible(), matches!(index, 1 | 3 | 4));
        }
    }

    fn assert_unsaved_edits_are_flagged_and_shortcut_is_previewed(ui: &BindingUi) {
        let root = std::env::temp_dir().join(format!(
            "streamdeck-dirty-editor-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let layers = RefCell::new(LayerStore::open_at(&root).unwrap());
        ui.layer_picker.set_selected(0);
        ui.select_control(ControlKind::Button, Some(1), true)
            .unwrap();
        ui.load_selected_binding(&layers);
        assert!(!ui.is_dirty(), "loading must leave the editor clean");
        assert_ne!(ui.status.text(), "Unsaved changes.");
        ui.action_picker.set_selected(3);
        ui.text_entry.set_text("p");
        ui.ctrl_mod.set_active(true);
        assert_eq!(ui.status.text(), "Unsaved changes.");
        assert_eq!(ui.shortcut_preview.text(), "Presses Ctrl + P");
        // Saving treats the current fields as the new baseline.
        ui.mark_clean();
        ui.status.set_text("Binding updated; saving to disk…");
        assert_eq!(ui.status.text(), "Binding updated; saving to disk…");
        ui.text_entry.set_text("q");
        assert_eq!(ui.status.text(), "Unsaved changes.");
        // Reloading the control discards the edits and clears the flag.
        ui.load_selected_binding(&layers);
        assert_ne!(ui.status.text(), "Unsaved changes.");
        ui.action_picker.set_selected(3);
        ui.text_entry.set_text("not-a-key");
        assert_eq!(ui.shortcut_preview.text(), "");
        assert!(!ui.shortcut_preview.is_visible());
        let _ = std::fs::remove_dir_all(&root);
    }

    fn assert_discard_prompt_guards_unsaved_edits() {
        let window = gtk::Window::new();
        let anchor = Button::new();
        window.set_child(Some(&anchor));
        let switched = Rc::new(Cell::new(0));
        let proceed: Rc<dyn Fn()> = {
            let switched = switched.clone();
            Rc::new(move || switched.set(switched.get() + 1))
        };
        confirm_discard(&anchor, proceed.clone());
        discard_dialog().response(ResponseType::Cancel);
        assert_eq!(switched.get(), 0, "Keep editing must not switch controls");
        confirm_discard(&anchor, proceed.clone());
        discard_dialog().response(ResponseType::Accept);
        assert_eq!(switched.get(), 1, "Discard changes must switch controls");
        // With no window there is nobody to ask, so the switch just happens.
        confirm_discard(&Button::new(), proceed);
        assert_eq!(switched.get(), 2);
        window.destroy();
    }

    fn assert_legacy_keys_load_without_rewriting_and_save_as_shortcuts(ui: &BindingUi) {
        let root = std::env::temp_dir().join(format!(
            "streamdeck-legacy-editor-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let store = LayerStore::open_at(&root).unwrap();
        let config = "streamdeck-layers-v1\nlayer\t42617365\nbinding\t42617365\tk:1\tkey:72657475726e\nbinding\t42617365\tk:2\tkey:58463836556e737570706f72746564\n";
        std::fs::write(root.join("layers.conf"), config).unwrap();
        drop(store);
        let layers = RefCell::new(LayerStore::open_at(&root).unwrap());
        assert!(layers.borrow().diagnostics().is_empty());
        ui.layer_picker.set_selected(0);
        for (number, key) in [(1, "return"), (2, "XF86Unsupported")] {
            // Stale checkbox state must not leak into a modifier-free legacy action.
            ui.ctrl_mod.set_active(true);
            ui.select_control(ControlKind::Button, Some(number), true)
                .unwrap();
            ui.load_selected_binding(&layers);
            assert_eq!(ui.action_kind(), ActionKind::Shortcut);
            assert_eq!(ui.text_entry.text(), key);
            assert!(ui.shortcut_modifiers().is_empty());
            assert_eq!(
                existing_action(&layers.borrow(), "Base", &Trigger::KeyPress(number)),
                Some(Action::KeyPress { key: key.into() })
            );
            assert_eq!(
                std::fs::read_to_string(root.join("layers.conf")).unwrap(),
                config
            );
            if number == 2 {
                assert!(ui.binding_from_widgets(&layers).is_err());
                assert_eq!(
                    std::fs::read_to_string(root.join("layers.conf")).unwrap(),
                    config
                );
            }
        }
        ui.select_control(ControlKind::Button, Some(1), true)
            .unwrap();
        ui.load_selected_binding(&layers);
        let (layer, trigger, action) = ui.binding_from_widgets(&layers).unwrap();
        assert_eq!(trigger, Trigger::KeyPress(1));
        assert_eq!(
            action,
            Action::Shortcut {
                modifiers: vec![],
                key: "ENTER".into()
            }
        );
        layers
            .borrow_mut()
            .bind(&layer, trigger, action.clone())
            .unwrap();
        layers.borrow().persist().unwrap();
        let reloaded = LayerStore::open_at(&root).unwrap();
        assert_eq!(
            existing_action(&reloaded, "Base", &Trigger::KeyPress(1)),
            Some(action)
        );
        assert_eq!(
            existing_action(&reloaded, "Base", &Trigger::KeyPress(2)),
            Some(Action::KeyPress {
                key: "XF86Unsupported".into()
            })
        );
        eprintln!("GTK legacy key inspection, unsupported-name preservation and explicit Shortcut save assertions executed");
    }

    fn assert_physical_shortcut_widgets(ui: &BindingUi) {
        let path = std::env::temp_dir().join(format!("streamdeck-chord-ui-{}", std::process::id()));
        let layers = RefCell::new(LayerStore::open_at(path).unwrap());
        ui.select_control(ControlKind::Button, Some(1), true)
            .unwrap();
        ui.action_picker.set_selected(3);
        ui.clear_action_fields();
        for (text, modifier, key) in [
            ("CTRL + D", "CTRL", "D"),
            ("SUPER + RETURN", "SUPER", "ENTER"),
        ] {
            ui.text_entry.set_text(text);
            let (_, _, action) = ui.binding_from_widgets(&layers).unwrap();
            assert_eq!(
                action,
                Action::Shortcut {
                    modifiers: vec![modifier.into()],
                    key: key.into()
                }
            );
        }
        ui.ctrl_mod.set_active(true);
        let (_, _, action) = ui.binding_from_widgets(&layers).unwrap();
        assert_eq!(
            action,
            Action::Shortcut {
                modifiers: vec!["CTRL".into(), "SUPER".into()],
                key: "ENTER".into()
            }
        );
        ui.text_entry.set_text("CTRL +");
        assert!(ui.binding_from_widgets(&layers).is_err());
        ui.clear_action_fields();
        eprintln!("GTK physical shortcut production parser assertions executed");
    }

    fn assert_visual_palette_contrast() {
        let dark = include_str!("ui.css");
        let light = include_str!("ui-light.css");
        for css in [dark, light] {
            let luminance = |token: &str| {
                let prefix = format!("@define-color {token} #");
                let hex = css
                    .lines()
                    .find_map(|line| line.strip_prefix(&prefix))
                    .unwrap();
                let channel = |offset| {
                    let value =
                        f64::from(u8::from_str_radix(&hex[offset..offset + 2], 16).unwrap())
                            / 255.0;
                    if value <= 0.04045 {
                        value / 12.92
                    } else {
                        ((value + 0.055) / 1.055).powf(2.4)
                    }
                };
                0.2126 * channel(0) + 0.7152 * channel(2) + 0.0722 * channel(4)
            };
            for (foreground, background, minimum) in [
                ("desk_control_edge", "desk_field", 3.0),
                ("desk_control_edge", "desk_surface", 3.0),
                ("desk_cyan", "desk_surface", 3.0),
                ("desk_ink", "desk_surface", 4.5),
                ("desk_muted", "desk_surface", 4.5),
                ("desk_ink", "desk_selection", 4.5),
                ("desk_bg", "desk_cyan", 4.5),
                ("desk_cyan", "desk_selection", 4.5),
            ] {
                let a = luminance(foreground);
                let b = luminance(background);
                let ratio = (a.max(b) + 0.05) / (a.min(b) + 0.05);
                assert!(
                    ratio >= minimum,
                    "{foreground}/{background}: {ratio:.2}:1 < {minimum}:1"
                );
            }
        }
    }

    fn assert_production_layout_fits() {
        assert_visual_palette_contrast();
        let window = ApplicationWindow::builder()
            .default_width(DEFAULT_WIDTH)
            .default_height(DEFAULT_HEIGHT)
            .hide_on_close(true)
            .build();
        install_style(&window);
        let layers = Rc::new(RefCell::new(
            LayerStore::open_at(
                std::env::temp_dir().join(format!("streamdeck-layout-{}", std::process::id())),
            )
            .unwrap(),
        ));
        let (_, _, store, source) = artwork_fixture("shared-editor");
        let (output, _receiver) = mpsc::channel();
        let artwork = ArtworkUi {
            store: Rc::new(RefCell::new(Some(store))),
            layers: layers.clone(),
            pictures: Rc::new(RefCell::new(Vec::new())),
            output,
            last_layer: Rc::new(RefCell::new(None)),
            chooser_owners: Rc::new(RefCell::new(std::collections::BTreeMap::new())),
            selected_target: Rc::new(Cell::new(ArtworkTarget::Keypad(1))),
            text_editor: Rc::new(RefCell::new(std::rc::Weak::new())),
            info: Rc::default(),
        };
        let (sender, commands) = mpsc::channel();
        let widgets = build_widgets(window.clone(), layers.clone(), artwork.clone(), sender);
        let shell = widgets.root.first_child().unwrap();
        let motion = shell.settings();
        let animations = motion.is_gtk_enable_animations();
        motion.set_gtk_enable_animations(false);
        assert!(!shell.has_css_class("motion-enabled"));
        assert!(!widgets
            .help_menu
            .popover()
            .unwrap()
            .has_css_class("motion-enabled"));
        motion.set_gtk_enable_animations(true);
        assert!(shell.has_css_class("motion-enabled"));
        assert!(widgets
            .help_menu
            .popover()
            .unwrap()
            .has_css_class("motion-enabled"));
        motion.set_gtk_enable_animations(animations);
        window.set_child(Some(&widgets.root));
        widgets.artwork_section.set_expanded(true);
        let mut artwork_buttons = Vec::new();
        collect_layout_buttons(widgets.root.upcast_ref(), &mut artwork_buttons);
        assert_eq!(
            artwork_buttons
                .iter()
                .filter(|button| button_caption(button).as_deref() == Some("Image…"))
                .count(),
            1,
            "one shared artwork chooser, not thirteen per-target rows"
        );
        let mapped = Rc::new(Cell::new(false));
        let main_loop = glib::MainLoop::new(None, false);
        let loop_on_map = main_loop.clone();
        let mapped_on_signal = mapped.clone();
        let map_signal = window.connect_map(move |_| {
            mapped_on_signal.set(true);
            loop_on_map.quit();
        });
        let loop_on_timeout = main_loop.clone();
        let timed_out = Rc::new(Cell::new(false));
        let timeout_flag = timed_out.clone();
        let timeout = glib::timeout_add_local_once(Duration::from_secs(5), move || {
            timeout_flag.set(true);
            loop_on_timeout.quit();
        });
        // GTK may update the default size after the window manager configures it.
        assert_eq!(
            (window.default_width(), window.default_height()),
            (DEFAULT_WIDTH, DEFAULT_HEIGHT)
        );
        window.set_visible(true);
        if !mapped.get() {
            main_loop.run();
        }
        window.disconnect(map_signal);
        if !timed_out.get() {
            timeout.remove();
        }
        assert!(mapped.get(), "window did not map before timeout");
        wait_for_frame(&window);
        eprintln!(
            "GTK requested initial size {}x{}; window-manager allocation {}x{}",
            DEFAULT_WIDTH,
            DEFAULT_HEIGHT,
            window.width(),
            window.height()
        );
        // Tiling window managers can override requested defaults. Exercise the
        // actual GTK client at the requested size independently of that policy.
        window.allocate(DEFAULT_WIDTH, DEFAULT_HEIGHT, -1, None);
        assert_eq!(
            (window.width(), window.height()),
            (DEFAULT_WIDTH, DEFAULT_HEIGHT)
        );
        eprintln!("GTK actual test client allocation {DEFAULT_WIDTH}x{DEFAULT_HEIGHT} executed");
        let content = widgets.root.first_child().unwrap();
        if std::env::var_os("STREAMDECK_QA_DIR").is_some() {
            widgets.artwork_section.set_expanded(false);
            let _ = rendered_pixels(&window, &widgets.root);
        }
        assert_scrollable_workspace(&widgets, &content, &artwork, "empty");
        assert_inactive_backgrounds(&window, &widgets, &content, &artwork);
        assert_compact_responsive_regions(&widgets, &content);
        assert_sidebar_hierarchy(&widgets, &content);
        assert_shared_artwork_editor(&widgets, &content, &artwork, &source);
        let (content_minimum, content_natural, _, _) = content.measure(Orientation::Horizontal, -1);
        eprintln!("GTK production content horizontal minimum={content_minimum}, natural={content_natural}");
        assert!(
            content_minimum <= 936,
            "compact canvas and sidebar exceed 960px: {content_minimum}"
        );
        let (minimum, natural, _, _) = widgets.root.measure(Orientation::Horizontal, -1);
        eprintln!("GTK production layout horizontal minimum={minimum}, natural={natural}");
        assert!(
            minimum <= 960,
            "production layout forces an oversized window: {minimum}"
        );
        widgets.root.allocate(960, 640, -1, None);
        assert_artwork_geometry(&artwork, &content, false);
        let empty_sizes: Vec<_> = artwork
            .pictures
            .borrow()
            .iter()
            .map(|(_, picture)| {
                let surface = picture.parent().unwrap();
                (surface.width(), surface.height())
            })
            .collect();
        // Stress real models and editors with long values, not just the empty defaults.
        let long_name = "A deliberately long layer name for layout regression";
        layers.borrow_mut().create(long_name).unwrap();
        let names = layers.borrow().names();
        let ui = &widgets.binding_ui;
        assert_shortcut_only_menu(ui);
        replace_string_list(&ui.layer_model, &names);
        ui.refresh_layer_targets(&names);
        widgets.layer_picker.set_selected(1);
        ui.status.set_text(&"long-status-".repeat(60));
        ui.text_entry.set_text(&"command ".repeat(100));
        ui.application_entry
            .set_text(&"/long-executable".repeat(60));
        ui.args_view.buffer().set_text(&"argument ".repeat(100));
        // Isolated PNG payloads exercise Picture's intrinsic aspect ratios, not
        // merely the size requests of empty visible widgets. No artwork store/device writes.
        let assets = std::env::temp_dir().join(format!(
            "streamdeck-layout-images-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&assets).unwrap();
        for (index, (target, picture)) in artwork.pictures.borrow().iter().enumerate() {
            let (width, height) = match target {
                ArtworkTarget::Keypad(_) => (120, 120),
                ArtworkTarget::TouchStripBackground => (800, 100),
                ArtworkTarget::EncoderZone(_) => (200, 100),
            };
            let image = gtk::gdk_pixbuf::Pixbuf::new(
                gtk::gdk_pixbuf::Colorspace::Rgb,
                false,
                8,
                width,
                height,
            )
            .unwrap();
            image.fill(0x4488ffff);
            let path = assets.join(format!("target-{index}.png"));
            image.savev(&path, "png", &[]).unwrap();
            set_picture_path(picture, Some(path));
            let paintable = picture
                .paintable()
                .expect("PNG payload loaded into Picture");
            assert_eq!(paintable.intrinsic_width(), width);
            assert_eq!(paintable.intrinsic_height(), height);
            assert!(picture.is_visible());
        }
        eprintln!("GTK production image payload assertions executed: 8 keys 120x120, strip 800x100, 4 zones 200x100");
        widgets.root.allocate(960, 640, -1, None);
        for ((_, picture), empty_size) in artwork.pictures.borrow().iter().zip(empty_sizes) {
            let surface = picture.parent().unwrap();
            assert_eq!(
                empty_size,
                (surface.width(), surface.height()),
                "loading artwork changes surface bounds"
            );
        }
        assert_scrollable_workspace(&widgets, &content, &artwork, "loaded long values");
        // Down to the smallest window the panels allow (L-sidebars).
        let smallest = widgets.root.measure(Orientation::Horizontal, -1).0;
        let lowest = widgets.root.measure(Orientation::Vertical, smallest).0;
        for (width, height) in [(1840, 980), (1280, 720), (960, 640), (smallest, lowest)] {
            widgets.root.allocate(width, height, -1, None);
            assert_eq!(widgets.root.width(), width);
            assert_eq!(widgets.root.height(), height);
            // Keys take their action from the catalog, so the selector stays hidden.
            assert!(!widgets.binding_ui.action_picker.is_visible());
            assert!(widgets.feature_runtime.profile_tabs().is_visible());
            assert_eq!(artwork.pictures.borrow().len(), 13);
            assert_artwork_geometry(&artwork, &content, true);
            assert_sidebar_geometry(&widgets, &content);
            let horizontal = widgets.scroller.hadjustment();
            let vertical = widgets.scroller.vadjustment();
            eprintln!("GTK production allocation {width}x{height}: content {}x{}, horizontal upper/page={}/{}, vertical upper/page={}/{}",
                content.width(), content.height(), horizontal.upper(), horizontal.page_size(), vertical.upper(), vertical.page_size());
            assert_horizontal_overflow_is_layout_minimum(&widgets, width);
            assert_catalog_beside_preview(&widgets, &content, width);
            assert!(ui.action_picker.compute_bounds(&content).is_some());
            assert!(widgets
                .feature_runtime
                .profile_tabs()
                .compute_bounds(&content)
                .is_some());
            for (_, picture) in artwork.pictures.borrow().iter() {
                let controls = picture.parent().unwrap();
                assert!(controls.compute_bounds(&content).is_some());
            }
            for action in 0..5 {
                ui.action_picker.set_selected(action);
                ui.update_action_visibility();
                widgets.root.allocate(width, height, -1, None);
                assert_sidebar_geometry(&widgets, &content);
                let fields = ui.text_row.parent().unwrap().parent().unwrap();
                assert_eq!(fields.is_visible(), action != 0);
                for row in [
                    &ui.text_row,
                    &ui.modifier_row,
                    &ui.application_row,
                    &ui.args_row,
                ] {
                    assert_eq!(row.parent().unwrap().is_visible(), row.is_visible());
                }
                if matches!(action, 1 | 4) {
                    let field = ui.text_row.compute_bounds(&content).unwrap();
                    let group = fields.compute_bounds(&content).unwrap();
                    assert!(
                        (field.width() - group.width()).abs() <= 1.0,
                        "standalone action field must fill its group: {field:?}, {group:?}"
                    );
                }
                if matches!(action, 2 | 3) {
                    let (first, second) = if action == 2 {
                        (&ui.application_row, &ui.args_row)
                    } else {
                        (&ui.text_row, &ui.modifier_row)
                    };
                    let first = first.compute_bounds(&content).unwrap();
                    let second = second.compute_bounds(&content).unwrap();
                    assert!(
                        second.x() >= first.x() + first.width() + 15.0
                            || second.y() >= first.y() + first.height() + 11.0,
                        "related action fields overlap or lose their gap: {first:?}, {second:?}"
                    );
                    if fields.width() < 376 {
                        assert!(second.y() > first.y(), "narrow inspector stacks its fields");
                    }
                }
                let (action_minimum, _, _, _) = content.measure(Orientation::Horizontal, -1);
                assert!(
                    action_minimum <= 936,
                    "action {action} has oversized editor: {action_minimum}"
                );
                eprintln!("GTK production image-backed action {action} at {width}x{height}: content {}x{}, minimum {action_minimum}, horizontal upper/page={}/{}, vertical upper/page={}/{}",
                    content.width(), content.height(), horizontal.upper(), horizontal.page_size(), vertical.upper(), vertical.page_size());
                assert_horizontal_overflow_is_layout_minimum(&widgets, width);
                assert_catalog_beside_preview(&widgets, &content, width);
                assert_reachable(&ui.action_picker, &widgets.scroller);
                for row in [
                    &ui.layer_target_row,
                    &ui.text_row,
                    &ui.application_row,
                    &ui.args_row,
                    &ui.modifier_row,
                ] {
                    if row.is_visible() {
                        assert_reachable(row, &widgets.scroller);
                    }
                }
                let mut buttons = Vec::new();
                collect_layout_buttons(&content, &mut buttons);
                for button in buttons {
                    assert_reachable(&button, &widgets.scroller);
                }
                eprintln!("GTK production image-backed action {action} editor/button reachability assertions executed at {width}x{height}");
            }
            assert_reachable(&widgets.layer_picker, &widgets.scroller);
            let mut buttons = Vec::new();
            collect_layout_buttons(&content, &mut buttons);
            assert_eq!(
                buttons
                    .iter()
                    .filter(|button| button_caption(button).as_deref() == Some("Image…"))
                    .count(),
                1
            );
            for button in buttons {
                assert_reachable(&button, &widgets.scroller);
            }
            vertical.set_value(0.0);
            eprintln!("GTK production layer/editor/artwork reachability assertions executed at {width}x{height}");
        }
        eprintln!("GTK image-backed five-action sizing matrix executed, including two-axis fallback at 640x480");
        // Wide and portrait source paintables must retain their intrinsic proportions;
        // cover performs the crop in the preview, never a rewrite of the source.
        for (index, (_, picture)) in artwork.pictures.borrow().iter().enumerate() {
            let (width, height) = if index % 2 == 0 { (320, 80) } else { (80, 320) };
            let source = gtk::gdk_pixbuf::Pixbuf::new(
                gtk::gdk_pixbuf::Colorspace::Rgb,
                false,
                8,
                width,
                height,
            )
            .unwrap();
            source.fill(0x88cc44ff);
            picture.set_paintable(Some(&gtk::gdk::Texture::for_pixbuf(&source)));
            assert_eq!(picture.paintable().unwrap().intrinsic_width(), width);
            assert_eq!(picture.paintable().unwrap().intrinsic_height(), height);
            assert_eq!(picture.content_fit(), gtk::ContentFit::Cover);
        }
        widgets.root.allocate(640, 480, -1, None);
        assert_artwork_geometry(&artwork, &content, true);
        eprintln!("GTK wide/portrait aspect-preserving cover assertions executed");
        let loaded_bounds: Vec<_> = artwork
            .pictures
            .borrow()
            .iter()
            .map(|(_, picture)| picture.parent().unwrap().compute_bounds(&content).unwrap())
            .collect();
        for (_, picture) in artwork.pictures.borrow().iter() {
            set_picture_path(picture, None);
        }
        widgets.root.allocate(640, 480, -1, None);
        assert_artwork_geometry(&artwork, &content, false);
        for ((_, picture), before) in artwork.pictures.borrow().iter().zip(loaded_bounds) {
            let after = picture.parent().unwrap().compute_bounds(&content).unwrap();
            assert_eq!(
                before.width(),
                after.width(),
                "clearing changes surface width"
            );
            assert_eq!(
                before.height(),
                after.height(),
                "clearing changes surface height"
            );
        }
        eprintln!("GTK empty/loaded/cleared artwork geometry assertions executed");
        let command = "echo full editor text ".repeat(40);
        layers
            .borrow_mut()
            .bind(
                long_name,
                Trigger::KeyPress(8),
                Action::Command(command.clone()),
            )
            .unwrap();
        ui.refresh_summaries(&layers);
        for label in &widgets.encoder_labels {
            let knob = label.parent().unwrap().downcast::<Button>().unwrap();
            assert!(knob.has_css_class("encoder"));
            assert_eq!(knob.width(), knob.height(), "encoder must remain circular");
            assert!(
                knob.child().unwrap().is::<Label>(),
                "knobs are artwork-free"
            );
        }
        for (target, picture) in artwork.pictures.borrow().iter() {
            if matches!(target, ArtworkTarget::EncoderZone(_)) {
                let button = picture
                    .parent()
                    .unwrap()
                    .parent()
                    .unwrap()
                    .downcast::<Button>()
                    .unwrap();
                ui.mark_clean();
                button.emit_clicked();
                assert_eq!(ui.control_picker.selected(), 2);
                assert_eq!(ui.event_model.n_items(), 7);
            }
        }
        let button = key_button(&widgets.key_labels[7]);
        ui.mark_clean();
        button.emit_clicked();
        assert_eq!(ui.control_number_picker.selected(), 7);
        assert_eq!(ui.text_entry.text(), command);
        assert_eq!(
            ui.summaries[7].tooltip_text().unwrap(),
            ui.summaries[7].text()
        );
        eprintln!("GTK production selection and full-editor assertions executed");
        assert_scrollable_workspace(&widgets, &content, &artwork, "cleared long values");
        capture_frontend_matrix(&window, &widgets, &artwork);
        assert_feature_integration(&window, &widgets, &layers, &commands);
        window.close();
    }

    fn capture_frontend_matrix(
        window: &ApplicationWindow,
        widgets: &MonitorWidgets,
        artwork: &ArtworkUi,
    ) {
        let Some(directory) = std::env::var_os("STREAMDECK_QA_DIR") else {
            return;
        };
        let directory = std::path::PathBuf::from(directory);
        let settings = widgets.root.settings();
        let theme = settings.gtk_theme_name();
        let dark = settings.is_gtk_application_prefer_dark_theme();
        for (name, prefer_dark) in [("dark", true), ("light", false)] {
            settings.set_gtk_theme_name(Some(if prefer_dark {
                "Adwaita-dark"
            } else {
                "Adwaita"
            }));
            settings.set_gtk_application_prefer_dark_theme(prefer_dark);
            capture_frontend_variant(window, widgets, artwork, &directory.join(name));
        }
        settings.set_gtk_theme_name(theme.as_deref());
        settings.set_gtk_application_prefer_dark_theme(dark);
    }

    fn capture_frontend_variant(
        window: &ApplicationWindow,
        widgets: &MonitorWidgets,
        artwork: &ArtworkUi,
        directory: &std::path::Path,
    ) {
        std::fs::create_dir_all(directory).unwrap();
        let settings = widgets.root.settings();
        let animations = settings.is_gtk_enable_animations();
        settings.set_gtk_enable_animations(false);
        // GtkFixed keeps the capture child at its requested size, independently
        // of the tiling compositor's allocation of the hosting window.
        let stage = gtk::Fixed::new();
        window.set_child(gtk::Widget::NONE);
        stage.put(&widgets.root, 0.0, 0.0);
        window.set_child(Some(&stage));
        widgets.artwork_section.set_expanded(false);
        for (width, height) in [(640, 480), (1000, 700), (1280, 800), (1840, 980)] {
            widgets.root.set_size_request(width, height);
            let capture = |name: &str| {
                widgets.scroller.vadjustment().set_value(0.0);
                let texture = rendered_texture(window, &widgets.root);
                assert_eq!((texture.width(), texture.height()), (width, height));
                assert_horizontal_overflow_is_layout_minimum(widgets, width);
                texture
                    .save_to_png(directory.join(format!("{width}x{height}-{name}-top.png")))
                    .unwrap();
                let adjustment = widgets.scroller.vadjustment();
                if adjustment.upper() > adjustment.page_size() {
                    adjustment.set_value(adjustment.upper() - adjustment.page_size());
                    rendered_texture(window, &widgets.root)
                        .save_to_png(directory.join(format!("{width}x{height}-{name}-bottom.png")))
                        .unwrap();
                }
            };
            for (name, control, number, button) in [
                (
                    "key-8",
                    ControlKind::Button,
                    Some(8),
                    key_button(&widgets.key_labels[7]),
                ),
                (
                    "dial-4",
                    ControlKind::Encoder,
                    Some(4),
                    widgets.encoder_labels[3]
                        .parent()
                        .unwrap()
                        .downcast::<Button>()
                        .unwrap(),
                ),
                (
                    "touchpad",
                    ControlKind::Touch,
                    None,
                    widgets
                        .touch_status
                        .parent()
                        .unwrap()
                        .next_sibling()
                        .unwrap()
                        .downcast::<gtk::Overlay>()
                        .unwrap()
                        .child()
                        .unwrap()
                        .downcast::<Button>()
                        .unwrap(),
                ),
            ] {
                button.emit_clicked();
                let heading = descendant_with_class(&settings_region(widgets), "control-heading")
                    .unwrap()
                    .downcast::<Label>()
                    .unwrap();
                assert_eq!(heading.text().as_str(), control_heading(control, number));
                capture(&format!("control-{name}"));
            }
            for (target, picture) in artwork.pictures.borrow().iter() {
                if let ArtworkTarget::EncoderZone(zone) = target {
                    picture
                        .parent()
                        .unwrap()
                        .parent()
                        .unwrap()
                        .downcast::<Button>()
                        .unwrap()
                        .emit_clicked();
                    capture(&format!("touchpad-region-{zone}"));
                }
            }
            key_button(&widgets.key_labels[7]).emit_clicked();
            for action in [0, 1, 2, 3, 4, 6] {
                widgets.binding_ui.action_picker.set_selected(action);
                widgets.binding_ui.update_action_visibility();
                capture(&if action == 6 {
                    "play-sound".to_owned()
                } else {
                    format!("legacy-{action}")
                });
            }
            for (index, action) in feature_editor::examples().into_iter().enumerate() {
                widgets.binding_ui.populate_action(&Action::Feature(action));
                capture(&format!("feature-{index}"));
            }
        }
        widgets.binding_ui.action_picker.set_selected(0);
        widgets.binding_ui.update_action_visibility();
        for (width, height) in [(640, 480), (1000, 700), (1280, 800), (1840, 980)] {
            widgets.root.set_size_request(width, height);
            widgets.scroller.vadjustment().set_value(0.0);
            wait_for_frame(&widgets.root);
            for (name, menu) in [
                ("help", &widgets.help_menu),
                ("folders", widgets.feature_runtime.folder_menu()),
                ("obs", &widgets.obs_menu),
            ] {
                let panel = menu.popover().unwrap();
                // Capture on a shared desktop without outside focus changes
                // dismissing the panel between its top and scrolled-end frames.
                let autohide = panel.is_autohide();
                panel.set_autohide(false);
                menu.popup();
                let texture = rendered_texture(window, &panel);
                eprintln!(
                    "GTK panel {name} at {width}x{height}: {}x{}",
                    panel.width(),
                    panel.height()
                );
                texture
                    .save_to_png(directory.join(format!("{width}x{height}-popover-{name}.png")))
                    .unwrap();
                if width == 1000 && name == "organization" {
                    if let Some(docs) = std::env::var_os("STREAMDECK_QA_DOCS_DIR") {
                        let docs = std::path::PathBuf::from(docs);
                        std::fs::create_dir_all(&docs).unwrap();
                        texture
                            .save_to_png(docs.join("organize-profiles-pages.png"))
                            .unwrap();
                    }
                }
                assert!(panel.width() <= width, "{name} exceeds the client width");
                assert!(panel.height() <= height, "{name} exceeds the client height");
                let content = panel.child().unwrap();
                // The configuration menu is a compact button group, while
                // organization/folders/OBS wrap their longer forms in a scroller.
                if let Ok(scroller) = content
                    .last_child()
                    .unwrap()
                    .downcast::<gtk::ScrolledWindow>()
                {
                    scroller.vadjustment().set_value(
                        scroller.vadjustment().upper() - scroller.vadjustment().page_size(),
                    );
                }
                rendered_texture(window, &panel)
                    .save_to_png(directory.join(format!("{width}x{height}-popover-{name}-end.png")))
                    .unwrap();
                panel.popdown();
                assert!(!panel.is_visible(), "popdown dismisses the panel");
                panel.set_autohide(autohide);
            }
            page_ui_tests::capture_page_workflow(window, widgets, (width, height));
        }
        eprintln!("GTK exact-size captures executed: 640x480, 1000x700, 1280x800, 1840x980, all actions, four popovers and page workflows");
        window.set_child(gtk::Widget::NONE);
        stage.remove(&widgets.root);
        widgets.root.set_size_request(-1, -1);
        window.set_child(Some(&widgets.root));
        settings.set_gtk_enable_animations(animations);
    }

    fn assert_feature_integration(
        window: &ApplicationWindow,
        widgets: &MonitorWidgets,
        layers: &Rc<RefCell<LayerStore>>,
        commands: &mpsc::Receiver<LayerCommand>,
    ) {
        use sdeck_plus::desktop_actions::{DesktopAction, MediaCommand};
        use sdeck_plus::features::FeatureAction;
        use sdeck_plus::organization::NavigationAction;
        let ui = &widgets.binding_ui;
        ui.action_picker.set_selected(5);
        ui.feature_editor.assert_roundtrips();
        let feature = FeatureAction::Desktop(DesktopAction::Media(MediaCommand::Mute));
        ui.populate_action(&Action::Feature(feature.clone()));
        assert_eq!(ui.action_picker.selected(), 5);
        assert!(ui.feature_editor.root.is_visible());
        assert!(!ui.modifier_row.is_visible());
        let (layer, trigger, action) = ui.binding_from_widgets(layers).unwrap();
        assert_eq!(action, Action::Feature(feature));
        while commands.try_recv().is_ok() {}
        let mut buttons = Vec::new();
        collect_layout_buttons(widgets.root.upcast_ref(), &mut buttons);
        let find = |label: &str| {
            buttons
                .iter()
                .find(|button| button_caption(button).as_deref() == Some(label))
                .unwrap()
        };
        find("Save binding").emit_clicked();
        assert!(matches!(
            commands.try_recv().unwrap(),
            LayerCommand::SaveBinding(_, Some(_))
        ));
        assert!(commands.try_recv().is_err(), "saving must not execute");
        ui.load_selected_binding(layers);
        assert_eq!(ui.action_picker.selected(), 5);
        find("Test action").emit_clicked();
        let LayerCommand::Execute {
            binding_id,
            action: tested,
        } = commands.try_recv().unwrap()
        else {
            panic!("explicit Test action must dispatch");
        };
        assert_eq!(binding_id, binding_identity(&layer, &trigger));
        assert_eq!(tested, action);
        assert!(commands.try_recv().is_err());

        // The direct sound option uses the existing typed audio action and save path.
        ui.action_picker.set_selected(6);
        assert!(ui.feature_editor.root.is_visible());
        assert!(!ui.application_row.is_visible());
        assert!(!ui.text_row.is_visible());
        let mut sound_entries = Vec::new();
        collect_entries(ui.feature_editor.root.upcast_ref(), &mut sound_entries);
        let path = sound_entries
            .iter()
            .find(|entry| entry.placeholder_text().as_deref() == Some("/home/user/Music/track.ogg"))
            .unwrap();
        assert!(ui.binding_from_widgets(layers).is_err());
        for extension in ["wav", "mp3", "m4a", "flac", "ogg"] {
            let filename = format!("/tmp/recorded sound.{extension}");
            path.set_text(&filename);
            let expected = Action::Feature(FeatureAction::Desktop(DesktopAction::PlayAudio {
                path: filename.into(),
            }));
            assert_eq!(ui.binding_from_widgets(layers).unwrap().2, expected);
            find("Save binding").emit_clicked();
            let LayerCommand::SaveBinding(snapshot, Some(_)) = commands.try_recv().unwrap() else {
                panic!("sound save must persist without executing");
            };
            // The saved binding holds the app's link; the link names the chosen file.
            let stored = &snapshot.layers()[&layer].bindings[&trigger];
            assert_ne!(stored, &expected, "the real path is not what is stored");
            assert_eq!(
                sdeck_plus::asset_links::unlink_action(snapshot.root(), stored),
                expected
            );
            assert!(commands.try_recv().is_err());
            ui.load_selected_binding(layers);
            assert_eq!(ui.action_picker.selected(), 6);
            assert_eq!(ui.binding_from_widgets(layers).unwrap().2, expected);
            find("Test action").emit_clicked();
            let LayerCommand::Execute { action, .. } = commands.try_recv().unwrap() else {
                panic!("explicit sound test must dispatch playback");
            };
            assert_eq!(action, expected);
            assert!(commands.try_recv().is_err());
        }

        // Remove deletes the binding, and the toast's Undo can bring it back.
        let removed_action = layers.borrow().binding(&layer, &trigger).unwrap();
        find("Remove binding").emit_clicked();
        while commands.try_recv().is_ok() {}
        assert!(layers.borrow().binding(&layer, &trigger).is_none());
        let toast = &widgets.toast;
        assert!(toast.action.is_visible());
        toast.action.emit_clicked();
        assert_eq!(
            layers.borrow().binding(&layer, &trigger),
            Some(removed_action)
        );
        assert!(matches!(
            commands.try_recv().unwrap(),
            LayerCommand::SaveBinding(..)
        ));
        assert!(!toast.root.reveals_child());
        while commands.try_recv().is_ok() {}

        let original = layers.borrow().active().to_owned();
        let keys = layers.borrow().names();
        let folder_count = widgets
            .feature_runtime
            .folder_menu()
            .child()
            .unwrap()
            .last_child()
            .unwrap()
            .downcast::<Label>()
            .unwrap();
        let previous_count = folder_count.text().parse::<usize>().unwrap();
        find("New page").emit_clicked();
        let dialog = current_dialog();
        assert_eq!(
            layers.borrow().names(),
            keys,
            "prompting must not create a page"
        );
        dialog.response(ResponseType::Cancel);
        assert_eq!(layers.borrow().active(), original);
        assert!(commands.try_recv().is_err());
        find("New page").emit_clicked();
        let dialog = current_dialog();
        let page_name = page_dialog_entry(&dialog);
        dialog.response(ResponseType::Accept);
        assert!(dialog.is_visible(), "invalid names keep the prompt open");
        assert_eq!(layers.borrow().names(), keys);
        assert!(commands.try_recv().is_err());
        page_name.set_text("Audio Mix");
        dialog.response(ResponseType::Accept);
        let active = layers.borrow().active().to_owned();
        assert_ne!(active, original);
        let LayerCommand::Persist(snapshot, Some(metadata)) = commands.try_recv().unwrap() else {
            panic!("named page creation persists metadata without executing");
        };
        assert_eq!(metadata.current(&snapshot).page_name, "Audio Mix");
        assert_eq!(metadata.current(&snapshot).page, 2);
        assert_eq!(ui.layer_picker.selected(), layer_index(layers, &active));
        assert!(commands.try_recv().is_err());

        find("Rename page").emit_clicked();
        let dialog = current_dialog();
        let page_name = page_dialog_entry(&dialog);
        assert_eq!(page_name.text(), "Audio Mix");
        page_name.set_text("");
        dialog.response(ResponseType::Accept);
        assert!(dialog.is_visible());
        assert_eq!(layers.borrow().active(), active);
        assert!(commands.try_recv().is_err());
        page_name.set_text("Keyboard Mix");
        page_name.emit_activate();
        let LayerCommand::Persist(snapshot, Some(metadata)) = commands.try_recv().unwrap() else {
            panic!("Enter must save the valid page name from its dialog");
        };
        assert_eq!(metadata.current(&snapshot).page_name, "Keyboard Mix");
        assert_eq!(snapshot.active(), active);
        assert!(commands.try_recv().is_err());

        let mut entries = Vec::new();
        let folder_panel = widgets.feature_runtime.folder_menu().popover().unwrap();
        assert_eq!(folder_count.text().parse::<usize>().unwrap(), 0);
        collect_entries(folder_panel.upcast_ref(), &mut entries);
        let folder_name = entries
            .iter()
            .find(|entry| entry.placeholder_text().as_deref() == Some("New folder name"))
            .unwrap();
        folder_name.set_text("Studio");
        find("New folder").emit_clicked();
        assert_eq!(
            layers.borrow().active(),
            active,
            "creating keeps the owning page selected"
        );
        assert_eq!(folder_count.text().parse::<usize>().unwrap(), 1);
        assert_eq!(folder_name.text(), "", "a created name is cleared");
        folder_button(widgets, "Open folder Studio").emit_clicked();
        let folder_key = layers.borrow().active().to_owned();
        assert_ne!(folder_key, active);
        assert_eq!(folder_count.text().parse::<usize>().unwrap(), 0);
        find("Parent").emit_clicked();
        assert_eq!(folder_count.text().parse::<usize>().unwrap(), 1);
        assert_eq!(
            layers.borrow().active(),
            active,
            "Parent returns to the owning page"
        );
        find("Previous").emit_clicked();
        assert_eq!(layers.borrow().active(), original);
        assert_eq!(
            folder_count.text().parse::<usize>().unwrap(),
            previous_count
        );
        find("Next").emit_clicked();
        assert_eq!(layers.borrow().active(), active);
        assert_eq!(folder_count.text().parse::<usize>().unwrap(), 1);
        while commands.try_recv().is_ok() {}
        folder_button(widgets, "Link folder Studio to selected key or dial").emit_clicked();
        let LayerCommand::SaveBinding(snapshot, Some(_)) = commands.try_recv().unwrap() else {
            panic!("linking must save without entering the folder");
        };
        assert_eq!(snapshot.active(), active);
        assert_eq!(layers.borrow().active(), active);
        assert_eq!(
            ui.binding_from_widgets(layers).unwrap().2,
            Action::Feature(FeatureAction::Navigation(NavigationAction::OpenFolder(
                "Studio".into()
            )))
        );
        assert!(commands.try_recv().is_err());
        folder_button(widgets, "Open folder Studio").emit_clicked();
        assert_eq!(layers.borrow().active(), folder_key);
        assert_eq!(folder_count.text().parse::<usize>().unwrap(), 0);
        find("Parent").emit_clicked();
        while commands.try_recv().is_ok() {}
        folder_button(widgets, "Delete folder Studio").emit_clicked();
        current_dialog().response(ResponseType::Cancel);
        assert!(layers.borrow().layers().contains_key(&folder_key));
        assert_eq!(folder_count.text().parse::<usize>().unwrap(), 1);
        assert!(commands.try_recv().is_err());
        folder_button(widgets, "Delete folder Studio").emit_clicked();
        current_dialog().response(ResponseType::Accept);
        assert!(!layers.borrow().layers().contains_key(&folder_key));
        assert_eq!(layers.borrow().active(), active);
        assert_eq!(folder_count.text().parse::<usize>().unwrap(), 0);
        assert!(matches!(
            commands.try_recv().unwrap(),
            LayerCommand::Persist(_, Some(_))
        ));
        assert!(commands.try_recv().is_err());
        find("Delete page").emit_clicked();
        current_dialog().response(ResponseType::Cancel);
        assert!(layers.borrow().layers().contains_key(&active));
        assert!(commands.try_recv().is_err());
        find("Delete page").emit_clicked();
        current_dialog().response(ResponseType::Accept);
        assert!(!layers.borrow().layers().contains_key(&active));
        assert_eq!(layers.borrow().active(), original);
        assert!(matches!(
            commands.try_recv().unwrap(),
            LayerCommand::Persist(_, Some(_))
        ));
        assert!(commands.try_recv().is_err());
        eprintln!("GTK named-page prompts, rename, local folder links, parent navigation and confirmed deletions executed");

        widgets.feature_runtime.execute(
            "timer-test".into(),
            Action::Feature(FeatureAction::Timer { seconds: 60 }),
        );
        widgets
            .feature_runtime
            .report("A separate action failed.", true);
        assert!(widgets
            .feature_runtime
            .status
            .has_css_class("feedback-error"));
        widgets.feature_runtime.report("Action completed.", false);
        assert!(widgets
            .feature_runtime
            .status
            .has_css_class("feedback-success"));
        assert!(!widgets
            .feature_runtime
            .status
            .has_css_class("feedback-error"));
        widgets.feature_runtime.status.set_text("Action queued.");
        assert!(!widgets
            .feature_runtime
            .status
            .has_css_class("feedback-success"));
        assert!(widgets.feature_runtime.timer_status.text().contains("60"));
        widgets.feature_runtime.execute(
            "timer-test".into(),
            Action::Feature(FeatureAction::CancelTimer),
        );
        assert!(!widgets.feature_runtime.timer_active());
        let complete = Rc::new(Cell::new(false));
        let loop_ = glib::MainLoop::new(None, false);
        let loop_on_completion = loop_.clone();
        let completed_signal = complete.clone();
        let signal = widgets
            .feature_runtime
            .timer_status
            .connect_label_notify(move |label| {
                if label.text() == "Timer complete." {
                    completed_signal.set(true);
                    loop_on_completion.quit();
                }
            });
        let timed_out = Rc::new(Cell::new(false));
        let timeout_flag = timed_out.clone();
        let loop_on_timeout = loop_.clone();
        let timeout = glib::timeout_add_local_once(Duration::from_secs(4), move || {
            timeout_flag.set(true);
            loop_on_timeout.quit();
        });
        widgets.feature_runtime.execute(
            "timer-test".into(),
            Action::Feature(FeatureAction::Timer { seconds: 1 }),
        );
        loop_.run();
        widgets.feature_runtime.timer_status.disconnect(signal);
        if !timed_out.get() {
            timeout.remove();
        }
        assert!(complete.get());
        assert!(widgets
            .feature_runtime
            .timer_status
            .has_css_class("feedback-success"));
        assert!(!widgets.feature_runtime.timer_active());
        widgets.feature_runtime.cancel_timer();
        let mut obs_entries = Vec::new();
        collect_entries(
            widgets.feature_runtime.obs_panel.upcast_ref(),
            &mut obs_entries,
        );
        assert_eq!(obs_entries.len(), 2);
        assert!(
            !obs_entries[1].property::<bool>("visibility"),
            "OBS password must be masked"
        );
        obs_entries[0].set_text("ws://127.0.0.1:4456");
        obs_entries[1].set_text("fixture-password");
        while commands.try_recv().is_ok() {}
        find("Test connection").emit_clicked();
        let LayerCommand::ObsProbe(config) = commands.try_recv().unwrap() else {
            panic!("connection test only probes");
        };
        assert_eq!(config.endpoint, "ws://127.0.0.1:4456");
        assert_eq!(config.password, "fixture-password");
        assert!(commands.try_recv().is_err());
        find("Save settings").emit_clicked();
        assert!(matches!(
            commands.try_recv().unwrap(),
            LayerCommand::ObsSave(_)
        ));
        assert!(commands.try_recv().is_err());
        capture_feature_states(window, widgets, layers);
        widgets.feature_runtime.execute(
            "timer-test".into(),
            Action::Feature(FeatureAction::Timer { seconds: 60 }),
        );
        window.close();
        assert!(
            widgets.feature_runtime.timer_active(),
            "closing configuration retains timer source"
        );
        widgets.feature_runtime.cancel_timer();
        assert!(!widgets.feature_runtime.timer_active());
        eprintln!("GTK feature integration: all typed roundtrips, save/reload, explicit Test dispatch, organization controls, timer completion/cancel/hide");
    }

    /// A "Page folders" row action, looked up fresh because rows rebuild
    /// whenever the selected page's folders change.
    fn folder_button(widgets: &MonitorWidgets, caption: &str) -> Button {
        fn collect(widget: &gtk::Widget, buttons: &mut Vec<Button>) {
            if let Some(button) = widget.downcast_ref::<Button>() {
                buttons.push(button.clone());
            }
            let mut child = widget.first_child();
            while let Some(current) = child {
                child = current.next_sibling();
                collect(&current, buttons);
            }
        }
        let panel = widgets.feature_runtime.folder_menu().popover().unwrap();
        let mut buttons = Vec::new();
        collect(panel.upcast_ref(), &mut buttons);
        buttons
            .into_iter()
            .find(|button| button.tooltip_text().as_deref() == Some(caption))
            .unwrap_or_else(|| panic!("folder action {caption:?} is listed"))
    }

    /// The forms of the New/Edit profile dialogs of `window`, shown or not.
    fn profile_dialog_bodies(window: &ApplicationWindow) -> Vec<gtk::Widget> {
        gtk::Window::toplevels()
            .snapshot()
            .into_iter()
            .filter_map(|candidate| candidate.downcast::<gtk::Window>().ok())
            .filter(|candidate| {
                candidate.has_css_class("profile-dialog")
                    && candidate.transient_for().as_ref() == Some(window.upcast_ref())
            })
            .filter_map(|candidate| candidate.child())
            .collect()
    }

    fn collect_entries(widget: &gtk::Widget, entries: &mut Vec<Entry>) {
        if let Some(entry) = widget.downcast_ref::<Entry>() {
            entries.push(entry.clone());
        }
        let mut child = widget.first_child();
        while let Some(current) = child {
            child = current.next_sibling();
            collect_entries(&current, entries);
        }
    }

    fn capture_feature_states(
        window: &ApplicationWindow,
        widgets: &MonitorWidgets,
        layers: &Rc<RefCell<LayerStore>>,
    ) {
        let Some(directory) = std::env::var_os("STREAMDECK_QA_DIR") else {
            return;
        };
        let directory = std::path::PathBuf::from(directory);
        std::fs::create_dir_all(&directory).unwrap();
        // Keep the real widgets mapped, but let their test viewport dimensions
        // be independent of a tiling window manager's native allocation.
        let stage = gtk::Fixed::new();
        window.set_child(None::<&gtk::Widget>);
        stage.put(&widgets.root, 0.0, 0.0);
        window.set_child(Some(&stage));
        for (width, height) in [(1000, 700), (1280, 800)] {
            widgets.root.set_size_request(width, height);
            let capture = |name: &str| {
                widgets.root.allocate(width, height, -1, None);
                let texture = rendered_texture(window, &widgets.root);
                assert_eq!((texture.width(), texture.height()), (width, height));
                let path = directory.join(format!("{name}-{width}x{height}.png"));
                texture.save_to_png(&path).unwrap();
            };
            widgets.binding_ui.action_picker.set_selected(0);
            widgets.binding_ui.update_action_visibility();
            capture("main-navigation");
            widgets.obs_menu.popup();
            let popover = widgets.obs_menu.popover().unwrap();
            let texture = rendered_texture(window, &popover);
            texture
                .save_to_png(directory.join(format!("obs-settings-{width}x{height}.png")))
                .unwrap();
            widgets.obs_menu.popdown();
            widgets.binding_ui.action_picker.set_selected(5);
            widgets.binding_ui.update_action_visibility();
            for category in 0..5 {
                widgets.binding_ui.feature_editor.select_category(category);
                capture(&format!("category-{category}-default"));
            }
            for (index, action) in feature_editor::examples().iter().enumerate() {
                widgets.binding_ui.feature_editor.populate(action);
                assert_eq!(widgets.binding_ui.feature_editor.parse().unwrap(), *action);
                capture(&format!("feature-{index:02}-populated"));
            }
            let ui = &widgets.binding_ui;
            widgets.encoder_labels[2]
                .ancestor(Button::static_type())
                .unwrap()
                .downcast::<Button>()
                .unwrap()
                .emit_clicked();
            ui.event_picker.set_selected(2);
            ui.populate_action(&Action::Feature(
                sdeck_plus::features::FeatureAction::Desktop(
                    sdeck_plus::desktop_actions::DesktopAction::Media(
                        sdeck_plus::desktop_actions::MediaCommand::VolumeDown,
                    ),
                ),
            ));
            assert_eq!(
                ui.binding_from_widgets(layers).unwrap().1,
                Trigger::EncoderCounterClockwise(3)
            );
            capture("encoder-counterclockwise-volume");
            ui.event_picker.set_selected(1);
            ui.populate_action(&Action::Feature(
                sdeck_plus::features::FeatureAction::Device(
                    sdeck_plus::device_control::DeviceAction::AdjustBrightness(5),
                ),
            ));
            assert_eq!(
                ui.binding_from_widgets(layers).unwrap().1,
                Trigger::EncoderClockwise(3)
            );
            capture("encoder-clockwise-brightness");
            widgets
                .touch_status
                .parent()
                .unwrap()
                .next_sibling()
                .unwrap()
                .downcast::<gtk::Overlay>()
                .unwrap()
                .child()
                .unwrap()
                .downcast::<Button>()
                .unwrap()
                .emit_clicked();
            ui.event_picker.set_selected(3);
            ui.populate_action(&Action::Feature(
                sdeck_plus::features::FeatureAction::Navigation(
                    sdeck_plus::organization::NavigationAction::NextPage,
                ),
            ));
            assert_eq!(
                ui.binding_from_widgets(layers).unwrap().1,
                Trigger::TouchSwipe(sdeck_plus::layers::SwipeDirection::Left)
            );
            capture("touch-swipe-navigation");
        }
        window.set_child(None::<&gtk::Widget>);
        stage.remove(&widgets.root);
        widgets.root.set_size_request(-1, -1);
        window.set_child(Some(&widgets.root));
        eprintln!(
            "GTK actual Gsk rendered feature captures saved to {}",
            directory.display()
        );
    }

    fn assert_shared_artwork_editor(
        widgets: &MonitorWidgets,
        content: &gtk::Widget,
        artwork: &ArtworkUi,
        source: &std::path::Path,
    ) {
        let picker = &widgets.target_picker;
        assert_eq!(picker.model().unwrap().n_items(), 5);
        let mut buttons = Vec::new();
        collect_layout_buttons(content, &mut buttons);
        let clear = buttons
            .iter()
            .find(|b| button_caption(b).as_deref() == Some("Clear"))
            .unwrap();
        assert!(clear.is_sensitive());
        // Key 1 is the initial target and the picker starts on entry 0: move it so
        // selecting entry 0 below is a real change.
        picker.set_selected(1);
        for (index, target) in ArtworkTarget::TOUCH.into_iter().enumerate() {
            picker.set_selected(index as u32);
            assert_eq!(artwork.selected_target.get(), target);
            let owner = artwork.capture_owner();
            picker.set_selected(((index + 1) % 5) as u32);
            // Encoder selection changes only the binding, never the image target.
            let encoder = widgets.encoder_labels[index % 4]
                .parent()
                .unwrap()
                .downcast::<Button>()
                .unwrap();
            let explicit_target = artwork.selected_target.get();
            encoder.emit_clicked();
            assert_eq!(artwork.selected_target.get(), explicit_target);
            assert_eq!(widgets.binding_ui.control_picker.selected(), 1);
            artwork.import(&owner, source).unwrap();
            assert!(artwork
                .store
                .borrow()
                .as_ref()
                .unwrap()
                .assigned_path_in_layer("Base", target)
                .is_some());
            picker.set_selected(index as u32);
            clear.emit_clicked();
            assert!(artwork
                .store
                .borrow()
                .as_ref()
                .unwrap()
                .assigned_path_in_layer("Base", target)
                .is_none());
        }
        // The same shared Clear must use the active layer, unlike a captured chooser.
        artwork.layers.borrow_mut().create("Studio").unwrap();
        picker.set_selected(0);
        let owner = artwork.capture_owner();
        artwork.layers.borrow_mut().select("Studio");
        key_button(&widgets.key_labels[7]).emit_clicked();
        assert_eq!(artwork.selected_target.get(), ArtworkTarget::Keypad(8));
        artwork.import(&owner, source).unwrap();
        // Keys do not move the picker: change entry, then return to the strip.
        picker.set_selected(1);
        picker.set_selected(0);
        assert_eq!(
            artwork.selected_target.get(),
            ArtworkTarget::TouchStripBackground
        );
        clear.emit_clicked();
        assert!(artwork
            .store
            .borrow()
            .as_ref()
            .unwrap()
            .assigned_path_in_layer("Base", ArtworkTarget::TouchStripBackground)
            .is_some());
        assert!(artwork
            .store
            .borrow()
            .as_ref()
            .unwrap()
            .assigned_path_in_layer("Studio", ArtworkTarget::TouchStripBackground)
            .is_none());
        // Restore the layer models so the existing long-value matrix stays meaningful.
        artwork
            .remove_layer(layer_index(&artwork.layers, "Studio") as usize)
            .unwrap();
        artwork.layers.borrow_mut().select("Base");
        clear.emit_clicked();
        for (target, picture) in artwork.pictures.borrow().iter() {
            match target {
                ArtworkTarget::Keypad(key) => {
                    let button = key_button(&widgets.key_labels[*key as usize - 1]);
                    button.emit_clicked();
                    assert_eq!(artwork.selected_target.get(), *target);
                    assert_eq!(
                        widgets.binding_ui.control_number_picker.selected(),
                        *key as u32 - 1
                    );
                }
                ArtworkTarget::EncoderZone(zone) => {
                    picture
                        .parent()
                        .unwrap()
                        .parent()
                        .unwrap()
                        .downcast::<Button>()
                        .unwrap()
                        .emit_clicked();
                    assert_eq!(artwork.selected_target.get(), *target);
                    assert_eq!(widgets.binding_ui.control_picker.selected(), 2);
                    assert_eq!(widgets.binding_ui.control_number(), Some(*zone));
                    assert_eq!(widgets.binding_ui.event_model.n_items(), 7);
                    let heading =
                        descendant_with_class(&settings_region(widgets), "control-heading")
                            .unwrap()
                            .downcast::<Label>()
                            .unwrap();
                    assert_eq!(
                        heading.text().as_str(),
                        control_heading(ControlKind::Touch, Some(*zone))
                    );
                    key_button(&widgets.key_labels[0]).emit_clicked();
                    assert_eq!(
                        heading.text().as_str(),
                        control_heading(ControlKind::Button, Some(1))
                    );
                }
                ArtworkTarget::TouchStripBackground => {
                    // Keys leave the picker alone: move it so entry 0 is a real change.
                    picker.set_selected(1);
                    picker.set_selected(
                        ArtworkTarget::TOUCH
                            .iter()
                            .position(|t| t == target)
                            .unwrap() as u32,
                    );
                    assert_eq!(artwork.selected_target.get(), *target);
                }
            }
        }
        eprintln!("GTK shared editor executed: all 13 assign/clear paths (keys via their buttons), key/zone/background selection, encoder independence, chooser target/layer capture and active-layer Clear");
    }

    fn assert_scrollable_workspace(
        widgets: &MonitorWidgets,
        content: &gtk::Widget,
        artwork: &ArtworkUi,
        phase: &str,
    ) {
        widgets.artwork_section.set_expanded(false);
        for action in 0..5 {
            widgets.binding_ui.action_picker.set_selected(action);
            widgets.binding_ui.update_action_visibility();
            // The three panels should fit even at the former, shorter default height.
            widgets.root.allocate(DEFAULT_WIDTH, 700, -1, None);
            let minimum = content.measure(Orientation::Vertical, DEFAULT_WIDTH - 48).0;
            let horizontal = widgets.scroller.hadjustment();
            let vertical = widgets.scroller.vadjustment();
            // Editing below the fold may have scrolled to the focused field.
            // Reset the viewport for the geometry matrix, not application state.
            vertical.set_value(0.0);
            eprintln!("GTK scrollable workspace {phase} action {action}: height-for-width(924)={minimum}, allocation={}x{}, upper/page={}/{}, {}/{}", content.width(), content.height(), horizontal.upper(), horizontal.page_size(), vertical.upper(), vertical.page_size());
            assert!(
                horizontal.upper() <= horizontal.page_size(),
                "normal width scrolls"
            );
            assert!(
                vertical.upper() <= vertical.page_size(),
                "the inspector fits beside the preview"
            );
            assert_eq!(horizontal.value(), 0.0);
            assert_eq!(vertical.value(), 0.0);
            assert_visible_bounds(content, &widgets.root);
            let editor = settings_region(widgets).compute_bounds(content).unwrap();
            let preview = device_canvas(widgets).compute_bounds(content).unwrap();
            assert!(editor.x() >= preview.x() + preview.width() - 1.0);
            assert_eq!(widgets.key_labels.len(), 8);
            for (index, label) in widgets.key_labels.iter().enumerate() {
                let button = key_button(label);
                assert!(!label.is_visible(), "key name overlay visible: {phase}");
                assert!(button
                    .tooltip_text()
                    .unwrap()
                    .contains(&(index + 1).to_string()));
                for pressed in [true, false] {
                    label.set_text(&format!(
                        "KEY {} · {}",
                        index + 1,
                        if pressed { "PRESSED" } else { "IDLE" }
                    ));
                    set_active(label, pressed);
                    assert!(
                        !label.is_visible(),
                        "live update revealed key name: {phase}"
                    );
                    assert_eq!(
                        label.parent().unwrap().has_css_class("control-active"),
                        pressed
                    );
                }
            }
            eprintln!("GTK hidden key overlays and live updates executed: {phase}");
            assert_eq!(widgets.encoder_labels.len(), 4);
            let selected = widgets
                .key_labels
                .iter()
                .map(key_button)
                .find(|button| button.has_css_class("control-selected"));
            for (index, label) in widgets.encoder_labels.iter().enumerate() {
                let knob = label.parent().unwrap().downcast::<Button>().unwrap();
                assert!(!label.is_visible(), "dial legend visible: {phase}");
                assert!(knob
                    .tooltip_text()
                    .unwrap()
                    .contains(&format!("Encoder {}", index + 1)));
                // The checks above poke the editor directly; treat it as saved.
                widgets.binding_ui.mark_clean();
                knob.emit_clicked();
                assert!(knob.has_css_class("control-selected"));
                label.set_text(&format!("DIAL {}\n3 ticks · +3", index + 1));
                assert!(
                    !label.is_visible(),
                    "rotation revealed dial legend: {phase}"
                );
                for pressed in [true, false] {
                    label.set_text(&format!(
                        "DIAL {}\n{} · 3 ticks",
                        index + 1,
                        if pressed { "PRESSED" } else { "IDLE" }
                    ));
                    set_active(label, pressed);
                    assert!(!label.is_visible(), "press revealed dial legend: {phase}");
                    assert_eq!(knob.has_css_class("control-active"), pressed);
                    assert!(knob.has_css_class("control-selected"));
                }
            }
            if let Some(button) = selected {
                button.emit_clicked();
            }
            eprintln!("GTK hidden dial legends, tooltip identities and selected/live surfaces executed: {phase}");
            assert_eq!(widgets.binding_ui.summaries.len(), 13);
            assert_artwork_geometry(artwork, content, phase == "loaded long values");
            let settings = sidebar_settings(widgets);
            let device = device_canvas(widgets);
            let settings_bounds = settings_region(widgets).compute_bounds(content).unwrap();
            let device_bounds = device.compute_bounds(content).unwrap();
            eprintln!(
                "GTK aligned panels {phase} action {action}: settings={}, preview={}, top={}/{}",
                settings_bounds.height(),
                device_bounds.height(),
                settings_bounds.y(),
                device_bounds.y()
            );
            assert_eq!(settings.clone().downcast::<GtkBox>().unwrap().spacing(), 10);
            assert!(settings_bounds.x() >= device_bounds.x() + device_bounds.width() - 1.0);
            let scale = preview_scale(widgets);
            assert!(
                (device_bounds.height() - 428.0 * scale).abs() <= 1.0,
                "preview card scales uniformly, never stretches: {device_bounds:?} at {scale}"
            );
            let bounds = content.compute_bounds(&widgets.root).unwrap();
            assert_eq!(bounds.y(), 0.0, "the header stays flush with the window");
            let window_width = DEFAULT_WIDTH as f32;
            assert_eq!(
                bounds.width(),
                window_width,
                "shell uses the full window width"
            );
            assert!((bounds.x() + bounds.width() / 2.0 - window_width / 2.0).abs() <= 1.0);
            let mut buttons = Vec::new();
            collect_layout_buttons(content, &mut buttons);
            for caption in ["Image…", "Clear"] {
                assert_eq!(
                    buttons
                        .iter()
                        .filter(|button| button_caption(button).as_deref() == Some(caption))
                        .count(),
                    0,
                    "artwork controls stay inside their collapsed disclosure"
                );
            }
            assert!(widgets.feature_runtime.profile_tabs().is_visible());
            assert!(widgets
                .feature_runtime
                .profile_tabs()
                .current_page()
                .is_some());
            // A selected key has one event and takes its action from the catalog.
            assert!(!widgets.binding_ui.action_picker.is_visible());
            assert!(!widgets.binding_ui.event_picker.is_visible());
        }
        eprintln!("GTK 1120x700 {phase} five-action scrollable workspace assertions executed");
        widgets.artwork_section.set_expanded(true);
    }

    fn assert_visible_bounds(widget: &gtk::Widget, root: &impl IsA<gtk::Widget>) {
        // Overlay scrollbars belong to their scroller, not to the content measure.
        if !widget.is_visible() || widget.is::<gtk::Scrollbar>() {
            return;
        }
        if let Some(label) = widget.downcast_ref::<Label>() {
            assert_ne!(label.text(), "LAST EVENT");
        }
        assert!(!widget.has_css_class("events-card"));
        let bounds = widget.compute_bounds(root).unwrap();
        assert!(
            bounds.x() >= -1.0 && bounds.x() + bounds.width() <= root.width() as f32 + 1.0,
            "widget {} outside client width: {bounds:?}",
            widget.type_().name()
        );
        // Internal entry/textview contents may intentionally scroll long editable text.
        if widget.is::<Entry>() || widget.is::<TextView>() || widget.is::<gtk::DropDown>() {
            return;
        }
        let mut child = widget.first_child();
        while let Some(current) = child {
            child = current.next_sibling();
            assert_visible_bounds(&current, root);
        }
    }

    fn rendered_pixels(window: &ApplicationWindow, widget: &impl IsA<gtk::Widget>) -> Vec<u8> {
        let widget = widget.as_ref();
        let texture = rendered_texture(window, widget);
        if let Some(directory) = std::env::var_os("STREAMDECK_QA_DIR") {
            static FRAME: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let directory = std::path::PathBuf::from(directory);
            std::fs::create_dir_all(&directory).unwrap();
            let index = FRAME.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            texture
                .save_to_png(directory.join(format!("render-{index}.png")))
                .unwrap();
        }
        let mut pixels = vec![0; widget.width() as usize * widget.height() as usize * 4];
        texture.download(&mut pixels, widget.width() as usize * 4);
        pixels
    }

    fn wait_for_frame(widget: &impl IsA<gtk::Widget>) {
        let clock = widget.as_ref().frame_clock().expect("mapped frame clock");
        let main_loop = glib::MainLoop::new(None, false);
        let painted = Rc::new(Cell::new(false));
        let painted_signal = painted.clone();
        let loop_on_paint = main_loop.clone();
        let baseline = clock.frame_counter();
        let signal = clock.connect_after_paint(move |clock| {
            if clock.frame_counter() > baseline {
                painted_signal.set(true);
                loop_on_paint.quit();
            }
        });
        let timed_out = Rc::new(Cell::new(false));
        let timeout_flag = timed_out.clone();
        let loop_on_timeout = main_loop.clone();
        let timeout = glib::timeout_add_local_once(Duration::from_secs(5), move || {
            timeout_flag.set(true);
            loop_on_timeout.quit();
        });
        widget.as_ref().queue_draw();
        clock.request_phase(
            gtk::gdk::FrameClockPhase::UPDATE
                | gtk::gdk::FrameClockPhase::LAYOUT
                | gtk::gdk::FrameClockPhase::PAINT
                | gtk::gdk::FrameClockPhase::AFTER_PAINT,
        );
        main_loop.run();
        clock.disconnect(signal);
        if !timed_out.get() {
            timeout.remove();
        }
        assert!(painted.get(), "GTK did not render before timeout");
    }

    fn rendered_texture(
        window: &impl IsA<gtk::Native>,
        widget: &impl IsA<gtk::Widget>,
    ) -> gtk::gdk::Texture {
        rendered_texture_with(&window.renderer().unwrap(), widget)
    }

    /// [`rendered_texture`] drawn by `renderer` instead of the window's own renderer.
    fn rendered_texture_with(
        renderer: &gtk::gsk::Renderer,
        widget: &impl IsA<gtk::Widget>,
    ) -> gtk::gdk::Texture {
        let widget = widget.as_ref();
        let paintable = gtk::WidgetPaintable::new(Some(widget));
        let renderer = renderer.clone();
        let main_loop = glib::MainLoop::new(None, false);
        let captured = Rc::new(RefCell::new(None));
        let result = captured.clone();
        let done = main_loop.clone();
        let target = widget.clone();
        let capture = Rc::new(move || {
            let snapshot = gtk::Snapshot::new();
            gtk::WidgetPaintable::new(Some(&target)).snapshot(
                &snapshot,
                f64::from(target.width()),
                f64::from(target.height()),
            );
            if let Some(node) = snapshot.to_node() {
                *result.borrow_mut() = Some(renderer.render_texture(
                    &node,
                    Some(&gtk::graphene::Rect::new(
                        0.0,
                        0.0,
                        target.width() as f32,
                        target.height() as f32,
                    )),
                ));
                done.quit();
            }
        });
        let clock = widget.frame_clock().unwrap();
        let phases = gtk::gdk::FrameClockPhase::UPDATE
            | gtk::gdk::FrameClockPhase::LAYOUT
            | gtk::gdk::FrameClockPhase::PAINT
            | gtk::gdk::FrameClockPhase::AFTER_PAINT;
        let redraw = clock.clone();
        let invalidated =
            paintable.connect_invalidate_contents(move |_| redraw.request_phase(phases));
        let baseline = clock.frame_counter();
        let callback = capture.clone();
        let painted = clock.connect_after_paint(move |clock| {
            if clock.frame_counter() > baseline {
                callback();
            }
        });
        let expired = Rc::new(Cell::new(false));
        let flag = expired.clone();
        let done = main_loop.clone();
        let deadline = glib::timeout_add_local_once(Duration::from_secs(10), move || {
            flag.set(true);
            done.quit();
        });
        widget.queue_draw();
        clock.request_phase(phases);
        if captured.borrow().is_none() {
            main_loop.run();
        }
        paintable.disconnect(invalidated);
        clock.disconnect(painted);
        if !expired.get() {
            deadline.remove();
        }
        assert!(
            !expired.get(),
            "GTK content was not published: {} visible={} mapped={} size={}x{}",
            widget.type_().name(),
            widget.is_visible(),
            widget.is_mapped(),
            widget.width(),
            widget.height()
        );
        let texture = captured.borrow_mut().take().expect("published GTK content");
        texture
    }

    fn assert_inactive_backgrounds(
        window: &ApplicationWindow,
        widgets: &MonitorWidgets,
        content: &gtk::Widget,
        artwork: &ArtworkUi,
    ) {
        if let Some(directory) = std::env::var_os("STREAMDECK_QA_DIR") {
            std::fs::create_dir_all(&directory).unwrap();
            rendered_texture(window, &widgets.root)
                .save_to_png(std::path::PathBuf::from(directory).join("profile-tabs-shell.png"))
                .unwrap();
        }
        let background = |widget: &gtk::Widget, x: usize, y: usize| {
            let pixels = rendered_pixels(window, widget);
            let offset = (y * widget.width() as usize + x) * 4;
            pixels[offset..offset + 4].to_vec()
        };
        let header = background(window.upcast_ref(), 5, 5);
        assert_eq!(header[3], 255);
        let device = device_canvas(widgets);
        let library = descendant_with_class(content, "action-catalog").unwrap();
        let settings = settings_region(widgets);
        for panel in [&settings, &library] {
            assert_eq!(
                background(panel, 3, panel.height() as usize / 2),
                header,
                "the header and the two side panels share a continuous surface"
            );
        }
        let canvas = descendant_with_class(content, "studio-canvas").unwrap();
        let expected = background(&canvas, 3, 3);
        assert_ne!(
            expected, header,
            "the canvas contrasts with the side panels"
        );
        let chassis = device.first_child().unwrap();
        assert!(chassis.has_css_class("hardware-chassis"));
        assert_ne!(background(&chassis, 10, 100), expected);
        for (_, picture) in artwork.pictures.borrow().iter() {
            assert_eq!(picture.content_fit(), gtk::ContentFit::Cover);
        }
        let focused = key_button(&widgets.key_labels[0]);
        assert!(focused.has_css_class("control-selected"));
        // Signal-only activation does not focus like a physical button click.
        // Bring the sampled control into the viewport before comparing pixels.
        assert!(focused.grab_focus());
        window.set_focus_visible(false);
        let selected = rendered_pixels(window, &widgets.root);
        focused.remove_css_class("control-selected");
        let unselected = rendered_pixels(window, &widgets.root);
        assert!(selected != unselected, "selection remains visible");
        focused.add_css_class("control-selected");
        let idle = rendered_pixels(window, &widgets.root);
        set_active(&widgets.key_labels[0], true);
        assert!(
            idle != rendered_pixels(window, &widgets.root),
            "live state remains visible"
        );
        set_active(&widgets.key_labels[0], false);
        assert!(focused.grab_focus());
        window.set_focus_visible(false);
        let before = rendered_pixels(window, &widgets.root);
        window.set_focus_visible(true);
        let after = rendered_pixels(window, &widgets.root);
        assert!(focused
            .state_flags()
            .contains(gtk::StateFlags::FOCUS_VISIBLE));
        assert!(
            before != after,
            "keyboard focus must remain visually distinct"
        );
        window.set_focus_visible(false);
        eprintln!("GTK rendered inactive background equality and keyboard-focus distinction assertions executed");
    }

    fn button_caption(button: &Button) -> Option<glib::GString> {
        button
            .label()
            .or_else(|| {
                button
                    .child()
                    .and_then(|child| child.downcast::<GtkBox>().ok())
                    .and_then(|content| content.last_child())
                    .and_then(|child| child.downcast::<Label>().ok())
                    .map(|label| label.text())
            })
            // Icon-only buttons are named by the first line of their tooltip.
            .or_else(|| {
                button
                    .tooltip_text()
                    .map(|tip| tip.lines().next().unwrap_or_default().into())
            })
    }

    /// The discard prompt specifically, so a stray dialog from another test cannot answer it.
    fn discard_dialog() -> gtk::MessageDialog {
        gtk::Window::toplevels()
            .snapshot()
            .into_iter()
            .filter_map(|window| window.downcast::<gtk::MessageDialog>().ok())
            .find(|dialog| {
                dialog.is_visible()
                    && dialog.property::<Option<String>>("text").as_deref()
                        == Some("Discard unsaved changes?")
            })
            .expect("unsaved edits must prompt before switching")
    }

    fn current_dialog() -> gtk::Dialog {
        gtk::Window::toplevels()
            .snapshot()
            .into_iter()
            .filter_map(|window| window.downcast::<gtk::Dialog>().ok())
            .find(|dialog| dialog.is_visible())
            .expect("the action opens a native dialog")
    }

    fn page_dialog_entry(dialog: &gtk::Dialog) -> Entry {
        let mut entries = Vec::new();
        collect_entries(dialog.content_area().upcast_ref(), &mut entries);
        entries
            .into_iter()
            .find(|entry| entry.placeholder_text().as_deref() == Some("Page name"))
            .expect("the dialog contains its named-page input")
    }

    fn device_canvas(widgets: &MonitorWidgets) -> gtk::Widget {
        key_button(&widgets.key_labels[0])
            .parent()
            .unwrap()
            .parent()
            .unwrap()
    }

    /// Uniform presentation scale of the hardware preview, from the chassis bounds.
    fn preview_scale(widgets: &MonitorWidgets) -> f32 {
        let chassis = key_button(&widgets.key_labels[0]).parent().unwrap();
        let preview = device_canvas(widgets)
            .parent()
            .unwrap()
            .downcast::<scaled_bin::ScaledBin>()
            .unwrap();
        let bounds = chassis.compute_bounds(&preview).unwrap();
        assert!((bounds.width() / 426.0 - preview.scale() as f32).abs() < 0.01);
        bounds.width() / 426.0
    }

    fn key_button(label: &Label) -> Button {
        label
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .downcast::<Button>()
            .unwrap()
    }

    /// The configuration region: the form's own scroller, which stays put while
    /// the form scrolls inside it.
    fn settings_region(widgets: &MonitorWidgets) -> gtk::Widget {
        // The editor card: its fixed heading row above the scrolling form region.
        sidebar_settings(widgets)
            .ancestor(gtk::ScrolledWindow::static_type())
            .and_then(|scroller| scroller.parent())
            .expect("configuration region card")
    }

    fn sidebar_settings(widgets: &MonitorWidgets) -> gtk::Widget {
        widgets
            .binding_ui
            .action_picker
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .parent()
            .unwrap()
    }

    /// The three panels never scroll sideways as a whole (L-sidebars): the window cannot get
    /// narrower than their minimum, and the catalog never wraps under the preview instead.
    fn assert_horizontal_overflow_is_layout_minimum(widgets: &MonitorWidgets, width: i32) {
        let horizontal = widgets.scroller.hadjustment();
        assert!(
            horizontal.upper() <= horizontal.page_size(),
            "the panels never scroll sideways at {width}"
        );
    }

    /// Both side panels hug the canvas, even while horizontally scrolled.
    fn assert_catalog_beside_preview(widgets: &MonitorWidgets, content: &gtk::Widget, width: i32) {
        let bounds = |class| {
            descendant_with_class(content, class)
                .unwrap()
                .compute_bounds(content)
                .unwrap()
        };
        let library = bounds("settings-sidebar");
        let canvas = bounds("studio-canvas");
        let inspector = settings_region(widgets).compute_bounds(content).unwrap();
        assert!(
            (library.x() + library.width() - canvas.x()).abs() < 1.0,
            "library at {width}"
        );
        assert!(
            (canvas.x() + canvas.width() - inspector.x()).abs() < 1.0,
            "inspector at {width}"
        );
        for panel in [library, inspector] {
            assert!((panel.y() - canvas.y()).abs() < 1.0);
            assert!((panel.height() - canvas.height()).abs() < 1.0);
        }
    }

    fn descendant_with_class(root: &gtk::Widget, class: &str) -> Option<gtk::Widget> {
        if root.has_css_class(class) {
            return Some(root.clone());
        }
        let mut child = root.first_child();
        while let Some(next) = child {
            if let Some(found) = descendant_with_class(&next, class) {
                return Some(found);
            }
            child = next.next_sibling();
        }
        None
    }

    fn assert_compact_responsive_regions(widgets: &MonitorWidgets, content: &gtk::Widget) {
        // The smallest window the panels allow.
        let smallest = widgets.root.measure(Orientation::Horizontal, -1).0;
        let lowest = widgets.root.measure(Orientation::Vertical, smallest).0;
        for (width, height) in [(1840, 980), (1000, 700), (smallest, lowest)] {
            widgets.root.allocate(width, height, -1, None);
            let device = device_canvas(widgets).compute_bounds(content).unwrap();
            let editor = settings_region(widgets).compute_bounds(content).unwrap();
            let shell = content.compute_bounds(&widgets.root).unwrap();
            let header = content
                .first_child()
                .unwrap()
                .compute_bounds(content)
                .unwrap();
            let tabs = widgets.feature_runtime.profile_tabs();
            let tab_header = tabs.first_child().unwrap().compute_bounds(content).unwrap();
            let pagebar = descendant_with_class(content, "navigation-card")
                .unwrap()
                .compute_bounds(content)
                .unwrap();
            assert!(header.x().abs() <= 1.0);
            assert!((header.width() - shell.width()).abs() <= 1.0);
            assert!(tab_header.x().abs() <= 1.0);
            assert!((tab_header.width() - shell.width()).abs() <= 1.0);
            assert!(tab_header.y() >= header.y() + header.height() - 1.0);
            assert!(tab_header.height() < 60.0, "profile tools stay compact");
            let canvas = descendant_with_class(content, "studio-canvas")
                .unwrap()
                .compute_bounds(content)
                .unwrap();
            assert!((pagebar.x() - canvas.x()).abs() <= 1.0);
            assert!((pagebar.width() - canvas.width()).abs() <= 1.0);
            if width == 1840 {
                assert_eq!(
                    shell.width(),
                    SHELL_MAX_WIDTH as f32,
                    "wide configuration shell stops at its maximum measure: {shell:?}"
                );
                assert!((shell.x() + shell.width() / 2.0 - width as f32 / 2.0).abs() <= 1.0);
                assert!(device.x() >= 0.0 && editor.x() >= 0.0);
            } else if width == smallest {
                assert_eq!(
                    shell.width(),
                    smallest as f32,
                    "narrow shell uses available width"
                );
            }
            let scale = preview_scale(widgets);
            assert!((PREVIEW_MIN_SCALE as f32..=PREVIEW_MAX_SCALE as f32).contains(&scale));
            assert!(
                (device.width() - 440.0 * scale).abs() <= 1.0
                    && (device.height() - 428.0 * scale).abs() <= 1.0,
                "preview scales uniformly instead of stretching: {device:?} at {scale}"
            );
            let cell = device_canvas(widgets).parent().unwrap();
            assert!(
                cell.width() as f32 - device.width() <= 64.0
                    || cell.height() as f32 - device.height() <= 64.0,
                "preview must fill its region in one dimension: {device:?}, cell {}x{}",
                cell.width(),
                cell.height()
            );
            assert!(
                (280.0..=385.0).contains(&editor.width()),
                "bounded reading width: {editor:?}"
            );
            assert!(editor.x() >= device.x() + device.width() - 1.0);
            assert_horizontal_overflow_is_layout_minimum(widgets, width);
            assert_catalog_beside_preview(widgets, content, width);
        }
        let previous = widgets.binding_ui.action_picker.selected();
        widgets.binding_ui.action_picker.set_selected(7);
        widgets.root.allocate(1000, 700, -1, None);
        assert!(
            sidebar_settings(widgets).height() < 428,
            "empty inspector should use its natural height"
        );
        widgets.binding_ui.action_picker.set_selected(previous);
        widgets.root.allocate(1000, 700, -1, None);
        let button = ui::icon_button("go-previous-symbolic", "Previous page");
        let caption = ui::button("document-new-symbolic", "New page");
        let row = GtkBox::new(Orientation::Horizontal, 8);
        // The window may be taller than the row; measure natural button sizes.
        row.set_valign(gtk::Align::Start);
        row.append(&button);
        row.append(&caption);
        let window = gtk::Window::new();
        window.set_child(Some(&row));
        window.present();
        wait_for_frame(&window);
        assert_eq!(
            button.width(),
            button.height(),
            "icon-only hit area must be square"
        );
        // GTK sizes report the content box; compare the full 34px outer heights.
        let outer_height = |widget: &Button| widget.measure(Orientation::Vertical, -1).0;
        assert_eq!(outer_height(&button), outer_height(&caption));
        let icon = button.child().unwrap();
        let bounds = icon.compute_bounds(&button).unwrap();
        assert!((bounds.x() + bounds.width() / 2.0 - button.width() as f32 / 2.0).abs() <= 1.0);
        window.destroy();
    }

    fn assert_sidebar_hierarchy(widgets: &MonitorWidgets, content: &gtk::Widget) {
        let settings = sidebar_settings(widgets);
        assert!(settings.next_sibling().is_none(), "no event card");
        // The form sits in its own vertical scroller under the editor card's fixed heading
        // row, and the card sits in the workspace column.
        let editor_card = settings_region(widgets);
        assert_eq!(
            settings
                .ancestor(gtk::ScrolledWindow::static_type())
                .unwrap()
                .parent(),
            Some(editor_card.clone())
        );
        // The card sits in its fixed-width frame (L-inspector-width), the body's last panel.
        let frame = editor_card.parent().unwrap();
        assert!(frame.is::<stable_width::StableWidth>());
        let body = frame.parent().unwrap().downcast::<GtkBox>().unwrap();
        assert_eq!(body.orientation(), Orientation::Horizontal);
        assert_eq!(body.spacing(), 0);
        assert!(body.has_css_class("configuration-grid"));
        let library = body.first_child().unwrap();
        assert!(library.has_css_class("settings-sidebar"));
        assert!(library
            .next_sibling()
            .unwrap()
            .has_css_class("studio-canvas"));
        assert_eq!(body.last_child(), Some(frame));
        let shell = content.clone().downcast::<GtkBox>().unwrap();
        assert_eq!(shell.spacing(), 0);
        assert_eq!(
            (
                shell.margin_top(),
                shell.margin_bottom(),
                shell.margin_start(),
                shell.margin_end()
            ),
            (0, 0, 0, 0)
        );
        for panel in [device_canvas(widgets), editor_card] {
            let panel = panel.downcast::<GtkBox>().unwrap();
            assert!(panel.has_css_class("card"));
            assert_eq!(
                panel.spacing(),
                if panel.has_css_class("device-canvas") {
                    4
                } else {
                    12
                }
            );
            assert_eq!(
                (
                    panel.margin_top(),
                    panel.margin_bottom(),
                    panel.margin_start(),
                    panel.margin_end()
                ),
                (0, 0, 0, 0)
            );
        }
        // The panels never scroll as a whole: each one scrolls inside itself (L-sidebars).
        assert_eq!(widgets.scroller.hscrollbar_policy(), gtk::PolicyType::Never);
        assert_eq!(widgets.scroller.vscrollbar_policy(), gtk::PolicyType::Never);
        eprintln!("GTK sidebar hierarchy and spacing assertions executed");
    }

    fn assert_sidebar_geometry(widgets: &MonitorWidgets, content: &gtk::Widget) {
        // The editor card: fixed heading row, then the scrolling form.
        let settings = settings_region(widgets);
        let device = device_canvas(widgets);
        let navigation = descendant_with_class(content, "navigation-card").expect("navigation");
        let bounds = navigation.compute_bounds(content).unwrap();
        let preview = device.compute_bounds(content).unwrap();
        assert!(
            preview.y() >= bounds.y() + bounds.height() + 7.0,
            "page navigation stays above the device"
        );
        for panel in [&device, &settings] {
            let bounds = panel.compute_bounds(content).unwrap();
            let first = panel
                .first_child()
                .unwrap()
                .compute_bounds(content)
                .unwrap();
            if panel.has_css_class("device-canvas") {
                let scale = preview_scale(widgets);
                assert!(
                    (first.width() - 426.0 * scale).abs() <= 1.0
                        && (first.height() - 414.0 * scale).abs() <= 1.0
                );
                assert!(
                    (first.x() + first.width() / 2.0 - bounds.x() - bounds.width() / 2.0).abs()
                        <= 1.0,
                    "device must be horizontally centered: {first:?}, {bounds:?}"
                );
                assert!(
                    (first.y() + first.height() / 2.0 - bounds.y() - bounds.height() / 2.0).abs()
                        <= 1.0,
                    "device must be vertically centered: {first:?}, {bounds:?}"
                );
                continue;
            }
            assert!(
                (first.x() - bounds.x() - 17.0).abs() <= 1.0,
                "shared CSS inner padding: {first:?}, {bounds:?}"
            );
            assert!(
                (first.y() - bounds.y() - 14.0).abs() <= 1.0,
                "shared CSS top padding: {first:?}, {bounds:?}"
            );
        }
        let settings = settings.compute_bounds(content).unwrap();
        assert!(settings.x() >= preview.x() + preview.width() - 1.0);
        eprintln!("GTK sidebar geometry assertions executed");
    }

    fn assert_artwork_geometry(artwork: &ArtworkUi, content: &gtk::Widget, loaded: bool) {
        let pictures = artwork.pictures.borrow();
        let strip = pictures
            .iter()
            .find(|(target, _)| *target == ArtworkTarget::TouchStripBackground)
            .unwrap()
            .1
            .parent()
            .unwrap()
            .compute_bounds(content)
            .unwrap();
        let key_bounds: Vec<_> = (1..=8)
            .map(|key| {
                pictures
                    .iter()
                    .find(|(target, _)| *target == ArtworkTarget::Keypad(key))
                    .unwrap()
                    .1
                    .parent()
                    .unwrap()
                    .compute_bounds(content)
                    .unwrap()
            })
            .collect();
        let chassis = pictures[0]
            .1
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .parent()
            .unwrap();
        let front = chassis.compute_bounds(content).unwrap();
        // The preview may be scaled uniformly; hardware coordinates are unchanged.
        let scale = front.width() / 426.0;
        assert!((PREVIEW_MIN_SCALE as f32..=PREVIEW_MAX_SCALE as f32).contains(&scale));
        let close = |actual: f32, expected: f32| (actual - expected * scale).abs() <= 0.5;
        assert!(
            close(front.height(), 414.0),
            "uniform preview scale: {front:?}"
        );
        assert!((front.width() / front.height() - 774.0 / 752.0).abs() < 0.02);
        for column in 0..4 {
            assert!(close(key_bounds[column].width(), 60.0));
            assert!((key_bounds[column + 4].x() - key_bounds[column].x()).abs() <= 0.5);
            assert!(close(
                key_bounds[column + 4].y() - key_bounds[column].y(),
                67.0
            ));
            if column < 3 {
                assert!(close(
                    key_bounds[column + 1].x() - key_bounds[column].x(),
                    91.0
                ));
            }
        }
        let bezel = pictures
            .iter()
            .find(|(t, _)| *t == ArtworkTarget::TouchStripBackground)
            .unwrap()
            .1
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .parent()
            .unwrap();
        assert!(
            bezel.has_css_class("hardware-bezel"),
            "one continuous bezel surrounds the artwork strip"
        );
        let bezel_bounds = bezel.compute_bounds(content).unwrap();
        assert!(close(bezel_bounds.width(), 374.0) && close(bezel_bounds.height(), 77.0));
        assert!(strip.x() > bezel_bounds.x() && strip.y() > bezel_bounds.y());
        assert!(strip.x() + strip.width() < bezel_bounds.x() + bezel_bounds.width());
        let rail = chassis.last_child().unwrap();
        assert!(rail.has_css_class("hardware-rail"));
        // The rail also holds each dial's legend; check the knobs themselves.
        let mut knobs = Vec::new();
        let mut child = rail.first_child();
        while let Some(current) = child {
            if current.has_css_class("encoder") {
                knobs.push(current.clone());
            }
            child = current.next_sibling();
        }
        assert_eq!(knobs.len(), 4);
        for (key, current) in key_bounds.iter().take(4).zip(&knobs) {
            let bounds = current.compute_bounds(content).unwrap();
            assert!(close(bounds.width(), 46.0) && close(bounds.height(), 46.0));
            assert!((bounds.x() + bounds.width() / 2.0 - key.x() - key.width() / 2.0).abs() <= 0.5);
        }
        for (target, picture) in pictures.iter() {
            let surface = picture.parent().unwrap();
            let bounds = surface.compute_bounds(content).unwrap();
            if *target == ArtworkTarget::Keypad(1) || *target == ArtworkTarget::EncoderZone(1) {
                eprintln!(
                    "GTK artwork surface {target:?}: {}x{} loaded={loaded}",
                    bounds.width(),
                    bounds.height()
                );
            }
            assert!(bounds.width() > 0.0 && bounds.height() > 0.0);
            match target {
                ArtworkTarget::Keypad(_) => assert!(
                    (bounds.width() - bounds.height()).abs() <= 1.0,
                    "key surface must be square: {bounds:?}"
                ),
                ArtworkTarget::EncoderZone(_) => {
                    assert!(
                        (bounds.height() - strip.height()).abs() <= 1.0,
                        "zone must fill strip height: {bounds:?}, strip {strip:?}"
                    );
                    assert!((bounds.width() * 4.0 - strip.width()).abs() <= 4.0);
                }
                ArtworkTarget::TouchStripBackground => {
                    assert!((bounds.width() - bounds.height() * 8.0).abs() <= 8.0);
                    let mut painted_controls = Vec::new();
                    collect_layout_buttons(&surface, &mut painted_controls);
                    assert!(
                        painted_controls.is_empty(),
                        "artwork controls belong outside painted strip"
                    );
                }
            }
            if loaded {
                let preview = picture.compute_bounds(content).unwrap();
                assert!((preview.width() - bounds.width()).abs() <= 1.0);
                assert!((preview.height() - bounds.height()).abs() <= 1.0);
            }
        }
    }

    fn collect_layout_buttons(widget: &gtk::Widget, buttons: &mut Vec<Button>) {
        if let Some(button) = widget.downcast_ref::<Button>() {
            if matches!(
                button_caption(button).as_deref(),
                Some(
                    "Image…"
                        | "Clear"
                        | "Save binding"
                        | "Remove binding"
                        | "Create profile"
                        | "Delete profile"
                        | "Test action"
                        | "Previous"
                        | "Next"
                        | "Parent"
                        | "New page"
                        | "Rename page"
                        | "Delete page"
                        | "Save changes"
                        | "New folder"
                        | "Save settings"
                        | "Test connection"
                )
            ) {
                buttons.push(button.clone());
            }
        }
        let mut child = widget.first_child();
        while let Some(widget) = child {
            collect_layout_buttons(&widget, buttons);
            child = widget.next_sibling();
        }
    }

    fn assert_reachable(widget: &impl IsA<gtk::Widget>, viewport: &gtk::ScrolledWindow) {
        // A hidden control (for example Appearance while a key is selected) has
        // no position to reach.
        if !widget.as_ref().is_visible() {
            return;
        }
        let vertical = viewport.vadjustment();
        let horizontal = viewport.hadjustment();
        horizontal.set_value(0.0);
        vertical.set_value(0.0);
        // A control inside a region that scrolls on its own (the configuration
        // form) is reached by scrolling that region first, as a person would.
        let mut parent = widget.as_ref().parent();
        while let Some(ancestor) = parent {
            if let Some(inner) = ancestor.downcast_ref::<gtk::ScrolledWindow>() {
                if inner != viewport {
                    inner.vadjustment().set_value(0.0);
                    inner.allocate(inner.width(), inner.height(), -1, None);
                    if let Some(bounds) = widget.compute_bounds(inner) {
                        let adjustment = inner.vadjustment();
                        adjustment.set_value(adjustment.value() + f64::from(bounds.y()));
                    }
                }
            }
            parent = ancestor.parent();
        }
        viewport.queue_allocate();
        viewport.allocate(viewport.width(), viewport.height(), -1, None);
        let bounds = widget
            .compute_bounds(viewport)
            .expect("control belongs to production viewport");
        horizontal.set_value(f64::from(bounds.x()));
        vertical.set_value(f64::from(bounds.y()));
        viewport.queue_allocate();
        viewport.allocate(viewport.width(), viewport.height(), -1, None);
        let bounds = widget.compute_bounds(viewport).unwrap();
        assert!(
            bounds.x() >= 0.0 && bounds.x() + bounds.width() <= viewport.width() as f32,
            "control is horizontally clipped: {bounds:?} ({} in a {}px viewport, scrollable width {})",
            widget.type_().name(),
            viewport.width(),
            horizontal.upper()
        );
        assert!(
            bounds.y() >= -1.0 && bounds.y() + bounds.height() <= viewport.height() as f32 + 1.0,
            "control cannot be scrolled into view: {bounds:?}"
        );
    }

    fn artwork_fixture(
        tag: &str,
    ) -> (
        std::path::PathBuf,
        LayerStore,
        ArtworkStore,
        std::path::PathBuf,
    ) {
        let root = std::env::temp_dir().join(format!(
            "t4-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut layers = LayerStore::open_at(root.join("layers")).unwrap();
        layers.create("Studio").unwrap();
        let artwork = ArtworkStore::open_at_for_layer(root.join("artwork"), Some("Base")).unwrap();
        let source = root.join("source.png");
        let image =
            gtk::gdk_pixbuf::Pixbuf::new(gtk::gdk_pixbuf::Colorspace::Rgb, false, 8, 2, 2).unwrap();
        image.fill(0x4488ffff);
        image.savev(&source, "png", &[]).unwrap();
        (root, layers, artwork, source)
    }

    fn assert_gif_artwork_preview() {
        let (root, _, _, _) = artwork_fixture("gif-preview");
        let path = root.join("source.gif");
        // A GIF with a 2x2 canvas and a smaller first image frame.
        std::fs::write(
            &path,
            [
                0x47, 0x49, 0x46, 0x38, 0x39, 0x61, 0x02, 0x00, 0x02, 0x00, 0x80, 0x00, 0x00, 0x00,
                0x00, 0x00, 0xff, 0xff, 0xff, 0x21, 0xf9, 0x04, 0x01, 0x00, 0x00, 0x00, 0x00, 0x2c,
                0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00, 0x02, 0x02, 0x44, 0x01, 0x00,
                0x3b,
            ],
        )
        .unwrap();
        let picture = artwork_picture();
        set_picture_path(&picture, Some(path));
        assert!(picture.is_visible());
        assert!(
            picture.paintable().is_some(),
            "saved GIF artwork must decode in the app as it does on the device"
        );
        let frame = picture.paintable().unwrap();
        assert_eq!(
            (frame.intrinsic_width(), frame.intrinsic_height()),
            (2, 2),
            "the preview must show the decoded GIF, not a loading placeholder"
        );
        set_picture_path(&picture, None);
        assert!(picture.paintable().is_none());
        assert!(!picture.is_visible());
        std::fs::remove_dir_all(root).unwrap();
    }

    fn assert_artwork_refresh_switch_and_reconnect() {
        let (root, layers, mut store, source) = artwork_fixture("gtk");
        let jpeg_source = root.join("source.jpg");
        gtk::gdk_pixbuf::Pixbuf::from_file(&source)
            .unwrap()
            .savev(&jpeg_source, "jpeg", &[])
            .unwrap();
        let source = jpeg_source;
        for target in ArtworkTarget::ALL {
            store.assign_in_layer("Base", target, &source).unwrap();
        }
        let (output, receiver) = mpsc::channel();
        let layers = Rc::new(RefCell::new(layers));
        let artwork = ArtworkUi {
            store: Rc::new(RefCell::new(Some(store))),
            layers: layers.clone(),
            pictures: Rc::new(RefCell::new(
                ArtworkTarget::ALL
                    .iter()
                    .map(|target| (*target, Picture::new()))
                    .collect(),
            )),
            output,
            last_layer: Rc::new(RefCell::new(None)),
            chooser_owners: Rc::new(RefCell::new(std::collections::BTreeMap::new())),
            selected_target: Rc::new(Cell::new(ArtworkTarget::Keypad(1))),
            text_editor: Rc::new(RefCell::new(std::rc::Weak::new())),
            info: Rc::default(),
        };
        artwork.refresh(false);
        assert_eq!(artwork.pictures.borrow().len(), 13);
        assert!(artwork
            .pictures
            .borrow()
            .iter()
            .all(|(_, picture)| picture.is_visible() && picture.file().is_some()));
        for (_, picture) in artwork.pictures.borrow().iter() {
            let paintable = picture
                .paintable()
                .expect("JPEG artwork must decode in GTK");
            assert_eq!(
                (paintable.intrinsic_width(), paintable.intrinsic_height()),
                (2, 2)
            );
        }
        assert!(
            matches!(receiver.try_recv().unwrap(), ArtworkCommand::Replace(commands) if commands.len() == 13)
        );
        let picker = gtk::DropDown::new(
            Some(gtk::StringList::new(&["Base", "Studio"])),
            gtk::Expression::NONE,
        );
        {
            let artwork = artwork.clone();
            let layers = layers.clone();
            picker.connect_selected_notify(move |picker| {
                select_layer(&layers, picker.selected() as usize);
                artwork.refresh(false);
            });
        }
        let base_owner = artwork.capture_owner();
        // Input-driven switching must release its mutable borrow before notify.
        let switched = layers.borrow_mut().apply_switch("Studio");
        assert!(switched);
        picker.set_selected(1);
        artwork.refresh(false);
        assert!(
            matches!(receiver.try_recv().unwrap(), ArtworkCommand::Replace(commands) if commands.len() == 9 && commands.iter().all(|command| matches!(command, ArtworkCommand::Clear { .. })))
        );
        assert!(
            receiver.try_recv().is_err(),
            "synchronous picker refresh must not duplicate the snapshot"
        );
        assert!(artwork
            .pictures
            .borrow()
            .iter()
            .all(|(_, picture)| !picture.is_visible() && picture.file().is_none()));
        artwork.import(&base_owner, &source).unwrap();
        assert!(
            receiver.try_recv().is_err(),
            "inactive chooser owner must not change active device state"
        );
        artwork.refresh(true); // Reconnect to an empty active layer.
        assert!(
            matches!(receiver.try_recv().unwrap(), ArtworkCommand::Replace(commands) if commands.len() == 9 && commands.iter().all(|command| matches!(command, ArtworkCommand::Clear { .. })))
        );
        assert!(artwork
            .pictures
            .borrow()
            .iter()
            .all(|(_, picture)| !picture.is_visible()));

        let owner = artwork.capture_owner();
        artwork.remove_layer(1).unwrap().unwrap();
        layers.borrow_mut().create("Studio").unwrap();
        layers.borrow_mut().select("Studio");
        let replacement_owner = artwork.capture_owner();
        artwork.selected_target.set(ArtworkTarget::Keypad(2));
        assert!(
            artwork.import(&owner, &source).is_err(),
            "a chooser opened before removal must reject a same-name replacement layer"
        );
        assert!(artwork
            .store
            .borrow()
            .as_ref()
            .unwrap()
            .assigned_path_in_layer("Studio", ArtworkTarget::Keypad(1))
            .is_none());
        artwork.import(&replacement_owner, &source).unwrap();
        assert!(
            artwork
                .store
                .borrow()
                .as_ref()
                .unwrap()
                .assigned_path_in_layer("Studio", ArtworkTarget::Keypad(1))
                .is_some(),
            "chooser must retain its opening target, not a later selection"
        );
        std::fs::create_dir(root.join("artwork/artwork.conf.tmp")).unwrap();
        assert!(artwork.remove_layer(1).is_err());
        let retained_owner = artwork.capture_owner();
        assert!(Rc::ptr_eq(
            &replacement_owner.incarnation,
            &retained_owner.incarnation
        ));
        eprintln!("GTK chooser incarnation assertions executed");
    }

    #[test]
    fn invalid_layer_storage_is_rejected_without_saving_fallback() {
        let (root, _, _, _) = artwork_fixture("invalid-layers");
        let path = root.join("layers/layers.conf");
        std::fs::write(&path, "invalid original configuration").unwrap();
        let recovered = LayerStore::open_at(root.join("layers")).unwrap();
        assert!(checked_layer_store(recovered).is_err());
        assert_eq!(
            std::fs::read_to_string(path).unwrap(),
            "invalid original configuration"
        );
    }

    #[test]
    fn successful_layer_removal_cleans_artwork_before_recreation() {
        let (_, layers, store, source) = artwork_fixture("remove-success");
        let layers = RefCell::new(layers);
        let mut artwork = Some(store);
        let key = ArtworkTarget::Keypad(1);
        assign_chooser_artwork(&layers, &mut artwork, "Base", key, &source).unwrap();
        assign_chooser_artwork(&layers, &mut artwork, "Studio", key, &source).unwrap();
        layers.borrow_mut().select("Studio");
        let snapshot = remove_layer_with_artwork(&layers, &mut artwork, 1)
            .unwrap()
            .unwrap();
        assert_eq!(snapshot.active(), "Base");
        assert!(assign_chooser_artwork(&layers, &mut artwork, "Studio", key, &source).is_err());
        layers.borrow_mut().create("Studio").unwrap();
        let store = artwork.as_ref().unwrap();
        assert!(store.assigned_path_in_layer("Studio", key).is_none());
        assert!(store.assigned_path_in_layer("Base", key).is_some());
    }

    #[test]
    fn layer_artwork_import_clear_and_removal_guards_are_isolated() {
        let (root, layers, store, source) = artwork_fixture("ownership");
        let layers = RefCell::new(layers);
        let mut artwork = Some(store);
        let key = ArtworkTarget::Keypad(1);
        assign_chooser_artwork(&layers, &mut artwork, "Base", key, &source).unwrap();
        assign_chooser_artwork(&layers, &mut artwork, "Studio", key, &source).unwrap();
        artwork
            .as_mut()
            .unwrap()
            .clear_in_layer("Studio", key)
            .unwrap();
        assert!(artwork
            .as_ref()
            .unwrap()
            .assigned_path_in_layer("Base", key)
            .is_some());
        assert!(artwork
            .as_ref()
            .unwrap()
            .assigned_path_in_layer("Studio", key)
            .is_none());
        let before = std::fs::read(root.join("artwork/artwork.conf")).unwrap();
        assert!(remove_layer_with_artwork(&layers, &mut artwork, 0)
            .unwrap()
            .is_none());
        assert!(remove_layer_with_artwork(&layers, &mut artwork, 99)
            .unwrap()
            .is_none());
        assert_eq!(
            std::fs::read(root.join("artwork/artwork.conf")).unwrap(),
            before
        );
        assert!(remove_layer_with_artwork(&layers, &mut None, 0)
            .unwrap()
            .is_none());
        assert!(remove_layer_with_artwork(&layers, &mut None, 1).is_err());
        std::fs::create_dir(root.join("artwork/artwork.conf.tmp")).unwrap();
        assert!(remove_layer_with_artwork(&layers, &mut artwork, 1).is_err());
        assert!(layers.borrow().layers().contains_key("Studio"));
        assert_eq!(
            std::fs::read(root.join("artwork/artwork.conf")).unwrap(),
            before
        );
        // A removed chooser owner is rejected before even reading the source.
        layers.borrow_mut().remove("Studio").unwrap();
        let error = assign_chooser_artwork(
            &layers,
            &mut artwork,
            "Studio",
            key,
            &root.join("missing.png"),
        )
        .unwrap_err();
        assert!(error.contains("was removed"));
        assert_eq!(
            std::fs::read(root.join("artwork/artwork.conf")).unwrap(),
            before
        );
    }

    fn assert_summaries_refresh_for_binding_and_layer_changes(ui: &BindingUi) {
        let root =
            std::env::temp_dir().join(format!("streamdeck-summary-refresh-{}", std::process::id()));
        let mut store = LayerStore::open_at(&root).unwrap();
        store.create("Studio").unwrap();
        let layers = Rc::new(RefCell::new(store));
        replace_string_list(&ui.layer_model, &layers.borrow().names());
        ui.layer_picker.set_selected(0);
        {
            let ui = ui.clone();
            let layers = layers.clone();
            ui.layer_picker
                .clone()
                .connect_selected_notify(move |picker| {
                    select_layer(&layers, picker.selected() as usize);
                    ui.refresh_summaries(&layers);
                });
        }
        {
            let layers = layers.clone();
            ui.summaries[0].connect_label_notify(move |_| {
                // GTK property notifications are synchronous: refresh must release
                // the store borrow before updating labels.
                assert!(layers.try_borrow_mut().is_ok());
            });
        }
        ui.refresh_summaries(&layers);
        assert_eq!(ui.summaries.len(), 13);
        for label in &ui.summaries {
            assert!(label.text().contains("Unassigned"));
        }
        layers
            .borrow_mut()
            .bind(
                "Base",
                Trigger::KeyPress(1),
                Action::SwitchLayer("Studio".into()),
            )
            .unwrap();
        ui.refresh_summaries(&layers);
        assert_eq!(ui.summaries[0].text(), "Press: Go to Studio");
        layers
            .borrow_mut()
            .bind(
                "Studio",
                Trigger::EncoderClockwise(4),
                Action::Command("date".into()),
            )
            .unwrap();
        // Exercise the input-driven switch and its synchronous picker callback.
        let action = matching_action(
            &layers,
            &protocol::Event::Key {
                index: 0,
                pressed: true,
            },
        )
        .unwrap();
        let Action::SwitchLayer(target) = action else {
            panic!("expected switch")
        };
        assert!(layers.borrow_mut().apply_switch(&target));
        ui.layer_picker.set_selected(layer_index(&layers, &target));
        assert!(ui.summaries[0].text().contains("Unassigned"));
        assert!(ui.summaries[12].text().contains("CW: Run date"));
        layers
            .borrow_mut()
            .bind("Studio", Trigger::TouchTap, Action::Emit("touch".into()))
            .unwrap();
        ui.refresh_summaries(&layers);
        assert!(ui.summaries[8].text().contains("Tap: Emit touch"));
        let live_label = Label::new(Some("PRESSED"));
        set_active(&live_label, true);
        assert!(ui.summaries[8].text().contains("Tap: Emit touch"));
        assert!(!ui.summaries[8].has_css_class("control-active"));
        layers
            .borrow_mut()
            .unbind("Studio", &Trigger::EncoderClockwise(4))
            .unwrap();
        ui.refresh_summaries(&layers);
        assert!(ui.summaries[12].text().contains("CW: Unassigned"));
        layers.borrow_mut().create("Empty").unwrap();
        let names = layers.borrow().names();
        replace_string_list(&ui.layer_model, &names);
        ui.layer_picker.set_selected(layer_index(&layers, "Empty"));
        assert_eq!(layers.borrow().active(), "Empty");
        assert!(ui.summaries[0].text().contains("Unassigned"));
        let index = ui.layer_picker.selected() as usize;
        assert!(remove_selected_layer(&layers, index).is_some());
        ui.layer_model.remove(index as u32);
        ui.layer_picker.set_selected(0);
        ui.refresh_summaries(&layers);
        assert_eq!(ui.summaries[0].text(), "Press: Go to Studio");
        assert!(remove_selected_layer(&layers, 0).is_none());
        // Removing a destination also removes inbound switches from Base.
        let studio = layer_index(&layers, "Studio");
        assert!(remove_selected_layer(&layers, studio as usize).is_some());
        ui.layer_model.remove(studio);
        ui.refresh_summaries(&layers);
        assert_eq!(ui.summaries[0].text(), "Press: Unassigned");
        std::fs::remove_dir_all(root).unwrap();
    }

    fn assert_select_control_validates_ranges_and_preserves_valid_events() {
        let Some(ui) = test_binding_ui() else {
            eprintln!("skipping GTK select_control test because gtk::init failed");
            return;
        };

        ui.select_control(ControlKind::Encoder, Some(4), true)
            .expect("encoder 4 should be selectable");
        assert_eq!(ui.control_kind(), ControlKind::Encoder);
        assert_eq!(ui.control_number_picker.selected(), 3);
        assert_eq!(ui.event_model.n_items(), 3);
        assert_eq!(
            dropdown_value(&ui.event_model, 1).as_deref(),
            Some("Clockwise")
        );
        ui.event_picker.set_selected(1);
        ui.select_control(ControlKind::Encoder, Some(2), false)
            .expect("switching encoders should preserve a valid encoder event");
        assert_eq!(
            dropdown_value(&ui.event_model, ui.event_picker.selected()).as_deref(),
            Some("Clockwise")
        );
        ui.select_control(ControlKind::Button, Some(8), false)
            .expect("button 8 should be selectable");
        assert_eq!(ui.control_number_picker.selected(), 7);
        assert_eq!(
            dropdown_value(&ui.event_model, ui.event_picker.selected()).as_deref(),
            Some("Press")
        );
        ui.select_control(ControlKind::Touch, Some(1), false)
            .expect("the touch strip should be selectable");
        assert!(ui.control_number_row.is_visible());
        assert_eq!(ui.event_model.n_items(), 7);
        assert!(ui
            .select_control(ControlKind::Button, Some(9), true)
            .is_err());
        assert!(ui
            .select_control(ControlKind::Encoder, Some(5), true)
            .is_err());
        assert!(ui
            .select_control(ControlKind::Touch, Some(5), true)
            .is_err());
    }

    fn assert_direct_button_click_selects_button_8_and_loads_existing_assignment() {
        let Some(fixture) = ui_refresh_tests::fixture("direct-select", |store| {
            store
                .bind(
                    "Base",
                    Trigger::KeyPress(8),
                    Action::Command("echo eight".into()),
                )
                .unwrap();
        }) else {
            eprintln!("skipping GTK direct-selection test because gtk::init failed");
            return;
        };
        let widgets = &fixture.widgets;
        let ui = &widgets.binding_ui;
        let button = widgets.key_widgets[7].clone().downcast::<Button>().unwrap();

        button.emit_clicked();

        assert!(button.has_css_class("control-selected"));
        assert!(!widgets.key_widgets[0].has_css_class("control-selected"));
        assert_eq!(widgets.preview.selected(), ControlRef::Key(8));
        let (_, trigger) = ui.selected_layer_and_trigger(&fixture.layers).unwrap();
        assert_eq!(trigger, Trigger::KeyPress(8));
        assert_eq!(ui.action_kind(), ActionKind::RunCommand);
        assert_eq!(ui.text_entry.text().as_str(), "echo eight");
    }

    fn assert_direct_selection_css_is_distinct_from_live_active_state() {
        if !init_gtk_for_test() {
            eprintln!("skipping GTK CSS state test because gtk::init failed");
            return;
        }
        let label = Label::new(Some("BUTTON 1"));
        let button = Button::new();
        let widgets = vec![button.clone().upcast::<gtk::Widget>()];

        set_active(&label, true);
        set_selected_control(&widgets, 0);

        assert!(label.has_css_class("control-active"));
        assert!(!label.has_css_class("control-selected"));
        assert!(button.has_css_class("control-selected"));
        assert!(!button.has_css_class("control-active"));
    }

    #[test]
    fn selecting_new_layer_releases_read_borrow_before_mutating() {
        let root = std::env::temp_dir().join(format!("streamdeck-select-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut store = LayerStore::open_at(&root).unwrap();
        store.create("Studio").unwrap();
        let layers = RefCell::new(store);

        let snapshot = select_layer(&layers, 1).expect("new layer should be selectable");

        assert_eq!(layers.borrow().active(), "Studio");
        assert_eq!(snapshot.active(), "Studio");
        assert!(select_layer(&layers, 2).is_none());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn binding_selected_layer_releases_read_borrow_and_switches_from_base() {
        let root = std::env::temp_dir().join(format!("streamdeck-bind-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut store = LayerStore::open_at(&root).unwrap();
        store.create("Studio").unwrap();
        let layers = RefCell::new(store);
        let trigger = parse_trigger("k:1").expect("UI key trigger should parse");
        let action = parse_action("switch:Studio").expect("UI switch action should parse");

        let snapshot = bind_selected_layer(&layers, 0, trigger, action)
            .expect("selected Base layer should accept the binding");

        assert_eq!(snapshot.active(), "Base");
        let action = layers.borrow().matching_action(&protocol::Event::Key {
            index: 0,
            pressed: true,
        });
        assert_eq!(action, Some(Action::SwitchLayer("Studio".into())));
        let Some(Action::SwitchLayer(target)) = action else {
            panic!("pressed Base key should switch to Studio");
        };
        assert!(layers.borrow_mut().apply_switch(&target));
        assert_eq!(layers.borrow().active(), "Studio");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn matching_switch_action_releases_read_borrow_before_mutating() {
        let root =
            std::env::temp_dir().join(format!("streamdeck-event-switch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut store = LayerStore::open_at(&root).unwrap();
        store.create("Studio").unwrap();
        store
            .bind(
                "Base",
                Trigger::KeyPress(1),
                Action::SwitchLayer("Studio".into()),
            )
            .unwrap();
        let layers = RefCell::new(store);

        let action = matching_action(
            &layers,
            &protocol::Event::Key {
                index: 0,
                pressed: true,
            },
        );
        let Some(Action::SwitchLayer(target)) = action else {
            panic!("pressed Base key should return a switch action");
        };
        assert!(layers.borrow_mut().apply_switch(&target));
        assert_eq!(layers.borrow().active(), "Studio");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn switch_layer_index_releases_borrow_before_synchronous_selection_callback() {
        let root =
            std::env::temp_dir().join(format!("streamdeck-selector-notify-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut store = LayerStore::open_at(&root).unwrap();
        store.create("Studio").unwrap();
        store
            .bind(
                "Base",
                Trigger::KeyPress(1),
                Action::SwitchLayer("Studio".into()),
            )
            .unwrap();
        let layers = RefCell::new(store);

        let Some(Action::SwitchLayer(target)) = matching_action(
            &layers,
            &protocol::Event::Key {
                index: 0,
                pressed: true,
            },
        ) else {
            panic!("pressed Base key should switch to Studio");
        };
        assert!(layers.borrow_mut().apply_switch(&target));

        // GTK's set_selected emits selected-notify synchronously. Model that callback
        // by selecting through the same helper only after its borrow has ended.
        let selected_index = layer_index(&layers, &target);
        assert_eq!(selected_index, 1);
        let snapshot = select_layer(&layers, selected_index as usize)
            .expect("synchronous selected-notify callback should select Studio");
        assert_eq!(layers.borrow().active(), "Studio");
        assert_eq!(snapshot.active(), "Studio");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn removing_selected_studio_releases_read_borrow_and_returns_to_base() {
        let root = std::env::temp_dir().join(format!("streamdeck-remove-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut store = LayerStore::open_at(&root).unwrap();
        store.create("Studio").unwrap();
        assert!(store.select("Studio"));
        let layers = RefCell::new(store);

        let snapshot =
            remove_selected_layer(&layers, 1).expect("selected Studio layer should be removed");

        assert_eq!(layers.borrow().active(), "Base");
        assert_eq!(snapshot.active(), "Base");
        assert_eq!(layers.borrow().names(), vec!["Base"]);
        assert!(layers.borrow_mut().select("Base"));
        assert!(remove_selected_layer(&layers, 0).is_none());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn transitional_trigger_parser_accepts_directional_events() {
        assert_eq!(parse_trigger("r:1:+"), Ok(Trigger::EncoderClockwise(1)));
        assert_eq!(
            parse_trigger("r:2:-"),
            Ok(Trigger::EncoderCounterClockwise(2))
        );
        assert_eq!(
            parse_trigger("swipe:left"),
            Ok(Trigger::TouchSwipe(SwipeDirection::Left))
        );
        assert_eq!(
            parse_trigger("swipe:right"),
            Ok(Trigger::TouchSwipe(SwipeDirection::Right))
        );
        assert_eq!(parse_trigger("swipe:diagonal"), Err(()));
    }

    #[test]
    fn empty_layer_plan_clears_every_key_and_the_full_strip() {
        let root = std::env::temp_dir().join(format!("t4-empty-{}", std::process::id()));
        let store = ArtworkStore::open_at_for_layer(root, Some("Base")).unwrap();
        let commands = desired_artwork_commands(&store, "Empty");
        assert_eq!(commands.len(), 9);
        for (index, command) in commands.iter().take(8).enumerate() {
            assert!(
                matches!(command, ArtworkCommand::Clear { target: ArtworkTarget::Keypad(key) } if *key == (index + 1) as u8)
            );
        }
        assert!(matches!(
            commands[8],
            ArtworkCommand::Clear {
                target: ArtworkTarget::TouchStripBackground
            }
        ));
    }

    #[test]
    fn an_empty_plan_clears_only_the_displays_each_model_has() {
        use sdeck_plus::device_model::{DeviceModel, CLASSIC, PLUS_XL, XL};
        let neo = DeviceModel::by_id("neo").unwrap();
        // The + XL clears its strip and the Neo its window; a Classic or XL has neither.
        for (model, display) in [
            (&PLUS_XL, true),
            (&CLASSIC, false),
            (&XL, false),
            (neo, true),
        ] {
            let root =
                std::env::temp_dir().join(format!("t7-empty-{}-{}", model.id, std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            let store = ArtworkStore::open_at_for_layer_model(&root, Some("Base"), model).unwrap();
            let commands = desired_artwork_commands(&store, "Empty");
            let targets: Vec<ArtworkTarget> = commands
                .iter()
                .map(|command| match command {
                    ArtworkCommand::Clear { target } => *target,
                    other => panic!("{}: unexpected {other:?}", model.id),
                })
                .collect();
            let expected: Vec<ArtworkTarget> = model
                .key_numbers()
                .map(ArtworkTarget::Keypad)
                .chain(display.then_some(ArtworkTarget::TouchStripBackground))
                .collect();
            assert_eq!(targets, expected, "{}", model.id);
            let _ = std::fs::remove_dir_all(&root);
        }
    }

    #[test]
    fn touch_strip_composition_uploads_background_before_saved_zones() {
        let root = std::env::temp_dir().join(format!("touch-artwork-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let source = root.join("source.png");
        let image =
            gtk::gdk_pixbuf::Pixbuf::new(gtk::gdk_pixbuf::Colorspace::Rgb, false, 8, 2, 2).unwrap();
        image.savev(&source, "png", &[]).unwrap();
        let mut store = ArtworkStore::open_at_for_layer(root.join("store"), Some("Base")).unwrap();
        store
            .assign_in_layer("Base", ArtworkTarget::TouchStripBackground, &source)
            .unwrap();
        store
            .assign_in_layer("Base", ArtworkTarget::EncoderZone(2), &source)
            .unwrap();

        let commands = touch_strip_commands(&store, "Base", &|_| None);
        assert!(matches!(
            commands.first(),
            Some(ArtworkCommand::Assign {
                target: ArtworkTarget::TouchStripBackground,
                ..
            })
        ));
        assert!(matches!(
            commands.get(1),
            Some(ArtworkCommand::Assign {
                target: ArtworkTarget::EncoderZone(2),
                ..
            })
        ));
        assert_eq!(commands.len(), 2);

        store
            .clear_in_layer("Base", ArtworkTarget::EncoderZone(2))
            .unwrap();
        let background_only = touch_strip_commands(&store, "Base", &|_| None);
        assert_eq!(background_only.len(), 1);
        assert!(matches!(
            background_only[0],
            ArtworkCommand::Assign {
                target: ArtworkTarget::TouchStripBackground,
                ..
            }
        ));
        store
            .assign_in_layer("Base", ArtworkTarget::EncoderZone(2), &source)
            .unwrap();
        store
            .clear_in_layer("Base", ArtworkTarget::TouchStripBackground)
            .unwrap();
        let commands = touch_strip_commands(&store, "Base", &|_| None);
        assert!(matches!(
            commands.first(),
            Some(ArtworkCommand::Clear {
                target: ArtworkTarget::TouchStripBackground
            })
        ));
        assert!(matches!(
            commands.get(1),
            Some(ArtworkCommand::Assign {
                target: ArtworkTarget::EncoderZone(2),
                ..
            })
        ));
        // A section without artwork shows a plugin's default image; one with
        // artwork keeps it.
        let plugin = root.join("plugin.png");
        let commands = touch_strip_commands(&store, "Base", &|_| Some(plugin.clone()));
        let zones: Vec<_> = commands
            .iter()
            .filter_map(|command| match command {
                ArtworkCommand::Assign {
                    target: ArtworkTarget::EncoderZone(zone),
                    path,
                } => Some((*zone, *path == plugin)),
                _ => None,
            })
            .collect();
        assert_eq!(zones, [(1, true), (2, false), (3, true), (4, true)]);
        std::fs::remove_dir_all(root).unwrap();
    }
}
