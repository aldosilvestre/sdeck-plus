//! The step panel: the right-hand column of the guided workspace
//! (`design/ui-refresh-2026/03-guided-workspace.html`), built as two standalone GTK components.
//!
//! - [`StepPanel`] walks one control through "What it does", "How it looks" and "When it runs"
//!   beside a large live preview. It owns no store and runs nothing: it lays out widgets the
//!   caller hands it (slots) and reports what the user did (an event chosen, a step opened).
//! - [`ActionPicker`] is the inline, searchable list that fills step 1. It is fed plain data
//!   ([`PickerData`]) and reports one thing: the id of the entry the user chose.
//!
//! # Wiring
//!
//! `studio::panel` puts the control preview, the event segments and the existing forms into these
//! slots and keeps both components alive. One scroller carries the preview and the steps; the
//! footer sits outside it, so it is always visible. The picker's list is the only other scroller,
//! and its height is bounded.

mod events;
mod frame;
mod panel;
mod picker;
mod scroll;
mod step;
mod wrap;

pub(crate) use events::EventChoice;
#[cfg(test)]
pub(crate) use events::EventsLayout;
pub(crate) use panel::{FooterSlot, StatusTone, StepPanel};
pub(crate) use picker::{
    ActionPicker, DragProvider, EntryIcon, EntryTone, Group, PickerData, PickerEntry,
};
pub(crate) use step::{Step, StepState};

/// The widest the panel gets: the artboard's right column (`minmax(0, 340px)`).
pub(crate) const PANEL_WIDTH: i32 = 340;
/// The narrowest the panel gets: the artboard's right column below 1000 px (`318px`), which
/// keeps the smallest window of about 935 px reachable next to the sidebar and the deck.
pub(crate) const PANEL_MIN_WIDTH: i32 = 318;
/// The tallest the picker's list grows before it scrolls (the artboard's `max-height: 210px`).
pub(crate) const PICKER_LIST_HEIGHT: i32 = 210;
