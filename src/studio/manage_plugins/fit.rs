//! Keeping a popover of the shared anatomy bounded and focused while its content changes.
//!
//! The overlay bounds its body once, as it opens. These footer popovers change what they show
//! while they are open (a page, a result, a busy button), so the same room is applied again.

use crate::ui::overlay::{Frame, Popover, Width};
use gtk::{prelude::*, Orientation};
use std::cell::Cell;

/// The height a popover was given when it opened.
#[derive(Default)]
pub(in crate::studio) struct Room(Cell<i32>);

impl Room {
    /// Opens `popover` and remembers the room it got. Its content must be in place already.
    pub(in crate::studio) fn open(&self, popover: &Popover, width: Width) {
        let was_open = popover.widget.get_visible();
        popover.open();
        if !was_open {
            let body = popover.frame.scroller.max_content_height();
            self.0.set(body + fixed(&popover.frame, inner(width)));
        }
    }

    /// Bounds the body again, after something else in the popover changed height.
    pub(in crate::studio) fn refit(&self, popover: &Popover, width: Width) {
        if self.0.get() > 0 {
            popover.frame.fit(inner(width), self.0.get());
        }
    }
}

/// The frame's width: the popover's 1px edge is around it.
fn inner(width: Width) -> i32 {
    width.pixels() - 2
}

/// The height of what does not scroll, as [`Frame::fit`] counts it.
fn fixed(frame: &Frame, width: i32) -> i32 {
    [
        &frame.header.root,
        &frame.top,
        &frame.bottom,
        &frame.footer.root,
    ]
    .into_iter()
    .filter(|part| part.get_visible())
    .map(|part| part.measure(Orientation::Vertical, width).1)
    .sum()
}

/// Gives the focus back to `button`, which was insensitive while it was busy, unless the user
/// took the focus to another control meanwhile.
pub(in crate::studio) fn focus_back(popover: &gtk::Popover, button: &gtk::Button) {
    let elsewhere = popover
        .root()
        .and_downcast::<gtk::Window>()
        .and_then(|window| gtk::prelude::GtkWindowExt::focus(&window))
        .is_some_and(|focus| {
            focus.is_ancestor(popover) && focus.is_sensitive() && focus.is_focusable()
        });
    if !elsewhere {
        button.grab_focus();
    }
}
