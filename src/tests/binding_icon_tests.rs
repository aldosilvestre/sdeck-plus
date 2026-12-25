//! Binding icons in the window: Action menu rows, preview keys, dials and
//! touch sections (feature: binding icons).
use super::preview_model_tests;
use super::ui_refresh_tests::fixture;
use super::*;
use sdeck_plus::binding_icons::BindingIcon;

fn descendants<T: IsA<gtk::Widget> + glib::object::IsClass>(widget: &gtk::Widget) -> Vec<T> {
    let mut found = Vec::new();
    if let Ok(value) = widget.clone().downcast::<T>() {
        found.push(value);
    }
    let mut child = widget.first_child();
    while let Some(widget) = child {
        found.extend(descendants::<T>(&widget));
        child = widget.next_sibling();
    }
    found
}

/// Icon widgets carry the vocabulary id in their name.
fn icon_ids(widget: &gtk::Widget) -> Vec<String> {
    descendants::<gtk::DrawingArea>(widget)
        .into_iter()
        .filter(|area| area.has_css_class("binding-icon") && area.is_visible())
        .map(|area| area.widget_name().to_string())
        .collect()
}

/// Open the dropdown's native popup and wait until it is mapped and painted.
fn open_popup(picker: &gtk::DropDown, panel: &gtk::Popover) {
    // The form scrolls inside its panel. Popups need their
    // anchor visible so GTK allocates and paints the native list rows.
    let mut ancestor = picker.parent();
    while let Some(widget) = ancestor {
        if let Some(scroll) = widget.downcast_ref::<gtk::ScrolledWindow>() {
            if let Some(bounds) = picker.compute_bounds(scroll) {
                let adjustment = scroll.vadjustment();
                adjustment.set_value(adjustment.value() + f64::from(bounds.y()) - 40.0);
                wait_for_frame(scroll);
            }
            // Keep going: the form's own scroller sits inside the page's.
        }
        ancestor = widget.parent();
    }
    let main_loop = glib::MainLoop::new(None, false);
    let done = main_loop.clone();
    let signal = panel.connect_map(move |_| done.quit());
    let expired = Rc::new(Cell::new(false));
    let flag = expired.clone();
    let done = main_loop.clone();
    let timeout = glib::timeout_add_local_once(Duration::from_secs(5), move || {
        flag.set(true);
        done.quit();
    });
    assert!(picker.activate(), "native dropdown activation");
    if !panel.is_mapped() {
        main_loop.run();
    }
    panel.disconnect(signal);
    if !expired.get() {
        timeout.remove();
    }
    assert!(panel.is_mapped(), "dropdown popup did not map");
    wait_for_frame(panel);
    // The list creates its rows in idle steps after mapping, possibly in
    // batches under load: wait until the drawn icons stop changing (bounded).
    let drawn = || {
        descendants::<gtk::DrawingArea>(panel.upcast_ref())
            .iter()
            .filter(|area| area.has_css_class("binding-icon") && area.is_visible())
            .count()
    };
    let started = std::time::Instant::now();
    let mut previous = usize::MAX;
    while started.elapsed() < Duration::from_secs(3) {
        glib::MainContext::default().iteration(false);
        wait_for_frame(panel);
        let now = drawn();
        if now > 0 && now == previous {
            break;
        }
        previous = now;
    }
}

/// The icon ids of the picker's row `name`.
fn row_icons(widgets: &MonitorWidgets, name: &str) -> Vec<String> {
    icon_ids(super::plugin_ui_tests::picker_row(widgets, name).upcast_ref())
}

/// The chosen action's card: its icon ids and its name.
fn card(widgets: &MonitorWidgets) -> (Vec<String>, String) {
    let card = preview_model_tests::descendants_of::<gtk::Widget>(widgets.root.upcast_ref())
        .into_iter()
        .find(|widget| widget.has_css_class("action-card"))
        .expect("the action card");
    let name = descendants::<Label>(&card)
        .into_iter()
        .find(|label| label.has_css_class("action-card-name"))
        .expect("the card's name")
        .text()
        .to_string();
    (icon_ids(&card), name)
}

#[test]
fn action_menu_rows_show_an_icon_name_and_check_mark() {
    run_gtk_test(assert_action_menu_icons);
}

/// Every action of the picker shows its icon beside its name, and the chosen one is the card.
fn assert_action_menu_icons() {
    let Some(fixture) = fixture("action-menu-icons", |_| {}) else {
        return;
    };
    let widgets = &fixture.widgets;
    let ui = &widgets.binding_ui;
    ui.select_control(ControlKind::Encoder, Some(1), true)
        .unwrap();
    wait_for_frame(&fixture.window);
    for (index, name) in (0..).zip([
        "Go to profile or page",
        "Run command",
        "Open application",
        "Shortcut",
        "Send named event",
    ]) {
        assert_eq!(
            row_icons(widgets, name),
            [BindingIcon::for_action_type(index).id()],
            "{name}"
        );
    }
    assert_eq!(
        row_icons(widgets, "None"),
        [BindingIcon::for_action_type(7).id()]
    );
    ui.action_picker.set_selected(3);
    wait_for_frame(&fixture.window);
    assert_eq!(
        card(widgets),
        (
            vec![BindingIcon::for_action_type(3).id().to_owned()],
            "Shortcut".to_owned()
        )
    );
    ui.action_picker.set_selected(6);
    wait_for_frame(&fixture.window);
    assert_eq!(card(widgets).0, ["play-sound"]);
    eprintln!("GTK action menu icon assertions executed");
}

/// How many handlers GObject holds for `picker`'s `notify::selected`.
fn selection_handlers(picker: &gtk::DropDown) -> u32 {
    use gtk::glib::{gobject_ffi, subclass::signal::SignalId, translate::IntoGlib};
    let signal = SignalId::lookup("notify", picker.type_())
        .expect("the notify signal")
        .into_glib();
    let detail = glib::Quark::from_str("selected").into_glib();
    let mask = gobject_ffi::G_SIGNAL_MATCH_ID | gobject_ffi::G_SIGNAL_MATCH_DETAIL;
    let instance = picker.as_ptr().cast::<gobject_ffi::GObject>();
    // SAFETY: `instance` is a live GObject owned by this thread. Blocking every handler of one
    // signal and detail and unblocking the same set at once leaves each of them as it was.
    unsafe {
        let count = gobject_ffi::g_signal_handlers_block_matched(
            instance,
            mask,
            signal,
            detail,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        );
        gobject_ffi::g_signal_handlers_unblock_matched(
            instance,
            mask,
            signal,
            detail,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        );
        count
    }
}

/// Each row of the open list by name, with whether it shows the check mark.
fn check_marks(panel: &gtk::Popover) -> Vec<(String, bool)> {
    let mut rows: Vec<(String, bool)> = descendants::<GtkBox>(panel.upcast_ref())
        .into_iter()
        .filter(|row| row.has_css_class("icon-row") && row.is_mapped())
        .map(|row| {
            let name = descendants::<Label>(row.upcast_ref())[0].text().to_string();
            let check = row
                .last_child()
                .and_downcast::<gtk::Image>()
                .expect("the check mark ends the row");
            (name, check.opacity() > 0.5)
        })
        .collect();
    rows.sort();
    rows
}

/// A list row follows the selection only while it is bound, so opening and rewriting a list any
/// number of times leaves at most one handler per row on the drop-down.
#[test]
fn opening_and_rewriting_an_icon_list_never_adds_selection_handlers() {
    run_gtk_test(assert_flat_selection_handlers);
}

fn assert_flat_selection_handlers() {
    if !init_gtk_for_test() {
        return;
    }
    gtk::Settings::default()
        .unwrap()
        .set_gtk_enable_animations(false);
    const ROWS: u32 = 3;
    type Install = fn(&gtk::DropDown);
    let cases: [(&str, Install); 2] = [
        ("action rows", |picker| {
            crate::binding_icon::icon_dropdown(picker, |_| BindingIcon::Generic)
        }),
        ("picture target rows", |picker| {
            crate::binding_icon::target_dropdown(
                picker,
                Rc::new(|| (1..=3).map(ArtworkTarget::Keypad).collect()),
                Rc::new(|_| Some((BindingIcon::Generic, "Generic".to_owned()))),
                Rc::new(|| (&sdeck_plus::device_model::PLUS, Vec::new())),
            )
        }),
    ];
    for (case, install) in cases {
        let names = gtk::StringList::new(&["a", "b", "c"]);
        let picker = gtk::DropDown::new(Some(names.clone()), gtk::Expression::NONE);
        let before = selection_handlers(&picker);
        install(&picker);
        let window = gtk::Window::builder()
            .default_width(320)
            .default_height(320)
            .child(&picker)
            .build();
        window.present();
        wait_for_frame(&window);
        let panel = descendants::<gtk::Popover>(picker.upcast_ref())
            .into_iter()
            .next()
            .expect("the drop-down's popover");
        let added: Vec<u32> = (0..20)
            .map(|round| {
                open_popup(&picker, &panel);
                let next: Vec<String> = (0..ROWS).map(|row| format!("{round} {row}")).collect();
                let next: Vec<&str> = next.iter().map(String::as_str).collect();
                names.splice(0, ROWS, &next);
                wait_for_frame(&panel);
                panel.popdown();
                names.splice(0, ROWS, &["a", "b", "c"]);
                wait_for_frame(&window);
                selection_handlers(&picker) - before
            })
            .collect();
        assert!(
            added.iter().all(|count| *count <= ROWS),
            "{case}: handlers left on the drop-down after each round: {added:?}"
        );
        // The rows still follow the selection while the list is open.
        open_popup(&picker, &panel);
        picker.set_selected(2);
        assert_eq!(
            check_marks(&panel),
            [("a", false), ("b", false), ("c", true)].map(|(name, on)| (name.to_owned(), on)),
            "{case}"
        );
        picker.set_selected(0);
        assert_eq!(
            check_marks(&panel),
            [("a", true), ("b", false), ("c", false)].map(|(name, on)| (name.to_owned(), on)),
            "{case}"
        );
        panel.popdown();
        window.destroy();
    }
}

#[test]
fn preview_dials_show_their_action_icon_with_the_caption() {
    run_gtk_test(assert_dial_icons);
}

fn assert_dial_icons() {
    let volume = Action::Feature(sdeck_plus::features::FeatureAction::Desktop(
        sdeck_plus::desktop_actions::DesktopAction::Media(
            sdeck_plus::desktop_actions::MediaCommand::VolumeUp,
        ),
    ));
    let Some(fixture) = fixture("dial-icons", |store| {
        store
            .bind("Base", Trigger::EncoderClockwise(2), volume.clone())
            .unwrap();
        store
            .bind(
                "Base",
                Trigger::EncoderPress(3),
                Action::Shortcut {
                    modifiers: vec!["CTRL".into()],
                    key: "m".into(),
                },
            )
            .unwrap();
        store
            .bind("Base", Trigger::EncoderPress(4), Action::None)
            .unwrap();
    }) else {
        return;
    };
    let widgets = &fixture.widgets;
    let icons = &widgets.binding_ui.dial_icons;
    assert_eq!(icons.len(), 4);
    assert!(!icons[0].is_visible(), "unassigned dials stay plain");
    assert!(!icons[3].is_visible(), "None shows no icon");
    assert_eq!(icons[1].widget_name(), "volume-up");
    assert_eq!(icons[2].widget_name(), "shortcut");
    let content = widgets.scroller.child().unwrap();
    for index in [1, 2] {
        let icon = &icons[index];
        assert!(icon.is_visible() && icon.has_css_class("binding-icon"));
        assert!(!icon.can_target(), "the knob keeps every click");
        let knob = widgets.encoder_widgets[index]
            .compute_bounds(&content)
            .unwrap();
        let bounds = icon.compute_bounds(&content).unwrap();
        let center = |rect: &gtk::graphene::Rect| {
            (
                rect.x() + rect.width() / 2.0,
                rect.y() + rect.height() / 2.0,
            )
        };
        let (icon_x, icon_y) = center(&bounds);
        let (knob_x, knob_y) = center(&knob);
        assert!((icon_x - knob_x).abs() <= 1.0 && (icon_y - knob_y).abs() <= 1.0);
        // The caption sits directly below the same knob.
        let caption = widgets.binding_ui.dial_legends[index]
            .compute_bounds(&content)
            .unwrap();
        assert!(caption.y() >= bounds.y() + bounds.height());
    }
    fixture
        .layers
        .borrow_mut()
        .unbind("Base", &Trigger::EncoderClockwise(2))
        .unwrap();
    widgets.binding_ui.refresh_summaries(&fixture.layers);
    assert!(!icons[1].is_visible());
    eprintln!("GTK dial icon assertions executed");
}

/// Bind the dials the knob tests look at: the first stays unassigned, the
/// fourth is bound to `None`, the others carry an action each.
fn bind_dial_objects(store: &mut LayerStore, dials: u8) {
    use sdeck_plus::desktop_actions::{DesktopAction, MediaCommand, ScrollDirection};
    use sdeck_plus::features::FeatureAction;
    let desktop = |action| Action::Feature(FeatureAction::Desktop(action));
    let bindings = [
        None,
        Some((
            Trigger::EncoderClockwise(2),
            desktop(DesktopAction::Media(MediaCommand::VolumeUp)),
        )),
        Some((
            Trigger::EncoderPress(3),
            Action::Shortcut {
                modifiers: vec!["CTRL".into()],
                key: "m".into(),
            },
        )),
        Some((Trigger::EncoderPress(4), Action::None)),
        Some((
            Trigger::EncoderPress(5),
            desktop(DesktopAction::Media(MediaCommand::Next)),
        )),
        Some((
            Trigger::EncoderPress(6),
            desktop(DesktopAction::MouseScroll {
                direction: ScrollDirection::Down,
                ticks: 1,
            }),
        )),
    ];
    for binding in bindings.into_iter().take(usize::from(dials)).flatten() {
        store.bind("Base", binding.0, binding.1).unwrap();
    }
}

/// How much two renderings of the same place differ at (x, y), over the
/// three colour channels.
fn change_at(
    shown: &preview_model_tests::Rendered,
    hidden: &preview_model_tests::Rendered,
    (x, y): (i32, i32),
) -> i32 {
    let at = (y as usize * shown.width as usize + x as usize) * 4;
    (0..3)
        .map(|channel| {
            i32::from(shown.pixels[at + channel]).abs_diff(i32::from(hidden.pixels[at + channel]))
                as i32
        })
        .sum()
}

/// The brightness of a (blue, green, red, alpha) pixel of a texture download.
fn texture_luma(pixels: &[u8], (width, x, y): (i32, i32, i32)) -> i32 {
    let at = (y as usize * width as usize + x as usize) * 4;
    (i32::from(pixels[at]) + i32::from(pixels[at + 1]) + i32::from(pixels[at + 2])) / 3
}

#[test]
fn bound_dials_draw_the_realistic_object_on_their_knob_and_unbound_dials_none() {
    run_gtk_test(assert_realistic_dial_objects);
}

fn assert_realistic_dial_objects() {
    use sdeck_plus::device_model::{PLUS, PLUS_XL};
    for model in [&PLUS, &PLUS_XL] {
        let Some(f) = preview_model_tests::model_fixture("dial-objects", model, |store, _| {
            bind_dial_objects(store, model.dials)
        }) else {
            return;
        };
        let root: gtk::Widget = f.widgets.root.clone().upcast();
        let chassis = preview_model_tests::chassis_of(&root);
        let icons = &f.widgets.binding_ui.dial_icons;
        assert_eq!(icons.len(), usize::from(model.dials));
        for scale in [0.6, 1.0, 1.35] {
            let (shown, _) = preview_model_tests::software_rendered_at(&f.window, &chassis, scale);
            for icon in icons.all() {
                icon.set_visible(false);
            }
            let (hidden, _) = preview_model_tests::software_rendered_at(&f.window, &chassis, scale);
            f.widgets.binding_ui.refresh_summaries(&f.layers);
            for (index, dial) in f.widgets.encoder_widgets.iter().enumerate() {
                let case = format!("{} dial {} at {scale}", model.id, index + 1);
                let knob = dial.compute_bounds(&chassis).unwrap();
                let (left, top) = (
                    (f64::from(knob.x()) * scale).round() as i32,
                    (f64::from(knob.y()) * scale).round() as i32,
                );
                let side = (f64::from(knob.width()) * scale).round() as i32;
                let radius = f64::from(side) / 2.0;
                let middle = (f64::from(left) + radius, f64::from(top) + radius);
                let mut box_: Option<(i32, i32, i32, i32)> = None;
                let (mut rim, mut dark_floor, mut dark) = (0, 255, 0);
                let disc = |x: i32, y: i32| {
                    (f64::from(x) + 0.5 - middle.0).hypot(f64::from(y) + 0.5 - middle.1)
                };
                for y in top..top + side {
                    for x in left..left + side {
                        let change = change_at(&shown, &hidden, (x, y));
                        if disc(x, y) >= 0.92 * radius && change > 0 {
                            rim += 1;
                        }
                        if change >= 120 {
                            box_ = Some(match box_ {
                                None => (x, y, x, y),
                                Some((l, t, r, b)) => (l.min(x), t.min(y), r.max(x), b.max(y)),
                            });
                        }
                        if disc(x, y) <= 0.7 * radius {
                            dark_floor =
                                dark_floor.min(texture_luma(&hidden.pixels, (hidden.width, x, y)));
                        }
                    }
                }
                for y in top..top + side {
                    for x in left..left + side {
                        if disc(x, y) <= 0.7 * radius
                            && texture_luma(&shown.pixels, (shown.width, x, y)) < dark_floor - 10
                        {
                            dark += 1;
                        }
                    }
                }
                let bound = [1, 2, 4, 5].contains(&index);
                if !bound {
                    assert!(!icons[index].is_visible(), "{case}: no icon widget");
                    assert!(box_.is_none() && rim == 0, "{case}: nothing is drawn");
                    continue;
                }
                assert!(icons[index].is_visible(), "{case}");
                let (l, t, r, b) = box_.unwrap_or_else(|| panic!("{case}: no object on the knob"));
                let (width, height) = (f64::from(r - l + 1), f64::from(b - t + 1));
                // About half the knob across in its longer direction (a mouse
                // is narrower than it is tall), well inside the knob.
                let longer = width.max(height);
                assert!(
                    (0.45 * f64::from(side)..=0.9 * f64::from(side)).contains(&longer)
                        && width.min(height) >= 0.25 * f64::from(side),
                    "{case}: the object is {width}x{height} px on a {side} px knob"
                );
                let centre = (f64::from(l + r + 1) / 2.0, f64::from(t + b + 1) / 2.0);
                let slack = 2.0 * scale.max(1.0);
                assert!(
                    (centre.0 - middle.0).abs() <= slack && (centre.1 - middle.1).abs() <= slack,
                    "{case}: the object is centred on {centre:?}, the knob on {middle:?}"
                );
                // No plate: nothing is drawn near the knob's rim.
                assert_eq!(rim, 0, "{case}: something is drawn at the knob's rim");
                // A realistic object carries its own dark contour.
                assert!(
                    dark as f64 >= 6.0 * scale,
                    "{case}: no dark contour around the object ({dark} px)"
                );
            }
            // The objects keep their own family colours.
            let tinted = |index: usize, wanted: fn(i32, i32, i32) -> bool| {
                let knob = f.widgets.encoder_widgets[index]
                    .compute_bounds(&chassis)
                    .unwrap();
                let (left, top) = (
                    (f64::from(knob.x()) * scale) as i32,
                    (f64::from(knob.y()) * scale) as i32,
                );
                let side = (f64::from(knob.width()) * scale) as i32;
                (top..top + side)
                    .flat_map(|y| (left..left + side).map(move |x| (x, y)))
                    .filter(|&(x, y)| {
                        let at = (y as usize * shown.width as usize + x as usize) * 4;
                        let (blue, green, red) = (
                            i32::from(shown.pixels[at]),
                            i32::from(shown.pixels[at + 1]),
                            i32::from(shown.pixels[at + 2]),
                        );
                        wanted(red, green, blue)
                    })
                    .count()
            };
            let enough = (25.0 * scale * scale) as usize;
            assert!(
                tinted(1, |r, g, b| g > r + 30 && b > r + 30) >= enough,
                "{} at {scale}: the volume object is cyan",
                model.id
            );
            assert!(
                tinted(2, |r, g, b| r > b + 60 && g > b + 30) >= enough,
                "{} at {scale}: the shortcut object is amber",
                model.id
            );
        }
        eprintln!(
            "GTK realistic dial object assertions executed for {}",
            model.id
        );
    }
}

/// Opt-in visual review of the dial knobs: `STREAMDECK_DIAL_ICON_QA_DIR=<dir>`
/// writes `dials-<model>-<scale>.png` for the Stream Deck + and the + XL with
/// every dial bound (the user's four, then more), at the preview's smallest,
/// natural and largest scales, drawn by the software renderer. Unset, nothing
/// is written.
#[test]
fn dial_knob_previews_when_explicitly_requested() {
    run_gtk_test(|| {
        let Some(directory) = std::env::var_os("STREAMDECK_DIAL_ICON_QA_DIR") else {
            return;
        };
        let directory = std::path::PathBuf::from(directory);
        std::fs::create_dir_all(&directory).unwrap();
        use sdeck_plus::desktop_actions::{
            DesktopAction, MediaCommand, ScrollDirection, VolumeDirection,
        };
        use sdeck_plus::device_model::{PLUS, PLUS_XL};
        use sdeck_plus::features::FeatureAction;
        let desktop = |action| Action::Feature(FeatureAction::Desktop(action));
        for model in [&PLUS, &PLUS_XL] {
            let bindings = [
                desktop(DesktopAction::VolumeStep {
                    direction: VolumeDirection::Up,
                    percent: 2,
                }),
                desktop(DesktopAction::Media(MediaCommand::Next)),
                desktop(DesktopAction::MouseScroll {
                    direction: ScrollDirection::Down,
                    ticks: 1,
                }),
                desktop(DesktopAction::InputVolumeStep {
                    direction: VolumeDirection::Up,
                    percent: 5,
                }),
                desktop(DesktopAction::Media(MediaCommand::Mute)),
                Action::Shortcut {
                    modifiers: vec!["CTRL".into()],
                    key: "m".into(),
                },
            ];
            let Some(f) = preview_model_tests::model_fixture("dial-qa", model, |store, _| {
                for (index, action) in bindings.iter().take(usize::from(model.dials)).enumerate() {
                    store
                        .bind(
                            "Base",
                            Trigger::EncoderPress(index as u8 + 1),
                            action.clone(),
                        )
                        .unwrap();
                }
            }) else {
                return;
            };
            let root: gtk::Widget = f.widgets.root.clone().upcast();
            let chassis = preview_model_tests::chassis_of(&root);
            for scale in [0.6, 1.0, 1.35] {
                let (_, texture) =
                    preview_model_tests::software_rendered_at(&f.window, &chassis, scale);
                texture
                    .save_to_png(directory.join(format!("dials-{}-{scale}.png", model.id)))
                    .unwrap();
            }
        }
    });
}

struct IconFixture {
    root: std::path::PathBuf,
    window: ApplicationWindow,
    artwork: ArtworkUi,
    hardware: mpsc::Receiver<ArtworkCommand>,
    _widgets: MonitorWidgets,
}

impl Drop for IconFixture {
    fn drop(&mut self) {
        self.window.destroy();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// Production widgets whose artwork output channel the test keeps.
fn icon_fixture(
    tag: &str,
    setup: impl FnOnce(&mut LayerStore, &mut ArtworkStore, &std::path::Path),
) -> Option<IconFixture> {
    if !init_gtk_for_test() {
        return None;
    }
    gtk::Settings::default()
        .unwrap()
        .set_gtk_enable_animations(false);
    let (root, mut store, mut images, source) = artwork_fixture(tag);
    setup(&mut store, &mut images, &source);
    let layers = Rc::new(RefCell::new(store));
    let (output, hardware) = mpsc::channel();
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
    let (commands, _requests) = mpsc::channel();
    let window = ApplicationWindow::builder()
        .default_width(DEFAULT_WIDTH)
        .default_height(DEFAULT_HEIGHT)
        .build();
    install_style(&window);
    let widgets = build_widgets(window.clone(), layers, artwork.clone(), commands);
    window.set_child(Some(&widgets.root));
    window.present();
    wait_for_frame(&window);
    artwork.refresh(true);
    Some(IconFixture {
        root,
        window,
        artwork,
        hardware,
        _widgets: widgets,
    })
}

fn picture(fixture: &IconFixture, target: ArtworkTarget) -> Picture {
    fixture
        .artwork
        .pictures
        .borrow()
        .iter()
        .find(|(shown, _)| *shown == target)
        .map(|(_, picture)| picture.clone())
        .unwrap()
}

/// Lit pixels (near-white captions or accent-colored icons) of a picture's
/// paintable in `rows`.
pub(super) fn bright_pixels(picture: &Picture, rows: std::ops::Range<usize>) -> usize {
    let texture = picture
        .paintable()
        .and_downcast::<gtk::gdk::Texture>()
        .expect("a texture");
    let (width, height) = (texture.width() as usize, texture.height() as usize);
    let mut pixels = vec![0; width * height * 4];
    texture.download(&mut pixels, width * 4);
    rows.flat_map(|y| (0..width).map(move |x| (y * width + x) * 4))
        .filter(|offset| {
            // Memory format is native-endian B8G8R8A8 premultiplied.
            pixels[offset + 3] > 200 && pixels[*offset..offset + 3].iter().any(|c| *c > 180)
        })
        .count()
}

/// A key picture's texture as straight RGB triples, row by row.
pub(super) fn texture_rgb(picture: &Picture) -> Vec<[u8; 3]> {
    let texture = picture
        .paintable()
        .and_downcast::<gtk::gdk::Texture>()
        .expect("a texture");
    let (width, height) = (texture.width() as usize, texture.height() as usize);
    let mut pixels = vec![0; width * height * 4];
    texture.download(&mut pixels, width * 4);
    // Memory format is native-endian B8G8R8A8; key pictures are opaque.
    pixels
        .as_chunks::<4>()
        .0
        .iter()
        .map(|[blue, green, red, _]| [*red, *green, *blue])
        .collect()
}

/// A decoded key image as straight RGB triples, row by row.
fn pixbuf_rgb(image: &gtk::gdk_pixbuf::Pixbuf) -> Vec<[u8; 3]> {
    let bytes = image.read_pixel_bytes();
    let (stride, channels) = (image.rowstride() as usize, image.n_channels() as usize);
    (0..image.height() as usize)
        .flat_map(|y| (0..image.width() as usize).map(move |x| y * stride + x * channels))
        .map(|at| [bytes[at], bytes[at + 1], bytes[at + 2]])
        .collect()
}

/// How many pixels show the timer icon's amber accent and how many show the
/// fixture artwork's blue (`#4488ff`).
fn timer_and_artwork_pixels(pixels: &[[u8; 3]]) -> (usize, usize) {
    let amber = pixels
        .iter()
        .filter(|[red, green, blue]| *red > 140 && *green > 95 && *red > blue.saturating_add(50))
        .count();
    let artwork = pixels
        .iter()
        .filter(|[red, green, blue]| *red < 110 && (100..=175).contains(green) && *blue > 215)
        .count();
    (amber, artwork)
}

fn timer_key_with_artwork(tag: &str) -> Option<IconFixture> {
    icon_fixture(tag, |store, images, source| {
        store
            .bind(
                "Base",
                Trigger::KeyPress(1),
                Action::Feature(sdeck_plus::features::FeatureAction::Timer { seconds: 300 }),
            )
            .unwrap();
        images
            .assign_in_layer("Base", ArtworkTarget::Keypad(1), source)
            .unwrap();
    })
}

fn latest_snapshot(fixture: &IconFixture) -> Vec<ArtworkCommand> {
    fixture
        .hardware
        .try_iter()
        .filter_map(|command| match command {
            ArtworkCommand::Replace(commands) => Some(commands),
            _ => None,
        })
        .last()
        .expect("a device snapshot")
}

pub(super) fn tree_snapshot(root: &std::path::Path) -> Vec<(std::path::PathBuf, Vec<u8>)> {
    let mut files = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        for entry in std::fs::read_dir(&directory).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else {
                files.push((path.clone(), std::fs::read(&path).unwrap()));
            }
        }
    }
    files.sort();
    files
}

#[test]
fn keys_and_touch_sections_without_artwork_show_their_action_icon() {
    run_gtk_test(assert_preview_icons);
}

fn assert_preview_icons() {
    let Some(fixture) = icon_fixture("preview-icons", |store, images, source| {
        let command = Action::Command("make".into());
        store
            .bind("Base", Trigger::KeyPress(1), command.clone())
            .unwrap();
        store.bind("Base", Trigger::KeyPress(2), command).unwrap();
        store
            .bind("Base", Trigger::KeyPress(3), Action::None)
            .unwrap();
        store
            .bind("Base", Trigger::ZoneTap(2), Action::Emit("lights".into()))
            .unwrap();
        // Key 1 keeps its user artwork.
        images
            .assign_in_layer("Base", ArtworkTarget::Keypad(1), source)
            .unwrap();
    }) else {
        return;
    };
    let artwork_root = fixture.root.join("artwork");
    let before = tree_snapshot(&artwork_root);

    let key1 = picture(&fixture, ArtworkTarget::Keypad(1));
    assert!(key1.file().is_some(), "user artwork is shown as before");
    let key2 = picture(&fixture, ArtworkTarget::Keypad(2));
    assert!(key2.is_visible(), "a key without artwork shows its icon");
    assert!(bright_pixels(&key2, 14..64) > 60, "icon in the upper band");
    assert!(bright_pixels(&key2, 70..112) > 10, "caption below the icon");
    assert!(
        !picture(&fixture, ArtworkTarget::Keypad(3)).is_visible(),
        "None keeps the key empty"
    );
    assert!(
        !picture(&fixture, ArtworkTarget::Keypad(4)).is_visible(),
        "unassigned keys stay empty"
    );
    let zone = picture(&fixture, ArtworkTarget::EncoderZone(2));
    assert!(zone.is_visible(), "a bound touch section shows its icon");
    assert!(bright_pixels(&zone, 10..60) > 40);
    assert!(!picture(&fixture, ArtworkTarget::EncoderZone(3)).is_visible());

    // Rendering never writes into the artwork or button-text stores.
    fixture.artwork.refresh(true);
    assert_eq!(tree_snapshot(&artwork_root), before);
    let store = fixture.artwork.store.borrow();
    let store = store.as_ref().unwrap();
    assert!(store
        .assigned_path_in_layer("Base", ArtworkTarget::Keypad(2))
        .is_none());
    assert!(store
        .button_text_in_layer("Base", ArtworkTarget::Keypad(2))
        .is_none());
    // On the device, the key with artwork keeps its plain artwork command.
    let snapshot = fixture
        .hardware
        .try_iter()
        .filter_map(|command| match command {
            ArtworkCommand::Replace(commands) => Some(commands),
            _ => None,
        })
        .last()
        .expect("a device snapshot");
    assert!(snapshot.iter().any(|command| matches!(
        command,
        ArtworkCommand::Assign {
            target: ArtworkTarget::Keypad(1),
            ..
        }
    )));
    eprintln!("GTK preview binding icon assertions executed");
}

#[test]
fn an_idle_timer_key_shows_its_icon_over_its_own_artwork_in_the_preview() {
    run_gtk_test(assert_timer_icon_over_artwork_preview);
}

fn assert_timer_icon_over_artwork_preview() {
    let Some(fixture) = timer_key_with_artwork("timer-icon-art-preview") else {
        return;
    };
    let pixels = texture_rgb(&picture(&fixture, ArtworkTarget::Keypad(1)));
    let (amber, artwork) = timer_and_artwork_pixels(&pixels);
    assert!(
        amber > 100,
        "the timer icon shows over the artwork: {amber} amber pixels"
    );
    assert!(
        artwork > 5000,
        "the artwork stays visible around the icon: {artwork} artwork pixels"
    );
}

#[test]
fn the_text_editor_preview_of_an_idle_timer_key_keeps_its_icon_over_its_artwork() {
    run_gtk_test(assert_timer_icon_over_artwork_text_preview);
}

fn assert_timer_icon_over_artwork_text_preview() {
    use sdeck_plus::button_text::{ButtonText, VerticalAlignment};
    let Some(fixture) = timer_key_with_artwork("timer-icon-art-text") else {
        return;
    };
    // Top text leaves the band below it for the icon.
    let text = ButtonText {
        text: "Tea".into(),
        vertical_alignment: VerticalAlignment::Top,
        ..Default::default()
    };
    let (image, shown) = fixture
        .artwork
        .key_text_image("Base", ArtworkTarget::Keypad(1), &text)
        .unwrap();
    let (amber, artwork) = timer_and_artwork_pixels(&pixbuf_rgb(&image));
    assert!(shown, "the key shows a picture");
    assert!(
        amber > 60,
        "the timer icon shows over the artwork: {amber} amber pixels"
    );
    assert!(
        artwork > 5000,
        "the artwork stays visible around the icon: {artwork} artwork pixels"
    );
}

#[test]
fn an_idle_timer_key_shows_the_preview_picture_on_the_device() {
    run_gtk_test(assert_timer_icon_over_artwork_device);
}

fn assert_timer_icon_over_artwork_device() {
    use sdeck_plus::device_model::PLUS;
    use sdeck_plus::event_api::test_support::{start_hub, SimBus, SimDevice};
    let Some(fixture) = timer_key_with_artwork("timer-icon-art-device") else {
        return;
    };
    let snapshot = latest_snapshot(&fixture);
    // The real HID worker pipeline over a simulated Stream Deck +.
    let bus = SimBus::default();
    let device = SimDevice::new(&PLUS);
    bus.plug("/dev/hidraw-timer-icon", &device);
    let (events, _monitor) = mpsc::channel();
    let hub = start_hub(&bus, events);
    hub.send_artwork(&PLUS, ArtworkCommand::Replace(snapshot))
        .unwrap();
    device.wait_until(|device| device.last_key_jpeg(0).is_some());
    let jpeg = device.last_key_jpeg(0).unwrap();
    drop(hub);
    let shown =
        pixbuf_rgb(&gtk::gdk_pixbuf::Pixbuf::from_read(std::io::Cursor::new(jpeg)).unwrap());
    let (amber, artwork) = timer_and_artwork_pixels(&shown);
    assert!(
        amber > 100,
        "the device shows the timer icon over the artwork: {amber} amber pixels"
    );
    assert!(
        artwork > 5000,
        "the device keeps the artwork around the icon: {artwork} artwork pixels"
    );
    let preview = texture_rgb(&picture(&fixture, ArtworkTarget::Keypad(1)));
    assert_eq!(preview.len(), shown.len(), "preview and device key sizes");
    let difference = preview
        .iter()
        .zip(&shown)
        .flat_map(|(left, right)| (0..3).map(move |channel| left[channel].abs_diff(right[channel])))
        .map(u64::from)
        .sum::<u64>()
        / (preview.len() as u64 * 3);
    assert!(
        difference <= 6,
        "preview and device show the same picture: mean channel difference {difference}"
    );
}

#[test]
fn custom_artwork_still_hides_the_cancel_timer_icon() {
    run_gtk_test(assert_cancel_timer_artwork_unchanged);
}

fn assert_cancel_timer_artwork_unchanged() {
    let Some(fixture) = icon_fixture("cancel-timer-art", |store, images, source| {
        store
            .bind(
                "Base",
                Trigger::KeyPress(3),
                Action::Feature(sdeck_plus::features::FeatureAction::CancelTimer),
            )
            .unwrap();
        images
            .assign_in_layer("Base", ArtworkTarget::Keypad(3), source)
            .unwrap();
    }) else {
        return;
    };
    let snapshot = latest_snapshot(&fixture);
    let shown: Vec<&ArtworkCommand> = snapshot
        .iter()
        .filter(|command| match command {
            ArtworkCommand::Assign { target, .. } | ArtworkCommand::ComposeIcon { target, .. } => {
                *target == ArtworkTarget::Keypad(3)
            }
            _ => false,
        })
        .collect();
    assert!(
        matches!(shown[..], [ArtworkCommand::Assign { .. }]),
        "the device shows only the key's artwork: {shown:?}"
    );
    assert!(
        picture(&fixture, ArtworkTarget::Keypad(3)).file().is_some(),
        "the preview shows the user artwork as before"
    );
}

#[test]
fn icon_actions_share_one_size_and_one_delete_icon() {
    run_gtk_test(assert_icon_action_consistency);
}

fn image_names(widget: &gtk::Widget) -> Vec<String> {
    descendants::<gtk::Image>(widget)
        .into_iter()
        .filter_map(|image| image.icon_name().map(|name| name.to_string()))
        .collect()
}

fn assert_icon_action_consistency() {
    let Some(fixture) = fixture("icon-actions", |_| {}) else {
        return;
    };
    let root = fixture.widgets.root.upcast_ref::<gtk::Widget>();
    let runtime = &fixture.widgets.feature_runtime;
    let mut deletes = Vec::new();
    for button in descendants::<Button>(root) {
        if !button.has_css_class("icon-action") {
            continue;
        }
        let caption = button.tooltip_text().unwrap_or_default().to_string();
        assert!(!caption.is_empty(), "icon actions keep a tooltip");
        for image in descendants::<gtk::Image>(button.upcast_ref()) {
            assert_eq!(image.pixel_size(), 16, "{caption}: 16px icon");
            let name = image.icon_name().unwrap_or_default();
            assert!(name.ends_with("-symbolic"), "{caption}: {name}");
        }
        // Removing a binding has its own red circled X, set by the footer button.
        if caption.starts_with("Delete") {
            deletes.push((caption, image_names(button.upcast_ref())));
        }
    }
    assert!(
        deletes
            .iter()
            .any(|(shown, _)| shown.starts_with("Delete touchscreen page")),
        "Delete touchscreen page is an icon action: {deletes:?}"
    );
    // Pages, folders and profiles are deleted from their row's menu, with the same trash.
    super::tree_support::run(runtime, "Page 1", "New folder on this page…");
    super::tree_support::submit_name(runtime, "Icons");
    for (row, command) in [
        ("Page 1", "Delete page…"),
        ("Icons", "Delete folder…"),
        ("Studio", "Delete profile…"),
    ] {
        let menu = super::tree_support::menu_of(runtime, row);
        let delete = super::tree_support::command(&menu, command);
        deletes.push((command.to_owned(), image_names(delete.upcast_ref())));
        menu.popdown();
    }
    for (caption, names) in &deletes {
        assert_eq!(names, &["user-trash-symbolic"], "{caption}");
    }
    assert!(
        !descendants::<gtk::MenuButton>(root)
            .into_iter()
            .any(|button| button
                .tooltip_text()
                .is_some_and(|tip| tip.starts_with("Organize"))),
        "there is no Organize menu"
    );
    // Text and image editing moved to each key's right-click menu.
    assert!(
        !descendants::<gtk::MenuButton>(root)
            .into_iter()
            .any(|button| matches!(
                button.tooltip_text().as_deref(),
                Some("Add text" | "Edit text")
            )),
        "the inspector no longer carries a text button"
    );
    eprintln!("GTK icon action consistency assertions executed");
}

#[test]
fn device_snapshot_draws_binding_icons_only_where_the_preview_does() {
    run_gtk_test(assert_device_icons);
}

fn assert_device_icons() {
    let Some(fixture) = icon_fixture("device-icons", |store, images, source| {
        let command = Action::Command("make".into());
        store
            .bind("Base", Trigger::KeyPress(1), command.clone())
            .unwrap();
        store
            .bind("Base", Trigger::KeyPress(2), command.clone())
            .unwrap();
        store
            .bind("Base", Trigger::KeyPress(3), Action::None)
            .unwrap();
        store.bind("Base", Trigger::KeyPress(5), command).unwrap();
        images
            .assign_in_layer("Base", ArtworkTarget::Keypad(1), source)
            .unwrap();
        // Centered user text leaves no room: key 5 keeps its text picture.
        images
            .set_button_text_in_layer(
                "Base",
                ArtworkTarget::Keypad(5),
                sdeck_plus::button_text::ButtonText {
                    text: "Build".into(),
                    ..Default::default()
                },
            )
            .unwrap();
        // A second touch page puts a "previous" indicator on section 1.
        let organization = sdeck_plus::organization::Organization::in_memory(store);
        store
            .initialize_touchscreens(&organization, images)
            .unwrap();
        store.create_touchscreen_page("Base").unwrap();
        store
            .bind("Base", Trigger::ZoneTap(1), Action::Emit("lights".into()))
            .unwrap();
        store
            .bind("Base", Trigger::ZonePress(2), Action::Command("ls".into()))
            .unwrap();
    }) else {
        return;
    };
    let snapshot = fixture
        .hardware
        .try_iter()
        .filter_map(|command| match command {
            ArtworkCommand::Replace(commands) => Some(commands),
            _ => None,
        })
        .last()
        .expect("a device snapshot");
    let icons: Vec<(ArtworkTarget, BindingIcon, bool)> = snapshot
        .iter()
        .filter_map(|command| match command {
            ArtworkCommand::ComposeIcon {
                target,
                icon,
                previous,
                ..
            } => Some((*target, *icon, *previous)),
            _ => None,
        })
        .collect();
    assert_eq!(
        icons,
        [
            (ArtworkTarget::Keypad(2), BindingIcon::Command, false),
            (ArtworkTarget::EncoderZone(1), BindingIcon::NamedEvent, true),
            (ArtworkTarget::EncoderZone(2), BindingIcon::Command, false),
        ]
    );
    assert!(snapshot
        .iter()
        .any(|command| matches!(command, ArtworkCommand::ComposeButton { key: 5, .. })));
    // Indicated section 1 is drawn once, by its icon command.
    assert!(!snapshot.iter().any(|command| matches!(
        command,
        ArtworkCommand::ComposeTouchscreenZone { zone: 1, .. }
    )));
    // The worker turns each command into a device JPEG without touching disk.
    for command in snapshot {
        if let ArtworkCommand::ComposeIcon {
            target,
            icon,
            caption,
            text,
            path,
            strip_path,
            previous,
            next,
        } = command
        {
            assert_eq!(path, None, "{target:?}: only timer keys draw over artwork");
            let jpeg = sdeck_plus::image_output::prepare_icon_jpeg(
                target,
                icon,
                &caption,
                text.as_ref(),
                strip_path.as_deref(),
                previous,
                next,
            )
            .unwrap();
            assert_eq!(&jpeg[..2], &[0xff, 0xd8]);
        }
    }
    eprintln!("GTK device binding icon assertions executed");
}

#[test]
fn strip_header_shows_gesture_badges_without_covering_the_sections() {
    run_gtk_test(assert_gesture_badges);
}

fn assert_gesture_badges() {
    use sdeck_plus::layers::SwipeDirection;
    let Some(fixture) = fixture("gesture-badges", |store| {
        store
            .bind(
                "Base",
                Trigger::TouchSwipe(SwipeDirection::Right),
                Action::Emit("lights".into()),
            )
            .unwrap();
        store
            .bind("Base", Trigger::TouchTap, Action::Command("ls".into()))
            .unwrap();
    }) else {
        return;
    };
    let widgets = &fixture.widgets;
    let row = &widgets.binding_ui.gesture_badges;
    let badges = || {
        descendants::<GtkBox>(row.upcast_ref())
            .into_iter()
            .filter(|badge| badge.has_css_class("gesture-badge"))
            .collect::<Vec<_>>()
    };
    let shown: Vec<(Vec<String>, bool, String)> = badges()
        .iter()
        .map(|badge| {
            (
                icon_ids(badge.upcast_ref()),
                badge.has_css_class("default"),
                badge.tooltip_text().unwrap_or_default().to_string(),
            )
        })
        .collect();
    assert_eq!(
        shown,
        [
            (
                vec!["swipe-left".to_owned(), "next-page".to_owned()],
                true,
                "Swipe left (default): Next touchscreen page".to_owned()
            ),
            (
                vec!["swipe-right".to_owned(), "named-event".to_owned()],
                false,
                "Swipe right: Emit lights".to_owned()
            ),
            (
                vec!["tap".to_owned(), "command".to_owned()],
                false,
                "Tap: Run ls".to_owned()
            ),
        ]
    );
    // The badges share the strip header line and stay above the sections.
    assert_eq!(row.parent(), widgets.touch_status.parent());
    let content = widgets.scroller.child().unwrap();
    let header = row.compute_bounds(&content).unwrap();
    for zone in &widgets.zone_widgets {
        let zone = zone.compute_bounds(&content).unwrap();
        assert!(header.y() + header.height() <= zone.y() + 0.5);
    }
    fixture
        .layers
        .borrow_mut()
        .bind(
            "Base",
            Trigger::TouchSwipe(SwipeDirection::Left),
            Action::None,
        )
        .unwrap();
    widgets.binding_ui.refresh_summaries(&fixture.layers);
    assert_eq!(
        badges().len(),
        2,
        "an explicit None removes the default badge"
    );
    eprintln!("GTK strip gesture badge assertions executed");
}

#[test]
fn more_actions_show_specific_icons_in_menus_guidance_and_the_action_button() {
    run_gtk_test(assert_more_action_icons);
}

fn assert_more_action_icons() {
    use sdeck_plus::features::FeatureAction;
    let Some(fixture) = fixture("more-action-icons", |_| {}) else {
        return;
    };
    let widgets = &fixture.widgets;
    let ui = &widgets.binding_ui;
    ui.select_control(ControlKind::Encoder, Some(1), true)
        .unwrap();
    wait_for_frame(&fixture.window);
    let organization: Vec<String> = feature_editor::choice::Choice::ALL
        .into_iter()
        // The touch page actions are offered for touch controls only.
        .filter(|choice| {
            use feature_editor::choice::Choice;
            choice.category() == 2
                && !matches!(
                    choice,
                    Choice::NextTouchscreenPage | Choice::PreviousTouchscreenPage
                )
        })
        .flat_map(|choice| row_icons(widgets, choice.label()))
        .collect();
    assert_eq!(
        organization[..5],
        [
            "next-page",
            "previous-page",
            "go-to-page",
            "folder",
            "parent-folder"
        ]
    );
    let editor = ui.feature_editor.root.upcast_ref::<gtk::Widget>();
    ui.populate_action(&Action::Feature(FeatureAction::Navigation(
        sdeck_plus::organization::NavigationAction::NextPage,
    )));
    wait_for_frame(&fixture.window);
    // Guidance and the card name the chosen action, not "•••".
    let guidance: Vec<String> = icon_ids(editor)
        .into_iter()
        .filter(|id| id == "next-page")
        .collect();
    assert!(!guidance.is_empty(), "guidance shows the action icon");
    assert_eq!(card(widgets).0, ["next-page"]);
    ui.populate_action(&Action::Feature(FeatureAction::Obs(
        sdeck_plus::obs::ObsAction::ToggleRecording,
    )));
    wait_for_frame(&fixture.window);
    assert_eq!(card(widgets).0, ["record"]);
    ui.populate_action(&Action::Command("ls".into()));
    wait_for_frame(&fixture.window);
    assert_eq!(card(widgets).0, ["command"]);
    eprintln!("GTK more action icon assertions executed");
}

#[test]
fn artwork_target_menu_marks_each_control_and_its_action() {
    run_gtk_test(assert_target_menu_icons);
}

fn assert_target_menu_icons() {
    let Some(fixture) = fixture("target-menu-icons", |store| {
        store
            .bind("Base", Trigger::KeyPress(2), Action::Command("ls".into()))
            .unwrap();
        store
            .bind("Base", Trigger::ZoneTap(3), Action::Emit("lights".into()))
            .unwrap();
    }) else {
        return;
    };
    let widgets = &fixture.widgets;
    // Step 2's picture controls are for touch sections; keys have their own.
    widgets.zone_widgets[0]
        .clone()
        .downcast::<Button>()
        .unwrap()
        .emit_clicked();
    super::studio_sidebar_tests::open_step_in(widgets.root.upcast_ref(), "How it looks");
    wait_for_frame(&fixture.window);
    let picker = &widgets.target_picker;
    let panel = descendants::<gtk::Popover>(picker.upcast_ref())
        .into_iter()
        .next()
        .unwrap();
    let rows = || {
        open_popup(picker, &panel);
        let rows: Vec<(String, Option<String>)> = descendants::<GtkBox>(panel.upcast_ref())
            .into_iter()
            .filter(|row| row.has_css_class("icon-row"))
            .map(|row| {
                let areas = descendants::<gtk::DrawingArea>(row.upcast_ref());
                let marker = areas[0].widget_name().to_string();
                let action = areas
                    .iter()
                    .skip(1)
                    .find(|area| area.is_visible())
                    .map(|area| area.widget_name().to_string());
                (marker, action)
            })
            .collect();
        panel.popdown();
        rows
    };
    let shown = rows();
    let markers: Vec<&str> = shown.iter().map(|(marker, _)| marker.as_str()).collect();
    assert_eq!(
        markers,
        [
            "target-strip",
            "target-zone-1",
            "target-zone-2",
            "target-zone-3",
            "target-zone-4",
        ]
    );
    let actions: Vec<(&str, &str)> = shown
        .iter()
        .filter_map(|(marker, action)| Some((marker.as_str(), action.as_deref()?)))
        .collect();
    assert_eq!(actions, [("target-zone-3", "named-event")]);
    // Reopening reflects bindings saved meanwhile.
    fixture
        .layers
        .borrow_mut()
        .bind(
            "Base",
            Trigger::ZoneTap(1),
            Action::Feature(sdeck_plus::features::FeatureAction::Desktop(
                sdeck_plus::desktop_actions::DesktopAction::Media(
                    sdeck_plus::desktop_actions::MediaCommand::Mute,
                ),
            )),
        )
        .unwrap();
    assert_eq!(rows()[1].1.as_deref(), Some("mute"));
    eprintln!("GTK artwork target menu icon assertions executed");
}

#[test]
fn sounds_and_files_whose_original_is_gone_show_a_red_cross_on_their_control() {
    run_gtk_test(assert_missing_file_icons);
}

fn assert_missing_file_icons() {
    use sdeck_plus::{
        asset_links::link_action, desktop_actions::DesktopAction, features::FeatureAction,
    };
    let Some(fixture) = icon_fixture("missing-file-icons", |store, _, _| {
        let root = store.root().to_path_buf();
        let present = root.join("present.wav");
        std::fs::write(&present, b"audio").unwrap();
        let desktop = |action| Action::Feature(FeatureAction::Desktop(action));
        let bindings = [
            (
                Trigger::KeyPress(1),
                desktop(DesktopAction::PlayAudio {
                    path: root.join("gone.wav"),
                }),
            ),
            (
                Trigger::KeyPress(2),
                desktop(DesktopAction::PlayAudio { path: present }),
            ),
            (
                Trigger::KeyPress(3),
                desktop(DesktopAction::Open {
                    target: root.join("gone.txt").to_string_lossy().into_owned(),
                }),
            ),
            (
                Trigger::ZoneTap(1),
                desktop(DesktopAction::Open {
                    target: root.join("gone-too.txt").to_string_lossy().into_owned(),
                }),
            ),
        ];
        for (trigger, action) in bindings {
            let linked = link_action(&root, action).unwrap();
            store.bind("Base", trigger, linked).unwrap();
        }
    }) else {
        return;
    };
    let snapshot = fixture
        .hardware
        .try_iter()
        .filter_map(|command| match command {
            ArtworkCommand::Replace(commands) => Some(commands),
            _ => None,
        })
        .last()
        .expect("a device snapshot");
    let icons: Vec<(ArtworkTarget, BindingIcon, String)> = snapshot
        .iter()
        .filter_map(|command| match command {
            ArtworkCommand::ComposeIcon {
                target,
                icon,
                caption,
                ..
            } => Some((*target, *icon, caption.clone())),
            _ => None,
        })
        .collect();
    let icon_of = |target| {
        icons
            .iter()
            .find(|(shown, _, _)| *shown == target)
            .map(|(_, icon, caption)| (*icon, caption.clone()))
    };
    for target in [
        ArtworkTarget::Keypad(1),
        ArtworkTarget::Keypad(3),
        ArtworkTarget::EncoderZone(1),
    ] {
        let (icon, caption) = icon_of(target).unwrap_or_else(|| panic!("{target:?} has an icon"));
        assert_eq!(icon, BindingIcon::MissingFile, "{target:?}");
        assert!(caption.contains("Missing"), "{caption}");
    }
    assert_eq!(
        icon_of(ArtworkTarget::Keypad(2)).map(|(icon, _)| icon),
        Some(BindingIcon::PlaySound),
        "a file that is there keeps its normal icon"
    );
    if let Some(directory) = std::env::var_os("STREAMDECK_CATALOG_QA_DIR") {
        for (name, target) in [
            ("missing-key", ArtworkTarget::Keypad(1)),
            ("present-key", ArtworkTarget::Keypad(2)),
            ("missing-zone", ArtworkTarget::EncoderZone(1)),
        ] {
            if let Some(texture) = picture(&fixture, target)
                .paintable()
                .and_downcast::<gtk::gdk::Texture>()
            {
                texture
                    .save_to_png(std::path::Path::new(&directory).join(format!("{name}.png")))
                    .unwrap();
            }
        }
    }
}

#[test]
fn a_missing_sound_shows_its_cross_even_with_key_text_or_artwork() {
    run_gtk_test(assert_missing_file_overrides_text_and_artwork);
}

fn assert_missing_file_overrides_text_and_artwork() {
    use sdeck_plus::{
        asset_links::link_action, button_text::ButtonText, desktop_actions::DesktopAction,
        features::FeatureAction,
    };
    let Some(fixture) = icon_fixture("missing-file-text-art", |store, images, source| {
        let root = store.root().to_path_buf();
        let sound = |name: &str| {
            Action::Feature(FeatureAction::Desktop(DesktopAction::PlayAudio {
                path: root.join(name),
            }))
        };
        for (key, name) in [
            (4u8, "dry-fart.mp3"),
            (5, "dry-fart.mp3"),
            (6, "dry-fart.mp3"),
        ] {
            let linked = link_action(&root, sound(name)).unwrap();
            store.bind("Base", Trigger::KeyPress(key), linked).unwrap();
        }
        // Key 4: centered text, the default placement that leaves no free band.
        images
            .set_button_text_in_layer(
                "Base",
                ArtworkTarget::Keypad(4),
                ButtonText {
                    text: "Fart".into(),
                    ..Default::default()
                },
            )
            .unwrap();
        // Key 5: the user's own picture.
        images
            .assign_in_layer("Base", ArtworkTarget::Keypad(5), source)
            .unwrap();
    }) else {
        return;
    };
    let snapshot = fixture
        .hardware
        .try_iter()
        .filter_map(|command| match command {
            ArtworkCommand::Replace(commands) => Some(commands),
            _ => None,
        })
        .last()
        .expect("a device snapshot");
    for key in [4u8, 5, 6] {
        let icon = snapshot.iter().find_map(|command| match command {
            ArtworkCommand::ComposeIcon { target, icon, .. }
                if *target == ArtworkTarget::Keypad(key) =>
            {
                Some(*icon)
            }
            _ => None,
        });
        assert_eq!(icon, Some(BindingIcon::MissingFile), "key {key}");
    }
    // The window's preview of those keys shows red too.
    for key in [4u8, 5, 6] {
        let reddish = bright_pixels(&picture(&fixture, ArtworkTarget::Keypad(key)), 0..120);
        assert!(reddish > 0, "key {key} preview is drawn");
    }
    if let Some(directory) = std::env::var_os("STREAMDECK_CATALOG_QA_DIR") {
        for (name, key) in [
            ("missing-text", 4u8),
            ("missing-art", 5),
            ("missing-plain", 6),
        ] {
            if let Some(texture) = picture(&fixture, ArtworkTarget::Keypad(key))
                .paintable()
                .and_downcast::<gtk::gdk::Texture>()
            {
                texture
                    .save_to_png(std::path::Path::new(&directory).join(format!("{name}.png")))
                    .unwrap();
            }
        }
    }
}

/// What the window's renderer shows of `widget` in the next frame, at the
/// screen's pixels, without asking anything inside it to draw again.
fn on_screen(window: &gtk::Window, widget: &impl IsA<gtk::Widget>) -> Vec<u8> {
    wait_for_frame(window);
    let widget = widget.as_ref();
    let pixels = window.scale_factor();
    let (width, height) = (widget.width() * pixels, widget.height() * pixels);
    let snapshot = gtk::Snapshot::new();
    gtk::WidgetPaintable::new(Some(widget)).snapshot(&snapshot, width.into(), height.into());
    let node = snapshot.to_node().expect("the widget draws something");
    let area = gtk::graphene::Rect::new(0.0, 0.0, width as f32, height as f32);
    let renderer = window.upcast_ref::<gtk::Native>().renderer();
    let texture = renderer
        .expect("a mapped window")
        .render_texture(&node, Some(&area));
    let mut data = vec![0; (width * height * 4) as usize];
    texture.download(&mut data, width as usize * 4);
    data
}

/// The greatest difference between two pictures of the same size, in any
/// channel of any pixel.
fn difference(first: &[u8], second: &[u8]) -> u8 {
    assert_eq!(first.len(), second.len());
    first
        .iter()
        .zip(second)
        .map(|(a, b)| a.abs_diff(*b))
        .max()
        .unwrap_or(0)
}

/// The pixels a `side` x `side` canvas shows when `icon` is painted onto the
/// screen's pixels themselves, for a widget `area` px square whose origin is at
/// `origin` pixels with `scale` pixels to its unit.
fn painted_at_pixels(
    side: i32,
    (origin, scale): ((f64, f64), f64),
    area: i32,
    (icon, size): (BindingIcon, f64),
) -> Vec<u8> {
    let mut surface =
        gtk::cairo::ImageSurface::create(gtk::cairo::Format::ARgb32, side, side).unwrap();
    surface.set_device_scale(scale, scale);
    surface.set_device_offset(origin.0, origin.1);
    {
        let cairo = gtk::cairo::Context::new(&surface).unwrap();
        let centre = (f64::from(area) / 2.0, f64::from(area) / 2.0);
        sdeck_plus::binding_icons::paint(&cairo, icon, centre, size, icon.accent()).unwrap();
    }
    let data = surface.data().unwrap().to_vec();
    data
}

/// The preview's dial icons are pictures painted at the pixels they cover: at
/// every preview scale, wherever between two pixels they fall, the window shows
/// the icon as painted onto those pixels, and it follows a new scale without
/// being asked to draw.
#[test]
fn a_dial_icon_is_painted_at_the_screens_pixels_at_every_preview_scale() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        gtk::Settings::default()
            .unwrap()
            .set_gtk_enable_animations(false);
        let icon = BindingIcon::VolumeUp;
        let size = f64::from(sdeck_plus::preview_layout::DIAL_OBJECT_PX);
        let box_side = sdeck_plus::preview_layout::DIAL_ICON_PX;
        let area = crate::binding_icon::binding_icon(icon);
        area.add_css_class("dial-icon");
        area.set_content_width(box_side);
        area.set_content_height(box_side);
        let fixed = gtk::Fixed::new();
        fixed.put(&area, 0.0, 0.0);
        let window = gtk::Window::builder()
            .default_width(160)
            .default_height(160)
            .child(&fixed)
            .build();
        window.present();
        // Scales of the preview, on whole pixels and between them. (At its
        // largest, 1.35, GTK's own renderer resamples whatever cairo drew on a
        // screen at scale factor 1, this picture like any other drawing.)
        let places: [(f32, (f32, f32)); 8] = [
            (1.0, (3.0, 3.0)),
            (0.6, (3.0, 3.0)),
            (1.3, (3.0, 3.0)),
            (0.6, (3.25, 5.75)),
            (1.0, (3.5, 5.25)),
            (1.3, (3.25, 5.75)),
            (1.172, (11.0, 2.0)),
            (1.0, (3.0, 3.0)),
        ];
        let screen = window.scale_factor();
        let mut greatest = 0;
        for (scale, (x, y)) in places {
            // Only the transform above the icon changes, as when the preview's
            // scale does: nothing asks the icon to draw.
            let transform = gtk::gsk::Transform::new()
                .translate(&gtk::graphene::Point::new(x, y))
                .scale(scale, scale);
            fixed.set_child_transform(&area, Some(&transform));
            let shown = on_screen(&window, &fixed);
            assert_eq!(fixed.width(), fixed.height(), "a square canvas");
            let pixels = f64::from(screen);
            let at = (
                (f64::from(x) * pixels, f64::from(y) * pixels),
                f64::from(scale) * pixels,
            );
            let expected = painted_at_pixels(fixed.width() * screen, at, box_side, (icon, size));
            let found = difference(&shown, &expected);
            eprintln!("scale {scale} at {x},{y} (x{screen}): greatest difference {found}");
            greatest = greatest.max(found);
        }
        window.destroy();
        assert!(greatest <= 2, "greatest difference {greatest}");
    });
}

/// How many handlers GObject holds for `clock`'s `layout`.
fn frame_handlers(clock: &gtk::gdk::FrameClock) -> u32 {
    use gtk::glib::{gobject_ffi, subclass::signal::SignalId, translate::IntoGlib};
    let signal = SignalId::lookup("layout", clock.type_())
        .expect("the layout signal")
        .into_glib();
    let instance = clock.as_ptr().cast::<gobject_ffi::GObject>();
    let count = |block: bool| {
        // SAFETY: `instance` is a live GObject owned by this thread. Blocking
        // every handler of one signal and unblocking the same set at once
        // leaves each of them as it was.
        unsafe {
            let change = if block {
                gobject_ffi::g_signal_handlers_block_matched
            } else {
                gobject_ffi::g_signal_handlers_unblock_matched
            };
            change(
                instance,
                gobject_ffi::G_SIGNAL_MATCH_ID,
                signal,
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        }
    };
    let blocked = count(true);
    count(false);
    blocked
}

/// A painted dial icon watches its window's frames once, however often it is
/// given an icon again, and no longer once it is gone.
#[test]
fn a_dial_icon_painted_again_and_again_adds_no_frame_handlers() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        gtk::Settings::default()
            .unwrap()
            .set_gtk_enable_animations(false);
        let fixed = gtk::Fixed::new();
        let window = gtk::Window::builder()
            .default_width(160)
            .default_height(160)
            .child(&fixed)
            .build();
        window.present();
        wait_for_frame(&window);
        let clock = window.frame_clock().expect("a mapped window");
        let before = frame_handlers(&clock);
        let area = crate::binding_icon::binding_icon(BindingIcon::VolumeUp);
        area.add_css_class("dial-icon");
        area.set_content_width(sdeck_plus::preview_layout::DIAL_ICON_PX);
        area.set_content_height(sdeck_plus::preview_layout::DIAL_ICON_PX);
        fixed.put(&area, 0.0, 0.0);
        wait_for_frame(&window);
        assert_eq!(frame_handlers(&clock), before + 1, "one watch once painted");
        for round in 0..20 {
            let icon = [BindingIcon::Mute, BindingIcon::VolumeUp][round % 2];
            crate::binding_icon::set_binding_icon(&area, icon);
            wait_for_frame(&window);
        }
        assert_eq!(frame_handlers(&clock), before + 1, "still one");
        fixed.remove(&area);
        drop(area);
        wait_for_frame(&window);
        assert_eq!(frame_handlers(&clock), before, "none for an icon gone");
        window.destroy();
    });
}
