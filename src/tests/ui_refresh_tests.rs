//! Main-window hierarchy and legibility contract (feature: UI refresh).
use super::preview_model_tests;
use super::tree_support;
use super::*;
use sdeck_plus::features::FeatureAction;

pub(super) struct Fixture {
    root: std::path::PathBuf,
    pub(super) window: ApplicationWindow,
    pub(super) widgets: MonitorWidgets,
    pub(super) layers: Rc<RefCell<LayerStore>>,
    /// The worker's end stays open, so what a test edits saves as it does in the app.
    _requests: mpsc::Receiver<LayerCommand>,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.window.destroy();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// Production widgets at the default size, with an optional binding setup.
pub(super) fn fixture(tag: &str, setup: impl FnOnce(&mut LayerStore)) -> Option<Fixture> {
    if !init_gtk_for_test() {
        assert!(
            std::env::var_os("DISPLAY").is_none() && std::env::var_os("WAYLAND_DISPLAY").is_none(),
            "GTK initialization failed despite an advertised display"
        );
        return None;
    }
    gtk::Settings::default()
        .unwrap()
        .set_gtk_enable_animations(false);
    let (root, mut store, images, _) = artwork_fixture(tag);
    setup(&mut store);
    let layers = Rc::new(RefCell::new(store));
    let (output, _hardware) = mpsc::channel();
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
    let (commands, requests) = mpsc::channel();
    let window = ApplicationWindow::builder()
        .default_width(DEFAULT_WIDTH)
        .default_height(DEFAULT_HEIGHT)
        .build();
    install_style(&window);
    let widgets = build_widgets(window.clone(), layers.clone(), artwork, commands);
    let stage = gtk::Fixed::new();
    widgets.root.set_size_request(DEFAULT_WIDTH, DEFAULT_HEIGHT);
    stage.put(&widgets.root, 0.0, 0.0);
    window.set_child(Some(&stage));
    window.present();
    wait_for_frame(&window);
    Some(Fixture {
        root,
        window,
        widgets,
        layers,
        _requests: requests,
    })
}

fn find_button(widgets: &MonitorWidgets, caption: &str) -> Button {
    let mut buttons = Vec::new();
    collect_layout_buttons(widgets.root.upcast_ref(), &mut buttons);
    buttons
        .into_iter()
        .find(|button| button_caption(button).as_deref() == Some(caption))
        .unwrap_or_else(|| panic!("missing production button: {caption}"))
}

#[test]
fn page_navigation_stands_beside_the_path_and_management_in_the_tree() {
    run_gtk_test(assert_page_toolbar_hierarchy);
}

fn assert_page_toolbar_hierarchy() {
    let Some(fixture) = fixture("toolbar", |_| {}) else {
        return;
    };
    let widgets = &fixture.widgets;
    let runtime = &widgets.feature_runtime;
    let content = widgets.scroller.child().unwrap();
    let bounds = |widget: &gtk::Widget| widget.compute_bounds(&content).unwrap();

    // Navigation: previous/next/parent are flat icon buttons (not linked) before the path.
    let navigation: Vec<Button> = ["Previous", "Next", "Parent"]
        .iter()
        .map(|caption| tree_support::arrow(runtime, caption))
        .collect();
    let group = navigation[0].parent().unwrap();
    assert!(
        !group.has_css_class("linked"),
        "navigation buttons are separate flat buttons"
    );
    for button in &navigation {
        assert_eq!(button.parent().as_ref(), Some(&group));
        assert!(button.has_css_class("flat"));
    }
    let path = group.next_sibling().expect("the path follows");
    let group_bounds = bounds(&group);
    assert!(
        group_bounds.x() + group_bounds.width() <= bounds(&path).x(),
        "the path follows its navigation"
    );
    assert_eq!(tree_support::crumbs(runtime), ["Base", "Page 1"]);
    assert_eq!(tree_support::page_position(runtime), "Page 1 of 1");

    // Management is in the tree, away from the deck: the page row's menu.
    let menu = tree_support::menu_of(runtime, "Page 1");
    for (caption, destructive) in [("Rename page…", false), ("Delete page…", true)] {
        let command = tree_support::command(&menu, caption);
        assert_eq!(command.has_css_class("destructive"), destructive);
    }
    menu.popdown();

    // The footer's tools are quiet rows, secondary to the tree above them.
    let obs = preview_model_tests::descendants_of::<Button>(&runtime.sidebar_root().unwrap())
        .into_iter()
        .find(|button| button.has_css_class("sidebar-obs"))
        .expect("the OBS row");
    assert!(obs.has_css_class("flat"), "footer tools are frameless");
    assert!(obs.tooltip_text().is_some());
    eprintln!("GTK page navigation hierarchy assertions executed");
}

#[test]
fn header_states_connection_in_plain_language() {
    run_gtk_test(assert_header_connection_states);
}

fn assert_header_connection_states() {
    let Some(fixture) = fixture("header", |_| {}) else {
        return;
    };
    let widgets = &fixture.widgets;
    let (status, detail) = (&widgets.status, &widgets.connection_detail);
    let assert_state = |badge: &str, tone: &str, text: &str, tooltip: &str| {
        assert_eq!(status.text(), badge);
        for class in ["status-idle", "status-online", "status-error"] {
            assert_eq!(
                status.has_css_class(class),
                class == tone,
                "{badge}: {class}"
            );
        }
        assert_eq!(detail.text(), text);
        assert!(
            !detail.text().contains("VID"),
            "technical IDs stay out of the text"
        );
        for label in [status, detail] {
            let hint = label.tooltip_text().unwrap_or_default();
            assert!(
                hint.contains(tooltip),
                "{badge} tooltip {hint:?} lacks {tooltip:?}"
            );
        }
    };
    let not_connected = "No Stream Deck connected — plug one in";
    let plus = Some(&sdeck_plus::device_model::PLUS);
    // Before the HID worker reports anything, the header already speaks plainly.
    assert_state(
        "Not connected",
        "status-idle",
        not_connected,
        "VID 0FD9 / PID 0084, 00C6, 006D, 0080, 00A5, 00B9, 006C, 008F, 00BA, 009A, 0063, 0090, 00B3, 00B8",
    );
    for (state, last, badge, tone, text, tooltip) in [
        (
            ConnectionState::Searching,
            None,
            "Not connected",
            "status-idle",
            not_connected,
            "VID 0FD9 / PID 0084, 00C6, 006D, 0080, 00A5, 00B9, 006C, 008F, 00BA, 009A, 0063, 0090, 00B3, 00B8",
        ),
        (
            ConnectionState::Unavailable(
                "Device not found · connect Stream Deck + (VID 0FD9 / PID 0084)".into(),
            ),
            None,
            "Not connected",
            "status-idle",
            not_connected,
            "Device not found",
        ),
        (
            ConnectionState::Unavailable("Device found but could not open: denied".into()),
            plus,
            "Unavailable",
            "status-error",
            "Stream Deck + found but unavailable — hover for details",
            "could not open: denied\nUSB device VID 0FD9 / PID 0084",
        ),
        (
            ConnectionState::Unavailable("Device found but could not open: denied".into()),
            None,
            "Unavailable",
            "status-error",
            "Stream Deck found but unavailable — hover for details",
            "could not open: denied",
        ),
        (
            ConnectionState::Disconnected {
                device: sdeck_plus::event_api::DeviceId::from_path("sim"),
                model: &sdeck_plus::device_model::PLUS,
                reason: "HID read ended: gone".into(),
            },
            plus,
            "Disconnected",
            "status-idle",
            "Stream Deck + disconnected — plug it back in",
            "HID read ended: gone\nUSB device VID 0FD9 / PID 0084",
        ),
        (
            ConnectionState::Disconnected {
                device: sdeck_plus::event_api::DeviceId::from_path("sim"),
                model: &sdeck_plus::device_model::PLUS_XL,
                reason: "HID read ended: gone".into(),
            },
            Some(&sdeck_plus::device_model::PLUS_XL),
            "Disconnected",
            "status-idle",
            "Stream Deck + XL disconnected — plug it back in",
            "USB device VID 0FD9 / PID 00C6",
        ),
        (
            ConnectionState::Connected {
                device: sdeck_plus::event_api::DeviceId::from_path("sim"),
                model: &sdeck_plus::device_model::PLUS,
            },
            None,
            "Connected",
            "status-online",
            "Stream Deck + connected — keys, dials and touch strip are live",
            "USB device VID 0FD9 / PID 0084 · HID input and artwork active",
        ),
        (
            ConnectionState::Connected {
                device: sdeck_plus::event_api::DeviceId::from_path("sim"),
                model: &sdeck_plus::device_model::PLUS_XL,
            },
            None,
            "Connected",
            "status-online",
            "Stream Deck + XL connected — keys, dials and touch strip are live",
            "USB device VID 0FD9 / PID 00C6 · HID input and artwork active",
        ),
        (
            ConnectionState::Connected {
                device: sdeck_plus::event_api::DeviceId::from_path("sim"),
                model: sdeck_plus::device_model::DeviceModel::by_id("classic").unwrap(),
            },
            None,
            "Connected",
            "status-online",
            "Stream Deck Classic connected — keys are live",
            "USB device VID 0FD9 / PID 006D or 0080 or 00A5 or 00B9 · HID input and artwork active",
        ),
        (
            ConnectionState::Connected {
                device: sdeck_plus::event_api::DeviceId::from_path("sim"),
                model: &sdeck_plus::device_model::NEO,
            },
            None,
            "Connected",
            "status-online",
            "Stream Deck Neo connected — keys, touch buttons and info window are live",
            "USB device VID 0FD9 / PID 009A · HID input and artwork active",
        ),
        (
            ConnectionState::Connected {
                device: sdeck_plus::event_api::DeviceId::from_path("sim"),
                model: &sdeck_plus::device_model::MINI,
            },
            None,
            "Connected",
            "status-online",
            "Stream Deck Mini connected — keys are live",
            "USB device VID 0FD9 / PID 0063 or 0090 or 00B3 or 00B8 · HID input and artwork active",
        ),
        (
            ConnectionState::Disconnected {
                device: sdeck_plus::event_api::DeviceId::from_path("sim"),
                model: &sdeck_plus::device_model::MINI,
                reason: "HID read ended: gone".into(),
            },
            Some(&sdeck_plus::device_model::MINI),
            "Disconnected",
            "status-idle",
            "Stream Deck Mini disconnected — plug it back in",
            "USB device VID 0FD9 / PID 0063 or 0090 or 00B3 or 00B8",
        ),
    ] {
        assert_eq!(
            show_connection_state(status, detail, &state, last),
            state.is_connected()
        );
        assert_state(badge, tone, text, tooltip);
    }
    eprintln!("GTK plain-language connection header assertions executed");
}

#[test]
fn preview_dials_show_their_assigned_actions() {
    run_gtk_test(assert_dial_legends_and_touch_placeholder);
}

fn assert_dial_legends_and_touch_placeholder() {
    let volume = Action::Feature(FeatureAction::Desktop(
        sdeck_plus::desktop_actions::DesktopAction::Media(
            sdeck_plus::desktop_actions::MediaCommand::VolumeUp,
        ),
    ));
    let mute = Action::Shortcut {
        modifiers: vec!["CTRL".into()],
        key: "m".into(),
    };
    let Some(fixture) = fixture("dials", |store| {
        store
            .bind("Base", Trigger::EncoderClockwise(2), volume.clone())
            .unwrap();
        store
            .bind("Base", Trigger::EncoderPress(3), mute.clone())
            .unwrap();
    }) else {
        return;
    };
    let widgets = &fixture.widgets;
    let legends = &widgets.binding_ui.dial_legends;
    assert_eq!(legends.len(), 4);
    assert!(!legends[0].is_visible(), "unassigned dials stay unlabeled");
    assert!(!legends[3].is_visible());
    let volume_text = match &volume {
        Action::Feature(action) => action.summary(),
        _ => unreachable!(),
    };
    assert_eq!(legends[1].text(), volume_text);
    assert_eq!(legends[2].text(), "Shortcut CTRL+M");
    let content = widgets.scroller.child().unwrap();
    for (index, knob) in widgets.encoder_widgets.iter().enumerate() {
        let legend = &legends[index];
        assert!(legend.has_css_class("dial-legend"));
        // Same parent rail as the knob, centered underneath it.
        assert_eq!(legend.parent(), knob.parent());
        if !legend.is_visible() {
            continue;
        }
        assert_eq!(legend.tooltip_text(), Some(legend.text()));
        let knob = knob.compute_bounds(&content).unwrap();
        let below = legend.compute_bounds(&content).unwrap();
        assert!(
            below.y() >= knob.y() + knob.height(),
            "legend sits below the dial"
        );
        assert!(
            (below.x() + below.width() / 2.0 - knob.x() - knob.width() / 2.0).abs() <= 1.0,
            "legend is centered under its dial: {below:?} {knob:?}"
        );
        let rail = legend.parent().unwrap().compute_bounds(&content).unwrap();
        assert!(below.y() + below.height() <= rail.y() + rail.height());
    }

    // Removing the binding clears the legend on the next summary refresh.
    fixture
        .layers
        .borrow_mut()
        .unbind("Base", &Trigger::EncoderClockwise(2))
        .unwrap();
    widgets.binding_ui.refresh_summaries(&fixture.layers);
    assert!(!legends[1].is_visible());
    assert_eq!(legends[2].text(), "Shortcut CTRL+M");
    assert_eq!(
        widgets.touch_status.text(),
        "Touch strip · waiting for input"
    );
    assert!(widgets.touch_status.has_css_class("touch-display"));
    eprintln!("GTK dial legend and touch placeholder assertions executed");
}

#[test]
fn panel_groups_modifiers_options_status_and_appearance() {
    run_gtk_test(assert_panel_grouping);
}

fn assert_panel_grouping() {
    let Some(fixture) = fixture("inspector", |_| {}) else {
        return;
    };
    let widgets = &fixture.widgets;
    let ui = &widgets.binding_ui;
    ui.action_picker.set_selected(3);
    ui.update_action_visibility();
    widgets
        .root
        .allocate(DEFAULT_WIDTH, DEFAULT_HEIGHT, -1, None);
    let content = widgets.scroller.child().unwrap();
    let bounds = |widget: &gtk::Widget| widget.compute_bounds(&content).unwrap();

    // Modifiers: one aligned, linked row of named toggles in Ctrl, Alt, Shift, Super order.
    let modifiers = [&ui.ctrl_mod, &ui.alt_mod, &ui.shift_mod, &ui.super_mod];
    let row = modifiers[0].parent().unwrap();
    assert!(row.has_css_class("linked"));
    let first = bounds(modifiers[0].upcast_ref());
    let mut previous_end = first.x();
    for (button, name) in modifiers.iter().zip(["Ctrl", "Alt", "Shift", "Super"]) {
        assert_eq!(button.parent().as_ref(), Some(&row));
        assert_eq!(button.label().as_deref(), Some(name));
        assert!(button.tooltip_text().unwrap().contains(name));
        let current = bounds(button.upcast_ref());
        assert!(
            (current.y() - first.y()).abs() <= 0.5,
            "{name} shares one row"
        );
        assert!(current.x() >= previous_end - 0.5, "{name} follows in order");
        previous_end = current.x() + current.width();
    }
    ui.ctrl_mod.set_active(true);
    let line = ui.autosave.status();
    assert!(
        line.text().starts_with("Not saved yet: "),
        "{}",
        line.text()
    );
    assert!(
        line.has_css_class("feedback-warning"),
        "unfinished edits stand out"
    );

    // The page return is part of step 3 "When it runs"; live information is in step 2.
    let step = |widget: &gtk::Widget| {
        std::iter::successors(Some(widget.clone()), |widget| widget.parent())
            .find(|widget| widget.has_css_class("step"))
            .map(|step| {
                super::preview_model_tests::descendants_of::<Label>(&step)
                    .into_iter()
                    .find(|label| label.has_css_class("step-title"))
                    .expect("a step title")
                    .text()
                    .to_string()
            })
    };
    assert_eq!(
        step(ui.return_toggle.upcast_ref()).as_deref(),
        Some("When it runs")
    );
    assert_eq!(
        step(ui.info_toggle.upcast_ref()).as_deref(),
        Some("How it looks")
    );
    assert!(!ui.info_toggle.is_ancestor(&sidebar_settings(widgets)));

    // Status: kept as the editor's state, never shown as a line in the window; results
    // show in the toast.
    assert!(!ui.status.has_css_class("muted"));
    assert!(ui.status.has_css_class("binding-status"));
    assert!(ui.status.parent().is_none(), "no inline status line");
    // Undo/Test/Remove stay in the footer below the form.
    let save = find_button(widgets, "Undo");
    let footer = std::iter::successors(save.parent(), |widget| widget.parent())
        .find(|widget| widget.has_css_class("step-footer"))
        .expect("Undo is in the panel's footer");
    // Adding a plugin is in the sidebar's footer, apart from the form's.
    let add_plugin = super::preview_model_tests::descendants_of::<Button>(
        &widgets.feature_runtime.sidebar_root().expect("the sidebar"),
    )
    .into_iter()
    .find(|button| button.has_css_class("sidebar-plugin-add"))
    .expect("the sidebar footer's Add plugin button");
    assert!(!add_plugin.is_ancestor(&footer));

    // The strip's pictures are a part of step 2 with their own heading.
    let appearance = widgets.artwork_section.clone();
    assert_eq!(
        step(appearance.upcast_ref()).as_deref(),
        Some("How it looks")
    );
    let title = appearance
        .first_child()
        .and_downcast::<Label>()
        .expect("the heading");
    assert_eq!(title.text(), "Artwork and touch sections");
    eprintln!("GTK panel grouping assertions executed");
}
