//! Actions added for parity with Elgato's OBS Studio plugin.

use super::{read, respond, server};
use crate::obs::{Client, ObsAction, ObsMediaCommand};
use serde_json::{json, Value};

/// Runs `action` against a server that expects `exchanges` in order: the
/// request type, its exact data and the response data to answer with.
fn run(action: &ObsAction, exchanges: Vec<(&'static str, Value, Value)>) {
    let (config, peer) = server(false, move |mut socket| {
        for (kind, data, response) in exchanges {
            let request = read(&mut socket);
            assert_eq!(request["d"]["requestType"], kind);
            assert_eq!(request["d"]["requestData"], data);
            respond(&mut socket, &request, response);
        }
    });
    Client::new(config).execute(action).unwrap();
    peer.join().unwrap();
}

#[test]
fn one_request_actions_use_expected_requests() {
    // Given each new action that maps to exactly one obs-websocket request.
    for (action, kind, data) in [
        (
            ObsAction::ToggleReplayBuffer,
            "ToggleReplayBuffer",
            json!({}),
        ),
        (ObsAction::StartReplayBuffer, "StartReplayBuffer", json!({})),
        (ObsAction::StopReplayBuffer, "StopReplayBuffer", json!({})),
        (ObsAction::SaveReplayBuffer, "SaveReplayBuffer", json!({})),
        (
            ObsAction::SceneCollection("Gaming".into()),
            "SetCurrentSceneCollection",
            json!({"sceneCollectionName":"Gaming"}),
        ),
        (
            ObsAction::PreviewScene("BRB".into()),
            "SetCurrentPreviewScene",
            json!({"sceneName":"BRB"}),
        ),
        (
            ObsAction::TransitionToProgram,
            "TriggerStudioModeTransition",
            json!({}),
        ),
        (
            ObsAction::Transition("Fade".into()),
            "SetCurrentSceneTransition",
            json!({"transitionName":"Fade"}),
        ),
        (
            ObsAction::Screenshot,
            "TriggerHotkeyByName",
            json!({"hotkeyName":"OBSBasic.Screenshot"}),
        ),
        (ObsAction::ChapterMarker, "CreateRecordChapter", json!({})),
    ] {
        // When it runs, then the exact wire request is acknowledged.
        run(&action, vec![(kind, data, json!({}))]);
    }
}

#[test]
fn media_commands_use_trigger_media_input_action() {
    // Given every non-toggle media command.
    for (command, wire) in [
        (
            ObsMediaCommand::Restart,
            "OBS_WEBSOCKET_MEDIA_INPUT_ACTION_RESTART",
        ),
        (
            ObsMediaCommand::Stop,
            "OBS_WEBSOCKET_MEDIA_INPUT_ACTION_STOP",
        ),
        (
            ObsMediaCommand::Next,
            "OBS_WEBSOCKET_MEDIA_INPUT_ACTION_NEXT",
        ),
        (
            ObsMediaCommand::Previous,
            "OBS_WEBSOCKET_MEDIA_INPUT_ACTION_PREVIOUS",
        ),
    ] {
        let action = ObsAction::Media {
            input: "Intro".into(),
            command,
        };
        // When it runs, then OBS is told the exact media action for the input.
        run(
            &action,
            vec![(
                "TriggerMediaInputAction",
                json!({"inputName":"Intro","mediaAction":wire}),
                json!({}),
            )],
        );
    }
}

#[test]
fn media_play_pause_follows_the_current_state() {
    // Given a playing and a paused media input.
    for (state, wire) in [
        (
            "OBS_MEDIA_STATE_PLAYING",
            "OBS_WEBSOCKET_MEDIA_INPUT_ACTION_PAUSE",
        ),
        (
            "OBS_MEDIA_STATE_PAUSED",
            "OBS_WEBSOCKET_MEDIA_INPUT_ACTION_PLAY",
        ),
        (
            "OBS_MEDIA_STATE_ENDED",
            "OBS_WEBSOCKET_MEDIA_INPUT_ACTION_PLAY",
        ),
    ] {
        let action = ObsAction::Media {
            input: "Intro".into(),
            command: ObsMediaCommand::PlayPause,
        };
        // When play/pause runs, then playing pauses and anything else plays.
        run(
            &action,
            vec![
                (
                    "GetMediaInputStatus",
                    json!({"inputName":"Intro"}),
                    json!({"mediaState":state,"mediaDuration":null,"mediaCursor":null}),
                ),
                (
                    "TriggerMediaInputAction",
                    json!({"inputName":"Intro","mediaAction":wire}),
                    json!({}),
                ),
            ],
        );
    }
}

#[test]
fn studio_mode_toggle_inverts_the_current_state() {
    for enabled in [true, false] {
        // Given studio mode on, then off; when toggled, then it is inverted.
        run(
            &ObsAction::ToggleStudioMode,
            vec![
                (
                    "GetStudioModeEnabled",
                    json!({}),
                    json!({"studioModeEnabled":enabled}),
                ),
                (
                    "SetStudioModeEnabled",
                    json!({"studioModeEnabled":!enabled}),
                    json!({}),
                ),
            ],
        );
    }
}

#[test]
fn filter_toggle_inverts_the_filter_state() {
    for enabled in [true, false] {
        // Given a filter that is enabled, then disabled; when toggled, then inverted.
        run(
            &ObsAction::ToggleFilter {
                source: "Camera".into(),
                filter: "Blur".into(),
            },
            vec![
                (
                    "GetSourceFilter",
                    json!({"sourceName":"Camera","filterName":"Blur"}),
                    json!({"filterEnabled":enabled,"filterIndex":0,"filterKind":"x","filterSettings":{}}),
                ),
                (
                    "SetSourceFilterEnabled",
                    json!({"sourceName":"Camera","filterName":"Blur","filterEnabled":!enabled}),
                    json!({}),
                ),
            ],
        );
    }
}

#[test]
fn invalid_names_are_rejected_before_connecting() {
    // Given new actions with an empty or control-character name.
    for action in [
        ObsAction::SceneCollection(" ".into()),
        ObsAction::PreviewScene(String::new()),
        ObsAction::Transition("a\nb".into()),
        ObsAction::Media {
            input: String::new(),
            command: ObsMediaCommand::Stop,
        },
        ObsAction::ToggleFilter {
            source: "Camera".into(),
            filter: String::new(),
        },
        ObsAction::ToggleFilter {
            source: String::new(),
            filter: "Blur".into(),
        },
    ] {
        // When validated, then it is invalid input (execute never connects).
        let error = action.validate().unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
        assert_eq!(error.to_string(), "invalid OBS name");
    }
}

#[test]
fn new_actions_have_summaries() {
    let cases = [
        (ObsAction::ToggleReplayBuffer, "OBS toggle replay buffer"),
        (ObsAction::StartReplayBuffer, "OBS start replay buffer"),
        (ObsAction::StopReplayBuffer, "OBS stop replay buffer"),
        (ObsAction::SaveReplayBuffer, "OBS save replay"),
        (
            ObsAction::SceneCollection("Gaming".into()),
            "OBS scene collection: Gaming",
        ),
        (
            ObsAction::Media {
                input: "Intro".into(),
                command: ObsMediaCommand::PlayPause,
            },
            "OBS media play / pause: Intro",
        ),
        (ObsAction::ToggleStudioMode, "OBS toggle studio mode"),
        (
            ObsAction::PreviewScene("BRB".into()),
            "OBS preview scene: BRB",
        ),
        (
            ObsAction::TransitionToProgram,
            "OBS transition preview to program",
        ),
        (
            ObsAction::ToggleFilter {
                source: "Camera".into(),
                filter: "Blur".into(),
            },
            "OBS toggle filter: Camera / Blur",
        ),
        (ObsAction::Screenshot, "OBS screenshot"),
        (ObsAction::Transition("Fade".into()), "OBS transition: Fade"),
        (ObsAction::ChapterMarker, "OBS chapter marker"),
    ];
    for (action, summary) in cases {
        assert_eq!(action.summary(), summary);
    }
}
