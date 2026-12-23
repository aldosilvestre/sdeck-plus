//! A random-sequence probe of autosave (odd/tasks/guided-workspace.md T3, T7, S4, S5, S8):
//! edits of bindings on every event of keys, dials, sections, the strip, touch buttons and the
//! window, button text, key pictures and the strip or keypad background, live information and
//! the weather location, removals, folder links, dial presets, library assignments, plugin
//! removal, key swaps, pages added and deleted, new profiles, exports (edits go on while one is
//! queued), imports, navigation, Undo, Test action, writes that fail and the window closing,
//! through the real window and the real layer worker. The seeds go round every model, the
//! Virtual Deck included.
//!
//! The invariant: once the queue drains, or the window closed with the worker drained, what the
//! app shows (its stores, profiles and folders, the form, the message) and what the disk holds
//! agree for every control, its text and its picture. After every step the history is in the
//! order the edits were made, no picture a control names is missing, and what the disk holds
//! exports and imports again as it is. A sequence that ends with the window open is opened again
//! by the app over a copy of its folder: it shows what the first window showed.
//!
//! [`undo_walks_the_shared_history_back_in_order`] checks the one history of the three kinds:
//! every edit that changes something is one step, and Undo returns through the same states in
//! reverse.
//!
//! [`what_the_window_shows_survives_model_switches_closing_and_reopening`] does the same in the
//! running app, with several models taking turns: closing asks only where something would be
//! lost, never on a working disk, and the app opened again shows what it showed.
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
use super::model_session_tests::{start, wait_until, Harness};
use super::preview_model_tests::{descendants_of, model_fixture_at};
use super::tree_support;
use super::*;
use feature_runtime::FeatureRuntime;
use sdeck_plus::{
    binding_editor::control_triggers,
    button_text::ButtonText,
    device_model::{DeviceModel, CLASSIC, MINI, NEO, PLUS, PLUS_XL, VIRTUAL_CLASSIC, XL},
    features::{FeatureAction, TouchscreenAction},
    info::InfoSource,
    layers::DisplayBinding,
    organization::Organization,
    plugins::PluginBinding,
};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    os::unix::fs::PermissionsExt,
    panic::{catch_unwind, AssertUnwindSafe},
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

/// The seeds of the normal run of the two sequence probes, which between them go round every
/// model. A rule broken on purpose is caught by one of them; `SDECK_PROBE_COUNT` runs more.
const SEEDS: [u64; 24] = [
    0, 1, 2, 3, 4, 5, 6, 7, 9, 18, 19, 24, 25, 27, 34, 35, 54, 59, 77, 106, 129, 135, 147, 200,
];
/// The running app takes several seconds a sequence: fewer of them.
const SESSION_SEEDS: [u64; 6] = [0, 1, 2, 3, 4, 5];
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

// --- Exports, imports and reopening ----------------------------------------------------------

/// The configuration files of `root`, as bytes, to tell whether any changed.
fn files_of(root: &Path) -> Vec<u8> {
    let mut all = Vec::new();
    for name in [
        "layers.conf",
        "organization.json",
        "artwork.conf",
        "info.json",
        "touchscreen.json",
        "keypad-background.conf",
    ] {
        all.extend_from_slice(name.as_bytes());
        match std::fs::read(root.join(name)) {
            Ok(bytes) => all.extend(bytes),
            Err(_) => all.push(0),
        }
    }
    all
}

/// What the files of `folder` hold, in words.
fn held_in(
    folder: &Path,
    model: &'static DeviceModel,
    pages: &BTreeSet<String>,
) -> Result<(LayerStore, Vec<String>), String> {
    let mut layers = LayerStore::open_at_model(folder, model).map_err(|error| error.to_string())?;
    let organization = Organization::open_at(folder, &layers).map_err(|error| error.to_string())?;
    let mut artwork = ArtworkStore::open_at_for_layer_model(folder, Some(layers.active()), model)
        .map_err(|error| error.to_string())?;
    layers
        .initialize_touchscreens(&organization, &mut artwork)
        .map_err(|error| error.to_string())?;
    let merged: Vec<_> = layers
        .configurations()
        .map(|data| (data.name.clone(), data.merged.clone()))
        .collect();
    let words = vec![
        format!("active {}", layers.active()),
        format!("tree {:?}", organization.tree()),
        format!("artwork {:?}", art_rows(&artwork, pages)),
        format!("merged {merged:?}"),
        format!("location {:?}", sdeck_plus::info::load_location(folder)),
    ];
    Ok((layers, words))
}

/// Export the files of `root` and import the bundle into a fresh folder: both must work, and the
/// copy must hold what `root` holds.
fn round_trip(
    root: &Path,
    scratch: &Path,
    model: &'static DeviceModel,
    pages: &BTreeSet<String>,
) -> Result<(), String> {
    static TRIPS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let number = TRIPS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let bundle = scratch.join(format!("check-{number}.json"));
    let imported = scratch.join(format!("imported-{number}"));
    sdeck_plus::config_bundle::export_for(root, &bundle, model)
        .map_err(|error| format!("export refused: {error}"))?;
    sdeck_plus::config_bundle::import_for(&bundle, &imported, model)
        .map_err(|error| format!("import refused: {error}"))?;
    // Both as the app opens them: a folder a failed write left behind lacks what opening
    // it adds.
    let original = scratch.join(format!("original-{number}"));
    copy_folder(root, &original);
    let (disk, held) = held_in(&original, model, pages)?;
    let (copy, copied) = held_in(&imported, model, pages)?;
    let (controls, mut different) = differences(&disk, &copy);
    different.extend(controls);
    different.extend(
        held.iter()
            .zip(&copied)
            .filter(|(held, copied)| held != copied)
            .map(|(held, copied)| format!("disk {held} | copy {copied}")),
    );
    let _ = std::fs::remove_dir_all(&imported);
    let _ = std::fs::remove_dir_all(&original);
    let _ = std::fs::remove_file(&bundle);
    if different.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "the imported copy differs:\n  {}",
            different.join("\n  ")
        ))
    }
}

/// Copy `from` into `to`, links as links, without the temporary files and what cannot be
/// read or copied.
fn copy_folder(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let (source, target) = (entry.path(), to.join(entry.file_name()));
        if source
            .extension()
            .is_some_and(|extension| extension == "tmp")
        {
            continue;
        }
        let kind = entry.file_type().unwrap();
        if kind.is_symlink() {
            std::os::unix::fs::symlink(std::fs::read_link(&source).unwrap(), target).unwrap();
        } else if kind.is_dir() {
            copy_folder(&source, &target);
        } else {
            std::fs::copy(&source, &target).unwrap();
        }
    }
}

/// Every control of the model shown, by kind and number.
fn controls_shown(model: &DeviceModel) -> Vec<(ControlKind, u8)> {
    let mut controls: Vec<_> = (1..=model.keys())
        .filter(|key| *key <= 6 || *key == model.keys())
        .map(|key| (ControlKind::Button, key))
        .collect();
    controls.extend(model.dial_numbers().map(|n| (ControlKind::Encoder, n)));
    if model.has_touch() {
        controls.push((ControlKind::Touch, 0));
        controls.extend(model.zone_numbers().map(|n| (ControlKind::Touch, n)));
    }
    controls.extend(
        model
            .touch_button_numbers()
            .map(|n| (ControlKind::TouchButton, n)),
    );
    if model.has_info_window() {
        controls.push((ControlKind::Window, 1));
    }
    controls
}

/// What the window shows of the session's configuration, browsing it as a user does: the tree
/// and what every page stores, then every control and event of the first page and the last two,
/// on each touch page, with its pictures and texts.
fn everything_shown(runtime: &FeatureRuntime) -> BTreeMap<String, String> {
    let ui = runtime.binding_ui().clone();
    let layers = runtime.layers().clone();
    let model = layers.borrow().model();
    let mut shown = BTreeMap::new();
    shown.insert(
        "tree".to_owned(),
        format!("{:?}", runtime.organization_snapshot().tree()),
    );
    let touch = |action| {
        runtime.execute(
            "read".into(),
            Action::Feature(FeatureAction::Touchscreen(action)),
        );
    };
    let owner = || {
        let store = layers.borrow();
        store
            .touchscreen_owner(store.active())
            .map(str::to_owned)
            .unwrap_or_default()
    };
    {
        let store = layers.borrow();
        for data in store.configurations() {
            shown.insert(
                format!("stored {}", data.name),
                format!(
                    "{:?} {:?} {:?} {:?}",
                    data.bindings, data.returns, data.displays, data.merged
                ),
            );
        }
    }
    let pages = layers.borrow().names();
    let browsed = pages.len().saturating_sub(2).max(1);
    for (index, page) in pages.iter().cloned().enumerate() {
        runtime.execute("read".into(), Action::SwitchLayer(page.clone()));
        let art = |target| {
            let artwork = runtime.artwork();
            let store = artwork.store.borrow();
            let store = store.as_ref().unwrap();
            let picture = store
                .assigned_path_in_layer(&page, target)
                .map(|path| path.file_name().unwrap().to_string_lossy().into_owned());
            format!(
                "{picture:?} {:?}",
                store.button_text_in_layer(&page, target)
            )
        };
        for target in ArtworkTarget::all_for(model) {
            shown.insert(format!("{page} {target:?}"), art(target));
        }
        if index > 0 && index < browsed {
            continue;
        }
        let chosen = owner();
        // To the first touch page, then through them all, and back to the one in view.
        for _ in 0..12 {
            touch(TouchscreenAction::PreviousPage);
        }
        loop {
            let on = owner();
            for (control, number) in controls_shown(model) {
                ui.select_control(control, Some(number), true).unwrap();
                let events: Vec<(&str, bool)> = if control == ControlKind::Button {
                    vec![("Press", false), ("Press", true)]
                } else {
                    events_for_control(control)
                        .into_iter()
                        .filter(|event| control_has_event(control, number, *event))
                        .map(|event| (event_label(event), false))
                        .collect()
                };
                for (event, hold) in events {
                    ui.hold_toggle.set_active(hold);
                    let index = (0..ui.event_model.n_items())
                        .find(|i| ui.event_model.string(*i).is_some_and(|name| name == event));
                    if let Some(index) = index {
                        ui.event_picker.set_selected(index);
                    }
                    ui.load_selected_binding(&layers);
                    let action = ui
                        .binding_from_widgets(&layers)
                        .map(|(_, trigger, action)| (trigger, action));
                    let info = ui.info_from_widgets();
                    let location =
                        matches!(info, Ok(Some(DisplayBinding::Source(InfoSource::Weather))))
                            .then(|| ui.info_location.text());
                    shown.insert(
                        format!("{page} {on} {control:?} {number} {event} hold={hold}"),
                        format!(
                            "{action:?} {:?} {info:?} {location:?}",
                            ui.page_return_from_widgets()
                        ),
                    );
                }
            }
            touch(TouchscreenAction::NextPage);
            if owner() == on {
                break;
            }
        }
        for _ in 0..12 {
            if owner() == chosen {
                break;
            }
            touch(TouchscreenAction::PreviousPage);
        }
    }
    runtime.execute("read".into(), Action::SwitchLayer("Base".into()));
    shown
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

/// Three small pictures of different colours in `folder`.
fn test_pictures(folder: &Path) -> Vec<PathBuf> {
    [0xff00_00ffu32, 0x00ff_00ff, 0x0000_ffff]
        .iter()
        .enumerate()
        .map(|(index, color)| {
            let path = folder.join(format!("picture-{index}.png"));
            let image =
                gtk::gdk_pixbuf::Pixbuf::new(gtk::gdk_pixbuf::Colorspace::Rgb, false, 8, 8, 8)
                    .unwrap();
            image.fill(*color);
            image.savev(&path, "png", &[]).unwrap();
            path
        })
        .collect()
}

/// Whether the control shown takes a picture.
fn takes_picture(control: ControlKind) -> bool {
    matches!(
        control,
        ControlKind::Button | ControlKind::Touch | ControlKind::Background | ControlKind::Window
    )
}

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

/// What `store` holds of one control, in words.
fn shown_rows(store: &LayerStore, at: &sdeck_plus::layers::ControlSnapshot) -> String {
    let triggers =
        control_triggers(store, at.layer(), at.control(), at.number()).unwrap_or_default();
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
    /// The files as they were when they last exported and imported whole.
    bundled: Vec<u8>,
    /// A write made while closing was refused: the profile file may lack what it held.
    profiles_unwritten: bool,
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

    /// What the disk holds exports and imports again, and the copy holds the same.
    fn check_bundle(&mut self) {
        let root = self.rig.root();
        let stamp = files_of(&root);
        if stamp == self.bundled {
            return;
        }
        match round_trip(&root, &self.scratch, self.model, &self.pages) {
            Ok(()) => self.bundled = stamp,
            Err(error) => self
                .failures
                .push(format!("after {:?}: {error}", self.log.last())),
        }
    }

    /// What holds after every step, whatever is still on its way.
    fn check_step(&mut self) {
        self.hear();
        self.check_bundle();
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

    /// A key swap or an import is on its way: the window takes no input. While an export is
    /// queued editing goes on.
    fn busy(&self) -> bool {
        self.queue
            .iter()
            .any(|command| matches!(kind(command), "swap" | "import"))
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
        // On a working disk an export is written, and what was exported imports.
        for event in answers.iter().filter(|_| fault.is_none()) {
            let refused = match event {
                MonitorEvent::ConfigurationExportResult { result, .. } => result.clone().err(),
                MonitorEvent::ConfigurationImportResult { result, .. } => result.clone().err(),
                _ => None,
            };
            if let Some(error) = refused {
                if self.stuck.is_none() {
                    self.failures.push(format!("a {what} was refused: {error}"));
                }
            }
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
        let shown = self.rig.runtime().organization_snapshot();
        match Organization::open_at(disk.root(), &disk) {
            // The last write was refused with nobody left to tell.
            _ if self.profiles_unwritten => {}
            Ok(held) if held.holds_the_same(&shown) => {}
            held => pages.push(format!(
                "profiles and folders: app {:?} | disk {:?}",
                shown.tree(),
                held.map(|held| held.tree())
            )),
        }
        // A session starts on Base whatever the file says is in view.
        if self.untracked_failed {
            pages.retain(|line| !line.starts_with("page in view"));
        }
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
        let weather = DisplayBinding::Source(InfoSource::Weather);
        if info.as_ref() == Some(&weather) {
            let typed = ui.info_location.text().trim().to_owned();
            let saved = sdeck_plus::info::load_location(layers.borrow().root()).unwrap_or_default();
            // A location not set yet stays to be typed in its empty field.
            if typed != saved {
                self.failures.push(format!(
                    "{when}: the form of {layer} {trigger:?} shows the location {typed:?}, \
                     stored {saved:?}; line={:?}",
                    self.rig.line()
                ));
                return;
            }
        }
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
                if self.link.is_none() && self.folder_can_be_made() {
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
                let op = [2, 3, 6, 12, 15, 16, 22, 26, 26, 27, 28, 29, 31, 32, 34]
                    [self.rng.below(15) as usize];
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
                if takes_picture(ui.control_kind()) {
                    let picture = self.pictures[self.rng.below(3) as usize].clone();
                    let artwork = self.rig.artwork();
                    let owner = artwork.capture_owner();
                    let result = artwork.import(&owner, &picture);
                    self.note(format!("picture: {result:?}"));
                }
            }
            29 => {
                let _fault = self.artwork_fault();
                if takes_picture(ui.control_kind()) {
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
                // The page's wide picture: the strip's, the keypad background or the window's.
                let (kind, number) = if self.model.has_strip() {
                    (ControlKind::Touch, 0)
                } else if self.model.has_keypad_background() {
                    (ControlKind::Background, 1)
                } else {
                    (ControlKind::Window, 1)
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
            32 => {
                // Another event of the dial, section or strip shown; a section offers two of
                // them, whatever is asked.
                if matches!(ui.control_kind(), ControlKind::Encoder | ControlKind::Touch) {
                    let index = self.rng.below(u64::from(ui.event_model.n_items())) as u32;
                    ui.event_picker.set_selected(index);
                    self.note(format!(
                        "event {index} -> {:?}",
                        ui.event_model.string(ui.event_picker.selected())
                    ));
                }
            }
            33 => {
                if ui.select_control(ControlKind::Touch, Some(0), true).is_ok() {
                    ui.load_selected_binding(&layers);
                    self.note("select strip");
                }
            }
            34 => self.new_profile(),
            35 => {
                let (kind, number) = if self.model.touch_buttons > 0 {
                    if self.rng.one_in(3) {
                        (ControlKind::Window, 1)
                    } else {
                        let count = u64::from(self.model.touch_buttons);
                        (ControlKind::TouchButton, 1 + self.rng.below(count) as u8)
                    }
                } else if self.model.dials > 0 {
                    let count = u64::from(self.model.dials);
                    (ControlKind::Encoder, 1 + self.rng.below(count) as u8)
                } else {
                    (ControlKind::Button, self.model.keys())
                };
                if ui.select_control(kind, Some(number), true).is_ok() {
                    ui.load_selected_binding(&layers);
                    self.note(format!("select {kind:?} {number}"));
                }
            }
            _ => unreachable!(),
        }
        self.pull();
    }

    /// Whether the tree offers a folder on the page shown, under a name only its row has.
    fn folder_can_be_made(&self) -> bool {
        let runtime = self.rig.runtime();
        let page = runtime
            .organization_snapshot()
            .current(&self.rig.layers.borrow())
            .page_name;
        let rows = tree_support::row_names(runtime);
        if rows.iter().filter(|name| **name == page).count() != 1 {
            return false;
        }
        let menu = tree_support::menu_of(runtime, &page);
        let usable = tree_support::commands(&menu)
            .into_iter()
            .any(|(caption, button)| {
                caption == "New folder on this page\u{2026}" && button.is_sensitive()
            });
        menu.popdown();
        usable
    }

    /// Make a profile from the sidebar's New menu, sometimes with an application that selects
    /// it.
    fn new_profile(&mut self) {
        let runtime = self.rig.runtime().clone();
        let name = format!("Pr{}", self.log.len());
        tree_support::run_new(&runtime, "New profile\u{2026}");
        let popover = runtime.new_profile_form().popover().clone();
        let entries = tree_support::entries(&popover);
        entries[0].set_text(&name);
        if self.rng.one_in(3) {
            entries[1].set_text(&format!("app{}", self.log.len()));
        }
        tree_support::primary(&popover).emit_clicked();
        popover.popdown();
        self.note(format!("new profile {name}"));
    }

    /// The next thing to do: touch pages and merged sections take several tries to come about,
    /// so they weigh more, as do texts, pictures and Undo, which share one history.
    fn any_op(&mut self) -> u64 {
        match self.rng.below(62) {
            32..=35 => 22,
            36..=38 => 26,
            39..=40 => 28,
            41..=43 => 12,
            44..=45 => 10,
            46..=47 => 9,
            48..=52 => 32,
            53..=54 => 33,
            55 => 34,
            56..=57 => 35,
            58..=59 => 20,
            60..=61 => 16,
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
        if self.failures.is_empty() {
            self.reopen();
        }
    }

    /// The app, started over a copy of the folder, shows what this window shows.
    fn reopen(&mut self) {
        // What could not be saved is given up first, as closing would: browsing does it.
        self.stuck = None;
        self.streak = None;
        self.rig.ui().autosave.flush();
        self.drain(u64::MAX);
        let shown = everything_shown(self.rig.runtime());
        self.drain(u64::MAX);
        let root = self.rig.root();
        let model = self.model;
        let copy = root.clone();
        let Some(harness) = start("probe-reopen", move |roots| {
            copy_folder(&copy, &roots.root_for(model));
        }) else {
            return;
        };
        harness.show_model(model);
        let again = everything_shown(&harness.session.runtime());
        for (what, value) in &shown {
            if again.get(what) != Some(value) {
                self.failures.push(format!(
                    "reopened: {what} showed {value}, now {:?}",
                    again.get(what)
                ));
                break;
            }
        }
        if let Some(extra) = again.keys().find(|what| !shown.contains_key(*what)) {
            self.failures
                .push(format!("reopened: {extra} is new: {:?}", again.get(extra)));
        }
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
            self.profiles_unwritten |= fault.is_some();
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
                self.profiles_unwritten |= fault.is_some();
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
            if let Err(error) = LayerStore::open_at_model(self.rig.root(), self.model) {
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
        // Opening a session gives every model its touch pages, as the app does.
        {
            let organization = rig.runtime().organization_snapshot();
            let artwork = rig.artwork();
            let mut images = artwork.store.borrow_mut();
            let mut store = layers.borrow_mut();
            store
                .initialize_touchscreens(&organization, images.as_mut().unwrap())
                .unwrap();
            store.persist().unwrap();
        }
        // Profiles and folders are written to the folder, as the app writes them.
        rig.runtime().load_organization_for_test();
        rig.ui().load_selected_binding(layers);
        rig.widgets._text_editor.load_context(true);
        rig.runtime().refresh_indicator();
        let scratch = root.with_file_name(format!("probe-scratch-{}-{seed}", std::process::id()));
        std::fs::create_dir_all(&scratch).unwrap();
        let pictures = test_pictures(&scratch);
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
            bundled: Vec::new(),
            profiles_unwritten: false,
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
        // The folder is the model's own, as imports are told which model it is by it.
        let folder = PathBuf::from("devices").join(model.id);
        let fixture = model_fixture_at("autosave-probe", model, &folder, |store, _| {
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

/// Every model, the Virtual Deck included.
const MODELS: [&DeviceModel; 7] = [
    &PLUS,
    &PLUS_XL,
    &CLASSIC,
    &XL,
    &MINI,
    &NEO,
    &VIRTUAL_CLASSIC,
];

/// The model `seed` runs on: they take turns.
fn model_of(seed: u64) -> &'static DeviceModel {
    MODELS[(seed % MODELS.len() as u64) as usize]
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
        let bindings: Vec<_> = layers
            .configurations()
            .map(|data| (&data.name, &data.bindings, &data.returns, &data.displays))
            .collect();
        let location = sdeck_plus::info::load_location(layers.root());
        format!("{bindings:?} {location:?} {:?}", self.art())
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
        let kind = ui.control_kind();
        let button = kind == ControlKind::Button;
        let acts = !matches!(kind, ControlKind::Window | ControlKind::Background);
        let weather = InfoSource::ALL
            .iter()
            .position(|source| *source == InfoSource::Weather)
            .unwrap() as u32;
        match self.rng.below(24) {
            0 => {
                let key = 1 + self.rng.below(3) as u8;
                self.rig.select_key(key);
                self.note(format!("select key {key}"));
            }
            12 | 18 | 19 => {
                let (kind, number) = self.other_control();
                if ui.select_control(kind, Some(number), true).is_ok() {
                    ui.load_selected_binding(&layers);
                    self.note(format!("select {kind:?} {number}"));
                }
            }
            13 | 21 if matches!(kind, ControlKind::Encoder | ControlKind::Touch) => {
                let index = self.rng.below(u64::from(ui.event_model.n_items())) as u32;
                ui.event_picker.set_selected(index);
                self.note(format!("event {index}"));
            }
            // Choosing the weather, its place and showing it: one change each time.
            14 | 22 if kind != ControlKind::Background => {
                let city = format!("city{}", self.rng.below(3));
                if !ui.info_toggle.is_active() {
                    ui.info_kind.set_selected(0);
                    ui.info_source.set_selected(weather);
                    ui.info_location.set_text(&city);
                    ui.info_toggle.set_active(true);
                } else if ui.info_source.selected() == weather {
                    ui.info_location.set_text(&city);
                } else {
                    ui.info_source.set_selected(weather);
                }
                ui.autosave.flush();
                self.note(format!("weather {city}"));
            }
            16 if kind != ControlKind::Background => {
                ui.info_toggle.set_active(!ui.info_toggle.is_active());
                ui.autosave.flush();
                self.note("information");
            }
            1 | 20 if acts => {
                let index = [0, 1, 4][self.rng.below(3) as usize];
                ui.action_picker.set_selected(index);
                self.note(format!("choose {index}"));
            }
            2 if acts && matches!(ui.action_picker.selected(), 1 | 4) => {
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
            6 | 7 if takes_picture(kind) => {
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
                if takes_picture(kind) {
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

    /// A control of the model that is not a key, or its last key.
    fn other_control(&mut self) -> (ControlKind, u8) {
        let others: Vec<_> = controls_shown(self.model)
            .into_iter()
            .filter(|(kind, number)| *kind != ControlKind::Button || *number > 3)
            .chain(
                self.model
                    .has_keypad_background()
                    .then_some((ControlKind::Background, 1)),
            )
            .collect();
        others[self.rng.below(others.len() as u64) as usize]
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

/// Run `one` over the seeds `fixed`, or the range the environment asks for.
fn over_seeds(fixed: &[u64], one: fn(u64, bool) -> Option<String>) {
    if !permissions_apply() {
        eprintln!("Skipped: file permissions do not bind this user, so no write can fail.");
        return;
    }
    let seeds: Vec<u64> = match number("SDECK_PROBE_COUNT") {
        Some(count) => {
            let from = number("SDECK_PROBE_FROM").unwrap_or(0);
            (from..from + count).collect()
        }
        None => fixed.to_vec(),
    };
    let verbose = std::env::var_os("SDECK_PROBE_LOG").is_some();
    let mut failed = Vec::new();
    let started = std::time::Instant::now();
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
            println!(
                "probe: {} seeds done, {} failed, {} s",
                done + 1,
                failed.len(),
                started.elapsed().as_secs()
            );
        }
    }
    assert!(
        failed.is_empty(),
        "seeds that broke the invariant: {failed:?}"
    );
}

#[test]
fn random_sequences_leave_memory_disk_and_message_agreeing() {
    run_gtk_test(|| over_seeds(&SEEDS, sequence));
}

#[test]
fn undo_walks_the_shared_history_back_in_order() {
    run_gtk_test(|| over_seeds(&SEEDS, ordered));
}

// --- Models taking turns in the running app, closed and opened again -----------------------

/// A disk that refuses the shown model's writes while this lives.
struct Refused(#[allow(dead_code)] Faulted, Option<(PathBuf, Vec<u8>)>);

impl Refused {
    /// A folder where layers.conf goes, a folder that takes no new files, or artwork that
    /// cannot be written.
    fn new(rng: &mut Rng, root: &Path) -> (Self, &'static str) {
        let layers = root.join("layers.conf");
        match (rng.below(3), std::fs::read(&layers)) {
            (0, Ok(previous)) => {
                // The worker may write between the two steps: then again.
                loop {
                    let _ = std::fs::remove_file(&layers);
                    if std::fs::create_dir(&layers).is_ok() {
                        break;
                    }
                }
                std::fs::write(layers.join("sentinel"), b"keep").unwrap();
                (
                    Self(Faulted(Vec::new()), Some((layers, previous))),
                    "layers",
                )
            }
            (1, _) => (
                Self(Faulted::new(Fault::ReadOnly, &[root.to_path_buf()]), None),
                "read-only",
            ),
            _ => (
                Self(Faulted::new(Fault::Artwork, &[root.to_path_buf()]), None),
                "artwork",
            ),
        }
    }
}

impl Drop for Refused {
    fn drop(&mut self) {
        if let Some((path, previous)) = self.1.take() {
            std::fs::remove_dir_all(&path).unwrap();
            // A write the worker makes right now wins over what was there before.
            let file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path);
            if let Ok(mut file) = file {
                std::io::Write::write_all(&mut file, &previous).unwrap();
            }
        }
    }
}

/// The question the close guard asks, while it is on screen.
fn close_question() -> Option<gtk::Dialog> {
    gtk::Window::list_toplevels()
        .into_iter()
        .filter_map(|window| window.downcast::<gtk::Dialog>().ok())
        .find(|dialog| {
            dialog.is_visible()
                && dialog
                    .title()
                    .is_some_and(|title| title == close_guard::TITLE)
        })
}

/// Run the main loop for `time`, so that what is on its way arrives.
fn pump(time: Duration) {
    let done = Rc::new(Cell::new(false));
    let flag = done.clone();
    glib::timeout_add_local_once(time, move || flag.set(true));
    while !done.get() {
        glib::MainContext::default().iteration(true);
    }
}

struct Sessions {
    /// The app that is up; `None` only while it is opened again.
    harness: Option<Harness>,
    rng: Rng,
    models: Vec<&'static DeviceModel>,
    disk: Option<Refused>,
    scratch: PathBuf,
    pictures: Vec<PathBuf>,
    log: Vec<String>,
    failures: Vec<String>,
}

impl Sessions {
    fn harness(&self) -> &Harness {
        self.harness.as_ref().expect("the app is up")
    }

    fn runtime(&self) -> FeatureRuntime {
        self.harness().session.runtime()
    }

    fn note(&mut self, step: impl Into<String>) {
        self.log.push(step.into());
    }

    fn pick(&mut self, count: usize) -> usize {
        self.rng.below(count as u64) as usize
    }

    /// Wait until every session has heard of its writes.
    fn settle(&self) {
        let session = self.harness().session.clone();
        let models = self.models.clone();
        wait_until("every write answered", move || {
            models.iter().all(|model| {
                session
                    .runtime_of(model)
                    .is_none_or(|runtime| runtime.settled_for_close())
            })
        });
        pump(Duration::from_millis(15));
    }

    fn show(&mut self, model: &'static DeviceModel) {
        self.harness().show_model(model);
        let pause = Duration::from_millis(1);
        self.runtime().binding_ui().autosave.set_pause(pause);
        self.note(format!("show {}", model.id));
    }

    fn select(&self, control: ControlKind, number: u8) -> bool {
        let runtime = self.runtime();
        let ui = runtime.binding_ui();
        if ui.select_control(control, Some(number), true).is_err() {
            return false;
        }
        ui.load_selected_binding(runtime.layers());
        true
    }

    /// Click key `number` on the deck, so the text form follows it.
    fn click_key(&self, number: u8) {
        let preview = self.runtime().preview().expect("the preview");
        if let Some(label) = preview.key_label(usize::from(number) - 1) {
            key_button(&label).emit_clicked();
        }
    }

    fn step(&mut self) {
        let runtime = self.runtime();
        let ui = runtime.binding_ui().clone();
        let layers = runtime.layers().clone();
        let model = runtime.session_model();
        let kind = ui.control_kind();
        match self.rng.below(22) {
            0 | 1 => {
                let index = self.pick(self.models.len());
                let next = self.models[index];
                self.show(next);
            }
            2 => {
                let key = 1 + self.rng.below(3) as u8;
                self.click_key(key);
                self.note(format!("key {key}"));
            }
            3 if kind != ControlKind::Window && kind != ControlKind::Background => {
                let index = [0, 1, 4][self.pick(3)];
                ui.action_picker.set_selected(index);
                self.note(format!("choose {index}"));
            }
            4 if matches!(ui.action_picker.selected(), 1 | 4) => {
                let text = format!("s{}", self.rng.below(5));
                ui.text_entry.set_text(&text);
                self.note(format!("type {text}"));
                if self.rng.one_in(2) {
                    let autosave = ui.autosave.clone();
                    super::autosave_tests::run_until("the pause", move || !autosave.is_waiting());
                }
            }
            5 if kind == ControlKind::Button => {
                ui.hold_toggle.set_active(!ui.hold_toggle.is_active());
                self.note("hold");
            }
            6 => {
                let mut controls = controls_shown(model);
                if model.has_keypad_background() {
                    controls.push((ControlKind::Background, 1));
                }
                let (control, number) = controls[self.pick(controls.len())];
                self.select(control, number);
                self.note(format!("select {control:?} {number}"));
            }
            7 if matches!(kind, ControlKind::Encoder | ControlKind::Touch) => {
                let index = self.rng.below(u64::from(ui.event_model.n_items())) as u32;
                ui.event_picker.set_selected(index);
                self.note(format!("event {index}"));
            }
            8 if kind == ControlKind::Button => {
                let text = ["", "a", "b", "long label"][self.pick(4)];
                if let Some(editor) = runtime.artwork().text_editor.borrow().upgrade() {
                    let field = descendants_of::<TextView>(editor.root.upcast_ref()).remove(0);
                    field.buffer().set_text(text);
                    self.note(format!("button text {text:?}"));
                }
            }
            9 if takes_picture(kind) => {
                let index = self.pick(self.pictures.len());
                let picture = self.pictures[index].clone();
                let artwork = runtime.artwork();
                let owner = artwork.capture_owner();
                let result = artwork.import(&owner, &picture);
                self.note(format!("picture: {result:?}"));
            }
            10 if kind != ControlKind::Background => {
                let city = format!("city{}", self.rng.below(3));
                if self.rng.one_in(2) {
                    let weather = InfoSource::ALL
                        .iter()
                        .position(|source| *source == InfoSource::Weather)
                        .unwrap() as u32;
                    ui.info_kind.set_selected(0);
                    ui.info_source.set_selected(weather);
                    ui.info_location.set_text(&city);
                }
                ui.info_toggle.set_active(!ui.info_toggle.is_active());
                self.note("information");
            }
            11 => {
                let mut buttons = Vec::new();
                super::action_catalog_tests::collect_catalog_buttons(
                    self.harness().window.upcast_ref(),
                    &mut buttons,
                );
                let remove = buttons.into_iter().find(|button| {
                    button.is_mapped()
                        && button.is_sensitive()
                        && button_caption(button).as_deref() == Some("Remove")
                });
                if let Some(remove) = remove {
                    remove.emit_clicked();
                    self.note("remove");
                }
            }
            12 => {
                ui.autosave.undo();
                self.note("undo");
            }
            13 => {
                let name = format!("Pr{}", self.log.len());
                tree_support::run_new(&runtime, "New profile\u{2026}");
                let popover = runtime.new_profile_form().popover().clone();
                tree_support::entries(&popover)[0].set_text(&name);
                tree_support::primary(&popover).emit_clicked();
                popover.popdown();
                self.note(format!("new profile {name}"));
            }
            14 => {
                let pages = layers.borrow().names();
                let page = pages[self.pick(pages.len())].clone();
                runtime.execute("go".into(), Action::SwitchLayer(page.clone()));
                self.note(format!("navigate {page}"));
            }
            15 | 16 => {
                if self.disk.take().is_some() {
                    self.note("the disk works again");
                } else {
                    let (fault, what) = Refused::new(&mut self.rng, layers.borrow().root());
                    self.disk = Some(fault);
                    self.note(format!("the disk of {} refuses: {what}", model.id));
                }
            }
            17 => self.try_closing(),
            18 if self.disk.is_none() => self.export_and_perhaps_import(),
            _ => {}
        }
        pump(Duration::ZERO);
        if self.rng.one_in(3) {
            self.settle();
        }
    }

    /// Close the window; whether it asked. The question is answered with Cancel.
    fn close(&mut self) -> Option<String> {
        self.harness().window.close();
        let session = self.harness().session.clone();
        let models = self.models.clone();
        wait_until("closing to be decided", move || {
            close_question().is_some()
                || models.iter().all(|model| {
                    session
                        .runtime_of(model)
                        .is_none_or(|runtime| runtime.settled_for_close())
                })
        });
        // The guard looks again after a moment of quiet.
        pump(Duration::from_millis(60));
        close_question().map(|question| {
            let words = descendants_of::<Label>(question.upcast_ref())
                .iter()
                .map(|label| label.text().to_string())
                .collect::<Vec<_>>()
                .join(" ");
            question.response(ResponseType::Cancel);
            words
        })
    }

    fn try_closing(&mut self) {
        let healthy = self.disk.is_none();
        if healthy {
            // A write that already failed on the disk as it was is not this close's.
            self.settle();
        }
        let asked = self.close();
        self.note(format!("close -> {asked:?}"));
        if let (true, Some(words)) = (healthy, asked) {
            self.failures
                .push(format!("closing asked on a working disk: {words}"));
        }
    }

    fn export_and_perhaps_import(&mut self) {
        self.settle();
        let runtime = self.runtime();
        let model = runtime.session_model();
        let bundle = self.scratch.join(format!("bundle-{}.json", self.log.len()));
        runtime.export_configuration(bundle.clone());
        let waited = runtime.clone();
        wait_until("the export", move || waited.configuration_idle());
        if !bundle.exists() {
            self.failures
                .push(format!("export refused: {}", runtime.status.text()));
            return;
        }
        self.note("export");
        if self.rng.one_in(2) {
            runtime.import_configuration(bundle);
            let waited = runtime.clone();
            wait_until("the import", move || waited.configuration_idle());
            let status = runtime.status.text();
            if !status.starts_with("Configuration imported.") {
                self.failures
                    .push(format!("import of {} failed: {status}", model.id));
            }
            self.note("import");
        }
    }

    /// Every model's files hold what its session holds.
    fn check_nothing_lost(&mut self, when: &str) {
        for model in self.models.clone() {
            let Some(runtime) = self.harness().session.runtime_of(model) else {
                continue;
            };
            let root = self.harness().root(model);
            let memory = runtime.layers().borrow().clone();
            let held = LayerStore::open_at_model(&root, model);
            let held = match held {
                Ok(held) => held,
                Err(error) => {
                    self.failures
                        .push(format!("{when}: {} cannot be read: {error}", model.id));
                    continue;
                }
            };
            let (mut differ, pages) = differences(&memory, &held);
            differ.extend(
                pages
                    .into_iter()
                    .filter(|line| !line.starts_with("page in view")),
            );
            let shown = runtime.organization_snapshot();
            let stored = Organization::open_at(&root, &held);
            if !stored.is_ok_and(|stored| stored.holds_the_same(&shown)) {
                differ.push("profiles and folders".into());
            }
            let pages: BTreeSet<String> = memory.names().into_iter().collect();
            let artwork = runtime.artwork();
            let window = art_rows(artwork.store.borrow().as_ref().unwrap(), &pages);
            let disk =
                ArtworkStore::open_at_model(&root, model).map(|disk| art_rows(&disk, &pages));
            if disk.ok() != Some(window) {
                differ.push("artwork".into());
            }
            if !differ.is_empty() {
                self.failures.push(format!(
                    "{when}: {} closed without asking, yet the files lack: {differ:?}",
                    model.id
                ));
            }
        }
    }

    /// Close, sometimes right after an edit a disk refuses, then open the app again: it shows
    /// what it showed.
    fn close_and_open_again(&mut self) {
        self.disk = None;
        self.settle();
        let refusing = self.rng.one_in(2);
        if refusing {
            let runtime = self.runtime();
            let (fault, what) = Refused::new(&mut self.rng, runtime.layers().borrow().root());
            self.disk = Some(fault);
            self.note(format!("end: the disk refuses: {what}"));
            self.click_key(1);
            let ui = runtime.binding_ui();
            if self.rng.one_in(2) {
                ui.action_picker.set_selected(1);
                ui.text_entry.set_text("last words");
            } else if let Some(editor) = runtime.artwork().text_editor.borrow().upgrade() {
                let field = descendants_of::<TextView>(editor.root.upcast_ref()).remove(0);
                field.buffer().set_text("last words");
            }
        }
        match self.close() {
            Some(words) => {
                self.note(format!("end: asked {words}"));
                if !refusing {
                    self.failures
                        .push(format!("closing asked on a working disk: {words}"));
                }
                self.disk = None;
                if let Some(words) = self.close() {
                    self.failures
                        .push(format!("closing asked again once the disk works: {words}"));
                }
            }
            None => {
                self.note("end: closed without asking");
                self.settle();
                // Healing puts back the file the refusing disk hid, as it was.
                self.disk = None;
                self.check_nothing_lost("end");
            }
        }
        if !self.failures.is_empty() {
            return;
        }
        self.settle();
        let mut shown = Vec::new();
        for model in self.models.clone() {
            self.show(model);
            shown.push(everything_shown(&self.runtime()));
            self.settle();
        }
        // The app quits and starts again over the same folders.
        self.harness = self.harness.take().map(Harness::reopen);
        for (model, shown) in self.models.clone().into_iter().zip(shown) {
            self.show(model);
            let again = everything_shown(&self.runtime());
            let differs = shown
                .keys()
                .chain(again.keys())
                .find(|what| shown.get(*what) != again.get(*what));
            if let Some(what) = differs {
                self.failures.push(format!(
                    "reopened {}: {what} showed {:?}, now {:?}",
                    model.id,
                    shown.get(what),
                    again.get(what)
                ));
            }
        }
    }
}

/// The sequence of `seed` in the running app; what broke it, if anything did.
fn sessions(seed: u64, verbose: bool) -> Option<String> {
    if !init_gtk_for_test() {
        return None;
    }
    let harness = start("probe-sessions", |_| {})?;
    let mut rng = Rng::new(seed);
    let mut models: Vec<&'static DeviceModel> = vec![model_of(seed)];
    for _ in 0..1 + rng.below(2) {
        let other = MODELS[rng.below(MODELS.len() as u64) as usize];
        if !models.contains(&other) {
            models.push(other);
        }
    }
    let scratch =
        std::env::temp_dir().join(format!("probe-sessions-{}-{seed}", std::process::id()));
    std::fs::create_dir_all(&scratch).unwrap();
    let pictures = test_pictures(&scratch);
    let mut probe = Sessions {
        harness: Some(harness),
        rng,
        models,
        disk: None,
        scratch: scratch.clone(),
        pictures,
        log: Vec::new(),
        failures: Vec::new(),
    };
    for model in probe.models.clone() {
        probe.show(model);
    }
    for _ in 0..STEPS {
        probe.step();
        if !probe.failures.is_empty() {
            break;
        }
    }
    if probe.failures.is_empty() {
        probe.close_and_open_again();
    }
    probe.disk = None;
    if std::env::var_os("SDECK_PROBE_TALLY").is_some() {
        for line in &probe.log {
            println!("TALLY {line}");
        }
    }
    let report = (!probe.failures.is_empty()).then(|| {
        let log = if verbose {
            format!("\n  -- {}", probe.log.join("\n  -- "))
        } else {
            String::new()
        };
        format!("{}{log}", probe.failures.join("\n"))
    });
    drop(probe);
    let _ = std::fs::remove_dir_all(scratch);
    report
}

#[test]
fn what_the_window_shows_survives_model_switches_closing_and_reopening() {
    run_gtk_test(|| over_seeds(&SESSION_SEEDS, sessions));
}
