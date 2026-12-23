//! Both Studio side panels, the Action library on the left and the Inspector on the right,
//! stay whole at every window size the app allows and for every model (L-sidebars): a panel
//! scrolls vertically inside itself, it is never cut by the window edge, nothing inside it is
//! allocated outside the part of it that shows, and the preview between them shrinks to fit
//! instead of pushing them out. Each panel also keeps one width whatever it shows: a multi
//! action, a plugin's long names or any other form never widens the Inspector, and no tab or
//! content widens the library (L-inspector-width). Checked in real off-screen windows.
use super::preview_model_tests::{descendants_of, ExplicitLook};
use super::*;
use sdeck_plus::{
    device_control::DeviceAction,
    device_model::{DeviceModel, PLUS, PLUS_XL, XL},
    local_artwork::ArtworkStore,
    preview_layout::ControlRef,
};

/// A production window over `model`'s stores, configured like a running session and presented
/// at `size` (`None` = the smallest size the window allows), with the toast overlay around the
/// clamp as in the app.
pub(super) struct StudioWindow {
    pub(super) window: ApplicationWindow,
    pub(super) widgets: MonitorWidgets,
    pub(super) root: std::path::PathBuf,
    _requests: mpsc::Receiver<LayerCommand>,
    _hardware: mpsc::Receiver<ArtworkCommand>,
    _device: mpsc::Receiver<DeviceAction>,
    _events: mpsc::Receiver<MonitorEvent>,
}

impl Drop for StudioWindow {
    fn drop(&mut self) {
        self.widgets.feature_runtime.stop_info_worker();
        self.window.destroy();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

pub(super) fn studio_window(
    model: &'static DeviceModel,
    size: Option<(i32, i32)>,
) -> Option<StudioWindow> {
    if !init_gtk_for_test() {
        return None;
    }
    gtk::Settings::default()
        .unwrap()
        .set_gtk_enable_animations(false);
    let root = std::env::temp_dir().join(format!(
        "studio-sidebars-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let mut store = LayerStore::open_at_model(root.join("layers"), model).unwrap();
    let mut images =
        ArtworkStore::open_at_for_layer_model(root.join("artwork"), Some("Base"), model).unwrap();
    // Touch pages as every session opens them, two of them so the canvas shows its touch page
    // tools with a dial or the strip selected.
    let organization = sdeck_plus::organization::Organization::in_memory(&store);
    store
        .initialize_touchscreens(&organization, &mut images)
        .unwrap();
    store.create_touchscreen_page("Base").unwrap();
    let layers = Rc::new(RefCell::new(store));
    let (output, hardware) = mpsc::channel();
    let artwork = ArtworkUi {
        store: Rc::new(RefCell::new(Some(images))),
        layers: layers.clone(),
        pictures: Rc::new(RefCell::new(Vec::new())),
        output,
        last_layer: Rc::new(RefCell::new(None)),
        chooser_owners: Rc::new(RefCell::new(Default::default())),
        selected_target: Rc::new(Cell::new(ArtworkTarget::Keypad(1))),
        text_editor: Rc::new(RefCell::new(std::rc::Weak::new())),
        info: Rc::default(),
    };
    let (commands, requests) = mpsc::channel();
    let (width, height) = size.unwrap_or((1, 1));
    let window = ApplicationWindow::builder()
        .default_width(width)
        .default_height(height)
        .build();
    install_style(&window);
    let widgets = build_widgets(window.clone(), layers, artwork, commands);
    let (device_sender, device) = mpsc::channel();
    let (event_sender, events) = mpsc::channel();
    widgets.feature_runtime.configure(
        Ok(organization),
        Ok(sdeck_plus::obs::ObsConfig::default()),
        device_sender,
        event_sender,
    );
    window.set_child(Some(&widgets.toast.wrap(&widgets.root)));
    window.present();
    wait_for_frame(&window);
    Some(StudioWindow {
        window,
        widgets,
        root,
        _requests: requests,
        _hardware: hardware,
        _device: device,
        _events: events,
    })
}

fn class_in(root: &gtk::Widget, class: &str) -> gtk::Widget {
    descendants_of::<gtk::Widget>(root)
        .into_iter()
        .find(|widget| widget.has_css_class(class))
        .unwrap_or_else(|| panic!("no widget with class {class}"))
}

/// The window's content: the toast overlay that holds the whole shell.
pub(super) fn content(f: &StudioWindow) -> gtk::Widget {
    f.window.child().expect("the window content")
}

fn is_scroller(widget: &gtk::Widget) -> bool {
    widget.is::<gtk::ScrolledWindow>()
}

/// What of `panel` does not show whole in the window: the panel cut by the window edge, a
/// scroller inside it that scrolls sideways, and widgets allocated outside the visible part of
/// the panel (or, sideways, outside the scroller they sit in).
fn clipping(f: &StudioWindow, panel: &gtk::Widget, name: &str) -> Vec<String> {
    let content = content(f);
    let (width, height) = (content.width() as f32, content.height() as f32);
    let mut problems = Vec::new();
    let bounds = panel.compute_bounds(&content).unwrap();
    if bounds.x() < -0.5
        || bounds.x() + bounds.width() > width + 0.5
        || bounds.y() < -0.5
        || bounds.y() + bounds.height() > height + 0.5
    {
        problems.push(format!(
            "{name} is cut by the {width}x{height} window: {bounds:?}"
        ));
        return problems;
    }
    let mut stack = vec![panel.clone()];
    while let Some(widget) = stack.pop() {
        let mut child = widget.first_child();
        while let Some(current) = child {
            child = current.next_sibling();
            if !current.is_visible() || !current.is_mapped() || current.is::<gtk::Scrollbar>() {
                continue;
            }
            if let Ok(scroller) = current.clone().downcast::<gtk::ScrolledWindow>() {
                let adjustment = scroller.hadjustment();
                if adjustment.upper() > adjustment.page_size() + 0.5 {
                    problems.push(format!(
                        "{name}: a scroller shows {} of {}px of its content's width",
                        adjustment.page_size(),
                        adjustment.upper()
                    ));
                }
            }
            // The visible area of `current`: the nearest scroller inside the panel (sideways
            // only, it may scroll vertically) or the panel itself.
            let clip = current
                .parent()
                .and_then(|parent| {
                    std::iter::successors(Some(parent), |widget| widget.parent())
                        .take_while(|widget| widget != panel)
                        .find(is_scroller)
                })
                .unwrap_or_else(|| panel.clone());
            let area = clip.compute_bounds(&content).unwrap();
            let own = current.compute_bounds(&content).unwrap();
            let sideways =
                own.x() < area.x() - 1.0 || own.x() + own.width() > area.x() + area.width() + 1.0;
            let vertical = !is_scroller(&clip)
                && (own.y() < area.y() - 1.0
                    || own.y() + own.height() > area.y() + area.height() + 1.0);
            if (sideways || vertical) && own.width() > 0.0 && own.height() > 0.0 {
                problems.push(format!(
                    "{name}: {} {:?} is allocated {own:?} outside its visible area {area:?}",
                    current.type_().name(),
                    current.css_classes()
                ));
                // Its children are outside too: one report per cut subtree.
                continue;
            }
            // Text inside entries and drop-downs may scroll by design.
            if current.is::<Entry>() || current.is::<TextView>() || current.is::<gtk::DropDown>() {
                continue;
            }
            stack.push(current);
        }
    }
    problems
}

/// Each side panel, by its CSS class: the library column and the inspector card.
const PANELS: [(&str, &str); 2] = [
    ("settings-sidebar", "Action library"),
    ("editor-card", "Inspector"),
];

fn sidebar_clipping(f: &StudioWindow) -> Vec<String> {
    let content = content(f);
    PANELS
        .iter()
        .flat_map(|(class, name)| clipping(f, &class_in(&content, class), name))
        .collect()
}

/// The drawn preview (the chassis, after its scale) lies inside the canvas between the panels
/// and inside the window.
fn preview_problems(f: &StudioWindow) -> Vec<String> {
    let content = content(f);
    let (width, height) = (content.width() as f32, content.height() as f32);
    let canvas = class_in(&content, "studio-canvas")
        .compute_bounds(&content)
        .unwrap();
    let chassis = class_in(&content, "hardware-chassis")
        .compute_bounds(&content)
        .unwrap();
    let inside = |outer: (f32, f32, f32, f32)| {
        chassis.x() >= outer.0 - 1.0
            && chassis.y() >= outer.1 - 1.0
            && chassis.x() + chassis.width() <= outer.0 + outer.2 + 1.0
            && chassis.y() + chassis.height() <= outer.1 + outer.3 + 1.0
    };
    let mut problems = Vec::new();
    if !inside((canvas.x(), canvas.y(), canvas.width(), canvas.height()))
        || !inside((0.0, 0.0, width, height))
    {
        problems.push(format!(
            "the preview {chassis:?} leaves the canvas {canvas:?} or the {width}x{height} window"
        ));
    }
    problems
}

/// The window sizes the checks and captures use: the default, a short laptop screen at the
/// default width, the smallest window the app allows (`None`) and a full HD screen.
const SIZES: [Option<(i32, i32)>; 4] = [
    Some((DEFAULT_WIDTH, DEFAULT_HEIGHT)),
    Some((DEFAULT_WIDTH, 640)),
    None,
    Some((1920, 1080)),
];

const MODELS: [&DeviceModel; 3] = [&PLUS, &PLUS_XL, &XL];

fn size_name(f: &StudioWindow, size: Option<(i32, i32)>) -> String {
    let content = content(f);
    let actual = format!("{}x{}", content.width(), content.height());
    match size {
        Some(_) => actual,
        None => format!("minimum-{actual}"),
    }
}

fn click_control(f: &StudioWindow, control: ControlRef) {
    // A draft left by the previous state would ask before switching.
    f.widgets.binding_ui.mark_clean();
    f.widgets
        .preview
        .control(control)
        .unwrap_or_else(|| panic!("{control:?} is on the preview"))
        .downcast::<Button>()
        .unwrap()
        .emit_clicked();
}

/// The inspector states the checks visit: at rest (key 1), a dial (or, on a keys-only model,
/// the first key) with Shortcut, which shows the selectors and the widest row of fields and,
/// on a model with touch pages, the canvas' touch page tools, and a touch section, which shows
/// the section tools.
const STATES: [&str; 3] = ["default", "busy", "section"];

/// Puts the window in `state`; false when the model has nothing to show for it.
fn enter_state(f: &StudioWindow, model: &DeviceModel, state: &str) -> bool {
    match state {
        "busy" => {
            let control = if model.dials > 0 {
                ControlRef::Dial(1)
            } else {
                ControlRef::Key(1)
            };
            click_control(f, control);
            f.widgets.binding_ui.action_picker.set_selected(3);
            f.widgets.binding_ui.update_action_visibility();
        }
        "section" => {
            if !model.has_touch() {
                return false;
            }
            click_control(f, ControlRef::Zone(1));
        }
        "type-text" => {
            click_control(f, ControlRef::Key(1));
            f.widgets.binding_ui.action_picker.set_selected(5);
            f.widgets.binding_ui.update_action_visibility();
            f.widgets
                .binding_ui
                .feature_editor
                .select_catalog_choice(feature_editor::choice::Choice::Text);
        }
        _ => click_control(f, ControlRef::Key(1)),
    }
    wait_for_frame(&f.window);
    true
}

/// L-sidebars, for every model the window shows (the +, the + XL and the XL among them) at the
/// default size, the default width on a 640px-high screen, the smallest window the app allows
/// and a full HD screen: neither side panel is cut, and the preview shows whole between them.
/// Every model fits that short screen, and the smallest window is never wider than the default.
#[test]
fn both_side_panels_show_whole_at_every_window_size_for_every_model() {
    run_gtk_test(|| {
        let mut problems = Vec::new();
        for model in DeviceModel::connectable() {
            for size in SIZES {
                let Some(f) = studio_window(model, size) else {
                    return;
                };
                let name = size_name(&f, size);
                if size == Some((DEFAULT_WIDTH, 640)) {
                    assert_eq!(
                        name,
                        format!("{DEFAULT_WIDTH}x640"),
                        "{}: the window minimum must fit a short screen",
                        model.id
                    );
                }
                for state in STATES {
                    if !enter_state(&f, model, state) {
                        continue;
                    }
                    for problem in sidebar_clipping(&f).into_iter().chain(preview_problems(&f)) {
                        problems.push(format!("{} {name} {state}: {problem}", model.id));
                    }
                }
            }
        }
        assert!(problems.is_empty(), "{problems:#?}");
    });
}

/// The sidebar and the canvas leave a right panel of 340 px inside a 935 px window, for every
/// model and with each row of canvas tools showing (L-sidebars).
#[test]
fn the_sidebar_and_canvas_leave_room_for_the_right_panel_for_every_model() {
    run_gtk_test(|| {
        let mut widest = 0;
        for model in DeviceModel::connectable() {
            let Some(f) = studio_window(model, None) else {
                return;
            };
            for state in STATES {
                if !enter_state(&f, model, state) {
                    continue;
                }
                let content = content(&f);
                let side = class_in(&content, "configuration-grid")
                    .first_child()
                    .unwrap()
                    .measure(Orientation::Horizontal, -1)
                    .0
                    + class_in(&content, "studio-canvas")
                        .measure(Orientation::Horizontal, -1)
                        .0;
                assert!(side <= 935 - 340, "{} {state}: {side}px", model.id);
                widest = widest.max(side);
            }
        }
        eprintln!("GTK widest sidebar and canvas minimum: {widest}px");
    });
}

/// Every action form, each More actions choice included, fits the inspector at the smallest
/// window: the inspector neither scrolls sideways nor widens for a form.
#[test]
fn every_action_form_fits_the_inspector_at_the_smallest_window() {
    run_gtk_test(|| {
        let Some(f) = studio_window(&PLUS, None) else {
            return;
        };
        let content = content(&f);
        let inspector = class_in(&content, "editor-card");
        let ui = &f.widgets.binding_ui;
        let mut problems = Vec::new();
        // A dial shows the Event and Action selectors and More actions' category and action.
        for control in [ControlRef::Key(1), ControlRef::Dial(1)] {
            click_control(&f, control);
            wait_for_frame(&f.window);
            let width = inspector.width();
            let mut check = |what: String| {
                wait_for_frame(&f.window);
                for problem in clipping(&f, &inspector, "Inspector") {
                    problems.push(format!("{control:?} {what}: {problem}"));
                }
                if inspector.width() != width {
                    problems.push(format!(
                        "{control:?} {what}: the inspector widens from {width} to {}",
                        inspector.width()
                    ));
                }
            };
            for action in 0..8 {
                ui.action_picker.set_selected(action);
                ui.update_action_visibility();
                check(format!("action {action}"));
            }
            ui.action_picker.set_selected(5);
            ui.update_action_visibility();
            for choice in feature_editor::choice::Choice::ALL {
                ui.feature_editor.select_catalog_choice(choice);
                check(choice.label().to_owned());
            }
        }
        assert!(problems.is_empty(), "{problems:#?}");
    });
}

/// Each tab of the Action library (Actions, Dials, Binding) fits the library at the smallest
/// window of every model.
#[test]
fn every_library_tab_fits_the_library_at_the_smallest_window() {
    run_gtk_test(|| {
        let mut problems = Vec::new();
        for model in MODELS {
            let Some(f) = studio_window(model, None) else {
                return;
            };
            let content = content(&f);
            let library = class_in(&content, "settings-sidebar");
            let tabs = descendants_of::<gtk::Stack>(&library)
                .into_iter()
                .next()
                .expect("the library tabs");
            let mut page = tabs.first_child();
            while let Some(current) = page {
                page = current.next_sibling();
                if !tabs.page(&current).is_visible() {
                    continue;
                }
                tabs.set_visible_child(&current);
                wait_for_frame(&f.window);
                let title = tabs.page(&current).title().unwrap_or_default();
                for problem in clipping(&f, &library, "Action library") {
                    problems.push(format!("{} {title}: {problem}", model.id));
                }
            }
        }
        assert!(problems.is_empty(), "{problems:#?}");
    });
}

/// A multi action whose steps have long summaries, as a busy list shows them.
fn long_steps() -> Vec<sdeck_plus::features::MultiStep> {
    use sdeck_plus::features::MultiStep;
    vec![
        MultiStep::Action(Action::Command(
            "notify-send 'The weekly meeting starts in five minutes, everyone'".into(),
        )),
        MultiStep::Wait { milliseconds: 1500 },
        MultiStep::Action(Action::Emit(
            "a-rather-long-named-event-for-the-studio-lights".into(),
        )),
        MultiStep::Action(Action::Shortcut {
            modifiers: vec!["CTRL".into(), "SHIFT".into(), "ALT".into()],
            key: "F12".into(),
        }),
        MultiStep::Wait {
            milliseconds: 60_000,
        },
        MultiStep::Action(Action::Launch {
            executable: "/usr/bin/a-desktop-application-with-a-long-name".into(),
            args: vec!["--open".into(), "a-document-with-a-long-name.txt".into()],
        }),
    ]
}

/// Installs, under the window's scratch root, a plugin with the longest names, a long
/// description and every kind of setting, so its form and its library rows are as wide as a
/// plugin's get, and returns the binding of its action. Nothing ever runs it.
fn load_long_plugin(f: &StudioWindow) -> sdeck_plus::plugins::PluginBinding {
    use std::os::unix::fs::PermissionsExt;
    let root = f.root.join("plugins");
    let dir = root.join("chatter");
    std::fs::create_dir_all(&dir).unwrap();
    let name = "A plugin whose rather long and descriptive name fills sixty-four";
    let action = "Send one message to every channel of the shared workspace now";
    let description = "Sends the message below to every channel of the workspace, \
        waits for each server to answer and reports the channels that refused it, \
        which can take a while on a slow connection.";
    std::fs::write(
        dir.join("manifest.json"),
        format!(
            r#"{{"id":"chatter","version":"1.0.0","protocol_version":1,"name":"{name}",
            "executable":"run","actions":[{{"id":"broadcast","name":"{action}",
            "description":"{description}","controls":["key","dial_press","touch"],
            "settings":[
              {{"type":"text","id":"channel","label":"The channel to send the message to first","required":true,"max_length":256}},
              {{"type":"integer","id":"level","label":"How loud the notification sounds","min":-1000000,"max":1000000,"default":10}},
              {{"type":"boolean","id":"loud","label":"Also notify the people who muted the channel"}}]}}]}}"#
        ),
    )
    .unwrap();
    std::fs::write(dir.join("run"), "#!/bin/sh\nexit 1\n").unwrap();
    std::fs::set_permissions(dir.join("run"), std::fs::Permissions::from_mode(0o755)).unwrap();
    f.widgets.binding_ui.plugins.load(root);
    sdeck_plus::plugins::PluginBinding::new(
        "chatter",
        "broadcast",
        serde_json::json!({
            "channel": "a-channel-with-a-long-name-for-the-whole-team",
            "level": 1000000,
            "loud": true
        })
        .as_object()
        .cloned()
        .unwrap(),
    )
}

/// The controls of `model` the inspector edits, as the preview shows them.
fn inspector_controls(f: &StudioWindow) -> Vec<ControlRef> {
    [
        ControlRef::Key(1),
        ControlRef::Dial(1),
        ControlRef::Strip,
        ControlRef::Zone(1),
        ControlRef::TouchButton(1),
        ControlRef::Window,
        ControlRef::Background,
    ]
    .into_iter()
    .filter(|control| f.widgets.preview.control(*control).is_some())
    .collect()
}

/// Visits every selection the inspector shows and every content of the Action library, and
/// calls `visit` with its name once it is laid out: the selection at rest; each control with
/// each action and each More actions choice; a multi action with long steps, pressed and held;
/// each library tab, the Binding tab's live information and catalog searches; then, with a
/// plugin of the longest names installed, its rows in the library, its action on each control
/// that offers it and an action whose plugin is missing.
pub(super) fn visit_selections(f: &StudioWindow, mut visit: impl FnMut(&str)) {
    use feature_editor::choice::Choice;
    let ui = &f.widgets.binding_ui;
    let mut laid_out = |what: &str| {
        wait_for_frame(&f.window);
        visit(what);
    };
    laid_out("at rest");
    for control in inspector_controls(f) {
        click_control(f, control);
        laid_out(&format!("{control:?}"));
        if matches!(control, ControlRef::Window | ControlRef::Background) {
            continue;
        }
        for action in 0..8 {
            ui.action_picker.set_selected(action);
            ui.update_action_visibility();
            laid_out(&format!("{control:?} action {action}"));
        }
        ui.action_picker.set_selected(5);
        ui.update_action_visibility();
        for choice in Choice::ALL {
            ui.feature_editor.select_catalog_choice(choice);
            laid_out(&format!("{control:?} {}", choice.label()));
        }
    }
    click_control(f, ControlRef::Key(1));
    ui.action_picker.set_selected(5);
    ui.update_action_visibility();
    ui.feature_editor.select_catalog_choice(Choice::Multi);
    ui.feature_editor
        .steps()
        .expect("the inspector owns a step list")
        .populate(&long_steps());
    laid_out("Key(1) Multi with 6 long steps");
    ui.hold_toggle.set_active(true);
    ui.populate_action(&Action::Feature(
        sdeck_plus::features::FeatureAction::Multi {
            steps: long_steps(),
        },
    ));
    laid_out("Key(1) hold, Multi with 6 long steps");
    ui.hold_toggle.set_active(false);
    let content = content(f);
    let library = class_in(&content, "settings-sidebar");
    let tabs = descendants_of::<gtk::Stack>(&library)
        .into_iter()
        .next()
        .expect("the library tabs");
    for name in ["dials", "binding", "actions"] {
        if tabs
            .child_by_name(name)
            .is_some_and(|page| tabs.page(&page).is_visible())
        {
            tabs.set_visible_child_name(name);
            laid_out(&format!("library tab {name}"));
        }
    }
    tabs.set_visible_child_name("binding");
    ui.info_toggle.set_active(true);
    laid_out("library tab binding with live information");
    ui.info_toggle.set_active(false);
    tabs.set_visible_child_name("actions");
    let search = descendants_of::<gtk::SearchEntry>(&library)
        .into_iter()
        .next()
        .expect("the catalog search");
    let mut searched = |text: &str| {
        super::action_catalog_tests::set_search_text(&search, text);
        laid_out(&format!("library search {text:?}"));
    };
    for text in ["obs", "no action is called like this", ""] {
        searched(text);
    }
    let binding = load_long_plugin(f);
    // The plugin's action name holds "workspace": the search shows its section alone.
    for text in ["workspace", ""] {
        searched(text);
    }
    for control in [ControlRef::Key(1), ControlRef::Dial(1), ControlRef::Zone(1)] {
        if f.widgets.preview.control(control).is_none() {
            continue;
        }
        click_control(f, control);
        ui.populate_action(&Action::Feature(
            sdeck_plus::features::FeatureAction::Plugin(binding.clone()),
        ));
        laid_out(&format!("{control:?} plugin action"));
    }
    click_control(f, ControlRef::Key(1));
    ui.populate_action(&Action::Feature(
        sdeck_plus::features::FeatureAction::Plugin(sdeck_plus::plugins::PluginBinding::new(
            "a-plugin-that-is-not-installed-with-a-long-identifier",
            "an-action-of-that-plugin-with-a-long-identifier",
            Default::default(),
        )),
    ));
    laid_out("Key(1) missing plugin action");
    for name in ["binding", "actions"] {
        tabs.set_visible_child_name(name);
        laid_out(&format!("library tab {name} with a plugin"));
    }
}

/// L-inspector-width, for every model at the default size, the smallest window the app allows
/// and a full HD screen: the Inspector keeps one width whatever is selected (each control,
/// action, More actions choice, a multi action with long steps, plugin actions), and the Action
/// library one width whatever tab and content it shows; neither panel is cut meanwhile.
#[test]
fn both_side_panels_keep_one_width_whatever_is_selected() {
    run_gtk_test(|| {
        let mut problems = Vec::new();
        for model in DeviceModel::connectable() {
            for size in [
                Some((DEFAULT_WIDTH, DEFAULT_HEIGHT)),
                None,
                Some((1920, 1080)),
            ] {
                let Some(f) = studio_window(model, size) else {
                    return;
                };
                let name = size_name(&f, size);
                let content = content(&f);
                let panels = [
                    ("Inspector", class_in(&content, "editor-card")),
                    ("Action library", class_in(&content, "settings-sidebar")),
                ];
                // Each panel's widths and the selections that gave them.
                let mut widths: [Vec<(i32, Vec<String>)>; 2] = Default::default();
                visit_selections(&f, |what| {
                    for ((panel_name, panel), seen) in panels.iter().zip(widths.iter_mut()) {
                        let width = panel.width();
                        match seen.iter_mut().find(|(known, _)| *known == width) {
                            Some((_, states)) => states.push(what.to_owned()),
                            None => seen.push((width, vec![what.to_owned()])),
                        }
                        for problem in clipping(&f, panel, panel_name) {
                            problems.push(format!("{} {name} {what}: {problem}", model.id));
                        }
                    }
                });
                for ((panel_name, _), seen) in panels.iter().zip(widths) {
                    if seen.len() > 1 {
                        let report: Vec<String> = seen
                            .iter()
                            .map(|(width, states)| {
                                let shown: Vec<&str> =
                                    states.iter().take(6).map(String::as_str).collect();
                                format!("{width}px for {} states: {shown:?}", states.len())
                            })
                            .collect();
                        problems.push(format!(
                            "{} {name}: the {panel_name} changes width: {report:#?}",
                            model.id
                        ));
                    }
                }
            }
        }
        assert!(problems.is_empty(), "{problems:#?}");
    });
}

/// Opt-in captures of the Inspector width check: `STREAMDECK_STUDIO_WIDTH_QA_DIR` names the
/// folder; unset = no files written. The + and the + XL at the default size and the smallest
/// window, dark, with a common action, a multi action with long steps, a More actions form,
/// a plugin action and the Binding tab, each with the panels' widths in its name.
#[test]
fn inspector_width_captures_when_explicitly_requested() {
    run_gtk_test(|| {
        let Some(directory) = std::env::var_os("STREAMDECK_STUDIO_WIDTH_QA_DIR") else {
            return;
        };
        app_icon::register().unwrap();
        let directory = std::path::PathBuf::from(directory);
        std::fs::create_dir_all(&directory).unwrap();
        let _look = ExplicitLook::apply_with(true);
        for model in [&PLUS, &PLUS_XL] {
            for size in [Some((DEFAULT_WIDTH, DEFAULT_HEIGHT)), None] {
                let Some(f) = studio_window(model, size) else {
                    return;
                };
                let size_name = size_name(&f, size);
                let content = content(&f);
                let inspector = class_in(&content, "editor-card");
                let library = class_in(&content, "settings-sidebar");
                let wanted = [
                    "at rest",
                    "Key(1) action 3",
                    "Key(1) Type text",
                    "Key(1) Change audio output",
                    "Dial(1) action 1",
                    "Dial(1) Go to page",
                    "Zone(1) Switch scene",
                    "Key(1) Multi with 6 long steps",
                    "Key(1) plugin action",
                    "Key(1) missing plugin action",
                    "library tab binding with live information",
                    "library search \"workspace\"",
                    "library search \"\"",
                ];
                let mut index = 0;
                visit_selections(&f, |what| {
                    if !wanted.contains(&what) {
                        return;
                    }
                    index += 1;
                    let texture = rendered_texture(&f.window, &f.window);
                    let slug: String = what
                        .chars()
                        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
                        .collect();
                    let name = format!(
                        "{}-{size_name}-{index:02}-{slug}-library{}-inspector{}.png",
                        model.id,
                        library.width(),
                        inspector.width()
                    );
                    texture.save_to_png(directory.join(&name)).unwrap();
                    eprintln!("{name}");
                });
            }
        }
    });
}

/// Opt-in captures of the real window for visual review: `STREAMDECK_STUDIO_QA_DIR` names the
/// folder; unset = no files written. Every model and size, dark and light, in every state of
/// [`STATES`] and with Type text.
#[test]
fn studio_sidebar_captures_when_explicitly_requested() {
    run_gtk_test(|| {
        let Some(directory) = std::env::var_os("STREAMDECK_STUDIO_QA_DIR") else {
            return;
        };
        app_icon::register().unwrap();
        let directory = std::path::PathBuf::from(directory);
        std::fs::create_dir_all(&directory).unwrap();
        for dark in [true, false] {
            let _look = ExplicitLook::apply_with(dark);
            let theme = if dark { "dark" } else { "light" };
            for model in MODELS {
                for size in SIZES {
                    let Some(f) = studio_window(model, size) else {
                        return;
                    };
                    let size_name = size_name(&f, size);
                    for state in ["default", "busy", "section", "type-text"] {
                        if !enter_state(&f, model, state) {
                            continue;
                        }
                        // The whole window, so its background shows beside a centred shell.
                        let texture = rendered_texture(&f.window, &f.window);
                        let name = format!("{}-{size_name}-{theme}-{state}.png", model.id);
                        texture.save_to_png(directory.join(&name)).unwrap();
                        eprintln!("{name}");
                        for problem in sidebar_clipping(&f).into_iter().chain(preview_problems(&f))
                        {
                            eprintln!("  {problem}");
                        }
                    }
                }
            }
        }
    });
}
