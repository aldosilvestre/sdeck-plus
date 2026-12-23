//! The page header of the guided workspace: previous, next and parent, the path to the shown page
//! ("Base / Audio mix / Mixer") and "Page N of M".
//!
//! The ancestors are buttons. When the path is too long for the line, the steps in the middle
//! move into a "…" menu, the ones farthest from the page first, so the profile and the current
//! page stay; if their names still cannot stand whole beside the position, it moves under the
//! path; only then are they shortened, their names kept whole in their tooltips.
//!
//! [`Breadcrumb`] holds no state of the application: the caller hands it a [`PagePath`] and
//! receives one [`BreadcrumbIntent`] per action.
use crate::ui;
use gtk::{glib, prelude::*, subclass::prelude::*, Box as GtkBox, Button, Label, Orientation};
use sdeck_plus::organization::{Crumb, NavigationAction};
use std::{cell::RefCell, rc::Rc};

/// What the header shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct PagePath {
    /// From the profile down to the shown page, as `OrganizationTree::path_to` returns it. A
    /// single step is shown as plain text (a message).
    pub(crate) trail: Vec<Crumb>,
    /// Position of the page among its siblings, one-based.
    pub(crate) page: usize,
    /// How many siblings there are; 0 hides the position.
    pub(crate) pages: usize,
    pub(crate) previous: bool,
    pub(crate) next: bool,
    pub(crate) parent: bool,
}

/// What the user asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum BreadcrumbIntent {
    /// An ancestor was chosen: select this layer key.
    Open(String),
    /// Previous page, next page or parent folder.
    Navigate(NavigationAction),
}

type Report = Rc<dyn Fn(BreadcrumbIntent)>;

pub(crate) struct Breadcrumb {
    root: GtkBox,
    arrows: [Button; 3],
    trail: Trail,
    position: Label,
    shown: RefCell<Vec<Crumb>>,
    report: Report,
}

impl Breadcrumb {
    pub(crate) fn new(on_intent: impl Fn(BreadcrumbIntent) + 'static) -> Self {
        let report: Report = Rc::new(on_intent);
        // Vertical, so the trail is measured at the width it gets and can take a second line.
        let root = GtkBox::builder()
            .orientation(Orientation::Vertical)
            .accessible_role(gtk::AccessibleRole::Group)
            .build();
        root.add_css_class("studio-breadcrumb");
        root.update_property(&[gtk::accessible::Property::Label("Page location")]);
        // The arrows' gap comes from the style sheet (`border-spacing`).
        let navigation = GtkBox::new(Orientation::Horizontal, 0);
        navigation.add_css_class("page-navigation");
        navigation.set_valign(gtk::Align::Center);
        let arrows = [
            (
                "go-previous-symbolic",
                "Previous",
                NavigationAction::PreviousPage,
            ),
            ("go-next-symbolic", "Next", NavigationAction::NextPage),
            ("go-up-symbolic", "Parent", NavigationAction::ParentFolder),
        ]
        .map(|(icon, caption, action)| {
            let button = ui::icon_button(icon, caption);
            button.add_css_class("flat");
            button.set_sensitive(false);
            let report = report.clone();
            button.connect_clicked(move |_| report(BreadcrumbIntent::Navigate(action.clone())));
            navigation.append(&button);
            button
        });
        let trail: Trail = glib::Object::new();
        trail.set_lead(navigation);
        let position = Label::new(None);
        position.add_css_class("page-position");
        position.set_visible(false);
        trail.set_tail(position.clone());
        root.append(&trail);
        Self {
            root,
            arrows,
            trail,
            position,
            shown: RefCell::default(),
            report,
        }
    }

    pub(crate) fn root(&self) -> &GtkBox {
        &self.root
    }

    /// Show `path`. The keyboard focus stays on its step when the path still has it, else it
    /// moves to the nearest ancestor.
    pub(crate) fn show(&self, path: &PagePath) {
        for (button, sensitive) in self
            .arrows
            .iter()
            .zip([path.previous, path.next, path.parent])
        {
            button.set_sensitive(sensitive);
        }
        self.position
            .set_visible(path.pages > 0 && !path.trail.is_empty());
        self.position
            .set_text(&format!("Page {} of {}", path.page, path.pages));
        if *self.shown.borrow() == path.trail {
            return;
        }
        let shown = self.shown.replace(path.trail.clone());
        let focused = self.trail.focused_step().and_then(|step| match step {
            Focus::Step(index) => shown.get(index).cloned().map(Some),
            Focus::More => Some(None),
        });
        self.rebuild(&path.trail);
        if let Some(focused) = focused {
            self.trail.restore_focus(&path.trail, focused.as_ref());
        }
    }

    fn rebuild(&self, path: &[Crumb]) {
        let Some((current, ancestors)) = path.split_last() else {
            self.trail.set_parts(Parts::default());
            return;
        };
        let steps: Vec<gtk::Widget> = ancestors
            .iter()
            .map(|crumb| self.ancestor(crumb).upcast())
            .chain([current_page(current.label()).upcast()])
            .collect();
        // Everything between the first step and the current page can move into the menu.
        let middle = ancestors.get(1..).unwrap_or_default();
        let more = (!middle.is_empty()).then(|| self.menu(middle));
        let separators = (0..ancestors.len() + usize::from(more.is_some()))
            .map(|_| {
                let separator = Label::builder()
                    .label("/")
                    .accessible_role(gtk::AccessibleRole::Presentation)
                    .build();
                separator.add_css_class("crumb-separator");
                separator
            })
            .collect();
        self.trail.set_parts(Parts {
            steps,
            more,
            separators,
        });
    }

    fn ancestor(&self, crumb: &Crumb) -> Button {
        let button = Button::new();
        button.set_child(Some(&crumb_label(crumb.label())));
        button.add_css_class("flat");
        button.add_css_class("crumb");
        describe(&button, &opens(crumb));
        let report = self.report.clone();
        let key = crumb.key().to_owned();
        button.connect_clicked(move |_| report(BreadcrumbIntent::Open(key.clone())));
        button
    }

    /// The "…" button and its menu of `middle`; the trail says which of them are offered.
    fn menu(&self, middle: &[Crumb]) -> gtk::MenuButton {
        let rows: Vec<Button> = middle
            .iter()
            .map(|crumb| {
                let icon = match crumb {
                    Crumb::Folder { .. } => "folder-symbolic",
                    Crumb::Page { .. } | Crumb::Profile { .. } => "text-x-generic-symbolic",
                };
                let row = ui::command_row(icon, crumb.label());
                if let Some(label) = row
                    .child()
                    .and_then(|content| content.last_child())
                    .and_downcast::<Label>()
                {
                    label.set_ellipsize(gtk::pango::EllipsizeMode::End);
                    label.set_max_width_chars(32);
                }
                describe(&row, &opens(crumb));
                row
            })
            .collect();
        let popover = ui::command_menu(&rows);
        popover.set_halign(gtk::Align::Start);
        for (row, crumb) in rows.iter().zip(middle) {
            let report = self.report.clone();
            let key = crumb.key().to_owned();
            let popover = popover.downgrade();
            row.connect_clicked(move |_| {
                if let Some(popover) = popover.upgrade() {
                    popover.popdown();
                }
                report(BreadcrumbIntent::Open(key.clone()));
            });
        }
        let trail = self.trail.downgrade();
        popover.connect_show(move |_| {
            let Some(trail) = trail.upgrade() else { return };
            let hidden = trail.imp().hidden.get();
            for (index, row) in rows.iter().enumerate() {
                row.set_visible(index < hidden);
            }
        });
        let more = gtk::MenuButton::builder()
            .child(&Label::new(Some("…")))
            .popover(&popover)
            .build();
        more.set_has_frame(false);
        more.add_css_class("crumb-more");
        describe(&more, "Folders and pages in between");
        more
    }
}

/// The tooltip and accessible name of a step that opens `crumb`.
fn opens(crumb: &Crumb) -> String {
    let kind = match crumb {
        Crumb::Profile { .. } => "profile",
        Crumb::Page { .. } => "page",
        Crumb::Folder { .. } => "folder",
    };
    format!("Open {kind} {}", crumb.label())
}

fn describe(widget: &(impl IsA<gtk::Widget> + IsA<gtk::Accessible>), text: &str) {
    widget.set_tooltip_text(Some(text));
    widget.update_property(&[gtk::accessible::Property::Label(text)]);
}

/// A step's name: it shortens at the end when the line is too short for it.
fn crumb_label(name: &str) -> Label {
    let label = Label::new(Some(name));
    label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    label.set_width_chars(3);
    label.set_xalign(0.0);
    label
}

fn current_page(name: &str) -> Label {
    let label = crumb_label(name);
    label.add_css_class("crumb-current");
    label.set_tooltip_text(Some(name));
    label.update_property(&[gtk::accessible::Property::Label(&format!(
        "Current page: {name}"
    ))]);
    label
}

/// Where the keyboard focus sits on the trail.
enum Focus {
    Step(usize),
    More,
}

/// The widgets of one path.
#[derive(Default)]
pub struct Parts {
    /// The ancestors' buttons, then the current page's label.
    steps: Vec<gtk::Widget>,
    /// Present when there is a middle to collapse.
    more: Option<gtk::MenuButton>,
    separators: Vec<Label>,
}

/// The gap between the arrows and the path.
const LEAD_GAP: i32 = 8;
/// The gap between the current page and its position.
const TAIL_GAP: i32 = 10;
/// Where the position starts when it stands on its own line, under the path's names.
const TAIL_INDENT: i32 = 4;
/// The least of the current page's name a narrow window keeps readable.
const CURRENT_MIN: i32 = 64;

mod imp {
    use super::*;
    use gtk::{graphene, gsk};
    use std::cell::{Cell, OnceCell};

    #[derive(Default)]
    pub struct Trail {
        pub(super) parts: RefCell<Parts>,
        /// How many of the middle steps are in the menu.
        pub(super) hidden: Cell<usize>,
        /// What stands before the path: the arrows.
        pub(super) lead: OnceCell<GtkBox>,
        /// What follows the current page on the same line: its position.
        pub(super) tail: OnceCell<Label>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Trail {
        const NAME: &'static str = "SdeckCrumbTrail";
        type Type = super::Trail;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Trail {
        fn dispose(&self) {
            self.obj().set_parts(Parts::default());
            if let Some(lead) = self.lead.get() {
                lead.unparent();
            }
            if let Some(tail) = self.tail.get() {
                tail.unparent();
            }
        }
    }

    /// Minimum and natural width.
    fn widths(widget: &impl IsA<gtk::Widget>) -> (i32, i32) {
        let (minimum, natural, _, _) = widget.measure(gtk::Orientation::Horizontal, -1);
        (minimum, natural)
    }

    /// The widths that decide the layout, all natural except where noted.
    struct Line {
        /// The first step; absent when the current page is the only one.
        first: Option<(i32, i32)>,
        middle: Vec<i32>,
        current: (i32, i32),
        more: i32,
        separator: i32,
        /// The position; 0 while it is hidden.
        tail: i32,
    }

    impl Line {
        fn of(parts: &Parts, tail: Option<&Label>) -> Option<Self> {
            let (current, ancestors) = parts.steps.split_last()?;
            Some(Self {
                first: ancestors.first().map(widths),
                middle: ancestors
                    .iter()
                    .skip(1)
                    .map(|step| widths(step).1)
                    .collect(),
                current: widths(current),
                more: parts.more.as_ref().map_or(0, |more| widths(more).1),
                separator: parts
                    .separators
                    .first()
                    .map_or(0, |separator| widths(separator).1),
                tail: tail
                    .filter(|tail| tail.is_visible())
                    .map_or(0, |tail| widths(tail).1),
            })
        }

        /// The line without its two ends, with `hidden` middle steps in the menu.
        fn between(&self, hidden: usize) -> i32 {
            let shown = self.middle.iter().skip(hidden);
            let menu = i32::from(hidden > 0);
            // One separator before each item but the first.
            let separators = i32::try_from(shown.len()).unwrap_or(i32::MAX - 2)
                + menu
                + i32::from(self.first.is_some());
            shown.sum::<i32>() + menu * self.more + separators * self.separator
        }

        /// The path alone, without the position.
        fn path(&self, hidden: usize, natural: bool) -> i32 {
            let end = |(minimum, nat): (i32, i32)| if natural { nat } else { minimum };
            self.first.map_or(0, end) + self.between(hidden) + end(self.current)
        }

        /// The position and its gap when it follows the path.
        fn beside(&self) -> i32 {
            if self.tail > 0 {
                TAIL_GAP + self.tail
            } else {
                0
            }
        }

        /// The fewest middle steps in the menu for the whole names to fit `room`, or `None`.
        fn fits(&self, room: i32) -> Option<usize> {
            (0..=self.middle.len()).find(|hidden| self.path(*hidden, true) <= room)
        }

        /// The position stands under the path: no line of `width` holds it beside whole names.
        fn wraps(&self, width: i32) -> bool {
            self.tail > 0 && self.fits(width - self.beside()).is_none()
        }
    }

    /// Place `tail` at `x`, its text on the baseline of `current`, which fills `height`.
    fn place_tail(tail: &Label, current: &gtk::Widget, x: i32, height: i32) {
        let vertical = gtk::Orientation::Vertical;
        let (_, current_height, _, current_baseline) = current.measure(vertical, -1);
        let (_, tail_height, _, tail_baseline) = tail.measure(vertical, -1);
        let y = if current_baseline >= 0 && tail_baseline >= 0 {
            (height - current_height) / 2 + current_baseline - tail_baseline
        } else {
            (height - tail_height) / 2
        };
        let transform = gsk::Transform::new().translate(&graphene::Point::new(x as f32, y as f32));
        tail.allocate(widths(tail).1, tail_height, -1, Some(transform));
    }

    /// The height of the tallest of `widgets`.
    fn tallest<'a>(widgets: impl Iterator<Item = &'a gtk::Widget>) -> i32 {
        widgets
            .map(|widget| widget.measure(gtk::Orientation::Vertical, -1).1)
            .max()
            .unwrap_or(0)
    }

    impl WidgetImpl for Trail {
        fn request_mode(&self) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            let parts = self.parts.borrow();
            let line = Line::of(&parts, self.tail.get());
            let lead = self.lead.get().map_or(0, |lead| widths(lead).1 + LEAD_GAP);
            if orientation == gtk::Orientation::Vertical {
                let path = tallest(
                    parts
                        .steps
                        .iter()
                        .chain(parts.more.as_ref().map(Cast::upcast_ref)),
                );
                let tail = tallest(self.tail.get().map(Cast::upcast_ref).into_iter());
                let arrows = tallest(self.lead.get().map(Cast::upcast_ref).into_iter());
                // Without a width, make room for the narrowest layout.
                // One line at least, the second only asked for: a horizontal box measures the
                // least height at the least width, which must not exceed the natural height.
                let first = path.max(arrows);
                let one = first.max(tail);
                let wraps = for_size >= 0
                    && line
                        .as_ref()
                        .is_some_and(|line| line.wraps(for_size - lead));
                let natural = if wraps { first + tail } else { one };
                return (one, natural, -1, -1);
            }
            let Some(line) = line else {
                return (lead, lead, -1, -1);
            };
            let natural = line.path(0, true) + line.beside();
            let under = if line.tail > 0 {
                TAIL_INDENT + line.tail
            } else {
                0
            };
            let (current_minimum, current_natural) = line.current;
            let readable = current_natural.min(CURRENT_MIN) - current_minimum;
            let minimum = (line.path(line.middle.len(), false) + readable.max(0))
                .max(under)
                .min(natural);
            (lead + minimum, lead + natural, -1, -1)
        }

        fn size_allocate(&self, width: i32, height: i32, _baseline: i32) {
            let parts = self.parts.borrow();
            let lead = self.lead.get().map_or(0, |lead| widths(lead).1);
            let start = lead + LEAD_GAP;
            let width = width - start;
            let tail = self.tail.get().filter(|tail| tail.is_visible());
            let line = Line::of(&parts, self.tail.get());
            // The position goes under the path only with the room for a second line.
            let tail_height = tail.map_or(0, |tail| tail.measure(gtk::Orientation::Vertical, -1).1);
            let first = tallest(
                parts
                    .steps
                    .iter()
                    .chain(parts.more.as_ref().map(Cast::upcast_ref))
                    .chain(self.lead.get().map(Cast::upcast_ref)),
            );
            let wraps = line
                .as_ref()
                .is_some_and(|line| line.wraps(width) && height >= first + tail_height);
            // The path's line; the position takes the rest of the height when under it.
            let height = if wraps { height - tail_height } else { height };
            if let Some(arrows) = self.lead.get() {
                let (_, own, _, _) = arrows.measure(gtk::Orientation::Vertical, -1);
                let y = (height - own) / 2;
                let transform =
                    gsk::Transform::new().translate(&graphene::Point::new(0.0, y as f32));
                arrows.allocate(lead, own, -1, Some(transform));
            }
            let Some(line) = line else {
                return;
            };
            // As few middle steps as needed go into the menu, the farthest first.
            let line_width = if wraps { width } else { width - line.beside() };
            let hidden = line.fits(line_width).unwrap_or(line.middle.len());
            self.hidden.set(hidden);
            // The two ends share what is left when even the collapsed line is too long: the
            // current page first, keeping the first step up to a third.
            let room = line_width - line.between(hidden);
            let first = line.first.map(|(minimum, natural)| {
                (room - line.current.1)
                    .max(natural.min(room / 3))
                    .min(natural)
                    .max(minimum)
            });
            let current = (room - first.unwrap_or(0))
                .min(line.current.1)
                .max(line.current.0);

            let Some((last, ancestors)) = parts.steps.split_last() else {
                return;
            };
            let mut items: Vec<(&gtk::Widget, i32)> = Vec::new();
            for (index, step) in ancestors.iter().enumerate() {
                // Step 0 is the first; step `n` is middle step `n - 1`.
                let shown = index == 0 || index > hidden;
                step.set_child_visible(shown);
                if shown {
                    let step_width = first
                        .filter(|_| index == 0)
                        .unwrap_or_else(|| widths(step).1);
                    items.push((step, step_width));
                }
                if index == 0 {
                    if let Some(more) = &parts.more {
                        more.set_child_visible(hidden > 0);
                        if hidden > 0 {
                            items.push((more.upcast_ref(), line.more));
                        }
                    }
                }
            }
            items.push((last, current));

            let mut separators = parts.separators.iter();
            let mut x = start;
            let mut place = |widget: &gtk::Widget, child_width: i32| {
                let transform =
                    gsk::Transform::new().translate(&graphene::Point::new(x as f32, 0.0));
                widget.allocate(child_width, height, -1, Some(transform));
                x += child_width;
            };
            for (index, (item, item_width)) in items.into_iter().enumerate() {
                if index > 0 {
                    if let Some(separator) = separators.next() {
                        separator.set_child_visible(true);
                        place(separator.upcast_ref(), line.separator);
                    }
                }
                place(item, item_width);
            }
            for unused in separators {
                unused.set_child_visible(false);
            }
            match tail {
                Some(tail) if wraps => {
                    let under = graphene::Point::new((start + TAIL_INDENT) as f32, height as f32);
                    let transform = gsk::Transform::new().translate(&under);
                    tail.allocate(widths(tail).1, tail_height, -1, Some(transform));
                }
                Some(tail) => place_tail(tail, last, x + TAIL_GAP, height),
                None => {}
            }
        }
    }
}

glib::wrapper! {
    /// The path itself: lays its steps on one line and moves the middle into the menu.
    pub struct Trail(ObjectSubclass<imp::Trail>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Trail {
    /// The widget that stands before the path; set once, before anything else.
    fn set_lead(&self, lead: GtkBox) {
        lead.set_parent(self);
        let _ = self.imp().lead.set(lead);
    }

    /// The label that follows the path; set once, before the first path.
    fn set_tail(&self, tail: Label) {
        tail.set_parent(self);
        let _ = self.imp().tail.set(tail);
    }

    fn set_parts(&self, parts: Parts) {
        let old = self.imp().parts.replace(parts);
        for widget in old.steps {
            widget.unparent();
        }
        if let Some(more) = old.more {
            more.unparent();
        }
        for separator in old.separators {
            separator.unparent();
        }
        self.imp().hidden.set(0);
        let parts = self.imp().parts.borrow();
        // Parent them in reading order: first step, menu, middle steps, current page; the
        // position stays last.
        let mut separators = parts.separators.iter();
        let tail = self.imp().tail.get();
        let mut adopt = |widget: &gtk::Widget, first: bool| {
            if !first {
                if let Some(separator) = separators.next() {
                    separator.insert_before(self, tail);
                }
            }
            widget.insert_before(self, tail);
        };
        for (index, step) in parts.steps.iter().enumerate() {
            adopt(step, index == 0);
            if index == 0 {
                if let Some(more) = &parts.more {
                    adopt(more.upcast_ref(), false);
                }
            }
        }
        drop(parts);
        self.queue_resize();
    }

    fn focused_step(&self) -> Option<Focus> {
        let focused = self.root()?.focus()?;
        let holds = |widget: &gtk::Widget| *widget == focused || focused.is_ancestor(widget);
        let parts = self.imp().parts.borrow();
        if parts
            .more
            .as_ref()
            .is_some_and(|more| holds(more.upcast_ref()))
        {
            return Some(Focus::More);
        }
        parts.steps.iter().position(holds).map(Focus::Step)
    }

    /// Focus `step` of the new `path` (`None` = the menu), else the nearest ancestor.
    fn restore_focus(&self, path: &[Crumb], step: Option<&Crumb>) {
        let parts = self.imp().parts.borrow();
        let Some((_, ancestors)) = parts.steps.split_last() else {
            return;
        };
        let target = match step {
            Some(step) => path
                .iter()
                .position(|crumb| crumb == step)
                .and_then(|index| ancestors.get(index)),
            None => parts.more.as_ref().map(Cast::upcast_ref),
        };
        if let Some(target) = target.or_else(|| ancestors.last()) {
            target.grab_focus();
        }
    }
}
