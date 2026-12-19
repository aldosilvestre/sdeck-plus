//! The horizontal profile bar and Inspector controls remain accessible while editing.
use super::organize_popover_tests::dialog_titled;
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

fn rail_label(widgets: &MonitorWidgets, text: &str) -> Label {
    let mut labels: Vec<Label> = Vec::new();
    collect(
        widgets.feature_runtime.profile_tabs().upcast_ref(),
        &mut labels,
    );
    labels
        .into_iter()
        .find(|label| label.text() == text)
        .unwrap_or_else(|| panic!("rail label {text}"))
}

pub(super) fn new_profile_button(widgets: &MonitorWidgets) -> Button {
    new_profile_button_in(widgets.feature_runtime.profile_tabs())
}

pub(super) fn new_profile_button_in(tabs: &gtk::Notebook) -> Button {
    let mut buttons: Vec<Button> = Vec::new();
    collect(tabs.upcast_ref(), &mut buttons);
    buttons
        .into_iter()
        .find(|button| button.has_css_class("rail-new-profile"))
        .expect("flat New profile button in the rail")
}

fn top(widget: &impl IsA<gtk::Widget>, widgets: &MonitorWidgets) -> f32 {
    widget.compute_bounds(&widgets.root).unwrap().y()
}

#[test]
fn the_profile_bar_keeps_creation_tabs_obs_and_status_in_one_row() {
    run_gtk_test(|| {
        let Some(fixture) = fixture("rail-order", |_| {}) else {
            return;
        };
        let widgets = &fixture.widgets;
        wait_for_frame(&fixture.window);
        let tabs = widgets.feature_runtime.profile_tabs();
        let badge = {
            let mut labels: Vec<Label> = Vec::new();
            collect(tabs.upcast_ref(), &mut labels);
            labels
                .into_iter()
                .find(|label| label.has_css_class("rail-badge"))
                .expect("connection badge")
        };
        let new_profile = new_profile_button(widgets);
        let profiles_heading = rail_label(widgets, "PROFILES");
        let base_tab = rail_label(widgets, "Base");
        let bounds = |widget: &gtk::Widget| widget.compute_bounds(&widgets.root).unwrap();
        let tools = [
            bounds(profiles_heading.upcast_ref()),
            bounds(new_profile.upcast_ref()),
            bounds(base_tab.upcast_ref()),
            bounds(widgets.obs_menu.upcast_ref()),
            bounds(badge.upcast_ref()),
        ];
        let center = |rect: &gtk::graphene::Rect| rect.y() + rect.height() / 2.0;
        for pair in tools.windows(2) {
            assert!(pair[0].x() + pair[0].width() <= pair[1].x());
            assert!((center(&pair[0]) - center(&pair[1])).abs() < 4.0);
        }
        assert!(!widgets.help_menu.is_ancestor(tabs));
        let content = bounds(widgets.scroller.upcast_ref());
        for tool in tools {
            assert!(tool.y() + tool.height() <= content.y());
        }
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
        assert!(
            !menu.is_ancestor(widgets.feature_runtime.profile_tabs()),
            "Menu is not in the rail"
        );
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
fn every_rail_tool_explains_what_it_does_in_its_tooltip_and_accessible_description() {
    run_gtk_test(|| {
        let Some(fixture) = fixture("rail-tooltips", |_| {}) else {
            return;
        };
        let widgets = &fixture.widgets;
        for (name, tool) in [("OBS", &widgets.obs_menu), ("Menu", &widgets.help_menu)] {
            let tip = tool.tooltip_text().expect("tool tooltip");
            assert!(
                tip.starts_with(&format!("{name}: ")) && tip.len() > name.len() + 20,
                "{name} tooltip says what it does: {tip:?}"
            );
        }
        let add = new_profile_button(widgets);
        assert!(add
            .tooltip_text()
            .is_some_and(|tip| tip.starts_with("New profile: ")));
    });
}

#[test]
fn new_profile_in_the_rail_opens_the_new_profile_dialog() {
    run_gtk_test(|| {
        let Some(fixture) = fixture("rail-new-profile", |_| {}) else {
            return;
        };
        let button = new_profile_button(&fixture.widgets);
        button.emit_clicked();
        let dialog = dialog_titled(&fixture.window, "New profile");
        dialog.close();
    });
}

#[test]
fn the_rail_tools_and_their_popovers_fit_the_window_without_scrolling() {
    run_gtk_test(|| {
        let Some(fixture) = fixture("rail-reachability", |_| {}) else {
            return;
        };
        let widgets = &fixture.widgets;
        for (width, height) in [(DEFAULT_WIDTH, DEFAULT_HEIGHT), (1080, 700)] {
            widgets.root.set_size_request(width, height);
            wait_for_frame(&fixture.window);
            assert_eq!(widgets.scroller.vadjustment().value(), 0.0);
            for (name, tool) in [("OBS", &widgets.obs_menu), ("Menu", &widgets.help_menu)] {
                let bounds = tool.compute_bounds(&widgets.root).unwrap();
                assert!(
                    bounds.y() >= 0.0 && bounds.y() + bounds.height() <= height as f32,
                    "{name} is inside {width}x{height} without scrolling: {bounds:?}"
                );
                let panel = tool.popover().unwrap();
                let autohide = panel.is_autohide();
                panel.set_autohide(false);
                tool.popup();
                assert!(panel.is_visible(), "{name} opens at {width}x{height}");
                assert!(
                    panel.width() <= width && panel.height() <= height,
                    "{name} popover {}x{} fits {width}x{height}",
                    panel.width(),
                    panel.height()
                );
                tool.popdown();
                panel.set_autohide(autohide);
            }
        }
    });
}

/// The three panels never scroll as a whole, even in a short window (L-sidebars); scrolling
/// the library's list inside its panel leaves the profile bar where it is.
#[test]
fn the_profile_bar_does_not_move_when_a_panel_scrolls() {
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
        let list = descendant_with_class(widgets.root.upcast_ref(), "catalog-list")
            .and_then(|list| list.ancestor(gtk::ScrolledWindow::static_type()))
            .and_downcast::<gtk::ScrolledWindow>()
            .expect("the action list's scroller");
        let adjustment = list.vadjustment();
        assert!(
            adjustment.upper() > adjustment.page_size(),
            "the action list scrolls inside the library: {} vs {}",
            adjustment.upper(),
            adjustment.page_size()
        );
        let tracked = |widgets: &MonitorWidgets| {
            [
                top(&widgets.obs_menu, widgets),
                top(&rail_label(widgets, "PROFILES"), widgets),
                top(&rail_label(widgets, "Base"), widgets),
            ]
        };
        let before = tracked(widgets);
        adjustment.set_value(adjustment.upper() - adjustment.page_size());
        wait_for_frame(&fixture.window);
        assert!(adjustment.value() > 0.0);
        assert_eq!(tracked(widgets), before, "the profile bar stays put");
    });
}

#[test]
fn the_inspector_actions_stay_visible_while_the_form_scrolls() {
    run_gtk_test(|| {
        let Some(fixture) = fixture("rail-sticky-heading", |_| {}) else {
            return;
        };
        let widgets = &fixture.widgets;
        let mut buttons: Vec<Button> = Vec::new();
        collect(widgets.root.upcast_ref(), &mut buttons);
        let save = buttons
            .into_iter()
            .find(|button| {
                button
                    .tooltip_text()
                    .is_some_and(|tip| tip.starts_with("Save binding"))
            })
            .expect("Save binding");
        let row = save.parent().unwrap();
        assert!(row.has_css_class("inspector-actions"));
        // A tiny form region forces the form to scroll.
        let region = widgets
            .binding_ui
            .action_picker
            .ancestor(gtk::ScrolledWindow::static_type());
        let region = region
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

/// Opt-in capture of the whole main window at 1080x700 in both themes.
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
        widgets.root.set_size_request(1080, 700);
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
            if prefer_dark {
                let adjustment = widgets.scroller.vadjustment();
                adjustment.set_value(adjustment.upper() - adjustment.page_size());
                wait_for_frame(&fixture.window);
                rendered_texture(&fixture.window, &widgets.root)
                    .save_to_png(std::path::Path::new(&directory).join("main-dark-scrolled.png"))
                    .unwrap();
                adjustment.set_value(0.0);
                wait_for_frame(&fixture.window);
            }
        }
        settings.set_gtk_theme_name(theme.as_deref());
        settings.set_gtk_application_prefer_dark_theme(dark);
    });
}

/// The PROFILES heading reads as a plain label (regular weight, a dimmer grey than the
/// helper text) so it does not look clickable; only the New profile "+" stays strong.
#[test]
fn the_profiles_heading_is_dim_and_regular_while_new_profile_stays_strong() {
    run_gtk_test(|| {
        let Some(fixture) = fixture("rail-heading-dim", |_| {}) else {
            return;
        };
        let heading = rail_label(&fixture.widgets, "PROFILES");
        let weight = heading.pango_context().font_description().unwrap().weight();
        assert_eq!(weight, gtk::pango::Weight::Normal, "PROFILES is not bold");
        let same = |color: gtk::gdk::RGBA, hex: u32| {
            let channel = |shift: u32| f32::from(((hex >> shift) & 0xff) as u8) / 255.0;
            (color.red() - channel(16)).abs() < 0.01
                && (color.green() - channel(8)).abs() < 0.01
                && (color.blue() - channel(0)).abs() < 0.01
                && (color.alpha() - 1.0).abs() < 0.01
        };
        // desk_faint: dark #858e98 (4.6:1 on the rail), light #6b7682 (4.6:1).
        #[allow(deprecated)]
        let heading_color = heading.style_context().color();
        assert!(
            same(heading_color, 0x858e98) || same(heading_color, 0x6b7682),
            "PROFILES uses desk_faint: {heading_color:?}"
        );
        let plus = new_profile_button(&fixture.widgets)
            .child()
            .and_downcast::<gtk::Image>()
            .expect("the + icon");
        // desk_ink: dark #f1f4f7, light #242c35.
        #[allow(deprecated)]
        let plus_color = plus.style_context().color();
        assert!(
            same(plus_color, 0xf1f4f7) || same(plus_color, 0x242c35),
            "the + keeps the full ink colour: {plus_color:?}"
        );
    });
}

#[test]
fn the_main_window_opens_at_1150_by_884() {
    // The app window and the Hyprland float request both read these constants;
    // a presented window reports its live size, not the requested default. The width is the
    // 1120px of before the library's scrollbar gutter, plus the gutter and 10px (DESIGN.md).
    assert_eq!((DEFAULT_WIDTH, DEFAULT_HEIGHT), (1150, 884));
    assert_eq!(DEFAULT_WIDTH, 1120 + LIBRARY_GUTTER + 10);
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        let window = ApplicationWindow::builder()
            .default_width(DEFAULT_WIDTH)
            .default_height(DEFAULT_HEIGHT)
            .build();
        assert_eq!(window.default_size(), (DEFAULT_WIDTH, DEFAULT_HEIGHT));
    });
}
