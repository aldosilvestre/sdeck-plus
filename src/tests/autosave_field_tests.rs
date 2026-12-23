//! Every editable widget of the binding form reaches autosave (odd/tasks/guided-workspace.md
//! T3, S4). For every kind of action and option, each widget on screen is changed through its
//! own signal and the stored control must follow, or the form must say what is missing. The
//! widgets are found by walking the form, so one added later cannot be forgotten.
use super::action_catalog_tests::catalog_fixture;
use super::*;
use sdeck_plus::{
    desktop_actions::{DesktopAction, MediaCommand},
    features::{FeatureAction, MultiStep},
    info::InfoSource,
    layers::{DisplayBinding, PageReturn},
    plugins::{PluginBinding, PluginRegistry, Settings},
};
use std::os::unix::fs::PermissionsExt;

/// Two plugins with two actions each, one of them with every setting type and display values.
/// Their executables would leave a marker if anything ran them.
struct Plugins(std::path::PathBuf);

impl Plugins {
    fn new() -> Self {
        let root =
            std::env::temp_dir().join(format!("sdeck-autosave-fields-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let demo = r#"{"id":"demo","version":"1.0.0","protocol_version":1,"name":"Demo",
            "executable":"run",
            "values":[{"id":"level","label":"Level"},{"id":"status","label":"Status"}],
            "actions":[
              {"id":"send","name":"Send","controls":["key","dial_press"],"display":"level",
               "settings":[
                 {"type":"text","id":"channel","label":"Channel","required":true,"max_length":32},
                 {"type":"integer","id":"level","label":"Level","min":0,"max":255,"default":10},
                 {"type":"boolean","id":"loud","label":"Loud"}]},
              {"id":"ping","name":"Ping","controls":["key","dial_press"],"display":"status",
               "settings":[]}]}"#;
        let lights = r#"{"id":"lights","version":"1.0.0","protocol_version":1,"name":"Lights",
            "executable":"run",
            "actions":[
              {"id":"toggle","name":"Toggle","controls":["key","dial_press"],"settings":[]},
              {"id":"dim","name":"Dim","controls":["key","dial_press"],"settings":[]}]}"#;
        for (id, manifest) in [("demo", demo), ("lights", lights)] {
            let dir = root.join(id);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("manifest.json"), manifest).unwrap();
            std::fs::write(dir.join("run"), "#!/bin/sh\ntouch ran.marker\n").unwrap();
            std::fs::set_permissions(dir.join("run"), std::fs::Permissions::from_mode(0o755))
                .unwrap();
            PluginRegistry::open(&root).set_enabled(id, true).unwrap();
        }
        Self(root)
    }
}

impl Drop for Plugins {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// One thing of the form a user can change.
enum Field {
    Typed(Entry),
    Number(gtk::SpinButton),
    Block(TextView),
    Picked(gtk::DropDown),
    Checked(gtk::CheckButton),
    Switched(gtk::Switch),
    Toggled(gtk::ToggleButton),
    Pressed(Button),
}

impl Field {
    fn widget(&self) -> gtk::Widget {
        match self {
            Self::Typed(widget) => widget.clone().upcast(),
            Self::Number(widget) => widget.clone().upcast(),
            Self::Block(widget) => widget.clone().upcast(),
            Self::Picked(widget) => widget.clone().upcast(),
            Self::Checked(widget) => widget.clone().upcast(),
            Self::Switched(widget) => widget.clone().upcast(),
            Self::Toggled(widget) => widget.clone().upcast(),
            Self::Pressed(widget) => widget.clone().upcast(),
        }
    }

    /// The widget, its caption and the captions around it, for a failure to name it.
    fn name(&self) -> String {
        let widget = self.widget();
        let mut name = widget.type_().name().to_owned();
        let caption = match self {
            Self::Pressed(button) => button_caption(button).map(|text| text.to_string()),
            _ => None,
        };
        let mut parent = widget.parent();
        for _ in 0..3 {
            let Some(current) = parent else { break };
            if let Some(label) = current.first_child().and_downcast::<Label>() {
                name = format!("{name} under {:?}", label.text());
                break;
            }
            parent = current.parent();
        }
        if let Self::Picked(picker) = self {
            let chosen = picker
                .selected_item()
                .and_downcast::<gtk::StringObject>()
                .map(|item| item.string());
            name = format!("{name} showing {chosen:?}");
        }
        match caption {
            Some(caption) => format!("{name} {caption:?}"),
            None => name,
        }
    }

    /// Change it as a user does, to something else that fits it.
    fn change(&self) {
        match self {
            Self::Typed(entry) => entry.set_text(&other_text(entry)),
            Self::Number(spin) => {
                let (min, max) = spin.range();
                let value = f64::from(spin.value_as_int());
                let next = if value < max { value + 1.0 } else { min };
                spin.set_text(&next.to_string());
            }
            Self::Block(view) => {
                let buffer = view.buffer();
                buffer.insert(&mut buffer.end_iter(), "x");
            }
            Self::Picked(picker) => {
                let items = picker.model().map_or(0, |model| model.n_items());
                assert!(items > 1, "{}: nothing else to choose", self.name());
                let next = match picker.selected() {
                    gtk::INVALID_LIST_POSITION => 0,
                    selected => (selected + 1) % items,
                };
                picker.set_selected(next);
            }
            Self::Checked(check) => check.set_active(!check.is_active()),
            Self::Switched(switch) => switch.set_active(!switch.is_active()),
            Self::Toggled(toggle) => toggle.set_active(!toggle.is_active()),
            Self::Pressed(button) => button.emit_clicked(),
        }
    }
}

/// Another valid value for what `entry` holds.
fn other_text(entry: &Entry) -> String {
    let text = entry.text().to_string();
    let chord = entry
        .placeholder_text()
        .is_some_and(|hint| hint.contains('+'));
    match text.parse::<i64>() {
        _ if chord => "ALT+B".into(),
        Ok(number) if number >= 2 => (number - 1).to_string(),
        Ok(number) => (number + 1).to_string(),
        Err(_) => format!("{text}x"),
    }
}

/// Buttons that open a chooser or a dialog, or refresh a list: they change nothing by
/// themselves. What the chooser picks reaches the entry, and what the step dialog adds the step
/// list (see `multi_action_editor_tests`).
const NOT_EDITS: [&str; 6] = [
    "Refresh",
    "Choose file...",
    "Choose folder...",
    "Add step",
    "Add wait",
    "Edit step",
];

/// What can be changed under `widget`, in tree order; `apart` are the parts that hold no
/// binding of the control (the selection switches).
fn fields(widget: &gtk::Widget, apart: &[gtk::Widget], found: &mut Vec<Field>) {
    if !widget.is_visible()
        || widget.is::<gtk::Popover>()
        || widget.is::<gtk::Scrollbar>()
        || apart.contains(widget)
    {
        return;
    }
    if let Some(entry) = widget.downcast_ref::<Entry>() {
        found.push(Field::Typed(entry.clone()));
    } else if let Some(spin) = widget.downcast_ref::<gtk::SpinButton>() {
        found.push(Field::Number(spin.clone()));
    } else if let Some(view) = widget.downcast_ref::<TextView>() {
        found.push(Field::Block(view.clone()));
    } else if let Some(picker) = widget.downcast_ref::<gtk::DropDown>() {
        found.push(Field::Picked(picker.clone()));
    } else if let Some(check) = widget.downcast_ref::<gtk::CheckButton>() {
        found.push(Field::Checked(check.clone()));
    } else if let Some(switch) = widget.downcast_ref::<gtk::Switch>() {
        found.push(Field::Switched(switch.clone()));
    } else if let Some(toggle) = widget.downcast_ref::<gtk::ToggleButton>() {
        found.push(Field::Toggled(toggle.clone()));
    } else if let Some(button) = widget.downcast_ref::<Button>() {
        let caption = button_caption(button).unwrap_or_default();
        if button.is_sensitive() && !NOT_EDITS.contains(&caption.as_str()) {
            found.push(Field::Pressed(button.clone()));
        }
    } else {
        assert!(
            !(widget.is::<gtk::Editable>()
                || widget.is::<gtk::Range>()
                || widget.is::<gtk::MenuButton>()
                || widget.is::<gtk::ListBox>()),
            "a new kind of input in the form: {}",
            widget.type_().name()
        );
        let mut child = widget.first_child();
        while let Some(current) = child {
            fields(&current, apart, found);
            child = current.next_sibling();
        }
    }
}

/// One control as a case sets it up.
#[derive(Clone, Debug)]
struct Case {
    action: Action,
    page_return: Option<PageReturn>,
    info: Option<DisplayBinding>,
}

impl Case {
    fn action(action: Action) -> Self {
        Self {
            action,
            page_return: None,
            info: None,
        }
    }

    fn showing(info: DisplayBinding) -> Self {
        Self {
            info: Some(info),
            ..Self::action(Action::Command("true".into()))
        }
    }
}

fn demo(action: &str) -> PluginBinding {
    let mut settings = Settings::new();
    if action == "send" {
        settings.insert("channel".into(), "general".into());
        settings.insert("level".into(), 10.into());
        settings.insert("loud".into(), false.into());
    }
    PluginBinding::new("demo", action, settings)
}

fn cases() -> Vec<Case> {
    let feature = |feature| Case::action(Action::Feature(feature));
    let mut cases: Vec<Case> = feature_editor::examples()
        .into_iter()
        .map(feature)
        .collect();
    cases.push(feature(FeatureAction::Multi {
        steps: vec![
            MultiStep::Action(Action::Emit("first".into())),
            MultiStep::Wait { milliseconds: 100 },
            MultiStep::Action(Action::Emit("last".into())),
        ],
    }));
    cases.push(feature(FeatureAction::Plugin(demo("send"))));
    for action in [
        Action::SwitchLayer("Base".into()),
        Action::Command("true".into()),
        Action::Launch {
            executable: "/usr/bin/app".into(),
            args: vec!["one".into()],
        },
        Action::Shortcut {
            modifiers: Vec::new(),
            key: "K".into(),
        },
        Action::Emit("name".into()),
    ] {
        cases.push(Case::action(action));
    }
    cases.push(Case {
        page_return: Some(PageReturn {
            layer: "Studio".into(),
            seconds: 30,
        }),
        ..Case::action(Action::Command("true".into()))
    });
    for info in [
        DisplayBinding::Source(InfoSource::Clock),
        DisplayBinding::Source(InfoSource::Weather),
        DisplayBinding::Plugin(demo("ping")),
        DisplayBinding::ObsMeter {
            input: "Mic".into(),
        },
        DisplayBinding::ObsVolume {
            input: "Mic".into(),
        },
    ] {
        cases.push(Case::showing(info));
    }
    cases
}

/// What a control stores: action, page return, information and the weather location it shows.
type Stored = (
    Action,
    Option<PageReturn>,
    Option<DisplayBinding>,
    Option<String>,
);

fn weather(info: &Option<DisplayBinding>) -> bool {
    matches!(info, Some(DisplayBinding::Source(InfoSource::Weather)))
}

fn stored(layers: &Rc<RefCell<LayerStore>>, trigger: &Trigger) -> Stored {
    let store = layers.borrow();
    let action = store
        .binding("Base", trigger)
        .map(|action| sdeck_plus::asset_links::unlink_action(store.root(), &action))
        .unwrap_or(Action::None);
    let info = store.display_binding("Base", trigger);
    let location = weather(&info)
        .then(|| sdeck_plus::info::load_location(store.root()))
        .flatten();
    (action, store.page_return("Base", trigger), info, location)
}

/// What the form on screen says, when it is complete: the store takes it.
fn shown(
    ui: &BindingUi,
    layers: &Rc<RefCell<LayerStore>>,
    trigger: &Trigger,
) -> Result<Stored, String> {
    let action = ui.binding_from_widgets(layers)?.2;
    let page_return = ui.page_return_from_widgets()?;
    let info = ui.info_from_widgets()?;
    let location = weather(&info).then(|| ui.info_location.text().trim().to_owned());
    if location.as_deref() == Some("") {
        return Err("no location".into());
    }
    if matches!(&action, Action::Command(text) if text.trim().is_empty()) {
        return Err("no command".into());
    }
    layers
        .borrow()
        .clone()
        .set_binding(
            "Base",
            trigger,
            action.clone(),
            page_return.clone(),
            info.clone(),
        )
        .map_err(|error| error.to_string())?;
    Ok((action, page_return, info, location))
}

fn walk(
    widgets: &MonitorWidgets,
    layers: &Rc<RefCell<LayerStore>>,
    requests: &mpsc::Receiver<LayerCommand>,
    control: ControlKind,
    number: u8,
    trigger: Trigger,
    cases: &[Case],
) {
    let ui = &widgets.binding_ui;
    let form = ui.action_guidance.parent().expect("the Inspector's form");
    let options = ui.info_row.parent().expect("the Binding tab");
    // They choose which event of the control is edited, not what it does.
    let apart = [
        ui.event_picker.clone().upcast::<gtk::Widget>(),
        ui.hold_toggle.clone().upcast(),
    ];
    let appearance = descendant_with_class(&form, "appearance-section");
    let apart: Vec<_> = apart.into_iter().chain(appearance).collect();
    ui.select_control(control, Some(number), true).unwrap();
    let root = layers.borrow().root().to_path_buf();
    let pristine = layers.borrow().clone();
    let on_screen = || {
        let mut found = Vec::new();
        fields(&form, &apart, &mut found);
        fields(&options, &apart, &mut found);
        found
    };
    for case in cases {
        let set_up = || {
            ui.autosave.discard_draft();
            sdeck_plus::info::save_location(&root, "Madrid").unwrap();
            let mut store = pristine.clone();
            store
                .set_binding(
                    "Base",
                    &trigger,
                    case.action.clone(),
                    case.page_return.clone(),
                    case.info.clone(),
                )
                .unwrap_or_else(|error| panic!("{case:?}: {error}"));
            *layers.borrow_mut() = store;
            ui.load_selected_binding(layers);
            ui.info_obs.list(&["Mic", "Desktop"]);
            ui.feature_editor.obs_source().list(&["Mic", "Desktop"]);
            ui.feature_editor.offer_audio_devices();
            while requests.try_recv().is_ok() {}
        };
        set_up();
        let count = on_screen().len();
        assert!(count > 0, "{case:?}: an empty form");
        for index in 0..count {
            set_up();
            let found = on_screen();
            assert_eq!(found.len(), count, "{case:?}: the same form");
            let field = &found[index];
            let name = field.name();
            let before = stored(layers, &trigger);
            assert_eq!(
                shown(ui, layers, &trigger).as_ref(),
                Ok(&before),
                "{case:?}: the form shows what is stored"
            );
            field.change();
            ui.autosave.flush();
            match shown(ui, layers, &trigger) {
                Ok(form) => {
                    let after = stored(layers, &trigger);
                    assert_ne!(after, before, "{case:?}: {name} changed nothing stored");
                    assert_eq!(after, form, "{case:?}: {name} did not reach autosave");
                }
                Err(missing) => {
                    let line = ui.autosave.status().text().to_string();
                    assert!(
                        ui.autosave.has_unsaved() && line.starts_with("Not saved yet: "),
                        "{case:?}: {name} left the form incomplete ({missing}) unsaid: {line}"
                    );
                    assert_eq!(stored(layers, &trigger), before, "{case:?}: {name}");
                }
            }
        }
    }
    ui.autosave.discard_draft();
    *layers.borrow_mut() = pristine;
}

fn descendant_with_class(widget: &gtk::Widget, class: &str) -> Option<gtk::Widget> {
    if widget.has_css_class(class) {
        return Some(widget.clone());
    }
    let mut child = widget.first_child();
    while let Some(current) = child {
        if let Some(found) = descendant_with_class(&current, class) {
            return Some(found);
        }
        child = current.next_sibling();
    }
    None
}

#[test]
fn every_editable_widget_of_a_keys_form_reaches_autosave() {
    run_gtk_test(|| {
        catalog_fixture("autosave-key-fields", |widgets, layers, requests| {
            let plugins = Plugins::new();
            widgets.binding_ui.plugins.load(plugins.0.clone());
            walk(
                widgets,
                layers,
                requests,
                ControlKind::Button,
                3,
                Trigger::KeyPress(3),
                &cases(),
            );
        })
    });
}

/// A dial shows the Action picker, which a key leaves to the catalog.
#[test]
fn every_editable_widget_of_a_dials_form_reaches_autosave() {
    run_gtk_test(|| {
        catalog_fixture("autosave-dial-fields", |widgets, layers, requests| {
            let plugins = Plugins::new();
            widgets.binding_ui.plugins.load(plugins.0.clone());
            let feature = |feature| Case::action(Action::Feature(feature));
            let mut cases = vec![
                feature(FeatureAction::Desktop(DesktopAction::Media(
                    MediaCommand::Mute,
                ))),
                feature(FeatureAction::Desktop(DesktopAction::PlayAudio {
                    path: "/tmp/a track.ogg".into(),
                })),
                feature(FeatureAction::Plugin(demo("send"))),
                Case::showing(DisplayBinding::Source(InfoSource::Clock)),
            ];
            cases.extend(
                [
                    Action::SwitchLayer("Base".into()),
                    Action::Command("true".into()),
                    Action::Emit("name".into()),
                ]
                .map(Case::action),
            );
            walk(
                widgets,
                layers,
                requests,
                ControlKind::Encoder,
                1,
                Trigger::EncoderPress(1),
                &cases,
            );
        })
    });
}
