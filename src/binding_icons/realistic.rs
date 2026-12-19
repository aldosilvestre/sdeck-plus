//! The realistic pictures: every icon as a dimensional object, drawn in code
//! with the materials of [`super::material`], for the sizes keys and touch
//! sections show (see [`super::REALISTIC_MIN_PX`]).
//!
//! Each picture lives on the same 24-unit grid as its line glyph, about 22
//! units across, lit from the top left. It stands alone, with no plate
//! behind it: a thin dark contour follows its silhouette and a soft shadow
//! falls around it, so it reads over black, vivid or light artwork alike.
//! The family colour is the `ink` the caller passes (keys pass the
//! family's accent, live information the reading's colour, grey while
//! inactive), so one picture serves every state.

mod audio;
mod media;
mod monitor;
mod navigation;
mod obs;
mod system;
mod weather;

use super::material::{capsule, Drawn, Kit, Palette, Rgb, Shape};
use super::{BindingIcon, Ink};
use gtk::cairo::{self, Context};

/// Draw `icon` centred on `center`, `size` pixels square, in the family
/// colour `ink` (its alpha fades the whole picture evenly).
///
/// # Errors
/// Returns cairo drawing failures.
pub(super) fn paint(
    cairo: &Context,
    icon: BindingIcon,
    center: (f64, f64),
    size: f64,
    ink: Ink,
) -> Result<(), cairo::Error> {
    cairo.save()?;
    cairo.translate(center.0, center.1);
    let unit = size / 24.0;
    cairo.scale(unit, unit);
    // The picture and its shadow stay within 17 units of its centre; the
    // groups below take only that much of the canvas.
    cairo.rectangle(-REACH, -REACH, 2.0 * REACH, 2.0 * REACH);
    cairo.clip();
    // The group keeps overlapping layers from doubling a translucent ink.
    cairo.push_group();
    let (shift_x, shift_y) = shift(icon);
    cairo.translate(shift_x, shift_y);
    cairo.new_path();
    let kit = Kit::new(cairo, Rgb(ink.0, ink.1, ink.2), shadows_wanted());
    let drawn = with_silhouette(cairo, || draw(&kit, icon));
    let picture = cairo.pop_group();
    let result = drawn.and(picture).and_then(|picture| {
        cairo.set_source(&picture)?;
        cairo.paint_with_alpha(ink.3)
    });
    cairo.restore()?;
    result
}

/// How far from the centre of the 24-unit grid a picture and its shadow reach.
const REACH: f64 = 17.0;

/// The dark of an object's contour.
const CONTOUR: Rgb = Rgb(0.02, 0.03, 0.06);
/// How far, in grid units, and how dark the soft shadow around an object
/// is at each of its three rings, and how far it drops.
const SHADOW_RINGS: [(f64, f64); 3] = [(0.8, 0.30), (1.8, 0.17), (3.0, 0.09)];
const SHADOW_DROP: f64 = 1.1;
/// The contour's width in grid units, and the least it is in device pixels.
const CONTOUR_UNITS: f64 = 0.5;
const CONTOUR_MIN_PX: f64 = 1.1;

/// Run `draw`, which paints one object, then put the object on a dark
/// contour that follows its silhouette and a soft shadow that falls down
/// around it. Both are stamps of the object's own shape, so they take any
/// outline, holes included.
fn with_silhouette(cairo: &Context, draw: impl FnOnce() -> Drawn) -> Drawn {
    cairo.push_group();
    let drawn = draw();
    let object = cairo.pop_group()?;
    drawn?;
    if !shadows_wanted() {
        cairo.set_source(&object)?;
        return cairo.paint();
    }
    let pixels = cairo.user_to_device_distance(1.0, 0.0)?;
    let per_unit = pixels.0.hypot(pixels.1).max(1e-6);
    let contour = CONTOUR_UNITS.max(CONTOUR_MIN_PX / per_unit);
    let ring = |reach: f64, count: u32, colour: Rgb, alpha: f64, drop: f64| {
        (0..count)
            .map(|index| {
                let angle = f64::from(index) * std::f64::consts::TAU / f64::from(count);
                (
                    (angle.cos() * reach, angle.sin() * reach + drop),
                    colour,
                    alpha,
                )
            })
            .collect::<Vec<_>>()
    };
    let mut stamps = Vec::new();
    for (reach, alpha) in SHADOW_RINGS {
        stamps.extend(ring(reach, 12, Rgb::BLACK, alpha, SHADOW_DROP));
    }
    stamps.extend(ring(contour, 20, CONTOUR, 1.0, 0.0));
    stamps.extend(ring(contour * 0.5, 10, CONTOUR, 1.0, 0.0));
    // Each stamp composites a whole-canvas mask, so clip them to the ink plus
    // the farthest stamp: outside that the mask is transparent anyway.
    cairo.save()?;
    let mut margin = (0.0f64, 0.0f64);
    for ((x, y), _, _) in &stamps {
        let (x, y) = cairo.user_to_device_distance(*x, *y)?;
        margin = (margin.0.max(x.abs()), margin.1.max(y.abs()));
    }
    let shown = match super::ink_extents(&object) {
        Some(Some((x, y, width, height))) => {
            let (grow_x, grow_y) = (margin.0.ceil() + 2.0, margin.1.ceil() + 2.0);
            let matrix = cairo.matrix();
            cairo.identity_matrix();
            cairo.rectangle(
                x - grow_x,
                y - grow_y,
                width + 2.0 * grow_x,
                height + 2.0 * grow_y,
            );
            cairo.clip();
            cairo.set_matrix(matrix);
            true
        }
        Some(None) => false,
        None => true,
    };
    let result = (|| {
        if !shown {
            return Ok(());
        }
        for ((x, y), colour, alpha) in &stamps {
            cairo.save()?;
            cairo.translate(*x, *y);
            cairo.set_source_rgba(colour.0, colour.1, colour.2, *alpha);
            let stamped = cairo.mask(&object);
            cairo.restore()?;
            stamped?;
        }
        cairo.set_source(&object)?;
        cairo.paint()
    })();
    cairo.restore()?;
    result
}

#[cfg(test)]
thread_local! {
    /// Whether pictures drawn on this thread carry their contour and shadow;
    /// tests turn them off to look at an object alone.
    static SHADOWS: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
}

#[cfg(not(test))]
const fn shadows_wanted() -> bool {
    true
}

#[cfg(test)]
fn shadows_wanted() -> bool {
    SHADOWS.with(std::cell::Cell::get)
}

/// Run `run` with every realistic picture drawn on this thread without its
/// contour and shadow, so a test can measure the object itself.
#[cfg(test)]
pub(super) fn without_shadows<T>(run: impl FnOnce() -> T) -> T {
    SHADOWS.with(|shadows| shadows.set(false));
    let result = run();
    SHADOWS.with(|shadows| shadows.set(true));
    result
}

/// How far [`paint`] moves `icon` on the 24-unit grid so that the box around
/// the object's visible ink (its contact shadow left out) is centred on the
/// grid's origin.
pub(super) fn shift(icon: BindingIcon) -> (f64, f64) {
    static SHIFTS: std::sync::Mutex<std::collections::BTreeMap<BindingIcon, (f64, f64)>> =
        std::sync::Mutex::new(std::collections::BTreeMap::new());
    if let Some(shift) = SHIFTS
        .lock()
        .ok()
        .and_then(|shifts| shifts.get(&icon).copied())
    {
        return shift;
    }
    let shift = super::ink_box_shift(|cairo| {
        cairo.new_path();
        draw(&Kit::new(cairo, Rgb(0.9, 0.9, 0.9), false), icon)
    });
    if let Ok(mut shifts) = SHIFTS.lock() {
        shifts.insert(icon, shift);
    }
    shift
}

/// The picture of `icon` in `kit`'s family colour, on the grid's origin.
fn draw(kit: &Kit, icon: BindingIcon) -> Drawn {
    use BindingIcon as I;
    match icon {
        I::NoAction => navigation::no_action(kit),
        I::GoToPage => navigation::go_to_page(kit),
        I::NextPage => navigation::page_button(kit, true),
        I::PreviousPage => navigation::page_button(kit, false),
        I::Folder => navigation::folder(kit),
        I::ParentFolder => navigation::parent_folder(kit),
        I::Plugin => navigation::plugin(kit),
        I::More => navigation::more(kit),
        I::Generic => navigation::generic(kit),
        I::SwipeLeft => navigation::swipe(kit, -1.0),
        I::SwipeRight => navigation::swipe(kit, 1.0),
        I::Tap => navigation::tap(kit),
        I::Hold => navigation::hold(kit),
        I::PlaySound => media::play_sound(kit),
        I::PlayPause => media::play_pause(kit),
        I::Pause => media::pause(kit),
        I::Stop => media::stop(kit),
        I::NextTrack => media::skip(kit, true),
        I::PreviousTrack => media::skip(kit, false),
        I::Play => media::play(kit),
        I::MediaIdle => media::media_idle(kit),
        I::VolumeUp => audio::speaker(kit, 3),
        I::VolumeDown => audio::speaker(kit, 1),
        I::Volume => audio::speaker(kit, 2),
        I::Mute => audio::muted_speaker(kit),
        I::AudioOutput => audio::headphones(kit),
        I::AudioInput => audio::microphone(kit),
        I::InputVolumeUp => audio::microphone_with_sign(kit, true),
        I::InputVolumeDown => audio::microphone_with_sign(kit, false),
        I::InputMute | I::MicrophoneMute => audio::muted_microphone(kit),
        I::ObsScene => obs::scene(kit),
        I::Record => obs::record(kit),
        I::Stream => obs::stream(kit),
        I::Visibility => obs::visibility(kit),
        I::Command => system::command(kit),
        I::Application => system::application(kit),
        I::Shortcut => system::shortcut(kit),
        I::NamedEvent => system::named_event(kit),
        I::Scroll => system::scroll(kit),
        I::Text => system::text(kit),
        I::OpenFile => system::open_file(kit),
        I::CloseApplication => system::close_application(kit),
        I::Toggle => system::toggle(kit),
        I::Timer => system::timer(kit),
        I::CancelTimer => system::cancel_timer(kit),
        I::Brightness => system::brightness(kit),
        I::Sleep => system::sleep(kit),
        I::Multi => system::multi(kit),
        I::Website => system::website(kit),
        I::Cloud => weather::plain_cloud(kit),
        I::PartlyCloudy => weather::partly_cloudy(kit),
        I::Rain => weather::rain(kit),
        I::Snow => weather::snow(kit),
        I::Storm => weather::storm(kit),
        I::Fog => weather::fog(kit),
        I::Cpu => monitor::cpu(kit),
        I::Memory => monitor::memory(kit),
        I::Temperature => monitor::temperature(kit),
        I::MissingFile => missing_file(kit),
    }
}

/// The badge of a sound or file that is gone: a glossy red disc with a white
/// cross raised on it.
fn missing_file(kit: &Kit) -> Drawn {
    kit.cast(&|c: &Context| super::material::disc(c, 0.0, 0.0, 10.8))?;
    kit.sphere(&kit.body, (0.0, 0.0), 10.8)?;
    let cross = |c: &Context| cross_path(c, (0.0, 0.0), 4.2, 3.0);
    kit.flat(Rgb::BLACK, 0.35, &|c: &Context| {
        c.save().ok();
        c.translate(0.0, 0.8);
        cross(c);
        c.restore().ok();
    })?;
    let white = Palette {
        light: Rgb::WHITE,
        base: Rgb(0.98, 0.97, 0.97),
        dark: Rgb(0.86, 0.80, 0.80),
        deep: Rgb(0.45, 0.10, 0.12),
    };
    kit.solid_in(&white, &cross)
}

/// A bold red mark over a desaturated object: it sits on a dark halo so it
/// reads on any body, in glossy red whatever the family colour is.
fn red_mark(kit: &Kit, shape: Shape) -> Drawn {
    let cairo = kit.cairo;
    shape(cairo);
    cairo.set_source_rgba(0.0, 0.0, 0.0, 0.55);
    cairo.set_line_width(1.7);
    cairo.set_line_join(cairo::LineJoin::Round);
    cairo.stroke()?;
    kit.glossy_in(&Palette::of(Rgb::RED), shape)
}

/// The two arms of a cross centred on `(x, y)`, each `reach` long either way
/// from it and `width` across, as one outline.
fn cross_path(cairo: &Context, (x, y): (f64, f64), reach: f64, width: f64) {
    capsule(cairo, (x - reach, y - reach), (x + reach, y + reach), width);
    capsule(cairo, (x + reach, y - reach), (x - reach, y + reach), width);
}
