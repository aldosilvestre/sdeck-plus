//! Committing an edit from the window all or nothing, refusing it while an import or a key
//! swap runs, and what a failed write leaves behind (odd/tasks/guided-workspace.md T2, S4, S5,
//! S8). Saving never runs an action: every test here queues writes and starts nothing.
use super::*;
use sdeck_plus::{
    info::InfoSource,
    layers::{DisplayBinding, PageReturn},
};

fn emit(text: &str) -> Action {
    Action::Emit(text.into())
}

/// What the store holds, kept rows and touch pages included.
fn held(layers: &Rc<RefCell<LayerStore>>) -> String {
    format!("{:?}", layers.borrow())
}

/// Everything the artwork output queued, flattened.
fn drained(hardware: &mpsc::Receiver<ArtworkCommand>) -> usize {
    hardware.try_iter().count()
}

struct Fixture {
    root: std::path::PathBuf,
    layers: Rc<RefCell<LayerStore>>,
    artwork: ArtworkUi,
    window: ApplicationWindow,
}

impl Fixture {
    /// A store with the pages Base and Studio, whose files `prepare` may set up first.
    fn new(tag: &str, prepare: impl FnOnce(&std::path::Path)) -> Self {
        let root = std::env::temp_dir().join(format!(
            "sdeck-control-edit-ui-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(root.join("layers")).unwrap();
        prepare(&root.join("layers"));
        let mut store = LayerStore::open_at(root.join("layers")).unwrap();
        if !store.layers().contains_key("Studio") {
            store.create("Studio").unwrap();
        }
        let images = ArtworkStore::open_at_for_layer(root.join("artwork"), Some("Base")).unwrap();
        let layers = Rc::new(RefCell::new(store));
        let (output, _) = mpsc::channel();
        let artwork = ArtworkUi {
            store: Rc::new(RefCell::new(Some(images))),
            layers: layers.clone(),
            pictures: Rc::default(),
            output,
            last_layer: Rc::default(),
            chooser_owners: Rc::default(),
            selected_target: Rc::new(Cell::new(ArtworkTarget::Keypad(1))),
            text_editor: Rc::default(),
            info: Rc::default(),
        };
        let window = ApplicationWindow::builder()
            .default_width(1100)
            .default_height(900)
            .build();
        install_style(&window);
        Self {
            root,
            layers,
            artwork,
            window,
        }
    }

    /// The window over this store, with its commands queued for the test to read and its
    /// pictures for the device queued too.
    fn open(
        &mut self,
    ) -> (
        MonitorWidgets,
        mpsc::Receiver<LayerCommand>,
        mpsc::Receiver<ArtworkCommand>,
    ) {
        let (hardware_sender, hardware) = mpsc::channel();
        self.artwork.output = hardware_sender;
        let (commands, requests) = mpsc::channel();
        let widgets = build_widgets(
            self.window.clone(),
            self.layers.clone(),
            self.artwork.clone(),
            commands,
        );
        self.window.set_child(Some(&widgets.root));
        self.window.present();
        wait_for_frame(&self.window);
        (widgets, requests, hardware)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.window.destroy();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// Type the named event `text` on key 1 and leave it waiting: it is saved when the field is
/// left, which `commit_edits` stands for.
fn type_into_key_one(widgets: &MonitorWidgets, layers: &Rc<RefCell<LayerStore>>, text: &str) {
    let ui = &widgets.binding_ui;
    // Nothing but the test ends the wait.
    ui.autosave.set_pause(Duration::from_secs(600));
    ui.select_control(ControlKind::Button, Some(1), true)
        .unwrap();
    ui.load_selected_binding(layers);
    ui.action_picker.set_selected(4);
    ui.text_entry.set_text(text);
}

fn weather_position() -> u32 {
    u32::try_from(
        InfoSource::ALL
            .iter()
            .position(|source| *source == InfoSource::Weather)
            .unwrap(),
    )
    .unwrap()
}

/// Wait until the toast shows a result, subscribing before the caller triggers it.
fn wait_for_toast(toast: &ui::Toast, trigger: impl FnOnce()) {
    let loop_ = glib::MainLoop::new(None, false);
    let arrived = Rc::new(Cell::new(false));
    let received = arrived.clone();
    let done = loop_.clone();
    toast.root.set_reveal_child(false);
    let signal = toast.root.connect_reveal_child_notify(move |root| {
        if root.reveals_child() {
            received.set(true);
            done.quit();
        }
    });
    let timed_out = Rc::new(Cell::new(false));
    let flag = timed_out.clone();
    let done = loop_.clone();
    let timeout = glib::timeout_add_local_once(Duration::from_secs(5), move || {
        flag.set(true);
        done.quit();
    });
    trigger();
    if !arrived.get() {
        loop_.run();
    }
    toast.root.disconnect(signal);
    if !timed_out.get() {
        timeout.remove();
    }
    assert!(arrived.get(), "the save result did not reach the toast");
}

#[test]
fn an_edit_that_fails_midway_leaves_store_organization_weather_and_device_unchanged() {
    run_gtk_test(assert_an_edit_that_fails_midway_changes_nothing);
}

fn assert_an_edit_that_fails_midway_changes_nothing() {
    if !init_gtk_for_test() {
        return;
    }
    let mut fixture = Fixture::new("midway", |_| {});
    let (widgets, requests, hardware) = fixture.open();
    let layers = fixture.layers.clone();
    let ui = &widgets.binding_ui;
    let runtime = &widgets.feature_runtime;
    ui.autosave.set_pause(Duration::from_secs(600));
    ui.select_control(ControlKind::Button, Some(1), true)
        .unwrap();
    ui.load_selected_binding(&layers);
    // The page to return to goes away behind the form's back: the form cannot be saved, and
    // says so inline.
    layers.borrow_mut().remove("Studio").unwrap();
    let before = held(&layers);
    while requests.try_recv().is_ok() {}
    drained(&hardware);
    // The name is typed last: without it, none of the choices is a complete form yet.
    ui.action_picker.set_selected(4);
    ui.return_toggle.set_active(true);
    select_string(&ui.return_model, &ui.return_target, "Studio");
    ui.info_toggle.set_active(true);
    ui.info_kind.set_selected(0);
    ui.info_source.set_selected(weather_position());
    ui.info_location.set_text("Madrid");
    ui.text_entry.set_text("midway");
    commit_edits(ui);
    assert_eq!(held(&layers), before, "nothing of the edit stays");
    assert!(requests.try_recv().is_err(), "nothing is queued to save");
    let line = ui.autosave.status().text();
    assert!(line.starts_with("Not saved yet: "), "{line}");
    assert!(line.contains("unknown return page"), "{line}");

    // The page comes back, but the weather location cannot be written: the edit fails after its
    // first step.
    layers.borrow_mut().create("Studio").unwrap();
    let blocked = layers.borrow().root().join("info.json.tmp");
    std::fs::create_dir(&blocked).unwrap();
    let store = held(&layers);
    let organization = format!("{:?}", runtime.organization_snapshot());
    let location = layers.borrow().root().join("info.json");
    drained(&hardware);
    // A form that was incomplete is read again when the user changes something in it.
    let retype = || {
        ui.info_location.set_text("Madri");
        ui.info_location.set_text("Madrid");
        commit_edits(ui);
    };

    retype();

    assert_eq!(
        layers.borrow().binding("Base", &Trigger::KeyPress(1)),
        None,
        "the first step of the edit must not stay"
    );
    assert_eq!(held(&layers), store, "the store is unchanged");
    assert_eq!(
        format!("{:?}", runtime.organization_snapshot()),
        organization,
        "the organization is unchanged"
    );
    assert!(!location.exists(), "the weather location is unchanged");
    assert!(requests.try_recv().is_err(), "nothing is queued to save");
    assert_eq!(drained(&hardware), 0, "the device runs what it ran");
    assert!(ui.status.text().contains("Could not save binding"));
    assert!(ui.status.text().contains("weather location was not saved"));
    assert!(widgets.toast.tone.has_css_class("feedback-error"));
    assert!(ui.is_dirty(), "the form does not claim it is saved");

    // Once the cause is gone the same form saves, whole.
    std::fs::remove_dir(&blocked).unwrap();
    retype();
    assert_eq!(
        layers.borrow().binding("Base", &Trigger::KeyPress(1)),
        Some(emit("midway"))
    );
    assert_eq!(
        layers.borrow().page_return("Base", &Trigger::KeyPress(1)),
        Some(PageReturn {
            layer: "Studio".into(),
            seconds: 60
        })
    );
    assert_eq!(
        layers
            .borrow()
            .display_binding("Base", &Trigger::KeyPress(1)),
        Some(DisplayBinding::Source(InfoSource::Weather))
    );
    assert_eq!(
        sdeck_plus::info::load_location(layers.borrow().root()).as_deref(),
        Some("Madrid")
    );
    assert!(matches!(
        requests.try_recv(),
        Ok(LayerCommand::SaveBinding(..))
    ));
    assert!(!ui.is_dirty());
}

#[test]
fn a_save_is_refused_while_an_import_or_a_key_swap_runs() {
    run_gtk_test(assert_a_save_is_refused_while_an_import_or_a_key_swap_runs);
}

fn assert_a_save_is_refused_while_an_import_or_a_key_swap_runs() {
    if !init_gtk_for_test() {
        return;
    }
    let mut fixture = Fixture::new("guards", |_| {});
    let (widgets, requests, hardware) = fixture.open();
    let layers = fixture.layers.clone();
    let ui = &widgets.binding_ui;
    let runtime = &widgets.feature_runtime;
    let store = held(&layers);
    let queued = || {
        requests
            .try_iter()
            .filter(|command| matches!(command, LayerCommand::SaveBinding(..)))
            .count()
    };

    runtime.import_configuration(fixture.root.join("bundle.sdeck-plus.json"));
    while requests.try_recv().is_ok() {}
    drained(&hardware);
    type_into_key_one(&widgets, &layers, "guarded");
    commit_edits(ui);
    assert_eq!(
        queued(),
        0,
        "an import replaces the stores: nothing is saved"
    );
    assert_eq!(held(&layers), store);
    assert!(ui.status.text().contains("import is in progress"));
    // The edit waits, and the line under the form says so.
    assert_eq!(
        ui.autosave.status().text(),
        "Not saved yet: an import is running. Your edit saves when it ends."
    );
    assert!(ui.is_dirty());
    assert_eq!(drained(&hardware), 0, "the device runs what it ran");
    // The same refusal for a caller that edited the store itself.
    let mut edited = layers.borrow().clone();
    edited
        .bind("Base", Trigger::KeyPress(2), emit("elsewhere"))
        .unwrap();
    assert!(!runtime.save_binding(edited));
    assert_eq!(queued(), 0);
    assert!(runtime.status.text().is_empty() || !runtime.status.text().contains("saved"));
    runtime.complete_configuration_import(&fixture.root, Err("test".into()));
    assert_eq!(queued(), 1, "the edit held back saves once the import ends");
    assert_eq!(
        layers.borrow().binding("Base", &Trigger::KeyPress(1)),
        Some(emit("guarded"))
    );

    assert!(runtime.swap_keys("Base", 1, 2));
    while requests.try_recv().is_ok() {}
    type_into_key_one(&widgets, &layers, "guarded again");
    let store = held(&layers);
    commit_edits(ui);
    assert_eq!(
        queued(),
        0,
        "a key swap writes the stores: nothing is saved"
    );
    assert_eq!(held(&layers), store);
    assert!(ui.status.text().contains("key swap is in progress"));
    assert!(ui.is_dirty());
    runtime.complete_key_swap("Base", 1, 2, Err("test".into()));
    assert_eq!(queued(), 1, "saving works again once it finishes");
    assert_eq!(
        layers.borrow().binding("Base", &Trigger::KeyPress(1)),
        Some(emit("guarded again"))
    );
}

#[test]
fn a_failed_write_is_named_taken_back_and_leaves_the_form_unsaved() {
    run_gtk_test(assert_a_failed_write_is_named_taken_back_and_leaves_the_form_unsaved);
}

fn assert_a_failed_write_is_named_taken_back_and_leaves_the_form_unsaved() {
    if !init_gtk_for_test() {
        return;
    }
    let mut fixture = Fixture::new("write", |_| {});
    let layers = fixture.layers.clone();
    let (commands, requests) = mpsc::channel();
    let (output, events) = mpsc::channel();
    let (hardware_sender, hardware) = mpsc::channel();
    fixture.artwork.output = hardware_sender;
    let widgets = build_widgets(
        fixture.window.clone(),
        layers.clone(),
        fixture.artwork.clone(),
        commands.clone(),
    );
    let ui = widgets.binding_ui.clone();
    let toast = widgets.toast.clone();
    let viewport = widgets.root.clone();
    fixture.window.set_child(Some(&toast.wrap(&viewport)));
    let (device, _device_requests) = mpsc::channel();
    widgets.feature_runtime.configure(
        sdeck_plus::organization::Organization::open_at(layers.borrow().root(), &layers.borrow()),
        Ok(sdeck_plus::obs::ObsConfig::default()),
        device,
        output.clone(),
    );
    type_into_key_one(&widgets, &layers, "will fail");
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let worker_output = output.clone();
    let worker = thread::spawn(move || feature_runtime::run_worker(requests, worker_output, stop));
    let polling = start_event_updates(
        widgets,
        events,
        layers.clone(),
        fixture.artwork.clone(),
        commands.clone(),
        output,
    );
    fixture.window.present();
    wait_for_frame(&fixture.window);
    drained(&hardware);
    let path = layers.borrow().root().join("layers.conf");
    std::fs::create_dir(&path).unwrap();
    std::fs::write(path.join("sentinel"), b"keep").unwrap();

    wait_for_toast(&toast, || commit_edits(&ui));

    assert!(toast.tone.has_css_class("feedback-error"));
    let message = ui.status.text().to_string();
    assert!(message.starts_with("Could not save binding: "), "{message}");
    assert!(message.contains("Key 1"), "names the control: {message}");
    assert!(message.contains("keeps its previous settings"), "{message}");
    assert_eq!(
        layers.borrow().binding("Base", &Trigger::KeyPress(1)),
        None,
        "memory must not run ahead of the disk"
    );
    assert!(ui.is_dirty(), "the form does not claim it is saved");
    assert_eq!(ui.text_entry.text(), "will fail", "the typed edit is kept");
    assert_eq!(std::fs::read(path.join("sentinel")).unwrap(), b"keep");
    assert!(
        drained(&hardware) > 0,
        "the device is shown the old binding"
    );

    // The closing write is refused too; only then is the disk put back.
    let status = ui.status.clone();
    model_session_tests::wait_until("the closing write", move || {
        status.text().contains("disk still refuses")
    });
    // With the disk back, editing the field again saves, and it reads as saved.
    std::fs::remove_dir_all(&path).unwrap();
    ui.text_entry.set_text("will fai");
    ui.text_entry.set_text("will fail");
    wait_for_toast(&toast, || commit_edits(&ui));
    assert!(!toast.tone.has_css_class("feedback-error"));
    assert!(!ui.is_dirty());
    let reopened = LayerStore::open_at(layers.borrow().root()).unwrap();
    assert_eq!(
        reopened.binding("Base", &Trigger::KeyPress(1)),
        Some(emit("will fail"))
    );

    commands.send(LayerCommand::Shutdown).unwrap();
    worker.join().unwrap();
    polling.remove();
}

#[test]
fn each_answer_is_matched_to_its_edit_and_a_later_edit_of_the_control_is_never_overwritten() {
    run_gtk_test(assert_each_answer_is_matched_to_its_edit);
}

fn assert_each_answer_is_matched_to_its_edit() {
    use feature_runtime::SaveOutcome;
    if !init_gtk_for_test() {
        return;
    }
    let mut fixture = Fixture::new("answers", |_| {});
    let (widgets, requests, _hardware) = fixture.open();
    let layers = fixture.layers.clone();
    let runtime = &widgets.feature_runtime;
    let edit = |control, number, trigger: Trigger, text: &str| {
        runtime
            .commit_binding_edit("Base", control, number, |store| {
                store.set_binding("Base", &trigger, emit(text), None, None)
            })
            .unwrap()
            .1
    };

    // Two writes queued; the first fails, the second succeeds.
    let first = edit(ControlKind::Button, 1, Trigger::KeyPress(1), "one");
    let second = edit(ControlKind::Button, 2, Trigger::KeyPress(2), "two");
    assert_ne!(first, second);
    while requests.try_recv().is_ok() {}
    let report = runtime.finish_binding_save(Err("disk full".into()));
    assert_eq!(report.id, Some(first));
    assert_eq!(
        report.control,
        Some(("Base".into(), ControlKind::Button, 1))
    );
    assert_eq!(report.outcome, SaveOutcome::RolledBack);
    assert_eq!(
        report.message(),
        (
            "Could not save binding: disk full. Key 1 keeps its previous settings.".into(),
            true
        )
    );
    assert_eq!(layers.borrow().binding("Base", &Trigger::KeyPress(1)), None);
    assert_eq!(
        layers.borrow().binding("Base", &Trigger::KeyPress(2)),
        Some(emit("two")),
        "another control's edit stays"
    );
    assert!(requests.try_recv().is_err(), "a write is still waiting");
    // The second write was queued after the first, so it saved the first edit too: once it has
    // answered, a closing write of the final state follows it.
    let report = runtime.finish_binding_save(Ok(()));
    assert_eq!(report.id, Some(second));
    assert_eq!(report.outcome, SaveOutcome::Saved);
    assert_eq!(
        report.message(),
        ("Binding saved successfully.".into(), false)
    );
    let Ok(LayerCommand::Reconcile { store: closing, .. }) = requests.try_recv() else {
        panic!("a closing write follows the last answer");
    };
    assert_eq!(closing.binding("Base", &Trigger::KeyPress(1)), None);
    assert_eq!(
        closing.binding("Base", &Trigger::KeyPress(2)),
        Some(emit("two"))
    );
    let report = runtime.closing_save_answered(Ok(()), Vec::new(), None);
    assert_eq!(report.outcome, SaveOutcome::Settled);
    assert_eq!(
        report.message(),
        (
            "Could not save binding: disk full. Key 1 keeps its previous settings.".into(),
            true
        )
    );

    // A failure for a control edited again since is not taken back over the newer edit.
    let third = edit(ControlKind::Button, 3, Trigger::KeyPress(3), "three");
    let fourth = edit(ControlKind::Button, 3, Trigger::KeyPress(3), "three again");
    let report = runtime.finish_binding_save(Err("disk full".into()));
    assert_eq!(report.id, Some(third));
    assert_eq!(report.outcome, SaveOutcome::Unsaved);
    assert!(report
        .message()
        .0
        .ends_with("The change to Key 3 is active but not saved to disk."));
    assert_eq!(
        layers.borrow().binding("Base", &Trigger::KeyPress(3)),
        Some(emit("three again"))
    );
    assert_eq!(
        runtime.finish_binding_save(Ok(())).id,
        Some(fourth),
        "answers come in the order the writes were queued"
    );
    runtime.closing_save_answered(Ok(()), Vec::new(), None);
    // An answer nobody queued through the runtime still reports, without a control.
    let report = runtime.finish_binding_save(Err("disk full".into()));
    assert_eq!(report.id, None);
    assert_eq!(report.outcome, SaveOutcome::Unsaved);
    assert!(report
        .message()
        .0
        .ends_with("The change is active but not saved to disk."));
}

#[test]
fn saving_a_key_keeps_the_rows_this_build_cannot_read() {
    run_gtk_test(assert_saving_a_key_keeps_the_rows_this_build_cannot_read);
}

fn assert_saving_a_key_keeps_the_rows_this_build_cannot_read() {
    if !init_gtk_for_test() {
        return;
    }
    const BASE: &str = "42617365";
    let rows = [
        format!("info\t{BASE}\tk:1\tfuture-source"),
        format!("binding\t{BASE}\tpedal:2\tcommand:72756e"),
    ];
    let file = format!(
        "streamdeck-layers-v1\nactive\t{BASE}\nlayer\t{BASE}\nbinding\t{BASE}\tk:1\tcommand:72756e\n{}\n",
        rows.join("\n")
    );
    let mut fixture = Fixture::new("kept", |root| {
        std::fs::write(root.join("layers.conf"), &file).unwrap();
    });
    let (widgets, requests, _hardware) = fixture.open();
    let layers = fixture.layers.clone();
    type_into_key_one(&widgets, &layers, "edited");
    while requests.try_recv().is_ok() {}

    commit_edits(&widgets.binding_ui);

    let Ok(LayerCommand::SaveBinding(snapshot, _)) = requests.try_recv() else {
        panic!("a save is queued");
    };
    snapshot.persist().unwrap();
    let saved = std::fs::read_to_string(snapshot.root().join("layers.conf")).unwrap();
    for row in &rows {
        assert!(
            saved.lines().any(|line| line == row),
            "kept row lost: {row}"
        );
    }
    assert!(saved.contains(&format!("binding\t{BASE}\tk:1\temit:656469746564\n")));
}
// Append to src/tests/control_edit_tests.rs. They cover S4 and S5 (B1-B3) and fail at 5c944be.

/// Run the real layer worker over `commands` and give each save answer back to the runtime.
fn answer_writes(runtime: &feature_runtime::FeatureRuntime, commands: Vec<LayerCommand>) {
    let (sender, receiver) = mpsc::channel();
    let (output, events) = mpsc::channel();
    commands
        .into_iter()
        .for_each(|command| sender.send(command).unwrap());
    drop(sender);
    feature_runtime::run_worker(receiver, output, std::sync::Arc::default());
    for event in events.try_iter() {
        if let MonitorEvent::BindingSaveResult(result) = event {
            runtime.finish_binding_save(result);
        }
    }
}

/// S4/S5: after failed writes, memory and disk agree. `second` is the key of a second edit
/// queued behind the first; `blocked` is the file whose write fails, restored before any
/// corrective write runs.
fn assert_memory_matches_disk(tag: &str, blocked: &str, second: Option<u8>) {
    let mut fixture = Fixture::new(tag, |_| {});
    let (widgets, requests, _hardware) = fixture.open();
    let layers = fixture.layers.clone();
    let runtime = &widgets.feature_runtime;
    let root = layers.borrow().root().to_path_buf();
    layers.borrow().persist().unwrap();
    let (device, _device) = mpsc::channel();
    let (output, _events) = mpsc::channel();
    runtime.configure(
        sdeck_plus::organization::Organization::open_at(&root, &layers.borrow()),
        Ok(sdeck_plus::obs::ObsConfig::default()),
        device,
        output,
    );
    while requests.try_recv().is_ok() {}
    let commit = |key: u8, text: &str| {
        runtime
            .commit_binding_edit("Base", ControlKind::Button, key, |store| {
                store.set_binding("Base", &Trigger::KeyPress(key), emit(text), None, None)
            })
            .unwrap();
    };
    commit(1, "A");
    if let Some(key) = second {
        commit(key, "B");
    }
    let path = root.join(blocked);
    let previous = std::fs::read(&path).ok();
    let _ = std::fs::remove_file(&path);
    std::fs::create_dir(&path).unwrap();
    std::fs::write(path.join("sentinel"), b"keep").unwrap();
    answer_writes(runtime, requests.try_iter().collect());
    std::fs::remove_dir_all(&path).unwrap();
    if let Some(previous) = previous {
        std::fs::write(&path, previous).unwrap();
    }
    answer_writes(runtime, requests.try_iter().collect());
    let reopened = LayerStore::open_at(&root).unwrap();
    for key in [1, second.unwrap_or(1)] {
        let trigger = Trigger::KeyPress(key);
        assert_eq!(
            layers.borrow().binding("Base", &trigger),
            reopened.binding("Base", &trigger),
            "key {key}: memory and disk differ"
        );
    }
}

#[test]
fn two_failed_writes_of_one_control_leave_memory_and_disk_equal() {
    run_gtk_test(|| {
        if init_gtk_for_test() {
            assert_memory_matches_disk("twice", "layers.conf", Some(1));
        }
    });
}

#[test]
fn a_disk_that_recovers_before_the_corrective_write_matches_memory() {
    run_gtk_test(|| {
        if init_gtk_for_test() {
            assert_memory_matches_disk("recovers", "layers.conf", Some(2));
        }
    });
}

#[test]
fn a_failed_organization_write_leaves_memory_and_disk_equal() {
    run_gtk_test(|| {
        if init_gtk_for_test() {
            assert_memory_matches_disk("organization", "organization.json", None);
        }
    });
}
