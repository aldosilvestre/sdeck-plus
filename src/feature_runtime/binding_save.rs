//! Saving an edit of one control: the refusals, one tracked write per edit, and what happens when
//! a write fails.
//!
//! An edit is committed all or nothing ([`FeatureRuntime::commit_binding_edit`]): applied to a
//! copy of the store and swapped in only when every step worked, then queued for the layer
//! worker. The worker answers each queued write once and in order, so the runtime keeps the
//! writes it is waiting for and [`FeatureRuntime::finish_binding_save`] matches each answer to
//! its edit: a failure names the control that failed.
//!
//! # Failed writes
//!
//! Once no write is waiting, what the app shows, what the disk holds and what the message says
//! agree, whatever subset of the writes failed:
//!
//! - A failed edit is taken back at once, by compare-and-swap, so a later edit of the same
//!   control is never overwritten; failed edits standing on one another unwind newest first. Its
//!   form is put back to "unsaved", and a weather location it changed is put back too. An edit a
//!   later one stands on waits until that one is taken back; each answer says which writes it
//!   took back, for the history to follow.
//! - A later write that succeeds holds the whole store, so it settles what was still in the way.
//! - When the last waiting write has answered, one **closing write** saves the store as the app
//!   shows it: it overwrites whatever a failed or a later queued write left on disk. It is not
//!   repeated on its own: if it fails too, the worker reports what the file holds for those
//!   controls, the app shows that, and the message says the disk still refuses. A write queued
//!   after it (a new edit, a page change) may still change the disk, so then the app keeps what
//!   it shows and closes once more after that write.
//!
//! Quitting ([`FeatureRuntime::close_session`]): the worker writes only what it was last given,
//! which may predate a failed edit being taken back, or follow a write whose failure was not
//! heard yet. So while anything is unsettled, the store as shown is queued once more.
//!
//! An untracked write that fails ([`FeatureRuntime::layer_save_failed`]: a page, merged
//! sections, a profile) is closed the same way. What it changed stays in the app, so until a
//! write that holds the whole store succeeds, a closing write that fails does not claim the app
//! shows what the file holds: it names what may not be in it. Nothing is reported as saved
//! meanwhile without the store being written once more (a button text or a picture is written
//! apart from it). A plugin's removal is one tracked write
//! ([`FeatureRuntime::save_removal`]): when it fails, the bindings come back.
//!
//! Before the window closes or the app quits (see `close_guard`), [`FeatureRuntime::begin_close`]
//! writes the store once more where the file may be behind (an untracked write not confirmed
//! since, or one that failed), and [`FeatureRuntime::lost_on_close`] names what closing would
//! lose. After an import whose files cannot be read back ([`SaveRefusal::RestartNeeded`])
//! nothing is written any more, so closing waits for nothing.
use super::*;
use sdeck_plus::{
    binding_editor::ControlKind,
    layers::{ControlEdit, ControlSnapshot},
};
use std::{io, path::Path};

/// Why a binding cannot be saved at this moment. Nothing was changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SaveRefusal {
    /// An import is replacing the stores.
    Importing,
    /// An import installed files that cannot be read back: nothing is written over them, so
    /// nothing is saved until the application restarts.
    RestartNeeded,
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
            Self::RestartNeeded => {
                "The imported configuration could not be read back, so the binding was not \
                 saved. Restart the application."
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

/// One queued write of an edit, to match its answer to. Later writes order after earlier ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct SaveId(u64);

/// What a queued write saves.
enum Queued {
    /// An edit of one control; `None` for a store its caller edited itself.
    Edit(Option<ControlEdit>),
    /// A store a plugin's removal took bindings out of, with what each control held.
    Removal(Vec<ControlEdit>),
    /// The write that closes an episode of failed writes.
    Closing(Recovery),
}

/// The weather location an edit changed, to put back when its write fails.
struct LocationChange {
    before: Option<String>,
    after: Option<String>,
}

pub(super) struct PendingSave {
    id: SaveId,
    queued: Queued,
    location: Option<LocationChange>,
}

/// A failed edit still to be taken back.
struct FailedEdit {
    /// The write it was queued with.
    id: SaveId,
    edit: ControlEdit,
    /// Put back with the edit.
    location: Option<LocationChange>,
}

/// A control: the configuration that stores it (a keypad page, or a dial's or touch section's
/// touch page), its kind and its number. Named by its owner, it is read back from the same
/// place whatever page is in view by then.
type Control = (String, ControlKind, u8);

/// What failed writes left to put right, from the first failure until the closing write.
#[derive(Default)]
pub(super) struct Recovery {
    /// Why the latest write failed.
    error: String,
    /// Failed edits not taken back: a later edit of the same control still stands on them.
    failed: Vec<FailedEdit>,
    /// Every control a failed write edited: the closing write asks what the disk holds of them.
    controls: Vec<Control>,
    /// The controls put back as they were before, for the closing message to name.
    taken_back: Vec<Control>,
    /// A write was queued after the closing write, which therefore does not speak for the disk.
    overtaken: bool,
}

impl Recovery {
    /// Keys `first` and `second` of `layer` traded places: what is kept as before follows its
    /// content, and the disk is asked about both.
    fn swap_keys(&mut self, layer: &str, first: u8, second: u8) {
        let moved = |(owner, control, number): &Control| {
            let other = match *number {
                n if n == first => second,
                n if n == second => first,
                _ => return None,
            };
            (owner == layer && *control == ControlKind::Button)
                .then(|| (owner.clone(), *control, other))
        };
        for control in &mut self.taken_back {
            if let Some(to) = moved(control) {
                *control = to;
            }
        }
        let others: Vec<_> = self
            .controls
            .iter()
            .filter_map(moved)
            .filter(|control| !self.controls.contains(control))
            .collect();
        self.controls.extend(others);
    }
}

/// What closing the window now could lose, beside the edits autosave still keeps.
#[derive(Default)]
pub(super) struct AtRisk {
    /// The next write's id when a write that answers only if it fails was queued: a later
    /// write that succeeds proves it is in the file.
    pub(super) unconfirmed: Option<u64>,
    /// The controls, in words, whose writes failed since closing was last asked for.
    lost: Vec<String>,
    /// What the file lacks beside those, as the worker last found; `None` when it cannot tell.
    unwritten: Option<Vec<String>>,
}

impl AtRisk {
    fn note_lost(&mut self, what: String) {
        if !self.lost.contains(&what) {
            self.lost.push(what);
        }
    }

    /// The write `id` reached the file, and with it every change made before it was queued.
    fn confirm(&mut self, id: Option<SaveId>) {
        if id.is_some_and(|id| self.unconfirmed.is_some_and(|since| id.0 >= since)) {
            self.unconfirmed = None;
        }
    }
}

/// What became of the in-memory edit once its write was answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SaveOutcome {
    Saved,
    /// The write failed and the control is back as it was before the edit.
    RolledBack,
    /// The write failed and the edit stays in memory for now: the control was edited again, or
    /// the store was changed by its caller and cannot be taken back.
    Unsaved,
    /// The closing write after failed ones reached the disk.
    Settled,
    /// The closing write failed too: the app shows what the disk holds.
    DiskRefuses,
    /// The closing write failed too, and the app shows changes no edit of a control tracks (a
    /// page, a profile, merged sections) that the file may not hold.
    DiskBehind,
    /// The closing write failed, and writes queued after it are still to settle the disk.
    StillRefusing,
}

/// The worker's answer to one queued write of a binding.
#[derive(Debug)]
pub(crate) struct SaveReport {
    /// The write this answers, the id [`FeatureRuntime::commit_binding_edit`] returned; `None`
    /// when it was not queued through the runtime. Autosave matches an answer to its history
    /// step by this id.
    pub(crate) id: Option<SaveId>,
    /// The control whose edit this was, with its kind and number: "Key 1", "Dial 2".
    pub(crate) control: Option<(String, ControlKind, u8)>,
    /// For a closing write, why it or the writes before it failed; `Ok` when nothing was lost.
    pub(crate) result: Result<(), String>,
    pub(crate) outcome: SaveOutcome,
    /// For a closing write: the controls that are back as they were before.
    pub(crate) kept: Vec<String>,
    /// When the file may be behind the window: what it may lack, in words, if known.
    pub(crate) at_risk: Vec<String>,
    /// The writes whose edits this answer took back, newest first.
    pub(crate) rolled_back: Vec<SaveId>,
}

/// "Key 1", "Dial 2", "Touch section 3".
pub(super) fn control_label(control: ControlKind, number: u8) -> String {
    crate::control_heading(control, Some(number))
        .trim_start_matches("Configuring: ")
        .to_owned()
}

impl SaveReport {
    /// The message to show, and whether it is a failure.
    pub(crate) fn message(&self) -> (String, bool) {
        let Err(error) = &self.result else {
            let saved = match self.outcome {
                SaveOutcome::Settled => "Saved",
                _ => "Binding saved successfully.",
            };
            return (saved.into(), false);
        };
        let label = self
            .control
            .as_ref()
            .map(|(_, control, number)| control_label(*control, *number));
        let tail = match (self.outcome, label) {
            (SaveOutcome::DiskRefuses, _) => {
                "The disk still refuses writes, so the app shows what the file holds.".into()
            }
            (SaveOutcome::DiskBehind, _) if self.at_risk.is_empty() => {
                "The disk still refuses writes, so changes to pages, profiles or folders shown \
                 in the app may not be in the file."
                    .into()
            }
            (SaveOutcome::DiskBehind, _) => format!(
                "The disk still refuses writes, so these may not be in the file: {}.",
                self.at_risk.join(", ")
            ),
            (SaveOutcome::StillRefusing, _) => "The disk still refuses writes.".into(),
            (SaveOutcome::Settled, _) if self.kept.len() == 1 => {
                format!("{} keeps its previous settings.", self.kept[0])
            }
            (SaveOutcome::Settled, _) => {
                format!("{} keep their previous settings.", self.kept.join(", "))
            }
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
    /// Why a binding cannot be saved now: an import is replacing the stores or left files that
    /// cannot be read back, or a key swap is writing them. Ask before changing anything, so a
    /// refusal leaves everything as it was.
    pub(crate) fn binding_save_refusal(&self) -> Option<SaveRefusal> {
        if self.restart_needed.get() {
            Some(SaveRefusal::RestartNeeded)
        } else if self.configuration_operation.get() == Some(configuration::Operation::Import) {
            Some(SaveRefusal::Importing)
        } else if self.key_swap_pending.get() {
            Some(SaveRefusal::SwappingKeys)
        } else {
            None
        }
    }

    /// Save `store`, which the caller already edited in place: whether the write was queued.
    /// A refusal (see [`Self::binding_save_refusal`]) is reported and nothing is queued. Every
    /// edit the window makes goes through [`Self::commit_binding_edit`] instead, which edits all
    /// or nothing and can take a failed write back.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "the window commits tracked edits")
    )]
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
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "autosave commits through `commit_recorded_edit`")
    )]
    pub(crate) fn commit_binding_edit<T>(
        &self,
        layer: &str,
        control: ControlKind,
        number: u8,
        apply: impl FnOnce(&mut LayerStore) -> io::Result<T>,
    ) -> Result<(T, SaveId), CommitError> {
        self.commit_recorded_edit(layer, control, number, apply)
            .map(|(value, id, _)| (value, id))
    }

    /// [`Self::commit_binding_edit`] that also returns the control's state before and after the
    /// edit, which autosave keeps in its history and takes back by compare-and-swap.
    pub(crate) fn commit_recorded_edit<T>(
        &self,
        layer: &str,
        control: ControlKind,
        number: u8,
        apply: impl FnOnce(&mut LayerStore) -> io::Result<T>,
    ) -> Result<(T, SaveId, ControlEdit), CommitError> {
        if let Some(refusal) = self.binding_save_refusal() {
            return Err(CommitError::Refused(refusal));
        }
        let root = self.layers.borrow().root().to_path_buf();
        let before = sdeck_plus::info::load_location(&root);
        let committed = self
            .layers
            .borrow_mut()
            .edit_control(layer, control, number, apply);
        let after = sdeck_plus::info::load_location(&root);
        let location = (before != after).then_some(LocationChange { before, after });
        let (value, edit) = match committed {
            Ok(committed) => committed,
            Err(error) => {
                // The store is as it was; a location the edit had written goes back too.
                if let Some(change) = &location {
                    self.put_location_back(&root, change);
                }
                return Err(CommitError::Invalid(error));
            }
        };
        let store = self.layers.borrow().clone();
        match self.queue_binding_save(store, Some(edit.clone())) {
            Ok(id) => {
                if let Some(pending) = self.pending_saves.borrow_mut().back_mut() {
                    pending.location = location;
                }
                // What is chosen now is not what was taken back.
                self.superseded(&(edit.after.owner().to_owned(), control, edit.after.number()));
                Ok((value, id, edit))
            }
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
                if let Some(change) = location {
                    self.put_location_back(&root, &change);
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
        let id = self.push_pending(Queued::Edit(edit));
        self.sync_info_from(&store);
        self.manual_profile.set(true);
        *self.organization.borrow_mut() = organization;
        self.refresh_indicator();
        Ok(id)
    }

    fn push_pending(&self, queued: Queued) -> SaveId {
        let id = SaveId(self.next_save.get());
        self.next_save.set(id.0 + 1);
        self.pending_saves.borrow_mut().push_back(PendingSave {
            id,
            queued,
            location: None,
        });
        id
    }

    /// Save `store`, from which a plugin's removal took bindings (`removed` says what each
    /// control held), as one tracked write: if it fails they come back. `done` hears the result
    /// too. When the worker is gone nothing can be saved: they come back at once, and `done` is
    /// dropped unanswered.
    pub(super) fn save_removal(
        &self,
        store: LayerStore,
        removed: Vec<ControlEdit>,
        done: mpsc::Sender<Result<(), String>>,
    ) {
        let queued = self.persist_with_feedback(store, move |store, organization| {
            LayerCommand::PersistReported {
                store,
                organization,
                done,
            }
        });
        if queued {
            self.push_pending(Queued::Removal(removed));
            return;
        }
        for edit in removed.iter().rev() {
            if self
                .layers
                .borrow_mut()
                .restore_control(&edit.before, &edit.after)
                .is_err()
            {
                eprintln!("Could not put back a binding a plugin removal took.");
            }
        }
        self.show_layers();
        self.ui.load_selected_binding(&self.layers);
    }

    /// The worker answered a binding write: match it to its edit, then say what became of it
    /// (the status under the form, the toast, the history). The toast keeps a "Saved" that
    /// still offers Undo, unless the write failed. A plugin removal reports itself.
    pub(crate) fn binding_save_answered(&self, result: Result<(), String>) -> SaveReport {
        let removal = matches!(
            self.pending_saves.borrow().front(),
            Some(PendingSave {
                queued: Queued::Removal(_),
                ..
            })
        );
        let report = self.finish_binding_save(result);
        if removal {
            self.ui.autosave.rolled_back(&report.rolled_back);
            if report.result.is_err() {
                self.ui.load_selected_binding(&self.layers);
            }
        } else {
            self.ui.autosave.write_answered(&report);
        }
        report
    }

    /// The worker answered a closing write: say what agrees with the disk now.
    pub(crate) fn closing_save_answered(
        &self,
        result: Result<(), String>,
        on_disk: Vec<ControlSnapshot>,
        unwritten: Option<Vec<String>>,
    ) -> SaveReport {
        let report = self.finish_closing_save(result, &on_disk, unwritten);
        self.ui.autosave.write_answered(&report);
        report
    }

    /// Match the worker's answer to the oldest write it was asked for. A failed write is taken
    /// back (see the module notes): the report says what became of the edit, and the editor is
    /// left unsaved when it shows the control whose write failed. The last answer after a
    /// failure queues the closing write.
    pub(crate) fn finish_binding_save(&self, result: Result<(), String>) -> SaveReport {
        let pending = self.pending_saves.borrow_mut().pop_front();
        let (id, edits, mut location, control) = match pending {
            Some(PendingSave {
                id,
                queued,
                location,
            }) => {
                let (edits, control) = match queued {
                    Queued::Edit(edit) => {
                        let control = edit.as_ref().map(|edit| {
                            (
                                edit.after.layer().to_owned(),
                                edit.after.control(),
                                edit.after.number(),
                            )
                        });
                        (edit.into_iter().collect(), control)
                    }
                    Queued::Removal(edits) => (edits, None),
                    Queued::Closing(_) => (Vec::new(), None),
                };
                (Some(id), edits, location, control)
            }
            None => (None, Vec::new(), None, None),
        };
        let mut rolled_back = Vec::new();
        let outcome = match &result {
            Ok(()) => {
                // The disk holds the store as it was then: what was still in the way is history.
                if let Some(recovery) = self.recovery.borrow_mut().as_mut() {
                    recovery.failed.clear();
                }
                self.disk_behind.set(false);
                self.at_risk.borrow_mut().confirm(id);
                SaveOutcome::Saved
            }
            Err(error) => {
                let tracked = !edits.is_empty();
                let failed = id.map_or_else(Vec::new, |id| {
                    edits
                        .into_iter()
                        .map(|edit| FailedEdit {
                            id,
                            edit,
                            location: location.take(),
                        })
                        .collect()
                });
                let what = control.as_ref().map_or_else(
                    || "a change".to_owned(),
                    |(_, control, number)| {
                        format!("your change of {}", control_label(*control, *number))
                    },
                );
                self.at_risk.borrow_mut().note_lost(what);
                rolled_back = self.note_failure(error, failed);
                let standing = self.recovery.borrow().as_ref().is_some_and(|recovery| {
                    recovery.failed.iter().any(|failed| Some(failed.id) == id)
                });
                if tracked && !standing {
                    SaveOutcome::RolledBack
                } else {
                    SaveOutcome::Unsaved
                }
            }
        };
        self.close_failures();
        SaveReport {
            id,
            control,
            result,
            outcome,
            kept: Vec::new(),
            at_risk: Vec::new(),
            rolled_back,
        }
    }

    fn finish_closing_save(
        &self,
        result: Result<(), String>,
        on_disk: &[ControlSnapshot],
        unwritten: Option<Vec<String>>,
    ) -> SaveReport {
        let pending = self.pending_saves.borrow_mut().pop_front();
        let (id, recovery) = match pending {
            Some(PendingSave {
                id,
                queued: Queued::Closing(recovery),
                ..
            }) => (Some(id), recovery),
            _ => (None, Recovery::default()),
        };
        let kept: Vec<String> = recovery
            .taken_back
            .iter()
            .map(|(_, control, number)| control_label(*control, *number))
            .collect();
        if result.is_ok() {
            self.disk_behind.set(false);
            let mut at_risk = self.at_risk.borrow_mut();
            at_risk.confirm(id);
            if kept.is_empty() {
                at_risk.lost.clear();
            }
        } else {
            // The worker knows whether anything but the failed edits is missing from the file.
            let nothing = unwritten.as_ref().is_some_and(Vec::is_empty);
            if nothing {
                self.disk_behind.set(false);
            } else if recovery.controls.is_empty() {
                self.disk_behind.set(true);
            }
            self.at_risk.borrow_mut().unwritten = unwritten;
        }
        let (result, outcome) = match result {
            Ok(()) if kept.is_empty() => (Ok(()), SaveOutcome::Settled),
            Ok(()) => (Err(recovery.error), SaveOutcome::Settled),
            // An import or a key swap that started since writes the stores too.
            Err(error)
                if !recovery.overtaken
                    && self.pending_saves.borrow().is_empty()
                    && self.binding_save_refusal().is_none() =>
            {
                self.show_disk(on_disk, &recovery.controls);
                let outcome = if self.disk_behind.get() {
                    SaveOutcome::DiskBehind
                } else {
                    SaveOutcome::DiskRefuses
                };
                (Err(error), outcome)
            }
            Err(error) => {
                self.close_again(recovery, &error);
                (Err(error), SaveOutcome::StillRefusing)
            }
        };
        self.close_failures();
        let at_risk = match outcome {
            SaveOutcome::DiskBehind => self.at_risk.borrow().unwritten.clone(),
            _ => None,
        };
        SaveReport {
            id,
            control: None,
            result,
            outcome,
            kept,
            at_risk: at_risk.unwrap_or_default(),
            rolled_back: Vec::new(),
        }
    }

    /// The closing write failed with other writes queued after it: keep the episode open, to
    /// close it after they have answered.
    fn close_again(&self, closing: Recovery, error: &str) {
        let mut open = self.recovery.borrow_mut();
        let recovery = open.get_or_insert_with(Recovery::default);
        recovery.error = error.to_owned();
        for control in closing.controls {
            if !recovery.controls.contains(&control) {
                recovery.controls.push(control);
            }
        }
        for control in closing.taken_back {
            if !recovery.taken_back.contains(&control) {
                recovery.taken_back.push(control);
            }
        }
    }

    /// `control` was edited again: it is no longer named as keeping its previous settings.
    fn superseded(&self, control: &Control) {
        if let Some(recovery) = self.recovery.borrow_mut().as_mut() {
            recovery.taken_back.retain(|taken| taken != control);
        }
        for pending in self.pending_saves.borrow_mut().iter_mut() {
            if let Queued::Closing(recovery) = &mut pending.queued {
                recovery.taken_back.retain(|taken| taken != control);
            }
        }
    }

    /// Keys `first` and `second` of `layer` traded places while writes were still to be put
    /// right: they follow the keys.
    pub(super) fn follow_key_swap(&self, layer: &str, first: u8, second: u8) {
        if let Some(recovery) = self.recovery.borrow_mut().as_mut() {
            recovery.swap_keys(layer, first, second);
        }
        for pending in self.pending_saves.borrow_mut().iter_mut() {
            if let Queued::Closing(recovery) = &mut pending.queued {
                recovery.swap_keys(layer, first, second);
            }
        }
    }

    /// A write outside any edit was queued: a closing write still waiting is no longer the
    /// last word on the disk.
    pub(crate) fn overtake_closing(&self) {
        for pending in self.pending_saves.borrow_mut().iter_mut() {
            if let Queued::Closing(recovery) = &mut pending.queued {
                recovery.overtaken = true;
            }
        }
    }

    /// A write outside any edit failed: close it like one, so the disk catches up with what
    /// the app shows, or the message says it refuses.
    pub(crate) fn layer_save_failed(&self, error: &str) {
        self.disk_behind.set(true);
        // What the worker found before says nothing about this change.
        self.at_risk.borrow_mut().unwritten = None;
        let rolled_back = self.note_failure(error, Vec::new());
        self.ui.autosave.rolled_back(&rolled_back);
        self.ui.autosave.recovered(&rolled_back, error);
        self.close_failures();
    }

    /// Add one failed write to the episode and take back what can be; returns the writes taken
    /// back.
    fn note_failure(&self, error: &str, failed: Vec<FailedEdit>) -> Vec<SaveId> {
        let mut recovery = self.recovery.borrow_mut().take().unwrap_or_default();
        recovery.error = error.to_owned();
        for failed in failed {
            let after = &failed.edit.after;
            let control = (after.owner().to_owned(), after.control(), after.number());
            if !recovery.controls.contains(&control) {
                recovery.controls.push(control);
            }
            recovery.failed.push(failed);
        }
        let rolled_back = self.take_back(&mut recovery);
        *self.recovery.borrow_mut() = Some(recovery);
        rolled_back
    }

    /// Take back the failed edits no later edit stands on, newest first, so failed edits of one
    /// control unwind to what it held before the first of them. Returns their writes.
    fn take_back(&self, recovery: &mut Recovery) -> Vec<SaveId> {
        let root = self.layers.borrow().root().to_path_buf();
        let mut standing = Vec::new();
        let mut rolled_back = Vec::new();
        let mut shown = false;
        let mut changed = false;
        while let Some(failed) = recovery.failed.pop() {
            let edit = &failed.edit;
            shown |= self.shows(
                edit.after.control(),
                edit.after.number(),
                edit.after.layer(),
            );
            // A later edit of the weather location stands on this one's, though its control
            // may hold the same: both wait until that one is taken back.
            let location_stands = failed
                .location
                .as_ref()
                .is_some_and(|change| sdeck_plus::info::load_location(&root) != change.after);
            if location_stands
                || self
                    .layers
                    .borrow_mut()
                    .restore_control(&edit.before, &edit.after)
                    .is_err()
            {
                standing.push(failed);
                continue;
            }
            if let Some(change) = &failed.location {
                self.put_location_back(&root, change);
            }
            changed = true;
            if !rolled_back.contains(&failed.id) {
                rolled_back.push(failed.id);
            }
            let control = (
                edit.after.owner().to_owned(),
                edit.after.control(),
                edit.after.number(),
            );
            if !recovery.taken_back.contains(&control) {
                recovery.taken_back.push(control);
            }
        }
        standing.reverse();
        recovery.failed = standing;
        // The fields still hold the edit the disk does not: they must not read as saved.
        if shown {
            self.ui.mark_unsaved();
        }
        if changed {
            self.show_layers();
        }
        rolled_back
    }

    /// Whether the editor shows control `number` of kind `control` on `layer`.
    fn shows(&self, control: ControlKind, number: u8, layer: &str) -> bool {
        self.ui
            .selected_layer_and_control(&self.layers)
            .is_ok_and(|selected| selected == (layer.to_owned(), control, number))
    }

    /// The store changed underneath the window: its readings, summaries and pictures follow.
    fn show_layers(&self) {
        let store = self.layers.borrow().clone();
        self.sync_info_from(&store);
        self.ui.refresh_summaries(&self.layers);
        self.artwork.refresh(true);
    }

    /// The disk refuses: show what it holds of the controls whose writes failed.
    fn show_disk(&self, on_disk: &[ControlSnapshot], controls: &[Control]) {
        let mut changed = false;
        for disk in on_disk {
            let (layer, control, number) = (disk.layer(), disk.control(), disk.number());
            if !controls
                .iter()
                .any(|(known, kind, index)| known == layer && *kind == control && *index == number)
            {
                continue;
            }
            let mut layers = self.layers.borrow_mut();
            let Ok(current) = layers.snapshot_control(layer, control, number) else {
                continue;
            };
            // Restoring across two places would empty the one the file does not speak of.
            if current.owner() == disk.owner()
                && current != *disk
                && layers.restore_control(disk, &current).is_ok()
            {
                changed = true;
            }
        }
        if changed {
            self.show_layers();
        }
        let shown: Vec<ControlSnapshot> = {
            let layers = self.layers.borrow();
            on_disk
                .iter()
                .filter(|disk| {
                    layers
                        .snapshot_control(disk.layer(), disk.control(), disk.number())
                        .is_ok_and(|now| now == **disk)
                })
                .cloned()
                .collect()
        };
        self.ui.autosave.taken_from_disk(&shown);
    }

    /// About to report something saved while the file may still lack a change a failed write
    /// held: queue the store as shown once more, so the report comes true or says it did not.
    pub(crate) fn catch_up_disk(&self) {
        if !self.disk_behind.get() || self.writes_pending() {
            return;
        }
        self.recovery
            .borrow_mut()
            .get_or_insert_with(Recovery::default);
        self.close_failures();
    }

    /// The window is about to close: save what is pending and, where the file may be behind
    /// the window, write it once more to find out.
    pub(crate) fn begin_close(&self) {
        self.at_risk.borrow_mut().lost.clear();
        self.flush_autosave();
        if self.disk_behind.get() || self.at_risk.borrow().unconfirmed.is_some() {
            self.recovery
                .borrow_mut()
                .get_or_insert_with(Recovery::default);
            self.close_failures();
        }
    }

    /// Whether everything on its way to the disk has been answered. A session that waits for a
    /// restart writes no more, so nothing is waited for beyond the writes already queued.
    pub(crate) fn settled_for_close(&self) -> bool {
        !self.writes_pending()
            && matches!(
                self.binding_save_refusal(),
                None | Some(SaveRefusal::RestartNeeded)
            )
    }

    /// What closing now would lose, in words; empty when the files hold what the window shows.
    pub(crate) fn lost_on_close(&self) -> Vec<String> {
        let mut lost = self.ui.autosave.unsaved_work();
        let at_risk = self.at_risk.borrow();
        let behind = self.disk_behind.get().then(|| {
            at_risk
                .unwritten
                .clone()
                .unwrap_or_else(|| vec!["changes to pages, profiles or folders".into()])
        });
        for what in at_risk
            .lost
            .iter()
            .cloned()
            .chain(behind.into_iter().flatten())
        {
            if !lost.contains(&what) {
                lost.push(what);
            }
        }
        lost
    }

    /// A change closing would lose was found outside the binding writes (a key swap).
    pub(super) fn note_lost(&self, what: String) {
        self.at_risk.borrow_mut().note_lost(what);
    }

    /// Whether a write is still to be answered.
    pub(crate) fn writes_pending(&self) -> bool {
        !self.pending_saves.borrow().is_empty()
    }

    /// The application is quitting: save what is typed, then, if the file may not come out as
    /// the window shows it, give the worker the store once more. It writes it as it stops,
    /// after what is queued: a write taken back may stand in a snapshot queued before, a write
    /// not answered yet may have failed, and a key swap may be between the two.
    pub(crate) fn close_session(&self) {
        self.flush_autosave();
        let unsettled = self.recovery.borrow().is_some()
            || self.writes_pending()
            || self.disk_behind.get()
            || self.key_swap_pending.get();
        if !unsettled {
            return;
        }
        let store = self.layers.borrow().clone();
        let organization = self.organization.borrow().clone().map(|mut organization| {
            organization.sync(&store);
            organization
        });
        let swap = self
            .key_swap_pending
            .get()
            .then(|| self.swapping.borrow().clone())
            .flatten();
        let command = LayerCommand::CloseWrite {
            store,
            organization,
            swap,
        };
        if let Err(error) = self.send_command(command) {
            eprintln!("Could not save before closing: {error}");
        }
    }

    /// Once no write is waiting, one closing write makes the disk hold what the app shows. It
    /// waits while an import or a key swap writes the stores.
    pub(crate) fn close_failures(&self) {
        if !self.pending_saves.borrow().is_empty() || self.binding_save_refusal().is_some() {
            return;
        }
        let Some(recovery) = self.recovery.borrow_mut().take() else {
            return;
        };
        let store = self.layers.borrow().clone();
        let organization = self.organization.borrow().clone().map(|mut organization| {
            organization.sync(&store);
            organization
        });
        let command = LayerCommand::Reconcile {
            store,
            organization,
            controls: recovery.controls.clone(),
        };
        if let Err(error) = self.send_command(command) {
            self.report(&error, true);
            return;
        }
        self.push_pending(Queued::Closing(recovery));
    }

    fn put_location_back(&self, root: &Path, change: &LocationChange) {
        if sdeck_plus::info::load_location(root) != change.after {
            return;
        }
        let restored = match &change.before {
            Some(location) => sdeck_plus::info::save_location(root, location),
            None => sdeck_plus::info::clear_location(root),
        };
        if let Err(error) = restored {
            self.ui
                .error(&format!("Could not put the weather location back: {error}"));
        }
    }

    /// The pages `removed` are gone: their Undo steps go with them.
    pub(crate) fn forget_layers(&self, removed: &[String]) {
        self.ui.autosave.drop_layers(removed);
    }

    /// An import replaced the configuration: nothing recorded before applies to it, and what it
    /// installed is what the disk holds, so no failed write is left to put right.
    pub(crate) fn forget_history(&self) {
        self.disk_behind.set(false);
        *self.at_risk.borrow_mut() = AtRisk::default();
        self.recovery.borrow_mut().take();
        for pending in self.pending_saves.borrow_mut().iter_mut() {
            pending.location = None;
        }
        self.ui.autosave.forget_history();
    }
}
