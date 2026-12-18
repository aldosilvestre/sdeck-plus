//! Weather: cloud, sun, rain, snow, lightning and fog, each in the colours
//! the real thing has (a white cloud, a golden sun, blue drops, a yellow
//! bolt) whatever the reading's accent is, so no two read alike.

use super::super::material::{capsule, soft_polygon, Drawn, Kit, Palette, Rgb};
use gtk::cairo::Context;
use std::f64::consts::TAU;

/// The cloud outline of the line glyph, moved by `(x, y)` and scaled.
fn cloud_at(c: &Context, (x, y): (f64, f64), scale: f64) {
    c.save().ok();
    c.translate(x, y);
    c.scale(scale, scale);
    super::super::cloud(c);
    c.restore().ok();
}

/// Cloud white, darker by `shade` (0 fair, 0.4 thunder).
fn cloud_material(shade: f64) -> Palette {
    let base = Rgb(0.86, 0.90, 0.97).darken(shade);
    Palette {
        light: Rgb(0.99, 0.995, 1.0).darken(shade * 0.6),
        base,
        dark: base.darken(0.34),
        deep: base.darken(0.64),
    }
}

fn cloud(kit: &Kit, at: (f64, f64), scale: f64, shade: f64) -> Drawn {
    let shape = move |c: &Context| cloud_at(c, at, scale);
    kit.cast(&shape)?;
    kit.solid_in(&cloud_material(shade), &shape)
}

pub(super) fn plain_cloud(kit: &Kit) -> Drawn {
    cloud(kit, (0.0, 1.0), 1.0, 0.0)
}

pub(super) const GOLD: Rgb = Rgb(1.0, 0.79, 0.20);

/// A golden ball with `rays` bold, tapering rays around it.
pub(super) fn sun(kit: &Kit, (x, y): (f64, f64), radius: f64, rays: bool, gold: Rgb) -> Drawn {
    let palette = Palette::of(gold);
    if rays {
        for index in 0..8 {
            let angle = f64::from(index) * TAU / 8.0;
            let ray = move |c: &Context| {
                c.save().ok();
                c.translate(x, y);
                c.rotate(angle);
                soft_polygon(
                    c,
                    &[
                        (radius + 1.0, -1.4),
                        (radius + 4.4, 0.0),
                        (radius + 1.0, 1.4),
                    ],
                    0.4,
                );
                c.restore().ok();
            };
            kit.solid_in(&palette, &ray)?;
        }
    }
    kit.cast(&move |c: &Context| super::super::material::disc(c, x, y, radius))?;
    kit.sphere(&palette, (x, y), radius)
}

pub(super) fn partly_cloudy(kit: &Kit) -> Drawn {
    sun(kit, (-4.6, -4.8), 4.7, true, GOLD)?;
    cloud(kit, (2.4, 3.6), 0.9, 0.0)
}

/// A teardrop with its point up.
fn drop(c: &Context, (x, y): (f64, f64), height: f64) {
    let radius = height * 0.3;
    let centre = y + height / 2.0 - radius;
    c.new_sub_path();
    c.move_to(x, y - height / 2.0);
    c.curve_to(
        x + radius * 0.4,
        centre - radius * 1.5,
        x + radius,
        centre - radius * 0.3,
        x + radius,
        centre,
    );
    c.arc(x, centre, radius, 0.0, std::f64::consts::PI);
    c.curve_to(
        x - radius,
        centre - radius * 0.3,
        x - radius * 0.4,
        centre - radius * 1.5,
        x,
        y - height / 2.0,
    );
    c.close_path();
}

pub(super) fn rain(kit: &Kit) -> Drawn {
    cloud(kit, (0.0, -4.6), 0.96, 0.08)?;
    let blue = Palette::of(Rgb(0.28, 0.60, 1.0));
    for (x, y) in [(-6.4, 8.2), (0.0, 9.6), (6.4, 8.2)] {
        let shape = move |c: &Context| drop(c, (x, y), 8.6);
        kit.glossy_in(&blue, &shape)?;
    }
    Ok(())
}

/// A snowflake: three bold crossing bars in ice white.
fn flake(kit: &Kit, (x, y): (f64, f64), reach: f64) -> Drawn {
    let bars = move |c: &Context| {
        for index in 0..3 {
            let angle = f64::from(index) * TAU / 6.0 + 0.2;
            let (dx, dy) = (angle.cos() * reach, angle.sin() * reach);
            capsule(c, (x - dx, y - dy), (x + dx, y + dy), 1.9);
        }
    };
    kit.flat(Rgb(0.05, 0.10, 0.25), 0.4, &move |c: &Context| {
        c.save().ok();
        c.translate(0.0, 0.5);
        bars(c);
        c.restore().ok();
    })?;
    kit.flat(Rgb(0.96, 0.98, 1.0), 1.0, &bars)
}

pub(super) fn snow(kit: &Kit) -> Drawn {
    cloud(kit, (0.0, -4.6), 0.96, 0.12)?;
    for (x, y) in [(-5.6, 8.4), (5.4, 9.2)] {
        flake(kit, (x, y), 3.8)?;
    }
    Ok(())
}

pub(super) fn storm(kit: &Kit) -> Drawn {
    cloud(kit, (0.0, -5.2), 0.98, 0.42)?;
    let yellow = Palette::of(Rgb(1.0, 0.84, 0.16));
    let bolt = |c: &Context| {
        soft_polygon(
            c,
            &[
                (3.8, -1.6),
                (-5.6, 6.4),
                (-1.0, 6.4),
                (-4.2, 13.2),
                (7.0, 3.6),
                (2.0, 3.6),
                (5.8, -1.6),
            ],
            0.5,
        );
    };
    kit.cast(&bolt)?;
    kit.glossy_in(&yellow, &bolt)
}

pub(super) fn fog(kit: &Kit) -> Drawn {
    cloud(kit, (0.0, -5.4), 0.9, 0.1)?;
    let mist = Palette {
        light: Rgb(0.97, 0.98, 1.0),
        base: Rgb(0.84, 0.87, 0.94),
        dark: Rgb(0.56, 0.62, 0.74),
        deep: Rgb(0.25, 0.30, 0.42),
    };
    for (y, from, to) in [(5.6, -10.0, 9.0), (9.1, -6.5, 10.5), (12.6, -9.0, 5.0)] {
        kit.solid_in(&mist, &move |c: &Context| {
            capsule(c, (from, y), (to, y), 2.4);
        })?;
    }
    Ok(())
}
