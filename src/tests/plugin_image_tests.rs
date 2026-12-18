//! Plugin default images (odd/tasks/plugin-default-images.md, T2): a key or touch section bound to
//! an enabled plugin action that declares an `image` shows that picture where the user assigned
//! none, on the device and in the window, with button text and plugin values drawn over it and no
//! "More" or plug icon. User artwork and a key's share of a keypad background win; a disabled plugin
//! shows none; nothing is written to the stores.
use super::binding_icon_tests::{bright_pixels, texture_rgb, tree_snapshot};
use super::*;
use sdeck_plus::{
    button_text::ButtonText,
    device_model::{DeviceModel, CLASSIC, PLUS},
    features::FeatureAction,
    plugins::{PluginBinding, PluginRegistry, Settings},
};
use std::collections::{BTreeMap, BTreeSet};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

/// A 10x10 SVG, white on its left half and black on its right half: the edge between them
/// shows the size it was rasterised at.
const SPLIT_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10" viewBox="0 0 10 10"><rect width="10" height="10" fill="#000"/><rect width="5" height="10" fill="#fff"/></svg>"##;

/// The plugin images' green (`#22aa44`), unlike the store fixture's blue artwork.
const GREEN: u32 = 0x22aa44ff;

fn plugin_action(action: &str) -> Action {
    Action::Feature(FeatureAction::Plugin(PluginBinding::new(
        "demo",
        action,
        Settings::new(),
    )))
}

fn scratch(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "plugin-image-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ))
}

/// A 4x4 picture of `color` at `path`.
fn png(path: &Path, color: u32) -> PathBuf {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let image =
        gtk::gdk_pixbuf::Pixbuf::new(gtk::gdk_pixbuf::Colorspace::Rgb, false, 8, 4, 4).unwrap();
    image.fill(color);
    image.savev(path, "png", &[]).unwrap();
    path.to_owned()
}

/// The images the hub hands over for an enabled plugin, by action.
fn images(entries: &[(&str, &Path)]) -> BTreeMap<(String, String), PathBuf> {
    entries
        .iter()
        .map(|(action, path)| {
            (
                ("demo".to_owned(), (*action).to_owned()),
                path.to_path_buf(),
            )
        })
        .collect()
}

/// The artwork UI over scratch stores of `model`, with nothing shown and the device channel kept.
struct Bare {
    root: PathBuf,
    artwork: ArtworkUi,
    hardware: mpsc::Receiver<ArtworkCommand>,
    /// A picture outside the stores, standing in for a plugin's image.
    image: PathBuf,
    /// The user's artwork source.
    source: PathBuf,
}

impl Drop for Bare {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Bare {
    fn new(
        tag: &str,
        model: &'static DeviceModel,
        setup: impl FnOnce(&mut LayerStore, &mut ArtworkStore, &Path),
    ) -> Self {
        let root = scratch(tag);
        let image = png(&root.join("plugin/images/own.png"), GREEN);
        let source = png(&root.join("source.png"), 0x4488ffff);
        let mut layers = LayerStore::open_at_model(root.join("layers"), model).unwrap();
        let mut store =
            ArtworkStore::open_at_for_layer_model(root.join("artwork"), Some("Base"), model)
                .unwrap();
        setup(&mut layers, &mut store, &source);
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
            source,
        }
    }

    /// Refreshes and returns the snapshot sent towards the device.
    fn snapshot(&self) -> Vec<ArtworkCommand> {
        self.artwork.refresh(true);
        latest(&self.hardware)
    }
}

/// The last full snapshot sent towards the device.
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

/// Whether `command` draws `target`; a merged touch section draws its first section.
fn draws(command: &ArtworkCommand, target: ArtworkTarget) -> bool {
    match command {
        ArtworkCommand::Assign { target: shown, .. }
        | ArtworkCommand::Clear { target: shown }
        | ArtworkCommand::ComposeIcon { target: shown, .. }
        | ArtworkCommand::ComposeInfo { target: shown, .. } => *shown == target,
        ArtworkCommand::ComposeButton { key, .. } => target == ArtworkTarget::Keypad(*key),
        ArtworkCommand::ComposeTouchscreenZone { zone, .. } => {
            target == ArtworkTarget::EncoderZone(*zone)
        }
        ArtworkCommand::Merged { command, .. } => draws(command, target),
        ArtworkCommand::Replace(_) => false,
    }
}

/// The commands of `snapshot` that draw `target`.
fn drawing(snapshot: &[ArtworkCommand], target: ArtworkTarget) -> Vec<ArtworkCommand> {
    snapshot
        .iter()
        .filter(|command| draws(command, target))
        .cloned()
        .collect()
}

/// Whether the only command drawing `target` assigns exactly `path`.
fn assigns(snapshot: &[ArtworkCommand], target: ArtworkTarget, path: &Path) -> bool {
    matches!(
        &drawing(snapshot, target)[..],
        [ArtworkCommand::Assign { path: shown, .. }] if shown == path
    )
}

fn shows_plugin_icon(snapshot: &[ArtworkCommand], target: ArtworkTarget) -> bool {
    matches!(
        &drawing(snapshot, target)[..],
        [ArtworkCommand::ComposeIcon {
            icon: BindingIcon::Plugin,
            ..
        }]
    )
}

// ---- the device snapshot ----------------------------------------------------------------------

#[test]
fn keys_and_touch_sections_bound_to_a_plugin_action_show_its_image_instead_of_the_plug_icon() {
    let ui = Bare::new("shown", &PLUS, |layers, _, _| {
        layers
            .bind("Base", Trigger::KeyPress(1), plugin_action("own"))
            .unwrap();
        layers
            .bind("Base", Trigger::KeyPress(2), plugin_action("plain"))
            .unwrap();
        layers
            .bind("Base", Trigger::ZoneTap(2), plugin_action("own"))
            .unwrap();
        layers
            .bind("Base", Trigger::ZonePress(3), plugin_action("own"))
            .unwrap();
    });
    assert!(ui.artwork.set_plugin_images(images(&[("own", &ui.image)])));
    assert!(
        !ui.artwork.set_plugin_images(images(&[("own", &ui.image)])),
        "the same images are no change"
    );
    let before = tree_snapshot(&ui.root);
    let snapshot = ui.snapshot();
    for target in [
        ArtworkTarget::Keypad(1),
        ArtworkTarget::EncoderZone(2),
        ArtworkTarget::EncoderZone(3),
    ] {
        assert!(
            assigns(&snapshot, target, &ui.image),
            "{target:?} shows the plugin image and no icon: {:?}",
            drawing(&snapshot, target)
        );
        assert_eq!(ui.artwork.control_icon("Base", target), None, "{target:?}");
    }
    // An action without an image keeps its icon, and unbound controls stay empty.
    assert!(shows_plugin_icon(&snapshot, ArtworkTarget::Keypad(2)));
    assert!(matches!(
        &drawing(&snapshot, ArtworkTarget::Keypad(3))[..],
        [ArtworkCommand::Clear { .. }]
    ));
    assert!(drawing(&snapshot, ArtworkTarget::EncoderZone(4)).is_empty());

    // The image is never copied into the stores or the data root.
    assert_eq!(tree_snapshot(&ui.root), before);
    let store = ui.artwork.store.borrow();
    for target in [ArtworkTarget::Keypad(1), ArtworkTarget::EncoderZone(2)] {
        assert_eq!(
            store
                .as_ref()
                .unwrap()
                .assigned_path_in_layer("Base", target),
            None
        );
    }
}

#[test]
fn without_its_image_a_plugin_action_shows_the_plug_icon_again() {
    let ui = Bare::new("disabled", &PLUS, |layers, _, _| {
        layers
            .bind("Base", Trigger::KeyPress(1), plugin_action("own"))
            .unwrap();
        layers
            .bind("Base", Trigger::ZoneTap(2), plugin_action("own"))
            .unwrap();
    });
    // Before any plugin is known, and after its plugin is disabled (the hub then hands over
    // no images), the controls look as they always did.
    let before = ui.snapshot();
    ui.artwork.set_plugin_images(images(&[("own", &ui.image)]));
    assert!(assigns(&ui.snapshot(), ArtworkTarget::Keypad(1), &ui.image));
    assert!(ui.artwork.set_plugin_images(BTreeMap::new()));
    let after = ui.snapshot();
    for snapshot in [&before, &after] {
        assert!(shows_plugin_icon(snapshot, ArtworkTarget::Keypad(1)));
        assert!(shows_plugin_icon(snapshot, ArtworkTarget::EncoderZone(2)));
    }
}

#[test]
fn user_artwork_wins_over_a_plugin_image() {
    let mut stored = Vec::new();
    let ui = Bare::new("user-artwork", &PLUS, |layers, store, source| {
        for (trigger, target) in [
            (Trigger::KeyPress(1), ArtworkTarget::Keypad(1)),
            (Trigger::ZoneTap(2), ArtworkTarget::EncoderZone(2)),
        ] {
            layers.bind("Base", trigger, plugin_action("own")).unwrap();
            stored.push((
                target,
                store.assign_in_layer("Base", target, source).unwrap(),
            ));
        }
    });
    ui.artwork.set_plugin_images(images(&[("own", &ui.image)]));
    let snapshot = ui.snapshot();
    for (target, path) in stored {
        assert_ne!(path, ui.source, "the store keeps its own copy");
        assert!(
            assigns(&snapshot, target, &path),
            "{target:?} keeps the user's picture: {:?}",
            drawing(&snapshot, target)
        );
    }
}

#[test]
fn button_text_and_plugin_values_are_drawn_over_a_plugin_image() {
    let text = ButtonText {
        text: "Mute".into(),
        ..Default::default()
    };
    let key_text = text.clone();
    let ui = Bare::new("text-values", &PLUS, |layers, store, _| {
        layers
            .bind("Base", Trigger::KeyPress(1), plugin_action("own"))
            .unwrap();
        store
            .set_button_text_in_layer("Base", ArtworkTarget::Keypad(1), key_text)
            .unwrap();
        layers
            .bind("Base", Trigger::KeyPress(3), plugin_action("show"))
            .unwrap();
        layers
            .bind("Base", Trigger::ZoneTap(4), plugin_action("show"))
            .unwrap();
    });
    let shown = png(&ui.root.join("plugin/images/show.png"), 0xaa2244ff);
    ui.artwork
        .set_plugin_images(images(&[("own", &ui.image), ("show", &shown)]));
    ui.artwork
        .set_plugin_displays(BTreeSet::from([("demo".to_owned(), "show".to_owned())]));
    let snapshot = ui.snapshot();
    assert!(
        matches!(
            &drawing(&snapshot, ArtworkTarget::Keypad(1))[..],
            [ArtworkCommand::ComposeButton { path: Some(path), text: drawn, .. }]
                if *path == ui.image && *drawn == text
        ),
        "{:?}",
        drawing(&snapshot, ArtworkTarget::Keypad(1))
    );
    for target in [ArtworkTarget::Keypad(3), ArtworkTarget::EncoderZone(4)] {
        assert!(
            matches!(
                &drawing(&snapshot, target)[..],
                [ArtworkCommand::ComposeInfo { path: Some(path), .. }] if *path == shown
            ),
            "{target:?} draws its value over the plugin image: {:?}",
            drawing(&snapshot, target)
        );
    }
    // The text editor's picture of the key: the text over the plugin's green.
    let (image, visible) = ui
        .artwork
        .key_text_image("Base", ArtworkTarget::Keypad(1), &text)
        .unwrap();
    assert!(visible);
    let bytes = image.read_pixel_bytes();
    assert_eq!(
        &bytes[..3],
        &[0x22, 0xaa, 0x44],
        "the corner shows the image"
    );
}

#[test]
fn an_indicated_touch_section_draws_its_page_indicator_over_the_plugin_image() {
    let ui = Bare::new("indicated", &PLUS, |layers, store, _| {
        let organization = sdeck_plus::organization::Organization::in_memory(layers);
        layers
            .initialize_touchscreens(&organization, store)
            .unwrap();
        // A second touch page puts a "previous" indicator on section 1.
        layers.create_touchscreen_page("Base").unwrap();
        layers
            .bind("Base", Trigger::ZoneTap(1), plugin_action("own"))
            .unwrap();
    });
    ui.artwork.set_plugin_images(images(&[("own", &ui.image)]));
    let snapshot = ui.snapshot();
    assert!(
        matches!(
            &drawing(&snapshot, ArtworkTarget::EncoderZone(1))[..],
            [ArtworkCommand::ComposeTouchscreenZone { path: Some(path), previous: true, value: None, .. }]
                if *path == ui.image
        ),
        "{:?}",
        drawing(&snapshot, ArtworkTarget::EncoderZone(1))
    );
}

#[test]
fn a_classic_keys_share_of_the_page_background_wins_over_a_plugin_image() {
    let ui = Bare::new("classic", &CLASSIC, |layers, _, _| {
        layers
            .bind("Base", Trigger::KeyPress(1), plugin_action("own"))
            .unwrap();
    });
    ui.artwork.set_plugin_images(images(&[("own", &ui.image)]));
    assert!(
        assigns(&ui.snapshot(), ArtworkTarget::Keypad(1), &ui.image),
        "without a page background the key shows the plugin image"
    );
    let background = png(&ui.root.join("background.png"), 0xff0000ff);
    let asset = ui
        .artwork
        .store
        .borrow_mut()
        .as_mut()
        .unwrap()
        .assign_in_layer("Base", ArtworkTarget::TouchStripBackground, &background)
        .unwrap();
    let share = sdeck_plus::image_output::keypad_background_crop(&CLASSIC, &asset, 1).unwrap();
    let snapshot = ui.snapshot();
    // As before: the plugin's plug icon over the key's share of the background.
    assert!(
        matches!(
            &drawing(&snapshot, ArtworkTarget::Keypad(1))[..],
            [ArtworkCommand::ComposeIcon { icon: BindingIcon::Plugin, path: Some(path), .. }]
                if *path == share
        ),
        "{:?}",
        drawing(&snapshot, ArtworkTarget::Keypad(1))
    );
}

// ---- the plugin hub -------------------------------------------------------------------------

/// A plugins folder with one `demo` plugin: a plugin-wide SVG image, an `own` action with its own
/// PNG image and a `plain` action without one. It never runs.
struct PluginFolder(PathBuf);

impl PluginFolder {
    fn new(tag: &str) -> Self {
        let root = scratch(tag);
        let dir = root.join("demo");
        std::fs::create_dir_all(dir.join("images")).unwrap();
        std::fs::write(
            dir.join("manifest.json"),
            r#"{"id":"demo","version":"1.0.0","protocol_version":1,"name":"Demo","executable":"run",
                "image":"images/plugin.svg",
                "actions":[
                  {"id":"own","name":"Own","controls":["key","touch"],"image":"images/own.png"},
                  {"id":"plain","name":"Plain","controls":["key","touch"]}]}"#,
        )
        .unwrap();
        std::fs::write(dir.join("run"), "#!/bin/sh\nexit 1\n").unwrap();
        std::fs::set_permissions(dir.join("run"), std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(dir.join("images/plugin.svg"), SPLIT_SVG).unwrap();
        png(&dir.join("images/own.png"), GREEN);
        Self(root)
    }

    fn enable(&self) {
        PluginRegistry::open(&self.0)
            .set_enabled("demo", true)
            .unwrap();
    }

    fn image(&self, name: &str) -> PathBuf {
        std::fs::canonicalize(self.0.join("demo/images").join(name)).unwrap()
    }
}

impl Drop for PluginFolder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn the_hub_hands_over_the_images_of_enabled_plugins_only_an_actions_own_first() {
    let folder = PluginFolder::new("hub");
    let hub = plugin_ui::PluginHub::default();
    assert!(hub.action_images().is_empty(), "nothing is loaded yet");
    hub.load(folder.0.clone());
    assert!(
        hub.action_images().is_empty(),
        "a disabled plugin shows none"
    );
    hub.set_enabled("demo", true).unwrap();
    assert_eq!(
        hub.action_images(),
        images(&[
            ("own", &folder.image("own.png")),
            ("plain", &folder.image("plugin.svg")),
        ])
    );
    hub.set_enabled("demo", false).unwrap();
    assert!(hub.action_images().is_empty());
}

// ---- the window and the device ------------------------------------------------------------

#[test]
fn the_window_and_the_device_show_plugin_images_until_the_plugin_is_disabled() {
    run_gtk_test(assert_window_and_device_images);
}

fn assert_window_and_device_images() {
    if !init_gtk_for_test() {
        return;
    }
    gtk::Settings::default()
        .unwrap()
        .set_gtk_enable_animations(false);
    let folder = PluginFolder::new("window");
    folder.enable();
    let root = scratch("window-stores");
    let mut store = LayerStore::open_at_model(root.join("layers"), &PLUS).unwrap();
    store
        .bind("Base", Trigger::KeyPress(1), plugin_action("own"))
        .unwrap();
    store
        .bind("Base", Trigger::KeyPress(2), plugin_action("plain"))
        .unwrap();
    store
        .bind("Base", Trigger::ZoneTap(2), plugin_action("plain"))
        .unwrap();
    let images =
        ArtworkStore::open_at_for_layer_model(root.join("artwork"), Some("Base"), &PLUS).unwrap();
    let layers = Rc::new(RefCell::new(store));
    let (output, hardware) = mpsc::channel();
    let artwork = ArtworkUi {
        store: Rc::new(RefCell::new(Some(images))),
        layers: layers.clone(),
        pictures: Rc::default(),
        output,
        last_layer: Rc::default(),
        chooser_owners: Rc::default(),
        selected_target: Rc::new(Cell::new(ArtworkTarget::Keypad(1))),
        text_editor: Rc::default(),
        info: Rc::default(),
    };
    let (commands, _requests) = mpsc::channel();
    let window = ApplicationWindow::builder()
        .default_width(DEFAULT_WIDTH)
        .default_height(DEFAULT_HEIGHT)
        .build();
    install_style(&window);
    let widgets = build_widgets(window.clone(), layers, artwork.clone(), commands);
    window.set_child(Some(&widgets.root));
    window.present();
    wait_for_frame(&window);
    let hub = widgets.binding_ui.plugins.clone();
    hub.load(folder.0.clone());
    let (events, _monitor) = mpsc::channel();
    let mut worker = widgets
        .feature_runtime
        .start_plugin_values(&events)
        .unwrap()
        .expect("a plugin root is loaded");
    let before = tree_snapshot(&root);

    let snapshot = latest(&hardware);
    let (own, svg) = (folder.image("own.png"), folder.image("plugin.svg"));
    assert!(assigns(&snapshot, ArtworkTarget::Keypad(1), &own));
    assert!(assigns(&snapshot, ArtworkTarget::Keypad(2), &svg));
    assert!(assigns(&snapshot, ArtworkTarget::EncoderZone(2), &svg));
    let picture = |target: ArtworkTarget| {
        artwork
            .pictures
            .borrow()
            .iter()
            .find(|(shown, _)| *shown == target)
            .map(|(_, picture)| picture.clone())
            .unwrap()
    };
    // The window shows the action's own picture, uncovered by the icon.
    let key = picture(ArtworkTarget::Keypad(1));
    assert!(key.is_visible());
    let pixels = texture_rgb(&key);
    assert!(
        pixels.iter().all(|pixel| *pixel == [0x22, 0xaa, 0x44]),
        "key 1 shows only the plugin image"
    );
    // The SVG is drawn at the control's size, so its edge stays sharp.
    for (target, size) in [
        (ArtworkTarget::Keypad(2), (120, 120)),
        (ArtworkTarget::EncoderZone(2), (200, 100)),
    ] {
        let shown = picture(target);
        let paintable = shown.paintable().expect("a picture");
        assert_eq!(
            (paintable.intrinsic_width(), paintable.intrinsic_height()),
            size,
            "{target:?}"
        );
        if target == ArtworkTarget::Keypad(2) {
            let row = &texture_rgb(&shown)[60 * 120..61 * 120];
            assert!(
                row[57].iter().all(|channel| *channel > 245),
                "{:?}",
                row[57]
            );
            assert!(row[62].iter().all(|channel| *channel < 10), "{:?}", row[62]);
        }
    }

    // Disabling the plugin brings the plug icon back, in the window and on the device.
    hub.set_enabled("demo", false).unwrap();
    let snapshot = latest(&hardware);
    for target in [
        ArtworkTarget::Keypad(1),
        ArtworkTarget::Keypad(2),
        ArtworkTarget::EncoderZone(2),
    ] {
        assert!(
            shows_plugin_icon(&snapshot, target),
            "{target:?}: {:?}",
            drawing(&snapshot, target)
        );
    }
    let key = picture(ArtworkTarget::Keypad(1));
    assert!(bright_pixels(&key, 14..64) > 60, "the icon is back");
    assert!(
        !texture_rgb(&key).contains(&[0x22, 0xaa, 0x44]),
        "the plugin image is gone"
    );
    assert_eq!(tree_snapshot(&root), before, "nothing was stored");
    assert!(worker.shutdown());
    window.close();
    drop(widgets);
    let _ = std::fs::remove_dir_all(root);
}
