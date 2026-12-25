use sdeck_plus::{
    binding_editor::{
        action_from_fields, control_has_event, control_summary, events_for_control,
        existing_action, format_application_args, trigger_from_selection_for, ActionKind,
        ControlKind, EventKind,
    },
    binding_icons::BindingIcon,
    layers::{Action, LayerStore, SectionSpan, Trigger},
    local_artwork::{ArtworkStore, ArtworkTarget},
    organization::PageNames,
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
use ui::overlay::Tone;

mod action_catalog;
mod action_form;
mod app_icon;
mod autosave;
mod autostart;
mod button_swap;
mod button_text_editor;
mod close_guard;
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

enum LayerCommand {
    Persist(LayerStore, Option<sdeck_plus::organization::Organization>),
    /// Save like `Persist`, then answer on `done`: a plugin removal deletes the plugin's files
    /// only once this save succeeded. Answered with `MonitorEvent::BindingSaveResult` too, so
    /// a failed save puts the bindings back.
    PersistReported {
        store: LayerStore,
        organization: Option<sdeck_plus::organization::Organization>,
        done: mpsc::Sender<Result<(), String>>,
    },
    SaveBinding(LayerStore, Option<sdeck_plus::organization::Organization>),
    /// The write that closes an episode of failed writes, answered with
    /// `MonitorEvent::Reconciled`: what `controls` hold on disk goes back when it fails.
    Reconcile {
        store: LayerStore,
        organization: Option<sdeck_plus::organization::Organization>,
        controls: Vec<(String, ControlKind, u8)>,
    },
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
    /// The application is quitting and the file may not come out as the window shows it: write
    /// `store` after everything queued before, with the keys of `swap` traded when that swap
    /// was written but not heard of yet.
    CloseWrite {
        store: LayerStore,
        organization: Option<sdeck_plus::organization::Organization>,
        swap: Option<(String, u8, u8)>,
    },
    Shutdown,
}

/// The title and the detail of the start-up state when a model's stores could not be opened.
/// Nothing is saved over what is on disk, so the detail names the file to look at: a damaged
/// or newer `touchscreen.json` is not a `layers.conf` problem.
fn open_failure_state(error: &feature_runtime::OpenError) -> (&'static str, String) {
    use feature_runtime::OpenError;
    let (OpenError::Layers(cause) | OpenError::Touchscreens(cause)) = error;
    // Only a root another writer holds times out: nothing is damaged, so nothing to repair.
    if cause.kind() == std::io::ErrorKind::TimedOut {
        return (
            "Configuration unavailable. Writes are disabled.",
            format!("Another process is saving the configuration, so it could not be opened: {cause}. Nothing needs repair: wait for it to finish or close the other copy of sdeck-plus, then restart. No fallback will be saved."),
        );
    }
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
/// so the start-up state can tell which file to name.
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

/// What belongs to the window rather than to a model: the title, the
/// connection status, the update indicator and the menus.
struct Header {
    root: GtkBox,
    status: Label,
    /// "Virtual Deck on · N viewers" while the Virtual Deck is on.
    virtual_badge: Label,
    connection_detail: Label,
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
    let spacer = GtkBox::new(Orientation::Horizontal, 0);
    spacer.set_hexpand(true);
    title_row.append(&spacer);
    // What the badge says in words, with the USB ids or the reason, opens from it.
    let connection_detail = Label::new(None);
    connection_detail.add_css_class("muted");
    connection_detail.add_css_class("connection-detail");
    let status = Label::new(None);
    status.add_css_class("status");
    title_row.append(&connection_button(&status, &connection_detail));
    // Shown by the virtual deck while it is on, in the badge style, violet.
    let virtual_badge = Label::new(None);
    virtual_badge.add_css_class("status");
    virtual_badge.add_css_class("status-virtual");
    virtual_badge.set_valign(gtk::Align::Center);
    virtual_badge.set_visible(false);
    title_row.append(&virtual_badge);
    let help_body = GtkBox::new(Orientation::Vertical, 16);
    let mut steps = Vec::new();
    for (icon, title, explanation) in [
        ("input-gaming-symbolic", "1. Select a control", HELP_SELECT),
        (
            "preferences-system-symbolic",
            "2. Choose what it does",
            HELP_CONFIGURE,
        ),
        (
            "media-playback-start-symbolic",
            "3. How it looks and when it runs",
            HELP_FINISH,
        ),
        ("view-list-symbolic", "Profiles and pages", HELP_PROFILES),
        ("view-grid-symbolic", "Touch strip pages", HELP_TOUCH_PAGES),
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
        touch_pages: steps[4].0.clone(),
        device: Rc::default(),
    };
    let configuration_menu = configuration_menu::ConfigurationMenu::new(window, &help_body);
    configuration_menu.follow_device(setup_help.device.clone());
    let update_panel = update_check::Panel::new();
    configuration_menu.add_updates(&update_panel.body);
    update_panel.indicator.set_valign(gtk::Align::Center);
    title_row.append(&update_panel.indicator);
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
        configuration_menu,
        setup_help,
        update_panel: RefCell::new(Some(update_panel)),
        #[cfg(test)]
        help_menu,
    }
}

/// The header's connection badge. Activating it opens what the state means: the advice or what
/// is live (with several decks, how many of each), then the USB ids or the technical reason.
fn connection_button(status: &Label, detail: &Label) -> Button {
    let button = Button::new();
    button.add_css_class("connection-button");
    button.set_has_frame(false);
    button.set_valign(gtk::Align::Center);
    button.set_child(Some(status));
    let popover = ui::overlay::Popover::new(&button, ui::overlay::Width::Medium, "Connection");
    popover.widget.add_css_class("connection-popover");
    detail.set_xalign(0.0);
    detail.set_wrap(true);
    detail.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    detail.set_max_width_chars(36);
    popover.frame.body.append(detail);
    let hint = ui::helper("");
    // The USB ids and the reason can be copied; opening shows no text caret.
    hint.set_selectable(true);
    hint.set_focusable(false);
    detail
        .bind_property("tooltip-text", &hint, "label")
        .sync_create()
        .build();
    popover.frame.body.append(&hint);
    let weak = button.downgrade();
    status.connect_label_notify(move |status| {
        if let Some(button) = weak.upgrade() {
            button.update_property(&[gtk::accessible::Property::Label(&format!(
                "Connection: {}. Show details",
                status.text()
            ))]);
        }
    });
    button.connect_clicked(move |_| popover.open());
    button
}

/// Setup help, step 1, for a model with dials and a touch strip.
const HELP_SELECT: &str = "Click a key, dial or touch section on the deck. The line above the touch strip selects the whole strip. Dials have separate press and rotation events.";
/// Setup help, step 2, for a model with dials and a touch strip.
const HELP_CONFIGURE: &str = "What it does, in the panel at the right, lists every action: search or pick one, or drag it onto a key or dial. For a key choose Press or Hold 2 seconds under the preview, for a dial Press, Turn right or Turn left. It saves as soon as it is complete; otherwise the panel says what is missing and saves once you fill that in. For touch events, choose the event under the preview.";
/// Setup help, step 3.
const HELP_FINISH: &str = "How it looks sets the button text, a picture or live information. When it runs sets a page to return to afterwards and shows the profile's Automatic switching. Changes are saved as you make them: Undo takes them back, Remove clears the control and Test action runs the saved action now.";
/// Setup help: the sidebar.
const HELP_PROFILES: &str = "Profiles and pages, at the left, shows them all. New\u{2026} adds a profile, folder or page, and the Options button of a row renames or deletes a page or folder, or deletes a profile and sets its Automatic switching. Plugins (with Add plugin and Update plugins), OBS Studio and the Current device are at the bottom.";
/// Setup help, for a model with a touch strip.
const HELP_TOUCH_PAGES: &str = "Touchscreen pages belong to the profile. Select the touch strip and open How it looks to add or choose a Touch page. Swiping left or right changes page unless you bind Swipe left or Swipe right to something else.";

/// The steps of the setup help that name the shown model's controls.
#[derive(Clone)]
struct SetupHelp {
    select: Label,
    configure: Label,
    /// The touch strip pages step, shown only for a model with a touch strip.
    touch_pages: GtkBox,
    /// The shown model's name, which the Menu's import review names.
    device: Rc<Cell<&'static str>>,
}

impl SetupHelp {
    /// Describe only the controls `model` has; the Stream Deck + text is unchanged.
    fn follow(&self, model: &sdeck_plus::device_model::DeviceModel) {
        self.select.set_text(&help_select(model));
        self.configure.set_text(&help_configure(model));
        self.touch_pages.set_visible(model.has_touch());
        self.device.set(model.name);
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
    let mut text = format!("Click {} on the deck.", word_list(&parts, "or"));
    if model.dials > 0 {
        text.push_str(" Dials have separate press and rotation events.");
    }
    text
}

fn help_configure(model: &sdeck_plus::device_model::DeviceModel) -> String {
    if model.dials > 0 {
        return HELP_CONFIGURE.to_owned();
    }
    let mut text = "What it does, in the panel at the right, lists every action: search or pick one, or drag it onto a key. For a key choose Press or Hold 2 seconds under the preview. It saves as soon as it is complete; otherwise the panel says what is missing and saves once you fill that in.".to_owned();
    if model.has_touch() {
        text.push_str(" For touch events, choose the event under the preview.");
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

/// One running total per dial of the widest supported model.
fn dial_totals() -> RefCell<Vec<i64>> {
    let dials = sdeck_plus::device_model::DeviceModel::supported()
        .map(|model| usize::from(model.dials))
        .max()
        .unwrap_or_default();
    RefCell::new(vec![0; dials])
}

/// Remove the keypad background of keypad page `layer` (the Stream Deck
/// Classic's) as one step of the history: the toast offers Undo, which puts the
/// same picture back unless the page got another background since.
fn remove_keypad_background(
    artwork: &ArtworkUi,
    ui: &BindingUi,
    runtime: &feature_runtime::FeatureRuntime,
    layer: &str,
) {
    // An import or a key swap is writing the pictures.
    if let Some(refusal) = runtime.binding_save_refusal() {
        ui.error(refusal.message());
        return;
    }
    let target = ArtworkTarget::TouchStripBackground;
    let owner = artwork
        .layers
        .borrow()
        .artwork_owner(layer, target)
        .to_owned();
    let has_background = match artwork.store.borrow().as_ref() {
        Some(store) => store.assigned_path_in_layer(&owner, target).is_some(),
        None => {
            ui.error("Artwork storage is unavailable; repair it and restart.");
            return;
        }
    };
    if !has_background {
        ui.report("This page has no background.", false);
        return;
    }
    let removed = ui
        .autosave
        .edit_artwork(&owner, target, "Background removed.", true, |store| {
            store.clear_in_layer(&owner, target)
        });
    match removed {
        Ok(_) => ui.status.set_text(""),
        Err(error) => ui.error(&format!("Could not remove the background: {error}")),
    }
}

/// What a model's events are applied to: its editor, the preview that mirrors
/// the device, and the window's connection labels.
struct EventSurface {
    status: Label,
    connection_detail: Label,
    toast: ui::Toast,
    feature_runtime: feature_runtime::FeatureRuntime,
    preview: Rc<preview::PreviewView>,
    touch_status: Label,
    artwork: ArtworkUi,
    ticks: RefCell<Vec<i64>>,
}

impl EventSurface {
    fn new(header: (&Label, &Label), toast: &ui::Toast, body: &Body, artwork: &ArtworkUi) -> Self {
        Self {
            status: header.0.clone(),
            connection_detail: header.1.clone(),
            toast: toast.clone(),
            feature_runtime: body.feature_runtime.clone(),
            preview: body.preview.clone(),
            touch_status: body.touch_status.clone(),
            artwork: artwork.clone(),
            ticks: dial_totals(),
        }
    }

    /// A failure of a picture or a worker: on the session's status line until dismissed, and
    /// in the toast too when another session is on screen.
    fn alert(&self, message: &str) {
        self.feature_runtime.report(message, true);
        if self
            .feature_runtime
            .sidebar_root()
            .is_some_and(|root| !root.is_mapped())
        {
            self.toast.show(message, true);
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
            feature_runtime,
            preview,
            touch_status,
            artwork,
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
                    let name = appearance_label(&artwork.layers.borrow(), target);
                    self.alert(&format!(
                        "Artwork update failed for {name} (local assignment retained): {error}",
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
                // A failed write is taken back and named by control before it is shown; a
                // success never replaces the "Saved" that offers Undo.
                feature_runtime.binding_save_answered(result);
            }
            MonitorEvent::Reconciled {
                result,
                on_disk,
                unwritten,
            } => {
                feature_runtime.closing_save_answered(result, on_disk, unwritten);
            }
            MonitorEvent::LayerSaveFailed(error) => {
                // In the toast, where the outcome of the write that closes it shows too.
                feature_runtime.report(&error, true);
                toast.show(&error, true);
                feature_runtime.layer_save_failed(&error);
            }
            MonitorEvent::ProfileSaveResult(result) => {
                let (message, failed) = match &result {
                    Ok(()) => ("Profile saved successfully.".to_owned(), false),
                    Err(error) => (format!("Could not save profile: {error}"), true),
                };
                feature_runtime.report_profile_save(&message, failed);
                // A success never replaces the "Saved" that offers Undo.
                toast.show_background(&message, failed);
                // Closed like any write outside an edit: written again, or named as at risk.
                if let Err(error) = result {
                    feature_runtime.layer_save_failed(&error);
                }
            }
            MonitorEvent::LayerError(error) => self.alert(&error),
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
        feature_runtime: widgets.feature_runtime.clone(),
        preview: widgets.preview.clone(),
        touch_status: widgets.touch_status.clone(),
        artwork,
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

/// What [`BindingUi::batch`] holds back.
#[derive(Default)]
struct Batch {
    depth: Cell<u32>,
    pending: Cell<Option<EditorChange>>,
}

/// Reports what was held back when the outermost editor operation ends.
struct Batching {
    batch: Rc<Batch>,
    watchers: Rc<RefCell<Vec<EditorWatcher>>>,
}

impl Drop for Batching {
    fn drop(&mut self) {
        let depth = self.batch.depth.get().saturating_sub(1);
        self.batch.depth.set(depth);
        if depth == 0 {
            if let Some(change) = self.batch.pending.take() {
                report(&self.watchers, change);
            }
        }
    }
}

/// Tells every watcher of the editor about `change`, dropping those that are gone.
fn report(watchers: &RefCell<Vec<EditorWatcher>>, change: EditorChange) {
    let listening = watchers.borrow().clone();
    let gone: Vec<EditorWatcher> = listening
        .into_iter()
        .filter(|watcher| !watcher(change))
        .collect();
    if !gone.is_empty() {
        watchers
            .borrow_mut()
            .retain(|watcher| !gone.iter().any(|old| Rc::ptr_eq(watcher, old)));
    }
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
    /// The chosen event and action in words ("Press · Shortcut"), for step summaries.
    selection_summary: Label,
    /// Fingerprint of the editor as last loaded or saved; `None` until the first load.
    baseline: std::rc::Rc<RefCell<Option<String>>>,
    /// Saves what is edited as it is edited, and takes it back.
    autosave: autosave::Autosave,
    /// What shows the editor's state (the step panel).
    watchers: Rc<RefCell<Vec<EditorWatcher>>>,
    batch: Rc<Batch>,
    /// The picker entries chosen lately, newest first.
    recent: Rc<RefCell<Vec<String>>>,
    /// Where results and errors show: the editor has no inline message line.
    toast: ui::Toast,
}

/// What an [`EditorWatcher`] is told.
/// In the order of what matters when an operation reports several.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum EditorChange {
    /// The editor shows something else, or the stores changed.
    Shown,
    /// The user chose a control.
    Chosen,
    /// The user gave the control an action outside the panel (a quick start): its form is what
    /// is to be seen.
    Asked,
}

/// Told of an [`EditorChange`] until it returns `false`.
type EditorWatcher = Rc<dyn Fn(EditorChange) -> bool>;

/// How many chosen picker entries are remembered.
const RECENT_KEPT: usize = 8;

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
            selection_summary: Label::new(None),
            baseline: std::rc::Rc::new(RefCell::new(None)),
            autosave: autosave::Autosave::new(),
            watchers: Rc::default(),
            batch: Rc::default(),
            recent: Rc::default(),
            toast,
        };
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

    /// Calls `watcher` after each change of what the editor shows, until it returns `false`.
    fn watch(&self, watcher: impl Fn(EditorChange) -> bool + 'static) {
        self.watchers.borrow_mut().push(Rc::new(watcher));
    }

    fn tell(&self, change: EditorChange) {
        if !self.defer(change) {
            report(&self.watchers, change);
        }
    }

    /// Gather what the watchers are to hear until the returned value is dropped. One editor
    /// operation loads the selection several times over (its selectors feed each other), and a
    /// watcher that repaints the panel must do so once, not each time. Operations nest: the
    /// outermost reports.
    #[must_use = "the changes are reported when this is dropped"]
    fn batch(&self) -> Batching {
        self.batch.depth.set(self.batch.depth.get() + 1);
        Batching {
            batch: self.batch.clone(),
            watchers: self.watchers.clone(),
        }
    }

    /// Whether an editor operation is running; its end then reports `change`.
    fn defer(&self, change: EditorChange) -> bool {
        if self.batch.depth.get() == 0 {
            return false;
        }
        // That the user chose the control is not lost under what is only shown again.
        self.batch
            .pending
            .set(self.batch.pending.get().max(Some(change)));
        true
    }

    /// The user chose a control, on the deck or by giving it something.
    fn control_chosen(&self) {
        self.tell(EditorChange::Chosen);
    }

    /// The control was given an action outside the panel.
    fn action_asked(&self) {
        self.tell(EditorChange::Asked);
    }

    /// Remember the picker entry `id` as the latest chosen.
    fn used(&self, id: &str) {
        let mut recent = self.recent.borrow_mut();
        recent.retain(|used| used != id);
        recent.insert(0, id.to_owned());
        recent.truncate(RECENT_KEPT);
    }

    /// The picker entries chosen lately, newest first.
    fn recent(&self) -> Vec<String> {
        self.recent.borrow().clone()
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
        self.tell(EditorChange::Shown);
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
    let factory = picker_entries(gtk::pango::EllipsizeMode::End, 18, str::to_owned);
    picker.set_factory(Some(&factory));
    picker.set_list_factory(Some(&factory));
}

/// A destination picker: its model holds layer keys, its entries show what `pages` calls them.
/// Set again when the names change. The page's own name ends the text, so a line that is too
/// long loses its middle; the list has room for longer ones than the closed button.
fn bound_page_picker(picker: &gtk::DropDown, pages: &PageNames) {
    let pages = Rc::new(pages.clone());
    let entries = |widest| {
        let pages = pages.clone();
        picker_entries(gtk::pango::EllipsizeMode::Middle, widest, move |key| {
            pages.label(key).to_owned()
        })
    };
    picker.set_factory(Some(&entries(18)));
    picker.set_list_factory(Some(&entries(40)));
}

/// One line per string of a picker's model, as `shown` words it, at most `widest` characters.
fn picker_entries(
    ellipsize: gtk::pango::EllipsizeMode,
    widest: i32,
    shown: impl Fn(&str) -> String + 'static,
) -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(move |_, object| {
        let item = object.downcast_ref::<gtk::ListItem>().unwrap();
        let label = Label::new(None);
        label.set_xalign(0.0);
        label.set_ellipsize(ellipsize);
        label.set_width_chars(14);
        label.set_max_width_chars(widest);
        item.set_child(Some(&label));
    });
    factory.connect_bind(move |_, object| {
        let item = object.downcast_ref::<gtk::ListItem>().unwrap();
        let value = item
            .item()
            .unwrap()
            .downcast::<gtk::StringObject>()
            .unwrap();
        let label = item.child().unwrap().downcast::<Label>().unwrap();
        let text = shown(&value.string());
        label.set_text(&text);
        label.set_tooltip_text(Some(&text));
    });
    factory
}

/// A shortcut modifier as a named toggle; it joins a linked row in the editor.
fn modifier_toggle(name: &str) -> gtk::ToggleButton {
    let toggle = gtk::ToggleButton::with_label(name);
    toggle.set_tooltip_text(Some(&format!("Hold {name} with the key")));
    toggle
}

/// Small section heading inside a form.
fn form_heading(text: &str) -> Label {
    let heading = Label::new(Some(text));
    heading.set_xalign(0.0);
    heading.add_css_class("form-heading");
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

/// [`replace_string_list`] for a list that changes with every control picked. A drop-down that
/// is never opened keeps every row its list drops, so each change would cost more than the last;
/// detached while its list is rewritten, it starts clean. The selection ends on the first value,
/// as when the rows are replaced one by one.
fn replace_choices(picker: &gtk::DropDown, model: &gtk::StringList, values: &[String]) {
    picker.set_model(None::<&gtk::StringList>);
    replace_string_list(model, values);
    picker.set_model(Some(model));
}

/// Gives `picker`, whose list nobody else reads, the list `labels`: a new one when it differs,
/// since a drop-down that is never opened keeps each row its list drops (see
/// [`replace_string_list`]).
fn set_choices(picker: &gtk::DropDown, labels: &[&str]) {
    let held = picker
        .model()
        .and_downcast::<gtk::StringList>()
        .is_some_and(|model| {
            model.n_items() as usize == labels.len()
                && (0..)
                    .zip(labels)
                    .all(|(index, label)| model.string(index).is_some_and(|held| held == *label))
        });
    if !held {
        picker.set_model(Some(&gtk::StringList::new(labels)));
    }
}

/// Rewrites `model` to hold `values`. A list that holds them already is left alone (every
/// caller sets the selection itself): a drop-down that is never opened keeps each row its list
/// drops, so writing the same rows again and again would cost more every time.
fn replace_string_list(model: &gtk::StringList, values: &[String]) {
    let held = model.n_items() as usize == values.len()
        && (0..).zip(values).all(|(index, value)| {
            model
                .string(index)
                .is_some_and(|held| held == value.as_str())
        });
    if held {
        return;
    }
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

/// The one name of a control, on the deck and in the step panel: "Key 1", "Touch section 2".
/// Number 0 of a touch control, or none, is the whole strip.
fn control_name(control: ControlKind, number: Option<u8>) -> String {
    match control {
        ControlKind::Button => format!("Key {}", number.unwrap_or(1)),
        ControlKind::Encoder => format!("Dial {}", number.unwrap_or(1)),
        ControlKind::Touch => match number {
            Some(zone @ 1..) => format!("Touch section {zone}"),
            _ => "Touch strip".into(),
        },
        ControlKind::TouchButton => format!("Touch button {}", number.unwrap_or(1)),
        ControlKind::Window => "Info window".into(),
        ControlKind::Background => "Background".into(),
    }
}

fn control_heading(control: ControlKind, number: Option<u8>) -> String {
    format!("Configuring: {}", control_name(control, number))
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
    /// What the page was called when the chooser opened, to say which one is gone.
    shown: String,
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
    /// Told when the pictures are repainted: the tree's miniatures follow the artwork.
    repainted: Option<Rc<dyn Fn()>>,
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
        let (name, shown) = {
            let layers = self.layers.borrow();
            let name = layers.artwork_owner(layers.active(), self.selected_target.get());
            (name.to_owned(), layers.page_names().label(name).to_owned())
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
            shown,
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

    /// Tells whoever shows the artwork beside the preview that it may have changed.
    fn repainted(&self) {
        let told = self.info.borrow().repainted.clone();
        if let Some(told) = told {
            told();
        }
    }

    /// Repaint the preview; `send` also pushes the pictures to the device.
    fn refresh_with(&self, force: bool, send: bool) {
        self.repainted();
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
                sdeck_plus::binding_editor::action_caption(
                    &action,
                    &self.layers.borrow().page_names(),
                )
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

    /// The autosave that records picture changes, once the editor is built.
    fn autosave(&self) -> Option<autosave::Autosave> {
        self.text_editor
            .borrow()
            .upgrade()
            .map(|editor| editor.autosave().clone())
    }

    /// Show the selected key's text and picture again: the stores changed.
    fn reload_editor(&self) {
        if let Some(editor) = self.text_editor.borrow().upgrade() {
            editor.load_context(true);
        }
    }

    fn import(&self, owner: &ChooserOwner, path: &std::path::Path) -> Result<(), String> {
        let current = self
            .chooser_owners
            .borrow()
            .get(&owner.name)
            .is_some_and(|incarnation| Rc::ptr_eq(incarnation, &owner.incarnation));
        if !current {
            return Err(format!("The chooser's layer '{}' was removed or replaced. Close it and choose an image for an existing layer.", owner.shown));
        }
        if !self.layers.borrow().has_configuration_owner(&owner.name) {
            return Err(removed_layer(&owner.shown));
        }
        let shown = match self.autosave() {
            Some(autosave) => {
                autosave.edit_artwork(&owner.name, owner.target, "Saved", false, |store| {
                    store
                        .assign_in_layer(&owner.name, owner.target, path)
                        .map(drop)
                })?
            }
            None => {
                assign_chooser_artwork(
                    &self.layers,
                    &mut self.store.borrow_mut(),
                    &owner.name,
                    owner.target,
                    path,
                )?;
                false
            }
        };
        let active = {
            let layers = self.layers.borrow();
            layers.artwork_owner(layers.active(), owner.target) == owner.name
        };
        // Choosing the same picture again still sends it.
        if active && !shown {
            self.refresh(true);
        } else {
            self.repainted();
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

/// Why an image chosen for a page that is gone is not assigned.
fn removed_layer(owner: &str) -> String {
    format!("The chooser's layer '{owner}' was removed. Close it and choose an image for an existing layer.")
}

fn assign_chooser_artwork(
    layers: &RefCell<LayerStore>,
    store: &mut Option<ArtworkStore>,
    owner: &str,
    target: ArtworkTarget,
    path: &std::path::Path,
) -> Result<(), String> {
    if !layers.borrow().has_configuration_owner(owner) {
        return Err(removed_layer(owner));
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
    target_picker: gtk::DropDown,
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
            let ui = self.ui.clone();
            action_catalog::connect_drops(
                &widgets,
                &self.ui,
                &self.layers,
                &self.heading,
                Rc::new(move |action| ui.used(&studio::picker_entry_id(action))),
            );
            if model.dials > 0 {
                let target = dial_presets::PresetTarget {
                    ui: self.ui.clone(),
                    layers: self.layers.clone(),
                    heading: self.heading.clone(),
                    runtime: self.runtime.clone(),
                    artwork: self.artwork.clone(),
                };
                let ui = self.ui.clone();
                dial_presets::connect_drops(
                    &widgets,
                    target,
                    Rc::new(move |preset| ui.used(&studio::preset_entry_id(preset))),
                );
            }
        }
    }

    /// The strip picture picker lists the strip and the sections of the model.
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

fn touch_target_label(
    model: &sdeck_plus::device_model::DeviceModel,
    target: ArtworkTarget,
) -> String {
    match target {
        ArtworkTarget::Keypad(key) => format!("Key {key}"),
        ArtworkTarget::TouchStripBackground if model.has_info_window() => "Info window".into(),
        ArtworkTarget::TouchStripBackground if model.has_keypad_background() => "Background".into(),
        ArtworkTarget::TouchStripBackground => "Touch strip background".into(),
        ArtworkTarget::EncoderZone(zone) => control_name(ControlKind::Touch, Some(zone)),
    }
}

/// The strip picture picker's targets on the shown touch page: the strip and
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

/// A target's name in the strip picture picker: a merged section names the
/// sections it covers ("Touch sections 2–3").
fn appearance_label(layers: &LayerStore, target: ArtworkTarget) -> String {
    match target {
        ArtworkTarget::EncoderZone(zone) => match layers.merged_section(layers.active(), zone) {
            Some(span) => format!("Touch sections {}–{}", span.first, span.last),
            None => touch_target_label(layers.model(), target),
        },
        _ => touch_target_label(layers.model(), target),
    }
}

/// The strip picture picker's names for the shown touch page.
fn appearance_names(layers: &LayerStore) -> Vec<String> {
    appearance_targets(layers)
        .into_iter()
        .map(|target| appearance_label(layers, target))
        .collect()
}

/// Make the strip picture picker list the targets of the shown touch page after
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
            icon.shown_on_controls().then(|| {
                let pages = layers.page_names();
                (
                    icon,
                    sdeck_plus::binding_editor::action_caption(&action, &pages),
                )
            })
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
    // Weak: the window holds these buttons, so a strong one would keep both for good.
    choose.connect_clicked(glib::clone!(
        #[weak]
        window,
        #[strong]
        artwork,
        move |_| choose_artwork_image(&window, &artwork)
    ));
    clear.connect_clicked(glib::clone!(
        #[weak]
        window,
        #[strong]
        artwork,
        move |_| clear_artwork_image(&window, &artwork)
    ));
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
    // A native chooser is not a widget, so nothing else keeps it: dropped here, it would close
    // as soon as it opened. It holds itself until it answers.
    let held = RefCell::new(Some(chooser.clone()));
    chooser.connect_response(move |dialog, response| {
        if response == ResponseType::Accept {
            if let Some(path) = dialog.file().and_then(|file| file.path()) {
                if let Err(error) = artwork.import(&owner, &path) {
                    show_artwork_error(&error_parent, &format!("Could not assign image: {error}"));
                }
            }
        }
        dialog.destroy();
        held.take();
    });
    chooser.show();
}

/// Remove the image of the selected control on the active page.
fn clear_artwork_image(parent_window: &ApplicationWindow, artwork: &ArtworkUi) {
    let target = artwork.selected_target.get();
    let layer = {
        let layers = artwork.layers.borrow();
        layers.artwork_owner(layers.active(), target).to_owned()
    };
    let cleared = match artwork.autosave() {
        Some(autosave) => autosave.edit_artwork(&layer, target, "Saved", false, |store| {
            store.clear_in_layer(&layer, target)
        }),
        None => artwork
            .store
            .borrow_mut()
            .as_mut()
            .ok_or_else(|| "Artwork storage is unavailable".to_owned())
            .and_then(|store| {
                store
                    .clear_in_layer(&layer, target)
                    .map_err(|error| error.to_string())
            })
            .map(|()| false),
    };
    match cleared {
        Ok(true) => {}
        Ok(false) => artwork.refresh(true),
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

/// A picture that could not be assigned or cleared: a banner in the window, never a dialog.
fn show_artwork_error(window: &impl IsA<gtk::Window>, message: &str) {
    studio::banners::alert(window, Tone::Error, message);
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
/// Deck is on, in place of USB ids (the model's name).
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
