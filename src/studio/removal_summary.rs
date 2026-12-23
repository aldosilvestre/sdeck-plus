//! The words of a delete confirmation (design/guided-overlays, `02-dialogs.html`): what a
//! removal takes, from its plan and the artwork on the pages that go. Not wired yet: the window
//! hands the three parts to `ui::destructive_confirmation`.

// TODO(T10 wiring): remove once the delete confirmations use it.
#![allow(dead_code)]

use sdeck_plus::{
    local_artwork::ArtworkContents,
    organization::{RemovalPlan, RemovalTarget},
};

/// What a delete confirmation says.
pub(crate) struct RemovalSummary {
    /// Names what goes.
    pub(crate) title: String,
    /// What goes with it, then that it cannot be undone.
    pub(crate) detail: String,
    /// The caption of the destructive button.
    pub(crate) action: &'static str,
}

/// The confirmation of `plan`; `artwork` is what [`RemovalPlan::owners`] show.
pub(crate) fn removal_summary(plan: &RemovalPlan, artwork: ArtworkContents) -> RemovalSummary {
    let (kind, action) = match plan.target {
        RemovalTarget::Page => ("page", "Delete page"),
        RemovalTarget::Folder => ("folder", "Delete folder"),
        RemovalTarget::Profile => ("profile", "Delete profile"),
    };
    let mut line = goes_with_it(plan, artwork);
    if plan.target == RemovalTarget::Folder {
        line.push_str(" Other pages' folders are kept.");
    }
    RemovalSummary {
        title: format!("Delete {kind} \u{201c}{}\u{201d}?", plan.name),
        detail: format!("{line}\n\nThis cannot be undone."),
        action,
    }
}

/// One sentence listing what goes besides the target itself: only what there is some of.
fn goes_with_it(plan: &RemovalPlan, artwork: ArtworkContents) -> String {
    let (itself_pages, itself_folders) = match plan.target {
        RemovalTarget::Page => (1, 0),
        RemovalTarget::Folder => (0, 1),
        RemovalTarget::Profile => (0, 0),
    };
    // Every profile has one touch page; only more than that is something the user made.
    let touch_pages = Some(plan.touch_pages.len()).filter(|count| *count > 1);
    let counted = [
        (
            plan.pages.len().saturating_sub(itself_pages),
            "page",
            "pages",
        ),
        (
            plan.folders.len().saturating_sub(itself_folders),
            "folder",
            "folders",
        ),
        (
            touch_pages.unwrap_or(0),
            "touchscreen page",
            "touchscreen pages",
        ),
        (plan.bindings + plan.touch_bindings, "binding", "bindings"),
        (artwork.pictures, "picture", "pictures"),
        (artwork.texts, "button text", "button texts"),
        (
            plan.live_info,
            "live information display",
            "live information displays",
        ),
        (
            plan.kept_rows,
            "setting from a newer version",
            "settings from a newer version",
        ),
        (plan.links, "link to it elsewhere", "links to it elsewhere"),
    ];
    let mut things = 0;
    let mut items = Vec::new();
    for (count, one, many) in counted {
        if count > 0 {
            things += count;
            items.push(format!("{count} {}", if count == 1 { one } else { many }));
        }
    }
    let named = [
        plan.emptied_profile
            .as_ref()
            .map(|profile| format!("the profile \u{201c}{profile}\u{201d}")),
        plan.focus_rule
            .as_ref()
            .map(|application| format!("its automatic switching rule for {application}")),
    ];
    for item in named.into_iter().flatten() {
        things += 1;
        items.push(item);
    }
    let list = match items.split_last() {
        None => return "This page is empty. Nothing else goes with it.".to_owned(),
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
    };
    let verb = if things == 1 { "goes" } else { "go" };
    let mut characters = list.chars();
    let first = characters.next().map(|first| first.to_ascii_uppercase());
    let list: String = first.into_iter().chain(characters).collect();
    format!("{list} {verb} with it.")
}
