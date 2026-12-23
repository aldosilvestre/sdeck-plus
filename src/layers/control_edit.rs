//! One control's stored state as a value, so an edit can be taken back only while the control
//! still holds what the edit left (odd/tasks/guided-workspace.md S5, S8).
//!
//! A [`ControlSnapshot`] holds every trigger of one control (a key's press and hold, a dial's
//! three events and exact ticks, a touch section's tap and hold, the strip's gestures), each with
//! its action, delayed return, live information and the rows this build keeps verbatim from newer
//! builds, and the configuration that stores them: a keypad layer, or the touch page for dials
//! and touch gestures. Restoring addresses that owner exactly, whatever page is shown by then.
//!
//! [`LayerStore::restore_control`] is a compare-and-swap: it puts the state from before an edit
//! back only while the control still equals the state the edit left, and otherwise changes
//! nothing. [`LayerStore::edit_control`] is the matching commit: it applies an edit to a copy
//! and swaps the copy in only when every step succeeded.
//!
//! # When equal rows are not the same control
//!
//! Page names are reused, and no stored format gives a page an identity. So each snapshot also
//! carries which opening of the store it came from and how often the store had removed each page
//! it names (the one that stores it, and those its actions and returns lead to). A step from
//! before a removal, a reload or an import is refused, however the rows compare. A copy of a
//! store is the same opening.
use super::*;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

/// Why [`LayerStore::restore_control`] changed nothing.
#[derive(Debug)]
pub enum RestoreError {
    /// The control no longer holds what the edit left: it was edited again, a page it names was
    /// removed, or the store was opened again.
    Conflict,
    /// The state to put back no longer validates (a page it names is gone, say).
    Invalid(io::Error),
}

impl std::fmt::Display for RestoreError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Conflict => formatter.write_str(EDIT_CONFLICT),
            Self::Invalid(error) => std::fmt::Display::fmt(error, formatter),
        }
    }
}

impl std::error::Error for RestoreError {}

/// Why [`LayerStore::restore_control`] refused with [`RestoreError::Conflict`].
pub const EDIT_CONFLICT: &str = "this control was changed after that edit";

/// Why [`LayerStore::edit_control`] refused an edit that reaches past its control.
pub const EDIT_OUTSIDE_CONTROL: &str = "the edit changes something outside the selected control";

/// Which opening of a store this is, and the pages it has removed since.
#[derive(Clone)]
pub(super) struct Lineage {
    opening: u64,
    removals: HashMap<String, u32>,
}

/// A store's `Debug` output describes what it holds, not where it came from.
impl std::fmt::Debug for Lineage {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Lineage")
    }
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

    pub(super) fn note_removed(&mut self, name: &str) {
        *self.removals.entry(name.to_owned()).or_default() += 1;
    }

    fn removals_of(&self, name: &str) -> u32 {
        self.removals.get(name).copied().unwrap_or_default()
    }

    fn stamp(&self, rows: &[TriggerRows]) -> Stamp {
        let mut names: Vec<&str> = rows.iter().flat_map(TriggerRows::pages).collect();
        names.sort_unstable();
        names.dedup();
        Stamp {
            opening: self.opening,
            removals: names
                .into_iter()
                .map(|name| (name.to_owned(), self.removals_of(name)))
                .collect(),
        }
    }

    /// Whether every page `stamp` names is still the one it was.
    fn holds(&self, stamp: &Stamp) -> bool {
        stamp.opening == self.opening
            && stamp
                .removals
                .iter()
                .all(|(name, count)| self.removals_of(name) == *count)
    }
}

/// The [`Lineage`] of the pages one snapshot names, at one moment.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Stamp {
    opening: u64,
    removals: Vec<(String, u32)>,
}

/// A kept row's place among the rows kept, so putting it back restores the file as it was.
/// Never compared: the others around it may have come or gone since.
#[derive(Clone, Copy, Debug)]
struct Position(usize);

impl PartialEq for Position {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for Position {}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Placed {
    at: Position,
    row: KeptRow,
}

/// What one trigger stores on the configuration that owns it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct TriggerRows {
    /// The keypad layer, or the touch page for dials and touch gestures.
    owner: String,
    trigger: Trigger,
    /// `Some(Action::None)` is a stored override; `None` is no action row at all.
    action: Option<Action>,
    page_return: Option<PageReturn>,
    display: Option<DisplayBinding>,
    /// Rows this build cannot read, as written.
    kept: Vec<Placed>,
}

impl TriggerRows {
    /// The pages the row names: its owner, and those its action and return lead to.
    fn pages(&self) -> impl Iterator<Item = &str> {
        let targets = self
            .action
            .iter()
            .flat_map(Action::leaves)
            .filter_map(|leaf| match leaf {
                Action::SwitchLayer(target) => Some(target.as_str()),
                _ => None,
            });
        std::iter::once(self.owner.as_str())
            .chain(targets)
            .chain(self.page_return.iter().map(|value| value.layer.as_str()))
    }

    /// The same trigger with nothing stored.
    fn emptied(&self) -> Self {
        Self {
            owner: self.owner.clone(),
            trigger: self.trigger.clone(),
            action: None,
            page_return: None,
            display: None,
            kept: Vec::new(),
        }
    }

    fn from_removed(item: &RemovedBinding) -> Self {
        Self {
            owner: item.layer.clone(),
            trigger: item.trigger.clone(),
            action: item.had_action.then(|| item.action.clone()),
            page_return: item.page_return.clone(),
            display: item
                .display
                .clone()
                .or_else(|| item.info.map(DisplayBindingKind::Source)),
            kept: Vec::new(),
        }
    }
}

/// Everything one control stores, as it was at one moment. Equality compares what is stored,
/// not when it was read.
#[derive(Clone, Debug)]
pub struct ControlSnapshot {
    layer: String,
    control: ControlKind,
    /// The control's number; a section a merge took in names the merged section's first.
    number: u8,
    rows: Vec<TriggerRows>,
    stamp: Stamp,
}

impl PartialEq for ControlSnapshot {
    fn eq(&self, other: &Self) -> bool {
        (&self.layer, self.control, self.number, &self.rows)
            == (&other.layer, other.control, other.number, &other.rows)
    }
}

impl Eq for ControlSnapshot {}

impl ControlSnapshot {
    /// Whether `now` is this state still: the same rows, with no page it names removed and the
    /// store not opened again in between.
    pub fn still_holds(&self, now: &Self) -> bool {
        self == now && self.stamp == now.stamp
    }

    /// Whether both states store the same for the same control, whichever page each was asked
    /// for on.
    pub fn holds_the_same(&self, other: &Self) -> bool {
        (self.control, self.number, &self.rows) == (other.control, other.number, &other.rows)
    }

    /// The layer or page the control was asked for on.
    pub fn layer(&self) -> &str {
        &self.layer
    }

    pub fn control(&self) -> ControlKind {
        self.control
    }

    pub fn number(&self) -> u8 {
        self.number
    }

    /// The configuration that stores the control: the layer, or the touch page for dials and
    /// touch gestures.
    pub fn owner(&self) -> &str {
        self.rows
            .first()
            .map_or(self.layer.as_str(), |row| row.owner.as_str())
    }

    /// Whether the control stores nothing: no action, return, information or kept row.
    pub fn is_empty(&self) -> bool {
        self.rows.iter().all(|row| *row == row.emptied())
    }
}

/// The control a trigger belongs to.
fn control_of(trigger: &Trigger) -> (ControlKind, u8) {
    match *trigger {
        Trigger::KeyPress(key) | Trigger::KeyHold(key) => (ControlKind::Button, key),
        Trigger::EncoderPress(dial)
        | Trigger::Rotation(dial, _)
        | Trigger::EncoderClockwise(dial)
        | Trigger::EncoderCounterClockwise(dial) => (ControlKind::Encoder, dial),
        Trigger::TouchTap | Trigger::TouchPress | Trigger::TouchFlick | Trigger::TouchSwipe(_) => {
            (ControlKind::Touch, 0)
        }
        Trigger::ZoneTap(section) | Trigger::ZonePress(section) => (ControlKind::Touch, section),
        Trigger::TouchButton(number) => (ControlKind::TouchButton, number),
        Trigger::Window => (ControlKind::Window, 1),
    }
}

/// The state of one control before and after one edit of it.
#[derive(Clone, Debug, PartialEq)]
pub struct ControlEdit {
    pub before: ControlSnapshot,
    pub after: ControlSnapshot,
}

impl ControlEdit {
    /// Whether the edit changed anything the control stores.
    pub fn changed(&self) -> bool {
        self.before != self.after
    }

    /// One step for a burst of saves: from the start of this edit to the end of `later`.
    ///
    /// `None` when `later` does not start where this edit ended: it is of another control, a
    /// page was removed or the store opened again in between, or something else changed the
    /// control, which one Undo must not take back too.
    pub fn then(&self, later: &Self) -> Option<Self> {
        self.after.still_holds(&later.before).then(|| Self {
            before: self.before.clone(),
            after: later.after.clone(),
        })
    }

    /// Whether undoing the edit would put something back on the keypad page or touch page
    /// `layer`.
    pub fn concerns(&self, layer: &str) -> bool {
        self.before.owner() == layer || self.after.owner() == layer
    }

    /// The bytes a history keeps for the edit beside its rows: none, no picture is copied.
    pub fn retained_bytes(&self) -> usize {
        0
    }
}

impl LayerStore {
    /// The configuration `owner` names, found by its own name: a keypad layer or a touch page.
    fn owner_data(&self, owner: &str) -> Option<&Layer> {
        self.layers.get(owner).or_else(|| {
            self.touchscreens
                .all_pages()
                .find(|page| page.name == owner)
        })
    }

    fn owner_data_mut(&mut self, owner: &str) -> Option<&mut Layer> {
        if self.layers.contains_key(owner) {
            self.layers.get_mut(owner)
        } else {
            self.touchscreens
                .all_pages_mut()
                .find(|page| page.name == owner)
        }
    }

    /// What `trigger` stores on `owner`; `None` when `owner` does not exist.
    fn read_rows(&self, owner: &str, trigger: &Trigger) -> Option<TriggerRows> {
        let data = self.owner_data(owner)?;
        Some(TriggerRows {
            owner: owner.to_owned(),
            trigger: trigger.clone(),
            action: data.bindings.get(trigger).cloned(),
            page_return: data.returns.get(trigger).cloned(),
            display: data.displays.get(trigger).cloned(),
            kept: self
                .kept
                .iter()
                .enumerate()
                .filter(|(_, row)| row.layer == owner && row.is_for(trigger))
                .map(|(at, row)| Placed {
                    at: Position(at),
                    row: row.clone(),
                })
                .collect(),
        })
    }

    /// Everything control `number` of kind `control` stores on `layer` (a keypad layer; a touch
    /// page works too): every trigger it owns, each on the configuration that stores it. A touch
    /// section a merge took in is the merged section, kept on its first section.
    ///
    /// # Errors
    /// Unknown layers and control numbers the model lacks (the keypad background exists on the
    /// Classic only).
    pub fn snapshot_control(
        &self,
        layer: &str,
        control: ControlKind,
        number: u8,
    ) -> io::Result<ControlSnapshot> {
        let number = if control == ControlKind::Touch && number > 0 {
            self.section_span(layer, number).first
        } else {
            number
        };
        let triggers =
            control_triggers(self, layer, control, number).map_err(|error| invalid(&error.0))?;
        let mut rows = Vec::with_capacity(triggers.len());
        for trigger in triggers {
            validate_trigger(self.model, &trigger)?;
            let owner = self
                .binding_layer(layer, &trigger)
                .ok_or_else(|| invalid("unknown layer"))?
                .name
                .clone();
            rows.push(
                self.read_rows(&owner, &trigger)
                    .ok_or_else(|| invalid("unknown layer"))?,
            );
        }
        let stamp = self.lineage.stamp(&rows);
        Ok(ControlSnapshot {
            layer: layer.to_owned(),
            control,
            number,
            rows,
            stamp,
        })
    }

    /// The control `like` describes, read now from the same owners: its triggers, and the exact
    /// ticks its dial has gained. `None` when an owner is gone.
    fn rows_like(&self, like: &ControlSnapshot) -> Option<Vec<TriggerRows>> {
        let mut rows = Vec::with_capacity(like.rows.len());
        for row in &like.rows {
            rows.push(self.read_rows(&row.owner, &row.trigger)?);
        }
        if like.control == ControlKind::Encoder {
            let dial = like
                .rows
                .iter()
                .find(|row| matches!(row.trigger, Trigger::EncoderPress(_)))?;
            let ticks = self
                .owner_data(&dial.owner)?
                .bindings
                .keys()
                .filter(|trigger| matches!(trigger, Trigger::Rotation(n, _) if *n == like.number))
                .filter(|trigger| !like.rows.iter().any(|row| row.trigger == **trigger));
            for trigger in ticks {
                rows.push(self.read_rows(&dial.owner, trigger)?);
            }
        }
        Some(rows)
    }

    /// What `next`, a copy of this store that a bulk change was made on, stores differently:
    /// each control as the edit from this store's state to `next`'s, which
    /// [`Self::restore_control`] takes back on `next`. The rows are compared where they are
    /// stored, the dial and section rows a keypad page keeps under its touch pages included;
    /// each edit is asked for on the page that stores it.
    pub fn changed_controls(&self, next: &LayerStore) -> Vec<ControlEdit> {
        let owners = self
            .layers
            .values()
            .chain(self.touchscreens.all_pages())
            .map(|data| data.name.as_str());
        let mut edits = Vec::new();
        for owner in owners {
            // Every trigger with something stored in either state, by the control it is of. A
            // dial's press is always listed: its exact ticks are found beside it.
            let mut controls: Vec<(ControlKind, u8, Vec<Trigger>)> = Vec::new();
            for trigger in self
                .stored_triggers(owner)
                .chain(next.stored_triggers(owner))
            {
                let (control, number) = control_of(&trigger);
                let at = controls
                    .iter()
                    .position(|(kind, index, _)| (*kind, *index) == (control, number))
                    .unwrap_or_else(|| {
                        let press = (control == ControlKind::Encoder)
                            .then_some(Trigger::EncoderPress(number));
                        controls.push((control, number, press.into_iter().collect()));
                        controls.len() - 1
                    });
                let triggers = &mut controls[at].2;
                if !triggers.contains(&trigger) {
                    triggers.push(trigger);
                }
            }
            for (control, number, triggers) in controls {
                let read = |store: &LayerStore| {
                    let rows = triggers
                        .iter()
                        .map(|trigger| store.read_rows(owner, trigger))
                        .collect::<Option<Vec<_>>>()?;
                    let stamp = store.lineage.stamp(&rows);
                    Some(ControlSnapshot {
                        layer: owner.to_owned(),
                        control,
                        number,
                        rows,
                        stamp,
                    })
                };
                if let (Some(before), Some(after)) = (read(self), read(next)) {
                    if before != after {
                        edits.push(ControlEdit { before, after });
                    }
                }
            }
        }
        edits
    }

    /// The triggers the configuration `owner` stores anything for.
    fn stored_triggers<'a>(&'a self, owner: &'a str) -> impl Iterator<Item = Trigger> + 'a {
        let data = self.owner_data(owner).into_iter().flat_map(|data| {
            data.bindings
                .keys()
                .chain(data.returns.keys())
                .chain(data.displays.keys())
                .cloned()
        });
        let kept = self
            .kept
            .iter()
            .filter(move |row| row.layer == owner)
            .filter_map(|row| match &row.control {
                KeptControl::Known(trigger) => Some(trigger.clone()),
                _ => None,
            });
        data.chain(kept)
    }

    /// Put the control back as `before` held it, only while it still equals `after`: the state
    /// an edit left (see [`Self::edit_control`]). Works onto a control that holds something.
    /// Rows kept from newer builds go back as they were. In memory only, and all or nothing.
    ///
    /// # Errors
    /// [`RestoreError::Conflict`] when the control differs from `after`, a page either state
    /// names was removed (a new page of its name is another page), or the states are of another
    /// opening of the store; [`RestoreError::Invalid`] when `before` no longer validates. The
    /// store is unchanged either way.
    pub fn restore_control(
        &mut self,
        before: &ControlSnapshot,
        after: &ControlSnapshot,
    ) -> Result<(), RestoreError> {
        if (&before.layer, before.control, before.number)
            != (&after.layer, after.control, after.number)
        {
            return Err(RestoreError::Invalid(invalid(
                "the two states are not of the same control",
            )));
        }
        if !self.lineage.holds(&before.stamp)
            || !self.lineage.holds(&after.stamp)
            || self.rows_like(after).as_ref() != Some(&after.rows)
        {
            return Err(RestoreError::Conflict);
        }
        // What the edit added is cleared; what it changed or removed goes back.
        let cleared = after
            .rows
            .iter()
            .filter(|row| {
                !before
                    .rows
                    .iter()
                    .any(|other| other.owner == row.owner && other.trigger == row.trigger)
            })
            .map(TriggerRows::emptied);
        let target: Vec<_> = before.rows.iter().cloned().chain(cleared).collect();
        self.put_all(&target).map_err(RestoreError::Invalid)
    }

    /// Whether `next`, a copy of this store an edit was made on, differs anywhere but in the
    /// control `of` describes: another control or event, another configuration, a page added
    /// or removed, or a merge.
    fn differs_outside(&self, next: &LayerStore, of: &ControlSnapshot) -> bool {
        let shape = |store: &LayerStore| -> Vec<(String, Vec<SectionSpan>)> {
            store
                .configurations()
                .map(|data| (data.name.clone(), data.merged.clone()))
                .collect()
        };
        let own = (of.owner(), of.control, of.number);
        shape(self) != shape(next)
            || self
                .changed_controls(next)
                .iter()
                .any(|edit| (edit.before.owner(), edit.before.control, edit.before.number) != own)
    }

    /// Apply an edit of one control to a copy of the store, and swap the copy in only when every
    /// step succeeded: a failure midway leaves the store exactly as it was. Returns what `apply`
    /// returned with the control's state before and after, which [`Self::restore_control`] takes
    /// back. Only this control is compared when restoring, so an `apply` that changes anything
    /// else is refused: it could never be taken back. In memory only: nothing is written.
    ///
    /// # Errors
    /// Unknown layers, control numbers the model lacks, whatever `apply` returns, and
    /// [`EDIT_OUTSIDE_CONTROL`] (`ErrorKind::InvalidInput`) when `apply` changed more than the
    /// control: a section does not own the whole strip's gestures, for one.
    pub fn edit_control<T>(
        &mut self,
        layer: &str,
        control: ControlKind,
        number: u8,
        apply: impl FnOnce(&mut LayerStore) -> io::Result<T>,
    ) -> io::Result<(T, ControlEdit)> {
        let before = self.snapshot_control(layer, control, number)?;
        let mut next = self.clone();
        let value = apply(&mut next)?;
        let after = next.snapshot_control(layer, control, number)?;
        if self.differs_outside(&next, &before) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                EDIT_OUTSIDE_CONTROL,
            ));
        }
        *self = next;
        Ok((value, ControlEdit { before, after }))
    }

    /// Set what one trigger stores as the editor's form describes it: its action, the delayed
    /// return that follows it and the live information it shows. A form shows only what this
    /// build can read, so saving it never clears a row kept from a newer build that the form
    /// cannot show: an action or information this build cannot read stays unless the form
    /// chooses another. Information alone (no action, a key or dial) stores no action row; no
    /// action and no information stores the explicit "no action" override.
    ///
    /// In memory, and step by step: wrap it in [`Self::edit_control`] to make it all or nothing.
    ///
    /// # Errors
    /// Whatever [`Self::bind`], [`Self::unbind_action`], [`Self::set_return`] or
    /// [`Self::set_display`] refuses.
    pub fn set_binding(
        &mut self,
        layer: &str,
        trigger: &Trigger,
        action: Action,
        page_return: Option<PageReturn>,
        display: Option<DisplayBinding>,
    ) -> io::Result<()> {
        let owner = self
            .binding_layer(layer, trigger)
            .ok_or_else(|| invalid("unknown layer"))?
            .name
            .clone();
        let unreadable_action = self
            .kept
            .iter()
            .any(|row| row.layer == owner && row.is_for(trigger) && row.kind == KeptKind::Binding);
        let leaves_unreadable_action =
            unreadable_action && action == Action::None && self.binding(layer, trigger).is_none();
        if !leaves_unreadable_action {
            if action == Action::None && display.is_some() && *trigger != Trigger::Window {
                self.unbind_action(layer, trigger)?;
            } else {
                self.bind(layer, trigger.clone(), action)?;
            }
        }
        self.set_return(layer, trigger, page_return)?;
        if display.is_some() || self.display_binding(layer, trigger).is_some() {
            self.set_display(layer, trigger, display)?;
        }
        Ok(())
    }

    /// Store `rows` exactly, replacing what their triggers hold now. All or nothing.
    fn put_all(&mut self, rows: &[TriggerRows]) -> io::Result<()> {
        let mut next = self.clone();
        for row in rows {
            next.put_row(row)?;
        }
        // Kept rows go back in the order they were read, which is the order they are written.
        let mut placed: Vec<&Placed> = rows.iter().flat_map(|row| &row.kept).collect();
        placed.sort_by_key(|placed| placed.at.0);
        for placed in placed {
            let at = placed.at.0.min(next.kept.len());
            next.kept.insert(at, placed.row.clone());
        }
        *self = next;
        Ok(())
    }

    /// Store one trigger's rows as given, without normalizing them again: what a store holds
    /// goes back as it was, legacy names included. Refuses what no longer holds together.
    fn put_row(&mut self, row: &TriggerRows) -> io::Result<()> {
        validate_trigger(self.model, &row.trigger)?;
        let stores_something =
            row.action.is_some() || row.page_return.is_some() || row.display.is_some();
        if let Some(action) = &row.action {
            if action
                .leaves()
                .into_iter()
                .any(|leaf| switches_to(leaf, |target| !self.layers.contains_key(target)))
            {
                return Err(invalid("unknown target layer"));
            }
        }
        if let Some(value) = &row.page_return {
            if !self.layers.contains_key(&value.layer) {
                return Err(invalid("unknown return page"));
            }
        }
        // A return follows a binding, and the window's reading needs the window's own entry,
        // which may be one this build cannot read.
        let unreadable_entry = row
            .kept
            .iter()
            .any(|placed| placed.row.kind == KeptKind::Binding);
        if (row.page_return.is_some()
            || (row.display.is_some() && needs_entry_for_information(&row.trigger)))
            && row.action.is_none()
            && !unreadable_entry
        {
            return Err(invalid("no binding for this control"));
        }
        let data = self
            .owner_data_mut(&row.owner)
            .ok_or_else(|| invalid("unknown layer"))?;
        if stores_something {
            data.check_not_merged_away(&row.trigger)?;
        }
        match &row.action {
            Some(action) => data.bindings.insert(row.trigger.clone(), action.clone()),
            None => data.bindings.remove(&row.trigger),
        };
        match &row.page_return {
            Some(value) => data.returns.insert(row.trigger.clone(), value.clone()),
            None => data.returns.remove(&row.trigger),
        };
        match &row.display {
            Some(display) => data.displays.insert(row.trigger.clone(), display.clone()),
            None => data.displays.remove(&row.trigger),
        };
        self.kept
            .retain(|kept| !(kept.layer == row.owner && kept.is_for(&row.trigger)));
        Ok(())
    }

    /// Put back what [`LayerStore::unbind_control`] removed, as [`Self::restore_control`] does
    /// for an edit: each trigger must hold nothing now (see [`RESTORE_CONFLICT`]).
    pub(super) fn restore_removed_rows(&mut self, removed: &[RemovedBinding]) -> io::Result<()> {
        let target: Vec<_> = removed.iter().map(TriggerRows::from_removed).collect();
        for row in &target {
            let held = self.read_rows(&row.owner, &row.trigger);
            if held.is_some_and(|held| held != row.emptied()) {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    RESTORE_CONFLICT,
                ));
            }
        }
        self.put_all(&target)
    }
}
