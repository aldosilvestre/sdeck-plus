//! The "OBS audio source" dropdown of the two OBS information types: the user chooses one of
//! the audio inputs OBS reports instead of typing its exact name.
//!
//! The list is read on a worker (`obs-sources`) that keeps one connection to OBS for the
//! events and lists the inputs again whenever OBS creates, removes or renames one; GTK only
//! receives the lists. The worker runs only while the dropdown is on screen, so an editor that
//! never shows an OBS information type never talks to OBS. The stored value stays the input's
//! name: a name OBS does not list (offline, renamed, removed) stays chosen, marked, and is
//! never dropped.
use gtk::{glib, prelude::*, Box as GtkBox, Label};
use sdeck_plus::obs::{Client, ObsConfig};
use std::{
    cell::{Cell, RefCell},
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    time::Duration,
};

/// The row that stands for "nothing chosen yet".
const CHOOSE: &str = "Choose an audio source";
const OFFLINE: &str = "Connect OBS to list its audio sources";
const NO_AUDIO: &str = "OBS reports no audio sources";
const MISSING: &str = " (not in OBS now)";
/// How long the worker waits before it tries OBS again after a failure.
const RETRY: Duration = Duration::from_secs(3);

/// What the worker tells GTK.
enum Report {
    Listed(Vec<String>),
    Offline(String),
}

/// A running worker. Dropping it ends the worker: its stop flag is set and the retry wait,
/// which listens for the channel closing, ends at once.
struct Watch {
    stop: Arc<AtomicBool>,
    _alive: mpsc::Sender<()>,
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

struct Inner {
    row: GtkBox,
    dropdown: gtk::DropDown,
    model: gtk::StringList,
    helper: Label,
    /// The stored name: empty until a source is chosen.
    chosen: RefCell<String>,
    /// What OBS listed last; `None` while it is not connected.
    listed: RefCell<Option<Vec<String>>>,
    /// The name behind each row of the model; the first row (nothing chosen) is empty.
    names: RefCell<Vec<String>>,
    /// Set while the rows are rebuilt, which must not read as the user choosing.
    rebuilding: Cell<bool>,
    changed: RefCell<Vec<Rc<dyn Fn()>>>,
    root: RefCell<Option<PathBuf>>,
    watch: RefCell<Option<Watch>>,
    reports: Cell<usize>,
    /// How many workers have been started.
    starts: Cell<usize>,
}

/// The dropdown and its helper line. Clones share one picker.
#[derive(Clone)]
pub(crate) struct ObsSourcePicker(Rc<Inner>);

impl ObsSourcePicker {
    pub(crate) fn new() -> Self {
        let model = gtk::StringList::new(&[CHOOSE]);
        let dropdown = gtk::DropDown::new(Some(model.clone()), gtk::Expression::NONE);
        dropdown.set_sensitive(false);
        let helper = crate::ui::helper(OFFLINE);
        let row = crate::labeled("OBS audio source", &dropdown);
        row.append(&helper);
        row.set_visible(false);
        let inner = Rc::new(Inner {
            row,
            dropdown,
            model,
            helper,
            chosen: RefCell::default(),
            listed: RefCell::default(),
            names: RefCell::new(vec![String::new()]),
            rebuilding: Cell::new(false),
            changed: RefCell::default(),
            root: RefCell::default(),
            watch: RefCell::default(),
            reports: Cell::new(0),
            starts: Cell::new(0),
        });
        let weak = Rc::downgrade(&inner);
        inner.dropdown.connect_selected_notify(move |dropdown| {
            let Some(inner) = weak.upgrade().filter(|inner| !inner.rebuilding.get()) else {
                return;
            };
            let name = inner
                .names
                .borrow()
                .get(dropdown.selected() as usize)
                .cloned();
            let Some(name) = name.filter(|name| *name != *inner.chosen.borrow()) else {
                return;
            };
            *inner.chosen.borrow_mut() = name;
            let listeners = inner.changed.borrow().clone();
            for listener in listeners {
                listener();
            }
        });
        // OBS is asked only while the dropdown is on screen.
        let weak = Rc::downgrade(&inner);
        inner.row.connect_map(move |_| {
            if let Some(inner) = weak.upgrade() {
                Self(inner).sync_watch();
            }
        });
        let weak = Rc::downgrade(&inner);
        inner.row.connect_unmap(move |_| {
            if let Some(inner) = weak.upgrade() {
                Self(inner).sync_watch();
            }
        });
        Self(inner)
    }

    /// The labelled dropdown with its helper line, for the information form.
    pub(crate) fn row(&self) -> &GtkBox {
        &self.0.row
    }

    /// The source chosen now, as it is stored: empty when none is.
    pub(crate) fn chosen(&self) -> String {
        self.0.chosen.borrow().clone()
    }

    /// Shows `name` (empty for none) as the chosen source, as loading a binding does. The
    /// change listeners are not told: this is the editor being filled, not the user choosing.
    pub(crate) fn choose(&self, name: &str) {
        *self.0.chosen.borrow_mut() = name.to_owned();
        self.rebuild();
    }

    /// Calls `listener` whenever the user chooses another source.
    pub(crate) fn connect_changed(&self, listener: impl Fn() + 'static) {
        self.0.changed.borrow_mut().push(Rc::new(listener));
    }

    /// The data root whose `obs.json` says where OBS is.
    pub(crate) fn set_root(&self, root: PathBuf) {
        if self.0.root.borrow().as_deref() == Some(root.as_path()) {
            return;
        }
        *self.0.root.borrow_mut() = Some(root);
        self.refresh();
    }

    /// Asks OBS again now, e.g. after its connection settings were saved or tested.
    pub(crate) fn refresh(&self) {
        self.0.watch.borrow_mut().take();
        self.sync_watch();
    }

    /// Starts the worker while the dropdown is on screen and OBS's whereabouts are known, and
    /// ends it otherwise.
    fn sync_watch(&self) {
        let wanted = self.0.row.is_mapped() && self.0.root.borrow().is_some();
        let running = self.0.watch.borrow().is_some();
        if wanted && !running {
            self.start();
        } else if !wanted && running {
            self.0.watch.borrow_mut().take();
        }
    }

    fn start(&self) {
        let Some(root) = self.0.root.borrow().clone() else {
            return;
        };
        let stop = Arc::new(AtomicBool::new(false));
        let (alive, gone) = mpsc::channel::<()>();
        let (reports, received) = async_channel::bounded::<Report>(4);
        let worker_stop = stop.clone();
        let spawned = std::thread::Builder::new()
            .name("obs-sources".into())
            .spawn(move || watch_sources(&root, &worker_stop, &gone, &reports));
        if spawned.is_err() {
            return;
        }
        self.0.starts.set(self.0.starts.get() + 1);
        *self.0.watch.borrow_mut() = Some(Watch {
            stop: stop.clone(),
            _alive: alive,
        });
        let weak = Rc::downgrade(&self.0);
        glib::MainContext::default().spawn_local(async move {
            while let Ok(report) = received.recv().await {
                if stop.load(Ordering::Acquire) {
                    break;
                }
                let Some(inner) = weak.upgrade() else { break };
                Self(inner).apply(report);
            }
        });
    }

    fn apply(&self, report: Report) {
        self.0.reports.set(self.0.reports.get() + 1);
        match report {
            Report::Listed(list) => {
                *self.0.listed.borrow_mut() = Some(list);
                self.0.helper.set_tooltip_text(None);
            }
            Report::Offline(reason) => {
                *self.0.listed.borrow_mut() = None;
                self.0.helper.set_tooltip_text(Some(&reason));
            }
        }
        self.rebuild();
    }

    /// Lists, in order: the "nothing chosen" row, what OBS reports, and the chosen name when OBS
    /// does not report it (marked). The dropdown is usable only while OBS has sources to offer.
    fn rebuild(&self) {
        let inner = &self.0;
        let chosen = inner.chosen.borrow().clone();
        let listed = inner.listed.borrow().clone();
        let mut names = vec![String::new()];
        let mut labels = vec![CHOOSE.to_owned()];
        for name in listed.iter().flatten() {
            names.push(name.clone());
            labels.push(name.clone());
        }
        if !chosen.is_empty() && !names.contains(&chosen) {
            labels.push(format!("{chosen}{MISSING}"));
            names.push(chosen.clone());
        }
        let selected = names.iter().position(|name| *name == chosen).unwrap_or(0);
        inner.rebuilding.set(true);
        // An identical list leaves the dropdown alone, so an open menu is not disturbed.
        if *inner.names.borrow() != names || self.current_labels() != labels {
            let rows: Vec<&str> = labels.iter().map(String::as_str).collect();
            inner.model.splice(0, inner.model.n_items(), &rows);
            *inner.names.borrow_mut() = names;
        }
        if inner.dropdown.selected() as usize != selected {
            inner.dropdown.set_selected(selected as u32);
        }
        let (enabled, help) = match &listed {
            None => (false, Some(OFFLINE)),
            Some(list) if list.is_empty() => (false, Some(NO_AUDIO)),
            Some(_) => (true, None),
        };
        inner.dropdown.set_sensitive(enabled);
        inner.helper.set_visible(help.is_some());
        if let Some(help) = help {
            inner.helper.set_text(help);
        }
        inner.rebuilding.set(false);
    }

    fn current_labels(&self) -> Vec<String> {
        (0..self.0.model.n_items())
            .filter_map(|index| self.0.model.string(index))
            .map(|label| label.to_string())
            .collect()
    }
}

/// The worker: keeps the audio inputs flowing to GTK until stopped, trying OBS again every
/// few seconds while it is not reachable.
fn watch_sources(
    root: &Path,
    stop: &AtomicBool,
    gone: &mpsc::Receiver<()>,
    reports: &async_channel::Sender<Report>,
) {
    while !stop.load(Ordering::Acquire) {
        let outcome = ObsConfig::load_at(root).and_then(|config| {
            Client::new(config).watch_audio_inputs(
                |list| {
                    reports.send_blocking(Report::Listed(list)).is_ok()
                        && !stop.load(Ordering::Acquire)
                },
                || !stop.load(Ordering::Acquire),
            )
        });
        if stop.load(Ordering::Acquire) {
            return;
        }
        let reason = match outcome {
            Ok(()) => return,
            Err(error) => error.to_string(),
        };
        if reports.send_blocking(Report::Offline(reason)).is_err() {
            return;
        }
        // The channel closing (the picker dropped the watch) ends the wait at once.
        if let Err(mpsc::RecvTimeoutError::Disconnected) = gone.recv_timeout(RETRY) {
            return;
        }
    }
}

#[cfg(test)]
impl ObsSourcePicker {
    /// OBS lists `names`, as the worker reports them.
    pub(crate) fn list(&self, names: &[&str]) {
        self.apply(Report::Listed(
            names.iter().map(|name| (*name).to_owned()).collect(),
        ));
    }

    pub(crate) fn dropdown(&self) -> &gtk::DropDown {
        &self.0.dropdown
    }

    pub(crate) fn helper(&self) -> &Label {
        &self.0.helper
    }

    pub(crate) fn is_enabled(&self) -> bool {
        self.0.dropdown.is_sensitive()
    }

    /// The rows the dropdown offers, in order.
    pub(crate) fn labels(&self) -> Vec<String> {
        self.current_labels()
    }

    pub(crate) fn selected_label(&self) -> String {
        self.0
            .model
            .string(self.0.dropdown.selected())
            .map(|label| label.to_string())
            .unwrap_or_default()
    }

    /// How many answers the worker has given.
    pub(crate) fn reports(&self) -> usize {
        self.0.reports.get()
    }

    /// How many workers were started: each ask of OBS starts one.
    pub(crate) fn starts(&self) -> usize {
        self.0.starts.get()
    }
}
