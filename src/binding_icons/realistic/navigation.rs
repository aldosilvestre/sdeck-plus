//! Navigation, gestures and the generic pictures: pages, folders, buttons,
//! a plug, a pill and a sparkle.

use super::super::material::{
    arc_band, arc_capsule, capsule, chevron, disc, ring, rrect, soft_polygon, Drawn, Kit, Palette,
    Rgb,
};
use gtk::cairo::Context;
use std::f64::consts::PI;

/// The prohibition sign: a ring with a bar across it.
pub(super) fn no_action(kit: &Kit) -> Drawn {
    let sign = |c: &Context| ring(c, (0.0, 0.0), (7.2, 10.6));
    kit.cast(&sign)?;
    kit.glossy(&sign)?;
    let bar = |c: &Context| capsule(c, (-5.6, 5.6), (5.6, -5.6), 3.0);
    kit.cast(&bar)?;
    kit.glossy(&bar)
}

/// A page with a bold arrow going into it.
pub(super) fn go_to_page(kit: &Kit) -> Drawn {
    let page = |c: &Context| rrect(c, -1.0, -10.5, 12.0, 21.0, 2.2);
    kit.cast(&page)?;
    kit.solid_in(&kit.steel, &page)?;
    for y in [-6.0, -2.4, 5.2] {
        kit.line(&[(3.2, y), (8.4, y)], 0.9, kit.steel.deep, 0.5)?;
    }
    let arrow = |c: &Context| {
        soft_polygon(
            c,
            &[
                (-11.6, -2.9),
                (0.4, -2.9),
                (0.4, -7.0),
                (8.2, 0.0),
                (0.4, 7.0),
                (0.4, 2.9),
                (-11.6, 2.9),
            ],
            1.1,
        );
    };
    kit.cast(&arrow)?;
    kit.glossy(&arrow)
}

/// A round glossy button with a dark chevron pressed into it, pointing
/// `forward` (right) or back.
pub(super) fn page_button(kit: &Kit, forward: bool) -> Drawn {
    let side = if forward { 1.0 } else { -1.0 };
    kit.cast(&|c: &Context| disc(c, 0.0, 0.0, 10.8))?;
    kit.glossy(&|c: &Context| disc(c, 0.0, 0.0, 10.8))?;
    let tip = 3.6 * side;
    let chevron_shape = move |c: &Context| chevron(c, (tip, 0.0), side, 6.8, 3.4);
    kit.flat(Rgb::WHITE, 0.5, &move |c: &Context| {
        c.save().ok();
        c.translate(0.0, 0.7);
        chevron_shape(c);
        c.restore().ok();
    })?;
    kit.solid_in(&kit.rubber, &chevron_shape)
}

/// A manila folder: tabbed back, a sheet peeking out, a glossy front.
pub(super) fn folder(kit: &Kit) -> Drawn {
    let back = |c: &Context| {
        soft_polygon(
            c,
            &[
                (-10.8, -8.8),
                (-4.0, -8.8),
                (-1.4, -5.6),
                (10.8, -5.6),
                (10.8, 9.2),
                (-10.8, 9.2),
            ],
            1.4,
        );
    };
    kit.cast(&back)?;
    kit.solid_in(&Palette::of(kit.body.base.darken(0.28)), &back)?;
    let sheet = |c: &Context| rrect(c, -8.6, -5.0, 16.4, 10.0, 1.0);
    kit.solid_in(&kit.paper, &sheet)?;
    let front = |c: &Context| rrect(c, -10.8, -1.8, 21.6, 11.0, 2.2);
    kit.cast(&front)?;
    kit.glossy(&front)
}

/// A folder with an arrow up from its front.
pub(super) fn parent_folder(kit: &Kit) -> Drawn {
    folder(kit)?;
    let arrow = |c: &Context| {
        soft_polygon(
            c,
            &[
                (0.0, 0.3),
                (4.2, 4.4),
                (1.6, 4.4),
                (1.6, 7.6),
                (-1.6, 7.6),
                (-1.6, 4.4),
                (-4.2, 4.4),
            ],
            0.5,
        );
    };
    kit.solid_in(&kit.rubber, &arrow)
}

/// A plug: a glossy body with two metal prongs and its cord.
pub(super) fn plugin(kit: &Kit) -> Drawn {
    for x in [-3.3, 3.3] {
        let prong = move |c: &Context| rrect(c, x - 1.6, -11.2, 3.2, 7.6, 0.8);
        kit.metal(&prong)?;
    }
    let cord = |c: &Context| capsule(c, (0.0, 6.0), (0.0, 11.6), 3.2);
    kit.rubber(&cord)?;
    let neck = |c: &Context| rrect(c, -3.6, 4.4, 7.2, 3.2, 1.0);
    kit.rubber(&neck)?;
    let body = |c: &Context| rrect(c, -7.2, -5.2, 14.4, 10.6, 3.6);
    kit.cast(&body)?;
    kit.glossy(&body)?;
    // The grip: two shallow grooves across the body.
    kit.line(&[(-4.4, 1.0), (4.4, 1.0)], 0.7, kit.body.deep, 0.35)?;
    kit.line(&[(-4.4, 3.0), (4.4, 3.0)], 0.7, kit.body.deep, 0.35)
}

/// A glossy pill holding three recessed dots.
pub(super) fn more(kit: &Kit) -> Drawn {
    let pill = |c: &Context| rrect(c, -11.0, -5.8, 22.0, 11.6, 5.8);
    kit.cast(&pill)?;
    kit.glossy(&pill)?;
    for x in [-6.0, 0.0, 6.0] {
        let hole = move |c: &Context| disc(c, x, 0.0, 2.3);
        kit.solid_in(&kit.rubber, &hole)?;
        kit.line(&[(x - 1.2, 2.1), (x + 1.2, 2.1)], 0.5, Rgb::WHITE, 0.3)?;
    }
    Ok(())
}

/// A four-pointed glossy sparkle with a smaller one beside it.
pub(super) fn generic(kit: &Kit) -> Drawn {
    let star = |c: &Context, x: f64, y: f64, reach: f64| {
        let mut from = (x, y - reach);
        c.move_to(from.0, from.1);
        for to in [
            (x + reach, y),
            (x, y + reach),
            (x - reach, y),
            (x, y - reach),
        ] {
            let (hx, hy) = (
                x + ((from.0 + to.0) / 2.0 - x) * 0.56,
                y + ((from.1 + to.1) / 2.0 - y) * 0.56,
            );
            c.curve_to(hx, hy, hx, hy, to.0, to.1);
            from = to;
        }
        c.close_path();
    };
    let large = move |c: &Context| star(c, -1.5, 1.0, 10.6);
    kit.cast(&large)?;
    kit.glossy(&large)?;
    let small = move |c: &Context| star(c, 8.0, -8.0, 4.0);
    kit.glossy(&small)
}

/// A swipe to the left (`side` -1) or right (1): a fingertip ball and a bold
/// arrow running away from it.
pub(super) fn swipe(kit: &Kit, side: f64) -> Drawn {
    let arrow = move |c: &Context| {
        soft_polygon(
            c,
            &[
                (-2.4 * side, -2.3),
                (4.6 * side, -2.3),
                (4.6 * side, -6.8),
                (12.0 * side, 0.0),
                (4.6 * side, 6.8),
                (4.6 * side, 2.3),
                (-2.4 * side, 2.3),
            ],
            1.0,
        );
    };
    kit.cast(&arrow)?;
    kit.glossy(&arrow)?;
    let pad = (-7.4 * side, 0.0);
    kit.cast(&|c: &Context| disc(c, pad.0, pad.1, 4.8))?;
    kit.sphere(&kit.steel, pad, 4.8)
}

/// A tap: the pointer arrow with pulses spreading from its tip.
pub(super) fn tap(kit: &Kit) -> Drawn {
    let tip = (-3.6_f64, -3.8_f64);
    for radius in [4.6, 8.0] {
        let pulse = move |c: &Context| arc_capsule(c, tip, radius, 1.8, (1.75, 6.7));
        kit.glossy(&pulse)?;
    }
    let pointer = move |c: &Context| {
        let at = |x: f64, y: f64| (tip.0 + x * 0.92, tip.1 + y * 0.92);
        let points = [
            at(0.0, 0.0),
            at(0.0, 12.8),
            at(3.1, 9.6),
            at(5.3, 14.4),
            at(7.9, 13.3),
            at(5.7, 8.6),
            at(10.0, 8.6),
        ];
        soft_polygon(c, &points, 0.5);
    };
    kit.cast(&pointer)?;
    kit.solid_in(&kit.paper, &pointer)
}

/// A press and hold: a fingertip ball in a ring that is three quarters full.
pub(super) fn hold(kit: &Kit) -> Drawn {
    let track = |c: &Context| ring(c, (0.0, 0.0), (8.0, 11.0));
    kit.rubber(&track)?;
    let progress = |c: &Context| arc_band(c, (0.0, 0.0), (8.0, 11.0), (-PI / 2.0, PI));
    kit.glossy(&progress)?;
    kit.cast(&|c: &Context| disc(c, 0.0, 0.0, 4.8))?;
    kit.sphere(&kit.steel, (0.0, 0.0), 4.8)
}
