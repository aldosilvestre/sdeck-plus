//! What the sidebar asks the window to do. The component never touches a store: it reports the
//! user's intent and shows whatever the next `update` says.

use sdeck_plus::device_model::DeviceModel;

/// One thing the user asked for in the sidebar or its footer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SidebarIntent {
    /// Show the page with this layer key.
    SelectPage {
        key: String,
    },
    /// Show a profile that is not the current one (the window picks its page).
    SelectProfile {
        profile: String,
    },
    /// A new page in the folder that holds the page `beside` (top level for a top-level page).
    NewPage {
        profile: String,
        beside: String,
    },
    /// A new folder hanging from this page.
    NewFolder {
        page: String,
    },
    RenamePage {
        key: String,
    },
    DeletePage {
        key: String,
    },
    /// Rename the folder `name` that hangs from `page`.
    RenameFolder {
        page: String,
        name: String,
    },
    /// Delete the folder `name` that hangs from `page`.
    DeleteFolder {
        page: String,
        name: String,
    },
    /// Save "Open folder `name`" on the selected control of the shown page, without opening it.
    /// `page` is the shown page the folder hangs from.
    LinkFolder {
        page: String,
        name: String,
    },
    NewProfile,
    /// Edit the profile's application rule.
    EditFocusRule {
        profile: String,
    },
    DeleteProfile {
        profile: String,
    },
    AddPlugin,
    UpdatePlugins,
    /// Enable, details, remove and presets of the installed plugins.
    ManagePlugins,
    OpenObsSettings,
    /// Configure another connected model.
    SelectDevice(&'static DeviceModel),
}
