//! A problem with nothing to decide is a banner in the window, never a dialog, and a
//! configuration that cannot be opened at start-up fills the window. No real device, HOME or
//! network is involved: the windows are built over scratch directories and a detached monitor.
use super::model_session_tests::{fs_set_writable, roots_in, scratch, start, tree, wait_until};
use super::preview_model_tests::descendants_of;
use super::*;
use feature_runtime::{ModelSession, SessionRoots};
use sdeck_plus::{
    device_model::{PLUS, PLUS_XL},
    event_api::HidController,
};
use std::path::PathBuf;

/// The banners the window shows, top to bottom.
pub(super) fn banners(window: &ApplicationWindow) -> Vec<gtk::Widget> {
    descendants_of::<gtk::Widget>(window.upcast_ref())
        .into_iter()
        .filter(|widget| widget.has_css_class("window-banner") && widget.is_visible())
        .collect()
}

/// The words a widget shows.
fn words(widget: &impl IsA<gtk::Widget>) -> String {
    descendants_of::<Label>(widget.as_ref())
        .iter()
        .filter(|label| label.is_visible() && !label.text().is_empty())
        .map(|label| label.text().to_string())
        .collect::<Vec<_>>()
        .join("\n")
}

pub(super) fn banner_texts(window: &ApplicationWindow) -> Vec<String> {
    banners(window).iter().map(words).collect()
}

pub(super) fn message_dialogs() -> Vec<gtk::MessageDialog> {
    gtk::Window::list_toplevels()
        .into_iter()
        .filter_map(|window| window.downcast::<gtk::MessageDialog>().ok())
        .filter(|dialog| dialog.is_visible())
        .collect()
}

fn dismiss(banner: &gtk::Widget) {
    let button = descendants_of::<Button>(banner)
        .into_iter()
        .find(|button| button.has_css_class("overlay-close"))
        .expect("a banner has a Dismiss button");
    assert_eq!(button.tooltip_text().as_deref(), Some("Dismiss"));
    button.emit_clicked();
}

/// A window built by the app over `prepare`d roots, whether or not its session opened.
struct Opened {
    app: gtk::Application,
    window: ApplicationWindow,
    base: PathBuf,
    roots: SessionRoots,
    session: Option<Rc<ModelSession>>,
    channels: Rc<RefCell<Vec<Box<dyn std::any::Any>>>>,
}

impl Drop for Opened {
    fn drop(&mut self) {
        self.app.emit_by_name::<()>("shutdown", &[]);
        self.window.destroy();
        self.channels.borrow_mut().clear();
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

fn open(tag: &str, visible: bool, prepare: impl FnOnce(&SessionRoots)) -> Option<Opened> {
    if !init_gtk_for_test() {
        return None;
    }
    gtk::Settings::default()
        .unwrap()
        .set_gtk_enable_animations(false);
    let base = scratch(tag);
    let roots = roots_in(&base);
    let updates = base.join("config/sdeck-plus/updates.json");
    std::fs::create_dir_all(updates.parent().unwrap()).unwrap();
    std::fs::write(&updates, br#"{"automatic_check":false}"#).unwrap();
    prepare(&roots);
    let app = gtk::Application::new(None::<&str>, gtk::gio::ApplicationFlags::NON_UNIQUE);
    app.register(None::<&gtk::gio::Cancellable>).unwrap();
    let channels: Rc<RefCell<Vec<Box<dyn std::any::Any>>>> = Rc::default();
    let kept = channels.clone();
    let environment = AppEnvironment {
        roots: Ok(roots.clone()),
        start_monitor: Box::new(move |events| {
            let (hid, artwork, controls) = HidController::detached();
            kept.borrow_mut()
                .push(Box::new((events, artwork, controls)));
            hid
        }),
        update_preference: Ok(updates),
        observe_focus: false,
        float_window: false,
    };
    let session = build_ui_in(&app, visible, || environment);
    let window = configuration_window(&app).expect("a window");
    Some(Opened {
        app,
        window,
        base,
        roots,
        session,
        channels,
    })
}

#[test]
fn a_damaged_device_preference_is_a_banner_never_a_dialog() {
    run_gtk_test(|| {
        let Some(harness) = start("banner-preference", |roots| {
            std::fs::create_dir_all(roots.preference.parent().unwrap()).unwrap();
            std::fs::write(&roots.preference, b"not json").unwrap();
        }) else {
            return;
        };
        assert!(message_dialogs().is_empty(), "nothing to decide");
        let error = device_preference::load_from(&harness.roots.preference).unwrap_err();
        assert_eq!(
            banner_texts(&harness.window),
            [format!("Could not read the last-used device model: {error}. Showing the Stream Deck + instead. The file was not changed; repair or remove device.json in the configuration folder.")]
        );
        let banner = banners(&harness.window).remove(0);
        assert_eq!(banner.accessible_role(), gtk::AccessibleRole::Alert);
        assert!(
            banner.has_css_class("overlay-note"),
            "the shared note style"
        );
        assert!(banner.has_css_class("warning"));
        dismiss(&banner);
        assert!(banners(&harness.window).is_empty());
        assert_eq!(
            std::fs::read(&harness.roots.preference).unwrap(),
            b"not json"
        );
    });
}

#[test]
fn a_window_hidden_in_the_tray_is_shown_for_a_start_up_problem() {
    run_gtk_test(|| {
        let Some(opened) = open("banner-hidden", false, |roots| {
            std::fs::create_dir_all(roots.preference.parent().unwrap()).unwrap();
            std::fs::write(&roots.preference, b"not json").unwrap();
        }) else {
            return;
        };
        assert!(opened.session.is_some());
        assert!(opened.window.is_visible(), "the problem is not left unseen");
        assert!(message_dialogs().is_empty());
        assert_eq!(banners(&opened.window).len(), 1);
    });
}

#[test]
fn a_window_without_a_problem_stays_hidden_in_the_tray() {
    run_gtk_test(|| {
        let Some(opened) = open("banner-quiet", false, |_| {}) else {
            return;
        };
        assert!(!opened.window.is_visible());
        assert!(banners(&opened.window).is_empty());
    });
}

#[test]
fn a_tray_problem_is_a_banner_that_brings_a_hidden_window_back() {
    run_gtk_test(|| {
        let Some(harness) = start("banner-tray", |_| {}) else {
            return;
        };
        harness.window.set_visible(false);
        let message = "System tray stopped while applying close preference.";
        tray::show_error(&harness.app, message);
        assert!(harness.window.is_visible(), "the user learns of it");
        assert!(message_dialogs().is_empty());
        assert_eq!(banner_texts(&harness.window), [message]);
        assert_eq!(
            banners(&harness.window)[0].accessible_role(),
            gtk::AccessibleRole::Alert
        );
        // The same problem again is one banner; another one stacks.
        tray::show_error(&harness.app, message);
        assert_eq!(banner_texts(&harness.window), [message]);
        let other = "Could not read start at login: permission denied";
        tray::show_error(&harness.app, other);
        assert_eq!(banner_texts(&harness.window), [other, message]);
        dismiss(&banners(&harness.window)[0]);
        assert_eq!(banner_texts(&harness.window), [message]);
        // Dismissed is not forgotten: it is told again when it happens again.
        tray::show_error(&harness.app, other);
        assert_eq!(banner_texts(&harness.window), [other, message]);
    });
}

#[test]
fn unusable_artwork_storage_is_a_banner_and_the_file_is_kept() {
    run_gtk_test(|| {
        let Some(harness) = start("banner-artwork-store", |roots| {
            std::fs::create_dir_all(&roots.data_dir).unwrap();
            std::fs::write(roots.data_dir.join("artwork.conf"), "not a manifest\n").unwrap();
        }) else {
            return;
        };
        assert!(message_dialogs().is_empty());
        let texts = banner_texts(&harness.window);
        assert_eq!(texts.len(), 1, "{texts:?}");
        assert!(
            texts[0].starts_with("Could not open or migrate artwork: ")
                && texts[0].ends_with("Original files have not been replaced."),
            "{texts:?}"
        );
        assert!(banners(&harness.window)[0].has_css_class("error"));
        assert_eq!(
            std::fs::read_to_string(harness.roots.data_dir.join("artwork.conf")).unwrap(),
            "not a manifest\n"
        );
    });
}

#[test]
fn a_model_that_cannot_open_is_a_banner_until_it_opens() {
    run_gtk_test(|| {
        use std::os::unix::fs::PermissionsExt;
        let Some(harness) = start("banner-model", |roots| {
            // A read-only parent: the XL root cannot be created.
            std::fs::create_dir_all(roots.data_dir.join("devices")).unwrap();
            std::fs::set_permissions(
                roots.data_dir.join("devices"),
                std::fs::Permissions::from_mode(0o500),
            )
            .unwrap();
        }) else {
            return;
        };
        harness.connect(&PLUS_XL);
        let window = harness.window.clone();
        wait_until("the banner", move || !banners(&window).is_empty());
        assert!(message_dialogs().is_empty());
        let texts = banner_texts(&harness.window);
        assert_eq!(texts.len(), 1, "{texts:?}");
        assert!(
            texts[0].starts_with("Could not open the configuration for Stream Deck + XL: ")
                && texts[0].ends_with(". The window stays read-only."),
            "{texts:?}"
        );
        assert!(!texts[0].contains(".."), "{texts:?}");
        assert_eq!(
            banners(&harness.window)[0].accessible_role(),
            gtk::AccessibleRole::Alert
        );
        // Each connection event retries: the same failure does not stack.
        harness.connect(&PLUS_XL);
        let marker = harness.session.clone();
        harness.connect(&PLUS);
        wait_until("the + after the retry", move || {
            marker.live_devices(&PLUS) == 1
        });
        // The + makes the window editable again, so the banner stops saying otherwise.
        assert!(harness.session.runtime().editing_enabled());
        let kept = banner_texts(&harness.window);
        assert_eq!(kept.len(), 1, "{kept:?}");
        assert_eq!(
            format!("{}. The window stays read-only.", kept[0]),
            texts[0]
        );
        fs_set_writable(&harness.roots.data_dir.join("devices")).unwrap();
        harness.connect(&PLUS_XL);
        let session = harness.session.clone();
        wait_until("the XL to open", move || {
            session.live_devices(&PLUS_XL) == 1
        });
        assert_eq!(banner_texts(&harness.window), Vec::<String>::new());
    });
}

#[test]
fn removed_rows_are_a_banner_that_names_the_log() {
    run_gtk_test(|| {
        let Some(harness) = start("banner-removed", |roots| {
            std::fs::create_dir_all(&roots.data_dir).unwrap();
            std::fs::write(
                roots.data_dir.join("layers.conf"),
                "streamdeck-layers-v1\nactive\t42617365\nlayer\t42617365\nbinding\t42617365\tk:1\tcommand:zz\n",
            )
            .unwrap();
        }) else {
            return;
        };
        assert_eq!(
            banner_texts(&harness.window),
            ["Configuration conflicts: 1 control setting(s) were removed. Details are in button-errors.log in the configuration folder."]
        );
        let banner = banners(&harness.window).remove(0);
        assert!(banner.has_css_class("error"));
        assert_eq!(banner.accessible_role(), gtk::AccessibleRole::Alert);
        assert!(
            !harness.session.toast().root.reveals_child(),
            "no toast too"
        );
    });
}

#[test]
fn rows_kept_for_a_newer_version_are_an_informative_banner() {
    run_gtk_test(|| {
        let Some(harness) = start("banner-kept", |roots| {
            std::fs::create_dir_all(&roots.data_dir).unwrap();
            std::fs::write(
                roots.data_dir.join("layers.conf"),
                "streamdeck-layers-v1\nactive\t42617365\nlayer\t42617365\ninfo\t42617365\tk:1\tfuture-source\n",
            )
            .unwrap();
        }) else {
            return;
        };
        assert_eq!(
            banner_texts(&harness.window),
            ["1 control setting(s) were written by a newer version and are kept unchanged. Details are in button-errors.log in the configuration folder."]
        );
        let banner = banners(&harness.window).remove(0);
        assert!(banner.has_css_class("info"));
        assert!(
            !harness.session.toast().root.reveals_child(),
            "no toast too"
        );
    });
}

/// The widget of the window that has CSS class `class`.
fn with_class(window: &ApplicationWindow, class: &str) -> gtk::Widget {
    descendants_of::<gtk::Widget>(window.upcast_ref())
        .into_iter()
        .find(|widget| widget.has_css_class(class))
        .unwrap_or_else(|| panic!("no widget with class {class}"))
}

fn minimum(window: &ApplicationWindow) -> (i32, i32) {
    let content = window.child().expect("window content");
    let width = content.measure(Orientation::Horizontal, -1).0;
    (width, content.measure(Orientation::Vertical, width).0)
}

fn settle(window: &ApplicationWindow, size: (i32, i32)) {
    for _ in 0..2 {
        wait_for_frame(window);
    }
    let watched = window.clone();
    wait_until("the window size", move || {
        (watched.width(), watched.height()) == size
    });
    wait_for_frame(window);
}

const PROBLEMS: [&str; 5] = [
    "Could not assign image: unsupported image format",
    "Could not clear artwork: Permission denied (os error 13)",
    "System tray unavailable: no StatusNotifier host was found. Enable a StatusNotifier tray in your desktop and restart. Closing this window will exit the application.",
    "Could not save tray preference: Read-only file system (os error 30). Close behavior has not changed.",
    "Could not open or migrate artwork: invalid manifest. Artwork writes and layer removal are disabled. Check permissions and repair the artwork manifest/assets in the app data directory, then restart. Original files have not been replaced.",
];

#[test]
fn a_banner_takes_room_above_the_editor_when_the_window_has_it() {
    run_gtk_test(|| {
        let Some(harness) = start("banner-room", |_| {}) else {
            return;
        };
        settle(&harness.window, (DEFAULT_WIDTH, DEFAULT_HEIGHT));
        let content = harness.window.child().unwrap();
        show_artwork_error(&harness.window, PROBLEMS[0]);
        wait_for_frame(&harness.window);
        let banner = banners(&harness.window)[0]
            .compute_bounds(&content)
            .unwrap();
        let canvas = with_class(&harness.window, "studio-canvas")
            .compute_bounds(&content)
            .unwrap();
        let header = with_class(&harness.window, "studio-header")
            .compute_bounds(&content)
            .unwrap();
        assert!(banner.y() >= header.y() + header.height(), "{banner:?}");
        assert!(
            canvas.y() >= banner.y() + banner.height(),
            "the editor is below the banner, not under it: {banner:?} {canvas:?}"
        );
        assert!(
            canvas.y() + canvas.height() <= DEFAULT_HEIGHT as f32 + 0.5,
            "{canvas:?}"
        );
        assert!(banner.width() <= 720.5, "{banner:?}");
        dismiss(&banners(&harness.window)[0]);
        wait_for_frame(&harness.window);
        let canvas = with_class(&harness.window, "studio-canvas")
            .compute_bounds(&content)
            .unwrap();
        assert!(
            (canvas.y() - (header.y() + header.height())).abs() < 1.0,
            "the room is given back: {canvas:?}"
        );
    });
}

#[test]
fn stacked_banners_never_grow_the_smallest_window_or_push_the_deck_out_of_it() {
    run_gtk_test(|| {
        let Some(harness) = start("banner-smallest", |_| {}) else {
            return;
        };
        let smallest = minimum(&harness.window);
        harness.window.set_default_size(smallest.0, smallest.1);
        settle(&harness.window, smallest);
        let content = harness.window.child().unwrap();
        let deck = with_class(&harness.window, "device-canvas");
        let before = deck.compute_bounds(&content).unwrap();
        for problem in PROBLEMS {
            show_artwork_error(&harness.window, problem);
        }
        wait_for_frame(&harness.window);
        assert_eq!(banners(&harness.window).len(), PROBLEMS.len());
        assert_eq!(minimum(&harness.window), smallest, "no larger window");
        assert_eq!((harness.window.width(), harness.window.height()), smallest);
        let stack = with_class(&harness.window, "window-banners");
        let shown = stack.compute_bounds(&content).unwrap();
        assert!(
            shown.height() <= smallest.1 as f32 / 2.0,
            "the stack scrolls instead of covering the window: {shown:?}"
        );
        assert!(shown.x() >= 0.0 && shown.x() + shown.width() <= smallest.0 as f32 + 0.5);
        let scroller = stack.downcast::<gtk::ScrolledWindow>().unwrap();
        let adjustment = scroller.vadjustment();
        assert!(
            adjustment.upper() > adjustment.page_size(),
            "every banner can be reached by scrolling"
        );
        let after = deck.compute_bounds(&content).unwrap();
        assert!(
            after.y() + after.height() <= smallest.1 as f32 + 0.5,
            "the deck stays in the window: {after:?} (was {before:?})"
        );
        assert!(
            shown.y() + shown.height() < after.y() + after.height(),
            "part of the deck stays in sight: {shown:?} {after:?}"
        );
    });
}

#[test]
fn a_start_up_error_fills_the_window_and_writes_nothing() {
    run_gtk_test(|| {
        let broken = "invalid original configuration";
        let Some(opened) = open("banner-startup", true, |roots| {
            std::fs::create_dir_all(&roots.data_dir).unwrap();
            std::fs::write(roots.data_dir.join("layers.conf"), broken).unwrap();
        }) else {
            return;
        };
        assert!(opened.session.is_none(), "no editor");
        assert!(opened.window.is_visible());
        assert!(message_dialogs().is_empty(), "a state, not a dialog");
        assert!(banners(&opened.window).is_empty());
        let state = with_class(&opened.window, "startup-state");
        let card = with_class(&opened.window, "startup-card");
        assert_eq!(card.accessible_role(), gtk::AccessibleRole::Alert);
        assert_eq!(
            with_class(&opened.window, "startup-title")
                .downcast::<Label>()
                .unwrap()
                .text(),
            "Configuration unavailable. Writes are disabled."
        );
        let detail = with_class(&opened.window, "startup-detail")
            .downcast::<Label>()
            .unwrap()
            .text();
        assert!(
            detail.starts_with("Could not open layer configuration: ")
                && detail.ends_with("Check permissions and repair layers.conf in the app data directory, then restart. No fallback will be saved."),
            "{detail}"
        );
        assert_eq!(
            with_class(&opened.window, "startup-folder")
                .downcast::<Label>()
                .unwrap()
                .text(),
            format!("{}/", opened.roots.data_dir.display())
        );
        for class in ["studio-header", "studio-canvas", "configuration-grid"] {
            assert!(
                !descendants_of::<gtk::Widget>(opened.window.upcast_ref())
                    .iter()
                    .any(|widget| widget.has_css_class(class)),
                "no {class} behind it"
            );
        }
        wait_for_frame(&opened.window);
        let bounds = state.compute_bounds(&opened.window).unwrap();
        assert!(
            bounds.width() >= opened.window.width() as f32 - 0.5
                && bounds.height() >= opened.window.height() as f32 - 0.5,
            "it fills the window: {bounds:?}"
        );
        assert_eq!(
            tree(&opened.roots.data_dir).into_iter().collect::<Vec<_>>(),
            [(PathBuf::from("layers.conf"), broken.as_bytes().to_vec())]
        );
        assert!(!opened.roots.preference.exists());
    });
}

#[test]
fn a_newer_touchscreen_file_fills_the_window_and_later_problems_show_over_it() {
    run_gtk_test(|| {
        let Some(opened) = open("banner-startup-touch", false, |roots| {
            std::fs::create_dir_all(&roots.data_dir).unwrap();
            std::fs::write(
                roots.data_dir.join("touchscreen.json"),
                r#"{"version":9,"profiles":[]}"#,
            )
            .unwrap();
        }) else {
            return;
        };
        assert!(
            opened.window.is_visible(),
            "even when it starts in the tray"
        );
        assert!(message_dialogs().is_empty());
        assert_eq!(
            with_class(&opened.window, "startup-title")
                .downcast::<Label>()
                .unwrap()
                .text(),
            "Touchscreen configuration unavailable. Writes are disabled."
        );
        let detail = with_class(&opened.window, "startup-detail")
            .downcast::<Label>()
            .unwrap()
            .text();
        assert!(
            detail.contains("written by a newer sdeck-plus")
                && detail.contains("repair touchscreen.json"),
            "{detail}"
        );
        show_artwork_error(&opened.window, PROBLEMS[0]);
        assert_eq!(banner_texts(&opened.window), [PROBLEMS[0]]);
        assert!(message_dialogs().is_empty());
        with_class(&opened.window, "startup-state");
        assert!(!opened.roots.data_dir.join("layers.conf").exists());
    });
}

/// GTK's own chooser is a window of this process; a portal's is not, so it cannot be seen.
/// Run with `GDK_DEBUG=no-portals`.
#[test]
fn image_opens_a_chooser_that_stays_until_it_answers() {
    if !std::env::var("GDK_DEBUG").is_ok_and(|value| value.contains("no-portals")) {
        return;
    }
    run_gtk_test(|| {
        let Some(harness) = start("banner-chooser", |_| {}) else {
            return;
        };
        let pump = || while glib::MainContext::default().iteration(false) {};
        let choosers = || {
            gtk::Window::list_toplevels()
                .into_iter()
                .filter_map(|window| window.downcast::<gtk::FileChooserDialog>().ok())
                .filter(|dialog| dialog.is_visible())
                .collect::<Vec<_>>()
        };
        let choose = || {
            descendants_of::<Button>(harness.window.upcast_ref())
                .into_iter()
                .find(|button| {
                    descendants_of::<Label>(button.upcast_ref())
                        .iter()
                        .any(|label| label.text() == "Image…")
                })
                .expect("the Image… button")
                .emit_clicked();
            pump();
            let open = choosers();
            assert_eq!(open.len(), 1, "the chooser is still open");
            assert_eq!(open[0].title().as_deref(), Some("Choose artwork"));
            open[0].clone()
        };
        assert!(choosers().is_empty());
        choose().response(ResponseType::Cancel);
        pump();
        assert!(choosers().is_empty());

        // What is chosen reaches the selected control; what cannot be read is a banner.
        let pictures = harness.roots.data_dir.parent().unwrap().join("pictures");
        std::fs::create_dir_all(&pictures).unwrap();
        let (good, broken) = (pictures.join("good.png"), pictures.join("broken.png"));
        let pixels =
            gtk::gdk_pixbuf::Pixbuf::new(gtk::gdk_pixbuf::Colorspace::Rgb, false, 8, 72, 72)
                .unwrap();
        pixels.fill(0x88cc44ff);
        pixels.savev(&good, "png", &[]).unwrap();
        std::fs::write(&broken, b"not a picture").unwrap();
        let answer = |path: &std::path::Path| {
            let chooser = choose();
            chooser
                .set_file(&gtk::gio::File::for_path(path))
                .expect("a local file");
            let (selecting, wanted) = (chooser.clone(), path.to_path_buf());
            wait_until("the file to be selected", move || {
                selecting.file().and_then(|file| file.path()) == Some(wanted.clone())
            });
            chooser.response(ResponseType::Accept);
            pump();
            assert!(choosers().is_empty());
        };
        answer(&good);
        assert!(banners(&harness.window).is_empty());
        let assigned = std::fs::read_to_string(harness.roots.data_dir.join("artwork.conf"))
            .expect("the assignment is saved");
        answer(&broken);
        let texts = banner_texts(&harness.window);
        assert_eq!(texts.len(), 1, "{texts:?}");
        assert!(
            texts[0].starts_with("Could not assign image: "),
            "{texts:?}"
        );
        assert!(message_dialogs().is_empty());
        assert_eq!(
            std::fs::read_to_string(harness.roots.data_dir.join("artwork.conf")).unwrap(),
            assigned,
            "the picture that was there is kept"
        );
    });
}

/// Opt-in pictures (STREAMDECK_BANNER_QA_DIR) of each banner and both start-up states, dark
/// and light, at the default and the smallest window.
#[test]
fn banner_captures_when_a_qa_directory_is_set() {
    let Some(directory) = std::env::var_os("STREAMDECK_BANNER_QA_DIR").map(PathBuf::from) else {
        return;
    };
    // An explicitly requested capture needs a display.
    gtk::test_synced(move || {
        assert!(init_gtk_for_test(), "a display");
        std::fs::create_dir_all(&directory).unwrap();
        let keep = |window: &ApplicationWindow, name: String| {
            for _ in 0..3 {
                wait_for_frame(window);
            }
            rendered_texture(window, window)
                .save_to_png(directory.join(name))
                .unwrap();
        };
        let banners_shown = [
            ("tray", Tone::Warning, "System tray unavailable: no StatusNotifier host was found. Enable a StatusNotifier tray in your desktop and restart. Closing this window will exit the application."),
            ("preference", Tone::Warning, "Could not read the last-used device model: expected value at line 1 column 1. Showing the Stream Deck + instead. The file was not changed; repair or remove device.json in the configuration folder."),
            ("model", Tone::Error, "Could not open the configuration for Stream Deck Neo: Permission denied (os error 13). The window stays read-only."),
            ("removed", Tone::Error, "Configuration conflicts: 2 control setting(s) were removed. Details are in button-errors.log in the configuration folder."),
            ("kept", Tone::Info, "2 control setting(s) were written by a newer version and are kept unchanged. Details are in button-errors.log in the configuration folder."),
            ("image", Tone::Error, "Could not assign image: unsupported image format"),
        ];
        let smallest = (935, 480);
        for (theme, dark) in [("dark", true), ("light", false)] {
            let _look = super::preview_model_tests::ExplicitLook::apply_with(dark);
            for size in [(DEFAULT_WIDTH, DEFAULT_HEIGHT), smallest] {
                let tag = format!("{theme}-{}x{}", size.0, size.1);
                let harness = start("banner-capture", |_| {}).expect("a display");
                harness.window.set_default_size(size.0, size.1);
                settle(&harness.window, size);
                for (name, tone, message) in banners_shown {
                    studio::banners::alert(&harness.window, tone, message);
                    keep(&harness.window, format!("{name}-{tag}.png"));
                    dismiss(&banners(&harness.window)[0]);
                }
                for (_, tone, message) in banners_shown {
                    studio::banners::alert(&harness.window, tone, message);
                }
                keep(&harness.window, format!("stacked-{tag}.png"));
                drop(harness);
                for (name, file, text) in [
                    ("layers", "layers.conf", "invalid original configuration"),
                    (
                        "touchscreen",
                        "touchscreen.json",
                        r#"{"version":9,"profiles":[]}"#,
                    ),
                ] {
                    let opened = open("banner-capture-startup", true, |roots| {
                        std::fs::create_dir_all(&roots.data_dir).unwrap();
                        std::fs::write(roots.data_dir.join(file), text).unwrap();
                    })
                    .expect("a display");
                    opened.window.set_default_size(size.0, size.1);
                    settle(&opened.window, size);
                    keep(&opened.window, format!("startup-{name}-{tag}.png"));
                    if name == "layers" {
                        studio::banners::alert(
                            &opened.window,
                            banners_shown[0].1,
                            banners_shown[0].2,
                        );
                        keep(&opened.window, format!("startup-tray-{tag}.png"));
                    }
                }
            }
        }
    });
}
