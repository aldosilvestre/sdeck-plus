//! Profile-owned touch pages. Legacy layer records remain recoverable after migration.
use super::*;
use crate::{
    local_artwork::{ArtworkStore, ArtworkTarget},
    organization::Organization,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

mod merge;
pub use merge::{MergeLoss, SectionSpan};

const FILE: &str = "touchscreen.json";
const JOURNAL: &str = "touchscreen.save-journal";
const BACKUP: &str = "layers.conf.rollback";
const MAX_PAGES: usize = 64;
const MAX_BYTES: u64 = 4 * 1024 * 1024;
/// The newest format version this build reads and writes. Version 1 is a file whose dial
/// migration is pending, 2 the base format, 3 adds merged sections, and 4 is written only while
/// some stored binding has no `action` (an information-only control): a build before that
/// existed needs an `action` on every binding and cannot read such a file, so it must see a
/// version it refuses by name instead of failing inside its parser.
const NEWEST_VERSION: u8 = 4;

#[derive(Clone, Debug, Default)]
pub(super) struct Touchscreens {
    profiles: BTreeMap<String, Profile>,
    layer_profiles: BTreeMap<String, String>,
    pub(super) invalid: bool,
    needs_dial_migration: bool,
}
#[derive(Clone, Debug)]
struct Profile {
    selected: usize,
    pages: Vec<Layer>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    version: u8,
    profiles: Vec<StoredProfile>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredProfile {
    name: String,
    selected: usize,
    pages: Vec<StoredPage>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredPage {
    owner: String,
    /// Merged sections as `[first, last]` pairs; only in versions 3 and 4, which are
    /// written only while some page has a merge or a binding without an action.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    merged: Vec<(u8, u8)>,
    bindings: Vec<StoredBinding>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredBinding {
    trigger: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    action: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    page_return: Option<(String, u32)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    information: Option<String>,
}

/// `touchscreen.json` written by an sdeck-plus newer than this build.
#[derive(Debug)]
struct NewerVersion(u64);

impl std::fmt::Display for NewerVersion {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "{FILE} was written by a newer sdeck-plus (format version {}, this build reads up to \
             {NEWEST_VERSION}); update sdeck-plus to open it. The file is left untouched and \
             saving is disabled",
            self.0
        )
    }
}

impl std::error::Error for NewerVersion {}

/// Refuse a document whose version is above [`NEWEST_VERSION`], before strict reading can fail
/// on a field only the newer build knows. Anything else is left to the strict reader.
fn refuse_newer(bytes: &[u8]) -> io::Result<()> {
    #[derive(Deserialize)]
    struct Probe {
        version: serde_json::Value,
    }
    let Ok(Probe { version }) = serde_json::from_slice(bytes) else {
        return Ok(());
    };
    match version.as_u64() {
        Some(found) if found > u64::from(NEWEST_VERSION) => Err(io::Error::new(
            io::ErrorKind::Unsupported,
            NewerVersion(found),
        )),
        _ => Ok(()),
    }
}

/// The diagnostic [`LayerStore`] records when [`Touchscreens::load`] failed with `error`.
pub(super) fn diagnostic(error: &io::Error) -> String {
    if error
        .get_ref()
        .is_some_and(|inner| inner.is::<NewerVersion>())
    {
        error.to_string()
    } else {
        format!("Invalid touchscreen configuration: {error}")
    }
}

impl Touchscreens {
    pub(super) fn load(
        root: &Path,
        layers: &BTreeMap<String, Layer>,
        model: &DeviceModel,
    ) -> io::Result<Self> {
        let path = root.join(FILE);
        let metadata = match fs::metadata(&path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(error),
        };
        if metadata.len() > MAX_BYTES {
            return Err(invalid("touchscreen configuration is too large"));
        }
        let bytes = fs::read(path)?;
        // A newer build may write fields this one does not know, so read the version first.
        refuse_newer(&bytes)?;
        let document: Document = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
        if !(1..=NEWEST_VERSION).contains(&document.version) || document.profiles.len() > MAX_LAYERS
        {
            return Err(invalid(
                "unsupported or oversized touchscreen configuration",
            ));
        }
        let mut result = Self {
            needs_dial_migration: document.version == 1,
            ..Self::default()
        };
        let mut owners = BTreeSet::new();
        for profile in document.profiles {
            validate_name(&profile.name)?;
            if profile.pages.is_empty()
                || profile.pages.len() > MAX_PAGES
                || profile.selected >= profile.pages.len()
            {
                return Err(invalid("invalid touchscreen page selection or count"));
            }
            let mut pages = Vec::new();
            for page in profile.pages {
                validate_name(&page.owner)?;
                if !page.owner.starts_with("@touchscreen:")
                    || layers.contains_key(&page.owner)
                    || !owners.insert(page.owner.clone())
                {
                    return Err(invalid("invalid or duplicate touchscreen owner"));
                }
                let mut data = empty_page(page.owner);
                if !page.merged.is_empty() && document.version < 3 {
                    return Err(invalid(
                        "merged touch sections need touchscreen configuration version 3",
                    ));
                }
                data.merged = merge::checked_spans(model, page.merged)?;
                let mut seen_triggers = BTreeSet::new();
                for binding in page.bindings {
                    if let Some(reason) = unknown_trigger_kind(&binding.trigger) {
                        // As with an unknown action: leave the file and disable writes.
                        return Err(invalid(&format!(
                            "binding {} uses a control this build cannot read ({reason}); \
                             the file is left untouched and saving is disabled",
                            binding.trigger
                        )));
                    }
                    let trigger =
                        decode_trigger(model, &binding.trigger).map_err(|error| invalid(&error))?;
                    let action = if let Some(encoded) = &binding.action {
                        if let Some(reason) = unknown_action_kind(encoded) {
                            // Not rewritten without it, not read without it: leave
                            // the file as it is and disable writes.
                            return Err(invalid(&format!(
                                "binding {} uses an action this build cannot read ({reason}); \
                                 the file is left untouched and saving is disabled",
                                binding.trigger
                            )));
                        }
                        let action = decode_action(encoded).map_err(|error| invalid(&error))?;
                        validate_binding_action(&trigger, &action)?;
                        Some(action)
                    } else {
                        None
                    };
                    data.check_not_merged_away(&trigger)?;
                    if !(trigger.is_touchscreen()
                        || document.version >= 2 && trigger.belongs_to_touchscreen_page())
                        || !seen_triggers.insert(trigger.clone())
                        || (action.is_none()
                            && binding.page_return.is_none()
                            && binding.information.is_none())
                    {
                        return Err(invalid("invalid or duplicate touchscreen binding"));
                    }
                    if let Some(Action::SwitchLayer(target)) = &action {
                        if !layers.contains_key(target) {
                            return Err(invalid("unknown touchscreen target layer"));
                        }
                    }
                    if let Some(action) = action {
                        data.bindings.insert(trigger.clone(), action);
                    }
                    if let Some((layer, seconds)) = binding.page_return {
                        let value = PageReturn { layer, seconds };
                        value.validate()?;
                        if !layers.contains_key(&value.layer) {
                            return Err(invalid("unknown touchscreen return page"));
                        }
                        data.returns.insert(trigger.clone(), value);
                    }
                    if let Some(source) = binding.information {
                        if !shows_information(&trigger) {
                            return Err(invalid("invalid touchscreen information trigger"));
                        }
                        let binding = if let Some(value) = source.strip_prefix("info2:") {
                            super::decode_display_binding(value).map_err(|error| invalid(&error))?
                        } else {
                            super::DisplayBindingKind::Source(
                                crate::info::InfoSource::from_id(&source).ok_or_else(|| {
                                    invalid("unknown touchscreen information source")
                                })?,
                            )
                        };
                        if let super::DisplayBindingKind::Plugin(binding) = &binding {
                            crate::info::InformationBinding::Plugin {
                                binding: binding.clone(),
                            }
                            .validate()
                            .map_err(|error| invalid(&error.to_string()))?;
                        }
                        data.displays.insert(trigger, binding);
                    }
                }
                pages.push(data);
            }
            if result
                .profiles
                .insert(
                    profile.name,
                    Profile {
                        selected: profile.selected,
                        pages,
                    },
                )
                .is_some()
            {
                return Err(invalid("duplicate touchscreen profile"));
            }
        }
        Ok(result)
    }

    /// Write `touchscreen.json` alone. The caller holds the root (see `root_lock`).
    pub(super) fn persist(&self, root: &Path) -> io::Result<()> {
        // A dead writer's journal reads the staged file, which is about to be replaced.
        recover(root)?;
        match self.stage(root)? {
            Some(temp) => fs::rename(temp, root.join(FILE)),
            None => Ok(()),
        }
    }

    /// The synced intent and staged touch inode make interrupted publication
    /// restart-recoverable: pending touch means rollback; consumed touch means commit.
    /// The caller holds the root (see `root_lock`), so a journal found here has no live writer.
    pub(super) fn persist_with_layers(&self, root: &Path, layers: &[u8]) -> io::Result<()> {
        recover(root)?;
        let touch_temp = self.stage(root)?;
        let layers_temp = stage_file(root, "layers.conf", layers)?;
        let layers_path = root.join("layers.conf");
        let Some(touch_temp) = touch_temp else {
            return fs::rename(layers_temp, layers_path);
        };
        let previous = match fs::hard_link(&layers_path, root.join(BACKUP)) {
            Ok(()) => b"layers".as_slice(),
            Err(error) if error.kind() == io::ErrorKind::NotFound => b"empty".as_slice(),
            Err(error) => return Err(error),
        };
        fs::rename(stage_file(root, JOURNAL, previous)?, root.join(JOURNAL))?;
        fs::File::open(root)?.sync_all()?;
        let publication = (|| {
            fs::rename(layers_temp, &layers_path)?;
            fs::File::open(root)?.sync_all()?;
            #[cfg(test)]
            interrupt_save(1);
            fs::rename(touch_temp, root.join(FILE))?;
            fs::File::open(root)?.sync_all()?;
            #[cfg(test)]
            interrupt_save(2);
            #[cfg(test)]
            refuse_cleanup(root);
            Ok(())
        })();
        match (publication, recover(root)) {
            (publication, Ok(())) => publication,
            // Both files are in place and synced, so the pair is saved: the journal left behind
            // says so to whoever reads next (consumed touch means commit). A failure here would
            // have the caller act as if the files held what they held before.
            (Ok(()), Err(error)) => {
                eprintln!("The journal of a saved configuration stays for now: {error}");
                Ok(())
            }
            (Err(_), Err(error)) => Err(io::Error::other(format!(
                "paired save recovery pending at {}: {error}",
                root.join(JOURNAL).display()
            ))),
        }
    }

    fn stage(&self, root: &Path) -> io::Result<Option<PathBuf>> {
        if self.invalid {
            return Err(invalid("repair touchscreen configuration before saving"));
        }
        if self.profiles.is_empty() {
            return Ok(None);
        }
        let profiles = self
            .profiles
            .iter()
            .map(|(name, profile)| {
                let pages = profile
                    .pages
                    .iter()
                    .map(|page| {
                        let triggers: BTreeSet<_> = page
                            .bindings
                            .keys()
                            .chain(page.returns.keys())
                            .chain(page.displays.keys())
                            .cloned()
                            .collect();
                        let bindings = triggers
                            .into_iter()
                            .map(|trigger| {
                                Ok(StoredBinding {
                                    trigger: encode_trigger(&trigger),
                                    action: page
                                        .bindings
                                        .get(&trigger)
                                        .map(encode_action)
                                        .transpose()?,
                                    page_return: page
                                        .returns
                                        .get(&trigger)
                                        .map(|value| (value.layer.clone(), value.seconds)),
                                    information: page
                                        .displays
                                        .get(&trigger)
                                        .map(|binding| match binding {
                                            super::DisplayBindingKind::Source(source) => {
                                                Ok(source.id().to_owned())
                                            }
                                            super::DisplayBindingKind::Plugin(_)
                                            | super::DisplayBindingKind::PluginValue(_)
                                            | super::DisplayBindingKind::ObsMeter { .. }
                                            | super::DisplayBindingKind::ObsVolume { .. } => {
                                                super::encode_display_binding(binding)
                                                    .map(|encoded| format!("info2:{encoded}"))
                                            }
                                        })
                                        .transpose()?,
                                })
                            })
                            .collect::<io::Result<Vec<_>>>()?;
                        Ok(StoredPage {
                            owner: page.name.clone(),
                            merged: page
                                .merged
                                .iter()
                                .map(|span| (span.first, span.last))
                                .collect(),
                            bindings,
                        })
                    })
                    .collect::<io::Result<Vec<_>>>()?;
                Ok(StoredProfile {
                    name: name.clone(),
                    selected: profile.selected,
                    pages,
                })
            })
            .collect::<io::Result<Vec<_>>>()?;
        let merged = self.all_pages().any(|page| !page.merged.is_empty());
        if merged && self.needs_dial_migration {
            // Never reached: merging waits for the migration.
            return Err(invalid(
                "touch pages must finish their migration before sections can be merged",
            ));
        }
        // A binding without an action is information (or a page return) alone; builds from
        // before those existed cannot read it.
        let information_only = profiles
            .iter()
            .flat_map(|profile| &profile.pages)
            .flat_map(|page| &page.bindings)
            .any(|binding| binding.action.is_none());
        // Version 4 only while a binding has no action, 3 only while a page has a merge: older
        // builds then refuse the file by version instead of failing to read it or dropping the
        // merges. A pending dial migration stays version 1, which is what marks it as pending
        // (start-up finishes it and saves version 2 before any control can be edited).
        let version = match (self.needs_dial_migration, information_only, merged) {
            (true, _, _) => 1,
            (false, true, _) => 4,
            (false, false, true) => 3,
            (false, false, false) => 2,
        };
        let bytes =
            serde_json::to_vec_pretty(&Document { version, profiles }).map_err(io::Error::other)?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err(invalid("touchscreen configuration is too large"));
        }
        stage_file(root, FILE, &bytes).map(Some)
    }

    pub(super) fn page(&self, layer: &str) -> Option<&Layer> {
        if let Some(profile) = self
            .layer_profiles
            .get(layer)
            .and_then(|name| self.profiles.get(name))
        {
            return profile.pages.get(profile.selected);
        }
        self.profiles
            .values()
            .flat_map(|profile| &profile.pages)
            .find(|page| page.name == layer)
    }
    pub(super) fn page_mut(&mut self, layer: &str) -> Option<&mut Layer> {
        if let Some(name) = self.layer_profiles.get(layer) {
            let profile = self.profiles.get_mut(name)?;
            return profile.pages.get_mut(profile.selected);
        }
        self.profiles
            .values_mut()
            .flat_map(|profile| &mut profile.pages)
            .find(|page| page.name == layer)
    }
    pub(super) fn all_pages(&self) -> impl Iterator<Item = &Layer> {
        self.profiles.values().flat_map(|profile| &profile.pages)
    }
    /// [`Self::all_pages`], to edit them.
    pub(super) fn all_pages_mut(&mut self) -> impl Iterator<Item = &mut Layer> {
        self.profiles
            .values_mut()
            .flat_map(|profile| &mut profile.pages)
    }
    pub(super) fn remove_references(&mut self, name: &str) {
        for page in self
            .profiles
            .values_mut()
            .flat_map(|profile| &mut profile.pages)
        {
            drop_switches(&mut page.bindings, |target| target == name);
            page.returns.retain(|trigger, value| {
                value.layer != name && page.bindings.contains_key(trigger)
            });
            // Information-only controls do not need an action row to stay addressable.
        }
        self.layer_profiles.remove(name);
    }
}

/// What the journal of an unfinished paired save records: whether there was a `layers.conf`
/// before it. `None` when there is no journal.
fn journal(root: &Path) -> io::Result<Option<bool>> {
    match fs::read(root.join(JOURNAL)) {
        Ok(intent) => match intent.as_slice() {
            b"layers" => Ok(Some(true)),
            b"empty" => Ok(Some(false)),
            _ => Err(invalid("invalid paired save recovery journal")),
        },
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// The `layers.conf` the last finished save left, found without changing anything: the backup
/// while an interrupted pair is unrepaired, `None` while there was none before it.
/// `touchscreen.json` needs no such answer: until a save is complete it is still the old one.
pub(crate) fn committed_layers(root: &Path) -> io::Result<Option<PathBuf>> {
    let current = root.join("layers.conf");
    let Some(had_layers) = journal(root)? else {
        return Ok(Some(current));
    };
    if !root.join("touchscreen.json.tmp").try_exists()? {
        return Ok(Some(current));
    }
    if !had_layers {
        return Ok(None);
    }
    let backup = root.join(BACKUP);
    // A lost backup is an error, not an empty configuration.
    fs::metadata(&backup)?;
    Ok(Some(backup))
}

/// Before the pair is read: repair what a dead writer left, where `lock` proves it is dead and
/// the folder can be written, and say which `layers.conf` to read.
pub(super) fn settle(root: &Path, lock: &root_lock::RootLock) -> io::Result<Option<PathBuf>> {
    if lock.held() {
        match recover(root) {
            Ok(()) => return Ok(Some(root.join("layers.conf"))),
            Err(error) if root_lock::cannot_write(&error) => {}
            Err(error) => return Err(error),
        }
    }
    committed_layers(root)
}

/// Reconcile an interrupted pair before parsing either configuration file.
/// Keep the backup linked until the recovery decision itself is durable.
/// Only for the holder of the root: a journal is otherwise a running save's.
fn recover(root: &Path) -> io::Result<()> {
    let Some(had_layers) = journal(root)? else {
        return discard(&root.join(BACKUP));
    };
    if root.join("touchscreen.json.tmp").try_exists()? {
        if had_layers {
            let restore = root.join("layers.conf.recover");
            discard(&restore)?;
            fs::hard_link(root.join(BACKUP), &restore)?;
            fs::rename(restore, root.join("layers.conf"))?;
        } else {
            discard(&root.join("layers.conf"))?;
        }
    }
    fs::File::open(root)?.sync_all()?;
    fs::remove_file(root.join(JOURNAL))?;
    fs::File::open(root)?.sync_all()?;
    discard(&root.join(BACKUP))
}

/// Remove `path` if it is there. A read-only filesystem refuses even to remove nothing, so
/// look first.
fn discard(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path).and_then(|_| fs::remove_file(path)) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

#[cfg(test)]
fn interrupt_save(step: u8) {
    super::INTERRUPT_TOUCH_SAVE.with(|flag| {
        if flag.get() == step {
            flag.set(0);
            panic!("interrupted paired save");
        }
    });
}

/// Step 3 of the test hook: the folder stops taking changes once both files are in place.
#[cfg(test)]
fn refuse_cleanup(root: &Path) {
    use std::os::unix::fs::PermissionsExt;
    super::INTERRUPT_TOUCH_SAVE.with(|flag| {
        if flag.get() == 3 {
            flag.set(0);
            fs::set_permissions(root, fs::Permissions::from_mode(0o500))
                .expect("the folder of a test");
        }
    });
}

fn stage_file(root: &Path, name: &str, bytes: &[u8]) -> io::Result<PathBuf> {
    use std::io::Write;
    let temp = root.join(format!("{name}.tmp"));
    // A crash can leave one behind, not always writable: replace it, never write through it.
    discard(&temp)?;
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(temp)
}

fn empty_page(name: String) -> Layer {
    Layer {
        name,
        bindings: BTreeMap::new(),
        returns: BTreeMap::new(),
        displays: BTreeMap::new(),
        merged: Vec::new(),
    }
}
impl Trigger {
    // Ownership includes dials; gesture-only action eligibility does not.
    fn belongs_to_touchscreen_page(&self) -> bool {
        self.is_touchscreen()
            || matches!(
                self,
                Self::EncoderPress(_)
                    | Self::EncoderClockwise(_)
                    | Self::EncoderCounterClockwise(_)
                    | Self::Rotation(_, _)
            )
    }
    pub fn is_touchscreen(&self) -> bool {
        matches!(
            self,
            Self::TouchTap
                | Self::TouchPress
                | Self::TouchFlick
                | Self::TouchSwipe(_)
                | Self::ZoneTap(_)
                | Self::ZonePress(_)
        )
    }
}
impl LayerStore {
    /// Establish ownership and migrate each previously unseen profile once.
    /// Artwork references are committed before the migration marker; legacy
    /// assignments and layer records are never removed by this operation.
    pub fn initialize_touchscreens(
        &mut self,
        organization: &Organization,
        artwork: &mut ArtworkStore,
    ) -> io::Result<()> {
        if self.touchscreens.invalid
            || !self.diagnostics.is_empty()
            || !artwork.diagnostics().is_empty()
        {
            return Err(invalid(
                "valid layers and artwork are required for touchscreen migration",
            ));
        }
        let mut next = self.touchscreens.clone();
        next.layer_profiles = self
            .layers
            .keys()
            .map(|key| (key.clone(), organization.profile_for_key(key)))
            .collect();
        if next.needs_dial_migration {
            // V1 deduplicated touch pages without retaining keypad provenance.
            // Seed from each profile root, never from current keypad selection.
            for (name, profile) in &mut next.profiles {
                let root = organization
                    .profile_key(name)
                    .and_then(|key| self.layers.get(&key))
                    .ok_or_else(|| invalid("unknown touchscreen profile for dial migration"))?;
                for page in &mut profile.pages {
                    for (trigger, action) in &root.bindings {
                        if trigger.belongs_to_touchscreen_page() && !trigger.is_touchscreen() {
                            page.bindings.insert(trigger.clone(), action.clone());
                            if let Some(value) = root.returns.get(trigger) {
                                page.returns.insert(trigger.clone(), value.clone());
                            }
                            if let Some(source) = root.displays.get(trigger) {
                                page.displays.insert(trigger.clone(), source.clone());
                            }
                        }
                    }
                }
            }
            next.needs_dial_migration = false;
        }
        let mut copies = Vec::new();
        for name in organization.profiles() {
            if next.profiles.contains_key(&name) {
                continue;
            }
            let mut keys = self
                .layers
                .keys()
                .filter(|key| organization.profile_for_key(key) == name)
                .cloned()
                .collect::<Vec<_>>();
            if let Some(root) = organization.profile_key(&name) {
                keys.sort_by_key(|key| (key != &root, key.clone()));
            }
            let mut pages: Vec<Layer> = Vec::new();
            let mut signatures = Vec::new();
            let mut selected = 0;
            for key in keys {
                let legacy = &self.layers[&key];
                let bindings = legacy
                    .bindings
                    .iter()
                    .filter(|(trigger, _)| trigger.belongs_to_touchscreen_page())
                    .map(|(trigger, action)| (trigger.clone(), action.clone()))
                    .collect();
                let returns = legacy
                    .returns
                    .iter()
                    .filter(|(trigger, _)| trigger.belongs_to_touchscreen_page())
                    .map(|(trigger, value)| (trigger.clone(), value.clone()))
                    .collect();
                let displays = legacy
                    .displays
                    .iter()
                    .filter(|(trigger, _)| trigger.belongs_to_touchscreen_page())
                    .map(|(trigger, source)| (trigger.clone(), source.clone()))
                    .collect();
                let mut page = Layer {
                    name: String::new(),
                    bindings,
                    returns,
                    displays,
                    merged: Vec::new(),
                };
                let images = ArtworkTarget::all_for(self.model)
                    .into_iter()
                    .filter(|target| target.follows_touch_page(self.model))
                    .map(|target| artwork.assigned_path_in_layer(&key, target))
                    .collect::<Vec<_>>();
                let existing = pages
                    .iter()
                    .zip(&signatures)
                    .position(|(other, signature)| {
                        page.bindings == other.bindings
                            && page.returns == other.returns
                            && page.displays == other.displays
                            && &images == signature
                    });
                let index = if let Some(index) = existing {
                    index
                } else {
                    page.name = next_owner(&next, &pages, &self.layers)?;
                    copies.push((key.clone(), page.name.clone()));
                    signatures.push(images);
                    pages.push(page);
                    pages.len() - 1
                };
                if key == self.active {
                    selected = index;
                }
            }
            next.profiles.insert(name, Profile { selected, pages });
        }
        // Copy all references in one atomic artwork commit, with originals retained.
        artwork.copy_touchscreen_assignments(&copies)?;
        {
            let _lock = root_lock::acquire(&self.root)?;
            next.persist(&self.root)?;
        }
        self.touchscreens = next;
        Ok(())
    }

    /// Update ownership after keypad organization edits without disk I/O.
    /// New profiles start blank; new keypad pages never remigrate touch data.
    pub fn sync_touchscreen_profiles(&mut self, organization: &Organization) -> io::Result<()> {
        if self.touchscreens.profiles.is_empty() {
            return Ok(());
        }
        let profiles = organization.profiles();
        let removed: Vec<String> = self
            .touchscreens
            .profiles
            .iter()
            .filter(|(name, _)| !profiles.contains(*name))
            .flat_map(|(_, profile)| profile.pages.iter().map(|page| page.name.clone()))
            .collect();
        for page in removed {
            self.lineage.note_removed(&page);
        }
        self.touchscreens
            .profiles
            .retain(|name, _| profiles.contains(name));
        for name in profiles {
            if !self.touchscreens.profiles.contains_key(&name) {
                let owner = next_owner(&self.touchscreens, &[], &self.layers)?;
                self.touchscreens.profiles.insert(
                    name,
                    Profile {
                        selected: 0,
                        pages: vec![empty_page(owner)],
                    },
                );
            }
        }
        self.touchscreens.layer_profiles = self
            .layers
            .keys()
            .map(|key| (key.clone(), organization.profile_for_key(key)))
            .collect();
        Ok(())
    }

    pub fn touchscreen_owner(&self, layer: &str) -> Option<&str> {
        self.touchscreens.page(layer).map(|page| page.name.as_str())
    }
    /// Available previous/next touch pages for a keypad layer, without changing selection.
    pub fn touchscreen_navigation(&self, layer: &str) -> (bool, bool) {
        let profile = self
            .touchscreens
            .layer_profiles
            .get(layer)
            .map(String::as_str)
            .unwrap_or(layer);
        let pages = self.touchscreen_pages(profile);
        let selected = pages
            .iter()
            .position(|owner| Some(owner.as_str()) == self.touchscreen_owner(layer));
        selected
            .map(|index| (index > 0, index + 1 < pages.len()))
            .unwrap_or_default()
    }

    pub fn touchscreen_pages(&self, profile: &str) -> Vec<String> {
        self.touchscreens
            .profiles
            .get(profile)
            .map(|profile| profile.pages.iter().map(|page| page.name.clone()).collect())
            .unwrap_or_default()
    }
    pub fn create_touchscreen_page(&mut self, profile: &str) -> io::Result<String> {
        let data = self
            .touchscreens
            .profiles
            .get(profile)
            .ok_or_else(|| invalid("unknown touchscreen profile"))?;
        if self.touchscreens.invalid || data.pages.len() >= MAX_PAGES {
            return Err(invalid("touchscreen page limit reached"));
        }
        let owner = next_owner(&self.touchscreens, &[], &self.layers)?;
        let data = self
            .touchscreens
            .profiles
            .get_mut(profile)
            .expect("checked");
        data.pages.push(empty_page(owner.clone()));
        data.selected = data.pages.len() - 1;
        Ok(owner)
    }
    /// Delete one touch page; a profile always keeps at least one. The selection
    /// keeps pointing at the same page, or at the nearest one if it was removed.
    pub fn remove_touchscreen_page(&mut self, profile: &str, owner: &str) -> io::Result<()> {
        if self.touchscreens.invalid {
            return Err(invalid("repair touchscreen configuration before saving"));
        }
        let data = self
            .touchscreens
            .profiles
            .get_mut(profile)
            .ok_or_else(|| invalid("unknown touchscreen profile"))?;
        let index = data
            .pages
            .iter()
            .position(|page| page.name == owner)
            .ok_or_else(|| invalid("unknown touchscreen page"))?;
        if data.pages.len() == 1 {
            return Err(invalid("a profile must keep at least one touchscreen page"));
        }
        data.pages.remove(index);
        self.lineage.note_removed(owner);
        if index < data.selected {
            data.selected -= 1;
        }
        data.selected = data.selected.min(data.pages.len() - 1);
        Ok(())
    }
    pub fn select_touchscreen_page(&mut self, profile: &str, owner: &str) -> bool {
        let Some(profile) = self.touchscreens.profiles.get_mut(profile) else {
            return false;
        };
        let Some(index) = profile.pages.iter().position(|page| page.name == owner) else {
            return false;
        };
        profile.selected = index;
        true
    }
    /// Match keypad navigation: no wrap at either boundary.
    pub fn step_touchscreen_page(&mut self, profile: &str, next: bool) -> bool {
        let Some(profile) = self.touchscreens.profiles.get_mut(profile) else {
            return false;
        };
        let index = if next {
            profile.selected.checked_add(1)
        } else {
            profile.selected.checked_sub(1)
        };
        let Some(index) = index.filter(|index| *index < profile.pages.len()) else {
            return false;
        };
        profile.selected = index;
        true
    }
    pub fn binding_layer(&self, layer: &str, trigger: &Trigger) -> Option<&Layer> {
        if trigger.belongs_to_touchscreen_page()
            && (!self.touchscreens.needs_dial_migration || trigger.is_touchscreen())
        {
            if let Some(page) = self.touchscreens.page(layer) {
                return Some(page);
            }
        }
        self.layers.get(layer)
    }
    pub(super) fn binding_layer_mut(
        &mut self,
        layer: &str,
        trigger: &Trigger,
    ) -> Option<&mut Layer> {
        if trigger.belongs_to_touchscreen_page()
            && (!self.touchscreens.needs_dial_migration || trigger.is_touchscreen())
            && self.touchscreens.page(layer).is_some()
        {
            return self.touchscreens.page_mut(layer);
        }
        self.layers.get_mut(layer)
    }
    pub fn binding(&self, layer: &str, trigger: &Trigger) -> Option<Action> {
        self.binding_layer(layer, trigger)?
            .bindings
            .get(trigger)
            .cloned()
    }
    /// Iterate all persistent configurations, including unselected touch pages.
    pub fn configurations(&self) -> impl Iterator<Item = &Layer> {
        self.layers.values().chain(self.touchscreens.all_pages())
    }
    pub fn has_configuration_owner(&self, owner: &str) -> bool {
        self.layers.contains_key(owner)
            || self.touchscreens.all_pages().any(|page| page.name == owner)
    }
    /// The configuration whose picture `target` shows on keypad page `layer`:
    /// the page itself for its keys (and for an information window without
    /// touch), else the profile's selected touchscreen page.
    pub fn artwork_owner<'a>(&'a self, layer: &'a str, target: ArtworkTarget) -> &'a str {
        if target.follows_touch_page(self.model) {
            self.touchscreen_owner(layer).unwrap_or(layer)
        } else {
            layer
        }
    }
}

fn next_owner(
    touchscreens: &Touchscreens,
    pending: &[Layer],
    layers: &BTreeMap<String, Layer>,
) -> io::Result<String> {
    (1..=MAX_LAYERS * MAX_PAGES + MAX_LAYERS)
        .map(|number| format!("@touchscreen:{number}"))
        .find(|name| {
            !layers.contains_key(name)
                && !touchscreens.all_pages().any(|page| &page.name == name)
                && !pending.iter().any(|page| &page.name == name)
        })
        .ok_or_else(|| invalid("touchscreen owner space exhausted"))
}
