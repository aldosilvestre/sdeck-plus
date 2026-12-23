//! Native GTK pieces for external plugins: the shared registry view, the generic settings form
//! and the per-plugin sidebar controls. Browsing and saving only read manifests and the
//! enabled state; a plugin runs solely through the plugin worker (`plugin_runtime`).
use crate::{autosave::EditKind, feature_runtime::plugin_values::ValueCatalog};
use gtk::{prelude::*, Box as GtkBox, Button, CheckButton, Entry, Image, Label, Orientation};
use sdeck_plus::binding_editor::{ControlKind, EventKind};
use sdeck_plus::plugins::{missing_commands, Requirement, StageOptions};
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

pub(crate) const UNTRUSTED_WARNING: &str =
    "Plugins are separate programs that run with your user's privileges: no administrator \
(root) rights are requested or given, but a plugin can do what you can do. Process \
separation is not sandboxing, so enable only plugins you trust.";

/// The one-line legend of a disabled plugin's item; the whole warning is in its Details.
const TRUST_NOTE: &str = "Only enable plugins you trust.";

/// The first tooltip line of a plugin item's Details button.
const DETAILS: &str = "Details";

/// The second tooltip line of a plugin item's header.
const HEADER_HINT: &str = "Show or hide its actions and bindings";

/// How wide the content of a plugin legend popover is (the popover adds its padding).
const LEGEND_WIDTH: i32 = 264;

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
                "Plugin \"{plugin}\" is not installed. The saved action \"{action}\" and its settings are kept; install the plugin and rescan, or choose another action."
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
    /// The single open "Apply preset" confirmation.
    preset_confirmation: RefCell<Option<gtk::MessageDialog>>,
    /// The app side of plugin removals (`remove::Host`); the sidebar offers Remove only with it.
    removal_host: RefCell<Option<remove::Host>>,
    /// The single open "Remove plugin" confirmation.
    removal_confirmation: RefCell<Option<gtk::MessageDialog>>,
    /// Test hook: how many plugin items were built from this hub (`item_builds`); every build
    /// of the Action library's plugin items adds one per plugin.
    #[cfg(test)]
    item_builds: Cell<usize>,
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
        presets::close_confirmation(self);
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

    /// What a plugin item offers depends on what is attached to its hub: Remove needs a removal
    /// host, the presets' Apply a preset host. Whatever the order of loading and attaching, the
    /// items that were already built are built again; before the first load nothing was built
    /// from any plugin, and the load builds them.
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

    /// How many plugin items the Action library built from this hub so far.
    #[cfg(test)]
    pub(crate) fn item_builds(&self) -> usize {
        self.0.item_builds.get()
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

/// The icon-only rescan control at the right end of the binding toolbar. It only reads the
/// plugin folder again; nothing is run.
pub(crate) fn rescan_button(hub: &PluginHub) -> Button {
    let rescan = crate::ui::icon_button("view-refresh-symbolic", "Update plugins");
    rescan.set_halign(gtk::Align::End);
    let hub = hub.clone();
    rescan.connect_clicked(move |_| hub.rescan());
    rescan
}

/// The icon-only "Add plugin…" control, left of the rescan control in the binding toolbar. It
/// opens the single add dialog over the window it sits in; `installed` receives the message of
/// a finished install.
pub(crate) fn add_button(hub: &PluginHub, installed: crate::plugin_add_ui::Notify) -> Button {
    let add = crate::ui::icon_button("list-add-symbolic", "Add plugin…");
    add.update_property(&[gtk::accessible::Property::Label("Add plugin")]);
    add.set_halign(gtk::Align::End);
    let hub = hub.clone();
    add.connect_clicked(move |button| {
        let parent = button
            .root()
            .and_then(|root| root.downcast::<gtk::Window>().ok());
        crate::plugin_add_ui::open(parent.as_ref(), &hub, installed.clone());
    });
    add
}

/// Where the plugin entries of the sidebar begin: a divider, a "Plugins" heading row, then an
/// unusable enabled-state file, or the empty-state hint. Always shown, so the
/// way to add a plugin (the toolbar's Add plugin button) is explained before any plugin exists.
/// Skipped plugin folders are one line after the items ([`skipped_line`]).
pub(crate) fn heading(hub: &PluginHub) -> GtkBox {
    let problems = hub.problems();
    let root = hub.root();
    let bar = GtkBox::new(Orientation::Vertical, 6);
    bar.add_css_class("plugin-toolbar");
    bar.append(&gtk::Separator::new(Orientation::Horizontal));
    let row = GtkBox::new(Orientation::Horizontal, 6);
    row.add_css_class("plugin-heading-row");
    let title = Label::builder()
        .label("Plugins")
        .xalign(0.0)
        .hexpand(true)
        .accessible_role(gtk::AccessibleRole::Heading)
        .build();
    title.add_css_class("plugin-heading");
    row.append(&title);
    bar.append(&row);
    for problem in problems {
        let label = Label::builder()
            .label(&problem)
            .wrap(true)
            .xalign(0.0)
            .max_width_chars(38)
            .accessible_role(gtk::AccessibleRole::Alert)
            .build();
        label.add_css_class("feedback-error");
        bar.append(&label);
    }
    if hub.plugins().is_empty() {
        let hint = match root {
            Some(root) => format!(
                "No plugins yet. Use the Add plugin button in the toolbar, or copy a plugin folder into {} and use Update plugins.",
                root.display()
            ),
            None => "No plugins yet. Use the Add plugin button in the toolbar to add one.".to_owned(),
        };
        bar.append(&crate::ui::helper(&hint));
    }
    bar
}

/// "Invalid plugin manifest: …" from "invalid plugin manifest: …".
fn sentence(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// A wrapping legend line of a plugin popover.
fn legend_text(text: &str) -> Label {
    let label = Label::new(Some(text));
    label.set_xalign(0.0);
    label.set_wrap(true);
    label.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    label.set_max_width_chars(36);
    label.add_css_class("plugin-legend");
    label
}

/// [`legend_text`] in the muted tone.
fn muted_legend(text: &str) -> Label {
    let label = legend_text(text);
    label.add_css_class("plugin-legend-muted");
    label
}

/// A legend line led by an icon (a warning or the safety shield).
fn legend_lead(icon: &str, text: &str) -> GtkBox {
    let lead = GtkBox::new(Orientation::Horizontal, 8);
    lead.add_css_class("plugin-legend-lead");
    let image = Image::from_icon_name(icon);
    image.set_valign(gtk::Align::Start);
    image.add_css_class("plugin-legend-icon");
    lead.append(&image);
    let label = legend_text(text);
    label.set_hexpand(true);
    lead.append(&label);
    lead
}

/// The popover of a plugin legend (details, a binding's description, the skipped folders):
/// beside the Action library, without an arrow, a bold `title` and then `parts`, 12px inside
/// the popover's own padding. Escape or a click outside closes it.
fn legend_popover(title: &str, parts: &[gtk::Widget]) -> gtk::Popover {
    let popover = gtk::Popover::new();
    popover.set_position(gtk::PositionType::Right);
    popover.set_has_arrow(false);
    popover.add_css_class("plugin-popover");
    popover.update_property(&[gtk::accessible::Property::Label(title)]);
    crate::ui::track_motion(&popover);
    let content = GtkBox::new(Orientation::Vertical, 12);
    content.set_margin_top(12);
    content.set_margin_bottom(12);
    content.set_margin_start(12);
    content.set_margin_end(12);
    content.set_size_request(LEGEND_WIDTH, -1);
    let heading = legend_text(title);
    heading.add_css_class("plugin-popover-title");
    content.append(&heading);
    for part in parts {
        content.append(part);
    }
    popover.set_child(Some(&content));
    popover
}

/// A quiet icon button of a plugin item (Details, Remove, Apply): muted until hovered,
/// `tooltip` as its tooltip and `name` as its accessible name.
fn tool_button(icon: &str, tooltip: &str, name: &str) -> Button {
    let button = Button::from_icon_name(icon);
    button.add_css_class("flat");
    button.add_css_class("plugin-tool");
    button.set_valign(gtk::Align::Center);
    button.set_tooltip_text(Some(tooltip));
    button.update_property(&[gtk::accessible::Property::Label(name)]);
    button
}

/// The small muted label of a group inside a plugin item ("Actions", "Bindings").
fn group_label(text: &str) -> Label {
    let label = Label::new(Some(text));
    label.set_xalign(0.0);
    label.add_css_class("plugin-group");
    label
}

/// A requirement's name with its version, as in "relayd >= 2.1".
fn requirement_name(requirement: &Requirement) -> String {
    match &requirement.version {
        Some(version) => format!("{} {version}", requirement.name),
        None => requirement.name.clone(),
    }
}

/// What a plugin item shows besides its action rows, built from one `PATH` lookup each time
/// the sidebar is rebuilt (every rescan or change): nothing here blocks enabling or assigning,
/// and nothing runs.
pub(crate) struct ItemParts {
    /// Whether the plugin is disabled: its header reads muted.
    pub(crate) off: bool,
    /// Between the header's name and its count: "Off" while disabled, and a warning mark
    /// while a required command is missing.
    pub(crate) marks: Vec<gtk::Widget>,
    /// The header's accessible name: the plugin's name, then its state.
    pub(crate) name: String,
    /// The header's tooltip: the whole name, then what the header does.
    pub(crate) tooltip: String,
    /// Before the action rows: the control row, the trust note while off, "Actions".
    pub(crate) preface: GtkBox,
    /// After the action rows: the "Bindings" group of an enabled plugin with presets.
    pub(crate) bindings: Option<GtkBox>,
}

/// The parts of plugin `manifest`'s sidebar item; `fail` shows a refused enable change.
pub(crate) fn item_parts(
    hub: &PluginHub,
    manifest: &PluginManifest,
    enabled: bool,
    fail: Rc<dyn Fn(&str)>,
) -> ItemParts {
    #[cfg(test)]
    hub.0.item_builds.set(hub.0.item_builds.get() + 1);
    let absent = missing_commands(&manifest.requirements);
    let required: Vec<&Requirement> = absent
        .iter()
        .copied()
        .filter(|requirement| !requirement.optional)
        .collect();
    let mut marks: Vec<gtk::Widget> = Vec::new();
    let mut name = manifest.name.clone();
    if !enabled {
        let off = Label::new(Some("Off"));
        off.add_css_class("plugin-off-mark");
        marks.push(off.upcast());
        name.push_str(", off");
    }
    if !required.is_empty() {
        let names: Vec<String> = required.iter().map(|r| requirement_name(r)).collect();
        let noun = if names.len() == 1 {
            "command"
        } else {
            "commands"
        };
        let mark = Image::from_icon_name("dialog-warning-symbolic");
        mark.add_css_class("plugin-warning-mark");
        mark.set_tooltip_text(Some(&format!(
            "Missing {noun}: {}. Open Details to see the requirements.",
            names.join(", ")
        )));
        marks.push(mark.upcast());
        name.push_str(", a required command is missing");
    }
    ItemParts {
        off: !enabled,
        marks,
        name,
        tooltip: format!("{}\n{HEADER_HINT}", manifest.name),
        preface: preface(hub, manifest, enabled, &absent, fail),
        bindings: presets::section(hub, manifest, enabled),
    }
}

/// The top of one plugin's item body: a control row (the explicit enable switch with its state, the
/// Details button and, right after it, the Remove trash when this session can remove plugins, as
/// in the chosen artboard 06), the one-line trust note while the plugin is off, then the
/// "Actions" group label. `absent` are the plugin's commands that no `PATH` directory provides.
/// The plugin's header row carries no control: it is a plain category-style row.
fn preface(
    hub: &PluginHub,
    manifest: &PluginManifest,
    enabled: bool,
    absent: &[&Requirement],
    fail: Rc<dyn Fn(&str)>,
) -> GtkBox {
    let preface = GtkBox::new(Orientation::Vertical, 0);
    preface.add_css_class("plugin-preface");
    let controls = GtkBox::new(Orientation::Horizontal, 4);
    controls.add_css_class("plugin-controls");
    let toggle = gtk::Switch::new();
    toggle.set_active(enabled);
    toggle.set_valign(gtk::Align::Center);
    toggle.set_tooltip_text(Some(if enabled {
        "On: its actions can run. Click to turn it off."
    } else {
        "Off: nothing of it runs. Click to turn it on."
    }));
    toggle.update_property(&[gtk::accessible::Property::Label(&format!(
        "Enable {}",
        manifest.name
    ))]);
    let (switched, id) = (hub.clone(), manifest.id.clone());
    toggle.connect_active_notify(move |toggle| {
        if let Err(error) = switched.set_enabled(&id, toggle.is_active()) {
            fail(&error);
        }
    });
    controls.append(&toggle);
    // The switch already tells assistive technology its state.
    let state = Label::builder()
        .label(if enabled { "On" } else { "Off" })
        .xalign(0.0)
        .hexpand(true)
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    state.add_css_class("plugin-state");
    if !enabled {
        state.add_css_class("off");
    }
    controls.append(&state);
    controls.append(&details_button(hub, manifest, absent));
    if let Some(remove) = remove::button(hub, manifest) {
        controls.append(&remove);
    }
    preface.append(&controls);
    if !enabled {
        let note = Label::new(Some(TRUST_NOTE));
        note.set_xalign(0.0);
        note.set_wrap(true);
        note.add_css_class("plugin-note");
        preface.append(&note);
    }
    preface.append(&group_label("Actions"));
    preface
}

/// The ⓘ button of a plugin item: its popover holds the untrusted-code warning, the version,
/// ID and folder, and every declared requirement with whether it was found. Amber while a
/// required command is missing.
fn details_button(
    hub: &PluginHub,
    manifest: &PluginManifest,
    absent: &[&Requirement],
) -> gtk::MenuButton {
    let mut parts: Vec<gtk::Widget> =
        vec![legend_lead("security-high-symbolic", UNTRUSTED_WARNING).upcast()];
    let about = gtk::Grid::new();
    about.set_column_spacing(8);
    about.set_row_spacing(6);
    about.add_css_class("plugin-about");
    let folder = hub
        .root()
        .map(|root| root.join(&manifest.id).display().to_string());
    let facts = [
        ("Version", Some(manifest.version.clone())),
        ("ID", Some(manifest.id.clone())),
        ("Folder", folder),
    ];
    for (row, (key, value)) in facts.into_iter().enumerate() {
        let Some(value) = value else { continue };
        let row = row as i32;
        let key = Label::new(Some(key));
        key.set_xalign(0.0);
        key.set_valign(gtk::Align::Start);
        key.set_width_chars(8);
        key.add_css_class("plugin-about-key");
        about.attach(&key, 0, row, 1, 1);
        let value = legend_text(&value);
        value.set_hexpand(true);
        about.attach(&value, 1, row, 1, 1);
    }
    parts.push(about.upcast());
    if let Some(list) = requirement_list(manifest, absent) {
        parts.push(gtk::Separator::new(Orientation::Horizontal).upcast());
        let heading = Label::new(Some("Requirements"));
        heading.set_xalign(0.0);
        heading.add_css_class("plugin-popover-heading");
        parts.push(heading.upcast());
        parts.push(list.upcast());
    }
    let popover = legend_popover(&manifest.name, &parts);
    let button = gtk::MenuButton::builder()
        .icon_name("help-about-symbolic")
        .popover(&popover)
        .valign(gtk::Align::Center)
        .build();
    button.add_css_class("plugin-tool");
    button.set_tooltip_text(Some(&format!(
        "{DETAILS}\nSafety, version, folder and requirements."
    )));
    let mut name = format!("Details of {}", manifest.name);
    if absent.iter().any(|requirement| !requirement.optional) {
        button.add_css_class("plugin-warning");
        name.push_str(", a required command is missing");
    }
    button.update_property(&[gtk::accessible::Property::Label(&name)]);
    button
}

/// One row per declared requirement: its name and version, Found / Missing / Optional, not
/// found / Not checked (only commands are looked up on `PATH`), its kind, how to fix a missing
/// required command, and its description as the row's tooltip. `None` when none is declared.
fn requirement_list(manifest: &PluginManifest, absent: &[&Requirement]) -> Option<GtkBox> {
    if manifest.requirements.is_empty() {
        return None;
    }
    let list = GtkBox::new(Orientation::Vertical, 8);
    list.add_css_class("plugin-requirements");
    for requirement in &manifest.requirements {
        let row = GtkBox::new(Orientation::Vertical, 1);
        row.add_css_class("plugin-requirement");
        row.set_tooltip_text(requirement.description.as_deref());
        let line = GtkBox::new(Orientation::Horizontal, 8);
        let name = legend_text(&requirement_name(requirement));
        name.set_hexpand(true);
        name.add_css_class("plugin-requirement-name");
        line.append(&name);
        let missing = absent.contains(&requirement);
        let (icon, text, tone) = if requirement.kind.as_str() != "command" {
            (None, "Not checked", "unchecked")
        } else if !missing {
            (Some("object-select-symbolic"), "Found", "found")
        } else if requirement.optional {
            (None, "Optional, not found", "unchecked")
        } else {
            (Some("window-close-symbolic"), "Missing", "missing")
        };
        let status = GtkBox::new(Orientation::Horizontal, 4);
        status.add_css_class("plugin-requirement-status");
        status.add_css_class(tone);
        status.set_valign(gtk::Align::Start);
        if let Some(icon) = icon {
            status.append(&Image::from_icon_name(icon));
        }
        status.append(&Label::new(Some(text)));
        if requirement.kind.as_str() != "command" {
            status.set_tooltip_text(Some("Only commands are looked up on PATH."));
        }
        line.append(&status);
        row.append(&line);
        let mut kind = sentence(requirement.kind.as_str());
        if requirement.optional {
            kind.push_str(" \u{b7} optional");
        }
        let kind = Label::new(Some(&kind));
        kind.set_xalign(0.0);
        kind.add_css_class("plugin-requirement-kind");
        row.append(&kind);
        if missing && !requirement.optional {
            let fix = muted_legend("Not found on PATH. Install it, then press Update plugins.");
            fix.set_margin_top(3);
            row.append(&fix);
        }
        list.append(&row);
    }
    Some(list)
}

/// One muted line after the plugin items standing for every skipped plugin folder; its popover
/// lists each folder with why it was skipped. `None` when nothing was skipped.
pub(crate) fn skipped_line(hub: &PluginHub) -> Option<gtk::MenuButton> {
    let skipped = hub.skipped();
    if skipped.is_empty() {
        return None;
    }
    let one = skipped.len() == 1;
    let title = if one {
        "1 plugin folder skipped".to_owned()
    } else {
        format!("{} plugin folders skipped", skipped.len())
    };
    let list = GtkBox::new(Orientation::Vertical, 8);
    list.add_css_class("plugin-skipped-list");
    for (folder, reason) in &skipped {
        let entry = GtkBox::new(Orientation::Vertical, 2);
        let name = legend_text(folder);
        name.add_css_class("plugin-skipped-folder");
        entry.append(&name);
        entry.append(&muted_legend(reason));
        list.append(&entry);
    }
    let fix = if one {
        "Fix its manifest, then press Update plugins."
    } else {
        "Fix each manifest, then press Update plugins."
    };
    let note = match (hub.root(), one) {
        (Some(root), true) => format!("This folder is in {}. {fix}", root.display()),
        (Some(root), false) => format!("These folders are in {}. {fix}", root.display()),
        (None, _) => fix.to_owned(),
    };
    let popover = legend_popover(&title, &[list.upcast(), muted_legend(&note).upcast()]);
    let caption = GtkBox::new(Orientation::Horizontal, 8);
    let label = Label::new(Some(&title));
    label.set_xalign(0.0);
    label.set_hexpand(true);
    label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    caption.append(&label);
    caption.append(&Image::from_icon_name("help-about-symbolic"));
    let line = gtk::MenuButton::new();
    line.set_child(Some(&caption));
    line.set_popover(Some(&popover));
    line.add_css_class("plugin-skipped");
    line.set_tooltip_text(Some(if one {
        "Show why it was skipped"
    } else {
        "Show why they were skipped"
    }));
    line.update_property(&[gtk::accessible::Property::Label(&title)]);
    Some(line)
}

enum Input {
    Text(Entry),
    Integer(gtk::SpinButton),
    Boolean(CheckButton),
}

struct FieldWidget {
    id: String,
    input: Input,
}

type Callback = Rc<dyn Fn(EditKind)>;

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
    plugin_model: gtk::StringList,
    action: gtk::DropDown,
    action_model: gtk::StringList,
    display_only: bool,
    description: Label,
    notice: Label,
    form: GtkBox,
    fields: RefCell<Vec<FieldWidget>>,
    plugin_ids: RefCell<Vec<String>>,
    /// What the second list offers for the selected plugin, in list order.
    offers: RefCell<Vec<Offer>>,
    /// A saved binding the installed plugins cannot show; kept verbatim until another action is chosen.
    preserved: RefCell<Option<PluginDisplay>>,
    /// The saved binding `populate` showed and the user has not replaced; a rescan that makes it
    /// unavailable must keep it instead of falling back to the first plugin and action.
    saved: RefCell<Option<PluginDisplay>>,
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
        let plugin_model = gtk::StringList::new(&[]);
        let plugin = gtk::DropDown::new(Some(plugin_model.clone()), gtk::Expression::NONE);
        let action_model = gtk::StringList::new(&[]);
        let action = gtk::DropDown::new(Some(action_model.clone()), gtk::Expression::NONE);
        // Plugin and action names are the plugin's own: long ones never widen the Inspector
        // (L-inspector-width), and neither does a notice naming a long plugin or action id.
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
        root.append(&crate::labeled(
            if display_only {
                "Plugin value and settings"
            } else {
                "Plugin action"
            },
            &action,
        ));
        root.append(&description);
        root.append(&notice);
        root.append(&form);
        let editor = Self(Rc::new(EditorState {
            root,
            hub: hub.clone(),
            plugin,
            plugin_model,
            action,
            action_model,
            display_only,
            description,
            notice,
            form,
            fields: RefCell::default(),
            plugin_ids: RefCell::default(),
            offers: RefCell::default(),
            preserved: RefCell::default(),
            saved: RefCell::default(),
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

    /// A choice was made.
    fn emit(&self) {
        self.emit_as(EditKind::Choice);
    }

    fn emit_as(&self, kind: EditKind) {
        if self.0.quiet.get() {
            return;
        }
        let callbacks: Vec<Callback> = self.0.changed.borrow().clone();
        for callback in callbacks {
            callback(kind);
        }
    }

    /// The user picked another plugin or action: any kept binding is replaced.
    fn user_chose(&self, plugin_changed: bool) {
        self.0.preserved.borrow_mut().take();
        self.0.saved.borrow_mut().take();
        let plugin = self.selected_plugin();
        let choice = if plugin_changed {
            None
        } else {
            self.selected_choice()
        };
        self.show(plugin.as_deref(), choice.as_ref(), None);
        self.emit();
    }

    fn selected_plugin(&self) -> Option<String> {
        let index = usize::try_from(self.0.plugin.selected()).ok()?;
        self.0.plugin_ids.borrow().get(index).cloned()
    }

    fn selected_offer(&self) -> Option<Offer> {
        let index = usize::try_from(self.0.action.selected()).ok()?;
        self.0.offers.borrow().get(index).cloned()
    }

    fn selected_choice(&self) -> Option<Choice> {
        self.selected_offer().map(|offer| offer.choice())
    }

    /// Re-reads the hub (after a rescan, an enable change or another control) and keeps what
    /// the user has chosen where it still exists.
    fn refresh(&self) {
        let kept = self.0.preserved.borrow().clone();
        match kept {
            Some(display) => self.populate_display(&display),
            None => {
                let saved = self.0.saved.borrow().clone();
                if let Some(saved) = saved.filter(|saved| {
                    let state = self.0.hub.display_state(saved);
                    !matches!(state, BindingState::Available)
                        && !(state == BindingState::Disabled && !self.0.display_only)
                }) {
                    self.populate_display(&saved);
                    return;
                }
                let (plugin, choice) = (self.selected_plugin(), self.selected_choice());
                let settings = self.current_settings();
                self.show(plugin.as_deref(), choice.as_ref(), Some(&settings));
            }
        }
    }

    /// Fills the plugin and action lists for the current control and selects the requested
    /// entries (or the first ones); returns whether the requested action was shown.
    fn show(
        &self,
        plugin: Option<&str>,
        choice: Option<&Choice>,
        settings: Option<&Settings>,
    ) -> bool {
        let state = &self.0;
        let was_quiet = state.quiet.replace(true);
        let all_plugins = state.hub.plugins();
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
        *state.plugin_ids.borrow_mut() = plugins.iter().map(|(m, _)| m.id.clone()).collect();
        state.plugin_model.splice(
            0,
            state.plugin_model.n_items(),
            &names.iter().map(String::as_str).collect::<Vec<_>>(),
        );
        let plugin_index = plugin
            .and_then(|id| plugins.iter().position(|(manifest, _)| manifest.id == id))
            .unwrap_or(0);
        state.plugin.set_selected(if plugins.is_empty() {
            gtk::INVALID_LIST_POSITION
        } else {
            plugin_index as u32
        });
        let control = state.hub.control();
        let offered: Vec<Offer> = plugins
            .get(plugin_index)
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
        let value_labels: &[PluginValue] = plugins
            .get(plugin_index)
            .map_or(&[], |(manifest, _)| manifest.values.as_slice());
        let labels: Vec<String> = offered
            .iter()
            .map(|offer| offer.label(value_labels, state.display_only))
            .collect();
        let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
        state
            .action_model
            .splice(0, state.action_model.n_items(), &labels);
        let offer_index = choice.and_then(|wanted| {
            offered
                .iter()
                .position(|candidate| candidate.choice() == *wanted)
        });
        let found = offer_index.is_some() || choice.is_none();
        let index = offer_index.unwrap_or(0);
        state.action.set_selected(if offered.is_empty() {
            gtk::INVALID_LIST_POSITION
        } else {
            index as u32
        });
        let chosen = offered.get(index).cloned();
        *state.offers.borrow_mut() = offered;
        self.build_form(chosen.as_ref(), settings);
        let disabled = plugins
            .get(plugin_index)
            .is_some_and(|(_, enabled)| !enabled);
        self.set_notice(if plugins.is_empty() {
            if state.display_only {
                "No enabled plugin display values are available. Enable a plugin with a declared display value."
            } else {
                "No plugins are installed. Add one to the plugin folder and rescan."
            }
        } else if chosen.is_none() {
            if state.display_only {
                "This plugin has no display value."
            } else {
                "This plugin has no actions for the selected control."
            }
        } else if disabled {
            if state.display_only {
                "This plugin is disabled. Its saved information stays selected, but no query runs until it is enabled."
            } else {
                "This plugin is disabled. The binding can be saved; enable the plugin in the sidebar to run it."
            }
        } else {
            ""
        });
        state.quiet.set(was_quiet);
        found
    }

    fn set_notice(&self, text: &str) {
        self.0.notice.set_text(text);
        self.0.notice.set_visible(!text.is_empty());
        crate::ui::clear_feedback(&self.0.notice);
        self.0.notice.add_css_class("feedback-warning");
    }

    fn build_form(&self, offer: Option<&Offer>, settings: Option<&Settings>) {
        let state = &self.0;
        while let Some(child) = state.form.first_child() {
            state.form.remove(&child);
        }
        state.fields.borrow_mut().clear();
        state
            .description
            .set_text(offer.and_then(Offer::description).unwrap_or(""));
        state
            .description
            .set_visible(!state.description.text().is_empty());
        let Some(offer) = offer else { return };
        for field in offer.fields() {
            let saved = settings.and_then(|settings| settings.get(field.id()));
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
                    let text = saved
                        .and_then(Value::as_str)
                        .or(default.as_deref())
                        .unwrap_or("");
                    entry.set_text(text);
                    let weak = Rc::downgrade(&self.0);
                    entry.connect_changed(move |_| {
                        if let Some(state) = weak.upgrade() {
                            Self(state).emit_as(EditKind::Text);
                        }
                    });
                    Input::Text(entry)
                }
                SettingField::Integer {
                    min, max, default, ..
                } => {
                    let spin = gtk::SpinButton::with_range(*min as f64, *max as f64, 1.0);
                    spin.set_hexpand(true);
                    let value = saved.and_then(Value::as_i64).or(*default).unwrap_or(0);
                    spin.set_value(value.clamp(*min, *max) as f64);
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
                    Input::Integer(spin)
                }
                SettingField::Boolean { default, .. } => {
                    let check = CheckButton::new();
                    check.set_active(saved.and_then(Value::as_bool).or(*default).unwrap_or(false));
                    let weak = Rc::downgrade(&self.0);
                    check.connect_toggled(move |_| {
                        if let Some(state) = weak.upgrade() {
                            Self(state).emit();
                        }
                    });
                    Input::Boolean(check)
                }
            };
            let widget: gtk::Widget = match &input {
                Input::Text(widget) => widget.clone().upcast(),
                Input::Integer(widget) => widget.clone().upcast(),
                Input::Boolean(widget) => widget.clone().upcast(),
            };
            state.form.append(&crate::labeled(field.label(), &widget));
            state.fields.borrow_mut().push(FieldWidget {
                id: field.id().to_owned(),
                input,
            });
        }
    }

    /// The form's values as settings; empty optional text is left out.
    fn current_settings(&self) -> Settings {
        let mut settings = Settings::new();
        for field in self.0.fields.borrow().iter() {
            let value = match &field.input {
                Input::Text(entry) if entry.text().is_empty() => continue,
                Input::Text(entry) => Value::from(entry.text().to_string()),
                Input::Integer(spin) => Value::from(spin_number(spin)),
                Input::Boolean(check) => Value::from(check.is_active()),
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
        let (plugin, choice, settings) = match display {
            PluginDisplay::Action(binding) => (
                binding.plugin_id.as_str(),
                Choice::Action(binding.action_id.clone()),
                &binding.settings,
            ),
            PluginDisplay::Value(binding) => (
                binding.plugin_id.as_str(),
                Choice::Value(binding.value_id.clone()),
                &binding.settings,
            ),
        };
        let shown = matches!(state, BindingState::Available | BindingState::Disabled)
            && (!self.0.display_only || state == BindingState::Available)
            && self.show(Some(plugin), Some(&choice), Some(settings));
        if shown {
            self.0.preserved.borrow_mut().take();
            *self.0.saved.borrow_mut() = Some(display.clone());
            return;
        }
        let state = if matches!(state, BindingState::Available | BindingState::Disabled) {
            match display {
                PluginDisplay::Action(_) => BindingState::UnknownAction,
                PluginDisplay::Value(_) => BindingState::UnknownValue,
            }
        } else {
            state
        };
        *self.0.preserved.borrow_mut() = Some(display.clone());
        self.show(None, None, None);
        // Nothing is selected, so choosing any entry (even the first) replaces the kept binding.
        let was_quiet = self.0.quiet.replace(true);
        self.0.plugin.set_selected(gtk::INVALID_LIST_POSITION);
        self.0.action.set_selected(gtk::INVALID_LIST_POSITION);
        self.build_form(None, None);
        self.0.quiet.set(was_quiet);
        let (plugin_id, saved_id) = match display {
            PluginDisplay::Action(binding) => (&binding.plugin_id, &binding.action_id),
            PluginDisplay::Value(binding) => (&binding.plugin_id, &binding.value_id),
        };
        let as_binding = PluginBinding::new(plugin_id, saved_id, settings.clone());
        let mut text = state.describe(&as_binding);
        if matches!(
            state,
            BindingState::UnknownAction | BindingState::UnknownValue
        ) {
            text = format!(
                "\"{plugin_id}/{saved_id}\" is not available for the selected control or plugin. The saved settings are kept until you choose another action."
            );
        }
        if self.0.display_only && state == BindingState::Disabled {
            self.set_notice("This plugin is disabled. The saved information binding and settings are kept; enable it to query the value.");
        } else {
            self.set_notice(&text);
        }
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
            return Ok(kept);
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
        match self.0.preserved.borrow().as_ref() {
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

    #[cfg(test)]
    pub(crate) fn field_count(&self) -> usize {
        self.0.fields.borrow().len()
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
        for field in self.0.fields.borrow().iter() {
            if let (true, Input::Text(entry)) = (field.id == id, &field.input) {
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
        for field in self.0.fields.borrow().iter() {
            if let (true, Input::Integer(spin)) = (field.id == id, &field.input) {
                spin.set_value(number as f64);
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn integer_range(&self, id: &str) -> Option<(f64, f64)> {
        self.0
            .fields
            .borrow()
            .iter()
            .find_map(|field| match &field.input {
                Input::Integer(spin) if field.id == id => Some(spin.range()),
                _ => None,
            })
    }
}
