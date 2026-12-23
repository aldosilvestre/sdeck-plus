//! The window stays open for days in the tray, so what it does over and over must leave
//! nothing behind. These count live widgets and connected signal handlers, not megabytes.
use super::model_session_tests::count_widgets;
use super::preview_model_tests::descendants_of;
use super::tree_support;
use super::ui_refresh_tests::{fixture, Fixture};
use super::*;
use sdeck_plus::{
    features::{FeatureAction, MultiStep},
    preview_layout::ControlRef,
};
use ui::overlay::{Dialog, Popover, Width};

/// The setting every popover, menu and dialog of the app follows.
const MOTION: &str = "gtk-enable-animations";

/// How many handlers are connected to `signal` of `object`; of `notify`, only those for
/// `property` when one is given.
fn handlers(object: &impl IsA<glib::Object>, signal: &str, property: Option<&str>) -> u32 {
    use glib::translate::{IntoGlib, ToGlibPtr};
    let object: &glib::Object = object.upcast_ref();
    let instance: *mut glib::gobject_ffi::GObject = object.to_glib_none().0;
    let signal = std::ffi::CString::new(signal).expect("a signal name");
    let property = property.map(|name| std::ffi::CString::new(name).expect("a property name"));
    // SAFETY: a live instance and signal names valid for the calls. The handlers matched are
    // blocked and unblocked at once, on the one thread that emits this object's signals.
    unsafe {
        let id = glib::gobject_ffi::g_signal_lookup(signal.as_ptr(), object.type_().into_glib());
        if id == 0 {
            return 0;
        }
        let mut mask = glib::gobject_ffi::G_SIGNAL_MATCH_ID;
        let mut detail = 0;
        if let Some(property) = &property {
            mask |= glib::gobject_ffi::G_SIGNAL_MATCH_DETAIL;
            detail = glib::ffi::g_quark_from_string(property.as_ptr());
        }
        let none = std::ptr::null_mut();
        let found = glib::gobject_ffi::g_signal_handlers_block_matched(
            instance.cast(),
            mask,
            id,
            detail,
            none,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        );
        glib::gobject_ffi::g_signal_handlers_unblock_matched(
            instance.cast(),
            mask,
            id,
            detail,
            none,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        );
        found
    }
}

/// What listens to the motion setting.
fn motion_listeners() -> u32 {
    let settings = gtk::Settings::default().expect("GTK settings");
    handlers(&settings, "notify", Some(MOTION))
}

/// Handles what is queued: popovers close and widgets leave from idle callbacks too.
fn settle(f: &Fixture) {
    let context = glib::MainContext::default();
    for _ in 0..1000 {
        if !context.iteration(false) {
            break;
        }
    }
    wait_for_frame(&f.window);
}

#[test]
fn a_menu_popover_or_dialog_that_is_gone_no_longer_listens_to_the_motion_setting() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        let before = motion_listeners();
        let mut built: Vec<(&str, glib::WeakRef<gtk::Widget>)> = Vec::new();
        for _ in 0..3 {
            let trigger = Button::new();

            let menu = ui::command_menu(&[ui::command_row("edit-copy-symbolic", "Copy")]);
            menu.set_parent(&trigger);
            built.push(("command menu", menu.upcast_ref::<gtk::Widget>().downgrade()));

            let popover = Popover::new(&trigger, Width::Small, "Popover");
            built.push((
                "popover",
                popover.widget.upcast_ref::<gtk::Widget>().downgrade(),
            ));

            let dialog = Dialog::task(None, "Dialog");
            built.push((
                "dialog",
                dialog.window.upcast_ref::<gtk::Widget>().downgrade(),
            ));

            let field = GtkBox::new(Orientation::Vertical, 4);
            field.append(&Label::new(Some("Field")));
            ui::field_help(&field, "Field help", "What the field is for.");
            built.push(("field help", field.upcast_ref::<gtk::Widget>().downgrade()));

            assert!(
                motion_listeners() > before,
                "they follow it while they live"
            );
            menu.unparent();
            popover.widget.unparent();
            dialog.window.destroy();
        }
        for (what, widget) in &built {
            assert!(widget.upgrade().is_none(), "the {what} is kept alive");
        }
        assert_eq!(motion_listeners(), before);
    });
}

/// The profile Studio: a plain key, a multi action and a folder, so that its path has a
/// middle menu and its second key lists steps with a menu each.
fn menus_fixture(tag: &str) -> Option<Fixture> {
    let f = fixture(tag, |store| {
        if !store.layers().contains_key("Studio") {
            store.create("Studio").unwrap();
        }
        store.select("Studio");
        store
            .bind("Studio", Trigger::KeyPress(1), Action::Emit("one".into()))
            .unwrap();
        let steps = ["two", "three"]
            .map(|name| MultiStep::Action(Action::Emit(name.into())))
            .to_vec();
        store
            .bind(
                "Studio",
                Trigger::KeyPress(2),
                Action::Feature(FeatureAction::Multi { steps }),
            )
            .unwrap();
    })?;
    let runtime = &f.widgets.feature_runtime;
    tree_support::run_shown(runtime, "New folder on this page…");
    tree_support::submit_name(runtime, "Kit");
    settle(&f);
    Some(f)
}

fn key(f: &Fixture, number: u8) -> Button {
    f.widgets
        .preview
        .control(ControlRef::Key(number))
        .and_downcast()
        .expect("a key of the deck")
}

fn right_click(key: &Button) {
    let controllers = key.observe_controllers();
    let gesture = (0..controllers.n_items())
        .filter_map(|index| {
            controllers
                .item(index)?
                .downcast::<gtk::GestureClick>()
                .ok()
        })
        .find(|gesture| gesture.button() == 3)
        .expect("right-click gesture");
    gesture.emit_by_name::<()>("pressed", &[&1i32, &4.0f64, &4.0f64]);
}

/// Every popover in the window now, weakly.
fn note_popovers(f: &Fixture, seen: &mut Vec<glib::WeakRef<gtk::Popover>>) {
    for popover in descendants_of::<gtk::Popover>(f.window.upcast_ref()) {
        seen.push(popover.downgrade());
    }
}

/// Every menu and question the window builds anew each time, opened and dismissed once.
fn use_the_menus(f: &Fixture, seen: &mut Vec<glib::WeakRef<gtk::Popover>>) {
    let runtime = &f.widgets.feature_runtime;

    let menu = tree_support::new_menu(runtime);
    note_popovers(f, seen);
    menu.popdown();

    let menu = tree_support::menu_of(runtime, "Studio");
    note_popovers(f, seen);
    menu.popdown();

    key(f, 1).emit_clicked();
    right_click(&key(f, 1));
    let menu = descendants_of::<gtk::Popover>(f.window.upcast_ref())
        .into_iter()
        .find(|popover| popover.has_css_class("key-context-menu") && popover.is_visible())
        .expect("the key's menu");
    note_popovers(f, seen);
    menu.popdown();

    // The steps of the multi action, each with its menu.
    key(f, 2).emit_clicked();
    settle(f);
    note_popovers(f, seen);
    key(f, 1).emit_clicked();

    // Into the folder's page and back: the path gets its middle menu each time.
    tree_support::expand(runtime, "Kit", true);
    let kit = tree_support::row_names(runtime)
        .iter()
        .position(|name| name == "Kit")
        .expect("the folder");
    tree_support::open_nth(runtime, kit + 1);
    settle(f);
    note_popovers(f, seen);
    tree_support::arrow(runtime, "Parent").emit_clicked();

    tree_support::run(runtime, "Studio", "Delete profile…");
    tree_support::question(runtime).response(ResponseType::Cancel);
    settle(f);
}

#[test]
fn menus_and_questions_used_over_and_over_leave_nothing_behind() {
    run_gtk_test(|| {
        let Some(f) = menus_fixture("long-session-menus") else {
            return;
        };
        let mut seen = Vec::new();
        // The first round builds what stays.
        use_the_menus(&f, &mut seen);
        let listeners = motion_listeners();
        for _ in 0..3 {
            use_the_menus(&f, &mut seen);
        }
        assert_eq!(motion_listeners(), listeners, "handlers on the settings");
        let held: Vec<_> = descendants_of::<gtk::Popover>(f.window.upcast_ref());
        let detached: Vec<_> = seen
            .iter()
            .filter_map(glib::WeakRef::upgrade)
            .filter(|popover| !held.contains(popover))
            .map(|popover| popover.css_classes())
            .collect();
        assert!(detached.is_empty(), "popovers kept alive: {detached:?}");
    });
}

/// Handlers connected to the `notify` of the window's widgets and to their scrolling: what a
/// list or a control rebuilt again and again must not connect again.
fn window_listeners(f: &Fixture) -> u32 {
    let mut found = 0;
    let mut pending: Vec<gtk::Widget> = vec![f.window.clone().upcast()];
    while let Some(widget) = pending.pop() {
        found += handlers(&widget, "notify", None);
        if let Some(scroll) = widget.downcast_ref::<gtk::ScrolledWindow>() {
            found += handlers(&scroll.hadjustment(), "value-changed", None);
            found += handlers(&scroll.vadjustment(), "value-changed", None);
        }
        let mut child = widget.first_child();
        while let Some(current) = child {
            child = current.next_sibling();
            pending.push(current);
        }
    }
    found
}

/// Controls, pages, profiles and the popovers that are kept, each used once.
fn use_the_window(f: &Fixture) {
    let runtime = &f.widgets.feature_runtime;
    for control in [
        ControlRef::Dial(1),
        ControlRef::Zone(2),
        ControlRef::Strip,
        ControlRef::Key(2),
        ControlRef::Key(1),
    ] {
        f.widgets
            .preview
            .control(control)
            .and_downcast::<Button>()
            .expect("a control of the deck")
            .emit_clicked();
        settle(f);
    }
    for class in ["sidebar-plugins", "sidebar-obs"] {
        let footer = descendants_of::<Button>(&runtime.sidebar_root().expect("the sidebar"))
            .into_iter()
            .find(|button| button.has_css_class(class))
            .expect("a footer button");
        footer.emit_clicked();
        settle(f);
        for popover in descendants_of::<gtk::Popover>(f.window.upcast_ref()) {
            popover.popdown();
        }
    }
    f.widgets.help_menu.popup();
    settle(f);
    f.widgets.help_menu.popdown();
    // Another profile, then back: the tree, the path and the deck are filled again.
    tree_support::choose_profile(runtime, "Base");
    settle(f);
    tree_support::choose_profile(runtime, "Studio");
    settle(f);
}

#[test]
fn using_the_window_over_and_over_adds_no_widget_and_connects_nothing() {
    run_gtk_test(|| {
        let Some(f) = menus_fixture("long-session-window") else {
            return;
        };
        // Two rounds: lists make their rows as they are first needed.
        use_the_window(&f);
        use_the_window(&f);
        let widgets = count_widgets(f.window.upcast_ref());
        let listeners = window_listeners(&f);
        for _ in 0..3 {
            use_the_window(&f);
        }
        assert_eq!(count_widgets(f.window.upcast_ref()), widgets, "widgets");
        assert_eq!(window_listeners(&f), listeners, "handlers");
    });
}

/// A menu that was shown keeps a surface of its own until it is let go, and the tree has a row
/// for every profile, folder and page: kept, they add up with every row a user has asked.
#[test]
fn a_closed_menu_of_the_tree_is_let_go() {
    run_gtk_test(|| {
        let Some(f) = menus_fixture("long-session-tree-menus") else {
            return;
        };
        let runtime = &f.widgets.feature_runtime;
        let mut menus = Vec::new();
        let mut asked = 0;
        for _ in 0..2 {
            for row in tree_support::rows(runtime) {
                let Some(more) = descendants_of::<gtk::MenuButton>(&row)
                    .into_iter()
                    .find(|button| button.has_css_class("sidebar-more") && button.is_visible())
                else {
                    continue;
                };
                more.popup();
                tree_support::settle(runtime);
                let menu = more.popover().expect("the row's menu");
                assert!(menu.is_visible(), "it opens every time it is asked for");
                menus.push(menu.downgrade());
                menu.popdown();
                drop(menu);
                settle(&f);
                asked += 1;
            }
            let menu = tree_support::new_menu(runtime);
            menus.push(menu.downgrade());
            menu.popdown();
            drop(menu);
            settle(&f);
        }
        assert!(asked >= 4, "rows with a menu were asked: {asked}");
        let kept = menus.iter().filter_map(glib::WeakRef::upgrade).count();
        assert_eq!(kept, 0, "closed menus still alive, of {}", menus.len());
    });
}
