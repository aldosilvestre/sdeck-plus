//! Committing an edit from the Inspector all or nothing, refusing it while an import or a key
//! swap runs, and what a failed write leaves behind (odd/tasks/guided-workspace.md T2, S4, S5,
//! S8). Saving never runs an action: every test here queues writes and starts nothing.
use super::action_catalog_tests::collect_catalog_buttons;
use super::*;
use sdeck_plus::{
    info::InfoSource,
    layers::{DisplayBinding, PageReturn},
};

fn emit(text: &str) -> Action {
    Action::Emit(text.into())
}

fn click(widgets: &MonitorWidgets, caption: &str) {
    let mut buttons = Vec::new();
    collect_catalog_buttons(widgets.root.upcast_ref(), &mut buttons);
    buttons
        .iter()
        .find(|button| button_caption(button).as_deref() == Some(caption))
        .unwrap_or_else(|| panic!("{caption} button"))
        .emit_clicked();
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

/// Fill key 1's form with the text action `text`.
fn type_into_key_one(widgets: &MonitorWidgets, layers: &Rc<RefCell<LayerStore>>, text: &str) {
    let ui = &widgets.binding_ui;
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
    type_into_key_one(&widgets, &layers, "midway");
    ui.return_toggle.set_active(true);
    select_string(&ui.return_model, &ui.return_target, "Studio");
    ui.info_toggle.set_active(true);
    ui.info_kind.set_selected(0);
    ui.info_source.set_selected(weather_position());
    ui.info_location.set_text("Madrid");
    // The page to return to goes away behind the form's back: the binding is valid, the return
    // is refused after it, so the edit fails after its first step.
    layers.borrow_mut().remove("Studio").unwrap();
    let store = held(&layers);
    let organization = format!("{:?}", runtime.organization_snapshot());
    let location = layers.borrow().root().join("info.json");
    while requests.try_recv().is_ok() {}
    drained(&hardware);

    click(&widgets, "Save binding");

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
    assert!(ui.status.text().contains("unknown return page"));
    assert!(widgets.toast.tone.has_css_class("feedback-error"));
    assert!(ui.is_dirty(), "the form does not claim it is saved");

    // Once the cause is gone the same form saves, whole.
    layers.borrow_mut().create("Studio").unwrap();
    click(&widgets, "Save binding");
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
    type_into_key_one(&widgets, &layers, "guarded");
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
    click(&widgets, "Save binding");
    assert_eq!(
        queued(),
        0,
        "an import replaces the stores: nothing is saved"
    );
    assert_eq!(held(&layers), store);
    assert!(ui.status.text().contains("import is in progress"));
    assert!(widgets.toast.tone.has_css_class("feedback-error"));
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

    assert!(runtime.swap_keys("Base", 1, 2));
    while requests.try_recv().is_ok() {}
    click(&widgets, "Save binding");
    assert_eq!(
        queued(),
        0,
        "a key swap writes the stores: nothing is saved"
    );
    assert_eq!(held(&layers), store);
    assert!(ui.status.text().contains("key swap is in progress"));
    assert!(ui.is_dirty());
    runtime.complete_key_swap("Base", 1, 2, Err("test".into()));
    while requests.try_recv().is_ok() {}

    click(&widgets, "Save binding");
    assert_eq!(queued(), 1, "saving works again once they finish");
    assert_eq!(
        layers.borrow().binding("Base", &Trigger::KeyPress(1)),
        Some(emit("guarded"))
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
    let mut save = Vec::new();
    collect_catalog_buttons(viewport.upcast_ref(), &mut save);
    let save = save
        .into_iter()
        .find(|button| button_caption(button).as_deref() == Some("Save binding"))
        .unwrap();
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

    wait_for_toast(&toast, || save.emit_clicked());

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

    // With the disk back, the same form saves and reads as saved.
    std::fs::remove_dir_all(&path).unwrap();
    wait_for_toast(&toast, || save.emit_clicked());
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
    // The second write was queued after the first, so it saved the first edit too: a corrective
    // write of the final state follows it.
    let corrective = requests
        .try_iter()
        .filter_map(|command| match command {
            LayerCommand::Persist(store, _) => Some(store),
            _ => None,
        })
        .last()
        .expect("a corrective write is queued behind the pending one");
    assert_eq!(corrective.binding("Base", &Trigger::KeyPress(1)), None);
    assert_eq!(
        corrective.binding("Base", &Trigger::KeyPress(2)),
        Some(emit("two"))
    );
    let report = runtime.finish_binding_save(Ok(()));
    assert_eq!(report.id, Some(second));
    assert_eq!(report.outcome, SaveOutcome::Saved);
    assert_eq!(
        report.message(),
        ("Binding saved successfully.".into(), false)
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

    click(&widgets, "Save binding");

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
