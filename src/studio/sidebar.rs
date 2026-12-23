//! The Studio's left sidebar (odd/tasks/guided-workspace.md, S1): a tree of profiles, their
//! pages and each page's folders, with a miniature per page, over a footer for plugins, OBS and
//! the current device.
//!
//! The component holds no store. The window gives it the [`OrganizationTree`], one [`PageMini`]
//! per layer key and the active key through [`Sidebar::update`], fills the [`Footer`], and acts on
//! the [`SidebarIntent`]s it reports. Its widgets only answer while a [`Sidebar`] handle is kept.

mod footer;
mod intent;
mod menu;
mod mini;
mod model;
mod row;
mod store;

#[cfg(test)]
pub(crate) use footer::DeviceSelector;
pub(crate) use footer::{Footer, ObsState};
pub(crate) use intent::SidebarIntent;
pub(crate) use menu::LinkTarget;
pub(crate) use mini::{MiniKey, PageMini, Rgb};
pub(crate) use model::rule_words;

use crate::stable_width;
use gtk::{gdk, glib, prelude::*, Box as GtkBox, Label, Orientation};
use model::{NodeData, NodeId};
use row::RowView;
use sdeck_plus::organization::OrganizationTree;
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, HashMap},
    rc::Rc,
};

/// The sidebar's width at every window size.
pub(crate) const SIDEBAR_WIDTH: i32 = 252;

/// How many frames a row that is not laid out yet is waited for.
const FOCUS_FRAMES: u8 = 4;

/// Where the intents go.
type Emit = Rc<dyn Fn(SidebarIntent)>;

/// The row a popover of the sidebar opens beside.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Place<'a> {
    /// The page with this layer key.
    Page(&'a str),
    Profile(&'a str),
    /// The folder `name` that hangs from the page `page`.
    Folder {
        page: &'a str,
        name: &'a str,
    },
    /// The "New page" row of this profile.
    NewPage(&'a str),
    /// The header's New button.
    Header,
}

/// Says which control a folder link would be saved on, asked as a folder's menu opens.
type LinkSource = Box<dyn Fn() -> LinkTarget>;

/// The realized rows. The list's factory owns them too, so they are released in GTK's own order
/// however the sidebar goes away.
type Views = Rc<RefCell<HashMap<gtk::ListItem, Rc<RowView>>>>;

/// What the last update showed, to tell what changed and to fill the New menu.
struct Shown {
    tree: OrganizationTree,
    minis: BTreeMap<String, PageMini>,
    active: String,
}

#[derive(Clone)]
pub(crate) struct Sidebar {
    inner: Rc<Inner>,
}

struct Inner {
    panel: stable_width::StableWidth,
    /// The panel's content: the popovers of the rows open from it.
    body: GtkBox,
    add: gtk::MenuButton,
    /// Between the header and the tree: why the tree cannot be used.
    notice: GtkBox,
    link: RefCell<Option<LinkSource>>,
    new_profile: RefCell<String>,
    list: gtk::ListView,
    store: store::Store,
    footer: Footer,
    views: Views,
    shown: RefCell<Option<Shown>>,
    emit: Emit,
}

impl Sidebar {
    pub(crate) fn new(on_intent: impl Fn(SidebarIntent) + 'static) -> Self {
        let emit: Emit = Rc::new(on_intent);
        let store = store::Store::new();
        let factory = gtk::SignalListItemFactory::new();
        // No selection model: the highlight is the active page, which only an update moves.
        let selection = gtk::NoSelection::new(Some(store.rows.clone()));
        let list = gtk::ListView::builder()
            .model(&selection)
            .factory(&factory)
            .build();
        list.add_css_class("sidebar-tree");
        list.update_property(&[gtk::accessible::Property::Label(
            "Profiles, folders and pages",
        )]);
        let scroll = gtk::ScrolledWindow::builder()
            .vexpand(true)
            .min_content_height(72)
            // Never sideways: rows ellipsize, and deep levels stop indenting (ui.css).
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&list)
            .build();
        scroll.add_css_class("sidebar-scroll");

        let title = Label::builder()
            .label("Profiles and pages")
            .xalign(0.0)
            .hexpand(true)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .accessible_role(gtk::AccessibleRole::Heading)
            .build();
        title.add_css_class("studio-heading");
        title.add_css_class("sidebar-title");
        let add = gtk::MenuButton::builder()
            .icon_name("list-add-symbolic")
            .tooltip_text("New…")
            .valign(gtk::Align::Center)
            .build();
        add.add_css_class("sidebar-add");
        add.update_property(&[gtk::accessible::Property::Label(
            "New profile, folder or page",
        )]);
        let header = GtkBox::new(Orientation::Horizontal, 8);
        header.add_css_class("sidebar-header");
        header.append(&title);
        header.append(&add);

        let footer = Footer::new(&emit);
        let body = GtkBox::new(Orientation::Vertical, 0);
        body.add_css_class("sidebar");
        body.append(&header);
        let notice = GtkBox::new(Orientation::Vertical, 0);
        notice.add_css_class("sidebar-notice");
        notice.set_visible(false);
        body.append(&notice);
        body.append(&scroll);
        body.append(&footer.root);
        let panel = stable_width::StableWidth::fixed(&body, SIDEBAR_WIDTH);
        panel.set_vexpand(true);
        panel.set_hexpand(false);

        let inner = Rc::new(Inner {
            panel,
            body,
            add: add.clone(),
            notice,
            link: RefCell::default(),
            new_profile: RefCell::default(),
            list,
            store,
            footer,
            views: Views::default(),
            shown: RefCell::default(),
            emit,
        });
        connect_factory(&factory, &inner);
        connect_list(&inner);
        let weak = Rc::downgrade(&inner);
        add.set_create_popup_func(move |button| {
            if let Some(inner) = weak.upgrade() {
                let popover = menu::popover(None, inner.additions(), &inner.emit);
                let button_weak = button.downgrade();
                popover.connect_closed(move |popover| {
                    let (button, popover) = (button_weak.clone(), popover.downgrade());
                    glib::idle_add_local_once(move || let_go(&button, &popover));
                });
                button.set_popover(Some(&popover));
            }
        });
        Self { inner }
    }

    /// The panel to put in the window.
    pub(crate) fn root(&self) -> gtk::Widget {
        self.inner.panel.clone().upcast()
    }

    pub(crate) fn footer(&self) -> &Footer {
        &self.inner.footer
    }

    /// Shows `tree`, with the miniature of each page by layer key, and highlights `active`.
    ///
    /// Only what differs changes: the rows keep what is open, the scroll position and the
    /// keyboard focus, and nothing happens when nothing changed. A new active page opens its
    /// ancestors.
    pub(crate) fn update(
        &self,
        tree: &OrganizationTree,
        minis: &BTreeMap<String, PageMini>,
        active: &str,
    ) {
        self.inner.update(tree, minis, active);
    }

    /// Scrolls to the active page. An update that moves the shown page does so by itself.
    #[cfg(test)]
    pub(crate) fn reveal_active(&self) {
        self.inner.reveal_active();
    }

    /// Opens the page `key`, so the folders that hang from it show.
    pub(crate) fn open_page(&self, key: &str) {
        let open = std::iter::once(NodeId::Page(key.to_owned())).collect();
        self.inner.store.open_rows(&open);
        self.inner.render_rows();
    }

    /// Asked, as a folder's menu opens, which control a link would be saved on.
    pub(crate) fn set_link_source(&self, source: impl Fn() -> LinkTarget + 'static) {
        self.inner.link.replace(Some(Box::new(source)));
    }

    /// What the New profile command says a profile holds on the shown model.
    pub(crate) fn set_new_profile_description(&self, description: &str) {
        self.inner.new_profile.replace(description.to_owned());
    }

    /// Shows `notice` over the tree and switches off the New button, or takes both back.
    pub(crate) fn set_notice(&self, notice: Option<&gtk::Widget>) {
        let area = &self.inner.notice;
        while let Some(child) = area.first_child() {
            area.remove(&child);
        }
        if let Some(notice) = notice {
            area.append(notice);
        }
        area.set_visible(notice.is_some());
        self.inner.add.set_sensitive(notice.is_none());
    }

    /// The widget the popovers of the sidebar belong to.
    pub(crate) fn popover_parent(&self) -> &GtkBox {
        &self.inner.body
    }

    /// The row at `place`, or the header's New button when no such row shows.
    pub(crate) fn anchor(&self, place: Place<'_>) -> gtk::Widget {
        self.inner
            .row_at(place)
            .unwrap_or_else(|| self.inner.add.clone().upcast())
    }
}

fn connect_factory(factory: &gtk::SignalListItemFactory, inner: &Rc<Inner>) {
    let weak = Rc::downgrade(inner);
    factory.connect_setup(move |_, object| {
        let (Some(inner), Some(item)) = (weak.upgrade(), object.downcast_ref::<gtk::ListItem>())
        else {
            return;
        };
        let view = Rc::new(RowView::new());
        connect_row(&inner, item, &view);
        item.set_child(Some(&view.expander));
        inner.views.borrow_mut().insert(item.clone(), view);
    });
    let views = inner.views.clone();
    factory.connect_bind(move |_, object| {
        let Some((view, item)) = view_of(&views, object) else {
            return;
        };
        let Some(row) = item.item().and_downcast::<gtk::TreeListRow>() else {
            return;
        };
        view.bind(&row);
        if let Some(data) = store::data_of(&row) {
            view.render(&data);
        }
    });
    let views = inner.views.clone();
    factory.connect_unbind(move |_, object| {
        if let Some((view, _)) = view_of(&views, object) {
            view.unbind();
        }
    });
    let views = inner.views.clone();
    factory.connect_teardown(move |_, object| {
        if let Some(item) = object.downcast_ref::<gtk::ListItem>() {
            views.borrow_mut().remove(item);
        }
    });
}

fn view_of(views: &Views, object: &glib::Object) -> Option<(Rc<RowView>, gtk::ListItem)> {
    let item = object.downcast_ref::<gtk::ListItem>()?;
    let view = views.borrow().get(item)?.clone();
    Some((view, item.clone()))
}

/// The pointer on one row, and its menu.
fn connect_row(inner: &Rc<Inner>, item: &gtk::ListItem, view: &Rc<RowView>) {
    let weak = Rc::downgrade(view);
    view.expander.connect_map(move |_| {
        if let Some(view) = weak.upgrade() {
            view.decorate();
        }
    });

    let click = gtk::GestureClick::new();
    click.set_name(Some("sidebar-click"));
    // Claimed, so the list does not also activate the row on a double click.
    click.connect_pressed(|gesture, _, _, _| {
        gesture.set_state(gtk::EventSequenceState::Claimed);
    });
    let (weak, listed) = (Rc::downgrade(inner), item.downgrade());
    click.connect_released(move |_, presses, _, _| {
        let (Some(inner), Some(item)) = (weak.upgrade(), listed.upgrade()) else {
            return;
        };
        if presses == 1 {
            let position = item.position();
            inner.focus_position(position);
            inner.activate(position);
        }
    });
    view.content.add_controller(click);

    let secondary = gtk::GestureClick::new();
    secondary.set_button(gdk::BUTTON_SECONDARY);
    let weak = Rc::downgrade(view);
    secondary.connect_pressed(move |gesture, _, _, _| {
        if let Some(view) = weak.upgrade() {
            if view.more.is_visible() {
                gesture.set_state(gtk::EventSequenceState::Claimed);
                view.more.popup();
            }
        }
    });
    view.expander.add_controller(secondary);

    let (weak, row) = (Rc::downgrade(inner), Rc::downgrade(view));
    view.more.set_create_popup_func(move |button| {
        let (Some(inner), Some(view)) = (weak.upgrade(), row.upgrade()) else {
            return;
        };
        let Some(data) = view
            .expander
            .list_row()
            .and_then(|list_row| store::data_of(&list_row))
        else {
            return;
        };
        let popover = menu::popover(
            Some(&menu::context(&data)),
            inner.commands(&data),
            &inner.emit,
        );
        let view = Rc::downgrade(&view);
        let button_weak = button.downgrade();
        popover.connect_closed(move |popover| {
            // GTK hands the keyboard back to the menu button; it belongs to the row. Only
            // then, so an intent that moved the focus elsewhere keeps it there.
            let view = view.clone();
            let (button, popover) = (button_weak.clone(), popover.downgrade());
            glib::idle_add_local_once(move || {
                if let Some(view) = view.upgrade().filter(|view| view.more_has_focus()) {
                    if let Some(row) = view.row() {
                        row.grab_focus();
                    }
                }
                let_go(&button, &popover);
            });
        });
        button.set_popover(Some(&popover));
    });
}

/// Takes a closed menu off its button. Once shown it keeps a surface of its own for as long
/// as it stays there, so the menus of a tree would add up row by row; the next press builds a
/// new one anyway.
fn let_go(button: &glib::WeakRef<gtk::MenuButton>, popover: &glib::WeakRef<gtk::Popover>) {
    let (Some(button), Some(popover)) = (button.upgrade(), popover.upgrade()) else {
        return;
    };
    // Not one opened meanwhile.
    if button.popover().as_ref() == Some(&popover) && !popover.is_visible() {
        button.set_popover(gtk::Popover::NONE);
    }
}

fn connect_list(inner: &Rc<Inner>) {
    let weak = Rc::downgrade(inner);
    inner.list.connect_activate(move |_, position| {
        if let Some(inner) = weak.upgrade() {
            inner.activate(position);
        }
    });
    let keys = gtk::EventControllerKey::new();
    keys.set_name(Some("sidebar-keys"));
    // Ahead of the list's own bindings.
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let weak = Rc::downgrade(inner);
    keys.connect_key_pressed(move |_, key, _, modifiers| match weak.upgrade() {
        Some(inner) if inner.key(key, modifiers) => glib::Propagation::Stop,
        _ => glib::Propagation::Proceed,
    });
    inner.list.add_controller(keys);
}

impl Inner {
    fn update(
        self: &Rc<Self>,
        tree: &OrganizationTree,
        minis: &BTreeMap<String, PageMini>,
        active: &str,
    ) {
        let moved = match self.shown.borrow().as_ref() {
            Some(shown)
                if shown.tree == *tree && shown.minis == *minis && shown.active == active =>
            {
                return;
            }
            Some(shown) => shown.active != active,
            None => true,
        };
        self.shown.replace(Some(Shown {
            tree: tree.clone(),
            minis: minis.clone(),
            active: active.to_owned(),
        }));
        let focused = self.focused();
        let mut open = self.store.open();
        if moved {
            open.extend(model::ancestors(tree, active));
        }
        self.store.reconcile(&model::build(tree, minis, active));
        self.store.open_rows(&open);
        self.render_rows();
        if let Some((id, position)) = focused {
            if self.focused().map(|(now, _)| now).as_ref() != Some(&id) {
                let last = self.store.rows.n_items().saturating_sub(1);
                let position = self.store.position_of(&id).unwrap_or(position.min(last));
                self.focus_position(position);
            }
        }
        // A page shown from elsewhere (the path, a key, the focused application) comes into
        // view; a redraw of the same page leaves the tree where it was scrolled.
        if moved {
            self.reveal_active();
        }
    }

    /// Redraws the rows whose data changed in place.
    fn render_rows(&self) {
        let views: Vec<_> = self.views.borrow().values().map(Rc::clone).collect();
        for view in views {
            if let Some(data) = view
                .expander
                .list_row()
                .and_then(|row| store::data_of(&row))
            {
                view.render(&data);
            }
        }
    }

    /// The row with the keyboard focus, or with it inside, and its position.
    fn focused_view(&self) -> Option<(Rc<RowView>, u32)> {
        let focus = self.list.root()?.focus()?;
        self.views.borrow().iter().find_map(|(item, view)| {
            let row = view.row()?;
            let inside = focus == row || focus.is_ancestor(&row);
            (inside && view.expander.list_row().is_some()).then(|| (view.clone(), item.position()))
        })
    }

    fn focused(&self) -> Option<(NodeId, u32)> {
        let (view, position) = self.focused_view()?;
        let id = store::id_of(&view.expander.list_row()?)?;
        Some((id, position))
    }

    fn scroll_to(&self, position: u32) {
        // GTK 4.8 has no `ListView::scroll_to`; the action is the list's own.
        let _ = self
            .list
            .activate_action("list.scroll-to-item", Some(&position.to_variant()));
    }

    /// Focuses the realized row at `position`.
    fn grab(&self, position: u32) -> bool {
        let row = self
            .views
            .borrow()
            .iter()
            .find(|(item, view)| item.position() == position && view.expander.list_row().is_some())
            .and_then(|(_, view)| view.row());
        row.is_some_and(|row| row.grab_focus())
    }

    fn focus_position(self: &Rc<Self>, position: u32) {
        self.scroll_to(position);
        if self.grab(position) {
            return;
        }
        // A new or far row takes the focus once the list has laid it out, a frame or two later.
        let weak = Rc::downgrade(self);
        let frames = Cell::new(0);
        self.list.add_tick_callback(move |_, _| {
            frames.set(frames.get() + 1);
            match weak.upgrade() {
                Some(inner) if !inner.grab(position) && frames.get() < FOCUS_FRAMES => {
                    glib::ControlFlow::Continue
                }
                _ => glib::ControlFlow::Break,
            }
        });
    }

    fn reveal_active(&self) {
        let active = match self.shown.borrow().as_ref() {
            Some(shown) => NodeId::Page(shown.active.clone()),
            None => return,
        };
        if let Some(position) = self.store.position_of(&active) {
            self.scroll_to(position);
        }
    }

    /// What a click or Enter on a row does.
    fn activate(&self, position: u32) {
        let Some(row) = self.store.rows.row(position) else {
            return;
        };
        let Some(data) = store::data_of(&row) else {
            return;
        };
        match data {
            NodeData::Profile {
                name,
                current: false,
                ..
            } => {
                row.set_expanded(true);
                (self.emit)(SidebarIntent::SelectProfile { profile: name });
            }
            NodeData::Profile { .. } | NodeData::Folder { .. } => {
                row.set_expanded(!row.is_expanded());
            }
            NodeData::Page { key, .. } => (self.emit)(SidebarIntent::SelectPage { key }),
            NodeData::NewPage { profile, beside } => {
                (self.emit)(SidebarIntent::NewPage { profile, beside });
            }
        }
    }

    /// Handles a key on the focused row; `false` leaves it to the list and the window.
    fn key(self: &Rc<Self>, key: gdk::Key, modifiers: gdk::ModifierType) -> bool {
        if modifiers.intersects(gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::ALT_MASK) {
            return false;
        }
        let Some((view, position)) = self.focused_view() else {
            return false;
        };
        // The menu button inside the row keeps the keys that press it.
        let presses = matches!(
            key,
            gdk::Key::Return | gdk::Key::KP_Enter | gdk::Key::ISO_Enter | gdk::Key::space
        );
        if presses && view.more_has_focus() {
            return false;
        }
        let Some(row) = view.expander.list_row() else {
            return false;
        };
        let last = self.store.rows.n_items().saturating_sub(1);
        match key {
            gdk::Key::Up | gdk::Key::KP_Up => self.focus_position(position.saturating_sub(1)),
            gdk::Key::Down | gdk::Key::KP_Down => self.focus_position(last.min(position + 1)),
            gdk::Key::Home | gdk::Key::KP_Home => self.focus_position(0),
            gdk::Key::End | gdk::Key::KP_End => self.focus_position(last),
            gdk::Key::Left | gdk::Key::KP_Left => {
                if row.is_expanded() {
                    row.set_expanded(false);
                } else if let Some(parent) = row.parent() {
                    self.focus_position(parent.position());
                }
            }
            gdk::Key::Right | gdk::Key::KP_Right => {
                if row.is_expanded() {
                    self.focus_position(last.min(position + 1));
                } else if row.is_expandable() {
                    row.set_expanded(true);
                }
            }
            gdk::Key::Return | gdk::Key::KP_Enter | gdk::Key::ISO_Enter | gdk::Key::space => {
                self.activate(position);
            }
            gdk::Key::Menu => view.more.popup(),
            gdk::Key::F10 if modifiers.contains(gdk::ModifierType::SHIFT_MASK) => view.more.popup(),
            gdk::Key::F2 => self.shortcut(&row, menu::Shortcut::Rename),
            gdk::Key::Delete | gdk::Key::KP_Delete => self.shortcut(&row, menu::Shortcut::Delete),
            _ => return false,
        }
        true
    }

    /// The commands of a row as things are now.
    fn commands(&self, data: &NodeData) -> Vec<menu::Command> {
        let target = self.link.borrow().as_ref().map_or(
            LinkTarget::Unavailable("Select a control first."),
            |source| source(),
        );
        let shown = self.shown.borrow();
        let active = shown.as_ref().map_or("", |shown| shown.active.as_str());
        menu::commands(data, &target, active)
    }

    /// The realized row that stands at `place`.
    fn row_at(&self, place: Place<'_>) -> Option<gtk::Widget> {
        if place == Place::Header {
            return None;
        }
        self.views.borrow().values().find_map(|view| {
            let data = store::data_of(&view.expander.list_row()?)?;
            let here = match (&data, place) {
                (NodeData::Page { key, .. }, Place::Page(wanted)) => key == wanted,
                (NodeData::Profile { name, .. }, Place::Profile(wanted)) => name == wanted,
                (NodeData::Folder { owner, name, .. }, Place::Folder { page, name: wanted }) => {
                    owner.as_deref() == Some(page) && name == wanted
                }
                (NodeData::NewPage { profile, .. }, Place::NewPage(wanted)) => profile == wanted,
                _ => false,
            };
            here.then(|| view.row())
                .flatten()
                .filter(|row| row.is_mapped())
        })
    }

    /// Sends the intent of the row's command with this shortcut, when it has one to send.
    fn shortcut(&self, row: &gtk::TreeListRow, shortcut: menu::Shortcut) {
        let intent = store::data_of(row).and_then(|data| {
            self.commands(&data)
                .into_iter()
                .find(|command| command.shortcut == Some(shortcut))
                .and_then(|command| command.intent)
        });
        if let Some(intent) = intent {
            (self.emit)(intent);
        }
    }

    /// The New menu's commands for where the window is.
    fn additions(&self) -> Vec<menu::Command> {
        let shown = self.shown.borrow();
        let place = shown.as_ref().and_then(|shown| {
            let profile = model::profile_of(&shown.tree, &shown.active)?;
            Some((
                profile.name.as_str(),
                model::top_page(profile),
                shown.active.as_str(),
            ))
        });
        menu::additions(place, &self.new_profile.borrow())
    }
}
