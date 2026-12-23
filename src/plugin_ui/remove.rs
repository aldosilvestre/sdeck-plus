//! Removing an installed plugin from its sidebar item (odd/tasks/plugin-remove.md S3, S7, S8).
//! Every plugin item, enabled or not, has a quiet trash icon button in the error colour in the
//! control row of its opened body, right after the Details button (odd/tasks/plugin-sidebar-style.md
//! S3, S6, S9.4, L23; `plugin_ui::preface` lays it out); the plugin's header row has none. It asks
//! first, naming the plugin folder, the config folder when there is one and the bindings that go with it
//! on every model; only the confirmation removes anything. Then, holding the add/remove slot that
//! every model's session shares (no install, replace or second removal meanwhile, from any
//! session), every model's stores are checked before anything changes, the bindings are removed
//! and saved, and only after every save succeeded are the plugin folder and its config folder
//! deleted, on a worker thread. Afterwards every session rescans its plugins. The sessions'
//! side is a [`Remover`] (`feature_runtime`).

use super::{HubState, PluginHub, SlotWork};
use gtk::{glib, prelude::*, Button, ResponseType};
use sdeck_plus::layers::PluginBindingCounts;
use sdeck_plus::plugins::{plugin_config_folder, PluginManifest, RemoveError, Removed};
use std::{
    path::{Path, PathBuf},
    rc::{Rc, Weak},
    sync::mpsc,
    time::Duration,
};

/// The first tooltip line of each plugin item's Remove button.
pub(crate) const REMOVE: &str = "Remove plugin\u{2026}";

/// How long the removal waits for one session's save before it keeps the plugin.
const SAVE_WAIT: Duration = Duration::from_secs(60);
/// How often the window looks for the worker's outcome.
const POLL: Duration = Duration::from_millis(40);

/// What one model lost.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ModelBindings {
    /// The model's name, as the messages show it.
    pub(crate) model: &'static str,
    pub(crate) counts: PluginBindingCounts,
}

/// Saves still running on live sessions' layer workers, by model name; each answers once.
pub(crate) type Saving = Vec<(&'static str, mpsc::Receiver<Result<(), String>>)>;

/// The bindings are out of every model: saved, or being saved (`saving`).
pub(crate) struct BindingsRemoved {
    /// Only models that lost something.
    pub(crate) removed: Vec<ModelBindings>,
    pub(crate) saving: Saving,
}

/// Why the bindings were not removed.
#[derive(Debug)]
pub(crate) enum BindingsError {
    /// A model's stores cannot be changed (or read): nothing was changed anywhere.
    Refused { model: &'static str, error: String },
    /// Changing `model` failed; `removed` had already been removed and saved.
    Failed {
        model: &'static str,
        error: String,
        removed: Vec<ModelBindings>,
    },
}

/// The app's side of a removal: every model, its sessions and stores.
pub(crate) trait Remover {
    /// The bindings of plugin `id` on every model, summed. Reads only; refused when a model's
    /// stores cannot be read or changed.
    fn count(&self, id: &str) -> Result<PluginBindingCounts, BindingsError>;
    /// The app's config folder: plugin config folders are `<it>/plugins/<id>`.
    fn config_dir(&self) -> Result<PathBuf, String>;
    /// Checks every model, then removes the bindings of `id` everywhere: models without a
    /// session are saved now; live sessions are changed in memory and saved by their layer
    /// worker (`saving`).
    fn remove_bindings(&self, id: &str) -> Result<BindingsRemoved, BindingsError>;
    /// After a removal ran: every session rereads its plugins and forgets `id`'s values.
    fn finished(&self, id: &str);
    /// Shows an outcome; `true` for a failure.
    fn report(&self, message: &str, failed: bool);
}

/// Where a session removes plugins.
#[derive(Clone)]
pub(crate) struct Host(Rc<dyn Remover>);

impl Host {
    pub(crate) fn new(remover: Rc<dyn Remover>) -> Self {
        Self(remover)
    }
}

impl PluginHub {
    /// The app side of removals; the sidebar offers Remove only once it has one. Items built
    /// before it was set are built again (`PluginHub::attached`).
    pub(crate) fn set_removal_host(&self, host: Host) {
        *self.0.removal_host.borrow_mut() = Some(host);
        self.attached();
    }

    pub(crate) fn removal_host(&self) -> Option<Host> {
        self.0.removal_host.borrow().clone()
    }

    /// Test hook: the next removal's worker holds the slot, before it waits for the saves, until
    /// the returned sender sends or is dropped.
    #[cfg(test)]
    pub(crate) fn hold_next_removal(&self) -> mpsc::Sender<()> {
        let (release, gate) = mpsc::channel();
        *self.0.removal_gate.borrow_mut() = Some(gate);
        release
    }

    /// Test hook: the next removal's worker panics while it holds the slot, before it waits for
    /// the saves or deletes anything.
    #[cfg(test)]
    pub(crate) fn panic_next_removal(&self) {
        self.0.removal_panics.set(true);
    }
}

/// "1 binding", "2 pages".
fn plural(count: usize, noun: &str) -> String {
    format!("{count} {noun}{}", if count == 1 { "" } else { "s" })
}

/// "a", "a and b", "a, b and c".
fn listed(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [only] => only.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// "2 bindings", "its steps in 1 multi action", both, or nothing.
fn binding_items(counts: &PluginBindingCounts) -> Vec<String> {
    let mut items = Vec::new();
    if counts.deleted > 0 {
        items.push(plural(counts.deleted, "binding"));
    }
    if counts.changed > 0 {
        items.push(format!(
            "its steps in {}",
            plural(counts.changed, "multi action")
        ));
    }
    items
}

/// The confirmation's body: the folders, then the bindings, then "This cannot be undone.".
fn confirmation_detail(
    folder: &Path,
    config_folder: Option<&Path>,
    counts: &PluginBindingCounts,
) -> String {
    let folders = match config_folder {
        Some(config) => format!(
            "Deletes its folder {} and its config folder {}.",
            folder.display(),
            config.display()
        ),
        None => format!("Deletes its folder {}.", folder.display()),
    };
    let pages = plural(counts.pages, "page");
    let bindings = match (counts.deleted, counts.changed) {
        (0, 0) => "No binding uses it.".to_owned(),
        (deleted, 0) => format!("Deletes {} on {pages}.", plural(deleted, "binding")),
        (0, changed) => format!(
            "Removes its steps from {} on {pages}.",
            plural(changed, "multi action")
        ),
        (deleted, changed) => format!(
            "Deletes {} and removes its steps from {}, on {pages}.",
            plural(deleted, "binding"),
            plural(changed, "multi action")
        ),
    };
    format!("{folders} {bindings} This cannot be undone.")
}

/// The bindings of every model in `removed`, summed.
fn total(removed: &[ModelBindings]) -> PluginBindingCounts {
    let mut total = PluginBindingCounts::default();
    for model in removed {
        total += model.counts;
    }
    total
}

/// " <lead>: 2 bindings (Stream Deck +, Stream Deck Classic)." or "" when nothing was removed.
fn already_removed(lead: &str, removed: &[ModelBindings]) -> String {
    let items = binding_items(&total(removed));
    if items.is_empty() {
        return String::new();
    }
    let models: Vec<&str> = removed.iter().map(|model| model.model).collect();
    format!(" {lead}: {} ({}).", listed(&items), models.join(", "))
}

/// "Removed “Demo”: its folder, its config folder and 2 bindings."
fn removed_message(name: &str, done: &Removed, removed: &[ModelBindings]) -> String {
    let mut items = vec!["its folder".to_owned()];
    if done.config_folder.is_some() {
        items.push("its config folder".to_owned());
    }
    items.extend(binding_items(&total(removed)));
    format!("Removed \u{201c}{name}\u{201d}: {}.", listed(&items))
}

/// Why the bindings were not removed, and what already was.
fn bindings_message(name: &str, error: &BindingsError) -> String {
    match error {
        BindingsError::Refused { model, error } => format!(
            "Could not remove \u{201c}{name}\u{201d}: the {model} configuration cannot be changed: {}. Nothing was removed.",
            error.trim_end_matches('.')
        ),
        BindingsError::Failed {
            model,
            error,
            removed,
        } => {
            let done = match already_removed("Already removed", removed) {
                none if none.is_empty() => " Nothing was removed.".to_owned(),
                some => format!("{some} Its folder and config folder were kept."),
            };
            format!(
                "Could not remove \u{201c}{name}\u{201d}: saving the {model} configuration failed: {}.{done}",
                error.trim_end_matches('.')
            )
        }
    }
}

/// The quiet trash icon button (the profile rows' icon, in the error colour, a 28px hit box) for
/// a plugin item's control row, after Details; `None` while no session can remove plugins.
pub(crate) fn button(hub: &PluginHub, manifest: &PluginManifest) -> Option<Button> {
    hub.removal_host()?;
    let remove = super::tool_button(
        "user-trash-symbolic",
        &format!(
            "{REMOVE}\nDeletes this plugin, its config folder and every binding that uses it, on every Stream Deck. You confirm first."
        ),
        &format!("Remove plugin {}", manifest.name),
    );
    remove.add_css_class("destructive-action");
    let (hub, id) = (hub.clone(), manifest.id.clone());
    remove.connect_clicked(move |button| confirm(&hub, button, &id));
    Some(remove)
}

/// The plugin's config folder when something is there (a symbolic link counts; it is never
/// followed).
pub(crate) fn existing_config_folder(host: &Host, id: &str) -> Option<PathBuf> {
    let folder = plugin_config_folder(&host.0.config_dir().ok()?, id);
    std::fs::symlink_metadata(&folder).ok().map(|_| folder)
}

/// Opens the single confirmation for plugin `id`; nothing changes until the user confirms.
pub(crate) fn confirm(hub: &PluginHub, anchor: &Button, id: &str) {
    let (Some(host), Some(root)) = (hub.removal_host(), hub.root()) else {
        return;
    };
    let Some((manifest, _)) = hub.manifest(id) else {
        return;
    };
    let counts = match host.0.count(id) {
        Ok(counts) => counts,
        Err(error) => {
            host.0
                .report(&bindings_message(&manifest.name, &error), true);
            return;
        }
    };
    let detail = confirmation_detail(
        &root.join(id),
        existing_config_folder(&host, id).as_deref(),
        &counts,
    );
    close_confirmation(&hub.0);
    let parent = anchor.root().and_downcast::<gtk::Window>();
    let dialog = crate::ui::destructive_confirmation(
        parent.as_ref(),
        &format!("Remove \u{201c}{}\u{201d}?", manifest.name),
        &detail,
        "Remove",
    );
    dialog.set_default_size(440, -1);
    let weak: Weak<HubState> = Rc::downgrade(&hub.0);
    let id = id.to_owned();
    dialog.connect_response(move |dialog, response| {
        if let Some(state) = weak.upgrade() {
            let current = state.removal_confirmation.borrow().as_ref() == Some(dialog);
            if current {
                state.removal_confirmation.borrow_mut().take();
                if response == ResponseType::Accept {
                    remove(&PluginHub(state), &id);
                }
            }
        }
        dialog.destroy();
    });
    let weak: Weak<HubState> = Rc::downgrade(&hub.0);
    dialog.connect_close_request(move |dialog| {
        if let Some(state) = weak.upgrade() {
            if state.removal_confirmation.borrow().as_ref() == Some(dialog) {
                state.removal_confirmation.borrow_mut().take();
            }
        }
        glib::Propagation::Proceed
    });
    hub.0.removal_confirmation.replace(Some(dialog.clone()));
    dialog.present();
}

/// Destroys the open confirmation, if any.
pub(super) fn close_confirmation(state: &HubState) {
    let open = state.removal_confirmation.borrow_mut().take();
    if let Some(dialog) = open {
        dialog.destroy();
    }
}

/// What the worker ended with.
enum Outcome {
    /// A live session's save failed or did not finish: the plugin's files were kept.
    NotSaved {
        model: &'static str,
        error: String,
    },
    Files(Result<Removed, RemoveError>),
}

/// The user confirmed: takes the add/remove slot, removes the bindings everywhere (every model
/// is checked first), then deletes the plugin's files on a worker once every save succeeded.
fn remove(hub: &PluginHub, id: &str) {
    let Some(host) = hub.removal_host() else {
        return;
    };
    let Some((manifest, _)) = hub.manifest(id) else {
        host.0.report(
            &format!("Plugin \u{201c}{id}\u{201d} is no longer installed. Nothing was removed."),
            true,
        );
        return;
    };
    let name = manifest.name;
    let refuse = |reason: &str| {
        host.0.report(
            &format!("Could not remove \u{201c}{name}\u{201d}: {reason} Nothing was removed."),
            true,
        );
    };
    let Ok(guard) = hub.try_begin(SlotWork::Removal) else {
        refuse("another plugin is being added or removed. Wait for it to finish.");
        return;
    };
    let Some(root) = hub.root() else {
        refuse("the plugins folder is unknown.");
        return;
    };
    let config_dir = match host.0.config_dir() {
        Ok(dir) => dir,
        Err(error) => {
            refuse(&error);
            return;
        }
    };
    let BindingsRemoved { removed, saving } = match host.0.remove_bindings(id) {
        Ok(done) => done,
        Err(error) => {
            if matches!(error, BindingsError::Failed { .. }) {
                host.0.finished(id);
            }
            host.0.report(&bindings_message(&name, &error), true);
            return;
        }
    };
    let (sender, receiver) = mpsc::channel();
    let worker_id = id.to_owned();
    #[cfg(test)]
    let gate = hub.0.removal_gate.borrow_mut().take();
    #[cfg(test)]
    let panics = hub.0.removal_panics.take();
    let worker = std::thread::Builder::new()
        .name("plugin-remove".into())
        .spawn(move || {
            #[cfg(test)]
            if let Some(gate) = gate {
                let _ = gate.recv();
            }
            #[cfg(test)]
            if panics {
                panic!("injected removal worker panic");
            }
            let outcome = delete_after_saves(&worker_id, &root, &config_dir, saving);
            // Released before the report goes out, so the next request is not refused.
            drop(guard);
            let _ = sender.send(outcome);
        });
    let mut worker = match worker {
        Ok(worker) => Some(worker),
        Err(error) => {
            host.0.finished(id);
            host.0.report(
                &format!(
                    "Could not remove \u{201c}{name}\u{201d}: the removal could not start ({error}).{} Its folder and config folder were kept.",
                    already_removed("Already removed", &removed)
                ),
                true,
            );
            return;
        }
    };
    let id = id.to_owned();
    glib::timeout_add_local(POLL, move || {
        let (outcome, not_saved) = match receiver.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return glib::ControlFlow::Continue,
            Ok((outcome, not_saved)) => (Some(outcome), not_saved),
            Err(mpsc::TryRecvError::Disconnected) => (None, Vec::new()),
        };
        if let Some(worker) = worker.take() {
            // It has reported (or ended), so this returns at once.
            let _ = worker.join();
        }
        host.0.finished(&id);
        // What could not be saved is not counted as removed: it is back.
        let removed: Vec<_> = removed
            .iter()
            .filter(|model| !not_saved.contains(&model.model))
            .cloned()
            .collect();
        let (message, failed) = finished_message(&name, outcome, &removed);
        host.0.report(&message, failed);
        glib::ControlFlow::Break
    });
}

/// The worker: waits for every live session's save, then deletes the plugin's files. With the
/// outcome come the models whose save failed: their bindings are put back.
fn delete_after_saves(
    id: &str,
    root: &Path,
    config_dir: &Path,
    saving: Saving,
) -> (Outcome, Vec<&'static str>) {
    let mut first = None;
    let mut not_saved = Vec::new();
    for (model, saved) in saving {
        let error = match saved.recv_timeout(SAVE_WAIT) {
            Ok(Ok(())) => continue,
            Ok(Err(error)) => {
                not_saved.push(model);
                error
            }
            // Not answered yet, so what becomes of it is not known.
            Err(mpsc::RecvTimeoutError::Timeout) => "the save did not finish in time".to_owned(),
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                not_saved.push(model);
                "the save was not made".to_owned()
            }
        };
        first.get_or_insert((model, error));
    }
    let outcome = match first {
        Some((model, error)) => Outcome::NotSaved { model, error },
        None => Outcome::Files(sdeck_plus::plugins::remove(id, root, config_dir)),
    };
    (outcome, not_saved)
}

/// The status line after the worker ended (`None`: it stopped without a word).
fn finished_message(
    name: &str,
    outcome: Option<Outcome>,
    removed: &[ModelBindings],
) -> (String, bool) {
    match outcome {
        Some(Outcome::Files(Ok(done))) => (removed_message(name, &done, removed), false),
        Some(Outcome::Files(Err(error))) => (
            format!(
                "Could not delete the files of \u{201c}{name}\u{201d}: {error}.{}",
                already_removed("Its bindings were removed before that", removed)
            ),
            true,
        ),
        Some(Outcome::NotSaved { model, error }) => (
            bindings_message(
                name,
                &BindingsError::Failed {
                    model,
                    error,
                    removed: removed.to_vec(),
                },
            ),
            true,
        ),
        None => (
            format!(
                "The removal of \u{201c}{name}\u{201d} stopped unexpectedly.{} Check the plugins folder before trying again.",
                already_removed("Already removed", removed)
            ),
            true,
        ),
    }
}

#[cfg(test)]
mod tests;
