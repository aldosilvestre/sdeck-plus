//! The guided workspace sidebar (odd/tasks/guided-workspace.md T5: S1, S6, S7) built alone in a
//! test window: no stores, the tree and the miniatures are plain data. Everything is read from
//! the realized widgets and from the intents the component reports.
//!
//! `STREAMDECK_SIDEBAR_QA_DIR=<dir>` also saves captures of the component for visual review.

use super::accessible_name::assert_label;
use super::preview_model_tests::{descendants_of, ExplicitLook};
use super::*;
use crate::studio::sidebar::{
    LinkTarget, MiniKey, ObsState, PageMini, Rgb, Sidebar, SidebarIntent, SIDEBAR_WIDTH,
};
use gtk::{gdk, glib::translate::IntoGlib};
use sdeck_plus::{
    device_model::{DeviceModel, CLASSIC, MINI, NEO, PLUS, PLUS_XL, XL},
    organization::{FocusRule, OrganizationTree, TreeFolder, TreePage, TreeProfile},
};
use std::collections::BTreeMap;

const MIXER: &str = "Base / Audio mix / Page 1";
const MIC: &str = "Base / Audio mix / Page 2";
const RED: Rgb = Rgb {
    red: 200,
    green: 30,
    blue: 40,
};
const GREEN: Rgb = Rgb {
    red: 30,
    green: 190,
    blue: 60,
};

fn page(key: &str, name: &str, number: u16, folders: Vec<TreeFolder>) -> TreePage {
    TreePage {
        key: key.into(),
        name: name.into(),
        number,
        folders,
    }
}

fn folder(name: &str, pages: Vec<TreePage>) -> TreeFolder {
    TreeFolder {
        name: name.into(),
        pages,
    }
}

fn profile(name: &str, rule: Option<&str>, pages: Vec<TreePage>) -> TreeProfile {
    TreeProfile {
        name: name.into(),
        key: pages
            .first()
            .map_or_else(|| name.to_owned(), |page| page.key.clone()),
        is_base: name == "Base",
        focus_rule: rule.map(|application| FocusRule {
            application: application.into(),
            returns_to_previous: false,
        }),
        pages,
        loose_folders: Vec::new(),
    }
}

/// A Stream Deck + miniature with its first `used` keys filled.
fn mini(used: usize) -> PageMini {
    let mut mini = PageMini::blank(&PLUS);
    for key in mini.keys.iter_mut().take(used) {
        *key = MiniKey::Filled;
    }
    mini
}

type Minis = BTreeMap<String, PageMini>;

fn sample() -> (OrganizationTree, Minis) {
    let tree = OrganizationTree {
        profiles: vec![
            profile(
                "Base",
                None,
                vec![
                    page(
                        "Base",
                        "Everyday",
                        1,
                        vec![folder(
                            "Audio mix",
                            vec![
                                page(MIXER, "Mixer", 1, Vec::new()),
                                page(MIC, "Mic", 2, Vec::new()),
                            ],
                        )],
                    ),
                    page("Base (2)", "Streaming", 2, Vec::new()),
                ],
            ),
            profile(
                "OBS",
                Some("com.obsproject.Studio"),
                vec![page("OBS", "Page 1", 1, Vec::new())],
            ),
            profile(
                "Studio",
                None,
                vec![page("Studio", "Mixing", 1, Vec::new())],
            ),
        ],
    };
    let minis = [
        ("Base".to_owned(), mini(6)),
        (MIXER.to_owned(), mini(3)),
        (MIC.to_owned(), mini(1)),
        ("OBS".to_owned(), mini(3)),
        ("Studio".to_owned(), mini(2)),
    ]
    .into_iter()
    .collect();
    (tree, minis)
}

/// One profile with `count` top-level pages, keys `p1`..`pN`, named "Page N".
fn many_pages(count: u16) -> OrganizationTree {
    let pages = (1..=count)
        .map(|number| {
            page(
                &format!("p{number}"),
                &format!("Page {number}"),
                number,
                Vec::new(),
            )
        })
        .collect();
    OrganizationTree {
        profiles: vec![
            profile("Base", None, pages),
            profile("OBS", None, vec![page("OBS", "Scenes", 1, Vec::new())]),
        ],
    }
}

struct Harness {
    window: ApplicationWindow,
    sidebar: Sidebar,
    intents: Rc<RefCell<Vec<SidebarIntent>>>,
}

impl Drop for Harness {
    fn drop(&mut self) {
        self.window.destroy();
    }
}

fn harness(height: i32) -> Option<Harness> {
    if !init_gtk_for_test() {
        return None;
    }
    gtk::Settings::default()
        .unwrap()
        .set_gtk_enable_animations(false);
    let intents: Rc<RefCell<Vec<SidebarIntent>>> = Rc::default();
    let seen = intents.clone();
    let sidebar = Sidebar::new(move |intent| seen.borrow_mut().push(intent));
    let window = ApplicationWindow::builder()
        .default_width(SIDEBAR_WIDTH)
        .default_height(height)
        .build();
    install_style(&window);
    window.set_child(Some(&sidebar.root()));
    window.present();
    wait_for_frame(&window);
    Some(Harness {
        window,
        sidebar,
        intents,
    })
}

impl Harness {
    fn show(&self, tree: &OrganizationTree, minis: &Minis, active: &str) {
        self.sidebar.update(tree, minis, active);
        self.settle();
    }

    /// Two frames: the list binds and measures its rows on the first, places them on the next.
    fn settle(&self) {
        wait_for_frame(&self.window);
        wait_for_frame(&self.window);
    }

    fn root(&self) -> gtk::Widget {
        self.sidebar.root()
    }

    fn list(&self) -> gtk::ListView {
        descendants_of::<gtk::ListView>(&self.root())
            .into_iter()
            .next()
            .expect("the tree list")
    }

    /// The realized rows of the tree, top to bottom.
    fn rows(&self) -> Vec<gtk::Widget> {
        let list = self.list();
        let mut rows = Vec::new();
        let mut child = list.first_child();
        while let Some(widget) = child {
            child = widget.next_sibling();
            if widget.css_name() == "row" && widget.is_mapped() && widget.is_child_visible() {
                let y = widget.compute_bounds(&list).unwrap().y();
                rows.push((y, widget));
            }
        }
        rows.sort_by(|left, right| left.0.total_cmp(&right.0));
        rows.into_iter().map(|(_, row)| row).collect()
    }

    fn names(&self) -> Vec<String> {
        self.rows().iter().map(name_of).collect()
    }

    fn details(&self) -> Vec<String> {
        self.rows().iter().map(detail_of).collect()
    }

    fn row(&self, name: &str) -> gtk::Widget {
        self.rows()
            .into_iter()
            .find(|row| name_of(row) == name)
            .unwrap_or_else(|| panic!("no row {name:?} in {:?}", self.names()))
    }

    fn active(&self) -> Vec<String> {
        self.rows()
            .iter()
            .filter(|row| row.has_css_class("sidebar-active"))
            .map(name_of)
            .collect()
    }

    /// Enter on a row, as the list reports it.
    fn activate(&self, name: &str) {
        let position = list_row(&self.row(name)).position();
        self.list().emit_by_name::<()>("activate", &[&position]);
        self.settle();
    }

    /// A key press on the tree, delivered to the sidebar's own key controller.
    fn press(&self, key: gdk::Key, modifiers: gdk::ModifierType) -> bool {
        let controllers = self.list().observe_controllers();
        let controller = (0..controllers.n_items())
            .filter_map(|index| controllers.item(index))
            .filter_map(|item| item.downcast::<gtk::EventControllerKey>().ok())
            .find(|controller| controller.name().as_deref() == Some("sidebar-keys"))
            .expect("the sidebar's key controller");
        let handled =
            controller.emit_by_name::<bool>("key-pressed", &[&key.into_glib(), &0u32, &modifiers]);
        self.settle();
        handled
    }

    fn key(&self, key: gdk::Key) -> bool {
        self.press(key, gdk::ModifierType::empty())
    }

    /// The name of the row that holds keyboard focus.
    fn focused(&self) -> Option<String> {
        let mut widget = gtk::prelude::GtkWindowExt::focus(&self.window);
        while let Some(current) = widget {
            if current.css_name() == "row" {
                return Some(name_of(&current));
            }
            widget = current.parent();
        }
        None
    }

    fn focus_row(&self, name: &str) {
        assert!(self.row(name).grab_focus(), "row {name:?} takes focus");
        self.settle();
    }

    fn taken(&self) -> Vec<SidebarIntent> {
        self.intents.borrow_mut().drain(..).collect()
    }

    fn vadjustment(&self) -> gtk::Adjustment {
        self.tree_scroll().vadjustment()
    }

    fn tree_scroll(&self) -> gtk::ScrolledWindow {
        self.list()
            .ancestor(gtk::ScrolledWindow::static_type())
            .and_downcast()
            .expect("the tree scrolls")
    }

    /// The rows whole inside the tree's viewport.
    fn rows_in_view(&self) -> Vec<String> {
        let scroll = self.tree_scroll();
        self.rows()
            .iter()
            .filter(|row| {
                let bounds = row.compute_bounds(&scroll).unwrap();
                bounds.y() >= -0.5 && bounds.y() + bounds.height() <= scroll.height() as f32 + 0.5
            })
            .map(name_of)
            .collect()
    }

    fn open_menu(&self, name: &str) -> gtk::Popover {
        let more = more_of(&self.row(name));
        more.popup();
        self.settle();
        more.popover().expect("the row menu")
    }
}

fn label_of(row: &gtk::Widget, class: &str) -> String {
    descendants_of::<Label>(row)
        .into_iter()
        .find(|label| label.has_css_class(class) && label.is_visible())
        .map_or_else(String::new, |label| label.text().to_string())
}

fn name_of(row: &gtk::Widget) -> String {
    label_of(row, "sidebar-name")
}

fn detail_of(row: &gtk::Widget) -> String {
    label_of(row, "sidebar-detail")
}

fn expander_of(row: &gtk::Widget) -> gtk::TreeExpander {
    descendants_of::<gtk::TreeExpander>(row)
        .into_iter()
        .next()
        .expect("a tree row")
}

fn list_row(row: &gtk::Widget) -> gtk::TreeListRow {
    expander_of(row).list_row().expect("a bound row")
}

fn more_of(row: &gtk::Widget) -> gtk::MenuButton {
    descendants_of::<gtk::MenuButton>(row)
        .into_iter()
        .find(|button| button.has_css_class("sidebar-more"))
        .expect("the row's menu button")
}

fn class_in(root: &gtk::Widget, class: &str) -> gtk::Widget {
    descendants_of::<gtk::Widget>(root)
        .into_iter()
        .find(|widget| widget.has_css_class(class))
        .unwrap_or_else(|| panic!("no widget with class {class}"))
}

/// The command rows of a menu: caption (without the key hint) and the button.
fn commands(popover: &gtk::Popover) -> Vec<(String, Button)> {
    descendants_of::<Button>(popover.upcast_ref())
        .into_iter()
        .filter(|button| button.has_css_class("command-row"))
        .map(|button| {
            let caption = descendants_of::<Label>(button.upcast_ref())
                .into_iter()
                .filter(|label| !label.has_css_class("key-hint"))
                .map(|label| label.text().to_string())
                .collect::<Vec<_>>()
                .join(" ");
            (caption, button)
        })
        .collect()
}

fn captions(popover: &gtk::Popover) -> Vec<(String, bool)> {
    commands(popover)
        .into_iter()
        .map(|(caption, button)| (caption, button.is_sensitive()))
        .collect()
}

fn notes(popover: &gtk::Popover) -> Vec<String> {
    descendants_of::<Label>(popover.upcast_ref())
        .into_iter()
        .filter(|label| label.has_css_class("sidebar-menu-note"))
        .map(|label| label.text().to_string())
        .collect()
}

/// The key hints the menu shows beside its commands.
fn hints(popover: &gtk::Popover) -> Vec<String> {
    descendants_of::<Label>(popover.upcast_ref())
        .into_iter()
        .filter(|label| label.has_css_class("key-hint"))
        .map(|label| label.text().to_string())
        .collect()
}

fn choose(popover: &gtk::Popover, caption: &str) {
    let (_, button) = commands(popover)
        .into_iter()
        .find(|(text, _)| text == caption)
        .unwrap_or_else(|| panic!("no command {caption:?} in {:?}", captions(popover)));
    button.emit_clicked();
}

fn enabled(rows: &[&str]) -> Vec<(String, bool)> {
    rows.iter()
        .map(|caption| ((*caption).to_owned(), true))
        .collect()
}

const SAMPLE_ROWS: [&str; 6] = ["Base", "Everyday", "Streaming", "New page", "OBS", "Studio"];

#[test]
fn the_tree_lists_profiles_their_pages_and_their_focus_rules() {
    run_gtk_test(|| {
        let Some(h) = harness(700) else { return };
        let (tree, minis) = sample();
        h.show(&tree, &minis, "Base");
        assert_eq!(h.names(), SAMPLE_ROWS);
        assert_eq!(
            h.details(),
            [
                "Manual",
                "6 keys",
                "Empty page",
                "",
                "Auto · com.obsproject.Studio",
                "Manual"
            ]
        );
        let depths: Vec<u32> = h.rows().iter().map(|row| list_row(row).depth()).collect();
        assert_eq!(depths, [0, 1, 1, 1, 0, 0]);
        assert_eq!(h.active(), ["Everyday"]);
        assert!(list_row(&h.row("Base")).is_expanded());
        assert!(!list_row(&h.row("OBS")).is_expanded());
        // A page with a folder can be opened; one without cannot.
        assert!(list_row(&h.row("Everyday")).is_expandable());
        assert!(!list_row(&h.row("Streaming")).is_expandable());
        let title = class_in(&h.root(), "sidebar-title");
        assert_eq!(
            title.downcast::<Label>().unwrap().text(),
            "Profiles and pages"
        );
        assert!(h.row("Base").has_css_class("sidebar-current-profile"));
        assert!(!h.row("OBS").has_css_class("sidebar-current-profile"));
    });
}

#[test]
fn a_folder_hangs_from_its_page_and_the_ancestors_of_the_active_page_are_open() {
    run_gtk_test(|| {
        let Some(h) = harness(700) else { return };
        let (tree, minis) = sample();
        h.show(&tree, &minis, MIXER);
        assert_eq!(
            h.names(),
            [
                "Base",
                "Everyday",
                "Audio mix",
                "Mixer",
                "Mic",
                "Streaming",
                "New page",
                "OBS",
                "Studio"
            ]
        );
        let depths: Vec<u32> = h.rows().iter().map(|row| list_row(row).depth()).collect();
        assert_eq!(depths, [0, 1, 2, 3, 3, 1, 1, 0, 0]);
        assert_eq!(h.details()[2..5], ["Folder · 2 pages", "3 keys", "1 key"]);
        assert_eq!(h.active(), ["Mixer"]);

        // A new active page opens its ancestors and leaves what was open open.
        h.show(&tree, &minis, "OBS");
        assert_eq!(h.active(), ["Page 1"]);
        assert!(list_row(&h.row("OBS")).is_expanded());
        assert!(list_row(&h.row("Audio mix")).is_expanded());
        assert!(h.row("OBS").has_css_class("sidebar-current-profile"));
    });
}

#[test]
fn folders_without_a_parent_page_hang_from_their_profile() {
    run_gtk_test(|| {
        let Some(h) = harness(700) else { return };
        let (mut tree, minis) = sample();
        tree.profiles[0].loose_folders = vec![folder(
            "Orphans",
            vec![page("lost", "Lost page", 1, Vec::new())],
        )];
        h.show(&tree, &minis, "lost");
        assert_eq!(
            h.names(),
            [
                "Base",
                "Everyday",
                "Streaming",
                "Orphans",
                "Lost page",
                "New page",
                "OBS",
                "Studio"
            ]
        );
        assert_eq!(h.active(), ["Lost page"]);
        let menu = h.open_menu("Orphans");
        assert_eq!(
            captions(&menu),
            [
                ("Open folder".to_owned(), true),
                ("Link to the selected control".to_owned(), false),
                ("Rename folder…".to_owned(), false),
                ("New page in folder".to_owned(), true),
                ("Delete folder…".to_owned(), false),
            ]
        );
        assert_eq!(notes(&menu), ["This folder has no parent page."]);
    });
}

/// Where the pixels of `colour` are in `area`, as the (left, top, right, bottom) of their box in
/// fractions of the area.
fn extent(window: &ApplicationWindow, area: &gtk::Widget, colour: Rgb) -> Option<[f64; 4]> {
    let pixels = rendered_pixels(window, area);
    let (width, height) = (area.width() as usize, area.height() as usize);
    let close = |a: u8, b: u8| a.abs_diff(b) <= 3;
    let mut found: Option<[usize; 4]> = None;
    for (index, pixel) in pixels.chunks(4).enumerate() {
        // GTK downloads premultiplied BGRA.
        if close(pixel[0], colour.blue)
            && close(pixel[1], colour.green)
            && close(pixel[2], colour.red)
        {
            let (x, y) = (index % width, index / width);
            let bounds = found.get_or_insert([x, y, x, y]);
            *bounds = [
                bounds[0].min(x),
                bounds[1].min(y),
                bounds[2].max(x),
                bounds[3].max(y),
            ];
        }
    }
    found.map(|[left, top, right, bottom]| {
        [
            left as f64 / width as f64,
            top as f64 / height as f64,
            (right + 1) as f64 / width as f64,
            (bottom + 1) as f64 / height as f64,
        ]
    })
}

fn minis_in(row: &gtk::Widget) -> Vec<gtk::Widget> {
    descendants_of::<gtk::DrawingArea>(row)
        .into_iter()
        .filter(|area| area.has_css_class("sidebar-mini") && area.is_visible())
        .map(|area| area.upcast())
        .collect()
}

#[test]
fn every_page_draws_its_own_miniature_for_every_grid() {
    run_gtk_test(|| {
        let Some(h) = harness(700) else { return };
        let models: [&DeviceModel; 6] = [&PLUS, &PLUS_XL, &XL, &CLASSIC, &NEO, &MINI];
        let mut pages = Vec::new();
        let mut minis = Minis::new();
        for (index, model) in models.iter().enumerate() {
            let mut picture = PageMini::blank(model);
            picture.keys[0] = MiniKey::Colour(RED);
            let last = picture.keys.len() - 1;
            picture.keys[last] = MiniKey::Colour(GREEN);
            minis.insert(model.id.to_owned(), picture);
            pages.push(page(model.id, model.name, index as u16 + 1, Vec::new()));
        }
        let tree = OrganizationTree {
            profiles: vec![profile("Base", None, pages)],
        };
        h.show(&tree, &minis, PLUS.id);
        for model in models {
            let row = h.row(model.name);
            assert_eq!(detail_of(&row), "2 keys", "{}", model.id);
            let areas = minis_in(&row);
            assert_eq!(areas.len(), 1, "one drawing area for {}", model.id);
            let area = &areas[0];
            assert!(
                (32..=56).contains(&area.width()) && area.height() >= 8,
                "{}: {}x{}",
                model.id,
                area.width(),
                area.height()
            );
            let columns = f64::from(model.key_cols);
            let rows = f64::from(model.key_rows);
            let [left, top, right, bottom] =
                extent(&h.window, area, RED).unwrap_or_else(|| panic!("{}: no key 1", model.id));
            assert!(
                left < 1.0 / columns && top < 1.0 / rows,
                "{}: key 1 top left",
                model.id
            );
            assert!(
                right <= 1.0 / columns + 0.05 && bottom <= 1.0 / rows + 0.1,
                "{}: key 1 is one cell, {right} {bottom}",
                model.id
            );
            let [left, top, right, bottom] = extent(&h.window, area, GREEN)
                .unwrap_or_else(|| panic!("{}: no last key", model.id));
            assert!(
                right > 1.0 - 1.0 / columns && bottom > 1.0 - 1.0 / rows,
                "{}: the last key bottom right",
                model.id
            );
            assert!(
                left >= 1.0 - 1.0 / columns - 0.05 && top >= 1.0 - 1.0 / rows - 0.1,
                "{}: the last key is one cell, {left} {top}",
                model.id
            );
        }
        // Rows without a page draw none.
        assert!(minis_in(&h.row("Base")).is_empty());
        assert!(minis_in(&h.row("New page")).is_empty());
    });
}

#[test]
fn pages_of_one_folder_line_up_with_and_without_folders_of_their_own() {
    run_gtk_test(|| {
        let Some(h) = harness(700) else { return };
        let (tree, mut minis) = sample();
        minis.insert("Base (2)".into(), mini(0));
        h.show(&tree, &minis, "Base");
        let left = |name: &str| {
            minis_in(&h.row(name))[0]
                .compute_bounds(&h.list())
                .unwrap()
                .x()
        };
        // "Everyday" has an arrow to open, "Streaming" has none.
        assert_eq!(left("Everyday"), left("Streaming"));
        assert!(left("Everyday") > left_of_icon(&h, "Base"));
    });
}

fn left_of_icon(h: &Harness, name: &str) -> f32 {
    descendants_of::<gtk::Image>(&h.row(name))
        .into_iter()
        .find(|image| image.has_css_class("sidebar-icon"))
        .unwrap()
        .compute_bounds(&h.list())
        .unwrap()
        .x()
}

#[test]
fn a_filled_key_and_a_coloured_key_look_different_from_an_empty_one() {
    run_gtk_test(|| {
        let Some(h) = harness(700) else { return };
        let (tree, mut minis) = sample();
        let picture = |h: &Harness, minis: &Minis| {
            h.show(&tree, minis, "Base");
            rendered_pixels(&h.window, &minis_in(&h.row("Everyday"))[0])
        };
        minis.insert("Base".into(), mini(0));
        let empty = picture(&h, &minis);
        minis.insert("Base".into(), mini(1));
        let filled = picture(&h, &minis);
        let mut coloured = mini(0);
        coloured.keys[0] = MiniKey::Colour(RED);
        minis.insert("Base".into(), coloured);
        let colour = picture(&h, &minis);
        assert_ne!(empty, filled);
        assert_ne!(empty, colour);
        assert_ne!(filled, colour);
        assert_eq!(detail_of(&h.row("Everyday")), "1 key");
    });
}

/// How often the list's model changed.
fn count_changes(h: &Harness) -> Rc<Cell<u32>> {
    let changes = Rc::new(Cell::new(0));
    let counter = changes.clone();
    h.list()
        .model()
        .expect("a model")
        .connect_items_changed(move |_, _, _, _| counter.set(counter.get() + 1));
    changes
}

#[test]
fn an_update_with_nothing_changed_rebuilds_nothing() {
    run_gtk_test(|| {
        let Some(h) = harness(700) else { return };
        let (tree, minis) = sample();
        h.show(&tree, &minis, MIXER);
        let rows = h.rows();
        h.focus_row("Mic");
        let changes = count_changes(&h);
        h.show(&tree.clone(), &minis.clone(), MIXER);
        assert_eq!(changes.get(), 0);
        assert_eq!(h.rows(), rows);
        assert_eq!(h.focused().as_deref(), Some("Mic"));
        // A change of names or pictures alone redraws rows, it does not replace them.
        let (mut renamed, mut redrawn) = (tree.clone(), minis.clone());
        renamed.profiles[0].pages[1].name = "On air".into();
        redrawn.insert("Base".into(), mini(8));
        h.show(&renamed, &redrawn, MIXER);
        assert_eq!(changes.get(), 0);
        assert_eq!(h.rows(), rows);
        assert_eq!(name_of(&rows[5]), "On air");
        assert_eq!(detail_of(&rows[1]), "8 keys");
        assert_eq!(h.focused().as_deref(), Some("Mic"));
    });
}

#[test]
fn an_update_keeps_what_is_open_the_scroll_position_and_the_focus() {
    run_gtk_test(|| {
        let Some(h) = harness(420) else { return };
        let mut tree = many_pages(30);
        tree.profiles[0].pages[20].folders =
            vec![folder("Deep", vec![page("deep", "Inside", 1, Vec::new())])];
        let minis = Minis::new();
        h.show(&tree, &minis, "p1");
        // The user opens the other profile and a folder page further down.
        let adjustment = h.vadjustment();
        h.focus_row("Base");
        h.key(gdk::Key::End);
        h.activate("OBS");
        adjustment.set_value(700.0);
        h.settle();
        list_row(&h.row("Page 21")).set_expanded(true);
        h.settle();
        list_row(&h.row("Deep")).set_expanded(true);
        h.settle();
        let in_view = h.rows_in_view();
        let focused = in_view[2].clone();
        h.focus_row(&focused);
        let value = adjustment.value();
        let in_view = h.rows_in_view();

        // A page is added above what shows, one row is renamed and one page goes away below.
        let mut next = tree.clone();
        next.profiles[0]
            .pages
            .insert(1, page("p99", "Page 99", 2, Vec::new()));
        next.profiles[0].pages.retain(|page| page.key != "p30");
        next.profiles[1].pages[0].name = "Scenes 2".into();
        h.show(&next, &minis, "p1");
        assert_eq!(h.focused().as_deref(), Some(focused.as_str()));
        assert_eq!(h.rows_in_view(), in_view, "the same rows stay on screen");
        assert!(
            adjustment.value() >= value,
            "it never jumps back to the top"
        );
        adjustment.set_value(adjustment.upper());
        h.settle();
        assert!(h.names().contains(&"Scenes 2".to_owned()));
        assert!(list_row(&h.row("OBS")).is_expanded());
        adjustment.set_value(value);
        h.settle();
        assert!(list_row(&h.row("Deep")).is_expanded());
        assert!(h.names().contains(&"Inside".to_owned()));
    });
}

#[test]
fn a_page_that_gains_or_loses_its_folder_is_replaced_without_losing_the_focus() {
    run_gtk_test(|| {
        let Some(h) = harness(700) else { return };
        let (tree, minis) = sample();
        h.show(&tree, &minis, "Base");
        h.focus_row("Streaming");
        assert!(!list_row(&h.row("Streaming")).is_expandable());
        let mut next = tree.clone();
        next.profiles[0].pages[1].folders = vec![folder(
            "Scenes",
            vec![page("scene", "Camera", 1, Vec::new())],
        )];
        h.show(&next, &minis, "Base");
        assert!(list_row(&h.row("Streaming")).is_expandable());
        assert_eq!(h.focused().as_deref(), Some("Streaming"));
        list_row(&h.row("Streaming")).set_expanded(true);
        h.settle();
        assert!(h.names().contains(&"Scenes".to_owned()));
        h.show(&tree, &minis, "Base");
        assert!(!list_row(&h.row("Streaming")).is_expandable());
        assert_eq!(h.focused().as_deref(), Some("Streaming"));
    });
}

#[test]
fn a_renamed_folder_stays_open_and_focused() {
    run_gtk_test(|| {
        let Some(h) = harness(700) else { return };
        let (tree, minis) = sample();
        h.show(&tree, &minis, MIXER);
        h.focus_row("Audio mix");
        let mut next = tree.clone();
        next.profiles[0].pages[0].folders[0].name = "Sound".into();
        h.show(&next, &minis, MIXER);
        assert!(list_row(&h.row("Sound")).is_expanded());
        assert_eq!(h.focused().as_deref(), Some("Sound"));
        assert_eq!(h.active(), ["Mixer"]);
    });
}

#[test]
fn the_focus_goes_to_the_neighbour_of_a_deleted_row() {
    run_gtk_test(|| {
        let Some(h) = harness(700) else { return };
        let (tree, minis) = sample();
        h.show(&tree, &minis, "Base");
        h.focus_row("Streaming");
        let mut next = tree.clone();
        next.profiles[0].pages.truncate(1);
        h.show(&next, &minis, "Base");
        assert_eq!(h.focused().as_deref(), Some("New page"));
    });
}

#[test]
fn an_update_does_not_take_the_focus_from_elsewhere() {
    run_gtk_test(|| {
        let Some(h) = harness(700) else { return };
        let (tree, minis) = sample();
        h.show(&tree, &minis, "Base");
        let add = class_in(&h.root(), "sidebar-add");
        assert!(add.grab_focus());
        let mut next = tree.clone();
        next.profiles[0].pages.truncate(1);
        h.show(&next, &minis, "Base");
        assert_eq!(h.focused(), None);
        assert!(add.has_focus() || add.first_child().is_some_and(|child| child.has_focus()));
    });
}

#[test]
fn activating_a_row_reports_the_intent_and_never_changes_the_tree_itself() {
    run_gtk_test(|| {
        let Some(h) = harness(700) else { return };
        let (tree, minis) = sample();
        h.show(&tree, &minis, "Base");
        h.activate("Streaming");
        assert_eq!(
            h.taken(),
            [SidebarIntent::SelectPage {
                key: "Base (2)".into()
            }]
        );
        assert_eq!(
            h.active(),
            ["Everyday"],
            "the window decides what is active"
        );
        h.activate("New page");
        assert_eq!(
            h.taken(),
            [SidebarIntent::NewPage {
                profile: "Base".into(),
                beside: "Base".into()
            }]
        );
        // Another profile is opened and asked for; the current one only opens and closes.
        h.activate("OBS");
        assert_eq!(
            h.taken(),
            [SidebarIntent::SelectProfile {
                profile: "OBS".into()
            }]
        );
        assert!(list_row(&h.row("OBS")).is_expanded());
        h.activate("Base");
        assert!(!list_row(&h.row("Base")).is_expanded());
        h.activate("Base");
        assert!(list_row(&h.row("Base")).is_expanded());
        assert_eq!(h.taken(), []);
        list_row(&h.row("Everyday")).set_expanded(true);
        h.settle();
        h.activate("Audio mix");
        assert!(list_row(&h.row("Audio mix")).is_expanded());
        h.activate("Audio mix");
        assert!(!list_row(&h.row("Audio mix")).is_expanded());
        assert_eq!(h.taken(), []);
    });
}

/// A primary click on the row's content, as its gesture reports it.
fn click(h: &Harness, name: &str, presses: i32) {
    let content = class_in(&h.row(name), "sidebar-row");
    let controllers = content.observe_controllers();
    let gesture = (0..controllers.n_items())
        .filter_map(|index| controllers.item(index))
        .filter_map(|item| item.downcast::<gtk::GestureClick>().ok())
        .find(|gesture| gesture.name().as_deref() == Some("sidebar-click"))
        .expect("the row's click gesture");
    gesture.emit_by_name::<()>("released", &[&presses, &4.0f64, &4.0f64]);
    h.settle();
}

#[test]
fn one_click_selects_a_row_and_a_double_click_selects_it_once() {
    run_gtk_test(|| {
        let Some(h) = harness(700) else { return };
        let (tree, minis) = sample();
        h.show(&tree, &minis, "Base");
        click(&h, "Streaming", 1);
        click(&h, "Streaming", 2);
        assert_eq!(
            h.taken(),
            [SidebarIntent::SelectPage {
                key: "Base (2)".into()
            }]
        );
        assert_eq!(h.focused().as_deref(), Some("Streaming"));
    });
}

#[test]
fn the_arrows_open_close_and_move_and_enter_selects() {
    run_gtk_test(|| {
        let Some(h) = harness(700) else { return };
        let (tree, minis) = sample();
        h.show(&tree, &minis, "Base");
        h.focus_row("Base");
        let step = |key, focus: &str| {
            assert!(h.key(key), "{key:?} is handled");
            assert_eq!(h.focused().as_deref(), Some(focus), "after {key:?}");
        };
        step(gdk::Key::Down, "Everyday");
        step(gdk::Key::Right, "Everyday");
        assert!(list_row(&h.row("Everyday")).is_expanded());
        step(gdk::Key::Right, "Audio mix");
        step(gdk::Key::Right, "Audio mix");
        step(gdk::Key::Right, "Mixer");
        step(gdk::Key::Right, "Mixer");
        step(gdk::Key::Left, "Audio mix");
        step(gdk::Key::Left, "Audio mix");
        assert!(!list_row(&h.row("Audio mix")).is_expanded());
        step(gdk::Key::Left, "Everyday");
        step(gdk::Key::Left, "Everyday");
        assert!(!list_row(&h.row("Everyday")).is_expanded());
        step(gdk::Key::Left, "Base");
        step(gdk::Key::Left, "Base");
        assert!(!list_row(&h.row("Base")).is_expanded());
        step(gdk::Key::Left, "Base");
        step(gdk::Key::Right, "Base");
        assert!(list_row(&h.row("Base")).is_expanded());
        step(gdk::Key::End, "Studio");
        step(gdk::Key::Down, "Studio");
        step(gdk::Key::Up, "OBS");
        step(gdk::Key::Home, "Base");
        step(gdk::Key::Up, "Base");
        step(gdk::Key::Down, "Everyday");
        step(gdk::Key::Down, "Streaming");
        assert_eq!(h.taken(), [], "moving selects nothing");
        step(gdk::Key::Return, "Streaming");
        assert_eq!(
            h.taken(),
            [SidebarIntent::SelectPage {
                key: "Base (2)".into()
            }]
        );
        // Shortcuts of the window are left alone.
        assert!(!h.press(gdk::Key::z, gdk::ModifierType::CONTROL_MASK));
        assert!(!h.press(gdk::Key::Left, gdk::ModifierType::ALT_MASK));
        assert!(!h.key(gdk::Key::a));
    });
}

#[test]
fn profile_and_page_menus_offer_what_the_app_can_do() {
    run_gtk_test(|| {
        let Some(h) = harness(700) else { return };
        let (tree, minis) = sample();
        h.show(&tree, &minis, "Base");

        let menu = h.open_menu("OBS");
        assert_eq!(
            captions(&menu),
            enabled(&["Automatic switching…", "Delete profile…"])
        );
        choose(&menu, "Automatic switching…");
        assert!(!menu.is_visible(), "a choice closes the menu");
        choose(&h.open_menu("OBS"), "Delete profile…");
        assert_eq!(
            h.taken(),
            [
                SidebarIntent::EditFocusRule {
                    profile: "OBS".into()
                },
                SidebarIntent::DeleteProfile {
                    profile: "OBS".into()
                },
            ]
        );

        let menu = h.open_menu("Base");
        assert_eq!(
            captions(&menu),
            [
                ("Automatic switching…".to_owned(), false),
                ("Delete profile…".to_owned(), false)
            ]
        );
        assert_eq!(
            notes(&menu),
            ["Base has no application rule.", "Base cannot be deleted."]
        );
        menu.popdown();

        let page_commands = ["Rename page…", "New folder on this page…", "Delete page…"];
        let menu = h.open_menu("Streaming");
        assert_eq!(captions(&menu), enabled(&page_commands));
        assert_eq!(hints(&menu), ["F2", "Del"]);
        choose(&menu, "Rename page…");
        choose(&h.open_menu("Streaming"), "New folder on this page…");
        choose(&h.open_menu("Streaming"), "Delete page…");
        assert_eq!(
            h.taken(),
            [
                SidebarIntent::RenamePage {
                    key: "Base (2)".into()
                },
                SidebarIntent::NewFolder {
                    page: "Base (2)".into()
                },
                SidebarIntent::DeletePage {
                    key: "Base (2)".into()
                },
            ]
        );
        let menu = h.open_menu("Everyday");
        assert_eq!(
            captions(&menu),
            [
                ("Rename page…".to_owned(), true),
                ("New folder on this page…".to_owned(), true),
                ("Delete page…".to_owned(), false),
            ]
        );
        assert_eq!(notes(&menu), ["The Base page cannot be deleted."]);
        menu.popdown();
        assert!(!more_of(&h.row("New page")).is_visible());
    });
}

#[test]
fn a_folder_menu_names_the_page_that_owns_the_folder() {
    run_gtk_test(|| {
        let Some(h) = harness(700) else { return };
        let (tree, minis) = sample();
        h.show(&tree, &minis, MIC);
        // While another page shows, its folder cannot be linked, and the menu says why.
        let menu = h.open_menu("Audio mix");
        assert_eq!(
            captions(&menu),
            [
                ("Open folder".to_owned(), true),
                ("Link to the selected control".to_owned(), false),
                ("Rename folder…".to_owned(), true),
                ("New page in folder".to_owned(), true),
                ("Delete folder…".to_owned(), true),
            ]
        );
        assert_eq!(notes(&menu), ["Open its page to link it."]);
        menu.popdown();
        // On its page, with a control selected, it links to that control.
        h.sidebar
            .set_link_source(|| LinkTarget::Control("Key 1".into()));
        h.show(&tree, &minis, "Base");
        let menu = h.open_menu("Audio mix");
        assert_eq!(
            captions(&menu),
            enabled(&[
                "Open folder",
                "Link to Key 1",
                "Rename folder…",
                "New page in folder",
                "Delete folder…",
            ])
        );
        choose(&menu, "Open folder");
        choose(&h.open_menu("Audio mix"), "Link to Key 1");
        assert_eq!(
            h.taken(),
            [
                SidebarIntent::SelectPage { key: MIXER.into() },
                SidebarIntent::LinkFolder {
                    page: "Base".into(),
                    name: "Audio mix".into()
                },
            ]
        );
        let menu = h.open_menu("Audio mix");
        choose(&menu, "Rename folder…");
        choose(&h.open_menu("Audio mix"), "New page in folder");
        choose(&h.open_menu("Audio mix"), "Delete folder…");
        assert_eq!(
            h.taken(),
            [
                SidebarIntent::RenameFolder {
                    page: "Base".into(),
                    name: "Audio mix".into()
                },
                SidebarIntent::NewPage {
                    profile: "Base".into(),
                    beside: MIXER.into()
                },
                SidebarIntent::DeleteFolder {
                    page: "Base".into(),
                    name: "Audio mix".into()
                },
            ]
        );
    });
}

#[test]
fn the_menu_key_shift_f10_and_the_shortcuts_work_on_the_focused_row() {
    run_gtk_test(|| {
        let Some(h) = harness(700) else { return };
        let (tree, minis) = sample();
        h.show(&tree, &minis, "Base");
        h.focus_row("Streaming");
        let more = more_of(&h.row("Streaming"));
        let shown = || more.popover().is_some_and(|popover| popover.is_visible());
        assert!(h.key(gdk::Key::Menu));
        assert!(shown(), "the Menu key opens the row menu");
        more.popdown();
        h.settle();
        assert_eq!(h.focused().as_deref(), Some("Streaming"));
        assert!(h.press(gdk::Key::F10, gdk::ModifierType::SHIFT_MASK));
        assert!(shown(), "Shift+F10 opens the row menu");
        more.popdown();
        h.settle();
        assert!(!h.key(gdk::Key::F10), "F10 alone is left alone");

        assert!(h.key(gdk::Key::F2));
        assert!(h.key(gdk::Key::Delete));
        assert_eq!(
            h.taken(),
            [
                SidebarIntent::RenamePage {
                    key: "Base (2)".into()
                },
                SidebarIntent::DeletePage {
                    key: "Base (2)".into()
                },
            ]
        );
        h.focus_row("Base");
        h.key(gdk::Key::Delete);
        h.key(gdk::Key::F2);
        h.focus_row("New page");
        h.key(gdk::Key::Menu);
        h.key(gdk::Key::Delete);
        assert_eq!(h.taken(), [], "what cannot be done does nothing");
    });
}

/// A secondary press on the row, as its gesture reports it.
fn right_click(h: &Harness, name: &str) {
    let controllers = expander_of(&h.row(name)).observe_controllers();
    let gesture = (0..controllers.n_items())
        .filter_map(|index| controllers.item(index))
        .filter_map(|item| item.downcast::<gtk::GestureClick>().ok())
        .find(|gesture| gesture.button() == gdk::BUTTON_SECONDARY)
        .expect("the row's secondary click");
    gesture.emit_by_name::<()>("pressed", &[&1i32, &4.0f64, &4.0f64]);
    h.settle();
}

#[test]
fn a_right_click_opens_the_row_menu_and_selects_nothing() {
    run_gtk_test(|| {
        let Some(h) = harness(700) else { return };
        let (tree, minis) = sample();
        h.show(&tree, &minis, "Base");
        right_click(&h, "Streaming");
        let menu = more_of(&h.row("Streaming")).popover().expect("a menu");
        assert!(menu.is_visible());
        assert_eq!(captions(&menu)[0], ("Rename page…".to_owned(), true));
        menu.popdown();
        right_click(&h, "New page");
        assert!(more_of(&h.row("New page")).popover().is_none());
        assert_eq!(h.taken(), []);
    });
}

#[test]
fn the_add_menu_creates_profiles_folders_and_pages() {
    run_gtk_test(|| {
        let Some(h) = harness(700) else { return };
        let (tree, minis) = sample();
        h.show(&tree, &minis, MIXER);
        let add = class_in(&h.root(), "sidebar-add")
            .downcast::<gtk::MenuButton>()
            .unwrap();
        assert_label(&add, "New profile, folder or page");
        let open = || {
            add.popup();
            h.settle();
            add.popover().expect("the New menu")
        };
        let menu = open();
        assert_eq!(
            captions(&menu),
            enabled(&["New profile…", "New folder…", "New page in Base"])
        );
        choose(&menu, "New profile…");
        choose(&open(), "New folder…");
        choose(&open(), "New page in Base");
        assert_eq!(
            h.taken(),
            [
                SidebarIntent::NewProfile,
                SidebarIntent::NewFolder { page: MIXER.into() },
                SidebarIntent::NewPage {
                    profile: "Base".into(),
                    beside: "Base".into()
                },
            ]
        );
    });
}

fn footer_button(h: &Harness, class: &str) -> Button {
    class_in(&h.root(), class).downcast::<Button>().unwrap()
}

fn footer_text(h: &Harness, class: &str) -> String {
    let label = class_in(&h.root(), class).downcast::<Label>().unwrap();
    assert!(label.is_visible(), "{class} shows");
    label.text().to_string()
}

#[test]
fn the_footer_reports_plugins_and_obs_and_sends_their_intents() {
    run_gtk_test(|| {
        let Some(h) = harness(700) else { return };
        let footer = h.sidebar.footer();
        footer.set_plugins(1, 2);
        h.settle();
        assert_eq!(footer_text(&h, "sidebar-plugins-detail"), "1 on");
        footer.set_plugins(0, 0);
        assert_eq!(footer_text(&h, "sidebar-plugins-detail"), "None");
        let add = footer_button(&h, "sidebar-plugin-add");
        let update = footer_button(&h, "sidebar-plugin-update");
        assert_label(&add, "Add plugin");
        assert_label(&update, "Update plugins");
        footer_button(&h, "sidebar-plugins").emit_clicked();
        add.emit_clicked();
        update.emit_clicked();
        let obs = footer_button(&h, "sidebar-obs");
        for (state, text) in [
            (ObsState::Unchecked, "Not checked"),
            (ObsState::Connected, "Connected"),
            (ObsState::Failed, "Not connected"),
        ] {
            footer.set_obs(state);
            assert_eq!(footer_text(&h, "sidebar-obs-detail"), text);
            assert_label(&obs, &format!("OBS Studio settings. {text}"));
        }
        obs.emit_clicked();
        assert_eq!(
            h.taken(),
            [
                SidebarIntent::ManagePlugins,
                SidebarIntent::AddPlugin,
                SidebarIntent::UpdatePlugins,
                SidebarIntent::OpenObsSettings,
            ]
        );
    });
}

#[test]
fn the_current_device_is_a_label_for_one_model_and_a_selector_for_several() {
    run_gtk_test(|| {
        let Some(h) = harness(700) else { return };
        let footer = h.sidebar.footer();
        let picker = class_in(&h.root(), "sidebar-device-picker")
            .downcast::<gtk::DropDown>()
            .unwrap();
        footer.set_devices(&[&PLUS], &PLUS);
        h.settle();
        assert_eq!(footer_text(&h, "sidebar-device-name"), "Stream Deck +");
        assert!(!picker.is_visible());
        // Nothing connected: the model the window keeps showing.
        footer.set_devices(&[], &NEO);
        assert_eq!(footer_text(&h, "sidebar-device-name"), "Stream Deck Neo");

        footer.set_devices(&[&PLUS, &NEO], &NEO);
        h.settle();
        assert!(picker.is_visible());
        assert!(!class_in(&h.root(), "sidebar-device-name").is_visible());
        assert_label(&picker, "Current device");
        let names = picker.model().and_downcast::<gtk::StringList>().unwrap();
        assert_eq!(
            (0..names.n_items())
                .map(|index| names.string(index).unwrap().to_string())
                .collect::<Vec<_>>(),
            ["Stream Deck +", "Stream Deck Neo"]
        );
        assert_eq!(picker.selected(), 1);
        assert_eq!(h.taken(), [], "showing the devices selects nothing");
        picker.set_selected(0);
        assert_eq!(h.taken(), [SidebarIntent::SelectDevice(&PLUS)]);
        footer.set_devices(&[&NEO, &PLUS], &PLUS);
        assert_eq!(picker.selected(), 1);
        assert_eq!(h.taken(), []);
    });
}

fn inside(widget: &gtk::Widget, root: &gtk::Widget) -> bool {
    let bounds = widget.compute_bounds(root).unwrap();
    bounds.x() >= -0.5
        && bounds.y() >= -0.5
        && bounds.x() + bounds.width() <= root.width() as f32 + 0.5
        && bounds.y() + bounds.height() <= root.height() as f32 + 0.5
}

#[test]
fn sixty_four_pages_scroll_in_the_smallest_window_under_a_visible_footer() {
    run_gtk_test(|| {
        // The smallest window leaves about this much under the header.
        let Some(h) = harness(380) else { return };
        h.sidebar.footer().set_devices(&[&PLUS, &NEO], &PLUS);
        h.show(&many_pages(64), &Minis::new(), "p1");
        assert_eq!(
            h.window.height(),
            380,
            "the sidebar fits the smallest window"
        );
        let footer = class_in(&h.root(), "sidebar-footer");
        assert!(inside(&footer, &h.root()));
        let adjustment = h.vadjustment();
        assert!(adjustment.upper() > adjustment.page_size());
        assert!(h.tree_scroll().height() >= 72, "the tree keeps some rows");
        h.focus_row("Base");
        h.key(gdk::Key::End);
        assert_eq!(h.focused().as_deref(), Some("OBS"));
        h.key(gdk::Key::Up);
        h.key(gdk::Key::Up);
        assert_eq!(h.focused().as_deref(), Some("Page 64"));
        assert!(h.rows_in_view().contains(&"Page 64".to_owned()));
        assert!(inside(&footer, &h.root()));
        h.key(gdk::Key::Home);
        assert_eq!(h.focused().as_deref(), Some("Base"));
        assert!(h.rows_in_view().contains(&"Base".to_owned()));
    });
}

#[test]
fn the_active_page_is_revealed_first_and_on_demand() {
    run_gtk_test(|| {
        let Some(h) = harness(380) else { return };
        let tree = many_pages(64);
        h.show(&tree, &Minis::new(), "p60");
        assert!(h.rows_in_view().contains(&"Page 60".to_owned()));
        h.vadjustment().set_value(0.0);
        h.settle();
        h.sidebar.reveal_active();
        h.settle();
        assert!(h.rows_in_view().contains(&"Page 60".to_owned()));
    });
}

#[test]
fn a_page_shown_from_elsewhere_is_scrolled_into_view() {
    run_gtk_test(|| {
        let Some(h) = harness(380) else { return };
        let tree = many_pages(64);
        h.show(&tree, &Minis::new(), "p1");
        // Profile keys, the path or the focused application move the shown page.
        h.show(&tree, &Minis::new(), "p60");
        assert!(h.rows_in_view().contains(&"Page 60".to_owned()));
        // A redraw of the same page leaves the tree where the user scrolled it.
        h.vadjustment().set_value(0.0);
        h.settle();
        h.show(&tree, &Minis::from([("p1".to_owned(), mini(1))]), "p60");
        assert!(!h.rows_in_view().contains(&"Page 60".to_owned()));
    });
}

#[test]
fn long_names_ellipsize_with_a_tooltip_and_never_widen_the_sidebar() {
    run_gtk_test(|| {
        let Some(h) = harness(600) else { return };
        let long = "A very long name that cannot fit in any sidebar row at all 123";
        let application = "org.example.AnApplicationWithAnExtremelyLongIdentifier.Desktop";
        let tree = OrganizationTree {
            profiles: vec![profile(
                long,
                Some(application),
                vec![page(
                    "a",
                    long,
                    1,
                    vec![folder(long, vec![page("b", long, 1, Vec::new())])],
                )],
            )],
        };
        h.show(&tree, &Minis::new(), "b");
        h.sidebar
            .footer()
            .set_devices(&[&PLUS_XL, &CLASSIC], &CLASSIC);
        h.settle();
        assert_eq!(h.root().width(), SIDEBAR_WIDTH);
        assert_eq!(h.window.width(), SIDEBAR_WIDTH);
        let scroll = h.tree_scroll();
        assert!(
            scroll.hadjustment().upper() <= scroll.hadjustment().page_size() + 0.5,
            "nothing scrolls sideways at this depth"
        );
        assert_eq!(h.rows().len(), 5);
        for row in &h.rows()[..4] {
            let name = descendants_of::<Label>(row)
                .into_iter()
                .find(|label| label.has_css_class("sidebar-name"))
                .unwrap();
            assert!(name.layout().is_ellipsized(), "{}", name.text());
            assert!(row
                .tooltip_text()
                .or_else(|| class_in(row, "sidebar-row").tooltip_text())
                .is_some_and(|tooltip| tooltip.starts_with(long)));
            let more = more_of(row);
            assert!(
                inside(more.upcast_ref(), &h.root()),
                "the menu button shows"
            );
        }
    });
}

/// The structure of a real setup: Base with "Inicio" (which holds the folder "sonidos" of two
/// pages), "Power Menu" and "Aplicaciones", then three more profiles. `levels` more folders
/// hang one inside another from "Pagina 2", the deepest page taking the key "deepest".
fn real_structure(model: &'static DeviceModel, levels: usize) -> (OrganizationTree, Minis) {
    let mut below = Vec::new();
    for level in (0..levels).rev() {
        let key = if level + 1 == levels {
            "deepest".to_owned()
        } else {
            format!("level {level}")
        };
        below = vec![folder(
            "Una carpeta con un nombre muy largo",
            vec![page(&key, "Una pagina con un nombre muy largo", 1, below)],
        )];
    }
    let sounds = folder(
        "sonidos",
        vec![
            page("p1", "Pagina 1", 1, Vec::new()),
            page("p2", "Pagina 2", 2, below),
        ],
    );
    let tree = OrganizationTree {
        profiles: vec![
            profile(
                "Base",
                None,
                vec![
                    page("Base", "Inicio", 1, vec![sounds]),
                    page("Base (2)", "Power Menu", 2, Vec::new()),
                    page("Base (3)", "Aplicaciones", 3, Vec::new()),
                ],
            ),
            profile(
                "Domotics",
                Some("org.example.AnApplicationWithAnExtremelyLongIdentifier"),
                vec![page("Domotics", "Page 1", 1, Vec::new())],
            ),
            profile(
                "IntelliJ",
                None,
                vec![page("IntelliJ", "Page 1", 1, Vec::new())],
            ),
            profile("OBS", None, vec![page("OBS", "Page 1", 1, Vec::new())]),
        ],
    };
    let mut full = PageMini::blank(model);
    full.keys.fill(MiniKey::Filled);
    let minis = ["Base", "p1", "p2", "deepest", "OBS"]
        .into_iter()
        .map(|key| (key.to_owned(), full.clone()))
        .collect();
    (tree, minis)
}

/// What scrolls sideways, sticks out of the tree or lacks its name, in the rows now realized.
fn sideways_problems(h: &Harness) -> Vec<String> {
    let scroll = h.tree_scroll();
    let adjustment = scroll.hadjustment();
    let mut problems = Vec::new();
    if adjustment.upper() > adjustment.page_size() + 0.5 {
        problems.push(format!(
            "the tree is {} px wide in a {} px view",
            adjustment.upper(),
            adjustment.page_size()
        ));
    }
    if h.root().width() != SIDEBAR_WIDTH {
        problems.push(format!("the sidebar is {} px wide", h.root().width()));
    }
    // The overlay scrollbar lies over the last 14 px; one of its own takes them from the list.
    let list = h.list().compute_bounds(&scroll).unwrap();
    let clear = (list.x() + list.width()).min(scroll.width() as f32 - 14.0);
    for row in h.rows() {
        let name = name_of(&row);
        let tooltip = class_in(&row, "sidebar-row")
            .tooltip_text()
            .map_or_else(String::new, |text| text.to_string());
        if name != "New page" && !tooltip.starts_with(&name) {
            problems.push(format!("{name}: its tooltip is {tooltip:?}"));
        }
        let more = more_of(&row);
        if more.is_visible() {
            let bounds = more.compute_bounds(&scroll).unwrap();
            if bounds.x() < 0.0
                || bounds.x() + bounds.width() > clear + 0.5
                || bounds.width() < 20.0
            {
                problems.push(format!("{name}: its menu button is at {bounds:?}"));
            }
        }
    }
    problems
}

#[test]
fn the_tree_never_scrolls_sideways_at_any_depth_with_or_without_a_scrollbar() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        let _look = ExplicitLook::apply();
        // The desktop's own font, larger than GTK's default.
        gtk::Settings::default()
            .unwrap()
            .set_gtk_font_name(Some("Adwaita Sans 11"));
        for model in [&PLUS, &PLUS_XL, &CLASSIC, &XL, &MINI, &NEO] {
            // 1400 px show every row; 420 px need the vertical scrollbar.
            for (levels, height, overlay) in [
                (0, 1400, true),
                (0, 420, true),
                (0, 420, false),
                (12, 1400, true),
                (12, 420, false),
            ] {
                let Some(h) = harness(height) else { return };
                h.tree_scroll().set_overlay_scrolling(overlay);
                let (tree, minis) = real_structure(model, levels);
                let deepest = if levels == 0 { "p2" } else { "deepest" };
                h.show(&tree, &minis, deepest);
                let mut problems = sideways_problems(&h);
                let adjustment = h.vadjustment();
                adjustment.set_value(0.0);
                h.settle();
                problems.extend(sideways_problems(&h));
                assert_eq!(
                    problems,
                    Vec::<String>::new(),
                    "{}: {levels} more levels, {height} px, overlay scrollbar {overlay}",
                    model.name
                );
            }
        }
    });
}

#[test]
fn a_cut_name_keeps_the_number_that_tells_two_pages_apart() {
    run_gtk_test(|| {
        let Some(h) = harness(600) else { return };
        let long = |number| format!("A very long name that two pages share ({number})");
        let tree = OrganizationTree {
            profiles: vec![profile(
                "Base",
                None,
                vec![
                    page("a", &long(1), 1, Vec::new()),
                    page("b", &long(2), 2, Vec::new()),
                    page(
                        "c",
                        "A very long name that only one page has",
                        3,
                        Vec::new(),
                    ),
                ],
            )],
        };
        h.show(&tree, &Minis::new(), "a");
        let cut: Vec<_> = h.rows()[1..4]
            .iter()
            .map(|row| {
                let name = descendants_of::<Label>(row)
                    .into_iter()
                    .find(|label| label.has_css_class("sidebar-name"))
                    .unwrap();
                (name.layout().is_ellipsized(), name.ellipsize())
            })
            .collect();
        use gtk::pango::EllipsizeMode::{End, Middle};
        assert_eq!(cut, [(true, Middle), (true, Middle), (true, End)]);
    });
}

#[test]
fn every_row_and_control_has_an_accessible_name() {
    run_gtk_test(|| {
        let Some(h) = harness(700) else { return };
        let (tree, minis) = sample();
        h.show(&tree, &minis, MIXER);
        assert_label(&h.list(), "Profiles, folders and pages");
        for (name, label) in [
            ("Base", "Profile Base, manual, current profile"),
            ("Everyday", "Page Everyday, 6 keys"),
            ("Audio mix", "Folder Audio mix, 2 pages"),
            ("Mixer", "Page Mixer, 3 keys, current page"),
            ("New page", "New page in Base"),
            ("OBS", "Profile OBS, switches in for com.obsproject.Studio"),
        ] {
            assert_label(&h.row(name), label);
        }
        assert_label(&more_of(&h.row("Everyday")), "Options for page Everyday");
        assert_label(
            &more_of(&h.row("Audio mix")),
            "Options for folder Audio mix",
        );
        assert_label(&more_of(&h.row("OBS")), "Options for profile OBS");
    });
}

#[test]
fn the_window_may_update_the_sidebar_from_inside_an_intent() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        let shared: Rc<RefCell<Option<Sidebar>>> = Rc::default();
        let target = shared.clone();
        let (tree, minis) = sample();
        let (next_tree, next_minis) = (tree.clone(), minis.clone());
        let sidebar = Sidebar::new(move |intent| {
            let sidebar = target.borrow().clone().unwrap();
            if let SidebarIntent::DeletePage { key } = intent {
                let mut tree = next_tree.clone();
                tree.profiles[0].pages.retain(|page| page.key != key);
                sidebar.update(&tree, &next_minis, "Base");
            }
        });
        *shared.borrow_mut() = Some(sidebar.clone());
        let window = ApplicationWindow::builder()
            .default_width(SIDEBAR_WIDTH)
            .default_height(700)
            .build();
        install_style(&window);
        window.set_child(Some(&sidebar.root()));
        window.present();
        wait_for_frame(&window);
        let h = Harness {
            window,
            sidebar,
            intents: Rc::default(),
        };
        h.show(&tree, &minis, "Base");
        h.focus_row("Streaming");
        choose(&h.open_menu("Streaming"), "Delete page…");
        h.settle();
        assert_eq!(h.names(), ["Base", "Everyday", "New page", "OBS", "Studio"]);
        shared.borrow_mut().take();
    });
}

#[test]
fn a_dropped_sidebar_frees_its_widgets() {
    run_gtk_test(|| {
        let Some(h) = harness(700) else { return };
        let (tree, minis) = sample();
        h.show(&tree, &minis, "Base");
        let list = h.list().downgrade();
        let root = h.root().downgrade();
        drop(h);
        let context = glib::MainContext::default();
        while context.iteration(false) {}
        assert!(list.upgrade().is_none(), "the list is freed");
        assert!(root.upgrade().is_none(), "the panel is freed");
    });
}

fn luminance(pixel: &[u8]) -> f64 {
    (0.0722 * f64::from(pixel[0]) + 0.7152 * f64::from(pixel[1]) + 0.2126 * f64::from(pixel[2]))
        / 255.0
}

/// Where the captures go; an unset or empty variable asks for none, so nothing is ever written
/// into the working directory by accident.
fn capture_directory() -> Option<std::path::PathBuf> {
    std::env::var_os("STREAMDECK_SIDEBAR_QA_DIR")
        .filter(|directory| !directory.is_empty())
        .map(std::path::PathBuf::from)
}

/// Saves `widget` when the captures were asked for.
fn save_capture(window: &ApplicationWindow, widget: &impl IsA<gtk::Widget>, name: &str) {
    let Some(directory) = capture_directory() else {
        return;
    };
    std::fs::create_dir_all(&directory).unwrap();
    rendered_texture(window, widget)
        .save_to_png(directory.join(name))
        .unwrap();
}

/// The same for a popover, which is its own surface.
fn save_popover(popover: &gtk::Popover, name: &str) {
    let Some(directory) = capture_directory() else {
        return;
    };
    rendered_texture(popover, popover)
        .save_to_png(directory.join(name))
        .unwrap();
}

/// The artboard's sidebar: its profiles, its open folder and its footer.
fn artboard() -> (OrganizationTree, Minis) {
    let (mut tree, mut minis) = sample();
    tree.profiles[0].pages[0].folders.extend([
        folder("Lighting", vec![page("lights", "Scenes", 1, Vec::new())]),
        folder(
            "Studio tools",
            vec![page("tools", "Shortcuts", 1, Vec::new())],
        ),
    ]);
    let colours = [
        (0x25, 0x4b, 0x75),
        (0x5c, 0x35, 0x66),
        (0x24, 0x5c, 0x58),
        (0x66, 0x46, 0x2c),
        (0x55, 0x44, 0x7a),
    ];
    let coloured = |count: usize| {
        let mut picture = PageMini::blank(&PLUS);
        for (index, key) in picture.keys.iter_mut().take(count).enumerate() {
            *key = match colours.get(index) {
                Some(&(red, green, blue)) => MiniKey::Colour(Rgb { red, green, blue }),
                None => MiniKey::Filled,
            };
        }
        picture
    };
    minis.insert("Base".into(), coloured(8));
    minis.insert(MIXER.into(), coloured(3));
    minis.insert("lights".into(), coloured(2));
    minis.insert("Base (2)".into(), coloured(0));
    minis.insert("OBS".into(), coloured(3));
    (tree, minis)
}

#[test]
fn dark_and_light_render_the_sidebar_without_clipping() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        for (theme, dark) in [("dark", true), ("light", false)] {
            let _look = ExplicitLook::apply_with(dark);
            let h = harness(820).unwrap();
            let (tree, minis) = artboard();
            let footer = h.sidebar.footer();
            footer.set_plugins(1, 1);
            footer.set_obs(ObsState::Connected);
            footer.set_devices(&[&PLUS, &NEO], &PLUS);
            h.show(&tree, &minis, "Base");
            list_row(&h.row("Everyday")).set_expanded(true);
            h.settle();
            list_row(&h.row("Audio mix")).set_expanded(true);
            h.settle();
            let root = h.root();
            for class in [
                "sidebar-title",
                "sidebar-add",
                "sidebar-footer",
                "sidebar-plugins",
                "sidebar-plugin-add",
                "sidebar-plugin-update",
                "sidebar-obs",
                "sidebar-device-picker",
            ] {
                assert!(inside(&class_in(&root, class), &root), "{theme}: {class}");
            }
            assert!(h.rows().len() >= 9);
            for row in h.rows() {
                let name = name_of(&row);
                assert!(inside(&row, &root), "{theme}: row {name}");
                for part in descendants_of::<gtk::Widget>(&row) {
                    if part.is_visible() && part.is_mapped() && part.width() > 0 {
                        assert!(
                            inside(&part, &root),
                            "{theme}: {name}: {}",
                            part.type_().name()
                        );
                    }
                }
            }
            let pixels = rendered_pixels(&h.window, &root);
            // The last pixel of the header line, left of the title: the panel's own surface.
            let surface = luminance(&pixels[4 * (root.width() as usize * 4 + 4)..][..4]);
            if dark {
                assert!(surface < 0.25, "{theme}: {surface}");
            } else {
                assert!(surface > 0.8, "{theme}: {surface}");
            }
            h.focus_row("Streaming");
            save_capture(&h.window, &root, &format!("sidebar-{theme}.png"));
            let menu = h.open_menu("OBS");
            save_popover(&menu, &format!("menu-profile-{theme}.png"));
            menu.popdown();
            let menu = h.open_menu("Everyday");
            save_popover(&menu, &format!("menu-page-{theme}.png"));
            menu.popdown();
            let menu = h.open_menu("Base");
            save_popover(&menu, &format!("menu-base-{theme}.png"));
            menu.popdown();
            footer.set_devices(&[&PLUS], &PLUS);
            footer.set_obs(ObsState::Failed);
            h.show(&many_pages(64), &Minis::new(), "p1");
            h.window.set_default_size(SIDEBAR_WIDTH, 380);
            h.settle();
            save_capture(&h.window, &root, &format!("sidebar-small-{theme}.png"));
        }
    });
}
