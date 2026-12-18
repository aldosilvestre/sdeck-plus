//! Media: notes and transport buttons, all glossy and beveled.

use super::super::material::{capsule, polygon, rrect, soft_polygon, tilted_oval, Drawn, Kit};
use super::red_mark;
use gtk::cairo::Context;

/// A glossy triangle pointing right, its left edge at `x`, `height` tall.
fn triangle(c: &Context, x: f64, width: f64, height: f64) {
    soft_polygon(
        c,
        &[(x, -height / 2.0), (x + width, 0.0), (x, height / 2.0)],
        1.3,
    );
}

/// Two beamed eighth notes.
pub(super) fn play_sound(kit: &Kit) -> Drawn {
    kit.ground(0.0, 10.8, 9.0)?;
    let beam = |c: &Context| polygon(c, &[(-3.8, -9.2), (9.4, -11.6), (9.4, -8.2), (-3.8, -5.8)]);
    let stems = |c: &Context| {
        rrect(c, -4.4, -9.0, 1.7, 15.5, 0.6);
        rrect(c, 8.0, -11.4, 1.7, 15.7, 0.6);
    };
    let heads = |c: &Context| {
        tilted_oval(c, -6.8, 6.4, (3.9, 3.0), -0.4);
        tilted_oval(c, 5.7, 4.2, (3.9, 3.0), -0.4);
    };
    kit.cast(&heads)?;
    kit.solid(&stems)?;
    kit.glossy(&heads)?;
    kit.glossy(&beam)
}

/// A play triangle beside two pause bars.
pub(super) fn play_pause(kit: &Kit) -> Drawn {
    kit.ground(0.0, 10.2, 9.0)?;
    let play = |c: &Context| triangle(c, -11.4, 11.6, 19.0);
    let bars = |c: &Context| {
        rrect(c, 3.4, -9.5, 3.6, 19.0, 1.5);
        rrect(c, 8.6, -9.5, 3.6, 19.0, 1.5);
    };
    kit.cast(&play)?;
    kit.glossy(&play)?;
    kit.cast(&bars)?;
    kit.glossy(&bars)
}

pub(super) fn pause(kit: &Kit) -> Drawn {
    kit.ground(0.0, 10.4, 8.0)?;
    for x in [-8.2, 2.4] {
        let bar = move |c: &Context| rrect(c, x, -9.6, 5.8, 19.2, 2.2);
        kit.cast(&bar)?;
        kit.glossy(&bar)?;
    }
    Ok(())
}

pub(super) fn stop(kit: &Kit) -> Drawn {
    kit.ground(0.0, 10.6, 8.5)?;
    let square = |c: &Context| rrect(c, -9.6, -9.6, 19.2, 19.2, 3.8);
    kit.cast(&square)?;
    kit.glossy(&square)
}

/// A triangle against a bar: skip forward (`forward`) or back.
pub(super) fn skip(kit: &Kit, forward: bool) -> Drawn {
    let side = if forward { 1.0 } else { -1.0 };
    kit.ground(0.0, 10.2, 9.0)?;
    let triangle_shape = move |c: &Context| {
        soft_polygon(
            c,
            &[(-10.8 * side, -8.8), (3.4 * side, 0.0), (-10.8 * side, 8.8)],
            1.3,
        );
    };
    let bar = move |c: &Context| rrect(c, if forward { 6.4 } else { -10.2 }, -8.8, 3.8, 17.6, 1.4);
    kit.cast(&triangle_shape)?;
    kit.glossy(&triangle_shape)?;
    kit.cast(&bar)?;
    kit.glossy(&bar)
}

/// The big play triangle of Now playing.
pub(super) fn play(kit: &Kit) -> Drawn {
    kit.ground(0.0, 10.6, 8.0)?;
    let shape = |c: &Context| triangle(c, -7.4, 18.0, 20.4);
    kit.cast(&shape)?;
    kit.glossy(&shape)
}

/// A single note in grey with a slash: nothing is playing.
pub(super) fn media_idle(kit: &Kit) -> Drawn {
    let kit = kit.desaturated();
    kit.ground(0.0, 10.8, 7.0)?;
    let head = |c: &Context| tilted_oval(c, -3.6, 6.6, (4.2, 3.3), -0.4);
    let stem = |c: &Context| rrect(c, 0.0, -10.4, 1.9, 16.6, 0.7);
    let flag = |c: &Context| {
        c.move_to(1.9, -10.4);
        c.curve_to(4.0, -6.8, 9.2, -6.6, 9.0, -0.8);
        c.curve_to(8.0, -4.6, 5.4, -4.8, 1.9, -5.6);
        c.close_path();
    };
    kit.cast(&head)?;
    kit.solid(&stem)?;
    kit.solid(&flag)?;
    kit.glossy(&head)?;
    red_mark(&kit, &|c: &Context| {
        capsule(c, (-9.0, -9.4), (9.0, 9.6), 2.5)
    })
}
