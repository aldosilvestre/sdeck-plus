//! Layout findings of the design audit, checked in a real render: the editor form keeps its
//! dropdowns clear of the overlay scrollbar, and the shell spans the window.
use super::preview_model_tests::model_fixture;
use super::*;
use sdeck_plus::device_model::PLUS;

fn descendants(root: &gtk::Widget, found: &mut Vec<gtk::Widget>) {
    let mut child = root.first_child();
    while let Some(widget) = child {
        found.push(widget.clone());
        descendants(&widget, found);
        child = widget.next_sibling();
    }
}

/// The documentation screenshot `touch-strip.png`: the touch strip selected, Swipe left bound to
/// More actions > Organization > Next page, with the panel scrolled to its top and the step with
/// the strip's pictures, touch pages and sections open.
#[test]
fn touch_strip_dropdowns_stay_clear_of_the_form_scrollbar() {
    run_gtk_test(|| {
        let Some(f) = model_fixture("audit-strip", &PLUS, |store, images| {
            let organization = sdeck_plus::organization::Organization::in_memory(store);
            store
                .initialize_touchscreens(&organization, images)
                .unwrap();
            store.create_touchscreen_page("Base").unwrap();
        }) else {
            return;
        };
        f.widgets
            .preview
            .control(sdeck_plus::preview_layout::ControlRef::Strip)
            .expect("the strip")
            .downcast::<Button>()
            .unwrap()
            .emit_clicked();
        f.widgets.binding_ui.event_picker.set_selected(3);
        f.widgets.binding_ui.action_picker.set_selected(5);
        super::studio_sidebar_tests::open_step_in(f.widgets.root.upcast_ref(), "How it looks");
        wait_for_frame(&f.window);
        let scroll = descendant_with_class(f.widgets.root.upcast_ref(), "step-scroll")
            .unwrap()
            .downcast::<gtk::ScrolledWindow>()
            .unwrap();
        scroll.vadjustment().set_value(0.0);
        wait_for_frame(&f.window);
        let mut all = Vec::new();
        descendants(scroll.upcast_ref(), &mut all);
        let bar = all
            .iter()
            .find(|w| {
                w.downcast_ref::<gtk::Scrollbar>()
                    .is_some_and(|s| s.orientation() == gtk::Orientation::Vertical)
            })
            .cloned()
            .expect("the form's vertical scrollbar");
        // The overlay scrollbar is hidden until the form overflows or the pointer moves, so the
        // dropdowns must stay clear of the strip it would occupy, whether it shows or not.
        let (_, bar_width, _, _) = bar.measure(gtk::Orientation::Horizontal, -1);
        assert!(bar_width > 0, "the scrollbar has a natural width");
        let bar_left = (scroll.width() - bar_width) as f32;
        let dropdowns: Vec<_> = all
            .iter()
            .filter(|w| w.is::<gtk::DropDown>() && w.is_mapped())
            .collect();
        assert!(
            dropdowns.len() >= 2,
            "the artwork target and touch page drop-downs: {}",
            dropdowns.len()
        );
        for dropdown in dropdowns {
            let bounds = dropdown.compute_bounds(&scroll).unwrap();
            let right = bounds.x() + bounds.width();
            eprintln!("dropdown right {right} scrollbar left {bar_left}");
            assert!(
                right <= bar_left,
                "a dropdown reaches the scrollbar: right edge {right}, scrollbar left {bar_left}"
            );
        }
    });
}

#[test]
fn the_studio_shell_meets_the_window_edges() {
    run_gtk_test(|| {
        let Some(f) = model_fixture("audit-shell", &PLUS, |_, _| {}) else {
            return;
        };
        wait_for_frame(&f.window);
        let root: gtk::Widget = f.widgets.root.clone().upcast();
        let shell = descendant_with_class(&root, "app-shell").expect("the app shell");
        let bounds = shell.compute_bounds(&root).unwrap();
        assert_eq!((bounds.x(), bounds.y()), (0.0, 0.0));
        assert_eq!(
            (bounds.width(), bounds.height()),
            (root.width() as f32, root.height() as f32)
        );
        let header = shell.first_child().unwrap().compute_bounds(&root).unwrap();
        assert_eq!(
            (header.x(), header.y(), header.width()),
            (0.0, 0.0, bounds.width())
        );
    });
}
