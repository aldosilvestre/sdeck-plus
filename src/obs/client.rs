use super::transport::Session;
use super::{ObsAction, ObsConfig, ObsMediaCommand, ObsStatus};
use crate::desktop_actions::VolumeDirection;
use serde::{de::IgnoredAny, Deserialize};
use serde_json::json;
use std::io;

/// Range of an OBS input volume in decibels (obs-websocket `inputVolumeDb`).
const MIN_INPUT_VOLUME_DB: f64 = -100.0;
const MAX_INPUT_VOLUME_DB: f64 = 26.0;

/// A blocking OBS client. New connections are made for each operation.
#[derive(Debug)]
pub struct Client {
    config: ObsConfig,
}

/// The request of an action that needs exactly one obs-websocket request.
fn single_request(action: &ObsAction) -> Option<(&'static str, serde_json::Value)> {
    let empty = || json!({});
    Some(match action {
        ObsAction::Scene(scene) => ("SetCurrentProgramScene", json!({"sceneName":scene})),
        ObsAction::ToggleRecording => ("ToggleRecord", empty()),
        ObsAction::ToggleStreaming => ("ToggleStream", empty()),
        ObsAction::StartRecording => ("StartRecord", empty()),
        ObsAction::StopRecording => ("StopRecord", empty()),
        ObsAction::PauseRecording => ("PauseRecord", empty()),
        ObsAction::ResumeRecording => ("ResumeRecord", empty()),
        ObsAction::StartStreaming => ("StartStream", empty()),
        ObsAction::StopStreaming => ("StopStream", empty()),
        ObsAction::ToggleMute(input) => ("ToggleInputMute", json!({"inputName":input})),
        ObsAction::ToggleReplayBuffer => ("ToggleReplayBuffer", empty()),
        ObsAction::StartReplayBuffer => ("StartReplayBuffer", empty()),
        ObsAction::StopReplayBuffer => ("StopReplayBuffer", empty()),
        ObsAction::SaveReplayBuffer => ("SaveReplayBuffer", empty()),
        ObsAction::SceneCollection(name) => (
            "SetCurrentSceneCollection",
            json!({"sceneCollectionName":name}),
        ),
        ObsAction::PreviewScene(scene) => ("SetCurrentPreviewScene", json!({"sceneName":scene})),
        ObsAction::TransitionToProgram => ("TriggerStudioModeTransition", empty()),
        ObsAction::Transition(name) => {
            ("SetCurrentSceneTransition", json!({"transitionName":name}))
        }
        ObsAction::Screenshot => (
            "TriggerHotkeyByName",
            json!({"hotkeyName":"OBSBasic.Screenshot"}),
        ),
        ObsAction::ChapterMarker => ("CreateRecordChapter", empty()),
        ObsAction::InputVolume { .. }
        | ObsAction::SourceVisibility { .. }
        | ObsAction::Media { .. }
        | ObsAction::ToggleStudioMode
        | ObsAction::ToggleFilter { .. } => return None,
    })
}

impl Client {
    /// Stores settings without connecting. Invalid settings fail on operation.
    pub fn new(config: ObsConfig) -> Self {
        Self { config }
    }

    /// Executes exactly one validated action, awaiting server acknowledgement.
    ///
    /// # Errors
    /// Returns validation, connection, authentication, protocol, or request errors.
    pub fn execute(&mut self, action: &ObsAction) -> io::Result<()> {
        action.validate()?;
        let mut session = Session::connect(&self.config)?;
        if let Some((kind, data)) = single_request(action) {
            session.request::<IgnoredAny>(kind, data)?;
            return Ok(());
        }
        match action {
            ObsAction::InputVolume {
                input,
                direction,
                db,
            } => {
                #[derive(Deserialize)]
                #[serde(rename_all = "camelCase")]
                struct Level {
                    input_volume_db: f64,
                }
                let level: Level = session.query("GetInputVolume", json!({"inputName":input}))?;
                let step = f64::from(*db);
                let target = match direction {
                    VolumeDirection::Up => level.input_volume_db + step,
                    VolumeDirection::Down => level.input_volume_db - step,
                }
                .clamp(MIN_INPUT_VOLUME_DB, MAX_INPUT_VOLUME_DB);
                session.request::<IgnoredAny>(
                    "SetInputVolume",
                    json!({"inputName":input,"inputVolumeDb":target}),
                )?;
            }
            ObsAction::SourceVisibility {
                scene,
                source,
                visible,
            } => {
                #[derive(Deserialize)]
                #[serde(rename_all = "camelCase")]
                struct SceneItem {
                    scene_item_id: i64,
                }
                let item: SceneItem = session.query(
                    "GetSceneItemId",
                    json!({"sceneName":scene,"sourceName":source}),
                )?;
                if item.scene_item_id < 0 {
                    return Err(super::transport::protocol_error(
                        "invalid OBS scene item ID",
                    ));
                }
                session.request::<IgnoredAny>("SetSceneItemEnabled",
                    json!({"sceneName":scene,"sceneItemId":item.scene_item_id,"sceneItemEnabled":visible}))?;
            }
            ObsAction::Media { input, command } => {
                #[derive(Deserialize)]
                #[serde(rename_all = "camelCase")]
                struct MediaStatus {
                    media_state: String,
                }
                let media_action = match command {
                    ObsMediaCommand::PlayPause => {
                        let status: MediaStatus =
                            session.query("GetMediaInputStatus", json!({"inputName":input}))?;
                        if status.media_state == "OBS_MEDIA_STATE_PLAYING" {
                            "OBS_WEBSOCKET_MEDIA_INPUT_ACTION_PAUSE"
                        } else {
                            "OBS_WEBSOCKET_MEDIA_INPUT_ACTION_PLAY"
                        }
                    }
                    ObsMediaCommand::Restart => "OBS_WEBSOCKET_MEDIA_INPUT_ACTION_RESTART",
                    ObsMediaCommand::Stop => "OBS_WEBSOCKET_MEDIA_INPUT_ACTION_STOP",
                    ObsMediaCommand::Next => "OBS_WEBSOCKET_MEDIA_INPUT_ACTION_NEXT",
                    ObsMediaCommand::Previous => "OBS_WEBSOCKET_MEDIA_INPUT_ACTION_PREVIOUS",
                };
                session.request::<IgnoredAny>(
                    "TriggerMediaInputAction",
                    json!({"inputName":input,"mediaAction":media_action}),
                )?;
            }
            ObsAction::ToggleStudioMode => {
                #[derive(Deserialize)]
                #[serde(rename_all = "camelCase")]
                struct StudioMode {
                    studio_mode_enabled: bool,
                }
                let mode: StudioMode = session.query("GetStudioModeEnabled", json!({}))?;
                session.request::<IgnoredAny>(
                    "SetStudioModeEnabled",
                    json!({"studioModeEnabled":!mode.studio_mode_enabled}),
                )?;
            }
            ObsAction::ToggleFilter { source, filter } => {
                #[derive(Deserialize)]
                #[serde(rename_all = "camelCase")]
                struct Filter {
                    filter_enabled: bool,
                }
                let current: Filter = session.query(
                    "GetSourceFilter",
                    json!({"sourceName":source,"filterName":filter}),
                )?;
                session.request::<IgnoredAny>(
                    "SetSourceFilterEnabled",
                    json!({"sourceName":source,"filterName":filter,"filterEnabled":!current.filter_enabled}),
                )?;
            }
            // Answered by `single_request` above.
            ObsAction::Scene(_)
            | ObsAction::ToggleRecording
            | ObsAction::ToggleStreaming
            | ObsAction::StartRecording
            | ObsAction::StopRecording
            | ObsAction::PauseRecording
            | ObsAction::ResumeRecording
            | ObsAction::StartStreaming
            | ObsAction::StopStreaming
            | ObsAction::ToggleMute(_)
            | ObsAction::ToggleReplayBuffer
            | ObsAction::StartReplayBuffer
            | ObsAction::StopReplayBuffer
            | ObsAction::SaveReplayBuffer
            | ObsAction::SceneCollection(_)
            | ObsAction::PreviewScene(_)
            | ObsAction::TransitionToProgram
            | ObsAction::Transition(_)
            | ObsAction::Screenshot
            | ObsAction::ChapterMarker => {}
        }
        Ok(())
    }

    /// Queries scenes, the current program scene, and recording/streaming state.
    ///
    /// # Errors
    /// Returns connection, authentication, malformed response, or request errors.
    pub fn probe(&mut self) -> io::Result<ObsStatus> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Scene {
            scene_name: String,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct SceneList {
            current_program_scene_name: String,
            scenes: Vec<Scene>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct OutputStatus {
            output_active: bool,
        }
        let mut session = Session::connect(&self.config)?;
        let scenes: SceneList = session.query("GetSceneList", json!({}))?;
        let recording: OutputStatus = session.query("GetRecordStatus", json!({}))?;
        let streaming: OutputStatus = session.query("GetStreamStatus", json!({}))?;
        Ok(ObsStatus {
            scenes: scenes
                .scenes
                .into_iter()
                .map(|scene| scene.scene_name)
                .collect(),
            current_scene: scenes.current_program_scene_name,
            recording: recording.output_active,
            streaming: streaming.output_active,
        })
    }
}

/// Latest post-fader signal peak (linear amplitude) and independent OBS mute flag.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InputMeter {
    pub peak: f64,
    pub muted: bool,
}

impl Client {
    /// Samples all requested mixer inputs in one meter event. Missing inputs
    /// are absent, never reported as a successful zero reading.
    ///
    /// # Errors
    /// Returns connection, validation or protocol errors. Never changes OBS state.
    pub fn watch_input_meters(
        &self,
        names: &[&str],
        mut publish: impl FnMut(std::collections::BTreeMap<String, InputMeter>) -> bool,
    ) -> io::Result<()> {
        use std::collections::BTreeMap;
        for name in names {
            super::validate_name(name)?;
        }
        if names.is_empty() {
            return Ok(());
        }
        let mut session = Session::connect(&self.config)?;
        let mut mutes = BTreeMap::new();
        for &name in names {
            if mutes.contains_key(name) {
                continue;
            }
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Mute {
                input_muted: bool,
            }
            match session.query::<Mute>("GetInputMute", json!({"inputName":name})) {
                Ok(status) => {
                    mutes.insert(name, status.input_muted);
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
        }
        session.subscribe_mixer()?;
        loop {
            let event = session.next_event()?;
            if event["eventType"] == "InputMuteStateChanged" {
                let data = &event["eventData"];
                if let (Some(name), Some(muted)) =
                    (data["inputName"].as_str(), data["inputMuted"].as_bool())
                {
                    if let Some(previous) = mutes.get_mut(name) {
                        *previous = muted;
                    }
                }
                continue;
            }
            if event["eventType"] != "InputVolumeMeters" {
                continue;
            }
            let mut result = BTreeMap::new();
            let invalid = || super::transport::protocol_error("invalid OBS meter event");
            for input in event["eventData"]["inputs"]
                .as_array()
                .ok_or_else(invalid)?
            {
                let Some(name) = input["inputName"].as_str() else {
                    continue;
                };
                let Some(&muted) = mutes.get(name) else {
                    continue;
                };
                let Some(peak) = input["inputLevelsMul"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|channel| channel.get(1)?.as_f64())
                    .filter(|v| *v >= 0.0)
                    .reduce(f64::max)
                else {
                    continue;
                };
                result.insert(name.to_owned(), InputMeter { peak, muted });
            }
            if !publish(result) {
                return Ok(());
            }
        }
    }
}
