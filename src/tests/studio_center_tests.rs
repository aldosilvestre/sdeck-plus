//! The centre column of the guided workspace: the page breadcrumb and the guide of an empty page
//! (odd/tasks/guided-workspace.md T5 and T8; S3, S6, S7). Both are built on their own in a test
//! window; the deck beside the guide is the production hardware preview over scratch stores.
//!
//! `STREAMDECK_STUDIO_CENTER_QA_DIR=<dir>` also writes dark and light PNGs of the column.
use super::preview_model_tests::descendants_of;
use super::*;
use crate::studio::{
    breadcrumb::{Breadcrumb, BreadcrumbIntent, PagePath},
    guide::{EmptyPageGuide, GuideIntent, QuickStart},
};
use sdeck_plus::{
    device_model::{DeviceModel, PLUS, VIRTUAL_CLASSIC},
    local_artwork::ArtworkStore,
    organization::{Crumb, NavigationAction},
};
use std::path::PathBuf;

/// The centre column at the smallest window (935x480): today's side panels (270 and 298) and the
/// 55px header around it.
const SMALL_COLUMN: (i32, i32) = (367, 425);
/// The centre column at the default window (1150x884).
const DEFAULT_COLUMN: (i32, i32) = (582, 829);

/// A window showing `widgets` one above the other in a canvas of exactly `width` x `height`
/// (more only when their minimum needs it). Destroyed with the value.
struct Mounted {
    window: ApplicationWindow,
    column: GtkBox,
}

impl Mounted {
    fn new(width: i32, height: i32, widgets: &[&gtk::Widget]) -> Self {
        gtk::Settings::default()
            .expect("GTK settings")
            .set_gtk_enable_animations(false);
        let window = ApplicationWindow::builder()
            .default_width(DEFAULT_WIDTH)
            .default_height(DEFAULT_HEIGHT)
            .build();
        install_style(&window);
        let column = GtkBox::new(Orientation::Vertical, 8);
        column.add_css_class("app-shell");
        column.add_css_class("studio-canvas");
        column.set_size_request(width, height);
        for widget in widgets {
            column.append(*widget);
        }
        let stage = gtk::Fixed::new();
        stage.put(&column, 0.0, 0.0);
        window.set_child(Some(&stage));
        window.present();
        wait_for_frame(&window);
        Self { window, column }
    }

    fn resize(&self, width: i32, height: i32) {
        self.column.set_size_request(width, height);
        wait_for_frame(&self.window);
        wait_for_frame(&self.window);
    }

    fn focused(&self) -> Option<gtk::Widget> {
        gtk::prelude::RootExt::focus(&self.window)
    }
}

impl Drop for Mounted {
    fn drop(&mut self) {
        self.window.destroy();
    }
}

fn with_class<T: IsA<gtk::Widget> + glib::object::IsClass>(
    root: &impl IsA<gtk::Widget>,
    class: &str,
) -> Vec<T> {
    descendants_of::<T>(root.upcast_ref())
        .into_iter()
        .filter(|widget| widget.upcast_ref::<gtk::Widget>().has_css_class(class))
        .collect()
}

fn one<T: IsA<gtk::Widget> + glib::object::IsClass>(
    root: &impl IsA<gtk::Widget>,
    class: &str,
) -> T {
    let mut found = with_class::<T>(root, class);
    assert_eq!(found.len(), 1, "one .{class}");
    found.remove(0)
}

fn texts(labels: &[Label]) -> Vec<String> {
    labels
        .iter()
        .map(|label| label.text().to_string())
        .collect()
}

/// `widget`'s rectangle inside `container` as (left, top, right, bottom).
fn rect(widget: &impl IsA<gtk::Widget>, container: &impl IsA<gtk::Widget>) -> [f32; 4] {
    let bounds = widget
        .compute_bounds(container)
        .expect("widgets share an ancestor");
    [
        bounds.x(),
        bounds.y(),
        bounds.x() + bounds.width(),
        bounds.y() + bounds.height(),
    ]
}

/// Every mapped widget of `widgets` lies inside `container` and none covers another.
fn assert_inside_and_apart(widgets: &[gtk::Widget], container: &impl IsA<gtk::Widget>) {
    let width = container.upcast_ref::<gtk::Widget>().width() as f32;
    let shown: Vec<_> = widgets
        .iter()
        .filter(|widget| widget.is_mapped())
        .map(|widget| (widget, rect(widget, container)))
        .collect();
    for (index, (widget, [left, top, right, bottom])) in shown.iter().enumerate() {
        assert!(
            *left >= 0.0 && *right <= width && widget.width() > 0,
            "{widget:?} leaves the column: {left}..{right} of {width}"
        );
        for (other, [other_left, other_top, other_right, other_bottom]) in &shown[index + 1..] {
            let apart = right <= other_left
                || other_right <= left
                || bottom <= other_top
                || other_bottom <= top;
            assert!(apart, "{widget:?} overlaps {other:?}");
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Breadcrumb

fn profile(name: &str, key: &str) -> Crumb {
    Crumb::Profile {
        name: name.into(),
        key: key.into(),
    }
}

fn page(name: &str, key: &str) -> Crumb {
    Crumb::Page {
        name: name.into(),
        key: key.into(),
    }
}

fn folder(name: &str, key: &str) -> Crumb {
    Crumb::Folder {
        name: name.into(),
        key: key.into(),
    }
}

/// Base / Everyday / Audio mix / Mixer, page 2 of 3.
fn mixer_path() -> PagePath {
    PagePath {
        trail: vec![
            profile("Base", "Base"),
            page("Everyday", "Base"),
            folder("Audio mix", "mixer-1"),
            page("Mixer", "mixer-2"),
        ],
        page: 2,
        pages: 3,
        previous: true,
        next: true,
        parent: true,
    }
}

/// Seven steps: the current page sits two folders deep.
fn deep_path() -> PagePath {
    PagePath {
        trail: vec![
            profile("Studio", "studio"),
            page("Everyday page", "studio"),
            folder("Audio mixing desk", "audio"),
            page("Microphones", "mics"),
            folder("Broadcast lighting", "lights"),
            page("Scene presets", "scenes"),
            page("Interview", "interview"),
        ],
        page: 1,
        pages: 2,
        previous: false,
        next: true,
        parent: true,
    }
}

fn breadcrumb() -> (Breadcrumb, Rc<RefCell<Vec<BreadcrumbIntent>>>) {
    let intents = Rc::new(RefCell::new(Vec::new()));
    let seen = intents.clone();
    let breadcrumb = Breadcrumb::new(move |intent| seen.borrow_mut().push(intent));
    (breadcrumb, intents)
}

fn mounted_breadcrumb(path: &PagePath, width: i32) -> (Mounted, Breadcrumb) {
    let (breadcrumb, _) = breadcrumb();
    breadcrumb.show(path);
    let mounted = Mounted::new(width, 120, &[breadcrumb.root().upcast_ref()]);
    (mounted, breadcrumb)
}

fn nav(breadcrumb: &Breadcrumb, caption: &str) -> Button {
    descendants_of::<Button>(breadcrumb.root().upcast_ref())
        .into_iter()
        .find(|button| button.tooltip_text().as_deref() == Some(caption))
        .unwrap_or_else(|| panic!("no {caption} button"))
}

/// The names of the ancestors drawn on screen, in order.
fn shown_ancestors(breadcrumb: &Breadcrumb) -> Vec<String> {
    with_class::<Button>(breadcrumb.root(), "crumb")
        .iter()
        .filter(|crumb| crumb.is_mapped())
        .map(crumb_name)
        .collect()
}

fn crumb_name(crumb: &Button) -> String {
    descendants_of::<Label>(crumb.upcast_ref())
        .first()
        .expect("the crumb's name")
        .text()
        .to_string()
}

fn more_button(breadcrumb: &Breadcrumb) -> Option<gtk::MenuButton> {
    with_class::<gtk::MenuButton>(breadcrumb.root(), "crumb-more")
        .into_iter()
        .find(|more| more.is_mapped())
}

/// The rows of the open "…" menu that are offered.
fn menu_rows(more: &gtk::MenuButton) -> Vec<Button> {
    let popover = more.popover().expect("the menu of the hidden steps");
    descendants_of::<Button>(popover.upcast_ref())
        .into_iter()
        .filter(|row| row.is_visible())
        .collect()
}

fn row_names(rows: &[Button]) -> Vec<String> {
    rows.iter().map(crumb_name).collect()
}

fn current_label(breadcrumb: &Breadcrumb) -> Label {
    one::<Label>(breadcrumb.root(), "crumb-current")
}

/// "Page N of M" reads on from the current page, wherever the path ends.
fn assert_position_follows_the_page(breadcrumb: &Breadcrumb) {
    let current = rect(&current_label(breadcrumb), breadcrumb.root());
    let position = rect(
        &one::<Label>(breadcrumb.root(), "page-position"),
        breadcrumb.root(),
    );
    let gap = position[0] - current[2];
    assert!(
        (4.0..=16.0).contains(&gap),
        "the position follows the current page: gap {gap}"
    );
}

#[test]
fn breadcrumb_shows_ancestors_as_buttons_and_the_current_page_as_text() {
    run_gtk_test(|| {
        let (mounted, breadcrumb) = mounted_breadcrumb(&mixer_path(), 700);
        assert_eq!(
            shown_ancestors(&breadcrumb),
            ["Base", "Everyday", "Audio mix"]
        );
        let crumbs = with_class::<Button>(breadcrumb.root(), "crumb");
        for (crumb, spoken) in crumbs.iter().zip([
            "Open profile Base",
            "Open page Everyday",
            "Open folder Audio mix",
        ]) {
            assert_eq!(crumb.tooltip_text().as_deref(), Some(spoken));
            accessible_name::assert_label(crumb, spoken);
            assert!(crumb.has_css_class("flat"));
        }
        let current = current_label(&breadcrumb);
        assert_eq!(current.text(), "Mixer");
        assert_eq!(current.tooltip_text().as_deref(), Some("Mixer"));
        accessible_name::assert_label(&current, "Current page: Mixer");
        assert_eq!(
            one::<Label>(breadcrumb.root(), "page-position").text(),
            "Page 2 of 3"
        );
        assert!(more_button(&breadcrumb).is_none(), "everything fits");
        for caption in ["Previous", "Next", "Parent"] {
            let button = nav(&breadcrumb, caption);
            accessible_name::assert_label(&button, caption);
            assert!(button.has_css_class("flat") && button.has_css_class("icon-only"));
        }
        // Nothing is cut or covered, and the position follows the current page.
        let mut drawn: Vec<gtk::Widget> = ["Previous", "Next", "Parent"]
            .iter()
            .map(|caption| nav(&breadcrumb, caption).upcast())
            .collect();
        drawn.extend(crumbs.into_iter().map(Cast::upcast));
        drawn.push(current.clone().upcast());
        drawn.push(one::<Label>(breadcrumb.root(), "page-position").upcast());
        assert_inside_and_apart(&drawn, &mounted.column);
        assert!(!current.layout().is_ellipsized());
        assert_position_follows_the_page(&breadcrumb);
    });
}

#[test]
fn choosing_a_step_or_an_arrow_reports_one_intent() {
    run_gtk_test(|| {
        let (breadcrumb, intents) = breadcrumb();
        breadcrumb.show(&mixer_path());
        let _mounted = Mounted::new(700, 120, &[breadcrumb.root().upcast_ref()]);
        for crumb in with_class::<Button>(breadcrumb.root(), "crumb") {
            crumb.emit_clicked();
        }
        for caption in ["Previous", "Next", "Parent"] {
            nav(&breadcrumb, caption).emit_clicked();
        }
        assert_eq!(
            *intents.borrow(),
            [
                BreadcrumbIntent::Open("Base".into()),
                BreadcrumbIntent::Open("Base".into()),
                BreadcrumbIntent::Open("mixer-1".into()),
                BreadcrumbIntent::Navigate(NavigationAction::PreviousPage),
                BreadcrumbIntent::Navigate(NavigationAction::NextPage),
                BreadcrumbIntent::Navigate(NavigationAction::ParentFolder),
            ]
        );
    });
}

#[test]
fn the_flags_say_which_arrows_work_and_updates_replace_the_path() {
    run_gtk_test(|| {
        let (mounted, breadcrumb) = mounted_breadcrumb(&mixer_path(), 700);
        let sensitive = |breadcrumb: &Breadcrumb| {
            ["Previous", "Next", "Parent"].map(|caption| nav(breadcrumb, caption).is_sensitive())
        };
        assert_eq!(sensitive(&breadcrumb), [true; 3]);
        breadcrumb.show(&PagePath {
            trail: vec![profile("OBS", "obs"), page("Page 1", "obs")],
            page: 1,
            pages: 1,
            previous: false,
            next: true,
            parent: false,
        });
        wait_for_frame(&mounted.window);
        assert_eq!(sensitive(&breadcrumb), [false, true, false]);
        assert_eq!(shown_ancestors(&breadcrumb), ["OBS"]);
        assert_eq!(current_label(&breadcrumb).text(), "Page 1");
        assert_eq!(
            with_class::<Button>(breadcrumb.root(), "crumb").len(),
            1,
            "the earlier path is gone"
        );
        assert_eq!(
            one::<Label>(breadcrumb.root(), "page-position").text(),
            "Page 1 of 1"
        );
    });
}

#[test]
fn a_long_path_collapses_the_middle_into_a_menu() {
    run_gtk_test(|| {
        let (breadcrumb, intents) = breadcrumb();
        breadcrumb.show(&deep_path());
        let mounted = Mounted::new(SMALL_COLUMN.0, 120, &[breadcrumb.root().upcast_ref()]);
        let more = more_button(&breadcrumb).expect("a menu for the middle of the path");
        assert_eq!(
            more.tooltip_text().as_deref(),
            Some("Folders and pages in between")
        );
        accessible_name::assert_label(&more, "Folders and pages in between");
        let shown = shown_ancestors(&breadcrumb);
        assert_eq!(shown.first().map(String::as_str), Some("Studio"));
        assert!(current_label(&breadcrumb).is_mapped());
        assert_eq!(current_label(&breadcrumb).text(), "Interview");

        more.popup();
        wait_for_frame(&mounted.window);
        let rows = menu_rows(&more);
        // What the menu offers and what stays on the line are the whole path, in order.
        let mut whole = vec![shown[0].clone()];
        whole.extend(row_names(&rows));
        whole.extend(shown[1..].iter().cloned());
        assert_eq!(
            whole,
            [
                "Studio",
                "Everyday page",
                "Audio mixing desk",
                "Microphones",
                "Broadcast lighting",
                "Scene presets"
            ]
        );
        assert!(!rows.is_empty());
        accessible_name::assert_label(&rows[0], "Open page Everyday page");
        rows[1].emit_clicked();
        assert_eq!(*intents.borrow(), [BreadcrumbIntent::Open("audio".into())]);
        assert!(!more.popover().unwrap().is_visible(), "choosing closes it");

        // With room for the whole path the menu goes away.
        mounted.resize(1400, 120);
        assert!(more_button(&breadcrumb).is_none());
        assert_eq!(shown_ancestors(&breadcrumb).len(), 6);
    });
}

#[test]
fn the_nearest_parents_stay_when_only_some_steps_fit() {
    run_gtk_test(|| {
        let (mounted, breadcrumb) = mounted_breadcrumb(&deep_path(), 780);
        let more = more_button(&breadcrumb).expect("some steps do not fit");
        let shown = shown_ancestors(&breadcrumb);
        assert!(shown.len() >= 2, "the parent of the page stays: {shown:?}");
        assert_eq!(shown.last().map(String::as_str), Some("Scene presets"));
        more.popup();
        wait_for_frame(&mounted.window);
        let hidden = row_names(&menu_rows(&more));
        assert_eq!(hidden.first().map(String::as_str), Some("Everyday page"));
        more.popdown();
        assert!(!current_label(&breadcrumb).layout().is_ellipsized());
        // Room the hidden steps would have used stays after the position, not before it.
        assert_position_follows_the_page(&breadcrumb);
    });
}

#[test]
fn very_long_names_are_shortened_and_kept_whole_in_the_tooltips() {
    run_gtk_test(|| {
        let long_profile = "Streaming and recording profile for the big studio";
        let long_page = "Interview with the guests of the second afternoon programme";
        let path = PagePath {
            trail: vec![
                profile(long_profile, "p"),
                folder("A folder with a name that never seems to end", "f"),
                page(long_page, "k"),
            ],
            page: 12,
            pages: 14,
            previous: true,
            next: true,
            parent: true,
        };
        let (mounted, breadcrumb) = mounted_breadcrumb(&path, SMALL_COLUMN.0);
        assert_eq!(
            mounted.column.width(),
            SMALL_COLUMN.0,
            "long names never widen the column"
        );
        let current = current_label(&breadcrumb);
        assert!(current.is_mapped() && current.layout().is_ellipsized());
        assert_eq!(current.tooltip_text().as_deref(), Some(long_page));
        accessible_name::assert_label(&current, &format!("Current page: {long_page}"));
        let first = with_class::<Button>(breadcrumb.root(), "crumb").remove(0);
        assert!(first.is_mapped());
        assert_eq!(
            first.tooltip_text(),
            Some(format!("Open profile {long_profile}").into())
        );
        let mut drawn: Vec<gtk::Widget> = ["Previous", "Next", "Parent"]
            .iter()
            .map(|caption| nav(&breadcrumb, caption).upcast())
            .collect();
        drawn.push(first.upcast());
        drawn.push(more_button(&breadcrumb).expect("the folder").upcast());
        drawn.push(current.upcast());
        drawn.push(one::<Label>(breadcrumb.root(), "page-position").upcast());
        assert_inside_and_apart(&drawn, &mounted.column);
    });
}

#[test]
fn a_narrow_line_puts_the_position_under_the_path_so_the_names_stay_whole() {
    run_gtk_test(|| {
        // Both names fit this line, not the position beside them.
        let path = PagePath {
            trail: vec![profile("Everyday", "Everyday"), page("Page 1", "Everyday")],
            page: 1,
            pages: 3,
            previous: false,
            next: true,
            parent: false,
        };
        let (mounted, breadcrumb) = mounted_breadcrumb(&path, 320);
        let first = with_class::<Button>(breadcrumb.root(), "crumb").remove(0);
        let name = descendants_of::<Label>(first.upcast_ref()).remove(0);
        let current = current_label(&breadcrumb);
        assert!(
            !name.layout().is_ellipsized(),
            "the profile's name is whole"
        );
        assert!(
            !current.layout().is_ellipsized(),
            "the page's name is whole"
        );
        let position = one::<Label>(breadcrumb.root(), "page-position");
        assert!(position.is_mapped());
        assert_eq!(position.text(), "Page 1 of 3");
        let under = rect(&position, breadcrumb.root());
        assert!(
            under[1] >= rect(&current, breadcrumb.root())[3],
            "the position is on its own line: {under:?}"
        );
        let mut drawn: Vec<gtk::Widget> = ["Previous", "Next", "Parent"]
            .iter()
            .map(|caption| nav(&breadcrumb, caption).upcast())
            .collect();
        drawn.extend([first.upcast(), current.upcast(), position.upcast()]);
        assert_inside_and_apart(&drawn, &mounted.column);
        // With room again it reads on from the page.
        mounted.resize(700, 120);
        assert_position_follows_the_page(&breadcrumb);
    });
}

#[test]
fn the_narrowest_line_still_names_the_page() {
    run_gtk_test(|| {
        let path = PagePath {
            trail: vec![profile("Everyday", "Everyday"), page("Page 1", "Everyday")],
            page: 1,
            pages: 3,
            previous: false,
            next: true,
            parent: false,
        };
        let (mounted, breadcrumb) = mounted_breadcrumb(&path, 120);
        assert!(mounted.column.width() > 120, "it keeps its least width");
        let current = current_label(&breadcrumb);
        assert!(
            !current.layout().is_ellipsized(),
            "the page's name is whole"
        );
        assert!(one::<Label>(breadcrumb.root(), "page-position").is_mapped());
    });
}

#[test]
fn a_message_without_a_position_shows_alone() {
    run_gtk_test(|| {
        let message = "Organization unavailable · page bindings remain editable";
        let path = PagePath {
            trail: vec![page(message, "")],
            ..PagePath::default()
        };
        let (_mounted, breadcrumb) = mounted_breadcrumb(&path, 700);
        assert_eq!(current_label(&breadcrumb).text(), message);
        assert!(!one::<Label>(breadcrumb.root(), "page-position").is_visible());
        assert!(shown_ancestors(&breadcrumb).is_empty());
        assert!(more_button(&breadcrumb).is_none());
        for caption in ["Previous", "Next", "Parent"] {
            assert!(!nav(&breadcrumb, caption).is_sensitive());
        }
        // Without a path there is no page to number.
        breadcrumb.show(&PagePath {
            page: 1,
            pages: 2,
            ..PagePath::default()
        });
        assert!(with_class::<Label>(breadcrumb.root(), "crumb-current").is_empty());
        assert!(!one::<Label>(breadcrumb.root(), "page-position").is_visible());
    });
}

/// What has the keyboard focus, in words.
fn focus_name(mounted: &Mounted) -> Option<String> {
    let focused = mounted.focused()?;
    let mut widget = Some(focused.clone());
    while let Some(current) = widget {
        if current.has_css_class("crumb-more") {
            return Some("…".into());
        }
        if current.has_css_class("page-guide-menu") {
            return Some("Quick start".into());
        }
        widget = current.parent();
    }
    let button = focused.downcast::<Button>().ok()?;
    if button.has_css_class("crumb") || button.has_css_class("page-guide-choice") {
        return Some(crumb_name(&button));
    }
    button.tooltip_text().map(Into::into)
}

/// The focus chain that Tab walks from the start of the window.
fn tab_stops(mounted: &Mounted) -> Vec<String> {
    gtk::prelude::GtkWindowExt::set_focus(&mounted.window, gtk::Widget::NONE);
    let mut stops = Vec::new();
    while mounted.window.child_focus(gtk::DirectionType::TabForward) {
        let Some(name) = focus_name(mounted) else {
            break;
        };
        if stops.contains(&name) {
            break;
        }
        stops.push(name);
    }
    stops
}

#[test]
fn the_keyboard_reaches_every_control_of_the_breadcrumb() {
    run_gtk_test(|| {
        let (mounted, breadcrumb) = mounted_breadcrumb(&mixer_path(), 700);
        assert_eq!(
            tab_stops(&mounted),
            [
                "Previous",
                "Next",
                "Parent",
                "Base",
                "Everyday",
                "Audio mix"
            ]
        );
        // Arrows that cannot act and steps inside the menu are not stops of their own.
        breadcrumb.show(&deep_path());
        mounted.resize(SMALL_COLUMN.0, 120);
        let stops = tab_stops(&mounted);
        assert_eq!(&stops[..4], ["Next", "Parent", "Studio", "…"]);
        assert_eq!(stops[4..], shown_ancestors(&breadcrumb)[1..]);
    });
}

#[test]
fn an_update_keeps_the_keyboard_focus_on_the_path() {
    run_gtk_test(|| {
        let (mounted, breadcrumb) = mounted_breadcrumb(&mixer_path(), 700);
        let everyday = with_class::<Button>(breadcrumb.root(), "crumb").remove(1);
        assert!(everyday.grab_focus());
        // Opening "Everyday" makes it the current page: the focus moves to the step before it.
        breadcrumb.show(&PagePath {
            trail: vec![profile("Base", "Base"), page("Everyday", "Base")],
            page: 1,
            pages: 2,
            previous: false,
            next: true,
            parent: false,
        });
        wait_for_frame(&mounted.window);
        assert_eq!(focus_name(&mounted).as_deref(), Some("Base"));
        // A path that is shown again keeps the focused step.
        breadcrumb.show(&mixer_path());
        wait_for_frame(&mounted.window);
        assert_eq!(focus_name(&mounted).as_deref(), Some("Base"));
    });
}

// ---------------------------------------------------------------------------------------------
// Guide of an empty page

fn choices() -> Vec<QuickStart> {
    [
        ("play-pause", "Play / pause", BindingIcon::PlayPause),
        ("mute", "Mute", BindingIcon::Mute),
        ("scene", "Switch scene", BindingIcon::ObsScene),
    ]
    .into_iter()
    .map(|(id, label, icon)| QuickStart {
        id: id.into(),
        label: label.into(),
        icon,
    })
    .collect()
}

fn guide(
    model: &DeviceModel,
    choices: &[QuickStart],
) -> (EmptyPageGuide, Rc<RefCell<Vec<GuideIntent>>>) {
    let intents = Rc::new(RefCell::new(Vec::new()));
    let seen = intents.clone();
    let guide = EmptyPageGuide::new(model, choices, move |intent| seen.borrow_mut().push(intent));
    (guide, intents)
}

fn guide_choices(guide: &EmptyPageGuide) -> Vec<Button> {
    with_class::<Button>(guide.root(), "page-guide-choice")
}

fn dismiss_button(guide: &EmptyPageGuide) -> Button {
    one::<Button>(guide.root(), "page-guide-dismiss")
}

/// The "Quick start" button that stands for the choices when there is no room for them.
fn quick_menu(guide: &EmptyPageGuide) -> Option<gtk::MenuButton> {
    with_class::<gtk::MenuButton>(guide.root(), "page-guide-menu")
        .into_iter()
        .find(|menu| menu.is_mapped())
}

fn step_texts(guide: &EmptyPageGuide) -> Vec<String> {
    texts(&with_class::<Label>(guide.root(), "page-guide-step-text"))
}

#[test]
fn the_guide_shows_only_on_an_empty_page_that_was_not_dismissed() {
    run_gtk_test(|| {
        let (guide, _) = guide(&PLUS, &choices());
        assert!(!guide.root().get_visible(), "hidden until a page is shown");
        for (empty, dismissed, visible) in [
            (true, false, true),
            (false, false, false),
            (true, true, false),
            (false, true, false),
            (true, false, true),
        ] {
            guide.show(empty, dismissed);
            assert_eq!(
                guide.root().get_visible(),
                visible,
                "empty {empty}, dismissed {dismissed}"
            );
        }
    });
}

#[test]
fn the_guide_words_its_steps_for_what_each_model_has() {
    run_gtk_test(|| {
        let click_key = "Click a key on the deck";
        let all_controls = "Click a key, touch section or dial on the deck";
        let choose = "Choose an action in What it does";
        let press = "Press it on your Stream Deck";
        let expected = [
            (
                "plus",
                [
                    all_controls,
                    choose,
                    "Press, tap or turn it on your Stream Deck",
                ],
            ),
            (
                "plus-xl",
                [
                    all_controls,
                    choose,
                    "Press, tap or turn it on your Stream Deck",
                ],
            ),
            ("classic", [click_key, choose, press]),
            ("xl", [click_key, choose, press]),
            (
                "neo",
                [
                    "Click a key or touch button on the deck",
                    choose,
                    "Press or touch it on your Stream Deck",
                ],
            ),
            ("mini", [click_key, choose, press]),
            (
                "virtual-classic",
                [click_key, choose, "Press it on the Virtual Deck page"],
            ),
        ];
        let models: Vec<_> = DeviceModel::connectable().collect();
        assert_eq!(
            models.iter().map(|model| model.id).collect::<Vec<_>>(),
            expected.map(|(id, _)| id)
        );
        for (model, (_, steps)) in models.into_iter().zip(expected) {
            let (guide, _) = guide(model, &choices());
            guide.show(true, false);
            assert_eq!(step_texts(&guide), steps, "{}", model.id);
            assert_eq!(
                texts(&with_class::<Label>(guide.root(), "page-guide-number")),
                ["1", "2", "3"]
            );
            assert_eq!(
                one::<Label>(guide.root(), "page-guide-title").text(),
                "This page is empty"
            );
            // The virtual model is only ever called the Virtual Deck (L50).
            for label in descendants_of::<Label>(guide.root().upcast_ref()) {
                assert!(!(model.is_virtual() && label.text().contains("Classic")));
            }
        }
    });
}

#[test]
fn quick_start_choices_report_their_ids() {
    run_gtk_test(|| {
        let (guide, intents) = guide(&PLUS, &choices());
        guide.show(true, false);
        let _mounted = Mounted::new(DEFAULT_COLUMN.0, 400, &[guide.root().upcast_ref()]);
        assert_eq!(
            one::<Label>(guide.root(), "page-guide-quick-label").text(),
            "Quick start:"
        );
        let buttons = guide_choices(&guide);
        for (button, choice) in buttons.iter().zip(choices()) {
            assert_eq!(crumb_name(button), choice.label);
            assert_eq!(
                button.tooltip_text().as_deref(),
                Some(choice.label.as_str())
            );
            accessible_name::assert_label(button, &choice.label);
            let icon = descendants_of::<gtk::DrawingArea>(button.upcast_ref());
            assert_eq!(icon[0].widget_name(), choice.icon.id());
            button.emit_clicked();
        }
        assert_eq!(
            *intents.borrow(),
            ["play-pause", "mute", "scene"].map(|id| GuideIntent::QuickStart(id.into()))
        );
        assert!(
            guide.root().get_visible(),
            "the caller decides what follows"
        );
    });
}

#[test]
fn a_guide_without_choices_has_no_quick_start() {
    run_gtk_test(|| {
        let (guide, _) = guide(&PLUS, &[]);
        guide.show(true, false);
        let _mounted = Mounted::new(DEFAULT_COLUMN.0, 400, &[guide.root().upcast_ref()]);
        assert!(guide_choices(&guide).is_empty());
        assert!(with_class::<Label>(guide.root(), "page-guide-quick-label")
            .iter()
            .all(|label| !label.is_mapped()));
        assert_eq!(step_texts(&guide).len(), 3);
    });
}

#[test]
fn dismissing_hides_the_guide_and_tells_the_caller_once() {
    run_gtk_test(|| {
        let (guide, intents) = guide(&PLUS, &choices());
        guide.show(true, false);
        let _mounted = Mounted::new(DEFAULT_COLUMN.0, 400, &[guide.root().upcast_ref()]);
        let dismiss = dismiss_button(&guide);
        assert_eq!(dismiss.tooltip_text().as_deref(), Some("Dismiss"));
        accessible_name::assert_label(&dismiss, "Dismiss empty page guide");
        dismiss.emit_clicked();
        assert!(!guide.root().get_visible());
        assert_eq!(*intents.borrow(), [GuideIntent::Dismiss]);
        // The caller stores it: passed back, the guide stays away.
        guide.show(true, true);
        assert!(!guide.root().get_visible());
    });
}

#[test]
fn the_keyboard_reaches_the_dismiss_button_and_every_choice() {
    run_gtk_test(|| {
        let (guide, _) = guide(&PLUS, &choices());
        guide.show(true, false);
        let mounted = Mounted::new(DEFAULT_COLUMN.0, 400, &[guide.root().upcast_ref()]);
        assert_eq!(
            tab_stops(&mounted),
            ["Dismiss", "Play / pause", "Mute", "Switch scene"]
        );
        mounted.resize(SMALL_COLUMN.0, 1);
        assert_eq!(tab_stops(&mounted), ["Quick start", "Dismiss"]);
    });
}

#[test]
fn a_short_guide_keeps_the_quick_start_first_as_choices_then_as_a_menu() {
    run_gtk_test(|| {
        let (guide, intents) = guide(&PLUS, &choices());
        guide.show(true, false);
        let mounted = Mounted::new(DEFAULT_COLUMN.0, 400, &[guide.root().upcast_ref()]);
        assert!(quick_menu(&guide).is_none());
        let (least, full, _, _) = guide
            .root()
            .measure(Orientation::Vertical, DEFAULT_COLUMN.0);
        assert!(least < full);

        // One pixel short of everything: the steps go, the choices stay, no blank card.
        mounted.resize(DEFAULT_COLUMN.0, full - 1);
        assert!(with_class::<gtk::Widget>(guide.root(), "page-guide-step")
            .iter()
            .all(|step| !step.is_mapped()));
        assert!(guide_choices(&guide)
            .iter()
            .all(|choice| choice.is_mapped()));
        assert!(quick_menu(&guide).is_none());
        let card = one::<gtk::Widget>(guide.root(), "page-guide");
        let choices_end = guide_choices(&guide)
            .iter()
            .map(|choice| rect(choice, &card)[3])
            .fold(0.0, f32::max);
        assert!(
            card.height() as f32 - choices_end < 4.0,
            "the card ends under its last line: {choices_end} of {}",
            card.height()
        );

        // Not even the choices: a menu offers the same ones.
        mounted.resize(DEFAULT_COLUMN.0, least);
        assert!(guide_choices(&guide)
            .iter()
            .all(|choice| !choice.is_mapped()));
        assert!(dismiss_button(&guide).is_mapped());
        let menu = quick_menu(&guide).expect("the quick start menu");
        accessible_name::assert_label(&menu, "Quick start");
        menu.popup();
        wait_for_frame(&mounted.window);
        let rows = menu_rows(&menu);
        assert_eq!(row_names(&rows), ["Play / pause", "Mute", "Switch scene"]);
        rows[1].emit_clicked();
        assert_eq!(*intents.borrow(), [GuideIntent::QuickStart("mute".into())]);
        assert!(!menu.popover().unwrap().is_visible(), "choosing closes it");
    });
}

/// The guide is one of the app's notes: its tone is a 16px symbolic icon at the left of its first
/// line, not a stripe down its side.
#[test]
fn the_guide_carries_its_tone_on_a_16px_icon_left_of_its_title() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        let (guide, _) = guide(&PLUS, &choices());
        guide.show(true, false);
        let mounted = Mounted::new(DEFAULT_COLUMN.0, 400, &[guide.root().upcast_ref()]);
        let card = one::<gtk::Widget>(guide.root(), "page-guide");
        let icon = one::<gtk::Image>(guide.root(), "page-guide-icon");
        assert!(icon.is_mapped());
        assert_eq!(icon.pixel_size(), 16);
        assert_eq!(
            icon.icon_name().as_deref(),
            Some("dialog-information-symbolic")
        );
        let title = one::<Label>(guide.root(), "page-guide-title");
        let (mark, words) = (rect(&icon, &card), rect(&title, &card));
        assert!(mark[2] < words[0], "left of the title: {mark:?} {words:?}");
        let middle = |bounds: [f32; 4]| (bounds[1] + bounds[3]) / 2.0;
        assert!(
            (middle(mark) - middle(words)).abs() <= 1.5,
            "on the first line: {mark:?} {words:?}"
        );
        let border = card.style_context().border();
        assert_eq!(
            [border.left(), border.right(), border.top(), border.bottom()],
            [1; 4]
        );
        // It takes room from the title only: the guide still fits the smallest column.
        mounted.resize(SMALL_COLUMN.0, SMALL_COLUMN.1);
        assert!(icon.is_mapped() && title.is_mapped());
        assert_inside_and_apart(&guide_parts(&guide), &mounted.column);
    });
}

/// Everything the guide draws, for bounds checks.
fn guide_parts(guide: &EmptyPageGuide) -> Vec<gtk::Widget> {
    let mut parts: Vec<gtk::Widget> = with_class::<gtk::Widget>(guide.root(), "page-guide-title");
    parts.extend(with_class::<gtk::Widget>(guide.root(), "page-guide-icon"));
    parts.push(dismiss_button(guide).upcast());
    parts.extend(with_class::<gtk::Widget>(guide.root(), "page-guide-step"));
    parts.extend(with_class::<gtk::Widget>(
        guide.root(),
        "page-guide-quick-label",
    ));
    parts.extend(guide_choices(guide).into_iter().map(Cast::upcast));
    parts.extend(quick_menu(guide).map(Cast::upcast));
    parts
}

#[test]
fn the_narrowest_guide_adds_no_width_and_never_shows_a_bare_ellipsis() {
    run_gtk_test(|| {
        let (guide, _) = guide(&PLUS, &choices());
        guide.show(true, false);
        let mounted = Mounted::new(100, 120, &[guide.root().upcast_ref()]);
        // The deck and the path need about 250 px: the guide must not need more.
        assert!(
            mounted.column.width() <= 250,
            "the narrowest guide is {} px wide",
            mounted.column.width()
        );
        let title = one::<Label>(guide.root(), "page-guide-title");
        let readable = title
            .create_pango_layout(Some("This p\u{2026}"))
            .pixel_size()
            .0;
        assert!(
            !title.is_child_visible() || title.width() >= readable,
            "{} px of title",
            title.width()
        );
        assert!(one::<gtk::MenuButton>(guide.root(), "page-guide-menu").is_mapped());
        // With room the title is back, whole.
        mounted.resize(400, 120);
        assert!(title.is_child_visible() && !title.layout().is_ellipsized());
    });
}

#[test]
fn a_narrow_guide_wraps_its_steps_and_choices_without_cutting_them() {
    run_gtk_test(|| {
        let mut long = choices();
        long.push(QuickStart {
            id: "plugin".into(),
            label: "A plugin action whose name goes on and on and on".into(),
            icon: BindingIcon::Plugin,
        });
        let (guide, _) = guide(&PLUS, &long);
        guide.show(true, false);
        let mounted = Mounted::new(SMALL_COLUMN.0, 600, &[guide.root().upcast_ref()]);
        assert_eq!(mounted.column.width(), SMALL_COLUMN.0);
        let parts = guide_parts(&guide);
        assert!(parts.iter().all(|part| part.is_mapped()), "there is room");
        assert_inside_and_apart(&parts, &mounted.column);
        // Wide enough, the three steps share one line.
        mounted.resize(900, 600);
        let tops: Vec<i32> = with_class::<gtk::Widget>(guide.root(), "page-guide-step")
            .iter()
            .map(|step| rect(step, &mounted.column)[1] as i32)
            .collect();
        assert_eq!(tops, [tops[0]; 3]);
    });
}

// ---------------------------------------------------------------------------------------------
// The column: breadcrumb, guide and the real deck preview

/// The production hardware preview of `model` over scratch stores.
struct Deck {
    preview: Rc<preview::PreviewView>,
    root: PathBuf,
}

impl Drop for Deck {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn deck(model: &'static DeviceModel) -> Deck {
    let ui = test_binding_ui().expect("GTK is initialized");
    let root = std::env::temp_dir().join(format!(
        "studio-center-{}-{}-{}",
        model.id,
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let store = LayerStore::open_at_model(root.join("layers"), model).unwrap();
    let images =
        ArtworkStore::open_at_for_layer_model(root.join("artwork"), Some("Base"), model).unwrap();
    let layers = Rc::new(RefCell::new(store));
    let (output, _hardware) = mpsc::channel();
    let artwork = ArtworkUi {
        store: Rc::new(RefCell::new(Some(images))),
        layers: layers.clone(),
        pictures: Rc::new(RefCell::new(Vec::new())),
        output,
        last_layer: Rc::new(RefCell::new(None)),
        chooser_owners: Rc::new(RefCell::new(Default::default())),
        selected_target: Rc::new(Cell::new(ArtworkTarget::Keypad(1))),
        text_editor: Rc::new(RefCell::new(std::rc::Weak::new())),
        info: Rc::default(),
    };
    let picker = gtk::DropDown::from_strings(&[]);
    let heading = Label::new(None);
    let preview = preview::PreviewView::new(&ui, &layers, &artwork, &picker, &heading);
    Deck { preview, root }
}

struct Column {
    mounted: Mounted,
    breadcrumb: Breadcrumb,
    guide: EmptyPageGuide,
    deck: Deck,
}

fn column(model: &'static DeviceModel, size: (i32, i32)) -> Column {
    let deck = deck(model);
    let (breadcrumb, _) = breadcrumb();
    breadcrumb.show(&mixer_path());
    let (guide, _) = guide(model, &choices());
    guide.show(true, false);
    let mounted = Mounted::new(
        size.0,
        size.1,
        &[
            breadcrumb.root().upcast_ref(),
            guide.root().upcast_ref(),
            deck.preview.widget().upcast_ref(),
        ],
    );
    Column {
        mounted,
        breadcrumb,
        guide,
        deck,
    }
}

impl Column {
    fn steps_shown(&self) -> bool {
        with_class::<gtk::Widget>(self.guide.root(), "page-guide-step")
            .iter()
            .all(|step| step.is_mapped())
    }

    /// The least height the preview takes: its smallest scale.
    fn smallest_deck(&self) -> i32 {
        self.deck
            .preview
            .widget()
            .measure(Orientation::Vertical, -1)
            .0
    }
}

#[test]
fn the_guide_never_takes_the_deck_below_its_usable_size() {
    run_gtk_test(|| {
        for model in DeviceModel::connectable() {
            let column = column(model, SMALL_COLUMN);
            let deck = column.deck.preview.widget();
            assert_eq!(
                column.mounted.column.width(),
                SMALL_COLUMN.0,
                "{}",
                model.id
            );
            assert_eq!(
                column.mounted.column.height(),
                SMALL_COLUMN.1,
                "{}: breadcrumb {}, guide {}, deck {} do not fit",
                model.id,
                column.breadcrumb.root().height(),
                column.guide.root().height(),
                column.smallest_deck(),
            );
            assert!(deck.height() >= column.smallest_deck(), "{}", model.id);
            assert!(deck.scale() >= PREVIEW_MIN_SCALE - 1e-6, "{}", model.id);
            let parts = [
                column.breadcrumb.root().clone().upcast::<gtk::Widget>(),
                column.guide.root().clone().upcast(),
                deck.clone().upcast(),
            ];
            let tops: Vec<[f32; 4]> = parts
                .iter()
                .map(|part| rect(part, &column.mounted.column))
                .collect();
            assert!(
                tops[0][3] <= tops[1][1] && tops[1][3] <= tops[2][1],
                "{}: the guide covers nothing: {tops:?}",
                model.id
            );
            // What stays at that size: the dismissal and the quick start.
            assert!(dismiss_button(&column.guide).is_mapped(), "{}", model.id);
            let pills = guide_choices(&column.guide)
                .iter()
                .all(|choice| choice.is_mapped());
            assert!(pills || quick_menu(&column.guide).is_some(), "{}", model.id);
            // With room, the three steps are back and the deck keeps at least its size.
            let small = deck.scale();
            column.mounted.resize(DEFAULT_COLUMN.0, DEFAULT_COLUMN.1);
            assert!(column.steps_shown(), "{}", model.id);
            assert!(deck.scale() >= small, "{}", model.id);
        }
    });
}

#[test]
fn a_short_column_drops_the_steps_before_the_deck_shrinks_further() {
    run_gtk_test(|| {
        let column = column(&PLUS, DEFAULT_COLUMN);
        assert!(column.steps_shown());
        column.mounted.resize(SMALL_COLUMN.0, SMALL_COLUMN.1);
        assert!(!column.steps_shown());
        assert_inside_and_apart(&guide_parts(&column.guide), &column.mounted.column);
        assert!(quick_menu(&column.guide).is_some());
    });
}

#[test]
fn studio_center_capture() {
    if std::env::var_os("STREAMDECK_STUDIO_CENTER_QA_DIR").is_none() {
        return;
    }
    run_gtk_test(|| {
        let directory = PathBuf::from(
            std::env::var_os("STREAMDECK_STUDIO_CENTER_QA_DIR").expect("checked above"),
        );
        std::fs::create_dir_all(&directory).unwrap();
        let settings = gtk::Settings::default().unwrap();
        let dark_before = settings.is_gtk_application_prefer_dark_theme();
        for (theme, dark) in [("dark", true), ("light", false)] {
            settings.set_gtk_application_prefer_dark_theme(dark);
            for (name, model, size) in [
                ("plus-default", &PLUS, DEFAULT_COLUMN),
                ("plus-smallest", &PLUS, SMALL_COLUMN),
                (
                    "mini-default",
                    &sdeck_plus::device_model::MINI,
                    DEFAULT_COLUMN,
                ),
                ("neo-smallest", &sdeck_plus::device_model::NEO, SMALL_COLUMN),
                ("virtual-smallest", &VIRTUAL_CLASSIC, SMALL_COLUMN),
            ] {
                let column = column(model, size);
                documentation_screenshots::save(
                    &directory,
                    column.mounted.column.upcast_ref(),
                    &format!("{name}-{theme}"),
                );
            }
            let short = column(&PLUS, SMALL_COLUMN);
            documentation_screenshots::menu(
                &directory,
                &quick_menu(&short.guide).expect("the short guide"),
                &format!("quick-start-menu-{theme}"),
            );
            // The collapsed path and its menu.
            let (mounted, breadcrumb) = mounted_breadcrumb(&deep_path(), DEFAULT_COLUMN.0);
            documentation_screenshots::save(
                &directory,
                mounted.column.upcast_ref(),
                &format!("breadcrumb-collapsed-{theme}"),
            );
            documentation_screenshots::menu(
                &directory,
                &more_button(&breadcrumb).expect("collapsed"),
                &format!("breadcrumb-menu-{theme}"),
            );
        }
        settings.set_gtk_application_prefer_dark_theme(dark_before);
    });
}
