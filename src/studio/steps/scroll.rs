//! Keeps what was just opened or made active inside its scroller.
//!
//! [`reveal_when_laid_out`] does for a step what the Action library does for an opened plugin item
//! (`action_catalog::reveal_when_laid_out`, private there): it waits on the frame clock until the
//! row has its final size, so it never relies on a delay. Neither function moves the keyboard
//! focus.
use gtk::{glib, prelude::*};
use std::{cell::Cell, rc::Rc};

/// How many frames an opened step is waited for before it is scrolled to anyway.
const SETTLE_FRAMES: u32 = 90;

/// Scrolls `row` into view once `revealer` has finished opening and the layout stopped changing.
/// Each call takes a new `ticket`, so only the latest opening scrolls, and closing the step ends
/// the wait.
pub(super) fn reveal_when_laid_out(
    scroll: &gtk::ScrolledWindow,
    row: &gtk::Widget,
    revealer: &gtk::Revealer,
    ticket: &Rc<Cell<u32>>,
) {
    let mine = ticket.get().wrapping_add(1);
    ticket.set(mine);
    let (scroll, revealer, ticket) = (scroll.downgrade(), revealer.downgrade(), ticket.clone());
    let (frames, last) = (Cell::new(0u32), Cell::new(None));
    row.add_tick_callback(move |row, _| {
        let (Some(scroll), Some(revealer)) = (scroll.upgrade(), revealer.upgrade()) else {
            return glib::ControlFlow::Break;
        };
        if ticket.get() != mine || !revealer.reveals_child() {
            return glib::ControlFlow::Break;
        }
        frames.set(frames.get() + 1);
        let now = place(&scroll, row);
        let settled = revealer.is_child_revealed() && now.is_some() && now == last.get();
        last.set(now);
        if !settled && frames.get() < SETTLE_FRAMES {
            return glib::ControlFlow::Continue;
        }
        scroll_into_view(&scroll, row, None);
        glib::ControlFlow::Break
    });
}

/// Moves `scroll` just enough to show all of `row` and the `heading` above it; when they do not
/// both fit, their top goes to the top of the view.
pub(super) fn scroll_into_view(
    scroll: &gtk::ScrolledWindow,
    row: &impl IsA<gtk::Widget>,
    heading: Option<&gtk::Widget>,
) {
    let Some((top, bottom)) = place(scroll, row) else {
        return;
    };
    let top = heading
        .and_then(|heading| place(scroll, heading))
        .map_or(top, |(heading_top, _)| heading_top);
    scroll.vadjustment().clamp_page(top, bottom);
}

/// `widget`'s top and bottom in the coordinates `scroll` scrolls over, once it has a size.
fn place(scroll: &gtk::ScrolledWindow, widget: &impl IsA<gtk::Widget>) -> Option<(f64, f64)> {
    let content = scroll
        .child()
        .and_downcast::<gtk::Viewport>()
        .and_then(|view| view.child())?;
    let widget = widget.as_ref();
    let bounds = widget.compute_bounds(&content)?;
    // The content's own rectangle starts above its origin by its padding and border.
    let origin = content.compute_bounds(&content)?.y();
    let top = f64::from(bounds.y() - origin);
    (widget.height() > 0).then(|| (top, top + f64::from(bounds.height())))
}
