//! The inline action picker of step 1: a search entry, filter chips and a grouped, bounded list.
//!
//! It is fed plain data ([`PickerData`]) and holds no store: choosing an entry reports its id
//! once and the caller decides what that means. The keyboard works from the search entry, where
//! the focus stays, as in a combo box: typing filters, Up/Down/PageUp/PageDown move the active
//! row, Enter chooses it, Escape clears the search and, with nothing to clear, reports a
//! cancel. The rows are not tab stops (the entry and the chips are), so a list of 150 entries
//! costs one Tab.
mod data;
mod layout;

pub(crate) use data::{DragProvider, EntryIcon, EntryTone, Group, PickerData, PickerEntry};

use super::{scroll, PICKER_LIST_HEIGHT};
use gtk::{glib, prelude::*, Box as GtkBox, Label, Orientation};
use layout::{Chip, Section};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

/// How far one notch of the wheel moves the chips that do not fit.
const CHIP_WHEEL_STEP: f64 = 48.0;

/// What hears the id of the chosen entry.
type Chosen = Rc<dyn Fn(&str)>;

/// A visible, choosable row of the list.
struct RowRef {
    entry: usize,
    row: gtk::ListBoxRow,
    grip: gtk::Image,
}

struct Inner {
    root: GtkBox,
    search: gtk::SearchEntry,
    chips: GtkBox,
    #[allow(dead_code)] // kept with the chips it scrolls
    chips_scroll: gtk::ScrolledWindow,
    list: gtk::ListBox,
    scroll: gtk::ScrolledWindow,
    empty: GtkBox,
    empty_text: Label,
    notice: Label,
    data: RefCell<PickerData>,
    chip: RefCell<Chip>,
    chip_buttons: RefCell<Vec<(Chip, gtk::ToggleButton)>>,
    rows: RefCell<Vec<RowRef>>,
    active: Cell<Option<usize>>,
    chosen: RefCell<Vec<Chosen>>,
    cancelled: RefCell<Vec<Rc<dyn Fn()>>>,
    drag: RefCell<Option<DragProvider>>,
    /// Set while the picker updates its own widgets, so they trigger nothing.
    quiet: Cell<bool>,
}

/// The searchable action list. Cheap to clone: clones share one picker.
///
/// Keep it (or a clone) for as long as its widget is shown: the widgets hold no strong reference
/// back, so once the last clone is gone the search and the rows stop answering.
#[derive(Clone)]
pub(crate) struct ActionPicker {
    inner: Rc<Inner>,
}

impl ActionPicker {
    pub(crate) fn new() -> Self {
        let root = GtkBox::new(Orientation::Vertical, 6);
        root.add_css_class("action-picker");
        let search = gtk::SearchEntry::builder()
            .placeholder_text("Search actions")
            .build();
        search.add_css_class("picker-search");
        search.update_property(&[gtk::accessible::Property::Label("Search actions")]);
        let chips = GtkBox::builder()
            .orientation(Orientation::Horizontal)
            .spacing(4)
            .accessible_role(gtk::AccessibleRole::RadioGroup)
            .build();
        chips.add_css_class("picker-chips");
        chips.update_property(&[gtk::accessible::Property::Label("Categories")]);
        let chips_scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Automatic)
            .vscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .child(&chips)
            .build();
        chips_scroll.add_css_class("picker-chips-scroll");
        chips_scroll.add_controller(sideways_wheel(&chips_scroll));
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::Single)
            .activate_on_single_click(true)
            .accessible_role(gtk::AccessibleRole::ListBox)
            .focusable(false)
            .build();
        list.add_css_class("picker-list");
        list.update_property(&[gtk::accessible::Property::Label("Actions")]);
        // The scrollbar takes its own room: an overlay one would cover the hints and grips.
        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vscrollbar_policy(gtk::PolicyType::Automatic)
            .overlay_scrolling(false)
            .propagate_natural_height(true)
            .max_content_height(PICKER_LIST_HEIGHT)
            .child(&list)
            .build();
        scroll.add_css_class("picker-scroll");
        scroll.set_overflow(gtk::Overflow::Hidden);
        let empty_text = Label::builder()
            .xalign(0.0)
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .build();
        empty_text.add_css_class("picker-empty-text");
        let clear = gtk::Button::with_label("Clear search");
        clear.add_css_class("picker-clear");
        clear.set_halign(gtk::Align::Start);
        let empty = GtkBox::new(Orientation::Vertical, 6);
        empty.add_css_class("picker-empty");
        empty.append(&empty_text);
        empty.append(&clear);
        empty.set_visible(false);
        let notice = Label::builder()
            .xalign(0.0)
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .accessible_role(gtk::AccessibleRole::Status)
            .visible(false)
            .build();
        notice.add_css_class("picker-notice");
        root.append(&search);
        root.append(&chips_scroll);
        root.append(&scroll);
        root.append(&empty);
        root.append(&notice);
        search.update_relation(&[gtk::accessible::Relation::Controls(&[
            list.upcast_ref::<gtk::Accessible>()
        ])]);

        let inner = Rc::new(Inner {
            root,
            search,
            chips,
            chips_scroll,
            list,
            scroll,
            empty,
            empty_text,
            notice,
            data: RefCell::default(),
            chip: RefCell::new(Chip::All),
            chip_buttons: RefCell::default(),
            rows: RefCell::default(),
            active: Cell::new(None),
            chosen: RefCell::default(),
            cancelled: RefCell::default(),
            drag: RefCell::default(),
            quiet: Cell::new(false),
        });
        Self::connect(&inner, &clear);
        let picker = Self { inner };
        picker.inner.rebuild();
        picker
    }

    fn connect(inner: &Rc<Inner>, clear: &gtk::Button) {
        let weak = Rc::downgrade(inner);
        inner.search.connect_changed(move |_| {
            if let Some(inner) = weak.upgrade() {
                if !inner.quiet.get() {
                    inner.rebuild();
                }
            }
        });
        let weak = Rc::downgrade(inner);
        inner.list.connect_row_activated(move |_, row| {
            let Some(inner) = weak.upgrade() else { return };
            let found = inner.rows.borrow().iter().position(|item| item.row == *row);
            if let Some(index) = found {
                inner.set_active(Some(index), false);
                inner.activate(index);
            }
        });
        let weak = Rc::downgrade(inner);
        clear.connect_clicked(move |_| {
            if let Some(inner) = weak.upgrade() {
                inner.search.set_text("");
                inner.search.grab_focus();
            }
        });
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(inner);
        keys.connect_key_pressed(move |_, key, _, _| {
            let Some(inner) = weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            if inner.press(key) {
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        });
        inner.search.add_controller(keys);
    }

    /// The picker's widget, to put in a step's content.
    pub(crate) fn widget(&self) -> &gtk::Widget {
        self.inner.root.upcast_ref()
    }

    /// Replaces what the picker lists. The search and the chip stay as the user left them, as
    /// far as they still apply.
    pub(crate) fn set_data(&self, data: PickerData) {
        let inner = &self.inner;
        *inner.data.borrow_mut() = data;
        let chips = layout::chips(&inner.data.borrow());
        if !chips.contains(&inner.chip.borrow()) {
            *inner.chip.borrow_mut() = Chip::All;
        }
        inner.build_chips(&chips);
        inner.rebuild();
    }

    /// The search entry's placeholder ("Search actions for Key 1").
    pub(crate) fn set_placeholder(&self, text: &str) {
        self.inner.search.set_placeholder_text(Some(text));
        self.inner
            .search
            .update_property(&[gtk::accessible::Property::Label(text)]);
    }

    /// Reports the id of the entry the user chose, once per choice. A disabled entry is never
    /// reported.
    pub(crate) fn connect_chosen(&self, handler: impl Fn(&str) + 'static) {
        self.inner.chosen.borrow_mut().push(Rc::new(handler));
    }

    /// Reports an Escape with nothing left to clear.
    pub(crate) fn connect_cancelled(&self, handler: impl Fn() + 'static) {
        self.inner.cancelled.borrow_mut().push(Rc::new(handler));
    }

    /// Makes the rows draggable: `provider` gives the content to drag for an entry id. Without
    /// one (the default) nothing can be dragged and no row shows a grip.
    pub(crate) fn set_drag_provider(&self, provider: Option<DragProvider>) {
        *self.inner.drag.borrow_mut() = provider;
        self.inner.show_grips();
    }

    /// Sets the search text, as if typed.
    #[cfg(test)]
    pub(crate) fn set_query(&self, text: &str) {
        self.inner.search.set_text(text);
    }

    #[cfg(test)]
    pub(crate) fn query(&self) -> String {
        self.inner.search.text().to_string()
    }

    /// Back to "All" with an empty search.
    pub(crate) fn reset(&self) {
        let inner = &self.inner;
        *inner.chip.borrow_mut() = Chip::All;
        inner.sync_chips();
        inner.quiet.set(true);
        inner.search.set_text("");
        inner.quiet.set(false);
        inner.rebuild();
    }

    /// Puts the cursor in the search entry.
    pub(crate) fn focus_search(&self) {
        self.inner.search.grab_focus();
    }
}

impl Inner {
    /// A key pressed in the search entry; `true` when the picker used it.
    fn press(&self, key: gtk::gdk::Key) -> bool {
        use gtk::gdk::Key;
        let step = match key {
            Key::Down => 1,
            Key::Up => -1,
            Key::Page_Down => 5,
            Key::Page_Up => -5,
            Key::Return | Key::KP_Enter | Key::ISO_Enter => {
                if let Some(index) = self.active.get() {
                    self.activate(index);
                }
                return true;
            }
            Key::Escape => {
                if self.search.text().is_empty() {
                    let handlers = self.cancelled.borrow().clone();
                    for handler in handlers {
                        handler();
                    }
                } else {
                    self.search.set_text("");
                }
                return true;
            }
            _ => return false,
        };
        let count = self.rows.borrow().len() as i32;
        if count == 0 {
            return true;
        }
        let from = self.active.get().map_or(-1, |index| index as i32);
        // Down from nothing lands on the first row; Up never leaves the list.
        let target = if from < 0 { 0 } else { from + step }.clamp(0, count - 1);
        self.set_active(Some(target as usize), true);
        true
    }

    /// Chooses row `index`: reports its entry, or says why it cannot be chosen.
    fn activate(&self, index: usize) {
        let entry = {
            let rows = self.rows.borrow();
            let Some(item) = rows.get(index) else { return };
            self.data.borrow().entries[item.entry].clone()
        };
        if let Some(reason) = entry.reason() {
            self.notice.set_text(&format!("{}: {reason}", entry.label));
            self.notice.set_visible(true);
            return;
        }
        self.notice.set_visible(false);
        let handlers = self.chosen.borrow().clone();
        for handler in handlers {
            handler(&entry.id);
        }
    }

    /// Marks row `index` as the active one (what Enter chooses) and, from the keyboard, scrolls
    /// it into view together with its heading when it is the first of its section.
    fn set_active(&self, index: Option<usize>, scroll_to: bool) {
        self.active.set(index);
        self.notice.set_visible(false);
        let rows = self.rows.borrow();
        let Some(item) = index.and_then(|index| rows.get(index)) else {
            self.list.unselect_all();
            self.search
                .reset_relation(gtk::AccessibleRelation::ActiveDescendant);
            return;
        };
        self.list.select_row(Some(&item.row));
        self.search
            .update_relation(&[gtk::accessible::Relation::ActiveDescendant(
                item.row.upcast_ref::<gtk::Accessible>(),
            )]);
        if scroll_to {
            let heading = item
                .row
                .prev_sibling()
                .filter(|sibling| sibling.has_css_class("picker-heading-row"));
            scroll::scroll_into_view(&self.scroll, &item.row, heading.as_ref());
        }
    }

    fn build_chips(self: &Rc<Self>, chips: &[Chip]) {
        while let Some(child) = self.chips.first_child() {
            self.chips.remove(&child);
        }
        let mut buttons: Vec<(Chip, gtk::ToggleButton)> = Vec::new();
        for chip in chips {
            let button = gtk::ToggleButton::builder()
                .label(chip.label())
                .accessible_role(gtk::AccessibleRole::Radio)
                .build();
            button.add_css_class("picker-chip");
            button.set_tooltip_text(Some(chip.label()));
            if let Some((_, first)) = buttons.first() {
                button.set_group(Some(first));
            }
            let weak = Rc::downgrade(self);
            let chip = chip.clone();
            let for_signal = chip.clone();
            button.connect_toggled(move |button| {
                let Some(inner) = weak.upgrade() else { return };
                if inner.quiet.get() || !button.is_active() {
                    return;
                }
                *inner.chip.borrow_mut() = for_signal.clone();
                inner.sync_chips();
                inner.rebuild();
            });
            self.chips.append(&button);
            buttons.push((chip, button));
        }
        *self.chip_buttons.borrow_mut() = buttons;
        self.sync_chips();
    }

    /// Shows the chosen chip as pressed.
    fn sync_chips(&self) {
        let was_quiet = self.quiet.replace(true);
        let chosen = self.chip.borrow().clone();
        for (chip, button) in self.chip_buttons.borrow().iter() {
            let on = *chip == chosen;
            button.set_active(on);
            button.update_state(&[gtk::accessible::State::Checked(if on {
                gtk::AccessibleTristate::True
            } else {
                gtk::AccessibleTristate::False
            })]);
        }
        self.quiet.set(was_quiet);
    }

    /// Lays the list out again for the search text and the chip.
    fn rebuild(self: &Rc<Self>) {
        let query = self.search.text().to_string();
        let chip = self.chip.borrow().clone();
        let sections = layout::layout(&self.data.borrow(), &query, &chip);
        self.search
            .reset_relation(gtk::AccessibleRelation::ActiveDescendant);
        while let Some(child) = self.list.first_child() {
            self.list.remove(&child);
        }
        let mut rows = Vec::new();
        {
            let data = self.data.borrow();
            let total: usize = sections.iter().map(|section| section.rows.len()).sum();
            for section in &sections {
                self.list.append(&heading_row(&section.title));
                for &entry in &section.rows {
                    let built = self.build_row(&data.entries[entry], section, entry);
                    built.row.update_relation(&[
                        gtk::accessible::Relation::PosInSet(rows.len() as i32 + 1),
                        gtk::accessible::Relation::SetSize(total as i32),
                    ]);
                    self.list.append(&built.row);
                    rows.push(built);
                }
            }
        }
        let found = !rows.is_empty();
        *self.rows.borrow_mut() = rows;
        self.scroll.set_visible(found);
        self.empty.set_visible(!found);
        if !found {
            self.empty_text.set_text(&self.empty_message(&query, &chip));
            // With nothing typed there is nothing to clear.
            if let Some(clear) = self.empty.last_child() {
                clear.set_visible(!query.trim().is_empty());
            }
        }
        self.scroll.vadjustment().set_value(0.0);
        // Enter chooses the first entry that can be chosen; with none, the first row.
        let first = {
            let rows = self.rows.borrow();
            let data = self.data.borrow();
            rows.iter()
                .position(|item| data.entries[item.entry].is_enabled())
                .or((!rows.is_empty()).then_some(0))
        };
        self.set_active(first, false);
    }

    fn empty_message(&self, query: &str, chip: &Chip) -> String {
        let query = query.trim();
        if query.is_empty() {
            return "There are no actions to choose from.".to_owned();
        }
        match chip {
            Chip::All => format!("No action matches “{query}”."),
            chip => format!("No action matches “{query}” in {}.", chip.label()),
        }
    }

    fn build_row(self: &Rc<Self>, entry: &PickerEntry, section: &Section, index: usize) -> RowRef {
        let row = gtk::ListBoxRow::builder()
            .accessible_role(gtk::AccessibleRole::Option)
            .focusable(false)
            .build();
        row.add_css_class("picker-row");
        let enabled = entry.is_enabled();
        if !enabled {
            row.add_css_class("picker-disabled");
        }
        let line = GtkBox::new(Orientation::Horizontal, 10);
        let icon = GtkBox::new(Orientation::Horizontal, 0);
        icon.add_css_class("picker-icon");
        icon.set_valign(gtk::Align::Center);
        if let Some(tone) = entry.tone.class() {
            icon.add_css_class(tone);
        }
        match &entry.icon {
            EntryIcon::None => {}
            EntryIcon::Named(name) => {
                let image = gtk::Image::from_icon_name(name);
                image.set_pixel_size(16);
                icon.append(&image);
            }
            EntryIcon::Widget(build) => icon.append(&build()),
        }
        line.append(&icon);
        let text = GtkBox::new(Orientation::Vertical, 1);
        text.set_hexpand(true);
        text.set_valign(gtk::Align::Center);
        let name = Label::new(Some(&entry.label));
        name.add_css_class("picker-name");
        name.set_xalign(0.0);
        name.set_ellipsize(gtk::pango::EllipsizeMode::End);
        text.append(&name);
        // A disabled entry says why under its name, where it can be read without hovering.
        let second = entry.reason().or(entry.detail.as_deref());
        if let Some(second) = second {
            let detail = Label::new(Some(second));
            detail.add_css_class("picker-detail");
            if !enabled {
                detail.add_css_class("picker-reason");
            }
            detail.set_xalign(0.0);
            detail.set_ellipsize(gtk::pango::EllipsizeMode::End);
            text.append(&detail);
        }
        line.append(&text);
        if section.shows_group() {
            let title = entry.group.title();
            let hint = Label::new(Some(&title));
            hint.add_css_class("picker-hint");
            hint.set_ellipsize(gtk::pango::EllipsizeMode::End);
            hint.set_max_width_chars(14);
            hint.set_tooltip_text(Some(&title));
            line.append(&hint);
        }
        let grip = gtk::Image::from_icon_name("list-drag-handle-symbolic");
        grip.add_css_class("picker-grip");
        grip.set_visible(false);
        line.append(&grip);
        row.set_child(Some(&line));
        let tooltip = match second {
            Some(second) => format!("{}\n{second}", entry.label),
            None => entry.label.clone(),
        };
        row.set_tooltip_text(Some(&tooltip));
        row.update_property(&[
            gtk::accessible::Property::Label(&entry.label),
            gtk::accessible::Property::Description(second.unwrap_or_default()),
        ]);
        if !enabled {
            row.update_state(&[gtk::accessible::State::Disabled(true)]);
        }
        let source = gtk::DragSource::builder()
            .actions(gtk::gdk::DragAction::COPY)
            .build();
        let (weak, id) = (Rc::downgrade(self), entry.id.clone());
        source.connect_prepare(move |_, _, _| {
            let inner = weak.upgrade()?;
            if !enabled {
                return None;
            }
            let provider = inner.drag.borrow().clone()?;
            provider(&id)
        });
        let preview = row.downgrade();
        source.connect_drag_begin(move |source, _| {
            if let Some(row) = preview.upgrade() {
                source.set_icon(Some(&gtk::WidgetPaintable::new(Some(&row))), 16, 16);
            }
        });
        row.add_controller(source);
        let built = RowRef {
            entry: index,
            row,
            grip,
        };
        self.show_grip(&built, enabled);
        built
    }

    fn show_grip(&self, item: &RowRef, enabled: bool) {
        item.grip
            .set_visible(enabled && self.drag.borrow().is_some());
    }

    /// Shows a grip on the rows that can be dragged, while there is a drag provider.
    fn show_grips(&self) {
        let data = self.data.borrow();
        for item in self.rows.borrow().iter() {
            self.show_grip(item, data.entries[item.entry].is_enabled());
        }
    }
}

/// Lets a plain (vertical) wheel reach the chips that do not fit the row. At either end the
/// wheel goes on to the scroller around the picker.
fn sideways_wheel(scroll: &gtk::ScrolledWindow) -> gtk::EventControllerScroll {
    let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
    let scroll = scroll.downgrade();
    wheel.connect_scroll(move |_, _, dy| {
        let Some(scroll) = scroll.upgrade() else {
            return glib::Propagation::Proceed;
        };
        let adjustment = scroll.hadjustment();
        let before = adjustment.value();
        adjustment.set_value(before + dy * CHIP_WHEEL_STEP);
        if (adjustment.value() - before).abs() < 0.5 {
            glib::Propagation::Proceed
        } else {
            glib::Propagation::Stop
        }
    });
    wheel
}

/// A group heading: a row the keyboard and the pointer pass over.
fn heading_row(title: &str) -> gtk::ListBoxRow {
    let row = gtk::ListBoxRow::builder()
        .selectable(false)
        .activatable(false)
        .focusable(false)
        .build();
    row.add_css_class("picker-heading-row");
    let label = Label::builder()
        .label(title.to_uppercase())
        .xalign(0.0)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .accessible_role(gtk::AccessibleRole::Heading)
        .build();
    label.add_css_class("picker-group");
    label.set_tooltip_text(Some(title));
    label.update_property(&[gtk::accessible::Property::Label(title)]);
    row.set_child(Some(&label));
    row
}
