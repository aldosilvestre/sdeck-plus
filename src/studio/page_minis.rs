//! The sidebar's miniature of every keypad page (odd/tasks/guided-workspace.md T5: S1), built
//! from the stores.
//!
//! A cell is empty, filled, or has the colour of the picture assigned to its key. Finding a
//! colour means decoding a file, and GTK must not wait for a whole library of pictures, so one
//! [`PageMinis::update`] looks at no more than [`PICTURES_PER_UPDATE`] new pictures and decodes
//! no more than [`PIXELS_PER_UPDATE`] pixels of them. The cells still waiting read filled and
//! [`Refresh::pending`] is set: call again from an idle callback until it clears.
//!
//! Colours are kept by asset name, which the store never gives to another picture, so a
//! picture is decoded once. An import or a reload replaces the files behind the store, and a
//! portable picture keeps its name whatever it holds: the window must call
//! [`PageMinis::forget_colours`] after either, or the old colour stays.

use super::sidebar::{MiniKey, PageMini, Rgb};
use gtk::gdk_pixbuf::Pixbuf;
use sdeck_plus::{
    device_model::DeviceModel,
    layers::{Action, Layer, LayerStore, Trigger},
    local_artwork::{ArtworkStore, ArtworkTarget},
};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
};

/// The pictures one update looks at, at most.
pub(crate) const PICTURES_PER_UPDATE: usize = 8;
/// The source pixels one update decodes, at most. A larger picture gets no colour.
pub(crate) const PIXELS_PER_UPDATE: u64 = 4_000_000;
/// A larger picture file gets no colour.
pub(crate) const MAX_PICTURE_BYTES: u64 = 8 * 1024 * 1024;
/// The side a picture is scaled to before its pixels are averaged.
const SAMPLE_SIDE: i32 = 8;
/// A colour with every channel below this cannot be told from an empty cell.
const DARKEST: u8 = 48;

/// What an update did.
#[derive(Debug)]
pub(crate) struct Refresh {
    /// The layer keys whose miniature appeared, changed or went.
    pub(crate) changed: BTreeSet<String>,
    /// Pictures still wait for their colour.
    pub(crate) pending: bool,
}

/// The miniatures of one model's pages, kept from update to update.
#[derive(Default)]
pub(crate) struct PageMinis {
    minis: BTreeMap<String, PageMini>,
    /// The colour of each assigned picture seen; `None` when it has none.
    colours: HashMap<PathBuf, Option<Rgb>>,
}

/// What one update may still look at.
struct Budget {
    pictures: usize,
    pixels: u64,
}

impl PageMinis {
    /// Bring the miniatures up to date with the stores. While the artwork store cannot be
    /// used the cells still say which keys are in use.
    pub(crate) fn update(
        &mut self,
        layers: &LayerStore,
        artwork: Option<&ArtworkStore>,
        model: &DeviceModel,
    ) -> Refresh {
        let mut budget = Budget {
            pictures: PICTURES_PER_UPDATE,
            pixels: PIXELS_PER_UPDATE,
        };
        let mut refresh = Refresh {
            changed: BTreeSet::new(),
            pending: false,
        };
        let mut assigned = HashSet::new();
        let mut minis = BTreeMap::new();
        for (name, layer) in layers.layers() {
            let mut mini = PageMini::blank(model);
            for (number, cell) in model.key_numbers().zip(&mut mini.keys) {
                let target = ArtworkTarget::Keypad(number);
                let assigned_path =
                    artwork.and_then(|artwork| artwork.assigned_path_in_layer(name, target));
                *cell = match assigned_path {
                    Some(path) => {
                        let colour = self.colour(&path, &mut budget);
                        assigned.insert(path);
                        refresh.pending |= colour.is_none();
                        colour.flatten().map_or(MiniKey::Filled, MiniKey::Colour)
                    }
                    None if in_use(layer, artwork, number) => MiniKey::Filled,
                    None => MiniKey::Empty,
                };
            }
            if self.minis.get(name) != Some(&mini) {
                refresh.changed.insert(name.clone());
            }
            minis.insert(name.clone(), mini);
        }
        let gone = self.minis.keys().filter(|key| !minis.contains_key(*key));
        refresh.changed.extend(gone.cloned());
        self.colours.retain(|path, _| assigned.contains(path));
        self.minis = minis;
        refresh
    }

    /// One miniature per layer key, as of the last update.
    pub(crate) fn minis(&self) -> &BTreeMap<String, PageMini> {
        &self.minis
    }

    /// Decode every picture again. Call it after every import and reload, when a name may
    /// stand for another picture.
    pub(crate) fn forget_colours(&mut self) {
        self.colours.clear();
    }

    /// The colour of the picture at `path` (`Some(None)` when it has none), or `None` when this
    /// update cannot look at it any more.
    fn colour(&mut self, path: &Path, budget: &mut Budget) -> Option<Option<Rgb>> {
        if let Some(known) = self.colours.get(path) {
            return Some(*known);
        }
        if budget.pictures == 0 {
            return None;
        }
        let colour = match pixels_of(path) {
            None => None,
            Some(pixels) if pixels > budget.pixels => {
                // The next update starts with this one, with the whole budget.
                budget.pictures = 0;
                return None;
            }
            Some(pixels) => {
                budget.pixels -= pixels;
                sample(path)
            }
        };
        budget.pictures -= 1;
        self.colours.insert(path.to_owned(), colour);
        Some(colour)
    }
}

/// Whether key `number` has anything besides a picture: an action, live information or a text.
fn in_use(layer: &Layer, artwork: Option<&ArtworkStore>, number: u8) -> bool {
    let acts = [Trigger::KeyPress(number), Trigger::KeyHold(number)]
        .iter()
        .any(|trigger| {
            layer
                .bindings
                .get(trigger)
                .is_some_and(|action| *action != Action::None)
        });
    acts || layer.displays.contains_key(&Trigger::KeyPress(number))
        || artwork.is_some_and(|artwork| {
            artwork
                .button_text_in_layer(&layer.name, ArtworkTarget::Keypad(number))
                .is_some()
        })
}

/// The pixels decoding the picture takes, read from its header; `None` for one that is not
/// decoded: missing, not a picture, or too large.
fn pixels_of(path: &Path) -> Option<u64> {
    let metadata = fs::metadata(path).ok()?;
    if !metadata.is_file() || metadata.len() > MAX_PICTURE_BYTES {
        return None;
    }
    let (_, width, height) = Pixbuf::file_info(path)?;
    let pixels = u64::try_from(width)
        .ok()?
        .checked_mul(u64::try_from(height).ok()?)?;
    (pixels <= PIXELS_PER_UPDATE).then_some(pixels)
}

/// The average colour of what the picture draws, by opacity.
fn sample(path: &Path) -> Option<Rgb> {
    let picture = Pixbuf::from_file_at_scale(path, SAMPLE_SIDE, SAMPLE_SIDE, false).ok()?;
    let channels = usize::try_from(picture.n_channels()).ok()?;
    let stride = usize::try_from(picture.rowstride()).ok()?;
    let width = usize::try_from(picture.width()).ok()?;
    let bytes = picture.read_pixel_bytes();
    let (mut sum, mut weight) = ([0_u32; 3], 0_u32);
    for row in bytes.chunks(stride) {
        for pixel in row.chunks_exact(channels).take(width) {
            // Without an alpha channel every pixel is opaque.
            let alpha = u32::from(pixel.get(3).copied().unwrap_or(u8::MAX));
            for (total, channel) in sum.iter_mut().zip(pixel) {
                *total += u32::from(*channel) * alpha;
            }
            weight += alpha;
        }
    }
    if weight == 0 {
        return None;
    }
    let [red, green, blue] = sum.map(|total| u8::try_from(total / weight).unwrap_or(u8::MAX));
    (red.max(green).max(blue) >= DARKEST).then_some(Rgb { red, green, blue })
}
