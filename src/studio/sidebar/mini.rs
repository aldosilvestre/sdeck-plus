//! The flat miniature of one keypad page: one cell of colour per key, for every model's grid.

use gtk::cairo;
use sdeck_plus::device_model::DeviceModel;

/// A key's own colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Rgb {
    pub(crate) red: u8,
    pub(crate) green: u8,
    pub(crate) blue: u8,
}

/// What one cell shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum MiniKey {
    /// Nothing on the key.
    #[default]
    Empty,
    /// Something on the key, without a colour of its own.
    Filled,
    /// A key with its own colour.
    Colour(Rgb),
}

/// One keypad page as the sidebar draws it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct PageMini {
    pub(crate) columns: u8,
    pub(crate) rows: u8,
    /// Row by row from the top left (key 1 first); a missing key reads empty.
    pub(crate) keys: Vec<MiniKey>,
}

/// Space around the cells and between them, in pixels.
const PADDING: f64 = 2.0;
const GAP: f64 = 1.0;
/// A cell is this much wider than high.
const CELL_ASPECT: f64 = 1.3;
/// Miniature widths: up to five columns, and wider grids.
const NARROW: i32 = 40;
const WIDE: i32 = 48;

/// The hardware preview's literal colours: the same graphite in both themes.
const SURROUND: Rgb = rgb(0x08, 0x09, 0x0b);
const EMPTY: Rgb = rgb(0x1d, 0x22, 0x28);
const EMPTY_EDGE: Rgb = rgb(0x34, 0x3c, 0x44);
const FILLED: Rgb = rgb(0x7b, 0x87, 0x93);

const fn rgb(red: u8, green: u8, blue: u8) -> Rgb {
    Rgb { red, green, blue }
}

impl PageMini {
    /// The empty page of `model`.
    pub(crate) fn blank(model: &DeviceModel) -> Self {
        Self {
            columns: model.key_cols,
            rows: model.key_rows,
            keys: vec![MiniKey::Empty; usize::from(model.keys())],
        }
    }

    /// How many keys of the grid have something on them.
    pub(super) fn used(&self) -> usize {
        self.keys
            .iter()
            .take(usize::from(self.columns) * usize::from(self.rows))
            .filter(|key| **key != MiniKey::Empty)
            .count()
    }

    fn cell(&self) -> (f64, f64) {
        let columns = f64::from(self.columns.max(1));
        let width = (f64::from(self.width()) - 2.0 * PADDING - (columns - 1.0) * GAP) / columns;
        (width, width / CELL_ASPECT)
    }

    fn width(&self) -> i32 {
        if self.columns <= 5 {
            NARROW
        } else {
            WIDE
        }
    }

    /// The pixels the miniature takes; nothing for a model without keys.
    pub(super) fn size(&self) -> (i32, i32) {
        if self.columns == 0 || self.rows == 0 {
            return (0, 0);
        }
        let rows = f64::from(self.rows);
        let height = 2.0 * PADDING + rows * self.cell().1 + (rows - 1.0) * GAP;
        (self.width(), height.ceil() as i32)
    }

    pub(super) fn draw(&self, cr: &cairo::Context, width: i32, height: i32) {
        if self.columns == 0 || self.rows == 0 {
            return;
        }
        source(cr, SURROUND);
        rounded(cr, f64::from(width), f64::from(height), 3.0);
        // A failed fill leaves the cell unpainted; there is nobody to tell in a draw call.
        let _ = cr.fill();
        let (cell_width, cell_height) = self.cell();
        for row in 0..self.rows {
            for column in 0..self.columns {
                let index = usize::from(row) * usize::from(self.columns) + usize::from(column);
                // Whole pixels, so every cell is crisp.
                let left = PADDING + f64::from(column) * (cell_width + GAP);
                let top = PADDING + f64::from(row) * (cell_height + GAP);
                let (x, y) = (left.round(), top.round());
                let (w, h) = (
                    (left + cell_width).round() - x,
                    (top + cell_height).round() - y,
                );
                match self.keys.get(index).copied().unwrap_or_default() {
                    MiniKey::Empty => {
                        fill(cr, EMPTY_EDGE, x, y, w, h);
                        fill(cr, EMPTY, x + 1.0, y + 1.0, w - 2.0, h - 2.0);
                    }
                    MiniKey::Filled => fill(cr, FILLED, x, y, w, h),
                    MiniKey::Colour(colour) => fill(cr, colour, x, y, w, h),
                }
            }
        }
    }
}

fn source(cr: &cairo::Context, colour: Rgb) {
    let channel = |value| f64::from(value) / 255.0;
    cr.set_source_rgb(
        channel(colour.red),
        channel(colour.green),
        channel(colour.blue),
    );
}

fn fill(cr: &cairo::Context, colour: Rgb, x: f64, y: f64, width: f64, height: f64) {
    if width <= 0.0 || height <= 0.0 {
        return;
    }
    source(cr, colour);
    cr.rectangle(x, y, width, height);
    let _ = cr.fill();
}

fn rounded(cr: &cairo::Context, width: f64, height: f64, radius: f64) {
    use std::f64::consts::{FRAC_PI_2, PI};
    cr.new_sub_path();
    cr.arc(width - radius, radius, radius, -FRAC_PI_2, 0.0);
    cr.arc(width - radius, height - radius, radius, 0.0, FRAC_PI_2);
    cr.arc(radius, height - radius, radius, FRAC_PI_2, PI);
    cr.arc(radius, radius, radius, PI, PI + FRAC_PI_2);
    cr.close_path();
}
