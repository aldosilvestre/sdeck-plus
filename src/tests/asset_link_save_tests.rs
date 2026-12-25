//! Saving a sound or file binding stores an app-owned link, not the real path.
use super::action_catalog_tests::catalog_fixture;
use super::*;
use sdeck_plus::{desktop_actions::DesktopAction, features::FeatureAction};

fn desktop(action: DesktopAction) -> FeatureAction {
    FeatureAction::Desktop(action)
}

/// Type a path into the form's file field, the one hinting at `example`, as a user does.
fn type_path(ui: &BindingUi, example: &str, path: &std::path::Path) {
    let mut entries = Vec::new();
    collect_entries(ui.feature_editor.root.upcast_ref(), &mut entries);
    entries
        .into_iter()
        .find(|entry| entry.placeholder_text().as_deref() == Some(example))
        .expect("the file field")
        .set_text(&path.to_string_lossy());
    commit_edits(ui);
}

#[test]
fn saving_a_sound_stores_a_link_in_the_data_directory_and_the_editor_shows_the_real_file() {
    run_gtk_test(|| {
        catalog_fixture("link-sound", |widgets, layers, _requests| {
            let original = std::env::temp_dir().join(format!("beep-{}.ogg", std::process::id()));
            std::fs::write(&original, b"audio").unwrap();
            let ui = &widgets.binding_ui;
            ui.action_picker.set_selected(6);
            type_path(ui, "/home/user/Music/track.ogg", &original);
            let stored = layers.borrow().binding("Base", &Trigger::KeyPress(1));
            let Some(Action::Feature(FeatureAction::Desktop(DesktopAction::PlayAudio { path }))) =
                stored
            else {
                panic!("sound binding expected");
            };
            let links = layers.borrow().root().join("links");
            assert!(path.starts_with(&links), "{path:?} is not in {links:?}");
            assert_eq!(std::fs::read_link(&path).unwrap(), original);
            // Reloading the control shows what the user chose, not our link.
            ui.load_selected_binding(layers);
            let shown = ui.feature_editor.parse().unwrap();
            assert_eq!(
                shown,
                desktop(DesktopAction::PlayAudio {
                    path: original.clone()
                })
            );
            assert!(!ui.is_dirty(), "showing the real file is not an edit");
            std::fs::remove_file(original).unwrap();
        })
    });
}

#[test]
fn saving_a_file_to_open_stores_a_link_too() {
    run_gtk_test(|| {
        catalog_fixture("link-open", |widgets, layers, _requests| {
            let original = std::env::temp_dir().join(format!("notes-{}.txt", std::process::id()));
            std::fs::write(&original, b"x").unwrap();
            let ui = &widgets.binding_ui;
            ui.action_picker.set_selected(5);
            ui.feature_editor.choose_label("Open file or folder");
            type_path(ui, "/home/user/Documents/report.pdf", &original);
            let stored = layers.borrow().binding("Base", &Trigger::KeyPress(1));
            let Some(Action::Feature(FeatureAction::Desktop(DesktopAction::Open { target }))) =
                stored
            else {
                panic!("open binding expected");
            };
            assert!(target.contains("/links/"), "{target}");
            assert_eq!(std::fs::read_link(&target).unwrap(), original);
            std::fs::remove_file(original).unwrap();
        })
    });
}

#[test]
fn a_link_that_cannot_be_created_keeps_the_previous_binding_and_says_why() {
    run_gtk_test(|| {
        catalog_fixture("link-failure", |widgets, layers, _requests| {
            // A regular file where the links directory must go blocks linking.
            std::fs::write(layers.borrow().root().join("links"), b"in the way").unwrap();
            let ui = &widgets.binding_ui;
            ui.action_picker.set_selected(6);
            type_path(
                ui,
                "/home/user/Music/track.ogg",
                std::path::Path::new("/tmp/anything.wav"),
            );
            assert_eq!(layers.borrow().binding("Base", &Trigger::KeyPress(1)), None);
            assert!(
                ui.status.text().contains("Could not save binding"),
                "{}",
                ui.status.text()
            );
        })
    });
}
