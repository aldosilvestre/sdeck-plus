//! Explicitly opted-in native documentation captures. No action worker or device is started:
//! the queued saves of the editor are answered here, and nothing is ever run.
use super::tree_support;
use super::*;
use sdeck_plus::{
    button_text::ButtonText,
    desktop_actions::{DesktopAction, MediaCommand, VolumeDirection},
    device_control::DeviceAction,
    device_model::{DeviceModel, PLUS, PLUS_XL},
    event_api::DeviceId,
    features::FeatureAction,
    obs::ObsAction,
    preview_layout::ControlRef,
};
use std::path::{Path, PathBuf};

/// The sound the missing-file capture names. The path is illustrative and must not exist.
const MISSING_SOUND: &str = "/home/alex/Music/airhorn.mp3";
/// The file the import confirmation names. It is never read: the question is cancelled.
const IMPORT_FILE: &str = "/home/alex/Backups/stream-deck.sdeck-plus.json";

fn descendants<T: IsA<gtk::Widget> + glib::object::IsClass>(widget: &gtk::Widget) -> Vec<T> {
    let mut found = Vec::new();
    if let Ok(value) = widget.clone().downcast::<T>() {
        found.push(value);
    }
    let mut child = widget.first_child();
    while let Some(widget) = child {
        found.extend(descendants::<T>(&widget));
        child = widget.next_sibling();
    }
    found
}

/// The first shown widget of the window with `class`.
fn classed(widgets: &MonitorWidgets, class: &str) -> gtk::Widget {
    descendants::<gtk::Widget>(widgets.root.upcast_ref())
        .into_iter()
        .find(|widget| widget.has_css_class(class) && widget.is_mapped())
        .unwrap_or_else(|| panic!("no .{class}"))
}

/// Opens the step titled `title` of the selected control.
fn open_step(widgets: &MonitorWidgets, title: &str) {
    let header = descendants::<Button>(widgets.root.upcast_ref())
        .into_iter()
        .filter(|button| button.has_css_class("step-header") && button.is_mapped())
        .find(|button| {
            descendants::<Label>(button.upcast_ref())
                .iter()
                .any(|label| label.text() == title)
        })
        .unwrap_or_else(|| panic!("no step {title}"));
    if !header
        .parent()
        .expect("the step")
        .has_css_class("step-open")
    {
        header.emit_clicked();
    }
    wait_for_frame(&widgets.root);
}

/// Scrolls the step panel to its end (`true`) or its start.
fn scroll_steps(widgets: &MonitorWidgets, end: bool) {
    wait_for_frame(&widgets.root);
    let adjustment = classed(widgets, "step-scroll")
        .downcast::<gtk::ScrolledWindow>()
        .expect("the panel's scroller")
        .vadjustment();
    adjustment.set_value(if end {
        adjustment.upper() - adjustment.page_size()
    } else {
        0.0
    });
    wait_for_frame(&widgets.root);
}

/// Answers the queued saves as the layer worker would, and waits until the panel says so.
fn settle(widgets: &MonitorWidgets) {
    let runtime = widgets.feature_runtime.clone();
    let status = widgets.binding_ui.autosave.status().clone();
    super::harness::wait_within("the edit to save", Duration::from_secs(10), move || {
        while runtime.writes_pending() {
            runtime.binding_save_answered(Ok(()));
        }
        status.text() != "Saving…"
    });
    wait_for_frame(&widgets.root);
}

fn right_click(widget: &gtk::Widget) {
    let controllers = widget.observe_controllers();
    let gesture = (0..controllers.n_items())
        .filter_map(|index| {
            controllers
                .item(index)?
                .downcast::<gtk::GestureClick>()
                .ok()
        })
        .find(|gesture| gesture.button() == 3)
        .expect("right-click gesture");
    gesture.emit_by_name::<()>("pressed", &[&1i32, &30.0f64, &30.0f64]);
}

/// `widget` as GTK draws it, at its own painted size.
fn texture_of(widget: &gtk::Widget, name: &str) -> gtk::gdk::Texture {
    if !widget.is_mapped() {
        let main_loop = glib::MainLoop::new(None, false);
        let done = main_loop.clone();
        let signal = widget.connect_map(move |_| done.quit());
        let expired = Rc::new(Cell::new(false));
        let flag = expired.clone();
        let done = main_loop.clone();
        let timeout = glib::timeout_add_local_once(Duration::from_secs(5), move || {
            flag.set(true);
            done.quit();
        });
        main_loop.run();
        widget.disconnect(signal);
        if !expired.get() {
            timeout.remove();
        }
        assert!(widget.is_mapped(), "{name} did not map");
    }
    let window = widget.root().unwrap().downcast::<gtk::Window>().unwrap();
    // A profile switch rebuilds the catalog in an idle step: snapshot only once something is drawn.
    let mut node = None;
    for _ in 0..10 {
        wait_for_frame(widget);
        // At the paintable's own size: `width()` is the content box, so a padded widget (the
        // step panel, the sidebar) drawn into it would come out squeezed.
        let paintable = gtk::WidgetPaintable::new(Some(widget));
        let (width, height) = (paintable.intrinsic_width(), paintable.intrinsic_height());
        let snapshot = gtk::Snapshot::new();
        paintable.snapshot(&snapshot, f64::from(width), f64::from(height));
        node = snapshot.to_node();
        if node.is_some() {
            break;
        }
    }
    let node = node.expect("native GTK render node");
    let texture = window.renderer().unwrap().render_texture(&node, None);
    assert!(texture.width() > 0 && texture.height() > 0);
    texture
}

fn write_png(directory: &Path, texture: &gtk::gdk::Texture, name: &str) {
    texture
        .save_to_png(directory.join(format!("{name}.png")))
        .unwrap();
    eprintln!(
        "documentation screenshot: {name} ({}x{})",
        texture.width(),
        texture.height()
    );
}

pub(super) fn save(directory: &std::path::Path, widget: &gtk::Widget, name: &str) {
    let texture = texture_of(widget, name);
    write_png(directory, &texture, name);
}

pub(super) fn menu(directory: &std::path::Path, button: &gtk::MenuButton, name: &str) {
    let panel = button.popover().unwrap();
    panel.set_autohide(false);
    button.popup();
    save(directory, panel.upcast_ref(), name);
    button.popdown();
}

/// An open `popover` drawn where it stands over `base`, cut to the left `width` × `height`.
fn save_in_place(
    directory: &Path,
    base: &gtk::Widget,
    popover: &gtk::Popover,
    (width, height): (f32, f32),
    name: &str,
) {
    let under = texture_of(base, name);
    let over = texture_of(popover.upcast_ref(), name);
    let window = base.root().unwrap().downcast::<gtk::Window>().unwrap();
    let popup = popover
        .surface()
        .and_downcast::<gtk::gdk::Popup>()
        .expect("an open popover");
    let (window_x, window_y) = window.surface_transform();
    let (popup_x, popup_y) = popover.surface_transform();
    let origin = base
        .compute_bounds(&window)
        .expect("the base is in the window");
    let x = f64::from(popup.position_x()) + popup_x - window_x - f64::from(origin.x());
    let y = f64::from(popup.position_y()) + popup_y - window_y - f64::from(origin.y());
    let snapshot = gtk::Snapshot::new();
    let rect = |x: f32, y: f32, texture: &gtk::gdk::Texture| {
        gtk::graphene::Rect::new(x, y, texture.width() as f32, texture.height() as f32)
    };
    snapshot.append_texture(&under, &rect(0.0, 0.0, &under));
    snapshot.append_texture(&over, &rect(x as f32, y as f32, &over));
    let node = snapshot.to_node().expect("the composed node");
    let area = gtk::graphene::Rect::new(0.0, 0.0, width, height);
    let texture = window
        .renderer()
        .unwrap()
        .render_texture(&node, Some(&area));
    write_png(directory, &texture, name);
}

/// A diagonal shade of `color` with a soft light, so keys look like pictures.
fn picture(color: u32) -> gtk::gdk_pixbuf::Pixbuf {
    const SIZE: i32 = 120;
    let [red, green, blue, _] = color.to_be_bytes();
    let mut bytes = Vec::with_capacity((SIZE * SIZE * 3) as usize);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let shade = 1.3 - 0.6 * f64::from(x + y) / f64::from(2 * SIZE);
            let (dx, dy) = (f64::from(x - 34), f64::from(y - 26));
            let light = (1.0 - (dx * dx + dy * dy).sqrt() / 76.0).max(0.0) * 34.0;
            for channel in [red, green, blue] {
                bytes.push((f64::from(channel) * shade + light).clamp(0.0, 255.0) as u8);
            }
        }
    }
    gtk::gdk_pixbuf::Pixbuf::from_mut_slice(
        bytes,
        gtk::gdk_pixbuf::Colorspace::Rgb,
        false,
        8,
        SIZE,
        SIZE,
        SIZE * 3,
    )
}

fn media(command: MediaCommand) -> Action {
    Action::Feature(FeatureAction::Desktop(DesktopAction::Media(command)))
}

fn brightness(step: i8) -> Action {
    Action::Feature(FeatureAction::Device(DeviceAction::AdjustBrightness(step)))
}

fn microphone(direction: VolumeDirection) -> Action {
    Action::Feature(FeatureAction::Desktop(DesktopAction::InputVolumeStep {
        direction,
        percent: 5,
    }))
}

/// Two demo plugins on disk, one of them on, with a preset. Nothing ever runs them.
fn write_plugins(root: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let action = |id: &str, name: &str, controls: &[&str]| serde_json::json!({"id": id, "name": name, "controls": controls});
    for (id, name, actions, presets) in [
        (
            "desk-lights",
            "Desk Lights",
            vec![
                action("toggle", "Toggle desk lamp", &["key", "dial_press"]),
                action("warmer", "Warmer light", &["key", "dial_turn"]),
            ],
            serde_json::json!([{"id": "evening", "name": "Evening scene",
                "keys": [{"key": 1, "action": "toggle"}, {"key": 2, "action": "warmer"}]}]),
        ),
        (
            "meeting-tools",
            "Meeting Tools",
            vec![action("hand", "Raise hand", &["key"])],
            serde_json::json!([]),
        ),
    ] {
        let folder = root.join(id);
        std::fs::create_dir_all(&folder).unwrap();
        let manifest = serde_json::json!({
            "id": id, "version": "1.2.0", "protocol_version": 1, "name": name,
            "executable": "run", "actions": actions, "presets": presets
        });
        std::fs::write(folder.join("manifest.json"), manifest.to_string()).unwrap();
        std::fs::write(folder.join("run"), "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(folder.join("run"), std::fs::Permissions::from_mode(0o755))
            .unwrap();
    }
    sdeck_plus::plugins::PluginRegistry::open(root)
        .set_enabled("desk-lights", true)
        .unwrap();
}

/// Scratch roots for the parts of the window that are the app's, not a model's.
fn roots_under(root: &Path) -> feature_runtime::SessionRoots {
    feature_runtime::SessionRoots {
        data_dir: root.join("data/sdeck-plus"),
        preference: root.join("config/sdeck-plus/device.json"),
    }
}

/// The header as it reads with `model` plugged in.
fn show_connected(widgets: &MonitorWidgets, model: &'static DeviceModel) {
    show_connection_state(
        &widgets.status,
        &widgets.connection_detail,
        &ConnectionState::Connected {
            device: DeviceId::from_path("/dev/hidraw0"),
            model,
        },
        None,
    );
}

fn dropdown(directory: &std::path::Path, picker: &gtk::DropDown, name: &str) {
    let panel = descendants::<gtk::Popover>(picker.upcast_ref())
        .into_iter()
        .next()
        .expect("production dropdown popup");
    assert!(picker.activate(), "native dropdown activation");
    save(directory, panel.upcast_ref(), name);
    panel.popdown();
}

#[test]
fn regenerate_documentation_screenshots_when_explicitly_requested() {
    if std::env::var_os("STREAMDECK_DOC_SCREENSHOTS_DIR").is_some() {
        harness::gtk_thread(|| harness::checked(capture_documentation_screenshots));
    }
}

fn capture_documentation_screenshots() {
    let Some(directory) = std::env::var_os("STREAMDECK_DOC_SCREENSHOTS_DIR") else {
        return;
    };
    let directory = std::path::PathBuf::from(directory);
    std::fs::create_dir_all(&directory).unwrap();
    gtk::init().expect("documentation capture requires a native GTK display");
    // Bundled action icons resolve through the app resource path, as at startup.
    crate::app_icon::register().unwrap();
    let settings = gtk::Settings::default().unwrap();
    let original_theme = settings.gtk_theme_name();
    let original_dark = settings.is_gtk_application_prefer_dark_theme();
    let original_animations = settings.is_gtk_enable_animations();
    settings.set_gtk_enable_animations(false);
    let dark = || {
        settings.set_gtk_theme_name(Some("Adwaita-dark"));
        settings.set_gtk_application_prefer_dark_theme(true);
    };
    let light = || {
        settings.set_gtk_theme_name(Some("Adwaita"));
        settings.set_gtk_application_prefer_dark_theme(false);
    };
    dark();

    // Given: isolated, realistic profiles, pages, folders, bindings, pictures and plugins.
    let (root, mut store, mut images, source) = artwork_fixture("documentation");
    store.create("OBS").unwrap();
    store.select("Base");
    let mut organization = sdeck_plus::organization::Organization::in_memory(&store);
    organization.set_profile_application("OBS", "obs").unwrap();
    organization
        .set_profile_returns_to_previous("OBS", true)
        .unwrap();
    organization.rename_page(&store, "Everyday").unwrap();
    for (folder, page) in [("Audio mix", "Mixer"), ("Lighting", "Scenes")] {
        let key = organization.create_folder(&mut store, folder).unwrap();
        organization.rename_page(&store, page).unwrap();
        for (number, command) in [
            (1, MediaCommand::VolumeUp),
            (2, MediaCommand::VolumeDown),
            (3, MediaCommand::Mute),
        ] {
            store
                .bind(&key, Trigger::KeyPress(number), media(command))
                .unwrap();
        }
        store.select("Base");
    }
    organization
        .create_named_page(&mut store, "Production")
        .unwrap();
    for (profile, page) in [("OBS", "Live show"), ("Studio", "Editing")] {
        store.select(profile);
        organization.rename_page(&store, page).unwrap();
    }
    store.select("Base");
    let looks = [
        (1, "Play", 0x254b75ff_u32),
        (2, "Mute", 0x5c3566ff),
        (3, "Scene", 0x245c58ff),
        (4, "Files", 0x66462cff),
        (8, "Studio", 0x55447aff),
    ];
    for profile in ["Base", "Studio", "OBS"] {
        for (key, label, color) in looks {
            picture(color).savev(&source, "png", &[]).unwrap();
            images
                .assign_in_layer(profile, ArtworkTarget::Keypad(key), &source)
                .unwrap();
            images
                .set_button_text_in_layer(
                    profile,
                    ArtworkTarget::Keypad(key),
                    ButtonText {
                        text: label.into(),
                        font_size: 22,
                        ..ButtonText::default()
                    },
                )
                .unwrap();
        }
        // Sections 2 and 3 show their binding icons instead.
        for (zone, color) in [(1, 0x2b3f6bff_u32), (4, 0x5a3b63ff)] {
            picture(color).savev(&source, "png", &[]).unwrap();
            images
                .assign_in_layer(profile, ArtworkTarget::EncoderZone(zone), &source)
                .unwrap();
        }
        let obs = |action| Action::Feature(FeatureAction::Obs(action));
        for (trigger, action) in [
            (
                Trigger::KeyPress(1),
                Action::Shortcut {
                    modifiers: vec!["CTRL".into(), "ALT".into()],
                    key: "p".into(),
                },
            ),
            (Trigger::KeyPress(2), media(MediaCommand::Mute)),
            (Trigger::KeyPress(3), obs(ObsAction::Scene("Camera".into()))),
            (
                Trigger::KeyPress(4),
                Action::Launch {
                    executable: "/usr/bin/nautilus".into(),
                    args: Vec::new(),
                },
            ),
            (Trigger::KeyPress(5), obs(ObsAction::ToggleRecording)),
            (
                Trigger::KeyPress(6),
                Action::Feature(FeatureAction::Desktop(DesktopAction::Website {
                    url: "https://example.com".into(),
                })),
            ),
            (Trigger::KeyPress(7), media(MediaCommand::Next)),
            (Trigger::KeyPress(8), Action::SwitchLayer("Studio".into())),
            (Trigger::ZoneTap(2), obs(ObsAction::Scene("Camera".into()))),
            (Trigger::ZoneTap(3), media(MediaCommand::Mute)),
            (Trigger::EncoderClockwise(1), media(MediaCommand::VolumeUp)),
            (
                Trigger::EncoderCounterClockwise(1),
                media(MediaCommand::VolumeDown),
            ),
            (Trigger::EncoderPress(1), media(MediaCommand::Mute)),
            (
                Trigger::EncoderClockwise(2),
                microphone(VolumeDirection::Up),
            ),
            (
                Trigger::EncoderCounterClockwise(2),
                microphone(VolumeDirection::Down),
            ),
            (
                Trigger::EncoderPress(2),
                Action::Feature(FeatureAction::Desktop(DesktopAction::ToggleInputMute)),
            ),
            (Trigger::EncoderClockwise(3), brightness(10)),
            (Trigger::EncoderCounterClockwise(3), brightness(-10)),
            (
                Trigger::TouchSwipe(SwipeDirection::Left),
                Action::Feature(FeatureAction::Navigation(
                    sdeck_plus::organization::NavigationAction::NextPage,
                )),
            ),
        ] {
            store.bind(profile, trigger, action).unwrap();
        }
    }
    store.persist().unwrap();
    let roots = roots_under(&root);
    let plugins = roots.data_dir.join("plugins");
    write_plugins(&plugins);
    let layers = Rc::new(RefCell::new(store));
    let (output, hardware_commands) = mpsc::channel();
    let artwork = ArtworkUi {
        store: Rc::new(RefCell::new(Some(images))),
        layers: layers.clone(),
        pictures: Rc::new(RefCell::new(Vec::new())),
        output,
        last_layer: Rc::new(RefCell::new(None)),
        chooser_owners: Rc::new(RefCell::new(Default::default())),
        selected_target: Rc::new(Cell::new(ArtworkTarget::Keypad(1))),
        text_editor: Rc::new(RefCell::new(std::rc::Weak::new())),
        info: Rc::default(),
    };
    let window = ApplicationWindow::builder()
        .title(APP_NAME)
        .default_width(DEFAULT_WIDTH)
        .default_height(950)
        .build();
    install_style(&window);
    let (sender, commands) = mpsc::channel();
    let widgets = build_widgets(window.clone(), layers, artwork.clone(), sender);
    let (device, _device_commands) = mpsc::channel();
    let (events, _events) = mpsc::channel();
    widgets.feature_runtime.configure(
        Ok(organization),
        Ok(sdeck_plus::obs::ObsConfig {
            endpoint: "ws://127.0.0.1:4455".into(),
            password: "studio-demo".into(),
        }),
        device,
        events,
    );
    widgets
        .binding_ui
        .refresh_layer_targets(&artwork.layers.borrow().names());
    feature_runtime::PluginSidebars::new(&roots).attach(&widgets.binding_ui.plugins);
    show_connected(&widgets, &PLUS);
    let stage = gtk::Fixed::new();
    widgets.root.set_size_request(DEFAULT_WIDTH, 950);
    stage.put(&widgets.root, 0.0, 0.0);
    // The messages of the window lie over the content, as in the app.
    let framed = widgets.toast.wrap(&stage);
    window.set_child(Some(&framed));
    window.present();
    wait_for_frame(&window);
    artwork.refresh(false);

    // When: drive the same native controls as configuration, never Test action.
    // The setup above edits fields directly, so treat the editor as saved before navigating.
    widgets.binding_ui.mark_clean();
    let runtime = widgets.feature_runtime.clone();
    let key = |number: usize| key_button(&widgets.key_labels[number - 1]).emit_clicked();
    let dial = |number: usize| {
        widgets.encoder_widgets[number - 1]
            .clone()
            .downcast::<Button>()
            .unwrap()
            .emit_clicked();
    };
    let capture = |name: &str| save(&directory, widgets.root.upcast_ref(), name);
    // Puts a binding in place without the editor, and shows it on the deck.
    let bind = |trigger: Trigger, action: Action| {
        artwork
            .layers
            .borrow_mut()
            .bind("Base", trigger, action)
            .unwrap();
        widgets.binding_ui.load_selected_binding(&artwork.layers);
        widgets.binding_ui.refresh_summaries(&artwork.layers);
        artwork.refresh(true);
    };
    tree_support::expand(&runtime, "Everyday", true);
    key(1);
    open_step(&widgets, "What it does");
    capture("main-window");
    light();
    wait_for_frame(&widgets.root);
    capture("main-window-light");
    dark();

    // Autosave: a typed shortcut saves by itself and offers Undo.
    widgets.binding_ui.text_entry.set_text("o");
    settle(&widgets);
    assert!(widgets.toast.offers_action(), "the Saved toast offers Undo");
    save(&directory, framed.upcast_ref(), "autosave-undo");
    bind(
        Trigger::KeyPress(1),
        Action::Shortcut {
            modifiers: vec!["CTRL".into(), "ALT".into()],
            key: "p".into(),
        },
    );

    // The picker of an empty dial, its presets first.
    dial(4);
    open_step(&widgets, "What it does");
    capture("dials-tab");

    // Right-click menu of a key, and the event choice after dropping an action on a dial.
    right_click(&widgets.key_widgets[1]);
    wait_for_frame(&widgets.root);
    let key_menu = descendants::<gtk::Popover>(widgets.key_widgets[1].upcast_ref())
        .into_iter()
        .next()
        .expect("key context menu");
    save(&directory, key_menu.upcast_ref(), "key-context-menu");
    key_menu.popdown();
    assert!(super::dial_action_tests::drop_on_dial(
        &widgets,
        "Volume up",
        1
    ));
    let dial_choice = descendants::<gtk::Popover>(widgets.encoder_widgets[1].upcast_ref())
        .into_iter()
        .next()
        .expect("dial event choice");
    save(&directory, dial_choice.upcast_ref(), "dial-event-choice");
    dial_choice.popdown();

    // An empty page: its guide above the deck and step 1 of the chosen key.
    tree_support::open_row(&runtime, "Production");
    wait_for_frame(&widgets.root);
    key(1);
    open_step(&widgets, "What it does");
    capture("default-none");
    // The category chips over the grouped list.
    let chip = |caption: &str| {
        descendants::<gtk::ToggleButton>(widgets.root.upcast_ref())
            .into_iter()
            .find(|button| {
                button.has_css_class("picker-chip") && button.label().as_deref() == Some(caption)
            })
            .unwrap_or_else(|| panic!("no chip {caption}"))
            .set_active(true);
    };
    chip("Multimedia");
    wait_for_frame(&widgets.root);
    save(
        &directory,
        &classed(&widgets, "step-list"),
        "more-actions-categories",
    );
    chip("All");
    tree_support::open_row(&runtime, "Everyday");

    // Step 3: return to a page afterwards.
    key(1);
    widgets.binding_ui.return_toggle.set_active(true);
    widgets.binding_ui.return_seconds.set_text("10");
    let studio = (0..widgets.binding_ui.return_model.n_items())
        .find(|index| {
            widgets
                .binding_ui
                .return_model
                .string(*index)
                .is_some_and(|name| name.starts_with("Studio"))
        })
        .expect("the Studio destination");
    widgets.binding_ui.return_target.set_selected(studio);
    settle(&widgets);
    open_step(&widgets, "When it runs");
    scroll_steps(&widgets, true);
    capture("page-return");
    scroll_steps(&widgets, false);
    widgets.binding_ui.return_toggle.set_active(false);
    settle(&widgets);

    tree_support::choose_profile(&runtime, "OBS");
    wait_for_frame(&widgets.root);
    key(1);
    open_step(&widgets, "What it does");
    capture("application-profile-tab");
    tree_support::choose_profile(&runtime, "Base");

    key(3);
    open_step(&widgets, "What it does");
    capture("more-actions-obs");
    key(2);
    bind(
        Trigger::KeyPress(2),
        Action::Feature(FeatureAction::Desktop(DesktopAction::CycleAudioOutput)),
    );
    widgets.binding_ui.feature_editor.wait_for_audio_outputs();
    capture("more-actions-audio-output");
    bind(Trigger::KeyPress(2), media(MediaCommand::Mute));

    // The whole strip, chosen with its caption line, with a swipe.
    widgets
        .preview
        .control(ControlRef::Strip)
        .unwrap_or_else(|| {
            widgets
                .touch_status
                .parent()
                .unwrap()
                .next_sibling()
                .unwrap()
                .downcast::<gtk::Overlay>()
                .unwrap()
                .child()
                .unwrap()
        })
        .downcast::<Button>()
        .unwrap()
        .emit_clicked();
    widgets.binding_ui.event_picker.set_selected(3);
    open_step(&widgets, "What it does");
    capture("touch-strip");
    // The pictures of the strip and its sections, in step 2.
    widgets.zone_widgets[0]
        .clone()
        .downcast::<Button>()
        .unwrap()
        .emit_clicked();
    open_step(&widgets, "How it looks");
    dropdown(&directory, &widgets.target_picker, "artwork-touch-zones");

    // A draft with its position chosen, then taken back.
    key(1);
    open_step(&widgets, "How it looks");
    let input = classed(&widgets, "text-options-input")
        .downcast::<gtk::TextView>()
        .unwrap();
    input.buffer().set_text("Play\nNow");
    settle(&widgets);
    classed(&widgets, "text-options-position")
        .last_child()
        .and_downcast::<gtk::ToggleButton>()
        .unwrap()
        .set_active(true);
    settle(&widgets);
    save(
        &directory,
        &classed(&widgets, "step-panel"),
        "button-text-editor",
    );
    // Put the key's text back without an Undo, which the status line would report.
    artwork
        .store
        .borrow_mut()
        .as_mut()
        .unwrap()
        .set_button_text_in_layer(
            "Base",
            ArtworkTarget::Keypad(1),
            ButtonText {
                text: "Play".into(),
                font_size: 22,
                ..ButtonText::default()
            },
        )
        .unwrap();
    widgets._text_editor.load_context(true);
    artwork.refresh(true);

    // The shortcut reference popover behind "Key names and aliases", in a shorter
    // window, so the list scrolls inside a popover that fits the page.
    key(1);
    open_step(&widgets, "What it does");
    let resize = |height: i32| {
        widgets.root.set_size_request(DEFAULT_WIDTH, height);
        window.set_default_size(DEFAULT_WIDTH, height);
        wait_for_frame(&widgets.root);
    };
    resize(640);
    assert!(widgets
        .binding_ui
        .action_guidance
        .emit_by_name::<bool>("activate-link", &[&"shortcut-reference"]));
    let reference = super::shortcut_reference_tests::open_reference(widgets.root.upcast_ref())
        .expect("the reference popover");
    save(&directory, reference.upcast_ref(), "shortcut-reference");
    reference.popdown();
    resize(950);

    key(1);
    set_pressed(&widgets.key_widgets[0], true);
    set_pressed(&widgets.encoder_widgets[1], true);
    // Refresh momentary feedback on the frame update signal, not a timer race.
    let zones = widgets.zone_widgets.clone();
    let turned = widgets.encoder_widgets[2].clone();
    let clock = widgets.root.frame_clock().unwrap();
    let feedback = clock.connect_update(move |_| {
        flash_zones(&zones, 0, 199);
        flash(&turned, "control-rotated");
    });
    clock.request_phase(gtk::gdk::FrameClockPhase::UPDATE);
    capture("live-input-feedback");
    clock.disconnect(feedback);
    set_pressed(&widgets.key_widgets[0], false);
    set_pressed(&widgets.encoder_widgets[1], false);
    widgets.encoder_widgets[2].remove_css_class("control-rotated");
    for zone in widgets.zone_widgets.iter() {
        zone.remove_css_class("control-touched");
    }

    // The tree with its pages and folders, and a folder's menu beside its row.
    tree_support::expand(&runtime, "OBS", true);
    tree_support::expand(&runtime, "Audio mix", true);
    let sidebar = runtime.sidebar_root().expect("the sidebar");
    save(&directory, &sidebar, "profile-rail");
    let folder_menu = tree_support::menu_of(&runtime, "Audio mix");
    save_in_place(
        &directory,
        widgets.root.upcast_ref(),
        &folder_menu,
        (560.0, 560.0),
        "page-folders",
    );
    folder_menu.popdown();
    tree_support::expand(&runtime, "Audio mix", false);
    tree_support::expand(&runtime, "OBS", false);

    // Automatic switching is in the profile row's menu, a new profile in the New menu.
    let open_rule = || {
        tree_support::run(&runtime, "OBS", "Automatic switching\u{2026}");
        runtime.rule_form().popover().clone()
    };
    // The rule's text shows as typed, not selected as on opening.
    let deselect = |popover: &gtk::Popover| {
        wait_for_frame(popover);
        for entry in descendants::<Entry>(popover.upcast_ref()) {
            entry.select_region(0, 0);
        }
    };
    let edit = open_rule();
    deselect(&edit);
    save(&directory, edit.upcast_ref(), "organize-profiles-pages");
    // The information icon reveals its help on hover.
    let help_icon = descendants::<gtk::MenuButton>(edit.upcast_ref())
        .into_iter()
        .find(|button| button.has_css_class("field-help"))
        .expect("help icon");
    let help_tip = help_icon.popover().unwrap();
    let hover = {
        let controllers = help_icon.observe_controllers();
        (0..controllers.n_items())
            .find_map(|index| {
                controllers
                    .item(index)?
                    .downcast::<gtk::EventControllerMotion>()
                    .ok()
            })
            .expect("hover controller")
    };
    hover.emit_by_name::<()>("enter", &[&2.0f64, &2.0f64]);
    save(&directory, help_tip.upcast_ref(), "field-help");
    hover.emit_by_name::<()>("leave", &[]);
    edit.popdown();
    tree_support::run_new(&runtime, "New profile\u{2026}");
    let new = runtime.new_profile_form().popover().clone();
    let entries = tree_support::entries(&new);
    entries[0].set_text("Music");
    entries[1].set_text("spotify");
    save(&directory, new.upcast_ref(), "organize-new-profile");
    new.popdown();
    light();
    wait_for_frame(&widgets.root);
    let edit = open_rule();
    deselect(&edit);
    save(&directory, edit.upcast_ref(), "organize-light-theme");
    edit.popdown();
    dark();

    runtime.obs_form().open();
    let obs = runtime.obs_form().popover().clone();
    deselect(&obs);
    save(&directory, obs.upcast_ref(), "obs-settings");
    obs.popdown();
    runtime.sidebar_footer().plugins_anchor().emit_clicked();
    let manage = runtime.manage_plugins_popover().popover().clone();
    save(&directory, manage.upcast_ref(), "plugins-popover");
    manage.popdown();
    // The setup help is a page of the Menu: its row opens it there.
    let panel = widgets.help_menu.popover().unwrap();
    panel.set_autohide(false);
    widgets.help_menu.popup();
    descendants::<Button>(panel.upcast_ref())
        .into_iter()
        .find(|row| {
            descendants::<Label>(row.upcast_ref())
                .first()
                .is_some_and(|label| label.text() == "Help")
        })
        .expect("the Help row")
        .emit_clicked();
    save(&directory, panel.upcast_ref(), "setup-help");
    widgets.help_menu.popdown();
    widgets
        ._configuration_menu
        .select_path_for_test(true, PathBuf::from(IMPORT_FILE));
    let confirmation = widgets._configuration_menu.confirmation_for_test().unwrap();
    save(
        &directory,
        confirmation.upcast_ref(),
        "import-configuration",
    );
    confirmation.response(ResponseType::Cancel);

    tree_support::run_new(&runtime, "New page in Base");
    let form = tree_support::name_form(&runtime);
    tree_support::entries(&form)[0].set_text("Editing tools");
    save(&directory, form.upcast_ref(), "new-page-name");
    form.popdown();
    tree_support::run(&runtime, "Everyday", "Rename page\u{2026}");
    let form = tree_support::name_form(&runtime);
    tree_support::entries(&form)[0].set_text("Everyday controls");
    save(&directory, form.upcast_ref(), "rename-page");
    form.popdown();

    // A key whose sound is gone shows a red cross behind its text.
    {
        let root = artwork.layers.borrow().root().to_path_buf();
        let missing = sdeck_plus::asset_links::link_action(
            &root,
            Action::Feature(FeatureAction::Desktop(DesktopAction::PlayAudio {
                path: MISSING_SOUND.into(),
            })),
        )
        .unwrap();
        key(8);
        bind(Trigger::KeyPress(8), missing);
        open_step(&widgets, "What it does");
        capture("missing-file");
    }

    // Timer key: a short Start timer, an optional two-second Cancel timer hold,
    // and the countdown drawn on the initiating key (no timer is started here).
    bind(
        Trigger::KeyPress(8),
        Action::Feature(FeatureAction::Timer { seconds: 7200 }),
    );
    artwork
        .layers
        .borrow_mut()
        .bind(
            "Base",
            Trigger::KeyHold(8),
            Action::Feature(FeatureAction::CancelTimer),
        )
        .unwrap();
    bind(
        Trigger::KeyPress(8),
        Action::Feature(FeatureAction::Timer { seconds: 7200 }),
    );
    widgets.binding_ui.hold_toggle.set_active(true);
    open_step(&widgets, "What it does");
    capture("key-hold-action");
    widgets.binding_ui.hold_toggle.set_active(false);
    artwork.start_key_countdown("Base".into(), 8, 7200);
    wait_for_frame(&widgets.root);
    capture("timer-countdown");
    artwork.clear_countdown();
    artwork
        .layers
        .borrow_mut()
        .unbind("Base", &Trigger::KeyHold(8))
        .unwrap();

    // A four-step multi action on key 8, in the panel made tall enough for its steps.
    {
        use sdeck_plus::features::MultiStep;
        let steps = vec![
            MultiStep::Action(Action::Shortcut {
                modifiers: vec!["CTRL".into()],
                key: "S".into(),
            }),
            MultiStep::Wait { milliseconds: 500 },
            MultiStep::Action(Action::Command("notify-send Saved".into())),
            MultiStep::Action(Action::SwitchLayer("Studio".into())),
        ];
        bind(
            Trigger::KeyPress(8),
            Action::Feature(FeatureAction::Multi { steps }),
        );
    }
    open_step(&widgets, "What it does");
    let form = classed(&widgets, "step-scroll")
        .downcast::<gtk::ScrolledWindow>()
        .expect("the panel's scroller");
    let hidden = form.vadjustment().upper() - form.vadjustment().page_size();
    widgets
        .root
        .set_size_request(DEFAULT_WIDTH, 950 + hidden.max(0.0) as i32);
    wait_for_frame(&widgets.root);
    scroll_steps(&widgets, false);
    save(
        &directory,
        &classed(&widgets, "step-panel"),
        "multi-action-editor",
    );
    widgets.root.set_size_request(DEFAULT_WIDTH, 950);
    bind(Trigger::KeyPress(8), Action::SwitchLayer("Studio".into()));

    // Live information: deterministic readings through the production renderer.
    {
        use sdeck_plus::info::InfoSource;
        let mut layers = artwork.layers.borrow_mut();
        for (trigger, source) in [
            (Trigger::KeyPress(1), InfoSource::Clock),
            (Trigger::KeyPress(2), InfoSource::Cpu),
            (Trigger::KeyPress(3), InfoSource::Memory),
            (Trigger::KeyPress(4), InfoSource::Temperature),
            (Trigger::KeyPress(5), InfoSource::Volume),
            (Trigger::EncoderPress(1), InfoSource::AudioDevice),
            (Trigger::ZoneTap(2), InfoSource::Weather),
            (Trigger::ZoneTap(4), InfoSource::NowPlaying),
        ] {
            layers.bind("Base", trigger.clone(), Action::None).unwrap();
            layers.set_info("Base", &trigger, Some(source)).unwrap();
        }
    }
    for (source, headline, detail, level) in [
        (
            sdeck_plus::info::InfoSource::Clock,
            "10:24",
            "Fri 16 Oct",
            None,
        ),
        (sdeck_plus::info::InfoSource::Cpu, "38%", "CPU", Some(38)),
        (
            sdeck_plus::info::InfoSource::Memory,
            "6.4 GiB",
            "Memory",
            Some(41),
        ),
        (
            sdeck_plus::info::InfoSource::Temperature,
            "47°C",
            "Temperature",
            Some(47),
        ),
        (
            sdeck_plus::info::InfoSource::Volume,
            "42%",
            "Volume",
            Some(42),
        ),
        (
            sdeck_plus::info::InfoSource::AudioDevice,
            "Speakers",
            "Default output",
            None,
        ),
        (sdeck_plus::info::InfoSource::Weather, "22°C", "Clear", None),
        (
            sdeck_plus::info::InfoSource::NowPlaying,
            "So What",
            "Miles Davis",
            None,
        ),
    ] {
        artwork.update_info(
            source,
            sdeck_plus::info::InfoValue {
                glyph: match source {
                    sdeck_plus::info::InfoSource::Weather => sdeck_plus::info::Glyph::Sun,
                    sdeck_plus::info::InfoSource::NowPlaying => sdeck_plus::info::Glyph::Play,
                    _ => source.glyph(),
                },
                detail: detail.into(),
                level,
                ..sdeck_plus::info::InfoValue::text(source.glyph(), headline)
            },
        );
    }
    artwork.refresh(true);
    key(1);
    widgets.binding_ui.load_selected_binding(&artwork.layers);
    open_step(&widgets, "What it does");
    capture("live-information");
    key(2);
    open_step(&widgets, "How it looks");
    scroll_steps(&widgets, true);
    capture("binding-tab");
    scroll_steps(&widgets, false);
    key(1);
    open_step(&widgets, "How it looks");
    widgets.binding_ui.info_source.set_selected(4);
    widgets.binding_ui.info_location.set_text("Mexico City");
    settle(&widgets);
    scroll_steps(&widgets, true);
    capture("live-information-settings");

    // Then: every documented artifact was rendered, with no dispatched action.
    assert_eq!(widgets.status.text(), "Connected");
    assert!(commands.try_iter().all(|command| !matches!(
        command,
        LayerCommand::Execute { .. } | LayerCommand::ExecuteStep { .. } | LayerCommand::ObsProbe(_)
    )));
    drop(hardware_commands);
    window.destroy();
    capture_model_previews(&directory, &roots);
    capture_two_device_window(&directory);
    settings.set_gtk_theme_name(original_theme.as_deref());
    settings.set_gtk_application_prefer_dark_theme(original_dark);
    settings.set_gtk_enable_animations(original_animations);
    std::fs::remove_dir_all(root).unwrap();
    eprintln!(
        "Generated all native documentation screenshots in {}",
        directory.display()
    );
}

/// The preview of every supported model, rendered without a device, plus the
/// full window for the Stream Deck + XL. A model that becomes supported gets
/// its `preview-<id>.png` here with no change to this test.
fn capture_model_previews(directory: &std::path::Path, roots: &feature_runtime::SessionRoots) {
    use super::preview_model_tests::{model_fixture, preview_of, render_preview};

    let colors = [
        0x254b75ff, 0x5c3566ff, 0x245c58ff, 0x66462cff, 0x702f49ff, 0x3a457aff, 0x3a5b38ff,
        0x55447aff,
    ];
    let labels = [
        "Play", "Mute", "Scene", "Files", "Record", "Browser", "Next", "Studio", "Mic", "Cam",
        "Chat", "Lights",
    ];
    for model in DeviceModel::supported() {
        let configured = std::cell::Cell::new(false);
        let Some(fixture) = model_fixture("documentation-model", model, |store, images| {
            let source = std::env::temp_dir().join(format!(
                "documentation-model-{}-{}.png",
                std::process::id(),
                model.id
            ));
            for (index, label) in labels.iter().enumerate() {
                let key = u8::try_from(index + 1).unwrap();
                if key > model.keys() {
                    break;
                }
                // Every third key keeps its binding icon instead of artwork.
                if key % 3 == 0 {
                    continue;
                }
                let pixbuf = gtk::gdk_pixbuf::Pixbuf::new(
                    gtk::gdk_pixbuf::Colorspace::Rgb,
                    false,
                    8,
                    120,
                    120,
                )
                .unwrap();
                pixbuf.fill(colors[index % colors.len()]);
                pixbuf.savev(&source, "png", &[]).unwrap();
                images
                    .assign_in_layer("Base", ArtworkTarget::Keypad(key), &source)
                    .unwrap();
                images
                    .set_button_text_in_layer(
                        "Base",
                        ArtworkTarget::Keypad(key),
                        ButtonText {
                            text: (*label).into(),
                            font_size: 22,
                            ..ButtonText::default()
                        },
                    )
                    .unwrap();
            }
            let _ = std::fs::remove_file(&source);
            for (key, action) in [
                (3, media(MediaCommand::Mute)),
                (6, media(MediaCommand::Next)),
            ] {
                store.bind("Base", Trigger::KeyPress(key), action).unwrap();
            }
            // The "Volume" dial preset on the first dial, on models with dials.
            if model.dials > 0 {
                for (trigger, action) in [
                    (Trigger::EncoderClockwise(1), media(MediaCommand::VolumeUp)),
                    (
                        Trigger::EncoderCounterClockwise(1),
                        media(MediaCommand::VolumeDown),
                    ),
                    (Trigger::EncoderPress(1), media(MediaCommand::Mute)),
                ] {
                    store.bind("Base", trigger, action).unwrap();
                }
            }
            if model.has_touch() {
                let scene = Action::Feature(FeatureAction::Obs(ObsAction::Scene("Camera".into())));
                store.bind("Base", Trigger::ZoneTap(2), scene).unwrap();
            }
            configured.set(true);
        }) else {
            return;
        };
        assert!(configured.get());
        fixture.artwork.refresh(true);
        // The device card alone (chassis plus its frame), without the window around it.
        let root: gtk::Widget = fixture.widgets.root.clone().upcast();
        let card = descendants::<gtk::Widget>(&preview_of(&root))
            .into_iter()
            .find(|widget| widget.has_css_class("device-canvas"))
            .expect("the device card");
        let png = directory.join(format!("preview-{}.png", model.id));
        let rendered = render_preview(&fixture.window, &card, Some(&png));
        assert!(!rendered.is_blank(), "{} preview is blank", model.id);
        eprintln!(
            "documentation screenshot: preview-{} ({}x{})",
            model.id, rendered.width, rendered.height
        );
        if model.id == PLUS_XL.id {
            // A filled page of the XL, as a person configuring it sees it.
            {
                let mut layers = fixture.layers.borrow_mut();
                let web = |url: &str| {
                    Action::Feature(FeatureAction::Desktop(DesktopAction::Website {
                        url: url.into(),
                    }))
                };
                for (trigger, action) in [
                    (Trigger::KeyPress(19), media(MediaCommand::Previous)),
                    (Trigger::KeyPress(20), media(MediaCommand::PlayPause)),
                    (Trigger::KeyPress(21), media(MediaCommand::Next)),
                    (Trigger::KeyPress(23), web("https://example.com")),
                    (
                        Trigger::KeyPress(28),
                        Action::Feature(FeatureAction::Obs(ObsAction::ToggleRecording)),
                    ),
                    (
                        Trigger::KeyPress(29),
                        Action::Feature(FeatureAction::Obs(ObsAction::ToggleStreaming)),
                    ),
                    (
                        Trigger::EncoderClockwise(2),
                        microphone(VolumeDirection::Up),
                    ),
                    (
                        Trigger::EncoderCounterClockwise(2),
                        microphone(VolumeDirection::Down),
                    ),
                    (Trigger::EncoderClockwise(3), brightness(10)),
                    (Trigger::EncoderCounterClockwise(3), brightness(-10)),
                    (Trigger::ZoneTap(4), media(MediaCommand::PlayPause)),
                    (Trigger::ZoneTap(5), media(MediaCommand::Mute)),
                ] {
                    layers.bind("Base", trigger, action).unwrap();
                }
            }
            feature_runtime::PluginSidebars::new(roots).attach(&fixture.widgets.binding_ui.plugins);
            fixture
                .widgets
                .binding_ui
                .load_selected_binding(&fixture.layers);
            fixture
                .widgets
                .binding_ui
                .refresh_summaries(&fixture.layers);
            fixture.artwork.refresh(true);
            show_connected(&fixture.widgets, &PLUS_XL);
            fixture.widgets.binding_ui.mark_clean();
            fixture
                .widgets
                .preview
                .control(ControlRef::Dial(1))
                .expect("dial 1")
                .downcast::<Button>()
                .unwrap()
                .emit_clicked();
            // The footer counts the plugins in an idle step.
            let footer = fixture.widgets.root.clone();
            super::harness::wait_within("the plugin count", Duration::from_secs(10), move || {
                descendants::<Label>(footer.upcast_ref())
                    .iter()
                    .any(|label| {
                        label.has_css_class("sidebar-plugins-detail") && label.text() == "1 on"
                    })
            });
            wait_for_frame(&fixture.widgets.root);
            save(
                directory,
                fixture.widgets.root.upcast_ref(),
                "main-window-xl",
            );
        }
    }
}

/// The window with a Stream Deck + and a + XL connected, so the sidebar shows
/// the "Current" selector, and the app's Menu with its Virtual Deck. Both devices
/// are simulated and run through the real hub; nothing reads or writes real data.
fn capture_two_device_window(directory: &std::path::Path) {
    use super::model_session_tests::{roots_in, scratch, wait_until};
    use super::two_device_tests::{PLUS_PATH, XL_PATH};
    use sdeck_plus::event_api::test_support::{start_hub, SimBus, SimDevice};

    let base = scratch("documentation-two-devices");
    let roots = roots_in(&base);
    let updates = base.join("config/sdeck-plus/updates.json");
    std::fs::create_dir_all(updates.parent().unwrap()).unwrap();
    // Automatic update checks are off: nothing may reach the network.
    std::fs::write(&updates, br#"{"automatic_check":false}"#).unwrap();
    for model in [&PLUS, &PLUS_XL] {
        let data = roots.root_for(model);
        std::fs::create_dir_all(&data).unwrap();
        let mut store = LayerStore::open_at_model(&data, model).unwrap();
        let mut images = ArtworkStore::open_at_for_layer_model(&data, Some("Base"), model).unwrap();
        let source = base.join("picture.png");
        for (key, label, color) in [
            (1, "Play", 0x254b75ff_u32),
            (2, "Chat", 0x5c3566ff),
            (6, "Notes", 0x66462cff),
        ] {
            picture(color).savev(&source, "png", &[]).unwrap();
            images
                .assign_in_layer("Base", ArtworkTarget::Keypad(key), &source)
                .unwrap();
            images
                .set_button_text_in_layer(
                    "Base",
                    ArtworkTarget::Keypad(key),
                    ButtonText {
                        text: label.into(),
                        font_size: 22,
                        ..ButtonText::default()
                    },
                )
                .unwrap();
        }
        for (trigger, action) in [
            (Trigger::KeyPress(1), media(MediaCommand::PlayPause)),
            (Trigger::KeyPress(3), media(MediaCommand::Mute)),
            (Trigger::KeyPress(4), media(MediaCommand::Next)),
            (
                Trigger::KeyPress(5),
                Action::Feature(FeatureAction::Obs(ObsAction::ToggleRecording)),
            ),
            (Trigger::EncoderClockwise(1), media(MediaCommand::VolumeUp)),
            (
                Trigger::EncoderCounterClockwise(1),
                media(MediaCommand::VolumeDown),
            ),
            (Trigger::EncoderPress(1), media(MediaCommand::Mute)),
            (
                Trigger::ZoneTap(2),
                Action::Feature(FeatureAction::Obs(ObsAction::Scene("Camera".into()))),
            ),
        ] {
            store.bind("Base", trigger, action).unwrap();
        }
        store.persist().unwrap();
    }
    write_plugins(&roots.data_dir.join("plugins"));
    let app = gtk::Application::new(
        Some("dev.streamdeck.DocumentationPair"),
        gtk::gio::ApplicationFlags::NON_UNIQUE,
    );
    app.register(None::<&gtk::gio::Cancellable>).unwrap();
    let bus = SimBus::default();
    let hub_bus = bus.clone();
    let environment = AppEnvironment {
        roots: Ok(roots.clone()),
        start_monitor: Box::new(move |events| start_hub(&hub_bus, events)),
        update_preference: Ok(updates),
        observe_focus: false,
        float_window: false,
    };
    let registry = build_ui_in(&app, true, || environment).expect("the window opens");
    let window = configuration_window(&app).unwrap();
    // A tiling compositor decides the window size; the content is pinned to the
    // default size instead, as for the other model captures.
    let content = window.child().expect("the window content");
    window.set_child(gtk::Widget::NONE);
    content.set_size_request(DEFAULT_WIDTH, DEFAULT_HEIGHT);
    let stage = gtk::Fixed::new();
    stage.put(&content, 0.0, 0.0);
    window.set_child(Some(&stage));
    let (plus, xl) = (SimDevice::new(&PLUS), SimDevice::new(&PLUS_XL));
    bus.plug(PLUS_PATH, &plus);
    bus.plug(XL_PATH, &xl);
    {
        let registry = registry.clone();
        wait_until("the devices to connect", move || {
            registry.device_count() == 2
        });
    }
    window.present();
    wait_for_frame(&content);
    let first = registry
        .runtime_of(&PLUS)
        .expect("the + has a session")
        .preview()
        .and_then(|preview| preview.control(ControlRef::Key(1)))
        .and_downcast::<Button>()
        .expect("key 1");
    first.emit_clicked();
    wait_for_frame(&content);
    save(directory, &content, "main-window-two-devices");
    menu(directory, registry.menu().button(), "configuration-menu");
    // Stops the hub and the workers, as closing does.
    app.emit_by_name::<()>("shutdown", &[]);
    window.destroy();
    std::fs::remove_dir_all(base).unwrap();
}
