//! What only a Wayland compositor shows: it dismisses a popup when another window takes the
//! focus, such as the file chooser a form popover opens. A popover that does not autohide must
//! come back with what was typed once its window is active again. X11 never dismisses it, so
//! these tests are opt-in (`SDECK_WAYLAND_TESTS=1`) and need a Wayland display whose compositor
//! closes a window's popups when it loses the focus, as sway does. Use a private headless one,
//! never the desktop's. Its seat needs a keyboard, or no window ever gets the focus: a headless
//! sway without input devices has one while a virtual one is held (`wtype -s 3600000 &`).
//!
//! `SDECK_TESTS_ON_MY_DESKTOP=1` is needed too, because GTK tests refuse to start where
//! `WAYLAND_DISPLAY` is set.
//!
//!     SDECK_WAYLAND_TESTS=1 SDECK_TESTS_ON_MY_DESKTOP=1 GDK_BACKEND=wayland \
//!         cargo test --offline --bin sdeck-plus \
//!         tests::overlay_wayland_tests -- --test-threads=1
use super::dial_action_tests::catalog_row;
use super::form_popover_tests::{assert_typing_resumes, forms_fixture, FORMS};
use super::multi_action_editor_tests::{editor, Editor};
use super::overlay_tests::{give_back, take_focus, text_form, wait_until};
use super::*;
use sdeck_plus::features::{FeatureAction, MultiStep};

/// False unless the tests were asked for, on a display that can run them.
fn wayland() -> bool {
    if std::env::var_os("SDECK_WAYLAND_TESTS").is_none() {
        return false;
    }
    assert!(init_gtk_for_test(), "no display");
    let backend = gtk::gdk::Display::default().expect("display").type_();
    assert!(
        backend.name().contains("Wayland"),
        "needs a Wayland display, not {}",
        backend.name()
    );
    true
}

/// Press `key` on the private seat, as a user would.
fn press_key(key: &str) {
    let status = std::process::Command::new("wtype")
        .args(["-k", key])
        .status()
        .expect("wtype, which also holds the private seat's keyboard");
    assert!(status.success(), "wtype -k {key}");
}

/// Waits for the popover's own flag: a popover of a hidden window is not "visible" even while it
/// is still open, and GTK closes it a moment later.
fn dismissed(popover: &gtk::Popover) {
    wait_until("the compositor to dismiss the popover", || {
        !popover.get_visible()
    });
}

#[test]
fn a_form_popover_returns_after_another_window_took_the_focus() {
    run_gtk_test(|| {
        if !wayland() {
            return;
        }
        let (mounted, popover, entry) = text_form(false);
        let other = take_focus(&mounted.window);
        dismissed(&popover.widget);
        give_back(&mounted.window, &other);
        wait_until("the popover to return", || popover.widget.is_mapped());
        assert_eq!(entry.text(), "typed");
        assert!(mounted.focus_is_on(&entry), "with the focus");

        // Hiding the window, as closing to the tray does, keeps it too.
        mounted.window.set_visible(false);
        dismissed(&popover.widget);
        mounted.window.present();
        wait_until("the popover to return", || popover.widget.is_mapped());
        assert_eq!(entry.text(), "typed");
        popover.close();
    });
}

#[test]
fn a_form_popover_closed_while_it_is_away_stays_closed() {
    run_gtk_test(|| {
        if !wayland() {
            return;
        }
        let (mounted, popover, _entry) = text_form(false);
        let other = take_focus(&mounted.window);
        dismissed(&popover.widget);
        popover.close();
        give_back(&mounted.window, &other);
        assert!(!popover.widget.get_visible(), "its owner closed it");
    });
}

/// GTK handles Escape in a popover too: the app's own close must be the one that runs, or the
/// popover would be taken for dismissed by the compositor and could come back.
#[test]
fn a_real_escape_closes_a_form_popover_for_good() {
    run_gtk_test(|| {
        if !wayland() {
            return;
        }
        let (mounted, popover, _entry) = text_form(false);
        press_key("Escape");
        wait_until("Escape to close it", || !popover.widget.get_visible());
        assert!(!popover.is_set_aside(), "closed for good at once");
        let other = take_focus(&mounted.window);
        give_back(&mounted.window, &other);
        wait_for_frame(&mounted.window);
        wait_for_frame(&mounted.window);
        assert!(!popover.widget.get_visible());

        // The step form, with the focus on its action picker.
        let (editor, popover) = step_form("wayland-step-escape");
        editor.dialog().form.picker.grab_focus();
        press_key("Escape");
        wait_until("Escape to close it", || !popover.get_visible());
        assert!(!editor.dialog().popover.is_set_aside());
        let other = take_focus(&editor.window);
        give_back(&editor.window, &other);
        wait_for_frame(&editor.window);
        wait_for_frame(&editor.window);
        assert!(editor.open_popover().is_none());
        assert!(editor.saves(&Trigger::KeyPress(1)).is_empty());
    });
}

#[test]
fn an_autohide_popover_the_compositor_dismisses_stays_closed() {
    run_gtk_test(|| {
        if !wayland() {
            return;
        }
        let (mounted, popover, _entry) = text_form(true);
        let other = take_focus(&mounted.window);
        dismissed(&popover.widget);
        give_back(&mounted.window, &other);
        assert!(!popover.widget.get_visible());
    });
}

/// Every form of the window: the compositor dismisses it with the window's focus, it comes back
/// with what was typed, and a real Escape closes it for good.
#[test]
fn every_form_of_the_window_returns_with_what_was_typed() {
    run_gtk_test(|| {
        if !wayland() {
            return;
        }
        let Some(f) = forms_fixture("wayland-forms") else {
            return;
        };
        for form in &FORMS {
            let (popover, entry) = form.open_typed(&f);
            let other = take_focus(&f.window);
            dismissed(&popover);
            give_back(&f.window, &other);
            wait_until("the form to return", || popover.is_mapped());
            assert_eq!(entry.text(), "typed", "{}", form.name);
            assert_typing_resumes(&f.window, &entry, form.name);
            press_key("Escape");
            wait_until("Escape to close it", || !popover.get_visible());
            let other = take_focus(&f.window);
            give_back(&f.window, &other);
            wait_for_frame(&f.window);
            wait_for_frame(&f.window);
            assert!(!popover.get_visible(), "{}: for good", form.name);
        }
    });
}

/// The step form with a command typed, over the real editor.
fn step_form(tag: &str) -> (Editor, gtk::Popover) {
    let editor = editor(tag, |_| {}).expect("a display");
    wait_until("the window to be active", || editor.window.is_active());
    catalog_row(&editor.widgets, "Multi action").emit_clicked();
    editor.list().add_step.emit_clicked();
    let popover = editor.popover();
    wait_until("the step form", || popover.is_mapped());
    let dialog = editor.dialog();
    dialog.form.picker.set_selected(1);
    dialog.form.core.text_entry.set_text("echo typed");
    (editor, popover)
}

#[test]
fn a_step_form_survives_another_window_and_still_adds_its_step() {
    run_gtk_test(|| {
        if !wayland() {
            return;
        }
        let (editor, popover) = step_form("wayland-step");
        let other = take_focus(&editor.window);
        dismissed(&popover);
        give_back(&editor.window, &other);
        wait_until("the step form to return", || popover.is_mapped());
        let dialog = editor.dialog();
        assert_eq!(dialog.form.core.text_entry.text(), "echo typed");
        dialog.primary.emit_clicked();
        assert_eq!(editor.summaries(), ["Run echo typed"]);
        // The step is saved as it is added.
        let added = Some(Action::Feature(FeatureAction::Multi {
            steps: vec![MultiStep::Action(Action::Command("echo typed".into()))],
        }));
        let key = Trigger::KeyPress(1);
        assert_eq!(editor.saves(&key), std::slice::from_ref(&added));
        assert_eq!(editor.stored(&key), added);
    });
}

#[test]
fn a_step_form_dismissed_before_another_control_is_chosen_stays_closed() {
    run_gtk_test(|| {
        if !wayland() {
            return;
        }
        let (editor, popover) = step_form("wayland-step-away");
        let other = take_focus(&editor.window);
        dismissed(&popover);
        // Another control is chosen at once: the unfinished multi action is dropped, said so,
        // and nothing is saved.
        editor.select_key(2);
        assert_eq!(
            editor.ui().autosave.status().text(),
            "Not saved: A multi action needs 1 to 16 steps. Key 1 keeps its previous binding."
        );
        give_back(&editor.window, &other);
        assert!(editor.open_popover().is_none());
        let key = Trigger::KeyPress(1);
        assert!(editor.saves(&key).is_empty());
        assert_eq!(editor.stored(&key), None);
    });
}
