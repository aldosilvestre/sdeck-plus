//! The realistic pictures: every icon as a dimensional object, drawn in code
//! with the materials of [`super::material`], for the sizes keys and touch
//! sections show (see [`super::REALISTIC_MIN_PX`]).
//!
//! Each picture lives on the same 24-unit grid as its line glyph, about 22
//! units across, lit from the top left, and standing on a soft contact
//! shadow. The family colour is the `ink` the caller passes (keys pass the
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
    // The group keeps overlapping layers from doubling a translucent ink.
    cairo.push_group();
    cairo.translate(center.0, center.1);
    let unit = size / 24.0;
    cairo.scale(unit, unit);
    let (shift_x, shift_y) = shift(icon);
    cairo.translate(shift_x, shift_y);
    cairo.new_path();
    let kit = Kit::new(cairo, Rgb(ink.0, ink.1, ink.2), shadows_wanted());
    let drawn = draw(&kit, icon);
    let picture = cairo.pop_group();
    let result = drawn.and(picture).and_then(|picture| {
        cairo.set_source(&picture)?;
        cairo.paint_with_alpha(ink.3)
    });
    cairo.restore()?;
    result
}

#[cfg(test)]
thread_local! {
    /// Whether pictures drawn on this thread carry their contact shadows;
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
/// contact shadow, so a test can measure the object itself.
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
    kit.ground(0.0, 11.4, 8.5)?;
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
