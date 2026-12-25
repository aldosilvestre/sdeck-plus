//! Live fader readings on keys and touch sections bound to "OBS source volume": the level of
//! the source's mixer slider and its mute state, drawn like the system volume. Independent of
//! the signal meter (`obs_meters`), which follows the same sources' peaks.
use super::{obs_watch::Watcher, plugin_values::Shown, FeatureRuntime};
use crate::{ArtworkTarget, ArtworkUi};
use sdeck_plus::{
    info::{obs_volume_value, InformationBinding},
    layers::Trigger,
    obs::InputVolume,
};
use std::path::PathBuf;

/// The `obs-volume` watcher. It follows OBS's own events, so a fader moved in OBS reaches the
/// pictures without polling; a quiet connection asks by itself whether to go on.
const VOLUME: Watcher<InputVolume> = Watcher {
    thread: "obs-volume",
    watch: |client, names, running, publish| {
        client.watch_input_volumes(
            names,
            |values| {
                publish(values);
                true
            },
            running,
        )
    },
    targets: ArtworkUi::obs_volume_targets,
    value: obs_volume_value,
    values: |info| &mut info.obs_volumes,
    shown: Shown::ObsVolume,
};

impl ArtworkUi {
    /// Keys, touch sections and the information window on `layer` whose information is an OBS
    /// source volume, with the source each one names. An explicit built-in information choice
    /// on the same control wins, as it does over every other information binding.
    pub(super) fn obs_volume_targets(&self, layer: &str) -> Vec<(ArtworkTarget, String)> {
        let store = self.layers.borrow();
        let model = store.model();
        let mut targets = Vec::new();
        for key in model.key_numbers() {
            let trigger = Trigger::KeyPress(key);
            if store.info_source(layer, &trigger).is_some() {
                continue;
            }
            if let Some(InformationBinding::ObsVolume { input }) =
                store.information(layer, &trigger)
            {
                targets.push((ArtworkTarget::Keypad(key), input));
            }
        }
        for zone in model.zone_numbers() {
            if store.zone_info_source(layer, zone).is_some() {
                continue;
            }
            if let Some(InformationBinding::ObsVolume { input }) =
                store.zone_information(layer, zone)
            {
                targets.push((ArtworkTarget::EncoderZone(zone), input));
            }
        }
        if model.has_info_window() {
            if let Some(InformationBinding::ObsVolume { input }) =
                store.information(layer, &Trigger::Window)
            {
                targets.push((ArtworkTarget::TouchStripBackground, input));
            }
        }
        targets
    }
}

impl FeatureRuntime {
    pub(super) fn stop_volume_worker(&self) {
        if let Some(timer) = self.volume_timer.borrow_mut().take() {
            timer.remove();
        }
        self.artwork.info.borrow_mut().obs_volumes.clear();
    }

    pub(super) fn start_volume_worker(&self, root: PathBuf) {
        self.stop_volume_worker();
        *self.volume_timer.borrow_mut() = self.watch_obs(root, VOLUME);
    }
}
