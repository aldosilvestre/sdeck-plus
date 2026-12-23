//! Folders in the tree: they hang from their page, are created and renamed in the name form
//! with the name checked while typing, carry Open, Link, New page, Rename and Delete in their
//! menu, and are deleted only after the question.
use super::tree_support;
use super::ui_refresh_tests::fixture;
use super::*;

/// The names of the folders that hang from `page`, as the store has them.
fn folders(widgets: &MonitorWidgets, layers: &Rc<RefCell<LayerStore>>, page: &str) -> Vec<String> {
    widgets
        .feature_runtime
        .organization_snapshot()
        .folders_on(&layers.borrow(), page)
}

/// Opens the New folder form of the Base page from its menu.
fn new_folder(widgets: &MonitorWidgets) -> gtk::Popover {
    let runtime = &widgets.feature_runtime;
    tree_support::run(runtime, "Page 1", "New folder on this page…");
    tree_support::name_form(runtime)
}

#[test]
fn a_new_folder_is_checked_while_typed_and_shows_under_its_page() {
    run_gtk_test(assert_folder_creation);
}

fn assert_folder_creation() {
    let Some(f) = fixture("folder-create", |_| {}) else {
        return;
    };
    let w = &f.widgets;
    let runtime = &w.feature_runtime;
    let owner = f.layers.borrow().active().to_owned();
    assert!(folders(w, &f.layers, &owner).is_empty());
    let form = new_folder(w);
    let entry = tree_support::entries(&form).remove(0);
    let create = tree_support::primary(&form);
    assert_eq!(entry.placeholder_text().as_deref(), Some("New folder name"));
    assert!(!create.is_sensitive(), "blank names cannot be created");
    assert!(
        tree_support::errors(&form).is_empty(),
        "blank input shows no message"
    );
    entry.set_text("Studio tools");
    assert!(create.is_sensitive());
    assert!(tree_support::errors(&form).is_empty());
    create.emit_clicked();
    // The tree shows it under its page, and the owner stays on screen.
    assert!(!form.is_visible());
    assert_eq!(folders(w, &f.layers, &owner), ["Studio tools"]);
    assert_eq!(f.layers.borrow().active(), owner);
    assert_eq!(
        tree_support::row_names(runtime)[..3],
        ["Base", "Page 1", "Studio tools"]
    );
    assert_eq!(
        tree_support::row_detail(runtime, "Studio tools"),
        "Folder · 1 page"
    );
    // Duplicate, invalid and blank names keep the button disabled.
    let form = new_folder(w);
    let entry = tree_support::entries(&form).remove(0);
    let create = tree_support::primary(&form);
    entry.set_text("Studio tools");
    assert!(!create.is_sensitive());
    assert_eq!(
        tree_support::errors(&form),
        ["A folder with this name already exists"]
    );
    entry.set_text("a/b");
    assert!(!create.is_sensitive());
    assert!(
        tree_support::errors(&form)
            .first()
            .is_some_and(|message| message.starts_with("Folder names")),
        "{:?}",
        tree_support::errors(&form)
    );
    entry.set_text("   ");
    assert!(!create.is_sensitive());
    assert!(tree_support::errors(&form).is_empty());
    // Enter creates too, and rows stay sorted.
    entry.set_text("Audio");
    entry.emit_activate();
    assert_eq!(folders(w, &f.layers, &owner), ["Audio", "Studio tools"]);
    assert_eq!(
        tree_support::row_names(runtime)[..4],
        ["Base", "Page 1", "Audio", "Studio tools"]
    );
    // Every folder command is in the folder's own menu, under its name.
    let menu = tree_support::menu_of(runtime, "Audio");
    let captions: Vec<String> = tree_support::commands(&menu)
        .into_iter()
        .map(|(caption, _)| caption)
        .collect();
    assert_eq!(
        captions,
        [
            "Open folder",
            "Link to Key 1",
            "Rename folder…",
            "New page in folder",
            "Delete folder…",
        ]
    );
}

#[test]
fn renaming_a_folder_saves_on_enter_and_cancels_on_escape() {
    run_gtk_test(assert_folder_rename);
}

fn assert_folder_rename() {
    let Some(f) = fixture("folder-rename", |_| {}) else {
        return;
    };
    let w = &f.widgets;
    let runtime = &w.feature_runtime;
    let owner = f.layers.borrow().active().to_owned();
    for name in ["Studio", "Tools"] {
        tree_support::entries(&new_folder(w))[0].set_text(name);
        tree_support::primary(&tree_support::name_form(runtime)).emit_clicked();
    }
    let rename = |folder: &str| {
        tree_support::run(runtime, folder, "Rename folder…");
        tree_support::name_form(runtime)
    };
    let form = rename("Studio");
    let entry = tree_support::entries(&form).remove(0);
    assert_eq!(entry.text(), "Studio");
    // A duplicate is reported under the field without leaving the form.
    entry.set_text("Tools");
    entry.emit_activate();
    assert_eq!(
        tree_support::errors(&form),
        ["A folder with this name already exists"]
    );
    assert!(form.is_visible());
    assert_eq!(folders(w, &f.layers, &owner), ["Studio", "Tools"]);
    entry.set_text("");
    assert_eq!(tree_support::errors(&form), ["Enter a folder name"]);
    // Enter saves a valid name.
    entry.set_text("Live");
    entry.emit_activate();
    assert!(!form.is_visible());
    assert_eq!(folders(w, &f.layers, &owner), ["Live", "Tools"]);
    tree_support::run(runtime, "Live", "Open folder");
    assert_ne!(f.layers.borrow().active(), "Base");
    tree_support::arrow(runtime, "Parent").emit_clicked();
    assert_eq!(f.layers.borrow().active(), "Base");
    // Escape closes without renaming.
    let form = rename("Tools");
    tree_support::entries(&form)[0].set_text("Other");
    assert!(escape(&form), "the form answers Escape");
    assert!(!form.is_visible());
    assert_eq!(folders(w, &f.layers, &owner), ["Live", "Tools"]);
}

/// Run the popover's Escape shortcut, as the key press would.
fn escape(popover: &gtk::Popover) -> bool {
    let controllers = popover.observe_controllers();
    (0..controllers.n_items())
        .filter_map(|index| controllers.item(index))
        .filter_map(|item| item.downcast::<gtk::ShortcutController>().ok())
        .flat_map(|controller| {
            (0..controller.n_items())
                .filter_map(|position| controller.item(position))
                .filter_map(|item| item.downcast::<gtk::Shortcut>().ok())
                .collect::<Vec<_>>()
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

#[test]
fn deleting_a_folder_asks_before_removing_it() {
    run_gtk_test(assert_folder_delete);
}

fn assert_folder_delete() {
    let Some(f) = fixture("folder-delete", |_| {}) else {
        return;
    };
    let w = &f.widgets;
    let runtime = &w.feature_runtime;
    let owner = f.layers.borrow().active().to_owned();
    tree_support::entries(&new_folder(w))[0].set_text("Studio");
    tree_support::primary(&tree_support::name_form(runtime)).emit_clicked();
    tree_support::run(runtime, "Studio", "Delete folder…");
    let dialog = tree_support::question(runtime);
    assert_eq!(
        tree_support::words(&dialog)[0],
        "Delete folder \u{201c}Studio\u{201d}?"
    );
    dialog.response(ResponseType::Cancel);
    assert_eq!(
        folders(w, &f.layers, &owner),
        ["Studio"],
        "Keep leaves the folder"
    );
    tree_support::run(runtime, "Studio", "Delete folder…");
    tree_support::question(runtime).response(ResponseType::Accept);
    assert!(folders(w, &f.layers, &owner).is_empty());
    assert_eq!(tree_support::row_names(runtime)[..2], ["Base", "Page 1"]);
}
