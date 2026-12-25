//! What the "Add plugin" dialog says: check and install failures, the success message and the
//! notices shown before installing. `docs/plugin-sdk.html` quotes these (`tests/plugin_sdk.rs`).
use super::{callout, clean, MAX_LISTED_PROBLEMS, RUN_WARNING};
use crate::ui::overlay::Tone;
use gtk::Box as GtkBox;
use sdeck_plus::plugins::{InstallError, Installed, StageError, StagedPlugin};

/// Capitalised, ending in a full stop: library messages are lower-case fragments.
pub(super) fn sentence(text: &str) -> String {
    let cleaned = clean(text);
    let text = cleaned.trim();
    let mut chars = text.chars();
    let mut out: String = chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default();
    if !out.ends_with(['.', '!', '?', ':']) {
        out.push('.');
    }
    out
}

pub(super) fn format_size(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    let value = bytes as f64;
    if value < KIB {
        format!("{bytes} bytes")
    } else if value < KIB * KIB {
        format!("{:.1} KiB", value / KIB)
    } else {
        format!("{:.1} MiB", value / (KIB * KIB))
    }
}

/// A few safe lines of git's own complaint: no control characters, bounded.
fn git_excerpt(diagnostics: &str) -> String {
    diagnostics
        .lines()
        .map(clean)
        .map(|line| line.trim().chars().take(200).collect::<String>())
        .filter(|line| !line.is_empty())
        .take(3)
        .collect::<Vec<_>>()
        .join(" ")
}

/// Every [`StageError`] as readable sentences; cancelling says nothing.
pub(crate) fn stage_messages(error: &StageError) -> Vec<String> {
    match error {
        StageError::Source(message) => vec![sentence(message)],
        StageError::Invalid(problems) => {
            let mut lines =
                vec!["This does not follow the plugin format. Nothing was installed.".to_owned()];
            lines.extend(problems.iter().take(MAX_LISTED_PROBLEMS).map(|p| sentence(p)));
            if problems.len() > MAX_LISTED_PROBLEMS {
                lines.push(format!(
                    "And {} more problems.",
                    problems.len() - MAX_LISTED_PROBLEMS
                ));
            }
            lines
        }
        StageError::GitMissing(_) => vec![
            "Repository addresses need git, and git could not be started. Install git, or choose a folder on this computer instead."
                .to_owned(),
        ],
        StageError::GitFailed {
            status,
            diagnostics,
        } => {
            let head = match status {
                Some(code) => format!(
                    "The repository could not be downloaded: git failed with exit status {code}. Check the address and that the repository is public."
                ),
                None => "The download was stopped before git finished.".to_owned(),
            };
            let excerpt = git_excerpt(diagnostics);
            if excerpt.is_empty() {
                vec![head]
            } else {
                vec![head, sentence(&format!("git said: {excerpt}"))]
            }
        }
        StageError::DeadlineExceeded(limit) => vec![format!(
            "Downloading took longer than {} seconds and was stopped. Check the address and your connection, or choose a folder instead.",
            limit.as_secs().max(1)
        )],
        StageError::TooLarge { limit } => vec![format!(
            "The repository is larger than {}, more than a plugin may be, so the download was stopped.",
            format_size(*limit)
        )],
        StageError::Cancelled => Vec::new(),
        StageError::BadCommit(_) => vec![
            "Git reported an unexpected version for the downloaded repository, so it was not used."
                .to_owned(),
        ],
        StageError::Io(message) => vec![format!(
            "Could not prepare the plugin: {}",
            sentence(message)
        )],
    }
}

/// Every [`InstallError`] except `AlreadyInstalled` (which flips the dialog to Replace).
pub(crate) fn install_messages(error: &InstallError) -> Vec<String> {
    match error {
        InstallError::AlreadyInstalled { id, .. } => vec![format!(
            "A plugin with the id \"{id}\" is already installed."
        )],
        InstallError::InvalidState(message) => vec![format!(
            "The enabled-plugins file cannot be read ({message}), so nothing was changed. Repair or remove plugins.json and try again."
        )],
        InstallError::Io(message) => vec![format!(
            "Could not install the plugin: {}",
            sentence(message)
        )],
    }
}

pub(super) fn success_message(staged: &StagedPlugin, done: &Installed) -> String {
    let preview = staged.preview();
    let (name, version) = (clean(&preview.name), clean(&done.version));
    match (done.replaced, done.disabled) {
        (true, true) => format!(
            "Installed {name} {version}, replacing the previous version. The plugin was disabled: enable it again under Plugins."
        ),
        (true, false) => format!(
            "Installed {name} {version}, replacing the previous version. It is disabled: enable it under Plugins."
        ),
        (false, _) => format!(
            "Installed {name} {version}. It is disabled: enable it under Plugins."
        ),
    }
}

/// What installing does, to stay in view: the replace notice and the run warning; `short` keeps
/// each on one line.
pub(super) fn notices(installed: Option<&Option<String>>, short: bool) -> Vec<GtkBox> {
    let mut notices = Vec::new();
    if let Some(version) = installed {
        let current = version
            .as_deref()
            .map_or_else(String::new, |version| format!(" (version {version})"));
        let brief = version.as_deref().map_or_else(
            || "It is already installed.".to_owned(),
            |version| format!("Version {version} is installed."),
        );
        notices.push(callout(
            Tone::Info,
            "Replacing disables the plugin",
            &format!(
                "This plugin is already installed{current}. Replacing it swaps in the files above and disables it until you enable it again under Plugins."
            ),
            short.then_some(brief.as_str()),
        ));
    }
    notices.push(callout(
        Tone::Warning,
        "Runs as your user, not as administrator",
        RUN_WARNING,
        short.then_some("Read its code before you enable it."),
    ));
    notices
}
