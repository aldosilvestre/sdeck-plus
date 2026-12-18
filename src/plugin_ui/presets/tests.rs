//! The presets of a plugin's sidebar item and their confirmation, on a private off-screen display
//! (odd/tasks/plugin-presets.md S7, S8, S13). The session is a test `Host` over real stores in a
//! scratch root that edits copies, keeps them only when the edit succeeds and then saves them
//! like the layer worker (paired layers save, then organization.json), as
//! `FeatureRuntime::change_organization` does.

use super::*;
use sdeck_plus::device_model::{CLASSIC, PLUS};
use sdeck_plus::layers::{Action, Trigger};
use sdeck_plus::local_artwork::ArtworkStore;
use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

fn run_gtk_test(test: fn()) {
    if std::env::var_os("DISPLAY").is_none() && std::env::var_os("WAYLAND_DISPLAY").is_none() {
        return;
    }
    gtk::test_synced(test);
}

fn init_gtk() {
    gtk::init().expect("GTK initialization failed despite an advertised display");
    gtk::Settings::default()
        .expect("GTK settings")
        .set_gtk_enable_animations(false);
}

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn scratch(tag: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "sdeck-plugin-presets-ui-{tag}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

/// A plugin folder with one plugin, "Demo", that declares three presets. Its executable would
/// leave a marker if anything ran it.
struct Plugins(PathBuf);

impl Plugins {
    fn new() -> Self {
        let root = scratch("plugins");
        let dir = root.join("demo");
        std::fs::create_dir_all(&dir).unwrap();
        let manifest = serde_json::json!({
            "id": "demo", "version": "1.0.0", "protocol_version": 1, "name": "Demo",
            "executable": "run",
            "actions": [
                {"id": "mute", "name": "Mute", "controls": ["key", "dial_press", "touch"]},
                {"id": "volume", "name": "Volume", "controls": ["dial_turn"],
                 "settings": [{"type": "integer", "id": "step", "label": "Step",
                               "min": 1, "max": 10, "default": 2}]},
                {"id": "show", "name": "Show", "controls": ["touch"]}
            ],
            "presets": [
                {"id": "streaming", "name": "Streaming", "description": "Mute and volume",
                 "keys": [{"key": 1, "action": "mute"}, {"key": 8, "action": "mute"}],
                 "dials": [{"dial": 1, "turn": {"action": "volume", "settings": {"step": 5}},
                            "press": {"action": "mute"}}],
                 "touch": {"merge": [[1, 2]],
                           "sections": [{"section": 1, "tap": {"action": "show"},
                                         "press": {"action": "mute"}},
                                        {"section": 4, "tap": {"action": "mute"}}]}},
                {"id": "keys", "name": "Keys", "keys": [{"key": 2, "action": "mute"}]},
                {"id": "wide", "name": "Wide", "keys": [{"key": 36, "action": "mute"}],
                 "dials": [{"dial": 6, "press": {"action": "mute"}}],
                 "touch": {"merge": [[5, 6]]}}
            ]
        });
        std::fs::write(dir.join("manifest.json"), manifest.to_string()).unwrap();
        std::fs::write(dir.join("run"), "#!/bin/sh\ntouch ran.marker\n").unwrap();
        std::fs::set_permissions(dir.join("run"), std::fs::Permissions::from_mode(0o755)).unwrap();
        Self(root)
    }

    fn ran(&self) -> bool {
        self.0.join("demo/ran.marker").exists()
    }
}

impl Drop for Plugins {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

type Reports = Rc<RefCell<Vec<(String, bool)>>>;

/// One session's stores at a scratch data root, saved once, with existing content on Base and
/// its touch page.
struct Session {
    root: PathBuf,
    model: Rc<Cell<&'static DeviceModel>>,
    stores: Rc<RefCell<(Organization, LayerStore)>>,
    commits: Rc<Cell<usize>>,
    reports: Reports,
}

const FILES: [&str; 3] = ["layers.conf", "touchscreen.json", "organization.json"];

/// The stores at `root` as a session opens them, touch pages included.
fn open_stores(root: &Path, model: &'static DeviceModel) -> (LayerStore, Organization) {
    let mut layers = LayerStore::open_at_model(root, model).unwrap();
    assert!(
        layers.diagnostics().is_empty(),
        "{:?}",
        layers.diagnostics()
    );
    let organization = Organization::open_at(root, &layers).unwrap();
    let mut artwork =
        ArtworkStore::open_at_for_layer_model(root, Some(layers.active()), model).unwrap();
    layers
        .initialize_touchscreens(&organization, &mut artwork)
        .unwrap();
    (layers, organization)
}

impl Session {
    fn new(model: &'static DeviceModel) -> Self {
        let root = scratch("session");
        let (mut layers, organization) = open_stores(&root, model);
        layers
            .bind("Base", Trigger::KeyPress(1), Action::Emit("kept".into()))
            .unwrap();
        if model.has_touch() {
            layers
                .bind("Base", Trigger::ZoneTap(1), Action::Emit("tap".into()))
                .unwrap();
        }
        layers.persist().unwrap();
        organization.persist().unwrap();
        Self {
            root,
            model: Rc::new(Cell::new(model)),
            stores: Rc::new(RefCell::new((organization, layers))),
            commits: Rc::default(),
            reports: Rc::default(),
        }
    }

    fn host(&self) -> Host {
        let stores = self.stores.clone();
        let commits = self.commits.clone();
        let reports = self.reports.clone();
        Host::new(
            self.model.clone(),
            Rc::new(move |edit: Edit| {
                let (mut organization, mut layers) = stores.borrow().clone();
                edit(&mut organization, &mut layers).map_err(|error| error.to_string())?;
                layers
                    .sync_touchscreen_profiles(&organization)
                    .map_err(|error| error.to_string())?;
                layers
                    .persist()
                    .and_then(|()| organization.persist())
                    .map_err(|error| error.to_string())?;
                *stores.borrow_mut() = (organization, layers);
                commits.set(commits.get() + 1);
                Ok(())
            }),
            Rc::new(move |message: &str, failed| {
                reports.borrow_mut().push((message.to_owned(), failed));
            }),
        )
    }

    fn files(&self) -> Vec<Vec<u8>> {
        FILES
            .iter()
            .map(|name| std::fs::read(self.root.join(name)).unwrap())
            .collect()
    }

    fn keys(&self) -> Vec<String> {
        self.stores.borrow().1.layers().keys().cloned().collect()
    }

    fn last_report(&self) -> Option<(String, bool)> {
        self.reports.borrow().last().cloned()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// A hub over `plugins` whose sidebar applies presets to `session`, with Demo enabled or not.
fn hub(plugins: &Plugins, session: &Session, enabled: bool) -> PluginHub {
    let hub = PluginHub::default();
    hub.load(plugins.0.clone());
    hub.set_enabled("demo", enabled).unwrap();
    hub.set_preset_host(session.host());
    hub
}

/// Demo's Bindings group (empty when it has none), shown in a window so dialogs have a parent.
fn item(hub: &PluginHub) -> (gtk::Window, GtkBox) {
    let (manifest, enabled) = hub.manifest("demo").expect("Demo is installed");
    let body = GtkBox::new(Orientation::Vertical, 0);
    if let Some(group) = section(hub, &manifest, enabled) {
        body.append(&group);
    }
    let window = gtk::Window::new();
    window.set_child(Some(&body));
    window.present();
    (window, body)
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

fn texts(widget: &impl IsA<gtk::Widget>) -> Vec<String> {
    let mut labels: Vec<Label> = Vec::new();
    descendants(widget.upcast_ref(), &mut labels);
    labels
        .iter()
        .filter(|label| label.is_visible())
        .map(|label| label.text().to_string())
        .collect()
}

/// Whether `button`'s tooltip starts with the line `title`.
fn titled(button: &impl IsA<gtk::Widget>, title: &str) -> bool {
    button
        .tooltip_text()
        .is_some_and(|tip| tip.lines().next() == Some(title))
}

/// One preset row: the row, the name that opens its popover and its Apply button.
struct Row {
    row: GtkBox,
    name: gtk::MenuButton,
    apply: Button,
}

/// Each preset row by name.
fn rows(body: &GtkBox) -> BTreeMap<String, Row> {
    let mut boxes: Vec<GtkBox> = Vec::new();
    descendants(body.upcast_ref(), &mut boxes);
    boxes
        .into_iter()
        .filter(|row| row.has_css_class("plugin-preset"))
        .map(|row| {
            let name = texts(&row)[0].clone();
            let mut menus: Vec<gtk::MenuButton> = Vec::new();
            descendants(row.upcast_ref(), &mut menus);
            assert_eq!(menus.len(), 1, "{name}: one name button");
            let mut buttons: Vec<Button> = Vec::new();
            descendants(row.upcast_ref(), &mut buttons);
            let apply = buttons
                .into_iter()
                .find(|button| titled(button, APPLY) || button.has_css_class("plugin-apply"))
                .expect("an Apply button");
            (
                name,
                Row {
                    row,
                    name: menus[0].clone(),
                    apply,
                },
            )
        })
        .collect()
}

fn apply_buttons(body: &GtkBox) -> usize {
    let mut buttons: Vec<Button> = Vec::new();
    descendants(body.upcast_ref(), &mut buttons);
    buttons
        .iter()
        .filter(|button| button.has_css_class("plugin-apply"))
        .count()
}

/// Every label text of `menu`'s popover, in order, open or not.
fn popover_texts(menu: &gtk::MenuButton) -> Vec<String> {
    let mut labels: Vec<Label> = Vec::new();
    descendants(menu.popover().expect("a popover").upcast_ref(), &mut labels);
    labels
        .iter()
        .map(|label| label.text().to_string())
        .collect()
}

fn has_drag_source(widget: &gtk::Widget) -> bool {
    let controllers = widget.observe_controllers();
    (0..controllers.n_items()).any(|index| {
        controllers
            .item(index)
            .is_some_and(|controller| controller.is::<gtk::DragSource>())
    })
}

/// Clicks the Apply button of preset `name` and returns the confirmation it opened.
fn open(hub: &PluginHub, body: &GtkBox, name: &str) -> gtk::MessageDialog {
    rows(body)[name].apply.emit_clicked();
    hub.preset_confirmation_for_test()
        .expect("Apply asks for confirmation first")
}

/// layers.conf rows per layer (hex name), as written.
fn rows_by_layer(text: &[u8]) -> BTreeMap<String, Vec<String>> {
    let mut rows: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for line in String::from_utf8(text.to_vec()).unwrap().lines() {
        let mut fields = line.split('\t');
        if let (Some(kind), Some(layer)) = (fields.next(), fields.next()) {
            if kind != "active" {
                rows.entry(layer.to_owned())
                    .or_default()
                    .push(line.to_owned());
            }
        }
    }
    rows
}

/// touchscreen.json pages by owner, as JSON text.
fn touch_pages(bytes: &[u8]) -> BTreeMap<String, String> {
    let document: serde_json::Value = serde_json::from_slice(bytes).unwrap();
    document["profiles"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|profile| profile["pages"].as_array().unwrap().iter())
        .map(|page| {
            (
                page["owner"].as_str().unwrap().to_owned(),
                serde_json::to_string_pretty(page).unwrap(),
            )
        })
        .collect()
}

fn path(root: &Path, name: &str) -> PathBuf {
    root.join(name)
}

#[test]
fn only_an_enabled_plugin_can_apply_its_presets_and_browsing_applies_nothing() {
    run_gtk_test(|| {
        init_gtk();
        let plugins = Plugins::new();
        let session = Session::new(&PLUS);
        let before = session.files();

        // A disabled plugin still shows its Bindings group, dimmed, and nothing can be
        // applied from it: every Apply is off with the reason as its tooltip.
        let disabled = hub(&plugins, &session, false);
        let (window, body) = item(&disabled);
        assert_eq!(texts(&body)[0], "Bindings", "the group is listed while off");
        assert_eq!(apply_buttons(&body), 3, "one Apply per preset, none usable");
        let off = rows(&body);
        assert_eq!(
            off.keys().map(String::as_str).collect::<Vec<_>>(),
            ["Keys", "Streaming", "Wide"]
        );
        for (name, row) in &off {
            assert!(row.row.has_css_class("off"), "{name} reads dimmed");
            assert!(
                !row.apply.is_sensitive(),
                "{name}: nothing applies while off"
            );
            crate::tests::accessible_name::assert_label(
                &row.apply,
                &format!("Apply preset {name}"),
            );
            row.apply.emit_clicked();
            assert!(disabled.preset_confirmation_for_test().is_none(), "{name}");
        }
        for name in ["Keys", "Streaming"] {
            assert_eq!(
                off[name].apply.tooltip_text().as_deref(),
                Some("Enable the plugin to apply."),
                "{name}"
            );
            assert!(!off[name].row.has_css_class("unavailable"), "{name}");
        }
        // A preset this model can never take keeps saying so: enabling would not help.
        assert!(off["Wide"].row.has_css_class("unavailable"));
        assert_eq!(
            off["Wide"].apply.tooltip_text().as_deref(),
            Some("Needs controls the Stream Deck + lacks: key 36, dial 6 and sections 5-6.")
        );
        // The names still open their descriptions in a popover, and the group stays plain text.
        assert_eq!(popover_texts(&off["Streaming"].name)[0], "Streaming");
        assert!(popover_texts(&off["Streaming"].name)
            .iter()
            .any(|text| text == "Mute and volume"));
        assert!(off["Streaming"].name.is_sensitive());
        window.destroy();
        assert_eq!(session.files(), before, "a disabled plugin applies nothing");
        assert_eq!(session.commits.get(), 0);

        let enabled = hub(&plugins, &session, true);
        let (window, body) = item(&enabled);
        let shown = texts(&body);
        // A labelled "Bindings" group; names in the library, descriptions in their popovers.
        assert_eq!(shown[0], "Bindings");
        let group = body.first_child().expect("the Bindings group");
        let heading = group.first_child().and_downcast::<Label>().unwrap();
        assert!(heading.has_css_class("plugin-group"));
        for text in ["Streaming", "Keys", "Wide"] {
            assert!(
                shown.iter().any(|shown| shown == text),
                "{text} in {shown:?}"
            );
        }
        assert!(
            !shown.iter().any(|shown| shown == "Mute and volume"),
            "the description is a legend in the popover: {shown:?}"
        );
        let rows = rows(&body);
        assert_eq!(
            rows.keys().map(String::as_str).collect::<Vec<_>>(),
            ["Keys", "Streaming", "Wide"]
        );
        for (name, row) in &rows {
            // Not draggable: a binding is applied, never dropped on a control.
            let mut parts: Vec<gtk::Widget> = Vec::new();
            descendants(row.row.upcast_ref(), &mut parts);
            assert!(!parts.iter().any(has_drag_source), "{name}");
            // The name, with a keypad-page icon, opens the popover.
            let mut icons: Vec<gtk::Image> = Vec::new();
            descendants(row.name.upcast_ref(), &mut icons);
            assert!(icons
                .iter()
                .any(|icon| icon.has_css_class("plugin-binding-icon")));
            assert_eq!(popover_texts(&row.name)[0], *name);
            // Apply is an icon button named for assistive technology.
            assert!(row.apply.label().is_none(), "{name}");
            let icon = row.apply.child().and_downcast::<gtk::Image>().unwrap();
            assert_eq!(icon.icon_name().as_deref(), Some("document-new-symbolic"));
            crate::tests::accessible_name::assert_label(
                &row.apply,
                &format!("Apply preset {name}"),
            );
        }
        assert_eq!(popover_texts(&rows["Streaming"].name)[1], "Mute and volume");
        assert!(rows["Streaming"].apply.is_sensitive());
        assert!(rows["Keys"].apply.is_sensitive());
        assert!(titled(&rows["Keys"].apply, APPLY));
        assert_eq!(
            rows["Keys"].apply.tooltip_text().as_deref(),
            Some("Apply\u{2026}\nCreates new pages with these bindings. You confirm first.")
        );
        crate::tests::accessible_name::assert_label(&rows["Keys"].name, "Keys");
        window.destroy();

        // A hub without a session lists no presets.
        let alone = PluginHub::default();
        alone.load(plugins.0.clone());
        alone.set_enabled("demo", true).unwrap();
        let (window, body) = item(&alone);
        assert_eq!(apply_buttons(&body), 0);
        window.destroy();

        assert_eq!(
            session.files(),
            before,
            "browsing and enabling apply nothing"
        );
        assert_eq!(session.commits.get(), 0);
        assert!(enabled.preset_confirmation_for_test().is_none());
        assert!(!plugins.ran());
    });
}

#[test]
fn a_preset_using_controls_the_model_lacks_cannot_be_applied_and_says_which() {
    run_gtk_test(|| {
        init_gtk();
        let plugins = Plugins::new();
        for (model, unavailable, message, available) in [
            (
                &PLUS,
                "Wide",
                "Needs controls the Stream Deck + lacks: key 36, dial 6 and sections 5-6.",
                ["Streaming", "Keys"],
            ),
            (
                &CLASSIC,
                "Streaming",
                "Needs controls the Stream Deck Classic lacks: dial 1 and a touch strip.",
                ["Keys", "Keys"],
            ),
        ] {
            let session = Session::new(model);
            let hub = hub(&plugins, &session, true);
            let (window, body) = item(&hub);
            let rows = rows(&body);
            let Row { row, name, apply } = &rows[unavailable];
            assert!(!apply.is_sensitive(), "{} on {}", unavailable, model.name);
            assert!(row.has_css_class("unavailable"));
            // The reason is a legend of the name's popover, and Apply's tooltip.
            assert!(
                popover_texts(name).iter().any(|text| text == message),
                "{:?}",
                popover_texts(name)
            );
            let mut labels: Vec<Label> = Vec::new();
            descendants(row.upcast_ref(), &mut labels);
            let outside: Vec<String> = labels
                .iter()
                .filter(|label| label.ancestor(gtk::Popover::static_type()).is_none())
                .map(|label| label.text().to_string())
                .collect();
            assert_eq!(outside, [unavailable], "only the name shows in the library");
            assert_eq!(apply.tooltip_text().as_deref(), Some(message));
            assert_eq!(
                name.tooltip_text().as_deref(),
                Some(format!("Not available on the {}", model.name).as_str())
            );
            crate::tests::accessible_name::assert_label(
                name,
                &format!("{unavailable}, not available on the {}", model.name),
            );
            apply.emit_clicked();
            assert!(hub.preset_confirmation_for_test().is_none());
            for name in available {
                assert!(rows[name].apply.is_sensitive(), "{name} on {}", model.name);
                assert!(!rows[name].row.has_css_class("unavailable"));
            }
            window.destroy();
            assert_eq!(session.commits.get(), 0);
        }
    });
}

#[test]
fn a_bindings_popover_says_what_apply_would_create_and_changes_nothing() {
    run_gtk_test(|| {
        init_gtk();
        let plugins = Plugins::new();
        let session = Session::new(&PLUS);
        let hub = hub(&plugins, &session, true);
        let (window, body) = item(&hub);
        let before = session.files();
        let rows = rows(&body);
        for (name, expected) in [
            (
                "Streaming",
                "Apply creates a new keypad page \u{201c}Streaming\u{201d} and a new touch page in profile \u{201c}Base\u{201d}. No existing page is changed.",
            ),
            (
                "Keys",
                "Apply creates a new keypad page \u{201c}Keys\u{201d} in profile \u{201c}Base\u{201d}. No existing page is changed.",
            ),
        ] {
            let menu = &rows[name].name;
            menu.popup();
            let shown = popover_texts(menu);
            assert_eq!(shown.last().map(String::as_str), Some(expected), "{shown:?}");
            menu.popdown();
        }
        // An unavailable binding says why instead.
        let menu = &rows["Wide"].name;
        menu.popup();
        let shown = popover_texts(menu);
        assert!(
            !shown.iter().any(|text| text.starts_with("Apply creates")),
            "{shown:?}"
        );
        assert_eq!(
            shown.last().map(String::as_str),
            Some("Needs controls the Stream Deck + lacks: key 36, dial 6 and sections 5-6.")
        );
        menu.popdown();
        assert_eq!(session.files(), before, "looking changes nothing");
        assert_eq!(session.commits.get(), 0);
        assert!(session.reports.borrow().is_empty());
        assert!(hub.preset_confirmation_for_test().is_none());
        window.destroy();
        assert!(!plugins.ran());
    });
}

#[test]
fn apply_asks_first_and_only_the_confirmation_creates_the_new_pages() {
    run_gtk_test(|| {
        init_gtk();
        let plugins = Plugins::new();
        let session = Session::new(&PLUS);
        let hub = hub(&plugins, &session, true);
        let (window, body) = item(&hub);
        let before = session.files();
        let keys_before = session.keys();

        let dialog = open(&hub, &body, "Streaming");

        assert!(dialog.is_visible());
        assert_eq!(
            dialog.text().as_deref(),
            Some("Apply \u{201c}Streaming\u{201d}?")
        );
        assert_eq!(
            dialog.secondary_text().as_deref(),
            Some(
                "Creates a new keypad page \u{201c}Streaming\u{201d} and a new touch page in profile \u{201c}Base\u{201d}. No existing page is changed."
            )
        );
        let lines = texts(&dialog.message_area());
        let expected = [
            "It binds:",
            "Sections 1-2 become one section",
            "Key 1: Mute",
            "Key 8: Mute",
            "Dial 1 turn: Volume",
            "Dial 1 press: Mute",
            "Sections 1-2 tap: Show",
            "Sections 1-2 press: Mute",
            "Section 4 tap: Mute",
        ];
        let start = lines
            .iter()
            .position(|line| line == "It binds:")
            .expect("the bindings are listed");
        assert_eq!(&lines[start..], expected);
        assert_eq!(
            session.files(),
            before,
            "opening the confirmation applies nothing"
        );
        assert_eq!(session.commits.get(), 0);

        dialog.response(ResponseType::Accept);

        assert!(hub.preset_confirmation_for_test().is_none());
        assert_eq!(session.commits.get(), 1);
        assert_eq!(
            session.last_report(),
            Some((
                "Preset \u{201c}Streaming\u{201d} applied: new page \u{201c}Streaming\u{201d} and a new touch page.".to_owned(),
                false
            ))
        );
        let after = session.files();
        // Exactly one new keypad page, named after the preset, selected, in the profile.
        let mut new_keys = session.keys();
        new_keys.retain(|key| !keys_before.contains(key));
        assert_eq!(new_keys.len(), 1);
        let page = new_keys[0].clone();
        let (reopened, organization) = open_stores(&session.root, &PLUS);
        assert_eq!(reopened.active(), page);
        let view = organization.current(&reopened);
        assert_eq!(
            (view.profile.as_str(), view.page_name.as_str()),
            ("Base", "Streaming")
        );
        let owner = reopened
            .touchscreen_owner(&page)
            .expect("a touch page")
            .to_owned();
        let binding = |owner: &str, trigger| match reopened.binding(owner, &trigger) {
            Some(Action::Feature(sdeck_plus::features::FeatureAction::Plugin(binding))) => {
                Some(binding.action_id)
            }
            _ => None,
        };
        assert_eq!(
            binding(&page, Trigger::KeyPress(1)).as_deref(),
            Some("mute")
        );
        assert_eq!(
            binding(&page, Trigger::KeyPress(8)).as_deref(),
            Some("mute")
        );
        assert_eq!(
            binding(&owner, Trigger::EncoderClockwise(1)).as_deref(),
            Some("volume")
        );
        assert_eq!(
            binding(&owner, Trigger::EncoderCounterClockwise(1)).as_deref(),
            Some("volume")
        );
        assert_eq!(
            binding(&owner, Trigger::EncoderPress(1)).as_deref(),
            Some("mute")
        );
        assert_eq!(
            binding(&owner, Trigger::ZoneTap(1)).as_deref(),
            Some("show")
        );
        assert_eq!(
            binding(&owner, Trigger::ZonePress(1)).as_deref(),
            Some("mute")
        );
        assert_eq!(
            binding(&owner, Trigger::ZoneTap(4)).as_deref(),
            Some("mute")
        );
        assert_eq!(reopened.merged_sections(&owner).len(), 1);
        // Existing pages are byte-for-byte what they were.
        let (rows_before, rows_after) = (rows_by_layer(&before[0]), rows_by_layer(&after[0]));
        for (layer, rows) in &rows_before {
            assert_eq!(&rows_after[layer], rows, "layer {layer}");
        }
        assert_eq!(rows_after.len(), rows_before.len() + 1);
        let (pages_before, pages_after) = (touch_pages(&before[1]), touch_pages(&after[1]));
        for (page, json) in &pages_before {
            assert_eq!(&pages_after[page], json, "touch page {page}");
        }
        assert_eq!(pages_after.len(), pages_before.len() + 1);
        assert!(pages_after.contains_key(&owner));

        // A second Apply picks a free name, as its confirmation says.
        let dialog = open(&hub, &body, "Streaming");
        assert!(dialog
            .secondary_text()
            .is_some_and(|text| text.contains("\u{201c}Streaming 2\u{201d}")));
        dialog.response(ResponseType::Accept);
        assert_eq!(
            session
                .stores
                .borrow()
                .0
                .current(&session.stores.borrow().1)
                .page_name,
            "Streaming 2"
        );
        window.destroy();
        assert!(!plugins.ran());
    });
}

#[test]
fn cancelling_or_closing_the_confirmation_changes_nothing() {
    run_gtk_test(|| {
        init_gtk();
        let plugins = Plugins::new();
        let session = Session::new(&PLUS);
        let hub = hub(&plugins, &session, true);
        let (window, body) = item(&hub);
        let before = session.files();
        let keys = session.keys();

        let first = open(&hub, &body, "Keys");
        // Only one confirmation at a time: opening another replaces it.
        let dialog = open(&hub, &body, "Streaming");
        assert_ne!(first, dialog);
        assert!(!first.is_visible());
        dialog.response(ResponseType::Cancel);
        assert!(hub.preset_confirmation_for_test().is_none());

        let dialog = open(&hub, &body, "Streaming");
        dialog.close();
        assert!(hub.preset_confirmation_for_test().is_none());

        assert_eq!(session.files(), before);
        assert_eq!(session.keys(), keys);
        assert_eq!(session.stores.borrow().1.active(), "Base");
        assert_eq!(session.commits.get(), 0);
        assert!(session.reports.borrow().is_empty());
        window.destroy();
    });
}

#[test]
fn the_plugin_is_checked_again_when_the_user_confirms() {
    run_gtk_test(|| {
        init_gtk();
        let plugins = Plugins::new();
        let session = Session::new(&PLUS);
        let hub = hub(&plugins, &session, true);
        let (window, body) = item(&hub);
        let before = session.files();

        let dialog = open(&hub, &body, "Streaming");
        hub.set_enabled("demo", false).unwrap();
        dialog.response(ResponseType::Accept);

        assert_eq!(
            session.last_report(),
            Some((
                "Enable Demo to apply its presets. Nothing was applied.".to_owned(),
                true
            ))
        );
        assert_eq!(session.files(), before);
        assert_eq!(session.commits.get(), 0);
        window.destroy();
    });
}

#[test]
fn a_failure_while_applying_or_saving_leaves_both_stores_unchanged() {
    run_gtk_test(|| {
        init_gtk();
        let plugins = Plugins::new();
        // Building fails: the profile already has its 64 touch pages.
        let session = Session::new(&PLUS);
        {
            let (organization, layers) = &mut *session.stores.borrow_mut();
            while layers.create_touchscreen_page("Base").is_ok() {}
            layers.persist().unwrap();
            organization.persist().unwrap();
        }
        let hub = hub(&plugins, &session, true);
        let (window, body) = item(&hub);
        let before = session.files();
        let keys = session.keys();
        open(&hub, &body, "Streaming").response(ResponseType::Accept);
        assert_eq!(
            session.last_report(),
            Some((
                "Could not apply preset \u{201c}Streaming\u{201d}: touchscreen page limit reached"
                    .to_owned(),
                true
            ))
        );
        assert_eq!(session.files(), before);
        assert_eq!(session.keys(), keys);
        assert_eq!(session.commits.get(), 0);
        window.destroy();

        // Saving fails: nothing of the preset reaches either file.
        let session = Session::new(&PLUS);
        let hub = self::hub(&plugins, &session, true);
        let (window, body) = item(&hub);
        let before = session.files();
        std::fs::create_dir(path(&session.root, "touchscreen.json.tmp")).unwrap();
        open(&hub, &body, "Streaming").response(ResponseType::Accept);
        let (message, failed) = session.last_report().expect("a report");
        assert!(failed);
        assert!(
            message.starts_with("Could not apply preset \u{201c}Streaming\u{201d}: "),
            "{message}"
        );
        assert_eq!(session.files(), before);
        assert_eq!(session.commits.get(), 0);
        std::fs::remove_dir(path(&session.root, "touchscreen.json.tmp")).unwrap();
        window.destroy();
    });
}
