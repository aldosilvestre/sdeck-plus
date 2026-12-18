//! OBS: a monitor, a lens, a broadcast and an eye.

use super::super::material::{disc, ripple, rrect, soft_polygon, Drawn, Kit, Palette, Rgb};
use gtk::cairo::Context;
use std::f64::consts::PI;

/// A monitor on a stand with a play mark on its screen.
pub(super) fn scene(kit: &Kit) -> Drawn {
    kit.ground(0.0, 11.4, 9.0)?;
    let base = |c: &Context| rrect(c, -5.4, 8.9, 10.8, 2.2, 1.1);
    let neck = |c: &Context| rrect(c, -1.7, 5.4, 3.4, 4.2, 0.6);
    kit.metal(&neck)?;
    kit.metal(&base)?;
    let bezel = |c: &Context| rrect(c, -11.2, -9.8, 22.4, 15.8, 2.4);
    kit.cast(&bezel)?;
    kit.solid_in(&kit.steel, &bezel)?;
    let screen = |c: &Context| rrect(c, -9.6, -8.2, 19.2, 12.6, 1.3);
    kit.screen(kit.body.base, &screen)?;
    let play = |c: &Context| {
        soft_polygon(c, &[(-2.6, -4.2), (4.8, -1.0), (-2.6, 2.2)], 0.9);
    };
    kit.glossy(&play)
}

/// A glossy lens in a chrome ring: the record button.
pub(super) fn record(kit: &Kit) -> Drawn {
    kit.ground(0.0, 11.4, 8.0)?;
    kit.cast(&|c: &Context| disc(c, 0.0, 0.0, 10.6))?;
    kit.metal(&|c: &Context| disc(c, 0.0, 0.0, 10.6))?;
    kit.sphere(&kit.rubber, (0.0, 0.0), 8.9)?;
    kit.sphere(&kit.body, (0.0, 0.0), 7.2)?;
    // The glass of the lens catches the light along its upper edge.
    kit.gloss(&|c: &Context| disc(c, 0.0, 0.0, 7.0), 0.45)
}

/// A live dot sending waves to both sides.
pub(super) fn stream(kit: &Kit) -> Drawn {
    kit.ground(0.0, 8.0, 9.5)?;
    for (radius, thickness, alpha) in [(6.9, 2.6, 1.0), (10.8, 2.2, 0.6)] {
        for (from, to) in [(-0.85, 0.85), (PI - 0.85, PI + 0.85)] {
            kit.faded(alpha, || {
                kit.solid(&|c: &Context| ripple(c, (0.0, 0.0), radius, thickness, (from, to)))
            })?;
        }
    }
    kit.cast(&|c: &Context| disc(c, 0.0, 0.0, 4.6))?;
    kit.sphere(&kit.body, (0.0, 0.0), 4.6)
}

/// An eye: an almond of white with a glossy iris and pupil.
pub(super) fn visibility(kit: &Kit) -> Drawn {
    kit.ground(0.0, 8.4, 9.5)?;
    let almond = |c: &Context| {
        c.move_to(-11.2, 0.0);
        c.curve_to(-6.0, -8.8, 6.0, -8.8, 11.2, 0.0);
        c.curve_to(6.0, 8.8, -6.0, 8.8, -11.2, 0.0);
        c.close_path();
    };
    kit.cast(&almond)?;
    kit.solid_in(&kit.paper, &almond)?;
    kit.inside(&almond, |c| {
        let iris = Palette::of(kit.body.base);
        kit.sphere(&iris, (0.0, 0.0), 5.6)?;
        kit.sphere(&Palette::of(Rgb(0.04, 0.05, 0.07)), (0.0, 0.0), 2.6)?;
        // The upper lid casts a shade across the eye.
        c.move_to(-11.2, 0.0);
        c.curve_to(-6.0, -8.8, 6.0, -8.8, 11.2, 0.0);
        c.line_to(11.2, -9.0);
        c.line_to(-11.2, -9.0);
        c.close_path();
        c.set_source_rgba(0.0, 0.0, 0.0, 0.18);
        c.fill()
    })?;
    Ok(())
}
