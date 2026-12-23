//! The footer's buttons: one line, at its end as in the artboard, going onto further lines when
//! they do not fit the panel (longer captions, icons, a narrow window). A `FlowBox` cannot do
//! this: it spreads its columns over the whole width.
use gtk::{glib, prelude::*, subclass::prelude::*};

/// The gap between buttons, and between lines.
const SPACING: i32 = 4;

/// One line of children with the width each gets.
struct Line {
    items: Vec<(gtk::Widget, i32)>,
    width: i32,
    height: i32,
}

fn children(row: &impl IsA<gtk::Widget>) -> impl Iterator<Item = gtk::Widget> {
    std::iter::successors(row.as_ref().first_child(), |child| child.next_sibling())
        .filter(|child| child.should_layout())
}

/// The shown children of `row`, broken into lines no wider than `available` (a child wider than
/// that has a line of its own).
fn lines(row: &impl IsA<gtk::Widget>, available: i32) -> Vec<Line> {
    let mut lines: Vec<Line> = Vec::new();
    for child in children(row) {
        let (minimum, natural, _, _) = child.measure(gtk::Orientation::Horizontal, -1);
        let width = natural.min(available).max(minimum);
        let (_, height, _, _) = child.measure(gtk::Orientation::Vertical, width);
        match lines.last_mut() {
            Some(line) if line.width.saturating_add(SPACING + width) <= available => {
                line.items.push((child, width));
                line.width += SPACING + width;
                line.height = line.height.max(height);
            }
            _ => lines.push(Line {
                items: vec![(child, width)],
                width,
                height,
            }),
        }
    }
    lines
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct EndRow;

    #[glib::object_subclass]
    impl ObjectSubclass for EndRow {
        const NAME: &'static str = "SdeckStepFooterRow";
        type Type = super::EndRow;
        type ParentType = gtk::Widget;

        fn class_init(class: &mut Self::Class) {
            class.set_accessible_role(gtk::AccessibleRole::Toolbar);
        }
    }

    impl ObjectImpl for EndRow {
        fn dispose(&self) {
            while let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for EndRow {
        fn request_mode(&self) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            let row = self.obj();
            if orientation == gtk::Orientation::Horizontal {
                // As narrow as the widest button, as wide as all of them on one line.
                let (mut minimum, mut natural, mut count) = (0, 0, 0);
                for child in children(&*row) {
                    let (child_minimum, child_natural, _, _) = child.measure(orientation, -1);
                    minimum = minimum.max(child_minimum);
                    natural += child_natural;
                    count += 1;
                }
                let natural = natural + SPACING * (count - 1).max(0);
                return (minimum, natural.max(minimum), -1, -1);
            }
            let available = if for_size < 0 { i32::MAX } else { for_size };
            let lines = lines(&*row, available);
            let gaps = SPACING * (lines.len() as i32 - 1).max(0);
            let height = lines.iter().map(|line| line.height).sum::<i32>() + gaps;
            (height, height, -1, -1)
        }

        fn size_allocate(&self, width: i32, _height: i32, _baseline: i32) {
            let mut y = 0;
            for line in lines(&*self.obj(), width) {
                let mut x = width - line.width;
                for (child, child_width) in line.items {
                    child.size_allocate(&gtk::Allocation::new(x, y, child_width, line.height), -1);
                    x += child_width + SPACING;
                }
                y += line.height + SPACING;
            }
        }
    }
}

glib::wrapper! {
    /// A row of buttons; see the module documentation.
    pub struct EndRow(ObjectSubclass<imp::EndRow>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl EndRow {
    pub(super) fn new() -> Self {
        glib::Object::new()
    }

    pub(super) fn append(&self, child: &impl IsA<gtk::Widget>) {
        child.insert_before(self, None::<&gtk::Widget>);
    }
}
