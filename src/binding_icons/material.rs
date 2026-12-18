//! Materials for the realistic icons: the small kit every picture of
//! `binding_icons::realistic` is built from, so all 60 objects share one light.
//!
//! The light comes from the top left. A body is a gradient from light to
//! dark in the family colour, a slightly darker rim, a bevel that catches the
//! light on its upper edge and shades its lower one, an inner shade at its
//! bottom and, for glossy things, a specular highlight. Pictures are drawn on
//! the 24-unit grid of the line glyphs, centred on the origin, y down.

use gtk::cairo::{self, Context, LinearGradient, RadialGradient};
use std::f64::consts::{PI, TAU};

pub(super) type Drawn = Result<(), cairo::Error>;
/// A path builder: it adds one outline to the context's current path.
pub(super) type Shape<'a> = &'a dyn Fn(&Context);

/// A colour in 0..=1 channels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Rgb(pub f64, pub f64, pub f64);

impl Rgb {
    pub(super) const WHITE: Self = Self(1.0, 1.0, 1.0);
    pub(super) const BLACK: Self = Self(0.0, 0.0, 0.0);
    pub(super) const RED: Self = Self(0.93, 0.20, 0.22);

    pub(super) fn mix(self, to: Self, amount: f64) -> Self {
        let blend = |from: f64, to: f64| from + (to - from) * amount;
        Self(
            blend(self.0, to.0),
            blend(self.1, to.1),
            blend(self.2, to.2),
        )
    }

    pub(super) fn lighten(self, amount: f64) -> Self {
        self.mix(Self::WHITE, amount)
    }

    pub(super) fn darken(self, amount: f64) -> Self {
        self.mix(Self::BLACK, amount)
    }

    pub(super) fn luma(self) -> f64 {
        0.2126 * self.0 + 0.7152 * self.1 + 0.0722 * self.2
    }

    /// Away from the grey of the same brightness by `amount`, kept in range.
    pub(super) fn saturate(self, amount: f64) -> Self {
        let grey = self.luma();
        let push = |channel: f64| (grey + (channel - grey) * (1.0 + amount)).clamp(0.0, 1.0);
        Self(push(self.0), push(self.1), push(self.2))
    }

    /// Toward the grey of the same brightness: `amount` 1 is fully grey.
    pub(super) fn desaturate(self, amount: f64) -> Self {
        let grey = self.luma();
        self.mix(Self(grey, grey, grey), amount)
    }
}

fn stops(gradient: &cairo::Gradient, stops: &[(f64, Rgb, f64)]) {
    for (at, colour, alpha) in stops {
        gradient.add_color_stop_rgba(*at, colour.0, colour.1, colour.2, *alpha);
    }
}

fn source(cairo: &Context, colour: Rgb, alpha: f64) {
    cairo.set_source_rgba(colour.0, colour.1, colour.2, alpha);
}

/// The four tones of one material, from its lit top to its deepest shade.
#[derive(Clone, Copy, Debug)]
pub(super) struct Palette {
    pub(super) light: Rgb,
    pub(super) base: Rgb,
    pub(super) dark: Rgb,
    pub(super) deep: Rgb,
}

impl Palette {
    /// A material in `colour`: the colour itself in the middle of the body.
    pub(super) fn of(colour: Rgb) -> Self {
        // The accents are pastel; a body needs a little more colour to read
        // as a coloured object once it is lit and shaded.
        let colour = colour.saturate(0.22);
        Self {
            light: colour.lighten(0.42),
            base: colour,
            dark: colour.darken(0.42),
            deep: colour.darken(0.72),
        }
    }

    /// Neutral steel with a hint of `tint`, for metal parts.
    pub(super) fn steel(tint: Rgb) -> Self {
        let steel = Rgb(0.70, 0.73, 0.78).mix(tint, 0.10);
        Self {
            light: Rgb(0.96, 0.97, 0.99).mix(tint, 0.06),
            base: steel,
            dark: steel.darken(0.50),
            deep: steel.darken(0.80),
        }
    }

    /// Dark rubber or casing plastic, a touch bluish.
    pub(super) fn rubber(tint: Rgb) -> Self {
        let rubber = Rgb(0.20, 0.22, 0.26).mix(tint, 0.08);
        Self {
            light: rubber.lighten(0.22),
            base: rubber,
            dark: rubber.darken(0.40),
            deep: rubber.darken(0.75),
        }
    }

    /// Pale paper or ceramic white, faintly in `tint`.
    pub(super) fn paper(tint: Rgb) -> Self {
        let paper = Rgb(0.96, 0.96, 0.97).mix(tint, 0.14);
        Self {
            light: Rgb::WHITE,
            base: paper,
            dark: paper.darken(0.28),
            deep: paper.darken(0.62),
        }
    }
}

/// The tools one picture draws with: the cairo context, the family colour's
/// material, and neutral materials next to it.
pub(super) struct Kit<'a> {
    pub(super) cairo: &'a Context,
    /// The family colour.
    pub(super) body: Palette,
    pub(super) steel: Palette,
    pub(super) rubber: Palette,
    pub(super) paper: Palette,
    /// Contact shadows are drawn only when asked: measuring an object's ink
    /// box for centring leaves them out.
    pub(super) shadows: bool,
}

impl<'a> Kit<'a> {
    pub(super) fn new(cairo: &'a Context, colour: Rgb, shadows: bool) -> Self {
        Self {
            cairo,
            body: Palette::of(colour),
            steel: Palette::steel(colour),
            rubber: Palette::rubber(colour),
            paper: Palette::paper(colour),
            shadows,
        }
    }

    /// `colour` as a real object has it (a sun's yellow, a drop's blue),
    /// toned a little toward the family colour so it sits with the rest.
    pub(super) fn hue(&self, colour: Rgb) -> Rgb {
        colour.mix(self.body.base, 0.12)
    }

    /// The same tools with the body in the grey of the family colour, for
    /// states that are off (a muted speaker).
    pub(super) fn desaturated(&self) -> Kit<'a> {
        let grey = self.body.base.desaturate(0.92);
        Kit {
            cairo: self.cairo,
            body: Palette::of(grey),
            steel: self.steel,
            rubber: self.rubber,
            paper: self.paper,
            shadows: self.shadows,
        }
    }

    /// A body in `palette`: its gradient from light to dark, an inner shade at
    /// the bottom, a bevel that is lit on top and shaded below, a darker rim.
    pub(super) fn solid_in(&self, palette: &Palette, shape: Shape) -> Drawn {
        let cairo = self.cairo;
        shape(cairo);
        let (left, top, right, bottom) = cairo.path_extents()?;
        let (width, height) = (right - left, bottom - top);
        let body = LinearGradient::new(0.0, top, 0.0, bottom);
        stops(
            &body,
            &[
                (0.0, palette.light, 1.0),
                (0.42, palette.base, 1.0),
                (1.0, palette.dark, 1.0),
            ],
        );
        cairo.set_source(&body)?;
        cairo.fill_preserve()?;
        cairo.save()?;
        cairo.clip_preserve();
        let shade = LinearGradient::new(0.0, top + height * 0.5, 0.0, bottom);
        stops(
            &shade,
            &[(0.0, palette.deep, 0.0), (1.0, palette.deep, 0.5)],
        );
        cairo.set_source(&shade)?;
        cairo.paint()?;
        let bevel = LinearGradient::new(0.0, top, 0.0, bottom);
        stops(
            &bevel,
            &[
                (0.0, Rgb::WHITE, 0.75),
                (0.3, Rgb::WHITE, 0.0),
                (0.7, Rgb::BLACK, 0.0),
                (1.0, Rgb::BLACK, 0.5),
            ],
        );
        cairo.set_source(&bevel)?;
        cairo.set_line_width((width.min(height) * 0.3).clamp(0.7, 1.5));
        cairo.stroke_preserve()?;
        cairo.restore()?;
        source(cairo, palette.deep, 0.95);
        cairo.set_line_width(0.6);
        cairo.stroke()
    }

    /// A body in the family colour.
    pub(super) fn solid(&self, shape: Shape) -> Drawn {
        self.solid_in(&self.body, shape)
    }

    /// A glossy body: [`Self::solid`] under a specular highlight.
    pub(super) fn glossy(&self, shape: Shape) -> Drawn {
        self.glossy_in(&self.body, shape)
    }

    pub(super) fn glossy_in(&self, palette: &Palette, shape: Shape) -> Drawn {
        self.solid_in(palette, shape)?;
        self.gloss(shape, 0.55)
    }

    /// A specular highlight over `shape`: a lens of light across its upper
    /// half that fades downwards, `strength` bright at its top.
    pub(super) fn gloss(&self, shape: Shape, strength: f64) -> Drawn {
        let cairo = self.cairo;
        shape(cairo);
        let (left, top, right, bottom) = cairo.path_extents()?;
        let (width, height) = (right - left, bottom - top);
        cairo.save()?;
        cairo.clip();
        cairo.translate((left + right) / 2.0, top);
        cairo.scale(width * 0.62, height * 0.6);
        let lens = LinearGradient::new(0.0, -0.3, 0.0, 0.85);
        stops(
            &lens,
            &[(0.0, Rgb::WHITE, strength), (1.0, Rgb::WHITE, 0.04)],
        );
        cairo.set_source(&lens)?;
        cairo.new_path();
        cairo.arc(0.0, -0.1, 1.0, 0.0, TAU);
        cairo.fill()?;
        cairo.restore()
    }

    /// A cylinder lit from the left: light on its left third, dark on its
    /// right, for tubes and round bodies seen from the side.
    pub(super) fn tube(&self, palette: &Palette, shape: Shape) -> Drawn {
        let cairo = self.cairo;
        shape(cairo);
        let (left, _, right, _) = cairo.path_extents()?;
        let body = LinearGradient::new(left, 0.0, right, 0.0);
        stops(
            &body,
            &[
                (0.0, palette.dark, 1.0),
                (0.22, palette.light, 1.0),
                (0.5, palette.base, 1.0),
                (1.0, palette.deep, 1.0),
            ],
        );
        cairo.set_source(&body)?;
        cairo.fill_preserve()?;
        source(cairo, palette.deep, 0.95);
        cairo.set_line_width(0.6);
        cairo.stroke()
    }

    /// Polished metal: bands of light and shade across the shape, a bright
    /// edge on top.
    pub(super) fn metal(&self, shape: Shape) -> Drawn {
        let cairo = self.cairo;
        let steel = &self.steel;
        shape(cairo);
        let (left, top, right, bottom) = cairo.path_extents()?;
        let bands = LinearGradient::new(left, top, right, bottom);
        stops(
            &bands,
            &[
                (0.0, steel.light, 1.0),
                (0.3, steel.base, 1.0),
                (0.5, steel.light, 1.0),
                (0.72, steel.dark, 1.0),
                (1.0, steel.base, 1.0),
            ],
        );
        cairo.set_source(&bands)?;
        cairo.fill_preserve()?;
        cairo.save()?;
        cairo.clip_preserve();
        let edge = LinearGradient::new(0.0, top, 0.0, bottom);
        stops(
            &edge,
            &[
                (0.0, Rgb::WHITE, 0.7),
                (0.25, Rgb::WHITE, 0.0),
                (0.75, Rgb::BLACK, 0.0),
                (1.0, Rgb::BLACK, 0.35),
            ],
        );
        cairo.set_source(&edge)?;
        cairo.set_line_width(1.2);
        cairo.stroke_preserve()?;
        cairo.restore()?;
        source(cairo, steel.deep, 0.95);
        cairo.set_line_width(0.55);
        cairo.stroke()
    }

    /// Dark rubber or casing plastic.
    pub(super) fn rubber(&self, shape: Shape) -> Drawn {
        self.solid_in(&self.rubber, shape)
    }

    /// Glass: the family colour seen through, brighter on its lit upper edge,
    /// with a streak of reflected light.
    pub(super) fn glass(&self, shape: Shape) -> Drawn {
        let cairo = self.cairo;
        shape(cairo);
        let (left, top, right, bottom) = cairo.path_extents()?;
        let fill = LinearGradient::new(0.0, top, 0.0, bottom);
        stops(
            &fill,
            &[
                (0.0, Rgb::WHITE, 0.62),
                (0.5, self.body.light, 0.34),
                (1.0, self.body.base, 0.5),
            ],
        );
        cairo.set_source(&fill)?;
        cairo.fill_preserve()?;
        source(cairo, Rgb::WHITE, 0.6);
        cairo.set_line_width(0.6);
        cairo.stroke_preserve()?;
        source(cairo, self.body.deep, 0.7);
        cairo.set_line_width(0.4);
        cairo.stroke()?;
        // A streak of reflected light along the left edge.
        shape(cairo);
        cairo.save()?;
        cairo.clip();
        let streak = LinearGradient::new(left, top, left + (right - left) * 0.5, bottom);
        stops(
            &streak,
            &[
                (0.0, Rgb::WHITE, 0.0),
                (0.15, Rgb::WHITE, 0.45),
                (0.3, Rgb::WHITE, 0.0),
            ],
        );
        cairo.set_source(&streak)?;
        cairo.paint()?;
        cairo.restore()
    }

    /// A display: near-black glass with a glow of `glow` rising from its
    /// bottom and a diagonal glare across its top left.
    pub(super) fn screen(&self, glow: Rgb, shape: Shape) -> Drawn {
        let cairo = self.cairo;
        shape(cairo);
        let (left, top, right, bottom) = cairo.path_extents()?;
        let (width, height) = (right - left, bottom - top);
        let night = Rgb(0.05, 0.07, 0.10).mix(glow, 0.10);
        let fill = LinearGradient::new(0.0, top, 0.0, bottom);
        stops(
            &fill,
            &[
                (0.0, night.lighten(0.10), 1.0),
                (1.0, night.mix(glow, 0.22), 1.0),
            ],
        );
        cairo.set_source(&fill)?;
        cairo.fill_preserve()?;
        cairo.save()?;
        cairo.clip_preserve();
        let rise = RadialGradient::new(
            left + width * 0.5,
            bottom + height * 0.1,
            0.0,
            left + width * 0.5,
            bottom + height * 0.1,
            height * 0.95,
        );
        stops(&rise, &[(0.0, glow, 0.55), (1.0, glow, 0.0)]);
        cairo.set_source(&rise)?;
        cairo.paint()?;
        cairo.move_to(left, top);
        cairo.line_to(left + width * 0.62, top);
        cairo.line_to(left, top + height * 0.7);
        cairo.close_path();
        let glare = LinearGradient::new(left, top, left + width * 0.5, top + height * 0.5);
        stops(&glare, &[(0.0, Rgb::WHITE, 0.26), (1.0, Rgb::WHITE, 0.02)]);
        cairo.set_source(&glare)?;
        cairo.fill()?;
        cairo.restore()?;
        shape(cairo);
        source(cairo, Rgb::BLACK, 0.85);
        cairo.set_line_width(0.7);
        cairo.stroke()
    }

    /// A ball: lit from the top left, with a lit lower rim and a highlight.
    pub(super) fn sphere(&self, palette: &Palette, (x, y): (f64, f64), radius: f64) -> Drawn {
        let cairo = self.cairo;
        let body = RadialGradient::new(
            x - radius * 0.35,
            y - radius * 0.4,
            radius * 0.05,
            x,
            y,
            radius * 1.05,
        );
        stops(
            &body,
            &[
                (0.0, palette.light, 1.0),
                (0.4, palette.base, 1.0),
                (0.85, palette.dark, 1.0),
                (1.0, palette.deep, 1.0),
            ],
        );
        cairo.new_path();
        cairo.arc(x, y, radius, 0.0, TAU);
        cairo.set_source(&body)?;
        cairo.fill_preserve()?;
        cairo.save()?;
        cairo.clip_preserve();
        // Light bounced back from below, along the lower rim.
        let bounce =
            RadialGradient::new(x, y + radius * 1.1, 0.0, x, y + radius * 1.1, radius * 0.9);
        stops(
            &bounce,
            &[(0.0, palette.light, 0.45), (1.0, palette.light, 0.0)],
        );
        cairo.set_source(&bounce)?;
        cairo.paint()?;
        cairo.restore()?;
        source(cairo, palette.deep, 0.95);
        cairo.set_line_width(0.6);
        cairo.stroke()?;
        // The highlight.
        cairo.save()?;
        cairo.translate(x - radius * 0.32, y - radius * 0.42);
        cairo.scale(radius * 0.36, radius * 0.24);
        cairo.rotate(-0.5);
        let spot = RadialGradient::new(0.0, 0.0, 0.0, 0.0, 0.0, 1.0);
        stops(&spot, &[(0.0, Rgb::WHITE, 0.9), (1.0, Rgb::WHITE, 0.0)]);
        cairo.set_source(&spot)?;
        cairo.new_path();
        cairo.arc(0.0, 0.0, 1.0, 0.0, TAU);
        cairo.fill()?;
        cairo.restore()
    }

    /// A soft shadow of `shape` falling down and a little away from the
    /// light, for flat things that lie on their plate.
    pub(super) fn cast(&self, shape: Shape) -> Drawn {
        if !self.shadows {
            return Ok(());
        }
        let cairo = self.cairo;
        for (down, alpha) in [(2.0, 0.07), (1.4, 0.09), (0.9, 0.12), (0.5, 0.16)] {
            cairo.save()?;
            cairo.translate(0.35, down);
            shape(cairo);
            source(cairo, Rgb::BLACK, alpha);
            cairo.fill()?;
            cairo.restore()?;
        }
        Ok(())
    }

    /// A soft elliptical shadow under an object that stands, `half_width`
    /// wide either side of `x`, its centre at `y`.
    pub(super) fn ground(&self, x: f64, y: f64, half_width: f64) -> Drawn {
        if !self.shadows {
            return Ok(());
        }
        let cairo = self.cairo;
        cairo.save()?;
        cairo.translate(x, y);
        cairo.scale(half_width, 1.6);
        let fade = RadialGradient::new(0.0, 0.0, 0.0, 0.0, 0.0, 1.0);
        stops(
            &fade,
            &[
                (0.0, Rgb::BLACK, 0.55),
                (0.55, Rgb::BLACK, 0.3),
                (1.0, Rgb::BLACK, 0.0),
            ],
        );
        cairo.set_source(&fade)?;
        cairo.new_path();
        cairo.arc(0.0, 0.0, 1.0, 0.0, TAU);
        cairo.fill()?;
        cairo.restore()
    }

    /// A thin line of `colour` along `points`, round at its ends.
    pub(super) fn line(&self, points: &[(f64, f64)], width: f64, colour: Rgb, alpha: f64) -> Drawn {
        let cairo = self.cairo;
        cairo.save()?;
        cairo.set_line_cap(cairo::LineCap::Round);
        cairo.set_line_join(cairo::LineJoin::Round);
        cairo.set_line_width(width);
        source(cairo, colour, alpha);
        cairo.new_path();
        poly(cairo, points);
        cairo.stroke()?;
        cairo.restore()
    }

    /// Everything `draw` paints, as one picture `alpha` opaque, so that parts
    /// that overlap do not show through each other.
    pub(super) fn faded(&self, alpha: f64, draw: impl FnOnce() -> Drawn) -> Drawn {
        let cairo = self.cairo;
        cairo.push_group();
        let drawn = draw();
        let picture = cairo.pop_group()?;
        drawn?;
        cairo.set_source(&picture)?;
        cairo.paint_with_alpha(alpha)
    }

    /// `shape` filled flat with `colour`.
    pub(super) fn flat(&self, colour: Rgb, alpha: f64, shape: Shape) -> Drawn {
        shape(self.cairo);
        source(self.cairo, colour, alpha);
        self.cairo.fill()
    }

    /// Run `draw` with everything it paints kept inside `shape`.
    pub(super) fn inside(&self, shape: Shape, draw: impl FnOnce(&Context) -> Drawn) -> Drawn {
        let cairo = self.cairo;
        cairo.save()?;
        shape(cairo);
        cairo.clip();
        let result = draw(cairo);
        cairo.restore()?;
        result
    }
}

/// A rounded rectangle.
pub(super) fn rrect(cairo: &Context, x: f64, y: f64, width: f64, height: f64, radius: f64) {
    let radius = radius.min(width / 2.0).min(height / 2.0);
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

/// A ring around `(x, y)` between two radii, as one outline with a hole.
pub(super) fn ring(cairo: &Context, (x, y): (f64, f64), (inner, outer): (f64, f64)) {
    cairo.new_sub_path();
    cairo.arc(x, y, outer, 0.0, TAU);
    cairo.close_path();
    cairo.new_sub_path();
    cairo.arc_negative(x, y, inner, TAU, 0.0);
    cairo.close_path();
}

/// A chevron pointing right (`side` 1) or left, its tip at `tip`: two arms
/// `reach` tall and `across` thick, as one outline with rounded corners.
pub(super) fn chevron(cairo: &Context, tip: (f64, f64), side: f64, reach: f64, across: f64) {
    let (x, y) = tip;
    let back = reach * 0.78;
    soft_polygon(
        cairo,
        &[
            (x, y),
            (x - side * back, y - reach),
            (x - side * (back - across), y - reach),
            (x + side * (across - 0.2 * across), y),
            (x - side * (back - across), y + reach),
            (x - side * back, y + reach),
        ],
        across * 0.3,
    );
}

/// A circle.
pub(super) fn disc(cairo: &Context, x: f64, y: f64, radius: f64) {
    cairo.new_sub_path();
    cairo.arc(x, y, radius, 0.0, TAU);
    cairo.close_path();
}

/// An ellipse.
pub(super) fn oval(cairo: &Context, x: f64, y: f64, rx: f64, ry: f64) {
    cairo.save().ok();
    cairo.translate(x, y);
    cairo.scale(rx, ry);
    cairo.new_sub_path();
    cairo.arc(0.0, 0.0, 1.0, 0.0, TAU);
    cairo.close_path();
    cairo.restore().ok();
}

/// An ellipse turned by `angle`.
pub(super) fn tilted_oval(cairo: &Context, x: f64, y: f64, (rx, ry): (f64, f64), angle: f64) {
    cairo.save().ok();
    cairo.translate(x, y);
    cairo.rotate(angle);
    cairo.scale(rx, ry);
    cairo.new_sub_path();
    cairo.arc(0.0, 0.0, 1.0, 0.0, TAU);
    cairo.close_path();
    cairo.restore().ok();
}

/// Straight edges through `points`, left open.
pub(super) fn poly(cairo: &Context, points: &[(f64, f64)]) {
    if let Some((&(x, y), rest)) = points.split_first() {
        cairo.move_to(x, y);
        for &(x, y) in rest {
            cairo.line_to(x, y);
        }
    }
}

/// A closed polygon.
pub(super) fn polygon(cairo: &Context, points: &[(f64, f64)]) {
    poly(cairo, points);
    cairo.close_path();
}

/// A polygon whose corners are rounded by `radius`.
pub(super) fn soft_polygon(cairo: &Context, points: &[(f64, f64)], radius: f64) {
    let count = points.len();
    if count < 3 {
        return;
    }
    let at = |index: usize| points[index % count];
    let toward = |from: (f64, f64), to: (f64, f64), reach: f64| {
        let (dx, dy) = (to.0 - from.0, to.1 - from.1);
        let length = dx.hypot(dy).max(1e-9);
        let reach = reach.min(length / 2.0);
        (from.0 + dx / length * reach, from.1 + dy / length * reach)
    };
    cairo.new_sub_path();
    for index in 0..count {
        let (previous, corner, next) = (at(index + count - 1), at(index), at(index + 1));
        let start = toward(corner, previous, radius);
        let end = toward(corner, next, radius);
        if index == 0 {
            cairo.move_to(start.0, start.1);
        } else {
            cairo.line_to(start.0, start.1);
        }
        cairo.curve_to(corner.0, corner.1, corner.0, corner.1, end.0, end.1);
    }
    cairo.close_path();
}

/// A bar from `from` to `to`, round at both ends, `width` across.
pub(super) fn capsule(cairo: &Context, from: (f64, f64), to: (f64, f64), width: f64) {
    let angle = (to.1 - from.1).atan2(to.0 - from.0);
    let radius = width / 2.0;
    cairo.new_sub_path();
    cairo.arc(to.0, to.1, radius, angle - PI / 2.0, angle + PI / 2.0);
    cairo.arc(
        from.0,
        from.1,
        radius,
        angle + PI / 2.0,
        angle + 3.0 * PI / 2.0,
    );
    cairo.close_path();
}

/// A band of an arc around `(x, y)` between radii `inner` and `outer`, from
/// angle `from` to `to`, square at its ends.
pub(super) fn arc_band(
    cairo: &Context,
    (x, y): (f64, f64),
    (inner, outer): (f64, f64),
    (from, to): (f64, f64),
) {
    cairo.new_sub_path();
    cairo.arc(x, y, outer, from, to);
    cairo.arc_negative(x, y, inner, to, from);
    cairo.close_path();
}

/// A curved band around `(x, y)` between two radii, from angle `from` to
/// `to`, thickest in its middle and tapering to points at both ends, like a
/// ripple of sound. `thickness` is its width in the middle.
pub(super) fn ripple(
    cairo: &Context,
    (x, y): (f64, f64),
    radius: f64,
    thickness: f64,
    (from, to): (f64, f64),
) {
    let steps = 24;
    let middle = (from + to) / 2.0;
    let half = (to - from) / 2.0;
    let point = |angle: f64, offset: f64| {
        let reach = radius + offset;
        (x + reach * angle.cos(), y + reach * angle.sin())
    };
    let taper = |angle: f64| {
        let along = ((angle - middle) / half).abs().min(1.0);
        (1.0 - along * along).max(0.0).sqrt() * thickness / 2.0
    };
    cairo.new_sub_path();
    for step in 0..=steps {
        let angle = from + (to - from) * f64::from(step) / f64::from(steps);
        let (px, py) = point(angle, taper(angle));
        if step == 0 {
            cairo.move_to(px, py);
        } else {
            cairo.line_to(px, py);
        }
    }
    for step in (0..=steps).rev() {
        let angle = from + (to - from) * f64::from(step) / f64::from(steps);
        let (px, py) = point(angle, -taper(angle));
        cairo.line_to(px, py);
    }
    cairo.close_path();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render(width: i32, height: i32, draw: impl FnOnce(&Context)) -> Vec<[u8; 4]> {
        let mut surface =
            cairo::ImageSurface::create(cairo::Format::ARgb32, width, height).unwrap();
        {
            let cairo = Context::new(&surface).unwrap();
            draw(&cairo);
        }
        let data = surface.data().unwrap();
        data.as_chunks::<4>().0.to_vec()
    }

    fn luma([blue, green, red, _]: [u8; 4]) -> f64 {
        0.2126 * f64::from(red) + 0.7152 * f64::from(green) + 0.0722 * f64::from(blue)
    }

    #[test]
    fn colours_mix_lighten_darken_and_desaturate() {
        let colour = Rgb(0.8, 0.4, 0.2);
        assert_eq!(colour.mix(Rgb::WHITE, 0.0), colour);
        assert_eq!(colour.mix(Rgb::BLACK, 1.0), Rgb::BLACK);
        assert!(colour.lighten(0.5).luma() > colour.luma());
        assert!(colour.darken(0.5).luma() < colour.luma());
        let grey = colour.desaturate(1.0);
        assert!((grey.0 - grey.1).abs() < 1e-9 && (grey.1 - grey.2).abs() < 1e-9);
        assert!((grey.luma() - colour.luma()).abs() < 1e-9);
    }

    #[test]
    fn a_solid_body_is_lit_on_top_and_shaded_below() {
        let pixels = render(40, 40, |cairo| {
            let kit = Kit::new(cairo, Rgb(0.5, 0.8, 0.9), false);
            kit.solid(&|c| rrect(c, 4.0, 4.0, 32.0, 32.0, 6.0)).unwrap();
        });
        let row = |y: usize| luma(pixels[y * 40 + 20]);
        assert!(row(8) > row(20) + 8.0, "lit top: {} vs {}", row(8), row(20));
        assert!(
            row(20) > row(32) + 8.0,
            "shaded bottom: {} vs {}",
            row(20),
            row(32)
        );
        // A rim darker than the body's edge.
        assert!(luma(pixels[4 * 40 + 20]) < row(8));
    }

    #[test]
    fn a_glossy_body_has_a_highlight_a_plain_one_lacks() {
        let draw = |glossy: bool| {
            render(40, 40, |cairo| {
                let kit = Kit::new(cairo, Rgb(0.5, 0.8, 0.9), false);
                let shape = |c: &Context| rrect(c, 4.0, 4.0, 32.0, 32.0, 6.0);
                if glossy {
                    kit.glossy(&shape)
                } else {
                    kit.solid(&shape)
                }
                .unwrap();
            })
        };
        let (glossy, plain) = (draw(true), draw(false));
        let upper = |pixels: &[[u8; 4]]| luma(pixels[12 * 40 + 20]);
        assert!(upper(&glossy) > upper(&plain) + 12.0);
    }

    #[test]
    fn a_sphere_is_lit_from_the_top_left() {
        let pixels = render(40, 40, |cairo| {
            let kit = Kit::new(cairo, Rgb(0.9, 0.3, 0.3), false);
            kit.sphere(&kit.body, (20.0, 20.0), 16.0).unwrap();
        });
        let at = |x: usize, y: usize| luma(pixels[y * 40 + x]);
        assert!(at(14, 13) > at(26, 28) + 20.0);
    }

    #[test]
    fn shadows_are_drawn_only_when_asked() {
        let drawn = |shadows: bool| {
            render(40, 40, |cairo| {
                let kit = Kit::new(cairo, Rgb(0.9, 0.9, 0.9), shadows);
                kit.ground(20.0, 20.0, 12.0).unwrap();
                kit.cast(&|c| rrect(c, 10.0, 10.0, 20.0, 10.0, 2.0))
                    .unwrap();
            })
        };
        assert!(drawn(false).iter().all(|pixel| pixel[3] == 0));
        assert!(drawn(true).iter().any(|pixel| pixel[3] > 40));
    }

    #[test]
    fn a_ripple_tapers_to_points_and_is_thickest_in_the_middle() {
        let pixels = render(60, 60, |cairo| {
            cairo.set_source_rgb(1.0, 1.0, 1.0);
            ripple(cairo, (10.0, 30.0), 30.0, 8.0, (-0.8, 0.8));
            cairo.fill().unwrap();
        });
        let alpha_run = |x: usize| (0..60).filter(|&y| pixels[y * 60 + x][3] > 128).count();
        // At the middle (x = 40) the band is wide; near its ends it is thin.
        assert!(alpha_run(39) >= 6, "{}", alpha_run(39));
        assert!(alpha_run(29) <= 3, "{}", alpha_run(29));
    }

    #[test]
    fn rounded_corners_leave_the_corner_pixel_empty() {
        let pixels = render(20, 20, |cairo| {
            cairo.set_source_rgb(1.0, 1.0, 1.0);
            soft_polygon(
                cairo,
                &[(2.0, 2.0), (18.0, 2.0), (18.0, 18.0), (2.0, 18.0)],
                5.0,
            );
            cairo.fill().unwrap();
        });
        assert!(pixels[2 * 20 + 2][3] < 128, "the corner is cut");
        assert_eq!(pixels[10 * 20 + 3][3], 255);
        assert_eq!(pixels[10 * 20 + 10][3], 255);
    }
}
