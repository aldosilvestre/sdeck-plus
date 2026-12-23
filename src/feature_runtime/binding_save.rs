//! Saving an edit of one control: the refusals, one tracked write per edit, and what happens when
//! the write fails (odd/tasks/guided-workspace.md S4, S5, S8).
//!
//! An edit is committed all or nothing ([`FeatureRuntime::commit_binding_edit`]): applied to a
//! copy of the store and swapped in only when every step worked, then queued for the layer
//! worker. The worker answers each queued write once and in order, so the runtime keeps the
//! writes it is waiting for and [`FeatureRuntime::finish_binding_save`] matches each answer to
//! its edit: a failure names the control that failed.
//!
//! When a write fails the in-memory store and the device must not drift from the disk without a
//! word. The choice: take the edit back (a compare-and-swap, so a later edit of the same control
//! is never overwritten), put the form back to "unsaved" so it does not claim otherwise, and say
//! so. When the control was edited again meanwhile, the change stays and the message says it is
//! active but not saved. A write queued behind the failed one carries the edit to the disk
//! anyway, so after a rollback a corrective write of the final state is queued behind it.
use super::*;
use sdeck_plus::{binding_editor::ControlKind, layers::ControlEdit};
use std::io;

/// Why a binding cannot be saved at this moment. Nothing was changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SaveRefusal {
    /// An import is replacing the stores.
    Importing,
    /// A key swap is writing the stores.
    SwappingKeys,
    /// The layer worker is gone.
    WorkerUnavailable,
}

impl SaveRefusal {
    pub(crate) fn message(self) -> &'static str {
        match self {
            Self::Importing => {
                "A configuration import is in progress, so the binding was not saved. \
                 Try again when it finishes."
            }
            Self::SwappingKeys => {
                "A key swap is in progress, so the binding was not saved. \
                 Try again when it finishes."
            }
            Self::WorkerUnavailable => "Could not save binding: saving worker is unavailable.",
        }
    }
}

/// Why [`FeatureRuntime::commit_binding_edit`] changed nothing.
#[derive(Debug)]
pub(crate) enum CommitError {
    Refused(SaveRefusal),
    /// A step of the edit was refused (a limit, an invalid value).
    Invalid(io::Error),
}

/// One queued write of an edit, to match its answer to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SaveId(u64);

pub(super) struct PendingSave {
    id: SaveId,
    /// What the write saves; `None` for a store its caller edited itself.
    edit: Option<ControlEdit>,
}

/// What became of the in-memory edit once its write was answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SaveOutcome {
    Saved,
    /// The write failed and the control is back as it was before the edit.
    RolledBack,
    /// The write failed and the edit stays in memory: the control was edited again, or the
    /// store was changed by its caller and cannot be taken back.
    Unsaved,
}

/// The worker's answer to one queued write of a binding.
#[derive(Debug)]
pub(crate) struct SaveReport {
    /// The write this answers, the id [`FeatureRuntime::commit_binding_edit`] returned; `None`
    /// when it was not queued through the runtime.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "autosave matches an answer to its edit by this id"
        )
    )]
    pub(crate) id: Option<SaveId>,
    /// The control whose edit this was, with its kind and number: "Key 1", "Dial 2".
    pub(crate) control: Option<(String, ControlKind, u8)>,
    pub(crate) result: Result<(), String>,
    pub(crate) outcome: SaveOutcome,
}

impl SaveReport {
    /// The message to show, and whether it is a failure.
    pub(crate) fn message(&self) -> (String, bool) {
        let Err(error) = &self.result else {
            return ("Binding saved successfully.".into(), false);
        };
        let label = self.control.as_ref().map(|(_, control, number)| {
            crate::control_heading(*control, Some(*number))
                .trim_start_matches("Configuring: ")
                .to_owned()
        });
        let tail = match (self.outcome, label) {
            (SaveOutcome::RolledBack, Some(label)) => {
                format!("{label} keeps its previous settings.")
            }
            (SaveOutcome::RolledBack, None) => "The control keeps its previous settings.".into(),
            (_, Some(label)) => format!("The change to {label} is active but not saved to disk."),
            (_, None) => "The change is active but not saved to disk.".into(),
        };
        (format!("Could not save binding: {error}. {tail}"), true)
    }
}

impl FeatureRuntime {
    /// Why a binding cannot be saved now: an import is replacing the stores, or a key swap is
    /// writing them. Ask before changing anything, so a refusal leaves everything as it was.
    pub(crate) fn binding_save_refusal(&self) -> Option<SaveRefusal> {
        if self.configuration_operation.get() == Some(configuration::Operation::Import) {
            Some(SaveRefusal::Importing)
        } else if self.key_swap_pending.get() {
            Some(SaveRefusal::SwappingKeys)
        } else {
            None
        }
    }

    /// Save `store`, which the caller already edited in place: whether the write was queued.
    /// A refusal (see [`Self::binding_save_refusal`]) is reported and nothing is queued. Prefer
    /// [`Self::commit_binding_edit`], which edits all or nothing and can take a failed write back.
    pub(crate) fn save_binding(&self, store: LayerStore) -> bool {
        match self.queue_binding_save(store, None) {
            Ok(_) => true,
            Err(refusal) => {
                self.ui.error(refusal.message());
                false
            }
        }
    }

    /// Commit one edit of control `number` of kind `control` on `layer`: apply it to a copy of the
    /// store, swap the copy in only when every step succeeded, and queue the write. The result
    /// of that write arrives later through [`Self::finish_binding_save`] with the same id.
    ///
    /// # Errors
    /// [`CommitError::Refused`] while an import or a key swap runs, or when the write cannot be
    /// queued; [`CommitError::Invalid`] when a step of the edit is refused. The store, the
    /// organization and what the device runs are unchanged either way.
    pub(crate) fn commit_binding_edit<T>(
        &self,
        layer: &str,
        control: ControlKind,
        number: u8,
        apply: impl FnOnce(&mut LayerStore) -> io::Result<T>,
    ) -> Result<(T, SaveId), CommitError> {
        if let Some(refusal) = self.binding_save_refusal() {
            return Err(CommitError::Refused(refusal));
        }
        let (value, edit) = self
            .layers
            .borrow_mut()
            .edit_control(layer, control, number, apply)
            .map_err(CommitError::Invalid)?;
        let store = self.layers.borrow().clone();
        match self.queue_binding_save(store, Some(edit.clone())) {
            Ok(id) => Ok((value, id)),
            Err(refusal) => {
                // Nothing ran since the commit, so taking it back cannot conflict.
                if self
                    .layers
                    .borrow_mut()
                    .restore_control(&edit.before, &edit.after)
                    .is_err()
                {
                    eprintln!("Could not take back an edit whose write was refused.");
                }
                Err(CommitError::Refused(refusal))
            }
        }
    }

    fn queue_binding_save(
        &self,
        store: LayerStore,
        edit: Option<ControlEdit>,
    ) -> Result<SaveId, SaveRefusal> {
        if let Some(refusal) = self.binding_save_refusal() {
            return Err(refusal);
        }
        // The organization follows the store only once the write is queued.
        let organization = self.organization.borrow().clone().map(|mut organization| {
            organization.sync(&store);
            organization
        });
        let queued = LayerCommand::SaveBinding(store.clone(), organization.clone());
        if let Err(error) = self.send_command(queued) {
            self.report(&error, true);
            return Err(SaveRefusal::WorkerUnavailable);
        }
        let id = SaveId(self.next_save.get());
        self.next_save.set(id.0 + 1);
        self.pending_saves
            .borrow_mut()
            .push_back(PendingSave { id, edit });
        self.sync_info_from(&store);
        self.manual_profile.set(true);
        *self.organization.borrow_mut() = organization;
        self.refresh_indicator();
        Ok(id)
    }

    /// Match the worker's answer to the oldest write it was asked for. A failed write is taken
    /// back (see the module notes): the report says what became of the edit, and the editor is
    /// left unsaved when it shows the control whose write failed.
    pub(crate) fn finish_binding_save(&self, result: Result<(), String>) -> SaveReport {
        let pending = self.pending_saves.borrow_mut().pop_front();
        let id = pending.as_ref().map(|pending| pending.id);
        let edit = pending.and_then(|pending| pending.edit);
        let control = edit.as_ref().map(|edit| {
            (
                edit.after.layer().to_owned(),
                edit.after.control(),
                edit.after.number(),
            )
        });
        if result.is_ok() {
            return SaveReport {
                id,
                control,
                result,
                outcome: SaveOutcome::Saved,
            };
        }
        let outcome = match &edit {
            Some(edit) => self.take_back_failed_edit(edit),
            None => SaveOutcome::Unsaved,
        };
        SaveReport {
            id,
            control,
            result,
            outcome,
        }
    }

    fn take_back_failed_edit(&self, edit: &ControlEdit) -> SaveOutcome {
        let restored = self
            .layers
            .borrow_mut()
            .restore_control(&edit.before, &edit.after);
        let shown = self.ui.selected_layer_and_control(&self.layers).is_ok_and(
            |(layer, control, number)| {
                layer == edit.after.layer()
                    && control == edit.after.control()
                    && self
                        .layers
                        .borrow()
                        .snapshot_control(&layer, control, number)
                        .is_ok_and(|snapshot| snapshot.number() == edit.after.number())
            },
        );
        // The fields still hold the edit the disk does not: they must not read as saved.
        if shown {
            self.ui.mark_unsaved();
        }
        if restored.is_err() {
            return SaveOutcome::Unsaved;
        }
        let store = self.layers.borrow().clone();
        self.sync_info_from(&store);
        self.ui.refresh_summaries(&self.layers);
        self.artwork.refresh(true);
        // A write queued behind the failed one saved this edit, as it saves the whole store.
        if !self.pending_saves.borrow().is_empty() {
            let organization = self.organization.borrow().clone();
            if let Err(error) = self.send_command(LayerCommand::Persist(store, organization)) {
                self.report(&error, true);
            }
        }
        SaveOutcome::RolledBack
    }
}
