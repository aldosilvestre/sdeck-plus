//! What every GTK test shares. The tests of one process run on one thread, over one display,
//! one set of settings and one main loop, so what one leaves behind, a window, a popover, a
//! setting or a source, changes what a later test sees: its focus, its sizes, its pixels.
use super::*;
use std::{
    path::Path,
    process::{Command, ExitStatus},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
};

/// Set to 1 to run the GTK tests on one's own desktop, as the manual launcher of the simulated
/// devices needs.
const ON_MY_DESKTOP: &str = "SDECK_TESTS_ON_MY_DESKTOP";
/// Set in a copy of this binary that has a session bus of its own, see [`run_on_own_bus`].
const OWN_BUS: &str = "SDECK_TEST_OWN_BUS";
/// An address where there is no session bus.
const NO_BUS: &str = "unix:path=/nonexistent";

/// Runs before `main`, while the process has one thread, so that no test, thread or child
/// process of this binary reaches the session bus of the desktop it runs on.
#[used]
#[link_section = ".init_array"]
static LEAVE_THE_DESKTOPS_BUS: extern "C" fn() = {
    extern "C" fn leave() {
        if std::env::var_os(OWN_BUS).is_none() {
            std::env::set_var("DBUS_SESSION_BUS_ADDRESS", NO_BUS);
        }
        std::env::remove_var("AT_SPI_BUS_ADDRESS");
    }
    leave
};

/// The number of a display of this machine: `:0`, `:0.0` and `unix:0` are display 0.
fn local_display(display: &str) -> Option<u32> {
    let (host, number) = display.rsplit_once(':')?;
    if !matches!(host, "" | "unix") {
        return None;
    }
    number.split('.').next()?.parse().ok()
}

/// Why no GTK test may start in this environment; `None` when it is a private one.
fn refusal(
    display: Option<&str>,
    wayland: Option<&str>,
    runtime: Option<&Path>,
    uid: u32,
) -> Option<String> {
    if let Some(socket) = wayland {
        return Some(format!("WAYLAND_DISPLAY={socket} is a compositor's socket"));
    }
    if let Some(display) = display.filter(|name| matches!(local_display(name), Some(0 | 1))) {
        return Some(format!("DISPLAY={display} is a desktop's display"));
    }
    let desktops = format!("/run/user/{uid}");
    (runtime == Some(Path::new(&desktops)))
        .then(|| format!("XDG_RUNTIME_DIR={desktops} holds the desktop's sockets"))
}

/// Panics, before GTK starts, if the tests would run on a desktop without having been asked to.
pub(super) fn refuse_the_desktop() {
    use std::os::unix::fs::MetadataExt;
    if std::env::var_os(ON_MY_DESKTOP).is_some_and(|value| value == "1") {
        return;
    }
    let set = |name| std::env::var(name).ok().filter(|value| !value.is_empty());
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from);
    let user = std::fs::metadata("/proc/self").expect("this process").uid();
    if let Some(reason) = refusal(
        set("DISPLAY").as_deref(),
        set("WAYLAND_DISPLAY").as_deref(),
        runtime.as_deref(),
        user,
    ) {
        panic!(
            "GTK tests do not run on a desktop: {reason}.\n\
             Run them on a private display:\n\n  \
             env -u WAYLAND_DISPLAY XDG_RUNTIME_DIR=\"$(mktemp -d)\" GDK_BACKEND=x11 \\\n    \
             xvfb-run -n 600 -s \"-screen 0 1920x1080x24\" cargo test --offline --bin sdeck-plus\n\n\
             Take a display number nothing else uses, one for each run, and never xvfb-run -a or \
             -d: they can take the desktop's :0. To run the tests on your own desktop anyway, set \
             {ON_MY_DESKTOP}=1."
        );
    }
}

/// Runs `work` on GTK's thread. The only way there, so that nothing starts GTK elsewhere.
pub(super) fn gtk_thread<R: Send + 'static>(
    work: impl FnOnce() -> R + Send + std::panic::UnwindSafe + 'static,
) -> R {
    refuse_the_desktop();
    gtk::test_synced(work)
}

/// Runs `work`, which waits for a copy of this binary that shows windows on the display this
/// process tests on, holding GTK's thread, so that no GTK test runs meanwhile: with no window
/// manager, the window presented last takes the focus from every other one.
pub(super) fn holding_the_display<R: Send + 'static>(
    work: impl FnOnce() -> R + Send + 'static,
) -> R {
    // Without a display there is no window to disturb; on GTK's thread it is held already.
    if !has_display() || gtk::is_initialized_main_thread() {
        return work();
    }
    // What waits for a process keeps no state of its own that a panic could leave half changed.
    gtk_thread(std::panic::AssertUnwindSafe(work))
}

thread_local! {
    /// The applications the running test asked for, each with whether it was shut down.
    static APPLICATIONS: RefCell<Vec<(gtk::Application, Rc<Cell<bool>>)>> =
        const { RefCell::new(Vec::new()) };
}

/// An application for a test, to register and run as any other. Its id is its own, because two
/// applications without one export the same object on a bus, and the second cannot register.
pub(super) fn application() -> gtk::Application {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let id = format!(
        "dev.streamdeck.Test.p{}.a{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    );
    let application = gtk::Application::new(Some(&id), gtk::gio::ApplicationFlags::NON_UNIQUE);
    let shut_down = Rc::new(Cell::new(false));
    let seen = shut_down.clone();
    application.connect_shutdown(move |_| seen.set(true));
    APPLICATIONS.with_borrow_mut(|all| all.push((application.clone(), shut_down)));
    application
}

/// Shuts down what the test left registered, so that its workers stop, and lets go of every
/// application it asked for.
fn release_applications() {
    for (application, shut_down) in APPLICATIONS.take() {
        if application.is_registered() && !shut_down.get() {
            application.emit_by_name::<()>("shutdown", &[]);
        }
    }
}

/// Runs `test` alone in a copy of this binary, on a session bus of its own and with a runtime
/// directory of its own, so that nothing the bus starts, such as an accessibility bus, takes
/// the desktop's sockets. `configure` adds what the test needs.
pub(super) fn run_on_own_bus(test: &str, configure: impl FnOnce(&mut Command)) -> ExitStatus {
    use std::os::unix::fs::DirBuilderExt;
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let runtime = std::env::temp_dir().join(format!(
        "sdeck-test-runtime-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&runtime)
        .expect("a private runtime directory");
    let mut command = Command::new("dbus-run-session");
    command
        .arg("--")
        .arg(std::env::current_exe().expect("this test binary"))
        .args([test, "--exact", "--nocapture"])
        .env(OWN_BUS, "1")
        .env("XDG_RUNTIME_DIR", &runtime)
        .env("GIO_USE_VFS", "local");
    // A relative socket name would be looked for in the private directory.
    if let (Some(socket), Some(desktop)) = (
        std::env::var_os("WAYLAND_DISPLAY"),
        std::env::var_os("XDG_RUNTIME_DIR"),
    ) {
        command.env("WAYLAND_DISPLAY", Path::new(&desktop).join(socket));
    }
    configure(&mut command);
    let status = holding_the_display(move || command.status().expect("dbus-run-session"));
    let _ = std::fs::remove_dir_all(&runtime);
    status
}

/// The settings tests change.
const SETTINGS: [&str; 4] = [
    "gtk-enable-animations",
    "gtk-theme-name",
    "gtk-application-prefer-dark-theme",
    "gtk-interface-color-scheme",
];

/// Runs `test` on GTK's thread, then drains the main loop, releases its applications, destroys
/// every window still there and resets the settings. A test that leaves a window, a modal or one
/// of their popovers fails; a test that failed already keeps its own failure.
pub(super) fn checked(test: impl FnOnce()) {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(test));
    drain();
    release_applications();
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

fn has_display() -> bool {
    std::env::var_os("DISPLAY").is_some() || std::env::var_os("WAYLAND_DISPLAY").is_some()
}

#[test]
fn a_gtk_test_is_refused_on_a_desktop_and_nowhere_else() {
    let refused =
        |display, wayland, runtime: &str| refusal(display, wayland, Some(Path::new(runtime)), 1000);
    for display in [":0", ":1", ":0.0", ":1.2", "unix:0"] {
        let reason = refused(Some(display), None, "/tmp/run");
        assert!(
            reason.is_some_and(|reason| reason.contains(display)),
            "{display}"
        );
    }
    let reason = refused(Some(":600"), Some("wayland-1"), "/tmp/run");
    assert!(reason.is_some_and(|reason| reason.contains("WAYLAND_DISPLAY")));
    for runtime in ["/run/user/1000", "/run/user/1000/"] {
        let reason = refused(Some(":600"), None, runtime);
        assert!(
            reason.is_some_and(|reason| reason.contains("XDG_RUNTIME_DIR")),
            "{runtime}"
        );
    }
    // A private display, a forwarded one and another user's runtime directory are not one.
    for display in [":2", ":10", ":600", "localhost:10.0"] {
        assert_eq!(refused(Some(display), None, "/tmp/run"), None, "{display}");
    }
    assert_eq!(refused(Some(":600"), None, "/run/user/1001"), None);
    assert_eq!(refusal(Some(":600"), None, None, 1000), None);
}

#[test]
fn a_gtk_test_on_a_desktop_stops_before_gtk_and_says_how_to_run_it() {
    if !has_display() {
        return;
    }
    // A Wayland display that no compositor serves: were it not refused, GTK would fall back to
    // the private X display this test runs on.
    let run = |asked: bool| {
        let mut command = Command::new(std::env::current_exe().expect("this test binary"));
        command
            .args([
                "tests::gtk_dispatch_preserves_owner_and_propagates_panics",
                "--exact",
                "--nocapture",
            ])
            .env("WAYLAND_DISPLAY", "sdeck-test-no-compositor")
            .env("GDK_BACKEND", "x11")
            .env_remove(ON_MY_DESKTOP);
        if asked {
            command.env(ON_MY_DESKTOP, "1");
        }
        let output = holding_the_display(move || command.output().expect("this test binary runs"));
        let said = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        (output.status.success(), said)
    };
    let (passed, said) = run(false);
    assert!(!passed, "{said}");
    for named in ["WAYLAND_DISPLAY", "xvfb-run -n", ON_MY_DESKTOP] {
        assert!(said.contains(named), "{named}: {said}");
    }
    let (passed, said) = run(true);
    assert!(passed, "asked for on one's own desktop: {said}");
}

#[test]
fn a_copy_that_shows_windows_runs_while_no_gtk_test_does() {
    if !has_display() {
        return;
    }
    // On GTK's only thread, which no GTK test can use meanwhile.
    assert!(holding_the_display(gtk::is_initialized_main_thread));
    // Already there, it runs where it is instead of waiting for itself.
    run_gtk_test(|| assert!(holding_the_display(gtk::is_initialized_main_thread)));
}

#[test]
fn a_test_has_no_session_bus_unless_it_starts_one() {
    if std::env::var_os(OWN_BUS).is_some() {
        return;
    }
    assert_eq!(
        std::env::var("DBUS_SESSION_BUS_ADDRESS").as_deref(),
        Ok(NO_BUS)
    );
    let bus = gtk::gio::bus_get_sync(gtk::gio::BusType::Session, gtk::gio::Cancellable::NONE);
    assert!(bus.is_err(), "a test reached a session bus");
}

#[test]
fn test_applications_never_collide_on_a_bus() {
    if !has_display() {
        return;
    }
    if std::env::var_os(OWN_BUS).is_none() {
        let test = std::thread::current().name().expect("a test").to_owned();
        let status = run_on_own_bus(&test, |_| {});
        assert!(status.success(), "on a bus of its own: {status}");
        return;
    }
    run_gtk_test(|| {
        let first = application();
        first
            .register(None::<&gtk::gio::Cancellable>)
            .expect("the first registers");
        assert!(first.dbus_connection().is_some(), "it is on the bus");
        // The first is still there, as one that something keeps alive is.
        application()
            .register(None::<&gtk::gio::Cancellable>)
            .expect("a second registers beside it");
    });
}

#[test]
fn the_applications_a_test_leaves_registered_are_shut_down_once() {
    if !has_display() {
        return;
    }
    let left = Arc::new(AtomicU64::new(0));
    let closed = Arc::new(AtomicU64::new(0));
    let (leaves, closes) = (left.clone(), closed.clone());
    run_gtk_test(move || {
        let counted = |count: Arc<AtomicU64>| {
            let application = application();
            application
                .register(None::<&gtk::gio::Cancellable>)
                .expect("registers");
            application.connect_shutdown(move |_| {
                count.fetch_add(1, Ordering::SeqCst);
            });
            application
        };
        counted(leaves);
        counted(closes).emit_by_name::<()>("shutdown", &[]);
    });
    assert_eq!(left.load(Ordering::SeqCst), 1, "left registered");
    assert_eq!(closed.load(Ordering::SeqCst), 1, "shut down by its test");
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
    let before = gtk_thread(settings);
    run_gtk_test(|| {
        let settings = gtk::Settings::default().unwrap();
        settings.set_gtk_enable_animations(!settings.is_gtk_enable_animations());
        settings.set_gtk_application_prefer_dark_theme(
            !settings.is_gtk_application_prefer_dark_theme(),
        );
        settings.set_gtk_theme_name(Some("Adwaita-dark"));
    });
    assert_eq!(gtk_thread(settings), before);
}
