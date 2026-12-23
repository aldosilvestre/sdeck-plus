//! Rows of the v2.1.0 parity list (`odd/parity-guided-workspace.md`, T11: S11, S6, S7) that no
//! other test proved through the window. Each test is named after what the user can do and
//! quotes its row id. Every store is a scratch directory; devices are the simulated ones of
//! `event_api::test_support`; OBS, Hyprland and the file chooser are stand-ins or private.
use super::model_session_tests::{header_label, roots_in, scratch, start, wait_until};
use super::plugin_ui_tests::PluginRoot;
use super::preview_model_tests::{
    controls_of, descendants_of, kind_of, model_fixture, ExplicitLook, ModelFixture,
};
use super::studio_sidebar_tests::open_step_in;
use super::studio_step_panel_tests::{
    card_name, choose, click_control, everything, one, open_step, picture_file, with_class,
};
use super::tree_support;
use super::two_device_tests::{start_pair, Pair, PLUS_PATH, XL_PATH};
use super::ui_refresh_tests::fixture;
use super::*;
use feature_runtime::FeatureRuntime;
use sdeck_plus::{
    app_focus::FocusedApplication,
    desktop_actions::{
        DesktopAction, MediaCommand, ScrollDirection, VolumeDirection, DEFAULT_VOLUME_STEP,
    },
    device_control::DeviceAction,
    device_model::{DeviceModel, NEO, PLUS, PLUS_XL},
    event_api::{test_support::SimDevice, ConnectionState, DeviceId, HidController},
    features::FeatureAction,
    organization::{NavigationAction, Organization},
    plugins::PluginBinding,
    preview_layout::ControlRef,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

/// The picture of the Neo's information window.
const WINDOW: ArtworkTarget = ArtworkTarget::TouchStripBackground;

fn has_display() -> bool {
    std::env::var_os("DISPLAY").is_some() || std::env::var_os("WAYLAND_DISPLAY").is_some()
}

/// The words of the mapped labels below `widget`.
fn shown_words(widget: &impl IsA<gtk::Widget>) -> Vec<String> {
    descendants_of::<Label>(widget.upcast_ref())
        .into_iter()
        .filter(|label| label.is_mapped())
        .map(|label| label.text().to_string())
        .collect()
}

/// The mapped button below `root` whose caption is `caption`.
fn shown_button(root: &impl IsA<gtk::Widget>, caption: &str) -> Button {
    descendants_of::<Button>(root.upcast_ref())
        .into_iter()
        .find(|button| button.is_mapped() && button_caption(button).as_deref() == Some(caption))
        .unwrap_or_else(|| panic!("no {caption} button on screen"))
}

fn active(f: &ui_refresh_tests::Fixture) -> String {
    f.layers.borrow().active().to_owned()
}

#[test]
fn p001_launching_the_app_again_brings_the_hidden_window_back() {
    run_gtk_test(|| {
        let Some(pair) = start_pair("parity-relaunch") else {
            return;
        };
        assert!(pair.window.is_visible(), "opening the app shows the window");
        // Closing to the tray hides it.
        pair.window.set_visible(false);
        // A second launch activates the running application: it builds over the window that
        // exists, without opening stores or devices again.
        let built = build_ui_in(&pair.app, true, || -> AppEnvironment {
            panic!("a second launch reuses the running window")
        });
        assert!(built.is_none(), "no second session");
        assert!(pair.window.is_visible());
        assert_eq!(pair.app.windows().len(), 1);
    });
}

const HYPRLAND_CHILD: &str = "SDECK_PARITY_HYPRLAND_DONE";

/// The real window, asking a Hyprland that the parent test plays, until the parent is done.
fn run_window_under_fake_hyprland() {
    if !init_gtk_for_test() {
        return;
    }
    let done = PathBuf::from(std::env::var_os(HYPRLAND_CHILD).unwrap());
    let base = scratch("parity-hyprland-window");
    let roots = roots_in(&base);
    let updates = base.join("config/sdeck-plus/updates.json");
    std::fs::create_dir_all(updates.parent().unwrap()).unwrap();
    std::fs::write(&updates, br#"{"automatic_check":false}"#).unwrap();
    let app = super::harness::application();
    app.register(None::<&gtk::gio::Cancellable>).unwrap();
    let device = Rc::new(RefCell::new(None));
    let slot = device.clone();
    let environment = AppEnvironment {
        roots: Ok(roots),
        start_monitor: Box::new(move |_events| {
            let (hid, artwork, controls) = HidController::detached();
            *slot.borrow_mut() = Some((artwork, controls));
            hid
        }),
        update_preference: Ok(updates),
        observe_focus: false,
        float_window: true,
    };
    build_ui_in(&app, true, || environment).expect("the window opens");
    let window = configuration_window(&app).unwrap();
    assert_eq!(window.title().as_deref(), Some(APP_NAME));
    wait_until("Hyprland to be asked", move || done.exists());
    app.emit_by_name::<()>("shutdown", &[]);
    window.destroy();
    let _ = std::fs::remove_dir_all(base);
}

#[test]
fn p003_under_hyprland_the_window_is_floated_and_centred_at_its_default_size() {
    use std::io::{Read, Write};
    if !has_display() {
        return;
    }
    if std::env::var_os(HYPRLAND_CHILD).is_some() {
        run_gtk_test(run_window_under_fake_hyprland);
        return;
    }
    // Hyprland is found through the environment, so the window runs in a child process.
    let test = std::thread::current().name().unwrap().to_owned();
    let runtime_dir = scratch("p3");
    let socket = runtime_dir.join("hypr/p/.socket.sock");
    std::fs::create_dir_all(socket.parent().unwrap()).unwrap();
    let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    let done = runtime_dir.join("done");
    let kept = runtime_dir.clone();
    // The window is on this display: no GTK test runs meanwhile.
    let (batch, status) = super::harness::holding_the_display(move || {
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([test.as_str(), "--exact", "--nocapture", "--test-threads=1"])
            .env(HYPRLAND_CHILD, &done)
            .env("XDG_RUNTIME_DIR", &runtime_dir)
            .env("HYPRLAND_INSTANCE_SIGNATURE", "p")
            .spawn()
            .unwrap();
        let client = format!(
            r#"[{{"address":"0xa","mapped":true,"floating":false,"class":"{APP_ID}","title":"{APP_NAME}","pid":{},"monitor":0}}]"#,
            child.id()
        );
        // Answers each request until the batch arrives, which it hands over.
        let (dispatched, batch) = mpsc::channel();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut request = [0; 1024];
                let read = stream.read(&mut request).unwrap();
                let request = String::from_utf8_lossy(&request[..read]).into_owned();
                let (answer, last) = match request.as_str() {
                    "j/clients" => (client.as_str(), false),
                    "j/monitors" => (
                        r#"[{"id":0,"x":0,"y":0,"width":1920,"height":1080}]"#,
                        false,
                    ),
                    _ => ("okokok", true),
                };
                stream.write_all(answer.as_bytes()).unwrap();
                if last {
                    let _ = dispatched.send(request);
                    return;
                }
            }
        });
        let batch = batch.recv_timeout(Duration::from_secs(60)).ok();
        std::fs::write(&done, b"").unwrap();
        (batch, child.wait().unwrap())
    });
    let _ = std::fs::remove_dir_all(&kept);
    assert!(status.success(), "the window's process failed: {status}");
    // 1150x884, centred on the 1920x1080 monitor.
    assert_eq!(
        batch.as_deref(),
        Some(
            "[[BATCH]]/dispatch setfloating address:0xa;\
             /dispatch resizewindowpixel exact 1150 884,address:0xa;\
             /dispatch movewindowpixel exact 385 98,address:0xa"
        )
    );
}

/// Choose the GTK theme as the desktop does.
fn use_dark_theme(dark: bool) {
    let settings = gtk::Settings::default().unwrap();
    settings.set_gtk_theme_name(Some(if dark { "Adwaita-dark" } else { "Adwaita" }));
    settings.set_gtk_application_prefer_dark_theme(dark);
}

/// The median brightness (0 black, 1 white) of what `surface` paints opaque.
fn brightness(window: &ApplicationWindow, surface: &gtk::Widget) -> f64 {
    wait_for_frame(surface);
    wait_for_frame(surface);
    let texture = rendered_texture(window, surface);
    let stride = texture.width() as usize * 4;
    let mut pixels = vec![0; stride * texture.height() as usize];
    texture.download(&mut pixels, stride);
    let mut sums: Vec<u32> = pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|pixel| pixel[3] > 250)
        .map(|pixel| pixel[..3].iter().map(|&channel| u32::from(channel)).sum())
        .collect();
    assert!(!sums.is_empty(), "nothing opaque is painted");
    sums.sort_unstable();
    f64::from(sums[sums.len() / 2]) / 765.0
}

/// Note in `problems` each theme `surface` does not follow.
fn follows_the_theme(
    window: &ApplicationWindow,
    surface: &impl IsA<gtk::Widget>,
    what: &str,
    problems: &mut Vec<String>,
) {
    let surface: &gtk::Widget = surface.upcast_ref();
    assert!(surface.is_mapped(), "{what} is on screen");
    for dark in [false, true, false] {
        use_dark_theme(dark);
        let found = brightness(window, surface);
        let right = if dark { found < 0.35 } else { found > 0.7 };
        if !right {
            let theme = if dark { "dark" } else { "light" };
            problems.push(format!("{what}: {theme} theme, brightness {found:.2}"));
        }
    }
}

#[test]
fn p004_the_window_and_every_popover_follow_a_light_or_dark_gtk_theme() {
    run_gtk_test(|| {
        let Some(harness) = start("parity-theme", |roots| {
            let mut layers = LayerStore::open_at(&roots.data_dir).unwrap();
            layers.create("Studio").unwrap();
            layers.persist().unwrap();
        }) else {
            return;
        };
        let _look = ExplicitLook::apply_with(false);
        let runtime = harness.session.runtime();
        let window = &harness.window;
        let mut problems = Vec::new();
        follows_the_theme(window, &window.child().unwrap(), "window", &mut problems);
        let mut popover = |what: &str, surface: gtk::Popover| {
            follows_the_theme(window, &surface, what, &mut problems);
            surface.popdown();
        };

        let badge = header_label(window, "status")
            .ancestor(Button::static_type())
            .and_downcast::<Button>()
            .unwrap();
        badge.emit_clicked();
        let connection = descendants_of::<gtk::Popover>(badge.upcast_ref())
            .into_iter()
            .find(|popover| popover.has_css_class("connection-popover"))
            .unwrap();
        popover("connection", connection);
        let menu = harness.session.menu().button();
        menu.popup();
        popover("app menu", menu.popover().unwrap());
        popover("New menu", tree_support::new_menu(&runtime));
        tree_support::expand(&runtime, "Base", true);
        popover("page menu", tree_support::menu_of(&runtime, "Page 1"));
        tree_support::run_new(&runtime, "New profile…");
        popover("new profile", runtime.new_profile_form().popover().clone());
        tree_support::run(&runtime, "Studio", "Automatic switching…");
        popover("automatic switching", runtime.rule_form().popover().clone());
        tree_support::run(&runtime, "Page 1", "Rename page…");
        popover("page name", tree_support::name_form(&runtime));
        let obs = descendants_of::<Button>(&runtime.sidebar_root().unwrap())
            .into_iter()
            .find(|button| button.has_css_class("sidebar-obs"))
            .unwrap();
        obs.emit_clicked();
        popover("OBS", runtime.obs_form().popover().clone());
        runtime.sidebar_footer().plugins_anchor().emit_clicked();
        popover(
            "plugins",
            runtime.manage_plugins_popover().popover().clone(),
        );
        let key = runtime
            .preview()
            .unwrap()
            .control(ControlRef::Key(1))
            .unwrap();
        right_click(&key);
        popover("key menu", key_menu(window));

        tree_support::run_new(&runtime, "New page in Base");
        tree_support::submit_name(&runtime, "Extra");
        tree_support::run(&runtime, "Extra", "Delete page…");
        let question = tree_support::question(&runtime);
        follows_the_theme(window, &question, "delete question", &mut problems);
        question.response(ResponseType::Cancel);
        assert!(problems.is_empty(), "{problems:#?}");
    });
}

fn right_click(key: &gtk::Widget) {
    let controllers = key.observe_controllers();
    let gesture = (0..controllers.n_items())
        .filter_map(|index| {
            controllers
                .item(index)?
                .downcast::<gtk::GestureClick>()
                .ok()
        })
        .find(|gesture| gesture.button() == 3)
        .expect("right-click gesture");
    gesture.emit_by_name::<()>("pressed", &[&1i32, &4.0f64, &4.0f64]);
}

fn key_menu(window: &ApplicationWindow) -> gtk::Popover {
    descendants_of::<gtk::Popover>(window.upcast_ref())
        .into_iter()
        .find(|popover| popover.has_css_class("key-context-menu") && popover.is_visible())
        .expect("the key's menu")
}

/// The badge's text, after opening its popover, and what that popover shows.
fn connection_details(window: &ApplicationWindow) -> (String, Vec<String>) {
    let status = header_label(window, "status");
    let badge = status
        .ancestor(Button::static_type())
        .and_downcast::<Button>()
        .expect("the badge is a button");
    badge.emit_clicked();
    let popover = descendants_of::<gtk::Popover>(badge.upcast_ref())
        .into_iter()
        .find(|popover| popover.has_css_class("connection-popover"))
        .expect("the connection popover");
    wait_for_frame(&popover);
    let words = shown_words(&popover);
    popover.popdown();
    (status.text().to_string(), words)
}

/// Wait for the badge to read `badge`, then expect the popover to show `sentence` and, below
/// it, a line holding `detail`.
fn expect_connection(pair: &Pair, badge: &str, sentence: &str, detail: &str) {
    let status = header_label(&pair.window, "status");
    let wanted = badge.to_owned();
    wait_until(&format!("the badge to read {badge}"), move || {
        status.text() == wanted
    });
    let (shown, words) = connection_details(&pair.window);
    assert_eq!(shown, badge);
    assert!(
        words.iter().any(|text| text == sentence),
        "{badge}: {words:?} lacks {sentence:?}"
    );
    assert!(
        words.iter().any(|text| text.contains(detail)),
        "{badge}: {words:?} lacks {detail:?}"
    );
}

#[test]
fn p005_p006_the_badge_says_the_state_and_opens_what_to_do_and_the_ids_or_reason() {
    run_gtk_test(|| {
        let Some(pair) = start_pair("parity-badge") else {
            return;
        };
        // What the badge and the popover's two lines were told, each time they changed.
        let status = header_label(&pair.window, "status");
        let detail = header_label(&pair.window, "connection-detail");
        let history = Rc::new(RefCell::new(Vec::new()));
        let (told, badge) = (history.clone(), status.clone());
        detail.connect_tooltip_text_notify(move |detail| {
            told.borrow_mut().push((
                badge.text().to_string(),
                detail.text().to_string(),
                detail.tooltip_text().unwrap_or_default().to_string(),
            ));
        });
        // Nothing plugged: the hub searches the empty bus.
        pair.settle();
        expect_connection(
            &pair,
            "Not connected",
            "No Stream Deck connected — plug one in",
            "Device not found",
        );
        // A deck another program holds: found, but it cannot be opened.
        let held = SimDevice::new(&PLUS);
        pair.bus.refuse_open("/dev/hidraw9");
        pair.bus.plug("/dev/hidraw9", &held);
        expect_connection(
            &pair,
            "Unavailable",
            "Stream Deck found but unavailable — hover for details",
            "USB device VID 0FD9 / PID 0084, 00C6",
        );
        pair.bus.unplug("/dev/hidraw9");
        pair.bus.plug(PLUS_PATH, &SimDevice::new(&PLUS));
        expect_connection(
            &pair,
            "Connected",
            "Stream Deck + connected — keys, dials and touch strip are live",
            "USB device VID 0FD9 / PID 0084 · HID input and artwork active",
        );
        // Unplugged: the hub says the deck went away, then searches again, as in v2.1.0.
        history.borrow_mut().clear();
        pair.bus.unplug(PLUS_PATH);
        expect_connection(
            &pair,
            "Not connected",
            "No Stream Deck connected — plug one in",
            "Device not found",
        );
        assert!(
            history.borrow().iter().any(|(badge, text, hint)| {
                badge == "Disconnected"
                    && text == "Stream Deck + disconnected — plug it back in"
                    && hint.ends_with("USB device VID 0FD9 / PID 0084")
            }),
            "{:?}",
            history.borrow()
        );
        // The hub has nothing new to say now, so the disconnected state stays to be opened.
        pair.settle();
        pair.events
            .send(MonitorEvent::Connection(ConnectionState::Disconnected {
                device: DeviceId::from_path(PLUS_PATH),
                model: &PLUS,
                reason: "cable pulled".into(),
            }))
            .unwrap();
        expect_connection(
            &pair,
            "Disconnected",
            "Stream Deck + disconnected — plug it back in",
            "cable pulled",
        );
    });
}

#[test]
fn p012_choosing_a_model_in_the_footer_shows_it_and_says_switched_to() {
    run_gtk_test(|| {
        let Some(pair) = start_pair("parity-switched") else {
            return;
        };
        let (_plus, _xl) = pair.plug_both();
        let selector = pair.registry.selector();
        assert!(
            selector.dropdown.is_mapped(),
            "the footer offers the choice"
        );
        let index = (0..selector.names.n_items())
            .find(|&index| selector.names.string(index).as_deref() == Some("Stream Deck + XL"))
            .expect("the + XL is listed");
        let toast = pair.registry.toast();
        assert_ne!(toast.label.text(), "Switched to Stream Deck + XL.");
        selector.dropdown.set_selected(index);
        assert_eq!(pair.registry.model().id, "plus-xl");
        assert_eq!(toast.label.text(), "Switched to Stream Deck + XL.");
        assert!(toast.root.reveals_child(), "the message is shown");
        assert_eq!(
            header_label(&pair.window, "hardware-brand").text(),
            "STREAM DECK + XL"
        );
    });
}

#[test]
fn p014_the_deck_names_the_shown_model_in_capitals_for_every_model() {
    run_gtk_test(|| {
        let Some(harness) = start("parity-brand", |_| {}) else {
            return;
        };
        let expected = BTreeMap::from([
            ("plus", "STREAM DECK +"),
            ("plus-xl", "STREAM DECK + XL"),
            ("classic", "STREAM DECK CLASSIC"),
            ("virtual-classic", "VIRTUAL DECK"),
            ("xl", "STREAM DECK XL"),
            ("neo", "STREAM DECK NEO"),
            ("mini", "STREAM DECK MINI"),
        ]);
        let mut seen = BTreeSet::new();
        for model in DeviceModel::connectable() {
            harness.show_model(model);
            let brand = header_label(&harness.window, "hardware-brand");
            wait_for_frame(&harness.window);
            assert!(brand.is_mapped(), "{}", model.id);
            assert_eq!(brand.text(), expected[model.id], "{}", model.id);
            seen.insert(model.id);
        }
        assert_eq!(seen, expected.keys().copied().collect());
    });
}

/// Base with a second page, and Studio; `active` chooses what was left on screen.
fn leave_on(root: &Path, second_page: bool) {
    let mut layers = LayerStore::open_at(root).unwrap();
    layers.create("Studio").unwrap();
    let mut organization = Organization::open_at(root, &layers).unwrap();
    organization
        .create_named_page(&mut layers, "Second")
        .unwrap();
    if !second_page {
        assert!(layers.select("Studio"));
    }
    organization.persist().unwrap();
    layers.persist().unwrap();
    assert_ne!(LayerStore::open_at(root).unwrap().active(), "Base");
}

#[test]
fn p017_every_start_opens_on_the_first_page_of_base() {
    run_gtk_test(|| {
        for second_page in [true, false] {
            let Some(harness) = start("parity-start", move |roots| {
                leave_on(&roots.data_dir, second_page);
            }) else {
                return;
            };
            let runtime = harness.session.runtime();
            assert_eq!(runtime.layers().borrow().active(), "Base");
            assert_eq!(tree_support::crumbs(&runtime), ["Base", "Page 1"]);
            assert_eq!(tree_support::page_position(&runtime), "Page 1 of 2");
            assert_eq!(tree_support::active_rows(&runtime), ["Page 1"]);
        }
    });
}

#[test]
fn p018_a_new_profile_past_the_sixty_four_limit_is_refused_with_the_reason() {
    run_gtk_test(|| {
        let Some(f) = fixture("parity-limit", |store| {
            while store.layers().len() < 63 {
                let name = format!("Profile {}", store.layers().len());
                store.create(&name).unwrap();
            }
        }) else {
            return;
        };
        let runtime = &f.widgets.feature_runtime;
        let create = |name: &str| {
            tree_support::run_new(runtime, "New profile…");
            let form = runtime.new_profile_form().popover().clone();
            tree_support::entries(&form)[0].set_text(name);
            tree_support::primary(&form).emit_clicked();
            form
        };
        // The 64th is the last one that fits.
        let form = create("Last one");
        assert!(!form.is_visible(), "{:?}", tree_support::errors(&form));
        assert_eq!(active(&f), "Last one");
        assert_eq!(f.layers.borrow().layers().len(), 64);
        let before = f.layers.borrow().names();
        let form = create("One too many");
        assert!(form.is_visible(), "the form stays with the reason");
        assert_eq!(
            tree_support::errors(&form),
            ["Profile limit reached. Delete a profile to create another."]
        );
        assert_eq!(f.layers.borrow().names(), before);
        assert_eq!(active(&f), "Last one");
    });
}

/// Store the rule of Studio through its row menu's form.
fn save_rule(runtime: &FeatureRuntime, application: &str, returns: bool) {
    tree_support::run(runtime, "Studio", "Automatic switching…");
    let form = runtime.rule_form().popover().clone();
    tree_support::entries(&form)[0].set_text(application);
    let check = descendants_of::<gtk::CheckButton>(form.upcast_ref()).remove(0);
    if !application.is_empty() {
        check.set_active(returns);
    }
    let save = tree_support::primary(&form);
    assert!(save.is_sensitive(), "there is a change to save");
    save.emit_clicked();
    form.popdown();
}

fn focused(class: &str, executable: Option<&str>) -> FocusedApplication {
    FocusedApplication {
        window_class: class.into(),
        executable: executable.map(str::to_owned),
    }
}

#[test]
fn p021_p022_the_rule_form_sets_and_clears_the_application_and_its_return() {
    run_gtk_test(|| {
        let Some(f) = fixture("parity-rule", |store| {
            store.create("Mixer").unwrap();
        }) else {
            return;
        };
        let runtime = &f.widgets.feature_runtime;
        let rule = || {
            let organization = runtime.organization_snapshot();
            (
                organization
                    .profile_application("Studio")
                    .map(str::to_owned),
                organization.profile_returns_to_previous("Studio"),
            )
        };
        let focus = |application: FocusedApplication| {
            runtime.focus_changed(Ok(Some(application)));
            active(&f)
        };
        // By window class, giving the screen back to where the user was.
        save_rule(runtime, "kitty", true);
        assert_eq!(rule(), (Some("kitty".into()), true));
        assert_eq!(tree_support::row_detail(runtime, "Studio"), "Auto · kitty");
        tree_support::choose_profile(runtime, "Mixer");
        assert_eq!(focus(focused("kitty", None)), "Studio");
        assert_eq!(focus(focused("other", None)), "Mixer");
        // By executable, and without the return: leaving goes to Base.
        save_rule(runtime, "obs", false);
        assert_eq!(rule(), (Some("obs".into()), false));
        tree_support::choose_profile(runtime, "Mixer");
        assert_eq!(
            focus(focused("com.obsproject.Studio", Some("obs"))),
            "Studio"
        );
        assert_eq!(focus(focused("another", None)), "Base");
        // Cleared: the application selects nothing any more.
        save_rule(runtime, "", false);
        assert_eq!(rule(), (None, false));
        assert!(!tree_support::row_detail(runtime, "Studio").contains("Auto"));
        tree_support::choose_profile(runtime, "Mixer");
        assert_eq!(
            focus(focused("com.obsproject.Studio", Some("obs"))),
            "Mixer"
        );
    });
}

#[test]
fn p024_the_automatic_switching_help_opens_on_hover_and_on_keyboard_focus() {
    run_gtk_test(|| {
        let Some(f) = fixture("parity-help", |_| {}) else {
            return;
        };
        let runtime = &f.widgets.feature_runtime;
        tree_support::run(runtime, "Studio", "Automatic switching…");
        let form = runtime.rule_form().popover().clone();
        let help = descendants_of::<gtk::MenuButton>(form.upcast_ref())
            .into_iter()
            .find(|button| button.has_css_class("field-help"))
            .expect("the help button");
        wait_for_frame(&form);
        assert!(help.is_mapped(), "the help button shows");
        let panel = help.popover().unwrap();
        assert!(
            !panel.is_mapped(),
            "opening the form does not open the help"
        );
        let controllers = help.observe_controllers();
        let motion = (0..controllers.n_items())
            .find_map(|index| {
                controllers
                    .item(index)?
                    .downcast::<gtk::EventControllerMotion>()
                    .ok()
            })
            .expect("hover");
        let opened = |how: &str| {
            wait_for_frame(&panel);
            assert!(panel.is_mapped(), "{how} opens the help");
            let words = shown_words(&panel);
            assert!(
                words.iter().any(|text| text
                    .starts_with("Enter a window class or executable, such as kitty or firefox.")),
                "{words:?}"
            );
        };
        motion.emit_by_name::<()>("enter", &[&2.0f64, &2.0f64]);
        opened("hover");
        motion.emit_by_name::<()>("leave", &[]);
        assert!(!panel.is_visible());
        // The keyboard reaches the button, as Tab does.
        f.window.set_focus_visible(true);
        assert!(help.grab_focus(), "the button takes the keyboard");
        opened("keyboard focus");
        assert!(tree_support::entries(&form)[0].grab_focus());
        assert!(!panel.is_visible(), "leaving the button closes the help");
    });
}

/// Records the chords an executed action would type; nothing reaches the machine.
#[derive(Default)]
struct Typed(Rc<RefCell<Vec<sdeck_plus::keyboard::Chord>>>);

impl sdeck_plus::layers::KeyboardSender for Typed {
    fn send(&mut self, chord: &sdeck_plus::keyboard::Chord) -> std::io::Result<()> {
        self.0.borrow_mut().push(chord.clone());
        Ok(())
    }
}

struct StartsNothing;

impl sdeck_plus::layers::ProcessRunner for StartsNothing {
    fn run(&mut self, argv: &[String]) -> std::io::Result<()> {
        panic!("a key binding starts no process: {argv:?}")
    }
}

#[test]
fn p085_a_legacy_press_key_binding_shows_as_a_shortcut_and_still_runs() {
    run_gtk_test(|| {
        // Key 1 holds the old "press key" row, `key:return`.
        let config =
            "streamdeck-layers-v1\nlayer\t42617365\nbinding\t42617365\tk:1\tkey:72657475726e\n";
        let mut written = PathBuf::new();
        let Some(f) = model_fixture("parity-legacy", &PLUS, |store, _| {
            let root = store.root().to_owned();
            written = root.join("layers.conf");
            std::fs::write(&written, config).unwrap();
            *store = LayerStore::open_at(root).unwrap();
        }) else {
            return;
        };
        let ui = &f.widgets.binding_ui;
        click_control(&f, ControlRef::Key(1));
        assert_eq!(card_name(&f).as_deref(), Some("Shortcut"));
        assert!(ui.text_entry.is_mapped());
        assert_eq!(ui.text_entry.text(), "return");
        assert!(ui.shortcut_modifiers().is_empty(), "no modifiers");
        ui.autosave.flush();
        let requests = f.requests.as_ref().unwrap();
        assert!(
            !requests
                .try_iter()
                .any(|command| matches!(command, LayerCommand::SaveBinding(..))),
            "looking at it saves nothing"
        );
        assert_eq!(std::fs::read_to_string(&written).unwrap(), config);
        for pressed in [true, false] {
            f.widgets
                .feature_runtime
                .execute_input(&protocol::Event::Key { index: 0, pressed });
        }
        let ran: Vec<_> = requests
            .try_iter()
            .filter_map(|command| match command {
                LayerCommand::Execute { action, .. } => Some(action),
                _ => None,
            })
            .collect();
        assert_eq!(
            ran,
            [Action::KeyPress {
                key: "return".into()
            }]
        );
        let typed = Typed::default();
        let chords = typed.0.clone();
        let mut executor = sdeck_plus::layers::ActionExecutor::new(StartsNothing, typed);
        run_layer_action(&mut executor, None, "parity", &ran[0]).unwrap();
        assert_eq!(
            *chords.borrow(),
            [sdeck_plus::keyboard::parse_chord(&[], "ENTER").unwrap()]
        );
    });
}

/// An OBS that answers the three questions of a connection test.
fn fake_obs() -> (String, thread::JoinHandle<Vec<String>>) {
    use tungstenite::Message;
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("ws://{}", listener.local_addr().unwrap());
    let server = thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut socket = tungstenite::accept(stream).unwrap();
        let hello = serde_json::json!({"op":0,"d":{"rpcVersion":1}});
        socket
            .send(Message::Text(hello.to_string().into()))
            .unwrap();
        let mut asked = Vec::new();
        while let Ok(message) = socket.read() {
            let Message::Text(text) = message else {
                continue;
            };
            let frame: serde_json::Value = serde_json::from_str(&text).unwrap();
            let answer = if frame["op"] == 1 {
                serde_json::json!({"op":2,"d":{"negotiatedRpcVersion":1}})
            } else {
                let kind = frame["d"]["requestType"].as_str().unwrap().to_owned();
                asked.push(kind.clone());
                let data = match kind.as_str() {
                    "GetSceneList" => serde_json::json!({
                        "currentProgramSceneName":"Camera","scenes":[{"sceneName":"Camera"}]}),
                    "GetRecordStatus" => serde_json::json!({"outputActive":true}),
                    _ => serde_json::json!({"outputActive":false}),
                };
                serde_json::json!({"op":7,"d":{
                    "requestType":kind,"requestId":frame["d"]["requestId"],
                    "requestStatus":{"result":true,"code":100},"responseData":data}})
            };
            if socket
                .send(Message::Text(answer.to_string().into()))
                .is_err()
            {
                break;
            }
        }
        asked
    });
    (endpoint, server)
}

#[test]
fn p132_test_connection_says_scene_recording_and_streaming_or_the_error() {
    run_gtk_test(|| {
        let Some(harness) = start("parity-obs", |_| {}) else {
            return;
        };
        let runtime = harness.session.runtime();
        let row = descendants_of::<Button>(&runtime.sidebar_root().unwrap())
            .into_iter()
            .find(|button| button.has_css_class("sidebar-obs"))
            .unwrap();
        row.emit_clicked();
        let form = runtime.obs_form().popover().clone();
        assert!(form.is_visible());
        let test = descendants_of::<Button>(form.upcast_ref())
            .into_iter()
            .find(|button| button.tooltip_text().as_deref() == Some("Test connection"))
            .unwrap();
        let says = |start: &'static str| {
            let form = form.clone();
            wait_until(start, move || {
                shown_words(&form)
                    .iter()
                    .any(|text| text.starts_with(start))
            });
        };
        let (endpoint, server) = fake_obs();
        tree_support::entries(&form)[0].set_text(&endpoint);
        test.emit_clicked();
        says("OBS connected \u{b7} Scene: Camera \u{b7} Recording: on \u{b7} Streaming: off");
        assert_eq!(
            server.join().unwrap(),
            ["GetSceneList", "GetRecordStatus", "GetStreamStatus"]
        );
        // Nothing listens there any more.
        tree_support::entries(&form)[0].set_text(&endpoint);
        test.emit_clicked();
        says("OBS connection failed: ");
        assert!(
            !harness.roots.data_dir.join("obs.json").exists(),
            "testing saves nothing"
        );
    });
}

/// The plugin form's notice, as it shows on screen.
fn shown_notice(f: &ModelFixture) -> String {
    let editor = &f.widgets.binding_ui.plugin_editor;
    let notice = editor.notice();
    assert!(
        shown_words(&**editor).contains(&notice),
        "{notice:?} is not on screen"
    );
    notice
}

#[test]
fn p138_a_binding_of_a_missing_or_changed_plugin_is_kept_and_explained_on_screen() {
    run_gtk_test(|| {
        let settings = serde_json::json!({"channel": "a", "level": 200, "loud": false});
        let settings = settings.as_object().unwrap().clone();
        let ghost = Action::Feature(FeatureAction::Plugin(PluginBinding::new(
            "ghost",
            "wave",
            settings.clone(),
        )));
        let changed = Action::Feature(FeatureAction::Plugin(PluginBinding::new(
            "demo", "send", settings,
        )));
        let Some(f) = model_fixture("parity-plugin", &PLUS, |store, _| {
            store
                .bind("Base", Trigger::KeyPress(3), ghost.clone())
                .unwrap();
            store
                .bind("Base", Trigger::KeyPress(4), changed.clone())
                .unwrap();
        }) else {
            return;
        };
        let root = PluginRoot::new("parity");
        let manifest = root.0.join("demo/manifest.json");
        let original = std::fs::read_to_string(&manifest).unwrap();
        // The stored level is above what the plugin now takes.
        std::fs::write(&manifest, original.replace("\"max\":255", "\"max\":50")).unwrap();
        f.widgets.binding_ui.plugins.load(root.0.clone());
        click_control(&f, ControlRef::Key(3));
        open_step(&f, "What it does");
        wait_for_frame(&f.window);
        let notice = shown_notice(&f);
        assert!(notice.contains("not installed"), "{notice}");
        click_control(&f, ControlRef::Key(4));
        wait_for_frame(&f.window);
        assert!(!shown_notice(&f).is_empty());
        f.widgets.binding_ui.autosave.flush();
        let store = f.layers.borrow();
        assert_eq!(store.binding("Base", &Trigger::KeyPress(3)), Some(ghost));
        assert_eq!(store.binding("Base", &Trigger::KeyPress(4)), Some(changed));
        assert!(!root.ran(), "looking at a binding runs no plugin");
    });
}

/// The file chooser on screen, when one is.
fn open_chooser() -> Option<gtk::FileChooserDialog> {
    gtk::Window::list_toplevels()
        .into_iter()
        .filter_map(|window| window.downcast::<gtk::FileChooserDialog>().ok())
        .find(|chooser| chooser.is_visible())
}

const CHOOSER_CHILD: &str = "SDECK_PARITY_CHOOSER_CHILD";

/// "Image…" for the Neo's window picture, then a file picked in the chooser it opens.
fn choose_the_window_picture() {
    let Some(f) = model_fixture("parity-window-picture", &NEO, |store, _| {
        store.create("Studio").unwrap();
    }) else {
        return;
    };
    click_control(&f, ControlRef::Window);
    open_step(&f, "How it looks");
    wait_for_frame(&f.window);
    shown_button(&f.widgets.root, "Image…").emit_clicked();
    for _ in 0..5 {
        wait_for_frame(&f.window);
    }
    let chooser = open_chooser().expect("Image… opens a file chooser");
    let source = picture_file("parity-window", 0xff0000ff);
    chooser
        .set_file(&gtk::gio::File::for_path(&source))
        .unwrap();
    wait_until("the file to be chosen", {
        let chooser = chooser.clone();
        move || chooser.file().is_some()
    });
    chooser.response(ResponseType::Accept);
    let images = f.artwork.store.borrow();
    let images = images.as_ref().unwrap();
    assert!(images.assigned_path_in_layer("Base", WINDOW).is_some());
    assert!(images.assigned_path_in_layer("Studio", WINDOW).is_none());
    let _ = std::fs::remove_file(source);
}

#[test]
fn p174_image_opens_a_chooser_whose_picture_becomes_the_pages_window_picture() {
    if !has_display() {
        return;
    }
    if std::env::var_os(CHOOSER_CHILD).is_some() {
        run_gtk_test(choose_the_window_picture);
        return;
    }
    // GTK's own chooser, never a desktop portal's: the test can see it, and nothing opens on
    // the desktop of whoever runs it, whose settings and recent files stay as they are. GTK
    // reads these as it starts, hence a child process.
    let own = scratch("parity-chooser");
    let test = std::thread::current().name().unwrap().to_owned();
    let folders = own.clone();
    let status = super::harness::holding_the_display(move || {
        let own = folders;
        std::process::Command::new(std::env::current_exe().unwrap())
            .args([test.as_str(), "--exact", "--nocapture", "--test-threads=1"])
            .env(CHOOSER_CHILD, "1")
            .env("GDK_DEBUG", "no-portals")
            .env("GSETTINGS_BACKEND", "memory")
            .env("XDG_CONFIG_HOME", own.join("config"))
            .env("XDG_DATA_HOME", own.join("data"))
            .status()
            .unwrap()
    });
    let _ = std::fs::remove_dir_all(own);
    assert!(status.success(), "the chooser's process failed: {status}");
}

#[test]
fn p175_clear_removes_the_pages_window_picture() {
    run_gtk_test(|| {
        let source = picture_file("parity-clear", 0x0000ffff);
        let Some(f) = model_fixture("parity-window-clear", &NEO, |store, images| {
            store.create("Studio").unwrap();
            images.assign_in_layer("Base", WINDOW, &source).unwrap();
            images.assign_in_layer("Studio", WINDOW, &source).unwrap();
        }) else {
            return;
        };
        let _ = std::fs::remove_file(&source);
        f.artwork.refresh(true);
        click_control(&f, ControlRef::Window);
        open_step(&f, "How it looks");
        wait_for_frame(&f.window);
        let shows = || {
            f.artwork
                .pictures
                .borrow()
                .iter()
                .any(|(target, picture)| *target == WINDOW && picture.get_visible())
        };
        assert!(shows(), "the preview shows the picture");
        while f.hardware.try_recv().is_ok() {}
        shown_button(&f.widgets.root, "Clear").emit_clicked();
        {
            let images = f.artwork.store.borrow();
            let images = images.as_ref().unwrap();
            assert!(images.assigned_path_in_layer("Base", WINDOW).is_none());
            assert!(images.assigned_path_in_layer("Studio", WINDOW).is_some());
        }
        assert!(!shows(), "the preview's window is empty");
        let cleared = f.hardware.try_iter().any(|command| match command {
            ArtworkCommand::Clear { target } => target == WINDOW,
            ArtworkCommand::Replace(list) => list
                .iter()
                .any(|item| matches!(item, ArtworkCommand::Clear { target: WINDOW })),
            _ => false,
        });
        assert!(cleared, "the device's window is cleared");
    });
}

/// What a dial holds.
fn dial_bindings(f: &ModelFixture, dial: u8) -> BTreeMap<Trigger, Action> {
    f.layers.borrow().layers()["Base"]
        .bindings
        .iter()
        .filter(|(trigger, _)| {
            matches!(trigger,
                Trigger::EncoderPress(number)
                | Trigger::EncoderClockwise(number)
                | Trigger::EncoderCounterClockwise(number)
                | Trigger::Rotation(number, _) if *number == dial)
        })
        .map(|(trigger, action)| (trigger.clone(), action.clone()))
        .collect()
}

/// Each preset's press, right turn and left turn, as v2.1.0 stored them. A preset without a
/// press leaves the dial's own.
fn preset_events() -> [(&'static str, Option<Action>, Action, Action); 6] {
    let desktop = |action| Action::Feature(FeatureAction::Desktop(action));
    let media = |command| desktop(DesktopAction::Media(command));
    let brightness =
        |step| Action::Feature(FeatureAction::Device(DeviceAction::AdjustBrightness(step)));
    let scroll = |direction| {
        desktop(DesktopAction::MouseScroll {
            direction,
            ticks: 1,
        })
    };
    let volume = |direction| {
        desktop(DesktopAction::InputVolumeStep {
            direction,
            percent: DEFAULT_VOLUME_STEP,
        })
    };
    let page = |action| Action::Feature(FeatureAction::Navigation(action));
    [
        (
            "Volume",
            Some(media(MediaCommand::Mute)),
            media(MediaCommand::VolumeUp),
            media(MediaCommand::VolumeDown),
        ),
        (
            "Microphone",
            Some(desktop(DesktopAction::ToggleInputMute)),
            volume(VolumeDirection::Up),
            volume(VolumeDirection::Down),
        ),
        ("Brightness", None, brightness(10), brightness(-10)),
        (
            "Tracks",
            Some(media(MediaCommand::PlayPause)),
            media(MediaCommand::Next),
            media(MediaCommand::Previous),
        ),
        (
            "Scroll",
            None,
            scroll(ScrollDirection::Down),
            scroll(ScrollDirection::Up),
        ),
        (
            "Pages",
            None,
            page(NavigationAction::NextPage),
            page(NavigationAction::PreviousPage),
        ),
    ]
}

#[test]
fn p151_to_p156_each_dial_preset_stores_exactly_its_events() {
    run_gtk_test(|| {
        for model in [&PLUS, &PLUS_XL] {
            for (name, press, right, left) in preset_events() {
                let kept = |text: &str| Action::Emit(text.into());
                let Some(f) = model_fixture("parity-preset", model, |store, _| {
                    for (trigger, action) in [
                        (Trigger::EncoderPress(2), kept("press")),
                        (Trigger::Rotation(2, 3), kept("exact ticks")),
                        (Trigger::EncoderClockwise(1), kept("first dial")),
                    ] {
                        store.bind("Base", trigger, action).unwrap();
                    }
                }) else {
                    return;
                };
                click_control(&f, ControlRef::Dial(2));
                open_step(&f, "What it does");
                wait_for_frame(&f.window);
                if !one(&f, "action-picker").is_mapped() {
                    one(&f, "action-card-change")
                        .downcast::<Button>()
                        .unwrap()
                        .emit_clicked();
                }
                choose(&f, name);
                commit_edits(&f.widgets.binding_ui);
                let expected = BTreeMap::from([
                    (
                        Trigger::EncoderPress(2),
                        press.unwrap_or_else(|| kept("press")),
                    ),
                    (Trigger::EncoderClockwise(2), right),
                    (Trigger::EncoderCounterClockwise(2), left),
                    (Trigger::Rotation(2, 3), kept("exact ticks")),
                ]);
                let context = format!("{}: {name}", model.id);
                assert_eq!(dial_bindings(&f, 2), expected, "{context}");
                assert_eq!(
                    dial_bindings(&f, 1),
                    BTreeMap::from([(Trigger::EncoderClockwise(1), kept("first dial"))]),
                    "{context}"
                );
                let saved = last_save(f.requests.as_ref().unwrap()).expect("saved");
                assert_eq!(
                    saved.layers()["Base"].bindings,
                    f.layers.borrow().layers()["Base"].bindings,
                    "{context}"
                );
            }
        }
    });
}

/// Classes only the v2.1.0 window had: its Action library and Inspector columns, the
/// Dials/Binding tabs, the profile bar, the page bar with its folder popover, and the header's
/// model selector.
const OLD_CLASSES: [&str; 14] = [
    "action-catalog",
    "settings-sidebar",
    "editor-card",
    "settings-scroll",
    "inspector-actions",
    "inspector-selection",
    "sidebar-tabs",
    "library-scroll",
    "profile-tabs",
    "navigation-card",
    "profile-row",
    "page-folder-menu",
    "page-edits",
    "model-selector",
];

const OLD_WORDS: [&str; 11] = [
    "Action library",
    "Inspector",
    "Dials",
    "Binding",
    "PROFILES",
    "Appearance",
    "Save binding",
    "Save text",
    "Profile to edit",
    "Folders",
    "Page folders",
];

/// The old window's page-bar and save buttons, by caption or tooltip.
const OLD_BUTTONS: [&str; 5] = [
    "Save binding",
    "New page",
    "Rename page",
    "Delete page",
    "Page folders",
];

/// What of the v2.1.0 window is on screen below `window`.
fn old_pieces(window: &ApplicationWindow) -> Vec<String> {
    let mut found = Vec::new();
    for widget in everything(window.upcast_ref()) {
        if !widget.is_mapped() {
            continue;
        }
        for class in OLD_CLASSES {
            if widget.has_css_class(class) {
                found.push(format!(".{class}"));
            }
        }
        if widget.is::<gtk::Notebook>() || widget.is::<gtk::StackSwitcher>() {
            found.push(widget.type_().name().to_owned());
        }
        let in_popover = widget.ancestor(gtk::Popover::static_type()).is_some();
        if let Some(label) = widget.downcast_ref::<Label>() {
            let text = label.text();
            if OLD_WORDS.contains(&text.as_str()) {
                found.push(format!("label {text:?}"));
            }
            // The button text form lives in the step panel, not in a popover.
            if text == "Button text" && in_popover {
                found.push("button text popover".into());
            }
        }
        if let Some(button) = widget.downcast_ref::<Button>() {
            for name in [button_caption(button), button.tooltip_text()]
                .into_iter()
                .flatten()
            {
                if OLD_BUTTONS.contains(&name.as_str()) {
                    found.push(format!("button {name:?}"));
                }
            }
        }
    }
    let header = with_class(window.upcast_ref(), "studio-header").remove(0);
    for widget in everything(&header) {
        let current = widget
            .downcast_ref::<Label>()
            .is_some_and(|label| label.text() == "Current");
        if widget.is_mapped() && (widget.is::<gtk::DropDown>() || current) {
            found.push("header selector".into());
        }
    }
    found
}

/// Visit one control of each kind the shown deck has, with every step it offers and the key's
/// menu, and note what of the old window shows. Returns the kinds visited.
fn visit_window(
    window: &ApplicationWindow,
    runtime: &FeatureRuntime,
    found: &mut BTreeSet<String>,
    context: &str,
) -> BTreeSet<&'static str> {
    let preview = runtime.preview().expect("the shown preview");
    wait_for_frame(window);
    let mut note = |place: &str| {
        for piece in old_pieces(window) {
            found.insert(format!("{context} {place}: {piece}"));
        }
    };
    note("as opened");
    let mut visited = BTreeSet::new();
    for control in controls_of(preview.widget().upcast_ref()) {
        let kind = kind_of(&control);
        if !visited.insert(kind) {
            continue;
        }
        control.emit_clicked();
        wait_for_frame(window);
        note(kind);
        for step in ["What it does", "How it looks", "When it runs"] {
            if open_step_in(window.upcast_ref(), step) {
                note(&format!("{kind}, {step}"));
            }
        }
        if kind == "key" {
            right_click(control.upcast_ref());
            let menu = key_menu(window);
            wait_for_frame(&menu);
            note("key menu");
            let entry = descendants_of::<Button>(menu.upcast_ref()).remove(0);
            entry.emit_clicked();
            for _ in 0..3 {
                wait_for_frame(window);
            }
            note("button text from the key menu");
        }
    }
    let step_panel = with_class(window.upcast_ref(), "step-panel");
    assert!(
        step_panel.iter().any(|panel| panel.is_mapped()),
        "{context}"
    );
    let tree = with_class(window.upcast_ref(), "sidebar-tree");
    assert!(tree.iter().any(|tree| tree.is_mapped()), "{context}");
    visited
}

#[test]
fn s6_no_piece_of_the_old_window_is_shown_for_any_model_with_one_or_two_devices() {
    run_gtk_test(|| {
        let mut found = BTreeSet::new();
        for model in DeviceModel::supported() {
            let Some(pair) = start_pair("parity-old") else {
                return;
            };
            pair.bus.plug(PLUS_PATH, &SimDevice::new(model));
            pair.wait_devices(1);
            let shown = pair.registry.clone();
            wait_until(model.name, move || shown.model() == model);
            let one_device = format!("{} alone", model.id);
            let kinds = visit_window(&pair.window, &pair.runtime(model), &mut found, &one_device);
            assert!(!kinds.is_empty(), "{one_device}");
            let other = if model == &PLUS { &PLUS_XL } else { &PLUS };
            pair.bus.plug(XL_PATH, &SimDevice::new(other));
            pair.wait_devices(2);
            pair.settle();
            let selector = pair.registry.selector();
            assert!(selector.dropdown.is_visible());
            let index = (0..selector.names.n_items())
                .find(|&index| selector.names.string(index).as_deref() == Some(model.name))
                .expect("the model is listed");
            selector.dropdown.set_selected(index);
            assert_eq!(pair.registry.model(), model);
            let two = format!("{} with {}", model.id, other.id);
            assert_eq!(
                visit_window(&pair.window, &pair.runtime(model), &mut found, &two),
                kinds
            );
        }
        // The Virtual Deck has no USB device: its connection is reported as the hub does.
        let Some(harness) = start("parity-old-virtual", |_| {}) else {
            return;
        };
        let deck = &sdeck_plus::device_model::VIRTUAL_CLASSIC;
        harness.show_model(deck);
        let runtime = harness.session.runtime();
        visit_window(&harness.window, &runtime, &mut found, "virtual alone");
        harness
            .events
            .send(MonitorEvent::Connection(ConnectionState::Connected {
                device: DeviceId::from_path("second"),
                model: &PLUS,
            }))
            .unwrap();
        let session = harness.session.clone();
        wait_until("two devices", move || session.device_count() == 2);
        assert!(harness.session.selector().dropdown.is_visible());
        let runtime = harness.session.runtime();
        visit_window(&harness.window, &runtime, &mut found, "virtual with plus");
        assert!(found.is_empty(), "{found:#?}");
    });
}
