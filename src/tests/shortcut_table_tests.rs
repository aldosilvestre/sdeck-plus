//! The key names and aliases reference: a searchable popover whose aliases are a table with
//! aligned columns.
use super::action_catalog_tests::catalog_fixture;
use super::preview_model_tests::descendants_of;
use super::shortcut_reference_tests::open_reference;
use super::*;

fn find_all(widget: &gtk::Widget, class: &str, found: &mut Vec<gtk::Widget>) {
    if widget.has_css_class(class) {
        found.push(widget.clone());
    }
    let mut child = widget.first_child();
    while let Some(current) = child {
        find_all(&current, class, found);
        child = current.next_sibling();
    }
}

fn label_text(widget: &gtk::Widget) -> Option<String> {
    widget
        .downcast_ref::<Label>()
        .map(|label| label.text().to_string())
}

#[test]
fn key_names_and_aliases_are_a_table_with_a_header_and_aligned_columns() {
    run_gtk_test(|| {
        catalog_fixture("shortcut-table", |widgets, _layers, _requests| {
            let ui = &widgets.binding_ui;
            ui.action_picker.set_selected(3);
            ui.update_action_visibility();
            assert!(ui
                .action_guidance
                .emit_by_name::<bool>("activate-link", &[&"shortcut-reference"]));
            let dialog = open_reference(widgets.root.upcast_ref()).expect("the reference popover");
            wait_for_frame(&dialog);
            let mut tables = Vec::new();
            find_all(dialog.upcast_ref(), "reference-table", &mut tables);
            assert_eq!(tables.len(), 1, "one aliases table");
            let table = &tables[0];
            let mut heads = Vec::new();
            find_all(table, "reference-head", &mut heads);
            let head = heads.first().expect("header row");
            let titles: Vec<_> = {
                let mut cells = Vec::new();
                let mut child = head.first_child();
                while let Some(cell) = child {
                    cells.extend(label_text(&cell));
                    child = cell.next_sibling();
                }
                cells
            };
            assert_eq!(titles, ["Key", "Also accepted as"]);
            let mut rows = Vec::new();
            find_all(table, "reference-row", &mut rows);
            let expected = sdeck_plus::keyboard::supported_key_names()
                .filter(|name| {
                    sdeck_plus::keyboard::supported_key_aliases().any(|(_, target)| target == *name)
                })
                .count();
            assert_eq!(rows.len(), expected, "one row per aliased key");
            let mut starts = Vec::new();
            for row in &rows {
                let key = row.first_child().expect("key cell");
                let aliases = key.next_sibling().expect("aliases cell");
                assert!(key.has_css_class("reference-key"));
                assert!(aliases.has_css_class("reference-aliases"));
                starts.push(aliases.compute_bounds(table).unwrap().x());
            }
            assert!(
                starts
                    .windows(2)
                    .all(|pair| (pair[0] - pair[1]).abs() <= 0.5),
                "aliases start in one column: {starts:?}"
            );
            if let Some(directory) = std::env::var_os("STREAMDECK_CATALOG_QA_DIR") {
                wait_for_frame(&dialog);
                let window = widgets.root.native().expect("native");
                rendered_texture(&window, &dialog)
                    .save_to_png(
                        std::path::Path::new(&directory).join("shortcut-reference-dialog.png"),
                    )
                    .unwrap();
            }
            dialog.popdown();
        })
    });
}

/// The rows of the aliases table that are shown, as (key, aliases).
fn shown_rows(popover: &gtk::Popover) -> Vec<(String, String)> {
    let mut rows = Vec::new();
    find_all(popover.upcast_ref(), "reference-row", &mut rows);
    rows.iter()
        .filter(|row| row.is_visible())
        .map(|row| {
            let key = row.first_child().expect("key cell");
            let aliases = key.next_sibling().expect("aliases cell");
            (label_text(&key).unwrap(), label_text(&aliases).unwrap())
        })
        .collect()
}

fn shown_names(popover: &gtk::Popover) -> Vec<String> {
    let mut chips = Vec::new();
    find_all(popover.upcast_ref(), "reference-chip", &mut chips);
    chips
        .iter()
        .filter(|chip| chip.is_visible())
        .filter_map(label_text)
        .collect()
}

fn shows(popover: &gtk::Popover, text: &str) -> bool {
    descendants_of::<Label>(popover.upcast_ref())
        .iter()
        .any(|label| label.is_visible() && label.text() == text)
}

#[test]
fn the_reference_search_reaches_every_key_name_and_alias_and_says_when_nothing_matches() {
    run_gtk_test(|| {
        catalog_fixture("shortcut-search", |widgets, _layers, requests| {
            let ui = &widgets.binding_ui;
            ui.action_picker.set_selected(3);
            ui.update_action_visibility();
            requests.try_iter().for_each(drop);
            let open = || {
                assert!(ui
                    .action_guidance
                    .emit_by_name::<bool>("activate-link", &[&"shortcut-reference"]));
                let popover =
                    open_reference(widgets.root.upcast_ref()).expect("the reference popover");
                wait_for_frame(&popover);
                popover
            };
            let popover = open();
            let search = descendants_of::<gtk::SearchEntry>(popover.upcast_ref())
                .into_iter()
                .next()
                .expect("a search entry");
            super::accessible_name::assert_label(&search, "Search key names");
            let window = widgets
                .root
                .root()
                .and_downcast::<gtk::Window>()
                .expect("window");
            let focus = gtk::prelude::GtkWindowExt::focus(&window).expect("focus");
            assert!(focus.is_ancestor(&search), "the search has the focus");
            assert!(
                descendants_of::<Label>(popover.upcast_ref())
                    .iter()
                    .all(|label| label.selection_bounds().is_none_or(|(from, to)| from == to)),
                "nothing opens highlighted"
            );
            let all_rows = shown_rows(&popover);
            let all_names = shown_names(&popover);
            assert_eq!(
                all_names,
                sdeck_plus::keyboard::supported_key_names().collect::<Vec<_>>()
            );

            // Every alias and every name is found, whatever the case typed.
            for (alias, canonical) in sdeck_plus::keyboard::supported_key_aliases() {
                search.set_text(&alias.to_uppercase());
                assert!(
                    shown_rows(&popover)
                        .iter()
                        .any(|(key, aliases)| key == canonical
                            && aliases.split(", ").any(|value| value == alias)),
                    "{alias}"
                );
            }
            for name in sdeck_plus::keyboard::supported_key_names() {
                search.set_text(&name.to_lowercase());
                assert!(shown_names(&popover).contains(&name.to_owned()), "{name}");
            }
            search.set_text("mute");
            assert!(shown_rows(&popover).len() < all_rows.len(), "it filters");
            assert!(shown_names(&popover)
                .iter()
                .all(|name| name.to_lowercase().contains("mute")));

            search.set_text("zzz");
            assert!(shown_rows(&popover).is_empty() && shown_names(&popover).is_empty());
            assert!(shows(&popover, "No match for \u{201c}zzz\u{201d}."));
            assert!(!shows(&popover, "Key aliases") && !shows(&popover, "Physical key names"));
            let clear = descendants_of::<Button>(popover.upcast_ref())
                .into_iter()
                .find(|button| button.label().as_deref() == Some("Clear search"))
                .expect("Clear search");
            clear.emit_clicked();
            assert_eq!(search.text(), "");
            assert_eq!(shown_rows(&popover), all_rows);
            assert!(!shows(&popover, "No match for \u{201c}zzz\u{201d}."));

            // Escape in the search clears what was typed first, then closes.
            search.set_text("escape");
            search.emit_by_name::<()>("stop-search", &[]);
            assert_eq!(search.text(), "");
            assert!(popover.is_visible());
            search.emit_by_name::<()>("stop-search", &[]);
            assert!(!popover.is_visible());

            // It opens again with nothing typed, and neither the form nor the device heard of it.
            search.set_text("tab");
            let popover = open();
            assert_eq!(search.text(), "");
            assert_eq!(shown_rows(&popover), all_rows);
            popover.popdown();
            assert!(requests.try_recv().is_err(), "reading must not save or run");
        })
    });
}
