//! The sidebar's footer: the plugins, OBS and the current device. Like the tree it only reports
//! intents; the window says what each row shows.

use super::{Emit, SidebarIntent};
use crate::ui;
use gtk::{prelude::*, Box as GtkBox, Button, Image, Label, Orientation};
use sdeck_plus::device_model::DeviceModel;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

/// The footer's device row and its selector, as tests read them.
#[cfg(test)]
#[derive(Clone)]
pub(crate) struct DeviceSelector {
    pub(crate) root: GtkBox,
    pub(crate) dropdown: gtk::DropDown,
    pub(crate) names: gtk::StringList,
}

/// What the window last learned about OBS.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ObsState {
    Unchecked,
    Connected,
    Failed,
}

impl ObsState {
    fn caption(self) -> &'static str {
        match self {
            Self::Unchecked => "Not checked",
            Self::Connected => "Connected",
            Self::Failed => "Not connected",
        }
    }

    fn tone(self) -> &'static str {
        match self {
            Self::Unchecked => "sidebar-dot-idle",
            Self::Connected => "sidebar-dot-online",
            Self::Failed => "sidebar-dot-error",
        }
    }
}

#[derive(Clone)]
pub(crate) struct Footer {
    pub(super) root: GtkBox,
    #[cfg(test)]
    device: GtkBox,
    plugins: Button,
    plugins_detail: Label,
    obs: Button,
    obs_detail: Label,
    obs_dot: GtkBox,
    device_name: Label,
    picker: gtk::DropDown,
    names: gtk::StringList,
    /// The models the selector lists, in order.
    listed: Rc<RefCell<Vec<&'static DeviceModel>>>,
    /// Set while the window fills the selector, so that reports nothing.
    filling: Rc<Cell<bool>>,
}

/// The icon, title and state of a footer row, inside its button.
fn summary(icon: &str, title: &str, detail: &Label) -> GtkBox {
    let line = GtkBox::new(Orientation::Horizontal, 8);
    line.append(&Image::from_icon_name(icon));
    line.append(&Label::new(Some(title)));
    detail.set_xalign(0.0);
    detail.set_hexpand(true);
    detail.set_ellipsize(gtk::pango::EllipsizeMode::End);
    detail.add_css_class("sidebar-foot-detail");
    line.append(detail);
    line
}

/// The rows of the device selector.
fn name_factory(ellipsize: gtk::pango::EllipsizeMode) -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(move |_, item| {
        if let Some(item) = item.downcast_ref::<gtk::ListItem>() {
            let label = Label::new(None);
            label.set_xalign(0.0);
            label.set_ellipsize(ellipsize);
            item.set_child(Some(&label));
        }
    });
    factory.connect_bind(|_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let name = item.item().and_downcast::<gtk::StringObject>();
        let label = item.child().and_downcast::<Label>();
        if let (Some(name), Some(label)) = (name, label) {
            label.set_text(&name.string());
        }
    });
    factory
}

fn foot_button(class: &str) -> Button {
    let button = Button::new();
    button.add_css_class("flat");
    button.add_css_class("sidebar-foot-main");
    button.add_css_class(class);
    button.set_hexpand(true);
    button
}

fn sends(button: &Button, emit: &Emit, intent: SidebarIntent) {
    let emit = emit.clone();
    button.connect_clicked(move |_| emit(intent.clone()));
}

impl Footer {
    pub(super) fn new(emit: &Emit) -> Self {
        let root = GtkBox::new(Orientation::Vertical, 2);
        root.add_css_class("sidebar-footer");

        let plugins_detail = Label::new(None);
        plugins_detail.add_css_class("sidebar-plugins-detail");
        let plugins = foot_button("sidebar-plugins");
        plugins.set_child(Some(&summary(
            "application-x-addon-symbolic",
            "Plugins",
            &plugins_detail,
        )));
        plugins.set_tooltip_text(Some("Plugins"));
        sends(&plugins, emit, SidebarIntent::ManagePlugins);
        let tool = |icon: &str, name: &str, class: &str, intent| {
            let button = ui::icon_button(icon, name);
            button.set_has_frame(false);
            button.add_css_class("flat");
            button.add_css_class("sidebar-foot-tool");
            button.add_css_class(class);
            sends(&button, emit, intent);
            button
        };
        let row = GtkBox::new(Orientation::Horizontal, 2);
        row.append(&plugins);
        row.append(&tool(
            "list-add-symbolic",
            "Add plugin",
            "sidebar-plugin-add",
            SidebarIntent::AddPlugin,
        ));
        row.append(&tool(
            "view-refresh-symbolic",
            "Update plugins",
            "sidebar-plugin-update",
            SidebarIntent::UpdatePlugins,
        ));
        root.append(&row);

        let obs_detail = Label::new(None);
        obs_detail.add_css_class("sidebar-obs-detail");
        let obs_dot = GtkBox::new(Orientation::Horizontal, 0);
        obs_dot.add_css_class("sidebar-dot");
        obs_dot.set_valign(gtk::Align::Center);
        let obs = foot_button("sidebar-obs");
        let line = summary("camera-video-symbolic", "OBS Studio", &obs_detail);
        line.append(&obs_dot);
        obs.set_child(Some(&line));
        obs.set_tooltip_text(Some("OBS Studio settings"));
        sends(&obs, emit, SidebarIntent::OpenObsSettings);
        root.append(&obs);

        let device = GtkBox::new(Orientation::Horizontal, 8);
        device.add_css_class("sidebar-device");
        device.append(&Image::from_icon_name("view-grid-symbolic"));
        let caption = Label::new(Some("Current"));
        caption.add_css_class("sidebar-foot-detail");
        device.append(&caption);
        let device_name = Label::new(None);
        device_name.set_xalign(0.0);
        device_name.set_hexpand(true);
        device_name.set_ellipsize(gtk::pango::EllipsizeMode::End);
        device_name.add_css_class("sidebar-device-name");
        device.append(&device_name);
        let names = gtk::StringList::new(&[]);
        let picker = gtk::DropDown::new(Some(names.clone()), gtk::Expression::NONE);
        // Long model names are cut in the button and whole in the open list.
        picker.set_list_factory(Some(&name_factory(gtk::pango::EllipsizeMode::None)));
        picker.set_factory(Some(&name_factory(gtk::pango::EllipsizeMode::End)));
        picker.set_hexpand(true);
        picker.set_visible(false);
        picker.add_css_class("sidebar-device-picker");
        picker.update_property(&[gtk::accessible::Property::Label("Current device")]);
        picker.set_tooltip_text(Some("Choose the Stream Deck to configure"));
        device.append(&picker);
        root.append(&device);

        let listed: Rc<RefCell<Vec<&'static DeviceModel>>> = Rc::default();
        let filling = Rc::new(Cell::new(false));
        {
            let (emit, listed, filling) = (emit.clone(), listed.clone(), filling.clone());
            picker.connect_selected_notify(move |picker| {
                if filling.get() {
                    return;
                }
                let chosen = listed.borrow().get(picker.selected() as usize).copied();
                if let Some(model) = chosen {
                    emit(SidebarIntent::SelectDevice(model));
                }
            });
        }
        let footer = Self {
            root,
            #[cfg(test)]
            device,
            plugins,
            plugins_detail,
            obs,
            obs_detail,
            obs_dot,
            device_name,
            picker,
            names,
            listed,
            filling,
        };
        footer.set_plugins(0, 0);
        footer.set_obs(ObsState::Unchecked);
        footer
    }

    /// How many of the installed plugins are on.
    pub(crate) fn set_plugins(&self, enabled: usize, installed: usize) {
        // The row is narrow beside its two tools: the accessible name says it whole.
        let (detail, spoken) = if installed == 0 {
            ("None".to_owned(), "None installed".to_owned())
        } else {
            let on = format!("{enabled} on");
            (on.clone(), on)
        };
        self.plugins_detail.set_text(&detail);
        self.plugins
            .update_property(&[gtk::accessible::Property::Label(&format!(
                "Plugins. {spoken}"
            ))]);
    }

    pub(crate) fn set_obs(&self, state: ObsState) {
        self.obs_detail.set_text(state.caption());
        for other in [ObsState::Unchecked, ObsState::Connected, ObsState::Failed] {
            self.obs_dot.remove_css_class(other.tone());
        }
        self.obs_dot.add_css_class(state.tone());
        self.obs
            .update_property(&[gtk::accessible::Property::Label(&format!(
                "OBS Studio settings. {}",
                state.caption()
            ))]);
    }

    /// The connected models and the one the window shows: a label for one, a selector for more.
    pub(crate) fn set_devices(
        &self,
        connected: &[&'static DeviceModel],
        shown: &'static DeviceModel,
    ) {
        self.filling.set(true);
        if *self.listed.borrow() != connected {
            let names: Vec<&str> = connected.iter().map(|model| model.name).collect();
            self.names.splice(0, self.names.n_items(), &names);
            *self.listed.borrow_mut() = connected.to_vec();
        }
        if let Some(index) = connected.iter().position(|model| *model == shown) {
            self.picker.set_selected(index as u32);
        }
        self.filling.set(false);
        let choice = connected.len() > 1;
        self.picker.set_visible(choice);
        self.picker.set_focusable(choice);
        self.device_name.set_visible(!choice);
        self.device_name.set_text(shown.name);
    }

    /// Whether the keyboard is on the device selector.
    pub(crate) fn picker_has_focus(&self) -> bool {
        self.picker
            .root()
            .and_then(|root| root.focus())
            .is_some_and(|focus| {
                focus == *self.picker.upcast_ref::<gtk::Widget>() || focus.is_ancestor(&self.picker)
            })
    }

    /// Takes the keyboard to the device selector.
    pub(crate) fn focus_picker(&self) {
        self.picker.grab_focus();
    }

    #[cfg(test)]
    pub(crate) fn device_selector(&self) -> DeviceSelector {
        DeviceSelector {
            root: self.device.clone(),
            dropdown: self.picker.clone(),
            names: self.names.clone(),
        }
    }

    /// Where a popover of the plugins' management opens from.
    pub(crate) fn plugins_anchor(&self) -> &Button {
        &self.plugins
    }

    /// Where a popover of the OBS settings opens from.
    pub(crate) fn obs_anchor(&self) -> &Button {
        &self.obs
    }
}
