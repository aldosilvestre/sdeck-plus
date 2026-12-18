//! The texts of a plugin removal (odd/tasks/plugin-remove.md S3, S7, S8): the confirmation's
//! body and the status line after each outcome. No GTK and no files.

use super::*;

fn counts(deleted: usize, changed: usize, pages: usize) -> PluginBindingCounts {
    PluginBindingCounts {
        deleted,
        changed,
        pages,
    }
}

fn on(model: &'static str, deleted: usize, changed: usize, pages: usize) -> ModelBindings {
    ModelBindings {
        model,
        counts: counts(deleted, changed, pages),
    }
}

#[test]
fn the_confirmation_names_the_folders_and_counts_the_bindings_and_pages() {
    let folder = Path::new("/data/sdeck-plus/plugins/demo");
    let config = Path::new("/config/sdeck-plus/plugins/demo");
    for (config, counts, expected) in [
        (
            Some(config),
            counts(3, 0, 2),
            "Deletes its folder /data/sdeck-plus/plugins/demo and its config folder /config/sdeck-plus/plugins/demo. Deletes 3 bindings on 2 pages. This cannot be undone.",
        ),
        (
            None,
            counts(1, 0, 1),
            "Deletes its folder /data/sdeck-plus/plugins/demo. Deletes 1 binding on 1 page. This cannot be undone.",
        ),
        (
            None,
            counts(0, 1, 1),
            "Deletes its folder /data/sdeck-plus/plugins/demo. Removes its steps from 1 multi action on 1 page. This cannot be undone.",
        ),
        (
            Some(config),
            counts(2, 3, 4),
            "Deletes its folder /data/sdeck-plus/plugins/demo and its config folder /config/sdeck-plus/plugins/demo. Deletes 2 bindings and removes its steps from 3 multi actions, on 4 pages. This cannot be undone.",
        ),
        (
            None,
            counts(0, 0, 0),
            "Deletes its folder /data/sdeck-plus/plugins/demo. No binding uses it. This cannot be undone.",
        ),
    ] {
        assert_eq!(confirmation_detail(folder, config, &counts), expected);
    }
}

#[test]
fn a_finished_removal_says_what_went() {
    let done = |config: bool| Removed {
        id: "demo".into(),
        folder: PathBuf::from("/data/sdeck-plus/plugins/demo"),
        disabled: true,
        config_folder: config.then(|| PathBuf::from("/config/sdeck-plus/plugins/demo")),
    };
    let removed = [
        on("Stream Deck +", 2, 1, 2),
        on("Stream Deck Classic", 1, 0, 1),
    ];
    assert_eq!(
        finished_message("Demo", Some(Outcome::Files(Ok(done(true)))), &removed),
        (
            "Removed \u{201c}Demo\u{201d}: its folder, its config folder, 3 bindings and its steps in 1 multi action.".to_owned(),
            false
        )
    );
    assert_eq!(
        finished_message("Demo", Some(Outcome::Files(Ok(done(false)))), &[]),
        (
            "Removed \u{201c}Demo\u{201d}: its folder.".to_owned(),
            false
        )
    );
    assert_eq!(
        finished_message(
            "Demo",
            Some(Outcome::Files(Ok(done(false)))),
            &[on("Stream Deck +", 1, 0, 1)]
        ),
        (
            "Removed \u{201c}Demo\u{201d}: its folder and 1 binding.".to_owned(),
            false
        )
    );
}

#[test]
fn a_failure_says_what_was_already_removed() {
    let removed = [on("Stream Deck +", 2, 0, 1), on("Stream Deck XL", 0, 1, 1)];
    // A live session's save failed: the files were kept.
    assert_eq!(
        finished_message(
            "Demo",
            Some(Outcome::NotSaved {
                model: "Stream Deck +",
                error: "disk full".into()
            }),
            &removed
        ),
        (
            "Could not remove \u{201c}Demo\u{201d}: saving the Stream Deck + configuration failed: disk full. Already removed: 2 bindings and its steps in 1 multi action (Stream Deck +, Stream Deck XL). Its folder and config folder were kept.".to_owned(),
            true
        )
    );
    // Deleting the files failed after the bindings went.
    let error = RemoveError::Io(
        "cannot delete the config folder /c: Permission denied; already done: its folder was deleted"
            .into(),
    );
    assert_eq!(
        finished_message("Demo", Some(Outcome::Files(Err(error))), &removed[..1]),
        (
            "Could not delete the files of \u{201c}Demo\u{201d}: cannot remove the plugin: cannot delete the config folder /c: Permission denied; already done: its folder was deleted. Its bindings were removed before that: 2 bindings (Stream Deck +).".to_owned(),
            true
        )
    );
    // A model that refuses: nothing changed anywhere.
    assert_eq!(
        bindings_message(
            "Demo",
            &BindingsError::Refused {
                model: "Stream Deck Classic",
                error: "Invalid touchscreen configuration: bad.".into()
            }
        ),
        "Could not remove \u{201c}Demo\u{201d}: the Stream Deck Classic configuration cannot be changed: Invalid touchscreen configuration: bad. Nothing was removed."
    );
    // A model saved from disk failed after another one was saved.
    assert_eq!(
        bindings_message(
            "Demo",
            &BindingsError::Failed {
                model: "Stream Deck XL",
                error: "Permission denied".into(),
                removed: vec![on("Stream Deck Classic", 1, 0, 1)]
            }
        ),
        "Could not remove \u{201c}Demo\u{201d}: saving the Stream Deck XL configuration failed: Permission denied. Already removed: 1 binding (Stream Deck Classic). Its folder and config folder were kept."
    );
    assert_eq!(
        bindings_message(
            "Demo",
            &BindingsError::Failed {
                model: "Stream Deck XL",
                error: "Permission denied".into(),
                removed: Vec::new()
            }
        ),
        "Could not remove \u{201c}Demo\u{201d}: saving the Stream Deck XL configuration failed: Permission denied. Nothing was removed."
    );
    // The worker ended without a word.
    assert_eq!(
        finished_message("Demo", None, &[]),
        (
            "The removal of \u{201c}Demo\u{201d} stopped unexpectedly. Check the plugins folder before trying again.".to_owned(),
            true
        )
    );
}
