//! Merging and splitting touch sections from the editor
//! (odd/tasks/plugin-presets.md S5, S11): the selected section of a touch
//! page merges with the next one or splits back, on models with touch
//! sections only. A merge that would take bindings or pictures away asks
//! first and changes nothing on Cancel; the result is saved with the layers
//! and redrawn on the device, and step 2's picture picker lists a merged
//! section once. The pictures a merge takes away go only once the layer
//! worker confirms the save (T7): a failed save keeps them and says so.
use super::preview_model_tests::{descendants_of, model_fixture, ModelFixture};
use super::*;
use sdeck_plus::{
    binding_editor::ControlKind,
    device_model::{DeviceModel, CLASSIC, PLUS, PLUS_XL},
    layers::SectionSpan,
    organization::Organization,
};

const MERGE: &str = "Merge with next";
const SPLIT: &str = "Split";

fn span(first: u8, last: u8) -> SectionSpan {
    SectionSpan { first, last }
}

/// The profile's touch pages, initialized as every session opens them.
fn with_touch_pages(store: &mut LayerStore, images: &mut ArtworkStore) {
    let organization = Organization::in_memory(store);
    store
        .initialize_touchscreens(&organization, images)
        .unwrap();
}

/// A small picture beside the stores.
fn picture(store: &LayerStore) -> std::path::PathBuf {
    std::fs::create_dir_all(store.root()).unwrap();
    let path = store.root().join("section.png");
    let image =
        gtk::gdk_pixbuf::Pixbuf::new(gtk::gdk_pixbuf::Colorspace::Rgb, false, 8, 4, 4).unwrap();
    image.fill(0x22aa44ff);
    image.savev(&path, "png", &[]).unwrap();
    path
}

/// Save what the window queued for the layer worker, as the worker does;
/// returns how many saves there were.
fn save_queued(f: &ModelFixture) -> usize {
    let mut saved = 0;
    for command in f.requests.as_ref().unwrap().try_iter() {
        if let LayerCommand::Persist(store, _)
        | LayerCommand::SaveBinding(store, _)
        | LayerCommand::SaveProfile(store, _)
        | LayerCommand::SaveMerge { store, .. } = command
        {
            store.persist().unwrap();
            saved += 1;
        }
    }
    saved
}

/// The window's event handling, as the session's event loop applies it.
fn surface(f: &ModelFixture) -> EventSurface {
    EventSurface {
        status: f.widgets.status.clone(),
        connection_detail: f.widgets.connection_detail.clone(),
        toast: f.widgets.toast.clone(),
        feature_runtime: f.widgets.feature_runtime.clone(),
        preview: f.widgets.preview.clone(),
        touch_status: f.widgets.touch_status.clone(),
        artwork: f.artwork.clone(),
        ticks: dial_totals(),
    }
}

/// Run what the window queued through the real layer worker, then hand the
/// worker's results back to the window; returns those results.
fn save_through_worker(f: &ModelFixture) -> Vec<MonitorEvent> {
    let (requests, queue) = mpsc::channel();
    for command in f.requests.as_ref().unwrap().try_iter() {
        requests.send(command).unwrap();
    }
    requests.send(LayerCommand::Shutdown).unwrap();
    let (output, results) = mpsc::channel();
    feature_runtime::run_worker(queue, output, Default::default());
    let events: Vec<MonitorEvent> = results.try_iter().collect();
    surface(f).apply_all(events.clone(), true);
    events
}

/// Whether the merged-away picture of `section` is still assigned, in
/// artwork.conf on disk and in the window.
fn picture_kept(f: &ModelFixture, owner: &str, section: u8) -> (bool, bool) {
    let root = f.artwork.store.borrow().as_ref().unwrap().root().to_owned();
    let target = ArtworkTarget::EncoderZone(section);
    let on_disk = ArtworkStore::open_at_for_layer_model(&root, Some("Base"), &PLUS)
        .unwrap()
        .assigned_path_in_layer(owner, target)
        .is_some();
    let shown = f
        .artwork
        .store
        .borrow()
        .as_ref()
        .unwrap()
        .assigned_path_in_layer(owner, target)
        .is_some();
    (on_disk, shown)
}

/// The last picture snapshot sent towards the device, if any.
fn snapshot(f: &ModelFixture) -> Option<Vec<ArtworkCommand>> {
    f.hardware
        .try_iter()
        .filter_map(|command| match command {
            ArtworkCommand::Replace(commands) => Some(commands),
            _ => None,
        })
        .last()
}

/// The merges a snapshot draws, as (first, last) sections.
fn drawn_merges(commands: &[ArtworkCommand]) -> Vec<(u8, u8)> {
    commands
        .iter()
        .filter_map(|command| match command {
            ArtworkCommand::Merged { last, command } => match command.as_ref() {
                ArtworkCommand::Assign {
                    target: ArtworkTarget::EncoderZone(first),
                    ..
                }
                | ArtworkCommand::Clear {
                    target: ArtworkTarget::EncoderZone(first),
                }
                | ArtworkCommand::ComposeInfo {
                    target: ArtworkTarget::EncoderZone(first),
                    ..
                }
                | ArtworkCommand::ComposeIcon {
                    target: ArtworkTarget::EncoderZone(first),
                    ..
                }
                | ArtworkCommand::ComposeTouchscreenZone { zone: first, .. } => {
                    Some((*first, *last))
                }
                _ => None,
            },
            _ => None,
        })
        .collect()
}

/// The button whose caption is `caption`.
fn button(f: &ModelFixture, caption: &str) -> Button {
    descendants_of::<Button>(f.widgets.root.upcast_ref())
        .into_iter()
        .find(|button| {
            descendant_label(button.upcast_ref()).is_some_and(|label| label.text() == caption)
        })
        .unwrap_or_else(|| panic!("no {caption} button"))
}

/// Whether `widget` and every widget around it are shown.
fn shown(widget: &impl IsA<gtk::Widget>) -> bool {
    std::iter::successors(Some(widget.as_ref().clone()), |widget| widget.parent())
        .all(|widget| widget.is_visible())
}

/// What the section row says: its leading label.
fn section_label(f: &ModelFixture) -> String {
    button(f, MERGE)
        .parent()
        .and_then(|row| row.parent())
        .and_then(|section| section.first_child())
        .and_downcast::<Label>()
        .expect("the section row's label")
        .text()
        .to_string()
}

fn select_section(f: &ModelFixture, section: u8) {
    f.widgets.zone_widgets[usize::from(section) - 1]
        .downcast_ref::<Button>()
        .unwrap()
        .emit_clicked();
}

/// The merge confirmation open over the fixture's window.
fn merge_dialog(f: &ModelFixture) -> Option<gtk::MessageDialog> {
    gtk::Window::list_toplevels()
        .into_iter()
        .filter_map(|window| window.downcast::<gtk::MessageDialog>().ok())
        .find(|dialog| {
            dialog.is_visible()
                && dialog.transient_for().as_ref() == Some(f.window.upcast_ref::<gtk::Window>())
                && dialog
                    .text()
                    .is_some_and(|text| text.starts_with("Merge touch sections"))
        })
}

/// A button of the Touch page row, by its tooltip.
fn touch_page_button(f: &ModelFixture, name: &str) -> Button {
    descendants_of::<Button>(
        f.widgets
            .feature_runtime
            .touchscreen_controls()
            .upcast_ref(),
    )
    .into_iter()
    .find(|button| button.tooltip_text().as_deref() == Some(name))
    .unwrap_or_else(|| panic!("no {name} button"))
}

/// Every text of a dialog's message area, in order.
fn dialog_texts(dialog: &gtk::MessageDialog) -> Vec<String> {
    descendants_of::<Label>(&dialog.message_area())
        .into_iter()
        .filter(|label| label.is_visible() && !label.text().is_empty())
        .map(|label| label.text().to_string())
        .collect()
}

fn appearance_names(f: &ModelFixture) -> Vec<String> {
    let list = f
        .widgets
        .target_picker
        .model()
        .and_downcast::<gtk::StringList>()
        .unwrap();
    (0..list.n_items())
        .filter_map(|index| list.string(index).map(|name| name.to_string()))
        .collect()
}

fn read(path: std::path::PathBuf) -> Vec<u8> {
    std::fs::read(path).unwrap_or_default()
}

#[test]
fn merging_sections_that_hold_nothing_needs_no_question_and_splitting_restores_them() {
    run_gtk_test(assert_merge_without_loss_and_split);
}

fn assert_merge_without_loss_and_split() {
    let Some(f) = model_fixture("merge-plain", &PLUS, |store, images| {
        with_touch_pages(store, images);
        store
            .bind("Base", Trigger::ZoneTap(2), Action::Emit("kept".into()))
            .unwrap();
        // The dial under section 3 keeps its binding through a merge.
        store
            .bind(
                "Base",
                Trigger::EncoderPress(3),
                Action::Emit("dial".into()),
            )
            .unwrap();
        store.persist().unwrap();
    }) else {
        return;
    };
    let root = f.layers.borrow().root().to_owned();
    let owner = f
        .layers
        .borrow()
        .touchscreen_owner("Base")
        .unwrap()
        .to_owned();
    select_section(&f, 2);
    let merge = button(&f, MERGE);
    let split = button(&f, SPLIT);
    assert!(shown(&merge) && shown(&split));
    assert_eq!(section_label(&f), "Touch section 2");
    assert!(merge.is_sensitive());
    assert!(!split.is_sensitive(), "section 2 is not merged");
    snapshot(&f);
    save_queued(&f);

    merge.emit_clicked();
    assert!(merge_dialog(&f).is_none(), "nothing is lost: no question");
    assert_eq!(f.layers.borrow().merged_sections("Base"), [span(2, 3)]);
    assert_eq!(f.widgets.toast.label.text(), "Touch sections 2–3 merged.");
    assert_eq!(save_queued(&f), 1);
    let written: serde_json::Value =
        serde_json::from_slice(&read(root.join("touchscreen.json"))).unwrap();
    assert_eq!(written["version"], 3);
    assert_eq!(
        written["profiles"][0]["pages"][0]["merged"],
        serde_json::json!([[2, 3]])
    );
    let reopened = LayerStore::open_at_model(&root, &PLUS).unwrap();
    assert_eq!(reopened.merged_sections(&owner), [span(2, 3)]);
    assert_eq!(
        reopened.binding(&owner, &Trigger::ZoneTap(2)),
        Some(Action::Emit("kept".into()))
    );
    assert_eq!(
        reopened.binding(&owner, &Trigger::EncoderPress(3)),
        Some(Action::Emit("dial".into()))
    );
    // The device gets the whole strip again, the merge drawn once.
    let sent = snapshot(&f).expect("a full redraw");
    assert_eq!(drawn_merges(&sent), [(2, 3)]);
    // The preview shows one cell; the row names the merge.
    assert!(f.widgets.zone_widgets[1].is_visible());
    assert!(!f.widgets.zone_widgets[2].is_visible());
    assert_eq!(section_label(&f), "Touch sections 2–3");
    assert!(merge.is_sensitive() && split.is_sensitive());
    // The picture picker lists the merge once, as its first section.
    assert_eq!(
        appearance_names(&f),
        [
            "Touch strip background",
            "Touch section 1",
            "Touch sections 2–3",
            "Touch section 4"
        ]
    );
    f.widgets.target_picker.set_selected(2);
    assert_eq!(
        f.artwork.selected_target.get(),
        ArtworkTarget::EncoderZone(2)
    );

    // Merging again takes the next section in; the last section has no next.
    merge.emit_clicked();
    assert!(merge_dialog(&f).is_none());
    assert_eq!(f.layers.borrow().merged_sections("Base"), [span(2, 4)]);
    assert_eq!(section_label(&f), "Touch sections 2–4");
    assert!(!merge.is_sensitive(), "no section after the last");
    assert!(split.is_sensitive());
    assert_eq!(save_queued(&f), 1);
    assert_eq!(
        snapshot(&f).map(|sent| drawn_merges(&sent)),
        Some(vec![(2, 4)])
    );

    // Another touch page has its own sections: the row and the picker follow
    // the shown page.
    touch_page_button(&f, "New touchscreen page").emit_clicked();
    assert_eq!(section_label(&f), "Touch section 2");
    assert!(merge.is_sensitive() && !split.is_sensitive());
    assert_eq!(appearance_names(&f).len(), 5);
    touch_page_button(&f, "Previous touchscreen page").emit_clicked();
    assert_eq!(section_label(&f), "Touch sections 2–4");
    assert_eq!(
        appearance_names(&f),
        [
            "Touch strip background",
            "Touch section 1",
            "Touch sections 2–4"
        ]
    );
    save_queued(&f);
    snapshot(&f);

    // Splitting restores the sections; the first keeps the binding.
    split.emit_clicked();
    assert!(merge_dialog(&f).is_none());
    assert!(f.layers.borrow().merged_sections("Base").is_empty());
    assert_eq!(f.widgets.toast.label.text(), "Touch sections 2–4 split.");
    assert_eq!(save_queued(&f), 1);
    let text = String::from_utf8(read(root.join("touchscreen.json"))).unwrap();
    assert!(
        text.contains("\"version\": 2") && !text.contains("merged"),
        "{text}"
    );
    let reopened = LayerStore::open_at_model(&root, &PLUS).unwrap();
    assert!(reopened.merged_sections(&owner).is_empty());
    assert_eq!(
        reopened.binding(&owner, &Trigger::ZoneTap(2)),
        Some(Action::Emit("kept".into()))
    );
    let sent = snapshot(&f).expect("a full redraw");
    assert!(drawn_merges(&sent).is_empty());
    assert!(f.widgets.zone_widgets.iter().all(|zone| zone.is_visible()));
    assert_eq!(section_label(&f), "Touch section 2");
    assert!(merge.is_sensitive() && !split.is_sensitive());
    assert_eq!(
        appearance_names(&f),
        [
            "Touch strip background",
            "Touch section 1",
            "Touch section 2",
            "Touch section 3",
            "Touch section 4"
        ]
    );
}

#[test]
fn merging_sections_that_hold_bindings_or_pictures_asks_first() {
    run_gtk_test(assert_merge_with_loss);
}

fn assert_merge_with_loss() {
    let Some(f) = model_fixture("merge-loss", &PLUS, |store, images| {
        with_touch_pages(store, images);
        let owner = store.touchscreen_owner("Base").unwrap().to_owned();
        for (trigger, action) in [
            (Trigger::ZoneTap(1), Action::Emit("first".into())),
            (Trigger::ZonePress(1), Action::Emit("first hold".into())),
            (Trigger::ZoneTap(2), Action::Emit("lost tap".into())),
            (Trigger::ZonePress(2), Action::Command("echo lost".into())),
            (Trigger::EncoderPress(2), Action::Emit("dial".into())),
        ] {
            store.bind("Base", trigger, action).unwrap();
        }
        let image = picture(store);
        for section in [1, 2] {
            images
                .assign_in_layer(&owner, ArtworkTarget::EncoderZone(section), &image)
                .unwrap();
        }
        store.persist().unwrap();
    }) else {
        return;
    };
    let root = f.layers.borrow().root().to_owned();
    let owner = f
        .layers
        .borrow()
        .touchscreen_owner("Base")
        .unwrap()
        .to_owned();
    let artwork_root = f.artwork.store.borrow().as_ref().unwrap().root().to_owned();
    let files = || {
        (
            read(root.join("touchscreen.json")),
            read(root.join("layers.conf")),
            read(artwork_root.join("artwork.conf")),
        )
    };
    let before = files();
    let state = format!("{:?}", f.layers.borrow());
    select_section(&f, 1);
    let merge = button(&f, MERGE);
    save_queued(&f);
    snapshot(&f);

    merge.emit_clicked();
    let dialog = merge_dialog(&f).expect("a merge that removes things asks first");
    let runtime = &f.widgets.feature_runtime;
    assert_eq!(
        runtime.section_confirmation_for_test().as_ref(),
        Some(dialog.upcast_ref::<gtk::Dialog>()),
        "one confirmation, held until answered"
    );
    assert_eq!(
        dialog.text().as_deref(),
        Some("Merge touch sections 1 and 2?")
    );
    assert_eq!(
        dialog_texts(&dialog),
        [
            "Merge touch sections 1 and 2?",
            "The merged section keeps the tap, hold and picture of touch section 1. Merging removes:",
            "• Touch section 2, tap: Emit lost tap\n• Touch section 2, press and hold: Run echo lost\n• Touch section 2, picture",
            "The dials keep their bindings. This cannot be undone.",
        ]
    );
    // Cancel changes nothing, in memory or on disk.
    dialog.response(gtk::ResponseType::Cancel);
    assert!(merge_dialog(&f).is_none());
    assert!(runtime.section_confirmation_for_test().is_none());
    assert_eq!(format!("{:?}", f.layers.borrow()), state);
    assert_eq!(save_queued(&f), 0);
    assert_eq!(files(), before);
    assert!(f
        .artwork
        .store
        .borrow()
        .as_ref()
        .unwrap()
        .assigned_path_in_layer(&owner, ArtworkTarget::EncoderZone(2))
        .is_some());
    assert!(snapshot(&f).is_none(), "nothing to redraw");

    // Confirming merges and removes what section 2 held.
    merge.emit_clicked();
    let dialog = merge_dialog(&f).expect("asked again");
    dialog.response(gtk::ResponseType::Accept);
    assert!(merge_dialog(&f).is_none());
    assert!(runtime.section_confirmation_for_test().is_none());
    assert_eq!(f.layers.borrow().merged_sections("Base"), [span(1, 2)]);
    assert_eq!(f.widgets.toast.label.text(), "Touch sections 1–2 merged.");
    // Section 2's picture goes only once the worker has saved the merge.
    assert_eq!(
        picture_kept(&f, &owner, 2),
        (true, true),
        "nothing is removed before the save is confirmed"
    );
    let events = save_through_worker(&f);
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, MonitorEvent::LayerError(_))),
        "{events:?}"
    );
    assert_eq!(f.widgets.toast.label.text(), "Touch sections 1–2 merged.");
    assert!(!f.widgets.toast.dismiss.is_visible(), "a success");
    assert_eq!(picture_kept(&f, &owner, 2), (false, false));
    let reopened = LayerStore::open_at_model(&root, &PLUS).unwrap();
    assert_eq!(reopened.merged_sections(&owner), [span(1, 2)]);
    for (trigger, expected) in [
        (Trigger::ZoneTap(1), Some(Action::Emit("first".into()))),
        (
            Trigger::ZonePress(1),
            Some(Action::Emit("first hold".into())),
        ),
        (Trigger::ZoneTap(2), None),
        (Trigger::ZonePress(2), None),
        (Trigger::EncoderPress(2), Some(Action::Emit("dial".into()))),
    ] {
        assert_eq!(reopened.binding(&owner, &trigger), expected, "{trigger:?}");
    }
    let pictures =
        ArtworkStore::open_at_for_layer_model(&artwork_root, Some("Base"), &PLUS).unwrap();
    assert!(pictures
        .assigned_path_in_layer(&owner, ArtworkTarget::EncoderZone(1))
        .is_some());
    assert!(pictures
        .assigned_path_in_layer(&owner, ArtworkTarget::EncoderZone(2))
        .is_none());
    let sent = snapshot(&f).expect("a full redraw");
    assert_eq!(drawn_merges(&sent), [(1, 2)]);
}

#[test]
fn a_merge_whose_save_fails_keeps_the_pictures_and_says_so() {
    run_gtk_test(assert_unsaved_merge_keeps_pictures);
}

fn assert_unsaved_merge_keeps_pictures() {
    let Some(f) = model_fixture("merge-unsaved", &PLUS, |store, images| {
        with_touch_pages(store, images);
        let owner = store.touchscreen_owner("Base").unwrap().to_owned();
        store
            .bind("Base", Trigger::ZoneTap(1), Action::Emit("first".into()))
            .unwrap();
        let image = picture(store);
        for section in [1, 2] {
            images
                .assign_in_layer(&owner, ArtworkTarget::EncoderZone(section), &image)
                .unwrap();
        }
        store.persist().unwrap();
    }) else {
        return;
    };
    let root = f.layers.borrow().root().to_owned();
    let owner = f
        .layers
        .borrow()
        .touchscreen_owner("Base")
        .unwrap()
        .to_owned();
    let artwork_root = f.artwork.store.borrow().as_ref().unwrap().root().to_owned();
    select_section(&f, 1);
    save_queued(&f);
    let files = || {
        [
            root.join("touchscreen.json"),
            root.join("layers.conf"),
            artwork_root.join("artwork.conf"),
        ]
        .map(|path| String::from_utf8(read(path)).unwrap())
    };
    let before = files();
    // The paired layers save cannot write touchscreen.json.
    let blocker = root.join("touchscreen.json.tmp");
    std::fs::create_dir(&blocker).unwrap();

    button(&f, MERGE).emit_clicked();
    merge_dialog(&f)
        .expect("section 2's picture is at stake")
        .response(gtk::ResponseType::Accept);
    assert_eq!(f.layers.borrow().merged_sections("Base"), [span(1, 2)]);
    save_through_worker(&f);

    // Nothing reached the disk and section 2 keeps its picture.
    assert_eq!(files(), before);
    assert_eq!(picture_kept(&f, &owner, 2), (true, true));
    assert!(LayerStore::open_at_model(&root, &PLUS)
        .unwrap()
        .merged_sections(&owner)
        .is_empty());
    // The user is told the merge was not saved, as an error that stays.
    let told = f.widgets.toast.label.text();
    assert!(
        told.starts_with("The merge of touch sections 1–2 was not saved: ")
            && told.ends_with(". Their pictures were kept."),
        "{told}"
    );
    assert!(f.widgets.toast.dismiss.is_visible(), "an error stays");
    // The merge stays in the window, as after any failed save.
    assert_eq!(f.layers.borrow().merged_sections("Base"), [span(1, 2)]);

    // A merge that takes no picture away only says it was not saved.
    select_section(&f, 3);
    button(&f, MERGE).emit_clicked();
    assert!(merge_dialog(&f).is_none(), "nothing is lost: no question");
    assert_eq!(f.widgets.toast.label.text(), "Touch sections 3–4 merged.");
    save_through_worker(&f);
    let told = f.widgets.toast.label.text();
    assert!(
        told.starts_with("The merge of touch sections 3–4 was not saved: ")
            && told.ends_with('.')
            && !told.contains("picture"),
        "{told}"
    );
    assert!(f.widgets.toast.dismiss.is_visible(), "an error stays");
    assert_eq!(files(), before);
    assert_eq!(picture_kept(&f, &owner, 2), (true, true));
    std::fs::remove_dir(&blocker).unwrap();
}

#[test]
fn section_controls_show_for_a_touch_section_of_models_with_touch_sections_only() {
    run_gtk_test(assert_section_controls_visibility);
}

fn assert_section_controls_visibility() {
    for model in [&PLUS, &PLUS_XL] {
        let Some(f) = model_fixture("merge-shown", model, with_touch_pages) else {
            return;
        };
        let merge = button(&f, MERGE);
        let split = button(&f, SPLIT);
        let ui = &f.widgets.binding_ui;
        // A key, a dial and the whole strip have no section to merge.
        for (control, number) in [
            (ControlKind::Button, 1),
            (ControlKind::Encoder, 1),
            (ControlKind::Touch, 0),
        ] {
            ui.select_control(control, Some(number), true).unwrap();
            assert!(!shown(&merge) && !shown(&split), "{control:?} {number}");
        }
        let last = model.zones();
        select_section(&f, last);
        assert!(shown(&merge) && shown(&split));
        assert!(!merge.is_sensitive(), "the last section has no next");
        assert!(!split.is_sensitive());
        assert!(merge
            .tooltip_text()
            .is_some_and(|text| text.contains("last section")));
        select_section(&f, last - 1);
        assert!(merge.is_sensitive());
    }
    // Models without touch sections offer none, whatever is selected.
    for model in [&CLASSIC, DeviceModel::by_id("neo").unwrap()] {
        let Some(f) = model_fixture("merge-hidden", model, with_touch_pages) else {
            return;
        };
        let rows: Vec<Button> = descendants_of::<Button>(f.widgets.root.upcast_ref())
            .into_iter()
            .filter(|button| {
                descendant_label(button.upcast_ref())
                    .is_some_and(|label| [MERGE, SPLIT].contains(&label.text().as_str()))
            })
            .collect();
        for control in sdeck_plus::binding_editor::controls_for(model) {
            f.widgets
                .binding_ui
                .select_control(control, Some(1), true)
                .unwrap();
            assert!(rows.iter().all(|button| !shown(button)), "{}", model.id);
        }
    }
}
