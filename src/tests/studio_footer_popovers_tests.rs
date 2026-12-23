//! The sidebar footer's popovers (odd/tasks/guided-workspace.md T5 and T10: S1, S6, S9), each
//! built alone on a button in a test window: no plugin registry, no OBS, no stores. They are fed
//! plain data and everything is read from the realized widgets and the intents they report.
//!
//! `STREAMDECK_FOOTER_POPOVER_QA_DIR=<dir>` also saves dark and light captures for review.

use super::accessible_name;
use super::action_catalog_tests::ClosesWindow;
use super::preview_model_tests::{descendants_of, ExplicitLook};
use super::*;
use crate::plugin_ui::UNTRUSTED_WARNING;
use crate::studio::manage_plugins::{
    Activity, ManagePlugins, PluginEntry, PluginIntent, PluginsData, PresetEntry, PresetOutcome,
    RequirementEntry, SkippedFolder,
};
use crate::studio::obs_settings::{connected_sentence, ObsIntent, ObsOutcome, ObsSettings};
use crate::studio::sidebar::ObsState;
use gtk::{gdk, glib::translate::IntoGlib};
use sdeck_plus::obs::{ObsConfig, ObsStatus};
use sdeck_plus::plugins::{Requirement, RequirementKind};

/// The smallest window the three panels of the app allow.
const SMALL: (i32, i32) = (935, 480);
/// A password no widget may ever show.
const SECRET: &str = "s3cret-test-value";
const BAD_ADDRESS: &str = "OBS requires a local ws:// endpoint and bounded credentials";

// --- harness ---

/// A window with one button near its foot, where the sidebar's footer rows are.
struct Mounted {
    window: ApplicationWindow,
    anchor: Button,
    _closes: ClosesWindow,
}

fn mounted(size: (i32, i32)) -> Mounted {
    gtk::Settings::default()
        .expect("GTK settings")
        .set_gtk_enable_animations(false);
    let window = ApplicationWindow::builder()
        .default_width(size.0)
        .default_height(size.1)
        .build();
    install_style(&window);
    let column = GtkBox::new(Orientation::Vertical, 0);
    column.add_css_class("app-shell");
    let spacer = GtkBox::new(Orientation::Vertical, 0);
    spacer.set_vexpand(true);
    column.append(&spacer);
    let anchor = Button::with_label("Plugins");
    anchor.set_halign(gtk::Align::Start);
    anchor.set_margin_start(8);
    anchor.set_margin_bottom(80);
    column.append(&anchor);
    window.set_child(Some(&column));
    window.present();
    wait_for_frame(&window);
    let closes = ClosesWindow(window.clone().upcast());
    Mounted {
        window,
        anchor,
        _closes: closes,
    }
}

impl Mounted {
    fn focus(&self) -> Option<gtk::Widget> {
        gtk::prelude::GtkWindowExt::focus(&self.window)
    }

    fn focus_is_on(&self, widget: &impl IsA<gtk::Widget>) -> bool {
        self.focus()
            .is_some_and(|focus| focus == *widget.as_ref() || focus.is_ancestor(widget))
    }
}

/// Run the main loop until `done` holds, bounded.
fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let wake = glib::timeout_add_local(Duration::from_millis(20), || glib::ControlFlow::Continue);
    let started = std::time::Instant::now();
    while !done() {
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "timed out waiting for {what}"
        );
        glib::MainContext::default().iteration(true);
    }
    wake.remove();
}

/// Send Escape to `popover` as GTK would: its key controllers first, then its shortcut.
fn hit_escape(popover: &gtk::Popover) {
    let controllers = popover.observe_controllers();
    let items: Vec<glib::Object> = (0..controllers.n_items())
        .filter_map(|index| controllers.item(index))
        .collect();
    let taken = items
        .iter()
        .filter_map(|item| item.clone().downcast::<gtk::EventControllerKey>().ok())
        .any(|keys| {
            keys.emit_by_name::<bool>(
                "key-pressed",
                &[
                    &gdk::Key::Escape.into_glib(),
                    &0u32,
                    &gdk::ModifierType::empty(),
                ],
            )
        });
    if taken {
        return;
    }
    for item in items {
        let Ok(controller) = item.downcast::<gtk::ShortcutController>() else {
            continue;
        };
        for position in 0..controller.n_items() {
            let Some(shortcut) = controller
                .item(position)
                .and_then(|item| item.downcast::<gtk::Shortcut>().ok())
            else {
                continue;
            };
            if shortcut
                .trigger()
                .is_some_and(|trigger| trigger.to_str() == "Escape")
            {
                let action = shortcut.action().expect("the Escape action");
                action.activate(gtk::ShortcutActionFlags::empty(), popover, None);
                return;
            }
        }
    }
    panic!("nothing answers Escape");
}

/// The mapped widgets of type `T` under `root`: what the user can see.
fn shown<T: IsA<gtk::Widget> + glib::object::IsClass>(root: &impl IsA<gtk::Widget>) -> Vec<T> {
    descendants_of::<T>(root.as_ref())
        .into_iter()
        .filter(|widget| widget.is_mapped())
        .collect()
}

fn texts(root: &impl IsA<gtk::Widget>) -> Vec<String> {
    shown::<Label>(root)
        .iter()
        .map(|label| label.text().to_string())
        .collect()
}

fn says(root: &impl IsA<gtk::Widget>, text: &str) -> bool {
    texts(root).iter().any(|shown| shown == text)
}

/// The visible control of type `T` whose accessible name is `name`.
fn named<T: IsA<gtk::Widget> + IsA<gtk::Accessible> + glib::object::IsClass>(
    root: &impl IsA<gtk::Widget>,
    name: &str,
) -> T {
    shown::<T>(root)
        .into_iter()
        .find(|widget| accessible_name::label(widget, name).is_ok())
        .unwrap_or_else(|| panic!("no control named {name:?} in {:?}", texts(root)))
}

fn has_named<T: IsA<gtk::Widget> + IsA<gtk::Accessible> + glib::object::IsClass>(
    root: &impl IsA<gtk::Widget>,
    name: &str,
) -> bool {
    shown::<T>(root)
        .iter()
        .any(|widget| accessible_name::label(widget, name).is_ok())
}

fn button(root: &impl IsA<gtk::Widget>, name: &str) -> Button {
    named::<Button>(root, name)
}

/// The visible notes of the popover: their tone class and their words.
fn notes(root: &impl IsA<gtk::Widget>) -> Vec<(String, String)> {
    shown::<GtkBox>(root)
        .into_iter()
        .filter(|widget| widget.has_css_class("overlay-note"))
        .map(|note| {
            let tone = ["neutral", "info", "success", "warning", "error"]
                .into_iter()
                .find(|tone| note.has_css_class(tone))
                .unwrap_or_default();
            (tone.to_owned(), texts(&note).join(" "))
        })
        .collect()
}

fn note(tone: &str, words: &str) -> (String, String) {
    (tone.to_owned(), words.to_owned())
}

/// The labels of the popover's title area: its title and subtitle.
fn heading(popover: &gtk::Popover) -> Vec<String> {
    let header = descendants_of::<GtkBox>(popover.upcast_ref())
        .into_iter()
        .find(|widget| widget.has_css_class("overlay-header"))
        .expect("the header");
    texts(&header)
}

fn open_windows() -> usize {
    gtk::Window::list_toplevels()
        .iter()
        .filter(|widget| widget.is_visible())
        .count()
}

// --- plugin data ---

fn requirement(
    kind: RequirementKind,
    name: &str,
    version: Option<&str>,
    optional: bool,
    missing: bool,
) -> RequirementEntry {
    RequirementEntry {
        requirement: Requirement {
            kind,
            name: name.into(),
            description: (name == "wl-copy").then(|| "Copies the invite link.".to_owned()),
            version: version.map(str::to_owned),
            optional,
        },
        missing,
    }
}

fn preset(id: &str, name: &str, outcome: PresetOutcome) -> PresetEntry {
    PresetEntry {
        id: id.into(),
        name: name.into(),
        description: Some("Voice controls for a stream.".into()),
        outcome,
        binds: vec![
            "Sections 1-2 become one section".into(),
            "Key 1: Mute".into(),
            "Dial 1 turn: Volume".into(),
        ],
    }
}

fn creates(page: &str) -> String {
    format!(
        "Apply creates a new keypad page \u{201c}{page}\u{201d} and a new touch page in profile \u{201c}Base\u{201d}. No existing page is changed."
    )
}

const LACKS: &str = "Needs controls the Stream Deck Classic lacks: dial 1 and a touch strip.";

fn plugin(id: &str, name: &str, version: &str, enabled: bool) -> PluginEntry {
    PluginEntry {
        id: id.into(),
        name: name.into(),
        version: version.into(),
        enabled,
        folder: Some(format!("/data/sdeck-plus/plugins/{id}")),
        config_folder: None,
        requirements: Vec::new(),
        presets: Vec::new(),
    }
}

fn discord() -> PluginEntry {
    PluginEntry {
        config_folder: Some("/config/sdeck-plus/plugins/discord".into()),
        requirements: vec![
            requirement(
                RequirementKind::Command,
                "python3",
                Some(">= 3.8"),
                false,
                false,
            ),
            requirement(RequirementKind::Command, "pactl", None, false, true),
            requirement(RequirementKind::Command, "wl-copy", None, true, true),
            requirement(RequirementKind::Service, "Discord", None, true, false),
        ],
        presets: vec![preset(
            "streaming",
            "Streaming",
            PresetOutcome::Creates(creates("Streaming")),
        )],
        ..plugin("discord", "Discord", "1.2.0", true)
    }
}

fn hello() -> PluginEntry {
    PluginEntry {
        presets: vec![preset(
            "greetings",
            "Greetings",
            PresetOutcome::Creates(creates("Greetings")),
        )],
        ..plugin("hello", "Hello", "0.1.0", false)
    }
}

fn data() -> PluginsData {
    PluginsData {
        plugins: vec![discord(), hello()],
        problems: Vec::new(),
        skipped: Vec::new(),
        root: Some("/data/sdeck-plus/plugins".into()),
        removable: true,
    }
}

struct Plugins {
    mounted: Mounted,
    component: ManagePlugins,
    intents: Rc<RefCell<Vec<PluginIntent>>>,
}

fn plugins_with(size: (i32, i32), data: PluginsData) -> Plugins {
    let mounted = mounted(size);
    let intents: Rc<RefCell<Vec<PluginIntent>>> = Rc::default();
    let seen = intents.clone();
    let component = ManagePlugins::new(&mounted.anchor, move |intent| {
        seen.borrow_mut().push(intent);
    });
    component.set_data(data);
    Plugins {
        mounted,
        component,
        intents,
    }
}

impl Plugins {
    fn popover(&self) -> gtk::Popover {
        self.component.popover().clone()
    }

    fn open(&self) {
        self.mounted.anchor.grab_focus();
        self.component.open();
        let popover = self.popover();
        wait_until("the popover", || popover.is_mapped());
        wait_for_frame(&popover);
    }

    fn settle(&self) {
        wait_for_frame(&self.popover());
        wait_for_frame(&self.popover());
    }

    fn taken(&self) -> Vec<PluginIntent> {
        std::mem::take(&mut *self.intents.borrow_mut())
    }

    fn click(&self, name: &str) {
        button(&self.popover(), name).emit_clicked();
        if self.popover().is_mapped() {
            self.settle();
        }
    }

    fn switch(&self, name: &str) -> gtk::Switch {
        named::<gtk::Switch>(&self.popover(), name)
    }
}

// --- Manage plugins ---

#[test]
fn the_list_shows_every_plugin_with_its_switch_state_and_tools() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        let h = plugins_with((1150, 884), data());
        h.open();
        let popover = h.popover();
        assert_eq!(
            heading(&popover),
            [
                "Plugins",
                "Plugins add actions. Nothing runs until you turn one on."
            ]
        );
        for name in ["Discord", "Hello"] {
            assert!(says(&popover, name), "{name}");
        }
        assert!(says(&popover, "On") && says(&popover, "Off"));
        assert!(
            says(&popover, "Only enable plugins you trust."),
            "the plugin that is off"
        );
        assert_eq!(
            texts(&popover)
                .iter()
                .filter(|text| *text == "Only enable plugins you trust.")
                .count(),
            1
        );
        assert!(h.switch("Enable Discord").is_active());
        assert!(!h.switch("Enable Hello").is_active());
        assert_eq!(
            h.switch("Enable Hello").tooltip_text().as_deref(),
            Some("Off: nothing of it runs. Click to turn it on.")
        );
        assert_eq!(
            h.switch("Enable Discord").tooltip_text().as_deref(),
            Some("On: its actions can run. Click to turn it off.")
        );
        for name in ["Discord", "Hello"] {
            let details = button(&popover, &details_name(name));
            assert!(details.has_css_class("plugin-tool"));
            let remove = button(&popover, &format!("Remove plugin {name}"));
            assert!(remove.has_css_class("destructive-action"));
            assert!(remove
                .tooltip_text()
                .is_some_and(|text| text.starts_with("Remove plugin\u{2026}\n")));
        }
        assert!(button(&popover, &details_name("Discord")).has_css_class("plugin-warning"));
        assert!(!button(&popover, "Details of Hello").has_css_class("plugin-warning"));
        assert!(says(&popover, "Bindings"));
        let apply = button(&popover, "Apply preset Streaming");
        assert!(apply.is_sensitive());
        let off = button(&popover, "Apply preset Greetings");
        assert!(!off.is_sensitive());
        assert_eq!(
            off.tooltip_text().as_deref(),
            Some("Enable the plugin to apply.")
        );
        assert!(button(&popover, "Add plugin").is_sensitive());
        assert!(button(&popover, "Update plugins").is_sensitive());
        assert!(
            !has_named::<Button>(&popover, "Cancel"),
            "the list has no Cancel"
        );
        assert!(
            h.mounted.focus_is_on(&h.switch("Enable Discord")),
            "the focus starts on the first switch"
        );
        assert_eq!(h.taken(), [], "showing reports nothing");
    });
}

/// The accessible name of a plugin's Details button.
fn details_name(name: &str) -> String {
    if name == "Discord" {
        format!("Details of {name}, a required command is missing")
    } else {
        format!("Details of {name}")
    }
}

#[test]
fn the_switch_and_the_buttons_only_report_what_the_user_asked_for() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        let h = plugins_with((1150, 884), data());
        h.open();
        h.switch("Enable Hello").set_active(true);
        assert_eq!(
            h.taken(),
            [PluginIntent::SetEnabled {
                id: "hello".into(),
                enabled: true
            }]
        );
        // The window answers with fresh data: only then does the plugin read "On".
        assert!(says(&h.popover(), "Off"), "the component enables nothing");
        let mut enabled = data();
        enabled.plugins[1].enabled = true;
        h.switch("Enable Hello").grab_focus();
        h.component.set_data(enabled);
        h.settle();
        assert!(h.switch("Enable Hello").is_active() && !says(&h.popover(), "Off"));
        assert!(
            h.mounted.focus_is_on(&h.switch("Enable Hello")),
            "an update keeps the focus where it was"
        );
        assert_eq!(h.taken(), [], "showing data is not a change");

        // A refused change: the same data again, and why.
        h.switch("Enable Hello").set_active(false);
        assert_eq!(
            h.taken(),
            [PluginIntent::SetEnabled {
                id: "hello".into(),
                enabled: false
            }]
        );
        let mut enabled = data();
        enabled.plugins[1].enabled = true;
        h.component.set_data(enabled);
        h.component.set_activity(Activity::Failed(
            "Could not disable Hello: permission denied".into(),
        ));
        h.settle();
        assert!(h.switch("Enable Hello").is_active(), "back as it is");
        assert_eq!(
            notes(&h.popover()),
            [note("error", "Could not disable Hello: permission denied")]
        );

        h.click("Update plugins");
        assert_eq!(h.taken(), [PluginIntent::UpdatePlugins]);
        assert!(h.popover().is_mapped(), "the list stays for the result");

        h.click("Add plugin");
        assert_eq!(h.taken(), [PluginIntent::AddPlugin]);
        wait_until("it to close", || !h.popover().is_mapped());
        wait_until("the focus to come back", || {
            h.mounted.focus_is_on(&h.mounted.anchor)
        });

        let windows = open_windows();
        h.open();
        h.click("Remove plugin Hello");
        assert_eq!(h.taken(), [PluginIntent::Remove { id: "hello".into() }]);
        wait_until("it to close", || !h.popover().is_mapped());
        assert_eq!(
            open_windows(),
            windows,
            "the confirmation is the window's job"
        );

        let mut kept = data();
        kept.removable = false;
        h.component.set_data(kept);
        h.open();
        assert!(!has_named::<Button>(&h.popover(), "Remove plugin Hello"));
        assert!(!has_named::<Button>(&h.popover(), "Remove plugin Discord"));
    });
}

#[test]
fn update_plugins_is_busy_until_the_window_says_how_it_ended() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        let h = plugins_with((1150, 884), data());
        h.open();
        let update = button(&h.popover(), "Update plugins");
        update.grab_focus();
        h.component.set_activity(Activity::Updating);
        h.settle();
        let busy = button(&h.popover(), "Update plugins");
        assert!(!busy.is_sensitive(), "not twice at once");
        assert_eq!(texts(&busy), ["Updating\u{2026}"]);
        assert!(shown::<gtk::Spinner>(&busy)[0].is_spinning());

        h.component
            .set_activity(Activity::Succeeded("Plugins updated.".into()));
        h.settle();
        let done = button(&h.popover(), "Update plugins");
        assert!(done.is_sensitive());
        assert_eq!(texts(&done), ["Update plugins"]);
        assert!(shown::<gtk::Spinner>(&done).is_empty());
        assert_eq!(notes(&h.popover()), [note("success", "Plugins updated.")]);
        assert!(h.mounted.focus_is_on(&done), "the focus returns to it");

        h.component
            .set_activity(Activity::Failed("Could not read the folder.".into()));
        h.settle();
        assert_eq!(
            notes(&h.popover()),
            [note("error", "Could not read the folder.")]
        );

        // An old result is gone when the list is opened again.
        h.component.close();
        wait_until("it to close", || !h.popover().is_mapped());
        h.open();
        assert_eq!(notes(&h.popover()), []);
    });
}

#[test]
fn problems_skipped_folders_and_an_empty_list_are_said_in_words() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        let problem = "plugins.json is not valid JSON. Nothing is enabled and plugins cannot be enabled or disabled until plugins.json is repaired.";
        let mut broken = data();
        broken.problems = vec![problem.into()];
        broken.skipped = vec![
            SkippedFolder {
                folder: "old-recorder".into(),
                reason: "Invalid plugin manifest: unsupported protocol_version 2".into(),
            },
            SkippedFolder {
                folder: "draft".into(),
                reason: "Invalid plugin manifest: manifest.json is missing".into(),
            },
        ];
        let h = plugins_with((1150, 884), broken);
        h.open();
        assert_eq!(notes(&h.popover()), [note("error", problem)]);
        let skipped = button(&h.popover(), "2 plugin folders skipped");
        assert_eq!(
            skipped.tooltip_text().as_deref(),
            Some("Show why they were skipped")
        );
        skipped.grab_focus();
        h.click("2 plugin folders skipped");
        let popover = h.popover();
        assert_eq!(heading(&popover), ["2 plugin folders skipped"]);
        for text in [
            "old-recorder",
            "Invalid plugin manifest: unsupported protocol_version 2",
            "draft",
            "Invalid plugin manifest: manifest.json is missing",
            "These folders are in /data/sdeck-plus/plugins. Fix each manifest, then press Update plugins.",
        ] {
            assert!(says(&popover, text), "{text}: {:?}", texts(&popover));
        }
        assert!(!says(&popover, "Discord"), "a page of its own");
        assert!(h.mounted.focus_is_on(&button(&popover, "Back to Plugins")));
        h.click("Back to Plugins");
        assert!(says(&h.popover(), "Discord"));
        assert!(h
            .mounted
            .focus_is_on(&button(&h.popover(), "2 plugin folders skipped")));

        // Escape goes back one page, and from the list it closes.
        h.click("2 plugin folders skipped");
        hit_escape(&h.popover());
        h.settle();
        assert!(h.popover().is_mapped() && says(&h.popover(), "Discord"));
        hit_escape(&h.popover());
        wait_until("it to close", || !h.popover().is_mapped());

        let mut one = data();
        one.skipped = vec![SkippedFolder {
            folder: "draft".into(),
            reason: "No manifest.".into(),
        }];
        h.component.set_data(one);
        h.open();
        h.click("1 plugin folder skipped");
        assert!(says(
            &h.popover(),
            "This folder is in /data/sdeck-plus/plugins. Fix its manifest, then press Update plugins."
        ));
        h.component.close();

        let empty = PluginsData {
            root: Some("/data/sdeck-plus/plugins".into()),
            removable: true,
            ..PluginsData::default()
        };
        h.component.set_data(empty);
        h.open();
        let popover = h.popover();
        assert!(says(&popover, "No plugins yet"));
        assert!(says(
            &popover,
            "Use Add plugin\u{2026}, or copy a plugin folder into /data/sdeck-plus/plugins and use Update plugins."
        ));
        assert!(h.mounted.focus_is_on(&button(&popover, "Add plugin")));
        h.component.close();
        h.component.set_data(PluginsData::default());
        h.open();
        assert!(says(&h.popover(), "Use Add plugin\u{2026} to add one."));
        assert_eq!(h.taken(), []);
    });
}

#[test]
fn the_details_page_shows_identity_needs_and_folders() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        let h = plugins_with((1150, 884), data());
        h.open();
        h.click(&details_name("Discord"));
        let popover = h.popover();
        assert_eq!(heading(&popover), ["Discord", "Plugin details"]);
        assert_eq!(notes(&popover), [note("warning", UNTRUSTED_WARNING)]);
        let text = texts(&popover);
        let after = |key: &str| {
            let at = text
                .iter()
                .position(|shown| shown == key)
                .unwrap_or_else(|| panic!("{key} in {text:?}"));
            text[at + 1].clone()
        };
        assert_eq!(after("Version"), "1.2.0");
        assert_eq!(after("ID"), "discord");
        assert_eq!(after("Folder"), "/data/sdeck-plus/plugins/discord");
        assert_eq!(after("Config folder"), "/config/sdeck-plus/plugins/discord");
        assert!(says(&popover, "Requirements"));
        assert_eq!(after("python3 >= 3.8"), "Found");
        assert_eq!(after("pactl"), "Missing");
        assert_eq!(after("wl-copy"), "Optional, not found");
        // The service shares its name with the plugin: it is the last "Discord" on the page.
        let service = text.iter().rposition(|shown| shown == "Discord").unwrap();
        assert_eq!(text[service + 1], "Not checked");
        assert!(says(&popover, "Command"));
        assert!(says(&popover, "Command \u{b7} optional"));
        assert!(says(&popover, "Service \u{b7} optional"));
        assert_eq!(
            texts(&popover)
                .iter()
                .filter(|text| *text == "Not found on PATH. Install it, then press Update plugins.")
                .count(),
            1,
            "only for the required command that is missing"
        );
        assert!(shown::<GtkBox>(&popover)
            .iter()
            .any(|widget| { widget.tooltip_text().as_deref() == Some("Copies the invite link.") }));
        assert!(
            !has_named::<Button>(&popover, "Add plugin"),
            "no action row"
        );
        assert!(h.mounted.focus_is_on(&button(&popover, "Back to Plugins")));
        h.click("Back to Plugins");
        assert!(h
            .mounted
            .focus_is_on(&button(&h.popover(), &details_name("Discord"))));

        // A plugin with no config folder and no requirements shows neither.
        h.click("Details of Hello");
        let popover = h.popover();
        assert!(!says(&popover, "Config folder") && !says(&popover, "Requirements"));

        // It goes back to the list when the plugin is gone.
        let mut left = data();
        left.plugins.truncate(1);
        h.component.set_data(left);
        h.settle();
        assert_eq!(heading(&h.popover())[0], "Plugins");
        assert!(!says(&h.popover(), "Hello"));
        assert_eq!(h.taken(), []);
    });
}

#[test]
fn the_preset_page_lists_everything_and_applies_with_one_button() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        let h = plugins_with((1150, 884), data());
        h.open();
        let name = button(&h.popover(), "Streaming");
        assert_eq!(name.tooltip_text().as_deref(), Some("What it binds"));
        h.click("Streaming");
        let popover = h.popover();
        assert_eq!(heading(&popover), ["Streaming", "Preset of Discord"]);
        assert!(says(&popover, "Voice controls for a stream."));
        assert_eq!(notes(&popover), [note("info", &creates("Streaming"))]);
        assert!(says(&popover, "It binds:"));
        for line in [
            "Sections 1-2 become one section",
            "Key 1: Mute",
            "Dial 1 turn: Volume",
        ] {
            assert!(
                says(&popover, &format!("\u{2022} {line}")),
                "{line}: {:?}",
                texts(&popover)
            );
        }
        let apply = button(&popover, "Apply");
        assert!(apply.is_sensitive() && apply.has_css_class("suggested-action"));
        assert!(has_named::<Button>(&popover, "Cancel"));
        h.click("Cancel");
        assert_eq!(heading(&h.popover())[0], "Plugins");
        assert!(h.mounted.focus_is_on(&button(&h.popover(), "Streaming")));
        assert_eq!(h.taken(), [], "looking changes nothing");

        // The row's Apply… opens the same page; its Apply is the only confirmation.
        let windows = open_windows();
        h.click("Apply preset Streaming");
        assert_eq!(h.taken(), [], "Apply… only opens the page");
        h.click("Apply");
        assert_eq!(
            h.taken(),
            [PluginIntent::ApplyPreset {
                plugin: "discord".into(),
                preset: "streaming".into()
            }]
        );
        wait_until("it to close", || !h.popover().is_mapped());
        assert_eq!(open_windows(), windows, "no second dialog");

        // The plugin is off: what it would create, and why it cannot yet.
        h.open();
        h.click("Greetings");
        let popover = h.popover();
        assert_eq!(
            notes(&popover),
            [
                note("info", &creates("Greetings")),
                note("warning", "Enable the plugin to apply.")
            ]
        );
        assert!(!button(&popover, "Apply").is_sensitive());
        h.component.close();

        let mut lacking = data();
        lacking.plugins[0].presets = vec![
            preset(
                "streaming",
                "Streaming",
                PresetOutcome::Lacks {
                    model: "Stream Deck Classic".into(),
                    reason: LACKS.into(),
                },
            ),
            preset(
                "other",
                "Other",
                PresetOutcome::Failed("The profile has no room for a page.".into()),
            ),
        ];
        h.component.set_data(lacking);
        h.open();
        let row = button(&h.popover(), "Apply preset Streaming");
        assert!(!row.is_sensitive());
        assert_eq!(row.tooltip_text().as_deref(), Some(LACKS));
        let name = button(
            &h.popover(),
            "Streaming, not available on the Stream Deck Classic",
        );
        assert_eq!(
            name.tooltip_text().as_deref(),
            Some("Not available on the Stream Deck Classic")
        );
        h.click("Streaming, not available on the Stream Deck Classic");
        assert_eq!(notes(&h.popover()), [note("warning", LACKS)]);
        assert!(!button(&h.popover(), "Apply").is_sensitive());
        h.click("Back to Plugins");
        h.click("Other");
        assert_eq!(
            notes(&h.popover()),
            [note("error", "The profile has no room for a page.")]
        );
        assert!(!button(&h.popover(), "Apply").is_sensitive());
        assert_eq!(h.taken(), []);
    });
}

#[test]
fn a_control_that_can_no_longer_be_used_hands_the_focus_on() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        let h = plugins_with((1150, 884), data());
        h.open();
        let mut off = data();
        off.plugins[0].enabled = false;
        // In the list: Apply… of a plugin that was turned off elsewhere.
        button(&h.popover(), "Apply preset Streaming").grab_focus();
        h.component.set_data(off.clone());
        h.settle();
        assert!(h.mounted.focus_is_on(&h.switch("Enable Discord")));
        // On the preset page: its Apply.
        h.component.set_data(data());
        h.click("Streaming");
        button(&h.popover(), "Apply").grab_focus();
        h.component.set_data(off);
        h.settle();
        assert!(h
            .mounted
            .focus_is_on(&button(&h.popover(), "Back to Plugins")));
        assert_eq!(h.taken(), []);
    });
}

/// Twelve plugins with presets and long names: more than any window holds.
fn crowded() -> PluginsData {
    let mut crowded = data();
    for index in 0..12 {
        let mut entry = discord();
        entry.id = format!("plugin-{index}");
        entry.name = format!(
            "A plugin with a very long name that cannot fit in one row of the list, number {index}"
        );
        crowded.plugins.push(entry);
    }
    crowded
}

#[test]
fn the_plugins_popover_stays_inside_the_smallest_window_and_scrolls() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        let h = plugins_with(SMALL, crowded());
        h.open();
        let above = h
            .mounted
            .anchor
            .compute_bounds(&h.mounted.window)
            .unwrap()
            .y() as i32;
        let inside = |what: &str| {
            h.settle();
            let popover = h.popover();
            let child = popover.child().expect("content");
            assert_eq!(popover.position(), gtk::PositionType::Top, "{what}");
            assert!(
                child.height() + 2 <= above,
                "{what}: {} tall with {above} above the trigger",
                child.height()
            );
            assert_eq!(child.width() + 2, 400, "{what}");
            for part in shown::<Button>(&popover) {
                let bounds = part.compute_bounds(&child).unwrap();
                assert!(
                    bounds.x() >= 0.0 && bounds.x() + bounds.width() <= child.width() as f32,
                    "{what}: a button is clipped sideways: {bounds:?}"
                );
            }
        };
        inside("list");
        let footer = button(&h.popover(), "Update plugins");
        let bounds = footer
            .compute_bounds(&h.popover().child().unwrap())
            .unwrap();
        assert!(
            bounds.y() + bounds.height() <= h.popover().child().unwrap().height() as f32,
            "the action row stays in view"
        );
        // A result takes room from the list, not from the window.
        h.component
            .set_activity(Activity::Succeeded("Plugins updated.".into()));
        inside("list with a result");
        h.click(&details_name("Discord"));
        inside("details");
        h.click("Back to Plugins");
        h.click("Streaming");
        inside("preset");
        assert!(button(&h.popover(), "Apply").is_mapped());
    });
}

#[test]
fn tab_goes_from_a_plugins_switch_to_its_details_and_then_its_remove() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        let h = plugins_with((1150, 884), data());
        h.open();
        let popover = h.popover();
        let switch: gtk::Widget = h.switch("Enable Discord").upcast();
        let details: gtk::Widget = button(&popover, &details_name("Discord")).upcast();
        let remove: gtk::Widget = button(&popover, "Remove plugin Discord").upcast();
        assert!(switch.grab_focus());
        for (direction, expected, step) in [
            (gtk::DirectionType::TabForward, &details, "Tab to Details"),
            (gtk::DirectionType::TabForward, &remove, "Tab to Remove"),
            (
                gtk::DirectionType::TabBackward,
                &details,
                "Shift+Tab to Details",
            ),
            (
                gtk::DirectionType::TabBackward,
                &switch,
                "Shift+Tab to the switch",
            ),
        ] {
            assert!(popover.child_focus(direction), "{step}");
            assert!(
                h.mounted.focus_is_on(expected),
                "{step}, not {:?}",
                h.mounted.focus()
            );
        }
        assert_eq!(h.taken(), [], "moving the keyboard asks for nothing");
    });
}

#[test]
fn the_remove_button_is_a_quiet_28px_square_right_after_details_in_both_themes() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        let h = plugins_with((1150, 884), data());
        h.open();
        for dark in [true, false] {
            let _look = ExplicitLook::apply_with(dark);
            h.settle();
            let popover = h.popover();
            for name in ["Discord", "Hello"] {
                let remove = button(&popover, &format!("Remove plugin {name}"));
                let details = button(&popover, &details_name(name));
                assert_eq!(
                    (remove.width(), remove.height()),
                    (28, 28),
                    "{name}, dark {dark}: a 28x28 hit box"
                );
                assert_eq!((details.width(), details.height()), (28, 28), "{name}");
                assert!(!remove.has_css_class("suggested-action"));
                assert_eq!(
                    details.next_sibling(),
                    Some(remove.clone().upcast()),
                    "{name}: Remove follows Details"
                );
            }
        }
    });
}

#[test]
fn a_long_plugin_name_is_cut_and_leaves_every_tool_of_its_card_in_reach() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        // The longest name a manifest may carry, with nowhere to wrap.
        let long = "Longplugin".repeat(8)[..64].to_owned();
        let mut data = data();
        data.plugins[0].name = long.clone();
        let h = plugins_with(SMALL, data);
        h.open();
        let popover = h.popover();
        let child = popover.child().expect("content");
        let fits = |what: &str| {
            assert_eq!(child.width() + 2, 400, "{what}: the name widens nothing");
            for part in shown::<Button>(&popover) {
                let bounds = part.compute_bounds(&child).unwrap();
                assert!(
                    bounds.x() >= 0.0 && bounds.x() + bounds.width() <= child.width() as f32,
                    "{what}: a button is clipped sideways: {bounds:?}"
                );
            }
        };
        fits("list");
        let name = shown::<Label>(&popover)
            .into_iter()
            .find(|label| label.has_css_class("manage-plugin-name") && label.text() == long)
            .expect("the plugin's name");
        assert!(
            name.layout().is_ellipsized(),
            "the name is cut with an ellipsis"
        );
        assert_eq!(name.tooltip_text().as_deref(), Some(long.as_str()));
        let switch = h.switch(&format!("Enable {long}"));
        let remove = button(&popover, &format!("Remove plugin {long}"));
        let centre = |widget: &gtk::Widget| {
            let bounds = widget.compute_bounds(&child).unwrap();
            bounds.y() + bounds.height() / 2.0
        };
        assert!(
            (centre(switch.upcast_ref()) - centre(remove.upcast_ref())).abs() <= 2.0,
            "the switch and Remove stay on one row"
        );
        h.click(&format!("Details of {long}, a required command is missing"));
        h.settle();
        fits("details");
    });
}

// --- OBS settings ---

fn config(endpoint: &str, password: &str) -> ObsConfig {
    ObsConfig {
        endpoint: endpoint.into(),
        password: password.into(),
    }
}

fn stored() -> ObsConfig {
    config("ws://127.0.0.1:4455", SECRET)
}

struct Obs {
    mounted: Mounted,
    component: ObsSettings,
    intents: Rc<RefCell<Vec<ObsIntent>>>,
}

fn obs(size: (i32, i32)) -> Obs {
    let mounted = mounted(size);
    let intents: Rc<RefCell<Vec<ObsIntent>>> = Rc::default();
    let seen = intents.clone();
    let component = ObsSettings::new(&mounted.anchor, move |intent| {
        seen.borrow_mut().push(intent);
    });
    component.set_config(Ok(stored()));
    Obs {
        mounted,
        component,
        intents,
    }
}

impl Obs {
    fn popover(&self) -> gtk::Popover {
        self.component.popover().clone()
    }

    fn open(&self) {
        self.mounted.anchor.grab_focus();
        self.component.open();
        let popover = self.popover();
        wait_until("the popover", || popover.is_mapped());
        wait_for_frame(&popover);
    }

    fn settle(&self) {
        wait_for_frame(&self.popover());
        wait_for_frame(&self.popover());
    }

    fn taken(&self) -> Vec<ObsIntent> {
        std::mem::take(&mut *self.intents.borrow_mut())
    }

    /// The endpoint and the password entries.
    fn entries(&self) -> (Entry, Entry) {
        let entries = shown::<Entry>(&self.popover());
        assert_eq!(entries.len(), 2, "endpoint and password");
        (entries[0].clone(), entries[1].clone())
    }

    fn test(&self) -> Button {
        button(&self.popover(), "Test connection")
    }

    fn save(&self) -> Button {
        button(&self.popover(), "Save settings")
    }

    fn outcome(&self, outcome: ObsOutcome) {
        self.component.set_outcome(outcome);
        self.settle();
    }
}

fn sentence() -> String {
    connected_sentence(&ObsStatus {
        scenes: Vec::new(),
        current_scene: "Camera".into(),
        recording: false,
        streaming: true,
    })
}

#[test]
fn a_connected_obs_is_told_in_words() {
    assert_eq!(
        sentence(),
        "OBS connected \u{b7} Scene: Camera \u{b7} Recording: off \u{b7} Streaming: on"
    );
}

#[test]
fn the_form_has_every_field_and_never_shows_the_password() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        let h = obs((1150, 884));
        h.open();
        let popover = h.popover();
        assert_eq!(
            heading(&popover),
            ["OBS Studio", "Address and password used for OBS actions."]
        );
        for text in [
            "Enable the WebSocket server in OBS under Tools, then enter its local address and password.",
            "Local WebSocket endpoint",
            "Password",
            "Connection tests query state only.",
        ] {
            assert!(says(&popover, text), "{text}");
        }
        let (endpoint, password) = h.entries();
        assert_eq!(endpoint.text(), "ws://127.0.0.1:4455");
        assert_eq!(password.text(), SECRET, "kept for Save, only masked");
        // `EntryExt::is_visible` is the entry's "visibility": whether it shows its text.
        assert!(!gtk::prelude::EntryExt::is_visible(&password), "masked");
        assert_eq!(password.input_purpose(), gtk::InputPurpose::Password);
        assert!(password.secondary_icon_name().is_none(), "no peeking");
        for widget in descendants_of::<gtk::Widget>(popover.upcast_ref()) {
            assert!(
                widget
                    .tooltip_text()
                    .is_none_or(|text| !text.contains(SECRET)),
                "a tooltip shows the password"
            );
            if let Some(label) = widget.downcast_ref::<Label>() {
                assert!(!label.text().contains(SECRET), "a label shows the password");
            }
        }
        assert!(h.mounted.focus_is_on(&endpoint));
        assert!(h.test().is_sensitive() && h.save().is_sensitive());
        assert!(h.save().has_css_class("suggested-action"));
        assert!(has_named::<Button>(&popover, "Cancel"));
        assert_eq!(notes(&popover), []);
        h.test().emit_clicked();
        let intents = h.taken();
        assert_eq!(intents, [ObsIntent::Test(stored())]);
        assert!(
            !format!("{intents:?}").contains(SECRET),
            "an intent printed by a log hides it"
        );
        assert_eq!(h.component.state(), ObsState::Unchecked);
    });
}

#[test]
fn test_connection_is_busy_then_says_connected_or_failed() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        let h = obs((1150, 884));
        h.open();
        h.test().grab_focus();
        h.test().emit_clicked();
        h.settle();
        assert_eq!(h.taken(), [ObsIntent::Test(stored())]);
        let popover = h.popover();
        assert!(says(&popover, "Testing connection\u{2026}"));
        assert!(shown::<gtk::Spinner>(&popover)[0].is_spinning());
        assert!(!h.test().is_sensitive() && !h.save().is_sensitive());

        h.outcome(ObsOutcome::Connected(sentence()));
        assert!(!says(&popover, "Testing connection\u{2026}"));
        assert!(says(&popover, "Connection tests query state only."));
        assert!(shown::<gtk::Spinner>(&popover).is_empty());
        assert_eq!(notes(&popover), [note("success", &sentence())]);
        assert!(h.test().is_sensitive() && h.save().is_sensitive());
        assert!(h.mounted.focus_is_on(&h.test()), "back where it was");
        assert_eq!(h.component.state(), ObsState::Connected);

        h.test().emit_clicked();
        h.outcome(ObsOutcome::ConnectionFailed(
            "OBS connection failed: Connection refused".into(),
        ));
        assert_eq!(
            notes(&popover),
            [note("error", "OBS connection failed: Connection refused")]
        );
        assert_eq!(h.component.state(), ObsState::Failed);
        // The result is still there the next time.
        h.component.close();
        wait_until("it to close", || !h.popover().is_mapped());
        h.open();
        assert_eq!(notes(&h.popover()).len(), 1);
    });
}

#[test]
fn a_bad_address_is_said_under_the_field_and_nothing_is_sent() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        let h = obs((1150, 884));
        h.open();
        // A result about an earlier attempt must not sit beside the new error.
        h.test().emit_clicked();
        h.outcome(ObsOutcome::ConnectionFailed("Connection refused".into()));
        h.taken();
        let (endpoint, password) = h.entries();
        endpoint.set_text("ws://192.168.1.9:4455");
        for send in [h.test(), h.save()] {
            send.emit_clicked();
            h.settle();
            assert!(says(&h.popover(), BAD_ADDRESS));
            assert_eq!(notes(&h.popover()), []);
            assert!(endpoint.has_css_class("overlay-invalid"));
            assert!(h.mounted.focus_is_on(&endpoint), "to fix it");
            assert_eq!(h.taken(), []);
            assert!(!says(&h.popover(), "Testing connection\u{2026}"));
            endpoint.set_text("ws://192.168.1.10:4455");
            h.settle();
            assert!(!says(&h.popover(), BAD_ADDRESS), "typing clears it");
            assert!(!endpoint.has_css_class("overlay-invalid"));
        }
        // A password too long to send is said under its own field.
        endpoint.set_text("ws://127.0.0.1:4455");
        password.set_text(&"x".repeat(4097));
        h.save().emit_clicked();
        h.settle();
        assert!(password.has_css_class("overlay-invalid"));
        assert!(!endpoint.has_css_class("overlay-invalid"));
        assert_eq!(h.taken(), []);
    });
}

#[test]
fn saving_reports_the_form_and_the_footer_tells_only_what_was_tested() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        let h = obs((1150, 884));
        h.open();
        h.test().emit_clicked();
        h.outcome(ObsOutcome::Connected(sentence()));
        h.taken();
        let (endpoint, password) = h.entries();
        endpoint.set_text("ws://localhost:4460");
        password.set_text("another-test-value");
        h.save().emit_clicked();
        h.settle();
        let draft = config("ws://localhost:4460", "another-test-value");
        assert_eq!(h.taken(), [ObsIntent::Save(draft.clone())]);
        assert!(says(&h.popover(), "Saving settings\u{2026}"));
        assert!(!h.test().is_sensitive() && !h.save().is_sensitive());
        h.outcome(ObsOutcome::Saved);
        assert_eq!(
            notes(&h.popover()),
            [note("success", "OBS settings saved.")]
        );
        assert_eq!(
            h.component.state(),
            ObsState::Unchecked,
            "the new settings were never tested"
        );

        // A draft that was tested and then saved keeps what the test said.
        let (endpoint, _) = h.entries();
        endpoint.set_text("ws://127.0.0.1:4461");
        h.test().emit_clicked();
        h.outcome(ObsOutcome::Connected(sentence()));
        assert_eq!(
            h.component.state(),
            ObsState::Unchecked,
            "only the draft was tested"
        );
        h.save().emit_clicked();
        h.outcome(ObsOutcome::Saved);
        assert_eq!(h.component.state(), ObsState::Connected);
        h.taken();

        // A failed save keeps the old settings as the stored ones.
        let (endpoint, _) = h.entries();
        endpoint.set_text("ws://127.0.0.1:4462");
        h.save().emit_clicked();
        h.outcome(ObsOutcome::SaveFailed(
            "OBS settings save failed: permission denied".into(),
        ));
        assert_eq!(
            notes(&h.popover()),
            [note("error", "OBS settings save failed: permission denied")]
        );
        assert_eq!(h.component.state(), ObsState::Connected);
        h.component.close();
        wait_until("it to close", || !h.popover().is_mapped());
        h.open();
        assert_eq!(h.entries().0.text(), "ws://127.0.0.1:4461");
    });
}

#[test]
fn cancel_discards_the_draft_and_enter_saves_it() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        let h = obs((1150, 884));
        h.open();
        let (endpoint, password) = h.entries();
        endpoint.set_text("ws://127.0.0.1:9999");
        password.set_text("");
        button(&h.popover(), "Cancel").emit_clicked();
        wait_until("it to close", || !h.popover().is_mapped());
        wait_until("the focus to come back", || {
            h.mounted.focus_is_on(&h.mounted.anchor)
        });
        assert_eq!(h.taken(), []);
        h.open();
        let (endpoint, password) = h.entries();
        assert_eq!(endpoint.text(), "ws://127.0.0.1:4455");
        assert_eq!(password.text(), SECRET);
        password.emit_activate();
        assert_eq!(h.taken(), [ObsIntent::Save(stored())]);
        hit_escape(&h.popover());
        wait_until("it to close", || !h.popover().is_mapped());
    });
}

#[test]
fn a_broken_settings_file_is_said_and_nothing_can_be_sent() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        let h = obs((1150, 884));
        h.component.set_config(Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "invalid OBS configuration",
        )));
        assert_eq!(h.component.state(), ObsState::Failed);
        h.open();
        let popover = h.popover();
        assert_eq!(
            notes(&popover),
            [note(
                "error",
                "OBS settings unavailable: invalid OBS configuration. Repair obs.json; original retained."
            )]
        );
        let (endpoint, password) = h.entries();
        assert!(!endpoint.is_sensitive() && !password.is_sensitive());
        assert!(!h.test().is_sensitive() && !h.save().is_sensitive());
        assert_eq!(password.text(), "", "nothing was read");
        assert!(h.mounted.focus_is_on(&button(&popover, "Cancel")));
        password.emit_activate();
        h.test().emit_clicked();
        assert_eq!(h.taken(), []);

        // Repaired and loaded again.
        h.component.close();
        h.component.set_config(Ok(stored()));
        h.open();
        assert!(h.test().is_sensitive() && h.save().is_sensitive());
        assert_eq!(notes(&h.popover()), []);
        assert_eq!(h.component.state(), ObsState::Unchecked);
    });
}

#[test]
fn an_answer_for_settings_that_were_reloaded_meanwhile_is_ignored() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        let h = obs((1150, 884));
        h.open();
        h.test().emit_clicked();
        // Such as an import, while the probe of the old settings is still out.
        h.component
            .set_config(Ok(config("ws://127.0.0.1:4470", "")));
        h.outcome(ObsOutcome::Connected(sentence()));
        assert_eq!(
            h.component.state(),
            ObsState::Unchecked,
            "the new settings were never tested"
        );
        assert_eq!(notes(&h.popover()), []);
        assert!(h.test().is_sensitive() && h.save().is_sensitive());
        assert_eq!(h.entries().0.text(), "ws://127.0.0.1:4470");
    });
}

#[test]
fn the_obs_popover_stays_inside_the_smallest_window() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        let h = obs(SMALL);
        h.open();
        let above = h
            .mounted
            .anchor
            .compute_bounds(&h.mounted.window)
            .unwrap()
            .y() as i32;
        let inside = |what: &str| {
            h.settle();
            let popover = h.popover();
            let child = popover.child().expect("content");
            assert_eq!(popover.position(), gtk::PositionType::Top, "{what}");
            assert!(
                child.height() + 2 <= above,
                "{what}: {} tall with {above} above the trigger",
                child.height()
            );
            assert_eq!(child.width() + 2, 340, "{what}");
            let save = button(&popover, "Save settings");
            let bounds = save.compute_bounds(&child).unwrap();
            assert!(
                bounds.y() + bounds.height() <= child.height() as f32,
                "{what}: the action row stays in view"
            );
        };
        inside("form");
        h.test().emit_clicked();
        h.outcome(ObsOutcome::ConnectionFailed(
            "OBS connection failed: Connection refused (os error 111)".into(),
        ));
        inside("with a result");
    });
}

// --- captures ---

/// Where the captures go; an unset or empty variable asks for none.
fn capture_directory() -> Option<std::path::PathBuf> {
    std::env::var_os("STREAMDECK_FOOTER_POPOVER_QA_DIR")
        .filter(|directory| !directory.is_empty())
        .map(std::path::PathBuf::from)
}

fn capture(popover: &gtk::Popover, name: &str) {
    let Some(directory) = capture_directory() else {
        return;
    };
    std::fs::create_dir_all(&directory).unwrap();
    wait_for_frame(popover);
    wait_for_frame(popover);
    rendered_texture(popover, popover)
        .save_to_png(directory.join(name))
        .unwrap();
}

#[test]
fn dark_and_light_captures_when_explicitly_requested() {
    run_gtk_test(|| {
        if capture_directory().is_none() || !init_gtk_for_test() {
            return;
        }
        for (theme, dark) in [("dark", true), ("light", false)] {
            let _look = ExplicitLook::apply_with(dark);
            let mut listed = data();
            listed.skipped = vec![SkippedFolder {
                folder: "old-recorder".into(),
                reason: "Invalid plugin manifest: unsupported protocol_version 2".into(),
            }];
            let h = plugins_with((1150, 884), listed.clone());
            h.open();
            capture(&h.popover(), &format!("plugins-list-{theme}.png"));
            h.component.set_activity(Activity::Updating);
            h.settle();
            capture(&h.popover(), &format!("plugins-updating-{theme}.png"));
            h.component
                .set_activity(Activity::Succeeded("Plugins updated.".into()));
            h.settle();
            capture(&h.popover(), &format!("plugins-updated-{theme}.png"));
            h.click(&details_name("Discord"));
            capture(&h.popover(), &format!("plugins-details-{theme}.png"));
            h.click("Back to Plugins");
            h.click("Streaming");
            capture(&h.popover(), &format!("plugins-preset-{theme}.png"));
            h.click("Back to Plugins");
            h.click("Greetings");
            capture(&h.popover(), &format!("plugins-preset-off-{theme}.png"));
            h.click("Back to Plugins");
            h.click("1 plugin folder skipped");
            capture(&h.popover(), &format!("plugins-skipped-{theme}.png"));
            h.component.close();
            let mut broken = listed.clone();
            broken.problems = vec!["plugins.json is not valid JSON at line 2. Nothing is enabled and plugins cannot be enabled or disabled until plugins.json is repaired.".into()];
            h.component.set_data(broken);
            h.open();
            capture(&h.popover(), &format!("plugins-broken-{theme}.png"));
            h.component.close();
            h.component.set_data(PluginsData {
                root: Some("/home/you/.local/share/sdeck-plus/plugins".into()),
                ..PluginsData::default()
            });
            h.open();
            capture(&h.popover(), &format!("plugins-empty-{theme}.png"));
            h.component.close();
            drop(h);

            let h = plugins_with(SMALL, crowded());
            h.open();
            capture(&h.popover(), &format!("plugins-small-{theme}.png"));
            h.component.close();
            drop(h);

            let h = obs((1150, 884));
            h.open();
            capture(&h.popover(), &format!("obs-idle-{theme}.png"));
            h.test().emit_clicked();
            h.settle();
            capture(&h.popover(), &format!("obs-testing-{theme}.png"));
            h.outcome(ObsOutcome::Connected(sentence()));
            capture(&h.popover(), &format!("obs-connected-{theme}.png"));
            h.test().emit_clicked();
            h.outcome(ObsOutcome::ConnectionFailed(
                "OBS connection failed: Connection refused (os error 111)".into(),
            ));
            capture(&h.popover(), &format!("obs-failed-{theme}.png"));
            h.entries().0.set_text("ws://192.168.1.9:4455");
            h.save().emit_clicked();
            h.settle();
            capture(&h.popover(), &format!("obs-invalid-{theme}.png"));
            h.component.close();
            h.component.set_config(Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "invalid OBS configuration",
            )));
            h.open();
            capture(&h.popover(), &format!("obs-broken-{theme}.png"));
            h.component.close();
            drop(h);

            let h = obs(SMALL);
            h.open();
            capture(&h.popover(), &format!("obs-small-{theme}.png"));
            h.component.close();
        }
    });
}
