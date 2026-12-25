//! The font family field: a button that opens a searchable list of the families the key
//! renderer can use, in a popover. The search entry keeps the keyboard: typing filters,
//! Up/Down move through the list, Enter chooses and Escape closes.
use gtk::{glib, prelude::*, Box as GtkBox, Image, Label, Orientation};
use std::{cell::RefCell, rc::Rc};

/// The tallest the list grows before it scrolls.
const LIST_HEIGHT: i32 = 240;
/// The popover's width; a longer family name ellipsizes.
const LIST_WIDTH: i32 = 240;

/// What hears that the user chose another family.
type Chosen = Rc<dyn Fn()>;

struct Inner {
    button: gtk::MenuButton,
    name: Label,
    popover: gtk::Popover,
    search: gtk::SearchEntry,
    /// Every family, filled the first time the list opens.
    families: gtk::StringList,
    filter: gtk::StringFilter,
    /// The families that match the search, one of them selected.
    selection: gtk::SingleSelection,
    list: gtk::ListView,
    empty: Label,
    family: RefCell<String>,
    handler: RefCell<Option<Chosen>>,
}

pub(super) struct FontField(Rc<Inner>);

/// The families of the font map the key pictures are drawn with, by name.
fn installed() -> Vec<String> {
    use gtk::pango::prelude::{FontFamilyExt, FontMapExt};
    let mut names: Vec<String> = pangocairo::FontMap::default()
        .list_families()
        .iter()
        .map(|family| family.name().to_string())
        .collect();
    names.sort_by_cached_key(|name| name.to_lowercase());
    names.dedup();
    names
}

/// A row of the list: the family's name, cut short when it is very long.
fn rows() -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(|_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let label = Label::new(None);
        label.set_xalign(0.0);
        label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        item.set_child(Some(&label));
    });
    factory.connect_bind(|_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let (Some(label), Some(name)) = (
            item.child().and_downcast::<Label>(),
            item.item().and_downcast::<gtk::StringObject>(),
        ) else {
            return;
        };
        label.set_text(&name.string());
        label.set_tooltip_text(Some(&name.string()));
    });
    factory
}

impl FontField {
    pub(super) fn new() -> Self {
        let name = Label::builder()
            .xalign(0.0)
            .hexpand(true)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .max_width_chars(18)
            .build();
        name.add_css_class("text-options-font-name");
        let line = GtkBox::new(Orientation::Horizontal, 6);
        line.append(&name);
        line.append(&Image::from_icon_name("pan-down-symbolic"));

        let search = gtk::SearchEntry::builder()
            .placeholder_text("Search fonts")
            .build();
        search.update_property(&[gtk::accessible::Property::Label("Search fonts")]);
        let families = gtk::StringList::new(&[]);
        let filter = gtk::StringFilter::new(Some(gtk::PropertyExpression::new(
            gtk::StringObject::static_type(),
            None::<gtk::Expression>,
            "string",
        )));
        filter.set_match_mode(gtk::StringFilterMatchMode::Substring);
        filter.set_ignore_case(true);
        let matching = gtk::FilterListModel::new(Some(families.clone()), Some(filter.clone()));
        let selection = gtk::SingleSelection::new(Some(matching));
        let list = gtk::ListView::new(Some(selection.clone()), Some(rows()));
        list.set_single_click_activate(true);
        list.update_property(&[gtk::accessible::Property::Label("Fonts")]);
        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vscrollbar_policy(gtk::PolicyType::Automatic)
            .propagate_natural_height(true)
            .max_content_height(LIST_HEIGHT)
            .child(&list)
            .build();
        let empty = Label::new(Some("No font matches"));
        empty.set_xalign(0.0);
        empty.add_css_class("text-options-note");
        empty.add_css_class("text-options-fonts-empty");
        empty.set_visible(false);
        let content = GtkBox::new(Orientation::Vertical, 6);
        content.set_size_request(LIST_WIDTH, -1);
        content.append(&search);
        content.append(&empty);
        content.append(&scroll);
        let popover = gtk::Popover::new();
        popover.set_has_arrow(false);
        popover.add_css_class("text-options-fonts");
        popover.update_property(&[gtk::accessible::Property::Label("Choose a font")]);
        popover.set_child(Some(&content));

        let button = gtk::MenuButton::builder().popover(&popover).build();
        button.set_child(Some(&line));
        button.set_hexpand(true);
        button.add_css_class("text-options-font");

        let inner = Rc::new(Inner {
            button,
            name,
            popover,
            search,
            families,
            filter,
            selection,
            list,
            empty,
            family: RefCell::default(),
            handler: RefCell::default(),
        });
        Inner::connect(&inner);
        Self(inner)
    }

    pub(super) fn widget(&self) -> &gtk::MenuButton {
        &self.0.button
    }

    pub(super) fn get(&self) -> String {
        self.0.family.borrow().clone()
    }

    /// Shows `family` as the one in use, installed here or not, and closes the list. Reports
    /// nothing.
    pub(super) fn set(&self, family: &str) {
        self.0.popover.popdown();
        self.0.show(family);
    }

    /// Hears each change the user makes (never one made by [`Self::set`]).
    pub(super) fn connect_chosen(&self, handler: impl Fn() + 'static) {
        self.0.handler.replace(Some(Rc::new(handler)));
    }
}

impl Inner {
    fn connect(inner: &Rc<Self>) {
        let weak = Rc::downgrade(inner);
        inner.popover.connect_show(move |_| {
            if let Some(inner) = weak.upgrade() {
                inner.open();
            }
        });
        let weak = Rc::downgrade(inner);
        inner.search.connect_changed(move |search| {
            if let Some(inner) = weak.upgrade() {
                let text = search.text();
                inner
                    .filter
                    .set_search((!text.is_empty()).then_some(text.as_str()));
                inner.select(0);
                inner.empty.set_visible(inner.selection.n_items() == 0);
            }
        });
        let weak = Rc::downgrade(inner);
        inner.search.connect_activate(move |_| {
            if let Some(inner) = weak.upgrade() {
                inner.choose(inner.selection.selected());
            }
        });
        let weak = Rc::downgrade(inner);
        inner.list.connect_activate(move |_, position| {
            if let Some(inner) = weak.upgrade() {
                inner.choose(position);
            }
        });
        let keys = gtk::EventControllerKey::new();
        keys.set_name(Some("text-options-font-keys"));
        // Before the entry, which would move its own cursor with Up and Down.
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(inner);
        keys.connect_key_pressed(move |_, key, _, _| {
            let Some(inner) = weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            let selected = inner.selection.selected();
            match key {
                gtk::gdk::Key::Up => inner.select(selected.saturating_sub(1)),
                gtk::gdk::Key::Down => inner.select(selected.saturating_add(1)),
                gtk::gdk::Key::Escape => inner.popover.popdown(),
                _ => return glib::Propagation::Proceed,
            }
            glib::Propagation::Stop
        });
        inner.search.add_controller(keys);
    }

    /// Readies the list as it opens: every family, the one in use selected and in view.
    fn open(&self) {
        if self.families.n_items() == 0 {
            for family in installed() {
                self.families.append(&family);
            }
        }
        self.search.set_text("");
        let family = self.family.borrow().clone();
        let current = (0..self.selection.n_items()).find(|&position| {
            self.name_at(position)
                .is_some_and(|name| name.as_str() == family)
        });
        self.select(current.unwrap_or(0));
        self.search.grab_focus();
    }

    /// Selects the family at `position` (or the last one) and scrolls to it.
    fn select(&self, position: u32) {
        let Some(last) = self.selection.n_items().checked_sub(1) else {
            return;
        };
        let position = position.min(last);
        self.selection.set_selected(position);
        // GTK 4.8's `ListView` has no `scroll_to`; this is its action for it.
        if let Err(error) = self
            .list
            .activate_action("list.scroll-to-item", Some(&position.to_variant()))
        {
            eprintln!("Could not scroll the font list: {error}");
        }
    }

    fn name_at(&self, position: u32) -> Option<glib::GString> {
        self.selection
            .item(position)
            .and_downcast::<gtk::StringObject>()
            .map(|name| name.string())
    }

    /// The user chose the family at `position`; with nothing there, nothing happens.
    fn choose(&self, position: u32) {
        let Some(family) = self.name_at(position) else {
            return;
        };
        self.popover.popdown();
        if self.family.borrow().as_str() == family.as_str() {
            return;
        }
        self.show(&family);
        let handler = self.handler.borrow().clone();
        if let Some(handler) = handler {
            handler();
        }
    }

    fn show(&self, family: &str) {
        family.clone_into(&mut self.family.borrow_mut());
        self.name.set_text(family);
        self.name.set_tooltip_text(Some(family));
        self.button
            .update_property(&[gtk::accessible::Property::Label(&format!("Font: {family}"))]);
    }
}
