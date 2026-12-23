//! A page is shown by its own name wherever it is chosen or named (odd/tasks/guided-workspace.md
//! S2, S6): the real window over a scratch copy of a setup whose layer keys do not carry the
//! pages' names, because each page was named after it was created.

use super::model_session_tests::{remember, start, wait_until, Harness};
use super::preview_model_tests::descendants_of;
use super::tree_support;
use super::*;
use feature_runtime::{FeatureRuntime, SessionRoots};
use sdeck_plus::{
    device_model::{DeviceModel, PLUS},
    features::{FeatureAction, MultiStep},
    layers::PageReturn,
    organization::Organization,
    preview_layout::ControlRef,
};

/// The layer keys of "Power Menu", "Aplicaciones" and "Pagina 2".
const POWER: &str = "Base / Page 2";
const APPS: &str = "Base / Page 3";
const SOUNDS_SECOND: &str = "Base / sonidos / Page 2";

/// What every destination list offers over [`prepare`], in the order of the layer keys.
const DESTINATIONS: [&str; 8] = [
    "Base / Inicio",
    "Base / Power Menu",
    "Base / Aplicaciones",
    "Base / sonidos / Pagina 1",
    "Base / sonidos / Pagina 2",
    "Domotics / Page 1",
    "IntelliJ / Page 1",
    "OBS / Page 1",
];

/// Base holds "Inicio" (with a folder "sonidos" of "Pagina 1" and "Pagina 2"), "Power Menu" and
/// "Aplicaciones", with three more profiles beside it. On "Inicio", key 1 goes to "Power Menu"
/// and returns to "Aplicaciones", key 2 goes to "Pagina 2", key 3 is a multi action ending on
/// "Aplicaciones", and the second touch section (where there is one) goes to "Power Menu".
fn prepare(roots: &SessionRoots, model: &'static DeviceModel) {
    remember(roots, model);
    let root = roots.root_for(model);
    let mut layers = LayerStore::open_at_model(&root, model).unwrap();
    let mut organization = Organization::open_at(&root, &layers).unwrap();
    organization
        .rename_page_at(&layers, "Base", "Inicio")
        .unwrap();
    for (name, key) in [("Power Menu", POWER), ("Aplicaciones", APPS)] {
        let created = organization
            .create_page_beside(&mut layers, "Base", None)
            .unwrap();
        assert_eq!(created, key);
        organization.rename_page_at(&layers, key, name).unwrap();
    }
    let first = organization
        .create_folder_on(&mut layers, "Base", "sonidos")
        .unwrap();
    organization
        .rename_page_at(&layers, &first, "Pagina 1")
        .unwrap();
    let second = organization
        .create_page_beside(&mut layers, &first, None)
        .unwrap();
    assert_eq!(second, SOUNDS_SECOND);
    organization
        .rename_page_at(&layers, &second, "Pagina 2")
        .unwrap();
    for profile in ["Domotics", "IntelliJ", "OBS"] {
        layers.create(profile).unwrap();
    }
    organization.sync(&layers);
    let go = |page: &str| Action::SwitchLayer(page.into());
    let multi = Action::Feature(FeatureAction::Multi {
        steps: vec![MultiStep::Action(go(APPS))],
    });
    for (key, action) in [(1, go(POWER)), (2, go(SOUNDS_SECOND)), (3, multi)] {
        layers.bind("Base", Trigger::KeyPress(key), action).unwrap();
    }
    layers
        .set_return(
            "Base",
            &Trigger::KeyPress(1),
            Some(PageReturn {
                layer: APPS.into(),
                seconds: 1,
            }),
        )
        .unwrap();
    if model.has_touch() {
        layers.bind("Base", Trigger::ZoneTap(2), go(POWER)).unwrap();
    }
    layers.persist().unwrap();
    organization.persist().unwrap();
}

fn open(tag: &str, model: &'static DeviceModel) -> Option<Harness> {
    let harness = start(tag, |roots| prepare(roots, model))?;
    assert_eq!(harness.model(), model);
    Some(harness)
}

fn click(runtime: &FeatureRuntime, control: ControlRef) {
    runtime
        .preview()
        .and_then(|preview| preview.control(control))
        .and_downcast::<Button>()
        .unwrap_or_else(|| panic!("{control:?} is on the deck"))
        .emit_clicked();
}

/// Opens the step titled `title` of the step panel, as its header does.
fn open_step(harness: &Harness, title: &str) {
    let header = descendants_of::<Button>(harness.window.upcast_ref())
        .into_iter()
        .filter(|button| button.has_css_class("step-header"))
        .find(|button| {
            descendants_of::<Label>(button.upcast_ref())
                .iter()
                .any(|label| label.text() == title)
        })
        .unwrap_or_else(|| panic!("no step {title}"));
    let step = header.parent().expect("the step");
    if !step.has_css_class("step-open") {
        header.emit_clicked();
    }
    wait_for_frame(&harness.window);
}

/// The destination picker shown under `caption` below `within`.
fn picker(within: &gtk::Widget, caption: &str) -> gtk::DropDown {
    descendants_of::<gtk::DropDown>(within)
        .into_iter()
        .find(|picker| {
            picker.is_mapped()
                && picker
                    .parent()
                    .and_then(|row| row.first_child())
                    .and_downcast::<Label>()
                    .is_some_and(|label| label.text() == caption)
        })
        .unwrap_or_else(|| panic!("no picker under {caption:?}"))
}

fn destination(harness: &Harness) -> gtk::DropDown {
    picker(harness.window.upcast_ref(), "Destination profile or page")
}

fn return_picker(harness: &Harness) -> gtk::DropDown {
    picker(
        harness.window.upcast_ref(),
        "Return to (profile, folder or page)",
    )
}

/// What the picker shows while closed.
fn chosen(picker: &gtk::DropDown) -> String {
    let button = picker.first_child().expect("the picker's button");
    descendants_of::<Label>(&button)
        .into_iter()
        .filter(|label| label.is_mapped())
        .map(|label| label.text().to_string())
        .collect()
}

/// The entries of the picker's list, top to bottom, as it opens.
fn offered(picker: &gtk::DropDown) -> Vec<String> {
    let popover = descendants_of::<gtk::Popover>(picker.upcast_ref())
        .into_iter()
        .next()
        .expect("the picker's list");
    popover.popup();
    wait_for_frame(&popover);
    wait_for_frame(&popover);
    let mut entries: Vec<(f32, String)> = descendants_of::<Label>(popover.upcast_ref())
        .into_iter()
        .filter(|label| label.is_mapped())
        .map(|label| {
            let y = label.compute_bounds(&popover).unwrap().y();
            (y, label.text().to_string())
        })
        .collect();
    popover.popdown();
    entries.sort_by(|left, right| left.0.total_cmp(&right.0));
    entries.into_iter().map(|(_, text)| text).collect()
}

fn summary(runtime: &FeatureRuntime) -> String {
    runtime.binding_ui().summaries[0].text().to_string()
}

fn key_caption(runtime: &FeatureRuntime, key: u8) -> String {
    let page = runtime.layers().borrow().active().to_owned();
    runtime
        .artwork_ui()
        .control_icon(&page, ArtworkTarget::Keypad(key))
        .expect("a key without artwork shows its icon")
        .caption
}

/// The tooltip of the key as the deck preview shows it.
fn key_tooltip(runtime: &FeatureRuntime, key: u8) -> String {
    runtime
        .preview()
        .and_then(|preview| preview.control(ControlRef::Key(key)))
        .and_then(|button| button.tooltip_text())
        .map(|text| text.to_string())
        .unwrap_or_default()
}

/// The multi action's first step as its list names it.
fn first_step(runtime: &FeatureRuntime) -> String {
    let list = runtime.binding_ui().feature_editor.steps().unwrap();
    list.rows()[0].summary.text().to_string()
}

#[test]
fn every_place_that_names_a_page_uses_its_own_name_on_every_model() {
    run_gtk_test(|| {
        for model in sdeck_plus::device_model::DeviceModel::supported() {
            let Some(harness) = open("names", model) else {
                return;
            };
            let runtime = harness.session.runtime();
            let name = model.name;
            click(&runtime, ControlRef::Key(1));
            assert_eq!(
                summary(&runtime),
                "Press: Go to Base / Power Menu",
                "{name}"
            );
            assert_eq!(
                key_caption(&runtime, 1),
                "Go to Base / Power Menu",
                "{name}"
            );
            assert!(
                key_tooltip(&runtime, 1).contains("Go to Base / Power Menu"),
                "{name}: {}",
                key_tooltip(&runtime, 1)
            );
            open_step(&harness, "What it does");
            assert_eq!(
                chosen(&destination(&harness)),
                "Base / Power Menu",
                "{name}"
            );
            assert_eq!(offered(&destination(&harness)), DESTINATIONS, "{name}");
            open_step(&harness, "When it runs");
            assert_eq!(
                chosen(&return_picker(&harness)),
                "Base / Aplicaciones",
                "{name}"
            );
            assert_eq!(offered(&return_picker(&harness)), DESTINATIONS, "{name}");

            click(&runtime, ControlRef::Key(2));
            assert_eq!(
                key_caption(&runtime, 2),
                "Go to Base / sonidos / Pagina 2",
                "{name}"
            );

            click(&runtime, ControlRef::Key(3));
            open_step(&harness, "What it does");
            assert_eq!(first_step(&runtime), "Go to Base / Aplicaciones", "{name}");
            let list = runtime.binding_ui().feature_editor.steps().unwrap().clone();
            descendants_of::<Button>(list.root().upcast_ref())
                .into_iter()
                .find(|button| button.has_css_class("multi-step-open"))
                .expect("the step opens")
                .emit_clicked();
            wait_for_frame(&harness.window);
            let dialog = list.dialog().expect("the step popover");
            let form = dialog.form.root.clone().upcast::<gtk::Widget>();
            let step = picker(&form, "Destination profile or page");
            assert_eq!(chosen(&step), "Base / Aplicaciones", "{name}");
            assert_eq!(offered(&step), DESTINATIONS, "{name}");
            dialog.popover.close();

            if model.has_touch() {
                assert_eq!(
                    runtime
                        .artwork_ui()
                        .control_icon("Base", ArtworkTarget::EncoderZone(2))
                        .expect("the section shows its action")
                        .caption,
                    "Go to Base / Power Menu",
                    "{name}"
                );
            }
        }
    });
}

#[test]
fn renaming_a_page_renames_it_wherever_it_is_shown() {
    run_gtk_test(|| {
        let Some(harness) = open("renamed", &PLUS) else {
            return;
        };
        let runtime = harness.session.runtime();
        click(&runtime, ControlRef::Key(1));
        let picture = |runtime: &FeatureRuntime| {
            runtime
                .artwork_ui()
                .pictures
                .borrow()
                .iter()
                .find(|(target, _)| *target == ArtworkTarget::Keypad(1))
                .and_then(|(_, picture)| picture.paintable())
                .and_downcast::<gtk::gdk::Texture>()
                .expect("key 1 has a picture")
                .save_to_png_bytes()
        };
        let before = picture(&runtime);
        while harness.artwork.try_recv().is_ok() {}
        tree_support::run(&runtime, "Power Menu", "Rename page…");
        assert_eq!(
            tree_support::entries(&tree_support::name_form(&runtime))[0].text(),
            "Power Menu"
        );
        tree_support::submit_name(&runtime, "Off");

        assert_eq!(summary(&runtime), "Press: Go to Base / Off");
        assert_eq!(key_caption(&runtime, 1), "Go to Base / Off");
        assert!(picture(&runtime) != before, "the key is drawn again");
        assert!(
            harness.artwork.try_recv().is_ok(),
            "the device is sent the new picture"
        );
        click(&runtime, ControlRef::Key(1));
        open_step(&harness, "What it does");
        assert_eq!(chosen(&destination(&harness)), "Base / Off");
        assert_eq!(offered(&destination(&harness))[1], "Base / Off");
        assert!(tree_support::row_names(&runtime).contains(&"Off".to_owned()));

        // Only what is shown changed: the binding and the file still hold the layer key.
        let layers = runtime.layers().borrow().clone();
        assert_eq!(
            layers.binding("Base", &Trigger::KeyPress(1)),
            Some(Action::SwitchLayer(POWER.into()))
        );
        assert!(layers.layers().contains_key(POWER));

        tree_support::open_row(&runtime, "Off");
        assert_eq!(tree_support::crumbs(&runtime), ["Base", "Off"]);
        assert_eq!(
            runtime.indicator.tooltip_text().as_deref(),
            Some("Base / Off")
        );
    });
}

#[test]
fn pages_that_share_a_name_are_told_apart_by_their_number() {
    run_gtk_test(|| {
        let Some(harness) = open("shared", &PLUS) else {
            return;
        };
        let runtime = harness.session.runtime();
        tree_support::run(&runtime, "Aplicaciones", "Rename page…");
        tree_support::submit_name(&runtime, "Power Menu");
        let rows = tree_support::row_names(&runtime);
        for name in ["Power Menu (2)", "Power Menu (3)"] {
            assert!(rows.contains(&name.to_owned()), "{rows:?}");
        }
        click(&runtime, ControlRef::Key(1));
        open_step(&harness, "What it does");
        assert_eq!(chosen(&destination(&harness)), "Base / Power Menu (2)");
        assert_eq!(
            &offered(&destination(&harness))[1..3],
            ["Base / Power Menu (2)", "Base / Power Menu (3)"]
        );
        open_step(&harness, "When it runs");
        assert_eq!(chosen(&return_picker(&harness)), "Base / Power Menu (3)");

        // A cut step keeps the number that says which page it goes to.
        click(&runtime, ControlRef::Key(3));
        open_step(&harness, "What it does");
        let steps = runtime.binding_ui().feature_editor.steps().unwrap().clone();
        assert_eq!(first_step(&runtime), "Go to Base / Power Menu (3)");
        assert_eq!(
            steps.rows()[0].summary.ellipsize(),
            gtk::pango::EllipsizeMode::Middle
        );

        // The rename form holds the page's own name, the confirmation the one shown.
        tree_support::run(&runtime, "Power Menu (3)", "Rename page…");
        let form = tree_support::name_form(&runtime);
        assert_eq!(tree_support::entries(&form)[0].text(), "Power Menu");
        form.popdown();
        tree_support::run(&runtime, "Power Menu (3)", "Delete page…");
        let question = tree_support::question(&runtime);
        assert_eq!(
            tree_support::words(&question).first().map(String::as_str),
            Some("Delete page \u{201c}Power Menu (3)\u{201d}?")
        );
        question.response(gtk::ResponseType::Cancel);

        tree_support::run(&runtime, "Power Menu (3)", "Rename page…");
        tree_support::submit_name(&runtime, "Aplicaciones");
        assert_eq!(summary(&runtime), "Press: Go to Base / Power Menu");
    });
}

#[test]
fn a_return_and_a_late_picture_name_the_page_as_it_is_called() {
    run_gtk_test(|| {
        let Some(harness) = open("returned", &PLUS) else {
            return;
        };
        let runtime = harness.session.runtime();
        click(&runtime, ControlRef::Key(1));
        descendants_of::<Button>(harness.window.upcast_ref())
            .into_iter()
            .find(|button| button_caption(button).as_deref() == Some("Test action"))
            .expect("Test action")
            .emit_clicked();
        let status = runtime.status.clone();
        wait_until("the return to Aplicaciones", move || {
            status.text() == "Returned to Base / Aplicaciones."
        });

        // A file chooser left open for a page that is deleted says which page it was.
        tree_support::open_row(&runtime, "Power Menu");
        let artwork = runtime.artwork_ui().clone();
        artwork.selected_target.set(ArtworkTarget::Keypad(1));
        let owner = artwork.capture_owner();
        tree_support::run(&runtime, "Power Menu", "Delete page…");
        tree_support::question(&runtime).response(gtk::ResponseType::Accept);
        let error = artwork
            .import(&owner, std::path::Path::new("/nowhere.png"))
            .expect_err("the page is gone");
        assert_eq!(
            error,
            "The chooser's layer 'Base / Power Menu' was removed or replaced. Close it and \
             choose an image for an existing layer."
        );
    });
}

#[test]
fn a_merge_that_removes_a_destination_names_it() {
    run_gtk_test(|| {
        let Some(harness) = open("merged", &PLUS) else {
            return;
        };
        let runtime = harness.session.runtime();
        click(&runtime, ControlRef::Zone(1));
        descendants_of::<Button>(harness.window.upcast_ref())
            .into_iter()
            .find(|button| button_caption(button).as_deref() == Some("Merge with next"))
            .expect("Merge with next")
            .emit_clicked();
        let dialog = runtime
            .section_confirmation_for_test()
            .expect("a merge that removes things asks first");
        let words: Vec<String> = descendants_of::<Label>(dialog.upcast_ref())
            .into_iter()
            .map(|label| label.text().to_string())
            .collect();
        assert!(
            words.contains(&"\u{2022} Touch section 2, tap: Go to Base / Power Menu".to_owned()),
            "{words:?}"
        );
        dialog.response(gtk::ResponseType::Cancel);
    });
}
