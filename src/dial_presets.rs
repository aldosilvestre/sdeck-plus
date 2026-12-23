//! Dial presets: draggable turn/press configurations for the four dials.
use crate::*;
use action_catalog::row_button;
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

/// The payload of a dragged preset: its index in [`presets`].
#[derive(Clone, Copy, glib::Boxed)]
#[boxed_type(name = "SdeckDialPreset")]
struct DialPreset(usize);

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

type Assign = Rc<dyn Fn(usize, usize) -> bool>;

/// Build the Dials tab and make the dial previews accept its presets.
pub(crate) fn connect(
    selected: Rc<Vec<gtk::Widget>>,
    ui: &BindingUi,
    layers: &Rc<RefCell<LayerStore>>,
    heading: &Label,
    runtime: &feature_runtime::FeatureRuntime,
    artwork: &ArtworkUi,
) -> GtkBox {
    let presets = Rc::new(presets());
    let assign: Assign = {
        let ui = ui.clone();
        let layers = layers.clone();
        let heading = heading.clone();
        let runtime = runtime.clone();
        let artwork = artwork.clone();
        let presets = presets.clone();
        let widgets: Vec<_> = selected.iter().map(ObjectExt::downgrade).collect();
        // The first dial's widget follows every key and the strip.
        let dial_offset = preview::first_dial_widget(ui.model.get());
        Rc::new(move |preset, dial| {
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
            // All or nothing: the events are bound on a copy of the store, which replaces it
            // only when every one worked and the write was queued. A refusal (an import or a
            // key swap is running) or a failed step leaves the store, and the message that says
            // why, as they are.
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
            let controls: Vec<_> = widgets.iter().filter_map(glib::WeakRef::upgrade).collect();
            set_selected_control(&controls, dial_offset + dial);
            heading.set_text(&control_heading(ControlKind::Encoder, Some(number)));
            ui.load_selected_binding(&layers);
            ui.status.set_text(&format!(
                "Dial {number} set to {}; saving to disk…",
                preset.label
            ));
            ui.refresh_summaries(&layers);
            artwork.refresh(true);
            true
        })
    };

    let page = GtkBox::new(Orientation::Vertical, 8);
    page.append(&ui::helper(
        "Drag a preset onto a dial, or select a dial and click one. A preset replaces only the events it lists.",
    ));
    let list = GtkBox::new(Orientation::Vertical, 2);
    list.add_css_class("catalog-rows");
    for (index, preset) in presets.iter().enumerate() {
        // The microphone preset shows a microphone, not the speaker its volume steps share.
        let icon = if preset.label == "Microphone" {
            BindingIcon::AudioInput
        } else {
            preset
                .events
                .first()
                .map_or(BindingIcon::Generic, |(_, action)| {
                    BindingIcon::for_action(action)
                })
        };
        let row = row_button(
            preset.label,
            Some(preset.summary),
            icon,
            &format!(
                "Drag {} onto a dial, or click to assign to the selected dial.",
                preset.label
            ),
        );
        let source = gtk::DragSource::builder()
            .actions(gtk::gdk::DragAction::COPY)
            .build();
        source.connect_prepare(move |_, _, _| {
            Some(gtk::gdk::ContentProvider::for_value(
                &DialPreset(index).to_value(),
            ))
        });
        let weak = row.downgrade();
        source.connect_drag_begin(move |source, _| {
            if let Some(row) = weak.upgrade() {
                source.set_icon(Some(&gtk::WidgetPaintable::new(Some(&row))), 16, 16);
            }
        });
        row.add_controller(source);
        let ui = ui.clone();
        let assign = assign.clone();
        let dials = ui.model.get().dials;
        row.connect_clicked(
            move |_| match ui.control_number().and_then(|n| n.checked_sub(1)) {
                Some(dial) if ui.control_kind() == ControlKind::Encoder && dial < dials => {
                    assign(index, usize::from(dial));
                }
                _ => ui.error("Select a dial before assigning a preset."),
            },
        );
        list.append(&row);
    }
    page.append(&list);

    let model = ui.model.get();
    for (dial, control) in selected
        .iter()
        .skip(preview::first_dial_widget(model))
        .take(usize::from(model.dials))
        .enumerate()
    {
        // A distinct boxed type keeps presets apart from keys and key swapping.
        let target = gtk::DropTarget::new(DialPreset::static_type(), gtk::gdk::DragAction::COPY);
        let weak = control.downgrade();
        target.connect_enter(move |_, _, _| {
            if let Some(control) = weak.upgrade() {
                control.add_css_class("action-drop-target");
            }
            gtk::gdk::DragAction::COPY
        });
        let weak = control.downgrade();
        target.connect_leave(move |_| {
            if let Some(control) = weak.upgrade() {
                control.remove_css_class("action-drop-target");
            }
        });
        let weak = control.downgrade();
        let assign = assign.clone();
        target.connect_drop(move |_, value, _, _| {
            if let Some(control) = weak.upgrade() {
                control.remove_css_class("action-drop-target");
            }
            value
                .get::<DialPreset>()
                .is_ok_and(|preset| assign(preset.0, dial))
        });
        control.add_controller(target);
    }
    page
}
