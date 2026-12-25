//! The guide of an empty page: three short steps worded for what the model has, quick-start
//! choices the caller offers, and a dismiss button.
//!
//! It never covers the deck: it sits above it in the column. In a short column it asks for less,
//! so the deck keeps its size: first the steps go, then the choices move into a "Quick start"
//! menu beside the title and the dismiss button.
//!
//! [`EmptyPageGuide`] stores nothing: the caller says whether the page is empty and whether the
//! guide was dismissed, and receives one [`GuideIntent`] per action.
use super::steps::Step;
use crate::{binding_icon::binding_icon, ui};
use gtk::{glib, prelude::*, subclass::prelude::*, Box as GtkBox, Button, Label, Orientation};
use sdeck_plus::{binding_icons::BindingIcon, device_model::DeviceModel};
use std::rc::Rc;

/// One action offered to start an empty page with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct QuickStart {
    /// Handed back when the choice is taken.
    pub(crate) id: String,
    pub(crate) label: String,
    pub(crate) icon: BindingIcon,
}

/// What the user asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum GuideIntent {
    /// The id of the chosen [`QuickStart`].
    QuickStart(String),
    /// Do not show the guide again; the caller stores it.
    Dismiss,
}

type Report = Rc<dyn Fn(GuideIntent)>;

pub(crate) struct EmptyPageGuide {
    root: Fitted,
}

impl EmptyPageGuide {
    /// A guide for `model`, hidden until [`Self::show`] is called.
    pub(crate) fn new(
        model: &DeviceModel,
        choices: &[QuickStart],
        on_intent: impl Fn(GuideIntent) + 'static,
    ) -> Self {
        let report: Report = Rc::new(on_intent);
        let root: Fitted = glib::Object::builder()
            .property("accessible-role", gtk::AccessibleRole::Group)
            .build();
        root.update_property(&[gtk::accessible::Property::Label("This page is empty")]);
        root.set_visible(false);

        // The one note style (design/guided-overlays): the tone is this icon, not a stripe.
        let icon = gtk::Image::from_icon_name("dialog-information-symbolic");
        icon.set_pixel_size(16);
        icon.add_css_class("page-guide-icon");
        icon.set_accessible_role(gtk::AccessibleRole::Presentation);
        let title = Label::new(Some("This page is empty"));
        title.add_css_class("page-guide-title");
        title.set_xalign(0.0);
        title.set_ellipsize(gtk::pango::EllipsizeMode::End);
        let dismiss = ui::icon_button("window-close-symbolic", "Dismiss");
        dismiss.add_css_class("flat");
        dismiss.add_css_class("page-guide-dismiss");
        dismiss.update_property(&[gtk::accessible::Property::Label("Dismiss empty page guide")]);
        {
            let report = report.clone();
            let root = root.downgrade();
            dismiss.connect_clicked(move |_| {
                if let Some(root) = root.upgrade() {
                    root.set_visible(false);
                }
                report(GuideIntent::Dismiss);
            });
        }

        let steps = Wrap::new(16, 6);
        for (number, text) in (1..).zip(step_texts(model)) {
            steps.add(&step(number, &text));
        }

        let quick = (!choices.is_empty()).then(|| Quick::new(choices, &report));

        let content: Content = glib::Object::new();
        content.set_parts(Parts {
            icon,
            title,
            dismiss,
            steps,
            quick,
        });
        let card = GtkBox::new(Orientation::Vertical, 0);
        card.add_css_class("page-guide");
        card.append(&content);
        root.set_card(card, content);
        Self { root }
    }

    pub(crate) fn root(&self) -> &Fitted {
        &self.root
    }

    /// Show the guide on an empty page, unless the caller stored its dismissal.
    pub(crate) fn show(&self, page_is_empty: bool, dismissed: bool) {
        self.root.set_visible(page_is_empty && !dismissed);
    }
}

/// The three steps, worded for the controls `model` has.
fn step_texts(model: &DeviceModel) -> [String; 3] {
    let (dials, touch, buttons) = (model.dials > 0, model.has_touch(), model.touch_buttons > 0);
    let controls: Vec<&str> = [
        ("key", true),
        ("touch button", buttons),
        ("touch section", touch),
        ("dial", dials),
    ]
    .into_iter()
    .filter_map(|(name, has)| has.then_some(name))
    .collect();
    let controls = match controls.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} or {last}", rest.join(", ")),
        _ => controls.concat(),
    };
    let act = match (dials, touch, buttons) {
        (true, true, _) => "Press, tap or turn",
        (true, false, _) => "Press or turn",
        (false, true, _) => "Press or tap",
        (false, false, true) => "Press or touch",
        (false, false, false) => "Press",
    };
    let place = if model.is_virtual() {
        "the Virtual Deck page"
    } else {
        "your Stream Deck"
    };
    [
        format!("Click a {controls} on the deck"),
        // Named as the step panel names its first step.
        format!("Choose an action in {}", Step::Action.title()),
        format!("{act} it on {place}"),
    ]
}

fn step(number: u8, text: &str) -> GtkBox {
    let step = GtkBox::new(Orientation::Horizontal, 6);
    step.add_css_class("page-guide-step");
    let badge = Label::new(Some(&number.to_string()));
    badge.add_css_class("page-guide-number");
    badge.set_halign(gtk::Align::Center);
    badge.set_valign(gtk::Align::Center);
    step.append(&badge);
    let label = Label::new(Some(text));
    label.add_css_class("page-guide-step-text");
    label.set_wrap(true);
    label.set_xalign(0.0);
    step.append(&label);
    step
}

/// A choice's icon and name, as a button named after it.
fn choice_button(choice: &QuickStart) -> Button {
    let content = GtkBox::new(Orientation::Horizontal, 6);
    content.append(&binding_icon(choice.icon));
    let label = Label::new(Some(&choice.label));
    label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    label.set_max_width_chars(28);
    content.append(&label);
    let button = Button::new();
    button.set_child(Some(&content));
    button.set_tooltip_text(Some(&choice.label));
    button.update_property(&[gtk::accessible::Property::Label(&choice.label)]);
    button
}

fn connect_choice(button: &Button, choice: &QuickStart, report: &Report) {
    let report = report.clone();
    let id = choice.id.clone();
    button.connect_clicked(move |_| report(GuideIntent::QuickStart(id.clone())));
}

/// The quick start in its two forms: a row of choices, and a menu of the same ones for when
/// there is no room for the row.
pub(super) struct Quick {
    row: Wrap,
    menu: gtk::MenuButton,
}

impl Quick {
    fn new(choices: &[QuickStart], report: &Report) -> Self {
        let row = Wrap::new(6, 6);
        let caption = Label::new(Some("Quick start:"));
        caption.add_css_class("page-guide-quick-label");
        row.add(&caption);
        let items: Vec<Button> = choices
            .iter()
            .map(|choice| {
                let pill = choice_button(choice);
                pill.add_css_class("page-guide-choice");
                connect_choice(&pill, choice, report);
                row.add(&pill);
                let item = choice_button(choice);
                item.add_css_class("command-row");
                item.set_has_frame(false);
                connect_choice(&item, choice, report);
                item
            })
            .collect();
        let popover = ui::command_menu(&items);
        for item in &items {
            let popover = popover.downgrade();
            item.connect_clicked(move |_| {
                if let Some(popover) = popover.upgrade() {
                    popover.popdown();
                }
            });
        }
        let menu = gtk::MenuButton::builder()
            .label("Quick start")
            .always_show_arrow(true)
            .popover(&popover)
            .build();
        menu.add_css_class("page-guide-menu");
        menu.update_property(&[gtk::accessible::Property::Label("Quick start")]);
        Self { row, menu }
    }
}

/// The widgets of the card.
pub(super) struct Parts {
    icon: gtk::Image,
    title: Label,
    dismiss: Button,
    steps: Wrap,
    quick: Option<Quick>,
}

/// Gaps of the card: between the items of the title line, and below it before the steps and
/// before the choices.
const LINE_GAP: i32 = 8;
const STEPS_GAP: i32 = 6;
const QUICK_GAP: i32 = 10;

mod imp {
    use super::*;
    use gtk::{graphene, gsk};
    use std::cell::{Cell, OnceCell, RefCell};

    fn width_range(widget: &impl IsA<gtk::Widget>) -> (i32, i32) {
        let (minimum, natural, _, _) = widget.measure(gtk::Orientation::Horizontal, -1);
        (minimum, natural)
    }

    fn height_for(widget: &impl IsA<gtk::Widget>, width: i32) -> i32 {
        widget.measure(gtk::Orientation::Vertical, width).1
    }

    fn place(widget: &impl IsA<gtk::Widget>, x: i32, y: i32, width: i32, height: i32) {
        let transform = gsk::Transform::new().translate(&graphene::Point::new(x as f32, y as f32));
        widget.allocate(width, height, -1, Some(transform));
    }

    /// Children left to right, on as many lines as the width needs.
    #[derive(Default)]
    pub struct Wrap {
        pub(super) children: RefCell<Vec<gtk::Widget>>,
        pub(super) gaps: Cell<(i32, i32)>,
    }

    /// Where one child goes: its left edge, line and width.
    struct Spot {
        x: i32,
        line: usize,
        width: i32,
    }

    /// One line of children: its top and its height.
    struct Line {
        y: i32,
        height: i32,
    }

    impl Wrap {
        /// Where the children go at `width`, and the lines they make.
        fn lines(&self, width: i32) -> (Vec<Spot>, Vec<Line>) {
            let (across, down) = self.gaps.get();
            let mut spots = Vec::new();
            let mut lines: Vec<Line> = Vec::new();
            let mut x = 0;
            for child in self.children.borrow().iter() {
                let (minimum, natural) = width_range(child);
                let child_width = natural.min(width).max(minimum);
                if lines.is_empty() || (x > 0 && x + child_width > width) {
                    let y = lines.last().map_or(0, |line| line.y + line.height + down);
                    lines.push(Line { y, height: 0 });
                    x = 0;
                }
                spots.push(Spot {
                    x,
                    line: lines.len() - 1,
                    width: child_width,
                });
                if let Some(line) = lines.last_mut() {
                    line.height = line.height.max(height_for(child, child_width));
                }
                x += child_width + across;
            }
            (spots, lines)
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Wrap {
        const NAME: &'static str = "SdeckGuideWrap";
        type Type = super::Wrap;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Wrap {
        fn dispose(&self) {
            for child in self.children.take() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for Wrap {
        fn request_mode(&self) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            let ranges: Vec<(i32, i32)> = self.children.borrow().iter().map(width_range).collect();
            let minimum = ranges.iter().map(|range| range.0).max().unwrap_or(0);
            let gaps = i32::try_from(ranges.len().saturating_sub(1)).unwrap_or(0);
            let natural =
                ranges.iter().map(|range| range.1).sum::<i32>() + gaps * self.gaps.get().0;
            if orientation == gtk::Orientation::Horizontal {
                return (minimum, natural, -1, -1);
            }
            let width = if for_size < 0 { natural } else { for_size };
            let height = self
                .lines(width)
                .1
                .last()
                .map_or(0, |line| line.y + line.height);
            (height, height, -1, -1)
        }

        fn size_allocate(&self, width: i32, _height: i32, _baseline: i32) {
            let (spots, lines) = self.lines(width);
            for (child, spot) in self.children.borrow().iter().zip(spots) {
                if let Some(line) = lines.get(spot.line) {
                    place(child, spot.x, line.y, spot.width, line.height);
                }
            }
        }
    }

    /// The card's content: the title line, the steps and the choices. Its minimum height is the
    /// title line alone, with the choices in their menu.
    #[derive(Default)]
    pub struct Content {
        pub(super) parts: OnceCell<Parts>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Content {
        const NAME: &'static str = "SdeckGuideContent";
        type Type = super::Content;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Content {
        fn dispose(&self) {
            if let Some(parts) = self.parts.get() {
                parts.icon.unparent();
                parts.title.unparent();
                parts.dismiss.unparent();
                parts.steps.unparent();
                if let Some(quick) = &parts.quick {
                    quick.row.unparent();
                    quick.menu.unparent();
                }
            }
        }
    }

    /// The content's height in each of its three forms, at one width.
    #[derive(Clone, Copy, Default)]
    pub struct Forms {
        /// Title line with the choices' menu.
        pub(super) menu: i32,
        /// Title line and the choices.
        pub(super) choices: i32,
        /// Title line, steps and choices.
        pub(super) full: i32,
    }

    impl Forms {
        /// The tallest form that fits in `height`, else the shortest.
        pub(super) fn fitting(self, height: i32) -> i32 {
            if height >= self.full {
                self.full
            } else if height >= self.choices {
                self.choices
            } else {
                self.menu
            }
        }
    }

    /// The title line's height, with or without the choices' menu on it.
    fn title_line(parts: &Parts, width: i32, menu: bool) -> i32 {
        let menu = parts
            .quick
            .as_ref()
            .filter(|_| menu)
            .map_or(0, |quick| height_for(&quick.menu, -1));
        height_for(&parts.title, width)
            .max(height_for(&parts.icon, -1))
            .max(height_for(&parts.dismiss, -1))
            .max(menu)
    }

    impl Content {
        pub(super) fn forms(&self, width: i32) -> Forms {
            let Some(parts) = self.parts.get() else {
                return Forms::default();
            };
            let line = title_line(parts, width, false);
            let choices = parts
                .quick
                .as_ref()
                .map_or(0, |quick| QUICK_GAP + height_for(&quick.row, width));
            Forms {
                menu: title_line(parts, width, true),
                choices: line + choices,
                full: line + STEPS_GAP + height_for(&parts.steps, width) + choices,
            }
        }
    }

    impl WidgetImpl for Content {
        fn request_mode(&self) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            let Some(parts) = self.parts.get() else {
                return (0, 0, -1, -1);
            };
            // The icon leads the title line. The narrowest card drops the title, so it asks
            // for no width of its own.
            let lead = width_range(&parts.icon).1 + LINE_GAP;
            let title = width_range(&parts.title);
            let title = (lead, lead + title.1);
            let dismiss = width_range(&parts.dismiss);
            let steps = width_range(&parts.steps);
            let (row, menu) = parts.quick.as_ref().map_or(((0, 0), (0, 0)), |quick| {
                (width_range(&quick.row), width_range(&quick.menu))
            });
            let menu_gap = if menu.0 > 0 { LINE_GAP + menu.0 } else { 0 };
            let minimum = (title.0 + menu_gap + LINE_GAP + dismiss.0)
                .max(steps.0)
                .max(row.0);
            let natural = (title.1 + LINE_GAP + dismiss.1)
                .max(steps.1)
                .max(row.1)
                .max(minimum);
            if orientation == gtk::Orientation::Horizontal {
                return (minimum, natural, -1, -1);
            }
            let forms = self.forms(if for_size < 0 { natural } else { for_size });
            (forms.menu, forms.full, -1, -1)
        }

        fn size_allocate(&self, width: i32, height: i32, _baseline: i32) {
            let Some(parts) = self.parts.get() else {
                return;
            };
            let forms = self.forms(width);
            let form = forms.fitting(height);
            let steps = form == forms.full;
            // Without choices the two short forms are the same: nothing to offer either way.
            let choices = steps || (form == forms.choices && forms.choices > forms.menu);
            let line = title_line(parts, width, !choices);

            let dismiss_width = width_range(&parts.dismiss).1;
            let mut end = width - dismiss_width;
            place(&parts.dismiss, end, 0, dismiss_width, line);
            if let Some(quick) = &parts.quick {
                quick.menu.set_child_visible(!choices);
                if !choices {
                    let menu_width = width_range(&quick.menu).1;
                    end -= LINE_GAP + menu_width;
                    place(&quick.menu, end, 0, menu_width, line);
                }
            }
            let icon_width = width_range(&parts.icon).1;
            let icon_height = height_for(&parts.icon, -1);
            place(
                &parts.icon,
                0,
                (line - icon_height) / 2,
                icon_width,
                icon_height,
            );
            let start = icon_width + LINE_GAP;
            let title_width = end - LINE_GAP - start;
            // A title with no room to be read is left out rather than cut to an ellipsis.
            let readable = parts
                .title
                .create_pango_layout(Some("This p\u{2026}"))
                .pixel_size()
                .0;
            let shown = title_width >= readable;
            parts.title.set_child_visible(shown);
            if shown {
                place(&parts.title, start, 0, title_width, line);
            }

            let mut y = line;
            parts.steps.set_child_visible(steps);
            if steps {
                y += STEPS_GAP;
                let steps_height = height_for(&parts.steps, width);
                place(&parts.steps, 0, y, width, steps_height);
                y += steps_height;
            }
            if let Some(quick) = &parts.quick {
                quick.row.set_child_visible(choices);
                if choices {
                    let row_height = height_for(&quick.row, width);
                    place(&quick.row, 0, y + QUICK_GAP, width, row_height);
                }
            }
        }
    }

    /// Gives the card the height of one of its forms, never something in between, so a column
    /// that can spare only part of the next form draws no half-empty card.
    #[derive(Default)]
    pub struct Fitted {
        pub(super) card: OnceCell<(GtkBox, super::Content)>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Fitted {
        const NAME: &'static str = "SdeckGuideFitted";
        type Type = super::Fitted;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Fitted {
        fn dispose(&self) {
            if let Some((card, _)) = self.card.get() {
                card.unparent();
            }
        }
    }

    impl WidgetImpl for Fitted {
        fn request_mode(&self) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            self.card.get().map_or((0, 0, -1, -1), |(card, _)| {
                let (minimum, natural, _, _) = card.measure(orientation, for_size);
                (minimum, natural, -1, -1)
            })
        }

        fn size_allocate(&self, width: i32, height: i32, _baseline: i32) {
            let Some((card, content)) = self.card.get() else {
                return;
            };
            // What the card's style (margin, padding, edge) adds around the content.
            let around_width = width_range(card).0 - width_range(content).0;
            let forms = content.imp().forms(width - around_width);
            let around_height = card.measure(gtk::Orientation::Vertical, width).0 - forms.menu;
            let card_height = forms.fitting(height - around_height) + around_height;
            place(card, 0, 0, width, card_height);
        }
    }
}

glib::wrapper! {
    /// Children left to right, on as many lines as the width needs.
    pub struct Wrap(ObjectSubclass<imp::Wrap>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Wrap {
    fn new(across: i32, down: i32) -> Self {
        let wrap: Self = glib::Object::new();
        wrap.imp().gaps.set((across, down));
        wrap
    }

    fn add(&self, child: &impl IsA<gtk::Widget>) {
        child.set_parent(self);
        self.imp()
            .children
            .borrow_mut()
            .push(child.clone().upcast());
    }
}

glib::wrapper! {
    /// The content of the guide's card.
    pub struct Content(ObjectSubclass<imp::Content>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Content {
    fn set_parts(&self, parts: Parts) {
        parts.icon.set_parent(self);
        parts.title.set_parent(self);
        if let Some(quick) = &parts.quick {
            quick.menu.set_parent(self);
        }
        parts.dismiss.set_parent(self);
        parts.steps.set_parent(self);
        if let Some(quick) = &parts.quick {
            quick.row.set_parent(self);
        }
        // Set once, by the constructor.
        let _ = self.imp().parts.set(parts);
    }
}

glib::wrapper! {
    /// The guide's widget, as tall as its card can use.
    pub struct Fitted(ObjectSubclass<imp::Fitted>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Fitted {
    fn set_card(&self, card: GtkBox, content: Content) {
        card.set_parent(self);
        // Set once, by the constructor.
        let _ = self.imp().card.set((card, content));
    }
}
