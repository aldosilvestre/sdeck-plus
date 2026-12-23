//! Where the profile bar's tools live now (odd/tasks/guided-workspace.md T5): creation at the
//! head of the sidebar, profiles in its tree, OBS in its footer, the connection badge and the
//! Menu in the header. They stay reachable while the panels scroll.
use super::preview_model_tests::descendants_of;
use super::tree_support;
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

fn sidebar(widgets: &MonitorWidgets) -> gtk::Widget {
    widgets.feature_runtime.sidebar_root().expect("the sidebar")
}

/// The first widget of the sidebar with the style class `class`.
fn in_sidebar<T: IsA<gtk::Widget> + glib::object::IsClass>(
    widgets: &MonitorWidgets,
    class: &str,
) -> T {
    descendants_of::<T>(&sidebar(widgets))
        .into_iter()
        .find(|widget| widget.upcast_ref::<gtk::Widget>().has_css_class(class))
        .unwrap_or_else(|| panic!("no {class} in the sidebar"))
}

fn new_button(widgets: &MonitorWidgets) -> gtk::MenuButton {
    in_sidebar(widgets, "sidebar-add")
}

fn obs_row(widgets: &MonitorWidgets) -> Button {
    in_sidebar(widgets, "sidebar-obs")
}

fn top(widget: &impl IsA<gtk::Widget>, widgets: &MonitorWidgets) -> f32 {
    widget.compute_bounds(&widgets.root).unwrap().y()
}

#[test]
fn the_sidebar_holds_creation_profiles_and_obs_and_the_header_the_status() {
    run_gtk_test(|| {
        let Some(fixture) = fixture("rail-order", |_| {}) else {
            return;
        };
        let widgets = &fixture.widgets;
        wait_for_frame(&fixture.window);
        let bounds = |widget: &gtk::Widget| widget.compute_bounds(&widgets.root).unwrap();
        let side = bounds(&sidebar(widgets));
        let new = bounds(new_button(widgets).upcast_ref());
        let base = bounds(&tree_support::row(&widgets.feature_runtime, "Base"));
        let obs = bounds(obs_row(widgets).upcast_ref());
        // New above the tree, OBS in the footer below it, all inside the sidebar.
        assert!(new.y() + new.height() <= base.y());
        assert!(base.y() + base.height() <= obs.y());
        for part in [new, base, obs] {
            assert!(part.x() >= side.x() && part.x() + part.width() <= side.x() + side.width());
        }
        // The badge is in the header, before the Menu, not in the sidebar.
        let header = header_of(widgets);
        assert!(widgets.status.is_ancestor(&header));
        let badge = bounds(widgets.status.upcast_ref());
        let menu = bounds(widgets.help_menu.upcast_ref());
        assert!(badge.x() + badge.width() <= menu.x());
        assert!(badge.y() + badge.height() <= side.y() + 1.0);
        assert!(!widgets.help_menu.is_ancestor(&sidebar(widgets)));
    });
}

/// The window's header: the first child of the shell column, above the body.
pub(super) fn header_of(widgets: &MonitorWidgets) -> gtk::Widget {
    widgets
        .root
        .first_child()
        .and_then(|shell| shell.first_child())
        .expect("the header")
}

#[test]
fn the_menu_sits_in_the_header_on_the_title_row_at_the_far_right() {
    run_gtk_test(|| {
        let Some(fixture) = fixture("header-menu", |_| {}) else {
            return;
        };
        let widgets = &fixture.widgets;
        wait_for_frame(&fixture.window);
        let header = header_of(widgets);
        let mut labels: Vec<Label> = Vec::new();
        collect(&header, &mut labels);
        let title = labels
            .into_iter()
            .find(|label| label.text() == "SDECK-PLUS")
            .expect("the title in the header");
        let menu = &widgets.help_menu;
        assert!(menu.is_ancestor(&header), "Menu is a header child");
        let header_box = header.compute_bounds(&widgets.root).unwrap();
        let button = menu.compute_bounds(&widgets.root).unwrap();
        let title_box = title.compute_bounds(&widgets.root).unwrap();
        let right = |bounds: &gtk::graphene::Rect| bounds.x() + bounds.width();
        assert!(
            right(&button) <= right(&header_box) + 0.5
                && right(&button) >= right(&header_box) - 17.0,
            "Menu ends at the header's right edge: {button:?} in {header_box:?}"
        );
        assert!(
            button.x() > title_box.x() + title_box.width() * 0.5,
            "Menu is right of the title text: {button:?} vs {title_box:?}"
        );
        let centre = button.y() + button.height() / 2.0;
        assert!(
            centre >= title_box.y() && centre <= title_box.y() + title_box.height(),
            "Menu is level with the title: {button:?} vs {title_box:?}"
        );
        let caption = menu.tooltip_text().expect("Menu tooltip");
        assert!(caption.starts_with("Menu: "), "{caption}");
    });
}

#[test]
fn every_tool_explains_what_it_does_in_its_tooltip() {
    run_gtk_test(|| {
        let Some(fixture) = fixture("rail-tooltips", |_| {}) else {
            return;
        };
        let widgets = &fixture.widgets;
        assert_eq!(
            obs_row(widgets).tooltip_text().as_deref(),
            Some("OBS Studio settings")
        );
        let menu = widgets.help_menu.tooltip_text().expect("Menu tooltip");
        assert!(menu.starts_with("Menu: ") && menu.len() > 24, "{menu:?}");
        assert_eq!(new_button(widgets).tooltip_text().as_deref(), Some("New…"));
        // The command says what a profile of this model holds.
        let commands = tree_support::new_menu(&widgets.feature_runtime);
        let profile = tree_support::command(&commands, "New profile…");
        assert!(profile
            .tooltip_text()
            .is_some_and(|tip| tip.starts_with("New profile: ")));
        commands.popdown();
    });
}

#[test]
fn new_profile_in_the_new_menu_opens_the_new_profile_form() {
    run_gtk_test(|| {
        let Some(fixture) = fixture("rail-new-profile", |_| {}) else {
            return;
        };
        let runtime = &fixture.widgets.feature_runtime;
        tree_support::run_new(runtime, "New profile…");
        let form = runtime.new_profile_form().popover().clone();
        assert!(form.is_visible());
        form.popdown();
    });
}

#[test]
fn the_tools_and_their_popovers_fit_the_window_without_scrolling() {
    run_gtk_test(|| {
        let Some(fixture) = fixture("rail-reachability", |_| {}) else {
            return;
        };
        let widgets = &fixture.widgets;
        let runtime = &widgets.feature_runtime;
        for (width, height) in [(DEFAULT_WIDTH, DEFAULT_HEIGHT), (DEFAULT_WIDTH, 700)] {
            widgets.root.set_size_request(width, height);
            wait_for_frame(&fixture.window);
            assert_eq!(widgets.scroller.vadjustment().value(), 0.0);
            let obs = obs_row(widgets);
            for tool in [
                obs.clone().upcast::<gtk::Widget>(),
                widgets.help_menu.clone().upcast(),
                new_button(widgets).upcast(),
            ] {
                let bounds = tool.compute_bounds(&widgets.root).unwrap();
                assert!(
                    bounds.y() >= 0.0 && bounds.y() + bounds.height() <= height as f32,
                    "a tool is inside {width}x{height} without scrolling: {bounds:?}"
                );
            }
            obs.emit_clicked();
            let settings = runtime.obs_form().popover().clone();
            assert!(settings.is_visible(), "OBS opens at {width}x{height}");
            wait_for_frame(&settings);
            assert!(
                settings.width() <= width && settings.height() <= height,
                "OBS popover {}x{} fits {width}x{height}",
                settings.width(),
                settings.height()
            );
            settings.popdown();
            let menu = &widgets.help_menu;
            let panel = menu.popover().unwrap();
            let autohide = panel.is_autohide();
            panel.set_autohide(false);
            menu.popup();
            assert!(panel.is_visible(), "Menu opens at {width}x{height}");
            assert!(panel.width() <= width && panel.height() <= height);
            menu.popdown();
            panel.set_autohide(autohide);
        }
    });
}

/// The three panels never scroll as a whole, even in a short window (L-sidebars); scrolling
/// the library's list inside its panel leaves the sidebar where it is.
#[test]
fn the_sidebar_does_not_move_when_a_panel_scrolls() {
    run_gtk_test(|| {
        let Some(fixture) = fixture("rail-fixed", |_| {}) else {
            return;
        };
        let widgets = &fixture.widgets;
        widgets.root.set_size_request(DEFAULT_WIDTH, 480);
        wait_for_frame(&fixture.window);
        let frame = widgets.scroller.vadjustment();
        assert!(
            frame.upper() <= frame.page_size(),
            "the panels never scroll as a whole: {} vs {}",
            frame.upper(),
            frame.page_size()
        );
        let list = descendant_with_class(widgets.root.upcast_ref(), "step-scroll")
            .and_downcast::<gtk::ScrolledWindow>()
            .expect("the step panel's scroller");
        let adjustment = list.vadjustment();
        assert!(
            adjustment.upper() > adjustment.page_size(),
            "the steps scroll inside the panel: {} vs {}",
            adjustment.upper(),
            adjustment.page_size()
        );
        let tracked = |widgets: &MonitorWidgets| {
            [
                top(&obs_row(widgets), widgets),
                top(&new_button(widgets), widgets),
                top(
                    &tree_support::row(&widgets.feature_runtime, "Base"),
                    widgets,
                ),
            ]
        };
        let before = tracked(widgets);
        adjustment.set_value(adjustment.upper() - adjustment.page_size());
        wait_for_frame(&fixture.window);
        assert!(adjustment.value() > 0.0);
        assert_eq!(tracked(widgets), before, "the sidebar stays put");
    });
}

#[test]
fn the_panel_actions_stay_visible_while_the_form_scrolls() {
    run_gtk_test(|| {
        let Some(fixture) = fixture("rail-sticky-heading", |_| {}) else {
            return;
        };
        let widgets = &fixture.widgets;
        let mut buttons: Vec<Button> = Vec::new();
        collect(widgets.root.upcast_ref(), &mut buttons);
        let undo = buttons
            .into_iter()
            .find(|button| {
                button
                    .tooltip_text()
                    .is_some_and(|tip| tip.starts_with("Undo"))
            })
            .expect("Undo");
        let row = descendant_with_class(widgets.root.upcast_ref(), "step-actions")
            .expect("the footer's buttons");
        assert!(undo.is_ancestor(&row));
        // An action is chosen, so step 1 shows its form.
        widgets.binding_ui.action_picker.set_selected(1);
        widgets.binding_ui.update_action_visibility();
        wait_for_frame(&fixture.window);
        assert!(sidebar_settings(widgets).is_mapped(), "the form shows");
        // A tiny form region forces the form to scroll.
        let region = sidebar_settings(widgets)
            .ancestor(gtk::ScrolledWindow::static_type())
            .and_downcast::<gtk::ScrolledWindow>()
            .expect("form scroller");
        assert!(
            !row.is_ancestor(&region),
            "the actions stay outside the scrolled form"
        );
        region.set_max_content_height(60);
        // Taller than the window, so the form scrolls whatever height its region gets.
        let filler = GtkBox::new(Orientation::Vertical, 0);
        filler.set_size_request(-1, DEFAULT_HEIGHT);
        sidebar_settings(widgets)
            .downcast::<GtkBox>()
            .expect("form box")
            .append(&filler);
        wait_for_frame(&fixture.window);
        let before = row.compute_bounds(&widgets.root).unwrap();
        let adjustment = region.vadjustment();
        assert!(
            adjustment.upper() > adjustment.page_size(),
            "the form scrolls"
        );
        adjustment.set_value(adjustment.upper() - adjustment.page_size());
        wait_for_frame(&fixture.window);
        assert!(adjustment.value() > 0.0);
        let after = row.compute_bounds(&widgets.root).unwrap();
        assert_eq!(before.y(), after.y(), "the actions do not scroll");
        assert!(after.y() >= 0.0 && after.y() + after.height() <= widgets.root.height() as f32);
    });
}

/// Opt-in capture of the whole main window at the default width, 700 high, in both themes.
#[test]
fn main_window_capture() {
    run_gtk_test(|| {
        let Some(directory) = std::env::var_os("STREAMDECK_CATALOG_QA_DIR") else {
            return;
        };
        // Production registers the bundled icons at startup, before any window.
        if init_gtk_for_test() {
            app_icon::register().unwrap();
        }
        let Some(fixture) = fixture("rail-capture", |_| {}) else {
            return;
        };
        std::fs::create_dir_all(&directory).unwrap();
        let widgets = &fixture.widgets;
        widgets.root.set_size_request(DEFAULT_WIDTH, 700);
        let settings = widgets.root.settings();
        let (theme, dark) = (
            settings.gtk_theme_name(),
            settings.is_gtk_application_prefer_dark_theme(),
        );
        for (name, prefer_dark) in [("dark", true), ("light", false)] {
            settings.set_gtk_theme_name(Some(if prefer_dark {
                "Adwaita-dark"
            } else {
                "Adwaita"
            }));
            settings.set_gtk_application_prefer_dark_theme(prefer_dark);
            wait_for_frame(&fixture.window);
            rendered_texture(&fixture.window, &widgets.root)
                .save_to_png(std::path::Path::new(&directory).join(format!("main-{name}.png")))
                .unwrap();
        }
        settings.set_gtk_theme_name(theme.as_deref());
        settings.set_gtk_application_prefer_dark_theme(dark);
    });
}

#[test]
fn the_main_window_opens_at_1150_by_884() {
    // The app window and the Hyprland float request both read these constants;
    // a presented window reports its live size, not the requested default (DESIGN.md).
    assert_eq!((DEFAULT_WIDTH, DEFAULT_HEIGHT), (1150, 884));
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        let window = ApplicationWindow::builder()
            .default_width(DEFAULT_WIDTH)
            .default_height(DEFAULT_HEIGHT)
            .build();
        assert_eq!(window.default_size(), (DEFAULT_WIDTH, DEFAULT_HEIGHT));
        window.destroy();
    });
}
