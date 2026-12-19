//! Copy action templates onto keys without executing them or moving artwork.
use crate::*;
use feature_editor::choice::Choice;
use sdeck_plus::plugins::PluginControl;

#[derive(Clone, glib::Boxed)]
#[boxed_type(name = "SdeckCatalogAction")]
struct CatalogAction {
    picker: u32,
    feature: Option<Choice>,
    /// A plugin action (plugin id, action id); it always needs the form and an explicit save.
    plugin: Option<(String, String)>,
}

impl CatalogAction {
    fn ready(&self) -> bool {
        matches!(
            self.feature,
            Some(
                Choice::PlayPause
                    | Choice::Stop
                    | Choice::Next
                    | Choice::Previous
                    | Choice::VolumeUp
                    | Choice::VolumeDown
                    | Choice::Mute
                    | Choice::StopAudio
                    | Choice::NextPage
                    | Choice::PreviousPage
                    | Choice::ParentFolder
                    | Choice::CancelTimer
                    | Choice::Sleep
                    | Choice::Wake
                    | Choice::Recording
                    | Choice::Streaming
                    | Choice::StartRecording
                    | Choice::StopRecording
                    | Choice::PauseRecording
                    | Choice::ResumeRecording
                    | Choice::StartStreaming
                    | Choice::StopStreaming
            )
        )
    }

    /// The controls a built-in action can take; `None` when it fits every control.
    /// A multi action runs only from a key press or a key hold.
    fn controls(&self) -> Option<Vec<PluginControl>> {
        (self.feature == Some(Choice::Multi)).then(|| vec![PluginControl::Key])
    }
}

/// What the user did to the catalog, kept across the rebuilds a model change
/// causes: the search text, which categories and plugin items are open, and the latest opening.
#[derive(Clone, Default)]
pub(crate) struct CatalogMemory {
    query: Rc<RefCell<String>>,
    open: Rc<RefCell<std::collections::HashMap<String, bool>>>,
    /// The latest item opened by the user: only its scroll into view still runs.
    reveal: Rc<Cell<u32>>,
}

pub(crate) fn connect(
    keys: Rc<Vec<gtk::Widget>>,
    memory: &CatalogMemory,
    ui: &BindingUi,
    layers: &Rc<RefCell<LayerStore>>,
    heading: &Label,
    save: &Button,
) -> GtkBox {
    let catalog = GtkBox::new(Orientation::Vertical, 8);
    let search = gtk::SearchEntry::new();
    search.set_placeholder_text(Some("Search actions"));
    // The scrollbars live in the library's gutter, to the right of every row and of the search.
    search.set_margin_end(LIBRARY_GUTTER);
    catalog.append(&search);
    let list = GtkBox::new(Orientation::Vertical, 6);
    list.add_css_class("catalog-list");
    // The list's scrollbar is drawn over the right edge of this scroller's viewport; the gutter
    // keeps the rows out from under it (S10).
    list.set_margin_end(LIBRARY_GUTTER);
    let assign: Assign = {
        let ui = ui.clone();
        let layers = layers.clone();
        let heading = heading.clone();
        let keys: Vec<_> = keys.iter().map(ObjectExt::downgrade).collect();
        // The first dial's widget follows every key, and the strip when there is one.
        let dial_offset = preview::first_dial_widget(ui.model.get());
        let save = save.downgrade();
        let confirm_ui = ui.clone();
        let confirm_keys = keys.clone();
        let apply: Assign = Rc::new(move |action, target| {
            let event = match target {
                Target::Key(_) => EventKind::ButtonPress,
                Target::Dial(_, event) => event,
            };
            let kind = match target {
                Target::Key(_) => ControlKind::Button,
                Target::Dial(..) => ControlKind::Encoder,
            };
            let control = plugin_ui::plugin_control(kind, event);
            let control_name = plugin_ui::control_name(control).to_lowercase();
            if let Some((plugin, id)) = &action.plugin {
                if !ui.plugins.supports(plugin, id, control) {
                    ui.error(&format!(
                        "That plugin action cannot be assigned to a {control_name}."
                    ));
                    return false;
                }
                ui.plugins.set_control(Some(control));
            }
            // A built-in action that does not fit the control is refused the same way.
            if let (Some(choice), Some(controls)) = (action.feature, action.controls()) {
                if !controls.contains(&control) {
                    ui.error(&format!(
                        "{} cannot be assigned to a {control_name}.",
                        choice.label()
                    ));
                    return false;
                }
            }
            let (kind, index, widget) = match target {
                Target::Key(index) => (ControlKind::Button, index, index),
                Target::Dial(index, _) => (ControlKind::Encoder, index, dial_offset + index),
            };
            let number = (index + 1) as u8;
            if ui.select_control(kind, Some(number), true).is_err() {
                return false;
            }
            if let Target::Dial(_, event) = target {
                select_string_or_first(&ui.event_model, &ui.event_picker, event_label(event));
            }
            let selected: Vec<_> = keys.iter().filter_map(glib::WeakRef::upgrade).collect();
            set_selected_control(&selected, widget);
            heading.set_text(&control_heading(kind, Some(number)));
            ui.load_selected_binding(&layers);
            ui.clear_action_fields();
            if action.plugin.is_some() {
                ui.ensure_plugin_row();
            }
            ui.action_picker.set_selected(action.picker);
            if let Some(choice) = action.feature {
                ui.feature_editor.select_catalog_choice(choice);
            }
            if let Some((plugin, id)) = &action.plugin {
                ui.plugin_editor.select(plugin, id);
            }
            ui.update_action_visibility();
            if action.ready() {
                if let Some(save) = save.upgrade() {
                    save.emit_clicked();
                }
            } else {
                ui.status.set_text("Complete the settings in the Inspector, then choose Save binding. The previous action stays active until saved.");
                ui.status.add_css_class("feedback-warning");
            }
            true
        });
        Rc::new(move |action, target| {
            // Choosing an action replaces the draft already on that control and
            // event; only a draft elsewhere is at stake, so that one asks first.
            let number = |index: usize| Some((index + 1) as u8);
            let same_control = match target {
                Target::Key(index) => {
                    confirm_ui.control_kind() == ControlKind::Button
                        && confirm_ui.control_number() == number(index)
                }
                Target::Dial(index, event) => {
                    confirm_ui.control_kind() == ControlKind::Encoder
                        && confirm_ui.control_number() == number(index)
                        && confirm_ui.event_kind() == event
                }
            };
            if confirm_ui.is_dirty() && !same_control {
                let widget = match target {
                    Target::Key(index) => index,
                    Target::Dial(index, _) => dial_offset + index,
                };
                let anchor = confirm_keys
                    .get(widget)
                    .and_then(glib::WeakRef::upgrade)
                    .and_then(|control| control.downcast::<Button>().ok());
                if let Some(anchor) = anchor {
                    let apply = apply.clone();
                    confirm_discard(
                        &anchor,
                        Rc::new(move || {
                            apply(action.clone(), target);
                        }),
                    );
                    return true;
                }
            }
            apply(action, target)
        })
    };
    let mut sections = Vec::new();
    let wiring = Wiring {
        memory,
        ui,
        assign: &assign,
    };
    let basic: Vec<_> = [
        ("Go to profile or page", 0),
        ("Run command", 1),
        ("Open application", 2),
        ("Shortcut", 3),
        ("Send named event", 4),
    ]
    .into_iter()
    .map(|(label, picker)| {
        (
            label.to_owned(),
            None,
            BindingIcon::for_action_type(picker),
            CatalogAction {
                picker,
                feature: None,
                plugin: None,
            },
        )
    })
    .collect();
    sections.push(Section::new(
        &list,
        "Basic",
        BindingIcon::for_action_type(1),
        basic,
        Extras::open(true),
        &wiring,
    ));
    for (category, label) in ["System", "Multimedia", "Organization", "Device", "OBS"]
        .into_iter()
        .enumerate()
    {
        let entries: Vec<_> = Choice::ALL
            .into_iter()
            .filter(|choice| {
                choice.category() == category as u32
                    && !matches!(
                        choice,
                        Choice::NextTouchscreenPage | Choice::PreviousTouchscreenPage
                    )
            })
            .map(|choice| {
                (
                    choice.label().to_owned(),
                    None,
                    choice.binding_icon(),
                    CatalogAction {
                        picker: 5,
                        feature: Some(choice),
                        plugin: None,
                    },
                )
            })
            .collect();
        let groups = if category == 1 {
            // Multimedia is long: media transport, the speakers, the microphone, then files.
            vec![
                (0, "Media"),
                (4, "Output (speakers, headphones)"),
                (8, "Input (microphone)"),
                (12, "Files"),
            ]
        } else {
            Vec::new()
        };
        sections.push(Section::new(
            &list,
            label,
            Choice::category_icon(category as u32),
            entries,
            Extras {
                groups,
                ..Extras::open(false)
            },
            &wiring,
        ));
    }
    // The order of the list stays as it always was (odd/tasks/plugin-sidebar-style.md S9.1): the
    // built-in categories first, then the Plugins heading and every plugin as its own sidebar
    // item below the last category.
    let plugin_region = GtkBox::new(Orientation::Vertical, 6);
    list.append(&plugin_region);
    let plugin_sections: Rc<RefCell<Vec<Section>>> = Rc::default();
    // Reapplies the search; filled in once the section list is complete.
    let refresh_view: RefreshHook = Rc::default();
    let build_plugins = {
        let refresh_view = refresh_view.clone();
        let (region, built) = (plugin_region.downgrade(), plugin_sections.clone());
        let (memory, ui, assign) = (memory.clone(), ui.clone(), assign.clone());
        move || {
            let Some(region) = region.upgrade() else {
                return false;
            };
            populate_plugins(
                &region,
                &built,
                &Wiring {
                    memory: &memory,
                    ui: &ui,
                    assign: &assign,
                },
            );
            // A filter typed before the rebuild still applies to the new items.
            let refresh = refresh_view.borrow().clone();
            if let Some(refresh) = refresh {
                refresh();
            } else {
                let query = memory.query.borrow().to_lowercase();
                for section in built.borrow().iter() {
                    section.filter(&query);
                }
            }
            true
        }
    };
    build_plugins();
    ui.plugins.on_change(build_plugins);
    let sections = Rc::new(sections);
    {
        let (fixed, built) = (sections.clone(), plugin_sections.clone());
        let (ui_hub, weak) = (ui.plugins.clone(), plugin_region.downgrade());
        ui.plugins.on_control(move || {
            if weak.upgrade().is_none() {
                return false;
            }
            for section in fixed.iter().chain(built.borrow().iter()) {
                section.dim_unfit(ui_hub.control());
            }
            true
        });
    }
    let empty = ui::helper("No actions match your search.");
    empty.add_css_class("catalog-empty");
    empty.set_visible(false);
    list.append(&empty);
    let refresh: Rc<dyn Fn()> = {
        let (sections, plugins) = (sections.clone(), plugin_sections.clone());
        let query = memory.query.clone();
        Rc::new(move || {
            let query = query.borrow().to_lowercase();
            // Every section must be updated, so this cannot short-circuit.
            let mut found = false;
            for section in sections.iter() {
                found |= section.filter(&query);
            }
            for section in plugins.borrow().iter() {
                found |= section.filter(&query);
            }
            empty.set_visible(!found);
        })
    };
    *refresh_view.borrow_mut() = Some(refresh.clone());
    let remembered_query = memory.query.clone();
    let apply_search = refresh.clone();
    search.connect_search_changed(move |search| {
        *remembered_query.borrow_mut() = search.text().to_string();
        apply_search();
    });
    // A rebuilt catalog shows the search the user had typed.
    let remembered = memory.query.borrow().clone();
    search.set_text(&remembered);
    refresh();
    let scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .min_content_height(180)
        .vexpand(true)
        .child(&list)
        .build();
    scroll.add_css_class("catalog-scroll");
    catalog.append(&scroll);
    let model = ui.model.get();
    for (index, key) in keys.iter().take(usize::from(model.keys())).enumerate() {
        // A distinct boxed GType keeps COPY assignment separate from MOVE key swapping.
        let target = gtk::DropTarget::new(CatalogAction::static_type(), gtk::gdk::DragAction::COPY);
        let weak = key.downgrade();
        target.connect_enter(move |_, _, _| {
            if let Some(key) = weak.upgrade() {
                key.add_css_class("action-drop-target");
            }
            gtk::gdk::DragAction::COPY
        });
        let weak = key.downgrade();
        target.connect_leave(move |_| {
            if let Some(key) = weak.upgrade() {
                key.remove_css_class("action-drop-target");
            }
        });
        let weak = key.downgrade();
        let assign = assign.clone();
        target.connect_drop(move |_, value, _, _| {
            if let Some(key) = weak.upgrade() {
                key.remove_css_class("action-drop-target");
            }
            value
                .get::<CatalogAction>()
                .is_ok_and(|action| assign(action, Target::Key(index)))
        });
        key.add_controller(target);
    }
    for (index, dial) in keys
        .iter()
        .skip(preview::first_dial_widget(model))
        .take(usize::from(model.dials))
        .enumerate()
    {
        let target = gtk::DropTarget::new(CatalogAction::static_type(), gtk::gdk::DragAction::COPY);
        let weak = dial.downgrade();
        target.connect_enter(move |_, _, _| {
            if let Some(dial) = weak.upgrade() {
                dial.add_css_class("action-drop-target");
            }
            gtk::gdk::DragAction::COPY
        });
        let weak = dial.downgrade();
        target.connect_leave(move |_| {
            if let Some(dial) = weak.upgrade() {
                dial.remove_css_class("action-drop-target");
            }
        });
        let weak = dial.downgrade();
        let assign = assign.clone();
        target.connect_drop(move |_, value, _, _| {
            let Some(dial) = weak.upgrade() else {
                return false;
            };
            dial.remove_css_class("action-drop-target");
            let Ok(action) = value.get::<CatalogAction>() else {
                return false;
            };
            // A dial has three events, so ask which one this action belongs to.
            let assign = assign.clone();
            choose_event(&dial, move |event| {
                assign(action.clone(), Target::Dial(index, event));
            });
            true
        });
        dial.add_controller(target);
    }
    catalog
}

/// Where a catalog action is assigned: a key, or one event of a dial.
#[derive(Clone, Copy)]
enum Target {
    Key(usize),
    Dial(usize, EventKind),
}

type Assign = Rc<dyn Fn(CatalogAction, Target) -> bool>;

/// Reapplies the search to the whole catalog, once it is built.
type RefreshHook = Rc<RefCell<Option<Rc<dyn Fn()>>>>;

/// What every category row is connected to.
struct Wiring<'a> {
    memory: &'a CatalogMemory,
    ui: &'a BindingUi,
    assign: &'a Assign,
}

/// What only some sections have: a remembered-state key and a plugin's own parts.
#[derive(Default)]
struct Extras<'a> {
    expanded: bool,
    /// A plugin item's marks, names and the widgets around its action rows.
    plugin: Option<&'a plugin_ui::ItemParts>,
    key: Option<String>,
    /// Sub-headings of long categories: the row index each one precedes, and its text.
    groups: Vec<(usize, &'static str)>,
}

impl Extras<'_> {
    fn open(expanded: bool) -> Self {
        Self {
            expanded,
            ..Self::default()
        }
    }
}

/// One collapsible category: a header toggle and its action rows.
struct Section {
    /// Group sub-headings; they only make sense while the whole category is listed.
    headings: Vec<Label>,
    container: GtkBox,
    header: Button,
    revealer: gtk::Revealer,
    chevron: gtk::Image,
    rows: Vec<(Button, String)>,
    /// What the rows can be dropped on (see [`drop_targets`]).
    targets: &'static str,
    /// What each plugin row and the Multi action row need (enabled, controls), to dim the
    /// ones the selected control cannot take; `None` for rows that fit every control.
    fit: Vec<Option<(bool, Vec<PluginControl>)>>,
    expanded: Rc<Cell<bool>>,
}

impl Section {
    fn new(
        list: &GtkBox,
        title: &str,
        icon: BindingIcon,
        entries: Vec<(String, Option<String>, BindingIcon, CatalogAction)>,
        extras: Extras,
        wiring: &Wiring,
    ) -> Self {
        let Wiring { memory, ui, assign } = wiring;
        let Extras {
            expanded,
            plugin,
            key,
            groups,
        } = extras;
        // Remembered open state is keyed apart from the title, which can show a status.
        let key = key.unwrap_or_else(|| title.to_owned());
        let title = title.to_owned();
        let expanded = memory.open.borrow().get(&key).copied().unwrap_or(expanded);
        let container = GtkBox::new(Orientation::Vertical, 2);
        container.add_css_class("catalog-section");
        let header = Button::new();
        header.add_css_class("flat");
        header.add_css_class("catalog-category");
        match plugin {
            // A plugin's header reads like a category's: its name, then its state marks.
            Some(parts) => {
                header.set_tooltip_text(Some(&parts.tooltip));
                header.update_property(&[gtk::accessible::Property::Label(&parts.name)]);
                if parts.off {
                    header.add_css_class("plugin-off");
                }
            }
            None => header.set_tooltip_text(Some(&format!("Show or hide {title} actions"))),
        }
        let line = GtkBox::new(Orientation::Horizontal, 8);
        line.append(&binding_icon::binding_icon(icon));
        let name = Label::new(Some(&title));
        name.set_xalign(0.0);
        name.set_hexpand(true);
        // A long plugin name never widens the library (L-inspector-width); the header's
        // tooltip names it whole.
        name.set_ellipsize(gtk::pango::EllipsizeMode::End);
        name.add_css_class("catalog-category-name");
        line.append(&name);
        for mark in plugin.iter().flat_map(|parts| &parts.marks) {
            line.append(mark);
        }
        // A plugin's Remove button (S9.4) is laid over an empty gap of this line, before the
        // count and the chevron (see `header_row`).
        let remove = plugin.and_then(|parts| parts.remove.as_ref());
        let gap = remove.map(|_| {
            let gap = GtkBox::new(Orientation::Horizontal, 0);
            gap.set_size_request(REMOVE_GAP, -1);
            line.append(&gap);
            gap
        });
        let count = Label::new(Some(&entries.len().to_string()));
        count.add_css_class("catalog-count");
        if remove.is_some() {
            // One capsule width for "3" and "22", so the trash before it sits in one column
            // down the plugin rows.
            count.set_width_chars(2);
            count.set_xalign(0.5);
        }
        line.append(&count);
        let chevron = gtk::Image::from_icon_name("pan-end-symbolic");
        line.append(&chevron);
        header.set_child(Some(&line));
        match remove.zip(gap) {
            Some((remove, gap)) => container.append(&header_row(&header, remove, &gap)),
            None => container.append(&header),
        }
        let body = GtkBox::new(Orientation::Vertical, 2);
        body.add_css_class("catalog-rows");
        if let Some(parts) = plugin {
            // Indented under the header: the controls, then the Actions and Bindings groups.
            body.add_css_class("plugin-body");
            body.append(&parts.preface);
        }
        let mut headings = Vec::new();
        let mut rows = Vec::new();
        let mut fit = Vec::new();
        for (index, (label, subtitle, icon, action)) in entries.into_iter().enumerate() {
            if let Some((_, text)) = groups.iter().find(|(at, _)| *at == index) {
                let heading = Label::new(Some(text));
                heading.set_xalign(0.0);
                heading.add_css_class("catalog-group");
                body.append(&heading);
                headings.push(heading);
            }
            fit.push(action.controls().map(|controls| (true, controls)));
            rows.push(add_row(
                &body,
                label,
                subtitle.as_deref(),
                icon,
                action,
                ui,
                (*assign).clone(),
            ));
        }
        if let Some(bindings) = plugin.and_then(|parts| parts.bindings.as_ref()) {
            body.append(bindings);
        }
        let revealer = gtk::Revealer::builder()
            .transition_type(gtk::RevealerTransitionType::SlideDown)
            .child(&body)
            .build();
        container.append(&revealer);
        list.append(&container);
        let section = Self {
            headings,
            container,
            header,
            revealer,
            chevron,
            rows,
            targets: drop_targets(ui.model.get()),
            fit,
            expanded: Rc::new(Cell::new(expanded)),
        };
        section.apply(expanded);
        section.dim_unfit(ui.plugins.control());
        let revealer = section.revealer.downgrade();
        let chevron = section.chevron.downgrade();
        let container = section.container.downgrade();
        let state = section.expanded.clone();
        let remembered = memory.open.clone();
        let ticket = memory.reveal.clone();
        section.header.connect_clicked(move |header| {
            let open = !state.get();
            state.set(open);
            remembered.borrow_mut().insert(key.clone(), open);
            if let (Some(revealer), Some(chevron)) = (revealer.upgrade(), chevron.upgrade()) {
                show_open(header, &revealer, &chevron, open);
                // Opening scrolls the item into view once it is laid out; closing never scrolls.
                if let (true, Some(container)) = (open, container.upgrade()) {
                    reveal_when_laid_out(&container, &revealer, &ticket);
                }
            }
        });
        section
    }

    fn apply(&self, open: bool) {
        show_open(&self.header, &self.revealer, &self.chevron, open);
    }

    /// Dim rows that are disabled or do not fit the control being edited: plugin actions
    /// and the Multi action.
    fn dim_unfit(&self, control: Option<PluginControl>) {
        for ((row, label), fit) in self.rows.iter().zip(&self.fit) {
            let Some((enabled, controls)) = fit else {
                continue;
            };
            let fits = control.is_none_or(|control| controls.contains(&control));
            row.set_sensitive(*enabled && fits);
            row.set_tooltip_text(Some(&if !enabled {
                "Enable this plugin to assign its actions.".to_owned()
            } else if !fits {
                "This action does not support the selected control.".to_owned()
            } else {
                row_tooltip(label, self.targets)
            }));
        }
    }

    /// Show only matching rows; an empty query restores the user's own open/closed state.
    fn filter(&self, query: &str) -> bool {
        let mut matches = 0;
        for (row, label) in &self.rows {
            let shown = query.is_empty() || label.to_lowercase().contains(query);
            row.set_visible(shown);
            matches += usize::from(shown);
        }
        self.container.set_visible(matches > 0);
        for heading in &self.headings {
            heading.set_visible(query.is_empty());
        }
        if query.is_empty() {
            self.apply(self.expanded.get());
        } else {
            self.apply(true);
        }
        self.header.set_sensitive(query.is_empty());
        matches > 0
    }
}

/// The empty gap on a plugin header's line that the Remove button (odd/tasks/plugin-sidebar-style.md
/// S9.4: a 28px hit box inside its 1px border) is centred over. It is narrower than the button,
/// which reaches into the line's 8px spacing on both sides: the icon's own padding is the visible
/// gap, and the name keeps the room.
const REMOVE_GAP: i32 = 16;

/// A plugin's header row: the header toggle with its Remove button laid over `gap`, the empty
/// stretch of the toggle's line before the count. The button is a sibling of the toggle, not a
/// child of it: a button inside a button is skipped by Tab and its clicks are the toggle's, so it
/// would be neither reachable from the keyboard nor safe from opening the item.
fn header_row(header: &Button, remove: &Button, gap: &GtkBox) -> gtk::Overlay {
    let row = gtk::Overlay::new();
    row.set_child(Some(header));
    // Where the gap is not known yet, the button waits at the row's end.
    remove.set_halign(gtk::Align::End);
    remove.set_valign(gtk::Align::Center);
    row.add_overlay(remove);
    let gap = gap.downgrade();
    row.connect_get_child_position(move |row, button| {
        let bounds = gap.upgrade()?.compute_bounds(row)?;
        let (size, _) = button.preferred_size();
        let (width, height) = (size.width(), size.height());
        Some(gtk::gdk::Rectangle::new(
            (bounds.x() + (bounds.width() - width as f32) / 2.0).round() as i32,
            (bounds.y() + (bounds.height() - height as f32) / 2.0).round() as i32,
            width,
            height,
        ))
    });
    row
}

/// Rebuilds the plugin sidebar items: a "Plugins" heading, one collapsible item per plugin, then
/// one line for the plugin folders that were skipped.
fn populate_plugins(region: &GtkBox, built: &RefCell<Vec<Section>>, wiring: &Wiring) {
    while let Some(child) = region.first_child() {
        region.remove(&child);
    }
    built.borrow_mut().clear();
    let hub = &wiring.ui.plugins;
    region.append(&plugin_ui::heading(hub));
    // The items have a box of their own, so the last one ends without a divider.
    let items = GtkBox::new(Orientation::Vertical, 6);
    region.append(&items);
    let fail: Rc<dyn Fn(&str)> = {
        let ui = wiring.ui.clone();
        Rc::new(move |message| ui.error(message))
    };
    for (manifest, enabled) in hub.plugins() {
        let parts = plugin_ui::item_parts(hub, &manifest, enabled, fail.clone());
        // One line per action, as in the categories: the dimming and the tooltip say which
        // controls it does not fit.
        let entries = manifest
            .actions
            .iter()
            .map(|action| {
                (
                    action.name.clone(),
                    None,
                    BindingIcon::Plugin,
                    CatalogAction {
                        picker: plugin_ui::PLUGIN_PICKER,
                        feature: None,
                        plugin: Some((manifest.id.clone(), action.id.clone())),
                    },
                )
            })
            .collect();
        let mut section = Section::new(
            &items,
            &manifest.name,
            BindingIcon::Plugin,
            entries,
            Extras {
                expanded: false,
                plugin: Some(&parts),
                key: Some(format!("plugin:{}", manifest.id)),
                groups: Vec::new(),
            },
            wiring,
        );
        section.fit = manifest
            .actions
            .iter()
            .map(|action| Some((enabled, action.controls.clone())))
            .collect();
        section.dim_unfit(hub.control());
        built.borrow_mut().push(section);
    }
    if let Some(line) = plugin_ui::skipped_line(hub) {
        region.append(&line);
    }
}

/// How many frames [`reveal_when_laid_out`] waits for an item to settle before it scrolls anyway.
const REVEAL_FRAMES: u32 = 90;

/// After the user opened `container` (a plugin's item or a category), scrolls the library so its
/// header and the start of its body show (odd/tasks/plugin-sidebar-style.md S9.3). It waits on the
/// frame clock until the item has its final size (the transition has finished and the layout
/// after it left the height unchanged), so it never relies on a delay; it stops when the item is
/// closed again, when the user opens another one, or when either is gone.
fn reveal_when_laid_out(container: &GtkBox, revealer: &gtk::Revealer, ticket: &Rc<Cell<u32>>) {
    let mine = ticket.get().wrapping_add(1);
    ticket.set(mine);
    let (container, revealer, ticket) =
        (container.downgrade(), revealer.downgrade(), ticket.clone());
    let (frames, last_height) = (Cell::new(0u32), Cell::new(-1));
    let Some(anchor) = container.upgrade() else {
        return;
    };
    anchor.add_tick_callback(move |_, _| {
        let (Some(container), Some(revealer)) = (container.upgrade(), revealer.upgrade()) else {
            return glib::ControlFlow::Break;
        };
        if ticket.get() != mine || !revealer.reveals_child() {
            return glib::ControlFlow::Break;
        }
        frames.set(frames.get() + 1);
        let settled = revealer.is_child_revealed() && container.height() == last_height.get();
        last_height.set(container.height());
        if !settled && frames.get() < REVEAL_FRAMES {
            return glib::ControlFlow::Continue;
        }
        scroll_into_view(&container);
        glib::ControlFlow::Break
    });
}

/// Scrolls the library's scroller, if `item` is in one: when the whole item does not fit the
/// viewport its header goes to the top, otherwise the list moves just enough to show all of it.
fn scroll_into_view(item: &GtkBox) {
    let Some(scroll) = item
        .ancestor(gtk::ScrolledWindow::static_type())
        .and_downcast::<gtk::ScrolledWindow>()
    else {
        return;
    };
    let Some(list) = scroll
        .child()
        .and_downcast::<gtk::Viewport>()
        .and_then(|view| view.child())
    else {
        return;
    };
    let Some(bounds) = item.compute_bounds(&list) else {
        return;
    };
    let adjustment = scroll.vadjustment();
    let (top, height) = (f64::from(bounds.y()), f64::from(bounds.height()));
    let (value, page) = (adjustment.value(), adjustment.page_size());
    let target = if height > page || top < value {
        top
    } else if top + height > value + page {
        top + height - page
    } else {
        value
    };
    if (target - value).abs() >= 0.5 {
        adjustment.set_value(target);
    }
}

/// Opens or closes a category: its rows, its chevron and its expanded state.
fn show_open(header: &Button, revealer: &gtk::Revealer, chevron: &gtk::Image, open: bool) {
    revealer.set_reveal_child(open);
    chevron.set_icon_name(Some(chevron_name(open)));
    header.update_state(&[gtk::accessible::State::Expanded(Some(open))]);
}

fn chevron_name(open: bool) -> &'static str {
    if open {
        "pan-down-symbolic"
    } else {
        "pan-end-symbolic"
    }
}

fn add_row(
    list: &GtkBox,
    label: String,
    subtitle: Option<&str>,
    icon: BindingIcon,
    action: CatalogAction,
    ui: &BindingUi,
    assign: Assign,
) -> (Button, String) {
    let row = row_button(
        &label,
        subtitle,
        icon,
        &row_tooltip(&label, drop_targets(ui.model.get())),
    );
    let source = gtk::DragSource::builder()
        .actions(gtk::gdk::DragAction::COPY)
        .build();
    let dragged = action.clone();
    source.connect_prepare(move |_, _, _| {
        Some(gtk::gdk::ContentProvider::for_value(&dragged.to_value()))
    });
    let weak = row.downgrade();
    source.connect_drag_begin(move |source, _| {
        if let Some(row) = weak.upgrade() {
            source.set_icon(Some(&gtk::WidgetPaintable::new(Some(&row))), 16, 16);
        }
    });
    row.add_controller(source);
    let ui = ui.clone();
    row.connect_clicked(move |_| {
        let number = ui
            .control_number()
            .and_then(|n| n.checked_sub(1))
            .map(usize::from);
        let model = ui.model.get();
        match (ui.control_kind(), number) {
            (ControlKind::Button, Some(index)) if index < usize::from(model.keys()) => {
                assign(action.clone(), Target::Key(index));
            }
            (ControlKind::Encoder, Some(index)) if index < usize::from(model.dials) => {
                assign(action.clone(), Target::Dial(index, ui.event_kind()));
            }
            _ if model.dials > 0 => ui.error("Select a key or a dial before assigning an action."),
            _ => ui.error("Select a key before assigning an action."),
        }
    });
    list.append(&row);
    (row, label)
}

/// What a catalog action can be dropped on: the keys of every model, and the
/// dials of a model that has them.
fn drop_targets(model: &sdeck_plus::device_model::DeviceModel) -> &'static str {
    if model.dials > 0 {
        "a key or dial"
    } else {
        "a key"
    }
}

fn row_tooltip(label: &str, targets: &str) -> String {
    format!("Drag {label} onto {targets}, or click to assign to the selected control.")
}

/// A frameless, draggable catalog row: icon tile, title, optional subtitle and grip.
pub(crate) fn row_button(
    title: &str,
    subtitle: Option<&str>,
    icon: BindingIcon,
    tooltip: &str,
) -> Button {
    let row = Button::new();
    row.add_css_class("flat");
    row.add_css_class("catalog-action");
    row.set_cursor_from_name(Some("grab"));
    row.set_tooltip_text(Some(tooltip));
    let content = GtkBox::new(Orientation::Horizontal, 10);
    let tile = GtkBox::new(Orientation::Horizontal, 0);
    tile.add_css_class("catalog-icon");
    use sdeck_plus::binding_icons::IconCategory;
    tile.add_css_class(match icon.category() {
        IconCategory::Media => "catalog-tone-media",
        IconCategory::System => "catalog-tone-system",
        IconCategory::Obs | IconCategory::Alert => "catalog-tone-obs",
        IconCategory::Monitor | IconCategory::Navigation => "catalog-tone-device",
        _ => "catalog-tone-default",
    });
    tile.set_valign(gtk::Align::Center);
    tile.append(&binding_icon::binding_icon(icon));
    content.append(&tile);
    let text = GtkBox::new(Orientation::Vertical, 1);
    text.set_hexpand(true);
    text.set_valign(gtk::Align::Center);
    let caption = Label::new(Some(title));
    caption.set_xalign(0.0);
    caption.set_ellipsize(gtk::pango::EllipsizeMode::End);
    text.append(&caption);
    if let Some(subtitle) = subtitle {
        let detail = Label::new(Some(subtitle));
        detail.set_xalign(0.0);
        detail.add_css_class("catalog-subtitle");
        detail.set_ellipsize(gtk::pango::EllipsizeMode::End);
        text.append(&detail);
    }
    content.append(&text);
    let grip = gtk::Image::from_icon_name("list-drag-handle-symbolic");
    grip.add_css_class("catalog-grip");
    content.append(&grip);
    row.set_child(Some(&content));
    row
}

/// Offer the dial's three events next to it and report the one chosen.
pub(crate) fn choose_event(anchor: &gtk::Widget, pick: impl Fn(EventKind) + Clone + 'static) {
    let popover = gtk::Popover::new();
    popover.set_parent(anchor);
    popover.set_has_arrow(false);
    popover.add_css_class("dial-event-choice");
    let choices = GtkBox::new(Orientation::Vertical, 0);
    for (label, event) in [
        ("Turn clockwise", EventKind::EncoderClockwise),
        ("Turn counterclockwise", EventKind::EncoderCounterClockwise),
        ("Press", EventKind::EncoderPress),
    ] {
        let button = Button::with_label(label);
        button.add_css_class("flat");
        // Menu rows read from the left, like a list.
        if let Some(caption) = button.child().and_downcast::<Label>() {
            caption.set_xalign(0.0);
            caption.set_hexpand(true);
        }
        let weak = popover.downgrade();
        let pick = pick.clone();
        button.connect_clicked(move |_| {
            if let Some(popover) = weak.upgrade() {
                popover.popdown();
            }
            pick(event);
        });
        choices.append(&button);
    }
    popover.set_child(Some(&choices));
    // A popover parented to a widget must be unparented once it closes.
    popover.connect_closed(|popover| popover.unparent());
    popover.popup();
}
