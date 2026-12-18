//! Opt-in captures of the Action library's plugin section for visual review:
//! `STREAMDECK_PLUGIN_SECTION_QA_DIR` names the folder; unset = nothing runs or is written.
//!
//! The real window over scratch roots (`model_session_tests::start`, a Stream Deck + session) at
//! the default 1120x884 with: a disabled plugin, an enabled plugin with several actions (key,
//! dial and touch controls), settings, descriptions, presets with descriptions (one the + cannot
//! take), default images, requirements that are found and a long name and version, an enabled
//! plugin whose required commands are missing, and two malformed plugin folders. Every item is
//! captured collapsed and each one expanded, dark and light: the library panel (scrolled to the
//! plugin section and, for the long item, page by page), the whole window, tall renders of each
//! expanded item and of the whole plugin region, a widget tree (classes, bounds, box spacing,
//! fonts, wrapped lines) of each expanded item, and the legend popovers: each item's Details, the
//! unavailable binding's popover and the skipped folders'. No plugin runs: each executable would
//! leave a marker, checked at the end.
use super::model_session_tests::{start, Harness};
use super::preview_model_tests::{descendants_of, ExplicitLook};
use super::*;
use sdeck_plus::{
    device_model::PLUS,
    features::FeatureAction,
    plugins::{PluginBinding, PluginRegistry, Settings},
};
use std::{
    fmt::Write as _,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};

const QA_DIR: &str = "STREAMDECK_PLUGIN_SECTION_QA_DIR";

/// Enabled, with everything a plugin item can show.
const RICH: &str = "aurora-studio";
/// Installed, not enabled.
const DISABLED: &str = "beacon";
/// Enabled, with required commands that no `PATH` directory provides.
const MISSING: &str = "relay-bridge";
const IDS: [&str; 3] = [RICH, DISABLED, MISSING];

const SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="72" height="72" viewBox="0 0 72 72"><rect width="72" height="72" rx="12" fill="#6746bb"/><circle cx="36" cy="32" r="16" fill="#ffd24a"/><rect x="28" y="50" width="16" height="8" rx="2" fill="#f0f0f2"/></svg>"##;

fn plugins_root(roots: &feature_runtime::SessionRoots) -> PathBuf {
    roots.data_dir.join("plugins")
}

fn rich_manifest() -> serde_json::Value {
    serde_json::json!({
        "id": RICH,
        "version": "2.14.0-beta.12+build.20261127",
        "protocol_version": 1,
        "name": "Aurora Studio Lights, Scenes and Streaming Desk Controller",
        "executable": "run",
        "image": "images/plugin.svg",
        "requirements": [
            {"kind": "command", "name": "sh", "description": "Runs the helper scripts"},
            {"kind": "service", "name": "bluetooth", "optional": true,
             "description": "Pairs wireless lights"}
        ],
        "actions": [
            {"id": "toggle-lights", "name": "Toggle lights",
             "description": "Turns every light of the group on or off.",
             "controls": ["key", "touch"], "image": "images/bulb.svg",
             "settings": [
                {"type": "text", "id": "group", "label": "Light group", "max_length": 32,
                 "default": "all"},
                {"type": "boolean", "id": "fade", "label": "Fade", "default": true}]},
            {"id": "brightness", "name": "Brightness",
             "description": "Turn to dim or brighten; press to go back to 100 %.",
             "controls": ["dial_turn", "dial_press"],
             "settings": [
                {"type": "integer", "id": "step", "label": "Step (%)", "min": 1, "max": 25,
                 "default": 5}]},
            {"id": "scene", "name": "Switch scene", "controls": ["key", "dial_press", "touch"],
             "settings": [
                {"type": "text", "id": "scene", "label": "Scene name", "max_length": 48}]},
            {"id": "color-temperature", "name": "Colour temperature", "controls": ["dial_turn"],
             "settings": [
                {"type": "integer", "id": "kelvin", "label": "Kelvin", "min": 2700,
                 "max": 6500, "default": 4000}]},
            {"id": "snapshot", "name": "Save lighting snapshot to the current show file",
             "controls": ["key"], "settings": []}
        ],
        "presets": [
            {"id": "streaming", "name": "Streaming",
             "description": "Scene keys on the first row, brightness and colour temperature on the dials, lights on the touch strip.",
             "keys": [
                {"key": 1, "action": "scene", "settings": {"scene": "Live"}},
                {"key": 2, "action": "scene", "settings": {"scene": "Be right back"}},
                {"key": 3, "action": "toggle-lights"}],
             "dials": [
                {"dial": 1, "turn": {"action": "brightness"}, "press": {"action": "brightness"}},
                {"dial": 2, "turn": {"action": "color-temperature"}}],
             "touch": {"merge": [[1, 2]],
                       "sections": [
                          {"section": 1, "tap": {"action": "toggle-lights"}},
                          {"section": 3, "tap": {"action": "scene", "settings": {"scene": "Intro"}}}]}},
            {"id": "desk", "name": "Desk", "description": "Two light keys.",
             "keys": [
                {"key": 1, "action": "toggle-lights"},
                {"key": 2, "action": "snapshot"}]},
            {"id": "big-wall", "name": "Big wall for the Stream Deck XL",
             "description": "Uses the last key of a 32-key Stream Deck XL.",
             "keys": [{"key": 32, "action": "scene", "settings": {"scene": "Wall"}}]}
        ]
    })
}

fn disabled_manifest() -> serde_json::Value {
    serde_json::json!({
        "id": DISABLED, "version": "1.0.0", "protocol_version": 1,
        "name": "Beacon Notifications", "executable": "run",
        "actions": [
            {"id": "notify", "name": "Send notification",
             "description": "Shows a desktop notification.", "controls": ["key"],
             "settings": [{"type": "text", "id": "text", "label": "Text", "required": true}]},
            {"id": "clear", "name": "Clear notifications", "controls": ["key", "dial_press"],
             "settings": []}
        ],
        "presets": [
            {"id": "alerts", "name": "Alerts", "description": "Hidden while disabled.",
             "keys": [{"key": 1, "action": "notify", "settings": {"text": "Hello"}}]}
        ]
    })
}

fn missing_manifest() -> serde_json::Value {
    serde_json::json!({
        "id": MISSING, "version": "0.9.1", "protocol_version": 1,
        "name": "Relay Bridge", "executable": "run",
        "requirements": [
            {"kind": "command", "name": "sdeck-absent-relayd", "version": ">= 2.1",
             "description": "The relay daemon"},
            {"kind": "command", "name": "sdeck-absent-helper", "optional": true},
            {"kind": "service", "name": "pipewire"},
            {"kind": "command", "name": "sh"}
        ],
        "actions": [
            {"id": "forward", "name": "Forward event", "controls": ["key", "touch"],
             "settings": [{"type": "text", "id": "target", "label": "Target"}]}
        ]
    })
}

fn write_plugin(root: &Path, manifest: &serde_json::Value) {
    let dir = root.join(manifest["id"].as_str().unwrap());
    std::fs::create_dir_all(dir.join("images")).unwrap();
    std::fs::write(dir.join("manifest.json"), manifest.to_string()).unwrap();
    for image in ["images/plugin.svg", "images/bulb.svg"] {
        std::fs::write(dir.join(image), SVG).unwrap();
    }
    std::fs::write(dir.join("run"), "#!/bin/sh\ntouch ran.marker\n").unwrap();
    std::fs::set_permissions(dir.join("run"), std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// The three plugins, two malformed folders, Rich and Missing enabled, and key 1 bound to
/// Rich's "Toggle lights" (so the preview shows its default image).
fn prepare(roots: &feature_runtime::SessionRoots) {
    let root = plugins_root(roots);
    for manifest in [rich_manifest(), disabled_manifest(), missing_manifest()] {
        write_plugin(&root, &manifest);
    }
    std::fs::create_dir_all(root.join("broken")).unwrap();
    std::fs::write(root.join("broken/manifest.json"), "{not json").unwrap();
    std::fs::create_dir_all(root.join("legacy-tool")).unwrap();
    std::fs::write(
        root.join("legacy-tool/manifest.json"),
        r#"{"id":"legacy-tool","version":"3","protocol_version":2,"name":"Legacy","executable":"run","actions":[{"id":"a","name":"A","controls":["key"],"settings":[]}]}"#,
    )
    .unwrap();
    let mut registry = PluginRegistry::open(&root);
    assert!(
        registry.problems().len() == 2,
        "two malformed folders: {:?}",
        registry
            .problems()
            .iter()
            .map(|problem| (&problem.directory, &problem.error))
            .collect::<Vec<_>>()
    );
    assert_eq!(registry.plugins().count(), 3, "three valid plugins");
    registry.set_enabled(RICH, true).unwrap();
    registry.set_enabled(MISSING, true).unwrap();
    let mut layers = LayerStore::open_at_model(roots.root_for(&PLUS), &PLUS).unwrap();
    layers
        .bind(
            "Base",
            Trigger::KeyPress(1),
            Action::Feature(FeatureAction::Plugin(PluginBinding::new(
                RICH,
                "toggle-lights",
                Settings::new(),
            ))),
        )
        .unwrap();
    layers.persist().unwrap();
}

fn hub(harness: &Harness) -> plugin_ui::PluginHub {
    harness.session.runtime().binding_ui().plugins.clone()
}

fn ran(harness: &Harness) -> bool {
    IDS.iter().any(|id| {
        plugins_root(&harness.roots)
            .join(id)
            .join("ran.marker")
            .exists()
    })
}

/// The plugin region: the box that holds the "Plugins" heading block and the plugin items.
fn region(harness: &Harness) -> GtkBox {
    descendants_of::<GtkBox>(harness.window.upcast_ref())
        .into_iter()
        .find(|candidate| candidate.has_css_class("plugin-toolbar"))
        .and_then(|toolbar| toolbar.parent())
        .and_downcast::<GtkBox>()
        .expect("the plugin region")
}

fn library(harness: &Harness) -> gtk::Widget {
    descendants_of::<gtk::Widget>(harness.window.upcast_ref())
        .into_iter()
        .find(|widget| widget.has_css_class("action-catalog") && widget.is_drawable())
        .expect("the Action library panel")
}

/// The plugin item (`catalog-section`) whose header names plugin `id`.
fn item(harness: &Harness, id: &str) -> GtkBox {
    let (manifest, _) = hub(harness).manifest(id).expect("installed");
    descendants_of::<Button>(region(harness).upcast_ref())
        .into_iter()
        .filter(|button| button.has_css_class("catalog-category"))
        .find(|header| {
            descendants_of::<Label>(header.upcast_ref())
                .iter()
                .any(|label| {
                    label.has_css_class("catalog-category-name") && label.text() == manifest.name
                })
        })
        .and_then(|header| header.parent())
        .and_downcast::<GtkBox>()
        .unwrap_or_else(|| panic!("no plugin item {}", manifest.name))
}

/// The popover button under `within` whose tooltip starts with `title`, or whose own text
/// starts with it.
fn menu(within: &impl IsA<gtk::Widget>, title: &str) -> gtk::MenuButton {
    descendants_of::<gtk::MenuButton>(within.upcast_ref())
        .into_iter()
        .find(|menu| {
            menu.tooltip_text()
                .is_some_and(|tip| tip.lines().next() == Some(title))
                || descendants_of::<Label>(menu.upcast_ref())
                    .first()
                    .is_some_and(|label| label.text().starts_with(title))
        })
        .unwrap_or_else(|| panic!("no popover button {title}"))
}

/// Opens `menu`'s popover and waits until it is drawn.
fn open_popover(menu: &gtk::MenuButton) -> gtk::Popover {
    let popover = menu.popover().expect("a popover");
    let main_loop = glib::MainLoop::new(None, false);
    let done = main_loop.clone();
    let signal = popover.connect_map(move |_| done.quit());
    let expired = Rc::new(Cell::new(false));
    let (flag, done) = (expired.clone(), main_loop.clone());
    let guard = glib::timeout_add_local_once(Duration::from_secs(5), move || {
        flag.set(true);
        done.quit();
    });
    menu.popup();
    if !popover.is_mapped() {
        main_loop.run();
    }
    popover.disconnect(signal);
    if !expired.get() {
        guard.remove();
    }
    assert!(popover.is_mapped(), "the popover maps");
    wait_for_frame(&popover);
    popover
}

/// Opens `menu`'s popover, saves it as `<name>-<theme>.png` and closes it.
fn save_popover(menu: &gtk::MenuButton, directory: &Path, name: &str) {
    let popover = open_popover(menu);
    let path = directory.join(name);
    rendered_texture(&popover, &popover)
        .save_to_png(&path)
        .unwrap();
    eprintln!(
        "PLUGIN_SECTION_PNG: {} ({}x{})",
        path.display(),
        popover.width(),
        popover.height()
    );
    menu.popdown();
}

/// Opens or closes plugin `id`'s item through its header, as a click does.
fn set_open(harness: &Harness, id: &str, open: bool) {
    let item = item(harness, id);
    let revealer = item
        .last_child()
        .and_downcast::<gtk::Revealer>()
        .expect("the item's revealer");
    if revealer.reveals_child() != open {
        item.first_child()
            .and_downcast::<Button>()
            .expect("the item's header")
            .emit_clicked();
    }
    assert_eq!(revealer.reveals_child(), open);
}

/// The library's vertical scroller and the list it scrolls.
fn scroller(harness: &Harness) -> (gtk::ScrolledWindow, gtk::Widget) {
    let list = region(harness).parent().expect("the catalog list");
    let mut ancestor = list.parent();
    while let Some(widget) = ancestor {
        if let Ok(scroll) = widget.clone().downcast::<gtk::ScrolledWindow>() {
            return (scroll, list);
        }
        ancestor = widget.parent();
    }
    panic!("the catalog list is not in a scroller");
}

/// Scrolls the library so `widget`'s top (plus `offset`) is at the top of the scroller.
fn scroll_to(harness: &Harness, widget: &impl IsA<gtk::Widget>, offset: f64) {
    wait_for_frame(&harness.window);
    let (scroll, list) = scroller(harness);
    let top = widget
        .as_ref()
        .compute_bounds(&list)
        .expect("bounds in the list")
        .y() as f64;
    scroll.vadjustment().set_value(top + offset);
    wait_for_frame(&harness.window);
}

fn save(harness: &Harness, widget: &impl IsA<gtk::Widget>, directory: &Path, name: &str) {
    let widget = widget.as_ref();
    let path = directory.join(name);
    rendered_texture(&harness.window, widget)
        .save_to_png(&path)
        .unwrap();
    eprintln!(
        "PLUGIN_SECTION_PNG: {} ({}x{})",
        path.display(),
        widget.width(),
        widget.height()
    );
}

/// The library panel's `desk_surface` colour of the dark or light palette, as RGB.
fn surface(dark: bool) -> [u8; 3] {
    let css = if dark {
        include_str!("../ui.css")
    } else {
        include_str!("../ui-light.css")
    };
    let hex = css
        .lines()
        .find_map(|line| line.strip_prefix("@define-color desk_surface #"))
        .and_then(|rest| rest.strip_suffix(';'))
        .expect("a desk_surface colour");
    let byte = |at: usize| u8::from_str_radix(&hex[at..at + 2], 16).unwrap();
    [byte(0), byte(2), byte(4)]
}

/// [`save`] for a widget rendered alone (an item or the region, taller than the window): its
/// transparent background is filled with the panel's surface colour, as in the library.
fn save_tall(
    harness: &Harness,
    widget: &impl IsA<gtk::Widget>,
    dark: bool,
    directory: &Path,
    name: &str,
) {
    let widget = widget.as_ref();
    let texture = rendered_texture(&harness.window, widget);
    let (width, height) = (texture.width() as usize, texture.height() as usize);
    let mut pixels = vec![0u8; width * height * 4];
    // Downloaded as premultiplied B8G8R8A8 (GDK_MEMORY_DEFAULT).
    texture.download(&mut pixels, width * 4);
    let [red, green, blue] = surface(dark);
    for pixel in pixels.as_chunks_mut::<4>().0 {
        let keep = 255 - u32::from(pixel[3]);
        for (channel, under) in pixel[..3].iter_mut().zip([blue, green, red]) {
            *channel = (u32::from(*channel) + u32::from(under) * keep / 255).min(255) as u8;
        }
        pixel[3] = 255;
    }
    let opaque = gtk::gdk::MemoryTexture::new(
        width as i32,
        height as i32,
        gtk::gdk::MemoryFormat::B8g8r8a8Premultiplied,
        &glib::Bytes::from_owned(pixels),
        width * 4,
    );
    let path = directory.join(name);
    opaque.save_to_png(&path).unwrap();
    eprintln!(
        "PLUGIN_SECTION_PNG: {} ({}x{})",
        path.display(),
        widget.width(),
        widget.height()
    );
}

fn font(widget: &gtk::Widget) -> String {
    let Some(font) = widget.pango_context().font_description() else {
        return String::new();
    };
    let size = f64::from(font.size()) / f64::from(gtk::pango::SCALE);
    let unit = if font.is_size_absolute() { "px" } else { "pt" };
    format!(" font={size:.1}{unit}/{:?}", font.weight())
}

/// One line per visible widget under `root`: type, classes, bounds in `root`, box spacing,
/// font, wrapped line count and text.
fn tree(root: &gtk::Widget) -> String {
    fn walk(widget: &gtk::Widget, root: &gtk::Widget, depth: usize, out: &mut String) {
        if !widget.is_visible() || !widget.is_child_visible() {
            return;
        }
        let bounds = widget.compute_bounds(root);
        let place = bounds.map_or_else(
            || "[unplaced]".to_owned(),
            |b| {
                format!(
                    "[x{:.0} y{:.0} {:.0}x{:.0}]",
                    b.x(),
                    b.y(),
                    b.width(),
                    b.height()
                )
            },
        );
        let classes: String = widget
            .css_classes()
            .iter()
            .map(|class| format!(".{class}"))
            .collect();
        let mut line = format!(
            "{}{}{} {place}",
            "  ".repeat(depth),
            widget.type_().name(),
            classes
        );
        if let Some(container) = widget.downcast_ref::<GtkBox>() {
            let _ = write!(line, " spacing={}", container.spacing());
        }
        let margins = (
            widget.margin_top(),
            widget.margin_end(),
            widget.margin_bottom(),
            widget.margin_start(),
        );
        if margins != (0, 0, 0, 0) {
            let _ = write!(line, " margin={margins:?}");
        }
        if let Some(label) = widget.downcast_ref::<Label>() {
            let _ = write!(
                line,
                "{} lines={} wrap={} max_chars={} \"{}\"",
                font(widget),
                label.layout().line_count(),
                label.wraps(),
                label.max_width_chars(),
                label.text()
            );
        }
        if let Some(tip) = widget.tooltip_text() {
            let _ = write!(line, " tooltip=\"{tip}\"");
        }
        if !widget.is_sensitive() {
            line.push_str(" insensitive");
        }
        out.push_str(&line);
        out.push('\n');
        let mut child = widget.first_child();
        while let Some(next) = child {
            walk(&next, root, depth + 1, out);
            child = next.next_sibling();
        }
    }
    let mut out = String::new();
    walk(root, root, 0, &mut out);
    out
}

fn capture(directory: &Path) {
    std::fs::create_dir_all(directory).unwrap();
    let harness = start("plugin-section-capture", prepare)
        .unwrap_or_else(|| panic!("{QA_DIR} needs a display (run it under xvfb-run)"));
    let _ = app_icon::register();
    hub(&harness).load(plugins_root(&harness.roots));
    wait_for_frame(&harness.window);
    eprintln!(
        "PLUGIN_SECTION_WINDOW: {}x{} (model {})",
        harness.window.width(),
        harness.window.height(),
        harness.model().name
    );
    assert_eq!(
        (harness.window.width(), harness.window.height()),
        (DEFAULT_WIDTH, DEFAULT_HEIGHT),
        "the default window size"
    );
    for dark in [true, false] {
        let _look = ExplicitLook::apply_with(dark);
        let theme = if dark { "dark" } else { "light" };
        wait_for_frame(&harness.window);
        let library = library(&harness);

        // Every item collapsed: the top of the library, then the plugin section.
        for id in IDS {
            set_open(&harness, id, false);
        }
        let (scroll, _) = scroller(&harness);
        scroll.vadjustment().set_value(0.0);
        wait_for_frame(&harness.window);
        save(
            &harness,
            &library,
            directory,
            &format!("library-top-{theme}.png"),
        );
        scroll_to(&harness, &region(&harness), 0.0);
        save(
            &harness,
            &library,
            directory,
            &format!("library-collapsed-{theme}.png"),
        );
        save(
            &harness,
            &harness.window,
            directory,
            &format!("window-collapsed-{theme}.png"),
        );
        save_tall(
            &harness,
            &region(&harness),
            dark,
            directory,
            &format!("region-collapsed-{theme}.png"),
        );

        // Each item expanded alone: the library scrolled to its header (page by page for a
        // long one), and the whole item.
        for id in IDS {
            for other in IDS {
                set_open(&harness, other, other == id);
            }
            wait_for_frame(&harness.window);
            let item = item(&harness, id);
            let (scroll, _) = scroller(&harness);
            let page = scroll.vadjustment().page_size();
            let height = f64::from(item.height());
            let mut offset = 0.0;
            let mut index = 1;
            while offset < height && index <= 6 {
                scroll_to(&harness, &item, offset);
                save(
                    &harness,
                    &library,
                    directory,
                    &format!("library-expanded-{id}-p{index}-{theme}.png"),
                );
                offset += page;
                index += 1;
            }
            if id == RICH {
                scroll_to(&harness, &item, 0.0);
                save(
                    &harness,
                    &harness.window,
                    directory,
                    &format!("window-expanded-{id}-{theme}.png"),
                );
                save_popover(
                    &menu(&item, "Big wall"),
                    directory,
                    &format!("popover-binding-{id}-{theme}.png"),
                );
            }
            // Every item's Details: safety, version, ID, folder and requirements.
            save_popover(
                &menu(&item, "Details"),
                directory,
                &format!("popover-details-{id}-{theme}.png"),
            );
            save_tall(
                &harness,
                &item,
                dark,
                directory,
                &format!("item-{id}-expanded-{theme}.png"),
            );
            if dark {
                let path = directory.join(format!("tree-{id}-expanded.txt"));
                std::fs::write(&path, tree(item.upcast_ref())).unwrap();
                eprintln!("PLUGIN_SECTION_TREE: {}", path.display());
            }
        }

        // The skipped plugin folders, then every item expanded: the whole region in one picture.
        save_popover(
            &menu(&region(&harness), "2 plugin folders skipped"),
            directory,
            &format!("popover-skipped-{theme}.png"),
        );
        for id in IDS {
            set_open(&harness, id, true);
        }
        wait_for_frame(&harness.window);
        save_tall(
            &harness,
            &region(&harness),
            dark,
            directory,
            &format!("region-all-expanded-{theme}.png"),
        );
        if dark {
            let path = directory.join("tree-plugins-heading.txt");
            let heading = descendants_of::<GtkBox>(region(&harness).upcast_ref())
                .into_iter()
                .find(|candidate| candidate.has_css_class("plugin-toolbar"))
                .unwrap();
            std::fs::write(&path, tree(heading.upcast_ref())).unwrap();
            eprintln!("PLUGIN_SECTION_TREE: {}", path.display());
        }
        for id in IDS {
            set_open(&harness, id, false);
        }
    }
    assert!(!ran(&harness), "browsing never runs a plugin");
}

#[test]
fn plugin_section_capture_when_explicitly_requested() {
    let Some(directory) = std::env::var_os(QA_DIR) else {
        return;
    };
    let directory = PathBuf::from(directory);
    gtk::test_synced(move || capture(&directory));
}
