//! The action catalog stays beside the hardware preview at every window width,
//! so an action can always be dragged from the catalog onto a key or dial.
//! The panels never pan: the window cannot get narrower than the library, the
//! shrunk preview and the inspector (L-sidebars).
use super::preview_model_tests::{class_of, model_fixture, preview_of};
use super::*;
use sdeck_plus::device_model::{DeviceModel, PLUS, PLUS_XL};

fn assert_beside(model: &'static DeviceModel, width: i32) -> f64 {
    let Some(f) = model_fixture("beside", model, |_, _| {}) else {
        return 0.0;
    };
    let root: gtk::Widget = f.widgets.root.clone().upcast();
    // The fixture pins the default size; release it so narrower sizes can apply.
    root.set_size_request(-1, -1);
    root.allocate(width, 700, -1, None);
    let content = f.widgets.scroller.child().unwrap();
    let bin = preview_of(&root);
    let preview = bin.compute_bounds(&content).unwrap();
    let card = class_of(&root, "studio-canvas")
        .compute_bounds(&content)
        .unwrap();
    let side = class_of(&root, "settings-sidebar")
        .compute_bounds(&content)
        .unwrap();
    let inspector = class_of(&root, "editor-card")
        .compute_bounds(&content)
        .unwrap();
    assert!(
        side.x() + side.width() <= card.x() && card.x() + card.width() <= inspector.x(),
        "{} at {width}: expected library, canvas, inspector: {side:?}, {card:?}, {inspector:?}",
        model.id
    );
    assert!(
        (side.y() - card.y()).abs() <= 1.0
            && (card.y() - inspector.y()).abs() <= 1.0
            && preview.y() >= card.y(),
        "{} at {width}: the catalog shares the preview's top row: {side:?} vs {preview:?}",
        model.id
    );
    let library = class_of(&root, "action-catalog");
    let list = class_of(&root, "catalog-list")
        .ancestor(gtk::ScrolledWindow::static_type())
        .unwrap();
    assert!(list.height() >= 180, "actions remain visible at {width}");
    assert!((library.compute_bounds(&content).unwrap().height() - side.height()).abs() <= 1.0);
    assert!((preview.x() + preview.width() / 2.0 - card.x() - card.width() / 2.0).abs() <= 1.0);
    let hadjustment = f.widgets.scroller.hadjustment();
    if width >= DEFAULT_WIDTH {
        assert!(
            hadjustment.upper() <= hadjustment.page_size(),
            "{} at {width}: the default window needs no horizontal scrolling",
            model.id
        );
    }
    // The catalog never drops below its fixed width.
    assert!(
        side.width() >= LIBRARY_WIDTH as f32,
        "{} at {width}: {side:?}",
        model.id
    );
    content.measure(Orientation::Horizontal, -1).0 as f64
}

#[test]
fn the_catalog_sits_beside_the_preview_at_every_width_for_both_models() {
    run_gtk_test(|| {
        for model in [&PLUS, &PLUS_XL] {
            for width in [DEFAULT_WIDTH, 1000, 900, 800, 640] {
                let minimum = assert_beside(model, width);
                eprintln!("{} at {width}: content minimum width {minimum}", model.id);
            }
        }
    });
}

/// Opt-in window captures for visual review; unset = no files written.
#[test]
fn catalog_beside_preview_captures_when_explicitly_requested() {
    run_gtk_test(|| {
        let Some(directory) = std::env::var_os("STREAMDECK_LAYOUT_QA_DIR") else {
            return;
        };
        app_icon::register().unwrap();
        let directory = std::path::PathBuf::from(directory);
        std::fs::create_dir_all(&directory).unwrap();
        for (model, width, height, dark) in [
            (&PLUS, DEFAULT_WIDTH, DEFAULT_HEIGHT, true),
            (&PLUS, DEFAULT_WIDTH, 700, true),
            (&PLUS, 900, 700, true),
            (&PLUS, 800, 700, true),
            (&PLUS_XL, DEFAULT_WIDTH, DEFAULT_HEIGHT, true),
            (&PLUS, DEFAULT_WIDTH, DEFAULT_HEIGHT, false),
        ] {
            let _look = super::preview_model_tests::ExplicitLook::apply_with(dark);
            let Some(f) = model_fixture("beside-capture", model, |_, _| {}) else {
                return;
            };
            f.widgets.root.set_size_request(width, height);
            f.widgets.root.allocate(width, height, -1, None);
            wait_for_frame(&f.window);
            let texture = rendered_texture(&f.window, &f.widgets.root);
            let theme = if dark { "dark" } else { "light" };
            texture
                .save_to_png(directory.join(format!("{}-{width}x{height}-{theme}.png", model.id)))
                .unwrap();
        }
    });
}

/// The three panels never pan: the window's minimum width is theirs, and from it up to the
/// default width nothing scrolls and the library keeps its `LIBRARY_WIDTH`.
#[test]
fn the_library_keeps_its_width_and_the_workspace_never_pans() {
    run_gtk_test(|| {
        for model in [&PLUS, &PLUS_XL] {
            let Some(f) = model_fixture("shrink", model, |_, _| {}) else {
                return;
            };
            let root: gtk::Widget = f.widgets.root.clone().upcast();
            root.set_size_request(-1, -1);
            let content = f.widgets.scroller.child().unwrap();
            let width = content.measure(Orientation::Horizontal, -1).0;
            assert!(
                root.measure(Orientation::Horizontal, -1).0 >= width,
                "{}: the window cannot get narrower than the panels",
                model.id
            );
            for allocated in [width, DEFAULT_WIDTH] {
                root.allocate(allocated, 700, -1, None);
                let side = class_of(&root, "settings-sidebar");
                let adjustment = f.widgets.scroller.hadjustment();
                assert!(
                    adjustment.upper() <= adjustment.page_size(),
                    "{} at {allocated}",
                    model.id
                );
                assert_eq!(side.width(), LIBRARY_WIDTH, "{} at {allocated}", model.id);
            }
        }
    });
}

/// The catalog's horizontal minimum never depends on the height it is allocated: the content
/// grid sizes its columns from it, so a height-dependent minimum made the catalog overhang its
/// slot in one of two stable layouts (645px high wanted 505px, 657px high fit in 250px).
#[test]
fn the_catalog_minimum_width_does_not_depend_on_its_height() {
    run_gtk_test(|| {
        for model in [&PLUS, &PLUS_XL] {
            let Some(f) = model_fixture("height-free", model, |_, _| {}) else {
                return;
            };
            let root: gtk::Widget = f.widgets.root.clone().upcast();
            root.set_size_request(-1, -1);
            root.allocate(DEFAULT_WIDTH, 700, -1, None);
            let side = class_of(&root, "settings-sidebar");
            let minimum = |height: i32| side.measure(Orientation::Horizontal, height).0;
            let free = minimum(-1);
            for height in [645, 657, 700, 900] {
                assert_eq!(
                    minimum(height),
                    free,
                    "{}: minimum width at height {height}",
                    model.id
                );
            }
            assert!(
                free <= LIBRARY_WIDTH,
                "{}: the catalog minimum is {free}",
                model.id
            );
        }
    });
}

#[test]
fn inspector_tracks_the_specific_action_before_saving() {
    run_gtk_test(|| {
        let Some(f) = model_fixture("inspector", &PLUS, |_, _| {}) else {
            return;
        };
        let ui = &f.widgets.binding_ui;
        assert_eq!(ui.inspector_summary.text(), "Press · None");
        ui.action_picker.set_selected(5);
        for choice in [
            feature_editor::choice::Choice::Timer,
            feature_editor::choice::Choice::Text,
        ] {
            ui.feature_editor.select_catalog_choice(choice);
            assert_eq!(
                ui.inspector_summary.text(),
                format!("Press · {}", choice.label())
            );
            assert_eq!(ui.inspector_icon.widget_name(), choice.binding_icon().id());
        }
    });
}
