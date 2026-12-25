//! The picture commands of one page: keypad background, merged sections, live information and
//! binding icons, and the snapshot of everything the device is to draw.

use super::ArtworkUi;
use crate::feature_runtime::plugin_values::Shown;
use sdeck_plus::{
    binding_icons::BindingIcon,
    event_api::ArtworkCommand,
    layers::SectionSpan,
    local_artwork::{ArtworkStore, ArtworkTarget},
};

impl ArtworkUi {
    /// The keypad background (the Stream Deck Classic's) covers the whole LCD,
    /// keys included, so it goes before every key of `commands`. A page
    /// without one clears the device's only after a background was sent, so
    /// a Classic that never shows one gets key pictures only.
    pub(super) fn keypad_background_first(&self, commands: &mut Vec<ArtworkCommand>, send: bool) {
        let position = commands.iter().position(|command| {
            matches!(
                command,
                ArtworkCommand::Assign {
                    target: ArtworkTarget::TouchStripBackground,
                    ..
                }
            )
        });
        let mut info = self.info.borrow_mut();
        let command = match position.map(|at| commands.remove(at)) {
            Some(assign) => assign,
            None if info.keypad_background_sent => ArtworkCommand::Clear {
                target: ArtworkTarget::TouchStripBackground,
            },
            None => return,
        };
        let assigned = matches!(command, ArtworkCommand::Assign { .. });
        commands.insert(0, command);
        if send {
            info.keypad_background_sent = assigned;
        }
    }

    /// The sections that carry the previous/next page indicators on `layer`:
    /// the first and the last of the shown model, or the merged sections
    /// that start at the first or end at the last (by their first section).
    pub(super) fn indicator_zones(&self, layer: &str) -> Vec<u8> {
        let layers = self.layers.borrow();
        let zones = layers.model().zones();
        if zones == 0 {
            return Vec::new();
        }
        let mut ends = vec![layers.section_span(layer, 1).first];
        let last = layers.section_span(layer, zones).first;
        if !ends.contains(&last) {
            ends.push(last);
        }
        ends
    }

    pub(super) fn indicated_zone(&self, layer: &str, zone: u8) -> bool {
        let (previous, next) = self.layers.borrow().section_indicators(layer, zone);
        previous || next
    }

    /// The merge touch section `target` of `layer` is part of, if any.
    pub(super) fn merged_span(&self, layer: &str, target: ArtworkTarget) -> Option<SectionSpan> {
        let ArtworkTarget::EncoderZone(zone) = target else {
            return None;
        };
        self.layers.borrow().merged_section(layer, zone)
    }

    /// `command` as the device draws it on `layer`: a touch section command
    /// of a merge's first section draws the whole merge
    /// (`ArtworkCommand::Merged`), and the sections a merge takes in draw
    /// nothing of their own (`None`). Everything else is unchanged.
    fn merged_command(&self, layer: &str, command: ArtworkCommand) -> Option<ArtworkCommand> {
        let zone = match &command {
            ArtworkCommand::Assign {
                target: ArtworkTarget::EncoderZone(zone),
                ..
            }
            | ArtworkCommand::Clear {
                target: ArtworkTarget::EncoderZone(zone),
            }
            | ArtworkCommand::ComposeInfo {
                target: ArtworkTarget::EncoderZone(zone),
                ..
            }
            | ArtworkCommand::ComposeIcon {
                target: ArtworkTarget::EncoderZone(zone),
                ..
            }
            | ArtworkCommand::ComposeTouchscreenZone { zone, .. } => *zone,
            _ => return Some(command),
        };
        match self.layers.borrow().merged_section(layer, zone) {
            None => Some(command),
            Some(span) if span.first == zone => Some(ArtworkCommand::Merged {
                last: span.last,
                command: Box::new(command),
            }),
            Some(_) => None,
        }
    }

    /// [`Self::merged_command`] for every command of a snapshot.
    pub(super) fn merged_commands(
        &self,
        layer: &str,
        commands: Vec<ArtworkCommand>,
    ) -> Vec<ArtworkCommand> {
        if self.layers.borrow().merged_sections(layer).is_empty() {
            return commands;
        }
        commands
            .into_iter()
            .filter_map(|command| self.merged_command(layer, command))
            .collect()
    }

    /// Send one picture command for `layer` to the device.
    pub(crate) fn send_merged(&self, layer: &str, command: ArtworkCommand) {
        if let Some(command) = self.merged_command(layer, command) {
            let _ = self.output.send(command);
        }
    }

    fn touchscreen_zone_command(&self, layer: &str, zone: u8) -> ArtworkCommand {
        let (previous, next) = self.layers.borrow().touchscreen_navigation(layer);
        let shown = self.zone_shown(layer, zone);
        ArtworkCommand::ComposeTouchscreenZone {
            zone,
            path: self.drawn_background(layer, ArtworkTarget::EncoderZone(zone)),
            strip_path: self.info_background(layer, ArtworkTarget::TouchStripBackground),
            value: shown
                .map(|shown| self.shown_value(layer, ArtworkTarget::EncoderZone(zone), &shown)),
            previous,
            next,
        }
    }

    pub(crate) fn info_command(
        &self,
        layer: &str,
        target: ArtworkTarget,
        source: sdeck_plus::info::InfoSource,
    ) -> ArtworkCommand {
        self.shown_command(layer, target, &Shown::Info(source))
    }

    pub(crate) fn shown_command(
        &self,
        layer: &str,
        target: ArtworkTarget,
        shown: &Shown,
    ) -> ArtworkCommand {
        if let ArtworkTarget::EncoderZone(zone) = target {
            if self.indicated_zone(layer, zone) {
                return self.touchscreen_zone_command(layer, zone);
            }
        }
        self.info_value_command(layer, target, self.shown_value(layer, target, shown))
    }

    pub(crate) fn info_value_command(
        &self,
        layer: &str,
        target: ArtworkTarget,
        value: sdeck_plus::info::InfoValue,
    ) -> ArtworkCommand {
        ArtworkCommand::ComposeInfo {
            target,
            path: self.drawn_background(layer, target),
            strip_path: if matches!(target, ArtworkTarget::EncoderZone(_)) {
                self.info_background(layer, ArtworkTarget::TouchStripBackground)
            } else {
                None
            },
            value,
        }
    }

    /// Redraw keys and touch sections that show information over their own
    /// artwork; the sections go last so they draw over the strip background.
    pub(crate) fn with_info(
        &self,
        layer: &str,
        commands: Vec<ArtworkCommand>,
    ) -> Vec<ArtworkCommand> {
        let targets = self.shown_targets(layer);
        let shown = |target: &ArtworkTarget| targets.iter().any(|(shown, _)| shown == target);
        let info = |wanted: fn(&ArtworkTarget) -> bool| -> Vec<ArtworkCommand> {
            targets
                .iter()
                .filter(|(target, _)| wanted(target))
                .map(|(target, shown)| self.shown_command(layer, *target, shown))
                .collect()
        };
        let mut other = Vec::new();
        let mut touch = Vec::new();
        for command in commands {
            let target = match &command {
                ArtworkCommand::Assign { target, .. } | ArtworkCommand::Clear { target } => *target,
                ArtworkCommand::ComposeButton { key, .. } => ArtworkTarget::Keypad(*key),
                _ => {
                    other.push(command);
                    continue;
                }
            };
            if shown(&target) {
                continue;
            }
            if matches!(target, ArtworkTarget::Keypad(_)) {
                other.push(command);
            } else {
                touch.push(command);
            }
        }
        other.extend(info(|target| matches!(target, ArtworkTarget::Keypad(_))));
        other.extend(touch);
        other.extend(info(|target| {
            matches!(target, ArtworkTarget::EncoderZone(_))
        }));
        // An information window draws its reading over its own picture.
        other.extend(info(|target| {
            *target == ArtworkTarget::TouchStripBackground
        }));
        for zone in self.indicator_zones(layer) {
            if self.indicated_zone(layer, zone) {
                other.retain(|command| !matches!(command,
                    ArtworkCommand::Assign { target: ArtworkTarget::EncoderZone(shown), .. }
                    | ArtworkCommand::Clear { target: ArtworkTarget::EncoderZone(shown) }
                    | ArtworkCommand::ComposeInfo { target: ArtworkTarget::EncoderZone(shown), .. }
                    | ArtworkCommand::ComposeTouchscreenZone { zone: shown, .. } if *shown == zone
                ));
                other.push(self.touchscreen_zone_command(layer, zone));
            }
        }
        self.with_countdown(layer, self.with_icons(layer, other))
    }

    /// Replace the pictures of keys and touch sections without artwork by
    /// their binding icon, exactly where the preview shows one. Keys keep
    /// their position in the snapshot; sections go after the strip
    /// background, and an indicated section's icon command carries its page
    /// indicators instead of a separate indicator command.
    fn with_icons(&self, layer: &str, mut commands: Vec<ArtworkCommand>) -> Vec<ArtworkCommand> {
        let strip_path = self.info_background(layer, ArtworkTarget::TouchStripBackground);
        let model = self.layers.borrow().model();
        for target in model
            .key_numbers()
            .map(ArtworkTarget::Keypad)
            .chain(model.zone_numbers().map(ArtworkTarget::EncoderZone))
        {
            let Some(icon) = self.control_icon(layer, target) else {
                continue;
            };
            let text = self
                .store
                .borrow()
                .as_ref()
                .and_then(|store| store.button_text_in_layer(layer, target).cloned());
            if icon.icon != BindingIcon::MissingFile
                && !sdeck_plus::binding_icons::key_has_room(text.as_ref())
            {
                continue;
            }
            let command = ArtworkCommand::ComposeIcon {
                target,
                icon: icon.icon,
                caption: icon.caption,
                text,
                path: icon.background,
                strip_path: matches!(target, ArtworkTarget::EncoderZone(_))
                    .then(|| strip_path.clone())
                    .flatten(),
                previous: icon.previous,
                next: icon.next,
            };
            let replaced = commands.iter().position(|existing| match existing {
                ArtworkCommand::Assign { target: shown, .. }
                | ArtworkCommand::Clear { target: shown } => *shown == target,
                ArtworkCommand::ComposeButton { key, .. } => target == ArtworkTarget::Keypad(*key),
                ArtworkCommand::ComposeTouchscreenZone { zone, .. } => {
                    target == ArtworkTarget::EncoderZone(*zone)
                }
                _ => false,
            });
            match replaced {
                Some(index) => commands[index] = command,
                None => commands.push(command),
            }
        }
        commands
    }
}

#[cfg(test)]
pub(crate) fn desired_artwork_commands(store: &ArtworkStore, layer: &str) -> Vec<ArtworkCommand> {
    desired_artwork_commands_for_owners(store, layer, layer, &|_| None)
}

/// `plugin_image` gives the default image of the enabled plugin action a key
/// or touch section stands for, shown where it has no picture of its own.
pub(super) fn desired_artwork_commands_for_owners(
    store: &ArtworkStore,
    layer: &str,
    touch_owner: &str,
    plugin_image: &dyn Fn(ArtworkTarget) -> Option<std::path::PathBuf>,
) -> Vec<ArtworkCommand> {
    let model = store.model();
    // The page's keypad background (the Stream Deck Classic's): sent whole,
    // and each key without artwork of its own shows its share of it. A page
    // without one plans none (see `ArtworkUi::keypad_background_first`).
    let background = model
        .has_keypad_background()
        .then(|| store.assigned_path_in_layer(touch_owner, ArtworkTarget::TouchStripBackground))
        .flatten();
    let mut commands = Vec::new();
    if let Some(path) = &background {
        commands.push(ArtworkCommand::Assign {
            target: ArtworkTarget::TouchStripBackground,
            path: path.clone(),
        });
    }
    commands.extend(model.key_numbers().map(|key| {
        let target = ArtworkTarget::Keypad(key);
        let path = store
            .assigned_path_in_layer(layer, target)
            .or_else(|| {
                background.as_deref().and_then(|background| {
                    sdeck_plus::image_output::keypad_background_crop(model, background, key)
                })
            })
            .or_else(|| plugin_image(target));
        if let Some(text) = store.button_text_in_layer(layer, target) {
            return ArtworkCommand::ComposeButton {
                key,
                path,
                text: text.clone(),
            };
        }
        match path {
            Some(path) => ArtworkCommand::Assign { target, path },
            None => ArtworkCommand::Clear { target },
        }
    }));
    commands.extend(touch_strip_commands(store, touch_owner, plugin_image));
    commands
}

/// The strip (or the Neo's window) and its sections; nothing for a model
/// without such a display, whose device would refuse the picture. A section
/// without artwork shows its `plugin_image`, if any.
pub(crate) fn touch_strip_commands(
    store: &ArtworkStore,
    layer: &str,
    plugin_image: &dyn Fn(ArtworkTarget) -> Option<std::path::PathBuf>,
) -> Vec<ArtworkCommand> {
    let mut commands = Vec::new();
    if !store.model().has_strip() {
        return commands;
    }
    let background = store.assigned_path_in_layer(layer, ArtworkTarget::TouchStripBackground);
    match background {
        Some(path) => commands.push(ArtworkCommand::Assign {
            target: ArtworkTarget::TouchStripBackground,
            path,
        }),
        None => commands.push(ArtworkCommand::Clear {
            target: ArtworkTarget::TouchStripBackground,
        }),
    }
    for zone in store.model().zone_numbers() {
        let target = ArtworkTarget::EncoderZone(zone);
        let path = store
            .assigned_path_in_layer(layer, target)
            .or_else(|| plugin_image(target));
        if let Some(path) = path {
            commands.push(ArtworkCommand::Assign { target, path });
        }
    }
    commands
}
