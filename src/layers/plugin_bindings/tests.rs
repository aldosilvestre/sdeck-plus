//! [`LayerStore::persist_existing`] keeps the journaled paired save where a root has both
//! `layers.conf` and `touchscreen.json` (odd/tasks/plugin-remove.md S4).
use super::*;
use crate::{
    local_artwork::ArtworkStore,
    organization::Organization,
    plugins::{PluginBinding, Settings},
};
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

/// A fresh scratch root under the system temp dir; deleted when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "sdeck-plugin-bindings-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn files(&self) -> [Vec<u8>; 2] {
        ["layers.conf", "touchscreen.json"].map(|name| fs::read(self.0.join(name)).unwrap())
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn plugin(id: &str) -> Action {
    Action::Feature(FeatureAction::Plugin(PluginBinding::new(
        id,
        "go",
        Settings::new(),
    )))
}

/// A Stream Deck + root with both files: plugin `gone` on key 1 and on touch section 1.
fn both_files(root: &Path) {
    let mut layers = LayerStore::open_at(root).unwrap();
    let organization = Organization::open_at(root, &layers).unwrap();
    let mut artwork =
        ArtworkStore::open_at_for_layer_model(root, Some(layers.active()), &PLUS).unwrap();
    layers
        .initialize_touchscreens(&organization, &mut artwork)
        .unwrap();
    layers
        .bind(DEFAULT_LAYER, Trigger::KeyPress(1), plugin("gone"))
        .unwrap();
    layers
        .bind(DEFAULT_LAYER, Trigger::ZoneTap(1), plugin("gone"))
        .unwrap();
    layers
        .bind(DEFAULT_LAYER, Trigger::KeyPress(2), plugin("other"))
        .unwrap();
    layers.persist().unwrap();
}

#[test]
fn an_interrupted_save_of_both_files_is_rolled_back_or_committed_as_a_pair() {
    for step in [1, 2] {
        let scratch = Scratch::new();
        both_files(&scratch.0);
        let previous = scratch.files();
        let mut layers = LayerStore::open_at(&scratch.0).unwrap();
        let removed = layers.remove_plugin_bindings("gone").unwrap();
        assert_eq!((removed.deleted, removed.pages), (2, 2));

        // Step 1: layers.conf is replaced, touchscreen.json not yet; step 2: both are.
        INTERRUPT_TOUCH_SAVE.with(|flag| flag.set(step));
        // Unwind skips the ordinary returned-error rollback, as process death does.
        assert!(std::panic::catch_unwind(|| layers.persist_existing()).is_err());
        INTERRUPT_TOUCH_SAVE.with(|flag| flag.set(0));

        let reopened = LayerStore::open_at(&scratch.0).unwrap();
        assert!(
            reopened.diagnostics().is_empty(),
            "{:?}",
            reopened.diagnostics()
        );
        let left = reopened.count_plugin_bindings("gone");
        if step == 1 {
            assert_eq!(scratch.files(), previous, "rolled back as a pair");
            assert_eq!(left.deleted, 2);
        } else {
            assert_ne!(scratch.files()[0], previous[0]);
            assert_ne!(scratch.files()[1], previous[1]);
            assert!(left.is_empty(), "committed as a pair");
        }
        assert_eq!(reopened.count_plugin_bindings("other").deleted, 1);
        for name in ["touchscreen.save-journal", "layers.conf.rollback"] {
            assert!(!scratch.0.join(name).exists(), "{name}");
        }
    }
}
