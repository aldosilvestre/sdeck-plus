//! Taking every binding of one plugin out of a store, when the plugin is
//! removed (odd/tasks/plugin-remove.md S4).
use super::*;
use crate::features::FeatureAction;

/// What [`LayerStore::remove_plugin_bindings`] removes, or
/// [`LayerStore::count_plugin_bindings`] would remove.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PluginBindingCounts {
    /// Bindings deleted whole: their action, or every action step of their
    /// multi action, was one of the plugin's.
    pub deleted: usize,
    /// Multi actions that keep their binding and lose only the plugin's steps.
    pub changed: usize,
    /// Keypad layers and touch pages with a deleted or changed binding.
    pub pages: usize,
}

impl PluginBindingCounts {
    /// Nothing is deleted or changed.
    pub fn is_empty(&self) -> bool {
        self.deleted == 0 && self.changed == 0
    }
}

impl std::ops::AddAssign for PluginBindingCounts {
    /// Sums the counts of several stores (one per model).
    fn add_assign(&mut self, other: Self) {
        self.deleted += other.deleted;
        self.changed += other.changed;
        self.pages += other.pages;
    }
}

/// Whether `action` is an action of plugin `plugin_id`.
fn uses_plugin(action: &Action, plugin_id: &str) -> bool {
    matches!(
        action,
        Action::Feature(FeatureAction::Plugin(binding)) if binding.plugin_id == plugin_id
    )
}

impl LayerStore {
    /// How many bindings [`Self::remove_plugin_bindings`] would delete or
    /// change for plugin `plugin_id`, and on how many pages; changes nothing.
    pub fn count_plugin_bindings(&self, plugin_id: &str) -> PluginBindingCounts {
        let selects = |leaf: &Action| uses_plugin(leaf, plugin_id);
        let mut counts = PluginBindingCounts::default();
        for page in self.configurations() {
            let mut touched = false;
            for action in page.bindings.values() {
                if !action.leaves().into_iter().any(selects) {
                    continue;
                }
                touched = true;
                match action.clone().without_steps(selects) {
                    Some(_) => counts.changed += 1,
                    None => counts.deleted += 1,
                }
            }
            counts.pages += usize::from(touched);
        }
        counts
    }

    /// Remove every binding of plugin `plugin_id` in memory, on every keypad
    /// layer and every touch page, selected or not, for every trigger. A
    /// multi action loses only the plugin's steps (waits and other steps stay
    /// in order); when no action step is left, the binding is deleted with its
    /// page return and live information, as [`Self::unbind`] does. Everything
    /// else, including merged sections, is left as it is, and so are rows this
    /// build cannot read (kept verbatim). Nothing is saved: the caller saves
    /// with [`Self::persist`].
    ///
    /// # Errors
    /// `ErrorKind::InvalidData`, changing nothing, when the store cannot be
    /// saved: its layer configuration could not be read or its touchscreen
    /// configuration is invalid (see [`Self::diagnostics`]).
    pub fn remove_plugin_bindings(&mut self, plugin_id: &str) -> io::Result<PluginBindingCounts> {
        if self.touchscreens.invalid || !self.diagnostics.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "repair the layer and touchscreen configuration before removing bindings",
            ));
        }
        let mut counts = PluginBindingCounts::default();
        let mut deleted = Vec::new();
        for page in self
            .layers
            .values_mut()
            .chain(self.touchscreens.all_pages_mut())
        {
            let changed = drop_leaves(&mut page.bindings, |leaf| uses_plugin(leaf, plugin_id));
            if changed.is_empty() {
                continue;
            }
            counts.pages += 1;
            for (trigger, removed) in changed {
                if removed {
                    page.returns.remove(&trigger);
                    page.displays.remove(&trigger);
                    counts.deleted += 1;
                    deleted.push((page.name.clone(), trigger));
                } else {
                    counts.changed += 1;
                }
            }
        }
        // A kept row (a return or information this build cannot read) goes
        // with its binding, as with `unbind`.
        for (layer, trigger) in deleted {
            self.forget_kept_control(&layer, &trigger);
        }
        Ok(counts)
    }

    /// [`Self::persist`] for a store read from its root and then changed by
    /// [`Self::remove_plugin_bindings`], without creating a `layers.conf`
    /// that would record nothing. Where `layers.conf` is missing and the
    /// keypad pages hold nothing it would record (only an empty `Base`,
    /// selected), only the touch pages can have changed: `touchscreen.json`
    /// alone is written, atomically, and no other file is created. Otherwise
    /// this is the journaled paired save of [`Self::persist`].
    ///
    /// # Errors
    /// As [`Self::persist`]; also when the root cannot be inspected.
    pub fn persist_existing(&self) -> io::Result<()> {
        let _lock = root_lock::acquire(&self.root)?;
        match fs::symlink_metadata(self.root.join("layers.conf")) {
            Err(error) if error.kind() == io::ErrorKind::NotFound && self.keypad_is_empty() => {
                self.touchscreens.persist(&self.root)?;
                fs::File::open(&self.root)?.sync_all()
            }
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => self.persist_held(),
        }
    }

    /// Whether `layers.conf` would record only what its absence means: the
    /// `Base` page, empty and selected, and no row kept from a newer build.
    fn keypad_is_empty(&self) -> bool {
        self.kept.is_empty()
            && self.active == DEFAULT_LAYER
            && self.layers.len() == 1
            && self.layers.get(DEFAULT_LAYER).is_some_and(|base| {
                base.bindings.is_empty() && base.returns.is_empty() && base.displays.is_empty()
            })
    }
}

#[cfg(test)]
mod tests;
