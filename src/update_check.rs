//! Release checks own their worker; GTK receives only values, never worker widgets. The widgets
//! here are the Menu's Updates page (design/guided-overlays) and the header indicator.
use crate::ui::overlay::{note_around, Tone};
use gtk::{gio, glib, prelude::*};
use serde::Deserialize;
use std::{
    cell::{Cell, RefCell},
    io::{self, Read},
    path::PathBuf,
    process::{Command, Stdio},
    rc::Rc,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

const LIMIT: usize = 262144;
const INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub(crate) enum UpdateState {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available(String),
    Unavailable,
}

/// A known newer release is only replaced by a completed check, never by an
/// in-flight or failed one.
pub(crate) fn retain_known(previous: &UpdateState, next: UpdateState) -> UpdateState {
    match (previous, &next) {
        (UpdateState::Available(_), UpdateState::Checking | UpdateState::Unavailable) => {
            previous.clone()
        }
        _ => next,
    }
}

pub(crate) fn parse_tag(tag: &str) -> Option<(u64, u64, u64)> {
    let mut parts = tag.strip_prefix('v')?.split('.');
    let mut number = || {
        let s = parts.next()?;
        if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        s.parse().ok()
    };
    let version = (number()?, number()?, number()?);
    if parts.next().is_some() {
        None
    } else {
        Some(version)
    }
}

pub(crate) fn check(
    runner: impl FnOnce(&str, &[&str]) -> io::Result<Vec<u8>>,
    current: &str,
) -> UpdateState {
    let agent = format!("User-Agent: sdeck-plus/{current}");
    let args = [
        "-fsS",
        "--proto",
        "=https",
        "--max-time",
        "8",
        "--max-filesize",
        "262144",
        "-H",
        "Accept: application/vnd.github+json",
        "-H",
        &agent,
        "https://api.github.com/repos/aldosilvestre/sdeck-plus/releases/latest",
    ];
    let Ok(bytes) = runner("curl", &args) else {
        return UpdateState::Unavailable;
    };
    if bytes.len() > LIMIT {
        return UpdateState::Unavailable;
    }
    #[derive(Deserialize)]
    struct Release {
        tag_name: String,
        draft: bool,
        prerelease: bool,
    }
    let Ok(release) = serde_json::from_slice::<Release>(&bytes) else {
        return UpdateState::Unavailable;
    };
    if release.draft || release.prerelease {
        return UpdateState::Unavailable;
    }
    let (Some(latest), Some(current)) = (
        parse_tag(&release.tag_name),
        parse_tag(&format!("v{current}")),
    ) else {
        return UpdateState::Unavailable;
    };
    if latest > current {
        UpdateState::Available(release.tag_name)
    } else {
        UpdateState::UpToDate
    }
}

fn curl(program: &str, args: &[&str]) -> io::Result<Vec<u8>> {
    // Do not load curlrc: it can enable redirects or override the bounded request.
    let mut child = Command::new(program)
        .arg("-q")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let result = (|| {
        let mut bytes = Vec::new();
        child
            .stdout
            .take()
            .ok_or_else(|| io::Error::other("missing stdout"))?
            .take((LIMIT + 1) as u64)
            .read_to_end(&mut bytes)?;
        if bytes.len() > LIMIT {
            return Err(io::Error::other("release response too large"));
        }
        if !child.wait()?.success() {
            return Err(io::Error::other("curl failed"));
        }
        Ok(bytes)
    })();
    if result.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    result
}

#[derive(Default)]
pub(crate) struct Gate {
    in_flight: bool,
    completed: Option<Duration>,
}
impl Gate {
    pub(crate) fn begin(&mut self, enabled: bool, manual: bool, now: Duration) -> bool {
        if self.in_flight
            || (!manual
                && (!enabled
                    || self
                        .completed
                        .is_some_and(|last| now.saturating_sub(last) < INTERVAL)))
        {
            return false;
        }
        self.in_flight = true;
        true
    }
    pub(crate) fn complete(&mut self, now: Duration) {
        self.in_flight = false;
        self.completed = Some(now);
    }
}

/// Keep a status to a fixed visual size; the full text stays in the tooltip.
fn compact(text: &str) -> String {
    const LINES: usize = 6;
    const CHARS: usize = LINES * 38;
    let mut lines = text.lines();
    let mut shown = lines.by_ref().take(LINES).collect::<Vec<_>>().join("\n");
    let mut cut = lines.next().is_some();
    if shown.chars().count() > CHARS {
        shown = shown.chars().take(CHARS - 1).collect();
        cut = true;
    }
    if cut {
        shown.push('…');
    }
    shown
}

/// How the state of the release is drawn.
#[derive(Clone, Copy)]
enum Look {
    /// Words only: nothing was checked.
    Plain,
    /// A spinner while something runs.
    Busy,
    /// The shared note, in a tone.
    Note(Tone),
}

/// The state of the release: the status line, what completes it, and how both are drawn.
#[derive(Clone)]
struct StateNote {
    root: gtk::Box,
    icon: gtk::Image,
    spinner: gtk::Spinner,
    detail: gtk::Label,
}

/// A label of the state note, wrapping inside the Menu.
fn state_label() -> gtk::Label {
    let label = gtk::Label::new(None);
    label.set_xalign(0.0);
    label.set_wrap(true);
    label.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    label.set_max_width_chars(38);
    label
}

impl StateNote {
    fn new(status: &gtk::Label) -> Self {
        let root = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        root.add_css_class("updates-state");
        let icon = gtk::Image::new();
        icon.set_pixel_size(16);
        icon.set_valign(gtk::Align::Start);
        icon.add_css_class("overlay-note-icon");
        icon.set_accessible_role(gtk::AccessibleRole::Presentation);
        root.append(&icon);
        let spinner = gtk::Spinner::new();
        spinner.set_valign(gtk::Align::Start);
        root.append(&spinner);
        let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
        text.set_hexpand(true);
        text.append(status);
        let detail = state_label();
        text.append(&detail);
        root.append(&text);
        Self {
            root,
            icon,
            spinner,
            detail,
        }
    }

    /// Draws `status` in `look`, with `detail` under it as its bold title's words.
    fn show(&self, status: &gtk::Label, look: Look, detail: Option<&str>) {
        for class in [
            "overlay-note",
            "info",
            "success",
            "warning",
            "error",
            "neutral",
        ] {
            self.root.remove_css_class(class);
        }
        if let Look::Note(tone) = look {
            self.root.add_css_class("overlay-note");
            self.root.add_css_class(tone.class());
            self.icon.set_icon_name(Some(tone.icon()));
        }
        self.icon.set_visible(matches!(look, Look::Note(_)));
        self.spinner.set_visible(matches!(look, Look::Busy));
        self.spinner.set_spinning(matches!(look, Look::Busy));
        self.detail.set_text(detail.unwrap_or_default());
        self.detail.set_visible(detail.is_some());
        if detail.is_some() {
            status.add_css_class("overlay-note-title");
        } else {
            status.remove_css_class("overlay-note-title");
        }
    }
}

#[derive(Clone)]
pub(crate) struct Panel {
    /// The content of the Updates page.
    pub(crate) body: gtk::Box,
    pub(crate) status: gtk::Label,
    pub(crate) manual: gtk::Button,
    pub(crate) automatic: gtk::CheckButton,
    pub(crate) indicator: gtk::Button,
    error: gtk::Label,
    pub(crate) update: gtk::Button,
    pub(crate) restart: gtk::Button,
    pub(crate) guidance: gtk::Label,
    /// The waiting release, on the Menu's Updates row.
    pub(crate) badge: gtk::Label,
    state: StateNote,
}
impl Panel {
    pub(crate) fn new() -> Self {
        let body = gtk::Box::new(gtk::Orientation::Vertical, 10);
        let status = state_label();
        // Installer output is long; keep the page short and show the rest on hover.
        status.set_lines(6);
        status.set_ellipsize(gtk::pango::EllipsizeMode::End);
        let state = StateNote::new(&status);
        state.show(&status, Look::Plain, None);
        status.set_text("Not checked yet");
        let automatic = gtk::CheckButton::with_label("Check for updates automatically");
        body.append(&state.root);
        body.append(&automatic);
        let guidance = crate::ui::helper("");
        guidance.set_visible(false);
        body.append(&guidance);
        // The words stay in ink: the note's icon carries the tone.
        let error = state_label();
        error.set_visible(false);
        body.append(&error);
        note_around(Tone::Error, &error);
        // The action row of the page; the Menu places it under the content.
        let manual = crate::ui::button("view-refresh-symbolic", "Check for updates");
        let update = gtk::Button::with_label("Update");
        update.add_css_class("suggested-action");
        update.set_tooltip_text(Some("Download and run the release installer from GitHub"));
        update.set_visible(false);
        let restart = gtk::Button::with_label("Restart now");
        restart.add_css_class("suggested-action");
        restart.set_visible(false);
        let badge = gtk::Label::new(None);
        badge.add_css_class("overlay-pill");
        badge.set_valign(gtk::Align::Center);
        badge.set_visible(false);
        let indicator = gtk::Button::new();
        indicator.add_css_class("update-indicator");
        indicator.set_visible(false);
        Self {
            body,
            status,
            manual,
            automatic,
            indicator,
            error,
            update,
            restart,
            guidance,
            badge,
            state,
        }
    }
    pub(crate) fn render(&self, state: &UpdateState) {
        let text = match state {
            UpdateState::Idle => "Not checked yet".into(),
            UpdateState::Checking => "Checking...".into(),
            UpdateState::UpToDate => format!("Up to date (v{})", env!("CARGO_PKG_VERSION")),
            UpdateState::Available(tag) => format!("Update available: {tag}"),
            UpdateState::Unavailable => "Could not check for updates".into(),
        };
        self.set_status(&text);
        let have = format!("You have v{}.", env!("CARGO_PKG_VERSION"));
        let (look, detail) = match state {
            UpdateState::Idle => (Look::Plain, None),
            UpdateState::Checking => (Look::Busy, None),
            UpdateState::UpToDate => (Look::Note(Tone::Success), None),
            UpdateState::Available(_) => (Look::Note(Tone::Info), Some(have.as_str())),
            UpdateState::Unavailable => (Look::Note(Tone::Warning), None),
        };
        self.state.show(&self.status, look, detail);
        self.manual.set_sensitive(*state != UpdateState::Checking);
        // A known release remains visible even during a retry or a failed check.
        if let UpdateState::Available(tag) = state {
            self.indicator.set_label(&text);
            self.indicator.set_tooltip_text(Some("Open Updates"));
            self.indicator
                .update_property(&[gtk::accessible::Property::Label(&format!(
                    "{text}. Open Updates"
                ))]);
            self.indicator.set_visible(true);
            self.badge.set_text(&format!("{tag} available"));
            self.badge.set_visible(true);
        } else if *state == UpdateState::UpToDate {
            self.indicator.set_visible(false);
            self.badge.set_visible(false);
        }
    }
    pub(crate) fn render_install(
        &self,
        check: &UpdateState,
        state: &crate::update_install::InstallState,
        origin: crate::update_install::Origin,
    ) {
        use crate::update_install::{InstallState, Origin};
        self.render(check);
        let running = *state == InstallState::Running;
        self.update.set_visible(
            origin == Origin::Installer
                && (matches!(check, UpdateState::Available(_)) || running)
                && !matches!(state, InstallState::Succeeded(_)),
        );
        self.update
            .set_sensitive(crate::update_install::can_begin(check, state, origin));
        self.restart
            .set_visible(matches!(state, InstallState::Succeeded(_)));
        self.manual
            .set_sensitive(!running && *check != UpdateState::Checking);
        self.automatic.set_sensitive(!running);
        let guidance = match origin {
            Origin::Installer => "Updates download and run the release installer from GitHub. Restart is your choice after installation.",
            Origin::Package => "Installed by your package manager. Update it with your package manager.",
            Origin::Other => "This copy was not installed by the sdeck-plus installer. Re-run the install command from the documentation to update.",
        };
        self.guidance.set_text(guidance);
        self.guidance.set_visible(true);
        let (status, look) = match state {
            InstallState::Running => ("Updating...".to_string(), Look::Busy),
            InstallState::Succeeded(tag) => (
                format!("Updated to {tag}. Restart to use it."),
                Look::Note(Tone::Success),
            ),
            InstallState::Failed(error) => (error.clone(), Look::Note(Tone::Error)),
            InstallState::Idle => return,
        };
        self.set_status(&status);
        self.state.show(&self.status, look, None);
    }
    pub(crate) fn set_status(&self, text: &str) {
        self.status.set_text(&compact(text));
        self.status.set_tooltip_text(Some(text));
    }
    fn preference_error(&self, error: &str) {
        self.error.set_text(&format!("Could not save or read update preference: {error}. Original preference preserved; setting unchanged. Repair the preference and restart to enable writes."));
        self.error.set_visible(true);
    }
}

pub(crate) struct Worker {
    pub(crate) sender: mpsc::Sender<()>,
    handle: Option<thread::JoinHandle<()>>,
}
impl Worker {
    pub(crate) fn start(
        runner: impl Fn(&str, &[&str]) -> io::Result<Vec<u8>> + Send + 'static,
    ) -> io::Result<(Self, async_channel::Receiver<UpdateState>)> {
        let (sender, receiver) = mpsc::channel();
        let (results, received) = async_channel::bounded(1);
        let handle = thread::Builder::new()
            .name("release-check".into())
            .spawn(move || {
                while receiver.recv().is_ok() {
                    if results
                        .send_blocking(check(&runner, env!("CARGO_PKG_VERSION")))
                        .is_err()
                    {
                        break;
                    }
                }
            })?;
        Ok((
            Self {
                sender,
                handle: Some(handle),
            },
            received,
        ))
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        // Disconnect before joining; an active curl has an eight-second deadline.
        let (replacement, _) = mpsc::channel();
        self.sender = replacement;
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

pub(crate) struct Controller {
    panel: Panel,
    state: RefCell<UpdateState>,
    // The latest check outcome, which may be Checking/Unavailable behind a retained release.
    activity: RefCell<UpdateState>,
    gate: RefCell<Gate>,
    enabled: Cell<bool>,
    path: Option<PathBuf>,
    writable: Cell<bool>,
    epoch: Instant,
    worker: RefCell<Option<Worker>>,
    installer: RefCell<Option<crate::update_install::Worker>>,
    installation: RefCell<crate::update_install::InstallState>,
    origin: crate::update_install::Origin,
}
impl Controller {
    pub(crate) fn new(
        panel: Panel,
        preference: (Option<PathBuf>, bool, bool),
        worker: Option<Worker>,
        origin: crate::update_install::Origin,
    ) -> Rc<Self> {
        let (path, enabled, writable) = preference;
        Rc::new(Self {
            panel,
            state: RefCell::new(UpdateState::Idle),
            activity: RefCell::new(UpdateState::Idle),
            gate: RefCell::new(Gate::default()),
            enabled: Cell::new(enabled),
            path,
            writable: Cell::new(writable),
            epoch: Instant::now(),
            worker: RefCell::new(worker),
            installer: RefCell::new(None),
            installation: RefCell::new(crate::update_install::InstallState::Idle),
            origin,
        })
    }
    /// Current release-check state; installation has its own single-flight state.
    pub(crate) fn state(&self) -> UpdateState {
        self.state.borrow().clone()
    }
    pub(crate) fn request(&self, manual: bool) {
        if *self.installation.borrow() == crate::update_install::InstallState::Running
            || self.worker.borrow().is_none()
            || !self
                .gate
                .borrow_mut()
                .begin(self.enabled.get(), manual, self.epoch.elapsed())
        {
            return;
        }
        self.record(UpdateState::Checking);
        self.render();
        let sent = self
            .worker
            .borrow()
            .as_ref()
            .is_some_and(|w| w.sender.send(()).is_ok());
        if !sent {
            self.complete(UpdateState::Unavailable);
        }
    }
    pub(crate) fn complete(&self, result: UpdateState) {
        self.gate.borrow_mut().complete(self.epoch.elapsed());
        self.record(result);
        self.render();
    }
    fn record(&self, result: UpdateState) {
        let kept = retain_known(&self.state.borrow(), result.clone());
        self.state.replace(kept);
        self.activity.replace(result);
    }
    pub(crate) fn shutdown(&self) {
        self.installer.borrow_mut().take();
        self.worker.borrow_mut().take();
    }
    fn render(&self) {
        self.panel
            .render_install(&self.state(), &self.installation.borrow(), self.origin);
        let idle = *self.installation.borrow() == crate::update_install::InstallState::Idle;
        if let (true, UpdateState::Available(tag), activity) =
            (idle, self.state(), self.activity.borrow())
        {
            let note = match *activity {
                UpdateState::Checking => Some("Checking again..."),
                UpdateState::Unavailable => Some("could not check again"),
                _ => None,
            };
            if let Some(note) = note {
                self.panel
                    .set_status(&format!("Update available: {tag} ({note})"));
            }
            self.panel
                .manual
                .set_sensitive(*activity != UpdateState::Checking);
        }
        if !self.writable.get() {
            self.panel.automatic.set_sensitive(false);
        }
    }
    fn begin_install(self: &Rc<Self>) {
        self.begin_install_with(crate::update_install::Worker::start);
    }
    pub(crate) fn begin_install_with(
        self: &Rc<Self>,
        start: impl FnOnce(
            String,
        ) -> io::Result<(
            crate::update_install::Worker,
            async_channel::Receiver<Result<(), String>>,
        )>,
    ) {
        if !crate::update_install::can_begin(
            &self.state(),
            &self.installation.borrow(),
            self.origin,
        ) {
            return;
        }
        let UpdateState::Available(tag) = self.state() else {
            return;
        };
        self.installation
            .replace(crate::update_install::InstallState::Running);
        self.render();
        match start(tag.clone()) {
            Ok((worker, received)) => {
                self.installer.replace(Some(worker));
                let weak = Rc::downgrade(self);
                glib::MainContext::default().spawn_local(async move {
                    if let Ok(result) = received.recv().await {
                        if let Some(c) = weak.upgrade() {
                            // Shutdown takes the worker first; never touch destroyed widgets.
                            if c.installer.borrow().is_none() {
                                return;
                            }
                            c.installer.borrow_mut().take();
                            c.installation.replace(match result {
                                Ok(()) => crate::update_install::InstallState::Succeeded(tag),
                                Err(error) => crate::update_install::InstallState::Failed(error),
                            });
                            c.render();
                        }
                    }
                });
            }
            Err(error) => {
                self.installation
                    .replace(crate::update_install::InstallState::Failed(format!(
                        "Update failed: {error}"
                    )));
                self.render();
            }
        }
    }
}

/// Install the controller once for the application; `preference` is the file
/// holding the automatic-check choice.
pub(crate) fn install(
    app: &gtk::Application,
    menu: &crate::configuration_menu::ConfigurationMenu,
    panel: Panel,
    preference: io::Result<PathBuf>,
) -> Rc<Controller> {
    let preference = preference
        .and_then(|path| crate::update_preference::load(&path).map(|enabled| (path, enabled)));
    let (path, enabled, writable) = match preference {
        Ok((path, enabled)) => (Some(path), enabled, true),
        Err(error) => {
            panel.preference_error(&error.to_string());
            (None, false, false)
        }
    };
    panel.automatic.set_active(enabled);
    panel.automatic.set_sensitive(writable);
    let (worker, received) = match Worker::start(curl) {
        Ok((worker, received)) => (Some(worker), received),
        Err(_) => {
            panel.render(&UpdateState::Unavailable);
            let (_, received) = async_channel::bounded(1);
            (None, received)
        }
    };
    let controller = Controller::new(
        panel,
        (path, enabled, writable),
        worker,
        crate::update_install::current_origin(),
    );
    controller.render();
    controller.panel.update.connect_clicked(glib::clone!(
        #[weak]
        controller,
        move |_| controller.begin_install()
    ));
    controller.panel.restart.connect_clicked(glib::clone!(
        #[weak]
        controller,
        #[weak]
        app,
        move |_| {
            let flag = Cell::new(false);
            if crate::update_install::request_restart(&controller.installation.borrow(), &flag) {
                if let Some(action) = app
                    .lookup_action("restart-after-update")
                    .and_then(|a| a.downcast::<gio::SimpleAction>().ok())
                {
                    action.set_enabled(true);
                    action.activate(None);
                }
            }
        }
    ));
    controller.panel.manual.connect_clicked(glib::clone!(
        #[weak]
        controller,
        move |_| controller.request(true)
    ));
    menu.bind_updates(&controller.panel);
    let weak = Rc::downgrade(&controller);
    controller.panel.automatic.connect_toggled(move |button| {
        let Some(c) = weak.upgrade() else {
            return;
        };
        if button.is_active() == c.enabled.get() {
            return;
        }
        let result = c
            .path
            .as_ref()
            .filter(|_| c.writable.get())
            .ok_or_else(|| io::Error::other("preference writes disabled"))
            .and_then(|p| crate::update_preference::apply(p, &c.enabled, button.is_active()));
        if let Err(error) = result {
            c.panel.preference_error(&error.to_string());
            c.writable.set(false);
            button.set_active(c.enabled.get());
            button.set_sensitive(false);
        }
    });
    let action = gio::SimpleAction::new("check-updates-on-open", None);
    let weak = Rc::downgrade(&controller);
    action.connect_activate(move |_, _| {
        if let Some(c) = weak.upgrade() {
            c.request(false);
        }
    });
    app.add_action(&action);
    let weak = Rc::downgrade(&controller);
    let task = glib::MainContext::default().spawn_local(async move {
        while let Ok(result) = received.recv().await {
            let Some(c) = weak.upgrade() else {
                break;
            };
            c.complete(result);
        }
    });
    controller.request(false);
    let shutdown = controller.clone();
    app.connect_shutdown(move |_| {
        task.abort();
        shutdown.shutdown();
    });
    controller
}
