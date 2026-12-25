//! One model's binding editor: its widgets and state, how it is built, what its watchers
//! hear, and the summaries drawn around the preview.

use crate::{
    add_plugin_row, autosave, binding_icon, bound_layer_picker, descendant_label, dropdown_value,
    feature_editor, feature_runtime, info_tooltip, labeled, plugin_ui, preview, shortcut_reference,
    ui, DIAL_ICON_SIZE,
};
use gtk::{prelude::*, Box as GtkBox, CheckButton, Entry, Label, Orientation, TextView};
use sdeck_plus::{
    binding_editor::{control_summary, ControlKind},
    binding_icons::BindingIcon,
    layers::LayerStore,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

mod fields;
mod info;
mod selection;

/// What [`BindingUi::batch`] holds back.
#[derive(Default)]
struct Batch {
    depth: Cell<u32>,
    pending: Cell<Option<EditorChange>>,
}

/// Reports what was held back when the outermost editor operation ends.
pub(crate) struct Batching {
    batch: Rc<Batch>,
    watchers: Rc<RefCell<Vec<EditorWatcher>>>,
}

impl Drop for Batching {
    fn drop(&mut self) {
        let depth = self.batch.depth.get().saturating_sub(1);
        self.batch.depth.set(depth);
        if depth == 0 {
            if let Some(change) = self.batch.pending.take() {
                report(&self.watchers, change);
            }
        }
    }
}

/// Tells every watcher of the editor about `change`, dropping those that are gone.
fn report(watchers: &RefCell<Vec<EditorWatcher>>, change: EditorChange) {
    let listening = watchers.borrow().clone();
    let gone: Vec<EditorWatcher> = listening
        .into_iter()
        .filter(|watcher| !watcher(change))
        .collect();
    if !gone.is_empty() {
        watchers
            .borrow_mut()
            .retain(|watcher| !gone.iter().any(|old| Rc::ptr_eq(watcher, old)));
    }
}

#[derive(Clone)]
pub(crate) struct BindingUi {
    pub(crate) layer_picker: gtk::DropDown,
    pub(crate) layer_model: gtk::StringList,
    pub(crate) control_picker: gtk::DropDown,
    pub(crate) control_number_picker: gtk::DropDown,
    pub(crate) control_number_model: gtk::StringList,
    pub(crate) event_picker: gtk::DropDown,
    pub(crate) event_model: gtk::StringList,
    pub(crate) action_picker: gtk::DropDown,
    pub(crate) layer_target_picker: gtk::DropDown,
    pub(crate) layer_target_model: gtk::StringList,
    pub(crate) text_entry: Entry,
    pub(crate) application_entry: Entry,
    pub(crate) args_view: TextView,
    pub(crate) super_mod: gtk::ToggleButton,
    pub(crate) shift_mod: gtk::ToggleButton,
    pub(crate) ctrl_mod: gtk::ToggleButton,
    pub(crate) alt_mod: gtk::ToggleButton,
    pub(crate) status: Label,
    pub(crate) layer_target_row: GtkBox,
    pub(crate) text_row: GtkBox,
    pub(crate) application_row: GtkBox,
    pub(crate) args_row: GtkBox,
    pub(crate) modifier_row: GtkBox,
    pub(crate) feature_editor: feature_editor::FeatureEditor,
    /// The session's view of installed plugins and the form for their actions.
    pub(crate) plugins: plugin_ui::PluginHub,
    pub(crate) plugin_editor: plugin_ui::PluginEditor,
    pub(crate) action_guidance: Label,
    pub(crate) hold_toggle: CheckButton,
    pub(crate) hold_reset: Rc<Cell<bool>>,
    pub(crate) return_toggle: CheckButton,
    pub(crate) return_target: gtk::DropDown,
    pub(crate) return_model: gtk::StringList,
    pub(crate) return_seconds: Entry,
    pub(crate) return_row: GtkBox,
    pub(crate) info_toggle: CheckButton,
    pub(crate) info_kind: gtk::DropDown,
    pub(crate) info_source: gtk::DropDown,
    info_source_row: GtkBox,
    pub(crate) info_location: Entry,
    pub(crate) info_row: GtkBox,
    pub(crate) info_location_row: GtkBox,
    pub(crate) info_plugin_editor: plugin_ui::PluginEditor,
    /// The OBS audio source both OBS information types choose from (never typed).
    pub(crate) info_obs: feature_runtime::obs_sources::ObsSourcePicker,
    /// The model the preview shows; the slots below follow it.
    pub(crate) model: Rc<Cell<&'static sdeck_plus::device_model::DeviceModel>>,
    // The keys, then the touch strip, then the dials (`summary` finds one by control).
    pub(crate) summaries: preview::ModelSlots<Label>,
    /// Short assigned-action captions drawn under the preview dials.
    pub(crate) dial_legends: preview::ModelSlots<Label>,
    /// The caption's action icon, drawn on each preview knob (preview-only).
    pub(crate) dial_icons: preview::ModelSlots<gtk::DrawingArea>,
    /// Swipe, tap and hold badges in the preview strip's header line.
    pub(crate) gesture_badges: GtkBox,
    pub(crate) shortcut_preview: Label,
    /// The chosen event and action in words ("Press · Shortcut"), for step summaries.
    pub(crate) selection_summary: Label,
    /// Fingerprint of the editor as last loaded or saved; `None` until the first load.
    pub(crate) baseline: std::rc::Rc<RefCell<Option<String>>>,
    /// Saves what is edited as it is edited, and takes it back.
    pub(crate) autosave: autosave::Autosave,
    /// What shows the editor's state (the step panel).
    watchers: Rc<RefCell<Vec<EditorWatcher>>>,
    batch: Rc<Batch>,
    /// The picker entries chosen lately, newest first.
    recent: Rc<RefCell<Vec<String>>>,
    /// Where results and errors show: the editor has no inline message line.
    pub(crate) toast: ui::Toast,
}

/// What an [`EditorWatcher`] is told.
/// In the order of what matters when an operation reports several.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum EditorChange {
    /// The editor shows something else, or the stores changed.
    Shown,
    /// The user chose a control.
    Chosen,
    /// The user gave the control an action outside the panel (a quick start): its form is what
    /// is to be seen.
    Asked,
}

/// Told of an [`EditorChange`] until it returns `false`.
type EditorWatcher = Rc<dyn Fn(EditorChange) -> bool>;

/// How many chosen picker entries are remembered.
const RECENT_KEPT: usize = 8;

impl BindingUi {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        layer_picker: gtk::DropDown,
        layer_model: gtk::StringList,
        control_picker: gtk::DropDown,
        control_number_picker: gtk::DropDown,
        control_number_model: gtk::StringList,
        event_picker: gtk::DropDown,
        event_model: gtk::StringList,
        action_picker: gtk::DropDown,
        layer_target_picker: gtk::DropDown,
        layer_target_model: gtk::StringList,
        text_entry: Entry,
        application_entry: Entry,
        args_view: TextView,
        super_mod: gtk::ToggleButton,
        shift_mod: gtk::ToggleButton,
        ctrl_mod: gtk::ToggleButton,
        alt_mod: gtk::ToggleButton,
        status: Label,
        layer_target_row: GtkBox,
        text_row: GtkBox,
        application_row: GtkBox,
        args_row: GtkBox,
        modifier_row: GtkBox,
        toast: ui::Toast,
    ) -> Self {
        // The closed button names the chosen More action instead of "•••";
        // menu rows keep one icon per action type.
        let more_icon = Rc::new(Cell::new(BindingIcon::More));
        let closed_more = more_icon.clone();
        binding_icon::icon_dropdown_with(
            &action_picker,
            Rc::new(move |position| match position {
                5 => closed_more.get(),
                _ => BindingIcon::for_action_type(position),
            }),
            Rc::new(BindingIcon::for_action_type),
        );
        status.connect_label_notify(ui::clear_feedback);
        let action_guidance = ui::helper("");
        shortcut_reference::connect(&action_guidance);
        let return_toggle = CheckButton::with_label("Return to a page afterwards");
        return_toggle.set_tooltip_text(Some(
            "After this action runs, move once to the page you choose.",
        ));
        let return_model = gtk::StringList::new(&[]);
        let return_target = gtk::DropDown::new(Some(return_model.clone()), gtk::Expression::NONE);
        bound_layer_picker(&return_target);
        let return_seconds = Entry::builder()
            .text("60")
            .placeholder_text("90")
            .width_chars(8)
            .build();
        let return_row = GtkBox::new(Orientation::Vertical, 12);
        return_row.append(&labeled(
            "Return to (profile, folder or page)",
            &return_target,
        ));
        return_row.append(&labeled(
            "After how many seconds (1–86400)",
            &return_seconds,
        ));
        return_row.set_visible(false);
        let row = return_row.clone();
        return_toggle.connect_toggled(move |toggle| row.set_visible(toggle.is_active()));
        let plugins = plugin_ui::PluginHub::default();
        let info_toggle = CheckButton::with_label("Show live information on the key");
        // The caption wraps so the narrow catalog column is not pinned by its width.
        if let Some(label) = descendant_label(info_toggle.upcast_ref()) {
            label.set_wrap(true);
            label.set_xalign(0.0);
        }
        // `set_model` names the controls of the model the editor describes.
        info_toggle.set_tooltip_text(Some(&info_tooltip(&sdeck_plus::device_model::PLUS)));
        let labels: Vec<&str> = sdeck_plus::info::InfoSource::ALL
            .iter()
            .map(|source| source.label())
            .collect();
        let info_kind = gtk::DropDown::from_strings(&[
            "Built-in information",
            "Plugin display value",
            "OBS audio signal meter",
            "OBS source volume",
        ]);
        let info_source = gtk::DropDown::from_strings(&labels);
        let info_source_row = labeled("Information to show", &info_source);
        let info_location = Entry::builder()
            .placeholder_text("Madrid or 40.4,-3.7")
            .hexpand(true)
            .build();
        let info_location_row = labeled(
            "Weather location (city or latitude,longitude)",
            &info_location,
        );
        info_location_row.set_visible(false);
        let info_plugin_editor = plugin_ui::PluginEditor::new_information(&plugins);
        let info_obs = feature_runtime::obs_sources::ObsSourcePicker::new();
        let info_row = GtkBox::new(Orientation::Vertical, 12);
        info_row.append(&labeled("Information type", &info_kind));
        info_row.append(&info_source_row);
        info_row.append(&info_location_row);
        info_row.append(&*info_plugin_editor);
        info_row.append(info_obs.row());
        info_row.set_visible(false);
        let refresh_info = {
            let toggle = info_toggle.clone();
            let kind = info_kind.clone();
            let source = info_source.clone();
            let source_row = info_source_row.clone();
            let row = info_row.clone();
            let location = info_location_row.clone();
            let plugin = info_plugin_editor.clone();
            let obs = info_obs.row().clone();
            move || {
                let on = toggle.is_active() && toggle.get_visible();
                row.set_visible(on);
                let selected = kind.selected();
                source_row.set_visible(on && selected == 0);
                location.set_visible(
                    on && selected == 0
                        && sdeck_plus::info::InfoSource::ALL.get(source.selected() as usize)
                            == Some(&sdeck_plus::info::InfoSource::Weather),
                );
                plugin.set_visible(on && selected == 1);
                // The meter and the volume choose their source from the same dropdown.
                obs.set_visible(on && matches!(selected, 2 | 3));
            }
        };
        let refresh = refresh_info.clone();
        info_toggle.connect_toggled(move |_| refresh());
        let refresh = refresh_info.clone();
        info_source.connect_selected_notify(move |_| refresh());
        info_kind.connect_selected_notify(move |_| refresh_info());
        let shortcut_preview = Label::new(None);
        shortcut_preview.add_css_class("muted");
        shortcut_preview.set_xalign(0.0);
        shortcut_preview.set_visible(false);
        modifier_row.append(&shortcut_preview);
        let ui = Self {
            layer_picker,
            layer_model,
            control_picker,
            control_number_picker,
            control_number_model,
            event_picker,
            event_model,
            action_picker,
            layer_target_picker,
            layer_target_model,
            text_entry,
            application_entry,
            args_view,
            super_mod,
            shift_mod,
            ctrl_mod,
            alt_mod,
            status,
            layer_target_row,
            text_row,
            application_row,
            args_row,
            modifier_row,
            feature_editor: feature_editor::FeatureEditor::new(),
            plugin_editor: plugin_ui::PluginEditor::new(&plugins),
            plugins,
            action_guidance,
            hold_toggle: sdeck_plus::key_hold_editor::hold_toggle(),
            hold_reset: Rc::new(Cell::new(false)),
            return_toggle,
            return_target,
            return_model,
            return_seconds,
            return_row,
            info_toggle,
            info_kind,
            info_source,
            info_source_row,
            info_location,
            info_row,
            info_location_row,
            info_plugin_editor,
            info_obs,
            model: Rc::new(Cell::new(&sdeck_plus::device_model::PLUS)),
            summaries: preview::ModelSlots::new(
                (0..preview::widest(|model| {
                    model.keys() + 1 + model.dials + model.touch_buttons
                }))
                    .map(|_| {
                        let label = Label::new(None);
                        label.add_css_class("muted");
                        label.set_xalign(0.0);
                        label.set_ellipsize(gtk::pango::EllipsizeMode::End);
                        label.set_width_chars(10);
                        label.set_max_width_chars(12);
                        label.set_tooltip_text(Some(
                            "Assignments in the selected page. CW = clockwise; CCW = counterclockwise. Exact ticks are legacy overrides. Select an event for full action details.",
                        ));
                        label
                    })
                    .collect(),
                13,
            ),
            dial_legends: preview::ModelSlots::new(
                (0..preview::widest(|model| model.dials))
                    .map(|_| {
                        let label = Label::new(None);
                        label.add_css_class("dial-legend");
                        label.set_ellipsize(gtk::pango::EllipsizeMode::End);
                        label.set_max_width_chars(12);
                        label.set_visible(false);
                        label
                    })
                    .collect(),
                4,
            ),
            gesture_badges: {
                let row = GtkBox::new(Orientation::Horizontal, 4);
                row.add_css_class("gesture-badges");
                row.set_valign(gtk::Align::Center);
                row
            },
            dial_icons: preview::ModelSlots::new(
                (0..preview::widest(|model| model.dials))
                    .map(|_| {
                        let icon = binding_icon::binding_icon(BindingIcon::Generic);
                        icon.add_css_class("dial-icon");
                        icon.set_size_request(DIAL_ICON_SIZE, DIAL_ICON_SIZE);
                        icon.set_can_target(false);
                        icon.set_visible(false);
                        icon
                    })
                    .collect(),
                4,
            ),
            shortcut_preview,
            selection_summary: Label::new(None),
            baseline: std::rc::Rc::new(RefCell::new(None)),
            autosave: autosave::Autosave::new(),
            watchers: Rc::default(),
            batch: Rc::default(),
            recent: Rc::default(),
            toast,
        };
        ui.connect_dirty_tracking();
        let weak = ui.action_picker.downgrade();
        let hub = ui.plugins.clone();
        ui.plugins.on_change(move || {
            let Some(picker) = weak.upgrade() else {
                return false;
            };
            if !hub.plugins().is_empty() {
                add_plugin_row(&picker);
            }
            true
        });
        let picker = ui.action_picker.downgrade();
        ui.feature_editor.connect_icon_changed(move |icon| {
            let icon = icon.unwrap_or(BindingIcon::More);
            more_icon.set(icon);
            if let Some(picker) = picker.upgrade().filter(|picker| picker.selected() == 5) {
                binding_icon::set_closed_icon(&picker, icon);
            }
        });
        ui
    }

    /// Calls `watcher` after each change of what the editor shows, until it returns `false`.
    pub(crate) fn watch(&self, watcher: impl Fn(EditorChange) -> bool + 'static) {
        self.watchers.borrow_mut().push(Rc::new(watcher));
    }

    fn tell(&self, change: EditorChange) {
        if !self.defer(change) {
            report(&self.watchers, change);
        }
    }

    /// Gather what the watchers are to hear until the returned value is dropped. One editor
    /// operation loads the selection several times over (its selectors feed each other), and a
    /// watcher that repaints the panel must do so once, not each time. Operations nest: the
    /// outermost reports.
    #[must_use = "the changes are reported when this is dropped"]
    pub(crate) fn batch(&self) -> Batching {
        self.batch.depth.set(self.batch.depth.get() + 1);
        Batching {
            batch: self.batch.clone(),
            watchers: self.watchers.clone(),
        }
    }

    /// Whether an editor operation is running; its end then reports `change`.
    pub(crate) fn defer(&self, change: EditorChange) -> bool {
        if self.batch.depth.get() == 0 {
            return false;
        }
        // That the user chose the control is not lost under what is only shown again.
        self.batch
            .pending
            .set(self.batch.pending.get().max(Some(change)));
        true
    }

    /// The user chose a control, on the deck or by giving it something.
    pub(crate) fn control_chosen(&self) {
        self.tell(EditorChange::Chosen);
    }

    /// The control was given an action outside the panel.
    pub(crate) fn action_asked(&self) {
        self.tell(EditorChange::Asked);
    }

    /// Remember the picker entry `id` as the latest chosen.
    pub(crate) fn used(&self, id: &str) {
        let mut recent = self.recent.borrow_mut();
        recent.retain(|used| used != id);
        recent.insert(0, id.to_owned());
        recent.truncate(RECENT_KEPT);
    }

    /// The picker entries chosen lately, newest first.
    pub(crate) fn recent(&self) -> Vec<String> {
        self.recent.borrow().clone()
    }

    /// Show a result in the toast: a success closes itself, a failure stays until dismissed.
    /// `status` keeps a copy as the editor's state; it is never shown in the window.
    pub(crate) fn report(&self, message: &str, failed: bool) {
        self.status.set_text(message);
        ui::feedback(&self.status, failed);
        self.toast.show(message, failed);
    }

    pub(crate) fn error(&self, message: &str) {
        self.report(message, true);
    }

    /// Make the summaries, dial captions and control numbers describe `model`.
    pub(crate) fn set_model(&self, model: &'static sdeck_plus::device_model::DeviceModel) {
        self.model.set(model);
        self.info_toggle
            .set_tooltip_text(Some(&info_tooltip(model)));
        self.summaries.set_shown(usize::from(
            model.keys() + 1 + model.dials + model.touch_buttons,
        ));
        self.dial_legends.set_shown(usize::from(model.dials));
        self.dial_icons.set_shown(usize::from(model.dials));
        // Slots of a wider model stay empty until a model uses them again.
        for label in self
            .dial_legends
            .all()
            .iter()
            .skip(usize::from(model.dials))
        {
            label.set_visible(false);
        }
        for icon in self.dial_icons.all().iter().skip(usize::from(model.dials)) {
            icon.set_visible(false);
        }
    }

    /// The summary label of `control` on the shown model.
    pub(crate) fn summary(
        &self,
        control: sdeck_plus::preview_layout::ControlRef,
    ) -> Option<&Label> {
        use sdeck_plus::preview_layout::ControlRef;
        let model = self.model.get();
        let keys = usize::from(model.keys());
        // Keys, the strip, the dials, then the touch buttons.
        let dials = usize::from(model.dials);
        let index = match control {
            ControlRef::Key(number) if model.is_valid_key(number) => usize::from(number) - 1,
            // The strip's slot describes the information window on a model with one.
            ControlRef::Strip if model.has_touch() => keys,
            ControlRef::Window if model.has_info_window() => keys,
            // The keypad background has no strip beside it to share the slot with.
            ControlRef::Background if model.has_keypad_background() => keys,
            ControlRef::Dial(number) if model.is_valid_dial(number) => keys + usize::from(number),
            ControlRef::TouchButton(number) if model.is_valid_touch_button(number) => {
                keys + dials + usize::from(number)
            }
            _ => return None,
        };
        self.summaries.get(index)
    }

    /// The preview control the editor is on, if the shown model has it.
    pub(crate) fn selected_control(&self) -> Option<sdeck_plus::preview_layout::ControlRef> {
        preview::control_of(self.control_kind(), self.control_number()?)
    }

    pub(crate) fn refresh_summaries(&self, layers: &RefCell<LayerStore>) {
        // Snapshot text before setting GTK properties, which can invoke callbacks.
        let texts = {
            let store = layers.borrow();
            let layer = dropdown_value(&self.layer_model, self.layer_picker.selected())
                .unwrap_or_else(|| store.active().to_owned());
            let model = self.model.get();
            let keys = usize::from(model.keys());
            let dials = usize::from(model.dials);
            let summaries = (0..keys + 1 + dials + usize::from(model.touch_buttons))
                .map(|index| {
                    let (control, number) = if index < keys {
                        (ControlKind::Button, index + 1)
                    } else if index == keys && model.has_info_window() {
                        (ControlKind::Window, 1)
                    } else if index == keys && model.has_keypad_background() {
                        (ControlKind::Background, 1)
                    } else if index == keys {
                        (ControlKind::Touch, 0)
                    } else if index <= keys + dials {
                        (ControlKind::Encoder, index - keys)
                    } else {
                        (ControlKind::TouchButton, index - keys - dials)
                    };
                    control_summary(&store, &layer, control, number as u8)
                })
                .collect::<Vec<_>>();
            let legends = model
                .dial_numbers()
                .map(|dial| {
                    sdeck_plus::binding_editor::dial_action(&store, &layer, dial).map(|action| {
                        (
                            sdeck_plus::binding_editor::dial_legend(&store, &layer, dial)
                                .unwrap_or_default(),
                            BindingIcon::for_saved_action(&action),
                        )
                    })
                })
                .collect::<Vec<_>>();
            let gestures = sdeck_plus::binding_editor::strip_gestures(&store, &layer);
            (summaries, legends, gestures)
        };
        let (texts, legends, gestures) = texts;
        while let Some(child) = self.gesture_badges.first_child() {
            self.gesture_badges.remove(&child);
        }
        for gesture in &gestures {
            self.gesture_badges.append(&binding_icon::gesture_badge(
                gesture.gesture.icon(),
                gesture.icon,
                &gesture.description(),
                gesture.default,
            ));
        }
        for (label, text) in self.summaries.iter().zip(texts) {
            label.set_text(&text.replace('\n', " · "));
            label.set_tooltip_text(Some(&text));
        }
        for ((label, icon), legend) in self.dial_legends.iter().zip(&self.dial_icons).zip(legends) {
            let text = legend.as_ref().map(|(text, _)| text.as_str());
            label.set_text(text.unwrap_or_default());
            label.set_tooltip_text(text);
            label.set_visible(legend.is_some());
            match legend
                .map(|(_, icon)| icon)
                .filter(|icon| icon.shown_on_controls())
            {
                Some(shown) => {
                    binding_icon::set_binding_icon(icon, shown);
                    icon.set_visible(true);
                }
                None => icon.set_visible(false),
            }
        }
        self.tell(EditorChange::Shown);
    }
}
