//! The profile rows of the tree: each row's menu carries its own automatic switching and Delete,
//! Base keeps both off with the reason in words, and choosing a row shows its profile.
use super::preview_model_tests::descendants_of;
use super::tree_support;
use super::ui_refresh_tests::{fixture, Fixture};
use super::*;

pub(super) fn collect<T: IsA<gtk::Widget> + glib::object::IsClass>(
    widget: &gtk::Widget,
    out: &mut Vec<T>,
) {
    if let Ok(found) = widget.clone().downcast::<T>() {
        out.push(found);
    }
    let mut child = widget.first_child();
    while let Some(current) = child {
        collect(&current, out);
        child = current.next_sibling();
    }
}

fn with_profiles(store: &mut LayerStore) {
    for name in ["Studio", "Mixer"] {
        if !store.layers().contains_key(name) {
            store.create(name).unwrap();
        }
        store
            .bind(name, Trigger::KeyPress(1), Action::Command("true".into()))
            .unwrap();
    }
    store.select("Base");
}

fn profile_keys(fixture: &Fixture) -> Vec<String> {
    fixture.layers.borrow().layers().keys().cloned().collect()
}

/// The menu's commands with whether each can be used.
fn offered(menu: &gtk::Popover) -> Vec<(String, bool)> {
    tree_support::commands(menu)
        .into_iter()
        .map(|(caption, button)| (caption, button.is_sensitive()))
        .collect()
}

fn texts(widget: &impl IsA<gtk::Widget>, class: &str) -> Vec<String> {
    descendants_of::<Label>(widget.upcast_ref())
        .into_iter()
        .filter(|label| label.has_css_class(class))
        .map(|label| label.text().to_string())
        .collect()
}

#[test]
fn the_tree_replaces_the_profile_tabs_and_offers_no_organize_control() {
    run_gtk_test(|| {
        let Some(fixture) = fixture("row-no-organize", with_profiles) else {
            return;
        };
        let widgets = &fixture.widgets;
        wait_for_frame(&fixture.window);
        assert!(descendants_of::<gtk::Notebook>(widgets.root.upcast_ref()).is_empty());
        let menus = descendants_of::<gtk::MenuButton>(widgets.root.upcast_ref());
        assert!(menus.iter().all(|menu| !menu
            .tooltip_text()
            .is_some_and(|tip| tip.contains("Organize"))));
        assert_eq!(
            tree_support::profile_names(&widgets.feature_runtime),
            ["Base", "Mixer", "Studio"]
        );
    });
}

#[test]
fn each_profile_row_menu_offers_its_rule_and_delete_under_its_name() {
    run_gtk_test(|| {
        let Some(fixture) = fixture("row-icons", with_profiles) else {
            return;
        };
        let runtime = &fixture.widgets.feature_runtime;
        for profile in ["Studio", "Mixer"] {
            let menu = tree_support::menu_of(runtime, profile);
            assert_eq!(
                texts(&menu, "overlay-context"),
                [format!("Profile {profile}")]
            );
            assert_eq!(
                offered(&menu),
                [
                    ("Automatic switching…".to_owned(), true),
                    ("Delete profile…".to_owned(), true),
                ]
            );
            assert!(
                tree_support::command(&menu, "Delete profile…").has_css_class("destructive"),
                "deleting reads as destructive"
            );
            menu.popdown();
        }
    });
}

#[test]
fn base_keeps_its_rule_and_delete_off_and_says_why() {
    run_gtk_test(|| {
        let Some(fixture) = fixture("row-base", with_profiles) else {
            return;
        };
        let runtime = &fixture.widgets.feature_runtime;
        let menu = tree_support::menu_of(runtime, "Base");
        assert_eq!(
            offered(&menu),
            [
                ("Automatic switching…".to_owned(), false),
                ("Delete profile…".to_owned(), false),
            ]
        );
        assert_eq!(
            texts(&menu, "sidebar-menu-note"),
            ["Base has no application rule.", "Base cannot be deleted."]
        );
        let before = profile_keys(&fixture);
        tree_support::command(&menu, "Delete profile…").emit_clicked();
        assert!(runtime.removal_question().is_none());
        assert_eq!(profile_keys(&fixture), before);
    });
}

#[test]
fn automatic_switching_opens_for_that_rows_profile_without_switching() {
    run_gtk_test(|| {
        let Some(fixture) = fixture("row-edit", with_profiles) else {
            return;
        };
        let runtime = &fixture.widgets.feature_runtime;
        let before = profile_keys(&fixture);
        for profile in ["Studio", "Mixer"] {
            tree_support::run(runtime, profile, "Automatic switching…");
            let rule = runtime.rule_form().popover().clone();
            assert!(rule.is_visible());
            assert_eq!(
                texts(&rule, "overlay-subtitle"),
                [format!("Profile \u{201c}{profile}\u{201d}")]
            );
            assert_eq!(fixture.layers.borrow().active(), "Base", "no switch");
            rule.popdown();
        }
        assert_eq!(profile_keys(&fixture), before, "closing changes nothing");
    });
}

#[test]
fn delete_asks_about_that_rows_profile_and_cancel_or_escape_keep_it() {
    run_gtk_test(|| {
        let Some(fixture) = fixture("row-delete-cancel", with_profiles) else {
            return;
        };
        let runtime = &fixture.widgets.feature_runtime;
        let before = profile_keys(&fixture);
        tree_support::run(runtime, "Studio", "Delete profile…");
        let dialog = tree_support::question(runtime);
        assert_eq!(
            tree_support::words(&dialog)[0],
            "Delete profile \u{201c}Studio\u{201d}?"
        );
        dialog.response(ResponseType::Cancel);
        assert_eq!(profile_keys(&fixture), before, "Cancel keeps the profile");
        tree_support::run(runtime, "Studio", "Delete profile…");
        tree_support::question(runtime).close();
        assert_eq!(profile_keys(&fixture), before, "Escape keeps the profile");
        assert_eq!(fixture.layers.borrow().active(), "Base");
    });
}

#[test]
fn accepting_the_question_removes_only_that_rows_profile() {
    run_gtk_test(|| {
        let Some(fixture) = fixture("row-delete-accept", with_profiles) else {
            return;
        };
        let runtime = &fixture.widgets.feature_runtime;
        tree_support::run(runtime, "Studio", "Delete profile…");
        tree_support::question(runtime).response(ResponseType::Accept);
        let keys = profile_keys(&fixture);
        assert!(!keys.contains(&"Studio".to_owned()), "{keys:?}");
        assert!(keys.contains(&"Mixer".to_owned()) && keys.contains(&"Base".to_owned()));
        assert_eq!(tree_support::profile_names(runtime), ["Base", "Mixer"]);
    });
}

#[test]
fn choosing_a_profile_row_switches_profile() {
    run_gtk_test(|| {
        let Some(fixture) = fixture("row-switch", with_profiles) else {
            return;
        };
        let runtime = &fixture.widgets.feature_runtime;
        tree_support::choose_profile(runtime, "Studio");
        assert_eq!(fixture.layers.borrow().active(), "Studio");
        assert_eq!(tree_support::crumbs(runtime), ["Studio", "Page 1"]);
    });
}

#[test]
fn the_tree_keeps_every_profile_name_and_its_menu_readable() {
    run_gtk_test(|| {
        let Some(fixture) = fixture("row-width", with_profiles) else {
            return;
        };
        let widgets = &fixture.widgets;
        let runtime = &widgets.feature_runtime;
        for (width, height) in [(DEFAULT_WIDTH, DEFAULT_HEIGHT), (DEFAULT_WIDTH, 700)] {
            widgets.root.set_size_request(width, height);
            wait_for_frame(&fixture.window);
            let sidebar = runtime.sidebar_root().unwrap();
            let edge = sidebar.compute_bounds(&widgets.root).unwrap();
            for profile in ["Base", "Studio", "Mixer"] {
                let row = tree_support::row(runtime, profile);
                let name = descendants_of::<Label>(&row)
                    .into_iter()
                    .find(|label| label.text() == profile)
                    .unwrap();
                assert!(!name.layout().is_ellipsized(), "{profile} at {width}");
                let more = descendants_of::<gtk::MenuButton>(&row).remove(0);
                let bounds = more.compute_bounds(&widgets.root).unwrap();
                assert!(
                    bounds.x() + bounds.width() <= edge.x() + edge.width(),
                    "the menu button stays inside the sidebar: {bounds:?}"
                );
            }
        }
    });
}
