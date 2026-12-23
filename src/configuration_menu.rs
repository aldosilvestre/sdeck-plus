//! The app Menu, on the shared overlay anatomy (design/guided-overlays): its rows, Help and
//! Updates as pages of the same popover, the Virtual Deck section and the configuration transfer
//! entry points. Persistence belongs to the runtime worker.
use crate::{
    feature_runtime::FeatureRuntime,
    ui::{
        self,
        overlay::{menu, Decision, Popover, Tone, Width},
    },
    update_check,
    virtual_deck_ui::VirtualDeckPanel,
};
use gtk::{glib, prelude::*, Box as GtkBox, Button, Image, Label, Orientation, ResponseType};
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc,
};

const IMPORT_DETAIL: &str = "Importing replaces profiles, actions, artwork assignments and \
    settings. Reference-only imports keep local files; missing files must be selected locally. \
    Your previous configuration will be retained as a backup.";
/// Free space kept under the Menu, as the shared popovers keep it.
const MARGIN: i32 = 8;

/// What the Menu's popover shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Page {
    /// The rows and the Virtual Deck.
    #[default]
    Rows,
    Help,
    Updates,
}

#[derive(Clone)]
pub(crate) struct ConfigurationMenu(Rc<MenuState>);

struct MenuState {
    button: gtk::MenuButton,
    window: glib::WeakRef<gtk::ApplicationWindow>,
    popover: Popover,
    /// The rows and the Virtual Deck's switch, pinned over its details.
    rows: GtkBox,
    /// What scrolls under the rows: the Virtual Deck's details.
    details: GtkBox,
    help_page: GtkBox,
    updates_page: GtkBox,
    /// The rows that open a page; the focus returns to them.
    help: Button,
    updates: Button,
    /// In the header while a page is shown.
    back: Button,
    page: Cell<Page>,
    /// The page the next opening shows.
    next: Cell<Page>,
    /// What gets the focus back on close, when something beside the Menu opened it.
    return_to: RefCell<Option<glib::WeakRef<gtk::Widget>>>,
    /// The setup help's steps, as the window built them.
    #[cfg(test)]
    help_body: GtkBox,
    /// Check for updates, Update and Restart now, once the update controller exists.
    update_actions: RefCell<Option<[Button; 3]>>,
    /// The name of the shown model, which the window keeps up to date.
    device: RefCell<Rc<Cell<&'static str>>>,
    runtime: RefCell<Option<FeatureRuntime>>,
    chooser: RefCell<Option<gtk::FileChooserNative>>,
    confirmation: RefCell<Option<gtk::Dialog>>,
    /// The "Virtual Deck" section, once the window gives it one.
    virtual_deck: RefCell<Option<VirtualDeckPanel>>,
}

#[derive(Clone, Copy)]
enum Transfer {
    Import,
    Export,
}

/// What an import or export acts on, taken when the user starts it.
#[derive(Clone)]
struct Target {
    runtime: Option<FeatureRuntime>,
    device: &'static str,
}

impl Drop for MenuState {
    fn drop(&mut self) {
        if let Some(chooser) = self.chooser.get_mut().take() {
            chooser.destroy();
        }
        if let Some(dialog) = self.confirmation.get_mut().take() {
            dialog.destroy();
        }
    }
}

fn row(icon: &str, caption: &str) -> Button {
    menu::row(&menu::Row {
        icon,
        caption,
        hint: None,
        unavailable: None,
        destructive: false,
    })
}

/// A row that opens a page of the Menu: a chevron ends it.
fn page_row(icon: &str, caption: &str) -> Button {
    let button = row(icon, caption);
    if let Some(line) = button.child().and_downcast::<GtkBox>() {
        let chevron = Image::from_icon_name("go-next-symbolic");
        chevron.set_pixel_size(16);
        chevron.add_css_class("overlay-row-chevron");
        chevron.set_accessible_role(gtk::AccessibleRole::Presentation);
        line.append(&chevron);
    }
    button
}

/// Up and Down go round the rows, Home and End jump to the ends, as in the shared menus.
fn move_with_arrows(container: &GtkBox, rows: [&Button; 4]) {
    let rows = rows.map(|row| row.downgrade());
    let keys = gtk::EventControllerKey::new();
    keys.connect_key_pressed(move |_, key, _, _| {
        let rows: Vec<Button> = rows.iter().filter_map(glib::WeakRef::upgrade).collect();
        let Some(at) = rows.iter().position(|row| row.has_focus()) else {
            return glib::Propagation::Proceed;
        };
        let last = rows.len() - 1;
        let to = match key {
            gtk::gdk::Key::Down => (at + 1) % rows.len(),
            gtk::gdk::Key::Up => at.checked_sub(1).unwrap_or(last),
            gtk::gdk::Key::Home => 0,
            gtk::gdk::Key::End => last,
            _ => return glib::Propagation::Proceed,
        };
        rows[to].grab_focus();
        glib::Propagation::Stop
    });
    container.add_controller(keys);
}

/// A page of the Menu under its header.
fn page_box() -> GtkBox {
    let page = GtkBox::new(Orientation::Vertical, 12);
    page.add_css_class("app-menu-page");
    page
}

impl ConfigurationMenu {
    pub(crate) fn new(window: &gtk::ApplicationWindow, help_body: &GtkBox) -> Self {
        // The placeholder popover gives way to the shared one, which needs the button first.
        let button = ui::menu_button("open-menu-symbolic", "Menu", &gtk::Popover::new());
        let what = "Menu: help, updates, and importing or exporting the configuration.";
        button.set_tooltip_text(Some(what));
        button.update_property(&[gtk::accessible::Property::Description(what)]);
        let popover = Popover::new(&button, Width::Large, "Menu");
        // The button places its popover itself; the anatomy parented it as a plain child.
        popover.widget.unparent();
        button.set_popover(Some(&popover.widget));
        popover.widget.set_halign(gtk::Align::End);
        popover.widget.add_css_class("app-menu");
        popover.frame.body.set_spacing(0);

        let help = page_row("help-browser-symbolic", "Help");
        let updates = page_row("software-update-available-symbolic", "Updates");
        let import = row("document-open-symbolic", "Import configuration\u{2026}");
        let export = row("document-save-symbolic", "Export configuration\u{2026}");
        let rows = GtkBox::new(Orientation::Vertical, 0);
        rows.append(&help);
        rows.append(&updates);
        rows.append(&gtk::Separator::new(Orientation::Horizontal));
        rows.append(&import);
        rows.append(&export);
        move_with_arrows(&rows, [&help, &updates, &import, &export]);
        popover.frame.pin_top(&rows);

        let help_page = page_box();
        help_page.add_css_class("help-page");
        // Reachable by keyboard, so the steps can be scrolled without a pointer.
        help_page.set_focusable(true);
        help_page.update_property(&[gtk::accessible::Property::Label("Setup help")]);
        help_page.append(help_body);
        let back = ui::icon_button("go-previous-symbolic", "Back to Menu");
        back.add_css_class("overlay-back");
        back.set_valign(gtk::Align::Center);

        let menu = Self(Rc::new(MenuState {
            button: button.clone(),
            window: window.downgrade(),
            popover,
            rows,
            details: GtkBox::new(Orientation::Vertical, 0),
            help_page,
            updates_page: page_box(),
            help: help.clone(),
            updates: updates.clone(),
            back: back.clone(),
            page: Cell::default(),
            next: Cell::default(),
            return_to: RefCell::default(),
            #[cfg(test)]
            help_body: help_body.clone(),
            update_actions: RefCell::default(),
            device: RefCell::default(),
            runtime: RefCell::new(None),
            chooser: RefCell::new(None),
            confirmation: RefCell::new(None),
            virtual_deck: RefCell::new(None),
        }));
        menu.show_page(Page::Rows);
        menu.give_focus_back_to_openers();

        let weak = Rc::downgrade(&menu.0);
        button.set_create_popup_func(move |_| {
            if let Some(state) = weak.upgrade() {
                let menu = Self(state);
                let page = menu.0.next.take();
                menu.show_page(page);
                if let Some(focus) = menu.initial_focus(page) {
                    menu.0.popover.set_initial_focus(&focus);
                }
                menu.0.popover.open();
                let deck = menu.0.virtual_deck.borrow().clone();
                if let Some(deck) = deck.filter(|_| page == Page::Rows) {
                    deck.reveal();
                }
            }
        });
        for (row, page) in [(help, Page::Help), (updates, Page::Updates)] {
            let weak = Rc::downgrade(&menu.0);
            row.connect_clicked(move |_| {
                if let Some(state) = weak.upgrade() {
                    Self(state).present_page(page);
                }
            });
        }
        let weak = Rc::downgrade(&menu.0);
        back.connect_clicked(move |_| {
            if let Some(state) = weak.upgrade() {
                Self(state).back_to_rows();
            }
        });
        for (item, transfer) in [(import, Transfer::Import), (export, Transfer::Export)] {
            let weak = Rc::downgrade(&menu.0);
            item.connect_clicked(move |_| {
                if let Some(state) = weak.upgrade() {
                    let menu = Self(state);
                    menu.0.button.popdown();
                    if let Some(chooser) = menu.create_chooser(transfer) {
                        chooser.show();
                    }
                }
            });
        }
        menu
    }

    /// Puts `page` in the popover, its header and its action row with it.
    fn show_page(&self, page: Page) {
        let state = &self.0;
        let frame = &state.popover.frame;
        state.page.set(page);
        while let Some(child) = frame.body.first_child() {
            frame.body.remove(&child);
        }
        let (content, title, subtitle) = match page {
            Page::Rows => (&state.details, "Menu", None),
            Page::Help => (&state.help_page, "Setup help", None),
            Page::Updates => (
                &state.updates_page,
                "Updates",
                Some(concat!("sdeck-plus ", env!("CARGO_PKG_VERSION"))),
            ),
        };
        frame.body.append(content);
        frame.top.set_visible(page == Page::Rows);
        frame.header.title.set_text(title);
        frame.header.set_subtitle(subtitle);
        frame.header.root.set_visible(page != Page::Rows);
        let in_header = state.back.parent().is_some();
        if page == Page::Rows && in_header {
            frame.header.root.remove(&state.back);
        } else if page != Page::Rows && !in_header {
            frame.header.root.prepend(&state.back);
        }
        frame
            .footer
            .root
            .set_visible(page == Page::Updates && state.update_actions.borrow().is_some());
        self.sync_scroller();
        if state.popover.widget.is_visible() {
            self.fit();
            if let Some(focus) = self.initial_focus(page) {
                focus.grab_focus();
            }
        }
    }

    /// Under the rows there is something to scroll only while the Virtual Deck has details.
    fn sync_scroller(&self) {
        let details = self.0.page.get() != Page::Rows
            || self
                .0
                .details
                .first_child()
                .is_some_and(|section| section.get_visible());
        self.0.popover.frame.scroller.set_visible(details);
    }

    /// Bounds the scrolling body by the room under the Menu button, as opening it does.
    fn fit(&self) {
        let Some(window) = self.0.window.upgrade() else {
            return;
        };
        let Some(bounds) = self.0.button.compute_bounds(&window) else {
            return;
        };
        let room = window.height() - (bounds.y() + bounds.height()).ceil() as i32 - MARGIN;
        // The popover's 1px edge is around the frame.
        self.0
            .popover
            .frame
            .fit(Width::Large.pixels() - 2, room - 2);
    }

    /// What has the focus when `page` shows.
    fn initial_focus(&self, page: Page) -> Option<gtk::Widget> {
        match page {
            // The password the Virtual Deck is asking for, else the first row.
            Page::Rows => self
                .0
                .virtual_deck
                .borrow()
                .as_ref()
                .and_then(VirtualDeckPanel::asking)
                .or_else(|| Some(self.0.help.clone().upcast())),
            Page::Help => Some(self.0.back.clone().upcast()),
            Page::Updates => {
                // The primary action when one can be taken, else the check.
                let usable =
                    self.0
                        .update_actions
                        .borrow()
                        .as_ref()
                        .and_then(|[manual, update, restart]| {
                            [restart, update, manual]
                                .into_iter()
                                .find(|button| button.get_visible() && button.is_sensitive())
                                .cloned()
                        });
                Some(usable.unwrap_or_else(|| self.0.back.clone()).upcast())
            }
        }
    }

    /// Shows `page`, opening the Menu if it is closed.
    fn present_page(&self, page: Page) {
        if self.0.popover.widget.is_visible() {
            self.show_page(page);
        } else {
            self.0.next.set(page);
            self.0.button.popup();
        }
    }

    /// The shared popover gives the focus back to what had it, but takes GTK's own move to the
    /// Menu button for another owner; an opener beside the button gets it here, after both.
    fn give_focus_back_to_openers(&self) {
        let weak = Rc::downgrade(&self.0);
        self.0.popover.widget.connect_closed(move |_| {
            let Some(state) = weak.upgrade() else { return };
            let Some(opener) = state.return_to.take().and_then(|opener| opener.upgrade()) else {
                return;
            };
            let button = state.button.downgrade();
            glib::idle_add_local_once(move || {
                let Some(window) = opener.root().and_downcast::<gtk::Window>() else {
                    return;
                };
                let left_on_the_menu = gtk::prelude::GtkWindowExt::focus(&window)
                    .zip(button.upgrade())
                    .is_none_or(|(focus, button)| focus.is_ancestor(&button));
                if left_on_the_menu {
                    opener.grab_focus();
                }
            });
        });
    }

    fn back_to_rows(&self) {
        let opener = match self.0.page.get() {
            Page::Updates => self.0.updates.clone(),
            Page::Help | Page::Rows => self.0.help.clone(),
        };
        self.show_page(Page::Rows);
        opener.grab_focus();
    }

    /// The content of the Updates page.
    pub(crate) fn add_updates(&self, body: &GtkBox) {
        self.0.updates_page.append(body);
    }

    /// Connects the update controller's widgets: the header indicator opens the Updates page, its
    /// actions form the page's action row and its badge sits on the Menu's Updates row.
    pub(crate) fn bind_updates(&self, panel: &update_check::Panel) {
        let weak = Rc::downgrade(&self.0);
        panel.indicator.connect_clicked(move |indicator| {
            if let Some(state) = weak.upgrade() {
                let opener = indicator.upcast_ref::<gtk::Widget>().downgrade();
                state.return_to.replace(Some(opener));
                Self(state).present_updates();
            }
        });
        let footer = &self.0.popover.frame.footer;
        let actions = [
            panel.manual.clone(),
            panel.update.clone(),
            panel.restart.clone(),
        ];
        for action in &actions {
            footer.primary(action);
        }
        footer.root.set_visible(self.0.page.get() == Page::Updates);
        self.0.update_actions.replace(Some(actions));
        if let Some(line) = self.0.updates.child().and_downcast::<GtkBox>() {
            // After the caption, before the chevron.
            let caption = line.first_child().and_then(|icon| icon.next_sibling());
            line.insert_child_after(&panel.badge, caption.as_ref());
        }
    }

    /// Put the Virtual Deck below Export configuration, after a hairline: its switch with the
    /// rows, its details under them, scrolling. Only the app's window has one; the menu keeps it
    /// alive.
    pub(crate) fn attach_virtual_deck(&self, panel: &VirtualDeckPanel) {
        if let Some(previous) = self.0.virtual_deck.replace(Some(panel.clone())) {
            if let Some(separator) = previous.row().prev_sibling() {
                self.0.rows.remove(&separator);
            }
            self.0.rows.remove(previous.row());
            self.0.details.remove(previous.section());
        }
        self.0
            .rows
            .append(&gtk::Separator::new(Orientation::Horizontal));
        self.0.rows.append(panel.row());
        self.0.details.append(panel.section());
        let weak = Rc::downgrade(&self.0);
        panel.section().connect_visible_notify(move |_| {
            if let Some(state) = weak.upgrade() {
                Self(state).sync_scroller();
            }
        });
        self.sync_scroller();
        let what =
            "Menu: help, updates, importing or exporting the configuration, and the Virtual Deck.";
        self.0.button.set_tooltip_text(Some(what));
        self.0
            .button
            .update_property(&[gtk::accessible::Property::Description(what)]);
    }

    /// The virtual deck section, when the menu has one.
    #[cfg(test)]
    pub(crate) fn virtual_deck(&self) -> Option<VirtualDeckPanel> {
        self.0.virtual_deck.borrow().clone()
    }

    pub(crate) fn present_updates(&self) {
        self.present_page(Page::Updates);
    }

    pub(crate) fn button(&self) -> &gtk::MenuButton {
        &self.0.button
    }

    pub(crate) fn bind(&self, runtime: FeatureRuntime) {
        self.0.runtime.replace(Some(runtime));
    }

    /// Takes the shown model's name from `device`, which the window writes whenever it shows
    /// another model.
    pub(crate) fn follow_device(&self, device: Rc<Cell<&'static str>>) {
        self.0.device.replace(device);
    }

    /// The runtime import and export act on.
    #[cfg(test)]
    pub(crate) fn bound_runtime(&self) -> Option<FeatureRuntime> {
        self.0.runtime.borrow().clone()
    }

    fn target(&self) -> Target {
        Target {
            runtime: self.0.runtime.borrow().clone(),
            device: self.0.device.borrow().get(),
        }
    }

    fn create_chooser(&self, transfer: Transfer) -> Option<gtk::FileChooserNative> {
        let window = self.0.window.upgrade()?;
        if let Some(chooser) = self.0.chooser.borrow_mut().take() {
            chooser.destroy();
        }
        let (title, action, accept) = match transfer {
            Transfer::Import => ("Import configuration", gtk::FileChooserAction::Open, "Open"),
            Transfer::Export => ("Export configuration", gtk::FileChooserAction::Save, "Save"),
        };
        let chooser = gtk::FileChooserNative::new(
            Some(title),
            Some(&window),
            action,
            Some(accept),
            Some("Cancel"),
        );
        chooser.set_modal(true);
        let filter = gtk::FileFilter::new();
        filter.set_name(Some("SDeck Plus configuration (*.sdeck-plus.json)"));
        filter.add_pattern("*.sdeck-plus.json");
        chooser.add_filter(&filter);
        chooser.set_filter(&filter);
        if let Transfer::Export = transfer {
            chooser.set_current_name("configuration.sdeck-plus.json");
        }
        // The operation belongs to the session shown when the user started it.
        let target = self.target();
        let weak = Rc::downgrade(&self.0);
        chooser.connect_response(move |chooser, response| {
            if let Some(state) = weak.upgrade() {
                let menu = Self(state);
                let current = menu.0.chooser.borrow().as_ref() == Some(chooser);
                if current {
                    menu.0.chooser.borrow_mut().take();
                    if response == ResponseType::Accept {
                        match chooser.file().and_then(|file| file.path()) {
                            Some(path) => menu.selected_path_for(transfer, path, target.clone()),
                            None => {
                                if let Some(runtime) = target.runtime.as_ref() {
                                    runtime.report("Choose a local configuration file.", true);
                                }
                            }
                        }
                    }
                }
            }
            chooser.destroy();
        });
        self.0.chooser.replace(Some(chooser.clone()));
        Some(chooser)
    }

    fn selected_path_for(&self, transfer: Transfer, path: PathBuf, target: Target) {
        match transfer {
            Transfer::Import => self.confirm_import(path, target),
            Transfer::Export => {
                if let Some(runtime) = target.runtime {
                    runtime.export_configuration(path);
                }
            }
        }
    }

    /// The review of an import: replacing a configuration is decided before anything happens.
    fn confirm_import(&self, path: PathBuf, target: Target) {
        let Some(window) = self.0.window.upgrade() else {
            return;
        };
        if let Some(dialog) = self.0.confirmation.borrow_mut().take() {
            dialog.destroy();
        }
        let title = match target.device {
            "" => "Replace the configuration?".to_string(),
            device => format!("Replace the {device} configuration?"),
        };
        let dialog = Decision {
            title: &title,
            detail: IMPORT_DETAIL,
            confirm: "Import",
            tone: Tone::Error,
            icon: "document-open-symbolic",
        }
        .dialog(Some(window.upcast_ref()));
        // The chosen file, whole.
        let file = Label::new(Some(&path.to_string_lossy()));
        file.add_css_class("reference-chip");
        file.set_xalign(0.0);
        file.set_wrap(true);
        file.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        file.set_max_width_chars(40);
        file.set_selectable(true);
        dialog.content_area().append(&file);
        let weak = Rc::downgrade(&self.0);
        dialog.connect_response(move |dialog, response| {
            if let Some(state) = weak.upgrade() {
                let current = state.confirmation.borrow().as_ref() == Some(dialog);
                if current {
                    state.confirmation.borrow_mut().take();
                    if response == ResponseType::Accept {
                        if let Some(runtime) = target.runtime.as_ref() {
                            runtime.import_configuration(path.clone());
                        }
                    }
                }
            }
            dialog.destroy();
        });
        let weak = Rc::downgrade(&self.0);
        dialog.connect_close_request(move |dialog| {
            if let Some(state) = weak.upgrade() {
                if state.confirmation.borrow().as_ref() == Some(dialog) {
                    state.confirmation.borrow_mut().take();
                }
            }
            glib::Propagation::Proceed
        });
        self.0.confirmation.replace(Some(dialog.clone()));
        dialog.present();
    }

    #[cfg(test)]
    pub(crate) fn chooser_for_test(&self, import: bool) -> Option<gtk::FileChooserNative> {
        self.create_chooser(if import {
            Transfer::Import
        } else {
            Transfer::Export
        })
    }

    #[cfg(test)]
    pub(crate) fn select_path_for_test(&self, import: bool, path: PathBuf) {
        let target = self.target();
        self.selected_path_for(
            if import {
                Transfer::Import
            } else {
                Transfer::Export
            },
            path,
            target,
        );
    }

    #[cfg(test)]
    pub(crate) fn confirmation_for_test(&self) -> Option<gtk::Dialog> {
        self.0.confirmation.borrow().clone()
    }

    /// The setup help's steps, shown or not.
    #[cfg(test)]
    pub(crate) fn help_for_test(&self) -> GtkBox {
        self.0.help_body.clone()
    }
}
