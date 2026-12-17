//! Merged touch sections in the window and in the pictures it sends
//! (odd/tasks/plugin-presets.md S4, S6, S12): one merged cell in the preview,
//! a touch on any of its sections flashes it, the device snapshot draws it
//! once with its page indicator at its outer edge, and the dials under it
//! draw no live information there. A touch page without merges is as before.
use super::*;
use sdeck_plus::{
    device_model::PLUS,
    features::FeatureAction,
    info::InfoSource,
    layers::SectionSpan,
    organization::Organization,
    plugins::{PluginBinding, QueryOutcome, Settings},
};
use std::collections::{BTreeMap, BTreeSet};

fn pump_until(mut done: impl FnMut() -> bool) {
    let expired = Rc::new(Cell::new(false));
    let flag = expired.clone();
    let timeout = glib::timeout_add_local_once(Duration::from_secs(5), move || flag.set(true));
    let context = glib::MainContext::default();
    while !done() && !expired.get() {
        context.iteration(true);
    }
    assert!(done(), "GTK event was not applied before timeout");
    if !expired.get() {
        timeout.remove();
    }
}

/// The last device snapshot sent so far.
fn latest(hardware: &mpsc::Receiver<ArtworkCommand>) -> Vec<ArtworkCommand> {
    hardware
        .try_iter()
        .filter_map(|command| match command {
            ArtworkCommand::Replace(commands) => Some(commands),
            _ => None,
        })
        .last()
        .expect("a device snapshot")
}

/// The touch section a snapshot command draws, and the last section it
/// covers when it draws a merge.
fn drawn_section(command: &ArtworkCommand) -> Option<(u8, u8)> {
    match command {
        ArtworkCommand::Merged { last, command } => {
            drawn_section(command).map(|(first, _)| (first, *last))
        }
        ArtworkCommand::Assign {
            target: ArtworkTarget::EncoderZone(zone),
            ..
        }
        | ArtworkCommand::Clear {
            target: ArtworkTarget::EncoderZone(zone),
        }
        | ArtworkCommand::ComposeInfo {
            target: ArtworkTarget::EncoderZone(zone),
            ..
        }
        | ArtworkCommand::ComposeIcon {
            target: ArtworkTarget::EncoderZone(zone),
            ..
        }
        | ArtworkCommand::ComposeTouchscreenZone { zone, .. } => Some((*zone, *zone)),
        _ => None,
    }
}

fn plugin(action: &str) -> PluginBinding {
    PluginBinding::new("demo", action, Settings::new())
}

fn plugin_action(action: &str) -> Action {
    Action::Feature(FeatureAction::Plugin(plugin(action)))
}

/// The artwork UI over scratch Stream Deck + stores with one touch page and
/// no window; the device channel is kept.
struct Bare {
    root: std::path::PathBuf,
    artwork: ArtworkUi,
    hardware: mpsc::Receiver<ArtworkCommand>,
    /// A picture outside the stores, standing in for a plugin's image.
    image: std::path::PathBuf,
}

impl Drop for Bare {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Bare {
    fn new(tag: &str) -> Self {
        let root = std::env::temp_dir().join(format!(
            "merged-sections-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut layers = LayerStore::open_at_model(&root, &PLUS).unwrap();
        let organization = Organization::open_at(&root, &layers).unwrap();
        let mut store =
            ArtworkStore::open_at_for_layer_model(&root, Some(layers.active()), &PLUS).unwrap();
        layers
            .initialize_touchscreens(&organization, &mut store)
            .unwrap();
        let image = root.join("plugin-image.png");
        let picture =
            gtk::gdk_pixbuf::Pixbuf::new(gtk::gdk_pixbuf::Colorspace::Rgb, false, 8, 4, 4).unwrap();
        picture.fill(0x22aa44ff);
        picture.savev(&image, "png", &[]).unwrap();
        let (output, hardware) = mpsc::channel();
        let artwork = ArtworkUi {
            store: Rc::new(RefCell::new(Some(store))),
            layers: Rc::new(RefCell::new(layers)),
            pictures: Rc::default(),
            output,
            last_layer: Rc::default(),
            chooser_owners: Rc::default(),
            selected_target: Rc::new(Cell::new(ArtworkTarget::Keypad(1))),
            text_editor: Rc::default(),
            info: Rc::default(),
        };
        Self {
            root,
            artwork,
            hardware,
            image,
        }
    }

    /// Refreshes and returns the snapshot sent towards the device.
    fn snapshot(&self) -> Vec<ArtworkCommand> {
        self.artwork.refresh(true);
        latest(&self.hardware)
    }
}

/// S6: a merged section shows its own tap's or hold's plugin value and
/// default image, drawn across the merge; the plugin values of the dials
/// under it are not drawn there, while a dial outside it still shows its own.
#[test]
fn a_merged_section_shows_its_own_plugin_value_and_image_never_the_dials_under_it() {
    let ui = Bare::new("plugin");
    {
        let mut layers = ui.artwork.layers.borrow_mut();
        for dial in [2, 3, 4] {
            layers
                .bind("Base", Trigger::EncoderPress(dial), plugin_action("show"))
                .unwrap();
        }
    }
    ui.artwork
        .set_plugin_displays(BTreeSet::from([("demo".to_owned(), "show".to_owned())]));
    ui.artwork.set_plugin_images(BTreeMap::from([(
        ("demo".to_owned(), "own".to_owned()),
        ui.image.clone(),
    )]));
    let zone = ArtworkTarget::EncoderZone;
    // Before the merge each dial's value shows on its own section.
    assert_eq!(
        ui.artwork.plugin_targets("Base"),
        [
            (zone(2), plugin("show")),
            (zone(3), plugin("show")),
            (zone(4), plugin("show"))
        ]
    );
    {
        let mut layers = ui.artwork.layers.borrow_mut();
        layers.merge_sections("Base", 2, 3).unwrap();
        layers
            .bind("Base", Trigger::ZonePress(2), plugin_action("own"))
            .unwrap();
    }
    assert_eq!(
        ui.artwork.plugin_targets("Base"),
        [(zone(4), plugin("show"))]
    );
    // The merge shows its own hold's default image, at the merged width.
    let snapshot = ui.snapshot();
    let merged: Vec<_> = snapshot
        .iter()
        .filter(|command| drawn_section(command).is_some_and(|(first, _)| first != 1))
        .collect();
    assert!(
        matches!(
            &merged[..],
            [ArtworkCommand::Merged { last: 3, command }, ArtworkCommand::ComposeInfo { target: ArtworkTarget::EncoderZone(4), .. }]
                if matches!(
                    command.as_ref(),
                    ArtworkCommand::Assign { target: ArtworkTarget::EncoderZone(2), path }
                        if *path == ui.image
                )
        ),
        "{merged:?}"
    );
    // A dial's answer for a section under the merge is not drawn.
    ui.artwork.update_plugin_value(
        "Base".into(),
        zone(3),
        plugin("show"),
        Ok(QueryOutcome {
            headline: "dial".into(),
            detail: None,
            level: None,
        }),
    );
    assert_eq!(ui.hardware.try_iter().count(), 0);
    // Its own tap's value shows across the merge.
    ui.artwork
        .layers
        .borrow_mut()
        .bind("Base", Trigger::ZoneTap(2), plugin_action("show"))
        .unwrap();
    assert_eq!(
        ui.artwork.plugin_targets("Base"),
        [(zone(2), plugin("show")), (zone(4), plugin("show"))]
    );
    ui.artwork.update_plugin_value(
        "Base".into(),
        zone(2),
        plugin("show"),
        Ok(QueryOutcome {
            headline: "Live".into(),
            detail: None,
            level: None,
        }),
    );
    let sent: Vec<_> = ui.hardware.try_iter().collect();
    assert!(
        matches!(
            &sent[..],
            [ArtworkCommand::Merged { last: 3, command }]
                if matches!(
                    command.as_ref(),
                    ArtworkCommand::ComposeInfo { target: ArtworkTarget::EncoderZone(2), value, .. }
                        if value.headline == "Live"
                )
        ),
        "{sent:?}"
    );
}

#[test]
fn a_merged_section_is_one_cell_and_one_picture_and_flashes_as_one() {
    run_gtk_test(assert_merged_section_in_the_window);
}

fn assert_merged_section_in_the_window() {
    if !init_gtk_for_test() {
        assert!(
            std::env::var_os("DISPLAY").is_none() && std::env::var_os("WAYLAND_DISPLAY").is_none(),
            "GTK initialization failed despite an advertised display"
        );
        return;
    }
    gtk::Settings::default()
        .unwrap()
        .set_gtk_enable_animations(false);
    let root = std::env::temp_dir().join(format!(
        "merged-sections-ui-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let mut store = LayerStore::open_at_model(&root, &PLUS).unwrap();
    let organization = Organization::open_at(&root, &store).unwrap();
    let mut images =
        ArtworkStore::open_at_for_layer_model(&root, Some(store.active()), &PLUS).unwrap();
    store
        .initialize_touchscreens(&organization, &mut images)
        .unwrap();
    let first_page = store.touchscreen_owner("Base").unwrap().to_owned();
    // A second touch page: the first one shows the next-page indicator.
    let plain_page = store.create_touchscreen_page("Base").unwrap();
    assert!(store.select_touchscreen_page("Base", &first_page));
    store
        .bind("Base", Trigger::ZoneTap(3), Action::Emit("merged".into()))
        .unwrap();
    for dial in [1, 4] {
        store
            .bind(
                "Base",
                Trigger::EncoderPress(dial),
                Action::Emit("dial".into()),
            )
            .unwrap();
        store
            .set_info(
                "Base",
                &Trigger::EncoderPress(dial),
                Some(InfoSource::Clock),
            )
            .unwrap();
    }
    store.merge_sections("Base", 3, 4).unwrap();
    let layers = Rc::new(RefCell::new(store));
    let (output, hardware) = mpsc::channel();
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
        .default_width(1000)
        .default_height(700)
        .build();
    install_style(&window);
    let (layer_sender, _layer_commands) = mpsc::channel();
    let widgets = build_widgets(
        window.clone(),
        layers.clone(),
        artwork.clone(),
        layer_sender,
    );
    let stage = gtk::Fixed::new();
    widgets.root.set_size_request(1000, 700);
    stage.put(&widgets.root, 0.0, 0.0);
    window.set_child(Some(&stage));
    window.present();
    artwork.refresh(true);
    wait_for_frame(&window);
    let zones = widgets.zone_widgets.clone();
    assert_eq!(zones.len(), 4);

    // The device draws the merge once, as its first section, with the
    // next-page indicator its last section had; the dial under it draws no
    // reading there, the dial of an unmerged section still does.
    let snapshot = latest(&hardware);
    let sections: Vec<_> = snapshot.iter().filter_map(drawn_section).collect();
    assert!(sections.contains(&(3, 4)), "{sections:?}");
    assert!(
        sections.iter().all(|(first, _)| *first != 4),
        "{sections:?}"
    );
    let merged = snapshot
        .iter()
        .find_map(|command| match command {
            ArtworkCommand::Merged { last: 4, command } => Some(command.as_ref().clone()),
            _ => None,
        })
        .unwrap();
    assert!(
        matches!(
            merged,
            ArtworkCommand::ComposeIcon {
                target: ArtworkTarget::EncoderZone(3),
                previous: false,
                next: true,
                ..
            }
        ),
        "{merged:?}"
    );
    assert!(snapshot.iter().any(|command| matches!(
        command,
        ArtworkCommand::ComposeInfo {
            target: ArtworkTarget::EncoderZone(1),
            ..
        }
    )));
    assert!(!snapshot.iter().any(|command| matches!(
        command,
        ArtworkCommand::ComposeInfo {
            target: ArtworkTarget::EncoderZone(3 | 4),
            ..
        }
    )));

    // The preview draws one cell over sections 3 and 4.
    assert!(zones[2].is_visible() && !zones[3].is_visible());
    assert_eq!(zones[0].width(), zones[1].width());
    assert_eq!(zones[2].width(), 2 * zones[0].width());
    let merged_bounds = zones[2].compute_bounds(&zones[0]).unwrap();
    assert_eq!(merged_bounds.x() as i32, 2 * zones[0].width());
    // Its picture (binding icon and page indicator) is drawn at the merged width.
    let width = |target| {
        artwork
            .pictures
            .borrow()
            .iter()
            .find(|(shown, _)| *shown == target)
            .and_then(|(_, picture)| picture.paintable())
            .map(|paintable| paintable.intrinsic_width())
    };
    assert_eq!(width(ArtworkTarget::EncoderZone(3)), Some(400));
    assert_eq!(width(ArtworkTarget::EncoderZone(1)), Some(200));

    // A touch on the last section flashes the merge.
    let (events, receiver) = mpsc::channel();
    let (layer_sender, _layer_commands) = mpsc::channel();
    let polling = start_event_updates(
        widgets,
        receiver,
        layers.clone(),
        artwork.clone(),
        layer_sender,
        events.clone(),
    );
    let touch = |x: u16| {
        events
            .send(MonitorEvent::Input {
                device: sdeck_plus::event_api::DeviceId::from_path("sim"),
                model: &PLUS,
                event: protocol::Event::TouchTap { x, y: 50 },
            })
            .unwrap()
    };
    touch(700);
    pump_until(|| zones[2].has_css_class("control-touched"));
    assert!(!zones[3].has_css_class("control-touched"));
    pump_until(|| !zones[2].has_css_class("control-touched"));

    // A touch page without merges shows four equal sections, sends no
    // merged picture and flashes the section touched, as before.
    assert!(layers
        .borrow_mut()
        .select_touchscreen_page("Base", &plain_page));
    artwork.refresh(true);
    wait_for_frame(&window);
    assert!(zones.iter().all(|zone| zone.is_visible()));
    assert!(zones.iter().all(|zone| zone.width() == zones[0].width()));
    let snapshot = latest(&hardware);
    assert!(!snapshot
        .iter()
        .any(|command| matches!(command, ArtworkCommand::Merged { .. })));
    assert_eq!(
        layers.borrow().merged_sections("Base"),
        &[] as &[SectionSpan]
    );
    touch(700);
    pump_until(|| zones[3].has_css_class("control-touched"));
    assert!(!zones[2].has_css_class("control-touched"));

    polling.remove();
    window.close();
    let _ = std::fs::remove_dir_all(root);
}
