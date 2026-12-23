//! Persistent app-local input layers and action planning.

use crate::{
    binding_editor::{control_triggers, ControlKind},
    device_model::{DeviceModel, PLUS},
    keyboard::{parse_chord, supported_key_names, Chord, Keyboard, Modifier},
    organization::PageNames,
    protocol::Event,
};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    process::{Child, Command},
    sync::Arc,
};

mod control_edit;
mod plugin_bindings;
pub(crate) mod root_lock;
mod touch_buttons;
mod touchscreen;

pub use control_edit::{ControlEdit, ControlSnapshot, RestoreError};
pub use plugin_bindings::PluginBindingCounts;
pub use touch_buttons::TouchButtonPresses;
pub(crate) use touchscreen::committed_layers;
pub use touchscreen::{MergeLoss, SectionSpan};

const VERSION: &str = "streamdeck-layers-v1";
pub const DEFAULT_LAYER: &str = "Base";
const LEGACY_DEFAULT_LAYER: &str = "default";
const MAX_LAYERS: usize = 64;
const MAX_FIELD: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SwipeDirection {
    Left,
    Right,
    Up,
    Down,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Trigger {
    KeyPress(u8),
    /// Optional exclusive physical keypad hold, recognized after two seconds.
    KeyHold(u8),
    EncoderPress(u8),
    Rotation(u8, i8),
    EncoderClockwise(u8),
    EncoderCounterClockwise(u8),
    TouchTap,
    TouchPress,
    TouchFlick,
    TouchSwipe(SwipeDirection),
    /// Tap on one of the four 200px sections of the touch strip.
    ZoneTap(u8),
    /// Press and hold on one of the four sections of the touch strip.
    ZonePress(u8),
    /// Touch on one of the capacitive buttons a model reports after its keys
    /// (the Stream Deck Neo's two), numbered from one. Stored as `tb:<n>`; a
    /// touch runs it once when it starts, and there is no hold.
    TouchButton(u8),
    /// The information window under the keys of a model whose window takes
    /// no touch (the Stream Deck Neo's). Stored as `window` on the keypad
    /// page; no input ever names it, so it runs nothing (its action is always
    /// `none`) and only carries the page's live information for the window.
    Window,
}

impl Trigger {
    pub fn from_event(event: &Event) -> Option<Self> {
        Self::from_event_for(&PLUS, event)
    }

    /// [`Self::from_event`] for the touch strip of `model`.
    pub fn from_event_for(model: &DeviceModel, event: &Event) -> Option<Self> {
        Self::event_triggers(model, event).into_iter().next()
    }

    fn event_triggers(model: &DeviceModel, event: &Event) -> Vec<Self> {
        match *event {
            // The model's touch buttons are reported as the indexes after its keys.
            Event::Key {
                index,
                pressed: true,
            } => match model.touch_button_at(index) {
                Some(number) => vec![Self::TouchButton(number)],
                None => one_based(index).map(Self::KeyPress).into_iter().collect(),
            },
            Event::EncoderButton {
                index,
                pressed: true,
            } => one_based(index)
                .map(Self::EncoderPress)
                .into_iter()
                .collect(),
            Event::Rotation { index, ticks } => {
                let Some(index) = one_based(index) else {
                    return Vec::new();
                };
                let mut triggers = vec![Self::Rotation(index, ticks)];
                if ticks > 0 {
                    triggers.push(Self::EncoderClockwise(index));
                } else if ticks < 0 {
                    triggers.push(Self::EncoderCounterClockwise(index));
                }
                triggers
            }
            // A section binding wins over the whole-strip binding.
            Event::TouchTap { x, .. } => model
                .zone_index_from_x(u32::from(x))
                .map(Self::ZoneTap)
                .into_iter()
                .chain([Self::TouchTap])
                .collect(),
            Event::TouchPress { x, .. } => model
                .zone_index_from_x(u32::from(x))
                .map(Self::ZonePress)
                .into_iter()
                .chain([Self::TouchPress])
                .collect(),
            Event::TouchFlick {
                start_x,
                start_y,
                end_x,
                end_y,
            } => {
                let mut triggers = Vec::new();
                if let Some(direction) = swipe_direction(start_x, start_y, end_x, end_y) {
                    triggers.push(Self::TouchSwipe(direction));
                }
                triggers.push(Self::TouchFlick);
                triggers
            }
            _ => Vec::new(),
        }
    }
}

/// Unbound horizontal swipes change touchscreen page: left shows the next
/// page, right the previous one. Any explicit binding takes precedence.
fn default_swipe_binding(event: &Event) -> Option<(Trigger, Action)> {
    use crate::features::{FeatureAction, TouchscreenAction};
    let Event::TouchFlick {
        start_x,
        start_y,
        end_x,
        end_y,
    } = *event
    else {
        return None;
    };
    let direction = swipe_direction(start_x, start_y, end_x, end_y)?;
    let page = match direction {
        SwipeDirection::Left => TouchscreenAction::NextPage,
        SwipeDirection::Right => TouchscreenAction::PreviousPage,
        _ => return None,
    };
    Some((
        Trigger::TouchSwipe(direction),
        Action::Feature(FeatureAction::Touchscreen(page)),
    ))
}

fn one_based(index: usize) -> Option<u8> {
    index.checked_add(1)?.try_into().ok()
}

fn swipe_direction(start_x: u16, start_y: u16, end_x: u16, end_y: u16) -> Option<SwipeDirection> {
    let dx = i32::from(end_x) - i32::from(start_x);
    let dy = i32::from(end_y) - i32::from(start_y);
    if dx == 0 && dy == 0 {
        return None;
    }
    if dx.abs() >= dy.abs() {
        if dx >= 0 {
            Some(SwipeDirection::Right)
        } else {
            Some(SwipeDirection::Left)
        }
    } else if dy > 0 {
        Some(SwipeDirection::Down)
    } else {
        Some(SwipeDirection::Up)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    None,
    SwitchLayer(String),
    Launch {
        executable: PathBuf,
        args: Vec<String>,
    },
    Command(String),
    KeyPress {
        key: String,
    },
    Shortcut {
        modifiers: Vec<String>,
        key: String,
    },
    Emit(String),
    Feature(crate::features::FeatureAction),
}

impl Action {
    /// The actions this binding runs: itself, or each action step of a multi
    /// action (waits are not actions).
    pub fn leaves(&self) -> Vec<&Action> {
        use crate::features::{FeatureAction, MultiStep};
        match self {
            Action::Feature(FeatureAction::Multi { steps }) => steps
                .iter()
                .filter_map(|step| match step {
                    MultiStep::Action(action) => Some(action),
                    MultiStep::Wait { .. } => None,
                })
                .collect(),
            other => vec![other],
        }
    }

    /// Rebuild the action by mapping itself, or each action step of a multi
    /// action in order; waits are kept. The first error stops the mapping.
    ///
    /// # Errors
    /// The first error `map` returns.
    pub fn try_map_leaves<E>(
        self,
        mut map: impl FnMut(Action) -> Result<Action, E>,
    ) -> Result<Action, E> {
        use crate::features::{FeatureAction, MultiStep};
        match self {
            Action::Feature(FeatureAction::Multi { steps }) => {
                let steps = steps
                    .into_iter()
                    .map(|step| match step {
                        MultiStep::Action(action) => map(action).map(MultiStep::Action),
                        wait @ MultiStep::Wait { .. } => Ok(wait),
                    })
                    .collect::<Result<_, _>>()?;
                Ok(Action::Feature(FeatureAction::Multi { steps }))
            }
            other => map(other),
        }
    }

    /// [`Self::try_map_leaves`] for a mapping that cannot fail.
    pub fn map_leaves(self, mut map: impl FnMut(Action) -> Action) -> Action {
        match self.try_map_leaves(|action| Ok::<_, std::convert::Infallible>(map(action))) {
            Ok(action) => action,
            Err(never) => match never {},
        }
    }

    /// The action without the leaves `drop` selects: `None` when a plain
    /// action is dropped, or when a multi action has no action step left.
    /// A multi action keeps its other steps, waits included, in order.
    pub fn without_steps(self, mut drop: impl FnMut(&Action) -> bool) -> Option<Action> {
        use crate::features::{FeatureAction, MultiStep};
        match self {
            Action::Feature(FeatureAction::Multi { steps }) => {
                let steps: Vec<_> = steps
                    .into_iter()
                    .filter(|step| !matches!(step, MultiStep::Action(action) if drop(action)))
                    .collect();
                steps
                    .iter()
                    .any(|step| matches!(step, MultiStep::Action(_)))
                    .then_some(Action::Feature(FeatureAction::Multi { steps }))
            }
            other => (!drop(&other)).then_some(other),
        }
    }
}

/// Whether `action` is a Go to page whose target `missing` selects.
fn switches_to(action: &Action, missing: impl Fn(&str) -> bool) -> bool {
    matches!(action, Action::SwitchLayer(target) if missing(target))
}

/// Drop the bindings, or the multi action steps, that go to a page `missing`
/// selects. Returns each changed trigger in order, with `true` when its whole
/// binding was removed and `false` when only steps of it were.
fn drop_switches(
    bindings: &mut BTreeMap<Trigger, Action>,
    missing: impl Fn(&str) -> bool,
) -> Vec<(Trigger, bool)> {
    drop_leaves(bindings, |leaf| switches_to(leaf, &missing))
}

/// Drop the bindings, or the multi action steps, whose action `drop` selects
/// (see [`Action::without_steps`]). Returns each changed trigger in order,
/// with `true` when its whole binding was removed and `false` when only steps
/// of it were.
fn drop_leaves(
    bindings: &mut BTreeMap<Trigger, Action>,
    drop: impl Fn(&Action) -> bool,
) -> Vec<(Trigger, bool)> {
    let mut changed = Vec::new();
    bindings.retain(|trigger, action| {
        if !action.leaves().into_iter().any(&drop) {
            return true;
        }
        let taken = std::mem::replace(action, Action::None);
        match taken.without_steps(&drop) {
            Some(kept) => {
                *action = kept;
                changed.push((trigger.clone(), false));
                true
            }
            None => {
                changed.push((trigger.clone(), true));
                false
            }
        }
    });
    changed
}

/// Optional follow-up of any binding: move once to the page stored in layer
/// `layer` (its key names the profile, folder and page) after `seconds`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageReturn {
    pub layer: String,
    pub seconds: u32,
}

impl PageReturn {
    /// # Errors
    /// Rejects invalid layer names and delays outside 1 second to 24 hours.
    pub fn validate(&self) -> io::Result<()> {
        validate_name(&self.layer)?;
        if !(1..=86_400).contains(&self.seconds) {
            return Err(invalid(
                "return delay must be between 1 second and 24 hours",
            ));
        }
        Ok(())
    }
}

/// Why [`LayerStore::restore_removed`] refused: the control changed after its removal.
pub const RESTORE_CONFLICT: &str = "this control was changed after it was removed";

/// What a control displays, stored independently from its action binding.
pub type DisplayBinding = DisplayBindingKind;

/// Built-in information remains represented by its existing source id; plugin values and named
/// OBS meters and volumes carry their own per-control settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DisplayBindingKind {
    Source(crate::info::InfoSource),
    Plugin(crate::plugins::PluginBinding),
    /// A standalone plugin value with this control's settings.
    PluginValue(crate::plugins::PluginValueBinding),
    /// The live signal meter of an OBS audio input.
    ObsMeter {
        input: String,
    },
    /// The fader level and mute state of an OBS audio input; stored as its own kind.
    ObsVolume {
        input: String,
    },
}

/// A binding taken out by [`LayerStore::unbind_control`], with its metadata.
#[derive(Clone, Debug, PartialEq)]
pub struct RemovedBinding {
    /// The configuration that owned it: the layer, or the touchscreen page.
    pub layer: String,
    pub trigger: Trigger,
    pub action: Action,
    /// Whether an action row existed; `Action::None` can itself be a stored override.
    pub had_action: bool,
    pub page_return: Option<PageReturn>,
    /// Built-in information source, retained in its original public form.
    pub info: Option<crate::info::InfoSource>,
    /// Full independent display binding, including plugin settings and named OBS inputs.
    pub display: Option<DisplayBinding>,
}

#[derive(Clone, Debug)]
pub struct Layer {
    pub name: String,
    pub bindings: BTreeMap<Trigger, Action>,
    pub returns: BTreeMap<Trigger, PageReturn>,
    pub displays: BTreeMap<Trigger, DisplayBinding>,
    /// Merged touch sections of a touch page, sorted and never overlapping
    /// (see [`LayerStore::merge_sections`]); always empty on a keypad layer.
    pub merged: Vec<SectionSpan>,
}

#[derive(Clone, Debug)]
pub struct LayerStore {
    conflicts: Vec<ConfigConflict>,
    kept: Vec<KeptRow>,
    root: PathBuf,
    layers: BTreeMap<String, Layer>,
    active: String,
    diagnostics: Vec<String>,
    touchscreens: touchscreen::Touchscreens,
    model: &'static DeviceModel,
    /// Which opening this is and what it removed since, to refuse stale Undo steps.
    lineage: control_edit::Lineage,
    /// What the pages are called where one is chosen or named. Never stored: whoever holds the
    /// organization sets it, and without it a page reads as its layer key.
    page_names: PageNameCell,
}

/// The pages' names, replaceable through a shared reference, so naming them never needs the
/// store for writing. Only ever swapped whole: a panic cannot leave them half written.
#[derive(Clone, Debug, Default)]
struct PageNameCell(RefCell<Arc<PageNames>>);

impl std::panic::RefUnwindSafe for PageNameCell {}

#[cfg(test)]
thread_local! {
    pub(crate) static INTERRUPT_TOUCH_SAVE: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
}

impl LayerStore {
    pub fn open() -> io::Result<Self> {
        Self::open_at(crate::device_roots::data_root(&PLUS)?)
    }

    pub fn open_at(root: impl Into<PathBuf>) -> io::Result<Self> {
        Self::open_at_model(root, &PLUS)
    }

    /// [`Self::open_at`] for a store that accepts the controls of `model`.
    ///
    /// A save another writer of `root` is running is waited for, never touched. A save that died
    /// is repaired; where the folder cannot be written, what it replaced is read instead.
    ///
    /// # Errors
    /// Filesystem errors, an unreadable save journal, and `ErrorKind::TimedOut` while another
    /// writer does not finish.
    pub fn open_at_model(
        root: impl Into<PathBuf>,
        model: &'static DeviceModel,
    ) -> io::Result<Self> {
        let root = root.into();
        crate::device_roots::ensure_root_fits(&root, model)?;
        fs::create_dir_all(&root)?;
        // Held until the files are read and cleaned up: no save is half done meanwhile, and the
        // clean-up cannot overwrite a newer one.
        let lock = root_lock::acquire(&root)?;
        let committed = touchscreen::settle(&root, &lock)?;
        let mut store = Self {
            root,
            layers: BTreeMap::new(),
            active: DEFAULT_LAYER.into(),
            diagnostics: Vec::new(),
            conflicts: Vec::new(),
            kept: Vec::new(),
            touchscreens: touchscreen::Touchscreens::default(),
            model,
            lineage: control_edit::Lineage::new(),
            page_names: PageNameCell::default(),
        };
        store.layers.insert(
            DEFAULT_LAYER.into(),
            Layer {
                name: DEFAULT_LAYER.into(),
                bindings: BTreeMap::new(),
                returns: BTreeMap::new(),
                displays: BTreeMap::new(),
                merged: Vec::new(),
            },
        );
        store.load(committed.as_deref())?;
        match touchscreen::Touchscreens::load(&store.root, &store.layers, model) {
            Ok(touchscreens) => store.touchscreens = touchscreens,
            Err(error) => {
                store.diagnostics.push(touchscreen::diagnostic(&error));
                store.touchscreens.invalid = true;
            }
        }
        Ok(store)
    }
    pub fn names(&self) -> Vec<String> {
        let mut names: Vec<_> = self.layers.keys().cloned().collect();
        if let Some(base) = names.iter().position(|name| name == DEFAULT_LAYER) {
            names.swap(0, base);
        }
        names
    }
    pub fn active(&self) -> &str {
        &self.active
    }
    /// The device model whose controls this store accepts.
    pub fn model(&self) -> &'static DeviceModel {
        self.model
    }

    /// What to show for a page's layer key.
    pub fn page_names(&self) -> Arc<PageNames> {
        Arc::clone(&self.page_names.0.borrow())
    }
    /// Takes the pages' names from the organization; `true` when they differ from those held.
    pub fn set_page_names(&self, names: PageNames) -> bool {
        let changed = **self.page_names.0.borrow() != names;
        if changed {
            self.page_names.0.replace(Arc::new(names));
        }
        changed
    }

    /// Shared storage root for organization and integration settings.
    pub fn root(&self) -> &Path {
        &self.root
    }
    pub fn diagnostics(&self) -> &[String] {
        &self.diagnostics
    }
    /// Whether `touchscreen.json` could not be used (one of the [`Self::diagnostics`] says why):
    /// it is left as it is and nothing can be saved until it is readable.
    pub fn touchscreen_invalid(&self) -> bool {
        self.touchscreens.invalid
    }
    /// Button settings removed while loading; also written to the conflict log.
    pub fn conflicts(&self) -> &[ConfigConflict] {
        &self.conflicts
    }
    pub fn layers(&self) -> &BTreeMap<String, Layer> {
        &self.layers
    }
    pub fn select(&mut self, name: &str) -> bool {
        if self.layers.contains_key(name) {
            self.active = name.into();
            true
        } else {
            false
        }
    }
    pub fn create(&mut self, name: &str) -> io::Result<()> {
        let name = name.trim();
        validate_name(name)?;
        if self.has_configuration_owner(name) || self.layers.len() >= MAX_LAYERS {
            return Err(invalid("duplicate layer or layer limit reached"));
        }
        self.layers.insert(
            name.into(),
            Layer {
                name: name.into(),
                bindings: BTreeMap::new(),
                returns: BTreeMap::new(),
                displays: BTreeMap::new(),
                merged: Vec::new(),
            },
        );
        Ok(())
    }
    pub fn remove(&mut self, name: &str) -> io::Result<bool> {
        if name == DEFAULT_LAYER || !self.layers.contains_key(name) {
            return Ok(false);
        }
        self.layers.remove(name).expect("checked");
        self.lineage.note_removed(name);
        self.kept.retain(|row| row.layer != name);
        self.touchscreens.remove_references(name);
        for layer in self.layers.values_mut() {
            drop_switches(&mut layer.bindings, |target| target == name);
            layer.returns.retain(|_, value| value.layer != name);
        }
        if self.active == name {
            self.active = DEFAULT_LAYER.into();
        }
        Ok(true)
    }
    pub fn bind(&mut self, layer: &str, trigger: Trigger, action: Action) -> io::Result<()> {
        let owner = self
            .binding_layer(layer, &trigger)
            .ok_or_else(|| invalid("unknown layer"))?
            .name
            .clone();
        self.bind_configuration(&owner, trigger.clone(), action)?;
        // Only the row this binding replaces goes: the one on the configuration that now holds
        // the binding. A row kept on a keypad layer for a trigger that a touch page owns now is
        // the old page's, and stays.
        self.forget_kept_binding(&owner, &trigger);
        Ok(())
    }

    /// Address an exact stored owner, without redirecting legacy touch rows.
    /// Bundle audio relocation must rewrite selected and unselected pages alike.
    pub(crate) fn bind_configuration(
        &mut self,
        owner: &str,
        trigger: Trigger,
        action: Action,
    ) -> io::Result<()> {
        validate_trigger(self.model, &trigger)?;
        validate_action(&action)?;
        validate_binding_action(&trigger, &action)?;
        let multi = matches!(
            action,
            Action::Feature(crate::features::FeatureAction::Multi { .. })
        );
        let action = normalize_step_keys(action)?;
        if multi {
            // Normalized key names must still fit the stored multi action.
            validate_action(&action)?;
        }
        if action
            .leaves()
            .into_iter()
            .any(|leaf| switches_to(leaf, |target| !self.layers.contains_key(target)))
        {
            return Err(invalid("unknown target layer"));
        }
        let data = if self.layers.contains_key(owner) {
            self.layers.get_mut(owner)
        } else {
            self.touchscreens.page_mut(owner)
        }
        .ok_or_else(|| invalid("unknown configuration owner"))?;
        data.check_not_merged_away(&trigger)?;
        data.bindings.insert(trigger, action);
        Ok(())
    }
    /// Remove only the action and its page return, leaving an independent information binding
    /// untouched.
    pub fn unbind_action(&mut self, layer: &str, trigger: &Trigger) -> io::Result<Option<Action>> {
        if self.binding_layer(layer, trigger).is_none() {
            return Err(invalid("unknown layer"));
        }
        validate_trigger(self.model, trigger)?;
        let data = self.binding_layer_mut(layer, trigger).expect("checked");
        data.returns.remove(trigger);
        if needs_entry_for_information(trigger) {
            // The window's reading cannot outlive its entry.
            data.displays.remove(trigger);
        }
        let removed = data.bindings.remove(trigger);
        let owner = data.name.clone();
        self.forget_kept_binding(&owner, trigger);
        Ok(removed)
    }

    pub fn unbind(&mut self, layer: &str, trigger: &Trigger) -> io::Result<bool> {
        if self.binding_layer(layer, trigger).is_none() {
            return Err(invalid("unknown layer"));
        }
        validate_trigger(self.model, trigger)?;
        let data = self.binding_layer_mut(layer, trigger).expect("checked");
        data.returns.remove(trigger);
        data.displays.remove(trigger);
        let removed = data.bindings.remove(trigger).is_some();
        let owner = data.name.clone();
        self.forget_kept_control(&owner, trigger);
        Ok(removed)
    }
    /// Remove every trigger of one control, with its page returns and live
    /// information, and return what was removed so it can be restored.
    ///
    /// Nothing is changed when the layer is unknown or the control is invalid.
    ///
    /// # Errors
    /// Unknown layers and control numbers outside the hardware range.
    pub fn unbind_control(
        &mut self,
        layer: &str,
        control: ControlKind,
        number: u8,
    ) -> io::Result<Vec<RemovedBinding>> {
        let triggers =
            control_triggers(self, layer, control, number).map_err(|error| invalid(&error.0))?;
        for trigger in &triggers {
            validate_trigger(self.model, trigger)?;
            if self.binding_layer(layer, trigger).is_none() {
                return Err(invalid("unknown layer"));
            }
        }
        // Everything is validated: the removal below cannot fail halfway.
        let mut removed = Vec::new();
        for trigger in triggers {
            let Some(data) = self.binding_layer_mut(layer, &trigger) else {
                continue;
            };
            let owner = data.name.clone();
            let page_return = data.returns.remove(&trigger);
            let display = data.displays.remove(&trigger);
            let action = data.bindings.remove(&trigger);
            let had_action = action.is_some();
            let info = display.as_ref().and_then(|binding| match binding {
                DisplayBindingKind::Source(source) => Some(*source),
                DisplayBindingKind::Plugin(_)
                | DisplayBindingKind::PluginValue(_)
                | DisplayBindingKind::ObsMeter { .. }
                | DisplayBindingKind::ObsVolume { .. } => None,
            });
            if had_action || page_return.is_some() || display.is_some() {
                removed.push(RemovedBinding {
                    layer: owner.clone(),
                    trigger: trigger.clone(),
                    action: action.unwrap_or(Action::None),
                    had_action,
                    page_return,
                    info,
                    display,
                });
            }
            self.forget_kept_control(&owner, &trigger);
        }
        Ok(removed)
    }
    /// Put back what [`LayerStore::unbind_control`] removed. All or nothing:
    /// a failure leaves the store as it was.
    ///
    /// Refuses (changing nothing) when any trigger it would restore has been
    /// bound, or given a return or display, since the removal.
    ///
    /// # Errors
    /// `ErrorKind::AlreadyExists` ([`RESTORE_CONFLICT`]) after such an edit;
    /// otherwise owners, pages or actions that no longer validate.
    pub fn restore_removed(&mut self, removed: &[RemovedBinding]) -> io::Result<()> {
        self.restore_removed_rows(removed)
    }
    /// Set or clear the page return that follows an existing binding.
    ///
    /// # Errors
    /// Unknown layers, invalid values and triggers without a binding.
    pub fn set_return(
        &mut self,
        layer: &str,
        trigger: &Trigger,
        value: Option<PageReturn>,
    ) -> io::Result<()> {
        validate_trigger(self.model, trigger)?;
        if let Some(value) = &value {
            value.validate()?;
            if !self.layers.contains_key(&value.layer) {
                return Err(invalid("unknown return page"));
            }
        }
        let data = self
            .binding_layer_mut(layer, trigger)
            .ok_or_else(|| invalid("unknown layer"))?;
        match value {
            Some(value) => {
                if !data.bindings.contains_key(trigger) {
                    return Err(invalid("no binding for this control"));
                }
                data.returns.insert(trigger.clone(), value);
            }
            None => {
                data.returns.remove(trigger);
            }
        }
        Ok(())
    }
    /// Set or clear the live information drawn on a display-capable trigger. This does not
    /// create, clear or require an action binding.
    ///
    /// # Errors
    /// Unknown layers or triggers that cannot display information.
    pub fn set_info(
        &mut self,
        layer: &str,
        trigger: &Trigger,
        value: Option<crate::info::InfoSource>,
    ) -> io::Result<()> {
        self.set_display(layer, trigger, value.map(DisplayBindingKind::Source))
    }

    /// Set or clear an independent plugin-value or named OBS-meter binding.
    ///
    /// # Errors
    /// Unknown layers, non-display triggers, invalid plugin settings or OBS input names.
    pub fn set_information(
        &mut self,
        layer: &str,
        trigger: &Trigger,
        value: Option<crate::info::InformationBinding>,
    ) -> io::Result<()> {
        let value = value
            .map(|value| {
                value.validate()?;
                Ok::<_, io::Error>(match value {
                    crate::info::InformationBinding::Plugin { binding } => {
                        DisplayBindingKind::Plugin(binding)
                    }
                    crate::info::InformationBinding::PluginValue { binding } => {
                        DisplayBindingKind::PluginValue(binding)
                    }
                    crate::info::InformationBinding::ObsMeter { input } => {
                        DisplayBindingKind::ObsMeter { input }
                    }
                    crate::info::InformationBinding::ObsVolume { input } => {
                        DisplayBindingKind::ObsVolume { input }
                    }
                })
            })
            .transpose()?;
        self.set_display(layer, trigger, value)
    }

    pub fn set_display(
        &mut self,
        layer: &str,
        trigger: &Trigger,
        value: Option<DisplayBindingKind>,
    ) -> io::Result<()> {
        if let Some(binding) = &value {
            match binding {
                DisplayBindingKind::Source(_) => {}
                DisplayBindingKind::Plugin(binding) => binding
                    .validate()
                    .map_err(|error| invalid(&error.to_string()))?,
                DisplayBindingKind::PluginValue(binding) => binding
                    .validate()
                    .map_err(|error| invalid(&error.to_string()))?,
                DisplayBindingKind::ObsMeter { input }
                | DisplayBindingKind::ObsVolume { input } => {
                    crate::obs::ObsAction::ToggleMute(input.clone()).validate()?;
                }
            }
        }
        validate_trigger(self.model, trigger)?;
        if value.is_some() && !shows_information(trigger) {
            return Err(invalid(
                "live information is available on keys, dials and the touch strip only",
            ));
        }
        // An entry this build cannot read is an entry all the same.
        let unreadable_entry = self
            .binding_layer(layer, trigger)
            .is_some_and(|data| has_kept_binding(&self.kept, &data.name, trigger));
        let data = self
            .binding_layer_mut(layer, trigger)
            .ok_or_else(|| invalid("unknown layer"))?;
        data.check_not_merged_away(trigger)?;
        if value.is_some()
            && needs_entry_for_information(trigger)
            && !data.bindings.contains_key(trigger)
            && !unreadable_entry
        {
            return Err(invalid("no binding for this control"));
        }
        let owner = data.name.clone();
        match value {
            Some(binding) => {
                data.displays.insert(trigger.clone(), binding);
            }
            None => {
                data.displays.remove(trigger);
            }
        }
        self.kept.retain(|row| {
            !(row.kind == KeptKind::Info && row.is_for(trigger) && row.layer == owner)
        });
        Ok(())
    }

    pub fn display_binding(&self, layer: &str, trigger: &Trigger) -> Option<DisplayBinding> {
        self.binding_layer(layer, trigger)?
            .displays
            .get(trigger)
            .cloned()
    }

    pub fn info_source(&self, layer: &str, trigger: &Trigger) -> Option<crate::info::InfoSource> {
        match self.binding_layer(layer, trigger)?.displays.get(trigger)? {
            DisplayBindingKind::Source(source) => Some(*source),
            DisplayBindingKind::Plugin(_)
            | DisplayBindingKind::PluginValue(_)
            | DisplayBindingKind::ObsMeter { .. }
            | DisplayBindingKind::ObsVolume { .. } => None,
        }
    }

    pub fn information(
        &self,
        layer: &str,
        trigger: &Trigger,
    ) -> Option<crate::info::InformationBinding> {
        match self.binding_layer(layer, trigger)?.displays.get(trigger)? {
            DisplayBindingKind::Source(_) => None,
            DisplayBindingKind::Plugin(binding) => Some(crate::info::InformationBinding::Plugin {
                binding: binding.clone(),
            }),
            DisplayBindingKind::PluginValue(binding) => {
                Some(crate::info::InformationBinding::PluginValue {
                    binding: binding.clone(),
                })
            }
            DisplayBindingKind::ObsMeter { input } => {
                Some(crate::info::InformationBinding::ObsMeter {
                    input: input.clone(),
                })
            }
            DisplayBindingKind::ObsVolume { input } => {
                Some(crate::info::InformationBinding::ObsVolume {
                    input: input.clone(),
                })
            }
        }
    }
    /// Information drawn on one section of the touch strip: a dial's own
    /// section (press, then turns) or a tap or hold on that section. A
    /// merged section draws only its own tap's or hold's, never that of the
    /// dials under it (see [`Self::section_triggers`]).
    pub fn zone_info_source(&self, layer: &str, zone: u8) -> Option<crate::info::InfoSource> {
        self.section_triggers(layer, zone)
            .iter()
            .find_map(|trigger| self.info_source(layer, trigger))
    }
    pub fn zone_information(
        &self,
        layer: &str,
        zone: u8,
    ) -> Option<crate::info::InformationBinding> {
        self.section_triggers(layer, zone)
            .iter()
            .find_map(|trigger| self.information(layer, trigger))
    }
    /// Every built-in source used by any layer, so the reader knows what to poll.
    pub fn info_sources(&self) -> std::collections::BTreeSet<crate::info::InfoSource> {
        self.configurations()
            .flat_map(|layer| layer.displays.values())
            .filter_map(|binding| match binding {
                DisplayBindingKind::Source(source) => Some(*source),
                DisplayBindingKind::Plugin(_)
                | DisplayBindingKind::PluginValue(_)
                | DisplayBindingKind::ObsMeter { .. }
                | DisplayBindingKind::ObsVolume { .. } => None,
            })
            .collect()
    }
    pub fn page_return(&self, layer: &str, trigger: &Trigger) -> Option<PageReturn> {
        self.binding_layer(layer, trigger)?
            .returns
            .get(trigger)
            .cloned()
    }
    /// Swap two keypad bindings, including optional hold actions and metadata,
    /// in memory without persisting the layer store.
    ///
    /// # Errors
    /// Returns an error for an unknown layer or keys the model does not have.
    pub fn swap_keys(&mut self, layer: &str, first: u8, second: u8) -> io::Result<()> {
        validate_trigger(self.model, &Trigger::KeyPress(first))?;
        validate_trigger(self.model, &Trigger::KeyPress(second))?;
        let data = self
            .layers
            .get_mut(layer)
            .ok_or_else(|| invalid("unknown layer"))?;
        if first == second {
            return Ok(());
        }
        for (first, second) in [
            (Trigger::KeyPress(first), Trigger::KeyPress(second)),
            (Trigger::KeyHold(first), Trigger::KeyHold(second)),
        ] {
            let first_return = data.returns.remove(&first);
            let second_return = data.returns.remove(&second);
            if let Some(value) = first_return {
                data.returns.insert(second.clone(), value);
            }
            if let Some(value) = second_return {
                data.returns.insert(first.clone(), value);
            }
            let first_display = data.displays.remove(&first);
            let second_display = data.displays.remove(&second);
            if let Some(value) = first_display {
                data.displays.insert(second.clone(), value);
            }
            if let Some(value) = second_display {
                data.displays.insert(first.clone(), value);
            }
            let bindings = &mut data.bindings;
            let first_action = bindings.remove(&first);
            let second_action = bindings.remove(&second);
            if let Some(action) = first_action {
                bindings.insert(second, action);
            }
            if let Some(action) = second_action {
                bindings.insert(first, action);
            }
        }
        Ok(())
    }

    pub fn matching_action(&self, event: &Event) -> Option<Action> {
        self.matching_binding(event).map(|(_, action)| action)
    }

    /// Return the winning trigger as well as its action for per-binding state.
    /// A tap or press anywhere in a merged touch section runs the merged
    /// section's (stored on its first section).
    pub fn matching_binding(&self, event: &Event) -> Option<(Trigger, Action)> {
        Trigger::event_triggers(self.model, event)
            .into_iter()
            .map(|trigger| self.merged_trigger(&self.active, trigger))
            .find_map(|trigger| {
                self.binding(&self.active, &trigger)
                    .map(|action| (trigger, action))
            })
            .or_else(|| default_swipe_binding(event))
    }
    pub fn apply_switch(&mut self, target: &str) -> bool {
        self.select(target)
    }
    /// Log the removed and kept settings. Removed ones are rewritten away so the
    /// application keeps starting; kept ones are written back unchanged on every
    /// save. Failures here must never block startup.
    fn record_conflicts(&mut self, conflicts: Vec<ConfigConflict>) {
        if let Err(error) = log_conflicts(&self.root, &conflicts) {
            eprintln!("Could not write {CONFLICT_LOG}: {error}");
        }
        for conflict in &conflicts {
            let action = if conflict.kept { "Kept" } else { "Removed" };
            eprintln!(
                "{action} button setting {} in {:?}: {}",
                conflict.control, conflict.layer, conflict.reason
            );
        }
        let removed = conflicts.iter().any(|conflict| !conflict.kept);
        self.conflicts = conflicts;
        if removed {
            // Loading holds the root already.
            if let Err(error) = self.persist_held() {
                eprintln!("Could not save the cleaned layer configuration: {error}");
            }
        }
    }
    fn forget_kept_binding(&mut self, layer: &str, trigger: &Trigger) {
        self.kept.retain(|row| {
            !(row.layer == layer
                && row.is_for(trigger)
                && matches!(row.kind, KeptKind::Binding | KeptKind::PageReturn))
        });
    }
    fn forget_kept_control(&mut self, layer: &str, trigger: &Trigger) {
        self.kept
            .retain(|row| !(row.layer == layer && row.is_for(trigger)));
    }
    /// Read `path`, the committed `layers.conf`; there is none before the first save.
    fn load(&mut self, path: Option<&Path>) -> io::Result<()> {
        let Some(path) = path else {
            return Ok(());
        };
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e),
        };
        let parsed = parse(self.model, &text);
        match parsed {
            Ok((layers, active, conflicts, kept)) => {
                self.layers = layers;
                self.kept = kept;
                self.active = if self.layers.contains_key(&active) {
                    active
                } else {
                    DEFAULT_LAYER.into()
                };
                if !conflicts.is_empty() {
                    self.record_conflicts(conflicts);
                }
            }
            Err(message) => self
                .diagnostics
                .push(format!("{message}; using the default layer")),
        }
        Ok(())
    }
    /// Save `layers.conf`, together with `touchscreen.json` when there are touch pages: after a
    /// crash at any point both are the old ones or both the new ones.
    ///
    /// # Errors
    /// Encoding and filesystem errors, and `ErrorKind::TimedOut` while another save, import or
    /// open of this root does not finish.
    pub fn persist(&self) -> io::Result<()> {
        let _lock = root_lock::acquire(&self.root)?;
        self.persist_held()
    }

    /// [`Self::persist`] for a caller that already holds the root.
    fn persist_held(&self) -> io::Result<()> {
        let mut text = format!("{VERSION}\nactive\t{}\n", hex(self.active.as_bytes()));
        for layer in self.layers.values() {
            text.push_str(&format!("layer\t{}\n", hex(layer.name.as_bytes())));
            for (trigger, action) in &layer.bindings {
                text.push_str(&format!(
                    "binding\t{}\t{}\t{}\n",
                    hex(layer.name.as_bytes()),
                    encode_trigger(trigger),
                    encode_action(action)?
                ));
            }
            for (trigger, value) in &layer.returns {
                text.push_str(&format!(
                    "pagereturn\t{}\t{}\t{}\t{}\n",
                    hex(layer.name.as_bytes()),
                    encode_trigger(trigger),
                    hex(value.layer.as_bytes()),
                    value.seconds
                ));
            }
            for (trigger, binding) in &layer.displays {
                match binding {
                    DisplayBindingKind::Source(source) => text.push_str(&format!(
                        "info\t{}\t{}\t{}\n",
                        hex(layer.name.as_bytes()),
                        encode_trigger(trigger),
                        source.id()
                    )),
                    DisplayBindingKind::Plugin(_)
                    | DisplayBindingKind::PluginValue(_)
                    | DisplayBindingKind::ObsMeter { .. }
                    | DisplayBindingKind::ObsVolume { .. } => {
                        text.push_str(&format!(
                            "info2\t{}\t{}\t{}\n",
                            hex(layer.name.as_bytes()),
                            encode_trigger(trigger),
                            encode_display_binding(binding)?
                        ));
                    }
                }
            }
            for row in self.kept.iter().filter(|row| row.layer == layer.name) {
                text.push_str(&row.row);
                text.push('\n');
            }
        }
        self.touchscreens
            .persist_with_layers(&self.root, text.as_bytes())
    }
}

fn validate_name(name: &str) -> io::Result<()> {
    if name.is_empty() || name.len() > 64 || name.chars().any(char::is_control) {
        Err(invalid("layer names must be 1-64 printable characters"))
    } else {
        Ok(())
    }
}
/// Keys draw information on their image; dials and touch sections draw it on
/// their section of the touch strip.
fn shows_information(trigger: &Trigger) -> bool {
    matches!(
        trigger,
        Trigger::KeyPress(_)
            | Trigger::EncoderPress(_)
            | Trigger::EncoderClockwise(_)
            | Trigger::EncoderCounterClockwise(_)
            | Trigger::ZoneTap(_)
            | Trigger::ZonePress(_)
            | Trigger::Window
    )
}
/// Keys, dials and touch sections can show information with no action. The Neo's information
/// window keeps its established rule: its reading needs the window's own (action-less) entry.
fn needs_entry_for_information(trigger: &Trigger) -> bool {
    *trigger == Trigger::Window
}
fn validate_trigger(model: &DeviceModel, t: &Trigger) -> io::Result<()> {
    match t {
        Trigger::KeyPress(n) | Trigger::KeyHold(n) if !model.is_valid_key(*n) => {
            Err(invalid("key index out of range"))
        }
        Trigger::EncoderPress(n)
        | Trigger::Rotation(n, _)
        | Trigger::EncoderClockwise(n)
        | Trigger::EncoderCounterClockwise(n)
            if !model.is_valid_dial(*n) =>
        {
            Err(invalid("dial index out of range"))
        }
        Trigger::ZoneTap(n) | Trigger::ZonePress(n) if !model.is_valid_zone(*n) => {
            Err(invalid("touch section out of range"))
        }
        Trigger::TouchButton(n) if !model.is_valid_touch_button(*n) => {
            Err(invalid("touch button out of range"))
        }
        Trigger::Window if !model.has_info_window() => {
            Err(invalid("this device has no information window"))
        }
        Trigger::TouchTap | Trigger::TouchPress | Trigger::TouchFlick | Trigger::TouchSwipe(_)
            if !model.has_touch() =>
        {
            Err(invalid("this device has no touch strip"))
        }
        Trigger::Rotation(_, 0) => Err(invalid("rotation ticks cannot be zero")),
        _ => Ok(()),
    }
}
fn validate_action(a: &Action) -> io::Result<()> {
    match a {
        Action::Feature(action) => action.encode().map(|_| ()),
        Action::SwitchLayer(n) => validate_name(n),
        Action::Launch { executable, args }
            if executable.as_os_str().is_empty()
                || args.len() > 128
                || args.iter().any(|a| a.len() > MAX_FIELD || a.contains('\0')) =>
        {
            Err(invalid("invalid executable or argument list"))
        }
        Action::Command(command)
            if command.trim().is_empty() || command.len() > MAX_FIELD || command.contains('\0') =>
        {
            Err(invalid(
                "commands must be non-empty shell strings without NUL bytes",
            ))
        }
        Action::KeyPress { key } if !valid_shortcut_atom(key) => {
            Err(invalid("invalid keyboard key field"))
        }
        Action::Shortcut { modifiers, key }
            if modifiers.len() > 8
                || !valid_shortcut_atom(key)
                || modifiers.iter().any(|m| !valid_shortcut_atom(m)) =>
        {
            Err(invalid("invalid keyboard shortcut fields"))
        }
        Action::Emit(n)
            if n.trim().is_empty() || n.len() > MAX_FIELD || n.chars().any(char::is_control) =>
        {
            Err(invalid("invalid internal event name"))
        }
        _ => Ok(()),
    }
}
/// [`normalize_keyboard_action`] on the action, or on every action step of a multi action,
/// whose errors then name the step's 1-based position ("Step 2: ...").
fn normalize_step_keys(action: Action) -> io::Result<Action> {
    use crate::features::{FeatureAction, MultiStep};
    match action {
        Action::Feature(FeatureAction::Multi { steps }) => {
            let steps = steps
                .into_iter()
                .enumerate()
                .map(|(index, step)| match step {
                    MultiStep::Action(action) => normalize_keyboard_action(action)
                        .map(MultiStep::Action)
                        .map_err(|error| invalid(&format!("Step {}: {error}", index + 1))),
                    wait @ MultiStep::Wait { .. } => Ok(wait),
                })
                .collect::<io::Result<_>>()?;
            Ok(Action::Feature(FeatureAction::Multi { steps }))
        }
        other => normalize_keyboard_action(other),
    }
}

/// [`validate_action`] for one step of a multi action.
pub(crate) fn validate_step_action(a: &Action) -> io::Result<()> {
    validate_action(a)
}
fn validate_binding_action(trigger: &Trigger, action: &Action) -> io::Result<()> {
    // Nothing ever triggers the window: its entry only carries information.
    if *trigger == Trigger::Window && *action != Action::None {
        return Err(invalid("the information window runs no action"));
    }
    if matches!(
        action,
        Action::Feature(crate::features::FeatureAction::Multi { .. })
    ) && !matches!(trigger, Trigger::KeyPress(_) | Trigger::KeyHold(_))
    {
        return Err(invalid("multi actions require a key press or key hold"));
    }
    if matches!(
        action,
        Action::Feature(crate::features::FeatureAction::Touchscreen(_))
    ) && !trigger.is_touchscreen()
    {
        return Err(invalid(
            "touchscreen page actions require a touchscreen gesture",
        ));
    }
    Ok(())
}

fn valid_shortcut_atom(value: &str) -> bool {
    !value.trim().is_empty()
        && value.len() <= 128
        && !value.contains(',')
        && !value.contains(';')
        && !value.contains('\0')
        && !value.chars().any(char::is_control)
}

/// Normalize new bindings only. Decoding and persistence retain legacy names.
pub fn normalize_keyboard_action(action: Action) -> io::Result<Action> {
    let (modifiers, key, key_only) = match &action {
        Action::KeyPress { key } => (&[][..], key.as_str(), true),
        Action::Shortcut { modifiers, key } => (modifiers.as_slice(), key.as_str(), false),
        _ => return Ok(action),
    };
    let chord = parse_chord(modifiers, key).map_err(|error| invalid(&error))?;
    if key_only && !chord.modifiers().is_empty() {
        return Err(invalid(
            "Press key accepts one key only; use Shortcut for modifiers",
        ));
    }
    let key = supported_key_names()
        .find(|name| parse_chord(&[], name).expect("supported key").key() == chord.key())
        .expect("parsed key has a canonical name")
        .to_owned();
    if key_only {
        Ok(Action::KeyPress { key })
    } else {
        Ok(Action::Shortcut {
            modifiers: chord
                .modifiers()
                .iter()
                .map(|modifier| {
                    match modifier {
                        Modifier::Control => "CTRL",
                        Modifier::Shift => "SHIFT",
                        Modifier::Alt => "ALT",
                        Modifier::Super => "SUPER",
                    }
                    .to_owned()
                })
                .collect(),
            key,
        })
    }
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
fn unhex(value: &str) -> Result<String, String> {
    if value.len() > MAX_FIELD * 2 || !value.len().is_multiple_of(2) {
        return Err("invalid encoded field".into());
    }
    let bytes: Result<Vec<_>, _> = value
        .as_bytes()
        .chunks(2)
        .map(|c| {
            u8::from_str_radix(std::str::from_utf8(c).map_err(|_| "invalid hex")?, 16)
                .map_err(|_| "invalid hex".to_string())
        })
        .collect();
    String::from_utf8(bytes?).map_err(|_| "invalid UTF-8".into())
}
fn encode_trigger(t: &Trigger) -> String {
    match t {
        Trigger::KeyPress(n) => format!("k:{n}"),
        Trigger::KeyHold(n) => format!("kh:{n}"),
        Trigger::EncoderPress(n) => format!("b:{n}"),
        Trigger::Rotation(n, ticks) => format!("r:{n}:{ticks}"),
        Trigger::EncoderClockwise(n) => format!("r:{n}:+"),
        Trigger::EncoderCounterClockwise(n) => format!("r:{n}:-"),
        Trigger::TouchTap => "tap".into(),
        Trigger::TouchPress => "press".into(),
        Trigger::TouchFlick => "flick".into(),
        Trigger::TouchSwipe(direction) => format!("swipe:{}", encode_swipe_direction(*direction)),
        Trigger::ZoneTap(zone) => format!("ztap:{zone}"),
        Trigger::ZonePress(zone) => format!("zpress:{zone}"),
        Trigger::TouchButton(number) => format!("tb:{number}"),
        Trigger::Window => "window".into(),
    }
}

/// Control kinds (the part of a trigger before its first `:`) `decode_trigger` reads.
const KNOWN_TRIGGER_KINDS: [&str; 12] = [
    "k", "kh", "b", "r", "tap", "press", "flick", "swipe", "ztap", "zpress", "tb", "window",
];

/// Whether `name` is shaped like a kind a newer build could add: 1-32
/// lowercase ASCII letters, digits and dashes, starting with a letter.
fn is_kind_name(name: &str) -> bool {
    name.len() <= 32
        && name.starts_with(|c: char| c.is_ascii_lowercase())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// Why `trigger` names a control kind this build does not know (written by a
/// newer build), or `None` when the kind is known (even if malformed) or is
/// not shaped like a kind at all.
pub(crate) fn unknown_trigger_kind(trigger: &str) -> Option<String> {
    let kind = trigger.split(':').next().unwrap_or_default();
    (is_kind_name(kind) && !KNOWN_TRIGGER_KINDS.contains(&kind))
        .then(|| format!("unknown control kind '{kind}'"))
}
fn encode_swipe_direction(direction: SwipeDirection) -> &'static str {
    match direction {
        SwipeDirection::Left => "left",
        SwipeDirection::Right => "right",
        SwipeDirection::Up => "up",
        SwipeDirection::Down => "down",
    }
}
fn decode_swipe_direction(value: &str) -> Result<SwipeDirection, String> {
    match value {
        "left" => Ok(SwipeDirection::Left),
        "right" => Ok(SwipeDirection::Right),
        "up" => Ok(SwipeDirection::Up),
        "down" => Ok(SwipeDirection::Down),
        _ => Err("invalid swipe direction".into()),
    }
}
fn decode_trigger(model: &DeviceModel, s: &str) -> Result<Trigger, String> {
    let p: Vec<_> = s.split(':').collect();
    let t = match p.as_slice() {
        ["k", n] => Trigger::KeyPress(n.parse().map_err(|_| "invalid key")?),
        ["kh", n] => Trigger::KeyHold(n.parse().map_err(|_| "invalid key")?),
        ["b", n] => Trigger::EncoderPress(n.parse().map_err(|_| "invalid dial")?),
        ["r", n, "+"] => Trigger::EncoderClockwise(n.parse().map_err(|_| "invalid dial")?),
        ["r", n, "-"] => Trigger::EncoderCounterClockwise(n.parse().map_err(|_| "invalid dial")?),
        ["r", n, ticks] => Trigger::Rotation(
            n.parse().map_err(|_| "invalid dial")?,
            ticks.parse().map_err(|_| "invalid ticks")?,
        ),
        ["tap"] => Trigger::TouchTap,
        ["press"] => Trigger::TouchPress,
        ["flick"] => Trigger::TouchFlick,
        ["swipe", direction] => Trigger::TouchSwipe(decode_swipe_direction(direction)?),
        ["ztap", zone] => Trigger::ZoneTap(zone.parse().map_err(|_| "invalid touch section")?),
        ["zpress", zone] => Trigger::ZonePress(zone.parse().map_err(|_| "invalid touch section")?),
        ["tb", number] => Trigger::TouchButton(number.parse().map_err(|_| "invalid touch button")?),
        ["window"] => Trigger::Window,
        _ => return Err("invalid trigger".into()),
    };
    validate_trigger(model, &t).map_err(|e| e.to_string())?;
    Ok(t)
}
fn encode_display_binding(binding: &DisplayBindingKind) -> io::Result<String> {
    let value = match binding {
        DisplayBindingKind::Plugin(binding) => crate::info::InformationBinding::Plugin {
            binding: binding.clone(),
        },
        DisplayBindingKind::PluginValue(binding) => crate::info::InformationBinding::PluginValue {
            binding: binding.clone(),
        },
        DisplayBindingKind::ObsMeter { input } => crate::info::InformationBinding::ObsMeter {
            input: input.clone(),
        },
        DisplayBindingKind::ObsVolume { input } => crate::info::InformationBinding::ObsVolume {
            input: input.clone(),
        },
        DisplayBindingKind::Source(_) => {
            return Err(invalid("built-in information uses the legacy info row"));
        }
    };
    let json = serde_json::to_vec(&value).map_err(io::Error::other)?;
    if json.len() > MAX_FIELD * 2 {
        return Err(invalid("information settings exceed the storage limit"));
    }
    Ok(hex(&json))
}

fn unknown_display_kind(value: &str) -> Option<String> {
    let json = unhex(value).ok()?;
    let json: serde_json::Value = serde_json::from_str(&json).ok()?;
    let kind = json.get("kind")?.as_str()?;
    (!matches!(kind, "plugin" | "plugin_value" | "obs_meter" | "obs_volume"))
        .then(|| kind.chars().take(32).collect::<String>())
}

fn decode_display_binding(value: &str) -> Result<DisplayBindingKind, String> {
    let json = unhex(value)?;
    let information: crate::info::InformationBinding = serde_json::from_str(&json)
        .map_err(|error| format!("invalid information binding: {error}"))?;
    information.validate().map_err(|error| error.to_string())?;
    Ok(match information {
        crate::info::InformationBinding::Plugin { binding } => DisplayBindingKind::Plugin(binding),
        crate::info::InformationBinding::PluginValue { binding } => {
            DisplayBindingKind::PluginValue(binding)
        }
        crate::info::InformationBinding::ObsMeter { input } => {
            DisplayBindingKind::ObsMeter { input }
        }
        crate::info::InformationBinding::ObsVolume { input } => {
            DisplayBindingKind::ObsVolume { input }
        }
    })
}

pub(crate) fn encode_action(a: &Action) -> io::Result<String> {
    validate_action(a)?;
    Ok(match a {
        Action::None => "none".into(),
        Action::SwitchLayer(n) => format!("switch:{}", hex(n.as_bytes())),
        Action::Emit(n) => format!("emit:{}", hex(n.as_bytes())),
        Action::Launch { executable, args } => format!(
            "launchv2:{}:{}:{}",
            hex(executable.to_string_lossy().as_bytes()),
            args.len(),
            args.iter()
                .map(|a| hex(a.as_bytes()))
                .collect::<Vec<_>>()
                .join(",")
        ),
        Action::Command(command) => format!("command:{}", hex(command.as_bytes())),
        Action::KeyPress { key } => format!("key:{}", hex(key.as_bytes())),
        Action::Shortcut { modifiers, key } => format!(
            "shortcut:{}:{}",
            modifiers
                .iter()
                .map(|m| hex(m.as_bytes()))
                .collect::<Vec<_>>()
                .join(","),
            hex(key.as_bytes())
        ),
        Action::Feature(action) => format!("feature-v1:{}", hex(action.encode()?.as_bytes())),
    })
}
pub(crate) fn decode_action(s: &str) -> Result<Action, String> {
    let action = if s == "none" {
        Action::None
    } else if let Some(value) = s.strip_prefix("feature-v1:") {
        Action::Feature(
            crate::features::FeatureAction::decode(&unhex(value)?)
                .map_err(|error| error.to_string())?,
        )
    } else if let Some(value) = s.strip_prefix("brightness-v1:") {
        Action::Feature(crate::features::FeatureAction::Device(
            crate::device_control::DeviceAction::Brightness(
                value.parse().map_err(|_| "invalid brightness")?,
            ),
        ))
    } else if let Some(value) = s.strip_prefix("scroll-v1:") {
        let (direction, ticks) = value.split_once(':').ok_or("invalid scroll action")?;
        let direction = match direction {
            "up" => crate::desktop_actions::ScrollDirection::Up,
            "down" => crate::desktop_actions::ScrollDirection::Down,
            "left" => crate::desktop_actions::ScrollDirection::Left,
            "right" => crate::desktop_actions::ScrollDirection::Right,
            _ => return Err("invalid scroll direction".into()),
        };
        Action::Feature(crate::features::FeatureAction::Desktop(
            crate::desktop_actions::DesktopAction::MouseScroll {
                direction,
                ticks: ticks.parse().map_err(|_| "invalid scroll ticks")?,
            },
        ))
    } else if let Some(n) = s.strip_prefix("switch:") {
        Action::SwitchLayer(unhex(n)?)
    } else if let Some(n) = s.strip_prefix("emit:") {
        Action::Emit(unhex(n)?)
    } else if let Some(rest) = s.strip_prefix("launchv2:") {
        let mut parts = rest.splitn(3, ':');
        let exe = parts.next().ok_or("invalid launch action")?;
        let count = parts
            .next()
            .ok_or("invalid launch action")?
            .parse::<usize>()
            .map_err(|_| "invalid launch argument count")?;
        let encoded_args = parts.next().ok_or("invalid launch action")?;
        let args = if count == 0 {
            if !encoded_args.is_empty() {
                return Err("invalid launch argument count".into());
            }
            Vec::new()
        } else {
            let args = encoded_args
                .split(',')
                .map(unhex)
                .collect::<Result<Vec<_>, _>>()?;
            if args.len() != count {
                return Err("invalid launch argument count".into());
            }
            args
        };
        Action::Launch {
            executable: PathBuf::from(unhex(exe)?),
            args,
        }
    } else if let Some(rest) = s.strip_prefix("launch:") {
        let (exe, args) = rest.split_once(':').ok_or("invalid launch action")?;
        Action::Launch {
            executable: PathBuf::from(unhex(exe)?),
            args: if args.is_empty() {
                Vec::new()
            } else {
                args.split(',').map(unhex).collect::<Result<_, _>>()?
            },
        }
    } else if let Some(command) = s.strip_prefix("command:") {
        Action::Command(unhex(command)?)
    } else if let Some(key) = s.strip_prefix("key:") {
        Action::KeyPress { key: unhex(key)? }
    } else if let Some(rest) = s.strip_prefix("shortcut:") {
        let (modifiers, key) = rest.split_once(':').ok_or("invalid shortcut action")?;
        Action::Shortcut {
            modifiers: if modifiers.is_empty() {
                Vec::new()
            } else {
                modifiers.split(',').map(unhex).collect::<Result<_, _>>()?
            },
            key: unhex(key)?,
        }
    } else {
        return Err("invalid action".into());
    };
    validate_action(&action).map_err(|e| e.to_string())?;
    Ok(action)
}
/// A button setting that could not be loaded. A malformed one of a kind this
/// build knows is removed; one of a kind it does not know (written by a newer
/// build) is `kept` and written back unchanged on every save.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigConflict {
    pub layer: String,
    pub control: String,
    pub reason: String,
    pub row: String,
    pub kept: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum KeptKind {
    Binding,
    PageReturn,
    Info,
}

/// The control a kept row belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
enum KeptControl {
    Known(Trigger),
    /// A trigger of a control kind this build does not know, as written. Only
    /// deleting its layer drops it: this build cannot select that control.
    Unknown(String),
}

/// A `layers.conf` row this build cannot interpret, stored as read.
#[derive(Clone, Debug, PartialEq, Eq)]
struct KeptRow {
    layer: String,
    control: KeptControl,
    kind: KeptKind,
    row: String,
}

impl KeptRow {
    fn is_for(&self, trigger: &Trigger) -> bool {
        matches!(&self.control, KeptControl::Known(known) if known == trigger)
    }
}

/// Action prefixes `decode_action` understands.
const KNOWN_ACTION_PREFIXES: [&str; 10] = [
    "feature-v1",
    "brightness-v1",
    "scroll-v1",
    "switch",
    "emit",
    "launchv2",
    "launch",
    "command",
    "key",
    "shortcut",
];

/// Why `action` is a kind this build does not know, or `None` when it is
/// known (even if malformed). Unknown kinds are an action prefix outside
/// [`KNOWN_ACTION_PREFIXES`] or a `feature-v1` payload that is a JSON object
/// with exactly one key naming a variant [`crate::features::FeatureAction`] lacks.
pub(crate) fn unknown_action_kind(action: &str) -> Option<String> {
    let (prefix, rest) = action.split_once(':')?;
    if prefix == "feature-v1" {
        let value: serde_json::Value = serde_json::from_str(&unhex(rest).ok()?).ok()?;
        let object = value.as_object()?;
        let mut keys = object.keys();
        let key = keys.next()?;
        return (keys.next().is_none()
            && !crate::features::FeatureAction::VARIANTS.contains(&key.as_str()))
        .then(|| format!("unknown feature variant '{}'", key.escape_debug()));
    }
    (is_kind_name(prefix) && !KNOWN_ACTION_PREFIXES.contains(&prefix))
        .then(|| format!("unknown action kind '{prefix}'"))
}

/// Written in the configuration folder, one line per removed button setting.
pub const CONFLICT_LOG: &str = "button-errors.log";

type Parsed = (
    BTreeMap<String, Layer>,
    String,
    Vec<ConfigConflict>,
    Vec<KeptRow>,
);

/// Only an unsupported header rejects the file; any other broken row removes
/// just the setting it describes and is reported as a conflict. A row of a kind
/// this build does not know is kept instead, and reported as such.
fn parse(model: &DeviceModel, text: &str) -> Result<Parsed, String> {
    let mut lines = text.lines();
    if lines.next() != Some(VERSION) {
        return Err("unsupported layer configuration version".into());
    }
    let mut layers = BTreeMap::new();
    layers.insert(
        DEFAULT_LAYER.into(),
        Layer {
            name: DEFAULT_LAYER.into(),
            bindings: BTreeMap::new(),
            returns: BTreeMap::new(),
            displays: BTreeMap::new(),
            merged: Vec::new(),
        },
    );
    let mut active = DEFAULT_LAYER.to_string();
    let mut conflicts = Vec::new();
    let mut kept = Vec::new();
    // The window's information rows: whether the window has its entry is known only once every
    // row is read, since an entry this build cannot read is written after them.
    let mut window_information = Vec::new();
    for row in lines {
        let mut cells = row.split('\t');
        if matches!(cells.next(), Some("info" | "info2")) && cells.nth(1) == Some("window") {
            window_information.push(row);
        }
        match apply_row(model, &mut layers, &mut active, &mut kept, row) {
            Ok(None) => {}
            Ok(Some(reason)) => {
                let mut conflict = conflict_for(row, reason);
                conflict.kept = true;
                conflicts.push(conflict);
            }
            Err(reason) => conflicts.push(conflict_for(row, reason)),
        }
    }
    for row in window_information {
        let Some(name) = row
            .split('\t')
            .nth(1)
            .and_then(|cell| unhex(cell).ok())
            .map(|name| canonical_layer_name(&name))
        else {
            continue;
        };
        let has_entry = has_kept_binding(&kept, &name, &Trigger::Window);
        if let Some(data) = layers.get_mut(&name) {
            if !has_entry
                && !data.bindings.contains_key(&Trigger::Window)
                && data.displays.remove(&Trigger::Window).is_some()
            {
                conflicts.push(conflict_for(
                    row,
                    "invalid or duplicate live information".into(),
                ));
            }
        }
    }
    let names: Vec<String> = layers.keys().cloned().collect();
    for layer in layers.values_mut() {
        let changed = drop_switches(&mut layer.bindings, |target| {
            !names.iter().any(|name| name == target)
        });
        for (trigger, removed) in changed {
            let reason = if removed {
                layer.returns.remove(&trigger);
                "binding references a missing target layer"
            } else {
                "multi action step references a missing target layer"
            };
            conflicts.push(ConfigConflict {
                layer: layer.name.clone(),
                control: encode_trigger(&trigger),
                reason: reason.into(),
                row: String::new(),
                kept: false,
            });
        }
        let stale: Vec<Trigger> = layer
            .returns
            .iter()
            .filter(|(_, value)| !names.contains(&value.layer))
            .map(|(trigger, _)| trigger.clone())
            .collect();
        for trigger in stale {
            layer.returns.remove(&trigger);
            conflicts.push(ConfigConflict {
                layer: layer.name.clone(),
                control: encode_trigger(&trigger),
                reason: "page return references a missing page".into(),
                row: String::new(),
                kept: false,
            });
        }
    }
    if !layers.contains_key(&active) {
        active = DEFAULT_LAYER.into();
    }
    Ok((layers, active, conflicts, kept))
}

fn apply_row(
    model: &DeviceModel,
    layers: &mut BTreeMap<String, Layer>,
    active: &mut String,
    kept: &mut Vec<KeptRow>,
    row: &str,
) -> Result<Option<String>, String> {
    let cells: Vec<_> = row.split('\t').collect();
    match cells.as_slice() {
        ["active", value] => *active = canonical_layer_name(&unhex(value)?),
        ["layer", value] => {
            let name = canonical_layer_name(&unhex(value)?);
            validate_name(&name).map_err(|e| e.to_string())?;
            let exists = layers.contains_key(&name);
            if layers.len() >= MAX_LAYERS || (exists && name != DEFAULT_LAYER) {
                return Err("duplicate layer or layer limit".into());
            }
            layers.insert(
                name.clone(),
                Layer {
                    name,
                    bindings: BTreeMap::new(),
                    returns: BTreeMap::new(),
                    displays: BTreeMap::new(),
                    merged: Vec::new(),
                },
            );
        }
        ["binding", layer, trigger, action] => {
            let layer = canonical_layer_name(&unhex(layer)?);
            if let Some(reason) = unknown_trigger_kind(trigger) {
                return keep_unknown_control(layers, kept, layer, trigger, KeptKind::Binding, row)
                    .map(|()| Some(reason));
            }
            let trigger = decode_trigger(model, trigger)?;
            if let Some(reason) = unknown_action_kind(action) {
                let data = layers
                    .get_mut(&layer)
                    .ok_or("binding references missing layer")?;
                if data.bindings.contains_key(&trigger) || has_kept_binding(kept, &layer, &trigger)
                {
                    return Err("duplicate binding".into());
                }
                kept.push(KeptRow {
                    layer,
                    control: KeptControl::Known(trigger),
                    kind: KeptKind::Binding,
                    row: row.into(),
                });
                return Ok(Some(reason));
            }
            let action = decode_action(action)?;
            validate_binding_action(&trigger, &action).map_err(|error| error.to_string())?;
            let action = action.map_leaves(|leaf| match leaf {
                Action::SwitchLayer(target) => Action::SwitchLayer(canonical_layer_name(&target)),
                other => other,
            });
            let data = layers
                .get_mut(&layer)
                .ok_or("binding references missing layer")?;
            if data.bindings.contains_key(&trigger) || has_kept_binding(kept, &layer, &trigger) {
                return Err("duplicate binding".into());
            }
            data.bindings.insert(trigger, action);
        }
        // Pre-release rows with a numeric page cannot be mapped to a page key.
        ["return", _, _, _, _] => {}
        ["pagereturn", layer, trigger, target, seconds] => {
            let layer = canonical_layer_name(&unhex(layer)?);
            if let Some(reason) = unknown_trigger_kind(trigger) {
                return keep_unknown_control(
                    layers,
                    kept,
                    layer,
                    trigger,
                    KeptKind::PageReturn,
                    row,
                )
                .map(|()| Some(reason));
            }
            let trigger = decode_trigger(model, trigger)?;
            let value = PageReturn {
                layer: canonical_layer_name(&unhex(target)?),
                seconds: seconds.parse().map_err(|_| "invalid return delay")?,
            };
            value.validate().map_err(|error| error.to_string())?;
            let data = layers
                .get_mut(&layer)
                .ok_or("return references missing layer")?;
            if has_kept_binding(kept, &layer, &trigger) {
                kept.push(KeptRow {
                    layer,
                    control: KeptControl::Known(trigger),
                    kind: KeptKind::PageReturn,
                    row: row.into(),
                });
                return Ok(Some(
                    "page return of a binding this build cannot read".into(),
                ));
            }
            if !data.bindings.contains_key(&trigger) || data.returns.contains_key(&trigger) {
                return Err("invalid or duplicate page return".into());
            }
            data.returns.insert(trigger, value);
        }
        ["info", layer, trigger, source] => {
            let layer = canonical_layer_name(&unhex(layer)?);
            if let Some(reason) = unknown_trigger_kind(trigger) {
                return keep_unknown_control(layers, kept, layer, trigger, KeptKind::Info, row)
                    .map(|()| Some(reason));
            }
            let trigger = decode_trigger(model, trigger)?;
            let data = layers
                .get_mut(&layer)
                .ok_or("information references missing layer")?;
            let source = match crate::info::InfoSource::from_id(source) {
                Some(source) => source,
                None if shows_information(&trigger)
                    && (!needs_entry_for_information(&trigger)
                        || data.bindings.contains_key(&trigger)
                        || has_kept_binding(kept, &layer, &trigger))
                    && !data.displays.contains_key(&trigger)
                    && !kept.iter().any(|row| {
                        row.kind == KeptKind::Info && row.layer == layer && row.is_for(&trigger)
                    }) =>
                {
                    kept.push(KeptRow {
                        layer,
                        control: KeptControl::Known(trigger),
                        kind: KeptKind::Info,
                        row: row.into(),
                    });
                    return Ok(Some("unknown information source".into()));
                }
                None => return Err("unknown information source".into()),
            };
            if !shows_information(&trigger) || data.displays.contains_key(&trigger) {
                return Err("invalid or duplicate live information".into());
            }
            data.displays
                .insert(trigger, DisplayBindingKind::Source(source));
        }
        ["info2", layer, trigger, value] => {
            let layer = canonical_layer_name(&unhex(layer)?);
            if let Some(reason) = unknown_trigger_kind(trigger) {
                return keep_unknown_control(layers, kept, layer, trigger, KeptKind::Info, row)
                    .map(|()| Some(reason));
            }
            let trigger = decode_trigger(model, trigger)?;
            let data = layers
                .get_mut(&layer)
                .ok_or("information references missing layer")?;
            if let Some(kind) = unknown_display_kind(value) {
                if !shows_information(&trigger)
                    || (needs_entry_for_information(&trigger)
                        && !data.bindings.contains_key(&trigger)
                        && !has_kept_binding(kept, &layer, &trigger))
                    || data.displays.contains_key(&trigger)
                    || kept.iter().any(|row| {
                        row.kind == KeptKind::Info && row.layer == layer && row.is_for(&trigger)
                    })
                {
                    return Err("invalid or duplicate live information".into());
                }
                kept.push(KeptRow {
                    layer,
                    control: KeptControl::Known(trigger),
                    kind: KeptKind::Info,
                    row: row.into(),
                });
                return Ok(Some(format!("unknown information binding kind '{kind}'")));
            }
            let binding = decode_display_binding(value)?;
            if !shows_information(&trigger) || data.displays.contains_key(&trigger) {
                return Err("invalid or duplicate live information".into());
            }
            data.displays.insert(trigger, binding);
        }
        _ => return Err("malformed layer configuration".into()),
    }
    Ok(None)
}

fn has_kept_binding(kept: &[KeptRow], layer: &str, trigger: &Trigger) -> bool {
    kept.iter()
        .any(|row| row.kind == KeptKind::Binding && row.layer == layer && row.is_for(trigger))
}

/// Keep a row of a control kind this build does not know, as written. Like a
/// known control, its page return and information need its binding first, and
/// a second row of the same kind for the same control is a duplicate.
fn keep_unknown_control(
    layers: &BTreeMap<String, Layer>,
    kept: &mut Vec<KeptRow>,
    layer: String,
    trigger: &str,
    kind: KeptKind,
    row: &str,
) -> Result<(), String> {
    let (missing, invalid) = match kind {
        KeptKind::Binding => ("binding references missing layer", "duplicate binding"),
        KeptKind::PageReturn => (
            "return references missing layer",
            "invalid or duplicate page return",
        ),
        KeptKind::Info => (
            "information references missing layer",
            "invalid or duplicate live information",
        ),
    };
    if !layers.contains_key(&layer) {
        return Err(missing.into());
    }
    let control = KeptControl::Unknown(trigger.to_owned());
    let has = |wanted: KeptKind| {
        kept.iter()
            .any(|row| row.kind == wanted && row.layer == layer && row.control == control)
    };
    if has(kind) || (kind == KeptKind::PageReturn && !has(KeptKind::Binding)) {
        return Err(invalid.into());
    }
    kept.push(KeptRow {
        layer,
        control,
        kind,
        row: row.into(),
    });
    Ok(())
}

fn conflict_for(row: &str, reason: String) -> ConfigConflict {
    let cells: Vec<_> = row.split('\t').collect();
    let layer = cells
        .get(1)
        .and_then(|cell| unhex(cell).ok())
        .filter(|name| !name.chars().any(char::is_control))
        .map_or_else(|| "?".to_owned(), |name| canonical_layer_name(&name));
    let control = match cells.first() {
        Some(&("binding" | "pagereturn" | "info")) => cells.get(2).map_or("?", |cell| *cell),
        _ => "-",
    };
    ConfigConflict {
        layer,
        control: control.chars().take(40).collect(),
        reason,
        row: row.chars().take(300).collect(),
        kept: false,
    }
}

fn utc_timestamp() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    // Civil date from days since 1970 (Howard Hinnant's algorithm).
    let z = i64::try_from(secs / 86_400).unwrap_or(0) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let rem = secs % 86_400;
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rem / 3_600,
        rem % 3_600 / 60,
        rem % 60
    )
}

fn log_conflicts(root: &Path, conflicts: &[ConfigConflict]) -> io::Result<()> {
    use std::io::Write;
    let stamp = utc_timestamp();
    let path = root.join(CONFLICT_LOG);
    // A kept row is reported again on every start; log it once.
    let earlier = fs::read_to_string(&path).unwrap_or_default();
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    for conflict in conflicts {
        let outcome = if conflict.kept { "kept" } else { "removed" };
        let line = format!(
            "profile={:?}\tcontrol={}\treason={}\t{outcome}={}",
            conflict.layer, conflict.control, conflict.reason, conflict.row
        );
        if conflict.kept && earlier.lines().any(|old| old.ends_with(&line)) {
            continue;
        }
        writeln!(file, "{stamp}\tERROR\t{line}")?;
    }
    Ok(())
}

fn canonical_layer_name(name: &str) -> String {
    if name == LEGACY_DEFAULT_LAYER {
        DEFAULT_LAYER.into()
    } else {
        name.into()
    }
}

pub trait ProcessRunner {
    fn run(&mut self, argv: &[String]) -> io::Result<()>;
    /// Launch independently; test adapters can acknowledge without a real child.
    fn launch(&mut self, argv: &[String]) -> io::Result<Option<Child>> {
        self.run(argv)?;
        Ok(None)
    }
}

#[derive(Default)]
pub struct SystemProcessRunner;

impl ProcessRunner for SystemProcessRunner {
    fn run(&mut self, argv: &[String]) -> io::Result<()> {
        let Some((program, args)) = argv.split_first() else {
            return Err(invalid("empty process argv"));
        };
        let status = Command::new(program).args(args).status()?;
        if status.success() {
            Ok(())
        } else {
            Err(io::Error::other(format!("process exited with {status}")))
        }
    }

    fn launch(&mut self, argv: &[String]) -> io::Result<Option<Child>> {
        let Some((program, args)) = argv.split_first() else {
            return Err(invalid("empty process argv"));
        };
        Command::new(program).args(args).spawn().map(Some)
    }
}

pub trait KeyboardSender {
    fn send(&mut self, chord: &Chord) -> io::Result<()>;
}

impl KeyboardSender for Keyboard {
    fn send(&mut self, chord: &Chord) -> io::Result<()> {
        Keyboard::send(self, chord)
    }
}

/// One instance belongs to the serial layer worker, never to a GTK callback.
pub struct ActionExecutor<P, K> {
    process: P,
    keyboard: K,
    desktop: crate::desktop_actions::DesktopRuntime,
    applications: Vec<(PathBuf, Child)>,
}

impl<P: ProcessRunner, K: KeyboardSender> ActionExecutor<P, K> {
    pub fn new(process: P, keyboard: K) -> Self {
        Self {
            process,
            keyboard,
            desktop: crate::desktop_actions::DesktopRuntime::new(),
            applications: Vec::new(),
        }
    }

    pub fn execute(&mut self, action: &Action) -> io::Result<()> {
        self.execute_for("legacy", action)
    }

    /// Keep stateful desktop actions independent for each physical binding.
    pub fn execute_for(&mut self, binding_id: &str, action: &Action) -> io::Result<()> {
        validate_action(action)?;
        match action {
            Action::None => Ok(()),
            Action::Launch { executable, .. } => {
                if let Some(child) = self.process.launch(&action_argv(action)?)? {
                    self.applications.push((executable.clone(), child));
                }
                Ok(())
            }
            Action::Feature(crate::features::FeatureAction::Desktop(action)) => self
                .desktop
                .execute_for(binding_id, action, &mut self.keyboard),
            Action::Feature(_) => Err(invalid("action requires the application runtime")),
            Action::KeyPress { key } => {
                let chord = parse_chord(&[], key).map_err(|error| invalid(&error))?;
                if !chord.modifiers().is_empty() {
                    return Err(invalid(
                        "Press key accepts one key only; use Shortcut for modifiers",
                    ));
                }
                self.keyboard.send(&chord)
            }
            Action::Shortcut { modifiers, key } => {
                let chord = parse_chord(modifiers, key).map_err(|error| invalid(&error))?;
                self.keyboard.send(&chord)
            }
            _ => self.process.run(&action_argv(action)?),
        }
    }

    /// Report delayed adapter failures without waiting for an application exit.
    pub fn poll_errors(&mut self) -> Vec<String> {
        let mut errors = self.desktop.poll_errors();
        let mut index = 0;
        while index < self.applications.len() {
            match self.applications[index].1.try_wait() {
                Ok(None) => index += 1,
                outcome => {
                    let (executable, _) = self.applications.swap_remove(index);
                    match outcome {
                        Ok(Some(status)) if !status.success() => {
                            errors.push(format!("{} exited with {status}", executable.display()))
                        }
                        Err(error) => errors.push(format!("{}: {error}", executable.display())),
                        Ok(Some(_)) => {}
                        Ok(None) => unreachable!("running children are retained"),
                    }
                }
            }
        }
        errors
    }
}

fn action_argv(action: &Action) -> io::Result<Vec<String>> {
    Ok(match action {
        Action::Launch { executable, args } => {
            let mut argv = Vec::with_capacity(args.len() + 1);
            argv.push(executable.to_string_lossy().into_owned());
            argv.extend(args.iter().cloned());
            argv
        }
        Action::Command(command) => vec!["/bin/sh".into(), "-c".into(), command.clone()],
        Action::None
        | Action::KeyPress { .. }
        | Action::Shortcut { .. }
        | Action::SwitchLayer(_)
        | Action::Emit(_)
        | Action::Feature(_) => {
            return Err(invalid("action does not execute an external process"));
        }
    })
}

#[cfg(test)]
#[path = "launch_tests.rs"]
mod launch_tests;

#[cfg(test)]
#[path = "layers_tests.rs"]
mod layers_tests;

#[cfg(test)]
#[path = "layers/unknown_kind_tests.rs"]
mod unknown_kind_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    static TEMP_ID: AtomicUsize = AtomicUsize::new(0);
    fn temp() -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "streamdeck-layers-{}-{}",
            std::process::id(),
            TEMP_ID.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }
    #[test]
    fn a_multi_action_key_name_error_names_its_step() {
        use crate::features::{FeatureAction, MultiStep};
        let root = temp();
        let mut store = LayerStore::open_at(&root).unwrap();
        let unknown = || Action::KeyPress {
            key: "XF86Unsupported".into(),
        };
        let multi = Action::Feature(FeatureAction::Multi {
            steps: vec![
                MultiStep::Action(Action::Command("x".into())),
                MultiStep::Wait { milliseconds: 100 },
                MultiStep::Action(unknown()),
            ],
        });
        let error = store
            .bind(DEFAULT_LAYER, Trigger::KeyPress(1), multi)
            .unwrap_err();
        assert!(
            error
                .to_string()
                .starts_with("Step 3: Unsupported physical key"),
            "{error}"
        );
        assert_eq!(store.binding(DEFAULT_LAYER, &Trigger::KeyPress(1)), None);
        // A plain binding keeps its message as it was.
        let error = store
            .bind(DEFAULT_LAYER, Trigger::KeyPress(1), unknown())
            .unwrap_err();
        assert!(
            error.to_string().starts_with("Unsupported physical key"),
            "{error}"
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn swap_keys_exchanges_actions_only_in_memory_and_selected_layer() {
        let root = temp();
        let mut store = LayerStore::open_at(&root).unwrap();
        store.create("Other").unwrap();
        for (layer, trigger, action) in [
            ("Base", Trigger::KeyPress(1), Action::Emit("first".into())),
            (
                "Base",
                Trigger::KeyPress(8),
                Action::Command("echo second".into()),
            ),
            ("Base", Trigger::KeyPress(3), Action::Emit("keep".into())),
            (
                "Base",
                Trigger::EncoderPress(1),
                Action::Emit("encoder".into()),
            ),
            ("Other", Trigger::KeyPress(1), Action::Emit("other".into())),
        ] {
            store.bind(layer, trigger, action).unwrap();
        }
        store.persist().unwrap();
        let original = store.layers()["Base"].bindings.clone();
        let other = store.layers()["Other"].bindings.clone();
        let persisted = fs::read(root.join("layers.conf")).unwrap();
        store.select("Other");

        store.swap_keys("Base", 1, 8).unwrap();

        let mut expected = original.clone();
        expected.insert(
            Trigger::KeyPress(1),
            original[&Trigger::KeyPress(8)].clone(),
        );
        expected.insert(
            Trigger::KeyPress(8),
            original[&Trigger::KeyPress(1)].clone(),
        );
        assert_eq!(store.layers()["Base"].bindings, expected);
        assert_eq!(store.layers()["Other"].bindings, other);
        assert_eq!(store.active(), "Other");
        assert_eq!(fs::read(root.join("layers.conf")).unwrap(), persisted);
        assert_eq!(
            LayerStore::open_at(&root).unwrap().layers()["Base"].bindings,
            original
        );
        store.persist().unwrap();
        assert_eq!(
            LayerStore::open_at(&root).unwrap().layers()["Base"].bindings,
            expected
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn swap_keys_moves_empty_bindings_and_validates_before_self_swap() {
        let root = temp();
        let mut store = LayerStore::open_at(&root).unwrap();
        let action = Action::Emit("move".into());
        store
            .bind("Base", Trigger::KeyPress(1), action.clone())
            .unwrap();
        store.swap_keys("Base", 1, 2).unwrap();
        assert!(!store.layers()["Base"]
            .bindings
            .contains_key(&Trigger::KeyPress(1)));
        assert_eq!(
            store.layers()["Base"].bindings.get(&Trigger::KeyPress(2)),
            Some(&action)
        );
        store.swap_keys("Base", 1, 2).unwrap();
        assert_eq!(
            store.layers()["Base"].bindings.get(&Trigger::KeyPress(1)),
            Some(&action)
        );
        let before = store.layers()["Base"].bindings.clone();
        for (first, second) in [(1, 1), (8, 8), (3, 4)] {
            store.swap_keys("Base", first, second).unwrap();
            assert_eq!(store.layers()["Base"].bindings, before);
        }
        for (layer, first, second) in [
            ("Base", 0, 1),
            ("Base", 1, 9),
            ("Base", 9, 1),
            ("Base", 1, 0),
            ("Base", 0, 0),
            ("Base", 9, 9),
            ("missing", 1, 2),
            ("missing", 1, 1),
        ] {
            assert_eq!(
                store.swap_keys(layer, first, second).unwrap_err().kind(),
                io::ErrorKind::InvalidInput
            );
            assert_eq!(store.layers()["Base"].bindings, before);
        }
        assert!(!root.join("layers.conf").exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn persistence_selector_switch_and_safe_removal() {
        let p = temp();
        let mut s = LayerStore::open_at(&p).unwrap();
        s.create("work").unwrap();
        s.bind(
            "Base",
            Trigger::KeyPress(1),
            Action::SwitchLayer("work".into()),
        )
        .unwrap();
        assert!(!s.select("missing"));
        assert_eq!(
            s.matching_action(&Event::Key {
                index: 0,
                pressed: false
            }),
            None
        );
        let action = s.matching_action(&Event::Key {
            index: 0,
            pressed: true,
        });
        assert_eq!(action, Some(Action::SwitchLayer("work".into())));
        let Some(Action::SwitchLayer(target)) = action else {
            panic!("Base key binding should switch to the named layer");
        };
        assert!(s.apply_switch(&target));
        assert_eq!(s.active(), "work");
        s.persist().unwrap();
        drop(s);
        let mut s = LayerStore::open_at(&p).unwrap();
        assert_eq!(s.active(), "work");
        assert!(s.remove("work").unwrap());
        assert_eq!(s.active(), "Base");
        assert_eq!(
            s.matching_action(&Event::Key {
                index: 0,
                pressed: true
            }),
            None
        );
        let _ = fs::remove_dir_all(p);
    }

    #[test]
    fn launch_arguments_persist_losslessly_for_empty_and_space_values() {
        let cases = vec![
            ("zero", Vec::<String>::new()),
            ("one-empty", vec![String::new()]),
            (
                "mixed",
                vec![String::new(), " leading".into(), "trailing ".into()],
            ),
        ];
        for (name, args) in cases {
            let p = temp();
            let mut s = LayerStore::open_at(&p).unwrap();
            s.bind(
                "Base",
                Trigger::KeyPress(1),
                Action::Launch {
                    executable: PathBuf::from(format!("/bin/{name}")),
                    args: args.clone(),
                },
            )
            .unwrap();
            s.persist().unwrap();
            drop(s);

            let s = LayerStore::open_at(&p).unwrap();
            assert_eq!(
                s.layers()["Base"].bindings.get(&Trigger::KeyPress(1)),
                Some(&Action::Launch {
                    executable: PathBuf::from(format!("/bin/{name}")),
                    args,
                })
            );
            let _ = fs::remove_dir_all(p);
        }
    }

    #[test]
    fn legacy_launch_records_decode_unchanged() {
        let action = decode_action(&format!(
            "launch:{}:{}",
            hex(b"/bin/echo"),
            [hex(b"one"), hex(b"two")].join(",")
        ))
        .unwrap();
        assert_eq!(
            action,
            Action::Launch {
                executable: PathBuf::from("/bin/echo"),
                args: vec!["one".into(), "two".into()],
            }
        );
        assert_eq!(
            decode_action(&format!("launch:{}:", hex(b"/bin/echo"))).unwrap(),
            Action::Launch {
                executable: PathBuf::from("/bin/echo"),
                args: Vec::new(),
            }
        );
    }

    #[test]
    fn unbind_removes_one_binding_and_persists_without_touching_exact_rotation() {
        let p = temp();
        let mut s = LayerStore::open_at(&p).unwrap();
        s.create("work").unwrap();
        s.bind("work", Trigger::KeyPress(1), Action::Command("date".into()))
            .unwrap();
        s.bind(
            "work",
            Trigger::Rotation(1, 2),
            Action::Emit("legacy-exact".into()),
        )
        .unwrap();

        assert!(s.unbind("work", &Trigger::KeyPress(1)).unwrap());
        assert!(!s.unbind("work", &Trigger::KeyPress(1)).unwrap());
        assert!(s.unbind("missing", &Trigger::KeyPress(1)).is_err());
        assert!(s.unbind("work", &Trigger::KeyPress(9)).is_err());
        s.persist().unwrap();
        drop(s);

        let s = LayerStore::open_at(&p).unwrap();
        assert_eq!(s.layers()["work"].bindings.get(&Trigger::KeyPress(1)), None);
        assert_eq!(
            s.layers()["work"].bindings.get(&Trigger::Rotation(1, 2)),
            Some(&Action::Emit("legacy-exact".into()))
        );
        let _ = fs::remove_dir_all(p);
    }

    #[test]
    fn directional_encoder_and_swipe_triggers_are_resolved_deterministically() {
        let p = temp();
        let mut store = LayerStore::open_at(&p).unwrap();
        store
            .bind(
                "Base",
                Trigger::EncoderClockwise(1),
                Action::Emit("clockwise-any".into()),
            )
            .unwrap();
        store
            .bind(
                "Base",
                Trigger::EncoderCounterClockwise(2),
                Action::Emit("counter-any".into()),
            )
            .unwrap();
        store
            .bind(
                "Base",
                Trigger::Rotation(1, 1),
                Action::Emit("clockwise-exact".into()),
            )
            .unwrap();
        store
            .bind(
                "Base",
                Trigger::TouchSwipe(SwipeDirection::Right),
                Action::Emit("swipe-right".into()),
            )
            .unwrap();
        store
            .bind(
                "Base",
                Trigger::TouchSwipe(SwipeDirection::Left),
                Action::Emit("swipe-left".into()),
            )
            .unwrap();
        store
            .bind(
                "Base",
                Trigger::TouchSwipe(SwipeDirection::Up),
                Action::Emit("swipe-up".into()),
            )
            .unwrap();
        store
            .bind(
                "Base",
                Trigger::TouchSwipe(SwipeDirection::Down),
                Action::Emit("swipe-down".into()),
            )
            .unwrap();
        store
            .bind(
                "Base",
                Trigger::TouchFlick,
                Action::Emit("generic-flick".into()),
            )
            .unwrap();

        assert_eq!(
            store.matching_action(&Event::Rotation { index: 0, ticks: 1 }),
            Some(Action::Emit("clockwise-exact".into()))
        );
        assert_eq!(
            store.matching_action(&Event::Rotation { index: 0, ticks: 7 }),
            Some(Action::Emit("clockwise-any".into()))
        );
        assert_eq!(
            store.matching_action(&Event::Rotation {
                index: 1,
                ticks: -9,
            }),
            Some(Action::Emit("counter-any".into()))
        );
        assert_eq!(
            store.matching_action(&Event::Rotation { index: 0, ticks: 0 }),
            None
        );
        assert_eq!(
            store.matching_action(&Event::Rotation { index: 9, ticks: 7 }),
            None
        );
        assert_eq!(
            store.matching_action(&Event::EncoderButton {
                index: 0,
                pressed: false,
            }),
            None
        );
        assert_eq!(
            store.matching_action(&Event::TouchFlick {
                start_x: 10,
                start_y: 10,
                end_x: 20,
                end_y: 12,
            }),
            Some(Action::Emit("swipe-right".into()))
        );
        assert_eq!(
            store.matching_action(&Event::TouchFlick {
                start_x: 20,
                start_y: 10,
                end_x: 10,
                end_y: 12,
            }),
            Some(Action::Emit("swipe-left".into()))
        );
        assert_eq!(
            store.matching_action(&Event::TouchFlick {
                start_x: 10,
                start_y: 20,
                end_x: 12,
                end_y: 10,
            }),
            Some(Action::Emit("swipe-up".into()))
        );
        assert_eq!(
            store.matching_action(&Event::TouchFlick {
                start_x: 10,
                start_y: 10,
                end_x: 12,
                end_y: 20,
            }),
            Some(Action::Emit("swipe-down".into()))
        );
        assert_eq!(
            store.matching_action(&Event::TouchFlick {
                start_x: 10,
                start_y: 10,
                end_x: 20,
                end_y: 20,
            }),
            Some(Action::Emit("swipe-right".into()))
        );
        assert_eq!(
            store.matching_action(&Event::TouchFlick {
                start_x: 10,
                start_y: 10,
                end_x: 10,
                end_y: 10,
            }),
            Some(Action::Emit("generic-flick".into()))
        );
        let _ = fs::remove_dir_all(p);
    }

    #[test]
    fn directional_triggers_persist_and_layers_stay_isolated() {
        let p = temp();
        let mut store = LayerStore::open_at(&p).unwrap();
        store.create("Studio").unwrap();
        store
            .bind(
                "Base",
                Trigger::KeyPress(1),
                Action::SwitchLayer("Studio".into()),
            )
            .unwrap();
        store
            .bind(
                "Studio",
                Trigger::EncoderClockwise(1),
                Action::Emit("studio-clockwise".into()),
            )
            .unwrap();
        store
            .bind(
                "Studio",
                Trigger::TouchSwipe(SwipeDirection::Left),
                Action::Emit("studio-left".into()),
            )
            .unwrap();
        store.persist().unwrap();

        let mut store = LayerStore::open_at(&p).unwrap();
        assert_eq!(
            store.matching_action(&Event::Rotation { index: 0, ticks: 3 }),
            None
        );
        let Some(Action::SwitchLayer(target)) = store.matching_action(&Event::Key {
            index: 0,
            pressed: true,
        }) else {
            panic!("Base key should select the independently configured Studio layer");
        };
        assert!(store.apply_switch(&target));
        assert_eq!(store.active(), "Studio");
        assert_eq!(
            store.matching_action(&Event::Rotation { index: 0, ticks: 3 }),
            Some(Action::Emit("studio-clockwise".into()))
        );
        assert_eq!(
            store.matching_action(&Event::TouchFlick {
                start_x: 40,
                start_y: 10,
                end_x: 10,
                end_y: 30,
            }),
            Some(Action::Emit("studio-left".into()))
        );
        let _ = fs::remove_dir_all(p);
    }

    #[test]
    fn rejects_incompatible_directional_trigger_indices() {
        assert!(validate_trigger(&PLUS, &Trigger::EncoderClockwise(0)).is_err());
        assert!(validate_trigger(&PLUS, &Trigger::EncoderCounterClockwise(5)).is_err());
        assert!(decode_trigger(&PLUS, "r:1:+").is_ok());
        assert!(decode_trigger(&PLUS, "r:1:-").is_ok());
        assert!(decode_trigger(&PLUS, "swipe:left").is_ok());
        assert!(decode_trigger(&PLUS, "swipe:diagonal").is_err());
        for row in ["b:x", "r:x:+", "r:x:-", "r:x:2"] {
            assert_eq!(
                decode_trigger(&PLUS, row),
                Err("invalid dial".into()),
                "{row}"
            );
        }
    }

    #[test]
    fn event_capabilities_match_only_their_typed_trigger() {
        let p = temp();
        let mut store = LayerStore::open_at(&p).unwrap();
        let cases = [
            (
                Trigger::KeyPress(1),
                Event::Key {
                    index: 0,
                    pressed: true,
                },
                Some(Action::Emit("key-press".into())),
            ),
            (
                Trigger::EncoderPress(1),
                Event::EncoderButton {
                    index: 0,
                    pressed: true,
                },
                Some(Action::Emit("encoder-press".into())),
            ),
            (
                Trigger::Rotation(1, 2),
                Event::Rotation { index: 0, ticks: 2 },
                Some(Action::Emit("rotation-positive".into())),
            ),
            (
                Trigger::Rotation(1, -2),
                Event::Rotation {
                    index: 0,
                    ticks: -2,
                },
                Some(Action::Emit("rotation-negative".into())),
            ),
            (
                Trigger::TouchTap,
                Event::TouchTap { x: 10, y: 20 },
                Some(Action::Emit("touch-tap".into())),
            ),
            (
                Trigger::TouchPress,
                Event::TouchPress { x: 10, y: 20 },
                Some(Action::Emit("touch-press".into())),
            ),
            (
                Trigger::TouchFlick,
                Event::TouchFlick {
                    start_x: 10,
                    start_y: 20,
                    end_x: 30,
                    end_y: 40,
                },
                Some(Action::Emit("touch-flick".into())),
            ),
        ];

        for (trigger, _, action) in &cases {
            store
                .bind("Base", trigger.clone(), action.clone().unwrap())
                .unwrap();
        }

        for (trigger, event, expected) in &cases {
            match trigger {
                // A tap or hold names its touch section first, then the strip.
                Trigger::TouchTap | Trigger::TouchPress => {
                    assert!(Trigger::event_triggers(&PLUS, event).contains(trigger));
                }
                Trigger::TouchFlick => {}
                _ => assert_eq!(Trigger::from_event(event), Some(trigger.clone())),
            }
            assert_eq!(store.matching_action(event), expected.clone());
        }

        let non_triggers = [
            Event::Key {
                index: 0,
                pressed: false,
            },
            Event::EncoderButton {
                index: 0,
                pressed: false,
            },
        ];
        for event in &non_triggers {
            assert_eq!(Trigger::from_event(event), None);
            assert_eq!(store.matching_action(event), None);
        }

        assert_eq!(
            store.matching_action(&Event::EncoderButton {
                index: 0,
                pressed: true,
            }),
            Some(Action::Emit("encoder-press".into()))
        );
        assert_ne!(
            Trigger::from_event(&Event::Rotation { index: 0, ticks: 2 }),
            Trigger::from_event(&Event::EncoderButton {
                index: 0,
                pressed: true,
            })
        );
        let _ = fs::remove_dir_all(p);
    }

    #[test]
    fn invalid_config_and_actions_are_rejected_safely() {
        let p = temp();
        fs::write(p.join("layers.conf"), "bad\n").unwrap();
        let mut s = LayerStore::open_at(&p).unwrap();
        assert_eq!(s.active(), "Base");
        assert!(!s.diagnostics().is_empty());
        assert!(decode_trigger(&PLUS, "k:9").is_err());
        assert!(decode_action("switch:6e6f7065").is_ok());
        assert!(s
            .bind("Base", Trigger::KeyPress(1), Action::Emit("\n".into()))
            .is_err());
        let _ = fs::remove_dir_all(p);
    }
    #[test]
    fn migrates_legacy_default_layer_and_references_to_base() {
        let p = temp();
        let config = concat!(
            "streamdeck-layers-v1\n",
            "active\t64656661756c74\n",
            "layer\t64656661756c74\n",
            "layer\t576f726b\n",
            "binding\t64656661756c74\tk:1\tswitch:576f726b\n",
            "binding\t576f726b\tk:2\tswitch:64656661756c74\n",
        );
        fs::write(p.join("layers.conf"), config).unwrap();

        let mut store = LayerStore::open_at(&p).unwrap();
        assert_eq!(store.active(), "Base");
        assert_eq!(store.names(), vec!["Base", "Work"]);
        assert_eq!(
            store.matching_action(&Event::Key {
                index: 0,
                pressed: true,
            }),
            Some(Action::SwitchLayer("Work".into()))
        );
        store.apply_switch("Work");
        assert_eq!(
            store.matching_action(&Event::Key {
                index: 1,
                pressed: true,
            }),
            Some(Action::SwitchLayer("Base".into()))
        );
        store.persist().unwrap();
        let persisted = fs::read_to_string(p.join("layers.conf")).unwrap();
        assert!(!persisted.contains("64656661756c74"));
        assert_eq!(LayerStore::open_at(&p).unwrap().active(), "Work");
        let _ = fs::remove_dir_all(p);
    }
    #[test]
    fn launches_with_argv_without_shell() {
        let args = vec!["a;touch /tmp/nope".to_string()];
        let mut command = Command::new("/usr/bin/printf");
        command.args(&args);
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            vec![std::ffi::OsStr::new(&args[0])]
        );
    }

    #[test]
    fn persists_command_key_and_shortcut_actions() {
        let p = temp();
        let mut store = LayerStore::open_at(&p).unwrap();
        store
            .bind(
                "Base",
                Trigger::KeyPress(1),
                Action::Command("notify-send hi".into()),
            )
            .unwrap();
        store
            .bind(
                "Base",
                Trigger::KeyPress(2),
                Action::KeyPress { key: "A".into() },
            )
            .unwrap();
        store
            .bind(
                "Base",
                Trigger::KeyPress(3),
                Action::Shortcut {
                    modifiers: vec!["SUPER".into(), "SHIFT".into()],
                    key: "S".into(),
                },
            )
            .unwrap();
        store.persist().unwrap();

        let store = LayerStore::open_at(&p).unwrap();
        assert_eq!(
            store.matching_action(&Event::Key {
                index: 0,
                pressed: true
            }),
            Some(Action::Command("notify-send hi".into()))
        );
        assert_eq!(
            store.matching_action(&Event::Key {
                index: 1,
                pressed: true
            }),
            Some(Action::KeyPress { key: "A".into() })
        );
        assert_eq!(
            store.matching_action(&Event::Key {
                index: 2,
                pressed: true
            }),
            Some(Action::Shortcut {
                modifiers: vec!["SHIFT".into(), "SUPER".into()],
                key: "S".into(),
            })
        );
        let _ = fs::remove_dir_all(p);
    }

    #[test]
    fn none_does_not_send_keys_or_start_a_process() {
        let mut executor = ActionExecutor::new(
            MockRunner {
                next_error: Some("must not run".into()),
                ..Default::default()
            },
            MockKeyboard {
                fail: true,
                ..Default::default()
            },
        );
        executor.execute(&Action::None).unwrap();
        assert!(executor.process.argv.is_empty());
        assert!(executor.keyboard.events.is_empty());
    }

    #[test]
    fn executor_routes_keyboard_events_and_preserves_process_argv() {
        let mut executor = ActionExecutor::new(MockRunner::default(), MockKeyboard::default());
        executor
            .execute(&Action::Launch {
                executable: "/usr/bin/printf".into(),
                args: vec!["a;touch /tmp/nope".into(), "".into(), " leading ".into()],
            })
            .unwrap();
        executor
            .execute(&Action::Command("echo $HOME; true".into()))
            .unwrap();
        executor
            .execute(&Action::KeyPress { key: "A".into() })
            .unwrap();
        executor
            .execute(&Action::Shortcut {
                modifiers: vec![],
                key: "CTRL + D".into(),
            })
            .unwrap();
        executor
            .execute(&Action::Shortcut {
                modifiers: vec![],
                key: "SUPER + RETURN".into(),
            })
            .unwrap();
        executor
            .execute(&Action::Shortcut {
                modifiers: vec!["SHIFT".into(), "CTRL".into()],
                key: "SUPER + RETURN".into(),
            })
            .unwrap();
        assert_eq!(
            executor.process.argv,
            vec![
                vec!["/usr/bin/printf", "a;touch /tmp/nope", "", " leading "],
                vec!["/bin/sh", "-c", "echo $HOME; true"],
            ]
        );
        use crate::keyboard::Event::{Key, Sync};
        let down = |code| Key {
            code,
            pressed: true,
        };
        let up = |code| Key {
            code,
            pressed: false,
        };
        assert_eq!(
            executor.keyboard.events,
            vec![
                Sync,
                down(30),
                Sync,
                up(30),
                Sync,
                Sync,
                down(29),
                Sync,
                down(32),
                Sync,
                up(32),
                Sync,
                up(29),
                Sync,
                down(125),
                Sync,
                down(28),
                Sync,
                up(28),
                Sync,
                up(125),
                Sync,
                down(29),
                down(42),
                down(125),
                Sync,
                down(28),
                Sync,
                up(28),
                Sync,
                up(125),
                up(42),
                up(29),
                Sync,
            ]
        );
    }

    #[test]
    fn legacy_key_records_and_modifier_free_shortcuts_keep_physical_triggers() {
        let trigger = decode_trigger(&PLUS, "k:8").unwrap();
        assert_eq!(trigger, Trigger::KeyPress(8));
        assert_eq!(encode_trigger(&trigger), "k:8");
        for key in ["return", "XF86Unsupported"] {
            let record = format!("key:{}", hex(key.as_bytes()));
            let action = decode_action(&record).unwrap();
            assert_eq!(action, Action::KeyPress { key: key.into() });
            assert_eq!(encode_action(&action).unwrap(), record);
        }
        let action = normalize_keyboard_action(Action::Shortcut {
            modifiers: vec![],
            key: "return".into(),
        })
        .unwrap();
        assert_eq!(encode_action(&action).unwrap(), "shortcut::454e544552");
        assert_eq!(
            decode_action(&encode_action(&action).unwrap()).unwrap(),
            action
        );
        let mut executor = ActionExecutor::new(MockRunner::default(), MockKeyboard::default());
        executor
            .execute(&Action::KeyPress {
                key: "return".into(),
            })
            .unwrap();
        executor.execute(&action).unwrap();
        assert!(executor.process.argv.is_empty());
        assert_eq!(executor.keyboard.events.len(), 12);
        assert_eq!(executor.keyboard.events[..6], executor.keyboard.events[6..]);
    }

    #[test]
    fn unsupported_legacy_names_load_without_overwrite_and_fail_without_process() {
        let p = temp();
        let config = format!(
            "{VERSION}\nlayer\t{}\nbinding\t{}\tk:1\tkey:{}\nbinding\t{}\tk:2\tshortcut:{}:{}\n",
            hex(b"Base"),
            hex(b"Base"),
            hex(b"XF86Unsupported"),
            hex(b"Base"),
            hex(b"CONTROL"),
            hex(b"LegacyName")
        );
        fs::write(p.join("layers.conf"), &config).unwrap();
        let mut store = LayerStore::open_at(&p).unwrap();
        assert!(store.diagnostics().is_empty());
        let legacy = store.layers()["Base"].bindings.clone();
        assert!(store
            .bind(
                "Base",
                Trigger::KeyPress(1),
                Action::KeyPress {
                    key: "unknown-new-key".into()
                },
            )
            .is_err());
        assert_eq!(store.layers()["Base"].bindings, legacy);
        let mut executor = ActionExecutor::new(MockRunner::default(), MockKeyboard::default());
        for action in store.layers()["Base"].bindings.values() {
            let error = executor.execute(action).unwrap_err().to_string();
            assert!(error.contains("Unsupported physical key"));
            assert!(error.contains("use ASCII"));
        }
        assert!(executor.process.argv.is_empty());
        assert!(executor.keyboard.events.is_empty());
        assert_eq!(fs::read_to_string(p.join("layers.conf")).unwrap(), config);
        store.persist().unwrap();
        assert_eq!(
            fs::read_to_string(p.join("layers.conf")).unwrap(),
            config.replacen(
                &format!("{VERSION}\n"),
                &format!("{VERSION}\nactive\t{}\n", hex(b"Base")),
                1
            )
        );
        let _ = fs::remove_dir_all(p);
    }

    #[test]
    fn keyboard_failure_has_no_process_fallback() {
        let mut executor = ActionExecutor::new(
            MockRunner::default(),
            MockKeyboard {
                fail: true,
                ..Default::default()
            },
        );
        let error = executor
            .execute(&Action::Shortcut {
                modifiers: vec![],
                key: "SUPER + RETURN".into(),
            })
            .unwrap_err();
        assert!(error.to_string().contains("uinput access denied"));
        assert!(executor.process.argv.is_empty());
        assert!(executor.execute(&Action::Emit("internal".into())).is_err());
        assert!(executor
            .execute(&Action::SwitchLayer("Base".into()))
            .is_err());
        assert!(executor.process.argv.is_empty());
    }

    #[derive(Default)]
    struct MockKeyboard {
        events: Vec<crate::keyboard::Event>,
        fail: bool,
    }
    impl crate::keyboard::EventSink for MockKeyboard {
        fn emit(&mut self, event: crate::keyboard::Event) -> io::Result<()> {
            self.events.push(event);
            Ok(())
        }
        fn invalidate(&mut self) {}
    }
    impl KeyboardSender for MockKeyboard {
        fn send(&mut self, chord: &Chord) -> io::Result<()> {
            if self.fail {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "uinput access denied",
                ));
            }
            crate::keyboard::emit_chord(self, chord)
        }
    }

    #[test]
    fn rejects_malformed_new_keys_and_accepts_modifier_aliases() {
        assert!(validate_action(&Action::KeyPress { key: "A,B".into() }).is_err());
        assert!(validate_action(&Action::Shortcut {
            modifiers: vec!["SUPER;exec".into()],
            key: "S".into(),
        })
        .is_err());
        assert!(normalize_keyboard_action(Action::Shortcut {
            modifiers: vec!["META".into()],
            key: "S".into(),
        })
        .is_ok());
        assert!(normalize_keyboard_action(Action::KeyPress {
            key: "unknown".into()
        })
        .is_err());
        assert!(normalize_keyboard_action(Action::Shortcut {
            modifiers: vec!["HYPER".into()],
            key: "S".into()
        })
        .is_err());
        assert!(validate_action(&Action::Shortcut {
            modifiers: vec!["SUPER".into(), "SHIFT".into()],
            key: "S".into(),
        })
        .is_ok());
    }

    #[test]
    fn reports_process_nonzero_as_action_failure() {
        let runner = MockRunner {
            next_error: Some("exit status: 2".into()),
            ..Default::default()
        };
        let mut executor = ActionExecutor::new(runner, MockKeyboard::default());
        let err = executor
            .execute(&Action::Command("false".into()))
            .expect_err("nonzero process status should be reported");
        assert!(err.to_string().contains("exit status: 2"));
    }

    #[derive(Default)]
    struct MockRunner {
        argv: Vec<Vec<String>>,
        next_error: Option<String>,
    }

    impl ProcessRunner for MockRunner {
        fn run(&mut self, argv: &[String]) -> io::Result<()> {
            self.argv.push(argv.to_vec());
            match self.next_error.take() {
                Some(error) => Err(io::Error::other(error)),
                None => Ok(()),
            }
        }
    }
}
