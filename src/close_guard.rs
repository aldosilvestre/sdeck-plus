//! Closing while the disk refuses writes: closing the window or quitting first saves what is
//! pending, waits for the writes on their way (the files are written once more where they may
//! be behind), and asks before anything is lost. A window that only hides loses nothing and
//! asks nothing: quitting asks. After an import whose files cannot be read back nothing is
//! written any more, so nothing is waited for.
use crate::{
    feature_runtime::FeatureRuntime,
    keep_running_on_close,
    ui::overlay::{Decision, Tone},
    Flushers,
};
use gtk::{gio, glib, prelude::*, Application, ApplicationWindow};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};

/// The title of the question.
pub(crate) const TITLE: &str = "Close without saving?";
/// The app action that quits after asking, for the tray and the restart after an update.
const QUIT_ACTION: &str = "guarded-quit";
/// The app action, if any, that hears the user kept the window instead.
pub(crate) const CANCELLED_ACTION: &str = "close-cancelled";
/// How long the writes on their way are waited for before the question says so.
const WAIT: Duration = Duration::from_secs(5);
const POLL: Duration = Duration::from_millis(10);

struct Guard {
    window: glib::WeakRef<ApplicationWindow>,
    sessions: Flushers,
    /// A wait or a question is under way: closing again only brings it forward.
    busy: Cell<bool>,
    /// The window's next close was decided: it goes through.
    cleared: Cell<bool>,
    question: RefCell<Option<gtk::Dialog>>,
}

/// Quit, asking first where something would be lost.
pub(crate) fn quit(app: &Application) {
    if app.lookup_action(QUIT_ACTION).is_some() {
        app.activate_action(QUIT_ACTION, None);
    } else {
        app.quit();
    }
}

/// Guard `window` and the quit of `app` for the sessions in `sessions`. Connected before the
/// handler that hides the window or quits.
pub(crate) fn install(app: &Application, window: &ApplicationWindow, sessions: Flushers) {
    let guard = Rc::new(Guard {
        window: window.downgrade(),
        sessions,
        busy: Cell::new(false),
        cleared: Cell::new(false),
        question: RefCell::new(None),
    });
    let closing = guard.clone();
    window.connect_close_request(move |window| {
        let hides = window
            .application()
            .is_some_and(|app| keep_running_on_close(&app));
        if closing.cleared.take() || hides {
            return glib::Propagation::Proceed;
        }
        let again = {
            let guard = Rc::downgrade(&closing);
            move || {
                let Some(guard) = guard.upgrade() else { return };
                if let Some(window) = guard.window.upgrade() {
                    guard.cleared.set(true);
                    window.close();
                }
            }
        };
        if closing.ready(again) {
            glib::Propagation::Proceed
        } else {
            glib::Propagation::Stop
        }
    });
    let action = gio::SimpleAction::new(QUIT_ACTION, None);
    let application = app.downgrade();
    action.connect_activate(move |_, _| {
        let Some(app) = application.upgrade() else {
            return;
        };
        let weak = app.downgrade();
        let later = move || {
            if let Some(app) = weak.upgrade() {
                app.quit();
            }
        };
        if guard.ready(later) {
            app.quit();
        }
    });
    app.add_action(&action);
}

impl Guard {
    /// Whether closing loses nothing and may go on now. Otherwise `then` runs once that is
    /// known, or once the user says to close all the same.
    fn ready(self: &Rc<Self>, then: impl FnOnce() + 'static) -> bool {
        if self.busy.get() {
            if let Some(question) = self.question.borrow().as_ref() {
                question.present();
            }
            return false;
        }
        let sessions = self.sessions.borrow().clone();
        for session in &sessions {
            session.begin_close();
        }
        if sessions.iter().all(FeatureRuntime::settled_for_close) {
            let lost = lost(&sessions);
            if lost.is_empty() {
                return true;
            }
            self.busy.set(true);
            self.ask(&lost, only_a_restart_helps(&sessions), then);
            return false;
        }
        self.busy.set(true);
        let guard = self.clone();
        let started = Instant::now();
        let mut then = Some(then);
        glib::timeout_add_local(POLL, move || {
            let settled = sessions.iter().all(FeatureRuntime::settled_for_close);
            if !settled && started.elapsed() < WAIT {
                return glib::ControlFlow::Continue;
            }
            let mut lost = lost(&sessions);
            if !settled && lost.is_empty() {
                lost.push("changes that are still being saved".into());
            }
            if let Some(then) = then.take() {
                if lost.is_empty() {
                    guard.busy.set(false);
                    then();
                } else {
                    guard.ask(&lost, only_a_restart_helps(&sessions), then);
                }
            }
            glib::ControlFlow::Break
        });
        false
    }

    /// Asks before `lost` is lost; `for_good` when the disk would not get any of it by
    /// keeping the window.
    fn ask(self: &Rc<Self>, lost: &[String], for_good: bool, then: impl FnOnce() + 'static) {
        let Some(window) = self.window.upgrade() else {
            self.busy.set(false);
            then();
            return;
        };
        window.present();
        let list: Vec<String> = lost.iter().map(|what| format!("\u{2022} {what}")).collect();
        let keeping = if for_good {
            "Cancel keeps the window open. Nothing more is saved until you restart the \
             application."
        } else {
            "Cancel keeps the window open; close it again once the disk takes writes."
        };
        let detail = format!(
            "These are not in the file, so closing loses them:\n\n{}\n\n{keeping}",
            list.join("\n")
        );
        let dialog = Decision {
            title: TITLE,
            detail: &detail,
            confirm: "Close anyway",
            tone: Tone::Warning,
            icon: "dialog-warning-symbolic",
        }
        .dialog(Some(window.upcast_ref()));
        let then = RefCell::new(Some(then));
        let guard = Rc::downgrade(self);
        dialog.connect_response(move |dialog, response| {
            dialog.destroy();
            let Some(guard) = guard.upgrade() else { return };
            guard.busy.set(false);
            guard.question.take();
            if response == gtk::ResponseType::Accept {
                if let Some(then) = then.take() {
                    then();
                }
            } else if let Some(app) = guard
                .window
                .upgrade()
                .and_then(|window| window.application())
            {
                if app.lookup_action(CANCELLED_ACTION).is_some() {
                    app.activate_action(CANCELLED_ACTION, None);
                }
            }
        });
        dialog.present();
        *self.question.borrow_mut() = Some(dialog);
    }
}

/// Whether every session with something to lose, or still writing, waits for a restart: no
/// later write can take any of it.
fn only_a_restart_helps(sessions: &[FeatureRuntime]) -> bool {
    sessions
        .iter()
        .filter(|session| !session.settled_for_close() || !session.lost_on_close().is_empty())
        .all(FeatureRuntime::needs_restart)
}

/// What closing would lose in every session, with the model's name when there are several.
fn lost(sessions: &[FeatureRuntime]) -> Vec<String> {
    sessions
        .iter()
        .flat_map(|session| {
            let name = session.session_model().name;
            session.lost_on_close().into_iter().map(move |what| {
                if sessions.len() > 1 {
                    format!("{name}: {what}")
                } else {
                    what
                }
            })
        })
        .collect()
}
