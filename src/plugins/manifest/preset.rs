//! Presets: ready-made layouts of a plugin's own actions on keys, dials and touch sections,
//! declared in the manifest (`presets`) and applied only by the user, after confirmation, to a
//! new keypad page and a new touch page. Parsing never applies anything.

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fmt;

use super::{valid_id, valid_label, PluginControl, PluginManifest, Settings};
use crate::device_model::DeviceModel;
use crate::plugins::{PluginBinding, PluginError};

/// Most presets one manifest may declare.
pub const MAX_PRESETS: usize = 8;
/// Longest preset description, like an action's.
const MAX_DESCRIPTION_CHARS: usize = 256;

/// One action of the same plugin with its settings, as a preset places it on a dial or section.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PresetAction {
    pub action: String,
    #[serde(default)]
    pub settings: Settings,
}

/// A key (1-based) bound to one action.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PresetKey {
    pub key: u8,
    pub action: String,
    #[serde(default)]
    pub settings: Settings,
}

/// A dial (1-based) with its turn and/or press action.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PresetDial {
    pub dial: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<PresetAction>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub press: Option<PresetAction>,
}

/// A touch section (1-based; a merged one is named by its first section) with its tap and/or
/// press action.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PresetSection {
    pub section: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tap: Option<PresetAction>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub press: Option<PresetAction>,
}

/// The touch page of a preset: merged section spans `[first, last]` and section bindings.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PresetTouch {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub merge: Vec<(u8, u8)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sections: Vec<PresetSection>,
}

/// One preset of a validated manifest. Its settings are already validated and defaulted.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PluginPreset {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<PresetKey>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dials: Vec<PresetDial>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub touch: Option<PresetTouch>,
}

/// Where a preset puts one binding. Numbers are 1-based; a section of a merged span is named by
/// the span's first section.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PresetSlot {
    Key(u8),
    DialTurn(u8),
    DialPress(u8),
    SectionTap(u8),
    SectionPress(u8),
}

impl PresetSlot {
    /// The control kind an action needs in its `controls` to be placed here.
    pub fn control(self) -> PluginControl {
        match self {
            Self::Key(_) => PluginControl::Key,
            Self::DialTurn(_) => PluginControl::DialTurn,
            Self::DialPress(_) => PluginControl::DialPress,
            Self::SectionTap(_) | Self::SectionPress(_) => PluginControl::Touch,
        }
    }
}

impl fmt::Display for PresetSlot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Key(n) => write!(f, "key {n}"),
            Self::DialTurn(n) => write!(f, "dial {n} turn"),
            Self::DialPress(n) => write!(f, "dial {n} press"),
            Self::SectionTap(n) => write!(f, "section {n} tap"),
            Self::SectionPress(n) => write!(f, "section {n} press"),
        }
    }
}

/// The highest key, dial and touch section numbers a preset may name: the largest of every model
/// the app can run. Whether a preset fits the current model is checked when it is applied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PresetBounds {
    pub keys: u8,
    pub dials: u8,
    pub sections: u8,
}

impl PresetBounds {
    pub fn of_all_models() -> Self {
        let largest = |count: fn(&DeviceModel) -> u8| {
            DeviceModel::connectable().map(count).max().unwrap_or(0)
        };
        Self {
            keys: largest(DeviceModel::keys),
            dials: largest(|model| model.dials),
            sections: largest(DeviceModel::zones),
        }
    }
}

/// Checks every preset of `manifest` and returns them with validated, defaulted settings.
pub(super) fn normalized(manifest: &PluginManifest) -> Result<Vec<PluginPreset>, String> {
    if manifest.presets.len() > MAX_PRESETS {
        return Err(format!("more than {MAX_PRESETS} presets"));
    }
    let bounds = PresetBounds::of_all_models();
    let mut ids = BTreeSet::new();
    let mut presets = Vec::with_capacity(manifest.presets.len());
    for preset in &manifest.presets {
        valid_id(&preset.id)?;
        if !ids.insert(preset.id.as_str()) {
            return Err(format!("duplicate preset id `{}`", preset.id));
        }
        preset
            .check_layout(bounds)
            .map_err(|message| format!("preset `{}`: {message}", preset.id))?;
        let mut checked = preset.clone();
        checked
            .fill_settings(manifest)
            .map_err(|message| format!("preset `{}`: {message}", preset.id))?;
        presets.push(checked);
    }
    Ok(presets)
}

/// The manifest spelling of a control, as written in `controls`.
fn spelling(control: PluginControl) -> &'static str {
    match control {
        PluginControl::Key => "key",
        PluginControl::DialTurn => "dial_turn",
        PluginControl::DialPress => "dial_press",
        PluginControl::Touch => "touch",
    }
}

fn in_range(what: &str, number: u8, max: u8) -> Result<(), String> {
    if (1..=max).contains(&number) {
        Ok(())
    } else {
        Err(format!("{what} {number} is out of range 1-{max}"))
    }
}

fn once(seen: &mut BTreeSet<u8>, what: &str, number: u8) -> Result<(), String> {
    if seen.insert(number) {
        Ok(())
    } else {
        Err(format!("{what} {number} is listed twice"))
    }
}

impl PluginPreset {
    /// Name, description, numbers, duplicates and merges; actions are checked afterwards.
    fn check_layout(&self, bounds: PresetBounds) -> Result<(), String> {
        valid_label(&self.name)?;
        if self
            .description
            .as_ref()
            .is_some_and(|text| text.chars().count() > MAX_DESCRIPTION_CHARS)
        {
            return Err(format!(
                "description exceeds {MAX_DESCRIPTION_CHARS} characters"
            ));
        }
        let mut keys = BTreeSet::new();
        for key in &self.keys {
            in_range("key", key.key, bounds.keys)?;
            once(&mut keys, "key", key.key)?;
        }
        let mut dials = BTreeSet::new();
        for dial in &self.dials {
            in_range("dial", dial.dial, bounds.dials)?;
            once(&mut dials, "dial", dial.dial)?;
            if dial.turn.is_none() && dial.press.is_none() {
                return Err(format!("dial {} has no turn or press", dial.dial));
            }
        }
        let mut spans = self.merges().to_vec();
        for &(first, last) in &spans {
            if first < 1 || first >= last || last > bounds.sections {
                return Err(format!(
                    "merge [{first}, {last}] must have 1 <= first < last <= {}",
                    bounds.sections
                ));
            }
        }
        spans.sort_unstable();
        if let Some(pair) = spans.windows(2).find(|pair| pair[1].0 <= pair[0].1) {
            return Err(format!(
                "merges [{}, {}] and [{}, {}] overlap",
                pair[0].0, pair[0].1, pair[1].0, pair[1].1
            ));
        }
        let mut sections = BTreeSet::new();
        for section in self.touch.iter().flat_map(|touch| &touch.sections) {
            let number = section.section;
            in_range("section", number, bounds.sections)?;
            once(&mut sections, "section", number)?;
            if section.tap.is_none() && section.press.is_none() {
                return Err(format!("section {number} has no tap or press"));
            }
            if let Some((first, last)) = spans
                .iter()
                .find(|(first, last)| *first < number && number <= *last)
            {
                return Err(format!(
                    "section {number} is inside merged sections {first}-{last}; bind section {first}"
                ));
            }
        }
        if self.placements().is_empty() {
            return Err("binds nothing".into());
        }
        Ok(())
    }

    /// Every binding must name an action of `manifest` that supports its control; its settings
    /// are replaced by the validated payload with defaults filled in.
    fn fill_settings(&mut self, manifest: &PluginManifest) -> Result<(), String> {
        self.for_each_placement(|slot, action_id, settings| {
            let action = manifest
                .action(action_id)
                .ok_or_else(|| format!("{slot} uses unknown action `{action_id}`"))?;
            let control = slot.control();
            if !action.controls.contains(&control) {
                return Err(format!(
                    "{slot}: action `{action_id}` does not support `{}`",
                    spelling(control)
                ));
            }
            *settings = action
                .validate_settings(settings)
                .map_err(|error| match error {
                    PluginError::InvalidSettings(message) => format!("{slot}: {message}"),
                    other => format!("{slot}: {other}"),
                })?;
            Ok(())
        })
    }

    fn for_each_placement(
        &mut self,
        mut visit: impl FnMut(PresetSlot, &str, &mut Settings) -> Result<(), String>,
    ) -> Result<(), String> {
        for key in &mut self.keys {
            visit(PresetSlot::Key(key.key), &key.action, &mut key.settings)?;
        }
        for dial in &mut self.dials {
            if let Some(turn) = &mut dial.turn {
                visit(
                    PresetSlot::DialTurn(dial.dial),
                    &turn.action,
                    &mut turn.settings,
                )?;
            }
            if let Some(press) = &mut dial.press {
                visit(
                    PresetSlot::DialPress(dial.dial),
                    &press.action,
                    &mut press.settings,
                )?;
            }
        }
        for section in self.touch.iter_mut().flat_map(|touch| &mut touch.sections) {
            if let Some(tap) = &mut section.tap {
                visit(
                    PresetSlot::SectionTap(section.section),
                    &tap.action,
                    &mut tap.settings,
                )?;
            }
            if let Some(press) = &mut section.press {
                visit(
                    PresetSlot::SectionPress(section.section),
                    &press.action,
                    &mut press.settings,
                )?;
            }
        }
        Ok(())
    }

    /// Merged touch section spans `(first, last)`, as declared.
    pub fn merges(&self) -> &[(u8, u8)] {
        self.touch.as_ref().map_or(&[], |touch| &touch.merge)
    }

    /// Every binding the preset places, as a [`PluginBinding`] of `plugin_id`: keys, then dials
    /// (turn, press), then sections (tap, press), each in declaration order.
    pub fn bindings(&self, plugin_id: &str) -> Vec<(PresetSlot, PluginBinding)> {
        self.placements()
            .into_iter()
            .map(|(slot, action, settings)| {
                (
                    slot,
                    PluginBinding::new(plugin_id, action, settings.clone()),
                )
            })
            .collect()
    }

    fn placements(&self) -> Vec<(PresetSlot, &str, &Settings)> {
        let mut out: Vec<(PresetSlot, &str, &Settings)> = Vec::new();
        for key in &self.keys {
            out.push((PresetSlot::Key(key.key), &key.action, &key.settings));
        }
        for dial in &self.dials {
            let parts = [
                (PresetSlot::DialTurn(dial.dial), &dial.turn),
                (PresetSlot::DialPress(dial.dial), &dial.press),
            ];
            for (slot, part) in parts {
                if let Some(part) = part {
                    out.push((slot, &part.action, &part.settings));
                }
            }
        }
        for section in self.touch.iter().flat_map(|touch| &touch.sections) {
            let parts = [
                (PresetSlot::SectionTap(section.section), &section.tap),
                (PresetSlot::SectionPress(section.section), &section.press),
            ];
            for (slot, part) in parts {
                if let Some(part) = part {
                    out.push((slot, &part.action, &part.settings));
                }
            }
        }
        out
    }
}
