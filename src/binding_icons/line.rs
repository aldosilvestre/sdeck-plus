//! The two-tone line glyphs, drawn below the realistic size, and the path
//! helpers they are built from.

use super::{BindingIcon, EMPHASIS, SOFT_ALPHA, STROKE};
use gtk::cairo::{self, Context};
use std::f64::consts::{PI, TAU};

pub(super) fn rounded(cairo: &Context, x: f64, y: f64, width: f64, height: f64, radius: f64) {
    cairo.new_sub_path();
    cairo.arc(x + width - radius, y + radius, radius, -PI / 2.0, 0.0);
    cairo.arc(
        x + width - radius,
        y + height - radius,
        radius,
        0.0,
        PI / 2.0,
    );
    cairo.arc(x + radius, y + height - radius, radius, PI / 2.0, PI);
    cairo.arc(x + radius, y + radius, radius, PI, 3.0 * PI / 2.0);
    cairo.close_path();
}

fn polyline(cairo: &Context, points: &[(f64, f64)]) {
    if let Some((&(x, y), rest)) = points.split_first() {
        cairo.move_to(x, y);
        for &(x, y) in rest {
            cairo.line_to(x, y);
        }
    }
}

fn closed(cairo: &Context, points: &[(f64, f64)]) {
    polyline(cairo, points);
    cairo.close_path();
}

fn circle(cairo: &Context, x: f64, y: f64, radius: f64) {
    cairo.new_sub_path();
    cairo.arc(x, y, radius, 0.0, TAU);
}

#[cfg(test)]
thread_local! {
    /// Every stroke width glyphs asked for, in grid units, for tests.
    pub(super) static STROKES: std::cell::RefCell<Vec<f64>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The two layers of a duotone glyph in one ink: a soft fill and a crisp
/// primary stroke or fill. Each call consumes the current path.
#[derive(Clone, Copy)]
pub(super) struct Pen {
    pub(super) red: f64,
    pub(super) green: f64,
    pub(super) blue: f64,
}

impl Pen {
    fn primary(self, cairo: &Context) {
        cairo.set_source_rgb(self.red, self.green, self.blue);
    }

    /// Stroke the path in the primary ink.
    fn line(self, cairo: &Context) -> Result<(), cairo::Error> {
        #[cfg(test)]
        STROKES.with(|widths| widths.borrow_mut().push(cairo.line_width()));
        self.primary(cairo);
        cairo.stroke()
    }

    /// Stroke the path in the primary ink with the emphasis weight, as much
    /// heavier than the base stroke as [`EMPHASIS`] is than [`STROKE`].
    fn bold(self, cairo: &Context) -> Result<(), cairo::Error> {
        cairo.save()?;
        cairo.set_line_width(cairo.line_width() * EMPHASIS / STROKE);
        let result = self.line(cairo);
        cairo.restore()?;
        result
    }

    /// Fill the path in the primary ink.
    fn solid(self, cairo: &Context) -> Result<(), cairo::Error> {
        self.primary(cairo);
        cairo.fill()
    }

    /// Fill the path with the soft secondary layer only.
    fn soft(self, cairo: &Context) -> Result<(), cairo::Error> {
        cairo.set_source_rgba(self.red, self.green, self.blue, SOFT_ALPHA);
        cairo.fill()
    }

    /// The duotone: a soft fill under a primary outline of the same path.
    fn duo(self, cairo: &Context) -> Result<(), cairo::Error> {
        cairo.set_source_rgba(self.red, self.green, self.blue, SOFT_ALPHA);
        cairo.fill_preserve()?;
        self.line(cairo)
    }
}

/// A microphone body, shifted left so a +/- mark fits on its right.
fn microphone(cairo: &Context, pen: Pen) -> Result<(), cairo::Error> {
    rounded(cairo, -7.0, -10.5, 7.5, 13.5, 3.75);
    pen.duo(cairo)?;
    cairo.new_sub_path();
    cairo.arc(-3.25, -0.5, 7.0, 0.0, PI);
    polyline(cairo, &[(-3.25, 6.5), (-3.25, 10.5)]);
    polyline(cairo, &[(-7.0, 10.5), (0.5, 10.5)]);
    pen.line(cairo)
}

/// A speaker body pointing right, its mouth at x = -1.
fn speaker(cairo: &Context, pen: Pen) -> Result<(), cairo::Error> {
    closed(
        cairo,
        &[
            (-10.5, -3.5),
            (-6.5, -3.5),
            (-1.5, -8.5),
            (-1.5, 8.5),
            (-6.5, 3.5),
            (-10.5, 3.5),
        ],
    );
    pen.duo(cairo)
}

fn stopwatch(cairo: &Context, pen: Pen) -> Result<(), cairo::Error> {
    circle(cairo, 0.0, 2.0, 8.5);
    pen.duo(cairo)?;
    polyline(cairo, &[(-3.0, -10.5), (3.0, -10.5)]);
    polyline(cairo, &[(0.0, -10.5), (0.0, -6.5)]);
    polyline(cairo, &[(6.5, -6.0), (8.0, -7.5)]);
    pen.line(cairo)
}

/// A cloud outline about 20 units wide, its flat base at y = 6.
pub(super) fn cloud(cairo: &Context) {
    cairo.new_sub_path();
    cairo.move_to(-6.5, 6.0);
    cairo.line_to(7.0, 6.0);
    cairo.arc_negative(7.0, 1.5, 4.5, PI / 2.0, -PI / 2.0);
    cairo.arc_negative(1.0, -2.0, 6.0, -0.165, -PI + 0.35);
    cairo.arc_negative(-6.5, 1.5, 4.5, -PI / 2.0, -3.0 * PI / 2.0);
    cairo.close_path();
}

/// A smaller cloud raised to leave room for weather below it.
fn raised_cloud(cairo: &Context, pen: Pen) -> Result<(), cairo::Error> {
    cairo.save()?;
    cairo.translate(0.0, -4.0);
    cairo.scale(0.85, 0.85);
    cloud(cairo);
    cairo.restore()?;
    pen.duo(cairo)
}

/// A folder with its tab on the left, front edge at y = -1.5.
fn folder(cairo: &Context, pen: Pen) -> Result<(), cairo::Error> {
    closed(
        cairo,
        &[
            (-10.5, -8.0),
            (-4.0, -8.0),
            (-1.5, -5.0),
            (10.5, -5.0),
            (10.5, 8.5),
            (-10.5, 8.5),
        ],
    );
    pen.duo(cairo)?;
    polyline(cairo, &[(-10.5, -1.5), (10.5, -1.5)]);
    pen.line(cairo)
}

/// A crescent moon: the disc of radius 9 minus an offset disc.
pub(super) fn crescent(cairo: &Context) {
    let (outer, (cx, cy), inner) = (9.0_f64, (5.0_f64, -4.5_f64), 7.5_f64);
    let distance = cx.hypot(cy);
    let toward = cy.atan2(cx);
    let spread =
        ((outer * outer - inner * inner + distance * distance) / (2.0 * distance * outer)).acos();
    let on_outer = |angle: f64| (outer * angle.cos(), outer * angle.sin());
    let (first, second) = (on_outer(toward + spread), on_outer(toward - spread));
    cairo.new_sub_path();
    // Around the far side of the outer disc, then back along the inner one.
    cairo.arc(0.0, 0.0, outer, toward + spread, toward - spread + TAU);
    cairo.arc_negative(
        cx,
        cy,
        inner,
        (second.1 - cy).atan2(second.0 - cx),
        (first.1 - cy).atan2(first.0 - cx),
    );
    cairo.close_path();
}

pub(super) fn glyph(cairo: &Context, icon: BindingIcon, pen: Pen) -> Result<(), cairo::Error> {
    match icon {
        BindingIcon::MissingFile => {
            circle(cairo, 0.0, 0.0, 10.5);
            pen.soft(cairo)?;
            polyline(cairo, &[(-5.5, -5.5), (5.5, 5.5)]);
            polyline(cairo, &[(5.5, -5.5), (-5.5, 5.5)]);
            pen.bold(cairo)
        }
        BindingIcon::NoAction => {
            circle(cairo, 0.0, 0.0, 9.0);
            pen.duo(cairo)?;
            polyline(cairo, &[(-6.4, 6.4), (6.4, -6.4)]);
            pen.line(cairo)
        }
        BindingIcon::GoToPage => {
            rounded(cairo, -2.0, -10.0, 12.0, 20.0, 3.0);
            pen.duo(cairo)?;
            polyline(cairo, &[(-11.0, 0.0), (4.0, 0.0)]);
            polyline(cairo, &[(0.0, -4.0), (4.0, 0.0), (0.0, 4.0)]);
            pen.line(cairo)
        }
        BindingIcon::NextPage | BindingIcon::PreviousPage => {
            let side = if icon == BindingIcon::NextPage {
                1.0
            } else {
                -1.0
            };
            circle(cairo, 0.0, 0.0, 10.5);
            pen.soft(cairo)?;
            polyline(
                cairo,
                &[(-2.5 * side, -6.0), (3.5 * side, 0.0), (-2.5 * side, 6.0)],
            );
            pen.bold(cairo)
        }
        BindingIcon::Folder => folder(cairo, pen),
        BindingIcon::ParentFolder => {
            folder(cairo, pen)?;
            polyline(cairo, &[(0.0, 6.0), (0.0, 1.5)]);
            polyline(cairo, &[(-3.0, 4.0), (0.0, 1.0), (3.0, 4.0)]);
            pen.line(cairo)
        }
        BindingIcon::Command => {
            rounded(cairo, -11.0, -9.0, 22.0, 18.0, 3.5);
            pen.duo(cairo)?;
            polyline(cairo, &[(-6.0, -3.5), (-2.0, 0.0), (-6.0, 3.5)]);
            polyline(cairo, &[(1.0, 4.0), (6.0, 4.0)]);
            pen.line(cairo)
        }
        BindingIcon::Application => {
            for (x, y) in [(-10.5, -10.5), (1.5, -10.5), (-10.5, 1.5)] {
                rounded(cairo, x, y, 9.0, 9.0, 2.5);
            }
            pen.duo(cairo)?;
            circle(cairo, 6.0, 6.0, 4.5);
            pen.duo(cairo)
        }
        BindingIcon::Shortcut => {
            rounded(cairo, -11.0, -8.0, 22.0, 16.0, 3.5);
            pen.duo(cairo)?;
            for (x, y) in [(-6.5, -3.0), (-2.2, -3.0), (2.2, -3.0), (6.5, -3.0)] {
                circle(cairo, x, y, 1.3);
            }
            pen.solid(cairo)?;
            polyline(cairo, &[(-5.0, 3.0), (5.0, 3.0)]);
            pen.line(cairo)
        }
        BindingIcon::NamedEvent => {
            closed(
                cairo,
                &[
                    (2.5, -11.0),
                    (-7.5, 2.0),
                    (-0.5, 2.0),
                    (-2.5, 11.0),
                    (7.5, -2.0),
                    (0.5, -2.0),
                ],
            );
            pen.duo(cairo)
        }
        BindingIcon::PlaySound => {
            circle(cairo, -6.5, 6.5, 3.2);
            circle(cairo, 6.0, 4.5, 3.2);
            pen.duo(cairo)?;
            polyline(cairo, &[(-3.3, 6.5), (-3.3, -7.0)]);
            polyline(cairo, &[(9.2, 4.5), (9.2, -9.0)]);
            pen.line(cairo)?;
            polyline(cairo, &[(-3.3, -7.0), (9.2, -9.0)]);
            pen.bold(cairo)
        }
        BindingIcon::PlayPause => {
            closed(cairo, &[(-10.5, -8.0), (-1.5, 0.0), (-10.5, 8.0)]);
            pen.duo(cairo)?;
            polyline(cairo, &[(4.0, -7.5), (4.0, 7.5)]);
            polyline(cairo, &[(9.5, -7.5), (9.5, 7.5)]);
            pen.bold(cairo)
        }
        BindingIcon::Pause => {
            rounded(cairo, -8.0, -9.0, 5.5, 18.0, 2.0);
            rounded(cairo, 2.5, -9.0, 5.5, 18.0, 2.0);
            pen.duo(cairo)
        }
        BindingIcon::Stop => {
            rounded(cairo, -8.5, -8.5, 17.0, 17.0, 3.5);
            pen.duo(cairo)
        }
        BindingIcon::NextTrack | BindingIcon::PreviousTrack => {
            let side = if icon == BindingIcon::NextTrack {
                1.0
            } else {
                -1.0
            };
            closed(
                cairo,
                &[(-9.0 * side, -8.0), (3.5 * side, 0.0), (-9.0 * side, 8.0)],
            );
            pen.duo(cairo)?;
            polyline(cairo, &[(8.5 * side, -8.0), (8.5 * side, 8.0)]);
            pen.bold(cairo)
        }
        BindingIcon::VolumeUp => {
            speaker(cairo, pen)?;
            polyline(cairo, &[(3.5, 0.0), (10.5, 0.0)]);
            polyline(cairo, &[(7.0, -3.5), (7.0, 3.5)]);
            pen.line(cairo)
        }
        BindingIcon::VolumeDown => {
            speaker(cairo, pen)?;
            polyline(cairo, &[(3.5, 0.0), (10.5, 0.0)]);
            pen.line(cairo)
        }
        BindingIcon::Mute => {
            speaker(cairo, pen)?;
            polyline(cairo, &[(4.0, -3.5), (11.0, 3.5)]);
            polyline(cairo, &[(11.0, -3.5), (4.0, 3.5)]);
            pen.line(cairo)
        }
        BindingIcon::AudioOutput => {
            cairo.arc(0.0, 2.0, 9.0, PI, TAU);
            pen.line(cairo)?;
            rounded(cairo, -11.0, 0.5, 6.0, 10.0, 2.5);
            rounded(cairo, 5.0, 0.5, 6.0, 10.0, 2.5);
            pen.duo(cairo)
        }
        BindingIcon::AudioInput => {
            rounded(cairo, -4.0, -11.0, 8.0, 14.0, 4.0);
            pen.duo(cairo)?;
            cairo.arc(0.0, 0.5, 8.0, 0.0, PI);
            polyline(cairo, &[(0.0, 8.5), (0.0, 11.5)]);
            polyline(cairo, &[(-4.5, 11.5), (4.5, 11.5)]);
            pen.line(cairo)
        }
        BindingIcon::InputVolumeUp => {
            microphone(cairo, pen)?;
            polyline(cairo, &[(5.0, -6.0), (11.0, -6.0)]);
            polyline(cairo, &[(8.0, -9.0), (8.0, -3.0)]);
            pen.line(cairo)
        }
        BindingIcon::InputVolumeDown => {
            microphone(cairo, pen)?;
            polyline(cairo, &[(5.0, -6.0), (11.0, -6.0)]);
            pen.line(cairo)
        }
        BindingIcon::InputMute => {
            microphone(cairo, pen)?;
            polyline(cairo, &[(-9.5, -9.5), (9.5, 9.5)]);
            pen.line(cairo)
        }
        BindingIcon::Scroll => {
            rounded(cairo, -6.5, -10.5, 13.0, 21.0, 6.5);
            pen.duo(cairo)?;
            polyline(cairo, &[(0.0, -6.5), (0.0, -3.0)]);
            pen.bold(cairo)
        }
        BindingIcon::Text => {
            rounded(cairo, -10.5, -10.5, 21.0, 21.0, 5.0);
            pen.soft(cairo)?;
            polyline(
                cairo,
                &[(-6.0, -4.5), (-6.0, -6.0), (6.0, -6.0), (6.0, -4.5)],
            );
            polyline(cairo, &[(0.0, -6.0), (0.0, 6.5)]);
            polyline(cairo, &[(-2.5, 6.5), (2.5, 6.5)]);
            pen.bold(cairo)
        }
        BindingIcon::OpenFile => {
            closed(
                cairo,
                &[
                    (-8.0, -10.5),
                    (2.5, -10.5),
                    (8.5, -4.5),
                    (8.5, 10.5),
                    (-8.0, 10.5),
                ],
            );
            pen.duo(cairo)?;
            polyline(cairo, &[(2.5, -10.5), (2.5, -4.5), (8.5, -4.5)]);
            polyline(cairo, &[(-4.0, 1.0), (4.5, 1.0)]);
            polyline(cairo, &[(-4.0, 5.5), (2.0, 5.5)]);
            pen.line(cairo)
        }
        BindingIcon::Website => {
            circle(cairo, 0.0, 0.0, 10.5);
            pen.duo(cairo)?;
            cairo.save()?;
            cairo.scale(0.45, 1.0);
            circle(cairo, 0.0, 0.0, 10.5);
            cairo.restore()?;
            polyline(cairo, &[(-10.5, 0.0), (10.5, 0.0)]);
            pen.line(cairo)
        }
        BindingIcon::CloseApplication => {
            rounded(cairo, -10.0, -10.0, 20.0, 20.0, 4.0);
            pen.duo(cairo)?;
            polyline(cairo, &[(-4.0, -4.0), (4.0, 4.0)]);
            polyline(cairo, &[(4.0, -4.0), (-4.0, 4.0)]);
            pen.bold(cairo)
        }
        BindingIcon::Toggle => {
            rounded(cairo, -11.0, -6.5, 22.0, 13.0, 6.5);
            pen.duo(cairo)?;
            circle(cairo, 4.5, 0.0, 3.6);
            pen.solid(cairo)
        }
        BindingIcon::Timer => {
            stopwatch(cairo, pen)?;
            polyline(cairo, &[(0.0, 2.0), (0.0, -2.5)]);
            polyline(cairo, &[(0.0, 2.0), (3.5, 4.0)]);
            pen.line(cairo)
        }
        BindingIcon::CancelTimer => {
            stopwatch(cairo, pen)?;
            polyline(cairo, &[(-3.0, -1.0), (3.0, 5.0)]);
            polyline(cairo, &[(3.0, -1.0), (-3.0, 5.0)]);
            pen.line(cairo)
        }
        BindingIcon::Brightness => {
            circle(cairo, 0.0, 0.0, 4.5);
            pen.duo(cairo)?;
            for index in 0..8 {
                let angle = f64::from(index) * TAU / 8.0;
                polyline(
                    cairo,
                    &[
                        (angle.cos() * 7.8, angle.sin() * 7.8),
                        (angle.cos() * 10.5, angle.sin() * 10.5),
                    ],
                );
            }
            pen.line(cairo)
        }
        BindingIcon::Sleep => {
            cairo.translate(-1.0, 1.0);
            crescent(cairo);
            pen.duo(cairo)?;
            circle(cairo, 7.5, -8.0, 1.2);
            pen.solid(cairo)
        }
        BindingIcon::ObsScene => {
            rounded(cairo, -11.0, -8.5, 22.0, 17.0, 3.5);
            pen.duo(cairo)?;
            closed(cairo, &[(-3.0, -4.0), (4.5, 0.0), (-3.0, 4.0)]);
            pen.duo(cairo)
        }
        BindingIcon::Record => {
            circle(cairo, 0.0, 0.0, 10.0);
            pen.duo(cairo)?;
            circle(cairo, 0.0, 0.0, 5.0);
            pen.solid(cairo)
        }
        BindingIcon::Stream => {
            circle(cairo, 0.0, 0.0, 4.5);
            pen.soft(cairo)?;
            circle(cairo, 0.0, 0.0, 2.3);
            pen.solid(cairo)?;
            for radius in [6.5, 10.5] {
                cairo.new_sub_path();
                cairo.arc(0.0, 0.0, radius, -0.75, 0.75);
                cairo.new_sub_path();
                cairo.arc(0.0, 0.0, radius, PI - 0.75, PI + 0.75);
            }
            pen.line(cairo)
        }
        BindingIcon::MicrophoneMute => {
            rounded(cairo, -3.75, -10.5, 7.5, 13.5, 3.75);
            pen.duo(cairo)?;
            cairo.new_sub_path();
            cairo.arc(0.0, -0.5, 7.5, 0.0, PI);
            polyline(cairo, &[(0.0, 7.0), (0.0, 10.5)]);
            polyline(cairo, &[(-9.5, -9.5), (9.5, 9.5)]);
            pen.line(cairo)
        }
        BindingIcon::Visibility => {
            cairo.move_to(-11.0, 0.0);
            cairo.curve_to(-6.0, -8.5, 6.0, -8.5, 11.0, 0.0);
            cairo.curve_to(6.0, 8.5, -6.0, 8.5, -11.0, 0.0);
            cairo.close_path();
            pen.duo(cairo)?;
            circle(cairo, 0.0, 0.0, 3.3);
            pen.solid(cairo)
        }
        BindingIcon::SwipeLeft | BindingIcon::SwipeRight => {
            // A fingertip with a motion trail ahead of it.
            let side = if icon == BindingIcon::SwipeLeft {
                -1.0
            } else {
                1.0
            };
            circle(cairo, -6.5 * side, 0.0, 4.0);
            pen.duo(cairo)?;
            polyline(cairo, &[(-side, 0.0), (10.0 * side, 0.0)]);
            polyline(
                cairo,
                &[(6.0 * side, -4.5), (10.5 * side, 0.0), (6.0 * side, 4.5)],
            );
            pen.line(cairo)
        }
        BindingIcon::Tap => {
            // A fingertip with a short burst above it.
            circle(cairo, 0.0, 4.0, 5.0);
            pen.duo(cairo)?;
            for angle in [-0.75, -0.5, -0.25] {
                let (x, y) = ((angle * PI).cos(), (angle * PI).sin());
                polyline(
                    cairo,
                    &[(x * 8.0, 4.0 + y * 8.0), (x * 11.5, 4.0 + y * 11.5)],
                );
            }
            pen.line(cairo)
        }
        BindingIcon::Hold => {
            // A fingertip inside a three-quarter progress ring.
            circle(cairo, 0.0, 0.0, 4.5);
            pen.duo(cairo)?;
            circle(cairo, 0.0, 0.0, 9.5);
            pen.soft(cairo)?;
            cairo.arc(0.0, 0.0, 9.5, -PI / 2.0, PI);
            pen.bold(cairo)
        }
        BindingIcon::Volume => {
            speaker(cairo, pen)?;
            for (radius, reach) in [(5.0, 0.8), (9.5, 0.85)] {
                cairo.new_sub_path();
                cairo.arc(0.5, 0.0, radius, -reach, reach);
            }
            pen.line(cairo)
        }
        BindingIcon::Cloud => {
            cairo.translate(0.0, 1.0);
            cloud(cairo);
            pen.duo(cairo)
        }
        BindingIcon::PartlyCloudy => {
            // The sun behind the cloud: the cloud's area is cleared first.
            cairo.push_group();
            circle(cairo, -4.5, -4.5, 3.5);
            pen.duo(cairo)?;
            for index in 0..6 {
                let angle = PI * 0.55 + f64::from(index) * PI * 0.29;
                polyline(
                    cairo,
                    &[
                        (-4.5 + angle.cos() * 6.0, -4.5 + angle.sin() * 6.0),
                        (-4.5 + angle.cos() * 8.0, -4.5 + angle.sin() * 8.0),
                    ],
                );
            }
            pen.line(cairo)?;
            cairo.save()?;
            cairo.translate(2.0, 3.0);
            cairo.scale(0.8, 0.8);
            cloud(cairo);
            cairo.restore()?;
            cairo.save()?;
            cairo.set_operator(cairo::Operator::Clear);
            cairo.fill_preserve()?;
            cairo.restore()?;
            pen.duo(cairo)?;
            cairo.pop_group_to_source()?;
            cairo.paint()
        }
        BindingIcon::Rain => {
            raised_cloud(cairo, pen)?;
            for x in [-4.0, 0.0, 4.0] {
                polyline(cairo, &[(x + 0.5, 6.5), (x - 1.5, 10.5)]);
            }
            pen.line(cairo)
        }
        BindingIcon::Snow => {
            raised_cloud(cairo, pen)?;
            // Flakes as solid dots: at the base stroke, spokes would blur.
            for (x, y) in [(-5.5, 8.0), (0.0, 10.5), (5.5, 8.0)] {
                circle(cairo, x, y, 1.5);
            }
            pen.solid(cairo)
        }
        BindingIcon::Storm => {
            raised_cloud(cairo, pen)?;
            closed(
                cairo,
                &[
                    (1.5, 3.0),
                    (-3.0, 8.0),
                    (0.0, 8.0),
                    (-1.5, 11.5),
                    (4.0, 6.0),
                    (1.0, 6.0),
                    (3.0, 3.0),
                ],
            );
            pen.solid(cairo)
        }
        BindingIcon::Fog => {
            raised_cloud(cairo, pen)?;
            polyline(cairo, &[(-8.0, 7.0), (8.0, 7.0)]);
            polyline(cairo, &[(-5.5, 10.5), (5.5, 10.5)]);
            pen.line(cairo)
        }
        BindingIcon::Cpu => {
            rounded(cairo, -7.0, -7.0, 14.0, 14.0, 2.5);
            pen.duo(cairo)?;
            for p in [-3.5, 0.0, 3.5] {
                polyline(cairo, &[(p, -7.0), (p, -10.5)]);
                polyline(cairo, &[(p, 7.0), (p, 10.5)]);
                polyline(cairo, &[(-7.0, p), (-10.5, p)]);
                polyline(cairo, &[(7.0, p), (10.5, p)]);
            }
            pen.line(cairo)?;
            rounded(cairo, -2.75, -2.75, 5.5, 5.5, 1.0);
            pen.solid(cairo)
        }
        BindingIcon::Memory => {
            rounded(cairo, -11.0, -6.5, 22.0, 11.0, 2.0);
            pen.duo(cairo)?;
            for x in [-7.0, -3.5, 0.0, 3.5, 7.0] {
                polyline(cairo, &[(x, 4.5), (x, 8.0)]);
            }
            pen.line(cairo)?;
            for x in [-7.5, -1.5, 4.5] {
                rounded(cairo, x, -3.0, 3.0, 4.0, 0.6);
            }
            pen.solid(cairo)
        }
        BindingIcon::Temperature => {
            // A tube opening into a bulb, with the mercury inside.
            cairo.move_to(-2.5, 2.4);
            cairo.line_to(-2.5, -8.0);
            cairo.arc(0.0, -8.0, 2.5, PI, TAU);
            cairo.line_to(2.5, 2.4);
            cairo.arc(0.0, 6.0, 4.38, -0.964, PI + 0.964);
            cairo.close_path();
            pen.duo(cairo)?;
            polyline(cairo, &[(0.0, 6.0), (0.0, -4.0)]);
            pen.line(cairo)?;
            circle(cairo, 0.0, 6.0, 2.2);
            pen.solid(cairo)
        }
        BindingIcon::Play => {
            // Round corners, like the pause bars and the stop square.
            cairo.save()?;
            cairo.set_line_join(cairo::LineJoin::Round);
            closed(cairo, &[(-6.0, -9.5), (9.5, 0.0), (-6.0, 9.5)]);
            let result = pen.duo(cairo);
            cairo.restore()?;
            result
        }
        BindingIcon::MediaIdle => {
            // An eighth note, struck through like "None".
            circle(cairo, -4.5, 6.0, 3.6);
            pen.duo(cairo)?;
            polyline(cairo, &[(-0.9, 6.0), (-0.9, -9.5)]);
            cairo.curve_to(1.0, -6.0, 6.5, -5.5, 6.0, -0.5);
            pen.line(cairo)?;
            polyline(cairo, &[(-9.5, -9.5), (9.5, 9.5)]);
            pen.line(cairo)
        }
        BindingIcon::More => {
            rounded(cairo, -11.0, -5.5, 22.0, 11.0, 5.5);
            pen.soft(cairo)?;
            for x in [-6.0, 0.0, 6.0] {
                circle(cairo, x, 0.0, 2.2);
            }
            pen.solid(cairo)
        }
        BindingIcon::Multi => {
            // Steps in order: three bars beside a timeline of three dots.
            for y in [-7.0, 0.0, 7.0] {
                rounded(cairo, -2.0, y - 2.5, 13.0, 5.0, 2.5);
            }
            pen.duo(cairo)?;
            polyline(cairo, &[(-7.5, -7.0), (-7.5, 7.0)]);
            pen.line(cairo)?;
            for y in [-7.0, 0.0, 7.0] {
                circle(cairo, -7.5, y, 2.6);
            }
            pen.solid(cairo)
        }
        BindingIcon::Plugin => {
            // A plug: two prongs, a rounded body and its cord.
            rounded(cairo, -7.0, -5.0, 14.0, 10.0, 3.5);
            pen.duo(cairo)?;
            polyline(cairo, &[(-3.5, -10.5), (-3.5, -5.0)]);
            polyline(cairo, &[(3.5, -10.5), (3.5, -5.0)]);
            polyline(cairo, &[(0.0, 5.0), (0.0, 10.5)]);
            pen.line(cairo)
        }
        BindingIcon::Generic => {
            // A four-pointed sparkle with curved sides.
            let mut from = (0.0, -11.0);
            cairo.move_to(from.0, from.1);
            for to in [(11.0, 0.0), (0.0, 11.0), (-11.0, 0.0), (0.0, -11.0)] {
                // Both handles near the quadrant's inner corner.
                let (x, y) = ((from.0 + to.0) * 0.28, (from.1 + to.1) * 0.28);
                cairo.curve_to(x, y, x, y, to.0, to.1);
                from = to;
            }
            cairo.close_path();
            pen.duo(cairo)
        }
    }
}
