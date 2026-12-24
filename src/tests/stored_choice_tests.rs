//! Every other chooser of the editor keeps a stored choice it cannot offer: an OBS audio source,
//! an audio device, a font, a file, an application and a destination page. An unrelated edit
//! leaves what is stored as it was.
use super::action_catalog_tests::catalog_fixture;
use super::autosave_tests::Rig;
use super::preview_model_tests::model_fixture;
use super::studio_step_panel_tests::{click_control, one, open_step};
use super::*;
use sdeck_plus::{
    button_text::ButtonText,
    desktop_actions::DesktopAction,
    device_model::PLUS,
    features::FeatureAction,
    layers::{DisplayBinding, PageReturn},
    obs::ObsAction,
    preview_layout::ControlRef,
};

/// Stores `action`, `page_return` and `info` on key `key`, as an earlier session left them.
fn store(
    rig: &Rig,
    key: u8,
    action: &Action,
    page_return: Option<PageReturn>,
    info: Option<DisplayBinding>,
) {
    rig.layers
        .borrow_mut()
        .set_binding(
            "Base",
            &Trigger::KeyPress(key),
            action.clone(),
            page_return,
            info,
        )
        .unwrap();
}

fn held(rig: &Rig, key: u8) -> (Option<Action>, Option<PageReturn>, Option<DisplayBinding>) {
    let store = rig.layers.borrow();
    let trigger = Trigger::KeyPress(key);
    // A saved sound is kept as the app's link to it: compared by the file it names.
    let action = store
        .binding("Base", &trigger)
        .map(|action| sdeck_plus::asset_links::unlink_action(store.root(), &action));
    (
        action,
        store.page_return("Base", &trigger),
        store.display_binding("Base", &trigger),
    )
}

/// Selects key `key` and makes an edit that is about none of its choosers: a return to Base.
fn unrelated_edit(rig: &Rig, key: u8) {
    let ui = rig.ui();
    rig.select_key(key);
    ui.return_toggle.set_active(true);
    ui.autosave.flush();
    rig.answer();
    assert!(
        held(rig, key).1.is_some(),
        "the edit of key {key} is stored"
    );
}

#[test]
fn an_obs_source_and_an_audio_device_that_are_gone_stay_chosen() {
    run_gtk_test(|| {
        catalog_fixture("stored-devices", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let ui = rig.ui();
            let mute = Action::Feature(FeatureAction::Obs(ObsAction::ToggleMute("Old Mic".into())));
            let info = DisplayBinding::ObsVolume {
                input: "Old Desk".into(),
            };
            let output = Action::Feature(FeatureAction::Desktop(DesktopAction::SetAudioOutput {
                name: "gone".into(),
            }));
            store(&rig, 3, &mute, None, Some(info.clone()));
            store(&rig, 4, &output, None, None);

            rig.select_key(3);
            ui.info_obs.list(&["Mic"]);
            ui.feature_editor.obs_source().list(&["Mic"]);
            assert_eq!(ui.info_obs.selected_label(), "Old Desk (not in OBS now)");
            assert_eq!(
                ui.feature_editor.obs_source().selected_label(),
                "Old Mic (not in OBS now)"
            );
            unrelated_edit(&rig, 3);
            assert_eq!(held(&rig, 3).0, Some(mute));
            assert_eq!(held(&rig, 3).2, Some(info));

            rig.select_key(4);
            ui.feature_editor.offer_audio_devices();
            unrelated_edit(&rig, 4);
            assert_eq!(held(&rig, 4).0, Some(output));
        });
    });
}

#[test]
fn a_missing_sound_and_application_stay_as_written() {
    run_gtk_test(|| {
        catalog_fixture("stored-files", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let sound = Action::Feature(FeatureAction::Desktop(DesktopAction::PlayAudio {
                path: "/nonexistent/sound.wav".into(),
            }));
            let application = Action::Launch {
                executable: "/nonexistent/app".into(),
                args: vec!["one".into()],
            };
            store(&rig, 3, &sound, None, None);
            store(&rig, 4, &application, None, None);
            unrelated_edit(&rig, 3);
            unrelated_edit(&rig, 4);
            assert_eq!(held(&rig, 3).0, Some(sound));
            assert_eq!(held(&rig, 4).0, Some(application));
        });
    });
}

#[test]
fn a_destination_page_stays_chosen_and_goes_only_with_its_page() {
    run_gtk_test(|| {
        catalog_fixture("stored-pages", |widgets, layers, requests| {
            let rig = Rig::new(widgets, layers, requests);
            let ui = rig.ui();
            let go = Action::SwitchLayer("Studio".into());
            let back = PageReturn {
                layer: "Studio".into(),
                seconds: 9,
            };
            let command = Action::Command("true".into());
            store(&rig, 3, &go, None, None);
            store(&rig, 4, &command, Some(back.clone()), None);
            let refill = || {
                ui.refresh_layer_targets(&rig.layers.borrow().names());
                ui.load_selected_binding(rig.layers);
            };
            // The page lists change under the form: the stored pages stay chosen.
            rig.layers.borrow_mut().create("Another").unwrap();
            rig.select_key(3);
            refill();
            unrelated_edit(&rig, 3);
            assert_eq!(held(&rig, 3).0, Some(go));
            rig.select_key(4);
            refill();
            ui.return_seconds.set_text("12");
            ui.autosave.flush();
            rig.answer();
            assert_eq!(
                held(&rig, 4).1,
                Some(PageReturn {
                    seconds: 12,
                    ..back
                })
            );
            // With its page gone, the store drops what named it: no other page takes its place.
            rig.layers.borrow_mut().remove("Studio").unwrap();
            for key in [3, 4] {
                rig.select_key(key);
                refill();
            }
            assert!(!ui.return_toggle.is_active());
            rig.select_key(3);
            ui.info_toggle.set_active(true);
            ui.autosave.flush();
            rig.answer();
            assert_eq!(held(&rig, 3).0, None);
            assert_eq!(held(&rig, 4), (Some(command), None, None));
        });
    });
}

#[test]
fn a_font_that_is_not_installed_stays_chosen() {
    run_gtk_test(|| {
        let text = ButtonText {
            text: "Mute".into(),
            font_family: "Sdeck Imaginary Sans".into(),
            ..ButtonText::default()
        };
        let stored = text.clone();
        let Some(f) = model_fixture("stored-font", &PLUS, move |_, images| {
            images
                .set_button_text_in_layer("Base", ArtworkTarget::Keypad(3), stored)
                .unwrap();
        }) else {
            return;
        };
        click_control(&f, ControlRef::Key(3));
        open_step(&f, "How it looks");
        // Looking through the list chooses nothing.
        let fonts = one(&f, "text-options-font")
            .downcast::<gtk::MenuButton>()
            .unwrap();
        fonts.popup();
        fonts.popdown();
        let size = one(&f, "text-options-size")
            .downcast::<gtk::Entry>()
            .unwrap();
        size.set_text("33");
        f.widgets.binding_ui.autosave.flush();
        let kept = f
            .artwork
            .store
            .borrow()
            .as_ref()
            .unwrap()
            .button_text_in_layer("Base", ArtworkTarget::Keypad(3))
            .cloned();
        assert_eq!(
            kept,
            Some(ButtonText {
                font_size: 33,
                ..text
            })
        );
    });
}
