//! Random sequences over the window with two plugins whose action and setting ids are the same:
//! controls, merged sections and the steps of a multi action are edited while information is
//! switched off and on, the kind of action is changed away and back and the plugins are turned
//! off, removed, updated and read again. Whatever the order:
//!
//! - settings typed for one plugin and action are never shown in, nor stored under, another;
//! - a change of the installed plugins alone writes nothing;
//! - showing a form again never stores a plugin other than the one the control had, when that
//!   one cannot be used.
//!
//! Every typed value says whose it is, so a moved one is recognised. A seed decides a sequence.
//! The normal run takes a few; `SDECK_PLUGIN_SEQUENCES` runs that many instead, starting at
//! `SDECK_PLUGIN_SEQUENCE_FROM`.
use super::autosave_tests::Rig;
use super::preview_model_tests::{model_fixture, ModelFixture};
use super::*;
use crate::action_catalog::{assign_selected, CatalogAction};
use crate::action_form::STEP_PLUGIN;
use crate::plugin_ui::{manage, PluginEditor};
use sdeck_plus::{
    device_model::PLUS,
    features::{FeatureAction, MultiStep},
    layers::DisplayBinding,
    organization::Organization,
    plugins::Settings,
};
use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

const PLUGINS: [(&str, &str); 2] = [("alpha", "Alpha"), ("beta", "Beta")];
/// The ids both plugins declare: two actions and one standalone value.
const IDS: [&str; 3] = ["send", "post", "reading"];
const SEEDS: u64 = 12;
const STEPS: usize = 60;

/// A small seeded generator (xorshift).
struct Rng(u64);

impl Rng {
    fn below(&mut self, bound: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % bound.max(1) as u64) as usize
    }
}

/// The installed plugins, each as present or not, and whether an update dropped its "send".
struct Shelf {
    root: PathBuf,
    present: [bool; 2],
    dropped: [bool; 2],
    version: [u32; 2],
}

impl Shelf {
    fn new(seed: u64) -> Self {
        let root = std::env::temp_dir().join(format!(
            "sdeck-plugin-sequence-{seed}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let mut shelf = Self {
            root,
            present: [false; 2],
            dropped: [false; 2],
            version: [1; 2],
        };
        shelf.install(0);
        shelf.install(1);
        shelf
    }

    fn install(&mut self, plugin: usize) {
        let (id, name) = PLUGINS[plugin];
        let dir = self.root.join(id);
        std::fs::create_dir_all(&dir).unwrap();
        let fields = r#"{"type":"text","id":"channel","label":"Channel","max_length":32},
            {"type":"integer","id":"level","label":"Level","min":0,"max":255,"default":0}"#;
        let actions: Vec<String> = IDS[..2]
            .iter()
            .filter(|&&action| !(self.dropped[plugin] && action == "send"))
            .map(|action| {
                format!(
                    r#"{{"id":"{action}","name":"{action} {name}","display":"level",
                    "controls":["key","dial_turn","dial_press","touch"],"settings":[{fields}]}}"#
                )
            })
            .collect();
        std::fs::write(
            dir.join("manifest.json"),
            format!(
                r#"{{"id":"{id}","version":"1.0.{}","protocol_version":1,"name":"{name}",
                "executable":"run","actions":[{}],
                "values":[{{"id":"level","label":"Level of {name}"}},
                  {{"id":"reading","label":"Reading of {name}","settings":[{fields}]}}]}}"#,
                self.version[plugin],
                actions.join(",")
            ),
        )
        .unwrap();
        std::fs::write(dir.join("run"), "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(dir.join("run"), std::fs::Permissions::from_mode(0o755)).unwrap();
        self.present[plugin] = true;
    }

    fn uninstall(&mut self, plugin: usize) {
        std::fs::remove_dir_all(self.root.join(PLUGINS[plugin].0)).unwrap();
        self.present[plugin] = false;
    }
}

impl Drop for Shelf {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// The number a level field takes for `plugin`'s `id`: its hundreds and tens say whose it is.
fn level_of(plugin: &str, id: &str) -> i64 {
    let plugin = PLUGINS.iter().position(|(known, _)| *known == plugin);
    let id = IDS.iter().position(|known| *known == id);
    100 * (plugin.unwrap() as i64 + 1) + 10 * id.unwrap() as i64
}

/// Why `settings`, held or shown for `plugin`'s `id`, were typed for something else.
fn foreign(plugin: &str, id: &str, settings: &Settings) -> Option<String> {
    let text = settings.get("channel").and_then(|value| value.as_str());
    let level = settings.get("level").and_then(serde_json::Value::as_i64);
    let moved_text = text.is_some_and(|text| !text.starts_with(&format!("{plugin}.{id}#")));
    let moved_level = level
        .is_some_and(|level| level >= 100 && (level - level_of(plugin, id)).div_euclid(10) != 0);
    (moved_text || moved_level).then(|| format!("{plugin}/{id} holds {settings:?}"))
}

/// The plugin bindings of one control: its action, the steps of its multi action and its
/// information.
#[derive(Clone, Debug, Default, PartialEq)]
struct Held {
    action: Option<String>,
    steps: Vec<String>,
    info: Option<String>,
}

fn triggers() -> Vec<Trigger> {
    let mut all = vec![Trigger::TouchTap, Trigger::TouchPress];
    for key in 1..=3 {
        all.extend([Trigger::KeyPress(key), Trigger::KeyHold(key)]);
    }
    for dial in 1..=2 {
        all.extend([
            Trigger::EncoderPress(dial),
            Trigger::EncoderClockwise(dial),
            Trigger::EncoderCounterClockwise(dial),
        ]);
    }
    for zone in 1..=4 {
        all.extend([Trigger::ZoneTap(zone), Trigger::ZonePress(zone)]);
    }
    all
}

/// Every plugin binding the store holds: what each names, and the first that holds another's
/// settings.
fn stored(layers: &Rc<RefCell<LayerStore>>) -> (BTreeMap<String, Held>, Option<String>) {
    let store = layers.borrow();
    let mut all = BTreeMap::new();
    let mut moved = None;
    for trigger in triggers() {
        let Some(owner) = store
            .binding_layer("Base", &trigger)
            .map(|layer| layer.name.clone())
        else {
            continue;
        };
        let mut check = |plugin: &str, id: &str, settings: &Settings| {
            if let Some(why) = foreign(plugin, id, settings) {
                moved.get_or_insert(format!("{trigger:?}: {why}"));
            }
        };
        let mut held = Held::default();
        let action = store.binding(&owner, &trigger);
        let steps: Vec<&Action> = match &action {
            Some(Action::Feature(FeatureAction::Multi { steps })) => steps
                .iter()
                .filter_map(|step| match step {
                    MultiStep::Action(action) => Some(action),
                    MultiStep::Wait { .. } => None,
                })
                .collect(),
            other => other.iter().collect(),
        };
        for step in steps {
            if let Action::Feature(FeatureAction::Plugin(binding)) = step {
                check(&binding.plugin_id, &binding.action_id, &binding.settings);
                held.steps.push(binding.plugin_id.clone());
            }
        }
        if let Some(Action::Feature(FeatureAction::Plugin(binding))) = &action {
            held.action = Some(binding.plugin_id.clone());
            held.steps.clear();
        }
        match store.display_binding(&owner, &trigger) {
            Some(DisplayBinding::Plugin(binding)) => {
                check(&binding.plugin_id, &binding.action_id, &binding.settings);
                held.info = Some(binding.plugin_id);
            }
            Some(DisplayBinding::PluginValue(binding)) => {
                check(&binding.plugin_id, &binding.value_id, &binding.settings);
                held.info = Some(binding.plugin_id);
            }
            _ => {}
        }
        if held != Held::default() {
            all.insert(format!("{trigger:?}"), held);
        }
    }
    (all, moved)
}

/// Lets the window finish what was started, then answers its writes as the worker does.
fn settle(rig: &Rig) {
    let context = glib::MainContext::default();
    for _ in 0..500 {
        if !context.iteration(false) {
            break;
        }
    }
    rig.answer();
}

/// One seed's window, plugins and what the sequence remembers of the control on screen.
struct Sequence<'a> {
    rig: Rig<'a>,
    fixture: &'a ModelFixture,
    shelf: Shelf,
    rng: Rng,
    /// The plugin the control on screen had for its action and its information: the last one
    /// chosen or typed for in its form, or stored for it.
    action_of: Option<String>,
    info_of: Option<String>,
    /// What the store held for the control on screen when last looked at.
    seen: Held,
    typed: u32,
}

impl Sequence<'_> {
    fn ui(&self) -> &BindingUi {
        self.rig.ui()
    }

    fn select(&mut self) -> String {
        let controls = [
            (ControlKind::Button, 1, 0),
            (ControlKind::Button, 2, 0),
            (ControlKind::Button, 2, 0),
            (ControlKind::Encoder, 1, 0),
            (ControlKind::Encoder, 2, 1),
            // Sections 1 and 2 are one merged cell.
            (ControlKind::Touch, 1, 0),
            (ControlKind::Touch, 3, 0),
            (ControlKind::Touch, 0, 0),
        ];
        let (control, number, event) = controls[self.rng.below(controls.len())];
        let ui = self.rig.ui();
        ui.select_control(control, Some(number), true).unwrap();
        ui.event_picker.set_selected(event);
        ui.load_selected_binding(&self.fixture.layers);
        self.action_of = None;
        self.info_of = None;
        self.seen = Held::default();
        format!("select {control:?} {number} event {event}")
    }

    /// The step form, while its popover is open.
    fn step_dialog(&self) -> Option<multi_editor::StepDialog> {
        let steps = self.ui().feature_editor.steps()?;
        steps
            .dialog()
            .filter(|dialog| dialog.popover.widget.is_visible())
    }

    /// The forms a user can act on: each with the name the log gives it.
    fn forms(&self) -> Vec<(&'static str, PluginEditor)> {
        let ui = self.ui();
        let mut forms = vec![
            ("action", ui.plugin_editor.clone()),
            ("info", ui.info_plugin_editor.clone()),
        ];
        if let Some(dialog) = self.step_dialog() {
            forms.push(("step", dialog.form.plugin.clone()));
        }
        forms.retain(|(_, editor)| editor.get_visible());
        forms
    }

    /// Chooses or types in one of the forms on screen.
    fn edit_form(&mut self, what: usize) -> String {
        let forms = self.forms();
        debug_assert!(!forms.is_empty(), "a form is on screen");
        let (name, editor) = forms[self.rng.below(forms.len())].clone();
        self.edit_in(name, &editor, what)
    }

    /// Chooses (`what` 0 a plugin, 1 an action) or types in the form `name`.
    fn edit_in(&mut self, name: &str, editor: &PluginEditor, what: usize) -> String {
        let pick = self.rng.below(8);
        let done = match what {
            0 => {
                editor.choose_row(false, pick);
                format!("choose plugin row {pick} in {name}")
            }
            1 => {
                editor.choose_row(true, pick);
                format!("choose action row {pick} in {name}")
            }
            _ => {
                let (Some(plugin), Some(id)) = editor.selected_ids() else {
                    return format!("nothing to type in {name}");
                };
                self.typed += 1;
                let text = format!("{plugin}.{id}#{}", self.typed);
                if what == 2 {
                    editor.set_text("channel", &text);
                } else {
                    let level = level_of(&plugin, &id) + 1 + i64::from(self.typed % 8);
                    editor.set_integer("level", level);
                }
                format!("type {text} in {name}")
            }
        };
        if let (Some(plugin), _) = editor.selected_ids() {
            match name {
                "action" => self.action_of = Some(plugin),
                "info" => self.info_of = Some(plugin),
                _ => {}
            }
        }
        done
    }

    /// The plugin a change is about: more often than not one the control on screen has.
    fn target(&mut self) -> usize {
        let had = if self.rng.below(2) == 0 {
            self.action_of.as_ref().or(self.info_of.as_ref())
        } else {
            self.info_of.as_ref().or(self.action_of.as_ref())
        };
        match had.and_then(|had| PLUGINS.iter().position(|(id, _)| id == had)) {
            Some(had) if self.rng.below(4) > 0 => had,
            _ => self.rng.below(2),
        }
    }

    fn toggle_enabled(&mut self) -> String {
        let plugin = self.target();
        let id = PLUGINS[plugin].0;
        if !self.shelf.present[plugin] {
            return format!("{id} is not installed");
        }
        let on = self.unusable(id, true);
        manage::set_enabled(&self.ui().plugins, id, on).unwrap();
        format!("enable {id} {on}")
    }

    fn change_folder(&mut self, update: bool) -> String {
        let plugin = self.target();
        let id = PLUGINS[plugin].0;
        let done = if update {
            if !self.shelf.present[plugin] {
                return format!("{id} is not installed");
            }
            self.shelf.dropped[plugin] = !self.shelf.dropped[plugin];
            self.shelf.version[plugin] += 1;
            self.shelf.install(plugin);
            format!("update {id}, send dropped: {}", self.shelf.dropped[plugin])
        } else if self.shelf.present[plugin] {
            self.shelf.uninstall(plugin);
            format!("remove {id}")
        } else {
            self.shelf.install(plugin);
            format!("install {id}")
        };
        manage::update(&self.ui().plugins);
        done
    }

    /// Whether the control's plugin cannot be used: gone, or for information turned off.
    fn unusable(&self, plugin: &str, info: bool) -> bool {
        let found = self.ui().plugins.manifest(plugin);
        found.is_none_or(|(_, enabled)| info && !enabled)
    }

    /// Switches information on, chooses the plugin kind of information or of action: a form is
    /// shown again. Returns what was done and the rule it broke, if any.
    fn show_again(&mut self, which: usize) -> (String, Option<String>) {
        let ui = self.rig.ui().clone();
        let layers = self.fixture.layers.clone();
        let trigger = ui.selected_layer_and_trigger(&layers).map(|(_, t)| t).ok();
        let held = |rig: &Rig| {
            let _ = rig;
            trigger
                .as_ref()
                .and_then(|trigger| stored(&layers).0.get(&format!("{trigger:?}")).cloned())
                .unwrap_or_default()
        };
        let before = held(&self.rig);
        let info = which < 2;
        let done = match which {
            0 if ui.info_toggle.get_visible() && !ui.info_toggle.is_active() => {
                ui.info_toggle.set_active(true);
                "information on"
            }
            1 if ui.info_row.get_visible() && ui.info_kind.selected() != 1 => {
                ui.info_kind.set_selected(1);
                "information from a plugin"
            }
            2 if ui.action_picker.selected() != plugin_ui::PLUGIN_PICKER => {
                ui.action_picker.set_selected(plugin_ui::PLUGIN_PICKER);
                "plugin action kind"
            }
            _ => return ("shown already".into(), None),
        };
        ui.autosave.flush();
        settle(&self.rig);
        let after = held(&self.rig);
        let (had, was, now) = if info {
            (self.info_of.clone(), before.info, after.info)
        } else {
            (self.action_of.clone(), before.action, after.action)
        };
        let broken = had.filter(|had| self.unusable(had, info)).and_then(|had| {
            (now != was && now.as_ref().is_some_and(|now| *now != had))
                .then(|| format!("{had} cannot be used, and {now:?} was stored (was {was:?})"))
        });
        (done.into(), broken)
    }

    /// Switches information off or chooses another kind of action or information.
    fn hide(&mut self, which: usize) -> String {
        let ui = self.ui();
        match which {
            0 => {
                ui.info_toggle.set_active(false);
                "information off".into()
            }
            1 => {
                ui.info_kind.set_selected(0);
                "built-in information".into()
            }
            2 => {
                ui.action_picker.set_selected(4);
                ui.text_entry.set_text("event");
                "named event".into()
            }
            _ => {
                ui.action_picker.set_selected(4);
                ui.text_entry.set_text("");
                "unfinished named event".into()
            }
        }
    }

    /// Opens Add step, changes the step's kind, or adds the step.
    fn step(&mut self, which: usize) -> String {
        if let Some(dialog) = self.step_dialog() {
            return match which {
                0 => {
                    dialog.form.picker.set_selected(3);
                    "step kind away".into()
                }
                1 => {
                    dialog.form.picker.set_selected(STEP_PLUGIN);
                    "step plugin kind".into()
                }
                _ => {
                    dialog.primary.emit_clicked();
                    "add step".into()
                }
            };
        }
        let Some(steps) = self.ui().feature_editor.steps() else {
            return "no steps".into();
        };
        let listed = steps.steps().len();
        if self.ui().action_picker.selected() != 5 || !steps.root().get_visible() || listed >= 6 {
            return "no multi action on screen".into();
        }
        steps.add_step.emit_clicked();
        if let Some(dialog) = self.step_dialog() {
            if dialog
                .form
                .picker
                .model()
                .is_some_and(|m| m.n_items() > STEP_PLUGIN)
            {
                dialog.form.picker.set_selected(STEP_PLUGIN);
            }
        }
        "open Add step".into()
    }

    /// A form is left (information off or of another kind, another action or an unfinished
    /// one, another kind of step), the plugins change and it is shown again: what the sequence
    /// is mostly about.
    fn leave_and_return(&mut self) -> (String, Option<String>) {
        let forms = self.forms();
        if forms.is_empty() {
            let which = self.rng.below(3);
            return self.show_again(which);
        }
        let (name, editor) = forms[self.rng.below(forms.len())].clone();
        let mut done = vec![format!("leave the {name} form")];
        if self.rng.below(3) > 0 {
            let what = 2 + self.rng.below(2);
            done.push(self.edit_in(name, &editor, what));
        }
        let (hide, show) = match name {
            "info" => {
                let hide = self.rng.below(2);
                (Some(hide), Some(hide))
            }
            "action" => (Some(2 + self.rng.below(2)), Some(2)),
            _ => (None, None),
        };
        match hide {
            Some(hide) => done.push(self.hide(hide)),
            None => done.push(self.step(0)),
        }
        for _ in 0..1 + self.rng.below(2) {
            let (change, broken) = self.plugins_change();
            done.push(change);
            if broken.is_some() {
                return (done.join(", "), broken);
            }
        }
        let broken = match show {
            Some(show) => {
                let (shown, broken) = self.show_again(show);
                done.push(shown);
                broken
            }
            None => {
                done.push(self.step(1));
                None
            }
        };
        (done.join(", "), broken)
    }

    /// One random operation: what it did, and the rule it broke.
    fn act(&mut self) -> (String, Option<String>) {
        let done = match self.rng.below(24) {
            0 => self.select(),
            1..=7 if !self.forms().is_empty() => {
                let what = [0, 0, 1, 2, 2, 3, 2][self.rng.below(7)];
                self.edit_form(what)
            }
            // Nothing to edit: a form is brought up.
            1..=10 => {
                let which = self.rng.below(3);
                return self.show_again(which);
            }
            11 => {
                let which = self.rng.below(4);
                self.hide(which)
            }
            12..=15 => return self.leave_and_return(),
            16 | 17 => return self.plugins_change(),
            18 => self.assign(),
            19 => {
                let ui = self.ui();
                if ui.return_toggle.get_visible() {
                    ui.return_toggle.set_active(!ui.return_toggle.is_active());
                }
                "return".into()
            }
            20 => {
                self.ui().autosave.flush();
                "flush".into()
            }
            21 => {
                // A multi action on key 2, whose steps are then added.
                let ui = self.ui();
                if ui.control_kind() == ControlKind::Button && ui.control_number() == Some(2) {
                    ui.action_picker.set_selected(5);
                    "more actions".into()
                } else {
                    self.select()
                }
            }
            _ => {
                let which = self.rng.below(3);
                self.step(which)
            }
        };
        (done, None)
    }

    /// Assigns a plugin's action from the list of actions.
    fn assign(&mut self) -> String {
        let (plugin, id) = (self.rng.below(2), self.rng.below(2));
        let (plugin, id) = (PLUGINS[plugin].0, IDS[id]);
        let usable = self
            .ui()
            .plugins
            .manifest(plugin)
            .is_some_and(|(manifest, enabled)| enabled && manifest.action(id).is_some());
        let layers = self.fixture.layers.clone();
        if usable && assign_selected(self.ui(), &layers, &CatalogAction::plugin(plugin, id)) {
            self.action_of = Some(plugin.into());
            // Assigning to a key or a dial replaces what it shows too.
            if matches!(
                self.ui().control_kind(),
                ControlKind::Button | ControlKind::Encoder
            ) {
                self.info_of = None;
            }
        }
        format!("assign {plugin}/{id}")
    }

    /// Turns a plugin off or on, removes or installs it, updates it or reads them all again,
    /// with nothing pending: none of it writes a binding.
    fn plugins_change(&mut self) -> (String, Option<String>) {
        self.ui().autosave.flush();
        settle(&self.rig);
        let before = stored(&self.fixture.layers).0;
        let done = match self.rng.below(4) {
            0 => self.toggle_enabled(),
            1 => self.change_folder(false),
            2 => self.change_folder(true),
            _ => {
                manage::update(&self.ui().plugins);
                "read the plugins again".into()
            }
        };
        settle(&self.rig);
        self.ui().autosave.flush();
        settle(&self.rig);
        let after = stored(&self.fixture.layers).0;
        let broken = (after != before)
            .then(|| format!("a change of the plugins wrote: {before:?} -> {after:?}"));
        (done, broken)
    }

    /// What the editor shows, for the log of a failing sequence.
    fn state(&self) -> String {
        let ui = self.ui();
        let forms: Vec<String> = self
            .forms()
            .iter()
            .map(|(name, editor)| {
                let (plugin, id) = editor.selected_ids();
                format!("{name} {plugin:?}/{id:?}")
            })
            .collect();
        format!(
            "information {} kind {}, action {}, {}",
            ui.info_toggle.is_active(),
            ui.info_kind.selected(),
            ui.action_picker.selected(),
            forms.join(", ")
        )
    }

    /// The first rule the store or a form on screen breaks.
    fn broken(&mut self) -> Option<String> {
        let (all, moved) = stored(&self.fixture.layers);
        if let Some(moved) = moved {
            return Some(format!("stored under another: {moved}"));
        }
        for (name, editor) in self.forms() {
            let (Some(plugin), Some(id)) = editor.selected_ids() else {
                continue;
            };
            if let Some(why) = foreign(&plugin, &id, &editor.field_values()) {
                return Some(format!("shown in the {name} form under another: {why}"));
            }
        }
        // What is newly stored for the control on screen is what it has now.
        let trigger = self
            .ui()
            .selected_layer_and_trigger(&self.fixture.layers)
            .map(|(_, trigger)| trigger);
        let held = trigger
            .ok()
            .and_then(|trigger| all.get(&format!("{trigger:?}")).cloned())
            .unwrap_or_default();
        if held.action != self.seen.action && held.action.is_some() {
            self.action_of.clone_from(&held.action);
        }
        if held.info != self.seen.info && held.info.is_some() {
            self.info_of.clone_from(&held.info);
        }
        self.seen = held;
        None
    }
}

/// Runs the sequence of `seed`; what broke, with the steps that led there.
fn sequence(seed: u64) -> Option<String> {
    let fixture = model_fixture(
        &format!("plugin-sequence-{seed}"),
        &PLUS,
        |store, images| {
            let organization = Organization::in_memory(store);
            store
                .initialize_touchscreens(&organization, images)
                .unwrap();
            store.merge_sections("Base", 1, 2).unwrap();
            let steps = vec![MultiStep::Action(Action::Emit("first".into()))];
            store
                .bind(
                    "Base",
                    Trigger::KeyPress(2),
                    Action::Feature(FeatureAction::Multi { steps }),
                )
                .unwrap();
            store.persist().unwrap();
        },
    )?;
    let shelf = Shelf::new(seed);
    let ui = &fixture.widgets.binding_ui;
    // Typing is saved when the sequence flushes it, never by the clock.
    ui.autosave.set_pause(Duration::from_secs(3600));
    ui.plugins.load(shelf.root.clone());
    for (id, _) in PLUGINS {
        manage::set_enabled(&ui.plugins, id, true).unwrap();
    }
    let mut run = Sequence {
        rig: Rig::new(
            &fixture.widgets,
            &fixture.layers,
            fixture.requests.as_ref().unwrap(),
        ),
        fixture: &fixture,
        shelf,
        rng: Rng(seed.wrapping_add(1).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1),
        action_of: None,
        info_of: None,
        seen: Held::default(),
        typed: 0,
    };
    let mut log = vec![run.select()];
    for step in 0..STEPS {
        settle(&run.rig);
        let (done, broken) = run.act();
        log.push(format!("{step}: {done} [{}]", run.state()));
        settle(&run.rig);
        if let Some(why) = broken.or_else(|| run.broken()) {
            return Some(format!("seed {seed}: {why}\n{}", log.join("\n")));
        }
    }
    None
}

#[test]
fn settings_never_move_to_another_plugin_in_random_sequences() {
    run_gtk_test(|| {
        let number = |name: &str| std::env::var(name).ok().and_then(|v| v.parse().ok());
        let from = number("SDECK_PLUGIN_SEQUENCE_FROM").unwrap_or(0);
        let count = number("SDECK_PLUGIN_SEQUENCES").unwrap_or(SEEDS);
        let failures: Vec<String> = (from..from + count).filter_map(sequence).collect();
        assert!(
            failures.is_empty(),
            "{} of {count} sequences broke a rule; the first:\n{}",
            failures.len(),
            failures[0]
        );
    });
}
