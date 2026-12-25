use super::*;
use gtk::glib::translate::IntoGlib;
use sdeck_plus::{button_text::ButtonText, organization::Organization};
use std::path::Path;

fn hex(text: &str) -> String {
    text.bytes().map(|byte| format!("{byte:02x}")).collect()
}

fn collect_menu_buttons(widget: &gtk::Widget, buttons: &mut Vec<Button>) {
    if let Some(button) = widget.downcast_ref::<Button>() {
        buttons.push(button.clone());
    }
    let mut child = widget.first_child();
    while let Some(widget) = child {
        collect_menu_buttons(&widget, buttons);
        child = widget.next_sibling();
    }
}

/// A menu row's caption: its first label.
fn row_caption(row: &Button) -> String {
    super::preview_model_tests::descendants_of::<Label>(row.upcast_ref())
        .first()
        .map(|label| label.text().to_string())
        .unwrap_or_default()
}

#[test]
fn menu_transfers_configuration_and_reloads_without_running_actions() {
    run_gtk_test(assert_menu_transfers_configuration_and_reloads_without_running_actions);
}

fn assert_menu_transfers_configuration_and_reloads_without_running_actions() {
    if !init_gtk_for_test() {
        assert!(
            std::env::var_os("DISPLAY").is_none() && std::env::var_os("WAYLAND_DISPLAY").is_none(),
            "GTK initialization failed despite an advertised display"
        );
        return;
    }
    gtk::Settings::default()
        .unwrap()
        .set_gtk_enable_animations(false);
    let (sandbox, _, _, source) = artwork_fixture("configuration-transfer");
    let root = sandbox.join("data");
    let mut store = LayerStore::open_at(&root).unwrap();
    store.create("Studio").unwrap();
    let original = Action::Command("printf 'must not execute during import'".into());
    store
        .bind("Base", Trigger::KeyPress(1), original.clone())
        .unwrap();
    let mut organization = Organization::open_at(&root, &store).unwrap();
    organization
        .create_named_page(&mut store, "Imported page")
        .unwrap();
    store.select("Base");
    store.persist().unwrap();
    organization.persist().unwrap();
    let mut images = ArtworkStore::open_at_for_layer(&root, Some("Base")).unwrap();
    let image_path = images
        .assign_in_layer("Base", ArtworkTarget::Keypad(1), &source)
        .unwrap();
    let text = ButtonText {
        text: "Imported text".into(),
        ..ButtonText::default()
    };
    images
        .set_button_text_in_layer("Base", ArtworkTarget::Keypad(1), text.clone())
        .unwrap();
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
    let window = ApplicationWindow::builder()
        .default_width(1000)
        .default_height(950)
        .build();
    install_style(&window);
    let widgets = build_widgets(
        window.clone(),
        layers.clone(),
        artwork.clone(),
        commands.clone(),
    );
    let stage = gtk::Fixed::new();
    widgets.root.set_size_request(1000, 950);
    stage.put(&widgets.root, 0.0, 0.0);
    window.set_child(Some(&stage));
    window.present();
    wait_for_frame(&window);
    let runtime = &widgets.feature_runtime;
    // A binding of a kind this build cannot read (a newer build's plugin) must not make the
    // reload fail, and must stay in layers.conf untouched.
    let unknown = format!(
        "binding\t{}\tk:8\tfeature-v1:{}",
        hex("Base"),
        hex(r#"{"FutureKind":{"plugin_id":"x","action_id":"y","settings":{}}}"#)
    );
    let mut stored = std::fs::read_to_string(root.join("layers.conf")).unwrap();
    stored.push_str(&unknown);
    stored.push('\n');
    std::fs::write(root.join("layers.conf"), stored).unwrap();
    assert!(runtime.complete_configuration_import(&root, Ok(None)));
    assert!(!layers.borrow().layers()["Base"]
        .bindings
        .contains_key(&Trigger::KeyPress(8)));
    layers.borrow().persist().unwrap();
    assert!(std::fs::read_to_string(root.join("layers.conf"))
        .unwrap()
        .lines()
        .any(|line| line == unknown));
    let menu = &widgets._configuration_menu;
    let panel = menu.button().popover().unwrap();
    menu.button().popup();
    wait_for_frame(&panel);
    let mut entries = Vec::new();
    collect_menu_buttons(panel.upcast_ref(), &mut entries);
    let captions: Vec<_> = entries.iter().map(row_caption).collect();
    assert_eq!(
        captions,
        [
            "Help",
            "Updates",
            "Import configuration\u{2026}",
            "Export configuration\u{2026}"
        ]
    );
    menu.button().popdown();
    let click = |caption: &str| {
        entries
            .iter()
            .find(|button| row_caption(button) == caption)
            .unwrap()
            .emit_clicked();
    };
    let capture = |name: &str, widget: &gtk::Widget| {
        if let Some(directory) = std::env::var_os("STREAMDECK_CONFIG_QA_DIR") {
            std::fs::create_dir_all(&directory).unwrap();
            wait_for_frame(widget);
            rendered_texture(&window, widget)
                .save_to_png(std::path::Path::new(&directory).join(format!("{name}.png")))
                .unwrap();
        }
    };
    let capture_themes = |name: &str, widget: &gtk::Widget| {
        if std::env::var_os("STREAMDECK_CONFIG_QA_DIR").is_none() {
            return;
        }
        let settings = gtk::Settings::default().unwrap();
        let previous = settings.is_gtk_application_prefer_dark_theme();
        for (theme, dark) in [("light", false), ("dark", true)] {
            settings.set_gtk_application_prefer_dark_theme(dark);
            capture(&format!("{name}-{theme}"), widget);
        }
        settings.set_gtk_application_prefer_dark_theme(previous);
    };
    for (name, width) in [("wide", 1000), ("compact", 941)] {
        widgets.root.set_size_request(width, 950);
        window.set_default_size(width, 950);
        wait_for_frame(&window);
        capture_themes(&format!("window-{name}"), widgets.root.upcast_ref());
        menu.button().popup();
        capture_themes(&format!("menu-{name}"), panel.upcast_ref());
        menu.button().popdown();
    }
    // Help and Updates are pages of the menu's popover, not windows.
    let heading = || {
        super::preview_model_tests::descendants_of::<Label>(panel.upcast_ref())
            .into_iter()
            .find(|label| label.is_mapped() && label.has_css_class("overlay-title"))
            .map(|label| label.text().to_string())
    };
    click("Help");
    wait_for_frame(&panel);
    let help = menu.help_for_test();
    assert!(panel.is_visible() && help.is_mapped());
    assert_eq!(heading().as_deref(), Some("Setup help"));
    capture_themes("help", panel.upcast_ref());
    menu.button().popdown();
    assert!(!panel.is_visible() && !help.is_mapped());
    click("Updates");
    wait_for_frame(&panel);
    assert!(panel.is_visible() && !help.is_mapped());
    assert_eq!(heading().as_deref(), Some("Updates"));
    capture_themes("updates", panel.upcast_ref());
    menu.button().popdown();
    assert!(!panel.is_visible());
    for import in [true, false] {
        let chooser = menu.chooser_for_test(import).unwrap();
        assert!(chooser.is_modal());
        assert_eq!(
            chooser.action(),
            if import {
                FileChooserAction::Open
            } else {
                FileChooserAction::Save
            }
        );
        assert_eq!(chooser.filters().n_items(), 1);
        chooser.emit_by_name::<()>("response", &[&ResponseType::Cancel.into_glib()]);
    }
    // Subscribe before sending work. The bounded channel receive is the completion signal.
    while requests.try_recv().is_ok() {}
    let (events, completed) = mpsc::channel();
    let worker = thread::spawn(move || {
        feature_runtime::run_worker(requests, events, Default::default());
    });
    let bundle = sandbox.join("configuration.sdeck-plus.json");
    menu.select_path_for_test(false, bundle.clone());
    assert!(!widgets.root.is_sensitive());
    let MonitorEvent::ConfigurationExportResult { path, result } =
        completed.recv_timeout(Duration::from_secs(10)).unwrap()
    else {
        panic!("expected completed export");
    };
    assert!(result.is_ok(), "{result:?}");
    runtime.complete_configuration_export(&path, result);
    assert!(widgets.root.is_sensitive());
    assert!(bundle.is_file());
    let exported: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&bundle).unwrap()).unwrap();
    assert_eq!(exported["version"], 5);
    assert!(exported["files"]
        .as_array()
        .unwrap()
        .iter()
        .all(|entry| !entry["path"].as_str().unwrap().contains('/')));

    layers
        .borrow_mut()
        .bind("Base", Trigger::KeyPress(1), Action::None)
        .unwrap();
    layers.borrow_mut().create("Temporary").unwrap();
    layers.borrow().persist().unwrap();
    let mut changed = Organization::open_at(&root, &layers.borrow()).unwrap();
    changed.sync(&layers.borrow());
    changed.persist().unwrap();
    artwork
        .store
        .borrow_mut()
        .as_mut()
        .unwrap()
        .clear_in_layer("Base", ArtworkTarget::Keypad(1))
        .unwrap();
    // Referenced images must remain available locally when restoring a snapshot.
    std::fs::copy(&source, &image_path).unwrap();
    assert!(runtime.complete_configuration_import(&root, Ok(None)));

    menu.select_path_for_test(true, bundle.clone());
    let confirmation = menu.confirmation_for_test().unwrap();
    // The cancel button shows its keyboard hint.
    let mut hints = Vec::new();
    let mut stack = vec![confirmation.clone().upcast::<gtk::Widget>()];
    while let Some(widget) = stack.pop() {
        if widget.has_css_class("key-hint") {
            hints.push(widget.clone());
        }
        let mut child = widget.first_child();
        while let Some(current) = child {
            stack.push(current.clone());
            child = current.next_sibling();
        }
    }
    assert_eq!(hints.len(), 1, "the import dialog's Cancel shows Esc");
    capture_themes("import-confirmation", confirmation.upcast_ref());
    confirmation.response(ResponseType::Cancel);
    assert!(completed.try_recv().is_err());
    assert!(layers.borrow().layers().contains_key("Temporary"));
    menu.select_path_for_test(true, bundle.clone());
    menu.confirmation_for_test()
        .unwrap()
        .response(ResponseType::Accept);
    assert!(!widgets.root.is_sensitive());
    runtime.execute(
        "must-stay-inert".into(),
        Action::Feature(sdeck_plus::features::FeatureAction::Timer { seconds: 60 }),
    );
    assert!(
        !runtime.timer_active(),
        "physical actions must stay blocked during import"
    );
    let MonitorEvent::ConfigurationImportResult {
        root: imported_root,
        result,
    } = completed.recv_timeout(Duration::from_secs(10)).unwrap()
    else {
        panic!("expected completed import");
    };
    let backup = result.as_ref().unwrap().as_ref().unwrap().clone();
    assert!(backup.join("layers.conf").is_file());
    while hardware.try_recv().is_ok() {}
    assert!(runtime.complete_configuration_import(&imported_root, result));
    assert!(widgets.root.is_sensitive());
    assert!(!layers.borrow().layers().contains_key("Temporary"));
    assert_eq!(
        layers.borrow().layers()["Base"].bindings[&Trigger::KeyPress(1)],
        original
    );
    assert_eq!(
        artwork
            .store
            .borrow()
            .as_ref()
            .unwrap()
            .button_text_in_layer("Base", ArtworkTarget::Keypad(1)),
        Some(&text),
    );
    assert!(artwork
        .store
        .borrow()
        .as_ref()
        .unwrap()
        .assigned_path_in_layer("Base", ArtworkTarget::Keypad(1))
        .unwrap()
        .is_file());
    assert!(hardware
        .try_iter()
        .any(|command| matches!(command, ArtworkCommand::Replace(_))));
    key_button(&widgets.key_labels[1]).emit_clicked();
    assert_eq!(widgets.binding_ui.action_kind(), ActionKind::None);
    capture_themes("imported", widgets.root.upcast_ref());

    let before = std::fs::read(root.join("layers.conf")).unwrap();
    let bad = sandbox.join("invalid.sdeck-plus.json");
    std::fs::write(&bad, b"invalid archive").unwrap();
    menu.select_path_for_test(true, bad);
    menu.confirmation_for_test()
        .unwrap()
        .response(ResponseType::Accept);
    let MonitorEvent::ConfigurationImportResult {
        root: imported_root,
        result,
    } = completed.recv_timeout(Duration::from_secs(10)).unwrap()
    else {
        panic!("expected failed import");
    };
    assert!(result.is_err());
    assert!(!runtime.complete_configuration_import(&imported_root, result));
    assert!(widgets.root.is_sensitive());
    assert!(
        runtime.status.is_visible(),
        "import failures must be visible in the window"
    );
    assert_eq!(std::fs::read(root.join("layers.conf")).unwrap(), before);
    capture_themes("import-error", widgets.root.upcast_ref());
    commands.send(LayerCommand::Shutdown).unwrap();
    worker.join().unwrap();
    window.destroy();
    std::fs::remove_dir_all(sandbox).unwrap();
}

/// Inventory row 53: while a configuration moves, the window says why it does not respond, and
/// stops saying it when the window answers again.
#[test]
fn a_banner_says_why_the_window_waits_for_a_configuration() {
    run_gtk_test(|| {
        let Some(harness) = super::model_session_tests::start("transfer-banner", |_| {}) else {
            return;
        };
        let runtime = harness.session.runtime();
        let window = harness.window.clone();
        let banner = move || banner_words(window.upcast_ref());
        let waits = |title: &str| {
            Some(vec![
                title.to_owned(),
                "The window waits until it finishes.".to_owned(),
            ])
        };
        assert_eq!(banner(), None);
        let data = harness.root(&sdeck_plus::device_model::PLUS);
        let bundle = data.with_file_name("out.sdeck-plus.json");
        runtime.export_configuration(bundle.clone());
        assert!(!runtime.editing_enabled(), "the window waits");
        assert_eq!(banner(), waits("Exporting configuration..."));
        let exported = runtime.clone();
        super::model_session_tests::wait_until("the export", move || {
            exported
                .status
                .text()
                .starts_with("Configuration exported to")
        });
        assert!(runtime.editing_enabled());
        assert_eq!(banner(), None);

        if let Some(directory) = std::env::var_os("STREAMDECK_CONFIG_QA_DIR") {
            capture_waiting_window(&harness.window, &runtime, Path::new(&directory));
        }

        runtime.import_configuration(data.with_file_name("missing.sdeck-plus.json"));
        assert_eq!(banner(), waits("Importing configuration..."));
        let refused = runtime.clone();
        super::model_session_tests::wait_until("the refusal", move || {
            refused
                .status
                .text()
                .starts_with("Could not import configuration")
        });
        assert!(runtime.editing_enabled());
        assert_eq!(banner(), None);

        // Installed but unreadable: the window stays blocked and says to restart. Nothing is
        // left to wait for.
        let broken = data.with_file_name("broken");
        std::fs::create_dir_all(&broken).unwrap();
        std::fs::write(broken.join("layers.conf"), "not a store\n").unwrap();
        runtime.import_configuration(bundle);
        assert!(!runtime.complete_configuration_import(&broken, Ok(None)));
        assert!(!runtime.editing_enabled());
        assert_eq!(banner(), None);
    });
}

/// The words of the busy banner on screen: it can be read, so it is not switched off with what
/// waits under it, and its spinner turns.
fn banner_words(window: &gtk::Widget) -> Option<Vec<String>> {
    use super::preview_model_tests::descendants_of;
    let banner = descendants_of::<GtkBox>(window)
        .into_iter()
        .find(|widget| widget.has_css_class("busy-banner") && widget.is_mapped())?;
    assert!(banner.is_sensitive(), "the banner is not greyed out");
    assert!(descendants_of::<gtk::Spinner>(banner.upcast_ref())
        .iter()
        .any(|spinner| spinner.is_visible() && spinner.is_spinning()));
    Some(
        descendants_of::<Label>(banner.upcast_ref())
            .into_iter()
            .filter(|label| label.is_visible())
            .map(|label| label.text().to_string())
            .collect(),
    )
}

/// Opt-in pictures of the waiting window, dark and light. A real transfer is over within a frame,
/// so the state is held by hand.
fn capture_waiting_window(
    window: &ApplicationWindow,
    runtime: &feature_runtime::FeatureRuntime,
    directory: &Path,
) {
    std::fs::create_dir_all(directory).unwrap();
    let banner = runtime.configuration_banner();
    runtime.set_editing_enabled(false);
    banner.set_visible(true);
    let settings = gtk::Settings::default().unwrap();
    let previous = settings.is_gtk_application_prefer_dark_theme();
    for (theme, dark) in [("light", false), ("dark", true)] {
        settings.set_gtk_application_prefer_dark_theme(dark);
        wait_for_frame(window);
        rendered_texture(window, &window.child().unwrap())
            .save_to_png(directory.join(format!("busy-banner-{theme}.png")))
            .unwrap();
    }
    settings.set_gtk_application_prefer_dark_theme(previous);
    banner.set_visible(false);
    runtime.set_editing_enabled(true);
}

/// The one way the window stays switched off after an import: the new files are installed and
/// cannot be read back, so nothing may be written over them. It says to restart, on the status
/// line and in the message that stays until dismissed.
#[test]
fn an_import_that_cannot_be_read_back_says_to_restart_and_stays_switched_off() {
    run_gtk_test(|| {
        super::action_catalog_tests::catalog_fixture(
            "import-unreadable",
            |widgets, layers, requests| {
                let runtime = widgets.feature_runtime.clone();
                let root = layers.borrow().root().to_path_buf();
                runtime.import_configuration(root.join("bundle.sdeck-plus.json"));
                assert!(matches!(
                    requests.try_iter().last(),
                    Some(LayerCommand::ImportConfiguration { .. })
                ));
                // Installed, then not readable: a folder where layers.conf goes.
                std::fs::remove_file(root.join("layers.conf")).unwrap();
                std::fs::create_dir(root.join("layers.conf")).unwrap();
                let surface = EventSurface {
                    status: widgets.status.clone(),
                    connection_detail: widgets.connection_detail.clone(),
                    toast: widgets.toast.clone(),
                    feature_runtime: runtime.clone(),
                    preview: widgets.preview.clone(),
                    touch_status: widgets.touch_status.clone(),
                    artwork: runtime.artwork().clone(),
                    ticks: dial_totals(),
                };
                surface.apply(
                    MonitorEvent::ConfigurationImportResult {
                        root: root.clone(),
                        result: Ok(None),
                    },
                    true,
                );
                wait_for_frame(&widgets.root);
                let message = widgets.toast.label.text();
                assert!(
                    message.starts_with("Configuration imported, but reload failed: ")
                        && message.ends_with(". Restart the application before editing."),
                    "{message}"
                );
                // The message is on screen twice, and stays.
                assert!(widgets.toast.root.reveals_child());
                assert!(widgets.toast.tone.has_css_class("feedback-error"));
                assert!(widgets.toast.dismiss.is_visible());
                let line =
                    super::preview_model_tests::descendants_of::<GtkBox>(widgets.root.upcast_ref())
                        .into_iter()
                        .find(|part| part.has_css_class("status-line-error"))
                        .expect("the status line");
                assert!(line.is_mapped());
                assert!(
                    super::preview_model_tests::descendants_of::<Label>(line.upcast_ref())
                        .iter()
                        .any(|label| label.text() == message)
                );
                // Nothing moves, and nothing can be written over the imported files.
                assert!(!runtime.configuration_banner().is_visible());
                assert!(!widgets.root.is_sensitive());
                assert_eq!(
                    runtime.binding_save_refusal(),
                    Some(feature_runtime::SaveRefusal::RestartNeeded)
                );
            },
        );
    });
}
