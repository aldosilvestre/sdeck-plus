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
//! and touch sections the object sits on a quiet chip tinted with its family's
//! accent; live information (`info_render`) draws its picture on the same chip,
//! on the same grid.

use crate::button_text::{ButtonText, TextOrientation, VerticalAlignment};
use crate::device_model::{DeviceModel, PLUS};
use crate::local_artwork::ArtworkTarget;
use crate::{
    desktop_actions::{DesktopAction, MediaCommand, VolumeDirection},
    device_control::DeviceAction,
    features::{FeatureAction, TouchscreenAction},
    layers::Action,
    obs::ObsAction,
    organization::NavigationAction,
};
use gtk::{
    cairo::{self, Context},
    gdk_pixbuf::{Colorspace, Pixbuf},
    pango::{self, prelude::FontMapExt},
};
use std::f64::consts::{PI, TAU};

mod material;
mod realistic;
#[cfg(test)]
mod tests;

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
/// realistic object in `ink` as its family colour, with a soft contact shadow
/// (see [`realistic_glyph_shift`]); below, a duotone: a soft fill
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

/// The size, in device pixels, from which pictures are realistic objects:
/// keys and touch sections of every model draw their icons from this size up,
/// while menus (16 px), dial knobs (20 px), gesture badges (11 px) and
/// mini-maps, where detail would collapse, keep the line glyphs.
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
/// object (from [`REALISTIC_MIN_PX`] up) brings its own rim and contact shadow
/// and gets no halo.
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

/// A rounded square holding a glyph, in the coordinates of the picture it
/// is drawn in: the 120 px key, or a touch section in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Chip {
    pub(crate) x: f64,
    pub(crate) y: f64,
    pub(crate) size: f64,
}

impl Chip {
    pub(crate) fn centre(self) -> (f64, f64) {
        (self.x + self.size / 2.0, self.y + self.size / 2.0)
    }

    /// The size its glyph is drawn at.
    pub(crate) fn glyph(self) -> f64 {
        self.size * GLYPH_SHARE
    }
}

/// The glyph's size as a share of its chip's side.
const GLYPH_SHARE: f64 = 0.84;
/// A chip's corner radius as a share of its side.
const CHIP_RADIUS: f64 = 0.25;
/// Opacity of the dark scrim under a chip's tint, so a glyph keeps its
/// contrast over light artwork.
const CHIP_SCRIM: f64 = 0.55;
/// Opacity of the family accent over the scrim, at a chip's top and bottom.
const CHIP_TINT: (f64, f64) = (0.16, 0.07);
/// Opacity and width, in pixels of the 120 px key, of a chip's thin edge.
const CHIP_EDGE: (f64, f64) = (0.3, 1.0);

/// The 120 px key on an 8 px grid: margins and gaps are one step, and the
/// chip is seven.
const KEY_GRID: f64 = 8.0;
pub(crate) const KEY_SIDE: f64 = 120.0;
const KEY_CHIP: f64 = 7.0 * KEY_GRID;
/// The chip in the upper part of the key, centred across it.
pub(crate) const KEY_CHIP_UPPER: Chip = Chip {
    x: (KEY_SIDE - KEY_CHIP) / 2.0,
    y: KEY_GRID,
    size: KEY_CHIP,
};
/// Its mirror in the lower part, for a key whose user text is on top.
const KEY_CHIP_LOWER: Chip = Chip {
    x: (KEY_SIDE - KEY_CHIP) / 2.0,
    y: KEY_SIDE - KEY_GRID - KEY_CHIP,
    size: KEY_CHIP,
};
/// Where the caption starts: one step under the upper chip. Two lines of
/// 14 px text end about 14 px above the key's bottom edge.
pub(crate) const KEY_CAPTION_TOP: f64 = KEY_GRID + KEY_CHIP + KEY_GRID;
/// The caption's column on a key: where it starts and how wide it is.
pub(crate) const KEY_CAPTION_COLUMN: (f64, f64) = (4.0, KEY_SIDE - 8.0);

/// A touch section's chip side, and the smaller one beside a page indicator.
const SECTION_CHIP: f64 = 60.0;
const SECTION_CHIP_NARROW: f64 = 52.0;
/// Space between a section's chip and its caption.
const SECTION_GAP: f64 = 12.0;
/// Room a page indicator takes at a section's outer edge.
const INDICATOR_ROOM: f64 = 30.0;

/// Where a touch section puts its chip and the caption beside it, for the
/// binding icons and the live information drawn on the section: one grid, so
/// both read as one family.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SectionGrid {
    /// The chip's side: smaller beside a page indicator.
    pub(crate) size: f64,
    /// Where the chip of a single section starts.
    pub(crate) first: f64,
    /// The width of the caption column beside the chip.
    pub(crate) column: f64,
    height: f64,
    /// A merged section centres its group between these.
    room: (f64, f64),
}

impl SectionGrid {
    /// The grid of a section, or merged section, `width`x`height` pixels,
    /// with a page indicator at its `previous`/`next` edge.
    pub(crate) fn new((width, height): (i32, i32), previous: bool, next: bool) -> Self {
        // Page indicators occupy about 32px at the section's outer edge.
        let left = if previous { INDICATOR_ROOM } else { 0.0 };
        let right = if next { INDICATOR_ROOM } else { 0.0 };
        let size = if previous || next {
            SECTION_CHIP_NARROW
        } else {
            SECTION_CHIP
        };
        let (first, last) = (left + 10.0, f64::from(width) - right - 8.0);
        Self {
            size,
            first,
            column: (last - first - size - SECTION_GAP).floor(),
            height: f64::from(height),
            room: (left + 8.0, f64::from(width) - right - 8.0),
        }
    }

    /// The chip starting at `x`, centred between the section's top and bottom.
    pub(crate) fn chip(&self, x: f64) -> Chip {
        Chip {
            x,
            y: ((self.height - self.size) / 2.0).round(),
            size: self.size,
        }
    }

    /// Where the caption column starts beside a chip starting at `x`.
    pub(crate) fn caption_x(&self, chip_x: f64) -> f64 {
        chip_x + self.size + SECTION_GAP
    }

    /// Where the chip of a merged section starts when it and its caption
    /// (`text` pixels wide, if it has one) are centred as one group.
    pub(crate) fn merged_x(&self, text: Option<f64>) -> f64 {
        let group = self.size + text.map_or(0.0, |text| SECTION_GAP + text);
        (self.room.0 + (self.room.1 - self.room.0 - group) / 2.0).round()
    }
}

/// Draw `chip` for an icon of the family accent `accent`: a dark scrim so
/// glyphs keep their contrast over light artwork, the accent as a soft tint
/// (stronger at the top), and a thin accent edge, all inside the chip's box.
pub(crate) fn draw_chip(cairo: &Context, chip: Chip, accent: Ink) -> Result<(), cairo::Error> {
    let (edge_alpha, edge_width) = CHIP_EDGE;
    let edge_width = edge_width * chip.size / KEY_CHIP;
    let inset = edge_width / 2.0;
    let side = chip.size - edge_width;
    rounded(
        cairo,
        chip.x + inset,
        chip.y + inset,
        side,
        side,
        chip.size * CHIP_RADIUS - inset,
    );
    cairo.set_source_rgba(0.0, 0.0, 0.0, CHIP_SCRIM);
    cairo.fill_preserve()?;
    let tint = cairo::LinearGradient::new(0.0, chip.y, 0.0, chip.y + chip.size);
    tint.add_color_stop_rgba(0.0, accent.0, accent.1, accent.2, CHIP_TINT.0);
    tint.add_color_stop_rgba(1.0, accent.0, accent.1, accent.2, CHIP_TINT.1);
    cairo.set_source(&tint)?;
    cairo.fill_preserve()?;
    cairo.set_source_rgba(accent.0, accent.1, accent.2, edge_alpha);
    cairo.set_line_width(edge_width);
    cairo.stroke()
}

/// Draw `icon` in `chip`: the chip in the icon's family accent, then the
/// glyph centred in it over its soft shadow. A missing file is its own red
/// badge, so its disc takes the chip's place instead.
fn draw_chip_icon(cairo: &Context, icon: BindingIcon, chip: Chip) -> Result<(), cairo::Error> {
    let accent = icon.accent();
    if icon == BindingIcon::MissingFile {
        return paint_outlined(cairo, icon, chip.centre(), chip.size, accent);
    }
    draw_chip(cairo, chip, accent)?;
    paint_outlined(cairo, icon, chip.centre(), chip.glyph(), accent)
}

/// What a key shows without artwork or user text, in the 120 px key's
/// coordinates: `icon` in `chip`, and `caption` (bold, 14 px, at most two
/// lines) under the upper chip.
fn draw_key_picture(
    cairo: &Context,
    icon: BindingIcon,
    chip: Chip,
    caption: Option<&str>,
) -> Result<(), cairo::Error> {
    draw_chip_icon(cairo, icon, chip)?;
    if let Some(caption) = caption.filter(|caption| !caption.is_empty()) {
        let (x, width) = KEY_CAPTION_COLUMN;
        let layout = caption_layout(caption, 14.0, width as i32, 2);
        draw_caption(cairo, &layout, (x, KEY_CAPTION_TOP))?;
    }
    Ok(())
}

/// Whether a key with this user text has a free band for its binding icon:
/// no text, or horizontal text aligned to the top or bottom.
pub fn key_has_room(text: Option<&ButtonText>) -> bool {
    match text.filter(|text| !text.text.is_empty()) {
        None => true,
        Some(text) => {
            text.orientation == TextOrientation::Horizontal
                && text.vertical_alignment != VerticalAlignment::Center
        }
    }
}

/// Compose the 120x120 image of a key that has no artwork of its own: the
/// binding's icon in its chip over black, with `caption` below it, or with
/// the user's button text exactly where it was placed (the chip above bottom
/// text, below top text).
///
/// Returns `None` when the user's text leaves no free band for the icon
/// (vertically centered or vertical text); such keys keep today's picture.
/// Nothing is stored: callers derive this at render time.
///
/// # Errors
/// Returns text validation, cairo or allocation failures.
pub fn compose_key_image(
    icon: BindingIcon,
    caption: &str,
    text: Option<&ButtonText>,
) -> Result<Option<Pixbuf>, String> {
    compose_key_image_for(&PLUS, icon, caption, text)
}

/// [`compose_key_image`] at the key size of `model`: the 120 px layout scaled
/// to the model's key, unchanged for the Stream Deck +.
///
/// # Errors
/// Returns text validation, cairo or allocation failures.
pub fn compose_key_image_for(
    model: &DeviceModel,
    icon: BindingIcon,
    caption: &str,
    text: Option<&ButtonText>,
) -> Result<Option<Pixbuf>, String> {
    compose_key_image_over_for(model, icon, caption, text, None)
}

/// [`compose_key_image_for`] drawn over `background`, the key's own artwork
/// (cropped to cover the key like any artwork), instead of black. The cross
/// of a missing file always keeps its black key.
///
/// # Errors
/// Returns image decoding, text validation, cairo or allocation failures.
pub fn compose_key_image_over_for(
    model: &DeviceModel,
    icon: BindingIcon,
    caption: &str,
    text: Option<&ButtonText>,
    background: Option<&std::path::Path>,
) -> Result<Option<Pixbuf>, String> {
    // A missing file is an error the key must show: the cross sits behind the
    // user's text wherever it is placed.
    if icon == BindingIcon::MissingFile {
        return compose_missing_key_image(model, caption, text).map(Some);
    }
    if !key_has_room(text) {
        return Ok(None);
    }
    let text = text.filter(|text| !text.text.is_empty());
    // (chip, caption) for each free band: the chip above the user's bottom
    // text, and below the user's top text.
    let (chip, caption) = match text {
        None => (KEY_CHIP_UPPER, Some(caption)),
        Some(text) if text.orientation == TextOrientation::Vertical => return Ok(None),
        Some(text) => match text.vertical_alignment {
            VerticalAlignment::Center => return Ok(None),
            VerticalAlignment::Bottom => (KEY_CHIP_UPPER, None),
            VerticalAlignment::Top => (KEY_CHIP_LOWER, None),
        },
    };
    let default = ButtonText::default();
    let base =
        crate::image_output::compose_button_image_for(model, background, text.unwrap_or(&default))?;
    let side = base.width();
    let scale = f64::from(side) / f64::from(KEY);
    let mut surface = rgb_surface(&base)?;
    {
        let cairo = Context::new(&surface).map_err(|error| error.to_string())?;
        cairo.scale(scale, scale);
        draw_key_picture(&cairo, icon, chip, caption).map_err(|error| error.to_string())?;
    }
    let data = surface.data().map_err(|error| error.to_string())?;
    let mut rgb = Vec::with_capacity((side * side * 3) as usize);
    for pixel in data.as_chunks::<4>().0 {
        rgb.extend_from_slice(&u32::from_ne_bytes(*pixel).to_be_bytes()[1..]);
    }
    Ok(Some(Pixbuf::from_bytes(
        &gtk::glib::Bytes::from_owned(rgb),
        Colorspace::Rgb,
        false,
        8,
        side,
        side,
        side * 3,
    )))
}

/// A key whose sound or file is gone: a large red cross as the background,
/// with the user's text over it, or a smaller cross and `caption` without text.
fn compose_missing_key_image(
    model: &DeviceModel,
    caption: &str,
    text: Option<&ButtonText>,
) -> Result<Pixbuf, String> {
    let text = text.filter(|text| !text.text.is_empty());
    let default = ButtonText::default();
    let base = crate::image_output::compose_button_image_for(model, None, &default)?;
    let side = base.width();
    let scale = f64::from(side) / f64::from(KEY);
    let mut surface = rgb_surface(&base)?;
    {
        let cairo = Context::new(&surface).map_err(|error| error.to_string())?;
        cairo.scale(scale, scale);
        let icon = BindingIcon::MissingFile;
        let result = match text {
            Some(_) => paint(&cairo, icon, (60.0, 60.0), 104.0, icon.accent()),
            None => draw_key_picture(&cairo, icon, KEY_CHIP_UPPER, Some(caption)),
        };
        result.map_err(|error| error.to_string())?;
    }
    let data = surface.data().map_err(|error| error.to_string())?;
    let mut rgb = Vec::with_capacity((side * side * 3) as usize);
    for pixel in data.as_chunks::<4>().0 {
        rgb.extend_from_slice(&u32::from_ne_bytes(*pixel).to_be_bytes()[1..]);
    }
    let picture = Pixbuf::from_bytes(
        &gtk::glib::Bytes::from_owned(rgb),
        Colorspace::Rgb,
        false,
        8,
        side,
        side,
        side * 3,
    );
    match text {
        Some(text) => crate::image_output::compose_button_text_over(picture, text),
        None => Ok(picture),
    }
}

/// Compose a 200x100 touch-section foreground for a section without artwork:
/// a translucent graphite tile with rounded corners (the strip background
/// shows through it and around it), the icon in its chip on the left and up
/// to two caption lines beside it, centred on the chip. It is drawn over the
/// strip like section artwork. `previous`/`next` reserve the outer edge where
/// a page indicator paints.
///
/// # Errors
/// Returns cairo or allocation failures.
pub fn compose_zone_image(
    icon: BindingIcon,
    caption: &str,
    previous: bool,
    next: bool,
) -> Result<Pixbuf, String> {
    compose_span_image_for(
        &PLUS,
        crate::layers::SectionSpan::single(1),
        icon,
        caption,
        previous,
        next,
    )
}

/// [`compose_zone_image`] for touch sections `span` of `model`: one section,
/// or a merged section drawn once at the width of the sections it covers,
/// its tile spanning them and its chip and caption centred as one group
/// between the page indicators.
///
/// # Errors
/// Sections the model lacks, and cairo or allocation failures.
pub fn compose_span_image_for(
    model: &DeviceModel,
    span: crate::layers::SectionSpan,
    icon: BindingIcon,
    caption: &str,
    previous: bool,
    next: bool,
) -> Result<Pixbuf, String> {
    let (zone_width, zone_height) = match model.span_px(span.first, span.last) {
        (0, _) | (_, 0) => return Err("unsupported artwork target".into()),
        (width, height) => (
            i32::try_from(width).map_err(|error| error.to_string())?,
            i32::try_from(height).map_err(|error| error.to_string())?,
        ),
    };
    let grid = SectionGrid::new((zone_width, zone_height), previous, next);
    let canvas = vec![0; (zone_width * zone_height * 4) as usize];
    let mut surface = cairo::ImageSurface::create_for_data(
        canvas,
        cairo::Format::ARgb32,
        zone_width,
        zone_height,
        zone_width * 4,
    )
    .map_err(|error| error.to_string())?;
    {
        let cairo = Context::new(&surface).map_err(|error| error.to_string())?;
        draw_zone_tile(&cairo, ZONE_TILE_ALPHA, (zone_width, zone_height))
            .map_err(|error| error.to_string())?;
        let layout = (!caption.is_empty()).then(|| {
            let layout = caption_layout(caption, 17.0, grid.column as i32, 2);
            layout.set_alignment(pango::Alignment::Left);
            layout
        });
        let (text_width, text_height) =
            layout.as_ref().map_or((0, 0), |layout| layout.pixel_size());
        // A section's chip stays at its left, so the chips of neighbours
        // line up; a merged section centres chip and caption as one group
        // between its page indicators.
        let x = if span.is_merged() {
            grid.merged_x(layout.as_ref().map(|_| f64::from(text_width)))
        } else {
            grid.first
        };
        let chip = grid.chip(x);
        draw_chip_icon(&cairo, icon, chip).map_err(|error| error.to_string())?;
        if let Some(layout) = layout {
            // The caption is vertically centred on the chip.
            let top = (chip.centre().1 - f64::from(text_height) / 2.0).round();
            draw_caption(&cairo, &layout, (grid.caption_x(x), top))
                .map_err(|error| error.to_string())?;
        }
    }
    let data = surface.data().map_err(|error| error.to_string())?;
    let mut rgba = Vec::with_capacity(data.len());
    for pixel in data.as_chunks::<4>().0 {
        let [alpha, red, green, blue] = u32::from_ne_bytes(*pixel).to_be_bytes();
        // Cairo stores premultiplied channels; Pixbuf expects straight RGBA.
        for channel in [red, green, blue] {
            rgba.push(if alpha == 0 {
                0
            } else {
                (u16::from(channel) * 255 / u16::from(alpha)).min(255) as u8
            });
        }
        rgba.push(alpha);
    }
    Ok(Pixbuf::from_bytes(
        &gtk::glib::Bytes::from_owned(rgba),
        Colorspace::Rgb,
        true,
        8,
        zone_width,
        zone_height,
        zone_width * 4,
    ))
}

/// Section tile opacity over the plain strip (at its top; it fades downwards).
pub(crate) const ZONE_TILE_ALPHA: f64 = 0.15;
/// Section tile opacity over the section's own artwork, so the artwork shows.
pub(crate) const ZONE_TILE_ARTWORK_ALPHA: f64 = 0.10;

/// The section tile: a graphite veil like the hardware rail, clearly
/// see-through (`alpha` at the top, fading to about half towards the bottom)
/// so strip or section artwork stays visible, with a subtle light edge.
/// Legibility comes from the soft shadow of icons and text, not from the
/// fill. Binding icons and live information share it. `(width, height)` is
/// the section's (or merged section's) size; the tile is inset 3.5 px at the
/// sides and 4.5 px at the top and bottom.
pub(crate) fn draw_zone_tile(
    cairo: &Context,
    alpha: f64,
    (width, height): (i32, i32),
) -> Result<(), cairo::Error> {
    let (width, height) = (f64::from(width), f64::from(height));
    rounded(cairo, 3.5, 4.5, width - 7.0, height - 9.0, 14.0);
    let fill = cairo::LinearGradient::new(0.0, 4.0, 0.0, height - 4.0);
    fill.add_color_stop_rgba(0.0, 0.22, 0.25, 0.30, alpha);
    fill.add_color_stop_rgba(1.0, 0.12, 0.14, 0.17, alpha * 0.5);
    cairo.set_source(&fill)?;
    cairo.fill_preserve()?;
    let edge = cairo::LinearGradient::new(0.0, 4.0, 0.0, height - 4.0);
    edge.add_color_stop_rgba(0.0, 1.0, 1.0, 1.0, 0.12);
    edge.add_color_stop_rgba(1.0, 1.0, 1.0, 1.0, 0.04);
    cairo.set_source(&edge)?;
    cairo.set_line_width(1.0);
    cairo.stroke()
}

/// An opaque RGB pixbuf as an RGB24 cairo surface.
fn rgb_surface(image: &Pixbuf) -> Result<cairo::ImageSurface, String> {
    let bytes = image.read_pixel_bytes();
    let stride = usize::try_from(image.rowstride()).map_err(|error| error.to_string())?;
    let channels = image.n_channels() as usize;
    let (width, height) = (image.width(), image.height());
    let mut canvas = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height as usize {
        for x in 0..width as usize {
            let offset = y * stride + x * channels;
            let pixel = u32::from(bytes[offset]) << 16
                | u32::from(bytes[offset + 1]) << 8
                | u32::from(bytes[offset + 2]);
            canvas.extend_from_slice(&pixel.to_ne_bytes());
        }
    }
    cairo::ImageSurface::create_for_data(canvas, cairo::Format::Rgb24, width, height, width * 4)
        .map_err(|error| error.to_string())
}

fn caption_font(size: f64) -> pango::Layout {
    // PangoCairo's default font map is per-thread; no display or GTK init is used.
    let context = pangocairo::FontMap::default().create_context();
    let layout = pango::Layout::new(&context);
    let mut font = pango::FontDescription::new();
    font.set_family("Sans");
    font.set_weight(pango::Weight::Bold);
    font.set_absolute_size(size * f64::from(pango::SCALE));
    layout.set_font_description(Some(&font));
    layout
}

/// Split an automatic caption into at most `lines` lines between words: each
/// line takes as many whole words as fit `width`; the last line takes the
/// rest. A line that is still too wide is ellipsized when drawn, so a word is
/// never broken in the middle.
fn caption_lines(text: &str, size: f64, width: i32, lines: usize) -> Vec<String> {
    let measure = caption_font(size);
    let fits = |line: &str| {
        measure.set_text(line);
        measure.pixel_size().0 <= width
    };
    let words: Vec<&str> = text.split_whitespace().collect();
    let mut result = Vec::new();
    let mut next = 0;
    while next < words.len() && result.len() < lines {
        let last = result.len() + 1 == lines;
        let mut line = words[next].to_owned();
        next += 1;
        while next < words.len() {
            let candidate = format!("{line} {}", words[next]);
            if !last && !fits(&candidate) {
                break;
            }
            line = candidate;
            next += 1;
        }
        result.push(line);
    }
    result
}

fn caption_layout(text: &str, size: f64, width: i32, lines: i32) -> pango::Layout {
    let layout = caption_font(size);
    let lines = caption_lines(text, size, width, usize::try_from(lines).unwrap_or(1));
    layout.set_text(&lines.join("\n"));
    layout.set_width(width * pango::SCALE);
    layout.set_alignment(pango::Alignment::Center);
    // One line per paragraph: too-wide lines end in an ellipsis.
    layout.set_height(-1);
    layout.set_ellipsize(pango::EllipsizeMode::End);
    layout
}

/// Caption text in the key ink over the same soft shadow as the icons.
fn draw_caption(
    cairo: &Context,
    layout: &pango::Layout,
    (x, y): (f64, f64),
) -> Result<(), cairo::Error> {
    with_soft_shadow(cairo, 1.0, |cairo| {
        cairo.move_to(x, y);
        cairo.set_source_rgba(INK.0, INK.1, INK.2, INK.3);
        pangocairo::functions::show_layout(cairo, layout);
        Ok(())
    })
}

fn rounded(cairo: &Context, x: f64, y: f64, width: f64, height: f64, radius: f64) {
    cairo.new_sub_path();
    cairo.arc(x + width - radius, y + radius, radius, -PI / 2.0, 0.0);
    cairo.arc(
        x + width - radius,
        y + height - radius,
        radius,
        0.0,
        PI / 2.0,
    );
    cairo.arc(x + radius, y + height - radius, radius, PI / 2.0, PI);
    cairo.arc(x + radius, y + radius, radius, PI, 3.0 * PI / 2.0);
    cairo.close_path();
}

fn polyline(cairo: &Context, points: &[(f64, f64)]) {
    if let Some((&(x, y), rest)) = points.split_first() {
        cairo.move_to(x, y);
        for &(x, y) in rest {
            cairo.line_to(x, y);
        }
    }
}

fn closed(cairo: &Context, points: &[(f64, f64)]) {
    polyline(cairo, points);
    cairo.close_path();
}

fn circle(cairo: &Context, x: f64, y: f64, radius: f64) {
    cairo.new_sub_path();
    cairo.arc(x, y, radius, 0.0, TAU);
}

#[cfg(test)]
thread_local! {
    /// Every stroke width glyphs asked for, in grid units, for tests.
    static STROKES: std::cell::RefCell<Vec<f64>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The two layers of a duotone glyph in one ink: a soft fill and a crisp
/// primary stroke or fill. Each call consumes the current path.
#[derive(Clone, Copy)]
struct Pen {
    red: f64,
    green: f64,
    blue: f64,
}

impl Pen {
    fn primary(self, cairo: &Context) {
        cairo.set_source_rgb(self.red, self.green, self.blue);
    }

    /// Stroke the path in the primary ink.
    fn line(self, cairo: &Context) -> Result<(), cairo::Error> {
        #[cfg(test)]
        STROKES.with(|widths| widths.borrow_mut().push(cairo.line_width()));
        self.primary(cairo);
        cairo.stroke()
    }

    /// Stroke the path in the primary ink with the emphasis weight, as much
    /// heavier than the base stroke as [`EMPHASIS`] is than [`STROKE`].
    fn bold(self, cairo: &Context) -> Result<(), cairo::Error> {
        cairo.save()?;
        cairo.set_line_width(cairo.line_width() * EMPHASIS / STROKE);
        let result = self.line(cairo);
        cairo.restore()?;
        result
    }

    /// Fill the path in the primary ink.
    fn solid(self, cairo: &Context) -> Result<(), cairo::Error> {
        self.primary(cairo);
        cairo.fill()
    }

    /// Fill the path with the soft secondary layer only.
    fn soft(self, cairo: &Context) -> Result<(), cairo::Error> {
        cairo.set_source_rgba(self.red, self.green, self.blue, SOFT_ALPHA);
        cairo.fill()
    }

    /// The duotone: a soft fill under a primary outline of the same path.
    fn duo(self, cairo: &Context) -> Result<(), cairo::Error> {
        cairo.set_source_rgba(self.red, self.green, self.blue, SOFT_ALPHA);
        cairo.fill_preserve()?;
        self.line(cairo)
    }
}

/// A microphone body, shifted left so a +/- mark fits on its right.
fn microphone(cairo: &Context, pen: Pen) -> Result<(), cairo::Error> {
    rounded(cairo, -7.0, -10.5, 7.5, 13.5, 3.75);
    pen.duo(cairo)?;
    cairo.new_sub_path();
    cairo.arc(-3.25, -0.5, 7.0, 0.0, PI);
    polyline(cairo, &[(-3.25, 6.5), (-3.25, 10.5)]);
    polyline(cairo, &[(-7.0, 10.5), (0.5, 10.5)]);
    pen.line(cairo)
}

/// A speaker body pointing right, its mouth at x = -1.
fn speaker(cairo: &Context, pen: Pen) -> Result<(), cairo::Error> {
    closed(
        cairo,
        &[
            (-10.5, -3.5),
            (-6.5, -3.5),
            (-1.5, -8.5),
            (-1.5, 8.5),
            (-6.5, 3.5),
            (-10.5, 3.5),
        ],
    );
    pen.duo(cairo)
}

fn stopwatch(cairo: &Context, pen: Pen) -> Result<(), cairo::Error> {
    circle(cairo, 0.0, 2.0, 8.5);
    pen.duo(cairo)?;
    polyline(cairo, &[(-3.0, -10.5), (3.0, -10.5)]);
    polyline(cairo, &[(0.0, -10.5), (0.0, -6.5)]);
    polyline(cairo, &[(6.5, -6.0), (8.0, -7.5)]);
    pen.line(cairo)
}

/// A cloud outline about 20 units wide, its flat base at y = 6.
fn cloud(cairo: &Context) {
    cairo.new_sub_path();
    cairo.move_to(-6.5, 6.0);
    cairo.line_to(7.0, 6.0);
    cairo.arc_negative(7.0, 1.5, 4.5, PI / 2.0, -PI / 2.0);
    cairo.arc_negative(1.0, -2.0, 6.0, -0.165, -PI + 0.35);
    cairo.arc_negative(-6.5, 1.5, 4.5, -PI / 2.0, -3.0 * PI / 2.0);
    cairo.close_path();
}

/// A smaller cloud raised to leave room for weather below it.
fn raised_cloud(cairo: &Context, pen: Pen) -> Result<(), cairo::Error> {
    cairo.save()?;
    cairo.translate(0.0, -4.0);
    cairo.scale(0.85, 0.85);
    cloud(cairo);
    cairo.restore()?;
    pen.duo(cairo)
}

/// A folder with its tab on the left, front edge at y = -1.5.
fn folder(cairo: &Context, pen: Pen) -> Result<(), cairo::Error> {
    closed(
        cairo,
        &[
            (-10.5, -8.0),
            (-4.0, -8.0),
            (-1.5, -5.0),
            (10.5, -5.0),
            (10.5, 8.5),
            (-10.5, 8.5),
        ],
    );
    pen.duo(cairo)?;
    polyline(cairo, &[(-10.5, -1.5), (10.5, -1.5)]);
    pen.line(cairo)
}

/// A crescent moon: the disc of radius 9 minus an offset disc.
fn crescent(cairo: &Context) {
    let (outer, (cx, cy), inner) = (9.0_f64, (5.0_f64, -4.5_f64), 7.5_f64);
    let distance = cx.hypot(cy);
    let toward = cy.atan2(cx);
    let spread =
        ((outer * outer - inner * inner + distance * distance) / (2.0 * distance * outer)).acos();
    let on_outer = |angle: f64| (outer * angle.cos(), outer * angle.sin());
    let (first, second) = (on_outer(toward + spread), on_outer(toward - spread));
    cairo.new_sub_path();
    // Around the far side of the outer disc, then back along the inner one.
    cairo.arc(0.0, 0.0, outer, toward + spread, toward - spread + TAU);
    cairo.arc_negative(
        cx,
        cy,
        inner,
        (second.1 - cy).atan2(second.0 - cx),
        (first.1 - cy).atan2(first.0 - cx),
    );
    cairo.close_path();
}

fn glyph(cairo: &Context, icon: BindingIcon, pen: Pen) -> Result<(), cairo::Error> {
    match icon {
        BindingIcon::MissingFile => {
            circle(cairo, 0.0, 0.0, 10.5);
            pen.soft(cairo)?;
            polyline(cairo, &[(-5.5, -5.5), (5.5, 5.5)]);
            polyline(cairo, &[(5.5, -5.5), (-5.5, 5.5)]);
            pen.bold(cairo)
        }
        BindingIcon::NoAction => {
            circle(cairo, 0.0, 0.0, 9.0);
            pen.duo(cairo)?;
            polyline(cairo, &[(-6.4, 6.4), (6.4, -6.4)]);
            pen.line(cairo)
        }
        BindingIcon::GoToPage => {
            rounded(cairo, -2.0, -10.0, 12.0, 20.0, 3.0);
            pen.duo(cairo)?;
            polyline(cairo, &[(-11.0, 0.0), (4.0, 0.0)]);
            polyline(cairo, &[(0.0, -4.0), (4.0, 0.0), (0.0, 4.0)]);
            pen.line(cairo)
        }
        BindingIcon::NextPage | BindingIcon::PreviousPage => {
            let side = if icon == BindingIcon::NextPage {
                1.0
            } else {
                -1.0
            };
            circle(cairo, 0.0, 0.0, 10.5);
            pen.soft(cairo)?;
            polyline(
                cairo,
                &[(-2.5 * side, -6.0), (3.5 * side, 0.0), (-2.5 * side, 6.0)],
            );
            pen.bold(cairo)
        }
        BindingIcon::Folder => folder(cairo, pen),
        BindingIcon::ParentFolder => {
            folder(cairo, pen)?;
            polyline(cairo, &[(0.0, 6.0), (0.0, 1.5)]);
            polyline(cairo, &[(-3.0, 4.0), (0.0, 1.0), (3.0, 4.0)]);
            pen.line(cairo)
        }
        BindingIcon::Command => {
            rounded(cairo, -11.0, -9.0, 22.0, 18.0, 3.5);
            pen.duo(cairo)?;
            polyline(cairo, &[(-6.0, -3.5), (-2.0, 0.0), (-6.0, 3.5)]);
            polyline(cairo, &[(1.0, 4.0), (6.0, 4.0)]);
            pen.line(cairo)
        }
        BindingIcon::Application => {
            for (x, y) in [(-10.5, -10.5), (1.5, -10.5), (-10.5, 1.5)] {
                rounded(cairo, x, y, 9.0, 9.0, 2.5);
            }
            pen.duo(cairo)?;
            circle(cairo, 6.0, 6.0, 4.5);
            pen.duo(cairo)
        }
        BindingIcon::Shortcut => {
            rounded(cairo, -11.0, -8.0, 22.0, 16.0, 3.5);
            pen.duo(cairo)?;
            for (x, y) in [(-6.5, -3.0), (-2.2, -3.0), (2.2, -3.0), (6.5, -3.0)] {
                circle(cairo, x, y, 1.3);
            }
            pen.solid(cairo)?;
            polyline(cairo, &[(-5.0, 3.0), (5.0, 3.0)]);
            pen.line(cairo)
        }
        BindingIcon::NamedEvent => {
            closed(
                cairo,
                &[
                    (2.5, -11.0),
                    (-7.5, 2.0),
                    (-0.5, 2.0),
                    (-2.5, 11.0),
                    (7.5, -2.0),
                    (0.5, -2.0),
                ],
            );
            pen.duo(cairo)
        }
        BindingIcon::PlaySound => {
            circle(cairo, -6.5, 6.5, 3.2);
            circle(cairo, 6.0, 4.5, 3.2);
            pen.duo(cairo)?;
            polyline(cairo, &[(-3.3, 6.5), (-3.3, -7.0)]);
            polyline(cairo, &[(9.2, 4.5), (9.2, -9.0)]);
            pen.line(cairo)?;
            polyline(cairo, &[(-3.3, -7.0), (9.2, -9.0)]);
            pen.bold(cairo)
        }
        BindingIcon::PlayPause => {
            closed(cairo, &[(-10.5, -8.0), (-1.5, 0.0), (-10.5, 8.0)]);
            pen.duo(cairo)?;
            polyline(cairo, &[(4.0, -7.5), (4.0, 7.5)]);
            polyline(cairo, &[(9.5, -7.5), (9.5, 7.5)]);
            pen.bold(cairo)
        }
        BindingIcon::Pause => {
            rounded(cairo, -8.0, -9.0, 5.5, 18.0, 2.0);
            rounded(cairo, 2.5, -9.0, 5.5, 18.0, 2.0);
            pen.duo(cairo)
        }
        BindingIcon::Stop => {
            rounded(cairo, -8.5, -8.5, 17.0, 17.0, 3.5);
            pen.duo(cairo)
        }
        BindingIcon::NextTrack | BindingIcon::PreviousTrack => {
            let side = if icon == BindingIcon::NextTrack {
                1.0
            } else {
                -1.0
            };
            closed(
                cairo,
                &[(-9.0 * side, -8.0), (3.5 * side, 0.0), (-9.0 * side, 8.0)],
            );
            pen.duo(cairo)?;
            polyline(cairo, &[(8.5 * side, -8.0), (8.5 * side, 8.0)]);
            pen.bold(cairo)
        }
        BindingIcon::VolumeUp => {
            speaker(cairo, pen)?;
            polyline(cairo, &[(3.5, 0.0), (10.5, 0.0)]);
            polyline(cairo, &[(7.0, -3.5), (7.0, 3.5)]);
            pen.line(cairo)
        }
        BindingIcon::VolumeDown => {
            speaker(cairo, pen)?;
            polyline(cairo, &[(3.5, 0.0), (10.5, 0.0)]);
            pen.line(cairo)
        }
        BindingIcon::Mute => {
            speaker(cairo, pen)?;
            polyline(cairo, &[(4.0, -3.5), (11.0, 3.5)]);
            polyline(cairo, &[(11.0, -3.5), (4.0, 3.5)]);
            pen.line(cairo)
        }
        BindingIcon::AudioOutput => {
            cairo.arc(0.0, 2.0, 9.0, PI, TAU);
            pen.line(cairo)?;
            rounded(cairo, -11.0, 0.5, 6.0, 10.0, 2.5);
            rounded(cairo, 5.0, 0.5, 6.0, 10.0, 2.5);
            pen.duo(cairo)
        }
        BindingIcon::AudioInput => {
            rounded(cairo, -4.0, -11.0, 8.0, 14.0, 4.0);
            pen.duo(cairo)?;
            cairo.arc(0.0, 0.5, 8.0, 0.0, PI);
            polyline(cairo, &[(0.0, 8.5), (0.0, 11.5)]);
            polyline(cairo, &[(-4.5, 11.5), (4.5, 11.5)]);
            pen.line(cairo)
        }
        BindingIcon::InputVolumeUp => {
            microphone(cairo, pen)?;
            polyline(cairo, &[(5.0, -6.0), (11.0, -6.0)]);
            polyline(cairo, &[(8.0, -9.0), (8.0, -3.0)]);
            pen.line(cairo)
        }
        BindingIcon::InputVolumeDown => {
            microphone(cairo, pen)?;
            polyline(cairo, &[(5.0, -6.0), (11.0, -6.0)]);
            pen.line(cairo)
        }
        BindingIcon::InputMute => {
            microphone(cairo, pen)?;
            polyline(cairo, &[(-9.5, -9.5), (9.5, 9.5)]);
            pen.line(cairo)
        }
        BindingIcon::Scroll => {
            rounded(cairo, -6.5, -10.5, 13.0, 21.0, 6.5);
            pen.duo(cairo)?;
            polyline(cairo, &[(0.0, -6.5), (0.0, -3.0)]);
            pen.bold(cairo)
        }
        BindingIcon::Text => {
            rounded(cairo, -10.5, -10.5, 21.0, 21.0, 5.0);
            pen.soft(cairo)?;
            polyline(
                cairo,
                &[(-6.0, -4.5), (-6.0, -6.0), (6.0, -6.0), (6.0, -4.5)],
            );
            polyline(cairo, &[(0.0, -6.0), (0.0, 6.5)]);
            polyline(cairo, &[(-2.5, 6.5), (2.5, 6.5)]);
            pen.bold(cairo)
        }
        BindingIcon::OpenFile => {
            closed(
                cairo,
                &[
                    (-8.0, -10.5),
                    (2.5, -10.5),
                    (8.5, -4.5),
                    (8.5, 10.5),
                    (-8.0, 10.5),
                ],
            );
            pen.duo(cairo)?;
            polyline(cairo, &[(2.5, -10.5), (2.5, -4.5), (8.5, -4.5)]);
            polyline(cairo, &[(-4.0, 1.0), (4.5, 1.0)]);
            polyline(cairo, &[(-4.0, 5.5), (2.0, 5.5)]);
            pen.line(cairo)
        }
        BindingIcon::Website => {
            circle(cairo, 0.0, 0.0, 10.5);
            pen.duo(cairo)?;
            cairo.save()?;
            cairo.scale(0.45, 1.0);
            circle(cairo, 0.0, 0.0, 10.5);
            cairo.restore()?;
            polyline(cairo, &[(-10.5, 0.0), (10.5, 0.0)]);
            pen.line(cairo)
        }
        BindingIcon::CloseApplication => {
            rounded(cairo, -10.0, -10.0, 20.0, 20.0, 4.0);
            pen.duo(cairo)?;
            polyline(cairo, &[(-4.0, -4.0), (4.0, 4.0)]);
            polyline(cairo, &[(4.0, -4.0), (-4.0, 4.0)]);
            pen.bold(cairo)
        }
        BindingIcon::Toggle => {
            rounded(cairo, -11.0, -6.5, 22.0, 13.0, 6.5);
            pen.duo(cairo)?;
            circle(cairo, 4.5, 0.0, 3.6);
            pen.solid(cairo)
        }
        BindingIcon::Timer => {
            stopwatch(cairo, pen)?;
            polyline(cairo, &[(0.0, 2.0), (0.0, -2.5)]);
            polyline(cairo, &[(0.0, 2.0), (3.5, 4.0)]);
            pen.line(cairo)
        }
        BindingIcon::CancelTimer => {
            stopwatch(cairo, pen)?;
            polyline(cairo, &[(-3.0, -1.0), (3.0, 5.0)]);
            polyline(cairo, &[(3.0, -1.0), (-3.0, 5.0)]);
            pen.line(cairo)
        }
        BindingIcon::Brightness => {
            circle(cairo, 0.0, 0.0, 4.5);
            pen.duo(cairo)?;
            for index in 0..8 {
                let angle = f64::from(index) * TAU / 8.0;
                polyline(
                    cairo,
                    &[
                        (angle.cos() * 7.8, angle.sin() * 7.8),
                        (angle.cos() * 10.5, angle.sin() * 10.5),
                    ],
                );
            }
            pen.line(cairo)
        }
        BindingIcon::Sleep => {
            cairo.translate(-1.0, 1.0);
            crescent(cairo);
            pen.duo(cairo)?;
            circle(cairo, 7.5, -8.0, 1.2);
            pen.solid(cairo)
        }
        BindingIcon::ObsScene => {
            rounded(cairo, -11.0, -8.5, 22.0, 17.0, 3.5);
            pen.duo(cairo)?;
            closed(cairo, &[(-3.0, -4.0), (4.5, 0.0), (-3.0, 4.0)]);
            pen.duo(cairo)
        }
        BindingIcon::Record => {
            circle(cairo, 0.0, 0.0, 10.0);
            pen.duo(cairo)?;
            circle(cairo, 0.0, 0.0, 5.0);
            pen.solid(cairo)
        }
        BindingIcon::Stream => {
            circle(cairo, 0.0, 0.0, 4.5);
            pen.soft(cairo)?;
            circle(cairo, 0.0, 0.0, 2.3);
            pen.solid(cairo)?;
            for radius in [6.5, 10.5] {
                cairo.new_sub_path();
                cairo.arc(0.0, 0.0, radius, -0.75, 0.75);
                cairo.new_sub_path();
                cairo.arc(0.0, 0.0, radius, PI - 0.75, PI + 0.75);
            }
            pen.line(cairo)
        }
        BindingIcon::MicrophoneMute => {
            rounded(cairo, -3.75, -10.5, 7.5, 13.5, 3.75);
            pen.duo(cairo)?;
            cairo.new_sub_path();
            cairo.arc(0.0, -0.5, 7.5, 0.0, PI);
            polyline(cairo, &[(0.0, 7.0), (0.0, 10.5)]);
            polyline(cairo, &[(-9.5, -9.5), (9.5, 9.5)]);
            pen.line(cairo)
        }
        BindingIcon::Visibility => {
            cairo.move_to(-11.0, 0.0);
            cairo.curve_to(-6.0, -8.5, 6.0, -8.5, 11.0, 0.0);
            cairo.curve_to(6.0, 8.5, -6.0, 8.5, -11.0, 0.0);
            cairo.close_path();
            pen.duo(cairo)?;
            circle(cairo, 0.0, 0.0, 3.3);
            pen.solid(cairo)
        }
        BindingIcon::SwipeLeft | BindingIcon::SwipeRight => {
            // A fingertip with a motion trail ahead of it.
            let side = if icon == BindingIcon::SwipeLeft {
                -1.0
            } else {
                1.0
            };
            circle(cairo, -6.5 * side, 0.0, 4.0);
            pen.duo(cairo)?;
            polyline(cairo, &[(-side, 0.0), (10.0 * side, 0.0)]);
            polyline(
                cairo,
                &[(6.0 * side, -4.5), (10.5 * side, 0.0), (6.0 * side, 4.5)],
            );
            pen.line(cairo)
        }
        BindingIcon::Tap => {
            // A fingertip with a short burst above it.
            circle(cairo, 0.0, 4.0, 5.0);
            pen.duo(cairo)?;
            for angle in [-0.75, -0.5, -0.25] {
                let (x, y) = ((angle * PI).cos(), (angle * PI).sin());
                polyline(
                    cairo,
                    &[(x * 8.0, 4.0 + y * 8.0), (x * 11.5, 4.0 + y * 11.5)],
                );
            }
            pen.line(cairo)
        }
        BindingIcon::Hold => {
            // A fingertip inside a three-quarter progress ring.
            circle(cairo, 0.0, 0.0, 4.5);
            pen.duo(cairo)?;
            circle(cairo, 0.0, 0.0, 9.5);
            pen.soft(cairo)?;
            cairo.arc(0.0, 0.0, 9.5, -PI / 2.0, PI);
            pen.bold(cairo)
        }
        BindingIcon::Volume => {
            speaker(cairo, pen)?;
            for (radius, reach) in [(5.0, 0.8), (9.5, 0.85)] {
                cairo.new_sub_path();
                cairo.arc(0.5, 0.0, radius, -reach, reach);
            }
            pen.line(cairo)
        }
        BindingIcon::Cloud => {
            cairo.translate(0.0, 1.0);
            cloud(cairo);
            pen.duo(cairo)
        }
        BindingIcon::PartlyCloudy => {
            // The sun behind the cloud: the cloud's area is cleared first.
            cairo.push_group();
            circle(cairo, -4.5, -4.5, 3.5);
            pen.duo(cairo)?;
            for index in 0..6 {
                let angle = PI * 0.55 + f64::from(index) * PI * 0.29;
                polyline(
                    cairo,
                    &[
                        (-4.5 + angle.cos() * 6.0, -4.5 + angle.sin() * 6.0),
                        (-4.5 + angle.cos() * 8.0, -4.5 + angle.sin() * 8.0),
                    ],
                );
            }
            pen.line(cairo)?;
            cairo.save()?;
            cairo.translate(2.0, 3.0);
            cairo.scale(0.8, 0.8);
            cloud(cairo);
            cairo.restore()?;
            cairo.save()?;
            cairo.set_operator(cairo::Operator::Clear);
            cairo.fill_preserve()?;
            cairo.restore()?;
            pen.duo(cairo)?;
            cairo.pop_group_to_source()?;
            cairo.paint()
        }
        BindingIcon::Rain => {
            raised_cloud(cairo, pen)?;
            for x in [-4.0, 0.0, 4.0] {
                polyline(cairo, &[(x + 0.5, 6.5), (x - 1.5, 10.5)]);
            }
            pen.line(cairo)
        }
        BindingIcon::Snow => {
            raised_cloud(cairo, pen)?;
            // Flakes as solid dots: at the base stroke, spokes would blur.
            for (x, y) in [(-5.5, 8.0), (0.0, 10.5), (5.5, 8.0)] {
                circle(cairo, x, y, 1.5);
            }
            pen.solid(cairo)
        }
        BindingIcon::Storm => {
            raised_cloud(cairo, pen)?;
            closed(
                cairo,
                &[
                    (1.5, 3.0),
                    (-3.0, 8.0),
                    (0.0, 8.0),
                    (-1.5, 11.5),
                    (4.0, 6.0),
                    (1.0, 6.0),
                    (3.0, 3.0),
                ],
            );
            pen.solid(cairo)
        }
        BindingIcon::Fog => {
            raised_cloud(cairo, pen)?;
            polyline(cairo, &[(-8.0, 7.0), (8.0, 7.0)]);
            polyline(cairo, &[(-5.5, 10.5), (5.5, 10.5)]);
            pen.line(cairo)
        }
        BindingIcon::Cpu => {
            rounded(cairo, -7.0, -7.0, 14.0, 14.0, 2.5);
            pen.duo(cairo)?;
            for p in [-3.5, 0.0, 3.5] {
                polyline(cairo, &[(p, -7.0), (p, -10.5)]);
                polyline(cairo, &[(p, 7.0), (p, 10.5)]);
                polyline(cairo, &[(-7.0, p), (-10.5, p)]);
                polyline(cairo, &[(7.0, p), (10.5, p)]);
            }
            pen.line(cairo)?;
            rounded(cairo, -2.75, -2.75, 5.5, 5.5, 1.0);
            pen.solid(cairo)
        }
        BindingIcon::Memory => {
            rounded(cairo, -11.0, -6.5, 22.0, 11.0, 2.0);
            pen.duo(cairo)?;
            for x in [-7.0, -3.5, 0.0, 3.5, 7.0] {
                polyline(cairo, &[(x, 4.5), (x, 8.0)]);
            }
            pen.line(cairo)?;
            for x in [-7.5, -1.5, 4.5] {
                rounded(cairo, x, -3.0, 3.0, 4.0, 0.6);
            }
            pen.solid(cairo)
        }
        BindingIcon::Temperature => {
            // A tube opening into a bulb, with the mercury inside.
            cairo.move_to(-2.5, 2.4);
            cairo.line_to(-2.5, -8.0);
            cairo.arc(0.0, -8.0, 2.5, PI, TAU);
            cairo.line_to(2.5, 2.4);
            cairo.arc(0.0, 6.0, 4.38, -0.964, PI + 0.964);
            cairo.close_path();
            pen.duo(cairo)?;
            polyline(cairo, &[(0.0, 6.0), (0.0, -4.0)]);
            pen.line(cairo)?;
            circle(cairo, 0.0, 6.0, 2.2);
            pen.solid(cairo)
        }
        BindingIcon::Play => {
            // Round corners, like the pause bars and the stop square.
            cairo.save()?;
            cairo.set_line_join(cairo::LineJoin::Round);
            closed(cairo, &[(-6.0, -9.5), (9.5, 0.0), (-6.0, 9.5)]);
            let result = pen.duo(cairo);
            cairo.restore()?;
            result
        }
        BindingIcon::MediaIdle => {
            // An eighth note, struck through like "None".
            circle(cairo, -4.5, 6.0, 3.6);
            pen.duo(cairo)?;
            polyline(cairo, &[(-0.9, 6.0), (-0.9, -9.5)]);
            cairo.curve_to(1.0, -6.0, 6.5, -5.5, 6.0, -0.5);
            pen.line(cairo)?;
            polyline(cairo, &[(-9.5, -9.5), (9.5, 9.5)]);
            pen.line(cairo)
        }
        BindingIcon::More => {
            rounded(cairo, -11.0, -5.5, 22.0, 11.0, 5.5);
            pen.soft(cairo)?;
            for x in [-6.0, 0.0, 6.0] {
                circle(cairo, x, 0.0, 2.2);
            }
            pen.solid(cairo)
        }
        BindingIcon::Multi => {
            // Steps in order: three bars beside a timeline of three dots.
            for y in [-7.0, 0.0, 7.0] {
                rounded(cairo, -2.0, y - 2.5, 13.0, 5.0, 2.5);
            }
            pen.duo(cairo)?;
            polyline(cairo, &[(-7.5, -7.0), (-7.5, 7.0)]);
            pen.line(cairo)?;
            for y in [-7.0, 0.0, 7.0] {
                circle(cairo, -7.5, y, 2.6);
            }
            pen.solid(cairo)
        }
        BindingIcon::Plugin => {
            // A plug: two prongs, a rounded body and its cord.
            rounded(cairo, -7.0, -5.0, 14.0, 10.0, 3.5);
            pen.duo(cairo)?;
            polyline(cairo, &[(-3.5, -10.5), (-3.5, -5.0)]);
            polyline(cairo, &[(3.5, -10.5), (3.5, -5.0)]);
            polyline(cairo, &[(0.0, 5.0), (0.0, 10.5)]);
            pen.line(cairo)
        }
        BindingIcon::Generic => {
            // A four-pointed sparkle with curved sides.
            let mut from = (0.0, -11.0);
            cairo.move_to(from.0, from.1);
            for to in [(11.0, 0.0), (0.0, 11.0), (-11.0, 0.0), (0.0, -11.0)] {
                // Both handles near the quadrant's inner corner.
                let (x, y) = ((from.0 + to.0) * 0.28, (from.1 + to.1) * 0.28);
                cairo.curve_to(x, y, x, y, to.0, to.1);
                from = to;
            }
            cairo.close_path();
            pen.duo(cairo)
        }
    }
}
