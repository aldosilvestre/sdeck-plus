//! The profile popovers of the tree on the shared overlay anatomy: a title, what they are
//! about, and one row of actions with Cancel first.
use super::preview_model_tests::descendants_of;
use super::tree_support;
use super::ui_refresh_tests::fixture;
use super::*;

fn texts(widget: &impl IsA<gtk::Widget>, class: &str) -> Vec<String> {
    descendants_of::<Label>(widget.upcast_ref())
        .into_iter()
        .filter(|label| label.has_css_class(class) && label.is_visible())
        .map(|label| label.text().to_string())
        .collect()
}

#[test]
fn profile_popover_capture() {
    run_gtk_test(|| {
        let Some(fixture) = fixture("profile-dialog-capture", |_| {}) else {
            return;
        };
        let runtime = &fixture.widgets.feature_runtime;
        let Some(directory) = std::env::var_os("STREAMDECK_CATALOG_QA_DIR") else {
            return;
        };
        let directory = std::path::Path::new(&directory);
        tree_support::run_new(runtime, "New profile…");
        let new = runtime.new_profile_form().popover().clone();
        wait_for_frame(&new);
        rendered_texture(&fixture.window, &new)
            .save_to_png(directory.join("organize-new.png"))
            .unwrap();
        new.popdown();
    });
}

#[test]
fn the_profile_popovers_have_a_titled_header_and_a_clear_button_hierarchy() {
    run_gtk_test(|| {
        let Some(fixture) = fixture("organize-style", |_| {}) else {
            return;
        };
        let runtime = &fixture.widgets.feature_runtime;
        tree_support::run(runtime, "Studio", "Automatic switching…");
        let rule = runtime.rule_form().popover().clone();
        assert_eq!(texts(&rule, "overlay-title"), ["Automatic switching"]);
        assert_eq!(
            texts(&rule, "overlay-subtitle"),
            ["Profile \u{201c}Studio\u{201d}"]
        );
        let save = tree_support::primary(&rule);
        assert_eq!(save.label().as_deref(), Some("Save changes"));
        let cancel = tree_support::cancel(&rule);
        assert!(!cancel.has_css_class("suggested-action"));
        assert_eq!(cancel.next_sibling().as_ref(), Some(save.upcast_ref()));
        assert!(
            descendants_of::<Button>(rule.upcast_ref())
                .iter()
                .all(|button| button_caption(button).as_deref() != Some("Delete profile")),
            "deleting is the row menu's Delete"
        );
        // The state note is helper text: no box, no accent stripe.
        let note = descendants_of::<Label>(rule.upcast_ref())
            .into_iter()
            .find(|label| label.text() == "Manual selection — no application rule.")
            .expect("the rule's state");
        assert!(note.has_css_class("helper") && !note.has_css_class("profile-note"));
        rule.popdown();
        tree_support::run_new(runtime, "New profile…");
        let new = runtime.new_profile_form().popover().clone();
        assert_eq!(texts(&new, "overlay-title"), ["New profile"]);
        assert_eq!(
            texts(&new, "overlay-subtitle"),
            ["Create a separate, empty set of bindings and artwork."]
        );
        assert_eq!(
            tree_support::primary(&new).label().as_deref(),
            Some("Create profile")
        );
        new.popdown();
    });
}
