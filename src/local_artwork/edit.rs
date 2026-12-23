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
//! # When equal rows are not the same control
//!
//! Page names are reused, and no stored format gives a page an identity. So each snapshot also
//! carries which opening of the store it came from and how often the store had removed its page
//! ([`ArtworkStore::remove_layers`]). A step from before a removal, a reload or an import is
//! refused, however the rows compare; [`ArtworkStore::continue_from`] carries the steps over a
//! reload within one session.
//!
//! # What keeps a deleted picture
//!
//! The store deletes an asset once no control uses it; [`ArtworkStore::edit_control`] holds that
//! back until the edit is known to succeed. So that Undo can bring a picture back, an edit that
//! changes it holds a copy of the file's bytes in memory, for both of its states; an edit that
//! leaves the picture alone reads and holds none. Nothing extra is ever written to disk; only a
//! failed edit whose rows cannot be written back leaves unused files, rather than lose one. The
//! copies are bounded: files above [`MAX_KEPT_PICTURE_BYTES`] are not copied
//! ([`ArtworkEdit::can_undo`] is false then), and an [`UndoHistory`] keeps at most
//! [`UNDO_STEPS`] steps and [`UNDO_BYTES`] of copies, dropping the oldest. A restored picture
//! gets its own file name back, so older steps still compare equal.

use super::*;
use crate::layers::LayerStore;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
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
    /// The control no longer holds what the edit left: it was changed again, it no longer exists
    /// (its page was removed, or a merge took it in), or the store was opened again.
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

/// Which opening of a store this is, and the pages it has removed since.
#[derive(Clone, Debug)]
pub(super) struct Lineage {
    opening: u64,
    removals: HashMap<String, u32>,
}

impl Lineage {
    /// The lineage of a store just opened, like no other.
    pub(super) fn new() -> Self {
        static OPENINGS: AtomicU64 = AtomicU64::new(0);
        Self {
            opening: OPENINGS.fetch_add(1, Ordering::Relaxed),
            removals: HashMap::new(),
        }
    }

    pub(super) fn note_removed(&mut self, layers: &[String]) {
        for layer in layers {
            *self.removals.entry(layer.clone()).or_default() += 1;
        }
    }

    fn stamp(&self, layer: &str) -> Stamp {
        Stamp {
            opening: self.opening,
            removals: self.removals.get(layer).copied().unwrap_or_default(),
        }
    }
}

/// The [`Lineage`] of one page at one moment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamp {
    opening: u64,
    removals: u32,
}

/// Everything the store holds for one control on one layer, as it was at one moment. Equality
/// compares what is stored, not which copies are kept or when it was read.
#[derive(Clone, Debug)]
pub struct ArtworkSnapshot {
    root: PathBuf,
    model: &'static str,
    layer: String,
    target: ArtworkTarget,
    picture: Option<Picture>,
    text: Option<ButtonText>,
    stamp: Stamp,
}

impl PartialEq for ArtworkSnapshot {
    fn eq(&self, other: &Self) -> bool {
        self.same_control(other) && self.picture == other.picture && self.text == other.text
    }
}

impl ArtworkSnapshot {
    /// Whether `now` is this state still: the same, with its page not removed and the store not
    /// opened again in between (see [`ArtworkStore::continue_from`]).
    pub fn still_holds(&self, now: &Self) -> bool {
        self == now && self.stamp == now.stamp
    }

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
    /// `None` when `later` does not start where this edit ended: it is of another control, the
    /// page was removed or the store opened again in between, or something else changed the
    /// control, which one Undo must not take back too.
    pub fn then(&self, later: &Self) -> Option<Self> {
        if self.after != later.before || self.after.stamp != later.before.stamp {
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

/// One step of an [`UndoHistory`].
pub trait UndoStep {
    /// The bytes the step keeps in memory.
    fn retained_bytes(&self) -> usize;

    /// Whether undoing the step would put something back on the keypad page or touch page
    /// `layer`.
    fn concerns(&self, layer: &str) -> bool;
}

impl UndoStep for ArtworkEdit {
    fn retained_bytes(&self) -> usize {
        self.before.kept_bytes() + self.after.kept_bytes()
    }

    fn concerns(&self, layer: &str) -> bool {
        self.before.layer == layer || self.after.layer == layer
    }
}

/// What [`ArtworkStore::restore_control`] asks about a control, answered by `layers`: its page
/// or touch page exists and, for a touch section, no merge has taken it in, where a picture put
/// back would stay hidden until a split.
pub fn control_exists(layers: &LayerStore, layer: &str, target: ArtworkTarget) -> bool {
    layers.has_configuration_owner(layer)
        && match target {
            ArtworkTarget::EncoderZone(section) => {
                layers.section_span(layer, section).first == section
            }
            ArtworkTarget::Keypad(_) | ArtworkTarget::TouchStripBackground => true,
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

impl<T: UndoStep> UndoHistory<T> {
    /// Drop every step of the page `layer`: for a removed page, whose steps only conflict.
    pub fn drop_layer(&mut self, layer: &str) {
        self.steps.retain(|step| !step.concerns(layer));
    }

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

    /// The steps, oldest first.
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &T> {
        self.steps.iter()
    }

    /// The step at `index`, to change what it holds (a burst of saves joining it).
    pub fn get_mut(&mut self, index: usize) -> Option<&mut T> {
        self.steps.get_mut(index)
    }

    /// Take the step at `index` out, the others keeping their order.
    pub fn remove(&mut self, index: usize) -> Option<T> {
        self.steps.remove(index)
    }

    /// Put a step back at `index` (at the end when `index` is past it): a step taken out that
    /// could not be undone now. Nothing else is dropped for it.
    pub fn insert(&mut self, index: usize, step: T) {
        let index = index.min(self.steps.len());
        self.steps.insert(index, step);
    }

    /// Keep the steps `keep` accepts.
    pub fn retain(&mut self, keep: impl FnMut(&T) -> bool) {
        self.steps.retain(keep);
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
        let mut state = self.state_of(layer, target);
        self.keep_copy(&mut state);
        Ok(state)
    }

    /// Change one control with `apply`, all or nothing: when `apply` fails, every row goes back
    /// as it was, and no picture file it dropped has been deleted yet. Returns what `apply`
    /// returned with the edit, which [`Self::restore_control`] undoes. The edit records this
    /// control only, so `apply` should change this control alone.
    ///
    /// The picture is read only when `apply` changes it.
    ///
    /// # Errors
    /// An invalid store, targets the model lacks (`apply` does not run then) and whatever
    /// `apply` returns. If the rows cannot be written back either, the error says so and every
    /// picture file stays.
    pub fn edit_control<T>(
        &mut self,
        layer: &str,
        target: ArtworkTarget,
        apply: impl FnOnce(&mut Self) -> io::Result<T>,
    ) -> io::Result<(T, ArtworkEdit)> {
        self.check_mutation(layer)?;
        self.check_target(target)?;
        let mut before = self.state_of(layer, target);
        let rows = (self.assignments.clone(), self.button_texts.clone());
        // No file `apply` drops is deleted before the edit is known to hold.
        let outermost = self.held_back.is_none();
        self.held_back.get_or_insert_with(Vec::new);
        let mut delete = true;
        let result = match apply(self) {
            Ok(value) => {
                let mut after = self.state_of(layer, target);
                if before.picture != after.picture {
                    // The replaced file is still there to be read.
                    self.keep_copy(&mut before);
                    self.keep_copy(&mut after);
                }
                Ok((value, ArtworkEdit::new(before, after)))
            }
            Err(error) => Err(match self.put_back(rows) {
                Ok(()) => error,
                Err(failed) => {
                    delete = false;
                    io::Error::new(
                        error.kind(),
                        format!("{error}; the control could not be put back: {failed}"),
                    )
                }
            }),
        };
        if outermost {
            let dropped = self.held_back.take().unwrap_or_default();
            if delete {
                self.delete_unused(dropped);
            }
        }
        result
    }

    /// Put the control back as `before` held it, only while it still holds `after`: the state an
    /// edit left. The arguments swapped redo the edit. A picture whose file was deleted
    /// meanwhile gets it back under its own name. All or nothing, and nothing is written when
    /// the two states are the same.
    ///
    /// The store does not know the pages: `still_there` answers for the states' layer and
    /// target, so that nothing is put onto a removed page or a merged-away section. Pass
    /// [`control_exists`] over the shown [`LayerStore`].
    ///
    /// # Errors
    /// [`ArtworkRestoreError`]; configuration and files are unchanged then.
    pub fn restore_control(
        &mut self,
        before: &ArtworkSnapshot,
        after: &ArtworkSnapshot,
        still_there: impl FnOnce(&str, ArtworkTarget) -> bool,
    ) -> Result<(), ArtworkRestoreError> {
        if !before.same_control(after) || after.root != self.root || after.model != self.model.id {
            return Err(ArtworkRestoreError::Storage(io::Error::new(
                io::ErrorKind::InvalidInput,
                "the two states are not of one control of this store",
            )));
        }
        self.check_mutation(&after.layer)
            .map_err(ArtworkRestoreError::Storage)?;
        let now = self.lineage.stamp(&after.layer);
        if before.stamp != now
            || after.stamp != now
            || !still_there(&after.layer, after.target)
            || !self.holds(after)
        {
            return Err(ArtworkRestoreError::Conflict);
        }
        self.put(before)
    }

    /// Take up where `previous`, an earlier opening of the same configuration, left off: its
    /// snapshots and the pages it removed count here too. For a reload within one session, such
    /// as after a key swap; never after an import or any other replacement of the
    /// configuration, whose equal rows say nothing about its pages.
    ///
    /// # Errors
    /// `previous` is a store of another root or model.
    pub fn continue_from(&mut self, previous: &Self) -> io::Result<()> {
        if previous.root != self.root || previous.model.id != self.model.id {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "not an earlier opening of this store",
            ));
        }
        let mut lineage = previous.lineage.clone();
        for (layer, count) in &self.lineage.removals {
            *lineage.removals.entry(layer.clone()).or_default() += count;
        }
        self.lineage = lineage;
        Ok(())
    }

    /// What is stored for `target` on `layer`, without a copy of the picture.
    fn state_of(&self, layer: &str, target: ArtworkTarget) -> ArtworkSnapshot {
        let key = (layer.to_owned(), target);
        ArtworkSnapshot {
            root: self.root.clone(),
            model: self.model.id,
            picture: self.assignments.get(&key).map(|name| Picture {
                name: name.clone(),
                copy: None,
            }),
            text: self.button_texts.get(&key).cloned(),
            stamp: self.lineage.stamp(layer),
            layer: key.0,
            target,
        }
    }

    fn keep_copy(&self, state: &mut ArtworkSnapshot) {
        if let Some(picture) = &mut state.picture {
            picture.copy = self.copy_of(&picture.name);
        }
    }

    /// Return to rows held a moment ago, whose files are all still there. Writes nothing when
    /// they are the ones held now.
    fn put_back(&mut self, (assignments, texts): (Assignments, ButtonTexts)) -> io::Result<()> {
        if assignments == self.assignments && texts == self.button_texts {
            return Ok(());
        }
        self.commit_with_text(assignments, texts)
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
