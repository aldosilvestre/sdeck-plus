//! Why a typed folder name cannot be used, for the New folder and Rename folder forms.

use sdeck_plus::organization::NavigationAction;

pub(super) const DUPLICATE: &str = "A folder with this name already exists";

/// Why a typed folder name cannot be used. `Blank` shows no message.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum NameProblem {
    Blank,
    Message(String),
}

/// Validate a trimmed folder name against the page's existing folders.
/// `current` is the folder being renamed, which may keep its own name.
pub(super) fn check_name(
    name: &str,
    existing: &[String],
    current: Option<&str>,
) -> Result<(), NameProblem> {
    if name.is_empty() {
        return Err(NameProblem::Blank);
    }
    if let Err(error) = NavigationAction::OpenFolder(name.to_owned()).validate() {
        return Err(NameProblem::Message(sentence(&error.to_string())));
    }
    if current != Some(name) && existing.iter().any(|folder| folder == name) {
        return Err(NameProblem::Message(DUPLICATE.into()));
    }
    Ok(())
}

/// [`check_name`] of what was typed, as a name form shows it: `None` says nothing.
pub(super) fn refusal(
    typed: &str,
    existing: &[String],
    current: Option<&str>,
) -> Result<(), Option<String>> {
    check_name(typed.trim(), existing, current).map_err(|problem| match problem {
        NameProblem::Blank => None,
        NameProblem::Message(message) => Some(message),
    })
}

fn sentence(message: &str) -> String {
    let mut chars = message.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_names_are_checked_before_submitting() {
        let existing = vec!["Studio".to_owned()];
        assert_eq!(check_name("", &existing, None), Err(NameProblem::Blank));
        assert_eq!(
            check_name("Studio", &existing, None),
            Err(NameProblem::Message(DUPLICATE.into()))
        );
        assert_eq!(check_name("Studio", &existing, Some("Studio")), Ok(()));
        assert!(matches!(
            check_name("a/b", &existing, None),
            Err(NameProblem::Message(message)) if message.starts_with("Folder names")
        ));
        assert_eq!(check_name("Tools", &existing, None), Ok(()));
    }

    #[test]
    fn a_form_hears_nothing_about_a_blank_name_and_reads_it_trimmed() {
        let existing = vec!["Studio".to_owned()];
        assert_eq!(refusal("   ", &existing, None), Err(None));
        assert_eq!(
            refusal(" Studio ", &existing, None),
            Err(Some(DUPLICATE.into()))
        );
        assert_eq!(refusal(" Tools ", &existing, None), Ok(()));
    }
}
