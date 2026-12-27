//! The serial layer worker: one thread takes the queued [`LayerCommand`]s in order. It writes the
//! stores, runs the actions and, once told to stop, saves what must survive.
use super::*;

#[cfg(test)]
mod tests;

/// How long the connection a dial turns OBS volumes over is kept after its last turn.
const DIAL_IDLE: Duration = Duration::from_secs(10);

/// Runs queued layer commands; `root` is the active model root that OBS
/// settings are read from and saved to.
pub(crate) fn run_worker_at(
    receiver: mpsc::Receiver<LayerCommand>,
    output: mpsc::Sender<MonitorEvent>,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    root: Option<PathBuf>,
) {
    Worker::new(output, root).run(&receiver, &stop);
}

/// A queued command that leaves the layer stores alone: it acts on the desktop or on OBS.
enum Effect {
    Execute {
        binding_id: String,
        action: Action,
    },
    ExecuteStep {
        binding_id: String,
        action: Action,
        step: u64,
    },
    ObsVolumeTurn {
        input: String,
        delta_db: f64,
    },
    ObsSave(ObsConfig),
    ObsProbe(ObsConfig),
}

/// What the worker thread owns, released in this order when it ends.
struct Worker {
    disk: Disk,
    dial: sdeck_plus::obs::VolumeDial,
    executor: sdeck_plus::layers::ActionExecutor<
        sdeck_plus::layers::SystemProcessRunner,
        sdeck_plus::keyboard::Keyboard,
    >,
    root: Option<PathBuf>,
    output: mpsc::Sender<MonitorEvent>,
}

impl Worker {
    fn new(output: mpsc::Sender<MonitorEvent>, root: Option<PathBuf>) -> Self {
        Self {
            executor: sdeck_plus::layers::ActionExecutor::new(
                sdeck_plus::layers::SystemProcessRunner,
                sdeck_plus::keyboard::Keyboard::new(),
            ),
            dial: sdeck_plus::obs::VolumeDial::new(),
            disk: Disk::default(),
            root,
            output,
        }
    }

    /// Runs commands in order until told to stop, then saves what was not run and must survive.
    fn run(
        &mut self,
        receiver: &mpsc::Receiver<LayerCommand>,
        stop: &std::sync::atomic::AtomicBool,
    ) {
        let mut interrupted = None;
        // The command that ended a run of dial turns: it was read, so it runs next.
        let mut held = None;
        while !stop.load(std::sync::atomic::Ordering::Acquire) {
            for error in self.executor.poll_errors() {
                if let Err(delivery) = self.output.send(MonitorEvent::LayerError(format!(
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
                        self.dial.release_if_idle(DIAL_IDLE);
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
            if matches!(command, LayerCommand::Shutdown) {
                break;
            }
            let event = match self.store_command(command) {
                Ok(event) => event,
                Err(effect) => self.effect_command(effect, receiver, &mut held),
            };
            if let Some(event) = event {
                if let Err(error) = self.output.send(event) {
                    eprintln!("Worker result delivery failed: {error}");
                }
            }
        }
        self.drain_at_close(
            interrupted
                .into_iter()
                .chain(held)
                .chain(receiver.try_iter()),
        );
    }

    /// Writes what `command` asks of the stores and returns the answer to send, if any. A command
    /// that writes none of them comes back as the [`Effect`] to run.
    fn store_command(&mut self, command: LayerCommand) -> Result<Option<MonitorEvent>, Effect> {
        Ok(match command {
            // `run` ends before handing it over.
            LayerCommand::Shutdown => None,
            LayerCommand::SwapKeys {
                store,
                artwork_root,
                layer,
                first,
                second,
            } => {
                let result = key_swap::persist(&store, &artwork_root, &layer, first, second)
                    .map_err(|error| error.to_string());
                self.disk.swapped = result.is_ok();
                if self.disk.swapped {
                    let mut swapped = store;
                    self.disk.written = swapped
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
                match persist_noting(store, organization.as_ref(), &mut self.disk) {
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
                let result = persist_noting(store, organization.as_ref(), &mut self.disk)
                    .map_err(|error| error.to_string());
                // Whoever waits reports the failure; a closed waiter changes nothing. The window
                // hears it too, to put the removed bindings back when it failed.
                let _ = done.send(result.clone());
                Some(MonitorEvent::BindingSaveResult(result))
            }
            LayerCommand::SaveBinding(store, organization) => {
                Some(MonitorEvent::BindingSaveResult(
                    persist_noting(store, organization.as_ref(), &mut self.disk)
                        .map_err(|error| error.to_string()),
                ))
            }
            LayerCommand::Reconcile {
                store,
                organization,
                controls,
            } => {
                let shown = store.clone();
                let result = persist_noting(store, organization.as_ref(), &mut self.disk)
                    .map_err(|error| error.to_string());
                let (on_disk, unwritten) = match (&result, &self.disk.written) {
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
                    persist_noting(store, organization.as_ref(), &mut self.disk)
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
                result: persist_noting(store, organization.as_ref(), &mut self.disk)
                    .map_err(|error| error.to_string()),
            }),
            LayerCommand::ExportConfiguration {
                store,
                organization,
                destination,
            } => {
                let result = persist_noting(store.clone(), organization.as_ref(), &mut self.disk)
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
                    self.disk.written = None;
                    self.disk.replaced = true;
                }
                Some(MonitorEvent::ConfigurationImportResult { root, result })
            }
            LayerCommand::CloseWrite {
                store,
                organization,
                swap,
            } => {
                if let Some(store) = self.disk.closing(store, swap) {
                    if let Err(error) = persist_noting(store, organization.as_ref(), &mut self.disk)
                    {
                        eprintln!("Could not save closing layer/view configuration: {error}");
                    }
                }
                None
            }
            LayerCommand::Execute { binding_id, action } => {
                return Err(Effect::Execute { binding_id, action });
            }
            LayerCommand::ExecuteStep {
                binding_id,
                action,
                step,
            } => {
                return Err(Effect::ExecuteStep {
                    binding_id,
                    action,
                    step,
                });
            }
            LayerCommand::ObsVolumeTurn { input, delta_db } => {
                return Err(Effect::ObsVolumeTurn { input, delta_db });
            }
            LayerCommand::ObsSave(config) => return Err(Effect::ObsSave(config)),
            LayerCommand::ObsProbe(config) => return Err(Effect::ObsProbe(config)),
        })
    }

    /// Runs `effect` and returns what to report here, if anything. A dial turn takes the turns
    /// that wait in `receiver` with it; the command that ends them goes to `held`.
    fn effect_command(
        &mut self,
        effect: Effect,
        receiver: &mpsc::Receiver<LayerCommand>,
        held: &mut Option<LayerCommand>,
    ) -> Option<MonitorEvent> {
        match effect {
            Effect::Execute { binding_id, action } => {
                crate::execute_layer_action_for(
                    &mut self.executor,
                    self.root.as_deref(),
                    &binding_id,
                    &action,
                    &self.output,
                );
                None
            }
            Effect::ExecuteStep {
                binding_id,
                action,
                step,
            } => {
                crate::execute_layer_step_for(
                    &mut self.executor,
                    self.root.as_deref(),
                    &binding_id,
                    &action,
                    step,
                    &self.output,
                );
                None
            }
            Effect::ObsVolumeTurn { input, delta_db } => {
                let (changes, next) = merge_volume_turns(receiver, input, delta_db);
                *held = next;
                active_root(self.root.as_deref())
                    .and_then(|root| ObsConfig::load_at(&root))
                    .and_then(|config| self.dial.apply(&config, &changes))
                    .err()
                    .map(|error| {
                        MonitorEvent::LayerError(format!("OBS volume dial failed: {error}"))
                    })
            }
            Effect::ObsSave(config) => Some(
                match active_root(self.root.as_deref()).and_then(|root| config.save_at(&root)) {
                    Ok(()) => MonitorEvent::AppEvent {
                        name: "OBS settings saved.".into(),
                    },
                    Err(error) => {
                        MonitorEvent::LayerError(format!("OBS settings save failed: {error}"))
                    }
                },
            ),
            Effect::ObsProbe(config) => Some(match sdeck_plus::obs::Client::new(config).probe() {
                Ok(status) => MonitorEvent::AppEvent {
                    name: crate::studio::obs_settings::connected_sentence(&status),
                },
                Err(error) => MonitorEvent::LayerError(format!("OBS connection failed: {error}")),
            }),
        }
    }

    /// Closing cancels queued effects, but a just-saved configuration must survive: saves what
    /// has to of `unrun`, which is oldest first.
    fn drain_at_close(&mut self, unrun: impl Iterator<Item = LayerCommand>) {
        let mut final_store = None;
        let mut final_obs = None;
        for command in unrun {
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
                    if let Some(store) = self.disk.closing(store, swap) {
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
                    self.disk.swapped = swapped.is_ok();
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
            if let Err(error) =
                active_root(self.root.as_deref()).and_then(|root| config.save_at(&root))
            {
                eprintln!("Could not save closing OBS settings: {error}");
            }
        }
    }
}

/// The change of each source for a turn of `input` by `delta_db` and the turns already waiting
/// behind it, and the command of another kind that ended them, which runs next.
fn merge_volume_turns(
    receiver: &mpsc::Receiver<LayerCommand>,
    input: String,
    delta_db: f64,
) -> (
    std::collections::BTreeMap<String, f64>,
    Option<LayerCommand>,
) {
    let mut changes = std::collections::BTreeMap::from([(input, delta_db)]);
    // The turns that already wait, up to the next command of any other kind, are
    // one change: the dial turned further while OBS was being asked. Stopping at
    // the other command keeps everything in the order it was given.
    loop {
        match receiver.try_recv() {
            Ok(LayerCommand::ObsVolumeTurn { input, delta_db }) => {
                *changes.entry(input).or_insert(0.0) += delta_db;
            }
            Ok(other) => return (changes, Some(other)),
            Err(_) => return (changes, None),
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
