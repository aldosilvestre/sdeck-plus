//! Dials turned and pressed on an OBS source: a turn raises or lowers its volume by the step per
//! tick, a press toggles its mute, the source is chosen from OBS's audio sources, and saving
//! such a binding never runs it. A fake OBS stands in for the real one, answers like it and
//! records what it was asked.
use super::obs_fake::FakeObs;
use super::obs_source_tests::{with_obs_window, Window, CHOOSE, THREE};
use super::*;
use sdeck_plus::{
    desktop_actions::{DesktopAction, MediaCommand, VolumeDirection},
    features::FeatureAction,
    info::{Glyph, InformationBinding},
    obs::{ObsAction, ObsConfig},
    protocol::Event,
};
use std::{
    path::{Path, PathBuf},
    sync::{atomic::AtomicBool, Arc},
};

fn obs_action(action: ObsAction) -> Action {
    Action::Feature(FeatureAction::Obs(action))
}

fn volume(input: &str, direction: VolumeDirection, db: u8) -> Action {
    obs_action(ObsAction::InputVolume {
        input: input.into(),
        direction,
        db,
    })
}

fn mute(input: &str) -> Action {
    obs_action(ObsAction::ToggleMute(input.into()))
}

// ---- the worker: a spin of the dial reaches OBS as few, whole changes -------------------------

/// OBS settings for a worker, in a scratch root that is removed afterwards.
struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str, endpoint: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("sdeck-obs-dial-{}-{tag}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        ObsConfig {
            endpoint: endpoint.into(),
            password: String::new(),
        }
        .save_at(&root)
        .unwrap();
        Self(root)
    }
}

impl std::ops::Deref for Scratch {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn turn(input: &str, delta_db: f64) -> LayerCommand {
    LayerCommand::ObsVolumeTurn {
        input: input.into(),
        delta_db,
    }
}

fn execute(action: Action) -> LayerCommand {
    LayerCommand::Execute {
        binding_id: "dial".into(),
        action,
    }
}

/// Runs the action worker over commands that were all queued before it started, as a spin
/// faster than OBS answers is, and returns what it reported.
fn run_queued(root: &Path, commands: Vec<LayerCommand>) -> Vec<MonitorEvent> {
    let (queue, receiver) = mpsc::channel();
    let (output, results) = mpsc::channel();
    for command in commands {
        queue.send(command).unwrap();
    }
    queue.send(LayerCommand::Shutdown).unwrap();
    feature_runtime::run_worker_at(receiver, output, Default::default(), Some(root.to_owned()));
    results.try_iter().collect()
}

fn await_until(what: &str, mut done: impl FnMut() -> bool) {
    let started = std::time::Instant::now();
    while !done() {
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "timed out waiting for {what}"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn turns_that_wait_together_reach_obs_as_one_change_with_the_summed_step() {
    let obs = FakeObs::start(THREE);
    let root = Scratch::new("sum", &obs.endpoint());
    // Five ticks of 2 dB each, and a tick back: 8 dB in all, read and written once.
    let mut commands: Vec<_> = (0..5).map(|_| turn("Mic/Aux", 2.0)).collect();
    commands.push(turn("Mic/Aux", -2.0));
    let events = run_queued(&root, commands);
    assert_eq!(obs.requests(), ["GetInputVolume", "SetInputVolume"]);
    assert_eq!(obs.volume_sets(), [("Mic/Aux".to_owned(), 8.0)]);
    assert!((obs.volume_db("Mic/Aux") - 8.0).abs() < 1e-9);
    assert_eq!(obs.connections(), 1);
    assert!(
        events.is_empty(),
        "a turn that works reports nothing: {events:?}"
    );
}

#[test]
fn a_spin_that_comes_back_to_where_it_started_asks_obs_nothing() {
    let obs = FakeObs::start(THREE);
    let root = Scratch::new("cancel", &obs.endpoint());
    let events = run_queued(&root, vec![turn("Mic/Aux", 4.0), turn("Mic/Aux", -4.0)]);
    assert!(obs.requests().is_empty(), "{:?}", obs.requests());
    assert_eq!(obs.connections(), 0);
    assert!(events.is_empty(), "{events:?}");
}

#[test]
fn the_fader_stops_at_the_ends_of_obs_range() {
    let obs = FakeObs::start(THREE);
    let root = Scratch::new("ends", &obs.endpoint());
    // Far past the top: the fader stops at +26 dB.
    run_queued(&root, vec![turn("Music", 500.0)]);
    assert_eq!(obs.volume_sets(), [("Music".to_owned(), 26.0)]);
    // Up again at the top: OBS is read, nothing is written.
    run_queued(&root, vec![turn("Music", 2.0)]);
    assert_eq!(obs.volume_sets().len(), 1);
    // Far past the bottom: -100 dB, OBS's "-inf".
    run_queued(&root, vec![turn("Music", -500.0)]);
    assert_eq!(
        obs.volume_sets().last(),
        Some(&("Music".to_owned(), -100.0))
    );
    assert_eq!(obs.volume_sets().len(), 2);
    run_queued(&root, vec![turn("Music", -2.0)]);
    assert_eq!(obs.volume_sets().len(), 2, "nothing below the bottom");
    assert_eq!(obs.volume_db("Music"), -100.0);
}

#[test]
fn each_source_of_a_spin_is_moved_by_its_own_sum() {
    let obs = FakeObs::start(THREE);
    let root = Scratch::new("sources", &obs.endpoint());
    run_queued(
        &root,
        vec![
            turn("Mic/Aux", -2.0),
            turn("Music", 4.0),
            turn("Mic/Aux", -2.0),
            turn("Music", -1.0),
        ],
    );
    let mut sets = obs.volume_sets();
    sets.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        sets,
        [("Mic/Aux".to_owned(), -4.0), ("Music".to_owned(), 3.0)]
    );
}

#[test]
fn a_turn_keeps_its_place_among_other_actions() {
    let obs = FakeObs::start(THREE);
    let root = Scratch::new("order", &obs.endpoint());
    run_queued(
        &root,
        vec![
            turn("Music", 2.0),
            execute(mute("Music")),
            turn("Music", 2.0),
            turn("Music", 2.0),
        ],
    );
    assert_eq!(
        obs.requests(),
        [
            "GetInputVolume",
            "SetInputVolume",
            "ToggleInputMute",
            "GetInputVolume",
            "SetInputVolume"
        ]
    );
    // The turns on both sides of the press are not merged across it: 2 dB, then 4 dB more.
    assert_eq!(
        obs.volume_sets(),
        [("Music".to_owned(), 2.0), ("Music".to_owned(), 6.0)]
    );
    assert!(obs.is_muted("Music"));
}

#[test]
fn a_press_toggles_the_mute_of_its_source() {
    let obs = FakeObs::start(THREE);
    let root = Scratch::new("mute", &obs.endpoint());
    run_queued(&root, vec![execute(mute("Mic/Aux"))]);
    assert!(obs.is_muted("Mic/Aux"));
    assert!(!obs.is_muted("Music"), "only the chosen source");
    run_queued(&root, vec![execute(mute("Mic/Aux"))]);
    assert!(!obs.is_muted("Mic/Aux"));
    assert_eq!(obs.requests(), ["ToggleInputMute", "ToggleInputMute"]);
}

#[test]
fn with_obs_off_a_spin_reports_one_error_and_the_next_one_works_when_it_is_back() {
    let root = Scratch::new("off", &FakeObs::refused_endpoint());
    let events = run_queued(&root, vec![turn("Music", 2.0), turn("Music", 2.0)]);
    let [MonitorEvent::LayerError(message)] = events.as_slice() else {
        panic!("one error for the whole spin: {events:?}");
    };
    assert!(message.starts_with("OBS volume dial failed"), "{message}");
    // A source OBS does not know fails with OBS's answer, not a crash.
    let obs = FakeObs::start(THREE);
    let root = Scratch::new("unknown", &obs.endpoint());
    let events = run_queued(&root, vec![turn("Gone", 2.0)]);
    assert!(
        matches!(events.as_slice(), [MonitorEvent::LayerError(message)] if message.contains("code 600")),
        "{events:?}"
    );
    assert!(obs.volume_sets().is_empty());
}

#[test]
fn one_connection_serves_a_spin_after_another() {
    let obs = FakeObs::start(THREE);
    let root = Scratch::new("reuse", &obs.endpoint());
    let (queue, receiver) = mpsc::channel();
    let (output, _results) = mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    let path = root.to_owned();
    let worker = std::thread::spawn(move || {
        feature_runtime::run_worker_at(receiver, output, stop, Some(path));
    });
    queue.send(turn("Music", 2.0)).unwrap();
    await_until("the first spin", || obs.volume_sets().len() == 1);
    queue.send(turn("Music", 2.0)).unwrap();
    await_until("the second spin", || obs.volume_sets().len() == 2);
    assert_eq!(
        obs.connections(),
        1,
        "no connection per spin, none per tick"
    );
    assert_eq!(obs.volume_sets()[1], ("Music".to_owned(), 4.0));
    queue.send(LayerCommand::Shutdown).unwrap();
    worker.join().unwrap();
}

// ---- the runtime: a dial event becomes the right command --------------------------------------

/// What the window handed to the action worker, in words.
fn handed(window: &Window) -> Vec<String> {
    window
        .requests
        .try_iter()
        .filter_map(|command| match command {
            LayerCommand::ObsVolumeTurn { input, delta_db } => {
                Some(format!("turn {input} {delta_db}"))
            }
            LayerCommand::Execute { action, .. } => Some(format!("run {action:?}")),
            LayerCommand::ExecuteStep { .. } => Some("step".to_owned()),
            _ => None,
        })
        .collect()
}

fn bind_the_first_dial(layers: &mut LayerStore) {
    for (trigger, action) in [
        (
            Trigger::EncoderClockwise(1),
            volume("Desktop Audio", VolumeDirection::Up, 2),
        ),
        (
            Trigger::EncoderCounterClockwise(1),
            volume("Desktop Audio", VolumeDirection::Down, 3),
        ),
        (Trigger::EncoderPress(1), mute("Desktop Audio")),
        (
            Trigger::EncoderClockwise(2),
            Action::Feature(FeatureAction::Desktop(DesktopAction::Media(
                MediaCommand::VolumeUp,
            ))),
        ),
    ] {
        layers.bind("Base", trigger, action).unwrap();
    }
}

#[test]
fn a_dial_turn_goes_to_the_obs_worker_with_its_ticks_and_a_press_runs_the_mute() {
    run_gtk_test(|| {
        with_obs_window(
            "obs-dial-runtime",
            &FakeObs::refused_endpoint(),
            bind_the_first_dial,
            |window| {
                let runtime = &window.widgets.feature_runtime;
                let rotate =
                    |index, ticks| runtime.execute_input(&Event::Rotation { index, ticks });
                handed(window);
                // The step (2 dB up) once per tick, however many ticks one event carries.
                rotate(0, 1);
                assert_eq!(handed(window), ["turn Desktop Audio 2"]);
                rotate(0, 3);
                assert_eq!(handed(window), ["turn Desktop Audio 6"]);
                rotate(0, 127);
                assert_eq!(handed(window), ["turn Desktop Audio 254"]);
                // The other way: the counterclockwise binding's own step (3 dB down).
                rotate(0, -2);
                assert_eq!(handed(window), ["turn Desktop Audio -6"]);
                // A press toggles the mute through the normal action path; a release is nothing.
                runtime.execute_input(&Event::EncoderButton {
                    index: 0,
                    pressed: true,
                });
                assert_eq!(handed(window), [format!("run {:?}", mute("Desktop Audio"))]);
                runtime.execute_input(&Event::EncoderButton {
                    index: 0,
                    pressed: false,
                });
                assert!(handed(window).is_empty());
                // Another dial's non-OBS action runs once, as before; an unbound dial, never.
                rotate(1, 2);
                assert_eq!(
                    handed(window),
                    [format!(
                        "run {:?}",
                        Action::Feature(FeatureAction::Desktop(DesktopAction::Media(
                            MediaCommand::VolumeUp
                        )))
                    )]
                );
                rotate(2, 1);
                assert!(handed(window).is_empty());
            },
        );
    });
}

#[test]
fn turning_and_pressing_a_dial_moves_and_mutes_the_source_its_touch_section_shows() {
    run_gtk_test(|| {
        let obs = FakeObs::start(THREE);
        with_obs_window(
            "obs-dial-loop",
            &obs.endpoint(),
            |layers| {
                bind_the_first_dial(layers);
                // The dial's touch section shows the same source's volume.
                layers
                    .set_information(
                        "Base",
                        &Trigger::EncoderPress(1),
                        Some(InformationBinding::ObsVolume {
                            input: "Desktop Audio".into(),
                        }),
                    )
                    .unwrap();
            },
            |window| {
                let zone = ArtworkTarget::EncoderZone(1);
                window.await_headline(zone, "100%");
                let runtime = &window.widgets.feature_runtime;
                handed(window);
                // Three quick ticks counterclockwise: 3 dB each, 9 dB down, as one move.
                for _ in 0..3 {
                    runtime.execute_input(&Event::Rotation {
                        index: 0,
                        ticks: -1,
                    });
                }
                let commands: Vec<_> = window.requests.try_iter().collect();
                assert_eq!(commands.len(), 3);
                let events = run_queued(window.layers.borrow().root(), commands);
                assert!(events.is_empty(), "{events:?}");
                assert_eq!(obs.volume_sets(), [("Desktop Audio".to_owned(), -9.0)]);
                let moved = window.await_headline(zone, "35%");
                assert_eq!((moved.glyph, moved.level), (Glyph::Speaker, Some(35)));
                // A press mutes it, and the section shows the muted speaker at the same level.
                runtime.execute_input(&Event::EncoderButton {
                    index: 0,
                    pressed: true,
                });
                let commands: Vec<_> = window.requests.try_iter().collect();
                run_queued(window.layers.borrow().root(), commands);
                assert!(obs.is_muted("Desktop Audio"));
                let muted = window.await_picture(zone, "a muted speaker", |value| {
                    value.glyph == Glyph::SpeakerMuted
                });
                assert_eq!(muted.headline, "35%");
                assert!(muted.inactive);
            },
        );
    });
}

// ---- the editor: choosing the source, the step, and saving without running ---------------------

const TURN_UP: (u32, &str) = (1, "OBS input volume up");
const TURN_DOWN: (u32, &str) = (2, "OBS input volume down");
const PRESS: (u32, &str) = (0, "Toggle input mute");

/// Edits dial 1 like the user: the event, More actions, category OBS, the action.
fn open_dial_action(window: &Window, (event, label): (u32, &str)) {
    let ui = window.ui();
    ui.select_control(ControlKind::Encoder, Some(1), true)
        .unwrap();
    ui.event_picker.set_selected(event);
    ui.load_selected_binding(&window.layers);
    ui.action_picker.set_selected(5);
    ui.update_action_visibility();
    ui.feature_editor.choose_label(label);
}

fn await_sources(window: &Window, labels: &[&str]) {
    let picker = window.ui().feature_editor.obs_source().clone();
    let wanted: Vec<String> = labels.iter().map(|label| (*label).to_owned()).collect();
    super::model_session_tests::wait_until(&format!("the sources {labels:?}"), move || {
        picker.labels() == wanted
    });
}

#[test]
fn every_dial_event_offers_the_obs_volume_and_mute_actions_in_the_obs_category() {
    run_gtk_test(|| {
        with_obs_window(
            "obs-dial-offer",
            &FakeObs::refused_endpoint(),
            |_| {},
            |window| {
                let ui = window.ui();
                window.open_binding_tab();
                ui.select_control(ControlKind::Encoder, Some(1), true)
                    .unwrap();
                for (event, kind, caption) in [
                    (1, EventKind::EncoderClockwise, "Turn clockwise"),
                    (
                        2,
                        EventKind::EncoderCounterClockwise,
                        "Turn counterclockwise",
                    ),
                    (0, EventKind::EncoderPress, "Press"),
                ] {
                    ui.event_picker.set_selected(event);
                    ui.load_selected_binding(&window.layers);
                    assert_eq!(ui.event_kind(), kind, "{caption}");
                    ui.action_picker.set_selected(5);
                    ui.update_action_visibility();
                    let offered = ui.feature_editor.offered_in_obs();
                    for label in ["Toggle input mute", TURN_UP.1, TURN_DOWN.1] {
                        assert!(offered.contains(&label), "{caption}: {offered:?}");
                    }
                }
            },
        );
    });
}

#[test]
fn a_dial_is_set_up_for_an_obs_source_from_the_dropdown_and_saving_never_runs_it() {
    run_gtk_test(|| {
        let obs = FakeObs::start(THREE);
        with_obs_window(
            "obs-dial-editor",
            &obs.endpoint(),
            |_| {},
            |window| {
                let ui = window.ui();
                window.open_binding_tab();
                let editor = &ui.feature_editor;
                let source = editor.obs_source().clone();

                // Turn clockwise: raise the volume of Mic/Aux, by the default step.
                open_dial_action(window, TURN_UP);
                assert!(source.row().is_visible() && source.row().is_mapped());
                assert!(!editor.typed_name_visible(), "the source is not typed");
                assert_eq!(editor.step_text(), "2", "the default step is 2 dB per tick");
                await_sources(window, &[CHOOSE, "Desktop Audio", "Mic/Aux", "Music"]);
                assert_eq!(
                    editor.parse().unwrap_err(),
                    "Choose an OBS audio source.",
                    "nothing is chosen yet"
                );
                source.dropdown().set_selected(2);
                assert_eq!(source.chosen(), "Mic/Aux");
                commit_edits(window.ui());
                assert_eq!(
                    window
                        .layers
                        .borrow()
                        .binding("Base", &Trigger::EncoderClockwise(1)),
                    Some(volume("Mic/Aux", VolumeDirection::Up, 2))
                );

                // Turn counterclockwise: lower Music by 3 dB per tick.
                open_dial_action(window, TURN_DOWN);
                assert_eq!(source.chosen(), "", "a new draft starts with no source");
                source.dropdown().set_selected(3);
                editor.set_step("3");
                commit_edits(window.ui());
                assert_eq!(
                    window
                        .layers
                        .borrow()
                        .binding("Base", &Trigger::EncoderCounterClockwise(1)),
                    Some(volume("Music", VolumeDirection::Down, 3))
                );

                // The step is a setting with bounds, 1 to 20 dB. Only the parser is asked here:
                // typed by the user, the last valid value would be saved.
                let bounds_only = ui.autosave.quiet();
                for text in ["0", "21", "abc", ""] {
                    editor.set_step(text);
                    assert!(editor.parse().is_err(), "{text:?}");
                }
                for text in ["1", "20"] {
                    editor.set_step(text);
                    assert!(editor.parse().is_ok(), "{text:?}");
                }
                drop(bounds_only);

                // Press: toggle the mute of Desktop Audio. It has no step field.
                open_dial_action(window, PRESS);
                assert!(source.row().is_visible());
                assert!(!editor.step_visible());
                source.dropdown().set_selected(1);
                commit_edits(window.ui());
                assert_eq!(
                    window
                        .layers
                        .borrow()
                        .binding("Base", &Trigger::EncoderPress(1)),
                    Some(mute("Desktop Audio"))
                );

                // Saving three bindings never ran one: nothing for the workers, nothing written
                // in OBS.
                let ran = window.requests.try_iter().any(|command| {
                    matches!(
                        command,
                        LayerCommand::Execute { .. }
                            | LayerCommand::ExecuteStep { .. }
                            | LayerCommand::ObsVolumeTurn { .. }
                    )
                });
                assert!(!ran, "saving must not run the binding");
                let requests = obs.requests();
                assert!(
                    requests.iter().all(|request| request.starts_with("Get")),
                    "{requests:?}"
                );

                // Opening each one again shows what was saved.
                for (event, label, name, step) in [
                    (TURN_UP, "OBS input volume up", "Mic/Aux", Some("2")),
                    (TURN_DOWN, "OBS input volume down", "Music", Some("3")),
                    (PRESS, "Toggle input mute", "Desktop Audio", None),
                ] {
                    ui.select_control(ControlKind::Encoder, Some(1), true)
                        .unwrap();
                    ui.event_picker.set_selected(event.0);
                    ui.load_selected_binding(&window.layers);
                    assert_eq!(editor.selected_label(), Some(label));
                    assert_eq!(source.chosen(), name);
                    assert_eq!(source.selected_label(), name);
                    if let Some(step) = step {
                        assert_eq!(editor.step_text(), step);
                    }
                    assert!(!ui.is_dirty(), "{label} is clean as loaded");
                }
            },
        );
    });
}

#[test]
fn a_saved_dial_source_obs_does_not_list_stays_chosen_and_is_marked() {
    run_gtk_test(|| {
        let obs = FakeObs::start(THREE);
        with_obs_window(
            "obs-dial-missing",
            &obs.endpoint(),
            |layers| {
                layers
                    .bind(
                        "Base",
                        Trigger::EncoderClockwise(1),
                        volume("Old Mic", VolumeDirection::Up, 4),
                    )
                    .unwrap();
            },
            |window| {
                let ui = window.ui();
                window.open_binding_tab();
                ui.select_control(ControlKind::Encoder, Some(1), true)
                    .unwrap();
                ui.event_picker.set_selected(1);
                ui.load_selected_binding(&window.layers);
                let source = ui.feature_editor.obs_source().clone();
                await_sources(
                    window,
                    &[
                        CHOOSE,
                        "Desktop Audio",
                        "Mic/Aux",
                        "Music",
                        "Old Mic (not in OBS now)",
                    ],
                );
                assert_eq!(source.chosen(), "Old Mic");
                assert_eq!(
                    ui.feature_editor.parse().unwrap(),
                    FeatureAction::Obs(ObsAction::InputVolume {
                        input: "Old Mic".into(),
                        direction: VolumeDirection::Up,
                        db: 4
                    })
                );
                assert_eq!(ui.feature_editor.step_text(), "4");
            },
        );
    });
}

#[test]
fn offline_the_source_stays_as_saved_and_nothing_is_run() {
    run_gtk_test(|| {
        with_obs_window(
            "obs-dial-offline",
            &FakeObs::refused_endpoint(),
            |layers| {
                layers
                    .bind("Base", Trigger::EncoderPress(1), mute("Music"))
                    .unwrap();
            },
            |window| {
                let ui = window.ui();
                window.open_binding_tab();
                ui.select_control(ControlKind::Encoder, Some(1), true)
                    .unwrap();
                ui.event_picker.set_selected(0);
                ui.load_selected_binding(&window.layers);
                let source = ui.feature_editor.obs_source().clone();
                let picker = source.clone();
                super::model_session_tests::wait_until("OBS to be reported offline", move || {
                    picker.reports() >= 1
                });
                assert!(!source.is_enabled(), "nothing to choose from while offline");
                assert_eq!(source.selected_label(), "Music (not in OBS now)");
                assert_eq!(
                    ui.feature_editor.parse().unwrap(),
                    FeatureAction::Obs(ObsAction::ToggleMute("Music".into()))
                );
                assert!(handed(window).is_empty());
            },
        );
    });
}
