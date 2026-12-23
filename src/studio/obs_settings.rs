//! [`ObsSettings`]: the sidebar footer's popover with the OBS connection form (odd/tasks/
//! guided-workspace.md T5 and T10, `design/guided-overlays/01-popovers-and-menus.html#o=obs`):
//! the local WebSocket endpoint, the password, Test connection and Save settings, with the
//! result in words.
//!
//! The component reads and writes no file and opens no connection. The window gives it the
//! loaded settings through [`ObsSettings::set_config`], answers each [`ObsIntent`] with
//! [`ObsSettings::set_outcome`], and shows [`ObsSettings::state`] in the footer row. The
//! password is only ever masked, and [`ObsConfig`]'s `Debug` hides it, so an intent printed by
//! a log does too. Its widgets only answer while an [`ObsSettings`] handle is kept.
//!
//! Closing discards what was typed and not saved: the form opens with the stored settings.
//! Enter saves; Escape, Cancel and a click elsewhere in the window close. Losing the focus does
//! not: the password is often copied from OBS's own window ([`Popover::set_form`]).

use crate::{
    studio::{
        manage_plugins::{focus_back, Room},
        sidebar::ObsState,
    },
    ui::{
        self,
        overlay::{Field, Note, Popover, Tone, Width},
    },
};
use gtk::{prelude::*, Box as GtkBox, Button, Entry, Label, Orientation};
use sdeck_plus::obs::{ObsConfig, ObsStatus};
use std::{
    cell::{Cell, RefCell},
    io,
    rc::Rc,
};

const WIDTH: Width = Width::Medium;
const IDLE: &str = "Connection tests query state only.";

/// What the user asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ObsIntent {
    /// Probe OBS with these settings; change nothing.
    Test(ObsConfig),
    /// Store these settings.
    Save(ObsConfig),
}

/// How an intent ended. Each carries the whole sentence to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ObsOutcome {
    /// Such as [`connected_sentence`].
    Connected(String),
    ConnectionFailed(String),
    Saved,
    SaveFailed(String),
}

/// What a successful probe says.
pub(crate) fn connected_sentence(status: &ObsStatus) -> String {
    let on = |active| if active { "on" } else { "off" };
    format!(
        "OBS connected \u{b7} Scene: {} \u{b7} Recording: {} \u{b7} Streaming: {}",
        status.current_scene,
        on(status.recording),
        on(status.streaming)
    )
}

/// The request that is waiting for its outcome.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Request {
    Test,
    Save,
}

struct Inner {
    popover: Popover,
    room: Room,
    endpoint: Entry,
    endpoint_field: Field,
    password: Entry,
    password_field: Field,
    spinner: gtk::Spinner,
    status: Label,
    test: Button,
    save: Button,
    stored: RefCell<ObsConfig>,
    /// `false` while the stored settings cannot be read: nothing may replace them.
    usable: Cell<bool>,
    /// The request that is waiting for its outcome, and its settings.
    pending: RefCell<Option<(Request, ObsConfig)>>,
    /// The button that had the focus when it sent the request.
    started_from: Cell<Option<Request>>,
    /// What is known about the stored settings.
    state: Cell<ObsState>,
    /// A test of settings that are not stored (yet).
    tried: RefCell<Option<(ObsConfig, ObsState)>>,
    result: RefCell<Option<(Tone, String)>>,
    emit: Box<dyn Fn(ObsIntent)>,
}

#[derive(Clone)]
pub(crate) struct ObsSettings {
    inner: Rc<Inner>,
}

impl ObsSettings {
    /// The popover of `anchor`, the footer's OBS row. It opens above it.
    pub(crate) fn new(
        anchor: &impl IsA<gtk::Widget>,
        on_intent: impl Fn(ObsIntent) + 'static,
    ) -> Self {
        let popover = Popover::new(anchor, WIDTH, "OBS Studio");
        popover.set_form();
        popover.set_side(gtk::PositionType::Top);
        popover.widget.set_halign(gtk::Align::Start);
        popover.set_subtitle("Address and password used for OBS actions.");
        let body = &popover.frame.body;
        body.append(&ui::helper(
            "Enable the WebSocket server in OBS under Tools, then enter its local address and password.",
        ));
        let endpoint = Entry::builder().hexpand(true).width_chars(16).build();
        let password = Entry::builder()
            .visibility(false)
            .input_purpose(gtk::InputPurpose::Password)
            .hexpand(true)
            .width_chars(16)
            .build();
        let endpoint_field = Field::new("Local WebSocket endpoint", &endpoint);
        let password_field = Field::new("Password", &password);
        body.append(&endpoint_field.root);
        body.append(&password_field.root);

        let row = GtkBox::new(Orientation::Horizontal, 8);
        let spinner = gtk::Spinner::new();
        spinner.set_valign(gtk::Align::Center);
        let status = Label::builder()
            .label(IDLE)
            .xalign(0.0)
            .wrap(true)
            .max_width_chars(20)
            .hexpand(true)
            .accessible_role(gtk::AccessibleRole::Status)
            .build();
        status.add_css_class("overlay-field-help");
        let test = ui::button("network-transmit-receive-symbolic", "Test connection");
        test.set_valign(gtk::Align::Center);
        row.append(&spinner);
        row.append(&status);
        row.append(&test);
        body.append(&row);

        let cancel = popover.frame.footer.cancel("Cancel");
        let save = Button::with_label("Save settings");
        save.add_css_class("suggested-action");
        save.update_property(&[gtk::accessible::Property::Label("Save settings")]);
        popover.frame.footer.primary(&save);
        let close = popover.closer();
        cancel.connect_clicked(move |_| close());

        let inner = Rc::new(Inner {
            popover,
            room: Room::default(),
            endpoint,
            endpoint_field,
            password,
            password_field,
            spinner,
            status,
            test,
            save,
            stored: RefCell::default(),
            usable: Cell::new(true),
            pending: RefCell::default(),
            started_from: Cell::new(None),
            state: Cell::new(ObsState::Unchecked),
            tried: RefCell::default(),
            result: RefCell::default(),
            emit: Box::new(on_intent),
        });
        inner.connect();
        inner.fill();
        inner.render();
        Self { inner }
    }

    /// The settings as they were loaded. An error disables the form: an unreadable file is
    /// never replaced.
    pub(crate) fn set_config(&self, config: io::Result<ObsConfig>) {
        let inner = &self.inner;
        inner.pending.borrow_mut().take();
        inner.tried.borrow_mut().take();
        inner.usable.set(config.is_ok());
        let (stored, state, result) = match config {
            Ok(config) => (config, ObsState::Unchecked, None),
            Err(error) => (
                ObsConfig::default(),
                ObsState::Failed,
                Some((
                    Tone::Error,
                    format!(
                        "OBS settings unavailable: {error}. Repair obs.json; original retained."
                    ),
                )),
            ),
        };
        *inner.stored.borrow_mut() = stored;
        inner.state.set(state);
        *inner.result.borrow_mut() = result;
        inner.fill();
        inner.render();
    }

    /// How the last request ended. Without one waiting it is ignored: the settings were loaded
    /// again meanwhile, so it says nothing about them.
    pub(crate) fn set_outcome(&self, outcome: ObsOutcome) {
        let inner = &self.inner;
        let Some((_, sent)) = inner.pending.borrow_mut().take() else {
            return;
        };
        let result = match outcome {
            ObsOutcome::Connected(sentence) => {
                inner.tested(sent, ObsState::Connected);
                (Tone::Success, sentence)
            }
            ObsOutcome::ConnectionFailed(message) => {
                inner.tested(sent, ObsState::Failed);
                (Tone::Error, message)
            }
            ObsOutcome::Saved => {
                inner.saved(sent);
                (Tone::Success, "OBS settings saved.".to_owned())
            }
            ObsOutcome::SaveFailed(message) => (Tone::Error, message),
        };
        *inner.result.borrow_mut() = Some(result);
        inner.render();
        if let Some(request) = inner.started_from.take() {
            if inner.popover.widget.is_mapped() {
                let button = match request {
                    Request::Test => &inner.test,
                    Request::Save => &inner.save,
                };
                focus_back(&inner.popover.widget, button);
            }
        }
    }

    /// What the footer row says: what is known about the stored settings.
    pub(crate) fn state(&self) -> ObsState {
        self.inner.state.get()
    }

    pub(crate) fn open(&self) {
        let inner = &self.inner;
        // Set aside, it is coming back with what was typed.
        if !inner.popover.widget.get_visible() && !inner.popover.is_set_aside() {
            inner.fill();
            inner.render();
        }
        inner.room.open(&inner.popover, WIDTH);
    }

    #[cfg(test)]
    pub(crate) fn close(&self) {
        self.inner.popover.close();
    }

    #[cfg(test)]
    pub(crate) fn popover(&self) -> &gtk::Popover {
        &self.inner.popover.widget
    }
}

impl Inner {
    fn connect(self: &Rc<Self>) {
        for (button, request) in [(&self.test, Request::Test), (&self.save, Request::Save)] {
            let weak = Rc::downgrade(self);
            button.connect_clicked(move |button| {
                if let Some(inner) = weak.upgrade() {
                    if button.has_focus() {
                        inner.started_from.set(Some(request));
                    }
                    inner.send(request);
                }
            });
        }
        for entry in [&self.endpoint, &self.password] {
            let weak = Rc::downgrade(self);
            entry.connect_activate(move |_| {
                if let Some(inner) = weak.upgrade() {
                    inner.send(Request::Save);
                }
            });
            let weak = Rc::downgrade(self);
            entry.connect_changed(move |entry| {
                if let Some(inner) = weak.upgrade() {
                    inner.field_of(entry).set_error(None);
                    inner.room.refit(&inner.popover, WIDTH);
                }
            });
        }
    }

    fn field_of(&self, entry: &Entry) -> &Field {
        if *entry == self.password {
            &self.password_field
        } else {
            &self.endpoint_field
        }
    }

    /// The stored settings in the entries; nothing when they could not be read.
    fn fill(&self) {
        let stored = self.stored.borrow().clone();
        let usable = self.usable.get();
        self.endpoint
            .set_text(if usable { &stored.endpoint } else { "" });
        self.password
            .set_text(if usable { &stored.password } else { "" });
        self.endpoint_field.set_error(None);
        self.password_field.set_error(None);
    }

    /// Checks the form and reports it; what is wrong is said under its field instead.
    fn send(&self, request: Request) {
        if !self.usable.get() || self.pending.borrow().is_some() {
            return;
        }
        let config = ObsConfig {
            endpoint: self.endpoint.text().into(),
            password: self.password.text().into(),
        };
        // The address alone first, so that each error lands under its own field.
        let address = ObsConfig {
            endpoint: config.endpoint.clone(),
            password: String::new(),
        };
        let wrong = match (address.validate(), config.validate()) {
            (Err(error), _) => Some((&self.endpoint, &self.endpoint_field, error)),
            (Ok(()), Err(error)) => Some((&self.password, &self.password_field, error)),
            (Ok(()), Ok(())) => None,
        };
        if let Some((entry, field, error)) = wrong {
            self.started_from.set(None);
            // An earlier attempt's result says nothing about this one.
            self.result.borrow_mut().take();
            field.set_error(Some(&error.to_string()));
            self.render();
            entry.grab_focus();
            return;
        }
        *self.pending.borrow_mut() = Some((request, config.clone()));
        self.result.borrow_mut().take();
        self.render();
        // Last, with nothing borrowed: the window may answer at once.
        (self.emit)(match request {
            Request::Test => ObsIntent::Test(config),
            Request::Save => ObsIntent::Save(config),
        });
    }

    /// A probe of `tested` answered; only the stored settings' result is the footer's.
    fn tested(&self, tested: ObsConfig, state: ObsState) {
        if tested == *self.stored.borrow() {
            self.state.set(state);
        } else {
            *self.tried.borrow_mut() = Some((tested, state));
        }
    }

    /// `saved` is now what is stored.
    fn saved(&self, saved: ObsConfig) {
        let tried = self.tried.borrow_mut().take();
        if saved != *self.stored.borrow() {
            let known = tried
                .filter(|(config, _)| *config == saved)
                .map_or(ObsState::Unchecked, |(_, state)| state);
            self.state.set(known);
            *self.stored.borrow_mut() = saved;
        }
    }

    fn render(&self) {
        let usable = self.usable.get();
        let waiting = self.pending.borrow().as_ref().map(|(request, _)| *request);
        self.endpoint.set_sensitive(usable);
        self.password.set_sensitive(usable);
        self.test.set_sensitive(usable && waiting.is_none());
        self.save.set_sensitive(usable && waiting.is_none());
        self.spinner.set_visible(waiting.is_some());
        self.spinner.set_spinning(waiting.is_some());
        self.status.set_text(match waiting {
            Some(Request::Test) => "Testing connection\u{2026}",
            Some(Request::Save) => "Saving settings\u{2026}",
            None => IDLE,
        });
        self.popover.frame.clear_bottom();
        if let Some((tone, words)) = self.result.borrow().as_ref() {
            self.popover
                .frame
                .pin_bottom(&Note::new(*tone, None, words).root);
        }
        self.room.refit(&self.popover, WIDTH);
    }
}
