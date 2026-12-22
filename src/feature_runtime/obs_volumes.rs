//! Live fader readings on keys and touch sections bound to "OBS source volume": the level of
//! the source's mixer slider and its mute state, drawn like the system volume. Independent of
//! the signal meter (`obs_meters`), which follows the same sources' peaks.
use super::{plugin_values::Shown, FeatureRuntime};
use crate::{ArtworkTarget, ArtworkUi};
use gtk::glib;
use sdeck_plus::{
    info::{obs_volume_value, InformationBinding},
    layers::Trigger,
    obs::{Client, InputVolume, ObsConfig},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::mpsc,
    time::Duration,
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

    /// One persistent connection to OBS for every source a visible key, section or window shows
    /// the volume of (`obs-volume` worker). It follows OBS's own events, so a fader moved in
    /// OBS reaches the pictures without polling; only the newest reading is kept, so redraws
    /// never queue old levels.
    pub(super) fn start_volume_worker(&self, root: PathBuf) {
        self.stop_volume_worker();
        type Readings = (BTreeSet<String>, BTreeMap<String, InputVolume>);
        let (ask, requests) = mpsc::channel::<BTreeSet<String>>();
        let latest = std::sync::Arc::new(std::sync::Mutex::new(None::<Readings>));
        let output = latest.clone();
        let worker = std::thread::Builder::new()
            .name("obs-volume".into())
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
                    let outcome = ObsConfig::load_at(&root).and_then(|config| {
                        Client::new(config).watch_input_volumes(
                            &names,
                            |values| {
                                *output.lock().unwrap() = Some((wanted.clone(), values));
                                true
                            },
                            || match requests.try_recv() {
                                Ok(new) => {
                                    next = Some(Some(new));
                                    false
                                }
                                Err(mpsc::TryRecvError::Disconnected) => {
                                    next = Some(None);
                                    false
                                }
                                Err(mpsc::TryRecvError::Empty) => true,
                            },
                        )
                    });
                    if let Some(change) = next {
                        match change {
                            Some(new) => wanted = new,
                            None => break,
                        }
                    } else if outcome.is_err() {
                        // OBS is not there: every source reads as unavailable until it is.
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
        *self.volume_timer.borrow_mut() = Some(glib::timeout_add_local(
            Duration::from_millis(250),
            move || {
                let page = artwork.layers.borrow().active().to_owned();
                let targets = artwork.obs_volume_targets(&page);
                let names: BTreeSet<_> = targets.iter().map(|(_, name)| name.clone()).collect();
                let snapshot = latest.lock().unwrap().take();
                if let Some((requested, values)) = snapshot {
                    let mut changed = BTreeMap::new();
                    for name in requested.intersection(&names) {
                        let value = obs_volume_value(name, values.get(name));
                        let previous = artwork
                            .info
                            .borrow_mut()
                            .obs_volumes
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
                                    &Shown::ObsVolume(name.clone()),
                                ),
                            );
                        }
                    }
                }
                artwork
                    .info
                    .borrow_mut()
                    .obs_volumes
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
