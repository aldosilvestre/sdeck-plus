//! The window's header: title, connection badge and state, update indicator, Menu and its
//! setup help, and the texts worded after the shown model's controls.

use crate::{configuration_menu, ui, update_check, virtual_deck_ui, APP_NAME};
use gtk::{prelude::*, ApplicationWindow, Box as GtkBox, Button, Label, Orientation};
use sdeck_plus::event_api::ConnectionState;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

/// What belongs to the window rather than to a model: the title, the
/// connection status, the update indicator and the menus.
pub(crate) struct Header {
    pub(crate) root: GtkBox,
    pub(crate) status: Label,
    /// "Virtual Deck on · N viewers" while the Virtual Deck is on.
    pub(crate) virtual_badge: Label,
    pub(crate) connection_detail: Label,
    pub(crate) configuration_menu: configuration_menu::ConfigurationMenu,
    pub(crate) setup_help: SetupHelp,
    pub(crate) update_panel: RefCell<Option<update_check::Panel>>,
    #[cfg(test)]
    pub(crate) help_menu: gtk::MenuButton,
}

pub(crate) fn build_header(window: &ApplicationWindow) -> Header {
    let header = GtkBox::new(Orientation::Horizontal, 10);
    header.add_css_class("studio-header");
    let logo = gtk::Image::from_icon_name(APP_NAME);
    logo.set_pixel_size(26);
    header.append(&logo);
    let title_row = GtkBox::new(Orientation::Horizontal, 12);
    header.append(&title_row);
    let title = Label::new(Some("SDECK-PLUS"));
    title.add_css_class("title");
    title.set_xalign(0.0);
    title.set_hexpand(false);
    title.set_valign(gtk::Align::Center);
    title_row.append(&title);
    let spacer = GtkBox::new(Orientation::Horizontal, 0);
    spacer.set_hexpand(true);
    title_row.append(&spacer);
    // What the badge says in words, with the USB ids or the reason, opens from it.
    let connection_detail = Label::new(None);
    connection_detail.add_css_class("muted");
    connection_detail.add_css_class("connection-detail");
    let status = Label::new(None);
    status.add_css_class("status");
    title_row.append(&connection_button(&status, &connection_detail));
    // Shown by the virtual deck while it is on, in the badge style, violet.
    let virtual_badge = Label::new(None);
    virtual_badge.add_css_class("status");
    virtual_badge.add_css_class("status-virtual");
    virtual_badge.set_valign(gtk::Align::Center);
    virtual_badge.set_visible(false);
    title_row.append(&virtual_badge);
    let help_body = GtkBox::new(Orientation::Vertical, 16);
    let mut steps = Vec::new();
    for (icon, title, explanation) in [
        ("input-gaming-symbolic", "1. Select a control", HELP_SELECT),
        (
            "preferences-system-symbolic",
            "2. Choose what it does",
            HELP_CONFIGURE,
        ),
        (
            "media-playback-start-symbolic",
            "3. How it looks and when it runs",
            HELP_FINISH,
        ),
        ("view-list-symbolic", "Profiles and pages", HELP_PROFILES),
        ("view-grid-symbolic", "Touch strip pages", HELP_TOUCH_PAGES),
    ] {
        let step = GtkBox::new(Orientation::Vertical, 8);
        step.append(&ui::section_heading(icon, title));
        let text = ui::helper(explanation);
        step.append(&text);
        help_body.append(&step);
        steps.push((step, text));
    }
    // The steps that name controls follow the shown model (see `SetupHelp::follow`).
    let setup_help = SetupHelp {
        select: steps[0].1.clone(),
        configure: steps[1].1.clone(),
        touch_pages: steps[4].0.clone(),
        device: Rc::default(),
    };
    let configuration_menu = configuration_menu::ConfigurationMenu::new(window, &help_body);
    configuration_menu.follow_device(setup_help.device.clone());
    let update_panel = update_check::Panel::new();
    configuration_menu.add_updates(&update_panel.body);
    update_panel.indicator.set_valign(gtk::Align::Center);
    title_row.append(&update_panel.indicator);
    // The one Menu button stays here for every model shown: far right, level with the title.
    let help_menu = configuration_menu.button().clone();
    help_menu.set_halign(gtk::Align::End);
    help_menu.set_valign(gtk::Align::Center);
    title_row.append(&help_menu);

    show_connection_state(
        &status,
        &connection_detail,
        &ConnectionState::Searching,
        None,
    );
    Header {
        root: header,
        status,
        virtual_badge,
        connection_detail,
        configuration_menu,
        setup_help,
        update_panel: RefCell::new(Some(update_panel)),
        #[cfg(test)]
        help_menu,
    }
}

/// The header's connection badge. Activating it opens what the state means: the advice or what
/// is live (with several decks, how many of each), then the USB ids or the technical reason.
fn connection_button(status: &Label, detail: &Label) -> Button {
    let button = Button::new();
    button.add_css_class("connection-button");
    button.set_has_frame(false);
    button.set_valign(gtk::Align::Center);
    button.set_child(Some(status));
    let popover = ui::overlay::Popover::new(&button, ui::overlay::Width::Medium, "Connection");
    popover.widget.add_css_class("connection-popover");
    detail.set_xalign(0.0);
    detail.set_wrap(true);
    detail.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    detail.set_max_width_chars(36);
    popover.frame.body.append(detail);
    let hint = ui::helper("");
    // The USB ids and the reason can be copied; opening shows no text caret.
    hint.set_selectable(true);
    hint.set_focusable(false);
    detail
        .bind_property("tooltip-text", &hint, "label")
        .sync_create()
        .build();
    popover.frame.body.append(&hint);
    let weak = button.downgrade();
    status.connect_label_notify(move |status| {
        if let Some(button) = weak.upgrade() {
            button.update_property(&[gtk::accessible::Property::Label(&format!(
                "Connection: {}. Show details",
                status.text()
            ))]);
        }
    });
    button.connect_clicked(move |_| popover.open());
    button
}

/// Setup help, step 1, for a model with dials and a touch strip.
const HELP_SELECT: &str = "Click a key, dial or touch section on the deck. The line above the touch strip selects the whole strip. Dials have separate press and rotation events.";
/// Setup help, step 2, for a model with dials and a touch strip.
const HELP_CONFIGURE: &str = "What it does, in the panel at the right, lists every action: search or pick one, or drag it onto a key or dial. For a key choose Press or Hold 2 seconds under the preview, for a dial Press, Turn right or Turn left. It saves as soon as it is complete; otherwise the panel says what is missing and saves once you fill that in. For touch events, choose the event under the preview.";
/// Setup help, step 3.
const HELP_FINISH: &str = "How it looks sets the button text, a picture or live information. When it runs sets a page to return to afterwards and shows the profile's Automatic switching. Changes are saved as you make them: Undo takes them back, Remove clears the control and Test action runs the saved action now.";
/// Setup help: the sidebar.
const HELP_PROFILES: &str = "Profiles and pages, at the left, shows them all. New\u{2026} adds a profile, folder or page, and the Options button of a row renames or deletes a page or folder, or deletes a profile and sets its Automatic switching. Plugins (with Add plugin and Update plugins), OBS Studio and the Current device are at the bottom.";
/// Setup help, for a model with a touch strip.
const HELP_TOUCH_PAGES: &str = "Touchscreen pages belong to the profile. Select the touch strip and open How it looks to add or choose a Touch page. Swiping left or right changes page unless you bind Swipe left or Swipe right to something else.";

/// The steps of the setup help that name the shown model's controls.
#[derive(Clone)]
pub(crate) struct SetupHelp {
    select: Label,
    configure: Label,
    /// The touch strip pages step, shown only for a model with a touch strip.
    touch_pages: GtkBox,
    /// The shown model's name, which the Menu's import review names.
    device: Rc<Cell<&'static str>>,
}

impl SetupHelp {
    /// Describe only the controls `model` has; the Stream Deck + text is unchanged.
    pub(crate) fn follow(&self, model: &sdeck_plus::device_model::DeviceModel) {
        self.select.set_text(&help_select(model));
        self.configure.set_text(&help_configure(model));
        self.touch_pages.set_visible(model.has_touch());
        self.device.set(model.name);
    }
}

/// `parts` as a sentence lists them: "a", "a <conjunction> b", "a, b <conjunction> c".
fn word_list(parts: &[&str], conjunction: &str) -> String {
    match parts {
        [] => String::new(),
        [only] => (*only).to_owned(),
        [first @ .., last] => format!("{} {conjunction} {last}", first.join(", ")),
    }
}

fn help_select(model: &sdeck_plus::device_model::DeviceModel) -> String {
    if model.dials > 0 && model.has_touch() {
        return HELP_SELECT.to_owned();
    }
    let mut parts = vec!["a key"];
    if model.dials > 0 {
        parts.push("a dial");
    }
    if model.has_touch() {
        parts.push("the touch strip");
    }
    if model.has_info_window() {
        parts.push("the info window");
    }
    if model.touch_buttons > 0 {
        parts.push("a touch button");
    }
    if model.has_keypad_background() {
        parts.push("the background");
    }
    let mut text = format!("Click {} on the deck.", word_list(&parts, "or"));
    if model.dials > 0 {
        text.push_str(" Dials have separate press and rotation events.");
    }
    text
}

fn help_configure(model: &sdeck_plus::device_model::DeviceModel) -> String {
    if model.dials > 0 {
        return HELP_CONFIGURE.to_owned();
    }
    let mut text = "What it does, in the panel at the right, lists every action: search or pick one, or drag it onto a key. For a key choose Press or Hold 2 seconds under the preview. It saves as soon as it is complete; otherwise the panel says what is missing and saves once you fill that in.".to_owned();
    if model.has_touch() {
        text.push_str(" For touch events, choose the event under the preview.");
    }
    text
}

/// The New profile tooltip, naming what a profile of `model` holds.
pub(crate) fn new_profile_tooltip(model: &sdeck_plus::device_model::DeviceModel) -> String {
    let mut parts = vec!["keys"];
    if model.dials > 0 {
        parts.push("dials");
    }
    parts.push("pages");
    if model.has_touch() {
        parts.push("touch strip");
    }
    if model.touch_buttons > 0 {
        parts.push("touch buttons");
    }
    format!(
        "New profile: add a profile with its own {}.",
        word_list(&parts, "and")
    )
}

/// The live-information tooltip: only a model with dials and a touch strip
/// draws a dial's or a touch section's information on a section.
pub(crate) fn info_tooltip(model: &sdeck_plus::device_model::DeviceModel) -> String {
    const WHAT: &str = "Replaces the image with a live picture, such as the volume or the time.";
    if model.dials > 0 && model.has_touch() {
        format!("{WHAT} Dials, and a tap or hold on a touch section, draw it on that section.")
    } else {
        WHAT.to_owned()
    }
}

/// Presents the device connection in plain language: a semantic badge plus a
/// short next step. Technical identifiers and worker diagnostics stay in the
/// tooltip. `last` is the model that was connected last, when there was one.
/// Returns whether the device is connected.
pub(crate) fn show_connection_state(
    status: &Label,
    detail: &Label,
    state: &ConnectionState,
    last: Option<&'static sdeck_plus::device_model::DeviceModel>,
) -> bool {
    use sdeck_plus::device_model::DeviceModel;
    let usb_ids = |pids: String| format!("USB device VID 0FD9 / PID {pids}");
    let every_model = || {
        usb_ids(
            DeviceModel::supported()
                .map(|model| model.pid_list(", "))
                .collect::<Vec<_>>()
                .join(", "),
        )
    };
    // The virtual deck has no USB ids: the app serves it in a web page.
    let usb_id = |model: Option<&DeviceModel>| match model {
        Some(model) if model.is_virtual() => virtual_deck_line(model),
        Some(model) => usb_ids(model.pid_list(" or ")),
        None => every_model(),
    };
    let name = last.map_or("Stream Deck", |model| model.name);
    // Six model names do not fit the header: the tooltip lists the ids.
    let not_connected = "No Stream Deck connected — plug one in".to_owned();
    let (badge, tone, text, hint) = match state {
        ConnectionState::Searching => (
            "Not connected",
            "status-idle",
            not_connected,
            format!("Looking for the {}", every_model()),
        ),
        // Discovery reports a missing device as unavailable on every retry.
        ConnectionState::Unavailable(reason) if reason.starts_with("Device not found") => (
            "Not connected",
            "status-idle",
            not_connected,
            reason.clone(),
        ),
        ConnectionState::Unavailable(reason) => (
            "Unavailable",
            "status-error",
            format!("{name} found but unavailable — hover for details"),
            format!("{reason}\n{}", usb_id(last)),
        ),
        ConnectionState::Disconnected { reason, model, .. } if model.is_virtual() => (
            "Disconnected",
            "status-idle",
            format!("{} turned off — turn it on from the Menu", model.name),
            format!("{reason}\n{}", virtual_deck_line(model)),
        ),
        ConnectionState::Disconnected { reason, .. } => (
            "Disconnected",
            "status-idle",
            format!("{name} disconnected — plug it back in"),
            format!("{reason}\n{}", usb_id(last)),
        ),
        ConnectionState::Connected { model, .. } if model.is_virtual() => (
            "Connected",
            "status-online",
            virtual_deck_line(model),
            format!(
                "{} connected — {} are live\n{} · web page input and artwork active",
                model.name,
                model.live_controls(),
                virtual_deck_line(model)
            ),
        ),
        ConnectionState::Connected { model, .. } => (
            "Connected",
            "status-online",
            format!(
                "{} connected — {} are live",
                model.name,
                model.live_controls()
            ),
            format!("{} · HID input and artwork active", usb_id(Some(model))),
        ),
    };
    paint_status(status, detail, (badge, tone), &text, &hint);
    state.is_connected()
}

/// "Virtual Deck — served at http://192.168.1.50:8765/" while the Virtual
/// Deck is on, in place of USB ids (the model's name).
fn virtual_deck_line(model: &sdeck_plus::device_model::DeviceModel) -> String {
    match virtual_deck_ui::served_at() {
        Some(url) => format!("{} — served at {url}", model.name),
        None => format!("{} — served by this app in a web page", model.name),
    }
}

fn paint_status(
    status: &Label,
    detail: &Label,
    (badge, tone): (&str, &str),
    text: &str,
    hint: &str,
) {
    status.set_text(badge);
    for class in ["status-idle", "status-online", "status-error"] {
        status.remove_css_class(class);
    }
    status.add_css_class(tone);
    detail.set_text(text);
    for label in [status, detail] {
        label.set_tooltip_text(Some(hint));
    }
}

/// The header while several devices are connected: each model once, with a
/// count when two units of one model are plugged in.
pub(crate) fn show_connected_devices(
    status: &Label,
    detail: &Label,
    models: &[&'static sdeck_plus::device_model::DeviceModel],
) {
    // Supported order, whichever plugged in first; the virtual deck comes last.
    let grouped: Vec<(&'static sdeck_plus::device_model::DeviceModel, usize)> =
        sdeck_plus::device_model::DeviceModel::connectable()
            .filter_map(|model| {
                let count = models.iter().filter(|known| **known == model).count();
                (count > 0).then_some((model, count))
            })
            .collect();
    let names: Vec<String> = grouped
        .iter()
        .map(|(model, count)| match count {
            1 => model.name.to_owned(),
            count => format!("{} x{count}", model.name),
        })
        .collect();
    let list = match names.as_slice() {
        [] => String::new(),
        [only] => only.clone(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    };
    let pids: Vec<String> = grouped
        .iter()
        .filter(|(model, _)| !model.is_virtual())
        .map(|(model, _)| model.pid_list(" or "))
        .collect();
    let connected: Vec<_> = grouped.iter().map(|(model, _)| *model).collect();
    let text = format!(
        "{list} connected — {} are live",
        sdeck_plus::device_model::DeviceModel::live_controls_of(&connected)
    );
    // The line may be ellipsized: the tooltip carries the whole sentence.
    let mut hint = text.clone();
    if !pids.is_empty() {
        hint.push_str(&format!(
            "\nUSB device VID 0FD9 / PID {} · HID input and artwork active",
            pids.join(" and ")
        ));
    }
    for (model, _) in grouped.iter().filter(|(model, _)| model.is_virtual()) {
        hint.push('\n');
        hint.push_str(&virtual_deck_line(model));
    }
    paint_status(status, detail, ("Connected", "status-online"), &text, &hint);
}
