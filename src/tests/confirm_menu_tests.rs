//! Removal questions from the tree, the import confirmation and the headerless Menu popover, as
//! drawn in design/overlays/03-compact-command.html and design/guided-overlays.
use super::tree_support;
use super::ui_refresh_tests::fixture;
use super::*;

fn buttons_of(widget: &gtk::Widget, found: &mut Vec<Button>) {
    if let Some(button) = widget.downcast_ref::<Button>() {
        found.push(button.clone());
    }
    let mut child = widget.first_child();
    while let Some(current) = child {
        buttons_of(&current, found);
        child = current.next_sibling();
    }
}

fn find_row(root: &gtk::Widget, caption: &str) -> Button {
    let mut found = Vec::new();
    buttons_of(root, &mut found);
    found
        .into_iter()
        .find(|button| {
            // A caption may sit beside a key hint inside the button's own content.
            button_caption(button).as_deref() == Some(caption)
                || button
                    .first_child()
                    .and_then(|content| content.first_child())
                    .and_then(|first| first.downcast::<Label>().ok())
                    .is_some_and(|label| label.text() == caption)
        })
        .unwrap_or_else(|| panic!("{caption} button"))
}

/// A menu row's caption: its first label.
fn row_caption(row: &Button) -> String {
    let mut found = Vec::new();
    descendants_of::<Label>(row.upcast_ref(), &mut found);
    found
        .first()
        .map(|label| label.text().to_string())
        .unwrap_or_default()
}

fn descendants_of<T: IsA<gtk::Widget>>(widget: &gtk::Widget, found: &mut Vec<T>) {
    if let Some(value) = widget.downcast_ref::<T>() {
        found.push(value.clone());
    }
    let mut child = widget.first_child();
    while let Some(current) = child {
        descendants_of(&current, found);
        child = current.next_sibling();
    }
}

fn with_studio(store: &mut LayerStore) {
    for key in 1..=2 {
        store
            .bind(
                "Studio",
                Trigger::KeyPress(key),
                Action::Command("true".into()),
            )
            .unwrap();
    }
    store.select("Studio");
}

/// The destructive row of a profile's menu, and the removal question it asks.
fn ask_delete(fixture: &super::ui_refresh_tests::Fixture, profile: &str) -> gtk::Dialog {
    let runtime = &fixture.widgets.feature_runtime;
    tree_support::run(runtime, profile, "Delete profile…");
    tree_support::question(runtime)
}

#[test]
fn deleting_a_profile_names_it_and_counts_what_goes() {
    run_gtk_test(|| {
        let Some(fixture) = fixture("confirm-profile", with_studio) else {
            return;
        };
        let dialog = ask_delete(&fixture, "Studio");
        assert!(dialog.has_css_class("guided-decision"));
        assert_eq!(
            tree_support::words(&dialog),
            [
                "Delete profile \u{201c}Studio\u{201d}?",
                "1 page and 2 bindings go with it.\n\nThis cannot be undone."
            ]
        );
        let cancel = find_row(dialog.upcast_ref(), "Cancel");
        let delete = find_row(dialog.upcast_ref(), "Delete profile");
        assert!(delete.has_css_class("destructive-action"));
        assert!(!cancel.has_css_class("destructive-action"));
        assert_eq!(
            dialog.default_widget().as_ref(),
            Some(cancel.upcast_ref()),
            "nothing is lost by pressing Enter"
        );
        let mut hints = Vec::new();
        let mut stack = vec![cancel.clone().upcast::<gtk::Widget>()];
        while let Some(widget) = stack.pop() {
            if let Some(label) = widget.downcast_ref::<Label>() {
                hints.push(label.text().to_string());
            }
            let mut child = widget.first_child();
            while let Some(current) = child {
                stack.push(current.clone());
                child = current.next_sibling();
            }
        }
        hints.sort();
        assert_eq!(hints, ["Cancel", "Esc"]);
        dialog.response(ResponseType::Cancel);
    });
}

#[test]
fn page_and_folder_questions_use_the_same_buttons_and_quotes() {
    run_gtk_test(|| {
        let Some(fixture) = fixture("confirm-page", with_studio) else {
            return;
        };
        let runtime = &fixture.widgets.feature_runtime;
        tree_support::run(runtime, "Page 1", "New folder on this page…");
        tree_support::submit_name(runtime, "Audio");
        tree_support::open_row(runtime, "New page");
        tree_support::submit_name(runtime, "Extra");
        for (row, command, title, verb) in [
            (
                "Extra",
                "Delete page…",
                "Delete page \u{201c}Extra\u{201d}?",
                "Delete page",
            ),
            (
                "Audio",
                "Delete folder…",
                "Delete folder \u{201c}Audio\u{201d}?",
                "Delete folder",
            ),
        ] {
            if row == "Audio" {
                tree_support::open_row(runtime, "Page 1");
                tree_support::expand(runtime, "Page 1", true);
            }
            tree_support::run(runtime, row, command);
            let dialog = tree_support::question(runtime);
            let words = tree_support::words(&dialog);
            assert_eq!(words[0], title);
            assert!(words[1].ends_with("This cannot be undone."), "{words:?}");
            find_row(dialog.upcast_ref(), "Cancel");
            assert!(find_row(dialog.upcast_ref(), verb).has_css_class("destructive-action"));
            dialog.response(ResponseType::Cancel);
        }
    });
}

#[test]
fn cancel_and_escape_keep_the_profile_and_delete_removes_it() {
    run_gtk_test(|| {
        let Some(fixture) = fixture("confirm-keep", with_studio) else {
            return;
        };
        let stores = || {
            fixture
                .layers
                .borrow()
                .layers()
                .keys()
                .cloned()
                .collect::<Vec<_>>()
        };
        let before = stores();
        ask_delete(&fixture, "Studio").response(ResponseType::Cancel);
        assert_eq!(stores(), before, "Cancel leaves the stores unchanged");
        ask_delete(&fixture, "Studio").close();
        assert_eq!(stores(), before, "Escape leaves the stores unchanged");
        ask_delete(&fixture, "Studio").response(ResponseType::Accept);
        assert!(!stores().contains(&"Studio".to_string()));
        assert!(stores().contains(&"Base".to_string()));
    });
}

#[test]
fn a_profile_delete_command_is_destructive_and_off_for_base() {
    run_gtk_test(|| {
        let Some(base) = fixture("confirm-base", |_| {}) else {
            return;
        };
        let runtime = &base.widgets.feature_runtime;
        let menu = tree_support::menu_of(runtime, "Base");
        let command = tree_support::command(&menu, "Delete profile…");
        assert!(!command.is_sensitive(), "Base cannot be deleted");
        menu.popdown();
        let Some(studio) = fixture("confirm-studio", with_studio) else {
            return;
        };
        let menu = tree_support::menu_of(&studio.widgets.feature_runtime, "Studio");
        let command = tree_support::command(&menu, "Delete profile…");
        assert!(command.is_sensitive());
        assert!(command.has_css_class("destructive"));
        // The key hint names a real shortcut of the command.
        let mut chips = Vec::new();
        descendants_with_class(command.upcast_ref(), "key-hint", &mut chips);
        assert_eq!(chips.len(), 1);
        menu.popdown();
    });
}

fn descendants_with_class(widget: &gtk::Widget, class: &str, found: &mut Vec<gtk::Widget>) {
    if widget.has_css_class(class) {
        found.push(widget.clone());
    }
    let mut child = widget.first_child();
    while let Some(current) = child {
        descendants_with_class(&current, class, found);
        child = current.next_sibling();
    }
}

#[test]
fn the_menu_popover_is_headerless_and_keeps_its_items() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        let window = ApplicationWindow::builder().default_width(400).build();
        install_style(&window);
        let menu = crate::configuration_menu::ConfigurationMenu::new(
            &window,
            &gtk::Box::new(gtk::Orientation::Vertical, 0),
        );
        let popover = menu.button().popover().expect("menu popover");
        let mut buttons = Vec::new();
        buttons_of(popover.upcast_ref(), &mut buttons);
        let mut captions: Vec<_> = buttons.iter().map(row_caption).collect();
        captions.sort();
        assert_eq!(
            captions,
            [
                "Export configuration\u{2026}",
                "Help",
                "Import configuration\u{2026}",
                "Updates"
            ],
            "no Close row"
        );
        let mut titles = Vec::new();
        descendants_with_class(popover.upcast_ref(), "section-label", &mut titles);
        assert!(titles.is_empty(), "no title row");
        let mut headers = Vec::new();
        descendants_with_class(popover.upcast_ref(), "overlay-header", &mut headers);
        assert!(headers.iter().all(|header| !header.get_visible()));
        assert!(popover.has_css_class("app-menu"));
        window.destroy();
    });
}

#[test]
fn the_import_confirmation_reads_like_the_other_confirmations() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        let window = ApplicationWindow::builder().default_width(400).build();
        install_style(&window);
        let menu = crate::configuration_menu::ConfigurationMenu::new(
            &window,
            &gtk::Box::new(gtk::Orientation::Vertical, 0),
        );
        menu.follow_device(Rc::new(Cell::new("Stream Deck Mini")));
        menu.select_path_for_test(true, std::path::PathBuf::from("/tmp/none.sdeck-plus.json"));
        let dialog = menu.confirmation_for_test().expect("import confirmation");
        assert!(dialog.has_css_class("guided-decision"));
        assert!(dialog.has_css_class("popup-dialog"));
        let mut titles = Vec::new();
        descendants_with_class(dialog.upcast_ref(), "dialog-title", &mut titles);
        let titles: Vec<_> = titles
            .iter()
            .filter_map(|title| title.downcast_ref::<Label>())
            .map(|title| title.text().to_string())
            .collect();
        assert_eq!(titles, ["Replace the Stream Deck Mini configuration?"]);
        find_row(dialog.upcast_ref(), "Cancel");
        assert!(find_row(dialog.upcast_ref(), "Import").has_css_class("destructive-action"));
        dialog.response(ResponseType::Cancel);
        window.destroy();
    });
}

/// Opt-in capture (STREAMDECK_CATALOG_QA_DIR): confirmation and Menu popover.
#[test]
fn confirm_and_menu_capture() {
    run_gtk_test(|| {
        let Some(directory) = std::env::var_os("STREAMDECK_CATALOG_QA_DIR") else {
            return;
        };
        let Some(fixture) = fixture("confirm-capture", with_studio) else {
            return;
        };
        let directory = std::path::Path::new(&directory);
        let menu = crate::configuration_menu::ConfigurationMenu::new(
            &fixture.window,
            &gtk::Box::new(gtk::Orientation::Vertical, 0),
        );
        let panel = menu.button().popover().unwrap();
        panel.set_autohide(false);
        let anchor = menu.button().clone();
        fixture.window.set_titlebar(Some(&anchor));
        rendered_text_popup(&panel, || anchor.popup())
            .save_to_png(directory.join("menu-popover.png"))
            .unwrap();
        anchor.popdown();
        let dialog = ask_delete(&fixture, "Studio");
        wait_for_frame(&dialog);
        rendered_texture(&dialog, &dialog.child().unwrap())
            .save_to_png(directory.join("confirm-delete-profile.png"))
            .unwrap();
        dialog.response(ResponseType::Cancel);
    });
}
