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
mod tests {
    use super::*;
    use sdeck_plus::layers::SwipeDirection;
    use std::sync::Mutex;
    pub(crate) mod accessible_name;
    mod action_catalog_tests;
    mod asset_link_save_tests;
    mod audit_layout_tests;
    mod autosave_field_tests;
    mod autosave_probe_tests;
    mod autosave_tests;
    mod binding_icon_tests;
    mod binding_toolbar_tests;
    mod button_swap_tests;
    mod button_system_tests;
    mod button_text_popup_tests;
    mod catalog_beside_preview_tests;
    mod catalog_overwrite_tests;
    mod classic_background_ui_tests;
    mod close_guard_tests;
    mod configuration_transfer_tests;
    mod confirm_menu_tests;
    mod control_edit_tests;
    mod control_feedback_tests;
    mod control_remove_tests;
    mod device_roots_tests;
    mod dial_action_tests;
    mod dial_preset_tests;
    mod documentation_screenshots;
    mod feedback_banner_tests;
    mod folder_panel_tests;
    mod form_popover_tests;
    mod harness;
    mod hover_help_tests;
    mod key_hold_integration_tests;
    mod key_hold_ui_tests;
    mod library_gutter_tests;
    mod live_info_tests;
    mod long_session_tests;
    mod menu_pages_tests;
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
    mod overlay_tests;
    mod overlay_wayland_tests;
    mod page_names_tests;
    mod page_return_tests;
    mod page_ui_tests;
    mod parity_looks_tests;
    mod parity_window_tests;
    mod picture_chooser_tests;
    mod plugin_add_ui_tests;
    mod plugin_field_tests;
    mod plugin_image_tests;
    mod plugin_live_value_tests;
    mod plugin_move_tests;
    mod plugin_remove_ui_tests;
    mod plugin_sequence_tests;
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
    mod stored_choice_tests;
    mod studio_center_tests;
    mod studio_finish_tests;
    mod studio_footer_popovers_tests;
    mod studio_page_minis_tests;
    mod studio_panel_parts_tests;
    mod studio_removal_summary_tests;
    mod studio_sidebar_tests;
    mod studio_sidebar_tree_tests;
    mod studio_step_panel_tests;
    mod studio_steps_tests;
    mod studio_text_options_tests;
    mod studio_wiring_tests;
    mod timer_countdown_tests;
    mod timer_notification_tests;
    mod touch_button_ui_tests;
    mod touchscreen_tests;
    mod tray_startup;
    mod tree_support;
    mod two_device_tests;
    mod type_text_keys_tests;
    mod ui_refresh_tests;
    mod update_check;
    mod update_install;
    mod virtual_background_preview_tests;
    mod virtual_deck_ui_tests;
    mod volume_step_tests;
    mod window_banner_tests;
    mod window_release_tests;
    mod xl_editor_tests;
    mod xl_event_safety_tests;

    include!("button_text_editor_tests.rs");

    fn run_gtk_test(test: impl FnOnce() + Send + std::panic::UnwindSafe + 'static) {
        if std::env::var_os("DISPLAY").is_none() && std::env::var_os("WAYLAND_DISPLAY").is_none() {
            return;
        }
        // A mutex serializes calls but libtest still gives each test a new thread.
        // gtk-rs dispatches the entire body to one owner and resumes panics here.
        harness::gtk_thread(move || harness::checked(test));
    }

    #[test]
    fn gtk_dispatch_preserves_owner_and_propagates_panics() {
        run_gtk_test(|| assert!(gtk::is_initialized_main_thread()));
        if std::env::var_os("DISPLAY").is_none() && std::env::var_os("WAYLAND_DISPLAY").is_none() {
            return;
        }
        let owner = harness::gtk_thread(|| thread::current().id());
        let panic = std::panic::catch_unwind(|| run_gtk_test(|| panic!("GTK test sentinel")))
            .expect_err("GTK assertions must fail the calling test");
        assert_eq!(panic.downcast_ref::<&str>(), Some(&"GTK test sentinel"));
        let next_owner = thread::spawn(|| harness::gtk_thread(|| thread::current().id()))
            .join()
            .unwrap();
        assert_eq!(owner, next_owner, "a panic must not poison later dispatch");
    }

    fn init_gtk_for_test() -> bool {
        if std::env::var_os("DISPLAY").is_none() && std::env::var_os("WAYLAND_DISPLAY").is_none() {
            return false;
        }
        harness::refuse_the_desktop();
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
        let app = harness::application();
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
        std::fs::create_dir(preference_path.with_extension("json.tmp")).unwrap();
        assert!(
            tray::save_close_preference(&app, &close_preference, &preference_path, false).is_err()
        );
        assert!(keep_running_on_close(&app));
        assert!(window.hides_on_close());
        std::fs::remove_dir(preference_path.with_extension("json.tmp")).unwrap();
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
        // Quitting leaves the windows to the process's end.
        window.destroy();
        let fallback = harness::application();
        fallback.register(None::<&gtk::gio::Cancellable>).unwrap();
        let fallback_window = ApplicationWindow::builder().application(&fallback).build();
        configure_window_close(&fallback_window, &fallback);
        assert!(!fallback_window.hides_on_close());
        let fallback_hold = fallback.hold();
        let (fallback_sent, fallback_received) = mpsc::channel();
        fallback.connect_shutdown(move |_| fallback_sent.send(()).unwrap());
        let opened = fallback_window.clone();
        fallback.connect_activate(move |_| {
            opened.present();
            opened.close();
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
        fallback_window.destroy();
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
        ui.control_picker.set_selected(2);
        ui.update_for_control(true);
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
        assert_profile_tree_and_focus();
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

    /// Opens the automatic switching popover of `profile` from its row's menu, and gives its
    /// application entry, its return option and its Save changes button.
    fn open_rule(
        runtime: &feature_runtime::FeatureRuntime,
        profile: &str,
    ) -> (Entry, gtk::CheckButton, Button) {
        runtime.rule_form().popover().popdown();
        tree_support::run(runtime, profile, "Automatic switching\u{2026}");
        let popover = runtime.rule_form().popover().clone();
        assert!(popover.is_visible(), "the popover of {profile} opens");
        let application = tree_support::entries(&popover).remove(0);
        let check =
            preview_model_tests::descendants_of::<gtk::CheckButton>(popover.upcast_ref()).remove(0);
        assert_eq!(
            check
                .child()
                .and_downcast::<Label>()
                .map(|label| label.text().to_string())
                .as_deref(),
            Some(studio::tree_menus::RETURN_OPTION_LABEL)
        );
        (application, check, tree_support::primary(&popover))
    }

    /// Whether the menu of `profile` offers the automatic switching at all.
    fn rule_offered(runtime: &feature_runtime::FeatureRuntime, profile: &str) -> bool {
        let menu = tree_support::menu_of(runtime, profile);
        let offered = tree_support::command(&menu, "Automatic switching\u{2026}").is_sensitive();
        menu.popdown();
        offered
    }

    /// Chooses `profile` in the tree, as its tab was.
    fn choose(runtime: &feature_runtime::FeatureRuntime, profile: &str) {
        runtime.rule_form().popover().popdown();
        tree_support::choose_profile(runtime, profile);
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
        wait_for_frame(&window);
        let runtime = &widgets.feature_runtime;
        assert_eq!(
            tree_support::profile_names(runtime),
            ["Base", "Music", "Studio"]
        );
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
        assert!(
            !rule_offered(runtime, "Base"),
            "Base has no application rule"
        );
        let (application, check, save) = open_rule(runtime, "Studio");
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
        let (_, check, _) = open_rule(runtime, "Music");
        assert!(
            !check.is_active() && !check.is_sensitive(),
            "Music has no rule"
        );
        let (_, check, _) = open_rule(runtime, "Studio");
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
        choose(runtime, "Music");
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
        choose(runtime, "Base");
        runtime.focus_changed(Ok(Some(ui_showcase.clone())));
        assert_eq!(active_profile(), "Studio");
        runtime.focus_changed(Err("test unavailable".into()));
        assert_eq!(active_profile(), "Base");
        // A profile the user chooses while the application is focused is kept.
        choose(runtime, "Music");
        runtime.focus_changed(Ok(Some(ui_showcase.clone())));
        assert_eq!(active_profile(), "Studio");
        choose(runtime, "Base");
        runtime.focus_changed(Ok(Some(other.clone())));
        assert_eq!(active_profile(), "Base");
        // A profile picked by hand while the application is shown is where the user is after
        // leaving, and the next visit remembers that one, not the profile of an earlier visit.
        runtime.focus_changed(Ok(Some(ui_showcase.clone())));
        assert_eq!(active_profile(), "Studio");
        choose(runtime, "Music");
        runtime.focus_changed(Ok(Some(other.clone())));
        assert_eq!(active_profile(), "Music", "the user's own choice stays");
        runtime.focus_changed(Ok(Some(ui_showcase.clone())));
        assert_eq!(active_profile(), "Studio");
        runtime.focus_changed(Ok(Some(other.clone())));
        assert_eq!(active_profile(), "Music", "remembered from this visit");
        choose(runtime, "Base");

        // Turned off, leaving goes to Base as it always did.
        let (_, check, save) = open_rule(runtime, "Studio");
        check.set_active(false);
        save.emit_clicked();
        assert!(!saved_organization().profile_returns_to_previous("Studio"));
        choose(runtime, "Music");
        runtime.focus_changed(Ok(Some(ui_showcase)));
        assert_eq!(active_profile(), "Studio");
        runtime.focus_changed(Ok(Some(other)));
        assert_eq!(active_profile(), "Base");

        // Clearing the application removes the option with it.
        let (application, check, save) = open_rule(runtime, "Studio");
        check.set_active(true);
        application.set_text("");
        assert!(!check.is_sensitive());
        save.emit_clicked();
        assert!(!saved_organization().profile_returns_to_previous("Studio"));
        window.destroy();
        std::fs::remove_dir_all(root).unwrap();
        eprintln!("GTK return-to-previous option executed: enablement, saving and focus behaviour");
    }

    fn assert_profile_tree_and_focus() {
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
        wait_for_frame(&window);
        let runtime = &widgets.feature_runtime;
        let profiles = || tree_support::profile_names(runtime);
        assert_eq!(profiles(), ["Base", "Studio"]);
        choose(runtime, "Studio");
        assert_eq!(layers.borrow().active(), "Studio");
        tree_support::run_new(runtime, "New page in Studio");
        assert_eq!(
            layers.borrow().active(),
            "Studio",
            "opening must not create a page"
        );
        tree_support::submit_name(runtime, "Studio tools");
        let studio_page = layers.borrow().active().to_owned();
        assert_ne!(studio_page, "Studio");
        assert_eq!(profiles().len(), 2, "pages must not become profiles");
        choose(runtime, "Base");
        assert_eq!(layers.borrow().active(), "Base");
        choose(runtime, "Studio");
        assert_eq!(layers.borrow().active(), studio_page, "where it was left");
        assert!(
            !rule_offered(runtime, "Base"),
            "Base must remain unconditional"
        );
        let (application, _, save) = open_rule(runtime, "Studio");
        application.set_text("ui_showcase");
        save.emit_clicked();
        assert_eq!(profiles().len(), 2, "configured profiles must stay visible");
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
        runtime.rule_form().popover().popdown();
        let focus = sdeck_plus::app_focus::FocusedApplication {
            window_class: "dev.streamdeck.UiShowcase".into(),
            executable: Some("ui_showcase".into()),
        };
        runtime.focus_changed(Ok(Some(focus.clone())));
        assert_eq!(profiles().len(), 2);
        assert_eq!(layers.borrow().active(), studio_page);
        for (rename, invalid) in [(false, false), (false, true), (true, false), (true, true)] {
            runtime.focus_changed(Ok(Some(focus.clone())));
            while commands.try_recv().is_ok() {}
            if rename {
                tree_support::run(runtime, "Studio tools", "Rename page\u{2026}");
            } else {
                tree_support::run_new(runtime, "New page in Studio");
            }
            let form = tree_support::name_form(runtime);
            if invalid {
                tree_support::entries(&form)[0].set_text("");
                tree_support::primary(&form).emit_clicked();
                assert!(form.is_visible(), "an invalid name keeps the form open");
            }
            tree_support::cancel(&form).emit_clicked();
            assert!(!form.is_visible());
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
        choose(runtime, "Base");
        runtime.focus_changed(Ok(Some(focus.clone())));
        assert_eq!(
            layers.borrow().active(),
            "Base",
            "duplicate focus must preserve manual choice"
        );
        runtime.focus_changed(Ok(None));
        assert_eq!(
            profiles().len(),
            2,
            "focus changes must not remove profiles"
        );
        choose(runtime, "Studio");
        assert_eq!(
            layers.borrow().active(),
            studio_page,
            "associated profiles remain manually selectable without focus"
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
        commit_edits(&widgets.binding_ui);
        assert_eq!(layers.borrow().active(), studio_page);
        assert_eq!(tree_support::active_rows(runtime), ["Studio tools"]);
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
        choose(runtime, "Base");
        runtime.execute(
            "blocked-switch".into(),
            Action::SwitchLayer(studio_page.clone()),
        );
        assert_eq!(layers.borrow().active(), studio_page);
        runtime.focus_changed(Ok(Some(focus)));
        assert_eq!(layers.borrow().active(), studio_page);
        runtime.focus_changed(Err("test unavailable".into()));
        assert_eq!(profiles().len(), 2);
        assert_eq!(layers.borrow().active(), "Base");
        let (application, _, save) = open_rule(runtime, "Studio");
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
        save.emit_clicked();
        assert_eq!(profiles().len(), 2);
        runtime.rule_form().popover().popdown();
        tree_support::run_new(runtime, "New profile\u{2026}");
        let form = runtime.new_profile_form().popover().clone();
        tree_support::entries(&form)[0].set_text("Manual");
        tree_support::primary(&form).emit_clicked();
        assert_eq!(profiles(), ["Base", "Manual", "Studio"]);
        assert_eq!(layers.borrow().active(), "Manual");
        assert!(!form.is_visible(), "creating closes the form");
        runtime.focus_changed(Ok(None));
        assert_eq!(profiles().len(), 3);
        assert!(layers.borrow().layers().contains_key("Manual"));
        window.destroy();
        std::fs::remove_dir_all(root).unwrap();
        eprintln!("GTK profile tree executed: saved creation, grouped pages, persistent profiles, manual selection and drafts across focus changes");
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
        let runtime = widgets.feature_runtime.clone();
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
            if scenario == 1 {
                // The binding is saved already: a write that fails needs an edit to write.
                ui.text_entry.set_text("toast-test-lost");
            }
            // The profile forms open from the tree; their button is what saves.
            let press = if scenario == 2 {
                tree_support::run_new(&runtime, "New profile\u{2026}");
                let form = runtime.new_profile_form().popover().clone();
                tree_support::entries(&form)[0].set_text("Saved profile");
                Some(tree_support::primary(&form))
            } else if profile {
                let application = if scenario == 3 {
                    "ui_showcase"
                } else {
                    "firefox"
                };
                let (entry, _, save) = open_rule(&runtime, "Saved profile");
                entry.set_text(application);
                Some(save)
            } else {
                None
            };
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
            match &press {
                Some(button) => button.emit_clicked(),
                None => commit_edits(&ui),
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
                if scenario == 1 {
                    // The edit that failed stays pending, to be saved when its control is
                    // left: typing the stored text again takes it back.
                    ui.text_entry.set_text("toast-test");
                }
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
                // Every layout gives the surface its own minimum back, which may be larger than
                // the size looked at here: that size is given in each frame, after GTK's layout.
                let clock = surface.frame_clock().unwrap();
                let target = surface.clone();
                let held = clock.connect_layout(move |_| target.allocate(width, height, -1, None));
                wait_for_frame(&surface);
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
                clock.disconnect(held);
                if scenario == 3 {
                    // The profile forms are popovers: each shows its primary button whole.
                    for (form, file) in [
                        ("new", "profile-create-panel"),
                        ("rule", "profile-save-panel"),
                    ] {
                        let popover = if form == "new" {
                            tree_support::run_new(&runtime, "New profile\u{2026}");
                            runtime.new_profile_form().popover().clone()
                        } else {
                            open_rule(&runtime, "Saved profile");
                            runtime.rule_form().popover().clone()
                        };
                        assert!(popover.is_visible());
                        wait_for_frame(&popover);
                        let button = tree_support::primary(&popover);
                        let content = popover.child().unwrap();
                        let bounds = button.compute_bounds(&content).unwrap();
                        assert!(bounds.y() >= 0.0);
                        assert!(bounds.y() + bounds.height() <= content.height() as f32 + 1.0);
                        if let Some(directory) = &directory {
                            rendered_texture(&window, &popover)
                                .save_to_png(directory.join(format!("{file}-{width}x{height}.png")))
                                .unwrap();
                        }
                        popover.popdown();
                    }
                }
            }
        }
        let saved = std::fs::read(&path).unwrap();
        ui.action_picker.set_selected(1);
        ui.update_action_visibility();
        ui.text_entry.set_text("");
        toast.root.set_reveal_child(false);
        commit_edits(&ui);
        // An invalid form is not an error to dismiss: it says inline what is missing, and the
        // previous binding stays active and on disk.
        assert!(
            ui.autosave.status().text().starts_with("Not saved yet: "),
            "{}",
            ui.autosave.status().text()
        );
        assert!(!toast.root.reveals_child());
        assert_eq!(std::fs::read(&path).unwrap(), saved);
        commands.send(LayerCommand::Shutdown).unwrap();
        worker.join().unwrap();
        ui.text_entry.set_text("toast-test");
        toast.root.set_reveal_child(false);
        commit_edits(&ui);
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
        ui.action_picker.set_selected(3);
        ui.text_entry.set_text("p");
        ui.ctrl_mod.set_active(true);
        assert!(ui.is_dirty(), "an edit that is not saved is flagged");
        assert_eq!(ui.shortcut_preview.text(), "Presses Ctrl + P");
        // Saving treats the current fields as the new baseline.
        ui.mark_clean();
        assert!(!ui.is_dirty());
        ui.text_entry.set_text("q");
        assert!(ui.is_dirty());
        // Reloading the control discards the edits and clears the flag.
        ui.load_selected_binding(&layers);
        assert!(!ui.is_dirty());
        ui.action_picker.set_selected(3);
        ui.text_entry.set_text("not-a-key");
        assert_eq!(ui.shortcut_preview.text(), "");
        assert!(!ui.shortcut_preview.is_visible());
        let _ = std::fs::remove_dir_all(&root);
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
        // What follows fills and pokes the editor as code does, to lay it out: none of it is the
        // user's edit, so none of it is saved.
        let looking = widgets.binding_ui.autosave.quiet();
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
        let mut artwork_buttons = Vec::new();
        collect_layout_buttons(widgets.root.upcast_ref(), &mut artwork_buttons);
        assert_eq!(
            artwork_buttons
                .iter()
                .filter(|button| button_caption(button).as_deref() == Some("Image…"))
                .count(),
            2,
            "one chooser for the key and one shared by the strip and its sections, not \
             thirteen per-target rows"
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
            let _ = rendered_pixels(&window, &widgets.root);
        }
        assert_scrollable_workspace(&widgets, &content, &artwork, "empty");
        assert_inactive_backgrounds(&window, &widgets, &content, &artwork);
        assert_compact_responsive_regions(&widgets, &content);
        assert_sidebar_hierarchy(&widgets, &content);
        assert_shared_artwork_editor(&widgets, &content, &artwork, &source);
        // The sidebar, the canvas and the step panel fit a window of about 935 px.
        let (minimum, natural, _, _) = widgets.root.measure(Orientation::Horizontal, -1);
        eprintln!("GTK production layout horizontal minimum={minimum}, natural={natural}");
        assert!(
            minimum <= 940,
            "the smallest window is about 935px wide: {minimum}"
        );
        let compact = minimum.max(960);
        widgets.root.allocate(compact, 640, -1, None);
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
        widgets.root.allocate(compact, 640, -1, None);
        for ((_, picture), empty_size) in artwork.pictures.borrow().iter().zip(empty_sizes) {
            let surface = picture.parent().unwrap();
            assert_eq!(
                empty_size,
                (surface.width(), surface.height()),
                "loading artwork changes surface bounds"
            );
        }
        assert_scrollable_workspace(&widgets, &content, &artwork, "loaded long values");
        // Down to the smallest window the panels allow.
        let smallest = widgets.root.measure(Orientation::Horizontal, -1).0;
        let lowest = widgets.root.measure(Orientation::Vertical, smallest).0;
        for (width, height) in [(1840, 980), (1280, 720), (compact, 640), (smallest, lowest)] {
            widgets.root.allocate(width, height, -1, None);
            assert_eq!(widgets.root.width(), width);
            assert_eq!(widgets.root.height(), height);
            // Every control takes its action from the picker: the old selector is not shown.
            assert!(!widgets.binding_ui.action_picker.is_mapped());
            let sidebar = widgets.feature_runtime.sidebar_root().unwrap();
            assert!(sidebar.is_visible());
            assert_eq!(artwork.pictures.borrow().len(), 13);
            assert_artwork_geometry(&artwork, &content, true);
            assert_sidebar_geometry(&widgets, &content);
            let horizontal = widgets.scroller.hadjustment();
            let vertical = widgets.scroller.vadjustment();
            eprintln!("GTK production allocation {width}x{height}: content {}x{}, horizontal upper/page={}/{}, vertical upper/page={}/{}",
                content.width(), content.height(), horizontal.upper(), horizontal.page_size(), vertical.upper(), vertical.page_size());
            assert_horizontal_overflow_is_layout_minimum(&widgets, width);
            assert_panel_beside_preview(&widgets, &content, width);
            assert!(sidebar.compute_bounds(&content).is_some());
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
                        assert!(second.y() > first.y(), "the narrow panel stacks its fields");
                    }
                }
                let (action_minimum, _, _, _) = content.measure(Orientation::Horizontal, -1);
                assert!(
                    action_minimum <= DEFAULT_WIDTH,
                    "action {action} has oversized editor: {action_minimum}"
                );
                eprintln!("GTK production image-backed action {action} at {width}x{height}: content {}x{}, minimum {action_minimum}, horizontal upper/page={}/{}, vertical upper/page={}/{}",
                    content.width(), content.height(), horizontal.upper(), horizontal.page_size(), vertical.upper(), vertical.page_size());
                assert_horizontal_overflow_is_layout_minimum(&widgets, width);
                assert_panel_beside_preview(&widgets, &content, width);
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
                for button in buttons.iter().filter(|button| !in_popover(button)) {
                    assert_reachable(button, &widgets.scroller);
                }
                eprintln!("GTK production image-backed action {action} editor/button reachability assertions executed at {width}x{height}");
            }
            let mut buttons = Vec::new();
            collect_layout_buttons(&content, &mut buttons);
            assert_eq!(
                buttons
                    .iter()
                    .filter(|button| button_caption(button).as_deref() == Some("Image…"))
                    .count(),
                2
            );
            for button in buttons.iter().filter(|button| !in_popover(button)) {
                assert_reachable(button, &widgets.scroller);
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
        drop(looking);
        assert_feature_integration(&window, &widgets, &layers, &commands);
        window.destroy();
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
            {
                let (name, menu) = ("help", &widgets.help_menu);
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
        // Chosen afresh in the editor's own dropdowns.
        ui.action_picker.set_selected(7);
        while commands.try_recv().is_ok() {}
        ui.action_picker.set_selected(5);
        ui.feature_editor.choose_label("Mute");
        assert_eq!(ui.action_picker.selected(), 5);
        assert!(ui.feature_editor.root.is_visible());
        assert!(!ui.modifier_row.is_visible());
        let (layer, trigger, action) = ui.binding_from_widgets(layers).unwrap();
        assert_eq!(action, Action::Feature(feature));
        let mut buttons = Vec::new();
        collect_layout_buttons(widgets.root.upcast_ref(), &mut buttons);
        let find = |label: &str| {
            buttons
                .iter()
                .find(|button| button_caption(button).as_deref() == Some(label))
                .unwrap()
        };
        commit_edits(ui);
        let queued: Vec<_> = commands.try_iter().collect();
        assert!(!queued.is_empty(), "the choice is saved");
        assert!(
            queued
                .iter()
                .all(|command| matches!(command, LayerCommand::SaveBinding(_, Some(_)))),
            "saving must not execute"
        );
        assert_eq!(
            layers.borrow().binding(&layer, &trigger),
            Some(action.clone())
        );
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
            commit_edits(ui);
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
        find("Remove").emit_clicked();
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
        let runtime = &widgets.feature_runtime;
        let folder_count = || {
            runtime
                .organization_snapshot()
                .folders(&layers.borrow())
                .len()
        };
        let new_page = || {
            let profile = runtime
                .organization_snapshot()
                .current(&layers.borrow())
                .profile;
            tree_support::run_new(runtime, &format!("New page in {profile}"));
            tree_support::name_form(runtime)
        };
        let previous_count = folder_count();
        let form = new_page();
        assert_eq!(
            layers.borrow().names(),
            keys,
            "prompting must not create a page"
        );
        tree_support::cancel(&form).emit_clicked();
        assert_eq!(layers.borrow().active(), original);
        assert!(commands.try_recv().is_err());
        let form = new_page();
        tree_support::primary(&form).emit_clicked();
        assert!(form.is_visible(), "invalid names keep the form open");
        assert_eq!(layers.borrow().names(), keys);
        assert!(commands.try_recv().is_err());
        tree_support::submit_name(runtime, "Audio Mix");
        let active = layers.borrow().active().to_owned();
        assert_ne!(active, original);
        let LayerCommand::Persist(snapshot, Some(metadata)) = commands.try_recv().unwrap() else {
            panic!("named page creation persists metadata without executing");
        };
        assert_eq!(metadata.current(&snapshot).page_name, "Audio Mix");
        assert_eq!(metadata.current(&snapshot).page, 2);
        assert_eq!(ui.layer_picker.selected(), layer_index(layers, &active));
        assert!(commands.try_recv().is_err());

        tree_support::run(runtime, "Audio Mix", "Rename page\u{2026}");
        let form = tree_support::name_form(runtime);
        let page_name = tree_support::entries(&form).remove(0);
        assert_eq!(page_name.text(), "Audio Mix");
        page_name.set_text("");
        tree_support::primary(&form).emit_clicked();
        assert!(form.is_visible());
        assert_eq!(layers.borrow().active(), active);
        assert!(commands.try_recv().is_err());
        page_name.set_text("Keyboard Mix");
        page_name.emit_activate();
        let LayerCommand::Persist(snapshot, Some(metadata)) = commands.try_recv().unwrap() else {
            panic!("Enter must save the valid page name from its form");
        };
        assert_eq!(metadata.current(&snapshot).page_name, "Keyboard Mix");
        assert_eq!(snapshot.active(), active);
        assert!(commands.try_recv().is_err());

        assert_eq!(folder_count(), 0);
        tree_support::run(runtime, "Keyboard Mix", "New folder on this page\u{2026}");
        tree_support::submit_name(runtime, "Studio");
        assert_eq!(
            layers.borrow().active(),
            active,
            "creating keeps the owning page selected"
        );
        assert_eq!(folder_count(), 1);
        while commands.try_recv().is_ok() {}
        tree_support::run(runtime, "Studio", "Open folder");
        let folder_key = layers.borrow().active().to_owned();
        assert_ne!(folder_key, active);
        assert_eq!(folder_count(), 0);
        tree_support::arrow(runtime, "Parent").emit_clicked();
        assert_eq!(folder_count(), 1);
        assert_eq!(
            layers.borrow().active(),
            active,
            "Parent returns to the owning page"
        );
        tree_support::arrow(runtime, "Previous").emit_clicked();
        assert_eq!(layers.borrow().active(), original);
        assert_eq!(folder_count(), previous_count);
        tree_support::arrow(runtime, "Next").emit_clicked();
        assert_eq!(layers.borrow().active(), active);
        assert_eq!(folder_count(), 1);
        // The empty page was reached by navigation: a control is chosen to link it to.
        key_button(&widgets.key_labels[0]).emit_clicked();
        while commands.try_recv().is_ok() {}
        let menu = tree_support::menu_of(runtime, "Studio");
        let (caption, link) = tree_support::commands(&menu)
            .into_iter()
            .find(|(caption, _)| caption.starts_with("Link to "))
            .expect("the folder's Link command");
        assert_eq!(caption, "Link to Key 1");
        link.emit_clicked();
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
        tree_support::run(runtime, "Studio", "Open folder");
        assert_eq!(layers.borrow().active(), folder_key);
        assert_eq!(folder_count(), 0);
        tree_support::arrow(runtime, "Parent").emit_clicked();
        while commands.try_recv().is_ok() {}
        tree_support::run(runtime, "Studio", "Delete folder\u{2026}");
        tree_support::question(runtime).response(ResponseType::Cancel);
        assert!(layers.borrow().layers().contains_key(&folder_key));
        assert_eq!(folder_count(), 1);
        assert!(commands.try_recv().is_err());
        tree_support::run(runtime, "Studio", "Delete folder\u{2026}");
        tree_support::question(runtime).response(ResponseType::Accept);
        assert!(!layers.borrow().layers().contains_key(&folder_key));
        assert_eq!(layers.borrow().active(), active);
        assert_eq!(folder_count(), 0);
        assert!(matches!(
            commands.try_recv().unwrap(),
            LayerCommand::Persist(_, Some(_))
        ));
        assert!(commands.try_recv().is_err());
        tree_support::run(runtime, "Keyboard Mix", "Delete page\u{2026}");
        tree_support::question(runtime).response(ResponseType::Cancel);
        assert!(layers.borrow().layers().contains_key(&active));
        assert!(commands.try_recv().is_err());
        tree_support::run(runtime, "Keyboard Mix", "Delete page\u{2026}");
        tree_support::question(runtime).response(ResponseType::Accept);
        assert!(!layers.borrow().layers().contains_key(&active));
        assert_eq!(layers.borrow().active(), original);
        assert!(matches!(
            commands.try_recv().unwrap(),
            LayerCommand::Persist(_, Some(_))
        ));
        assert!(commands.try_recv().is_err());
        eprintln!("GTK named-page forms, rename, local folder links, parent navigation and confirmed deletions executed");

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
        widgets.feature_runtime.obs_form().open();
        let obs_entries = tree_support::entries(widgets.feature_runtime.obs_form().popover());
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
        // The form takes the next request once the test has answered.
        widgets.feature_runtime.report(
            "OBS connected · Scene: Main · Recording: off · Streaming: off",
            false,
        );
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
            widgets.feature_runtime.obs_form().open();
            let popover = widgets.feature_runtime.obs_form().popover().clone();
            let texture = rendered_texture(window, &popover);
            texture
                .save_to_png(directory.join(format!("obs-settings-{width}x{height}.png")))
                .unwrap();
            popover.popdown();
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
                "the step panel fits beside the preview"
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
                    .contains(&format!("Dial {}", index + 1)));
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
            assert!(
                !widgets.artwork_section.is_visible(),
                "the strip's picture controls are hidden while a key is selected"
            );
            assert!(widgets.feature_runtime.sidebar_root().unwrap().is_visible());
            // A selected key has one event and takes its action from the catalog.
            assert!(!widgets.binding_ui.action_picker.is_mapped());
            assert!(!widgets.binding_ui.event_picker.is_mapped());
        }
        eprintln!("GTK 1120x700 {phase} five-action scrollable workspace assertions executed");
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
                .save_to_png(std::path::PathBuf::from(directory).join("studio-shell.png"))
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
        let settings = settings_region(widgets);
        assert_eq!(
            background(&settings, 3, settings.height() as usize / 2),
            header,
            "the header and the step panel share a continuous surface"
        );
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

    /// Save what the widgets' own signals left pending (typed text), as Enter or leaving the
    /// field does. Nothing is read from the form: a change no signal reported is not saved, so a
    /// test that uses this proves the change reached autosave.
    fn commit_edits(ui: &BindingUi) {
        ui.autosave.flush();
    }

    /// The store of the last binding save queued since the last call, if any. Autosave queues a
    /// write for each step as it is made, so the latest one holds them all.
    fn last_save(requests: &mpsc::Receiver<LayerCommand>) -> Option<LayerStore> {
        requests
            .try_iter()
            .filter_map(|command| match command {
                LayerCommand::SaveBinding(store, _) => Some(store),
                _ => None,
            })
            .last()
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

    fn current_dialog() -> gtk::Dialog {
        gtk::Window::toplevels()
            .snapshot()
            .into_iter()
            .filter_map(|window| window.downcast::<gtk::Dialog>().ok())
            .find(|dialog| dialog.is_visible())
            .expect("the action opens a native dialog")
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

    /// The step panel, on the right of the deck.
    fn settings_region(widgets: &MonitorWidgets) -> gtk::Widget {
        descendant_with_class(widgets.root.upcast_ref(), "studio-panel").expect("the step panel")
    }

    /// The chosen action's fields, under its card in step 1.
    fn sidebar_settings(widgets: &MonitorWidgets) -> gtk::Widget {
        descendant_with_class(&settings_region(widgets), "step-form").expect("the action's form")
    }

    /// The three panels never scroll sideways as a whole: the window cannot get
    /// narrower than their minimum, and the catalog never wraps under the preview instead.
    fn assert_horizontal_overflow_is_layout_minimum(widgets: &MonitorWidgets, width: i32) {
        let horizontal = widgets.scroller.hadjustment();
        assert!(
            horizontal.upper() <= horizontal.page_size(),
            "the panels never scroll sideways at {width}"
        );
    }

    /// The step panel hugs the canvas, even while horizontally scrolled.
    fn assert_panel_beside_preview(widgets: &MonitorWidgets, content: &gtk::Widget, width: i32) {
        let canvas = descendant_with_class(content, "studio-canvas")
            .unwrap()
            .compute_bounds(content)
            .unwrap();
        let panel = settings_region(widgets).compute_bounds(content).unwrap();
        assert!(
            (canvas.x() + canvas.width() - panel.x()).abs() < 1.0,
            "panel at {width}"
        );
        assert!((panel.y() - canvas.y()).abs() < 1.0);
        assert!((panel.height() - canvas.height()).abs() < 1.0);
        let sidebar = widgets
            .feature_runtime
            .sidebar_root()
            .unwrap()
            .compute_bounds(content)
            .unwrap();
        assert!(
            (sidebar.x() + sidebar.width() - canvas.x()).abs() < 1.0,
            "sidebar at {width}"
        );
        assert!((sidebar.y() - canvas.y()).abs() < 1.0);
        assert!((sidebar.height() - canvas.height()).abs() < 1.0);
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
            let sidebar = widgets
                .feature_runtime
                .sidebar_root()
                .unwrap()
                .compute_bounds(content)
                .unwrap();
            let pagebar = widgets
                .feature_runtime
                .breadcrumb_root()
                .compute_bounds(content)
                .unwrap();
            assert!(header.x().abs() <= 1.0);
            assert!((header.width() - shell.width()).abs() <= 1.0);
            assert!(sidebar.x().abs() <= 1.0);
            assert_eq!(sidebar.width(), studio::sidebar::SIDEBAR_WIDTH as f32);
            assert!(sidebar.y() >= header.y() + header.height() - 1.0);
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
            assert_panel_beside_preview(widgets, content, width);
        }
        let previous = widgets.binding_ui.action_picker.selected();
        widgets.binding_ui.action_picker.set_selected(7);
        widgets.root.allocate(1000, 700, -1, None);
        assert!(
            sidebar_settings(widgets).height() < 428,
            "an empty form should use its natural height"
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
        // The body: the canvas, then the step panel at its right edge.
        let panel = settings_region(widgets);
        let body = panel.parent().unwrap().downcast::<GtkBox>().unwrap();
        assert_eq!(body.orientation(), Orientation::Horizontal);
        assert_eq!(body.spacing(), 0);
        assert!(body.has_css_class("configuration-grid"));
        let sidebar = body.first_child().unwrap();
        assert_eq!(
            Some(sidebar.clone()),
            widgets.feature_runtime.sidebar_root()
        );
        let canvas = sidebar.next_sibling().unwrap();
        assert!(canvas.has_css_class("studio-canvas"));
        assert_eq!(canvas.next_sibling(), Some(panel.clone()));
        assert_eq!(body.last_child(), Some(panel.clone()));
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
        let device = device_canvas(widgets).downcast::<GtkBox>().unwrap();
        assert!(device.has_css_class("card"));
        assert_eq!(device.spacing(), 4);
        for panel in [device.upcast::<gtk::Widget>(), panel] {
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
        // The panels never scroll as a whole: each one scrolls inside itself.
        assert_eq!(widgets.scroller.hscrollbar_policy(), gtk::PolicyType::Never);
        assert_eq!(widgets.scroller.vscrollbar_policy(), gtk::PolicyType::Never);
        eprintln!("GTK sidebar hierarchy and spacing assertions executed");
    }

    fn assert_sidebar_geometry(widgets: &MonitorWidgets, content: &gtk::Widget) {
        let device = device_canvas(widgets);
        let navigation = widgets.feature_runtime.breadcrumb_root();
        let bounds = navigation.compute_bounds(content).unwrap();
        let preview = device.compute_bounds(content).unwrap();
        assert!(
            preview.y() >= bounds.y() + bounds.height() + 7.0,
            "page navigation stays above the device"
        );
        let first = device
            .first_child()
            .unwrap()
            .compute_bounds(content)
            .unwrap();
        let scale = preview_scale(widgets);
        assert!(
            (first.width() - 426.0 * scale).abs() <= 1.0
                && (first.height() - 414.0 * scale).abs() <= 1.0
        );
        assert!(
            (first.x() + first.width() / 2.0 - preview.x() - preview.width() / 2.0).abs() <= 1.0,
            "device must be horizontally centered: {first:?}, {preview:?}"
        );
        assert!(
            (first.y() + first.height() / 2.0 - preview.y() - preview.height() / 2.0).abs() <= 1.0,
            "device must be vertically centered: {first:?}, {preview:?}"
        );
        let panel = settings_region(widgets).compute_bounds(content).unwrap();
        assert!(panel.x() >= preview.x() + preview.width() - 1.0);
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
                        | "Undo"
                        | "Remove binding"
                        | "Remove"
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

    /// Whether the button belongs to a popover, which has a surface and a size of its own.
    fn in_popover(button: &Button) -> bool {
        button.ancestor(gtk::Popover::static_type()).is_some()
    }

    fn assert_reachable(widget: &impl IsA<gtk::Widget>, viewport: &gtk::ScrolledWindow) {
        // A hidden control (for example the strip's picture while a key is selected) has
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
