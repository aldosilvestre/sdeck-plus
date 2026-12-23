//! What every GTK test shares. The tests of one process run on one thread, over one display,
//! one set of settings and one main loop, so what one leaves behind, a window, a popover, a
//! setting or a source, changes what a later test sees: its focus, its sizes, its pixels.
use super::*;

/// The settings tests change.
const SETTINGS: [&str; 4] = [
    "gtk-enable-animations",
    "gtk-theme-name",
    "gtk-application-prefer-dark-theme",
    "gtk-interface-color-scheme",
];

/// Runs `test` on GTK's thread, then drains the main loop, destroys every window still there
/// and resets the settings. A test that leaves a window, a modal or one of their popovers
/// fails; a test that failed already keeps its own failure.
pub(super) fn checked(test: impl FnOnce()) {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(test));
    drain();
    let left = destroy_windows();
    drain();
    reset_settings();
    match result {
        Err(panic) => std::panic::resume_unwind(panic),
        Ok(()) => assert!(left.is_empty(), "the test left windows behind: {left:#?}"),
    }
}

/// Handles what is queued, so that no close or destroy of one test happens during another.
fn drain() {
    if let Some(display) = gtk::gdk::Display::default() {
        display.sync();
    }
    let context = glib::MainContext::default();
    // Bounded: a source that is always ready must not hang the suite.
    for _ in 0..1000 {
        if !context.iteration(false) {
            break;
        }
    }
}

/// Destroys every window GTK still holds, shown or not, and says what each one was.
fn destroy_windows() -> Vec<String> {
    let windows: Vec<gtk::Window> = gtk::Window::list_toplevels()
        .into_iter()
        .filter_map(|widget| widget.downcast().ok())
        .collect();
    let left = windows.iter().map(describe).collect();
    for window in &windows {
        window.destroy();
    }
    left
}

fn describe(window: &gtk::Window) -> String {
    let mut popovers = Vec::new();
    open_popovers(window.upcast_ref(), &mut popovers);
    // A dialog has no title: what it says tells it apart.
    let says: Vec<_> = super::preview_model_tests::descendants_of::<Label>(window.upcast_ref())
        .iter()
        .map(|label| label.text())
        .filter(|text| !text.is_empty())
        .take(3)
        .collect();
    format!(
        "{} {:?} saying {says:?} visible={} modal={} {}x{} open popovers {popovers:?}",
        window.type_(),
        window.title().unwrap_or_default(),
        window.is_visible(),
        window.is_modal(),
        window.width(),
        window.height(),
    )
}

/// The style classes of every popover open under `widget`.
fn open_popovers(widget: &gtk::Widget, found: &mut Vec<String>) {
    if widget.is::<gtk::Popover>() && widget.is_visible() {
        found.push(widget.css_classes().join(" "));
    }
    let mut child = widget.first_child();
    while let Some(current) = child {
        open_popovers(&current, found);
        child = current.next_sibling();
    }
}

fn reset_settings() {
    let Some(settings) = gtk::Settings::default() else {
        return;
    };
    for name in SETTINGS {
        // The colour scheme setting is newer than the oldest GTK the app supports.
        if settings.find_property(name).is_some() {
            settings.reset_property(name);
        }
    }
}

/// Keeps a blocking `iteration(true)` returning, so that a wait can look at its condition and
/// its deadline again, for as long as it lives.
///
/// It has the lowest priority, because GLib dispatches only the most urgent of the sources
/// that are ready: a wake-up of the default priority, ready again by the time a slow condition
/// has been looked at, would keep idle callbacks and redraws from ever running.
pub(super) struct Wake(Option<glib::SourceId>);

impl Wake {
    pub(super) fn new() -> Self {
        Self(Some(glib::timeout_add_local_full(
            Duration::from_millis(5),
            glib::Priority::LOW,
            || glib::ControlFlow::Continue,
        )))
    }
}

impl Drop for Wake {
    fn drop(&mut self) {
        if let Some(source) = self.0.take() {
            source.remove();
        }
    }
}

/// Runs the main loop until `done` holds, failing after `limit`.
pub(super) fn wait_within(what: &str, limit: Duration, mut done: impl FnMut() -> bool) {
    let _wake = Wake::new();
    let started = std::time::Instant::now();
    while !done() {
        assert!(started.elapsed() < limit, "timed out waiting for {what}");
        glib::MainContext::default().iteration(true);
    }
}

#[test]
fn a_condition_slower_than_the_wake_up_does_not_keep_idle_callbacks_from_running() {
    run_gtk_test(|| {
        let (asked, ran) = (Cell::new(false), Rc::new(Cell::new(false)));
        wait_within("the idle callback", Duration::from_secs(5), || {
            if !asked.replace(true) {
                let ran = ran.clone();
                glib::idle_add_local_once(move || ran.set(true));
            }
            // What a walk of a whole window costs on a loaded machine.
            let started = std::time::Instant::now();
            while started.elapsed() < Duration::from_millis(20) {
                std::hint::spin_loop();
            }
            ran.get()
        });
    });
}

/// How long this thread has run on a CPU. Unlike the clock on the wall, it does not grow while
/// the machine is busy with something else.
pub(super) fn on_cpu() -> Duration {
    let statistics = std::fs::read_to_string("/proc/thread-self/schedstat")
        .expect("the scheduler's statistics of this thread");
    let nanoseconds = statistics
        .split_whitespace()
        .next()
        .expect("time on the CPU");
    Duration::from_nanos(nanoseconds.parse().expect("nanoseconds"))
}

#[test]
fn asking_for_the_apps_style_again_does_not_make_styling_slower() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        let window = ApplicationWindow::builder().build();
        install_style(&window);
        let rows = GtkBox::new(Orientation::Vertical, 0);
        for _ in 0..200 {
            rows.append(&Button::with_label("Row"));
        }
        window.set_child(Some(&rows));
        window.present();
        wait_for_frame(&window);
        // Each turn restyles every row in a frame of its own, as a click in the window does.
        let restyle = || {
            let started = on_cpu();
            for turn in 0..40 {
                if turn % 2 == 0 {
                    rows.add_css_class("app-shell");
                } else {
                    rows.remove_css_class("app-shell");
                }
                wait_for_frame(&window);
            }
            on_cpu() - started
        };
        let once = restyle();
        for _ in 0..100 {
            install_style(&window);
        }
        let again = restyle();
        window.destroy();
        assert!(
            again < once * 3,
            "styling took {once:?} at first and {again:?} after asking for the style 100 times"
        );
    });
}

/// The message `test` fails with when it runs as a GTK test; `None` without a display.
fn failure_of(test: fn()) -> Option<String> {
    if std::env::var_os("DISPLAY").is_none() && std::env::var_os("WAYLAND_DISPLAY").is_none() {
        return None;
    }
    let panic = std::panic::catch_unwind(|| run_gtk_test(test)).expect_err("the GTK test fails");
    Some(match panic.downcast::<String>() {
        Ok(message) => *message,
        Err(panic) => (*panic.downcast::<&str>().expect("a panic message")).to_owned(),
    })
}

fn assert_nothing_is_left() {
    run_gtk_test(|| assert_eq!(gtk::Window::list_toplevels().len(), 0));
}

#[test]
fn a_test_that_leaves_a_modal_with_an_open_popover_fails_and_both_go() {
    let Some(message) = failure_of(|| {
        let trigger = Button::with_label("Open");
        let window = gtk::Window::builder()
            .title("Forgotten modal")
            .modal(true)
            .child(&trigger)
            .build();
        window.present();
        let popover = gtk::Popover::new();
        popover.add_css_class("forgotten-popover");
        popover.set_parent(&trigger);
        popover.popup();
    }) else {
        return;
    };
    for named in [
        "left windows behind",
        "Forgotten modal",
        "forgotten-popover",
    ] {
        assert!(message.contains(named), "{named}: {message}");
    }
    assert_nothing_is_left();
}

#[test]
fn a_test_that_leaves_a_window_it_never_showed_fails() {
    let Some(message) = failure_of(|| {
        // GTK keeps every window until it is destroyed, shown or not.
        let _ = gtk::Window::builder().title("Never shown").build();
    }) else {
        return;
    };
    assert!(message.contains("Never shown"), "{message}");
    assert_nothing_is_left();
}

#[test]
fn a_failing_test_keeps_its_own_failure_and_its_window_goes() {
    let Some(message) = failure_of(|| {
        gtk::Window::new().present();
        panic!("the test's own failure");
    }) else {
        return;
    };
    assert_eq!(message, "the test's own failure");
    assert_nothing_is_left();
}

#[test]
fn settings_a_test_changes_are_back_for_the_next_one() {
    if std::env::var_os("DISPLAY").is_none() && std::env::var_os("WAYLAND_DISPLAY").is_none() {
        return;
    }
    fn settings() -> (bool, bool, Option<gtk::glib::GString>) {
        let settings = gtk::Settings::default().unwrap();
        (
            settings.is_gtk_enable_animations(),
            settings.is_gtk_application_prefer_dark_theme(),
            settings.gtk_theme_name(),
        )
    }
    let before = gtk::test_synced(settings);
    run_gtk_test(|| {
        let settings = gtk::Settings::default().unwrap();
        settings.set_gtk_enable_animations(!settings.is_gtk_enable_animations());
        settings.set_gtk_application_prefer_dark_theme(
            !settings.is_gtk_application_prefer_dark_theme(),
        );
        settings.set_gtk_theme_name(Some("Adwaita-dark"));
    });
    assert_eq!(gtk::test_synced(settings), before);
}
