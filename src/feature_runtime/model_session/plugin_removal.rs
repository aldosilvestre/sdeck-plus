//! The sessions' side of removing a plugin (odd/tasks/plugin-remove.md S7, S8), behind
//! `plugin_ui::remove::Remover`.
//!
//! Every model root counts: the Stream Deck + root and every `devices/<model>/` root of a model
//! the app knows (`DeviceModel::connectable`), whether or not its session is open. A model with
//! a session is checked and changed in memory through its runtime, like any bulk edit
//! (`FeatureRuntime::change_organization`), and saved by its own layer worker after any save
//! queued before, so no later save brings the bindings back. A model without a session is read
//! from its stored files only; when it has bindings of the plugin it is saved from them with
//! `LayerStore::persist_existing`: the journaled paired save of `layers.conf`, and of
//! `touchscreen.json` only where it already is (its content changes only when a touch page lost
//! a binding); a root with touch pages only (`touchscreen.json`, no `layers.conf`) gets its
//! `touchscreen.json` alone, never a new `layers.conf`. Its saved page stays selected and no
//! other store is opened, so nothing is created there. A root without stores is skipped. Every model is checked before any binding changes: one whose stores cannot be read
//! or saved refuses the whole removal.
//!
//! Every session's plugin sidebar takes the one add/remove slot of [`PluginSidebars`], so an
//! install, replace or removal started from one model's session refuses another from any
//! session.

use super::*;
use crate::plugin_ui::{
    remove::{BindingsError, BindingsRemoved, Host, ModelBindings, Remover},
    PluginHub, PluginSlot,
};
use sdeck_plus::layers::PluginBindingCounts;
use std::{cell::RefCell, path::Path, rc::Weak};

/// A save of a live session, answered once by its layer worker.
type Saved = mpsc::Receiver<Result<(), String>>;

fn refused(model: &DeviceModel, error: impl std::fmt::Display) -> BindingsError {
    BindingsError::Refused {
        model: model.name,
        error: error.to_string(),
    }
}

/// Whether `root` holds a model's stores. A model never used has none.
fn has_stores(root: &Path) -> bool {
    ["layers.conf", "touchscreen.json"]
        .iter()
        .any(|name| std::fs::symlink_metadata(root.join(name)).is_ok())
}

/// `model`'s stores at `root`, read without changing anything; refused when they could not be
/// saved (an unreadable layer configuration or an invalid touchscreen configuration).
fn read_stored(model: &'static DeviceModel, root: &Path) -> Result<LayerStore, BindingsError> {
    LayerStore::open_at_model(root, model)
        .and_then(crate::checked_layer_store)
        .map_err(|error| refused(model, error))
}

impl FeatureRuntime {
    /// Whether this session's bindings of plugin `id` can be removed now; changes nothing.
    fn check_plugin_removal(&self, id: &str) -> Result<PluginBindingCounts, String> {
        // What was typed counts, and goes to the disk before any plugin binding is removed.
        self.flush_autosave();
        if self.configuration_operation.get().is_some() || self.key_swap_pending.get() {
            return Err("wait for the current import, export or key swap to finish".into());
        }
        self.layers
            .borrow()
            .clone()
            .remove_plugin_bindings(id)
            .map_err(|error| error.to_string())
    }

    /// Removes every binding of plugin `id` in memory, refreshes the editor, preview and device
    /// and saves through the layer worker, which answers on the returned receiver; a save that
    /// fails puts them back. `None` when the session had none.
    pub(crate) fn remove_plugin_bindings(
        &self,
        id: &str,
    ) -> Result<Option<(PluginBindingCounts, Saved)>, String> {
        self.flush_autosave();
        let mut layers = self.layers.borrow().clone();
        let counts = layers
            .remove_plugin_bindings(id)
            .map_err(|error| error.to_string())?;
        if counts.is_empty() {
            return Ok(None);
        }
        // What each control held, to put it back if the save fails.
        let removed = self.layers.borrow().changed_controls(&layers);
        self.cancel_key_holds();
        *self.layers.borrow_mut() = layers;
        self.refresh_selection();
        self.sync_info_from(&self.layers.borrow());
        let (done, saved) = mpsc::channel();
        let store = self.layers.borrow().clone();
        // When the worker is gone `done` is dropped unanswered, and the removal stops there.
        self.save_removal(store, removed, done);
        Ok(Some((counts, saved)))
    }
}

/// What every session's plugin sidebar is wired to, handed to each session as its window is built:
/// the one add/remove slot, the removal side (the registry, which does not exist yet while the
/// first session is built) and the plugins folder. Everything is attached BEFORE the session's
/// Action library builds its plugin items, so they come out complete (the trash button of an
/// opened item's control row exists only with a removal host) and are built once; a host attached later
/// still rebuilds them (`PluginHub::set_removal_host`), so the order never matters.
#[derive(Clone)]
pub(crate) struct PluginSidebars {
    /// The plugins folder every session reads: `<data dir>/plugins`.
    root: PathBuf,
    /// The one plugin add/remove slot every session's plugin sidebar takes.
    slot: PluginSlot,
    /// The registry, once it exists; its sessions' removal hosts reach it through here.
    registry: Rc<RefCell<Weak<ModelSession>>>,
}

impl PluginSidebars {
    pub(crate) fn new(roots: &SessionRoots) -> Self {
        Self {
            root: roots.data_dir.join("plugins"),
            slot: PluginSlot::default(),
            registry: Rc::default(),
        }
    }

    /// Lets `hub`'s plugin sidebar remove plugins from every model, makes its installs, replaces
    /// and removals take the shared slot, and reads the plugins folder into it. A test window
    /// reads only a plugins folder its test put in its scratch roots; the app always reads it,
    /// there or not (the empty hint names it).
    pub(crate) fn attach(&self, hub: &PluginHub) {
        hub.share_slot(&self.slot);
        hub.set_removal_host(Host::new(Rc::new(Sessions(self.registry.clone()))));
        if cfg!(test) && !self.root.is_dir() {
            return;
        }
        hub.load(self.root.clone());
    }

    /// The registry exists: the removal hosts handed out so far reach it.
    pub(super) fn bind(&self, registry: &Rc<ModelSession>) {
        *self.registry.borrow_mut() = Rc::downgrade(registry);
    }
}

impl ModelSession {
    fn count_plugin_bindings(&self, id: &str) -> Result<PluginBindingCounts, BindingsError> {
        let mut total = PluginBindingCounts::default();
        for model in DeviceModel::connectable() {
            total += match self.session(model) {
                Some(session) => session.runtime.layers.borrow().count_plugin_bindings(id),
                None => {
                    let root = self.roots.root_for(model);
                    if !has_stores(&root) {
                        continue;
                    }
                    read_stored(model, &root)?.count_plugin_bindings(id)
                }
            };
        }
        Ok(total)
    }

    fn remove_plugin_bindings(&self, id: &str) -> Result<BindingsRemoved, BindingsError> {
        // Every model is checked before anything changes.
        let mut live = Vec::new();
        let mut stored = Vec::new();
        for model in DeviceModel::connectable() {
            if let Some(session) = self.session(model) {
                session
                    .runtime
                    .check_plugin_removal(id)
                    .map_err(|error| refused(model, error))?;
                live.push(session);
                continue;
            }
            let root = self.roots.root_for(model);
            if !has_stores(&root) {
                continue;
            }
            // Its stored files only: no session start (which selects Base and creates the
            // stores it lacks), so its saved page and every other file stay as they are.
            let mut layers = read_stored(model, &root)?;
            let counts = layers
                .remove_plugin_bindings(id)
                .map_err(|error| refused(model, error))?;
            if !counts.is_empty() {
                stored.push((model, layers, counts));
            }
        }
        let mut removed = Vec::new();
        for (model, layers, counts) in stored {
            if let Err(error) = layers.persist_existing() {
                return Err(BindingsError::Failed {
                    model: model.name,
                    error: error.to_string(),
                    removed,
                });
            }
            removed.push(ModelBindings {
                model: model.name,
                counts,
            });
        }
        let mut saving = Vec::new();
        for session in live {
            match session.runtime.remove_plugin_bindings(id) {
                Ok(Some((counts, saved))) => {
                    removed.push(ModelBindings {
                        model: session.model.name,
                        counts,
                    });
                    saving.push((session.model.name, saved));
                }
                Ok(None) => {}
                Err(error) => {
                    return Err(BindingsError::Failed {
                        model: session.model.name,
                        error,
                        removed,
                    })
                }
            }
        }
        Ok(BindingsRemoved { removed, saving })
    }

    /// Every session rereads its plugins (as "Update plugins" does): its sidebar, editor and
    /// artwork follow, and no value of plugin `id` is drawn again.
    fn plugin_removed(&self, id: &str) {
        let sessions: Vec<_> = self.sessions.borrow().clone();
        for session in &sessions {
            session.runtime.artwork.forget_plugin_values(id);
            session.runtime.ui.plugins.rescan();
        }
    }
}

/// The removal side every session's plugin sidebar shares: the registry, held weakly and set
/// once it exists ([`PluginSidebars::bind`]).
struct Sessions(Rc<RefCell<Weak<ModelSession>>>);

impl Sessions {
    fn upgrade(&self) -> Option<Rc<ModelSession>> {
        self.0.borrow().upgrade()
    }

    fn registry(&self) -> Result<Rc<ModelSession>, String> {
        self.upgrade()
            .ok_or_else(|| "the window is closing".to_owned())
    }
}

impl Remover for Sessions {
    fn count(&self, id: &str) -> Result<PluginBindingCounts, BindingsError> {
        self.registry()
            .map_err(|error| BindingsError::Refused {
                model: "app",
                error,
            })?
            .count_plugin_bindings(id)
    }

    /// The folder of `device.json`: the app's config folder
    /// (`sdeck_plus::virtual_deck::settings::config_dir`), a scratch one in tests.
    fn config_dir(&self) -> Result<PathBuf, String> {
        self.registry()?
            .roots
            .preference
            .parent()
            .map(Path::to_path_buf)
            .ok_or_else(|| "The configuration folder is unknown.".to_owned())
    }

    fn remove_bindings(&self, id: &str) -> Result<BindingsRemoved, BindingsError> {
        self.registry()
            .map_err(|error| BindingsError::Refused {
                model: "app",
                error,
            })?
            .remove_plugin_bindings(id)
    }

    fn finished(&self, id: &str) {
        if let Some(registry) = self.upgrade() {
            registry.plugin_removed(id);
        }
    }

    fn report(&self, message: &str, failed: bool) {
        if let Some(registry) = self.upgrade() {
            registry.shown_session().runtime.ui.report(message, failed);
        }
    }
}
