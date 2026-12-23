//! [`ManagePlugins`]: the sidebar footer's popover over the installed plugins (odd/tasks/
//! guided-workspace.md T5 and T10, `design/guided-overlays/01-popovers-and-menus.html#o=plugins`):
//! each plugin with its switch, state, Details, Remove and presets; problems and skipped folders
//! in words; Add plugin and Update plugins. Details, a preset and the skipped folders are pages
//! of the same popover, so applying a preset needs no second dialog: its page lists everything it
//! creates and carries the one Apply button.
//!
//! The component holds no registry. The window gives it [`PluginsData`] through
//! [`ManagePlugins::set_data`], says how its work goes through [`ManagePlugins::set_activity`]
//! and acts on the [`PluginIntent`]s it reports. Nothing is enabled, applied, run or removed
//! here. Its widgets only answer while a [`ManagePlugins`] handle is kept.
//!
//! Keyboard: the focus starts on the first switch; Escape goes back one page and, on the list,
//! closes; the focus returns to what opened the page or the popover.

// TEMPORARY (T5 wiring): the component is not used by the window yet. Remove this attribute,
// and the `unused_imports` one below, when the window is wired to it.
#![allow(dead_code)]

mod data;
mod fit;
mod list;
mod pages;

#[allow(unused_imports)]
pub(crate) use data::{
    Activity, PluginEntry, PluginIntent, PluginsData, PresetEntry, PresetOutcome, RequirementEntry,
    SkippedFolder,
};
pub(in crate::studio) use fit::{focus_back, Room};

use crate::ui::{
    self,
    overlay::{Note, Popover, Tone, Width},
};
use gtk::{gdk, glib, prelude::*, Box as GtkBox, Button, Label, Orientation};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

const WIDTH: Width = Width::Large;
const SUBTITLE: &str = "Plugins add actions. Nothing runs until you turn one on.";
const UPDATE: &str = "Update plugins";
const UPDATE_ICON: &str = "view-refresh-symbolic";

/// Widget names of the controls, so the focus survives a rebuild.
const KEY: &str = "mp:";
const BACK: &str = "mp:back";
const ADD: &str = "mp:add";
const UPDATING: &str = "mp:update";
const SKIPPED: &str = "mp:skipped";

fn switch_key(id: &str) -> String {
    format!("{KEY}switch:{id}")
}

fn details_key(id: &str) -> String {
    format!("{KEY}details:{id}")
}

/// What the popover shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum Page {
    #[default]
    List,
    Details(String),
    Preset {
        plugin: String,
        preset: String,
    },
    Skipped,
}

struct Inner {
    popover: Popover,
    room: Room,
    back: Button,
    /// The list's action row: Add plugin and Update plugins.
    actions: GtkBox,
    update: Button,
    /// A preset page's action row.
    cancel: Button,
    apply: Button,
    data: RefCell<PluginsData>,
    activity: RefCell<Activity>,
    page: RefCell<Page>,
    /// The control that opened the page, to give the focus back to.
    opener: RefCell<Option<String>>,
    /// Update plugins had the focus when it became busy.
    update_focused: Cell<bool>,
    emit: Box<dyn Fn(PluginIntent)>,
}

#[derive(Clone)]
pub(crate) struct ManagePlugins {
    inner: Rc<Inner>,
}

impl ManagePlugins {
    /// The popover of `anchor`, the footer's Plugins row. It opens above it.
    pub(crate) fn new(
        anchor: &impl IsA<gtk::Widget>,
        on_intent: impl Fn(PluginIntent) + 'static,
    ) -> Self {
        let popover = Popover::new(anchor, WIDTH, "Plugins");
        popover.set_side(gtk::PositionType::Top);
        popover.widget.set_halign(gtk::Align::Start);
        popover.widget.add_css_class("manage-plugins");

        let back = ui::icon_button("go-previous-symbolic", "Back to Plugins");
        back.add_css_class("overlay-close");
        back.set_valign(gtk::Align::Center);
        back.set_widget_name(BACK);
        popover.frame.header.root.prepend(&back);

        let actions = GtkBox::new(Orientation::Horizontal, 8);
        let add = ui::button("list-add-symbolic", "Add plugin\u{2026}");
        add.update_property(&[gtk::accessible::Property::Label("Add plugin")]);
        add.set_widget_name(ADD);
        let update = ui::button(UPDATE_ICON, UPDATE);
        update.set_widget_name(UPDATING);
        actions.append(&add);
        actions.append(&update);
        popover.frame.footer.root.prepend(&actions);
        let cancel = popover.frame.footer.cancel("Cancel");
        cancel.set_widget_name("mp:cancel");
        let apply = Button::with_label("Apply");
        apply.add_css_class("suggested-action");
        apply.update_property(&[gtk::accessible::Property::Label("Apply")]);
        apply.set_widget_name("mp:confirm");
        popover.frame.footer.primary(&apply);

        let inner = Rc::new(Inner {
            popover,
            room: Room::default(),
            back,
            actions,
            update,
            cancel,
            apply,
            data: RefCell::default(),
            activity: RefCell::default(),
            page: RefCell::default(),
            opener: RefCell::default(),
            update_focused: Cell::new(false),
            emit: Box::new(on_intent),
        });
        inner.connect(&add);
        inner.render();
        Self { inner }
    }

    /// What there is to show. The focus stays on the same control; a page whose plugin or
    /// preset is gone gives way to the list.
    pub(crate) fn set_data(&self, data: PluginsData) {
        *self.inner.data.borrow_mut() = data;
        self.inner.rebuild();
    }

    /// Update plugins is busy, or how something ended. A result shows above the list's actions
    /// until the popover is opened again.
    pub(crate) fn set_activity(&self, activity: Activity) {
        let inner = &self.inner;
        let busy = activity == Activity::Updating;
        if busy && inner.focused().as_deref() == Some(UPDATING) {
            inner.update_focused.set(true);
        }
        *inner.activity.borrow_mut() = activity;
        inner.rebuild();
        if !busy && inner.update_focused.take() && inner.popover.widget.is_mapped() {
            focus_back(&inner.popover.widget, &inner.update);
        }
    }

    /// Opens on the list.
    pub(crate) fn open(&self) {
        let inner = &self.inner;
        if !inner.popover.widget.get_visible() {
            *inner.page.borrow_mut() = Page::List;
            inner.opener.borrow_mut().take();
            let mut activity = inner.activity.borrow_mut();
            if *activity != Activity::Updating {
                *activity = Activity::Idle;
            }
            drop(activity);
            inner.render();
        }
        inner.room.open(&inner.popover, WIDTH);
    }

    pub(crate) fn close(&self) {
        self.inner.popover.close();
    }

    pub(crate) fn popover(&self) -> &gtk::Popover {
        &self.inner.popover.widget
    }
}

impl Inner {
    /// The controls that live as long as the popover, and Escape.
    fn connect(self: &Rc<Self>, add: &Button) {
        let on = |button: &Button, action: fn(&Rc<Inner>)| {
            let weak = Rc::downgrade(self);
            button.connect_clicked(move |_| {
                if let Some(inner) = weak.upgrade() {
                    action(&inner);
                }
            });
        };
        on(&self.back, Inner::go_back);
        on(&self.cancel, Inner::go_back);
        on(add, |inner| inner.close_and_emit(PluginIntent::AddPlugin));
        on(&self.update, |inner| {
            (inner.emit)(PluginIntent::UpdatePlugins);
        });
        on(&self.apply, |inner| {
            let page = inner.page.borrow().clone();
            if let Page::Preset { plugin, preset } = page {
                inner.close_and_emit(PluginIntent::ApplyPreset { plugin, preset });
            }
        });
        // Before the overlay's own Escape: from a page it goes back to the list.
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, _| {
            let Some(inner) = weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            if key != gdk::Key::Escape || *inner.page.borrow() == Page::List {
                return glib::Propagation::Proceed;
            }
            inner.go_back();
            glib::Propagation::Stop
        });
        self.popover.widget.add_controller(keys);
    }

    /// The popover leaves first, so that what the window opens takes the focus.
    fn close_and_emit(&self, intent: PluginIntent) {
        self.popover.close();
        (self.emit)(intent);
    }

    /// Shows `page`, remembering the control that asked for it.
    fn go_to(self: &Rc<Self>, page: Page, opener: String) {
        *self.page.borrow_mut() = page;
        *self.opener.borrow_mut() = Some(opener);
        self.render();
        self.room.refit(&self.popover, WIDTH);
        self.back.grab_focus();
    }

    fn go_back(self: &Rc<Self>) {
        *self.page.borrow_mut() = Page::List;
        let opener = self.opener.borrow_mut().take();
        self.render();
        self.room.refit(&self.popover, WIDTH);
        if !opener.is_some_and(|name| self.focus(&name)) {
            self.focus_home();
        }
    }

    /// Renders what changed, keeping the focus on the same control.
    fn rebuild(self: &Rc<Self>) {
        let focused = self.focused();
        self.render();
        self.room.refit(&self.popover, WIDTH);
        let Some(name) = focused.filter(|_| self.popover.widget.is_mapped()) else {
            return;
        };
        match self.find(&name).filter(|control| control.is_visible()) {
            Some(control) if control.is_sensitive() => {
                control.grab_focus();
            }
            // Busy: it gets the focus back when the window says how it ended.
            Some(_) if name == UPDATING => {}
            _ => self.focus_home(),
        }
    }

    /// The name of the control of this popover that has the focus.
    fn focused(&self) -> Option<String> {
        let window = self.popover.widget.root().and_downcast::<gtk::Window>()?;
        let mut widget = gtk::prelude::GtkWindowExt::focus(&window)?;
        loop {
            let name = widget.widget_name();
            if name.starts_with(KEY) {
                return Some(name.into());
            }
            widget = widget.parent()?;
        }
    }

    /// The control named `name` in the popover as it is now.
    fn find(&self, name: &str) -> Option<gtk::Widget> {
        fn search(widget: &gtk::Widget, name: &str) -> Option<gtk::Widget> {
            if widget.widget_name() == name {
                return Some(widget.clone());
            }
            let mut child = widget.first_child();
            while let Some(current) = child {
                if let Some(found) = search(&current, name) {
                    return Some(found);
                }
                child = current.next_sibling();
            }
            None
        }
        search(self.popover.frame.root.upcast_ref(), name)
    }

    fn focus(&self, name: &str) -> bool {
        self.find(name)
            .is_some_and(|control| control.is_sensitive() && control.grab_focus())
    }

    /// Where the focus goes when what had it is gone.
    fn focus_home(&self) {
        if *self.page.borrow() != Page::List {
            self.back.grab_focus();
            return;
        }
        let first = self.data.borrow().plugins.first().map(|p| p.id.clone());
        if !first.is_some_and(|id| self.focus(&switch_key(&id))) {
            self.focus(ADD);
        }
    }

    fn render(self: &Rc<Self>) {
        let data = self.data.borrow().clone();
        let body = &self.popover.frame.body;
        while let Some(child) = body.first_child() {
            body.remove(&child);
        }
        self.popover.frame.clear_bottom();
        let page = self.page.borrow().clone();
        let shown = match &page {
            Page::List => None,
            Page::Details(id) => pages::details(&data, id, body),
            Page::Preset { plugin, preset } => pages::preset(&data, plugin, preset, body),
            Page::Skipped => pages::skipped(&data, body),
        };
        let list = shown.is_none();
        let (title, subtitle) = match shown {
            Some(heading) => {
                if let Some(apply) = heading.apply {
                    self.apply.set_sensitive(apply);
                }
                (heading.title, heading.subtitle)
            }
            None => {
                // The page asked for has nothing to show any more.
                *self.page.borrow_mut() = Page::List;
                list::build(self, &data, body);
                ("Plugins".to_owned(), Some(SUBTITLE.to_owned()))
            }
        };
        let header = &self.popover.frame.header;
        header.title.set_text(&title);
        header.set_subtitle(subtitle.as_deref());
        self.popover
            .widget
            .update_property(&[gtk::accessible::Property::Label(&title)]);
        self.back.set_visible(!list);
        let preset = !list && matches!(page, Page::Preset { .. });
        self.actions.set_visible(list);
        self.cancel.set_visible(preset);
        self.apply.set_visible(preset);
        self.popover.frame.footer.root.set_visible(list || preset);
        self.show_activity(list);
    }

    /// The Update plugins button, busy or not, and the last result.
    fn show_activity(&self, list: bool) {
        let activity = self.activity.borrow().clone();
        let busy = activity == Activity::Updating;
        if busy {
            let content = GtkBox::new(Orientation::Horizontal, 8);
            let spinner = gtk::Spinner::new();
            spinner.set_spinning(true);
            content.append(&spinner);
            content.append(&Label::new(Some("Updating\u{2026}")));
            self.update.set_child(Some(&content));
        } else {
            ui::decorate_button(&self.update, UPDATE_ICON, UPDATE);
        }
        self.update.set_sensitive(!busy);
        let result = match &activity {
            Activity::Succeeded(message) => Some((Tone::Success, message)),
            Activity::Failed(message) => Some((Tone::Error, message)),
            Activity::Idle | Activity::Updating => None,
        };
        if let Some((tone, message)) = result.filter(|_| list) {
            self.popover
                .frame
                .pin_bottom(&Note::new(tone, None, message).root);
        }
    }
}
