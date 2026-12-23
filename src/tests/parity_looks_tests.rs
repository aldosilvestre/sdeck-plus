//! Capabilities of v2.1.0 proven in the guided window, row by row
//! (odd/parity-guided-workspace.md; odd/tasks/guided-workspace.md T11: S11, S2, S6): the name of
//! a key's picture (P190), each live information source chosen in step 2, stored and drawn
//! (P204-P212, P214, P215), and Enter confirming every form (P310).
//!
//! Each test runs in a copy of this test binary with its own HOME, XDG folders, D-Bus session and
//! `PATH`, where `wpctl`, `date` and `curl` are scripts of the test and OBS is a small server on
//! loopback: nothing of the person's session, files or network is read. The window, its sessions,
//! the layer worker and the information reader are the app's own.
use super::model_session_tests::{start, Harness};
use super::preview_model_tests::{descendants_of, model_fixture, ModelFixture};
use super::studio_step_panel_tests::{click_control, open_step};
use super::tree_support;
use super::*;
use feature_runtime::FeatureRuntime;
use gtk::glib::translate::IntoGlib;
use sdeck_plus::{
    device_control::DeviceAction,
    device_model::{DeviceModel, NEO, PLUS},
    features::FeatureAction,
    info::{Glyph, InfoSource, InfoValue},
    obs::{ObsConfig, ObsStatus},
    organization::Organization,
    preview_layout::ControlRef,
};
use std::{
    collections::HashMap,
    net::TcpListener,
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc,
    },
    time::Instant,
};
use tungstenite::Message;

const CHILD: &str = "SDECK_PARITY_CHILD";
const FAKES: &str = "SDECK_PARITY_FAKES";
/// Upper bound of every wait on a real signal; never a fixed sleep. The slowest sources are read
/// every five seconds.
const WAIT: Duration = Duration::from_secs(20);

/// The scratch folder of one test: the state the fake tools print, and room for files.
#[derive(Clone)]
struct Sandbox(PathBuf);

impl Sandbox {
    fn state(&self) -> PathBuf {
        self.0.join("state")
    }

    /// Replaces what a fake tool answers, in one step.
    fn set(&self, name: &str, value: &str) {
        let temporary = self.state().join(format!("{name}.new"));
        std::fs::write(&temporary, value).unwrap();
        std::fs::rename(temporary, self.state().join(name)).unwrap();
    }
}

const WPCTL: &str = r#"#!/bin/sh
state="$SDECK_PARITY_FAKES"
case "$1 $2" in
    "get-volume @DEFAULT_AUDIO_SINK@") cat "$state/sink-volume" ;;
    "get-volume @DEFAULT_AUDIO_SOURCE@") cat "$state/source-volume" ;;
    "inspect @DEFAULT_AUDIO_SINK@") printf '  * node.description = "%s"\n' "$(cat "$state/sink-name")" ;;
    "inspect @DEFAULT_AUDIO_SOURCE@") printf '  * node.description = "%s"\n' "$(cat "$state/source-name")" ;;
    *) exit 1 ;;
esac
"#;

const DATE: &str = r#"#!/bin/sh
cat "$SDECK_PARITY_FAKES/clock"
"#;

/// Lisbon is rainy, anywhere else is cloudy.
const CURL: &str = r#"#!/bin/sh
for url; do :; done
case "$url" in
    *geocoding*name=Lisbon*) printf '{"results":[{"latitude":38.7,"longitude":-9.1}]}' ;;
    *latitude=38.7*) printf '{"current":{"temperature_2m":9.0,"weather_code":61}}' ;;
    *latitude=40.4*) printf '{"current":{"temperature_2m":21.4,"weather_code":3}}' ;;
    *) exit 1 ;;
esac
"#;

/// Runs `test` in a copy of this test binary of its own, as the module says. Without a display
/// it passes at once, like every GTK test.
fn isolated(test: impl FnOnce(Sandbox) + Send + std::panic::UnwindSafe + 'static) {
    if std::env::var_os("DISPLAY").is_none() && std::env::var_os("WAYLAND_DISPLAY").is_none() {
        return;
    }
    if let Some(folder) = std::env::var_os(CHILD) {
        gtk::test_synced(move || test(Sandbox(PathBuf::from(folder))));
        return;
    }
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let folder = std::env::temp_dir().join(format!(
        "sdeck-parity-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&folder);
    for name in ["bin", "state", "home", "runtime", "tmp"] {
        std::fs::create_dir_all(folder.join(name)).unwrap();
    }
    std::fs::set_permissions(
        folder.join("runtime"),
        std::fs::Permissions::from_mode(0o700),
    )
    .unwrap();
    for (name, script) in [("wpctl", WPCTL), ("date", DATE), ("curl", CURL)] {
        let path = folder.join("bin").join(name);
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let sandbox = Sandbox(folder.clone());
    sandbox.set("sink-volume", "Volume: 0.45\n");
    sandbox.set("source-volume", "Volume: 0.70\n");
    sandbox.set("sink-name", "Desk Speakers");
    sandbox.set("source-name", "USB Microphone");
    sandbox.set("clock", "12:34\nMon 05\n");
    let path = std::env::var_os("PATH").unwrap_or_default();
    let path = std::env::join_paths(
        std::iter::once(folder.join("bin")).chain(std::env::split_paths(&path)),
    )
    .unwrap();
    let home = folder.join("home");
    let status = std::process::Command::new("dbus-run-session")
        .arg("--")
        .arg(std::env::current_exe().unwrap())
        .args([
            std::thread::current().name().unwrap(),
            "--exact",
            "--nocapture",
        ])
        .env(CHILD, &folder)
        .env(FAKES, sandbox.state())
        .env("PATH", path)
        .env("HOME", &home)
        .env("XDG_CONFIG_HOME", home.join("config"))
        .env("XDG_DATA_HOME", home.join("data"))
        .env("XDG_CACHE_HOME", home.join("cache"))
        .env("XDG_RUNTIME_DIR", folder.join("runtime"))
        .env("TMPDIR", folder.join("tmp"))
        // The file chooser is GTK's own, never a desktop portal.
        .env("GDK_DEBUG", "no-portals")
        .status()
        .expect("dbus-run-session");
    let _ = std::fs::remove_dir_all(&folder);
    assert!(status.success(), "the isolated test failed: {status}");
}

/// Runs the main loop until `done`, bounded; whether it came.
fn settles(mut done: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + WAIT;
    let context = glib::MainContext::default();
    let pulse = glib::timeout_add_local(Duration::from_millis(5), || glib::ControlFlow::Continue);
    let came = loop {
        if done() {
            break true;
        }
        if Instant::now() > deadline {
            break false;
        }
        context.iteration(true);
    };
    pulse.remove();
    came
}

fn pump(what: &str, done: impl FnMut() -> bool) {
    assert!(settles(done), "timed out: {what}");
}

/// Return pressed in the text field `field` holds, as GTK delivers it: the key controllers that
/// capture, from the window down, see it first, and only if none takes it does the field get it
/// and activate.
fn press_enter(field: &impl IsA<gtk::Widget>) {
    let field = field.as_ref();
    let text = field.clone().downcast::<gtk::Text>().unwrap_or_else(|_| {
        descendants_of::<gtk::Text>(field)
            .into_iter()
            .next()
            .expect("a text field")
    });
    assert!(text.is_mapped(), "the field is on screen");
    assert!(text.grab_focus(), "the field takes the focus");
    let mut path: Vec<gtk::Widget> = vec![text.clone().upcast()];
    while let Some(parent) = path.last().and_then(gtk::prelude::WidgetExt::parent) {
        path.push(parent);
    }
    for widget in path.iter().rev() {
        let controllers = widget.observe_controllers();
        for index in 0..controllers.n_items() {
            let Some(keys) = controllers
                .item(index)
                .and_downcast::<gtk::EventControllerKey>()
            else {
                continue;
            };
            let taken = keys.propagation_phase() == gtk::PropagationPhase::Capture
                && keys.emit_by_name::<bool>(
                    "key-pressed",
                    &[
                        &gtk::gdk::Key::Return.into_glib(),
                        &0_u32,
                        &gtk::gdk::ModifierType::empty(),
                    ],
                );
            if taken {
                return;
            }
        }
    }
    text.emit_by_name::<()>("activate", &[]);
}

// ---------------------------------------------------------------------------------------------
// P190: the name of the key's picture. P188: the chooser that gives it one.

/// A red PNG in `sandbox`.
fn red_picture(sandbox: &Sandbox) -> PathBuf {
    let path = sandbox.0.join("holiday.png");
    let image =
        gtk::gdk_pixbuf::Pixbuf::new(gtk::gdk_pixbuf::Colorspace::Rgb, false, 8, 72, 72).unwrap();
    image.fill(0xff00_00ff);
    image.savev(&path, "png", &[]).unwrap();
    path
}

/// The Picture part of step 2, on screen.
fn picture_part(f: &ModelFixture) -> GtkBox {
    let root: gtk::Widget = f.widgets.root.clone().upcast();
    let part = descendants_of::<GtkBox>(&root)
        .into_iter()
        .find(|part| part.has_css_class("key-picture"))
        .expect("step 2 has a Picture part");
    assert!(part.is_mapped(), "the Picture part is on screen");
    part
}

fn picture_button(f: &ModelFixture, caption: &str) -> Button {
    descendants_of::<Button>(picture_part(f).upcast_ref())
        .into_iter()
        .find(|button| button_caption(button).as_deref() == Some(caption))
        .unwrap_or_else(|| panic!("no button {caption}"))
}

/// The file name of the picture stored for `key`.
fn stored_picture(f: &ModelFixture, key: u8) -> Option<String> {
    f.artwork
        .store
        .borrow()
        .as_ref()
        .unwrap()
        .assigned_path_in_layer("Base", ArtworkTarget::Keypad(key))
        .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
}

#[test]
fn p190_step_two_names_the_keys_picture_or_says_it_has_none() {
    isolated(|sandbox| {
        let Some(f) = model_fixture("parity-picture-name", &PLUS, |_, _| {}) else {
            return;
        };
        let select = |key: u8| {
            click_control(&f, ControlRef::Key(key));
            open_step(&f, "How it looks");
        };
        let status = || {
            let label = descendants_of::<Label>(picture_part(&f).upcast_ref())
                .into_iter()
                .find(|label| label.text() == "No image" || label.text().starts_with("Image: "))
                .expect("what picture the key has");
            assert!(label.is_mapped(), "the name is on screen");
            assert_eq!(label.tooltip_text().as_deref(), Some(label.text().as_str()));
            label.text().to_string()
        };
        select(1);
        assert_eq!(status(), "No image");
        assert!(!picture_button(&f, "Clear image").is_sensitive());

        // What the file chooser does with the file it is answered with.
        let owner = f.artwork.capture_owner();
        f.artwork.import(&owner, &red_picture(&sandbox)).unwrap();
        let stored = stored_picture(&f, 1).expect("the key has a picture");
        let named = format!("Image: {stored}");
        pump("step 2 to name it", || status() == named);
        assert!(named.ends_with(".png"), "{named}");
        assert!(picture_button(&f, "Clear image").is_sensitive());

        // The name follows the key, and goes with the picture.
        select(2);
        assert_eq!(status(), "No image");
        select(1);
        assert_eq!(status(), named);
        picture_button(&f, "Clear image").emit_clicked();
        pump("the picture to be cleared", || status() == "No image");
        assert_eq!(stored_picture(&f, 1), None);
    });
}

/// Without a file chooser portal the chooser is GTK's own dialog, which lives only while the app
/// holds it.
#[test]
fn p188_the_image_button_opens_a_chooser_that_gives_the_key_its_picture() {
    isolated(|sandbox| {
        let Some(f) = model_fixture("parity-picture-chooser", &PLUS, |_, _| {}) else {
            return;
        };
        let picture = red_picture(&sandbox);
        click_control(&f, ControlRef::Key(1));
        open_step(&f, "How it looks");
        picture_button(&f, "Image\u{2026}").emit_clicked();
        let chooser = || {
            gtk::Window::list_toplevels()
                .into_iter()
                .filter_map(|window| window.downcast::<gtk::FileChooserDialog>().ok())
                .find(|dialog| dialog.is_visible())
        };
        // `choose_artwork_image` (src/main.rs) keeps no reference to its FileChooserNative,
        // and GTK keeps none either: the dialog is gone as soon as it is shown.
        pump(
            "the chooser the Image button opens (choose_artwork_image keeps no reference to \
             its FileChooserNative, so GTK destroys the dialog at once)",
            || chooser().is_some(),
        );
        let dialog = chooser().unwrap();
        dialog
            .set_file(&gtk::gio::File::for_path(&picture))
            .unwrap();
        pump("the picture to be selected", || {
            dialog.file().and_then(|file| file.path()).as_deref() == Some(picture.as_path())
        });
        dialog.response(gtk::ResponseType::Accept);
        pump("the picture to be assigned", || {
            stored_picture(&f, 1).is_some()
        });
    });
}

// ---------------------------------------------------------------------------------------------
// P204-P212, P214, P215: each live information source.

/// A control that shows live information.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Place {
    Key,
    Dial,
    Section,
    Window,
}

impl Place {
    fn control(self) -> ControlRef {
        match self {
            Self::Key => ControlRef::Key(2),
            Self::Dial => ControlRef::Dial(1),
            Self::Section => ControlRef::Zone(3),
            Self::Window => ControlRef::Window,
        }
    }

    /// Where the device draws it.
    fn target(self) -> ArtworkTarget {
        match self {
            Self::Key => ArtworkTarget::Keypad(2),
            Self::Dial => ArtworkTarget::EncoderZone(1),
            Self::Section => ArtworkTarget::EncoderZone(3),
            Self::Window => ArtworkTarget::TouchStripBackground,
        }
    }

    fn stored(self, layers: &LayerStore) -> Option<InfoSource> {
        match self {
            Self::Key => layers.info_source("Base", &Trigger::KeyPress(2)),
            Self::Dial => layers.zone_info_source("Base", 1),
            Self::Section => layers.zone_info_source("Base", 3),
            Self::Window => layers.info_source("Base", &Trigger::Window),
        }
    }
}

fn inspect(name: &str) -> String {
    format!("node.description = \"{name}\"")
}

/// Whether `value` is what the fakes (or this machine) make `source` read, before the reading
/// changes (`false`) and after (`true`).
fn reads(source: InfoSource, changed: bool, value: &InfoValue) -> bool {
    let wanted = match source {
        InfoSource::Volume => source.parse(if changed {
            "Volume: 0.80 [MUTED]"
        } else {
            "Volume: 0.45"
        }),
        InfoSource::InputVolume => source.parse(if changed {
            "Volume: 0.20 [MUTED]"
        } else {
            "Volume: 0.70"
        }),
        InfoSource::AudioDevice => source.parse(&inspect(if changed {
            "Studio Headphones"
        } else {
            "Desk Speakers"
        })),
        InfoSource::InputDevice => source.parse(&inspect(if changed {
            "Webcam Mic"
        } else {
            "USB Microphone"
        })),
        InfoSource::Brightness => Some(if changed {
            InfoValue::gauge(Glyph::Sun, 40, "40%".into())
        } else {
            InfoValue::gauge(Glyph::Sun, 100, "100%".into())
        }),
        InfoSource::Clock => Some(InfoValue {
            detail: "Mon 05".into(),
            ..InfoValue::text(Glyph::None, if changed { "12:35" } else { "12:34" })
        }),
        InfoSource::Weather => sdeck_plus::info::parse_weather(if changed {
            r#"{"current":{"temperature_2m":9.0,"weather_code":61}}"#
        } else {
            r#"{"current":{"temperature_2m":21.4,"weather_code":3}}"#
        }),
        InfoSource::Obs => Some(sdeck_plus::info::format_obs(&ObsStatus {
            scenes: vec!["Studio".into()],
            current_scene: "Studio".into(),
            recording: changed,
            streaming: false,
        })),
        // These are this machine's own readings.
        InfoSource::Cpu | InfoSource::Memory => {
            return value.glyph == source.glyph()
                && value.level.is_some()
                && value.headline.ends_with('%');
        }
        InfoSource::Temperature => {
            return value.glyph == source.glyph()
                && (value.headline.ends_with("\u{b0}C") || value.headline == "--");
        }
        InfoSource::NowPlaying => None,
    };
    wanted.as_ref() == Some(value)
}

/// An OBS with one scene that records while `recording` says so; its WebSocket address.
fn fake_obs(recording: Arc<AtomicBool>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("ws://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming().map_while(Result::ok) {
            let recording = recording.clone();
            std::thread::spawn(move || {
                let Ok(mut socket) = tungstenite::accept(stream) else {
                    return;
                };
                let mut reply = serde_json::json!({"op": 0, "d": {"rpcVersion": 1}});
                loop {
                    if socket.send(Message::text(reply.to_string())).is_err() {
                        return;
                    }
                    let frame: serde_json::Value = loop {
                        match socket.read() {
                            Ok(Message::Text(text)) => {
                                break serde_json::from_str(&text).unwrap_or_default();
                            }
                            Ok(_) => {}
                            Err(_) => return,
                        }
                    };
                    reply = if frame["op"] == 1 {
                        serde_json::json!({"op": 2, "d": {"negotiatedRpcVersion": 1}})
                    } else {
                        let request = &frame["d"];
                        let data = match request["requestType"].as_str() {
                            Some("GetSceneList") => serde_json::json!({
                                "currentProgramSceneName": "Studio",
                                "scenes": [{"sceneName": "Studio"}]}),
                            Some("GetRecordStatus") => serde_json::json!({
                                "outputActive": recording.load(Ordering::Acquire)}),
                            _ => serde_json::json!({"outputActive": false}),
                        };
                        serde_json::json!({"op": 7, "d": {
                            "requestType": request["requestType"],
                            "requestId": request["requestId"],
                            "requestStatus": {"result": true, "code": 100},
                            "responseData": data}})
                    };
                }
            });
        }
    });
    endpoint
}

/// The app's window over scratch roots with `model` connected: its key 8 sets the brightness,
/// and OBS is the fake at `obs`.
struct Screen {
    harness: Harness,
    model: &'static DeviceModel,
    /// The last picture command sent towards the device for each target.
    drawn: HashMap<ArtworkTarget, ArtworkCommand>,
}

impl Screen {
    fn open(model: &'static DeviceModel, obs: &str) -> Self {
        let harness = start("parity-info", |roots| {
            let root = roots.root_for(model);
            ObsConfig {
                endpoint: obs.into(),
                password: String::new(),
            }
            .save_at(&root)
            .unwrap();
            let mut layers = LayerStore::open_at_model(&root, model).unwrap();
            layers
                .bind(
                    "Base",
                    Trigger::KeyPress(8),
                    Action::Feature(FeatureAction::Device(DeviceAction::Brightness(40))),
                )
                .unwrap();
            layers.persist().unwrap();
        })
        .expect("a display");
        harness.show_model(model);
        let screen = Self {
            harness,
            model,
            drawn: HashMap::new(),
        };
        wait_for_frame(&screen.harness.window);
        screen
    }

    fn runtime(&self) -> FeatureRuntime {
        self.harness.session.runtime()
    }

    fn everything(&self) -> Vec<gtk::Widget> {
        descendants_of::<gtk::Widget>(self.harness.window.upcast_ref())
    }

    /// Clicks `control` on the deck and opens step 2.
    fn select(&self, control: ControlRef) {
        self.runtime()
            .preview()
            .expect("the deck preview")
            .control(control)
            .unwrap_or_else(|| panic!("{control:?} is on the deck"))
            .downcast::<Button>()
            .unwrap()
            .emit_clicked();
        let mapped = |class: &str| {
            self.everything()
                .into_iter()
                .filter(|widget| widget.has_css_class(class) && widget.is_mapped())
                .collect::<Vec<_>>()
        };
        let looks = mapped("step")
            .into_iter()
            .find(|step| {
                descendants_of::<Label>(step)
                    .iter()
                    .any(|label| label.text() == "How it looks")
            })
            .expect("step 2");
        if !looks.has_css_class("step-open") {
            mapped("step-header")
                .into_iter()
                .find(|header| {
                    descendants_of::<Label>(header)
                        .iter()
                        .any(|label| label.text() == "How it looks")
                })
                .and_downcast::<Button>()
                .expect("step 2's header")
                .emit_clicked();
        }
    }

    /// Chooses `source` in step 2 of `place` as a person does, and checks what it shows.
    fn choose(&self, place: Place, source: InfoSource) {
        self.select(place.control());
        let runtime = self.runtime();
        let ui = runtime.binding_ui();
        if !ui.info_toggle.is_active() {
            assert!(ui.info_toggle.is_mapped(), "{place:?} offers information");
            assert!(ui.info_toggle.activate());
            assert!(ui.info_toggle.is_active());
        }
        assert!(ui.info_source.is_mapped(), "the list of information");
        // The row of the drop-down's own list, chosen as a click chooses it.
        let list = descendants_of::<gtk::ListView>(ui.info_source.upcast_ref())
            .into_iter()
            .next()
            .expect("the drop-down's list");
        let choices = list
            .model()
            .and_downcast::<gtk::SelectionModel>()
            .expect("the list's selection");
        let position = (0..choices.n_items())
            .find(|index| {
                choices
                    .item(*index)
                    .and_downcast::<gtk::StringObject>()
                    .is_some_and(|item| item.string() == source.label())
            })
            .unwrap_or_else(|| panic!("{} is offered", source.label()));
        choices.select_item(position, true);
        list.emit_by_name::<()>("activate", &[&position]);
        assert_eq!(ui.info_source.selected(), position);
        if source == InfoSource::Weather && ui.info_location.text().is_empty() {
            assert!(ui.info_location.is_mapped(), "weather asks for a location");
            ui.info_location.set_text("40.4,-3.7");
            press_enter(&ui.info_location);
        }
        self.assert_shows(source);
    }

    /// Step 2 shows `source` as the choice, with its own settings and no other's.
    fn assert_shows(&self, source: InfoSource) {
        let runtime = self.runtime();
        let ui = runtime.binding_ui();
        assert!(ui.info_toggle.is_active());
        assert_eq!(ui.info_kind.selected(), 0, "built-in information");
        assert_eq!(
            ui.info_source
                .selected_item()
                .and_downcast::<gtk::StringObject>()
                .map(|item| item.string().to_string()),
            Some(source.label().to_owned())
        );
        assert_eq!(
            ui.info_location.is_mapped(),
            source == InfoSource::Weather,
            "only weather has a location"
        );
        assert!(!ui.info_plugin_editor.is_visible());
        assert!(!ui.info_obs.row().is_visible());
    }

    /// What `place` holds in the files on disk, read from a copy so no save is disturbed;
    /// `None` when they cannot be read at this moment.
    fn stored(&self, place: Place) -> Option<Option<InfoSource>> {
        let root = self.harness.root(self.model);
        let copy = std::env::temp_dir().join("stored-info");
        let _ = std::fs::remove_dir_all(&copy);
        std::fs::create_dir_all(&copy).unwrap();
        for entry in std::fs::read_dir(&root).ok()?.filter_map(Result::ok) {
            if entry.path().is_file() {
                // A temporary file of a save can go before it is copied.
                let _ = std::fs::copy(entry.path(), copy.join(entry.file_name()));
            }
        }
        let mut layers = LayerStore::open_at_model(&copy, self.model).ok()?;
        // Touch pages belong to profiles, which the organization names.
        let organization = Organization::open_at(&copy, &layers).ok()?;
        layers.sync_touchscreen_profiles(&organization).ok()?;
        Some(place.stored(&layers))
    }

    fn collect(&mut self) {
        let mut pending: Vec<ArtworkCommand> = self.harness.artwork.try_iter().collect();
        pending.reverse();
        while let Some(command) = pending.pop() {
            let target = match &command {
                ArtworkCommand::Replace(all) => {
                    pending.extend(all.iter().rev().cloned());
                    continue;
                }
                ArtworkCommand::Assign { target, .. }
                | ArtworkCommand::Clear { target }
                | ArtworkCommand::ComposeIcon { target, .. }
                | ArtworkCommand::ComposeInfo { target, .. } => *target,
                ArtworkCommand::ComposeButton { key, .. } => ArtworkTarget::Keypad(*key),
                ArtworkCommand::ComposeTouchscreenZone { zone, .. } => {
                    ArtworkTarget::EncoderZone(*zone)
                }
                ArtworkCommand::Merged { .. } => continue,
            };
            // A new picture of the whole strip covers its sections.
            if target == ArtworkTarget::TouchStripBackground && self.model.has_touch() {
                for zone in self.model.zone_numbers() {
                    self.drawn
                        .insert(ArtworkTarget::EncoderZone(zone), command.clone());
                }
            }
            self.drawn.insert(target, command);
        }
    }

    /// The live reading last sent to the device for `place`, if that is what it last got.
    fn reading(&self, place: Place) -> Option<&InfoValue> {
        match self.drawn.get(&place.target())? {
            ArtworkCommand::ComposeInfo { value, .. } => Some(value),
            ArtworkCommand::ComposeTouchscreenZone { value, .. } => value.as_ref(),
            _ => None,
        }
    }

    /// Whether the deck preview shows a live picture on `place`.
    fn previewed(&self, place: Place) -> bool {
        self.runtime()
            .artwork_ui()
            .pictures
            .borrow()
            .iter()
            .any(|(target, picture)| {
                *target == place.target() && picture.is_mapped() && picture.paintable().is_some()
            })
    }

    /// Waits until `place` is stored with `source` and draws its reading on the device and on
    /// the deck.
    fn await_drawn(&mut self, place: Place, source: InfoSource, changed: bool) {
        pump(&format!("{source:?} stored on {place:?}"), || {
            self.stored(place) == Some(Some(source))
        });
        let drawn = settles(|| {
            self.collect();
            self.reading(place)
                .is_some_and(|value| reads(source, changed, value))
        });
        assert!(
            drawn,
            "{source:?} on {place:?} is drawn as {:?}",
            self.reading(place)
        );
        assert!(self.previewed(place), "the deck shows {place:?}");
    }

    /// Makes the reading of `source` change, as its owner would.
    fn change_reading(&self, sandbox: &Sandbox, recording: &AtomicBool, source: InfoSource) {
        match source {
            InfoSource::Volume => sandbox.set("sink-volume", "Volume: 0.80 [MUTED]\n"),
            InfoSource::InputVolume => sandbox.set("source-volume", "Volume: 0.20 [MUTED]\n"),
            InfoSource::AudioDevice => sandbox.set("sink-name", "Studio Headphones"),
            InfoSource::InputDevice => sandbox.set("source-name", "Webcam Mic"),
            InfoSource::Clock => sandbox.set("clock", "12:35\nMon 05\n"),
            InfoSource::Obs => recording.store(true, Ordering::Release),
            InfoSource::Brightness => {
                // Key 8 sets the deck's brightness; step 1's Test action runs it.
                self.select(ControlRef::Key(8));
                self.everything()
                    .into_iter()
                    .filter_map(|widget| widget.downcast::<Button>().ok())
                    .find(|button| {
                        button.is_mapped()
                            && button_caption(button).as_deref() == Some("Test action")
                    })
                    .expect("Test action")
                    .emit_clicked();
            }
            InfoSource::Weather
            | InfoSource::Cpu
            | InfoSource::Memory
            | InfoSource::Temperature
            | InfoSource::NowPlaying => {}
        }
    }
}

/// `source` chosen, stored, drawn, updated, changed to another and removed on every control of
/// `places` of `model`.
fn live_source(
    sandbox: &Sandbox,
    model: &'static DeviceModel,
    places: &[Place],
    source: InfoSource,
) {
    for (name, value) in [
        ("sink-volume", "Volume: 0.45\n"),
        ("source-volume", "Volume: 0.70\n"),
        ("sink-name", "Desk Speakers"),
        ("source-name", "USB Microphone"),
        ("clock", "12:34\nMon 05\n"),
    ] {
        sandbox.set(name, value);
    }
    let recording = Arc::new(AtomicBool::new(false));
    let mut screen = Screen::open(model, &fake_obs(recording.clone()));
    for &place in places {
        screen.choose(place, source);
        screen.await_drawn(place, source, false);
    }

    // A new reading reaches every control that shows it.
    let changes = !matches!(
        source,
        InfoSource::Weather | InfoSource::Cpu | InfoSource::Memory | InfoSource::Temperature
    );
    if changes {
        screen.change_reading(sandbox, &recording, source);
        for &place in places {
            screen.await_drawn(place, source, true);
        }
    }

    let other = if source == InfoSource::Clock {
        InfoSource::Volume
    } else {
        InfoSource::Clock
    };
    for &place in places {
        // Coming back to the control shows what it holds.
        screen.select(place.control());
        screen.assert_shows(source);
        screen.choose(place, other);
        screen.await_drawn(place, other, false);
    }
    if source == InfoSource::Weather {
        // Another location, once no control shows the weather: the next one reads it.
        let first = places[0];
        screen.choose(first, source);
        screen.await_drawn(first, source, false);
        let runtime = screen.runtime();
        let location = runtime.binding_ui().info_location.clone();
        location.set_text("Lisbon");
        press_enter(&location);
        let root = screen.harness.root(model);
        pump("the location to be stored", || {
            sdeck_plus::info::load_location(&root).as_deref() == Some("Lisbon")
        });
        screen.choose(first, other);
        screen.await_drawn(first, other, false);
        screen.choose(first, source);
        screen.await_drawn(first, source, true);
    }

    // Switched off, the control holds no information and shows no live picture.
    for &place in places {
        screen.select(place.control());
        let runtime = screen.runtime();
        let toggle = runtime.binding_ui().info_toggle.clone();
        assert!(toggle.is_active() && toggle.activate());
        assert!(!toggle.is_active());
        assert!(!runtime.binding_ui().info_source.is_mapped());
        pump(&format!("{place:?} to hold nothing"), || {
            screen.collect();
            screen.stored(place) == Some(None)
                && screen.reading(place).is_none()
                && !screen.previewed(place)
        });
    }
}

/// `source` on a key, a dial and a touch section of the Stream Deck +, then on the Neo's window.
fn live_information(source: InfoSource) {
    isolated(move |sandbox| {
        live_source(
            &sandbox,
            &PLUS,
            &[Place::Key, Place::Dial, Place::Section],
            source,
        );
        live_source(&sandbox, &NEO, &[Place::Window], source);
    });
}

#[test]
fn p204_volume_and_mute_is_chosen_stored_drawn_changed_and_removed() {
    live_information(InfoSource::Volume);
}

#[test]
fn p205_audio_output_device_is_chosen_stored_drawn_changed_and_removed() {
    live_information(InfoSource::AudioDevice);
}

#[test]
fn p206_stream_deck_brightness_is_chosen_stored_drawn_changed_and_removed() {
    live_information(InfoSource::Brightness);
}

#[test]
fn p207_time_and_date_is_chosen_stored_drawn_changed_and_removed() {
    live_information(InfoSource::Clock);
}

#[test]
fn p208_weather_and_its_location_are_chosen_stored_drawn_changed_and_removed() {
    live_information(InfoSource::Weather);
}

#[test]
fn p209_cpu_usage_is_chosen_stored_drawn_changed_and_removed() {
    live_information(InfoSource::Cpu);
}

#[test]
fn p210_memory_usage_is_chosen_stored_drawn_changed_and_removed() {
    live_information(InfoSource::Memory);
}

#[test]
fn p211_system_temperature_is_chosen_stored_drawn_changed_and_removed() {
    live_information(InfoSource::Temperature);
}

#[test]
fn p212_obs_status_is_chosen_stored_drawn_changed_and_removed() {
    live_information(InfoSource::Obs);
}

#[test]
fn p214_microphone_volume_and_mute_is_chosen_stored_drawn_changed_and_removed() {
    live_information(InfoSource::InputVolume);
}

#[test]
fn p215_audio_input_device_is_chosen_stored_drawn_changed_and_removed() {
    live_information(InfoSource::InputDevice);
}

// ---------------------------------------------------------------------------------------------
// P310: Enter confirms every form. (The OBS form's Enter has its own tests in
// `studio_footer_popovers_tests`.)

#[test]
fn p310_enter_confirms_the_new_profile_page_folder_and_rename_forms() {
    isolated(|_| {
        let harness = start("parity-names", |_| {}).expect("a display");
        harness.show_model(&PLUS);
        wait_for_frame(&harness.window);
        let runtime = harness.session.runtime();
        let names = || tree_support::row_names(&runtime);
        let filled = |popover: &gtk::Popover, texts: &[&str]| {
            pump("the form to open", || popover.is_mapped());
            let entries = tree_support::entries(popover);
            for (entry, text) in entries.iter().zip(texts) {
                entry.set_text(text);
            }
            entries
        };
        let submitted = |popover: &gtk::Popover, what: &str| {
            pump(what, || !popover.is_visible());
        };

        // A new profile: Enter in its name.
        tree_support::run_new(&runtime, "New profile\u{2026}");
        let popover = runtime.new_profile_form().popover().clone();
        let entries = filled(&popover, &[""]);
        press_enter(&entries[0]);
        assert!(popover.is_visible(), "a form with no name stays open");
        entries[0].set_text("Studio");
        press_enter(&entries[0]);
        submitted(&popover, "the profile to be created");
        assert!(names().contains(&"Studio".to_owned()), "{:?}", names());

        // A new profile with its application: Enter in that field.
        tree_support::run_new(&runtime, "New profile\u{2026}");
        let entries = filled(&popover, &["Mixer", "obs"]);
        press_enter(&entries[1]);
        submitted(&popover, "the profile and its rule to be created");
        assert!(names().contains(&"Mixer".to_owned()), "{:?}", names());
        assert_eq!(
            runtime.organization_snapshot().profile_application("Mixer"),
            Some("obs")
        );

        // A new page, its new name, a folder on it and the folder's new name.
        let named = |command: &dyn Fn(), name: &str, what: &str| {
            command();
            let popover = runtime.name_form().popover().clone();
            let entries = filled(&popover, &[name]);
            press_enter(&entries[0]);
            submitted(&popover, what);
            pump(&format!("{name} in the tree"), || {
                names().iter().any(|row| row == name)
            });
        };
        named(
            &|| tree_support::run_new(&runtime, "New page in Mixer"),
            "Second",
            "the page to be created",
        );
        named(
            &|| tree_support::run(&runtime, "Second", "Rename page\u{2026}"),
            "Live",
            "the page to be renamed",
        );
        assert!(!names().contains(&"Second".to_owned()), "{:?}", names());
        named(
            &|| tree_support::run(&runtime, "Live", "New folder on this page\u{2026}"),
            "Tools",
            "the folder to be created",
        );
        named(
            &|| tree_support::run(&runtime, "Tools", "Rename folder\u{2026}"),
            "Kit",
            "the folder to be renamed",
        );
        assert!(!names().contains(&"Tools".to_owned()), "{:?}", names());
    });
}

#[test]
fn p310_enter_confirms_the_automatic_switching_form() {
    isolated(|_| {
        let harness = start("parity-rule", |roots| {
            let mut layers = LayerStore::open_at_model(roots.root_for(&PLUS), &PLUS).unwrap();
            layers.create("Studio").unwrap();
            layers.select("Base");
            layers.persist().unwrap();
        })
        .expect("a display");
        harness.show_model(&PLUS);
        wait_for_frame(&harness.window);
        let runtime = harness.session.runtime();
        let rule = || {
            runtime
                .organization_snapshot()
                .profile_application("Studio")
                .map(str::to_owned)
        };
        assert_eq!(rule(), None);
        tree_support::run(&runtime, "Studio", "Automatic switching\u{2026}");
        let popover = runtime.rule_form().popover().clone();
        pump("the form to open", || popover.is_mapped());
        let application = tree_support::entries(&popover).remove(0);
        application.set_text("obs");
        press_enter(&application);
        pump("the rule to be stored", || rule().as_deref() == Some("obs"));
        let root = harness.root(&PLUS);
        pump("the rule to reach the disk", || {
            std::fs::read_to_string(root.join("organization.json"))
                .is_ok_and(|saved| saved.contains("\"obs\""))
        });
    });
}

#[test]
fn p310_enter_confirms_the_virtual_deck_password_and_port_forms() {
    isolated(|_| {
        use super::two_device_tests::start_pair_with;
        use super::virtual_deck_ui_tests::{free_ports, remember};
        use crate::virtual_deck_ui::Phase;

        let [first, second] = free_ports();
        let pair = start_pair_with("parity-deck", remember(first)).expect("a display");
        let menu = pair.registry.menu();
        let panel = menu.virtual_deck().expect("the menu has the Virtual Deck");
        let popover = menu.button().popover().expect("the menu");
        menu.button().popup();
        pump("the menu to open", || popover.is_mapped());
        let w = panel.test_widgets();
        w.switch.set_active(true);
        assert_eq!(panel.test_phase(), Phase::NeedsPassword);

        // The session's first password: Enter in either field submits it.
        let form = &w.first_form;
        form.new.set_text("correct horse");
        form.repeat.set_text("correct horsf");
        pump("the password form", || form.repeat.is_mapped());
        let refused = || {
            descendants_of::<Label>(form.root.upcast_ref())
                .iter()
                .any(|label| label.is_mapped() && label.text() == crate::virtual_deck_ui::MISMATCH)
        };
        press_enter(&form.new);
        pump("the mismatch to be said", || {
            refused() && form.repeat.is_sensitive()
        });
        assert_eq!(panel.test_phase(), Phase::NeedsPassword);
        form.repeat.set_text("correct horse");
        press_enter(&form.repeat);
        pump("the deck to be served", || panel.test_phase() == Phase::On);
        assert_eq!(panel.test_port(), Some(first));

        // A new password: Enter submits it.
        w.change.emit_clicked();
        let form = &w.change_form;
        pump("the change form", || form.repeat.is_mapped());
        form.new.set_text("another secret");
        form.repeat.set_text("another secret");
        press_enter(&form.repeat);
        pump("the password to be changed", || !form.root.get_visible());

        // The port.
        pump("the port field", || w.port.is_mapped());
        w.port.set_text(&second.to_string());
        press_enter(&w.port);
        pump("the server to move", || {
            panel.test_port() == Some(second) && panel.test_phase() == Phase::On
        });
        panel.shutdown();
    });
}

#[test]
fn p310_enter_confirms_the_add_plugins_source_form() {
    isolated(|sandbox| {
        use crate::plugin_add_ui::{self, Phase};

        let project = sandbox.0.join("project");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(
            project.join("manifest.json"),
            r#"{"id":"demo","version":"1.0.0","protocol_version":1,"name":"Demo",
                "executable":"run",
                "actions":[{"id":"ping","name":"Ping","controls":["key"],"settings":[]}]}"#,
        )
        .unwrap();
        std::fs::write(project.join("run"), "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(project.join("run"), std::fs::Permissions::from_mode(0o755))
            .unwrap();
        // A test window reads a plugins folder only when its scratch roots have one.
        let harness = start("parity-source", |roots| {
            std::fs::create_dir_all(roots.data_dir.join("plugins")).unwrap();
        })
        .expect("a display");
        harness.show_model(&PLUS);
        wait_for_frame(&harness.window);
        let runtime = harness.session.runtime();
        // The sidebar's Add plugin button opens the window.
        descendants_of::<Button>(harness.window.upcast_ref())
            .into_iter()
            .find(|button| button.has_css_class("sidebar-plugin-add") && button.is_mapped())
            .expect("the sidebar's Add plugin")
            .emit_clicked();
        let dialog =
            plugin_add_ui::current(&runtime.binding_ui().plugins).expect("the Add plugin window");
        let entry = dialog.entry();
        pump("the source field", || entry.is_mapped());
        entry.set_text(project.to_str().unwrap());
        assert_eq!(dialog.state_phase(), Phase::Idle);
        press_enter(&entry);
        assert_ne!(dialog.state_phase(), Phase::Idle, "Enter starts the check");
        pump("the check to finish", || {
            dialog.state_phase() != Phase::Checking
        });
        assert!(
            dialog.install_button().is_sensitive(),
            "the folder was checked and can be installed"
        );
        dialog.window().close();
    });
}
