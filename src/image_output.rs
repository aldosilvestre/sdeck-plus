//! Pure artwork preparation, device image encoding (JPEG, or BMP for the
//! Legacy Mini) and Expanded-family image-report encoding. The `*_jpeg*`
//! helpers keep their names for every format: they return the picture in the
//! format of the model they are given.

use crate::button_text::{ButtonText, HorizontalAlignment, TextOrientation, VerticalAlignment};
use crate::device_model::{DeviceModel, ImageFormat, Rotation, PLUS};
use crate::layers::SectionSpan;
use crate::local_artwork::ArtworkTarget;
use crate::pixels::{composite_over, flattened_on_black, rgb_pixbuf};
use gtk::gdk_pixbuf::{Colorspace, InterpType, Pixbuf};
use gtk::pango::prelude::*;
use std::{
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, SystemTime},
};

mod bmp;

pub const REPORT_SIZE: usize = 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ImageDimensions {
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OutputReport(pub Vec<u8>);

/// Return the required native pixel dimensions for a supported artwork target.
pub fn dimensions(target: ArtworkTarget) -> Result<ImageDimensions, String> {
    dimensions_for(&PLUS, target)
}

/// [`dimensions`] for the controls and image sizes of `model`.
pub fn dimensions_for(
    model: &DeviceModel,
    target: ArtworkTarget,
) -> Result<ImageDimensions, String> {
    match target {
        ArtworkTarget::Keypad(n) if model.is_valid_key(n) => Ok(ImageDimensions {
            width: model.key_px,
            height: model.key_px,
        }),
        ArtworkTarget::TouchStripBackground if model.has_strip() => Ok(ImageDimensions {
            width: model.strip_px().0,
            height: model.strip_px().1,
        }),
        // The Stream Deck Classic's keypad background: its whole LCD.
        ArtworkTarget::TouchStripBackground => match model.keypad_background {
            Some(background) => Ok(ImageDimensions {
                width: background.px.0,
                height: background.px.1,
            }),
            None => Err("unsupported artwork target".into()),
        },
        ArtworkTarget::EncoderZone(n) if model.is_valid_zone(n) => Ok(ImageDimensions {
            width: model.zone_px().0,
            height: model.zone_px().1,
        }),
        _ => Err("unsupported artwork target".into()),
    }
}

/// The size of touch sections `span` drawn as one picture: one section, or
/// a merged section as wide as the sections it covers.
fn span_size(model: &DeviceModel, span: SectionSpan) -> Result<ImageDimensions, String> {
    match model.span_px(span.first, span.last) {
        (0, _) | (_, 0) => Err("unsupported artwork target".into()),
        (width, height) => Ok(ImageDimensions { width, height }),
    }
}

/// The part of a strip background that lies under touch sections `span`.
fn span_section(model: &DeviceModel, strip: &Pixbuf, span: SectionSpan) -> Pixbuf {
    let (width, height) = model.span_px(span.first, span.last);
    strip.new_subpixbuf(
        model.zone_x(span.first) as i32,
        0,
        width as i32,
        height as i32,
    )
}

fn span_canvas(
    model: &DeviceModel,
    span: SectionSpan,
    alpha: bool,
    what: &str,
) -> Result<Pixbuf, String> {
    let size = span_size(model, span)?;
    Pixbuf::new(
        Colorspace::Rgb,
        alpha,
        8,
        size.width as i32,
        size.height as i32,
    )
    .ok_or_else(|| format!("could not allocate {what}"))
}

/// `picture`, drawn across the touch sections of `span`, as each section's
/// own device picture in section order: a merged section is sent as the
/// sections it covers, each to its own window, never as one wider window.
/// One section is sent whole.
fn section_images(
    model: &DeviceModel,
    span: SectionSpan,
    picture: &Pixbuf,
) -> Result<Vec<(ArtworkTarget, Vec<u8>)>, String> {
    if !span.is_merged() {
        return Ok(vec![(
            ArtworkTarget::EncoderZone(span.first),
            encode_image(model, Part::Zone, picture)?,
        )]);
    }
    let (width, height) = model.zone_px();
    span.sections()
        .map(|section| {
            let x = u32::from(section - span.first) * width;
            let crop = picture.new_subpixbuf(x as i32, 0, width as i32, height as i32);
            Ok((
                ArtworkTarget::EncoderZone(section),
                encode_image(model, Part::Zone, &crop)?,
            ))
        })
        .collect()
}

/// `overlay` drawn over the part of the strip background under `span`, or
/// `overlay` itself without a strip background.
fn over_strip(
    model: &DeviceModel,
    span: SectionSpan,
    overlay: &Pixbuf,
    strip_background: Option<&Path>,
) -> Result<Pixbuf, String> {
    let Some(strip) = strip_background else {
        return Ok(overlay.clone());
    };
    let strip = prepare_background(
        dimensions_for(model, ArtworkTarget::TouchStripBackground)?,
        strip,
    )?;
    let section = span_section(model, &strip, span);
    composite_over(overlay, &section);
    Ok(section)
}

/// Decode an image, center-crop to cover, resize, and encode as an in-memory JPEG.
pub fn prepare_jpeg(target: ArtworkTarget, source: impl AsRef<Path>) -> Result<Vec<u8>, String> {
    prepare_jpeg_for(&PLUS, target, source)
}

/// [`prepare_jpeg`] at the image sizes and in the image format of `model`.
pub fn prepare_jpeg_for(
    model: &DeviceModel,
    target: ArtworkTarget,
    source: impl AsRef<Path>,
) -> Result<Vec<u8>, String> {
    let size = dimensions_for(model, target)?;
    encode_image(
        model,
        Part::of(target),
        &prepare_background(size, source.as_ref())?,
    )
}

/// [`prepare_jpeg_for`] for touch sections `span` shown as one merged
/// section: `source` covers the merged width and is sent as each section's
/// share of it (see [`prepare_touchscreen_span_jpegs_for`]).
///
/// # Errors
/// Sections the model lacks, or a picture that cannot be read or decoded.
pub fn prepare_span_jpegs_for(
    model: &DeviceModel,
    span: SectionSpan,
    source: impl AsRef<Path>,
) -> Result<Vec<(ArtworkTarget, Vec<u8>)>, String> {
    let picture = prepare_background(span_size(model, span)?, source.as_ref())?;
    section_images(model, span, &picture)
}

pub(crate) fn prepare_background(size: ImageDimensions, source: &Path) -> Result<Pixbuf, String> {
    let scaled = resize_background(size, source)?;
    // JPEG has no alpha channel; flatten only for device output.
    flattened_on_black(&scaled).ok_or_else(|| "could not allocate JPEG image".to_string())
}

/// A source file at one target size; a changed file no longer matches.
#[derive(PartialEq)]
struct BackgroundKey {
    path: PathBuf,
    size: ImageDimensions,
    modified: Option<SystemTime>,
    len: u64,
}

/// The last component of a path that names a key's share of a keypad
/// background: `keypad-crop-<W>-<H>-<x>-<y>-<w>-<h>` (see
/// [`keypad_background_crop`]).
const CROP_PREFIX: &str = "keypad-crop-";

/// A key's share of a keypad background (the part of the picture under
/// one-based `key`, see [`DeviceModel::key_on_background`]), as a path that
/// every picture function of this module takes like a key's own artwork: the
/// background's own path with one more component naming the part. No file of
/// that name can exist, since its parent is a file; nothing is written, the
/// part is cut from the decoded background whenever it is drawn, so icons,
/// text and live information drawn "over the key's artwork" draw over it.
/// `None` for a model without a keypad background or a key it lacks.
pub fn keypad_background_crop(model: &DeviceModel, background: &Path, key: u8) -> Option<PathBuf> {
    let (width, height) = model.keypad_background?.px;
    let (x, y, w, h) = model.key_on_background(key)?;
    Some(background.join(format!("{CROP_PREFIX}{width}-{height}-{x}-{y}-{w}-{h}")))
}

/// Whether `path` names a key's share of a keypad background.
pub fn is_keypad_background_crop(path: &Path) -> bool {
    crop_of(path).is_some()
}

/// A key's share of a keypad background, as [`keypad_background_crop`]
/// names it.
struct Share<'a> {
    /// The background's own file.
    background: &'a Path,
    /// The size the whole background is drawn at.
    whole: ImageDimensions,
    /// `(x, y, width, height)` of the part on the drawn background.
    part: (i32, i32, i32, i32),
}

/// The share `path` names: a last component in the form
/// [`keypad_background_crop`] writes, under a parent that is no directory (a
/// real file cannot have that name).
fn crop_of(path: &Path) -> Option<Share<'_>> {
    let part = path.file_name()?.to_str()?.strip_prefix(CROP_PREFIX)?;
    let numbers = part
        .split('-')
        .map(str::parse::<u16>)
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    let [width, height, x, y, w, h] = numbers[..] else {
        return None;
    };
    let within = |start: u16, length: u16, end: u16| {
        length > 0 && u32::from(start) + u32::from(length) <= u32::from(end)
    };
    let fits = within(x, w, width) && within(y, h, height);
    let background = path.parent()?;
    if !fits || fs_is_dir(background) {
        return None;
    }
    Some(Share {
        background,
        whole: ImageDimensions {
            width: u32::from(width),
            height: u32::from(height),
        },
        part: (i32::from(x), i32::from(y), i32::from(w), i32::from(h)),
    })
}

fn fs_is_dir(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|metadata| metadata.is_dir())
}

/// The part of the background `share` names, at `size`.
fn crop_background(size: ImageDimensions, share: &Share) -> Result<Pixbuf, String> {
    let (x, y, w, h) = share.part;
    let picture = resize_background(share.whole, share.background)?;
    let part = Pixbuf::new(Colorspace::Rgb, picture.has_alpha(), 8, w, h)
        .ok_or_else(|| "could not allocate a key's share of the background".to_string())?;
    picture.copy_area(x, y, w, h, &part, 0, 0);
    if (size.width, size.height) == (w as u32, h as u32) {
        return Ok(part);
    }
    let target_w = i32::try_from(size.width).map_err(|error| error.to_string())?;
    let target_h = i32::try_from(size.height).map_err(|error| error.to_string())?;
    part.scale_simple(target_w, target_h, InterpType::Bilinear)
        .ok_or_else(|| "could not resize a key's share of the background".to_string())
}

/// A picture for display at its own size: the file, or a key's share of a
/// keypad background (see [`keypad_background_crop`]) cut from its picture.
///
/// # Errors
/// A picture that cannot be read or decoded.
pub fn decode_picture(path: &Path) -> Result<Pixbuf, String> {
    match crop_of(path) {
        Some(share) => {
            let (_, _, w, h) = share.part;
            let size = ImageDimensions {
                width: w as u32,
                height: h as u32,
            };
            crop_background(size, &share)
        }
        None => Pixbuf::from_file(path).map_err(|error| error.to_string()),
    }
}

/// Whether `path` names an SVG picture (by its extension, in any case). An
/// SVG has no pixels of its own: it is rasterised at the size it is drawn at.
pub fn is_svg(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("svg"))
}

/// `source` as `target` of `model` shows it: center-cropped to cover the
/// target and resized to its size, an SVG rasterised at that size.
///
/// # Errors
/// A target `model` lacks, or a picture that cannot be read or decoded.
pub fn cover_picture_for(
    model: &DeviceModel,
    target: ArtworkTarget,
    source: &Path,
) -> Result<Pixbuf, String> {
    resize_background(dimensions_for(model, target)?, source)
}

/// [`cover_picture_for`] covering touch sections `span` shown as one
/// merged section.
///
/// # Errors
/// Sections the model lacks, or a picture that cannot be read or decoded.
pub fn cover_span_picture_for(
    model: &DeviceModel,
    span: SectionSpan,
    source: &Path,
) -> Result<Pixbuf, String> {
    resize_background(span_size(model, span)?, source)
}

/// Resized pixels with their layout. Pixbufs are not `Send`, and the HID,
/// information and GTK threads all draw backgrounds, so keep plain bytes.
struct CachedBackground {
    key: BackgroundKey,
    pixels: Vec<u8>,
    has_alpha: bool,
    width: i32,
    height: i32,
    rowstride: i32,
}

/// Enough for every key, section and strip on a page plus a few more.
const CACHED_BACKGROUNDS: usize = 48;

/// Most recently used last. Scrolling titles redraw about ten times a
/// second, so decoding the artwork file on every frame dominated CPU use.
static BACKGROUNDS: Mutex<Vec<CachedBackground>> = Mutex::new(Vec::new());

/// [`decode_background`], reusing the last result for an unchanged file.
/// Callers get their own pixbuf, so drawing on it never touches the cache.
pub(crate) fn resize_background(size: ImageDimensions, source: &Path) -> Result<Pixbuf, String> {
    if let Some(share) = crop_of(source) {
        return crop_background(size, &share);
    }
    let metadata = std::fs::metadata(source).map_err(|error| error.to_string())?;
    let key = BackgroundKey {
        path: source.to_path_buf(),
        size,
        modified: metadata.modified().ok(),
        len: metadata.len(),
    };
    let cached = |entry: &CachedBackground| {
        Pixbuf::from_mut_slice(
            entry.pixels.clone(),
            Colorspace::Rgb,
            entry.has_alpha,
            8,
            entry.width,
            entry.height,
            entry.rowstride,
        )
    };
    {
        let mut backgrounds = BACKGROUNDS
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if let Some(index) = backgrounds.iter().position(|entry| entry.key == key) {
            let entry = backgrounds.remove(index);
            let image = cached(&entry);
            backgrounds.push(entry);
            return Ok(image);
        }
    }
    let image = decode_background(size, source)?;
    let entry = CachedBackground {
        key,
        pixels: image.read_pixel_bytes().to_vec(),
        has_alpha: image.has_alpha(),
        width: image.width(),
        height: image.height(),
        rowstride: image.rowstride(),
    };
    let mut backgrounds = BACKGROUNDS
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    backgrounds.retain(|cached| cached.key.path != entry.key.path || cached.key.size != size);
    if backgrounds.len() == CACHED_BACKGROUNDS {
        backgrounds.remove(0);
    }
    backgrounds.push(entry);
    Ok(image)
}

/// Decode `source`, center-crop it to cover `size`, and resize it.
fn decode_background(size: ImageDimensions, source: &Path) -> Result<Pixbuf, String> {
    let image = decode_covering(size, source)?;
    let width = image.width();
    let height = image.height();
    if width <= 0 || height <= 0 {
        return Err("source image has invalid dimensions".into());
    }
    let target_w = i32::try_from(size.width).map_err(|error| error.to_string())?;
    let target_h = i32::try_from(size.height).map_err(|error| error.to_string())?;

    // Compare aspect ratios by cross multiplication, avoiding floating-point crop drift.
    let (crop_x, crop_y, crop_w, crop_h) =
        if i64::from(width) * i64::from(target_h) > i64::from(height) * i64::from(target_w) {
            let crop_w = (i64::from(height) * i64::from(target_w) / i64::from(target_h)) as i32;
            ((width - crop_w) / 2, 0, crop_w, height)
        } else {
            let crop_h = (i64::from(width) * i64::from(target_h) / i64::from(target_w)) as i32;
            (0, (height - crop_h) / 2, width, crop_h)
        };
    let cropped = image.new_subpixbuf(crop_x, crop_y, crop_w, crop_h);
    cropped
        .scale_simple(target_w, target_h, InterpType::Bilinear)
        .ok_or_else(|| "could not resize source image".to_string())
}

/// Decode `source`. An SVG is rasterised just large enough to cover `size`,
/// keeping its aspect, so cropping and resizing it to `size` keeps it sharp
/// instead of scaling up its own (often icon-sized) pixels.
fn decode_covering(size: ImageDimensions, source: &Path) -> Result<Pixbuf, String> {
    let intrinsic = is_svg(source)
        .then(|| Pixbuf::file_info(source))
        .flatten()
        .filter(|(_, width, height)| *width > 0 && *height > 0);
    let Some((_, width, height)) = intrinsic else {
        return Pixbuf::from_file(source).map_err(|error| error.to_string());
    };
    let (across, down) = (
        f64::from(size.width) / f64::from(width),
        f64::from(size.height) / f64::from(height),
    );
    let at = |scale: f64| {
        let side = |length: i32| (f64::from(length) * scale).ceil().max(1.0) as i32;
        (side(width), side(height))
    };
    let (mut raster_w, mut raster_h) = at(across.max(down));
    // A picture far wider or taller than the target would need a huge raster
    // to cover it: draw it to fit inside instead; it is cropped and scaled
    // like a bitmap then.
    let area = i64::from(raster_w) * i64::from(raster_h);
    if area > MAX_COVER_FACTOR * i64::from(size.width) * i64::from(size.height) {
        (raster_w, raster_h) = at(across.min(down));
    }
    // A loader that cannot draw it scaled still gets its own size, as before.
    Pixbuf::from_file_at_scale(source, raster_w, raster_h, false)
        .or_else(|_| Pixbuf::from_file(source))
        .map_err(|error| error.to_string())
}

/// How many times the target's area an SVG may be rasterised at to cover it
/// (a square picture covers the Stream Deck +'s 800x100 strip at 8 times).
const MAX_COVER_FACTOR: i64 = 16;

/// Which kind of display an image is for; rotation is per kind.
#[derive(Clone, Copy)]
enum Part {
    Key,
    Strip,
    Zone,
}

impl Part {
    fn of(target: ArtworkTarget) -> Self {
        match target {
            ArtworkTarget::Keypad(_) => Self::Key,
            ArtworkTarget::TouchStripBackground => Self::Strip,
            ArtworkTarget::EncoderZone(_) => Self::Zone,
        }
    }
}

/// `image` turned as `rotation` says before upload.
pub fn rotated(image: &Pixbuf, rotation: Rotation) -> Result<Pixbuf, String> {
    match rotation {
        Rotation::None => Ok(image.clone()),
        Rotation::Cw90 => turn(image, gtk::gdk_pixbuf::PixbufRotation::Clockwise),
        Rotation::Ccw90 => turn(image, gtk::gdk_pixbuf::PixbufRotation::Counterclockwise),
        Rotation::Rot180 => turn(image, gtk::gdk_pixbuf::PixbufRotation::Upsidedown),
    }
}

fn turn(image: &Pixbuf, rotation: gtk::gdk_pixbuf::PixbufRotation) -> Result<Pixbuf, String> {
    image
        .rotate_simple(rotation)
        .ok_or_else(|| "could not rotate image".to_string())
}

/// The picture as the display of `part` takes it: rotated, then flipped.
fn orient(model: &DeviceModel, part: Part, image: &Pixbuf) -> Result<Pixbuf, String> {
    let turned = rotated(image, rotation_of(model, part))?;
    if matches!(part, Part::Key) && model.key_flip_y {
        turned
            .flip(false)
            .ok_or_else(|| "could not flip image".to_string())
    } else {
        Ok(turned)
    }
}

/// How the display of `part` has its pictures turned.
fn rotation_of(model: &DeviceModel, part: Part) -> Rotation {
    match part {
        Part::Key => model.key_rotation,
        Part::Strip => wide_rotation(model),
        Part::Zone => model.strip_rotation(),
    }
}

/// The rotation of the page's wide picture: the strip's (or window's), else
/// the keypad background's.
fn wide_rotation(model: &DeviceModel) -> Rotation {
    match (model.strip, model.keypad_background) {
        (Some(strip), _) => strip.rotation,
        (None, Some(background)) => background.rotation,
        (None, None) => Rotation::None,
    }
}

/// The picture for the display of `part`, oriented and encoded as `model`
/// takes it: JPEG, or an uncompressed BMP for a Legacy Mini.
fn encode_image(model: &DeviceModel, part: Part, image: &Pixbuf) -> Result<Vec<u8>, String> {
    #[cfg(test)]
    ENCODINGS.with(|count| count.set(count.get() + 1));
    let image = &orient(model, part, image)?;
    // Transparency belongs to the preview/overlay. JPEG and the 24-bit BMP
    // have no alpha channel, so flatten only after compositing the overlay
    // onto its existing artwork.
    let flattened;
    let image = if image.has_alpha() {
        flattened = flattened_on_black(image)
            .ok_or_else(|| format!("could not allocate {} image", model.image_format.name()))?;
        &flattened
    } else {
        image
    };
    match model.image_format {
        ImageFormat::Jpeg => {
            let bytes = image
                .save_to_bufferv("jpeg", &[("quality", "92")])
                .map_err(|error| error.to_string())?;
            if bytes.is_empty() {
                return Err("JPEG encoder returned an empty image".into());
            }
            Ok(bytes)
        }
        ImageFormat::Bmp => bmp::encode(image),
    }
}

/// Compose one physical 120x120 keypad image, without initializing GTK.
/// Text is clipped to the button, with a thin black outline.
pub fn compose_button_image(source: Option<&Path>, text: &ButtonText) -> Result<Pixbuf, String> {
    compose_button_image_for(&PLUS, source, text)
}

/// [`compose_button_image`] at the key size of `model`.
pub fn compose_button_image_for(
    model: &DeviceModel,
    source: Option<&Path>,
    text: &ButtonText,
) -> Result<Pixbuf, String> {
    text.validate().map_err(|error| error.to_string())?;
    let side = model.key_px;
    let background = match source {
        Some(source) => prepare_background(
            ImageDimensions {
                width: side,
                height: side,
            },
            source,
        )?,
        None => {
            let image = Pixbuf::new(Colorspace::Rgb, false, 8, side as i32, side as i32)
                .ok_or_else(|| "could not allocate button image".to_string())?;
            image.fill(0x000000ff);
            image
        }
    };
    compose_button_text_over(background, text)
}

/// Draw the button text, with its thin black outline, over a square key-sized
/// `background` that is already prepared (for example a picture with a cross).
pub fn compose_button_text_over(background: Pixbuf, text: &ButtonText) -> Result<Pixbuf, String> {
    text.validate().map_err(|error| error.to_string())?;
    if text.text.is_empty() {
        return Ok(background);
    }
    // RGB24 is native-endian 0x00RRGGBB. Work through safe owned bytes rather
    // than GDK Cairo helpers, which require GTK's initialized main thread.
    let side = background.width();
    let bytes = background.read_pixel_bytes();
    let stride = usize::try_from(background.rowstride()).map_err(|error| error.to_string())?;
    let mut canvas = Vec::with_capacity((side * side * 4) as usize);
    for y in 0..side as usize {
        for x in 0..side as usize {
            let offset = y * stride + x * 3;
            let pixel = u32::from(bytes[offset]) << 16
                | u32::from(bytes[offset + 1]) << 8
                | u32::from(bytes[offset + 2]);
            canvas.extend_from_slice(&pixel.to_ne_bytes());
        }
    }
    let mut surface = gtk::cairo::ImageSurface::create_for_data(
        canvas,
        gtk::cairo::Format::Rgb24,
        side,
        side,
        side * 4,
    )
    .map_err(|error| error.to_string())?;
    let cairo = gtk::cairo::Context::new(&surface).map_err(|error| error.to_string())?;
    // PangoCairo's default font map is per-thread; no display or GTK init is used.
    let context = pangocairo::FontMap::default().create_context();
    let layout = gtk::pango::Layout::new(&context);
    let mut font = gtk::pango::FontDescription::new();
    font.set_family(&text.font_family);
    font.set_absolute_size(f64::from(text.font_size) * f64::from(gtk::pango::SCALE));
    layout.set_font_description(Some(&font));
    layout.set_text(&text.text);
    let (width, _) = layout.pixel_size();
    layout.set_width(width * gtk::pango::SCALE);
    layout.set_alignment(match text.horizontal_alignment {
        HorizontalAlignment::Left => gtk::pango::Alignment::Left,
        HorizontalAlignment::Center => gtk::pango::Alignment::Center,
        HorizontalAlignment::Right => gtk::pango::Alignment::Right,
    });
    let (ink, _) = layout.pixel_extents();
    let width = f64::from(ink.width());
    let height = f64::from(ink.height());
    let (output_width, output_height) = match text.orientation {
        TextOrientation::Horizontal => (width, height),
        TextOrientation::Vertical => (height, width),
    };
    let x = match text.horizontal_alignment {
        HorizontalAlignment::Left => 2.0,
        HorizontalAlignment::Center => (f64::from(side) - output_width) / 2.0,
        HorizontalAlignment::Right => f64::from(side) - 2.0 - output_width,
    };
    let y = match text.vertical_alignment {
        VerticalAlignment::Top => 2.0,
        VerticalAlignment::Center => (f64::from(side) - output_height) / 2.0,
        VerticalAlignment::Bottom => f64::from(side) - 2.0 - output_height,
    };
    cairo.translate(x, y);
    match text.orientation {
        TextOrientation::Horizontal => {}
        TextOrientation::Vertical => {
            cairo.translate(height, 0.0);
            cairo.rotate(std::f64::consts::FRAC_PI_2);
        }
    }
    cairo.move_to(-f64::from(ink.x()), -f64::from(ink.y()));
    pangocairo::functions::layout_path(&cairo, &layout);
    cairo.set_source_rgb(0.0, 0.0, 0.0);
    cairo.set_line_width(3.0);
    cairo.set_line_join(gtk::cairo::LineJoin::Round);
    cairo.stroke_preserve().map_err(|error| error.to_string())?;
    cairo.set_source_rgb(1.0, 1.0, 1.0);
    cairo.fill().map_err(|error| error.to_string())?;
    drop(cairo);
    rgb_pixbuf(&mut surface)
}

/// Encode the same composed pixels used by GTK preview as a device-ready JPEG.
pub fn prepare_button_jpeg(source: Option<&Path>, text: &ButtonText) -> Result<Vec<u8>, String> {
    prepare_button_jpeg_for(&PLUS, source, text)
}

/// [`prepare_button_jpeg`] at the key size and in the image format of `model`.
pub fn prepare_button_jpeg_for(
    model: &DeviceModel,
    source: Option<&Path>,
    text: &ButtonText,
) -> Result<Vec<u8>, String> {
    encode_image(
        model,
        Part::Key,
        &compose_button_image_for(model, source, text)?,
    )
}

/// Compose a transparent touch-zone foreground, painting page indicators last.
/// Only the outer edges of zones 1 and 4 can show previous/next availability.
pub fn compose_touchscreen_zone(
    zone: u8,
    background: Option<&Path>,
    value: Option<&crate::info::InfoValue>,
    previous: bool,
    next: bool,
) -> Result<Pixbuf, String> {
    compose_touchscreen_zone_at(zone, background, value, previous, next, Duration::ZERO)
}

/// [`compose_touchscreen_zone`] at `elapsed` into a scrolling title.
pub fn compose_touchscreen_zone_at(
    zone: u8,
    background: Option<&Path>,
    value: Option<&crate::info::InfoValue>,
    previous: bool,
    next: bool,
    elapsed: Duration,
) -> Result<Pixbuf, String> {
    compose_touchscreen_zone_for(&PLUS, zone, background, value, (previous, next), elapsed)
}

/// [`compose_touchscreen_zone_at`] for the touch sections of `model`.
pub fn compose_touchscreen_zone_for(
    model: &DeviceModel,
    zone: u8,
    background: Option<&Path>,
    value: Option<&crate::info::InfoValue>,
    edges: (bool, bool),
    elapsed: Duration,
) -> Result<Pixbuf, String> {
    compose_touchscreen_span_for(
        model,
        SectionSpan::single(zone),
        background,
        value,
        edges,
        elapsed,
    )
}

/// [`compose_touchscreen_zone_for`] for touch sections `span` shown as one
/// merged section: drawn at the merged width, its page indicators at the
/// merge's outer edges when it starts at the first section or ends at the
/// last.
///
/// # Errors
/// Sections the model lacks, and picture decoding or drawing failures.
pub fn compose_touchscreen_span_for(
    model: &DeviceModel,
    span: SectionSpan,
    background: Option<&Path>,
    value: Option<&crate::info::InfoValue>,
    (previous, next): (bool, bool),
    elapsed: Duration,
) -> Result<Pixbuf, String> {
    let size = span_size(model, span)?;
    let (width, height) = (size.width as i32, size.height as i32);
    let previous = model.is_first_zone(span.first) && previous;
    let next = model.is_last_zone(span.last) && next;
    let image = if let Some(value) = value {
        crate::info_render::compose_span_image_for(
            model,
            span,
            value,
            background,
            (previous, next),
            elapsed,
        )?
    } else if let Some(background) = background {
        resize_background(size, background)?
    } else {
        let image = span_canvas(model, span, true, "touchscreen foreground")?;
        image.fill(0);
        image
    };
    if !previous && !next {
        return Ok(image);
    }
    let middle = height / 2;
    let result = span_canvas(model, span, true, "touchscreen indicators")?;
    result.fill(0);
    composite_over(&image, &result);
    let overlay = span_canvas(model, span, true, "touchscreen indicator overlay")?;
    overlay.fill(0);
    for (show, center, left) in [(previous, 16i32, true), (next, width - 16, false)] {
        if !show {
            continue;
        }
        for dy in -22i32..=22 {
            for dx in -14i32..=14 {
                if (dx.abs() - 10).max(0).pow(2) + (dy.abs() - 18).max(0).pow(2) <= 16 {
                    overlay.put_pixel((center + dx) as u32, (middle + dy) as u32, 12, 17, 23, 210);
                }
            }
        }
        for dy in -14i32..=14 {
            let x = if left {
                8 + dy.abs() * 3 / 4
            } else {
                width - 8 - dy.abs() * 3 / 4
            };
            for dx in -1..=1 {
                overlay.put_pixel((x + dx) as u32, (middle + dy) as u32, 255, 255, 255, 255);
            }
        }
    }
    composite_over(&overlay, &result);
    Ok(result)
}

/// Encode the same indicated zone foreground as the preview over its strip crop.
pub fn prepare_touchscreen_zone_jpeg(
    zone: u8,
    background: Option<&Path>,
    strip_background: Option<&Path>,
    value: Option<&crate::info::InfoValue>,
    previous: bool,
    next: bool,
) -> Result<Vec<u8>, String> {
    prepare_touchscreen_zone_jpeg_at(
        zone,
        background,
        strip_background,
        value,
        (previous, next),
        Duration::ZERO,
    )
}

/// [`prepare_touchscreen_zone_jpeg`] at `elapsed` into a scrolling title.
pub fn prepare_touchscreen_zone_jpeg_at(
    zone: u8,
    background: Option<&Path>,
    strip_background: Option<&Path>,
    value: Option<&crate::info::InfoValue>,
    (previous, next): (bool, bool),
    elapsed: Duration,
) -> Result<Vec<u8>, String> {
    prepare_touchscreen_zone_jpeg_for(
        &PLUS,
        zone,
        (background, strip_background),
        value,
        (previous, next),
        elapsed,
    )
}

/// [`prepare_touchscreen_zone_jpeg_at`] for the touch sections of `model`;
/// `images` is the section's own artwork and the strip background.
pub fn prepare_touchscreen_zone_jpeg_for(
    model: &DeviceModel,
    zone: u8,
    images: (Option<&Path>, Option<&Path>),
    value: Option<&crate::info::InfoValue>,
    edges: (bool, bool),
    elapsed: Duration,
) -> Result<Vec<u8>, String> {
    let picture = touchscreen_picture(
        model,
        SectionSpan::single(zone),
        images,
        value,
        edges,
        elapsed,
    )?;
    encode_image(model, Part::Zone, &picture)
}

/// [`prepare_touchscreen_zone_jpeg_for`] for touch sections `span` shown as
/// one merged section: composed at the merged width over its part of the
/// strip, then sent as each section's share of it, in section order.
///
/// # Errors
/// Sections the model lacks, and picture decoding, drawing or encoding
/// failures.
pub fn prepare_touchscreen_span_jpegs_for(
    model: &DeviceModel,
    span: SectionSpan,
    images: (Option<&Path>, Option<&Path>),
    value: Option<&crate::info::InfoValue>,
    edges: (bool, bool),
    elapsed: Duration,
) -> Result<Vec<(ArtworkTarget, Vec<u8>)>, String> {
    let picture = touchscreen_picture(model, span, images, value, edges, elapsed)?;
    section_images(model, span, &picture)
}

/// [`compose_touchscreen_span_for`] over the span's part of the strip
/// background, as the device shows it.
fn touchscreen_picture(
    model: &DeviceModel,
    span: SectionSpan,
    (background, strip_background): (Option<&Path>, Option<&Path>),
    value: Option<&crate::info::InfoValue>,
    edges: (bool, bool),
    elapsed: Duration,
) -> Result<Pixbuf, String> {
    let overlay = compose_touchscreen_span_for(model, span, background, value, edges, elapsed)?;
    over_strip(model, span, &overlay, strip_background)
}

/// Encode a binding icon picture for a key or touch section that has no
/// artwork of its own. Keys keep the user's button text where it was placed;
/// touch sections draw over their strip crop with page indicators painted last.
/// Everything is composed in memory on the caller's (worker) thread.
pub fn prepare_icon_jpeg(
    target: ArtworkTarget,
    icon: crate::binding_icons::BindingIcon,
    caption: &str,
    text: Option<&ButtonText>,
    strip_background: Option<&Path>,
    previous: bool,
    next: bool,
) -> Result<Vec<u8>, String> {
    prepare_icon_jpeg_for(
        &PLUS,
        target,
        icon,
        caption,
        text,
        strip_background,
        (previous, next),
    )
}

/// [`prepare_icon_jpeg`] for the controls and image sizes of `model`.
pub fn prepare_icon_jpeg_for(
    model: &DeviceModel,
    target: ArtworkTarget,
    icon: crate::binding_icons::BindingIcon,
    caption: &str,
    text: Option<&ButtonText>,
    strip_background: Option<&Path>,
    (previous, next): (bool, bool),
) -> Result<Vec<u8>, String> {
    prepare_icon_jpeg_over_for(
        model,
        target,
        icon,
        caption,
        text,
        (None, strip_background),
        (previous, next),
    )
}

/// [`prepare_icon_jpeg_for`] with a key drawn over `background`, its own
/// artwork, instead of black (see
/// [`crate::binding_icons::compose_key_image_over_for`]). Touch sections take
/// no artwork of their own here: they draw over their strip crop as before.
pub fn prepare_icon_jpeg_over_for(
    model: &DeviceModel,
    target: ArtworkTarget,
    icon: crate::binding_icons::BindingIcon,
    caption: &str,
    text: Option<&ButtonText>,
    (background, strip_background): (Option<&Path>, Option<&Path>),
    edges: (bool, bool),
) -> Result<Vec<u8>, String> {
    match target {
        ArtworkTarget::Keypad(_) => {
            match crate::binding_icons::compose_key_image_over_for(
                model, icon, caption, text, background,
            )? {
                Some(image) => encode_image(model, Part::Key, &image),
                // No free band beside the user's text: the plain text picture.
                None => prepare_button_jpeg_for(
                    model,
                    background,
                    text.unwrap_or(&ButtonText::default()),
                ),
            }
        }
        ArtworkTarget::EncoderZone(zone) => {
            let picture = icon_picture(
                model,
                SectionSpan::single(zone),
                (icon, caption),
                strip_background,
                edges,
            )?;
            encode_image(model, Part::Zone, &picture)
        }
        ArtworkTarget::TouchStripBackground => {
            Err("binding icons cannot replace the touch strip background".into())
        }
    }
}

/// The binding icon picture of touch sections `span` shown as one merged
/// section (see [`prepare_icon_jpeg_over_for`]): drawn once at the merged
/// width over its part of the strip, page indicators last, then sent as each
/// section's share of it, in section order.
///
/// # Errors
/// Sections the model lacks, and picture decoding, drawing or encoding
/// failures.
pub fn prepare_icon_span_jpegs_for(
    model: &DeviceModel,
    span: SectionSpan,
    icon: crate::binding_icons::BindingIcon,
    caption: &str,
    strip_background: Option<&Path>,
    edges: (bool, bool),
) -> Result<Vec<(ArtworkTarget, Vec<u8>)>, String> {
    let picture = icon_picture(model, span, (icon, caption), strip_background, edges)?;
    section_images(model, span, &picture)
}

/// A binding icon over the span's part of the strip (black without one),
/// with the page indicators painted last.
fn icon_picture(
    model: &DeviceModel,
    span: SectionSpan,
    (icon, caption): (crate::binding_icons::BindingIcon, &str),
    strip_background: Option<&Path>,
    (previous, next): (bool, bool),
) -> Result<Pixbuf, String> {
    let overlay =
        crate::binding_icons::compose_span_image_for(model, span, icon, caption, previous, next)?;
    let indicators =
        compose_touchscreen_span_for(model, span, None, None, (previous, next), Duration::ZERO)?;
    composite_over(&indicators, &overlay);
    let section = match strip_background {
        Some(strip) => {
            let strip = prepare_background(
                dimensions_for(model, ArtworkTarget::TouchStripBackground)?,
                strip,
            )?;
            span_section(model, &strip, span)
        }
        None => {
            let black = span_canvas(model, span, false, "touchscreen section")?;
            black.fill(0x000000ff);
            black
        }
    };
    composite_over(&overlay, &section);
    Ok(section)
}

/// Encode a live information picture as a device-ready JPEG for a key or touch
/// section, drawn over `background` (the target's own artwork) when there is one.
pub fn prepare_info_jpeg(
    target: ArtworkTarget,
    value: &crate::info::InfoValue,
    background: Option<&Path>,
    strip_background: Option<&Path>,
) -> Result<Vec<u8>, String> {
    prepare_info_jpeg_at(target, value, background, strip_background, Duration::ZERO)
}

/// [`prepare_info_jpeg`] at `elapsed` into a scrolling title.
pub fn prepare_info_jpeg_at(
    target: ArtworkTarget,
    value: &crate::info::InfoValue,
    background: Option<&Path>,
    strip_background: Option<&Path>,
    elapsed: Duration,
) -> Result<Vec<u8>, String> {
    prepare_info_jpeg_for(
        &PLUS,
        target,
        value,
        (background, strip_background),
        elapsed,
    )
}

/// [`prepare_info_jpeg_at`] for the controls and image sizes of `model`.
pub fn prepare_info_jpeg_for(
    model: &DeviceModel,
    target: ArtworkTarget,
    value: &crate::info::InfoValue,
    (background, strip_background): (Option<&Path>, Option<&Path>),
    elapsed: Duration,
) -> Result<Vec<u8>, String> {
    let _ = dimensions_for(model, target)?;
    match target {
        ArtworkTarget::Keypad(_) => encode_image(
            model,
            Part::Key,
            &crate::info_render::compose_info_image_for(model, value, background, elapsed)?,
        ),
        ArtworkTarget::EncoderZone(zone) => encode_image(
            model,
            Part::Zone,
            &info_picture(
                model,
                SectionSpan::single(zone),
                value,
                (background, strip_background),
                elapsed,
            )?,
        ),
        // An information window (the Neo's) shows the page's reading over
        // its own picture, sent whole like its background.
        ArtworkTarget::TouchStripBackground if model.has_info_window() => encode_image(
            model,
            Part::Strip,
            &crate::info_render::compose_window_image_for(model, value, background, elapsed)?,
        ),
        ArtworkTarget::TouchStripBackground => {
            Err("live information cannot replace the touch strip background".into())
        }
    }
}

/// [`prepare_info_jpeg_for`] for touch sections `span` shown as one merged
/// section: the reading drawn once at the merged width over the merged
/// section's own artwork (else its part of the strip), then sent as each
/// section's share of it, in section order.
///
/// # Errors
/// Sections the model lacks, and picture decoding, drawing or encoding
/// failures.
pub fn prepare_info_span_jpegs_for(
    model: &DeviceModel,
    span: SectionSpan,
    value: &crate::info::InfoValue,
    images: (Option<&Path>, Option<&Path>),
    elapsed: Duration,
) -> Result<Vec<(ArtworkTarget, Vec<u8>)>, String> {
    let picture = info_picture(model, span, value, images, elapsed)?;
    section_images(model, span, &picture)
}

/// A reading drawn over the artwork of `span`, over its part of the strip.
fn info_picture(
    model: &DeviceModel,
    span: SectionSpan,
    value: &crate::info::InfoValue,
    (background, strip_background): (Option<&Path>, Option<&Path>),
    elapsed: Duration,
) -> Result<Pixbuf, String> {
    let overlay = crate::info_render::compose_span_image_for(
        model,
        span,
        value,
        background,
        (false, false),
        elapsed,
    )?;
    over_strip(model, span, &overlay, strip_background)
}

/// Prepare a black JPEG for the target, suitable for the same image command as artwork.
pub fn prepare_clear_jpeg(target: ArtworkTarget) -> Result<Vec<u8>, String> {
    prepare_clear_jpeg_for(&PLUS, target)
}

/// Everything that changes the bytes of a black picture: the size it is
/// uploaded at, after the display's rotation (turning or flipping black leaves
/// black), and the format. The JPEG quality is fixed.
#[derive(Clone, Copy, PartialEq)]
struct Blank {
    size: (u32, u32),
    format: ImageFormat,
}

/// Blank pictures already encoded, oldest first: a page change sends one to
/// every key and section with nothing on it.
static BLANKS: Mutex<Vec<(Blank, Vec<u8>)>> = Mutex::new(Vec::new());
/// More than the keys, strips and sections of every known model take.
const KEPT_BLANKS: usize = 32;

/// [`prepare_clear_jpeg`] at the image sizes and in the image format of `model`.
pub fn prepare_clear_jpeg_for(
    model: &DeviceModel,
    target: ArtworkTarget,
) -> Result<Vec<u8>, String> {
    let size = dimensions_for(model, target)?;
    let part = Part::of(target);
    let blank = Blank {
        size: match rotation_of(model, part) {
            Rotation::Cw90 | Rotation::Ccw90 => (size.height, size.width),
            Rotation::None | Rotation::Rot180 => (size.width, size.height),
        },
        format: model.image_format,
    };
    let kept = || BLANKS.lock().unwrap_or_else(|poison| poison.into_inner());
    if let Some((_, bytes)) = kept().iter().find(|(made, _)| *made == blank) {
        return Ok(bytes.clone());
    }
    let width = i32::try_from(size.width).map_err(|error| error.to_string())?;
    let height = i32::try_from(size.height).map_err(|error| error.to_string())?;
    let image = Pixbuf::new(Colorspace::Rgb, false, 8, width, height)
        .ok_or_else(|| "could not allocate clear image".to_string())?;
    image.fill(0x000000ff);
    // Encoded without the lock: another thread may make the same one meanwhile.
    let bytes = encode_image(model, part, &image)?;
    let mut blanks = kept();
    if blanks.iter().all(|(made, _)| *made != blank) {
        if blanks.len() == KEPT_BLANKS {
            blanks.remove(0);
        }
        blanks.push((blank, bytes.clone()));
    }
    Ok(bytes)
}

/// [`prepare_clear_jpeg_for`] for touch sections `span`: black on each.
///
/// # Errors
/// Sections the model lacks, and allocation or encoding failures.
pub fn prepare_clear_span_jpegs_for(
    model: &DeviceModel,
    span: SectionSpan,
) -> Result<Vec<(ArtworkTarget, Vec<u8>)>, String> {
    let image = span_canvas(model, span, false, "clear image")?;
    image.fill(0x000000ff);
    section_images(model, span, &image)
}

/// Encode JPEG bytes into zero-padded, fixed-size output reports for the target.
pub fn encode_reports(target: ArtworkTarget, jpeg: &[u8]) -> Result<Vec<OutputReport>, String> {
    encode_reports_for(&PLUS, target, jpeg)
}

/// Where a touch section's partial image goes, as `(x, y, width, height)`.
/// Logical strip coordinates unless the model wants them in the rotated
/// portrait frame of the uploaded image.
pub fn zone_window(model: &DeviceModel, zone: u8) -> (u16, u16, u16, u16) {
    let (x, width, height) = (
        model.zone_x(zone) as u16,
        model.zone_px().0 as u16,
        model.zone_px().1 as u16,
    );
    if model.partial_window_axis_swap {
        (0, x, height, width)
    } else {
        (x, 0, width, height)
    }
}

/// [`encode_reports`] with the report layout and image sizes of `model`,
/// through the handler of its protocol family; `image` is encoded in the
/// model's format (JPEG, or BMP for a Legacy Mini).
pub fn encode_reports_for(
    model: &DeviceModel,
    target: ArtworkTarget,
    image: &[u8],
) -> Result<Vec<OutputReport>, String> {
    crate::protocol::protocol_for(model.family).encode_reports(model, target, image)
}

/// The Expanded family's image reports: 0x02, then 0x07 for a key,
/// 0x0B / 0x0C for the strip window and its sections, or 0x08 (Update Full
/// Screen Image) for a keypad background, which Elgato's Classic page lays out
/// like a key image whose key index byte is reserved (0).
pub(crate) fn encode_expanded_reports(
    model: &DeviceModel,
    target: ArtworkTarget,
    jpeg: &[u8],
) -> Result<Vec<OutputReport>, String> {
    let _ = dimensions_for(model, target)?;
    if jpeg.is_empty() {
        return Err("JPEG payload must not be empty".into());
    }
    let report_size = model.image_report_len;
    let (command, header_size) = match target {
        ArtworkTarget::Keypad(_) => (0x07, model.key_header_len),
        ArtworkTarget::TouchStripBackground if !model.has_strip() => (0x08, model.key_header_len),
        ArtworkTarget::TouchStripBackground => (0x0b, model.key_header_len),
        ArtworkTarget::EncoderZone(_) => (0x0c, model.zone_header_len),
    };
    let chunk_capacity = report_size - header_size;
    let count = jpeg
        .len()
        .checked_add(chunk_capacity - 1)
        .ok_or_else(|| "JPEG payload length overflow".to_string())?
        / chunk_capacity;
    if count > usize::from(u16::MAX) + 1 {
        return Err("image requires too many chunks".into());
    }
    let key_index = match target {
        ArtworkTarget::Keypad(n) => Some(n - 1),
        _ => None,
    };
    let window = match target {
        ArtworkTarget::EncoderZone(n) => Some(zone_window(model, n)),
        _ => None,
    };
    let mut reports = Vec::with_capacity(count);
    for (index, chunk) in jpeg.chunks(chunk_capacity).enumerate() {
        let index = u16::try_from(index).map_err(|error| error.to_string())?;
        let length = u16::try_from(chunk.len()).map_err(|error| error.to_string())?;
        let mut report = vec![0; report_size];
        report[0] = 0x02;
        report[1] = command;
        if matches!(target, ArtworkTarget::EncoderZone(_)) {
            let (x, y, width, height) = window.unwrap_or_default();
            report[2..4].copy_from_slice(&x.to_le_bytes());
            report[4..6].copy_from_slice(&y.to_le_bytes());
            report[6..8].copy_from_slice(&width.to_le_bytes());
            report[8..10].copy_from_slice(&height.to_le_bytes());
            report[10] = u8::from(index as usize + 1 == count);
            report[11..13].copy_from_slice(&index.to_le_bytes());
            report[13..15].copy_from_slice(&length.to_le_bytes());
            report[15] = 0;
        } else {
            report[2] = key_index.unwrap_or(0);
            report[3] = u8::from(index as usize + 1 == count);
            report[4..6].copy_from_slice(&length.to_le_bytes());
            report[6..8].copy_from_slice(&index.to_le_bytes());
        }
        report[header_size..header_size + chunk.len()].copy_from_slice(chunk);
        reports.push(OutputReport(report));
    }
    Ok(reports)
}

#[cfg(test)]
thread_local! {
    /// How many pictures this thread has encoded, for tests.
    static ENCODINGS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(0);

    fn fixture(width: i32, height: i32) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!(
            "image-output-{}-{}.png",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let image = Pixbuf::new(Colorspace::Rgb, false, 8, width, height).unwrap();
        // Left half red and right half blue makes horizontal crop placement observable.
        for y in 0..height {
            for x in 0..width {
                let (red, green, blue) = if x < width / 2 {
                    (255, 0, 0)
                } else {
                    (0, 0, 255)
                };
                image.put_pixel(x as u32, y as u32, red, green, blue, 255);
            }
        }
        image.savev(&path, "png", &[]).unwrap();
        path
    }

    fn pixel(image: &Pixbuf, x: usize, y: usize) -> [u8; 3] {
        let stride = image.rowstride() as usize;
        let channels = image.n_channels() as usize;
        let data = image.read_pixel_bytes();
        let offset = y * stride + x * channels;
        [data[offset], data[offset + 1], data[offset + 2]]
    }

    /// A 10x10 SVG, white on its left half and black on its right half: the
    /// edge between them shows the size it was rasterised at.
    fn split_svg(extension: &str) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!(
            "image-output-{}-{}.{extension}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::write(
            &path,
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10" viewBox="0 0 10 10"><rect width="10" height="10" fill="#000"/><rect width="5" height="10" fill="#fff"/></svg>"##,
        )
        .unwrap();
        path
    }

    /// Mean channel of the pixel at `x` on the middle row.
    fn grey(image: &Pixbuf, x: usize) -> u8 {
        let [red, green, blue] = pixel(image, x, image.height() as usize / 2);
        ((u16::from(red) + u16::from(green) + u16::from(blue)) / 3) as u8
    }

    #[test]
    fn an_svg_is_rasterised_at_the_size_it_is_drawn_at() {
        let key = split_svg("svg");
        let zone = split_svg("SVG");
        let on_key = compose_button_image_for(&PLUS, Some(&key), &ButtonText::default());
        let on_zone = cover_picture_for(&PLUS, ArtworkTarget::EncoderZone(1), &zone);
        fs::remove_file(&key).unwrap();
        fs::remove_file(&zone).unwrap();
        let (on_key, on_zone) = (on_key.unwrap(), on_zone.unwrap());
        assert_eq!((on_key.width(), on_key.height()), (120, 120));
        assert_eq!((on_zone.width(), on_zone.height()), (200, 100));
        // Drawn at the target size the edge stays sharp at the middle; a
        // 10 px picture scaled up would blur it over a dozen pixels.
        for (image, middle) in [(&on_key, 60), (&on_zone, 100)] {
            for x in middle - 6..middle - 1 {
                assert!(grey(image, x) > 245, "white left of the edge at {x}");
            }
            for x in middle + 1..middle + 6 {
                assert!(grey(image, x) < 10, "black right of the edge at {x}");
            }
        }
    }

    #[test]
    fn a_far_too_wide_svg_is_drawn_to_fit_and_still_fills_the_key() {
        let path = split_svg("svg");
        // 2000x10 would need a 24000x120 raster to cover a key; a 2000x1
        // picture is one some loaders cannot draw scaled at all.
        for height in [10, 1] {
            fs::write(
                &path,
                format!(
                    r##"<svg xmlns="http://www.w3.org/2000/svg" width="2000" height="{height}" viewBox="0 0 2000 {height}"><rect width="2000" height="{height}" fill="#fff"/></svg>"##
                ),
            )
            .unwrap();
            let image = cover_picture_for(&PLUS, ArtworkTarget::Keypad(1), &path).unwrap();
            assert_eq!((image.width(), image.height()), (120, 120));
            assert!(grey(&image, 60) > 200, "the white picture fills the key");
        }
        fs::remove_file(&path).unwrap();
    }

    #[test]
    fn svg_files_are_told_by_their_extension_in_any_case() {
        assert!(is_svg(Path::new("images/plugin.svg")));
        assert!(is_svg(Path::new("images/PLUGIN.Svg")));
        assert!(!is_svg(Path::new("images/plugin.png")));
        assert!(!is_svg(Path::new("images/svg")));
    }

    #[test]
    fn a_key_icon_drawn_over_artwork_keeps_the_artwork_in_the_device_jpeg() {
        let source = fixture(120, 120);
        let jpeg = prepare_icon_jpeg_over_for(
            &PLUS,
            ArtworkTarget::Keypad(1),
            crate::binding_icons::BindingIcon::Timer,
            "Timer",
            None,
            (Some(&source), None),
            (false, false),
        );
        fs::remove_file(&source).unwrap();
        let image = Pixbuf::from_read(std::io::Cursor::new(jpeg.unwrap())).unwrap();
        let [red, _, blue] = pixel(&image, 3, 116);
        assert!(red > 200 && blue < 60, "left artwork half: {red}, {blue}");
        let [red, _, blue] = pixel(&image, 116, 116);
        assert!(red < 60 && blue > 200, "right artwork half: {red}, {blue}");
        let amber = (14..64)
            .flat_map(|y| (0..120).map(move |x| (x, y)))
            .filter(|&(x, y)| {
                let [red, green, blue] = pixel(&image, x, y);
                red > 140 && green > 95 && red > blue.saturating_add(50)
            })
            .count();
        assert!(amber > 100, "the icon is drawn over it: {amber}");
    }

    #[test]
    fn touchscreen_indicators_appear_only_at_available_outer_edges() {
        for (previous, next) in [(false, false), (false, true), (true, true), (true, false)] {
            for zone in 1..=4 {
                let image = compose_touchscreen_zone(zone, None, None, previous, next).unwrap();
                assert_eq!((image.width(), image.height()), (200, 100));
                let bytes = image.read_pixel_bytes();
                let alpha = |x: usize, y: usize| {
                    bytes[y * image.rowstride() as usize + x * image.n_channels() as usize + 3]
                };
                assert_eq!(alpha(8, 50), if zone == 1 && previous { 255 } else { 0 });
                assert_eq!(alpha(192, 50), if zone == 4 && next { 255 } else { 0 });
                assert_eq!(alpha(100, 50), 0, "indicators must not cover the center");
            }
        }
    }

    #[test]
    fn touchscreen_indicators_survive_artwork_and_live_value_redraws() {
        let own = fixture(200, 100);
        let strip = fixture(800, 100);
        for reading in ["Volume: 0.20", "Volume: 0.80"] {
            let value = crate::info::parse_volume(reading).unwrap();
            for (zone, x) in [(1, 8), (4, 192)] {
                let image =
                    compose_touchscreen_zone(zone, Some(&own), Some(&value), true, true).unwrap();
                assert_eq!(pixel(&image, x, 50), [255, 255, 255]);
                // The artwork stays visible around the section's object and text.
                assert_eq!(pixel(&image, 100, 2), [0, 0, 255]);
                let jpeg = prepare_touchscreen_zone_jpeg(
                    zone,
                    Some(&own),
                    Some(&strip),
                    Some(&value),
                    true,
                    true,
                )
                .unwrap();
                let device = Pixbuf::from_read(std::io::Cursor::new(jpeg)).unwrap();
                assert!(pixel(&device, x, 50).iter().all(|channel| *channel > 215));
                for (actual, expected) in pixel(&device, 100, 2)
                    .into_iter()
                    .zip(pixel(&image, 100, 2))
                {
                    assert!(actual.abs_diff(expected) < 15);
                }
            }
        }
        fs::remove_file(own).unwrap();
        fs::remove_file(strip).unwrap();
    }

    #[test]
    fn touchscreen_composition_without_indicators_preserves_existing_info_output() {
        let strip = fixture(800, 100);
        let value = crate::info::parse_volume("Volume: 0.45").unwrap();
        for zone in 1..=4 {
            let old =
                prepare_info_jpeg(ArtworkTarget::EncoderZone(zone), &value, None, Some(&strip))
                    .unwrap();
            let new =
                prepare_touchscreen_zone_jpeg(zone, None, Some(&strip), Some(&value), false, false)
                    .unwrap();
            assert_eq!(new, old);
        }
        fs::remove_file(strip).unwrap();
    }

    #[test]
    fn live_sections_keep_the_underlying_strip_in_device_jpegs() {
        let strip = fixture(800, 100);
        let own = fixture(200, 100);
        let value = crate::info::parse_volume("Volume: 0.45").unwrap();
        for zone in 1..=4 {
            let jpeg =
                prepare_info_jpeg(ArtworkTarget::EncoderZone(zone), &value, None, Some(&strip))
                    .unwrap();
            let image = Pixbuf::from_read(std::io::Cursor::new(jpeg)).unwrap();
            assert_eq!((image.width(), image.height()), (200, 100));
            let corner = pixel(&image, 4, 4);
            if zone <= 2 {
                assert!(corner[0] > 240 && corner[2] < 15, "{zone}: {corner:?}");
            } else {
                assert!(corner[2] > 240 && corner[0] < 15, "{zone}: {corner:?}");
            }
        }
        // An assigned section image still takes precedence over the strip.
        let jpeg = prepare_info_jpeg(
            ArtworkTarget::EncoderZone(4),
            &value,
            Some(&own),
            Some(&strip),
        )
        .unwrap();
        let image = Pixbuf::from_read(std::io::Cursor::new(jpeg)).unwrap();
        assert!(pixel(&image, 4, 4)[0] > 240);
        fs::remove_file(strip).unwrap();
        fs::remove_file(own).unwrap();
    }

    fn white_bounds(image: &Pixbuf) -> (usize, usize, usize, usize, usize) {
        let mut bounds = (120, 120, 0, 0, 0);
        for y in 0..120 {
            for x in 0..120 {
                if pixel(image, x, y).iter().all(|channel| *channel > 220) {
                    bounds.0 = bounds.0.min(x);
                    bounds.1 = bounds.1.min(y);
                    bounds.2 = bounds.2.max(x);
                    bounds.3 = bounds.3.max(y);
                    bounds.4 += 1;
                }
            }
        }
        assert!(bounds.4 > 0, "text must produce white pixels");
        bounds
    }

    #[test]
    fn button_text_is_headless_multiline_and_composited_into_jpeg() {
        std::thread::spawn(|| {
            let path = fixture(400, 100);
            let text = ButtonText {
                text: "Hello\nDeck".into(),
                ..ButtonText::default()
            };
            let plain = compose_button_image(Some(&path), &ButtonText::default()).unwrap();
            assert_eq!((plain.width(), plain.height()), (120, 120));
            assert_eq!(pixel(&plain, 0, 60), [255, 0, 0]);
            assert_eq!(pixel(&plain, 119, 60), [0, 0, 255]);
            let composed = compose_button_image(Some(&path), &text).unwrap();
            white_bounds(&composed);
            assert_eq!(pixel(&composed, 0, 60), [255, 0, 0]);
            assert_eq!(pixel(&composed, 119, 60), [0, 0, 255]);
            let decoded = Pixbuf::from_read(std::io::Cursor::new(
                prepare_button_jpeg(Some(&path), &text).unwrap(),
            ))
            .unwrap();
            assert_eq!((decoded.width(), decoded.height()), (120, 120));
            white_bounds(&decoded);
            assert!(pixel(&decoded, 0, 60)[0] > 220);
            assert!(pixel(&decoded, 119, 60)[2] > 220);
            fs::remove_file(path).unwrap();
        })
        .join()
        .unwrap();
    }

    #[test]
    fn physical_alignment_rotation_size_and_family_change_pixels() {
        let mut text = ButtonText {
            text: "Wi\nii".into(),
            font_size: 20,
            ..ButtonText::default()
        };
        for horizontal in [
            HorizontalAlignment::Left,
            HorizontalAlignment::Center,
            HorizontalAlignment::Right,
        ] {
            for vertical in [
                VerticalAlignment::Top,
                VerticalAlignment::Center,
                VerticalAlignment::Bottom,
            ] {
                text.horizontal_alignment = horizontal;
                text.vertical_alignment = vertical;
                let (left, top, right, bottom, _) =
                    white_bounds(&compose_button_image(None, &text).unwrap());
                match horizontal {
                    HorizontalAlignment::Left => assert!(left <= 4),
                    HorizontalAlignment::Center => assert!(left.abs_diff(119 - right) <= 3),
                    HorizontalAlignment::Right => assert!(right >= 115),
                }
                match vertical {
                    VerticalAlignment::Top => assert!(top <= 4),
                    VerticalAlignment::Center => assert!(top.abs_diff(119 - bottom) <= 3),
                    VerticalAlignment::Bottom => assert!(bottom >= 115),
                }
            }
        }
        text.horizontal_alignment = HorizontalAlignment::Center;
        text.vertical_alignment = VerticalAlignment::Center;
        text.text = "Wi".into();
        let horizontal = compose_button_image(None, &text).unwrap();
        let h = white_bounds(&horizontal);
        text.orientation = TextOrientation::Vertical;
        let v = white_bounds(&compose_button_image(None, &text).unwrap());
        assert!((h.2 - h.0).abs_diff(v.3 - v.1) <= 2);
        assert!((h.3 - h.1).abs_diff(v.2 - v.0) <= 2);
        // Clockwise rotation of the entire shaped layout, not stacked glyphs.
        let vertical = compose_button_image(None, &text).unwrap();
        let mut difference = 0usize;
        for y in 0..120 {
            for x in 0..120 {
                difference += usize::from(
                    pixel(&horizontal, x, y)[0].abs_diff(pixel(&vertical, 119 - y, x)[0]) > 80,
                );
            }
        }
        assert!(difference < 160, "rotation mismatch: {difference} pixels");
        text.orientation = TextOrientation::Horizontal;
        text.font_size = 40;
        let large = white_bounds(&compose_button_image(None, &text).unwrap());
        assert!(large.4 > h.4 * 2);
        assert!(large.2 - large.0 > h.2 - h.0);
        text.font_family = "Monospace".into();
        let mono = compose_button_image(None, &text)
            .unwrap()
            .read_pixel_bytes();
        text.font_family = "Serif".into();
        let serif = compose_button_image(None, &text)
            .unwrap()
            .read_pixel_bytes();
        assert_ne!(mono.as_ref(), serif.as_ref());
    }

    #[test]
    fn outline_alpha_and_invalid_render_configuration() {
        let path = fixture(120, 120);
        let white = Pixbuf::new(Colorspace::Rgb, true, 8, 120, 120).unwrap();
        white.fill(0xffffffff);
        white.savev(&path, "png", &[]).unwrap();
        let text = ButtonText {
            text: "Outline".into(),
            ..ButtonText::default()
        };
        let composed = compose_button_image(Some(&path), &text).unwrap();
        assert_eq!(pixel(&composed, 0, 0), [255, 255, 255]);
        let black = (0..120)
            .flat_map(|y| (0..120).map(move |x| (x, y)))
            .filter(|(x, y)| pixel(&composed, *x, *y).iter().all(|value| *value < 20))
            .count();
        assert!(black > 100, "black outline should remain visible on white");
        white.fill(0xff000000);
        white.savev(&path, "png", &[]).unwrap();
        let transparent = compose_button_image(Some(&path), &ButtonText::default()).unwrap();
        assert_eq!(pixel(&transparent, 60, 60), [0, 0, 0]);
        assert!(compose_button_image(
            None,
            &ButtonText {
                font_size: 0,
                ..text.clone()
            }
        )
        .is_err());
        assert!(prepare_button_jpeg(
            None,
            &ButtonText {
                font_family: "".into(),
                ..text
            }
        )
        .is_err());
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn preparation_center_crops_and_outputs_native_size() {
        let path = fixture(400, 100);
        let jpeg = prepare_jpeg(ArtworkTarget::EncoderZone(1), &path).unwrap();
        let decoded = Pixbuf::from_read(std::io::Cursor::new(jpeg)).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (200, 100));
        let left = pixel(&decoded, 0, 50);
        let right = pixel(&decoded, 199, 50);
        assert!(left[0] > left[2], "left edge should be red: {left:?}");
        assert!(right[2] > right[0], "right edge should be blue: {right:?}");
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn backgrounds_are_reused_until_their_file_changes() {
        let path = fixture(400, 100);
        let size = ImageDimensions {
            width: 200,
            height: 100,
        };
        let first = resize_background(size, &path).unwrap();
        // Drawing on one caller's copy never reaches the next caller.
        first.fill(0x00ff00ff);
        let again = resize_background(size, &path).unwrap();
        assert_eq!((again.width(), again.height()), (200, 100));
        assert_eq!(pixel(&again, 0, 50), [255, 0, 0]);
        assert_eq!(pixel(&again, 199, 50), [0, 0, 255]);

        // A rewritten file (here a different size) is decoded again.
        let green = Pixbuf::new(Colorspace::Rgb, false, 8, 300, 150).unwrap();
        green.fill(0x00ff00ff);
        green.savev(&path, "png", &[]).unwrap();
        let changed = resize_background(size, &path).unwrap();
        assert_eq!(pixel(&changed, 100, 50), [0, 255, 0]);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn png_jpeg_and_gif_sources_convert_to_target_sized_decodable_jpegs() {
        let root = std::env::temp_dir().join(format!(
            "image-format-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&root).unwrap();
        let png_path = root.join("source.png");
        Pixbuf::new(Colorspace::Rgb, false, 8, 32, 20)
            .unwrap()
            .savev(&png_path, "png", &[])
            .unwrap();
        let gif_path = root.join("source.gif");
        // A real 1x1 GIF89a fixture; no external fixture or package is needed.
        fs::write(
            &gif_path,
            [
                0x47, 0x49, 0x46, 0x38, 0x39, 0x61, 0x01, 0x00, 0x01, 0x00, 0x80, 0x00, 0x00, 0x00,
                0x00, 0x00, 0xff, 0xff, 0xff, 0x21, 0xf9, 0x04, 0x01, 0x00, 0x00, 0x00, 0x00, 0x2c,
                0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00, 0x02, 0x02, 0x44, 0x01, 0x00,
                0x3b,
            ],
        )
        .unwrap();

        let jpg_path = root.join("source.jpg");
        let jpeg_path = root.join("source.jpeg");
        for path in [&jpg_path, &jpeg_path] {
            Pixbuf::from_file(&png_path)
                .unwrap()
                .savev(path, "jpeg", &[])
                .unwrap();
        }
        for path in [&png_path, &jpg_path, &jpeg_path, &gif_path] {
            let jpeg = prepare_jpeg(ArtworkTarget::Keypad(1), path).unwrap();
            let decoded = Pixbuf::from_read(std::io::Cursor::new(jpeg)).unwrap();
            assert_eq!((decoded.width(), decoded.height()), (120, 120));
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn key_and_full_window_reports_have_correct_headers_and_padding() {
        let one = encode_reports(ArtworkTarget::Keypad(8), &[0x5a; 3]).unwrap();
        assert_eq!(one.len(), 1);
        assert_eq!(&one[0].0[..8], &[2, 7, 7, 1, 3, 0, 0, 0]);
        assert_eq!(&one[0].0[8..11], &[0x5a; 3]);
        assert!(one[0].0[11..].iter().all(|byte| *byte == 0));

        let single = encode_reports(ArtworkTarget::TouchStripBackground, &[1]).unwrap();
        assert_eq!(&single[0].0[..8], &[2, 0x0b, 0, 1, 1, 0, 0, 0]);
        let empty = encode_reports(ArtworkTarget::TouchStripBackground, &[]).unwrap_err();
        assert!(empty.contains("empty"));

        let multi = encode_reports(ArtworkTarget::Keypad(1), &vec![0x31; 1017]).unwrap();
        assert_eq!(multi.len(), 2);
        assert_eq!(&multi[0].0[..8], &[2, 7, 0, 0, 248, 3, 0, 0]);
        assert_eq!(&multi[1].0[..8], &[2, 7, 0, 1, 1, 0, 1, 0]);
        assert!(multi[1].0[9..].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn partial_reports_cover_all_zone_offsets_and_chunk_layout() {
        for (zone, x) in [(1, 0u16), (2, 200), (3, 400), (4, 600)] {
            let reports = encode_reports(ArtworkTarget::EncoderZone(zone), &[0x22; 1009]).unwrap();
            assert_eq!(reports.len(), 2);
            let first = &reports[0].0;
            assert_eq!(first[0..2], [2, 0x0c]);
            assert_eq!(u16::from_le_bytes([first[2], first[3]]), x);
            assert_eq!(u16::from_le_bytes([first[4], first[5]]), 0);
            assert_eq!(u16::from_le_bytes([first[6], first[7]]), 200);
            assert_eq!(u16::from_le_bytes([first[8], first[9]]), 100);
            assert_eq!(&first[10..16], &[0, 0, 0, 240, 3, 0]);
            let last = &reports[1].0;
            assert_eq!(&last[10..15], &[1, 1, 0, 1, 0]);
            assert_eq!(last[16], 0x22);
            assert!(last[17..].iter().all(|byte| *byte == 0));
        }
    }

    #[test]
    fn invalid_targets_and_black_clear_jpeg_are_handled() {
        assert!(dimensions(ArtworkTarget::Keypad(0)).is_err());
        assert!(dimensions(ArtworkTarget::Keypad(9)).is_err());
        assert!(dimensions(ArtworkTarget::EncoderZone(5)).is_err());
        assert!(encode_reports(ArtworkTarget::EncoderZone(5), &[1]).is_err());
        let bytes = prepare_clear_jpeg(ArtworkTarget::Keypad(1)).unwrap();
        let black = Pixbuf::from_read(std::io::Cursor::new(bytes)).unwrap();
        assert_eq!((black.width(), black.height()), (120, 120));
        let pixel = pixel(&black, 60, 60);
        assert!(
            pixel[0] < 8 && pixel[1] < 8 && pixel[2] < 8,
            "expected black pixel, got {pixel:?}"
        );
    }

    /// 3x2 picture whose pixel (x, y) has red = 10 * x + y.
    fn numbered() -> Pixbuf {
        let image = Pixbuf::new(Colorspace::Rgb, false, 8, 3, 2).unwrap();
        for y in 0..2 {
            for x in 0..3 {
                image.put_pixel(x, y, (10 * x + y) as u8, 0, 0, 255);
            }
        }
        image
    }

    #[test]
    fn rotating_counterclockwise_moves_the_top_left_pixel_to_the_bottom_left() {
        let turned = rotated(&numbered(), Rotation::Ccw90).unwrap();
        assert_eq!((turned.width(), turned.height()), (2, 3));
        // Source (x, y) lands at (y, width - 1 - x).
        for (x, y) in [(0, 0), (2, 0), (0, 1), (2, 1)] {
            assert_eq!(pixel(&turned, y, 2 - x)[0], (10 * x + y) as u8);
        }
    }

    #[test]
    fn no_rotation_leaves_the_pixels_alone() {
        let same = rotated(&numbered(), Rotation::None).unwrap();
        assert_eq!((same.width(), same.height()), (3, 2));
        assert_eq!(pixel(&same, 2, 1)[0], 21);
    }

    #[test]
    fn flip_y_mirrors_a_key_after_rotation() {
        static FLIPPED: DeviceModel = DeviceModel {
            key_flip_y: true,
            ..crate::device_model::PLUS_XL
        };
        let turned = orient(&crate::device_model::PLUS_XL, Part::Key, &numbered()).unwrap();
        let flipped = orient(&FLIPPED, Part::Key, &numbered()).unwrap();
        assert_eq!(pixel(&flipped, 0, 0)[0], pixel(&turned, 0, 2)[0]);
    }

    #[test]
    fn zone_window_is_logical_unless_the_axes_swap() {
        use crate::device_model::PLUS_XL;
        assert_eq!(zone_window(&PLUS, 4), (600, 0, 200, 100));
        assert_eq!(zone_window(&PLUS_XL, 6), (1000, 0, 200, 100));
        let swapped = DeviceModel {
            partial_window_axis_swap: true,
            ..PLUS_XL
        };
        assert_eq!(zone_window(&swapped, 6), (0, 1000, 100, 200));
    }

    /// Runs `run` and counts the pictures this thread encoded meanwhile.
    fn encoding<T>(run: impl FnOnce() -> T) -> (T, usize) {
        let before = ENCODINGS.with(std::cell::Cell::get);
        let result = run();
        (result, ENCODINGS.with(std::cell::Cell::get) - before)
    }

    /// The blank picture of `target`, encoded now from a black picture.
    fn encoded_black(model: &DeviceModel, target: ArtworkTarget) -> Vec<u8> {
        let size = dimensions_for(model, target).unwrap();
        let image = Pixbuf::new(
            Colorspace::Rgb,
            false,
            8,
            size.width as i32,
            size.height as i32,
        )
        .unwrap();
        image.fill(0x000000ff);
        encode_image(model, Part::of(target), &image).unwrap()
    }

    #[test]
    fn a_blank_picture_is_encoded_once_and_reused() {
        // A key size no other test uses, so this blank is this test's own.
        let model = DeviceModel {
            key_px: 121,
            ..PLUS
        };
        let blank = |key| prepare_clear_jpeg_for(&model, ArtworkTarget::Keypad(key)).unwrap();
        let (first, encoded) = encoding(|| blank(1));
        assert_eq!(encoded, 1);
        let (second, encoded) = encoding(|| blank(2));
        assert_eq!(encoded, 0, "the second blank key is not encoded again");
        assert!(first == second);
        assert!(first == encoded_black(&model, ArtworkTarget::Keypad(1)));
    }

    #[test]
    fn a_kept_blank_has_the_bytes_of_a_black_picture_encoded_for_its_model() {
        // The same sizes as other models, in another format or orientation.
        let bitmap = DeviceModel {
            image_format: ImageFormat::Bmp,
            ..PLUS
        };
        let turned = DeviceModel {
            strip: PLUS.strip.map(|strip| crate::device_model::StripSpec {
                rotation: Rotation::Cw90,
                ..strip
            }),
            ..PLUS
        };
        let models: Vec<&DeviceModel> = DeviceModel::connectable()
            .map(|model| model as &DeviceModel)
            .chain([&bitmap, &turned])
            .collect();
        // Twice over, so that every one is compared once it is kept.
        for model in models.iter().chain(models.iter()) {
            let mut targets = vec![ArtworkTarget::Keypad(1)];
            if dimensions_for(model, ArtworkTarget::TouchStripBackground).is_ok() {
                targets.push(ArtworkTarget::TouchStripBackground);
            }
            if model.zones() > 0 {
                targets.push(ArtworkTarget::EncoderZone(1));
            }
            for target in targets {
                assert!(
                    prepare_clear_jpeg_for(model, target).unwrap() == encoded_black(model, target),
                    "{} {target:?} {:?}",
                    model.id,
                    model.image_format
                );
            }
        }
        let strip =
            |model| prepare_clear_jpeg_for(model, ArtworkTarget::TouchStripBackground).unwrap();
        assert!(strip(&PLUS) != strip(&turned) && strip(&PLUS) != strip(&bitmap));
        assert!(prepare_clear_jpeg_for(&PLUS, ArtworkTarget::Keypad(99)).is_err());
    }

    #[test]
    fn the_kept_blanks_are_bounded() {
        for side in 0..3 * KEPT_BLANKS as u32 {
            let model = DeviceModel {
                key_px: 130 + side,
                ..PLUS
            };
            let target = ArtworkTarget::Keypad(1);
            assert!(
                prepare_clear_jpeg_for(&model, target).unwrap() == encoded_black(&model, target)
            );
        }
        assert!(BLANKS.lock().unwrap().len() <= KEPT_BLANKS);
    }
}
