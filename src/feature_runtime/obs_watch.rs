//! The watcher behind what keys, touch sections and the information window show of OBS: a
//! worker that keeps one connection for the sources of the visible page, and a tick on the GTK
//! thread that draws the readings that changed. `obs_meters` and `obs_volumes` say what each
//! of them reads.
use super::{plugin_values::Shown, FeatureRuntime};
use crate::{artwork_ui::InfoState, ArtworkTarget, ArtworkUi};
use gtk::glib;
use sdeck_plus::{
    info::InfoValue,
    obs::{Client, ObsConfig},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    path::PathBuf,
    sync::{mpsc, Arc, Mutex},
    time::Duration,
};

/// What OBS said of the watched sources, by name. A source it did not answer for is absent.
type Readings<T> = BTreeMap<String, T>;

/// The newest readings and the sources they answer, until the tick takes them.
type Latest<T> = Arc<Mutex<Option<(BTreeSet<String>, Readings<T>)>>>;

/// Watches the named sources over one connection: hands `publish` each new reading, and
/// returns once `running` says no or with the error that ended the connection.
type Watch<T> = fn(
    client: Client,
    names: &[&str],
    running: &mut dyn FnMut() -> bool,
    publish: &mut dyn FnMut(Readings<T>),
) -> io::Result<()>;

/// What one kind of OBS information reads and shows.
pub(super) struct Watcher<T> {
    pub(super) thread: &'static str,
    pub(super) watch: Watch<T>,
    /// What shows this kind on a page, with the source each one names.
    pub(super) targets: fn(&ArtworkUi, &str) -> Vec<(ArtworkTarget, String)>,
    pub(super) value: fn(&str, Option<&T>) -> InfoValue,
    /// Where the value of each source is kept for the pictures.
    pub(super) values: fn(&mut InfoState) -> &mut BTreeMap<String, InfoValue>,
    pub(super) shown: fn(String) -> Shown,
}

/// The worker: one connection per set of sources, not one per key or per reading. Only the
/// newest reading is kept, so redraws never queue old ones. It ends when the sender of
/// `requests` is dropped.
fn follow<T>(
    root: PathBuf,
    watch: Watch<T>,
    requests: mpsc::Receiver<BTreeSet<String>>,
    latest: Latest<T>,
) {
    let mut wanted = BTreeSet::<String>::new();
    loop {
        if wanted.is_empty() {
            let Ok(next) = requests.recv() else { break };
            wanted = next;
            continue;
        }
        let mut next = None;
        let names: Vec<_> = wanted.iter().map(String::as_str).collect();
        let outcome = ObsConfig::load_at(&root).and_then(|config| {
            watch(
                Client::new(config),
                &names,
                &mut || match requests.try_recv() {
                    Ok(new) => {
                        next = Some(Some(new));
                        false
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        next = Some(None);
                        false
                    }
                    Err(mpsc::TryRecvError::Empty) => true,
                },
                &mut |values| *latest.lock().unwrap() = Some((wanted.clone(), values)),
            )
        });
        if let Some(change) = next {
            match change {
                Some(new) => wanted = new,
                None => break,
            }
        } else if outcome.is_err() {
            // OBS is not there: every source reads as unavailable until it is.
            *latest.lock().unwrap() = Some((wanted.clone(), BTreeMap::new()));
            match requests.recv_timeout(Duration::from_secs(2)) {
                Ok(new) => wanted = new,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        }
    }
}

impl FeatureRuntime {
    /// Starts `watcher` on the OBS that `root` configures: its worker, and the tick that tells
    /// it which sources the active page shows and draws what changed. The tick holds the only
    /// sender to the worker, so removing it ends both. `None` when no thread could start.
    pub(super) fn watch_obs<T: Send + 'static>(
        &self,
        root: PathBuf,
        watcher: Watcher<T>,
    ) -> Option<glib::SourceId> {
        let (ask, requests) = mpsc::channel::<BTreeSet<String>>();
        let latest = Latest::<T>::default();
        let (watch, output) = (watcher.watch, latest.clone());
        std::thread::Builder::new()
            .name(watcher.thread.into())
            .spawn(move || follow(root, watch, requests, output))
            .ok()?;
        let artwork = self.artwork.clone();
        let mut watched = BTreeSet::new();
        Some(glib::timeout_add_local(
            Duration::from_millis(250),
            move || {
                let page = artwork.layers.borrow().active().to_owned();
                let targets = (watcher.targets)(&artwork, &page);
                let names: BTreeSet<_> = targets.iter().map(|(_, name)| name.clone()).collect();
                let snapshot = latest.lock().unwrap().take();
                if let Some((requested, values)) = snapshot {
                    let mut changed = BTreeMap::new();
                    for name in requested.intersection(&names) {
                        let value = (watcher.value)(name, values.get(name));
                        let previous = (watcher.values)(&mut artwork.info.borrow_mut())
                            .insert(name.clone(), value.clone());
                        if previous.as_ref() != Some(&value) {
                            changed.insert(name, value);
                        }
                    }
                    for (target, name) in &targets {
                        if let Some(value) = changed.get(name) {
                            if artwork.countdown_shows(&page, *target) {
                                continue;
                            }
                            artwork.paint_info_preview(*target, value);
                            artwork.send_merged(
                                &page,
                                artwork.shown_command(
                                    &page,
                                    *target,
                                    &(watcher.shown)(name.clone()),
                                ),
                            );
                        }
                    }
                }
                (watcher.values)(&mut artwork.info.borrow_mut())
                    .retain(|name, _| names.contains(name));
                if watched != names {
                    watched.clone_from(&names);
                    let _ = ask.send(names);
                }
                glib::ControlFlow::Continue
            },
        ))
    }
}
