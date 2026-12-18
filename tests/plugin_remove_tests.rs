//! Removing an installed plugin (odd/tasks/plugin-remove.md S4-S6), through the public library
//! API: every binding of the plugin leaves a `LayerStore` (S4), and the plugin folder and its
//! config folder are removed without following symbolic links (S5, S6). Only scratch folders
//! under the system temp dir are used.

use sdeck_plus::{
    device_model::{DeviceModel, NEO, PLUS},
    features::{FeatureAction, MultiStep},
    info::InfoSource,
    layers::{Action, LayerStore, PageReturn, PluginBindingCounts, SwipeDirection, Trigger},
    local_artwork::ArtworkStore,
    organization::Organization,
    plugins::{
        install, plugin_config_folder, remove, stage, CancelToken, InstallMode, PluginBinding,
        PluginRegistry, PluginSource, RemoveError, Removed, Settings, StageOptions,
    },
};
use serde_json::json;
use std::{
    fs, io,
    os::unix::fs::{symlink, PermissionsExt},
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

static NEXT: AtomicUsize = AtomicUsize::new(0);

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "sdeck-plugin-remove-{}-{name}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn plugins(&self) -> PathBuf {
        self.0.join("data/sdeck-plus/plugins")
    }

    /// The app's config folder, `<config home>/sdeck-plus`.
    fn config(&self) -> PathBuf {
        self.0.join("config/sdeck-plus")
    }

    fn outside(&self) -> PathBuf {
        self.0.join("outside")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

// ---------------------------------------------------------------------------
// S4: bindings
// ---------------------------------------------------------------------------

const GONE: &str = "gone";
const OTHER: &str = "other";

fn plugin(id: &str, action: &str) -> Action {
    let mut settings = Settings::new();
    settings.insert("channel".into(), json!("general"));
    Action::Feature(FeatureAction::Plugin(PluginBinding::new(
        id, action, settings,
    )))
}

fn emit(text: &str) -> Action {
    Action::Emit(text.into())
}

fn multi(steps: Vec<MultiStep>) -> Action {
    Action::Feature(FeatureAction::Multi { steps })
}

fn step(action: Action) -> MultiStep {
    MultiStep::Action(action)
}

fn wait(milliseconds: u32) -> MultiStep {
    MultiStep::Wait { milliseconds }
}

fn back(seconds: u32) -> Option<PageReturn> {
    Some(PageReturn {
        layer: "Second".into(),
        seconds,
    })
}

/// A Stream Deck + store with keypad pages `Base` and `Second`, two touch pages for `Base` (the
/// first one unselected) and a merged section 1-2 on the selected one. With `gone`, the bindings
/// of plugin `gone` are there too; without it, the store is what removing them must leave.
fn build(root: &Path, gone: bool) -> LayerStore {
    let mut layers = LayerStore::open_at_model(root, &PLUS).unwrap();
    layers.create("Second").unwrap();
    let organization = Organization::open_at(root, &layers).unwrap();
    let mut artwork =
        ArtworkStore::open_at_for_layer_model(root, Some(layers.active()), &PLUS).unwrap();
    layers
        .initialize_touchscreens(&organization, &mut artwork)
        .unwrap();
    let unselected = layers.touchscreen_owner("Base").unwrap().to_owned();
    let selected = layers.create_touchscreen_page("Base").unwrap();
    assert_eq!(layers.touchscreen_owner("Base"), Some(selected.as_str()));
    layers.merge_sections("Base", 1, 2).unwrap();

    let bind = |layers: &mut LayerStore, layer: &str, trigger: Trigger, action: Action| {
        layers.bind(layer, trigger, action).unwrap();
    };
    // Kept everywhere: other plugins and other actions, with their returns and information.
    bind(
        &mut layers,
        "Base",
        Trigger::KeyPress(2),
        plugin(OTHER, "a"),
    );
    bind(&mut layers, "Base", Trigger::KeyPress(3), emit("keep"));
    layers
        .set_return("Base", &Trigger::KeyPress(3), back(4))
        .unwrap();
    layers
        .set_info("Base", &Trigger::KeyPress(3), Some(InfoSource::Clock))
        .unwrap();
    let untouched = multi(vec![step(plugin(OTHER, "b")), wait(20), step(emit("y"))]);
    bind(&mut layers, "Base", Trigger::KeyPress(5), untouched);
    // Only the plugin's steps go: the other steps and waits stay in order.
    let partial = if gone {
        multi(vec![
            step(emit("x")),
            step(plugin(GONE, "b")),
            wait(100),
            step(plugin(OTHER, "c")),
        ])
    } else {
        multi(vec![step(emit("x")), wait(100), step(plugin(OTHER, "c"))])
    };
    bind(&mut layers, "Base", Trigger::KeyPress(4), partial);
    layers
        .set_return("Base", &Trigger::KeyPress(4), back(6))
        .unwrap();
    bind(
        &mut layers,
        "Second",
        Trigger::KeyPress(2),
        Action::SwitchLayer("Base".into()),
    );
    bind(
        &mut layers,
        &unselected,
        Trigger::EncoderClockwise(3),
        emit("turn"),
    );
    bind(
        &mut layers,
        "Base",
        Trigger::EncoderCounterClockwise(2),
        plugin(OTHER, "d"),
    );
    bind(&mut layers, "Base", Trigger::ZonePress(1), emit("merged"));
    layers
        .set_info("Base", &Trigger::ZonePress(1), Some(InfoSource::Clock))
        .unwrap();
    bind(
        &mut layers,
        "Base",
        Trigger::TouchSwipe(SwipeDirection::Left),
        plugin(OTHER, "e"),
    );
    if !gone {
        return layers;
    }
    // Keypad: a key, a key hold, and a multi action made only of the plugin's steps; returns
    // and information of the deleted triggers go with them.
    bind(&mut layers, "Base", Trigger::KeyPress(1), plugin(GONE, "a"));
    layers
        .set_return("Base", &Trigger::KeyPress(1), back(5))
        .unwrap();
    layers
        .set_info("Base", &Trigger::KeyPress(1), Some(InfoSource::Clock))
        .unwrap();
    bind(
        &mut layers,
        "Base",
        Trigger::KeyHold(1),
        plugin(GONE, "hold"),
    );
    let only_gone = multi(vec![
        step(plugin(GONE, "a")),
        wait(50),
        step(plugin(GONE, "b")),
    ]);
    bind(&mut layers, "Base", Trigger::KeyHold(2), only_gone);
    layers
        .set_return("Base", &Trigger::KeyHold(2), back(7))
        .unwrap();
    bind(
        &mut layers,
        "Second",
        Trigger::KeyPress(1),
        plugin(GONE, "a"),
    );
    // The unselected touch page.
    bind(
        &mut layers,
        &unselected,
        Trigger::ZoneTap(2),
        plugin(GONE, "tap"),
    );
    layers
        .set_info(&unselected, &Trigger::ZoneTap(2), Some(InfoSource::Clock))
        .unwrap();
    bind(
        &mut layers,
        &unselected,
        Trigger::EncoderPress(3),
        plugin(GONE, "press"),
    );
    // The selected touch page: dial presses and turns, the merged section, a section hold and
    // the whole strip.
    bind(
        &mut layers,
        "Base",
        Trigger::EncoderPress(1),
        plugin(GONE, "press"),
    );
    layers
        .set_info("Base", &Trigger::EncoderPress(1), Some(InfoSource::Clock))
        .unwrap();
    bind(
        &mut layers,
        "Base",
        Trigger::EncoderClockwise(2),
        plugin(GONE, "up"),
    );
    bind(
        &mut layers,
        "Base",
        Trigger::Rotation(4, 2),
        plugin(GONE, "fast"),
    );
    bind(
        &mut layers,
        "Base",
        Trigger::ZoneTap(1),
        plugin(GONE, "merged"),
    );
    layers
        .set_return("Base", &Trigger::ZoneTap(1), back(3))
        .unwrap();
    layers
        .set_info("Base", &Trigger::ZoneTap(1), Some(InfoSource::Clock))
        .unwrap();
    bind(
        &mut layers,
        "Base",
        Trigger::ZonePress(3),
        plugin(GONE, "hold"),
    );
    bind(
        &mut layers,
        "Base",
        Trigger::TouchTap,
        plugin(GONE, "strip"),
    );
    layers
}

fn read(root: &Path, name: &str) -> Vec<u8> {
    fs::read(root.join(name)).unwrap()
}

const EVERYWHERE: PluginBindingCounts = PluginBindingCounts {
    // Base: k1, kh1, kh2; Second: k1; unselected page: ztap 2, b 3; selected page: b 1,
    // r 2 +, r 4 2, ztap 1 (merged), zpress 3, tap.
    deleted: 12,
    // Base k4 loses one step.
    changed: 1,
    // Base, Second and both touch pages.
    pages: 4,
};

#[test]
fn every_binding_of_the_plugin_leaves_every_page_and_the_rest_stays_byte_identical() {
    let removed = Scratch::new("bindings");
    let expected = Scratch::new("expected");
    build(&removed.0, true).persist().unwrap();
    build(&expected.0, false).persist().unwrap();

    // Opened from disk, as for a model whose session is not open.
    let mut layers = LayerStore::open_at_model(&removed.0, &PLUS).unwrap();
    assert!(
        layers.diagnostics().is_empty(),
        "{:?}",
        layers.diagnostics()
    );
    let other = layers.count_plugin_bindings(OTHER);
    assert_eq!(
        other,
        PluginBindingCounts {
            deleted: 3,
            changed: 2,
            pages: 2
        }
    );
    assert_eq!(layers.count_plugin_bindings(GONE), EVERYWHERE);
    assert_eq!(layers.remove_plugin_bindings(GONE).unwrap(), EVERYWHERE);
    assert!(layers.count_plugin_bindings(GONE).is_empty());
    assert_eq!(layers.count_plugin_bindings(OTHER), other);
    assert_eq!(
        layers.remove_plugin_bindings(GONE).unwrap(),
        PluginBindingCounts::default(),
        "a second removal finds nothing"
    );
    assert_eq!(layers.binding("Base", &Trigger::KeyPress(1)), None);
    assert_eq!(layers.page_return("Base", &Trigger::KeyPress(1)), None);
    assert_eq!(layers.info_source("Base", &Trigger::KeyPress(1)), None);
    assert_eq!(
        layers.binding("Base", &Trigger::KeyPress(4)),
        Some(multi(vec![
            step(emit("x")),
            wait(100),
            step(plugin(OTHER, "c"))
        ]))
    );
    assert_eq!(layers.page_return("Base", &Trigger::KeyPress(4)), back(6));
    assert_eq!(layers.page_return("Base", &Trigger::KeyPress(3)), back(4));

    layers.persist().unwrap();
    assert_eq!(
        String::from_utf8(read(&removed.0, "layers.conf")).unwrap(),
        String::from_utf8(read(&expected.0, "layers.conf")).unwrap()
    );
    assert_eq!(
        String::from_utf8(read(&removed.0, "touchscreen.json")).unwrap(),
        String::from_utf8(read(&expected.0, "touchscreen.json")).unwrap()
    );
    let reopened = LayerStore::open_at_model(&removed.0, &PLUS).unwrap();
    assert!(
        reopened.diagnostics().is_empty(),
        "{:?}",
        reopened.diagnostics()
    );
    assert!(reopened.count_plugin_bindings(GONE).is_empty());
    assert_eq!(reopened.count_plugin_bindings(OTHER), other);
}

#[test]
fn removing_in_a_live_store_covers_selected_and_unselected_touch_pages() {
    let scratch = Scratch::new("live");
    let mut layers = build(&scratch.0, true);
    assert_eq!(layers.count_plugin_bindings(GONE), EVERYWHERE);
    assert_eq!(layers.remove_plugin_bindings(GONE).unwrap(), EVERYWHERE);
    for page in layers.configurations() {
        for (trigger, action) in &page.bindings {
            assert!(
                !action.leaves().into_iter().any(|leaf| matches!(
                    leaf,
                    Action::Feature(FeatureAction::Plugin(binding)) if binding.plugin_id == GONE
                )),
                "{} {trigger:?}",
                page.name
            );
        }
        assert!(page
            .returns
            .keys()
            .all(|key| page.bindings.contains_key(key)));
        assert!(page
            .displays
            .keys()
            .all(|key| page.bindings.contains_key(key)));
    }
    // The merge itself stays.
    assert_eq!(layers.merged_sections("Base").len(), 1);
    assert_eq!(
        layers.binding("Base", &Trigger::ZonePress(1)),
        Some(emit("merged"))
    );
}

#[test]
fn neo_touch_buttons_lose_the_plugin_and_keep_the_window() {
    let scratch = Scratch::new("neo");
    let neo: &'static DeviceModel = &NEO;
    let mut layers = LayerStore::open_at_model(&scratch.0, neo).unwrap();
    layers
        .bind("Base", Trigger::TouchButton(1), plugin(GONE, "a"))
        .unwrap();
    layers
        .bind("Base", Trigger::TouchButton(2), plugin(OTHER, "a"))
        .unwrap();
    layers
        .bind("Base", Trigger::KeyPress(1), plugin(GONE, "b"))
        .unwrap();
    layers.bind("Base", Trigger::Window, Action::None).unwrap();
    layers
        .set_info("Base", &Trigger::Window, Some(InfoSource::Clock))
        .unwrap();
    layers.persist().unwrap();

    let mut reopened = LayerStore::open_at_model(&scratch.0, neo).unwrap();
    let counts = PluginBindingCounts {
        deleted: 2,
        changed: 0,
        pages: 1,
    };
    assert_eq!(reopened.count_plugin_bindings(GONE), counts);
    assert_eq!(reopened.remove_plugin_bindings(GONE).unwrap(), counts);
    reopened.persist().unwrap();
    let after = LayerStore::open_at_model(&scratch.0, neo).unwrap();
    assert_eq!(after.binding("Base", &Trigger::TouchButton(1)), None);
    assert_eq!(after.binding("Base", &Trigger::KeyPress(1)), None);
    assert_eq!(
        after.binding("Base", &Trigger::TouchButton(2)),
        Some(plugin(OTHER, "a"))
    );
    assert_eq!(after.binding("Base", &Trigger::Window), Some(Action::None));
    assert_eq!(
        after.info_source("Base", &Trigger::Window),
        Some(InfoSource::Clock)
    );
}

#[test]
fn a_store_that_cannot_be_saved_refuses_and_keeps_its_bindings() {
    // Invalid touchscreen configuration.
    let scratch = Scratch::new("invalid-touch");
    let mut layers = LayerStore::open_at_model(&scratch.0, &PLUS).unwrap();
    layers
        .bind("Base", Trigger::KeyPress(1), plugin(GONE, "a"))
        .unwrap();
    layers.persist().unwrap();
    fs::write(scratch.0.join("touchscreen.json"), b"{ not json").unwrap();
    let before = read(&scratch.0, "layers.conf");
    let mut broken = LayerStore::open_at_model(&scratch.0, &PLUS).unwrap();
    assert!(!broken.diagnostics().is_empty());
    let error = broken.remove_plugin_bindings(GONE).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidData, "{error}");
    assert_eq!(
        broken.binding("Base", &Trigger::KeyPress(1)),
        Some(plugin(GONE, "a"))
    );
    assert_eq!(read(&scratch.0, "layers.conf"), before);
    assert_eq!(read(&scratch.0, "touchscreen.json"), b"{ not json");

    // A layer configuration this build cannot read.
    let scratch = Scratch::new("invalid-layers");
    fs::write(scratch.0.join("layers.conf"), "streamdeck-layers-v999\n").unwrap();
    let mut unreadable = LayerStore::open_at_model(&scratch.0, &PLUS).unwrap();
    assert!(!unreadable.diagnostics().is_empty());
    assert_eq!(
        unreadable.remove_plugin_bindings(GONE).unwrap_err().kind(),
        io::ErrorKind::InvalidData
    );
    assert_eq!(read(&scratch.0, "layers.conf"), b"streamdeck-layers-v999\n");
}

/// A Stream Deck + root with touch pages only: `touchscreen.json` and no `layers.conf` (its
/// keypad pages were never saved, or `layers.conf` was deleted by hand). Two touch pages, the
/// second selected; with `gone`, plugin `gone` is on both of them.
fn touch_only(root: &Path, gone: bool) {
    let mut layers = LayerStore::open_at_model(root, &PLUS).unwrap();
    let organization = Organization::open_at(root, &layers).unwrap();
    let mut artwork =
        ArtworkStore::open_at_for_layer_model(root, Some(layers.active()), &PLUS).unwrap();
    layers
        .initialize_touchscreens(&organization, &mut artwork)
        .unwrap();
    let first = layers.touchscreen_owner("Base").unwrap().to_owned();
    layers.create_touchscreen_page("Base").unwrap();
    let bind = |layers: &mut LayerStore, layer: &str, trigger: Trigger, action: Action| {
        layers.bind(layer, trigger, action).unwrap();
    };
    bind(&mut layers, "Base", Trigger::ZoneTap(2), plugin(OTHER, "a"));
    bind(&mut layers, "Base", Trigger::TouchTap, emit("keep"));
    if gone {
        bind(&mut layers, &first, Trigger::ZoneTap(1), plugin(GONE, "a"));
        bind(
            &mut layers,
            "Base",
            Trigger::EncoderPress(1),
            plugin(GONE, "press"),
        );
    }
    layers.persist().unwrap();
    fs::remove_file(root.join("layers.conf")).unwrap();
}

/// The names of the files in `root`.
fn names(root: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(root)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn a_root_with_touch_pages_only_is_saved_without_creating_a_layer_configuration() {
    let removed = Scratch::new("touch-only");
    let expected = Scratch::new("touch-only-expected");
    touch_only(&removed.0, true);
    touch_only(&expected.0, false);
    let before = names(&removed.0);
    assert!(before.contains(&"touchscreen.json".to_owned()));
    assert!(!before.contains(&"layers.conf".to_owned()), "{before:?}");

    let mut layers = LayerStore::open_at_model(&removed.0, &PLUS).unwrap();
    assert!(
        layers.diagnostics().is_empty(),
        "{:?}",
        layers.diagnostics()
    );
    let counts = PluginBindingCounts {
        deleted: 2,
        changed: 0,
        pages: 2,
    };
    assert_eq!(layers.remove_plugin_bindings(GONE).unwrap(), counts);
    layers.persist_existing().unwrap();

    assert_eq!(names(&removed.0), before, "no file is created or deleted");
    // touchscreen.json lost the plugin's bindings and nothing else (the selected page included).
    assert_eq!(
        String::from_utf8(read(&removed.0, "touchscreen.json")).unwrap(),
        String::from_utf8(read(&expected.0, "touchscreen.json")).unwrap()
    );
    let reopened = LayerStore::open_at_model(&removed.0, &PLUS).unwrap();
    assert!(reopened.diagnostics().is_empty());
    assert!(reopened.count_plugin_bindings(GONE).is_empty());
    assert_eq!(reopened.count_plugin_bindings(OTHER).deleted, 1);
}

#[test]
fn a_root_with_touch_pages_only_still_records_keypad_changes() {
    let scratch = Scratch::new("touch-only-keypad");
    touch_only(&scratch.0, true);
    let touch = read(&scratch.0, "touchscreen.json");
    let mut layers = LayerStore::open_at_model(&scratch.0, &PLUS).unwrap();
    layers
        .bind("Base", Trigger::KeyPress(1), emit("key"))
        .unwrap();

    // Not a removal: a keypad binding is never dropped for want of a layers.conf.
    layers.persist_existing().unwrap();
    let reopened = LayerStore::open_at_model(&scratch.0, &PLUS).unwrap();
    assert_eq!(
        reopened.binding("Base", &Trigger::KeyPress(1)),
        Some(emit("key"))
    );
    assert_eq!(read(&scratch.0, "touchscreen.json"), touch);
}

#[test]
fn a_root_with_both_files_is_saved_as_persist_saves_it() {
    let removed = Scratch::new("both-files");
    let expected = Scratch::new("both-files-expected");
    build(&removed.0, true).persist().unwrap();
    build(&expected.0, false).persist().unwrap();

    let mut layers = LayerStore::open_at_model(&removed.0, &PLUS).unwrap();
    assert_eq!(layers.remove_plugin_bindings(GONE).unwrap(), EVERYWHERE);
    layers.persist_existing().unwrap();

    for name in ["layers.conf", "touchscreen.json"] {
        assert_eq!(
            String::from_utf8(read(&removed.0, name)).unwrap(),
            String::from_utf8(read(&expected.0, name)).unwrap(),
            "{name}"
        );
    }
    assert_eq!(names(&removed.0), names(&expected.0));
}

// ---------------------------------------------------------------------------
// S5, S6: plugin folder and config folder
// ---------------------------------------------------------------------------

fn manifest(id: &str) -> String {
    json!({
        "id": id, "version": "1.0.0", "protocol_version": 1, "name": "Fixture",
        "executable": "run",
        "actions": [{"id": "go", "name": "Go", "controls": ["key"]}]
    })
    .to_string()
}

/// A valid plugin folder at `dir`.
fn write_plugin(dir: &Path, id: &str) {
    fs::create_dir_all(dir.join("lib")).unwrap();
    fs::write(dir.join("manifest.json"), manifest(id)).unwrap();
    fs::write(dir.join("run"), "#!/bin/sh\nexit 0\n").unwrap();
    fs::set_permissions(dir.join("run"), fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(dir.join("lib/helper.py"), "x\n").unwrap();
}

/// Installs `id` under the scratch plugins root and gives it a config folder with a token.
fn installed(scratch: &Scratch, id: &str, enabled: bool) -> PathBuf {
    write_plugin(&scratch.plugins().join(id), id);
    if enabled {
        PluginRegistry::open(scratch.plugins())
            .set_enabled(id, true)
            .unwrap();
    }
    let config = plugin_config_folder(&scratch.config(), id);
    fs::create_dir_all(&config).unwrap();
    fs::write(config.join("token"), "secret").unwrap();
    config
}

fn missing(path: &Path) -> bool {
    fs::symlink_metadata(path).is_err_and(|error| error.kind() == io::ErrorKind::NotFound)
}

fn hidden(root: &Path) -> Vec<String> {
    fs::read_dir(root)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with('.'))
        .collect()
}

fn enabled_list(root: &Path) -> serde_json::Value {
    serde_json::from_slice::<serde_json::Value>(&fs::read(root.join("plugins.json")).unwrap())
        .unwrap()["enabled"]
        .clone()
}

#[test]
fn an_enabled_plugin_is_disabled_and_its_folder_and_config_folder_are_deleted() {
    let scratch = Scratch::new("enabled");
    let config = installed(&scratch, GONE, true);
    let kept_config = installed(&scratch, OTHER, true);
    assert_eq!(enabled_list(&scratch.plugins()), json!([GONE, OTHER]));

    let removed = remove(GONE, &scratch.plugins(), &scratch.config()).unwrap();
    assert_eq!(
        removed,
        Removed {
            id: GONE.into(),
            folder: scratch.plugins().join(GONE),
            disabled: true,
            config_folder: Some(config.clone()),
        }
    );
    assert!(missing(&scratch.plugins().join(GONE)));
    assert!(missing(&config));
    assert!(
        hidden(&scratch.plugins()).is_empty(),
        "{:?}",
        hidden(&scratch.plugins())
    );
    assert_eq!(enabled_list(&scratch.plugins()), json!([OTHER]));
    let registry = PluginRegistry::open(scratch.plugins());
    assert!(registry.state_error().is_none());
    assert!(registry.problems().is_empty(), "{:?}", registry.problems());
    assert!(registry.plugin(GONE).is_none());
    assert!(!registry.is_enabled(GONE));
    assert!(registry.plugin(OTHER).is_some() && registry.is_enabled(OTHER));
    assert_eq!(fs::read(kept_config.join("token")).unwrap(), b"secret");
}

#[test]
fn a_disabled_plugin_leaves_the_enabled_list_unchanged() {
    let scratch = Scratch::new("disabled");
    installed(&scratch, OTHER, true);
    let config = installed(&scratch, GONE, false);
    let state = fs::read(scratch.plugins().join("plugins.json")).unwrap();
    let removed = remove(GONE, &scratch.plugins(), &scratch.config()).unwrap();
    assert!(!removed.disabled);
    assert_eq!(removed.config_folder, Some(config.clone()));
    assert!(missing(&scratch.plugins().join(GONE)) && missing(&config));
    assert_eq!(
        fs::read(scratch.plugins().join("plugins.json")).unwrap(),
        state
    );
}

#[test]
fn a_reinstalled_plugin_starts_disabled() {
    let scratch = Scratch::new("reinstall");
    installed(&scratch, GONE, true);
    remove(GONE, &scratch.plugins(), &scratch.config()).unwrap();
    let project = scratch.0.join("src").join(GONE);
    write_plugin(&project, GONE);
    fs::create_dir_all(scratch.0.join("tmp")).unwrap();
    let staged = stage(
        &PluginSource::Folder(fs::canonicalize(&project).unwrap()),
        &StageOptions::new()
            .temp_dir(scratch.0.join("tmp"))
            .plugins_root(scratch.plugins()),
        &CancelToken::new(),
    )
    .unwrap();
    install(&staged, &scratch.plugins(), InstallMode::New).unwrap();
    let registry = PluginRegistry::open(scratch.plugins());
    assert!(registry.plugin(GONE).is_some());
    assert!(!registry.is_enabled(GONE));
}

#[test]
fn a_symlinked_plugin_folder_is_refused_and_its_target_is_untouched() {
    let scratch = Scratch::new("plugin-link");
    let target = scratch.outside().join("real");
    write_plugin(&target, GONE);
    fs::create_dir_all(scratch.plugins()).unwrap();
    symlink(&target, scratch.plugins().join(GONE)).unwrap();
    let state = br#"{"version":1,"enabled":["gone"]}"#;
    fs::write(scratch.plugins().join("plugins.json"), state).unwrap();
    let config = plugin_config_folder(&scratch.config(), GONE);
    fs::create_dir_all(&config).unwrap();
    fs::write(config.join("token"), "secret").unwrap();

    let error = remove(GONE, &scratch.plugins(), &scratch.config()).unwrap_err();
    assert_eq!(error, RemoveError::NotAFolder(scratch.plugins().join(GONE)));
    assert!(error.to_string().contains("nothing was removed"), "{error}");
    let link = fs::symlink_metadata(scratch.plugins().join(GONE)).unwrap();
    assert!(link.file_type().is_symlink());
    assert_eq!(read(&target, "manifest.json"), manifest(GONE).into_bytes());
    assert_eq!(read(&target, "lib/helper.py"), b"x\n");
    assert_eq!(read(&scratch.plugins(), "plugins.json"), state);
    assert_eq!(read(&config, "token"), b"secret");
}

#[test]
fn a_file_in_place_of_the_plugin_folder_is_refused() {
    let scratch = Scratch::new("plugin-file");
    fs::create_dir_all(scratch.plugins()).unwrap();
    fs::write(scratch.plugins().join(GONE), "not a folder").unwrap();
    assert_eq!(
        remove(GONE, &scratch.plugins(), &scratch.config()).unwrap_err(),
        RemoveError::NotAFolder(scratch.plugins().join(GONE))
    );
    assert_eq!(read(&scratch.plugins(), GONE), b"not a folder");
}

#[test]
fn a_symlinked_config_folder_is_unlinked_and_its_target_is_untouched() {
    let scratch = Scratch::new("config-link");
    write_plugin(&scratch.plugins().join(GONE), GONE);
    let secrets = scratch.outside().join("secrets");
    fs::create_dir_all(&secrets).unwrap();
    fs::write(secrets.join("token"), "secret").unwrap();
    let config = plugin_config_folder(&scratch.config(), GONE);
    fs::create_dir_all(config.parent().unwrap()).unwrap();
    symlink(&secrets, &config).unwrap();

    let removed = remove(GONE, &scratch.plugins(), &scratch.config()).unwrap();
    assert_eq!(removed.config_folder, Some(config.clone()));
    assert!(missing(&config));
    assert!(missing(&scratch.plugins().join(GONE)));
    assert_eq!(read(&secrets, "token"), b"secret");
}

#[test]
fn a_missing_config_folder_is_not_an_error() {
    let scratch = Scratch::new("no-config");
    write_plugin(&scratch.plugins().join(GONE), GONE);
    let removed = remove(GONE, &scratch.plugins(), &scratch.config()).unwrap();
    assert_eq!(removed.config_folder, None);
    assert!(!removed.disabled);
    assert!(missing(&scratch.plugins().join(GONE)));
    assert!(missing(&scratch.config()), "nothing is created");
}

#[test]
fn an_invalid_plugins_json_refuses_and_deletes_nothing() {
    let scratch = Scratch::new("bad-state");
    let config = installed(&scratch, GONE, false);
    fs::write(scratch.plugins().join("plugins.json"), b"{ broken").unwrap();
    let error = remove(GONE, &scratch.plugins(), &scratch.config()).unwrap_err();
    assert!(matches!(error, RemoveError::InvalidState(_)), "{error:?}");
    assert!(error.to_string().contains("nothing was removed"), "{error}");
    assert_eq!(read(&scratch.plugins(), "plugins.json"), b"{ broken");
    assert_eq!(
        read(&scratch.plugins().join(GONE), "manifest.json"),
        manifest(GONE).into_bytes()
    );
    assert_eq!(read(&config, "token"), b"secret");
    assert!(hidden(&scratch.plugins()).is_empty());
}

#[test]
fn an_invalid_id_is_refused_before_anything_is_touched() {
    let scratch = Scratch::new("bad-id");
    let config = installed(&scratch, GONE, true);
    let state = read(&scratch.plugins(), "plugins.json");
    for id in [
        "",
        "../gone",
        "Gone",
        "gone/../gone",
        ".gone",
        "a b",
        "/tmp",
        ".",
    ] {
        let error = remove(id, &scratch.plugins(), &scratch.config()).unwrap_err();
        assert!(
            matches!(error, RemoveError::InvalidId(_)),
            "{id:?}: {error:?}"
        );
    }
    assert_eq!(read(&scratch.plugins(), "plugins.json"), state);
    assert!(scratch.plugins().join(GONE).join("manifest.json").is_file());
    assert_eq!(read(&config, "token"), b"secret");
}

#[test]
fn a_plugin_that_is_not_installed_is_refused() {
    let scratch = Scratch::new("absent");
    let config = plugin_config_folder(&scratch.config(), GONE);
    fs::create_dir_all(&config).unwrap();
    fs::write(config.join("token"), "secret").unwrap();
    assert_eq!(
        remove(GONE, &scratch.plugins(), &scratch.config()).unwrap_err(),
        RemoveError::NotInstalled(GONE.into())
    );
    assert_eq!(read(&config, "token"), b"secret");
}

// ---------------------------------------------------------------------------
// Regression cases from the independent T1 verification
// ---------------------------------------------------------------------------

/// A plugin whose id starts with the removed one's id.
const PREFIXED: &str = "gone-2";

/// A Stream Deck + store at `root` with its touch pages initialised, as a session opens it.
fn plus_store(root: &Path) -> LayerStore {
    let mut layers = LayerStore::open_at_model(root, &PLUS).unwrap();
    let organization = Organization::open_at(root, &layers).unwrap();
    let mut artwork =
        ArtworkStore::open_at_for_layer_model(root, Some(layers.active()), &PLUS).unwrap();
    layers
        .initialize_touchscreens(&organization, &mut artwork)
        .unwrap();
    layers
}

/// S4: ids are matched whole (`gone` never takes `gone-2`), a multi action keeps the other
/// plugin's step and its wait, the count is what the removal does, a second removal finds
/// nothing and the result survives a save. A multi action can only be bound to a key press or
/// hold (never to a touch page trigger), so it sits on the keypad page beside the touch page's
/// bindings of both plugins.
#[test]
fn multi_and_touch_page_prefix_ids_and_count() {
    let scratch = Scratch::new("prefix-ids");
    let mut layers = plus_store(&scratch.0);
    let mixed = multi(vec![
        step(plugin(GONE, "a")),
        wait(30),
        step(plugin(PREFIXED, "b")),
        step(plugin(GONE, "c")),
    ]);
    assert!(
        layers
            .bind("Base", Trigger::ZoneTap(1), mixed.clone())
            .is_err(),
        "a touch page takes no multi action"
    );
    layers.bind("Base", Trigger::KeyPress(1), mixed).unwrap();
    layers
        .bind("Base", Trigger::ZoneTap(1), plugin(GONE, "tap"))
        .unwrap();
    layers
        .bind("Base", Trigger::ZoneTap(2), plugin(PREFIXED, "tap"))
        .unwrap();
    layers
        .bind("Base", Trigger::EncoderPress(2), plugin(PREFIXED, "press"))
        .unwrap();
    layers.persist().unwrap();

    // Reopened as a session opens it, so touch page bindings resolve through their owner.
    let mut layers = plus_store(&scratch.0);
    assert!(
        layers.diagnostics().is_empty(),
        "{:?}",
        layers.diagnostics()
    );
    let counted = layers.count_plugin_bindings(GONE);
    assert_eq!(
        counted,
        PluginBindingCounts {
            deleted: 1,
            changed: 1,
            pages: 2
        }
    );
    assert_eq!(layers.remove_plugin_bindings(GONE).unwrap(), counted);
    assert_eq!(
        layers.remove_plugin_bindings(GONE).unwrap(),
        PluginBindingCounts::default(),
        "a second removal finds nothing"
    );
    let left = multi(vec![wait(30), step(plugin(PREFIXED, "b"))]);
    let check = |layers: &LayerStore| {
        assert_eq!(
            layers.binding("Base", &Trigger::KeyPress(1)),
            Some(left.clone())
        );
        assert_eq!(layers.binding("Base", &Trigger::ZoneTap(1)), None);
        assert_eq!(
            layers.binding("Base", &Trigger::ZoneTap(2)),
            Some(plugin(PREFIXED, "tap"))
        );
        assert_eq!(
            layers.binding("Base", &Trigger::EncoderPress(2)),
            Some(plugin(PREFIXED, "press"))
        );
        assert!(layers.count_plugin_bindings(GONE).is_empty());
        // The prefixed plugin's multi step is now the only action step left.
        assert_eq!(
            layers.count_plugin_bindings(PREFIXED),
            PluginBindingCounts {
                deleted: 3,
                changed: 0,
                pages: 2
            }
        );
    };
    check(&layers);
    layers.persist().unwrap();
    let reopened = plus_store(&scratch.0);
    assert!(
        reopened.diagnostics().is_empty(),
        "{:?}",
        reopened.diagnostics()
    );
    check(&reopened);
}

/// S4: on a Stream Deck Neo, a touch button's plugin binding and a key hold whose multi action
/// holds only the plugin's steps are both deleted; the key's press stays.
#[test]
fn neo_touch_button_multi_only() {
    let scratch = Scratch::new("neo-multi");
    let neo: &'static DeviceModel = &NEO;
    let mut layers = LayerStore::open_at_model(&scratch.0, neo).unwrap();
    layers
        .bind("Base", Trigger::TouchButton(1), plugin(GONE, "a"))
        .unwrap();
    let only_gone = multi(vec![
        step(plugin(GONE, "a")),
        wait(10),
        step(plugin(GONE, "b")),
    ]);
    layers.bind("Base", Trigger::KeyHold(3), only_gone).unwrap();
    layers
        .bind("Base", Trigger::KeyPress(3), emit("short"))
        .unwrap();
    layers.persist().unwrap();

    let mut reopened = LayerStore::open_at_model(&scratch.0, neo).unwrap();
    let counts = PluginBindingCounts {
        deleted: 2,
        changed: 0,
        pages: 1,
    };
    assert_eq!(reopened.count_plugin_bindings(GONE), counts);
    assert_eq!(reopened.remove_plugin_bindings(GONE).unwrap(), counts);
    reopened.persist().unwrap();
    let after = LayerStore::open_at_model(&scratch.0, neo).unwrap();
    assert_eq!(after.binding("Base", &Trigger::TouchButton(1)), None);
    assert_eq!(after.binding("Base", &Trigger::KeyHold(3)), None);
    assert_eq!(
        after.binding("Base", &Trigger::KeyPress(3)),
        Some(emit("short"))
    );
    assert!(after.count_plugin_bindings(GONE).is_empty());
}

/// S5, S6: symbolic links inside the plugin folder are removed as links (their targets outside
/// the plugins root stay), the plugin whose id starts with the removed one's and its config
/// folder stay, a regular file in place of the config folder is removed and reported, and only
/// the removed plugin leaves the enabled list.
#[test]
fn inner_symlink_target_survives_and_prefix_plugin_survives() {
    let scratch = Scratch::new("inner-links");
    let folder = scratch.plugins().join(GONE);
    write_plugin(&folder, GONE);
    let target_dir = scratch.outside().join("dir");
    fs::create_dir_all(&target_dir).unwrap();
    fs::write(target_dir.join("keep.txt"), "kept").unwrap();
    let target_file = scratch.outside().join("file.txt");
    fs::write(&target_file, "kept too").unwrap();
    symlink(&target_dir, folder.join("linked-dir")).unwrap();
    symlink(&target_file, folder.join("linked-file")).unwrap();
    let kept_config = installed(&scratch, PREFIXED, false);
    fs::write(
        scratch.plugins().join("plugins.json"),
        br#"{"version":1,"enabled":["gone","gone-2"]}"#,
    )
    .unwrap();
    let config = plugin_config_folder(&scratch.config(), GONE);
    fs::create_dir_all(config.parent().unwrap()).unwrap();
    fs::write(&config, "a file, not a folder").unwrap();

    let removed = remove(GONE, &scratch.plugins(), &scratch.config()).unwrap();
    assert_eq!(
        removed,
        Removed {
            id: GONE.into(),
            folder: folder.clone(),
            disabled: true,
            config_folder: Some(config.clone()),
        }
    );
    assert!(missing(&folder));
    assert!(missing(&config));
    assert_eq!(read(&target_dir, "keep.txt"), b"kept");
    assert_eq!(fs::read(&target_file).unwrap(), b"kept too");
    assert!(hidden(&scratch.plugins()).is_empty());
    assert_eq!(
        read(&scratch.plugins().join(PREFIXED), "manifest.json"),
        manifest(PREFIXED).into_bytes()
    );
    assert_eq!(read(&kept_config, "token"), b"secret");
    assert_eq!(enabled_list(&scratch.plugins()), json!([PREFIXED]));
}

/// S5: a plugin folder whose manifest is broken (so the registry lists it as a problem, not a
/// plugin) is still removed, and its id leaves the enabled list.
#[test]
fn broken_manifest_enabled_plugin_is_dropped_from_enabled() {
    let scratch = Scratch::new("broken-manifest");
    let folder = scratch.plugins().join(GONE);
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("manifest.json"), "{not json").unwrap();
    fs::write(
        scratch.plugins().join("plugins.json"),
        br#"{"version":1,"enabled":["gone"]}"#,
    )
    .unwrap();
    assert!(PluginRegistry::open(scratch.plugins())
        .plugin(GONE)
        .is_none());

    let removed = remove(GONE, &scratch.plugins(), &scratch.config()).unwrap();
    assert!(removed.disabled);
    assert_eq!(removed.config_folder, None);
    assert!(missing(&folder));
    assert_eq!(enabled_list(&scratch.plugins()), json!([]));
    assert!(PluginRegistry::open(scratch.plugins())
        .problems()
        .is_empty());
}

/// S5: ids that are not plugin ids are refused before anything is touched, whatever they would
/// point at.
#[test]
fn bad_ids() {
    let scratch = Scratch::new("bad-ids");
    let config = installed(&scratch, GONE, true);
    let state = read(&scratch.plugins(), "plugins.json");
    // What the ids would name if they were joined to the plugins root.
    let decoy = scratch.plugins().parent().unwrap().join("x");
    fs::write(&decoy, "decoy").unwrap();
    for (dir, file) in [(".hidden", "keep"), ("a/b", "keep"), ("A", "keep")] {
        fs::create_dir_all(scratch.plugins().join(dir)).unwrap();
        fs::write(scratch.plugins().join(dir).join(file), "decoy").unwrap();
    }
    for id in ["..", ".", "", "../x", "/tmp", "a/b", "A", ".hidden"] {
        let error = remove(id, &scratch.plugins(), &scratch.config()).unwrap_err();
        assert!(
            matches!(error, RemoveError::InvalidId(_)),
            "{id:?}: {error:?}"
        );
    }
    assert_eq!(fs::read(&decoy).unwrap(), b"decoy");
    for dir in [".hidden", "a/b", "A"] {
        assert_eq!(read(&scratch.plugins().join(dir), "keep"), b"decoy");
    }
    assert_eq!(read(&scratch.plugins(), "plugins.json"), state);
    assert!(scratch.plugins().join(GONE).join("manifest.json").is_file());
    assert_eq!(read(&config, "token"), b"secret");
}
