//! The key's button text and picture in step 2 of the step panel: what the key is called, what
//! the text saves and removes, the position and alignment controls, the deck's draft over the
//! key's real background, the overflow warning, the key's right-click menu and the picture
//! buttons (the guards of the former button text popover).
use super::preview_model_tests::{model_fixture, ModelFixture};
use super::studio_step_panel_tests::{
    click_control, footer, key_picture, one, open_step, picture_file, pixels, run_until,
    stored_text, text_of, text_view, typed, with_class,
};
use super::*;
use gtk::glib::translate::IntoGlib;
use sdeck_plus::{
    button_text::{ButtonText, HorizontalAlignment, TextOrientation, VerticalAlignment},
    device_model::PLUS,
    preview_layout::ControlRef,
};

fn fixture(
    tag: &str,
    setup: impl FnOnce(&mut LayerStore, &mut ArtworkStore),
) -> Option<ModelFixture> {
    model_fixture(tag, &PLUS, setup)
}

fn editor(f: &ModelFixture) -> &button_text_editor::ButtonTextEditor {
    &f.widgets._text_editor
}

/// Select key `key` through its deck button and open step 2.
fn open(f: &ModelFixture, key: u8) {
    click_control(f, ControlRef::Key(key));
    open_step(f, "How it looks");
    assert!(text_view(f).is_mapped(), "the text field shows");
}

/// Write `text` and finish it, as leaving the field does.
fn write(f: &ModelFixture, text: &str) {
    text_view(f).buffer().set_text(text);
    f.widgets.binding_ui.autosave.flush();
}

fn value(f: &ModelFixture) -> ButtonText {
    editor(f).options.value().expect("a valid form")
}

fn toggles(f: &ModelFixture, class: &str) -> Vec<gtk::ToggleButton> {
    let group = one(f, class);
    let mut found = Vec::new();
    let mut child = group.first_child();
    while let Some(widget) = child {
        child = widget.next_sibling();
        found.push(widget.downcast::<gtk::ToggleButton>().unwrap());
    }
    found
}

fn remove_text_button(f: &ModelFixture) -> Button {
    one(f, "text-options-remove").downcast::<Button>().unwrap()
}

fn size(f: &ModelFixture) -> gtk::Entry {
    one(f, "text-options-size")
        .downcast::<gtk::Entry>()
        .unwrap()
}

fn overflow(f: &ModelFixture) -> gtk::Widget {
    one(f, "text-options-overflow")
}

#[test]
fn button_text_popup_names_the_edited_key_and_page() {
    run_gtk_test(|| {
        let Some(f) = fixture("text-context", |_, _| {}) else {
            return;
        };
        // Given: key 3 selected on the default profile's first page.
        open(&f, 3);
        // Then: the preview's caption names the key, and its tooltip the page too.
        let title = one(&f, "step-caption-title").downcast::<Label>().unwrap();
        assert_eq!(title.text(), "Key 3");
        assert!(title.is_mapped());
        assert_eq!(
            title.tooltip_text().as_deref(),
            Some("Key 3 on “Base / Page 1”")
        );
        // When: the page indicator names the current view (profile / folder / page).
        f.widgets
            .feature_runtime
            .indicator
            .set_tooltip_text(Some("Everyday / Page 2"));
        // Then: the caption follows that name.
        assert_eq!(
            title.tooltip_text().as_deref(),
            Some("Key 3 on “Everyday / Page 2”")
        );
        click_control(&f, ControlRef::Key(5));
        assert_eq!(
            title.tooltip_text().as_deref(),
            Some("Key 5 on “Everyday / Page 2”")
        );
    });
}

#[test]
fn button_text_save_and_remove_follow_the_saved_state() {
    run_gtk_test(|| {
        let Some(f) = fixture("text-save-state", |_, _| {}) else {
            return;
        };
        // Given: a key without saved text.
        open(&f, 1);
        assert_eq!(editor(&f).caption(), "Add text");
        assert!(!remove_text_button(&f).is_visible(), "no text to remove");
        // Blank text is no text: nothing is written.
        for blank in ["", "  \n "] {
            write(&f, blank);
            assert_eq!(stored_text(&f, "Base", 1), None, "{blank:?}");
        }
        // When: text is written.
        write(&f, "Play");
        assert_eq!(text_of(&f, 1), "Play");
        assert!(remove_text_button(&f).is_visible());
        // Then: coming back shows the saved value and offers Remove text.
        click_control(&f, ControlRef::Key(2));
        open(&f, 1);
        assert_eq!(editor(&f).caption(), "Edit text");
        assert_eq!(typed(&text_view(&f)), "Play");
        assert!(remove_text_button(&f).is_visible() && remove_text_button(&f).is_sensitive());
        // Changing back to the saved value before it is saved writes nothing new.
        let saved = stored_text(&f, "Base", 1).unwrap();
        let steps = f.widgets.binding_ui.autosave.history_len();
        size(&f).set_text(&(saved.font_size + 2).to_string());
        size(&f).set_text(&saved.font_size.to_string());
        f.widgets.binding_ui.autosave.flush();
        assert_eq!(f.widgets.binding_ui.autosave.history_len(), steps);
        // When: the saved text is removed.
        remove_text_button(&f).emit_clicked();
        assert_eq!(text_of(&f, 1), "");
        assert!(!remove_text_button(&f).is_visible());
        click_control(&f, ControlRef::Key(2));
        open(&f, 1);
        assert_eq!(editor(&f).caption(), "Add text");
        // Another key keeps its own state: a pending draft went to its key.
        text_view(&f).buffer().set_text("Draft");
        open(&f, 2);
        assert_eq!(typed(&text_view(&f)), "");
        assert_eq!(text_of(&f, 1), "Draft");
        assert_eq!(text_of(&f, 2), "");
    });
}

#[test]
fn ctrl_enter_saves_button_text() {
    run_gtk_test(|| {
        let Some(f) = fixture("text-shortcut", |_, _| {}) else {
            return;
        };
        f.widgets
            .binding_ui
            .autosave
            .set_pause(Duration::from_secs(60));
        open(&f, 4);
        let view = text_view(&f);
        let controller = view
            .observe_controllers()
            .into_iter()
            .filter_map(|item| item.ok()?.downcast::<gtk::EventControllerKey>().ok())
            .find(|controller| controller.name().as_deref() == Some("text-options-finish"))
            .expect("the field's finishing keys");
        // Capture runs before the text view would insert a new line.
        assert_eq!(
            controller.propagation_phase(),
            gtk::PropagationPhase::Capture
        );
        let press = |modifiers: gtk::gdk::ModifierType| {
            controller.emit_by_name::<bool>(
                "key-pressed",
                &[&gtk::gdk::Key::Return.into_glib(), &0u32, &modifiers],
            )
        };
        view.buffer().set_text("Go\nNow");
        // Plain Enter is a new line, not a save.
        assert!(!press(gtk::gdk::ModifierType::empty()));
        assert_eq!(stored_text(&f, "Base", 4), None);
        assert!(press(gtk::gdk::ModifierType::CONTROL_MASK));
        assert_eq!(text_of(&f, 4), "Go\nNow");
    });
}

#[test]
fn button_text_position_grid_maps_every_alignment() {
    run_gtk_test(|| {
        let Some(f) = fixture("text-position", |_, images| {
            images
                .set_button_text_in_layer(
                    "Base",
                    ArtworkTarget::Keypad(6),
                    ButtonText {
                        text: "Saved".into(),
                        horizontal_alignment: HorizontalAlignment::Right,
                        vertical_alignment: VerticalAlignment::Top,
                        orientation: TextOrientation::Vertical,
                        ..ButtonText::default()
                    },
                )
                .unwrap();
        }) else {
            return;
        };
        open(&f, 1);
        // Then: the default value selects the middle and the center.
        assert!(toggles(&f, "text-options-position")[1].is_active());
        assert!(toggles(&f, "text-options-alignment")[1].is_active());
        write(&f, "Go");
        let vertical = [
            VerticalAlignment::Top,
            VerticalAlignment::Center,
            VerticalAlignment::Bottom,
        ];
        let horizontal = [
            HorizontalAlignment::Left,
            HorizontalAlignment::Center,
            HorizontalAlignment::Right,
        ];
        for (row, position) in toggles(&f, "text-options-position").into_iter().enumerate() {
            for (column, alignment) in toggles(&f, "text-options-alignment")
                .into_iter()
                .enumerate()
            {
                position.set_active(true);
                alignment.set_active(true);
                // Each choice saves at once: row is the position, column the alignment.
                let saved = stored_text(&f, "Base", 1).unwrap();
                assert_eq!(saved.vertical_alignment, vertical[row]);
                assert_eq!(saved.horizontal_alignment, horizontal[column]);
                for (group, chosen) in [
                    ("text-options-position", row),
                    ("text-options-alignment", column),
                ] {
                    let active: Vec<_> = toggles(&f, group)
                        .iter()
                        .enumerate()
                        .filter(|(_, button)| button.is_active())
                        .map(|(index, _)| index)
                        .collect();
                    assert_eq!(active, [chosen], "{group}");
                }
            }
        }
        assert_eq!(
            toggles(&f, "text-options-orientation")
                .iter()
                .map(|button| button.tooltip_text().unwrap().to_string())
                .collect::<Vec<_>>(),
            [
                "Horizontal text",
                "Vertical text, rotated 90 degrees clockwise"
            ]
        );
        // A saved value activates its own controls.
        open(&f, 6);
        assert!(toggles(&f, "text-options-position")[0].is_active());
        assert!(toggles(&f, "text-options-alignment")[2].is_active());
        assert!(toggles(&f, "text-options-orientation")[1].is_active());
    });
}

fn composed(image: &gtk::gdk_pixbuf::Pixbuf) -> Vec<u8> {
    let texture = gtk::gdk::Texture::for_pixbuf(image);
    let mut pixels = vec![0; 120 * 120 * 4];
    texture.download(&mut pixels, 120 * 4);
    pixels
}

fn walk_files(root: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut files = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&directory) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
            } else {
                files.push(path);
            }
        }
    }
    files.sort();
    files
}

#[test]
fn button_text_preview_uses_the_keys_real_background() {
    run_gtk_test(|| {
        use sdeck_plus::binding_icons::BindingIcon;
        let action = Action::Command("make".into());
        let bound = action.clone();
        let art = picture_file("text-background", 0x2040ffff);
        let source = art.clone();
        let Some(f) = fixture("text-background", move |store, images| {
            store.bind("Base", Trigger::KeyPress(2), bound).unwrap();
            images
                .assign_in_layer("Base", ArtworkTarget::Keypad(1), &source)
                .unwrap();
        }) else {
            return;
        };
        f.widgets
            .binding_ui
            .autosave
            .set_pause(Duration::from_secs(60));
        let artwork_root = f
            .artwork
            .store
            .borrow()
            .as_ref()
            .unwrap()
            .root()
            .to_path_buf();
        let before = walk_files(&artwork_root);
        // Given: key 1 with artwork, and a draft on it.
        open(&f, 1);
        text_view(&f).buffer().set_text("Art");
        let path = f
            .artwork
            .store
            .borrow()
            .as_ref()
            .unwrap()
            .assigned_path_in_layer("Base", ArtworkTarget::Keypad(1));
        assert!(path.is_some());
        assert_eq!(
            pixels(&key_picture(&f, 1)),
            composed(
                &sdeck_plus::image_output::compose_button_image(path.as_deref(), &value(&f))
                    .unwrap()
            ),
            "text over the key's artwork"
        );
        assert_eq!(stored_text(&f, "Base", 1), None, "a draft is not saved yet");
        // Given: key 2 without artwork but with a binding icon.
        open(&f, 2);
        assert_eq!(text_of(&f, 1), "Art", "the draft went to its key");
        let icon = BindingIcon::for_action(&action);
        let caption = sdeck_plus::binding_editor::action_caption(&action, &Default::default());
        let expected = |value: &ButtonText| {
            composed(
                &sdeck_plus::binding_icons::compose_key_image(icon, &caption, Some(value))
                    .unwrap()
                    .unwrap(),
            )
        };
        write(&f, "Build");
        toggles(&f, "text-options-position")[0].set_active(true);
        let top = value(&f);
        assert_eq!(top.vertical_alignment, VerticalAlignment::Top);
        assert_eq!(
            pixels(&key_picture(&f, 2)),
            expected(&top),
            "top text sits above the key's icon, as on the device"
        );
        // Centered text leaves no room for the icon: the neutral key background.
        toggles(&f, "text-options-position")[1].set_active(true);
        assert_eq!(
            pixels(&key_picture(&f, 2)),
            composed(&sdeck_plus::image_output::compose_button_image(None, &value(&f)).unwrap()),
            "centered text leaves the neutral key background"
        );
        // Given: key 3 with neither artwork nor binding.
        open(&f, 3);
        write(&f, "Plain");
        toggles(&f, "text-options-position")[0].set_active(true);
        assert_eq!(
            pixels(&key_picture(&f, 3)),
            composed(&sdeck_plus::image_output::compose_button_image(None, &value(&f)).unwrap()),
            "an unbound key without artwork is neutral"
        );
        // Derived previews are never written into the artwork store: only its rows change.
        let after = walk_files(&artwork_root);
        assert_eq!(before, after);
        let _ = std::fs::remove_file(art);
    });
}

#[test]
fn button_text_overflow_warns_without_blocking_save() {
    run_gtk_test(|| {
        let Some(f) = fixture("text-overflow", |_, _| {}) else {
            return;
        };
        open(&f, 1);
        assert!(!overflow(&f).is_visible(), "an empty draft fits");
        // Given: short text at a small size.
        write(&f, "Mute");
        size(&f).set_text("18");
        assert!(!overflow(&f).is_visible());
        // When: the size makes it wider than the key.
        size(&f).set_text("60");
        // Then: an inline warning appears, and it still saves.
        assert!(overflow(&f).is_visible() && overflow(&f).is_mapped());
        let message = one(&f, "text-options-overflow-text")
            .downcast::<Label>()
            .unwrap();
        assert_eq!(message.text(), "Text does not fit; try a smaller size");
        f.widgets.binding_ui.autosave.flush();
        assert_eq!(stored_text(&f, "Base", 1).unwrap().font_size, 60);
        // The key is square, so rotating overflowing text keeps the warning.
        toggles(&f, "text-options-orientation")[1].set_active(true);
        assert!(overflow(&f).is_visible());
        assert!(!button_text_editor::text_fits(&value(&f)));
        toggles(&f, "text-options-orientation")[0].set_active(true);
        size(&f).set_text("24");
        write(&f, "One\nTwo\nThree\nFour\nFive");
        assert!(overflow(&f).is_visible(), "five lines are too tall at 24px");
        size(&f).set_text("12");
        assert!(!overflow(&f).is_visible());
    });
}

fn all_buttons(widget: &gtk::Widget, found: &mut Vec<Button>) {
    if let Some(button) = widget.downcast_ref::<Button>() {
        found.push(button.clone());
    }
    let mut child = widget.first_child();
    while let Some(current) = child {
        all_buttons(&current, found);
        child = current.next_sibling();
    }
}

fn button_named(widget: &gtk::Widget, caption: &str) -> Option<Button> {
    let mut buttons = Vec::new();
    all_buttons(widget, &mut buttons);
    buttons
        .into_iter()
        .find(|button| button_caption(button).as_deref() == Some(caption))
}

fn right_click(widget: &gtk::Widget) {
    let controllers = widget.observe_controllers();
    let gesture = (0..controllers.n_items())
        .filter_map(|index| {
            controllers
                .item(index)?
                .downcast::<gtk::GestureClick>()
                .ok()
        })
        .find(|gesture| gesture.button() == 3)
        .expect("right-click gesture");
    gesture.emit_by_name::<()>("pressed", &[&1i32, &4.0f64, &4.0f64]);
}

#[test]
fn right_clicking_a_key_opens_the_text_and_image_modal_on_that_key() {
    run_gtk_test(|| {
        let Some(f) = fixture("key-context-menu", |_, _| {}) else {
            return;
        };
        let key = f.widgets.preview.control(ControlRef::Key(3)).unwrap();
        right_click(&key);
        // The menu itself must really appear, not only exist in the widget tree.
        let menu = with_class(&key, "key-context-menu")
            .into_iter()
            .next()
            .and_then(|widget| widget.downcast::<gtk::Popover>().ok())
            .expect("context menu popover");
        run_until("the key menu", || menu.is_mapped());
        let entry = button_named(&key, "Add text and image…").expect("context menu entry");
        entry.emit_clicked();
        let view = text_view(&f);
        run_until("the text field has the focus", || {
            view.is_mapped()
                && gtk::prelude::GtkWindowExt::focus(&f.window).as_ref() == Some(view.upcast_ref())
        });
        let title = one(&f, "step-caption-title").downcast::<Label>().unwrap();
        assert_eq!(title.text(), "Key 3");
    });
}

#[test]
fn appearance_section_is_hidden_for_keys_and_kept_for_touch_sections() {
    run_gtk_test(|| {
        let Some(f) = fixture("key-appearance-hidden", |_, _| {}) else {
            return;
        };
        let appearance = f.widgets.artwork_section.clone();
        assert!(!appearance.is_visible(), "keys have their own picture row");
        click_control(&f, ControlRef::Zone(1));
        assert!(appearance.is_visible(), "touch sections still need it");
        click_control(&f, ControlRef::Key(1));
        assert!(!appearance.is_visible());
    });
}

#[test]
fn the_modal_chooses_and_clears_the_keys_background_image() {
    run_gtk_test(|| {
        let art = picture_file("key-modal-image", 0x10a040ff);
        let source = art.clone();
        let Some(f) = fixture("key-modal-image", move |_, images| {
            images
                .assign_in_layer("Base", ArtworkTarget::Keypad(1), &source)
                .unwrap();
        }) else {
            return;
        };
        open(&f, 1);
        let choose = footer(&f, "Image…");
        let clear = footer(&f, "Clear image");
        assert!(choose.is_mapped() && choose.is_sensitive());
        assert!(clear.is_sensitive(), "a key with an image can clear it");
        clear.emit_clicked();
        let assigned = f
            .artwork
            .store
            .borrow()
            .as_ref()
            .unwrap()
            .assigned_path_in_layer("Base", ArtworkTarget::Keypad(1));
        assert!(assigned.is_none(), "image must be removed from storage");
        assert!(!clear.is_sensitive(), "nothing left to clear");
        let _ = std::fs::remove_file(art);
    });
}

#[test]
fn appearance_section_is_hidden_for_dials() {
    run_gtk_test(|| {
        let Some(f) = fixture("dial-appearance-hidden", |_, _| {}) else {
            return;
        };
        let appearance = f.widgets.artwork_section.clone();
        click_control(&f, ControlRef::Dial(2));
        assert_eq!(f.widgets.binding_ui.control_kind(), ControlKind::Encoder);
        assert!(!appearance.is_visible(), "dials have no appearance to edit");
        click_control(&f, ControlRef::Zone(1));
        assert!(appearance.is_visible(), "touch sections keep it");
    });
}
