//! Assigning a catalogue action to a control, without running it or moving artwork: what a
//! picker entry stands for, choosing it for the control the editor shows, and dropping it onto a
//! key or a dial of the deck.
use crate::*;
use feature_editor::choice::Choice;
use sdeck_plus::plugins::PluginControl;

/// The action-type row of "None" in the editor's action picker.
pub(crate) const NONE_PICKER: u32 = 7;

/// One catalogue action, as the picker offers it and a drag carries it.
#[derive(Clone, Debug, PartialEq, glib::Boxed)]
#[boxed_type(name = "SdeckCatalogAction")]
pub(crate) struct CatalogAction {
    /// The action type the editor's picker holds (0 to 7, or the plugin row).
    pub(crate) picker: u32,
    pub(crate) feature: Option<Choice>,
    /// A plugin action (plugin id, action id).
    pub(crate) plugin: Option<(String, String)>,
}

impl CatalogAction {
    pub(crate) fn basic(picker: u32) -> Self {
        Self {
            picker,
            feature: None,
            plugin: None,
        }
    }

    pub(crate) fn feature(choice: Choice) -> Self {
        Self {
            picker: 5,
            feature: Some(choice),
            plugin: None,
        }
    }

    pub(crate) fn plugin(plugin: &str, action: &str) -> Self {
        Self {
            picker: plugin_ui::PLUGIN_PICKER,
            feature: None,
            plugin: Some((plugin.to_owned(), action.to_owned())),
        }
    }

    /// The controls a built-in action can take; `None` when it fits every control.
    /// A multi action runs only from a key press or a key hold, a touchscreen page change only
    /// from the touch strip.
    pub(crate) fn controls(&self) -> Option<Vec<PluginControl>> {
        match self.feature? {
            Choice::Multi => Some(vec![PluginControl::Key]),
            Choice::NextTouchscreenPage | Choice::PreviousTouchscreenPage => {
                Some(vec![PluginControl::Touch])
            }
            _ => None,
        }
    }
}

/// Where a catalogue action is dropped: a key, or one event of a dial.
#[derive(Clone, Copy)]
enum Target {
    Key(usize),
    Dial(usize, EventKind),
}

/// Whether `action` can be given to a control of this kind, saying why not otherwise.
fn fits(ui: &BindingUi, action: &CatalogAction, control: ControlKind, event: EventKind) -> bool {
    let control = plugin_ui::plugin_control(control, event);
    let control_name = plugin_ui::control_name(control).to_lowercase();
    if let Some((plugin, id)) = &action.plugin {
        if !ui.plugins.supports(plugin, id, control) {
            ui.error(&format!(
                "That plugin action cannot be assigned to a {control_name}."
            ));
            return false;
        }
        ui.plugins.set_control(Some(control));
    }
    // A built-in action that does not fit the control is refused the same way.
    if let (Some(choice), Some(controls)) = (action.feature, action.controls()) {
        if !controls.contains(&control) {
            ui.error(&format!(
                "{} cannot be assigned to a {control_name}.",
                choice.label()
            ));
            return false;
        }
    }
    true
}

/// Put `action` in the form of the control the editor shows and save it.
fn fill_and_commit(ui: &BindingUi, action: &CatalogAction) {
    {
        // Showing the action's form is the assignment itself, not an edit of it.
        let _quiet = ui.autosave.quiet();
        if action.picker == NONE_PICKER {
            // "None" only stops the action: what else the event stores stays.
        } else if matches!(
            ui.control_kind(),
            ControlKind::Button | ControlKind::Encoder
        ) {
            ui.clear_action_fields();
        } else {
            // A touch gesture or a touch button keeps its return and live information.
            ui.core_fields().clear();
            ui.feature_editor.reset();
            ui.plugin_editor.reset();
        }
        if action.plugin.is_some() {
            ui.ensure_plugin_row();
        }
        ui.action_picker.set_selected(action.picker);
        if let Some(choice) = action.feature {
            ui.feature_editor.select_catalog_choice(choice);
        }
        if let Some((plugin, id)) = &action.plugin {
            ui.plugin_editor.select(plugin, id);
        }
        ui.update_action_visibility();
    }
    // Valid, the assignment is saved (and can be undone) at once. An action that needs input
    // shows its form with "Not saved yet: ..." and becomes active once the form is valid; the
    // previous action stays active until then.
    if action.picker == NONE_PICKER {
        ui.autosave.commit_none();
    } else {
        ui.autosave.commit_form();
    }
}

/// Give the control and event the editor shows `action`, as choosing it in the picker does.
pub(crate) fn assign_selected(
    ui: &BindingUi,
    layers: &Rc<RefCell<LayerStore>>,
    action: &CatalogAction,
) -> bool {
    if !fits(ui, action, ui.control_kind(), ui.event_kind()) {
        return false;
    }
    let _batch = ui.batch();
    // What was typed for this control is saved to it first (loading does that).
    ui.load_selected_binding(layers);
    fill_and_commit(ui, action);
    true
}

/// Make the keys and dials of the deck (`keys`, in the preview's catalogue order) accept
/// dragged actions. A dial has three events, so it asks which one. `assigned` hears each action
/// a drop put on a control.
pub(crate) fn connect_drops(
    keys: &[gtk::Widget],
    ui: &BindingUi,
    layers: &Rc<RefCell<LayerStore>>,
    heading: &Label,
    assigned: Rc<dyn Fn(&CatalogAction)>,
) {
    let assign: Rc<dyn Fn(CatalogAction, Target) -> bool> = {
        let ui = ui.clone();
        let layers = layers.clone();
        let heading = heading.clone();
        let widgets: Vec<_> = keys.iter().map(ObjectExt::downgrade).collect();
        // The first dial's widget follows every key, and the strip when there is one.
        let dial_offset = preview::first_dial_widget(ui.model.get());
        Rc::new(move |action: CatalogAction, target| {
            let (kind, index, widget, event) = match target {
                Target::Key(index) => (ControlKind::Button, index, index, EventKind::ButtonPress),
                Target::Dial(index, event) => {
                    (ControlKind::Encoder, index, dial_offset + index, event)
                }
            };
            if !fits(&ui, &action, kind, event) {
                return false;
            }
            let number = (index + 1) as u8;
            if ui.select_control(kind, Some(number), true).is_err() {
                return false;
            }
            if let Target::Dial(_, event) = target {
                select_string_or_first(&ui.event_model, &ui.event_picker, event_label(event));
            }
            let selected: Vec<_> = widgets.iter().filter_map(glib::WeakRef::upgrade).collect();
            set_selected_control(&selected, widget);
            heading.set_text(&control_heading(kind, Some(number)));
            // What was typed for the control that was shown is saved to it first (loading
            // does that); the assignment is then an edit of this control of its own.
            ui.load_selected_binding(&layers);
            ui.control_chosen();
            assigned(&action);
            fill_and_commit(&ui, &action);
            true
        })
    };
    let model = ui.model.get();
    for (index, key) in keys.iter().take(usize::from(model.keys())).enumerate() {
        // A distinct boxed GType keeps COPY assignment separate from MOVE key swapping.
        let target = drop_target::<CatalogAction>(key);
        let weak = key.downgrade();
        let assign = assign.clone();
        target.connect_drop(move |_, value, _, _| {
            if let Some(key) = weak.upgrade() {
                key.remove_css_class("action-drop-target");
            }
            value
                .get::<CatalogAction>()
                .is_ok_and(|action| assign(action, Target::Key(index)))
        });
        key.add_controller(target);
    }
    for (index, dial) in keys
        .iter()
        .skip(preview::first_dial_widget(model))
        .take(usize::from(model.dials))
        .enumerate()
    {
        let target = drop_target::<CatalogAction>(dial);
        let weak = dial.downgrade();
        let assign = assign.clone();
        target.connect_drop(move |_, value, _, _| {
            let Some(dial) = weak.upgrade() else {
                return false;
            };
            dial.remove_css_class("action-drop-target");
            let Ok(action) = value.get::<CatalogAction>() else {
                return false;
            };
            let assign = assign.clone();
            choose_event(&dial, move |event| {
                assign(action.clone(), Target::Dial(index, event));
            });
            true
        });
        dial.add_controller(target);
    }
}

/// A drop target of `control` for values of type `T`, lit while one is dragged over it.
pub(crate) fn drop_target<T: glib::types::StaticType>(control: &gtk::Widget) -> gtk::DropTarget {
    let target = gtk::DropTarget::new(T::static_type(), gtk::gdk::DragAction::COPY);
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
    target
}

/// Offer the dial's three events next to it and report the one chosen.
pub(crate) fn choose_event(anchor: &gtk::Widget, pick: impl Fn(EventKind) + Clone + 'static) {
    let popover = gtk::Popover::new();
    popover.set_parent(anchor);
    popover.set_has_arrow(false);
    popover.add_css_class("dial-event-choice");
    let choices = GtkBox::new(Orientation::Vertical, 0);
    for (label, event) in [
        ("Turn clockwise", EventKind::EncoderClockwise),
        ("Turn counterclockwise", EventKind::EncoderCounterClockwise),
        ("Press", EventKind::EncoderPress),
    ] {
        let button = Button::with_label(label);
        button.add_css_class("flat");
        // Menu rows read from the left, like a list.
        if let Some(caption) = button.child().and_downcast::<Label>() {
            caption.set_xalign(0.0);
            caption.set_hexpand(true);
        }
        let weak = popover.downgrade();
        let pick = pick.clone();
        button.connect_clicked(move |_| {
            if let Some(popover) = weak.upgrade() {
                popover.popdown();
            }
            pick(event);
        });
        choices.append(&button);
    }
    popover.set_child(Some(&choices));
    // A popover parented to a widget must be unparented once it closes.
    popover.connect_closed(|popover| popover.unparent());
    popover.popup();
}
