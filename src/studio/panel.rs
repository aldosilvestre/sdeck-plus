//! The step panel in the window: the large live preview of the control the editor shows, its
//! events, and its three steps made of the editor's own forms; guidance while an empty page has
//! no chosen control. It owns no store: it reads the editor and the stores when either changes,
//! and every choice goes through the editor, which saves it (see `autosave`).

use super::{
    action_card::{ActionCard, ChosenAction},
    control_preview::{Art, ControlPreview, Face},
    idle_panel::IdlePanel,
    library::{self, Control, Pick},
    steps::{ActionPicker, EventChoice, FooterSlot, StatusTone, Step, StepPanel, StepState},
};
use crate::{
    action_catalog::{self, NONE_PICKER},
    autosave, button_text_editor, control_name, dial_presets, event_label,
    feature_editor::choice::Choice,
    feature_runtime::FeatureRuntime,
    plugin_ui, preview, ui, ArtworkUi, BindingUi, EditorChange,
};
use gtk::{glib, prelude::*, Box as GtkBox, Button, Label, Orientation};
use sdeck_plus::{
    binding_editor::{
        control_has_event, control_summary, events_for_control, ControlKind, EventKind,
    },
    binding_icons::BindingIcon,
    key_hold_editor::{HOLD_HELP, HOLD_LABEL},
    layers::{Action, LayerStore, SectionSpan, Trigger},
    local_artwork::ArtworkTarget,
};
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
};

/// What "Saving never runs an action" says under step 3.
const NEVER_RUNS: &str = "Saving never runs an action. Only Test action and the device do.";

/// The widgets the panel is built from.
pub(super) struct Parts {
    pub(super) ui: BindingUi,
    pub(super) layers: Rc<RefCell<LayerStore>>,
    pub(super) artwork: ArtworkUi,
    pub(super) runtime: FeatureRuntime,
    /// The deck, weakly: its own connections hold the runtime.
    pub(super) deck: Weak<preview::PreviewView>,
    pub(super) editor: Rc<button_text_editor::ButtonTextEditor>,
    /// Names the control being edited; the deck follows it.
    pub(super) heading: Label,
    /// The pictures of the touch strip, the window or the background, and their picker.
    pub(super) appearance: GtkBox,
    pub(super) target_picker: gtk::DropDown,
    pub(super) remove: Button,
    pub(super) test: Button,
}

/// The selection the panel shows: page, control kind and number.
type Shown = (String, u32, Option<u8>);

/// The step panel of one model's editor. Kept alive by the body: its widgets hold it weakly.
pub(crate) struct Panel {
    /// The right column.
    pub(super) root: GtkBox,
    steps: StepPanel,
    preview: ControlPreview,
    card: ActionCard,
    picker: ActionPicker,
    parts: Parts,
    /// The chosen action's fields, under its card.
    forms: GtkBox,
    dial_note: Label,
    information: GtkBox,
    timing_note: Label,
    exact_note: Label,
    /// The picker was asked for with an action already chosen.
    changing: Cell<bool>,
    /// A control was chosen since the shown page was empty.
    chosen: Cell<bool>,
    page: RefCell<Option<String>>,
    shown: RefCell<Option<Shown>>,
    face: RefCell<String>,
    data: RefCell<String>,
    refreshing: Cell<bool>,
    again: Cell<bool>,
}

impl Panel {
    pub(super) fn new(parts: Parts) -> Rc<Self> {
        let model = parts.ui.model.get();
        let steps = StepPanel::new();
        let idle = IdlePanel::new(model);
        steps.set_idle_view(idle.widget());
        let preview = ControlPreview::new();
        steps.set_preview(Some(preview.widget()));
        let card = ActionCard::new();
        let picker = ActionPicker::new();
        picker.set_drag_provider(Some(library::drag_provider()));

        // Step 1: the action, then its form.
        let forms = GtkBox::new(Orientation::Vertical, 10);
        forms.add_css_class("step-form");
        let ui = &parts.ui;
        forms.append(&ui.action_guidance);
        forms.append(&ui.layer_target_row);
        forms.append(&ui.core_fields().adaptive_fields(&ui.action_picker));
        forms.append(&ui.feature_editor.root);
        forms.append(&*ui.plugin_editor);
        // The picker lists every More action itself.
        ui.feature_editor.set_pickers_hidden(true);
        let action = steps.content(Step::Action);
        action.append(card.widget());
        action.append(picker.widget());
        action.append(&forms);

        // Step 2: the text and picture of a key, the picture and pages of the strip, and live
        // information.
        let looks = steps.content(Step::Looks);
        let dial_note = ui::helper(
            "Dials have no picture. Live information shows on the touch section above the dial.",
        );
        looks.append(&dial_note);
        looks.append(&parts.editor.root);
        looks.append(&parts.appearance);
        // The touch page and section controls act on the strip the chosen control is on.
        for tools in [
            parts.runtime.touchscreen_controls(),
            parts.runtime.section_controls(),
        ] {
            tools.set_halign(gtk::Align::Fill);
            looks.append(tools);
        }
        let information = GtkBox::new(Orientation::Vertical, 10);
        information.add_css_class("step-information");
        information.append(&ui.info_toggle);
        information.append(&ui.info_row);
        looks.append(&information);

        // Step 3: when it runs.
        let timing = steps.content(Step::Timing);
        let timing_note = ui::helper("");
        let exact_note = ui::helper("");
        exact_note.add_css_class("step-exact-ticks");
        timing.append(&timing_note);
        timing.append(&exact_note);
        timing.append(&ui.return_toggle);
        timing.append(&ui.return_row);
        if let Some(line) = parts.runtime.switching_line() {
            timing.append(&line);
        }
        timing.append(&ui::helper(NEVER_RUNS));

        steps.set_footer_widget(FooterSlot::Remove, Some(parts.remove.upcast_ref()));
        steps.set_footer_widget(
            FooterSlot::Undo,
            Some(parts.ui.autosave.undo_button().upcast_ref()),
        );
        steps.set_footer_widget(FooterSlot::Test, Some(parts.test.upcast_ref()));

        let root = GtkBox::new(Orientation::Vertical, 0);
        root.add_css_class("studio-panel");
        parts.heading.set_visible(false);
        root.append(&parts.heading);
        root.append(steps.widget());
        steps.widget().set_vexpand(true);

        let panel = Rc::new(Self {
            root,
            steps,
            preview,
            card,
            picker,
            forms,
            dial_note,
            information,
            timing_note,
            exact_note,
            parts,
            changing: Cell::new(false),
            chosen: Cell::new(true),
            page: RefCell::new(None),
            shown: RefCell::new(None),
            face: RefCell::default(),
            data: RefCell::default(),
            refreshing: Cell::new(false),
            again: Cell::new(false),
        });
        panel.connect();
        panel.refresh();
        panel
    }

    fn connect(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.parts.ui.watch(move |change| {
            let Some(panel) = weak.upgrade() else {
                return false;
            };
            if change != EditorChange::Shown {
                panel.chosen.set(true);
            }
            if change == EditorChange::Asked {
                panel.changing.set(false);
            }
            panel.refresh();
            if change == EditorChange::Asked {
                panel.steps.set_step_open(Step::Action, true);
            }
            true
        });
        let weak = Rc::downgrade(self);
        let refresh = move || {
            weak.upgrade().is_some_and(|panel| {
                panel.refresh();
                true
            })
        };
        self.parts.ui.plugins.on_change(refresh.clone());
        self.parts.ui.plugins.on_control(refresh.clone());
        let plugin_edited = refresh.clone();
        self.parts.ui.plugin_editor.connect_edited(move |_| {
            plugin_edited();
        });
        let summary_changed = refresh.clone();
        self.parts
            .ui
            .selection_summary
            .connect_label_notify(move |_| {
                summary_changed();
            });
        let named = refresh.clone();
        self.parts
            .runtime
            .indicator
            .connect_tooltip_text_notify(move |_| {
                named();
            });
        let status = self.parts.ui.autosave.status().clone();
        let weak = Rc::downgrade(self);
        status.connect_label_notify(move |status| {
            if let Some(panel) = weak.upgrade() {
                panel.show_status(status);
                panel.refresh_step_states();
            }
        });
        let weak = Rc::downgrade(self);
        status.connect_css_classes_notify(move |status| {
            if let Some(panel) = weak.upgrade() {
                panel.show_status(status);
            }
        });
        self.show_status(&status);

        let weak = Rc::downgrade(self);
        self.steps.connect_event_changed(move |id| {
            if let Some(panel) = weak.upgrade() {
                panel.choose_event(id);
            }
        });
        let weak = Rc::downgrade(self);
        self.picker.connect_chosen(move |id| {
            if let Some(panel) = weak.upgrade() {
                panel.choose(id);
            }
        });
        let weak = Rc::downgrade(self);
        self.picker.connect_cancelled(move || {
            if let Some(panel) = weak.upgrade() {
                if panel.changing.replace(false) {
                    panel.refresh();
                    panel.card.focus_change();
                }
            }
        });
        let weak = Rc::downgrade(self);
        self.card.connect_change(move || {
            if let Some(panel) = weak.upgrade() {
                panel.changing.set(true);
                panel.picker.reset();
                panel.refresh();
                panel.picker.focus_search();
            }
        });
        let weak = Rc::downgrade(self);
        self.parts.editor.connect_open(move || {
            let Some(panel) = weak.upgrade() else { return };
            panel.chosen.set(true);
            panel.refresh();
            panel.steps.set_step_open(Step::Looks, true);
            let editor = panel.parts.editor.clone();
            // The step's content takes the focus once it is shown.
            glib::idle_add_local_once(move || editor.options.focus_text());
        });
    }

    /// Show the editor's control as it is now.
    pub(crate) fn refresh(&self) {
        // Inside an editor operation the panel repaints once, at its end.
        if self.parts.ui.defer(EditorChange::Shown) {
            return;
        }
        if self.refreshing.replace(true) {
            self.again.set(true);
            return;
        }
        // What showing asks for (a pending save) is shown by one more pass.
        for _ in 0..3 {
            self.again.set(false);
            self.show_control();
            if !self.again.get() {
                break;
            }
        }
        self.refreshing.set(false);
    }

    fn show_control(&self) {
        let ui = &self.parts.ui;
        let layers = &self.parts.layers;
        let kind = ui.control_kind();
        let number = ui.control_number();
        let page = layers.borrow().active().to_owned();
        self.follow_page(&page);
        let shown = (page.clone(), ui.control_picker.selected(), number);
        let selection_changed = self.shown.borrow().as_ref() != Some(&shown);
        if selection_changed {
            *self.shown.borrow_mut() = Some(shown);
            self.changing.set(false);
            self.picker.reset();
            self.follow_target(kind, number);
        }
        let name = control_name(kind, number);
        self.steps.set_title(&name);
        let context = self
            .parts
            .runtime
            .indicator
            .tooltip_text()
            .map_or_else(|| page.clone(), |text| text.to_string());
        self.steps
            .set_title_tooltip(&format!("{name} on “{context}”"));
        self.steps.set_summary(&ui.selection_summary.text());
        self.show_face(kind, number, &page, &name);
        self.show_events(kind);
        if selection_changed {
            self.picker
                .set_placeholder(&format!("Search actions for {name}"));
        }
        self.show_action(kind);
        let runs = !matches!(kind, ControlKind::Window | ControlKind::Background);
        self.steps.set_step_visible(Step::Action, runs);
        self.steps
            .set_step_visible(Step::Looks, kind != ControlKind::TouchButton);
        self.steps.set_step_visible(Step::Timing, runs);
        self.dial_note.set_visible(kind == ControlKind::Encoder);
        self.parts
            .editor
            .root
            .set_visible(kind == ControlKind::Button);
        let pictured = matches!(
            kind,
            ControlKind::Touch | ControlKind::Window | ControlKind::Background
        );
        self.parts.appearance.set_visible(pictured);
        if let Some(row) = self.parts.target_picker.parent() {
            row.set_visible(
                self.parts
                    .target_picker
                    .model()
                    .is_some_and(|model| model.n_items() > 1),
            );
        }
        self.information
            .set_visible(kind != ControlKind::Background);
        self.show_timing(kind);
        self.open_a_step(selection_changed);
        self.refresh_step_states();
    }

    /// Navigating to an empty page leaves no control chosen; anything else keeps one.
    fn follow_page(&self, page: &str) {
        let previous = self.page.borrow().clone();
        if previous.as_deref() != Some(page) {
            if previous.is_some() {
                self.chosen.set(!self.page_is_empty(page));
            }
            *self.page.borrow_mut() = Some(page.to_owned());
        }
        let idle = !self.chosen.get();
        self.steps.show_idle(idle);
        // With nothing selected there is nothing to remove or test.
        self.parts.remove.set_sensitive(!idle);
        self.parts.test.set_sensitive(!idle);
        if let Some(deck) = self.parts.deck.upgrade() {
            deck.show_selection(!idle);
        }
    }

    /// No binding, picture or text on the page or its touch page.
    fn page_is_empty(&self, page: &str) -> bool {
        let layers = self.parts.layers.borrow();
        let mut owners = vec![page.to_owned()];
        if let Some(touch) = layers.touchscreen_owner(page) {
            if touch != page {
                owners.push(touch.to_owned());
            }
        }
        let bound = layers.configurations().any(|configuration| {
            owners.contains(&configuration.name)
                && !(configuration.bindings.is_empty()
                    && configuration.returns.is_empty()
                    && configuration.displays.is_empty())
        });
        let pictured = self
            .parts
            .artwork
            .store
            .borrow()
            .as_ref()
            .is_some_and(|store| {
                let found = store.contents_of(&layers, &owners);
                found.pictures + found.texts > 0
            });
        !bound && !pictured
    }

    /// The picture controls follow the control chosen on the deck.
    fn follow_target(&self, kind: ControlKind, number: Option<u8>) {
        let number = number.unwrap_or(0);
        let target = match kind {
            ControlKind::Button => ArtworkTarget::Keypad(number),
            ControlKind::Touch if number > 0 => {
                let layers = self.parts.layers.borrow();
                ArtworkTarget::EncoderZone(layers.section_span(layers.active(), number).first)
            }
            ControlKind::Touch | ControlKind::Window | ControlKind::Background => {
                ArtworkTarget::TouchStripBackground
            }
            // Dials and touch buttons have no picture: the last one stays chosen.
            ControlKind::Encoder | ControlKind::TouchButton => return,
        };
        let listed = crate::appearance_targets(&self.parts.layers.borrow())
            .iter()
            .position(|each| *each == target);
        if let Some(index) = listed {
            self.parts.target_picker.set_selected(index as u32);
        }
        self.parts.artwork.selected_target.set(target);
        self.parts.editor.load_context(false);
    }

    /// The deck's own picture of `target`.
    fn art(&self, target: ArtworkTarget) -> Art {
        self.parts
            .artwork
            .pictures
            .borrow()
            .iter()
            .rev()
            .find(|(shown, _)| *shown == target)
            .map_or(Art::Blank, |(_, picture)| Art::Follow(picture.clone()))
    }

    fn show_face(&self, kind: ControlKind, number: Option<u8>, page: &str, name: &str) {
        let number = number.unwrap_or(0);
        let layers = self.parts.layers.borrow();
        let model = layers.model();
        let background = ArtworkTarget::TouchStripBackground;
        let mut key = format!("{kind:?} {number} ");
        let face = match kind {
            ControlKind::Button => {
                let hold = layers.binding(page, &Trigger::KeyHold(number)).is_some();
                key.push_str(if hold { "hold" } else { "" });
                Face::Key {
                    art: self.art(ArtworkTarget::Keypad(number)),
                    hold,
                }
            }
            ControlKind::Encoder => {
                let icon = sdeck_plus::binding_editor::dial_action(&layers, page, number)
                    .map(|action| BindingIcon::for_saved_action(&action));
                let legend = sdeck_plus::binding_editor::dial_legend(&layers, page, number);
                key.push_str(&format!("{:?} {legend:?}", icon.map(BindingIcon::id)));
                Face::Dial { icon, legend }
            }
            ControlKind::Touch if number > 0 => {
                let span = layers
                    .merged_section(page, number)
                    .unwrap_or(SectionSpan::single(number));
                key.push_str(&format!("{}-{}", span.first, span.last));
                Face::Section {
                    span,
                    art: self.art(ArtworkTarget::EncoderZone(span.first)),
                    background: self.art(background),
                }
            }
            ControlKind::Touch => {
                let merged = layers.merged_sections(page).to_vec();
                key.push_str(&format!("{merged:?}"));
                Face::Strip {
                    merged,
                    sections: model
                        .zone_numbers()
                        .map(|zone| self.art(ArtworkTarget::EncoderZone(zone)))
                        .collect(),
                    background: self.art(background),
                }
            }
            ControlKind::TouchButton => Face::TouchButton,
            ControlKind::Window => Face::Window {
                art: self.art(background),
            },
            ControlKind::Background => Face::Background {
                art: self.art(background),
                keys: model
                    .key_numbers()
                    .map(|key| self.art(ArtworkTarget::Keypad(key)))
                    .collect(),
            },
        };
        if *self.face.borrow() != key {
            self.preview.show(model, &face, name);
            *self.face.borrow_mut() = key;
        }
    }

    fn show_events(&self, kind: ControlKind) {
        let ui = &self.parts.ui;
        let (choices, active) = if kind == ControlKind::Button {
            let choices = vec![
                EventChoice::new("press", "Press").with_tooltip("Runs when the key is pressed"),
                EventChoice::new("hold", HOLD_LABEL).with_tooltip(HOLD_HELP),
            ];
            let active = if ui.hold_toggle.is_active() {
                "hold"
            } else {
                "press"
            };
            (choices, active.to_owned())
        } else {
            let number = ui.control_number().unwrap_or(0);
            (
                events_for_control(kind)
                    .into_iter()
                    .filter(|event| control_has_event(kind, number, *event))
                    .map(event_choice)
                    .collect(),
                event_label(ui.event_kind()).to_owned(),
            )
        };
        self.steps.set_events(choices, Some(&active));
    }

    fn choose_event(&self, id: &str) {
        let ui = &self.parts.ui;
        let _batch = ui.batch();
        if ui.control_kind() == ControlKind::Button {
            ui.hold_toggle.set_active(id == "hold");
        } else {
            let index = (0..ui.event_model.n_items())
                .find(|index| ui.event_model.string(*index).is_some_and(|name| name == id));
            if let Some(index) = index {
                ui.event_picker.set_selected(index);
            }
        }
        ui.control_chosen();
    }

    /// The card of the chosen action with its form, or the picker.
    fn show_action(&self, kind: ControlKind) {
        let action = self.chosen_action();
        let choosing = action.is_none() || self.changing.get();
        if let Some(action) = &action {
            self.card.set_action(action);
        }
        self.card.widget().set_visible(!choosing);
        self.picker.widget().set_visible(choosing);
        self.forms.set_visible(!choosing);
        if matches!(kind, ControlKind::Window | ControlKind::Background) {
            return;
        }
        let ui = &self.parts.ui;
        let data = library::picker_data(
            Control {
                model: ui.model.get(),
                kind,
                event: ui.event_kind(),
            },
            &ui.plugins,
            &ui.recent(),
        );
        let signature = library::signature(&data);
        if *self.data.borrow() != signature {
            self.picker.set_data(data);
            *self.data.borrow_mut() = signature;
        }
    }

    /// What the form's action is; `None` while there is none to show.
    fn chosen_action(&self) -> Option<ChosenAction> {
        let ui = &self.parts.ui;
        let picker = ui.action_picker.selected();
        let stored = ui
            .selected_layer_and_trigger(&self.parts.layers)
            .ok()
            .and_then(|(layer, trigger)| self.parts.layers.borrow().binding(&layer, &trigger));
        let (name, category, icon) = match picker {
            // "None" shows as chosen only where it is stored.
            NONE_PICKER if stored == Some(Action::None) => (
                library::NONE.to_owned(),
                "Basic".to_owned(),
                BindingIcon::NoAction,
            ),
            NONE_PICKER | gtk::INVALID_LIST_POSITION => return None,
            0..=4 => (
                library::BASIC[picker as usize].to_owned(),
                "Basic".to_owned(),
                BindingIcon::for_action_type(picker),
            ),
            plugin_ui::PLUGIN_PICKER => self.plugin_action(),
            _ => {
                let choice = ui.feature_editor.selected_label().and_then(|label| {
                    Choice::ALL
                        .into_iter()
                        .find(|choice| choice.label() == label)
                });
                match choice {
                    Some(choice) => {
                        let (category, group) = library::category(choice);
                        let category = group.map_or_else(
                            || category.to_owned(),
                            |group| format!("{category} · {group}"),
                        );
                        (choice.label().to_owned(), category, choice.binding_icon())
                    }
                    None => (
                        "More actions".to_owned(),
                        "Choose another action".to_owned(),
                        BindingIcon::More,
                    ),
                }
            }
        };
        let unavailable = self.unavailable(picker, stored.as_ref());
        Some(ChosenAction {
            icon: library::entry_icon(icon),
            tone: library::tone(icon),
            name,
            category,
            unavailable,
        })
    }

    fn plugin_action(&self) -> (String, String, BindingIcon) {
        let ui = &self.parts.ui;
        let Some((plugin, action)) = ui.plugin_editor.chosen_action() else {
            return (
                "Plugin action".to_owned(),
                "Plugin".to_owned(),
                BindingIcon::Plugin,
            );
        };
        let manifest = ui.plugins.manifest(&plugin).map(|(manifest, _)| manifest);
        let name = manifest
            .as_ref()
            .and_then(|manifest| manifest.action(&action))
            .map_or_else(|| action.clone(), |found| found.name.clone());
        let source = manifest.map_or(plugin, |manifest| manifest.name);
        (name, format!("Plugin · {source}"), BindingIcon::Plugin)
    }

    /// Why the chosen action cannot run now.
    fn unavailable(&self, picker: u32, stored: Option<&Action>) -> Option<String> {
        let ui = &self.parts.ui;
        if picker == plugin_ui::PLUGIN_PICKER {
            let (plugin, action) = ui.plugin_editor.chosen_action()?;
            return match ui.plugins.manifest(&plugin) {
                None => Some("The plugin is not installed.".to_owned()),
                Some((manifest, _)) if manifest.action(&action).is_none() => {
                    Some("The plugin no longer offers this action.".to_owned())
                }
                Some((_, false)) => Some("Turn the plugin on to run it.".to_owned()),
                Some(_) => None,
            };
        }
        stored
            .is_some_and(sdeck_plus::asset_links::missing_target)
            .then(|| "The file it uses is missing.".to_owned())
    }

    fn show_timing(&self, kind: ControlKind) {
        let ui = &self.parts.ui;
        let strip = kind == ControlKind::Touch && ui.control_number() == Some(0);
        let hold = kind == ControlKind::Button && ui.hold_toggle.is_active();
        self.timing_note
            .set_text(explanation(kind, ui.event_kind(), hold, strip));
        let exact = match (kind, ui.control_number()) {
            (ControlKind::Encoder, Some(dial)) => {
                let layers = self.parts.layers.borrow();
                control_summary(&layers, layers.active(), kind, dial)
                    .lines()
                    .filter(|line| line.starts_with("Exact "))
                    .collect::<Vec<_>>()
                    .join("\n")
            }
            _ => String::new(),
        };
        self.exact_note.set_visible(!exact.is_empty());
        self.exact_note.set_text(&format!(
            "Older exact-tick actions also run on this dial (read only):\n{exact}"
        ));
    }

    /// An empty control starts at step 1; otherwise the open step stays.
    fn open_a_step(&self, selection_changed: bool) {
        if !selection_changed {
            return;
        }
        let visible = |step| self.steps.is_step_visible(step);
        let empty = self.chosen_action().is_none()
            && !self.has_text()
            && !self.has_picture()
            && !self.parts.ui.info_toggle.is_active();
        let step = if empty && visible(Step::Action) {
            Some(Step::Action)
        } else {
            self.steps
                .open_step()
                .filter(|step| visible(*step))
                .or_else(|| Step::ALL.into_iter().find(|step| visible(*step)))
        };
        if let Some(step) = step {
            self.steps.set_step_open(step, true);
        }
    }

    /// The selected key's button text.
    fn text(&self) -> Option<String> {
        let ui = &self.parts.ui;
        if ui.control_kind() != ControlKind::Button {
            return None;
        }
        let key = ArtworkTarget::Keypad(ui.control_number()?);
        let page = self.parts.layers.borrow().active().to_owned();
        self.parts
            .artwork
            .store
            .borrow()
            .as_ref()
            .and_then(|store| store.button_text_in_layer(&page, key))
            .map(|text| text.text.clone())
            .filter(|text| !text.is_empty())
    }

    fn has_text(&self) -> bool {
        self.text().is_some()
    }

    fn has_picture(&self) -> bool {
        let ui = &self.parts.ui;
        let kind = ui.control_kind();
        if matches!(kind, ControlKind::Encoder | ControlKind::TouchButton) {
            return false;
        }
        let target = self.parts.artwork.selected_target.get();
        let layers = self.parts.layers.borrow();
        let owner = layers.artwork_owner(layers.active(), target);
        self.parts
            .artwork
            .store
            .borrow()
            .as_ref()
            .is_some_and(|store| store.assigned_path_in_layer(owner, target).is_some())
    }

    fn refresh_step_states(&self) {
        let ui = &self.parts.ui;
        let action = self.chosen_action();
        let unfinished = ui.autosave.status().text().starts_with("Not saved yet");
        self.steps.set_step_summary(
            Step::Action,
            action
                .as_ref()
                .map_or("Not chosen yet", |action| action.name.as_str()),
        );
        self.steps.set_step_state(
            Step::Action,
            match (&action, unfinished) {
                (_, true) => StepState::Attention,
                (Some(_), false) => StepState::Done,
                (None, false) => StepState::Todo,
            },
        );
        let kind = ui.control_kind();
        let mut looks = Vec::new();
        if let Some(text) = self.text() {
            looks.push(format!(
                "Text “{}”",
                text.lines().next().unwrap_or_default()
            ));
        }
        if self.has_picture() {
            looks.push("Picture".to_owned());
        }
        if ui.info_toggle.is_active() && ui.info_toggle.get_visible() {
            looks.push("Live information".to_owned());
        }
        let done = !looks.is_empty();
        let summary = match (done, kind) {
            (true, _) => looks.join(" · "),
            (false, ControlKind::Encoder) => "Dials have no picture".to_owned(),
            (false, ControlKind::Button) => "No text or picture yet".to_owned(),
            (false, _) => "No picture yet".to_owned(),
        };
        self.steps.set_step_summary(Step::Looks, &summary);
        self.steps.set_step_state(
            Step::Looks,
            if done {
                StepState::Done
            } else {
                StepState::Todo
            },
        );
        let mut timing = if kind == ControlKind::Button && ui.hold_toggle.is_active() {
            HOLD_LABEL.to_owned()
        } else {
            event_label(ui.event_kind()).to_owned()
        };
        if ui.return_toggle.is_active() && ui.return_toggle.get_visible() {
            timing.push_str(" · returns to a page");
        }
        self.steps.set_step_summary(Step::Timing, &timing);
        self.steps.set_step_state(
            Step::Timing,
            if action.is_some() {
                StepState::Done
            } else {
                StepState::Todo
            },
        );
    }

    /// The footer shows what autosave says about the form.
    fn show_status(&self, status: &Label) {
        let text = status.text();
        let tone = if status.has_css_class("feedback-error") {
            StatusTone::Error
        } else if status.has_css_class("feedback-warning") {
            StatusTone::Warning
        } else if text == autosave::AUTOSAVED {
            StatusTone::Ok
        } else {
            StatusTone::Neutral
        };
        self.steps.set_status(&text, tone);
    }

    /// The user chose an entry of the picker.
    fn choose(&self, id: &str) {
        let Some(pick) = library::parse(id) else {
            return;
        };
        let ui = &self.parts.ui;
        let _batch = ui.batch();
        self.changing.set(false);
        match pick {
            Pick::Action(action) => {
                if action_catalog::assign_selected(ui, &self.parts.layers, &action) {
                    ui.used(id);
                }
            }
            Pick::Preset(preset) => {
                let dial = ui
                    .control_number()
                    .and_then(|number| number.checked_sub(1))
                    .filter(|_| ui.control_kind() == ControlKind::Encoder);
                let widgets = self
                    .parts
                    .deck
                    .upgrade()
                    .and_then(|deck| deck.catalog_widgets());
                match (dial, widgets) {
                    (Some(dial), Some(widgets)) => {
                        let target = dial_presets::PresetTarget {
                            ui: ui.clone(),
                            layers: self.parts.layers.clone(),
                            heading: self.parts.heading.clone(),
                            runtime: self.parts.runtime.clone(),
                            artwork: self.parts.artwork.clone(),
                        };
                        if target.assign(preset, usize::from(dial), &widgets) {
                            ui.used(id);
                        }
                    }
                    _ => ui.error("Select a dial before assigning a preset."),
                }
            }
        }
        ui.control_chosen();
    }
}

/// A segment of the event control.
fn event_choice(event: EventKind) -> EventChoice {
    let id = event_label(event);
    let choice = |caption: &str, tooltip: &str| {
        EventChoice::new(id, caption).with_tooltip(tooltip.to_owned())
    };
    match event {
        EventKind::EncoderClockwise => {
            choice("Turn right", "Turn clockwise").with_icon("object-rotate-right-symbolic")
        }
        EventKind::EncoderCounterClockwise => {
            choice("Turn left", "Turn counterclockwise").with_icon("object-rotate-left-symbolic")
        }
        EventKind::TouchPress => choice("Hold", "Press and hold"),
        EventKind::TouchFlick => choice(
            "Flick",
            "Generic swipe or flick: runs for a swipe whose direction has no action of its own",
        ),
        _ => choice(id, id),
    }
}

/// When the chosen event runs, in words.
fn explanation(kind: ControlKind, event: EventKind, hold: bool, strip: bool) -> &'static str {
    match (kind, event) {
        (ControlKind::Button, _) if hold => {
            "Runs after the key is held for 2 seconds. Releasing earlier runs only the Press action."
        }
        (ControlKind::Button, _) => {
            "Runs when you press the key. Choose Hold 2 seconds above to add a second action."
        }
        (ControlKind::TouchButton, _) => "Runs once each time you touch the button.",
        (_, EventKind::EncoderPress) => "Runs when you press the dial.",
        (_, EventKind::EncoderClockwise) => "Runs when you turn the dial right.",
        (_, EventKind::EncoderCounterClockwise) => "Runs when you turn the dial left.",
        (_, EventKind::TouchTap) if strip => {
            "Runs when you tap the strip where no section has its own action."
        }
        (_, EventKind::TouchTap) => "Runs when you tap the section.",
        (_, EventKind::TouchPress) if strip => {
            "Runs when you press and hold the strip where no section has its own action."
        }
        (_, EventKind::TouchPress) => "Runs when you press and hold the section.",
        (_, EventKind::TouchFlick) => {
            "Runs for a swipe on the strip whose direction has no action of its own."
        }
        (_, EventKind::TouchSwipeLeft) => {
            "Runs when you swipe left on the strip. Without an action it shows the next touch page."
        }
        (_, EventKind::TouchSwipeRight) => {
            "Runs when you swipe right on the strip. Without an action it shows the previous touch page."
        }
        (_, EventKind::TouchSwipeUp) => "Runs when you swipe up on the strip.",
        (_, EventKind::TouchSwipeDown) => "Runs when you swipe down on the strip.",
        (_, EventKind::ButtonPress | EventKind::Display) => "",
    }
}
