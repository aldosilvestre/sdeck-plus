//! Blocking, loopback-only OBS Studio WebSocket v5 integration.
//!
//! Each operation opens an authenticated connection with a three-second total
//! network deadline. Call from a worker, never from the UI thread.

mod client;
mod config;
mod dial;
mod transport;

pub use client::{Client, InputMeter, InputVolume};
pub use config::ObsConfig;
pub use dial::VolumeDial;

use crate::desktop_actions::VolumeDirection;
use serde::{Deserialize, Serialize};
use std::io;

/// A persistable OBS action. Names are passed verbatim after validation.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub enum ObsAction {
    Scene(String),
    ToggleRecording,
    ToggleStreaming,
    ToggleMute(String),
    SourceVisibility {
        scene: String,
        source: String,
        visible: bool,
    },
    StartRecording,
    StopRecording,
    PauseRecording,
    ResumeRecording,
    StartStreaming,
    StopStreaming,
    /// Raise or lower the volume of an OBS audio input by `db` decibels (1 to 20).
    InputVolume {
        input: String,
        direction: VolumeDirection,
        db: u8,
    },
    ToggleReplayBuffer,
    StartReplayBuffer,
    StopReplayBuffer,
    /// Save the active replay buffer to disk.
    SaveReplayBuffer,
    /// Switch to an existing scene collection.
    SceneCollection(String),
    /// Control playback of a media source.
    Media {
        input: String,
        command: ObsMediaCommand,
    },
    ToggleStudioMode,
    /// Put a scene in the studio-mode preview.
    PreviewScene(String),
    /// Push the studio-mode preview live with the current transition.
    TransitionToProgram,
    /// Enable a disabled source filter, or disable an enabled one.
    ToggleFilter {
        source: String,
        filter: String,
    },
    /// OBS's own "Screenshot output" hotkey: saved where OBS saves screenshots.
    Screenshot,
    /// Make an existing scene transition the current one.
    Transition(String),
    /// Insert a chapter marker in the active recording.
    ChapterMarker,
}

/// A playback command for [`ObsAction::Media`].
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObsMediaCommand {
    /// Pause when playing, play otherwise.
    PlayPause,
    Restart,
    Stop,
    Next,
    Previous,
}

impl ObsMediaCommand {
    /// Every command, in the order the editor lists them.
    pub const ALL: [Self; 5] = [
        Self::PlayPause,
        Self::Restart,
        Self::Stop,
        Self::Next,
        Self::Previous,
    ];

    /// A short user-facing name.
    pub fn label(self) -> &'static str {
        match self {
            Self::PlayPause => "play / pause",
            Self::Restart => "restart",
            Self::Stop => "stop",
            Self::Next => "next",
            Self::Previous => "previous",
        }
    }
}

/// Largest and smallest step of [`ObsAction::InputVolume`], in decibels.
pub const MAX_INPUT_VOLUME_STEP_DB: u8 = 20;
/// Step offered by default in the editor, in decibels. A dial turn makes it once per tick.
pub const DEFAULT_INPUT_VOLUME_STEP_DB: u8 = 2;
/// Range of an OBS input volume in decibels (obs-websocket `inputVolumeDb`); the bottom is
/// OBS's "-inf".
pub const MIN_INPUT_VOLUME_DB: f64 = -100.0;
pub const MAX_INPUT_VOLUME_DB: f64 = 26.0;

/// The volume `current_db` becomes when it moves by `delta_db`, kept inside OBS's range.
pub fn volume_after(current_db: f64, delta_db: f64) -> f64 {
    (current_db + delta_db).clamp(MIN_INPUT_VOLUME_DB, MAX_INPUT_VOLUME_DB)
}

impl ObsAction {
    /// What this action does to a volume when a dial turns by `ticks`: the input and the change
    /// in decibels (its step once per tick, in the action's direction, whichever way the dial
    /// went). `None` for every other action, for an invalid one (running it reports why) and
    /// for no ticks.
    pub fn volume_turn(&self, ticks: i8) -> Option<(&str, f64)> {
        let Self::InputVolume {
            input,
            direction,
            db,
        } = self
        else {
            return None;
        };
        if ticks == 0 || self.validate().is_err() {
            return None;
        }
        let step = f64::from(*db) * f64::from(i32::from(ticks).abs());
        Some((
            input,
            match direction {
                VolumeDirection::Up => step,
                VolumeDirection::Down => -step,
            },
        ))
    }

    /// Rejects empty, oversized, or control-character-containing names.
    ///
    /// # Errors
    /// Returns `InvalidInput` for an invalid scene or input name.
    pub fn validate(&self) -> io::Result<()> {
        match self {
            Self::Scene(name)
            | Self::ToggleMute(name)
            | Self::SceneCollection(name)
            | Self::PreviewScene(name)
            | Self::Transition(name)
            | Self::Media { input: name, .. } => validate_name(name),
            Self::ToggleFilter { source, filter } => {
                validate_name(source)?;
                validate_name(filter)
            }
            Self::InputVolume { input, db, .. } => {
                if !(1..=MAX_INPUT_VOLUME_STEP_DB).contains(db) {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        format!(
                            "OBS volume step must be between 1 and {MAX_INPUT_VOLUME_STEP_DB} dB, not {db}"
                        ),
                    ));
                }
                validate_name(input)
            }
            Self::ToggleRecording
            | Self::ToggleStreaming
            | Self::StartRecording
            | Self::StopRecording
            | Self::PauseRecording
            | Self::ResumeRecording
            | Self::StartStreaming
            | Self::StopStreaming
            | Self::ToggleReplayBuffer
            | Self::StartReplayBuffer
            | Self::StopReplayBuffer
            | Self::SaveReplayBuffer
            | Self::ToggleStudioMode
            | Self::TransitionToProgram
            | Self::Screenshot
            | Self::ChapterMarker => Ok(()),
            Self::SourceVisibility { scene, source, .. } => {
                validate_name(scene)?;
                validate_name(source)
            }
        }
    }

    /// A short description suitable for a binding label.
    pub fn summary(&self) -> String {
        match self {
            Self::Scene(scene) => format!("OBS scene: {scene}"),
            Self::ToggleRecording => "OBS toggle recording".into(),
            Self::ToggleStreaming => "OBS toggle streaming".into(),
            Self::StartRecording => "OBS start recording".into(),
            Self::StopRecording => "OBS stop recording".into(),
            Self::PauseRecording => "OBS pause recording".into(),
            Self::ResumeRecording => "OBS resume recording".into(),
            Self::StartStreaming => "OBS start streaming".into(),
            Self::StopStreaming => "OBS stop streaming".into(),
            Self::ToggleMute(input) => format!("OBS toggle mute: {input}"),
            Self::ToggleReplayBuffer => "OBS toggle replay buffer".into(),
            Self::StartReplayBuffer => "OBS start replay buffer".into(),
            Self::StopReplayBuffer => "OBS stop replay buffer".into(),
            Self::SaveReplayBuffer => "OBS save replay".into(),
            Self::SceneCollection(name) => format!("OBS scene collection: {name}"),
            Self::Media { input, command } => format!("OBS media {}: {input}", command.label()),
            Self::ToggleStudioMode => "OBS toggle studio mode".into(),
            Self::PreviewScene(scene) => format!("OBS preview scene: {scene}"),
            Self::TransitionToProgram => "OBS transition preview to program".into(),
            Self::ToggleFilter { source, filter } => {
                format!("OBS toggle filter: {source} / {filter}")
            }
            Self::Screenshot => "OBS screenshot".into(),
            Self::Transition(name) => format!("OBS transition: {name}"),
            Self::ChapterMarker => "OBS chapter marker".into(),
            Self::InputVolume {
                input,
                direction,
                db,
            } => format!(
                "OBS input volume {} {db} dB: {input}",
                match direction {
                    VolumeDirection::Up => "up",
                    VolumeDirection::Down => "down",
                }
            ),
            Self::SourceVisibility {
                scene,
                source,
                visible,
            } => {
                let verb = if *visible { "show" } else { "hide" };
                format!("OBS {verb}: {scene} / {source}")
            }
        }
    }
}

fn validate_name(name: &str) -> io::Result<()> {
    if name.trim().is_empty() || name.len() > 512 || name.chars().any(char::is_control) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid OBS name",
        ));
    }
    Ok(())
}

/// Read-only connection probe results; all fields are queried from OBS.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObsStatus {
    pub scenes: Vec<String>,
    pub current_scene: String,
    pub recording: bool,
    pub streaming: bool,
}

#[cfg(test)]
mod tests;
