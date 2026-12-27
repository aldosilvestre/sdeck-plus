//! Binding vocabulary icons as GTK widgets: a themed drawing area and a
//! string dropdown whose rows carry one icon each.
use gtk::{cairo, glib, prelude::*, Box as GtkBox, Image, Label, Orientation};
use sdeck_plus::binding_icons::{self, BindingIcon};
use sdeck_plus::device_model::DeviceModel;
use sdeck_plus::layers::SectionSpan;
use sdeck_plus::local_artwork::ArtworkTarget;
use sdeck_plus::preview_layout::DIAL_OBJECT_PX;
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
};

/// A binding vocabulary icon drawn in the widget's own foreground color, so
/// it follows the light and dark palettes. It is decorative: the adjacent
/// label carries the accessible name.
pub(crate) fn binding_icon(icon: BindingIcon) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::builder()
        .content_width(16)
        .content_height(16)
        .valign(gtk::Align::Center)
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    area.add_css_class("binding-icon");
    set_binding_icon(&area, icon);
    area
}

/// Dial icons sit on the device preview, so they are drawn like keys and touch
/// sections draw theirs: the realistic object in the icon's own family colours
/// (no plate), [`DIAL_OBJECT_PX`] across and centred in the knob-sized box the
/// widget is. Every other icon is a line glyph in the theme foreground, at the
/// widget's size.
pub(crate) fn set_binding_icon(area: &gtk::DrawingArea, icon: BindingIcon) {
    area.set_widget_name(icon.id());
    let painter = DevicePainter::default();
    area.set_draw_func(move |area, cairo, width, height| {
        // GTK 4.8 has no Widget::color(); the style context gives the same ink.
        #[allow(deprecated)]
        let color = area.style_context().color();
        let dial = area.has_css_class("dial-icon");
        let ink = if dial {
            icon.accent()
        } else {
            (
                f64::from(color.red()),
                f64::from(color.green()),
                f64::from(color.blue()),
                f64::from(color.alpha()),
            )
        };
        let mut size = f64::from(width.min(height));
        if dial {
            size = size.min(f64::from(DIAL_OBJECT_PX));
        }
        let center = (f64::from(width) / 2.0, f64::from(height) / 2.0);
        if let Err(error) = painter.paint(area, cairo, icon, center, size, ink) {
            eprintln!("Could not draw binding icon: {error}");
        }
    });
    area.queue_draw();
}

/// Paints the realistic icons of one widget from a picture at the pixels the
/// widget covers on screen, so what GTK replays on every redraw is that picture
/// and not the icon's drawing, which costs many times as much to replay. GTK
/// replays it under a new transform of the widget's parents (the preview's
/// scale) without calling the draw function, so the painter watches the frames
/// and asks for a new picture when the pixels change.
#[derive(Default)]
pub(crate) struct DevicePainter {
    watch: RefCell<Option<Watch>>,
}

/// The painter's handler on the frames of a window, until it is dropped with
/// the draw function that holds it.
struct Watch {
    clock: gtk::gdk::FrameClock,
    handler: Option<glib::SignalHandlerId>,
    /// The pixels the widget's picture was painted for.
    painted: Rc<Cell<Pixels>>,
}

impl Drop for Watch {
    fn drop(&mut self) {
        if let Some(handler) = self.handler.take() {
            self.clock.disconnect(handler);
        }
    }
}

/// Where the units of a widget fall on the screen's pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Pixels {
    /// Pixels to a unit.
    scale: f64,
    /// Where the widget's origin lies between two pixels, across and down.
    phase: (f64, f64),
}

impl Pixels {
    /// `None` for a widget that is in no window.
    fn of(widget: &gtk::DrawingArea) -> Option<Self> {
        let native = widget.native()?;
        let surface = native.surface()?;
        // The surface's fractional scale, where GTK has one (4.12 on).
        let screen = if surface.find_property("scale").is_some() {
            surface.property::<f64>("scale")
        } else {
            f64::from(surface.scale_factor())
        };
        let at = |x| widget.compute_point(&native, &gtk::graphene::Point::new(x, 0.0));
        let (origin, along) = (at(0.0)?, at(1000.0)?);
        let scale = screen * f64::from(along.x() - origin.x()) / 1000.0;
        let (left, top) = native.surface_transform();
        // To cairo's own 256th of a pixel.
        let phase = |position: f64| {
            let steps = (position * screen * 256.0).round();
            steps.rem_euclid(256.0) / 256.0
        };
        (scale.is_finite() && scale > 0.0).then(|| Self {
            scale,
            phase: (
                phase(f64::from(origin.x()) + left),
                phase(f64::from(origin.y()) + top),
            ),
        })
    }
}

impl DevicePainter {
    /// [`binding_icons::paint`] in the draw function of `area`.
    ///
    /// # Errors
    /// Returns cairo drawing failures.
    pub(crate) fn paint(
        &self,
        area: &gtk::DrawingArea,
        cairo: &cairo::Context,
        icon: BindingIcon,
        center: (f64, f64),
        size: f64,
        ink: binding_icons::Ink,
    ) -> Result<(), cairo::Error> {
        // Line glyphs are cheap to replay, and drawn as ever.
        let pixels = (size >= binding_icons::REALISTIC_MIN_PX)
            .then(|| Pixels::of(area))
            .flatten();
        let Some(pixels) = pixels else {
            return binding_icons::paint(cairo, icon, center, size, ink);
        };
        self.follow(area, pixels);
        let Pixels { scale, phase } = pixels;
        let across = (f64::from(area.width()) * scale + phase.0).ceil();
        let down = (f64::from(area.height()) * scale + phase.1).ceil();
        let picture =
            cairo::ImageSurface::create(cairo::Format::ARgb32, across as i32, down as i32)?;
        picture.set_device_scale(scale, scale);
        picture.set_device_offset(phase.0, phase.1);
        binding_icons::paint(&cairo::Context::new(&picture)?, icon, center, size, ink)?;
        // Its pixels then lie on the screen's, one for one.
        picture.set_device_offset(0.0, 0.0);
        cairo.save()?;
        let painted = cairo
            .set_source_surface(&picture, -phase.0 / scale, -phase.1 / scale)
            .and_then(|()| cairo.paint());
        cairo.restore()?;
        painted
    }

    /// Have `area` draw again once its pixels are no longer `painted`.
    fn follow(&self, area: &gtk::DrawingArea, painted: Pixels) {
        let Some(clock) = area.frame_clock() else {
            return;
        };
        let mut watch = self.watch.borrow_mut();
        if let Some(watch) = watch.as_ref().filter(|watch| watch.clock == clock) {
            watch.painted.set(painted);
            return;
        }
        let painted = Rc::new(Cell::new(painted));
        // After the window's own handler, so parents are allocated by now and
        // the new picture is part of this same frame.
        let handler = clock.connect_layout(glib::clone!(
            #[weak]
            area,
            #[strong]
            painted,
            move |_| {
                let moved = area.is_mapped()
                    && Pixels::of(&area).is_some_and(|pixels| pixels != painted.get());
                if moved {
                    area.queue_draw();
                }
            }
        ));
        *watch = Some(Watch {
            clock,
            handler: Some(handler),
            painted,
        });
    }
}

/// An icon for each row position of a dropdown.
pub(crate) type RowIcon = Rc<dyn Fn(u32) -> BindingIcon>;

/// Show `icon_for(position)` beside each row of a string dropdown, in the
/// closed button and in its menu. Menu rows keep GTK's check mark on the
/// selected entry; names and accessibility come from the row's label.
pub(crate) fn icon_dropdown(
    picker: &gtk::DropDown,
    icon_for: impl Fn(u32) -> BindingIcon + 'static,
) {
    let icon_for: RowIcon = Rc::new(icon_for);
    icon_dropdown_with(picker, icon_for.clone(), icon_for);
}

/// Like [`icon_dropdown`], with a separate icon for the closed button.
pub(crate) fn icon_dropdown_with(picker: &gtk::DropDown, closed: RowIcon, menu: RowIcon) {
    picker.set_factory(Some(&icon_row_factory(picker, closed, false)));
    picker.set_list_factory(Some(&icon_row_factory(picker, menu, true)));
}

/// Redraw the closed button's icon, for example when what the selected row
/// stands for changes without a new selection.
pub(crate) fn set_closed_icon(picker: &gtk::DropDown, icon: BindingIcon) {
    let Some(button) = picker.first_child() else {
        return;
    };
    let mut pending = vec![button];
    while let Some(widget) = pending.pop() {
        if let Some(area) = widget.downcast_ref::<gtk::DrawingArea>() {
            if area.has_css_class("binding-icon") {
                set_binding_icon(area, icon);
                return;
            }
        }
        let mut child = widget.first_child();
        while let Some(next) = child {
            child = next.next_sibling();
            pending.push(next);
        }
    }
}

fn icon_row_factory(
    picker: &gtk::DropDown,
    icon_for: RowIcon,
    menu: bool,
) -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    if menu {
        follow_selection(&factory, picker);
    }
    factory.connect_setup(move |_, object| {
        let Some(item) = object.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let row = GtkBox::new(Orientation::Horizontal, 8);
        row.add_css_class("icon-row");
        row.append(&binding_icon(BindingIcon::Generic));
        let label = Label::new(None);
        label.set_xalign(0.0);
        // A long name never widens the closed button and its panel;
        // the menu shows it whole.
        if !menu {
            label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        }
        row.append(&label);
        if menu {
            row.append(&check_mark());
        }
        item.set_child(Some(&row));
    });
    factory.connect_bind(move |_, object| {
        let Some(item) = object.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let Some(row) = item.child() else {
            return;
        };
        let text = item
            .item()
            .and_downcast::<gtk::StringObject>()
            .map(|value| value.string().to_string())
            .unwrap_or_default();
        if let Some(icon) = row.first_child().and_downcast::<gtk::DrawingArea>() {
            set_binding_icon(&icon, icon_for(item.position()));
        }
        let label = row.first_child().and_then(|icon| icon.next_sibling());
        if let Some(label) = label.and_downcast::<Label>() {
            label.set_text(&text);
        }
    });
    factory
}

/// The mark a menu row ends with, shown while the row is the selected entry.
fn check_mark() -> Image {
    let check = Image::from_icon_name("object-select-symbolic");
    check.set_opacity(0.0);
    check
}

/// Keep the check mark of each bound row of `factory` in step with `picker`'s selection, as
/// GTK's own drop-down factory does: a row listens while it is bound and no longer. A handler
/// left on the drop-down for every row ever built made each selection slower than the last.
fn follow_selection(factory: &gtk::SignalListItemFactory, picker: &gtk::DropDown) {
    let listening: Rc<RefCell<HashMap<gtk::ListItem, glib::SignalHandlerId>>> = Rc::default();
    let release = glib::clone!(
        #[strong]
        listening,
        #[weak]
        picker,
        move |object: &glib::Object| {
            let Some(item) = object.downcast_ref::<gtk::ListItem>() else {
                return;
            };
            let handler = listening.borrow_mut().remove(item);
            if let Some(handler) = handler {
                picker.disconnect(handler);
            }
        }
    );
    factory.connect_bind(glib::clone!(
        #[strong]
        release,
        #[weak]
        picker,
        move |_, object| {
            let Some(item) = object.downcast_ref::<gtk::ListItem>() else {
                return;
            };
            release(object);
            let Some(check) = item
                .child()
                .and_then(|row| row.last_child())
                .and_downcast::<Image>()
            else {
                return;
            };
            sync_check(item, &check, &picker);
            let handler = picker.connect_selected_notify(glib::clone!(
                #[weak]
                item,
                #[weak]
                check,
                move |picker| sync_check(&item, &check, picker)
            ));
            listening.borrow_mut().insert(item.clone(), handler);
        }
    ));
    factory.connect_unbind(glib::clone!(
        #[strong]
        release,
        move |_, object| release(object)
    ));
    factory.connect_teardown(move |_, object| release(object));
}

fn sync_check(item: &gtk::ListItem, check: &Image, picker: &gtk::DropDown) {
    let selected = item.item().is_some() && item.position() == picker.selected();
    check.set_opacity(if selected { 1.0 } else { 0.0 });
}

/// A compact badge for one strip gesture: the gesture glyph, then its
/// action's icon. Default behavior (unbound swipe paging) is dimmed.
pub(crate) fn gesture_badge(
    gesture: BindingIcon,
    action: BindingIcon,
    description: &str,
    default: bool,
) -> GtkBox {
    let badge = GtkBox::new(Orientation::Horizontal, 2);
    badge.add_css_class("gesture-badge");
    if default {
        badge.add_css_class("default");
    }
    for icon in [gesture, action] {
        let area = binding_icon(icon);
        area.set_content_width(11);
        area.set_content_height(11);
        badge.append(&area);
    }
    badge.set_tooltip_text(Some(description));
    badge.update_property(&[gtk::accessible::Property::Label(description)]);
    badge
}

/// The destinations the picker lists, in order; they follow the shown model.
pub(crate) type Targets = Rc<dyn Fn() -> Vec<ArtworkTarget>>;
/// The assigned action of an artwork target: its icon and summary.
pub(crate) type TargetAction = Rc<dyn Fn(ArtworkTarget) -> Option<(BindingIcon, String)>>;

/// The model whose keys and sections the target markers map, and the merged
/// sections of the shown touch page, each drawn as one cell.
pub(crate) type Model = Rc<dyn Fn() -> (&'static DeviceModel, Vec<SectionSpan>)>;

/// A target marker (mini map of keys and strip with this control filled),
/// drawn in the theme foreground like [`binding_icon`].
fn target_marker(target: ArtworkTarget, model: &Model) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::builder()
        .content_width(26)
        .content_height(22)
        .valign(gtk::Align::Center)
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    area.add_css_class("target-marker");
    set_target_marker(&area, target, model.clone());
    area
}

fn set_target_marker(area: &gtk::DrawingArea, target: ArtworkTarget, model: Model) {
    area.set_widget_name(&binding_icons::target_marker_id(target));
    area.set_draw_func(move |area, cairo, width, height| {
        #[allow(deprecated)]
        let color = area.style_context().color();
        let ink = (
            f64::from(color.red()),
            f64::from(color.green()),
            f64::from(color.blue()),
            f64::from(color.alpha()),
        );
        // The map spans about 23x20 grid units: fit both directions.
        let size = (f64::from(width) * 24.0 / 23.0).min(f64::from(height) * 24.0 / 20.0);
        let center = (f64::from(width) / 2.0, f64::from(height) / 2.0);
        let (shown, merged) = model();
        if let Err(error) =
            binding_icons::paint_target_merged(shown, &merged, cairo, target, center, size, ink)
        {
            eprintln!("Could not draw artwork target marker: {error}");
        }
    });
    area.queue_draw();
}

/// Artwork targets with a marker before each name; menu rows also show the
/// target's assigned action icon after the name, read again whenever the
/// menu opens so saved bindings appear without rebuilding the list.
pub(crate) fn target_dropdown(
    picker: &gtk::DropDown,
    targets: Targets,
    action: TargetAction,
    model: Model,
) {
    for menu in [false, true] {
        let factory = gtk::SignalListItemFactory::new();
        if menu {
            follow_selection(&factory, picker);
        }
        let setup_action = action.clone();
        let setup_targets = targets.clone();
        let setup_model = model.clone();
        let bind_model = model.clone();
        let bind_targets = targets.clone();
        factory.connect_setup(move |_, object| {
            let Some(item) = object.downcast_ref::<gtk::ListItem>() else {
                return;
            };
            let row = GtkBox::new(Orientation::Horizontal, 8);
            row.add_css_class("icon-row");
            row.append(&target_marker(ArtworkTarget::Keypad(1), &setup_model));
            let label = Label::new(None);
            label.set_xalign(0.0);
            // As in `icon_row_factory`: the closed button never widens its panel.
            if !menu {
                label.set_ellipsize(gtk::pango::EllipsizeMode::End);
            }
            row.append(&label);
            if menu {
                label.set_hexpand(true);
                let assigned = binding_icon(BindingIcon::Generic);
                assigned.add_css_class("target-action");
                assigned.set_visible(false);
                row.append(&assigned);
                row.append(&check_mark());
                let weak_item = item.downgrade();
                let action = setup_action.clone();
                let targets = setup_targets.clone();
                row.connect_map(move |_| {
                    if let Some(item) = weak_item.upgrade() {
                        sync_target_action(&item, &assigned, &targets, &action);
                    }
                });
            }
            item.set_child(Some(&row));
        });
        let bind_action = action.clone();
        factory.connect_bind(move |_, object| {
            let Some(item) = object.downcast_ref::<gtk::ListItem>() else {
                return;
            };
            let Some(row) = item.child() else {
                return;
            };
            let Some(target) = bind_targets().get(item.position() as usize).copied() else {
                return;
            };
            if let Some(marker) = row.first_child().and_downcast::<gtk::DrawingArea>() {
                set_target_marker(&marker, target, bind_model.clone());
            }
            let label = row.first_child().and_then(|marker| marker.next_sibling());
            if let Some(label) = label.clone().and_downcast::<Label>() {
                label.set_text(
                    &item
                        .item()
                        .and_downcast::<gtk::StringObject>()
                        .map(|value| value.string().to_string())
                        .unwrap_or_default(),
                );
            }
            let assigned = label.and_then(|label| label.next_sibling());
            if let Some(area) = assigned.and_downcast::<gtk::DrawingArea>() {
                sync_target_action(item, &area, &bind_targets, &bind_action);
            }
        });
        if menu {
            picker.set_list_factory(Some(&factory));
        } else {
            picker.set_factory(Some(&factory));
        }
    }
}

fn sync_target_action(
    item: &gtk::ListItem,
    area: &gtk::DrawingArea,
    targets: &Targets,
    action: &TargetAction,
) {
    let assigned = targets()
        .get(item.position() as usize)
        .and_then(|target| action(*target));
    match assigned {
        Some((icon, summary)) => {
            set_binding_icon(area, icon);
            area.set_tooltip_text(Some(&summary));
            area.set_visible(true);
        }
        None => area.set_visible(false),
    }
}
