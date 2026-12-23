use super::model_session_tests::{start, wait_until, Harness};
use super::preview_model_tests::descendants_of;
use super::*;
use action_catalog_tests::{
    catalog_drop, catalog_fixture, collect_catalog_buttons, set_search_text,
};
use sdeck_plus::{
    features::FeatureAction,
    plugins::{PluginBinding, PluginRegistry},
};
use std::os::unix::fs::PermissionsExt;

/// A temporary plugin folder with two valid plugins and one malformed one. The executables
/// would leave a marker if anything ever ran them.
pub(super) struct PluginRoot(pub(super) std::path::PathBuf);

impl PluginRoot {
    pub(super) fn new(tag: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("sdeck-plugin-ui-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for (id, name, actions) in [
            (
                "demo",
                "Demo",
                r#"[{"id":"send","name":"Send message","description":"Sends one message.",
                    "controls":["key","dial_press"],
                    "settings":[
                      {"type":"text","id":"channel","label":"Channel","required":true,"max_length":32},
                      {"type":"integer","id":"level","label":"Level","min":0,"max":255,"default":10},
                      {"type":"boolean","id":"loud","label":"Loud"}]}]"#,
            ),
            (
                "lights",
                "Lights",
                r#"[{"id":"toggle","name":"Toggle lights","controls":["key"],"settings":[]}]"#,
            ),
        ] {
            let dir = root.join(id);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(
                dir.join("manifest.json"),
                format!(
                    r#"{{"id":"{id}","version":"1.0.0","protocol_version":1,"name":"{name}","executable":"run","actions":{actions}}}"#
                ),
            )
            .unwrap();
            std::fs::write(dir.join("run"), "#!/bin/sh\ntouch ran.marker\n").unwrap();
            std::fs::set_permissions(dir.join("run"), std::fs::Permissions::from_mode(0o755))
                .unwrap();
        }
        std::fs::create_dir_all(root.join("broken")).unwrap();
        std::fs::write(root.join("broken/manifest.json"), "{not json").unwrap();
        Self(root)
    }

    pub(super) fn ran(&self) -> bool {
        ["demo", "lights"]
            .iter()
            .any(|id| self.0.join(id).join("ran.marker").exists())
    }
}

impl Drop for PluginRoot {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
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

fn all<T: IsA<gtk::Widget>>(widgets: &MonitorWidgets) -> Vec<T> {
    let mut found = Vec::new();
    descendants(widgets.root.upcast_ref(), &mut found);
    found
}

/// The name label of a category or plugin header.
fn name_label(header: &Button) -> Option<Label> {
    let mut labels = Vec::<Label>::new();
    descendants(header.upcast_ref(), &mut labels);
    labels
        .into_iter()
        .find(|label| label.has_css_class("catalog-category-name"))
}

/// The names the category and plugin headers show, in order.
fn headers(widgets: &MonitorWidgets) -> Vec<String> {
    let mut buttons = Vec::new();
    collect_catalog_buttons(widgets.root.upcast_ref(), &mut buttons);
    buttons
        .iter()
        .filter(|button| button.has_css_class("catalog-category"))
        .filter_map(name_label)
        .map(|label| label.text().to_string())
        .collect()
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

/// The sidebar item (`catalog-section`) whose header shows `name`.
fn item(widgets: &MonitorWidgets, name: &str) -> GtkBox {
    all::<Button>(widgets)
        .into_iter()
        .filter(|button| button.has_css_class("catalog-category"))
        .find(|header| name_label(header).is_some_and(|label| label.text() == name))
        .and_then(|header| section_of(&header))
        .unwrap_or_else(|| panic!("no sidebar item {name}"))
}

/// The header toggle of `item`: its first `catalog-category` button.
fn header(item: &GtkBox) -> Button {
    within::<Button>(item)
        .into_iter()
        .find(|button| button.has_css_class("catalog-category"))
        .expect("the item's header")
}

fn within<T: IsA<gtk::Widget>>(widget: &impl IsA<gtk::Widget>) -> Vec<T> {
    let mut found = Vec::new();
    descendants(widget.upcast_ref(), &mut found);
    found
}

/// `T`s under `widget` in tree order, leaving out popovers and what they hold.
fn outside_popovers<T: IsA<gtk::Widget>>(widget: &gtk::Widget, found: &mut Vec<T>) {
    if widget.is::<gtk::Popover>() {
        return;
    }
    if let Some(item) = widget.downcast_ref::<T>() {
        found.push(item.clone());
    }
    let mut child = widget.first_child();
    while let Some(next) = child {
        outside_popovers(&next, found);
        child = next.next_sibling();
    }
}

/// The label texts an item shows in the library itself (not in its popovers).
fn body_texts(item: &GtkBox) -> Vec<String> {
    let mut labels = Vec::<Label>::new();
    outside_popovers(item.upcast_ref(), &mut labels);
    labels
        .iter()
        .filter(|label| label.is_visible())
        .map(|label| label.text().to_string())
        .collect()
}

/// The visible "Off" marks of a header.
fn marks(header: &Button) -> Vec<String> {
    within::<Label>(header)
        .into_iter()
        .filter(|label| label.has_css_class("plugin-off-mark") && label.is_visible())
        .map(|label| label.text().to_string())
        .collect()
}

/// The warning mark of a header: shown while a required command is missing.
fn warning_mark(header: &Button) -> Option<gtk::Image> {
    within::<gtk::Image>(header)
        .into_iter()
        .find(|image| image.has_css_class("plugin-warning-mark"))
}

fn plugin_switch(item: &GtkBox) -> gtk::Switch {
    let found = within::<gtk::Switch>(item);
    assert_eq!(found.len(), 1, "one switch per plugin item");
    found[0].clone()
}

/// The text beside the switch: "On" or "Off".
fn switch_state(item: &GtkBox) -> String {
    within::<Label>(item)
        .into_iter()
        .find(|label| label.has_css_class("plugin-state"))
        .expect("a state beside the switch")
        .text()
        .to_string()
}

/// The item's control whose tooltip starts with the line `title`.
fn titled<T: IsA<gtk::Widget>>(item: &GtkBox, title: &str) -> Option<T> {
    within::<T>(item).into_iter().find(|widget| {
        widget
            .tooltip_text()
            .is_some_and(|tip| tip.lines().next() == Some(title))
    })
}

fn details(item: &GtkBox) -> gtk::MenuButton {
    titled::<gtk::MenuButton>(item, "Details").expect("a Details button")
}

/// Every label text of `menu`'s popover, in order.
fn popover_texts(menu: &gtk::MenuButton) -> Vec<String> {
    let popover = menu.popover().expect("a popover");
    within::<Label>(&popover)
        .iter()
        .map(|label| label.text().to_string())
        .collect()
}

/// The requirement rows of a Details popover: each row's label texts and its tooltip.
fn requirement_rows(menu: &gtk::MenuButton) -> Vec<(Vec<String>, Option<String>)> {
    let popover = menu.popover().expect("a popover");
    within::<GtkBox>(&popover)
        .into_iter()
        .filter(|row| row.has_css_class("plugin-requirement"))
        .map(|row| {
            let texts = within::<Label>(&row)
                .iter()
                .map(|label| label.text().to_string())
                .collect();
            (texts, row.tooltip_text().map(|tip| tip.to_string()))
        })
        .collect()
}

/// The one line that stands for every skipped plugin folder.
fn skipped_line(widgets: &MonitorWidgets) -> Option<gtk::MenuButton> {
    let found: Vec<gtk::MenuButton> = all::<gtk::MenuButton>(widgets)
        .into_iter()
        .filter(|menu| menu.has_css_class("plugin-skipped"))
        .collect();
    assert!(found.len() <= 1, "at most one skipped-folders line");
    found.into_iter().next()
}

fn texts(widgets: &MonitorWidgets) -> Vec<String> {
    all::<Label>(widgets)
        .iter()
        .map(|label| label.text().to_string())
        .collect()
}

fn row(widgets: &MonitorWidgets, caption: &str) -> Button {
    let mut buttons = Vec::new();
    collect_catalog_buttons(widgets.root.upcast_ref(), &mut buttons);
    buttons
        .into_iter()
        .filter(|button| button.has_css_class("catalog-action"))
        .find(|button| {
            let mut labels = Vec::<Label>::new();
            descendants(button.upcast_ref(), &mut labels);
            labels.iter().any(|label| label.text() == caption)
        })
        .unwrap_or_else(|| panic!("no catalog row {caption}"))
}

fn save_binding(widgets: &MonitorWidgets) {
    commit_edits(&widgets.binding_ui);
}

/// Turns plugin `name` on with its item's switch, as a click does.
pub(super) fn enable(widgets: &MonitorWidgets, name: &str) {
    plugin_switch(&item(widgets, name)).set_active(true);
}

const TRUST_NOTE: &str = "Only enable plugins you trust.";

#[test]
fn every_plugin_is_its_own_sidebar_item_with_status_and_visible_problems() {
    run_gtk_test(|| {
        catalog_fixture("plugin-sidebar", |widgets, _layers, _requests| {
            let root = PluginRoot::new("sidebar");
            let hub = &widgets.binding_ui.plugins;
            assert!(headers(widgets).iter().all(|name| !name.contains("Demo")));
            let choices = || widgets.binding_ui.action_picker.model().unwrap().n_items();
            assert_eq!(choices(), 8, "no plugin choice without plugins");
            hub.load(root.0.clone());
            assert_eq!(choices(), 9, "the plugin choice follows the first plugin");
            let titles = headers(widgets);
            // The header reads like a category: the name alone, the state in its own mark.
            assert!(titles.contains(&"Demo".to_owned()), "{titles:?}");
            assert!(titles.contains(&"Lights".to_owned()), "{titles:?}");
            assert!(
                !titles.iter().any(|name| name.contains("(disabled)")),
                "{titles:?}"
            );
            assert!(!titles.iter().any(|name| name == "Plugins"), "{titles:?}");
            for name in ["Demo", "Lights"] {
                let item = item(widgets, name);
                let header = header(&item);
                assert!(header.has_css_class("plugin-off"), "{name} reads as off");
                assert_eq!(marks(&header), ["Off"], "{name}");
                assert!(warning_mark(&header).is_none(), "{name} needs nothing");
                let title = name_label(&header).unwrap();
                assert_eq!(title.ellipsize(), gtk::pango::EllipsizeMode::End);
                assert_eq!(
                    header.tooltip_text().as_deref(),
                    Some(format!("{name}\nShow or hide its actions and bindings").as_str())
                );
                accessible_name::assert_label(&header, &format!("{name}, off"));
                // While off, the body says so in one line; the full warning is in Details.
                assert_eq!(switch_state(&item), "Off");
                let shown = body_texts(&item);
                assert_eq!(
                    shown.iter().filter(|text| *text == TRUST_NOTE).count(),
                    1,
                    "{shown:?}"
                );
                assert!(
                    !shown.iter().any(|t| t == sdeck_plus_untrusted()),
                    "the long warning is a legend in the popover: {shown:?}"
                );
                let legends = popover_texts(&details(&item));
                assert!(
                    legends.iter().any(|t| t == sdeck_plus_untrusted()),
                    "{legends:?}"
                );
            }
            // Unreadable folders: one muted line, the reasons in its popover.
            let texts = texts(widgets);
            assert!(
                !texts
                    .iter()
                    .any(|t| t.starts_with("Plugin folder \"broken\"")),
                "no alert per skipped folder: {texts:?}"
            );
            let skipped = skipped_line(widgets).expect("a skipped-folders line");
            let caption: Vec<String> = {
                let mut labels = Vec::<Label>::new();
                outside_popovers(skipped.upcast_ref(), &mut labels);
                labels.iter().map(|l| l.text().to_string()).collect()
            };
            assert_eq!(caption, ["1 plugin folder skipped"]);
            assert_eq!(
                skipped.tooltip_text().as_deref(),
                Some("Show why it was skipped")
            );
            let reasons = popover_texts(&skipped);
            assert_eq!(reasons[0], "1 plugin folder skipped");
            assert!(reasons.contains(&"broken".to_owned()), "{reasons:?}");
            assert!(
                reasons
                    .iter()
                    .any(|t| t.starts_with("Invalid plugin manifest: ")),
                "{reasons:?}"
            );
            assert_eq!(
                reasons.last().map(String::as_str),
                Some(
                    format!(
                        "This folder is in {}. Fix its manifest, then press Update plugins.",
                        root.0.display()
                    )
                    .as_str()
                )
            );
            // The line follows the plugin items.
            let region = skipped.parent().expect("the plugin region");
            assert!(region.is_ancestor(&widgets.root));
            assert_eq!(region.last_child().as_ref(), Some(skipped.upcast_ref()));
            // Disabled actions are listed but dimmed, and nothing has been enabled or run.
            assert!(!row(widgets, "Send message").is_sensitive());
            assert!(hub.plugins().iter().all(|(_, enabled)| !enabled));
            assert!(!root.ran());
            // A plugin added later appears after an explicit rescan.
            let extra = root.0.join("extra");
            std::fs::create_dir_all(&extra).unwrap();
            std::fs::write(
                extra.join("manifest.json"),
                r#"{"id":"extra","version":"1","protocol_version":1,"name":"Extra","executable":"run","actions":[{"id":"a","name":"A","controls":["key"]}]}"#,
            )
            .unwrap();
            std::fs::write(extra.join("run"), "#!/bin/sh\n").unwrap();
            std::fs::set_permissions(extra.join("run"), std::fs::Permissions::from_mode(0o755))
                .unwrap();
            assert!(!headers(widgets)
                .iter()
                .any(|name| name.starts_with("Extra")));
            update_plugins(widgets).emit_clicked();
            assert!(headers(widgets)
                .iter()
                .any(|name| name.starts_with("Extra")));
            assert!(!root.ran());
        })
    });
}

/// The one rescan control, found by its tooltip.
fn update_plugins(widgets: &MonitorWidgets) -> Button {
    let found: Vec<Button> = all::<Button>(widgets)
        .into_iter()
        .filter(|b| b.tooltip_text().as_deref() == Some("Update plugins"))
        .collect();
    assert_eq!(found.len(), 1, "exactly one rescan control");
    found.into_iter().next().unwrap()
}

/// The one add control, found by its tooltip.
fn add_plugin(widgets: &MonitorWidgets) -> Button {
    let found: Vec<Button> = all::<Button>(widgets)
        .into_iter()
        .filter(|b| b.tooltip_text().as_deref() == Some("Add plugin…"))
        .collect();
    assert_eq!(found.len(), 1, "exactly one add control");
    found.into_iter().next().unwrap()
}

fn tool(widgets: &MonitorWidgets, name: &str) -> Button {
    all::<Button>(widgets)
        .into_iter()
        .find(|b| {
            b.tooltip_text()
                .is_some_and(|tip| tip.lines().next() == Some(name))
        })
        .unwrap_or_else(|| panic!("no {name} button"))
}

fn plugin_headings(widgets: &MonitorWidgets) -> Vec<Label> {
    all::<Label>(widgets)
        .into_iter()
        .filter(|label| label.has_css_class("plugin-heading"))
        .collect()
}

/// The library's own title row: the box that holds the "Action library" heading.
fn title_row(widgets: &MonitorWidgets) -> GtkBox {
    let toolbar = all::<GtkBox>(widgets)
        .into_iter()
        .find(|candidate| candidate.has_css_class("binding-toolbar"))
        .expect("the library's title row");
    toolbar
        .first_child()
        .and_downcast::<GtkBox>()
        .expect("the title row's box")
}

#[test]
fn the_add_and_rescan_controls_are_icons_at_the_right_end_of_the_binding_toolbar() {
    run_gtk_test(|| {
        catalog_fixture("plugin-rescan-toolbar", |widgets, _layers, _requests| {
            let rescan = update_plugins(widgets);
            assert!(rescan.label().is_none(), "icon only");
            let image = rescan.child().and_downcast::<gtk::Image>().expect("icon");
            assert_eq!(image.icon_name().as_deref(), Some("view-refresh-symbolic"));
            assert_eq!(rescan.tooltip_text().as_deref(), Some("Update plugins"));
            accessible_name::assert_label(&rescan, "Update plugins");
            assert!(rescan.is_focusable() && rescan.is_sensitive());
            assert!(
                all::<Button>(widgets)
                    .iter()
                    .all(|b| button_caption(b).as_deref() != Some("Rescan plugins")),
                "the old text button is gone"
            );
            let row = rescan.parent().expect("toolbar row");
            // odd/tasks/plugin-sidebar-style.md S9.2: the tools sit in the "Action library" title
            // row, which holds the title and the two icons and nothing else.
            let title = title_row(widgets);
            assert_eq!(
                Some(&row),
                Some(title.upcast_ref::<gtk::Widget>()),
                "the Update plugins icon is in the title row"
            );
            let title_texts: Vec<String> = within::<Label>(&title)
                .iter()
                .map(|label| label.text().to_string())
                .collect();
            assert_eq!(title_texts, ["Action library"]);
            // Undo, Test and Remove share the inspector action group; the plugin controls stay
            // in the side panel toolbar.
            let undo = tool(widgets, "Undo");
            let actions = undo.parent().expect("inspector action group");
            assert!(actions.has_css_class("inspector-actions"));
            assert_ne!(actions, row, "the plugin controls are not in that row");
            assert_eq!(
                tool(widgets, "Test action").parent().as_ref(),
                Some(&actions)
            );
            let remove = tool(widgets, "Remove binding");
            assert_eq!(remove.parent().as_ref(), Some(&actions));
            assert_eq!(row.last_child().as_ref(), Some(rescan.upcast_ref()));
            assert_eq!(rescan.halign(), gtk::Align::End);
            let add = add_plugin(widgets);
            assert!(add.label().is_none(), "icon only");
            let image = add.child().and_downcast::<gtk::Image>().expect("icon");
            assert_eq!(image.icon_name().as_deref(), Some("list-add-symbolic"));
            assert_eq!(add.tooltip_text().as_deref(), Some("Add plugin…"));
            accessible_name::assert_label(&add, "Add plugin");
            assert!(add.is_focusable() && add.is_sensitive());
            assert_eq!(add.parent().as_ref(), Some(&row), "same toolbar row");
            assert_eq!(
                add.next_sibling().as_ref(),
                Some(rescan.upcast_ref()),
                "add sits immediately before reload"
            );
            assert_eq!(
                within::<Button>(&title),
                [add.clone(), rescan.clone()],
                "the title row holds exactly the two icons"
            );
            let bounds = |b: &Button| b.compute_bounds(&widgets.root);
            let (add_box, rescan_box_now) = (bounds(&add).unwrap(), bounds(&rescan).unwrap());
            let gap = rescan_box_now.x() - (add_box.x() + add_box.width());
            assert!(
                (0.0..=8.5).contains(&gap),
                "the normal toolbar spacing between add and reload: {gap}"
            );
            assert_eq!(add.height(), rescan.height(), "add height");
            let rescan_box = bounds(&rescan).unwrap();
            for name in ["Undo", "Test action", "Remove binding"] {
                let other = tool(widgets, name);
                assert!(bounds(&other).unwrap().height() >= 34.0, "{name} hit area");
                assert!(rescan.height() > 0);
            }
            let rescan_box_end = rescan_box.x() + rescan_box.width();
            let row_box = row.compute_bounds(&widgets.root).unwrap();
            assert!(
                (row_box.x() + row_box.width() - rescan_box_end).abs() < 1.5,
                "flush with the right end"
            );
        })
    });
}

#[test]
fn the_toolbar_add_button_opens_one_dialog_and_the_hint_points_at_it() {
    run_gtk_test(|| {
        catalog_fixture("plugin-add-toolbar", |widgets, _layers, _requests| {
            let hub = &widgets.binding_ui.plugins;
            let hint = || {
                texts(widgets)
                    .into_iter()
                    .find(|text| text.starts_with("No plugins yet"))
                    .expect("empty-state hint")
            };
            assert_eq!(
                hint(),
                "No plugins yet. Use the Add plugin button in the toolbar to add one."
            );
            let add = add_plugin(widgets);
            assert!(plugin_add_ui::current(hub).is_none());
            add.emit_clicked();
            let dialog = plugin_add_ui::current(hub).expect("dialog opened");
            add.emit_clicked();
            let again = plugin_add_ui::current(hub).expect("still open");
            assert_eq!(dialog.window(), again.window(), "one instance at a time");
            assert!(
                dialog.window().transient_for().is_some(),
                "app is the parent"
            );
            let titled = gtk::Window::list_toplevels()
                .into_iter()
                .filter_map(|window| window.downcast::<gtk::Window>().ok())
                .filter(|w| w.is_visible() && w.title().as_deref() == Some("Add plugin"))
                .count();
            assert_eq!(titled, 1);
            dialog.window().close();
            // Reachable with a dial selected too, like reload.
            assert!(add_plugin(widgets).is_sensitive());
        })
    });
}

#[test]
fn the_plugin_heading_marks_where_plugins_begin_and_is_visible_without_plugins() {
    run_gtk_test(|| {
        catalog_fixture("plugin-heading", |widgets, _layers, _requests| {
            assert_eq!(plugin_headings(widgets).len(), 1, "always visible");
            let built_in = headers(widgets);
            let root = PluginRoot::new("heading");
            widgets.binding_ui.plugins.load(root.0.clone());
            let found = plugin_headings(widgets);
            assert_eq!(found.len(), 1);
            let heading = &found[0];
            assert_eq!(heading.text(), "Plugins");
            assert_eq!(heading.accessible_role(), gtk::AccessibleRole::Heading);
            let row = heading.parent().expect("heading row");
            assert_eq!(row.first_child().as_ref(), Some(heading.upcast_ref()));
            // A plain heading again (S9.2): the row shows only the label, no tool.
            assert_eq!(
                row.last_child().as_ref(),
                Some(heading.upcast_ref()),
                "the heading row shows only the label"
            );
            assert!(
                !all::<Button>(widgets)
                    .iter()
                    .any(|b| b.is_ancestor(&row) || b.parent().as_ref() == Some(&row)),
                "no button in the heading row"
            );
            // The heading's block comes first in the region, then the plugin items.
            let region = heading
                .parent()
                .and_then(|row| row.parent())
                .and_then(|bar| bar.parent())
                .expect("region");
            let position = |inner: &gtk::Widget| {
                let mut index = 0;
                let mut child = region.first_child();
                while let Some(current) = child {
                    if inner == &current || inner.is_ancestor(&current) {
                        return index;
                    }
                    index += 1;
                    child = current.next_sibling();
                }
                panic!("not in the plugin region");
            };
            let demo = header(&item(widgets, "Demo"));
            assert_eq!(position(heading.upcast_ref()), 0);
            assert!(position(demo.upcast_ref()) > 0, "plugin items follow it");
            let after = headers(widgets);
            assert!(after.starts_with(&built_in), "built-in order unchanged");
        })
    });
}

/// The tree-order index of `widget` among the widgets of the window.
fn tree_position(widgets: &MonitorWidgets, widget: &impl IsA<gtk::Widget>) -> usize {
    all::<gtk::Widget>(widgets)
        .iter()
        .position(|candidate| candidate == widget.upcast_ref())
        .expect("the widget is in the window")
}

fn catalog_search(widgets: &MonitorWidgets) -> gtk::SearchEntry {
    all::<gtk::SearchEntry>(widgets)
        .into_iter()
        .find(|search| search.placeholder_text().as_deref() == Some("Search actions"))
        .expect("the catalog search")
}

/// The Actions list: the box that holds the categories and the plugin region.
fn actions_list(widgets: &MonitorWidgets) -> GtkBox {
    all::<GtkBox>(widgets)
        .into_iter()
        .find(|candidate| candidate.has_css_class("catalog-list"))
        .expect("the Actions list")
}

#[test]
fn the_built_in_categories_come_first_and_the_plugins_group_follows_the_last_one() {
    run_gtk_test(|| {
        catalog_fixture("plugin-group-order", |widgets, _layers, _requests| {
            // odd/tasks/plugin-sidebar-style.md S9.1: the order is as it always was, and there
            // is no "Built-in" heading.
            let search = catalog_search(widgets);
            let plugins = plugin_headings(widgets).remove(0);
            assert_eq!(plugins.text(), "Plugins");
            assert!(
                !texts(widgets).iter().any(|text| text == "Built-in"),
                "no Built-in heading"
            );
            let hint = texts(widgets)
                .into_iter()
                .find(|text| text.starts_with("No plugins yet"))
                .expect("the empty-state hint");
            let hint = all::<Label>(widgets)
                .into_iter()
                .find(|label| label.text() == hint)
                .unwrap();
            let basic = header(&item(widgets, "Basic"));
            let obs = header(&item(widgets, "OBS"));
            // Under the search field: Basic ... OBS, then the Plugins heading and its hint.
            let order = [
                tree_position(widgets, &search),
                tree_position(widgets, &basic),
                tree_position(widgets, &obs),
                tree_position(widgets, &plugins),
                tree_position(widgets, &hint),
            ];
            assert!(order.windows(2).all(|pair| pair[0] < pair[1]), "{order:?}");
            // The list starts with the first category: nothing, no heading or divider, comes
            // before Basic's item, and nothing but the plugin region follows OBS.
            let list = actions_list(widgets);
            assert_eq!(
                list.first_child().as_ref(),
                Some(item(widgets, "Basic").upcast_ref::<gtk::Widget>()),
                "the list starts with Basic"
            );
            let first_plugin_part = plugins
                .parent()
                .and_then(|row| row.parent())
                .and_then(|bar| bar.parent())
                .expect("the plugin region");
            assert_eq!(
                first_plugin_part.parent().as_ref(),
                Some(list.upcast_ref::<gtk::Widget>())
            );
            assert_eq!(
                item(widgets, "OBS").next_sibling().as_ref(),
                Some(&first_plugin_part),
                "the plugin region follows the last built-in category"
            );

            // With plugins: their items come after OBS, under the Plugins heading.
            let root = PluginRoot::new("group-order");
            widgets.binding_ui.plugins.load(root.0.clone());
            assert_eq!(
                headers(widgets),
                [
                    "Basic",
                    "System",
                    "Multimedia",
                    "Organization",
                    "Device",
                    "OBS",
                    "Demo",
                    "Lights"
                ]
            );
            assert!(!texts(widgets).iter().any(|text| text == "Built-in"));
            let (demo, lights) = (
                header(&item(widgets, "Demo")),
                header(&item(widgets, "Lights")),
            );
            let order = [
                tree_position(widgets, &search),
                tree_position(widgets, &header(&item(widgets, "Basic"))),
                tree_position(widgets, &header(&item(widgets, "OBS"))),
                tree_position(widgets, &plugin_headings(widgets)[0]),
                tree_position(widgets, &demo),
                tree_position(widgets, &lights),
            ];
            assert!(order.windows(2).all(|pair| pair[0] < pair[1]), "{order:?}");
            // The built-in categories keep their look: same rows, Basic open by default.
            assert_eq!(
                header(&item(widgets, "Basic"))
                    .next_sibling()
                    .and_downcast::<gtk::Revealer>()
                    .map(|r| r.reveals_child()),
                Some(true)
            );
        })
    });
}

#[test]
fn searching_filters_plugin_and_built_in_items_and_keeps_the_plugins_heading_and_the_tools() {
    run_gtk_test(|| {
        catalog_fixture("plugin-search", |widgets, _layers, _requests| {
            let root = PluginRoot::new("search");
            widgets.binding_ui.plugins.load(root.0.clone());
            let search = catalog_search(widgets);
            let none = || {
                all::<Label>(widgets)
                    .into_iter()
                    .find(|label| label.text() == "No actions match your search.")
                    .expect("the no-match line")
            };
            let shown = |name: &str| item(widgets, name).is_visible();
            // Typing over existing text first clears it, which emits at once: go through empty.
            let search_for = |text: &str| {
                if !search.text().is_empty() {
                    set_search_text(&search, "");
                }
                set_search_text(&search, text);
            };
            assert!(!none().is_visible());
            assert!(shown("Basic") && shown("Demo") && shown("Lights"));

            // Only a plugin's action matches: its item shows, the other plugin and every
            // category are hidden.
            search_for("toggle lights");
            assert!(shown("Lights") && !shown("Demo"));
            assert!(row(widgets, "Toggle lights").is_visible());
            for name in [
                "Basic",
                "System",
                "Multimedia",
                "Organization",
                "Device",
                "OBS",
            ] {
                assert!(!shown(name), "{name}");
            }
            assert!(!none().is_visible());
            // The Plugins heading and the plugin tools stay while filtering.
            assert!(plugin_headings(widgets)[0].is_visible());
            assert!(add_plugin(widgets).is_visible() && update_plugins(widgets).is_visible());

            // A built-in action: the categories with a match show, both plugins are hidden.
            search_for("run command");
            assert!(shown("Basic") && !shown("Demo") && !shown("Lights"));
            assert!(row(widgets, "Run command").is_visible());

            // Both kinds match.
            search_for("s");
            assert!(shown("Demo") && shown("Basic"));

            // Nothing matches.
            search_for("no action is called like this");
            assert!(none().is_visible());

            // Clearing restores everything.
            set_search_text(&search, "");
            assert!(!none().is_visible());
            assert!(shown("Demo") && shown("Lights") && shown("Basic") && shown("OBS"));
        })
    });
}

fn sdeck_plus_untrusted() -> &'static str {
    crate::plugin_ui::UNTRUSTED_WARNING
}

#[test]
fn enabling_is_explicit_saved_and_never_runs_the_plugin() {
    run_gtk_test(|| {
        catalog_fixture("plugin-enable", |widgets, _layers, _requests| {
            let root = PluginRoot::new("enable");
            let hub = &widgets.binding_ui.plugins;
            hub.load(root.0.clone());
            // The switch leads the item's body, named for assistive technology.
            let demo = item(widgets, "Demo");
            let toggle = plugin_switch(&demo);
            assert!(!toggle.is_active());
            accessible_name::assert_label(&toggle, "Enable Demo");
            assert_eq!(
                toggle.tooltip_text().as_deref(),
                Some("Off: nothing of it runs. Click to turn it on.")
            );
            assert!(!root.0.join("plugins.json").exists(), "nothing enabled yet");
            toggle.set_active(true);
            assert_eq!(hub.manifest("demo").map(|(_, enabled)| enabled), Some(true));
            assert_eq!(
                hub.manifest("lights").map(|(_, enabled)| enabled),
                Some(false)
            );
            let state = std::fs::read_to_string(root.0.join("plugins.json")).unwrap();
            assert!(
                state.contains("demo") && !state.contains("lights"),
                "{state}"
            );
            assert!(headers(widgets).contains(&"Demo".to_owned()));
            assert!(row(widgets, "Send message").is_sensitive());
            // On: no Off mark, no trust note, "On" beside the switch.
            let demo = item(widgets, "Demo");
            assert!(marks(&header(&demo)).is_empty());
            assert!(!header(&demo).has_css_class("plugin-off"));
            accessible_name::assert_label(&header(&demo), "Demo");
            assert_eq!(switch_state(&demo), "On");
            assert!(!body_texts(&demo).iter().any(|text| text == TRUST_NOTE));
            let toggle = plugin_switch(&demo);
            assert!(toggle.is_active());
            assert_eq!(
                toggle.tooltip_text().as_deref(),
                Some("On: its actions can run. Click to turn it off.")
            );
            toggle.set_active(false);
            assert_eq!(
                hub.manifest("demo").map(|(_, enabled)| enabled),
                Some(false)
            );
            assert_eq!(marks(&header(&item(widgets, "Demo"))), ["Off"]);
            assert!(!row(widgets, "Send message").is_sensitive());
            assert!(!root.ran());
        })
    });
}

#[test]
fn an_invalid_enabled_state_is_reported_accessibly_and_blocks_enabling() {
    run_gtk_test(|| {
        catalog_fixture("plugin-state", |widgets, _layers, _requests| {
            let root = PluginRoot::new("state");
            std::fs::write(root.0.join("plugins.json"), "{broken").unwrap();
            widgets.binding_ui.plugins.load(root.0.clone());
            let alerts: Vec<Label> = all::<Label>(widgets)
                .into_iter()
                .filter(|label| label.accessible_role() == gtk::AccessibleRole::Alert)
                .collect();
            assert!(
                alerts
                    .iter()
                    .any(|label| label.text().contains("plugins.json")),
                "state error must be an alert"
            );
            enable(widgets, "Demo");
            assert!(widgets
                .binding_ui
                .status
                .text()
                .contains("invalid plugin state"));
            // The refused switch shows the plugin off again.
            assert!(!plugin_switch(&item(widgets, "Demo")).is_active());
            assert_eq!(
                std::fs::read(root.0.join("plugins.json")).unwrap(),
                b"{broken"
            );
            // Built-in actions are unaffected.
            assert!(row(widgets, "Play / pause").is_sensitive());
        })
    });
}

#[test]
fn loading_or_enabling_a_plugin_leaves_an_idle_editor_clean_but_a_chosen_plugin_value_counts() {
    run_gtk_test(|| {
        catalog_fixture("plugin-idle-clean", |widgets, layers, _requests| {
            let ui = &widgets.binding_ui;
            ui.mark_clean();
            let root = PluginRoot::new("idle-clean");
            ui.plugins.load(root.0.clone());
            enable(widgets, "Demo");
            // The information selector now lists the enabled plugin, but nobody chose it.
            assert!(
                !ui.is_dirty(),
                "a plugin list change is not an unsaved edit while no information is shown"
            );
            // Choosing plugin information is an edit.
            ui.info_toggle.set_active(true);
            ui.mark_clean();
            ui.info_kind.set_selected(1);
            assert!(ui.is_dirty(), "choosing plugin information is an edit");
            // The plugin offers no display value yet, so nothing of it is saved; going back to
            // the built-in information is what the key holds.
            ui.info_kind.set_selected(0);
            assert!(!ui.is_dirty(), "back to what is saved");
            assert_eq!(
                layers.borrow().info_source("Base", &Trigger::KeyPress(1)),
                Some(sdeck_plus::info::InfoSource::ALL[0])
            );
        })
    });
}

#[test]
fn assigning_a_plugin_action_shows_a_generic_form_and_saving_never_runs_it() {
    run_gtk_test(|| {
        catalog_fixture("plugin-assign", |widgets, layers, requests| {
            let root = PluginRoot::new("assign");
            let ui = &widgets.binding_ui;
            ui.plugins.load(root.0.clone());
            enable(widgets, "Demo");
            while requests.try_recv().is_ok() {}
            assert!(
                catalog_drop(widgets, "Send message", 1),
                "{}",
                ui.status.text()
            );
            assert_eq!(ui.action_kind(), ActionKind::Plugin);
            assert!(ui.plugin_editor.is_visible());
            assert!(!ui.feature_editor.root.is_visible());
            assert_eq!(ui.plugin_editor.field_count(), 3);
            assert_eq!(ui.plugin_editor.integer_range("level"), Some((0.0, 255.0)));
            // The draft is not saved or run until the user saves.
            assert_eq!(
                layers.borrow().binding("Base", &Trigger::KeyPress(2)),
                Some(Action::Command("original".into()))
            );
            assert!(requests.try_recv().is_err());
            let missing = ui.binding_from_widgets(layers).unwrap_err();
            assert!(missing.contains("channel"), "{missing}");
            ui.plugin_editor.set_text("channel", "general");
            save_binding(widgets);
            let mut saved = false;
            while let Ok(command) = requests.try_recv() {
                match command {
                    LayerCommand::SaveBinding(..) => saved = true,
                    LayerCommand::Execute { .. } => panic!("saving must not execute"),
                    _ => {}
                }
            }
            assert!(saved);
            let Some(Action::Feature(FeatureAction::Plugin(binding))) =
                layers.borrow().binding("Base", &Trigger::KeyPress(2))
            else {
                panic!("a plugin binding is stored");
            };
            assert_eq!(binding.plugin_id, "demo");
            assert_eq!(binding.settings["channel"], "general");
            assert_eq!(binding.settings["level"], 10);
            assert!(!root.ran());
        })
    });
}

#[test]
fn actions_are_filtered_by_the_selected_control() {
    run_gtk_test(|| {
        catalog_fixture("plugin-filter", |widgets, _layers, _requests| {
            let root = PluginRoot::new("filter");
            let ui = &widgets.binding_ui;
            ui.plugins.load(root.0.clone());
            enable(widgets, "Demo");
            enable(widgets, "Lights");
            assert!(row(widgets, "Toggle lights").is_sensitive());
            ui.select_control(ControlKind::Encoder, Some(1), true)
                .unwrap();
            ui.update_action_visibility();
            // Dial press fits Send message; Toggle lights is key-only.
            assert!(!row(widgets, "Toggle lights").is_sensitive());
            ui.action_picker.set_selected(plugin_ui::PLUGIN_PICKER);
            ui.update_action_visibility();
            assert_eq!(ui.plugin_editor.action_labels(), ["Send message"]);
            ui.event_picker.set_selected(1);
            ui.update_action_visibility();
            assert!(
                ui.plugin_editor.action_labels().is_empty(),
                "dial turn fits neither"
            );
            assert!(ui.plugin_editor.binding().is_err());
            ui.select_control(ControlKind::Button, Some(1), true)
                .unwrap();
            ui.update_action_visibility();
            assert!(row(widgets, "Toggle lights").is_sensitive());
            assert_eq!(ui.plugin_editor.action_labels().len(), 1);
        })
    });
}

#[test]
fn a_binding_for_a_missing_plugin_is_kept_verbatim_through_edit_and_save() {
    run_gtk_test(|| {
        catalog_fixture("plugin-missing", |widgets, layers, _requests| {
            let ui = &widgets.binding_ui;
            let root = PluginRoot::new("missing");
            ui.plugins.load(root.0.clone());
            let ghost = Action::Feature(FeatureAction::Plugin(PluginBinding::new(
                "ghost",
                "wave",
                serde_json::json!({"who": "everyone"})
                    .as_object()
                    .cloned()
                    .unwrap(),
            )));
            layers
                .borrow_mut()
                .bind("Base", Trigger::KeyPress(3), ghost.clone())
                .unwrap();
            ui.select_control(ControlKind::Button, Some(3), true)
                .unwrap();
            ui.load_selected_binding(layers);
            assert_eq!(ui.action_kind(), ActionKind::Plugin);
            assert!(
                ui.plugin_editor.notice().contains("not installed"),
                "{}",
                ui.plugin_editor.notice()
            );
            assert!(!ui.is_dirty());
            assert_eq!(ui.binding_from_widgets(layers).unwrap().2, ghost);
            // Another option of the key saves it again, with the binding kept as it was.
            ui.return_toggle.set_active(true);
            save_binding(widgets);
            let store = layers.borrow();
            assert!(store.page_return("Base", &Trigger::KeyPress(3)).is_some());
            assert_eq!(store.binding("Base", &Trigger::KeyPress(3)), Some(ghost));
        })
    });
}

#[test]
fn plugin_actions_run_on_the_plugin_worker_and_never_the_layer_worker() {
    run_gtk_test(|| {
        catalog_fixture("plugin-run", |widgets, _layers, requests| {
            let root = PluginRoot::new("run");
            let ui = &widgets.binding_ui;
            let runtime = &widgets.feature_runtime;
            ui.plugins.load(root.0.clone());
            let action = Action::Feature(FeatureAction::Plugin(PluginBinding::new(
                "demo",
                "send",
                serde_json::json!({"channel": "general"})
                    .as_object()
                    .cloned()
                    .unwrap(),
            )));
            runtime.execute("key".into(), action.clone());
            assert_eq!(runtime.status.text(), "Plugin actions are unavailable.");
            let (events, results) = mpsc::channel();
            let mut worker = runtime
                .start_plugins(&events)
                .unwrap()
                .expect("a loaded root has a worker");
            ui.plugins.set_enabled("demo", true).unwrap();
            while requests.try_recv().is_ok() {}
            runtime.execute("key".into(), action);
            assert!(
                runtime.status.text().contains("queued"),
                "{}",
                runtime.status.text()
            );
            while let Ok(command) = requests.try_recv() {
                assert!(
                    !matches!(command, LayerCommand::Execute { .. }),
                    "plugins must not use the layer worker"
                );
            }
            // The fixture prints no protocol response, so the worker reports a failure.
            let MonitorEvent::LayerError(message) = results
                .recv_timeout(Duration::from_secs(10))
                .expect("a plugin result")
            else {
                panic!("a failed plugin is reported as a layer error");
            };
            assert!(
                message.contains("demo/send") && message.contains("request"),
                "{message}"
            );
            assert!(worker.shutdown());
        })
    });
}

fn demo_binding(level: u64) -> PluginBinding {
    PluginBinding::new(
        "demo",
        "send",
        serde_json::json!({"channel": "general", "level": level, "loud": false})
            .as_object()
            .cloned()
            .unwrap(),
    )
}

#[test]
fn a_saved_binding_whose_plugin_disappears_on_rescan_is_kept_until_another_action_is_chosen() {
    run_gtk_test(|| {
        catalog_fixture("plugin-rescan-gone", |widgets, _layers, _requests| {
            let root = PluginRoot::new("rescan-gone");
            let ui = &widgets.binding_ui;
            ui.plugins.load(root.0.clone());
            let saved = demo_binding(42);
            ui.plugin_editor.populate(&saved);
            assert_eq!(ui.plugin_editor.binding().unwrap(), saved);
            std::fs::remove_dir_all(root.0.join("demo")).unwrap();
            ui.plugins.rescan();
            assert_eq!(ui.plugin_editor.binding().unwrap(), saved);
            assert!(ui.plugin_editor.snapshot().starts_with("kept:demo/send"));
            assert!(
                ui.plugin_editor.notice().contains("not installed"),
                "{}",
                ui.plugin_editor.notice()
            );
            ui.plugin_editor.select("lights", "toggle");
            let chosen = ui.plugin_editor.binding().unwrap();
            assert_eq!(
                (chosen.plugin_id.as_str(), chosen.action_id.as_str()),
                ("lights", "toggle")
            );
        })
    });
}

#[test]
fn a_saved_binding_whose_action_or_settings_stop_fitting_on_rescan_is_kept_verbatim() {
    run_gtk_test(|| {
        catalog_fixture("plugin-rescan-changed", |widgets, _layers, _requests| {
            let root = PluginRoot::new("rescan-changed");
            let ui = &widgets.binding_ui;
            ui.plugins.load(root.0.clone());
            let saved = demo_binding(200);
            ui.plugin_editor.populate(&saved);
            assert_eq!(ui.plugin_editor.binding().unwrap(), saved);
            let manifest = root.0.join("demo/manifest.json");
            let original = std::fs::read_to_string(&manifest).unwrap();
            std::fs::write(&manifest, original.replace("\"max\":255", "\"max\":50")).unwrap();
            ui.plugins.rescan();
            assert_eq!(ui.plugin_editor.binding().unwrap(), saved);
            assert!(ui.plugin_editor.snapshot().starts_with("kept:demo/send"));
            assert!(!ui.plugin_editor.notice().is_empty());
            // The action disappears entirely while another one stays installed.
            std::fs::write(
                &manifest,
                original.replace("\"id\":\"send\"", "\"id\":\"other\""),
            )
            .unwrap();
            ui.plugins.rescan();
            assert_eq!(ui.plugin_editor.binding().unwrap(), saved);
            assert!(!ui.plugin_editor.notice().is_empty());
        })
    });
}

#[test]
fn a_rescan_keeps_the_users_edits_while_the_saved_binding_is_still_available() {
    run_gtk_test(|| {
        catalog_fixture("plugin-rescan-valid", |widgets, _layers, _requests| {
            let root = PluginRoot::new("rescan-valid");
            let ui = &widgets.binding_ui;
            ui.plugins.load(root.0.clone());
            ui.plugin_editor.populate(&demo_binding(42));
            ui.plugin_editor.set_text("channel", "edited");
            ui.plugins.rescan();
            let binding = ui.plugin_editor.binding().unwrap();
            assert_eq!(binding.settings["channel"], "edited");
            assert_eq!(binding.settings["level"], 42);
            assert!(!ui.plugin_editor.snapshot().starts_with("kept:"));
        })
    });
}

/// Rewrites the `demo` plugin's manifest so it declares `requirements`.
fn declare(root: &PluginRoot, requirements: &str) {
    let path = root.0.join("demo/manifest.json");
    let text = std::fs::read_to_string(&path).unwrap();
    let text = match text.find(",\"requirements\"") {
        Some(at) => format!("{}}}", &text[..at]),
        None => text,
    };
    let text = text.trim_end().trim_end_matches('}').to_owned();
    std::fs::write(path, format!("{text},\"requirements\":{requirements}}}")).unwrap();
}

/// The tooltip of Demo's header warning mark, if it has one.
fn demo_warning(widgets: &MonitorWidgets) -> Option<String> {
    warning_mark(&header(&item(widgets, "Demo")))
        .map(|mark| mark.tooltip_text().unwrap_or_default().to_string())
}

#[test]
fn a_plugin_without_requirements_shows_no_requirements_and_no_warning() {
    run_gtk_test(|| {
        catalog_fixture("plugin-no-requires", |widgets, _layers, _requests| {
            let root = PluginRoot::new("no-requires");
            widgets.binding_ui.plugins.load(root.0.clone());
            assert!(demo_warning(widgets).is_none());
            let demo = item(widgets, "Demo");
            let details = details(&demo);
            assert!(!details.has_css_class("plugin-warning"));
            accessible_name::assert_label(&details, "Details of Demo");
            let legends = popover_texts(&details);
            assert!(!legends.iter().any(|text| text == "Requirements"));
            assert!(requirement_rows(&details).is_empty());
            // Name, safety, version, id and folder.
            assert_eq!(legends[0], "Demo");
            for (key, value) in [
                ("Version", "1.0.0".to_owned()),
                ("ID", "demo".to_owned()),
                ("Folder", root.0.join("demo").display().to_string()),
            ] {
                let at = legends
                    .iter()
                    .position(|text| text == key)
                    .unwrap_or_else(|| panic!("{key} in {legends:?}"));
                assert_eq!(legends[at + 1], value, "{key}");
            }
            assert!(legends.iter().any(|t| t == sdeck_plus_untrusted()));
        })
    });
}

#[test]
fn the_details_list_requirements_and_the_header_flags_a_missing_required_command() {
    run_gtk_test(|| {
        catalog_fixture("plugin-requires", |widgets, _layers, _requests| {
            let root = PluginRoot::new("requires");
            declare(
                &root,
                r#"[{"kind":"command","name":"sdeck-absent-tool","version":">= 3.9","description":"Does the work"},
                    {"kind":"command","name":"sdeck-absent-extra","optional":true},
                    {"kind":"command","name":"sh"},
                    {"kind":"service","name":"bluetooth"},
                    {"kind":"file","name":"token","optional":true}]"#,
            );
            let hub = &widgets.binding_ui.plugins;
            hub.load(root.0.clone());
            // The header carries a warning mark whose tooltip names the missing command.
            assert_eq!(
                demo_warning(widgets).as_deref(),
                Some("Missing command: sdeck-absent-tool >= 3.9. Open Details to see the requirements.")
            );
            let demo = item(widgets, "Demo");
            accessible_name::assert_label(
                &header(&demo),
                "Demo, off, a required command is missing",
            );
            assert!(warning_mark(&header(&item(widgets, "Lights"))).is_none());
            // The requirements are a legend of the Details popover, not of the library.
            let shown = body_texts(&demo);
            assert!(
                !shown.iter().any(|text| text.contains("sdeck-absent")),
                "{shown:?}"
            );
            let details = details(&demo);
            assert!(details.has_css_class("plugin-warning"));
            accessible_name::assert_label(
                &details,
                "Details of Demo, a required command is missing",
            );
            let legends = popover_texts(&details);
            assert_eq!(legends.iter().filter(|t| *t == "Requirements").count(), 1);
            let expected = |texts: &[&str], tip: Option<&str>| {
                (
                    texts
                        .iter()
                        .map(|text| (*text).to_owned())
                        .collect::<Vec<_>>(),
                    tip.map(str::to_owned),
                )
            };
            assert_eq!(
                requirement_rows(&details),
                [
                    expected(
                        &[
                            "sdeck-absent-tool >= 3.9",
                            "Missing",
                            "Command",
                            "Not found on PATH. Install it, then press Update plugins."
                        ],
                        Some("Does the work")
                    ),
                    expected(
                        &[
                            "sdeck-absent-extra",
                            "Optional, not found",
                            "Command \u{b7} optional"
                        ],
                        None
                    ),
                    expected(&["sh", "Found", "Command"], None),
                    expected(&["bluetooth", "Not checked", "Service"], None),
                    expected(&["token", "Not checked", "File \u{b7} optional"], None),
                ]
            );
            // Missing requirements block neither enabling nor assigning.
            enable(widgets, "Demo");
            assert!(hub
                .plugins()
                .iter()
                .any(|(m, enabled)| m.id == "demo" && *enabled));
            assert!(row(widgets, "Send message").is_sensitive());
            assert!(demo_warning(widgets).is_some(), "still flagged while on");
            assert!(!root.ran());
        })
    });
}

#[test]
fn the_requirements_are_rechecked_on_every_rescan_and_run_nothing() {
    run_gtk_test(|| {
        catalog_fixture("plugin-requires-rescan", |widgets, _layers, _requests| {
            let root = PluginRoot::new("requires-rescan");
            declare(&root, r#"[{"kind":"command","name":"sdeck-absent-tool"}]"#);
            widgets.binding_ui.plugins.load(root.0.clone());
            assert_eq!(
                demo_warning(widgets).as_deref(),
                Some("Missing command: sdeck-absent-tool. Open Details to see the requirements.")
            );
            declare(&root, r#"[{"kind":"command","name":"sh"}]"#);
            update_plugins(widgets).emit_clicked();
            assert!(demo_warning(widgets).is_none());
            let found = details(&item(widgets, "Demo"));
            assert_eq!(
                requirement_rows(&found),
                [(
                    vec!["sh".to_owned(), "Found".to_owned(), "Command".to_owned()],
                    None
                )]
            );
            declare(
                &root,
                r#"[{"kind":"command","name":"sdeck-absent-other"},{"kind":"command","name":"sdeck-absent-more"}]"#,
            );
            update_plugins(widgets).emit_clicked();
            assert_eq!(
                demo_warning(widgets).as_deref(),
                Some("Missing commands: sdeck-absent-other, sdeck-absent-more. Open Details to see the requirements.")
            );
            declare(&root, "[]");
            update_plugins(widgets).emit_clicked();
            assert!(demo_warning(widgets).is_none());
            let emptied = details(&item(widgets, "Demo"));
            assert!(!popover_texts(&emptied)
                .iter()
                .any(|text| text == "Requirements"));
            assert!(!root.ran());
        })
    });
}

#[test]
fn a_preset_applied_from_the_sidebar_creates_its_page_through_the_session() {
    run_gtk_test(|| {
        catalog_fixture("plugin-preset", |widgets, layers, requests| {
            let root = PluginRoot::new("preset");
            // Demo gains a keys-only preset.
            let path = root.0.join("demo/manifest.json");
            let mut manifest: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            manifest["presets"] = serde_json::json!([{
                "id": "desk", "name": "Desk", "description": "Two channels",
                "keys": [
                    {"key": 1, "action": "send", "settings": {"channel": "general"}},
                    {"key": 2, "action": "send", "settings": {"channel": "random"}}
                ]
            }]);
            std::fs::write(&path, manifest.to_string()).unwrap();
            let hub = &widgets.binding_ui.plugins;
            hub.load(root.0.clone());
            enable(widgets, "Demo");
            let keys_before: Vec<String> = layers.borrow().layers().keys().cloned().collect();
            let base_before = layers.borrow().layers()["Base"].bindings.clone();
            while requests.try_recv().is_ok() {}
            let apply = titled::<Button>(&item(widgets, "Demo"), crate::plugin_ui::presets::APPLY)
                .expect("Demo's item lists its preset with Apply");
            assert!(apply.is_sensitive());
            accessible_name::assert_label(&apply, "Apply preset Desk");

            apply.emit_clicked();
            let dialog = hub
                .preset_confirmation_for_test()
                .expect("Apply asks first");
            assert!(dialog
                .secondary_text()
                .is_some_and(|text| text.contains("\u{201c}Desk\u{201d}")));
            assert_eq!(
                layers.borrow().layers().keys().cloned().collect::<Vec<_>>(),
                keys_before,
                "nothing changes before the confirmation"
            );
            assert!(requests.try_recv().is_err(), "nothing is saved before it");
            dialog.response(gtk::ResponseType::Accept);

            let store = layers.borrow().clone();
            let page = store.active().to_owned();
            assert!(!keys_before.contains(&page), "a new page is shown");
            assert_eq!(store.layers()["Base"].bindings, base_before);
            match store.binding(&page, &Trigger::KeyPress(1)) {
                Some(Action::Feature(FeatureAction::Plugin(binding))) => {
                    assert_eq!(
                        (binding.plugin_id.as_str(), binding.action_id.as_str()),
                        ("demo", "send")
                    );
                    assert_eq!(binding.settings["channel"], "general");
                }
                other => panic!("key 1 holds {other:?}"),
            }
            let organization = widgets.feature_runtime.organization_snapshot();
            let view = organization.current(&store);
            assert_eq!(
                (view.profile.as_str(), view.page_name.as_str()),
                ("Base", "Desk")
            );
            let (saved, metadata) = requests
                .try_iter()
                .find_map(|command| match command {
                    LayerCommand::Persist(store, Some(metadata)) => Some((store, metadata)),
                    _ => None,
                })
                .expect("the session saves the new page with its organization");
            assert!(saved.layers().contains_key(&page));
            assert_eq!(metadata.profile_for_key(&page), "Base");
            assert!(!root.ran());
        })
    });
}

/// The kind of each part of an open plugin item's body, in order: the control row, a note, a
/// group label, an action row or a binding row.
fn body_parts(item: &GtkBox) -> Vec<String> {
    let mut boxes = Vec::<gtk::Widget>::new();
    outside_popovers(item.upcast_ref(), &mut boxes);
    boxes
        .iter()
        .filter_map(|widget| {
            let text = || {
                widget
                    .downcast_ref::<Label>()
                    .map(|label| label.text().to_string())
                    .unwrap_or_default()
            };
            if widget.has_css_class("plugin-controls") {
                Some("controls".to_owned())
            } else if widget.has_css_class("plugin-note") {
                Some(format!("note {}", text()))
            } else if widget.has_css_class("plugin-group") {
                Some(format!("group {}", text()))
            } else if widget.has_css_class("catalog-action") {
                Some("action".to_owned())
            } else if widget.has_css_class("plugin-preset") {
                Some("binding".to_owned())
            } else {
                None
            }
        })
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

#[test]
fn an_open_plugin_item_shows_its_controls_then_actions_then_bindings() {
    run_gtk_test(|| {
        catalog_fixture("plugin-item-groups", |widgets, _layers, _requests| {
            let root = PluginRoot::new("groups");
            let path = root.0.join("demo/manifest.json");
            let mut manifest: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            manifest["presets"] = serde_json::json!([{
                "id": "desk", "name": "Desk", "description": "Two channels",
                "keys": [{"key": 1, "action": "send", "settings": {"channel": "general"}}]
            }]);
            std::fs::write(&path, manifest.to_string()).unwrap();
            let hub = &widgets.binding_ui.plugins;
            hub.load(root.0.clone());
            // Off: the control row, the trust note, then its actions and its bindings, dimmed
            // (Apply is off until the plugin is on).
            let demo = item(widgets, "Demo");
            assert_eq!(
                body_parts(&demo),
                [
                    "controls",
                    "note Only enable plugins you trust.",
                    "group Actions",
                    "action",
                    "group Bindings",
                    "binding"
                ]
            );
            let off_apply = titled::<Button>(&demo, "Apply\u{2026}");
            assert!(
                off_apply.is_none(),
                "the disabled Apply has its own tooltip"
            );
            let off_apply = within::<Button>(&demo)
                .into_iter()
                .find(|button| button.has_css_class("plugin-apply"))
                .expect("an Apply button while off");
            assert!(!off_apply.is_sensitive());
            assert_eq!(
                off_apply.tooltip_text().as_deref(),
                Some("Enable the plugin to apply.")
            );
            enable(widgets, "Demo");
            let demo = item(widgets, "Demo");
            assert_eq!(
                body_parts(&demo),
                [
                    "controls",
                    "group Actions",
                    "action",
                    "group Bindings",
                    "binding"
                ]
            );
            // The body is indented under the header.
            let body = header(&demo)
                .next_sibling()
                .and_downcast::<gtk::Revealer>()
                .and_then(|revealer| revealer.child())
                .expect("the item's body");
            assert!(body.has_css_class("plugin-body"));
            // The control row: the switch, its state, then Details.
            let controls = within::<GtkBox>(&demo)
                .into_iter()
                .find(|row| row.has_css_class("plugin-controls"))
                .unwrap();
            assert_eq!(
                plugin_switch(&demo).parent().as_ref(),
                Some(controls.upcast_ref())
            );
            assert!(details(&demo).is_ancestor(&controls));
            // This window has no removal host (no session can remove plugins): no trash.
            let mut kinds = Vec::new();
            let mut child = controls.first_child();
            while let Some(widget) = child {
                kinds.push(widget.type_().name().to_owned());
                child = widget.next_sibling();
            }
            assert_eq!(kinds, ["GtkSwitch", "GtkLabel", "GtkMenuButton"]);
            // Actions keep their drag source; a binding row has none and an Apply button.
            assert!(has_drag_source(row(widgets, "Send message").upcast_ref()));
            let binding = within::<GtkBox>(&demo)
                .into_iter()
                .find(|row| row.has_css_class("plugin-preset"))
                .unwrap();
            let mut parts = Vec::<gtk::Widget>::new();
            descendants(binding.upcast_ref(), &mut parts);
            assert!(
                !parts.iter().any(has_drag_source),
                "bindings are not dragged"
            );
            let apply = titled::<Button>(&demo, crate::plugin_ui::presets::APPLY).unwrap();
            assert!(apply.is_ancestor(&binding));
            assert!(apply.label().is_none(), "an icon button");
            assert_eq!(
                apply.tooltip_text().as_deref(),
                Some("Apply\u{2026}\nCreates new pages with these bindings. You confirm first.")
            );
            // The name opens its description in a popover.
            let name = within::<gtk::MenuButton>(&binding)
                .into_iter()
                .next()
                .expect("the binding's name opens a popover");
            accessible_name::assert_label(&name, "Desk");
            let legend = popover_texts(&name);
            assert_eq!(legend[0], "Desk");
            assert!(legend.contains(&"Two channels".to_owned()), "{legend:?}");
            assert!(!body_texts(&demo).iter().any(|t| t == "Two channels"));
            // Opening and closing the item is the header's job, as for a category.
            let revealer = header(&demo)
                .next_sibling()
                .and_downcast::<gtk::Revealer>()
                .unwrap();
            let open = revealer.reveals_child();
            header(&demo).emit_clicked();
            assert_eq!(revealer.reveals_child(), !open);
            assert!(!root.ran());
        })
    });
}

/// odd/tasks/plugin-remove.md S7: hubs given the app's slot (one per model's session) take one
/// add/remove slot, and a refused request learns what holds it. No display is needed.
#[test]
fn hubs_given_the_apps_slot_install_replace_and_remove_one_at_a_time() {
    use crate::plugin_ui::{PluginHub, PluginSlot, SlotWork};
    let (plus, classic, alone) = (
        PluginHub::default(),
        PluginHub::default(),
        PluginHub::default(),
    );
    let slot = PluginSlot::default();
    plus.share_slot(&slot);
    classic.share_slot(&slot);

    let removal = plus.try_begin(SlotWork::Removal).expect("free");
    assert_eq!(
        classic.try_begin(SlotWork::Install).err(),
        Some(SlotWork::Removal)
    );
    assert_eq!(
        plus.try_begin(SlotWork::Removal).err(),
        Some(SlotWork::Removal)
    );
    assert!(
        alone.try_begin_install().is_some(),
        "a hub without the app's slot keeps its own"
    );
    drop(removal);

    let install = classic.try_begin(SlotWork::Install).expect("free");
    assert_eq!(
        plus.try_begin(SlotWork::Removal).err(),
        Some(SlotWork::Install)
    );
    drop(install);
    assert!(plus.try_begin_install().is_some(), "free again");
}

// The Action library in the real window, over a person's four plugins
// (odd/tasks/plugin-sidebar-style.md S9).

/// The four plugins of one person's library, in the order the library lists them (by id): the
/// id, the name, how many actions it offers, whether it is enabled and whether it has presets.
const LIBRARY: [(&str, &str, usize, bool, bool); 4] = [
    ("discord", "Discord", 3, true, false),
    ("intellij", "IntelliJ IDEA", 22, true, false),
    ("mergbw", "MeRGBW Hexagon Light", 17, true, false),
    ("tiktok-studio-web", "TikTok Studio (web)", 7, false, true),
];

/// Writes a plugin of `actions` key actions (and two key presets when `presets`) under `root`.
fn write_library_plugin(
    root: &std::path::Path,
    id: &str,
    name: &str,
    actions: usize,
    presets: bool,
) {
    let dir = root.join(id);
    std::fs::create_dir_all(&dir).unwrap();
    let actions: Vec<_> = (1..=actions)
        .map(|n| {
            serde_json::json!({
                "id": format!("action-{n}"), "name": format!("{name} action {n}"),
                "controls": ["key"], "settings": []
            })
        })
        .collect();
    let mut manifest = serde_json::json!({
        "id": id, "version": "1.0.0", "protocol_version": 1, "name": name,
        "executable": "run", "actions": actions
    });
    if presets {
        manifest["presets"] = serde_json::json!([
            {"id": "desk", "name": "Desk", "description": "Two keys",
             "keys": [{"key": 1, "action": "action-1"}, {"key": 2, "action": "action-2"}]},
            {"id": "solo", "name": "Solo", "keys": [{"key": 1, "action": "action-1"}]}
        ]);
    }
    std::fs::write(dir.join("manifest.json"), manifest.to_string()).unwrap();
    std::fs::write(dir.join("run"), "#!/bin/sh\ntouch ran.marker\n").unwrap();
    std::fs::set_permissions(dir.join("run"), std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// The real window at its default size over [`LIBRARY`] in a scratch folder; `None` without a
/// display.
fn library_window(tag: &str) -> Option<Harness> {
    let harness = start(tag, |roots| {
        let plugins = roots.data_dir.join("plugins");
        for (id, name, actions, _, presets) in LIBRARY {
            write_library_plugin(&plugins, id, name, actions, presets);
        }
        let mut registry = PluginRegistry::open(&plugins);
        for (id, _, _, enabled, _) in LIBRARY {
            if enabled {
                registry.set_enabled(id, true).unwrap();
            }
        }
    })?;
    harness
        .session
        .runtime()
        .binding_ui()
        .plugins
        .load(harness.roots.data_dir.join("plugins"));
    wait_for_frame(&harness.window);
    assert_eq!(
        (harness.window.width(), harness.window.height()),
        (DEFAULT_WIDTH, DEFAULT_HEIGHT),
        "the default window size (run under a screen of at least 1920x1080)"
    );
    Some(harness)
}

/// The library's own scroller (not the panel's).
fn library_scroll(harness: &Harness) -> gtk::ScrolledWindow {
    descendants_of::<GtkBox>(harness.window.upcast_ref())
        .into_iter()
        .find(|list| list.has_css_class("catalog-list"))
        .and_then(|list| list.ancestor(gtk::ScrolledWindow::static_type()))
        .and_downcast::<gtk::ScrolledWindow>()
        .expect("the library's scroller")
}

/// The section (`catalog-section`) whose header shows `name`: a plugin's or a category's.
fn library_item(harness: &Harness, name: &str) -> GtkBox {
    descendants_of::<Button>(harness.window.upcast_ref())
        .into_iter()
        .filter(|button| button.has_css_class("catalog-category"))
        .find(|header| name_label(header).is_some_and(|label| label.text() == name))
        .and_then(|header| section_of(&header))
        .unwrap_or_else(|| panic!("no library item {name}"))
}

/// The first thing of an open item's body: a plugin's control row or a category's first action.
fn body_start(item: &GtkBox) -> gtk::Widget {
    within::<gtk::Widget>(item)
        .into_iter()
        .find(|widget| {
            widget.has_css_class("plugin-controls") || widget.has_css_class("catalog-action")
        })
        .expect("a body start")
}

/// Where `widget` lies against the library's viewport, in window coordinates: `(top, bottom)`
/// of the widget and of the viewport.
fn vertical_extent(
    window: &gtk::Widget,
    scroll: &gtk::ScrolledWindow,
    widget: &impl IsA<gtk::Widget>,
) -> ((f32, f32), (f32, f32)) {
    let viewport = scroll
        .compute_bounds(window)
        .expect("the viewport's bounds");
    let bounds = widget
        .as_ref()
        .compute_bounds(window)
        .expect("the widget's bounds");
    (
        (bounds.y(), bounds.y() + bounds.height()),
        (viewport.y(), viewport.y() + viewport.height()),
    )
}

/// Whether `widget` lies wholly inside the library's viewport (a pixel of slack for rounding).
fn in_view(
    window: &gtk::Widget,
    scroll: &gtk::ScrolledWindow,
    widget: &impl IsA<gtk::Widget>,
) -> bool {
    let ((top, bottom), (view_top, view_bottom)) = vertical_extent(window, scroll, widget);
    let (x, view_x) = (
        widget.as_ref().compute_bounds(window).unwrap(),
        scroll.compute_bounds(window).unwrap(),
    );
    top >= view_top - 1.0
        && bottom <= view_bottom + 1.0
        && x.x() >= view_x.x() - 1.0
        && x.x() + x.width() <= view_x.x() + view_x.width() + 1.0
}

#[test]
fn as_the_window_opens_the_list_starts_with_basic_and_the_title_row_shows_the_two_icon_buttons() {
    run_gtk_test(|| {
        let Some(harness) = library_window("plugin-library-open") else {
            return;
        };
        let window: gtk::Widget = harness.window.clone().upcast();
        let scroll = library_scroll(&harness);
        assert_eq!(
            scroll.vadjustment().value(),
            0.0,
            "the list is not scrolled"
        );
        // odd/tasks/plugin-sidebar-style.md S9.1: the list starts with Basic, open, as it always
        // did, at the top of the viewport.
        let list = descendants_of::<GtkBox>(&window)
            .into_iter()
            .find(|list| list.has_css_class("catalog-list"))
            .expect("the Actions list");
        let basic = library_item(&harness, "Basic");
        assert_eq!(
            list.first_child().as_ref(),
            Some(basic.upcast_ref::<gtk::Widget>()),
            "the list starts with Basic"
        );
        assert_eq!(
            basic
                .last_child()
                .and_downcast::<gtk::Revealer>()
                .map(|revealer| revealer.reveals_child()),
            Some(true),
            "Basic is open as the window opens"
        );
        let ((header_top, _), (view_top, _)) = vertical_extent(&window, &scroll, &header(&basic));
        assert!(
            in_view(&window, &scroll, &header(&basic)) && header_top - view_top < 12.0,
            "Basic's header is at the top of the viewport"
        );
        assert!(in_view(&window, &scroll, &body_start(&basic)));
        // S9.2: the title row above the list holds the two icon buttons, in view in the window.
        let viewport = scroll
            .compute_bounds(&window)
            .expect("the viewport's bounds");
        for (tip, icon) in [
            ("Add plugin\u{2026}", "list-add-symbolic"),
            ("Update plugins", "view-refresh-symbolic"),
        ] {
            let button = descendants_of::<Button>(&window)
                .into_iter()
                .find(|button| button.tooltip_text().as_deref() == Some(tip))
                .unwrap_or_else(|| panic!("no {tip} button"));
            assert!(button.label().is_none(), "{tip}: icon only");
            let image = button.child().and_downcast::<gtk::Image>().expect("icon");
            assert_eq!(image.icon_name().as_deref(), Some(icon), "{tip}");
            assert!(button.is_mapped() && button.is_sensitive(), "{tip}");
            assert!(!button.is_ancestor(&scroll), "{tip} is not in the list");
            let bounds = button.compute_bounds(&window).unwrap();
            assert!(
                bounds.y() >= 0.0
                    && bounds.y() + bounds.height() <= viewport.y() + 1.0
                    && bounds.x() >= 0.0
                    && bounds.x() + bounds.width() <= window.width() as f32,
                "{tip} is in the title row, above the list and inside the window: {bounds:?}"
            );
        }
        // Top to bottom in the list: Basic ... OBS, the Plugins heading, then the four plugins.
        let heading = descendants_of::<Label>(&window)
            .into_iter()
            .find(|label| label.has_css_class("plugin-heading"))
            .expect("the Plugins heading");
        let mut order: Vec<(String, gtk::Widget)> = vec![
            ("Basic".into(), header(&basic).upcast()),
            (
                "OBS".into(),
                header(&library_item(&harness, "OBS")).upcast(),
            ),
            ("the Plugins heading".into(), heading.upcast()),
        ];
        for (_, name, ..) in LIBRARY {
            order.push((
                name.to_string(),
                header(&library_item(&harness, name)).upcast(),
            ));
        }
        let tops: Vec<f32> = order
            .iter()
            .map(|(_, widget)| widget.compute_bounds(&window).unwrap().y())
            .collect();
        assert!(
            tops.windows(2).all(|pair| pair[0] < pair[1]),
            "{:?}",
            order
                .iter()
                .map(|(name, _)| name.as_str())
                .zip(&tops)
                .collect::<Vec<_>>()
        );
        // Scrolled to the end, "Plugins" follows OBS and every plugin is in view.
        let adjustment = scroll.vadjustment();
        adjustment.set_value(adjustment.upper() - adjustment.page_size());
        wait_for_frame(&harness.window);
        for (name, widget) in &order[2..] {
            assert!(
                in_view(&window, &scroll, widget),
                "{name} is in view at the end of the list: {:?}",
                vertical_extent(&window, &scroll, widget)
            );
        }
    });
}

#[test]
fn opening_an_item_scrolls_the_library_so_its_header_and_the_start_of_its_body_show() {
    run_gtk_test(|| {
        let Some(harness) = library_window("plugin-library-expand") else {
            return;
        };
        let window: gtk::Widget = harness.window.clone().upcast();
        let scroll = library_scroll(&harness);
        let adjustment = scroll.vadjustment();
        // (item, whether it must not fit the viewport, whether it is a plugin)
        for (name, long, plugin) in [
            ("TikTok Studio (web)", false, true),
            ("IntelliJ IDEA", true, true),
            ("MeRGBW Hexagon Light", true, true),
            ("Discord", false, true),
            // OBS grew with the production actions (S2) and no longer fits; System still does.
            ("OBS", true, false),
            ("System", false, false),
            ("Multimedia", true, false),
        ] {
            adjustment.set_value(0.0);
            wait_for_frame(&harness.window);
            let item = library_item(&harness, name);
            let before = adjustment.value();
            header(&item).emit_clicked();
            let page = adjustment.page_size();
            // The item opens at its full height once it is laid out.
            let (probe, view, scrolled) = (item.clone(), window.clone(), scroll.clone());
            wait_until(&format!("{name} to be in view"), move || {
                // Only once it is laid out open: a closed item is a 54px header.
                if probe.height() < 100 {
                    return false;
                }
                let header = probe.first_child().unwrap();
                let start = body_start(&probe);
                let (extent, viewport) = vertical_extent(&view, &scrolled, &probe);
                if f64::from(extent.1 - extent.0) <= f64::from(viewport.1 - viewport.0) {
                    in_view(&view, &scrolled, &probe)
                } else {
                    let top = vertical_extent(&view, &scrolled, &header).0 .0;
                    in_view(&view, &scrolled, &header)
                        && in_view(&view, &scrolled, &start)
                        && (top - viewport.0).abs() <= 2.0
                }
            });
            let fits = f64::from(item.height()) <= page;
            assert_eq!(
                !fits,
                long,
                "{name} is {} px high in a {page} px viewport",
                item.height()
            );
            let header = header(&item);
            assert!(in_view(&window, &scroll, &header), "{name}'s header");
            assert!(
                in_view(&window, &scroll, &body_start(&item)),
                "{name}'s first body row"
            );
            if plugin {
                // The whole control row shows: the switch, Details and, right after it, the
                // Remove trash (L23).
                let switch = plugin_switch(&item);
                assert!(in_view(&window, &scroll, &switch), "{name}'s switch");
                let details = details(&item);
                assert!(in_view(&window, &scroll, &details), "{name}'s Details");
                let remove = titled::<Button>(&item, "Remove plugin\u{2026}").expect("Remove");
                assert!(in_view(&window, &scroll, &remove), "{name}'s Remove");
                assert_eq!(
                    details.next_sibling().as_ref(),
                    Some(remove.upcast_ref()),
                    "{name}: the trash right after Details"
                );
            }
            if fits {
                assert!(in_view(&window, &scroll, &item), "{name} whole");
                // Just enough: from the unscrolled list the item can only be below the viewport's
                // end, so it moved until its bottom met the viewport's bottom.
                let ((_, bottom), (_, view_bottom)) = vertical_extent(&window, &scroll, &item);
                if adjustment.value() != before {
                    assert!(
                        (bottom - view_bottom).abs() <= 2.0,
                        "{name} moved the list just enough: bottom {bottom}, viewport {view_bottom}"
                    );
                }
            } else {
                let (header_top, view_top) = (
                    vertical_extent(&window, &scroll, &header).0 .0,
                    vertical_extent(&window, &scroll, &header).1 .0,
                );
                assert!(
                    (header_top - view_top).abs() <= 2.0,
                    "{name}'s header is at the top of the viewport"
                );
            }
            // Close it again, for the next item.
            header.emit_clicked();
        }
    });
}

#[test]
fn opening_the_last_plugin_from_the_unscrolled_list_shows_its_switch_details_and_remove_in_one_row()
{
    run_gtk_test(|| {
        let Some(harness) = library_window("plugin-library-last") else {
            return;
        };
        let window: gtk::Widget = harness.window.clone().upcast();
        let scroll = library_scroll(&harness);
        let adjustment = scroll.vadjustment();
        assert_eq!(adjustment.value(), 0.0, "the list is not scrolled");
        // The last plugin of the list, under the built-in categories.
        let name = LIBRARY[LIBRARY.len() - 1].1;
        let item = library_item(&harness, name);
        assert!(
            !in_view(&window, &scroll, &header(&item)),
            "{name} starts below the viewport, so opening it must scroll"
        );
        header(&item).emit_clicked();
        let (probe, view, scrolled) = (item.clone(), window.clone(), scroll.clone());
        wait_until(&format!("{name} to be shown in view"), move || {
            // Only once it is laid out open: a closed item is a 54px header.
            probe.height() >= 100 && in_view(&view, &scrolled, &probe)
        });
        assert!(in_view(&window, &scroll, &header(&item)), "{name}'s header");
        let switch = plugin_switch(&item);
        assert!(in_view(&window, &scroll, &switch), "{name}'s switch");
        let details = details(&item);
        assert!(in_view(&window, &scroll, &details), "{name}'s Details");
        let remove = titled::<Button>(&item, "Remove plugin\u{2026}").expect("Remove");
        assert_eq!(remove.label(), None, "an icon button, not the text Remove…");
        assert_eq!(remove.icon_name().as_deref(), Some("user-trash-symbolic"));
        assert!(remove.is_mapped(), "{name}'s Remove is shown");
        assert!(in_view(&window, &scroll, &remove), "{name}'s Remove icon");
        // One row, in order: the switch, its state, Details, the trash right after it.
        let controls = remove.parent().expect("the control row");
        assert!(controls.has_css_class("plugin-controls"), "{name}");
        assert_eq!(
            within::<gtk::Widget>(&controls)
                .into_iter()
                .filter(|part| part.parent().as_ref() == Some(&controls))
                .map(|part| part.type_().name().to_owned())
                .collect::<Vec<_>>(),
            ["GtkSwitch", "GtkLabel", "GtkMenuButton", "GtkButton"],
            "{name}: the control row"
        );
        assert_eq!(details.next_sibling().as_ref(), Some(remove.upcast_ref()));
        let (ours, theirs) = (
            remove.compute_bounds(&window).unwrap(),
            details.compute_bounds(&window).unwrap(),
        );
        assert!(
            ours.x() >= theirs.x() + theirs.width() - 0.5
                && ((ours.y() + ours.height() / 2.0) - (theirs.y() + theirs.height() / 2.0)).abs()
                    <= 1.0,
            "{name}: the trash right after Details on its line: {ours:?} vs {theirs:?}"
        );
        // Out of the scrollbar's gutter at the viewport's right edge.
        let viewport = scroll.compute_bounds(&window).unwrap();
        assert!(
            ours.x() + ours.width()
                <= viewport.x() + viewport.width() - LIBRARY_GUTTER as f32 + 0.5,
            "{name}: clear of the scrollbar: {ours:?} in {viewport:?}"
        );
        assert!(adjustment.value() > 0.0, "the list scrolled");
    });
}

#[test]
fn opening_an_item_that_already_shows_whole_does_not_move_the_list() {
    run_gtk_test(|| {
        let Some(harness) = library_window("plugin-library-still") else {
            return;
        };
        let scroll = library_scroll(&harness);
        let adjustment = scroll.vadjustment();
        // Basic is open as the window opens and wholly in view: closing it never scrolls;
        // opening it again leaves the list where it is.
        let basic = library_item(&harness, "Basic");
        let revealer = basic
            .last_child()
            .and_downcast::<gtk::Revealer>()
            .expect("the item's revealer");
        assert!(revealer.reveals_child());
        header(&basic).emit_clicked();
        assert!(!revealer.reveals_child());
        wait_for_frame(&harness.window);
        header(&basic).emit_clicked();
        assert!(revealer.reveals_child());
        let probe = revealer.clone();
        wait_until("Basic to be open again", move || probe.is_child_revealed());
        for _ in 0..6 {
            wait_for_frame(&harness.window);
        }
        assert_eq!(adjustment.value(), 0.0, "Basic already showed whole");
    });
}

#[test]
fn collapsing_an_item_never_scrolls_the_library() {
    run_gtk_test(|| {
        let Some(harness) = library_window("plugin-library-collapse") else {
            return;
        };
        let window: gtk::Widget = harness.window.clone().upcast();
        let scroll = library_scroll(&harness);
        let adjustment = scroll.vadjustment();
        let item = library_item(&harness, "IntelliJ IDEA");
        header(&item).emit_clicked();
        let (probe, view, scrolled) = (item.clone(), window.clone(), scroll.clone());
        // Too long to fit: its header goes to the top of the viewport.
        wait_until(
            "the opened plugin to be scrolled to its header",
            move || {
                let (header_extent, viewport) = vertical_extent(&view, &scrolled, &header(&probe));
                probe.height() > 700 && (header_extent.0 - viewport.0).abs() <= 2.0
            },
        );
        // Somewhere else in the list, then close the item.
        adjustment.set_value(10.0);
        wait_for_frame(&harness.window);
        assert_eq!(adjustment.value(), 10.0);
        header(&item).emit_clicked();
        for _ in 0..4 {
            wait_for_frame(&harness.window);
        }
        assert_eq!(adjustment.value(), 10.0, "closing never scrolls");
        assert!(
            adjustment.upper() - adjustment.page_size() > 10.0,
            "the list still scrolls, so nothing clamped the value"
        );
    });
}

/// odd/tasks/plugin-sidebar-style.md S9.4 (L20, L23): while no session can remove plugins (no
/// removal host) a plugin's header has no trash and no gap for one (icon, name, "Off", count,
/// chevron) and its control row holds only the switch, its state and Details.
#[test]
fn without_a_removal_host_a_plugin_item_has_no_trash_on_its_header_or_in_its_control_row() {
    run_gtk_test(|| {
        catalog_fixture("plugin-header-no-host", |widgets, _layers, _requests| {
            let root = PluginRoot::new("no-host");
            widgets.binding_ui.plugins.load(root.0.clone());
            wait_for_frame(&widgets.root);
            for name in ["Demo", "Lights"] {
                let item = item(widgets, name);
                let header = header(&item);
                assert_eq!(
                    item.first_child().as_ref(),
                    Some(header.upcast_ref()),
                    "{name}"
                );
                let kinds: Vec<String> = {
                    let mut kinds = Vec::new();
                    let mut child = header.child().and_then(|line| line.first_child());
                    while let Some(widget) = child {
                        kinds.push(widget.type_().name().to_owned());
                        child = widget.next_sibling();
                    }
                    kinds
                };
                assert_eq!(
                    kinds,
                    [
                        "GtkDrawingArea",
                        "GtkLabel",
                        "GtkLabel",
                        "GtkLabel",
                        "GtkImage"
                    ],
                    "{name}: icon, name, Off, count, chevron"
                );
                assert!(
                    titled::<Button>(&item, "Remove plugin\u{2026}").is_none(),
                    "{name}: no Remove button"
                );
                let controls = within::<GtkBox>(&item)
                    .into_iter()
                    .find(|row| row.has_css_class("plugin-controls"))
                    .expect("the control row");
                let mut parts = Vec::new();
                let mut child = controls.first_child();
                while let Some(widget) = child {
                    parts.push(widget.type_().name().to_owned());
                    child = widget.next_sibling();
                }
                assert_eq!(
                    parts,
                    ["GtkSwitch", "GtkLabel", "GtkMenuButton"],
                    "{name}: the switch, its state and Details only"
                );
            }
        })
    });
}

#[test]
fn a_plugin_name_takes_all_the_width_its_row_has_left_and_ends_in_an_ellipsis() {
    run_gtk_test(|| {
        catalog_fixture("plugin-name-width", |widgets, _layers, _requests| {
            let root = PluginRoot::new("name-width");
            let long = "A plugin whose rather long and descriptive name fills sixty-four";
            let path = root.0.join("demo/manifest.json");
            let text = std::fs::read_to_string(&path).unwrap();
            std::fs::write(
                &path,
                text.replace("\"name\":\"Demo\"", &format!("\"name\":\"{long}\"")),
            )
            .unwrap();
            widgets.binding_ui.plugins.load(root.0.clone());
            wait_for_frame(&widgets.root);
            for (name, ellipsized) in [(long, true), ("Lights", false)] {
                let header = header(&item(widgets, name));
                let line = header
                    .child()
                    .and_downcast::<GtkBox>()
                    .expect("the header row");
                let title = name_label(&header).unwrap();
                // Nothing else takes room from the name, and the name leaves none unused: no
                // fixed width caps it.
                // Border boxes: a widget's own width leaves out its CSS padding.
                let mut others = 0.0;
                let mut children = 0;
                let mut child = line.first_child();
                while let Some(widget) = child {
                    children += 1;
                    if widget != *title.upcast_ref::<gtk::Widget>() {
                        others += widget.compute_bounds(&line).unwrap().width();
                    }
                    child = widget.next_sibling();
                }
                let gaps = (line.spacing() * (children - 1)) as f32;
                let remaining = line.width() as f32 - others - gaps;
                let taken = title.compute_bounds(&line).unwrap().width();
                assert!(
                    (taken - remaining).abs() < 1.0,
                    "{name}: the name has the row's whole remaining width ({taken} of {remaining})"
                );
                assert!(title.hexpands());
                assert_eq!(title.layout().is_ellipsized(), ellipsized, "{name}");
                assert_eq!(title.ellipsize(), gtk::pango::EllipsizeMode::End);
                assert_eq!(
                    header.tooltip_text().as_deref(),
                    Some(format!("{name}\nShow or hide its actions and bindings").as_str()),
                    "the full name is in the tooltip"
                );
            }
        })
    });
}
