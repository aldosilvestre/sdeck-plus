//! Opt-in captures of the Action library's plugin section for visual review:
//! `STREAMDECK_PLUGIN_SECTION_QA_DIR` names the folder; unset = nothing runs or is written.
//!
//! The real window over scratch roots (`model_session_tests::start`, a Stream Deck + session) at
//! the default 1150x884 with: a disabled plugin, an enabled plugin with several actions (key,
//! dial and touch controls), settings, descriptions, presets with descriptions (one the + cannot
//! take), default images, requirements that are found and a long name and version, an enabled
//! plugin whose required commands are missing, and two malformed plugin folders. The list keeps
//! its order (the built-in categories, then the "Plugins" heading and the plugin items), and the
//! "Action library" title row holds the Add plugin… and Update plugins icon buttons.
//! Every item is captured collapsed and each one expanded (the library scrolls itself to the item
//! that was just opened, so each capture waits for that), dark and light: the library panel
//! (scrolled to the plugin section and, for the long item, page by page), the whole window, tall
//! renders of each expanded item and of the whole plugin region, a widget tree (classes, bounds,
//! box spacing, fonts, wrapped lines) of each expanded item, and the legend popovers: each item's
//! Details, the unavailable binding's popover and the skipped folders'. No plugin runs: each
//! executable would leave a marker, checked at the end.
//!
//! A second opt-in mode, for diagnosing what a person's own plugins look like:
//! `STREAMDECK_PLUGIN_SECTION_REAL_ROOT` names a plugins folder (the caller makes it a scratch
//! copy). The session's plugin root is then a copy of that folder, inside the scratch data dir,
//! with every plugin's executable replaced by a stub that only leaves a marker, and the fixtures
//! are not written. The copy is on disk before the session starts and the window reads it as it
//! is built; nothing loads or rescans it afterwards (the order of a real start, which the earlier
//! captures hid by loading the plugins after the window was up), and `real-info.txt` records that
//! every plugin's item has its trash beside Details at that moment and that its header row holds
//! no button besides the header. Nothing is bound, so nothing is queried or invoked. Captured into the same
//! folder as `real-*`: the window as it opens (library not scrolled) and the library scrolled to
//! the Plugins heading (dark and light), then, dark, every plugin's item expanded (the library
//! scrolled to its header, the window, a tall render), each plugin's widget tree with sizes and
//! visibility, the Details and a binding popover of each plugin, one plugin's Remove
//! confirmation (opened from the trash button beside Details), cancelled, and a disabled plugin with presets enabled in the scratch copy (a
//! disabled plugin shows its Bindings group dimmed, Apply off). `real-info.txt` records where the
//! heading, the title row's buttons and every item sit before any scrolling and where each
//! control of an expanded item lands against the library's viewport. Its dark pass also records the
//! library's and the Inspector's scrollbars against every control, in every tab, scrolled and not
//! (`library_gutter_tests::report`: where each scrollbar lies at rest and at its widest, which
//! controls it covers and by how many px, which clicks it takes), and saves the library with its
//! scrollbars at their widest (`real-library-scrollbar-widest-0-dark.png` unscrolled, `-100-` at the
//! bottom).
//!
//! A third switch, `STREAMDECK_PLUGIN_SECTION_SYSTEM_LOOK=1` (only with the real-root mode), renders
//! with the look of a person's desktop instead of the forced test look (Adwaita, Sans 10, 96 dpi):
//! the dark Adwaita theme and the font "Adwaita Sans 11". Xvfb has no desktop settings, so the
//! font is set explicitly when it is not already that one; `real-info.txt` says what GTK reported
//! and what was applied. Only the dark pass runs, as on that desktop.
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
const REAL_ROOT: &str = "STREAMDECK_PLUGIN_SECTION_REAL_ROOT";
const SYSTEM_LOOK: &str = "STREAMDECK_PLUGIN_SECTION_SYSTEM_LOOK";

/// The desktop's UI font, which the system look sets when GTK does not report it (Xvfb has no
/// desktop settings).
const SYSTEM_FONT: &str = "Adwaita Sans 11";

/// The first tooltip line of a plugin item's Remove button.
const REMOVE: &str = "Remove plugin\u{2026}";

/// Replaces every executable of a copied real plugin: harmless, and a run leaves a marker.
const STUB: &str = "#!/bin/sh\ntouch \"$(dirname \"$0\")/ran.marker\"\nexit 1\n";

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

/// The three plugins, two malformed folders, and Rich and Missing enabled, written under the
/// plugins folder `root`.
pub(super) fn write_fixtures(root: &Path) {
    for manifest in [rich_manifest(), disabled_manifest(), missing_manifest()] {
        write_plugin(root, &manifest);
    }
    std::fs::create_dir_all(root.join("broken")).unwrap();
    std::fs::write(root.join("broken/manifest.json"), "{not json").unwrap();
    std::fs::create_dir_all(root.join("legacy-tool")).unwrap();
    std::fs::write(
        root.join("legacy-tool/manifest.json"),
        r#"{"id":"legacy-tool","version":"3","protocol_version":2,"name":"Legacy","executable":"run","actions":[{"id":"a","name":"A","controls":["key"],"settings":[]}]}"#,
    )
    .unwrap();
    let mut registry = PluginRegistry::open(root);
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
}

/// [`write_fixtures`], and key 1 bound to Rich's "Toggle lights" (so the preview shows its
/// default image).
fn prepare(roots: &feature_runtime::SessionRoots) {
    write_fixtures(&plugins_root(roots));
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
    try_item(harness, id).unwrap_or_else(|| panic!("no plugin item {id}"))
}

/// [`item`], or `None` when the library shows no item for an installed plugin `id`.
fn try_item(harness: &Harness, id: &str) -> Option<GtkBox> {
    let (manifest, _) = hub(harness).manifest(id)?;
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
        .and_then(|header| section_of(&header))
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
fn header_of(item: &GtkBox) -> Button {
    descendants_of::<Button>(item.upcast_ref())
        .into_iter()
        .find(|button| button.has_css_class("catalog-category"))
        .expect("the item's header")
}

/// The popover button under `within` whose tooltip starts with `title`, or whose own text
/// starts with it.
fn menu(within: &impl IsA<gtk::Widget>, title: &str) -> gtk::MenuButton {
    try_menu(within, title).unwrap_or_else(|| panic!("no popover button {title}"))
}

/// [`menu`], or `None` when there is no such button.
fn try_menu(within: &impl IsA<gtk::Widget>, title: &str) -> Option<gtk::MenuButton> {
    descendants_of::<gtk::MenuButton>(within.upcast_ref())
        .into_iter()
        .find(|menu| {
            menu.tooltip_text()
                .is_some_and(|tip| tip.lines().next() == Some(title))
                || descendants_of::<Label>(menu.upcast_ref())
                    .first()
                    .is_some_and(|label| label.text().starts_with(title))
        })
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

/// Waits until the library has stopped scrolling by itself: opening an item scrolls it into view
/// once it is laid out, a few frames later, and a capture must not be moved by that afterwards.
fn settle(harness: &Harness) {
    let adjustment = scroller(harness).0.vadjustment();
    let (mut steady, mut last) = (0, adjustment.value());
    for _ in 0..40 {
        wait_for_frame(&harness.window);
        let now = adjustment.value();
        steady = if (now - last).abs() < 0.01 {
            steady + 1
        } else {
            0
        };
        last = now;
        if steady >= 4 {
            break;
        }
    }
}

/// Opens or closes plugin `id`'s item through its header, as a click does; after opening it the
/// library has scrolled the item into view ([`settle`]).
fn set_open(harness: &Harness, id: &str, open: bool) {
    let item = item(harness, id);
    let revealer = item
        .last_child()
        .and_downcast::<gtk::Revealer>()
        .expect("the item's revealer");
    if revealer.reveals_child() != open {
        header_of(&item).emit_clicked();
        if open {
            settle(harness);
        }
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
    // The fixtures were on disk before the window was built, and it read them then: nothing
    // loads or rescans them afterwards, as when a person starts the app.
    assert_eq!(hub(&harness).plugins().len(), IDS.len(), "read at startup");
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

/// Copies the folder `from` into `to`: files (with their modes) and folders; a link is refused,
/// so nothing outside `from` is ever followed.
fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let (source, target) = (entry.path(), to.join(entry.file_name()));
        let kind = entry.file_type().unwrap();
        if kind.is_dir() {
            copy_tree(&source, &target);
        } else if kind.is_file() {
            std::fs::copy(&source, &target).unwrap();
        } else {
            panic!("{} is neither a file nor a folder", source.display());
        }
    }
}

/// Replaces the executable each manifest under `root` names with [`STUB`], keeping its mode, so
/// no copied plugin code can run. Returns how many were replaced.
fn stub_executables(root: &Path) -> usize {
    let mut stubbed = 0;
    for entry in std::fs::read_dir(root).unwrap().flatten() {
        let folder = entry.path();
        let Ok(text) = std::fs::read_to_string(folder.join("manifest.json")) else {
            continue;
        };
        let Ok(manifest) = serde_json::from_str::<serde_json::Value>(&text) else {
            continue;
        };
        let Some(executable) = manifest["executable"].as_str() else {
            continue;
        };
        let relative = Path::new(executable);
        if relative
            .components()
            .any(|part| !matches!(part, std::path::Component::Normal(_)))
        {
            continue;
        }
        let target = folder.join(relative);
        let Ok(meta) = std::fs::symlink_metadata(&target) else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let mode = meta.permissions().mode() & 0o7777;
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(mode | 0o200)).unwrap();
        std::fs::write(&target, STUB).unwrap();
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(mode)).unwrap();
        stubbed += 1;
    }
    stubbed
}

/// Whether any stub under `root` ran (each leaves a `ran.marker` beside itself).
fn any_marker(root: &Path) -> bool {
    std::fs::read_dir(root).unwrap().flatten().any(|entry| {
        let path = entry.path();
        if path.is_dir() {
            any_marker(&path)
        } else {
            path.file_name().is_some_and(|name| name == "ran.marker")
        }
    })
}

/// The lines of `real-info.txt`, echoed on stderr as they are added.
#[derive(Default)]
struct Notes(String);

impl Notes {
    fn add(&mut self, line: impl AsRef<str>) {
        eprintln!("PLUGIN_SECTION_REAL: {}", line.as_ref());
        self.0.push_str(line.as_ref());
        self.0.push('\n');
    }

    fn save(&self, directory: &Path) {
        std::fs::write(directory.join("real-info.txt"), &self.0).unwrap();
    }
}

fn rect_text(rect: Option<&gtk::graphene::Rect>) -> String {
    rect.map_or_else(
        || "[unplaced]".to_owned(),
        |r| {
            format!(
                "[x{:.0} y{:.0} {:.0}x{:.0}]",
                r.x(),
                r.y(),
                r.width(),
                r.height()
            )
        },
    )
}

/// Where `bounds` lie against `area`: inside, partly inside, outside, zero-sized or unplaced.
fn placement(
    bounds: Option<&gtk::graphene::Rect>,
    area: Option<&gtk::graphene::Rect>,
) -> &'static str {
    let (Some(bounds), Some(area)) = (bounds, area) else {
        return "unplaced";
    };
    if bounds.width() < 1.0 || bounds.height() < 1.0 {
        return "zero-sized";
    }
    match bounds.intersection(area) {
        None => "outside",
        Some(overlap) => {
            if (overlap.width() - bounds.width()).abs() < 1.5
                && (overlap.height() - bounds.height()).abs() < 1.5
            {
                "inside"
            } else {
                "partly inside"
            }
        }
    }
}

/// [`tree`] for diagnosing: every widget, hidden or not, with its type, classes, bounds in
/// `root`, allocation, visible / child-visible / mapped / sensitive flags, accessible role,
/// tooltip, icon name (and whether the icon theme has it), picture size and label text. A
/// popover is listed without its content. The accessible name itself is not readable through
/// the GTK 4.8 bindings the crate builds against.
fn tree_full(root: &gtk::Widget) -> String {
    fn walk(widget: &gtk::Widget, root: &gtk::Widget, depth: usize, out: &mut String) {
        let classes: String = widget
            .css_classes()
            .iter()
            .map(|class| format!(".{class}"))
            .collect();
        let mut line = format!(
            "{}{}{} {} alloc={}x{} visible={} child_visible={} mapped={} sensitive={} role={:?}",
            "  ".repeat(depth),
            widget.type_().name(),
            classes,
            rect_text(widget.compute_bounds(root).as_ref()),
            widget.width(),
            widget.height(),
            widget.is_visible(),
            widget.is_child_visible(),
            widget.is_mapped(),
            widget.is_sensitive(),
            widget.accessible_role()
        );
        if widget.opacity() < 1.0 {
            let _ = write!(line, " opacity={:.2}", widget.opacity());
        }
        if let Some(tip) = widget.tooltip_text() {
            let _ = write!(line, " tooltip={:?}", tip.as_str());
        }
        let icon = widget
            .downcast_ref::<Button>()
            .and_then(|button| button.icon_name())
            .or_else(|| {
                widget
                    .downcast_ref::<gtk::MenuButton>()
                    .and_then(|button| button.icon_name())
            })
            .or_else(|| {
                widget
                    .downcast_ref::<gtk::Image>()
                    .and_then(|image| image.icon_name())
            });
        if let Some(icon) = icon {
            let known = gtk::IconTheme::for_display(&widget.display()).has_icon(&icon);
            let _ = write!(line, " icon={icon} in_icon_theme={known}");
        }
        if let Some(image) = widget.downcast_ref::<gtk::Image>() {
            let _ = write!(
                line,
                " pixel_size={} storage={:?}",
                image.pixel_size(),
                image.storage_type()
            );
            if let Some(paintable) = image.paintable() {
                let _ = write!(
                    line,
                    " paintable={}x{}",
                    paintable.intrinsic_width(),
                    paintable.intrinsic_height()
                );
            }
        }
        if let Some(picture) = widget.downcast_ref::<gtk::Picture>() {
            match picture.paintable() {
                Some(paintable) => {
                    let _ = write!(
                        line,
                        " paintable={}x{}",
                        paintable.intrinsic_width(),
                        paintable.intrinsic_height()
                    );
                }
                None => line.push_str(" paintable=none"),
            }
        }
        if let Some(label) = widget.downcast_ref::<Label>() {
            let _ = write!(
                line,
                " lines={} text={:?}",
                label.layout().line_count(),
                label.text().as_str()
            );
        }
        out.push_str(&line);
        out.push('\n');
        if widget.is::<gtk::Popover>() {
            return;
        }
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

/// The plugin item's trash button: its tooltip starts with the line "Remove plugin…".
fn remove_button(within: &impl IsA<gtk::Widget>) -> Option<Button> {
    descendants_of::<Button>(within.upcast_ref())
        .into_iter()
        .find(|button| {
            button
                .tooltip_text()
                .is_some_and(|tip| tip.lines().next() == Some(REMOVE))
        })
}

/// What `widget` draws on its own: its size, and the most opaque pixel's colour (a flat
/// button's background is transparent, so this is its icon's colour) and how many pixels are
/// at least half opaque.
fn ink(harness: &Harness, widget: &impl IsA<gtk::Widget>) -> String {
    let texture = rendered_texture(&harness.window, widget);
    let (width, height) = (texture.width() as usize, texture.height() as usize);
    let mut pixels = vec![0u8; width * height * 4];
    // Downloaded as premultiplied B8G8R8A8 (GDK_MEMORY_DEFAULT).
    texture.download(&mut pixels, width * 4);
    let mut strongest = [0u8; 4];
    let mut solid = 0;
    for pixel in pixels.as_chunks::<4>().0 {
        if pixel[3] > strongest[3] {
            strongest = [pixel[0], pixel[1], pixel[2], pixel[3]];
        }
        if pixel[3] >= 128 {
            solid += 1;
        }
    }
    let alpha = u32::from(strongest[3]).max(1);
    let straight = |channel: u8| (u32::from(channel) * 255 / alpha).min(255);
    format!(
        "{width}x{height}px, most opaque pixel rgb({}, {}, {}) alpha {}, {solid} pixels at least half opaque",
        straight(strongest[2]),
        straight(strongest[1]),
        straight(strongest[0]),
        strongest[3]
    )
}

/// Where the Plugins heading and every item header sit now, in window coordinates and against
/// the library's viewport and the whole window, and how far the library must scroll to bring
/// each to its top.
fn report_position(harness: &Harness, ids: &[String], notes: &mut Notes) {
    let window: &gtk::Widget = harness.window.upcast_ref();
    let area = gtk::graphene::Rect::new(0.0, 0.0, window.width() as f32, window.height() as f32);
    let (scroll, list) = scroller(harness);
    let adjustment = scroll.vadjustment();
    let viewport = scroll.compute_bounds(window);
    notes.add(format!(
        "scroller: value {:.0}, upper {:.0}, page {:.0} (at most {:.0}px of scrolling); viewport in window {}; list {}x{}; window {}x{}",
        adjustment.value(),
        adjustment.upper(),
        adjustment.page_size(),
        (adjustment.upper() - adjustment.page_size()).max(0.0),
        rect_text(viewport.as_ref()),
        list.width(),
        list.height(),
        window.width(),
        window.height()
    ));
    let max_scroll = (adjustment.upper() - adjustment.page_size()).max(0.0);
    let line = |what: &str, widget: &gtk::Widget| {
        let in_window = widget.compute_bounds(window);
        let in_list = widget.compute_bounds(&list);
        let down = in_list.as_ref().map_or(f32::NAN, |r| r.y());
        format!(
            "{what}: window {} = {} the {}x{} window, {} the library viewport; {down:.0}px down the list, so a scroll of {down:.0}px puts it at the top of the library ({} reachable, at most {max_scroll:.0}px)",
            rect_text(in_window.as_ref()),
            placement(in_window.as_ref(), Some(&area)),
            window.width(),
            window.height(),
            placement(in_window.as_ref(), viewport.as_ref()),
            if f64::from(down) <= max_scroll { "is" } else { "NOT" },
        )
    };
    match descendants_of::<Label>(region(harness).upcast_ref())
        .into_iter()
        .find(|label| label.has_css_class("plugin-heading"))
    {
        Some(heading) => notes.add(line("the Plugins heading", heading.upcast_ref())),
        None => notes.add("no Plugins heading label"),
    }
    for id in ids {
        if let Some(header) =
            try_item(harness, id).map(|item| header_of(&item).upcast::<gtk::Widget>())
        {
            notes.add(line(&format!("item header {id}"), &header));
        }
    }
}

/// Where each control of the expanded `item` of plugin `id` lands against the library's
/// viewport and the item's own body: the header, the switch, its On/Off label, Details, the
/// Remove trash button (right after Details, in the control row) and the two group labels; what
/// the Remove and Details buttons draw; whether the trash is Details' next sibling and whether the
/// header row holds a button besides the header.
fn report_controls(harness: &Harness, id: &str, item: &GtkBox, notes: &mut Notes) {
    let window: &gtk::Widget = harness.window.upcast_ref();
    let (scroll, _) = scroller(harness);
    let viewport = scroll.compute_bounds(window);
    let body = item
        .last_child()
        .and_then(|body| body.compute_bounds(window));
    let header = Some(header_of(item).upcast::<gtk::Widget>());
    let header_bounds = header
        .as_ref()
        .and_then(|header| header.compute_bounds(window));
    let label_with = |class: &str, text: Option<&str>| {
        descendants_of::<Label>(item.upcast_ref())
            .into_iter()
            .find(|label| {
                label.has_css_class(class) && text.is_none_or(|text| label.text() == text)
            })
            .map(|label| label.upcast::<gtk::Widget>())
    };
    let controls: Vec<(&str, Option<gtk::Widget>)> = vec![
        ("header", header),
        (
            "switch",
            descendants_of::<gtk::Switch>(item.upcast_ref())
                .into_iter()
                .next()
                .map(|switch| switch.upcast()),
        ),
        ("On/Off label", label_with("plugin-state", None)),
        (
            "Details",
            try_menu(item, "Details").map(|button| button.upcast()),
        ),
        ("Remove", remove_button(item).map(|button| button.upcast())),
        ("Actions label", label_with("plugin-group", Some("Actions"))),
        (
            "Bindings label",
            label_with("plugin-group", Some("Bindings")),
        ),
    ];
    for (name, widget) in controls {
        let Some(widget) = widget else {
            notes.add(format!("{id}: {name}: NOT IN THE ITEM"));
            continue;
        };
        let bounds = widget.compute_bounds(window);
        let below_header = match (&bounds, &header_bounds) {
            (Some(bounds), Some(header)) => bounds.y() - (header.y() + header.height()),
            _ => f32::NAN,
        };
        notes.add(format!(
            "{id}: {name}: {} alloc {}x{} window {}, {:.0}px below the header, {} the library viewport, {} the item body; visible={} child_visible={} mapped={} sensitive={} tooltip={:?}",
            widget.type_().name(),
            widget.width(),
            widget.height(),
            rect_text(bounds.as_ref()),
            below_header,
            placement(bounds.as_ref(), viewport.as_ref()),
            placement(bounds.as_ref(), body.as_ref()),
            widget.is_visible(),
            widget.is_child_visible(),
            widget.is_mapped(),
            widget.is_sensitive(),
            widget.tooltip_text().map(|tip| tip.to_string()).unwrap_or_default(),
        ));
    }
    if let Some(remove) = remove_button(item) {
        notes.add(format!(
            "{id}: Remove classes {:?}; icon {:?}; text label {:?}; draws {}",
            remove.css_classes(),
            remove.icon_name().map(|name| name.to_string()),
            remove.label().map(|label| label.to_string()),
            ink(harness, &remove)
        ));
    }
    if let Some(details) = try_menu(item, "Details") {
        notes.add(format!(
            "{id}: Details classes {:?}; draws {}",
            details.css_classes(),
            ink(harness, &details)
        ));
        let beside = remove_button(item).is_some_and(|remove| {
            details.next_sibling().as_ref() == Some(remove.upcast_ref::<gtk::Widget>())
        });
        notes.add(format!(
            "{id}: the trash is Details' next sibling in the control row: {beside}"
        ));
        assert!(beside, "{id}: the trash is right after Details");
    }
    notes.add(format!(
        "{id}: buttons on the header row besides the header: {}",
        header_row_extras(item)
    ));
}

/// How many buttons the item holds outside its body besides its header toggle (none: the header
/// row is a plain category row).
fn header_row_extras(item: &GtkBox) -> usize {
    let body = item.last_child();
    descendants_of::<Button>(item.upcast_ref())
        .into_iter()
        .filter(|button| !body.as_ref().is_some_and(|body| button.is_ancestor(body)))
        .filter(|button| !button.has_css_class("catalog-category"))
        .count()
}

/// Waits until `widget` is mapped, for at most five seconds.
fn wait_mapped(widget: &impl IsA<gtk::Widget>) {
    let widget = widget.as_ref();
    if widget.is_mapped() {
        return;
    }
    let main_loop = glib::MainLoop::new(None, false);
    let done = main_loop.clone();
    let signal = widget.connect_map(move |_| done.quit());
    let expired = Rc::new(Cell::new(false));
    let (flag, done) = (expired.clone(), main_loop.clone());
    let guard = glib::timeout_add_local_once(Duration::from_secs(5), move || {
        flag.set(true);
        done.quit();
    });
    main_loop.run();
    widget.disconnect(signal);
    if !expired.get() {
        guard.remove();
    }
    assert!(widget.is_mapped(), "the widget maps");
}

/// The confirmations open over the window.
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

/// Whether plugin `id`'s item is open, or `None` when the library shows none.
fn is_open(harness: &Harness, id: &str) -> Option<bool> {
    try_item(harness, id)?
        .last_child()
        .and_downcast::<gtk::Revealer>()
        .map(|revealer| revealer.reveals_child())
}

/// The look of a person's desktop (see the module docs): the dark Adwaita theme and
/// [`SYSTEM_FONT`], the rest as GTK has it. Restores what it replaced when dropped.
struct SystemLook {
    settings: gtk::Settings,
    saved: Vec<(&'static str, glib::Value)>,
}

impl SystemLook {
    fn apply(dark: bool, notes: &mut Notes) -> Self {
        let settings = gtk::Settings::default().unwrap();
        let reported = settings.gtk_font_name().map(|name| name.to_string());
        let mut wanted: Vec<(&'static str, glib::Value)> = vec![
            ("gtk-enable-animations", false.to_value()),
            ("gtk-application-prefer-dark-theme", dark.to_value()),
        ];
        if dark {
            wanted.push(("gtk-theme-name", "Adwaita-dark".to_value()));
        }
        if reported.as_deref() != Some(SYSTEM_FONT) {
            wanted.push(("gtk-font-name", SYSTEM_FONT.to_value()));
        }
        let mut saved = Vec::new();
        for (name, value) in wanted {
            saved.push((name, settings.property_value(name)));
            settings.set_property_from_value(name, &value);
        }
        notes.add(format!(
            "system look (dark {dark}): theme {:?}, prefer-dark {}, font {:?} (GTK reported {reported:?}; set explicitly: {}), xft-dpi {}",
            settings.gtk_theme_name().map(|name| name.to_string()),
            settings.is_gtk_application_prefer_dark_theme(),
            settings.gtk_font_name().map(|name| name.to_string()),
            reported.as_deref() != Some(SYSTEM_FONT),
            settings.gtk_xft_dpi(),
        ));
        Self { settings, saved }
    }
}

impl Drop for SystemLook {
    fn drop(&mut self) {
        for (name, value) in &self.saved {
            self.settings.set_property_from_value(name, value);
        }
    }
}

/// The font `widget` draws with, as the loaded font describes itself (its family shows whether
/// the wanted one was found), and the family and size its context asks for.
fn loaded_font(widget: &gtk::Widget) -> String {
    let context = widget.pango_context();
    let asked = context.font_description();
    let loaded = asked
        .as_ref()
        .and_then(|description| context.load_font(description))
        .map(|font| font.describe().to_string());
    format!(
        "asked {:?}, loaded {loaded:?}",
        asked.map(|description| description.to_string())
    )
}

/// The second mode (see the module docs): a person's own plugins, copied.
fn capture_real(directory: &Path, source: &Path) {
    std::fs::create_dir_all(directory).unwrap();
    let mut notes = Notes::default();
    let mut stubbed = 0;
    let harness = start("plugin-section-real", |roots| {
        let root = plugins_root(roots);
        copy_tree(source, &root);
        stubbed = stub_executables(&root);
    })
    .unwrap_or_else(|| panic!("{QA_DIR} needs a display (run it under xvfb-run)"));
    let _ = app_icon::register();
    // The startup order of a real run: the copy was on disk before the window was built, which
    // read it as it was built; nothing loads or rescans it afterwards (no Update plugins), so
    // what is captured is what a person sees as the app opens.
    wait_for_frame(&harness.window);
    assert_eq!(
        (harness.window.width(), harness.window.height()),
        (DEFAULT_WIDTH, DEFAULT_HEIGHT),
        "the default window size"
    );
    let plugins = hub(&harness).plugins();
    notes.add(format!(
        "window {}x{}, model {}; {} plugins ({} enabled), {} skipped folders, {} problems, {stubbed} executables replaced by a stub",
        harness.window.width(),
        harness.window.height(),
        harness.model().name,
        plugins.len(),
        plugins.iter().filter(|(_, enabled)| *enabled).count(),
        hub(&harness).skipped().len(),
        hub(&harness).problems().len(),
    ));
    for (manifest, enabled) in &plugins {
        notes.add(format!(
            "plugin {}: name {:?} ({} characters), version {:?}, enabled {enabled}, {} actions, {} presets, {} requirements, {} values, default image {}",
            manifest.id,
            manifest.name,
            manifest.name.chars().count(),
            manifest.version,
            manifest.actions.len(),
            manifest.presets().len(),
            manifest.requirements.len(),
            manifest.values.len(),
            manifest.image.is_some(),
        ));
    }
    // The plugins that have an item in the library, and how each item is when the window opens.
    let mut ids = Vec::new();
    let mut initially = Vec::new();
    for (manifest, _) in &plugins {
        match is_open(&harness, &manifest.id) {
            Some(open) => {
                ids.push(manifest.id.clone());
                initially.push((manifest.id.clone(), open));
            }
            None => notes.add(format!("plugin {}: NO ITEM IN THE LIBRARY", manifest.id)),
        }
    }
    notes.add(format!("items open as the window opens: {initially:?}"));
    // Startup order: every plugin's item has the red trash beside Details with nothing loaded or
    // rescanned after the window was built, its header row has no button besides the header, and
    // each item was built once.
    notes.add(format!(
        "-- startup order: plugins read as the window was built, no load or rescan since; {} item builds for {} plugins --",
        hub(&harness).item_builds(),
        plugins.len()
    ));
    for id in &ids {
        let plugin_item = item(&harness, id);
        let trash = remove_button(&plugin_item);
        notes.add(format!(
            "plugin {id}: trash beside Details at startup: {}; header-row buttons besides the header: {}",
            trash.as_ref().map_or_else(
                || "NONE".to_owned(),
                |button| format!(
                    "built, mapped={} (the item is {}) {}x{}",
                    button.is_mapped(),
                    if is_open(&harness, id) == Some(true) {
                        "open"
                    } else {
                        "closed"
                    },
                    button.width(),
                    button.height()
                )
            ),
            header_row_extras(&plugin_item)
        ));
        assert!(
            trash.is_some(),
            "plugin {id}: no trash beside Details as the window opens"
        );
        assert_eq!(
            header_row_extras(&plugin_item),
            0,
            "plugin {id}: its header row holds a button besides the header"
        );
    }
    assert_eq!(
        hub(&harness).item_builds(),
        plugins.len(),
        "each plugin's item was built once"
    );
    // The plugin the single-plugin captures use: the first enabled one, else the first.
    let focus = plugins
        .iter()
        .find(|(manifest, enabled)| *enabled && ids.contains(&manifest.id))
        .or_else(|| {
            plugins
                .iter()
                .find(|(manifest, _)| ids.contains(&manifest.id))
        })
        .map(|(manifest, enabled)| (manifest.id.clone(), *enabled));
    notes.add(format!("single-plugin captures use {focus:?}"));
    notes.save(directory);

    let system = std::env::var_os(SYSTEM_LOOK).is_some_and(|on| on == "1");
    for dark in [true, false] {
        if system && !dark {
            break;
        }
        let _look: Box<dyn std::any::Any> = if system {
            Box::new(SystemLook::apply(dark, &mut notes))
        } else {
            Box::new(ExplicitLook::apply_with(dark))
        };
        let theme = if dark { "dark" } else { "light" };
        wait_for_frame(&harness.window);
        if let Some(name) = descendants_of::<Label>(harness.window.upcast_ref())
            .into_iter()
            .find(|label| label.has_css_class("catalog-category-name"))
        {
            notes.add(format!(
                "{theme}: font of a category name: {}",
                loaded_font(name.upcast_ref())
            ));
        }
        let library = library(&harness);
        for (id, open) in &initially {
            set_open(&harness, id, *open);
        }
        let (scroll, list) = scroller(&harness);
        scroll.vadjustment().set_value(0.0);
        wait_for_frame(&harness.window);

        // (a) The window as it opens, the library not scrolled.
        save(
            &harness,
            &harness.window,
            directory,
            &format!("real-window-top-{theme}.png"),
        );
        save(
            &harness,
            &library,
            directory,
            &format!("real-library-top-{theme}.png"),
        );
        if dark {
            notes.add("-- not scrolled, items as the window opens --");
            report_position(&harness, &ids, &mut notes);
            // The icon buttons above the scroller, in the title row (Add plugin…, Update plugins).
            let window: &gtk::Widget = harness.window.upcast_ref();
            let viewport = scroller(&harness).0.compute_bounds(window);
            for button in descendants_of::<Button>(library.upcast_ref()) {
                let bounds = button.compute_bounds(window);
                let above = bounds
                    .as_ref()
                    .zip(viewport.as_ref())
                    .is_some_and(|(button, viewport)| button.y() < viewport.y());
                if let (true, Some(icon)) = (above, button.icon_name()) {
                    notes.add(format!(
                        "title-row button icon={icon} window {} = {} the {}x{} window, mapped={} tooltip={:?}",
                        rect_text(bounds.as_ref()),
                        placement(
                            bounds.as_ref(),
                            Some(&gtk::graphene::Rect::new(
                                0.0,
                                0.0,
                                window.width() as f32,
                                window.height() as f32
                            ))
                        ),
                        window.width(),
                        window.height(),
                        button.is_mapped(),
                        button.tooltip_text().map(|tip| tip.to_string()),
                    ));
                }
            }
            save_tall(
                &harness,
                &list,
                dark,
                directory,
                "real-list-as-opened-dark.png",
            );
            // The first plugin's header opened from the top without scrolling, as a person
            // would: focused first (a click focuses it), then opened. Where do its controls land?
            if let Some((first, open)) = initially.first() {
                let item = item(&harness, first);
                let before = scroll.vadjustment().value();
                header_of(&item).grab_focus();
                wait_for_frame(&harness.window);
                let focused = scroll.vadjustment().value();
                set_open(&harness, first, true);
                notes.add(format!(
                    "-- {first} opened from the top (the library scrolls it into view): scroll value {before:.0}, {focused:.0} after its header took focus, {:.0} after opening (at most {:.0}) --",
                    scroll.vadjustment().value(),
                    (scroll.vadjustment().upper() - scroll.vadjustment().page_size()).max(0.0),
                ));
                report_controls(&harness, first, &item, &mut notes);
                save(
                    &harness,
                    &harness.window,
                    directory,
                    &format!("real-open-from-top-{first}-dark.png"),
                );
                set_open(&harness, first, *open);
                scroll.vadjustment().set_value(0.0);
                wait_for_frame(&harness.window);
            }
        }

        // The library's scrollbar against every control, in every tab, scrolled and not (S10).
        if dark {
            notes.add("-- the library's scrollbar against its controls --");
            let window: &gtk::Widget = harness.window.upcast_ref();
            let live_info = harness.session.runtime().binding_ui().info_toggle.clone();
            for line in super::library_gutter_tests::report(&live_info, window) {
                notes.add(line);
            }
            notes.add("-- the Inspector's scrollbar against its controls --");
            for line in super::library_gutter_tests::inspector_report(window) {
                notes.add(line);
            }
            // The library as it is while the pointer is on a scrollbar: the bars at their
            // widest (the survey keeps them so while it lives), unscrolled and scrolled.
            for fraction in [0.0, 1.0] {
                super::library_gutter_tests::scroll_to_fraction(window, fraction);
                let survey = super::library_gutter_tests::Survey::take(window);
                wait_for_frame(&harness.window);
                save(
                    &harness,
                    &library,
                    directory,
                    &format!(
                        "real-library-scrollbar-widest-{:.0}-dark.png",
                        fraction * 100.0
                    ),
                );
                drop(survey);
            }
            super::library_gutter_tests::scroll_to_fraction(window, 0.0);
            // The report left the library on its Actions tab, scrolled to the top, and closed
            // what it opened; put the plugin items back as the window opens them.
            for (id, open) in &initially {
                set_open(&harness, id, *open);
            }
            scroll.vadjustment().set_value(0.0);
            wait_for_frame(&harness.window);
            notes.save(directory);
        }

        // (b) The library scrolled to the Plugins heading.
        scroll_to(&harness, &region(&harness), 0.0);
        save(
            &harness,
            &library,
            directory,
            &format!("real-library-plugins-{theme}.png"),
        );
        save(
            &harness,
            &harness.window,
            directory,
            &format!("real-window-plugins-{theme}.png"),
        );
        if !dark {
            continue;
        }
        notes.add("-- scrolled to the Plugins region --");
        report_position(&harness, &ids, &mut notes);
        notes.save(directory);

        // All collapsed, then all expanded: how long the list is in each state.
        for id in &ids {
            set_open(&harness, id, false);
        }
        wait_for_frame(&harness.window);
        let adjustment = scroll.vadjustment();
        notes.add(format!(
            "every item collapsed: upper {:.0}, page {:.0}",
            adjustment.upper(),
            adjustment.page_size()
        ));
        save_tall(
            &harness,
            &region(&harness),
            dark,
            directory,
            "real-region-collapsed.png",
        );
        for id in &ids {
            set_open(&harness, id, true);
        }
        wait_for_frame(&harness.window);
        notes.add(format!(
            "every item expanded: upper {:.0}, page {:.0}",
            adjustment.upper(),
            adjustment.page_size()
        ));
        save_tall(
            &harness,
            &region(&harness),
            dark,
            directory,
            "real-region-all-expanded.png",
        );

        // (c) Each plugin's item expanded alone, the library scrolled to its header.
        for id in &ids {
            for other in &ids {
                set_open(&harness, other, other == id);
            }
            wait_for_frame(&harness.window);
            let item = item(&harness, id);
            let page = scroll.vadjustment().page_size();
            let height = f64::from(item.height());
            let (mut offset, mut index) = (0.0, 1);
            while offset < height && index <= 6 {
                scroll_to(&harness, &item, offset);
                let name = if index == 1 {
                    format!("real-item-{id}.png")
                } else {
                    format!("real-item-{id}-p{index}.png")
                };
                save(&harness, &library, directory, &name);
                if index == 1 {
                    save(
                        &harness,
                        &harness.window,
                        directory,
                        &format!("real-item-{id}-window.png"),
                    );
                    notes.add(format!(
                        "-- {id} expanded: {}x{}px item, header scrolled to the top of the library (scroll value {:.0} of at most {:.0}) --",
                        item.width(),
                        item.height(),
                        scroll.vadjustment().value(),
                        (scroll.vadjustment().upper() - page).max(0.0)
                    ));
                    report_controls(&harness, id, &item, &mut notes);
                }
                offset += page;
                index += 1;
            }
            save_tall(
                &harness,
                &item,
                dark,
                directory,
                &format!("real-item-{id}-tall.png"),
            );
            let path = directory.join(format!("real-tree-{id}.txt"));
            std::fs::write(&path, tree_full(item.upcast_ref())).unwrap();
            eprintln!("PLUGIN_SECTION_TREE: {}", path.display());
            notes.save(directory);
        }

        // (d) Each plugin's Details popover and, for an enabled one with presets, a binding's.
        for (manifest, enabled) in &plugins {
            let id = &manifest.id;
            if !ids.contains(id) {
                continue;
            }
            for other in &ids {
                set_open(&harness, other, other == id);
            }
            wait_for_frame(&harness.window);
            let item = item(&harness, id);
            scroll_to(&harness, &item, 0.0);
            match try_menu(&item, "Details") {
                Some(details) => save_popover(
                    &details,
                    directory,
                    &format!("real-popover-details-{id}.png"),
                ),
                None => notes.add(format!("{id}: NO Details BUTTON")),
            }
            if *enabled && !manifest.presets().is_empty() {
                let binding = descendants_of::<gtk::MenuButton>(item.upcast_ref())
                    .into_iter()
                    .find(|button| button.has_css_class("plugin-binding-name"));
                match binding {
                    Some(binding) => save_popover(
                        &binding,
                        directory,
                        &format!("real-popover-binding-{id}.png"),
                    ),
                    None => notes.add(format!(
                        "{id}: enabled with {} presets but NO binding button",
                        manifest.presets().len()
                    )),
                }
            }
        }

        // (e) The Remove confirmation of one plugin, opened from its trash button, cancelled.
        if let Some((id, _)) = &focus {
            for other in &ids {
                set_open(&harness, other, other == id);
            }
            wait_for_frame(&harness.window);
            let item = item(&harness, id);
            scroll_to(&harness, &item, 0.0);
            match remove_button(&item) {
                None => notes.add(format!("{id}: NO Remove button, so no Remove confirmation")),
                Some(remove) => {
                    remove.emit_clicked();
                    let open = confirmations(&harness);
                    notes.add(format!(
                        "{id}: the Remove button opened {} confirmation(s)",
                        open.len()
                    ));
                    if let Some(dialog) = open.first() {
                        wait_mapped(dialog);
                        wait_for_frame(dialog);
                        let path = directory.join(format!("real-remove-confirm-{id}.png"));
                        rendered_texture(dialog, dialog).save_to_png(&path).unwrap();
                        eprintln!(
                            "PLUGIN_SECTION_PNG: {} ({}x{})",
                            path.display(),
                            dialog.width(),
                            dialog.height()
                        );
                        std::fs::write(
                            directory.join(format!("real-remove-confirm-{id}.txt")),
                            tree_full(dialog.upcast_ref()),
                        )
                        .unwrap();
                        // Cancel: nothing may change.
                        dialog.response(gtk::ResponseType::Cancel);
                        wait_for_frame(&harness.window);
                        notes.add(format!(
                            "{id}: cancelled; {} confirmation(s) left, plugin still listed: {}, its folder still there: {}",
                            confirmations(&harness).len(),
                            hub(&harness).manifest(id).is_some(),
                            plugins_root(&harness.roots).join(id).exists()
                        ));
                    }
                }
            }
        }
        // (f) A disabled plugin with presets shows its Bindings group dimmed (captured above, in
        // (c)); enabled in the scratch copy (its plugins.json only), its item and a binding
        // popover, then disabled again.
        for (manifest, _) in plugins.iter().filter(|(manifest, enabled)| {
            !enabled && !manifest.presets().is_empty() && ids.contains(&manifest.id)
        }) {
            let id = &manifest.id;
            if let Err(error) = hub(&harness).set_enabled(id, true) {
                notes.add(format!(
                    "{id}: could not enable it in the scratch copy: {error}"
                ));
                continue;
            }
            wait_for_frame(&harness.window);
            for other in &ids {
                set_open(&harness, other, other == id);
            }
            wait_for_frame(&harness.window);
            let item = item(&harness, id);
            scroll_to(&harness, &item, 0.0);
            save(
                &harness,
                &library,
                directory,
                &format!("real-enabled-item-{id}.png"),
            );
            save_tall(
                &harness,
                &item,
                dark,
                directory,
                &format!("real-enabled-item-{id}-tall.png"),
            );
            notes.add(format!("-- {id} enabled in the scratch copy, expanded --"));
            report_controls(&harness, id, &item, &mut notes);
            std::fs::write(
                directory.join(format!("real-enabled-tree-{id}.txt")),
                tree_full(item.upcast_ref()),
            )
            .unwrap();
            let binding = descendants_of::<gtk::MenuButton>(item.upcast_ref())
                .into_iter()
                .find(|button| button.has_css_class("plugin-binding-name"));
            match binding {
                Some(binding) => save_popover(
                    &binding,
                    directory,
                    &format!("real-enabled-popover-binding-{id}.png"),
                ),
                None => notes.add(format!("{id}: enabled, but NO binding button")),
            }
            if let Err(error) = hub(&harness).set_enabled(id, false) {
                notes.add(format!("{id}: could not disable it again: {error}"));
            }
            wait_for_frame(&harness.window);
        }
        for (id, open) in &initially {
            set_open(&harness, id, *open);
        }
        scroller(&harness).0.vadjustment().set_value(0.0);
    }
    let ran = any_marker(&plugins_root(&harness.roots));
    notes.add(format!("a stubbed plugin ran: {ran}"));
    notes.save(directory);
    assert!(!ran, "browsing never runs a plugin");
}

#[test]
fn plugin_section_capture_real_root_when_explicitly_requested() {
    let (Some(directory), Some(source)) = (std::env::var_os(QA_DIR), std::env::var_os(REAL_ROOT))
    else {
        return;
    };
    let (directory, source) = (PathBuf::from(directory), PathBuf::from(source));
    gtk::test_synced(move || capture_real(&directory, &source));
}

#[test]
fn plugin_section_capture_when_explicitly_requested() {
    let Some(directory) = std::env::var_os(QA_DIR) else {
        return;
    };
    if std::env::var_os(REAL_ROOT).is_some() {
        // The real-root mode runs instead (`plugin_section_capture_real_root_...`).
        return;
    }
    let directory = PathBuf::from(directory);
    gtk::test_synced(move || capture(&directory));
}
