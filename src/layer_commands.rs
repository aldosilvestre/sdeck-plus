//! The layer worker's commands, action execution, the opening checks of the stores,
//! layer and binding lookups, and the parsers only tests use.

use crate::feature_runtime;
use sdeck_plus::{
    binding_editor::ControlKind,
    event_api::MonitorEvent,
    layers::{Action, LayerStore, Trigger},
    protocol,
};
use std::{cell::RefCell, sync::mpsc};

pub(crate) enum LayerCommand {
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
pub(crate) fn open_failure_state(error: &feature_runtime::OpenError) -> (&'static str, String) {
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

pub(crate) fn checked_layer_store(store: LayerStore) -> std::io::Result<LayerStore> {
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
pub(crate) fn execute_layer_action(
    executor: &mut sdeck_plus::layers::ActionExecutor<
        impl sdeck_plus::layers::ProcessRunner,
        impl sdeck_plus::layers::KeyboardSender,
    >,
    action: &Action,
    output: &mpsc::Sender<MonitorEvent>,
) {
    execute_layer_action_for(executor, None, "", action, output);
}

pub(crate) fn execute_layer_action_for(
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
pub(crate) fn execute_layer_step_for(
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

pub(crate) fn run_layer_action(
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

pub(crate) fn select_layer(layers: &RefCell<LayerStore>, index: usize) -> Option<LayerStore> {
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

pub(crate) fn binding_identity(layer: &str, trigger: &Trigger) -> String {
    format!("{}:{layer}:{trigger:?}", layer.len())
}

pub(crate) fn matching_binding(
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
pub(crate) fn matching_action(
    layers: &RefCell<LayerStore>,
    event: &protocol::Event,
) -> Option<Action> {
    let action = {
        let store = layers.borrow();
        store.matching_action(event)
    };
    action
}

pub(crate) fn layer_index(layers: &RefCell<LayerStore>, target: &str) -> u32 {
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
pub(crate) fn bind_selected_layer(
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
pub(crate) fn remove_selected_layer(
    layers: &RefCell<LayerStore>,
    index: usize,
) -> Option<LayerStore> {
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

#[cfg(test)]
pub(crate) fn parse_trigger(value: &str) -> Result<Trigger, ()> {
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
pub(crate) fn parse_action(value: &str) -> Result<Action, ()> {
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
