use super::transport::{rejection, Session};
use super::{ObsAction, ObsConfig, ObsMediaCommand, ObsStatus};
use crate::desktop_actions::VolumeDirection;
use serde::{de::IgnoredAny, Deserialize};
use serde_json::json;
use std::io;
use std::time::Duration;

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

/// Fader level and mute flag of an OBS input, as its mixer slider has them (not the signal).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InputVolume {
    /// obs-websocket `inputVolumeMul`: 1.0 is 0 dB.
    pub multiplier: f64,
    /// obs-websocket `inputVolumeDb`.
    pub db: f64,
    pub muted: bool,
}

/// How long a quiet connection waits before it asks its caller whether to go on.
const IDLE: Duration = Duration::from_millis(250);
/// A burst of input events (a scene collection switch creates many) becomes one listing once
/// the connection has been quiet this long.
const SETTLE: Duration = Duration::from_millis(100);
/// Events that extend one burst before the listing is made anyway.
const MAX_BURST: usize = 64;
/// Inputs probed for audio in one listing; OBS setups have a handful.
const MAX_LISTED_INPUTS: usize = 512;
/// obs-websocket `RequestStatus::UnknownRequestType`: the request does not exist in that OBS.
const UNKNOWN_REQUEST: u16 = 204;

/// A request OBS rejected for one input means "that input is not usable", not "OBS is broken".
/// An unknown request type, a network failure or a protocol error stays an error.
fn skip_rejected(error: io::Error) -> io::Result<()> {
    match rejection(&error) {
        Some(code) if code != UNKNOWN_REQUEST => Ok(()),
        _ => Err(error),
    }
}

impl Client {
    /// The names of the inputs that have audio, in OBS's order: `GetInputList`, keeping the
    /// inputs OBS answers `GetInputAudioTracks` for (it rejects the request for an input
    /// without audio, such as a camera). Names a binding could not store are left out.
    ///
    /// # Errors
    /// Returns connection, authentication, protocol or request errors. Never changes OBS state.
    pub fn audio_inputs(&self) -> io::Result<Vec<String>> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Entry {
            input_name: String,
        }
        #[derive(Deserialize)]
        struct List {
            inputs: Vec<Entry>,
        }
        let mut session = Session::connect(&self.config)?;
        let list: List = session.query("GetInputList", json!({}))?;
        let mut audio = Vec::new();
        for entry in list.inputs.into_iter().take(MAX_LISTED_INPUTS) {
            if super::validate_name(&entry.input_name).is_err() {
                continue;
            }
            match session
                .request::<IgnoredAny>("GetInputAudioTracks", json!({"inputName":entry.input_name}))
            {
                Ok(_) => audio.push(entry.input_name),
                Err(error) => skip_rejected(error)?,
            }
        }
        Ok(audio)
    }

    /// Lists the audio inputs now and again whenever OBS creates, removes or renames an input.
    /// `publish` gets each list and returns false to end the watch; `running` is asked at
    /// least every quarter second and after every event, and returns false to end it too.
    /// Every listing uses a fresh connection, because the one that carries the events must
    /// not interleave requests with them.
    ///
    /// # Errors
    /// Returns connection, authentication or protocol errors, including OBS closing the
    /// connection. Never changes OBS state.
    pub fn watch_audio_inputs(
        &self,
        mut publish: impl FnMut(Vec<String>) -> bool,
        mut running: impl FnMut() -> bool,
    ) -> io::Result<()> {
        let mut events = Session::connect(&self.config)?;
        // Subscribed before the first listing, so no change in between is missed.
        events.subscribe_inputs()?;
        if !publish(self.audio_inputs()?) {
            return Ok(());
        }
        loop {
            if !running() {
                return Ok(());
            }
            match events.next_event_within(IDLE) {
                Ok(event)
                    if matches!(
                        event["eventType"].as_str(),
                        Some("InputCreated" | "InputRemoved" | "InputNameChanged")
                    ) => {}
                Ok(_) => continue,
                Err(error) if error.kind() == io::ErrorKind::TimedOut => continue,
                Err(error) => return Err(error),
            }
            for _ in 0..MAX_BURST {
                match events.next_event_within(SETTLE) {
                    Ok(_) => {}
                    Err(error) if error.kind() == io::ErrorKind::TimedOut => break,
                    Err(error) => return Err(error),
                }
            }
            if !publish(self.audio_inputs()?) {
                return Ok(());
            }
        }
    }

    /// Follows the fader level and mute state of the named inputs: reads them once
    /// (`GetInputVolume`, `GetInputMute`), publishes that, then publishes again on every
    /// `InputVolumeChanged`, `InputMuteStateChanged`, removal or rename of a watched input.
    /// A name OBS does not know is absent from what is published, never a zero level.
    /// `running` is asked at least every quarter second and after every event; returning
    /// false ends the watch, like `publish` returning false.
    ///
    /// Returns `Ok` without being asked to stop when a watched name appears (an input is
    /// created or renamed to it): the caller calls again to read everything from a fresh
    /// connection.
    ///
    /// # Errors
    /// Returns connection, validation or protocol errors. Never changes OBS state.
    pub fn watch_input_volumes(
        &self,
        names: &[&str],
        mut publish: impl FnMut(std::collections::BTreeMap<String, InputVolume>) -> bool,
        mut running: impl FnMut() -> bool,
    ) -> io::Result<()> {
        use std::collections::BTreeMap;
        for name in names {
            super::validate_name(name)?;
        }
        if names.is_empty() {
            return Ok(());
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Level {
            input_volume_mul: f64,
            input_volume_db: f64,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Mute {
            input_muted: bool,
        }
        let mut session = Session::connect(&self.config)?;
        let mut state = BTreeMap::new();
        for &name in names {
            if state.contains_key(name) {
                continue;
            }
            let level = match session.query::<Level>("GetInputVolume", json!({"inputName":name})) {
                Ok(level) => level,
                Err(error) => {
                    skip_rejected(error)?;
                    continue;
                }
            };
            let mute = match session.query::<Mute>("GetInputMute", json!({"inputName":name})) {
                Ok(mute) => mute,
                Err(error) => {
                    skip_rejected(error)?;
                    continue;
                }
            };
            state.insert(
                name.to_owned(),
                InputVolume {
                    multiplier: level.input_volume_mul,
                    db: level.input_volume_db,
                    muted: mute.input_muted,
                },
            );
        }
        session.subscribe_inputs()?;
        if !publish(state.clone()) {
            return Ok(());
        }
        let watched = |name: &str| names.contains(&name);
        loop {
            if !running() {
                return Ok(());
            }
            let event = match session.next_event_within(IDLE) {
                Ok(event) => event,
                Err(error) if error.kind() == io::ErrorKind::TimedOut => continue,
                Err(error) => return Err(error),
            };
            let data = &event["eventData"];
            let name = data["inputName"].as_str().unwrap_or_default();
            let changed = match event["eventType"].as_str() {
                Some("InputVolumeChanged") => {
                    match (
                        state.get_mut(name),
                        data["inputVolumeMul"].as_f64(),
                        data["inputVolumeDb"].as_f64(),
                    ) {
                        (Some(volume), Some(multiplier), Some(db)) => {
                            volume.multiplier = multiplier;
                            volume.db = db;
                            true
                        }
                        _ => false,
                    }
                }
                Some("InputMuteStateChanged") => {
                    match (state.get_mut(name), data["inputMuted"].as_bool()) {
                        (Some(volume), Some(muted)) => {
                            volume.muted = muted;
                            true
                        }
                        _ => false,
                    }
                }
                Some("InputRemoved") => state.remove(name).is_some(),
                Some("InputNameChanged") => {
                    let old = data["oldInputName"].as_str().unwrap_or_default();
                    let gone = state.remove(old).is_some();
                    if watched(name) && !state.contains_key(name) {
                        return Ok(());
                    }
                    gone
                }
                Some("InputCreated") if watched(name) && !state.contains_key(name) => {
                    return Ok(());
                }
                _ => false,
            };
            if changed && !publish(state.clone()) {
                return Ok(());
            }
        }
    }
}
