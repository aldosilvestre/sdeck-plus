//! The plain data an [`super::ActionPicker`] is fed: nothing here knows a store, a plugin host or
//! a device, so the same list serves keys, dials and tests.
use std::{borrow::Cow, rc::Rc};

/// What an entry's icon is: nothing, a themed icon, or a widget the caller builds (a binding
/// icon, a plugin's monogram). The factory runs once per row each time the list is laid out.
#[derive(Clone, Default)]
pub(crate) enum EntryIcon {
    #[default]
    None,
    #[allow(dead_code)] // for a caller with a themed icon; the window paints binding icons
    Named(String),
    Widget(Rc<dyn Fn() -> gtk::Widget>),
}

/// The colour family of an entry's icon, the same as in the Action library.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum EntryTone {
    /// The accent colour: Basic, Organization and everything else.
    #[default]
    Default,
    Media,
    System,
    Obs,
    Device,
}

impl EntryTone {
    /// The style class that colours the icon; none for the accent.
    pub(super) fn class(self) -> Option<&'static str> {
        match self {
            EntryTone::Default => None,
            EntryTone::Media => Some("picker-tone-media"),
            EntryTone::System => Some("picker-tone-system"),
            EntryTone::Obs => Some("picker-tone-obs"),
            EntryTone::Device => Some("picker-tone-device"),
        }
    }
}

/// Whether an entry can be chosen for the control being edited.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum Availability {
    #[default]
    Enabled,
    /// Shown, dimmed, with the reason under its name; choosing it does nothing.
    Disabled(String),
}

/// Where an entry sits in the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Group {
    /// A built-in category ("Basic", "Multimedia"): its name is its heading and its chip.
    Category(String),
    /// An action of an installed plugin: one heading per plugin, all under the "Plugins" chip.
    Plugin(String),
    /// A dial preset: the "Dial presets" heading and chip.
    DialPresets,
}

impl Group {
    /// The heading of the group, and what a row shows as its hint where headings are not shown.
    pub(crate) fn title(&self) -> Cow<'_, str> {
        match self {
            Group::Category(name) => Cow::Borrowed(name),
            Group::Plugin(name) => Cow::Owned(format!("Plugin · {name}")),
            Group::DialPresets => Cow::Borrowed("Dial presets"),
        }
    }
}

/// One choosable thing: an action, a plugin action or a dial preset.
#[derive(Clone)]
pub(crate) struct PickerEntry {
    /// What the caller recognises the entry by; it is what a choice reports.
    pub(crate) id: String,
    pub(crate) label: String,
    /// A second line under the name (a preset's summary); a disabled entry shows its reason
    /// there instead.
    pub(crate) detail: Option<String>,
    pub(crate) group: Group,
    /// A sub-heading inside the group ("Output (speakers, headphones)").
    pub(crate) subgroup: Option<String>,
    pub(crate) icon: EntryIcon,
    pub(crate) tone: EntryTone,
    /// Extra words the search matches besides the label, the group and the detail.
    pub(crate) keywords: Vec<String>,
    pub(crate) availability: Availability,
}

impl PickerEntry {
    pub(crate) fn new(id: impl Into<String>, label: impl Into<String>, group: Group) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            detail: None,
            group,
            subgroup: None,
            icon: EntryIcon::None,
            tone: EntryTone::Default,
            keywords: Vec::new(),
            availability: Availability::Enabled,
        }
    }

    pub(crate) fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub(crate) fn subgroup(mut self, subgroup: impl Into<String>) -> Self {
        self.subgroup = Some(subgroup.into());
        self
    }

    pub(crate) fn icon(mut self, icon: EntryIcon) -> Self {
        self.icon = icon;
        self
    }

    pub(crate) fn tone(mut self, tone: EntryTone) -> Self {
        self.tone = tone;
        self
    }

    #[cfg(test)]
    pub(crate) fn keywords<S: Into<String>>(mut self, words: impl IntoIterator<Item = S>) -> Self {
        self.keywords = words.into_iter().map(Into::into).collect();
        self
    }

    pub(crate) fn disabled(mut self, reason: impl Into<String>) -> Self {
        self.availability = Availability::Disabled(reason.into());
        self
    }

    pub(crate) fn is_enabled(&self) -> bool {
        self.availability == Availability::Enabled
    }

    /// Why the entry cannot be chosen, when it cannot.
    pub(crate) fn reason(&self) -> Option<&str> {
        match &self.availability {
            Availability::Enabled => None,
            Availability::Disabled(reason) => Some(reason),
        }
    }
}

/// Everything the picker lists. Entries appear grouped in the order their groups first appear
/// here, so the caller decides the order (categories, then plugins, then dial presets, or a
/// dial's presets first).
#[derive(Clone, Default)]
pub(crate) struct PickerData {
    pub(crate) entries: Vec<PickerEntry>,
    /// Ids offered first, under "Suggested" (what fits the selected control). Unknown ids are
    /// left out.
    pub(crate) suggested: Vec<String>,
    /// Ids chosen lately, under "Recent", newest first. Unknown ids are left out.
    pub(crate) recent: Vec<String>,
}

/// Starts a drag of the entry with this id: the content to drop, or `None` when it cannot be
/// dragged. The caller decides what a drop means.
pub(crate) type DragProvider = Rc<dyn Fn(&str) -> Option<gtk::gdk::ContentProvider>>;
