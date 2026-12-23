//! A container that asks for a width between two bounds, whatever its child would like.
//!
//! The step panel wants 340 px (the artboard's column) when the window has the room and 318 px
//! when it does not, so the deck keeps its share at the smallest window. A plain size request
//! fixes only the minimum, and `StableWidth::fixed` fixes both to one value; this one reports
//! the minimum as its minimum and the maximum as its natural width. A child whose own minimum is
//! wider still gets its minimum, so nothing is ever cut.
use gtk::{glib, prelude::*, subclass::prelude::*};

mod imp {
    use super::*;
    use std::cell::{Cell, RefCell};

    #[derive(Default)]
    pub struct WidthRange {
        pub(super) child: RefCell<Option<gtk::Widget>>,
        pub(super) minimum: Cell<i32>,
        pub(super) natural: Cell<i32>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for WidthRange {
        const NAME: &'static str = "SdeckStepPanelFrame";
        type Type = super::WidthRange;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for WidthRange {
        fn dispose(&self) {
            if let Some(child) = self.child.take() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for WidthRange {
        fn request_mode(&self) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            let Some(child) = self.child.borrow().clone() else {
                return (0, 0, -1, -1);
            };
            if orientation == gtk::Orientation::Horizontal {
                let (child_minimum, _, _, _) = child.measure(orientation, -1);
                let minimum = self.minimum.get().max(child_minimum);
                return (minimum, self.natural.get().max(minimum), -1, -1);
            }
            let (minimum, natural, _, _) = child.measure(orientation, for_size);
            (minimum, natural, -1, -1)
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            if let Some(child) = self.child.borrow().as_ref() {
                child.allocate(width, height, baseline, None);
            }
        }
    }
}

glib::wrapper! {
    /// Passes its allocation to its child; see the module documentation.
    pub struct WidthRange(ObjectSubclass<imp::WidthRange>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl WidthRange {
    /// Wraps `child`, asking for `minimum` to `natural` pixels of width.
    pub(super) fn new(child: &impl IsA<gtk::Widget>, minimum: i32, natural: i32) -> Self {
        let wrapper: Self = glib::Object::new();
        child.set_parent(&wrapper);
        let imp = wrapper.imp();
        imp.child.replace(Some(child.clone().upcast()));
        imp.minimum.set(minimum.max(1));
        imp.natural.set(natural.max(minimum).max(1));
        // A side panel never takes spare width: the deck does.
        wrapper.set_hexpand(false);
        wrapper
    }
}
