//! The shared anatomy of the guided overlays (odd/tasks/guided-workspace.md, T10; S9): what
//! popovers, menus, dialogs, fields and notes do, seen through their widgets.
//!
//! `STREAMDECK_OVERLAY_QA_DIR=<dir>` also writes dark and light PNGs of them.
use super::accessible_name::assert_label;
use super::action_catalog_tests::ClosesWindow;
use super::preview_model_tests::descendants_of;
use super::*;
use crate::ui::overlay::{
    menu, Decision, Dialog, ErrorLine, Field, Note, Popover, Tone, Width, TASK_WIDTH,
};

/// The smallest window the three panels of the app allow.
const SMALL: (i32, i32) = (935, 480);

/// A presented window of `size` holding `widgets` in a column, closed with the value.
pub(super) struct Mounted {
    pub(super) window: ApplicationWindow,
    _closes: ClosesWindow,
}

impl Mounted {
    pub(super) fn new(size: (i32, i32), widgets: &[&gtk::Widget]) -> Self {
        gtk::Settings::default()
            .expect("GTK settings")
            .set_gtk_enable_animations(false);
        let window = ApplicationWindow::builder()
            .default_width(size.0)
            .default_height(size.1)
            .build();
        install_style(&window);
        let column = GtkBox::new(Orientation::Vertical, 8);
        column.add_css_class("app-shell");
        column.set_halign(gtk::Align::Start);
        column.set_valign(gtk::Align::Start);
        for widget in widgets {
            column.append(*widget);
        }
        window.set_child(Some(&column));
        window.present();
        wait_for_frame(&window);
        let closes = ClosesWindow(window.clone().upcast());
        Self {
            window,
            _closes: closes,
        }
    }

    pub(super) fn focus(&self) -> Option<gtk::Widget> {
        gtk::prelude::GtkWindowExt::focus(&self.window)
    }

    pub(super) fn focus_is_on(&self, widget: &impl IsA<gtk::Widget>) -> bool {
        self.focus()
            .is_some_and(|focus| focus == *widget.as_ref() || focus.is_ancestor(widget))
    }
}

/// Run the main loop until `done` holds, bounded.
pub(super) fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let wake = glib::timeout_add_local(Duration::from_millis(20), || glib::ControlFlow::Continue);
    let started = std::time::Instant::now();
    while !done() {
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "timed out waiting for {what}"
        );
        glib::MainContext::default().iteration(true);
    }
    wake.remove();
}

/// Another window takes the focus from `window`, as a file chooser does, until [`give_back`].
pub(super) fn take_focus(window: &ApplicationWindow) -> gtk::Window {
    let other = gtk::Window::builder()
        .transient_for(window)
        .modal(true)
        .default_width(200)
        .default_height(100)
        .build();
    other.present();
    wait_until("the focus to leave", || !window.is_active());
    other
}

pub(super) fn give_back(window: &ApplicationWindow, other: &gtk::Window) {
    other.destroy();
    // A display without a window manager does not hand the focus back by itself.
    window.present();
    wait_until("the focus to return", || window.is_active());
}

/// Hide `popover` while its window still has the focus. A compositor's `popup_done` hides the
/// popup's surface, which closes the popover the same way, and sway can deliver it before the
/// window hears that it lost the focus. Forced here, so that order does not depend on timing.
pub(super) fn dismissed_before_the_focus_leaves(
    popover: &gtk::Popover,
    window: &ApplicationWindow,
) {
    assert!(window.is_active(), "the focus has not left yet");
    popover.popdown();
    assert!(!popover.get_visible());
}

/// An open popover of a button, holding an entry with text typed in it.
pub(super) fn text_form(autohide: bool) -> (Mounted, Popover, Entry) {
    let trigger = Button::with_label("Add step");
    let popover = Popover::new(&trigger, Width::Medium, "Add step");
    popover.widget.set_autohide(autohide);
    let entry = Entry::new();
    popover.frame.body.append(&entry);
    let mounted = Mounted::new(SMALL, &[trigger.upcast_ref()]);
    wait_until("the window to be active", || mounted.window.is_active());
    popover.open();
    wait_until("the popover", || popover.widget.is_mapped());
    entry.set_text("typed");
    (mounted, popover, entry)
}

#[test]
fn a_form_popover_dismissed_before_the_focus_leaves_comes_back_with_its_text() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        let (mounted, popover, entry) = text_form(false);
        dismissed_before_the_focus_leaves(&popover.widget, &mounted.window);
        let other = take_focus(&mounted.window);
        give_back(&mounted.window, &other);
        wait_until("the popover to return", || popover.widget.is_mapped());
        assert_eq!(entry.text(), "typed");
        assert!(mounted.focus_is_on(&entry), "with the focus");
        popover.close();
    });
}

#[test]
fn a_form_popover_hidden_while_its_window_keeps_the_focus_stays_closed() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        let (mounted, popover, _entry) = text_form(false);
        let trigger = popover.widget.parent().expect("the trigger");
        dismissed_before_the_focus_leaves(&popover.widget, &mounted.window);
        // The focus never leaves, so nothing is left waiting to bring it back.
        wait_until("it to be closed for good", || !popover.is_set_aside());
        wait_until("the focus to go back", || mounted.focus_is_on(&trigger));
        let other = take_focus(&mounted.window);
        give_back(&mounted.window, &other);
        wait_for_frame(&mounted.window);
        wait_for_frame(&mounted.window);
        assert!(!popover.widget.get_visible(), "no late return");
    });
}

#[test]
fn a_popover_the_app_closes_after_a_dismissal_stays_closed() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        let (mounted, popover, _entry) = text_form(false);
        // Before the focus is seen to leave, and after it left.
        for left in [false, true] {
            popover.open();
            wait_until("the popover", || popover.widget.is_mapped());
            dismissed_before_the_focus_leaves(&popover.widget, &mounted.window);
            let other = left.then(|| take_focus(&mounted.window));
            popover.close();
            assert!(!popover.is_set_aside(), "closed at once");
            let other = other.unwrap_or_else(|| take_focus(&mounted.window));
            give_back(&mounted.window, &other);
            wait_for_frame(&mounted.window);
            wait_for_frame(&mounted.window);
            assert!(!popover.widget.get_visible(), "left {left}: no return");
        }
    });
}

/// What a popover's owner relies on to forget its form: one call for each final close, none
/// while the popover may still come back.
#[test]
fn an_owner_hears_of_each_final_close_of_a_popover_once() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        let (mounted, popover, _entry) = text_form(false);
        let trigger = popover.widget.parent().expect("the trigger");
        let heard = Rc::new(Cell::new(0));
        let count = heard.clone();
        popover.connect_dismissed(move || count.set(count.get() + 1));
        let reopen = || {
            popover.open();
            wait_until("the popover", || popover.widget.is_mapped());
        };
        let away = || {
            let other = take_focus(&mounted.window);
            give_back(&mounted.window, &other);
        };
        popover.close();
        popover.close();
        assert_eq!(heard.get(), 1, "closed by the app");
        // Dismissed, then back: not closed.
        reopen();
        dismissed_before_the_focus_leaves(&popover.widget, &mounted.window);
        away();
        wait_until("the popover to return", || popover.widget.is_mapped());
        assert_eq!(heard.get(), 1, "set aside");
        // Dismissed, then closed by the app.
        dismissed_before_the_focus_leaves(&popover.widget, &mounted.window);
        popover.close();
        assert_eq!(heard.get(), 2, "closed while set aside");
        // Hidden while the window keeps the focus.
        reopen();
        dismissed_before_the_focus_leaves(&popover.widget, &mounted.window);
        wait_until("it to be closed for good", || !popover.is_set_aside());
        assert_eq!(heard.get(), 3, "no focus loss");
        // What it opened beside is gone when the window returns.
        reopen();
        dismissed_before_the_focus_leaves(&popover.widget, &mounted.window);
        trigger.set_visible(false);
        away();
        wait_until("the return to be given up", || !popover.is_set_aside());
        assert!(!popover.widget.get_visible());
        assert_eq!(heard.get(), 4, "nothing to come back to");
    });
}

/// Run the Escape shortcut `widget`'s controllers carry, as the key press would.
fn escape(widget: &impl IsA<gtk::Widget>) -> bool {
    let widget = widget.as_ref();
    let controllers = widget.observe_controllers();
    for index in 0..controllers.n_items() {
        let Some(controller) = controllers
            .item(index)
            .and_then(|item| item.downcast::<gtk::ShortcutController>().ok())
        else {
            continue;
        };
        for position in 0..controller.n_items() {
            let Some(shortcut) = controller
                .item(position)
                .and_then(|item| item.downcast::<gtk::Shortcut>().ok())
            else {
                continue;
            };
            if shortcut
                .trigger()
                .is_some_and(|trigger| trigger.to_str() == "Escape")
            {
                return shortcut.action().is_some_and(|action| {
                    action.activate(gtk::ShortcutActionFlags::empty(), widget, None)
                });
            }
        }
    }
    false
}

/// Send `key` to every key controller of `widget`, as a key press would; true when one took it.
fn press(widget: &impl IsA<gtk::Widget>, key: gtk::gdk::Key, shift: bool) -> bool {
    use gtk::glib::translate::IntoGlib;
    let modifiers = if shift {
        gtk::gdk::ModifierType::SHIFT_MASK
    } else {
        gtk::gdk::ModifierType::empty()
    };
    let controllers = widget.as_ref().observe_controllers();
    (0..controllers.n_items())
        .filter_map(|index| {
            controllers
                .item(index)?
                .downcast::<gtk::EventControllerKey>()
                .ok()
        })
        .any(|controller| {
            controller.emit_by_name::<bool>("key-pressed", &[&key.into_glib(), &0u32, &modifiers])
        })
}

fn labels(widget: &impl IsA<gtk::Widget>) -> Vec<String> {
    descendants_of::<Label>(widget.as_ref())
        .iter()
        .map(|label| label.text().to_string())
        .collect()
}

/// A popover whose body holds `rows` buttons, opened from a button at the top left.
fn long_popover(rows: usize) -> (Button, Button, Popover, Vec<Button>, Button) {
    let trigger = Button::with_label("Open");
    let other = Button::with_label("Elsewhere");
    let popover = Popover::new(&trigger, Width::Medium, "Shortcut key reference");
    popover.set_subtitle("Names are case-insensitive.");
    let buttons: Vec<Button> = (0..rows)
        .map(|n| {
            let button = Button::with_label(&format!("Row {n}"));
            popover.frame.body.append(&button);
            button
        })
        .collect();
    let primary = Button::with_label("Add");
    primary.add_css_class("suggested-action");
    let cancel = popover.frame.footer.cancel("Cancel");
    popover.frame.footer.primary(&primary);
    let shut = popover.clone();
    cancel.connect_clicked(move |_| shut.close());
    (trigger, other, popover, buttons, primary)
}

#[test]
fn a_popover_takes_the_focus_and_gives_it_back_on_escape() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        let (trigger, other, popover, rows, _primary) = long_popover(3);
        let mounted = Mounted::new(SMALL, &[trigger.upcast_ref(), other.upcast_ref()]);
        trigger.grab_focus();
        popover.open();
        wait_until("the popover", || popover.widget.is_mapped());
        assert!(mounted.focus_is_on(&rows[0]), "focus goes in");
        assert_eq!(popover.widget.parent().as_ref(), Some(trigger.upcast_ref()));
        assert_label(&popover.widget, "Shortcut key reference");
        assert!(!popover.widget.has_arrow() && popover.widget.is_autohide());
        assert!(escape(&popover.widget), "Escape is handled");
        wait_until("it to close", || !popover.widget.is_mapped());
        wait_until("the focus to come back", || mounted.focus_is_on(&trigger));

        // The focus goes back where it was, which need not be the trigger.
        other.grab_focus();
        popover.open();
        wait_until("the popover", || popover.widget.is_mapped());
        popover.close();
        wait_until("the focus to come back where the user was", || {
            mounted.focus_is_on(&other)
        });

        // A popover kept open for a file chooser still closes on Escape.
        popover.widget.set_autohide(false);
        popover.open();
        wait_until("the popover", || popover.widget.is_mapped());
        assert!(escape(&popover.widget));
        wait_until("it to close", || !popover.widget.is_mapped());
    });
}

#[test]
fn a_popover_has_a_title_a_cancel_with_esc_and_one_primary() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        for (width, pixels) in [
            (Width::Small, 260),
            (Width::Medium, 340),
            (Width::Large, 400),
        ] {
            let trigger = Button::with_label("Open");
            let popover = Popover::new(&trigger, width, "Add step");
            popover
                .frame
                .body
                .append(&Label::new(Some("A short body.")));
            let cancel = popover.frame.footer.cancel("Cancel");
            let primary = Button::with_label("Add");
            popover.frame.footer.primary(&primary);
            let _mounted = Mounted::new(SMALL, &[trigger.upcast_ref()]);
            popover.open();
            wait_until("the popover", || popover.widget.is_mapped());
            wait_for_frame(&popover.widget);
            // The 1px edge of the popover completes the width.
            assert_eq!(popover.frame.root.width() + 2, pixels, "{width:?}");
            assert_eq!(popover.frame.header.title.text(), "Add step");
            assert!(!popover.frame.header.subtitle.is_visible(), "none given");
            assert_eq!(
                popover.frame.header.title.accessible_role(),
                gtk::AccessibleRole::Heading
            );
            assert_eq!(labels(&cancel), ["Cancel", "Esc"]);
            assert_eq!(
                cancel.next_sibling().as_ref(),
                Some(primary.upcast_ref()),
                "Cancel first, the primary last"
            );
            popover.close();
        }
    });
}

#[test]
fn a_long_popover_stays_inside_the_smallest_window_and_scrolls() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        let (trigger, _, popover, _, primary) = long_popover(40);
        let mounted = Mounted::new(SMALL, &[trigger.upcast_ref()]);
        popover.open();
        wait_until("the popover", || popover.widget.is_mapped());
        wait_for_frame(&popover.widget);
        let below = mounted.window.height()
            - trigger.compute_bounds(&mounted.window).unwrap().height() as i32;
        assert!(
            popover.frame.root.height() <= below,
            "{} tall with {below} below the trigger",
            popover.frame.root.height()
        );
        assert_eq!(popover.widget.position(), gtk::PositionType::Bottom);
        let adjustment = popover.frame.scroller.vadjustment();
        assert!(
            adjustment.upper() > adjustment.page_size(),
            "the body scrolls"
        );
        // The action row stays in view under the scrolling body.
        let bounds = primary.compute_bounds(&popover.frame.root).unwrap();
        assert!(bounds.y() + bounds.height() <= popover.frame.root.height() as f32);
        popover.close();

        // A trigger at the foot of the window opens it upwards, over no part of the trigger.
        let spacer = GtkBox::new(Orientation::Vertical, 0);
        spacer.set_size_request(-1, SMALL.1 - 60);
        let (trigger, _, popover, _, _) = long_popover(40);
        let _mounted = Mounted::new(SMALL, &[spacer.upcast_ref(), trigger.upcast_ref()]);
        popover.open();
        wait_until("the popover", || popover.widget.is_mapped());
        assert_eq!(popover.widget.position(), gtk::PositionType::Top);
        wait_for_frame(&popover.widget);
        let above = trigger.compute_bounds(&_mounted.window).unwrap().y() as i32;
        assert!(popover.frame.root.height() <= above);
        popover.close();
    });
}

#[test]
fn tab_stays_inside_a_popover() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        let (trigger, other, popover, rows, primary) = long_popover(2);
        popover.widget.set_autohide(false);
        let mounted = Mounted::new(SMALL, &[trigger.upcast_ref(), other.upcast_ref()]);
        popover.open();
        wait_until("the popover", || popover.widget.is_mapped());
        assert!(
            mounted.focus_is_on(&rows[0]),
            "focus goes in without autohide too"
        );
        // Row 0, Row 1, Cancel, Add and round again.
        let mut visited = Vec::new();
        for _ in 0..4 {
            assert!(press(&popover.widget, gtk::gdk::Key::Tab, false));
            assert!(mounted.focus_is_on(&popover.widget), "Tab stays in");
            visited.push(mounted.focus().unwrap());
        }
        assert_eq!(visited[0], *rows[1].upcast_ref::<gtk::Widget>());
        assert_eq!(visited[2], *primary.upcast_ref::<gtk::Widget>());
        assert_eq!(visited[3], *rows[0].upcast_ref::<gtk::Widget>(), "it wraps");
        assert!(press(&popover.widget, gtk::gdk::Key::ISO_Left_Tab, true));
        assert!(
            mounted.focus_is_on(&primary),
            "Shift+Tab goes round backwards"
        );
        popover.close();
    });
}

#[test]
fn a_popover_can_point_at_a_widget_inside_its_parent() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        let column = GtkBox::new(Orientation::Vertical, 8);
        column.append(&Label::new(Some("Above")));
        let anchor = Button::with_label("Add step");
        anchor.set_halign(gtk::Align::End);
        column.append(&anchor);
        let spacer = GtkBox::new(Orientation::Vertical, 0);
        spacer.set_size_request(700, 200);
        column.append(&spacer);
        let popover = Popover::new(&column, Width::Medium, "Add step");
        popover.set_title("Edit step");
        popover.set_anchor(&anchor);
        popover.set_side(gtk::PositionType::Left);
        let row = Button::with_label("Row");
        popover.frame.body.append(&row);
        let mounted = Mounted::new(SMALL, &[column.upcast_ref()]);
        anchor.grab_focus();
        popover.open();
        wait_until("the popover", || popover.widget.is_mapped());
        assert_eq!(popover.widget.parent().as_ref(), Some(column.upcast_ref()));
        assert_label(&popover.widget, "Edit step");
        assert_eq!(popover.frame.header.title.text(), "Edit step");
        let (set, pointing) = popover.widget.pointing_to();
        let bounds = anchor.compute_bounds(&column).unwrap();
        assert!(set, "it points at the anchor, not at its parent");
        assert_eq!(
            (
                pointing.x(),
                pointing.y(),
                pointing.width(),
                pointing.height()
            ),
            (
                bounds.x() as i32,
                bounds.y() as i32,
                bounds.width() as i32,
                bounds.height() as i32
            )
        );
        assert_eq!(popover.widget.position(), gtk::PositionType::Left);
        popover.close();
        wait_until("the focus to come back", || mounted.focus_is_on(&anchor));
    });
}

#[test]
fn tab_in_a_popover_opened_from_another_stays_in_the_inner_one() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        let trigger = Button::with_label("Open");
        let outer = Popover::new(&trigger, Width::Medium, "Outer");
        outer.widget.set_autohide(false);
        let link = Button::with_label("Key names");
        let after = Button::with_label("After");
        outer.frame.body.append(&link);
        outer.frame.body.append(&after);
        let inner = Popover::new(&link, Width::Small, "Inner");
        let first = Button::with_label("First");
        let second = Button::with_label("Second");
        inner.frame.body.append(&first);
        inner.frame.body.append(&second);
        let mounted = Mounted::new(SMALL, &[trigger.upcast_ref()]);
        outer.open();
        wait_until("the outer one", || outer.widget.is_mapped());
        inner.open();
        wait_until("the inner one", || inner.widget.is_mapped());
        assert!(mounted.focus_is_on(&first));
        // The outer popover's Tab handler sees the key first, on its way down.
        assert!(
            !press(&outer.widget, gtk::gdk::Key::Tab, false),
            "not its Tab"
        );
        assert!(press(&inner.widget, gtk::gdk::Key::Tab, false));
        assert!(mounted.focus_is_on(&second));
        assert!(press(&inner.widget, gtk::gdk::Key::Tab, false));
        assert!(mounted.focus_is_on(&first), "round inside the inner one");
        // Closing the inner one leaves the outer one open.
        assert!(escape(&inner.widget));
        wait_until("the inner one to close", || !inner.widget.is_mapped());
        wait_until("the focus to return", || mounted.focus_is_on(&link));
        assert!(outer.widget.is_mapped());
        outer.close();
    });
}

#[test]
fn a_field_can_put_a_unit_beside_its_control_and_an_error_line_stands_alone() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        let entry = Entry::new();
        let unit = gtk::DropDown::from_strings(&["ms", "s"]);
        let field = Field::with_suffix("How long to wait (10 ms to 60 s)", &entry, &unit);
        let line = ErrorLine::new();
        let column = GtkBox::new(Orientation::Vertical, 8);
        column.append(&field.root);
        column.append(&line.root);
        let _mounted = Mounted::new(SMALL, &[column.upcast_ref()]);
        assert_eq!(
            entry.next_sibling().as_ref(),
            Some(unit.upcast_ref()),
            "one row"
        );
        assert_eq!(
            field.label.mnemonic_widget().as_ref(),
            Some(entry.upcast_ref())
        );
        field.set_error(Some("a wait must last 10 ms to 60 seconds"));
        wait_for_frame(&column);
        let top = |widget: &gtk::Widget| widget.compute_bounds(&column).unwrap().y();
        assert!(
            top(field.error.upcast_ref()) > top(unit.upcast_ref()),
            "under both"
        );
        assert!(entry.has_css_class("overlay-invalid"));

        assert!(!line.root.get_visible());
        line.set(Some("Step 3: Unsupported physical key"));
        assert!(line.root.get_visible());
        assert_eq!(line.message.text(), "Step 3: Unsupported physical key");
        assert_eq!(line.message.accessible_role(), gtk::AccessibleRole::Alert);
        assert_eq!(
            descendants_of::<gtk::Image>(line.root.upcast_ref()).len(),
            1
        );
        line.set(None);
        assert!(!line.root.get_visible() && line.message.text().is_empty());
    });
}

#[test]
fn overlays_follow_the_gtk_motion_setting() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        let settings = gtk::Settings::default().unwrap();
        let trigger = Button::with_label("Open");
        settings.set_gtk_enable_animations(false);
        let popover = Popover::new(&trigger, Width::Small, "Still");
        let dialog = Dialog::task(None, "Still");
        assert!(!popover.widget.has_css_class("motion-enabled"));
        assert!(!dialog.window.has_css_class("motion-enabled"));
        settings.set_gtk_enable_animations(true);
        assert!(popover.widget.has_css_class("motion-enabled"));
        assert!(dialog.window.has_css_class("motion-enabled"));
        settings.set_gtk_enable_animations(false);
        popover.widget.unparent();
        dialog.window.destroy();
    });
}

/// The step row menu of the multi action, as the boards draw it.
fn step_menu() -> (Button, Popover, Vec<Button>) {
    let trigger = Button::with_label("Step 1 options");
    let row = |icon, caption, unavailable, destructive| {
        menu::row(&menu::Row {
            icon,
            caption,
            hint: (caption == "Edit step").then_some("Enter"),
            unavailable,
            destructive,
        })
    };
    let rows = vec![
        row(
            "go-up-symbolic",
            "Move up",
            Some("Already the first step."),
            false,
        ),
        row("go-down-symbolic", "Move down", None, false),
        row("document-edit-symbolic", "Edit step", None, false),
        row("user-trash-symbolic", "Remove step", None, true),
    ];
    let menu = menu::menu(
        &trigger,
        "Step options",
        Some("Step 1 · Wait 500 ms"),
        &[&rows[..3], &rows[3..]],
    );
    (trigger, menu, rows)
}

#[test]
fn a_menu_row_says_why_it_cannot_be_used_and_names_its_shortcut() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        let (trigger, popover, rows) = step_menu();
        let _mounted = Mounted::new(SMALL, &[trigger.upcast_ref()]);
        popover.open();
        wait_until("the menu", || popover.widget.is_mapped());
        wait_for_frame(&popover.widget);
        assert!(!rows[0].is_sensitive(), "it cannot be used");
        assert_eq!(labels(&rows[0]), ["Move up", "Already the first step."]);
        assert!(gtk::test_accessible_has_property(
            &rows[0],
            gtk::AccessibleProperty::Description
        ));
        assert_eq!(labels(&rows[1]), ["Move down"]);
        assert_eq!(labels(&rows[2]), ["Edit step", "Enter"]);
        assert!(descendants_of::<Label>(rows[2].upcast_ref())[1].has_css_class("key-hint"));
        assert!(rows[3].has_css_class("destructive"));
        for row in &rows {
            assert_eq!(row.accessible_role(), gtk::AccessibleRole::MenuItem);
            assert!(descendants_of::<gtk::Image>(row.upcast_ref()).len() == 1);
            assert_label(row, &labels(row)[0]);
        }
        let row_height = |row: &Button| row.measure(Orientation::Vertical, -1).0;
        assert_eq!(row_height(&rows[1]), 38, "rows are 38px");
        assert!(row_height(&rows[0]) > 38, "the reason has its own line");
        assert!(labels(&popover.widget).contains(&"Step 1 · Wait 500 ms".to_owned()));
        assert!(
            !popover.frame.header.root.is_visible(),
            "a menu has no header"
        );
        assert!(!popover.frame.footer.root.is_visible(), "nor an action row");
        popover.close();
    });
}

#[test]
fn a_menu_moves_with_the_arrows_and_closes_when_a_row_is_taken() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        let (trigger, popover, rows) = step_menu();
        let taken = Rc::new(Cell::new(0));
        let count = taken.clone();
        rows[2].connect_clicked(move |_| count.set(count.get() + 1));
        let mounted = Mounted::new(SMALL, &[trigger.upcast_ref()]);
        // The arrows move from the row that `has_focus`, which only an active window has; a
        // Wayland compositor activates it a moment after its first frame.
        wait_until("the window to be active", || mounted.window.is_active());
        trigger.grab_focus();
        popover.open();
        wait_until("the menu", || popover.widget.is_mapped());
        assert!(
            mounted.focus_is_on(&rows[1]),
            "the first row that can be used"
        );
        let body = popover.frame.body.clone();
        for (key, expected) in [
            (gtk::gdk::Key::Down, 2),
            (gtk::gdk::Key::Down, 3),
            (gtk::gdk::Key::Down, 1),
            (gtk::gdk::Key::Up, 3),
            (gtk::gdk::Key::Home, 1),
            (gtk::gdk::Key::End, 3),
        ] {
            assert!(press(&body, key, false));
            assert!(mounted.focus_is_on(&rows[expected]), "{key:?}");
        }
        rows[2].emit_clicked();
        wait_until("it to close", || !popover.widget.is_mapped());
        assert_eq!(taken.get(), 1);
        wait_until("the focus to come back", || mounted.focus_is_on(&trigger));
    });
}

/// A pointer press hides the focus ring. The keys a popover handles itself must bring it back,
/// or the keyboard moves a selection nobody can see.
#[test]
fn moving_with_the_keyboard_shows_the_focus_ring() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        let (trigger, popover, _rows) = step_menu();
        let mounted = Mounted::new(SMALL, &[trigger.upcast_ref()]);
        popover.open();
        wait_until("the menu", || popover.widget.is_mapped());
        for (widget, key) in [
            (
                popover.frame.body.upcast_ref::<gtk::Widget>(),
                gtk::gdk::Key::Down,
            ),
            (popover.widget.upcast_ref(), gtk::gdk::Key::Tab),
        ] {
            gtk::prelude::GtkWindowExt::set_focus_visible(&mounted.window, false);
            assert!(press(widget, key, false));
            assert!(
                gtk::prelude::GtkWindowExt::gets_focus_visible(&mounted.window),
                "no ring after {key:?}"
            );
        }
        popover.close();
    });
}

#[test]
fn a_field_has_its_label_above_and_its_error_below() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        let entry = Entry::new();
        let field = Field::new("How long to wait (10 ms to 60 s)", &entry);
        field.set_help(Some("The next step starts once this pause ends."));
        let _mounted = Mounted::new(SMALL, &[field.root.upcast_ref()]);
        let top = |widget: &gtk::Widget| widget.compute_bounds(&field.root).unwrap().y();
        assert!(top(field.label.upcast_ref()) < top(entry.upcast_ref()));
        assert_eq!(
            field.label.mnemonic_widget().as_ref(),
            Some(entry.upcast_ref())
        );
        assert!(gtk::test_accessible_has_relation(
            &entry,
            gtk::AccessibleRelation::LabelledBy
        ));
        assert!(!field.error.is_visible());
        let invalid = || gtk::test_accessible_has_state(&entry, gtk::AccessibleState::Invalid);
        assert!(!invalid());

        field.set_error(Some("Step 1: a wait must last 10 ms to 60 seconds"));
        wait_for_frame(&field.root);
        assert!(field.error.is_visible());
        assert_eq!(
            field.message.text(),
            "Step 1: a wait must last 10 ms to 60 seconds"
        );
        assert_eq!(field.message.accessible_role(), gtk::AccessibleRole::Alert);
        assert!(
            top(field.error.upcast_ref()) > top(entry.upcast_ref()),
            "below"
        );
        assert!(
            descendants_of::<gtk::Image>(field.error.upcast_ref()).len() == 1,
            "never colour alone"
        );
        assert!(entry.has_css_class("overlay-invalid") && invalid());

        field.set_error(None);
        assert!(!field.error.is_visible());
        assert!(!entry.has_css_class("overlay-invalid") && !invalid());
    });
}

#[test]
fn a_note_says_it_in_words_beside_a_16px_icon() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        let tones = [
            (Tone::Neutral, "dialog-information-symbolic"),
            (Tone::Info, "dialog-information-symbolic"),
            (Tone::Success, "object-select-symbolic"),
            (Tone::Warning, "dialog-warning-symbolic"),
            (Tone::Error, "dialog-error-symbolic"),
        ];
        for (tone, icon) in tones {
            let note = Note::new(tone, Some("Replacing"), "It swaps the files.");
            let _mounted = Mounted::new(SMALL, &[note.root.upcast_ref()]);
            assert_eq!(note.icon.icon_name().as_deref(), Some(icon), "{tone:?}");
            assert_eq!(note.icon.pixel_size(), 16);
            assert_eq!(labels(&note.root), ["Replacing", "It swaps the files."]);
            let x = |widget: &gtk::Widget| widget.compute_bounds(&note.root).unwrap().x();
            assert!(x(note.icon.upcast_ref()) < x(note.title.upcast_ref()));
            assert_eq!(
                note.root.accessible_role(),
                if tone == Tone::Error {
                    gtk::AccessibleRole::Alert
                } else {
                    gtk::AccessibleRole::Note
                }
            );
        }
        let plain = Note::new(Tone::Info, None, "Saved to disk.");
        assert!(!plain.title.is_visible());
        assert_eq!(plain.root.accessible_role(), gtk::AccessibleRole::Status);

        // A busy note spins in place of the icon and can carry an action.
        let busy = Note::busy("Checking the plugin…");
        let cancel = Button::with_label("Cancel");
        busy.add_action(&cancel);
        let _mounted = Mounted::new(SMALL, &[busy.root.upcast_ref()]);
        assert!(!busy.icon.is_visible() && busy.spinner.is_visible());
        assert!(busy.spinner.is_spinning());
        assert!(cancel.is_ancestor(&busy.root));

        // A note can be dismissed, and goes.
        let note = Note::new(Tone::Error, None, "The tray could not start.");
        let dismiss = note.dismiss_button();
        assert_label(&dismiss, "Dismiss");
        dismiss.emit_clicked();
        assert!(!note.root.is_visible());
    });
}

#[test]
fn a_label_becomes_a_note_where_it_stands() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        let column = GtkBox::new(Orientation::Vertical, 8);
        let before = Label::new(Some("Before"));
        let label = Label::new(Some("Base is the fallback profile."));
        label.add_css_class("profile-note");
        let after = Label::new(Some("After"));
        for widget in [&before, &label, &after] {
            column.append(widget);
        }
        let row = crate::ui::overlay::note_around(Tone::Info, &label);
        assert_eq!(before.next_sibling().as_ref(), Some(row.upcast_ref()));
        assert_eq!(row.next_sibling().as_ref(), Some(after.upcast_ref()));
        assert!(row.has_css_class("overlay-note") && row.has_css_class("info"));
        assert!(
            !label.has_css_class("profile-note"),
            "no box inside the box"
        );
        let icon = row
            .first_child()
            .and_downcast::<gtk::Image>()
            .expect("icon");
        assert_eq!(icon.pixel_size(), 16);
        assert_eq!(icon.next_sibling().as_ref(), Some(label.upcast_ref()));
        label.set_visible(false);
        assert!(!row.get_visible(), "the note goes with its words");
    });
}

/// Every class the app draws a note with.
const NOTE_CLASSES: [&[&str]; 11] = [
    &["plugin-callout"],
    &["plugin-callout", "info"],
    &["plugin-callout", "warning"],
    &["plugin-callout", "error"],
    &["profile-note"],
    &["page-guide"],
    &["overlay-note", "neutral"],
    &["overlay-note", "info"],
    &["overlay-note", "success"],
    &["overlay-note", "warning"],
    &["overlay-note", "error"],
];

/// The user's correction: no note has an accent stripe down its left side, in either theme,
/// neither as a wider border nor as a shadow drawn inside it.
#[test]
fn no_note_has_a_stripe_down_its_left_side() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        let settings = gtk::Settings::default().unwrap();
        let theme = settings.gtk_theme_name();
        let was_dark = settings.is_gtk_application_prefer_dark_theme();
        // Each note sits in a plain box, which is what gets drawn: a widget's own size is only
        // its content box, without the edge under test.
        let notes: Vec<(GtkBox, GtkBox)> = NOTE_CLASSES
            .iter()
            .map(|classes| {
                let note = GtkBox::new(Orientation::Vertical, 0);
                for class in *classes {
                    note.add_css_class(class);
                }
                note.set_size_request(160, 56);
                let holder = GtkBox::new(Orientation::Vertical, 0);
                holder.append(&note);
                (holder, note)
            })
            .collect();
        let column = GtkBox::new(Orientation::Vertical, 2);
        notes.iter().for_each(|(holder, _)| column.append(holder));
        let mounted = Mounted::new((600, 700), &[column.upcast_ref()]);
        for (name, dark) in [("Adwaita-dark", true), ("Adwaita", false)] {
            settings.set_gtk_theme_name(Some(name));
            settings.set_gtk_application_prefer_dark_theme(dark);
            wait_for_frame(&mounted.window);
            for ((holder, note), classes) in notes.iter().zip(NOTE_CLASSES) {
                let border = note.style_context().border();
                assert_eq!(
                    [border.left(), border.right(), border.top(), border.bottom()],
                    [1; 4],
                    "{classes:?} in {name}"
                );
                let edges = note.compute_bounds(holder).expect("note bounds");
                let texture = rendered_texture(&mounted.window, holder);
                let (width, height) = (texture.width() as usize, texture.height() as usize);
                let mut pixels = vec![0; width * height * 4];
                texture.download(&mut pixels, width * 4);
                let row = (edges.y() + edges.height() / 2.0) as usize;
                let at = |x: f32| {
                    let start = (row * width + x as usize) * 4;
                    <[u8; 4]>::try_from(&pixels[start..start + 4]).unwrap()
                };
                // Just inside each side edge, the fill is the same.
                for inset in 1..5_u8 {
                    let inset = f32::from(inset);
                    assert_eq!(
                        at(edges.x() + inset),
                        at(edges.x() + edges.width() - 1.0 - inset),
                        "{classes:?} in {name}: {inset}px from the edge"
                    );
                }
            }
        }
        settings.set_gtk_theme_name(theme.as_deref());
        settings.set_gtk_application_prefer_dark_theme(was_dark);
    });
}

fn delete_page() -> Decision<'static> {
    Decision {
        title: "Delete page \u{201c}Streaming\u{201d}?",
        detail: "Its folders, bindings and artwork go with it. This cannot be undone.",
        confirm: "Delete page",
        tone: Tone::Error,
        icon: "user-trash-symbolic",
    }
}

#[test]
fn a_decision_names_its_target_and_starts_on_cancel() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        let mounted = Mounted::new(SMALL, &[Label::new(Some("App")).upcast_ref()]);
        let dialog = delete_page().dialog(Some(mounted.window.upcast_ref()));
        let answers = Rc::new(RefCell::new(Vec::new()));
        let seen = answers.clone();
        dialog.connect_response(move |dialog, response| {
            seen.borrow_mut().push(response);
            dialog.close();
        });
        dialog.present();
        wait_for_frame(&dialog);
        assert!(dialog.is_modal());
        assert_eq!(dialog.accessible_role(), gtk::AccessibleRole::AlertDialog);
        assert_eq!(
            dialog.title().as_deref(),
            Some("Delete page \u{201c}Streaming\u{201d}?")
        );
        let shown = labels(&dialog);
        assert!(shown.contains(&"Delete page \u{201c}Streaming\u{201d}?".to_owned()));
        assert!(shown.iter().any(|text| text.ends_with("cannot be undone.")));
        let buttons = descendants_of::<Button>(dialog.upcast_ref());
        let named = |caption: &str| {
            buttons
                .iter()
                .find(|button| {
                    labels(*button).first().map(String::as_str) == Some(caption)
                        || button.label().as_deref() == Some(caption)
                })
                .unwrap_or_else(|| panic!("no button {caption}"))
                .clone()
        };
        let (cancel, confirm) = (named("Cancel"), named("Delete page"));
        assert_eq!(labels(&cancel), ["Cancel", "Esc"]);
        assert!(confirm.has_css_class("destructive-action"));
        assert!(!confirm.has_css_class("suggested-action"));
        let focus = gtk::prelude::GtkWindowExt::focus(&dialog).expect("a focused button");
        assert!(
            focus == *cancel.upcast_ref::<gtk::Widget>(),
            "Cancel has the focus"
        );
        assert_eq!(
            dialog.default_widget().as_ref(),
            Some(cancel.upcast_ref()),
            "Enter cancels"
        );
        // Tab goes round inside the dialog and reaches both buttons.
        let mut reached = Vec::new();
        for _ in 0..6 {
            dialog.emit_by_name::<()>("move-focus", &[&gtk::DirectionType::TabForward]);
            let focus = gtk::prelude::GtkWindowExt::focus(&dialog).expect("focus kept");
            assert!(focus.is_ancestor(&dialog), "Tab stays in");
            reached.push(focus);
        }
        assert!(reached.contains(cancel.upcast_ref()) && reached.contains(confirm.upcast_ref()));
        // Escape is GTK's dialog dismissal: never the destructive answer.
        dialog.emit_by_name::<()>("close", &[]);
        wait_until("the answer", || !answers.borrow().is_empty());
        assert_eq!(*answers.borrow(), [ResponseType::DeleteEvent]);
    });
}

#[test]
fn dialogs_stay_inside_the_smallest_window() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        let mounted = Mounted::new(SMALL, &[Label::new(Some("App")).upcast_ref()]);
        let parent = mounted.window.upcast_ref::<gtk::Window>();
        let detail = "One binding goes with it.\n".repeat(40);
        let decision = Decision {
            detail: &detail,
            ..delete_page()
        }
        .dialog(Some(parent));
        decision.present();
        wait_for_frame(&decision);
        assert!(
            decision.height() <= SMALL.1,
            "decision: {}",
            decision.height()
        );
        decision.close();

        let task = Dialog::task(Some(parent), "Add plugin");
        for n in 0..40 {
            task.frame
                .body
                .append(&Label::new(Some(&format!("Line {n}"))));
        }
        let cancel = task.frame.footer.cancel("Close");
        task.fit();
        task.window.present();
        wait_for_frame(&task.window);
        assert!(task.window.is_modal());
        assert_eq!(task.window.transient_for().as_ref(), Some(parent));
        assert_eq!(task.frame.root.width(), TASK_WIDTH);
        let titlebar = task.window.titlebar().expect("the header is the title bar");
        assert!(titlebar.height() > 0);
        // The window's height takes in its title bar.
        assert!(
            task.window.height() <= task.height_bound() && task.height_bound() < SMALL.1,
            "task: {} within {}",
            task.window.height(),
            task.height_bound()
        );
        let adjustment = task.frame.scroller.vadjustment();
        assert!(
            adjustment.upper() > adjustment.page_size(),
            "the body scrolls"
        );
        assert!(cancel.is_mapped() && cancel.height() > 0);
        assert!(press(&task.window, gtk::gdk::Key::Escape, false));
        assert!(!task.window.is_visible(), "Escape closes it");
    });
}

/// `STREAMDECK_OVERLAY_QA_DIR=<dir>`: dark and light PNGs of the anatomy's pieces.
#[test]
fn overlay_captures_when_explicitly_requested() {
    let Some(directory) = std::env::var_os("STREAMDECK_OVERLAY_QA_DIR") else {
        return;
    };
    let directory = std::path::PathBuf::from(directory);
    std::fs::create_dir_all(&directory).unwrap();
    gtk::test_synced(move || {
        if !init_gtk_for_test() {
            return;
        }
        let settings = gtk::Settings::default().unwrap();
        for (variant, dark) in [("dark", true), ("light", false)] {
            settings.set_gtk_theme_name(Some(if dark { "Adwaita-dark" } else { "Adwaita" }));
            settings.set_gtk_application_prefer_dark_theme(dark);
            let save = |window: &gtk::Window, widget: &gtk::Widget, name: &str| {
                wait_for_frame(widget);
                rendered_texture(window, widget)
                    .save_to_png(directory.join(format!("{name}-{variant}.png")))
                    .unwrap();
            };
            // The notes and a field with an error, on the surface they sit on.
            let sheet = GtkBox::new(Orientation::Vertical, 8);
            sheet.add_css_class("overlay-body");
            sheet.set_size_request(400, -1);
            for (tone, title, message) in [
                (
                    Tone::Neutral,
                    None,
                    "Pick an application to switch here automatically.",
                ),
                (
                    Tone::Info,
                    Some("Replacing disables the plugin"),
                    "Version 1.1.0 is installed.",
                ),
                (Tone::Success, None, "Saved."),
                (
                    Tone::Warning,
                    Some("Runs as your user, not as administrator"),
                    "Read its code before you enable it.",
                ),
                (Tone::Error, None, "The tray could not start."),
            ] {
                let note = Note::new(tone, title, message);
                if tone == Tone::Error {
                    note.dismiss_button();
                }
                sheet.append(&note.root);
            }
            let busy = Note::busy("Checking the plugin…");
            busy.add_action(&Button::with_label("Cancel"));
            sheet.append(&busy.root);
            let entry = Entry::new();
            entry.set_text("90");
            let field = Field::new("How long to wait (10 ms to 60 s)", &entry);
            field.set_error(Some("Step 2: a wait must last 10 ms to 60 seconds"));
            sheet.append(&field.root);
            let mounted = Mounted::new((520, 640), &[sheet.upcast_ref()]);
            save(
                mounted.window.upcast_ref(),
                mounted.window.upcast_ref(),
                "notes",
            );
            drop(mounted);

            let (trigger, popover, _) = step_menu();
            let mounted = Mounted::new((520, 420), &[trigger.upcast_ref()]);
            popover.widget.set_autohide(false);
            popover.open();
            wait_until("the menu", || popover.widget.is_mapped());
            save(
                mounted.window.upcast_ref(),
                popover.widget.upcast_ref(),
                "menu",
            );
            popover.close();
            drop(mounted);

            let (trigger, _, popover, _, _) = long_popover(20);
            let mounted = Mounted::new(SMALL, &[trigger.upcast_ref()]);
            popover.widget.set_autohide(false);
            popover.open();
            wait_until("the popover", || popover.widget.is_mapped());
            save(
                mounted.window.upcast_ref(),
                popover.widget.upcast_ref(),
                "popover-small-window",
            );
            popover.close();

            let dialog = delete_page().dialog(Some(mounted.window.upcast_ref()));
            dialog.present();
            save(dialog.upcast_ref(), dialog.upcast_ref(), "decision");
            dialog.close();
        }
    });
}
