//! Choosing an OBS audio source for the two OBS information types, and what each shows:
//! "OBS audio signal meter" (the live peak) and "OBS source volume" (the fader). A fake OBS
//! lists the inputs and sends the events a real one does; nothing here touches a real OBS.
use super::model_session_tests::wait_until;
use super::obs_fake::FakeObs;
use super::*;
use sdeck_plus::{
    info::{Glyph, InfoValue, InformationBinding},
    layers::DisplayBinding,
    obs::ObsConfig,
    organization::Organization,
};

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
        let wake =
            glib::timeout_add_local(Duration::from_millis(20), || glib::ControlFlow::Continue);
        while !self.latest(target).is_some_and(|value| wanted(&value)) {
            assert!(
                started.elapsed() < Duration::from_secs(20),
                "timed out waiting for {target:?} to show {what}; last: {:?}",
                self.latest(target)
            );
            glib::MainContext::default().iteration(true);
        }
        wake.remove();
        self.latest(target).unwrap()
    }

    pub(super) fn await_headline(&self, target: ArtworkTarget, headline: &str) -> InfoValue {
        self.await_picture(target, headline, |value| value.headline == headline)
    }

    /// The side panel's tabs: Actions (open at first), Dials, Binding.
    fn tabs(&self) -> gtk::Stack {
        fn find(widget: &gtk::Widget, found: &mut Option<gtk::Stack>) {
            if let Some(stack) = widget.downcast_ref::<gtk::Stack>() {
                if stack.child_by_name("binding").is_some() {
                    *found = Some(stack.clone());
                }
            }
            let mut child = widget.first_child();
            while let Some(next) = child {
                find(&next, found);
                child = next.next_sibling();
            }
        }
        let mut found = None;
        find(self.widgets.root.upcast_ref(), &mut found);
        found.expect("the side panel's tabs")
    }

    /// Opens the Binding tab, where the information form lives.
    pub(super) fn open_binding_tab(&self) {
        self.tabs().set_visible_child_name("binding");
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
                // The form is on the Binding tab: with the Actions tab open nobody looks at it,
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
                // With an OBS type chosen but another tab open, nobody looks at the dropdown.
                window.tabs().set_visible_child_name("actions");
                ui.info_kind.set_selected(3);
                assert_eq!(obs.connections(), 0);
                window.open_binding_tab();
                window.await_labels(&[CHOOSE, "Desktop Audio", "Mic/Aux", "Music"]);
                let first = obs.connections();
                assert!(first >= 2, "the events connection and the listing");
                // Leaving the tab and coming back asks again, and shows what OBS has by then.
                window.tabs().set_visible_child_name("actions");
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
