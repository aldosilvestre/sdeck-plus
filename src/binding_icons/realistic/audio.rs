//! Audio: speakers, headphones and microphones.

use super::super::material::{
    arc_band, capsule, disc, oval, ripple, rrect, soft_polygon, Drawn, Kit, Palette, Rgb,
};
use super::{cross_path, red_mark};
use gtk::cairo::Context;
use std::f64::consts::PI;

/// A speaker seen from the side: a cabinet, its cone opening to the right
/// and `arcs` ripples of sound that thin and fade as they travel.
pub(super) fn speaker(kit: &Kit, arcs: usize) -> Drawn {
    speaker_body(kit)?;
    for index in 0..arcs.min(3) {
        let (radius, thickness, spread) =
            [(6.6, 1.9, 0.62), (9.2, 1.7, 0.6), (11.7, 1.5, 0.58)][index];
        let alpha = [1.0, 0.72, 0.46][index];
        kit.faded(alpha, || {
            kit.solid(&|c: &Context| ripple(c, (0.0, 0.0), radius, thickness, (-spread, spread)))
        })?;
    }
    Ok(())
}

/// The cabinet and cone, pointing right, its mouth at about x = 3.
fn speaker_body(kit: &Kit) -> Drawn {
    kit.ground(-3.5, 10.6, 8.5)?;
    // The cabinet: glossy, in the family colour, with a sliver of light.
    let cabinet = |c: &Context| rrect(c, -11.5, -5.6, 8.0, 11.2, 2.2);
    kit.cast(&cabinet)?;
    kit.glossy(&cabinet)?;
    // The cone: polished steel flaring to a mouth that shows its dark inside.
    let cone = |c: &Context| {
        soft_polygon(
            c,
            &[(-4.2, -4.3), (1.4, -9.8), (1.4, 9.8), (-4.2, 4.3)],
            0.9,
        )
    };
    kit.cast(&cone)?;
    kit.solid_in(&kit.steel, &cone)?;
    let mouth = |c: &Context| oval(c, 1.4, 0.0, 2.0, 9.8);
    kit.rubber(&mouth)?;
    let inner = |c: &Context| oval(c, 1.6, 0.0, 1.0, 6.4);
    kit.solid_in(&Palette::of(Rgb(0.07, 0.08, 0.10)), &inner)
}

/// The speaker in grey with a red cross where its sound would be.
pub(super) fn muted_speaker(kit: &Kit) -> Drawn {
    speaker_body(&kit.desaturated())?;
    red_mark(kit, &|c: &Context| cross_path(c, (7.6, 0.0), 3.6, 2.7))
}

/// Headphones: a padded band over two glossy ear cups with cushions.
pub(super) fn headphones(kit: &Kit) -> Drawn {
    kit.ground(0.0, 11.0, 9.5)?;
    let band = |c: &Context| arc_band(c, (0.0, 1.5), (7.4, 9.9), (PI + 0.05, 2.0 * PI - 0.05));
    kit.cast(&band)?;
    kit.rubber(&band)?;
    // A sheen along the top of the band.
    kit.inside(&band, |c| {
        c.set_source_rgba(1.0, 1.0, 1.0, 0.22);
        c.set_line_width(0.9);
        c.new_path();
        c.arc(0.0, 1.5, 9.1, PI + 0.2, 2.0 * PI - 0.2);
        c.stroke()
    })?;
    for side in [-1.0, 1.0] {
        let cup = move |c: &Context| {
            rrect(
                c,
                if side < 0.0 { -11.4 } else { 4.4 },
                -0.2,
                7.0,
                11.0,
                3.0,
            )
        };
        kit.cast(&cup)?;
        kit.glossy(&cup)?;
        // The cushion on the inner side, and a slider joining cup and band.
        let cushion = move |c: &Context| {
            rrect(c, if side < 0.0 { -5.1 } else { 3.3 }, 1.4, 1.8, 7.6, 0.9);
        };
        kit.rubber(&cushion)?;
        let slider = move |c: &Context| {
            rrect(c, side * 8.0 - 1.1, -1.2, 2.2, 2.4, 0.6);
        };
        kit.metal(&slider)?;
    }
    Ok(())
}

/// A studio microphone: a grille capsule in a metal yoke, on a stem and
/// foot.
pub(super) fn microphone(kit: &Kit) -> Drawn {
    microphone_in(kit)
}

fn microphone_in(kit: &Kit) -> Drawn {
    kit.ground(0.0, 11.4, 6.0)?;
    let yoke = |c: &Context| arc_band(c, (0.0, -0.8), (6.9, 8.3), (0.0, PI));
    kit.cast(&yoke)?;
    kit.metal(&yoke)?;
    let stem = |c: &Context| capsule(c, (0.0, 7.4), (0.0, 10.3), 1.8);
    kit.metal(&stem)?;
    let foot = |c: &Context| rrect(c, -5.2, 9.7, 10.4, 2.0, 1.0);
    kit.metal(&foot)?;
    // The capsule: grille in the family colour, with a metal collar.
    let capsule_shape = |c: &Context| rrect(c, -4.4, -11.2, 8.8, 13.6, 4.4);
    kit.tube(&kit.body, &capsule_shape)?;
    kit.inside(&capsule_shape, |c| {
        c.set_source_rgba(0.0, 0.0, 0.0, 0.32);
        c.set_line_width(0.45);
        for row in 0..8 {
            let y = -9.2 + f64::from(row) * 1.55;
            c.move_to(-5.0, y);
            c.line_to(5.0, y);
        }
        for column in [-2.8, -1.0, 0.8, 2.6] {
            c.move_to(column, -12.0);
            c.line_to(column, 3.0);
        }
        c.stroke()
    })?;
    kit.gloss(&capsule_shape, 0.3)?;
    let collar = |c: &Context| rrect(c, -4.8, 0.2, 9.6, 2.3, 1.0);
    kit.metal(&collar)
}

/// A microphone to the left, a plus or minus sign on a dark badge to its
/// right.
pub(super) fn microphone_with_sign(kit: &Kit, plus: bool) -> Drawn {
    let cairo = kit.cairo;
    cairo.save()?;
    cairo.translate(-3.6, 0.5);
    cairo.scale(0.9, 0.9);
    microphone_in(kit)?;
    cairo.restore()?;
    let badge = |c: &Context| disc(c, 7.4, -6.2, 4.4);
    kit.cast(&badge)?;
    kit.sphere(&kit.rubber, (7.4, -6.2), 4.4)?;
    // The sign glows on the dark badge.
    let sign = move |c: &Context| {
        capsule(c, (5.1, -6.2), (9.7, -6.2), 1.8);
        if plus {
            capsule(c, (7.4, -8.5), (7.4, -3.9), 1.8);
        }
    };
    kit.flat(kit.body.light.lighten(0.5), 1.0, &sign)
}

/// The microphone in grey with a red slash through it.
pub(super) fn muted_microphone(kit: &Kit) -> Drawn {
    microphone_in(&kit.desaturated())?;
    red_mark(kit, &|c: &Context| {
        capsule(c, (-8.2, -9.2), (8.2, 9.4), 2.5)
    })
}
