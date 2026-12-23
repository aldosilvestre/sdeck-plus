//! Applying a plugin preset (odd/tasks/plugin-presets.md S7, S13): a new keypad page named after
//! the preset in the current profile and folder and, when the preset has dial or touch content, a
//! new touch page in the same profile with its merges. Every binding goes to a new page, so no
//! existing page changes. Built on copies: an error changes neither store.

use super::{invalid, Organization};
use crate::device_model::DeviceModel;
use crate::features::FeatureAction;
use crate::layers::{Action, LayerStore, Trigger};
use crate::plugins::{PluginPreset, PresetSlot};
use std::collections::BTreeSet;
use std::io;

/// Longest page name the organization stores, in bytes.
const MAX_PAGE_NAME_BYTES: usize = 64;

/// A control a preset uses that a model lacks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum MissingControl {
    Key(u8),
    Dial(u8),
    /// A touch section past the model's last one.
    Section(u8),
    /// The preset has touch content (sections or merges) and the model has no touch strip.
    TouchStrip,
}

/// The keys, dials and touch sections `preset` uses that `model` lacks, sorted; empty when it
/// fits. A model without a touch strip lacks the strip itself, not each section.
pub fn missing_preset_controls(model: &DeviceModel, preset: &PluginPreset) -> Vec<MissingControl> {
    let mut missing = BTreeSet::new();
    for key in &preset.keys {
        if !model.is_valid_key(key.key) {
            missing.insert(MissingControl::Key(key.key));
        }
    }
    for dial in &preset.dials {
        if !model.is_valid_dial(dial.dial) {
            missing.insert(MissingControl::Dial(dial.dial));
        }
    }
    let sections: BTreeSet<u8> = preset
        .touch
        .iter()
        .flat_map(|touch| touch.sections.iter().map(|section| section.section))
        .chain(
            preset
                .merges()
                .iter()
                .flat_map(|&(first, last)| first..=last),
        )
        .collect();
    let touch = preset
        .touch
        .as_ref()
        .is_some_and(|touch| !touch.sections.is_empty() || !touch.merge.is_empty());
    if touch && (!model.has_touch() || model.zones() == 0) {
        missing.insert(MissingControl::TouchStrip);
    } else {
        for section in sections {
            if !model.is_valid_zone(section) {
                missing.insert(MissingControl::Section(section));
            }
        }
    }
    missing.into_iter().collect()
}

/// `missing` in words, ranges joined: "keys 16-36, dial 1 and a touch strip".
pub fn describe_missing_controls(missing: &[MissingControl]) -> String {
    let numbers = |pick: fn(MissingControl) -> Option<u8>| -> Vec<u8> {
        missing.iter().copied().filter_map(pick).collect()
    };
    let mut parts = Vec::new();
    for (one, many, list) in [
        (
            "key",
            "keys",
            numbers(|control| match control {
                MissingControl::Key(n) => Some(n),
                _ => None,
            }),
        ),
        (
            "dial",
            "dials",
            numbers(|control| match control {
                MissingControl::Dial(n) => Some(n),
                _ => None,
            }),
        ),
        (
            "touch section",
            "touch sections",
            numbers(|control| match control {
                MissingControl::Section(n) => Some(n),
                _ => None,
            }),
        ),
    ] {
        if !list.is_empty() {
            let noun = if list.len() == 1 { one } else { many };
            parts.push(format!("{noun} {}", ranges(&list)));
        }
    }
    if missing.contains(&MissingControl::TouchStrip) {
        parts.push("a touch strip".to_owned());
    }
    match parts.split_last() {
        None => String::new(),
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
    }
}

/// Sorted numbers as ranges: `[16, 17, 18, 20]` -> "16-18, 20".
fn ranges(numbers: &[u8]) -> String {
    let mut runs: Vec<(u8, u8)> = Vec::new();
    for &number in numbers {
        match runs.last_mut() {
            Some((_, last)) if number == last.saturating_add(1) => *last = number,
            _ => runs.push((number, number)),
        }
    }
    runs.iter()
        .map(|&(first, last)| {
            if first == last {
                first.to_string()
            } else {
                format!("{first}-{last}")
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Whether applying `preset` creates a touch page: it binds a dial or a touch section, or merges
/// sections. A keys-only preset creates only a keypad page.
pub fn preset_needs_touch_page(preset: &PluginPreset) -> bool {
    !preset.dials.is_empty()
        || preset
            .touch
            .as_ref()
            .is_some_and(|touch| !touch.sections.is_empty() || !touch.merge.is_empty())
}

/// What [`Organization::apply_plugin_preset`] would create now, for the confirmation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PresetPlan {
    /// The profile that receives the new pages (the current one).
    pub profile: String,
    /// The new keypad page's name: the preset's, numbered ("Name 2") when the current folder
    /// already has a page by that name.
    pub page_name: String,
    /// Whether a new touch page is created as well.
    pub touch_page: bool,
}

/// The pages [`Organization::apply_plugin_preset`] created. Both are selected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppliedPreset {
    /// Layer key of the new keypad page.
    pub page: String,
    /// What to show for it; see [`super::PageNames`].
    pub page_name: String,
    /// Owner of the new touch page, when the preset has dial or touch content.
    pub touch_page: Option<String>,
}

impl Organization {
    /// What applying `preset` would create in the current profile and folder; changes nothing.
    ///
    /// # Errors
    /// The preset uses a key, dial or touch section the store's model lacks; the message says
    /// which.
    pub fn plan_plugin_preset(
        &self,
        layers: &LayerStore,
        preset: &PluginPreset,
    ) -> io::Result<PresetPlan> {
        let model = layers.model();
        let missing = missing_preset_controls(model, preset);
        if !missing.is_empty() {
            return Err(invalid(&format!(
                "the preset needs controls the {} lacks: {}",
                model.name,
                describe_missing_controls(&missing)
            )));
        }
        Ok(PresetPlan {
            profile: self.current(layers).profile,
            page_name: self.unique_page_name(layers, &preset.name),
            touch_page: preset_needs_touch_page(preset),
        })
    }

    /// Apply `preset` of plugin `plugin_id`, in memory: create and select a new keypad page
    /// named after it in the current profile and folder; when it has dial or touch content,
    /// create and select a new touch page in that profile and merge its sections; then bind
    /// every placement to the plugin action. A dial's `turn` goes on both turning directions.
    /// Existing pages are never changed. Persist both stores together afterwards (the
    /// paired layers save, then the organization).
    ///
    /// # Errors
    /// Controls the model lacks, page or touch page limits, an unfinished touch page
    /// migration, an invalid touchscreen configuration or a binding the store refuses;
    /// `self` and `layers` are unchanged then.
    pub fn apply_plugin_preset(
        &mut self,
        layers: &mut LayerStore,
        plugin_id: &str,
        preset: &PluginPreset,
    ) -> io::Result<AppliedPreset> {
        let plan = self.plan_plugin_preset(layers, preset)?;
        let mut organization = self.clone();
        let mut next = layers.clone();
        let page = organization.create_named_page(&mut next, &plan.page_name)?;
        // The new keypad page joins its profile's touch pages before any dial or section binds.
        next.sync_touchscreen_profiles(&organization)?;
        let touch_page = if plan.touch_page {
            Some(next.create_touchscreen_page(&plan.profile)?)
        } else {
            None
        };
        if let Some(owner) = &touch_page {
            for &(first, last) in preset.merges() {
                next.merge_sections(owner, first, last)?;
            }
        }
        for (slot, binding) in preset.bindings(plugin_id) {
            let (owner, triggers) = match slot {
                PresetSlot::Key(n) => (Some(&page), vec![Trigger::KeyPress(n)]),
                PresetSlot::DialTurn(n) => (
                    touch_page.as_ref(),
                    vec![
                        Trigger::EncoderClockwise(n),
                        Trigger::EncoderCounterClockwise(n),
                    ],
                ),
                PresetSlot::DialPress(n) => (touch_page.as_ref(), vec![Trigger::EncoderPress(n)]),
                PresetSlot::SectionTap(n) => (touch_page.as_ref(), vec![Trigger::ZoneTap(n)]),
                PresetSlot::SectionPress(n) => (touch_page.as_ref(), vec![Trigger::ZonePress(n)]),
            };
            let owner = owner.ok_or_else(|| invalid(&format!("{slot} needs a touch page")))?;
            let action = Action::Feature(FeatureAction::Plugin(binding));
            for trigger in triggers {
                next.bind(owner, trigger, action.clone())?;
            }
        }
        *self = organization;
        *layers = next;
        // The plan's name is unique in its folder only; a namesake elsewhere adds the number.
        let page_name = self.page_names().name(&page).to_owned();
        Ok(AppliedPreset {
            page,
            page_name,
            touch_page,
        })
    }

    /// `wanted` (trimmed, cut to the name limit) when no page of the current folder has that
    /// name, else the first free "wanted 2", "wanted 3", ...
    fn unique_page_name(&self, layers: &LayerStore, wanted: &str) -> String {
        let view = self.active_view(layers);
        let taken: BTreeSet<String> = self
            .views
            .iter()
            .filter(|(key, candidate)| {
                layers.layers().contains_key(*key) && candidate.same_folder(&view)
            })
            .map(|(_, candidate)| candidate.page_name())
            .collect();
        let wanted = cut(wanted.trim(), MAX_PAGE_NAME_BYTES).trim_end();
        if !taken.contains(wanted) {
            return wanted.to_owned();
        }
        (2u32..)
            .map(|number| {
                let suffix = format!(" {number}");
                let room = MAX_PAGE_NAME_BYTES - suffix.len();
                format!("{}{suffix}", cut(wanted, room).trim_end())
            })
            .find(|candidate| !taken.contains(candidate))
            .expect("a folder holds fewer pages than numbers")
    }
}

/// The longest prefix of `text` of at most `bytes` bytes that ends on a character boundary.
fn cut(text: &str, bytes: usize) -> &str {
    let mut end = bytes.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}
