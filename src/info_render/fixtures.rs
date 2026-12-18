//! Readings the tests and the opt-in captures of live information share.

use crate::info::{format_now_playing, wrap_words, Glyph, InfoSource, InfoValue};

/// The live information a touch strip shows most, in the states a review of
/// its pictures needs, in this order: volume (50%, muted), input volume (50%,
/// muted), the audio device (a long name), the input device, and Now playing
/// (a long title, nothing playing).
pub(crate) fn live_states() -> Vec<(&'static str, InfoValue)> {
    let inspect = |name: &str| format!("  * node.description = \"{name}\"");
    vec![
        (
            "volume-50",
            InfoSource::Volume.parse("Volume: 0.50").unwrap(),
        ),
        (
            "volume-muted",
            InfoSource::Volume.parse("Volume: 0.50 [MUTED]").unwrap(),
        ),
        (
            "input-volume-50",
            InfoSource::InputVolume.parse("Volume: 0.50").unwrap(),
        ),
        (
            "input-muted",
            InfoSource::InputVolume
                .parse("Volume: 0.50 [MUTED]")
                .unwrap(),
        ),
        (
            "audio-device-long",
            InfoSource::AudioDevice
                .parse(&inspect("Family 17h/19h HD Audio Controller Analog Stereo"))
                .unwrap(),
        ),
        (
            "input-device",
            InfoSource::InputDevice
                .parse(&inspect("Blue Yeti Stereo Microphone"))
                .unwrap(),
        ),
        (
            "now-playing-long",
            InfoValue {
                detail: wrap_words("Queen", 14, 2),
                ..InfoValue::text(Glyph::Play, "Bohemian Rhapsody (Remastered 2011)")
            },
        ),
        ("now-playing-idle", format_now_playing(None)),
    ]
}

/// The other readings that draw a glyph: brightness, the computer's load
/// (calm and high), its temperature, the weather, and OBS (recording, idle).
pub(crate) fn other_states() -> Vec<(&'static str, InfoValue)> {
    let detailed = |glyph, headline: &str, detail: &str| InfoValue {
        detail: detail.into(),
        ..InfoValue::text(glyph, headline)
    };
    vec![
        (
            "brightness",
            InfoValue::gauge(Glyph::Sun, 70, "70%".to_owned()),
        ),
        (
            "cpu-38",
            InfoValue::gauge(Glyph::Chip, 38, "38%".to_owned()),
        ),
        (
            "cpu-90",
            InfoValue::gauge(Glyph::Chip, 90, "90%".to_owned()),
        ),
        (
            "temperature",
            InfoValue::gauge(Glyph::Thermometer, 47, "47\u{b0}C".to_owned()),
        ),
        ("weather", detailed(Glyph::Rain, "14\u{b0}C", "Rain")),
        (
            "obs-recording",
            detailed(Glyph::Record, "REC LIVE", "Main scene"),
        ),
        ("obs-idle", detailed(Glyph::ObsIdle, "OBS", "Main scene")),
    ]
}
