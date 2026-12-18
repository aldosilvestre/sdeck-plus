//! Weather: shaded cloud, sun, rain, snow, lightning and fog.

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

fn cloud_material(kit: &Kit, shade: f64) -> Palette {
    let base = kit.body.base.darken(shade);
    Palette {
        light: Rgb(0.97, 0.98, 1.0).mix(base, 0.12),
        base: base.lighten(0.2),
        dark: base.darken(0.25),
        deep: base.darken(0.6),
    }
}

fn cloud(kit: &Kit, at: (f64, f64), scale: f64, shade: f64) -> Drawn {
    let shape = move |c: &Context| cloud_at(c, at, scale);
    kit.cast(&shape)?;
    kit.solid_in(&cloud_material(kit, shade), &shape)
}

pub(super) fn plain_cloud(kit: &Kit) -> Drawn {
    kit.ground(0.0, 9.4, 9.0)?;
    cloud(kit, (0.0, 1.0), 1.0, 0.0)
}

fn sun(kit: &Kit, (x, y): (f64, f64), radius: f64, rays: bool) -> Drawn {
    let yellow = kit.hue(Rgb(0.99, 0.80, 0.25));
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
                        (radius + 1.0, -0.9),
                        (radius + 3.4, 0.0),
                        (radius + 1.0, 0.9),
                    ],
                    0.3,
                );
                c.restore().ok();
            };
            kit.solid_in(&Palette::of(yellow), &ray)?;
        }
    }
    kit.sphere(&Palette::of(yellow), (x, y), radius)
}

pub(super) fn partly_cloudy(kit: &Kit) -> Drawn {
    kit.ground(1.0, 10.6, 8.5)?;
    sun(kit, (-4.6, -4.6), 4.2, true)?;
    cloud(kit, (2.0, 3.6), 0.8, 0.0)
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
    kit.ground(0.0, 11.6, 7.0)?;
    cloud(kit, (0.0, -4.0), 0.92, 0.0)?;
    let blue = Palette::of(kit.hue(Rgb(0.36, 0.62, 0.97)));
    for (x, y) in [(-5.8, 8.0), (0.0, 9.0), (5.8, 8.0)] {
        let shape = move |c: &Context| drop(c, (x, y), 7.6);
        kit.glossy_in(&blue, &shape)?;
    }
    Ok(())
}

pub(super) fn snow(kit: &Kit) -> Drawn {
    kit.ground(0.0, 11.6, 7.0)?;
    cloud(kit, (0.0, -4.0), 0.92, 0.0)?;
    for (x, y) in [(-6.0, 8.0), (0.0, 9.4), (6.0, 8.0)] {
        for angle in [0.0, TAU / 6.0, TAU / 3.0] {
            let reach = 3.4;
            let spoke = (angle.cos() * reach, angle.sin() * reach);
            kit.line(
                &[(x - spoke.0, y - spoke.1), (x + spoke.0, y + spoke.1)],
                1.1,
                Rgb(0.2, 0.3, 0.5),
                0.5,
            )?;
            kit.line(
                &[(x - spoke.0, y - spoke.1), (x + spoke.0, y + spoke.1)],
                0.8,
                Rgb::WHITE,
                0.97,
            )?;
        }
        kit.sphere(
            &Palette::of(Rgb::WHITE.mix(kit.body.base, 0.2)),
            (x, y),
            1.0,
        )?;
    }
    Ok(())
}

pub(super) fn storm(kit: &Kit) -> Drawn {
    kit.ground(0.0, 11.8, 7.0)?;
    cloud(kit, (0.0, -4.0), 0.92, 0.25)?;
    let yellow = Palette::of(kit.hue(Rgb(0.99, 0.82, 0.22)));
    let bolt = |c: &Context| {
        soft_polygon(
            c,
            &[
                (3.0, 2.2),
                (-5.4, 8.8),
                (-1.0, 8.8),
                (-3.6, 12.8),
                (6.6, 5.2),
                (2.0, 5.2),
                (4.8, 2.2),
            ],
            0.4,
        );
    };
    kit.cast(&bolt)?;
    kit.glossy_in(&yellow, &bolt)
}

pub(super) fn fog(kit: &Kit) -> Drawn {
    kit.ground(0.0, 11.6, 7.0)?;
    cloud(kit, (0.0, -4.0), 0.92, 0.0)?;
    for (y, half, alpha) in [(7.6, 9.2, 1.0), (11.2, 6.4, 0.6)] {
        kit.faded(alpha, || {
            kit.solid_in(&cloud_material(kit, 0.0), &move |c: &Context| {
                capsule(c, (-half, y), (half, y), 2.2);
            })
        })?;
    }
    Ok(())
}
