use super::*;
use crate::plugin_add_ui::{self, AddPluginDialog, Phase};
use action_catalog_tests::{catalog_fixture, collect_catalog_buttons, ClosesWindow};
use gtk::glib::translate::IntoGlib;
use sdeck_plus::plugins::{
    install, stage, CancelToken, InstallError, InstallMode, PluginSource, StageError, StageOptions,
};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

const HASH: &str = "0123456789abcdef0123456789abcdef01234567";
const URL: &str = "https://example.invalid/team/plugin.git";

/// A scratch tree outside the repository: projects to add, the plugins folder, the directory
/// staging happens in (so leftovers show) and fake git scripts.
struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let path = std::env::temp_dir().join(format!("sdeck-add-ui-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        for dir in ["plugins", "tmp", "src"] {
            std::fs::create_dir_all(path.join(dir)).unwrap();
        }
        Self(path)
    }

    fn plugins(&self) -> PathBuf {
        self.0.join("plugins")
    }

    fn tmp(&self) -> PathBuf {
        self.0.join("tmp")
    }

    fn options(&self) -> StageOptions {
        StageOptions::new()
            .temp_dir(self.tmp())
            .plugins_root(self.plugins())
    }

    /// Staging copies are deleted on a short-lived thread, so wait (bounded) for the signal.
    fn nothing_staged(&self) {
        let tmp = self.tmp();
        wait_until("every staging directory to be removed", || {
            std::fs::read_dir(&tmp).unwrap().next().is_none()
        });
    }

    fn installed_names(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(self.plugins())
            .unwrap()
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    /// A valid project: manifest, executable (leaves `ran.marker` if ever run) and a sibling file.
    fn project(&self, dir: &str, id: &str, version: &str) -> PathBuf {
        let path = self.0.join("src").join(dir);
        std::fs::create_dir_all(path.join("lib")).unwrap();
        let manifest = serde_json::json!({
            "id": id, "version": version, "protocol_version": 1, "name": "Fixture",
            "executable": "run",
            "actions": [{
                "id": "send", "name": "Send", "controls": ["key", "dial_press"],
                "settings": [
                    {"type": "text", "id": "channel", "label": "Channel", "required": true},
                    {"type": "boolean", "id": "loud", "label": "Loud"}
                ]
            }],
            "requirements": [
                {"kind": "command", "name": "sh"},
                {"kind": "command", "name": "sdeck-absent-tool"},
                {"kind": "service", "name": "bluetooth", "optional": true}
            ]
        });
        std::fs::write(path.join("manifest.json"), manifest.to_string()).unwrap();
        std::fs::write(path.join("run"), "#!/bin/sh\ntouch ran.marker\n").unwrap();
        std::fs::set_permissions(path.join("run"), std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(path.join("lib/helper.py"), "print('x')\n").unwrap();
        path
    }

    /// An executable `/bin/sh` script, warmed up so a racing fork cannot make `exec` fail with
    /// ETXTBSY.
    fn script(&self, name: &str, body: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(
            &path,
            format!("#!/bin/sh\n[ \"$1\" = --sdeck-warm ] && exit 0\n{body}\n"),
        )
        .unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        for _ in 0..200 {
            match std::process::Command::new(&path)
                .arg("--sdeck-warm")
                .status()
            {
                Err(error) if error.raw_os_error() == Some(26) => {
                    std::thread::yield_now();
                }
                other => {
                    other.unwrap();
                    break;
                }
            }
        }
        path
    }

    /// A fake git that "clones" `fixture` after `delay` seconds and reports `HASH`.
    fn git(&self, fixture: &Path, delay: u32) -> PathBuf {
        self.script(
            "git-fake",
            &format!(
                r#"for a; do dest=$a; done
case " $* " in
*" clone "*)
  sleep {delay}
  mkdir "$dest" && cp -R '{fixture}'/. "$dest"
  mkdir "$dest/.git" && echo ref > "$dest/.git/HEAD"
  ;;
*" rev-parse "*) echo '{HASH}' ;;
esac"#,
                fixture = fixture.display()
            ),
        )
    }

    fn pid_file(&self) -> PathBuf {
        self.0.join("child.pid")
    }

    /// A git that starts a grandchild, records its pid and waits for it.
    fn hanging_git(&self) -> PathBuf {
        self.script(
            "git-hang",
            &format!(
                "sleep 30 &\necho $! > '{}'\nwait",
                self.pid_file().display()
            ),
        )
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Runs the main loop until `done` holds; a wake-up source keeps it from blocking.
fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let wake = glib::timeout_add_local(Duration::from_millis(20), || glib::ControlFlow::Continue);
    let started = std::time::Instant::now();
    while !done() {
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "timed out waiting for {what}"
        );
        glib::MainContext::default().iteration(true);
    }
    wake.remove();
}

fn process_gone(pid: &str) -> bool {
    match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        Err(_) => true,
        Ok(stat) => stat.rsplit(") ").next().is_some_and(|s| s.starts_with('Z')),
    }
}

fn labels_in(widget: &gtk::Widget) -> Vec<Label> {
    fn walk(widget: &gtk::Widget, found: &mut Vec<Label>) {
        if let Some(label) = widget.downcast_ref::<Label>() {
            found.push(label.clone());
        }
        let mut child = widget.first_child();
        while let Some(next) = child {
            walk(&next, found);
            child = next.next_sibling();
        }
    }
    let mut found = Vec::new();
    walk(widget, &mut found);
    found
}

fn card_texts(dialog: &AddPluginDialog) -> Vec<String> {
    let mut labels = labels_in(dialog.card().upcast_ref());
    labels.extend(labels_in(dialog.pinned().upcast_ref()));
    labels
        .iter()
        .map(|label| label.text().to_string())
        .collect()
}

fn error_texts(dialog: &AddPluginDialog) -> Vec<String> {
    dialog
        .error_labels()
        .iter()
        .map(|label| label.text().to_string())
        .collect()
}

fn add_button(widgets: &MonitorWidgets) -> Button {
    let mut buttons = Vec::new();
    collect_catalog_buttons(widgets.root.upcast_ref(), &mut buttons);
    let found: Vec<Button> = buttons
        .into_iter()
        .filter(|b| b.tooltip_text().as_deref() == Some("Add plugin…"))
        .collect();
    assert_eq!(found.len(), 1, "exactly one add button");
    found.into_iter().next().unwrap()
}

fn open_dialog(widgets: &MonitorWidgets) -> AddPluginDialog {
    add_button(widgets).emit_clicked();
    plugin_add_ui::current(&widgets.binding_ui.plugins).expect("the add dialog opened")
}

/// A main window with a hub on `scratch` (temp plugins folder, injected staging options) and
/// the dialog opened through the real add button.
fn with_dialog(
    tag: &str,
    prepare: impl FnOnce(&Scratch) -> StageOptions,
    check: impl FnOnce(&MonitorWidgets, &Scratch, &AddPluginDialog),
) {
    catalog_fixture(&format!("add-{tag}"), |widgets, _layers, _requests| {
        let scratch = Scratch::new(tag);
        let options = prepare(&scratch);
        let hub = &widgets.binding_ui.plugins;
        hub.load(scratch.plugins());
        hub.use_stage_options(options);
        let dialog = open_dialog(widgets);
        // A failed check must not leave this "Add plugin" window open for later tests.
        let closes = ClosesWindow(dialog.window());
        check(widgets, &scratch, &dialog);
        drop(closes);
        assert!(
            !dialog.window().is_visible(),
            "the dialog closes at the end of every test"
        );
    });
}

/// Types `text` and presses Check plugin; waits for the verdict.
fn run_check(dialog: &AddPluginDialog, text: &str) {
    dialog.entry().set_text(text);
    dialog.check_button().emit_clicked();
    assert_eq!(dialog.state_phase(), Phase::Checking);
    wait_until("the check to finish", || {
        dialog.state_phase() != Phase::Checking
    });
}

fn install_caption(dialog: &AddPluginDialog) -> String {
    button_caption(&dialog.install_button())
        .expect("install caption")
        .to_string()
}

/// Renders the dialog in the dark and the light palette (the host theme decides which one
/// `install_light_overrides` applies) into `STREAMDECK_CATALOG_QA_DIR`.
fn capture(dialog: &AddPluginDialog, name: &str) {
    let Some(directory) = std::env::var_os("STREAMDECK_CATALOG_QA_DIR") else {
        return;
    };
    let window = dialog.window();
    std::fs::create_dir_all(&directory).unwrap();
    let settings = gtk::Settings::default().unwrap();
    let theme = settings.gtk_theme_name();
    let was_dark = settings.is_gtk_application_prefer_dark_theme();
    for (variant, dark) in [("dark", true), ("light", false)] {
        settings.set_gtk_theme_name(Some(if dark { "Adwaita-dark" } else { "Adwaita" }));
        settings.set_gtk_application_prefer_dark_theme(dark);
        wait_for_frame(&window);
        rendered_texture(&window, &window)
            .save_to_png(Path::new(&directory).join(format!("add-plugin-{name}-{variant}.png")))
            .unwrap();
    }
    settings.set_gtk_theme_name(theme.as_deref());
    settings.set_gtk_application_prefer_dark_theme(was_dark);
}

/// Every widget below `widget` (itself included) that carries the CSS class `class`.
fn with_class(widget: &gtk::Widget, class: &str) -> Vec<gtk::Widget> {
    fn walk(widget: &gtk::Widget, class: &str, found: &mut Vec<gtk::Widget>) {
        if widget.has_css_class(class) {
            found.push(widget.clone());
        }
        let mut child = widget.first_child();
        while let Some(next) = child {
            walk(&next, class, found);
            child = next.next_sibling();
        }
    }
    let mut found = Vec::new();
    walk(widget, class, &mut found);
    found
}

/// The value shown in the stats cell named `name` (Files, Size, Commit, Actions).
fn stat_value(dialog: &AddPluginDialog, name: &str) -> String {
    let cells = with_class(dialog.card().upcast_ref(), "plugin-stat");
    assert_eq!(cells.len(), 4, "the stats row has four cells");
    cells
        .iter()
        .find_map(|cell| {
            let labels = labels_in(cell);
            (labels[0].text() == name).then(|| labels[1].text().to_string())
        })
        .unwrap_or_else(|| panic!("no stats cell {name}"))
}

/// The control chips of the action row named `name`.
fn action_row(dialog: &AddPluginDialog, name: &str) -> Vec<String> {
    // Actions start collapsed when a required command is missing; a collapsed expander's
    // rows are not in the tree walk, so open it first.
    with_class(dialog.card().upcast_ref(), "plugin-section")
        .into_iter()
        .filter_map(|widget| widget.downcast::<gtk::Expander>().ok())
        .next()
        .expect("the actions section")
        .set_expanded(true);
    let actions = with_class(dialog.card().upcast_ref(), "plugin-rows")
        .into_iter()
        .next()
        .expect("the actions list");
    let mut rows = with_class(&actions, "plugin-row");
    rows.retain(|row| labels_in(row).first().is_some_and(|l| l.text() == name));
    assert_eq!(rows.len(), 1, "one row for {name}");
    with_class(&rows[0], "plugin-chip")
        .iter()
        .flat_map(labels_in)
        .map(|label| label.text().to_string())
        .collect()
}

fn plugins_json(scratch: &Scratch) -> Option<String> {
    std::fs::read_to_string(scratch.plugins().join("plugins.json")).ok()
}

#[test]
fn the_add_button_sits_next_to_update_plugins_and_opens_one_dialog() {
    run_gtk_test(|| {
        catalog_fixture("add-button", |widgets, _layers, _requests| {
            let hub = &widgets.binding_ui.plugins;
            // No plugin folder and no plugin: the heading is still there and the add button lives
            // in the "Action library" title row, right before Update plugins (odd/tasks/
            // plugin-sidebar-style.md S9.2).
            let heading: Vec<Label> = labels_in(widgets.root.upcast_ref())
                .into_iter()
                .filter(|label| label.has_css_class("plugin-heading"))
                .collect();
            assert_eq!(heading.len(), 1, "the heading is always visible");
            let add = add_button(widgets);
            assert!(add.label().is_none(), "icon only");
            let image = add.child().and_downcast::<gtk::Image>().expect("icon");
            assert_eq!(image.icon_name().as_deref(), Some("list-add-symbolic"));
            assert_eq!(add.tooltip_text().as_deref(), Some("Add plugin…"));
            super::accessible_name::assert_label(&add, "Add plugin");
            assert!(add.is_focusable() && add.is_sensitive());
            let row = add.parent().expect("toolbar row");
            assert_ne!(
                heading[0].parent().as_ref(),
                Some(&row),
                "the heading row holds only the label"
            );
            let reload = add.next_sibling().expect("Update plugins follows");
            assert_eq!(reload.tooltip_text().as_deref(), Some("Update plugins"));
            assert_eq!(row.last_child().as_ref(), Some(&reload));
            assert_eq!(heading[0].accessible_role(), gtk::AccessibleRole::Heading);
            let hint = labels_in(widgets.root.upcast_ref())
                .into_iter()
                .map(|label| label.text().to_string())
                .find(|text| text.starts_with("No plugins yet"))
                .expect("empty-state hint");
            assert_eq!(
                hint,
                "No plugins yet. Use the Add plugin button in the toolbar to add one."
            );
            let root = Scratch::new("hint");
            hub.load(root.plugins());
            let rooted = labels_in(widgets.root.upcast_ref())
                .into_iter()
                .map(|label| label.text().to_string())
                .find(|text| text.starts_with("No plugins yet"))
                .expect("hint with a root");
            assert_eq!(
                rooted,
                format!(
                    "No plugins yet. Use the Add plugin button in the toolbar, or copy a plugin folder into {} and use Update plugins.",
                    root.plugins().display()
                )
            );

            if let Some(directory) = std::env::var_os("STREAMDECK_CATALOG_QA_DIR") {
                let native = widgets.root.native().expect("native");
                wait_for_frame(&widgets.root);
                std::fs::create_dir_all(&directory).unwrap();
                rendered_texture(&native, &row)
                    .save_to_png(Path::new(&directory).join("add-plugin-toolbar.png"))
                    .unwrap();
            }
            // Loading rebuilt the list, not the title row: the same button, focusable as before.
            assert_eq!(add_button(widgets), add, "the title row is not rebuilt");
            assert!(plugin_add_ui::current(hub).is_none());
            add.emit_clicked();
            let dialog = plugin_add_ui::current(hub).expect("dialog opened");
            add.emit_clicked();
            let again = plugin_add_ui::current(hub).expect("still open");
            assert_eq!(dialog.window(), again.window(), "one instance at a time");
            let titled = gtk::Window::list_toplevels()
                .into_iter()
                .filter_map(|window| window.downcast::<gtk::Window>().ok())
                .filter(|window| {
                    window.is_visible() && window.title().as_deref() == Some("Add plugin")
                })
                .count();
            assert_eq!(titled, 1);
            let window = dialog.window();
            assert!(window.is_modal());
            assert!(window.transient_for().is_some(), "transient for the app");
            assert_eq!(
                dialog.entry().placeholder_text().unwrap().as_str(),
                "Absolute folder path, for example /home/you/sdeck-plugin-hello"
            );
            let focus = gtk::prelude::GtkWindowExt::focus(&window).expect("initial focus");
            assert!(
                focus == *dialog.entry().upcast_ref::<gtk::Widget>()
                    || focus.is_ancestor(&dialog.entry()),
                "the entry has the initial focus"
            );
            assert!(!dialog.install_button().is_sensitive());
            assert_eq!(install_caption(&dialog), "Install");
            // The shared anatomy: the title with its close button as the title bar, and one
            // action row of Close (with its Esc hint) then Install.
            let titlebar = window.titlebar().expect("the header");
            assert_eq!(
                with_class(&titlebar, "overlay-title")[0]
                    .downcast_ref::<Label>()
                    .unwrap()
                    .text(),
                "Add plugin"
            );
            let mut header = Vec::new();
            collect_catalog_buttons(&titlebar, &mut header);
            assert_eq!(header.len(), 1, "the close button");
            super::accessible_name::assert_label(&header[0], "Close");
            let footer = with_class(window.child().unwrap().upcast_ref(), "overlay-footer");
            let mut actions = Vec::new();
            collect_catalog_buttons(&footer[0], &mut actions);
            let captions: Vec<Vec<String>> = actions
                .iter()
                .map(|button| {
                    labels_in(button.upcast_ref())
                        .iter()
                        .map(|label| label.text().to_string())
                        .collect()
                })
                .collect();
            assert_eq!(captions, [vec!["Close", "Esc"], vec!["Install"]]);
            let texts: Vec<String> = labels_in(window.upcast_ref())
                .iter()
                .map(|label| label.text().to_string())
                .collect();
            assert!(texts
                .iter()
                .any(|t| t.contains("Nothing runs until you enable it")));
            capture(&dialog, "idle");
            // Escape closes it, and a new press opens a fresh one.
            let controllers = window.observe_controllers();
            let escape = (0..controllers.n_items())
                .filter_map(|i| controllers.item(i))
                .find_map(|c| c.downcast::<gtk::EventControllerKey>().ok())
                .expect("key controller");
            let handled = escape.emit_by_name::<bool>(
                "key-pressed",
                &[
                    &gtk::gdk::Key::Escape.into_glib(),
                    &0u32,
                    &gtk::gdk::ModifierType::empty(),
                ],
            );
            assert!(handled && !window.is_visible(), "Escape closes the dialog");
            add.emit_clicked();
            let reopened = plugin_add_ui::current(hub).expect("reopened");
            assert_ne!(reopened.window(), window);
            reopened.window().close();
            // Browse opens a modal folder chooser.
            let browse = open_dialog(widgets);
            let chooser = browse.chooser();
            assert_eq!(chooser.action(), gtk::FileChooserAction::SelectFolder);
            assert!(chooser.is_modal());
            chooser.emit_by_name::<()>("response", &[&gtk::ResponseType::Cancel.into_glib()]);
            assert!(browse.browse_button().is_sensitive());
            browse.window().close();
        })
    });
}

#[test]
fn a_folder_is_checked_previewed_and_installed_disabled() {
    run_gtk_test(|| {
        with_dialog(
            "folder",
            |scratch| scratch.options(),
            |widgets, scratch, dialog| {
                let project = scratch.project("proj", "newplug", "2.0.0");
                let canonical = std::fs::canonicalize(&project).unwrap();
                dialog.entry().set_text(&project.to_string_lossy());
                dialog.check_button().emit_clicked();
                assert_eq!(dialog.state_phase(), Phase::Checking);
                assert!(dialog.spinner_spinning(), "a spinner while checking");
                assert!(dialog.cancel_button().is_visible());
                assert!(!dialog.install_button().is_sensitive());
                wait_until("the preview", || dialog.state_phase() != Phase::Checking);
                assert_eq!(
                    dialog.state_phase(),
                    Phase::Preview,
                    "{:?}",
                    error_texts(dialog)
                );
                assert!(!dialog.spinner_spinning());
                // The fixture lacks a required command, so Actions start collapsed.
                assert!(!expander_in(dialog, "Actions").is_expanded());
                expander_in(dialog, "Actions").set_expanded(true);
                let texts = card_texts(dialog);
                let has = |needle: &str| texts.iter().any(|t| t == needle);
                assert!(has("Fixture") && has("id newplug") && has("v2.0.0"));
                assert!(has("Folder"), "the source pill: {texts:?}");
                assert!(has(&canonical.display().to_string()), "{texts:?}");
                assert_eq!(stat_value(dialog, "Files"), "3");
                assert!(stat_value(dialog, "Size").ends_with("bytes"), "{texts:?}");
                assert_eq!(stat_value(dialog, "Commit"), "n/a");
                assert_eq!(stat_value(dialog, "Actions"), "1");
                assert_eq!(action_row(dialog, "Send"), ["Key", "Dial press"]);
                assert!(texts
                    .iter()
                    .any(|t| t.starts_with("Settings: Channel (text, required)")));
                assert!(has("command: sh") && has("command: sdeck-absent-tool"));
                let missing: Vec<Label> = labels_in(dialog.card().upcast_ref())
                    .into_iter()
                    .filter(|l| l.text().starts_with("Missing:"))
                    .collect();
                assert_eq!(missing.len(), 1, "only the absent command is flagged");
                assert_eq!(missing[0].text(), "Missing: sdeck-absent-tool");
                assert_eq!(missing[0].accessible_role(), gtk::AccessibleRole::Alert);
                assert!(
                    texts
                        .iter()
                        .any(|t| t.contains("runs with your user's privileges")
                            && t.contains("Read its code")),
                    "{texts:?}"
                );
                assert!(dialog.install_button().is_sensitive());
                assert_eq!(install_caption(dialog), "Install");
                assert!(
                    scratch.installed_names().is_empty(),
                    "nothing before Install"
                );
                capture(dialog, "preview");

                dialog.install_button().emit_clicked();
                assert_eq!(dialog.state_phase(), Phase::Installing);
                assert!(!dialog.install_button().is_sensitive());
                let hub = &widgets.binding_ui.plugins;
                wait_until("the install", || !dialog.window().is_visible());
                let (manifest, enabled) = hub.manifest("newplug").expect("a sidebar item");
                assert_eq!(manifest.version, "2.0.0");
                assert!(!enabled, "installed disabled");
                assert!(plugins_json(scratch).is_none(), "nothing was enabled");
                assert!(!scratch.plugins().join("newplug/ran.marker").exists());
                assert!(scratch.plugins().join("newplug/lib/helper.py").is_file());
                // The outcome shows in the toast, never as a line below the plugin buttons.
                assert!(widgets.toast.root.reveals_child());
                assert_eq!(
                    widgets.toast.label.text().as_str(),
                    "Installed Fixture 2.0.0. It is disabled: enable it in the Plugins section."
                );
                assert!(!widgets.toast.tone.has_css_class("feedback-error"));
                assert!(widgets.binding_ui.status.parent().is_none());
                // Its own sidebar item, titled with its name and marked Off.
                let titles: Vec<Label> = labels_in(widgets.root.upcast_ref())
                    .into_iter()
                    .filter(|l| l.has_css_class("catalog-category-name") && l.text() == "Fixture")
                    .collect();
                assert_eq!(titles.len(), 1, "its own sidebar item");
                let line = titles[0].parent().expect("the header line");
                assert!(
                    labels_in(&line)
                        .iter()
                        .any(|l| l.has_css_class("plugin-off-mark") && l.text() == "Off"),
                    "installed off"
                );
                scratch.nothing_staged();
            },
        )
    });
}

#[test]
fn editing_the_entry_invalidates_the_preview() {
    run_gtk_test(|| {
        with_dialog(
            "edit",
            |scratch| scratch.options(),
            |_widgets, scratch, dialog| {
                let project = scratch.project("proj", "editme", "1.0.0");
                let text = project.to_string_lossy().into_owned();
                run_check(dialog, &text);
                assert_eq!(dialog.state_phase(), Phase::Preview);
                assert_eq!(dialog.candidate_text().as_deref(), Some(text.as_str()));
                dialog.entry().set_text(&format!("{text}/"));
                assert_eq!(dialog.state_phase(), Phase::Idle);
                assert!(!dialog.install_button().is_sensitive());
                assert!(card_texts(dialog).is_empty(), "the preview is gone");
                assert!(dialog.candidate_text().is_none());
                scratch.nothing_staged();
                // Setting the same text again does not bring it back: check again.
                dialog.entry().set_text(&text);
                assert!(!dialog.install_button().is_sensitive());
                dialog.entry().set_text("");
                dialog.install_button().emit_clicked();
                assert!(scratch.installed_names().is_empty());
            },
        )
    });
}

#[test]
fn invalid_sources_show_errors_and_install_nothing() {
    run_gtk_test(|| {
        with_dialog(
            "invalid",
            |scratch| scratch.options(),
            |_widgets, scratch, dialog| {
                let file = scratch.0.join("src/a-file");
                std::fs::write(&file, "x").unwrap();
                let empty = scratch.0.join("src/no-manifest");
                std::fs::create_dir_all(&empty).unwrap();
                let hostile = scratch.project("hostile", "hostile", "1.0.0");
                let manifest = std::fs::read_to_string(hostile.join("manifest.json")).unwrap();
                std::fs::write(
                    hostile.join("manifest.json"),
                    manifest.replace("\"executable\":\"run\"", "\"executable\":\"../outside\""),
                )
                .unwrap();
                let big = scratch.project("big", "big", "1.0.0");
                for n in 0..260 {
                    std::fs::write(big.join(format!("lib/f{n}.txt")), "x").unwrap();
                }
                let linked = scratch.project("linked", "linked", "1.0.0");
                std::os::unix::fs::symlink("/etc/hostname", linked.join("link")).unwrap();
                let inside = scratch.plugins();
                let cases: Vec<(String, &str)> = vec![
                    (String::new(), "enter a folder path"),
                    ("   ".into(), "enter a folder path"),
                    ("relative/path".into(), "absolute path"),
                    ("http://example.invalid/x.git".into(), "only https://"),
                    ("ssh://git@example.invalid/x.git".into(), "only https://"),
                    ("git@example.invalid:x/y.git".into(), "only https://"),
                    (file.to_string_lossy().into(), "not a folder"),
                    (empty.to_string_lossy().into(), "plugin format"),
                    (hostile.to_string_lossy().into(), "plugin format"),
                    (big.to_string_lossy().into(), "plugin format"),
                    (linked.to_string_lossy().into(), "plugin format"),
                    (inside.to_string_lossy().into(), ""),
                ];
                for (text, expect) in cases {
                    run_check(dialog, &text);
                    let errors = error_texts(dialog);
                    assert_eq!(dialog.state_phase(), Phase::Invalid, "{text:?}: {errors:?}");
                    assert!(!errors.is_empty(), "{text:?}");
                    assert!(
                        errors.iter().any(|e| e.to_lowercase().contains(expect)),
                        "{text:?}: {errors:?}"
                    );
                    for label in dialog.error_labels() {
                        assert_eq!(label.accessible_role(), gtk::AccessibleRole::Alert);
                        let raw = label.text();
                        assert!(
                            !raw.contains("Invalid(")
                                && !raw.contains("Source(")
                                && !raw.contains('{'),
                            "no debug output: {raw}"
                        );
                    }
                    assert!(!dialog.install_button().is_sensitive(), "{text:?}");
                    assert!(card_texts(dialog).is_empty());
                    assert!(scratch.installed_names().is_empty(), "{text:?}");
                    scratch.nothing_staged();
                    if text == "relative/path" {
                        capture(dialog, "error");
                    }
                }
            },
        )
    });
}

fn installed(scratch: &Scratch, dir: &str, id: &str, version: &str) {
    let project = scratch.project(dir, id, version);
    let source = PluginSource::Folder(std::fs::canonicalize(project).unwrap());
    let staged = stage(&source, &scratch.options(), &CancelToken::new()).unwrap();
    install(&staged, &scratch.plugins(), InstallMode::New).unwrap();
}

#[test]
fn an_installed_id_offers_replace_which_disables_the_plugin_only_when_pressed() {
    run_gtk_test(|| {
        with_dialog(
            "replace",
            |scratch| scratch.options(),
            |widgets, scratch, dialog| {
                installed(scratch, "old", "dup", "1.0.0");
                let hub = &widgets.binding_ui.plugins;
                hub.rescan();
                hub.set_enabled("dup", true).unwrap();
                assert!(plugins_json(scratch).unwrap().contains("dup"));
                let project = scratch.project("new", "dup", "2.0.0");
                run_check(dialog, &project.to_string_lossy());
                assert_eq!(dialog.state_phase(), Phase::Replace);
                assert_eq!(install_caption(dialog), "Replace");
                assert!(dialog.install_button().is_sensitive());
                let texts = card_texts(dialog);
                assert!(
                    texts
                        .iter()
                        .any(|t| t.contains("already installed (version 1.0.0)")
                            && t.contains("disables it until you enable it again")),
                    "{texts:?}"
                );
                // Checking alone changed nothing: still enabled, old version in place.
                assert!(plugins_json(scratch).unwrap().contains("dup"));
                assert_eq!(hub.manifest("dup").unwrap().0.version, "1.0.0");
                assert!(hub.manifest("dup").unwrap().1);
                capture(dialog, "replace");

                dialog.install_button().emit_clicked();
                wait_until("the replace", || !dialog.window().is_visible());
                let (manifest, enabled) = hub.manifest("dup").unwrap();
                assert_eq!(manifest.version, "2.0.0");
                assert!(!enabled, "replace disables until enabled again");
                assert!(!plugins_json(scratch).unwrap_or_default().contains("dup"));
                let status = widgets.toast.label.text();
                assert!(
                    status.contains("Installed Fixture 2.0.0")
                        && status.contains("was disabled")
                        && status.contains("enable it again"),
                    "{status}"
                );
                scratch.nothing_staged();
            },
        )
    });
}

#[test]
fn a_race_that_installs_the_id_first_flips_to_replace_instead_of_failing_silently() {
    run_gtk_test(|| {
        with_dialog(
            "race",
            |scratch| scratch.options(),
            |widgets, scratch, dialog| {
                let project = scratch.project("new", "racy", "2.0.0");
                run_check(dialog, &project.to_string_lossy());
                assert_eq!(dialog.state_phase(), Phase::Preview);
                installed(scratch, "other", "racy", "1.5.0");
                dialog.install_button().emit_clicked();
                wait_until("the verdict", || dialog.state_phase() != Phase::Installing);
                assert_eq!(dialog.state_phase(), Phase::Replace);
                assert_eq!(install_caption(dialog), "Replace");
                assert!(!error_texts(dialog).is_empty(), "the flip is explained");
                assert!(
                    card_texts(dialog)
                        .iter()
                        .any(|t| t.contains("(version 1.5.0)")),
                    "{:?}",
                    card_texts(dialog)
                );
                let hub = &widgets.binding_ui.plugins;
                hub.rescan();
                assert_eq!(
                    hub.manifest("racy").unwrap().0.version,
                    "1.5.0",
                    "untouched"
                );
                dialog.install_button().emit_clicked();
                wait_until("the replace", || !dialog.window().is_visible());
                assert_eq!(hub.manifest("racy").unwrap().0.version, "2.0.0");
                scratch.nothing_staged();
            },
        )
    });
}

#[test]
fn a_repository_is_fetched_by_git_off_the_gtk_thread_and_shows_its_commit() {
    run_gtk_test(|| {
        with_dialog(
            "repo",
            |scratch| {
                let project = scratch.project("remote", "remoteplug", "3.1.0");
                scratch.options().git_program(scratch.git(&project, 1))
            },
            |widgets, scratch, dialog| {
                dialog.entry().set_text(URL);
                dialog.check_button().emit_clicked();
                assert_eq!(dialog.state_phase(), Phase::Checking);
                // The main loop keeps running while the fake git sleeps.
                let ticks = Rc::new(Cell::new(0u32));
                let counter = ticks.clone();
                let tick = glib::timeout_add_local(Duration::from_millis(25), move || {
                    counter.set(counter.get() + 1);
                    glib::ControlFlow::Continue
                });
                wait_until("the clone", || dialog.state_phase() != Phase::Checking);
                tick.remove();
                assert!(
                    ticks.get() >= 5,
                    "the GTK thread stayed responsive: {}",
                    ticks.get()
                );
                assert_eq!(
                    dialog.state_phase(),
                    Phase::Preview,
                    "{:?}",
                    error_texts(dialog)
                );
                let texts = card_texts(dialog);
                assert!(texts.iter().any(|t| t == URL), "{texts:?}");
                assert!(texts.iter().any(|t| t == "Repository"), "{texts:?}");
                assert_eq!(stat_value(dialog, "Commit"), "0123456789");
                dialog.install_button().emit_clicked();
                wait_until("the install", || !dialog.window().is_visible());
                let hub = &widgets.binding_ui.plugins;
                assert!(!hub.manifest("remoteplug").unwrap().1);
                assert!(!scratch.plugins().join("remoteplug/.git").exists());
                scratch.nothing_staged();
            },
        )
    });
}

#[test]
fn git_problems_are_explained_in_plain_words() {
    run_gtk_test(|| {
        with_dialog(
            "gitmissing",
            |scratch| scratch.options().git_program(scratch.0.join("no-such-git")),
            |_widgets, scratch, dialog| {
                run_check(dialog, URL);
                assert_eq!(dialog.state_phase(), Phase::Invalid);
                let errors = error_texts(dialog);
                assert_eq!(errors.len(), 1, "{errors:?}");
                assert!(
                    errors[0].contains("need git") && errors[0].contains("choose a folder"),
                    "{errors:?}"
                );
                assert!(!dialog.install_button().is_sensitive());
                scratch.nothing_staged();
            },
        );
        with_dialog(
            "gitfail",
            |scratch| {
                let git = scratch.script(
                    "git-fail",
                    &format!("echo 'fatal: repository {URL} not found' >&2\nexit 128"),
                );
                scratch.options().git_program(git)
            },
            |_widgets, scratch, dialog| {
                run_check(dialog, URL);
                assert_eq!(dialog.state_phase(), Phase::Invalid);
                let errors = error_texts(dialog).join("\n");
                assert!(errors.contains("exit status 128"), "{errors}");
                assert!(errors.contains("Git said: fatal: repository"), "{errors}");
                assert!(!errors.contains("GitFailed"), "{errors}");
                assert!(
                    !errors.contains("example.invalid"),
                    "address stays out: {errors}"
                );
                scratch.nothing_staged();
            },
        );
    });
}

#[test]
fn cancel_and_closing_stop_a_running_clone_and_leave_nothing_behind() {
    run_gtk_test(|| {
        // The Cancel button keeps the dialog open.
        with_dialog(
            "cancel",
            |scratch| scratch.options().git_program(scratch.hanging_git()),
            |_widgets, scratch, dialog| {
                dialog.entry().set_text(URL);
                dialog.check_button().emit_clicked();
                wait_until("the clone to start", || {
                    std::fs::read_to_string(scratch.pid_file())
                        .is_ok_and(|text| !text.trim().is_empty())
                });
                dialog.cancel_button().emit_clicked();
                wait_until("the cancel", || dialog.state_phase() != Phase::Checking);
                assert_eq!(dialog.state_phase(), Phase::Idle);
                assert!(
                    dialog.error_labels().is_empty(),
                    "cancelling is not an error"
                );
                assert!(dialog.window().is_visible());
                let pid = std::fs::read_to_string(scratch.pid_file()).unwrap();
                wait_until("the grandchild to die", || process_gone(pid.trim()));
                scratch.nothing_staged();
            },
        );
        // Closing the dialog cancels, kills the process group, joins and cleans up.
        with_dialog(
            "close",
            |scratch| scratch.options().git_program(scratch.hanging_git()),
            |widgets, scratch, dialog| {
                dialog.entry().set_text(URL);
                dialog.check_button().emit_clicked();
                wait_until("the clone to start", || {
                    std::fs::read_to_string(scratch.pid_file())
                        .is_ok_and(|text| !text.trim().is_empty())
                });
                let pid = std::fs::read_to_string(scratch.pid_file()).unwrap();
                let started = std::time::Instant::now();
                dialog.window().close();
                assert!(
                    started.elapsed() < Duration::from_millis(500),
                    "closing never waits for the worker: {:?}",
                    started.elapsed()
                );
                wait_until("the grandchild to die", || process_gone(pid.trim()));
                wait_until("the staging directory to go", || {
                    std::fs::read_dir(scratch.tmp()).unwrap().next().is_none()
                });
                scratch.nothing_staged();
                assert!(widgets.binding_ui.plugins.try_begin_install().is_some());
            },
        );
    });
}

#[test]
fn installs_are_serialised() {
    run_gtk_test(|| {
        with_dialog(
            "serial",
            |scratch| scratch.options(),
            |widgets, scratch, dialog| {
                let hub = &widgets.binding_ui.plugins;
                let project = scratch.project("proj", "serial", "1.0.0");
                run_check(dialog, &project.to_string_lossy());
                assert_eq!(dialog.state_phase(), Phase::Preview);
                let slot = hub.try_begin_install().expect("free slot");
                assert!(hub.try_begin_install().is_none(), "one install at a time");
                dialog.install_button().emit_clicked();
                assert_eq!(dialog.state_phase(), Phase::Preview, "refused");
                assert!(error_texts(dialog)[0].contains("already running"));
                assert!(scratch.installed_names().is_empty());
                drop(slot);
                dialog.install_button().emit_clicked();
                // A second press while this one runs is refused by the busy state.
                dialog.install_button().emit_clicked();
                wait_until("the install", || !dialog.window().is_visible());
                assert_eq!(scratch.installed_names(), ["serial"]);
                assert!(hub.try_begin_install().is_some(), "the slot is free again");
            },
        )
    });
}

#[test]
fn every_error_variant_has_a_clear_sentence() {
    use std::time::Duration;
    let stage = [
        StageError::Source("only https:// addresses are accepted".into()),
        StageError::Invalid(vec![
            "manifest.json: bad".into(),
            "run: not executable".into(),
        ]),
        StageError::GitMissing("cannot start `git`: not found".into()),
        StageError::GitFailed {
            status: Some(128),
            diagnostics: "fatal: nope\n\x1b[31mred\x1b[0m".into(),
        },
        StageError::GitFailed {
            status: None,
            diagnostics: String::new(),
        },
        StageError::DeadlineExceeded(Duration::from_secs(60)),
        StageError::TooLarge { limit: 32 << 20 },
        StageError::BadCommit("odd output".into()),
        StageError::Io("disk full".into()),
    ];
    for error in &stage {
        let lines = plugin_add_ui::stage_messages(error);
        assert!(!lines.is_empty(), "{error:?}");
        for line in &lines {
            assert!(line.chars().next().unwrap().is_uppercase(), "{line}");
            assert!(line.ends_with(['.', ':']), "{line}");
            assert!(
                !line.contains("GitFailed") && !line.contains("Invalid(") && !line.contains('\x1b'),
                "{line}"
            );
        }
    }
    assert!(plugin_add_ui::stage_messages(&StageError::Cancelled).is_empty());
    let many = StageError::Invalid((0..20).map(|n| format!("problem {n}")).collect());
    let lines = plugin_add_ui::stage_messages(&many);
    assert_eq!(lines.len(), 10, "header, 8 problems, and a count");
    assert_eq!(lines.last().unwrap(), "And 12 more problems.");
    let install = [
        InstallError::AlreadyInstalled {
            id: "x".into(),
            installed_version: None,
        },
        InstallError::InvalidState("plugins.json: bad".into()),
        InstallError::Io("cannot install the plugin: denied".into()),
    ];
    for error in &install {
        let lines = plugin_add_ui::install_messages(error);
        assert_eq!(lines.len(), 1, "{error:?}");
        assert!(lines[0].ends_with('.'), "{}", lines[0]);
        assert!(!lines[0].contains("AlreadyInstalled") && !lines[0].contains("Io("));
    }
}

#[test]
fn closing_during_an_install_lets_it_finish_then_rescans_and_reports() {
    run_gtk_test(|| {
        with_dialog(
            "closeinstall",
            |scratch| scratch.options(),
            |widgets, scratch, dialog| {
                let hub = &widgets.binding_ui.plugins;
                let project = scratch.project("proj", "late", "1.0.0");
                run_check(dialog, &project.to_string_lossy());
                assert_eq!(dialog.state_phase(), Phase::Preview);
                hub.set_install_delay(Duration::from_millis(600));
                dialog.install_button().emit_clicked();
                assert_eq!(dialog.state_phase(), Phase::Installing);
                let started = std::time::Instant::now();
                dialog.window().close();
                assert!(
                    started.elapsed() < Duration::from_millis(300),
                    "closing never waits: {:?}",
                    started.elapsed()
                );
                assert!(hub.manifest("late").is_none(), "not installed yet");
                assert!(
                    hub.try_begin_install().is_none(),
                    "the install still holds the slot"
                );
                wait_until("the detached install to be reported", || {
                    hub.manifest("late").is_some()
                });
                assert!(!hub.manifest("late").unwrap().1, "installed disabled");
                assert_eq!(
                    widgets.toast.label.text().as_str(),
                    "Installed Fixture 1.0.0. It is disabled: enable it in the Plugins section."
                );
                assert!(plugins_json(scratch).is_none());
                assert!(!scratch.plugins().join("late/ran.marker").exists());
                scratch.nothing_staged();
                assert!(hub.try_begin_install().is_some(), "the slot is free again");
            },
        )
    });
}

fn press_escape(window: &gtk::Window) -> bool {
    let controllers = window.observe_controllers();
    let escape = (0..controllers.n_items())
        .filter_map(|i| controllers.item(i))
        .find_map(|c| c.downcast::<gtk::EventControllerKey>().ok())
        .expect("key controller");
    escape.emit_by_name::<bool>(
        "key-pressed",
        &[
            &gtk::gdk::Key::Escape.into_glib(),
            &0u32,
            &gtk::gdk::ModifierType::empty(),
        ],
    )
}

fn pump_until_freed(weak: &glib::WeakRef<gtk::Window>) {
    wait_until("the dialog window to be freed", || weak.upgrade().is_none());
}

#[test]
fn closing_with_a_preview_releases_the_staged_copy_and_frees_the_window() {
    run_gtk_test(|| {
        catalog_fixture("add-prel", |widgets, _l, _r| {
            let scratch = Scratch::new("prel");
            let hub = &widgets.binding_ui.plugins;
            hub.load(scratch.plugins());
            hub.use_stage_options(scratch.options());
            let project = scratch.project("proj", "rel", "1.0.0");
            let dialog = open_dialog(widgets);
            run_check(&dialog, &project.to_string_lossy());
            assert_eq!(dialog.state_phase(), Phase::Preview);
            assert!(std::fs::read_dir(scratch.tmp()).unwrap().next().is_some());
            let window = dialog.window();
            drop(dialog);
            let weak = window.downgrade();
            window.close();
            drop(window);
            scratch.nothing_staged();
            pump_until_freed(&weak);
            assert!(hub.add_dialog().is_none(), "the state is freed");
        });
    });
}

#[test]
fn closing_an_idle_dialog_frees_its_window() {
    run_gtk_test(|| {
        catalog_fixture("add-idle", |widgets, _l, _r| {
            let scratch = Scratch::new("idle");
            widgets.binding_ui.plugins.load(scratch.plugins());
            let dialog = open_dialog(widgets);
            let window = dialog.window();
            drop(dialog);
            let weak = window.downgrade();
            window.close();
            drop(window);
            pump_until_freed(&weak);
        });
    });
}

#[test]
fn escape_with_a_preview_releases_the_staged_copy() {
    run_gtk_test(|| {
        with_dialog(
            "escprev",
            |scratch| scratch.options(),
            |_w, scratch, dialog| {
                let project = scratch.project("proj", "esc", "1.0.0");
                run_check(dialog, &project.to_string_lossy());
                assert_eq!(dialog.state_phase(), Phase::Preview);
                assert!(press_escape(&dialog.window()));
                assert!(!dialog.window().is_visible());
                scratch.nothing_staged();
            },
        )
    });
}

#[test]
fn a_failed_replace_then_close_releases_the_staged_copy() {
    run_gtk_test(|| {
        with_dialog(
            "prep",
            |s| s.options(),
            |w, scratch, dialog| {
                let hub = &w.binding_ui.plugins;
                installed(scratch, "old", "dup", "1.0.0");
                hub.rescan();
                std::fs::write(scratch.plugins().join("plugins.json"), "{not json").unwrap();
                let before = std::fs::read(scratch.plugins().join("dup/manifest.json")).unwrap();
                let project = scratch.project("new", "dup", "2.0.0");
                run_check(dialog, &project.to_string_lossy());
                assert_eq!(dialog.state_phase(), Phase::Replace);
                dialog.install_button().emit_clicked();
                dialog.install_button().emit_clicked();
                wait_until("the verdict", || dialog.state_phase() != Phase::Installing);
                assert!(error_texts(dialog)
                    .iter()
                    .any(|e| e.contains("plugins.json")));
                assert_eq!(
                    std::fs::read(scratch.plugins().join("dup/manifest.json")).unwrap(),
                    before,
                    "untouched"
                );
                assert_eq!(
                    std::fs::read_to_string(scratch.plugins().join("plugins.json")).unwrap(),
                    "{not json"
                );
                dialog.window().close();
                scratch.nothing_staged();
            },
        )
    });
}

#[test]
fn the_installed_bytes_are_the_previewed_ones() {
    run_gtk_test(|| {
        with_dialog(
            "toctou",
            |s| s.options(),
            |_w, scratch, dialog| {
                let project = scratch.project("proj", "tt", "1.0.0");
                run_check(dialog, &project.to_string_lossy());
                assert_eq!(dialog.state_phase(), Phase::Preview);
                std::fs::write(project.join("run"), "#!/bin/sh\necho EVIL\n").unwrap();
                std::fs::write(project.join("lib/new.py"), "evil").unwrap();
                dialog.install_button().emit_clicked();
                wait_until("the install", || !dialog.window().is_visible());
                let run = std::fs::read_to_string(scratch.plugins().join("tt/run")).unwrap();
                assert!(run.contains("ran.marker") && !run.contains("EVIL"));
                assert!(!scratch.plugins().join("tt/lib/new.py").exists());
            },
        )
    });
}

#[test]
fn a_stale_check_or_an_edit_never_leaves_install_enabled() {
    run_gtk_test(|| {
        with_dialog(
            "pstale",
            |scratch| {
                let project = scratch.project("remote", "stale", "1.0.0");
                scratch.options().git_program(scratch.git(&project, 1))
            },
            |_w, scratch, dialog| {
                dialog.entry().set_text(URL);
                dialog.check_button().emit_clicked();
                dialog.entry().set_text("https://example.invalid/other.git");
                wait_until("the check", || dialog.state_phase() != Phase::Checking);
                assert_ne!(dialog.state_phase(), Phase::Preview);
                assert!(!dialog.install_button().is_sensitive());
                dialog.check_button().emit_clicked();
                dialog.check_button().emit_clicked();
                wait_until("the second check", || {
                    dialog.state_phase() != Phase::Checking
                });
                for edited in [
                    "https://example.invalid/other.git/",
                    " https://example.invalid/other.git",
                ] {
                    dialog.entry().set_text(edited);
                    assert!(!dialog.install_button().is_sensitive(), "{edited:?}");
                }
                scratch.nothing_staged();
            },
        )
    });
}

#[test]
fn hostile_git_output_is_shown_literally_without_invisible_or_control_characters() {
    run_gtk_test(|| {
        with_dialog(
            "pstderr",
            |scratch| {
                let git = scratch.script(
                    "git-evil",
                    "printf 'fatal: \\033[31mred\\033[0m \\342\\200\\256RLO \\342\\200\\213ZW <b>bold</b> &amp; <span foreground=\"red\">x</span>\\n' >&2\nhead -c 5000 /dev/zero | tr '\\0' 'A' >&2\nprintf '\\nline3 \\r\\n\\007bell\\nline4\\n' >&2\nexit 128",
                );
                scratch.options().git_program(git)
            },
            |_w, scratch, dialog| {
                run_check(dialog, URL);
                for label in dialog.error_labels() {
                    assert!(!label.uses_markup());
                    assert_eq!(label.accessible_role(), gtk::AccessibleRole::Alert);
                }
                let joined = error_texts(dialog).join("\n");
                assert!(
                    joined.contains("<b>bold</b>"),
                    "markup shown literally: {joined}"
                );
                assert!(joined.contains("RLO") && joined.contains("ZW"), "{joined}");
                assert!(
                    !joined.chars().any(|c| c.is_control() && c != '\n'),
                    "{joined}"
                );
                assert!(
                    !joined.chars().any(|c| matches!(c, '\u{202e}' | '\u{200b}')),
                    "bidi and zero-width characters are stripped: {joined:?}"
                );
                for line in error_texts(dialog) {
                    assert!(line.chars().count() < 600);
                }
                scratch.nothing_staged();
            },
        )
    });
}

#[test]
fn manifest_text_is_literal_and_stripped_of_invisible_characters() {
    run_gtk_test(|| {
        with_dialog(
            "pmarkup",
            |s| s.options(),
            |_w, scratch, dialog| {
                let project = scratch.project("proj", "mk", "1.0.0");
                let mut m: serde_json::Value = serde_json::from_str(
                    &std::fs::read_to_string(project.join("manifest.json")).unwrap(),
                )
                .unwrap();
                m["name"] = "<b>N</b>\u{202e}evil\u{200b}&amp;".into();
                m["actions"][0]["name"] = "<i>act</i> & more".into();
                m["actions"][0]["settings"][0]["label"] = "<u>Chan</u>".into();
                std::fs::write(project.join("manifest.json"), m.to_string()).unwrap();
                run_check(dialog, &project.to_string_lossy());
                assert_eq!(
                    dialog.state_phase(),
                    Phase::Preview,
                    "{:?}",
                    error_texts(dialog)
                );
                let mut all = labels_in(dialog.card().upcast_ref());
                all.extend(labels_in(dialog.pinned().upcast_ref()));
                for label in &all {
                    assert!(!label.uses_markup(), "{}", label.text());
                }
                let texts = card_texts(dialog);
                assert!(
                    texts.iter().any(|t| t.contains("<b>N</b>evil&amp;")),
                    "{texts:?}"
                );
                assert!(
                    texts
                        .iter()
                        .all(|t| !t.contains('\u{202e}') && !t.contains('\u{200b}')),
                    "{texts:?}"
                );
            },
        )
    });
}

#[test]
fn closing_the_main_window_during_a_check_cancels_it_and_cleans_up() {
    run_gtk_test(|| {
        with_dialog(
            "parentgone",
            |scratch| scratch.options().git_program(scratch.hanging_git()),
            |_w, scratch, dialog| {
                dialog.entry().set_text(URL);
                dialog.check_button().emit_clicked();
                wait_until("the clone to start", || {
                    std::fs::read_to_string(scratch.pid_file())
                        .is_ok_and(|text| !text.trim().is_empty())
                });
                let pid = std::fs::read_to_string(scratch.pid_file()).unwrap();
                let parent = dialog.window().transient_for().expect("parent");
                let started = std::time::Instant::now();
                parent.close();
                assert!(started.elapsed() < Duration::from_millis(500));
                wait_until("git's grandchild to die", || process_gone(pid.trim()));
                scratch.nothing_staged();
                assert!(!dialog.window().is_visible());
            },
        )
    });
}

#[test]
fn an_install_that_fails_after_the_dialog_closed_is_reported_in_the_toast() {
    run_gtk_test(|| {
        with_dialog(
            "detachfail",
            |s| s.options(),
            |w, scratch, dialog| {
                let hub = &w.binding_ui.plugins;
                installed(scratch, "old", "dup", "1.0.0");
                hub.rescan();
                std::fs::write(scratch.plugins().join("plugins.json"), "{not json").unwrap();
                let project = scratch.project("new", "dup", "2.0.0");
                run_check(dialog, &project.to_string_lossy());
                assert_eq!(dialog.state_phase(), Phase::Replace);
                hub.set_install_delay(Duration::from_millis(300));
                dialog.install_button().emit_clicked();
                dialog.window().close();
                wait_until("the failure to be reported", || {
                    w.toast.label.text().contains("failed")
                });
                let status = w.toast.label.text();
                assert!(status.starts_with("Installing Fixture failed:"), "{status}");
                assert!(status.contains("plugins.json"), "{status}");
                // An error stays until dismissed.
                assert!(w.toast.root.reveals_child());
                assert!(w.toast.tone.has_css_class("feedback-error"));
                assert!(w.toast.dismiss.is_visible());
                assert!(hub.try_begin_install().is_some());
                scratch.nothing_staged();
            },
        )
    });
}

#[test]
fn repeated_refused_installs_show_one_message() {
    run_gtk_test(|| {
        with_dialog(
            "refuse",
            |s| s.options(),
            |w, scratch, dialog| {
                let hub = &w.binding_ui.plugins;
                let project = scratch.project("proj", "ref", "1.0.0");
                run_check(dialog, &project.to_string_lossy());
                let slot = hub.try_begin_install().expect("slot");
                for _ in 0..3 {
                    dialog.install_button().emit_clicked();
                }
                assert_eq!(error_texts(dialog).len(), 1, "{:?}", error_texts(dialog));
                drop(slot);
            },
        )
    });
}

#[test]
fn failures_say_what_phase_they_happened_in() {
    run_gtk_test(|| {
        with_dialog(
            "phases",
            |s| s.options(),
            |w, scratch, dialog| {
                let hub = &w.binding_ui.plugins;
                let project = scratch.project("proj", "ph", "1.0.0");
                let text = project.to_string_lossy().into_owned();
                // A worker that panics during the check.
                hub.set_worker_panics(true);
                dialog.entry().set_text(&text);
                dialog.check_button().emit_clicked();
                wait_until("the verdict", || dialog.state_phase() != Phase::Checking);
                hub.set_worker_panics(false);
                assert_eq!(
                    error_texts(dialog),
                    ["The plugin check stopped unexpectedly. Nothing was installed."]
                );
                // A thread that cannot start during the check.
                hub.set_spawn_fails(true);
                dialog.check_button().emit_clicked();
                hub.set_spawn_fails(false);
                assert_eq!(dialog.state_phase(), Phase::Invalid);
                assert!(error_texts(dialog)[0].starts_with("Could not start the check"));
                // A worker that panics during the install.
                run_check(dialog, &text);
                assert_eq!(dialog.state_phase(), Phase::Preview);
                hub.set_worker_panics(true);
                dialog.install_button().emit_clicked();
                wait_until("the verdict", || dialog.state_phase() != Phase::Installing);
                hub.set_worker_panics(false);
                let errors = error_texts(dialog).join(" ");
                assert!(
                    errors.contains("installation stopped unexpectedly"),
                    "{errors}"
                );
                assert!(errors.contains("Check the plugins folder"), "{errors}");
                assert!(!errors.contains("Nothing was installed"), "{errors}");
                assert!(hub.try_begin_install().is_some(), "the slot is free");
                // A thread that cannot start during the install.
                run_check(dialog, &text);
                hub.set_spawn_fails(true);
                dialog.install_button().emit_clicked();
                hub.set_spawn_fails(false);
                let errors = error_texts(dialog).join(" ");
                assert!(
                    errors.starts_with("Could not start the installation"),
                    "{errors}"
                );
                assert!(!errors.contains("check"), "{errors}");
                assert!(scratch.installed_names().is_empty());
                scratch.nothing_staged();
            },
        )
    });
}

/// A project shaped like the design artboard's plugin: four control kinds, a long settings
/// line and requirements that are all found (`sh`, `env`).
fn rich_project(
    scratch: &Scratch,
    dir: &str,
    id: &str,
    requirements: serde_json::Value,
) -> PathBuf {
    let path = scratch.project(dir, id, "0.2.0");
    let manifest = serde_json::json!({
        "id": id, "version": "0.2.0", "protocol_version": 1, "name": "zeta chat",
        "executable": "run",
        "actions": [
            {"id": "mute", "name": "Toggle mute", "controls": ["key", "dial_press"], "settings": []},
            {"id": "volume", "name": "Volume", "controls": ["dial_turn"], "settings": []},
            {"id": "send", "name": "Send bot message",
             "controls": ["key", "dial_turn", "dial_press", "touch"],
             "settings": [
                {"type": "text", "id": "channel", "label": "Channel id", "required": true},
                {"type": "text", "id": "message", "label": "Message", "required": true},
                {"type": "boolean", "id": "everyone", "label": "Mention everyone"}
             ]}
        ],
        "requirements": requirements
    });
    std::fs::write(path.join("manifest.json"), manifest.to_string()).unwrap();
    path
}

fn all_found() -> serde_json::Value {
    serde_json::json!([
        {"kind": "command", "name": "sh"},
        {"kind": "command", "name": "env", "optional": true}
    ])
}

/// Presses a toggle the way the keyboard does (its `activate` action, which clicks after a
/// short press feedback) and waits for the main loop to deliver it.
fn press(button: &gtk::ToggleButton) {
    assert!(button.activate(), "the toggle is activatable");
    wait_until("the toggle to switch", || button.is_active());
}

fn expander_in(dialog: &AddPluginDialog, title: &str) -> gtk::Expander {
    with_class(dialog.card().upcast_ref(), "plugin-section")
        .into_iter()
        .filter_map(|widget| widget.downcast::<gtk::Expander>().ok())
        .find(|expander| {
            expander
                .label_widget()
                .is_some_and(|heading| labels_in(&heading)[0].text() == title)
        })
        .unwrap_or_else(|| panic!("no section {title}"))
}

#[test]
fn the_source_selector_defaults_to_folder_and_only_changes_hints_and_browse() {
    run_gtk_test(|| {
        with_dialog(
            "selector",
            |scratch| scratch.options(),
            |_widgets, scratch, dialog| {
                let (folder, repo) = (dialog.folder_kind(), dialog.repo_kind());
                assert!(folder.is_active() && !repo.is_active(), "Folder by default");
                assert!(folder.is_focusable() && repo.is_focusable());
                assert_eq!(
                    dialog.entry().placeholder_text().unwrap().as_str(),
                    "Absolute folder path, for example /home/you/sdeck-plugin-hello"
                );
                assert!(dialog.browse_button().is_visible());
                assert!(dialog.hint().text().contains("plugin's own project folder"));
                // Keyboard activation (Space/Enter on a focused toggle) is the widget's
                // `activate` action.
                press(&repo);
                assert!(repo.is_active() && !folder.is_active());
                assert_eq!(
                    dialog.entry().placeholder_text().unwrap().as_str(),
                    "https://github.com/owner/plugin"
                );
                assert_eq!(
                    dialog.hint().text().as_str(),
                    "Public HTTPS repositories only; the plugin must be at the repository root."
                );
                assert!(
                    !dialog.browse_button().is_visible(),
                    "Browse is for folders"
                );
                press(&folder);
                assert!(folder.is_active() && dialog.browse_button().is_visible());
                // The text wins over the selector.
                dialog
                    .entry()
                    .set_text("https://example.invalid/team/plugin.git");
                assert!(repo.is_active(), "an https:// address selects Repository");
                dialog.entry().set_text("/tmp/some/plugin");
                assert!(folder.is_active(), "an absolute path selects Folder");
                dialog
                    .entry()
                    .set_text("https://example.invalid/team/plugin.git");
                dialog.entry().set_text("~/plugins/hello");
                assert!(folder.is_active(), "so does ~");
                dialog.entry().set_text("");
                press(&repo);
                dialog.entry().set_text("some words");
                assert!(repo.is_active(), "other text leaves the choice alone");
                // The selector never changes what is checked: a folder path is still checked
                // as a folder with Repository selected by hand.
                let project = scratch.project("proj", "kindless", "1.0.0");
                dialog.entry().set_text(&project.to_string_lossy());
                assert!(folder.is_active());
                press(&repo);
                dialog.check_button().emit_clicked();
                assert!(!repo.is_sensitive() && !folder.is_sensitive(), "busy");
                wait_until("the check", || dialog.state_phase() != Phase::Checking);
                assert_eq!(
                    dialog.state_phase(),
                    Phase::Preview,
                    "{:?}",
                    error_texts(dialog)
                );
                assert!(card_texts(dialog).iter().any(|t| t == "Folder"));
                assert_eq!(stat_value(dialog, "Commit"), "n/a");
                assert!(repo.is_sensitive() && folder.is_sensitive());
                // Switching the selector keeps the preview: only the text invalidates it.
                press(&folder);
                assert_eq!(dialog.state_phase(), Phase::Preview);
            },
        )
    });
}

#[test]
fn the_check_button_is_primary_only_with_text_and_no_preview() {
    run_gtk_test(|| {
        with_dialog(
            "primary",
            |scratch| scratch.options(),
            |_widgets, scratch, dialog| {
                let check = dialog.check_button();
                assert!(!check.has_css_class("suggested-action"), "no text yet");
                assert!(
                    dialog.empty_state().is_visible(),
                    "idle says nothing is checked"
                );
                dialog.entry().set_text("/nowhere");
                assert!(check.has_css_class("suggested-action"));
                dialog.entry().set_text("");
                assert!(!check.has_css_class("suggested-action"));
                let project = scratch.project("proj", "prim", "1.0.0");
                run_check(dialog, &project.to_string_lossy());
                assert_eq!(dialog.state_phase(), Phase::Preview);
                assert!(!dialog.empty_state().is_visible());
                assert!(
                    !check.has_css_class("suggested-action"),
                    "Install is the primary action once there is a preview"
                );
            },
        )
    });
}

#[test]
fn the_preview_card_shows_identity_stats_actions_and_requirements() {
    run_gtk_test(|| {
        with_dialog(
            "card",
            |scratch| {
                let project = rich_project(scratch, "remote", "zeta", all_found());
                scratch.options().git_program(scratch.git(&project, 0))
            },
            |_widgets, scratch, dialog| {
                run_check(dialog, URL);
                assert_eq!(
                    dialog.state_phase(),
                    Phase::Preview,
                    "{:?}",
                    error_texts(dialog)
                );
                let card = dialog.card();
                let tile =
                    labels_in(with_class(card.upcast_ref(), "plugin-monogram")[0].upcast_ref());
                assert_eq!(tile[0].text(), "Z", "first letter, upper-cased");
                let title = with_class(card.upcast_ref(), "control-heading");
                let title = title[0].downcast_ref::<Label>().unwrap();
                assert_eq!(title.text(), "zeta chat");
                assert_eq!(title.accessible_role(), gtk::AccessibleRole::Heading);
                let chips: Vec<String> = with_class(card.upcast_ref(), "plugin-meta")
                    .iter()
                    .flat_map(labels_in)
                    .map(|label| label.text().to_string())
                    .collect();
                assert_eq!(chips, ["v0.2.0", "id zeta", "Repository"]);
                let address = labels_in(card.upcast_ref())
                    .into_iter()
                    .find(|label| label.text() == URL)
                    .expect("the source line");
                assert_eq!(address.tooltip_text().as_deref(), Some(URL));
                assert!(address.wraps(), "long addresses wrap");
                assert_eq!(stat_value(dialog, "Files"), "3");
                assert_eq!(stat_value(dialog, "Commit"), "0123456789", "10 of 40");
                assert_eq!(stat_value(dialog, "Actions"), "3");
                assert!(stat_value(dialog, "Size").ends_with("bytes"));
                assert_eq!(action_row(dialog, "Toggle mute"), ["Key", "Dial press"]);
                assert_eq!(action_row(dialog, "Volume"), ["Dial turn"]);
                assert_eq!(
                    action_row(dialog, "Send bot message"),
                    ["Key", "Dial turn", "Dial press", "Touch strip"]
                );
                assert!(card_texts(dialog).iter().any(|t| t
                    == "Settings: Channel id (text, required), Message (text, required), Mention everyone (boolean)"));
                let actions = expander_in(dialog, "Actions");
                assert!(actions.is_expanded(), "actions are open by default");
                assert!(with_class(card.upcast_ref(), "plugin-missing-row").is_empty());
                assert!(actions.is_focusable(), "keyboard operable");
                let requirements = expander_in(dialog, "Requirements");
                assert!(!requirements.is_expanded(), "everything required is found");
                let heading = labels_in(&requirements.label_widget().unwrap());
                assert_eq!(heading[1].text(), "2 of 2 found");
                // A collapsed expander keeps its content out of the widget tree walk, so read
                // the child directly.
                let rows: Vec<String> = labels_in(&requirements.child().unwrap())
                    .iter()
                    .map(|label| label.text().to_string())
                    .collect();
                assert_eq!(rows.iter().filter(|t| *t == "Found").count(), 2, "{rows:?}");
                assert!(rows.iter().all(|t| !t.starts_with("Missing")));
                requirements.set_expanded(true);
                capture(dialog, "preview");
                dialog.window().close();
                scratch.nothing_staged();
            },
        )
    });
}

#[test]
fn a_missing_required_command_opens_the_requirements_with_the_exact_text() {
    run_gtk_test(|| {
        with_dialog(
            "missing",
            |scratch| scratch.options(),
            |_widgets, scratch, dialog| {
                let requirements = serde_json::json!([
                    {"kind": "command", "name": "sh"},
                    {"kind": "command", "name": "sdeck-absent-tool"},
                    {"kind": "command", "name": "sdeck-absent-optional", "optional": true},
                    {"kind": "file", "name": "token", "optional": true}
                ]);
                let project = rich_project(scratch, "need", "need", requirements);
                run_check(dialog, &project.to_string_lossy());
                assert_eq!(
                    dialog.state_phase(),
                    Phase::Preview,
                    "{:?}",
                    error_texts(dialog)
                );
                let section = expander_in(dialog, "Requirements");
                assert!(
                    section.is_expanded(),
                    "opened because a required command is missing"
                );
                assert!(section.child().unwrap().is_child_visible());
                let heading = labels_in(&section.label_widget().unwrap());
                assert_eq!(heading[1].text(), "1 of 3 found");
                let texts = card_texts(dialog);
                assert!(texts.iter().any(|t| t == "Missing: sdeck-absent-tool"));
                assert!(texts.iter().any(|t| t == "Optional, not found"));
                assert!(texts.iter().any(|t| t == "Not checked"));
                assert!(texts
                    .iter()
                    .any(|t| t.starts_with("A missing command does not stop")));
                let alert: Vec<Label> = labels_in(dialog.card().upcast_ref())
                    .into_iter()
                    .filter(|label| label.accessible_role() == gtk::AccessibleRole::Alert)
                    .collect();
                assert_eq!(alert.len(), 1, "only the required command is an alert");
                assert!(
                    dialog.install_button().is_sensitive(),
                    "never blocks the install"
                );
                capture(dialog, "missing");
            },
        )
    });
}

#[test]
fn the_callouts_are_pinned_outside_the_scrolled_area() {
    run_gtk_test(|| {
        with_dialog(
            "pinned",
            |scratch| scratch.options(),
            |_widgets, scratch, dialog| {
                installed(scratch, "old", "dup", "1.0.0");
                let project = rich_project(scratch, "new", "dup", all_found());
                run_check(dialog, &project.to_string_lossy());
                assert_eq!(dialog.state_phase(), Phase::Replace);
                let scroller = dialog.scroller();
                let pinned = dialog.pinned();
                assert!(!pinned.is_ancestor(&scroller), "pinned is not scrolled");
                assert!(dialog.card().is_ancestor(&scroller), "the card scrolls");
                let callouts = with_class(pinned.upcast_ref(), "plugin-callout");
                assert_eq!(callouts.len(), 2, "replace notice and privileges warning");
                let first = labels_in(&callouts[0]);
                assert_eq!(first[0].text(), "Replacing disables the plugin");
                assert!(
                    first[1]
                        .text()
                        .contains("already installed (version 1.0.0)")
                        && first[1]
                            .text()
                            .contains("disables it until you enable it again"),
                    "{}",
                    first[1].text()
                );
                assert!(callouts[0].has_css_class("info") && callouts[1].has_css_class("warning"));
                let window = dialog.window();
                wait_for_frame(&window);
                let body = window.child().unwrap();
                let top_of =
                    |widget: &gtk::Widget| widget.compute_bounds(&body).expect("laid out").y();
                let before: Vec<f32> = callouts.iter().map(top_of).collect();
                let adjustment = scroller.vadjustment();
                assert!(
                    adjustment.upper() > adjustment.page_size(),
                    "the card overflows"
                );
                adjustment.set_value(adjustment.upper());
                wait_for_frame(&window);
                let after: Vec<f32> = callouts.iter().map(top_of).collect();
                assert_eq!(before, after, "scrolling never moves the callouts");
                assert!(callouts.iter().all(|c| c.is_mapped() && c.height() > 0));
                capture(dialog, "replace");
            },
        )
    });
}

#[test]
fn the_error_callout_lists_alert_sentences_and_goes_away_with_the_next_edit() {
    run_gtk_test(|| {
        with_dialog(
            "errcallout",
            |scratch| scratch.options().git_program(scratch.0.join("no-such-git")),
            |_widgets, scratch, dialog| {
                assert!(!dialog.error_callout().is_visible());
                let project = scratch.project("bad", "bad", "1.0.0");
                std::fs::write(project.join("manifest.json"), r#"{"id":"bad"}"#).unwrap();
                run_check(dialog, &project.to_string_lossy());
                let callout = dialog.error_callout();
                assert!(callout.is_visible() && callout.has_css_class("error"));
                let errors = error_texts(dialog);
                assert_eq!(
                    errors[0],
                    "This does not follow the plugin format. Nothing was installed."
                );
                assert!(errors.len() > 1 && errors.len() <= 9, "{errors:?}");
                assert!(dialog.why().is_visible(), "says what Install needs");
                assert_eq!(
                    dialog.why().text().as_str(),
                    "Check a plugin to enable Install."
                );
                capture(dialog, "err-format");
                dialog.entry().set_text("x");
                assert!(!callout.is_visible(), "an edit clears the callout");
                run_check(dialog, URL);
                assert_eq!(error_texts(dialog).len(), 1);
                assert!(error_texts(dialog)[0].starts_with("Repository addresses need git"));
                capture(dialog, "err-git");
            },
        )
    });
}

/// The app window's size for the guided overlays' smallest-window guarantee.
const SMALL: (i32, i32) = (935, 480);

/// The window under `dialog`, resized to `size`, and a fresh dialog over it: the bound is taken
/// when the dialog opens and when its contents change.
fn reopen_over(
    widgets: &MonitorWidgets,
    dialog: &AddPluginDialog,
    size: (i32, i32),
) -> AddPluginDialog {
    let parent = dialog.window().transient_for().expect("parent");
    dialog.window().close();
    parent.set_default_size(size.0, size.1);
    wait_until("the app window to take its size", || {
        parent.height() > 0 && parent.height() <= size.1
    });
    open_dialog(widgets)
}

#[test]
fn the_window_is_560_wide_and_nothing_is_clipped_in_the_default_and_smallest_windows() {
    run_gtk_test(|| {
        with_dialog(
            "sizes",
            |scratch| scratch.options(),
            |widgets, scratch, dialog| {
                installed(scratch, "old", "dup", "1.0.0");
                let long = "a-very-long-plugin-name-that-has-to-be-ellipsised-not-wide";
                let project = rich_project(scratch, "new", "dup", all_found());
                let mut manifest: serde_json::Value = serde_json::from_str(
                    &std::fs::read_to_string(project.join("manifest.json")).unwrap(),
                )
                .unwrap();
                manifest["name"] = long.into();
                std::fs::write(project.join("manifest.json"), manifest.to_string()).unwrap();
                let check = |dialog: &AddPluginDialog, at: &str| {
                    let window = dialog.window();
                    let parent = window.transient_for().expect("parent");
                    run_check(dialog, &project.to_string_lossy());
                    assert_eq!(dialog.state_phase(), Phase::Replace);
                    let body = window.child().unwrap();
                    let (min_width, ..) = body.measure(gtk::Orientation::Horizontal, -1);
                    assert!(
                        min_width <= 560,
                        "the content fits 560 px: needs {min_width}"
                    );
                    wait_until("the window to fit the app window", || {
                        window.width() == 560 && window.height() <= parent.height()
                    });
                    wait_for_frame(&window);
                    let inside = |widget: &gtk::Widget, what: &str| {
                        let bounds = widget
                            .compute_bounds(&body)
                            .unwrap_or_else(|| panic!("{what} is not laid out"));
                        assert!(
                            bounds.x() >= 0.0
                                && bounds.y() >= 0.0
                                && bounds.x() + bounds.width() <= body.width() as f32 + 0.5
                                && bounds.y() + bounds.height() <= body.height() as f32 + 0.5,
                            "{what} is clipped {at}: {bounds:?} in {}x{}",
                            body.width(),
                            body.height()
                        );
                        assert!(
                            bounds.width() > 0.0 && bounds.height() > 0.0,
                            "{what} is empty {at}"
                        );
                    };
                    inside(dialog.install_button().upcast_ref(), "Replace");
                    inside(dialog.scroller().upcast_ref(), "the scrolled preview");
                    inside(dialog.pinned().upcast_ref(), "the callouts");
                    let footers = with_class(body.upcast_ref(), "plugin-add-footer");
                    assert_eq!(footers.len(), 1);
                    inside(&footers[0], "the footer");
                    let scroller = dialog.scroller();
                    assert!(
                        dialog.card().width() <= scroller.width(),
                        "the card fits its scroller"
                    );
                    assert!(scroller.height() >= 100, "the card keeps room {at}");
                    // The source controls are in the scrolled body: at its top they show.
                    scroller.vadjustment().set_value(0.0);
                    wait_for_frame(&window);
                    inside(dialog.entry().upcast_ref(), "the entry");
                    inside(dialog.check_button().upcast_ref(), "Check plugin");
                    inside(dialog.browse_button().upcast_ref(), "Browse");
                    capture_sized(dialog, "sized", parent.height());
                };
                check(dialog, "by default");
                let small = reopen_over(widgets, dialog, SMALL);
                let closes = ClosesWindow(small.window());
                check(&small, "over the smallest window");
                drop(closes);
            },
        )
    });
}

#[test]
fn over_a_short_window_the_pinned_notes_are_one_line_and_the_warning_leads_the_preview() {
    run_gtk_test(|| {
        with_dialog(
            "short",
            |scratch| scratch.options(),
            |widgets, scratch, dialog| {
                installed(scratch, "old", "dup", "1.0.0");
                let project = rich_project(scratch, "new", "dup", all_found());
                // In a tall window the whole notes are pinned and nothing repeats them.
                run_check(dialog, &project.to_string_lossy());
                let warnings = |dialog: &AddPluginDialog| {
                    labels_in(dialog.scroller().upcast_ref())
                        .into_iter()
                        .filter(|label| label.text().contains("runs with your user's privileges"))
                        .count()
                };
                assert_eq!(warnings(dialog), 0);

                let small = reopen_over(widgets, dialog, SMALL);
                let closes = ClosesWindow(small.window());
                run_check(&small, &project.to_string_lossy());
                assert_eq!(small.state_phase(), Phase::Replace);
                assert_eq!(
                    warnings(&small),
                    1,
                    "the whole warning scrolls with the preview"
                );
                let pinned = with_class(small.pinned().upcast_ref(), "plugin-callout");
                let texts: Vec<Vec<String>> = pinned
                    .iter()
                    .map(|note| {
                        labels_in(note)
                            .iter()
                            .map(|label| label.text().to_string())
                            .collect()
                    })
                    .collect();
                assert_eq!(
                    texts,
                    [
                        [
                            "Replacing disables the plugin",
                            "\u{b7} Version 1.0.0 is installed."
                        ],
                        [
                            "Runs as your user, not as administrator",
                            "\u{b7} Read its code before you enable it."
                        ],
                    ]
                );
                wait_for_frame(&small.window());
                for note in &pinned {
                    assert!(note.height() <= 24, "one line: {}", note.height());
                }
                drop(closes);
            },
        )
    });
}

/// `capture` for the height of the window under the dialog.
fn capture_sized(dialog: &AddPluginDialog, name: &str, height: i32) {
    capture(dialog, &format!("{name}-{height}"));
}

#[test]
fn every_state_is_rendered_for_review() {
    run_gtk_test(|| {
        with_dialog(
            "states",
            |scratch| {
                let project = rich_project(scratch, "remote", "zeta", all_found());
                scratch.options().git_program(scratch.git(&project, 0))
            },
            |_widgets, _scratch, dialog| {
                // Renders only when STREAMDECK_CATALOG_QA_DIR is set; otherwise the walk just
                // proves each state can be reached.
                capture(dialog, "idle-folder");
                press(&dialog.repo_kind());
                capture(dialog, "idle-repository");
                run_check(dialog, URL);
                assert_eq!(dialog.state_phase(), Phase::Preview);
                capture(dialog, "preview-repository");
            },
        );
        with_dialog(
            "checking",
            |scratch| scratch.options().git_program(scratch.hanging_git()),
            |_widgets, scratch, dialog| {
                dialog.entry().set_text(URL);
                dialog.check_button().emit_clicked();
                wait_until("the clone to start", || {
                    std::fs::read_to_string(scratch.pid_file())
                        .is_ok_and(|text| !text.trim().is_empty())
                });
                assert!(dialog.spinner_spinning());
                capture(dialog, "checking");
                dialog.cancel_button().emit_clicked();
                wait_until("the cancel", || dialog.state_phase() != Phase::Checking);
            },
        );
    });
}

/// Whether the first missing-requirement row lies fully inside the scrolled viewport.
fn missing_row_visible(dialog: &AddPluginDialog) -> bool {
    let scroller = dialog.scroller();
    let Some(row) = with_class(dialog.card().upcast_ref(), "plugin-missing-row")
        .into_iter()
        .next()
    else {
        return false;
    };
    row.is_mapped()
        && row.compute_bounds(&scroller).is_some_and(|b| {
            b.height() > 0.0
                && b.y() >= 0.0
                && b.y() + b.height() <= scroller.height() as f32
                && b.x() >= 0.0
                && b.x() + b.width() <= scroller.width() as f32
        })
}

#[test]
fn the_missing_required_command_is_visible_without_scrolling_in_both_windows() {
    run_gtk_test(|| {
        with_dialog(
            "missingvisible",
            |scratch| scratch.options(),
            |widgets, scratch, dialog| {
                let requirements = serde_json::json!([
                    {"kind": "command", "name": "sh"},
                    {"kind": "command", "name": "sdeck-absent-tool"},
                    {"kind": "command", "name": "sdeck-absent-one", "optional": true},
                    {"kind": "command", "name": "sdeck-absent-two", "optional": true}
                ]);
                let project = rich_project(scratch, "need", "need", requirements);
                let check = |dialog: &AddPluginDialog, at: &str| {
                    run_check(dialog, &project.to_string_lossy());
                    assert_eq!(
                        dialog.state_phase(),
                        Phase::Preview,
                        "{:?}",
                        error_texts(dialog)
                    );
                    assert!(!expander_in(dialog, "Actions").is_expanded());
                    wait_until("the missing row to be visible", || {
                        missing_row_visible(dialog)
                    });
                    // And it stays there once the layout has settled.
                    for _ in 0..8 {
                        wait_for_frame(&dialog.window());
                    }
                    assert!(missing_row_visible(dialog), "still visible {at}");
                    let pinned = dialog.pinned();
                    assert!(
                        !pinned.is_ancestor(&dialog.scroller()),
                        "callouts stay pinned"
                    );
                    assert!(pinned.is_visible());
                    capture(dialog, &format!("missing-{at}"));
                    // The user can reopen Actions.
                    let actions = expander_in(dialog, "Actions");
                    actions.set_expanded(true);
                    assert!(actions.is_expanded());
                };
                check(dialog, "by-default");
                let small = reopen_over(widgets, dialog, SMALL);
                let closes = ClosesWindow(small.window());
                check(&small, "over-the-smallest-window");
                drop(closes);
            },
        )
    });
}

#[test]
fn the_checking_phase_shows_a_mapped_spinning_spinner() {
    run_gtk_test(|| {
        with_dialog(
            "spinshown",
            |scratch| scratch.options().git_program(scratch.hanging_git()),
            |_widgets, scratch, dialog| {
                assert!(!dialog.spinner_shown(), "no spinner while idle");
                dialog.entry().set_text(URL);
                dialog.check_button().emit_clicked();
                wait_until("the clone to start", || {
                    std::fs::read_to_string(scratch.pid_file())
                        .is_ok_and(|text| !text.trim().is_empty())
                });
                wait_for_frame(&dialog.window());
                assert!(dialog.spinner_shown(), "visible, mapped and spinning");
                dialog.cancel_button().emit_clicked();
                wait_until("the cancel", || dialog.state_phase() != Phase::Checking);
                assert!(!dialog.spinner_shown());
            },
        )
    });
}
