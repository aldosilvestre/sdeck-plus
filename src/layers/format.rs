use super::{
    drop_switches, invalid, needs_entry_for_information, shows_information, validate_action,
    validate_binding_action, validate_name, validate_trigger, Action, DisplayBindingKind, Layer,
    PageReturn, SwipeDirection, Trigger, DEFAULT_LAYER, LEGACY_DEFAULT_LAYER, MAX_FIELD,
    MAX_LAYERS, VERSION,
};
use crate::device_model::DeviceModel;
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};

pub(super) fn hex(bytes: &[u8]) -> String {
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
pub(super) fn encode_trigger(t: &Trigger) -> String {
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
pub(super) fn decode_trigger(model: &DeviceModel, s: &str) -> Result<Trigger, String> {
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
pub(super) fn encode_display_binding(binding: &DisplayBindingKind) -> io::Result<String> {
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

pub(super) fn decode_display_binding(value: &str) -> Result<DisplayBindingKind, String> {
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
pub(super) enum KeptKind {
    Binding,
    PageReturn,
    Info,
}

/// The control a kept row belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum KeptControl {
    Known(Trigger),
    /// A trigger of a control kind this build does not know, as written. Only
    /// deleting its layer drops it: this build cannot select that control.
    Unknown(String),
}

/// A `layers.conf` row this build cannot interpret, stored as read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct KeptRow {
    pub(super) layer: String,
    pub(super) control: KeptControl,
    pub(super) kind: KeptKind,
    pub(super) row: String,
}

impl KeptRow {
    pub(super) fn is_for(&self, trigger: &Trigger) -> bool {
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
pub(super) fn parse(model: &DeviceModel, text: &str) -> Result<Parsed, String> {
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

pub(super) fn has_kept_binding(kept: &[KeptRow], layer: &str, trigger: &Trigger) -> bool {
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

pub(super) fn log_conflicts(root: &Path, conflicts: &[ConfigConflict]) -> io::Result<()> {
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
