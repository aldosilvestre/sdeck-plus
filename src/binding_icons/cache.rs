//! Finished realistic pictures kept as pixels, so each is drawn and stamped
//! once however often it is painted.
//!
//! Nothing is painted differently to make a picture: the first painting is the
//! direct one, in a group of the target's own context, and the pixels of that
//! group are kept. They are used again only where a direct painting would make
//! the very same ones: for the same icon and family colour, under the same
//! transform and device transform (where the centre lies between two pixels
//! and where on the canvas), showing the same pixels of the picture (cairo
//! draws it in a group of that size). The ink's alpha, applied when the
//! picture is composited, is not part of it. A target that this cannot say all
//! of is painted directly: a recording surface, whose pixels are not known
//! until it is replayed, a clip that is not one rectangle of whole pixels, a
//! context whose drawing state was changed, and one with a path left on it,
//! which joins the picture's own clip.
//!
//! The store is shared by every thread, locked only to look a picture up or to
//! put one in, never while painting. It needs no invalidation, as everything a
//! picture depends on is in its key, and it drops the pictures used longest ago
//! to stay within [`MAX_PICTURES`] and [`MAX_BYTES`].

use super::BindingIcon;
use gtk::cairo::{self, Context, Format, ImageSurface, SurfaceType};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

/// The most pictures the store holds.
pub(super) const MAX_PICTURES: usize = 256;
/// The most bytes of pixels the store holds.
pub(super) const MAX_BYTES: usize = 8 * 1024 * 1024;
/// A picture with more bytes of pixels than this is not kept.
const MAX_PICTURE_BYTES: usize = MAX_BYTES / 8;

static STORE: Mutex<Store> = Mutex::new(Store::new());

/// Everything the pixels of a finished picture depend on. Numbers are kept as
/// their bits: a kept picture is the same painting, not a near one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Key {
    icon: BindingIcon,
    colour: [u64; 3],
    shadows: bool,
    /// The transform from grid units to device units, and back: cairo keeps
    /// both, and draws gradients and stamps with the second.
    transform: [u64; 12],
    /// The target's device scale and offset.
    device: [u64; 4],
    /// The pixels of the target it shows (left, top, width, height).
    window: [i32; 4],
}

/// A finished picture: the premultiplied ARGB32 rows of its window, without
/// padding.
struct Picture {
    pixels: Vec<u8>,
}

struct Store {
    /// Each picture with when it was last used.
    kept: BTreeMap<Key, (Arc<Picture>, u64)>,
    bytes: usize,
    uses: u64,
}

impl Store {
    const fn new() -> Self {
        Self {
            kept: BTreeMap::new(),
            bytes: 0,
            uses: 0,
        }
    }

    fn get(&mut self, key: &Key) -> Option<Arc<Picture>> {
        self.uses += 1;
        let (picture, used) = self.kept.get_mut(key)?;
        *used = self.uses;
        Some(picture.clone())
    }

    /// Keep `picture`, dropping the ones used longest ago to make room.
    fn insert(&mut self, key: Key, picture: Arc<Picture>) {
        self.uses += 1;
        // Another thread may have drawn the same one meanwhile.
        self.remove(&key);
        while self.kept.len() >= MAX_PICTURES || self.bytes + picture.pixels.len() > MAX_BYTES {
            let oldest = self.kept.iter().min_by_key(|(_, (_, used))| *used);
            let Some(oldest) = oldest.map(|(key, _)| *key) else {
                break;
            };
            self.remove(&oldest);
        }
        self.bytes += picture.pixels.len();
        self.kept.insert(key, (picture, self.uses));
    }

    fn remove(&mut self, key: &Key) {
        if let Some((picture, _)) = self.kept.remove(key) {
            self.bytes -= picture.pixels.len();
        }
    }
}

/// Whether `cairo` is a target a kept picture can reproduce a painting on. To
/// be asked before the picture's own clip, which is not made of whole pixels.
pub(super) fn reproducible(cairo: &Context) -> bool {
    #[cfg(test)]
    if BYPASS.with(std::cell::Cell::get) {
        return false;
    }
    let surface = cairo.group_target();
    let image = surface.type_() == SurfaceType::Image
        && ImageSurface::try_from(surface)
            .is_ok_and(|image| matches!(image.format(), Format::ARgb32 | Format::Rgb24));
    // A path the caller left would join the picture's clip. Only a clip of
    // whole pixels can be listed.
    image
        && untouched(cairo)
        && cairo
            .copy_path()
            .is_ok_and(|path| path.iter().next().is_none())
        && cairo
            .copy_clip_rectangle_list()
            .is_ok_and(|clip| clip.len() == 1)
}

/// Make the finished picture of `icon` in `colour` the source of `cairo`: the
/// kept one, or the group `draw` paints on `cairo` now, which is then kept.
///
/// `cairo`, whose origin is the picture's centre and whose unit is a grid unit,
/// is clipped to the picture's reach by now, and `reproducible` is what
/// [`reproducible`] said before that clip.
///
/// # Errors
/// Returns cairo drawing failures.
pub(super) fn set_source(
    cairo: &Context,
    reproducible: bool,
    (icon, colour, shadows): (BindingIcon, (f64, f64, f64), bool),
    draw: impl FnOnce(&Context) -> Result<cairo::Pattern, cairo::Error>,
) -> Result<(), cairo::Error> {
    let target = reproducible.then(|| Target::of(cairo)).flatten();
    let Some(target) = target else {
        let picture = draw(cairo)?;
        return cairo.set_source(&picture);
    };
    let key = Key {
        icon,
        colour: [colour.0, colour.1, colour.2].map(f64::to_bits),
        shadows,
        transform: target.transform,
        device: target.device,
        window: target.window,
    };
    let kept = STORE.lock().ok().and_then(|mut store| store.get(&key));
    if let Some(picture) = kept {
        return target.set_kept_source(cairo, &picture);
    }
    // Drawn without the lock: another thread may draw the same one meanwhile.
    let picture = draw(cairo)?;
    cairo.set_source(&picture)?;
    let [_, _, width, height] = target.window;
    if let Some(pixels) = pixels_of(picture, (width, height)) {
        if let Ok(mut store) = STORE.lock() {
            store.insert(key, Arc::new(Picture { pixels }));
        }
    }
    Ok(())
}

/// How a picture about to be drawn falls on a target.
struct Target {
    transform: [u64; 12],
    device: [u64; 4],
    window: [i32; 4],
}

impl Target {
    /// `None` when the picture shows nothing there, or too much to be kept.
    fn of(cairo: &Context) -> Option<Self> {
        let surface = ImageSurface::try_from(cairo.group_target()).ok()?;
        let (scale, offset) = (surface.device_scale(), surface.device_offset());
        let matrix = cairo.matrix();
        let back = [
            cairo.device_to_user(0.0, 0.0).ok()?,
            cairo.device_to_user_distance(1.0, 0.0).ok()?,
            cairo.device_to_user_distance(0.0, 1.0).ok()?,
        ];
        let transform = [
            matrix.xx(),
            matrix.yx(),
            matrix.xy(),
            matrix.yy(),
            matrix.x0(),
            matrix.y0(),
            back[0].0,
            back[0].1,
            back[1].0,
            back[1].1,
            back[2].0,
            back[2].1,
        ];
        // The size cairo gives a group drawn now: the whole pixels of the clip.
        // `restore` also brings back the inverse cairo had, which setting the
        // matrix again would compute anew.
        cairo.save().ok()?;
        cairo.identity_matrix();
        let extents = cairo.clip_extents();
        cairo.restore().ok()?;
        let (left, top, right, bottom) = extents.ok()?;
        let across = |x: f64| (scale.0 * x + offset.0).round();
        let down = |y: f64| (scale.1 * y + offset.1).round();
        let (left, top) = (across(left), down(top));
        let (width, height) = (across(right) - left, down(bottom) - top);
        let size = width * height * 4.0;
        let kept = width >= 1.0 && height >= 1.0 && size <= MAX_PICTURE_BYTES as f64;
        kept.then_some(Self {
            transform: transform.map(f64::to_bits),
            device: [scale.0, scale.1, offset.0, offset.1].map(f64::to_bits),
            window: [left as i32, top as i32, width as i32, height as i32],
        })
    }

    /// Make `picture` the source of `cairo`, pixel for pixel over its window.
    /// Changes the transform: the caller restores it.
    fn set_kept_source(&self, cairo: &Context, picture: &Picture) -> Result<(), cairo::Error> {
        let [left, top, width, height] = self.window;
        let [across, down, x, y] = self.device.map(f64::from_bits);
        let surface = ImageSurface::create_for_data(
            picture.pixels.clone(),
            Format::ARgb32,
            width,
            height,
            width * 4,
        )
        .map_err(|_| cairo::Error::SurfaceTypeMismatch)?;
        surface.set_device_scale(across, down);
        cairo.identity_matrix();
        cairo.set_source_surface(
            &surface,
            (f64::from(left) - x) / across,
            (f64::from(top) - y) / down,
        )
    }
}

/// The rows of `picture`, a group `width`x`height` pixels, without padding.
fn pixels_of(picture: cairo::Pattern, (width, height): (i32, i32)) -> Option<Vec<u8>> {
    let pattern = cairo::SurfacePattern::try_from(picture).ok()?;
    let surface = ImageSurface::try_from(pattern.surface().ok()?).ok()?;
    let of_window = surface.format() == Format::ARgb32
        && (surface.width(), surface.height()) == (width, height);
    if !of_window {
        return None;
    }
    let stride = usize::try_from(surface.stride()).ok()?;
    let row = usize::try_from(width).ok()? * 4;
    let mut pixels = Vec::with_capacity(row * usize::try_from(height).ok()?);
    surface
        .with_data(|data| {
            for line in data.chunks(stride) {
                pixels.extend_from_slice(&line[..row]);
            }
        })
        .ok()?;
    Some(pixels)
}

/// Whether nothing that changes how a picture is drawn was set on `cairo`. The
/// source is not asked about: the pictures set their own. A hairline, where
/// cairo has them, reports a line width of zero.
fn untouched(cairo: &Context) -> bool {
    cairo.operator() == cairo::Operator::Over
        && cairo.antialias() == cairo::Antialias::Default
        && cairo.fill_rule() == cairo::FillRule::Winding
        && cairo.line_width() == 2.0
        && cairo.line_cap() == cairo::LineCap::Butt
        && cairo.line_join() == cairo::LineJoin::Miter
        && cairo.miter_limit() == 10.0
        && cairo.tolerance() == 0.1
        && cairo.dash_count() == 0
}

#[cfg(test)]
thread_local! {
    /// Set while this thread paints every picture directly, for tests.
    static BYPASS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Run `run` with every picture painted on this thread directly, never from the
/// store, so a test can compare the two.
#[cfg(test)]
pub(super) fn bypassed<T>(run: impl FnOnce() -> T) -> T {
    BYPASS.with(|bypass| bypass.set(true));
    let result = run();
    BYPASS.with(|bypass| bypass.set(false));
    result
}

/// How many pictures and how many bytes of pixels the store holds.
#[cfg(test)]
pub(super) fn held() -> (usize, usize) {
    let store = STORE.lock().unwrap();
    (store.kept.len(), store.bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(number: u64) -> Key {
        Key {
            icon: BindingIcon::Record,
            colour: [number; 3],
            shadows: true,
            transform: [0; 12],
            device: [0; 4],
            window: [0; 4],
        }
    }

    fn picture(bytes: usize) -> Arc<Picture> {
        Arc::new(Picture {
            pixels: vec![0; bytes],
        })
    }

    fn bytes_of(store: &Store) -> usize {
        store
            .kept
            .values()
            .map(|(picture, _)| picture.pixels.len())
            .sum()
    }

    #[test]
    fn the_store_keeps_a_limited_number_of_pictures_dropping_the_longest_unused() {
        let mut store = Store::new();
        let limit = MAX_PICTURES as u64;
        for number in 0..limit {
            store.insert(key(number), picture(4));
        }
        assert_eq!(store.kept.len(), MAX_PICTURES, "it fills up to the limit");
        // The first one is used again, so the second is now the longest unused.
        assert!(store.get(&key(0)).is_some());
        store.insert(key(limit), picture(4));
        assert_eq!(store.kept.len(), MAX_PICTURES);
        assert!(store.get(&key(1)).is_none());
        assert!(store.get(&key(0)).is_some() && store.get(&key(limit)).is_some());
        for number in limit + 1..limit + 3 * limit {
            store.insert(key(number), picture(4));
        }
        assert_eq!(store.kept.len(), MAX_PICTURES);
        assert_eq!(
            (store.bytes, bytes_of(&store)),
            (MAX_PICTURES * 4, store.bytes)
        );
    }

    #[test]
    fn the_store_keeps_a_limited_number_of_bytes() {
        let mut store = Store::new();
        let size = MAX_PICTURE_BYTES;
        let fit = (MAX_BYTES / size) as u64;
        for number in 0..3 * fit {
            store.insert(key(number), picture(size));
            assert!(store.bytes <= MAX_BYTES, "{} bytes held", store.bytes);
        }
        assert_eq!(store.kept.len() as u64, fit);
        assert_eq!(store.bytes, bytes_of(&store));
        // Keeping a picture again counts it once.
        let last = 3 * fit - 1;
        store.insert(key(last), picture(8));
        assert_eq!(store.bytes, bytes_of(&store));
    }
}
