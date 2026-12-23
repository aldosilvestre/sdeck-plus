//! GTK-thread organization and timers; blocking adapters use the serial worker.
use crate::{ArtworkUi, BindingUi, LayerCommand};
use gtk::{glib, prelude::*, Box as GtkBox, Button, Entry, Label, Orientation};
use sdeck_plus::{
    device_control::DeviceAction,
    event_api::MonitorEvent,
    features::FeatureAction,
    info::{Glyph, InfoSource, InfoValue},
    layers::{Action, LayerStore, PageReturn},
    obs::ObsConfig,
    organization::{NavigationAction, Organization},
};

pub(crate) const RETURN_OPTION_LABEL: &str = "Return to the previous profile when focus leaves";
/// Keep short profile tabs compact and long names accessible through the tooltip.
const PROFILE_NAME_MAX_CHARS: i32 = 16;
/// How long the connection a dial turns OBS volumes over is kept after its last turn.
const DIAL_IDLE: Duration = Duration::from_secs(10);
use std::{
    cell::{Cell, RefCell},
    path::{Path, PathBuf},
    rc::Rc,
    sync::mpsc,
    time::{Duration, Instant},
};

mod binding_save;
mod configuration;
mod folder_panel;
mod folders;
mod key_hold;
mod key_swap;
mod model_session;
mod multi;
mod obs_meters;
pub(crate) mod obs_sources;
mod obs_volumes;
mod page_controls;
#[cfg(test)]
mod page_return_tests;
mod pages;
pub(crate) mod plugin_values;
mod sections;
mod timer_sound;
mod touchscreen;

pub(crate) use binding_save::{CommitError, SaveId, SaveOutcome, SaveRefusal, SaveReport};
#[cfg(test)]
pub(crate) use model_session::choose_shown;
#[cfg(test)]
pub(crate) use model_session::SwitchReason;
pub(crate) use model_session::{
    open_session, Created, ModelSession, OpenError, OpenedSession, PluginSidebars, Session,
    SessionFactory, SessionRoots, SharedHeader,
};

/// The root OBS settings live in: the session's, or the Stream Deck + root.
pub(crate) fn active_root(root: Option<&Path>) -> std::io::Result<PathBuf> {
    match root {
        Some(root) => Ok(root.to_owned()),
        None => sdeck_plus::device_roots::data_root(&sdeck_plus::device_model::PLUS),
    }
}

/// [`run_worker_at`] for the Stream Deck + root; tests drive the worker this way.
#[cfg(test)]
pub(crate) fn run_worker(
    receiver: mpsc::Receiver<LayerCommand>,
    output: mpsc::Sender<MonitorEvent>,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
) {
    run_worker_at(receiver, output, stop, None);
}

/// Runs queued layer commands; `root` is the active model root that OBS
/// settings are read from and saved to.
pub(crate) fn run_worker_at(
    receiver: mpsc::Receiver<LayerCommand>,
    output: mpsc::Sender<MonitorEvent>,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    root: Option<PathBuf>,
) {
    let mut executor = sdeck_plus::layers::ActionExecutor::new(
        sdeck_plus::layers::SystemProcessRunner,
        sdeck_plus::keyboard::Keyboard::new(),
    );
    let mut interrupted = None;
    // The command that ended a run of dial turns: it was read, so it runs next.
    let mut held = None;
    let mut dial = sdeck_plus::obs::VolumeDial::new();
    let mut disk = Disk::default();
    while !stop.load(std::sync::atomic::Ordering::Acquire) {
        for error in executor.poll_errors() {
            if let Err(delivery) = output.send(MonitorEvent::LayerError(format!(
                "Desktop action failed: {error}"
            ))) {
                eprintln!("Desktop result delivery failed: {delivery}");
            }
        }
        let command = match held.take() {
            Some(command) => command,
            None => match receiver.recv_timeout(Duration::from_millis(100)) {
                Ok(command) => command,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    dial.release_if_idle(DIAL_IDLE);
                    continue;
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            },
        };
        // A closing window stops admission even when commands precede Shutdown.
        if stop.load(std::sync::atomic::Ordering::Acquire) {
            interrupted = Some(command);
            break;
        }
        let event = match command {
            LayerCommand::Shutdown => break,
            LayerCommand::SwapKeys {
                store,
                artwork_root,
                layer,
                first,
                second,
            } => {
                let result = key_swap::persist(&store, &artwork_root, &layer, first, second)
                    .map_err(|error| error.to_string());
                disk.swapped = result.is_ok();
                if disk.swapped {
                    let mut swapped = store;
                    disk.written = swapped
                        .swap_keys(&layer, first, second)
                        .is_ok()
                        .then_some(swapped);
                }
                Some(MonitorEvent::KeySwapResult {
                    layer,
                    first,
                    second,
                    result,
                })
            }
            LayerCommand::Persist(store, organization) => {
                match persist_noting(store, organization.as_ref(), &mut disk) {
                    Ok(()) => None,
                    Err(error) => Some(MonitorEvent::LayerSaveFailed(format!(
                        "Could not save layer/view configuration: {error}"
                    ))),
                }
            }
            LayerCommand::PersistReported {
                store,
                organization,
                done,
            } => {
                let result = persist_noting(store, organization.as_ref(), &mut disk)
                    .map_err(|error| error.to_string());
                // Whoever waits reports the failure; a closed waiter changes nothing. The window
                // hears it too, to put the removed bindings back when it failed.
                let _ = done.send(result.clone());
                Some(MonitorEvent::BindingSaveResult(result))
            }
            LayerCommand::SaveBinding(store, organization) => {
                Some(MonitorEvent::BindingSaveResult(
                    persist_noting(store, organization.as_ref(), &mut disk)
                        .map_err(|error| error.to_string()),
                ))
            }
            LayerCommand::Reconcile {
                store,
                organization,
                controls,
            } => {
                let result = persist_noting(store, organization.as_ref(), &mut disk)
                    .map_err(|error| error.to_string());
                let on_disk = match (&result, &disk.written) {
                    (Err(_), Some(disk)) => controls
                        .iter()
                        .filter_map(|(layer, control, number)| {
                            disk.snapshot_control(layer, *control, *number).ok()
                        })
                        .collect(),
                    _ => Vec::new(),
                };
                Some(MonitorEvent::Reconciled { result, on_disk })
            }
            LayerCommand::SaveProfile(store, organization) => {
                Some(MonitorEvent::ProfileSaveResult(
                    persist_noting(store, organization.as_ref(), &mut disk)
                        .map_err(|error| error.to_string()),
                ))
            }
            LayerCommand::SaveMerge {
                store,
                organization,
                layer,
                first,
                last,
            } => Some(MonitorEvent::SectionMergeResult {
                layer,
                first,
                last,
                result: persist_noting(store, organization.as_ref(), &mut disk)
                    .map_err(|error| error.to_string()),
            }),
            LayerCommand::ExportConfiguration {
                store,
                organization,
                destination,
            } => {
                let result = persist_noting(store.clone(), organization.as_ref(), &mut disk)
                    .and_then(|()| {
                        sdeck_plus::config_bundle::export_for(
                            store.root(),
                            &destination,
                            store.model(),
                        )
                    })
                    .map_err(|error| error.to_string());
                Some(MonitorEvent::ConfigurationExportResult {
                    path: destination,
                    result,
                })
            }
            LayerCommand::ImportConfiguration { root, source } => {
                let model = sdeck_plus::device_roots::owner_of_root(&root)
                    .unwrap_or(&sdeck_plus::device_model::PLUS);
                let result = sdeck_plus::config_bundle::import_for(&source, &root, model)
                    .map_err(|error| error.to_string());
                if result.is_ok() {
                    disk.written = None;
                    disk.replaced = true;
                }
                Some(MonitorEvent::ConfigurationImportResult { root, result })
            }
            LayerCommand::CloseWrite {
                store,
                organization,
                swap,
            } => {
                if let Some(store) = disk.closing(store, swap) {
                    if let Err(error) = persist_noting(store, organization.as_ref(), &mut disk) {
                        eprintln!("Could not save closing layer/view configuration: {error}");
                    }
                }
                None
            }
            LayerCommand::Execute { binding_id, action } => {
                crate::execute_layer_action_for(
                    &mut executor,
                    root.as_deref(),
                    &binding_id,
                    &action,
                    &output,
                );
                None
            }
            LayerCommand::ExecuteStep {
                binding_id,
                action,
                step,
            } => {
                crate::execute_layer_step_for(
                    &mut executor,
                    root.as_deref(),
                    &binding_id,
                    &action,
                    step,
                    &output,
                );
                None
            }
            LayerCommand::ObsVolumeTurn { input, delta_db } => {
                let mut changes = std::collections::BTreeMap::from([(input, delta_db)]);
                // The turns that already wait, up to the next command of any other kind, are
                // one change: the dial turned further while OBS was being asked. Stopping at
                // the other command keeps everything in the order it was given.
                loop {
                    match receiver.try_recv() {
                        Ok(LayerCommand::ObsVolumeTurn { input, delta_db }) => {
                            *changes.entry(input).or_insert(0.0) += delta_db;
                        }
                        Ok(other) => {
                            held = Some(other);
                            break;
                        }
                        Err(_) => break,
                    }
                }
                active_root(root.as_deref())
                    .and_then(|root| ObsConfig::load_at(&root))
                    .and_then(|config| dial.apply(&config, &changes))
                    .err()
                    .map(|error| {
                        MonitorEvent::LayerError(format!("OBS volume dial failed: {error}"))
                    })
            }
            LayerCommand::ObsSave(config) => Some(
                match active_root(root.as_deref()).and_then(|root| config.save_at(&root)) {
                    Ok(()) => MonitorEvent::AppEvent {
                        name: "OBS settings saved.".into(),
                    },
                    Err(error) => {
                        MonitorEvent::LayerError(format!("OBS settings save failed: {error}"))
                    }
                },
            ),
            LayerCommand::ObsProbe(config) => {
                Some(match sdeck_plus::obs::Client::new(config).probe() {
                    Ok(status) => MonitorEvent::AppEvent {
                        name: format!(
                            "OBS connected · Scene: {} · Recording: {} · Streaming: {}",
                            status.current_scene, status.recording, status.streaming
                        ),
                    },
                    Err(error) => {
                        MonitorEvent::LayerError(format!("OBS connection failed: {error}"))
                    }
                })
            }
        };
        if let Some(event) = event {
            if let Err(error) = output.send(event) {
                eprintln!("Worker result delivery failed: {error}");
            }
        }
    }
    // Closing cancels queued effects, but a just-saved configuration must survive.
    let mut final_store = None;
    let mut final_obs = None;
    for command in interrupted
        .into_iter()
        .chain(held)
        .chain(receiver.try_iter())
    {
        match command {
            // A merge saved while closing keeps the pictures it took in.
            LayerCommand::Persist(store, organization)
            | LayerCommand::SaveBinding(store, organization)
            | LayerCommand::Reconcile {
                store,
                organization,
                ..
            }
            | LayerCommand::SaveProfile(store, organization)
            | LayerCommand::PersistReported {
                store,
                organization,
                ..
            }
            | LayerCommand::SaveMerge {
                store,
                organization,
                ..
            } => final_store = Some((store, organization)),
            LayerCommand::CloseWrite {
                store,
                organization,
                swap,
            } => {
                if let Some(store) = disk.closing(store, swap) {
                    final_store = Some((store, organization));
                }
            }
            LayerCommand::ObsSave(config) => final_obs = Some(config),
            LayerCommand::SwapKeys {
                store,
                artwork_root,
                layer,
                first,
                second,
            } => {
                if let Some((previous, organization)) = final_store.take() {
                    if let Err(error) = persist_snapshot(&previous, organization.as_ref()) {
                        eprintln!("Could not save before closing key swap: {error}");
                    }
                }
                let swapped = key_swap::persist(&store, &artwork_root, &layer, first, second);
                disk.swapped = swapped.is_ok();
                if let Err(error) = swapped {
                    eprintln!("Could not swap keys while closing: {error}");
                }
            }
            LayerCommand::Execute { .. }
            | LayerCommand::ExecuteStep { .. }
            | LayerCommand::ObsVolumeTurn { .. }
            | LayerCommand::ObsProbe(_)
            | LayerCommand::ExportConfiguration { .. }
            | LayerCommand::ImportConfiguration { .. }
            | LayerCommand::Shutdown => {}
        }
    }
    if let Some((store, organization)) = final_store {
        if let Err(error) = persist_snapshot(&store, organization.as_ref()) {
            eprintln!("Could not save closing layer/view configuration: {error}");
        }
    }
    if let Some(config) = final_obs {
        if let Err(error) = active_root(root.as_deref()).and_then(|root| config.save_at(&root)) {
            eprintln!("Could not save closing OBS settings: {error}");
        }
    }
}

fn persist_snapshot(
    store: &LayerStore,
    organization: Option<&Organization>,
) -> std::io::Result<()> {
    store.persist()?;
    match organization {
        Some(organization) => organization.persist(),
        None => Ok(()),
    }
}

/// What the worker knows of the files.
#[derive(Default)]
struct Disk {
    /// What layers.conf holds as this worker last wrote it: `None` before the first write and
    /// after an import replaced it.
    written: Option<LayerStore>,
    /// An import replaced the files and nothing was written since.
    replaced: bool,
    /// The last key swap was written.
    swapped: bool,
}

impl Disk {
    /// The store to write as the window closes: `store` as the window held it, with the keys of
    /// `swap` traded when that swap was written before the window heard of it. `None` when an
    /// import replaced what `store` was about.
    fn closing(&self, mut store: LayerStore, swap: Option<(String, u8, u8)>) -> Option<LayerStore> {
        if self.replaced {
            return None;
        }
        if let Some((layer, first, second)) = swap.filter(|_| self.swapped) {
            if let Err(error) = store.swap_keys(&layer, first, second) {
                eprintln!("Could not save closing key swap: {error}");
                return None;
            }
        }
        Some(store)
    }
}

/// [`persist_snapshot`] that keeps the store in `disk` once layers.conf holds it: the disk
/// has it even when the organization could not be written after it.
fn persist_noting(
    store: LayerStore,
    organization: Option<&Organization>,
    disk: &mut Disk,
) -> std::io::Result<()> {
    disk.replaced = false;
    store.persist()?;
    disk.written = Some(store);
    organization.map_or(Ok(()), Organization::persist)
}

#[derive(Clone)]
pub(crate) struct FeatureRuntime {
    layers: Rc<RefCell<LayerStore>>,
    organization: Rc<RefCell<Option<Organization>>>,
    ui: BindingUi,
    artwork: ArtworkUi,
    output: mpsc::Sender<LayerCommand>,
    updating: Rc<Cell<bool>>,
    key_swap_pending: Rc<Cell<bool>>,
    /// The keys of the swap that is pending, on their page.
    swapping: Rc<RefCell<Option<(String, u8, u8)>>>,
    key_swap_deferred_persist: Rc<Cell<bool>>,
    /// The binding writes the layer worker has been asked for and has not answered, oldest first.
    pending_saves: Rc<RefCell<std::collections::VecDeque<binding_save::PendingSave>>>,
    /// What failed writes left to put right, until the closing write is queued.
    recovery: Rc<RefCell<Option<binding_save::Recovery>>>,
    /// A write outside any edit failed since a write last held the whole store: the file may
    /// lack a change the app shows.
    disk_behind: Rc<Cell<bool>>,
    next_save: Rc<Cell<u64>>,
    key_swap_root: Rc<RefCell<glib::WeakRef<gtk::Widget>>>,
    /// The preview of the shown model; weak, because the preview's own
    /// connections hold this runtime.
    preview: Rc<RefCell<std::rc::Weak<crate::preview::PreviewView>>>,
    configuration_operation: Rc<Cell<Option<configuration::Operation>>>,
    configuration_root: Rc<RefCell<glib::WeakRef<gtk::Widget>>>,
    pub(crate) indicator: Label,
    pub(crate) status: Label,
    pub(crate) timer_status: Label,
    key_hold: Rc<RefCell<sdeck_plus::key_hold::KeyHoldRecognizer>>,
    /// Touches of the model's touch buttons, which run once per touch.
    touch_buttons: Rc<RefCell<sdeck_plus::layers::TouchButtonPresses>>,
    key_epoch: Instant,
    /// Tests move the key clock forward instead of waiting out a hold.
    #[cfg(test)]
    key_skew: Rc<Cell<Duration>>,
    key_generation: Rc<Cell<u64>>,
    timer: Rc<RefCell<Option<glib::SourceId>>>,
    timer_sound: Rc<RefCell<timer_sound::TimerSound>>,
    page_return: Rc<RefCell<Option<glib::SourceId>>>,
    /// Multi action sequences in progress, one per binding.
    multi: Rc<RefCell<multi::Runs<glib::SourceId>>>,
    meter_timer: Rc<RefCell<Option<glib::SourceId>>>,
    volume_timer: Rc<RefCell<Option<glib::SourceId>>>,
    info_watch: Rc<RefCell<Option<mpsc::Sender<std::collections::BTreeSet<InfoSource>>>>>,
    brightness: Rc<Cell<u8>>,
    sleeping: Rc<Cell<bool>>,
    device: Rc<RefCell<Option<mpsc::Sender<DeviceAction>>>>,
    events: Rc<RefCell<Option<mpsc::Sender<MonitorEvent>>>>,
    plugins: Rc<RefCell<Option<crate::plugin_runtime::PluginSender>>>,
    page_controls: page_controls::PageControls,
    touchscreen_controls: touchscreen::TouchscreenControls,
    /// Merge with next and Split for the selected touch section.
    section_controls: sections::SectionControls,
    organization_management: GtkBox,
    /// The Edit profile dialog the rail rows' Edit icons present (owned by the window).
    profile_editor: Rc<RefCell<Option<glib::WeakRef<gtk::Window>>>>,
    profile_tabs: gtk::Notebook,
    profile_pages: Rc<RefCell<Vec<(String, GtkBox)>>>,
    profile_content: Rc<RefCell<Option<GtkBox>>>,
    profile_memory: Rc<RefCell<std::collections::BTreeMap<String, String>>>,
    legacy_picker: GtkBox,
    profile_settings_model: gtk::StringList,
    profile_settings_picker: gtk::DropDown,
    profile_application: Entry,
    profile_application_apply: Button,
    profile_application_status: Label,
    profile_returns: gtk::CheckButton,
    focus_memory: Rc<RefCell<sdeck_plus::focus_profile::FocusMemory>>,
    focused_application: Rc<RefCell<Option<sdeck_plus::app_focus::FocusedApplication>>>,
    focus_received: Rc<Cell<bool>>,
    manual_profile: Rc<Cell<bool>>,
    pub(crate) obs_panel: gtk::Expander,
    endpoint: Entry,
    password: Entry,
    obs_save: Button,
    obs_test: Button,
    obs_status: Label,
    obs_valid: Rc<Cell<bool>>,
}

impl FeatureRuntime {
    pub(crate) fn new(
        layers: Rc<RefCell<LayerStore>>,
        ui: BindingUi,
        artwork: ArtworkUi,
        output: mpsc::Sender<LayerCommand>,
        updating: Rc<Cell<bool>>,
    ) -> Self {
        let organization = Organization::in_memory(&layers.borrow());
        let indicator = Label::new(None);
        indicator.set_xalign(0.0);
        indicator.set_ellipsize(gtk::pango::EllipsizeMode::End);
        indicator.add_css_class("muted");
        let status = Label::new(None);
        status.set_visible(false);
        status.set_xalign(0.0);
        status.set_ellipsize(gtk::pango::EllipsizeMode::End);
        status.set_max_width_chars(70);
        status.add_css_class("muted");
        status.connect_label_notify(|label| {
            crate::ui::clear_feedback(label);
            label.set_visible(!label.text().is_empty());
            label.set_tooltip_text(Some(&label.text()));
        });
        let timer_status = Label::new(None);
        timer_status.set_visible(false);
        timer_status.connect_label_notify(|label| label.set_visible(!label.text().is_empty()));
        timer_status.connect_label_notify(crate::ui::clear_feedback);
        timer_status.set_xalign(0.0);
        timer_status.add_css_class("muted");
        timer_status.set_visible(false);
        let page_controls = page_controls::PageControls::new(layers.borrow().model());
        let organization_management = GtkBox::new(Orientation::Vertical, 12);
        let legacy_picker = crate::labeled("Page (organization unavailable)", &ui.layer_picker);
        legacy_picker.set_visible(false);
        organization_management.append(&legacy_picker);
        let profile_tabs = gtk::Notebook::builder()
            .scrollable(true)
            .show_border(false)
            .tab_pos(gtk::PositionType::Top)
            .hexpand(true)
            .vexpand(true)
            .build();
        profile_tabs.add_css_class("profile-tabs");
        let profile_settings_model = gtk::StringList::new(&[]);
        let profile_settings_picker =
            gtk::DropDown::new(Some(profile_settings_model.clone()), gtk::Expression::NONE);
        let profile_application = Entry::builder()
            .placeholder_text("Window class or executable")
            .width_chars(16)
            .hexpand(true)
            .build();
        let profile_application_apply = crate::ui::button("document-save-symbolic", "Save changes");
        profile_application_apply.add_css_class("suggested-action");
        let profile_application_status = Label::new(None);
        profile_application_status.add_css_class("profile-note");
        profile_application_status.set_wrap(true);
        profile_application_status.set_max_width_chars(34);
        profile_application_status.set_xalign(0.0);
        let profile_returns = gtk::CheckButton::new();
        let profile_returns_text = Label::new(Some(RETURN_OPTION_LABEL));
        profile_returns_text.set_wrap(true);
        profile_returns_text.set_max_width_chars(30);
        profile_returns_text.set_xalign(0.0);
        profile_returns.set_child(Some(&profile_returns_text));
        profile_returns.set_sensitive(false);
        profile_returns.set_tooltip_text(Some(
            "Needs an application above. While that application has focus this profile is shown; when focus moves to something that matches no profile, the profile that was shown before comes back instead of Base.",
        ));
        let obs_panel = gtk::Expander::new(Some("OBS settings"));
        let fields = GtkBox::new(Orientation::Vertical, 8);
        fields.append(&crate::ui::helper(
            "Enable the WebSocket server in OBS under Tools, then enter its local address and password.",
        ));
        let config = ObsConfig::default();
        let endpoint = Entry::builder()
            .text(&config.endpoint)
            .hexpand(true)
            .width_chars(16)
            .build();
        let password = Entry::builder()
            .visibility(false)
            .hexpand(true)
            .width_chars(16)
            .build();
        fields.append(&crate::labeled("Local WebSocket endpoint", &endpoint));
        fields.append(&crate::labeled("Password", &password));
        let buttons = GtkBox::new(Orientation::Horizontal, 8);
        let obs_save = crate::ui::button("document-save-symbolic", "Save settings");
        obs_save.add_css_class("suggested-action");
        let obs_test = crate::ui::button("network-transmit-receive-symbolic", "Test connection");
        buttons.append(&obs_save);
        buttons.append(&obs_test);
        fields.append(&buttons);
        let obs_status = Label::new(Some("Connection tests query state only."));
        obs_status.connect_label_notify(crate::ui::clear_feedback);
        obs_status.set_xalign(0.0);
        obs_status.set_wrap(true);
        obs_status.set_max_width_chars(36);
        obs_status.add_css_class("muted");
        fields.append(&obs_status);
        obs_panel.set_child(Some(&fields));
        let key_hold = Rc::new(RefCell::new(sdeck_plus::key_hold::KeyHoldRecognizer::new(
            layers.borrow().model(),
        )));
        let touch_buttons = Rc::new(RefCell::new(sdeck_plus::layers::TouchButtonPresses::new(
            layers.borrow().model(),
        )));
        // The source dropdowns read this session's OBS settings.
        ui.info_obs.set_root(layers.borrow().root().to_owned());
        ui.feature_editor
            .obs_source()
            .set_root(layers.borrow().root().to_owned());
        let runtime = Self {
            layers,
            organization: Rc::new(RefCell::new(Some(organization))),
            ui,
            artwork,
            output,
            updating,
            swapping: Rc::default(),
            key_swap_pending: Rc::new(Cell::new(false)),
            key_swap_deferred_persist: Rc::new(Cell::new(false)),
            pending_saves: Rc::default(),
            recovery: Rc::default(),
            disk_behind: Rc::default(),
            next_save: Rc::new(Cell::new(0)),
            key_swap_root: Rc::new(RefCell::new(glib::WeakRef::new())),
            preview: Rc::new(RefCell::new(std::rc::Weak::new())),
            configuration_operation: Rc::new(Cell::new(None)),
            configuration_root: Rc::new(RefCell::new(glib::WeakRef::new())),
            indicator,
            status,
            timer_status,
            key_hold,
            touch_buttons,
            key_epoch: Instant::now(),
            #[cfg(test)]
            key_skew: Rc::default(),
            key_generation: Rc::new(Cell::new(0)),
            timer: Rc::new(RefCell::new(None)),
            timer_sound: Rc::new(RefCell::new(timer_sound::TimerSound::default())),
            page_return: Rc::new(RefCell::new(None)),
            multi: Rc::default(),
            meter_timer: Rc::default(),
            volume_timer: Rc::default(),
            info_watch: Rc::new(RefCell::new(None)),
            brightness: Rc::new(Cell::new(100)),
            sleeping: Rc::new(Cell::new(false)),
            device: Rc::new(RefCell::new(None)),
            events: Rc::new(RefCell::new(None)),
            plugins: Rc::new(RefCell::new(None)),
            page_controls,
            touchscreen_controls: touchscreen::TouchscreenControls::new(),
            section_controls: sections::SectionControls::new(),
            organization_management,
            profile_editor: Rc::new(RefCell::new(None)),
            profile_tabs,
            profile_pages: Rc::new(RefCell::new(Vec::new())),
            profile_content: Rc::new(RefCell::new(None)),
            profile_memory: Rc::new(RefCell::new(std::collections::BTreeMap::new())),
            legacy_picker,
            profile_settings_model,
            profile_settings_picker,
            profile_application,
            profile_application_apply,
            profile_application_status,
            profile_returns,
            focus_memory: Rc::default(),
            focused_application: Rc::new(RefCell::new(None)),
            focus_received: Rc::new(Cell::new(false)),
            manual_profile: Rc::new(Cell::new(false)),
            obs_panel,
            endpoint,
            password,
            obs_save,
            obs_test,
            obs_status,
            obs_valid: Rc::new(Cell::new(true)),
        };
        runtime.page_controls.bind(&runtime);
        runtime.touchscreen_controls.bind(&runtime);
        runtime.section_controls.bind(&runtime);
        let callback = runtime.clone();
        runtime
            .profile_tabs
            .connect_switch_page(move |_, _, index| {
                if callback.updating.get() {
                    return;
                }
                let profile = callback
                    .profile_pages
                    .borrow()
                    .get(index as usize)
                    .map(|(name, _)| name.clone());
                if let Some(profile) = profile {
                    callback.manual_profile.set(true);
                    callback.focus_memory.borrow_mut().user_chose_a_profile();
                    callback.select_profile(&profile);
                }
            });
        runtime.organization_management.append(&crate::labeled(
            "Profile to edit",
            &runtime.profile_settings_picker,
        ));
        let application_row = crate::labeled(
            "Auto-switch application (optional)",
            &runtime.profile_application,
        );
        crate::ui::field_help(&application_row, "Automatic switching help",
            "Enter a window class or executable, such as kitty or firefox. This profile is selected when that application has focus; it does not launch the application. Leave empty for manual selection. All profile tabs stay visible. Base is always available and cannot have an application rule.");
        runtime.organization_management.append(&application_row);
        runtime
            .organization_management
            .append(&runtime.profile_returns);
        let callback = runtime.clone();
        runtime
            .profile_returns
            .connect_toggled(move |_| callback.refresh_save_state());
        runtime
            .organization_management
            .append(&runtime.profile_application_status);
        // Save changes sits in the dialog's action row. Deleting a profile is the rail row's
        // Delete icon (with its confirmation), so the form carries no second path to it.
        let callback = runtime.clone();
        runtime
            .profile_settings_picker
            .connect_selected_notify(move |_| {
                if !callback.updating.get() {
                    callback.refresh_application_editor();
                }
            });
        let callback = runtime.clone();
        runtime
            .profile_application_apply
            .connect_clicked(move |_| callback.save_profile_application());
        let callback = runtime.clone();
        runtime
            .profile_application
            .connect_activate(move |_| callback.save_profile_application());
        let callback = runtime.clone();
        runtime
            .profile_application
            .connect_changed(move |_| callback.refresh_save_state());
        let callback = runtime.clone();
        runtime
            .obs_save
            .connect_clicked(move |_| callback.submit_obs(false));
        let callback = runtime.clone();
        runtime
            .obs_test
            .connect_clicked(move |_| callback.submit_obs(true));
        let host = runtime.clone();
        crate::plugin_ui::presets::attach(&runtime.ui, &runtime, move |edit| {
            host.change_organization(edit)
        });
        runtime.ui.autosave.attach(&runtime);
        runtime.refresh_indicator();
        runtime
    }

    /// The session's stores.
    pub(crate) fn layers(&self) -> &Rc<RefCell<LayerStore>> {
        &self.layers
    }

    /// The session's editor.
    pub(crate) fn ui(&self) -> &BindingUi {
        &self.ui
    }

    pub(crate) fn artwork(&self) -> &ArtworkUi {
        &self.artwork
    }

    /// Save the edit typed into the Inspector and not saved yet, to the control it was typed
    /// for. Everything that reads or replaces the stores calls this first (see `autosave`).
    pub(crate) fn flush_autosave(&self) -> crate::autosave::Flush {
        self.ui.autosave.flush()
    }

    /// [`Self::flush_autosave`] for a change nobody made by hand (the focused application
    /// picked another profile): saving the edit is not the user choosing a profile, so it must
    /// not turn the profile into the user's own choice, as a Save never did before the change.
    fn flush_autosave_for_focus(&self) {
        let manual = self.manual_profile.get();
        self.flush_autosave();
        self.manual_profile.set(manual);
    }

    pub(crate) fn controls(&self) -> &GtkBox {
        &self.page_controls.root
    }

    /// Flat previous/next/parent buttons that lead the page breadcrumb.
    pub(crate) fn page_navigation(&self) -> &GtkBox {
        &self.page_controls.navigation_group
    }

    #[cfg(test)]
    pub(crate) fn folder_menu(&self) -> &gtk::MenuButton {
        &self.page_controls.folder_menu
    }

    pub(crate) fn management(&self) -> &GtkBox {
        &self.organization_management
    }

    /// The Edit profile dialog's primary action, shown in the dialog's action row.
    pub(crate) fn profile_save_button(&self) -> &Button {
        &self.profile_application_apply
    }

    pub(crate) fn profile_tabs(&self) -> &gtk::Notebook {
        &self.profile_tabs
    }

    pub(crate) fn attach_profile_content(&self, content: &GtkBox) {
        *self.profile_content.borrow_mut() = Some(content.clone());
        self.refresh_profiles();
    }

    fn select_profile(&self, profile: &str) {
        let key = {
            let organization = self.organization.borrow();
            let Some(organization) = organization.as_ref() else {
                return;
            };
            self.profile_memory
                .borrow()
                .get(profile)
                .filter(|key| {
                    self.layers.borrow().layers().contains_key(*key)
                        && organization.profile_for_key(key) == profile
                })
                .cloned()
                .or_else(|| organization.profile_key(profile))
        };
        let Some(key) = key else {
            return;
        };
        self.cancel_key_holds();
        if !self.layers.borrow_mut().select(&key) {
            self.report("Could not select profile: its page is unavailable.", true);
            return;
        }
        self.refresh_selection();
        self.persist(self.layers.borrow().clone());
    }

    fn refresh_profiles(&self) {
        let (profiles, active) = match self.organization.borrow().as_ref() {
            Some(organization) => (
                organization.profiles(),
                organization.profile_for_key(self.layers.borrow().active()),
            ),
            None => (
                vec![sdeck_plus::layers::DEFAULT_LAYER.to_owned()],
                sdeck_plus::layers::DEFAULT_LAYER.to_owned(),
            ),
        };
        self.legacy_picker
            .set_visible(self.organization.borrow().is_none());
        self.profile_tabs
            .set_sensitive(self.organization.borrow().is_some());
        self.profile_memory
            .borrow_mut()
            .insert(active.clone(), self.layers.borrow().active().to_owned());
        let content = self.profile_content.borrow().clone();
        let previous = self.updating.replace(true);
        let selected_setting = self
            .profile_settings_picker
            .selected_item()
            .and_then(|item| item.downcast::<gtk::StringObject>().ok())
            .map(|item| item.string().to_string());
        crate::replace_string_list(&self.profile_settings_model, &profiles);
        let setting_index = selected_setting
            .as_ref()
            .and_then(|selected| profiles.iter().position(|name| name == selected))
            .or_else(|| profiles.iter().position(|name| name == &active))
            .unwrap_or(0);
        let settings_changed =
            selected_setting.as_deref() != profiles.get(setting_index).map(String::as_str);
        self.profile_settings_picker
            .set_selected(setting_index as u32);
        let old_names: Vec<_> = self
            .profile_pages
            .borrow()
            .iter()
            .map(|(name, _)| name.clone())
            .collect();
        if old_names != profiles {
            if let Some(content) = &content {
                if let Some(parent) = content
                    .parent()
                    .and_then(|parent| parent.downcast::<GtkBox>().ok())
                {
                    parent.remove(content);
                }
            }
            while self.profile_tabs.n_pages() > 0 {
                self.profile_tabs.remove_page(Some(0));
            }
            self.profile_pages.borrow_mut().clear();
            for profile in profiles {
                let page = GtkBox::new(Orientation::Vertical, 0);
                let row = self.profile_row(&profile);
                self.profile_tabs.append_page(&page, Some(&row));
                self.profile_pages.borrow_mut().push((profile, page));
            }
        }
        let selected = self
            .profile_pages
            .borrow()
            .iter()
            .position(|(name, _)| name == &active)
            .unwrap_or(0);
        let page = self
            .profile_pages
            .borrow()
            .get(selected)
            .map(|(_, page)| page.clone());
        if let (Some(content), Some(page)) = (content, page) {
            if content.parent().as_ref() != Some(page.upcast_ref()) {
                if let Some(parent) = content
                    .parent()
                    .and_then(|parent| parent.downcast::<GtkBox>().ok())
                {
                    parent.remove(&content);
                }
                page.append(&content);
            }
        }
        self.profile_tabs.set_current_page(Some(selected as u32));
        self.updating.set(previous);
        if settings_changed {
            self.refresh_application_editor();
        }
    }

    /// A tab label: the profile name, then small Edit and Delete icons. The icons are buttons
    /// inside the tab, so they take their own clicks while the name still selects the tab.
    fn profile_row(&self, profile: &str) -> GtkBox {
        let row = GtkBox::new(Orientation::Horizontal, 2);
        row.add_css_class("profile-row");
        let label = Label::new(Some(profile));
        label.set_xalign(0.0);
        label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        // GtkNotebook uses the minimum width to size scrollable tabs.
        label.set_width_chars(8);
        label.set_max_width_chars(PROFILE_NAME_MAX_CHARS);
        label.set_tooltip_text(Some(profile));
        row.append(&label);
        let action = |icon: &str, class: &str, caption: String| {
            let button = crate::ui::icon_button(icon, &caption);
            button.set_has_frame(false);
            button.add_css_class("rail-row-action");
            button.add_css_class(class);
            button.set_valign(gtk::Align::Center);
            button
        };
        let edit = action(
            "document-edit-symbolic",
            "profile-row-edit",
            format!("Edit {profile}"),
        );
        let callback = self.clone();
        let name = profile.to_owned();
        edit.connect_clicked(move |_| callback.open_profile_editor(&name));
        row.append(&edit);
        let delete = action(
            "user-trash-symbolic",
            "profile-row-delete",
            format!("Delete {profile}"),
        );
        delete.add_css_class("destructive-action");
        if profile == sdeck_plus::layers::DEFAULT_LAYER {
            // Kept (disabled) so every row's icons line up.
            delete.set_sensitive(false);
            delete.set_tooltip_text(Some("Base cannot be deleted."));
        }
        let callback = self.clone();
        let name = profile.to_owned();
        delete.connect_clicked(move |_| callback.confirm_profile_row_removal(&name));
        row.append(&delete);
        row
    }

    /// The window registers its Edit profile dialog once; the rows' Edit icons present it.
    pub(crate) fn attach_profile_editor(&self, dialog: &gtk::Window) {
        *self.profile_editor.borrow_mut() = Some(dialog.downgrade());
    }

    /// Edit a profile's automatic switching without showing it first: the dialog edits the
    /// profile its picker names, so point the picker at the row's profile.
    fn open_profile_editor(&self, profile: &str) {
        self.edit_profile(profile);
        let dialog = self
            .profile_editor
            .borrow()
            .as_ref()
            .and_then(glib::WeakRef::upgrade);
        if let Some(dialog) = dialog {
            dialog.present();
        }
    }

    fn refresh_application_editor(&self) {
        let profile = self
            .profile_settings_picker
            .selected_item()
            .and_then(|item| item.downcast::<gtk::StringObject>().ok())
            .map(|item| item.string().to_string());
        let organization = self.organization.borrow();
        let editable = profile.as_deref() != Some(sdeck_plus::layers::DEFAULT_LAYER)
            && profile.is_some()
            && organization.is_some();
        self.profile_application.set_sensitive(editable);
        self.profile_settings_picker
            .set_sensitive(organization.is_some());
        let application = profile
            .as_deref()
            .and_then(|profile| organization.as_ref()?.profile_application(profile));
        self.profile_application.set_text(application.unwrap_or(""));
        self.profile_returns
            .set_active(profile.as_deref().zip(organization.as_ref()).is_some_and(
                |(profile, organization)| organization.profile_returns_to_previous(profile),
            ));
        self.refresh_save_state();
        crate::ui::clear_feedback(&self.profile_application_status);
        self.profile_application_status
            .set_text(match (profile.as_deref(), application) {
                (Some(sdeck_plus::layers::DEFAULT_LAYER), _) => {
                    "Base: always available, cannot be deleted."
                }
                (Some(profile), Some(_))
                    if organization.as_ref().is_some_and(|organization| {
                        organization.profile_returns_to_previous(profile)
                    }) =>
                {
                    "Automatic switching enabled; the previous profile returns when focus leaves."
                }
                (_, Some(_)) => "Automatic switching enabled.",
                (_, None) => "Manual selection — no application rule.",
            });
    }

    fn refresh_save_state(&self) {
        let profile = self
            .profile_settings_picker
            .selected_item()
            .and_then(|item| item.downcast::<gtk::StringObject>().ok())
            .map(|item| item.string().to_string());
        let organization = self.organization.borrow();
        let text = self.profile_application.text();
        let has_application = !text.trim().is_empty();
        // The option only exists next to an application rule.
        let returns = has_application && self.profile_returns.is_active();
        let dirty = match (profile.as_deref(), organization.as_ref()) {
            (Some(profile), Some(organization)) if profile != sdeck_plus::layers::DEFAULT_LAYER => {
                self.profile_returns.set_sensitive(has_application);
                text.trim() != organization.profile_application(profile).unwrap_or("")
                    || returns != organization.profile_returns_to_previous(profile)
            }
            _ => {
                self.profile_returns.set_sensitive(false);
                false
            }
        };
        self.profile_application_apply.set_sensitive(dirty);
    }

    fn save_profile_application(&self) {
        let Some(profile) = self
            .profile_settings_picker
            .selected_item()
            .and_then(|item| item.downcast::<gtk::StringObject>().ok())
            .map(|item| item.string().to_string())
        else {
            return;
        };
        let result = {
            let mut organization = self.organization.borrow_mut();
            let Some(organization) = organization.as_mut() else {
                return;
            };
            let text = self.profile_application.text();
            organization
                .set_profile_application(&profile, &text)
                .and_then(|()| {
                    organization.set_profile_returns_to_previous(
                        &profile,
                        !text.trim().is_empty() && self.profile_returns.is_active(),
                    )
                })
        };
        match result {
            Ok(()) => {
                self.save_profile(self.layers.borrow().clone());
                self.refresh_save_state();
            }
            Err(error) => {
                self.profile_application_status.set_text(&error.to_string());
                crate::ui::feedback(&self.profile_application_status, true);
            }
        }
    }

    pub(crate) fn focus_changed(
        &self,
        result: Result<Option<sdeck_plus::app_focus::FocusedApplication>, String>,
    ) {
        let (focus, error) = match result {
            Ok(focus) => (focus, None),
            Err(error) => (None, Some(error)),
        };
        let duplicate =
            self.focus_received.replace(true) && *self.focused_application.borrow() == focus;
        *self.focused_application.borrow_mut() = focus;
        if !duplicate {
            self.reconcile_focus();
            self.refresh_indicator();
        }
        if let Some(error) = error {
            self.report(&format!("Application detection unavailable: {error}"), true);
        }
    }

    fn reconcile_focus(&self) {
        if self.key_swap_pending.get() || self.configuration_operation.get().is_some() {
            return;
        }
        let target = {
            let organization = self.organization.borrow();
            let Some(organization) = organization.as_ref() else {
                return;
            };
            if !organization.has_application_profiles() {
                return;
            }
            let focus = self.focused_application.borrow();
            let current = organization.profile_for_key(self.layers.borrow().active());
            let mut manual = self.manual_profile.get();
            let target = sdeck_plus::focus_profile::profile_for_focus(
                organization,
                &current,
                focus.as_ref(),
                &mut manual,
                &mut self.focus_memory.borrow_mut(),
            );
            self.manual_profile.set(manual);
            target
        };
        let current = self
            .organization
            .borrow()
            .as_ref()
            .map(|organization| organization.profile_for_key(self.layers.borrow().active()));
        if current.as_deref() != Some(target.as_str()) {
            self.flush_autosave_for_focus();
            self.select_profile(&target);
        }
    }

    /// Start (or restart) the information reader on the current root. Dropping
    /// the previous sender ends the previous reader.
    fn start_info_worker(&self) {
        self.info_watch.borrow_mut().take();
        let Some(events) = self.events.borrow().clone() else {
            return;
        };
        let root = self.layers.borrow().root().to_owned();
        self.start_meter_worker(root.clone());
        self.start_volume_worker(root.clone());
        match sdeck_plus::info::spawn_worker(root, events) {
            Ok(sender) => *self.info_watch.borrow_mut() = Some(sender),
            Err(error) => eprintln!("Could not start the information reader: {error}"),
        }
    }

    /// Organization state of the session; `reenable` also turns writes back on
    /// after an earlier session had disabled them.
    fn apply_organization(&self, organization: std::io::Result<Organization>, reenable: bool) {
        match organization {
            Ok(value) => {
                *self.organization.borrow_mut() = Some(value);
                if reenable {
                    self.page_controls.root.set_sensitive(true);
                    self.page_controls.navigation_group.set_sensitive(true);
                    self.page_controls.folders.set_sensitive(true);
                    self.organization_management.set_sensitive(true);
                    if self
                        .status
                        .text()
                        .starts_with("Organization writes disabled")
                    {
                        self.status.set_text("");
                        crate::ui::clear_feedback(&self.status);
                    }
                }
            }
            Err(error) => {
                *self.organization.borrow_mut() = None;
                self.page_controls.root.set_sensitive(false);
                self.page_controls.navigation_group.set_sensitive(false);
                self.page_controls.folders.set_sensitive(false);
                self.organization_management.set_sensitive(false);
                self.status.set_text(&format!("Organization writes disabled: {error}. Repair organization.json; original retained."));
                crate::ui::feedback(&self.status, true);
            }
        }
    }

    fn apply_obs(&self, config: std::io::Result<ObsConfig>) {
        match config {
            Ok(config) => {
                self.obs_valid.set(true);
                self.obs_save.set_sensitive(true);
                self.obs_test.set_sensitive(true);
                self.endpoint.set_text(&config.endpoint);
                self.password.set_text(&config.password);
            }
            Err(error) => {
                self.obs_valid.set(false);
                self.obs_save.set_sensitive(false);
                self.obs_test.set_sensitive(false);
                self.obs_status.set_text(&format!(
                    "OBS settings unavailable: {error}. Repair obs.json; original retained."
                ));
                crate::ui::feedback(&self.obs_status, true);
            }
        }
    }

    /// Connect the session's stores to the device and the information reader.
    /// Running it again replaces the reader; none is leaked.
    pub(crate) fn configure(
        &self,
        organization: std::io::Result<Organization>,
        config: std::io::Result<ObsConfig>,
        device: mpsc::Sender<DeviceAction>,
        events: mpsc::Sender<MonitorEvent>,
    ) {
        *self.device.borrow_mut() = Some(device);
        *self.events.borrow_mut() = Some(events);
        self.start_info_worker();
        self.artwork.update_info(
            InfoSource::Brightness,
            InfoValue::gauge(Glyph::Sun, 100, "100%".into()),
        );
        self.sync_info_from(&self.layers.borrow());
        self.apply_organization(organization, false);
        self.apply_obs(config);
        self.reconcile_focus();
        self.refresh_indicator();
        self.refresh_application_editor();
    }

    /// Starts the session's plugin worker for the loaded plugin root, if there is one.
    pub(crate) fn start_plugins(
        &self,
        events: &mpsc::Sender<MonitorEvent>,
    ) -> std::io::Result<Option<crate::plugin_runtime::PluginWorker>> {
        let Some(root) = self.ui.plugins.root() else {
            return Ok(None);
        };
        let (sender, worker) = crate::plugin_runtime::spawn_for_root(root, events.clone())?;
        *self.plugins.borrow_mut() = Some(sender);
        Ok(Some(worker))
    }

    /// Starts the worker that asks plugins for the values their displays show, and keeps the
    /// artwork's list of display actions and its default images in step with the installed
    /// plugins.
    pub(crate) fn start_plugin_values(
        &self,
        events: &mpsc::Sender<MonitorEvent>,
    ) -> std::io::Result<Option<crate::plugin_runtime::PluginWorker>> {
        let Some(root) = self.ui.plugins.root() else {
            return Ok(None);
        };
        let (sender, worker) = crate::plugin_runtime::spawn_queries_for_root(root, events.clone())?;
        self.artwork.set_plugin_queries(sender);
        let displays = self
            .artwork
            .set_plugin_displays(self.ui.plugins.display_actions());
        let images = self
            .artwork
            .set_plugin_images(self.ui.plugins.action_images());
        let values = self
            .artwork
            .set_plugin_values(self.ui.plugins.value_catalog());
        if displays || images || values {
            self.artwork.refresh(true);
        }
        self.artwork.sync_plugin_refresh_timer();
        let artwork = self.artwork.clone();
        self.ui
            .plugins
            .on_artwork(move |displays, images, catalog| {
                artwork.set_plugin_displays(displays);
                artwork.set_plugin_images(images);
                artwork.set_plugin_values(catalog);
                artwork.sync_plugin_refresh_timer();
                artwork.refresh(true);
                true
            });
        Ok(Some(worker))
    }

    /// Hands a snapshot of the binding to the plugin worker without waiting for it.
    fn submit_plugin(&self, binding: &sdeck_plus::plugins::PluginBinding) {
        self.submit_plugin_turned(binding, None);
    }

    /// [`Self::submit_plugin`] for a dial turn: with the signed ticks the plugin is told.
    fn submit_plugin_turned(
        &self,
        binding: &sdeck_plus::plugins::PluginBinding,
        ticks: Option<i8>,
    ) {
        use crate::plugin_runtime::Rejected;
        let name = format!("{}/{}", binding.plugin_id, binding.action_id);
        let result = self.plugins.borrow().as_ref().map(|sender| match ticks {
            Some(ticks) => sender.submit_turn(binding, ticks),
            None => sender.submit(binding),
        });
        match result {
            Some(Ok(id)) => self
                .status
                .set_text(&format!("Plugin {name} queued ({id}).")),
            Some(Err(rejected)) => self.report(&multi::plugin_rejection(&name, rejected), true),
            None => self.report(&multi::plugin_rejection(&name, Rejected::Stopped), true),
        }
    }

    pub(crate) fn organization_available(&self) -> bool {
        self.organization.borrow().is_some()
    }

    fn submit(&self, command: LayerCommand) -> bool {
        match self.send_command(command) {
            Ok(()) => true,
            Err(error) => {
                self.report(&error, true);
                false
            }
        }
    }

    fn send_command(&self, command: LayerCommand) -> Result<(), String> {
        self.output
            .send(command)
            .map_err(|error| format!("Action worker unavailable: {error}"))
    }

    /// Tell the reader which sources any binding currently shows.
    pub(crate) fn sync_info_from(&self, store: &LayerStore) {
        let sources = store
            .info_sources()
            .into_iter()
            .filter(|source| source.is_polled())
            .collect();
        if let Some(sender) = self.info_watch.borrow().as_ref() {
            if sender.send(sources).is_err() {
                eprintln!("The information reader stopped.");
            }
        }
    }

    fn track_brightness(&self, action: &DeviceAction) {
        match action {
            DeviceAction::Brightness(value) => self.brightness.set(*value),
            DeviceAction::AdjustBrightness(step) => self
                .brightness
                .set(self.brightness.get().saturating_add_signed(*step).min(100)),
            DeviceAction::Sleep => self.sleeping.set(true),
            DeviceAction::Wake => self.sleeping.set(false),
        }
        self.artwork
            .update_info(InfoSource::Brightness, self.brightness_value());
    }

    fn brightness_value(&self) -> InfoValue {
        let level = self.brightness.get();
        if self.sleeping.get() {
            InfoValue {
                inactive: true,
                ..InfoValue::gauge(Glyph::Sun, 0, "OFF".into())
            }
        } else {
            InfoValue::gauge(Glyph::Sun, level, format!("{level}%"))
        }
    }

    pub(crate) fn persist(&self, store: LayerStore) {
        self.persist_as(store, LayerCommand::Persist);
    }

    /// [`Self::persist`] with the command the worker saves `store` with;
    /// whether it was queued (an import replaces the stores instead, and a
    /// key swap defers the save to a plain [`Self::persist`]).
    fn persist_as(
        &self,
        store: LayerStore,
        command: impl FnOnce(LayerStore, Option<Organization>) -> LayerCommand,
    ) -> bool {
        if self.configuration_operation.get() == Some(configuration::Operation::Import) {
            return false;
        }
        self.sync_info_from(&store);
        if self.key_swap_pending.get() {
            self.key_swap_deferred_persist.set(true);
            return false;
        }
        self.persist_with_feedback(store, command)
    }

    pub(crate) fn save_profile(&self, store: LayerStore) {
        self.sync_info_from(&store);
        self.manual_profile.set(true);
        if self.persist_with_feedback(store, LayerCommand::SaveProfile) {
            self.report_profile_save("Saving profile…", false);
        } else {
            self.report_profile_save("Could not save profile: action worker unavailable.", true);
        }
    }

    pub(crate) fn edit_profile(&self, profile: &str) {
        crate::select_string(
            &self.profile_settings_model,
            &self.profile_settings_picker,
            profile,
        );
    }

    pub(crate) fn report_profile_save(&self, message: &str, failed: bool) {
        self.profile_application_status.set_text(message);
        crate::ui::feedback(&self.profile_application_status, failed);
        self.report(message, failed);
    }

    fn persist_with_feedback(
        &self,
        store: LayerStore,
        command: impl FnOnce(LayerStore, Option<Organization>) -> LayerCommand,
    ) -> bool {
        // The organization follows the store only once the write is queued.
        let metadata = self.organization.borrow().clone().map(|mut organization| {
            organization.sync(&store);
            organization
        });
        let submitted = self.submit(command(store, metadata.clone()));
        if submitted {
            *self.organization.borrow_mut() = metadata;
            self.overtake_closing();
        }
        self.refresh_indicator();
        submitted
    }

    #[cfg(test)]
    pub(crate) fn organization_snapshot(&self) -> Organization {
        self.organization.borrow().clone().expect("organization")
    }

    pub(crate) fn refresh_indicator(&self) {
        match self.organization.borrow().as_ref() {
            Some(organization) => {
                let info = organization.current(&self.layers.borrow());
                self.page_controls.refresh(
                    organization,
                    &self.layers.borrow(),
                    self.artwork.store.borrow().is_some(),
                );
                self.indicator.set_text(&format!(
                    "{}  ·  Page {} of {}",
                    info.label, info.page, info.page_count
                ));
                self.indicator.set_tooltip_text(Some(&info.label));
            }
            None => {
                self.indicator
                    .set_text("Organization unavailable · page bindings remain editable");
            }
        }
        self.refresh_profiles();
        self.refresh_touchscreen_controls();
        self.refresh_section_controls();
    }

    fn refresh_selection(&self) {
        self.refresh_selection_for(true);
    }

    /// Reload the editor and preview; `send_artwork` also pushes the pictures
    /// to the device.
    fn refresh_selection_for(&self, send_artwork: bool) {
        let names = self.layers.borrow().names();
        self.updating.set(true);
        crate::replace_string_list(&self.ui.layer_model, &names);
        self.ui.refresh_layer_targets(&names);
        let selected = crate::layer_index(&self.layers, self.layers.borrow().active());
        self.ui.layer_picker.set_selected(selected);
        self.updating.set(false);
        self.ui.load_selected_binding(&self.layers);
        self.ui.refresh_summaries(&self.layers);
        self.artwork.refresh_with(false, send_artwork);
        self.refresh_indicator();
    }

    fn navigate(&self, action: &NavigationAction) {
        match self.try_navigate(action) {
            Ok(true) => self
                .status
                .set_text(&format!("Selected {}", self.indicator.text())),
            Ok(false) => self
                .status
                .set_text("No matching page or folder in this view."),
            Err(error) => self.report(&error, true),
        }
    }

    /// Moves to the page or folder `action` names; `Ok(false)` when this view has none.
    fn try_navigate(&self, action: &NavigationAction) -> Result<bool, String> {
        self.cancel_key_holds();
        let result = {
            let mut organization = self.organization.borrow_mut();
            let Some(organization) = organization.as_mut() else {
                return Err("Organization navigation is unavailable.".into());
            };
            organization.navigate(&mut self.layers.borrow_mut(), action)
        };
        match result {
            Ok(true) => {
                self.refresh_selection();
                self.persist(self.layers.borrow().clone());
                Ok(true)
            }
            Ok(false) => Ok(false),
            Err(error) => Err(format!("Navigation failed: {error}")),
        }
    }

    fn switch_layer(&self, target: &str) -> Result<(), String> {
        self.cancel_key_holds();
        if self.layers.borrow_mut().apply_switch(target) {
            self.refresh_selection();
            self.persist(self.layers.borrow().clone());
            Ok(())
        } else {
            Err("Destination profile or page is unavailable.".into())
        }
    }

    fn emit(&self, name: String) -> Result<(), String> {
        match self.events.borrow().as_ref() {
            Some(output) => output
                .send(MonitorEvent::AppEvent { name })
                .map_err(|error| format!("Event delivery failed: {error}")),
            None => Err("Application event output is unavailable.".into()),
        }
    }

    fn send_device(&self, action: DeviceAction) -> Result<(), String> {
        match self.device.borrow().as_ref() {
            Some(output) => output
                .send(action.clone())
                .map_err(|error| format!("Device action unavailable: {error}"))?,
            None => return Err("Device output is unavailable.".into()),
        }
        self.track_brightness(&action);
        Ok(())
    }

    /// Time on the monotonic key clock.
    pub(crate) fn key_now(&self) -> Duration {
        #[cfg(test)]
        return self.key_epoch.elapsed() + self.key_skew.get();
        #[cfg(not(test))]
        self.key_epoch.elapsed()
    }

    #[cfg(test)]
    pub(crate) fn advance_key_clock(&self, by: Duration) {
        self.key_skew.set(self.key_skew.get() + by);
    }

    pub(crate) fn execute_input(&self, event: &sdeck_plus::protocol::Event) {
        if self.configuration_operation.get() == Some(configuration::Operation::Import) {
            return;
        }
        if let sdeck_plus::protocol::Event::Key { index, pressed } = event {
            // A touch button (an index after the keys) runs its own binding once
            // per touch, when the touch starts; it has no hold.
            if self
                .layers
                .borrow()
                .model()
                .touch_button_at(*index)
                .is_some()
            {
                let started = self.touch_buttons.borrow_mut().update(*index, *pressed);
                if started.is_some() {
                    if let Some((identity, action, page_return)) =
                        crate::matching_binding(&self.layers, event)
                    {
                        self.execute_with_return(identity, action, page_return);
                    }
                }
                return;
            }
            let dispatches = self.key_hold.borrow_mut().update(
                &self.layers.borrow(),
                *index,
                *pressed,
                self.key_now(),
            );
            self.dispatch_keys(dispatches);
            return;
        }
        if let Some((identity, action, page_return)) = crate::matching_binding(&self.layers, event)
        {
            match *event {
                sdeck_plus::protocol::Event::Rotation { ticks, .. } => {
                    self.execute_turn(identity, action, page_return, ticks);
                }
                _ => self.execute_with_return(identity, action, page_return),
            }
        }
    }

    /// Runs the binding of a dial turn of `ticks` (negative: counterclockwise). The actions
    /// that care how far the dial went are told: an OBS volume step moves by its step once per
    /// tick, a plugin receives the direction and the ticks. Every other action runs once, as
    /// it always did.
    fn execute_turn(
        &self,
        identity: String,
        action: Action,
        page_return: Option<PageReturn>,
        ticks: i8,
    ) {
        let told = match &action {
            Action::Feature(FeatureAction::Obs(obs)) => {
                obs.volume_turn(ticks).map(|(input, delta)| {
                    self.turn_obs_volume(input, delta);
                })
            }
            Action::Feature(FeatureAction::Plugin(binding)) => {
                self.submit_plugin_turned(binding, Some(ticks));
                Some(())
            }
            _ => None,
        };
        match told {
            Some(()) => {
                if let Some(value) = page_return {
                    self.schedule_page_return(value);
                }
            }
            None => self.execute_with_return(identity, action, page_return),
        }
    }

    /// Queues a change of an OBS source's volume for the action worker, which adds up the turns
    /// that arrive together. Nothing is reported per tick; a failure is.
    fn turn_obs_volume(&self, input: &str, delta_db: f64) {
        if !self.obs_valid.get() {
            self.report("OBS settings are unavailable.", true);
            return;
        }
        self.submit(LayerCommand::ObsVolumeTurn {
            input: input.to_owned(),
            delta_db,
        });
    }

    pub(crate) fn execute(&self, binding_id: String, action: Action) {
        if self.configuration_operation.get() == Some(configuration::Operation::Import) {
            return;
        }
        match action {
            Action::None => {}
            Action::SwitchLayer(target) => {
                if let Err(error) = self.switch_layer(&target) {
                    self.report(&error, true);
                }
            }
            Action::Emit(name) => {
                if let Err(error) = self.emit(name) {
                    self.report(&error, true);
                }
            }
            Action::Feature(feature) => match feature {
                FeatureAction::Navigation(action) => self.navigate(&action),
                FeatureAction::Touchscreen(action) => self.navigate_touchscreen(action),
                FeatureAction::Device(action) => match self.send_device(action) {
                    Ok(()) => self.status.set_text("Device action queued."),
                    Err(error) => self.report(&error, true),
                },
                FeatureAction::Timer { seconds } => self.start_timer(seconds),
                FeatureAction::CancelTimer => {
                    self.cancel_timer();
                    self.timer_status.set_text("Timer cancelled.");
                }
                FeatureAction::Desktop(action) => {
                    if self.submit(LayerCommand::Execute {
                        binding_id,
                        action: Action::Feature(FeatureAction::Desktop(action)),
                    }) {
                        self.status.set_text("Desktop action queued.");
                    }
                }
                FeatureAction::Plugin(binding) => self.submit_plugin(&binding),
                FeatureAction::Multi { steps } => self.start_multi(binding_id, steps, None),
                FeatureAction::Obs(action) => {
                    if !self.obs_valid.get() {
                        self.report("OBS settings are unavailable.", true);
                        return;
                    }
                    if self.submit(LayerCommand::Execute {
                        binding_id,
                        action: Action::Feature(FeatureAction::Obs(action)),
                    }) {
                        self.status.set_text("OBS action queued.");
                    }
                }
            },
            Action::Launch { .. }
            | Action::Command(_)
            | Action::KeyPress { .. }
            | Action::Shortcut { .. } => {
                if self.submit(LayerCommand::Execute { binding_id, action }) {
                    self.status.set_text("Action queued.");
                }
            }
        }
    }

    /// Run `action`, then move once to the configured page after its delay.
    /// The destination is the exact page chosen in the editor.
    pub(crate) fn execute_with_return(
        &self,
        binding_id: String,
        action: Action,
        page_return: Option<PageReturn>,
    ) {
        if action == Action::None
            || self.configuration_operation.get() == Some(configuration::Operation::Import)
            || (matches!(&action, Action::Feature(FeatureAction::Timer { .. }))
                && self.timer.borrow().is_some())
        {
            return;
        }
        if let Action::Feature(FeatureAction::Multi { steps }) = action {
            // A sequence starts its page return after its last step succeeded.
            self.start_multi(binding_id, steps, page_return);
            return;
        }
        self.execute(binding_id, action);
        if let Some(value) = page_return {
            self.schedule_page_return(value);
        }
    }

    fn schedule_page_return(&self, value: PageReturn) {
        if self.layers.borrow().layers().contains_key(&value.layer) {
            self.arm_page_return(value);
        } else {
            self.report("The return page no longer exists.", true);
        }
    }

    fn arm_page_return(&self, value: PageReturn) {
        if let Some(source) = self.page_return.borrow_mut().take() {
            source.remove();
        }
        let runtime = self.clone();
        *self.page_return.borrow_mut() = Some(glib::timeout_add_local_once(
            Duration::from_secs(u64::from(value.seconds)),
            move || {
                runtime.page_return.borrow_mut().take();
                runtime.cancel_key_holds();
                if runtime.layers.borrow_mut().select(&value.layer) {
                    runtime.manual_profile.set(true);
                    runtime.refresh_selection();
                    runtime.persist(runtime.layers.borrow().clone());
                    runtime.report(&format!("Returned to {}.", value.layer), false);
                } else {
                    runtime.report("Return page is no longer available.", true);
                }
            },
        ));
    }

    #[cfg(test)]
    pub(crate) fn set_timer_sound_for_test(
        &self,
        launcher: gtk::gio::SubprocessLauncher,
        argv: Vec<std::ffi::OsString>,
    ) {
        *self.timer_sound.borrow_mut() = timer_sound::TimerSound::for_test(launcher, argv);
    }

    fn start_timer(&self, seconds: u32) {
        if self.timer.borrow().is_some() {
            return;
        }
        self.cancel_countdown();
        let deadline = Instant::now() + Duration::from_secs(u64::from(seconds));
        self.timer_status
            .set_text(&format!("Timer: {seconds}s remaining"));
        self.timer_status.set_visible(true);
        let status = self.timer_status.clone();
        let source = self.timer.clone();
        let sound = self.timer_sound.clone();
        let artwork = self.artwork.clone();
        let mut last_seconds = u64::from(seconds);
        *self.timer.borrow_mut() = Some(glib::timeout_add_local(
            Duration::from_millis(250),
            move || {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    // The returning Break removes the source; do not remove it twice.
                    source.borrow_mut().take();
                    artwork.clear_countdown();
                    status.set_text("Timer complete.");
                    crate::ui::feedback(&status, false);
                    let bell = status.downgrade();
                    sound.borrow().play(move |success| {
                        if !success {
                            if let Some(status) = bell.upgrade() {
                                status.error_bell();
                            }
                        }
                    });
                    if let Some(app) = status
                        .root()
                        .and_downcast::<gtk::Window>()
                        .and_then(|window| window.application())
                    {
                        let notification = gtk::gio::Notification::new("Timer complete");
                        notification
                            .set_body(Some(&format!("Your {seconds}-second timer has finished.")));
                        app.send_notification(Some("timer-complete"), &notification);
                    }
                    glib::ControlFlow::Break
                } else {
                    let seconds = remaining.as_secs() + u64::from(remaining.subsec_nanos() != 0);
                    if seconds != last_seconds {
                        last_seconds = seconds;
                        status.set_text(&format!("Timer: {seconds}s remaining"));
                        artwork.update_countdown(seconds);
                    }
                    glib::ControlFlow::Continue
                }
            },
        ));
    }

    fn cancel_countdown(&self) {
        if let Some(source) = self.timer.borrow_mut().take() {
            source.remove();
        }
        self.artwork.clear_countdown();
    }

    /// Cancels the countdown and any pending page return.
    pub(crate) fn cancel_timer(&self) {
        self.cancel_countdown();
        if let Some(source) = self.page_return.borrow_mut().take() {
            source.remove();
        }
    }

    #[cfg(test)]
    pub(crate) fn page_return_active(&self) -> bool {
        self.page_return.borrow().is_some()
    }

    #[cfg(test)]
    pub(crate) fn timer_active(&self) -> bool {
        self.timer.borrow().is_some()
    }

    fn submit_obs(&self, probe: bool) {
        if !self.obs_valid.get() {
            return;
        }
        let config = ObsConfig {
            endpoint: self.endpoint.text().to_string(),
            password: self.password.text().to_string(),
        };
        if let Err(error) = config.validate() {
            self.obs_status.set_text(&error.to_string());
            crate::ui::feedback(&self.obs_status, true);
            return;
        }
        let command = if probe {
            LayerCommand::ObsProbe(config)
        } else {
            LayerCommand::ObsSave(config)
        };
        if self.submit(command) {
            self.obs_status.set_text(if probe {
                "Testing connection…"
            } else {
                "Saving settings…"
            });
        }
    }

    pub(crate) fn report(&self, message: &str, failed: bool) {
        self.status.set_text(message);
        crate::ui::feedback(&self.status, failed);
        if message.starts_with("OBS") {
            self.obs_status.set_text(message);
            crate::ui::feedback(&self.obs_status, failed);
        }
        // New or tested connection settings: list OBS's sources again now.
        if !failed
            && (message.starts_with("OBS settings saved") || message.starts_with("OBS connected"))
        {
            self.ui.info_obs.refresh();
            self.ui.feature_editor.obs_source().refresh();
        }
    }
}
