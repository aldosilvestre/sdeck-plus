//! The device preview scales with available room and stays stable during edits.
use super::ui_refresh_tests::fixture;
use super::*;

fn preview_size(widgets: &MonitorWidgets) -> (f32, f32, f64) {
    let content = widgets.scroller.child().unwrap();
    let canvas = device_canvas(widgets);
    let bounds = canvas.compute_bounds(&content).unwrap();
    let scale = canvas
        .parent()
        .unwrap()
        .downcast::<scaled_bin::ScaledBin>()
        .unwrap()
        .scale();
    (bounds.width(), bounds.height(), scale)
}

#[test]
fn preview_grows_proportionally_with_window_size_and_stays_stable_during_edits() {
    run_gtk_test(assert_preview_is_fixed);
}

fn assert_preview_is_fixed() {
    // A page that already holds something: an empty one shows its guide, which leaves with the
    // first edit and gives the deck its room.
    let Some(fixture) = fixture("preview-fixed", |store| {
        store
            .bind("Base", Trigger::KeyPress(2), Action::Command("kept".into()))
            .unwrap();
    }) else {
        return;
    };
    let widgets = &fixture.widgets;
    let ui = &widgets.binding_ui;
    widgets.root.allocate(1000, 700, -1, None);
    let baseline = preview_size(widgets);
    let same = |label: &str| {
        let now = preview_size(widgets);
        assert!(
            (now.0 - baseline.0).abs() <= 0.5
                && (now.1 - baseline.1).abs() <= 0.5
                && (now.2 - baseline.2).abs() < 0.001,
            "{label}: preview changed from {baseline:?} to {now:?}"
        );
    };
    for action in 0..8 {
        ui.action_picker.set_selected(action);
        ui.update_action_visibility();
        widgets.root.allocate(1000, 700, -1, None);
        same(&format!("action {action}"));
    }
    // 960 is near the smallest window: the preview gives way to the side panels there.
    for (width, height) in [(1280, 800), (1840, 980), (960, 700)] {
        widgets.root.allocate(width, height, -1, None);
        let (w, h, scale) = preview_size(widgets);
        assert!((PREVIEW_MIN_SCALE..=PREVIEW_MAX_SCALE).contains(&scale));
        assert!((w - 440.0 * scale as f32).abs() < 1.0);
        assert!((h - 428.0 * scale as f32).abs() < 1.0);
        if width >= DEFAULT_WIDTH {
            assert!(
                scale > baseline.2,
                "larger window should use more of the canvas"
            );
        } else {
            assert!(
                scale <= baseline.2,
                "narrow windows do not enlarge the preview"
            );
        }
    }
    ui.select_control(ControlKind::Encoder, Some(1), true)
        .unwrap();
    widgets.root.allocate(1000, 700, -1, None);
    same("dial selected");
}

#[test]
fn tall_configuration_scrolls_inside_its_own_region() {
    run_gtk_test(assert_configuration_scrolls);
}

fn assert_configuration_scrolls() {
    let Some(fixture) = fixture("config-scroll", |_| {}) else {
        return;
    };
    let widgets = &fixture.widgets;
    let ui = &widgets.binding_ui;
    let settings = sidebar_settings(widgets);
    let scroller = settings
        .ancestor(gtk::ScrolledWindow::static_type())
        .and_downcast::<gtk::ScrolledWindow>()
        .expect("configuration region scroller");
    assert_ne!(scroller, widgets.root, "its own scroller, not the page's");
    // Keep the compact size when the fixed test stage allocates its next frame.
    widgets.root.set_size_request(1000, 560);
    ui.action_picker.set_selected(5);
    ui.update_action_visibility();
    ui.return_toggle.set_active(true);
    widgets.root.allocate(1000, 560, -1, None);
    wait_for_frame(&widgets.root);
    assert_eq!(widgets.root.height(), 560);
    let adjustment = scroller.vadjustment();
    assert!(
        adjustment.upper() > adjustment.page_size(),
        "a tall form scrolls within its region: {}/{}",
        adjustment.upper(),
        adjustment.page_size()
    );
}
