//! One configuration root, several writers and readers: an open never acts on a save that is
//! still running, a save that dies at any step leaves the old or the new configuration, and what
//! a crash leaves behind never blocks the next save. Through the public API; the writers that
//! have to stop or die between two system calls are traced child processes.
#![cfg(target_os = "linux")]

use sdeck_plus::{
    config_bundle::{export_for, import_for},
    device_model::{DeviceModel, CLASSIC, PLUS},
    device_roots::data_root_in,
    layers::{Action, LayerStore, Trigger},
    local_artwork::ArtworkStore,
    organization::Organization,
};
use std::{
    collections::BTreeMap,
    env, fs,
    io::{self, BufRead, BufReader, Read, Write},
    os::unix::{fs::PermissionsExt, process::ExitStatusExt},
    path::{Path, PathBuf},
    process::{Child, ChildStdout, Command, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc, Arc,
    },
    thread,
    time::Duration,
};

/// What tells the helper test [`child_process`] that it is one, and what to do.
const JOB: &str = "SDECK_STORE_CHILD";
const ROOT: &str = "SDECK_STORE_ROOT";

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = env::temp_dir().join(format!(
            "sdeck-store-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::set_permissions(&self.0, fs::Permissions::from_mode(0o700));
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A store as a session opens it: with its touch pages, so a save writes the journaled pair.
fn prepare(root: &Path, model: &'static DeviceModel) -> LayerStore {
    let mut layers = LayerStore::open_at_model(root, model).unwrap();
    let organization = Organization::open_at(root, &layers).unwrap();
    let mut artwork =
        ArtworkStore::open_at_for_layer_model(root, Some("Base"), layers.model()).unwrap();
    layers
        .initialize_touchscreens(&organization, &mut artwork)
        .unwrap();
    layers
}

/// Bind generation `n` on a key and, where the model has one, on the touch page: one save writes
/// one of them to `layers.conf` and the other to `touchscreen.json`.
fn bind_generation(layers: &mut LayerStore, n: u32) {
    let action = Action::Emit(format!("generation-{n}"));
    layers
        .bind("Base", Trigger::KeyPress(1), action.clone())
        .unwrap();
    if layers.model().has_touch() {
        let page = layers.touchscreen_pages("Base")[0].clone();
        layers.bind(&page, Trigger::TouchTap, action).unwrap();
    }
}

fn save_generation(layers: &mut LayerStore, n: u32) -> io::Result<()> {
    bind_generation(layers, n);
    layers.persist()
}

/// The generation on the keypad and on the touch page: `None` where nothing is bound.
type Pair = (Option<u32>, Option<u32>);

fn observed(layers: &LayerStore) -> Pair {
    assert!(
        layers.diagnostics().is_empty(),
        "{:?}",
        layers.diagnostics()
    );
    let generation = |wanted: Trigger| {
        layers.configurations().find_map(|configuration| {
            match configuration.bindings.get(&wanted) {
                Some(Action::Emit(text)) => text.strip_prefix("generation-")?.parse().ok(),
                _ => None,
            }
        })
    };
    (
        generation(Trigger::KeyPress(1)),
        generation(Trigger::TouchTap),
    )
}

fn read_generation(root: &Path, model: &'static DeviceModel) -> io::Result<Pair> {
    LayerStore::open_at_model(root, model).map(|layers| observed(&layers))
}

fn both(n: u32) -> Pair {
    (Some(n), Some(n))
}

/// Every file under `root` with its content.
fn files(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut folders = vec![root.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                found.insert(path.clone(), fs::read(path).unwrap());
            }
        }
    }
    found
}

fn model_of(root: &Path) -> &'static DeviceModel {
    sdeck_plus::device_roots::owner_of_root(root).unwrap_or(&PLUS)
}

// ---------------------------------------------------------------------------------------------
// The child process: the helper "test" below does nothing unless a parent test asks.

#[test]
fn child_process() {
    let (Ok(job), Ok(root)) = (env::var(JOB), env::var(ROOT)) else {
        return;
    };
    let root = PathBuf::from(root);
    let model = model_of(&root);
    let code = match job.as_str() {
        // One save of generation 2, traced by the parent.
        "save" => {
            let mut layers = prepare(&root, model);
            bind_generation(&mut layers, 2);
            halt();
            i32::from(layers.persist().is_err())
        }
        // One open, traced by the parent: it repairs what a dead writer left.
        "recover" => {
            halt();
            i32::from(LayerStore::open_at_model(&root, model).is_err())
        }
        // Opens until the parent closes our input; 1 when a pair was ever mixed.
        "read" => read_until_closed(&root, model),
        other => panic!("unknown child job {other}"),
    };
    std::process::exit(code);
}

fn read_until_closed(root: &Path, model: &'static DeviceModel) -> i32 {
    let closed = Arc::new(AtomicBool::new(false));
    let flag = closed.clone();
    thread::spawn(move || {
        let _ = io::stdin().read_to_end(&mut Vec::new());
        flag.store(true, Ordering::SeqCst);
    });
    let (mut opened, mut wrong) = (0, 0);
    while !closed.load(Ordering::SeqCst) {
        match read_generation(root, model) {
            Ok((key, touch)) => {
                wrong += i32::from(key != touch || key.is_none());
                if opened == 0 {
                    println!("\nREADY");
                    io::stdout().flush().unwrap();
                }
                opened += 1;
            }
            Err(error) if error.kind() == io::ErrorKind::TimedOut => {}
            Err(error) => {
                eprintln!("open failed: {error}");
                wrong += 1;
            }
        }
    }
    eprintln!("child: {opened} opens, {wrong} wrong");
    i32::from(wrong > 0 || opened == 0)
}

/// Ask the parent to trace this thread and stop until it says to go on.
fn halt() {
    // SAFETY: TRACEME takes no pointers; it only makes our parent this thread's tracer.
    if unsafe { libc::ptrace(libc::PTRACE_TRACEME, 0, 0, 0) } != 0 {
        println!("\nNOTRACE");
        std::process::exit(3);
    }
    // SAFETY: gettid and raise take no pointers.
    let thread = unsafe { libc::syscall(libc::SYS_gettid) };
    println!("\nTID {thread}");
    io::stdout().flush().unwrap();
    // SAFETY: as above; the tracer resumes the thread from this stop.
    unsafe { libc::raise(libc::SIGSTOP) };
}

fn child_command(job: &str, root: &Path) -> Command {
    let mut command = Command::new(env::current_exe().unwrap());
    command
        .args([
            "child_process",
            "--exact",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(JOB, job)
        .env(ROOT, root)
        .stdout(Stdio::piped());
    command
}

/// A child stopped before its job, run one system call at a time. All calls must come from the
/// thread that spawned it, which is its tracer.
struct Traced {
    child: Child,
    _output: BufReader<ChildStdout>,
    thread: libc::pid_t,
    /// The exit code once the traced thread ended.
    ended: Option<i32>,
}

impl Traced {
    /// `None` when this system does not let a process be traced.
    fn save(root: &Path) -> Option<Self> {
        Self::run("save", root)
    }

    /// [`Self::save`] for any of the child's jobs.
    fn run(job: &str, root: &Path) -> Option<Self> {
        let mut child = child_command(job, root).spawn().unwrap();
        let mut output = BufReader::new(child.stdout.take().unwrap());
        let thread = loop {
            let mut line = String::new();
            assert_ne!(
                output.read_line(&mut line).unwrap(),
                0,
                "the child ended before it stopped"
            );
            if line.trim() == "NOTRACE" {
                let _ = child.wait();
                eprintln!("skipped: this system does not allow tracing a child");
                return None;
            }
            if let Some(thread) = line.trim().strip_prefix("TID ") {
                break thread.parse().unwrap();
            }
        };
        let traced = Self {
            child,
            _output: output,
            thread,
            ended: None,
        };
        let status = traced.wait();
        assert!(libc::WIFSTOPPED(status), "{status:#x}");
        let options = libc::PTRACE_O_TRACESYSGOOD | libc::PTRACE_O_EXITKILL;
        traced.ptrace(libc::PTRACE_SETOPTIONS, options);
        Some(traced)
    }

    fn ptrace(&self, request: libc::c_uint, data: libc::c_int) {
        // SAFETY: the requests used here read no memory of ours; `data` is a plain number.
        let done = unsafe {
            libc::ptrace(
                request,
                self.thread,
                std::ptr::null_mut::<libc::c_void>(),
                data as usize as *mut libc::c_void,
            )
        };
        assert_eq!(done, 0, "ptrace {request}: {}", io::Error::last_os_error());
    }

    fn wait(&self) -> libc::c_int {
        let mut status = 0;
        // SAFETY: `status` outlives the call.
        let found = unsafe { libc::waitpid(self.thread, &mut status, libc::__WALL) };
        assert_eq!(found, self.thread, "{}", io::Error::last_os_error());
        status
    }

    /// Run to the next entry or exit of a system call; `false` once the save process ended.
    fn step(&mut self) -> bool {
        let mut signal = 0;
        loop {
            self.ptrace(libc::PTRACE_SYSCALL, signal);
            let status = self.wait();
            if !libc::WIFSTOPPED(status) {
                assert!(libc::WIFEXITED(status), "the child died: {status:#x}");
                self.ended = Some(libc::WEXITSTATUS(status));
                return false;
            }
            signal = match libc::WSTOPSIG(status) {
                stop if stop == libc::SIGTRAP | 0x80 => return true,
                libc::SIGSTOP | libc::SIGTRAP => 0,
                other => other,
            };
        }
    }

    /// Pass `calls` system calls; `false` when the save ended before that.
    fn advance(&mut self, calls: usize) -> bool {
        (0..calls).all(|_| self.step() && self.step())
    }

    /// Die here, as in a crash or a power cut of the process.
    fn kill(mut self) {
        // SAFETY: the pid is our own child's, not yet reaped.
        unsafe { libc::kill(self.child.id() as libc::pid_t, libc::SIGKILL) };
        while libc::WIFSTOPPED(self.wait()) {}
        if self.thread != self.child.id() as libc::pid_t {
            assert_eq!(self.child.wait().unwrap().signal(), Some(libc::SIGKILL));
        }
    }

    /// Run the rest of the save freely: whether it reported success.
    fn finish(mut self) -> bool {
        if let Some(code) = self.ended {
            if self.thread != self.child.id() as libc::pid_t {
                let _ = self.child.wait().unwrap();
            }
            return code == 0;
        }
        self.ptrace(libc::PTRACE_DETACH, 0);
        self.child.wait().unwrap().success()
    }

    /// Stop the save once `layers.conf` is the new one and `touchscreen.json` still the old.
    fn stop_half_published(&mut self, root: &Path) {
        let read = |name: &str| fs::read(root.join(name)).ok();
        let (layers, touch) = (read("layers.conf"), read("touchscreen.json"));
        loop {
            assert!(self.step(), "the save never published half of the pair");
            if read("layers.conf") != layers && read("touchscreen.json") == touch {
                return;
            }
        }
    }
}

/// A root holding generation 1, or (with `first`) touch pages and no `layers.conf` yet.
fn root_before_a_save(first: bool) -> Scratch {
    let scratch = Scratch::new();
    let mut layers = prepare(&scratch.0, &PLUS);
    if !first {
        save_generation(&mut layers, 1).unwrap();
    }
    assert_eq!(scratch.0.join("layers.conf").exists(), !first);
    scratch
}

fn before(first: bool) -> Pair {
    if first {
        (None, None)
    } else {
        both(1)
    }
}

// ---------------------------------------------------------------------------------------------
// A live writer.

#[test]
fn an_open_during_a_save_never_changes_what_the_save_reports() {
    for first in [true, false] {
        let mut calls = 0;
        loop {
            let scratch = root_before_a_save(first);
            let Some(mut save) = Traced::save(&scratch.0) else {
                return;
            };
            if !save.advance(calls) {
                assert!(save.finish());
                break;
            }
            // The writer is alive, stopped between two of its system calls; another one opens.
            let (answer, answered) = mpsc::channel();
            let root = scratch.0.clone();
            let reader = thread::spawn(move || answer.send(read_generation(&root, &PLUS)));
            let early = answered.recv_timeout(Duration::from_millis(100));
            let saved = save.finish();
            let seen = early
                .or_else(|_| answered.recv_timeout(Duration::from_secs(20)))
                .unwrap();
            reader.join().unwrap().unwrap();

            let step = format!("first save: {first}, stopped after {calls} calls");
            assert!(saved, "{step}: the save failed");
            assert_eq!(
                read_generation(&scratch.0, &PLUS).unwrap(),
                both(2),
                "{step}: a save reported as done is not on disk"
            );
            match seen {
                Ok(pair) => assert!(pair == before(first) || pair == both(2), "{step}: {pair:?}"),
                Err(error) => assert_eq!(error.kind(), io::ErrorKind::TimedOut, "{step}: {error}"),
            }
            calls += 1;
        }
        assert!(calls > 10, "the save was not traced: {calls}");
    }
}

#[test]
fn an_open_gives_up_on_a_writer_that_does_not_finish_and_touches_nothing() {
    let scratch = root_before_a_save(false);
    let Some(mut save) = Traced::save(&scratch.0) else {
        return;
    };
    save.stop_half_published(&scratch.0);
    let held = files(&scratch.0);

    let (answer, answered) = mpsc::channel();
    let root = scratch.0.clone();
    let reader = thread::spawn(move || answer.send(read_generation(&root, &PLUS)));
    let seen = answered
        .recv_timeout(Duration::from_secs(20))
        .expect("the open waited without a bound");
    reader.join().unwrap().unwrap();

    assert_eq!(files(&scratch.0), held, "the open touched a running save");
    assert_eq!(seen.unwrap_err().kind(), io::ErrorKind::TimedOut);
    assert!(save.finish());
    assert_eq!(read_generation(&scratch.0, &PLUS).unwrap(), both(2));
}

#[test]
fn an_import_waits_for_a_save_in_progress() {
    // Generation 9, exported from elsewhere.
    let source = root_before_a_save(true);
    save_generation(&mut prepare(&source.0, &PLUS), 9).unwrap();
    let elsewhere = Scratch::new();
    let bundle = elsewhere.0.join("bundle.sdeck-plus.json");
    export_for(&source.0, &bundle, &PLUS).unwrap();

    // The writer saves the imported root itself, or another model's root inside it.
    for model in [&PLUS, &CLASSIC] {
        let parent = Scratch::new();
        let plus = parent.0.join("data");
        let writer = data_root_in(&plus, model);
        for (root, model) in [(&plus, &PLUS), (&writer, model)] {
            fs::create_dir_all(root).unwrap();
            save_generation(&mut prepare(root, model), 1).unwrap();
        }
        let Some(mut save) = Traced::save(&writer) else {
            return;
        };
        save.stop_half_published(&writer);

        let (answer, answered) = mpsc::channel();
        let (from, into) = (bundle.clone(), plus.clone());
        let import = thread::spawn(move || answer.send(import_for(&from, &into, &PLUS)));
        let early = answered.recv_timeout(Duration::from_millis(300));
        assert!(
            early.is_err(),
            "{}: the import did not wait for the save: {early:?}",
            model.id
        );
        assert!(save.finish(), "{}: the save failed", model.id);
        answered
            .recv_timeout(Duration::from_secs(20))
            .unwrap()
            .unwrap();
        import.join().unwrap().unwrap();

        assert_eq!(
            read_generation(&plus, &PLUS).unwrap(),
            both(9),
            "{}",
            model.id
        );
        if model != &PLUS {
            let kept = read_generation(&writer, model).unwrap();
            assert_eq!(kept, (Some(2), None), "{}", model.id);
        }
    }
}

#[test]
fn many_saves_survive_concurrent_opens_from_threads() {
    let scratch = root_before_a_save(false);
    let mut layers = prepare(&scratch.0, &PLUS);
    let done = Arc::new(AtomicBool::new(false));
    let readers: Vec<_> = (0..3)
        .map(|_| {
            let (root, done) = (scratch.0.clone(), done.clone());
            thread::spawn(move || {
                let (mut opened, mut wrong) = (0_u32, Vec::new());
                while !done.load(Ordering::SeqCst) {
                    match read_generation(&root, &PLUS) {
                        Ok(pair) if pair.0 == pair.1 && pair.0.is_some() => opened += 1,
                        Ok(pair) => wrong.push(format!("mixed pair {pair:?}")),
                        Err(error) if error.kind() == io::ErrorKind::TimedOut => {}
                        Err(error) => wrong.push(error.to_string()),
                    }
                }
                (opened, wrong)
            })
        })
        .collect();

    let failures: Vec<_> = (2..80)
        .filter_map(|n| match save_generation(&mut layers, n) {
            Err(error) => Some(format!("save {n}: {error}")),
            Ok(()) => {
                let seen = read_generation(&scratch.0, &PLUS);
                (!matches!(seen, Ok(pair) if pair == both(n)))
                    .then(|| format!("save {n} reported done, found {seen:?}"))
            }
        })
        .collect();

    done.store(true, Ordering::SeqCst);
    for reader in readers {
        let (opened, wrong) = reader.join().unwrap();
        assert!(
            wrong.is_empty(),
            "{} wrong: {:?}",
            wrong.len(),
            wrong.first()
        );
        assert!(opened > 0);
    }
    assert!(
        failures.is_empty(),
        "{} failed: {:?}",
        failures.len(),
        failures.first()
    );
}

#[test]
fn many_saves_survive_opens_from_another_process() {
    let scratch = root_before_a_save(false);
    let mut layers = prepare(&scratch.0, &PLUS);
    let mut reader = child_command("read", &scratch.0)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let mut output = BufReader::new(reader.stdout.take().unwrap());
    let mut line = String::new();
    while line.trim() != "READY" {
        line.clear();
        assert_ne!(output.read_line(&mut line).unwrap(), 0, "no reader");
    }

    let failures: Vec<_> = (2..80)
        .filter_map(|n| match save_generation(&mut layers, n) {
            Err(error) => Some(format!("save {n}: {error}")),
            Ok(()) => {
                let seen = read_generation(&scratch.0, &PLUS);
                (!matches!(seen, Ok(pair) if pair == both(n)))
                    .then(|| format!("save {n} reported done, found {seen:?}"))
            }
        })
        .collect();

    drop(reader.stdin.take());
    let consistent = reader.wait().unwrap().success();
    assert!(consistent, "the other process saw a broken configuration");
    assert!(
        failures.is_empty(),
        "{} failed: {:?}",
        failures.len(),
        failures.first()
    );
}

// ---------------------------------------------------------------------------------------------
// A dead writer.

#[test]
fn a_save_killed_at_any_step_leaves_the_old_or_the_new_configuration() {
    for first in [true, false] {
        let mut calls = 0;
        let mut found = [false, false];
        loop {
            let scratch = root_before_a_save(first);
            let Some(mut save) = Traced::save(&scratch.0) else {
                return;
            };
            if !save.advance(calls) {
                assert!(save.finish());
                break;
            }
            save.kill();

            let step = format!("first save: {first}, killed after {calls} calls");
            let pair = read_generation(&scratch.0, &PLUS)
                .unwrap_or_else(|error| panic!("{step}: {error}"));
            assert!(pair == before(first) || pair == both(2), "{step}: {pair:?}");
            found[usize::from(pair == both(2))] = true;
            // Nothing left behind blocks the next save.
            let mut layers = prepare(&scratch.0, &PLUS);
            save_generation(&mut layers, 3).unwrap_or_else(|error| panic!("{step}: {error}"));
            assert_eq!(
                read_generation(&scratch.0, &PLUS).unwrap(),
                both(3),
                "{step}"
            );
            calls += 1;
        }
        assert_eq!(found, [true, true], "both sides of the save were reached");
    }
}

/// A root whose save died with `layers.conf` published and `touchscreen.json` not: `None` when
/// children cannot be traced.
fn interrupted_root() -> Option<Scratch> {
    let scratch = root_before_a_save(false);
    let mut save = Traced::save(&scratch.0)?;
    save.stop_half_published(&scratch.0);
    save.kill();
    Some(scratch)
}

#[test]
fn a_recovery_killed_at_any_step_leaves_the_previous_configuration() {
    for first in [true, false] {
        let mut calls = 0;
        loop {
            // A save died with half of the pair published.
            let scratch = root_before_a_save(first);
            let Some(mut save) = Traced::save(&scratch.0) else {
                return;
            };
            save.stop_half_published(&scratch.0);
            save.kill();
            let journal = scratch.0.join("touchscreen.save-journal");
            assert!(journal.exists(), "there is something to recover");

            let Some(mut recovery) = Traced::run("recover", &scratch.0) else {
                return;
            };
            if !recovery.advance(calls) {
                assert!(recovery.finish(), "the recovery failed");
                assert!(!journal.exists(), "the recovery ran to its end");
                break;
            }
            recovery.kill();

            let step = format!("first save: {first}, recovery killed after {calls} calls");
            let pair = read_generation(&scratch.0, &PLUS)
                .unwrap_or_else(|error| panic!("{step}: {error}"));
            assert_eq!(pair, before(first), "{step}");
            assert!(!journal.exists(), "{step}: the next open repairs it");
            let mut layers = prepare(&scratch.0, &PLUS);
            save_generation(&mut layers, 3).unwrap_or_else(|error| panic!("{step}: {error}"));
            assert_eq!(
                read_generation(&scratch.0, &PLUS).unwrap(),
                both(3),
                "{step}"
            );
            calls += 1;
        }
        assert!(calls > 10, "the recovery was not traced: {calls}");
    }
}

#[test]
fn an_export_waits_for_a_save_in_progress() {
    let scratch = root_before_a_save(false);
    let Some(mut save) = Traced::save(&scratch.0) else {
        return;
    };
    save.stop_half_published(&scratch.0);
    let elsewhere = Scratch::new();
    let bundle = elsewhere.0.join("bundle.sdeck-plus.json");

    let (answer, answered) = mpsc::channel();
    let (from, into) = (scratch.0.clone(), bundle.clone());
    let export = thread::spawn(move || answer.send(export_for(&from, &into, &PLUS)));
    let early = answered.recv_timeout(Duration::from_millis(300));
    assert!(
        early.is_err(),
        "the export did not wait for the save: {early:?}"
    );
    assert!(!bundle.exists(), "nothing is written while the save runs");
    assert!(save.finish(), "the save failed");
    answered
        .recv_timeout(Duration::from_secs(20))
        .unwrap()
        .unwrap();
    export.join().unwrap().unwrap();

    let imported = elsewhere.0.join("imported");
    import_for(&bundle, &imported, &PLUS).unwrap();
    assert_eq!(read_generation(&imported, &PLUS).unwrap(), both(2));
}

#[test]
fn an_export_after_an_interrupted_save_holds_the_previous_pair() {
    let Some(scratch) = interrupted_root() else {
        return;
    };
    let elsewhere = Scratch::new();
    let bundle = elsewhere.0.join("bundle.sdeck-plus.json");
    let held = files(&scratch.0);

    export_for(&scratch.0, &bundle, &PLUS).unwrap();

    assert_eq!(files(&scratch.0), held, "an export only reads");
    let imported = elsewhere.0.join("imported");
    import_for(&bundle, &imported, &PLUS).unwrap();
    assert_eq!(read_generation(&imported, &PLUS).unwrap(), both(1));
}

#[test]
fn a_read_only_root_reads_the_previous_configuration_and_is_left_alone() {
    let Some(scratch) = interrupted_root() else {
        return;
    };
    let clean = root_before_a_save(false);
    for (scratch, expected) in [(&scratch, both(1)), (&clean, both(1))] {
        let held = files(&scratch.0);
        fs::set_permissions(&scratch.0, fs::Permissions::from_mode(0o500)).unwrap();
        if fs::write(scratch.0.join("probe"), b"").is_ok() {
            eprintln!("skipped: permissions do not apply to this user");
            return;
        }
        let opened = LayerStore::open_at(&scratch.0);
        let saved = opened.as_ref().ok().map(|layers| {
            let mut layers = layers.clone();
            layers.create("Unsaved").unwrap();
            layers.persist().is_ok()
        });
        fs::set_permissions(&scratch.0, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(observed(&opened.unwrap()), expected);
        assert_eq!(saved, Some(false), "a save in a read-only root cannot work");
        assert_eq!(files(&scratch.0), held);
        // Writable again, the next open repairs it.
        assert_eq!(read_generation(&scratch.0, &PLUS).unwrap(), expected);
    }
}

#[test]
fn an_unreadable_journal_still_refuses_the_open_and_is_kept() {
    let scratch = root_before_a_save(false);
    fs::write(scratch.0.join("touchscreen.save-journal"), b"garbage").unwrap();
    let held = files(&scratch.0);
    let error = LayerStore::open_at(&scratch.0).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidInput, "{error}");
    assert_eq!(files(&scratch.0), held);
}

#[test]
fn stale_temporary_files_do_not_block_saves() {
    let scratch = root_before_a_save(false);
    let mut layers = prepare(&scratch.0, &PLUS);
    let organization = Organization::open_at(&scratch.0, &layers).unwrap();
    let mut stale: Vec<String> = [
        "layers.conf.tmp",
        "touchscreen.json.tmp",
        "touchscreen.save-journal.tmp",
        "layers.conf.rollback",
        "layers.conf.recover",
    ]
    .map(String::from)
    .to_vec();
    // A crashed run with the same process number left these, whatever the counter was.
    stale.extend((0..256).map(|n| format!(".organization.json.{}.{n}.tmp", std::process::id())));
    for name in &stale {
        let path = scratch.0.join(name);
        fs::write(&path, b"left by a crash").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o400)).unwrap();
    }

    save_generation(&mut layers, 2).unwrap();
    organization.persist().unwrap();

    let reopened = LayerStore::open_at(&scratch.0).unwrap();
    assert_eq!(observed(&reopened), both(2));
    Organization::open_at(&scratch.0, &reopened).unwrap();
}
