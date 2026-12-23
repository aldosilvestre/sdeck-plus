//! A random-sequence probe of autosave (odd/tasks/guided-workspace.md T3, T7, S4, S5, S8):
//! edits of bindings, button text, key pictures and the strip or keypad background, removals,
//! folder links, dial presets, library assignments, plugin removal, key swaps, pages added and
//! deleted, exports, imports, navigation, Undo, Test action, writes that fail and the window
//! closing, through the real window and the real layer worker. One seed in five runs on a
//! Stream Deck Classic, for its keypad background.
//!
//! The invariant: once the queue drains, or the window closed with the worker drained, what the
//! app shows (its stores, the form, the message) and what the disk holds agree for every control,
//! its text and its picture. After every step the history is in the order the edits were made,
//! and no picture a control names is missing.
//!
//! [`undo_walks_the_shared_history_back_in_order`] checks the one history of the three kinds:
//! every edit that changes something is one step, and Undo returns through the same states in
//! reverse.
//!
//! Writes fail the ways a user's can: a folder that refuses new files, a disk that fills up, files
//! that cannot be read, and the profiles failing after the bindings were written.
//!
//! A seed decides the whole sequence. The normal run takes a small fixed set of seeds.
//! `SDECK_PROBE_COUNT` (from `SDECK_PROBE_FROM`, 0 by default) runs a range instead,
//! `SDECK_PROBE_LOG=1` prints the steps of a failing one and `SDECK_PROBE_TALLY=1` the steps of
//! every one, to count what the seeds exercise.

use super::action_catalog_tests::{catalog_drop, catalog_fixture};
use super::autosave_tests::{audio_folder, Rig};
use super::dial_preset_tests::preset_drop;
use super::preview_model_tests::{descendants_of, model_fixture};
use super::*;
use sdeck_plus::{
    button_text::ButtonText,
    device_model::{DeviceModel, CLASSIC, PLUS},
    features::{FeatureAction, TouchscreenAction},
    info::InfoSource,
    plugins::PluginBinding,
};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    os::unix::fs::PermissionsExt,
    panic::{catch_unwind, AssertUnwindSafe},
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

/// The seeds of the normal run. Past the first few, each one caught a rule broken on purpose: no
/// form recovery after a failed write (19, 25), no re-reading of the disk after a refused closing
/// write (25), no last write when quitting (135), a last write that forgets a key swap (0, 129,
/// 135), a step put back at the end of the history (18, 34), a failed button text not kept (59)
/// or left pending unseen (0, 27), "Autosaved" over a pending edit (147) and over a change the
/// file lacks (200). An artwork edit that leaves no step, and an Undo that loses its picture, are
/// caught by [`undo_walks_the_shared_history_back_in_order`] on almost any seed.
const SEEDS: [u64; 24] = [
    0, 1, 2, 3, 4, 5, 6, 7, 9, 18, 19, 24, 25, 27, 34, 35, 54, 59, 77, 106, 129, 135, 147, 200,
];
const STEPS: usize = 40;
const PROBE_SYNC: &str = "probe-sync";

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    /// A number below `limit`.
    fn below(&mut self, limit: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % limit
    }

    fn one_in(&mut self, limit: u64) -> bool {
        self.below(limit) == 0
    }
}

// --- Writes that fail -------------------------------------------------------------------------

/// A way a write really fails for a user.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fault {
    /// The folder refuses new files; what it holds stays readable.
    ReadOnly,
    /// The disk is full: a temporary file is cut short.
    DiskFull,
    /// The files cannot be read either.
    Unreadable,
    /// Only the artwork cannot be written.
    Artwork,
    /// The profiles cannot be written after the bindings were.
    Profiles,
}

impl Fault {
    fn any(rng: &mut Rng) -> Self {
        [
            Self::ReadOnly,
            Self::DiskFull,
            Self::Unreadable,
            Self::Profiles,
        ][rng.below(4) as usize]
    }

    /// Whether `layers.conf` is still written under it.
    fn writes_bindings(self) -> bool {
        self == Self::Profiles
    }
}

enum Restore {
    Mode(PathBuf, u32),
    /// A link to the full device stands for a temporary file.
    Full(PathBuf),
    /// A folder stands where the artwork store's temporary file goes.
    Occupied(PathBuf),
    Directory(PathBuf, Option<Vec<u8>>),
}

/// The artwork store removes what stands where its temporary file goes before writing, so a
/// folder there is what makes it fail. It may leave a file cut short, as a crash does.
fn occupy_artwork(root: &Path) -> Vec<Restore> {
    ["artwork.conf", "keypad-background.conf"]
        .iter()
        .filter_map(|name| {
            let path = root.join(format!("{name}.tmp"));
            let _ = std::fs::remove_file(&path);
            std::fs::create_dir(&path)
                .is_ok()
                .then_some(Restore::Occupied(path))
        })
        .collect()
}

/// The fault in force: undone when dropped.
struct Faulted(Vec<Restore>);

fn set_mode(path: &Path, mode: u32) {
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode));
}

impl Faulted {
    fn new(fault: Fault, roots: &[PathBuf]) -> Self {
        let mut restores = Vec::new();
        for root in roots {
            let mode = |path: &Path| {
                std::fs::metadata(path)
                    .ok()
                    .map(|metadata| metadata.permissions().mode() & 0o7777)
            };
            match fault {
                Fault::Artwork => restores.extend(occupy_artwork(root)),
                Fault::ReadOnly | Fault::Unreadable => {
                    if fault == Fault::Unreadable {
                        for name in ["layers.conf", "organization.json", "artwork.conf"] {
                            let path = root.join(name);
                            if let Some(previous) = mode(&path) {
                                set_mode(&path, 0);
                                restores.push(Restore::Mode(path, previous));
                            }
                        }
                    }
                    if let Some(previous) = mode(root) {
                        set_mode(root, 0o500);
                        restores.push(Restore::Mode(root.clone(), previous));
                    }
                }
                Fault::DiskFull => {
                    // The layer stores write over a leftover temporary file and leave one.
                    for name in ["layers.conf", "touchscreen.json"] {
                        let path = root.join(format!("{name}.tmp"));
                        let _ = std::fs::remove_file(&path);
                        if std::os::unix::fs::symlink("/dev/full", &path).is_ok() {
                            restores.push(Restore::Full(path));
                        }
                    }
                    restores.extend(occupy_artwork(root));
                }
                Fault::Profiles => {
                    let path = root.join("organization.json");
                    let previous = std::fs::read(&path).ok();
                    let _ = std::fs::remove_file(&path);
                    if std::fs::create_dir(&path).is_ok() {
                        let _ = std::fs::write(path.join("sentinel"), b"keep");
                        restores.push(Restore::Directory(path, previous));
                    }
                }
            }
        }
        Self(restores)
    }
}

impl Drop for Faulted {
    fn drop(&mut self) {
        for restore in self.0.drain(..).rev() {
            match restore {
                Restore::Mode(path, mode) => set_mode(&path, mode),
                Restore::Full(path) => {
                    if std::fs::symlink_metadata(&path)
                        .is_ok_and(|metadata| metadata.file_type().is_symlink())
                    {
                        let _ = std::fs::remove_file(&path);
                        // What a full disk leaves behind: a temporary file cut short.
                        let _ = std::fs::write(&path, "streamdeck-layers-v1\nactive\t4");
                    }
                }
                Restore::Occupied(path) => {
                    if path.is_dir() && std::fs::remove_dir(&path).is_ok() {
                        let _ = std::fs::write(&path, "streamdeck-artwork-v3\n42");
                    }
                }
                Restore::Directory(path, previous) => {
                    if path.is_dir() {
                        let _ = std::fs::remove_dir_all(&path);
                        if let Some(previous) = previous {
                            let _ = std::fs::write(&path, previous);
                        }
                    }
                }
            }
        }
    }
}

/// Makes `folder` and every folder under it removable again.
fn writable(folder: &Path) {
    set_mode(folder, 0o700);
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            writable(&entry.path());
        }
    }
}

/// Whether permissions bind this user: they do not bind root.
fn permissions_apply() -> bool {
    let folder = std::env::temp_dir().join(format!("sdeck-probe-modes-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    set_mode(&folder, 0o500);
    let refused = std::fs::write(folder.join("file"), b"x").is_err();
    set_mode(&folder, 0o700);
    std::fs::remove_dir_all(folder).unwrap();
    refused
}

// --- The worker ---------------------------------------------------------------------------

/// The real layer worker, given one queued command at a time and waited for.
struct Worker {
    commands: mpsc::Sender<LayerCommand>,
    events: mpsc::Receiver<MonitorEvent>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Worker {
    fn start() -> Self {
        let (commands, receiver) = mpsc::channel();
        let (output, events) = mpsc::channel();
        let thread = std::thread::spawn(move || {
            feature_runtime::run_worker(receiver, output, Default::default());
        });
        Self {
            commands,
            events,
            thread: Some(thread),
        }
    }

    /// Have the worker do `command` and return what it answered. An action that does nothing
    /// follows it, whose answer says the command is over, answered or not.
    fn run(&self, command: LayerCommand) -> Vec<MonitorEvent> {
        self.commands.send(command).unwrap();
        self.commands
            .send(LayerCommand::Execute {
                binding_id: PROBE_SYNC.into(),
                action: Action::None,
            })
            .unwrap();
        let mut answers = Vec::new();
        loop {
            match self
                .events
                .recv_timeout(Duration::from_secs(20))
                .expect("the worker answers")
            {
                MonitorEvent::ActionDispatched => return answers,
                MonitorEvent::AppEvent { name } if name == "Action dispatched." => {}
                event => answers.push(event),
            }
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.commands.send(LayerCommand::Shutdown);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// What the app's worker does when the window closes: it was told to stop, with `commands` still
/// queued.
fn close_worker(commands: VecDeque<LayerCommand>) {
    let (sender, receiver) = mpsc::channel();
    let (output, _events) = mpsc::channel();
    for command in commands {
        sender.send(command).unwrap();
    }
    sender.send(LayerCommand::Shutdown).unwrap();
    std::thread::spawn(move || {
        feature_runtime::run_worker(receiver, output, std::sync::Arc::new(AtomicBool::new(true)));
    })
    .join()
    .unwrap();
}

// --- One sequence ---------------------------------------------------------------------------

fn kind(command: &LayerCommand) -> &'static str {
    match command {
        LayerCommand::SaveBinding(..) => "binding",
        LayerCommand::Persist(..) => "page",
        LayerCommand::Reconcile { .. } => "closing",
        LayerCommand::SwapKeys { .. } => "swap",
        LayerCommand::ExportConfiguration { .. } => "export",
        LayerCommand::ImportConfiguration { .. } => "import",
        LayerCommand::PersistReported { .. } => "removal",
        LayerCommand::SaveProfile(..) => "profile",
        LayerCommand::SaveMerge { .. } => "merge",
        LayerCommand::CloseWrite { .. } => "close",
        _ => "other",
    }
}

/// How the stores differ: the controls stored differently, and the pages.
fn differences(memory: &LayerStore, disk: &LayerStore) -> (Vec<String>, Vec<String>) {
    let controls = memory
        .changed_controls(disk)
        .into_iter()
        .map(|edit| {
            format!(
                "{} {:?} {}: app {} | disk {}",
                edit.before.layer(),
                edit.before.control(),
                edit.before.number(),
                shown_rows(memory, &edit.before),
                shown_rows(disk, &edit.after),
            )
        })
        .collect();
    let mut pages = Vec::new();
    // Keypad pages and touch pages.
    let stored = |store: &LayerStore| -> Vec<String> {
        store
            .configurations()
            .map(|configuration| configuration.name.clone())
            .collect()
    };
    let mut mine = stored(memory);
    let mut theirs = stored(disk);
    mine.sort();
    theirs.sort();
    if mine != theirs {
        pages.push(format!("pages: app {mine:?} | disk {theirs:?}"));
    }
    if memory.active() != disk.active() {
        pages.push(format!(
            "page in view: app {} | disk {}",
            memory.active(),
            disk.active()
        ));
    }
    (controls, pages)
}

/// What `store` holds of a control of a keypad page or dial, in words.
fn shown_rows(store: &LayerStore, at: &sdeck_plus::layers::ControlSnapshot) -> String {
    let number = at.number();
    let triggers = match at.control() {
        ControlKind::Button => vec![Trigger::KeyPress(number), Trigger::KeyHold(number)],
        ControlKind::Encoder => vec![
            Trigger::EncoderPress(number),
            Trigger::EncoderClockwise(number),
            Trigger::EncoderCounterClockwise(number),
        ],
        _ => Vec::new(),
    };
    let rows: Vec<String> = triggers
        .iter()
        .filter_map(|trigger| {
            let action = store.binding(at.layer(), trigger);
            let page_return = store.page_return(at.layer(), trigger);
            let info = store.display_binding(at.layer(), trigger);
            (action.is_some() || page_return.is_some() || info.is_some())
                .then(|| format!("{trigger:?}={action:?}/{page_return:?}/{info:?}"))
        })
        .collect();
    format!("[{}]", rows.join(", "))
}

/// What the artwork store holds: for each page and control, the picture's name and the text.
type Art = BTreeMap<(String, String), (Option<String>, Option<ButtonText>)>;

fn art_rows(store: &ArtworkStore, pages: &BTreeSet<String>) -> Art {
    let mut rows = Art::new();
    for page in pages {
        for target in ArtworkTarget::all_for(store.model()) {
            let picture = store
                .assigned_path_in_layer(page, target)
                .map(|path| path.file_name().unwrap().to_string_lossy().into_owned());
            let text = store.button_text_in_layer(page, target).cloned();
            if picture.is_some() || text.is_some() {
                rows.insert((page.clone(), format!("{target:?}")), (picture, text));
            }
        }
    }
    rows
}

/// Keys `first` and `second` of `page` trade their rows.
fn swap_art(rows: &mut Art, page: &str, first: u8, second: u8) {
    let at = |key| (page.to_owned(), format!("{:?}", ArtworkTarget::Keypad(key)));
    let (one, other) = (rows.remove(&at(first)), rows.remove(&at(second)));
    if let Some(one) = one {
        rows.insert(at(second), one);
    }
    if let Some(other) = other {
        rows.insert(at(first), other);
    }
}

struct Probe<'a> {
    rig: Rig<'a>,
    worker: Worker,
    rng: Rng,
    /// What the window queued and the worker has not been given yet.
    queue: VecDeque<LayerCommand>,
    /// The actions the window sent to be run.
    executed: Vec<Action>,
    log: Vec<String>,
    failures: Vec<String>,
    /// A write no edit tracks failed: pages may differ, and the message says so.
    untracked_failed: bool,
    /// The app said changes "may not be in the file" and has not said "Autosaved" since.
    told_behind: bool,
    /// A merge of touch sections was not written: the sections may differ while the app says so.
    merge_failed: bool,
    /// A disk that stays broken: the fault of the next writes, and how many more.
    streak: Option<(Fault, u64)>,
    /// Artwork that stays unwritable, and for how many more steps.
    stuck: Option<(Faulted, u64)>,
    bundles: Vec<PathBuf>,
    link: Option<Button>,
    scratch: PathBuf,
    roots: Vec<PathBuf>,
    model: &'static DeviceModel,
    /// Every page there ever was: a deleted one must leave no row behind.
    pages: BTreeSet<String>,
    pictures: Vec<PathBuf>,
}

impl Probe<'_> {
    fn artwork_root(&self) -> PathBuf {
        let artwork = self.rig.artwork();
        let store = artwork.store.borrow();
        store.as_ref().unwrap().root().to_path_buf()
    }

    /// The rows the window holds.
    fn art(&self) -> Art {
        let artwork = self.rig.artwork();
        let store = artwork.store.borrow();
        art_rows(store.as_ref().unwrap(), &self.pages)
    }

    /// The disk holds the rows `expected`, and every picture they name is there.
    fn check_artwork(&mut self, expected: &Art, when: &str) {
        let disk = match ArtworkStore::open_at_model(self.artwork_root(), self.model) {
            Ok(disk) => disk,
            Err(error) => {
                self.failures
                    .push(format!("{when}: the artwork cannot be read: {error}"));
                return;
            }
        };
        if !disk.diagnostics().is_empty() {
            self.failures
                .push(format!("{when}: artwork: {:?}", disk.diagnostics()));
        }
        let held = art_rows(&disk, &self.pages);
        if held != *expected {
            self.failures.push(format!(
                "{when}: line={:?}\n  artwork: app {expected:?}\n  disk {held:?}",
                self.rig.line()
            ));
        }
    }

    /// What holds after every step, whatever is still on its way.
    fn check_step(&mut self) {
        self.hear();
        let pages = self
            .rig
            .layers
            .borrow()
            .configurations()
            .map(|page| page.name.clone())
            .collect::<Vec<_>>();
        self.pages.extend(pages);
        let ids = self.rig.ui().autosave.history_ids();
        if !ids.windows(2).all(|pair| pair[0] < pair[1]) {
            self.failures
                .push(format!("the history is out of order: {ids:?}"));
        }
        let artwork = self.rig.artwork();
        let missing: Vec<String> = {
            let store = artwork.store.borrow();
            let store = store.as_ref().unwrap();
            self.pages
                .iter()
                .flat_map(|page| {
                    ArtworkTarget::all_for(self.model)
                        .into_iter()
                        .filter_map(|target| store.assigned_path_in_layer(page, target))
                        // An imported bundle names pictures the user is to copy in.
                        .filter(|path| {
                            !path.is_file()
                                && !path
                                    .parent()
                                    .is_some_and(|folder| folder.ends_with("imagenes"))
                        })
                        .map(move |path| format!("{page}: {}", path.display()))
                })
                .collect()
        };
        if !missing.is_empty() {
            let after = self.log.last().cloned().unwrap_or_default();
            self.failures.push(format!(
                "after {after}: a picture in use is gone: {missing:?}"
            ));
        }
        // A text that could not be written is pending only while its key is shown.
        if let Some((page, target)) = self.rig.ui().autosave.failed_text() {
            let ui = self.rig.ui();
            let shown = (ui.control_kind() == ControlKind::Button)
                .then(|| ui.control_number())
                .flatten()
                .map(ArtworkTarget::Keypad);
            if shown != Some(target) || page != self.rig.layers.borrow().active() {
                self.failures.push(format!(
                    "after {:?}: a failed text of {page} {target:?} waits unseen",
                    self.log.last()
                ));
            }
        }
        let line = self.rig.line();
        if line == "Autosaved" && self.rig.ui().autosave.has_unsaved() {
            self.failures.push(format!(
                "after {:?}: \"Autosaved\" with an edit pending",
                self.log.last()
            ));
        }
        if line.contains("no longer available") {
            self.failures
                .push(format!("an Undo lost its picture: {line}"));
        }
    }

    /// The button text form shows what the key holds.
    fn check_text_form(&mut self, when: &str) {
        let ui = self.rig.ui();
        if ui.control_kind() != ControlKind::Button {
            return;
        }
        let Some(key) = ui.control_number() else {
            return;
        };
        let page = self.rig.layers.borrow().active().to_owned();
        let stored = self
            .rig
            .artwork()
            .store
            .borrow()
            .as_ref()
            .unwrap()
            .button_text_in_layer(&page, ArtworkTarget::Keypad(key))
            .cloned();
        let shown = self.rig.widgets._text_editor.options.value();
        let agrees = match &stored {
            Some(stored) if !stored.text.is_empty() => shown.as_ref() == Some(stored),
            _ => shown.as_ref().is_none_or(|shown| shown.text.is_empty()),
        };
        if !agrees {
            self.failures.push(format!(
                "{when}: key {key} shows text {shown:?}, stored {stored:?}; line={:?}",
                self.rig.line()
            ));
        }
    }

    fn note(&mut self, step: impl Into<String>) {
        self.log.push(step.into());
    }

    fn pull(&mut self) {
        for command in self.rig.requests.try_iter() {
            match command {
                LayerCommand::Execute { action, .. } | LayerCommand::ExecuteStep { action, .. } => {
                    self.executed.push(action)
                }
                command => self.queue.push_back(command),
            }
        }
    }

    /// A key swap, an export or an import is on its way: the window takes no input.
    fn busy(&self) -> bool {
        self.queue
            .iter()
            .any(|command| matches!(kind(command), "swap" | "export" | "import"))
    }

    fn deliver(&self, events: Vec<MonitorEvent>) {
        let widgets = self.rig.widgets;
        EventSurface {
            status: widgets.status.clone(),
            connection_detail: widgets.connection_detail.clone(),
            toast: widgets.toast.clone(),
            feature_runtime: widgets.feature_runtime.clone(),
            preview: widgets.preview.clone(),
            touch_status: widgets.touch_status.clone(),
            artwork: self.rig.artwork(),
            organization_writes: widgets.organization_writes.clone(),
            ticks: dial_totals(),
        }
        .apply_all(events, true);
    }

    /// The fault of the next write: one time in `odds` a new one, which often lasts.
    fn next_fault(&mut self, odds: u64) -> Option<Fault> {
        if let Some((fault, left)) = self.streak.take() {
            if left > 1 {
                self.streak = Some((fault, left - 1));
            }
            return Some(fault);
        }
        let fault = self.rng.one_in(odds).then(|| Fault::any(&mut self.rng));
        if let Some(fault) = fault {
            if self.rng.one_in(2) {
                self.streak = Some((fault, 1 + self.rng.below(3)));
            }
        }
        fault
    }

    /// Give the worker the oldest queued command, failing it one time in `odds`, and let the
    /// window hear the answer.
    fn answer(&mut self, odds: u64) {
        let Some(command) = self.queue.pop_front() else {
            return;
        };
        let what = kind(&command);
        let fault = self.next_fault(odds);
        let answers = {
            let _fault = fault.map(|fault| Faulted::new(fault, &self.roots));
            self.worker.run(command)
        };
        if fault.is_some() && matches!(what, "page" | "profile" | "merge") {
            self.untracked_failed = true;
            self.merge_failed |= what == "merge";
        }
        self.deliver(answers);
        self.hear();
        self.note(format!(
            "write {what} fault={fault:?} -> line={:?} toast={:?}",
            self.rig.line(),
            self.rig.toast().label.text()
        ));
        self.pull();
    }

    fn drain(&mut self, odds: u64) {
        for _ in 0..200 {
            self.pull();
            if self.queue.is_empty() {
                return;
            }
            self.answer(odds);
        }
        self.failures.push("the queue never drains".into());
    }

    /// Follow what the app last said about the file as a whole: a later message about one
    /// Undo or one failure does not take back that changes may be missing from it.
    fn hear(&mut self) {
        let line = self.rig.line();
        if line == "Autosaved" {
            self.told_behind = false;
        }
        if [line, self.rig.toast().label.text().to_string()]
            .iter()
            .any(|text| text.contains("may not be in the file"))
        {
            self.told_behind = true;
        }
    }

    fn message_allows_pages_to_differ(&mut self) -> bool {
        self.hear();
        self.untracked_failed && self.told_behind
    }

    fn check_disk(&mut self, expected: &LayerStore, when: &str, pages_may_differ: bool) {
        let disk = match LayerStore::open_at_model(self.rig.root(), self.model) {
            Ok(disk) => disk,
            Err(error) => {
                self.failures
                    .push(format!("{when}: the disk cannot be read: {error}"));
                return;
            }
        };
        let (mut controls, mut pages) = differences(expected, &disk);
        if pages_may_differ {
            pages.clear();
            if self.merge_failed {
                controls.retain(|control| !control.contains(" Touch "));
            }
        }
        if !controls.is_empty() || !pages.is_empty() {
            self.failures.push(format!(
                "{when}: line={:?} toast={:?}\n  {}",
                self.rig.line(),
                self.rig.toast().label.text(),
                controls
                    .into_iter()
                    .chain(pages)
                    .collect::<Vec<_>>()
                    .join("\n  ")
            ));
        }
    }

    /// The form shows what is stored, unless something typed is still pending, which then is not
    /// called saved.
    fn check_form(&mut self, when: &str) {
        let ui = self.rig.ui();
        let layers = self.rig.layers;
        if ui.autosave.has_unsaved() {
            let line = self.rig.line();
            if line == "Autosaved" || line == "Saved" {
                self.failures
                    .push(format!("{when}: {line:?} with an edit pending"));
            }
            return;
        }
        self.check_text_form(when);
        let ui = self.rig.ui();
        if ui.control_kind() == ControlKind::Background {
            return;
        }
        let Ok((layer, trigger, action)) = ui.binding_from_widgets(layers) else {
            return;
        };
        let (Ok(page_return), Ok(info)) = (ui.page_return_from_widgets(), ui.info_from_widgets())
        else {
            return;
        };
        let store = layers.borrow();
        let stored = (
            store
                .binding(&layer, &trigger)
                .map(|action| sdeck_plus::asset_links::unlink_action(store.root(), &action))
                .unwrap_or(Action::None),
            store.page_return(&layer, &trigger),
            store.display_binding(&layer, &trigger),
        );
        // A form the store would refuse, over a control that stores nothing: a cleared form,
        // with nothing to run.
        if stored == (Action::None, None, None)
            && store
                .clone()
                .set_binding(
                    &layer,
                    &trigger,
                    action.clone(),
                    page_return.clone(),
                    info.clone(),
                )
                .is_err()
        {
            return;
        }
        let shown = (action, page_return, info);
        if shown != stored {
            self.failures.push(format!(
                "{when}: the form of {layer} {trigger:?} shows {shown:?}, stored {stored:?}"
            ));
        }
    }

    /// Test action runs what the form shows, or nothing.
    fn test_action(&mut self) {
        let button = self.rig.button("Test action");
        if !button.is_sensitive() {
            return;
        }
        let shown = self
            .rig
            .ui()
            .binding_from_widgets(self.rig.layers)
            .ok()
            .map(|(_, _, action)| action);
        self.pull();
        self.executed.clear();
        button.emit_clicked();
        self.pull();
        let ran: Vec<Action> = std::mem::take(&mut self.executed);
        self.note(format!("test action ran {ran:?}"));
        let Some(shown) = shown else { return };
        let root = self.rig.root();
        for action in ran {
            let action = sdeck_plus::asset_links::unlink_action(&root, &action);
            if action != shown {
                self.failures.push(format!(
                    "Test action ran {action:?} while the form showed {shown:?}; line={:?}",
                    self.rig.line()
                ));
            }
        }
    }

    /// Answer the confirmation a change asks for, if one is up.
    fn accept_dialogs(&self) {
        for window in gtk::Window::toplevels().snapshot() {
            if let Ok(dialog) = window.downcast::<gtk::Dialog>() {
                if dialog.is_visible() {
                    dialog.response(ResponseType::Accept);
                }
            }
        }
    }

    fn select_key(&mut self) -> u8 {
        let key = 1 + self.rng.below(5) as u8;
        self.rig.select_key(key);
        key
    }

    /// Choose `index` in the Action picker.
    fn choose(&mut self, index: u32) {
        self.rig.ui().action_picker.set_selected(index);
    }

    fn pause_perhaps(&mut self) {
        if self.rng.one_in(2) {
            let autosave = self.rig.ui().autosave.clone();
            super::autosave_tests::run_until("the pause", move || !autosave.is_waiting());
            self.note("pause");
        }
    }

    /// One thing the user (or the device) does.
    fn act(&mut self, op: u64) {
        let ui = self.rig.ui().clone();
        let runtime = self.rig.runtime().clone();
        let layers = self.rig.layers.clone();
        match op {
            0 => {
                let key = self.select_key();
                self.note(format!("select key {key}"));
            }
            1 => {
                if ui.control_kind() == ControlKind::Button {
                    ui.hold_toggle.set_active(!ui.hold_toggle.is_active());
                    self.note("hold");
                }
            }
            2 => {
                self.choose(0);
                let pages = ui.layer_target_model.n_items();
                if pages > 1 && self.rng.one_in(2) {
                    ui.layer_target_picker
                        .set_selected(self.rng.below(u64::from(pages)) as u32);
                }
                self.note("choose switch page");
            }
            3 | 4 => {
                self.choose(if op == 3 { 4 } else { 1 });
                // Typing on with pauses: each leaves a write of its own.
                for _ in 0..1 + self.rng.below(3) {
                    let text = format!("t{}", self.rng.below(4));
                    ui.text_entry.set_text(&text);
                    self.note(format!("type {text} (op {op})"));
                    self.pause_perhaps();
                }
            }
            5 => {
                ui.autosave.flush();
                self.note("enter");
            }
            6 => {
                let button = self.rig.button("Remove");
                if button.is_sensitive() {
                    button.emit_clicked();
                    self.note("remove");
                }
            }
            7 => {
                if self.link.is_none() {
                    self.link = Some(audio_folder(&runtime));
                    self.note("new folder");
                }
                if let Some(button) = self.link.clone() {
                    button.emit_clicked();
                    self.note("link folder");
                }
            }
            8 => {
                let (first, second) = (1 + self.rng.below(5) as u8, 1 + self.rng.below(5) as u8);
                let page = layers.borrow().active().to_owned();
                let done = runtime.swap_keys(&page, first, second);
                self.note(format!("swap {first} {second}: {done}"));
            }
            9 => {
                let bundle = self.scratch.join(format!("{}.json", self.log.len()));
                self.bundles.push(bundle.clone());
                runtime.export_configuration(bundle);
                self.note("export");
            }
            10 => {
                let bundles: Vec<_> = self.bundles.iter().filter(|path| path.exists()).collect();
                if !bundles.is_empty() {
                    let bundle = bundles[self.rng.below(bundles.len() as u64) as usize].clone();
                    runtime.import_configuration(bundle);
                    self.note("import");
                }
            }
            11 => {
                let pages = layers.borrow().names();
                let page = pages[self.rng.below(pages.len() as u64) as usize].clone();
                runtime.execute("go".into(), Action::SwitchLayer(page.clone()));
                self.note(format!("navigate {page}"));
            }
            12 => {
                ui.autosave.undo();
                self.note("undo");
            }
            13 => {
                if self.rig.toast().offers_action() {
                    self.rig.toast().action.emit_clicked();
                    self.note("toast undo");
                }
            }
            14 => {
                let removed = runtime.remove_plugin_bindings("demo");
                self.note(format!(
                    "plugin removal: {}",
                    removed.is_ok_and(|removed| removed.is_some())
                ));
            }
            15 => {
                ui.info_toggle.set_active(!ui.info_toggle.is_active());
                self.note("information");
            }
            16 => {
                let weather = InfoSource::ALL
                    .iter()
                    .position(|source| *source == InfoSource::Weather)
                    .unwrap() as u32;
                let city = format!("city{}", self.rng.below(3));
                ui.info_source.set_selected(weather);
                ui.info_location.set_text(&city);
                if self.rng.one_in(2) {
                    ui.info_toggle.set_active(true);
                }
                self.note(format!("weather {city}"));
                self.pause_perhaps();
            }
            17 => {
                ui.return_toggle.set_active(!ui.return_toggle.is_active());
                if self.rng.one_in(2) {
                    ui.return_seconds
                        .set_text(&format!("{}", 5 + self.rng.below(3)));
                }
                self.note("page return");
            }
            18 => {
                let key = self.rng.below(5) as usize;
                let caption = ["Go to profile or page", "Run command", "Send named event"]
                    [self.rng.below(3) as usize];
                catalog_drop(self.rig.widgets, caption, key);
                self.note(format!("library {caption} on key {}", key + 1));
            }
            19 => self.test_action(),
            20 => {
                if self.rng.one_in(2) && self.model.dials > 0 {
                    let dial = self.rng.below(2) as usize;
                    let preset = ["Volume", "Tracks", "Pages"][self.rng.below(3) as usize];
                    preset_drop(self.rig.widgets, preset, dial);
                    self.note(format!("preset {preset} on dial {}", dial + 1));
                } else {
                    let dial = 1 + self.rng.below(2) as u8;
                    if ui
                        .select_control(ControlKind::Encoder, Some(dial), true)
                        .is_ok()
                    {
                        ui.load_selected_binding(&layers);
                        self.note(format!("select dial {dial}"));
                    }
                }
            }
            21 => {
                let section = 1 + self.rng.below(2) as u8;
                if ui
                    .select_control(ControlKind::Touch, Some(section), true)
                    .is_ok()
                {
                    ui.load_selected_binding(&layers);
                    self.note(format!("select section {section}"));
                }
            }
            22 => {
                // The touch page and section buttons show while the strip is selected.
                let section = 1 + self.rng.below(4) as u8;
                if ui
                    .select_control(ControlKind::Touch, Some(section), true)
                    .is_ok()
                {
                    ui.load_selected_binding(&layers);
                }
                let caption = [
                    "New touchscreen page",
                    "Delete touchscreen page",
                    "Merge with next",
                    "Split",
                    "New touchscreen page",
                ][self.rng.below(5) as usize];
                self.open_step("How it looks");
                if let Some(button) = self.rig.find_button(caption) {
                    if button.is_sensitive() && button.is_mapped() {
                        button.emit_clicked();
                        self.accept_dialogs();
                        self.note(caption);
                    }
                }
            }
            23 => {
                let action = if self.rng.one_in(2) {
                    TouchscreenAction::NextPage
                } else {
                    TouchscreenAction::PreviousPage
                };
                runtime.execute(
                    "touch".into(),
                    Action::Feature(FeatureAction::Touchscreen(action)),
                );
                self.note("touch page");
            }
            24 => {
                let store = layers.borrow().clone();
                runtime.save_profile(store);
                self.note("save profile");
            }
            25 => {
                // The disk refuses while the edit is made, not only while it is written.
                let op = [2, 3, 6, 12, 16, 22, 26, 26, 27, 28, 29, 31][self.rng.below(12) as usize];
                let fault = [Fault::ReadOnly, Fault::Unreadable, Fault::DiskFull]
                    [self.rng.below(3) as usize];
                let roots = self.roots.clone();
                let _fault = Faulted::new(fault, &roots);
                self.note(format!("with a disk that refuses ({fault:?}):"));
                self.act(op);
            }
            26 => {
                let _fault = self.artwork_fault();
                if ui.control_kind() == ControlKind::Button {
                    let text = ["", "a", "b", "ab", "long label"][self.rng.below(5) as usize];
                    self.text_field().buffer().set_text(text);
                    self.note(format!("button text {text:?}"));
                    if self.rng.one_in(3) {
                        ui.autosave.flush();
                        self.note("enter");
                    } else {
                        self.pause_perhaps();
                    }
                }
            }
            27 => {
                let _fault = self.artwork_fault();
                if ui.control_kind() == ControlKind::Button {
                    let class = ["text-options-position", "text-options-alignment"]
                        [self.rng.below(2) as usize];
                    let choice = self.rng.below(3) as usize;
                    self.text_option(class, choice);
                    self.note(format!("{class} {choice}"));
                }
            }
            28 => {
                let _fault = self.artwork_fault();
                if matches!(
                    ui.control_kind(),
                    ControlKind::Button | ControlKind::Touch | ControlKind::Background
                ) {
                    let picture = self.pictures[self.rng.below(3) as usize].clone();
                    let artwork = self.rig.artwork();
                    let owner = artwork.capture_owner();
                    let result = artwork.import(&owner, &picture);
                    self.note(format!("picture: {result:?}"));
                }
            }
            29 => {
                let _fault = self.artwork_fault();
                if matches!(
                    ui.control_kind(),
                    ControlKind::Button | ControlKind::Touch | ControlKind::Background
                ) {
                    let window = self
                        .rig
                        .widgets
                        .root
                        .root()
                        .and_downcast::<ApplicationWindow>()
                        .unwrap();
                    clear_artwork_image(&window, &self.rig.artwork());
                    self.accept_dialogs();
                    self.note("clear picture");
                }
            }
            30 => {
                // The page's wide picture: the strip's, or the keypad background.
                let (kind, number) = if self.model.has_strip() {
                    (ControlKind::Touch, 0)
                } else {
                    (ControlKind::Background, 1)
                };
                if ui.select_control(kind, Some(number), true).is_ok() {
                    ui.load_selected_binding(&layers);
                    self.note(format!("select {kind:?}"));
                }
            }
            31 => {
                let caption = ["New page", "Delete page"][self.rng.below(2) as usize];
                if let Some(button) = self.rig.find_button(caption) {
                    if button.is_sensitive() {
                        button.emit_clicked();
                        let name = format!("P{}", self.log.len());
                        for window in gtk::Window::toplevels().snapshot() {
                            if let Ok(dialog) = window.downcast::<gtk::Dialog>() {
                                for entry in descendants_of::<Entry>(dialog.upcast_ref()) {
                                    entry.set_text(&name);
                                }
                            }
                        }
                        self.accept_dialogs();
                        self.note(caption);
                    }
                }
            }
            _ => unreachable!(),
        }
        self.pull();
    }

    /// The next thing to do: touch pages and merged sections take several tries to come about,
    /// so they weigh more, as do texts, pictures and Undo, which share one history.
    fn any_op(&mut self) -> u64 {
        match self.rng.below(48) {
            32..=35 => 22,
            36..=38 => 26,
            39..=40 => 28,
            41..=43 => 12,
            44..=45 => 10,
            46..=47 => 9,
            op => op,
        }
    }

    /// One time in five, a disk that refuses while the artwork is written.
    fn artwork_fault(&mut self) -> Option<Faulted> {
        let fault = self
            .rng
            .one_in(5)
            .then(|| [Fault::ReadOnly, Fault::DiskFull][self.rng.below(2) as usize]);
        fault.map(|fault| {
            self.note(format!("with an artwork disk that refuses ({fault:?}):"));
            Faulted::new(fault, &self.roots)
        })
    }

    /// Open the step panel's step `title`, where its controls are.
    fn open_step(&self, title: &str) {
        let root = self.rig.widgets.root.clone().upcast::<gtk::Widget>();
        let named = |widget: &gtk::Widget| {
            descendants_of::<Label>(widget)
                .iter()
                .any(|label| label.text() == title)
        };
        let step = descendants_of::<gtk::Widget>(&root)
            .into_iter()
            .find(|step| step.has_css_class("step") && named(step));
        let header = step
            .filter(|step| !step.has_css_class("step-open"))
            .and_then(|step| {
                descendants_of::<Button>(&step)
                    .into_iter()
                    .find(|button| button.has_css_class("step-header"))
            });
        if let Some(header) = header {
            header.emit_clicked();
        }
    }

    fn text_field(&self) -> TextView {
        descendants_of::<TextView>(self.rig.widgets._text_editor.root.upcast_ref()).remove(0)
    }

    /// Choose one of the three settings of the text option `class`.
    fn text_option(&self, class: &str, choice: usize) {
        let editor = &self.rig.widgets._text_editor;
        let found = descendants_of::<gtk::Widget>(editor.root.upcast_ref())
            .into_iter()
            .find(|widget| widget.has_css_class(class));
        let Some(group) = found else {
            return;
        };
        let toggles = descendants_of::<gtk::ToggleButton>(&group);
        if let Some(toggle) = toggles.get(choice) {
            if toggle.is_sensitive() {
                toggle.set_active(true);
            }
        }
    }

    fn step(&mut self) {
        self.pull();
        match self.stuck.take() {
            Some((fault, left)) if left > 1 => self.stuck = Some((fault, left - 1)),
            Some(_) => self.note("the artwork disk works again"),
            None if self.rng.one_in(30) => {
                let fault = Faulted::new(Fault::Artwork, &self.roots);
                self.stuck = Some((fault, 2 + self.rng.below(6)));
                self.note("the artwork disk stops working");
            }
            None => {}
        }
        // Answers arrive between the things the user does.
        if self.rng.below(10) < 4 {
            self.answer(3);
            self.check_step();
            return;
        }
        let op = self.any_op();
        // While a swap, an export or an import runs, only the device can still do something.
        if self.busy() && !matches!(op, 11 | 23) {
            self.answer(3);
            return;
        }
        self.act(op);
        self.check_step();
    }

    /// The queue drains and the window stays open.
    fn finish_open(&mut self) {
        self.rig.ui().autosave.flush();
        self.note("end: flush, then drain");
        self.drain(4);
        self.check_agreement("drained");
        // What the history offers is taken back, one step after the other.
        for _ in 0..self.rng.below(5) {
            self.rig.ui().autosave.undo();
            self.note("end: undo");
            self.drain(4);
            self.check_agreement("after an Undo");
        }
        // What is pending is what Test action runs, or nothing is.
        self.test_action();
        self.streak = None;
        self.drain(u64::MAX);
        self.check_agreement("after Test action");
    }

    /// The disk, the window and the message agree.
    fn check_agreement(&mut self, when: &str) {
        self.check_step();
        let memory = self.rig.layers.borrow().clone();
        let pages = self.message_allows_pages_to_differ();
        self.check_disk(&memory, when, pages);
        let art = self.art();
        self.check_artwork(&art, when);
        self.check_form(when);
    }

    /// The window closes: what is queued reaches the worker, nothing is answered.
    fn finish_closing(&mut self) {
        // Often the window is closed with writes still on their way: a few more things are done,
        // half of them edits and key swaps, and some writes are answered, likely with a failure.
        for _ in 0..self.rng.below(5) {
            if !self.busy() {
                let op = if self.rng.one_in(2) {
                    [2, 3, 4, 6, 8, 26][self.rng.below(6) as usize]
                } else {
                    self.any_op()
                };
                self.act(op);
            }
            if self.rng.one_in(4) {
                self.answer(2);
            }
        }
        if self.rng.one_in(2) {
            self.answer(2);
        }
        // The window's close request, then the application shutting down.
        let runtime = self.rig.runtime().clone();
        runtime.flush_autosave();
        runtime.close_session();
        self.pull();
        self.check_step();
        let mut expected = self.rig.layers.borrow().clone();
        let mut art = self.art();
        let may_differ = self.message_allows_pages_to_differ();
        let swaps: Vec<(String, u8, u8)> = self
            .queue
            .iter()
            .filter_map(|command| match command {
                LayerCommand::SwapKeys {
                    layer,
                    first,
                    second,
                    ..
                } => Some((layer.clone(), *first, *second)),
                _ => None,
            })
            .collect();
        let kinds: Vec<_> = self.queue.iter().map(kind).collect();
        // Which swaps reached the disk: a fault that spares the bindings spares the artwork.
        let mut swapped = Vec::new();
        let written = if self.rng.one_in(2) {
            // Told to stop with everything still queued.
            let fault = self.rng.one_in(4).then(|| Fault::any(&mut self.rng));
            self.note(format!("close, stopping: {kinds:?} fault={fault:?}"));
            let queue = std::mem::take(&mut self.queue);
            let _fault = fault.map(|fault| Faulted::new(fault, &self.roots));
            close_worker(queue);
            let written = fault.is_none_or(Fault::writes_bindings);
            if written {
                swapped = swaps.clone();
            }
            written
        } else {
            // The worker gets through what was queued before it hears it must stop.
            self.note(format!("close, working: {kinds:?}"));
            let mut written = true;
            while let Some(command) = self.queue.pop_front() {
                // Exports and imports still waiting when it stops are not run.
                if matches!(kind(&command), "export" | "import") {
                    continue;
                }
                let fault = self.rng.one_in(4).then(|| Fault::any(&mut self.rng));
                self.note(format!("close write {} fault={fault:?}", kind(&command)));
                let _fault = fault.map(|fault| Faulted::new(fault, &self.roots));
                written = fault.is_none_or(Fault::writes_bindings);
                for answer in self.worker.run(command) {
                    if let MonitorEvent::KeySwapResult {
                        layer,
                        first,
                        second,
                        result,
                        ..
                    } = &answer
                    {
                        self.note(format!("  swap answered {result:?}"));
                        if result.is_ok() {
                            swapped.push((layer.clone(), *first, *second));
                        }
                    }
                }
            }
            written
        };
        for (page, first, second) in &swapped {
            swap_art(&mut art, page, *first, *second);
            expected.swap_keys(page, *first, *second).unwrap();
        }
        self.check_artwork(&art, "closed");
        if !written {
            // The disk refused the last word: nobody is left to tell.
            if let Err(error) = LayerStore::open_at(self.rig.root()) {
                self.failures
                    .push(format!("closed: the disk cannot be read: {error}"));
            }
            return;
        }
        self.check_disk(&expected, "closed", may_differ);
    }
}

/// Run `check` over a window of `model` with the stores of `seed`: a Stream Deck + or a Classic.
fn with_probe(model: &'static DeviceModel, seed: u64, check: impl FnOnce(&mut Probe<'_>)) {
    let run = |widgets: &MonitorWidgets,
               layers: &Rc<RefCell<LayerStore>>,
               requests: &mpsc::Receiver<LayerCommand>,
               check: Box<dyn FnOnce(&mut Probe<'_>) + '_>| {
        let rig = Rig::new(widgets, layers, requests);
        rig.ui().autosave.set_pause(Duration::from_millis(1));
        {
            let mut store = layers.borrow_mut();
            let binding = PluginBinding::new("demo", "send", Default::default());
            store
                .bind(
                    "Base",
                    Trigger::KeyPress(5),
                    Action::Feature(FeatureAction::Plugin(binding)),
                )
                .unwrap();
            store.persist().unwrap();
        }
        let root = rig.root();
        // The app keeps one data folder for the bindings and the artwork of a model.
        let store = ArtworkStore::open_at_for_layer_model(&root, Some("Base"), model).unwrap();
        *rig.artwork().store.borrow_mut() = Some(store);
        rig.artwork().refresh(true);
        // Every other sequence starts with touch pages, as a device with a strip has them.
        if seed % 2 == 1 && model.has_strip() {
            let organization = rig.runtime().organization_snapshot();
            let artwork = rig.artwork();
            let mut images = artwork.store.borrow_mut();
            let mut store = layers.borrow_mut();
            store
                .initialize_touchscreens(&organization, images.as_mut().unwrap())
                .unwrap();
            store.persist().unwrap();
        }
        rig.ui().load_selected_binding(layers);
        rig.widgets._text_editor.load_context(true);
        rig.runtime().refresh_indicator();
        let scratch = root.with_file_name(format!("probe-scratch-{}-{seed}", std::process::id()));
        std::fs::create_dir_all(&scratch).unwrap();
        let pictures: Vec<PathBuf> = [0xff00_00ffu32, 0x00ff_00ff, 0x0000_ffff]
            .iter()
            .enumerate()
            .map(|(index, color)| {
                let path = scratch.join(format!("picture-{index}.png"));
                let image =
                    gtk::gdk_pixbuf::Pixbuf::new(gtk::gdk_pixbuf::Colorspace::Rgb, false, 8, 8, 8)
                        .unwrap();
                image.fill(*color);
                image.savev(&path, "png", &[]).unwrap();
                path
            })
            .collect();
        let mut probe = Probe {
            rig,
            worker: Worker::start(),
            rng: Rng::new(seed),
            queue: VecDeque::new(),
            executed: Vec::new(),
            log: Vec::new(),
            failures: Vec::new(),
            untracked_failed: false,
            told_behind: false,
            merge_failed: false,
            streak: None,
            stuck: None,
            bundles: Vec::new(),
            link: None,
            scratch: scratch.clone(),
            roots: vec![root.clone()],
            model,
            pages: BTreeSet::from(["Base".to_owned()]),
            pictures,
        };
        check(&mut probe);
        // An import run while the folder refused writes moves it aside with its mode.
        writable(root.parent().unwrap());
        drop(probe);
        let _ = std::fs::remove_dir_all(scratch);
    };
    if model == &PLUS {
        catalog_fixture("autosave-probe", |widgets, layers, requests| {
            run(widgets, layers, requests, Box::new(check));
        });
    } else {
        let fixture = model_fixture("autosave-probe", model, |store, _| {
            store
                .bind(
                    "Base",
                    Trigger::KeyPress(2),
                    Action::Command("original".into()),
                )
                .unwrap();
            store.persist().unwrap();
        });
        let Some(mut fixture) = fixture else { return };
        let requests = fixture.requests.take().unwrap();
        run(
            &fixture.widgets,
            &fixture.layers,
            &requests,
            Box::new(check),
        );
    }
}

/// The model `seed` runs on: one in five is a Classic.
fn model_of(seed: u64) -> &'static DeviceModel {
    if seed % 5 == 4 {
        &CLASSIC
    } else {
        &PLUS
    }
}

/// The failures of a sequence in words, with its steps when `verbose`.
fn report_of(probe: &Probe<'_>, verbose: bool) -> Option<String> {
    if std::env::var_os("SDECK_PROBE_TALLY").is_some() {
        for line in &probe.log {
            println!("TALLY {line}");
        }
    }
    (!probe.failures.is_empty()).then(|| {
        let log = if verbose {
            format!("\n  -- {}", probe.log.join("\n  -- "))
        } else {
            String::new()
        };
        format!("{}{log}", probe.failures.join("\n"))
    })
}

/// Run the sequence of `seed`; what broke the invariant, if anything did.
fn sequence(seed: u64, verbose: bool) -> Option<String> {
    let mut report = None;
    with_probe(model_of(seed), seed, |probe| {
        for _ in 0..STEPS {
            probe.step();
        }
        probe.stuck = None;
        if probe.rng.one_in(2) {
            probe.finish_closing();
        } else {
            probe.finish_open();
        }
        report = report_of(probe, verbose);
    });
    report
}

// --- One history over bindings, texts and pictures -------------------------------------------

impl Probe<'_> {
    /// Everything a step of the history can change.
    fn state(&self) -> String {
        let layers = self.rig.layers.borrow();
        let bindings: Vec<_> = (1..=3)
            .flat_map(|key| [Trigger::KeyPress(key), Trigger::KeyHold(key)])
            .map(|trigger| {
                (
                    layers.binding("Base", &trigger),
                    layers.page_return("Base", &trigger),
                )
            })
            .collect();
        format!("{bindings:?} {:?}", self.art())
    }

    /// Let every write answer and every failed edit save again.
    fn settle(&mut self) {
        self.streak = None;
        self.drain(u64::MAX);
        self.rig.ui().autosave.flush();
        self.drain(u64::MAX);
    }

    /// One complete change of one thing, as a user makes it.
    fn change_one_thing(&mut self) {
        let ui = self.rig.ui().clone();
        let layers = self.rig.layers.clone();
        let button = ui.control_kind() == ControlKind::Button;
        match self.rng.below(12) {
            0 => {
                let key = 1 + self.rng.below(3) as u8;
                self.rig.select_key(key);
                self.note(format!("select key {key}"));
            }
            1 if button => {
                let index = [0, 1, 4][self.rng.below(3) as usize];
                ui.action_picker.set_selected(index);
                self.note(format!("choose {index}"));
            }
            2 if button && matches!(ui.action_picker.selected(), 1 | 4) => {
                let text = format!("t{}", self.rng.below(4));
                ui.text_entry.set_text(&text);
                ui.autosave.flush();
                self.note(format!("type {text}"));
            }
            3 | 4 if button => {
                let text = ["", "a", "b", "ab"][self.rng.below(4) as usize];
                self.text_field().buffer().set_text(text);
                ui.autosave.flush();
                self.note(format!("button text {text:?}"));
            }
            5 if button => {
                let choice = self.rng.below(3) as usize;
                self.text_option("text-options-position", choice);
                self.note(format!("position {choice}"));
            }
            6 | 7 if button || ui.control_kind() == ControlKind::Background => {
                let picture = self.pictures[self.rng.below(3) as usize].clone();
                let artwork = self.rig.artwork();
                let owner = artwork.capture_owner();
                let result = artwork.import(&owner, &picture);
                self.note(format!("picture: {result:?}"));
            }
            8 => {
                let window = self
                    .rig
                    .widgets
                    .root
                    .root()
                    .and_downcast::<ApplicationWindow>()
                    .unwrap();
                if button || ui.control_kind() == ControlKind::Background {
                    clear_artwork_image(&window, &self.rig.artwork());
                    self.accept_dialogs();
                    self.note("clear picture");
                }
            }
            9 => {
                let remove = self.rig.button("Remove");
                if remove.is_sensitive() {
                    remove.emit_clicked();
                    self.note("remove");
                }
            }
            10 if !self.model.has_strip() => {
                if ui
                    .select_control(ControlKind::Background, Some(1), true)
                    .is_ok()
                {
                    ui.load_selected_binding(&layers);
                    self.note("select background");
                }
            }
            _ => {
                if button {
                    ui.hold_toggle.set_active(!ui.hold_toggle.is_active());
                    self.note("hold");
                }
            }
        }
    }

    /// Make changes, some with a disk that refuses them at first, then take every step back:
    /// each Undo returns to the state before its step.
    fn walk_back(&mut self) {
        self.rig.select_key(1);
        self.settle();
        // The state after each step, oldest first; the first is where the history starts.
        let mut states = vec![self.state()];
        for _ in 0..24 {
            let fault = self.rng.one_in(4).then(|| Fault::any(&mut self.rng));
            {
                let _fault = fault.map(|fault| Faulted::new(fault, &self.roots.clone()));
                if let Some(fault) = fault {
                    self.note(format!("with {fault:?}:"));
                }
                self.change_one_thing();
                self.pull();
                while !self.queue.is_empty() {
                    self.answer(u64::MAX);
                }
            }
            self.settle();
            let now = self.state();
            let steps = self.rig.ui().autosave.history_len();
            if steps == states.len() {
                states.push(now);
            } else if steps + 1 != states.len() || states.last() != Some(&now) {
                self.failures.push(format!(
                    "{steps} steps after {} states; before {:?}\n  now {now}",
                    states.len(),
                    states.last()
                ));
                return;
            }
            self.check_agreement("after a change");
            if !self.failures.is_empty() {
                return;
            }
        }
        while states.len() > 1 {
            // The disk sometimes refuses the Undo: the step stays, to be taken back again.
            let fault = self.rng.one_in(4).then(|| Fault::any(&mut self.rng));
            {
                let _fault = fault.map(|fault| Faulted::new(fault, &self.roots.clone()));
                self.rig.ui().autosave.undo();
                self.note(format!("undo, fault={fault:?}"));
                self.pull();
                while !self.queue.is_empty() {
                    self.answer(u64::MAX);
                }
            }
            self.settle();
            let now = self.state();
            let steps = self.rig.ui().autosave.history_len();
            if steps + 2 == states.len() {
                states.pop();
            }
            if steps + 1 != states.len() || states.last() != Some(&now) {
                self.failures.push(format!(
                    "Undo left {steps} steps of {}; line={:?}\n  expected {:?}\n  now {now}",
                    states.len() - 1,
                    self.rig.line(),
                    states.last()
                ));
                return;
            }
            self.check_agreement("after an Undo");
            if !self.failures.is_empty() {
                return;
            }
        }
    }
}

/// [`Probe::walk_back`] for `seed`; what broke it, if anything did.
fn ordered(seed: u64, verbose: bool) -> Option<String> {
    let mut report = None;
    with_probe(model_of(seed), seed, |probe| {
        probe.walk_back();
        report = report_of(probe, verbose);
    });
    report
}

fn number(name: &str) -> Option<u64> {
    std::env::var(name).ok()?.parse().ok()
}

/// Run `one` over the fixed seeds, or the range the environment asks for.
fn over_seeds(one: fn(u64, bool) -> Option<String>) {
    if !permissions_apply() {
        eprintln!("Skipped: file permissions do not bind this user, so no write can fail.");
        return;
    }
    let seeds: Vec<u64> = match number("SDECK_PROBE_COUNT") {
        Some(count) => {
            let from = number("SDECK_PROBE_FROM").unwrap_or(0);
            (from..from + count).collect()
        }
        None => SEEDS.to_vec(),
    };
    let verbose = std::env::var_os("SDECK_PROBE_LOG").is_some();
    let mut failed = Vec::new();
    for (done, &seed) in seeds.iter().enumerate() {
        match catch_unwind(AssertUnwindSafe(|| one(seed, verbose))) {
            Ok(None) => {}
            Ok(Some(report)) => {
                println!("MISMATCH seed {seed} {report}");
                failed.push(seed);
            }
            Err(_) => {
                println!("PANIC seed {seed}");
                failed.push(seed);
            }
        }
        if (done + 1) % 25 == 0 {
            println!("probe: {} seeds done, {} failed", done + 1, failed.len());
        }
    }
    assert!(
        failed.is_empty(),
        "seeds that broke the invariant: {failed:?}"
    );
}

#[test]
fn random_sequences_leave_memory_disk_and_message_agreeing() {
    run_gtk_test(|| over_seeds(sequence));
}

#[test]
fn undo_walks_the_shared_history_back_in_order() {
    run_gtk_test(|| over_seeds(ordered));
}
