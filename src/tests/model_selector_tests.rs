//! The 'Current' device row of the sidebar footer: when it is a selector, what it lists, how
//! the shown model is chosen, and that with one model (or none) it only names it (T5: the
//! selector moved from the header to the footer; the header badge opens the connection's
//! sentence). No real device, HOME or network is involved.
use super::model_session_tests::{header_label, remember, start, tree, wait_until};
use super::preview_model_tests::{model_fixture, ExplicitLook};
use super::two_device_tests::{start_pair, start_pair_with, Pair, PLUS_PATH, XL_PATH};
use super::*;
use feature_runtime::choose_shown;
use sdeck_plus::{
    device_model::{DeviceModel, PLUS, PLUS_XL},
    event_api::{test_support::SimDevice, ConnectionState, DeviceId},
};

const P: &DeviceModel = &PLUS;
const X: &DeviceModel = &PLUS_XL;
const STATUS_SUFFIX: &str = "connected — keys, dials and touch strip are live";

#[test]
fn choose_shown_follows_the_selection_rules_for_every_combination() {
    // (connected, last used, current, user chose) -> shown
    #[rustfmt::skip]
    let table: [(&[&DeviceModel], &DeviceModel, &DeviceModel, bool, &DeviceModel); 32] = [
        // Nothing connected: the window keeps what it shows.
        (&[], P, P, false, P), (&[], P, P, true, P), (&[], P, X, false, X), (&[], P, X, true, X),
        (&[], X, P, false, P), (&[], X, P, true, P), (&[], X, X, false, X), (&[], X, X, true, X),
        // Only a +: it is shown whatever was used or picked.
        (&[P], P, P, false, P), (&[P], P, P, true, P), (&[P], P, X, false, P), (&[P], P, X, true, P),
        (&[P], X, P, false, P), (&[P], X, P, true, P), (&[P], X, X, false, P), (&[P], X, X, true, P),
        // Only an XL.
        (&[X], P, P, false, X), (&[X], P, P, true, X), (&[X], P, X, false, X), (&[X], P, X, true, X),
        (&[X], X, P, false, X), (&[X], X, P, true, X), (&[X], X, X, false, X), (&[X], X, X, true, X),
        // Both: automatic shows the last used model, a pick sticks.
        (&[P, X], P, P, false, P), (&[P, X], P, P, true, P), (&[P, X], P, X, false, P), (&[P, X], P, X, true, X),
        (&[P, X], X, P, false, X), (&[P, X], X, P, true, P), (&[P, X], X, X, false, X), (&[P, X], X, X, true, X),
    ];
    for (connected, last, current, chose, expected) in table {
        assert_eq!(
            choose_shown(connected, last, current, chose).id,
            expected.id,
            "connected {:?}, last used {}, shown {}, picked {chose}",
            connected.iter().map(|model| model.id).collect::<Vec<_>>(),
            last.id,
            current.id
        );
    }
}

/// Every label text, tooltip and drop-down entry below `widget`.
fn texts(widget: &gtk::Widget, found: &mut Vec<String>) {
    if let Some(label) = widget.downcast_ref::<Label>() {
        found.push(label.text().to_string());
    }
    if let Some(tooltip) = widget.tooltip_text() {
        found.push(tooltip.to_string());
    }
    if let Some(dropdown) = widget.downcast_ref::<gtk::DropDown>() {
        if let Some(model) = dropdown.model() {
            for index in 0..model.n_items() {
                if let Some(entry) = model
                    .item(index)
                    .and_then(|item| item.downcast::<gtk::StringObject>().ok())
                {
                    found.push(entry.string().to_string());
                }
            }
        }
    }
    let mut child = widget.first_child();
    while let Some(current) = child {
        texts(&current, found);
        child = current.next_sibling();
    }
}

/// Whether the device row offers a choice; with one model or none it only names one.
fn selector_visible(pair: &Pair) -> bool {
    pair.registry.selector().dropdown.is_visible()
}

/// The labels the device row shows besides its drop-down.
fn row_words(pair: &Pair) -> Vec<String> {
    let row = pair.registry.selector().root;
    let mut words = Vec::new();
    let mut child = row.first_child();
    while let Some(current) = child {
        if let Some(label) = current.downcast_ref::<Label>() {
            if label.is_visible() {
                words.push(label.text().to_string());
            }
        }
        child = current.next_sibling();
    }
    words
}

fn entries(pair: &Pair) -> Vec<String> {
    let names = &pair.registry.selector().names;
    (0..names.n_items())
        .filter_map(|index| names.string(index))
        .map(String::from)
        .collect()
}

fn wait_shown(pair: &Pair, model: &'static DeviceModel) {
    let registry = pair.registry.clone();
    wait_until(model.name, move || registry.model() == model);
}

fn select(pair: &Pair, model: &DeviceModel) {
    let index = entries(pair)
        .iter()
        .position(|name| name == model.name)
        .expect("the model is listed");
    pair.registry.selector().dropdown.set_selected(index as u32);
}

fn status_text(pair: &Pair) -> String {
    header_label(&pair.window, "connection-detail")
        .text()
        .to_string()
}

fn remembered(pair: &Pair) -> String {
    std::fs::read_to_string(&pair.roots.preference).unwrap()
}

#[test]
fn there_is_no_selector_with_no_device_one_device_or_two_of_one_model() {
    run_gtk_test(|| {
        let Some(pair) = start_pair("selector-hidden") else {
            return;
        };
        assert!(!selector_visible(&pair), "no device");
        assert!(!pair.registry.selector().dropdown.is_focusable());
        assert_eq!(row_words(&pair), ["Current", "Stream Deck +"]);
        let first = SimDevice::new(&PLUS);
        pair.bus.plug(PLUS_PATH, &first);
        pair.wait_devices(1);
        assert!(!selector_visible(&pair), "one + connected");
        assert_eq!(entries(&pair), ["Stream Deck +"]);
        let second = SimDevice::new(&PLUS);
        pair.bus.plug(XL_PATH, &second);
        pair.wait_devices(2);
        assert_eq!(pair.registry.session_count(), 1);
        assert!(!selector_visible(&pair), "two + connected");
        assert!(!pair.registry.selector().dropdown.is_focusable());
        assert_eq!(
            status_text(&pair),
            format!("Stream Deck + x2 {STATUS_SUFFIX}")
        );
    });
}

#[test]
fn a_lone_xl_shows_no_selector_and_the_original_status() {
    run_gtk_test(|| {
        let Some(pair) = start_pair("selector-xl") else {
            return;
        };
        pair.bus.plug(XL_PATH, &SimDevice::new(&PLUS_XL));
        pair.wait_devices(1);
        wait_shown(&pair, &PLUS_XL);
        assert!(!selector_visible(&pair));
        assert_eq!(
            status_text(&pair),
            format!("Stream Deck + XL {STATUS_SUFFIX}")
        );
        assert_eq!(header_label(&pair.window, "status").text(), "Connected");
        assert_eq!(row_words(&pair), ["Current", "Stream Deck + XL"]);
    });
}

#[test]
fn the_selector_appears_with_two_models_and_says_current() {
    run_gtk_test(|| {
        let Some(pair) = start_pair("selector-two") else {
            return;
        };
        let (_plus, _xl) = pair.plug_both();
        assert!(selector_visible(&pair));
        assert_eq!(entries(&pair), ["Stream Deck +", "Stream Deck + XL"]);
        let selector = pair.registry.selector();
        assert!(selector.dropdown.is_focusable());
        assert_eq!(
            selector.dropdown.tooltip_text().as_deref(),
            Some("Choose the Stream Deck to configure")
        );
        assert_eq!(
            row_words(&pair),
            ["Current"],
            "the drop-down names the model"
        );
        let mut found = Vec::new();
        texts(pair.window.upcast_ref(), &mut found);
        assert!(found.iter().any(|text| text == "Current"));
        assert!(
            found.iter().all(|text| !text.contains("Preview")),
            "no 'Preview' anywhere: {found:?}"
        );
        let sentence = format!("Stream Deck + and Stream Deck + XL {STATUS_SUFFIX}");
        assert_eq!(status_text(&pair), sentence);
        let tooltip = header_label(&pair.window, "connection-detail")
            .tooltip_text()
            .unwrap()
            .to_string();
        assert_eq!(
            tooltip,
            format!(
                "{sentence}\nUSB device VID 0FD9 / PID 0084 and 00C6 · HID input and artwork active"
            ),
            "the tooltip starts with the whole sentence"
        );
        assert_eq!(header_label(&pair.window, "status").text(), "Connected");
    });
}

#[test]
fn the_device_selector_is_in_the_sidebar_footer_and_the_menu_stays_on_the_title_row() {
    run_gtk_test(|| {
        let Some(pair) = start_pair("selector-title-row") else {
            return;
        };
        let (_plus, _xl) = pair.plug_both();
        let selector = pair.registry.selector();
        assert!(selector.dropdown.is_visible() && selector.dropdown.is_mapped());
        assert!(selector.root.has_css_class("sidebar-device"));
        let footer = selector.root.parent().expect("the footer");
        assert!(footer.has_css_class("sidebar-footer"));
        assert_eq!(
            footer.last_child().as_ref(),
            Some(selector.root.upcast_ref()),
            "the device is the footer's last row"
        );
        let menu = pair.registry.menu().button();
        let row = menu.parent().unwrap().downcast::<GtkBox>().unwrap();
        assert_eq!(row.orientation(), Orientation::Horizontal);
        assert_eq!(
            row.first_child()
                .unwrap()
                .downcast::<Label>()
                .unwrap()
                .text(),
            "SDECK-PLUS"
        );
        assert_eq!(row.last_child().as_ref(), Some(menu.upcast_ref()));
        assert!(
            !selector.root.is_ancestor(&row),
            "nothing of it in the header"
        );
    });
}

#[test]
fn the_two_model_status_follows_the_supported_order_not_the_plug_order() {
    run_gtk_test(|| {
        let Some(pair) = start_pair("selector-order") else {
            return;
        };
        // The XL plugs in first.
        pair.bus.plug(XL_PATH, &SimDevice::new(&PLUS_XL));
        pair.wait_devices(1);
        assert_eq!(
            status_text(&pair),
            format!("Stream Deck + XL {STATUS_SUFFIX}"),
            "one model keeps today's text"
        );
        assert_eq!(
            header_label(&pair.window, "connection-detail")
                .tooltip_text()
                .unwrap()
                .as_str(),
            "USB device VID 0FD9 / PID 00C6 · HID input and artwork active",
        );
        pair.bus.plug(PLUS_PATH, &SimDevice::new(&PLUS));
        pair.wait_devices(2);
        assert_eq!(
            status_text(&pair),
            format!("Stream Deck + and Stream Deck + XL {STATUS_SUFFIX}")
        );
        assert_eq!(entries(&pair), ["Stream Deck +", "Stream Deck + XL"]);
    });
}

/// The widgets Tab visits, in order, starting from `window`'s first stop.
fn tab_stops(window: &ApplicationWindow) -> Vec<gtk::Widget> {
    gtk::prelude::GtkWindowExt::set_focus(window, None::<&gtk::Widget>);
    let mut stops: Vec<gtk::Widget> = Vec::new();
    for _ in 0..400 {
        if !window.child_focus(gtk::DirectionType::TabForward) {
            break;
        }
        let Some(current) = gtk::prelude::GtkWindowExt::focus(window) else {
            break;
        };
        if stops.contains(&current) {
            break;
        }
        stops.push(current);
    }
    stops
}

fn in_selector(pair: &Pair, widget: &gtk::Widget) -> bool {
    let selector = pair.registry.selector();
    *widget == selector.dropdown
        || widget.is_ancestor(&selector.dropdown)
        || widget.is_ancestor(&selector.root)
}

/// Failure-only description of where focus is and which windows exist.
fn focus_report(pair: &Pair) -> String {
    let describe = |widget: &gtk::Widget| {
        let mut chain = Vec::new();
        let mut current = Some(widget.clone());
        while let Some(item) = current {
            chain.push(format!(
                "{}[{}]",
                item.type_().name(),
                item.css_classes()
                    .iter()
                    .map(|class| class.to_string())
                    .collect::<Vec<_>>()
                    .join(".")
            ));
            current = item.parent();
        }
        chain.join(" < ")
    };
    let selector = pair.registry.selector();
    let focus = gtk::prelude::GtkWindowExt::focus(&pair.window);
    let mut report = format!(
        "focus: {}\nin_selector: {:?}; selector dropdown focused={} visible={} mapped={}\nwindow: {}x{} visible={} active={}\n",
        focus.as_ref().map(describe).unwrap_or_else(|| "none".into()),
        focus.as_ref().map(|focus| in_selector(pair, focus)),
        selector.dropdown.has_focus(),
        selector.root.is_visible(),
        selector.root.is_mapped(),
        pair.window.width(),
        pair.window.height(),
        pair.window.is_visible(),
        pair.window.is_active(),
    );
    for window in gtk::Window::toplevels()
        .snapshot()
        .into_iter()
        .filter_map(|window| window.downcast::<gtk::Window>().ok())
        .filter(|window| window.is_visible())
    {
        report.push_str(&format!(
            "toplevel: {} title={:?} modal={} transient_for_this={} classes={:?}\n",
            window.type_().name(),
            window.title(),
            window.is_modal(),
            window.transient_for().as_ref() == Some(pair.window.upcast_ref()),
            window.css_classes(),
        ));
    }
    report
}

#[test]
fn the_selector_is_a_tab_stop_only_while_it_is_visible() {
    run_gtk_test(|| {
        let Some(pair) = start_pair("selector-tab") else {
            return;
        };
        pair.window.present();
        pair.bus.plug(PLUS_PATH, &SimDevice::new(&PLUS));
        pair.wait_devices(1);
        let stops = tab_stops(&pair.window);
        assert!(!stops.is_empty(), "Tab visits something");
        assert!(stops.iter().all(|stop| !in_selector(&pair, stop)));
        pair.bus.plug(XL_PATH, &SimDevice::new(&PLUS_XL));
        pair.wait_devices(2);
        let forward = tab_stops(&pair.window);
        assert!(
            forward.iter().any(|stop| in_selector(&pair, stop)),
            "Tab reaches the selector"
        );
        // The selector takes focus, and Tab and Shift+Tab both leave it. (GTK
        // orders the header by geometry, so which neighbour Shift+Tab reaches
        // is not pinned down here.)
        let dropdown = pair.registry.selector().dropdown.clone();
        for direction in [
            gtk::DirectionType::TabForward,
            gtk::DirectionType::TabBackward,
        ] {
            assert!(dropdown.grab_focus());
            let moved = pair.window.child_focus(direction);
            let left_selector = gtk::prelude::GtkWindowExt::focus(&pair.window)
                .is_some_and(|focus| !in_selector(&pair, &focus));
            if !(moved && left_selector) {
                // Evidence only on failure, so a passing run is not slowed or reordered.
                panic!(
                    "Tab {direction:?} must leave the selector (moved={moved})\n{}",
                    focus_report(&pair)
                );
            }
        }
        pair.bus.unplug(XL_PATH);
        pair.wait_devices(1);
        assert!(tab_stops(&pair.window)
            .iter()
            .all(|stop| !in_selector(&pair, stop)));
    });
}

fn first_list_view(widget: &gtk::Widget) -> Option<gtk::ListView> {
    if let Some(list) = widget.downcast_ref::<gtk::ListView>() {
        return Some(list.clone());
    }
    let mut child = widget.first_child();
    while let Some(current) = child {
        if let Some(found) = first_list_view(&current) {
            return Some(found);
        }
        child = current.next_sibling();
    }
    None
}

/// gtk4-rs 0.9 cannot synthesize key events in-process (no
/// `gtk_test_widget_send_key` binding, and `gdk::KeyEvent` has no constructor),
/// so this drives what a key press ends in: keyboard focus on the drop-down and
/// its toggle button's `clicked` (Space/Enter), which opens the list of
/// entries; then the selection.
#[test]
fn the_selector_opens_with_activate_and_a_row_chosen_with_enter_switches_the_model() {
    run_gtk_test(|| {
        let Some(pair) = start_pair("selector-keyboard") else {
            return;
        };
        pair.window.present();
        let (_plus, _xl) = pair.plug_both();
        let dropdown = pair.registry.selector().dropdown.clone();
        assert!(dropdown.is_focusable() && dropdown.is_sensitive());
        assert!(dropdown.grab_focus(), "the drop-down takes keyboard focus");
        // Space/Enter on the focused toggle button clicks it, which opens the list.
        let toggle = dropdown
            .first_child()
            .and_then(|child| child.downcast::<gtk::ToggleButton>().ok())
            .expect("the drop-down's toggle button");
        toggle.emit_clicked();
        pair.settle();
        let list = first_list_view(dropdown.upcast_ref()).expect("the list of entries");
        assert!(list.is_mapped(), "activating opens the list");
        assert_eq!(dropdown.selected(), 0);
        assert_eq!(list.model().map(|model| model.n_items()), Some(2));
        // Emitting `activate` on the list or moving its selection model does not
        // reach the drop-down in-process (tried both), so the final choice goes
        // through the drop-down's own selection, as the list's handler does.
        dropdown.set_selected(1);
        pair.settle();
        assert_eq!(dropdown.selected(), 1);
        assert_eq!(pair.registry.model().id, "plus-xl");
        assert_eq!(remembered(&pair), "{\"model\":\"plus-xl\"}\n");
    });
}

#[test]
fn choosing_a_model_shows_its_session_remembers_it_and_keeps_the_other_alive() {
    run_gtk_test(|| {
        let Some(pair) = start_pair("selector-choose") else {
            return;
        };
        let (_plus, _xl) = pair.plug_both();
        let plus = pair.runtime(&PLUS);
        let xl = pair.runtime(&PLUS_XL);
        assert_eq!(pair.registry.model().id, "plus");
        // A draft in the + survives it being hidden; nothing asks.
        let ui = plus.binding_ui();
        // Unfinished, so not saved: a command with no text yet.
        ui.text_entry.set_text("");
        ui.action_picker.set_selected(1);
        assert!(ui.is_dirty());

        select(&pair, &PLUS_XL);
        assert_eq!(pair.registry.model().id, "plus-xl");
        assert_eq!(pair.registry.runtime().session_model().id, "plus-xl");
        assert_eq!(
            header_label(&pair.window, "hardware-brand").text(),
            "STREAM DECK + XL",
            "the XL's editor is the visible stack child"
        );
        assert_eq!(xl.session_model().id, "plus-xl");
        assert_eq!(remembered(&pair), "{\"model\":\"plus-xl\"}\n");
        assert!(gtk::Window::list_toplevels()
            .iter()
            .filter_map(|window| window.clone().downcast::<gtk::MessageDialog>().ok())
            .all(|dialog| !dialog.is_visible()));
        assert_eq!(pair.registry.session_count(), 2);
        assert_eq!(pair.registry.live_devices(&PLUS), 1);
        assert!(plus.binding_ui().is_dirty(), "the hidden + keeps its draft");
        assert!(!status_text(&pair).contains("Preview"));

        select(&pair, &PLUS);
        assert_eq!(pair.registry.model().id, "plus");
        assert_eq!(
            header_label(&pair.window, "hardware-brand").text(),
            "STREAM DECK +"
        );
        assert!(plus.binding_ui().is_dirty());
        assert_eq!(remembered(&pair), "{\"model\":\"plus\"}\n");
    });
}

#[test]
fn unplugging_the_shown_models_device_hides_the_selector_and_shows_the_other() {
    run_gtk_test(|| {
        let Some(pair) = start_pair("selector-unplug") else {
            return;
        };
        let (_plus, _xl) = pair.plug_both();
        assert_eq!(pair.registry.model().id, "plus");
        pair.bus.unplug(PLUS_PATH);
        pair.wait_devices(1);
        wait_shown(&pair, &PLUS_XL);
        assert!(!selector_visible(&pair));
        assert_eq!(
            status_text(&pair),
            format!("Stream Deck + XL {STATUS_SUFFIX}")
        );
        assert_eq!(remembered(&pair), "{\"model\":\"plus-xl\"}\n");
        // With nothing left the window keeps what it shows.
        pair.bus.unplug(XL_PATH);
        pair.wait_devices(0);
        assert_eq!(pair.registry.model().id, "plus-xl");
        assert!(!selector_visible(&pair));
        assert!(!status_text(&pair).contains("Preview"));
    });
}

#[test]
fn a_manual_pick_sticks_until_its_model_has_no_device_left() {
    run_gtk_test(|| {
        let Some(pair) = start_pair("selector-sticks") else {
            return;
        };
        let (_plus, _xl) = pair.plug_both();
        select(&pair, &PLUS_XL);
        // Duplicates and reconnects of the other model change nothing.
        pair.bus.plug("/dev/hidraw3", &SimDevice::new(&PLUS));
        pair.wait_devices(3);
        pair.settle();
        assert_eq!(pair.registry.model().id, "plus-xl");
        pair.bus.unplug(PLUS_PATH);
        pair.wait_devices(2);
        pair.settle();
        assert_eq!(pair.registry.model().id, "plus-xl");
        assert!(selector_visible(&pair));
        // The picked model's last device goes: the remaining model is shown.
        pair.bus.unplug(XL_PATH);
        pair.wait_devices(1);
        wait_shown(&pair, &PLUS);
        assert!(!selector_visible(&pair));
        // The pick is over: the XL coming back does not take the window.
        pair.bus.plug(XL_PATH, &SimDevice::new(&PLUS_XL));
        pair.wait_devices(2);
        pair.settle();
        assert_eq!(pair.registry.model().id, "plus");
    });
}

#[test]
fn a_last_used_model_that_connects_second_is_shown_when_it_connects() {
    run_gtk_test(|| {
        let Some(pair) = start_pair_with("selector-second", |roots| remember(roots, &PLUS_XL))
        else {
            return;
        };
        assert_eq!(pair.registry.model().id, "plus-xl");
        pair.bus.plug(PLUS_PATH, &SimDevice::new(&PLUS));
        pair.wait_devices(1);
        wait_shown(&pair, &PLUS);
        assert_eq!(remembered(&pair), "{\"model\":\"plus\"}\n");
        pair.bus.plug(XL_PATH, &SimDevice::new(&PLUS_XL));
        pair.wait_devices(2);
        wait_shown(&pair, &PLUS_XL);
        assert_eq!(remembered(&pair), "{\"model\":\"plus-xl\"}\n");
        assert!(selector_visible(&pair));
    });
}

#[test]
fn a_model_that_cannot_open_is_not_offered_and_nothing_is_remembered() {
    run_gtk_test(|| {
        let Some(pair) = start_pair_with("selector-failed", |roots| {
            std::fs::write(
                roots.root_for(&PLUS_XL).join("layers.conf"),
                b"this is not a layers file\n",
            )
            .unwrap();
        }) else {
            return;
        };
        let (plus, xl) = (SimDevice::new(&PLUS), SimDevice::new(&PLUS_XL));
        pair.bus.plug(PLUS_PATH, &plus);
        pair.bus.plug(XL_PATH, &xl);
        let opened = xl.clone();
        wait_until("the hub to open the XL", move || opened.opened() >= 1);
        pair.wait_devices(1);
        pair.settle();
        assert!(!selector_visible(&pair));
        assert_eq!(entries(&pair), ["Stream Deck +"]);
        assert_eq!(pair.registry.model().id, "plus");
        assert!(!pair.roots.preference.exists());
    });
}

#[test]
fn the_header_without_a_device_names_no_preview() {
    run_gtk_test(|| {
        let Some(harness) = start("selector-none", |_| {}) else {
            return;
        };
        let mut found = Vec::new();
        texts(harness.window.upcast_ref(), &mut found);
        assert!(found.iter().all(|text| !text.contains("Preview")));
        assert!(found
            .iter()
            .any(|text| text == "No Stream Deck connected — plug one in"));
        assert_eq!(
            header_label(&harness.window, "status").text(),
            "Not connected"
        );
    });
}

// ---- A window with one model (or none) is the window without a selector ----

fn hash(pixels: &[u8]) -> u64 {
    pixels.iter().fold(0xcbf29ce484222325u64, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
    })
}

fn window_hash(window: &ApplicationWindow) -> (i32, i32, u64) {
    wait_for_frame(window);
    wait_for_frame(window);
    let content = window.child().expect("the window content");
    (
        content.width(),
        content.height(),
        hash(&rendered_pixels(window, &content)),
    )
}

/// (connected, dark, hash) for the four renders of one backend.
type Hashes = [(bool, bool, u64); 4];

/// Pixel hashes of the unmodified code of commit 606f5d1 (before any XL work)
/// rendered on the author's host. They depend on fonts, themes and GDK
/// backend, so they only mean something on that host: see
/// [`the_window_with_a_plus_only_is_byte_identical_to_the_one_before_the_xl_work`].
const GOLDEN: [(&str, Hashes); 2] = [
    (
        "GdkX11Display",
        [
            (false, false, 0xf95e7711644dcbce),
            (false, true, 0xb8a1e4269955d503),
            (true, false, 0xfd020e56d4362dc2),
            (true, true, 0xab654ea2ea41e121),
        ],
    ),
    (
        "GdkWaylandDisplay",
        [
            (false, false, 0x958086dd042ce2dc),
            (false, true, 0xa9e2fe7f4b9922ee),
            (true, false, 0x561a53911d5b16b2),
            (true, true, 0xc852c3512248e473),
        ],
    ),
];

/// Manual check against the code before the XL work; never part of the suite.
///
/// To regenerate the goldens for this host: extract commit 606f5d1 with
/// `git archive 606f5d1 | tar -x -C <empty scratch dir>`, add a test there that
/// builds the window as `model_fixture` does here (`build_widgets` over a
/// `LayerStore::open_at` and `ArtworkStore::open_at`, 1000x700, the bundled
/// icons registered, the same explicit look, and the connection state set to
/// the same sentence), render `widgets.root` with `rendered_pixels` and print
/// the FNV-1a hash this file's `hash` computes. Run it with its own
/// `CARGO_TARGET_DIR` for light/dark x searching/connected on the backend you
/// use (`GDK_BACKEND=x11` or Wayland), paste the four hashes into `GOLDEN`
/// under that backend and run this test with `-- --ignored`.
#[test]
#[ignore = "host-specific pixel hashes; see the doc comment to regenerate them"]
fn the_window_with_a_plus_only_is_byte_identical_to_the_one_before_the_xl_work() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        // Production registers the bundled icons before any window.
        app_icon::register().unwrap();
        let backend = gtk::gdk::Display::default().unwrap().type_().name();
        let Some((_, goldens)) = GOLDEN.iter().find(|(name, _)| *name == backend) else {
            eprintln!("no golden for the {backend} backend: pixel identity not checked");
            return;
        };
        for &(connected, dark, expected) in goldens {
            let _look = ExplicitLook::apply_with(dark);
            let Some(fixture) = model_fixture("selector-golden", &PLUS, |_, _| {}) else {
                return;
            };
            if connected {
                show_connection_state(
                    &fixture.widgets.status,
                    &fixture.widgets.connection_detail,
                    &ConnectionState::Connected {
                        device: DeviceId::from_path("sim"),
                        model: &PLUS,
                    },
                    None,
                );
            } else {
                fixture
                    .widgets
                    .connection_detail
                    .set_text("Stream Deck + not connected — plug it in");
            }
            wait_for_frame(&fixture.window);
            wait_for_frame(&fixture.window);
            let root = &fixture.widgets.root;
            assert_eq!((root.width(), root.height()), (1000, 700));
            let found = hash(&rendered_pixels(&fixture.window, root));
            eprintln!("selector golden {backend} connected={connected} dark={dark}: {found:#018x}");
            assert_eq!(
                found, expected,
                "the + window (connected {connected}, dark {dark}) must render exactly as before"
            );
        }
    });
}

/// With one model (or none) the real window renders the same pixels as the very same window
/// without the drop-down in its device row.
fn selector_adds_no_pixels(model: &'static DeviceModel, connected: bool, dark: bool) {
    let _look = ExplicitLook::apply_with(dark);
    let Some(harness) = start("selector-pixels", |roots| remember(roots, model)) else {
        return;
    };
    if connected {
        harness.show_model(model);
        let detail = header_label(&harness.window, "connection-detail");
        wait_until("the connected text", move || {
            detail.text().ends_with(STATUS_SUFFIX)
        });
    }
    let selector = harness.session.selector();
    assert!(!selector.dropdown.is_visible());
    let with = window_hash(&harness.window);
    selector.root.remove(&selector.dropdown);
    let without = window_hash(&harness.window);
    assert_eq!(
        with, without,
        "{} connected {connected} dark {dark}: the hidden drop-down changes pixels",
        model.id
    );
    // Put it back, last in its row, for the footer's own bookkeeping.
    selector.root.append(&selector.dropdown);
}

/// Host-independent: the + window's header has no 'Current' or 'Preview' text
/// and nothing of the selector can take focus.
#[test]
fn the_plus_window_has_no_selector_text_and_no_selector_in_the_tab_order() {
    run_gtk_test(|| {
        let Some(pair) = start_pair("selector-structure") else {
            return;
        };
        pair.bus.plug(PLUS_PATH, &SimDevice::new(&PLUS));
        pair.wait_devices(1);
        let selector = pair.registry.selector();
        assert!(!selector.dropdown.is_visible() && !selector.dropdown.is_focusable());
        assert_eq!(row_words(&pair), ["Current", "Stream Deck +"]);
        // Hidden widgets are skipped by Tab: walk the focusable visible widgets.
        fn focusable(widget: &gtk::Widget, found: &mut Vec<gtk::Widget>) {
            if !widget.is_visible() {
                return;
            }
            if widget.is_focusable() {
                found.push(widget.clone());
            }
            let mut child = widget.first_child();
            while let Some(current) = child {
                focusable(&current, found);
                child = current.next_sibling();
            }
        }
        let mut tab = Vec::new();
        focusable(pair.window.upcast_ref(), &mut tab);
        assert!(!tab.is_empty());
        assert!(
            tab.iter()
                .all(|widget| !widget.is_ancestor(&selector.root) && *widget != selector.dropdown),
            "no selector widget is reachable with Tab"
        );
        let mut found = Vec::new();
        let header = pair
            .registry
            .menu()
            .button()
            .ancestor(GtkBox::static_type())
            .and_then(|title_row| title_row.parent())
            .expect("the header");
        texts(&header, &mut found);
        // The device row is in the sidebar; no visible header text says it.
        fn visible_texts(widget: &gtk::Widget, found: &mut Vec<String>) {
            if !widget.is_visible() {
                return;
            }
            if let Some(label) = widget.downcast_ref::<Label>() {
                found.push(label.text().to_string());
            }
            let mut child = widget.first_child();
            while let Some(current) = child {
                visible_texts(&current, found);
                child = current.next_sibling();
            }
        }
        let mut visible = Vec::new();
        visible_texts(&header, &mut visible);
        assert!(visible
            .iter()
            .all(|text| text != "Current" && !text.contains("Preview")));
        assert!(found.iter().all(|text| !text.contains("Preview")));
    });
}

#[test]
fn a_hidden_selector_adds_no_pixel_to_the_real_window_with_one_model_or_none() {
    run_gtk_test(|| {
        for model in [&PLUS, &PLUS_XL] {
            for (connected, dark) in [(false, false), (true, false), (false, true), (true, true)] {
                selector_adds_no_pixels(model, connected, dark);
            }
        }
    });
}

#[test]
fn the_header_and_device_row_with_two_models_fit_at_the_smallest_window_in_both_themes() {
    run_gtk_test(|| {
        let Some(pair) = start_pair("selector-render") else {
            return;
        };
        let (_plus, _xl) = pair.plug_both();
        let directory = std::env::var_os("STREAMDECK_QA_DIR");
        let sizes = [(DEFAULT_WIDTH, DEFAULT_HEIGHT), (1, 1)];
        for (dark, (width, height)) in [false, true]
            .into_iter()
            .flat_map(|dark| sizes.map(|size| (dark, size)))
        {
            let _look = ExplicitLook::apply_with(dark);
            pair.window.set_default_size(width, height);
            for _ in 0..30 {
                wait_for_frame(&pair.window);
            }
            let at = format!(
                "{}x{} dark {dark}",
                pair.window.width(),
                pair.window.height()
            );
            let content = pair.window.child().unwrap();
            let within = |widget: &gtk::Widget, whole: &gtk::Widget| {
                assert!(widget.is_mapped(), "mapped at {at}");
                let (part, all) = (
                    widget.compute_bounds(&content).unwrap(),
                    whole.compute_bounds(&content).unwrap(),
                );
                assert!(
                    part.width() > 0.0
                        && part.x() >= all.x() - 0.5
                        && part.x() + part.width() <= all.x() + all.width() + 0.5,
                    "{part:?} inside {all:?} at {at}"
                );
                part
            };
            let selector = pair.registry.selector();
            let row: gtk::Widget = selector.root.clone().upcast();
            let footer = row.parent().unwrap();
            within(&row, &footer);
            let dropdown = within(selector.dropdown.upcast_ref(), &row);
            let caption = selector
                .root
                .first_child()
                .and_then(|icon| icon.next_sibling())
                .unwrap();
            let caption = within(&caption, &row);
            assert!(
                caption.x() + caption.width() <= dropdown.x() + 0.5,
                "at {at}"
            );
            // The chosen model's name stands whole in the drop-down's button.
            let shown = super::preview_model_tests::descendants_of::<Label>(
                selector.dropdown.first_child().unwrap().upcast_ref(),
            )
            .into_iter()
            .find(|label| label.is_mapped())
            .expect("the chosen model's name");
            assert_eq!(shown.text(), "Stream Deck +");
            assert!(!shown.layout().is_ellipsized(), "the name at {at}");
            let status = header_label(&pair.window, "status");
            within(status.upcast_ref(), &content);
            assert!(!status.layout().is_ellipsized(), "status at {at}");
            let menu = pair.registry.menu().button();
            within(menu.upcast_ref(), &content);
            if let Some(directory) = &directory {
                let texture = rendered_texture(&pair.window, &content);
                let _ = texture.save_to_png(std::path::Path::new(directory).join(format!(
                    "header-two-models-{}-{width}.png",
                    if dark { "dark" } else { "light" }
                )));
            }
            // The connection's sentence opens from the badge, whole.
            let badge = status
                .ancestor(Button::static_type())
                .and_downcast::<Button>()
                .expect("the badge is a button");
            badge.emit_clicked();
            wait_for_frame(&pair.window);
            let detail = header_label(&pair.window, "connection-detail");
            assert!(
                detail.is_mapped() && !detail.layout().is_ellipsized(),
                "at {at}"
            );
            assert_eq!(
                detail.text(),
                format!("Stream Deck + and Stream Deck + XL {STATUS_SUFFIX}")
            );
            detail
                .ancestor(gtk::Popover::static_type())
                .and_downcast::<gtk::Popover>()
                .expect("in the popover")
                .popdown();
        }
    });
}

// ---- Visibility, sequences and isolation ----

fn flip_counter(pair: &Pair) -> Rc<Cell<u32>> {
    let flips = Rc::new(Cell::new(0));
    let counter = flips.clone();
    pair.registry
        .selector()
        .dropdown
        .connect_visible_notify(move |_| counter.set(counter.get() + 1));
    flips
}

#[test]
fn the_selector_never_flashes_for_one_model_and_toggles_once_per_second_model_plug() {
    run_gtk_test(|| {
        let Some(pair) = start_pair("selector-flips") else {
            return;
        };
        let flips = flip_counter(&pair);
        let hidden = |pair: &Pair| {
            !selector_visible(pair) && !pair.registry.selector().dropdown.is_focusable()
        };
        assert!(hidden(&pair));
        for (model, first, second) in [(&PLUS, PLUS_PATH, XL_PATH), (&PLUS_XL, XL_PATH, PLUS_PATH)]
        {
            pair.bus.plug(first, &SimDevice::new(model));
            pair.wait_devices(1);
            pair.bus.plug(second, &SimDevice::new(model));
            pair.wait_devices(2);
            pair.settle();
            assert!(hidden(&pair), "{} twice", model.name);
            pair.bus.unplug(second);
            pair.bus.unplug(first);
            pair.wait_devices(0);
        }
        assert_eq!(flips.get(), 0, "same-model plugs never show the selector");
        pair.bus.plug(XL_PATH, &SimDevice::new(&PLUS_XL));
        pair.wait_devices(1);
        for cycle in 0..10 {
            pair.bus.plug(PLUS_PATH, &SimDevice::new(&PLUS));
            pair.wait_devices(2);
            pair.settle();
            assert!(selector_visible(&pair), "cycle {cycle}");
            assert!(pair.registry.selector().dropdown.is_focusable());
            assert_eq!(entries(&pair), ["Stream Deck +", "Stream Deck + XL"]);
            pair.bus.unplug(PLUS_PATH);
            pair.wait_devices(1);
            pair.settle();
            assert!(hidden(&pair), "cycle {cycle}");
        }
        assert_eq!(flips.get(), 20);
        // A duplicate while both models are connected adds no entry.
        pair.bus.plug(PLUS_PATH, &SimDevice::new(&PLUS));
        pair.bus.plug("/dev/hidraw3", &SimDevice::new(&PLUS));
        pair.wait_devices(3);
        pair.settle();
        assert!(selector_visible(&pair));
        assert_eq!(entries(&pair), ["Stream Deck +", "Stream Deck + XL"]);
    });
}

#[test]
fn random_plug_unplug_and_pick_sequences_follow_an_independent_model() {
    run_gtk_test(|| {
        let Some(pair) = start_pair("selector-random") else {
            return;
        };
        let paths = [PLUS_PATH, XL_PATH, "/dev/hidraw3", "/dev/hidraw4"];
        let mut devices: Vec<(&str, &'static DeviceModel)> = Vec::new();
        let (mut shown, mut last, mut chose) = (P, P, false);
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut random = move |below: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % below
        };
        let connected = |devices: &[(&str, &'static DeviceModel)]| -> Vec<&'static DeviceModel> {
            DeviceModel::supported()
                .filter(|model| devices.iter().any(|(_, known)| known == model))
                .collect()
        };
        for step in 0..160 {
            let mut unplugged = false;
            match random(3) {
                0 if devices.len() < paths.len() => {
                    let path = *paths
                        .iter()
                        .find(|path| devices.iter().all(|(used, _)| used != *path))
                        .unwrap();
                    let model = if random(2) == 0 { P } else { X };
                    pair.bus.plug(path, &SimDevice::new(model));
                    devices.push((path, model));
                    pair.wait_devices(devices.len());
                }
                1 if !devices.is_empty() => {
                    let (path, _) = devices.remove(random(devices.len() as u64) as usize);
                    pair.bus.unplug(path);
                    unplugged = true;
                    pair.wait_devices(devices.len());
                }
                2 if connected(&devices).len() >= 2 => {
                    let model = if random(2) == 0 { P } else { X };
                    select(&pair, model);
                    if model != shown {
                        (chose, last, shown) = (true, model, model);
                    }
                    pair.settle();
                    assert_eq!(pair.registry.model().id, shown.id, "step {step} pick");
                    continue;
                }
                _ => continue,
            }
            let now = connected(&devices);
            if !now.contains(&shown) {
                chose = false;
            }
            let target = if now.is_empty() || (chose && now.contains(&shown)) {
                shown
            } else if now.contains(&last) {
                last
            } else {
                now[0]
            };
            if target != shown {
                if unplugged {
                    last = target;
                }
                shown = target;
            }
            pair.settle();
            assert_eq!(
                pair.registry.model().id,
                shown.id,
                "step {step} {devices:?}"
            );
            assert_eq!(selector_visible(&pair), now.len() >= 2, "step {step}");
            assert_eq!(
                entries(&pair),
                now.iter().map(|model| model.name).collect::<Vec<_>>(),
                "step {step}"
            );
            if !now.is_empty() && pair.roots.preference.exists() {
                assert!(remembered(&pair).contains(shown.id), "step {step}");
            }
        }
    });
}

#[test]
fn a_malformed_device_json_is_kept_byte_identical_even_after_a_pick() {
    run_gtk_test(|| {
        let Some(pair) = start_pair_with("selector-badpref", |roots| {
            std::fs::create_dir_all(roots.preference.parent().unwrap()).unwrap();
            std::fs::write(&roots.preference, b"{not json").unwrap();
        }) else {
            return;
        };
        assert_eq!(pair.registry.model().id, "plus");
        let (_plus, _xl) = pair.plug_both();
        select(&pair, &PLUS_XL);
        pair.settle();
        assert_eq!(pair.registry.model().id, "plus-xl");
        assert_eq!(std::fs::read(&pair.roots.preference).unwrap(), b"{not json");
    });
}

#[test]
fn switching_back_and_forth_leaves_every_root_byte_identical_and_asks_nothing() {
    run_gtk_test(|| {
        let Some(pair) = start_pair("selector-roots") else {
            return;
        };
        let (_plus, _xl) = pair.plug_both();
        pair.settle();
        let plus = pair.runtime(&PLUS);
        let ui = plus.binding_ui();
        // Unfinished, so not saved: a command with no text yet.
        ui.text_entry.set_text("");
        ui.action_picker.set_selected(1);
        assert!(ui.is_dirty());
        let (plus_root, xl_root) = (pair.roots.data_dir.clone(), pair.roots.root_for(&PLUS_XL));
        let (plus_before, xl_before) = (tree(&plus_root), tree(&xl_root));
        for model in [&PLUS_XL, &PLUS] {
            select(&pair, model);
            pair.settle();
            assert!(plus.binding_ui().is_dirty(), "the + keeps its draft");
            assert!(gtk::Window::list_toplevels()
                .iter()
                .filter_map(|window| window.clone().downcast::<gtk::MessageDialog>().ok())
                .all(|dialog| !dialog.is_visible()));
        }
        assert_eq!(tree(&plus_root), plus_before);
        assert_eq!(tree(&xl_root), xl_before);
    });
}

#[test]
fn the_rail_badge_mirrors_the_connection_label() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        let source = Label::new(None);
        source.add_css_class("status");
        let badge = ui::mirror_badge(&source);
        // The mirror starts as the label is and follows every later change.
        source.set_text("Not connected");
        source.add_css_class("status-idle");
        source.set_tooltip_text(Some("Plug a Stream Deck in"));
        assert_eq!(badge.text(), "Not connected");
        assert_eq!(
            badge.tooltip_text().as_deref(),
            Some("Plug a Stream Deck in")
        );
        assert!(badge.has_css_class("status") && badge.has_css_class("status-idle"));
        assert!(badge.has_css_class("rail-badge"));
        // A tone change replaces the old one.
        source.remove_css_class("status-idle");
        source.add_css_class("status-online");
        source.set_text("Connected");
        assert!(badge.has_css_class("status-online") && !badge.has_css_class("status-idle"));
        source.set_text("Stream Deck + connected");
        assert_eq!(badge.text(), "Stream Deck + connected");
    });
}

fn descendants_with_class(widget: &gtk::Widget, class: &str, found: &mut Vec<gtk::Widget>) {
    if widget.has_css_class(class) {
        found.push(widget.clone());
    }
    let mut child = widget.first_child();
    while let Some(current) = child {
        descendants_with_class(&current, class, found);
        child = current.next_sibling();
    }
}

#[test]
fn confirm_dialogs_read_left_aligned_and_their_cancel_button_shows_an_escape_hint() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        let dialog = gtk::MessageDialog::builder()
            .message_type(gtk::MessageType::Question)
            .text("Delete \"Studio\"?")
            .secondary_text("Its pages and bindings go with it.")
            .build();
        ui::style_confirm_dialog(&dialog);
        let cancel = dialog.add_button("Keep", gtk::ResponseType::Cancel);
        ui::add_key_hint(&cancel, "Esc");
        let destroy = dialog.add_button("Delete", gtk::ResponseType::Accept);
        assert!(dialog.has_css_class("confirm-dialog"));
        // The title and the explanation start at the left edge, as a dialog reads.
        let mut labels = Vec::new();
        let mut child = dialog.message_area().first_child();
        while let Some(widget) = child {
            if let Some(label) = widget.downcast_ref::<Label>() {
                assert_eq!(label.justify(), gtk::Justification::Left);
                assert_eq!(label.xalign(), 0.0);
                labels.push(label.text().to_string());
            }
            child = widget.next_sibling();
        }
        assert_eq!(
            labels,
            ["Delete \"Studio\"?", "Its pages and bindings go with it."]
        );
        // Only the cancel button has the hint, and its accessible name stays "Keep".
        let mut hints = Vec::new();
        descendants_with_class(dialog.upcast_ref(), "key-hint", &mut hints);
        assert_eq!(hints.len(), 1);
        assert_eq!(hints[0].downcast_ref::<Label>().unwrap().text(), "Esc");
        assert!(cancel.is_ancestor(dialog.upcast_ref::<gtk::Widget>()));
        assert!(hints[0].is_ancestor(&cancel));
        assert!(!hints[0].is_ancestor(&destroy));
        assert_eq!(
            cancel.downcast_ref::<Button>().unwrap().label().as_deref(),
            None,
            "the caption moved into the button's content"
        );
        let mut captions = Vec::new();
        // The button holds one box with the caption and the hint.
        let mut inside = cancel
            .first_child()
            .and_then(|content| content.first_child());
        while let Some(widget) = inside {
            captions.push(widget.downcast_ref::<Label>().map(|l| l.text().to_string()));
            inside = widget.next_sibling();
        }
        assert_eq!(
            captions,
            [Some("Keep".to_string()), Some("Esc".to_string())]
        );
    });
}

#[test]
fn an_action_toast_stays_ten_seconds_and_then_releases_its_action() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        let toast = ui::Toast::new();
        let runs = Rc::new(Cell::new(0));
        let counter = runs.clone();
        let held = Rc::new(());
        let released = Rc::downgrade(&held);
        let shown = std::time::Instant::now();
        toast.show_with_action(
            "Control configuration removed.",
            "Undo",
            Rc::new(move || {
                let _held = &held;
                counter.set(counter.get() + 1);
            }),
        );
        let lifetime = ui::time_until_closed(&toast, shown, Duration::from_secs(15))
            .expect("the action toast closes by itself");
        assert!(lifetime >= Duration::from_secs(10), "{lifetime:?}");
        assert!(
            released.upgrade().is_none(),
            "an expired action is released, with what it holds"
        );
        toast.action.emit_clicked();
        assert_eq!(runs.get(), 0, "an expired action never runs");
    });
}

#[test]
fn dismissing_or_unrealizing_an_action_toast_releases_its_action() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        let runs = Rc::new(Cell::new(0));
        let offer = |toast: &ui::Toast| {
            let counter = runs.clone();
            let held = Rc::new(());
            let released = Rc::downgrade(&held);
            toast.show_with_action(
                "Control configuration removed.",
                "Undo",
                Rc::new(move || {
                    let _held = &held;
                    counter.set(counter.get() + 1);
                }),
            );
            released
        };
        // Dismissed: the action goes with its message.
        let toast = ui::Toast::new();
        let released = offer(&toast);
        toast.dismiss.emit_clicked();
        assert!(!toast.root.reveals_child());
        assert!(
            released.upgrade().is_none(),
            "a dismissed action is released"
        );
        toast.action.emit_clicked();
        assert_eq!(runs.get(), 0);
        // Unrealized with its window: its timer stops, so its action and message go too.
        let window = gtk::Window::new();
        let toast = ui::Toast::new();
        window.set_child(Some(&toast.wrap(&Label::new(Some("Body")))));
        window.present();
        wait_for_frame(&window);
        assert!(toast.root.is_realized());
        let released = offer(&toast);
        window.destroy();
        assert!(!toast.root.is_realized());
        assert!(!toast.root.reveals_child());
        assert!(
            released.upgrade().is_none(),
            "an unrealized action is released"
        );
        toast.action.emit_clicked();
        assert_eq!(runs.get(), 0);
    });
}

#[test]
fn a_toast_can_carry_one_action_that_runs_once_and_closes_it() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        let toast = ui::Toast::new();
        assert!(!toast.action.is_visible(), "a plain toast has no action");
        let runs = Rc::new(Cell::new(0));
        let counter = runs.clone();
        toast.show_with_action(
            "Binding removed.",
            "Undo",
            Rc::new(move || counter.set(counter.get() + 1)),
        );
        assert!(toast.action.is_visible());
        assert_eq!(toast.action.label().as_deref(), Some("Undo"));
        assert_eq!(toast.label.text(), "Binding removed.");
        assert!(toast.root.reveals_child());
        toast.action.emit_clicked();
        assert_eq!(runs.get(), 1);
        assert!(
            !toast.root.reveals_child(),
            "using the action closes the toast"
        );
        // A second click or a later plain message never runs the old action again.
        toast.show("Saved.", false);
        assert!(!toast.action.is_visible());
        toast.action.emit_clicked();
        assert_eq!(runs.get(), 1);
        // A new action replaces the previous one.
        let counter = runs.clone();
        toast.show_with_action(
            "Page removed.",
            "Undo",
            Rc::new(move || counter.set(counter.get() + 10)),
        );
        toast.action.emit_clicked();
        assert_eq!(runs.get(), 11);
    });
}

#[test]
fn every_feedback_message_reads_as_a_banner_except_inside_a_toast() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        let window = ApplicationWindow::builder()
            .default_width(400)
            .default_height(400)
            .build();
        install_style(&window);
        let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let plain = Label::new(Some("Plain"));
        let error = Label::new(Some("Error"));
        let warning = Label::new(Some("Warning"));
        let success = Label::new(Some("Success"));
        error.add_css_class("feedback-error");
        warning.add_css_class("feedback-warning");
        success.add_css_class("feedback-success");
        let toast_message = Label::new(Some("In a toast"));
        toast_message.add_css_class("feedback-error");
        let toast = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        toast.add_css_class("toast");
        toast.append(&toast_message);
        let toast_plain = Label::new(Some("In a toast"));
        toast.append(&toast_plain);
        for widget in [&plain, &error, &warning, &success] {
            column.append(widget);
        }
        column.append(&toast);
        window.set_child(Some(&column));
        window.present();
        wait_for_frame(&window);
        // The padding is part of the measured size, not of the allocated content height.
        let tall = |label: &Label| label.measure(gtk::Orientation::Vertical, -1).0;
        // A banner adds 6px above and below its text, in any tone.
        for banner in [&error, &warning, &success] {
            assert_eq!(tall(banner), tall(&plain) + 12, "{}", banner.text());
        }
        // Inside the toast pill the message keeps the pill's own spacing.
        assert_eq!(tall(&toast_message), tall(&toast_plain));
        window.close();
    });
}

#[test]
fn the_configuration_menu_lists_left_aligned_borderless_rows() {
    run_gtk_test(|| {
        if !init_gtk_for_test() {
            return;
        }
        let window = ApplicationWindow::builder().default_width(400).build();
        install_style(&window);
        let menu = crate::configuration_menu::ConfigurationMenu::new(
            &window,
            &gtk::Box::new(gtk::Orientation::Vertical, 0),
        );
        window.set_child(Some(menu.button()));
        window.present();
        wait_for_frame(&window);
        let popover = menu.button().popover().expect("menu popover");
        let mut rows = Vec::new();
        let mut stack = vec![popover.upcast::<gtk::Widget>()];
        while let Some(widget) = stack.pop() {
            if widget.has_css_class("overlay-row") {
                rows.push(widget.clone());
            }
            let mut child = widget.first_child();
            while let Some(current) = child {
                stack.push(current.clone());
                child = current.next_sibling();
            }
        }
        let caption =
            |row: &gtk::Widget| super::preview_model_tests::descendants_of::<Label>(row).remove(0);
        let mut captions: Vec<String> = rows
            .iter()
            .map(|row| caption(row).text().to_string())
            .collect();
        captions.sort();
        assert_eq!(
            captions,
            [
                "Export configuration\u{2026}",
                "Help",
                "Import configuration\u{2026}",
                "Updates"
            ]
        );
        for row in &rows {
            let borderless = !row.downcast_ref::<Button>().expect("a button").has_frame();
            assert!(borderless, "borderless rows");
            assert_eq!(caption(row).xalign(), 0.0, "rows start at the left");
        }
        window.destroy();
    });
}
