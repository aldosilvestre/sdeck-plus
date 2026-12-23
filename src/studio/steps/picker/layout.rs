//! What the picker lists for a search and a chip: pure, so it is tested without a display.
use super::data::{Group, PickerData, PickerEntry};

/// How many entries "Suggested" shows.
pub(crate) const MAX_SUGGESTED: usize = 4;
/// How many entries "Recent" shows.
pub(crate) const MAX_RECENT: usize = 4;

/// A filter chip: "All", one per category, one for every plugin together, one for dial presets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Chip {
    All,
    Category(String),
    Plugins,
    DialPresets,
}

impl Chip {
    pub(crate) fn label(&self) -> &str {
        match self {
            Chip::All => "All",
            Chip::Category(name) => name,
            Chip::Plugins => "Plugins",
            Chip::DialPresets => "Dial presets",
        }
    }

    fn holds(&self, group: &Group) -> bool {
        match (self, group) {
            (Chip::All, _) => true,
            (Chip::Category(name), Group::Category(other)) => name == other,
            (Chip::Plugins, Group::Plugin(_)) | (Chip::DialPresets, Group::DialPresets) => true,
            _ => false,
        }
    }
}

/// The chips of `data`: "All", then one per group kind in the order the groups first appear.
pub(crate) fn chips(data: &PickerData) -> Vec<Chip> {
    let mut chips = vec![Chip::All];
    for entry in &data.entries {
        let chip = match &entry.group {
            Group::Category(name) => Chip::Category(name.clone()),
            Group::Plugin(_) => Chip::Plugins,
            Group::DialPresets => Chip::DialPresets,
        };
        if !chips.contains(&chip) {
            chips.push(chip);
        }
    }
    chips
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SectionKind {
    Suggested,
    Recent,
    /// A group (or a sub-group) of the data.
    Group,
    /// What a search found, best match first.
    Results,
}

/// One heading and the entries under it, as indexes into `PickerData::entries`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Section {
    pub(crate) kind: SectionKind,
    pub(crate) title: String,
    pub(crate) rows: Vec<usize>,
}

impl Section {
    /// Whether a row of this section names its group (the heading does not say it).
    pub(crate) fn shows_group(&self) -> bool {
        self.kind != SectionKind::Group
    }
}

/// The sections for `query` and `chip`.
///
/// Without a search, "All" lists Suggested, Recent and then every group whole; a chip lists its
/// groups. With a search, everything is one "Results" section, ordered by how well the entry
/// matches (a word of the name starts with every search word, then the name holds them, then the
/// group, detail or keywords do) and by position within a rank.
pub(crate) fn layout(data: &PickerData, query: &str, chip: &Chip) -> Vec<Section> {
    let words = search_words(query);
    if !words.is_empty() {
        let mut found: Vec<(u8, usize)> = data
            .entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| chip.holds(&entry.group))
            .filter_map(|(index, entry)| rank(entry, &words).map(|rank| (rank, index)))
            .collect();
        found.sort();
        if found.is_empty() {
            return Vec::new();
        }
        return vec![Section {
            kind: SectionKind::Results,
            title: "Results".to_owned(),
            rows: found.into_iter().map(|(_, index)| index).collect(),
        }];
    }
    // A dial's presets lead the whole list when the caller lists them first.
    let presets_first = data
        .entries
        .first()
        .is_some_and(|entry| entry.group == Group::DialPresets);
    let mut sections = if *chip == Chip::All && presets_first {
        groups(data, &Chip::DialPresets)
    } else {
        Vec::new()
    };
    let presets_listed = !sections.is_empty();
    if *chip == Chip::All {
        for (kind, title, ids, cap) in [
            (
                SectionKind::Suggested,
                "Suggested",
                &data.suggested,
                MAX_SUGGESTED,
            ),
            (SectionKind::Recent, "Recent", &data.recent, MAX_RECENT),
        ] {
            let mut rows = Vec::new();
            for id in ids {
                let found = data.entries.iter().position(|entry| entry.id == *id);
                if let Some(index) = found.filter(|index| !rows.contains(index)) {
                    rows.push(index);
                }
            }
            rows.truncate(cap);
            if !rows.is_empty() {
                sections.push(Section {
                    kind,
                    title: title.to_owned(),
                    rows,
                });
            }
        }
    }
    sections.extend(
        groups(data, chip)
            .into_iter()
            .filter(|section| !(presets_listed && section.title == Group::DialPresets.title())),
    );
    sections
}

/// The groups `chip` holds, each with its entries, in the order they first appear.
fn groups(data: &PickerData, chip: &Chip) -> Vec<Section> {
    let mut sections = Vec::new();
    let mut keys: Vec<(&Group, Option<&str>)> = Vec::new();
    for entry in data.entries.iter().filter(|entry| chip.holds(&entry.group)) {
        let key = (&entry.group, entry.subgroup.as_deref());
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    for (group, subgroup) in keys {
        let rows = data
            .entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.group == *group && entry.subgroup.as_deref() == subgroup)
            .map(|(index, _)| index)
            .collect();
        let title = match subgroup {
            Some(subgroup) => format!("{} · {subgroup}", group.title()),
            None => group.title().into_owned(),
        };
        sections.push(Section {
            kind: SectionKind::Group,
            title,
            rows,
        });
    }
    sections
}

fn search_words(query: &str) -> Vec<String> {
    query.split_whitespace().map(str::to_lowercase).collect()
}

/// How well `entry` matches every word: 0 best, `None` when a word matches nothing.
fn rank(entry: &PickerEntry, words: &[String]) -> Option<u8> {
    let label = entry.label.to_lowercase();
    let others: Vec<String> = std::iter::once(entry.group.title().to_lowercase())
        .chain(entry.subgroup.iter().map(|text| text.to_lowercase()))
        .chain(entry.detail.iter().map(|text| text.to_lowercase()))
        .chain(entry.keywords.iter().map(|text| text.to_lowercase()))
        .collect();
    let mut worst = 0;
    for word in words {
        let rank = if label
            .split(|c: char| !c.is_alphanumeric())
            .any(|part| part.starts_with(word.as_str()))
        {
            0
        } else if label.contains(word.as_str()) {
            1
        } else if others.iter().any(|text| text.contains(word.as_str())) {
            2
        } else {
            return None;
        };
        worst = worst.max(rank);
    }
    Some(worst)
}
