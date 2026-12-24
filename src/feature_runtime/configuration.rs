use super::*;
use crate::ui::overlay::Note;
use sdeck_plus::local_artwork::ArtworkStore;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Operation {
    Import,
    Export,
}

impl Operation {
    /// What it is doing, as the banner and the status line say it.
    fn progress(self) -> &'static str {
        match self {
            Self::Import => "Importing configuration...",
            Self::Export => "Exporting configuration...",
        }
    }
}

/// The banner over the editor while it does not respond (design/guided-overlays/02-dialogs.html,
/// "progress"), hidden until a configuration moves.
pub(super) fn busy_banner() -> Note {
    let banner = Note::busy("The window waits until it finishes.");
    banner.message.set_max_width_chars(40);
    banner.title.set_visible(true);
    banner.root.add_css_class("busy-banner");
    banner.root.set_halign(gtk::Align::Center);
    banner.root.set_valign(gtk::Align::Start);
    banner.root.set_visible(false);
    banner
}

impl FeatureRuntime {
    pub(crate) fn attach_configuration_root(&self, root: &gtk::Widget) {
        *self.configuration_root.borrow_mut() = root.downgrade();
    }

    /// The banner the window lays over that root, outside it, so that it can be read.
    pub(crate) fn configuration_banner(&self) -> gtk::Widget {
        self.configuration_banner.root.clone().upcast()
    }

    /// Whether an import left files that cannot be read back: only a restart takes up editing
    /// and saving again.
    pub(crate) fn needs_restart(&self) -> bool {
        self.restart_needed.get()
    }

    fn begin_configuration(&self, operation: Operation) -> bool {
        if self.configuration_operation.get().is_some() || self.key_swap_pending.get() {
            self.report(
                "Wait for the current configuration operation to finish.",
                true,
            );
            return false;
        }
        self.configuration_operation.set(Some(operation));
        if operation == Operation::Import {
            self.cancel_key_holds();
            self.cancel_timer();
            self.cancel_multi_runs();
        }
        self.artwork.chooser_owners.borrow_mut().clear();
        if let Some(root) = self.configuration_root.borrow().upgrade() {
            root.set_sensitive(false);
        }
        self.configuration_banner
            .title
            .set_text(operation.progress());
        self.configuration_banner.root.set_visible(true);
        true
    }

    fn finish_configuration(&self) {
        self.configuration_operation.set(None);
        self.configuration_banner.root.set_visible(false);
        if let Some(root) = self.configuration_root.borrow().upgrade() {
            root.set_sensitive(true);
        }
        // Failed writes waited for it, and so did the edits it held back.
        self.close_failures();
        self.ui.autosave.retry();
    }

    pub(crate) fn export_configuration(&self, destination: PathBuf) {
        // What was typed last is in the bundle.
        self.flush_autosave();
        if !self.begin_configuration(Operation::Export) {
            return;
        }
        let store = self.layers.borrow().clone();
        let organization = self.organization.borrow().clone();
        if !self.submit(LayerCommand::ExportConfiguration {
            store,
            organization,
            destination,
        }) {
            self.finish_configuration();
        } else {
            // The export saves the store first: it is the last word on the disk so far.
            self.overtake_closing();
            self.report(Operation::Export.progress(), false);
        }
    }

    pub(crate) fn import_configuration(&self, source: PathBuf) {
        // The import replaces the stores: what was typed is saved before, not lost in them.
        self.flush_autosave();
        if !self.begin_configuration(Operation::Import) {
            return;
        }
        let root = self.layers.borrow().root().to_path_buf();
        if !self.submit(LayerCommand::ImportConfiguration { root, source }) {
            self.finish_configuration();
        } else {
            self.report(Operation::Import.progress(), false);
        }
    }

    pub(crate) fn complete_configuration_export(&self, path: &Path, result: Result<(), String>) {
        self.finish_configuration();
        match result {
            Ok(()) => self.report(
                &format!("Configuration exported to {}.", path.display()),
                false,
            ),
            Err(error) => self.report(&format!("Could not export configuration: {error}"), true),
        }
        self.reconcile_focus();
    }

    pub(crate) fn complete_configuration_import(
        &self,
        root: &Path,
        result: Result<Option<PathBuf>, String>,
    ) -> bool {
        let backup = match result {
            Ok(backup) => backup,
            Err(error) => {
                self.finish_configuration();
                self.report(&format!("Could not import configuration: {error}"), true);
                return false;
            }
        };
        if let Err(error) = self.reload_configuration(root) {
            // Disk installation succeeded. Keep writes blocked rather than let
            // stale in-memory state overwrite the imported configuration.
            // Nothing is left to wait for: the status says what to do.
            self.restart_needed.set(true);
            self.configuration_banner.root.set_visible(false);
            self.report(&format!(
                "Configuration imported, but reload failed: {error}. Restart the application before editing."
            ), true);
            return false;
        }
        self.finish_configuration();
        let message = match backup {
            Some(path) => format!(
                "Configuration imported. Previous configuration: {}.",
                path.display()
            ),
            None => "Configuration imported.".into(),
        };
        self.report(&message, false);
        true
    }

    fn reload_configuration(&self, root: &Path) -> std::io::Result<()> {
        // The root belongs to the session's model; the model-less open would
        // refuse every root but the Stream Deck +.
        let model = self.layers.borrow().model();
        let mut layers = LayerStore::open_at_model(root, model)?;
        if !layers.diagnostics().is_empty()
            || layers.conflicts().iter().any(|conflict| !conflict.kept)
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "imported bindings contain errors",
            ));
        }
        let organization = Organization::open_at(root, &layers)?;
        let mut artwork =
            ArtworkStore::open_at_for_layer_model(root, Some(layers.active()), model)?;
        layers.initialize_touchscreens(&organization, &mut artwork)?;
        let obs = ObsConfig::load_at(root)?;
        self.cancel_key_holds();
        *self.layers.borrow_mut() = layers;
        *self.organization.borrow_mut() = Some(organization);
        *self.artwork.store.borrow_mut() = Some(artwork);
        *self.artwork.last_layer.borrow_mut() = None;
        self.artwork.info.borrow_mut().clear();
        self.profile_memory.borrow_mut().clear();
        self.manual_profile.set(true);
        self.apply_obs(Ok(obs));
        self.forget_page_colours();
        self.sync_info_from(&self.layers.borrow());
        self.forget_history();
        self.refresh_selection();
        if let Some(editor) = self.artwork.text_editor.borrow().upgrade() {
            editor.load_context(true);
        }
        Ok(())
    }
}
