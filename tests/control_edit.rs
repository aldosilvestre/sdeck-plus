//! One control's stored state as a value, and taking an edit back only while the control still
//! holds what the edit left (odd/tasks/guided-workspace.md T2: S5, S8), through the public API.

use sdeck_plus::{
    binding_editor::{
        control_has_event, control_triggers, events_for_control, trigger_from_selection_for,
        ControlKind,
    },
    device_model::{DeviceModel, CLASSIC, NEO, PLUS},
    features::FeatureAction,
    info::InfoSource,
    layers::{
        Action, DisplayBinding, LayerStore, PageReturn, RestoreError, SwipeDirection, Trigger,
    },
    local_artwork::ArtworkStore,
    organization::Organization,
    plugins::PluginBinding,
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

static NEXT: AtomicUsize = AtomicUsize::new(0);

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "sdeck-control-edit-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn layers(&self) -> Vec<u8> {
        fs::read(self.0.join("layers.conf")).unwrap()
    }
    fn layers_text(&self) -> String {
        String::from_utf8(self.layers()).unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn emit(text: &str) -> Action {
    Action::Emit(text.into())
}

fn back(layer: &str, seconds: u32) -> PageReturn {
    PageReturn {
        layer: layer.into(),
        seconds,
    }
}

fn hex(text: &str) -> String {
    text.bytes().map(|byte| format!("{byte:02x}")).collect()
}

/// Everything the store holds, rows kept from newer builds included.
fn state(store: &LayerStore) -> String {
    format!("{store:?}")
}

fn is_conflict(result: Result<(), RestoreError>) -> bool {
    matches!(result, Err(RestoreError::Conflict))
}

/// A store whose touch pages are initialized, so dials and touch gestures live on a touch page.
fn with_touch_pages(root: &Path, model: &'static DeviceModel) -> LayerStore {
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
    layers
}

/// Key 2 with a press, its live information, a hold and the hold's delayed return, beside a
/// neighbour, on a store that also has a page to return to.
fn rich_key_store(fixture: &Fixture) -> LayerStore {
    let mut store = LayerStore::open_at(&fixture.0).unwrap();
    store.create("Studio").unwrap();
    store
        .bind("Base", Trigger::KeyPress(2), emit("tap"))
        .unwrap();
    store
        .set_info("Base", &Trigger::KeyPress(2), Some(InfoSource::Clock))
        .unwrap();
    store
        .bind("Base", Trigger::KeyHold(2), emit("hold"))
        .unwrap();
    store
        .set_return("Base", &Trigger::KeyHold(2), Some(back("Studio", 30)))
        .unwrap();
    store
        .bind("Base", Trigger::KeyPress(3), emit("neighbour"))
        .unwrap();
    store.persist().unwrap();
    store
}

/// An edit of key 2 that touches its press, information, hold and return.
fn rewrite_key_two(store: &mut LayerStore) -> std::io::Result<()> {
    store.bind("Base", Trigger::KeyPress(2), emit("changed"))?;
    store.set_info("Base", &Trigger::KeyPress(2), Some(InfoSource::Volume))?;
    store.unbind("Base", &Trigger::KeyHold(2))?;
    Ok(())
}

#[test]
fn restoring_an_edit_puts_back_every_trigger_of_a_control_that_still_holds_it() {
    let fixture = Fixture::new();
    let mut store = rich_key_store(&fixture);
    let saved = fixture.layers();
    let before = state(&store);

    let ((), edit) = store
        .edit_control("Base", ControlKind::Button, 2, rewrite_key_two)
        .unwrap();
    assert!(edit.changed());
    assert_ne!(state(&store), before);
    assert_eq!(
        store.binding("Base", &Trigger::KeyPress(2)),
        Some(emit("changed"))
    );
    assert_eq!(store.binding("Base", &Trigger::KeyHold(2)), None);

    store.restore_control(&edit.before, &edit.after).unwrap();

    assert_eq!(state(&store), before);
    assert_eq!(
        store.page_return("Base", &Trigger::KeyHold(2)),
        Some(back("Studio", 30))
    );
    assert_eq!(
        store.info_source("Base", &Trigger::KeyPress(2)),
        Some(InfoSource::Clock)
    );
    store.persist().unwrap();
    assert_eq!(fixture.layers(), saved);
}

#[test]
fn restoring_works_onto_a_control_that_is_not_empty() {
    let fixture = Fixture::new();
    let mut store = LayerStore::open_at(&fixture.0).unwrap();
    store
        .bind("Base", Trigger::KeyPress(1), emit("old"))
        .unwrap();
    let before = state(&store);
    let ((), edit) = store
        .edit_control("Base", ControlKind::Button, 1, |store| {
            store.bind("Base", Trigger::KeyPress(1), emit("new"))
        })
        .unwrap();
    // The control holds something before and after: the old restore only filled empty ones.
    assert_eq!(
        store.binding("Base", &Trigger::KeyPress(1)),
        Some(emit("new"))
    );

    store.restore_control(&edit.before, &edit.after).unwrap();

    assert_eq!(state(&store), before);
}

#[test]
fn a_control_edited_again_is_a_conflict_that_changes_nothing() {
    type Later = fn(&mut LayerStore);
    let later: [(&str, Later); 6] = [
        ("press rebound", |store| {
            store
                .bind("Base", Trigger::KeyPress(2), emit("later"))
                .unwrap()
        }),
        ("hold rebound", |store| {
            store
                .bind("Base", Trigger::KeyHold(2), emit("later hold"))
                .unwrap()
        }),
        ("information cleared", |store| {
            store.set_info("Base", &Trigger::KeyPress(2), None).unwrap()
        }),
        ("information changed", |store| {
            store
                .set_info("Base", &Trigger::KeyPress(2), Some(InfoSource::Weather))
                .unwrap()
        }),
        ("return added", |store| {
            store.bind("Base", Trigger::KeyHold(2), emit("h")).unwrap();
            store
                .set_return("Base", &Trigger::KeyHold(2), Some(back("Base", 60)))
                .unwrap()
        }),
        ("control removed", |store| {
            store.unbind("Base", &Trigger::KeyPress(2)).unwrap();
        }),
    ];
    for (name, change) in later {
        let fixture = Fixture::new();
        let mut store = rich_key_store(&fixture);
        let ((), edit) = store
            .edit_control("Base", ControlKind::Button, 2, |store| {
                store.bind("Base", Trigger::KeyPress(2), emit("edited"))
            })
            .unwrap();
        change(&mut store);
        store.persist().unwrap();
        let (held, bytes) = (state(&store), fixture.layers());

        let result = store.restore_control(&edit.before, &edit.after);

        assert!(is_conflict(result), "{name}");
        assert_eq!(state(&store), held, "{name}");
        store.persist().unwrap();
        assert_eq!(fixture.layers(), bytes, "{name}: stored bytes");
    }
}

#[test]
fn other_controls_never_conflict_and_keep_their_own_edits() {
    let fixture = Fixture::new();
    let mut store = rich_key_store(&fixture);
    let ((), edit) = store
        .edit_control("Base", ControlKind::Button, 2, rewrite_key_two)
        .unwrap();
    store
        .bind("Base", Trigger::KeyPress(3), emit("neighbour edited"))
        .unwrap();
    store
        .bind("Base", Trigger::EncoderPress(1), emit("dial"))
        .unwrap();

    store.restore_control(&edit.before, &edit.after).unwrap();

    assert_eq!(
        store.binding("Base", &Trigger::KeyPress(2)),
        Some(emit("tap"))
    );
    assert_eq!(
        store.binding("Base", &Trigger::KeyPress(3)),
        Some(emit("neighbour edited"))
    );
    assert_eq!(
        store.binding("Base", &Trigger::EncoderPress(1)),
        Some(emit("dial"))
    );
}

#[test]
fn an_edit_that_fails_midway_changes_nothing() {
    let fixture = Fixture::new();
    let mut store = rich_key_store(&fixture);
    let (held, bytes) = (state(&store), fixture.layers());
    let snapshot = store
        .snapshot_control("Base", ControlKind::Button, 2)
        .unwrap();

    let result = store.edit_control("Base", ControlKind::Button, 2, |store| {
        store.bind("Base", Trigger::KeyPress(2), emit("half"))?;
        store.set_info("Base", &Trigger::KeyPress(2), Some(InfoSource::Volume))?;
        // The page to return to does not exist: the edit is invalid after two steps.
        store.set_return("Base", &Trigger::KeyPress(2), Some(back("Missing", 5)))
    });

    assert!(result.is_err());
    assert_eq!(state(&store), held);
    assert_eq!(
        store
            .snapshot_control("Base", ControlKind::Button, 2)
            .unwrap(),
        snapshot
    );
    store.persist().unwrap();
    assert_eq!(fixture.layers(), bytes);
}

#[test]
fn an_edit_of_a_control_the_model_lacks_is_refused_and_changes_nothing() {
    let fixture = Fixture::new();
    let mut store = rich_key_store(&fixture);
    let held = state(&store);
    for (control, number) in [(ControlKind::Button, 99), (ControlKind::Encoder, 9)] {
        let result = store.edit_control("Base", control, number, |store| {
            store.bind("Base", Trigger::KeyPress(1), emit("x"))
        });
        assert!(result.is_err(), "{control:?} {number}");
        assert_eq!(state(&store), held);
    }
    assert!(store
        .edit_control("Missing", ControlKind::Button, 1, |_| Ok(()))
        .is_err());
    // The keypad background exists on the Classic only.
    assert!(store
        .snapshot_control("Base", ControlKind::Background, 1)
        .is_err());
}

#[test]
fn an_edit_that_changes_nothing_is_not_a_change_and_restoring_it_is_harmless() {
    let fixture = Fixture::new();
    let mut store = rich_key_store(&fixture);
    let held = state(&store);

    let ((), edit) = store
        .edit_control("Base", ControlKind::Button, 2, |store| {
            store.bind("Base", Trigger::KeyPress(2), emit("tap"))
        })
        .unwrap();

    assert!(!edit.changed());
    assert_eq!(edit.before, edit.after);
    store.restore_control(&edit.before, &edit.after).unwrap();
    assert_eq!(state(&store), held);
}

#[test]
fn the_exact_rotation_ticks_of_a_dial_are_part_of_the_dial() {
    let fixture = Fixture::new();
    let mut store = LayerStore::open_at(&fixture.0).unwrap();
    for (trigger, text) in [
        (Trigger::Rotation(1, 3), "exact"),
        (Trigger::EncoderPress(1), "press"),
        (Trigger::Rotation(2, 3), "other dial"),
    ] {
        store.bind("Base", trigger, emit(text)).unwrap();
    }
    let before = state(&store);
    let ((), edit) = store
        .edit_control("Base", ControlKind::Encoder, 1, |store| {
            store.unbind("Base", &Trigger::Rotation(1, 3))?;
            store.bind("Base", Trigger::EncoderClockwise(1), emit("turn"))
        })
        .unwrap();

    store.restore_control(&edit.before, &edit.after).unwrap();

    assert_eq!(state(&store), before);
    assert_eq!(
        store.binding("Base", &Trigger::Rotation(2, 3)),
        Some(emit("other dial"))
    );

    // A tick override added after the edit is a change of the dial too.
    let ((), edit) = store
        .edit_control("Base", ControlKind::Encoder, 1, |store| {
            store.bind("Base", Trigger::EncoderPress(1), emit("edited"))
        })
        .unwrap();
    store
        .bind("Base", Trigger::Rotation(1, -2), emit("late"))
        .unwrap();
    let held = state(&store);
    assert!(is_conflict(
        store.restore_control(&edit.before, &edit.after)
    ));
    assert_eq!(state(&store), held);
}

#[test]
fn the_whole_strip_and_each_section_are_separate_controls() {
    let fixture = Fixture::new();
    let mut store = LayerStore::open_at(&fixture.0).unwrap();
    store
        .bind("Base", Trigger::TouchFlick, emit("strip"))
        .unwrap();
    store
        .bind("Base", Trigger::ZoneTap(2), emit("tap"))
        .unwrap();
    store
        .bind("Base", Trigger::ZonePress(2), emit("hold"))
        .unwrap();
    store
        .set_info("Base", &Trigger::ZonePress(2), Some(InfoSource::Clock))
        .unwrap();
    let before = state(&store);
    let ((), section) = store
        .edit_control("Base", ControlKind::Touch, 2, |store| {
            store.unbind("Base", &Trigger::ZoneTap(2))?;
            store.bind("Base", Trigger::ZonePress(2), emit("other"))
        })
        .unwrap();
    // The strip changes after the section edit: no conflict for the section.
    store
        .bind("Base", Trigger::TouchFlick, emit("strip edited"))
        .unwrap();

    store
        .restore_control(&section.before, &section.after)
        .unwrap();

    assert_eq!(
        store.binding("Base", &Trigger::ZoneTap(2)),
        Some(emit("tap"))
    );
    assert_eq!(
        store.info_source("Base", &Trigger::ZonePress(2)),
        Some(InfoSource::Clock)
    );
    assert_eq!(
        store.binding("Base", &Trigger::TouchFlick),
        Some(emit("strip edited"))
    );
    assert_ne!(state(&store), before);

    // A swipe and a flick belong to the strip, so editing them conflicts with a strip edit.
    let ((), strip) = store
        .edit_control("Base", ControlKind::Touch, 0, |store| {
            store.bind("Base", Trigger::TouchFlick, emit("again"))
        })
        .unwrap();
    store
        .bind(
            "Base",
            Trigger::TouchSwipe(sdeck_plus::layers::SwipeDirection::Up),
            emit("swipe"),
        )
        .unwrap();
    assert!(is_conflict(
        store.restore_control(&strip.before, &strip.after)
    ));
}

#[test]
fn neo_touch_buttons_and_window_and_the_classic_background_restore_too() {
    let fixture = Fixture::new();
    let mut neo = LayerStore::open_at_model(&fixture.0, &NEO).unwrap();
    neo.bind("Base", Trigger::TouchButton(2), emit("left"))
        .unwrap();
    neo.bind("Base", Trigger::Window, Action::None).unwrap();
    neo.set_info("Base", &Trigger::Window, Some(InfoSource::Clock))
        .unwrap();
    let before = state(&neo);
    let ((), button) = neo
        .edit_control("Base", ControlKind::TouchButton, 2, |store| {
            store.bind("Base", Trigger::TouchButton(2), emit("changed"))
        })
        .unwrap();
    let ((), window) = neo
        .edit_control("Base", ControlKind::Window, 1, |store| {
            store.unbind_action("Base", &Trigger::Window).map(|_| ())
        })
        .unwrap();
    assert_eq!(neo.info_source("Base", &Trigger::Window), None);

    neo.restore_control(&window.before, &window.after).unwrap();
    neo.restore_control(&button.before, &button.after).unwrap();

    assert_eq!(state(&neo), before);

    let classic_root = Fixture::new();
    let mut classic = LayerStore::open_at_model(&classic_root.0, &CLASSIC).unwrap();
    // The background is a picture: it stores no row, and restoring it is a harmless no-op.
    let ((), background) = classic
        .edit_control("Base", ControlKind::Background, 1, |_| Ok(()))
        .unwrap();
    assert!(!background.changed());
    classic
        .restore_control(&background.before, &background.after)
        .unwrap();
}

#[test]
fn a_dial_is_restored_on_the_touch_page_it_was_edited_on() {
    let fixture = Fixture::new();
    let mut store = with_touch_pages(&fixture.0, &PLUS);
    let first = store.touchscreen_owner("Base").unwrap().to_owned();
    store
        .bind("Base", Trigger::EncoderPress(1), emit("old"))
        .unwrap();
    let ((), edit) = store
        .edit_control("Base", ControlKind::Encoder, 1, |store| {
            store.bind("Base", Trigger::EncoderPress(1), emit("new"))?;
            store.bind("Base", Trigger::EncoderClockwise(1), emit("turn"))
        })
        .unwrap();
    // The user moves to another touch page and edits the same dial there.
    let second = store.create_touchscreen_page("Base").unwrap();
    assert_eq!(store.touchscreen_owner("Base"), Some(second.as_str()));
    store
        .bind("Base", Trigger::EncoderPress(1), emit("second page"))
        .unwrap();

    store.restore_control(&edit.before, &edit.after).unwrap();

    assert_eq!(
        store.binding(&first, &Trigger::EncoderPress(1)),
        Some(emit("old"))
    );
    assert_eq!(store.binding(&first, &Trigger::EncoderClockwise(1)), None);
    assert_eq!(
        store.binding(&second, &Trigger::EncoderPress(1)),
        Some(emit("second page"))
    );
}

#[test]
fn a_change_on_the_touch_page_of_the_edit_is_a_conflict_whatever_page_is_shown() {
    let fixture = Fixture::new();
    let mut store = with_touch_pages(&fixture.0, &PLUS);
    let first = store.touchscreen_owner("Base").unwrap().to_owned();
    let ((), edit) = store
        .edit_control("Base", ControlKind::Encoder, 2, |store| {
            store.bind("Base", Trigger::EncoderPress(2), emit("edited"))
        })
        .unwrap();
    store.create_touchscreen_page("Base").unwrap();
    store
        .bind(&first, Trigger::EncoderPress(2), emit("later"))
        .unwrap();
    store.persist().unwrap();
    let (held, bytes) = (
        state(&store),
        fs::read(fixture.0.join("touchscreen.json")).unwrap(),
    );

    assert!(is_conflict(
        store.restore_control(&edit.before, &edit.after)
    ));

    assert_eq!(state(&store), held);
    store.persist().unwrap();
    assert_eq!(fs::read(fixture.0.join("touchscreen.json")).unwrap(), bytes);
}

#[test]
fn a_merged_section_is_one_control_stored_on_its_first_section() {
    let fixture = Fixture::new();
    let mut store = with_touch_pages(&fixture.0, &PLUS);
    store.merge_sections("Base", 1, 2).unwrap();
    store
        .bind("Base", Trigger::ZoneTap(1), emit("merged tap"))
        .unwrap();
    store
        .bind("Base", Trigger::ZonePress(1), emit("merged hold"))
        .unwrap();
    store
        .set_info("Base", &Trigger::ZoneTap(1), Some(InfoSource::Clock))
        .unwrap();
    // The section the merge took in names the merged section, and has no row of its own.
    let first = store
        .snapshot_control("Base", ControlKind::Touch, 1)
        .unwrap();
    let absorbed = store
        .snapshot_control("Base", ControlKind::Touch, 2)
        .unwrap();
    assert_eq!(absorbed, first);
    let before = state(&store);

    let ((), edit) = store
        .edit_control("Base", ControlKind::Touch, 2, |store| {
            store.bind("Base", Trigger::ZoneTap(1), emit("edited"))?;
            store.set_info("Base", &Trigger::ZoneTap(1), None)?;
            store.unbind("Base", &Trigger::ZonePress(1)).map(|_| ())
        })
        .unwrap();
    store.restore_control(&edit.before, &edit.after).unwrap();

    assert_eq!(state(&store), before);
}

#[test]
fn merging_after_an_edit_of_a_taken_in_section_is_a_conflict() {
    let fixture = Fixture::new();
    let mut store = with_touch_pages(&fixture.0, &PLUS);
    let ((), edit) = store
        .edit_control("Base", ControlKind::Touch, 2, |store| {
            store.bind("Base", Trigger::ZoneTap(2), emit("tap"))
        })
        .unwrap();
    store.merge_sections("Base", 1, 2).unwrap();
    let held = state(&store);

    assert!(is_conflict(
        store.restore_control(&edit.before, &edit.after)
    ));

    assert_eq!(state(&store), held);
    assert_eq!(store.merged_sections("Base").len(), 1);
}

#[test]
fn state_that_no_longer_validates_is_refused_and_changes_nothing() {
    let fixture = Fixture::new();
    let mut store = with_touch_pages(&fixture.0, &PLUS);
    store
        .bind("Base", Trigger::ZoneTap(2), emit("tap"))
        .unwrap();
    let ((), removal) = store
        .edit_control("Base", ControlKind::Touch, 2, |store| {
            store
                .unbind_control("Base", ControlKind::Touch, 2)
                .map(drop)
        })
        .unwrap();
    // A merge takes the section in: it holds nothing still, so only putting the removed
    // binding back on it no longer validates.
    store.merge_sections("Base", 1, 2).unwrap();
    let held = state(&store);

    let result = store.restore_control(&removal.before, &removal.after);

    assert!(
        matches!(result, Err(RestoreError::Invalid(_))),
        "{result:?}"
    );
    assert_eq!(state(&store), held);
}

#[test]
fn a_removed_page_an_earlier_state_names_is_a_conflict() {
    let fixture = Fixture::new();
    let mut store = LayerStore::open_at(&fixture.0).unwrap();
    store.create("Studio").unwrap();
    store.bind("Base", Trigger::KeyPress(1), emit("a")).unwrap();
    store
        .set_return("Base", &Trigger::KeyPress(1), Some(back("Studio", 5)))
        .unwrap();
    let ((), edit) = store
        .edit_control("Base", ControlKind::Button, 1, |store| {
            store.set_return("Base", &Trigger::KeyPress(1), Some(back("Base", 9)))
        })
        .unwrap();
    // The page the old return named is deleted; the edit's own state is untouched.
    store.remove("Studio").unwrap();
    let held = state(&store);

    assert!(is_conflict(
        store.restore_control(&edit.before, &edit.after)
    ));

    assert_eq!(state(&store), held);
}

#[test]
fn a_burst_joins_into_one_step_only_while_nothing_came_between() {
    let fixture = Fixture::new();
    let mut store = with_touch_pages(&fixture.0, &PLUS);
    store.create("Studio").unwrap();
    let typed = |store: &mut LayerStore, text: &str| {
        store
            .edit_control("Base", ControlKind::Button, 1, |store| {
                store.bind("Base", Trigger::KeyPress(1), emit(text))
            })
            .unwrap()
            .1
    };
    let first = typed(&mut store, "s");
    let second = typed(&mut store, "st");
    let burst = first.then(&second).expect("one field, typed on");
    assert_eq!(burst.retained_bytes(), 0);
    assert!(burst.concerns("Base"));
    assert!(!burst.concerns("Studio"));
    // Another control, and a change between two edits, do not join.
    let other = store
        .edit_control("Base", ControlKind::Button, 2, |store| {
            store.bind("Base", Trigger::KeyPress(2), emit("other"))
        })
        .unwrap()
        .1;
    assert!(burst.then(&other).is_none());
    store
        .bind("Base", Trigger::KeyPress(1), emit("elsewhere"))
        .unwrap();
    let later = typed(&mut store, "stu");
    assert!(burst.then(&later).is_none());
    // Nor across the removal of their page, however equal the rows: here both are empty.
    let page = store.create_touchscreen_page("Base").unwrap();
    store
        .bind("Base", Trigger::EncoderPress(1), emit("old"))
        .unwrap();
    let removal = remove_dial_one(&mut store);
    assert!(removal.concerns(&page));
    assert!(!removal.concerns("Base"));
    store.remove_touchscreen_page("Base", &page).unwrap();
    assert_eq!(store.create_touchscreen_page("Base").unwrap(), page);
    let again = store
        .edit_control("Base", ControlKind::Encoder, 1, |store| {
            store.bind("Base", Trigger::EncoderPress(1), emit("new"))
        })
        .unwrap()
        .1;
    assert_eq!(removal.after, again.before, "what is stored is the same");
    assert!(removal.then(&again).is_none());
    let restored = burst.then(&second);
    assert!(
        restored.is_none(),
        "a step does not continue an earlier one"
    );
}

#[test]
fn a_failed_save_leaves_the_stored_file_as_it_was() {
    let fixture = Fixture::new();
    let mut store = rich_key_store(&fixture);
    let bytes = fixture.layers();
    // The staging path is taken by a directory: the next write fails.
    fs::create_dir(fixture.0.join("layers.conf.tmp")).unwrap();
    let ((), edit) = store
        .edit_control("Base", ControlKind::Button, 2, rewrite_key_two)
        .unwrap();

    assert!(store.persist().is_err());

    assert_eq!(fixture.layers(), bytes);
    // The edit can be taken back; nothing was written by either step.
    store.restore_control(&edit.before, &edit.after).unwrap();
    assert_eq!(fixture.layers(), bytes);
}

// --- Rows kept verbatim from newer builds -------------------------------------------------

const BASE: &str = "42617365";

fn future_action() -> String {
    format!(
        "feature-v1:{}",
        hex(r#"{"FutureKind":{"plugin_id":"x","action_id":"y","settings":{}}}"#)
    )
}

/// Rows this build keeps, in the order it writes them back: a known key with an unknown
/// information source, a key whose action and delayed return are unknown, and every row of a
/// control kind this build lacks.
fn kept_rows() -> Vec<String> {
    vec![
        format!("info\t{BASE}\tk:1\tfuture-source"),
        format!("binding\t{BASE}\tk:5\t{}", future_action()),
        format!("pagereturn\t{BASE}\tk:5\t{BASE}\t5"),
        format!("binding\t{BASE}\tpedal:2\tcommand:72756e"),
        format!("pagereturn\t{BASE}\tpedal:2\t{BASE}\t5"),
        format!("info\t{BASE}\tpedal:2\tclock"),
    ]
}

fn kept_file() -> String {
    format!(
        "streamdeck-layers-v1\nactive\t{BASE}\nlayer\t{BASE}\nbinding\t{BASE}\tk:1\tcommand:72756e\n{}\n",
        kept_rows().join("\n")
    )
}

/// The kept rows among the lines of `text`, in file order.
fn kept_lines_of(text: &str) -> Vec<String> {
    let kept = kept_rows();
    text.lines()
        .filter(|line| kept.iter().any(|row| row == line))
        .map(str::to_owned)
        .collect()
}

#[test]
fn rows_kept_from_newer_builds_survive_saving_removing_and_restoring_other_controls() {
    let fixture = Fixture::new();
    fs::write(fixture.0.join("layers.conf"), kept_file()).unwrap();
    let mut store = LayerStore::open_at(&fixture.0).unwrap();
    assert!(store.diagnostics().is_empty());
    assert_eq!(store.conflicts().len(), kept_rows().len());

    // An unrelated trigger, and the neighbour of a trigger that has kept rows.
    store
        .bind("Base", Trigger::KeyPress(2), emit("unrelated"))
        .unwrap();
    store
        .bind("Base", Trigger::KeyPress(4), emit("next to it"))
        .unwrap();
    store
        .set_info("Base", &Trigger::KeyPress(3), Some(InfoSource::Clock))
        .unwrap();
    // Removing and restoring other controls, both ways.
    let removed = store
        .unbind_control("Base", ControlKind::Button, 3)
        .unwrap();
    store.restore_removed(&removed).unwrap();
    let ((), edit) = store
        .edit_control("Base", ControlKind::Button, 4, |store| {
            store.bind("Base", Trigger::KeyPress(4), emit("edited"))
        })
        .unwrap();
    store.restore_control(&edit.before, &edit.after).unwrap();
    let ((), edit) = store
        .edit_control("Base", ControlKind::Button, 2, |store| {
            store
                .unbind_control("Base", ControlKind::Button, 2)
                .map(|_| ())
        })
        .unwrap();
    store.persist().unwrap();
    assert_eq!(kept_lines_of(&fixture.layers_text()), kept_rows());
    store.restore_control(&edit.before, &edit.after).unwrap();

    store.persist().unwrap();
    assert_eq!(kept_lines_of(&fixture.layers_text()), kept_rows());
    let reopened = LayerStore::open_at(&fixture.0).unwrap();
    assert_eq!(reopened.conflicts().len(), kept_rows().len());
}

#[test]
fn a_control_with_kept_rows_removed_and_restored_returns_them_byte_for_byte() {
    let fixture = Fixture::new();
    fs::write(fixture.0.join("layers.conf"), kept_file()).unwrap();
    let mut store = LayerStore::open_at(&fixture.0).unwrap();
    store.persist().unwrap();
    let original = fixture.layers();
    assert_eq!(String::from_utf8(original.clone()).unwrap(), kept_file());

    let (_, edit) = store
        .edit_control("Base", ControlKind::Button, 5, |store| {
            store.unbind_control("Base", ControlKind::Button, 5)
        })
        .unwrap();
    assert!(
        edit.changed(),
        "the unreadable action and return are the control's"
    );
    store.persist().unwrap();
    assert!(!fixture.layers_text().contains(&future_action()));
    assert!(!fixture.layers_text().contains("k:5"));
    // The control's other kept rows stay while it is removed.
    assert!(fixture.layers_text().contains("future-source"));

    store.restore_control(&edit.before, &edit.after).unwrap();

    store.persist().unwrap();
    assert_eq!(fixture.layers(), original);
}

#[test]
fn a_kept_row_on_a_keypad_layer_survives_edits_of_the_same_trigger_on_its_touch_page() {
    let fixture = Fixture::new();
    // A build before touch pages stored touch triggers on the keypad layer; this one keeps the
    // rows whose action or information it cannot read, beside the touch pages that replace them.
    let rows = [
        format!("binding\t{BASE}\tztap:1\t{}", future_action()),
        format!("binding\t{BASE}\tb:1\t{}", future_action()),
        format!("info\t{BASE}\tztap:2\tfuture-source"),
    ];
    let file = format!(
        "streamdeck-layers-v1\nactive\t{BASE}\nlayer\t{BASE}\n{}\n",
        rows.join("\n")
    );
    fs::write(fixture.0.join("layers.conf"), &file).unwrap();
    let mut store = with_touch_pages(&fixture.0, &PLUS);
    store.persist().unwrap();
    assert_eq!(fixture.layers_text(), file);
    let kept = |store: &LayerStore| {
        store.persist().unwrap();
        let text = fixture.layers_text();
        rows.iter()
            .filter(|row| !text.lines().any(|line| line == row.as_str()))
            .cloned()
            .collect::<Vec<_>>()
    };

    store
        .bind("Base", Trigger::ZoneTap(1), emit("page row"))
        .unwrap();
    assert_eq!(kept(&store), Vec::<String>::new(), "bind a gesture");
    store
        .bind("Base", Trigger::EncoderPress(1), emit("dial"))
        .unwrap();
    assert_eq!(kept(&store), Vec::<String>::new(), "bind a dial");
    store
        .set_info("Base", &Trigger::ZoneTap(2), Some(InfoSource::Clock))
        .unwrap();
    assert_eq!(kept(&store), Vec::<String>::new(), "set information");
    store.set_info("Base", &Trigger::ZoneTap(2), None).unwrap();
    store.unbind_action("Base", &Trigger::ZoneTap(1)).unwrap();
    assert_eq!(kept(&store), Vec::<String>::new(), "clear");
    store
        .bind("Base", Trigger::ZoneTap(1), emit("again"))
        .unwrap();
    store.unbind("Base", &Trigger::ZoneTap(1)).unwrap();
    store
        .unbind_control("Base", ControlKind::Encoder, 1)
        .unwrap();
    store.unbind_control("Base", ControlKind::Touch, 2).unwrap();
    assert_eq!(kept(&store), Vec::<String>::new(), "remove controls");
}

// --- Saving what a form describes ---------------------------------------------------------

fn clock() -> Option<DisplayBinding> {
    Some(DisplayBinding::Source(InfoSource::Clock))
}

fn kept_store(fixture: &Fixture) -> LayerStore {
    fs::write(fixture.0.join("layers.conf"), kept_file()).unwrap();
    LayerStore::open_at(&fixture.0).unwrap()
}

#[test]
fn saving_an_action_keeps_the_information_this_build_cannot_read_on_the_same_key() {
    let fixture = Fixture::new();
    let mut store = kept_store(&fixture);

    // The form cannot show the unreadable information, so saving the action does not clear it.
    store
        .set_binding("Base", &Trigger::KeyPress(1), emit("new"), None, None)
        .unwrap();
    store.persist().unwrap();
    assert_eq!(kept_lines_of(&fixture.layers_text()), kept_rows());
    assert!(fixture
        .layers_text()
        .contains(&format!("binding\t{BASE}\tk:1\temit:6e6577\n")));

    // Choosing other information replaces it: that is the row being replaced.
    store
        .set_binding("Base", &Trigger::KeyPress(1), emit("new"), None, clock())
        .unwrap();
    store.persist().unwrap();
    assert!(!fixture.layers_text().contains("future-source"));
    assert!(fixture.layers_text().contains("info\t"));
}

#[test]
fn saving_information_alone_keeps_the_action_this_build_cannot_read_on_the_same_key() {
    let fixture = Fixture::new();
    let mut store = kept_store(&fixture);

    store
        .set_binding("Base", &Trigger::KeyPress(5), Action::None, None, clock())
        .unwrap();
    store.persist().unwrap();

    assert_eq!(kept_lines_of(&fixture.layers_text()), kept_rows());
    assert_eq!(store.binding("Base", &Trigger::KeyPress(5)), None);
    assert!(fixture
        .layers_text()
        .contains(&format!("info\t{BASE}\tk:5\t{}\n", InfoSource::Clock.id())));
}

#[test]
fn saving_an_empty_form_over_unreadable_rows_changes_nothing() {
    let fixture = Fixture::new();
    let mut store = kept_store(&fixture);
    store.persist().unwrap();
    let original = fixture.layers();

    store
        .set_binding("Base", &Trigger::KeyPress(5), Action::None, None, None)
        .unwrap();
    store.persist().unwrap();

    assert_eq!(fixture.layers(), original);
}

#[test]
fn saving_a_real_action_replaces_the_unreadable_one_and_its_return() {
    let fixture = Fixture::new();
    let mut store = kept_store(&fixture);

    store
        .set_binding("Base", &Trigger::KeyPress(5), emit("mine"), None, None)
        .unwrap();
    store.persist().unwrap();

    let text = fixture.layers_text();
    assert!(!text.contains(&future_action()));
    assert!(!text.contains(&format!("pagereturn\t{BASE}\tk:5")));
    assert!(text.contains(&format!("binding\t{BASE}\tk:5\temit:6d696e65\n")));
    // Everything else kept is still there.
    assert_eq!(kept_lines_of(&text).len(), kept_rows().len() - 2);
}

#[test]
fn saving_a_form_stores_exactly_what_the_old_sequence_did_when_nothing_is_unreadable() {
    let fixture = Fixture::new();
    let mut store = LayerStore::open_at(&fixture.0).unwrap();
    store.create("Studio").unwrap();
    // An action with its return and information.
    store
        .set_binding(
            "Base",
            &Trigger::KeyPress(1),
            emit("a"),
            Some(back("Studio", 20)),
            clock(),
        )
        .unwrap();
    assert_eq!(
        store.binding("Base", &Trigger::KeyPress(1)),
        Some(emit("a"))
    );
    assert_eq!(
        store.page_return("Base", &Trigger::KeyPress(1)),
        Some(back("Studio", 20))
    );
    // No action with information stores no action row at all.
    store
        .set_binding("Base", &Trigger::KeyPress(2), Action::None, None, clock())
        .unwrap();
    assert_eq!(store.binding("Base", &Trigger::KeyPress(2)), None);
    assert_eq!(
        store.info_source("Base", &Trigger::KeyPress(2)),
        Some(InfoSource::Clock)
    );
    // No action and no information is the explicit "no action" override.
    store
        .set_binding("Base", &Trigger::KeyPress(3), Action::None, None, None)
        .unwrap();
    assert_eq!(
        store.binding("Base", &Trigger::KeyPress(3)),
        Some(Action::None)
    );
    // Clearing what is stored clears it.
    store
        .set_binding("Base", &Trigger::KeyPress(1), emit("a"), None, None)
        .unwrap();
    assert_eq!(store.page_return("Base", &Trigger::KeyPress(1)), None);
    assert_eq!(store.info_source("Base", &Trigger::KeyPress(1)), None);
    let neo_root = Fixture::new();
    let mut neo = LayerStore::open_at_model(&neo_root.0, &NEO).unwrap();
    neo.set_binding("Base", &Trigger::Window, Action::None, None, clock())
        .unwrap();
    assert_eq!(neo.binding("Base", &Trigger::Window), Some(Action::None));
    assert_eq!(
        neo.info_source("Base", &Trigger::Window),
        Some(InfoSource::Clock)
    );
}

// --- A removed page's name is free again -----------------------------------------------------

/// Remove everything dial 1 holds on the touch page in view, as one edit.
fn remove_dial_one(store: &mut LayerStore) -> sdeck_plus::layers::ControlEdit {
    store
        .edit_control("Base", ControlKind::Encoder, 1, |store| {
            store
                .unbind_control("Base", ControlKind::Encoder, 1)
                .map(drop)
        })
        .unwrap()
        .1
}

#[test]
fn undo_never_lands_on_a_touch_page_that_reused_a_removed_pages_name() {
    let fixture = Fixture::new();
    let mut store = with_touch_pages(&fixture.0, &PLUS);
    let page = store.create_touchscreen_page("Base").unwrap();
    store
        .bind("Base", Trigger::EncoderPress(1), emit("old"))
        .unwrap();
    let removal = remove_dial_one(&mut store);
    store.remove_touchscreen_page("Base", &page).unwrap();
    assert_eq!(store.create_touchscreen_page("Base").unwrap(), page);
    let held = state(&store);

    // The new page holds what the edit left, nothing, so only its lineage tells them apart.
    assert!(is_conflict(
        store.restore_control(&removal.before, &removal.after)
    ));

    assert_eq!(state(&store), held);
    assert_eq!(store.binding(&page, &Trigger::EncoderPress(1)), None);
}

#[test]
fn undo_never_lands_on_a_keypad_page_that_reused_a_removed_pages_name() {
    let fixture = Fixture::new();
    let mut store = LayerStore::open_at(&fixture.0).unwrap();
    let mut organization = Organization::open_at(&fixture.0, &store).unwrap();
    let page = organization.create_page(&mut store).unwrap();
    store
        .bind(&page, Trigger::KeyPress(1), emit("old"))
        .unwrap();
    let ((), removal) = store
        .edit_control(&page, ControlKind::Button, 1, |store| {
            store
                .unbind_control(&page, ControlKind::Button, 1)
                .map(drop)
        })
        .unwrap();
    store.select(&page);
    organization.remove_page(&mut store).unwrap();
    assert_eq!(organization.create_page(&mut store).unwrap(), page);
    let held = state(&store);

    assert!(is_conflict(
        store.restore_control(&removal.before, &removal.after)
    ));

    assert_eq!(state(&store), held);
    assert_eq!(store.binding(&page, &Trigger::KeyPress(1)), None);
}

#[test]
fn undo_never_points_a_control_at_a_page_that_reused_a_removed_pages_name() {
    let fixture = Fixture::new();
    let mut store = LayerStore::open_at(&fixture.0).unwrap();
    store.create("Studio").unwrap();
    for (key, action, page_return) in [
        (1, Action::SwitchLayer("Studio".into()), None),
        (2, emit("returns"), Some(back("Studio", 5))),
    ] {
        store.bind("Base", Trigger::KeyPress(key), action).unwrap();
        store
            .set_return("Base", &Trigger::KeyPress(key), page_return)
            .unwrap();
        let ((), edit) = store
            .edit_control("Base", ControlKind::Button, key, |store| {
                store.set_binding("Base", &Trigger::KeyPress(key), emit("now"), None, None)
            })
            .unwrap();
        store.remove("Studio").unwrap();
        store.create("Studio").unwrap();

        assert!(is_conflict(
            store.restore_control(&edit.before, &edit.after)
        ));
        assert_eq!(
            store.binding("Base", &Trigger::KeyPress(key)),
            Some(emit("now"))
        );
    }
}

#[test]
fn a_store_opened_again_refuses_earlier_steps() {
    let fixture = Fixture::new();
    let mut store = LayerStore::open_at(&fixture.0).unwrap();
    let ((), edit) = store
        .edit_control("Base", ControlKind::Button, 1, |store| {
            store.bind("Base", Trigger::KeyPress(1), emit("new"))
        })
        .unwrap();
    store.persist().unwrap();
    // An import or a reload opens the store anew: equal rows do not say nothing happened.
    let mut reloaded = LayerStore::open_at(&fixture.0).unwrap();

    assert!(is_conflict(
        reloaded.restore_control(&edit.before, &edit.after)
    ));
    // A copy of the store is the same opening.
    store
        .clone()
        .restore_control(&edit.before, &edit.after)
        .unwrap();
}

#[test]
fn removing_another_page_leaves_a_controls_steps_usable() {
    let fixture = Fixture::new();
    let mut store = with_touch_pages(&fixture.0, &PLUS);
    store.create("Studio").unwrap();
    let other = store.create_touchscreen_page("Base").unwrap();
    assert!(store.step_touchscreen_page("Base", false));
    let ((), key) = store
        .edit_control("Base", ControlKind::Button, 1, |store| {
            store.bind("Base", Trigger::KeyPress(1), emit("key"))
        })
        .unwrap();
    let ((), dial) = store
        .edit_control("Base", ControlKind::Encoder, 1, |store| {
            store.bind("Base", Trigger::EncoderPress(1), emit("dial"))
        })
        .unwrap();
    store.remove("Studio").unwrap();
    store.remove_touchscreen_page("Base", &other).unwrap();

    store.restore_control(&dial.before, &dial.after).unwrap();
    store.restore_control(&key.before, &key.after).unwrap();
    assert_eq!(store.binding("Base", &Trigger::KeyPress(1)), None);
    assert_eq!(store.binding("Base", &Trigger::EncoderPress(1)), None);
}

/// A bulk change taken back covers every stored row it touched, the legacy dial and section rows
/// a keypad page keeps under its touch pages included (a plugin removal whose save failed).
#[test]
fn a_bulk_change_is_taken_back_on_every_row_it_touched() {
    let fixture = Fixture::new();
    let plugin = || {
        Action::Feature(FeatureAction::Plugin(PluginBinding::new(
            "demo",
            "send",
            Default::default(),
        )))
    };
    // Bound before the touch pages exist: the keypad page keeps these rows, and each touch page
    // gets a copy.
    let mut store = LayerStore::open_at_model(&fixture.0, &PLUS).unwrap();
    store.bind("Base", Trigger::KeyPress(1), plugin()).unwrap();
    store
        .bind("Base", Trigger::KeyHold(1), emit("kept"))
        .unwrap();
    store
        .bind("Base", Trigger::EncoderPress(1), plugin())
        .unwrap();
    store
        .bind("Base", Trigger::EncoderClockwise(1), emit("turn"))
        .unwrap();
    store
        .bind("Base", Trigger::Rotation(2, 3), plugin())
        .unwrap();
    store.bind("Base", Trigger::ZoneTap(2), plugin()).unwrap();
    store.bind("Base", Trigger::TouchTap, plugin()).unwrap();
    store.persist().unwrap();
    let mut store = with_touch_pages(&fixture.0, &PLUS);
    store
        .set_return("Base", &Trigger::KeyPress(1), Some(back("Base", 30)))
        .unwrap();
    store.persist().unwrap();
    let files = || {
        (
            fixture.layers_text(),
            fs::read_to_string(fixture.0.join("touchscreen.json")).unwrap(),
        )
    };
    let before = files();

    let mut removed = store.clone();
    let counts = removed.remove_plugin_bindings("demo").unwrap();
    assert!(!counts.is_empty());
    let edits = store.changed_controls(&removed);
    assert!(!edits.is_empty());
    for edit in edits.iter().rev() {
        removed
            .restore_control(&edit.before, &edit.after)
            .unwrap_or_else(|error| panic!("{edit:?}: {error}"));
    }

    removed.persist().unwrap();
    assert_eq!(files(), before, "byte for byte");
    assert!(store.changed_controls(&store.clone()).is_empty());
}

// --- Every trigger a control edits is in what that control snapshots ----------------------------

/// Every control of `model`, the window and the keypad background included.
fn controls_of(model: &'static DeviceModel) -> Vec<(ControlKind, u8)> {
    let mut controls: Vec<(ControlKind, u8)> = model
        .key_numbers()
        .map(|number| (ControlKind::Button, number))
        .collect();
    controls.extend(
        model
            .dial_numbers()
            .map(|number| (ControlKind::Encoder, number)),
    );
    if model.has_touch() {
        // Number 0 is the whole strip.
        controls.push((ControlKind::Touch, 0));
        controls.extend(
            model
                .zone_numbers()
                .map(|number| (ControlKind::Touch, number)),
        );
    }
    controls.extend(
        model
            .touch_button_numbers()
            .map(|number| (ControlKind::TouchButton, number)),
    );
    if model.has_info_window() {
        controls.push((ControlKind::Window, 1));
    }
    if model.has_keypad_background() {
        controls.push((ControlKind::Background, 1));
    }
    controls
}

/// The triggers the window edits on one control: every event it offers for it, and a key's hold.
fn edited_triggers(model: &'static DeviceModel, control: ControlKind, number: u8) -> Vec<Trigger> {
    let mut triggers: Vec<Trigger> = events_for_control(control)
        .into_iter()
        .filter(|event| control_has_event(control, number, *event))
        .filter(|_| control != ControlKind::Background)
        .map(|event| trigger_from_selection_for(model, control, number, event).unwrap())
        .collect();
    if control == ControlKind::Button {
        triggers.push(Trigger::KeyHold(number));
    }
    triggers
}

/// Store something on `trigger`, as saving the editor's form does.
fn set_something(store: &mut LayerStore, trigger: &Trigger) -> std::io::Result<()> {
    if *trigger == Trigger::Window {
        let clock = Some(DisplayBinding::Source(InfoSource::Clock));
        return store.set_binding("Base", trigger, Action::None, None, clock);
    }
    store.set_binding("Base", trigger, emit("edited"), None, None)
}

/// Every trigger a model accepts.
fn every_trigger(model: &'static DeviceModel) -> Vec<Trigger> {
    let mut triggers = Vec::new();
    for key in model.key_numbers() {
        triggers.extend([Trigger::KeyPress(key), Trigger::KeyHold(key)]);
    }
    for dial in model.dial_numbers() {
        triggers.extend([
            Trigger::EncoderPress(dial),
            Trigger::EncoderClockwise(dial),
            Trigger::EncoderCounterClockwise(dial),
            Trigger::Rotation(dial, 2),
            Trigger::Rotation(dial, -3),
        ]);
    }
    if model.has_touch() {
        triggers.extend([
            Trigger::TouchTap,
            Trigger::TouchPress,
            Trigger::TouchFlick,
            Trigger::TouchSwipe(SwipeDirection::Left),
            Trigger::TouchSwipe(SwipeDirection::Right),
            Trigger::TouchSwipe(SwipeDirection::Up),
            Trigger::TouchSwipe(SwipeDirection::Down),
        ]);
    }
    for zone in model.zone_numbers().filter(|_| model.has_touch()) {
        triggers.extend([Trigger::ZoneTap(zone), Trigger::ZonePress(zone)]);
    }
    triggers.extend(model.touch_button_numbers().map(Trigger::TouchButton));
    if model.has_info_window() {
        triggers.push(Trigger::Window);
    }
    triggers
}

fn store_of(fixture: &Fixture, model: &'static DeviceModel) -> LayerStore {
    if model.has_touch() || model.dials > 0 {
        with_touch_pages(&fixture.0, model)
    } else {
        LayerStore::open_at_model(&fixture.0, model).unwrap()
    }
}

#[test]
fn every_event_a_control_offers_is_in_its_snapshot_on_every_model() {
    for model in DeviceModel::connectable() {
        let fixture = Fixture::new();
        let store = store_of(&fixture, model);
        for (control, number) in controls_of(model) {
            let snapshot = control_triggers(&store, "Base", control, number).unwrap();
            for trigger in edited_triggers(model, control, number) {
                assert!(
                    snapshot.contains(&trigger),
                    "{}: {control:?} {number} edits {trigger:?}, not in {snapshot:?}",
                    model.id
                );
                let mut edited = store.clone();
                let before = state(&edited);
                let ((), edit) = edited
                    .edit_control("Base", control, number, |store| {
                        set_something(store, &trigger)
                    })
                    .unwrap_or_else(|error| {
                        panic!("{}: {control:?} {number} {trigger:?}: {error}", model.id)
                    });
                assert!(edit.changed(), "{}: {trigger:?}", model.id);
                edited.restore_control(&edit.before, &edit.after).unwrap();
                assert_eq!(state(&edited), before, "{}: {trigger:?}", model.id);
            }
        }
    }
}

#[test]
fn every_trigger_belongs_to_exactly_one_control_on_every_model() {
    for model in DeviceModel::connectable() {
        let fixture = Fixture::new();
        let store = store_of(&fixture, model);
        for trigger in every_trigger(model) {
            let owners: Vec<_> = controls_of(model)
                .into_iter()
                .filter(|(control, number)| {
                    store
                        .clone()
                        .edit_control("Base", *control, *number, |store| {
                            set_something(store, &trigger)
                        })
                        .is_ok()
                })
                .collect();
            assert_eq!(owners.len(), 1, "{}: {trigger:?} -> {owners:?}", model.id);
        }
    }
}

/// An edit that reaches past the control it is for is refused and changes nothing: it could
/// never be taken back, and a failed write of it could not be told.
#[test]
fn an_edit_that_changes_more_than_its_control_is_refused_and_changes_nothing() {
    let fixture = Fixture::new();
    let mut store = with_touch_pages(&fixture.0, &PLUS);
    store.create("Studio").unwrap();
    store
        .bind("Base", Trigger::ZoneTap(2), emit("tap"))
        .unwrap();
    let before = state(&store);
    type Edit = fn(&mut LayerStore) -> std::io::Result<()>;
    let outside: [(&str, ControlKind, u8, Edit); 7] = [
        ("a swipe from a section", ControlKind::Touch, 2, |store| {
            store.bind(
                "Base",
                Trigger::TouchSwipe(SwipeDirection::Up),
                emit("swipe"),
            )
        }),
        ("another section", ControlKind::Touch, 1, |store| {
            store.bind("Base", Trigger::ZoneTap(2), emit("other"))
        }),
        ("a section from the strip", ControlKind::Touch, 0, |store| {
            store.unbind("Base", &Trigger::ZoneTap(2)).map(|_| ())
        }),
        ("another key", ControlKind::Button, 1, |store| {
            store.bind("Base", Trigger::KeyPress(1), emit("own"))?;
            store.bind("Base", Trigger::KeyPress(2), emit("other"))
        }),
        ("the key of another page", ControlKind::Button, 1, |store| {
            store.bind("Studio", Trigger::KeyPress(1), emit("elsewhere"))
        }),
        ("a key from a dial", ControlKind::Encoder, 1, |store| {
            store.bind("Base", Trigger::KeyPress(1), emit("key"))
        }),
        ("a new page", ControlKind::Button, 1, |store| {
            store.create("Extra")
        }),
    ];
    for (what, control, number, edit) in outside {
        let error = store
            .edit_control("Base", control, number, edit)
            .expect_err(what);
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput, "{what}");
        assert!(
            error.to_string().contains("outside the selected control"),
            "{what}: {error}"
        );
        assert_eq!(state(&store), before, "{what}");
    }
}
