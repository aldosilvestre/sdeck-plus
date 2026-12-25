//! GTK-thread organization and timers; blocking adapters use the serial worker.
use crate::{ArtworkUi, BindingUi, LayerCommand};
use gtk::{glib, prelude::*, Box as GtkBox, Button, Label, Orientation};
use sdeck_plus::{
    device_control::DeviceAction,
    event_api::MonitorEvent,
    features::FeatureAction,
    info::{Glyph, InfoSource, InfoValue},
    layers::{Action, LayerStore, PageReturn},
    obs::ObsConfig,
    organization::{NavigationAction, Organization, PageNames},
};

/// How long the connection a dial turns OBS volumes over is kept after its last turn.
const DIAL_IDLE: Duration = Duration::from_secs(10);
use std::{
    cell::{Cell, OnceCell, RefCell},
    path::{Path, PathBuf},
    rc::Rc,
    sync::mpsc,
    time::{Duration, Instant},
};

mod binding_save;
mod configuration;
mod folder_panel;
mod folders;
mod footer;
mod key_hold;
mod key_swap;
mod model_session;
mod multi;
mod obs_meters;
pub(crate) mod obs_sources;
mod obs_volumes;
mod obs_watch;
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
use page_controls::Navigation;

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
                let shown = store.clone();
                let result = persist_noting(store, organization.as_ref(), &mut disk)
                    .map_err(|error| error.to_string());
                let (on_disk, unwritten) = match (&result, &disk.written) {
                    (Err(_), Some(written)) => (
                        controls
                            .iter()
                            .filter_map(|(layer, control, number)| {
                                written.snapshot_control(layer, *control, *number).ok()
                            })
                            .collect(),
                        Some(unwritten_changes(
                            written,
                            &shown,
                            organization.as_ref(),
                            &controls,
                        )),
                    ),
                    _ => (Vec::new(), None),
                };
                Some(MonitorEvent::Reconciled {
                    result,
                    on_disk,
                    unwritten,
                })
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
                        name: crate::studio::obs_settings::connected_sentence(&status),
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

/// What `shown` and `organization` hold that the files do not, in words: what refused writes
/// left only in the window. `written` is what layers.conf holds. The controls in `tracked` are
/// left out: the window puts them back as the file holds them.
fn unwritten_changes(
    written: &LayerStore,
    shown: &LayerStore,
    organization: Option<&Organization>,
    tracked: &[(String, sdeck_plus::binding_editor::ControlKind, u8)],
) -> Vec<String> {
    let merges = |store: &LayerStore| -> std::collections::BTreeMap<String, _> {
        store
            .configurations()
            .map(|data| (data.name.clone(), data.merged.clone()))
            .collect()
    };
    let (before, now) = (merges(written), merges(shown));
    // A page is named behind its profile and folders, or two new profiles would read alike: a
    // new one as the window knows it, a removed one as the files do. Without an organization a
    // page reads as its layer key.
    let new_names = organization
        .map(Organization::page_names)
        .unwrap_or_default();
    let old_names = organization
        .and_then(|_| Organization::open_at(shown.root(), written).ok())
        .map(|held| held.page_names())
        .unwrap_or_default();
    let mut lost = Vec::new();
    for (name, merged) in &now {
        match before.get(name) {
            None if shown.layers().contains_key(name) => {
                let page = new_names.label(name);
                lost.push(format!("the new page \u{201c}{page}\u{201d}"));
            }
            None => lost.push("a new touch page".into()),
            Some(earlier) if earlier != merged => lost.push("the merged touch sections".into()),
            Some(_) => {}
        }
    }
    for name in before.keys().filter(|name| !now.contains_key(*name)) {
        lost.push(if written.layers().contains_key(name) {
            let page = old_names.label(name);
            format!("the removal of page \u{201c}{page}\u{201d}")
        } else {
            "the removal of a touch page".into()
        });
    }
    for edit in written.changed_controls(shown) {
        let (owner, control, number) = (
            edit.after.owner(),
            edit.after.control(),
            edit.after.number(),
        );
        let put_back = tracked.iter().any(|(layer, kind, index)| {
            (*kind, *index) == (control, number)
                && shown
                    .snapshot_control(layer, control, number)
                    .is_ok_and(|snapshot| snapshot.owner() == owner)
        });
        if !put_back {
            lost.push(format!(
                "your change of {}",
                binding_save::control_label(control, number)
            ));
        }
    }
    // What the profile file holds, read as the app would read it beside what is shown.
    if let Some(organization) = organization {
        let held = Organization::open_at(shown.root(), shown);
        if !held.is_ok_and(|held| held.holds_the_same(organization)) {
            lost.push("profile and folder settings".into());
        }
    }
    lost.dedup();
    lost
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
    /// What closing the window now could lose.
    at_risk: Rc<RefCell<binding_save::AtRisk>>,
    next_save: Rc<Cell<u64>>,
    key_swap_root: Rc<RefCell<glib::WeakRef<gtk::Widget>>>,
    /// The preview of the shown model; weak, because the preview's own
    /// connections hold this runtime.
    preview: Rc<RefCell<std::rc::Weak<crate::preview::PreviewView>>>,
    configuration_operation: Rc<Cell<Option<configuration::Operation>>>,
    /// Set for good when an import's files cannot be read back.
    restart_needed: Rc<Cell<bool>>,
    configuration_root: Rc<RefCell<glib::WeakRef<gtk::Widget>>>,
    /// Says why that root does not respond while a configuration moves.
    configuration_banner: crate::ui::overlay::Note,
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
    touchscreen_controls: touchscreen::TouchscreenControls,
    /// Merge with next and Split for the selected touch section.
    section_controls: sections::SectionControls,
    /// The sidebar, the breadcrumb, the empty page guide and their popovers.
    navigation: Rc<OnceCell<Navigation>>,
    profile_memory: Rc<RefCell<std::collections::BTreeMap<String, String>>>,
    focus_memory: Rc<RefCell<sdeck_plus::focus_profile::FocusMemory>>,
    focused_application: Rc<RefCell<Option<sdeck_plus::app_focus::FocusedApplication>>>,
    focus_received: Rc<Cell<bool>>,
    manual_profile: Rc<Cell<bool>>,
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
            at_risk: Rc::default(),
            next_save: Rc::new(Cell::new(0)),
            key_swap_root: Rc::new(RefCell::new(glib::WeakRef::new())),
            preview: Rc::new(RefCell::new(std::rc::Weak::new())),
            configuration_operation: Rc::new(Cell::new(None)),
            restart_needed: Rc::default(),
            configuration_root: Rc::new(RefCell::new(glib::WeakRef::new())),
            configuration_banner: configuration::busy_banner(),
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
            touchscreen_controls: touchscreen::TouchscreenControls::new(),
            section_controls: sections::SectionControls::new(),
            navigation: Rc::default(),
            profile_memory: Rc::new(RefCell::new(std::collections::BTreeMap::new())),
            focus_memory: Rc::default(),
            focused_application: Rc::new(RefCell::new(None)),
            focus_received: Rc::new(Cell::new(false)),
            manual_profile: Rc::new(Cell::new(false)),
            obs_valid: Rc::new(Cell::new(true)),
        };
        let _ = runtime.navigation.set(Navigation::new(&runtime));
        runtime.touchscreen_controls.bind(&runtime);
        runtime.section_controls.bind(&runtime);
        let host = runtime.clone();
        crate::plugin_ui::presets::attach(&runtime.ui, &runtime, move |edit| {
            host.change_organization(edit)
        });
        let host = runtime.clone();
        runtime.artwork.info.borrow_mut().repainted =
            Some(Rc::new(move || host.schedule_navigation_refresh()));
        let host = runtime.clone();
        runtime.ui.plugins.on_change(move || {
            host.schedule_plugins_refresh();
            true
        });
        runtime.refresh_plugins();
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

    /// Save the edit typed into the step panel and not saved yet, to the control it was typed
    /// for. Everything that reads or replaces the stores calls this first (see `autosave`).
    pub(crate) fn flush_autosave(&self) -> crate::autosave::Flush {
        self.ui.autosave.flush()
    }

    /// [`Self::flush_autosave`] before something else changes what is shown or stored (the
    /// focused application, an edit of another page): saving the edit is not the user choosing
    /// a profile, so it must not turn the profile into the user's own choice.
    fn flush_keeping_choice(&self) {
        let manual = self.manual_profile.get();
        self.flush_autosave();
        self.manual_profile.set(manual);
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
            self.flush_keeping_choice();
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
                if reenable
                    && self
                        .status
                        .text()
                        .starts_with("Organization writes disabled")
                {
                    self.status.set_text("");
                    crate::ui::clear_feedback(&self.status);
                }
            }
            Err(error) => {
                *self.organization.borrow_mut() = None;
                self.status.set_text(&format!("Organization writes disabled: {error}. Repair organization.json; original retained."));
                crate::ui::feedback(&self.status, true);
            }
        }
    }

    fn apply_obs(&self, config: std::io::Result<ObsConfig>) {
        self.obs_valid.set(config.is_ok());
        self.show_obs_config(config);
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
        if self.name_pages() {
            self.refresh_selection();
        }
        self.reconcile_focus();
        self.refresh_indicator();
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
        self.store_profile(store, true);
    }

    /// Saves the stores after a change of a profile; `chosen` says it is the profile on screen.
    fn store_profile(&self, store: LayerStore, chosen: bool) {
        self.sync_info_from(&store);
        if chosen {
            self.manual_profile.set(true);
        }
        if self.persist_with_feedback(store, LayerCommand::SaveProfile) {
            self.report_profile_save("Saving profile…", false);
        } else {
            self.report_profile_save("Could not save profile: action worker unavailable.", true);
        }
    }

    pub(crate) fn report_profile_save(&self, message: &str, failed: bool) {
        if let Some(navigation) = self.navigation() {
            navigation.rule.set_note(message, failed);
        }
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
            // Such a write answers only when it fails: closing checks the file once more.
            self.at_risk.borrow_mut().unconfirmed = Some(self.next_save.get());
        }
        self.refresh_indicator();
        submitted
    }

    /// Whether no export or import is running.
    #[cfg(test)]
    pub(crate) fn configuration_idle(&self) -> bool {
        self.configuration_operation.get().is_none()
    }

    /// Read the session's organization from its folder, as opening a session does.
    #[cfg(test)]
    pub(crate) fn load_organization_for_test(&self) {
        let layers = self.layers.borrow().clone();
        self.apply_organization(Organization::open_at(layers.root(), &layers), false);
        self.refresh_selection();
    }

    #[cfg(test)]
    pub(crate) fn organization_snapshot(&self) -> Organization {
        self.organization.borrow().clone().expect("organization")
    }

    /// What the organization calls each page now; empty while it cannot be used.
    fn current_page_names(&self) -> PageNames {
        self.organization
            .borrow()
            .as_ref()
            .map(|organization| {
                let mut synced = organization.clone();
                synced.sync(&self.layers.borrow());
                synced.page_names()
            })
            .unwrap_or_default()
    }

    /// Gives the store those names, for everything that shows or offers a page; `true` when one
    /// changed.
    fn name_pages(&self) -> bool {
        let names = self.current_page_names();
        if !self.layers.borrow().set_page_names(names) {
            return false;
        }
        let names = self.layers.borrow().page_names();
        self.ui.name_destinations(&names);
        // Captions name pages: what was drawn with the old names is drawn again.
        *self.artwork.last_layer.borrow_mut() = None;
        true
    }

    pub(crate) fn refresh_indicator(&self) {
        match self.organization.borrow().as_ref() {
            Some(organization) => {
                let names = self.current_page_names();
                let layers = self.layers.borrow();
                let info = organization.current(&layers);
                let label = names.label(layers.active());
                self.indicator.set_text(&format!(
                    "{label}  ·  Page {} of {}",
                    info.page, info.page_count
                ));
                self.indicator.set_tooltip_text(Some(label));
            }
            None => {
                self.indicator
                    .set_text("Organization unavailable · page bindings remain editable");
            }
        }
        self.refresh_navigation();
        self.refresh_touchscreen_controls();
        self.refresh_section_controls();
    }

    fn refresh_selection(&self) {
        self.refresh_selection_for(true);
    }

    /// Reload the editor and preview; `send_artwork` also pushes the pictures
    /// to the device.
    fn refresh_selection_for(&self, send_artwork: bool) {
        self.name_pages();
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
                    let message = format!(
                        "Returned to {}.",
                        runtime.layers.borrow().page_names().label(&value.layer)
                    );
                    runtime.report(&message, false);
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
        // The status line only mirrors `timer_status`: the sidebar is what every session, shown
        // or not, keeps in the window.
        let host = self.sidebar_root().map(|root| root.downgrade());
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
                    let host = host.as_ref().and_then(glib::WeakRef::upgrade);
                    let bell = host.as_ref().map(|host| host.downgrade());
                    sound.borrow().play(move |success| {
                        if !success {
                            if let Some(host) = bell.as_ref().and_then(glib::WeakRef::upgrade) {
                                host.error_bell();
                            }
                        }
                    });
                    if let Some(app) = host
                        .and_then(|host| host.root())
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

    pub(crate) fn report(&self, message: &str, failed: bool) {
        self.status.set_text(message);
        crate::ui::feedback(&self.status, failed);
        self.show_obs_outcome(message);
        // New or tested connection settings: list OBS's sources again now.
        if !failed
            && (message.starts_with("OBS settings saved") || message.starts_with("OBS connected"))
        {
            self.ui.info_obs.refresh();
            self.ui.feature_editor.obs_source().refresh();
        }
    }
}
