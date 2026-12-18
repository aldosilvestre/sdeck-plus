//! Navigation, gestures and the generic pictures: pages, folders, buttons,
//! a plug, a pill and a sparkle.

use super::super::material::{
    arc_band, capsule, chevron, disc, oval, ring, rrect, soft_polygon, Drawn, Kit, Palette, Rgb,
};
use gtk::cairo::Context;
use std::f64::consts::PI;

/// The prohibition sign: a ring with a bar across it.
pub(super) fn no_action(kit: &Kit) -> Drawn {
    kit.ground(0.0, 11.2, 8.5)?;
    let sign = |c: &Context| ring(c, (0.0, 0.0), (7.2, 10.6));
    kit.cast(&sign)?;
    kit.glossy(&sign)?;
    let bar = |c: &Context| capsule(c, (-5.6, 5.6), (5.6, -5.6), 3.0);
    kit.cast(&bar)?;
    kit.glossy(&bar)
}

/// A page with a bold arrow going into it.
pub(super) fn go_to_page(kit: &Kit) -> Drawn {
    kit.ground(0.0, 11.4, 9.5)?;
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
    kit.ground(0.0, 11.4, 8.0)?;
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
    kit.ground(0.0, 10.8, 10.0)?;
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
    kit.ground(0.0, 11.6, 7.5)?;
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
    kit.ground(0.0, 7.4, 9.5)?;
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
    kit.ground(0.0, 11.4, 6.5)?;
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

/// A fingertip sweeping left (`side` -1) or right (1), chevrons fading
/// behind it... ahead of it, in the way it goes.
pub(super) fn swipe(kit: &Kit, side: f64) -> Drawn {
    kit.ground(0.0, 9.0, 9.0)?;
    for (index, alpha) in [(0.0, 1.0), (1.0, 0.62), (2.0, 0.34)] {
        let x = side * (2.2 + index * 4.6);
        kit.faded(alpha, || {
            kit.glossy(&move |c: &Context| chevron(c, (x, 0.0), side, 4.6, 2.2))
        })?;
    }
    let pad = (-6.8 * side, 0.0);
    kit.cast(&|c: &Context| disc(c, pad.0, pad.1, 4.6))?;
    kit.sphere(&kit.steel, pad, 4.6)
}

/// A fingertip touching down: a finger meeting the plate over two ripples
/// that spread out from the point it touches.
pub(super) fn tap(kit: &Kit) -> Drawn {
    // The ripples lie flat on the plate, so they are ellipses.
    for (rx, ry, alpha) in [(10.4, 3.8, 0.5), (6.6, 2.4, 0.85)] {
        let ripple_ring = move |c: &Context| {
            oval(c, 0.0, 8.0, rx, ry);
            oval(c, 0.0, 8.0, rx - 1.5, ry - 0.55);
        };
        kit.faded(alpha, || {
            kit.flat(kit.body.base, 1.0, &|c: &Context| {
                c.set_fill_rule(gtk::cairo::FillRule::EvenOdd);
                ripple_ring(c);
            })
        })?;
    }
    // The finger comes down from the upper left, rounded at its tip.
    let finger = |c: &Context| capsule(c, (-4.6, -9.6), (0.2, 4.6), 7.0);
    kit.cast(&finger)?;
    kit.glossy_in(&kit.steel, &finger)?;
    // The nail.
    kit.inside(&finger, |_| {
        kit.line(&[(-5.8, -8.4), (-3.2, -9.9)], 0.9, Rgb::WHITE, 0.45)
    })
}

/// A fingertip inside a ring that is three quarters full.
pub(super) fn hold(kit: &Kit) -> Drawn {
    kit.ground(0.0, 11.6, 8.0)?;
    let track = |c: &Context| ring(c, (0.0, 0.0), (8.3, 10.6));
    kit.faded(0.28, || kit.solid(&track))?;
    let progress = |c: &Context| arc_band(c, (0.0, 0.0), (8.3, 10.6), (-PI / 2.0, PI));
    kit.glossy(&progress)?;
    kit.cast(&|c: &Context| disc(c, 0.0, 0.0, 4.6))?;
    kit.sphere(&kit.body, (0.0, 0.0), 4.6)
}
