//! Removing an installed plugin: its folder under the plugins root and its config folder
//! (odd/tasks/plugin-remove.md S5, S6). Headless, no GTK; the bindings that use the plugin are
//! removed by the caller first ([`crate::layers::LayerStore::remove_plugin_bindings`]).

use super::install::unused_name;
use super::{valid_id, PluginError, PluginRegistry};
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// What [`remove`] removed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Removed {
    pub id: String,
    /// The deleted plugin folder, `<plugins root>/<id>`.
    pub folder: PathBuf,
    /// The plugin was enabled and has been dropped from the enabled list.
    pub disabled: bool,
    /// The deleted config folder ([`plugin_config_folder`]), or `None` when there was none. A
    /// symbolic link there is removed as a link; what it points to is kept.
    pub config_folder: Option<PathBuf>,
}

/// Why [`remove`] stopped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RemoveError {
    /// The id is not a plugin id: nothing was touched.
    InvalidId(String),
    /// `<plugins root>/<id>` does not exist: nothing was touched.
    NotInstalled(String),
    /// `<plugins root>/<id>` is a symbolic link or not a folder; it is never followed and
    /// nothing was touched.
    NotAFolder(PathBuf),
    /// `plugins.json` is invalid: nothing was touched.
    InvalidState(String),
    /// A filesystem step failed; the message says what had already been done.
    Io(String),
}

impl fmt::Display for RemoveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidId(message) => write!(f, "{message}; nothing was removed"),
            Self::NotInstalled(id) => write!(f, "plugin `{id}` is not installed"),
            Self::NotAFolder(path) => write!(
                f,
                "{} is not a plain folder (a symbolic link is never followed); nothing was removed",
                path.display()
            ),
            Self::InvalidState(message) => {
                write!(f, "invalid plugin state: {message}; nothing was removed")
            }
            Self::Io(message) => write!(f, "cannot remove the plugin: {message}"),
        }
    }
}

impl std::error::Error for RemoveError {}

/// The config folder of plugin `id`, `<config dir>/plugins/<id>`, where `config_dir` is the app's
/// config folder: `$XDG_CONFIG_HOME/sdeck-plus`, else `$HOME/.config/sdeck-plus`
/// ([`crate::virtual_deck::settings::config_dir`]).
pub fn plugin_config_folder(config_dir: &Path, id: &str) -> PathBuf {
    config_dir.join("plugins").join(id)
}

/// A point of [`remove_with`] where tests inject a failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Step {
    /// The plugin is out of the enabled list; its folder is still in place.
    Disabled,
    /// The folder has been renamed to its hidden sibling and is not deleted yet.
    MovedAside,
    /// The plugin folder is deleted; the config folder is not.
    FolderDeleted,
}

/// Removes the installed plugin `id` from `plugins_root` (normally
/// `<data dir>/sdeck-plus/plugins`) and its config folder from `config_dir` (see
/// [`plugin_config_folder`]).
///
/// In order: the id must pass [`valid_id`] (every id the registry lists does) and
/// `<plugins_root>/<id>` must be a plain folder, never a symbolic link; an invalid `plugins.json`
/// refuses before anything changes. Then the plugin is dropped from the enabled list (an atomic
/// write, [`PluginRegistry::set_enabled`]), its folder is renamed to a hidden `.<id>.old-*`
/// sibling the registry ignores and deleted, and finally the config folder is deleted when it
/// exists (a symbolic link there is removed, never followed; its contents are never read). A
/// failure stops at that step, and the error says what was already done. A later install starts
/// disabled. Synchronous: call it from a worker thread.
///
/// # Errors
/// See [`RemoveError`].
pub fn remove(id: &str, plugins_root: &Path, config_dir: &Path) -> Result<Removed, RemoveError> {
    remove_with(id, plugins_root, config_dir, &|_| Ok(()))
}

pub(super) fn remove_with(
    id: &str,
    plugins_root: &Path,
    config_dir: &Path,
    inject: &dyn Fn(Step) -> io::Result<()>,
) -> Result<Removed, RemoveError> {
    // A manifest id must match its folder name, so every listed id passes this check; so do the
    // folders of plugins whose manifest is broken. Such an id is never `.`, `..`, absolute or
    // nested: the folder is always a direct child of the plugins root.
    valid_id(id).map_err(RemoveError::InvalidId)?;
    let folder = plugins_root.join(id);
    match fs::symlink_metadata(&folder) {
        Ok(meta) if meta.file_type().is_dir() => {}
        Ok(_) => return Err(RemoveError::NotAFolder(folder)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Err(RemoveError::NotInstalled(id.to_owned()))
        }
        Err(error) => {
            return Err(RemoveError::Io(format!(
                "cannot read {}: {error}; nothing was removed",
                folder.display()
            )))
        }
    }
    let mut registry = PluginRegistry::open(plugins_root);
    if let Some(error) = registry.state_error() {
        return Err(RemoveError::InvalidState(state_message(error)));
    }
    let mut done = Done::default();
    // Disabled first, so no new request runs the plugin while its files go away.
    if registry.is_enabled(id) {
        registry.set_enabled(id, false).map_err(|error| {
            RemoveError::Io(format!(
                "cannot disable the plugin: {}; nothing was removed",
                state_message(&error)
            ))
        })?;
        done.disabled = true;
    }
    let hidden = unused_name(plugins_root, id, "old");
    inject(Step::Disabled)
        .and_then(|()| fs::rename(&folder, &hidden))
        .map_err(|error| done.failed("cannot move the plugin folder aside", &error))?;
    done.moved = Some(hidden.clone());
    // `remove_dir_all` removes a symbolic link inside the folder as a link, never its target.
    inject(Step::MovedAside)
        .and_then(|()| fs::remove_dir_all(&hidden))
        .map_err(|error| done.failed("cannot delete the plugin folder", &error))?;
    done.deleted = true;
    let config = plugin_config_folder(config_dir, id);
    let config_folder = inject(Step::FolderDeleted)
        .and_then(|()| remove_config(&config))
        .map_err(|error| {
            done.failed(
                &format!("cannot delete the config folder {}", config.display()),
                &error,
            )
        })?;
    Ok(Removed {
        id: id.to_owned(),
        folder,
        disabled: done.disabled,
        config_folder,
    })
}

/// Deletes the config folder at `path` and returns it, or `None` when nothing is there. A
/// symbolic link (or any other entry that is not a folder) is removed itself, never followed.
fn remove_config(path: &Path) -> io::Result<Option<PathBuf>> {
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
        Ok(meta) if meta.file_type().is_dir() => {
            fs::remove_dir_all(path).map(|()| Some(path.into()))
        }
        Ok(_) => fs::remove_file(path).map(|()| Some(path.into())),
    }
}

/// The message of a `plugins.json` error, without repeating "invalid plugin state".
fn state_message(error: &PluginError) -> String {
    match error {
        PluginError::InvalidState(message) => message.clone(),
        other => other.to_string(),
    }
}

/// The steps of [`remove_with`] that are already done, for a later failure's message.
#[derive(Default)]
struct Done {
    disabled: bool,
    moved: Option<PathBuf>,
    deleted: bool,
}

impl Done {
    fn failed(&self, what: &str, error: &io::Error) -> RemoveError {
        let mut parts = Vec::new();
        if self.disabled {
            parts.push("the plugin was disabled".to_owned());
        }
        if self.deleted {
            parts.push("its folder was deleted".to_owned());
        } else if let Some(hidden) = &self.moved {
            parts.push(format!(
                "its folder was moved to {}, which the app ignores",
                hidden.display()
            ));
        }
        let done = if parts.is_empty() {
            "nothing was removed".to_owned()
        } else {
            format!("already done: {}", parts.join(" and "))
        };
        RemoveError::Io(format!("{what}: {error}; {done}"))
    }
}

#[cfg(test)]
mod tests;
