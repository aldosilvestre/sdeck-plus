//! Closing while the disk refuses writes: the user is told before anything is lost. The window,
//! its sessions and the layer worker are the production ones; the disk refuses as a user's can,
//! with a folder where layers.conf goes.
use super::action_catalog_tests::catalog_fixture;
use super::autosave_tests::Rig;
use super::model_session_tests::{start, stored_binding, wait_until, Harness};
use super::preview_model_tests::descendants_of;
use super::*;
use crate::feature_runtime::FeatureRuntime;
use sdeck_plus::{
    device_model::{PLUS, PLUS_XL},
    organization::Organization,
};

const TITLE: &str = "Close without saving?";

/// `layers.conf` made unwritable while this lives.
struct Refusing {
    path: std::path::PathBuf,
    previous: Vec<u8>,
}

impl Refusing {
    fn disk(harness: &Harness) -> Self {
        let path = harness.root(&PLUS).join("layers.conf");
        let previous = std::fs::read(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        std::fs::write(path.join("sentinel"), b"keep").unwrap();
        Self { path, previous }
    }
}

impl Drop for Refusing {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.path).unwrap();
        std::fs::write(&self.path, &self.previous).unwrap();
    }
}

/// The window with a first binding on the disk.
fn saved(tag: &str) -> Option<Harness> {
    let harness = start(tag, |_| {})?;
    harness.bind_and_save(1);
    let root = harness.root(&PLUS);
    wait_until("the first save", move || stored_binding(&root, &PLUS, 1));
    Some(harness)
}

fn type_command(harness: &Harness, key: u8, text: &str) {
    let runtime = harness.session.runtime();
    let ui = runtime.binding_ui();
    ui.select_control(ControlKind::Button, Some(key), true)
        .unwrap();
    ui.load_selected_binding(runtime.layers());
    ui.action_picker.set_selected(1);
    ui.text_entry.set_text(text);
}

/// A page under a new name is a profile of its own, with that one page.
fn new_profile(harness: &Harness, name: &str) {
    let runtime = harness.session.runtime();
    let snapshot = {
        let mut layers = runtime.layers().borrow_mut();
        layers.create(name).unwrap();
        layers.clone()
    };
    runtime.persist(snapshot);
}

/// How the question names the page of the profile "Extra": behind its profile.
const NEW_PAGE: &str = "the new page \u{201c}Extra / Page 1\u{201d}";

/// Base gets the pages "Power Menu" and two named "Music", under the layer keys "Base / Page 2"
/// to "Base / Page 4".
fn named_pages(roots: &feature_runtime::SessionRoots) {
    let root = roots.root_for(&PLUS);
    let mut layers = LayerStore::open_at(&root).unwrap();
    let mut organization = Organization::open_at(&root, &layers).unwrap();
    for name in ["Power Menu", "Music", "Music"] {
        let key = organization
            .create_page_beside(&mut layers, "Base", None)
            .unwrap();
        organization.rename_page_at(&layers, &key, name).unwrap();
    }
    layers.persist().unwrap();
    organization.persist().unwrap();
}

fn question() -> Option<gtk::Dialog> {
    gtk::Window::list_toplevels()
        .into_iter()
        .filter_map(|window| window.downcast::<gtk::Dialog>().ok())
        .find(|dialog| dialog.is_visible() && dialog.title().is_some_and(|title| title == TITLE))
}

fn asked() -> gtk::Dialog {
    wait_until("the question before closing", || question().is_some());
    question().unwrap()
}

fn said(dialog: &gtk::Dialog) -> String {
    descendants_of::<Label>(dialog.upcast_ref())
        .iter()
        .map(|label| label.text().to_string())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Wait until `session` has heard that a write failed and every write it asked for, the one
/// that closes the failure included, is answered.
fn refusal_heard(session: &FeatureRuntime) {
    let session = session.clone();
    wait_until("the refused write to be heard", move || {
        session.settled_for_close() && !session.lost_on_close().is_empty()
    });
}

/// Closing hides the window from here on, as with the tray's "keep running".
fn keep_running(harness: &Harness) {
    harness
        .app
        .add_action(&gtk::gio::SimpleAction::new_stateful(
            "keep-running",
            None,
            &true.to_variant(),
        ));
}

/// Close the window, which is held while its writes are on their way, and wait for the guard
/// to close it, which hides it.
fn close_and_wait(harness: &Harness) {
    harness.window.close();
    keep_running(harness);
    let window = harness.window.clone();
    wait_until("the window to close", move || !window.is_visible());
}

fn on_disk(harness: &Harness, key: u8) -> Option<Action> {
    LayerStore::open_at(harness.root(&PLUS))
        .unwrap()
        .binding("Base", &Trigger::KeyPress(key))
}

#[test]
fn closing_on_a_disk_that_refuses_writes_asks_and_cancel_keeps_the_edit() {
    run_gtk_test(|| {
        let Some(harness) = saved("close-refused") else {
            return;
        };
        {
            let _disk = Refusing::disk(&harness);
            type_command(&harness, 3, "make");
            harness.window.close();
            assert!(harness.window.is_visible(), "held open until it is known");
            let dialog = asked();
            assert!(said(&dialog).contains("Key 3"), "{}", said(&dialog));
            // The answer is handled as it is given: nothing is left to close the window.
            dialog.response(ResponseType::Cancel);
            assert!(harness.window.is_visible());
            assert!(question().is_none());
        }
        // The disk works again: closing saves what the form still holds and asks nothing.
        close_and_wait(&harness);
        assert!(question().is_none());
        assert_eq!(on_disk(&harness, 3), Some(Action::Command("make".into())));
    });
}

#[test]
fn close_anyway_closes_after_the_user_was_told() {
    run_gtk_test(|| {
        let Some(harness) = saved("close-anyway") else {
            return;
        };
        let _disk = Refusing::disk(&harness);
        type_command(&harness, 3, "make");
        harness.window.close();
        let dialog = asked();
        keep_running(&harness);
        dialog.response(ResponseType::Accept);
        let window = harness.window.clone();
        wait_until("the window to close", move || !window.is_visible());
        assert!(question().is_none());
    });
}

#[test]
fn quitting_after_hiding_asks_before_the_edit_is_lost() {
    run_gtk_test(|| {
        let Some(harness) = saved("close-quit") else {
            return;
        };
        keep_running(&harness);
        let _disk = Refusing::disk(&harness);
        type_command(&harness, 3, "make");
        // Hiding loses nothing: the app keeps running. It goes through at once: a guard that
        // waited to hear from the disk, or asked, would have held the window open.
        harness.window.close();
        assert!(!harness.window.is_visible());
        assert!(question().is_none());
        harness.app.activate_action("guarded-quit", None);
        let dialog = asked();
        assert!(harness.window.is_visible(), "shown under its question");
        assert!(said(&dialog).contains("Key 3"), "{}", said(&dialog));
        dialog.response(ResponseType::Cancel);
    });
}

#[test]
fn closing_names_a_page_change_the_disk_did_not_take() {
    run_gtk_test(|| {
        let Some(harness) = saved("close-page") else {
            return;
        };
        let _disk = Refusing::disk(&harness);
        new_profile(&harness, "Extra");
        refusal_heard(&harness.session.runtime());
        harness.window.close();
        let dialog = asked();
        assert!(said(&dialog).contains(NEW_PAGE), "{}", said(&dialog));
        dialog.response(ResponseType::Cancel);
    });
}

#[test]
fn closing_names_the_model_whose_edit_is_at_risk_while_another_is_shown() {
    run_gtk_test(|| {
        let Some(harness) = saved("close-other-model") else {
            return;
        };
        harness.show_model(&PLUS);
        let plus = harness.session.runtime();
        let _disk = Refusing::disk(&harness);
        type_command(&harness, 3, "make");
        harness.show_model(&PLUS_XL);
        refusal_heard(&plus);
        harness.window.close();
        let dialog = asked();
        assert!(
            said(&dialog).contains("Stream Deck +: "),
            "{}",
            said(&dialog)
        );
        dialog.response(ResponseType::Cancel);
    });
}

#[test]
fn closing_right_after_a_page_change_waits_to_hear_whether_the_disk_took_it() {
    run_gtk_test(|| {
        let Some(harness) = saved("close-page-unheard") else {
            return;
        };
        let _disk = Refusing::disk(&harness);
        new_profile(&harness, "Extra");
        // Closed before the worker's failure is heard: such a write answers only if it fails.
        harness.window.close();
        let dialog = asked();
        assert!(said(&dialog).contains(NEW_PAGE), "{}", said(&dialog));
        dialog.response(ResponseType::Cancel);
    });
}

#[test]
fn closing_tells_the_pages_of_two_new_profiles_apart() {
    run_gtk_test(|| {
        let Some(harness) = saved("close-two-profiles") else {
            return;
        };
        let _disk = Refusing::disk(&harness);
        new_profile(&harness, "Painting");
        new_profile(&harness, "Travel");
        harness.window.close();
        let dialog = asked();
        let said = said(&dialog);
        for name in ["Painting / Page 1", "Travel / Page 1"] {
            let added = format!("\u{2022} the new page \u{201c}{name}\u{201d}");
            assert!(said.contains(&added), "{added}: {said}");
        }
        dialog.response(ResponseType::Cancel);
    });
}

#[test]
fn closing_names_an_edit_whose_write_fails_after_another_key_is_shown() {
    run_gtk_test(|| {
        let Some(harness) = saved("close-moved-on") else {
            return;
        };
        let _disk = Refusing::disk(&harness);
        type_command(&harness, 3, "make");
        // Showing key 4 saves key 3; the answer arrives when its form is gone, so only the
        // failed write itself can say what closing would lose.
        let runtime = harness.session.runtime();
        let ui = runtime.binding_ui();
        ui.select_control(ControlKind::Button, Some(4), true)
            .unwrap();
        ui.load_selected_binding(runtime.layers());
        harness.window.close();
        let dialog = asked();
        assert!(said(&dialog).contains("Key 3"), "{}", said(&dialog));
        dialog.response(ResponseType::Cancel);
    });
}

#[test]
fn closing_names_a_button_text_the_disk_did_not_take() {
    run_gtk_test(|| {
        let Some(harness) = saved("close-text") else {
            return;
        };
        // The artwork cannot be written: a folder stands where its temporary file goes.
        std::fs::create_dir(harness.root(&PLUS).join("artwork.conf.tmp")).unwrap();
        let runtime = harness.session.runtime();
        let preview = runtime.preview().expect("the preview");
        key_button(&preview.key_label(2).expect("key 3")).emit_clicked();
        let editor = runtime.artwork().text_editor.borrow().upgrade();
        let field =
            descendants_of::<TextView>(editor.expect("the text form").root.upcast_ref()).remove(0);
        field.buffer().set_text("label");
        harness.window.close();
        let dialog = asked();
        assert!(
            said(&dialog).contains("the button text of Key 3"),
            "{}",
            said(&dialog)
        );
        dialog.response(ResponseType::Cancel);
    });
}

#[test]
fn closing_on_a_working_disk_asks_nothing() {
    run_gtk_test(|| {
        let Some(harness) = saved("close-healthy") else {
            return;
        };
        // A page change is written once more to be sure, then the window closes on its own.
        new_profile(&harness, "Extra");
        type_command(&harness, 3, "make");
        close_and_wait(&harness);
        assert!(question().is_none());
        assert_eq!(on_disk(&harness, 3), Some(Action::Command("make".into())));
    });
}

#[test]
fn closing_names_removed_pages_by_their_full_names() {
    run_gtk_test(|| {
        let Some(harness) = start("close-page-names", named_pages) else {
            return;
        };
        harness.bind_and_save(1);
        let root = harness.root(&PLUS);
        wait_until("the first save", move || stored_binding(&root, &PLUS, 1));
        let _disk = Refusing::disk(&harness);
        let runtime = harness.session.runtime();
        let snapshot = {
            let mut layers = runtime.layers().borrow_mut();
            for key in ["Base / Page 2", "Base / Page 4"] {
                assert!(layers.remove(key).unwrap(), "{key} is there");
            }
            layers.clone()
        };
        runtime.persist(snapshot);
        harness.window.close();
        let dialog = asked();
        let said = said(&dialog);
        // A name two pages share says which of them it is.
        for name in ["Base / Power Menu", "Base / Music (4)"] {
            let removal = format!("\u{2022} the removal of page \u{201c}{name}\u{201d}");
            assert!(said.contains(&removal), "{removal}: {said}");
        }
        assert!(!said.contains("Base / Page"), "{said}");
        dialog.response(ResponseType::Cancel);
    });
}

#[test]
fn closing_names_the_keys_of_a_swap_the_disk_did_not_take() {
    run_gtk_test(|| {
        let Some(harness) = saved("close-swap") else {
            return;
        };
        let _disk = Refusing::disk(&harness);
        assert!(harness.session.runtime().swap_keys("Base", 1, 2));
        harness.window.close();
        let dialog = asked();
        assert!(
            said(&dialog).contains("\u{2022} the swap of Key 1 and Key 2"),
            "{}",
            said(&dialog)
        );
        dialog.response(ResponseType::Cancel);
    });
}

/// The guarded window over scratch stores with its layer worker played by the test, so that a
/// write is answered only when and as the test says.
fn guarded(tag: &str, check: impl FnOnce(&Rig, &ApplicationWindow)) {
    catalog_fixture(tag, |widgets, layers, requests| {
        let app = super::harness::application();
        app.register(None::<&gtk::gio::Cancellable>).unwrap();
        let window = widgets
            .root
            .root()
            .and_downcast::<ApplicationWindow>()
            .unwrap();
        window.set_application(Some(&app));
        let sessions = Rc::new(RefCell::new(vec![widgets.feature_runtime.clone()]));
        close_guard::install(&app, &window, sessions);
        check(&Rig::new(widgets, layers, requests), &window);
    });
}

/// Gives key 3 a command whose write is on its way.
fn command_on_its_way(rig: &Rig) {
    let ui = rig.ui();
    rig.select_key(3);
    ui.action_picker.set_selected(1);
    ui.text_entry.set_text("make");
    ui.autosave.flush();
    assert!(rig.runtime().writes_pending());
}

#[test]
fn closing_while_a_write_is_never_answered_says_changes_are_still_being_saved() {
    run_gtk_test(|| {
        guarded("close-unanswered", |rig, window| {
            command_on_its_way(rig);
            window.close();
            assert!(window.is_visible(), "held until the write is heard of");
            // The guard gives up waiting and asks: nothing is known to be lost yet.
            let dialog = asked();
            assert!(
                said(&dialog).contains("\u{2022} changes that are still being saved"),
                "{}",
                said(&dialog)
            );
            dialog.response(ResponseType::Cancel);
            assert!(window.is_visible());
            rig.answer();
        });
    });
}

#[test]
fn an_edit_taken_back_while_closing_is_named_though_the_closing_write_succeeds() {
    run_gtk_test(|| {
        guarded("close-taken-back", |rig, window| {
            command_on_its_way(rig);
            // The form shows another key, so nothing of the edit stays pending in it.
            rig.select_key(4);
            window.close();
            assert!(window.is_visible());
            assert!(matches!(
                rig.requests.try_recv(),
                Ok(LayerCommand::SaveBinding(..))
            ));
            rig.runtime()
                .binding_save_answered(Err("no space left".into()));
            // The disk takes the closing write, without the edit that was taken back.
            rig.answer();
            assert_eq!(rig.stored(3), None);
            let dialog = asked();
            assert!(
                said(&dialog).contains("\u{2022} your change of Key 3"),
                "{}",
                said(&dialog)
            );
            assert!(
                said(&dialog).contains("close it again once the disk takes writes."),
                "{}",
                said(&dialog)
            );
            dialog.response(ResponseType::Cancel);
            assert!(window.is_visible());
        });
    });
}

/// Gives key 3 a command the disk refuses: it stays pending in the form that shows it.
fn refused_command(rig: &Rig) {
    command_on_its_way(rig);
    assert!(matches!(
        rig.requests.try_recv(),
        Ok(LayerCommand::SaveBinding(..))
    ));
    rig.runtime()
        .binding_save_answered(Err("no space left".into()));
    rig.answer();
}

/// Leaves the session as an import whose files cannot be read back does: switched off until the
/// application restarts, with nothing more to be written.
fn unreadable_import(rig: &Rig) {
    let root = rig.root();
    rig.runtime()
        .import_configuration(root.join("bundle.sdeck-plus.json"));
    // The worker answers in order: a write queued before the import is refused here.
    let mut imported = false;
    for command in rig.requests.try_iter() {
        match command {
            LayerCommand::SaveBinding(..) => {
                rig.runtime()
                    .binding_save_answered(Err("no space left".into()));
            }
            LayerCommand::ImportConfiguration { .. } => imported = true,
            _ => {}
        }
    }
    assert!(imported);
    // Installed, then not readable: a folder where layers.conf goes.
    std::fs::remove_file(root.join("layers.conf")).unwrap();
    std::fs::create_dir(root.join("layers.conf")).unwrap();
    assert!(!rig.runtime().complete_configuration_import(&root, Ok(None)));
}

#[test]
fn closing_after_an_import_that_cannot_be_read_back_closes_at_once() {
    run_gtk_test(|| {
        guarded("close-restart", |rig, window| {
            unreadable_import(rig);
            window.close();
            // At once: nothing is being saved, so there is nothing to wait for or to ask.
            assert!(!window.is_visible());
            assert!(question().is_none());
            assert!(
                rig.root().join("layers.conf").is_dir(),
                "nothing written over"
            );
        });
    });
}

#[test]
fn an_unwritten_edit_is_named_after_an_import_that_cannot_be_read_back() {
    run_gtk_test(|| {
        guarded("close-restart-unwritten", |rig, window| {
            // The disk refuses key 3's command, which stays pending in its form, and refuses it
            // again as the import begins.
            refused_command(rig);
            unreadable_import(rig);
            window.close();
            // Asked at once, naming only what is unwritten.
            let dialog = question().expect("the question, without waiting");
            let said = said(&dialog);
            assert!(
                said.contains(
                    "These are not in the file, so closing loses them:\n\n\u{2022} your change \
                     of Key 3\n\nCancel keeps the window open. Nothing more is saved until you \
                     restart the application."
                ),
                "{said}"
            );
            assert_eq!(
                rig.ui().autosave.status().text(),
                "The imported configuration could not be read back, so the binding was not \
                 saved. Restart the application."
            );
            assert!(window.is_visible());
            dialog.response(ResponseType::Accept);
            assert!(!window.is_visible());
            assert!(
                rig.root().join("layers.conf").is_dir(),
                "nothing written over"
            );
        });
    });
}

/// With several models, the question only says that a restart is all that helps when that is so
/// of every one of them that has something to lose.
#[test]
fn the_question_speaks_of_a_restart_only_when_no_model_could_still_save() {
    run_gtk_test(|| {
        const RESTART: &str = "Cancel keeps the window open. Nothing more is saved until you \
                               restart the application.";
        const LATER: &str = "close it again once the disk takes writes.";
        catalog_fixture("close-two-waiting", |waiting, layers, requests| {
            catalog_fixture(
                "close-two-writing",
                |writing, other_layers, other_requests| {
                    let app = super::harness::application();
                    app.register(None::<&gtk::gio::Cancellable>).unwrap();
                    let window = waiting
                        .root
                        .root()
                        .and_downcast::<ApplicationWindow>()
                        .unwrap();
                    window.set_application(Some(&app));
                    let sessions = Rc::new(RefCell::new(vec![
                        waiting.feature_runtime.clone(),
                        writing.feature_runtime.clone(),
                    ]));
                    close_guard::install(&app, &window, sessions);
                    let waiting = Rig::new(waiting, layers, requests);
                    let writing = Rig::new(writing, other_layers, other_requests);
                    // The first model keeps an edit it can never write, the second nothing.
                    refused_command(&waiting);
                    unreadable_import(&waiting);
                    window.close();
                    let dialog = asked();
                    assert!(said(&dialog).contains(RESTART), "{}", said(&dialog));
                    dialog.response(ResponseType::Cancel);
                    // The second now has an edit the disk could still take: closing tries it
                    // once more, and it is refused once more.
                    refused_command(&writing);
                    window.close();
                    assert!(matches!(
                        writing.requests.try_recv(),
                        Ok(LayerCommand::SaveBinding(..))
                    ));
                    writing
                        .runtime()
                        .binding_save_answered(Err("no space left".into()));
                    writing.answer();
                    let dialog = asked();
                    let said = said(&dialog);
                    assert_eq!(said.matches("your change of Key 3").count(), 2, "{said}");
                    assert!(said.contains(LATER), "{said}");
                    assert!(!said.contains(RESTART), "{said}");
                    dialog.response(ResponseType::Accept);
                    assert!(!window.is_visible());
                },
            );
        });
    });
}
