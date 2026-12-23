//! The startup dialog says which file could not be used: `touchscreen.json` for a touchscreen
//! failure (a damaged file, or one written by a newer sdeck-plus), `layers.conf` for a layer
//! failure. No GTK: the dialog text is a pure function of what `open_session` reports.
use super::*;
use feature_runtime::{open_session, OpenError, SessionRoots};
use sdeck_plus::device_model::PLUS;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

/// A scratch base directory that is removed when the test ends.
struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let base = std::env::temp_dir().join(format!(
            "sdeck-open-failure-{}-{}-{tag}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        Self(base)
    }

    fn roots(&self) -> SessionRoots {
        SessionRoots {
            data_dir: self.0.join("data/sdeck-plus"),
            preference: self.0.join("config/sdeck-plus/device.json"),
        }
    }

    /// The Stream Deck + root, with `name` written in it.
    fn write(&self, name: &str, text: &str) -> PathBuf {
        let root = self.roots().root_for(&PLUS);
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join(name);
        std::fs::write(&path, text).unwrap();
        path
    }

    fn root(&self) -> PathBuf {
        self.roots().root_for(&PLUS)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn failure(scratch: &Scratch) -> OpenError {
    open_session(&PLUS, &scratch.roots())
        .err()
        .expect("the stores cannot be opened")
}

const TOUCHSCREEN_LABEL: &str = "Touchscreen configuration unavailable. Writes are disabled.";
const LAYERS_LABEL: &str = "Configuration unavailable. Writes are disabled.";

#[test]
fn a_damaged_touchscreen_file_is_named_not_layers_conf() {
    let scratch = Scratch::new("damaged");
    let text = r#"{"version":2,"profiles":[{"name":"Base"}]}"#;
    let path = scratch.write("touchscreen.json", text);
    let error = failure(&scratch);
    assert!(matches!(error, OpenError::Layers(_)), "{error:?}");
    let detail = error.to_string();
    assert!(
        detail.starts_with("Invalid touchscreen configuration: missing field `selected`"),
        "{detail}"
    );
    let (label, message) = open_failure_dialog(&error);
    assert_eq!(label, TOUCHSCREEN_LABEL);
    assert_eq!(
        message,
        format!("Could not open the touchscreen configuration: {detail}. Check permissions and repair touchscreen.json in the app data directory (or update sdeck-plus if it was written by a newer version), then restart. No fallback will be saved.")
    );
    assert!(!message.contains("layers.conf"), "{message}");
    // Nothing was replaced or created.
    assert_eq!(std::fs::read_to_string(path).unwrap(), text);
    assert!(!scratch.root().join("layers.conf").exists());
}

#[test]
fn a_file_from_a_newer_build_gets_a_clear_dialog_not_a_serde_error() {
    // A newer format this build cannot even deserialize strictly: the dialog says what to do
    // instead of quoting a serde error about a field.
    let scratch = Scratch::new("newer");
    let text = r#"{"version":5,"profiles":[{"name":"Base","selected":0,"pages":[{"owner":"@touchscreen:1","bindings":[{"trigger":"ztap:1","gesture":"swipe"}]}]}]}"#;
    let path = scratch.write("touchscreen.json", text);
    let error = failure(&scratch);
    assert!(matches!(error, OpenError::Layers(_)), "{error:?}");
    let detail = error.to_string();
    assert_eq!(
        detail,
        "touchscreen.json was written by a newer sdeck-plus (format version 5, this build reads up to 4); update sdeck-plus to open it. The file is left untouched and saving is disabled"
    );
    let (label, message) = open_failure_dialog(&error);
    assert_eq!(label, TOUCHSCREEN_LABEL);
    assert_eq!(
        message,
        format!("Could not open the touchscreen configuration: {detail}. Check permissions and repair touchscreen.json in the app data directory (or update sdeck-plus if it was written by a newer version), then restart. No fallback will be saved.")
    );
    assert!(!message.contains("layers.conf"), "{message}");
    assert!(!message.contains("unknown field"), "{message}");
    assert_eq!(std::fs::read_to_string(path).unwrap(), text);
    assert!(!scratch.root().join("layers.conf").exists());
}

#[test]
fn a_damaged_layers_file_keeps_the_layers_conf_wording() {
    let scratch = Scratch::new("layers");
    let path = scratch.write("layers.conf", "invalid original configuration");
    let error = failure(&scratch);
    assert!(matches!(error, OpenError::Layers(_)), "{error:?}");
    let detail = error.to_string();
    let (label, message) = open_failure_dialog(&error);
    assert_eq!(label, LAYERS_LABEL);
    assert_eq!(
        message,
        format!("Could not open layer configuration: {detail}. Check permissions and repair layers.conf in the app data directory, then restart. No fallback will be saved.")
    );
    assert!(!message.contains("touchscreen.json"), "{message}");
    assert_eq!(
        std::fs::read_to_string(path).unwrap(),
        "invalid original configuration"
    );
}

#[test]
fn when_both_files_fail_the_dialog_names_both() {
    let scratch = Scratch::new("both");
    scratch.write("layers.conf", "invalid original configuration");
    scratch.write("touchscreen.json", r#"{"version":9,"profiles":[]}"#);
    let error = failure(&scratch);
    let detail = error.to_string();
    assert!(
        detail.contains("using the default layer")
            && detail.contains("touchscreen.json was written by a newer sdeck-plus"),
        "{detail}"
    );
    let (label, message) = open_failure_dialog(&error);
    assert_eq!(label, LAYERS_LABEL);
    assert_eq!(
        message,
        format!("Could not open layer configuration: {detail}. Check permissions and repair layers.conf and touchscreen.json in the app data directory (or update sdeck-plus if touchscreen.json was written by a newer version), then restart. No fallback will be saved.")
    );
}

#[test]
fn a_touchscreen_page_initialization_failure_keeps_its_own_message() {
    let error = OpenError::Touchscreens(std::io::Error::other("disk full"));
    let (label, message) = open_failure_dialog(&error);
    assert_eq!(label, TOUCHSCREEN_LABEL);
    assert_eq!(
        message,
        "Could not initialize touchscreen pages: disk full. Original configurations have been retained; repair the app data directory and restart."
    );
}

#[test]
fn an_unreadable_data_directory_is_still_reported_as_the_layer_configuration() {
    let error = OpenError::Layers(std::io::Error::other("no data directory"));
    let (label, message) = open_failure_dialog(&error);
    assert_eq!(label, LAYERS_LABEL);
    assert_eq!(
        message,
        "Could not open layer configuration: no data directory. Check permissions and repair layers.conf in the app data directory, then restart. No fallback will be saved."
    );
}

#[cfg(target_os = "linux")]
#[test]
fn a_store_another_process_is_saving_is_said_to_be_saving_not_broken() {
    use std::os::fd::AsRawFd;
    let scratch = Scratch::new("saving");
    drop(open_session(&PLUS, &scratch.roots()).expect("a first start"));
    // Another writer holds the root, as a save of another copy of the app does.
    let held = std::fs::File::open(scratch.root()).unwrap();
    // SAFETY: `held` owns an open descriptor for the whole call; closing it releases the lock.
    assert_eq!(
        unsafe { libc::flock(held.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) },
        0
    );
    let error = failure(&scratch);
    assert!(matches!(error, OpenError::Layers(_)), "{error:?}");
    let detail = error.to_string();
    let (label, message) = open_failure_dialog(&error);
    assert_eq!(label, LAYERS_LABEL);
    assert_eq!(
        message,
        format!("Another process is saving the configuration, so it could not be opened: {detail}. Nothing needs repair: wait for it to finish or close the other copy of sdeck-plus, then restart. No fallback will be saved.")
    );
    assert!(!message.contains("layers.conf"), "{message}");
    // The same while the touch pages are being initialized.
    let error = OpenError::Touchscreens(std::io::Error::new(
        std::io::ErrorKind::TimedOut,
        detail.clone(),
    ));
    assert_eq!(open_failure_dialog(&error), (LAYERS_LABEL, message));
}

#[test]
fn a_touchscreen_file_with_information_only_bindings_from_this_build_opens() {
    // The file this build wrote while it still called itself version 2: it must open, and the
    // startup save writes it as version 4 with the same bindings.
    let scratch = Scratch::new("opens");
    let text = r#"{"version":2,"profiles":[{"name":"Base","selected":0,"pages":[{"owner":"@touchscreen:1","bindings":[{"trigger":"ztap:1","information":"clock"}]}]}]}"#;
    let path = scratch.write("touchscreen.json", text);
    let opened = open_session(&PLUS, &scratch.roots()).expect("the file opens");
    assert_eq!(
        opened
            .layers
            .info_source("@touchscreen:1", &sdeck_plus::layers::Trigger::ZoneTap(1)),
        Some(sdeck_plus::info::InfoSource::Clock)
    );
    let written: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let mut expected: serde_json::Value = serde_json::from_str(text).unwrap();
    expected["version"] = serde_json::json!(4);
    assert_eq!(written, expected);
}
