//! The order the layer worker keeps: what it runs and writes while it works, and what it still
//! saves once it is told to stop. Everything is driven through [`run_worker_at`] over scratch
//! roots.
use super::*;
use sdeck_plus::{binding_editor::ControlKind, device_model::PLUS, layers::Trigger};
use std::{
    fs::{self, File},
    net::{TcpListener, TcpStream},
    os::fd::AsRawFd,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread,
};

const WAIT: Duration = Duration::from_secs(10);

/// A model root whose Key 1 emits "zero", removed afterwards.
struct Scratch {
    base: PathBuf,
    store: LayerStore,
}

impl Scratch {
    fn new(tag: &str) -> Self {
        let base = std::env::temp_dir().join(format!("sdeck-worker-{}-{tag}", std::process::id()));
        fs::create_dir_all(&base).unwrap();
        let mut store = LayerStore::open_at(base.join("root")).unwrap();
        store
            .bind("Base", Trigger::KeyPress(1), emit("zero"))
            .unwrap();
        store.persist().unwrap();
        Self { base, store }
    }

    fn root(&self) -> PathBuf {
        self.base.join("root")
    }

    /// The store with Key 1 emitting `text`, not written.
    fn with(&self, text: &str) -> LayerStore {
        let mut store = self.store.clone();
        store
            .bind("Base", Trigger::KeyPress(1), emit(text))
            .unwrap();
        store
    }

    /// What `number` does according to the files.
    fn on_disk(&self, number: u8) -> Option<Action> {
        LayerStore::open_at(self.root())
            .unwrap()
            .binding("Base", &Trigger::KeyPress(number))
    }

    /// A bundle of a configuration whose Key 1 emits "imported".
    fn bundle(&self) -> PathBuf {
        let other = self.base.join("other");
        let mut store = LayerStore::open_at(&other).unwrap();
        store
            .bind("Base", Trigger::KeyPress(1), emit("imported"))
            .unwrap();
        store.persist().unwrap();
        let bundle = self.base.join("imported.sdeck-plus.json");
        sdeck_plus::config_bundle::export_for(&other, &bundle, &PLUS).unwrap();
        bundle
    }

    /// An OBS address, saved in the root, that takes connections and answers nothing.
    fn silent_obs(&self) -> (TcpListener, ObsConfig) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let config = ObsConfig {
            endpoint: format!("ws://127.0.0.1:{}", listener.local_addr().unwrap().port()),
            password: String::new(),
        };
        config.save_at(&self.root()).unwrap();
        (listener, config)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.base);
    }
}

fn emit(text: &str) -> Action {
    Action::Emit(text.into())
}

/// An action that does nothing: its answer says the worker got this far.
fn probe() -> LayerCommand {
    LayerCommand::Execute {
        binding_id: "probe".into(),
        action: Action::None,
    }
}

fn save(store: LayerStore) -> LayerCommand {
    LayerCommand::SaveBinding(store, None)
}

fn turn() -> LayerCommand {
    LayerCommand::ObsVolumeTurn {
        input: "Mic".into(),
        delta_db: 2.0,
    }
}

/// The worker on its own thread.
struct Running {
    commands: mpsc::Sender<LayerCommand>,
    events: mpsc::Receiver<MonitorEvent>,
    stop: Arc<AtomicBool>,
    thread: thread::JoinHandle<()>,
}

impl Running {
    fn start(scratch: &Scratch, queued: Vec<LayerCommand>) -> Self {
        let (commands, receiver) = mpsc::channel();
        let (output, events) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        for command in queued {
            commands.send(command).unwrap();
        }
        let (flag, root) = (stop.clone(), scratch.root());
        let thread = thread::spawn(move || run_worker_at(receiver, output, flag, Some(root)));
        Self {
            commands,
            events,
            stop,
            thread,
        }
    }

    fn send(&self, command: LayerCommand) {
        self.commands.send(command).unwrap();
    }

    fn next(&self) -> MonitorEvent {
        self.events.recv_timeout(WAIT).expect("the worker answers")
    }

    /// Everything queued so far is done, and answered nothing that was not taken.
    fn sync(&self) {
        self.send(probe());
        let answer = self.next();
        assert!(
            matches!(&answer, MonitorEvent::AppEvent { name } if name == "Action dispatched."),
            "{answer:?}"
        );
        assert!(matches!(self.next(), MonitorEvent::ActionDispatched));
    }

    /// Leave the worker waiting for a command. No signal says it is waiting again, so this pauses
    /// well within its 100 ms wait: [`Self::stop`] and a command sent right after reach it there.
    /// The one gap: a wait that ran out between those two calls ends the worker first.
    fn idle(&self) {
        self.sync();
        thread::sleep(Duration::from_millis(20));
    }

    fn stop(&self) {
        self.stop.store(true, Ordering::Release);
    }

    /// Wait for the worker to end and return what was not taken yet.
    fn finish(self) -> Vec<MonitorEvent> {
        drop(self.commands);
        self.thread.join().unwrap();
        self.events.try_iter().collect()
    }
}

/// The worker as the app closes it: told to stop with `queued` still waiting.
fn close(scratch: &Scratch, mut queued: Vec<LayerCommand>) -> Vec<MonitorEvent> {
    queued.push(LayerCommand::Shutdown);
    let (commands, receiver) = mpsc::channel();
    let (output, events) = mpsc::channel();
    for command in queued {
        commands.send(command).unwrap();
    }
    run_worker_at(
        receiver,
        output,
        Arc::new(AtomicBool::new(true)),
        Some(scratch.root()),
    );
    events.try_iter().collect()
}

fn connection(listener: &TcpListener) -> TcpStream {
    let started = Instant::now();
    loop {
        if let Ok((stream, _)) = listener.accept() {
            return stream;
        }
        assert!(started.elapsed() < WAIT, "OBS was not asked");
        thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn closing_runs_no_effect_probe_import_or_export() {
    let scratch = Scratch::new("drops");
    let (obs, config) = scratch.silent_obs();
    let destination = scratch.base.join("exported.sdeck-plus.json");
    let events = close(
        &scratch,
        vec![
            probe(),
            LayerCommand::ExecuteStep {
                binding_id: "probe".into(),
                action: Action::None,
                step: 1,
            },
            turn(),
            LayerCommand::ObsProbe(config),
            LayerCommand::ExportConfiguration {
                store: scratch.with("exported"),
                organization: None,
                destination: destination.clone(),
            },
            LayerCommand::ImportConfiguration {
                root: scratch.root(),
                source: scratch.bundle(),
            },
        ],
    );
    assert!(events.is_empty(), "{events:?}");
    assert!(obs.accept().is_err(), "OBS was asked");
    assert!(!destination.exists(), "exported while closing");
    assert_eq!(scratch.on_disk(1), Some(emit("zero")));
}

#[test]
fn closing_saves_the_newest_snapshot_of_every_kind_and_the_newest_obs_settings() {
    let scratch = Scratch::new("newest");
    let (done, answered) = mpsc::channel();
    let kinds: Vec<(&str, LayerCommand)> = vec![
        (
            "page",
            LayerCommand::Persist(scratch.with("new page"), None),
        ),
        ("binding", save(scratch.with("new binding"))),
        (
            "profile",
            LayerCommand::SaveProfile(scratch.with("new profile"), None),
        ),
        (
            "closing",
            LayerCommand::Reconcile {
                store: scratch.with("new closing"),
                organization: None,
                controls: Vec::new(),
            },
        ),
        (
            "removal",
            LayerCommand::PersistReported {
                store: scratch.with("new removal"),
                organization: None,
                done,
            },
        ),
        (
            "merge",
            LayerCommand::SaveMerge {
                store: scratch.with("new merge"),
                organization: None,
                layer: "Base".into(),
                first: 1,
                last: 2,
            },
        ),
        (
            "close",
            LayerCommand::CloseWrite {
                store: scratch.with("new close"),
                organization: None,
                swap: None,
            },
        ),
    ];
    for (kind, command) in kinds {
        let older = LayerCommand::Persist(scratch.with("older"), None);
        let events = close(&scratch, vec![older, command]);
        assert!(events.is_empty(), "{kind}: {events:?}");
        assert_eq!(
            scratch.on_disk(1),
            Some(emit(&format!("new {kind}"))),
            "{kind}"
        );
    }
    // A removal saved while closing is not answered: its waiter must not delete anything.
    assert_eq!(answered.try_recv(), Err(mpsc::TryRecvError::Disconnected));

    let settings = |port: u16| ObsConfig {
        endpoint: format!("ws://127.0.0.1:{port}"),
        password: String::new(),
    };
    close(
        &scratch,
        vec![
            LayerCommand::ObsSave(settings(4001)),
            LayerCommand::ObsSave(settings(4002)),
        ],
    );
    assert_eq!(
        ObsConfig::load_at(&scratch.root()).unwrap().endpoint,
        settings(4002).endpoint
    );
}

/// The command that ended a run of dial turns was read already: when the stop arrives while OBS
/// is being asked, it is saved, and before what was queued behind it.
#[test]
fn closing_saves_the_held_command_before_the_queued_ones() {
    for (tag, queued, expected) in [
        ("held", None, "held"),
        ("held-then-queued", Some("queued"), "queued"),
    ] {
        let scratch = Scratch::new(tag);
        let (obs, _) = scratch.silent_obs();
        let mut commands = vec![turn(), save(scratch.with("held"))];
        commands.extend(queued.map(|text| save(scratch.with(text))));
        let worker = Running::start(&scratch, commands);
        let asked = connection(&obs);
        worker.stop();
        drop(asked);
        let events = worker.finish();
        assert!(
            matches!(events.as_slice(), [MonitorEvent::LayerError(message)]
                if message.starts_with("OBS volume dial failed")),
            "{tag}: {events:?}"
        );
        assert_eq!(scratch.on_disk(1), Some(emit(expected)), "{tag}");
    }
}

#[test]
fn a_command_received_after_the_stop_is_not_run_and_is_saved_at_close() {
    let scratch = Scratch::new("interrupted");
    let worker = Running::start(&scratch, Vec::new());
    worker.idle();
    worker.stop();
    worker.send(save(scratch.with("received")));
    let events = worker.finish();
    assert!(events.is_empty(), "{events:?}");
    assert_eq!(scratch.on_disk(1), Some(emit("received")));
}

/// The command read after the stop is older than what is still queued: its write comes first.
#[test]
fn closing_saves_the_interrupted_command_before_the_queued_ones() {
    let scratch = Scratch::new("interrupted-then-queued");
    let worker = Running::start(&scratch, Vec::new());
    worker.idle();
    // While the root is held the swap cannot be written, so the second command is queued
    // before the worker looks for it.
    let held = File::open(scratch.root()).unwrap();
    // SAFETY: `held` owns an open descriptor for the whole call; closing it releases the lock.
    assert_eq!(
        unsafe { libc::flock(held.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) },
        0
    );
    worker.stop();
    worker.send(LayerCommand::SwapKeys {
        store: scratch.with("swapped"),
        artwork_root: scratch.root(),
        layer: "Base".into(),
        first: 1,
        second: 2,
    });
    worker.send(save(scratch.with("queued")));
    drop(held);
    let events = worker.finish();
    assert!(events.is_empty(), "{events:?}");
    assert_eq!(scratch.on_disk(1), Some(emit("queued")));
    assert_eq!(scratch.on_disk(2), None);
}

#[test]
fn a_closing_key_swap_writes_the_earlier_snapshot_first() {
    let scratch = Scratch::new("swap");
    let mut store = scratch.with("moved");
    let mut organization = Organization::open_at(scratch.root(), &store).unwrap();
    organization.sync(&store);
    organization.rename_page(&store, "Before the swap").unwrap();
    let swap = |store: &LayerStore| LayerCommand::SwapKeys {
        store: store.clone(),
        artwork_root: scratch.root(),
        layer: "Base".into(),
        first: 1,
        second: 2,
    };
    let events = close(
        &scratch,
        vec![
            LayerCommand::SaveProfile(store.clone(), Some(organization.clone())),
            swap(&store),
        ],
    );
    assert!(events.is_empty(), "{events:?}");
    assert_eq!(
        scratch.on_disk(1),
        None,
        "the earlier snapshot undid the swap"
    );
    assert_eq!(scratch.on_disk(2), Some(emit("moved")));
    let written = LayerStore::open_at(scratch.root()).unwrap();
    assert!(
        Organization::open_at(scratch.root(), &written)
            .unwrap()
            .holds_the_same(&organization),
        "the earlier snapshot was not written"
    );

    // A closing write made before the window heard of the swap trades its keys too.
    let before = store.clone();
    store
        .bind("Base", Trigger::KeyPress(3), emit("typed since"))
        .unwrap();
    close(
        &scratch,
        vec![
            swap(&before),
            LayerCommand::CloseWrite {
                store,
                organization: None,
                swap: Some(("Base".into(), 1, 2)),
            },
        ],
    );
    assert_eq!(scratch.on_disk(1), None);
    assert_eq!(scratch.on_disk(2), Some(emit("moved")));
    assert_eq!(scratch.on_disk(3), Some(emit("typed since")));
}

#[test]
fn an_import_cancels_close_writes_until_another_write_is_tried() {
    let scratch = Scratch::new("import");
    let close_write = |text: &str| LayerCommand::CloseWrite {
        store: scratch.with(text),
        organization: None,
        swap: None,
    };
    let worker = Running::start(&scratch, Vec::new());
    worker.send(LayerCommand::ImportConfiguration {
        root: scratch.root(),
        source: scratch.bundle(),
    });
    let answer = worker.next();
    assert!(
        matches!(
            &answer,
            MonitorEvent::ConfigurationImportResult { result: Ok(_), .. }
        ),
        "{answer:?}"
    );
    // What was about the replaced files is not written over the imported ones.
    worker.send(close_write("stale"));
    worker.sync();
    assert_eq!(scratch.on_disk(1), Some(emit("imported")));

    // A write tried since, even one the disk refuses, is newer than the import.
    let bindings = scratch.root().join("layers.conf");
    let kept = scratch.base.join("layers.kept");
    fs::rename(&bindings, &kept).unwrap();
    fs::create_dir_all(bindings.join("in-the-way")).unwrap();
    worker.send(save(scratch.with("refused")));
    let answer = worker.next();
    assert!(
        matches!(&answer, MonitorEvent::BindingSaveResult(Err(_))),
        "{answer:?}"
    );
    fs::remove_dir_all(&bindings).unwrap();
    fs::rename(&kept, &bindings).unwrap();
    worker.send(close_write("after"));
    worker.sync();
    assert_eq!(scratch.on_disk(1), Some(emit("after")));
    assert!(worker.finish().is_empty());

    // The same holds for a close write that arrives once the worker is told to stop.
    let worker = Running::start(&scratch, Vec::new());
    worker.send(LayerCommand::ImportConfiguration {
        root: scratch.root(),
        source: scratch.bundle(),
    });
    worker.next();
    worker.idle();
    worker.stop();
    worker.send(close_write("stale"));
    assert!(worker.finish().is_empty());
    assert_eq!(scratch.on_disk(1), Some(emit("imported")));
}

#[test]
fn bindings_written_before_a_refused_organization_count_as_on_disk() {
    let scratch = Scratch::new("organization");
    let store = scratch.with("written");
    let organization = Organization::open_at(scratch.root(), &store).unwrap();
    fs::create_dir_all(scratch.root().join("organization.json/in-the-way")).unwrap();
    let worker = Running::start(&scratch, Vec::new());
    worker.send(LayerCommand::Reconcile {
        store: store.clone(),
        organization: Some(organization),
        controls: vec![("Base".into(), ControlKind::Button, 1)],
    });
    let answer = worker.next();
    let MonitorEvent::Reconciled {
        result: Err(_),
        on_disk,
        unwritten,
    } = answer
    else {
        panic!("{answer:?}");
    };
    assert!(
        on_disk
            == [store
                .snapshot_control("Base", ControlKind::Button, 1)
                .unwrap()],
        "the disk holds the new binding"
    );
    assert_eq!(unwritten, Some(vec!["profile and folder settings".into()]));
    assert!(worker.finish().is_empty());
}

#[test]
fn a_removal_hears_its_result_before_the_window_does() {
    let scratch = Scratch::new("reported");
    let worker = Running::start(&scratch, Vec::new());
    for round in 0..300 {
        let (done, answered) = mpsc::channel();
        worker.send(LayerCommand::PersistReported {
            store: scratch.with("removed"),
            organization: None,
            done,
        });
        // Watched without sleeping, so the event is seen as soon as it is sent.
        let started = Instant::now();
        let event = loop {
            if let Ok(event) = worker.events.try_recv() {
                break event;
            }
            assert!(started.elapsed() < WAIT, "the worker answers");
            std::hint::spin_loop();
        };
        assert_eq!(answered.try_recv(), Ok(Ok(())), "round {round}");
        assert!(matches!(event, MonitorEvent::BindingSaveResult(Ok(()))));
    }
    assert!(worker.finish().is_empty());
}
