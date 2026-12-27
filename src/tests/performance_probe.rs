//! Opt-in performance probe: the real window over the real HID hub and a simulated Stream
//! Deck, on scratch data. Ignored in ordinary runs. It prints one `PERF` line per metric
//! (median and spread), to be compared between two builds on the same machine.
//!
//! Measure an optimized build on a private display, with the scratch data on a disk:
//!
//!     d=$(mktemp -d /var/tmp/sdeck-perf.XXXXXX)
//!     env -u WAYLAND_DISPLAY TMPDIR="$d" XDG_RUNTIME_DIR="$d" GDK_BACKEND=x11 \
//!       xvfb-run -n 99 -s "-screen 0 1920x1080x24" \
//!       cargo test --release --offline --bin sdeck-plus \
//!       tests::performance_probe::performance_probe -- --exact --ignored --nocapture
//!
//! `SDECK_PERF_MODEL` names another supported model (default `plus`).
//!
//! How to read the numbers:
//! - CPU time is the whole probe process (all threads, the simulated device included), or
//!   one group of threads (`thread=`). `gtk` is the window's thread and includes the probe's
//!   own waiting.
//! - The hub searches for devices every 4 ms here (2 s with real hardware), so the idle
//!   `_cpu` and `_wakeups` are inflated; the `_without_simulator` ones leave out that
//!   thread and the probe's relay.
//! - The simulated device waits 20 ms for input; real hardware is read with a 100 ms wait, so
//!   the latency of pictures and device commands is higher there while no input arrives.
//! - Rendering is whatever GTK picks on the private display (see `PERF_INFO renderer`).
//! - Animations are off.
use super::model_session_tests::{remember, roots_in, scratch};
use super::*;
use feature_runtime::{ModelSession, SessionRoots};
use sdeck_plus::{
    binding_editor::ControlKind,
    button_text::ButtonText,
    desktop_actions::{DesktopAction, MediaCommand, VolumeDirection},
    device_control::DeviceAction,
    device_model::DeviceModel,
    event_api::test_support::{key_report, start_hub, SimBus, SimDevice},
    features::FeatureAction,
    info::InfoSource,
    organization::{NavigationAction, Organization},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Mutex},
    time::Instant,
};

const TEST: &str = "tests::performance_probe::performance_probe";
/// Set in the copies of this binary that measure one start in a fresh process.
const COLD_CHILD: &str = "SDECK_PERF_COLD_CHILD";
const SAMPLE: &str = "PERF_SAMPLE ";
const COLD_STARTS: usize = 5;
const WARM_STARTS: usize = 5;
const IDLE_REPEATS: usize = 3;
/// Long enough to hold whole periods of the live sources (2 s and 5 s).
const IDLE_PERIOD: Duration = Duration::from_secs(10);
/// Lets the start-up messages and the first readings pass.
const WARM_UP: Duration = Duration::from_secs(6);
/// Pictures are all on the device once none has arrived for this long.
const QUIET: Duration = Duration::from_millis(200);
/// Repetitions of each interaction, or of each pair of directions.
const ROUNDS: usize = 10;
const PROFILES: [&str; 4] = ["Base", "Studio", "OBS", "Work"];
/// A profile with nothing on it, only there for `change_to_blank`.
const EMPTY: &str = "Empty";
/// The threads that exist, or run at this pace, only because the device is simulated: the
/// hub's search and the probe's relay.
const SIMULATOR_THREADS: [&str; 2] = ["streamdeck-hid", "perf-relay"];
/// What the keys 3 to 6 of the first page show when the profile set has live information.
const LIVE: [InfoSource; 4] = [
    InfoSource::Clock,
    InfoSource::Cpu,
    InfoSource::Memory,
    InfoSource::Temperature,
];

#[test]
#[ignore = "performance probe: run on purpose, see the module notes"]
fn performance_probe() {
    let id = std::env::var("SDECK_PERF_MODEL").unwrap_or_else(|_| "plus".into());
    let model = DeviceModel::by_id_supported(&id).expect("a supported model id");
    if std::env::var_os(COLD_CHILD).is_some() {
        harness::gtk_thread(move || harness::checked(move || cold_child(model)));
        return;
    }
    let mut report = Report::default();
    cold_starts(&mut report);
    harness::gtk_thread(move || {
        harness::checked(move || {
            set_up_gtk();
            measure(model, &mut report);
            report.print();
        })
    });
}

fn set_up_gtk() {
    assert!(init_gtk_for_test(), "the probe needs a private display");
    gtk::Settings::default()
        .unwrap()
        .set_gtk_enable_animations(false);
    // The app's own icons, as its application id makes GTK find them.
    crate::app_icon::register().unwrap();
    gtk::IconTheme::for_display(&gtk::gdk::Display::default().unwrap())
        .add_resource_path("/dev/streamdeck/EventMonitor/icons");
}

/// One start in this fresh process, printed for the parent.
fn cold_child(model: &'static DeviceModel) {
    set_up_gtk();
    let (running, start) = Running::start(model, true);
    pause(Duration::from_secs(1));
    let rss = memory_kib("VmRSS:");
    drop(running);
    println!();
    for (name, unit, value) in start.metrics("startup_cold") {
        println!("{SAMPLE}{name} {unit} {value}");
    }
    println!("{SAMPLE}rss_after_start KiB {rss}");
}

fn cold_starts(report: &mut Report) {
    let executable = std::env::current_exe().expect("this test binary");
    for _ in 0..COLD_STARTS {
        let output = Command::new(&executable)
            .args([TEST, "--exact", "--ignored", "--nocapture"])
            .args(["--test-threads=1"])
            .env(COLD_CHILD, "1")
            .output()
            .expect("a copy of this test binary");
        let said = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success(),
            "cold start failed: {said}{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let mut samples = 0;
        for line in said.lines() {
            let Some((_, sample)) = line.split_once(SAMPLE) else {
                continue;
            };
            let mut words = sample.split_whitespace();
            let (name, unit, value) = (words.next(), words.next(), words.next());
            report.add(
                name.unwrap(),
                unit.unwrap(),
                value.unwrap().parse().unwrap(),
            );
            samples += 1;
        }
        assert!(samples > 0, "the cold start reported nothing: {said}");
    }
}

fn measure(model: &'static DeviceModel, report: &mut Report) {
    // The first start of this process pays what the cold ones measure; it is not counted.
    let (first, _) = Running::start(model, true);
    print_info(model, &first);
    drop(first);
    for _ in 0..WARM_STARTS {
        let (running, start) = Running::start(model, true);
        for (name, unit, value) in start.metrics("startup_warm") {
            report.add(&name, unit, value);
        }
        drop(running);
    }

    // No live information: nothing changes unless the probe does it.
    let (running, _) = Running::start(model, false);
    idle(&running, "idle_plain", report);
    report.add("rss_before_loops", "KiB", memory_kib("VmRSS:"));
    select_controls(&running, report);
    change_pages(&running, report);
    change_profiles(&running, report);
    press_page_key(&running, report);
    press_device_key(&running, report);
    send_full_page(&running, report);
    save_in_window(&running, report);
    pause(Duration::from_secs(1));
    report.add("rss_after_loops", "KiB", memory_kib("VmRSS:"));
    report.add("rss_peak", "KiB", memory_kib("VmHWM:"));
    // What the simulated device keeps of everything it was sent is part of the RSS above.
    let kept = running.device.writes().len() * model.image_report_len / 1024;
    report.add("rss_simulator_captures", "KiB", kept as f64);
    drop(running);

    save_stores(model, report);

    let (running, _) = Running::start(model, true);
    idle(&running, "idle_live", report);
    drop(running);

    // A window of its own, so that the metrics above keep their workload.
    let (running, _) =
        Running::start_prepared(model, false, |roots| add_empty_profile(roots, model));
    pause(WARM_UP);
    change_to_blank(&running, report);
}

fn print_info(model: &DeviceModel, running: &Running) {
    let renderer = running.window.renderer().map_or_else(
        || "none".into(),
        |renderer| renderer.type_().name().to_owned(),
    );
    let load = std::fs::read_to_string("/proc/loadavg").unwrap_or_default();
    println!();
    println!(
        "PERF_INFO build={} model={} renderer={renderer} gtk={}.{}.{} cpus={} loadavg={}",
        if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        },
        model.id,
        gtk::major_version(),
        gtk::minor_version(),
        gtk::micro_version(),
        thread::available_parallelism().map_or(0, usize::from),
        load.split_whitespace().next().unwrap_or("unknown"),
    );
}

// ---- the profile set ----

/// Four profiles of two pages each and a folder, every control bound, pictures and texts on
/// most keys and, with `live`, four readings on the first page. Only the keys 1 (next or
/// previous page) and 2 (wake the display) are ever pressed.
fn seed(roots: &SessionRoots, model: &'static DeviceModel, live: bool, scratch: &Path) {
    let root = roots.root_for(model);
    std::fs::create_dir_all(&root).unwrap();
    let mut store = LayerStore::open_at_model(&root, model).unwrap();
    for name in &PROFILES[1..] {
        store.create(name).unwrap();
    }
    let mut organization = Organization::open_at(&root, &store).unwrap();
    let mut pages = Vec::new();
    for profile in PROFILES {
        assert!(store.select(profile));
        organization.rename_page(&store, "Main").unwrap();
        let tools = organization.create_named_page(&mut store, "Tools").unwrap();
        pages.push((profile.to_owned(), true));
        pages.push((tools, false));
    }
    assert!(store.select("Base"));
    let folder = organization.create_folder(&mut store, "Audio").unwrap();
    organization.rename_page(&store, "Mixer").unwrap();
    pages.push((folder, false));
    for (page, first) in &pages {
        bind_page(&mut store, model, page, *first);
    }
    if live {
        for (key, source) in (3..).zip(LIVE) {
            let trigger = Trigger::KeyPress(key);
            store.bind("Base", trigger.clone(), Action::None).unwrap();
            store.set_info("Base", &trigger, Some(source)).unwrap();
        }
    }
    assert!(store.select("Base"));
    store.persist().unwrap();
    organization.persist().unwrap();
    add_pictures(&root, model, scratch, &pages, live);
    // Moves dials and sections to touch pages once, so a measured start is an ordinary one.
    assert!(feature_runtime::open_session(model, roots).is_ok());
    remember(roots, model);
}

fn bind_page(store: &mut LayerStore, model: &DeviceModel, page: &str, first: bool) {
    let feature = Action::Feature;
    let desktop = |action| Action::Feature(FeatureAction::Desktop(action));
    let turn = if first {
        NavigationAction::NextPage
    } else {
        NavigationAction::PreviousPage
    };
    let mut bindings = Vec::new();
    for key in model.key_numbers() {
        let action = match (key, key % 5) {
            (1, _) => feature(FeatureAction::Navigation(turn.clone())),
            (2, _) => feature(FeatureAction::Device(DeviceAction::Wake)),
            (_, 0) => Action::Shortcut {
                modifiers: vec!["CTRL".into(), "ALT".into()],
                key: "p".into(),
            },
            (_, 1) => Action::Launch {
                executable: "/usr/bin/true".into(),
                args: Vec::new(),
            },
            (_, 2) => desktop(DesktopAction::Website {
                url: "https://example.com".into(),
            }),
            (_, 3) => Action::Command("true".into()),
            _ => desktop(DesktopAction::Media(MediaCommand::Next)),
        };
        bindings.push((Trigger::KeyPress(key), action));
    }
    for dial in model.dial_numbers() {
        let volume = |direction| {
            desktop(DesktopAction::InputVolumeStep {
                direction,
                percent: 5,
            })
        };
        bindings.push((Trigger::EncoderClockwise(dial), volume(VolumeDirection::Up)));
        bindings.push((
            Trigger::EncoderCounterClockwise(dial),
            volume(VolumeDirection::Down),
        ));
        bindings.push((
            Trigger::EncoderPress(dial),
            desktop(DesktopAction::ToggleInputMute),
        ));
    }
    for zone in model.zone_numbers() {
        bindings.push((
            Trigger::ZoneTap(zone),
            desktop(DesktopAction::Media(MediaCommand::Mute)),
        ));
    }
    for (trigger, action) in bindings {
        store.bind(page, trigger, action).unwrap();
    }
}

/// A picture with enough detail that decoding and encoding it cost what a photograph does.
fn pattern(path: PathBuf, (width, height): (u32, u32), seed: u32) -> PathBuf {
    let (width, height) = (width as i32, height as i32);
    let image =
        gtk::gdk_pixbuf::Pixbuf::new(gtk::gdk_pixbuf::Colorspace::Rgb, false, 8, width, height)
            .unwrap();
    for y in 0..height {
        for x in 0..width {
            let checker = ((x / 16 + y / 16 + seed as i32) % 2) * 160;
            image.put_pixel(
                x as u32,
                y as u32,
                (x * 255 / width) as u8,
                (y * 255 / height) as u8,
                checker as u8,
                255,
            );
        }
    }
    image.savev(&path, "png", &[]).unwrap();
    path
}

fn add_pictures(
    root: &Path,
    model: &'static DeviceModel,
    scratch: &Path,
    pages: &[(String, bool)],
    live: bool,
) {
    let mut images = ArtworkStore::open_at_for_layer_model(root, Some("Base"), model).unwrap();
    let sources: Vec<PathBuf> = (0..6)
        .map(|n| pattern(scratch.join(format!("picture-{n}.png")), (256, 256), n))
        .collect();
    let strip = model
        .has_strip()
        .then(|| pattern(scratch.join("strip.png"), model.strip_px(), 6));
    for (page, _) in pages {
        for key in model.key_numbers() {
            let reading = live && page == "Base" && (3..3 + LIVE.len()).contains(&key.into());
            // Every third key keeps its binding icon.
            if key % 3 == 0 || reading {
                continue;
            }
            let target = ArtworkTarget::Keypad(key);
            let source = &sources[usize::from(key) % sources.len()];
            images.assign_in_layer(page, target, source).unwrap();
            if key % 2 == 0 {
                let text = ButtonText {
                    text: format!("Key {key}"),
                    ..ButtonText::default()
                };
                images.set_button_text_in_layer(page, target, text).unwrap();
            }
        }
        if let Some(strip) = &strip {
            images
                .assign_in_layer(page, ArtworkTarget::TouchStripBackground, strip)
                .unwrap();
        }
    }
}

/// A further profile with nothing bound and no pictures.
fn add_empty_profile(roots: &SessionRoots, model: &'static DeviceModel) {
    let root = roots.root_for(model);
    let mut store = LayerStore::open_at_model(&root, model).unwrap();
    store.create(EMPTY).unwrap();
    store.persist().unwrap();
    let organization = Organization::open_at(&root, &store).unwrap();
    organization.persist().unwrap();
}

// ---- the running window ----

/// When something arrived from the hub, and how much CPU the process had used by then.
#[derive(Clone, Copy)]
struct Stamp {
    at: Instant,
    cpu: Duration,
}

/// What the hub reported on its way to the window.
#[derive(Default)]
struct Reported {
    /// One for every picture written to the device.
    pictures: Vec<Stamp>,
    /// One for every brightness or sleep command written to the device.
    commands: Vec<Stamp>,
    failures: Vec<String>,
}

/// The window over the real hub and one simulated device.
struct Running {
    base: PathBuf,
    app: gtk::Application,
    window: ApplicationWindow,
    registry: Rc<ModelSession>,
    model: &'static DeviceModel,
    device: SimDevice,
    reported: Arc<Mutex<Reported>>,
    /// Passes the hub's events on to the window.
    relay: Option<thread::JoinHandle<()>>,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.app.emit_by_name::<()>("shutdown", &[]);
        for window in gtk::Window::list_toplevels() {
            if let Ok(window) = window.downcast::<gtk::Window>() {
                if window.transient_for().as_ref() == Some(self.window.upcast_ref()) {
                    window.destroy();
                }
            }
        }
        self.window.destroy();
        if let Some(relay) = self.relay.take() {
            harness::wait_within("the hub to stop", Duration::from_secs(20), || {
                relay.is_finished()
            });
            let _ = relay.join();
        }
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

/// From the start of the window build until each point of a start.
struct Start {
    build: Duration,
    first_frame: Duration,
    window: Duration,
    device: Duration,
    cpu: Duration,
    gtk_cpu: Duration,
}

impl Start {
    fn metrics(&self, prefix: &str) -> Vec<(String, &'static str, f64)> {
        [
            ("build", self.build),
            ("first_frame", self.first_frame),
            ("window", self.window),
            ("device", self.device),
            ("cpu", self.cpu),
            ("gtk_cpu", self.gtk_cpu),
        ]
        .into_iter()
        .map(|(point, time)| (format!("{prefix}_{point}"), "ms", ms(time)))
        .collect()
    }
}

impl Running {
    /// Seeds scratch stores, plugs the device in and builds the window, as `sdeck-plus` does.
    fn start(model: &'static DeviceModel, live: bool) -> (Self, Start) {
        Self::start_prepared(model, live, |_| {})
    }

    /// [`Self::start`] after `prepare` had the seeded stores.
    fn start_prepared(
        model: &'static DeviceModel,
        live: bool,
        prepare: impl FnOnce(&SessionRoots),
    ) -> (Self, Start) {
        let base = scratch("performance");
        let roots = roots_in(&base);
        let updates = base.join("config/sdeck-plus/updates.json");
        std::fs::create_dir_all(updates.parent().unwrap()).unwrap();
        // Automatic update checks are off: nothing may reach the network.
        std::fs::write(&updates, br#"{"automatic_check":false}"#).unwrap();
        seed(&roots, model, live, &base);
        prepare(&roots);
        let app = harness::application();
        app.register(None::<&gtk::gio::Cancellable>).unwrap();
        let bus = SimBus::default();
        let device = SimDevice::new(model);
        bus.plug("/dev/hidraw1", &device);
        let reported = Arc::new(Mutex::new(Reported::default()));
        let relay = Rc::new(RefCell::new(None));
        let (slot, heard) = (relay.clone(), reported.clone());
        let environment = AppEnvironment {
            roots: Ok(roots),
            start_monitor: Box::new(move |events| {
                let (sender, receiver) = mpsc::channel();
                let hid = start_hub(&bus, sender);
                let passing = thread::Builder::new()
                    .name("perf-relay".into())
                    .spawn(move || pass_on(&receiver, &events, &heard));
                *slot.borrow_mut() = Some(passing.unwrap());
                hid
            }),
            update_preference: Ok(updates),
            observe_focus: false,
            float_window: false,
        };
        let (cpu, gtk_cpu, started) = (process_cpu(), harness::on_cpu(), Instant::now());
        let registry = build_ui_in(&app, true, || environment).expect("the window opens");
        let build = started.elapsed();
        let window = configuration_window(&app).unwrap();
        wait_for_frame(&window);
        let first_frame = started.elapsed();
        wait_for_frame(&window);
        let complete = started.elapsed();
        let gtk_cpu = harness::on_cpu() - gtk_cpu;
        let relay = relay.borrow_mut().take();
        let running = Self {
            base,
            app,
            window,
            registry,
            model,
            device,
            reported,
            relay,
        };
        let (_, last, _) = running.pictures_after(0);
        let start = Start {
            build,
            first_frame,
            window: complete,
            device: last.at - started,
            cpu: last.cpu - cpu,
            gtk_cpu,
        };
        (running, start)
    }

    fn pictures(&self) -> usize {
        self.reported.lock().unwrap().pictures.len()
    }

    /// Runs the window until pictures after the first `before` are on the device and no
    /// more follow; returns the first, the last and how many.
    fn pictures_after(&self, before: usize) -> (Stamp, Stamp, usize) {
        harness::wait_within("the pictures", Duration::from_secs(30), || {
            let reported = self.reported.lock().unwrap();
            assert!(reported.failures.is_empty(), "{:?}", reported.failures);
            reported.pictures.len() > before
                && reported.pictures.last().unwrap().at.elapsed() >= QUIET
        });
        let reported = self.reported.lock().unwrap();
        let new = &reported.pictures[before..];
        (new[0], new[new.len() - 1], new.len())
    }

    fn command_after(&self, before: usize) -> Stamp {
        harness::wait_within("the device command", Duration::from_secs(30), || {
            self.reported.lock().unwrap().commands.len() > before
        });
        self.reported.lock().unwrap().commands[before]
    }
}

fn pass_on(
    hub: &mpsc::Receiver<MonitorEvent>,
    window: &mpsc::Sender<MonitorEvent>,
    reported: &Mutex<Reported>,
) {
    for event in hub {
        let stamp = || Stamp {
            at: Instant::now(),
            cpu: process_cpu(),
        };
        match &event {
            MonitorEvent::ArtworkResult { result, .. } => {
                let stamp = stamp();
                let mut reported = reported.lock().unwrap();
                reported.pictures.push(stamp);
                if let Err(error) = result {
                    reported.failures.push(error.clone());
                }
            }
            MonitorEvent::DeviceResult { .. } => {
                let stamp = stamp();
                reported.lock().unwrap().commands.push(stamp);
            }
            _ => {}
        }
        if window.send(event).is_err() {
            return;
        }
    }
}

/// Runs the main loop for `time`, waking only for what the window itself does.
fn pause(time: Duration) {
    let main_loop = glib::MainLoop::new(None, false);
    let done = main_loop.clone();
    glib::timeout_add_local_once(time, move || done.quit());
    main_loop.run();
}

/// A pause that varies with `turn`, so triggers fall on different moments of the 40 ms poll.
fn pause_between(turn: usize) {
    pause(Duration::from_millis(100 + (turn as u64 * 7) % 40));
}

// ---- the metrics ----

fn idle(running: &Running, prefix: &str, report: &mut Report) {
    pause(WARM_UP);
    report.add(
        &format!("{prefix}_rss_after_start"),
        "KiB",
        memory_kib("VmRSS:"),
    );
    let mut groups = Vec::new();
    for _ in 0..IDLE_REPEATS {
        let pictures = running.pictures();
        let before = Usage::now();
        let started = Instant::now();
        pause(IDLE_PERIOD);
        let cost = Usage::now().since(&before);
        let seconds = started.elapsed().as_secs_f64();
        report.add(&format!("{prefix}_cpu"), "ms/s", ms(cost.process) / seconds);
        report.add(
            &format!("{prefix}_children_cpu"),
            "ms/s",
            ms(cost.children) / seconds,
        );
        report.add(
            &format!("{prefix}_wakeups"),
            "1/s",
            cost.wakeups.values().sum::<u64>() as f64 / seconds,
        );
        report.add(
            &format!("{prefix}_pictures"),
            "1/s",
            (running.pictures() - pictures) as f64 / seconds,
        );
        let simulator = |group: &str| SIMULATOR_THREADS.contains(&group);
        let of_simulator: Duration = cost
            .cpu
            .iter()
            .filter(|(group, _)| simulator(group))
            .map(|(_, time)| *time)
            .sum();
        report.add(
            &format!("{prefix}_cpu_without_simulator"),
            "ms/s",
            ms(cost.process.saturating_sub(of_simulator)) / seconds,
        );
        let others: u64 = cost
            .wakeups
            .iter()
            .filter(|(group, _)| !simulator(group))
            .map(|(_, count)| count)
            .sum();
        report.add(
            &format!("{prefix}_wakeups_without_simulator"),
            "1/s",
            others as f64 / seconds,
        );
        let wakeups = cost
            .wakeups
            .iter()
            .map(|(group, count)| (group.clone(), *count as f64 / seconds))
            .collect();
        let cpu = cost
            .cpu
            .iter()
            .map(|(group, time)| (group.clone(), ms(*time) / seconds))
            .collect();
        groups.push((cpu, wakeups));
    }
    let (cpu, wakeups): (Vec<_>, Vec<_>) = groups.into_iter().unzip();
    report.add_groups(&format!("{prefix}_thread_cpu"), "ms/s", &cpu);
    report.add_groups(&format!("{prefix}_thread_wakeups"), "1/s", &wakeups);
}

/// Selects every key in turn, and draws as often with nothing selected, to compare.
fn select_controls(running: &Running, report: &mut Report) {
    let preview = running.registry.runtime().preview().expect("the preview");
    let window = &running.window;
    for _ in 0..ROUNDS / 2 {
        for key in running.model.key_numbers() {
            let button = preview
                .control(ControlRef::Key(key))
                .and_downcast::<Button>()
                .expect("the key");
            let (cpu, gtk_cpu, started) = (process_cpu(), harness::on_cpu(), Instant::now());
            button.emit_clicked();
            let handler = started.elapsed();
            wait_for_frame(window);
            let frame = started.elapsed();
            // What the selection left for later has run by the second frame.
            wait_for_frame(window);
            report.add("select_handler", "ms", ms(handler));
            report.add("select_first_frame", "ms", ms(frame));
            report.add("select_cpu", "ms", ms(process_cpu() - cpu));
            report.add("select_gtk_cpu", "ms", ms(harness::on_cpu() - gtk_cpu));

            let (cpu, gtk_cpu) = (process_cpu(), harness::on_cpu());
            wait_for_frame(window);
            wait_for_frame(window);
            report.add("redraw_only_cpu", "ms", ms(process_cpu() - cpu));
            report.add("redraw_only_gtk_cpu", "ms", ms(harness::on_cpu() - gtk_cpu));
        }
    }
}

/// Times `trigger`, which shows other pictures: the window thread's time in it, the next
/// frame, the first and last picture on the device, and the CPU used by then.
fn show_something(running: &Running, prefix: &str, report: &mut Report, trigger: impl Fn()) {
    show_something_after(running, prefix, report, || {}, trigger);
}

/// [`show_something`] with `reset`, which is not timed, before each trigger.
fn show_something_after(
    running: &Running,
    prefix: &str,
    report: &mut Report,
    reset: impl Fn(),
    trigger: impl Fn(),
) {
    let mut groups = Vec::new();
    for turn in 0..ROUNDS {
        reset();
        pause_between(turn);
        let pictures = running.pictures();
        let before = Usage::now();
        let phases = FramePhases::watch(&running.window);
        let (cpu, started) = (process_cpu(), Instant::now());
        trigger();
        let handler = started.elapsed();
        wait_for_frame(&running.window);
        let frame = started.elapsed();
        let [begun, laid_out, painted] = phases.since(started);
        let (first, last, count) = running.pictures_after(pictures);
        let cost = Usage::now().since(&before);
        report.add(&format!("{prefix}_handler"), "ms", ms(handler));
        report.add(&format!("{prefix}_window_frame"), "ms", ms(frame));
        // Where the time of that frame goes: before it starts, layout, drawing.
        report.add(&format!("{prefix}_frame_start"), "ms", ms(begun));
        report.add(
            &format!("{prefix}_frame_layout"),
            "ms",
            ms(laid_out - begun),
        );
        report.add(
            &format!("{prefix}_frame_paint"),
            "ms",
            ms(painted - laid_out),
        );
        report.add(
            &format!("{prefix}_device_first"),
            "ms",
            ms(first.at - started),
        );
        report.add(
            &format!("{prefix}_device_last"),
            "ms",
            ms(last.at - started),
        );
        report.add(&format!("{prefix}_cpu"), "ms", ms(last.cpu - cpu));
        report.add(&format!("{prefix}_pictures"), "count", count as f64);
        groups.push(
            cost.cpu
                .iter()
                .map(|(group, time)| (group.clone(), ms(*time)))
                .collect(),
        );
    }
    report.add_groups(&format!("{prefix}_thread_cpu"), "ms", &groups);
}

/// When the first frame after `watch` started, was laid out and was painted. The handlers
/// are connected after GTK's own, so each runs once that phase's work is done.
struct FramePhases {
    clock: gtk::gdk::FrameClock,
    at: Rc<Cell<[Option<Instant>; 3]>>,
    handlers: Vec<glib::SignalHandlerId>,
}

impl FramePhases {
    fn watch(window: &ApplicationWindow) -> Self {
        let clock = window.frame_clock().expect("a mapped window");
        let at: Rc<Cell<[Option<Instant>; 3]>> = Rc::default();
        let mark = |phase: usize| {
            let at = at.clone();
            move |_: &gtk::gdk::FrameClock| {
                let mut times = at.get();
                times[phase].get_or_insert_with(Instant::now);
                at.set(times);
            }
        };
        let handlers = vec![
            clock.connect_before_paint(mark(0)),
            clock.connect_layout(mark(1)),
            clock.connect_after_paint(mark(2)),
        ];
        Self {
            clock,
            at,
            handlers,
        }
    }

    fn since(self, started: Instant) -> [Duration; 3] {
        let times = self.at.get();
        for handler in self.handlers {
            self.clock.disconnect(handler);
        }
        times.map(|time| time.expect("a frame").saturating_duration_since(started))
    }
}

/// What a press runs for the action, without the press.
fn execute(running: &Running, action: Action) {
    running.registry.runtime().execute("probe".into(), action);
}

/// Next page and back.
fn change_pages(running: &Running, report: &mut Report) {
    let first = Cell::new(true);
    show_something(running, "page_change", report, || {
        let turn = if first.replace(!first.get()) {
            NavigationAction::NextPage
        } else {
            NavigationAction::PreviousPage
        };
        execute(running, Action::Feature(FeatureAction::Navigation(turn)));
    });
    assert_eq!(shown(running), "Base");
}

/// To another profile and back.
fn change_profiles(running: &Running, report: &mut Report) {
    let first = Cell::new(true);
    show_something(running, "profile_change", report, || {
        let profile = if first.replace(!first.get()) {
            PROFILES[1]
        } else {
            PROFILES[0]
        };
        execute(running, Action::SwitchLayer(profile.into()));
    });
    assert_eq!(shown(running), "Base");
}

fn shown(running: &Running) -> String {
    running
        .registry
        .runtime()
        .layers()
        .borrow()
        .active()
        .to_owned()
}

/// To a profile with nothing on it, where every key and section is sent the blank
/// picture. The way back is not timed.
fn change_to_blank(running: &Running, report: &mut Report) {
    let switch = |profile: &str| execute(running, Action::SwitchLayer(profile.into()));
    show_something_after(
        running,
        "blank_change",
        report,
        || {
            if shown(running) == EMPTY {
                let pictures = running.pictures();
                switch(PROFILES[0]);
                running.pictures_after(pictures);
            }
        },
        || switch(EMPTY),
    );
    assert_eq!(shown(running), EMPTY);
}

/// Every picture of the shown page again: composed, encoded and written.
fn send_full_page(running: &Running, report: &mut Report) {
    show_something(running, "full_page", report, || {
        running.registry.runtime().resend_artwork();
    });
}

/// Key 1 of the device, which turns the page: from the report to the pictures.
fn press_page_key(running: &Running, report: &mut Report) {
    for turn in 0..ROUNDS {
        pause_between(turn);
        let pictures = running.pictures();
        let (cpu, started) = (process_cpu(), Instant::now());
        running.device.send(key_report(running.model, &[0]));
        let (first, last, _) = running.pictures_after(pictures);
        report.add("keypress_page_device_first", "ms", ms(first.at - started));
        report.add("keypress_page_device_last", "ms", ms(last.at - started));
        report.add("keypress_page_cpu", "ms", ms(last.cpu - cpu));
        running.device.send(key_report(running.model, &[]));
    }
    pause(Duration::from_millis(200));
    assert_eq!(shown(running), "Base");
}

/// Key 2 of the device, which only sends the display a command: the shortest reaction.
fn press_device_key(running: &Running, report: &mut Report) {
    for turn in 0..ROUNDS * 2 {
        pause_between(turn);
        let commands = running.reported.lock().unwrap().commands.len();
        let (cpu, started) = (process_cpu(), Instant::now());
        running.device.send(key_report(running.model, &[1]));
        let done = running.command_after(commands);
        report.add("keypress_command", "ms", ms(done.at - started));
        report.add("keypress_command_cpu", "ms", ms(done.cpu - cpu));
        running.device.send(key_report(running.model, &[]));
    }
}

/// The write of the layers and views alone, which the action worker does for every saved
/// edit and every change of page or profile.
fn save_stores(model: &'static DeviceModel, report: &mut Report) {
    let base = scratch("performance-save");
    let roots = roots_in(&base);
    seed(&roots, model, true, &base);
    let root = roots.root_for(model);
    let store = LayerStore::open_at_model(&root, model).unwrap();
    let organization = Organization::open_at(&root, &store).unwrap();
    for _ in 0..ROUNDS * 2 {
        let (cpu, started) = (harness::on_cpu(), Instant::now());
        store.persist().unwrap();
        organization.persist().unwrap();
        report.add("save_store_write", "ms", ms(started.elapsed()));
        report.add("save_store_write_cpu", "ms", ms(harness::on_cpu() - cpu));
    }
    for name in ["layers.conf", "organization.json", "touchscreen.json"] {
        let size = std::fs::metadata(root.join(name)).map_or(0, |file| file.len());
        report.add(&format!("save_size file={name}"), "bytes", size as f64);
    }
    let _ = std::fs::remove_dir_all(&base);
}

/// An edit of one key as the editor commits it, until the window hears it is on disk.
fn save_in_window(running: &Running, report: &mut Report) {
    let runtime = running.registry.runtime();
    let key = running.model.keys();
    for turn in 0..ROUNDS {
        pause_between(turn);
        let started = Instant::now();
        let committed = runtime.commit_binding_edit("Base", ControlKind::Button, key, |store| {
            let action = Action::Command(format!("true {turn}"));
            store.bind("Base", Trigger::KeyPress(key), action)
        });
        let commit = started.elapsed();
        assert!(committed.is_ok(), "the edit is refused");
        harness::wait_within("the save", Duration::from_secs(30), || {
            !runtime.writes_pending()
        });
        report.add("save_binding_commit_gtk", "ms", ms(commit));
        report.add("save_binding_confirmed", "ms", ms(started.elapsed()));
    }
}

// ---- reading the process ----

fn ms(time: Duration) -> f64 {
    time.as_secs_f64() * 1000.0
}

/// CPU time of every thread this process has had.
fn process_cpu() -> Duration {
    let mut time = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `time` is a valid timespec that the call only writes.
    let failed = unsafe { libc::clock_gettime(libc::CLOCK_PROCESS_CPUTIME_ID, &mut time) };
    assert_eq!(failed, 0, "the process CPU clock");
    Duration::new(time.tv_sec as u64, time.tv_nsec as u32)
}

/// CPU time of the programs this process has run and waited for.
fn children_cpu() -> Duration {
    // SAFETY: rusage is plain numbers, for which all zeroes is a value.
    let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
    // SAFETY: `usage` is a valid rusage that the call only writes.
    let failed = unsafe { libc::getrusage(libc::RUSAGE_CHILDREN, &mut usage) };
    assert_eq!(failed, 0, "the children's usage");
    let time = |value: libc::timeval| {
        Duration::from_secs(value.tv_sec as u64) + Duration::from_micros(value.tv_usec as u64)
    };
    time(usage.ru_utime) + time(usage.ru_stime)
}

fn memory_kib(field: &str) -> f64 {
    let status = std::fs::read_to_string("/proc/self/status").expect("this process");
    status
        .lines()
        .find_map(|line| line.strip_prefix(field))
        .and_then(|value| value.split_whitespace().next())
        .and_then(|value| value.parse().ok())
        .expect("a size in KiB")
}

struct ThreadUsage {
    group: String,
    cpu: Duration,
    wakeups: u64,
}

/// What the process and each of its threads have used so far.
struct Usage {
    process: Duration,
    children: Duration,
    threads: BTreeMap<String, ThreadUsage>,
}

/// What was used between two readings, by group of threads.
struct Cost {
    process: Duration,
    children: Duration,
    cpu: BTreeMap<String, Duration>,
    wakeups: BTreeMap<String, u64>,
}

impl Usage {
    fn now() -> Self {
        let own = std::fs::read_link("/proc/thread-self").expect("this thread");
        let own = own.file_name().unwrap().to_string_lossy().into_owned();
        let mut threads = BTreeMap::new();
        for task in std::fs::read_dir("/proc/self/task").expect("the threads") {
            let path = task.unwrap().path();
            // A thread may end while it is read.
            let read = |name| std::fs::read_to_string(path.join(name)).ok();
            let (Some(name), Some(time), Some(status)) =
                (read("comm"), read("schedstat"), read("status"))
            else {
                continue;
            };
            let id = path.file_name().unwrap().to_string_lossy().into_owned();
            let group = if id == own {
                "gtk".to_owned()
            } else {
                name.trim()
                    .trim_end_matches(|c: char| c.is_ascii_digit())
                    .replace(' ', "_")
            };
            let cpu = time.split_whitespace().next().unwrap().parse().unwrap();
            let wakeups = status
                .lines()
                .find_map(|line| line.strip_prefix("voluntary_ctxt_switches:"))
                .and_then(|value| value.trim().parse().ok())
                .unwrap_or(0);
            let used = ThreadUsage {
                group,
                cpu: Duration::from_nanos(cpu),
                wakeups,
            };
            threads.insert(id, used);
        }
        Self {
            process: process_cpu(),
            children: children_cpu(),
            threads,
        }
    }

    fn since(&self, before: &Usage) -> Cost {
        let mut cost = Cost {
            process: self.process - before.process,
            children: self.children - before.children,
            cpu: BTreeMap::new(),
            wakeups: BTreeMap::new(),
        };
        for (id, now) in &self.threads {
            let (cpu, wakeups) = before
                .threads
                .get(id)
                .map_or((Duration::ZERO, 0), |old| (old.cpu, old.wakeups));
            *cost.cpu.entry(now.group.clone()).or_default() += now.cpu.saturating_sub(cpu);
            *cost.wakeups.entry(now.group.clone()).or_default() +=
                now.wakeups.saturating_sub(wakeups);
        }
        cost
    }
}

// ---- the report ----

/// Samples of each metric, in the order first measured.
#[derive(Default)]
struct Report(Vec<(String, String, Vec<f64>)>);

impl Report {
    fn add(&mut self, name: &str, unit: &str, value: f64) {
        match self.0.iter_mut().find(|metric| metric.0 == name) {
            Some(metric) => metric.2.push(value),
            None => self.0.push((name.into(), unit.into(), vec![value])),
        }
    }

    /// One metric per group of threads; a group absent from a sample used nothing in it.
    /// Groups that never used more than a hundredth of the unit are left out.
    fn add_groups(&mut self, name: &str, unit: &str, samples: &[BTreeMap<String, f64>]) {
        let groups: BTreeSet<&String> = samples.iter().flat_map(BTreeMap::keys).collect();
        for group in groups {
            let values: Vec<f64> = samples
                .iter()
                .map(|sample| sample.get(group).copied().unwrap_or(0.0))
                .collect();
            if values.iter().all(|value| *value < 0.01) {
                continue;
            }
            for value in values {
                self.add(&format!("{name} thread={group}"), unit, value);
            }
        }
    }

    fn print(&self) {
        for (name, unit, samples) in &self.0 {
            let mut sorted = samples.clone();
            sorted.sort_by(f64::total_cmp);
            let at = |share: f64| {
                let place = share * (sorted.len() - 1) as f64;
                let (low, high) = (place.floor() as usize, place.ceil() as usize);
                sorted[low] + (sorted[high] - sorted[low]) * (place - low as f64)
            };
            println!(
                "PERF metric={name} unit={unit} n={} median={:.3} p25={:.3} p75={:.3} min={:.3} max={:.3}",
                sorted.len(),
                at(0.5),
                at(0.25),
                at(0.75),
                at(0.0),
                at(1.0),
            );
        }
    }
}
