//! Native GTK pieces for external plugins: the shared registry view, the generic settings form
//! and what managing them does ([`manage`]). Browsing and saving only read manifests and the
//! enabled state; a plugin runs solely through the plugin worker (`plugin_runtime`).
use crate::{autosave::EditKind, feature_runtime::plugin_values::ValueCatalog};
use gtk::{prelude::*, Box as GtkBox, CheckButton, Entry, Label, Orientation};
use sdeck_plus::binding_editor::{ControlKind, EventKind};
use sdeck_plus::plugins::StageOptions;
use sdeck_plus::plugins::{
    PluginAction, PluginBinding, PluginControl, PluginDisplay, PluginManifest, PluginRegistry,
    PluginValue, PluginValueBinding, SettingField, Settings,
};
use serde_json::Value;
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

pub(crate) mod presets;
pub(crate) mod remove;

/// The action-type row the plugin editor answers to (after "None").
pub(crate) const PLUGIN_PICKER: u32 = 8;

/// The warning the plugin popover's Details page shows.
pub(crate) const UNTRUSTED_WARNING: &str =
    "Plugins are separate programs that run with your user's privileges: no administrator \
(root) rights are requested or given, but a plugin can do what you can do. Process \
separation is not sandboxing, so enable only plugins you trust.";

/// The plugin control an event of `kind` on `control` maps to.
pub(crate) fn plugin_control(control: ControlKind, event: EventKind) -> PluginControl {
    match (control, event) {
        // The information window and the keypad background take no action
        // (the editor offers none there); they read as a touch strip.
        (ControlKind::Touch | ControlKind::Window | ControlKind::Background, _) => {
            PluginControl::Touch
        }
        (ControlKind::Encoder, EventKind::EncoderPress) => PluginControl::DialPress,
        (ControlKind::Encoder, _) => PluginControl::DialTurn,
        // A touch button runs once per touch, like a key press.
        (ControlKind::Button | ControlKind::TouchButton, _) => PluginControl::Key,
    }
}

pub(crate) fn control_name(control: PluginControl) -> &'static str {
    match control {
        PluginControl::Key => "Key",
        PluginControl::DialTurn => "Dial turn",
        PluginControl::DialPress => "Dial press",
        PluginControl::Touch => "Touch strip",
    }
}

/// Where a saved binding stands against the installed plugins.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum BindingState {
    Available,
    Disabled,
    Missing,
    UnknownAction,
    /// The plugin no longer declares the standalone value.
    UnknownValue,
    Invalid(String),
}

impl BindingState {
    fn describe(&self, binding: &PluginBinding) -> String {
        let (plugin, action) = (&binding.plugin_id, &binding.action_id);
        match self {
            Self::Available | Self::Disabled => String::new(),
            Self::Missing => format!(
                "Plugin \"{plugin}\" is not installed. The saved action \"{action}\" and its settings are kept; install the plugin and use Update plugins, or choose another action."
            ),
            Self::UnknownAction | Self::UnknownValue => format!(
                "Plugin \"{plugin}\" no longer offers \"{action}\". The saved settings are kept until you choose another action."
            ),
            Self::Invalid(error) => format!(
                "The saved settings for \"{plugin}/{action}\" do not fit the installed plugin ({error}). They are kept until you choose another action."
            ),
        }
    }
}

type Listener = Rc<dyn Fn() -> bool>;

#[derive(Default)]
struct HubState {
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
    preset_host: RefCell<Option<presets::Host>>,
    /// The app side of plugin removals (`remove::Host`); Remove is offered only with it.
    removal_host: RefCell<Option<remove::Host>>,
    /// The single open "Remove plugin" confirmation.
    removal_confirmation: RefCell<Option<gtk::MessageDialog>>,
    #[cfg(test)]
    install_delay: Cell<std::time::Duration>,
    #[cfg(test)]
    worker_panics: Cell<bool>,
    #[cfg(test)]
    spawn_fails: Cell<bool>,
    /// Test hook: the next removal's worker waits on it, holding the slot (`hold_next_removal`).
    #[cfg(test)]
    removal_gate: RefCell<Option<std::sync::mpsc::Receiver<()>>>,
    /// Test hook: the next removal's worker panics (`panic_next_removal`).
    #[cfg(test)]
    removal_panics: Cell<bool>,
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
pub(crate) struct PluginHub(Rc<HubState>);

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
    fn attached(&self) {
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

/// What a form says of a binding whose plugin, called `name`, is turned off.
fn disabled_notice(name: &str) -> String {
    format!("Plugin \"{name}\" is disabled. The binding and its settings are kept; turn it on under Plugins to use it.")
}

/// The plugin, the action or value and the settings `display` names.
fn parts(display: &PluginDisplay) -> (&str, Choice, &Settings) {
    match display {
        PluginDisplay::Action(binding) => (
            &binding.plugin_id,
            Choice::Action(binding.action_id.clone()),
            &binding.settings,
        ),
        PluginDisplay::Value(binding) => (
            &binding.plugin_id,
            Choice::Value(binding.value_id.clone()),
            &binding.settings,
        ),
    }
}

/// "Invalid plugin manifest: …" from "invalid plugin manifest: …".
fn sentence(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// What managing the installed plugins does, for the window's plugin popover: the data its pages
/// show and the actions its controls ask for.
pub(crate) mod manage;

/// A field's widget and what it shows when the settings have no value for it.
enum Input {
    Text {
        entry: Entry,
        default: String,
    },
    Integer {
        spin: gtk::SpinButton,
        min: i64,
        max: i64,
        default: i64,
    },
    Boolean {
        check: CheckButton,
        default: bool,
    },
}

impl Input {
    fn widget(&self) -> &gtk::Widget {
        match self {
            Self::Text { entry, .. } => entry.upcast_ref(),
            Self::Integer { spin, .. } => spin.upcast_ref(),
            Self::Boolean { check, .. } => check.upcast_ref(),
        }
    }
}

struct FieldWidget {
    id: String,
    input: Input,
}

impl FieldWidget {
    /// Shows `settings`' value, or the default, as a newly built field would.
    fn fill(&self, settings: Option<&Settings>) {
        let saved = settings.and_then(|settings| settings.get(&self.id));
        match &self.input {
            Input::Text { entry, default } => {
                entry.set_text(saved.and_then(Value::as_str).unwrap_or(default));
                start_over(entry);
            }
            Input::Integer {
                spin,
                min,
                max,
                default,
            } => {
                let number = saved
                    .and_then(Value::as_i64)
                    .unwrap_or(*default)
                    .clamp(*min, *max);
                spin.set_value(number as f64);
                start_over(spin);
            }
            Input::Boolean { check, default } => {
                check.set_active(saved.and_then(Value::as_bool).unwrap_or(*default));
            }
        }
    }
}

/// Puts the caret of a refilled `field` at its start and forgets what was typed in it, so that
/// its own Undo never brings back what another control held.
fn start_over(field: &impl IsA<gtk::Editable>) {
    field.set_position(0);
    field.set_enable_undo(false);
    field.set_enable_undo(true);
}

/// Everything a set of fields is built from; they are reused only while all of it is the same.
#[derive(PartialEq, Eq)]
struct FormKey {
    plugin: String,
    version: String,
    enabled: bool,
    choice: Choice,
    definitions: Vec<SettingField>,
}

/// The setting fields of one entry of the second list. They are kept and refilled rather than
/// built each time: some input method modules (fcitx5) never free a text field that has been
/// on screen, so every new one would stay for the rest of the run.
struct Form {
    key: FormKey,
    /// Each field under its label, in the manifest's order.
    rows: Vec<GtkBox>,
    fields: Vec<FieldWidget>,
}

type Callback = Rc<dyn Fn(EditKind)>;

/// No plugin has an empty id: asking the form for it leaves the choice open.
const NOTHING_CHOSEN: &str = "";

/// A binding the installed plugins cannot show, kept until another one is chosen.
#[derive(Clone)]
struct Kept {
    display: PluginDisplay,
    /// Set when its settings were never complete, so it cannot be saved: why.
    refusal: Option<String>,
    /// It became unusable while the form was not on screen, so the user has not seen it so.
    unseen: bool,
}

/// The number `spin` shows: what is typed in it when that is a number in its range, before the
/// widget itself takes it, and its value otherwise.
fn spin_number(spin: &gtk::SpinButton) -> i64 {
    let (min, max) = spin.range();
    spin.text()
        .trim()
        .parse::<i64>()
        .ok()
        .filter(|number| (min..=max).contains(&(*number as f64)))
        .unwrap_or_else(|| i64::from(spin.value_as_int()))
}

struct EditorState {
    root: GtkBox,
    hub: PluginHub,
    plugin: gtk::DropDown,
    action: gtk::DropDown,
    /// The second list with its caption; not shown while no plugin is chosen.
    action_row: GtkBox,
    display_only: bool,
    description: Label,
    notice: Label,
    form: GtkBox,
    /// The fields built so far, at most one set per plugin entry.
    built: RefCell<Vec<Rc<Form>>>,
    /// The set whose rows are in `form`.
    shown: RefCell<Option<Rc<Form>>>,
    /// The plugin behind each row of the first list; `None` for the row that stands for no
    /// choice.
    plugin_ids: RefCell<Vec<Option<String>>>,
    /// What the second list offers for the selected plugin, in list order.
    offers: RefCell<Vec<Offer>>,
    preserved: RefCell<Option<Kept>>,
    /// The binding `populate` showed, while the user has changed nothing in the form. A change
    /// of the installed plugins keeps it as it was saved.
    saved: RefCell<Option<PluginDisplay>>,
    /// Set once what the form holds is the control's: chosen or typed here, or read to be
    /// saved. A change of the plugins keeps it even while the form is not on screen; a form
    /// nobody used follows the installed plugins.
    claimed: Cell<bool>,
    quiet: Cell<bool>,
    changed: RefCell<Vec<Callback>>,
}

/// One entry of the editor's second list: a plugin action, or (information mode only) a
/// standalone value, which is reached without an action.
#[derive(Clone)]
enum Offer {
    Action(PluginAction),
    Value(PluginValue),
}

/// Which entry of the second list is meant. Action and value ids live apart, so the same id may
/// name one of each.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Choice {
    Action(String),
    Value(String),
}

impl Offer {
    fn choice(&self) -> Choice {
        match self {
            Self::Action(action) => Choice::Action(action.id.clone()),
            Self::Value(value) => Choice::Value(value.id.clone()),
        }
    }

    fn fields(&self) -> &[SettingField] {
        match self {
            Self::Action(action) => &action.settings,
            Self::Value(value) => value.settings.as_deref().unwrap_or(&[]),
        }
    }

    fn description(&self) -> Option<&str> {
        match self {
            Self::Action(action) => action.description.as_deref(),
            Self::Value(_) => None,
        }
    }

    /// The list entry's text.
    fn label(&self, values: &[PluginValue], display_only: bool) -> String {
        match self {
            Self::Value(value) => value.label.clone(),
            Self::Action(action) if display_only => {
                let label = action
                    .display
                    .as_deref()
                    .and_then(|id| values.iter().find(|value| value.id == id))
                    .map(|value| value.label.as_str());
                match label {
                    Some(label) => format!("{label} \u{b7} {}", action.name),
                    None => action.name.clone(),
                }
            }
            Self::Action(action) => action.name.clone(),
        }
    }
}

/// Generic form for plugin actions: a plugin and action choice plus one native widget per
/// manifest field (text, bounded integer, boolean). Plugins cannot inject their own UI.
#[derive(Clone)]
pub(crate) struct PluginEditor(Rc<EditorState>);

impl std::ops::Deref for PluginEditor {
    type Target = GtkBox;

    fn deref(&self) -> &GtkBox {
        &self.0.root
    }
}

impl PluginEditor {
    pub(crate) fn new(hub: &PluginHub) -> Self {
        Self::with_mode(hub, false)
    }

    /// A selector for independent information bindings; only enabled plugin actions that declare
    /// display values are offered, and the form validates their own settings.
    pub(crate) fn new_information(hub: &PluginHub) -> Self {
        Self::with_mode(hub, true)
    }

    fn with_mode(hub: &PluginHub, display_only: bool) -> Self {
        let root = GtkBox::new(Orientation::Vertical, 12);
        let plugin = gtk::DropDown::new(None::<gtk::StringList>, gtk::Expression::NONE);
        let action = gtk::DropDown::new(None::<gtk::StringList>, gtk::Expression::NONE);
        // Plugin and action names are the plugin's own: long ones never widen the step panel,
        // and neither does a notice naming a long plugin or action id.
        crate::bound_layer_picker(&plugin);
        crate::bound_layer_picker(&action);
        let notice = Label::new(None);
        notice.set_wrap(true);
        notice.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        notice.set_xalign(0.0);
        notice.set_max_width_chars(38);
        let description = crate::ui::helper("");
        let form = GtkBox::new(Orientation::Vertical, 10);
        root.append(&crate::labeled("Plugin", &plugin));
        let action_row = crate::labeled(
            if display_only {
                "Plugin value and settings"
            } else {
                "Plugin action"
            },
            &action,
        );
        root.append(&action_row);
        root.append(&description);
        root.append(&notice);
        root.append(&form);
        let editor = Self(Rc::new(EditorState {
            root,
            hub: hub.clone(),
            plugin,
            action,
            action_row,
            display_only,
            description,
            notice,
            form,
            built: RefCell::default(),
            shown: RefCell::default(),
            plugin_ids: RefCell::default(),
            offers: RefCell::default(),
            preserved: RefCell::default(),
            saved: RefCell::default(),
            claimed: Cell::new(false),
            quiet: Cell::new(false),
            changed: RefCell::default(),
        }));
        let weak = Rc::downgrade(&editor.0);
        editor.0.plugin.connect_selected_notify(move |_| {
            if let Some(state) = weak.upgrade().filter(|state| !state.quiet.get()) {
                let editor = Self(state);
                editor.user_chose(true);
            }
        });
        let weak = Rc::downgrade(&editor.0);
        editor.0.action.connect_selected_notify(move |_| {
            if let Some(state) = weak.upgrade().filter(|state| !state.quiet.get()) {
                let editor = Self(state);
                editor.user_chose(false);
            }
        });
        let weak = Rc::downgrade(&editor.0);
        hub.on_change(move || {
            weak.upgrade().is_some_and(|state| {
                Self(state).refresh();
                true
            })
        });
        let weak = Rc::downgrade(&editor.0);
        hub.on_control(move || {
            weak.upgrade().is_some_and(|state| {
                Self(state).refresh();
                true
            })
        });
        editor.reset();
        editor
    }

    /// Run `notify` when the user edits the form: typing into a text or number field is
    /// [`EditKind::Text`], choosing a plugin, an action or a check box is [`EditKind::Choice`].
    pub(crate) fn connect_edited(&self, notify: impl Fn(EditKind) + Clone + 'static) {
        self.0.changed.borrow_mut().push(Rc::new(notify));
    }

    /// What the form holds is the control's from now on.
    pub(crate) fn claim(&self) {
        self.0.claimed.set(true);
    }

    /// A choice was made.
    fn emit(&self) {
        self.emit_as(EditKind::Choice);
    }

    fn emit_as(&self, kind: EditKind) {
        if self.0.quiet.get() {
            return;
        }
        self.0.saved.borrow_mut().take();
        self.claim();
        let callbacks: Vec<Callback> = self.0.changed.borrow().clone();
        for callback in callbacks {
            callback(kind);
        }
    }

    /// The user picked another plugin or action: any kept binding is replaced.
    fn user_chose(&self, plugin_changed: bool) {
        // The row that stands for no choice chooses nothing.
        let Some(plugin) = self.selected_plugin() else {
            return;
        };
        self.0.preserved.borrow_mut().take();
        self.0.saved.borrow_mut().take();
        let choice = if plugin_changed {
            None
        } else {
            self.selected_choice()
        };
        self.show(Some(&plugin), choice.as_ref(), None);
        self.emit();
    }

    fn selected_plugin(&self) -> Option<String> {
        let index = usize::try_from(self.0.plugin.selected()).ok()?;
        self.0.plugin_ids.borrow().get(index).cloned().flatten()
    }

    fn selected_offer(&self) -> Option<Offer> {
        let index = usize::try_from(self.0.action.selected()).ok()?;
        self.0.offers.borrow().get(index).cloned()
    }

    fn selected_choice(&self) -> Option<Choice> {
        self.selected_offer().map(|offer| offer.choice())
    }

    /// The plugin action the form is about, as ids: the kept saved binding, else the chosen
    /// one. `None` while nothing is chosen or a standalone value is.
    pub(crate) fn chosen_action(&self) -> Option<(String, String)> {
        match self.0.preserved.borrow().as_ref().map(|kept| &kept.display) {
            Some(PluginDisplay::Action(kept)) => {
                return Some((kept.plugin_id.clone(), kept.action_id.clone()))
            }
            Some(PluginDisplay::Value(_)) => return None,
            None => {}
        }
        match self.selected_choice()? {
            Choice::Action(action) => Some((self.selected_plugin()?, action)),
            Choice::Value(_) => None,
        }
    }

    /// Re-reads the hub (after a rescan, an enable change or another control). What the form
    /// holds for its control never turns into another plugin or action: it is shown again, or
    /// kept and said to be unavailable.
    fn refresh(&self) {
        let kept = self.0.preserved.borrow().clone();
        if let Some(Kept {
            display,
            refusal,
            unseen,
        }) = kept
        {
            self.show_held(&display, refusal.is_none());
            self.mark_unseen(unseen);
            return;
        }
        // A form in use, and one whose content is the control's, holds what the control is, or
        // is about to be, bound to.
        let in_use = self.0.root.get_visible();
        let claimed = self.0.claimed.get();
        let saved = self.0.saved.borrow().clone();
        let held = match saved {
            Some(saved) => Some((saved, true)),
            None if in_use || claimed => self.draft(),
            None => None,
        };
        if let Some((display, complete)) = held {
            self.show_held(&display, complete);
            self.mark_unseen(!in_use);
            return;
        }
        // Nothing to keep: a form nobody uses follows the installed plugins.
        let listed = |id: &String| {
            let found = self.0.hub.manifest(id);
            found.is_some_and(|(_, enabled)| enabled || !self.0.display_only)
        };
        let plugin = match self.selected_plugin() {
            Some(id) if in_use || listed(&id) => Some(id),
            // What was chosen here is gone, or the choice is open already: it stays open.
            _ if claimed => Some(NOTHING_CHOSEN.to_owned()),
            _ => None,
        };
        let (choice, settings) = (self.selected_choice(), self.current_settings());
        self.show(plugin.as_deref(), choice.as_ref(), Some(&settings));
    }

    /// What the widgets describe, read against the offer they were built from, whatever the
    /// installed plugins and the selected control are by now; `false` when its settings are not
    /// complete. `None` while nothing is chosen.
    fn draft(&self) -> Option<(PluginDisplay, bool)> {
        let plugin = self.selected_plugin()?;
        let settings = self.current_settings();
        Some(match self.selected_offer()? {
            Offer::Action(action) => {
                let checked = action.validate_settings(&settings);
                let complete = checked.is_ok();
                let binding = PluginBinding::new(plugin, action.id, checked.unwrap_or(settings));
                let complete = complete && binding.validate().is_ok();
                (PluginDisplay::Action(binding), complete)
            }
            Offer::Value(value) => {
                let checked = value.validate_settings(&settings);
                let complete = checked.is_ok();
                let binding =
                    PluginValueBinding::new(plugin, value.id, checked.unwrap_or(settings));
                let complete = complete && binding.validate().is_ok();
                (PluginDisplay::Value(binding), complete)
            }
        })
    }

    /// Says whether the binding kept, if one is, became unusable out of the user's sight.
    fn mark_unseen(&self, unseen: bool) {
        if let Some(kept) = self.0.preserved.borrow_mut().as_mut() {
            kept.unseen = unseen;
        }
    }

    /// Shows `display` again. One whose settings are not `complete` stays a draft while its
    /// plugin still offers it, and is kept, never to be saved, once it does not.
    fn show_held(&self, display: &PluginDisplay, complete: bool) {
        if complete {
            self.populate_display(display);
            return;
        }
        let (plugin, choice, settings) = parts(display);
        if self.show(Some(plugin), Some(&choice), Some(settings)) {
            self.0.preserved.borrow_mut().take();
        } else {
            self.keep(display, true);
        }
    }

    /// Fills the plugin and action lists for the current control and selects the requested
    /// entries (or the first ones); returns whether the requested action was shown. A requested
    /// plugin that is not listed is never replaced by another: the choice is left open. A
    /// `choice` belongs to its `plugin`, and `settings` to that very entry: the fields of any
    /// other one start from their defaults.
    fn show(
        &self,
        plugin: Option<&str>,
        choice: Option<&Choice>,
        settings: Option<&Settings>,
    ) -> bool {
        let state = &self.0;
        let choice = choice.filter(|_| plugin.is_some());
        let was_quiet = state.quiet.replace(true);
        let all_plugins = state.hub.plugins();
        // The fields of a plugin that was updated, turned off or on, or removed are let go.
        state.built.borrow_mut().retain(|form| {
            all_plugins.iter().any(|(manifest, enabled)| {
                (&manifest.id, &manifest.version, *enabled)
                    == (&form.key.plugin, &form.key.version, form.key.enabled)
            })
        });
        let plugins: Vec<_> = if state.display_only {
            all_plugins
                .into_iter()
                .filter(|(_, enabled)| *enabled)
                .collect()
        } else {
            all_plugins
        };
        let names: Vec<String> = plugins
            .iter()
            .map(|(manifest, enabled)| {
                if *enabled {
                    manifest.name.clone()
                } else {
                    format!("{} (disabled)", manifest.name)
                }
            })
            .collect();
        let plugin_index = match plugin {
            Some(id) => plugins.iter().position(|(manifest, _)| manifest.id == id),
            None => (!plugins.is_empty()).then_some(0),
        };
        // A drop-down cannot show that nothing is selected while it has rows (GTK selects one
        // all the same), so a row says it.
        let open = plugin_index.is_none() && !plugins.is_empty();
        let mut names: Vec<&str> = names.iter().map(String::as_str).collect();
        let mut ids: Vec<Option<String>> =
            plugins.iter().map(|(m, _)| Some(m.id.clone())).collect();
        if open {
            names.insert(0, "Choose a plugin");
            ids.insert(0, None);
        }
        *state.plugin_ids.borrow_mut() = ids;
        self.list_plugins(&names);
        state.plugin.set_selected(if plugins.is_empty() {
            gtk::INVALID_LIST_POSITION
        } else {
            plugin_index.unwrap_or(0) as u32
        });
        let listed = plugin_index.and_then(|index| plugins.get(index));
        let control = state.hub.control();
        let offered: Vec<Offer> = listed
            .map(|(manifest, _)| {
                let actions = manifest
                    .actions
                    .iter()
                    .filter(|candidate| {
                        (!state.display_only || candidate.display.is_some())
                            && (state.display_only
                                || control
                                    .is_none_or(|control| candidate.controls.contains(&control)))
                    })
                    .cloned()
                    .map(Offer::Action);
                // Values that stand alone come after the actions' displays, so what the list
                // offered before keeps its place.
                let values = manifest
                    .values
                    .iter()
                    .filter(|value| state.display_only && value.standalone())
                    .cloned()
                    .map(Offer::Value);
                actions.chain(values).collect()
            })
            .unwrap_or_default();
        let value_labels: &[PluginValue] =
            listed.map_or(&[], |(manifest, _)| manifest.values.as_slice());
        let labels: Vec<String> = offered
            .iter()
            .map(|offer| offer.label(value_labels, state.display_only))
            .collect();
        let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
        crate::set_choices(&state.action, &labels);
        // With no plugin chosen there is nothing to choose in it.
        state.action_row.set_visible(!open);
        let offer_index = choice.and_then(|wanted| {
            offered
                .iter()
                .position(|candidate| candidate.choice() == *wanted)
        });
        let found = plugin_index.is_some() && (offer_index.is_some() || choice.is_none());
        let settings = settings.filter(|_| offer_index.is_some());
        let index = offer_index.unwrap_or(0);
        state.action.set_selected(if offered.is_empty() {
            gtk::INVALID_LIST_POSITION
        } else {
            index as u32
        });
        let chosen = offered.get(index).cloned();
        *state.offers.borrow_mut() = offered;
        let entry = listed
            .zip(chosen.as_ref())
            .map(|((manifest, enabled), offer)| FormKey {
                plugin: manifest.id.clone(),
                version: manifest.version.clone(),
                enabled: *enabled,
                choice: offer.choice(),
                definitions: offer.fields().to_vec(),
            });
        self.show_form(
            entry,
            chosen.as_ref().and_then(Offer::description),
            settings,
        );
        let disabled = listed
            .filter(|(_, enabled)| !enabled)
            .map(|(manifest, _)| disabled_notice(&manifest.name));
        self.set_notice(if plugins.is_empty() {
            if state.display_only {
                "No enabled plugin display values are available. Enable a plugin with a declared display value."
            } else {
                "No plugins are installed. Use Add plugin, or copy one into the plugin folder and use Update plugins."
            }
        } else if open {
            ""
        } else if chosen.is_none() {
            if state.display_only {
                "This plugin has no display value."
            } else {
                "This plugin has no actions for the selected control."
            }
        } else {
            disabled.as_deref().unwrap_or_default()
        });
        state.quiet.set(was_quiet);
        found
    }

    /// Gives the first list the rows `names`. It is often rewritten while it reports the
    /// user's choice, to take out the row that stood for none: replacing the whole list there
    /// would leave GTK holding a freed one, so only that row goes.
    fn list_plugins(&self, names: &[&str]) {
        let held = self.0.plugin.model().and_downcast::<gtk::StringList>();
        let without_first_row = held.filter(|held| {
            held.n_items() as usize == names.len() + 1
                && (1..)
                    .zip(names)
                    .all(|(index, name)| held.string(index).is_some_and(|row| row == *name))
        });
        match without_first_row {
            Some(held) => held.splice(0, 1, &[]),
            None => crate::set_choices(&self.0.plugin, names),
        }
    }

    fn set_notice(&self, text: &str) {
        self.0.notice.set_text(text);
        self.0.notice.set_visible(!text.is_empty());
        crate::ui::clear_feedback(&self.0.notice);
        self.0.notice.add_css_class("feedback-warning");
    }

    /// Puts the fields of `key` in the form, filled from `settings`; none without a key. The
    /// caller holds `quiet`: filling is not an edit.
    fn show_form(
        &self,
        key: Option<FormKey>,
        description: Option<&str>,
        settings: Option<&Settings>,
    ) {
        let state = &self.0;
        let typing_in = state
            .form
            .root()
            .and_downcast::<gtk::Window>()
            .filter(|window| {
                gtk::prelude::GtkWindowExt::focus(window)
                    .is_some_and(|focus| focus.is_ancestor(&state.form))
            });
        // The rows leave even when they come straight back, so that they start as new ones.
        while let Some(child) = state.form.first_child() {
            state.form.remove(&child);
        }
        state.shown.take();
        // Rows that come back would keep the keyboard where it was. It is dropped while they
        // are away, so that nothing reads this as a field being left.
        if let Some(window) = &typing_in {
            gtk::prelude::GtkWindowExt::set_focus(window, gtk::Widget::NONE);
        }
        state.description.set_text(description.unwrap_or(""));
        state
            .description
            .set_visible(!state.description.text().is_empty());
        let Some(key) = key else { return };
        let form = self.form_for(key);
        for field in &form.fields {
            field.fill(settings);
        }
        for row in &form.rows {
            state.form.append(row);
        }
        *state.shown.borrow_mut() = Some(form.clone());
        // Then it goes to the first field shown, as GTK moves it when fields are built anew.
        if let (Some(_), Some(first)) = (typing_in, form.fields.first()) {
            first.input.widget().grab_focus();
        }
    }

    /// The fields for `key`: those built before from the same, else new ones.
    fn form_for(&self, key: FormKey) -> Rc<Form> {
        if let Some(form) = self.0.built.borrow().iter().find(|form| form.key == key) {
            return form.clone();
        }
        let form = Rc::new(self.build_form(key));
        let mut built = self.0.built.borrow_mut();
        // The same entry, defined differently until now: its old fields do not fit it.
        built.retain(|old| {
            (&old.key.plugin, &old.key.choice) != (&form.key.plugin, &form.key.choice)
        });
        built.push(form.clone());
        form
    }

    /// New, empty fields for `key`, reporting what the user changes in them.
    fn build_form(&self, key: FormKey) -> Form {
        let mut rows = Vec::new();
        let mut fields = Vec::new();
        for field in &key.definitions {
            let input = match field {
                SettingField::Text {
                    max_length,
                    default,
                    ..
                } => {
                    let entry = Entry::builder()
                        .hexpand(true)
                        .max_length(*max_length as i32)
                        .build();
                    let weak = Rc::downgrade(&self.0);
                    entry.connect_changed(move |_| {
                        if let Some(state) = weak.upgrade() {
                            Self(state).emit_as(EditKind::Text);
                        }
                    });
                    Input::Text {
                        entry,
                        default: default.clone().unwrap_or_default(),
                    }
                }
                SettingField::Integer {
                    min, max, default, ..
                } => {
                    let spin = gtk::SpinButton::with_range(*min as f64, *max as f64, 1.0);
                    spin.set_hexpand(true);
                    let weak = Rc::downgrade(&self.0);
                    spin.connect_value_changed(move |_| {
                        if let Some(state) = weak.upgrade() {
                            Self(state).emit_as(EditKind::Text);
                        }
                    });
                    // A spin button takes a typed number only on Enter or on leaving it: report
                    // the typing too, so it is saved like every other number.
                    let weak = Rc::downgrade(&self.0);
                    spin.connect_changed(move |_| {
                        if let Some(state) = weak.upgrade() {
                            Self(state).emit_as(EditKind::Text);
                        }
                    });
                    Input::Integer {
                        spin,
                        min: *min,
                        max: *max,
                        default: default.unwrap_or(0),
                    }
                }
                SettingField::Boolean { default, .. } => {
                    let check = CheckButton::new();
                    let weak = Rc::downgrade(&self.0);
                    check.connect_toggled(move |_| {
                        if let Some(state) = weak.upgrade() {
                            Self(state).emit();
                        }
                    });
                    Input::Boolean {
                        check,
                        default: default.unwrap_or(false),
                    }
                }
            };
            rows.push(crate::labeled(field.label(), input.widget()));
            fields.push(FieldWidget {
                id: field.id().to_owned(),
                input,
            });
        }
        Form { key, rows, fields }
    }

    /// The form's values as settings; empty optional text is left out.
    fn current_settings(&self) -> Settings {
        let mut settings = Settings::new();
        let shown = self.0.shown.borrow();
        for field in shown.iter().flat_map(|form| &form.fields) {
            let value = match &field.input {
                Input::Text { entry, .. } if entry.text().is_empty() => continue,
                Input::Text { entry, .. } => Value::from(entry.text().to_string()),
                Input::Integer { spin, .. } => Value::from(spin_number(spin)),
                Input::Boolean { check, .. } => Value::from(check.is_active()),
            };
            settings.insert(field.id.clone(), value);
        }
        settings
    }

    /// Shows a saved binding. One the installed plugins cannot show is kept verbatim.
    pub(crate) fn populate(&self, binding: &PluginBinding) {
        self.populate_display(&PluginDisplay::Action(binding.clone()));
    }

    /// [`Self::populate`] for a saved action binding or a saved standalone value.
    pub(crate) fn populate_display(&self, display: &PluginDisplay) {
        let state = self.0.hub.display_state(display);
        let (plugin, choice, settings) = parts(display);
        let shown = matches!(state, BindingState::Available | BindingState::Disabled)
            && (!self.0.display_only || state == BindingState::Available)
            && self.show(Some(plugin), Some(&choice), Some(settings));
        if shown {
            self.0.preserved.borrow_mut().take();
            *self.0.saved.borrow_mut() = Some(display.clone());
        } else {
            self.keep(display, false);
        }
    }

    /// Keeps a binding the form cannot show and says why, with no plugin or action chosen, so
    /// that choosing any of them (the first too) replaces it. An `unfinished` one is never
    /// saved.
    fn keep(&self, display: &PluginDisplay, unfinished: bool) {
        let state = match self.0.hub.display_state(display) {
            // The information lists offer enabled plugins only: being off is why this one is
            // not shown.
            BindingState::Disabled if self.0.display_only => BindingState::Disabled,
            BindingState::Available | BindingState::Disabled => match display {
                PluginDisplay::Action(_) => BindingState::UnknownAction,
                PluginDisplay::Value(_) => BindingState::UnknownValue,
            },
            state => state,
        };
        self.show(Some(NOTHING_CHOSEN), None, None);
        let (plugin_id, choice, settings) = parts(display);
        let (Choice::Action(saved_id) | Choice::Value(saved_id)) = choice;
        let text = match &state {
            BindingState::Disabled => disabled_notice(
                &self
                    .0
                    .hub
                    .manifest(plugin_id)
                    .map_or_else(|| plugin_id.to_owned(), |(manifest, _)| manifest.name),
            ),
            BindingState::UnknownAction | BindingState::UnknownValue => format!(
                "\"{plugin_id}/{saved_id}\" is not available for the selected control or plugin. The saved settings are kept until you choose another action."
            ),
            state => state.describe(&PluginBinding::new(plugin_id, &saved_id, settings.clone())),
        };
        self.set_notice(&text);
        *self.0.preserved.borrow_mut() = Some(Kept {
            display: display.clone(),
            refusal: unfinished.then_some(text),
            unseen: false,
        });
    }

    /// Why the binding the form keeps cannot be offered, when it became so while the form was
    /// not on screen.
    pub(crate) fn unusable_unseen(&self) -> Option<String> {
        let unseen = self.0.preserved.borrow().as_ref().is_some_and(|k| k.unseen);
        unseen.then(|| self.0.notice.text().into())
    }

    /// Whether the form on screen holds settings that were never complete and can no longer be:
    /// the owner shows what its control holds instead. One not on screen waits, so that what is
    /// being typed elsewhere is left alone.
    pub(crate) fn lost_draft(&self) -> bool {
        self.0.root.get_visible()
            && self
                .0
                .preserved
                .borrow()
                .as_ref()
                .is_some_and(|kept| kept.refusal.is_some())
    }

    /// Starts a fresh draft for `plugin/action` (catalog assignment).
    pub(crate) fn select(&self, plugin: &str, action: &str) {
        self.0.preserved.borrow_mut().take();
        self.0.saved.borrow_mut().take();
        self.show(Some(plugin), Some(&Choice::Action(action.to_owned())), None);
        self.emit();
    }

    pub(crate) fn reset(&self) {
        self.0.preserved.borrow_mut().take();
        self.0.saved.borrow_mut().take();
        self.0.claimed.set(false);
        self.show(None, None, None);
    }

    /// The binding the form describes, validated against the installed manifest (which does
    /// not need to be enabled) or the kept saved binding.
    pub(crate) fn binding(&self) -> Result<PluginBinding, String> {
        match self.display()? {
            PluginDisplay::Action(binding) => Ok(binding),
            PluginDisplay::Value(_) => {
                Err("Select a plugin action that declares a display value.".into())
            }
        }
    }

    /// What the form describes: an action binding, or in information mode possibly a standalone
    /// value with its settings; validated against the installed manifest (which does not need to
    /// be enabled), or the kept saved binding.
    pub(crate) fn display(&self) -> Result<PluginDisplay, String> {
        if let Some(kept) = self.0.preserved.borrow().clone() {
            return match kept.refusal {
                Some(why) => Err(why),
                None => Ok(kept.display),
            };
        }
        let (Some(plugin), Some(offer)) = (self.selected_plugin(), self.selected_offer()) else {
            return Err("Select a plugin action.".into());
        };
        let action = match offer {
            Offer::Value(value) => {
                let settings = value
                    .validate_settings(&self.current_settings())
                    .map_err(|error| error.to_string())?;
                let binding = PluginValueBinding::new(plugin, value.id, settings);
                binding.validate().map_err(|error| error.to_string())?;
                return Ok(PluginDisplay::Value(binding));
            }
            Offer::Action(action) => action,
        };
        if self.0.display_only && action.display.is_none() {
            return Err("Select a plugin action that declares a display value.".into());
        }
        if let Some(control) = self
            .0
            .hub
            .control()
            .filter(|control| !self.0.display_only && !action.controls.contains(control))
        {
            return Err(format!(
                "\"{}\" cannot be bound to a {}.",
                action.name,
                control_name(control).to_lowercase()
            ));
        }
        let settings = action
            .validate_settings(&self.current_settings())
            .map_err(|error| error.to_string())?;
        let binding = PluginBinding::new(plugin, action.id, settings);
        binding.validate().map_err(|error| error.to_string())?;
        Ok(PluginDisplay::Action(binding))
    }

    /// Raw values, to tell whether the editor differs from a saved state.
    pub(crate) fn snapshot(&self) -> String {
        match self.0.preserved.borrow().as_ref().map(|kept| &kept.display) {
            Some(PluginDisplay::Action(kept)) => {
                return format!(
                    "kept:{}/{}:{:?}",
                    kept.plugin_id, kept.action_id, kept.settings
                );
            }
            Some(PluginDisplay::Value(kept)) => {
                return format!(
                    "kept-value:{}/{}:{:?}",
                    kept.plugin_id, kept.value_id, kept.settings
                );
            }
            None => {}
        }
        let (plugin, settings) = (self.selected_plugin(), self.current_settings());
        match self.selected_choice() {
            Some(Choice::Value(id)) => format!("{plugin:?}/value:{id}/{settings:?}"),
            Some(Choice::Action(id)) => format!("{plugin:?}/{:?}/{settings:?}", Some(id)),
            None => format!("{plugin:?}/{:?}/{settings:?}", None::<String>),
        }
    }

    #[cfg(test)]
    pub(crate) fn notice(&self) -> String {
        self.0.notice.text().to_string()
    }

    /// Test hook: what the plugin and the action list show, `None` for no selection.
    #[cfg(test)]
    pub(crate) fn selected_labels(&self) -> (Option<String>, Option<String>) {
        let label = |list: &gtk::DropDown| {
            list.selected_item()
                .and_downcast::<gtk::StringObject>()
                .map(|item| item.string().to_string())
        };
        (label(&self.0.plugin), label(&self.0.action))
    }

    /// Test hook: the ids of the plugin and of the action or value the lists show.
    #[cfg(test)]
    pub(crate) fn selected_ids(&self) -> (Option<String>, Option<String>) {
        let choice = self.selected_choice().map(|choice| match choice {
            Choice::Action(id) | Choice::Value(id) => id,
        });
        (self.selected_plugin(), choice)
    }

    /// Test hook: picks a row of the plugin list, or of the action list when `second`, as a
    /// user does; `pick` counts round the rows there are.
    #[cfg(test)]
    pub(crate) fn choose_row(&self, second: bool, pick: usize) {
        let list = if second {
            &self.0.action
        } else {
            &self.0.plugin
        };
        let rows = list.model().map_or(0, |model| model.n_items() as usize);
        if rows > 0 {
            list.set_selected((pick % rows) as u32);
        }
    }

    /// Test hook: whether the action list is offered.
    #[cfg(test)]
    pub(crate) fn action_list_shown(&self) -> bool {
        self.0.action_row.get_visible()
    }

    /// Test hook: the values of the fields shown.
    #[cfg(test)]
    pub(crate) fn field_values(&self) -> Settings {
        self.current_settings()
    }

    /// Test hook: chooses plugin `name` in the first list, as a user does.
    #[cfg(test)]
    pub(crate) fn choose_plugin(&self, name: &str) {
        let names = self.0.plugin.model().and_downcast::<gtk::StringList>();
        let index = names.and_then(|names| {
            (0..names.n_items()).find(|&index| names.string(index).is_some_and(|held| held == name))
        });
        self.0
            .plugin
            .set_selected(index.expect("the plugin is listed"));
    }

    #[cfg(test)]
    pub(crate) fn field_count(&self) -> usize {
        self.0
            .shown
            .borrow()
            .as_ref()
            .map_or(0, |form| form.fields.len())
    }

    #[cfg(test)]
    pub(crate) fn action_labels(&self) -> Vec<String> {
        self.0
            .offers
            .borrow()
            .iter()
            .map(|offer| match offer {
                Offer::Action(action) => action.name.clone(),
                Offer::Value(value) => value.label.clone(),
            })
            .collect()
    }

    #[cfg(test)]
    pub(crate) fn set_text(&self, id: &str, text: &str) {
        let shown = self.0.shown.borrow().clone();
        for field in shown.iter().flat_map(|form| &form.fields) {
            if let (true, Input::Text { entry, .. }) = (field.id == id, &field.input) {
                entry.set_text(text);
            }
        }
    }

    /// Test hook: chooses the standalone value `value` of `plugin` in an information selector.
    #[cfg(test)]
    pub(crate) fn select_value(&self, plugin: &str, value: &str) {
        self.0.preserved.borrow_mut().take();
        self.0.saved.borrow_mut().take();
        self.show(Some(plugin), Some(&Choice::Value(value.to_owned())), None);
        self.emit();
    }

    /// Test hook: types `number` into the integer field `id`.
    #[cfg(test)]
    pub(crate) fn set_integer(&self, id: &str, number: i64) {
        let shown = self.0.shown.borrow().clone();
        for field in shown.iter().flat_map(|form| &form.fields) {
            if let (true, Input::Integer { spin, .. }) = (field.id == id, &field.input) {
                spin.set_value(number as f64);
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn integer_range(&self, id: &str) -> Option<(f64, f64)> {
        let shown = self.0.shown.borrow().clone();
        shown
            .iter()
            .flat_map(|form| &form.fields)
            .find_map(|field| match &field.input {
                Input::Integer { spin, .. } if field.id == id => Some(spin.range()),
                _ => None,
            })
    }
}
