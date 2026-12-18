//! Removing a plugin from its sidebar item (odd/tasks/plugin-remove.md S3, S4, S7, S8) in the
//! real window over scratch roots: the shown Stream Deck + session is live, the Stream Deck
//! Classic root exists only on disk (until a test connects one). The plugin folder lives in the
//! scratch data dir and the config folders in the scratch config dir, so nothing of the user's is
//! read or written. The plugins' executables would leave a marker if anything ran them.
use super::model_session_tests::{start, stored_binding, tree, wait_until, Harness};
use super::*;
use crate::plugin_add_ui::{self, Phase};
use sdeck_plus::{
    device_model::{DeviceModel, CLASSIC, MINI, PLUS, PLUS_XL, XL},
    features::{FeatureAction, MultiStep},
    layers::PluginBindingCounts,
    plugins::{PluginBinding, PluginRegistry, Settings, StageOptions},
};
use std::{
    collections::BTreeMap,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};

const DEMO: &str = "demo";
const LIGHTS: &str = "lights";
const REMOVE: &str = "Remove plugin\u{2026}";

fn plugins_root(roots: &feature_runtime::SessionRoots) -> PathBuf {
    roots.data_dir.join("plugins")
}

/// `<config dir>/plugins/<id>`, the plugin's own config folder.
fn config_folder(roots: &feature_runtime::SessionRoots, id: &str) -> PathBuf {
    roots.preference.parent().unwrap().join("plugins").join(id)
}

fn write_plugin(root: &Path, id: &str, name: &str, action: &str) {
    let dir = root.join(id);
    std::fs::create_dir_all(&dir).unwrap();
    let manifest = serde_json::json!({
        "id": id, "version": "1.0.0", "protocol_version": 1, "name": name,
        "executable": "run",
        "actions": [{"id": action, "name": action, "controls": ["key"]}]
    });
    std::fs::write(dir.join("manifest.json"), manifest.to_string()).unwrap();
    std::fs::write(dir.join("run"), "#!/bin/sh\ntouch ran.marker\n").unwrap();
    std::fs::set_permissions(dir.join("run"), std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn plugin(id: &str, action: &str) -> Action {
    Action::Feature(FeatureAction::Plugin(PluginBinding::new(
        id,
        action,
        Settings::new(),
    )))
}

fn multi(with_demo: bool) -> Action {
    let mut steps = Vec::new();
    if with_demo {
        steps.push(MultiStep::Action(plugin(DEMO, "send")));
    }
    steps.push(MultiStep::Wait { milliseconds: 10 });
    steps.push(MultiStep::Action(Action::Emit("after".into())));
    Action::Feature(FeatureAction::Multi { steps })
}

/// Demo on key 1 and as a step of key 4's multi action, Lights on key 2 and a plain action on
/// key 3, saved at `model`'s root.
fn seed(roots: &feature_runtime::SessionRoots, model: &'static DeviceModel) {
    let mut layers = LayerStore::open_at_model(roots.root_for(model), model).unwrap();
    layers
        .bind("Base", Trigger::KeyPress(1), plugin(DEMO, "send"))
        .unwrap();
    layers
        .bind("Base", Trigger::KeyPress(2), plugin(LIGHTS, "toggle"))
        .unwrap();
    layers
        .bind("Base", Trigger::KeyPress(3), Action::Emit("kept".into()))
        .unwrap();
    layers
        .bind("Base", Trigger::KeyPress(4), multi(true))
        .unwrap();
    layers.persist().unwrap();
}

/// The window over a scratch root with Demo (enabled) and Lights (disabled) installed, each
/// with a config folder, and both models' stores seeded; `None` without a display.
fn fixture(tag: &str) -> Option<Harness> {
    fixture_with(tag, |_| {})
}

/// [`fixture`], running `prepare` on the roots after they are seeded.
fn fixture_with(
    tag: &str,
    prepare: impl FnOnce(&feature_runtime::SessionRoots),
) -> Option<Harness> {
    let harness = start(tag, |roots| {
        let plugins = plugins_root(roots);
        write_plugin(&plugins, DEMO, "Demo", "send");
        write_plugin(&plugins, LIGHTS, "Lights", "toggle");
        PluginRegistry::open(&plugins)
            .set_enabled(DEMO, true)
            .unwrap();
        for id in [DEMO, LIGHTS] {
            let config = config_folder(roots, id);
            std::fs::create_dir_all(&config).unwrap();
            std::fs::write(config.join("token"), "secret").unwrap();
        }
        seed(roots, &PLUS);
        seed(roots, &CLASSIC);
        prepare(roots);
    })?;
    hub(&harness).load(plugins_root(&harness.roots));
    Some(harness)
}

fn hub(harness: &Harness) -> plugin_ui::PluginHub {
    harness.session.runtime().binding_ui().plugins.clone()
}

fn descendants<T: IsA<gtk::Widget>>(widget: &gtk::Widget, found: &mut Vec<T>) {
    if let Some(item) = widget.downcast_ref::<T>() {
        found.push(item.clone());
    }
    let mut child = widget.first_child();
    while let Some(next) = child {
        descendants(&next, found);
        child = next.next_sibling();
    }
}

/// The sidebar item (`catalog-section`) of the plugin called `name`.
fn preface(harness: &Harness, name: &str) -> Option<GtkBox> {
    preface_in(harness.window.upcast_ref(), name)
}

/// [`preface`], looked for under `within` only: the item whose header shows `name`.
fn preface_in(within: &gtk::Widget, name: &str) -> Option<GtkBox> {
    let mut buttons: Vec<Button> = Vec::new();
    descendants(within, &mut buttons);
    buttons
        .into_iter()
        .filter(|header| header.has_css_class("catalog-category"))
        .find(|header| {
            let mut labels: Vec<Label> = Vec::new();
            descendants(header.upcast_ref(), &mut labels);
            labels
                .iter()
                .any(|label| label.has_css_class("catalog-category-name") && label.text() == name)
        })
        .and_then(|header| header.parent())
        .and_downcast::<GtkBox>()
}

fn remove_button(harness: &Harness, name: &str) -> Option<Button> {
    remove_button_in(harness.window.upcast_ref(), name)
}

/// The item's quiet trash button: its tooltip starts with the line "Remove plugin…".
fn remove_button_in(within: &gtk::Widget, name: &str) -> Option<Button> {
    let item = preface_in(within, name)?;
    let mut buttons: Vec<Button> = Vec::new();
    descendants(item.upcast_ref(), &mut buttons);
    buttons.into_iter().find(|button| {
        button
            .tooltip_text()
            .is_some_and(|tip| tip.lines().next() == Some(REMOVE))
    })
}

fn confirmations(harness: &Harness) -> Vec<gtk::MessageDialog> {
    gtk::Window::list_toplevels()
        .into_iter()
        .filter_map(|window| window.downcast::<gtk::MessageDialog>().ok())
        .filter(|dialog| {
            dialog.is_visible()
                && dialog.transient_for().as_ref() == Some(harness.window.upcast_ref())
        })
        .collect()
}

/// Clicks the Remove trash button of `name` and returns the one confirmation it opened.
fn open(harness: &Harness, name: &str) -> gtk::MessageDialog {
    remove_button(harness, name)
        .unwrap_or_else(|| panic!("{name}'s item has a {REMOVE} button"))
        .emit_clicked();
    let found = confirmations(harness);
    assert_eq!(found.len(), 1, "exactly one confirmation is open");
    found[0].clone()
}

fn status(harness: &Harness) -> String {
    harness
        .session
        .runtime()
        .binding_ui()
        .status
        .text()
        .to_string()
}

/// Every file of the + root (plugins folder included), of the Classic root and of the config
/// folder.
fn files(harness: &Harness) -> [BTreeMap<PathBuf, Vec<u8>>; 3] {
    [
        tree(&harness.roots.data_dir),
        tree(&harness.roots.root_for(&CLASSIC)),
        tree(harness.roots.preference.parent().unwrap()),
    ]
}

fn live(harness: &Harness, key: u8) -> Option<Action> {
    harness
        .session
        .runtime()
        .layers()
        .borrow()
        .binding("Base", &Trigger::KeyPress(key))
}

fn stored(harness: &Harness, model: &'static DeviceModel, key: u8) -> Option<Action> {
    LayerStore::open_at_model(harness.roots.root_for(model), model)
        .unwrap()
        .binding("Base", &Trigger::KeyPress(key))
}

fn ran(harness: &Harness) -> bool {
    [DEMO, LIGHTS].iter().any(|id| {
        plugins_root(&harness.roots)
            .join(id)
            .join("ran.marker")
            .exists()
    })
}

fn enabled(harness: &Harness) -> serde_json::Value {
    let state = std::fs::read(plugins_root(&harness.roots).join("plugins.json")).unwrap();
    serde_json::from_slice::<serde_json::Value>(&state).unwrap()["enabled"].clone()
}

/// Nothing was removed: both plugins, their config folders and every Demo binding are where
/// they were, in the live session and on disk.
fn assert_nothing_removed(harness: &Harness) {
    for id in [DEMO, LIGHTS] {
        assert!(plugins_root(&harness.roots)
            .join(id)
            .join("manifest.json")
            .is_file());
        assert_eq!(
            std::fs::read(config_folder(&harness.roots, id).join("token")).unwrap(),
            b"secret"
        );
    }
    assert_eq!(enabled(harness), serde_json::json!([DEMO]));
    assert_eq!(live(harness, 1), Some(plugin(DEMO, "send")));
    assert_eq!(live(harness, 4), Some(multi(true)));
    for model in [&PLUS, &CLASSIC] {
        assert_eq!(stored(harness, model, 1), Some(plugin(DEMO, "send")));
        assert_eq!(stored(harness, model, 4), Some(multi(true)));
    }
    assert!(
        remove_button(harness, "Demo").is_some(),
        "Demo is still listed"
    );
    assert!(!ran(harness));
}

#[test]
fn every_installed_plugin_item_offers_remove_and_asks_first() {
    run_gtk_test(|| {
        let Some(harness) = fixture("plugin-remove-asks") else {
            return;
        };
        // Enabled or not, every plugin item has the button: a quiet red trash icon, the profile
        // rows' trash, with no text, at the end of the control row after the switch and the
        // Details button.
        for name in ["Demo", "Lights"] {
            let remove = remove_button(&harness, name).expect("a Remove button");
            assert_eq!(remove.label(), None, "{name}: no text label");
            assert_eq!(
                remove.icon_name().as_deref(),
                Some("user-trash-symbolic"),
                "{name}: the trash icon the profile rows use"
            );
            let image = remove
                .child()
                .and_downcast::<gtk::Image>()
                .expect("an image is its only content");
            assert_eq!(image.icon_name().as_deref(), Some("user-trash-symbolic"));
            let mut captions: Vec<Label> = Vec::new();
            descendants(remove.upcast_ref(), &mut captions);
            assert!(captions.is_empty(), "{name}: no \"Remove\u{2026}\" caption");
            for class in ["flat", "plugin-tool", "destructive-action"] {
                assert!(remove.has_css_class(class), "{name}: {class}");
            }
            assert!(!remove.has_css_class("plugin-remove"), "{name}");
            super::accessible_name::assert_label(&remove, &format!("Remove plugin {name}"));
            assert_eq!(
                remove.tooltip_text().as_deref(),
                Some(
                    "Remove plugin\u{2026}\nDeletes this plugin, its config folder and every binding that uses it, on every Stream Deck. You confirm first."
                )
            );
            let row = remove.parent().expect("the control row");
            assert!(row.has_css_class("plugin-controls"), "{name}");
            let mut switches: Vec<gtk::Switch> = Vec::new();
            descendants(&row, &mut switches);
            assert_eq!(switches.len(), 1, "{name}: beside the switch");
            assert_eq!(row.last_child().as_ref(), Some(remove.upcast_ref()));
            let details = remove
                .prev_sibling()
                .and_downcast::<gtk::MenuButton>()
                .expect("Details comes right before Remove");
            assert!(
                details
                    .tooltip_text()
                    .is_some_and(|tip| tip.starts_with("Details")),
                "{name}"
            );
        }
        let before = files(&harness);

        let dialog = open(&harness, "Demo");

        assert_eq!(
            dialog.text().as_deref(),
            Some("Remove \u{201c}Demo\u{201d}?")
        );
        assert_eq!(
            dialog.secondary_text().map(|text| text.to_string()),
            Some(format!(
                "Deletes its folder {} and its config folder {}. Deletes 2 bindings and removes its steps from 2 multi actions, on 2 pages. This cannot be undone.",
                plugins_root(&harness.roots).join(DEMO).display(),
                config_folder(&harness.roots, DEMO).display()
            ))
        );
        // Cancel (with its Esc hint) is the default; Remove is the danger action.
        let remove = dialog
            .widget_for_response(gtk::ResponseType::Accept)
            .and_downcast::<Button>()
            .expect("a Remove button");
        assert_eq!(remove.label().as_deref(), Some("Remove"));
        assert!(remove.has_css_class("destructive-action"));
        let cancel = dialog
            .widget_for_response(gtk::ResponseType::Cancel)
            .expect("a Cancel button");
        assert_eq!(dialog.default_widget(), Some(cancel.clone()));
        let mut labels: Vec<Label> = Vec::new();
        descendants(&cancel, &mut labels);
        let texts: Vec<_> = labels
            .iter()
            .map(|label| label.text().to_string())
            .collect();
        assert_eq!(texts, ["Cancel", "Esc"]);
        assert_eq!(files(&harness), before, "asking changes nothing");
        dialog.response(gtk::ResponseType::Cancel);

        // Lights: no config folder and no binding (the live session's only in memory).
        std::fs::remove_dir_all(config_folder(&harness.roots, LIGHTS)).unwrap();
        harness
            .session
            .runtime()
            .layers()
            .borrow_mut()
            .unbind("Base", &Trigger::KeyPress(2))
            .unwrap();
        let mut classic =
            LayerStore::open_at_model(harness.roots.root_for(&CLASSIC), &CLASSIC).unwrap();
        classic.unbind("Base", &Trigger::KeyPress(2)).unwrap();
        classic.persist().unwrap();
        let dialog = open(&harness, "Lights");
        assert_eq!(
            dialog.secondary_text().map(|text| text.to_string()),
            Some(format!(
                "Deletes its folder {}. No binding uses it. This cannot be undone.",
                plugins_root(&harness.roots).join(LIGHTS).display()
            ))
        );
        dialog.response(gtk::ResponseType::Cancel);
        assert!(confirmations(&harness).is_empty());
        assert!(!ran(&harness));
    });
}

/// The most opaque pixel of `widget`'s own drawing, as straight RGB.
fn strongest_ink(harness: &Harness, widget: &impl IsA<gtk::Widget>) -> [u32; 3] {
    let texture = rendered_texture(&harness.window, widget);
    let (width, height) = (texture.width() as usize, texture.height() as usize);
    let mut pixels = vec![0u8; width * height * 4];
    // Downloaded as premultiplied B8G8R8A8 (GDK_MEMORY_DEFAULT).
    texture.download(&mut pixels, width * 4);
    let mut strongest = [0u8; 4];
    for pixel in pixels.as_chunks::<4>().0 {
        if pixel[3] > strongest[3] {
            strongest = [pixel[0], pixel[1], pixel[2], pixel[3]];
        }
    }
    assert!(strongest[3] > 0, "the widget draws something");
    let alpha = u32::from(strongest[3]);
    let straight = |channel: u8| (u32::from(channel) * 255 / alpha).min(255);
    [
        straight(strongest[2]),
        straight(strongest[1]),
        straight(strongest[0]),
    ]
}

/// The alpha of the pixel at `(x, y)` of `widget`'s own drawing.
fn alpha_at(harness: &Harness, widget: &impl IsA<gtk::Widget>, x: usize, y: usize) -> u8 {
    let texture = rendered_texture(&harness.window, widget);
    let (width, height) = (texture.width() as usize, texture.height() as usize);
    let mut pixels = vec![0u8; width * height * 4];
    texture.download(&mut pixels, width * 4);
    pixels[(y.min(height - 1) * width + x.min(width - 1)) * 4 + 3]
}

/// odd/tasks/plugin-sidebar-style.md S9.4 (L18): Remove is a quiet trash icon in the error
/// colour, a 28x28 hit box at the right end of the opened item's control row after the Details
/// button, whole inside the 250px library, with no fill.
#[test]
fn the_remove_icon_is_quiet_error_coloured_and_a_28px_hit_box_after_details() {
    run_gtk_test(|| {
        let Some(harness) = fixture("plugin-remove-icon") else {
            return;
        };
        for dark in [true, false] {
            let _look = super::preview_model_tests::ExplicitLook::apply_with(dark);
            let window: gtk::Widget = harness.window.clone().upcast();
            for name in ["Demo", "Lights"] {
                // Open the item, as the header does.
                let item = preface(&harness, name).expect("the plugin's item");
                let revealer = item
                    .last_child()
                    .and_downcast::<gtk::Revealer>()
                    .expect("the item's revealer");
                if !revealer.reveals_child() {
                    item.first_child()
                        .and_downcast::<Button>()
                        .expect("the header")
                        .emit_clicked();
                }
                super::wait_for_frame(&harness.window);
                let look = if dark { "dark" } else { "light" };
                let remove = remove_button(&harness, name).expect("a Remove button");
                assert!(remove.is_sensitive());
                assert_eq!(
                    (remove.width(), remove.height()),
                    (28, 28),
                    "{name} ({look}): a 28x28 hit box"
                );
                let details = remove.prev_sibling().expect("Details");
                let hit = details.first_child().expect("Details' own button");
                assert_eq!(
                    (hit.width(), hit.height()),
                    (28, 28),
                    "{name} ({look}): Details is the same size"
                );
                let (button, before) = (
                    remove.compute_bounds(&window).unwrap(),
                    details.compute_bounds(&window).unwrap(),
                );
                assert!(
                    button.x() >= before.x() + before.width() - 0.5,
                    "{name} ({look}): after Details: {button:?} vs {before:?}"
                );
                // At the right end of the row, inside the library.
                let row = remove.parent().expect("the control row");
                let library = row
                    .ancestor(gtk::ScrolledWindow::static_type())
                    .expect("the library's scroller");
                let (row_bounds, view) = (
                    row.compute_bounds(&window).unwrap(),
                    library.compute_bounds(&window).unwrap(),
                );
                assert!(
                    button.x() + button.width() <= view.x() + view.width() + 0.5,
                    "{name} ({look}): inside the library: {button:?} in {view:?}"
                );
                assert!(
                    (row_bounds.x() + row_bounds.width() - (button.x() + button.width())).abs()
                        <= 8.0,
                    "{name} ({look}): at the row's right end: {button:?} in {row_bounds:?}"
                );
                // Quiet: no fill, no edge; the icon is in the error colour.
                for (x, y) in [(1, 1), (26, 1), (1, 26), (26, 26)] {
                    assert_eq!(
                        alpha_at(&harness, &remove, x, y),
                        0,
                        "{name} ({look}): the corner ({x}, {y}) has no fill"
                    );
                }
                let [red, green, blue] = strongest_ink(&harness, &remove);
                assert!(
                    red > green + 60 && red > blue + 40,
                    "{name} ({look}): the icon is red, drawn rgb({red}, {green}, {blue})"
                );
            }
        }
    });
}

#[test]
fn cancel_escape_or_closing_the_confirmation_changes_nothing() {
    run_gtk_test(|| {
        let Some(harness) = fixture("plugin-remove-cancel") else {
            return;
        };
        let before = files(&harness);

        // Only one confirmation at a time: opening another replaces it.
        let first = open(&harness, "Lights");
        let dialog = open(&harness, "Demo");
        assert_ne!(first, dialog);
        assert!(!first.is_visible());
        dialog.response(gtk::ResponseType::Cancel);
        assert!(confirmations(&harness).is_empty());

        // Escape.
        let dialog = open(&harness, "Demo");
        dialog.emit_by_name::<()>("close", &[]);
        assert!(confirmations(&harness).is_empty());

        // Closing the window.
        let dialog = open(&harness, "Demo");
        dialog.close();
        assert!(confirmations(&harness).is_empty());

        assert_eq!(files(&harness), before);
        assert_nothing_removed(&harness);
        assert!(!status(&harness).contains("Removed"));
    });
}

#[test]
fn confirming_removes_the_plugin_its_config_folder_and_its_bindings_on_every_model() {
    run_gtk_test(|| {
        let Some(harness) = fixture("plugin-remove-confirm") else {
            return;
        };
        let classic_before = stored(&harness, &CLASSIC, 3);
        open(&harness, "Demo").response(gtk::ResponseType::Accept);

        let (watched, plugins) = (harness.session.clone(), plugins_root(&harness.roots));
        wait_until("the removal to finish", move || {
            !plugins.join(DEMO).exists()
                && watched
                    .runtime()
                    .binding_ui()
                    .status
                    .text()
                    .starts_with("Removed")
        });
        assert_eq!(
            status(&harness),
            "Removed \u{201c}Demo\u{201d}: its folder, its config folder, 2 bindings and its steps in 2 multi actions."
        );
        // The plugin folder and its config folder are gone; the enabled plugin was disabled.
        let plugins = plugins_root(&harness.roots);
        assert!(std::fs::symlink_metadata(plugins.join(DEMO)).is_err());
        assert!(std::fs::symlink_metadata(config_folder(&harness.roots, DEMO)).is_err());
        assert_eq!(enabled(&harness), serde_json::json!([]));
        let hidden: Vec<_> = std::fs::read_dir(&plugins)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().starts_with('.'))
            .collect();
        assert!(hidden.is_empty(), "{hidden:?}");
        // Lights and its config folder stay.
        assert!(plugins.join(LIGHTS).join("manifest.json").is_file());
        assert_eq!(
            std::fs::read(config_folder(&harness.roots, LIGHTS).join("token")).unwrap(),
            b"secret"
        );
        // The live session lost Demo's bindings in memory; the rest stays.
        assert_eq!(live(&harness, 1), None);
        assert_eq!(live(&harness, 2), Some(plugin(LIGHTS, "toggle")));
        assert_eq!(live(&harness, 3), Some(Action::Emit("kept".into())));
        assert_eq!(live(&harness, 4), Some(multi(false)));
        // Both models' files lost them too, the Classic's without a session.
        for model in [&PLUS, &CLASSIC] {
            assert_eq!(stored(&harness, model, 1), None, "{}", model.name);
            assert_eq!(stored(&harness, model, 2), Some(plugin(LIGHTS, "toggle")));
            assert_eq!(stored(&harness, model, 4), Some(multi(false)));
        }
        assert_eq!(stored(&harness, &CLASSIC, 3), classic_before);
        assert_eq!(
            harness.session.session_count(),
            1,
            "the Classic was not opened as a session"
        );
        // The sidebar no longer lists Demo.
        assert!(preface(&harness, "Demo").is_none());
        assert!(remove_button(&harness, "Lights").is_some());
        assert!(hub(&harness).manifest(DEMO).is_none());

        // A later save of the live session does not bring them back.
        let runtime = harness.session.runtime();
        let snapshot = {
            let mut layers = runtime.layers().borrow_mut();
            layers
                .bind("Base", Trigger::KeyPress(5), Action::Emit("later".into()))
                .unwrap();
            layers.clone()
        };
        runtime.persist(snapshot);
        let root = harness.roots.root_for(&PLUS);
        wait_until("the later save", move || stored_binding(&root, &PLUS, 5));
        assert_eq!(stored(&harness, &PLUS, 1), None);
        assert_eq!(stored(&harness, &PLUS, 4), Some(multi(false)));
        assert!(!ran(&harness));
    });
}

#[test]
fn a_model_that_cannot_be_saved_stops_the_removal_before_anything_is_deleted() {
    run_gtk_test(|| {
        let Some(harness) = fixture("plugin-remove-preflight") else {
            return;
        };
        let touch = harness.roots.root_for(&CLASSIC).join("touchscreen.json");
        let valid = std::fs::read(&touch).ok();

        // Damaged before the button is pressed: no question, the reason names the model.
        std::fs::write(&touch, b"{ not json").unwrap();
        let before = files(&harness);
        remove_button(&harness, "Demo").unwrap().emit_clicked();
        assert!(confirmations(&harness).is_empty());
        let message = status(&harness);
        assert!(
            message.starts_with(
                "Could not remove \u{201c}Demo\u{201d}: the Stream Deck Classic configuration cannot be changed: "
            ) && message.ends_with("Nothing was removed."),
            "{message}"
        );
        assert_eq!(files(&harness), before);

        // Damaged while the question is open: the confirmation removes nothing.
        match &valid {
            Some(bytes) => std::fs::write(&touch, bytes).unwrap(),
            None => std::fs::remove_file(&touch).unwrap(),
        }
        let dialog = open(&harness, "Demo");
        std::fs::write(&touch, b"{ not json").unwrap();
        let before = files(&harness);
        harness.session.runtime().binding_ui().status.set_text("");
        dialog.response(gtk::ResponseType::Accept);
        let message = status(&harness);
        assert!(
            message.starts_with(
                "Could not remove \u{201c}Demo\u{201d}: the Stream Deck Classic configuration cannot be changed: "
            ) && message.ends_with("Nothing was removed."),
            "{message}"
        );
        assert_eq!(files(&harness), before);
        match &valid {
            Some(bytes) => std::fs::write(&touch, bytes).unwrap(),
            None => std::fs::remove_file(&touch).unwrap(),
        }
        assert_nothing_removed(&harness);
    });
}

/// Makes `folder` read-only (0500) until dropped, then owner-writable again.
struct ReadOnly(PathBuf);

impl ReadOnly {
    fn new(folder: &Path) -> Self {
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o500)).unwrap();
        Self(folder.to_owned())
    }
}

impl Drop for ReadOnly {
    fn drop(&mut self) {
        let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o700));
    }
}

#[test]
fn a_failure_after_the_bindings_went_says_exactly_what_was_already_removed() {
    run_gtk_test(|| {
        let Some(harness) = fixture("plugin-remove-late-failure") else {
            return;
        };
        // The config folder cannot be deleted: its parent is read-only.
        let config = config_folder(&harness.roots, DEMO);
        let locked = ReadOnly::new(config.parent().unwrap());
        if std::fs::write(locked.0.join("probe"), b"").is_ok() {
            // Permissions do not apply (for example as root): nothing to observe here.
            return;
        }
        open(&harness, "Demo").response(gtk::ResponseType::Accept);
        let watched = harness.session.clone();
        wait_until("the removal to stop", move || {
            watched
                .runtime()
                .binding_ui()
                .status
                .text()
                .starts_with("Could not delete the files")
        });
        drop(locked);
        assert_eq!(
            status(&harness),
            format!(
                "Could not delete the files of \u{201c}Demo\u{201d}: cannot remove the plugin: cannot delete the config folder {}: Permission denied (os error 13); already done: the plugin was disabled and its folder was deleted. Its bindings were removed before that: 2 bindings and its steps in 2 multi actions (Stream Deck Classic, Stream Deck +).",
                config.display()
            )
        );
        // In that order: the bindings, then the plugin folder; the config folder stays.
        assert!(!plugins_root(&harness.roots).join(DEMO).exists());
        assert!(config.is_dir());
        assert_eq!(live(&harness, 1), None);
        for model in [&PLUS, &CLASSIC] {
            assert_eq!(stored(&harness, model, 1), None, "{}", model.name);
        }
        // The sidebar was reread all the same.
        assert!(preface(&harness, "Demo").is_none());
        assert!(
            hub(&harness).try_begin_install().is_some(),
            "the slot is free"
        );
        assert!(!ran(&harness));
    });
}

#[test]
fn removal_waits_for_the_install_slot() {
    run_gtk_test(|| {
        let Some(harness) = fixture("plugin-remove-busy") else {
            return;
        };
        let before = files(&harness);
        let busy = hub(&harness)
            .try_begin_install()
            .expect("the install slot is free");
        open(&harness, "Demo").response(gtk::ResponseType::Accept);
        assert_eq!(
            status(&harness),
            "Could not remove \u{201c}Demo\u{201d}: another plugin is being added or removed. Wait for it to finish. Nothing was removed."
        );
        assert_eq!(files(&harness), before);
        assert_nothing_removed(&harness);
        drop(busy);
        assert!(hub(&harness).try_begin_install().is_some());
    });
}

/// The stack page of `model`'s session: everything its editor shows, sidebar included.
fn session_page(harness: &Harness, model: &'static DeviceModel) -> gtk::Widget {
    let mut stacks: Vec<gtk::Stack> = Vec::new();
    descendants(harness.window.upcast_ref(), &mut stacks);
    let pages: Vec<gtk::Widget> = stacks
        .iter()
        .filter_map(|stack| stack.child_by_name(model.id))
        .collect();
    assert_eq!(pages.len(), 1, "{}'s session has one page", model.name);
    pages[0].clone()
}

/// Clicks Remove of `name` in `model`'s session and returns the one confirmation it opened.
fn open_in(harness: &Harness, model: &'static DeviceModel, name: &str) -> gtk::MessageDialog {
    remove_button_in(&session_page(harness, model), name)
        .unwrap_or_else(|| panic!("{name}'s item in the {} session has a button", model.name))
        .emit_clicked();
    let found = confirmations(harness);
    assert_eq!(found.len(), 1, "exactly one confirmation is open");
    found[0].clone()
}

/// A second session: a Classic connects and is shown, the + session stays. Returns the + and the
/// Classic sessions' plugin hubs, both over the scratch plugins folder.
fn two_sessions(harness: &Harness) -> (plugin_ui::PluginHub, plugin_ui::PluginHub) {
    harness.show_model(&CLASSIC);
    assert_eq!(harness.session.session_count(), 2);
    let hub_of = |model: &DeviceModel| {
        harness
            .session
            .runtime_of(model)
            .expect("a session")
            .binding_ui()
            .plugins
            .clone()
    };
    let (plus, classic) = (hub_of(&PLUS), hub_of(&CLASSIC));
    classic.load(plugins_root(&harness.roots));
    (plus, classic)
}

const BUSY: &str = "Could not remove \u{201c}Demo\u{201d}: another plugin is being added or removed. Wait for it to finish. Nothing was removed.";

#[test]
fn a_removal_waits_for_an_install_or_replace_started_from_another_models_session() {
    run_gtk_test(|| {
        let Some(harness) = fixture("plugin-remove-shared-install") else {
            return;
        };
        let (plus, classic) = two_sessions(&harness);
        let before = files(&harness);

        // An install or a replace in the Classic session's Add plugin dialog holds the slot.
        let installing = classic.try_begin_install().expect("the slot is free");
        open_in(&harness, &PLUS, "Demo").response(gtk::ResponseType::Accept);
        assert_eq!(status(&harness), BUSY);
        assert_eq!(files(&harness), before);
        assert_nothing_removed(&harness);
        drop(installing);

        // And the other way round.
        let installing = plus.try_begin_install().expect("the slot is free again");
        harness.session.runtime().binding_ui().status.set_text("");
        open_in(&harness, &CLASSIC, "Demo").response(gtk::ResponseType::Accept);
        assert_eq!(status(&harness), BUSY);
        assert_eq!(files(&harness), before);
        assert_nothing_removed(&harness);
        drop(installing);
        assert!(classic.try_begin_install().is_some(), "the slot is free");
        assert!(!ran(&harness));
    });
}

#[test]
fn an_install_or_replace_waits_for_a_removal_started_from_another_models_session() {
    run_gtk_test(|| {
        let Some(harness) = fixture("plugin-remove-shared-removal") else {
            return;
        };
        let (plus, classic) = two_sessions(&harness);
        // The Classic session's Add plugin dialog, with a checked plugin ready to install.
        let scratch = harness.roots.data_dir.parent().unwrap().to_owned();
        let (projects, staging) = (scratch.join("projects"), scratch.join("staging"));
        std::fs::create_dir_all(&staging).unwrap();
        write_plugin(&projects, "fresh", "Fresh", "go");
        classic.use_stage_options(StageOptions::new().temp_dir(staging));
        let dialog = plugin_add_ui::open(
            Some(harness.window.upcast_ref()),
            &classic,
            Rc::new(|_: &str, _: bool| {}),
        );
        dialog
            .entry()
            .set_text(&projects.join("fresh").to_string_lossy());
        dialog.check_button().emit_clicked();
        let checking = dialog.clone();
        wait_until("the check", move || {
            checking.state_phase() != Phase::Checking
        });
        assert_eq!(dialog.state_phase(), Phase::Preview);

        // A removal from the + session runs; it is held before it deletes the plugin's files.
        let release = plus.hold_next_removal();
        open_in(&harness, &PLUS, "Demo").response(gtk::ResponseType::Accept);
        let plugins = plugins_root(&harness.roots);
        assert!(plugins.join(DEMO).is_dir(), "the removal is still running");
        dialog.install_button().emit_clicked();
        assert_eq!(dialog.state_phase(), Phase::Preview, "refused");
        let errors: Vec<String> = dialog
            .error_labels()
            .iter()
            .map(|label| label.text().to_string())
            .collect();
        assert_eq!(
            errors,
            ["A plugin is being removed. Wait for it to finish."]
        );
        assert!(!plugins.join("fresh").exists());

        // Once the removal is done, the same Install works.
        drop(release);
        let watched = harness.session.clone();
        wait_until("the removal to finish", move || {
            watched
                .runtime()
                .binding_ui()
                .status
                .text()
                .starts_with("Removed")
        });
        assert!(!plugins.join(DEMO).exists());
        dialog.install_button().emit_clicked();
        let installing = dialog.clone();
        wait_until("the install", move || !installing.window().is_visible());
        assert!(plugins.join("fresh").join("manifest.json").is_file());
        assert!(!plugins.join("fresh").join("ran.marker").exists());
        assert!(!ran(&harness));
    });
}

/// `model`'s root saved as its own session would save it (`open_session`: organization, artwork
/// and touch pages included), with Lights on key 2 and, when `demo`, Demo on key 1 and on touch
/// section 1 of a model with a touch strip; a second keypad page "Second" is selected.
fn seed_like_a_session(
    roots: &feature_runtime::SessionRoots,
    model: &'static DeviceModel,
    demo: bool,
) {
    let mut layers = feature_runtime::open_session(model, roots).unwrap().layers;
    layers
        .bind("Base", Trigger::KeyPress(2), plugin(LIGHTS, "toggle"))
        .unwrap();
    if demo {
        layers
            .bind("Base", Trigger::KeyPress(1), plugin(DEMO, "send"))
            .unwrap();
        if model.has_strip() {
            layers
                .bind("Base", Trigger::ZoneTap(1), plugin(DEMO, "send"))
                .unwrap();
        }
    }
    layers.create("Second").unwrap();
    assert!(layers.select("Second"));
    layers.persist().unwrap();
}

/// How many lines of `name` only `before` has, and how many only `after` has.
fn line_changes(
    before: &BTreeMap<PathBuf, Vec<u8>>,
    after: &BTreeMap<PathBuf, Vec<u8>>,
    name: &str,
) -> (usize, usize) {
    let lines = |files: &BTreeMap<PathBuf, Vec<u8>>| -> Vec<String> {
        String::from_utf8(files[Path::new(name)].clone())
            .unwrap()
            .lines()
            .map(str::to_owned)
            .collect()
    };
    let (before, after) = (lines(before), lines(after));
    (
        before.iter().filter(|line| !after.contains(line)).count(),
        after.iter().filter(|line| !before.contains(line)).count(),
    )
}

/// touchscreen.json without its bindings, and every page's bindings.
fn touch_bindings(
    files: &BTreeMap<PathBuf, Vec<u8>>,
) -> (serde_json::Value, Vec<serde_json::Value>) {
    let mut document: serde_json::Value =
        serde_json::from_slice(&files[Path::new("touchscreen.json")]).unwrap();
    let mut bindings = Vec::new();
    for profile in document["profiles"].as_array_mut().unwrap() {
        for page in profile["pages"].as_array_mut().unwrap() {
            bindings.append(page["bindings"].as_array_mut().unwrap());
        }
    }
    (document, bindings)
}

fn counts(root: &Path, model: &'static DeviceModel, id: &str) -> PluginBindingCounts {
    LayerStore::open_at_model(root, model)
        .unwrap()
        .count_plugin_bindings(id)
}

#[test]
fn a_model_without_a_session_is_saved_from_its_own_files() {
    run_gtk_test(|| {
        let Some(harness) = fixture_with("plugin-remove-disk-roots", |roots| {
            // The Classic: layers.conf only, with page "Second" selected.
            let mut classic =
                LayerStore::open_at_model(roots.root_for(&CLASSIC), &CLASSIC).unwrap();
            classic.create("Second").unwrap();
            assert!(classic.select("Second"));
            classic.persist().unwrap();
            seed_like_a_session(roots, &PLUS_XL, true);
            seed_like_a_session(roots, &MINI, true);
            seed_like_a_session(roots, &XL, false);
        }) else {
            return;
        };
        let roots = harness.roots.clone();
        let models = [&CLASSIC, &PLUS_XL, &MINI, &XL];
        let before: Vec<_> = models
            .iter()
            .map(|model| tree(&roots.root_for(model)))
            .collect();
        let names =
            |files: &BTreeMap<PathBuf, Vec<u8>>| files.keys().cloned().collect::<Vec<PathBuf>>();
        assert_eq!(names(&before[0]), [PathBuf::from("layers.conf")]);
        for (model, files) in models.iter().zip(&before).skip(1) {
            assert!(
                files.contains_key(Path::new("touchscreen.json")),
                "{} has touch pages",
                model.name
            );
        }
        let lights: Vec<_> = models
            .iter()
            .map(|model| counts(&roots.root_for(model), model, LIGHTS))
            .collect();
        assert!(!counts(&roots.root_for(&PLUS_XL), &PLUS_XL, DEMO).is_empty());

        open(&harness, "Demo").response(gtk::ResponseType::Accept);
        let watched = harness.session.clone();
        wait_until("the removal to finish", move || {
            watched
                .runtime()
                .binding_ui()
                .status
                .text()
                .starts_with("Removed")
        });

        let after: Vec<_> = models
            .iter()
            .map(|model| tree(&roots.root_for(model)))
            .collect();
        for (index, model) in models.iter().enumerate() {
            let (before, after) = (&before[index], &after[index]);
            let root = roots.root_for(model);
            assert_eq!(
                names(after),
                names(before),
                "{}: no file is created or deleted",
                model.name
            );
            let store = LayerStore::open_at_model(&root, model).unwrap();
            assert_eq!(store.active(), "Second", "{}: the saved page", model.name);
            assert!(
                store.count_plugin_bindings(DEMO).is_empty(),
                "{}",
                model.name
            );
            assert_eq!(
                store.count_plugin_bindings(LIGHTS),
                lights[index],
                "{}",
                model.name
            );
            // Only the stores that held Demo's bindings were written.
            for (name, bytes) in after {
                let rewritten = (name == Path::new("layers.conf") && **model != XL)
                    || (name == Path::new("touchscreen.json") && **model == PLUS_XL);
                if !rewritten {
                    assert_eq!(
                        bytes,
                        &before[name],
                        "{}: {} is unchanged",
                        model.name,
                        name.display()
                    );
                }
            }
        }
        // layers.conf lost Demo's rows and nothing else, its selected page line included: the
        // Classic's key 1 and key 4 (rewritten without Demo's step), key 1 elsewhere.
        assert_eq!(line_changes(&before[0], &after[0], "layers.conf"), (2, 1));
        assert_eq!(line_changes(&before[1], &after[1], "layers.conf"), (1, 0));
        assert_eq!(line_changes(&before[2], &after[2], "layers.conf"), (1, 0));
        assert_eq!(stored(&harness, &CLASSIC, 4), Some(multi(false)));
        assert_eq!(
            stored(&harness, &CLASSIC, 3),
            Some(Action::Emit("kept".into()))
        );
        // The + XL's touch page lost Demo's binding and nothing else.
        let (rest_before, bindings_before) = touch_bindings(&before[1]);
        let (rest_after, bindings_after) = touch_bindings(&after[1]);
        assert_eq!(rest_after, rest_before);
        assert_eq!(bindings_after.len() + 1, bindings_before.len());
        assert!(bindings_after
            .iter()
            .all(|binding| bindings_before.contains(binding)));
        assert_eq!(harness.session.session_count(), 1, "no session was opened");
        assert!(!ran(&harness));
    });
}

/// The + XL root with touch pages only: `touchscreen.json` and no `layers.conf` (its keypad
/// pages were never saved, or `layers.conf` was deleted by hand). Two touch pages, the second
/// selected: Demo on the first page's section 1 and on the second page's dial 1 press, Lights
/// and a plain action on the second page.
fn seed_touch_only(roots: &feature_runtime::SessionRoots) {
    let mut layers = feature_runtime::open_session(&PLUS_XL, roots)
        .unwrap()
        .layers;
    let first = layers.touchscreen_owner("Base").unwrap().to_owned();
    let second = layers.create_touchscreen_page("Base").unwrap();
    assert_eq!(layers.touchscreen_owner("Base"), Some(second.as_str()));
    layers
        .bind(&first, Trigger::ZoneTap(1), plugin(DEMO, "send"))
        .unwrap();
    layers
        .bind("Base", Trigger::EncoderPress(1), plugin(DEMO, "send"))
        .unwrap();
    layers
        .bind("Base", Trigger::ZoneTap(2), plugin(LIGHTS, "toggle"))
        .unwrap();
    layers
        .bind("Base", Trigger::ZoneTap(3), Action::Emit("kept".into()))
        .unwrap();
    layers.persist().unwrap();
    std::fs::remove_file(roots.root_for(&PLUS_XL).join("layers.conf")).unwrap();
}

#[test]
fn a_model_with_touch_pages_only_gets_no_layer_configuration() {
    run_gtk_test(|| {
        let Some(harness) = fixture_with("plugin-remove-touch-only", seed_touch_only) else {
            return;
        };
        let root = harness.roots.root_for(&PLUS_XL);
        let before = tree(&root);
        assert!(before.contains_key(Path::new("touchscreen.json")));
        assert!(
            !before.contains_key(Path::new("layers.conf")),
            "touch pages only"
        );
        let demo = PluginBindingCounts {
            deleted: 2,
            changed: 0,
            pages: 2,
        };
        assert_eq!(counts(&root, &PLUS_XL, DEMO), demo);

        let dialog = open(&harness, "Demo");
        // Counted with the + (keys 1 and 4) and the Classic (keys 1 and 4).
        let detail = dialog.secondary_text().unwrap().to_string();
        assert!(
            detail.contains(
                "Deletes 4 bindings and removes its steps from 2 multi actions, on 4 pages."
            ),
            "{detail}"
        );
        dialog.response(gtk::ResponseType::Accept);
        let watched = harness.session.clone();
        wait_until("the removal to finish", move || {
            watched
                .runtime()
                .binding_ui()
                .status
                .text()
                .starts_with("Removed")
        });
        assert_eq!(
            status(&harness),
            "Removed \u{201c}Demo\u{201d}: its folder, its config folder, 4 bindings and its steps in 2 multi actions."
        );

        let after = tree(&root);
        assert_eq!(
            after.keys().collect::<Vec<_>>(),
            before.keys().collect::<Vec<_>>(),
            "no file is created or deleted"
        );
        for (name, bytes) in &after {
            if name != Path::new("touchscreen.json") {
                assert_eq!(bytes, &before[name], "{} is unchanged", name.display());
            }
        }
        // touchscreen.json lost Demo's two bindings and nothing else: the second page stays
        // selected.
        let (rest_before, bindings_before) = touch_bindings(&before);
        let (rest_after, bindings_after) = touch_bindings(&after);
        assert_eq!(rest_after, rest_before);
        assert_eq!(rest_after["profiles"][0]["selected"], 1);
        assert_eq!(bindings_after.len() + 2, bindings_before.len());
        assert!(bindings_after
            .iter()
            .all(|binding| bindings_before.contains(binding)));
        let store = LayerStore::open_at_model(&root, &PLUS_XL).unwrap();
        assert!(store.diagnostics().is_empty(), "{:?}", store.diagnostics());
        assert!(store.count_plugin_bindings(DEMO).is_empty());
        assert_eq!(
            store.count_plugin_bindings(LIGHTS),
            PluginBindingCounts {
                deleted: 1,
                changed: 0,
                pages: 1
            }
        );
        assert_eq!(harness.session.session_count(), 1, "no session was opened");
        assert!(!ran(&harness));
    });
}

/// `model`'s live binding on key `key` of its Base page.
fn live_in(harness: &Harness, model: &'static DeviceModel, key: u8) -> Option<Action> {
    harness
        .session
        .runtime_of(model)
        .expect("a session")
        .layers()
        .borrow()
        .binding("Base", &Trigger::KeyPress(key))
}

/// Waits until the shown session's status line starts with `start`.
fn wait_for_status(harness: &Harness, start: &'static str) {
    let watched = harness.session.clone();
    wait_until(start, move || {
        watched
            .runtime()
            .binding_ui()
            .status
            .text()
            .starts_with(start)
    });
}

#[test]
fn a_second_removal_from_another_models_session_waits_for_the_first() {
    run_gtk_test(|| {
        let Some(harness) = fixture("plugin-remove-two-removals") else {
            return;
        };
        let (plus, _classic) = two_sessions(&harness);
        let plugins = plugins_root(&harness.roots);

        // The + session's removal of Demo runs, held before it deletes the plugin's files.
        let release = plus.hold_next_removal();
        open_in(&harness, &PLUS, "Demo").response(gtk::ResponseType::Accept);
        assert!(
            plugins.join(DEMO).is_dir(),
            "the first removal is still running"
        );

        // Remove in the Classic session is refused, for another plugin and for Demo itself.
        open_in(&harness, &CLASSIC, "Lights").response(gtk::ResponseType::Accept);
        assert_eq!(
            status(&harness),
            "Could not remove \u{201c}Lights\u{201d}: another plugin is being added or removed. Wait for it to finish. Nothing was removed."
        );
        assert!(plugins.join(LIGHTS).join("manifest.json").is_file());
        assert_eq!(
            std::fs::read(config_folder(&harness.roots, LIGHTS).join("token")).unwrap(),
            b"secret"
        );
        for model in [&PLUS, &CLASSIC] {
            assert_eq!(
                live_in(&harness, model, 2),
                Some(plugin(LIGHTS, "toggle")),
                "{}",
                model.name
            );
        }
        harness.session.runtime().binding_ui().status.set_text("");
        open_in(&harness, &CLASSIC, "Demo").response(gtk::ResponseType::Accept);
        assert_eq!(status(&harness), BUSY);
        assert!(
            plugins.join(DEMO).is_dir(),
            "the first removal is still running"
        );

        // The first one finishes once released.
        drop(release);
        wait_for_status(&harness, "Removed \u{201c}Demo");
        assert_eq!(
            status(&harness),
            "Removed \u{201c}Demo\u{201d}: its folder, its config folder, 2 bindings and its steps in 2 multi actions."
        );
        assert!(!plugins.join(DEMO).exists());

        // Then the Classic session's removal works.
        open_in(&harness, &CLASSIC, "Lights").response(gtk::ResponseType::Accept);
        wait_for_status(&harness, "Removed \u{201c}Lights");
        assert_eq!(
            status(&harness),
            "Removed \u{201c}Lights\u{201d}: its folder, its config folder and 2 bindings."
        );
        assert!(std::fs::symlink_metadata(plugins.join(LIGHTS)).is_err());
        assert!(std::fs::symlink_metadata(config_folder(&harness.roots, LIGHTS)).is_err());
        for model in [&PLUS, &CLASSIC] {
            assert_eq!(live_in(&harness, model, 2), None, "{}", model.name);
            assert_eq!(
                live_in(&harness, model, 3),
                Some(Action::Emit("kept".into())),
                "{}",
                model.name
            );
        }
        assert!(!ran(&harness));
    });
}

#[test]
fn a_removal_worker_that_panics_frees_the_slot_and_reports_the_failure() {
    run_gtk_test(|| {
        let Some(harness) = fixture("plugin-remove-panic") else {
            return;
        };
        let hub = hub(&harness);
        hub.panic_next_removal();
        open(&harness, "Demo").response(gtk::ResponseType::Accept);
        wait_for_status(&harness, "The removal of");

        // A failure, saying what had gone already; never a success.
        assert_eq!(
            status(&harness),
            "The removal of \u{201c}Demo\u{201d} stopped unexpectedly. Already removed: 2 bindings and its steps in 2 multi actions (Stream Deck Classic, Stream Deck +). Check the plugins folder before trying again."
        );
        let label = harness.session.runtime().binding_ui().status.clone();
        assert!(label.has_css_class("feedback-error"));
        assert!(!label.has_css_class("feedback-success"));
        // It stopped before the plugin's files: Demo stays installed, enabled and listed.
        let plugins = plugins_root(&harness.roots);
        assert!(plugins.join(DEMO).join("manifest.json").is_file());
        assert_eq!(
            std::fs::read(config_folder(&harness.roots, DEMO).join("token")).unwrap(),
            b"secret"
        );
        assert_eq!(enabled(&harness), serde_json::json!([DEMO]));
        assert!(remove_button(&harness, "Demo").is_some());
        assert_eq!(live(&harness, 1), None, "the bindings had gone before");
        assert_eq!(stored(&harness, &CLASSIC, 1), None);

        // The slot is free: an install can begin, and so can the next removal.
        let installing = hub.try_begin_install();
        assert!(installing.is_some(), "the slot is free");
        drop(installing);
        open(&harness, "Demo").response(gtk::ResponseType::Accept);
        wait_for_status(&harness, "Removed");
        assert_eq!(
            status(&harness),
            "Removed \u{201c}Demo\u{201d}: its folder and its config folder."
        );
        assert!(std::fs::symlink_metadata(plugins.join(DEMO)).is_err());
        assert!(hub.try_begin_install().is_some(), "the slot is free again");
        assert!(!ran(&harness));
    });
}
