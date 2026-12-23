//! One control's appearance (its text and picture) as a value, and taking an edit of it back
//! only while the control still holds what the edit left, even though the edit deleted the
//! picture's file (odd/tasks/guided-workspace.md T7: S5, S8), through the public API.

use gtk::gdk_pixbuf::{Colorspace, Pixbuf};
use sdeck_plus::{
    button_text::{ButtonText, HorizontalAlignment, TextOrientation, VerticalAlignment},
    device_model::{DeviceModel, CLASSIC, NEO, PLUS, XL},
    layers::LayerStore,
    local_artwork::{
        control_exists, ArtworkEdit, ArtworkRestoreError, ArtworkStore, ArtworkTarget, UndoHistory,
        UndoStep, EDIT_CONFLICT, KEYPAD_BACKGROUND_FILE, MAX_KEPT_PICTURE_BYTES, UNDO_BYTES,
        UNDO_STEPS,
    },
    organization::Organization,
};
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

static NEXT: AtomicUsize = AtomicUsize::new(0);

const KEY: ArtworkTarget = ArtworkTarget::Keypad(1);
const WIDE: ArtworkTarget = ArtworkTarget::TouchStripBackground;

/// A scratch directory under the system temp dir, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "sdeck-artwork-edit-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    /// The store's data folder.
    fn root(&self) -> PathBuf {
        self.0.join("data")
    }

    /// A small picture of one colour, outside the data folder.
    fn picture(&self, name: &str, color: u32) -> PathBuf {
        let image = Pixbuf::new(Colorspace::Rgb, false, 8, 8, 8).unwrap();
        image.fill(color);
        let path = self.0.join(name);
        image.savev(&path, "png", &[]).unwrap();
        path
    }

    fn red(&self) -> PathBuf {
        self.picture("red.png", 0xff0000ff)
    }

    fn green(&self) -> PathBuf {
        self.picture("green.png", 0x00ff00ff)
    }

    fn open(&self) -> ArtworkStore {
        ArtworkStore::open_at_for_layer(self.root(), Some("Base")).unwrap()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Every file below `root` with its bytes: the configuration, the assets and anything left over.
fn files(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    fn walk(root: &Path, dir: &Path, found: &mut BTreeMap<PathBuf, Vec<u8>>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(root, &path, found);
            } else {
                found.insert(
                    path.strip_prefix(root).unwrap().to_owned(),
                    fs::read(&path).unwrap(),
                );
            }
        }
    }
    let mut found = BTreeMap::new();
    walk(root, root, &mut found);
    found
}

fn text(value: &str) -> ButtonText {
    ButtonText {
        text: value.into(),
        ..ButtonText::default()
    }
}

/// Text with every style and position field changed from the default.
fn styled(value: &str) -> ButtonText {
    ButtonText {
        text: value.into(),
        font_family: "Serif".into(),
        font_size: 36,
        orientation: TextOrientation::Vertical,
        horizontal_alignment: HorizontalAlignment::Right,
        vertical_alignment: VerticalAlignment::Bottom,
    }
}

fn set_text(store: &mut ArtworkStore, value: &str) -> ArtworkEdit {
    store
        .edit_control("Base", KEY, |store| {
            store.set_button_text_in_layer("Base", KEY, text(value))
        })
        .unwrap()
        .1
}

fn assign(
    store: &mut ArtworkStore,
    layer: &str,
    target: ArtworkTarget,
    source: &Path,
) -> (PathBuf, ArtworkEdit) {
    store
        .edit_control(layer, target, |store| {
            store.assign_in_layer(layer, target, source)
        })
        .unwrap()
}

fn clear(store: &mut ArtworkStore, layer: &str, target: ArtworkTarget) -> ArtworkEdit {
    store
        .edit_control(layer, target, |store| store.clear_in_layer(layer, target))
        .unwrap()
        .1
}

fn undo(store: &mut ArtworkStore, edit: &ArtworkEdit) -> Result<(), ArtworkRestoreError> {
    store.restore_control(&edit.before, &edit.after, |_, _| true)
}

fn is_conflict(result: Result<(), ArtworkRestoreError>) -> bool {
    matches!(result, Err(ArtworkRestoreError::Conflict))
}

fn is_unavailable(result: Result<(), ArtworkRestoreError>) -> bool {
    matches!(result, Err(ArtworkRestoreError::PictureUnavailable))
}

fn is_storage(result: Result<(), ArtworkRestoreError>) -> bool {
    matches!(result, Err(ArtworkRestoreError::Storage(_)))
}

#[test]
fn undoing_a_first_picture_removes_it_and_leaves_no_file_behind() {
    let scratch = Scratch::new();
    let mut store = scratch.open();
    let before = files(&scratch.root());

    let (path, edit) = assign(&mut store, "Base", KEY, &scratch.red());
    assert!(edit.changed() && edit.can_undo());
    assert!(path.is_file());

    undo(&mut store, &edit).unwrap();

    assert_eq!(store.assigned_path_in_layer("Base", KEY), None);
    assert_eq!(files(&scratch.root()), before);
}

#[test]
fn undoing_a_replaced_picture_brings_back_the_same_file_after_it_was_deleted() {
    let scratch = Scratch::new();
    let mut store = scratch.open();
    let (first, _) = assign(&mut store, "Base", KEY, &scratch.red());
    let before = files(&scratch.root());

    let (second, edit) = assign(&mut store, "Base", KEY, &scratch.green());
    assert!(!first.exists(), "the replaced asset is deleted by the edit");

    undo(&mut store, &edit).unwrap();

    assert_eq!(store.assigned_path_in_layer("Base", KEY), Some(first));
    assert!(!second.exists());
    assert_eq!(files(&scratch.root()), before);
    // What was put back loads again.
    let reopened = scratch.open();
    assert_eq!(reopened.snapshot_control("Base", KEY).unwrap(), edit.before);
}

#[test]
fn undoing_a_removal_puts_back_the_picture_and_the_text_with_its_style() {
    let scratch = Scratch::new();
    let mut store = scratch.open();
    assign(&mut store, "Base", KEY, &scratch.red());
    store
        .set_button_text_in_layer("Base", KEY, styled("Live"))
        .unwrap();
    store
        .set_button_text_in_layer("Base", ArtworkTarget::Keypad(2), text("neighbour"))
        .unwrap();
    let before = files(&scratch.root());

    let ((), edit) = store
        .edit_control("Base", KEY, |store| {
            store.clear_in_layer("Base", KEY)?;
            store.set_button_text_in_layer("Base", KEY, ButtonText::default())
        })
        .unwrap();
    assert!(!edit.before.is_empty() && edit.after.is_empty());

    undo(&mut store, &edit).unwrap();

    assert_eq!(
        store.button_text_in_layer("Base", KEY),
        Some(&styled("Live"))
    );
    assert!(store.assigned_path_in_layer("Base", KEY).is_some());
    assert_eq!(files(&scratch.root()), before);
}

#[test]
fn a_text_change_is_undone_without_keeping_a_copy_of_the_picture() {
    let scratch = Scratch::new();
    let mut store = scratch.open();
    assign(&mut store, "Base", KEY, &scratch.red());
    store
        .set_button_text_in_layer("Base", KEY, text("old"))
        .unwrap();
    let before = files(&scratch.root());

    let edit = set_text(&mut store, "new");

    assert_eq!(edit.retained_bytes(), 0);
    assert!(edit.can_undo());
    assert_eq!(edit.before.text(), Some(&text("old")));
    assert_eq!(edit.after.text(), Some(&text("new")));
    undo(&mut store, &edit).unwrap();
    assert_eq!(files(&scratch.root()), before);
}

#[test]
fn a_picture_change_keeps_the_bytes_of_both_states() {
    let scratch = Scratch::new();
    let mut store = scratch.open();
    let (red, green) = (scratch.red(), scratch.green());
    let (_, first) = assign(&mut store, "Base", KEY, &red);
    assert_eq!(
        first.retained_bytes() as u64,
        fs::metadata(&red).unwrap().len()
    );
    let (_, second) = assign(&mut store, "Base", KEY, &green);
    assert_eq!(
        second.retained_bytes() as u64,
        fs::metadata(&red).unwrap().len() + fs::metadata(&green).unwrap().len()
    );
}

#[test]
fn a_control_changed_after_the_edit_is_a_conflict_that_changes_nothing() {
    type Later = fn(&mut ArtworkStore, &Path);
    let later: [(&str, Later); 4] = [
        ("text", |store, _| {
            store
                .set_button_text_in_layer("Base", KEY, text("later"))
                .unwrap()
        }),
        ("picture", |store, picture| {
            store
                .assign_in_layer("Base", KEY, picture)
                .map(drop)
                .unwrap()
        }),
        ("cleared", |store, _| {
            store.clear_in_layer("Base", KEY).unwrap()
        }),
        ("key swap", |store, _| {
            store.swap_keys_in_layer("Base", 1, 2).unwrap()
        }),
    ];
    for (name, change) in later {
        let scratch = Scratch::new();
        let mut store = scratch.open();
        assign(&mut store, "Base", KEY, &scratch.red());
        let (_, edit) = assign(&mut store, "Base", KEY, &scratch.green());
        change(&mut store, &scratch.picture("blue.png", 0x0000ffff));
        let held = files(&scratch.root());

        let result = undo(&mut store, &edit);

        assert_eq!(
            result.as_ref().unwrap_err().to_string(),
            EDIT_CONFLICT,
            "{name}"
        );
        assert!(is_conflict(result), "{name}");
        assert_eq!(files(&scratch.root()), held, "{name}");
    }
}

#[test]
fn undoing_twice_is_a_conflict_and_the_swapped_states_redo() {
    let scratch = Scratch::new();
    let mut store = scratch.open();
    assign(&mut store, "Base", KEY, &scratch.red());
    let start = files(&scratch.root());
    let (green, edit) = assign(&mut store, "Base", KEY, &scratch.green());
    let changed = files(&scratch.root());

    undo(&mut store, &edit).unwrap();
    assert!(is_conflict(undo(&mut store, &edit)));
    assert_eq!(files(&scratch.root()), start);

    store
        .restore_control(&edit.after, &edit.before, |_, _| true)
        .unwrap();

    assert_eq!(store.assigned_path_in_layer("Base", KEY), Some(green));
    assert_eq!(files(&scratch.root()), changed);
}

#[test]
fn a_chain_of_edits_undoes_step_by_step_back_to_the_start() {
    let scratch = Scratch::new();
    let mut store = scratch.open();
    let mut states = vec![files(&scratch.root())];
    let mut edits = Vec::new();
    edits.push(assign(&mut store, "Base", KEY, &scratch.red()).1);
    states.push(files(&scratch.root()));
    edits.push(set_text(&mut store, "label"));
    states.push(files(&scratch.root()));
    edits.push(assign(&mut store, "Base", KEY, &scratch.green()).1);
    states.push(files(&scratch.root()));
    edits.push(clear(&mut store, "Base", KEY));

    while let Some(edit) = edits.pop() {
        undo(&mut store, &edit).unwrap();
        assert_eq!(files(&scratch.root()), states.pop().unwrap());
    }
    assert!(states.is_empty());
}

#[test]
fn a_shared_picture_stays_while_another_control_uses_it() {
    let scratch = Scratch::new();
    let mut store = scratch.open();
    let zone = ArtworkTarget::EncoderZone(1);
    let (asset, _) = assign(&mut store, "Base", zone, &scratch.red());
    store
        .copy_touchscreen_assignments(&[("Base".into(), "Other".into())])
        .unwrap();
    let both = files(&scratch.root());

    let first = clear(&mut store, "Base", zone);
    assert!(asset.is_file(), "the other page still shows it");
    let second = clear(&mut store, "Other", zone);
    assert!(!asset.exists());

    // The first removal is undone although its picture's last owner is gone by now.
    undo(&mut store, &first).unwrap();
    assert_eq!(
        store.assigned_path_in_layer("Base", zone),
        Some(asset.clone())
    );
    assert_eq!(store.assigned_path_in_layer("Other", zone), None);
    undo(&mut store, &second).unwrap();
    assert_eq!(store.assigned_path_in_layer("Other", zone), Some(asset));
    assert_eq!(files(&scratch.root()), both);
}

#[test]
fn the_classic_keypad_background_is_undone_in_its_own_file() {
    let scratch = Scratch::new();
    let root = scratch.0.join("data/devices/classic");
    let mut store = ArtworkStore::open_at_for_layer_model(&root, Some("Base"), &CLASSIC).unwrap();
    store
        .assign_in_layer("Base", ArtworkTarget::Keypad(15), scratch.red())
        .unwrap();
    let conf = fs::read(root.join("artwork.conf")).unwrap();
    let empty = files(&root);

    let (_, set) = assign(&mut store, "Base", WIDE, &scratch.red());
    let first = files(&root);
    let (_, replace) = assign(&mut store, "Base", WIDE, &scratch.green());
    let second = files(&root);
    let removed = clear(&mut store, "Base", WIDE);
    assert!(!root.join(KEYPAD_BACKGROUND_FILE).exists());

    for (edit, state) in [(&removed, &second), (&replace, &first), (&set, &empty)] {
        undo(&mut store, edit).unwrap();
        assert_eq!(&files(&root), state);
        assert_eq!(fs::read(root.join("artwork.conf")).unwrap(), conf);
    }
}

/// Touch pages initialized, so strip pictures belong to a touch page.
fn with_touch_pages(root: &Path, model: &'static DeviceModel) -> (LayerStore, ArtworkStore) {
    let mut artwork = ArtworkStore::open_at_for_layer_model(root, Some("Base"), model).unwrap();
    let mut layers = LayerStore::open_at_model(root, model).unwrap();
    let organization = Organization::open_at(root, &layers).unwrap();
    layers
        .initialize_touchscreens(&organization, &mut artwork)
        .unwrap();
    (layers, artwork)
}

#[test]
fn strip_and_section_pictures_are_undone_on_their_touch_page() {
    let scratch = Scratch::new();
    let (layers, mut store) = with_touch_pages(&scratch.root(), &PLUS);
    for target in [WIDE, ArtworkTarget::EncoderZone(3)] {
        let owner = layers.artwork_owner("Base", target).to_owned();
        assert_ne!(owner, "Base", "{target:?} lives on a touch page");
        assign(&mut store, &owner, target, &scratch.red());
        let before = files(&scratch.root());
        let edit = clear(&mut store, &owner, target);
        assert_eq!(edit.before.layer(), owner);
        assert_eq!(edit.before.target(), target);
        assert!(edit.before.has_picture() && !edit.after.has_picture());

        store
            .restore_control(&edit.before, &edit.after, |layer, target| {
                control_exists(&layers, layer, target)
            })
            .unwrap();

        assert_eq!(files(&scratch.root()), before, "{target:?}");
    }
}

#[test]
fn the_neo_window_picture_is_undone_on_its_keypad_page() {
    let scratch = Scratch::new();
    let root = scratch.0.join("data/devices/neo");
    let mut store = ArtworkStore::open_at_for_layer_model(&root, Some("Base"), &NEO).unwrap();
    assign(&mut store, "Base", WIDE, &scratch.red());
    let before = files(&root);
    let edit = clear(&mut store, "Base", WIDE);
    undo(&mut store, &edit).unwrap();
    assert_eq!(files(&root), before);
}

#[test]
fn a_removed_page_is_a_conflict_and_gets_no_row_back() {
    let scratch = Scratch::new();
    let mut store = scratch.open();
    let mut layers = LayerStore::open_at(scratch.root()).unwrap();
    layers.create("Studio").unwrap();
    assign(&mut store, "Studio", KEY, &scratch.red());
    let edit = clear(&mut store, "Studio", KEY);
    assert!(layers.remove("Studio").unwrap());
    store.remove_layer("Studio").unwrap();
    let held = files(&scratch.root());

    let result = store.restore_control(&edit.before, &edit.after, |name, _| {
        layers.has_configuration_owner(name)
    });

    assert!(is_conflict(result));
    assert_eq!(files(&scratch.root()), held);
}

#[test]
fn a_state_of_another_model_or_control_is_refused() {
    let scratch = Scratch::new();
    let mut plus = scratch.open();
    let classic_root = scratch.root().join("devices/classic");
    let mut classic =
        ArtworkStore::open_at_for_layer_model(&classic_root, Some("Base"), &CLASSIC).unwrap();
    let (_, edit) = assign(&mut plus, "Base", KEY, &scratch.red());
    let held = files(&scratch.root());

    // Its "before" is empty, so only the store it came from makes it different.
    assert!(is_storage(classic.restore_control(
        &edit.after,
        &edit.after,
        |_, _| true
    )));
    assert!(is_storage(undo(&mut classic, &edit)));
    let other = plus
        .snapshot_control("Base", ArtworkTarget::Keypad(2))
        .unwrap();
    assert!(is_storage(plus.restore_control(
        &other,
        &edit.after,
        |_, _| true
    )));
    assert_eq!(files(&scratch.root()), held);
}

#[test]
fn targets_the_model_lacks_are_refused_before_anything_runs() {
    let scratch = Scratch::new();
    let root = scratch.0.join("data/devices/xl");
    let mut xl = ArtworkStore::open_at_for_layer_model(&root, Some("Base"), &XL).unwrap();
    let mut plus = scratch.open();
    let source = scratch.red();
    let refused = |store: &mut ArtworkStore, target| {
        let assigned = store.assign_in_layer("Base", target, &source).unwrap_err();
        assert_eq!(assigned.kind(), io::ErrorKind::InvalidInput);
        assert_eq!(assigned.to_string(), "unsupported artwork target");
        assert_eq!(
            fs::read_dir(store.root().join("assets")).unwrap().count(),
            0
        );
        assert_eq!(
            store.snapshot_control("Base", target).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        let result = store.edit_control("Base", target, |_| -> io::Result<()> {
            panic!("the edit must not run")
        });
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::InvalidInput);
    };
    refused(&mut xl, WIDE);
    refused(&mut plus, ArtworkTarget::Keypad(9));
    refused(&mut plus, ArtworkTarget::EncoderZone(5));
}

/// The one asset of the store.
fn only_asset(root: &Path) -> PathBuf {
    let mut assets = fs::read_dir(root.join("assets"))
        .unwrap()
        .map(|entry| entry.unwrap().path());
    let asset = assets.next().unwrap();
    assert!(assets.next().is_none());
    asset
}

/// Make the file `bytes` long; sparse, so it only reports the size.
fn pad(path: &Path, bytes: u64) {
    fs::OpenOptions::new()
        .write(true)
        .open(path)
        .unwrap()
        .set_len(bytes)
        .unwrap();
}

#[test]
fn a_missing_picture_can_be_replaced_but_not_brought_back() {
    let scratch = Scratch::new();
    let mut store = scratch.open();
    assign(&mut store, "Base", KEY, &scratch.red());
    fs::remove_file(only_asset(&scratch.root())).unwrap();

    let (_, edit) = assign(&mut store, "Base", KEY, &scratch.green());
    assert!(!edit.can_undo());
    let held = files(&scratch.root());

    assert!(is_unavailable(undo(&mut store, &edit)));

    assert_eq!(files(&scratch.root()), held);
}

#[test]
fn a_corrupt_picture_is_never_written_back() {
    let scratch = Scratch::new();
    let mut store = scratch.open();
    assign(&mut store, "Base", KEY, &scratch.red());
    fs::write(only_asset(&scratch.root()), b"not a picture").unwrap();
    let edit = clear(&mut store, "Base", KEY);
    let held = files(&scratch.root());

    assert!(is_unavailable(undo(&mut store, &edit)));

    assert_eq!(files(&scratch.root()), held);
    assert!(scratch.open().diagnostics().is_empty());
}

#[test]
fn a_corrupt_picture_another_control_holds_is_not_referenced_again() {
    let scratch = Scratch::new();
    let mut store = scratch.open();
    let zone = ArtworkTarget::EncoderZone(1);
    let (asset, _) = assign(&mut store, "Base", zone, &scratch.red());
    store
        .copy_touchscreen_assignments(&[("Base".into(), "Other".into())])
        .unwrap();
    let edit = clear(&mut store, "Base", zone);
    fs::write(&asset, b"not a picture").unwrap();
    let held = files(&scratch.root());

    assert!(is_unavailable(undo(&mut store, &edit)));

    assert_eq!(files(&scratch.root()), held);
}

#[test]
fn a_picture_above_the_kept_size_is_not_copied() {
    let scratch = Scratch::new();
    let mut store = scratch.open();
    assign(&mut store, "Base", KEY, &scratch.red());
    pad(
        &only_asset(&scratch.root()),
        MAX_KEPT_PICTURE_BYTES as u64 + 1,
    );

    let edit = clear(&mut store, "Base", KEY);

    assert_eq!(edit.retained_bytes(), 0);
    assert!(!edit.can_undo());
    assert!(is_unavailable(undo(&mut store, &edit)));
    assert_eq!(store.assigned_path_in_layer("Base", KEY), None);
}

#[test]
fn a_portable_picture_row_returns_without_a_file_being_created() {
    let scratch = Scratch::new();
    fs::create_dir_all(scratch.root()).unwrap();
    fs::write(
        scratch.root().join("artwork.conf"),
        "streamdeck-artwork-v3\n42617365\tkeypad-1\t./imagenes/logo.png\n",
    )
    .unwrap();
    let mut store = scratch.open();
    let before = files(&scratch.root());
    let edit = clear(&mut store, "Base", KEY);
    assert!(edit.can_undo());

    undo(&mut store, &edit).unwrap();

    assert_eq!(files(&scratch.root()), before);
}

#[test]
fn a_failed_write_leaves_configuration_and_files_as_they_were() {
    let scratch = Scratch::new();
    let mut store = scratch.open();
    assign(&mut store, "Base", KEY, &scratch.red());
    let before = files(&scratch.root());
    let (_, edit) = assign(&mut store, "Base", KEY, &scratch.green());
    let held = files(&scratch.root());
    let block = scratch.root().join("artwork.conf.tmp");
    fs::create_dir(&block).unwrap();

    assert!(is_storage(undo(&mut store, &edit)));

    assert_eq!(files(&scratch.root()), held, "the revived file is removed");
    assert_eq!(store.snapshot_control("Base", KEY).unwrap(), edit.after);
    fs::remove_dir(block).unwrap();
    undo(&mut store, &edit).unwrap();
    assert_eq!(files(&scratch.root()), before);
}

#[test]
fn a_failed_background_write_leaves_no_file_behind() {
    let scratch = Scratch::new();
    let root = scratch.0.join("data/devices/classic");
    let mut store = ArtworkStore::open_at_for_layer_model(&root, Some("Base"), &CLASSIC).unwrap();
    assign(&mut store, "Base", WIDE, &scratch.red());
    let edit = clear(&mut store, "Base", WIDE);
    let held = files(&root);
    fs::create_dir(root.join(format!("{KEYPAD_BACKGROUND_FILE}.tmp"))).unwrap();

    assert!(is_storage(undo(&mut store, &edit)));

    assert_eq!(files(&root), held);
}

#[test]
fn an_edit_that_fails_midway_puts_back_the_steps_it_had_completed() {
    let scratch = Scratch::new();
    let mut store = scratch.open();
    assign(&mut store, "Base", KEY, &scratch.red());
    store
        .set_button_text_in_layer("Base", KEY, styled("kept"))
        .unwrap();
    let before = files(&scratch.root());
    let green = scratch.green();

    let result = store.edit_control("Base", KEY, |store| {
        store.assign_in_layer("Base", KEY, &green)?;
        store.set_button_text_in_layer("Base", KEY, text("half done"))?;
        store.set_button_text_in_layer(
            "Base",
            KEY,
            ButtonText {
                font_size: 0,
                ..text("refused")
            },
        )
    });

    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::InvalidInput);
    assert_eq!(files(&scratch.root()), before);
    assert_eq!(
        store.button_text_in_layer("Base", KEY),
        Some(&styled("kept"))
    );
}

#[test]
fn an_edit_that_fails_on_a_missing_source_writes_nothing() {
    let scratch = Scratch::new();
    let mut store = scratch.open();
    assign(&mut store, "Base", KEY, &scratch.red());
    let before = files(&scratch.root());
    let missing = scratch.0.join("missing.png");

    let result = store.edit_control("Base", KEY, |store| {
        store.assign_in_layer("Base", KEY, &missing)
    });

    assert!(result.is_err());
    assert_eq!(files(&scratch.root()), before);
}

#[test]
fn an_unchanged_control_is_never_rewritten() {
    let scratch = Scratch::new();
    fs::create_dir_all(scratch.root()).unwrap();
    // An older header is rewritten by any save: it must survive a no-op.
    let conf = "streamdeck-artwork-v2\n";
    fs::write(scratch.root().join("artwork.conf"), conf).unwrap();
    let mut store = scratch.open();
    fs::create_dir(scratch.root().join("artwork.conf.tmp")).unwrap();

    let ((), edit) = store.edit_control("Base", KEY, |_| Ok(())).unwrap();
    assert!(!edit.changed());
    undo(&mut store, &edit).unwrap();
    let failed = store.edit_control("Base", KEY, |_| -> io::Result<()> {
        Err(io::Error::other("nothing was done"))
    });

    assert_eq!(failed.unwrap_err().to_string(), "nothing was done");
    assert_eq!(
        fs::read_to_string(scratch.root().join("artwork.conf")).unwrap(),
        conf
    );
}

#[test]
fn a_store_with_rows_it_does_not_know_refuses_every_edit_and_undo() {
    let scratch = Scratch::new();
    let mut store = scratch.open();
    let (_, edit) = assign(&mut store, "Base", KEY, &scratch.red());
    drop(store);
    let conf = scratch.root().join("artwork.conf");
    let mut rows = fs::read_to_string(&conf).unwrap();
    rows.push_str("42617365\tside-screen-1\tfuture.png\n");
    fs::write(&conf, rows).unwrap();
    let held = files(&scratch.root());
    let mut store = ArtworkStore::open_at(scratch.root()).unwrap();
    assert!(!store.diagnostics().is_empty());

    let result = store.edit_control("Base", KEY, |_| -> io::Result<()> {
        panic!("the edit must not run")
    });
    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::InvalidData);
    assert!(is_storage(undo(&mut store, &edit)));
    assert_eq!(files(&scratch.root()), held);
}

#[test]
fn a_burst_of_saves_merges_into_one_step_that_undoes_to_its_start() {
    // The picture changes first, or between two text saves: either way one Undo goes back.
    for picture_first in [true, false] {
        let scratch = Scratch::new();
        let mut store = scratch.open();
        assign(&mut store, "Base", KEY, &scratch.red());
        store
            .set_button_text_in_layer("Base", KEY, text("start"))
            .unwrap();
        let before = files(&scratch.root());
        let green = scratch.green();
        let mut burst = if picture_first {
            assign(&mut store, "Base", KEY, &green).1
        } else {
            set_text(&mut store, "H")
        };
        let mut later = vec![set_text(&mut store, "He")];
        if !picture_first {
            later.push(assign(&mut store, "Base", KEY, &green).1);
        }
        later.push(set_text(&mut store, "Hel"));
        for edit in &later {
            burst = burst.then(edit).unwrap();
        }

        assert!(burst.changed() && burst.can_undo());
        assert_eq!(burst.after.text(), Some(&text("Hel")));
        undo(&mut store, &burst).unwrap();
        assert_eq!(files(&scratch.root()), before, "picture {picture_first}");
        // Its other direction is kept too.
        store
            .restore_control(&burst.after, &burst.before, |_, _| true)
            .unwrap();
        assert_eq!(store.button_text_in_layer("Base", KEY), Some(&text("Hel")));
    }
}

#[test]
fn edits_of_two_controls_or_with_a_change_between_them_do_not_merge() {
    let scratch = Scratch::new();
    let mut store = scratch.open();
    let first = set_text(&mut store, "a");
    let other = assign(&mut store, "Base", ArtworkTarget::Keypad(2), &scratch.red()).1;
    assert!(first.then(&other).is_none());
    store
        .set_button_text_in_layer("Base", KEY, text("from elsewhere"))
        .unwrap();
    let second = set_text(&mut store, "b");
    assert!(first.then(&second).is_none());
}

/// A history entry of a known size, to fill the history without large files.
struct Step {
    number: usize,
    bytes: usize,
}

impl UndoStep for Step {
    fn retained_bytes(&self) -> usize {
        self.bytes
    }

    fn concerns(&self, _layer: &str) -> bool {
        false
    }
}

fn drain(mut history: UndoHistory<Step>) -> Vec<usize> {
    let mut numbers = Vec::new();
    while let Some(step) = history.pop() {
        numbers.push(step.number);
    }
    numbers
}

#[test]
fn the_history_keeps_the_newest_fifty_steps() {
    assert_eq!(UNDO_STEPS, 50);
    let mut history = UndoHistory::default();
    assert!(history.is_empty() && history.pop().is_none());
    for number in 0..UNDO_STEPS + 3 {
        history.push(Step { number, bytes: 0 });
    }
    assert_eq!(history.len(), UNDO_STEPS);
    // Undo takes the newest first; the three oldest are gone.
    assert_eq!(
        drain(history),
        (3..UNDO_STEPS + 3).rev().collect::<Vec<_>>()
    );
}

#[test]
fn the_history_drops_the_oldest_steps_to_stay_within_its_byte_bound() {
    // Every ArtworkEdit fits: two kept pictures of the largest size.
    const { assert!(UNDO_BYTES >= 2 * MAX_KEPT_PICTURE_BYTES) };
    let quarter = UNDO_BYTES / 4;
    let mut history = UndoHistory::default();
    for number in 0..4 {
        history.push(Step {
            number,
            bytes: quarter,
        });
    }
    assert_eq!((history.len(), history.retained_bytes()), (4, UNDO_BYTES));
    history.push(Step {
        number: 4,
        bytes: 1,
    });
    assert_eq!(
        (history.len(), history.retained_bytes()),
        (4, 3 * quarter + 1)
    );
    // The newest step stays even alone above the bound.
    history.push(Step {
        number: 5,
        bytes: UNDO_BYTES + 1,
    });
    assert_eq!(drain(history), [5]);
}

#[test]
fn a_step_can_be_taken_out_of_the_middle_and_put_back_where_it_was() {
    let mut history = UndoHistory::default();
    for number in 0..4 {
        history.push(Step { number, bytes: 0 });
    }
    let taken = history.remove(1).expect("the second step");
    assert_eq!(taken.number, 1);
    history.insert(1, taken);
    history.get_mut(3).expect("the newest").number = 30;
    assert_eq!(
        history.iter().map(|step| step.number).collect::<Vec<_>>(),
        [0, 1, 2, 30]
    );
    // Past the end is the end.
    history.insert(
        9,
        Step {
            number: 9,
            bytes: 0,
        },
    );
    history.retain(|step| step.number != 1);
    assert_eq!(drain(history), [9, 30, 2, 0]);
}

#[test]
fn the_history_holds_edits_and_clears() {
    let scratch = Scratch::new();
    let mut store = scratch.open();
    let (_, edit) = assign(&mut store, "Base", KEY, &scratch.red());
    let bytes = edit.retained_bytes();
    let mut history = UndoHistory::default();
    history.push(edit);
    assert_eq!(history.retained_bytes(), bytes);
    undo(&mut store, &history.pop().unwrap()).unwrap();
    history.push(set_text(&mut store, "x"));
    history.clear();
    assert!(history.is_empty());
}

#[test]
fn a_new_page_reusing_a_removed_name_gets_nothing_back() {
    let scratch = Scratch::new();
    let (mut layers, mut store) = with_touch_pages(&scratch.root(), &PLUS);
    let zone = ArtworkTarget::EncoderZone(2);
    let page = layers.create_touchscreen_page("Base").unwrap();
    assign(&mut store, &page, zone, &scratch.red());
    let edit = clear(&mut store, &page, zone);
    layers.remove_touchscreen_page("Base", &page).unwrap();
    store.remove_layers(std::slice::from_ref(&page)).unwrap();
    let reused = layers.create_touchscreen_page("Base").unwrap();
    assert_eq!(reused, page);
    let result = store.restore_control(&edit.before, &edit.after, |name, _| {
        layers.has_configuration_owner(name)
    });
    assert!(is_conflict(result));
    assert_eq!(store.assigned_path_in_layer(&reused, zone), None);
}

#[test]
fn a_new_keypad_page_reusing_a_removed_name_gets_nothing_back() {
    let scratch = Scratch::new();
    let mut store = scratch.open();
    let mut layers = LayerStore::open_at(scratch.root()).unwrap();
    let (_, elsewhere) = assign(&mut store, "Base", KEY, &scratch.red());
    layers.create("Studio").unwrap();
    assign(&mut store, "Studio", KEY, &scratch.red());
    let edit = clear(&mut store, "Studio", KEY);
    assert!(layers.remove("Studio").unwrap());
    // The page holds no artwork row by now; the store is told of the removal all the same.
    assert!(store.snapshot_control("Studio", KEY).unwrap().is_empty());
    store.remove_layer("Studio").unwrap();
    layers.create("Studio").unwrap();
    let held = files(&scratch.root());

    let result = store.restore_control(&edit.before, &edit.after, |layer, target| {
        control_exists(&layers, layer, target)
    });

    assert!(is_conflict(result));
    assert_eq!(files(&scratch.root()), held);
    // Only the removed page's steps are stale: others and the new page's own work.
    undo(&mut store, &elsewhere).unwrap();
    let (_, new_step) = assign(&mut store, "Studio", KEY, &scratch.green());
    undo(&mut store, &new_step).unwrap();
}

#[test]
fn a_removal_that_fails_leaves_the_steps_usable() {
    let scratch = Scratch::new();
    let mut store = scratch.open();
    let (_, edit) = assign(&mut store, "Studio", KEY, &scratch.red());
    let block = scratch.root().join("artwork.conf.tmp");
    fs::create_dir(&block).unwrap();
    assert!(store.remove_layer("Studio").is_err());
    fs::remove_dir(block).unwrap();

    undo(&mut store, &edit).unwrap();

    assert_eq!(store.assigned_path_in_layer("Studio", KEY), None);
}

#[test]
fn a_burst_does_not_merge_across_a_removal_of_its_page() {
    let scratch = Scratch::new();
    let mut store = scratch.open();
    assign(&mut store, "Studio", KEY, &scratch.red());
    // It ends empty, as the new page of the same name starts.
    let first = clear(&mut store, "Studio", KEY);
    store.remove_layer("Studio").unwrap();
    let second = assign(&mut store, "Studio", KEY, &scratch.green()).1;
    assert!(first.then(&second).is_none());
}

#[test]
fn a_store_opened_again_refuses_earlier_steps_unless_it_continues_them() {
    let scratch = Scratch::new();
    let mut store = scratch.open();
    let (_, edit) = assign(&mut store, "Base", KEY, &scratch.red());
    assign(&mut store, "Studio", KEY, &scratch.red());
    let removed = clear(&mut store, "Studio", KEY);
    store.remove_layer("Studio").unwrap();
    let held = files(&scratch.root());

    // An import or a reload opens the store anew: equal rows do not say nothing happened.
    let mut reloaded = scratch.open();
    assert!(is_conflict(undo(&mut reloaded, &edit)));
    assert_eq!(files(&scratch.root()), held);

    // A reload within one session takes the earlier steps up, removals included.
    reloaded.continue_from(&store).unwrap();
    assert!(is_conflict(undo(&mut reloaded, &removed)));
    assert_eq!(files(&scratch.root()), held);
    undo(&mut reloaded, &edit).unwrap();

    let mut other = ArtworkStore::open_at_for_layer(scratch.0.join("other"), Some("Base")).unwrap();
    assert_eq!(
        other.continue_from(&store).unwrap_err().kind(),
        io::ErrorKind::InvalidInput
    );
}

#[test]
fn the_history_drops_every_step_of_a_layer() {
    let scratch = Scratch::new();
    let mut store = scratch.open();
    let mut history = UndoHistory::default();
    for (layer, label) in [
        ("Base", "a"),
        ("Studio", "b"),
        ("Base", "c"),
        ("Studio", "d"),
    ] {
        let edit = store
            .edit_control(layer, KEY, |store| {
                store.set_button_text_in_layer(layer, KEY, text(label))
            })
            .unwrap()
            .1;
        history.push(edit);
    }

    history.drop_layer("Studio");

    assert_eq!(history.len(), 2);
    for label in ["c", "a"] {
        assert_eq!(history.pop().unwrap().after.text(), Some(&text(label)));
    }
}

#[test]
fn a_section_merged_away_gets_no_hidden_picture_back() {
    let scratch = Scratch::new();
    let (mut layers, mut store) = with_touch_pages(&scratch.root(), &PLUS);
    let zone = ArtworkTarget::EncoderZone(2);
    let page = layers.artwork_owner("Base", zone).to_owned();
    assign(&mut store, &page, zone, &scratch.red());
    let edit = clear(&mut store, &page, zone);
    let (_, leading) = assign(
        &mut store,
        &page,
        ArtworkTarget::EncoderZone(1),
        &scratch.green(),
    );
    layers.merge_sections(&page, 1, 2).unwrap();
    let held = files(&scratch.root());

    let result = store.restore_control(&edit.before, &edit.after, |layer, target| {
        control_exists(&layers, layer, target)
    });

    assert!(is_conflict(result));
    assert_eq!(files(&scratch.root()), held);
    // The first section is the merged one: its steps still undo.
    store
        .restore_control(&leading.before, &leading.after, |layer, target| {
            control_exists(&layers, layer, target)
        })
        .unwrap();
    // Split again, the section is a control of its own.
    layers.split_section(&page, 1).unwrap();
    store
        .restore_control(&edit.before, &edit.after, |layer, target| {
            control_exists(&layers, layer, target)
        })
        .unwrap();
    assert!(store.assigned_path_in_layer(&page, zone).is_some());
}

/// The ways a picture can be impossible to copy into a snapshot.
type Damage = fn(&Path);
const UNCOPYABLE: [(&str, Damage); 3] = [
    ("too large", |asset| {
        pad(asset, MAX_KEPT_PICTURE_BYTES as u64 + 1)
    }),
    ("corrupt", |asset| {
        fs::write(asset, b"not a picture").unwrap()
    }),
    ("missing", |asset| fs::remove_file(asset).unwrap()),
];

#[test]
fn a_failed_edit_keeps_a_picture_it_had_no_copy_of() {
    for (name, damage) in UNCOPYABLE {
        for replace in [false, true] {
            let scratch = Scratch::new();
            let mut store = scratch.open();
            assign(&mut store, "Base", KEY, &scratch.red());
            store
                .set_button_text_in_layer("Base", KEY, text("kept"))
                .unwrap();
            damage(&only_asset(&scratch.root()));
            let before = files(&scratch.root());
            let green = scratch.green();

            let result = store.edit_control("Base", KEY, |store| {
                if replace {
                    store.assign_in_layer("Base", KEY, &green)?;
                } else {
                    store.clear_in_layer("Base", KEY)?;
                }
                store.set_button_text_in_layer(
                    "Base",
                    KEY,
                    ButtonText {
                        font_size: 0,
                        ..text("refused")
                    },
                )
            });

            // The step's own error: putting back did not fail.
            assert_eq!(
                result.unwrap_err().to_string(),
                "button font size must be 6..=120 pixels",
                "{name}, replace {replace}"
            );
            assert_eq!(files(&scratch.root()), before, "{name}, replace {replace}");
        }
    }
}

#[test]
fn a_rollback_that_cannot_be_written_keeps_the_picture_file() {
    let scratch = Scratch::new();
    let mut store = scratch.open();
    assign(&mut store, "Base", KEY, &scratch.red());
    let asset = only_asset(&scratch.root());
    let bytes = fs::read(&asset).unwrap();
    let block = scratch.root().join("artwork.conf.tmp");

    let result = store.edit_control("Base", KEY, |store| {
        store.clear_in_layer("Base", KEY)?;
        fs::create_dir(&block)?;
        Err::<(), _>(io::Error::other("a later step failed"))
    });

    let message = result.unwrap_err().to_string();
    assert!(
        message.starts_with("a later step failed; the control could not be put back: "),
        "{message}"
    );
    assert_eq!(fs::read(&asset).unwrap(), bytes);
}

#[test]
fn a_classic_rollback_that_cannot_be_written_loses_no_picture_and_disk_matches_memory() {
    let scratch = Scratch::new();
    let root = scratch.0.join("data/devices/classic");
    let open = || ArtworkStore::open_at_for_layer_model(&root, Some("Base"), &CLASSIC).unwrap();
    let mut store = open();
    let (key, _) = assign(&mut store, "Base", KEY, &scratch.red());
    let (background, _) = assign(&mut store, "Base", WIDE, &scratch.green());
    let originals = [&key, &background].map(|asset| (asset.clone(), fs::read(asset).unwrap()));
    let replacement = scratch.picture("blue.png", 0x0000ffff);
    let block = root.join("artwork.conf.tmp");

    let result = store.edit_control("Base", KEY, |store| {
        store.clear_in_layer("Base", WIDE)?;
        store.assign_in_layer("Base", KEY, &replacement)?;
        // artwork.conf can no longer be written, so putting the rows back fails too.
        fs::create_dir(&block)?;
        Err::<(), _>(io::Error::other("a later step failed"))
    });

    let message = result.unwrap_err().to_string();
    assert!(
        message.starts_with("a later step failed; the control could not be put back: "),
        "{message}"
    );
    for (asset, bytes) in originals {
        assert_eq!(fs::read(&asset).unwrap(), bytes, "{}", asset.display());
    }
    fs::remove_dir(block).unwrap();
    let reopened = open();
    for target in [KEY, WIDE] {
        assert_eq!(
            reopened.assigned_path_in_layer("Base", target),
            store.assigned_path_in_layer("Base", target),
            "{target:?}"
        );
    }
}

#[test]
fn an_edit_of_several_steps_leaves_only_the_picture_in_use() {
    let scratch = Scratch::new();
    let mut store = scratch.open();
    assign(&mut store, "Base", KEY, &scratch.red());
    let (green, blue) = (scratch.green(), scratch.picture("blue.png", 0x0000ffff));

    let (last, edit) = store
        .edit_control("Base", KEY, |store| {
            store.assign_in_layer("Base", KEY, &green)?;
            store.assign_in_layer("Base", KEY, &blue)
        })
        .unwrap();

    assert_eq!(only_asset(&scratch.root()), last);
    undo(&mut store, &edit).unwrap();
    assert!(only_asset(&scratch.root()).is_file());
}

/// The bytes this thread has read from files so far (Linux task I/O accounting).
#[cfg(target_os = "linux")]
fn bytes_read() -> u64 {
    fs::read_to_string("/proc/thread-self/io")
        .unwrap()
        .lines()
        .find_map(|line| line.strip_prefix("rchar: "))
        .unwrap()
        .parse()
        .unwrap()
}

#[cfg(target_os = "linux")]
#[test]
fn a_picture_is_read_only_when_it_changes() {
    const SIZE: u64 = 4 * 1024 * 1024;
    let scratch = Scratch::new();
    let mut store = scratch.open();
    assign(&mut store, "Base", KEY, &scratch.red());
    pad(&only_asset(&scratch.root()), SIZE);

    let start = bytes_read();
    let edit = set_text(&mut store, "typed");
    undo(&mut store, &edit).unwrap();
    let text_only = bytes_read() - start;
    assert!(text_only < SIZE / 4, "{text_only} bytes read");

    // A picture change needs one copy of the picture it replaces.
    let start = bytes_read();
    clear(&mut store, "Base", KEY);
    let changed = bytes_read() - start;
    assert!((SIZE..2 * SIZE).contains(&changed), "{changed} bytes read");
}
