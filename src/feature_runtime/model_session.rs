//! The session registry: one complete session per device model, created the
//! first time the model is needed and kept alive afterwards.
//!
//! A session owns its widget tree (built once), runtime, stores, layer worker,
//! information reader and its own event channel, so devices of different
//! models run live at the same time and nothing crosses between them. Two
//! devices of one model share that model's session (they mirror each other).
//! The window shows one session at a time, as the visible child of a stack;
//! the tray, update controller, focus observer and HID hub are shared.
use super::*;
use crate::{device_preference, studio::banners, ui::overlay::Tone};
use sdeck_plus::{
    device_model::DeviceModel,
    device_roots,
    event_api::{ConnectionState, DeviceId},
    layers::DEFAULT_LAYER,
    local_artwork::ArtworkStore,
};

mod plugin_removal;
pub(crate) use plugin_removal::PluginSidebars;

/// How a failed model's banner ends while the window can only show it.
const READ_ONLY: &str = ". The window stays read-only.";

/// How the words about `model` failing to open start.
fn open_failure(model: &DeviceModel) -> String {
    format!("Could not open the configuration for {}: ", model.name)
}

/// Where sessions keep their data and the last-model preference.
#[derive(Clone, Debug)]
pub(crate) struct SessionRoots {
    /// The Stream Deck + root; every other model lives beneath it.
    pub(crate) data_dir: PathBuf,
    /// The strict last-used-model file shared by every model.
    pub(crate) preference: PathBuf,
}

impl SessionRoots {
    /// The user's real data and configuration directories.
    pub(crate) fn system() -> std::io::Result<Self> {
        Ok(Self {
            data_dir: device_roots::data_dir()?,
            preference: device_preference::path()?,
        })
    }

    pub(crate) fn root_for(&self, model: &DeviceModel) -> PathBuf {
        device_roots::data_root_in(&self.data_dir, model)
    }
}

/// Why a model's stores could not be opened.
#[derive(Debug)]
pub(crate) enum OpenError {
    Layers(std::io::Error),
    Touchscreens(std::io::Error),
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Layers(error) | Self::Touchscreens(error) => error.fmt(formatter),
        }
    }
}

/// One model's stores, validated and not yet shown.
pub(crate) struct OpenedSession {
    pub(crate) layers: LayerStore,
    pub(crate) artwork: std::io::Result<ArtworkStore>,
    pub(crate) organization: std::io::Result<Organization>,
    pub(crate) obs: std::io::Result<ObsConfig>,
}

/// Open every store of `model` under `roots` without touching the UI. A
/// damaged layer or touchscreen store is fatal; artwork, organization and OBS
/// settings degrade to disabled writes, as they always have.
pub(crate) fn open_session(
    model: &'static DeviceModel,
    roots: &SessionRoots,
) -> Result<OpenedSession, OpenError> {
    let root = roots.root_for(model);
    let mut layers = LayerStore::open_at_model(&root, model)
        .and_then(crate::checked_layer_store)
        .map_err(OpenError::Layers)?;
    // Every session starts on Base (its first page), whatever was saved last.
    layers.select(DEFAULT_LAYER);
    let mut artwork =
        ArtworkStore::open_at_for_layer_model(layers.root(), Some(layers.active()), layers.model());
    let organization = Organization::open_at(layers.root(), &layers);
    if let (Ok(organization), Ok(store)) = (&organization, artwork.as_mut()) {
        layers
            .initialize_touchscreens(organization, store)
            .map_err(OpenError::Touchscreens)?;
    }
    // Before the editor is built and the first pictures are sent: both name pages.
    if let Ok(organization) = &organization {
        layers.set_page_names(organization.page_names());
    }
    let obs = ObsConfig::load_at(&root);
    Ok(OpenedSession {
        layers,
        artwork,
        organization,
        obs,
    })
}

impl FeatureRuntime {
    #[cfg(test)]
    pub(crate) fn preview(&self) -> Option<Rc<crate::preview::PreviewView>> {
        self.preview.borrow().upgrade()
    }

    pub(crate) fn attach_preview(&self, preview: &Rc<crate::preview::PreviewView>) {
        *self.preview.borrow_mut() = Rc::downgrade(preview);
    }

    /// The model whose stores this session holds.
    #[cfg(test)]
    pub(crate) fn session_model(&self) -> &'static DeviceModel {
        self.layers.borrow().model()
    }

    #[cfg(test)]
    pub(crate) fn binding_ui(&self) -> &BindingUi {
        &self.ui
    }

    #[cfg(test)]
    pub(crate) fn artwork_ui(&self) -> &ArtworkUi {
        &self.artwork
    }

    #[cfg(test)]
    pub(crate) fn editing_enabled(&self) -> bool {
        self.configuration_root
            .borrow()
            .upgrade()
            .is_some_and(|root| root.is_sensitive())
    }

    #[cfg(test)]
    pub(crate) fn key_hold_generation(&self) -> u64 {
        self.key_generation.get()
    }

    pub(crate) fn set_editing_enabled(&self, enabled: bool) {
        if let Some(root) = self.configuration_root.borrow().upgrade() {
            root.set_sensitive(enabled);
        }
    }

    /// Resend the session's complete picture to its devices.
    pub(crate) fn resend_artwork(&self) {
        self.artwork.refresh(true);
    }

    /// Stop the information reader; it ends once its sender is gone.
    pub(crate) fn stop_info_worker(&self) {
        self.stop_meter_worker();
        self.stop_volume_worker();
        self.info_watch.borrow_mut().take();
    }
}

/// One model's complete session: its editor (the stack child the window
/// shows), runtime and the channel its own workers report through.
pub(crate) struct Session {
    pub(crate) model: &'static DeviceModel,
    pub(crate) runtime: FeatureRuntime,
    /// What the window's stack shows.
    pub(crate) root: GtkBox,
    /// Keeps the editor's weakly referenced callbacks alive.
    _body: crate::Body,
    surface: crate::EventSurface,
    events: mpsc::Receiver<MonitorEvent>,
    /// Devices of this model that are connected now.
    live: Cell<usize>,
}

impl Session {
    pub(crate) fn new(
        model: &'static DeviceModel,
        body: crate::Body,
        surface: crate::EventSurface,
        events: mpsc::Receiver<MonitorEvent>,
    ) -> Self {
        Self {
            model,
            runtime: body.feature_runtime.clone(),
            root: body.root.clone(),
            _body: body,
            surface,
            events,
            live: Cell::new(0),
        }
    }
}

/// A session just built, with what could not be opened along the way.
pub(crate) struct Created {
    pub(crate) session: Session,
    pub(crate) artwork_error: Option<String>,
}

/// Builds the session of a model from its opened stores. The last argument is
/// whether its first picture is sent right away; a model that is not shown
/// yet has no device to send it to.
pub(crate) type SessionFactory =
    Box<dyn Fn(&'static DeviceModel, OpenedSession, bool) -> Result<Created, String>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SwitchReason {
    /// The connected hardware decides which model is shown.
    Device,
    /// The user picked a model in the footer's 'Current' selector.
    Selector,
}

/// Which model the window shows. `connected` lists the distinct connected
/// models in `DeviceModel::connectable()` order.
///
/// Automatic (`user_chose` false): the last used model when it is connected,
/// else the first connected one. After a pick (`user_chose` true) the choice
/// sticks while the shown model still has a device, then it is automatic
/// again. With no device the window keeps what it shows.
pub(crate) fn choose_shown(
    connected: &[&'static DeviceModel],
    last_used: &'static DeviceModel,
    current: &'static DeviceModel,
    user_chose: bool,
) -> &'static DeviceModel {
    if user_chose && connected.contains(&current) {
        current
    } else if connected.contains(&last_used) {
        last_used
    } else {
        connected.first().copied().unwrap_or(current)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    Unchanged,
    Switched,
    /// Awaiting confirmation, or failed to open.
    Blocked,
}

/// The window's connection labels and menu: shared by every session, bound to the shown one.
#[derive(Clone)]
pub(crate) struct SharedHeader {
    pub(crate) status: Label,
    pub(crate) detail: Label,
    pub(crate) menu: crate::configuration_menu::ConfigurationMenu,
    /// The setup help's steps that name the shown model's controls.
    pub(crate) help: crate::SetupHelp,
}

/// The registry: which sessions exist, which one the window shows and which
/// devices are connected to them.
pub(crate) struct ModelSession {
    roots: SessionRoots,
    header: SharedHeader,
    stack: gtk::Stack,
    window: glib::WeakRef<gtk::Window>,
    toast: crate::ui::Toast,
    factory: SessionFactory,
    sessions: RefCell<Vec<Rc<Session>>>,
    shown: Cell<&'static DeviceModel>,
    /// The model used last as the run began or the user left it; what the
    /// window prefers to show while it is connected.
    last_used: Cell<&'static DeviceModel>,
    /// The user picked the shown model in the selector.
    user_chose: Cell<bool>,
    /// Connected devices in the order they connected.
    devices: RefCell<Vec<(DeviceId, &'static DeviceModel)>>,
    last_connected: Cell<Option<&'static DeviceModel>>,
    /// What the header says while no device is connected.
    last_state: RefCell<ConnectionState>,
    /// The model that could not be opened; the window stays read-only while it
    /// is the one the hardware wants and nothing else is running.
    failed: Cell<Option<&'static DeviceModel>>,
    last_focus: RefCell<Option<Result<Option<sdeck_plus::app_focus::FocusedApplication>, String>>>,
}

impl ModelSession {
    /// The registry over the first session, already built for `model`. `plugins` is what every
    /// session's plugin sidebar was wired to as it was built: its removal side reaches the
    /// registry from here on.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        roots: SessionRoots,
        header: SharedHeader,
        stack: gtk::Stack,
        window: &gtk::Window,
        toast: crate::ui::Toast,
        factory: SessionFactory,
        plugins: &PluginSidebars,
        first: Session,
    ) -> Rc<Self> {
        let shown = first.model;
        let first = Rc::new(first);
        stack.add_named(&first.root, Some(shown.id));
        stack.set_visible_child(&first.root);
        header.menu.bind(first.runtime.clone());
        header.help.follow(shown);
        let registry = Rc::new(Self {
            roots,
            header,
            stack,
            window: window.downgrade(),
            toast,
            factory,
            sessions: RefCell::new(vec![first.clone()]),
            shown: Cell::new(shown),
            last_used: Cell::new(shown),
            user_chose: Cell::new(false),
            devices: RefCell::new(Vec::new()),
            last_connected: Cell::new(None),
            last_state: RefCell::new(ConnectionState::Searching),
            failed: Cell::new(None),
            last_focus: RefCell::new(None),
        });
        plugins.bind(&registry);
        registry.adopt(&first);
        registry.sync_selector();
        registry
    }

    /// The shown session's runtime.
    #[cfg(test)]
    pub(crate) fn runtime(&self) -> FeatureRuntime {
        self.shown_session().runtime.clone()
    }

    /// The model the window shows.
    #[cfg(test)]
    pub(crate) fn model(&self) -> &'static DeviceModel {
        self.shown.get()
    }

    /// The device row of the shown session's sidebar footer.
    #[cfg(test)]
    pub(crate) fn selector(&self) -> crate::studio::sidebar::DeviceSelector {
        self.shown_session()
            .runtime
            .navigation()
            .expect("a session has its sidebar")
            .sidebar
            .footer()
            .device_selector()
    }

    #[cfg(test)]
    pub(crate) fn menu(&self) -> &crate::configuration_menu::ConfigurationMenu {
        &self.header.menu
    }

    #[cfg(test)]
    pub(crate) fn toast(&self) -> &crate::ui::Toast {
        &self.toast
    }

    /// The runtime of `model`'s session, if it exists.
    #[cfg(test)]
    pub(crate) fn runtime_of(&self, model: &DeviceModel) -> Option<FeatureRuntime> {
        self.session(model).map(|session| session.runtime.clone())
    }

    #[cfg(test)]
    pub(crate) fn session_count(&self) -> usize {
        self.sessions.borrow().len()
    }

    #[cfg(test)]
    pub(crate) fn live_devices(&self, model: &DeviceModel) -> usize {
        self.session(model).map_or(0, |session| session.live.get())
    }

    #[cfg(test)]
    pub(crate) fn device_count(&self) -> usize {
        self.devices.borrow().len()
    }

    #[cfg(test)]
    pub(crate) fn last_connected(&self) -> Option<&'static DeviceModel> {
        self.last_connected.get()
    }

    /// Whether the shown session can be used: it cannot while the hardware
    /// wants a model that failed to open and nothing of the shown one runs.
    #[cfg(test)]
    pub(crate) fn accepts_input(&self) -> bool {
        !self.read_only()
    }

    fn read_only(&self) -> bool {
        self.failed.get().is_some() && self.shown_session().live.get() == 0
    }

    fn session(&self, model: &DeviceModel) -> Option<Rc<Session>> {
        self.sessions
            .borrow()
            .iter()
            .find(|session| session.model == model)
            .cloned()
    }

    fn shown_session(&self) -> Rc<Session> {
        self.session(self.shown.get())
            .expect("the shown model always has a session")
    }

    /// Drain what arrived and apply it: the hub's tagged events to the session
    /// of their model, then every session's own results.
    pub(crate) fn pump(self: &Rc<Self>, hub: &mpsc::Receiver<MonitorEvent>) {
        let arrived: Vec<_> = hub.try_iter().collect();
        for event in &arrived {
            if let MonitorEvent::ApplicationFocus(result) = event {
                self.focus_changed(result.clone());
            }
        }
        for event in arrived {
            self.route(event);
        }
        let sessions: Vec<_> = self.sessions.borrow().clone();
        for session in &sessions {
            session
                .surface
                .apply_all(session.events.try_iter().collect(), true);
            session.runtime.poll_key_holds();
        }
    }

    /// Every session follows the focused application, now or when it is built.
    pub(crate) fn focus_changed(
        &self,
        result: Result<Option<sdeck_plus::app_focus::FocusedApplication>, String>,
    ) {
        *self.last_focus.borrow_mut() = Some(result.clone());
        for session in self.sessions.borrow().iter() {
            session.runtime.focus_changed(result.clone());
        }
    }

    fn route(self: &Rc<Self>, event: MonitorEvent) {
        let by_device = |device| {
            self.devices
                .borrow()
                .iter()
                .find(|(known, _)| *known == device)
                .and_then(|(_, model)| self.session(model))
                .unwrap_or_else(|| self.shown_session())
        };
        match event {
            MonitorEvent::Connection(state) => self.connection_changed(&state),
            MonitorEvent::Heartbeat | MonitorEvent::ApplicationFocus(_) => {}
            MonitorEvent::Input { model, .. } => {
                if let Some(session) = self.session(model) {
                    session.surface.apply(event, true);
                }
            }
            MonitorEvent::ArtworkResult { device, .. } => {
                by_device(device).surface.apply(event, true);
            }
            MonitorEvent::DeviceResult { device, .. } => {
                let session = match device {
                    Some(device) => by_device(device),
                    // Addressed to a model with no device: the window shows it.
                    None => self.shown_session(),
                };
                session.surface.apply(event, true);
            }
            // Nothing else is tagged: workers report through their session's
            // own channel, so these come from outside and belong to the window.
            other => self.shown_session().surface.apply(other, true),
        }
    }

    /// Follow one connection report.
    pub(crate) fn connection_changed(self: &Rc<Self>, state: &ConnectionState) {
        match state {
            ConnectionState::Connected { device, model } => self.device_connected(*device, model),
            ConnectionState::Disconnected { device, .. } => self.device_gone(*device, state),
            ConnectionState::Searching | ConnectionState::Unavailable(_) => {
                // The hub only says this while it holds no device at all.
                let gone: Vec<_> = self.devices.borrow().iter().map(|(id, _)| *id).collect();
                for device in gone {
                    self.release(device);
                }
                *self.last_state.borrow_mut() = state.clone();
                self.reevaluate(true);
                self.refresh_header();
                self.sync_selector();
            }
        }
    }

    fn device_connected(self: &Rc<Self>, device: DeviceId, model: &'static DeviceModel) {
        // A device that reports again as another model went away unseen.
        let known = self
            .devices
            .borrow()
            .iter()
            .find(|(known, _)| *known == device)
            .map(|(_, model)| *model);
        if let Some(previous) = known {
            if previous != model {
                self.release(device);
            }
        }
        self.last_connected.set(Some(model));
        // The model may have been unreachable before: try its stores again.
        let session = match self.ensure_session(model) {
            Ok(session) => session,
            Err(error) => {
                self.devices
                    .borrow_mut()
                    .retain(|(known, _)| *known != device);
                self.open_failed(model, SwitchReason::Device, &error);
                self.refresh_header();
                return;
            }
        };
        if self.failed.get() == Some(model) {
            self.failed.set(None);
        }
        if known != Some(model) {
            self.devices.borrow_mut().push((device, model));
            session.live.set(session.live.get() + 1);
            session.runtime.artwork.set_plugin_refresh_live(true);
        }
        self.refresh_header();
        self.reevaluate(false);
        session.runtime.resend_artwork();
        self.apply_read_only();
        self.sync_selector();
    }

    fn device_gone(self: &Rc<Self>, device: DeviceId, state: &ConnectionState) {
        self.release(device);
        if self.devices.borrow().is_empty() {
            *self.last_state.borrow_mut() = state.clone();
        }
        self.reevaluate(true);
        self.refresh_header();
        self.apply_read_only();
        self.sync_selector();
    }

    /// The distinct models with a connected device (see [`connected_in_order`]).
    fn connected_models(&self) -> Vec<&'static DeviceModel> {
        connected_in_order(&self.devices.borrow())
    }

    /// Apply the selection rules after the connected devices changed.
    /// `unplugged` makes a model the window falls back to the one used last.
    fn reevaluate(self: &Rc<Self>, unplugged: bool) {
        let connected = self.connected_models();
        let shown = self.shown.get();
        if !connected.contains(&shown) {
            // A pick holds only while its model has a device.
            self.user_chose.set(false);
        }
        let target = choose_shown(
            &connected,
            self.last_used.get(),
            shown,
            self.user_chose.get(),
        );
        if target != shown
            && self.show(target, SwitchReason::Device) == Outcome::Switched
            && unplugged
        {
            self.last_used.set(target);
        }
    }

    /// The user picked `model` in the selector.
    fn choose(self: &Rc<Self>, model: &'static DeviceModel) {
        if self.show(model, SwitchReason::Selector) == Outcome::Switched {
            self.user_chose.set(true);
            self.last_used.set(model);
        }
        self.sync_selector();
    }

    /// Forget a device; its model's session stops holding keys down when no
    /// device of the model remains.
    fn release(&self, device: DeviceId) {
        let model = {
            let mut devices = self.devices.borrow_mut();
            let Some(at) = devices.iter().position(|(known, _)| *known == device) else {
                return;
            };
            devices.remove(at).1
        };
        if let Some(session) = self.session(model) {
            session.live.set(session.live.get().saturating_sub(1));
            if session.live.get() == 0 {
                session.runtime.cancel_key_holds();
                // Nothing watches the page any more: its values stop being refreshed.
                session.runtime.artwork.set_plugin_refresh_live(false);
            }
        }
    }

    /// The session of `model`, built on first use. Nothing is sent to a device
    /// while it is built: the model's device gets its picture once it connects.
    fn ensure_session(self: &Rc<Self>, model: &'static DeviceModel) -> Result<Rc<Session>, String> {
        if let Some(session) = self.session(model) {
            return Ok(session);
        }
        let opened = open_session(model, &self.roots).map_err(|error| error.to_string())?;
        let Created {
            session,
            artwork_error,
        } = (self.factory)(model, opened, false)?;
        let session = Rc::new(session);
        self.adopt(&session);
        self.stack.add_named(&session.root, Some(model.id));
        if let Some(focus) = self.last_focus.borrow().clone() {
            session.runtime.focus_changed(focus);
        }
        self.sessions.borrow_mut().push(session.clone());
        // It opened: a failure told before is over.
        if let Some(banners) = self.banners() {
            let failed = open_failure(model);
            banners.take_down(|words| words.starts_with(&failed));
        }
        if let Some(error) = artwork_error {
            session.runtime.report(&error, true);
            if let Some(window) = self.window.upgrade() {
                banners::alert(&window, Tone::Error, &error);
            }
        }
        Ok(session)
    }

    /// Show `model`'s session.
    pub(crate) fn show(
        self: &Rc<Self>,
        model: &'static DeviceModel,
        reason: SwitchReason,
    ) -> Outcome {
        if model == self.shown.get() {
            return Outcome::Unchanged;
        }
        self.commit(model, reason)
    }

    fn commit(self: &Rc<Self>, model: &'static DeviceModel, reason: SwitchReason) -> Outcome {
        let session = match self.ensure_session(model) {
            Ok(session) => session,
            Err(error) => {
                self.open_failed(model, reason, &error);
                return Outcome::Blocked;
            }
        };
        // What was typed in the session being left is saved to its control first.
        let leaving = self.shown_session();
        leaving.runtime.flush_autosave();
        // The footer's selector is each session's own: the keyboard follows it across.
        let keyboard = leaving.runtime.device_picker_has_focus();
        self.stack.set_visible_child(&session.root);
        self.shown.set(model);
        self.header.menu.bind(session.runtime.clone());
        self.header.help.follow(model);
        self.apply_read_only();
        // Remembered only once the session really opened.
        let saved = if remembers_choice(model) {
            device_preference::save_to(&self.roots.preference, model)
        } else {
            Ok(())
        };
        if let Err(error) = saved {
            session.runtime.report(
                &format!("Could not remember the selected model: {error}"),
                true,
            );
        }
        self.sync_selector();
        session.runtime.refresh_navigation();
        if keyboard {
            session.runtime.focus_device_picker();
        }
        self.toast
            .show(&format!("Switched to {}.", model.name), false);
        Outcome::Switched
    }

    fn open_failed(&self, model: &'static DeviceModel, reason: SwitchReason, error: &str) {
        let failed = open_failure(model);
        let mut message = format!("{failed}{error}");
        if reason == SwitchReason::Device {
            // The hardware wants a model that cannot open: the window keeps
            // what it shows, read-only, and nothing reaches the device.
            self.failed.set(Some(model));
            self.apply_read_only();
            self.shown_session().runtime.report(&message, true);
            if self.read_only() {
                message = format!("{}{READ_ONLY}", message.trim_end_matches('.'));
            }
        }
        if let Some(window) = self.window.upgrade() {
            // Every connection event retries: the latest words replace the earlier ones.
            banners::Banners::of(&window)
                .take_down(|words| words.starts_with(&failed) && words != message);
            banners::alert(&window, Tone::Error, &message);
        }
        self.sync_selector();
    }

    /// The window's banners, while there is a window.
    fn banners(&self) -> Option<banners::Banners> {
        self.window
            .upgrade()
            .map(|window| banners::Banners::of(&window))
    }

    /// Editing is off while the window can only show a model that failed.
    fn apply_read_only(&self) {
        let read_only = self.read_only();
        if !read_only {
            if let Some(banners) = self.banners() {
                banners.withdraw(READ_ONLY);
            }
        }
        self.shown_session().runtime.set_editing_enabled(!read_only);
        for session in self.sessions.borrow().iter() {
            if session.model != self.shown.get() {
                session.runtime.set_editing_enabled(true);
            }
        }
    }

    /// The header says what is connected.
    fn refresh_header(&self) {
        let devices = self.devices.borrow();
        let header = &self.header;
        match devices.as_slice() {
            [] => {
                crate::show_connection_state(
                    &header.status,
                    &header.detail,
                    &self.last_state.borrow(),
                    self.last_connected.get(),
                );
            }
            [(device, model)] => {
                crate::show_connection_state(
                    &header.status,
                    &header.detail,
                    &ConnectionState::Connected {
                        device: *device,
                        model,
                    },
                    self.last_connected.get(),
                );
            }
            several => {
                let models: Vec<_> = several.iter().map(|(_, model)| *model).collect();
                crate::show_connected_devices(&header.status, &header.detail, &models);
            }
        }
    }

    /// Show the connected models and the shown one in every session's footer: a selector
    /// only when there is a choice to make.
    pub(crate) fn sync_selector(&self) {
        let shown = self.shown.get();
        let connected = self.connected_models();
        for session in self.sessions.borrow().iter() {
            session.runtime.show_devices(&connected, shown);
        }
    }

    /// Lets a session's footer selector switch the model the window shows.
    fn adopt(self: &Rc<Self>, session: &Session) {
        let weak = Rc::downgrade(self);
        session.runtime.set_device_chooser(Rc::new(move |model| {
            if let Some(registry) = weak.upgrade() {
                registry.choose(model);
            }
        }));
    }
}

/// The distinct models of `devices`, in `DeviceModel::connectable()` order:
/// the hardware in table order, then the virtual decks.
fn connected_in_order(devices: &[(DeviceId, &'static DeviceModel)]) -> Vec<&'static DeviceModel> {
    DeviceModel::connectable()
        .filter(|model| devices.iter().any(|(_, connected)| connected == model))
        .collect()
}

/// Whether showing `model` is remembered for the next start. A virtual deck is
/// off on every launch, and the strict preference file (which names hardware
/// only) would refuse it and every later save.
fn remembers_choice(model: &DeviceModel) -> bool {
    !model.is_virtual()
}

#[cfg(test)]
mod tests {
    use super::*;
    use sdeck_plus::device_model::{CLASSIC, PLUS, VIRTUAL_CLASSIC, XL};

    fn device(path: &str, model: &'static DeviceModel) -> (DeviceId, &'static DeviceModel) {
        (DeviceId::from_path(path), model)
    }

    #[test]
    fn the_virtual_classic_is_listed_after_the_hardware_whenever_it_connected() {
        let devices = [
            device("virtual:classic", &VIRTUAL_CLASSIC),
            device("b", &CLASSIC),
            device("a", &PLUS),
            device("c", &CLASSIC),
        ];
        let ids: Vec<_> = connected_in_order(&devices)
            .into_iter()
            .map(|model| model.id)
            .collect();
        assert_eq!(ids, ["plus", "classic", "virtual-classic"]);
        assert_eq!(
            connected_in_order(&[device("virtual:classic", &VIRTUAL_CLASSIC)]),
            [&VIRTUAL_CLASSIC]
        );
        // Hardware alone keeps the order it always had.
        assert_eq!(
            connected_in_order(&[device("x", &XL), device("p", &PLUS)]),
            [&PLUS, &XL]
        );
    }

    #[test]
    fn showing_the_virtual_classic_is_not_remembered_for_the_next_start() {
        // It is off on every launch, and the strict preference file would
        // refuse a model it cannot connect.
        assert!(!remembers_choice(&VIRTUAL_CLASSIC));
        for model in DeviceModel::supported() {
            assert!(remembers_choice(model), "{}", model.id);
        }
    }
}
