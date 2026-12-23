#[test]
fn button_text_in_step_two_draws_saves_and_stays_with_its_key() {
    run_gtk_test(assert_button_text_in_step_two);
}

fn assert_button_text_in_step_two() {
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
    assert_button_text_editor();
}

fn assert_button_text_editor() {
    use sdeck_plus::button_text::{
        ButtonText, HorizontalAlignment, TextOrientation, VerticalAlignment,
    };
    let (root, mut layers, mut store, source) = artwork_fixture("button-text-editor");
    layers.select("Base");
    let path = store
        .assign_in_layer("Base", ArtworkTarget::Keypad(1), &source)
        .unwrap();
    let layers = Rc::new(RefCell::new(layers));
    let (output, commands) = mpsc::channel();
    let artwork = ArtworkUi {
        store: Rc::new(RefCell::new(Some(store))),
        layers: layers.clone(),
        pictures: Rc::new(RefCell::new(Vec::new())),
        output,
        last_layer: Rc::new(RefCell::new(None)),
        chooser_owners: Rc::new(RefCell::new(Default::default())),
        selected_target: Rc::new(Cell::new(ArtworkTarget::Keypad(1))),
        text_editor: Rc::new(RefCell::new(std::rc::Weak::new())),
        info: Rc::default(),
    };
    let window = ApplicationWindow::builder()
        .default_width(1150)
        .default_height(884)
        .build();
    install_style(&window);
    let (requests, _requests) = mpsc::channel();
    let widgets = build_widgets(window.clone(), layers.clone(), artwork.clone(), requests);
    window.set_child(Some(&widgets.root));
    window.present();
    wait_for_frame(&widgets.root);
    let editor = widgets._text_editor.clone();
    key_button(&widgets.key_labels[0]).emit_clicked();
    let input = descendants_of_class(widgets.root.upcast_ref(), "text-options-input")
        .downcast::<gtk::TextView>()
        .unwrap();
    let typed = |text: &str| input.buffer().set_text(text);
    let stored = |page: &str, key: u8| {
        artwork
            .store
            .borrow()
            .as_ref()
            .unwrap()
            .button_text_in_layer(page, ArtworkTarget::Keypad(key))
            .cloned()
    };
    commands.try_iter().for_each(drop);

    // A draft is drawn on the deck key as the device would, and nothing is sent or saved yet.
    widgets
        .binding_ui
        .autosave
        .set_pause(Duration::from_secs(60));
    typed("Play\nNow");
    let draft = editor.options.value().unwrap();
    assert_key_shows(&artwork, Some(&path), &draft);
    assert!(commands.try_recv().is_err(), "a draft must not reach the device");
    assert!(stored("Base", 1).is_none());

    // Finishing it persists it and sends the same composition to the device.
    widgets.binding_ui.autosave.flush();
    let reloaded = ArtworkStore::open_at_for_layer(root.join("artwork"), Some("Base")).unwrap();
    assert_eq!(
        reloaded.button_text_in_layer("Base", ArtworkTarget::Keypad(1)),
        Some(&draft)
    );
    let sent = commands.try_iter().any(|command| {
        matches!(command, ArtworkCommand::Replace(snapshot) if snapshot.iter().any(|item| {
            matches!(item, ArtworkCommand::ComposeButton { key: 1, path: Some(saved), text }
                if saved == &path && text == &draft)
        }))
    });
    assert!(sent, "the device got the saved text over the key's picture");
    assert_key_shows(&artwork, Some(&path), &draft);

    // Every position, alignment and orientation saves at once and is what the deck draws.
    editor.options.show(Some(&draft));
    let value = ButtonText {
        font_family: "Serif".into(),
        font_size: 30,
        orientation: TextOrientation::Vertical,
        horizontal_alignment: HorizontalAlignment::Right,
        vertical_alignment: VerticalAlignment::Bottom,
        ..draft.clone()
    };
    widgets.binding_ui.autosave.text_edited(
        "Base",
        ArtworkTarget::Keypad(1),
        value.clone(),
        autosave::EditKind::Choice,
    );
    assert_eq!(stored("Base", 1), Some(value.clone()));
    editor.load_context(true);
    assert_eq!(editor.options.value().unwrap(), value);
    assert_key_shows(&artwork, Some(&path), &value);

    // Keys and pages keep their own text; a pending draft goes to its own key.
    key_button(&widgets.key_labels[1]).emit_clicked();
    assert_eq!(editor.options.value().unwrap(), ButtonText::default());
    typed("Second");
    key_button(&widgets.key_labels[0]).emit_clicked();
    assert_eq!(stored("Base", 2).unwrap().text, "Second");
    assert_eq!(editor.options.value().unwrap(), value);
    typed("Last");
    widgets.binding_ui.autosave.flush();
    layers.borrow_mut().select("Studio");
    artwork.refresh(false);
    assert_eq!(editor.options.value().unwrap(), ButtonText::default());
    typed("Studio");
    widgets.binding_ui.autosave.flush();
    layers.borrow_mut().select("Base");
    artwork.refresh(false);
    assert_eq!(editor.options.value().unwrap().text, "Last");
    assert_eq!(stored("Studio", 1).unwrap().text, "Studio");

    // The strip has no key text: the form keeps to the key it was on.
    artwork
        .selected_target
        .set(ArtworkTarget::TouchStripBackground);
    editor.load_context(false);
    assert_eq!(editor.options.value().unwrap().text, "Last");
    artwork.selected_target.set(ArtworkTarget::Keypad(1));

    // Removing the text keeps the picture.
    typed("");
    widgets.binding_ui.autosave.flush();
    assert!(stored("Base", 1).is_none());
    assert_eq!(
        artwork
            .store
            .borrow()
            .as_ref()
            .unwrap()
            .assigned_path_in_layer("Base", ArtworkTarget::Keypad(1)),
        Some(path.clone())
    );

    // The window keeps the editor alive for as long as it polls.
    let editor_owner = Rc::downgrade(&editor);
    drop(editor);
    let (events, receiver) = mpsc::channel();
    let (requests, _requests) = mpsc::channel();
    let polling = start_event_updates(
        widgets,
        receiver,
        layers.clone(),
        artwork.clone(),
        requests,
        events,
    );
    assert!(
        editor_owner.upgrade().is_some(),
        "production startup dropped the text editor"
    );
    polling.remove();
    assert!(
        editor_owner.upgrade().is_none(),
        "stopping updates must release the editor owner"
    );
    window.close();
    window.set_child(None::<&gtk::Widget>);
    std::fs::remove_dir_all(root).unwrap();
    eprintln!("GTK button text: step 2 draft, save, device composition, key and page isolation and removal verified");
    if std::env::var_os("STREAMDECK_TEXT_HID_QA").is_some() {
        assert_saved_text_on_streamdeck();
    }
}

fn descendants_of_class(widget: &gtk::Widget, class: &str) -> gtk::Widget {
    let mut pending = vec![widget.clone()];
    while let Some(current) = pending.pop() {
        if current.has_css_class(class) {
            return current;
        }
        let mut child = current.first_child();
        while let Some(next) = child {
            child = next.next_sibling();
            pending.push(next);
        }
    }
    panic!("no .{class}");
}

/// The deck's selected key draws `value` over `path`, as the device composes it.
fn assert_key_shows(
    artwork: &ArtworkUi,
    path: Option<&std::path::Path>,
    value: &sdeck_plus::button_text::ButtonText,
) {
    let expected = gtk::gdk::Texture::for_pixbuf(
        &sdeck_plus::image_output::compose_button_image(path, value).unwrap(),
    );
    let mut expected_pixels = vec![0; 120 * 120 * 4];
    expected.download(&mut expected_pixels, 120 * 4);
    let picture = artwork
        .pictures
        .borrow()
        .iter()
        .find(|(target, _)| *target == artwork.selected_target.get())
        .unwrap()
        .1
        .clone();
    let texture = picture
        .paintable()
        .unwrap()
        .downcast::<gtk::gdk::Texture>()
        .unwrap();
    assert_eq!((texture.width(), texture.height()), (120, 120));
    let mut pixels = vec![0; 120 * 120 * 4];
    texture.download(&mut pixels, 120 * 4);
    assert_eq!(
        pixels, expected_pixels,
        "live preview differs from the device composition"
    );
    assert!(
        pixels
            .as_chunks::<4>()
            .0
            .iter()
            .any(|pixel| pixel[..3].iter().all(|v| *v > 240)),
        "typed text must produce visible white pixels"
    );
}

fn assert_saved_text_on_streamdeck() {
    use sdeck_plus::{button_text::TextOrientation, local_artwork::ArtworkTarget};
    let (events, receiver) = mpsc::channel();
    let mut hid = event_api::start_hid_monitor(events);
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        match receiver
            .recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
            .unwrap()
        {
            MonitorEvent::Connection(ConnectionState::Connected { .. }) => break,
            MonitorEvent::Connection(ConnectionState::Unavailable(error)) => {
                panic!("HID unavailable: {error}")
            }
            _ => {}
        }
    }
    let (root, mut layers, mut store, source) = artwork_fixture("text-hid-save");
    layers.select("Base");
    store
        .assign_in_layer("Base", ArtworkTarget::Keypad(1), source)
        .unwrap();
    let layers = Rc::new(RefCell::new(layers));
    let artwork = ArtworkUi {
        store: Rc::new(RefCell::new(Some(store))),
        layers: layers.clone(),
        pictures: Rc::new(RefCell::new(Vec::new())),
        output: hid.artwork_sender(),
        last_layer: Rc::new(RefCell::new(None)),
        chooser_owners: Rc::new(RefCell::new(Default::default())),
        selected_target: Rc::new(Cell::new(ArtworkTarget::Keypad(1))),
        text_editor: Rc::new(RefCell::new(std::rc::Weak::new())),
        info: Rc::default(),
    };
    let window = ApplicationWindow::builder()
        .default_width(1150)
        .default_height(884)
        .build();
    install_style(&window);
    let (requests, _requests) = mpsc::channel();
    let widgets = build_widgets(window.clone(), layers, artwork.clone(), requests);
    window.set_child(Some(&widgets.root));
    window.present();
    wait_for_frame(&widgets.root);
    wait_for_saved_hid_images(&receiver);

    for (key, orientation) in [
        (1, TextOrientation::Horizontal),
        (8, TextOrientation::Vertical),
    ] {
        // Given: the production key selection and editor, wired to the real HID owner.
        key_button(&widgets.key_labels[key - 1]).emit_clicked();
        let value = sdeck_plus::button_text::ButtonText {
            text: format!("Key {key}"),
            font_size: 18,
            orientation,
            ..Default::default()
        };
        let target = ArtworkTarget::Keypad(u8::try_from(key).unwrap());
        // When: the text is saved through the production persistence and output path.
        widgets.binding_ui.autosave.text_edited(
            "Base",
            target,
            value.clone(),
            autosave::EditKind::Choice,
        );
        // Then: all nine snapshot results succeed on the physical device.
        wait_for_saved_hid_images(&receiver);
        let reloaded = ArtworkStore::open_at_for_layer(root.join("artwork"), Some("Base")).unwrap();
        assert_eq!(reloaded.button_text_in_layer("Base", target), Some(&value));
        eprintln!("GTK_SAVE_HID_OK: key {key}, {orientation:?}, persisted text and all device image writes accepted");
    }
    window.close();
    hid.shutdown();
    window.set_child(None::<&gtk::Widget>);
    drop(widgets);
    std::fs::remove_dir_all(root).unwrap();
}

fn wait_for_saved_hid_images(receiver: &mpsc::Receiver<MonitorEvent>) {
    let mut pending = (1..=8)
        .map(ArtworkTarget::Keypad)
        .chain(std::iter::once(ArtworkTarget::TouchStripBackground))
        .collect::<std::collections::HashSet<_>>();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while !pending.is_empty() {
        match receiver
            .recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
            .unwrap()
        {
            MonitorEvent::ArtworkResult { target, result, .. } => {
                result.unwrap_or_else(|error| panic!("HID image {target:?} failed: {error}"));
                pending.remove(&target);
            }
            MonitorEvent::Connection(ConnectionState::Disconnected { reason, .. }) => {
                panic!("HID disconnected: {reason}")
            }
            _ => {}
        }
    }
}

/// A popover's rendered content once `update` has been published.
fn rendered_text_popup(panel: &gtk::Popover, update: impl FnOnce()) -> gtk::gdk::Texture {
    // Include GTK's popup material and padding, not only its transparent body.
    let content = panel.child().unwrap().parent().unwrap();
    let paintable = gtk::WidgetPaintable::new(Some(&content));
    let main_loop = glib::MainLoop::new(None, false);
    let captured = Rc::new(RefCell::new(None));
    let result = captured.clone();
    let done = main_loop.clone();
    let popup = panel.clone();
    let widget = content.clone();
    let updated = Rc::new(Cell::new(false));
    let ready = updated.clone();
    let signal = paintable.connect_invalidate_contents(move |paintable| {
        if !ready.get() || !popup.is_mapped() {
            return;
        }
        let snapshot = gtk::Snapshot::new();
        paintable.snapshot(
            &snapshot,
            f64::from(widget.width()),
            f64::from(widget.height()),
        );
        if let Some(node) = snapshot.to_node() {
            *result.borrow_mut() = Some(popup.renderer().unwrap().render_texture(
                &node,
                Some(&gtk::graphene::Rect::new(
                    0.0,
                    0.0,
                    widget.width() as f32,
                    widget.height() as f32,
                )),
            ));
            done.quit();
        }
    });
    let timed_out = Rc::new(Cell::new(false));
    let expired = timed_out.clone();
    let done = main_loop.clone();
    let deadline = glib::timeout_add_local_once(Duration::from_secs(5), move || {
        expired.set(true);
        done.quit();
    });
    update();
    updated.set(true);
    content.queue_draw();
    if captured.borrow().is_none() {
        main_loop.run();
    }
    paintable.disconnect(signal);
    if !timed_out.get() {
        deadline.remove();
    }
    assert!(!timed_out.get(), "popup did not publish rendered content: visible={}, mapped={}, content={}x{}, panel={}x{}, parent={:?}",
        panel.is_visible(), panel.is_mapped(), content.width(), content.height(),
        panel.width(), panel.height(), panel.parent().and_then(|parent| parent.root())
            .map(|root| (root.clone().upcast::<gtk::Widget>().width(), root.upcast::<gtk::Widget>().height())));
    let texture = captured
        .borrow_mut()
        .take()
        .expect("rendered popup content");
    texture
}
