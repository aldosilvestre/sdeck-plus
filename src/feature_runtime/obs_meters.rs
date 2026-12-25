//! Independent live mixer readings on keys bound to named OBS audio inputs.
use super::{obs_watch::Watcher, plugin_values::Shown, FeatureRuntime};
use crate::{ArtworkTarget, ArtworkUi};
use sdeck_plus::{
    features::FeatureAction,
    info::{Glyph, InfoValue, InformationBinding},
    layers::{Action, Trigger},
    obs::{InputMeter, ObsAction},
};
use std::path::PathBuf;

fn reading(name: &str, meter: Option<&InputMeter>) -> InfoValue {
    let mut value = match meter {
        None => InfoValue::text(Glyph::Microphone, "--"),
        Some(meter) if meter.muted => InfoValue::gauge(Glyph::MicrophoneMuted, 0, "Muted".into()),
        Some(meter) if meter.peak == 0.0 => InfoValue::gauge(Glyph::Microphone, 0, "Silent".into()),
        Some(meter) => {
            let db = 20.0 * meter.peak.log10();
            let level = ((db + 60.0) * 100.0 / 60.0).round().clamp(0.0, 100.0) as u8;
            InfoValue::gauge(Glyph::Microphone, level, format!("{db:.0} dB"))
        }
    };
    value.detail = name.into();
    value.inactive = meter.is_none_or(|m| m.muted);
    value
}

/// The `obs-meter` watcher. Meter events arrive many times a second, so a new request is
/// looked for as each one arrives.
const METER: Watcher<InputMeter> = Watcher {
    thread: "obs-meter",
    watch: |client, names, running, publish| {
        client.watch_input_meters(names, |values| {
            let go_on = running();
            if go_on {
                publish(values);
            }
            go_on
        })
    },
    targets: ArtworkUi::obs_meter_targets,
    value: reading,
    values: |info| &mut info.obs_meters,
    shown: Shown::ObsMeter,
};

impl ArtworkUi {
    pub(super) fn obs_meter_targets(&self, layer: &str) -> Vec<(ArtworkTarget, String)> {
        let store = self.layers.borrow();
        let model = store.model();
        let mut targets = Vec::new();
        for key in model.key_numbers() {
            let trigger = Trigger::KeyPress(key);
            if store.info_source(layer, &trigger).is_some() {
                continue;
            }
            match store.information(layer, &trigger) {
                Some(InformationBinding::ObsMeter { input }) => {
                    targets.push((ArtworkTarget::Keypad(key), input));
                    continue;
                }
                Some(
                    InformationBinding::Plugin { .. }
                    | InformationBinding::PluginValue { .. }
                    | InformationBinding::ObsVolume { .. },
                ) => continue,
                None => {}
            }
            if let Some(Action::Feature(FeatureAction::Obs(
                ObsAction::ToggleMute(input) | ObsAction::InputVolume { input, .. },
            ))) = store.binding(layer, &trigger)
            {
                targets.push((ArtworkTarget::Keypad(key), input));
            }
        }
        for zone in model.zone_numbers() {
            if store.zone_info_source(layer, zone).is_some() {
                continue;
            }
            match store.zone_information(layer, zone) {
                Some(InformationBinding::ObsMeter { input }) => {
                    targets.push((ArtworkTarget::EncoderZone(zone), input));
                }
                Some(
                    InformationBinding::Plugin { .. }
                    | InformationBinding::PluginValue { .. }
                    | InformationBinding::ObsVolume { .. },
                )
                | None => {}
            }
        }
        if model.has_info_window() {
            match store.information(layer, &Trigger::Window) {
                Some(InformationBinding::ObsMeter { input }) => {
                    targets.push((ArtworkTarget::TouchStripBackground, input));
                }
                Some(
                    InformationBinding::Plugin { .. }
                    | InformationBinding::PluginValue { .. }
                    | InformationBinding::ObsVolume { .. },
                )
                | None => {}
            }
        }
        targets
    }
}

impl FeatureRuntime {
    pub(super) fn stop_meter_worker(&self) {
        if let Some(timer) = self.meter_timer.borrow_mut().take() {
            timer.remove();
        }
        self.artwork.info.borrow_mut().obs_meters.clear();
    }

    pub(super) fn start_meter_worker(&self, root: PathBuf) {
        self.stop_meter_worker();
        *self.meter_timer.borrow_mut() = self.watch_obs(root, METER);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixer_readings_distinguish_signal_silence_mute_and_unavailable() {
        for (meter, headline, level) in [
            (
                Some(InputMeter {
                    peak: 0.5,
                    muted: false,
                }),
                "-6 dB",
                Some(90),
            ),
            (
                Some(InputMeter {
                    peak: 0.0,
                    muted: false,
                }),
                "Silent",
                Some(0),
            ),
            (
                Some(InputMeter {
                    peak: 0.9,
                    muted: true,
                }),
                "Muted",
                Some(0),
            ),
            (None, "--", None),
        ] {
            let value = reading("Mic", meter.as_ref());
            assert_eq!(value.headline, headline);
            assert_eq!(value.level, level);
            assert_eq!(value.detail, "Mic");
        }
    }
}
