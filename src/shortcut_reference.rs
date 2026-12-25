//! Discoverable, read-only reference for the physical shortcut parser: a searchable popover
//! beside the "Key names and aliases" link of the shortcut fields.
use crate::{
    stable_width::StableWidth,
    ui::overlay::{Popover, Width},
};
use gtk::{glib, prelude::*, Box as GtkBox, Button, Label, Orientation};
use sdeck_plus::keyboard::{supported_key_aliases, supported_key_names};
use std::{cell::RefCell, rc::Rc};

const TITLE: &str = "Shortcut key reference";
const INTRO: &str = "Names are case-insensitive. Enter one key or a chord such as CTRL + mute_mic. The modifier buttons add CTRL, SHIFT, ALT or SUPER.";
/// The popover's width less its edge and the body's padding: the table and the names wrap
/// inside it instead of widening the popover.
const CONTENT_WIDTH: i32 = 366;

pub(crate) fn connect(guidance: &Label) {
    guidance.add_css_class("shortcut-guidance");
    // Built on the first use, when the link sits in its form.
    let reference: Rc<RefCell<Option<Reference>>> = Rc::default();
    let hidden = reference.clone();
    guidance.connect_unmap(move |_| {
        // The popover is not the link's child: it must not outlast a form that hides the link.
        if let Some(reference) = hidden.borrow().as_ref() {
            reference.popover.close();
        }
    });
    guidance.connect_activate_link(move |link, uri| {
        if uri != "shortcut-reference" {
            return glib::Propagation::Proceed;
        }
        let shown = reference
            .borrow_mut()
            .get_or_insert_with(|| Reference::new(link))
            .clone();
        shown.open();
        glib::Propagation::Stop
    });
}

#[derive(Clone)]
struct Reference {
    popover: Popover,
    search: gtk::SearchEntry,
}

/// What the search shows and hides.
struct Results {
    /// Each aliases row and the lower-case words it is found by.
    rows: Vec<(GtkBox, String)>,
    /// Each physical key name's chip and the lower-case name.
    chips: Vec<(gtk::FlowBoxChild, String)>,
    aliases: GtkBox,
    names: GtkBox,
    notes: GtkBox,
    nothing: GtkBox,
    nothing_text: Label,
}

impl Results {
    fn filter(&self, typed: &str) {
        let typed = typed.trim();
        let query = typed.to_lowercase();
        let mut aliases = false;
        for (row, words) in &self.rows {
            let shown = words.contains(&query);
            row.set_visible(shown);
            aliases |= shown;
        }
        let mut names = false;
        for (chip, name) in &self.chips {
            let shown = name.contains(&query);
            chip.set_visible(shown);
            names |= shown;
        }
        self.aliases.set_visible(aliases);
        self.names.set_visible(names);
        self.notes.set_visible(aliases || names);
        self.nothing.set_visible(!(aliases || names));
        self.nothing_text
            .set_text(&format!("No match for \u{201c}{typed}\u{201d}."));
    }
}

impl Reference {
    fn new(link: &Label) -> Self {
        // A box keeps its popover placed and sized; a bare label would not.
        let host = link
            .parent()
            .filter(|parent| parent.is::<GtkBox>())
            .unwrap_or_else(|| link.clone().upcast());
        let popover = Popover::new(&host, Width::Large, TITLE);
        popover.set_anchor(link);
        popover.set_side(gtk::PositionType::Left);
        popover.set_subtitle(INTRO);
        popover.widget.add_css_class("shortcut-reference");

        let search = gtk::SearchEntry::new();
        // The placeholder is GTK 4.10; an older one shows the search icon alone.
        if search.find_property("placeholder-text").is_some() {
            search.set_placeholder_text(Some("Search key names"));
        }
        search.update_property(&[gtk::accessible::Property::Label("Search key names")]);
        popover.frame.pin_top(&search);
        popover.set_initial_focus(&search);

        let content = GtkBox::new(Orientation::Vertical, 12);
        content.update_property(&[gtk::accessible::Property::Label("Key names")]);
        let results = Rc::new(build_results(&content, &search));
        popover
            .frame
            .body
            .append(&StableWidth::fixed(&content, CONTENT_WIDTH));

        search.connect_changed(move |search| results.filter(&search.text()));
        // Escape in the search clears what was typed first, then closes.
        let close = popover.closer();
        search.connect_stop_search(move |search| {
            if search.text().is_empty() {
                close();
            } else {
                search.set_text("");
            }
        });
        Self { popover, search }
    }

    /// Opens with nothing typed, from the top.
    fn open(&self) {
        self.search.set_text("");
        self.popover.frame.scroller.vadjustment().set_value(0.0);
        self.popover.open();
    }
}

/// A group of the reference under its muted heading.
fn group(content: &GtkBox, heading: &str) -> GtkBox {
    let group = GtkBox::new(Orientation::Vertical, 4);
    let title = text(heading);
    title.add_css_class("overlay-field-label");
    title.set_accessible_role(gtk::AccessibleRole::Heading);
    group.append(&title);
    content.append(&group);
    group
}

fn text(value: &str) -> Label {
    let label = Label::new(Some(value));
    label.set_xalign(0.0);
    label.set_wrap(true);
    label.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    label
}

fn build_results(content: &GtkBox, search: &gtk::SearchEntry) -> Results {
    let aliases_group = group(content, "Key aliases");
    // One table: the canonical key, then every alias that resolves to it.
    let table = GtkBox::new(Orientation::Vertical, 0);
    table.add_css_class("reference-table");
    let key_column = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
    let header = GtkBox::new(Orientation::Horizontal, 0);
    header.add_css_class("reference-head");
    header.append(&cell("Key", "reference-key", &key_column, false));
    header.append(&cell(
        "Also accepted as",
        "reference-aliases",
        &gtk::SizeGroup::new(gtk::SizeGroupMode::None),
        false,
    ));
    table.append(&header);
    let mut rows = Vec::new();
    for canonical in supported_key_names() {
        let aliases = supported_key_aliases()
            .filter(|(_, target)| *target == canonical)
            .map(|(alias, _)| alias)
            .collect::<Vec<_>>();
        if aliases.is_empty() {
            continue;
        }
        let aliases = aliases.join(", ");
        let row = GtkBox::new(Orientation::Horizontal, 0);
        row.add_css_class("reference-row");
        row.append(&cell(canonical, "reference-key", &key_column, true));
        row.append(&cell(
            &aliases,
            "reference-aliases",
            &gtk::SizeGroup::new(gtk::SizeGroupMode::None),
            true,
        ));
        table.append(&row);
        rows.push((row, format!("{canonical} {aliases}").to_lowercase()));
    }
    aliases_group.append(&table);

    let names_group = group(content, "Physical key names");
    let names = gtk::FlowBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .column_spacing(6)
        .row_spacing(6)
        .min_children_per_line(1)
        .max_children_per_line(12)
        .homogeneous(false)
        .build();
    let chips = supported_key_names()
        .map(|name| {
            let chip = Label::new(Some(name));
            chip.add_css_class("reference-chip");
            chip.set_selectable(true);
            chip.set_halign(gtk::Align::Start);
            let item = gtk::FlowBoxChild::new();
            item.set_focusable(false);
            item.set_child(Some(&chip));
            names.insert(&item, -1);
            (item, name.to_lowercase())
        })
        .collect();
    names_group.append(&names);

    let notes = GtkBox::new(Orientation::Vertical, 8);
    let modifiers = text("Modifiers: CTRL / Control; SHIFT; ALT; SUPER / Win / Windows / Meta.");
    modifiers.set_selectable(true);
    notes.append(&modifiers);
    let media = text(
        "PAUSE, NEXT and STOP keep their keyboard meanings. For media, use media_pause, next_track and media_stop. Desktop bindings determine the effect of each physical key.",
    );
    media.add_css_class("helper");
    notes.append(&media);
    content.append(&notes);

    let nothing = GtkBox::new(Orientation::Vertical, 4);
    nothing.set_visible(false);
    let nothing_text = text("");
    nothing_text.set_accessible_role(gtk::AccessibleRole::Status);
    nothing.append(&nothing_text);
    let clear = Button::with_label("Clear search");
    clear.add_css_class("overlay-link");
    clear.set_has_frame(false);
    clear.set_halign(gtk::Align::Start);
    let entry = search.downgrade();
    clear.connect_clicked(move |_| {
        if let Some(entry) = entry.upgrade() {
            entry.set_text("");
            entry.grab_focus();
        }
    });
    nothing.append(&clear);
    content.append(&nothing);
    Results {
        rows,
        chips,
        aliases: aliases_group,
        names: names_group,
        notes,
        nothing,
        nothing_text,
    }
}

/// One table cell: a left-aligned, selectable label sharing its column width.
fn cell(text: &str, class: &str, column: &gtk::SizeGroup, selectable: bool) -> Label {
    let label = Label::new(Some(text));
    label.add_css_class(class);
    label.set_xalign(0.0);
    label.set_valign(gtk::Align::Start);
    label.set_selectable(selectable);
    // The key column is as wide as its longest name, so the aliases start in one column; they
    // wrap in the room that is left.
    if class == "reference-aliases" {
        label.set_wrap(true);
        label.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        label.set_hexpand(true);
        label.set_max_width_chars(24);
    }
    column.add_widget(&label);
    label
}
