//! Strict, private record of the model the window showed last, shared by every model.
//!
//! The file sits next to `tray.json`. A missing file means the Stream Deck +;
//! a malformed or unknown original is never replaced, so saving reports the
//! same error as loading until the user repairs or removes the file.

use sdeck_plus::device_model::DeviceModel;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Preference {
    model: String,
}

pub(super) fn path() -> io::Result<PathBuf> {
    crate::tray_preference::path().map(|tray| tray.with_file_name("device.json"))
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

fn read(path: &Path) -> io::Result<&'static DeviceModel> {
    match fs::read(path) {
        Ok(contents) => {
            let preference = serde_json::from_slice::<Preference>(&contents)
                .map_err(|error| invalid(format!("invalid device preference: {error}")))?;
            DeviceModel::by_id_supported(&preference.model).ok_or_else(|| {
                invalid(format!(
                    "unknown device model {:?} in device preference",
                    preference.model
                ))
            })
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(DeviceModel::default_model()),
        Err(error) => Err(error),
    }
}

/// The model shown last in the file at `path`; the Stream Deck + when nothing
/// was saved.
///
/// # Errors
/// Reports an unreadable, malformed or unknown-model file.
pub(super) fn load_from(path: &Path) -> io::Result<&'static DeviceModel> {
    read(path)
}

/// Remember `model` as the one shown last, for the next start.
///
/// # Errors
/// Refuses to replace an unreadable, malformed or unknown-model original.
pub(super) fn save_to(path: &Path, model: &DeviceModel) -> io::Result<()> {
    // A repaired original is required first, including damage done after startup.
    read(path)?;
    write(
        path,
        &Preference {
            model: model.id.into(),
        },
    )
}

fn write(path: &Path, preference: &Preference) -> io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "missing config directory"))?;
    fs::create_dir_all(parent)?;
    let temporary = path.with_extension("json.tmp");
    // One left behind by a crash or a full disk is removed, never written through.
    match fs::remove_file(&temporary) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temporary)?;
    let result = (|| {
        serde_json::to_writer(&mut file, preference)?;
        file.write_all(b"\n")?;
        file.sync_all()?;
        fs::rename(&temporary, path)
    })();
    if result.is_err() {
        if let Err(error) = fs::remove_file(&temporary) {
            eprintln!("Could not remove temporary device preference: {error}");
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use sdeck_plus::device_model::{PLUS, PLUS_XL};
    use std::os::unix::fs::PermissionsExt;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(0);

    fn scratch() -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "sdeck-device-pref-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn missing_file_means_the_plus_and_save_round_trips_each_model() {
        let root = scratch();
        let path = root.join("sdeck-plus").join("device.json");
        assert_eq!(load_from(&path).unwrap().id, PLUS.id);
        save_to(&path, &PLUS_XL).unwrap();
        assert_eq!(load_from(&path).unwrap().id, PLUS_XL.id);
        assert_eq!(fs::read(&path).unwrap(), b"{\"model\":\"plus-xl\"}\n");
        save_to(&path, &PLUS).unwrap();
        assert_eq!(load_from(&path).unwrap().id, PLUS.id);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn saved_file_is_owner_only_and_leaves_no_temporary_file() {
        let root = scratch();
        let path = root.join("device.json");
        save_to(&path, &PLUS_XL).unwrap();
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let names: Vec<_> = fs::read_dir(&root)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, ["device.json"]);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn malformed_unknown_and_extended_originals_are_preserved_and_block_saving() {
        for original in [
            &b"{\"model\":"[..],
            b"{\"model\":\"plus-xxl\"}",
            b"{\"model\":\"plus\",\"extra\":1}",
            b"{}",
            b"[]",
        ] {
            let root = scratch();
            let path = root.join("device.json");
            fs::write(&path, original).unwrap();
            assert!(load_from(&path).is_err());
            assert!(save_to(&path, &PLUS_XL).is_err());
            assert_eq!(fs::read(&path).unwrap(), original);
            assert!(!root.join("device.json.tmp").exists());
            fs::remove_dir_all(root).unwrap();
        }
    }

    #[test]
    fn a_temporary_file_left_behind_does_not_block_the_save() {
        let root = scratch();
        let path = root.join("device.json");
        let temporary = root.join("device.json.tmp");
        save_to(&path, &PLUS_XL).unwrap();
        fs::write(&temporary, b"cut short").unwrap();
        save_to(&path, &PLUS).unwrap();
        assert_eq!(load_from(&path).unwrap().id, PLUS.id);
        assert!(!temporary.exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_save_that_fails_keeps_the_preference() {
        let root = scratch();
        let path = root.join("device.json");
        save_to(&path, &PLUS_XL).unwrap();
        fs::create_dir(root.join("device.json.tmp")).unwrap();
        assert!(save_to(&path, &PLUS).is_err());
        assert_eq!(load_from(&path).unwrap().id, PLUS_XL.id);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_file_sits_next_to_tray_json() {
        let tray = crate::tray_preference::path().unwrap();
        assert_eq!(path().unwrap(), tray.with_file_name("device.json"));
    }

    #[test]
    fn a_model_the_registry_does_not_know_is_an_unknown_preference_that_is_kept() {
        let dir = scratch();
        let file = dir.join("device.json");
        // The original Classic (PID 0x0060) is out of scope: no registry entry.
        let original = br#"{"model":"original-classic"}"#;
        fs::write(&file, original).unwrap();
        assert!(load_from(&file).is_err());
        assert!(save_to(&file, &PLUS).is_err());
        assert_eq!(fs::read(&file).unwrap(), original);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn every_supported_model_round_trips_including_the_neo_and_the_mini() {
        let ids: Vec<_> = DeviceModel::supported().map(|model| model.id).collect();
        assert!(ids.contains(&"neo") && ids.contains(&"mini"), "{ids:?}");
        for model in DeviceModel::supported() {
            let root = scratch();
            let path = root.join("device.json");
            fs::write(&path, format!("{{\"model\":\"{}\"}}", model.id)).unwrap();
            assert_eq!(load_from(&path).unwrap().id, model.id);
            save_to(&path, &PLUS_XL).unwrap();
            save_to(&path, model).unwrap();
            assert_eq!(
                fs::read(&path).unwrap(),
                format!("{{\"model\":\"{}\"}}\n", model.id).as_bytes()
            );
            assert_eq!(load_from(&path).unwrap(), model);
            fs::remove_dir_all(root).unwrap();
        }
    }
}
