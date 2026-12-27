//! One session's view of the plugin registry ([`PluginHub`]) with its listeners, and the one
//! add/remove slot the sessions share, with the guard that frees it.
use super::{presets, remove, sentence, BindingState};
use crate::feature_runtime::plugin_values::ValueCatalog;
use sdeck_plus::plugins::{
    PluginBinding, PluginControl, PluginDisplay, PluginManifest, PluginRegistry,
    PluginValueBinding, StageOptions,
};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    rc::{Rc, Weak},
    sync::{
        atomic::{AtomicU8, Ordering},
        Arc,
    },
};

type Listener = Rc<dyn Fn() -> bool>;

#[derive(Default)]
pub(super) struct HubState {
    registry: RefCell<Option<PluginRegistry>>,
    control: Cell<Option<PluginControl>>,
    changed: RefCell<Vec<Listener>>,
    control_changed: RefCell<Vec<Listener>>,
    /// The add/remove slot this hub takes: its own until the app shares its one slot
    /// (`share_slot`).
    slot: RefCell<PluginSlot>,
    add_dialog: RefCell<Weak<crate::plugin_add_ui::State>>,
    /// Staging options tests inject (a fake git, a scratch temp directory); never configuration.
    stage_override: RefCell<Option<StageOptions>>,
    /// The session plugin presets are applied to (`presets::attach`).
    pub(super) preset_host: RefCell<Option<presets::Host>>,
    /// The app side of plugin removals (`remove::Host`); Remove is offered only with it.
    pub(super) removal_host: RefCell<Option<remove::Host>>,
    /// The single open "Remove plugin" confirmation.
    pub(super) removal_confirmation: RefCell<Option<gtk::MessageDialog>>,
    #[cfg(test)]
    install_delay: Cell<std::time::Duration>,
    #[cfg(test)]
    worker_panics: Cell<bool>,
    #[cfg(test)]
    spawn_fails: Cell<bool>,
    /// Test hook: the next removal's worker waits on it, holding the slot (`hold_next_removal`).
    #[cfg(test)]
    pub(super) removal_gate: RefCell<Option<std::sync::mpsc::Receiver<()>>>,
    /// Test hook: the next removal's worker panics (`panic_next_removal`).
    #[cfg(test)]
    pub(super) removal_panics: Cell<bool>,
}

impl Drop for HubState {
    fn drop(&mut self) {
        remove::close_confirmation(self);
    }
}

/// What holds the plugin add/remove slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SlotWork {
    /// An install or a replace (the Add plugin dialog).
    Install,
    /// A removal (a plugin item's Remove…).
    Removal,
}

impl SlotWork {
    /// The slot's value while nothing holds it.
    const FREE: u8 = 0;

    fn code(self) -> u8 {
        match self {
            Self::Install => 1,
            Self::Removal => 2,
        }
    }

    fn from_code(code: u8) -> Self {
        if code == Self::Removal.code() {
            Self::Removal
        } else {
            Self::Install
        }
    }
}

/// The plugin add/remove slot: installs, replaces and removals run one at a time, because the
/// library does not serialise changes to the plugins folder. The app gives every session's hub
/// the same slot (`PluginHub::share_slot`), so a request from one model's session is refused
/// while one from another model's session runs.
#[derive(Clone, Default)]
pub(crate) struct PluginSlot(Arc<AtomicU8>);

/// Held by the worker that installs, replaces or removes a plugin; frees the slot when dropped.
pub(crate) struct InstallGuard(Arc<AtomicU8>);

impl Drop for InstallGuard {
    fn drop(&mut self) {
        self.0.store(SlotWork::FREE, Ordering::SeqCst);
    }
}

/// One session's view of the plugin registry. Nothing is read until a root is loaded, so
/// editors built without plugins (and tests) never touch the user's data directory.
#[derive(Clone, Default)]
pub(crate) struct PluginHub(pub(super) Rc<HubState>);

fn notify(listeners: &RefCell<Vec<Listener>>) {
    let current: Vec<Listener> = listeners.borrow().clone();
    let dead: Vec<Listener> = current.into_iter().filter(|listener| !listener()).collect();
    listeners
        .borrow_mut()
        .retain(|listener| !dead.iter().any(|gone| Rc::ptr_eq(gone, listener)));
}

impl PluginHub {
    /// Reads the manifests under `root`; never runs plugin code.
    pub(crate) fn load(&self, root: PathBuf) {
        *self.0.registry.borrow_mut() = Some(PluginRegistry::open(root));
        notify(&self.0.changed);
    }

    pub(crate) fn root(&self) -> Option<PathBuf> {
        self.0
            .registry
            .borrow()
            .as_ref()
            .map(|registry| registry.root().to_owned())
    }

    /// Makes this hub take `slot`, the app's one slot that every session's hub shares. Called
    /// as the session is built (`PluginSidebars::attach`), before anything can take this hub's
    /// own slot.
    pub(crate) fn share_slot(&self, slot: &PluginSlot) {
        *self.0.slot.borrow_mut() = slot.clone();
    }

    /// What managing a plugin offers depends on what is attached to its hub: Remove needs a
    /// removal host, the presets' Apply a preset host. Whatever the order of loading and
    /// attaching, whoever shows the plugins hears of it again; before the first load there is
    /// nothing to show, and the load tells them.
    pub(super) fn attached(&self) {
        if self.0.registry.borrow().is_some() {
            notify(&self.0.changed);
        }
    }

    /// Takes the add/remove slot for `work`; while an install, a replace or a removal holds it,
    /// says which one.
    pub(crate) fn try_begin(&self, work: SlotWork) -> Result<InstallGuard, SlotWork> {
        let slot = self.0.slot.borrow().0.clone();
        slot.compare_exchange(
            SlotWork::FREE,
            work.code(),
            Ordering::SeqCst,
            Ordering::SeqCst,
        )
        .map(|_| InstallGuard(slot))
        .map_err(SlotWork::from_code)
    }

    /// Takes the slot as an install does; `None` while an install, a replace or a removal runs.
    #[cfg(test)]
    pub(crate) fn try_begin_install(&self) -> Option<InstallGuard> {
        self.try_begin(SlotWork::Install).ok()
    }

    /// How the add dialog stages candidates: defaults, aimed at this hub's plugins folder.
    pub(crate) fn stage_options(&self) -> StageOptions {
        let options = self.0.stage_override.borrow().clone().unwrap_or_default();
        match self.root() {
            Some(root) => options.plugins_root(root),
            None => options,
        }
    }

    #[cfg(test)]
    pub(crate) fn use_stage_options(&self, options: StageOptions) {
        *self.0.stage_override.borrow_mut() = Some(options);
    }

    /// Test hook: the install worker waits this long before installing.
    #[cfg(test)]
    pub(crate) fn set_install_delay(&self, delay: std::time::Duration) {
        self.0.install_delay.set(delay);
    }

    /// Test hooks: the next workers panic / thread creation fails.
    #[cfg(test)]
    pub(crate) fn set_worker_panics(&self, on: bool) {
        self.0.worker_panics.set(on);
    }

    #[cfg(test)]
    pub(crate) fn worker_panics(&self) -> bool {
        self.0.worker_panics.get()
    }

    #[cfg(test)]
    pub(crate) fn set_spawn_fails(&self, on: bool) {
        self.0.spawn_fails.set(on);
    }

    #[cfg(test)]
    pub(crate) fn spawn_fails(&self) -> bool {
        self.0.spawn_fails.get()
    }

    #[cfg(test)]
    pub(crate) fn install_delay(&self) -> std::time::Duration {
        self.0.install_delay.get()
    }

    pub(crate) fn add_dialog(&self) -> Option<Rc<crate::plugin_add_ui::State>> {
        self.0.add_dialog.borrow().upgrade()
    }

    pub(crate) fn set_add_dialog(&self, dialog: &Rc<crate::plugin_add_ui::State>) {
        *self.0.add_dialog.borrow_mut() = Rc::downgrade(dialog);
    }

    pub(crate) fn rescan(&self) {
        if let Some(registry) = self.0.registry.borrow_mut().as_mut() {
            registry.rescan();
        }
        notify(&self.0.changed);
    }

    /// Installed plugins with their enabled state, ordered by id.
    pub(crate) fn plugins(&self) -> Vec<(PluginManifest, bool)> {
        self.0
            .registry
            .borrow()
            .as_ref()
            .map_or_else(Vec::new, |registry| {
                registry
                    .plugins()
                    .map(|manifest| (manifest.clone(), registry.is_enabled(&manifest.id)))
                    .collect()
            })
    }

    pub(crate) fn manifest(&self, id: &str) -> Option<(PluginManifest, bool)> {
        self.plugins()
            .into_iter()
            .find(|(manifest, _)| manifest.id == id)
    }

    /// An unusable enabled-state file, as readable messages. Skipped plugin folders are
    /// [`Self::skipped`].
    pub(crate) fn problems(&self) -> Vec<String> {
        let mut problems = Vec::new();
        if let Some(registry) = self.0.registry.borrow().as_ref() {
            if let Some(error) = registry.state_error() {
                problems.push(format!(
                    "{error}. Nothing is enabled and plugins cannot be enabled or disabled until plugins.json is repaired."
                ));
            }
        }
        problems
    }

    /// The plugin folders that were skipped: each folder's name and why, as a sentence.
    pub(crate) fn skipped(&self) -> Vec<(String, String)> {
        self.0
            .registry
            .borrow()
            .as_ref()
            .map_or_else(Vec::new, |registry| {
                registry
                    .problems()
                    .iter()
                    .map(|problem| {
                        (
                            problem.directory.clone(),
                            sentence(&problem.error.to_string()),
                        )
                    })
                    .collect()
            })
    }

    /// Explicitly enables or disables a plugin and saves the choice.
    pub(crate) fn set_enabled(&self, id: &str, enabled: bool) -> Result<(), String> {
        let result = match self.0.registry.borrow_mut().as_mut() {
            Some(registry) => registry
                .set_enabled(id, enabled)
                .map_err(|error| error.to_string()),
            None => Err("Plugins are not loaded.".into()),
        };
        notify(&self.0.changed);
        result
    }

    pub(crate) fn binding_state(&self, binding: &PluginBinding) -> BindingState {
        let Some((manifest, enabled)) = self.manifest(&binding.plugin_id) else {
            return BindingState::Missing;
        };
        let Some(action) = manifest.action(&binding.action_id) else {
            return BindingState::UnknownAction;
        };
        match action.validate_settings(&binding.settings) {
            Err(error) => BindingState::Invalid(error.to_string()),
            Ok(_) if enabled => BindingState::Available,
            Ok(_) => BindingState::Disabled,
        }
    }

    /// Where a saved standalone value stands against the installed plugins.
    pub(crate) fn value_state(&self, binding: &PluginValueBinding) -> BindingState {
        let Some((manifest, enabled)) = self.manifest(&binding.plugin_id) else {
            return BindingState::Missing;
        };
        let Some(value) = manifest
            .value(&binding.value_id)
            .filter(|value| value.standalone())
        else {
            return BindingState::UnknownValue;
        };
        match value.validate_settings(&binding.settings) {
            Err(error) => BindingState::Invalid(error.to_string()),
            Ok(_) if enabled => BindingState::Available,
            Ok(_) => BindingState::Disabled,
        }
    }

    /// [`Self::binding_state`] or [`Self::value_state`], as `display` says.
    pub(crate) fn display_state(&self, display: &PluginDisplay) -> BindingState {
        match display {
            PluginDisplay::Action(binding) => self.binding_state(binding),
            PluginDisplay::Value(binding) => self.value_state(binding),
        }
    }

    /// Whether the installed plugin offers `action` for `control`.
    pub(crate) fn supports(&self, plugin: &str, action: &str, control: PluginControl) -> bool {
        self.manifest(plugin)
            .and_then(|(manifest, _)| {
                manifest
                    .action(action)
                    .map(|a| a.controls.contains(&control))
            })
            .unwrap_or(false)
    }

    /// The control the editor currently addresses; the sidebar dims actions that do not fit.
    pub(crate) fn control(&self) -> Option<PluginControl> {
        self.0.control.get()
    }

    pub(crate) fn set_control(&self, control: Option<PluginControl>) {
        if self.0.control.replace(control) != control {
            notify(&self.0.control_changed);
        }
    }

    /// The enabled plugin actions that declare a display, as `(plugin id, action id)`. Reads
    /// the cached manifests only.
    pub(crate) fn display_actions(&self) -> BTreeSet<(String, String)> {
        self.plugins()
            .into_iter()
            .filter(|(_, enabled)| *enabled)
            .flat_map(|(manifest, _)| {
                manifest
                    .actions
                    .iter()
                    .filter(|action| action.display.is_some())
                    .map(|action| (manifest.id.clone(), action.id.clone()))
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// What the enabled plugins declare about standalone and refreshing values. Reads the cached
    /// manifests only.
    pub(crate) fn value_catalog(&self) -> ValueCatalog {
        let mut catalog = ValueCatalog::default();
        for (manifest, _) in self.plugins().into_iter().filter(|(_, enabled)| *enabled) {
            for value in &manifest.values {
                let key = (manifest.id.clone(), value.id.clone());
                if value.standalone() {
                    catalog.standalone.insert(key.clone());
                }
                let Some(seconds) = value.refresh_seconds else {
                    continue;
                };
                if value.standalone() {
                    catalog.value_refresh.insert(key, seconds);
                }
                for action in manifest
                    .actions
                    .iter()
                    .filter(|action| action.display.as_deref() == Some(value.id.as_str()))
                {
                    catalog
                        .action_refresh
                        .insert((manifest.id.clone(), action.id.clone()), seconds);
                }
            }
        }
        catalog
    }

    /// The default image of every enabled plugin action that declares one (its own, else its
    /// plugin's), as an absolute path by `(plugin id, action id)`. Checks each file once here,
    /// so drawing never touches the plugin folder.
    pub(crate) fn action_images(&self) -> BTreeMap<(String, String), PathBuf> {
        let registry = self.0.registry.borrow();
        let Some(registry) = registry.as_ref() else {
            return BTreeMap::new();
        };
        registry
            .plugins()
            .flat_map(|manifest| {
                manifest
                    .actions
                    .iter()
                    .filter_map(|action| {
                        let image = registry.image(&manifest.id, &action.id)?;
                        Some(((manifest.id.clone(), action.id.clone()), image))
                    })
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// Calls `listener` with the display actions, the action images and the value catalog after
    /// the plugin list changes, until the hub is gone. It holds the hub weakly, so it never keeps
    /// the session alive.
    pub(crate) fn on_artwork(
        &self,
        listener: impl Fn(
                BTreeSet<(String, String)>,
                BTreeMap<(String, String), PathBuf>,
                ValueCatalog,
            ) -> bool
            + 'static,
    ) {
        let state = Rc::downgrade(&self.0);
        self.on_change(move || {
            state.upgrade().is_some_and(|state| {
                let hub = PluginHub(state);
                listener(
                    hub.display_actions(),
                    hub.action_images(),
                    hub.value_catalog(),
                )
            })
        });
    }

    /// Calls `listener` after the plugin list changes, until it returns false.
    pub(crate) fn on_change(&self, listener: impl Fn() -> bool + 'static) {
        self.0.changed.borrow_mut().push(Rc::new(listener));
    }

    /// Calls `listener` after the addressed control changes, until it returns false.
    pub(crate) fn on_control(&self, listener: impl Fn() -> bool + 'static) {
        self.0.control_changed.borrow_mut().push(Rc::new(listener));
    }
}
