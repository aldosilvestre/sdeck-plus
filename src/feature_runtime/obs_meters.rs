//! Independent live mixer readings on keys bound to named OBS audio inputs.
use super::{plugin_values::Shown, FeatureRuntime};
use crate::{ArtworkTarget, ArtworkUi};
use gtk::glib;
use sdeck_plus::{
    features::FeatureAction,
    info::{Glyph, InfoValue, InformationBinding},
    layers::{Action, Trigger},
    obs::{Client, InputMeter, ObsAction, ObsConfig},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::mpsc,
    time::Duration,
};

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
        // A persistent connection per visible set, not per key or per frame.
        // Keep only the newest frame: hardware redraws must not queue old audio.
        let (ask, requests) = mpsc::channel::<BTreeSet<String>>();
        let latest = std::sync::Arc::new(std::sync::Mutex::new(None));
        let output = latest.clone();
        let worker = std::thread::Builder::new()
            .name("obs-meter".into())
            .spawn(move || {
                let mut wanted = BTreeSet::<String>::new();
                loop {
                    if wanted.is_empty() {
                        let Ok(next) = requests.recv() else { break };
                        wanted = next;
                        continue;
                    }
                    let mut next = None;
                    let names: Vec<_> = wanted.iter().map(String::as_str).collect();
                    let outcome = ObsConfig::load_at(&root).and_then(|cfg| {
                        Client::new(cfg).watch_input_meters(&names, |values| {
                            match requests.try_recv() {
                                Ok(new) => {
                                    next = Some(Some(new));
                                    false
                                }
                                Err(mpsc::TryRecvError::Disconnected) => {
                                    next = Some(None);
                                    false
                                }
                                Err(mpsc::TryRecvError::Empty) => {
                                    *output.lock().unwrap() = Some((wanted.clone(), values));
                                    true
                                }
                            }
                        })
                    });
                    if let Some(change) = next {
                        match change {
                            Some(new) => wanted = new,
                            None => break,
                        }
                    } else if outcome.is_err() {
                        *output.lock().unwrap() = Some((wanted.clone(), BTreeMap::new()));
                        match requests.recv_timeout(Duration::from_secs(2)) {
                            Ok(new) => wanted = new,
                            Err(mpsc::RecvTimeoutError::Disconnected) => break,
                            Err(mpsc::RecvTimeoutError::Timeout) => {}
                        }
                    }
                }
            });
        if worker.is_err() {
            return;
        }
        let artwork = self.artwork.clone();
        let mut watched = BTreeSet::new();
        *self.meter_timer.borrow_mut() = Some(glib::timeout_add_local(
            Duration::from_millis(250),
            move || {
                let page = artwork.layers.borrow().active().to_owned();
                let targets = artwork.obs_meter_targets(&page);
                let names: BTreeSet<_> = targets.iter().map(|(_, name)| name.clone()).collect();
                let snapshot = latest.lock().unwrap().take();
                if let Some((requested, values)) = snapshot {
                    let mut changed = BTreeMap::new();
                    for name in requested.intersection(&names) {
                        let value = reading(name, values.get(name));
                        let previous = artwork
                            .info
                            .borrow_mut()
                            .obs_meters
                            .insert(name.clone(), value.clone());
                        if previous.as_ref() != Some(&value) {
                            changed.insert(name, value);
                        }
                    }
                    for (target, name) in &targets {
                        if let Some(value) = changed.get(name) {
                            if artwork.countdown_shows(&page, *target) {
                                continue;
                            }
                            artwork.paint_info_preview(*target, value);
                            artwork.send_merged(
                                &page,
                                artwork.shown_command(
                                    &page,
                                    *target,
                                    &Shown::ObsMeter(name.clone()),
                                ),
                            );
                        }
                    }
                }
                artwork
                    .info
                    .borrow_mut()
                    .obs_meters
                    .retain(|name, _| names.contains(name));
                if watched != names {
                    watched.clone_from(&names);
                    let _ = ask.send(names);
                }
                glib::ControlFlow::Continue
            },
        ));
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
