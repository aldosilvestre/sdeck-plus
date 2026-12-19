//! Audio: speakers, headphones and microphones.

use super::super::material::{
    arc_band, arc_capsule, capsule, disc, rrect, soft_polygon, Drawn, Kit,
};
use super::{cross_path, red_mark};
use gtk::cairo::Context;
use std::f64::consts::PI;

/// The speaker: the classic loudspeaker symbol made solid. A glossy magnet
/// box, a polished cone flaring to the right and `arcs` bold waves of sound
/// (more waves, louder).
pub(super) fn speaker(kit: &Kit, arcs: usize) -> Drawn {
    speaker_symbol(kit)?;
    for index in 0..arcs.min(3) {
        let radius = [5.6, 9.4, 13.0][index];
        let wave = move |c: &Context| arc_capsule(c, (-2.6, 0.0), radius, 2.5, (-0.6, 0.6));
        kit.cast(&wave)?;
        kit.glossy(&wave)?;
    }
    Ok(())
}

/// The magnet box and cone, its mouth at about x = -0.6.
fn speaker_symbol(kit: &Kit) -> Drawn {
    let magnet = |c: &Context| rrect(c, -11.6, -4.0, 5.4, 8.0, 1.4);
    kit.glossy(&magnet)?;
    let cone = |c: &Context| {
        soft_polygon(
            c,
            &[(-7.4, -4.0), (-0.6, -10.4), (-0.6, 10.4), (-7.4, 4.0)],
            1.1,
        )
    };
    kit.cast(&cone)?;
    kit.solid_in(&kit.steel, &cone)?;
    // The light runs along the cone's upper edge.
    kit.gloss(&cone, 0.32)
}

/// The speaker in grey with a red cross where its sound would be.
pub(super) fn muted_speaker(kit: &Kit) -> Drawn {
    speaker_symbol(&kit.desaturated())?;
    red_mark(kit, &|c: &Context| cross_path(c, (6.6, 0.0), 3.8, 3.0))
}

/// Headphones: a padded band over two glossy ear cups with cushions.
pub(super) fn headphones(kit: &Kit) -> Drawn {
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
        // A few bold slots read as a grille at key size; fine mesh would not.
        c.set_source_rgba(0.0, 0.0, 0.0, 0.34);
        c.set_line_width(0.85);
        for row in 0..4 {
            let y = -8.3 + f64::from(row) * 2.7;
            c.move_to(-5.0, y);
            c.line_to(5.0, y);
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
