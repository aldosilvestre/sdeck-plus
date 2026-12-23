//! Removing a plugin from its sidebar item (odd/tasks/plugin-remove.md S3, S4, S7, S8;
//! odd/tasks/plugin-sidebar-style.md S9.4, L23: the trash icon is in the opened item's control
//! row, right after Details; the header row has none) in the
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

pub(super) fn plugins_root(roots: &feature_runtime::SessionRoots) -> PathBuf {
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

pub(super) fn descendants<T: IsA<gtk::Widget>>(widget: &gtk::Widget, found: &mut Vec<T>) {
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

/// The item (`catalog-section`) a header belongs to: the header's parent.
fn section_of(header: &Button) -> Option<GtkBox> {
    let mut up = header.parent();
    while let Some(widget) = up {
        if widget.has_css_class("catalog-section") {
            return widget.downcast::<GtkBox>().ok();
        }
        up = widget.parent();
    }
    None
}

/// The header toggle of `item`: its first `catalog-category` button.
pub(super) fn header_of(item: &GtkBox) -> Button {
    let mut buttons: Vec<Button> = Vec::new();
    descendants(item.upcast_ref(), &mut buttons);
    buttons
        .into_iter()
        .find(|button| button.has_css_class("catalog-category"))
        .expect("the item's header")
}

/// The item's body: the revealer that holds the control row, the actions and the bindings.
pub(super) fn revealer_of(item: &GtkBox) -> gtk::Revealer {
    item.last_child()
        .and_downcast::<gtk::Revealer>()
        .expect("the item's revealer")
}

/// The item's control row: the switch, its state, Details and the trash.
pub(super) fn controls_of(item: &GtkBox) -> GtkBox {
    let mut rows: Vec<GtkBox> = Vec::new();
    descendants(item.upcast_ref(), &mut rows);
    rows.into_iter()
        .find(|row| row.has_css_class("plugin-controls"))
        .expect("the item's control row")
}

/// The direct children of `parent`, in order.
pub(super) fn children_of(parent: &impl IsA<gtk::Widget>) -> Vec<gtk::Widget> {
    let mut parts = Vec::new();
    let mut child = parent.first_child();
    while let Some(widget) = child {
        child = widget.next_sibling();
        parts.push(widget);
    }
    parts
}

/// Whether `widget` lies wholly inside the viewport of the library `item` is in (a pixel of slack
/// for rounding).
pub(super) fn in_viewport(
    window: &gtk::Widget,
    item: &GtkBox,
    widget: &impl IsA<gtk::Widget>,
) -> bool {
    let (Some(view), Some(bounds)) = (
        library_of(item).compute_bounds(window),
        widget.compute_bounds(window),
    ) else {
        return false;
    };
    bounds.x() >= view.x() - 1.0
        && bounds.y() >= view.y() - 1.0
        && bounds.x() + bounds.width() <= view.x() + view.width() + 1.0
        && bounds.y() + bounds.height() <= view.y() + view.height() + 1.0
}

/// Opens `item` through its header, as a click does (the library scrolls it into view), and waits
/// until its control row is laid out and inside the library's viewport. An item that is open
/// already is left as it is.
pub(super) fn open_item(harness: &Harness, item: &GtkBox) {
    if !revealer_of(item).reveals_child() {
        header_of(item).emit_clicked();
    }
    let (window, item, revealer) = (
        harness.window.clone().upcast::<gtk::Widget>(),
        item.clone(),
        revealer_of(item),
    );
    wait_until("the opened item's control row to be in view", move || {
        revealer.is_child_revealed() && {
            let controls = controls_of(&item);
            controls.is_mapped() && in_viewport(&window, &item, &controls)
        }
    });
}

/// What a header's row holds, in order: the icon, the name, the marks, the count, the chevron.
fn header_line(header: &Button) -> Vec<gtk::Widget> {
    let line = header.child().expect("the header's row");
    let mut parts = Vec::new();
    let mut child = line.first_child();
    while let Some(widget) = child {
        child = widget.next_sibling();
        parts.push(widget);
    }
    parts
}

/// The library's scroller, from an item's header.
pub(super) fn library_of(item: &GtkBox) -> gtk::ScrolledWindow {
    item.ancestor(gtk::ScrolledWindow::static_type())
        .and_downcast::<gtk::ScrolledWindow>()
        .expect("the library's scroller")
}

/// Whether a pointer click at the centre of `widget` is delivered to it (or to something in it)
/// rather than to a widget under or around it.
pub(super) fn click_lands_on(window: &gtk::Widget, widget: &impl IsA<gtk::Widget>) -> bool {
    let bounds = widget.compute_bounds(window).expect("bounds in the window");
    window
        .pick(
            f64::from(bounds.x() + bounds.width() / 2.0),
            f64::from(bounds.y() + bounds.height() / 2.0),
            gtk::PickFlags::DEFAULT,
        )
        .is_some_and(|picked| picked == *widget.upcast_ref() || picked.is_ancestor(widget))
}

/// Scrolls the library to its end, where the Plugins group is, and lets the window draw it.
fn scroll_to_plugins(harness: &Harness) {
    // Laid out first: the scroller knows its range only then.
    super::wait_for_frame(&harness.window);
    let item = preface(harness, "Demo").expect("a plugin item");
    let adjustment = library_of(&item).vadjustment();
    adjustment.set_value(adjustment.upper() - adjustment.page_size());
    super::wait_for_frame(&harness.window);
}

/// [`preface`], looked for under `within` only: the item whose header shows `name`.
pub(super) fn preface_in(within: &gtk::Widget, name: &str) -> Option<GtkBox> {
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
        .and_then(|header| section_of(&header))
}

fn remove_button(harness: &Harness, name: &str) -> Option<Button> {
    remove_button_in(harness.window.upcast_ref(), name)
}

/// The item's quiet trash button: its tooltip starts with the line "Remove plugin…".
pub(super) fn remove_button_in(within: &gtk::Widget, name: &str) -> Option<Button> {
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
    confirmations_of(&harness.window)
}

/// The confirmations open over `window`.
pub(super) fn confirmations_of(window: &ApplicationWindow) -> Vec<gtk::MessageDialog> {
    gtk::Window::list_toplevels()
        .into_iter()
        .filter_map(|toplevel| toplevel.downcast::<gtk::MessageDialog>().ok())
        .filter(|dialog| {
            dialog.is_visible() && dialog.transient_for().as_ref() == Some(window.upcast_ref())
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
        // rows' trash, with no text, in the control row of the opened item, beside Details.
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
            let item = preface(&harness, name).expect("the item");
            assert_eq!(
                remove.parent().as_ref(),
                Some(controls_of(&item).upcast_ref()),
                "{name}: in the opened item's control row"
            );
            assert!(
                remove.is_ancestor(&revealer_of(&item)),
                "{name}: in the opened body, not on the header row"
            );
            assert_eq!(
                remove
                    .prev_sibling()
                    .and_downcast::<gtk::MenuButton>()
                    .map(|details| {
                        details
                            .tooltip_text()
                            .and_then(|tip| tip.lines().next().map(str::to_owned))
                    }),
                Some(Some("Details".to_owned())),
                "{name}: right after the Details button"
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

/// odd/tasks/plugin-sidebar-style.md S9.4 (L18, L23): Remove is a quiet trash icon in the error
/// colour, a 28x28 hit box at the right end of the opened item's control row, right after the
/// Details button, whole inside the 250px library and clear of its scrollbar's gutter, with no
/// fill, whether the plugin is on or off.
#[test]
fn the_remove_icon_is_quiet_error_coloured_and_a_28px_hit_box_right_after_details() {
    run_gtk_test(|| {
        let Some(harness) = fixture("plugin-remove-icon") else {
            return;
        };
        for dark in [true, false] {
            let _look = super::preview_model_tests::ExplicitLook::apply_with(dark);
            let window: gtk::Widget = harness.window.clone().upcast();
            let look = if dark { "dark" } else { "light" };
            for name in ["Demo", "Lights"] {
                let item = preface(&harness, name).expect("the plugin's item");
                open_item(&harness, &item);
                let remove = remove_button(&harness, name).expect("a Remove button");
                assert!(
                    remove.is_sensitive() && remove.is_mapped(),
                    "{name} ({look}): shown and usable"
                );
                assert_eq!(
                    (remove.width(), remove.height()),
                    (28, 28),
                    "{name} ({look}): a 28x28 hit box"
                );
                // Details is the same size and the trash follows it directly.
                let details = remove.prev_sibling().expect("Details");
                assert!(details.is::<gtk::MenuButton>(), "{name} ({look}): Details");
                assert_eq!(
                    details
                        .tooltip_text()
                        .and_then(|tip| tip.lines().next().map(str::to_owned))
                        .as_deref(),
                    Some("Details"),
                    "{name} ({look})"
                );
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
                let gap = button.x() - (before.x() + before.width());
                assert!(
                    (-0.5..=8.0).contains(&gap),
                    "{name} ({look}): right after Details, {gap}px apart: {button:?} vs {before:?}"
                );
                assert!(
                    ((button.y() + button.height() / 2.0) - (before.y() + before.height() / 2.0))
                        .abs()
                        <= 1.0,
                    "{name} ({look}): on Details' line: {button:?} vs {before:?}"
                );
                // At the right end of the row, inside the library and out of its gutter.
                let row = remove.parent().expect("the control row");
                let (row_bounds, view) = (
                    row.compute_bounds(&window).unwrap(),
                    library_of(&item).compute_bounds(&window).unwrap(),
                );
                assert!(
                    button.x() + button.width()
                        <= view.x() + view.width() - LIBRARY_GUTTER as f32 + 0.5,
                    "{name} ({look}): clear of the scrollbar's gutter: {button:?} in {view:?}"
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
                header_of(&item).emit_clicked();
            }
        }
    });
}

/// A plugin item opened from the unscrolled list at the default 1150x884 window shows, in one row
/// inside the library's viewport, the switch, "On"/"Off", Details and the trash right after it
/// (odd/tasks/plugin-sidebar-style.md S9.3, S9.4; L23): the control the user was promised beside
/// the information icon is on screen as soon as the item opens, without scrolling by hand.
#[test]
fn opening_a_plugin_item_from_the_unscrolled_list_shows_switch_state_details_and_trash_in_one_row()
{
    run_gtk_test(|| {
        let Some(harness) = fixture("plugin-remove-open-row") else {
            return;
        };
        let window: gtk::Widget = harness.window.clone().upcast();
        super::wait_for_frame(&harness.window);
        assert_eq!(
            (harness.window.width(), harness.window.height()),
            (DEFAULT_WIDTH, DEFAULT_HEIGHT),
            "the default window size (run under a screen of at least 1920x1080)"
        );
        for name in ["Demo", "Lights"] {
            let item = preface(&harness, name).expect("the item");
            let adjustment = library_of(&item).vadjustment();
            adjustment.set_value(0.0);
            super::wait_for_frame(&harness.window);
            assert_eq!(adjustment.value(), 0.0, "{name}: the list is not scrolled");
            assert!(!revealer_of(&item).reveals_child(), "{name}: closed");
            let remove = remove_button(&harness, name).expect("a Remove button");
            assert!(!remove.is_mapped(), "{name}: a closed item shows no body");

            open_item(&harness, &item);

            let parts = children_of(&controls_of(&item));
            let kinds: Vec<String> = parts
                .iter()
                .map(|part| part.type_().name().to_owned())
                .collect();
            assert_eq!(
                kinds,
                ["GtkSwitch", "GtkLabel", "GtkMenuButton", "GtkButton"],
                "{name}: the switch, its state, Details, the trash"
            );
            assert_eq!(parts[3], remove.clone().upcast::<gtk::Widget>(), "{name}");
            assert_eq!(parts[2].next_sibling().as_ref(), Some(&parts[3]), "{name}");
            let mut previous: Option<gtk::graphene::Rect> = None;
            let mut centres = Vec::new();
            for (index, part) in parts.iter().enumerate() {
                assert!(part.is_mapped(), "{name}: part {index} is mapped");
                assert!(
                    in_viewport(&window, &item, part),
                    "{name}: part {index} is inside the viewport: {:?}",
                    part.compute_bounds(&window)
                );
                let bounds = part.compute_bounds(&window).unwrap();
                if let Some(before) = previous {
                    assert!(
                        before.x() + before.width() <= bounds.x() + 0.5,
                        "{name}: left to right, part {index}: {before:?} then {bounds:?}"
                    );
                }
                centres.push(bounds.y() + bounds.height() / 2.0);
                previous = Some(bounds);
            }
            // The switch is taller than the 28px tools; every centre is on the row's line.
            assert!(
                centres
                    .windows(2)
                    .all(|pair| (pair[0] - pair[1]).abs() <= 2.0),
                "{name}: one row: {centres:?}"
            );
            header_of(&item).emit_clicked();
        }
    });
}

/// Plugin headers are plain category-style rows again (L23): the header is the item's first
/// child, there is no overlay, gap or second button on the header row, the count capsule has its
/// natural width, and the line is the category's (icon, name, "Off" while disabled, count,
/// chevron).
#[test]
fn a_plugin_header_row_is_a_plain_category_row_with_no_button_besides_the_header() {
    run_gtk_test(|| {
        let Some(harness) = fixture("plugin-remove-header-plain") else {
            return;
        };
        let kinds = |header: &Button| -> Vec<String> {
            header_line(header)
                .iter()
                .map(|part| part.type_().name().to_owned())
                .collect()
        };
        let basic = preface(&harness, "Basic").expect("the Basic category");
        let category = kinds(&header_of(&basic));
        assert_eq!(
            category,
            ["GtkDrawingArea", "GtkLabel", "GtkLabel", "GtkImage"]
        );
        for (name, enabled) in [("Demo", true), ("Lights", false)] {
            let item = preface(&harness, name).expect("the item");
            let header = header_of(&item);
            assert_eq!(
                header.parent().as_ref(),
                Some(item.upcast_ref()),
                "{name}: the header is a direct child of its item"
            );
            assert_eq!(
                item.first_child().as_ref(),
                Some(header.upcast_ref()),
                "{name}: and its first one"
            );
            let mut overlays: Vec<gtk::Overlay> = Vec::new();
            descendants(item.upcast_ref(), &mut overlays);
            assert!(overlays.is_empty(), "{name}: no overlay on the header row");
            let mut buttons: Vec<Button> = Vec::new();
            descendants(item.upcast_ref(), &mut buttons);
            let revealer = revealer_of(&item);
            let outside_body: Vec<&Button> = buttons
                .iter()
                .filter(|button| !button.is_ancestor(&revealer))
                .collect();
            assert_eq!(
                outside_body,
                [&header],
                "{name}: the header row holds no button besides the header"
            );
            assert!(
                !header.is_ancestor(&revealer)
                    && header.next_sibling().as_ref() == Some(revealer.upcast_ref()),
                "{name}: the header, then the body"
            );
            // Icon, name, "Off" while disabled, count, chevron: no gap for a trash.
            let mut expected = vec!["GtkDrawingArea", "GtkLabel"];
            if !enabled {
                expected.push("GtkLabel");
            }
            expected.extend(["GtkLabel", "GtkImage"]);
            assert_eq!(kinds(&header), expected, "{name}: the header's line");
            if enabled {
                assert_eq!(kinds(&header), category, "{name}: as a category's line");
            }
            let line = header_line(&header);
            let count = line[line.len() - 2]
                .clone()
                .downcast::<Label>()
                .expect("the count");
            assert!(count.has_css_class("catalog-count"), "{name}");
            assert_eq!(
                count.width_chars(),
                -1,
                "{name}: the count capsule has its natural width"
            );
        }
    });
}

/// Clicking the trash beside Details opens the confirmation and nothing else: the item stays as
/// it was, open, and cancelling changes nothing.
#[test]
fn clicking_the_trash_beside_details_opens_the_confirmation_and_leaves_the_item_open() {
    run_gtk_test(|| {
        let Some(harness) = fixture("plugin-remove-click") else {
            return;
        };
        let chevron = |header: &Button| {
            header_line(header)
                .pop()
                .and_downcast::<gtk::Image>()
                .and_then(|image| image.icon_name())
        };
        for name in ["Demo", "Lights"] {
            let item = preface(&harness, name).expect("the item");
            let (header, revealer) = (header_of(&item), revealer_of(&item));
            open_item(&harness, &item);
            let remove = remove_button(&harness, name).expect("a Remove button");
            assert!(remove.is_mapped(), "{name}: the trash is shown");
            assert!(
                click_lands_on(harness.window.upcast_ref(), &remove),
                "{name}: a click lands on the trash, not on the header or the scrollbar"
            );
            let arrow = chevron(&header);
            assert_eq!(arrow.as_deref(), Some("pan-down-symbolic"), "{name}: open");
            let before = files(&harness);

            let dialog = open(&harness, name);

            assert_eq!(
                dialog.text().as_deref(),
                Some(format!("Remove \u{201c}{name}\u{201d}?").as_str())
            );
            assert!(revealer.reveals_child(), "{name}: the item stayed open");
            assert_eq!(chevron(&header), arrow, "{name}: its chevron");
            for _ in 0..4 {
                super::wait_for_frame(&harness.window);
            }
            assert!(revealer.reveals_child(), "{name}: still open");
            dialog.response(gtk::ResponseType::Cancel);
            assert!(confirmations(&harness).is_empty());
            assert_eq!(files(&harness), before, "asking changes nothing");
            assert!(revealer.reveals_child(), "{name}: open after Cancel");
            header.emit_clicked();
        }
        assert_nothing_removed(&harness);
    });
}

/// The opened item's control row holds, in order, the switch, "On"/"Off", the Details button and
/// the trash (L23), so a plugin has exactly one Remove button and only it is red.
#[test]
fn the_opened_items_control_row_holds_the_switch_the_state_details_and_the_trash_in_that_order() {
    run_gtk_test(|| {
        let Some(harness) = fixture("plugin-remove-control-row") else {
            return;
        };
        for (name, state) in [("Demo", "On"), ("Lights", "Off")] {
            let item = preface(&harness, name).expect("the item");
            open_item(&harness, &item);
            let parts = children_of(&controls_of(&item));
            let kinds: Vec<String> = parts
                .iter()
                .map(|part| part.type_().name().to_owned())
                .collect();
            assert_eq!(
                kinds,
                ["GtkSwitch", "GtkLabel", "GtkMenuButton", "GtkButton"],
                "{name}: the switch, its state, Details and the trash"
            );
            assert_eq!(
                parts[1].downcast_ref::<Label>().map(|label| label.text()),
                Some(state.into()),
                "{name}: the state"
            );
            let first_line = |widget: &gtk::Widget| {
                widget
                    .tooltip_text()
                    .and_then(|tip| tip.lines().next().map(str::to_owned))
            };
            assert_eq!(first_line(&parts[2]).as_deref(), Some("Details"), "{name}");
            assert_eq!(first_line(&parts[3]).as_deref(), Some(REMOVE), "{name}");
            assert!(parts[3].has_css_class("destructive-action"), "{name}");
            assert_eq!(
                parts[2].next_sibling().as_ref(),
                Some(&parts[3]),
                "{name}: the trash right after Details"
            );
            assert!(
                parts.iter().all(|part| part.is_mapped()),
                "{name}: every control of the row is shown"
            );
            let mut buttons: Vec<Button> = Vec::new();
            descendants(item.upcast_ref(), &mut buttons);
            let trashes = buttons
                .iter()
                .filter(|button| first_line(button.upcast_ref()).as_deref() == Some(REMOVE))
                .count();
            assert_eq!(trashes, 1, "{name}: one Remove button in the whole item");
            let controls = controls_of(&item);
            assert_eq!(
                buttons
                    .iter()
                    .filter(|button| button.has_css_class("destructive-action"))
                    .map(|button| button.is_ancestor(&controls))
                    .collect::<Vec<_>>(),
                [true],
                "{name}: the only red button is in the control row"
            );
            header_of(&item).emit_clicked();
        }
    });
}

/// Built-in category rows have no trash: they keep their header as the first child of the item
/// and their line of icon, name, count and chevron.
#[test]
fn built_in_category_rows_have_no_trash() {
    run_gtk_test(|| {
        let Some(harness) = fixture("plugin-remove-built-ins") else {
            return;
        };
        for name in [
            "Basic",
            "System",
            "Multimedia",
            "Organization",
            "Device",
            "OBS",
        ] {
            let item = preface(&harness, name).unwrap_or_else(|| panic!("the {name} category"));
            let header = header_of(&item);
            assert_eq!(
                item.first_child().as_ref(),
                Some(header.upcast_ref()),
                "{name}: the header is the item's first child"
            );
            let kinds: Vec<String> = header_line(&header)
                .iter()
                .map(|part| part.type_().name().to_owned())
                .collect();
            assert_eq!(
                kinds,
                ["GtkDrawingArea", "GtkLabel", "GtkLabel", "GtkImage"],
                "{name}: icon, name, count, chevron"
            );
            let mut buttons: Vec<Button> = Vec::new();
            descendants(item.upcast_ref(), &mut buttons);
            assert!(
                buttons.iter().all(|button| {
                    !button.has_css_class("destructive-action")
                        && button
                            .tooltip_text()
                            .is_none_or(|tip| !tip.starts_with("Remove"))
                }),
                "{name}: no trash"
            );
        }
    });
}

/// Tab goes from the switch to Details and from Details to the trash (and back), and the
/// keyboard's activation (Enter or Space on a focused button) opens the confirmation without
/// closing the item.
#[test]
fn tab_reaches_details_then_the_trash_and_the_keyboard_activates_it() {
    run_gtk_test(|| {
        let Some(harness) = fixture("plugin-remove-tab") else {
            return;
        };
        harness.window.present();
        let item = preface(&harness, "Lights").expect("the item");
        let revealer = revealer_of(&item);
        open_item(&harness, &item);
        let parts = children_of(&controls_of(&item));
        let (switch, details, remove) = (parts[0].clone(), parts[2].clone(), parts[3].clone());
        assert!(remove.is_focusable() && remove.is_sensitive());
        let focused = || gtk::prelude::GtkWindowExt::focus(&harness.window);
        let in_details = |widget: &Option<gtk::Widget>| {
            widget
                .as_ref()
                .is_some_and(|widget| *widget == details || widget.is_ancestor(&details))
        };
        assert!(switch.grab_focus(), "the switch takes focus");
        assert!(harness.window.child_focus(gtk::DirectionType::TabForward));
        assert!(
            in_details(&focused()),
            "Tab goes from the switch to Details, not {:?}",
            focused()
        );
        assert!(harness.window.child_focus(gtk::DirectionType::TabForward));
        assert_eq!(
            focused().as_ref(),
            Some(remove.upcast_ref()),
            "Tab goes from Details to the trash"
        );
        assert!(harness.window.child_focus(gtk::DirectionType::TabBackward));
        assert!(
            in_details(&focused()),
            "Shift+Tab goes back to Details, not {:?}",
            focused()
        );
        assert!(harness.window.child_focus(gtk::DirectionType::TabBackward));
        assert_eq!(
            focused().as_ref(),
            Some(&switch),
            "Shift+Tab goes back to the switch"
        );
        assert!(remove.grab_focus(), "the trash takes keyboard focus");
        // Enter and Space activate a focused button: its `activate` action clicks it.
        assert!(remove.activate(), "the trash is activatable");
        let shown = harness.window.clone();
        wait_until("the confirmation", move || {
            !confirmations_of(&shown).is_empty()
        });
        let dialogs = confirmations(&harness);
        assert_eq!(dialogs.len(), 1);
        assert_eq!(
            dialogs[0].text().as_deref(),
            Some("Remove \u{201c}Lights\u{201d}?")
        );
        assert!(revealer.reveals_child(), "the item stayed open");
        dialogs[0].response(gtk::ResponseType::Cancel);
    });
}

/// At the default 1150x884 window and an 11 pt font, a long plugin name that is also off and has
/// a missing required command ellipsizes in its plain header row, which keeps the marks, the
/// count and the chevron whole inside the 250px panel and gives the name all the room left; the
/// opened item's control row (switch, state, Details, trash) is whole inside the panel and clear
/// of the scrollbar's gutter.
#[test]
fn a_long_plugin_name_ellipsizes_and_its_header_and_control_row_stay_inside_the_library() {
    run_gtk_test(|| {
        const LONG: &str = "An extremely long plugin name that fits no library at all";
        let Some(harness) = fixture_with("plugin-remove-header-long", |roots| {
            let plugins = plugins_root(roots);
            write_plugin(&plugins, "long", LONG, "go");
            let path = plugins.join("long/manifest.json");
            let mut manifest: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            manifest["requirements"] = serde_json::json!([
                {"kind": "command", "name": "sdeck-absent-helper-command"}
            ]);
            std::fs::write(&path, manifest.to_string()).unwrap();
        }) else {
            return;
        };
        for dark in [true, false] {
            let _look = super::preview_model_tests::ExplicitLook::apply_with(dark);
            let _font = Font::set("Sans 11");
            let window: gtk::Widget = harness.window.clone().upcast();
            scroll_to_plugins(&harness);
            assert_eq!(
                (harness.window.width(), harness.window.height()),
                (DEFAULT_WIDTH, DEFAULT_HEIGHT)
            );
            let panel = descendants_with_class(&window, "settings-sidebar");
            assert_eq!(
                panel.width(),
                LIBRARY_WIDTH,
                "the library keeps its {LIBRARY_WIDTH}px"
            );
            let panel_bounds = panel.compute_bounds(&window).unwrap();
            let right = panel_bounds.x() + panel_bounds.width();
            for name in [LONG, "Demo", "Lights"] {
                let item = preface(&harness, name).unwrap_or_else(|| panic!("{name}'s item"));
                let header = header_of(&item);
                let line = header_line(&header);
                // icon, name, marks (Off, warning), count, chevron.
                let marks = line.len() - 4;
                assert_eq!(
                    marks,
                    match name {
                        LONG => 2,
                        "Lights" => 1,
                        _ => 0,
                    },
                    "{name}: its marks"
                );
                let mut previous: Option<gtk::graphene::Rect> = None;
                for (index, part) in line.iter().enumerate() {
                    let bounds = part.compute_bounds(&window).unwrap();
                    assert!(
                        bounds.x() >= panel_bounds.x() - 0.5 && bounds.x() + bounds.width() <= right + 0.5,
                        "{name} (part {index}): inside the 250px panel: {bounds:?} in {panel_bounds:?}"
                    );
                    // Left to right with no overlap: icon, name, marks, count, chevron.
                    if let Some(before) = previous {
                        assert!(
                            before.x() + before.width() <= bounds.x() + 0.5,
                            "{name}: no overlap in the row: {before:?} then {bounds:?}"
                        );
                    }
                    previous = Some(bounds);
                }
                let title = line[1].clone().downcast::<Label>().unwrap();
                assert_eq!(
                    title.layout().is_ellipsized(),
                    name == LONG,
                    "{name}: ellipsis"
                );
                assert!(title.width() >= 12, "{name}: the name keeps some room");
                // The name has all the width the row has left: nothing else takes it.
                let row = header.child().and_downcast::<GtkBox>().expect("the row");
                let others: f32 = line
                    .iter()
                    .filter(|part| **part != *title.upcast_ref::<gtk::Widget>())
                    .map(|part| part.compute_bounds(&row).unwrap().width())
                    .sum();
                let gaps = (row.spacing() * (line.len() as i32 - 1)) as f32;
                let remaining = row.width() as f32 - others - gaps;
                let taken = title.compute_bounds(&row).unwrap().width();
                assert!(
                    (taken - remaining).abs() < 1.0,
                    "{name}: the name has the row's whole remaining width ({taken} of {remaining})"
                );
                if name == LONG {
                    assert_eq!(
                        header.tooltip_text().as_deref(),
                        Some(format!("{LONG}\nShow or hide its actions and bindings").as_str()),
                        "the full name is in the tooltip"
                    );
                }
            }
            // Opened: the control row is whole in the panel and out of the scrollbar's gutter.
            for name in [LONG, "Demo", "Lights"] {
                let item = preface(&harness, name).unwrap_or_else(|| panic!("{name}'s item"));
                open_item(&harness, &item);
                let parts = children_of(&controls_of(&item));
                assert_eq!(parts.len(), 4, "{name}: switch, state, Details, trash");
                let mut previous: Option<gtk::graphene::Rect> = None;
                for (index, part) in parts.iter().enumerate() {
                    let bounds = part.compute_bounds(&window).unwrap();
                    assert!(
                        bounds.x() >= panel_bounds.x() - 0.5
                            && bounds.x() + bounds.width() <= right - LIBRARY_GUTTER as f32 + 0.5,
                        "{name} (control {index}): inside the panel, out of the gutter: {bounds:?} in {panel_bounds:?}"
                    );
                    if let Some(before) = previous {
                        assert!(
                            before.x() + before.width() <= bounds.x() + 0.5,
                            "{name}: no overlap in the control row: {before:?} then {bounds:?}"
                        );
                    }
                    previous = Some(bounds);
                }
                assert_eq!((parts[3].width(), parts[3].height()), (28, 28), "{name}");
                header_of(&item).emit_clicked();
            }
        }
    });
}

/// `gtk-font-name` set for a while; restores what it replaced when dropped.
struct Font {
    settings: gtk::Settings,
    saved: Option<glib::GString>,
}

impl Font {
    fn set(font: &str) -> Self {
        let settings = gtk::Settings::default().unwrap();
        let saved = settings.gtk_font_name();
        settings.set_gtk_font_name(Some(font));
        Self { settings, saved }
    }
}

impl Drop for Font {
    fn drop(&mut self) {
        self.settings.set_gtk_font_name(self.saved.as_deref());
    }
}

/// The first widget under `within` with CSS class `class`.
fn descendants_with_class(within: &gtk::Widget, class: &str) -> gtk::Widget {
    let mut found: Vec<gtk::Widget> = Vec::new();
    descendants(within, &mut found);
    found
        .into_iter()
        .find(|widget| widget.has_css_class(class) && widget.is_drawable())
        .unwrap_or_else(|| panic!("no widget with class {class}"))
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
pub(super) fn session_page(harness: &Harness, model: &'static DeviceModel) -> gtk::Widget {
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

#[test]
fn removing_a_plugin_saves_the_edit_being_typed_before_it_counts_the_bindings() {
    run_gtk_test(|| {
        let Some(harness) = fixture("plugin-remove-pending-edit") else {
            return;
        };
        let runtime = harness.session.runtime();
        let ui = runtime.binding_ui().clone();
        // Key 1 runs Demo; its replacement is still waiting for its pause.
        ui.select_control(ControlKind::Button, Some(1), true)
            .unwrap();
        ui.load_selected_binding(runtime.layers());
        ui.action_picker.set_selected(4);
        ui.text_entry.set_text("mine");
        assert!(ui.autosave.is_waiting());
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
        // Only the Classic's key still ran Demo: the + key was already something else.
        assert!(
            status(&harness).contains("1 binding and"),
            "{}",
            status(&harness)
        );
        assert_eq!(live(&harness, 1), Some(Action::Emit("mine".into())));
        assert_eq!(
            stored(&harness, &PLUS, 1),
            Some(Action::Emit("mine".into()))
        );
    });
}

// A live model's save fails (odd/tasks/guided-workspace.md T3): its bindings were taken out of
// memory to be saved without them, so they come back, and nothing claims they are gone.
#[test]
fn a_live_model_whose_save_fails_gets_its_bindings_back() {
    run_gtk_test(|| {
        let Some(harness) = fixture("plugin-remove-save-failure") else {
            return;
        };
        let seen = Rc::new(RefCell::new(Vec::<String>::new()));
        let log = seen.clone();
        harness
            .session
            .runtime()
            .binding_ui()
            .status
            .connect_label_notify(move |label| log.borrow_mut().push(label.text().to_string()));
        let dialog = open(&harness, "Demo");
        // layers.conf of the live model cannot be written.
        let path = harness.roots.root_for(&PLUS).join("layers.conf");
        let previous = std::fs::read(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        std::fs::write(path.join("sentinel"), b"keep").unwrap();
        dialog.response(gtk::ResponseType::Accept);
        let watched = seen.clone();
        wait_until("the removal and the closing write to report", move || {
            let seen = watched.borrow();
            seen.iter()
                .any(|message| message.starts_with("Could not remove"))
                && seen
                    .iter()
                    .any(|message| message.contains("disk still refuses"))
        });
        std::fs::remove_dir_all(&path).unwrap();
        std::fs::write(&path, previous).unwrap();
        let removal = seen
            .borrow()
            .iter()
            .find(|message| message.starts_with("Could not remove"))
            .cloned()
            .unwrap();
        assert!(
            removal.contains("saving the Stream Deck + configuration failed"),
            "{removal}"
        );
        assert!(
            removal.ends_with(
                "Already removed: 1 binding and its steps in 1 multi action (Stream Deck Classic). Its folder and config folder were kept."
            ),
            "only what was saved counts as removed: {removal}"
        );
        assert_eq!(live(&harness, 1), Some(plugin(DEMO, "send")));
        assert_eq!(live(&harness, 4), Some(multi(true)));
        for key in [1, 2, 3, 4] {
            assert_eq!(
                stored(&harness, &PLUS, key),
                live(&harness, key),
                "key {key}"
            );
        }
        assert!(plugins_root(&harness.roots).join(DEMO).exists());
    });
}
