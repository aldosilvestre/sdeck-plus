//! Opt-in sheets that show the realistic icons as the real code draws them,
//! for a person to judge: all the icons, the weather set, and the user's
//! keys and touch sections over black, vivid and light artwork.
//!
//! `STREAMDECK_ICON_PROPOSAL_DIR=<dir>` writes `all-icons.png`,
//! `all-icons-64.png` (the same objects at key size), `weather.png` and
//! `on-device.png` into `<dir>`. Unset, the tests return at once and nothing
//! is written.

use super::tests::{pixbuf_surface, surface_pixbuf};
use super::*;
use crate::desktop_actions::{DesktopAction, MediaCommand, ScrollDirection};
use crate::features::FeatureAction;
use crate::info::{Glyph, InfoSource, InfoValue};
use crate::layers::SectionSpan;
use crate::plugins::{PluginBinding, Settings};
use gtk::gdk_pixbuf::Pixbuf;
use gtk::pango::{self, prelude::FontMapExt};
use std::path::{Path, PathBuf};
use std::time::Duration;

type Rgb3 = (f64, f64, f64);

const SHEET_BG: Rgb3 = (0.043, 0.047, 0.059);
const TEXT: Rgb3 = (0.90, 0.92, 0.95);
const MUTED: Rgb3 = (0.62, 0.68, 0.75);

fn proposal_dir() -> Option<PathBuf> {
    let dir = PathBuf::from(std::env::var_os("STREAMDECK_ICON_PROPOSAL_DIR")?);
    std::fs::create_dir_all(&dir).unwrap();
    Some(dir)
}

/// A drawing surface and its context.
struct Canvas {
    surface: cairo::ImageSurface,
    cairo: Context,
}

impl Canvas {
    fn new(width: i32, height: i32, background: Rgb3) -> Self {
        let surface = cairo::ImageSurface::create(cairo::Format::ARgb32, width, height).unwrap();
        let cairo = Context::new(&surface).unwrap();
        cairo.set_source_rgb(background.0, background.1, background.2);
        cairo.paint().unwrap();
        Self { surface, cairo }
    }

    fn text(
        &self,
        text: &str,
        (x, y): (f64, f64),
        width: f64,
        size: f64,
        colour: Rgb3,
        bold: bool,
    ) {
        self.text_aligned(
            text,
            (x, y),
            width,
            size,
            colour,
            bold,
            pango::Alignment::Left,
        );
    }

    fn centred(&self, text: &str, (x, y): (f64, f64), width: f64, size: f64, colour: Rgb3) {
        self.text_aligned(
            text,
            (x - width / 2.0, y),
            width,
            size,
            colour,
            false,
            pango::Alignment::Center,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn text_aligned(
        &self,
        text: &str,
        (x, y): (f64, f64),
        width: f64,
        size: f64,
        colour: Rgb3,
        bold: bool,
        alignment: pango::Alignment,
    ) {
        let context = pangocairo::FontMap::default().create_context();
        let layout = pango::Layout::new(&context);
        let mut font = pango::FontDescription::new();
        font.set_family("Sans");
        if bold {
            font.set_weight(pango::Weight::Bold);
        }
        font.set_absolute_size(size * f64::from(pango::SCALE));
        layout.set_font_description(Some(&font));
        layout.set_width((width * f64::from(pango::SCALE)) as i32);
        layout.set_alignment(alignment);
        layout.set_text(text);
        self.cairo.save().unwrap();
        self.cairo.move_to(x, y);
        self.cairo.set_source_rgb(colour.0, colour.1, colour.2);
        pangocairo::functions::show_layout(&self.cairo, &layout);
        self.cairo.restore().unwrap();
    }

    fn rect(&self, (x, y, width, height): (f64, f64, f64, f64), colour: Rgb3) {
        self.cairo.rectangle(x, y, width, height);
        self.cairo.set_source_rgb(colour.0, colour.1, colour.2);
        self.cairo.fill().unwrap();
    }

    /// `icon` drawn as an object `size` px square centred on `centre`.
    fn object(&self, icon: BindingIcon, centre: (f64, f64), size: f64) {
        paint(&self.cairo, icon, centre, size, icon.accent()).unwrap();
    }

    fn picture(&self, image: &Pixbuf, (x, y): (f64, f64)) {
        self.cairo
            .set_source_surface(pixbuf_surface(image), x, y)
            .unwrap();
        self.cairo.paint().unwrap();
    }

    fn save(self, path: &Path) {
        let Self { surface, cairo } = self;
        drop(cairo);
        surface_pixbuf(surface).savev(path, "png", &[]).unwrap();
        eprintln!("wrote {}", path.display());
    }
}

/// What lies under a key or a section.
#[derive(Clone, Copy)]
enum Backdrop {
    Black,
    Purple,
    Light,
}

impl Backdrop {
    const ALL: [Self; 3] = [Self::Black, Self::Purple, Self::Light];

    fn name(self) -> &'static str {
        match self {
            Self::Black => "black",
            Self::Purple => "vivid purple",
            Self::Light => "light artwork",
        }
    }

    /// The artwork as a surface `width`x`height`; `None` for plain black.
    fn art(self, width: i32, height: i32) -> Option<cairo::ImageSurface> {
        let surface = cairo::ImageSurface::create(cairo::Format::ARgb32, width, height).unwrap();
        {
            let cairo = Context::new(&surface).unwrap();
            let (w, h) = (f64::from(width), f64::from(height));
            match self {
                Self::Black => return None,
                Self::Purple => {
                    // Like the user's strip: deep violet with neon lines.
                    let fill = cairo::LinearGradient::new(0.0, 0.0, w, h);
                    fill.add_color_stop_rgb(0.0, 0.33, 0.10, 0.62);
                    fill.add_color_stop_rgb(0.55, 0.52, 0.13, 0.82);
                    fill.add_color_stop_rgb(1.0, 0.22, 0.08, 0.55);
                    cairo.set_source(&fill).unwrap();
                    cairo.paint().unwrap();
                    cairo.set_line_width(h * 0.05);
                    for (offset, colour) in [
                        (0.25, (0.95, 0.25, 0.85)),
                        (0.62, (0.55, 0.45, 1.0)),
                        (0.85, (0.95, 0.30, 0.70)),
                    ] {
                        cairo.set_source_rgba(colour.0, colour.1, colour.2, 0.85);
                        cairo.move_to(-4.0, h * (offset + 0.5));
                        cairo.line_to(w + 4.0, h * (offset - 0.5));
                        cairo.stroke().unwrap();
                    }
                }
                Self::Light => {
                    let fill = cairo::LinearGradient::new(0.0, 0.0, w, h);
                    fill.add_color_stop_rgb(0.0, 0.99, 0.93, 0.75);
                    fill.add_color_stop_rgb(0.5, 0.80, 0.90, 0.98);
                    fill.add_color_stop_rgb(1.0, 1.0, 1.0, 1.0);
                    cairo.set_source(&fill).unwrap();
                    cairo.paint().unwrap();
                }
            }
        }
        Some(surface)
    }
}

/// Scratch artwork files for the compose functions that take a file; removed
/// when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let number = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("icon-proposal-{}-{number}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    /// The artwork file of `backdrop` at `width`x`height`, `None` for black.
    fn art(&self, backdrop: Backdrop, width: i32, height: i32) -> Option<PathBuf> {
        let surface = backdrop.art(width, height)?;
        let path = self.0.join(format!(
            "{}-{width}x{height}.png",
            backdrop.name().replace(' ', "-")
        ));
        surface_pixbuf(surface).savev(&path, "png", &[]).unwrap();
        Some(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn feature(action: FeatureAction) -> Action {
    Action::Feature(action)
}

fn desktop(action: DesktopAction) -> Action {
    feature(FeatureAction::Desktop(action))
}

/// The human name of every icon, by family, in the order the sheet shows.
type Family = (&'static str, IconCategory, Vec<(BindingIcon, &'static str)>);

fn families() -> Vec<Family> {
    use BindingIcon as I;
    vec![
        (
            "Navigation and gestures",
            IconCategory::Navigation,
            vec![
                (I::NoAction, "No action"),
                (I::GoToPage, "Go to page"),
                (I::NextPage, "Next page"),
                (I::PreviousPage, "Previous page"),
                (I::Folder, "Folder"),
                (I::ParentFolder, "Parent folder"),
                (I::SwipeLeft, "Swipe left"),
                (I::SwipeRight, "Swipe right"),
                (I::Tap, "Tap"),
                (I::Hold, "Hold"),
                (I::More, "More actions"),
                (I::Plugin, "Plugin"),
                (I::Generic, "Generic"),
            ],
        ),
        (
            "Media",
            IconCategory::Media,
            vec![
                (I::PlaySound, "Play sound"),
                (I::PlayPause, "Play / pause"),
                (I::Pause, "Pause"),
                (I::Stop, "Stop"),
                (I::NextTrack, "Next track"),
                (I::PreviousTrack, "Previous track"),
                (I::Play, "Now playing"),
                (I::MediaIdle, "Nothing playing"),
            ],
        ),
        (
            "Audio",
            IconCategory::Audio,
            vec![
                (I::Volume, "Volume"),
                (I::VolumeUp, "Volume up"),
                (I::VolumeDown, "Volume down"),
                (I::Mute, "Mute"),
                (I::AudioOutput, "Audio output"),
                (I::AudioInput, "Microphone"),
                (I::InputVolumeUp, "Mic volume up"),
                (I::InputVolumeDown, "Mic volume down"),
                (I::InputMute, "Mic muted"),
            ],
        ),
        (
            "OBS",
            IconCategory::Obs,
            vec![
                (I::ObsScene, "OBS scene"),
                (I::Record, "Record"),
                (I::Stream, "Live stream"),
                (I::MicrophoneMute, "OBS mic mute"),
                (I::Visibility, "Source visible"),
            ],
        ),
        (
            "System",
            IconCategory::System,
            vec![
                (I::Command, "Run command"),
                (I::Application, "Open application"),
                (I::Shortcut, "Shortcut"),
                (I::NamedEvent, "Named event"),
                (I::Scroll, "Mouse scroll"),
                (I::Text, "Type text"),
                (I::OpenFile, "Open file"),
                (I::CloseApplication, "Close application"),
                (I::Toggle, "Toggle"),
                (I::Timer, "Timer"),
                (I::CancelTimer, "Cancel timer"),
                (I::Brightness, "Brightness"),
                (I::Sleep, "Sleep"),
                (I::Multi, "Multi action"),
            ],
        ),
        ("Web", IconCategory::Web, vec![(I::Website, "Website")]),
        (
            "Weather",
            IconCategory::Weather,
            vec![
                (I::Cloud, "Weather: cloud"),
                (I::PartlyCloudy, "Weather: partly cloudy"),
                (I::Rain, "Weather: rain"),
                (I::Snow, "Weather: snow"),
                (I::Storm, "Weather: storm"),
                (I::Fog, "Weather: fog"),
            ],
        ),
        (
            "Computer",
            IconCategory::Monitor,
            vec![
                (I::Cpu, "CPU"),
                (I::Memory, "Memory"),
                (I::Temperature, "Temperature"),
            ],
        ),
        (
            "Alert",
            IconCategory::Alert,
            vec![(I::MissingFile, "Missing file")],
        ),
    ]
}

fn accent(category: IconCategory) -> Rgb3 {
    let (red, green, blue, _) = category.accent();
    (red, green, blue)
}

/// Every object at `size` px, grouped by family, each under its name.
fn all_icons_sheet(size: f64, per_row: usize) -> Canvas {
    let families = families();
    let cell = (size + 54.0).max(112.0);
    let margin = 28.0;
    let width = (cell * per_row as f64 + 2.0 * margin) as i32;
    let rows: usize = families
        .iter()
        .map(|(_, _, icons)| icons.len().div_ceil(per_row))
        .sum();
    let heading = 44.0;
    let row = size + 52.0;
    let height = (families.len() as f64 * heading + rows as f64 * row + margin * 2.0 + 40.0) as i32;
    let canvas = Canvas::new(width, height, SHEET_BG);
    canvas.text(
        &format!(
            "All {} binding icons, {size:.0} px, drawn by the app's own code",
            BindingIcon::ALL.len()
        ),
        (margin, 14.0),
        f64::from(width) - 2.0 * margin,
        18.0,
        TEXT,
        true,
    );
    let mut y = margin + 24.0;
    for (title, category, icons) in &families {
        let colour = accent(*category);
        canvas.rect((margin, y + 6.0, 5.0, 22.0), colour);
        canvas.text(title, (margin + 14.0, y + 6.0), 600.0, 17.0, colour, true);
        y += heading;
        for (index, (icon, name)) in icons.iter().enumerate() {
            let (column, line) = (index % per_row, index / per_row);
            let x = margin + column as f64 * cell + cell / 2.0;
            let top = y + line as f64 * row;
            canvas.object(*icon, (x, top + size / 2.0 + 4.0), size);
            canvas.centred(name, (x, top + size + 12.0), cell - 8.0, 14.0, TEXT);
        }
        y += icons.len().div_ceil(per_row) as f64 * row;
    }
    canvas
}

#[test]
fn all_icons_sheets_when_explicitly_requested() {
    let Some(dir) = proposal_dir() else {
        return;
    };
    all_icons_sheet(96.0, 8).save(&dir.join("all-icons.png"));
    all_icons_sheet(64.0, 12).save(&dir.join("all-icons-64.png"));
}

fn inspect(name: &str) -> String {
    format!("  * node.description = \"{name}\"")
}

fn volume(muted: bool) -> InfoValue {
    let output = if muted {
        "Volume: 0.50 [MUTED]"
    } else {
        "Volume: 0.50"
    };
    InfoSource::Volume.parse(output).unwrap()
}

/// A touch section of the Stream Deck + showing `value` over `backdrop`.
fn live_section(scratch: &Scratch, backdrop: Backdrop, value: &InfoValue) -> Canvas {
    let art = scratch.art(backdrop, 200, 100);
    let image = crate::info_render::compose_span_image_for(
        &crate::device_model::PLUS,
        SectionSpan::single(2),
        value,
        art.as_deref(),
        (false, false),
        Duration::ZERO,
    )
    .unwrap();
    let canvas = Canvas::new(200, 100, (0.0, 0.0, 0.0));
    if let Some(surface) = backdrop.art(200, 100) {
        canvas.cairo.set_source_surface(&surface, 0.0, 0.0).unwrap();
        canvas.cairo.paint().unwrap();
    }
    canvas.picture(&image, (0.0, 0.0));
    canvas
}

fn live_key(scratch: &Scratch, backdrop: Backdrop, value: &InfoValue) -> Pixbuf {
    let art = scratch.art(backdrop, 120, 120);
    crate::info_render::compose_info_image_for(
        &crate::device_model::PLUS,
        value,
        art.as_deref(),
        Duration::ZERO,
    )
    .unwrap()
}

/// Draw a 200x100 section canvas at `(x, y)` of `into`.
fn blit(into: &Canvas, from: Canvas, (x, y): (f64, f64)) {
    let Canvas { surface, cairo } = from;
    drop(cairo);
    into.cairo.set_source_surface(&surface, x, y).unwrap();
    into.cairo.paint().unwrap();
}

#[test]
fn weather_sheet_when_explicitly_requested() {
    let Some(dir) = proposal_dir() else {
        return;
    };
    let scratch = Scratch::new();
    let set = [
        (
            BindingIcon::Brightness,
            "Clear day",
            Glyph::Sun,
            "27\u{b0}C",
            "Clear",
        ),
        (
            BindingIcon::Sleep,
            "Clear night",
            Glyph::None,
            "11\u{b0}C",
            "Clear night",
        ),
        (
            BindingIcon::PartlyCloudy,
            "Partly cloudy",
            Glyph::PartlyCloudy,
            "22\u{b0}C",
            "Partly cloudy",
        ),
        (
            BindingIcon::Cloud,
            "Cloud",
            Glyph::Cloud,
            "18\u{b0}C",
            "Cloudy",
        ),
        (BindingIcon::Rain, "Rain", Glyph::Rain, "14\u{b0}C", "Rain"),
        (BindingIcon::Snow, "Snow", Glyph::Snow, "-2\u{b0}C", "Snow"),
        (
            BindingIcon::Storm,
            "Storm",
            Glyph::Storm,
            "16\u{b0}C",
            "Storm",
        ),
        (BindingIcon::Fog, "Fog", Glyph::Fog, "9\u{b0}C", "Fog"),
    ];
    let (width, cell) = (1100, 270.0);
    let canvas = Canvas::new(width, 840, SHEET_BG);
    canvas.text(
        "Weather set at 128 px, then each as the real key with its temperature",
        (24.0, 14.0),
        1000.0,
        18.0,
        TEXT,
        true,
    );
    for (index, (icon, name, _, _, _)) in set.iter().enumerate() {
        let (column, line) = (index % 4, index / 4);
        let x = 24.0 + cell / 2.0 + column as f64 * (cell + 4.0);
        let y = 52.0 + line as f64 * 210.0;
        canvas.object(*icon, (x, y + 76.0), 128.0);
        let label = if *icon == BindingIcon::Brightness {
            "Clear day (sun)"
        } else if *icon == BindingIcon::Sleep {
            "Clear night (moon)"
        } else {
            name
        };
        canvas.centred(label, (x, y + 150.0), cell, 16.0, TEXT);
    }
    canvas.text(
        "As keys (120 px) on black, with a temperature reading. The night key is an action key: the app has no night reading yet.",
        (24.0, 480.0),
        1040.0,
        14.0,
        MUTED,
        false,
    );
    for (index, (icon, name, glyph, temperature, detail)) in set.iter().enumerate() {
        let (column, line) = (index % 8, index / 8);
        let x = 24.0 + column as f64 * 132.0;
        let y = 512.0 + line as f64 * 132.0;
        canvas.rect((x, y, 120.0, 120.0), (0.0, 0.0, 0.0));
        let key = if *glyph == Glyph::None {
            compose_key_image_for(
                &crate::device_model::PLUS,
                *icon,
                &format!("{temperature} {name}"),
                None,
            )
            .unwrap()
            .unwrap()
        } else {
            let value = InfoValue {
                detail: (*detail).to_owned(),
                ..InfoValue::text(*glyph, temperature)
            };
            live_key(&scratch, Backdrop::Black, &value)
        };
        canvas.picture(&key, (x, y));
    }
    // The same on the vivid artwork, as sections, to check them over colour.
    canvas.text(
        "As touch sections over vivid purple",
        (24.0, 660.0),
        1040.0,
        14.0,
        MUTED,
        false,
    );
    for (index, (_, _, glyph, temperature, detail)) in
        [0usize, 4, 5, 6].into_iter().map(|at| &set[at]).enumerate()
    {
        let value = InfoValue {
            detail: (*detail).to_owned(),
            ..InfoValue::text(*glyph, temperature)
        };
        let section = live_section(&scratch, Backdrop::Purple, &value);
        blit(&canvas, section, (24.0 + index as f64 * 264.0, 690.0));
    }
    canvas.save(&dir.join("weather.png"));
}

#[test]
fn on_device_sheet_when_explicitly_requested() {
    let Some(dir) = proposal_dir() else {
        return;
    };
    let scratch = Scratch::new();
    enum Item {
        Live(InfoValue),
        Action(Action),
    }
    let now_playing = InfoValue {
        detail: crate::info::wrap_words("Kaji Green", 14, 2),
        ..InfoValue::text(Glyph::Play, "Kling 4.5 Pro")
    };
    let items = vec![
        ("Volume", Item::Live(volume(false))),
        ("Volume, muted", Item::Live(volume(true))),
        (
            "Input volume",
            Item::Live(InfoSource::InputVolume.parse("Volume: 0.50").unwrap()),
        ),
        (
            "Microphone, muted",
            Item::Live(
                InfoSource::InputVolume
                    .parse("Volume: 0.50 [MUTED]")
                    .unwrap(),
            ),
        ),
        (
            "Audio device",
            Item::Live(
                InfoSource::AudioDevice
                    .parse(&inspect(
                        "GA106 High Definition Audio Controller Digital Stereo",
                    ))
                    .unwrap(),
            ),
        ),
        (
            "Input device",
            Item::Live(
                InfoSource::InputDevice
                    .parse(&inspect("RemoteSL + ZeroSL Analog Stereo"))
                    .unwrap(),
            ),
        ),
        ("Now playing", Item::Live(now_playing)),
        (
            "CPU",
            Item::Live(InfoValue::gauge(Glyph::Chip, 12, "12%".to_owned())),
        ),
        (
            "Timer",
            Item::Action(feature(FeatureAction::Timer { seconds: 30 })),
        ),
        (
            "Weather",
            Item::Live(InfoValue {
                detail: "Cloudy".into(),
                ..InfoValue::text(Glyph::Cloud, "32\u{b0}C")
            }),
        ),
        (
            "Monitor (OBS)",
            Item::Live(InfoValue::text(Glyph::ObsIdle, "--")),
        ),
        (
            "Media next",
            Item::Action(desktop(DesktopAction::Media(MediaCommand::Next))),
        ),
        (
            "Mouse scroll",
            Item::Action(desktop(DesktopAction::MouseScroll {
                direction: ScrollDirection::Down,
                ticks: 1,
            })),
        ),
        (
            "Go to page",
            Item::Action(Action::SwitchLayer("Studio".into())),
        ),
        (
            "Plugin action",
            Item::Action(feature(FeatureAction::Plugin(PluginBinding::new(
                "demo",
                "toggle-light",
                Settings::new(),
            )))),
        ),
    ];
    // A touch section of an item over `backdrop`.
    let section_of = |item: &Item, backdrop: Backdrop| match item {
        Item::Live(value) => live_section(&scratch, backdrop, value),
        Item::Action(action) => {
            let icon = BindingIcon::for_action(action);
            let caption = crate::binding_editor::action_caption(action, &Default::default());
            let image = compose_span_image_for(
                &crate::device_model::PLUS,
                SectionSpan::single(2),
                icon,
                &caption,
                false,
                false,
            )
            .unwrap();
            let section = Canvas::new(200, 100, (0.0, 0.0, 0.0));
            if let Some(surface) = backdrop.art(200, 100) {
                section
                    .cairo
                    .set_source_surface(&surface, 0.0, 0.0)
                    .unwrap();
                section.cairo.paint().unwrap();
            }
            section.picture(&image, (0.0, 0.0));
            section
        }
    };
    let (label, pair) = (130.0, 120.0 + 8.0 + 200.0 + 18.0);
    let width = (label + 3.0 * pair + 16.0) as i32;
    let row = 130.0;
    let height = (60.0 + items.len() as f64 * row + 10.0) as i32;
    let canvas = Canvas::new(width, height, (0.12, 0.13, 0.16));
    canvas.text(
        "Your setup as the real device shows it: keys 120 px and touch sections 200x100",
        (14.0, 8.0),
        f64::from(width) - 28.0,
        17.0,
        TEXT,
        true,
    );
    for (column, backdrop) in Backdrop::ALL.into_iter().enumerate() {
        canvas.text(
            backdrop.name(),
            (label + column as f64 * pair, 36.0),
            pair,
            14.0,
            MUTED,
            true,
        );
    }
    for (line, (name, item)) in items.iter().enumerate() {
        let y = 60.0 + line as f64 * row;
        canvas.text(name, (14.0, y + 48.0), label - 20.0, 15.0, TEXT, true);
        for (column, backdrop) in Backdrop::ALL.into_iter().enumerate() {
            let x = label + column as f64 * pair;
            // The key.
            let key_art = scratch.art(backdrop, 120, 120);
            canvas.rect((x, y, 120.0, 120.0), (0.0, 0.0, 0.0));
            let key = match item {
                Item::Live(value) => live_key(&scratch, backdrop, value),
                Item::Action(action) => {
                    let icon = BindingIcon::for_action(action);
                    let caption =
                        crate::binding_editor::action_caption(action, &Default::default());
                    compose_key_image_over_for(
                        &crate::device_model::PLUS,
                        icon,
                        &caption,
                        None,
                        key_art.as_deref(),
                    )
                    .unwrap()
                    .unwrap()
                }
            };
            canvas.picture(&key, (x, y));
            blit(&canvas, section_of(item, backdrop), (x + 128.0, y + 10.0));
        }
    }
    canvas.save(&dir.join("on-device.png"));
}
