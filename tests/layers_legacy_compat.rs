//! A `layers.conf` written by the base format (before independent information bindings) still
//! loads, round-trips and keeps its rules: built-in information stays on its legacy `info` rows,
//! never `info2`, and the Neo's information window still needs its own entry.

use sdeck_plus::{
    device_model::{NEO, PLUS},
    info::InfoSource,
    layers::{LayerStore, Trigger},
};
use std::fs;
use std::path::{Path, PathBuf};

/// Lines of a base-format file, tab separated. `42617365` is the hex of `Base`.
const LEGACY: [&str; 9] = [
    "streamdeck-layers-v1",
    "active\t42617365",
    "layer\t42617365",
    "binding\t42617365\tk:1\tnone",
    "binding\t42617365\tk:2\tnone",
    "binding\t42617365\twindow\tnone",
    "pagereturn\t42617365\tk:1\t42617365\t3",
    "info\t42617365\tk:2\tclock",
    "info\t42617365\twindow\tvolume",
];

struct Root(PathBuf);

impl Root {
    fn with_legacy_file() -> Self {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("sdeck-legacy-{}-{n}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        fs::write(path.join("layers.conf"), LEGACY.join("\n") + "\n").unwrap();
        Self(path)
    }

    fn empty() -> Self {
        let root = Self::with_legacy_file();
        fs::remove_file(root.path().join("layers.conf")).unwrap();
        root
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn conf(&self) -> String {
        fs::read_to_string(self.0.join("layers.conf")).unwrap()
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn rows<'a>(text: &'a str, prefix: &str) -> Vec<&'a str> {
    text.lines()
        .filter(|line| line.split('\t').next() == Some(prefix))
        .collect()
}

#[test]
fn the_plus_loads_the_legacy_key_information_as_its_clock_source() {
    let root = Root::with_legacy_file();
    let store = LayerStore::open_at(root.path()).unwrap();
    assert_eq!(
        store.info_source("Base", &Trigger::KeyPress(2)),
        Some(InfoSource::Clock)
    );
    assert_eq!(store.information("Base", &Trigger::KeyPress(2)), None);
    assert_eq!(store.info_source("Base", &Trigger::KeyPress(1)), None);
}

#[test]
fn the_neo_loads_the_legacy_window_information_as_its_volume_source() {
    let root = Root::with_legacy_file();
    let store = LayerStore::open_at_model(root.path(), &NEO).unwrap();
    assert_eq!(
        store.info_source("Base", &Trigger::Window),
        Some(InfoSource::Volume)
    );
    assert_eq!(
        store.info_source("Base", &Trigger::KeyPress(2)),
        Some(InfoSource::Clock)
    );
    assert_eq!(store.information("Base", &Trigger::Window), None);
}

#[test]
fn persisting_rewrites_the_same_legacy_info_rows_and_never_an_info2_row() {
    // The window exists on the Neo only: the Plus drops that control's rows when it loads, as
    // it always has, and rewrites the key's row unchanged.
    for (model, expected) in [
        (&PLUS, vec!["info\t42617365\tk:2\tclock"]),
        (
            &NEO,
            vec![
                "info\t42617365\tk:2\tclock",
                "info\t42617365\twindow\tvolume",
            ],
        ),
    ] {
        let root = Root::with_legacy_file();
        let store = LayerStore::open_at_model(root.path(), model).unwrap();
        store.persist().unwrap();
        let text = root.conf();
        assert!(!text.contains("info2"), "{}: {text}", model.id);
        assert_eq!(rows(&text, "info"), expected, "{}: {text}", model.id);
        // The rewritten file reads back the same way.
        let again = LayerStore::open_at_model(root.path(), model).unwrap();
        assert_eq!(
            again.info_source("Base", &Trigger::KeyPress(2)),
            Some(InfoSource::Clock)
        );
        assert_eq!(
            again.info_source("Base", &Trigger::Window),
            (model.id == NEO.id).then_some(InfoSource::Volume)
        );
    }
}

#[test]
fn a_neo_window_still_needs_its_own_entry_before_it_shows_information() {
    let root = Root::empty();
    let mut store = LayerStore::open_at_model(root.path(), &NEO).unwrap();
    assert_eq!(store.binding("Base", &Trigger::Window), None);
    let error = store
        .set_info("Base", &Trigger::Window, Some(InfoSource::Clock))
        .expect_err("the window has no entry");
    assert_eq!(error.to_string(), "no binding for this control");
    assert_eq!(store.info_source("Base", &Trigger::Window), None);
}
