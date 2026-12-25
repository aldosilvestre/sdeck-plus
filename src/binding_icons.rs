//! One icon vocabulary for bindings, shared by the physical device images and
//! the GTK window.
//!
//! Every icon has two drawings on a 24-unit grid, centred on their ink box,
//! drawn with cairo, and [`paint`] picks one by the size it paints at in device
//! pixels. From [`REALISTIC_MIN_PX`] up (keys and touch sections) it is a
//! realistic, dimensional object built from the materials of `material`
//! (`realistic` holds the 60 pictures): gradients in the family colour, a rim,
//! a bevel, a highlight and a contact shadow. Below it (menus, dial knobs,
//! gesture badges), where detail would collapse, it is the monochrome two-tone
//! line glyph with one round base stroke and one emphasis weight. Drawing needs
//! no icon theme, display or decoder, so the same picture reaches hardware
//! JPEGs, headless tests and window widgets, and the caller chooses the colour
//! (the family's accent on keys, the theme's foreground in the window). On keys
//! and touch sections the object stands alone, with no plate behind it, in a
//! slot of the layout (a [`Chip`]); live information (`info_render`) draws its
//! picture in the same slot, on the same grid.

use crate::device_model::{DeviceModel, PLUS};
use crate::local_artwork::ArtworkTarget;
use crate::{
    desktop_actions::{DesktopAction, MediaCommand, VolumeDirection},
    device_control::DeviceAction,
    features::{FeatureAction, TouchscreenAction},
    layers::Action,
    obs::{ObsAction, ObsMediaCommand},
    organization::NavigationAction,
};
use gtk::cairo::{self, Context};
use std::f64::consts::TAU;

mod compose;
mod line;
mod material;
#[cfg(test)]
mod proposal;
mod realistic;
#[cfg(test)]
mod tests;

pub use compose::{
    compose_key_image, compose_key_image_for, compose_key_image_over_for, compose_span_image_for,
    compose_zone_image, key_has_room,
};
pub(crate) use compose::{
    Chip, SectionGrid, KEY_CAPTION_COLUMN, KEY_CAPTION_TOP, KEY_CHIP_UPPER, KEY_SIDE,
};
use line::{cloud, crescent, glyph, rounded, Pen};

/// What a binding does, as a recognizable picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum BindingIcon {
    /// Explicitly does nothing. Shown in menus only, never on controls.
    NoAction,
    GoToPage,
    NextPage,
    PreviousPage,
    Folder,
    ParentFolder,
    Command,
    Application,
    Shortcut,
    NamedEvent,
    PlaySound,
    PlayPause,
    Pause,
    Stop,
    NextTrack,
    PreviousTrack,
    VolumeUp,
    VolumeDown,
    Mute,
    AudioOutput,
    AudioInput,
    InputVolumeUp,
    InputVolumeDown,
    InputMute,
    Scroll,
    Text,
    OpenFile,
    Website,
    CloseApplication,
    Toggle,
    Timer,
    CancelTimer,
    Brightness,
    Sleep,
    ObsScene,
    Record,
    Stream,
    MicrophoneMute,
    Visibility,
    /// Whole-strip gestures, drawn before the gesture's action icon.
    SwipeLeft,
    SwipeRight,
    Tap,
    Hold,
    /// Live information readings (keys and sections showing a value).
    Volume,
    Cloud,
    PartlyCloudy,
    Rain,
    Snow,
    Storm,
    Fog,
    Cpu,
    Memory,
    Temperature,
    /// Now playing: media is playing.
    Play,
    /// Now playing: no media is playing.
    MediaIdle,
    /// The "More actions" family as a whole.
    More,
    /// Several actions and waits run in order from one key.
    Multi,
    /// A plugin's action: a plug.
    Plugin,
    /// A sound or file the binding names is gone: a red cross.
    MissingFile,
    /// Fallback for anything without a dedicated picture.
    Generic,
}

impl BindingIcon {
    pub const ALL: [Self; 60] = [
        Self::NoAction,
        Self::GoToPage,
        Self::NextPage,
        Self::PreviousPage,
        Self::Folder,
        Self::ParentFolder,
        Self::Command,
        Self::Application,
        Self::Shortcut,
        Self::NamedEvent,
        Self::PlaySound,
        Self::PlayPause,
        Self::Pause,
        Self::Stop,
        Self::NextTrack,
        Self::PreviousTrack,
        Self::VolumeUp,
        Self::VolumeDown,
        Self::Mute,
        Self::AudioOutput,
        Self::AudioInput,
        Self::InputVolumeUp,
        Self::InputVolumeDown,
        Self::InputMute,
        Self::Scroll,
        Self::Text,
        Self::OpenFile,
        Self::Website,
        Self::CloseApplication,
        Self::Toggle,
        Self::Timer,
        Self::CancelTimer,
        Self::Brightness,
        Self::Sleep,
        Self::ObsScene,
        Self::Record,
        Self::Stream,
        Self::MicrophoneMute,
        Self::Visibility,
        Self::SwipeLeft,
        Self::SwipeRight,
        Self::Tap,
        Self::Hold,
        Self::Volume,
        Self::Cloud,
        Self::PartlyCloudy,
        Self::Rain,
        Self::Snow,
        Self::Storm,
        Self::Fog,
        Self::Cpu,
        Self::Memory,
        Self::Temperature,
        Self::Play,
        Self::MediaIdle,
        Self::More,
        Self::Multi,
        Self::Plugin,
        Self::MissingFile,
        Self::Generic,
    ];

    /// The picture of a live information reading: the binding icon with the
    /// same meaning where one exists (sun = brightness, muted speaker = mute,
    /// headphones = audio output, OBS states), otherwise a vocabulary icon
    /// drawn for live information. A plain clock or text reading has none.
    pub fn for_glyph(glyph: crate::info::Glyph) -> Option<Self> {
        use crate::info::Glyph;
        Some(match glyph {
            Glyph::None => return None,
            Glyph::Timer => Self::Timer,
            Glyph::Speaker => Self::Volume,
            Glyph::SpeakerMuted => Self::Mute,
            Glyph::Headphones => Self::AudioOutput,
            Glyph::Microphone => Self::AudioInput,
            Glyph::MicrophoneMuted => Self::MicrophoneMute,
            Glyph::Sun => Self::Brightness,
            Glyph::Cloud => Self::Cloud,
            Glyph::PartlyCloudy => Self::PartlyCloudy,
            Glyph::Rain => Self::Rain,
            Glyph::Snow => Self::Snow,
            Glyph::Storm => Self::Storm,
            Glyph::Fog => Self::Fog,
            Glyph::Chip => Self::Cpu,
            Glyph::Memory => Self::Memory,
            Glyph::Thermometer => Self::Temperature,
            Glyph::Record => Self::Record,
            Glyph::Live => Self::Stream,
            Glyph::ObsIdle => Self::ObsScene,
            Glyph::Play => Self::Play,
            Glyph::Pause => Self::Pause,
            Glyph::MediaIdle => Self::MediaIdle,
        })
    }

    /// The picture a control shows for a saved binding: the red cross when
    /// the sound or file it names no longer exists, else [`Self::for_action`].
    pub fn for_saved_action(action: &Action) -> Self {
        if crate::asset_links::missing_target(action) {
            Self::MissingFile
        } else {
            Self::for_action(action)
        }
    }

    /// The picture for a saved binding.
    pub fn for_action(action: &Action) -> Self {
        match action {
            Action::None => Self::NoAction,
            Action::SwitchLayer(_) => Self::GoToPage,
            Action::Command(_) => Self::Command,
            Action::Launch { .. } => Self::Application,
            Action::KeyPress { .. } | Action::Shortcut { .. } => Self::Shortcut,
            Action::Emit(_) => Self::NamedEvent,
            Action::Feature(action) => Self::for_feature(action),
        }
    }

    fn for_feature(action: &FeatureAction) -> Self {
        match action {
            FeatureAction::Desktop(action) => match action {
                DesktopAction::ShortcutToggle { .. } => Self::Toggle,
                DesktopAction::Text { .. } => Self::Text,
                DesktopAction::Open { .. } => Self::OpenFile,
                DesktopAction::Website { .. } => Self::Website,
                DesktopAction::CloseApplication { .. } => Self::CloseApplication,
                DesktopAction::Media(command) => match command {
                    MediaCommand::PlayPause => Self::PlayPause,
                    MediaCommand::Stop => Self::Stop,
                    MediaCommand::Next => Self::NextTrack,
                    MediaCommand::Previous => Self::PreviousTrack,
                    MediaCommand::VolumeUp => Self::VolumeUp,
                    MediaCommand::VolumeDown => Self::VolumeDown,
                    MediaCommand::Mute => Self::Mute,
                },
                DesktopAction::VolumeStep { direction, .. } => match direction {
                    VolumeDirection::Up => Self::VolumeUp,
                    VolumeDirection::Down => Self::VolumeDown,
                },
                DesktopAction::InputVolumeStep { direction, .. } => match direction {
                    VolumeDirection::Up => Self::InputVolumeUp,
                    VolumeDirection::Down => Self::InputVolumeDown,
                },
                DesktopAction::PlayAudio { .. } => Self::PlaySound,
                DesktopAction::StopAudio => Self::Stop,
                DesktopAction::SetAudioOutput { .. } | DesktopAction::CycleAudioOutput => {
                    Self::AudioOutput
                }
                DesktopAction::ToggleInputMute => Self::InputMute,
                DesktopAction::SetAudioInput { .. } | DesktopAction::CycleAudioInput => {
                    Self::AudioInput
                }
                DesktopAction::MouseScroll { .. } => Self::Scroll,
            },
            FeatureAction::Navigation(action) => match action {
                NavigationAction::NextPage => Self::NextPage,
                NavigationAction::PreviousPage => Self::PreviousPage,
                NavigationAction::GoToPage(_) => Self::GoToPage,
                NavigationAction::OpenFolder(_) => Self::Folder,
                NavigationAction::ParentFolder => Self::ParentFolder,
            },
            FeatureAction::Touchscreen(TouchscreenAction::NextPage) => Self::NextPage,
            FeatureAction::Touchscreen(TouchscreenAction::PreviousPage) => Self::PreviousPage,
            FeatureAction::Device(DeviceAction::Sleep) => Self::Sleep,
            FeatureAction::Device(_) => Self::Brightness,
            FeatureAction::Obs(action) => match action {
                ObsAction::Scene(_) => Self::ObsScene,
                ObsAction::ToggleRecording
                | ObsAction::StartRecording
                | ObsAction::ResumeRecording => Self::Record,
                ObsAction::PauseRecording => Self::Pause,
                ObsAction::StopRecording | ObsAction::StopStreaming => Self::Stop,
                ObsAction::ToggleStreaming | ObsAction::StartStreaming => Self::Stream,
                ObsAction::ToggleMute(_) => Self::MicrophoneMute,
                ObsAction::SourceVisibility { .. } => Self::Visibility,
                ObsAction::InputVolume { direction, .. } => match direction {
                    VolumeDirection::Up => Self::VolumeUp,
                    VolumeDirection::Down => Self::VolumeDown,
                },
                ObsAction::ToggleReplayBuffer | ObsAction::StartReplayBuffer => Self::Record,
                ObsAction::StopReplayBuffer => Self::Stop,
                ObsAction::SaveReplayBuffer => Self::OpenFile,
                ObsAction::SceneCollection(_) => Self::Folder,
                ObsAction::Media { command, .. } => match command {
                    ObsMediaCommand::PlayPause => Self::PlayPause,
                    ObsMediaCommand::Restart => Self::Play,
                    ObsMediaCommand::Stop => Self::Stop,
                    ObsMediaCommand::Next => Self::NextTrack,
                    ObsMediaCommand::Previous => Self::PreviousTrack,
                },
                ObsAction::ToggleStudioMode => Self::Toggle,
                ObsAction::PreviewScene(_) | ObsAction::Transition(_) => Self::ObsScene,
                ObsAction::TransitionToProgram => Self::NextPage,
                ObsAction::ToggleFilter { .. } => Self::Visibility,
                ObsAction::Screenshot => Self::Generic,
                ObsAction::ChapterMarker => Self::NamedEvent,
            },
            FeatureAction::Plugin(_) => Self::Plugin,
            FeatureAction::Multi { .. } => Self::Multi,
            FeatureAction::Timer { .. } => Self::Timer,
            FeatureAction::CancelTimer => Self::CancelTimer,
        }
    }

    /// The picture for one row of the editor's Action menu, in its order:
    /// Go to profile or page, Run command, Open application, Shortcut, Send
    /// named event, More actions, Play sound, None; a ninth row, added while
    /// plugins are installed, is the plugin type.
    pub fn for_action_type(index: u32) -> Self {
        match index {
            0 => Self::GoToPage,
            1 => Self::Command,
            2 => Self::Application,
            3 => Self::Shortcut,
            4 => Self::NamedEvent,
            5 => Self::More,
            6 => Self::PlaySound,
            7 => Self::NoAction,
            8 => Self::Plugin,
            _ => Self::Generic,
        }
    }

    /// Whether keys, dials and touch sections show this icon. "None" keeps a
    /// control visually empty.
    pub fn shown_on_controls(self) -> bool {
        self != Self::NoAction
    }

    /// Stable, human-readable identifier, also used as the widget name.
    pub fn id(self) -> &'static str {
        match self {
            Self::NoAction => "none",
            Self::GoToPage => "go-to-page",
            Self::NextPage => "next-page",
            Self::PreviousPage => "previous-page",
            Self::Folder => "folder",
            Self::ParentFolder => "parent-folder",
            Self::Command => "command",
            Self::Application => "application",
            Self::Shortcut => "shortcut",
            Self::NamedEvent => "named-event",
            Self::PlaySound => "play-sound",
            Self::PlayPause => "play-pause",
            Self::Pause => "pause",
            Self::Stop => "stop",
            Self::NextTrack => "next-track",
            Self::PreviousTrack => "previous-track",
            Self::VolumeUp => "volume-up",
            Self::VolumeDown => "volume-down",
            Self::Mute => "mute",
            Self::AudioOutput => "audio-output",
            Self::AudioInput => "audio-input",
            Self::InputVolumeUp => "input-volume-up",
            Self::InputVolumeDown => "input-volume-down",
            Self::InputMute => "input-mute",
            Self::Scroll => "scroll",
            Self::Text => "text",
            Self::OpenFile => "open-file",
            Self::Website => "website",
            Self::CloseApplication => "close-application",
            Self::Toggle => "toggle",
            Self::Timer => "timer",
            Self::CancelTimer => "cancel-timer",
            Self::Brightness => "brightness",
            Self::Sleep => "sleep",
            Self::ObsScene => "obs-scene",
            Self::Record => "record",
            Self::Stream => "stream",
            Self::MicrophoneMute => "microphone-mute",
            Self::Visibility => "visibility",
            Self::SwipeLeft => "swipe-left",
            Self::SwipeRight => "swipe-right",
            Self::Tap => "tap",
            Self::Hold => "hold",
            Self::Volume => "volume",
            Self::Cloud => "cloud",
            Self::PartlyCloudy => "partly-cloudy",
            Self::Rain => "rain",
            Self::Snow => "snow",
            Self::Storm => "storm",
            Self::Fog => "fog",
            Self::Cpu => "cpu",
            Self::Memory => "memory",
            Self::Temperature => "temperature",
            Self::Play => "play",
            Self::MediaIdle => "media-idle",
            Self::More => "more",
            Self::Multi => "multi",
            Self::Plugin => "plugin",
            Self::MissingFile => "missing-file",
            Self::Generic => "generic",
        }
    }
}

/// Straight (not premultiplied) red, green, blue and alpha in 0..=1.
pub type Ink = (f64, f64, f64, f64);

/// Opacity of the duotone's soft secondary layer, relative to the ink.
pub const SOFT_ALPHA: f64 = 0.35;
/// Width of the crisp primary stroke on the 24-unit grid.
const STROKE: f64 = 1.85;
/// The one heavier stroke glyphs use for chevrons, bars, crosses and marks.
const EMPHASIS: f64 = 2.5;
/// The thinnest a stroke gets on screen, in device pixels: below 24 px
/// (menus, badges) the grid weights grow so strokes stay this crisp.
const MIN_STROKE_PX: f64 = 1.25;

/// Families of binding icons; on hardware each family has its own accent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IconCategory {
    /// Pages, folders, gestures and generic pictures: neutral white.
    Navigation,
    /// Playback and sounds: violet.
    Media,
    /// Volume and outputs: cyan.
    Audio,
    /// OBS scenes, recording and streaming: red.
    Obs,
    /// Commands, applications, shortcuts and the device: amber.
    System,
    /// Websites: blue.
    Web,
    /// Weather readings: cloud blue-grey.
    Weather,
    /// Computer load readings: green.
    Monitor,
    /// Something is wrong with what the control points at: red.
    Alert,
}

impl IconCategory {
    /// The accent used for this family on keys and touch sections, chosen
    /// from the `@desk_*` palette (slightly brighter for the device LCD).
    pub fn accent(self) -> Ink {
        match self {
            Self::Navigation => INK,
            Self::Media => (0.73, 0.64, 0.96, 1.0),
            Self::Audio => (0.52, 0.87, 0.92, 1.0),
            Self::Obs => (0.98, 0.45, 0.53, 1.0),
            Self::System => (0.98, 0.80, 0.48, 1.0),
            Self::Web => (0.49, 0.70, 0.98, 1.0),
            Self::Weather => (0.72, 0.79, 0.92, 1.0),
            Self::Monitor => (0.49, 0.89, 0.70, 1.0),
            Self::Alert => (0.98, 0.30, 0.30, 1.0),
        }
    }
}

impl BindingIcon {
    /// The family this picture belongs to.
    pub fn category(self) -> IconCategory {
        use IconCategory as C;
        match self {
            Self::NoAction
            | Self::GoToPage
            | Self::NextPage
            | Self::PreviousPage
            | Self::Folder
            | Self::ParentFolder
            | Self::SwipeLeft
            | Self::SwipeRight
            | Self::Tap
            | Self::Hold
            | Self::More
            | Self::Plugin
            | Self::Generic => C::Navigation,
            Self::PlaySound
            | Self::PlayPause
            | Self::Pause
            | Self::Stop
            | Self::NextTrack
            | Self::PreviousTrack
            | Self::Play
            | Self::MediaIdle => C::Media,
            Self::VolumeUp
            | Self::VolumeDown
            | Self::Mute
            | Self::AudioOutput
            | Self::AudioInput
            | Self::InputVolumeUp
            | Self::InputVolumeDown
            | Self::InputMute
            | Self::Volume => C::Audio,
            Self::ObsScene
            | Self::Record
            | Self::Stream
            | Self::MicrophoneMute
            | Self::Visibility => C::Obs,
            Self::Command
            | Self::Application
            | Self::Shortcut
            | Self::NamedEvent
            | Self::Scroll
            | Self::Text
            | Self::OpenFile
            | Self::CloseApplication
            | Self::Toggle
            | Self::Timer
            | Self::CancelTimer
            | Self::Brightness
            | Self::Sleep
            | Self::Multi => C::System,
            Self::Website => C::Web,
            Self::Cloud
            | Self::PartlyCloudy
            | Self::Rain
            | Self::Snow
            | Self::Storm
            | Self::Fog => C::Weather,
            Self::Cpu | Self::Memory | Self::Temperature => C::Monitor,
            Self::MissingFile => C::Alert,
        }
    }

    /// The ink this picture uses on keys and touch sections.
    pub fn accent(self) -> Ink {
        self.category().accent()
    }
}

/// Draw `icon` centered on `center`, `size` pixels square (in the context's
/// units), in `ink`. From [`REALISTIC_MIN_PX`] device pixels up it is a
/// realistic object in `ink` as its family colour, on a dark contour and a
/// soft shadow (see [`realistic_glyph_shift`]); below, a duotone: a soft fill
/// ([`SOFT_ALPHA`] of the ink) under a crisp round stroke, centered by
/// [`glyph_shift`], with the grid's base weight and its one emphasis weight, at
/// least [`MIN_STROKE_PX`] wide on screen. `ink`'s own alpha fades the whole
/// picture evenly.
///
/// # Errors
/// Returns cairo drawing failures.
pub fn paint(
    cairo: &Context,
    icon: BindingIcon,
    center: (f64, f64),
    size: f64,
    ink: Ink,
) -> Result<(), cairo::Error> {
    if paints_realistic(cairo, size) {
        return realistic::paint(cairo, icon, center, size, ink);
    }
    paint_line(cairo, icon, center, size, ink)
}

/// The size, in pixels of the picture they are drawn in, from which pictures
/// are realistic objects: keys and touch sections of every model and the dial
/// knobs of the preview draw their icons from this size up, while menus
/// (16 px), gesture badges (11 px) and mini-maps, where detail would
/// collapse, keep the line glyphs.
pub const REALISTIC_MIN_PX: f64 = 24.0;

/// Whether a picture `size` units square in `cairo`'s current coordinates is
/// big enough on the device to be drawn as a realistic object.
pub(crate) fn paints_realistic(cairo: &Context, size: f64) -> bool {
    let (across, down) = cairo
        .user_to_device_distance(size, 0.0)
        .unwrap_or((size, 0.0));
    across.hypot(down) >= REALISTIC_MIN_PX
}

/// The two-tone line glyph of [`paint`], at any size.
fn paint_line(
    cairo: &Context,
    icon: BindingIcon,
    center: (f64, f64),
    size: f64,
    ink: Ink,
) -> Result<(), cairo::Error> {
    cairo.save()?;
    // The group keeps overlapping layers from doubling a translucent ink.
    cairo.push_group();
    cairo.translate(center.0, center.1);
    let unit = size / 24.0;
    cairo.scale(unit, unit);
    // Small pictures thicken both weights together, so strokes keep a pixel
    // and a quarter of width and the emphasis stays heavier than the base.
    cairo.set_line_width(STROKE * (MIN_STROKE_PX / (STROKE * unit)).max(1.0));
    cairo.set_line_cap(cairo::LineCap::Round);
    cairo.set_line_join(cairo::LineJoin::Round);
    let (shift_x, shift_y) = glyph_shift(icon);
    cairo.translate(shift_x, shift_y);
    cairo.new_path();
    let drawn = glyph(
        cairo,
        icon,
        Pen {
            red: ink.0,
            green: ink.1,
            blue: ink.2,
        },
    );
    let picture = cairo.pop_group();
    let result = drawn.and(picture).and_then(|picture| {
        cairo.set_source(&picture)?;
        cairo.paint_with_alpha(ink.3)
    });
    cairo.restore()?;
    result
}

/// How far [`paint`] moves `icon` on the 24-unit grid so that the box around
/// its visible ink (soft fill and strokes) is centered on the grid's origin,
/// instead of the hand-drawn coordinates' origin. Callers that draw over a
/// glyph by its grid coordinates (the muted overlays of live information) add
/// this shift to them.
pub fn glyph_shift(icon: BindingIcon) -> (f64, f64) {
    static SHIFTS: std::sync::Mutex<std::collections::BTreeMap<BindingIcon, (f64, f64)>> =
        std::sync::Mutex::new(std::collections::BTreeMap::new());
    if let Some(shift) = SHIFTS
        .lock()
        .ok()
        .and_then(|shifts| shifts.get(&icon).copied())
    {
        return shift;
    }
    let shift = measure_shift(icon);
    if let Ok(mut shifts) = SHIFTS.lock() {
        shifts.insert(icon, shift);
    }
    shift
}

/// Draw `icon` at eight pixels to the unit with its drawn coordinates, and
/// answer the shift that centers its ink box, to a thirty-second of a unit.
fn measure_shift(icon: BindingIcon) -> (f64, f64) {
    ink_box_shift(|cairo| {
        cairo.set_line_width(STROKE);
        cairo.set_line_cap(cairo::LineCap::Round);
        cairo.set_line_join(cairo::LineJoin::Round);
        cairo.new_path();
        glyph(
            cairo,
            icon,
            Pen {
                red: 1.0,
                green: 1.0,
                blue: 1.0,
            },
        )
    })
}

/// Run `draw` at eight pixels to the unit around the middle of a canvas, and
/// answer the shift that centers the box around the ink it left, to a
/// thirty-second of a unit.
fn ink_box_shift(draw: impl FnOnce(&Context) -> Result<(), cairo::Error>) -> (f64, f64) {
    const SCALE: f64 = 8.0;
    const SIDE: i32 = 256;
    let Ok(mut surface) = cairo::ImageSurface::create(cairo::Format::ARgb32, SIDE, SIDE) else {
        return (0.0, 0.0);
    };
    {
        let Ok(cairo) = Context::new(&surface) else {
            return (0.0, 0.0);
        };
        cairo.translate(f64::from(SIDE) / 2.0, f64::from(SIDE) / 2.0);
        cairo.scale(SCALE, SCALE);
        if draw(&cairo).is_err() {
            return (0.0, 0.0);
        }
    }
    let stride = usize::try_from(surface.stride()).unwrap_or_default();
    let Ok(data) = surface.data() else {
        return (0.0, 0.0);
    };
    let mut bounds: Option<(i32, i32, i32, i32)> = None;
    for row in 0..SIDE {
        for column in 0..SIDE {
            let at = row as usize * stride + column as usize * 4;
            let Some(pixel) = data.get(at..at + 4) else {
                continue;
            };
            let alpha = u32::from_ne_bytes([pixel[0], pixel[1], pixel[2], pixel[3]]) >> 24;
            // Fainter than a sixteenth is not ink.
            if alpha >= 16 {
                bounds = Some(match bounds {
                    None => (column, row, column, row),
                    Some((left, top, right, bottom)) => (
                        left.min(column),
                        top.min(row),
                        right.max(column),
                        bottom.max(row),
                    ),
                });
            }
        }
    }
    let Some((left, top, right, bottom)) = bounds else {
        return (0.0, 0.0);
    };
    let middle = |first: i32, last: i32| {
        let middle = (f64::from(first + last + 1) / 2.0 - f64::from(SIDE) / 2.0) / SCALE;
        // Symmetric glyphs stay exactly where they are drawn.
        -(middle * 32.0).round() / 32.0 + 0.0
    };
    (middle(left, right), middle(top, bottom))
}

/// The shift [`paint`] applies to `icon` when it draws the realistic object
/// (from [`REALISTIC_MIN_PX`] up), on the 24-unit grid; the line glyph's is
/// [`glyph_shift`].
pub fn realistic_glyph_shift(icon: BindingIcon) -> (f64, f64) {
    realistic::shift(icon)
}

/// Draw `icon` like [`paint`] over a soft dark drop shadow, so it reads over
/// any key color or artwork on the device without a hard outline. A realistic
/// object (from [`REALISTIC_MIN_PX`] up) brings its own dark contour and soft
/// shadow and gets no halo.
///
/// # Errors
/// Returns cairo drawing failures.
pub fn paint_outlined(
    cairo: &Context,
    icon: BindingIcon,
    center: (f64, f64),
    size: f64,
    ink: Ink,
) -> Result<(), cairo::Error> {
    if paints_realistic(cairo, size) {
        // A realistic object carries its own contact shadow and rim.
        return realistic::paint(cairo, icon, center, size, ink);
    }
    with_soft_shadow(cairo, size / 24.0, |cairo| {
        paint_line(cairo, icon, center, size, ink)
    })
}

/// Draw with `draw`, then put a soft dark shadow under it: a halo that is
/// densest at the shape's edge and fades over about 2.5 `unit`s, dropped a
/// little downwards. `unit` is the picture's pixels per grid unit.
///
/// # Errors
/// Returns cairo drawing failures.
pub(crate) fn with_soft_shadow(
    cairo: &Context,
    unit: f64,
    draw: impl FnOnce(&Context) -> Result<(), cairo::Error>,
) -> Result<(), cairo::Error> {
    cairo.push_group();
    let drawn = draw(cairo);
    let picture = cairo.pop_group()?;
    drawn?;
    let unit = unit.max(0.75);
    let stamps: Vec<_> = SHADOW_RINGS
        .iter()
        .flat_map(|&(reach, alpha)| {
            (0..12).map(move |index| {
                let angle = f64::from(index) * TAU / 12.0;
                let offset = (
                    angle.cos() * reach * unit,
                    (angle.sin() * reach + 0.6) * unit,
                );
                (offset, alpha)
            })
        })
        .collect();
    // Each stamp composites a whole-canvas mask, so the 36 stamps cost far
    // more than the drawing. Clip them to the ink plus the farthest stamp:
    // outside that the mask is transparent, so the pixels are the same.
    cairo.save()?;
    let mut margin = (0.0f64, 0.0f64);
    for ((x, y), _) in &stamps {
        let (x, y) = cairo.user_to_device_distance(*x, *y)?;
        margin = (margin.0.max(x.abs()), margin.1.max(y.abs()));
    }
    let shown = match ink_extents(&picture) {
        Some(Some((x, y, width, height))) => {
            // Filtering a fractional offset reads one pixel past the shape.
            let (grow_x, grow_y) = (margin.0.ceil() + 2.0, margin.1.ceil() + 2.0);
            let matrix = cairo.matrix();
            cairo.identity_matrix();
            cairo.rectangle(
                x - grow_x,
                y - grow_y,
                width + 2.0 * grow_x,
                height + 2.0 * grow_y,
            );
            cairo.clip();
            cairo.set_matrix(matrix);
            true
        }
        // Nothing was drawn, so there is nothing to shadow.
        Some(None) => false,
        // Not a readable image group: shadow the whole canvas as before.
        None => true,
    };
    let result = (|| {
        if !shown {
            return Ok(());
        }
        for ((x, y), alpha) in &stamps {
            cairo.save()?;
            cairo.translate(*x, *y);
            cairo.set_source_rgba(0.0, 0.0, 0.0, *alpha);
            let stamped = cairo.mask(&picture);
            cairo.restore()?;
            stamped?;
        }
        cairo.set_source(&picture)?;
        cairo.paint()
    })();
    cairo.restore()?;
    cairo.set_source(&picture)?;
    result
}

/// Shadow rings as (reach in grid units, alpha), twelve stamps each.
const SHADOW_RINGS: [(f64, f64); 3] = [(0.6, 0.28), (1.3, 0.15), (2.3, 0.08)];

/// The device-space box of a group's visible pixels: `None` when the group
/// is not an image surface, `Some(None)` when nothing in it is visible.
fn ink_extents(picture: &cairo::Pattern) -> Option<Option<(f64, f64, f64, f64)>> {
    let pattern = cairo::SurfacePattern::try_from(picture.clone()).ok()?;
    let surface = cairo::ImageSurface::try_from(pattern.surface().ok()?).ok()?;
    if surface.format() != cairo::Format::ARgb32 || pattern.matrix() != cairo::Matrix::identity() {
        return None;
    }
    let (width, height) = (surface.width(), surface.height());
    let stride = usize::try_from(surface.stride()).ok()?;
    // A group surface maps device (x, y) to its pixel (x + dx, y + dy).
    let (dx, dy) = surface.device_offset();
    let mut bounds: Option<(i32, i32, i32, i32)> = None;
    surface
        .with_data(|data| {
            for row in 0..height {
                let start = row as usize * stride;
                let Some(pixels) = data.get(start..start + width as usize * 4) else {
                    continue;
                };
                for (column, pixel) in pixels.as_chunks::<4>().0.iter().enumerate() {
                    // Premultiplied: an invisible pixel is all zero.
                    if *pixel != [0, 0, 0, 0] {
                        let column = column as i32;
                        bounds = Some(match bounds {
                            None => (column, row, column, row),
                            Some((left, top, right, bottom)) => (
                                left.min(column),
                                top.min(row),
                                right.max(column),
                                bottom.max(row),
                            ),
                        });
                    }
                }
            }
        })
        .ok()?;
    Some(bounds.map(|(left, top, right, bottom)| {
        (
            f64::from(left) - dx,
            f64::from(top) - dy,
            f64::from(right - left + 1),
            f64::from(bottom - top + 1),
        )
    }))
}

/// Stable name of an artwork target's marker, for example `target-zone-3`.
pub fn target_marker_id(target: ArtworkTarget) -> String {
    match target {
        ArtworkTarget::Keypad(key) => format!("target-key-{key}"),
        ArtworkTarget::TouchStripBackground => "target-strip".into(),
        ArtworkTarget::EncoderZone(zone) => format!("target-zone-{zone}"),
    }
}

/// Draw a mini map of the eight keys above the four-section strip, outlined,
/// with `target` filled, so a menu row shows where its control sits.
///
/// # Errors
/// Returns cairo drawing failures.
pub fn paint_target(
    cairo: &Context,
    target: ArtworkTarget,
    center: (f64, f64),
    size: f64,
    ink: Ink,
) -> Result<(), cairo::Error> {
    paint_target_for(&PLUS, cairo, target, center, size, ink)
}

/// [`paint_target`] for the key grid and touch sections of `model`. The map
/// keeps the Stream Deck +'s width, so larger grids get smaller cells.
///
/// # Errors
/// Returns cairo drawing failures.
pub fn paint_target_for(
    model: &DeviceModel,
    cairo: &Context,
    target: ArtworkTarget,
    center: (f64, f64),
    size: f64,
    ink: Ink,
) -> Result<(), cairo::Error> {
    paint_target_merged(model, &[], cairo, target, center, size, ink)
}

/// [`paint_target_for`] on a touch page with `merged` sections: each merge
/// is one cell across the sections it covers (the gaps between them
/// included), filled when `target` is one of its sections, and the sections
/// it takes in have no cell of their own. Without merges it draws exactly
/// what [`paint_target_for`] draws.
///
/// # Errors
/// Returns cairo drawing failures.
pub fn paint_target_merged(
    model: &DeviceModel,
    merged: &[crate::layers::SectionSpan],
    cairo: &Context,
    target: ArtworkTarget,
    center: (f64, f64),
    size: f64,
    ink: Ink,
) -> Result<(), cairo::Error> {
    const CELL: f64 = 4.6;
    const GAP: f64 = 1.33;
    const LEFT: f64 = -11.5;
    // Fractions of the Stream Deck + grid (4 columns, 2 rows), exactly 1 for it.
    let across = 4.0 / f64::from(model.key_cols);
    let down = 2.0 / f64::from(model.key_rows);
    let zones_across = 4.0 / f64::from(model.zones().max(1));
    cairo.save()?;
    cairo.translate(center.0, center.1);
    cairo.scale(size / 24.0, size / 24.0);
    cairo.set_line_width(1.0);
    let mut elements = Vec::new();
    for key in model.key_numbers() {
        let column = f64::from((key - 1) % model.key_cols);
        let row = f64::from((key - 1) / model.key_cols);
        elements.push((
            ArtworkTarget::Keypad(key),
            (
                LEFT + column * (CELL + GAP) * across,
                -10.0 + row * (CELL + GAP) * down,
                CELL * across,
                CELL * down,
            ),
        ));
    }
    for zone in model.zone_numbers() {
        let span = merged
            .iter()
            .copied()
            .find(|span| span.contains(zone))
            .unwrap_or(crate::layers::SectionSpan::single(zone));
        // A merge is drawn once, from its first section.
        if span.first != zone {
            continue;
        }
        let column = f64::from(zone - 1);
        let count = f64::from(span.count());
        elements.push((
            ArtworkTarget::EncoderZone(zone),
            (
                LEFT + column * (CELL + GAP) * zones_across,
                4.0,
                (CELL * count + GAP * (count - 1.0)) * zones_across,
                6.0,
            ),
        ));
    }
    // A section a merge takes in points at the merge.
    let target = match target {
        ArtworkTarget::EncoderZone(zone) => ArtworkTarget::EncoderZone(
            merged
                .iter()
                .find(|span| span.contains(zone))
                .map_or(zone, |span| span.first),
        ),
        other => other,
    };
    let strip = target == ArtworkTarget::TouchStripBackground;
    let result = (|| {
        for (shown, (x, y, width, height)) in elements {
            let zone = matches!(shown, ArtworkTarget::EncoderZone(_));
            rounded(cairo, x, y, width, height, 1.0);
            if shown == target || (strip && zone) {
                cairo.set_source_rgba(ink.0, ink.1, ink.2, ink.3);
                cairo.fill()?;
            } else {
                // Duotone like the icons: a soft cell under a light outline.
                cairo.set_source_rgba(ink.0, ink.1, ink.2, ink.3 * SOFT_ALPHA * 0.6);
                cairo.fill_preserve()?;
                cairo.set_source_rgba(ink.0, ink.1, ink.2, ink.3 * 0.5);
                cairo.stroke()?;
            }
        }
        Ok(())
    })();
    cairo.restore()?;
    result
}

/// Key and touch-section ink: the same near-white as live information.
const INK: Ink = (0.94, 0.95, 0.98, 1.0);
const KEY: i32 = 120;
