//! Persistent app-local input layers and action planning.

use crate::{
    binding_editor::{control_triggers, ControlKind},
    device_model::{DeviceModel, PLUS},
    keyboard::{parse_chord, supported_key_names, Modifier},
    organization::PageNames,
    protocol::Event,
};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    sync::Arc,
};

mod control_edit;
mod executor;
mod format;
mod plugin_bindings;
pub(crate) mod root_lock;
mod touch_buttons;
mod touchscreen;

pub use control_edit::{ControlEdit, ControlSnapshot, RestoreError};
pub use executor::{ActionExecutor, KeyboardSender, ProcessRunner, SystemProcessRunner};
pub(crate) use format::{decode_action, encode_action, unknown_action_kind, unknown_trigger_kind};
use format::{
    decode_display_binding, decode_trigger, encode_display_binding, encode_trigger,
    has_kept_binding, hex, log_conflicts, parse, KeptControl, KeptKind, KeptRow,
};
pub use format::{ConfigConflict, CONFLICT_LOG};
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
mod tests;
