//! The Inspector keeps its labeled actions separate from the scrolling form.
use super::ui_refresh_tests::fixture;
use super::*;

fn collect<T: IsA<gtk::Widget> + glib::object::IsClass>(widget: &gtk::Widget, out: &mut Vec<T>) {
    if let Ok(found) = widget.clone().downcast::<T>() {
        out.push(found);
    }
    let mut child = widget.first_child();
    while let Some(current) = child {
        collect(&current, out);
        child = current.next_sibling();
    }
}

#[test]
fn inspector_actions_have_text_icons_and_explanatory_tooltips() {
    run_gtk_test(assert_binding_toolbar);
}

fn assert_binding_toolbar() {
    // Production registers the bundled icons at startup, before any window.
    if init_gtk_for_test() {
        app_icon::register().unwrap();
    }
    let Some(fixture) = fixture("binding-toolbar", |_| {}) else {
        return;
    };
    let widgets = &fixture.widgets;
    let theme = gtk::IconTheme::for_display(&gtk::prelude::WidgetExt::display(&fixture.window));
    for icon in ["sdeck-save-symbolic", "sdeck-remove-symbolic"] {
        assert!(theme.has_icon(icon), "bundled icon {icon} is registered");
    }
    wait_for_frame(&fixture.window);
    if let Some(directory) = std::env::var_os("STREAMDECK_CATALOG_QA_DIR") {
        std::fs::create_dir_all(&directory).unwrap();
        rendered_texture(&fixture.window, &widgets.root)
            .save_to_png(std::path::Path::new(&directory).join("binding-toolbar.png"))
            .unwrap();
    }
    let mut buttons: Vec<Button> = Vec::new();
    collect(widgets.root.upcast_ref(), &mut buttons);
    let mut labels: Vec<Label> = Vec::new();
    collect(widgets.root.upcast_ref(), &mut labels);
    let heading = labels
        .into_iter()
        .find(|label| label.has_css_class("control-heading"))
        .expect("editor heading");
    let card = settings_region(widgets);
    assert!(heading.is_ancestor(&card));
    let actions = card.last_child().unwrap();
    assert!(actions.has_css_class("inspector-actions"));
    let scroll = sidebar_settings(widgets)
        .ancestor(gtk::ScrolledWindow::static_type())
        .unwrap();
    let form = scroll.compute_bounds(&widgets.root).unwrap();
    let mut previous = form.y() + form.height();
    for (name, icon, hint) in [
        ("Save binding", "sdeck-save-symbolic", "without running"),
        ("Test action", "media-playback-start-symbolic", "Runs"),
        ("Remove binding", "sdeck-remove-symbolic", "Deletes"),
    ] {
        let button = buttons
            .iter()
            .find(|button| {
                button
                    .tooltip_text()
                    .is_some_and(|tip| tip.lines().next() == Some(name))
            })
            .unwrap_or_else(|| panic!("{name} button"));
        let contents = button.child().unwrap();
        let caption = contents
            .last_child()
            .and_downcast::<Label>()
            .expect("visible caption");
        assert!(caption.is_mapped());
        assert_eq!(caption.text(), name);
        let image = contents
            .first_child()
            .and_downcast::<gtk::Image>()
            .expect("button icon");
        assert_eq!(image.icon_name().as_deref(), Some(icon), "{name}");
        let tip = button.tooltip_text().unwrap();
        let (title, explanation) = tip.split_once('\n').expect("explanatory tooltip");
        assert_eq!(title, name);
        assert!(explanation.contains(hint), "{name}: {explanation}");
        assert_eq!(button.parent().as_ref(), Some(&actions));
        let bounds = button.compute_bounds(&widgets.root).unwrap();
        assert!(
            bounds.y() >= previous,
            "{name} follows the form and preceding buttons"
        );
        assert!(bounds.y() + bounds.height() <= widgets.root.height() as f32);
        assert!(bounds.width() >= 220.0);
        previous = bounds.y() + bounds.height();
    }
    // A short form gets the whole space above the actions, including wrapped guidance.
    let position = actions.compute_bounds(&widgets.root).unwrap().y();
    widgets.binding_ui.action_picker.set_selected(3);
    wait_for_frame(&fixture.window);
    let adjustment = scroll
        .downcast::<gtk::ScrolledWindow>()
        .unwrap()
        .vadjustment();
    assert!(
        adjustment.upper() <= adjustment.page_size(),
        "the complete shortcut form fits at default height"
    );
    assert_eq!(position, actions.compute_bounds(&widgets.root).unwrap().y());
}
