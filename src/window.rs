//! The configuration window's life cycle: what it talks to, how it is built and closed, and
//! what stops at shutdown.

use crate::studio::header::Header;
use crate::{
    build_header, clamp, close_guard, device_preference, feature_runtime, install_style,
    open_failure_state, plugin_runtime, studio,
    ui::{self, overlay::Tone},
    update_check, update_preference, virtual_deck_ui, LayerCommand, APP_ID, APP_NAME,
    DEFAULT_HEIGHT, DEFAULT_WIDTH, SHELL_MAX_WIDTH,
};
#[cfg(test)]
use crate::{button_text_editor, configuration_menu, preview, ArtworkUi, BindingUi};
use gtk::{glib, prelude::*, Application, ApplicationWindow, Box as GtkBox, Label, Orientation};
use sdeck_plus::event_api::{self, MonitorEvent};
#[cfg(test)]
use sdeck_plus::layers::LayerStore;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::mpsc,
    thread,
    time::Duration,
};

mod session;

use session::{session_factory, SessionHost};
pub(crate) use session::{Body, BodyHost};

/// One session's action worker: stopped and joined at shutdown.
pub(crate) struct LayerWorker {
    pub(crate) sender: mpsc::Sender<LayerCommand>,
    pub(crate) handle: thread::JoinHandle<()>,
    pub(crate) stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

#[derive(Default)]
pub(crate) struct DeviceLifecycle {
    pub(crate) hid: Option<event_api::HidController>,
    pub(crate) polling: Option<glib::SourceId>,
    /// One per session, in the order the sessions were built.
    pub(crate) workers: Vec<LayerWorker>,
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

pub(crate) fn install_device_cleanup(app: &Application, lifecycle: Rc<RefCell<DeviceLifecycle>>) {
    app.connect_shutdown(move |_| lifecycle.borrow_mut().shutdown());
}

/// The sessions whose pending edits must be saved, as they are built.
pub(crate) type Flushers = Rc<RefCell<Vec<feature_runtime::FeatureRuntime>>>;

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

pub(crate) fn configuration_window(app: &Application) -> Option<ApplicationWindow> {
    app.windows()
        .into_iter()
        .find(|window| window.widget_name() == "configuration")
        .and_then(|window| window.downcast::<ApplicationWindow>().ok())
}

pub(crate) fn build_ui(app: &Application) {
    build_ui_with_visibility(app, true);
}

pub(crate) fn keep_running_on_close(app: &Application) -> bool {
    app.action_state("keep-running")
        .and_then(|state| state.get::<bool>())
        .unwrap_or(false)
}

pub(crate) fn configure_window_close(window: &ApplicationWindow, app: &Application) {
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
pub(crate) struct AppEnvironment {
    pub(crate) roots: std::io::Result<feature_runtime::SessionRoots>,
    /// Starts whatever feeds connection events and receives artwork.
    pub(crate) start_monitor:
        Box<dyn FnOnce(mpsc::Sender<MonitorEvent>) -> event_api::HidController>,
    pub(crate) update_preference: std::io::Result<std::path::PathBuf>,
    /// Follow the focused application in the compositor.
    pub(crate) observe_focus: bool,
    /// Ask Hyprland to float the window each time it is mapped.
    pub(crate) float_window: bool,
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

pub(crate) fn build_ui_with_visibility(app: &Application, visible: bool) {
    build_ui_in(app, visible, AppEnvironment::system);
}

/// [`build_ui_with_visibility`] over `environment`, built only when a new
/// window is needed. Returns the model session of a window that was built.
pub(crate) fn build_ui_in(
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
    let (window, flushers) = new_configuration_window(app, float_window);
    let FirstStores {
        roots,
        model,
        preference_error,
        opened,
    } = open_first_stores(&window, roots)?;
    let (lifecycle, sender, receiver) = start_devices(app, start_monitor, &flushers);

    let toast = ui::Toast::new();
    let header = build_header(&window);
    add_virtual_deck(app, &roots, &lifecycle, &header, &toast);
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
    let factory = session_factory(&SessionHost {
        window: &window,
        lifecycle: &lifecycle,
        toast: &toast,
        shell: &shell,
        banners: &banners,
        labels: (&header.status, &header.connection_detail),
        plugins: &plugins,
        flushers: &flushers,
        guide_dismissed: &guide_dismissed,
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

/// The configuration window, saving and asking as it is closed, and the list of sessions
/// whose pending edits it saves then.
fn new_configuration_window(
    app: &Application,
    float_window: bool,
) -> (ApplicationWindow, Flushers) {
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
    (window, flushers)
}

/// What the window opens before any worker starts.
struct FirstStores {
    roots: feature_runtime::SessionRoots,
    /// The model used last, whose stores `opened` holds.
    model: &'static sdeck_plus::device_model::DeviceModel,
    /// Why the model used last could not be read, to be told once the window shows.
    preference_error: Option<std::io::Error>,
    opened: feature_runtime::OpenedSession,
}

/// The stores of the model used last. A configuration that cannot be opened fills `window`
/// instead, which is then presented: `None`.
fn open_first_stores(
    window: &ApplicationWindow,
    roots: std::io::Result<feature_runtime::SessionRoots>,
) -> Option<FirstStores> {
    // A configuration that cannot be opened fills the window; there is no editor behind it.
    let unavailable = |error: &feature_runtime::OpenError, folder: Option<&std::path::Path>| {
        let (title, detail) = open_failure_state(error);
        let banners = studio::banners::Banners::new();
        banners.set_content(&studio::startup_state::view(title, &detail, folder));
        install_style(window);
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
    Some(FirstStores {
        roots,
        model,
        preference_error,
        opened,
    })
}

/// Start the device monitor, and say what stops at shutdown: every pending edit is queued
/// first, then the hub and the workers stop.
fn start_devices(
    app: &Application,
    start_monitor: Box<dyn FnOnce(mpsc::Sender<MonitorEvent>) -> event_api::HidController>,
    flushers: &Flushers,
) -> (
    Rc<RefCell<DeviceLifecycle>>,
    mpsc::Sender<MonitorEvent>,
    mpsc::Receiver<MonitorEvent>,
) {
    let (sender, receiver) = mpsc::channel();
    let hid = start_monitor(sender.clone());
    let lifecycle = Rc::new(RefCell::new(DeviceLifecycle {
        hid: Some(hid),
        ..DeviceLifecycle::default()
    }));
    // Before the hub and the workers stop: the last edit is queued while the layer worker still
    // takes it, and it writes it as it closes.
    {
        let flushers = Rc::clone(flushers);
        app.connect_shutdown(move |_| close_all(&flushers));
    }
    install_device_cleanup(app, lifecycle.clone());
    (lifecycle, sender, receiver)
}

/// Put the Virtual Deck in the header's menu, stopped again at shutdown.
fn add_virtual_deck(
    app: &Application,
    roots: &feature_runtime::SessionRoots,
    lifecycle: &Rc<RefCell<DeviceLifecycle>>,
    header: &Header,
    toast: &ui::Toast,
) {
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
            hub: Rc::new(LifecycleHub(Rc::downgrade(lifecycle))),
            open: virtual_deck_ui::browser_opener(),
        },
        header.virtual_badge.clone(),
        Some(toast.clone()),
    );
    header.configuration_menu.attach_virtual_deck(&virtual_deck);
    // After the hub's own cleanup (connected above): stop the server, join the glue.
    app.connect_shutdown(move |_| virtual_deck.shutdown());
}

// One window around a single model's editor, as the tests build it: no HID,
// action workers, disk reads or presentation.
#[cfg(test)]
pub(crate) struct MonitorWidgets {
    pub(crate) root: clamp::Clamp,
    /// The frame of the three panels (see `Body::content_scroll`); it never scrolls.
    pub(crate) scroller: gtk::ScrolledWindow,
    pub(crate) toast: ui::Toast,
    pub(crate) status: Label,
    pub(crate) connection_detail: Label,
    #[cfg(test)]
    pub(crate) layer_picker: gtk::DropDown,
    #[cfg(test)]
    pub(crate) binding_ui: BindingUi,
    #[cfg(test)]
    pub(crate) help_menu: gtk::MenuButton,
    #[cfg(test)]
    pub(crate) artwork_section: GtkBox,
    #[cfg(test)]
    pub(crate) target_picker: gtk::DropDown,
    pub(crate) preview: Rc<preview::PreviewView>,
    pub(crate) touch_status: Label,
    // What the first model's preview showed, for tests of the Stream Deck +
    // preview; the live widgets are always `preview`'s.
    #[cfg(test)]
    pub(crate) key_labels: Vec<Label>,
    #[cfg(test)]
    pub(crate) encoder_labels: Vec<Label>,
    #[cfg(test)]
    pub(crate) key_widgets: Vec<gtk::Widget>,
    #[cfg(test)]
    pub(crate) encoder_widgets: Vec<gtk::Widget>,
    #[cfg(test)]
    pub(crate) zone_widgets: Vec<gtk::Widget>,
    pub(crate) feature_runtime: feature_runtime::FeatureRuntime,
    // Keep the weakly referenced editor callbacks alive with the monitor widgets.
    pub(crate) _text_editor: Rc<button_text_editor::ButtonTextEditor>,
    _panel: Rc<studio::Panel>,
    pub(crate) _configuration_menu: configuration_menu::ConfigurationMenu,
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

#[cfg(test)]
pub(crate) fn build_widgets(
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
