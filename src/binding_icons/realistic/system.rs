//! System and applications: terminal, app tiles, keycap, bolt, mouse, text,
//! document, window, switch, stopwatch, sun, moon, steps and the globe.

use super::super::material::{
    capsule, disc, oval, polygon, rrect, soft_polygon, tilted_oval, Drawn, Kit, Palette, Rgb,
};
use super::{cross_path, red_mark};
use gtk::cairo::{Context, RadialGradient};
use std::f64::consts::TAU;

/// A terminal window with a glowing prompt.
pub(super) fn command(kit: &Kit) -> Drawn {
    kit.ground(0.0, 10.4, 9.5)?;
    let window = |c: &Context| rrect(c, -11.2, -9.2, 22.4, 18.6, 2.8);
    kit.cast(&window)?;
    kit.solid_in(&kit.steel, &window)?;
    for (index, x) in [-8.6, -6.4, -4.2].into_iter().enumerate() {
        let colour = if index == 0 { Rgb::RED } else { kit.body.light };
        kit.flat(colour, 0.9, &move |c: &Context| disc(c, x, -7.1, 0.75))?;
    }
    let screen = |c: &Context| rrect(c, -9.8, -5.0, 19.6, 13.0, 1.4);
    kit.screen(Rgb(0.1, 0.35, 0.2).mix(kit.body.base, 0.25), &screen)?;
    let prompt = |c: &Context| {
        capsule(c, (-7.0, -1.8), (-3.0, 1.4), 2.0);
        capsule(c, (-3.0, 1.4), (-7.0, 4.6), 2.0);
        capsule(c, (-0.4, 4.9), (5.4, 4.9), 2.0);
    };
    // The prompt glows: a halo of the family colour under bright strokes.
    kit.inside(&screen, |c| {
        prompt(c);
        c.set_source_rgba(kit.body.base.0, kit.body.base.1, kit.body.base.2, 0.28);
        c.set_line_width(3.6);
        c.set_line_join(gtk::cairo::LineJoin::Round);
        c.stroke()
    })?;
    kit.flat(kit.body.light.lighten(0.55), 1.0, &prompt)
}

/// Glossy application tiles: three squares and a round one.
pub(super) fn application(kit: &Kit) -> Drawn {
    kit.ground(0.0, 11.2, 9.5)?;
    for (x, y) in [(-10.8, -10.8), (1.2, -10.8), (-10.8, 1.2)] {
        let tile = move |c: &Context| rrect(c, x, y, 9.6, 9.6, 3.0);
        kit.cast(&tile)?;
        kit.glossy(&tile)?;
    }
    kit.cast(&|c: &Context| disc(c, 6.0, 6.0, 4.9))?;
    kit.sphere(&kit.body, (6.0, 6.0), 4.9)
}

/// A keycap seen a little from above.
pub(super) fn shortcut(kit: &Kit) -> Drawn {
    kit.ground(0.0, 11.4, 9.5)?;
    let base = |c: &Context| rrect(c, -10.8, -8.2, 21.6, 19.0, 3.8);
    kit.cast(&base)?;
    kit.solid_in(&kit.rubber, &base)?;
    let top = |c: &Context| rrect(c, -9.2, -10.2, 18.4, 15.6, 3.2);
    kit.glossy(&top)?;
    // The dish of the cap, and its legend: an up arrow.
    let dish = |c: &Context| rrect(c, -7.2, -8.2, 14.4, 11.6, 2.4);
    kit.inside(&dish, |c| {
        c.set_source_rgba(0.0, 0.0, 0.0, 0.14);
        c.paint()
    })?;
    kit.line(&[(-7.0, -8.0), (7.0, -8.0)], 0.6, Rgb::WHITE, 0.35)?;
    let arrow = |c: &Context| {
        soft_polygon(
            c,
            &[
                (0.0, -7.0),
                (4.4, -2.2),
                (1.6, -2.2),
                (1.6, 1.6),
                (-1.6, 1.6),
                (-1.6, -2.2),
                (-4.4, -2.2),
            ],
            0.5,
        );
    };
    kit.solid_in(&Palette::of(kit.body.base.darken(0.45)), &arrow)
}

/// A glossy lightning bolt.
pub(super) fn named_event(kit: &Kit) -> Drawn {
    kit.ground(0.0, 11.8, 6.5)?;
    let bolt = |c: &Context| {
        soft_polygon(
            c,
            &[
                (3.4, -11.2),
                (-7.4, 1.6),
                (-1.2, 1.6),
                (-3.6, 11.4),
                (7.6, -2.4),
                (1.0, -2.4),
            ],
            0.8,
        );
    };
    kit.cast(&bolt)?;
    kit.glossy(&bolt)
}

/// A mouse with a scroll wheel.
pub(super) fn scroll(kit: &Kit) -> Drawn {
    kit.ground(0.0, 11.4, 7.5)?;
    let shell = |c: &Context| rrect(c, -7.2, -10.8, 14.4, 21.6, 7.0);
    kit.cast(&shell)?;
    kit.glossy(&shell)?;
    kit.inside(&shell, |_| {
        kit.line(&[(0.0, -11.0), (0.0, -2.6)], 0.7, kit.body.deep, 0.8)?;
        kit.line(&[(-8.0, -2.6), (8.0, -2.6)], 0.7, kit.body.deep, 0.8)
    })?;
    let wheel = |c: &Context| rrect(c, -1.5, -9.2, 3.0, 5.4, 1.4);
    kit.rubber(&wheel)
}

/// A glossy tile with a raised capital T.
pub(super) fn text(kit: &Kit) -> Drawn {
    kit.ground(0.0, 11.4, 9.0)?;
    let tile = |c: &Context| rrect(c, -10.6, -10.6, 21.2, 21.2, 4.6);
    kit.cast(&tile)?;
    kit.glossy(&tile)?;
    let letter = |c: &Context| {
        rrect(c, -6.2, -6.8, 12.4, 3.4, 1.0);
        rrect(c, -1.7, -6.8, 3.4, 13.6, 1.0);
    };
    kit.flat(Rgb::BLACK, 0.3, &|c: &Context| {
        c.save().ok();
        c.translate(0.0, 0.9);
        letter(c);
        c.restore().ok();
    })?;
    kit.solid_in(&kit.paper, &letter)
}

/// A document with a folded corner and lines of text.
pub(super) fn open_file(kit: &Kit) -> Drawn {
    kit.ground(0.0, 11.6, 8.0)?;
    let sheet = |c: &Context| {
        soft_polygon(
            c,
            &[
                (-8.2, -10.8),
                (2.6, -10.8),
                (8.6, -4.8),
                (8.6, 10.8),
                (-8.2, 10.8),
            ],
            1.2,
        );
    };
    kit.cast(&sheet)?;
    kit.solid_in(&kit.paper, &sheet)?;
    let fold = |c: &Context| polygon(c, &[(2.6, -10.8), (2.6, -4.8), (8.6, -4.8)]);
    kit.solid(&fold)?;
    for (y, end) in [(0.2, 4.8), (3.4, 4.8), (6.6, 1.2)] {
        kit.line(&[(-4.6, y), (end, y)], 1.1, kit.body.dark, 0.75)?;
    }
    Ok(())
}

/// A window with a red cross.
pub(super) fn close_application(kit: &Kit) -> Drawn {
    kit.ground(0.0, 11.0, 9.5)?;
    let window = |c: &Context| rrect(c, -10.8, -9.8, 21.6, 19.6, 2.6);
    kit.cast(&window)?;
    kit.solid_in(&kit.steel, &window)?;
    let bar = |c: &Context| rrect(c, -9.6, -8.6, 19.2, 3.6, 1.2);
    kit.glossy(&bar)?;
    let content = |c: &Context| rrect(c, -9.6, -4.0, 19.2, 12.8, 1.3);
    kit.screen(kit.body.base, &content)?;
    red_mark(kit, &|c: &Context| cross_path(c, (0.0, 2.4), 3.0, 2.4))
}

/// A switch, on: a glowing track with a round knob at its right.
pub(super) fn toggle(kit: &Kit) -> Drawn {
    kit.ground(0.0, 7.6, 10.0)?;
    let track = |c: &Context| rrect(c, -11.2, -6.6, 22.4, 13.2, 6.6);
    kit.cast(&track)?;
    kit.rubber(&track)?;
    let lit = |c: &Context| rrect(c, -10.0, -5.4, 20.0, 10.8, 5.4);
    kit.glossy(&lit)?;
    kit.cast(&|c: &Context| disc(c, 4.6, 0.0, 5.0))?;
    kit.sphere(&kit.steel, (4.6, 0.0), 5.0)
}

/// A stopwatch: a crown and button, a ring of metal in the family colour and
/// a white face with ticks and a hand.
fn stopwatch(kit: &Kit) -> Drawn {
    kit.ground(0.0, 11.4, 8.0)?;
    let crown = |c: &Context| rrect(c, -2.2, -11.2, 4.4, 3.2, 1.0);
    kit.metal(&crown)?;
    let button = |c: &Context| {
        capsule(c, (6.2, -7.0), (8.4, -9.2), 2.6);
    };
    kit.metal(&button)?;
    let ring = |c: &Context| disc(c, 0.0, 2.0, 9.4);
    kit.cast(&ring)?;
    kit.glossy(&ring)?;
    kit.sphere(&kit.paper, (0.0, 2.0), 7.4)?;
    for index in 0..12 {
        let angle = f64::from(index) * TAU / 12.0;
        let (inner, outer) = (if index % 3 == 0 { 5.2 } else { 5.9 }, 6.7);
        kit.line(
            &[
                (angle.cos() * inner, 2.0 + angle.sin() * inner),
                (angle.cos() * outer, 2.0 + angle.sin() * outer),
            ],
            if index % 3 == 0 { 0.8 } else { 0.5 },
            kit.body.deep,
            0.8,
        )?;
    }
    Ok(())
}

pub(super) fn timer(kit: &Kit) -> Drawn {
    stopwatch(kit)?;
    let hand = |c: &Context| capsule(c, (0.0, 2.0), (3.4, -2.4), 1.5);
    kit.solid_in(&Palette::of(kit.body.base.darken(0.35)), &hand)?;
    kit.sphere(&kit.steel, (0.0, 2.0), 1.3)
}

/// A stopwatch with a red cross over its face.
pub(super) fn cancel_timer(kit: &Kit) -> Drawn {
    stopwatch(kit)?;
    red_mark(kit, &|c: &Context| cross_path(c, (0.0, 2.0), 3.4, 2.5))
}

/// A sun: a glow, a lit ball and tapering rays.
pub(super) fn brightness(kit: &Kit) -> Drawn {
    let cairo = kit.cairo;
    if kit.shadows {
        cairo.save()?;
        let glow = RadialGradient::new(0.0, 0.0, 4.0, 0.0, 0.0, 12.0);
        glow.add_color_stop_rgba(0.0, kit.body.base.0, kit.body.base.1, kit.body.base.2, 0.42);
        glow.add_color_stop_rgba(1.0, kit.body.base.0, kit.body.base.1, kit.body.base.2, 0.0);
        cairo.set_source(&glow)?;
        cairo.new_path();
        cairo.arc(0.0, 0.0, 12.0, 0.0, TAU);
        cairo.fill()?;
        cairo.restore()?;
    }
    for index in 0..8 {
        let angle = f64::from(index) * TAU / 8.0;
        let ray = move |c: &Context| {
            c.save().ok();
            c.rotate(angle);
            soft_polygon(c, &[(7.0, -1.7), (11.6, 0.0), (7.0, 1.7)], 0.5);
            c.restore().ok();
        };
        kit.glossy(&ray)?;
    }
    kit.cast(&|c: &Context| disc(c, 0.0, 0.0, 5.6))?;
    kit.sphere(&kit.body, (0.0, 0.0), 5.6)
}

/// A shaded crescent moon with two stars.
pub(super) fn sleep(kit: &Kit) -> Drawn {
    kit.ground(-1.0, 11.6, 6.5)?;
    let moon = |c: &Context| {
        c.save().ok();
        c.translate(-1.2, 0.8);
        super::super::crescent(c);
        c.restore().ok();
    };
    kit.cast(&moon)?;
    kit.glossy(&moon)?;
    for (x, y, radius) in [(7.6, -8.0, 1.6), (9.4, -2.0, 1.1)] {
        kit.sphere(&kit.body, (x, y), radius)?;
    }
    Ok(())
}

/// Steps in order: three glossy bars along a rail of three lit dots.
pub(super) fn multi(kit: &Kit) -> Drawn {
    kit.ground(0.0, 11.2, 9.5)?;
    kit.solid_in(&kit.rubber, &|c: &Context| {
        rrect(c, -8.7, -7.0, 2.4, 14.0, 1.2)
    })?;
    for y in [-7.0, 0.0, 7.0] {
        let bar = move |c: &Context| rrect(c, -2.2, y - 2.8, 13.4, 5.6, 2.8);
        kit.cast(&bar)?;
        kit.glossy(&bar)?;
        kit.cast(&move |c: &Context| disc(c, -7.5, y, 2.7))?;
        kit.sphere(&kit.body, (-7.5, y), 2.7)?;
    }
    Ok(())
}

/// A globe: a shaded sphere with meridians and parallels.
pub(super) fn website(kit: &Kit) -> Drawn {
    kit.ground(0.0, 11.4, 8.5)?;
    kit.cast(&|c: &Context| disc(c, 0.0, 0.0, 10.4))?;
    kit.sphere(&kit.body, (0.0, 0.0), 10.4)?;
    let globe = |c: &Context| disc(c, 0.0, 0.0, 10.4);
    kit.inside(&globe, |c| {
        c.set_line_width(0.6);
        c.set_source_rgba(1.0, 1.0, 1.0, 0.4);
        for rx in [4.2, 8.2] {
            oval(c, 0.0, 0.0, rx, 10.4);
            c.stroke()?;
        }
        c.move_to(0.0, -10.4);
        c.line_to(0.0, 10.4);
        for y in [-5.4, 0.0, 5.4] {
            let reach = (10.4_f64 * 10.4 - y * y).sqrt();
            c.move_to(-reach, y);
            c.line_to(reach, y);
        }
        c.stroke()?;
        // A continent or two.
        c.set_source_rgba(1.0, 1.0, 1.0, 0.22);
        tilted_oval(c, -3.0, -2.6, (3.8, 2.4), 0.5);
        c.fill()?;
        tilted_oval(c, 4.2, 3.4, (3.0, 2.0), -0.3);
        c.fill()
    })?;
    kit.gloss(&globe, 0.35)
}
