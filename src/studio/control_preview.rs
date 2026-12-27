//! The large live preview of the selected control, for the top of the step panel
//! (`design/ui-refresh-2026/03-guided-workspace.html`): a key, a dial, a touch section (merged or
//! not), the whole strip, a touch button, the information window or the keypad background, of any
//! model.
//!
//! It composes no picture of its own. The pictures are the ones the deck preview already has,
//! given as [`Art`]; with [`Art::Follow`] the preview stays the same as the deck while live
//! information, a scrolling title or a countdown repaints it. The hardware surfaces are the deck
//! preview's style classes, the cells of a strip with merged sections are
//! [`PreviewLayout::section_cells`], and a dial's icon is painted by
//! [`binding_icons::paint`](sdeck_plus::binding_icons::paint) through a [`DevicePainter`].
//! Surfaces are literal hardware colours, so they stay dark in the light theme.
//!
//! The caller says what to show on every change of the selection, or of what [`Face`] carries
//! besides the pictures (the hold badge, the legend, the merges).

use crate::binding_icon::DevicePainter;
use gtk::{gdk, glib, prelude::*, Box as GtkBox, Label, Orientation, Picture};
use sdeck_plus::{
    binding_icons::BindingIcon,
    device_model::DeviceModel,
    layers::SectionSpan,
    preview_layout::{ControlRef, PreviewLayout, DIAL_OBJECT_PX},
};
use std::{cell::RefCell, rc::Rc};

/// The widest a face gets, so it fits the 318 px panel with its padding.
pub(crate) const PREVIEW_MAX_WIDTH: i32 = 248;
/// The side of a key's face (the artboard's `.pv .key`).
const KEY_PX: i32 = 112;
/// The side of a dial's knob (the artboard's `.pv .knob`).
const KNOB_PX: i32 = 84;
/// The width of the plate a dial stands on; its legend is cut to fit it.
const PLATE_WIDTH: i32 = 180;
/// The side of a touch button's pad.
const TOUCH_BUTTON_PX: i32 = 72;

/// A picture the deck shows on a control.
#[derive(Clone, Default)]
pub(crate) enum Art {
    /// None: the bare hardware surface.
    #[default]
    Blank,
    /// A ready picture.
    #[allow(dead_code)] // the window follows the deck; the component's own tests give pictures
    Paintable(gdk::Paintable),
    /// The deck preview's own picture widget: the preview shows what it shows, now and later,
    /// including that it shows nothing.
    Follow(Picture),
}

/// What the selected control is, with what the deck shows on it.
#[derive(Clone)]
pub(crate) enum Face {
    /// A key: its picture (icon, artwork, button text and live information are composed into
    /// it), and whether it also has a hold action.
    Key { art: Art, hold: bool },
    /// A dial: the action icon on its knob and the legend under it.
    Dial {
        icon: Option<BindingIcon>,
        legend: Option<String>,
    },
    /// A touch section, or the merge of sections `span`: the picture of its first section over
    /// its share of the strip's background.
    Section {
        span: SectionSpan,
        art: Art,
        background: Art,
    },
    /// The whole strip: element `n - 1` of `sections` is section `n`'s picture; a merge shows
    /// its first section's across the sections it covers.
    Strip {
        merged: Vec<SectionSpan>,
        sections: Vec<Art>,
        background: Art,
    },
    /// A capacitive touch button, which takes no picture.
    TouchButton,
    /// The information window of a model that has one.
    Window { art: Art },
    /// The keypad background: the page's picture and, over it, each key's own picture
    /// (element `n - 1` is key `n`'s). The picture shows through the key windows only.
    Background { art: Art, keys: Vec<Art> },
}

/// The preview. Cheap to clone: clones share one widget.
#[derive(Clone)]
pub(crate) struct ControlPreview {
    root: GtkBox,
    /// The ties to the deck's pictures of the face shown now.
    follows: Rc<RefCell<Vec<glib::Binding>>>,
}

impl ControlPreview {
    /// An empty preview, which takes no room until something is shown.
    pub(crate) fn new() -> Self {
        let root = GtkBox::builder()
            .orientation(Orientation::Vertical)
            .halign(gtk::Align::Center)
            .accessible_role(gtk::AccessibleRole::Img)
            .visible(false)
            .build();
        root.add_css_class("control-preview");
        Self {
            root,
            follows: Rc::default(),
        }
    }

    /// The widget, for [`super::steps::StepPanel::set_preview`].
    pub(crate) fn widget(&self) -> &gtk::Widget {
        self.root.upcast_ref()
    }

    /// Shows `face` of a control of `model`, called `name` ("Key 1"). A control the model does
    /// not have shows nothing.
    pub(crate) fn show(&self, model: &DeviceModel, face: &Face, name: &str) {
        self.clear();
        let Some(drawn) = self.build(model, face) else {
            return;
        };
        self.root.append(&drawn);
        let held = matches!(face, Face::Key { hold: true, .. });
        let label = format!(
            "Preview of {name}{}",
            if held { ", with a hold action" } else { "" }
        );
        self.root
            .update_property(&[gtk::accessible::Property::Label(&label)]);
        self.root.set_visible(true);
    }

    /// Empties the preview and lets go of the deck's pictures.
    pub(crate) fn clear(&self) {
        for binding in self.follows.borrow_mut().drain(..) {
            binding.unbind();
        }
        while let Some(child) = self.root.first_child() {
            self.root.remove(&child);
        }
        self.root.set_visible(false);
    }

    fn build(&self, model: &DeviceModel, face: &Face) -> Option<gtk::Widget> {
        match face {
            Face::Key { art, hold } => (model.keys() > 0).then(|| self.key(art, *hold)),
            Face::Dial { icon, legend } => dial(model, *icon, legend.as_deref()),
            Face::Section {
                span,
                art,
                background,
            } => self.section(model, *span, art, background),
            Face::Strip {
                merged,
                sections,
                background,
            } => self.strip(model, merged, sections, background),
            Face::TouchButton => (model.touch_buttons > 0).then(touch_button),
            Face::Window { art } => self.window(model, art),
            Face::Background { art, keys } => self.background(model, art, keys),
        }
    }

    /// A picture of the face for `art`, cropped to cover its place as the deck's are.
    fn picture(&self, art: &Art) -> Picture {
        let picture = crate::artwork_picture();
        match art {
            Art::Blank => picture.set_visible(false),
            Art::Paintable(paintable) => picture.set_paintable(Some(paintable)),
            Art::Follow(source) => {
                let mut follows = self.follows.borrow_mut();
                for property in ["paintable", "visible"] {
                    follows.push(
                        source
                            .bind_property(property, &picture, property)
                            .sync_create()
                            .build(),
                    );
                }
            }
        }
        picture
    }

    fn key(&self, art: &Art, hold: bool) -> gtk::Widget {
        let face = face((KEY_PX, KEY_PX), &["key-surface", "preview-key"]);
        face.add_overlay(&self.picture(art));
        if hold {
            let badge = Label::new(Some("hold"));
            badge.add_css_class("preview-hold-badge");
            badge.set_halign(gtk::Align::End);
            badge.set_valign(gtk::Align::Start);
            badge.set_margin_top(6);
            badge.set_margin_end(6);
            badge.set_tooltip_text(Some("Also runs an action when held"));
            face.add_overlay(&badge);
        }
        face.upcast()
    }

    fn section(
        &self,
        model: &DeviceModel,
        span: SectionSpan,
        art: &Art,
        background: &Art,
    ) -> Option<gtk::Widget> {
        let pixels = model.span_px(span.first, span.last);
        if !model.has_touch() || pixels.0 == 0 {
            return None;
        }
        let size = fitted(pixels);
        let scale = f64::from(size.0) / f64::from(pixels.0);
        let face = face(size, &["strip-surface", "preview-section"]);
        // The whole strip's picture, shifted so this section's share shows.
        let strip_width = scaled(model.strip_px().0, scale);
        let left = scaled(model.zone_x(span.first), scale);
        place(
            &face,
            vec![(
                self.picture(background),
                gdk::Rectangle::new(-left, 0, strip_width, size.1),
            )],
        );
        face.add_overlay(&self.picture(art));
        Some(face.upcast())
    }

    fn strip(
        &self,
        model: &DeviceModel,
        merged: &[SectionSpan],
        sections: &[Art],
        background: &Art,
    ) -> Option<gtk::Widget> {
        let layout = PreviewLayout::for_model(model);
        let strip = layout.strip.as_ref().filter(|strip| strip.touch)?;
        let size = fitted(model.strip_px());
        // The deck preview's cells, at this face's scale.
        let scale = f64::from(size.0) / f64::from(strip.rect.w);
        let at = |x: i32| (f64::from(x - strip.rect.x) * scale).round() as i32;
        let face = face(size, &["strip-surface", "preview-strip"]);
        face.add_overlay(&self.picture(background));
        let cells = layout
            .section_cells(merged)
            .into_iter()
            .filter_map(|(control, cell)| {
                let ControlRef::Zone(zone) = control else {
                    return None;
                };
                let art = sections.get(usize::from(zone).checked_sub(1)?)?;
                let left = at(cell.x);
                let place = gdk::Rectangle::new(left, 0, at(cell.right()) - left, size.1);
                Some((self.picture(art), place))
            })
            .collect();
        place(&face, cells);
        Some(face.upcast())
    }

    fn window(&self, model: &DeviceModel, art: &Art) -> Option<gtk::Widget> {
        if !model.has_info_window() {
            return None;
        }
        let face = face(fitted(model.strip_px()), &["window-surface"]);
        let picture = self.picture(art);
        face.add_overlay(&picture);
        // While it shows no picture, the window names itself, as on the deck.
        let caption = Label::new(ControlRef::Window.accessible_name().as_deref());
        caption.add_css_class("touch-display");
        self.follows.borrow_mut().push(
            picture
                .bind_property("visible", &caption, "visible")
                .invert_boolean()
                .sync_create()
                .build(),
        );
        face.add_overlay(&caption);
        Some(face.upcast())
    }

    fn background(&self, model: &DeviceModel, art: &Art, keys: &[Art]) -> Option<gtk::Widget> {
        let pixels = model.keypad_background?.px;
        let size = fitted(pixels);
        let scale = f64::from(size.0) / f64::from(pixels.0);
        let face = face(size, &["preview-background"]);
        let openings = model
            .key_numbers()
            .filter_map(|key| {
                let (x, y, width, height) = model.key_on_background(key)?;
                let (left, top) = (scaled(x, scale), scaled(y, scale));
                let (width, height) = (scaled(width, scale), scaled(height, scale));
                let opening = surface((width, height), &["key-surface", "preview-key-window"]);
                place(
                    &opening,
                    vec![(
                        self.picture(art),
                        gdk::Rectangle::new(-left, -top, size.0, size.1),
                    )],
                );
                if let Some(own) = keys.get(usize::from(key) - 1) {
                    opening.add_overlay(&self.picture(own));
                }
                Some((opening, gdk::Rectangle::new(left, top, width, height)))
            })
            .collect();
        place(&face, openings);
        Some(face.upcast())
    }
}

/// The hardware of the selected control: a [`surface`] that is the preview's face.
fn face(size: (i32, i32), classes: &[&str]) -> gtk::Overlay {
    let face = surface(size, classes);
    face.add_css_class("preview-face");
    face
}

/// A piece of hardware of `size`, which clips what is drawn on it.
fn surface((width, height): (i32, i32), classes: &[&str]) -> gtk::Overlay {
    let base = GtkBox::new(Orientation::Vertical, 0);
    base.set_size_request(width, height);
    let face = gtk::Overlay::new();
    face.set_child(Some(&base));
    for class in classes {
        face.add_css_class(class);
    }
    face.set_overflow(gtk::Overflow::Hidden);
    face.set_halign(gtk::Align::Center);
    face.set_valign(gtk::Align::Center);
    // The pictures expand; the face keeps the size of its control.
    face.set_hexpand(false);
    face.set_vexpand(false);
    face
}

/// Draws each of `layers` over `face` at its rectangle, which may reach outside the face. Once
/// per face.
fn place(face: &gtk::Overlay, layers: Vec<(impl IsA<gtk::Widget>, gdk::Rectangle)>) {
    let layers: Vec<(gtk::Widget, gdk::Rectangle)> = layers
        .into_iter()
        .map(|(layer, rectangle)| (layer.upcast(), rectangle))
        .collect();
    for (layer, _) in &layers {
        face.add_overlay(layer);
    }
    face.connect_get_child_position(move |_, child| {
        layers
            .iter()
            .find(|(layer, _)| layer == child)
            .map(|(_, rectangle)| *rectangle)
    });
}

/// `pixels` of the device at its own size, or smaller to fit the panel, in the same shape.
fn fitted((width, height): (u32, u32)) -> (i32, i32) {
    let shown =
        i32::try_from(width).map_or(PREVIEW_MAX_WIDTH, |width| width.min(PREVIEW_MAX_WIDTH));
    (
        shown,
        scaled(height, f64::from(shown) / f64::from(width.max(1))),
    )
}

fn scaled(pixels: u32, scale: f64) -> i32 {
    (f64::from(pixels) * scale).round() as i32
}

/// A knob on its plate, with the icon and legend the deck preview shows.
fn dial(
    model: &DeviceModel,
    icon: Option<BindingIcon>,
    legend: Option<&str>,
) -> Option<gtk::Widget> {
    let layout = PreviewLayout::for_model(model);
    let deck_knob = layout.dial_rail.as_ref()?.dials.first()?.w;
    let knob = gtk::DrawingArea::builder()
        .content_width(KNOB_PX)
        .content_height(KNOB_PX)
        .halign(gtk::Align::Center)
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    knob.add_css_class("encoder");
    knob.add_css_class("preview-knob");
    if let Some(icon) = icon.filter(|icon| icon.shown_on_controls()) {
        // The object keeps the share of the knob it has on the deck.
        let size = f64::from(DIAL_OBJECT_PX) * f64::from(KNOB_PX) / f64::from(deck_knob);
        let painter = DevicePainter::default();
        knob.set_draw_func(move |knob, cairo, width, height| {
            let centre = (f64::from(width) / 2.0, f64::from(height) / 2.0);
            if let Err(error) = painter.paint(knob, cairo, icon, centre, size, icon.accent()) {
                eprintln!("Could not draw dial icon: {error}");
            }
        });
    }
    let plate = GtkBox::new(Orientation::Vertical, 8);
    for class in ["preview-face", "hardware-rail", "preview-plate"] {
        plate.add_css_class(class);
    }
    plate.set_size_request(PLATE_WIDTH, -1);
    plate.set_halign(gtk::Align::Center);
    plate.append(&knob);
    if let Some(text) = legend.filter(|text| !text.is_empty()) {
        let label = Label::new(Some(text));
        label.add_css_class("dial-legend");
        label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        label.set_max_width_chars(20);
        label.set_tooltip_text(Some(text));
        plate.append(&label);
    }
    Some(plate.upcast())
}

/// A round pad of key material, as the deck preview draws it.
fn touch_button() -> gtk::Widget {
    let pad = GtkBox::new(Orientation::Vertical, 0);
    pad.add_css_class("preview-face");
    pad.add_css_class("touch-button");
    pad.set_size_request(TOUCH_BUTTON_PX, TOUCH_BUTTON_PX);
    pad.set_halign(gtk::Align::Center);
    pad.upcast()
}
