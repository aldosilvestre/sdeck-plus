//! Dial presets: turn/press configurations of a dial, offered in the picker and draggable onto
//! any dial of the deck.
use crate::*;
use action_catalog::drop_target;
use sdeck_plus::{
    desktop_actions::{
        DesktopAction as D, MediaCommand as M, ScrollDirection, VolumeDirection,
        DEFAULT_VOLUME_STEP,
    },
    device_control::DeviceAction,
    features::FeatureAction,
    organization::NavigationAction as N,
};

#[derive(Clone, Copy)]
enum DialEvent {
    Press,
    Clockwise,
    CounterClockwise,
}

impl DialEvent {
    fn trigger(self, dial: u8) -> Trigger {
        match self {
            Self::Press => Trigger::EncoderPress(dial),
            Self::Clockwise => Trigger::EncoderClockwise(dial),
            Self::CounterClockwise => Trigger::EncoderCounterClockwise(dial),
        }
    }
}

/// What to put on a dial; only the listed events are replaced.
struct Preset {
    label: &'static str,
    summary: &'static str,
    events: Vec<(DialEvent, Action)>,
}

/// A preset as the picker lists it.
pub(crate) struct PresetRow {
    pub(crate) label: &'static str,
    pub(crate) summary: &'static str,
    pub(crate) icon: BindingIcon,
}

/// Every preset, in the order [`DialPreset`] indexes them.
pub(crate) fn rows() -> Vec<PresetRow> {
    presets()
        .into_iter()
        .map(|preset| PresetRow {
            // The microphone preset shows a microphone, not the speaker its volume steps share.
            icon: if preset.label == "Microphone" {
                BindingIcon::AudioInput
            } else {
                preset
                    .events
                    .first()
                    .map_or(BindingIcon::Generic, |(_, action)| {
                        BindingIcon::for_action(action)
                    })
            },
            label: preset.label,
            summary: preset.summary,
        })
        .collect()
}

/// The payload of a dragged preset: its index in [`rows`].
#[derive(Clone, Copy, glib::Boxed)]
#[boxed_type(name = "SdeckDialPreset")]
pub(crate) struct DialPreset(pub(crate) usize);

fn desktop(action: D) -> Action {
    Action::Feature(FeatureAction::Desktop(action))
}

fn presets() -> Vec<Preset> {
    use DialEvent::{Clockwise, CounterClockwise, Press};
    let scroll = |direction| {
        desktop(D::MouseScroll {
            direction,
            ticks: 1,
        })
    };
    vec![
        Preset {
            label: "Volume",
            summary: "Turn: volume · Press: mute",
            events: vec![
                (Clockwise, desktop(D::Media(M::VolumeUp))),
                (CounterClockwise, desktop(D::Media(M::VolumeDown))),
                (Press, desktop(D::Media(M::Mute))),
            ],
        },
        Preset {
            label: "Microphone",
            summary: "Turn: input volume · Press: mute microphone",
            events: vec![
                (
                    Clockwise,
                    desktop(D::InputVolumeStep {
                        direction: VolumeDirection::Up,
                        percent: DEFAULT_VOLUME_STEP,
                    }),
                ),
                (
                    CounterClockwise,
                    desktop(D::InputVolumeStep {
                        direction: VolumeDirection::Down,
                        percent: DEFAULT_VOLUME_STEP,
                    }),
                ),
                (Press, desktop(D::ToggleInputMute)),
            ],
        },
        Preset {
            label: "Brightness",
            summary: "Turn: dim or brighten the device",
            events: vec![
                (
                    Clockwise,
                    Action::Feature(FeatureAction::Device(DeviceAction::AdjustBrightness(10))),
                ),
                (
                    CounterClockwise,
                    Action::Feature(FeatureAction::Device(DeviceAction::AdjustBrightness(-10))),
                ),
            ],
        },
        Preset {
            label: "Tracks",
            summary: "Turn: next or previous · Press: play / pause",
            events: vec![
                (Clockwise, desktop(D::Media(M::Next))),
                (CounterClockwise, desktop(D::Media(M::Previous))),
                (Press, desktop(D::Media(M::PlayPause))),
            ],
        },
        Preset {
            label: "Scroll",
            summary: "Turn: scroll the page down or up",
            events: vec![
                (Clockwise, scroll(ScrollDirection::Down)),
                (CounterClockwise, scroll(ScrollDirection::Up)),
            ],
        },
        Preset {
            label: "Pages",
            summary: "Turn: next or previous keypad page",
            events: vec![
                (
                    Clockwise,
                    Action::Feature(FeatureAction::Navigation(N::NextPage)),
                ),
                (
                    CounterClockwise,
                    Action::Feature(FeatureAction::Navigation(N::PreviousPage)),
                ),
            ],
        },
    ]
}

/// What assigning a preset touches.
#[derive(Clone)]
pub(crate) struct PresetTarget {
    pub(crate) ui: BindingUi,
    pub(crate) layers: Rc<RefCell<LayerStore>>,
    pub(crate) heading: Label,
    pub(crate) runtime: feature_runtime::FeatureRuntime,
    pub(crate) artwork: ArtworkUi,
}

impl PresetTarget {
    /// Put preset `preset` on dial `dial` (zero-based) as one edit; `widgets` are the deck's
    /// controls in the preview's catalogue order.
    pub(crate) fn assign(&self, preset: usize, dial: usize, widgets: &[gtk::Widget]) -> bool {
        let Self {
            ui,
            layers,
            heading,
            runtime,
            artwork,
        } = self;
        let presets = presets();
        let Some(preset) = presets.get(preset) else {
            return false;
        };
        let number = (dial + 1) as u8;
        // What was typed for the control shown now is saved to it before the preset.
        ui.autosave.flush();
        let Some(layer) = dropdown_value(&ui.layer_model, ui.layer_picker.selected()) else {
            ui.error("Select a profile or page.");
            return false;
        };
        if ui
            .select_control(ControlKind::Encoder, Some(number), true)
            .is_err()
        {
            return false;
        }
        // All or nothing: the events are bound on a copy of the store, which replaces it only
        // when every one worked and the write was queued. A refusal (an import or a key swap is
        // running) or a failed step leaves the store, and the message that says why, as they are.
        let committed =
            runtime.commit_recorded_edit(&layer, ControlKind::Encoder, number, |store| {
                for (event, action) in &preset.events {
                    // A replaced event keeps no page return or live information.
                    let trigger = event.trigger(number);
                    store.set_return(&layer, &trigger, None)?;
                    store.set_info(&layer, &trigger, None)?;
                    store.bind(&layer, trigger, action.clone())?;
                }
                Ok(())
            });
        match committed {
            Ok(((), id, edit)) => {
                ui.autosave.recorded(edit, id, false);
            }
            Err(feature_runtime::CommitError::Refused(refusal)) => {
                ui.error(refusal.message());
                return false;
            }
            Err(feature_runtime::CommitError::Invalid(error)) => {
                ui.error(&format!("Could not assign {}: {error}", preset.label));
                return false;
            }
        }
        // The preset replaces what an unfinished form of this dial was for.
        ui.autosave.discard_draft();
        // The first dial's widget follows every key and the strip.
        set_selected_control(widgets, preview::first_dial_widget(ui.model.get()) + dial);
        heading.set_text(&control_heading(ControlKind::Encoder, Some(number)));
        ui.control_chosen();
        ui.load_selected_binding(layers);
        ui.status.set_text(&format!(
            "Dial {number} set to {}; saving to disk…",
            preset.label
        ));
        ui.refresh_summaries(layers);
        artwork.refresh(true);
        true
    }
}

/// Make the dials of the deck accept dragged presets; `assigned` hears each preset dropped.
pub(crate) fn connect_drops(
    widgets: &Rc<Vec<gtk::Widget>>,
    target_of: PresetTarget,
    assigned: Rc<dyn Fn(usize)>,
) {
    let model = target_of.ui.model.get();
    let weak: Vec<_> = widgets.iter().map(ObjectExt::downgrade).collect();
    for (dial, control) in widgets
        .iter()
        .skip(preview::first_dial_widget(model))
        .take(usize::from(model.dials))
        .enumerate()
    {
        // A distinct boxed type keeps presets apart from keys and key swapping.
        let target = drop_target::<DialPreset>(control);
        let (control_ref, weak) = (control.downgrade(), weak.clone());
        let (target_of, assigned) = (target_of.clone(), assigned.clone());
        target.connect_drop(move |_, value, _, _| {
            if let Some(control) = control_ref.upgrade() {
                control.remove_css_class("action-drop-target");
            }
            value.get::<DialPreset>().is_ok_and(|preset| {
                let widgets: Vec<_> = weak.iter().filter_map(glib::WeakRef::upgrade).collect();
                assigned(preset.0);
                target_of.assign(preset.0, dial, &widgets)
            })
        });
        control.add_controller(target);
    }
}
