//! Choosing an OBS audio source for the two OBS information types, and what each shows:
//! "OBS audio signal meter" (the live peak) and "OBS source volume" (the fader), and how the
//! watcher of each follows OBS. A fake OBS lists the inputs and sends the events a real one
//! does; nothing here touches a real OBS.
use super::model_session_tests::wait_until;
use super::obs_fake::FakeObs;
use super::*;
use sdeck_plus::{
    info::{Glyph, InfoValue, InformationBinding},
    layers::DisplayBinding,
    obs::ObsConfig,
    organization::Organization,
};
use std::collections::BTreeSet;

pub(super) const CHOOSE: &str = "Choose an audio source";
const OFFLINE: &str = "Connect OBS to list its audio sources";

/// A window over a scratch root whose OBS settings point at `endpoint`, configured like a
/// started session (so its OBS workers run). `seen` collects what is drawn on the device.
pub(super) struct Window {
    pub(super) widgets: MonitorWidgets,
    pub(super) layers: Rc<RefCell<LayerStore>>,
    pub(super) requests: mpsc::Receiver<LayerCommand>,
    hardware: mpsc::Receiver<ArtworkCommand>,
    seen: RefCell<Vec<(ArtworkTarget, InfoValue)>>,
}

impl Window {
    pub(super) fn ui(&self) -> &BindingUi {
        &self.widgets.binding_ui
    }

    fn drain(&self) {
        for command in self.hardware.try_iter() {
            let list = match command {
                ArtworkCommand::Replace(list) => list,
                other => vec![other],
            };
            for command in list {
                match command {
                    ArtworkCommand::ComposeInfo { target, value, .. } => {
                        self.seen.borrow_mut().push((target, value))
                    }
                    ArtworkCommand::ComposeTouchscreenZone {
                        zone,
                        value: Some(value),
                        ..
                    } => self
                        .seen
                        .borrow_mut()
                        .push((ArtworkTarget::EncoderZone(zone), value)),
                    _ => {}
                }
            }
        }
    }

    /// The newest picture drawn for `target`.
    fn latest(&self, target: ArtworkTarget) -> Option<InfoValue> {
        self.drain();
        self.seen
            .borrow()
            .iter()
            .rev()
            .find(|(shown, _)| *shown == target)
            .map(|(_, value)| value.clone())
    }

    /// Runs the main loop until the newest picture of `target` satisfies `wanted`, failing
    /// after a bounded wait.
    pub(super) fn await_picture(
        &self,
        target: ArtworkTarget,
        what: &str,
        wanted: impl Fn(&InfoValue) -> bool,
    ) -> InfoValue {
        let started = std::time::Instant::now();
        let _wake = super::harness::Wake::new();
        while !self.latest(target).is_some_and(|value| wanted(&value)) {
            assert!(
                started.elapsed() < Duration::from_secs(20),
                "timed out waiting for {target:?} to show {what}; last: {:?}",
                self.latest(target)
            );
            glib::MainContext::default().iteration(true);
        }
        self.latest(target).unwrap()
    }

    pub(super) fn await_headline(&self, target: ArtworkTarget, headline: &str) -> InfoValue {
        self.await_picture(target, headline, |value| value.headline == headline)
    }

    /// Forgets what has been drawn, so `latest` answers for what is drawn from now on.
    fn forget(&self) {
        self.drain();
        self.seen.borrow_mut().clear();
    }

    /// Opens the step titled `title` of the selected control.
    pub(super) fn open_step(&self, title: &str) {
        assert!(
            super::studio_sidebar_tests::open_step_in(self.widgets.root.upcast_ref(), title),
            "the control shows no step {title}"
        );
    }

    /// Opens step 2 "How it looks", where the information form lives.
    pub(super) fn open_binding_tab(&self) {
        self.open_step("How it looks");
    }

    /// Edits the selected key like the user: pick the information type and the source.
    fn select_key(&self, key: u8) {
        self.ui()
            .select_control(ControlKind::Button, Some(key), true)
            .unwrap();
        self.ui().load_selected_binding(&self.layers);
    }

    /// Runs the main loop until the picker lists exactly `labels`.
    fn await_labels(&self, labels: &[&str]) {
        let picker = self.ui().info_obs.clone();
        let wanted: Vec<String> = labels.iter().map(|label| (*label).to_owned()).collect();
        let shown = wanted.clone();
        wait_until(&format!("the sources {shown:?}"), move || {
            picker.labels() == wanted
        });
    }

    /// Runs the main loop until the picker has heard from the OBS worker `reports` times.
    fn await_reports(&self, reports: usize) {
        let picker = self.ui().info_obs.clone();
        wait_until("an answer from the OBS worker", move || {
            picker.reports() >= reports
        });
    }
}

pub(super) fn with_obs_window(
    tag: &str,
    endpoint: &str,
    setup: impl FnOnce(&mut LayerStore),
    check: impl FnOnce(&Window),
) {
    if !init_gtk_for_test() {
        return;
    }
    let (root, mut store, images, _) = artwork_fixture(tag);
    setup(&mut store);
    ObsConfig {
        endpoint: endpoint.into(),
        password: String::new(),
    }
    .save_at(store.root())
    .unwrap();
    let layers = Rc::new(RefCell::new(store));
    let (output, hardware) = mpsc::channel();
    let artwork = ArtworkUi {
        store: Rc::new(RefCell::new(Some(images))),
        layers: layers.clone(),
        pictures: Rc::default(),
        output,
        last_layer: Rc::default(),
        chooser_owners: Rc::default(),
        selected_target: Rc::new(Cell::new(ArtworkTarget::Keypad(1))),
        text_editor: Rc::default(),
        info: Rc::default(),
    };
    let (commands, requests) = mpsc::channel();
    // A step closes at once, so no test passes because a closing form is still on screen.
    gtk::Settings::default()
        .unwrap()
        .set_gtk_enable_animations(false);
    let window = ApplicationWindow::builder()
        .default_width(1100)
        .default_height(900)
        .build();
    install_style(&window);
    let widgets = build_widgets(window.clone(), layers.clone(), artwork, commands);
    window.set_child(Some(&widgets.toast.wrap(&widgets.root)));
    window.present();
    wait_for_frame(&window);
    let (device, _device_requests) = mpsc::channel();
    let (events, _events) = mpsc::channel();
    let config = ObsConfig::load_at(layers.borrow().root());
    widgets.feature_runtime.configure(
        Ok(Organization::in_memory(&layers.borrow())),
        config,
        device,
        events,
    );
    // What the window drew while it was built is not what a started session shows.
    while hardware.try_recv().is_ok() {}
    let session = Window {
        widgets,
        layers,
        requests,
        hardware,
        seen: RefCell::default(),
    };
    check(&session);
    session.widgets.feature_runtime.stop_info_worker();
    window.close();
    drop(session);
    std::fs::remove_dir_all(root).unwrap();
}

fn meter(input: &str) -> InformationBinding {
    InformationBinding::ObsMeter {
        input: input.into(),
    }
}

fn volume(input: &str) -> InformationBinding {
    InformationBinding::ObsVolume {
        input: input.into(),
    }
}

pub(super) const THREE: &[(&str, bool)] = &[
    ("Desktop Audio", true),
    ("Mic/Aux", true),
    ("Camera", false),
    ("Music", true),
];

// ---- the dropdown -----------------------------------------------------------------------------

#[test]
fn both_obs_information_types_choose_the_source_from_the_audio_inputs_obs_lists() {
    run_gtk_test(|| {
        let obs = FakeObs::start(THREE);
        with_obs_window(
            "obs-source-choose",
            &obs.endpoint(),
            |_| {},
            |window| {
                let ui = window.ui();
                // The information types, in order, with the volume added after the meter.
                let kinds = ui.info_kind.model().unwrap();
                let kinds: Vec<_> = (0..kinds.n_items())
                    .map(|index| {
                        kinds
                            .item(index)
                            .and_downcast::<gtk::StringObject>()
                            .unwrap()
                            .string()
                            .to_string()
                    })
                    .collect();
                assert_eq!(
                    kinds,
                    [
                        "Built-in information",
                        "Plugin display value",
                        "OBS audio signal meter",
                        "OBS source volume"
                    ]
                );
                window.select_key(1);
                ui.info_toggle.set_active(true);
                assert!(
                    !ui.info_obs.row().is_visible(),
                    "built-in information is selected"
                );
                ui.info_kind.set_selected(2);
                assert!(ui.info_obs.row().is_visible());
                // The form is in step 2: while that step is closed nobody looks at it,
                // and OBS is not asked.
                assert!(!ui.info_obs.row().is_mapped());
                assert_eq!(obs.connections(), 0);
                window.open_binding_tab();
                assert!(
                    ui.info_obs.row().is_mapped(),
                    "the editor is being looked at"
                );
                // Only what OBS reports as having audio: not the camera, not typed free text.
                window.await_labels(&[CHOOSE, "Desktop Audio", "Mic/Aux", "Music"]);
                assert!(ui.info_obs.is_enabled());
                assert!(!ui.info_obs.helper().is_visible());
                assert_eq!(ui.info_obs.chosen(), "");
                assert_eq!(
                    ui.info_from_widgets().unwrap_err(),
                    "Choose an OBS audio source.",
                    "nothing is chosen yet"
                );

                // Choosing one makes it the meter's source, and saves that name at once.
                ui.info_obs.dropdown().set_selected(2);
                assert_eq!(ui.info_obs.chosen(), "Mic/Aux");
                assert_eq!(
                    window
                        .layers
                        .borrow()
                        .information("Base", &Trigger::KeyPress(1)),
                    Some(meter("Mic/Aux"))
                );
                assert_eq!(
                    window
                        .layers
                        .borrow()
                        .binding("Base", &Trigger::KeyPress(1)),
                    None,
                    "an information-only binding has no action"
                );
                assert!(!ui.is_dirty());
                let saved = window
                    .requests
                    .try_iter()
                    .any(|command| matches!(command, LayerCommand::SaveBinding(..)));
                assert!(saved, "the binding was handed to the saving worker");

                // The volume type chooses from the same dropdown and keeps its own stored kind.
                ui.info_kind.set_selected(3);
                assert!(ui.info_obs.row().is_visible());
                assert_eq!(
                    ui.info_obs.chosen(),
                    "Mic/Aux",
                    "the same source stays chosen"
                );
                assert_eq!(
                    ui.info_from_widgets().unwrap(),
                    Some(DisplayBinding::ObsVolume {
                        input: "Mic/Aux".into()
                    })
                );
                commit_edits(window.ui());
                assert_eq!(
                    window
                        .layers
                        .borrow()
                        .information("Base", &Trigger::KeyPress(1)),
                    Some(volume("Mic/Aux"))
                );
                // Loading it back shows the volume type with the same source.
                window.select_key(1);
                assert_eq!(ui.info_kind.selected(), 3);
                assert_eq!(ui.info_obs.chosen(), "Mic/Aux");
                // The other types do not show the source dropdown.
                ui.info_kind.set_selected(1);
                assert!(!ui.info_obs.row().is_visible());
                ui.info_kind.set_selected(0);
                assert!(!ui.info_obs.row().is_visible());
                // Choosing and saving only ever read from OBS.
                let requests = obs.requests();
                assert!(
                    requests.iter().all(|request| request.starts_with("Get")),
                    "{requests:?}"
                );
                assert!(requests.iter().any(|request| request == "GetInputList"));
            },
        );
    });
}

#[test]
fn a_saved_source_obs_does_not_list_stays_chosen_and_is_marked_while_obs_lists_others() {
    run_gtk_test(|| {
        let obs = FakeObs::start(THREE);
        with_obs_window(
            "obs-source-missing",
            &obs.endpoint(),
            |layers| {
                layers
                    .set_information("Base", &Trigger::KeyPress(1), Some(meter("Old Mic")))
                    .unwrap();
                layers
                    .set_information("Base", &Trigger::KeyPress(2), Some(volume("Music")))
                    .unwrap();
            },
            |window| {
                let ui = window.ui();
                window.open_binding_tab();
                window.select_key(1);
                assert_eq!(ui.info_kind.selected(), 2);
                window.await_labels(&[
                    CHOOSE,
                    "Desktop Audio",
                    "Mic/Aux",
                    "Music",
                    "Old Mic (not in OBS now)",
                ]);
                // The name is still the chosen one, and reads back unchanged.
                assert_eq!(ui.info_obs.selected_label(), "Old Mic (not in OBS now)");
                assert_eq!(ui.info_obs.chosen(), "Old Mic");
                assert_eq!(
                    ui.info_from_widgets().unwrap(),
                    Some(DisplayBinding::ObsMeter {
                        input: "Old Mic".into()
                    })
                );
                assert!(
                    ui.info_obs.is_enabled(),
                    "OBS is connected: others can be chosen"
                );
                // Choosing another source and going back finds it still offered.
                ui.info_obs.dropdown().set_selected(1);
                assert_eq!(ui.info_obs.chosen(), "Desktop Audio");
                assert_eq!(
                    ui.info_obs.labels().last().map(String::as_str),
                    Some("Old Mic (not in OBS now)")
                );
                // A source OBS does list carries no marker, for the volume type too.
                window.select_key(2);
                assert_eq!(ui.info_kind.selected(), 3);
                assert_eq!(ui.info_obs.selected_label(), "Music");
                assert_eq!(
                    ui.info_from_widgets().unwrap(),
                    Some(DisplayBinding::ObsVolume {
                        input: "Music".into()
                    })
                );
            },
        );
    });
}

#[test]
fn offline_the_dropdown_is_disabled_with_a_helper_and_a_saved_source_is_kept() {
    run_gtk_test(|| {
        with_obs_window(
            "obs-source-offline",
            &FakeObs::refused_endpoint(),
            |layers| {
                layers
                    .set_information("Base", &Trigger::KeyPress(1), Some(meter("Mic/Aux")))
                    .unwrap();
                layers
                    .set_information("Base", &Trigger::KeyPress(2), Some(volume("Music")))
                    .unwrap();
            },
            |window| {
                let ui = window.ui();
                window.open_binding_tab();
                // Nothing saved: only the placeholder, disabled, with the helper line.
                window.select_key(3);
                // An empty key opens at step 1: go back to step 2, where the form is.
                window.open_binding_tab();
                ui.info_toggle.set_active(true);
                ui.info_kind.set_selected(2);
                window.await_reports(1);
                assert_eq!(ui.info_obs.labels(), [CHOOSE]);
                assert!(!ui.info_obs.is_enabled());
                assert!(!ui.info_obs.dropdown().is_sensitive());
                assert!(ui.info_obs.helper().is_visible());
                assert_eq!(ui.info_obs.helper().text(), OFFLINE);

                // A saved source stays selected, marked, and is never dropped.
                window.select_key(1);
                assert_eq!(ui.info_kind.selected(), 2);
                assert_eq!(ui.info_obs.labels(), [CHOOSE, "Mic/Aux (not in OBS now)"]);
                assert_eq!(ui.info_obs.selected_label(), "Mic/Aux (not in OBS now)");
                assert!(!ui.info_obs.is_enabled());
                assert_eq!(ui.info_obs.helper().text(), OFFLINE);
                assert_eq!(
                    ui.info_from_widgets().unwrap(),
                    Some(DisplayBinding::ObsMeter {
                        input: "Mic/Aux".into()
                    })
                );
                // Another kind and back: both are saved, with the name OBS does not list.
                ui.info_kind.set_selected(3);
                assert_eq!(
                    window
                        .layers
                        .borrow()
                        .information("Base", &Trigger::KeyPress(1)),
                    Some(volume("Mic/Aux"))
                );
                ui.info_kind.set_selected(2);
                commit_edits(window.ui());
                assert_eq!(
                    window
                        .layers
                        .borrow()
                        .information("Base", &Trigger::KeyPress(1)),
                    Some(meter("Mic/Aux")),
                    "saving while OBS is offline keeps the name"
                );
                window.select_key(2);
                assert_eq!(ui.info_kind.selected(), 3);
                assert_eq!(ui.info_obs.selected_label(), "Music (not in OBS now)");
            },
        );
    });
}

#[test]
fn the_list_arriving_or_changing_leaves_an_idle_editor_clean_and_follows_obs() {
    run_gtk_test(|| {
        let obs = FakeObs::start(THREE);
        with_obs_window(
            "obs-source-clean",
            &obs.endpoint(),
            |layers| {
                layers
                    .set_information("Base", &Trigger::KeyPress(1), Some(meter("Music")))
                    .unwrap();
            },
            |window| {
                let ui = window.ui();
                window.open_binding_tab();
                window.select_key(1);
                // Loaded and idle: the saved source is shown before OBS has answered.
                assert_eq!(ui.info_obs.chosen(), "Music");
                assert!(!ui.is_dirty());
                let status = ui.status.text();
                window.await_labels(&[CHOOSE, "Desktop Audio", "Mic/Aux", "Music"]);
                assert!(!ui.is_dirty(), "the list arriving is not an unsaved edit");
                assert_eq!(ui.status.text(), status, "no unsaved-changes notice");
                assert_eq!(ui.info_obs.selected_label(), "Music");

                // OBS creates, renames and removes inputs: the list follows, still clean.
                obs.add_input("Aux 2", true);
                window.await_labels(&[CHOOSE, "Desktop Audio", "Mic/Aux", "Music", "Aux 2"]);
                assert!(!ui.is_dirty());
                obs.rename_input("Mic/Aux", "Headset");
                window.await_labels(&[CHOOSE, "Desktop Audio", "Headset", "Music", "Aux 2"]);
                obs.remove_input("Desktop Audio");
                window.await_labels(&[CHOOSE, "Headset", "Music", "Aux 2"]);
                assert!(!ui.is_dirty());
                assert_eq!(ui.info_obs.chosen(), "Music");
                // The chosen source itself going away keeps it chosen, marked.
                obs.rename_input("Music", "Tunes");
                window.await_labels(&[
                    CHOOSE,
                    "Headset",
                    "Tunes",
                    "Aux 2",
                    "Music (not in OBS now)",
                ]);
                assert_eq!(ui.info_obs.chosen(), "Music");
                assert!(!ui.is_dirty());
                let saves = || {
                    window
                        .requests
                        .try_iter()
                        .filter(|command| matches!(command, LayerCommand::SaveBinding(..)))
                        .count()
                };
                assert_eq!(saves(), 0, "the list changing saves nothing");
                // Only the user's own choice is an edit, and it is saved at once.
                ui.info_obs.dropdown().set_selected(2);
                assert_eq!(ui.info_obs.chosen(), "Tunes");
                assert_eq!(saves(), 1);
                assert_eq!(
                    window
                        .layers
                        .borrow()
                        .information("Base", &Trigger::KeyPress(1)),
                    Some(meter("Tunes"))
                );
            },
        );
    });
}

#[test]
fn the_dropdown_asks_obs_only_while_an_obs_information_type_is_on_screen() {
    run_gtk_test(|| {
        let obs = FakeObs::start(THREE);
        with_obs_window(
            "obs-source-lazy",
            &obs.endpoint(),
            |_| {},
            |window| {
                let ui = window.ui();
                window.select_key(1);
                ui.info_toggle.set_active(true);
                window.open_binding_tab();
                assert_eq!(obs.connections(), 0, "no OBS information type is shown");
                ui.info_kind.set_selected(0);
                assert_eq!(obs.connections(), 0, "built-in information never asks OBS");
                // With an OBS type chosen but another step open, nobody looks at the dropdown.
                window.open_step("What it does");
                ui.info_kind.set_selected(3);
                assert_eq!(obs.connections(), 0);
                window.open_binding_tab();
                window.await_labels(&[CHOOSE, "Desktop Audio", "Mic/Aux", "Music"]);
                let first = obs.connections();
                assert!(first >= 2, "the events connection and the listing");
                // Leaving the step and coming back asks again, and shows what OBS has by then.
                window.open_step("What it does");
                obs.add_input("Aux 2", true);
                window.open_binding_tab();
                window.await_labels(&[CHOOSE, "Desktop Audio", "Mic/Aux", "Music", "Aux 2"]);
                assert!(obs.connections() > first);
            },
        );
    });
}

#[test]
fn saved_or_tested_obs_settings_ask_for_the_sources_again_and_other_messages_do_not() {
    run_gtk_test(|| {
        let obs = FakeObs::start(THREE);
        with_obs_window(
            "obs-source-nudge",
            &FakeObs::refused_endpoint(),
            |_| {},
            |window| {
                let ui = window.ui();
                window.open_binding_tab();
                window.select_key(1);
                ui.info_toggle.set_active(true);
                ui.info_kind.set_selected(2);
                window.await_reports(1);
                assert_eq!(ui.info_obs.labels(), [CHOOSE]);
                let runtime = &window.widgets.feature_runtime;
                let started = ui.info_obs.starts();
                // Unrelated messages, and a failed save, leave the worker alone.
                for (message, failed) in [
                    ("Action dispatched.", false),
                    ("OBS connection failed: refused", true),
                    ("OBS settings save failed: no", true),
                ] {
                    runtime.report(message, failed);
                    assert_eq!(ui.info_obs.starts(), started, "{message}");
                }
                // The settings now point at a running OBS: saving them asks it at once, as
                // does a successful connection test.
                ObsConfig {
                    endpoint: obs.endpoint(),
                    password: String::new(),
                }
                .save_at(window.layers.borrow().root())
                .unwrap();
                runtime.report("OBS settings saved.", false);
                assert_eq!(ui.info_obs.starts(), started + 1);
                window.await_labels(&[CHOOSE, "Desktop Audio", "Mic/Aux", "Music"]);
                runtime.report(
                    "OBS connected · Scene: Main · Recording: false · Streaming: false",
                    false,
                );
                assert_eq!(ui.info_obs.starts(), started + 2);
            },
        );
    });
}

// ---- what each type draws -------------------------------------------------------------------

fn pictures_setup(layers: &mut LayerStore) {
    for (trigger, binding) in [
        (Trigger::KeyPress(1), meter("Music")),
        (Trigger::KeyPress(2), volume("Music")),
        (Trigger::KeyPress(3), volume("Desktop Audio")),
        (Trigger::KeyPress(4), volume("Gone")),
        (Trigger::EncoderPress(1), volume("Music")),
        (Trigger::EncoderPress(2), meter("Music")),
    ] {
        layers
            .set_information("Base", &trigger, Some(binding))
            .unwrap();
    }
}

#[test]
fn the_meter_and_the_volume_of_one_source_each_draw_their_own_value_and_follow_obs() {
    run_gtk_test(|| {
        let obs = FakeObs::start(THREE);
        obs.set_volume("Music", 0.5);
        obs.set_peak("Music", 0.1);
        with_obs_window(
            "obs-source-pictures",
            &obs.endpoint(),
            pictures_setup,
            |window| {
                let key = |number| ArtworkTarget::Keypad(number);
                // The meter shows the signal (its peak in dB), exactly as before.
                let meter_picture = window.await_headline(key(1), "-20 dB");
                assert_eq!(meter_picture.glyph, Glyph::Microphone);
                assert_eq!(meter_picture.detail, "Music");
                // The volume shows the fader as the system volume does: the speaker, a
                // percentage and a bar of that level, the source's name below.
                let volume_picture = window.await_headline(key(2), "50%");
                assert_eq!(volume_picture.glyph, Glyph::Speaker);
                assert_eq!(volume_picture.level, Some(50));
                assert_eq!(volume_picture.detail, "Music");
                assert!(!volume_picture.inactive);
                // A second source's volume is independent, and so is a touch section's.
                let other = window.await_headline(key(3), "100%");
                assert_eq!(
                    (other.level, other.detail.as_str()),
                    (Some(100), "Desktop Audio")
                );
                let zone = ArtworkTarget::EncoderZone(1);
                let section = window.await_headline(zone, "50%");
                assert_eq!((section.glyph, section.level), (Glyph::Speaker, Some(50)));
                let zone_meter = window.await_headline(ArtworkTarget::EncoderZone(2), "-20 dB");
                assert_eq!(zone_meter.glyph, Glyph::Microphone);
                // A source OBS does not have is unavailable, never a zero level.
                let gone = window.await_headline(key(4), "--");
                assert!(gone.inactive);
                assert_eq!(
                    (gone.glyph, gone.level, gone.detail.as_str()),
                    (Glyph::Speaker, None, "Gone")
                );

                // A full redraw (a page change, a reconnect) draws the readings again at once,
                // from what OBS last said, for the volume and the meter alike.
                window.drain();
                window.seen.borrow_mut().clear();
                window.widgets.feature_runtime.artwork_ui().refresh(true);
                for (target, headline) in [
                    (key(1), "-20 dB"),
                    (key(2), "50%"),
                    (key(3), "100%"),
                    (zone, "50%"),
                ] {
                    assert_eq!(
                        window.latest(target).map(|value| value.headline),
                        Some(headline.to_owned()),
                        "{target:?}"
                    );
                }

                // Moving the fader in OBS changes the volume pictures, not the meter's.
                obs.set_volume("Music", 0.25);
                let moved = window.await_headline(key(2), "25%");
                assert_eq!(moved.level, Some(25));
                window.await_headline(zone, "25%");
                assert_eq!(window.latest(key(1)).unwrap().headline, "-20 dB");
                assert_eq!(window.latest(key(3)).unwrap().headline, "100%");
                // A boosted fader shows its honest percentage with a full bar.
                obs.set_volume("Desktop Audio", 1.5);
                let boosted = window.await_headline(key(3), "150%");
                assert_eq!(boosted.level, Some(100));

                // Muting in OBS: the grey speaker with the cross keeps the level; the meter
                // shows its own muted reading.
                obs.set_muted("Music", true);
                let muted = window.await_picture(key(2), "a muted speaker", |value| {
                    value.glyph == Glyph::SpeakerMuted
                });
                assert_eq!((muted.headline.as_str(), muted.level), ("25%", Some(25)));
                assert!(muted.inactive);
                let meter_muted = window.await_headline(key(1), "Muted");
                assert_eq!(meter_muted.glyph, Glyph::MicrophoneMuted);
                obs.set_muted("Music", false);
                let unmuted = window.await_picture(key(2), "an unmuted speaker", |value| {
                    value.glyph == Glyph::Speaker
                });
                assert_eq!(
                    (unmuted.headline.as_str(), unmuted.inactive),
                    ("25%", false)
                );

                // Removing the source in OBS: unavailable until it is back.
                obs.remove_input("Music");
                let removed = window.await_headline(key(2), "--");
                assert!(removed.inactive);
                window.await_headline(zone, "--");
                obs.add_input("Music", true);
                obs.set_volume("Music", 0.75);
                window.await_headline(key(2), "75%");
                // Nothing the app did changed OBS.
                assert!(
                    obs.requests()
                        .iter()
                        .all(|request| request.starts_with("Get")),
                    "{:?}",
                    obs.requests()
                );
            },
        );
    });
}

#[test]
fn offline_both_types_are_unavailable_and_a_pressed_key_runs_nothing() {
    run_gtk_test(|| {
        with_obs_window(
            "obs-source-pictures-offline",
            &FakeObs::refused_endpoint(),
            pictures_setup,
            |window| {
                let volume_picture = window.await_headline(ArtworkTarget::Keypad(2), "--");
                assert!(volume_picture.inactive);
                assert_eq!(volume_picture.glyph, Glyph::Speaker);
                assert_eq!(volume_picture.detail, "Music");
                let meter_picture = window.await_headline(ArtworkTarget::Keypad(1), "--");
                assert!(meter_picture.inactive);
                assert_eq!(meter_picture.glyph, Glyph::Microphone);
                window.await_headline(ArtworkTarget::EncoderZone(1), "--");
                window
                    .widgets
                    .feature_runtime
                    .execute_input(&sdeck_plus::protocol::Event::Key {
                        index: 1,
                        pressed: true,
                    });
                assert!(
                    window.requests.try_iter().all(|command| !matches!(
                        command,
                        LayerCommand::Execute { .. } | LayerCommand::ExecuteStep { .. }
                    )),
                    "an information-only volume key runs no action"
                );
            },
        );
    });
}

// ---- how the two watchers follow OBS -------------------------------------------------------------

/// Binds each `(page, key, information)`.
fn bind_information(layers: &mut LayerStore, bindings: &[(&str, u8, InformationBinding)]) {
    for (page, key, binding) in bindings {
        layers
            .set_information(page, &Trigger::KeyPress(*key), Some(binding.clone()))
            .unwrap();
    }
}

#[test]
fn an_unchanged_obs_reading_is_not_drawn_again_and_keeps_its_connection() {
    run_gtk_test(|| {
        let obs = FakeObs::start(THREE);
        obs.set_peak("Music", 0.1);
        obs.set_peak("Desktop Audio", 0.1);
        with_obs_window(
            "obs-watch-unchanged",
            &obs.endpoint(),
            |layers| {
                bind_information(
                    layers,
                    &[
                        ("Base", 1, meter("Music")),
                        ("Base", 2, meter("Desktop Audio")),
                        ("Base", 3, volume("Music")),
                        ("Base", 4, volume("Desktop Audio")),
                    ],
                );
            },
            |window| {
                let key = ArtworkTarget::Keypad;
                window.await_headline(key(1), "-20 dB");
                window.await_headline(key(2), "-20 dB");
                window.await_headline(key(3), "100%");
                window.await_headline(key(4), "100%");
                let connections = obs.connections();
                for (peak, decibels, level, percent) in
                    [(0.01, "-40 dB", 0.5, "50%"), (0.1, "-20 dB", 1.0, "100%")]
                {
                    // One signal changes: the other meter's reading is the same.
                    window.forget();
                    obs.set_peak("Music", peak);
                    window.await_headline(key(1), decibels);
                    for number in [2, 3, 4] {
                        assert_eq!(window.latest(key(number)), None, "key {number}");
                    }
                    // One fader moves: the other volume's reading is the same.
                    window.forget();
                    obs.set_volume("Desktop Audio", level);
                    window.await_headline(key(4), percent);
                    for number in [1, 2, 3] {
                        assert_eq!(window.latest(key(number)), None, "key {number}");
                    }
                }
                assert_eq!(
                    obs.connections(),
                    connections,
                    "the same sources stay on the connections they have"
                );
            },
        );
    });
}

#[test]
fn another_page_is_read_at_once_and_the_readings_left_behind_are_dropped() {
    run_gtk_test(|| {
        let obs = FakeObs::start(THREE);
        obs.set_peak("Music", 0.1);
        obs.set_peak("Mic/Aux", 0.01);
        obs.set_volume("Mic/Aux", 0.5);
        with_obs_window(
            "obs-watch-page",
            &obs.endpoint(),
            |layers| {
                bind_information(
                    layers,
                    &[
                        ("Base", 1, meter("Music")),
                        ("Base", 2, volume("Music")),
                        ("Studio", 1, meter("Mic/Aux")),
                        ("Studio", 2, volume("Mic/Aux")),
                    ],
                );
            },
            |window| {
                let key = ArtworkTarget::Keypad;
                let show = |page: &str| {
                    assert!(window.layers.borrow_mut().select(page));
                    window.forget();
                    window.widgets.feature_runtime.artwork_ui().refresh(true);
                };
                window.await_headline(key(1), "-20 dB");
                window.await_headline(key(2), "100%");
                // The watchers, connected, go over to the other page's source.
                show("Studio");
                window.await_headline(key(1), "-40 dB");
                window.await_headline(key(2), "50%");
                // The first page's source changes unwatched. Coming back shows nothing old:
                // the keys wait until OBS is read again.
                obs.set_peak("Music", 0.5);
                obs.set_volume("Music", 0.25);
                show("Base");
                for number in [1, 2] {
                    assert_eq!(
                        window.latest(key(number)).map(|value| value.headline),
                        Some("...".to_owned()),
                        "key {number}"
                    );
                }
                window.await_headline(key(1), "-6 dB");
                window.await_headline(key(2), "25%");
            },
        );
    });
}

#[test]
fn the_obs_watchers_find_obs_again_after_starting_without_it_or_losing_it() {
    run_gtk_test(|| {
        with_obs_window(
            "obs-watch-retry",
            &FakeObs::refused_endpoint(),
            |layers| {
                bind_information(
                    layers,
                    &[("Base", 1, meter("Music")), ("Base", 2, volume("Music"))],
                );
            },
            |window| {
                let key = ArtworkTarget::Keypad;
                let unavailable = || {
                    window.await_headline(key(1), "--");
                    window.await_headline(key(2), "--");
                };
                // An OBS somewhere else: saving the settings is all it takes, as every
                // attempt reads them again. Nothing else tells the watchers.
                let start = |peak, level| {
                    let obs = FakeObs::start(THREE);
                    obs.set_peak("Music", peak);
                    obs.set_volume("Music", level);
                    ObsConfig {
                        endpoint: obs.endpoint(),
                        password: String::new(),
                    }
                    .save_at(window.layers.borrow().root())
                    .unwrap();
                    obs
                };
                unavailable();
                let obs = start(0.1, 1.0);
                window.await_headline(key(1), "-20 dB");
                window.await_headline(key(2), "100%");
                // OBS closes: unavailable again, until the next one.
                drop(obs);
                unavailable();
                let _obs = start(0.5, 0.5);
                window.await_headline(key(1), "-6 dB");
                window.await_headline(key(2), "50%");
            },
        );
    });
}

#[test]
fn a_running_countdown_keeps_its_key_over_an_obs_reading() {
    run_gtk_test(|| {
        let obs = FakeObs::start(THREE);
        obs.set_peak("Music", 0.1);
        with_obs_window(
            "obs-watch-countdown",
            &obs.endpoint(),
            |layers| {
                bind_information(
                    layers,
                    &[
                        ("Base", 1, meter("Music")),
                        ("Base", 2, volume("Music")),
                        ("Base", 3, meter("Music")),
                        ("Base", 4, volume("Music")),
                    ],
                );
            },
            |window| {
                let key = ArtworkTarget::Keypad;
                window.await_headline(key(1), "-20 dB");
                window.await_headline(key(2), "100%");
                window.await_headline(key(3), "-20 dB");
                window.await_headline(key(4), "100%");
                let artwork = window.widgets.feature_runtime.artwork_ui();
                // The countdown on a meter's key, then on a volume's key. Another key of
                // the same source shows that the new reading arrived.
                artwork.start_key_countdown("Base".into(), 1, 60);
                window.forget();
                obs.set_peak("Music", 0.01);
                window.await_headline(key(3), "-40 dB");
                assert_eq!(window.latest(key(1)), None, "the countdown stays");
                artwork.start_key_countdown("Base".into(), 2, 60);
                window.forget();
                obs.set_volume("Music", 0.5);
                window.await_headline(key(4), "50%");
                assert_eq!(window.latest(key(2)), None, "the countdown stays");
            },
        );
    });
}

/// The ids of this process's threads named `name`.
fn threads_named(name: &str) -> BTreeSet<std::ffi::OsString> {
    std::fs::read_dir("/proc/self/task")
        .unwrap()
        .filter_map(Result::ok)
        .filter(|task| {
            std::fs::read_to_string(task.path().join("comm")).is_ok_and(|comm| comm.trim() == name)
        })
        .map(|task| task.file_name())
        .collect()
}

/// Stops the information reader of a window over `endpoint` and expects both of its OBS
/// watchers to end, and their readings with them. `shown` is what a meter's and a volume's
/// key read before the stop; `None` binds no source, so the watchers are waiting for one.
fn stopping_ends_both_watchers(tag: &str, endpoint: &str, shown: Option<(&str, &str)>) {
    const WATCHERS: [&str; 2] = ["obs-meter", "obs-volume"];
    // A watcher of an earlier test may still be ending; only new threads are this window's.
    let earlier = WATCHERS.map(threads_named);
    with_obs_window(
        tag,
        endpoint,
        |layers| {
            if shown.is_some() {
                bind_information(
                    layers,
                    &[("Base", 1, meter("Music")), ("Base", 2, volume("Music"))],
                );
            }
        },
        |window| {
            let key = ArtworkTarget::Keypad;
            if let Some((signal, fader)) = shown {
                window.await_headline(key(1), signal);
                window.await_headline(key(2), fader);
            }
            let mine = || [0, 1].map(|index| &threads_named(WATCHERS[index]) - &earlier[index]);
            let limit = Duration::from_secs(20);
            super::harness::wait_within("one thread for each watcher", limit, || {
                mine().iter().all(|threads| threads.len() == 1)
            });
            window.widgets.feature_runtime.stop_info_worker();
            super::harness::wait_within("both watchers to end", limit, || {
                mine().iter().all(BTreeSet::is_empty)
            });
            if shown.is_some() {
                window.forget();
                window.widgets.feature_runtime.artwork_ui().refresh(true);
                for number in [1, 2] {
                    assert_eq!(
                        window.latest(key(number)).map(|value| value.headline),
                        Some("...".to_owned()),
                        "key {number}"
                    );
                }
            }
        },
    );
}

#[test]
fn stopping_the_information_reader_ends_both_obs_watchers() {
    run_gtk_test(|| {
        let obs = FakeObs::start(THREE);
        obs.set_peak("Music", 0.1);
        // Connected, waiting to try again, and with nothing to watch.
        let connected = Some(("-20 dB", "100%"));
        stopping_ends_both_watchers("obs-watch-stop", &obs.endpoint(), connected);
        stopping_ends_both_watchers(
            "obs-watch-stop-offline",
            &FakeObs::refused_endpoint(),
            Some(("--", "--")),
        );
        stopping_ends_both_watchers("obs-watch-stop-idle", &obs.endpoint(), None);
    });
}
