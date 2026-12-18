//! Failures injected between the steps of [`remove_with`]: each error says what was already
//! done, and nothing after the failed step happens. The public flow is covered by
//! `tests/plugin_remove_tests.rs`.

use super::*;
use crate::plugins::PluginRegistry;
use std::fs;
use std::os::unix::fs::PermissionsExt;

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("sdeck-remove-unit-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn plugins(&self) -> PathBuf {
        self.0.join("plugins")
    }

    fn config(&self) -> PathBuf {
        self.0.join("config")
    }

    /// Installs plugin `hello` with a config folder holding a token.
    fn install(&self, enabled: bool) -> PathBuf {
        let dir = self.plugins().join("hello");
        fs::create_dir_all(&dir).unwrap();
        let manifest = serde_json::json!({
            "id": "hello", "version": "1.0.0", "protocol_version": 1, "name": "Fixture",
            "executable": "run",
            "actions": [{"id": "go", "name": "Go", "controls": ["key"]}]
        });
        fs::write(dir.join("manifest.json"), manifest.to_string()).unwrap();
        fs::write(dir.join("run"), "#!/bin/sh\nexit 0\n").unwrap();
        fs::set_permissions(dir.join("run"), fs::Permissions::from_mode(0o755)).unwrap();
        if enabled {
            PluginRegistry::open(self.plugins())
                .set_enabled("hello", true)
                .unwrap();
        }
        let config = plugin_config_folder(&self.config(), "hello");
        fs::create_dir_all(&config).unwrap();
        fs::write(config.join("token"), "secret").unwrap();
        config
    }

    fn hidden(&self) -> Vec<PathBuf> {
        fs::read_dir(self.plugins())
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.file_name().unwrap().to_string_lossy().starts_with('.'))
            .collect()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn fail_at(wanted: Step) -> impl Fn(Step) -> io::Result<()> {
    move |step| {
        if step == wanted {
            Err(io::Error::other("forced failure"))
        } else {
            Ok(())
        }
    }
}

fn io_message(error: RemoveError) -> String {
    let RemoveError::Io(message) = &error else {
        panic!("{error:?}")
    };
    assert_eq!(
        error.to_string(),
        format!("cannot remove the plugin: {message}")
    );
    message.clone()
}

#[test]
fn the_steps_run_in_order_disable_move_delete_then_config() {
    let scratch = Scratch::new();
    scratch.install(true);
    let seen = std::cell::RefCell::new(Vec::new());
    let folder = scratch.plugins().join("hello");
    let config = plugin_config_folder(&scratch.config(), "hello");
    remove_with("hello", &scratch.plugins(), &scratch.config(), &|step| {
        let registry = PluginRegistry::open(scratch.plugins());
        assert!(!registry.is_enabled("hello"), "disabled before {step:?}");
        match step {
            Step::Disabled => assert!(folder.join("manifest.json").is_file()),
            Step::MovedAside => {
                assert!(!folder.exists());
                assert_eq!(scratch.hidden().len(), 1);
                assert!(registry.plugin("hello").is_none());
            }
            Step::FolderDeleted => {
                assert!(scratch.hidden().is_empty());
                assert!(config.join("token").is_file());
            }
        }
        seen.borrow_mut().push(step);
        Ok(())
    })
    .unwrap();
    assert_eq!(
        seen.into_inner(),
        [Step::Disabled, Step::MovedAside, Step::FolderDeleted]
    );
    assert!(!config.exists());
}

#[test]
fn a_failure_after_disabling_keeps_both_folders_and_says_it_was_disabled() {
    let scratch = Scratch::new();
    let config = scratch.install(true);
    let error = remove_with(
        "hello",
        &scratch.plugins(),
        &scratch.config(),
        &fail_at(Step::Disabled),
    )
    .unwrap_err();
    let message = io_message(error);
    assert!(message.contains("forced failure"), "{message}");
    assert!(message.contains("the plugin was disabled"), "{message}");
    assert!(!message.contains("deleted"), "{message}");
    let registry = PluginRegistry::open(scratch.plugins());
    assert!(registry.plugin("hello").is_some());
    assert!(!registry.is_enabled("hello"), "it stays disabled");
    assert!(scratch.hidden().is_empty());
    assert_eq!(fs::read(config.join("token")).unwrap(), b"secret");
}

#[test]
fn a_failure_before_any_change_says_nothing_was_removed() {
    let scratch = Scratch::new();
    let config = scratch.install(false);
    let message = io_message(
        remove_with(
            "hello",
            &scratch.plugins(),
            &scratch.config(),
            &fail_at(Step::Disabled),
        )
        .unwrap_err(),
    );
    assert!(message.contains("nothing was removed"), "{message}");
    assert!(PluginRegistry::open(scratch.plugins())
        .plugin("hello")
        .is_some());
    assert!(config.join("token").is_file());
}

#[test]
fn a_failure_after_moving_aside_names_the_hidden_folder_and_keeps_the_config() {
    let scratch = Scratch::new();
    let config = scratch.install(true);
    let message = io_message(
        remove_with(
            "hello",
            &scratch.plugins(),
            &scratch.config(),
            &fail_at(Step::MovedAside),
        )
        .unwrap_err(),
    );
    let hidden = scratch.hidden();
    assert_eq!(hidden.len(), 1, "{hidden:?}");
    let name = hidden[0]
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    assert!(name.starts_with(".hello.old-"), "{name}");
    assert!(message.contains("the plugin was disabled"), "{message}");
    assert!(
        message.contains(&hidden[0].display().to_string()),
        "{message}"
    );
    assert!(hidden[0].join("manifest.json").is_file());
    let registry = PluginRegistry::open(scratch.plugins());
    assert!(
        registry.plugin("hello").is_none(),
        "a hidden folder is ignored"
    );
    assert!(registry.problems().is_empty());
    assert_eq!(fs::read(config.join("token")).unwrap(), b"secret");
}

#[test]
fn a_failure_before_the_config_folder_says_the_plugin_folder_was_deleted() {
    let scratch = Scratch::new();
    let config = scratch.install(true);
    let message = io_message(
        remove_with(
            "hello",
            &scratch.plugins(),
            &scratch.config(),
            &fail_at(Step::FolderDeleted),
        )
        .unwrap_err(),
    );
    assert!(message.contains("forced failure"), "{message}");
    assert!(message.contains("the plugin was disabled"), "{message}");
    assert!(message.contains("its folder was deleted"), "{message}");
    assert!(message.contains(&config.display().to_string()), "{message}");
    assert!(!message.contains("secret"), "{message}");
    assert!(!scratch.plugins().join("hello").exists());
    assert!(scratch.hidden().is_empty());
    assert_eq!(fs::read(config.join("token")).unwrap(), b"secret");
}
