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
use super::*;

/// Why [`LayerStore::restore_control`] changed nothing.
#[derive(Debug)]
pub enum RestoreError {
    /// The control no longer holds what the edit left: it was edited again, or the page that
    /// stored it is gone.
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

/// A kept row's place among the rows kept, so putting it back restores the file as it was.
/// Never compared: the others around it may have come or gone since.
#[derive(Clone, Copy, Debug)]
struct Position(usize);

impl PartialEq for Position {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Placed {
    at: Position,
    row: KeptRow,
}

/// What one trigger stores on the configuration that owns it.
#[derive(Clone, Debug, PartialEq)]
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

/// Everything one control stores, as it was at one moment.
#[derive(Clone, Debug, PartialEq)]
pub struct ControlSnapshot {
    layer: String,
    control: ControlKind,
    /// The control's number; a section a merge took in names the merged section's first.
    number: u8,
    rows: Vec<TriggerRows>,
}

impl ControlSnapshot {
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

    /// Whether the control stores nothing: no action, return, information or kept row.
    pub fn is_empty(&self) -> bool {
        self.rows.iter().all(|row| *row == row.emptied())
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
        Ok(ControlSnapshot {
            layer: layer.to_owned(),
            control,
            number,
            rows,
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

    /// Put the control back as `before` held it, only while it still equals `after`: the state
    /// an edit left (see [`Self::edit_control`]). Works onto a control that holds something.
    /// Rows kept from newer builds go back as they were. In memory only, and all or nothing.
    ///
    /// # Errors
    /// [`RestoreError::Conflict`] when the control differs from `after`, or the configuration
    /// that stored it is gone; [`RestoreError::Invalid`] when `before` no longer validates.
    /// The store is unchanged either way.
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
        if self.rows_like(after).as_ref() != Some(&after.rows) {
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

    /// Apply an edit of one control to a copy of the store, and swap the copy in only when every
    /// step succeeded: a failure midway leaves the store exactly as it was. Returns what `apply`
    /// returned with the control's state before and after, which [`Self::restore_control`] takes
    /// back. Only this control is compared when restoring, so `apply` should edit this control.
    /// In memory only: nothing is written.
    ///
    /// # Errors
    /// Unknown layers, control numbers the model lacks and whatever `apply` returns.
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
        // A return follows a binding, and the window's reading needs the window's own entry.
        if (row.page_return.is_some()
            || (row.display.is_some() && needs_entry_for_information(&row.trigger)))
            && row.action.is_none()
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
