//! The words of a delete confirmation (design/guided-overlays, decisions): the title names what
//! goes, one line lists what goes with it, and an empty page says so. No widgets and no display.

use crate::studio::removal_summary::{removal_summary, RemovalSummary};
use sdeck_plus::{
    local_artwork::ArtworkContents,
    organization::{RemovalPlan, RemovalTarget, RemovedPage},
};

use RemovalTarget::{Folder, Page, Profile};

const NOTHING: ArtworkContents = ArtworkContents {
    pictures: 0,
    texts: 0,
};

/// A plan that takes `pages` pages and nothing else.
fn plan(target: RemovalTarget, name: &str, pages: usize) -> RemovalPlan {
    RemovalPlan {
        target,
        name: name.into(),
        pages: (1..=pages)
            .map(|number| RemovedPage {
                key: format!("key {number}"),
                name: format!("Page {number}"),
            })
            .collect(),
        folders: Vec::new(),
        bindings: 0,
        touch_pages: Vec::new(),
        touch_bindings: 0,
        live_info: 0,
        kept_rows: 0,
        emptied_profile: None,
        focus_rule: None,
        links: 0,
    }
}

fn names(count: usize) -> Vec<String> {
    (1..=count).map(|number| format!("Name {number}")).collect()
}

fn artwork(pictures: usize, texts: usize) -> ArtworkContents {
    ArtworkContents { pictures, texts }
}

/// The detail under the title: the line, then the warning.
fn detail(line: &str) -> String {
    format!("{line}\n\nThis cannot be undone.")
}

fn said(plan: &RemovalPlan, artwork: ArtworkContents) -> String {
    removal_summary(plan, artwork).detail
}

#[test]
fn the_title_and_the_button_name_what_goes() {
    for (target, name, title, action) in [
        (
            Page,
            "Streaming",
            "Delete page \u{201c}Streaming\u{201d}?",
            "Delete page",
        ),
        (
            Folder,
            "Audio mix",
            "Delete folder \u{201c}Audio mix\u{201d}?",
            "Delete folder",
        ),
        (
            Profile,
            "OBS",
            "Delete profile \u{201c}OBS\u{201d}?",
            "Delete profile",
        ),
    ] {
        let RemovalSummary {
            title: got_title,
            action: got_action,
            ..
        } = removal_summary(&plan(target, name, 1), NOTHING);

        assert_eq!((got_title.as_str(), got_action), (title, action));
    }
}

#[test]
fn an_empty_page_says_so() {
    assert_eq!(
        said(&plan(Page, "Streaming", 1), NOTHING),
        detail("This page is empty. Nothing else goes with it.")
    );
}

#[test]
fn a_page_holding_only_artwork_is_not_called_empty() {
    let page = plan(Page, "Streaming", 1);
    for (held, line) in [
        (artwork(1, 0), "1 picture goes with it."),
        (artwork(2, 0), "2 pictures go with it."),
        (artwork(0, 1), "1 button text goes with it."),
        (artwork(0, 2), "2 button texts go with it."),
        (artwork(1, 1), "1 picture and 1 button text go with it."),
    ] {
        assert_eq!(said(&page, held), detail(line));
    }
}

/// A page plan that takes `count` of everything besides the page itself.
fn full(count: usize) -> RemovalPlan {
    RemovalPlan {
        folders: names(count),
        bindings: count,
        live_info: count,
        kept_rows: count,
        links: count,
        ..plan(Page, "Streaming", count + 1)
    }
}

#[test]
fn every_kind_of_content_is_listed_once_with_its_plural() {
    assert_eq!(
        said(&full(2), artwork(2, 2)),
        detail(
            "2 pages, 2 folders, 2 bindings, 2 pictures, 2 button texts, \
             2 live information displays, 2 settings from a newer version and \
             2 links to it elsewhere go with it."
        )
    );
    assert_eq!(
        said(&full(1), artwork(1, 1)),
        detail(
            "1 page, 1 folder, 1 binding, 1 picture, 1 button text, \
             1 live information display, 1 setting from a newer version and \
             1 link to it elsewhere go with it."
        )
    );
}

#[test]
fn one_thing_alone_goes_and_several_go() {
    let page = plan(Page, "Streaming", 1);
    for (plan, line) in [
        (
            RemovalPlan {
                bindings: 1,
                ..page.clone()
            },
            "1 binding goes with it.",
        ),
        (
            RemovalPlan {
                bindings: 2,
                ..page.clone()
            },
            "2 bindings go with it.",
        ),
        (
            RemovalPlan {
                live_info: 1,
                ..page.clone()
            },
            "1 live information display goes with it.",
        ),
        (
            RemovalPlan {
                kept_rows: 1,
                ..page.clone()
            },
            "1 setting from a newer version goes with it.",
        ),
        (
            RemovalPlan {
                links: 1,
                ..page.clone()
            },
            "1 link to it elsewhere goes with it.",
        ),
    ] {
        assert_eq!(said(&plan, NOTHING), detail(line));
    }
}

#[test]
fn touch_controls_count_as_bindings() {
    let plan = RemovalPlan {
        bindings: 1,
        touch_bindings: 2,
        ..plan(Profile, "OBS", 1)
    };

    assert_eq!(
        said(&plan, NOTHING),
        detail("1 page and 3 bindings go with it.")
    );
}

#[test]
fn a_profile_names_its_rule_and_more_touch_pages_than_the_one_it_has_anyway() {
    let one = RemovalPlan {
        bindings: 3,
        touch_pages: names(1),
        focus_rule: Some("obs".into()),
        ..plan(Profile, "OBS", 1)
    };
    let two = RemovalPlan {
        touch_pages: names(2),
        ..one.clone()
    };

    assert_eq!(
        said(&one, NOTHING),
        detail("1 page, 3 bindings and its automatic switching rule for obs go with it.")
    );
    assert_eq!(
        said(&two, NOTHING),
        detail(
            "1 page, 2 touchscreen pages, 3 bindings and its automatic switching rule for obs \
             go with it."
        )
    );
}

#[test]
fn a_folder_counts_what_is_inside_it_and_says_the_others_stay() {
    let alone = RemovalPlan {
        folders: vec!["Tools".into()],
        ..plan(Folder, "Tools", 1)
    };
    let nested = RemovalPlan {
        folders: vec!["Tools".into(), "Deep".into()],
        ..plan(Folder, "Tools", 3)
    };

    assert_eq!(
        said(&alone, NOTHING),
        detail("1 page goes with it. Other pages' folders are kept.")
    );
    assert_eq!(
        said(&nested, NOTHING),
        detail("3 pages and 1 folder go with it. Other pages' folders are kept.")
    );
}

#[test]
fn the_last_page_of_a_profile_says_the_profile_goes() {
    let without_rule = RemovalPlan {
        emptied_profile: Some("Solo".into()),
        touch_pages: names(1),
        ..plan(Page, "Page 1", 1)
    };
    let with_rule = RemovalPlan {
        focus_rule: Some("mpv".into()),
        ..without_rule.clone()
    };

    assert_eq!(
        said(&without_rule, NOTHING),
        detail("The profile \u{201c}Solo\u{201d} goes with it.")
    );
    assert_eq!(
        said(&with_rule, NOTHING),
        detail(
            "The profile \u{201c}Solo\u{201d} and its automatic switching rule for mpv go with it."
        )
    );
}
