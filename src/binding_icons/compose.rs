//! Where a picture goes on a key or a touch section: the slot and section
//! grids, the composed images and their captions.

use super::{paint, paint_outlined, with_soft_shadow, BindingIcon, INK, KEY};
use crate::button_text::{ButtonText, TextOrientation, VerticalAlignment};
use crate::device_model::{DeviceModel, PLUS};
use gtk::{
    cairo::{self, Context},
    gdk_pixbuf::{Colorspace, Pixbuf},
    pango::{self, prelude::FontMapExt},
};

/// The slot of the layout that holds a picture, in the coordinates of the
/// picture it is drawn in: the 120 px key, or a touch section in pixels. The
/// object is drawn alone in it (a little larger than the slot: nothing is
/// drawn behind it).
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

/// The object's size as a share of its slot's side: with no plate behind it
/// the object fills its slot (the user asked for it a little smaller than the
/// first 1.14, which reached into the plate's old margin).
const GLYPH_SHARE: f64 = 1.0;

/// The 120 px key on an 8 px grid: margins and gaps are one step, and the
/// object's slot is seven (the object itself is drawn a little larger).
const KEY_GRID: f64 = 8.0;
pub(crate) const KEY_SIDE: f64 = 120.0;
const KEY_CHIP: f64 = 7.0 * KEY_GRID;
/// The slot in the upper part of the key, centred across it.
pub(crate) const KEY_CHIP_UPPER: Chip = Chip {
    x: (KEY_SIDE - KEY_CHIP) / 2.0,
    y: KEY_GRID,
    size: KEY_CHIP,
};
/// Its mirror in the lower part, for a key whose user text is on top.
pub(super) const KEY_CHIP_LOWER: Chip = Chip {
    x: (KEY_SIDE - KEY_CHIP) / 2.0,
    y: KEY_SIDE - KEY_GRID - KEY_CHIP,
    size: KEY_CHIP,
};
/// Where the caption starts: one step under the upper slot. Two lines of
/// 14 px text end about 14 px above the key's bottom edge.
pub(crate) const KEY_CAPTION_TOP: f64 = KEY_GRID + KEY_CHIP + KEY_GRID;
/// The caption's column on a key: where it starts and how wide it is.
pub(crate) const KEY_CAPTION_COLUMN: (f64, f64) = (4.0, KEY_SIDE - 8.0);

/// A touch section's slot side, and the smaller one beside a page indicator.
const SECTION_CHIP: f64 = 60.0;
const SECTION_CHIP_NARROW: f64 = 52.0;
/// Space between a section's slot and its caption.
const SECTION_GAP: f64 = 12.0;
/// Room a page indicator takes at a section's outer edge.
const INDICATOR_ROOM: f64 = 30.0;

/// Where a touch section puts its object and the caption beside it, for the
/// binding icons and the live information drawn on the section: one grid, so
/// both read as one family.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SectionGrid {
    /// The slot's side: smaller beside a page indicator.
    pub(crate) size: f64,
    /// Where the slot of a single section starts.
    pub(crate) first: f64,
    /// The width of the caption column beside the slot.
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

    /// The slot starting at `x`, centred between the section's top and bottom.
    pub(crate) fn chip(&self, x: f64) -> Chip {
        Chip {
            x,
            y: ((self.height - self.size) / 2.0).round(),
            size: self.size,
        }
    }

    /// Where the caption column starts beside a slot starting at `x`.
    pub(crate) fn caption_x(&self, chip_x: f64) -> f64 {
        chip_x + self.size + SECTION_GAP
    }

    /// Where the slot of a merged section starts when it and its caption
    /// (`text` pixels wide, if it has one) are centred as one group.
    pub(crate) fn merged_x(&self, text: Option<f64>) -> f64 {
        let group = self.size + text.map_or(0.0, |text| SECTION_GAP + text);
        (self.room.0 + (self.room.1 - self.room.0 - group) / 2.0).round()
    }
}

/// Draw `icon` alone in `chip`'s slot, in its family accent: a dark contour
/// around its silhouette and a soft shadow, no plate (see `realistic`).
fn draw_chip_icon(cairo: &Context, icon: BindingIcon, chip: Chip) -> Result<(), cairo::Error> {
    paint_outlined(cairo, icon, chip.centre(), chip.glyph(), icon.accent())
}

/// What a key shows without artwork or user text, in the 120 px key's
/// coordinates: `icon` in `chip`'s slot, and `caption` (bold, 14 px, at most
/// two lines) under the upper slot.
pub(super) fn draw_key_picture(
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
/// binding's icon object over black, with `caption` below it, or with
/// the user's button text exactly where it was placed (the object above bottom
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
    // (slot, caption) for each free band: the slot above the user's bottom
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
/// the icon's object at the left and up to two caption lines beside it,
/// centred on the object, and nothing else (no tile or plate: everything the
/// picture does not draw is transparent, so the strip background shows
/// through). It is drawn over the strip like section artwork.
/// `previous`/`next` reserve the outer edge where a page indicator paints.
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
/// its object and caption centred as one group between the page indicators.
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
        let layout = (!caption.is_empty()).then(|| {
            let layout = caption_layout(caption, 17.0, grid.column as i32, 2);
            layout.set_alignment(pango::Alignment::Left);
            layout
        });
        let (text_width, text_height) =
            layout.as_ref().map_or((0, 0), |layout| layout.pixel_size());
        // A section's object stays at its left, so the objects of neighbours
        // line up; a merged section centres object and caption as one group
        // between its page indicators.
        let x = if span.is_merged() {
            grid.merged_x(layout.as_ref().map(|_| f64::from(text_width)))
        } else {
            grid.first
        };
        let chip = grid.chip(x);
        draw_chip_icon(&cairo, icon, chip).map_err(|error| error.to_string())?;
        if let Some(layout) = layout {
            // The caption is vertically centred on the object.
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
pub(super) fn caption_lines(text: &str, size: f64, width: i32, lines: usize) -> Vec<String> {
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

pub(super) fn caption_layout(text: &str, size: f64, width: i32, lines: i32) -> pango::Layout {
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
