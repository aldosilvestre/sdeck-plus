//! The popovers that take typed text (OBS settings, a new profile, automatic switching, a new or
//! renamed page or folder) through the window's own ways of opening them. What was typed is not
//! lost when the window loses the focus, as when the OBS password is copied from OBS. Inside the
//! window they close as any popover: Escape, Cancel, their own action, and a click elsewhere,
//! except the click that comes back to a window that had lost the focus.
use super::overlay_tests::{dismissed_before_the_focus_leaves, give_back, take_focus, wait_until};
use super::tree_support;
use super::ui_refresh_tests::{fixture, Fixture};
use super::*;

/// What a user types; never a real secret.
const TYPED: &str = "typed";

/// A form, opened as the user opens it, and the entry the user types in.
pub(super) struct Form {
    pub(super) name: &'static str,
    open: fn(&Fixture) -> gtk::Popover,
    entry: usize,
}

impl Form {
    /// Opens it, waits for it and types in it, leaving the caret after what was typed.
    pub(super) fn open_typed(&self, f: &Fixture) -> (gtk::Popover, Entry) {
        wait_until("the window to be active", || f.window.is_active());
        let popover = (self.open)(f);
        wait_until(self.name, || popover.is_mapped());
        let entry = tree_support::entries(&popover)[self.entry].clone();
        entry.grab_focus();
        entry.set_text(TYPED);
        entry.set_position(-1);
        (popover, entry)
    }
}

fn obs(f: &Fixture) -> gtk::Popover {
    f.widgets.feature_runtime.obs_form().open();
    f.widgets.feature_runtime.obs_form().popover().clone()
}

fn new_profile(f: &Fixture) -> gtk::Popover {
    tree_support::run_new(&f.widgets.feature_runtime, "New profile…");
    f.widgets
        .feature_runtime
        .new_profile_form()
        .popover()
        .clone()
}

fn switching(f: &Fixture) -> gtk::Popover {
    tree_support::run(&f.widgets.feature_runtime, "Studio", "Automatic switching…");
    f.widgets.feature_runtime.rule_form().popover().clone()
}

fn new_page(f: &Fixture) -> gtk::Popover {
    tree_support::run_new(&f.widgets.feature_runtime, "New page in Studio");
    tree_support::name_form(&f.widgets.feature_runtime)
}

fn rename_page(f: &Fixture) -> gtk::Popover {
    tree_support::run_shown(&f.widgets.feature_runtime, "Rename page…");
    tree_support::name_form(&f.widgets.feature_runtime)
}

fn new_folder(f: &Fixture) -> gtk::Popover {
    tree_support::run_shown(&f.widgets.feature_runtime, "New folder on this page…");
    tree_support::name_form(&f.widgets.feature_runtime)
}

/// `Kit` is the folder [`forms_fixture`] adds.
fn rename_folder(f: &Fixture) -> gtk::Popover {
    tree_support::run(&f.widgets.feature_runtime, "Kit", "Rename folder…");
    tree_support::name_form(&f.widgets.feature_runtime)
}

/// The keyboard is where it was left, caret and all: what is pasted on return lands in that
/// entry (the OBS password, not in the address before it) and replaces nothing.
pub(super) fn assert_typing_resumes(window: &ApplicationWindow, entry: &Entry, form: &str) {
    let focus = gtk::prelude::GtkWindowExt::focus(window);
    assert!(
        focus.is_some_and(|focus| focus.is_ancestor(entry)),
        "{form}: the focus is back in the entry"
    );
    assert_eq!(entry.selection_bounds(), None, "{form}: nothing selected");
    assert_eq!(entry.position(), TYPED.len() as i32, "{form}: the caret");
}

pub(super) const FORMS: [Form; 7] = [
    Form {
        name: "OBS settings",
        open: obs,
        // The password, the entry copied from another window.
        entry: 1,
    },
    Form {
        name: "New profile",
        open: new_profile,
        entry: 0,
    },
    Form {
        name: "Automatic switching",
        open: switching,
        entry: 0,
    },
    Form {
        name: "New page",
        open: new_page,
        entry: 0,
    },
    Form {
        name: "Rename page",
        open: rename_page,
        entry: 0,
    },
    Form {
        name: "New folder",
        open: new_folder,
        entry: 0,
    },
    Form {
        name: "Rename folder",
        open: rename_folder,
        entry: 0,
    },
];

fn studio(store: &mut LayerStore) {
    if !store.layers().contains_key("Studio") {
        store.create("Studio").unwrap();
    }
    store.select("Studio");
}

/// The window on the profile Studio, whose page has the folder `Kit`.
pub(super) fn forms_fixture(tag: &str) -> Option<Fixture> {
    let f = fixture(tag, studio)?;
    let runtime = &f.widgets.feature_runtime;
    tree_support::run_shown(runtime, "New folder on this page…");
    tree_support::submit_name(runtime, "Kit");
    Some(f)
}

/// Lets two frames pass: a popover that was to return has returned by then.
fn frames(f: &Fixture) {
    wait_for_frame(&f.window);
    wait_for_frame(&f.window);
}

/// The window loses the focus and gets it back.
fn away_and_back(f: &Fixture) {
    let other = take_focus(&f.window);
    give_back(&f.window, &other);
    frames(f);
}

/// Escape, as the popover's shortcut takes it.
fn escape(popover: &gtk::Popover) -> bool {
    let controllers = popover.observe_controllers();
    (0..controllers.n_items())
        .filter_map(|index| {
            controllers
                .item(index)?
                .downcast::<gtk::ShortcutController>()
                .ok()
        })
        .flat_map(|controller| {
            (0..controller.n_items())
                .filter_map(move |index| controller.item(index)?.downcast::<gtk::Shortcut>().ok())
        })
        .filter(|shortcut| {
            shortcut
                .trigger()
                .is_some_and(|trigger| trigger.to_str() == "Escape")
        })
        .any(|shortcut| {
            shortcut.action().is_some_and(|action| {
                action.activate(gtk::ShortcutActionFlags::empty(), popover, None)
            })
        })
}

/// A press in the window, outside every popup, as the window's watch for open forms hears it.
fn click_elsewhere(f: &Fixture) {
    let controllers = f.window.observe_controllers();
    let watches: Vec<_> = (0..controllers.n_items())
        .filter_map(|index| {
            controllers
                .item(index)?
                .downcast::<gtk::GestureClick>()
                .ok()
        })
        .filter(|gesture| gesture.name().as_deref() == Some("form-click-elsewhere"))
        .collect();
    for gesture in watches {
        gesture.emit_by_name::<()>("pressed", &[&1i32, &4.0f64, &4.0f64]);
    }
}

#[test]
fn every_form_returns_with_what_was_typed_after_the_window_lost_the_focus() {
    run_gtk_test(|| {
        let Some(f) = forms_fixture("forms-return") else {
            return;
        };
        for form in &FORMS {
            let (popover, entry) = form.open_typed(&f);
            dismissed_before_the_focus_leaves(&popover, &f.window);
            away_and_back(&f);
            wait_until(&format!("{} to return", form.name), || popover.is_mapped());
            assert_eq!(entry.text(), TYPED, "{}", form.name);
            assert_typing_resumes(&f.window, &entry, form.name);
            assert!(escape(&popover), "{}: Escape is handled", form.name);
            assert!(!popover.is_visible(), "{}: Escape closes it", form.name);
            away_and_back(&f);
            assert!(!popover.is_visible(), "{}: for good", form.name);
        }
    });
}

#[test]
fn cancel_and_the_forms_own_action_close_a_form_for_good() {
    run_gtk_test(|| {
        let Some(f) = forms_fixture("forms-cancel") else {
            return;
        };
        for form in &FORMS {
            let (popover, _entry) = form.open_typed(&f);
            tree_support::cancel(&popover).emit_clicked();
            assert!(!popover.is_visible(), "{}: Cancel closes it", form.name);
            away_and_back(&f);
            assert!(!popover.is_visible(), "{}: for good", form.name);
        }
        // Its own action closes it, also when it was dismissed and came back before.
        let runtime = &f.widgets.feature_runtime;
        let popover = new_page(&f);
        dismissed_before_the_focus_leaves(&popover, &f.window);
        away_and_back(&f);
        wait_until("the form to return", || popover.is_mapped());
        tree_support::submit_name(runtime, "Live");
        assert!(!popover.is_visible());
        away_and_back(&f);
        assert!(!popover.is_visible(), "done with");
    });
}

#[test]
fn a_click_elsewhere_in_the_window_closes_a_form_and_what_was_typed_goes() {
    run_gtk_test(|| {
        let Some(f) = forms_fixture("forms-elsewhere") else {
            return;
        };
        for form in &FORMS {
            let (popover, _entry) = form.open_typed(&f);
            click_elsewhere(&f);
            assert!(!popover.is_visible(), "{}: closed", form.name);
            away_and_back(&f);
            assert!(!popover.is_visible(), "{}: for good", form.name);
        }
        // Cancelled, not saved: the OBS form opens with the stored settings again.
        obs(&f);
        let password =
            tree_support::entries(f.widgets.feature_runtime.obs_form().popover())[1].text();
        assert_eq!(password, "");
    });
}

#[test]
fn the_click_that_comes_back_to_the_window_leaves_the_form_open() {
    run_gtk_test(|| {
        let Some(f) = forms_fixture("forms-back") else {
            return;
        };
        for form in &FORMS {
            // A compositor that leaves the popover up.
            let (popover, entry) = form.open_typed(&f);
            away_and_back(&f);
            click_elsewhere(&f);
            assert!(popover.is_visible(), "{}: the click back", form.name);
            assert_eq!(entry.text(), TYPED, "{}", form.name);
            click_elsewhere(&f);
            assert!(!popover.is_visible(), "{}: the next one", form.name);
            // One that dismisses it: the click may come before the popover does.
            let (popover, entry) = form.open_typed(&f);
            dismissed_before_the_focus_leaves(&popover, &f.window);
            let other = take_focus(&f.window);
            give_back(&f.window, &other);
            click_elsewhere(&f);
            wait_until(&format!("{} to return", form.name), || popover.is_mapped());
            assert_eq!(entry.text(), TYPED, "{}", form.name);
            tree_support::cancel(&popover).emit_clicked();
        }
    });
}

/// The row a tree form opened beside can be gone when the window returns, for instance after the
/// focused application switched profiles: the form still returns with its text.
#[test]
fn a_form_returns_even_when_the_row_it_opened_beside_is_gone() {
    run_gtk_test(|| {
        let Some(f) = forms_fixture("forms-row-gone") else {
            return;
        };
        let row = tree_support::row(&f.widgets.feature_runtime, "Studio");
        let (popover, entry) = FORMS[2].open_typed(&f);
        dismissed_before_the_focus_leaves(&popover, &f.window);
        row.set_visible(false);
        away_and_back(&f);
        wait_until("the form to return", || popover.is_mapped());
        assert_eq!(entry.text(), TYPED);
        row.set_visible(true);
        tree_support::cancel(&popover).emit_clicked();
    });
}
