//! A container whose horizontal size request ignores the height it is given.
//!
//! A column of wrapping labels and lists reports a wider minimum when it is measured for a
//! short height (it would have to grow wider to fit). A horizontal box measures its children
//! for the height it allocates, so such a column could take one of two stable widths. This
//! wrapper always answers the horizontal request for an unconstrained height; the vertical
//! request still follows the width it is given.
//!
//! [`StableWidth::fixed`] also ignores what its child would like to be: it asks for exactly
//! its width, both as minimum and as natural width, so a box shares no spare room with it and
//! a wider form, label or list never widens it (L-inspector-width). Its content wraps,
//! ellipsizes or scrolls vertically inside that width; only a child whose minimum is wider
//! still gets its minimum, so nothing is ever cut.
use gtk::{glib, prelude::*, subclass::prelude::*};

mod imp {
    use super::*;
    use std::cell::{Cell, RefCell};

    #[derive(Default)]
    pub struct StableWidth {
        pub(super) child: RefCell<Option<gtk::Widget>>,
        /// The width asked for whatever the child's natural width; 0 follows the child.
        pub(super) fixed: Cell<i32>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for StableWidth {
        const NAME: &'static str = "SdeckStableWidth";
        type Type = super::StableWidth;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for StableWidth {
        fn dispose(&self) {
            if let Some(child) = self.child.take() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for StableWidth {
        fn request_mode(&self) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            let Some(child) = self.child.borrow().clone() else {
                return (0, 0, -1, -1);
            };
            if orientation == gtk::Orientation::Horizontal {
                let (minimum, natural, _, _) = child.measure(orientation, -1);
                let fixed = self.fixed.get();
                if fixed > 0 {
                    let width = fixed.max(minimum);
                    return (width, width, -1, -1);
                }
                return (minimum, natural, -1, -1);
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
    pub struct StableWidth(ObjectSubclass<imp::StableWidth>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl StableWidth {
    pub(crate) fn new(child: &impl IsA<gtk::Widget>) -> Self {
        let wrapper: Self = glib::Object::new();
        child.set_parent(&wrapper);
        wrapper.imp().child.replace(Some(child.clone().upcast()));
        wrapper
    }

    /// Asks for `width` whatever its child's natural width (see the module documentation).
    pub(crate) fn fixed(child: &impl IsA<gtk::Widget>, width: i32) -> Self {
        let wrapper = Self::new(child);
        wrapper.imp().fixed.set(width.max(1));
        wrapper
    }
}
