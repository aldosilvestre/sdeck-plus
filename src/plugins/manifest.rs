//! Plugin manifest model and validation. Parsing never touches the plugin executable.

mod preset;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeSet;

use super::PluginError;

pub use preset::{
    PluginPreset, PresetAction, PresetBounds, PresetDial, PresetKey, PresetSection, PresetSlot,
    PresetTouch, MAX_PRESETS,
};

/// Settings payload of one binding: field id -> JSON value.
pub type Settings = Map<String, Value>;

/// Wire protocol version spoken by this host.
pub const PROTOCOL_VERSION: u32 = 1;
/// Largest accepted `manifest.json`.
pub const MAX_MANIFEST_BYTES: u64 = 64 * 1024;
/// Largest serialized settings payload, matching the stored-action bound.
pub const MAX_SETTINGS_BYTES: usize = 4096;
/// Largest accepted default image file (`image` in the manifest or an action).
pub const MAX_IMAGE_BYTES: u64 = 4 * 1024 * 1024;
/// Accepted default image extensions, compared case-insensitively.
const IMAGE_EXTENSIONS: [&str; 4] = ["png", "jpg", "jpeg", "svg"];
const MAX_ACTIONS: usize = 32;
const MAX_FIELDS: usize = 16;
const MAX_TEXT_LENGTH: usize = 1024;
const DEFAULT_TEXT_LENGTH: usize = 256;
const MAX_REQUIREMENTS: usize = 16;
const MAX_VALUES: usize = 16;
/// Shortest and longest `refresh_seconds` of a value: how often the app asks again.
pub const MIN_REFRESH_SECONDS: u32 = 1;
pub const MAX_REFRESH_SECONDS: u32 = 3600;

/// Physical control kinds an action can be bound to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginControl {
    Key,
    DialTurn,
    DialPress,
    Touch,
}

/// One configuration form field.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum SettingField {
    Text {
        id: String,
        label: String,
        #[serde(default)]
        required: bool,
        #[serde(default = "default_text_length")]
        max_length: usize,
        #[serde(default)]
        default: Option<String>,
    },
    Integer {
        id: String,
        label: String,
        #[serde(default)]
        required: bool,
        min: i64,
        max: i64,
        #[serde(default)]
        default: Option<i64>,
    },
    Boolean {
        id: String,
        label: String,
        #[serde(default)]
        required: bool,
        #[serde(default)]
        default: Option<bool>,
    },
}

fn default_text_length() -> usize {
    DEFAULT_TEXT_LENGTH
}

impl SettingField {
    /// Key of the field inside the settings payload.
    pub fn id(&self) -> &str {
        match self {
            Self::Text { id, .. } | Self::Integer { id, .. } | Self::Boolean { id, .. } => id,
        }
    }

    /// Human readable label for forms.
    pub fn label(&self) -> &str {
        match self {
            Self::Text { label, .. }
            | Self::Integer { label, .. }
            | Self::Boolean { label, .. } => label,
        }
    }

    fn required(&self) -> bool {
        match self {
            Self::Text { required, .. }
            | Self::Integer { required, .. }
            | Self::Boolean { required, .. } => *required,
        }
    }

    fn default_value(&self) -> Option<Value> {
        match self {
            Self::Text { default, .. } => default.clone().map(Value::String),
            Self::Integer { default, .. } => default.map(Value::from),
            Self::Boolean { default, .. } => default.map(Value::Bool),
        }
    }

    fn validate_definition(&self) -> Result<(), String> {
        valid_id(self.id())?;
        valid_label(self.label())?;
        match self {
            Self::Text {
                max_length,
                default,
                ..
            } => {
                if *max_length == 0 || *max_length > MAX_TEXT_LENGTH {
                    return Err(format!(
                        "field `{}` max_length must be 1..={MAX_TEXT_LENGTH}",
                        self.id()
                    ));
                }
                if let Some(value) = default {
                    self.check_value(&Value::String(value.clone()))?;
                }
            }
            Self::Integer {
                min, max, default, ..
            } => {
                if min > max {
                    return Err(format!("field `{}` has min greater than max", self.id()));
                }
                if let Some(value) = default {
                    self.check_value(&Value::from(*value))?;
                }
            }
            Self::Boolean { .. } => {}
        }
        Ok(())
    }

    fn check_value(&self, value: &Value) -> Result<(), String> {
        let id = self.id();
        match (self, value) {
            (
                Self::Text {
                    required,
                    max_length,
                    ..
                },
                Value::String(text),
            ) => {
                if text.chars().count() > *max_length {
                    return Err(format!("field `{id}` exceeds {max_length} characters"));
                }
                if text.chars().any(char::is_control) {
                    return Err(format!("field `{id}` contains control characters"));
                }
                if *required && text.trim().is_empty() {
                    return Err(format!("field `{id}` is required"));
                }
                Ok(())
            }
            (Self::Integer { min, max, .. }, Value::Number(number)) => match number.as_i64() {
                Some(n) if (*min..=*max).contains(&n) => Ok(()),
                Some(_) => Err(format!("field `{id}` must be between {min} and {max}")),
                None => Err(format!("field `{id}` must be an integer")),
            },
            (Self::Boolean { .. }, Value::Bool(_)) => Ok(()),
            _ => Err(format!("field `{id}` has the wrong type")),
        }
    }
}

/// One action a plugin offers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PluginAction {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    pub controls: Vec<PluginControl>,
    #[serde(default)]
    pub settings: Vec<SettingField>,
    /// Id of a declared value this action displays; the host asks for it with a `query`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display: Option<String>,
    /// Default background image of controls bound to this action (plugin-relative path);
    /// overrides the plugin's `image`. User artwork always wins.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
}

/// A value a plugin can report (brightness, scene...), declared once and shown by actions or,
/// with its own `settings`, on its own.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PluginValue {
    pub id: String,
    pub label: String,
    /// How often, in seconds ([`MIN_REFRESH_SECONDS`]..=[`MAX_REFRESH_SECONDS`]), the app asks
    /// again while a control that shows this value is visible. Absent: asked only when the page
    /// is shown and after an action of the plugin finishes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh_seconds: Option<u32>,
    /// The form of a value that can be shown without an action. Absent: the value is reached
    /// only through an action's `display`; present (even empty): it can also be chosen on its
    /// own, with these settings (the same field rules as an action's).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<Vec<SettingField>>,
}

impl PluginValue {
    /// Whether the value can be chosen without an action.
    pub fn standalone(&self) -> bool {
        self.settings.is_some()
    }

    /// Validates `settings` against this value's own form, as
    /// [`PluginAction::validate_settings`] does for an action's. A value that is not standalone
    /// has no form, so it accepts no setting.
    pub fn validate_settings(&self, settings: &Settings) -> Result<Settings, PluginError> {
        validate_field_settings(self.settings.as_deref().unwrap_or(&[]), settings)
    }
}

/// Rejects unknown keys, wrong types and out-of-bound values of `settings` against `fields`, and
/// returns the payload with defaults filled in.
fn validate_field_settings(
    fields: &[SettingField],
    settings: &Settings,
) -> Result<Settings, PluginError> {
    let invalid = |message: String| PluginError::InvalidSettings(message);
    let field = |id: &str| fields.iter().find(|field| field.id() == id);
    if let Some(key) = settings.keys().find(|key| field(key).is_none()) {
        return Err(invalid(format!("unknown setting `{key}`")));
    }
    let mut normalized = Settings::new();
    for field in fields {
        match settings
            .get(field.id())
            .cloned()
            .or_else(|| field.default_value())
        {
            Some(value) => {
                field.check_value(&value).map_err(invalid)?;
                normalized.insert(field.id().to_owned(), value);
            }
            None if field.required() => {
                return Err(invalid(format!("field `{}` is required", field.id())));
            }
            None => {}
        }
    }
    let size = serde_json::to_vec(&normalized).map_or(usize::MAX, |bytes| bytes.len());
    if size > MAX_SETTINGS_BYTES {
        return Err(invalid(format!(
            "settings exceed the {MAX_SETTINGS_BYTES}-byte limit"
        )));
    }
    Ok(normalized)
}

/// At most [`MAX_FIELDS`] fields, each well defined, with unique ids. `owner` is how the
/// message names whose form this is (for example "action `send`").
fn validate_fields(owner: &str, id: &str, fields: &[SettingField]) -> Result<(), String> {
    if fields.len() > MAX_FIELDS {
        return Err(format!("{owner} has more than {MAX_FIELDS} fields"));
    }
    let mut field_ids = BTreeSet::new();
    for field in fields {
        field.validate_definition()?;
        if !field_ids.insert(field.id()) {
            return Err(format!("duplicate field id `{}` in `{id}`", field.id()));
        }
    }
    Ok(())
}

impl PluginAction {
    /// Validates `settings` against the form, rejecting unknown keys, wrong types and
    /// out-of-bound values, and returns the payload with defaults filled in.
    pub fn validate_settings(&self, settings: &Settings) -> Result<Settings, PluginError> {
        validate_field_settings(&self.settings, settings)
    }
}

/// What a declared requirement is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RequirementKind {
    /// An executable the plugin runs, looked up by bare name on `PATH`.
    Command,
    /// A system service, daemon or application the plugin talks to (informational).
    Service,
    /// A file the user provides and the plugin reads (informational).
    File,
}

impl RequirementKind {
    /// The manifest spelling, also used as the label in the sidebar.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Command => "command",
            Self::Service => "service",
            Self::File => "file",
        }
    }
}

/// One dependency a plugin declares. Declaring never installs or runs anything.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Requirement {
    pub kind: RequirementKind,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Informational text such as `>= 3.9`; never compared.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub optional: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

impl Requirement {
    fn validate(&self) -> Result<(), String> {
        let name = &self.name;
        if name.is_empty() || name.chars().count() > 64 || name.chars().any(char::is_control) {
            return Err("requirement names must be 1-64 printable characters".into());
        }
        let bare = name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._+-".contains(c));
        if self.kind == RequirementKind::Command && !bare {
            return Err(format!(
                "command requirement `{name}` must be a bare command name of [A-Za-z0-9._+-]"
            ));
        }
        let printable = |text: &str, limit: usize| {
            text.chars().count() <= limit && !text.chars().any(char::is_control)
        };
        if self
            .description
            .as_deref()
            .is_some_and(|text| !printable(text, 200))
        {
            return Err(format!(
                "requirement `{name}` description must be at most 200 printable characters"
            ));
        }
        if self
            .version
            .as_deref()
            .is_some_and(|text| !printable(text, 32))
        {
            return Err(format!(
                "requirement `{name}` version must be at most 32 printable characters"
            ));
        }
        Ok(())
    }
}

/// The `command` requirements that no `PATH` directory provides, in declaration order.
///
/// Only looks: for each absolute `PATH` entry it asks `std::fs::metadata` whether `<entry>/<name>`
/// is a regular file with an execute bit. Relative and empty entries are skipped, symlinks are
/// resolved the way `metadata` resolves them (so a link to an executable counts, a dangling link
/// does not), and nothing is ever executed or spawned. Optional requirements are included; the
/// caller decides how to present them.
pub fn missing_commands_in<'a>(
    requirements: &'a [Requirement],
    path: &std::ffi::OsStr,
) -> Vec<&'a Requirement> {
    use std::os::unix::fs::PermissionsExt;
    let dirs: Vec<std::path::PathBuf> = std::env::split_paths(path)
        .filter(|dir| dir.is_absolute())
        .collect();
    requirements
        .iter()
        .filter(|requirement| requirement.kind == RequirementKind::Command)
        .filter(|requirement| {
            !dirs.iter().any(|dir| {
                std::fs::metadata(dir.join(&requirement.name))
                    .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
            })
        })
        .collect()
}

/// [`missing_commands_in`] against the process `PATH` (nothing is missing-by-default: an unset
/// `PATH` finds nothing).
pub fn missing_commands(requirements: &[Requirement]) -> Vec<&Requirement> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    missing_commands_in(requirements, &path)
}

/// A validated `plugins/<id>/manifest.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PluginManifest {
    pub id: String,
    pub version: String,
    pub protocol_version: u32,
    pub name: String,
    /// Path relative to the plugin directory.
    pub executable: String,
    pub actions: Vec<PluginAction>,
    /// Declared dependencies; at most 16, shown in the sidebar and never installed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requirements: Vec<Requirement>,
    /// Declared display values; at most 16, answered by the `query` request.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub values: Vec<PluginValue>,
    /// Default background image of every action without its own `image` (plugin-relative path).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    /// Ready-made layouts of this plugin's own actions; at most [`MAX_PRESETS`], applied only by
    /// the user. Settings are validated and defaulted by [`Self::parse`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub presets: Vec<PluginPreset>,
}

impl PluginManifest {
    /// Parses and validates manifest bytes. Never launches anything.
    pub fn parse(bytes: &[u8]) -> Result<Self, PluginError> {
        if bytes.len() as u64 > MAX_MANIFEST_BYTES {
            return Err(PluginError::InvalidManifest(format!(
                "manifest exceeds {MAX_MANIFEST_BYTES} bytes"
            )));
        }
        let mut manifest: Self = serde_json::from_slice(bytes)
            .map_err(|error| PluginError::InvalidManifest(error.to_string()))?;
        manifest.validate().map_err(PluginError::InvalidManifest)?;
        manifest.presets = preset::normalized(&manifest).map_err(PluginError::InvalidManifest)?;
        Ok(manifest)
    }

    /// Looks an action up by id.
    pub fn action(&self, id: &str) -> Option<&PluginAction> {
        self.actions.iter().find(|action| action.id == id)
    }

    /// Looks a declared value up by id.
    pub fn value(&self, id: &str) -> Option<&PluginValue> {
        self.values.iter().find(|value| value.id == id)
    }

    /// Declared presets, in manifest order; empty when the manifest has none.
    pub fn presets(&self) -> &[PluginPreset] {
        &self.presets
    }

    /// Looks a preset up by id.
    pub fn preset(&self, id: &str) -> Option<&PluginPreset> {
        self.presets.iter().find(|preset| preset.id == id)
    }

    /// Plugin-relative default image of an action: its own `image`, else the plugin's.
    /// `None` for an unknown action or when neither declares one.
    pub fn image_for(&self, action_id: &str) -> Option<&str> {
        let action = self.action(action_id)?;
        action.image.as_deref().or(self.image.as_deref())
    }

    /// Every declared image path, plugin first, without duplicates.
    pub(super) fn images(&self) -> Vec<&str> {
        let mut seen = BTreeSet::new();
        self.image
            .iter()
            .chain(
                self.actions
                    .iter()
                    .filter_map(|action| action.image.as_ref()),
            )
            .map(String::as_str)
            .filter(|path| seen.insert(*path))
            .collect()
    }

    /// Declared `command` requirements not found on the process `PATH`.
    pub fn missing_commands(&self) -> Vec<&Requirement> {
        missing_commands(&self.requirements)
    }

    fn validate(&self) -> Result<(), String> {
        valid_id(&self.id)?;
        if self.protocol_version != PROTOCOL_VERSION {
            return Err(format!(
                "unsupported protocol_version {}",
                self.protocol_version
            ));
        }
        if self.version.is_empty()
            || self.version.len() > 32
            || self.version.chars().any(char::is_control)
        {
            return Err("version must be 1-32 printable characters".into());
        }
        valid_label(&self.name)?;
        valid_relative_path(&self.executable)?;
        if let Some(image) = &self.image {
            valid_image_path(image)?;
        }
        if self.actions.is_empty() || self.actions.len() > MAX_ACTIONS {
            return Err(format!("a plugin needs 1..={MAX_ACTIONS} actions"));
        }
        let mut action_ids = BTreeSet::new();
        for action in &self.actions {
            valid_id(&action.id)?;
            valid_label(&action.name)?;
            if let Some(image) = &action.image {
                valid_image_path(image)?;
            }
            if action
                .description
                .as_ref()
                .is_some_and(|text| text.chars().count() > 256)
            {
                return Err(format!(
                    "action `{}` description exceeds 256 characters",
                    action.id
                ));
            }
            if action.controls.is_empty() {
                return Err(format!("action `{}` supports no controls", action.id));
            }
            if action.settings.len() > MAX_FIELDS {
                return Err(format!(
                    "action `{}` has more than {MAX_FIELDS} fields",
                    action.id
                ));
            }
            if !action_ids.insert(action.id.as_str()) {
                return Err(format!("duplicate action id `{}`", action.id));
            }
            validate_fields(
                &format!("action `{}`", action.id),
                &action.id,
                &action.settings,
            )?;
        }
        if self.values.len() > MAX_VALUES {
            return Err(format!("more than {MAX_VALUES} values"));
        }
        let mut value_ids = BTreeSet::new();
        for value in &self.values {
            valid_id(&value.id)?;
            valid_label(&value.label)?;
            if !value_ids.insert(value.id.as_str()) {
                return Err(format!("duplicate value id `{}`", value.id));
            }
            if let Some(seconds) = value.refresh_seconds {
                if !(MIN_REFRESH_SECONDS..=MAX_REFRESH_SECONDS).contains(&seconds) {
                    return Err(format!(
                        "value `{}` refresh_seconds must be {MIN_REFRESH_SECONDS}..={MAX_REFRESH_SECONDS}",
                        value.id
                    ));
                }
            }
            if let Some(fields) = &value.settings {
                validate_fields(&format!("value `{}`", value.id), &value.id, fields)?;
            }
        }
        for action in &self.actions {
            if let Some(display) = &action.display {
                if !value_ids.contains(display.as_str()) {
                    return Err(format!(
                        "action `{}` displays undeclared value `{display}`",
                        action.id
                    ));
                }
            }
        }
        if self.requirements.len() > MAX_REQUIREMENTS {
            return Err(format!("more than {MAX_REQUIREMENTS} requirements"));
        }
        let mut seen = BTreeSet::new();
        for requirement in &self.requirements {
            requirement.validate()?;
            if !seen.insert((requirement.kind, requirement.name.as_str())) {
                return Err(format!(
                    "duplicate requirement {} `{}`",
                    requirement.kind.as_str(),
                    requirement.name
                ));
            }
        }
        Ok(())
    }
}

/// Plugin, action and field ids: 1-48 chars of `[a-z0-9_-]`, starting alphanumeric.
pub fn valid_id(id: &str) -> Result<(), String> {
    let mut chars = id.chars();
    let first_ok = chars
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    let rest_ok =
        chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_');
    if first_ok && rest_ok && id.len() <= 48 {
        Ok(())
    } else {
        Err(format!("invalid id `{id}`"))
    }
}

fn valid_label(text: &str) -> Result<(), String> {
    if text.trim().is_empty() || text.chars().count() > 64 || text.chars().any(char::is_control) {
        Err("names and labels must be 1-64 printable characters".into())
    } else {
        Ok(())
    }
}

/// Lexical check: only plain relative components, no `.`/`..`/absolute/NUL.
pub(super) fn valid_relative_path(path: &str) -> Result<(), String> {
    if plain_relative(path) {
        Ok(())
    } else {
        Err(format!("unsafe executable path `{path}`"))
    }
}

/// Lexical check of an `image` path: plain relative (like the executable) and a `.png`,
/// `.jpg`, `.jpeg` or `.svg` extension.
pub(super) fn valid_image_path(path: &str) -> Result<(), String> {
    if !plain_relative(path) {
        return Err(format!("unsafe image path `{path}`"));
    }
    let supported = std::path::Path::new(path)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            IMAGE_EXTENSIONS
                .iter()
                .any(|known| extension.eq_ignore_ascii_case(known))
        });
    if supported {
        Ok(())
    } else {
        Err(format!(
            "image `{path}` must be a .png, .jpg, .jpeg or .svg file"
        ))
    }
}

fn plain_relative(path: &str) -> bool {
    use std::path::{Component, Path};
    !path.is_empty()
        && path.len() <= 128
        && !path.contains('\0')
        && Path::new(path)
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
}
