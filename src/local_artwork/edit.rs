//! One control's appearance as a value, so that an edit of its text or picture can be taken back
//! only while the control still holds what the edit left, even though the edit deleted the
//! picture's file (odd/tasks/guided-workspace.md S5, S8).
//!
//! An [`ArtworkSnapshot`] holds everything [`ArtworkStore`] keeps for one target on one layer:
//! the button text with its style and position, and the picture (a key's, a touch section's, the
//! touch strip background, the Neo's window or the Classic's keypad background). The layer is the
//! configuration that stores it, so callers pass
//! [`crate::layers::LayerStore::artwork_owner`], and address a merged section by its first
//! section.
//!
//! [`ArtworkStore::edit_control`] is the commit, all or nothing, and
//! [`ArtworkStore::restore_control`] the compare-and-swap that takes it back.
//!
//! # What keeps a deleted picture
//!
//! The store deletes an asset once no control uses it. So that Undo can bring it back, an edit
//! that changes a picture holds a copy of the file's bytes in memory, for both of its states;
//! an edit that leaves the picture alone holds none. Nothing extra is ever written to disk, so
//! no orphan file can remain. The copies are bounded: files above [`MAX_KEPT_PICTURE_BYTES`]
//! are not copied ([`ArtworkEdit::can_undo`] is false then), and an [`UndoHistory`] keeps at
//! most [`UNDO_STEPS`] steps and [`UNDO_BYTES`] of copies, dropping the oldest. A restored
//! picture gets its own file name back, so older steps still compare equal.

use super::*;
use std::collections::VecDeque;
use std::sync::Arc;

/// Why [`ArtworkStore::restore_control`] refused with [`ArtworkRestoreError::Conflict`], in the
/// words [`crate::layers::RestoreError::Conflict`] uses for a binding.
pub const EDIT_CONFLICT: &str = "this control was changed after that edit";

/// The largest picture file a snapshot keeps a copy of: the size limit of one file of an
/// exported configuration.
pub const MAX_KEPT_PICTURE_BYTES: usize = 32 * 1024 * 1024;

/// The most steps an [`UndoHistory`] keeps.
pub const UNDO_STEPS: usize = 50;

/// The most picture bytes the steps of an [`UndoHistory`] keep between them. Any one
/// [`ArtworkEdit`] fits.
pub const UNDO_BYTES: usize = 2 * MAX_KEPT_PICTURE_BYTES;

/// Why [`ArtworkStore::restore_control`] changed nothing.
#[derive(Debug)]
pub enum ArtworkRestoreError {
    /// The control no longer holds what the edit left: it was changed again, or the page that
    /// stored it is gone.
    Conflict,
    /// The earlier picture cannot be shown again: it was not kept (missing, unreadable or too
    /// large when the edit was made), or it is not a picture.
    PictureUnavailable,
    /// The store refuses writes, the states are not of this store, or writing failed.
    Storage(io::Error),
}

impl std::fmt::Display for ArtworkRestoreError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Conflict => formatter.write_str(EDIT_CONFLICT),
            Self::PictureUnavailable => {
                formatter.write_str("the earlier picture is no longer available")
            }
            Self::Storage(error) => std::fmt::Display::fmt(error, formatter),
        }
    }
}

impl std::error::Error for ArtworkRestoreError {}

/// The picture of a control: its asset name, and a copy of the file when one is kept.
#[derive(Clone)]
struct Picture {
    name: String,
    copy: Option<Arc<[u8]>>,
}

/// Asset names are never reused for other bytes, so the name is the picture.
impl PartialEq for Picture {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
    }
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Picture")
            .field("name", &self.name)
            .field("kept_bytes", &self.copy.as_ref().map(|copy| copy.len()))
            .finish()
    }
}

/// Everything the store holds for one control on one layer, as it was at one moment. Equality
/// compares what is stored, not which copies are kept.
#[derive(Clone, Debug, PartialEq)]
pub struct ArtworkSnapshot {
    root: PathBuf,
    model: &'static str,
    layer: String,
    target: ArtworkTarget,
    picture: Option<Picture>,
    text: Option<ButtonText>,
}

impl ArtworkSnapshot {
    /// The keypad page or touch page that stores the control.
    pub fn layer(&self) -> &str {
        &self.layer
    }

    pub fn target(&self) -> ArtworkTarget {
        self.target
    }

    /// The key's text with its style and position.
    pub fn text(&self) -> Option<&ButtonText> {
        self.text.as_ref()
    }

    pub fn has_picture(&self) -> bool {
        self.picture.is_some()
    }

    /// Whether the control stores neither text nor picture.
    pub fn is_empty(&self) -> bool {
        self.picture.is_none() && self.text.is_none()
    }

    fn same_control(&self, other: &Self) -> bool {
        (&self.root, self.model, &self.layer, self.target)
            == (&other.root, other.model, &other.layer, other.target)
    }

    /// Whether this state can be put back over `held` with what is kept here.
    fn reachable_from(&self, held: &Self) -> bool {
        self.picture.as_ref().is_none_or(|picture| {
            held.picture.as_ref() == Some(picture)
                || picture.copy.is_some()
                || is_portable(&picture.name)
        })
    }

    fn kept_bytes(&self) -> usize {
        self.picture
            .as_ref()
            .and_then(|picture| picture.copy.as_ref())
            .map_or(0, |copy| copy.len())
    }
}

/// The state of one control before and after one edit of it.
#[derive(Clone, Debug, PartialEq)]
pub struct ArtworkEdit {
    pub before: ArtworkSnapshot,
    pub after: ArtworkSnapshot,
}

impl ArtworkEdit {
    /// The edit from `before` to `after`. A picture both states hold needs no copy, so none is
    /// kept for it.
    pub fn new(mut before: ArtworkSnapshot, mut after: ArtworkSnapshot) -> Self {
        if before.picture == after.picture {
            for picture in [&mut before.picture, &mut after.picture]
                .into_iter()
                .flatten()
            {
                picture.copy = None;
            }
        }
        Self { before, after }
    }

    /// Whether the edit changed anything the control stores.
    pub fn changed(&self) -> bool {
        self.before != self.after
    }

    /// Whether the edit kept what Undo needs, whatever happens to the picture files meanwhile.
    pub fn can_undo(&self) -> bool {
        self.before.reachable_from(&self.after)
    }

    /// One step for a burst of saves: from the start of this edit to the end of `later`.
    ///
    /// `None` when `later` does not start where this edit ended: it is of another control, or
    /// something else changed the control in between, which one Undo must not take back too.
    pub fn then(&self, later: &Self) -> Option<Self> {
        if self.after != later.before {
            return None;
        }
        let mut before = self.before.clone();
        let mut after = later.after.clone();
        // A copy dropped while its picture stayed may be needed now: any of the four states
        // that holds the same picture has it.
        for picture in [&mut before.picture, &mut after.picture]
            .into_iter()
            .flatten()
        {
            if picture.copy.is_none() {
                picture.copy = [&self.before, &self.after, &later.before, &later.after]
                    .into_iter()
                    .filter_map(|state| state.picture.as_ref())
                    .filter(|other| *other == picture)
                    .find_map(|other| other.copy.clone());
            }
        }
        Some(Self::new(before, after))
    }
}

/// The bytes a history step keeps in memory.
pub trait RetainedBytes {
    fn retained_bytes(&self) -> usize;
}

impl RetainedBytes for ArtworkEdit {
    fn retained_bytes(&self) -> usize {
        self.before.kept_bytes() + self.after.kept_bytes()
    }
}

/// A session's Undo steps, newest last: at most [`UNDO_STEPS`] of them keeping at most
/// [`UNDO_BYTES`] between them. The oldest are dropped first and the newest always stays.
/// Generic, so one history can hold binding edits and artwork edits together.
#[derive(Debug)]
pub struct UndoHistory<T> {
    steps: VecDeque<T>,
}

impl<T> Default for UndoHistory<T> {
    fn default() -> Self {
        Self {
            steps: VecDeque::new(),
        }
    }
}

impl<T: RetainedBytes> UndoHistory<T> {
    pub fn push(&mut self, step: T) {
        self.steps.push_back(step);
        while self.steps.len() > 1
            && (self.steps.len() > UNDO_STEPS || self.retained_bytes() > UNDO_BYTES)
        {
            self.steps.pop_front();
        }
    }

    /// Take the newest step.
    pub fn pop(&mut self) -> Option<T> {
        self.steps.pop_back()
    }

    pub fn len(&self) -> usize {
        self.steps.len()
    }

    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    pub fn retained_bytes(&self) -> usize {
        self.steps.iter().map(T::retained_bytes).sum()
    }

    pub fn clear(&mut self) {
        self.steps.clear();
    }
}

impl ArtworkStore {
    /// Everything stored for `target` on `layer` (the configuration that owns it), with a copy
    /// of its picture.
    ///
    /// # Errors
    /// Targets the model lacks.
    pub fn snapshot_control(
        &self,
        layer: &str,
        target: ArtworkTarget,
    ) -> io::Result<ArtworkSnapshot> {
        self.check_target(target)?;
        let key = (layer.to_owned(), target);
        let picture = self.assignments.get(&key).map(|name| Picture {
            name: name.clone(),
            copy: self.copy_of(name),
        });
        Ok(ArtworkSnapshot {
            root: self.root.clone(),
            model: self.model.id,
            layer: key.0.clone(),
            target,
            picture,
            text: self.button_texts.get(&key).cloned(),
        })
    }

    /// Change one control with `apply`, all or nothing: when `apply` fails, the steps it had
    /// completed on this control are taken back. Returns what `apply` returned with the edit,
    /// which [`Self::restore_control`] undoes. Only this control is compared and taken back, so
    /// `apply` should change this control alone.
    ///
    /// # Errors
    /// An invalid store, targets the model lacks (`apply` does not run then) and whatever
    /// `apply` returns.
    pub fn edit_control<T>(
        &mut self,
        layer: &str,
        target: ArtworkTarget,
        apply: impl FnOnce(&mut Self) -> io::Result<T>,
    ) -> io::Result<(T, ArtworkEdit)> {
        self.check_mutation(layer)?;
        let before = self.snapshot_control(layer, target)?;
        match apply(self) {
            Ok(value) => {
                let after = self.snapshot_control(layer, target)?;
                Ok((value, ArtworkEdit::new(before, after)))
            }
            // Each mutation commits by itself: take back the ones that went through.
            Err(error) => Err(match self.put(&before) {
                Ok(()) => error,
                Err(failed) => io::Error::new(
                    error.kind(),
                    format!("{error}; the control could not be put back: {failed}"),
                ),
            }),
        }
    }

    /// Put the control back as `before` held it, only while it still holds `after`: the state an
    /// edit left. The arguments swapped redo the edit. A picture whose file was deleted
    /// meanwhile gets it back under its own name. All or nothing, and nothing is written when
    /// the two states are the same.
    ///
    /// The store does not know which pages exist: `page_exists` answers for the layer of the
    /// states ([`crate::layers::LayerStore::has_configuration_owner`]), so that nothing is put
    /// onto a removed page.
    ///
    /// # Errors
    /// [`ArtworkRestoreError`]; configuration and files are unchanged then.
    pub fn restore_control(
        &mut self,
        before: &ArtworkSnapshot,
        after: &ArtworkSnapshot,
        page_exists: impl FnOnce(&str) -> bool,
    ) -> Result<(), ArtworkRestoreError> {
        if !before.same_control(after) || after.root != self.root || after.model != self.model.id {
            return Err(ArtworkRestoreError::Storage(io::Error::new(
                io::ErrorKind::InvalidInput,
                "the two states are not of one control of this store",
            )));
        }
        self.check_mutation(&after.layer)
            .map_err(ArtworkRestoreError::Storage)?;
        if !page_exists(&after.layer) || !self.holds(after) {
            return Err(ArtworkRestoreError::Conflict);
        }
        self.put(before)
    }

    /// A copy of the asset `name` while the store may delete its file. `None` for a portable
    /// row, which is never deleted, and for a file that is missing, not regular, unreadable or
    /// above [`MAX_KEPT_PICTURE_BYTES`]: the control can still be changed, and Undo says so.
    fn copy_of(&self, name: &str) -> Option<Arc<[u8]>> {
        if is_portable(name) {
            return None;
        }
        let path = artwork_path(&self.root, name);
        let metadata = fs::symlink_metadata(&path).ok()?;
        if !metadata.is_file() || metadata.len() > MAX_KEPT_PICTURE_BYTES as u64 {
            return None;
        }
        fs::read(path).ok().map(Arc::from)
    }

    fn holds(&self, state: &ArtworkSnapshot) -> bool {
        let key = (state.layer.clone(), state.target);
        self.assignments.get(&key) == state.picture.as_ref().map(|picture| &picture.name)
            && self.button_texts.get(&key) == state.text.as_ref()
    }

    /// Store `state` for its control. Writes nothing when the control holds it already.
    fn put(&mut self, state: &ArtworkSnapshot) -> Result<(), ArtworkRestoreError> {
        if self.holds(state) {
            return Ok(());
        }
        let key = (state.layer.clone(), state.target);
        let mut assignments = self.assignments.clone();
        match &state.picture {
            Some(picture) => assignments.insert(key.clone(), picture.name.clone()),
            None => assignments.remove(&key),
        };
        let mut texts = self.button_texts.clone();
        match &state.text {
            Some(text) => texts.insert(key.clone(), text.clone()),
            None => texts.remove(&key),
        };
        // Only a row that changes needs its file: undoing text alone does not ask for it.
        let revived = match &state.picture {
            Some(picture) if self.assignments.get(&key) != Some(&picture.name) => {
                self.revive(state.target, picture)?
            }
            _ => None,
        };
        self.commit_with_text(assignments, texts).map_err(|error| {
            if let Some(path) = &revived {
                let _ = fs::remove_file(path);
            }
            ArtworkRestoreError::Storage(error)
        })
    }

    /// Make the file `picture` names fit to be referenced again, as loading demands, writing the
    /// kept copy when the store deleted it. Returns the file written, to remove if the commit
    /// fails.
    fn revive(
        &self,
        target: ArtworkTarget,
        picture: &Picture,
    ) -> Result<Option<PathBuf>, ArtworkRestoreError> {
        let path = artwork_path(&self.root, &picture.name);
        let deleted = !is_portable(&picture.name)
            && matches!(fs::symlink_metadata(&path), Err(error) if error.kind() == io::ErrorKind::NotFound);
        if !deleted {
            // Still used by another control, or portable: check it as loading does.
            return match check_asset(&self.root, true, &target.id_in(self.model), &picture.name) {
                Ok(Asset::Keep) => Ok(None),
                _ => Err(ArtworkRestoreError::PictureUnavailable),
            };
        }
        let copy = picture
            .copy
            .as_deref()
            .filter(|copy| decode(copy).is_ok())
            .ok_or(ArtworkRestoreError::PictureUnavailable)?;
        create_asset(&path, |output| output.write_all(copy))
            .map_err(ArtworkRestoreError::Storage)?;
        Ok(Some(path))
    }
}

/// Whether a row names a picture in the portable folder, whose files the store never deletes.
fn is_portable(name: &str) -> bool {
    name.starts_with("./imagenes/")
}
