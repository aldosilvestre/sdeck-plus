//! The commands of a row and of the header's New menu: what each says, and the intent it sends.

use super::{model::NodeData, Emit, SidebarIntent};
use crate::ui;
use gtk::{prelude::*, Box as GtkBox, Label};
use sdeck_plus::layers::DEFAULT_LAYER;

/// A shortcut a command answers to on the focused row, with the hint the menu shows.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Shortcut {
    Rename,
    Delete,
}

impl Shortcut {
    fn hint(self) -> &'static str {
        match self {
            Self::Rename => "F2",
            Self::Delete => "Del",
        }
    }
}

/// The control a folder link would be saved on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum LinkTarget {
    /// The selected control of the shown page, in words: "Key 1".
    Control(String),
    /// Nothing can be linked, and why.
    Unavailable(&'static str),
}

pub(super) struct Command {
    icon: &'static str,
    caption: String,
    /// `None` when it cannot be done here; `note` then says why.
    pub(super) intent: Option<SidebarIntent>,
    note: Option<&'static str>,
    /// What the command does, under a row that can be used.
    detail: Option<&'static str>,
    /// What the row's tooltip says.
    pub(super) tooltip: Option<String>,
    pub(super) shortcut: Option<Shortcut>,
    destructive: bool,
}

impl Command {
    fn new(icon: &'static str, caption: impl Into<String>, intent: SidebarIntent) -> Self {
        Self {
            icon,
            caption: caption.into(),
            intent: Some(intent),
            note: None,
            detail: None,
            tooltip: None,
            shortcut: None,
            destructive: false,
        }
    }

    fn rename(caption: &str, intent: SidebarIntent) -> Self {
        Self {
            shortcut: Some(Shortcut::Rename),
            ..Self::new("document-edit-symbolic", caption, intent)
        }
    }

    fn delete(caption: impl Into<String>, intent: SidebarIntent) -> Self {
        Self {
            shortcut: Some(Shortcut::Delete),
            destructive: true,
            ..Self::new("user-trash-symbolic", caption, intent)
        }
    }

    fn unless(mut self, refused: bool, note: &'static str) -> Self {
        if refused {
            self.intent = None;
            self.note = Some(note);
        }
        self
    }
}

const NO_OWNER: &str = "This folder has no parent page.";
/// Why a folder of another page cannot be linked: the link opens a folder of the page it is on.
const OTHER_PAGE: &str = "Open its page to link it.";
const LINKS: &str = "Saves navigation on it without opening the folder.";

/// What the menu says it acts on: "Page Streaming".
pub(super) fn context(data: &NodeData) -> String {
    let subject = data.subject();
    let mut characters = subject.chars();
    characters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(characters).collect()
    })
}

/// Saving "open this folder" on the selected control, for the folder `name` that hangs from
/// `owner` while the page `shown` is on screen.
fn link(owner: Option<&str>, name: &str, target: &LinkTarget, shown: &str) -> Command {
    let caption = match target {
        LinkTarget::Control(control) => format!("Link to {control}"),
        LinkTarget::Unavailable(_) => "Link to the selected control".to_owned(),
    };
    let mut command = Command::new(
        "sdeck-link-symbolic",
        caption,
        SidebarIntent::LinkFolder {
            page: owner.unwrap_or_default().to_owned(),
            name: name.to_owned(),
        },
    );
    command.detail = Some(LINKS);
    match (owner, target) {
        // Rename's and Delete's one note already says why.
        (None, _) => command.intent = None,
        (Some(owner), _) if owner != shown => {
            command = command.unless(true, OTHER_PAGE);
        }
        (Some(_), LinkTarget::Unavailable(why)) => command = command.unless(true, why),
        (Some(_), LinkTarget::Control(_)) => {}
    }
    command
}

/// The commands of a row while the page `shown` is on screen and `target` is the control a
/// folder link would go to. A folder without a parent page cannot be linked, renamed or
/// deleted, because the app edits a folder through its page.
pub(super) fn commands(data: &NodeData, target: &LinkTarget, shown: &str) -> Vec<Command> {
    match data {
        NodeData::Profile { name, is_base, .. } => vec![
            Command::new(
                "view-app-grid-symbolic",
                "Automatic switching…",
                SidebarIntent::EditFocusRule {
                    profile: name.clone(),
                },
            )
            .unless(*is_base, "Base has no application rule."),
            Command::delete(
                "Delete profile…",
                SidebarIntent::DeleteProfile {
                    profile: name.clone(),
                },
            )
            .unless(*is_base, "Base cannot be deleted."),
        ],
        NodeData::Page { key, .. } => vec![
            Command::rename(
                "Rename page…",
                SidebarIntent::RenamePage { key: key.clone() },
            ),
            Command::new(
                "folder-new-symbolic",
                "New folder on this page…",
                SidebarIntent::NewFolder { page: key.clone() },
            ),
            Command::delete(
                "Delete page…",
                SidebarIntent::DeletePage { key: key.clone() },
            )
            .unless(key == DEFAULT_LAYER, "The Base page cannot be deleted."),
        ],
        NodeData::Folder {
            profile,
            owner,
            name,
            entry,
            ..
        } => {
            let page = owner.clone().unwrap_or_default();
            let mut rename = Command::rename(
                "Rename folder…",
                SidebarIntent::RenameFolder {
                    page: page.clone(),
                    name: name.clone(),
                },
            );
            // One note for both refused commands.
            if owner.is_none() {
                rename.intent = None;
            }
            vec![
                Command::new(
                    "folder-open-symbolic",
                    "Open folder",
                    SidebarIntent::SelectPage { key: entry.clone() },
                ),
                link(owner.as_deref(), name, target, shown),
                rename,
                Command::new(
                    "document-new-symbolic",
                    "New page in folder",
                    SidebarIntent::NewPage {
                        profile: profile.clone(),
                        beside: entry.clone(),
                    },
                ),
                Command::delete(
                    "Delete folder…",
                    SidebarIntent::DeleteFolder {
                        page,
                        name: name.clone(),
                    },
                )
                .unless(owner.is_none(), NO_OWNER),
            ]
        }
        NodeData::NewPage { .. } => Vec::new(),
    }
}

/// The header's New menu. `place` is the current profile, the page a new top-level page goes
/// beside and the active page, which a new folder hangs from.
pub(super) fn additions(place: Option<(&str, &str, &str)>, new_profile: &str) -> Vec<Command> {
    let mut profile = Command::new(
        "contact-new-symbolic",
        "New profile…",
        SidebarIntent::NewProfile,
    );
    profile.tooltip = Some(new_profile.to_owned()).filter(|text| !text.is_empty());
    let mut commands = vec![profile];
    if let Some((profile, beside, active)) = place {
        commands.push(Command::new(
            "folder-new-symbolic",
            "New folder…",
            SidebarIntent::NewFolder {
                page: active.to_owned(),
            },
        ));
        commands.push(Command::new(
            "document-new-symbolic",
            format!("New page in {profile}"),
            SidebarIntent::NewPage {
                profile: profile.to_owned(),
                beside: beside.to_owned(),
            },
        ));
    }
    commands
}

/// The key of a command, at the end of its row. (`ui::add_key_hint` only reaches a button with a
/// plain label, not a command row's icon and caption.)
fn add_hint(row: &gtk::Button, hint: &str) {
    let Some(content) = row.child().and_downcast::<GtkBox>() else {
        return;
    };
    content.set_halign(gtk::Align::Fill);
    let key = Label::new(Some(hint));
    key.add_css_class("key-hint");
    key.set_hexpand(true);
    key.set_halign(gtk::Align::End);
    content.append(&key);
}

/// The app's compact command menu over `commands`, the destructive one under a hairline, below
/// the line naming what they act on.
pub(super) fn popover(context: Option<&str>, commands: Vec<Command>, emit: &Emit) -> gtk::Popover {
    let rows: Vec<(gtk::Button, Command)> = commands
        .into_iter()
        .map(|command| {
            let row = ui::command_row(command.icon, &command.caption);
            if command.destructive {
                row.add_css_class("destructive");
            }
            if let Some(shortcut) = command.shortcut {
                add_hint(&row, shortcut.hint());
            }
            row.set_sensitive(command.intent.is_some());
            if let Some(tooltip) = &command.tooltip {
                row.set_tooltip_text(Some(tooltip));
                row.update_property(&[gtk::accessible::Property::Description(tooltip)]);
            }
            (row, command)
        })
        .collect();
    let part = |destructive: bool| -> Vec<gtk::Button> {
        rows.iter()
            .filter(|(_, command)| command.destructive == destructive)
            .map(|(row, _)| row.clone())
            .collect()
    };
    let (plain, destructive) = (part(false), part(true));
    let sections: Vec<&[gtk::Button]> = [&plain, &destructive]
        .into_iter()
        .filter(|section| !section.is_empty())
        .map(Vec::as_slice)
        .collect();
    let popover = ui::command_menu_sections(&sections);
    popover.set_halign(gtk::Align::Center);
    let list = popover.child().and_downcast::<GtkBox>();
    if let (Some(list), Some(context)) = (&list, context) {
        let label = Label::new(Some(context));
        label.set_xalign(0.0);
        label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        label.set_max_width_chars(28);
        label.add_css_class("overlay-context");
        list.prepend(&label);
    }
    for (row, command) in rows {
        let below = match (command.note, command.detail) {
            (Some(note), _) => Some((note, "sidebar-menu-note")),
            (None, detail) => detail
                .filter(|_| command.intent.is_some())
                .map(|detail| (detail, "sidebar-menu-detail")),
        };
        if let (Some(list), Some((text, class))) = (&list, below) {
            let label = ui::helper(text);
            label.add_css_class(class);
            list.insert_child_after(&label, Some(&row));
        }
        let Some(intent) = command.intent else {
            continue;
        };
        let (emit, popover) = (emit.clone(), popover.downgrade());
        row.connect_clicked(move |_| {
            // Closed first: the intent may rebuild the row the menu belongs to.
            if let Some(popover) = popover.upgrade() {
                popover.popdown();
            }
            emit(intent.clone());
        });
    }
    popover
}
