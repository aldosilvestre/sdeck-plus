//! The window's way around (odd/tasks/guided-workspace.md T5: S1, S3, S6, S7, S8; L17): the
//! tree edits pages by name without moving the screen, removals say what goes first, the status
//! line and the connection badge say what happened, and the guide, the footer and the keyboard
//! work on the real stores. Real windows over scratch roots; nothing reads or writes real data.
use super::action_catalog_tests::catalog_fixture;
use super::model_session_tests::{start, wait_until, Harness};
use super::preview_model_tests::descendants_of;
use super::tree_support;
use super::ui_refresh_tests::{fixture, Fixture};
use super::*;
use sdeck_plus::{
    button_text::ButtonText,
    desktop_actions::{DesktopAction, MediaCommand},
    device_model::{NEO, PLUS},
    features::FeatureAction,
    organization::Organization,
};

/// Studio with a second page "Second", and Mixer, each with a binding on key 1.
fn profiles(store: &mut LayerStore) {
    for name in ["Studio", "Mixer"] {
        if !store.layers().contains_key(name) {
            store.create(name).unwrap();
        }
        store
            .bind(name, Trigger::KeyPress(1), Action::Emit(name.into()))
            .unwrap();
    }
    store.select("Base");
}

/// Configures the session as at startup, with Studio switching in for the application "obs".
fn configure_rules(f: &Fixture) {
    let organization = {
        let layers = f.layers.borrow();
        let mut organization = Organization::open_at(layers.root(), &layers).unwrap();
        organization
            .set_profile_application("Studio", "obs")
            .unwrap();
        organization
    };
    let (device, _device_requests) = mpsc::channel();
    let (events, _events) = mpsc::channel();
    f.widgets.feature_runtime.configure(
        Ok(organization),
        Ok(sdeck_plus::obs::ObsConfig::default()),
        device,
        events,
    );
}

fn focus(f: &Fixture, class: Option<&str>) {
    f.widgets
        .feature_runtime
        .focus_changed(Ok(class.map(|class| {
            sdeck_plus::app_focus::FocusedApplication {
                window_class: class.into(),
                executable: None,
            }
        })));
}

fn active(f: &Fixture) -> String {
    f.layers.borrow().active().to_owned()
}

#[test]
fn editing_off_screen_neither_moves_the_screen_nor_claims_the_profile() {
    run_gtk_test(|| {
        let Some(f) = fixture("wiring-off-screen", profiles) else {
            return;
        };
        configure_rules(&f);
        let runtime = &f.widgets.feature_runtime;
        focus(&f, Some("obs"));
        assert_eq!(active(&f), "Studio", "the application shows Studio");
        // Rename, delete and add folders on pages that are not on screen.
        tree_support::expand(runtime, "Base", true);
        tree_support::run(runtime, "Page 1", "New folder on this page…");
        tree_support::submit_name(runtime, "Tools");
        assert_eq!(active(&f), "Studio");
        tree_support::run(runtime, "Tools", "Rename folder…");
        tree_support::submit_name(runtime, "Kit");
        assert_eq!(active(&f), "Studio");
        tree_support::run(runtime, "Kit", "Delete folder…");
        tree_support::question(runtime).response(ResponseType::Accept);
        tree_support::run(runtime, "Mixer", "Delete profile…");
        tree_support::question(runtime).response(ResponseType::Accept);
        assert_eq!(active(&f), "Studio", "nothing moved the screen");
        // None of it was choosing Studio: leaving the application still goes back to Base.
        focus(&f, None);
        assert_eq!(active(&f), "Base");
        // Editing what is on screen is the user's own choice of it, as it always was.
        focus(&f, Some("obs"));
        assert_eq!(active(&f), "Studio");
        tree_support::run_shown(runtime, "Rename page…");
        tree_support::submit_name(runtime, "Live");
        assert_eq!(tree_support::active_rows(runtime), ["Live"]);
        focus(&f, None);
        assert_eq!(active(&f), "Studio", "the edited profile stays");
    });
}

#[test]
fn a_page_of_another_profile_chosen_in_the_tree_is_a_choice_by_hand() {
    run_gtk_test(|| {
        let Some(f) = fixture("wiring-by-hand", profiles) else {
            return;
        };
        configure_rules(&f);
        let runtime = &f.widgets.feature_runtime;
        focus(&f, Some("kitty"));
        assert_eq!(active(&f), "Base");
        tree_support::expand(runtime, "Mixer", true);
        // Base's page is open already; the second "Page 1" is Mixer's.
        let rows = tree_support::row_names(runtime);
        let mixer = rows.iter().position(|name| name == "Mixer").unwrap();
        assert_eq!(rows[mixer + 1], "Page 1");
        tree_support::open_nth(runtime, mixer + 1);
        assert_eq!(active(&f), "Mixer");
        focus(&f, Some("another"));
        assert_eq!(active(&f), "Mixer", "a page chosen by hand stays");
    });
}

#[test]
fn a_profile_chosen_again_returns_to_the_page_it_was_left_on() {
    run_gtk_test(|| {
        let Some(f) = fixture("wiring-last-page", profiles) else {
            return;
        };
        let runtime = &f.widgets.feature_runtime;
        tree_support::choose_profile(runtime, "Studio");
        tree_support::run_new(runtime, "New page in Studio");
        tree_support::submit_name(runtime, "Second");
        let second = active(&f);
        tree_support::choose_profile(runtime, "Base");
        assert_eq!(active(&f), "Base");
        tree_support::choose_profile(runtime, "Studio");
        assert_eq!(active(&f), second);
        assert_eq!(tree_support::crumbs(runtime), ["Studio", "Second"]);
        assert_eq!(tree_support::page_position(runtime), "Page 2 of 2");
        // The path's profile step goes to the profile's first page.
        let studio = descendants_of::<Button>(&runtime.breadcrumb_root())
            .into_iter()
            .find(|button| button.tooltip_text().as_deref() == Some("Open profile Studio"))
            .expect("the profile step");
        studio.emit_clicked();
        assert_eq!(active(&f), "Studio");
        assert!(!tree_support::arrow(runtime, "Previous").is_sensitive());
        tree_support::arrow(runtime, "Next").emit_clicked();
        assert_eq!(active(&f), second);
    });
}

#[test]
fn a_removal_names_what_goes_first_and_the_pages_undo_goes_with_them() {
    run_gtk_test(|| {
        catalog_fixture("wiring-removal", |widgets, layers, _requests| {
            let runtime = &widgets.feature_runtime;
            tree_support::open_row(runtime, "New page");
            tree_support::submit_name(runtime, "Extra");
            let page = layers.borrow().active().to_owned();
            runtime
                .artwork()
                .store
                .borrow_mut()
                .as_mut()
                .unwrap()
                .set_button_text_in_layer(
                    &page,
                    ArtworkTarget::Keypad(1),
                    ButtonText {
                        text: "Go".into(),
                        ..ButtonText::default()
                    },
                )
                .unwrap();
            let ui = &widgets.binding_ui;
            key_button(&widgets.key_labels[1]).emit_clicked();
            ui.action_picker.set_selected(4);
            ui.text_entry.set_text("on extra");
            commit_edits(ui);
            assert_eq!(ui.autosave.history_len(), 1);
            tree_support::run(runtime, "Extra", "Delete page…");
            let dialog = tree_support::question(runtime);
            assert_eq!(
                tree_support::words(&dialog),
                [
                    "Delete page \u{201c}Extra\u{201d}?",
                    "1 binding and 1 button text go with it.\n\nThis cannot be undone."
                ]
            );
            dialog.response(ResponseType::Accept);
            assert!(!layers.borrow().layers().contains_key(&page));
            assert_eq!(ui.autosave.history_len(), 0, "its Undo went with the page");
        });
    });
}

#[test]
fn a_removal_is_refused_before_asking_while_artwork_cannot_be_written() {
    run_gtk_test(|| {
        let Some(f) = fixture("wiring-no-artwork", profiles) else {
            return;
        };
        let runtime = &f.widgets.feature_runtime;
        let before = f.layers.borrow().names();
        runtime.artwork().store.borrow_mut().take();
        tree_support::run(runtime, "Studio", "Delete profile…");
        assert!(runtime.removal_question().is_none(), "nothing is asked");
        assert_eq!(f.layers.borrow().names(), before);
        assert_eq!(
            runtime.status.text(),
            "Could not delete: Artwork storage is unavailable; repair it and restart."
        );
    });
}

#[test]
fn the_status_line_keeps_a_failure_until_dismissed_beside_outcomes_and_the_timer() {
    run_gtk_test(|| {
        let Some(f) = fixture("wiring-status", |_| {}) else {
            return;
        };
        let runtime = &f.widgets.feature_runtime;
        let root = f.widgets.root.clone();
        let line = || tree_support::status_line(&root);
        assert!(line().is_empty(), "it takes no room with nothing to say");
        runtime.report("The worker failed.", true);
        assert_eq!(line(), ["The worker failed."]);
        runtime.report("Action queued.", false);
        runtime.execute(
            "timer".into(),
            Action::Feature(FeatureAction::Timer { seconds: 60 }),
        );
        assert_eq!(
            line(),
            [
                "The worker failed.",
                "Action queued.",
                "Timer: 60s remaining"
            ]
        );
        runtime.report("Could not select profile.", true);
        assert_eq!(line()[0], "Could not select profile.", "the latest failure");
        let failure = descendants_of::<GtkBox>(f.widgets.root.upcast_ref())
            .into_iter()
            .find(|part| part.has_css_class("status-line-error"))
            .expect("the failure's part of the line");
        let dismiss = descendants_of::<Button>(failure.upcast_ref()).remove(0);
        dismiss.emit_clicked();
        assert_eq!(line(), ["Timer: 60s remaining"]);
        runtime.execute("timer".into(), Action::Feature(FeatureAction::CancelTimer));
        assert_eq!(line(), ["Timer cancelled."]);
    });
}

#[test]
fn a_picture_or_worker_failure_reaches_the_status_line() {
    run_gtk_test(|| {
        catalog_fixture("wiring-failures", |widgets, _layers, _requests| {
            let surface = EventSurface {
                status: widgets.status.clone(),
                connection_detail: widgets.connection_detail.clone(),
                toast: widgets.toast.clone(),
                feature_runtime: widgets.feature_runtime.clone(),
                preview: widgets.preview.clone(),
                touch_status: widgets.touch_status.clone(),
                artwork: widgets.feature_runtime.artwork().clone(),
                ticks: dial_totals(),
            };
            let header = widgets.connection_detail.text();
            // The message names the control as the deck does.
            for (target, name) in [
                (ArtworkTarget::Keypad(1), "Key 1"),
                (ArtworkTarget::EncoderZone(2), "Touch section 2"),
                (
                    ArtworkTarget::TouchStripBackground,
                    "Touch strip background",
                ),
            ] {
                surface.apply(
                    MonitorEvent::ArtworkResult {
                        device: sdeck_plus::event_api::DeviceId::from_path("sim"),
                        target,
                        result: Err("device busy".into()),
                    },
                    true,
                );
                assert_eq!(
                    tree_support::status_line(&widgets.root)[0],
                    format!(
                        "Artwork update failed for {name} (local assignment retained): device busy"
                    )
                );
            }
            surface.apply(MonitorEvent::LayerError("action worker died".into()), true);
            assert_eq!(
                tree_support::status_line(&widgets.root)[0],
                "action worker died"
            );
            assert_eq!(
                widgets.connection_detail.text(),
                header,
                "the connection's words are the connection's"
            );
        });
    });
}

#[test]
fn the_connection_badge_opens_what_the_state_means() {
    run_gtk_test(|| {
        let Some(f) = fixture("wiring-connection", |_| {}) else {
            return;
        };
        let (status, detail) = (&f.widgets.status, &f.widgets.connection_detail);
        let badge = status
            .ancestor(Button::static_type())
            .and_downcast::<Button>()
            .expect("the badge is a button");
        show_connected_devices(status, detail, &[&PLUS, &PLUS, &NEO]);
        badge.emit_clicked();
        let popover = descendants_of::<gtk::Popover>(badge.upcast_ref())
            .into_iter()
            .find(|popover| popover.has_css_class("connection-popover"))
            .expect("the connection popover");
        assert!(popover.is_visible());
        let words: Vec<String> = descendants_of::<Label>(popover.upcast_ref())
            .into_iter()
            .map(|label| label.text().to_string())
            .collect();
        assert!(
            words.iter().any(|text| text.contains("Stream Deck + x2")),
            "each model and how many: {words:?}"
        );
        assert!(
            words
                .iter()
                .any(|text| text.contains("VID 0FD9 / PID 0084")),
            "the USB ids: {words:?}"
        );
        popover.popdown();
    });
}

/// The guide's quick start pill captioned `caption`.
fn quick_start(runtime: &feature_runtime::FeatureRuntime, caption: &str) -> Button {
    descendants_of::<Button>(&runtime.guide_root())
        .into_iter()
        .find(|button| {
            button.has_css_class("page-guide-choice")
                && button.tooltip_text().as_deref() == Some(caption)
        })
        .unwrap_or_else(|| panic!("the {caption} quick start"))
}

#[test]
fn a_quick_start_gives_the_first_free_key_its_action_and_the_guide_goes() {
    run_gtk_test(|| {
        catalog_fixture("wiring-guide", |widgets, layers, _requests| {
            let runtime = &widgets.feature_runtime;
            let new_profile = |name: &str| {
                tree_support::run_new(runtime, "New profile…");
                let form = runtime.new_profile_form().popover().clone();
                tree_support::entries(&form)[0].set_text(name);
                tree_support::primary(&form).emit_clicked();
            };
            new_profile("Other");
            new_profile("Fresh");
            let guide = runtime.guide_root();
            assert!(guide.is_visible(), "an empty page is guided");
            quick_start(runtime, "Play / pause").emit_clicked();
            assert_eq!(
                layers.borrow().binding("Fresh", &Trigger::KeyPress(1)),
                Some(Action::Feature(FeatureAction::Desktop(
                    DesktopAction::Media(MediaCommand::PlayPause)
                )))
            );
            assert_eq!(widgets.binding_ui.control_number(), Some(1), "selected");
            assert!(!guide.is_visible(), "the page is not empty any more");
            tree_support::choose_profile(runtime, "Other");
            assert!(guide.is_visible());
            descendants_of::<Button>(&guide)
                .into_iter()
                .find(|button| button.has_css_class("page-guide-dismiss"))
                .expect("Dismiss")
                .emit_clicked();
            // A dismissal lasts for the whole session.
            tree_support::choose_profile(runtime, "Fresh");
            tree_support::choose_profile(runtime, "Other");
            assert!(!guide.is_visible());
        });
    });
}

#[test]
fn without_the_organization_the_sidebar_says_so_and_lists_the_pages() {
    run_gtk_test(|| {
        let Some(f) = fixture("wiring-unavailable", profiles) else {
            return;
        };
        let runtime = &f.widgets.feature_runtime;
        let (device, _device_requests) = mpsc::channel();
        let (events, _events) = mpsc::channel();
        runtime.configure(
            Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "broken organization.json",
            )),
            Ok(sdeck_plus::obs::ObsConfig::default()),
            device,
            events,
        );
        wait_for_frame(&f.window);
        let sidebar = runtime.sidebar_root().unwrap();
        let labels: Vec<String> = descendants_of::<Label>(&sidebar)
            .into_iter()
            .filter(|label| label.is_mapped())
            .map(|label| label.text().to_string())
            .collect();
        assert!(
            labels
                .iter()
                .any(|text| text.starts_with("Organization writes disabled")),
            "{labels:?}"
        );
        assert!(labels
            .iter()
            .any(|text| text == "Page (organization unavailable)"));
        let add = descendants_of::<gtk::MenuButton>(&sidebar)
            .into_iter()
            .find(|button| button.has_css_class("sidebar-add"))
            .unwrap();
        assert!(!add.is_sensitive(), "nothing can be created");
        assert_eq!(
            tree_support::crumbs(runtime),
            ["Organization unavailable · page bindings remain editable"]
        );
        // The page list still reaches every page.
        let picker = descendants_of::<gtk::DropDown>(&sidebar)
            .into_iter()
            .find(|picker| picker.is_mapped() && !picker.has_css_class("sidebar-device-picker"))
            .expect("the page list");
        let studio = f
            .layers
            .borrow()
            .names()
            .iter()
            .position(|name| name == "Studio")
            .unwrap();
        picker.set_selected(studio as u32);
        assert_eq!(active(&f), "Studio");
    });
}

#[test]
fn ctrl_page_keys_step_through_the_profiles() {
    run_gtk_test(|| {
        let Some(f) = fixture("wiring-keys", profiles) else {
            return;
        };
        let sidebar = f.widgets.feature_runtime.sidebar_root().unwrap();
        // The body's shortcuts: both page keys, with their keypad twins.
        let body = f.widgets.scroller.parent().expect("the body");
        let triggers: Vec<String> = body
            .observe_controllers()
            .snapshot()
            .into_iter()
            .filter_map(|item| item.downcast::<gtk::ShortcutController>().ok())
            .flat_map(|controller| {
                (0..controller.n_items())
                    .filter_map(|index| controller.item(index))
                    .filter_map(|item| item.downcast::<gtk::Shortcut>().ok())
                    .filter_map(|shortcut| shortcut.trigger())
                    .map(|trigger| trigger.to_str().to_string())
                    .collect::<Vec<_>>()
            })
            .collect();
        assert_eq!(
            triggers,
            [
                "<Control>Page_Up|<Control>KP_Page_Up",
                // GTK's own name of the keypad's Page Down.
                "<Control>Page_Down|<Control>KP_Next"
            ]
        );
        let step = |action: &str| {
            sidebar.activate_action(action, None).unwrap();
            active(&f)
        };
        assert_eq!(step("profiles.next"), "Mixer");
        assert_eq!(step("profiles.next"), "Studio");
        assert_eq!(step("profiles.next"), "Base", "goes round");
        assert_eq!(step("profiles.previous"), "Studio");
    });
}

#[test]
fn a_folder_of_another_page_cannot_be_linked_and_says_why() {
    run_gtk_test(|| {
        let Some(f) = fixture("wiring-link", |_| {}) else {
            return;
        };
        let runtime = &f.widgets.feature_runtime;
        tree_support::run(runtime, "Page 1", "New folder on this page…");
        tree_support::submit_name(runtime, "Audio");
        tree_support::open_row(runtime, "New page");
        tree_support::submit_name(runtime, "Other");
        tree_support::expand(runtime, "Page 1", true);
        let menu = tree_support::menu_of(runtime, "Audio");
        let link = tree_support::commands(&menu)
            .into_iter()
            .find(|(caption, _)| caption.starts_with("Link to "))
            .unwrap()
            .1;
        assert!(!link.is_sensitive());
        let notes: Vec<String> = descendants_of::<Label>(menu.upcast_ref())
            .into_iter()
            .filter(|label| label.has_css_class("sidebar-menu-note"))
            .map(|label| label.text().to_string())
            .collect();
        assert_eq!(notes, ["Open its page to link it."]);
        menu.popdown();
    });
}

/// On an empty page reached by navigation no control is chosen and the deck rings none, so a
/// folder link has nowhere to go until a control is.
#[test]
fn a_folder_link_waits_for_a_chosen_control_on_an_empty_page() {
    run_gtk_test(|| {
        let Some(f) = fixture("wiring-link-idle", |_| {}) else {
            return;
        };
        let runtime = &f.widgets.feature_runtime;
        tree_support::open_row(runtime, "New page");
        tree_support::submit_name(runtime, "Other");
        tree_support::run(runtime, "Other", "New folder on this page\u{2026}");
        tree_support::submit_name(runtime, "Audio");
        tree_support::expand(runtime, "Other", true);
        let link = || {
            let menu = tree_support::menu_of(runtime, "Audio");
            let (caption, button) = tree_support::commands(&menu)
                .into_iter()
                .find(|(caption, _)| caption.starts_with("Link to "))
                .expect("the folder's Link command");
            let notes: Vec<String> = descendants_of::<Label>(menu.upcast_ref())
                .into_iter()
                .filter(|label| label.has_css_class("sidebar-menu-note"))
                .map(|label| label.text().to_string())
                .collect();
            let sensitive = button.is_sensitive();
            menu.popdown();
            (caption, sensitive, notes)
        };
        assert_eq!(
            link(),
            (
                "Link to the selected control".to_owned(),
                false,
                vec!["Select a control first.".to_owned()]
            )
        );
        key_button(&f.widgets.key_labels[1]).emit_clicked();
        assert_eq!(link(), ("Link to Key 2".to_owned(), true, Vec::new()));
    });
}

#[test]
fn the_footer_opens_obs_settings_and_says_what_was_tested() {
    run_gtk_test(|| {
        catalog_fixture("wiring-obs", |widgets, _layers, requests| {
            let runtime = &widgets.feature_runtime;
            let sidebar = runtime.sidebar_root().unwrap();
            let row = |class: &str| {
                descendants_of::<gtk::Widget>(&sidebar)
                    .into_iter()
                    .find(|widget| widget.has_css_class(class))
                    .unwrap()
            };
            let state = || {
                row("sidebar-obs-detail")
                    .downcast::<Label>()
                    .unwrap()
                    .text()
            };
            assert_eq!(state(), "Not checked");
            row("sidebar-obs")
                .downcast::<Button>()
                .unwrap()
                .emit_clicked();
            let form = runtime.obs_form().popover().clone();
            assert!(form.is_visible());
            let test = descendants_of::<Button>(form.upcast_ref())
                .into_iter()
                .find(|button| button.tooltip_text().as_deref() == Some("Test connection"))
                .unwrap();
            while requests.try_recv().is_ok() {}
            test.emit_clicked();
            assert!(matches!(requests.try_recv(), Ok(LayerCommand::ObsProbe(_))));
            runtime.report(
                "OBS connected · Scene: Main · Recording: off · Streaming: off",
                false,
            );
            assert_eq!(state(), "Connected");
            test.emit_clicked();
            runtime.report("OBS connection failed: refused", true);
            assert_eq!(state(), "Not connected");
            form.popdown();
        });
    });
}

/// Installs a plugin with a one-key preset under `plugins`.
pub(super) fn write_plugin(plugins: &std::path::Path, id: &str, name: &str) {
    use std::os::unix::fs::PermissionsExt;
    let dir = plugins.join(id);
    std::fs::create_dir_all(&dir).unwrap();
    let manifest = serde_json::json!({
        "id": id, "version": "1.0.0", "protocol_version": 1, "name": name,
        "executable": "run",
        "actions": [{"id": "go", "name": "Go", "controls": ["key"]}],
        "presets": [{"id": "start", "name": "Starter", "keys": [{"key": 1, "action": "go"}]}]
    });
    std::fs::write(dir.join("manifest.json"), manifest.to_string()).unwrap();
    std::fs::write(dir.join("run"), "#!/bin/sh\ntouch ran.marker\n").unwrap();
    std::fs::set_permissions(dir.join("run"), std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn footer_detail(harness: &Harness) -> String {
    descendants_of::<Label>(&harness.session.runtime().sidebar_root().unwrap())
        .into_iter()
        .find(|label| label.has_css_class("sidebar-plugins-detail"))
        .unwrap()
        .text()
        .to_string()
}

#[test]
fn the_footer_counts_plugins_and_manages_them_in_its_popover() {
    run_gtk_test(|| {
        let Some(harness) = start("wiring-plugins", |roots| {
            write_plugin(&roots.data_dir.join("plugins"), "demo", "Demo");
        }) else {
            return;
        };
        let runtime = harness.session.runtime();
        let hub = runtime.binding_ui().plugins.clone();
        hub.load(harness.roots.data_dir.join("plugins"));
        glib::MainContext::default().iteration(false);
        for _ in 0..50 {
            glib::MainContext::default().iteration(false);
        }
        assert_eq!(footer_detail(&harness), "0 on");
        let footer = runtime.sidebar_footer().plugins_anchor().clone();
        footer.emit_clicked();
        let popover = runtime.manage_plugins_popover().popover().clone();
        assert!(popover.is_visible());
        let switch = |name: &str| {
            let wanted = format!("Enable {name}");
            descendants_of::<gtk::Switch>(popover.upcast_ref())
                .into_iter()
                .find(|switch| switch.widget_name() == "mp:switch:demo")
                .unwrap_or_else(|| panic!("{wanted}"))
        };
        switch("Demo").set_active(true);
        assert!(
            hub.plugins().iter().all(|(_, enabled)| *enabled),
            "the switch turns it on"
        );
        wait_until("the footer count", {
            let runtime = runtime.clone();
            move || {
                descendants_of::<Label>(&runtime.sidebar_root().unwrap())
                    .into_iter()
                    .any(|label| label.text() == "1 on")
            }
        });
        assert_eq!(footer_detail(&harness), "1 on");
        // Apply is the preset page's button: no second question.
        let button = |name: &str| {
            let name = name.to_owned();
            descendants_of::<Button>(popover.upcast_ref())
                .into_iter()
                .find(|button| button.widget_name() == name)
                .unwrap_or_else(|| panic!("{name}"))
        };
        wait_for_frame(&harness.window);
        button("mp:preset:demo:start").emit_clicked();
        let before = runtime.layers().borrow().layers().len();
        button("mp:confirm").emit_clicked();
        assert_eq!(
            runtime.layers().borrow().layers().len(),
            before + 1,
            "a new page"
        );
        assert!(
            !gtk::Window::list_toplevels()
                .into_iter()
                .filter_map(|window| window.downcast::<gtk::MessageDialog>().ok())
                .any(|dialog| dialog.is_visible()),
            "the preset's page was the confirmation"
        );
        // Remove asks first, from the footer.
        footer.emit_clicked();
        button("mp:remove:demo").emit_clicked();
        let question = gtk::Window::list_toplevels()
            .into_iter()
            .filter_map(|window| window.downcast::<gtk::MessageDialog>().ok())
            .find(|dialog| dialog.is_visible())
            .expect("the removal question");
        assert_eq!(
            question.text().as_deref(),
            Some("Remove \u{201c}Demo\u{201d}?")
        );
        question.response(ResponseType::Cancel);
        assert_eq!(hub.plugins().len(), 1);
        assert!(!harness
            .roots
            .data_dir
            .join("plugins/demo/ran.marker")
            .exists());
    });
}

#[test]
fn the_miniatures_follow_the_artwork_without_a_save() {
    run_gtk_test(|| {
        let Some(f) = fixture("wiring-minis", |store| {
            store.create("Fresh").unwrap();
        }) else {
            return;
        };
        let runtime = &f.widgets.feature_runtime;
        tree_support::choose_profile(runtime, "Fresh");
        assert_eq!(tree_support::row_detail(runtime, "Page 1"), "Empty page");
        {
            let mut artwork = runtime.artwork().store.borrow_mut();
            artwork
                .as_mut()
                .unwrap()
                .set_button_text_in_layer(
                    "Fresh",
                    ArtworkTarget::Keypad(2),
                    ButtonText {
                        text: "Hi".into(),
                        ..ButtonText::default()
                    },
                )
                .unwrap();
        }
        runtime.artwork().refresh(true);
        let runtime_in = runtime.clone();
        wait_until("the miniature", move || {
            descendants_of::<Label>(&runtime_in.sidebar_root().unwrap())
                .into_iter()
                .any(|label| label.has_css_class("sidebar-detail") && label.text() == "1 key")
        });
    });
}

/// Step 3's line about the shown profile's automatic switching: its value, its note and the
/// link to the rule, each only while shown.
fn switching_line(f: &Fixture) -> (String, Option<String>, Option<Button>) {
    let within: gtk::Widget = f.widgets.root.clone().upcast();
    let line = descendants_of::<gtk::Widget>(&within)
        .into_iter()
        .find(|widget| widget.has_css_class("profile-rule"))
        .expect("step 3 has the switching line");
    let label = |class: &str| {
        descendants_of::<Label>(&line)
            .into_iter()
            .find(|label| label.has_css_class(class))
            .filter(|label| label.get_visible())
            .map(|label| label.text().to_string())
    };
    let link = descendants_of::<Button>(&line)
        .into_iter()
        .find(|button| button.has_css_class("profile-rule-link"))
        .filter(|button| button.get_visible());
    (
        label("profile-rule-value").unwrap_or_default(),
        label("profile-rule-note"),
        link,
    )
}

#[test]
fn step_three_says_how_the_profile_switches_and_opens_its_rule() {
    run_gtk_test(|| {
        let Some(f) = fixture("wiring-step-rule", profiles) else {
            return;
        };
        configure_rules(&f);
        let runtime = &f.widgets.feature_runtime;
        // Base takes no application rule: nothing to open.
        let (value, note, link) = switching_line(&f);
        assert_eq!(value, "Manual");
        assert_eq!(note.as_deref(), Some("Base has no application rule."));
        assert!(link.is_none());
        tree_support::choose_profile(runtime, "Mixer");
        let (value, note, link) = switching_line(&f);
        assert_eq!((value.as_str(), note), ("Manual", None));
        assert!(link.is_some());
        tree_support::choose_profile(runtime, "Studio");
        let (value, _, link) = switching_line(&f);
        assert_eq!(value, "Auto \u{b7} obs");
        // The link opens the same popover as the profile's row, for the shown profile.
        link.expect("a link").emit_clicked();
        let popover = runtime.rule_form().popover().clone();
        assert!(popover.is_visible(), "the rule opens");
        let application = tree_support::entries(&popover).remove(0);
        assert_eq!(application.text(), "obs");
        application.set_text("kitty");
        tree_support::primary(&popover).emit_clicked();
        assert_eq!(switching_line(&f).0, "Auto \u{b7} kitty");
        assert_eq!(active(&f), "Studio", "the screen does not move");
    });
}
