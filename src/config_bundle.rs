//! Portable, versioned configuration snapshots. No action is ever executed.
//!
//! Version 5 is version 4 plus a top-level `model` naming the device model the
//! configuration is for; bundles of versions 1 to 4 are Stream Deck + bundles.
//! Version 4 contains only readable UTF-8 configuration entries, without base64.
//! Background images and other structured
//! file targets use ./imagenes/<name>, ./sonidos/<name>, ./archivos/<name>.
//! Original directories and file contents are not exported. Legacy v1-v3
//! bundles remain importable. Commands, arguments and credentials are verbatim.
//! A Stream Deck Classic's keypad backgrounds travel in their own
//! `keypad-background.conf`, only when a page has one, with portable
//! references like artwork.conf.
//! Limits are 192 MiB encoded, 128 MiB decoded, 32 MiB per asset/media file,
//! 4 MiB per configuration file, and 4096 entries. Credentials are included;
//! bundles and installed files are owner-only, and staging directories are 0700.

use crate::{
    desktop_actions::DesktopAction,
    device_model::{DeviceModel, PLUS},
    device_roots::{self, DEVICES_DIR},
    features::FeatureAction,
    layers::{
        committed_layers,
        root_lock::{self, RootLock},
        Action, LayerStore,
    },
    local_artwork::{ArtworkStore, KEYPAD_BACKGROUND_FILE},
    obs::ObsConfig,
    organization::Organization,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, DirBuilder, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

const CONFIGS: [&str; 7] = [
    "layers.conf",
    "organization.json",
    "artwork.conf",
    "obs.json",
    "info.json",
    "touchscreen.json",
    KEYPAD_BACKGROUND_FILE,
];
/// Version written by [`export_for`]; it added the `model` field.
const FORMAT_VERSION: u32 = 5;
const MAX_FILE: usize = 32 * 1024 * 1024;
const MAX_CONFIG: usize = 4 * 1024 * 1024;
const MAX_TOTAL: usize = 128 * 1024 * 1024;
const MAX_BUNDLE: usize = 192 * 1024 * 1024;
const MAX_ENTRIES: usize = 4096;
static NEXT_ID: AtomicU64 = AtomicU64::new(0);

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Bundle {
    format: String,
    version: u32,
    /// Device model id; present exactly in version 5 and later.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    model: Option<String>,
    files: Vec<Entry>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    data: Option<String>,
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

fn safe_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 255
        && !name.starts_with('.')
        && !name.contains(['/', '\\', ':'])
        && !name.chars().any(char::is_control)
        && !name.ends_with(['.', ' '])
}

fn allowed(path: &str) -> bool {
    CONFIGS.contains(&path)
        || path
            .split_once('/')
            .is_some_and(|(dir, name)| matches!(dir, "assets" | "media") && safe_name(name))
}

fn limit(path: &str) -> usize {
    if CONFIGS.contains(&path) {
        MAX_CONFIG
    } else {
        MAX_FILE
    }
}

// Check every component, not just the leaf: a symlinked assets directory or an
// audio file reached through a symlinked parent must not enter an export.
fn no_symlinks(path: &Path) -> io::Result<()> {
    let mut current = PathBuf::new();
    for component in path.components() {
        // Preserve `..` so symlinks are checked before any parent traversal.
        current.push(component);
        if fs::symlink_metadata(&current)?.file_type().is_symlink() {
            return Err(invalid("symlink input is not permitted"));
        }
    }
    Ok(())
}

fn read_regular(path: &Path, max: usize) -> io::Result<Vec<u8>> {
    no_symlinks(path)?;
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.len() > max as u64 {
        return Err(invalid("non-regular or oversized input file"));
    }
    let mut bytes = Vec::new();
    file.take(max as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > max {
        return Err(invalid("input file exceeds size limit"));
    }
    Ok(bytes)
}

fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

fn private_dir(path: &Path) -> io::Result<()> {
    DirBuilder::new().mode(0o700).create(path)
}

fn sibling(path: &Path, role: &str) -> io::Result<PathBuf> {
    let parent = path
        .parent()
        .ok_or_else(|| invalid("path needs a parent"))?;
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| invalid("path needs a UTF-8 filename"))?;
    Ok(parent.join(format!(
        ".{name}.{role}-{}-{}",
        std::process::id(),
        NEXT_ID.fetch_add(1, Ordering::Relaxed)
    )))
}

fn stage_for(path: &Path) -> io::Result<PathBuf> {
    loop {
        let stage = sibling(path, "stage")?;
        match private_dir(&stage) {
            Ok(()) => return Ok(stage),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
}

fn absolute_target(path: &Path) -> io::Result<PathBuf> {
    let path = if path.is_absolute() {
        path.to_owned()
    } else {
        std::env::current_dir()?.join(path)
    };
    no_symlinks(
        path.parent()
            .ok_or_else(|| invalid("path needs a parent"))?,
    )?;
    let parent = fs::canonicalize(path.parent().ok_or_else(|| invalid("missing parent"))?)?;
    let name = path
        .file_name()
        .ok_or_else(|| invalid("path needs a filename"))?;
    let target = parent.join(name);
    match fs::symlink_metadata(&target) {
        Ok(metadata) if metadata.file_type().is_symlink() => Err(invalid("symlink destination")),
        Ok(_) => Ok(target),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(target),
        Err(error) => Err(error),
    }
}

fn cleanup<T>(stage: &Path, result: io::Result<T>) -> io::Result<T> {
    match fs::remove_dir_all(stage) {
        Ok(()) => result,
        Err(error) if error.kind() == io::ErrorKind::NotFound => result,
        Err(error) => Err(io::Error::other(match result {
            Ok(_) => format!("staging cleanup failed at {}: {error}", stage.display()),
            Err(original) => format!(
                "{original}; staging cleanup failed at {}: {error}",
                stage.display()
            ),
        })),
    }
}

fn add(files: &mut BTreeMap<String, Vec<u8>>, path: String, bytes: Vec<u8>) -> io::Result<()> {
    if !allowed(&path) || bytes.len() > limit(&path) {
        return Err(invalid("unsafe bundle path or oversized file"));
    }
    if files.contains_key(&path) {
        return Err(invalid("duplicate bundle entry"));
    }
    if files.len() >= MAX_ENTRIES
        || files.values().map(Vec::len).sum::<usize>() + bytes.len() > MAX_TOTAL
    {
        return Err(invalid("bundle exceeds entry or decoded size limit"));
    }
    files.insert(path, bytes);
    Ok(())
}

fn materialize(stage: &Path, files: &BTreeMap<String, Vec<u8>>) -> io::Result<()> {
    private_dir(&stage.join("assets"))?;
    private_dir(&stage.join("media"))?;
    for (path, bytes) in files {
        write_private(&stage.join(path), bytes)?;
    }
    Ok(())
}

fn validate(stage: &Path, model: &'static DeviceModel) -> io::Result<LayerStore> {
    if !stage.join("layers.conf").is_file() {
        return Err(invalid("bundle requires layers.conf"));
    }
    let mut layers = LayerStore::open_at_model(stage, model)?;
    // Rows of an unknown kind are kept and written back unchanged by the store.
    if !layers.diagnostics().is_empty() || layers.conflicts().iter().any(|conflict| !conflict.kept)
    {
        return Err(invalid("invalid or recovered layer configuration"));
    }
    let organization = Organization::open_at(stage, &layers)?;
    let mut artwork = ArtworkStore::open_at_for_layer_model(stage, Some(layers.active()), model)?;
    layers.initialize_touchscreens(&organization, &mut artwork)?;
    ObsConfig::load_at(stage)?;
    if stage.join("info.json").exists() {
        if let Some(location) =
            weather_location(&read_regular(&stage.join("info.json"), MAX_CONFIG)?)?
        {
            crate::info::check_location(&location)
                .map_err(|_| invalid("invalid weather location"))?;
        }
    }
    Ok(layers)
}

/// The weather location `info.json` holds. `None` when it says that none is set, which an
/// earlier build wrote as an empty object.
fn weather_location(bytes: &[u8]) -> io::Result<Option<String>> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Info {
        location: Option<String>,
    }
    let info: Info =
        serde_json::from_slice(bytes).map_err(|_| invalid("invalid information settings"))?;
    Ok(info.location)
}

/// Every binding of every configuration, with the name of its owner.
fn all_bindings(layers: &LayerStore) -> Vec<(String, crate::layers::Trigger, Action)> {
    layers
        .configurations()
        .flat_map(|layer| {
            layer
                .bindings
                .iter()
                .map(|(trigger, action)| (layer.name.clone(), trigger.clone(), action.clone()))
        })
        .collect()
}

/// Every sound a binding plays: one entry per sound step of a multi action.
fn audio_bindings(layers: &LayerStore) -> Vec<(String, crate::layers::Trigger, PathBuf)> {
    layers
        .configurations()
        .flat_map(|layer| {
            layer.bindings.iter().flat_map(move |(trigger, action)| {
                action
                    .leaves()
                    .into_iter()
                    .filter_map(move |leaf| match leaf {
                        Action::Feature(FeatureAction::Desktop(DesktopAction::PlayAudio {
                            path,
                        })) => Some((layer.name.clone(), trigger.clone(), path.clone())),
                        _ => None,
                    })
            })
        })
        .collect()
}

// References contain only an app-local type folder and a filename, never a
// source machine's directory structure. No target contents are read.
fn portable_name(path: &Path, folder: &str) -> io::Result<String> {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|n| safe_name(n))
        .ok_or_else(|| invalid("unsafe reference filename"))?;
    Ok(format!("./{folder}/{name}"))
}

fn local_reference(root: &Path, reference: &Path, folder: &str) -> io::Result<PathBuf> {
    let text = reference
        .to_str()
        .ok_or_else(|| invalid("non-UTF-8 file reference"))?;
    let prefix = format!("./{folder}/");
    let name = text
        .strip_prefix(&prefix)
        .filter(|n| safe_name(n))
        .ok_or_else(|| invalid("file reference must use its relative type folder"))?;
    Ok(root.join(folder).join(name))
}

/// Make every file reference portable (export, with `destination`) or local
/// to `root` (import), in each step of a multi action too. Only bindings that
/// name a file are rebound.
fn transform_files(
    layers: &mut LayerStore,
    root: &Path,
    destination: Option<&Path>,
) -> io::Result<()> {
    let mut names = BTreeMap::new();
    for (layer, trigger, action) in all_bindings(layers) {
        let action = if destination.is_some() {
            crate::asset_links::unlink_action(root, &action)
        } else {
            action
        };
        let mut names_a_file = false;
        let transformed = action.try_map_leaves(|leaf| -> io::Result<Action> {
            Ok(
                match transform_file(root, destination, &mut names, &leaf)? {
                    Some(transformed) => {
                        names_a_file = true;
                        transformed
                    }
                    None => leaf,
                },
            )
        })?;
        if names_a_file {
            layers.bind_configuration(&layer, trigger, transformed)?;
        }
    }
    Ok(())
}

/// One action with its file reference transformed as [`transform_files`]
/// describes, or `None` when it names no file.
fn transform_file(
    root: &Path,
    destination: Option<&Path>,
    names: &mut BTreeMap<String, PathBuf>,
    action: &Action,
) -> io::Result<Option<Action>> {
    let convert =
        |path: &Path, folder: &str, names: &mut BTreeMap<String, PathBuf>| -> io::Result<PathBuf> {
            if let Some(destination) = destination {
                let original = if path.is_absolute() {
                    path.to_owned()
                } else {
                    std::env::current_dir()?.join(path)
                };
                let original = fs::canonicalize(&original).unwrap_or(original);
                if original == destination {
                    return Err(invalid("export destination is a file used by a binding"));
                }
                let relative = portable_name(path, folder)?;
                if names.get(&relative).is_some_and(|known| known != &original) {
                    return Err(invalid(format!(
                        "multiple files map to {relative}; rename one before exporting"
                    )));
                }
                names.insert(relative.clone(), original);
                Ok(relative.into())
            } else {
                local_reference(root, path, folder)
            }
        };
    Ok(Some(match action {
        Action::Feature(FeatureAction::Desktop(DesktopAction::PlayAudio { path })) => {
            Action::Feature(FeatureAction::Desktop(DesktopAction::PlayAudio {
                path: convert(path, "sonidos", names)?,
            }))
        }
        Action::Feature(FeatureAction::Desktop(DesktopAction::Open { target })) => {
            let path = if target.starts_with("file://") && destination.is_some() {
                gtk::glib::filename_from_uri(target)
                    .map_err(|_| invalid("invalid file URI"))?
                    .0
            } else if target.starts_with("file://") {
                return Err(invalid("file reference must use its relative type folder"));
            } else if target.contains("://") || target.starts_with("mailto:") {
                return Ok(None);
            } else {
                PathBuf::from(target)
            };
            Action::Feature(FeatureAction::Desktop(DesktopAction::Open {
                target: convert(&path, "archivos", names)?
                    .to_string_lossy()
                    .into_owned(),
            }))
        }
        Action::Launch { executable, args }
            if executable.components().count() > 1 || executable.is_absolute() =>
        {
            Action::Launch {
                executable: convert(executable, "archivos", names)?,
                args: args.clone(),
            }
        }
        _ => return Ok(None),
    }))
}

fn portable_artwork(bytes: &[u8]) -> io::Result<Vec<u8>> {
    let text = std::str::from_utf8(bytes).map_err(|_| invalid("artwork manifest is not UTF-8"))?;
    let mut lines = text.lines();
    let mut result = format!("{}\n", lines.next().unwrap_or_default());
    for line in lines {
        let mut fields: Vec<_> = line.split('\t').map(str::to_owned).collect();
        if matches!(fields.len(), 2 | 3) {
            let last = fields
                .last_mut()
                .ok_or_else(|| invalid("malformed artwork row"))?;
            // Validate existing names before discarding any parent components.
            let name = last.strip_prefix("./imagenes/").unwrap_or(last);
            if !safe_name(name) {
                return Err(invalid("unsafe artwork asset path"));
            }
            *last = portable_name(Path::new(name), "imagenes")?;
        }
        result.push_str(&fields.join("\t"));
        result.push('\n');
    }
    Ok(result.into_bytes())
}

/// Point every sound of a legacy bundle, sound steps of a multi action
/// included, at its installed copy under `root`.
fn relocate_audio(layers: &mut LayerStore, root: &Path) -> io::Result<()> {
    for (layer, trigger, action) in all_bindings(layers) {
        let mut plays_audio = false;
        let relocated = action.map_leaves(|leaf| match leaf {
            Action::Feature(FeatureAction::Desktop(DesktopAction::PlayAudio { path })) => {
                plays_audio = true;
                Action::Feature(FeatureAction::Desktop(DesktopAction::PlayAudio {
                    path: root.join(path),
                }))
            }
            other => other,
        });
        if plays_audio {
            layers.bind_configuration(&layer, trigger, relocated)?;
        }
    }
    Ok(())
}

fn persist_layers(layers: &LayerStore) -> io::Result<()> {
    layers.persist()?;
    fs::set_permissions(
        layers.root().join("layers.conf"),
        fs::Permissions::from_mode(0o600),
    )
}

/// Export configuration only, with type-specific relative file references.
///
/// All validation happens on an isolated snapshot. The destination is replaced
/// only after validation, serialization and staging cleanup have succeeded.
pub fn export(root: &Path, destination: &Path) -> io::Result<()> {
    export_for(root, destination, &PLUS)
}

/// [`export`] for a configuration root of `model`.
pub fn export_for(root: &Path, destination: &Path, model: &'static DeviceModel) -> io::Result<()> {
    device_roots::ensure_root_fits(root, model)?;
    no_symlinks(root)?;
    if !fs::metadata(root)?.is_dir() {
        return Err(invalid("configuration root is not a directory"));
    }
    let root = fs::canonicalize(root)?;
    let destination = absolute_target(destination)?;
    if destination.starts_with(&root) {
        return Err(invalid(
            "export destination must be outside the configuration directory",
        ));
    }
    let stage = stage_for(&destination)?;
    let result = (|| {
        let mut files = snapshot(&root)?;
        for name in ["artwork.conf", KEYPAD_BACKGROUND_FILE] {
            if let Some(manifest) = files.get_mut(name) {
                *manifest = portable_artwork(manifest)?;
            }
        }
        materialize(&stage, &files)?;
        let mut layers = validate(&stage, model)?;
        // Nothing set is left out: earlier versions refuse the file that says so.
        if let Some(bytes) = files.get("info.json") {
            if weather_location(bytes)?.is_none() {
                files.remove("info.json");
            }
        }
        transform_files(&mut layers, &root, Some(&destination))?;
        persist_layers(&layers)?;
        // Strict artwork loading may migrate a legacy manifest in the snapshot.
        for name in ["layers.conf", "artwork.conf", "touchscreen.json"] {
            if stage.join(name).exists() {
                files.remove(name);
                add(
                    &mut files,
                    name.into(),
                    read_regular(&stage.join(name), MAX_CONFIG)?,
                )?;
            }
        }
        let bundle = Bundle {
            format: "sdeck-plus".into(),
            version: FORMAT_VERSION,
            model: Some(model.id.into()),
            files: files
                .into_iter()
                .map(|(path, bytes)| {
                    let text = String::from_utf8(bytes)
                        .map_err(|_| invalid("configuration is not UTF-8"))?;
                    Ok(Entry {
                        path,
                        data: Some(text),
                    })
                })
                .collect::<io::Result<_>>()?,
        };
        let bytes = serde_json::to_vec(&bundle).map_err(io::Error::other)?;
        if bytes.len() > MAX_BUNDLE {
            return Err(invalid("encoded bundle exceeds size limit"));
        }
        Ok(bytes)
    })();
    let bytes = cleanup(&stage, result)?;
    atomic_export(&destination, &bytes)
}

/// The configuration files of `root` as of one moment: no save is half done while they are
/// read, and an interrupted one is read as it was before. Nothing in the root changes.
fn snapshot(root: &Path) -> io::Result<BTreeMap<String, Vec<u8>>> {
    let _lock = root_lock::acquire(root)?;
    let layers = committed_layers(root)?;
    let mut files = BTreeMap::new();
    for name in CONFIGS {
        let path = match name {
            "layers.conf" => match &layers {
                Some(path) => path.clone(),
                None => continue,
            },
            _ => root.join(name),
        };
        match fs::symlink_metadata(&path) {
            Ok(_) => add(&mut files, name.into(), read_regular(&path, limit(name))?)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    Ok(files)
}

/// Hold what an import replaces or moves: `root` and, for the Stream Deck + root, the other
/// models' roots it carries over. No save is half done in a folder while it moves.
fn hold_roots(root: &Path, model: &DeviceModel) -> io::Result<Vec<RootLock>> {
    let is_folder = |path: &Path| {
        fs::symlink_metadata(path).is_ok_and(|metadata| metadata.file_type().is_dir())
    };
    let mut held = Vec::new();
    if !is_folder(root) {
        return Ok(held);
    }
    held.push(root_lock::acquire(root)?);
    let devices = root.join(DEVICES_DIR);
    // Anything else than a folder here is for `carry_devices` to refuse.
    if model.id == DeviceModel::default_model().id && is_folder(&devices) {
        for entry in fs::read_dir(devices)? {
            let entry = entry?;
            // Model roots only: backups and stages left beside them have no writer.
            let is_model = entry
                .file_name()
                .to_str()
                .and_then(DeviceModel::by_id)
                .is_some();
            if is_model && entry.file_type()?.is_dir() {
                held.push(root_lock::acquire(&entry.path())?);
            }
        }
    }
    Ok(held)
}

fn atomic_export(destination: &Path, bytes: &[u8]) -> io::Result<()> {
    let (temp, mut file) = loop {
        let temp = sibling(destination, "tmp")?;
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temp)
        {
            Ok(file) => break (temp, file),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    };
    let result = (|| {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, destination)
    })();
    if let Err(original) = result {
        return match fs::remove_file(&temp) {
            Ok(()) => Err(original),
            Err(cleanup) => Err(io::Error::other(format!(
                "{original}; export cleanup failed at {}: {cleanup}",
                temp.display()
            ))),
        };
    }
    Ok(())
}

fn validate_portable_audio(layers: &LayerStore, stage: &Path) -> io::Result<()> {
    for (_, _, path) in audio_bindings(layers) {
        let path = path
            .to_str()
            .ok_or_else(|| invalid("non-UTF-8 audio reference"))?;
        if !path.starts_with("media/") || !allowed(path) {
            return Err(invalid("audio reference must name bundled media"));
        }
        read_regular(&stage.join(path), MAX_FILE)?;
    }
    Ok(())
}

/// Install a validated bundle, retaining the previous root as a sibling backup.
///
/// Returns `None` for a first install. A failed install restores the old root;
/// if rollback itself fails, the error names the retained recovery backup.
///
/// The model is the owner of `root` (a `devices/<id>` folder), or the Stream
/// Deck + for any other folder, so this wrapper can never put a Stream Deck +
/// bundle over another model's configuration.
pub fn import(source: &Path, root: &Path) -> io::Result<Option<PathBuf>> {
    import_for(
        source,
        root,
        device_roots::owner_of_root(root).unwrap_or(&PLUS),
    )
}

/// [`import`] into a configuration root of `model`. Bundles of versions 1 to
/// 4 describe the Stream Deck + and are validated against `model` as is; a
/// version 5 bundle must name `model` or nothing is staged.
///
/// Importing into the Stream Deck + root keeps the `devices/` folder with the
/// other models' configurations.
pub fn import_for(
    source: &Path,
    root: &Path,
    model: &'static DeviceModel,
) -> io::Result<Option<PathBuf>> {
    device_roots::ensure_root_fits(root, model)?;
    let bytes = read_regular(source, MAX_BUNDLE)?;
    let bundle: Bundle =
        serde_json::from_slice(&bytes).map_err(|_| invalid("invalid configuration bundle JSON"))?;
    if bundle.format != "sdeck-plus" || !matches!(bundle.version, 1..=FORMAT_VERSION) {
        return Err(invalid("unsupported bundle format or version"));
    }
    // Before 5 the model was not recorded and every bundle was a Stream Deck +.
    let bundle_model = match (bundle.version >= 5, bundle.model.as_deref()) {
        (false, None) => DeviceModel::default_model(),
        (true, Some(id)) => {
            DeviceModel::by_id(id).ok_or_else(|| invalid("bundle names an unknown device model"))?
        }
        _ => return Err(invalid("unsupported bundle format or version")),
    };
    if bundle_model.id != model.id {
        return Err(invalid(format!(
            "This configuration is for {}; connect that model to import it.",
            bundle_model.name
        )));
    }
    if bundle.files.len() > MAX_ENTRIES {
        return Err(invalid("too many bundle entries"));
    }
    if model.id != DeviceModel::default_model().id {
        // A model root lives in `<plus root>/devices/`, which may not exist yet.
        if let Some(parent) = root.parent() {
            fs::create_dir_all(parent)?;
        }
    }
    let root = absolute_target(root)?;
    let mut files = BTreeMap::new();
    let mut seen = BTreeSet::new();
    for entry in bundle.files {
        // Only a model with a keypad background has keypad backgrounds.
        let foreign = entry.path == KEYPAD_BACKGROUND_FILE && !model.has_keypad_background();
        if !allowed(&entry.path)
            || foreign
            || !seen.insert(entry.path.clone())
            || (bundle.version >= 3 && !CONFIGS.contains(&entry.path.as_str()))
        {
            return Err(invalid("unsafe, duplicate or oversized bundle entry"));
        }
        let bytes = match entry.data {
            Some(data) if bundle.version >= 4 => data.into_bytes(),
            Some(data) => {
                if data.len() > limit(&entry.path).div_ceil(3) * 4 {
                    return Err(invalid("oversized bundle entry"));
                }
                STANDARD
                    .decode(&data)
                    .map_err(|_| invalid("invalid base64 bundle data"))?
            }
            None if bundle.version == 2 && entry.path.starts_with("assets/") => {
                read_regular(&root.join(&entry.path), MAX_FILE).map_err(|error| {
                    io::Error::new(
                        error.kind(),
                        format!("local artwork {}: {error}", entry.path),
                    )
                })?
            }
            None => return Err(invalid("bundle entry requires data")),
        };
        add(&mut files, entry.path, bytes)?;
    }
    match fs::symlink_metadata(&root) {
        Ok(metadata) if !metadata.is_dir() => {
            return Err(invalid("existing root is not a directory"))
        }
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    if bundle.version >= 3 {
        return import_references(&root, &files, model, |from, to| fs::rename(from, to));
    }
    let stage = stage_for(&root)?;
    let mut held = Vec::new();
    let mut devices_moved = false;
    let result = (|| {
        materialize(&stage, &files)?;
        let mut layers = validate(&stage, model)?;
        validate_portable_audio(&layers, &stage)?;
        relocate_audio(&mut layers, &root)?;
        persist_layers(&layers)?;
        for name in CONFIGS {
            if stage.join(name).exists() {
                fs::set_permissions(stage.join(name), fs::Permissions::from_mode(0o600))?;
            }
        }
        // Kept until a failed install has put the other roots back.
        held = hold_roots(&root, model)?;
        devices_moved = carry_devices(&root, &stage, model)?;
        install(&stage, &root, |from, to| fs::rename(from, to))
    })();
    if result.is_err() && devices_moved {
        if let Err(error) = fs::rename(stage.join(DEVICES_DIR), root.join(DEVICES_DIR)) {
            return Err(restore_failed(&result, &error, &stage));
        }
    }
    cleanup(&stage, result)
}

fn restore_failed<T>(result: &io::Result<T>, error: &io::Error, stage: &Path) -> io::Error {
    // Never clean a stage that still holds original user files.
    io::Error::other(format!(
        "{}; {error}; local files retained at {}",
        result
            .as_ref()
            .err()
            .map(ToString::to_string)
            .unwrap_or_default(),
        stage.display()
    ))
}

// The Stream Deck + root also holds the other models' roots. They are not part
// of any bundle, so they move into the new root untouched and go back on failure.
fn carry_devices(root: &Path, stage: &Path, model: &DeviceModel) -> io::Result<bool> {
    if model.id != DeviceModel::default_model().id {
        return Ok(false);
    }
    let source = root.join(DEVICES_DIR);
    match fs::symlink_metadata(&source) {
        Ok(metadata) if metadata.is_dir() && !metadata.file_type().is_symlink() => {
            fs::rename(&source, stage.join(DEVICES_DIR))?;
            Ok(true)
        }
        Ok(_) => Err(invalid(
            "local file directory must not be a symlink or file",
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

// Move local file directories intact, never dereference their symlinks or copy
// their contents into the bundle. On a failed install they return to old root.
fn import_references(
    root: &Path,
    files: &BTreeMap<String, Vec<u8>>,
    model: &'static DeviceModel,
    rename: impl FnMut(&Path, &Path) -> io::Result<()>,
) -> io::Result<Option<PathBuf>> {
    let stage = stage_for(root)?;
    let mut held = Vec::new();
    let mut moved = Vec::new();
    let result = (|| {
        materialize(&stage, files)?;
        let mut layers = validate(&stage, model)?;
        transform_files(&mut layers, root, None)?;
        persist_layers(&layers)?;
        // Nothing moves under a running save; kept until a failed install has put it back.
        held = hold_roots(root, model)?;
        for name in [
            "assets", "media", "links", "imagenes", "sonidos", "archivos",
        ] {
            let source = root.join(name);
            match fs::symlink_metadata(&source) {
                Ok(metadata) if metadata.is_dir() && !metadata.file_type().is_symlink() => {
                    if stage.join(name).exists() {
                        fs::remove_dir(stage.join(name))?;
                    }
                    fs::rename(&source, stage.join(name))?;
                    moved.push(name);
                }
                Ok(_) => {
                    return Err(invalid(
                        "local file directory must not be a symlink or file",
                    ))
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    if !stage.join(name).exists() {
                        private_dir(&stage.join(name))?;
                    }
                }
                Err(error) => return Err(error),
            }
        }
        validate(&stage, model)?;
        for name in CONFIGS {
            if stage.join(name).exists() {
                fs::set_permissions(stage.join(name), fs::Permissions::from_mode(0o600))?;
            }
        }
        if carry_devices(root, &stage, model)? {
            moved.push(DEVICES_DIR);
        }
        install(&stage, root, rename)
    })();
    if result.is_err() {
        for name in moved.into_iter().rev() {
            if let Err(error) = fs::rename(stage.join(name), root.join(name)) {
                return Err(restore_failed(&result, &error, &stage));
            }
        }
    }
    cleanup(&stage, result)
}

fn install(
    stage: &Path,
    root: &Path,
    mut rename: impl FnMut(&Path, &Path) -> io::Result<()>,
) -> io::Result<Option<PathBuf>> {
    let backup = match fs::symlink_metadata(root) {
        Ok(_) => {
            let reserved = loop {
                let path = sibling(root, "backup")?;
                match private_dir(&path) {
                    Ok(()) => break path,
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                    Err(error) => return Err(error),
                }
            };
            if let Err(error) = rename(root, &reserved) {
                return match fs::remove_dir(&reserved) {
                    Ok(()) => Err(error),
                    Err(cleanup) => Err(io::Error::other(format!(
                        "{error}; backup reservation cleanup failed at {}: {cleanup}",
                        reserved.display()
                    ))),
                };
            }
            Some(reserved)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };
    if let Err(error) = rename(stage, root) {
        if let Some(backup) = &backup {
            if let Err(rollback) = rename(backup, root) {
                return Err(io::Error::other(format!(
                    "{error}; rollback failed: {rollback}; previous configuration retained at {}",
                    backup.display()
                )));
            }
        }
        return Err(error);
    }
    Ok(backup)
}

#[cfg(test)]
mod tests;
