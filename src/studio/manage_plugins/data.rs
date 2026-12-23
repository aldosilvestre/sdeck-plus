//! What [`super::ManagePlugins`] is fed and what it reports. Plain values only: the window reads
//! the registry, looks commands up and plans presets; the component just shows the result.

use sdeck_plus::plugins::Requirement;

/// Everything the popover shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct PluginsData {
    /// The installed plugins, in the order to list them.
    pub(crate) plugins: Vec<PluginEntry>,
    /// What is wrong with the enabled state itself (an unusable `plugins.json`), in words.
    pub(crate) problems: Vec<String>,
    /// The plugin folders that could not be loaded.
    pub(crate) skipped: Vec<SkippedFolder>,
    /// The plugins folder, when one is loaded.
    pub(crate) root: Option<String>,
    /// Whether this session can remove plugins.
    pub(crate) removable: bool,
}

/// One installed plugin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PluginEntry {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) version: String,
    pub(crate) enabled: bool,
    /// Its folder under the plugins folder.
    pub(crate) folder: Option<String>,
    /// Its config folder, when something is there.
    pub(crate) config_folder: Option<String>,
    pub(crate) requirements: Vec<RequirementEntry>,
    /// Its ready-made layouts; empty when this session cannot apply any.
    pub(crate) presets: Vec<PresetEntry>,
}

impl PluginEntry {
    /// Whether a command it cannot do without was not found.
    pub(crate) fn lacks_a_required_command(&self) -> bool {
        self.requirements
            .iter()
            .any(|entry| entry.missing && !entry.requirement.optional)
    }
}

/// A declared requirement and whether its command was looked up and not found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RequirementEntry {
    pub(crate) requirement: Requirement,
    /// Only commands are looked up: always `false` for the other kinds.
    pub(crate) missing: bool,
}

/// One preset of a plugin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PresetEntry {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) description: Option<String>,
    pub(crate) outcome: PresetOutcome,
    /// One line per merge and per binding, such as "Key 1: Mute".
    pub(crate) binds: Vec<String>,
}

/// What applying a preset would do now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PresetOutcome {
    /// The sentence saying what is created.
    Creates(String),
    /// The model lacks a control the preset needs: permanent, and said in `reason`.
    Lacks { model: String, reason: String },
    /// It cannot be planned now, and why.
    Failed(String),
}

/// A plugin folder that could not be loaded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SkippedFolder {
    pub(crate) folder: String,
    pub(crate) reason: String,
}

/// What the user asked for. The component changes nothing itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PluginIntent {
    /// Turn a plugin on or off; answer with fresh data.
    SetEnabled { id: String, enabled: bool },
    /// Create the pages of a preset. The preset page was the confirmation.
    ApplyPreset { plugin: String, preset: String },
    /// Open the Add plugin window.
    AddPlugin,
    /// Read the plugins folder again.
    UpdatePlugins,
    /// Ask to remove a plugin: the window opens its confirmation.
    Remove { id: String },
}

/// What the window is doing with the list, or how it ended.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum Activity {
    #[default]
    Idle,
    /// Update plugins is reading the folder again.
    Updating,
    /// The window has no such sentence to say yet: the old Update button said nothing.
    #[cfg_attr(not(test), allow(dead_code))]
    Succeeded(String),
    Failed(String),
}
