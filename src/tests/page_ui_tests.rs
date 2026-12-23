use super::tree_support;
use super::ui_refresh_tests::fixture;
use super::*;

/// The QA-gated page workflow over the production widgets. It runs only when
/// `STREAMDECK_QA_DIR` names a directory, and writes its captures there.
#[test]
fn page_workflow_captures_when_a_qa_directory_is_set() {
    if std::env::var_os("STREAMDECK_QA_DIR").is_none() {
        return;
    }
    run_gtk_test(|| {
        let Some(fixture) = fixture("page-workflow", |_| {}) else {
            return;
        };
        // Bundled action icons resolve through the app resource path, as at startup.
        crate::app_icon::register().unwrap();
        capture_page_workflow(
            &fixture.window,
            &fixture.widgets,
            (DEFAULT_WIDTH, DEFAULT_HEIGHT),
        );
    });
}

/// Every label's text below `widget`, joined.
fn all_text(widget: &gtk::Widget) -> String {
    let mut text = String::new();
    if let Some(label) = widget.downcast_ref::<Label>() {
        text.push_str(&label.text());
        text.push('\n');
    }
    let mut child = widget.first_child();
    while let Some(current) = child {
        child = current.next_sibling();
        text.push_str(&all_text(&current));
    }
    text
}

pub(super) fn capture_page_workflow(
    window: &ApplicationWindow,
    widgets: &MonitorWidgets,
    allocation: (i32, i32),
) {
    let Some(directory) = std::env::var_os("STREAMDECK_QA_DIR") else {
        return;
    };
    let directory = std::path::PathBuf::from(directory);
    let (width, height) = allocation;
    let save = |name: &str, widget: &gtk::Widget| {
        let texture = rendered_texture(window, widget);
        texture
            .save_to_png(directory.join(format!("{width}x{height}-workflow-{name}.png")))
            .unwrap();
    };
    let runtime = &widgets.feature_runtime;
    tree_support::open_row(runtime, "New page");
    let form = tree_support::name_form(runtime);
    save("new-page", form.upcast_ref());
    tree_support::primary(&form).emit_clicked();
    assert!(form.is_visible());
    save("invalid-page-name", form.upcast_ref());
    tree_support::submit_name(runtime, "QA page");
    save("named-page", widgets.root.upcast_ref());

    tree_support::run(runtime, "QA page", "Rename page…");
    let form = tree_support::name_form(runtime);
    save("rename-page", form.upcast_ref());
    let entry = tree_support::entries(&form).remove(0);
    entry.set_text("");
    tree_support::primary(&form).emit_clicked();
    save("invalid-rename", form.upcast_ref());
    entry.set_text("QA page renamed");
    entry.emit_activate();
    assert!(!form.is_visible());
    save("renamed-page", widgets.root.upcast_ref());

    tree_support::run(runtime, "QA page renamed", "New folder on this page…");
    let form = tree_support::name_form(runtime);
    tree_support::entries(&form)[0].set_text("QA folder");
    save("new-folder", form.upcast_ref());
    // Creating keeps the owning page shown and the folder appears under it.
    tree_support::primary(&form).emit_clicked();
    save("folder-count", widgets.root.upcast_ref());
    let menu = tree_support::menu_of(runtime, "QA folder");
    save("owned-folders", menu.upcast_ref());
    let link = tree_support::commands(&menu)
        .into_iter()
        .find(|(caption, _)| caption.starts_with("Link to "))
        .expect("the folder's Link command")
        .1;
    link.emit_clicked();
    save("linked-folder", widgets.root.upcast_ref());
    tree_support::run(runtime, "QA folder", "Delete folder…");
    let dialog = tree_support::question(runtime);
    save("delete-folder", dialog.upcast_ref());
    dialog.response(ResponseType::Accept);
    save("empty-folders", widgets.root.upcast_ref());
    tree_support::run(runtime, "QA page renamed", "Delete page…");
    let dialog = tree_support::question(runtime);
    save("delete-page", dialog.upcast_ref());
    dialog.response(ResponseType::Accept);

    // New profile and automatic switching are popovers of the tree.
    let profile = format!("QA profile {width}");
    tree_support::run_new(runtime, "New profile…");
    let new_profile = runtime.new_profile_form().popover().clone();
    tree_support::entries(&new_profile)[0].set_text(&profile);
    save("new-profile", new_profile.upcast_ref());
    tree_support::primary(&new_profile).emit_clicked();
    assert!(
        !new_profile.is_visible(),
        "creating closes the New profile form"
    );
    tree_support::run_new(runtime, &format!("New page in {profile}"));
    tree_support::submit_name(runtime, "Profile tools");
    tree_support::run(runtime, "Profile tools", "New folder on this page…");
    tree_support::submit_name(runtime, "QA child");
    tree_support::run(runtime, &profile, "Automatic switching…");
    let rule = runtime.rule_form().popover().clone();
    save("edit-profile", rule.upcast_ref());
    rule.popdown();
    // Deleting a profile is its row menu (the form carries no second path).
    tree_support::run(runtime, &profile, "Delete profile…");
    let dialog = tree_support::question(runtime);
    assert!(
        all_text(dialog.upcast_ref()).contains(&profile),
        "the confirmation names the profile being deleted"
    );
    save("delete-profile", dialog.upcast_ref());
    dialog.response(ResponseType::Accept);
    eprintln!("GTK page workflow captured at {width}x{height}: forms, validation, local folders, links and deletion");
}

/// The breadcrumb and the tree name the current page after "Save name", on the profile's
/// first page and on a created page (the real click path of the form).
#[test]
fn renaming_a_page_with_save_name_updates_the_page_indicator() {
    run_gtk_test(|| {
        let Some(fixture) = fixture("rename-indicator", |_| {}) else {
            return;
        };
        let widgets = &fixture.widgets;
        // As at startup: organization.json is read from the store's root.
        let (device, _device_requests) = mpsc::channel();
        let (events, _events) = mpsc::channel();
        widgets.feature_runtime.configure(
            sdeck_plus::organization::Organization::open_at(
                fixture.layers.borrow().root(),
                &fixture.layers.borrow(),
            ),
            Ok(sdeck_plus::obs::ObsConfig::default()),
            device,
            events,
        );
        let runtime = &widgets.feature_runtime;
        let indicator = runtime.indicator.clone();
        let save_name = |page: &str, name: &str| {
            tree_support::run(runtime, page, "Rename page\u{2026}");
            let form = tree_support::name_form(runtime);
            tree_support::entries(&form)[0].set_text(name);
            let save = tree_support::primary(&form);
            assert_eq!(save.label().as_deref(), Some("Save name"));
            save.emit_clicked();
            assert!(!form.is_visible(), "Save name closes the form");
        };

        assert!(
            indicator.text().contains("Page 1 of 1"),
            "{}",
            indicator.text()
        );
        save_name("Page 1", "Intro");
        assert_eq!(indicator.text(), "Base / Intro  ·  Page 1 of 1");
        assert_eq!(indicator.tooltip_text().as_deref(), Some("Base / Intro"));
        assert_eq!(tree_support::crumbs(runtime), ["Base", "Intro"]);
        assert_eq!(tree_support::page_position(runtime), "Page 1 of 1");
        assert_eq!(tree_support::active_rows(runtime), ["Intro"]);

        tree_support::open_row(runtime, "New page");
        tree_support::submit_name(runtime, "Second");
        assert!(indicator.text().contains("Second"), "{}", indicator.text());
        save_name("Second", "Renamed second");
        assert!(
            indicator.text().contains("Renamed second") && indicator.text().contains("Page 2 of 2"),
            "{}",
            indicator.text()
        );
        assert_eq!(
            indicator.tooltip_text().as_deref(),
            Some("Base / Renamed second")
        );
        assert_eq!(tree_support::page_position(runtime), "Page 2 of 2");

        // A profile whose first page is not Base.
        tree_support::choose_profile(runtime, "Studio");
        assert_eq!(fixture.layers.borrow().active(), "Studio");
        save_name("Page 1", "Studio intro");
        assert_eq!(indicator.text(), "Studio / Studio intro  ·  Page 1 of 1");
        assert_eq!(tree_support::crumbs(runtime), ["Studio", "Studio intro"]);
    });
}

fn focus_of(class: &str) -> Result<Option<sdeck_plus::app_focus::FocusedApplication>, String> {
    Ok(Some(sdeck_plus::app_focus::FocusedApplication {
        window_class: class.into(),
        executable: Some(class.into()),
    }))
}

const OWN: &str = "dev.streamdeck.EventMonitor";

/// Renaming under an application-rule profile with "return to previous", while
/// the compositor reports focus moving to the app's own dialog and back.
#[test]
fn renaming_under_an_app_rule_profile_survives_focus_events_manual_tab() {
    run_gtk_test(|| rename_with_focus("manual tab", false, &[OWN], &[]));
}

#[test]
fn renaming_under_an_app_rule_profile_survives_focus_events_manual_tab_focus_back() {
    run_gtk_test(|| rename_with_focus("manual tab, focus back", false, &[OWN], &[OWN]));
}

#[test]
fn renaming_under_an_app_rule_profile_survives_focus_events_late_own_focus() {
    run_gtk_test(|| rename_with_focus("automatic, late own focus", true, &[OWN], &[OWN]));
}

#[test]
fn renaming_under_an_app_rule_profile_survives_focus_events_still_obs() {
    run_gtk_test(|| rename_with_focus("automatic, still obs", true, &["obs"], &["obs"]));
}

fn rename_with_focus(scenario: &str, via_focus: bool, while_open: &[&str], after_close: &[&str]) {
    {
        {
            let Some(fixture) = fixture("rename-focus", |_| {}) else {
                return;
            };
            let widgets = &fixture.widgets;
            let runtime = &widgets.feature_runtime;
            let mut organization = sdeck_plus::organization::Organization::open_at(
                fixture.layers.borrow().root(),
                &fixture.layers.borrow(),
            )
            .unwrap();
            organization
                .set_profile_application("Studio", "obs")
                .unwrap();
            organization
                .set_profile_returns_to_previous("Studio", true)
                .unwrap();
            let (device, _device_requests) = mpsc::channel();
            let (events, _events) = mpsc::channel();
            runtime.configure(
                Ok(organization),
                Ok(sdeck_plus::obs::ObsConfig::default()),
                device,
                events,
            );
            let indicator = runtime.indicator.clone();
            if via_focus {
                runtime.focus_changed(focus_of("obs"));
            } else {
                tree_support::choose_profile(runtime, "Studio");
            }
            assert_eq!(fixture.layers.borrow().active(), "Studio", "{scenario}");
            tree_support::run_shown(runtime, "Rename page…");
            let form = tree_support::name_form(runtime);
            for class in while_open {
                runtime.focus_changed(focus_of(class));
            }
            tree_support::entries(&form)[0].set_text("Renamed under focus");
            tree_support::primary(&form).emit_clicked();
            assert!(!form.is_visible(), "{scenario}");
            for class in after_close {
                runtime.focus_changed(focus_of(class));
            }
            assert!(
                indicator.text().contains("Renamed under focus"),
                "{scenario}: {}",
                indicator.text()
            );
            let reopened = {
                let organization = widgets.feature_runtime.organization_snapshot();
                organization.current(&fixture.layers.borrow()).page_name
            };
            assert_eq!(reopened, "Renamed under focus", "{scenario}");
        }
    }
}
