//! Proportional presentation scaling for fixed-geometry content.
//!
//! The child keeps its own coordinates and natural size; this container only
//! applies a uniform scale transform, between a minimum and a maximum scale, so
//! the hardware preview uses spare room and gives way when room is short. GTK
//! applies the same transform to rendering and pointer picking.
use gtk::{glib, graphene, gsk, prelude::*, subclass::prelude::*};

mod imp {
    use super::*;
    use std::cell::{Cell, RefCell};

    pub struct ScaledBin {
        pub(super) child: RefCell<Option<gtk::Widget>>,
        pub(super) min_scale: Cell<f64>,
        pub(super) max_scale: Cell<f64>,
        pub(super) scale: Cell<f64>,
    }

    impl Default for ScaledBin {
        fn default() -> Self {
            Self {
                child: RefCell::new(None),
                min_scale: Cell::new(1.0),
                max_scale: Cell::new(1.0),
                scale: Cell::new(1.0),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ScaledBin {
        const NAME: &'static str = "SdeckScaledBin";
        type Type = super::ScaledBin;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for ScaledBin {
        fn dispose(&self) {
            if let Some(child) = self.child.take() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for ScaledBin {
        fn request_mode(&self) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            let Some(child) = self.child.borrow().clone() else {
                return (0, 0, -1, -1);
            };
            let (width, height) = natural_size(&child);
            let (min_scale, max_scale) = (self.min_scale.get(), self.max_scale.get());
            match orientation {
                // The minimum is the content at its smallest scale, so the panels
                // beside it keep their room. The natural width stays unscaled:
                // FlowBox decides wrapping from natural widths, and spare width
                // arrives through hexpand.
                gtk::Orientation::Horizontal => (scaled_up(width, min_scale), width, -1, -1),
                _ => {
                    // The minimum does not depend on the width, so a wide but
                    // short window still fits: the scale then follows the height.
                    let natural = if for_size > 0 && width > 0 {
                        let scale =
                            (f64::from(for_size) / f64::from(width)).clamp(min_scale, max_scale);
                        scaled(height, scale)
                    } else {
                        height
                    };
                    let minimum = scaled_up(height, min_scale);
                    (minimum, natural.max(minimum), -1, -1)
                }
            }
        }

        fn size_allocate(&self, width: i32, height: i32, _baseline: i32) {
            let Some(child) = self.child.borrow().clone() else {
                return;
            };
            let (natural_width, natural_height) = natural_size(&child);
            if natural_width <= 0 || natural_height <= 0 {
                return;
            }
            let scale = (f64::from(width) / f64::from(natural_width))
                .min(f64::from(height) / f64::from(natural_height))
                .clamp(self.min_scale.get(), self.max_scale.get());
            self.scale.set(scale);
            // Center horizontally, keep the top edge aligned with neighbours.
            let offset = (f64::from(width) - f64::from(natural_width) * scale).max(0.0) / 2.0;
            let transform = gsk::Transform::new()
                .translate(&graphene::Point::new(offset.round() as f32, 0.0))
                .scale(scale as f32, scale as f32);
            child.allocate(natural_width, natural_height, -1, Some(transform));
        }
    }

    fn natural_size(child: &gtk::Widget) -> (i32, i32) {
        let width = child.measure(gtk::Orientation::Horizontal, -1).1;
        let height = child.measure(gtk::Orientation::Vertical, width).1;
        (width, height)
    }

    fn scaled(value: i32, scale: f64) -> i32 {
        (f64::from(value) * scale).floor() as i32
    }

    /// Room for `value` at `scale`, rounded up so the scaled content always fits.
    fn scaled_up(value: i32, scale: f64) -> i32 {
        (f64::from(value) * scale).ceil() as i32
    }
}

glib::wrapper! {
    /// Uniformly scales one child between `min_scale` and `max_scale`,
    /// preserving the child's internal geometry.
    pub struct ScaledBin(ObjectSubclass<imp::ScaledBin>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl ScaledBin {
    /// `min_scale` is at most 1 (the content may shrink to it); `max_scale` at least 1.
    pub(crate) fn new(child: &impl IsA<gtk::Widget>, min_scale: f64, max_scale: f64) -> Self {
        let bin: Self = glib::Object::new();
        let imp = bin.imp();
        imp.min_scale.set(min_scale.clamp(0.1, 1.0));
        imp.max_scale.set(max_scale.max(1.0));
        child.set_parent(&bin);
        imp.child.replace(Some(child.clone().upcast()));
        bin
    }

    /// The scale applied at the last allocation (1.0 before allocation).
    #[cfg(test)]
    pub(crate) fn scale(&self) -> f64 {
        self.imp().scale.get()
    }
}
