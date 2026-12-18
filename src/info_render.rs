//! Draws a live information value (icon, bar and text) as a 120x120 key image,
//! a touch strip section, or an information window (the Stream Deck Neo's).
//! On keys and touch sections the icon sits in the same accent chip, on the
//! same grid, as a binding's icon (`binding_icons`), with the reading where a
//! binding's caption is.

use crate::{
    binding_icons::{self, BindingIcon},
    device_model::{DeviceModel, PLUS},
    image_output::{resize_background, ImageDimensions},
    info::{Glyph, InfoValue},
    layers::SectionSpan,
};
use gtk::{
    cairo::{self, Context},
    gdk_pixbuf::{Colorspace, Pixbuf},
    pango::{self, prelude::FontMapExt},
};
use std::{f64::consts::PI, path::Path, time::Duration};

#[cfg(test)]
pub(crate) mod fixtures;

type Color = (f64, f64, f64);

const SIZE: i32 = 120;
const WHITE: Color = (0.94, 0.95, 0.98);
const CYAN: Color = (0.40, 0.91, 0.98);
const AMBER: Color = (0.98, 0.80, 0.48);
const GREEN: Color = (0.49, 0.89, 0.70);
const RED: Color = (0.98, 0.44, 0.52);
const VIOLET: Color = (0.65, 0.55, 0.98);
const BLUE: Color = (0.40, 0.65, 0.98);
const CLOUD: Color = (0.69, 0.75, 0.88);
const GREY: Color = (0.45, 0.50, 0.62);
/// The media family accent of binding icons.
const MEDIA: Color = (0.73, 0.64, 0.96);

/// Compose one physical key image: the live picture drawn directly over the
/// key's own artwork (transparent without one), with no background of its own.
/// A reading with a glyph puts it in the chip an action key has, with the
/// value, bar and detail under it where an action's caption starts.
///
/// # Errors
/// Returns background decoding, cairo or surface allocation failures.
pub fn compose_info_image(value: &InfoValue, background: Option<&Path>) -> Result<Pixbuf, String> {
    compose_info_image_at(value, background, Duration::ZERO)
}

/// [`compose_info_image`] at `elapsed` into a scrolling title (see
/// [`marquee_offset`]); phase zero is the static first frame.
///
/// # Errors
/// Returns background decoding, cairo or surface allocation failures.
pub fn compose_info_image_at(
    value: &InfoValue,
    background: Option<&Path>,
    elapsed: Duration,
) -> Result<Pixbuf, String> {
    compose_info_image_for(&PLUS, value, background, elapsed)
}

/// [`compose_info_image_at`] for the key size of `model`.
///
/// # Errors
/// Returns background decoding, cairo or surface allocation failures.
pub fn compose_info_image_for(
    model: &DeviceModel,
    value: &InfoValue,
    background: Option<&Path>,
    elapsed: Duration,
) -> Result<Pixbuf, String> {
    let size = key_size(model);
    compose(value, size, size, background, Shape::Key, elapsed)
}

/// Compose the information window of `model` (the Stream Deck Neo's 248x58
/// window): the reading drawn directly over the window's own picture of the
/// page (transparent without one), its icon on the left and the value, bar
/// and detail beside it, like a touch section.
///
/// # Errors
/// A model without an information window, and background decoding, cairo or
/// surface allocation failures.
pub fn compose_window_image_for(
    model: &DeviceModel,
    value: &InfoValue,
    background: Option<&Path>,
    elapsed: Duration,
) -> Result<Pixbuf, String> {
    let (width, height) = window_size(model)?;
    compose(value, width, height, background, Shape::Window, elapsed)
}

/// [`marquee_extent_for`] in the information window of `model`; `None` also
/// for a model without one.
pub fn window_marquee_extent(model: &DeviceModel, value: &InfoValue) -> Option<(f64, f64)> {
    let (width, height) = window_size(model).ok()?;
    let headline = window_plan(value, width, height).headline?;
    Some((headline.scroll?, headline.rect.width))
}

fn window_size(model: &DeviceModel) -> Result<(i32, i32), String> {
    if !model.has_info_window() {
        return Err(format!("the {} has no information window", model.name));
    }
    let (width, height) = model.strip_px();
    Ok((
        i32::try_from(width).map_err(|error| error.to_string())?,
        i32::try_from(height).map_err(|error| error.to_string())?,
    ))
}

fn key_size(model: &DeviceModel) -> i32 {
    i32::try_from(model.key_px).unwrap_or(SIZE)
}

/// Compose one 200x100 touch-strip section of the Stream Deck +: the
/// section's own artwork (or transparency, so the strip shows) with the
/// icon's object where an action has it and the value, bar and detail in the
/// column of an action's caption, and nothing else (no tile or plate behind
/// them). `previous`/`next` keep the outer edge free for the page indicator
/// that paints over the section afterwards.
///
/// # Errors
/// Returns background decoding, cairo or surface allocation failures.
pub fn compose_zone_image(
    value: &InfoValue,
    background: Option<&Path>,
    previous: bool,
    next: bool,
) -> Result<Pixbuf, String> {
    compose_zone_image_at(value, background, previous, next, Duration::ZERO)
}

/// [`compose_zone_image`] at `elapsed` into a scrolling title.
///
/// # Errors
/// Returns background decoding, cairo or surface allocation failures.
pub fn compose_zone_image_at(
    value: &InfoValue,
    background: Option<&Path>,
    previous: bool,
    next: bool,
    elapsed: Duration,
) -> Result<Pixbuf, String> {
    compose_span_image_for(
        &PLUS,
        SectionSpan::single(1),
        value,
        background,
        (previous, next),
        elapsed,
    )
}

/// [`compose_zone_image_at`] for touch sections `span` of `model`: one
/// section, or a merged section drawn once at the width of the sections it
/// covers, its object and reading centered across it as one group.
///
/// # Errors
/// Sections the model lacks, and background decoding, cairo or surface
/// allocation failures.
pub fn compose_span_image_for(
    model: &DeviceModel,
    span: SectionSpan,
    value: &InfoValue,
    background: Option<&Path>,
    (previous, next): (bool, bool),
    elapsed: Duration,
) -> Result<Pixbuf, String> {
    let (width, height) = span_size(model, span).ok_or("unsupported artwork target")?;
    compose(
        value,
        width,
        height,
        background,
        Shape::Zone {
            previous,
            next,
            merged: span.is_merged(),
        },
        elapsed,
    )
}

/// The size of touch sections `span` of `model` in pixels; `None` for
/// sections the model lacks.
fn span_size(model: &DeviceModel, span: SectionSpan) -> Option<(i32, i32)> {
    match model.span_px(span.first, span.last) {
        (0, _) | (_, 0) => None,
        (width, height) => Some((i32::try_from(width).ok()?, i32::try_from(height).ok()?)),
    }
}

/// Pause before a long title starts scrolling, and again after every lap.
pub const MARQUEE_PAUSE: Duration = Duration::from_millis(1500);
/// Scrolling speed of a long title, in pixels per second.
pub const MARQUEE_SPEED: f64 = 30.0;
/// Space between the end of a scrolling title and its next repetition,
/// about 1.5 em at the title's floor size.
pub const MARQUEE_GAP: f64 = 28.0;
/// The smallest a Now playing title shrinks to before it scrolls instead.
const TITLE_FLOOR: f64 = 0.75;

/// How far a title `text_width` wide has scrolled left inside a column
/// `column_width` wide, `elapsed` after it started: still for
/// [`MARQUEE_PAUSE`], then [`MARQUEE_SPEED`] pixels per second until the
/// repetition that follows [`MARQUEE_GAP`] reaches the start, where it loops
/// seamlessly. A title that fits never moves.
pub fn marquee_offset(text_width: f64, column_width: f64, elapsed: Duration) -> f64 {
    if text_width <= column_width {
        return 0.0;
    }
    let travel = text_width + MARQUEE_GAP;
    let pause = MARQUEE_PAUSE.as_secs_f64();
    let lap = elapsed.as_secs_f64() % (pause + travel / MARQUEE_SPEED);
    ((lap - pause) * MARQUEE_SPEED).clamp(0.0, travel)
}

/// When `value`'s title scrolls on a key (`section` = `None`) or a touch
/// section with page indicators at `(previous, next)`: the title's width and
/// its column's width. Only a playing Now playing title that does not fit at
/// its floor size scrolls.
pub fn marquee_extent(value: &InfoValue, section: Option<(bool, bool)>) -> Option<(f64, f64)> {
    marquee_extent_for(&PLUS, value, section)
}

/// [`marquee_extent`] for the key size of `model`.
pub fn marquee_extent_for(
    model: &DeviceModel,
    value: &InfoValue,
    section: Option<(bool, bool)>,
) -> Option<(f64, f64)> {
    match section {
        None => {
            let headline = key_plan(value, key_size(model)).headline?;
            Some((headline.scroll?, headline.rect.width))
        }
        Some(edges) => marquee_extent_span_for(model, value, SectionSpan::single(1), edges),
    }
}

/// [`marquee_extent_for`] in touch sections `span` of `model` (a merged
/// section scrolls in its whole width) with page indicators at `edges`;
/// `None` also for sections the model lacks.
pub fn marquee_extent_span_for(
    model: &DeviceModel,
    value: &InfoValue,
    span: SectionSpan,
    (previous, next): (bool, bool),
) -> Option<(f64, f64)> {
    let area = span_size(model, span)?;
    let headline = section_plan(value, previous, next, span.is_merged(), area).headline?;
    Some((headline.scroll?, headline.rect.width))
}

/// Native-endian premultiplied ARGB pixels: the artwork, or transparent.
fn backdrop(width: i32, height: i32, source: Option<&Path>) -> Result<Vec<u8>, String> {
    let columns = usize::try_from(width).map_err(|error| error.to_string())?;
    let rows = usize::try_from(height).map_err(|error| error.to_string())?;
    let Some(source) = source else {
        return Ok(vec![0; columns * rows * 4]);
    };
    let image = resize_background(
        ImageDimensions {
            width: u32::try_from(width).map_err(|error| error.to_string())?,
            height: u32::try_from(height).map_err(|error| error.to_string())?,
        },
        source,
    )?;
    let bytes = image.read_pixel_bytes();
    let stride = usize::try_from(image.rowstride()).map_err(|error| error.to_string())?;
    let channels = image.n_channels() as usize;
    let mut canvas = Vec::with_capacity(columns * rows * 4);
    for y in 0..rows {
        for x in 0..columns {
            let offset = y * stride + x * channels;
            let alpha = if image.has_alpha() {
                bytes[offset + 3]
            } else {
                255
            };
            let premultiply = |channel| u32::from(bytes[offset + channel]) * u32::from(alpha) / 255;
            let pixel = u32::from(alpha) << 24
                | premultiply(0) << 16
                | premultiply(1) << 8
                | premultiply(2);
            canvas.extend_from_slice(&pixel.to_ne_bytes());
        }
    }
    Ok(canvas)
}

/// The kind of picture [`compose`] draws.
#[derive(Clone, Copy)]
enum Shape {
    /// A square key.
    Key,
    /// A touch section, with page indicators at its `(previous, next)`
    /// edges, and whether it is a merged section.
    Zone {
        previous: bool,
        next: bool,
        merged: bool,
    },
    /// An information window: short and wide.
    Window,
}

fn compose(
    value: &InfoValue,
    width: i32,
    height: i32,
    background: Option<&Path>,
    shape: Shape,
    elapsed: Duration,
) -> Result<Pixbuf, String> {
    let canvas = backdrop(width, height, background)?;
    let mut surface = cairo::ImageSurface::create_for_data(
        canvas,
        cairo::Format::ARgb32,
        width,
        height,
        width * 4,
    )
    .map_err(|error| error.to_string())?;
    {
        let cairo = Context::new(&surface).map_err(|error| error.to_string())?;
        match shape {
            Shape::Zone {
                previous,
                next,
                merged,
            } => {
                // Nothing is drawn behind the parts: the artwork or the strip
                // shows around them.
                let plan = section_plan(value, previous, next, merged, (width, height));
                draw_parts(&cairo, value, &plan, elapsed)
            }
            Shape::Key => draw_parts(&cairo, value, &key_plan(value, width), elapsed),
            Shape::Window => draw_parts(&cairo, value, &window_plan(value, width, height), elapsed),
        }
        .map_err(|error| error.to_string())?;
    }
    let data = surface.data().map_err(|error| error.to_string())?;
    let mut rgba = Vec::new();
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
        width,
        height,
        width * 4,
    ))
}

fn set(cairo: &Context, color: Color) {
    cairo.set_source_rgb(color.0, color.1, color.2);
}

fn accent(value: &InfoValue) -> Color {
    if value.inactive {
        return GREY;
    }
    let level = value.level.unwrap_or(0);
    let load = |calm: Color| match level {
        85.. => RED,
        70..=84 => AMBER,
        _ => calm,
    };
    match value.glyph {
        Glyph::None | Glyph::Timer => WHITE,
        Glyph::Speaker
        | Glyph::SpeakerMuted
        | Glyph::Headphones
        | Glyph::Microphone
        | Glyph::MicrophoneMuted => CYAN,
        Glyph::Sun | Glyph::PartlyCloudy | Glyph::Storm => AMBER,
        Glyph::Cloud | Glyph::Fog => CLOUD,
        Glyph::Rain => BLUE,
        Glyph::Snow => WHITE,
        Glyph::Chip | Glyph::Memory => load(VIOLET),
        Glyph::Thermometer => load(GREEN),
        Glyph::Record | Glyph::Live => RED,
        Glyph::ObsIdle | Glyph::MediaIdle => GREY,
        Glyph::Play | Glyph::Pause => MEDIA,
    }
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

fn make_layout(
    text: &str,
    size: f64,
    bold: bool,
    width: i32,
    alignment: pango::Alignment,
) -> pango::Layout {
    // PangoCairo's default font map is per-thread; no display or GTK init is used.
    let context = pangocairo::FontMap::default().create_context();
    let layout = pango::Layout::new(&context);
    let mut font = pango::FontDescription::new();
    font.set_family("Sans");
    if bold {
        font.set_weight(pango::Weight::Bold);
    }
    font.set_absolute_size(size * f64::from(pango::SCALE));
    layout.set_font_description(Some(&font));
    layout.set_text(text);
    layout.set_width(width * pango::SCALE);
    layout.set_alignment(alignment);
    layout.set_ellipsize(pango::EllipsizeMode::End);
    layout
}

/// The reading's icon from the binding icon vocabulary, in its accent color:
/// a realistic object from 24 px up, a duotone over the vocabulary's soft
/// shadow below, so it reads over any artwork. In a `chip` (`rect` is the
/// slot's box) it stands alone, with no plate, at the size and place an
/// action's object has; bare it fills `rect`. A muted speaker keeps a grey
/// speaker with a red cross, a muted microphone a grey microphone with a red
/// slash, both in the object's place (the realistic picture has the mark
/// drawn in; the line glyph is marked over here).
fn draw_icon(
    cairo: &Context,
    value: &InfoValue,
    rect: Rect,
    color: Color,
    chip: bool,
) -> Result<(), cairo::Error> {
    if let (Some(app), Glyph::Play | Glyph::Pause) = (&value.app_icon, value.glyph) {
        // The application's own picture takes the chip's place.
        return draw_app_icon(cairo, app, value, rect, color);
    }
    let Some(icon) = BindingIcon::for_glyph(value.glyph) else {
        return Ok(());
    };
    // Weather pictures keep the colours of the real thing whatever the
    // reading's accent is, so an unavailable reading dims them instead.
    let fade = if value.inactive && binding_icons::IconCategory::Weather == icon.category() {
        0.5
    } else {
        1.0
    };
    let ink = |color: Color| (color.0, color.1, color.2, fade);
    let rect = if chip {
        let chip = binding_icons::Chip {
            x: rect.x,
            y: rect.y,
            size: rect.width,
        };
        let (centre, side) = (chip.centre(), chip.glyph());
        Rect {
            x: centre.0 - side / 2.0,
            y: centre.1 - side / 2.0,
            width: side,
            height: side,
        }
    } else {
        rect
    };
    let center = (rect.x + rect.width / 2.0, rect.y + rect.height / 2.0);
    binding_icons::paint_outlined(cairo, icon, center, rect.width, ink(color))?;
    // A realistic object has its red cross or slash drawn in (a grey object,
    // a glossy red mark); only the line glyphs of small sizes are marked over.
    if binding_icons::paints_realistic(cairo, rect.width) {
        return Ok(());
    }
    // The overlays are placed by the glyph's drawn coordinates, which the
    // picture moves by this much to center the glyph's ink.
    let (shift_x, shift_y) = binding_icons::glyph_shift(icon);
    let unit = rect.width / 24.0;
    if value.glyph == Glyph::SpeakerMuted {
        // The cross sits right of the speaker (x > 2 on the 24-unit grid).
        cairo.save()?;
        cairo.rectangle(
            center.0 + unit * (2.0 + shift_x),
            rect.y,
            rect.width,
            rect.height,
        );
        cairo.clip();
        let result = binding_icons::paint(cairo, icon, center, rect.width, ink(RED));
        cairo.restore()?;
        result?;
    }
    if value.glyph == Glyph::MicrophoneMuted {
        // The slash runs from (-9.5, -9.5) to (9.5, 9.5) on the 24-unit grid;
        // a band two units wide around it repaints only the slash in red.
        let (x, y) = (center.0 + unit * shift_x, center.1 + unit * shift_y);
        cairo.save()?;
        cairo.move_to(x + unit * -12.0, y + unit * -10.0);
        cairo.line_to(x + unit * -10.0, y + unit * -12.0);
        cairo.line_to(x + unit * 12.0, y + unit * 10.0);
        cairo.line_to(x + unit * 10.0, y + unit * 12.0);
        cairo.close_path();
        cairo.clip();
        let result = binding_icons::paint(cairo, icon, center, rect.width, ink(RED));
        cairo.restore()?;
        result?;
    }
    Ok(())
}

/// Opacity of a paused application's icon.
const PAUSED_APP_ALPHA: f64 = 0.6;

/// The playing application's icon in full color, filling the icon slot
/// (dimmed while paused), with a round play or pause badge at its
/// bottom-right corner in the reading's accent.
fn draw_app_icon(
    cairo: &Context,
    app: &crate::info::AppIcon,
    value: &InfoValue,
    rect: Rect,
    color: Color,
) -> Result<(), cairo::Error> {
    let (width, height) = app.size();
    let image = cairo::ImageSurface::create_for_data(
        app.argb().to_vec(),
        cairo::Format::ARgb32,
        width,
        height,
        width * 4,
    )?;
    let scale = rect.width / f64::from(width.max(height));
    cairo.save()?;
    cairo.translate(
        rect.x + (rect.width - f64::from(width) * scale) / 2.0,
        rect.y + (rect.height - f64::from(height) * scale) / 2.0,
    );
    cairo.scale(scale, scale);
    cairo.set_source_surface(&image, 0.0, 0.0)?;
    cairo.source().set_filter(cairo::Filter::Good);
    let painted = if value.inactive {
        cairo.paint_with_alpha(PAUSED_APP_ALPHA)
    } else {
        cairo.paint()
    };
    cairo.restore()?;
    painted?;
    let radius = rect.width * 0.21;
    let center = (rect.right() - radius, rect.bottom() - radius);
    binding_icons::with_soft_shadow(cairo, radius / 10.0, |cairo| {
        cairo.new_sub_path();
        cairo.arc(center.0, center.1, radius, 0.0, 2.0 * PI);
        cairo.set_source_rgba(0.07, 0.08, 0.11, 0.92);
        cairo.fill()
    })?;
    let badge = if value.glyph == Glyph::Play {
        BindingIcon::Play
    } else {
        BindingIcon::Pause
    };
    binding_icons::paint(
        cairo,
        badge,
        center,
        radius * 1.5,
        (color.0, color.1, color.2, 1.0),
    )
}

/// Text over the soft shadow binding icons and captions use.
fn draw_text(
    cairo: &Context,
    layout: &pango::Layout,
    (x, y): (f64, f64),
    fill: Color,
) -> Result<(), cairo::Error> {
    binding_icons::with_soft_shadow(cairo, 1.0, |cairo| {
        cairo.move_to(x, y);
        set(cairo, fill);
        pangocairo::functions::show_layout(cairo, layout);
        Ok(())
    })
}

/// The room of one 200x100 section (see [`section_room`]).
#[cfg(test)]
const SECTION_ROOM: Rect = Rect {
    x: 3.5,
    y: 4.5,
    width: 193.0,
    height: 91.0,
};

/// The room live information is laid out in on a section, or merged section,
/// `width`x`height` pixels: inset 3.5 px at the sides and 4.5 px at the top
/// and bottom. (The section's old tile filled it; nothing is drawn there now,
/// but the grid stays what it was.)
fn section_room((width, height): (i32, i32)) -> Rect {
    Rect {
        x: 3.5,
        y: 4.5,
        width: f64::from(width) - 7.0,
        height: f64::from(height) - 9.0,
    }
}
/// Room kept at a section's outer edge for a page indicator chevron.
const CHEVRON_ROOM: f64 = 30.0;
/// Vertical space between stacked parts.
const GAP: f64 = 3.0;

/// A part's box in image pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Rect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

impl Rect {
    fn right(&self) -> f64 {
        self.x + self.width
    }

    fn bottom(&self) -> f64 {
        self.y + self.height
    }
}

/// One line of text and the box it is drawn in.
struct Text {
    layout: pango::Layout,
    rect: Rect,
    /// The full width of a title that scrolls instead of fitting its box.
    scroll: Option<f64>,
}

/// The text parts of a reading, stacked: its value, its bar and its detail
/// lines.
type Stack = (Option<Text>, Option<Rect>, Vec<Text>);

/// Where every part of a live information picture goes.
struct Plan {
    /// The icon's slot: its chip when `chip`, else the bare glyph's box.
    icon: Option<Rect>,
    /// Whether the icon sits in an accent chip, like a binding's icon on a key
    /// or touch section.
    chip: bool,
    /// How many pixels a unit of the plan is: keys are planned on the 120 px
    /// key's grid and drawn at the model's key size.
    scale: f64,
    headline: Option<Text>,
    bar: Option<Rect>,
    details: Vec<Text>,
}

impl Plan {
    /// A plan on a pixel grid whose icon, if it has one, is bare.
    fn plain(icon: Option<Rect>, (headline, bar, details): Stack) -> Self {
        Self {
            icon,
            chip: false,
            scale: 1.0,
            headline,
            bar,
            details,
        }
    }

    /// A plan whose icon sits in `chip`, as large as `scale` pixels a unit.
    fn chipped(chip: binding_icons::Chip, stack: Stack, scale: f64) -> Self {
        Self {
            chip: true,
            scale,
            ..Self::plain(
                Some(Rect {
                    x: chip.x,
                    y: chip.y,
                    width: chip.size,
                    height: chip.size,
                }),
                stack,
            )
        }
    }

    fn texts(&self) -> impl Iterator<Item = &Text> {
        self.headline.iter().chain(&self.details)
    }

    /// Move everything right by `dx`.
    fn shift_right(&mut self, dx: f64) {
        for text in self.headline.iter_mut().chain(&mut self.details) {
            text.rect.x += dx;
        }
        for rect in self.icon.iter_mut().chain(&mut self.bar) {
            rect.x += dx;
        }
    }

    /// How far the reading reaches right of `from`, `None` without any.
    fn reach(&self, from: f64) -> Option<f64> {
        let texts = self
            .texts()
            .map(|text| f64::from(text.layout.pixel_size().0).min(text.rect.width));
        let bar = self.bar.map(|bar| bar.right() - from);
        texts.chain(bar).reduce(f64::max)
    }

    #[cfg(test)]
    fn rects(&self) -> Vec<Rect> {
        self.icon
            .iter()
            .chain(&self.bar)
            .copied()
            .chain(self.texts().map(|text| text.rect))
            .collect()
    }
}

/// A one-line layout no wider than `width`: a long headline first shrinks
/// (down to 60%), then ellipsizes; it never wraps mid-word. With `snug`, text
/// that a whole pixel size leaves a hair too wide shrinks one pixel more
/// while it can, instead of ending in an ellipsis.
fn fitted_layout(
    text: &str,
    size: f64,
    bold: bool,
    (width, snug): (f64, bool),
    alignment: pango::Alignment,
) -> pango::Layout {
    let natural = make_layout(text, size, bold, -1, alignment);
    let natural_width = f64::from(natural.pixel_size().0);
    let least = (size * 0.6).floor();
    let mut fitted = if natural_width > width {
        (size * width / natural_width).max(size * 0.6).floor()
    } else {
        size
    };
    let mut layout = make_layout(text, fitted, bold, width.floor() as i32, alignment);
    while snug && layout.is_ellipsized() && fitted > least {
        fitted -= 1.0;
        layout = make_layout(text, fitted, bold, width.floor() as i32, alignment);
    }
    layout
}

/// The headline layout and, when it scrolls, its full width. A Now playing
/// title shrinks no lower than `floor` ([`Sizes::floor`]); past that a
/// playing title scrolls at the floor size and a paused one ellipsizes.
/// Other readings follow [`fitted_layout`].
fn headline_layout(
    value: &InfoValue,
    (size, floor): (f64, f64),
    (width, snug): (f64, bool),
    alignment: pango::Alignment,
) -> (pango::Layout, Option<f64>) {
    let text = &value.headline;
    if !matches!(value.glyph, Glyph::Play | Glyph::Pause) {
        return (
            fitted_layout(text, size, true, (width, snug), alignment),
            None,
        );
    }
    let natural = f64::from(make_layout(text, size, true, -1, alignment).pixel_size().0);
    let fitted = if natural > width {
        (size * width / natural).floor()
    } else {
        size
    };
    if fitted >= floor {
        return (
            make_layout(text, fitted, true, width.floor() as i32, alignment),
            None,
        );
    }
    if value.glyph == Glyph::Play && !value.inactive {
        let layout = make_layout(text, floor, true, -1, pango::Alignment::Left);
        let full = f64::from(layout.pixel_size().0);
        return (layout, Some(full));
    }
    (
        make_layout(text, floor, true, width.floor() as i32, alignment),
        None,
    )
}

/// The sizes of a reading's parts.
#[derive(Clone, Copy)]
struct Sizes {
    /// The value's, which shrinks to fit its column.
    headline: f64,
    /// A detail line's.
    detail: f64,
    /// The bar's height.
    bar: f64,
    /// The smallest a Now playing title shrinks to before it scrolls.
    floor: f64,
}

impl Sizes {
    /// Sizes whose title floor is [`TITLE_FLOOR`] of the headline's.
    fn new(headline: f64, detail: f64, bar: f64) -> Self {
        Self {
            headline,
            detail,
            bar,
            floor: (headline * TITLE_FLOOR).floor(),
        }
    }
}

/// The column a reading is stacked in.
#[derive(Clone, Copy)]
struct Column {
    x: f64,
    width: f64,
    top: f64,
    bottom: f64,
    alignment: pango::Alignment,
    /// Start at `top`, where a caption starts, instead of centering the stack
    /// between `top` and `bottom`.
    from_top: bool,
    /// Whether a detail line that is too wide first shrinks, as far as 60%,
    /// instead of ending in an ellipsis at its size.
    shrink_details: bool,
    /// Whether text shrinks that one pixel more when a whole pixel size leaves
    /// it a hair too wide (see [`fitted_layout`]).
    snug: bool,
}

/// [`stack`] in `(x, width)` between `(top, bottom)`, centered vertically,
/// with the sizes `(headline, detail, bar)`.
fn text_column(
    value: &InfoValue,
    (x, width): (f64, f64),
    (top, bottom): (f64, f64),
    (headline, detail, bar): (f64, f64, f64),
    alignment: pango::Alignment,
) -> Stack {
    let column = Column {
        x,
        width,
        top,
        bottom,
        alignment,
        from_top: false,
        shrink_details: true,
        snug: false,
    };
    stack(value, column, Sizes::new(headline, detail, bar))
}

/// Stack the value, bar and detail lines in one column, vertically centered
/// in its `top..bottom` (or starting at `top`); detail lines that do not fit
/// are left out.
fn stack(value: &InfoValue, column: Column, sizes: Sizes) -> Stack {
    let Column {
        x,
        width,
        top,
        bottom,
        alignment,
        ..
    } = column;
    let height_of = |layout: &pango::Layout| f64::from(layout.pixel_size().1);
    let headline = (!value.headline.is_empty()).then(|| {
        headline_layout(
            value,
            (sizes.headline, sizes.floor),
            (width, column.snug),
            alignment,
        )
    });
    let mut used = headline
        .as_ref()
        .map_or(0.0, |(layout, _)| height_of(layout));
    if value.level.is_some() {
        used += if headline.is_some() { GAP } else { 0.0 } + sizes.bar;
    }
    let mut details = Vec::new();
    for line in value.detail.lines().filter(|line| !line.is_empty()) {
        let layout = if column.shrink_details {
            fitted_layout(line, sizes.detail, false, (width, column.snug), alignment)
        } else {
            make_layout(line, sizes.detail, false, width.floor() as i32, alignment)
        };
        let extra = height_of(&layout) + if used > 0.0 { GAP } else { 0.0 };
        if used + extra > bottom - top {
            break;
        }
        used += extra;
        details.push(layout);
    }
    let mut y = if column.from_top {
        top
    } else {
        top + ((bottom - top - used) / 2.0).max(0.0)
    };
    let mut place = |height: f64| {
        let rect = Rect {
            x,
            y,
            width,
            height,
        };
        y += height + GAP;
        rect
    };
    let headline = headline.map(|(layout, scroll)| Text {
        rect: place(height_of(&layout)),
        layout,
        scroll,
    });
    let bar = value.level.map(|_| {
        let rect = place(sizes.bar);
        let inset = if alignment == pango::Alignment::Center {
            // A centered bar keeps a margin on both sides.
            8.0
        } else {
            1.0
        };
        Rect {
            x: rect.x + inset,
            width: (rect.width - 2.0 * inset).min(110.0),
            ..rect
        }
    });
    let details = details
        .into_iter()
        .map(|layout| Text {
            rect: place(height_of(&layout)),
            layout,
            scroll: None,
        })
        .collect();
    (headline, bar, details)
}

/// [`section_plan`] on one 200x100 section.
#[cfg(test)]
fn zone_plan(value: &InfoValue, previous: bool, next: bool) -> Plan {
    section_plan(value, previous, next, false, (200, 100))
}

/// Wide layout in the room of a section (or `merged` section) `area` pixels
/// wide and high: the icon's object where an action has it, on the same
/// grid, and the value, bar and detail stacked in the column of an action's
/// caption, centered on the object. A merged section centers object and
/// reading as one group, as actions do. Without an icon the text is centered
/// in the room.
fn section_plan(
    value: &InfoValue,
    previous: bool,
    next: bool,
    merged: bool,
    area: (i32, i32),
) -> Plan {
    let room = section_room(area);
    let left = room.x + if previous { CHEVRON_ROOM } else { 0.0 } + 6.0;
    let right = room.right() - if next { CHEVRON_ROOM } else { 0.0 } - 6.0;
    let vertical = (room.y + 5.0, room.bottom() - 5.0);
    if value.glyph == Glyph::None {
        let stack = text_column(
            value,
            (left, right - left),
            vertical,
            (40.0, 16.0, 10.0),
            pango::Alignment::Center,
        );
        return Plan::plain(None, stack);
    }
    let grid = binding_icons::SectionGrid::new(area, previous, next);
    let column = Column {
        x: grid.caption_x(grid.first),
        width: grid.column,
        top: vertical.0,
        bottom: vertical.1,
        alignment: pango::Alignment::Left,
        from_top: false,
        shrink_details: true,
        snug: true,
    };
    let stack = stack(value, column, Sizes::new(26.0, 13.0, 8.0));
    let mut plan = Plan::chipped(grid.chip(grid.first), stack, 1.0);
    if merged {
        let reach = plan.reach(column.x);
        plan.shift_right(grid.merged_x(reach) - grid.first);
    }
    plan
}

/// Space kept between an information window's edges and its reading.
const WINDOW_MARGIN: f64 = 6.0;

/// Short wide layout of an information window, the touch section's layout
/// fitted to the window's size: icon on the left; value, bar and detail
/// stacked beside it; without an icon the text is centered. Detail lines that
/// do not fit are left out.
fn window_plan(value: &InfoValue, width: i32, height: i32) -> Plan {
    let (width, height) = (f64::from(width), f64::from(height));
    let (left, right) = (WINDOW_MARGIN, width - WINDOW_MARGIN);
    let vertical = (3.0, height - 3.0);
    if value.glyph == Glyph::None {
        let stack = text_column(
            value,
            (left, right - left),
            vertical,
            (26.0, 12.0, 6.0),
            pango::Alignment::Center,
        );
        return Plan::plain(None, stack);
    }
    let size = (height - 16.0).clamp(16.0, 42.0);
    let icon = Rect {
        x: left + 2.0,
        y: height / 2.0 - size / 2.0,
        width: size,
        height: size,
    };
    let x = icon.right() + 10.0;
    let stack = text_column(
        value,
        (x, right - x),
        vertical,
        (22.0, 12.0, 6.0),
        pango::Alignment::Left,
    );
    Plan::plain(Some(icon), stack)
}

/// Square key layout: a reading with a glyph puts it in the chip an action's
/// icon has on a key, with the value, bar and detail starting where an
/// action's caption starts (see [`chip_key_plan`]); one without (the clock,
/// a countdown) stacks its text centered in the key.
fn key_plan(value: &InfoValue, side: i32) -> Plan {
    if matches!(value.glyph, Glyph::None | Glyph::Timer) {
        return plain_key_plan(value, side);
    }
    chip_key_plan(value, side)
}

/// The sizes a key's reading tries, largest first: the value and its bar, or
/// a title with a line of detail, fit the band under the chip.
const KEY_SIZES: [(f64, f64); 2] = [(24.0, 14.0), (20.0, 13.0)];
/// The smallest a Now playing title shrinks to on a key before it scrolls.
const KEY_TITLE_FLOOR: f64 = 18.0;
/// Room kept under a key's reading.
const KEY_BOTTOM_MARGIN: f64 = 4.0;

/// `value` with its detail held to `lines` lines: the lines past them are
/// folded into the last one, which then ends in an ellipsis instead of the
/// rest being lost silently.
fn folded(value: &InfoValue, lines: usize) -> InfoValue {
    let all: Vec<&str> = value
        .detail
        .lines()
        .filter(|line| !line.is_empty())
        .collect();
    if lines == 0 || all.len() <= lines {
        return value.clone();
    }
    let mut kept: Vec<String> = all[..lines - 1]
        .iter()
        .map(|line| (*line).to_owned())
        .collect();
    kept.push(all[lines - 1..].join(" "));
    InfoValue {
        detail: kept.join("\n"),
        ..value.clone()
    }
}

/// The key layout of a reading with a glyph, on the 120 px key's grid (drawn
/// at the model's key size): the glyph in the upper chip every action key
/// has, and the value, bar and detail centered across the key under it,
/// starting where an action's caption starts. The band holds the value and a
/// bar, or a title and a line or two of detail: a title and its detail try
/// the smaller sizes, and detail lines that still do not fit are folded into
/// the last one that does, ending in an ellipsis.
fn chip_key_plan(value: &InfoValue, side: i32) -> Plan {
    let (x, width) = binding_icons::KEY_CAPTION_COLUMN;
    let column = Column {
        x,
        width,
        top: binding_icons::KEY_CAPTION_TOP,
        bottom: binding_icons::KEY_SIDE - KEY_BOTTOM_MARGIN,
        alignment: pango::Alignment::Center,
        from_top: true,
        shrink_details: false,
        snug: true,
    };
    let lines = value.detail.lines().filter(|line| !line.is_empty()).count();
    let mut reading = (None, None, Vec::new());
    'fit: for (headline, detail) in KEY_SIZES {
        let sizes = Sizes {
            floor: KEY_TITLE_FLOOR,
            ..Sizes::new(headline, detail, 8.0)
        };
        for kept in (1..=lines.max(1)).rev() {
            reading = stack(&folded(value, kept), column, sizes);
            if reading.2.len() == lines.min(kept) {
                break 'fit;
            }
        }
    }
    let scale = f64::from(side) / binding_icons::KEY_SIDE;
    Plan::chipped(binding_icons::KEY_CHIP_UPPER, reading, scale)
}

/// Square key layout of a reading without a glyph: its text stacked and
/// centered, all inside the key.
fn plain_key_plan(value: &InfoValue, side: i32) -> Plan {
    const TOP: f64 = 4.0;
    let bottom = f64::from(side) - 4.0;
    let column = (4.0, f64::from(side) - 8.0);
    let caption_size = if value.glyph == Glyph::Timer {
        let floor = (36.0 * TITLE_FLOOR).floor();
        let fit = (column.1, false);
        let (digits, _) = headline_layout(value, (36.0, floor), fit, pango::Alignment::Center);
        let fitted_size = digits.font_description().map_or(36.0, |font| {
            f64::from(font.size()) / f64::from(pango::SCALE)
        });
        fitted_size * 0.6
    } else {
        16.0
    };
    let (mut headline, bar, mut details) = text_column(
        value,
        column,
        (TOP, bottom),
        (36.0, caption_size, 10.0),
        pango::Alignment::Center,
    );
    if value.glyph == Glyph::Timer {
        if let (Some(headline), Some(caption)) = (headline.as_mut(), details.first_mut()) {
            // Keep the centered stack, with the small units caption above
            // the large digits instead of the normal reading's detail below.
            let top = headline.rect.y;
            headline.rect.y = top + caption.rect.height + GAP;
            caption.rect.y = top;
        }
    }
    Plan::plain(None, (headline, bar, details))
}

fn draw_parts(
    cairo: &Context,
    value: &InfoValue,
    plan: &Plan,
    elapsed: Duration,
) -> Result<(), cairo::Error> {
    let color = accent(value);
    if (plan.scale - 1.0).abs() > f64::EPSILON {
        cairo.scale(plan.scale, plan.scale);
    }
    if let Some(icon) = plan.icon {
        draw_icon(cairo, value, icon, color, plan.chip)?;
    }
    let fill = if value.inactive { GREY } else { WHITE };
    if let Some(bar) = plan.bar {
        draw_bar(
            cairo,
            value.level.unwrap_or(0),
            color,
            (bar.x, bar.y, bar.width, bar.height),
        )?;
    }
    for text in plan.texts() {
        match text.scroll {
            Some(full) => draw_marquee(cairo, text, full, elapsed, fill)?,
            None => draw_text(cairo, &text.layout, (text.rect.x, text.rect.y), fill)?,
        }
    }
    Ok(())
}

/// A scrolling title, clipped to its column (the shadow may spill a little
/// above and below, never sideways into the icon or the chevron room).
fn draw_marquee(
    cairo: &Context,
    text: &Text,
    full: f64,
    elapsed: Duration,
    fill: Color,
) -> Result<(), cairo::Error> {
    let rect = text.rect;
    let offset = marquee_offset(full, rect.width, elapsed).round();
    cairo.save()?;
    cairo.rectangle(rect.x, rect.y - 4.0, rect.width, rect.height + 8.0);
    cairo.clip();
    let result = [0.0, full + MARQUEE_GAP]
        .iter()
        .try_for_each(|lap| draw_text(cairo, &text.layout, (rect.x - offset + lap, rect.y), fill));
    cairo.restore()?;
    result
}

/// A translucent dark track keeps the proportion readable over any artwork.
fn draw_bar(
    cairo: &Context,
    level: u8,
    color: Color,
    (x, y, width, height): (f64, f64, f64, f64),
) -> Result<(), cairo::Error> {
    rounded(cairo, x, y, width, height, height / 2.0);
    cairo.set_source_rgba(0.0, 0.0, 0.0, 0.55);
    cairo.fill_preserve()?;
    cairo.set_source_rgba(0.0, 0.0, 0.0, 0.9);
    cairo.set_line_width(2.0);
    cairo.stroke()?;
    if level > 0 {
        cairo.save()?;
        rounded(cairo, x, y, width, height, height / 2.0);
        cairo.clip();
        set(cairo, color);
        cairo.rectangle(x, y, width * f64::from(level.min(100)) / 100.0, height);
        cairo.fill()?;
        cairo.restore()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::info::{parse_volume, InfoSource};

    #[test]
    fn timer_caption_is_smaller_and_above_the_large_time_without_clipping() {
        for (time, units) in [
            ("02:00", "hh:mm"),
            ("01:00", "hh:mm"),
            ("59:59", "mm:ss"),
            ("00:45", "mm:ss"),
            ("00:01", "mm:ss"),
        ] {
            let value = InfoValue {
                detail: units.into(),
                ..InfoValue::text(Glyph::Timer, time)
            };
            let plan = key_plan(&value, SIZE);
            let headline = plan.headline.as_ref().unwrap();
            let caption = &plan.details[0];
            assert!(
                caption.rect.bottom() <= headline.rect.y,
                "the units caption must be above the time"
            );
            let size = |text: &Text| text.layout.font_description().unwrap().size();
            let ratio = f64::from(size(caption)) / f64::from(size(headline));
            assert!((ratio - 0.6).abs() < 0.01, "caption/digits ratio: {ratio}");
            assert!(plan.icon.is_none(), "keep room for large digits");
            assert_eq!(caption.layout.text(), units);
            assert_eq!(headline.layout.text(), time);
            for text in plan.texts() {
                assert!(!text.layout.is_ellipsized(), "do not shorten time or units");
                assert!(text.rect.x >= 0.0 && text.rect.right() <= f64::from(SIZE));
                assert!(text.rect.y >= 0.0 && text.rect.bottom() <= f64::from(SIZE));
                assert!(f64::from(text.layout.pixel_size().0) <= text.rect.width + 1.0);
            }
            let image = compose_info_image(&value, None).unwrap();
            assert_eq!((image.width(), image.height()), (120, 120));
        }
    }

    #[test]
    fn plain_clock_keeps_its_small_date_below_the_time() {
        let value = InfoValue {
            detail: "Fri 16 Oct".into(),
            ..InfoValue::text(Glyph::None, "10:24")
        };
        let plan = key_plan(&value, SIZE);
        assert!(plan.headline.as_ref().unwrap().rect.bottom() <= plan.details[0].rect.y);
        assert!(plan.icon.is_none());
        assert_eq!(plan.details[0].layout.text(), "Fri 16 Oct");
    }

    fn pixel(image: &Pixbuf, x: usize, y: usize) -> [u8; 3] {
        let bytes = image.read_pixel_bytes();
        let stride = usize::try_from(image.rowstride()).unwrap();
        let at = y * stride + x * image.n_channels() as usize;
        [bytes[at], bytes[at + 1], bytes[at + 2]]
    }

    fn near(actual: [u8; 3], expected: Color) -> bool {
        actual
            .into_iter()
            .zip([expected.0, expected.1, expected.2])
            .all(|(actual, expected)| (f64::from(actual) - expected * 255.0).abs() <= 6.0)
    }

    fn volume(text: &str) -> InfoValue {
        parse_volume(text).unwrap()
    }

    /// The box a reading's glyph is drawn in inside its chip: the share of the
    /// chip an action's glyph has.
    fn glyph_in(chip: Rect) -> Rect {
        let chip = binding_icons::Chip {
            x: chip.x,
            y: chip.y,
            size: chip.width,
        };
        let (centre, side) = (chip.centre(), chip.glyph());
        Rect {
            x: centre.0 - side / 2.0,
            y: centre.1 - side / 2.0,
            width: side,
            height: side,
        }
    }

    /// A point a quarter and three quarters along the key's bar.
    fn bar_points(value: &InfoValue) -> ((usize, usize), (usize, usize)) {
        let bar = key_plan(value, SIZE).bar.unwrap();
        let y = (bar.y + bar.height / 2.0) as usize;
        let at = |share: f64| (bar.x + bar.width * share) as usize;
        ((at(0.25), y), (at(0.75), y))
    }

    #[test]
    fn bar_fill_follows_the_level_over_a_translucent_track() {
        let value = volume("Volume: 0.50");
        let ((low, y), (high, _)) = bar_points(&value);
        let half = compose_info_image(&value, None).unwrap();
        assert!(near(pixel(&half, low, y), CYAN), "filled part");
        assert!(near(pixel(&half, high, y), (0.0, 0.0, 0.0)), "empty part");
        let empty = compose_info_image(&volume("Volume: 0.00"), None).unwrap();
        assert!(near(pixel(&empty, low, y), (0.0, 0.0, 0.0)));
        let full = compose_info_image(&volume("Volume: 1.00"), None).unwrap();
        assert!(near(pixel(&full, high, y), CYAN));
    }

    #[test]
    fn muted_speaker_gets_a_red_cross_and_a_grey_bar() {
        let value = volume("Volume: 0.50 [MUTED]");
        let muted = compose_info_image(&value, None).unwrap();
        let icon = glyph_in(key_plan(&value, SIZE).icon.unwrap());
        // A point of the glyph by its drawn coordinates on the 24-unit grid,
        // which the picture moves to center the object's ink.
        let (shift_x, shift_y) = binding_icons::realistic_glyph_shift(BindingIcon::Mute);
        let at = |x: f64, y: f64| {
            pixel(
                &muted,
                (icon.x + icon.width * (0.5 + (x + shift_x) / 24.0)) as usize,
                (icon.y + icon.height * (0.5 + (y + shift_y) / 24.0)) as usize,
            )
        };
        // The whole cross is red (glossy, so lighter and darker reds), its
        // centre and both strokes near their ends: it is centred at
        // (7.6, 0) with arms 3.6 units either way.
        for (x, y) in [
            (7.6, 0.0),
            (5.2, -2.4),
            (10.0, 2.4),
            (5.2, 2.4),
            (10.0, -2.4),
        ] {
            let [red, green, _] = at(x, y);
            assert!(
                red > 130 && red > green + 70,
                "cross at ({x}, {y}) is red: {red},{green}"
            );
        }
        // The speaker keeps its grey: its cabinet is neither red nor cyan.
        let [red, green, blue] = at(-8.0, 0.0);
        assert!(
            green > 100 && red.abs_diff(green) < 40 && green.abs_diff(blue) < 40,
            "speaker stays grey: {red},{green},{blue}"
        );
        let ((low, y), _) = bar_points(&value);
        assert!(near(pixel(&muted, low, y), GREY));
        let on = compose_info_image(&volume("Volume: 0.50"), None).unwrap();
        assert_ne!(muted.read_pixel_bytes(), on.read_pixel_bytes());
    }

    #[test]
    fn muted_microphone_gets_a_red_slash_over_a_grey_microphone() {
        use crate::info::InfoSource;
        let value = InfoSource::InputVolume
            .parse("Volume: 0.50 [MUTED]")
            .unwrap();
        let muted = compose_info_image(&value, None).unwrap();
        let icon = glyph_in(key_plan(&value, SIZE).icon.unwrap());
        let (shift_x, shift_y) = binding_icons::realistic_glyph_shift(BindingIcon::MicrophoneMute);
        let at = |x: f64, y: f64| {
            pixel(
                &muted,
                (icon.x + icon.width * (0.5 + (x + shift_x) / 24.0)) as usize,
                (icon.y + icon.height * (0.5 + (y + shift_y) / 24.0)) as usize,
            )
        };
        // The slash runs from (-8.2, -9.2) to (8.2, 9.4).
        for (x, y) in [(6.0, 6.0), (-6.0, -6.0), (0.0, 0.1)] {
            let [red, green, _] = at(x, y);
            assert!(
                red > 100 && red > green + 70,
                "slash at ({x}, {y}) is red: {red},{green}"
            );
        }
        // The capsule beside the slash stays grey, not red or cyan.
        let [red, green, blue] = at(3.0, -6.0);
        assert!(
            green > 40 && red.abs_diff(green) < 45 && green.abs_diff(blue) < 45,
            "microphone stays grey: {red},{green},{blue}"
        );
        let ((low, y), _) = bar_points(&value);
        assert!(near(pixel(&muted, low, y), GREY));
        // Unmuted, it is a microphone, not the speaker the output volume shows.
        let mic = InfoSource::InputVolume.parse("Volume: 0.50").unwrap();
        let speaker = InfoSource::Volume.parse("Volume: 0.50").unwrap();
        assert_ne!(
            compose_info_image(&mic, None).unwrap().read_pixel_bytes(),
            compose_info_image(&speaker, None)
                .unwrap()
                .read_pixel_bytes()
        );
    }

    #[test]
    fn the_picture_has_no_background_of_its_own() {
        let root = std::env::temp_dir().join(format!("sdeck-render-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let artwork = root.join("artwork.png");
        let blue = Pixbuf::new(Colorspace::Rgb, false, 8, 120, 120).unwrap();
        blue.fill(0x1e5ac8ff);
        blue.savev(&artwork, "png", &[]).unwrap();
        let value = volume("Volume: 0.50");

        let over_artwork = compose_info_image(&value, Some(&artwork)).unwrap();
        let blank = compose_info_image(&value, None).unwrap();

        let background = (30.0 / 255.0, 90.0 / 255.0, 200.0 / 255.0);
        assert!(
            near(pixel(&over_artwork, 2, 2), background),
            "artwork shows through"
        );
        assert!(blank.has_alpha(), "the preview must retain transparency");
        let bytes = blank.read_pixel_bytes();
        let corner = 2 * blank.rowstride() as usize + 2 * 4 + 3;
        assert_eq!(bytes[corner], 0, "no opaque rectangle behind the binding");
        // The empty part of the bar is translucent: it darkens, not replaces, the artwork.
        let (_, (high, y)) = bar_points(&value);
        let track = pixel(&over_artwork, high, y);
        assert!(track[2] > 60 && track[2] < 120, "{track:?}");
        let translucent = Pixbuf::new(Colorspace::Rgb, true, 8, 120, 120).unwrap();
        translucent.fill(0x1e5ac880);
        translucent.savev(&artwork, "png", &[]).unwrap();
        let image = compose_info_image(&value, Some(&artwork)).unwrap();
        assert!(near(pixel(&image, 2, 2), background));
        assert_eq!(
            image.read_pixel_bytes()[corner],
            128,
            "PNG alpha must survive"
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    fn rgba(image: &Pixbuf, x: usize, y: usize) -> [u8; 4] {
        let bytes = image.read_pixel_bytes();
        let at = y * usize::try_from(image.rowstride()).unwrap() + x * 4;
        [bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]
    }

    fn samples() -> Vec<InfoValue> {
        let detailed = |glyph, level, headline: &str, detail: &str| InfoValue {
            glyph,
            level,
            detail: detail.into(),
            ..InfoValue::text(glyph, headline)
        };
        vec![
            detailed(Glyph::Sun, None, "22\u{b0}C", "Clear"),
            detailed(Glyph::Chip, Some(38), "38%", "CPU"),
            detailed(Glyph::Memory, Some(41), "6.4 GiB", "Memory"),
            detailed(Glyph::Thermometer, Some(47), "47\u{b0}C", "Temperature"),
            detailed(Glyph::Speaker, Some(42), "42%", "Volume"),
            detailed(
                Glyph::Speaker,
                None,
                "Speakers",
                "Family 17h/19h\nHD Audio\nController\u{2026}",
            ),
            detailed(Glyph::None, None, "10:24", "Fri 16 Oct"),
            detailed(Glyph::Record, None, "REC LIVE", "Main scene"),
            detailed(Glyph::Rain, None, "--", "set a location"),
            detailed(Glyph::Play, None, "So What", "Miles Davis"),
            InfoValue {
                inactive: true,
                ..detailed(Glyph::Pause, None, "Naima", "John Coltrane")
            },
            crate::info::format_now_playing(None),
        ]
    }

    /// How many opaque pixels of `image` inside `slot` are the lavender of
    /// the media family (blue over red over green, however lit or shaded) and
    /// how many are grey (bright enough not to be the dark chip plate, with
    /// no hue); text and the rest of the picture are left out.
    fn media_and_grey(image: &Pixbuf, slot: Rect) -> (usize, usize) {
        let (mut media, mut grey) = (0, 0);
        for y in slot.y as usize..slot.bottom() as usize {
            for x in slot.x as usize..slot.right() as usize {
                let [red, green, blue, alpha] = rgba(image, x, y);
                if alpha < 200 {
                    continue;
                }
                let (red, green, blue) = (i32::from(red), i32::from(green), i32::from(blue));
                if blue > green + 25 && red > green + 8 && blue > red {
                    media += 1;
                } else if red.max(green).max(blue) > 90
                    && red.max(green).max(blue) - red.min(green).min(blue) < 40
                {
                    grey += 1;
                }
            }
        }
        (media, grey)
    }

    #[test]
    fn now_playing_states_render_on_keys_and_sections() {
        let all = samples();
        let [playing, paused, idle] = &all[all.len() - 3..] else {
            unreachable!()
        };
        for value in [playing, paused, idle] {
            let key = compose_info_image(value, None).unwrap();
            let section = compose_zone_image(value, None, false, false).unwrap();
            // Playing is the media violet (a lit, shaded object, with only
            // its highlights near white); paused and idle icons are grey.
            let (key_media, key_grey) = media_and_grey(&key, key_plan(value, SIZE).icon.unwrap());
            let (zone_media, zone_grey) =
                media_and_grey(&section, zone_plan(value, false, false).icon.unwrap());
            let (violet, grey) = (key_media + zone_media, key_grey + zone_grey);
            if value.glyph == Glyph::Play {
                assert!(
                    violet > 300 && violet > 4 * grey,
                    "{value:?}: {violet} {grey}"
                );
            } else {
                assert!(violet == 0 && grey > 100, "{value:?}: {violet} {grey}");
            }
            // Every state keeps its icon and text inside the key.
            let plan = key_plan(value, SIZE);
            assert!(plan.icon.is_some(), "{value:?} draws its icon");
            assert_eq!(plan.headline.is_some(), !value.headline.is_empty());
            for text in plan.texts() {
                assert!(f64::from(text.layout.pixel_size().0) <= text.rect.width + 0.5);
            }
        }
        // A long playing title scrolls instead of shrinking below the floor.
        let long = InfoValue {
            headline: "Bohemian Rhapsody (Remastered 2011)".into(),
            ..playing.clone()
        };
        for plan in [key_plan(&long, SIZE), zone_plan(&long, false, true)] {
            assert!(
                plan.headline.unwrap().scroll.is_some(),
                "long titles scroll"
            );
        }
        // Nothing playing shows its whole caption on keys and sections.
        assert_eq!(key_plan(idle, SIZE).details.len(), 2);
        assert_eq!(zone_plan(idle, true, true).details.len(), 2);
        assert!(key_plan(idle, SIZE)
            .details
            .iter()
            .all(|detail| !detail.layout.is_ellipsized()));
    }

    fn long_title(glyph: Glyph, inactive: bool) -> InfoValue {
        InfoValue {
            detail: "Queen".into(),
            inactive,
            ..InfoValue::text(glyph, "Bohemian Rhapsody (Remastered 2011)")
        }
    }

    #[test]
    fn marquee_pauses_then_scrolls_at_its_speed_and_loops_seamlessly() {
        let ms = Duration::from_millis;
        assert_eq!(marquee_offset(80.0, 100.0, ms(5_000)), 0.0, "fits: still");
        assert_eq!(marquee_offset(200.0, 100.0, ms(0)), 0.0);
        assert_eq!(marquee_offset(200.0, 100.0, ms(1_499)), 0.0, "paused");
        let scrolled = marquee_offset(200.0, 100.0, ms(2_500));
        assert!((scrolled - MARQUEE_SPEED).abs() < 1e-6, "{scrolled}");
        // One lap = pause + (text + gap) / speed; then it starts over.
        let travel = 200.0 + MARQUEE_GAP;
        let lap = MARQUEE_PAUSE.as_secs_f64() + travel / MARQUEE_SPEED;
        let before = marquee_offset(200.0, 100.0, Duration::from_secs_f64(lap - 0.01));
        assert!(
            travel - before < 0.5,
            "the repetition reaches the start: {before}"
        );
        assert_eq!(
            marquee_offset(200.0, 100.0, Duration::from_secs_f64(lap + 0.5)),
            0.0,
            "the next lap pauses again"
        );
    }

    #[test]
    fn only_long_playing_titles_scroll_and_paused_ones_ellipsize() {
        let short = InfoValue {
            detail: "Miles Davis".into(),
            ..InfoValue::text(Glyph::Play, "So What")
        };
        assert_eq!(marquee_extent(&short, None), None);
        assert_eq!(marquee_extent(&short, Some((false, false))), None);
        let playing = long_title(Glyph::Play, false);
        let (full, column) = marquee_extent(&playing, None).unwrap();
        assert!(full > column, "{full} > {column}");
        // On keys the title scrolls at the readable 18px floor.
        let headline = key_plan(&playing, SIZE).headline.unwrap();
        let size =
            f64::from(headline.layout.font_description().unwrap().size()) / f64::from(pango::SCALE);
        assert!((size - 18.0).abs() < 0.01, "{size}");
        // A section's column stops before the chevron room.
        let (_, open) = marquee_extent(&playing, Some((false, false))).unwrap();
        let (_, indicated) = marquee_extent(&playing, Some((false, true))).unwrap();
        assert!(indicated < open, "{indicated} vs {open}");
        // Paused: static, at the floor size, ellipsized inside its column.
        let paused = long_title(Glyph::Pause, true);
        assert_eq!(marquee_extent(&paused, None), None);
        assert_eq!(marquee_extent(&paused, Some((true, true))), None);
        let headline = key_plan(&paused, SIZE).headline.unwrap();
        assert!(headline.layout.is_ellipsized());
        assert!(f64::from(headline.layout.pixel_size().0) <= headline.rect.width + 0.5);
        // Other readings keep the existing shrink-then-ellipsize rule.
        let other = InfoValue::text(Glyph::Record, "A very long recording headline");
        assert_eq!(marquee_extent(&other, None), None);
    }

    fn red_app() -> crate::info::AppIcon {
        let image = Pixbuf::new(Colorspace::Rgb, true, 8, 64, 64).unwrap();
        image.fill(0xff0000ff);
        crate::info::AppIcon::from_pixbuf(&image, Path::new("/fixture/red.png")).unwrap()
    }

    #[test]
    fn an_application_icon_replaces_the_glyph_with_a_status_badge() {
        let short = |glyph, inactive| InfoValue {
            detail: "Miles Davis".into(),
            inactive,
            app_icon: Some(red_app()),
            ..InfoValue::text(glyph, "So What")
        };
        let red = |p: [u8; 4]| p[0] > 230 && p[1] < 30 && p[2] < 30;
        for (playing, paused, plan, image) in [
            (
                compose_info_image(&short(Glyph::Play, false), None).unwrap(),
                compose_info_image(&short(Glyph::Pause, true), None).unwrap(),
                key_plan(&short(Glyph::Play, false), SIZE),
                compose_info_image(
                    &InfoValue {
                        app_icon: None,
                        ..short(Glyph::Play, false)
                    },
                    None,
                )
                .unwrap(),
            ),
            (
                compose_zone_image(&short(Glyph::Play, false), None, false, true).unwrap(),
                compose_zone_image(&short(Glyph::Pause, true), None, false, true).unwrap(),
                zone_plan(&short(Glyph::Play, false), false, true),
                compose_zone_image(
                    &InfoValue {
                        app_icon: None,
                        ..short(Glyph::Play, false)
                    },
                    None,
                    false,
                    true,
                )
                .unwrap(),
            ),
        ] {
            let slot = plan.icon.unwrap();
            // The icon fills its slot in full color; the top-left stays clear of the badge.
            let inside = rgba(&playing, (slot.x + 6.0) as usize, (slot.y + 6.0) as usize);
            assert!(red(inside) && inside[3] == 255, "{inside:?}");
            // Paused dims the icon.
            let dim = rgba(&paused, (slot.x + 6.0) as usize, (slot.y + 6.0) as usize);
            assert!(red(dim) && dim[3] > 120 && dim[3] < 190, "{dim:?}");
            // The badge sits at the slot's bottom-right: violet play, grey pause.
            let corner = |image: &Pixbuf, color: Color| {
                let mut count = 0;
                for y in (slot.y + slot.height / 2.0) as usize..slot.bottom() as usize {
                    for x in (slot.x + slot.width / 2.0) as usize..slot.right() as usize {
                        let p = rgba(image, x, y);
                        // Antialiased thin strokes: compare loosely.
                        let close = [p[0], p[1], p[2]]
                            .into_iter()
                            .zip([color.0, color.1, color.2])
                            .all(|(actual, wanted)| {
                                (f64::from(actual) - wanted * 255.0).abs() < 30.0
                            });
                        count += usize::from(p[3] > 200 && close);
                    }
                }
                count
            };
            assert!(corner(&playing, MEDIA) > 10, "play badge");
            assert_eq!(corner(&paused, MEDIA), 0);
            assert!(corner(&paused, GREY) > 10, "pause badge");
            // Without an icon, the glyph is drawn as before: a lavender object.
            assert!(media_and_grey(&image, slot).0 > 100);
            assert!(!red(rgba(
                &image,
                (slot.x + 6.0) as usize,
                (slot.y + 6.0) as usize
            )));
        }
        // Nothing playing never shows an application icon.
        let idle = InfoValue {
            app_icon: Some(red_app()),
            ..crate::info::format_now_playing(None)
        };
        assert_eq!(
            compose_info_image(&idle, None).unwrap().read_pixel_bytes(),
            compose_info_image(&crate::info::format_now_playing(None), None)
                .unwrap()
                .read_pixel_bytes()
        );
    }

    #[test]
    fn marquee_frames_differ_only_inside_the_title_column() {
        let playing = long_title(Glyph::Play, false);
        let later = Duration::from_secs(3);
        let cases = [
            (
                compose_info_image_at(&playing, None, Duration::ZERO).unwrap(),
                compose_info_image_at(&playing, None, later).unwrap(),
                key_plan(&playing, SIZE),
            ),
            (
                compose_zone_image_at(&playing, None, false, true, Duration::ZERO).unwrap(),
                compose_zone_image_at(&playing, None, false, true, later).unwrap(),
                zone_plan(&playing, false, true),
            ),
        ];
        for (first, second, plan) in cases {
            let rect = plan.headline.unwrap().rect;
            let mut changed = 0;
            for y in 0..first.height() as usize {
                for x in 0..first.width() as usize {
                    if rgba(&first, x, y) != rgba(&second, x, y) {
                        changed += 1;
                        let (x, y) = (x as f64, y as f64);
                        assert!(
                            x >= rect.x - 0.5
                                && x <= rect.right() + 0.5
                                && y >= rect.y - 4.5
                                && y <= rect.bottom() + 4.5,
                            "pixel {x},{y} outside {rect:?} changed"
                        );
                    }
                }
            }
            assert!(changed > 50, "the title moved: {changed}");
        }
        // Paused titles and short titles render the same at any phase.
        for value in [long_title(Glyph::Pause, true), samples()[9].clone()] {
            assert_eq!(
                compose_info_image_at(&value, None, Duration::ZERO)
                    .unwrap()
                    .read_pixel_bytes(),
                compose_info_image_at(&value, None, later)
                    .unwrap()
                    .read_pixel_bytes()
            );
        }
    }

    #[test]
    fn touch_sections_show_live_information_with_no_tile_behind_it() {
        let weather = &samples()[0];
        let image = compose_zone_image(weather, None, false, false).unwrap();
        // The section's old graphite tile is gone: the strip shows wherever
        // the object and the text are not (the tile covered (100, 92) and the
        // corners' inset, none of which holds anything).
        for (x, y) in [(100, 92), (100, 8), (190, 50), (0, 0), (199, 99), (6, 6)] {
            assert_eq!(rgba(&image, x, y)[3], 0, "({x}, {y}) is clear");
        }
        // The reading itself is drawn.
        assert!((0..200).any(|x| (0..100).any(|y| rgba(&image, x, y)[3] > 200)));
    }

    #[test]
    fn section_parts_stay_in_the_room_and_out_of_the_chevron_room() {
        for value in samples() {
            for (previous, next) in [(false, false), (true, false), (false, true), (true, true)] {
                let plan = zone_plan(&value, previous, next);
                let left = SECTION_ROOM.x + if previous { CHEVRON_ROOM } else { 0.0 };
                let right = SECTION_ROOM.right() - if next { CHEVRON_ROOM } else { 0.0 };
                assert_eq!(plan.headline.is_some(), !value.headline.is_empty());
                assert_eq!(plan.bar.is_some(), value.level.is_some());
                for rect in plan.rects() {
                    assert!(
                        rect.x >= left
                            && rect.right() <= right
                            && rect.y >= SECTION_ROOM.y
                            && rect.bottom() <= SECTION_ROOM.bottom(),
                        "{value:?} ({previous}, {next}): {rect:?} leaves the room"
                    );
                }
                // A scrolling title is clipped to its column instead.
                for text in plan.texts().filter(|text| text.scroll.is_none()) {
                    assert!(
                        f64::from(text.layout.pixel_size().0) <= text.rect.width + 0.5,
                        "{value:?}: text wider than its column"
                    );
                }
                if let (Some(icon), Some(headline)) = (plan.icon, &plan.headline) {
                    assert!(icon.right() < headline.rect.x, "icon left of the value");
                }
            }
        }
        let indicated = compose_zone_image(&samples()[1], None, true, true).unwrap();
        for y in 30..70 {
            for x in (0..32).chain(168..200) {
                let [red, green, _, alpha] = rgba(&indicated, x, y);
                assert!(
                    !(alpha > 200 && red > 200 && green > 200),
                    "chevron room stays clear at {x},{y}"
                );
            }
        }
    }

    #[test]
    fn key_parts_are_fully_visible_and_readable_at_preview_size() {
        let size_of = |text: &Text| {
            f64::from(text.layout.font_description().unwrap().size()) / f64::from(pango::SCALE)
        };
        for value in samples() {
            let plan = key_plan(&value, SIZE);
            assert_eq!(plan.headline.is_some(), !value.headline.is_empty());
            assert_eq!(plan.bar.is_some(), value.level.is_some());
            assert_eq!(plan.icon.is_some(), value.glyph != Glyph::None);
            if value.detail.lines().count() == 1 && value.level.is_none() {
                // "Clear", "Main scene": the caption is never cut off. (A
                // gauge draws a value and a bar; no source gives it a caption
                // too, as there is no room for three under the chip.)
                assert_eq!(plan.details.len(), 1, "{value:?} keeps its caption");
            }
            for rect in plan.rects() {
                assert!(
                    rect.x >= 2.0
                        && rect.right() <= 118.0
                        && rect.y >= 2.0
                        && rect.bottom() <= 118.0,
                    "{value:?}: {rect:?} is clipped by the key"
                );
            }
            let mut previous_bottom = 0.0;
            for rect in plan.icon.iter().chain(plan.texts().map(|text| &text.rect)) {
                assert!(rect.y >= previous_bottom, "{value:?}: parts overlap");
                previous_bottom = rect.bottom();
            }
            for text in plan.texts() {
                assert!(f64::from(text.layout.pixel_size().0) <= text.rect.width + 0.5);
            }
            // About half size in the window preview: still legible there.
            if let Some(headline) = &plan.headline {
                assert!(size_of(headline) >= 18.0, "{value:?}: headline too small");
            }
            for detail in &plan.details {
                assert!(size_of(detail) >= 13.0, "{value:?}: caption too small");
            }
            if let Some(icon) = plan.icon {
                assert!(icon.width >= 30.0, "{value:?}: icon too small");
            }
        }
    }

    #[test]
    fn every_glyph_and_source_renders_a_key_and_a_section() {
        for source in InfoSource::ALL {
            for value in [source.placeholder(), source.unavailable()] {
                let key = compose_info_image(&value, None).unwrap();
                assert_eq!((key.width(), key.height()), (120, 120));
                let section = compose_zone_image(&value, None, false, false).unwrap();
                assert_eq!((section.width(), section.height()), (200, 100));
                for image in [&key, &section] {
                    assert!(image.has_alpha());
                    let bytes = image.read_pixel_bytes();
                    assert_eq!(bytes[3], 0, "{source:?} must not paint the corner");
                }
            }
        }
        let empty = compose_info_image(&InfoValue::text(Glyph::None, ""), None).unwrap();
        for glyph in [
            Glyph::Headphones,
            Glyph::Microphone,
            Glyph::MicrophoneMuted,
            Glyph::Sun,
            Glyph::PartlyCloudy,
            Glyph::Rain,
            Glyph::Snow,
            Glyph::Storm,
            Glyph::Fog,
            Glyph::Record,
            Glyph::Live,
            Glyph::Play,
            Glyph::Pause,
            Glyph::MediaIdle,
        ] {
            let image = compose_info_image(&InfoValue::text(glyph, ""), None).unwrap();
            assert_ne!(
                image.read_pixel_bytes(),
                empty.read_pixel_bytes(),
                "{glyph:?} draws something"
            );
        }
    }

    fn fnv(bytes: &[u8]) -> u64 {
        bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
            (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
        })
    }

    /// Pinned pictures (FNV-1a of the straight RGBA bytes): the keys and the
    /// Neo window's clock keep every pixel they had before live information got
    /// chips. The sections' clocks were re-baselined once, when the section tile
    /// was removed (text only is left); the Neo window's volume once when its
    /// bare speaker became the realistic Option A speaker with its contour.
    #[test]
    fn pinned_clocks_and_the_neo_window_keep_their_pixels() {
        use crate::device_model::{NEO, PLUS_XL};
        let clock = InfoValue {
            detail: "Fri 16 Oct".into(),
            ..InfoValue::text(Glyph::None, "10:24")
        };
        let countdown = InfoValue {
            detail: "hh:mm".into(),
            ..InfoValue::text(Glyph::Timer, "02:00")
        };
        let merged = SectionSpan { first: 1, last: 2 };
        let none = Duration::ZERO;
        let pictures = [
            ("key clock", compose_info_image(&clock, None)),
            (
                "xl key clock",
                compose_info_image_for(&PLUS_XL, &clock, None, none),
            ),
            ("key countdown", compose_info_image(&countdown, None)),
            ("zone clock", compose_zone_image(&clock, None, false, false)),
            (
                "zone clock, indicators",
                compose_zone_image(&clock, None, true, true),
            ),
            (
                "merged clock",
                compose_span_image_for(&PLUS, merged, &clock, None, (false, false), none),
            ),
            (
                "neo window clock",
                compose_window_image_for(&NEO, &clock, None, none),
            ),
            (
                "neo window volume",
                compose_window_image_for(&NEO, &volume("Volume: 0.50"), None, none),
            ),
        ];
        let actual: Vec<_> = pictures
            .into_iter()
            .map(|(name, picture)| {
                let picture = picture.unwrap();
                (
                    name,
                    format!(
                        "{}x{} {:016x}",
                        picture.width(),
                        picture.height(),
                        fnv(&picture.read_pixel_bytes())
                    ),
                )
            })
            .collect();
        // Everything here is glyphless and its text unchanged. Re-baselined:
        // the three sections (they had the translucent graphite tile under
        // their text, now removed: the same text, nothing behind it), and the
        // Neo window's volume (its bare glyph is the realistic Option A
        // speaker with its dark contour and soft shadow, no longer the first
        // realistic drawing).
        let expected = [
            ("key clock", "120x120 1ec6ef103b54c543"),
            ("xl key clock", "112x112 fe2ac1d12fa9ea43"),
            ("key countdown", "120x120 0a3b9fd2dd07bff1"),
            ("zone clock", "200x100 5170968dee9c4d18"),
            ("zone clock, indicators", "200x100 5170968dee9c4d18"),
            ("merged clock", "400x100 9ead720f7bb078d8"),
            ("neo window clock", "248x58 6e4b9337cb0b1413"),
            ("neo window volume", "248x58 3854e6622ede1723"),
        ];
        assert_eq!(actual, expected.map(|(name, hash)| (name, hash.to_owned())));
    }

    #[test]
    fn a_key_reading_puts_its_glyph_in_the_chip_of_an_action_key() {
        let chip = Rect {
            x: 32.0,
            y: 8.0,
            width: 56.0,
            height: 56.0,
        };
        for (name, value) in fixtures::live_states() {
            let plan = key_plan(&value, SIZE);
            assert_eq!(plan.icon, Some(chip), "{name}: the chip of an action key");
            // The reading starts where an action's caption starts, one step
            // under the chip, and keeps clear of the key's bottom edge.
            let top = plan
                .texts()
                .map(|text| text.rect.y)
                .chain(plan.bar.map(|bar| bar.y))
                .fold(f64::MAX, f64::min);
            assert_eq!(top, 72.0, "{name}: starts at the caption's top");
            for rect in plan.rects().into_iter().skip(1) {
                assert!(rect.bottom() <= 116.0, "{name}: {rect:?} is too low");
                assert!(rect.x >= 4.0 && rect.right() <= 116.0, "{name}: {rect:?}");
            }
            // Centred across the key like the caption.
            for text in plan.texts() {
                let middle = text.rect.x + text.rect.width / 2.0;
                assert!((middle - 60.0).abs() < 0.5, "{name}: {:?}", text.rect);
            }
            assert_eq!(
                plan.details.is_empty(),
                value.detail.is_empty(),
                "{name}: the detail is never dropped, only folded"
            );
        }
    }

    #[test]
    fn a_section_reading_follows_the_grid_of_an_action_caption() {
        for (name, value) in fixtures::live_states() {
            for (previous, next) in [(false, false), (true, false), (false, true), (true, true)] {
                let plan = zone_plan(&value, previous, next);
                let size = if previous || next { 52.0 } else { 60.0 };
                let x = 10.0 + if previous { 30.0 } else { 0.0 };
                let chip = Rect {
                    x,
                    y: ((100.0 - size) / 2.0f64).round(),
                    width: size,
                    height: size,
                };
                let case = format!("{name} ({previous}, {next})");
                assert_eq!(plan.icon, Some(chip), "{case}: the chip of an action");
                // The caption's column: 12 px beside the chip, up to 8 px
                // from the edge (or the indicator's 30 px).
                let column = (192.0 - if next { 30.0 } else { 0.0 } - x - size - 12.0).floor();
                for text in plan.texts() {
                    assert_eq!(text.rect.x, chip.right() + 12.0, "{case}");
                    assert_eq!(text.rect.width, column, "{case}");
                }
                if let Some(bar) = plan.bar {
                    assert_eq!(bar.x, chip.right() + 13.0, "{case}");
                    assert!(bar.right() <= chip.right() + 12.0 + column, "{case}");
                }
                // The block is centred on the chip, like an action's caption.
                let parts: Vec<_> = plan.rects().into_iter().skip(1).collect();
                let first = parts.iter().map(|rect| rect.y).fold(f64::MAX, f64::min);
                let last = parts.iter().map(Rect::bottom).fold(0.0, f64::max);
                assert!(
                    ((first + last) / 2.0 - 50.0).abs() <= 1.0,
                    "{case}: {first}..{last} is not centred on the chip"
                );
            }
        }
    }

    #[test]
    fn a_scrolling_title_runs_in_the_column_of_an_action_caption() {
        let (_, title) = &fixtures::live_states()[6];
        let column = |edges| marquee_extent(title, Some(edges)).unwrap().1;
        assert_eq!(column((false, false)), 110.0);
        assert_eq!(column((true, false)), 88.0, "after the left indicator");
        assert_eq!(column((false, true)), 88.0, "before the right indicator");
        assert_eq!(column((true, true)), 58.0);
        assert_eq!(
            marquee_extent(title, None).unwrap().1,
            112.0,
            "a key's caption"
        );
    }

    #[test]
    fn a_value_shrinks_to_its_column_instead_of_ending_in_an_ellipsis() {
        // At 26 px "REC LIVE" is 119 px wide: a whole pixel size less than
        // proportional leaves it a hair over the 110 px column.
        let value = InfoValue {
            detail: "Main scene".into(),
            ..InfoValue::text(Glyph::Record, "REC LIVE")
        };
        for plan in [
            zone_plan(&value, false, false),
            zone_plan(&value, true, false),
            key_plan(&value, SIZE),
        ] {
            let headline = plan.headline.unwrap();
            assert!(!headline.layout.is_ellipsized(), "{:?}", headline.rect);
            assert!(f64::from(headline.layout.pixel_size().0) <= headline.rect.width);
        }
    }
}
