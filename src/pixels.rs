//! What the modules that draw device pictures share: the conversions between
//! cairo surfaces and gdk-pixbuf, the compositing on top of each other, the
//! shadow stamps and the rounded rectangle.

use gtk::{
    cairo::{self, Context},
    gdk_pixbuf::{Colorspace, InterpType, Pixbuf},
    glib,
};
use std::f64::consts::PI;

/// The pixels of an RGB or RGBA pixbuf as cairo's ARGB32: native-endian,
/// premultiplied, `width * 4` bytes to the row.
///
/// # Errors
/// A picture whose pixels cannot be counted.
pub(crate) fn premultiplied_argb(image: &Pixbuf) -> Result<Vec<u8>, String> {
    let (width, height) = (image.width(), image.height());
    let stride = usize::try_from(image.rowstride()).map_err(|error| error.to_string())?;
    let channels = usize::try_from(image.n_channels()).map_err(|error| error.to_string())?;
    let bytes = image.read_pixel_bytes();
    let capacity = usize::try_from(width * height * 4).map_err(|error| error.to_string())?;
    let mut argb = Vec::with_capacity(capacity);
    for y in 0..usize::try_from(height).map_err(|error| error.to_string())? {
        for x in 0..usize::try_from(width).map_err(|error| error.to_string())? {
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
            argb.extend_from_slice(&pixel.to_ne_bytes());
        }
    }
    Ok(argb)
}

/// A drawn ARGB32 surface as an RGBA pixbuf of straight (not premultiplied)
/// channels.
///
/// # Errors
/// A surface whose pixels cannot be borrowed.
pub(crate) fn rgba_pixbuf(surface: &mut cairo::ImageSurface) -> Result<Pixbuf, String> {
    let (width, height) = (surface.width(), surface.height());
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
        &glib::Bytes::from_owned(rgba),
        Colorspace::Rgb,
        true,
        8,
        width,
        height,
        width * 4,
    ))
}

/// A drawn RGB24 surface as an opaque RGB pixbuf.
///
/// # Errors
/// A surface whose pixels cannot be borrowed.
pub(crate) fn rgb_pixbuf(surface: &mut cairo::ImageSurface) -> Result<Pixbuf, String> {
    let (width, height) = (surface.width(), surface.height());
    let data = surface.data().map_err(|error| error.to_string())?;
    let mut rgb = Vec::with_capacity((width * height * 3) as usize);
    for pixel in data.as_chunks::<4>().0 {
        // RGB24 is native-endian 0x00RRGGBB.
        rgb.extend_from_slice(&u32::from_ne_bytes(*pixel).to_be_bytes()[1..]);
    }
    Ok(Pixbuf::from_bytes(
        &glib::Bytes::from_owned(rgb),
        Colorspace::Rgb,
        false,
        8,
        width,
        height,
        width * 3,
    ))
}

/// Composite `over` onto the whole of `under`, pixel for pixel from their top
/// left corners.
pub(crate) fn composite_over(over: &Pixbuf, under: &Pixbuf) {
    over.composite(
        under,
        0,
        0,
        under.width(),
        under.height(),
        0.0,
        0.0,
        1.0,
        1.0,
        InterpType::Nearest,
        255,
    );
}

/// `image` over black, as a new opaque picture of its size; `None` when that
/// cannot be allocated.
pub(crate) fn flattened_on_black(image: &Pixbuf) -> Option<Pixbuf> {
    let flat = Pixbuf::new(Colorspace::Rgb, false, 8, image.width(), image.height())?;
    flat.fill(0x000000ff);
    composite_over(image, &flat);
    Some(flat)
}

/// One stamp of a shape under itself: the offset in the context's units, the
/// colour and its alpha.
pub(crate) type Stamp = ((f64, f64), (f64, f64, f64), f64);

/// Stamp the silhouette of `shape`, a group popped from `cairo`, once for each
/// of `stamps`, then paint the shape itself over them. The source and the clip
/// of `cairo` are restored.
///
/// # Errors
/// Returns cairo drawing failures.
pub(crate) fn stamp_under(
    cairo: &Context,
    shape: &cairo::Pattern,
    stamps: &[Stamp],
) -> Result<(), cairo::Error> {
    // Each stamp composites a whole-canvas mask, so the stamps cost far more
    // than the drawing. Clip them to the ink plus the farthest stamp: outside
    // that the mask is transparent, so the pixels are the same.
    cairo.save()?;
    let mut margin = (0.0f64, 0.0f64);
    for ((x, y), _, _) in stamps {
        let (x, y) = cairo.user_to_device_distance(*x, *y)?;
        margin = (margin.0.max(x.abs()), margin.1.max(y.abs()));
    }
    let shown = match ink_extents(shape, cairo.matrix()) {
        Some(Some((x, y, width, height))) => {
            // Filtering a fractional offset reads one pixel past the shape.
            let (grow_x, grow_y) = (margin.0.ceil() + 2.0, margin.1.ceil() + 2.0);
            // A scaled context stamps as over the whole canvas, whatever path
            // the caller left on it (drawing text leaves one): set it aside, or
            // it would join the clip. (An unscaled one takes it in.)
            let left = (cairo.matrix() != cairo::Matrix::identity())
                .then(|| cairo.copy_path())
                .transpose()?;
            if left.is_some() {
                cairo.new_path();
            }
            // The box is in device space. The path stays there when `restore`
            // brings the transform back together with the very inverse the
            // stamps are drawn with, which setting it again would compute anew.
            cairo.save()?;
            cairo.identity_matrix();
            cairo.rectangle(
                x - grow_x,
                y - grow_y,
                width + 2.0 * grow_x,
                height + 2.0 * grow_y,
            );
            cairo.restore()?;
            cairo.clip();
            if let Some(left) = &left {
                cairo.append_path(left);
            }
            true
        }
        // Nothing was drawn, so there is nothing to shadow.
        Some(None) => false,
        // Not a readable image group: shadow the whole canvas as before.
        None => true,
    };
    #[cfg(test)]
    if shown {
        STAMPED.with(|area| area.set(device_size(cairo)));
    }
    let result = (|| {
        if !shown {
            return Ok(());
        }
        for ((x, y), colour, alpha) in stamps {
            cairo.save()?;
            cairo.translate(*x, *y);
            cairo.set_source_rgba(colour.0, colour.1, colour.2, *alpha);
            let stamped = cairo.mask(shape);
            cairo.restore()?;
            stamped?;
        }
        cairo.set_source(shape)?;
        cairo.paint()
    })();
    cairo.restore()?;
    result
}

#[cfg(test)]
thread_local! {
    /// The size, in device pixels, of the area the last stamps of this thread
    /// were composited over.
    static STAMPED: std::cell::Cell<(f64, f64)> = const { std::cell::Cell::new((0.0, 0.0)) };
    /// Set while this thread stamps every shape over the whole canvas.
    static WHOLE_CANVAS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The width and height of `cairo`'s clip in device units.
#[cfg(test)]
fn device_size(cairo: &Context) -> (f64, f64) {
    cairo.save().unwrap();
    cairo.identity_matrix();
    let (left, top, right, bottom) = cairo.clip_extents().unwrap();
    cairo.restore().unwrap();
    (right - left, bottom - top)
}

/// Run `run` with every shape stamped on this thread over the whole canvas,
/// never clipped to its ink, so a test can compare the two.
#[cfg(test)]
pub(crate) fn over_the_whole_canvas<T>(run: impl FnOnce() -> T) -> T {
    WHOLE_CANVAS.with(|whole| whole.set(true));
    let result = run();
    WHOLE_CANVAS.with(|whole| whole.set(false));
    result
}

/// The device-space box of the visible pixels of a group that is drawn back
/// under `transform`: `None` when it cannot be told (not an image group, or
/// popped under another transform), `Some(None)` when nothing in it is visible.
fn ink_extents(
    picture: &cairo::Pattern,
    transform: cairo::Matrix,
) -> Option<Option<(f64, f64, f64, f64)>> {
    #[cfg(test)]
    if WHOLE_CANVAS.with(std::cell::Cell::get) {
        return None;
    }
    let pattern = cairo::SurfacePattern::try_from(picture.clone()).ok()?;
    let surface = cairo::ImageSurface::try_from(pattern.surface().ok()?).ok()?;
    // A group's pattern keeps the transform it was popped under. Drawn back
    // under the same one, on a surface with no device scale, pattern space is
    // device space: a stamp moves what it masks by its own offset and no more,
    // whatever the transform does to the drawing.
    let in_device_space = pattern.matrix() == transform && surface.device_scale() == (1.0, 1.0);
    if surface.format() != cairo::Format::ARgb32 || !in_device_space {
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

/// Add a rectangle with round corners to the path.
pub(crate) fn rounded(cairo: &Context, x: f64, y: f64, width: f64, height: f64, radius: f64) {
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

#[cfg(test)]
mod tests {
    use super::*;

    /// What a pixbuf row is padded with: it must never reach a picture.
    const PADDING: u8 = 0xEE;

    /// A 32-bit cairo surface holding `pixels`, `width` of them to the row.
    fn surface(format: cairo::Format, width: i32, pixels: &[u32]) -> cairo::ImageSurface {
        let data: Vec<u8> = pixels
            .iter()
            .flat_map(|pixel| pixel.to_ne_bytes())
            .collect();
        let height = pixels.len() as i32 / width;
        cairo::ImageSurface::create_for_data(data, format, width, height, width * 4).unwrap()
    }

    /// A pixbuf of `rows`, each padded to a multiple of four bytes.
    fn picture<const N: usize>(width: i32, rows: &[&[[u8; N]]]) -> Pixbuf {
        let stride = (width as usize * N).div_ceil(4) * 4;
        let mut data = Vec::new();
        for row in rows {
            assert_eq!(row.len(), width as usize);
            data.extend(row.iter().flatten());
            data.resize(data.len().div_ceil(stride) * stride, PADDING);
        }
        Pixbuf::from_bytes(
            &glib::Bytes::from_owned(data),
            Colorspace::Rgb,
            N == 4,
            8,
            width,
            rows.len() as i32,
            stride as i32,
        )
    }

    /// The pixels of `image`, row after row, without the padding.
    fn pixels(image: &Pixbuf) -> Vec<u8> {
        let bytes = image.read_pixel_bytes();
        let row = (image.width() * image.n_channels()) as usize;
        bytes
            .chunks(image.rowstride() as usize)
            .flat_map(|line| &line[..row])
            .copied()
            .collect()
    }

    fn argb(data: &[u8]) -> Vec<u32> {
        data.as_chunks::<4>()
            .0
            .iter()
            .map(|pixel| u32::from_ne_bytes(*pixel))
            .collect()
    }

    fn layout(image: &Pixbuf) -> (i32, i32, i32, bool) {
        (
            image.width(),
            image.height(),
            image.rowstride(),
            image.has_alpha(),
        )
    }

    #[test]
    fn premultiplied_argb_of_one_opaque_pixel() {
        let image = picture(1, &[&[[10, 20, 30]]]);
        assert_eq!(argb(&premultiplied_argb(&image).unwrap()), [0xFF0A_141E]);
    }

    #[test]
    fn premultiplied_argb_skips_the_row_padding() {
        let image = picture(
            3,
            &[
                &[[1, 2, 3], [4, 5, 6], [7, 8, 9]],
                &[[10, 11, 12], [13, 14, 15], [16, 17, 18]],
            ],
        );
        assert_eq!(image.rowstride(), 12);
        assert_eq!(
            argb(&premultiplied_argb(&image).unwrap()),
            [
                0xFF01_0203,
                0xFF04_0506,
                0xFF07_0809,
                0xFF0A_0B0C,
                0xFF0D_0E0F,
                0xFF10_1112,
            ]
        );
    }

    #[test]
    fn premultiplied_argb_scales_colours_by_alpha_and_rounds_down() {
        // Transparent, partly transparent (3 * 128 / 255 is 1.5) and opaque.
        let image = picture(
            3,
            &[&[[200, 100, 50, 0], [3, 200, 255, 128], [3, 200, 255, 255]]],
        );
        assert_eq!(
            argb(&premultiplied_argb(&image).unwrap()),
            [0x0000_0000, 0x8001_6480, 0xFF03_C8FF]
        );
    }

    #[test]
    fn rgba_pixbuf_of_one_transparent_pixel_is_blank() {
        let mut drawn = surface(cairo::Format::ARgb32, 1, &[0x0010_2030]);
        let image = rgba_pixbuf(&mut drawn).unwrap();
        assert_eq!(layout(&image), (1, 1, 4, true));
        assert_eq!(pixels(&image), [0, 0, 0, 0]);
    }

    #[test]
    fn rgba_pixbuf_undoes_the_premultiplication_and_rounds_down() {
        // Partly transparent (64 * 255 / 128 is 127.5), a colour above its
        // alpha (stops at full), opaque, then the same on a second row.
        let row = [0x8040_0180, 0x0A14_000B, 0xFF0A_141E];
        let mut drawn = surface(cairo::Format::ARgb32, 3, &[row, row].concat());
        let image = rgba_pixbuf(&mut drawn).unwrap();
        assert_eq!(layout(&image), (3, 2, 12, true));
        let row = [127, 1, 255, 128, 255, 0, 255, 10, 10, 20, 30, 255];
        assert_eq!(pixels(&image), [row, row].concat());
    }

    #[test]
    fn rgb_pixbuf_drops_the_unused_byte() {
        let mut drawn = surface(cairo::Format::Rgb24, 1, &[0xAB0A_141E]);
        let image = rgb_pixbuf(&mut drawn).unwrap();
        assert_eq!(layout(&image), (1, 1, 3, false));
        assert_eq!(pixels(&image), [10, 20, 30]);
    }

    #[test]
    fn rgb_pixbuf_rows_of_an_odd_width_are_not_padded() {
        let mut drawn = surface(
            cairo::Format::Rgb24,
            3,
            &[
                0x0001_0203,
                0x0004_0506,
                0x0007_0809,
                0x000A_0B0C,
                0x000D_0E0F,
                0x0010_1112,
            ],
        );
        let image = rgb_pixbuf(&mut drawn).unwrap();
        assert_eq!(layout(&image), (3, 2, 9, false));
        assert_eq!(
            image.read_pixel_bytes().as_ref(),
            (1..=18).collect::<Vec<u8>>()
        );
    }

    #[test]
    fn composite_over_keeps_what_shows_through() {
        let over = picture(2, &[&[[255, 0, 0, 255], [0, 255, 0, 0]]]);
        let under = picture(2, &[&[[0, 0, 0], [100, 100, 100]]]).copy().unwrap();
        composite_over(&over, &under);
        assert_eq!(pixels(&under), [255, 0, 0, 100, 100, 100]);
        let partly = picture(1, &[&[[255, 255, 255, 51]]]);
        let black = picture(1, &[&[[0, 0, 0]]]).copy().unwrap();
        composite_over(&partly, &black);
        assert_eq!(pixels(&black), [51, 51, 51]);
    }

    #[test]
    fn composite_over_covers_the_picture_below_from_its_top_left() {
        let over = picture(
            3,
            &[
                &[[1, 2, 3], [4, 5, 6], [7, 8, 9]],
                &[[10, 11, 12], [13, 14, 15], [16, 17, 18]],
            ],
        );
        let under = picture(1, &[&[[0, 0, 0]]]).copy().unwrap();
        composite_over(&over, &under);
        assert_eq!(pixels(&under), [1, 2, 3]);
    }

    #[test]
    fn flattened_on_black_is_opaque_and_leaves_its_picture_alone() {
        let image = picture(
            3,
            &[&[[10, 20, 30, 255], [200, 100, 50, 0], [255, 255, 255, 51]]],
        );
        let flat = flattened_on_black(&image).unwrap();
        assert_eq!(layout(&flat), (3, 1, 12, false));
        assert_eq!(pixels(&flat), [10, 20, 30, 0, 0, 0, 51, 51, 51]);
        assert_eq!(pixels(&image)[4..8], [200, 100, 50, 0]);
    }

    #[test]
    fn flattened_on_black_copies_an_opaque_picture() {
        let image = picture(1, &[&[[10, 20, 30]]]);
        let flat = flattened_on_black(&image).unwrap();
        assert_eq!(layout(&flat), (1, 1, 4, false));
        assert_eq!(pixels(&flat), [10, 20, 30]);
    }

    /// Stamps a 2x2 green square at (1, 1) of an 8x4 canvas.
    fn stamped(
        setup: impl FnOnce(&Context),
        draw: bool,
        stamps: &[Stamp],
        after: impl FnOnce(&Context),
    ) -> Vec<u32> {
        let mut target = cairo::ImageSurface::create(cairo::Format::ARgb32, 8, 4).unwrap();
        {
            let cairo = Context::new(&target).unwrap();
            setup(&cairo);
            cairo.push_group();
            if draw {
                cairo.set_source_rgb(0.0, 1.0, 0.0);
                cairo.rectangle(1.0, 1.0, 2.0, 2.0);
                cairo.fill().unwrap();
            }
            let shape = cairo.pop_group().unwrap();
            stamp_under(&cairo, &shape, stamps).unwrap();
            after(&cairo);
        }
        let data = target.data().unwrap().to_vec();
        argb(&data)
    }

    const RED: u32 = 0xFFFF_0000;
    const GREEN: u32 = 0xFF00_FF00;
    const BLUE: u32 = 0xFF00_00FF;

    #[test]
    fn stamps_lie_under_the_shape_in_their_colour() {
        let red: Stamp = ((1.0, 0.0), (1.0, 0.0, 0.0), 1.0);
        let canvas = stamped(|_| {}, true, &[red], |_| {});
        let row = [0, GREEN, GREEN, RED, 0, 0, 0, 0];
        assert_eq!(canvas, [[0; 8], row, row, [0; 8]].concat());
    }

    /// What a case does to a context.
    type Setup<'a> = &'a dyn Fn(&Context);

    /// A small shape stamped on a 100 px canvas with a gradient, under
    /// `transform`, after `left` had its turn with the context (a path there
    /// stays, as drawing text does not consume it): the pixels, and the size of
    /// the area stamped over.
    fn shadowed(transform: Setup, left: Setup) -> (Vec<u32>, (f64, f64)) {
        let mut target = cairo::ImageSurface::create(cairo::Format::Rgb24, 100, 100).unwrap();
        {
            let cairo = Context::new(&target).unwrap();
            let gradient = cairo::LinearGradient::new(0.0, 0.0, 100.0, 70.0);
            gradient.add_color_stop_rgb(0.0, 0.9, 0.3, 0.1);
            gradient.add_color_stop_rgb(1.0, 0.1, 0.5, 0.9);
            cairo.set_source(&gradient).unwrap();
            cairo.paint().unwrap();
            transform(&cairo);
            cairo.push_group();
            cairo.set_source_rgb(0.0, 1.0, 0.0);
            cairo.arc(30.3, 40.7, 6.5, 0.0, 2.0 * PI);
            cairo.fill().unwrap();
            let shape = cairo.pop_group().unwrap();
            left(&cairo);
            let stamps: Vec<Stamp> = (0..12)
                .map(|step| {
                    let angle = f64::from(step) * PI / 6.0;
                    (
                        (angle.cos() * 2.3, angle.sin() * 2.3 + 0.6),
                        (0.0, 0.0, 0.0),
                        0.3,
                    )
                })
                .collect();
            stamp_under(&cairo, &shape, &stamps).unwrap();
        }
        let data = target.data().unwrap().to_vec();
        (argb(&data), STAMPED.with(std::cell::Cell::get))
    }

    #[test]
    fn stamps_cover_only_what_the_shape_reaches_under_any_transform() {
        let transforms: [(&str, Setup); 8] = [
            ("none", &|_| {}),
            ("a Classic key", &|cairo| cairo.scale(0.6, 0.6)),
            ("a Mini key", &|cairo| {
                cairo.scale(80.0 / 120.0, 80.0 / 120.0)
            }),
            ("an XL key", &|cairo| cairo.scale(0.8, 0.8)),
            ("a + XL key", &|cairo| {
                cairo.scale(112.0 / 120.0, 112.0 / 120.0)
            }),
            ("uneven and between pixels", &|cairo| {
                cairo.translate(12.3, -4.7);
                cairo.scale(1.4, 0.9);
            }),
            ("turned", &|cairo| cairo.rotate(0.3)),
            ("mirrored", &|cairo| {
                cairo.translate(100.0, 0.0);
                cairo.scale(-1.0, 1.0);
            }),
        ];
        for (name, transform) in transforms {
            let (whole, _) = over_the_whole_canvas(|| shadowed(transform, &|_| {}));
            let (clipped, (width, height)) = shadowed(transform, &|_| {});
            assert!(clipped == whole, "{name}: the pixels differ");
            // The 13 px disc, its stamps and a margin: far from the canvas.
            assert!(
                width <= 36.0 && height <= 36.0,
                "{name}: stamped over {width}x{height}"
            );
        }
    }

    #[test]
    fn a_path_left_on_a_scaled_canvas_leaves_the_stamps_alone() {
        let scaled: Setup = &|cairo| cairo.scale(0.8, 0.8);
        // Wound against the area stamped, over the shape and its shadow.
        let holed: Setup = &|cairo| {
            cairo.move_to(20.0, 35.0);
            cairo.line_to(20.0, 60.0);
            cairo.line_to(45.0, 60.0);
            cairo.line_to(45.0, 35.0);
            cairo.close_path();
        };
        let (whole, _) = over_the_whole_canvas(|| shadowed(scaled, holed));
        let (clipped, (width, height)) = shadowed(scaled, holed);
        assert!(clipped == whole, "the pixels differ");
        assert!(width <= 36.0 && height <= 36.0, "{width}x{height}");
    }

    #[test]
    fn stamps_are_not_clipped_where_the_ink_cannot_be_placed() {
        // (device scale, shift between popping the shape and stamping it)
        for (scale, shift) in [(2.0, 0.0), (1.0, 40.0)] {
            let shot = || {
                let mut target =
                    cairo::ImageSurface::create(cairo::Format::Rgb24, 200, 200).unwrap();
                target.set_device_scale(scale, scale);
                {
                    let cairo = Context::new(&target).unwrap();
                    cairo.set_source_rgb(0.5, 0.5, 0.5);
                    cairo.paint().unwrap();
                    cairo.push_group();
                    cairo.set_source_rgb(0.0, 1.0, 0.0);
                    cairo.arc(30.3, 40.7, 6.5, 0.0, 2.0 * PI);
                    cairo.fill().unwrap();
                    let shape = cairo.pop_group().unwrap();
                    cairo.translate(shift, 0.0);
                    stamp_under(&cairo, &shape, &[((2.0, 2.0), (0.0, 0.0, 0.0), 0.5)]).unwrap();
                }
                let data = target.data().unwrap().to_vec();
                data
            };
            assert!(shot() == over_the_whole_canvas(shot), "{scale} {shift}");
        }
    }

    #[test]
    fn a_shape_with_nothing_in_it_leaves_the_canvas_alone() {
        let red: Stamp = ((1.0, 0.0), (1.0, 0.0, 0.0), 1.0);
        assert_eq!(stamped(|_| {}, false, &[red], |_| {}), [0; 32]);
    }

    #[test]
    fn stamping_restores_the_source_and_the_clip() {
        let red: Stamp = ((1.0, 0.0), (1.0, 0.0, 0.0), 1.0);
        let canvas = stamped(
            |cairo| cairo.set_source_rgb(0.0, 0.0, 1.0),
            true,
            &[red],
            |cairo| cairo.paint().unwrap(),
        );
        assert_eq!(canvas, [BLUE; 32]);
    }

    #[test]
    fn rounded_adds_a_rectangle_with_round_corners() {
        let mut target = cairo::ImageSurface::create(cairo::Format::ARgb32, 10, 8).unwrap();
        {
            let cairo = Context::new(&target).unwrap();
            rounded(&cairo, 1.0, 1.0, 8.0, 6.0, 2.0);
            assert_eq!(cairo.path_extents().unwrap(), (1.0, 1.0, 9.0, 7.0));
            cairo.set_source_rgb(0.0, 1.0, 0.0);
            cairo.fill().unwrap();
        }
        let data = target.data().unwrap().to_vec();
        let canvas = argb(&data);
        assert_eq!(canvas[4 * 10 + 5], GREEN, "the middle");
        assert_eq!(canvas[4 * 10 + 1], GREEN, "the middle of the left side");
        assert!(canvas[10 + 1] >> 24 < 0x80, "the corner is rounded off");
        assert_eq!(canvas[0], 0, "outside");
    }
}
