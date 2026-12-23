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
//! Neither component is connected to the window yet. When the window is wired to them, the
//! existing widgets go in these slots (all of them already exist in the Inspector, the library
//! and the canvas):
//!
//! | Slot | Existing widget |
//! | --- | --- |
//! | [`StepPanel::set_preview`] | the selected control's face, drawn as the deck draws it (the preview's key, section or dial), in a widget of its own |
//! | [`StepPanel::set_title`] / [`StepPanel::set_summary`] | `Inspector::heading` text and `BindingUi::inspector_summary` |
//! | [`StepPanel::set_events`] | `events_for_control` (`binding_editor`) in the order the event picker lists them; `connect_event_changed` sets `event_picker` |
//! | `content(Step::Action)` | the [`ActionPicker`], then `binding_ui.layer_target_row`, the core fields, `feature_editor.root`, `plugin_editor` |
//! | `content(Step::Looks)` | `ButtonTextEditor`, the artwork controls (`add_artwork_controls`), `SectionControls`, the touch page controls, `binding_ui.info_toggle` + `info_row` |
//! | `content(Step::Timing)` | `binding_ui.hold_toggle`, `return_toggle` + `return_row` |
//! | [`FooterSlot::Remove`] / [`FooterSlot::Test`] | the Inspector's `remove_binding` and `test_action` |
//! | [`FooterSlot::Undo`] | a button doing what the toast's Undo does |
//!
//! The picker's entries come from the same sources as the Action library: its categories
//! (`Choice::ALL` per `category()`, with [`EntryTone`] as the library colours them), the plugins'
//! actions (`plugin_ui`), and `dial_presets::presets()` for a dial. A disabled entry's reason is
//! what the library's dimmed rows say in their tooltip.
//!
//! One scroller carries the preview and the steps; the footer sits outside it, so it is always
//! visible. The picker's list is the only other scroller, and its height is bounded. Keep the
//! [`StepPanel`] and the [`ActionPicker`] in the caller's state: their widgets do not keep them
//! alive.

// TEMPORARY (T6 wiring): the components are not used by the window yet. Remove this attribute,
// and the `unused_imports` ones below, when the window is wired to them.
#![allow(dead_code)]

mod events;
mod frame;
mod panel;
mod picker;
mod scroll;
mod step;
mod wrap;

#[allow(unused_imports)]
pub(crate) use events::{EventChoice, EventsLayout};
#[allow(unused_imports)]
pub(crate) use panel::{FooterSlot, StatusTone, StepPanel};
#[allow(unused_imports)]
pub(crate) use picker::{
    ActionPicker, Availability, DragProvider, EntryIcon, EntryTone, Group, PickerData, PickerEntry,
};
#[allow(unused_imports)]
pub(crate) use step::{Step, StepState};

/// The widest the panel gets: the artboard's right column (`minmax(0, 340px)`).
pub(crate) const PANEL_WIDTH: i32 = 340;
/// The narrowest the panel gets: the artboard's right column below 1000 px (`318px`), which
/// keeps the smallest window of about 935 px reachable next to the sidebar and the deck.
pub(crate) const PANEL_MIN_WIDTH: i32 = 318;
/// The tallest the picker's list grows before it scrolls (the artboard's `max-height: 210px`).
pub(crate) const PICKER_LIST_HEIGHT: i32 = 210;
