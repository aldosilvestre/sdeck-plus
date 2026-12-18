//! Monitor readings: a chip, a memory stick and a thermometer.

use super::super::material::{capsule, disc, rrect, Drawn, Kit, Palette, Rgb};
use gtk::cairo::Context;
use std::f64::consts::PI;

/// A processor: pins all around a package with a metal heat spreader.
pub(super) fn cpu(kit: &Kit) -> Drawn {
    kit.ground(0.0, 11.4, 9.0)?;
    for p in [-4.2, 0.0, 4.2] {
        for (from, to) in [
            ((p, -11.0), (p, -6.0)),
            ((p, 6.0), (p, 11.0)),
            ((-11.0, p), (-6.0, p)),
            ((6.0, p), (11.0, p)),
        ] {
            kit.metal(&move |c: &Context| capsule(c, from, to, 1.9))?;
        }
    }
    let package = |c: &Context| rrect(c, -7.8, -7.8, 15.6, 15.6, 2.4);
    kit.cast(&package)?;
    kit.glossy(&package)?;
    let spreader = |c: &Context| rrect(c, -4.6, -4.6, 9.2, 9.2, 1.4);
    kit.metal(&spreader)?;
    // The corner mark of the package.
    kit.flat(Rgb::WHITE, 0.8, &|c: &Context| disc(c, -5.9, -5.9, 0.7))
}

/// A memory stick: a board with chips and a row of gold contacts.
pub(super) fn memory(kit: &Kit) -> Drawn {
    kit.ground(0.0, 9.6, 10.0)?;
    let board = |c: &Context| rrect(c, -11.4, -6.8, 22.8, 13.2, 1.6);
    kit.cast(&board)?;
    kit.glossy(&board)?;
    let gold = Palette::of(kit.hue(Rgb(0.95, 0.78, 0.32)));
    for index in 0..9 {
        let x = -9.6 + f64::from(index) * 2.1;
        if (index == 5) || x > 9.9 {
            continue;
        }
        kit.solid_in(&gold, &move |c: &Context| rrect(c, x, 3.4, 1.3, 3.0, 0.3))?;
    }
    for x in [-9.0, -3.2, 2.6] {
        kit.rubber(&move |c: &Context| rrect(c, x, -4.2, 5.2, 5.6, 0.8))?;
        kit.line(&[(x + 0.8, -2.6), (x + 4.4, -2.6)], 0.4, Rgb::WHITE, 0.35)?;
    }
    Ok(())
}

/// A glass thermometer with a column of colour and a scale.
pub(super) fn temperature(kit: &Kit) -> Drawn {
    kit.ground(0.0, 11.8, 6.5)?;
    let tube = |c: &Context| {
        c.new_sub_path();
        // The bulb's circle meets the tube where its width is the tube's.
        let join = (3.2_f64 / 5.3).acos();
        let top = 6.4 - 5.3 * join.sin();
        c.move_to(-3.2, top);
        c.line_to(-3.2, -8.0);
        c.arc(0.0, -8.0, 3.2, PI, 2.0 * PI);
        c.line_to(3.2, top);
        c.arc(0.0, 6.4, 5.3, -join, PI + join);
        c.close_path();
    };
    kit.cast(&tube)?;
    kit.glass(&tube)?;
    // The column: the family colour, rising from the bulb.
    let column = |c: &Context| rrect(c, -1.2, -3.8, 2.4, 10.4, 1.2);
    kit.glossy(&column)?;
    kit.sphere(&kit.body, (0.0, 6.4), 3.6)?;
    for y in [-7.0, -4.0, -1.0] {
        kit.line(&[(5.2, y), (8.2, y)], 0.7, kit.steel.light, 0.9)?;
    }
    kit.line(&[(5.2, -5.5), (6.8, -5.5)], 0.5, kit.steel.light, 0.65)?;
    kit.line(&[(5.2, -2.5), (6.8, -2.5)], 0.5, kit.steel.light, 0.65)
}
