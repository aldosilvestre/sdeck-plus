use super::action_catalog_tests::catalog_fixture;
use super::*;
use sdeck_plus::{
    desktop_actions::{DesktopAction, MediaCommand, VolumeDirection},
    device_control::DeviceAction,
    features::FeatureAction,
};

fn media(command: MediaCommand) -> Action {
    Action::Feature(FeatureAction::Desktop(DesktopAction::Media(command)))
}

/// Drag a dial preset onto one of the four dial previews. Presets are listed while a dial is
/// selected, so one is selected first when none is.
pub(super) fn preset_drop(widgets: &MonitorWidgets, caption: &str, dial: usize) -> bool {
    if widgets.binding_ui.control_kind() != ControlKind::Encoder {
        widgets.encoder_widgets[dial]
            .clone()
            .downcast::<Button>()
            .unwrap()
            .emit_clicked();
    }
    let row = super::plugin_ui_tests::picker_row(widgets, caption);
    let controllers = row.observe_controllers();
    let source = (0..controllers.n_items())
        .find_map(|index| controllers.item(index)?.downcast::<gtk::DragSource>().ok())
        .unwrap();
    let provider = source
        .emit_by_name::<Option<gtk::gdk::ContentProvider>>("prepare", &[&0.0f64, &0.0f64])
        .unwrap();
    let kind = provider.formats().types()[0];
    let controllers = widgets.encoder_widgets[dial].observe_controllers();
    let target = (0..controllers.n_items())
        .filter_map(|index| controllers.item(index)?.downcast::<gtk::DropTarget>().ok())
        .find(|target| {
            target
                .formats()
                .is_some_and(|formats| formats.types().contains(&kind))
        })
        .expect("dial preset target");
    let value = provider.value(kind).unwrap();
    target.emit_by_name::<bool>("drop", &[&glib::BoxedValue(value), &0.0f64, &0.0f64])
}

#[test]
fn dropping_volume_preset_on_a_dial_assigns_turn_and_press_without_executing() {
    run_gtk_test(|| {
        catalog_fixture("dial-volume", |widgets, layers, requests| {
            while requests.try_recv().is_ok() {}
            assert!(preset_drop(widgets, "Volume", 1));
            let store = layers.borrow();
            assert_eq!(
                store.binding("Base", &Trigger::EncoderClockwise(2)),
                Some(media(MediaCommand::VolumeUp))
            );
            assert_eq!(
                store.binding("Base", &Trigger::EncoderCounterClockwise(2)),
                Some(media(MediaCommand::VolumeDown))
            );
            assert_eq!(
                store.binding("Base", &Trigger::EncoderPress(2)),
                Some(media(MediaCommand::Mute))
            );
            assert_eq!(widgets.binding_ui.control_kind(), ControlKind::Encoder);
            assert_eq!(widgets.binding_ui.control_number(), Some(2));
            let mut saved = false;
            while let Ok(command) = requests.try_recv() {
                match command {
                    LayerCommand::SaveBinding(..) => saved = true,
                    LayerCommand::Execute { .. } => panic!("assigning must not execute"),
                    _ => {}
                }
            }
            assert!(saved, "drop must enqueue persistence");
        })
    });
}

#[test]
fn dropping_the_microphone_preset_assigns_input_volume_turns_and_mute_without_executing() {
    run_gtk_test(|| {
        catalog_fixture("dial-microphone", |widgets, layers, requests| {
            while requests.try_recv().is_ok() {}
            assert!(preset_drop(widgets, "Microphone", 0));
            let input = |action| Action::Feature(FeatureAction::Desktop(action));
            let store = layers.borrow();
            assert_eq!(
                store.binding("Base", &Trigger::EncoderClockwise(1)),
                Some(input(DesktopAction::InputVolumeStep {
                    direction: VolumeDirection::Up,
                    percent: 5
                }))
            );
            assert_eq!(
                store.binding("Base", &Trigger::EncoderCounterClockwise(1)),
                Some(input(DesktopAction::InputVolumeStep {
                    direction: VolumeDirection::Down,
                    percent: 5
                }))
            );
            assert_eq!(
                store.binding("Base", &Trigger::EncoderPress(1)),
                Some(input(DesktopAction::ToggleInputMute))
            );
            while let Ok(command) = requests.try_recv() {
                assert!(
                    !matches!(command, LayerCommand::Execute { .. }),
                    "assigning must not execute"
                );
            }
        })
    });
}

#[test]
fn dropping_a_preset_keeps_dial_events_it_does_not_define() {
    run_gtk_test(|| {
        catalog_fixture("dial-keep", |widgets, layers, _requests| {
            layers
                .borrow_mut()
                .bind(
                    "Base",
                    Trigger::EncoderPress(1),
                    Action::Command("keep".into()),
                )
                .unwrap();
            assert!(preset_drop(widgets, "Brightness", 0));
            let store = layers.borrow();
            assert_eq!(
                store.binding("Base", &Trigger::EncoderClockwise(1)),
                Some(Action::Feature(FeatureAction::Device(
                    DeviceAction::AdjustBrightness(10)
                )))
            );
            assert_eq!(
                store.binding("Base", &Trigger::EncoderPress(1)),
                Some(Action::Command("keep".into()))
            );
        })
    });
}

#[test]
fn dial_presets_drop_an_unfinished_draft_elsewhere_without_asking() {
    run_gtk_test(|| {
        catalog_fixture("dial-dirty", |widgets, layers, _requests| {
            widgets.binding_ui.action_picker.set_selected(1);
            assert!(widgets.binding_ui.is_dirty());
            assert!(preset_drop(widgets, "Volume", 2), "drop is accepted");
            // The draft was never saved, so there is nothing to ask about: the preset applies.
            assert!(
                gtk::Window::toplevels()
                    .snapshot()
                    .into_iter()
                    .filter_map(|window| window.downcast::<gtk::MessageDialog>().ok())
                    .all(|dialog| !dialog.is_visible()),
                "no prompt"
            );
            assert_eq!(
                layers
                    .borrow()
                    .binding("Base", &Trigger::EncoderClockwise(3)),
                Some(media(MediaCommand::VolumeUp))
            );
            assert_eq!(
                layers.borrow().binding("Base", &Trigger::KeyPress(1)),
                None,
                "the unfinished draft saved nothing"
            );
        })
    });
}
