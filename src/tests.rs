use super::*;
use sdeck_plus::layers::SwipeDirection;
use std::sync::Mutex;
pub(crate) mod accessible_name;
mod action_catalog_tests;
mod asset_link_save_tests;
mod audit_layout_tests;
mod autosave_field_tests;
mod autosave_probe_tests;
mod autosave_tests;
mod binding_icon_tests;
mod binding_toolbar_tests;
mod button_swap_tests;
mod button_system_tests;
mod button_text_popup_tests;
mod catalog_beside_preview_tests;
mod catalog_overwrite_tests;
mod classic_background_ui_tests;
mod close_guard_tests;
mod configuration_transfer_tests;
mod confirm_menu_tests;
mod control_edit_tests;
mod control_feedback_tests;
mod control_remove_tests;
mod device_roots_tests;
mod dial_action_tests;
mod dial_preset_tests;
mod documentation_screenshots;
mod feedback_banner_tests;
mod folder_panel_tests;
mod form_popover_tests;
mod harness;
mod hover_help_tests;
mod key_hold_integration_tests;
mod key_hold_ui_tests;
mod library_gutter_tests;
mod live_info_tests;
mod long_session_tests;
mod menu_pages_tests;
mod merged_sections_editor_tests;
mod merged_sections_tests;
mod mixed_model_tests;
mod model_sections_tests;
mod model_selector_tests;
mod model_session_tests;
mod multi_action_catalog_tests;
mod multi_action_editor_tests;
mod multi_action_runtime_tests;
mod multimedia_action_tests;
mod neo_window_ui_tests;
mod obs_dial_tests;
mod obs_fake;
mod obs_source_tests;
mod open_failure_message_tests;
mod organize_popover_tests;
mod overlay_tests;
mod overlay_wayland_tests;
mod page_names_tests;
mod page_return_tests;
mod page_ui_tests;
mod parity_looks_tests;
mod parity_window_tests;
mod picture_chooser_tests;
mod plugin_add_ui_tests;
mod plugin_field_tests;
mod plugin_image_tests;
mod plugin_live_value_tests;
mod plugin_move_tests;
mod plugin_remove_ui_tests;
mod plugin_sequence_tests;
mod plugin_startup_order_tests;
mod plugin_ui_tests;
mod plugin_value_tests;
mod popup_design_tests;
mod preview_layout_tests;
mod preview_model_tests;
#[path = "tests/profile_manager_tests.rs"]
mod profile_manager_tests;
mod profile_organize_dialog_tests;
mod profile_row_tests;
mod rail_tests;
#[path = "tests/shortcut_reference_tests.rs"]
mod shortcut_reference_tests;
mod shortcut_table_tests;
mod simulated_device_tests;
mod stored_choice_tests;
mod studio_center_tests;
mod studio_finish_tests;
mod studio_footer_popovers_tests;
mod studio_page_minis_tests;
mod studio_panel_parts_tests;
mod studio_removal_summary_tests;
mod studio_sidebar_tests;
mod studio_sidebar_tree_tests;
mod studio_step_panel_tests;
mod studio_steps_tests;
mod studio_text_options_tests;
mod studio_wiring_tests;
mod timer_countdown_tests;
mod timer_notification_tests;
mod touch_button_ui_tests;
mod touchscreen_tests;
mod tray_startup;
mod tree_support;
mod two_device_tests;
mod type_text_keys_tests;
mod ui_refresh_tests;
mod update_check;
mod update_install;
mod virtual_background_preview_tests;
mod virtual_deck_ui_tests;
mod volume_step_tests;
mod window_banner_tests;
mod window_release_tests;
mod xl_editor_tests;
mod xl_event_safety_tests;

include!("button_text_editor_tests.rs");

fn run_gtk_test(test: impl FnOnce() + Send + std::panic::UnwindSafe + 'static) {
    if std::env::var_os("DISPLAY").is_none() && std::env::var_os("WAYLAND_DISPLAY").is_none() {
        return;
    }
    // A mutex serializes calls but libtest still gives each test a new thread.
    // gtk-rs dispatches the entire body to one owner and resumes panics here.
    harness::gtk_thread(move || harness::checked(test));
}

#[test]
fn gtk_dispatch_preserves_owner_and_propagates_panics() {
    run_gtk_test(|| assert!(gtk::is_initialized_main_thread()));
    if std::env::var_os("DISPLAY").is_none() && std::env::var_os("WAYLAND_DISPLAY").is_none() {
        return;
    }
    let owner = harness::gtk_thread(|| thread::current().id());
    let panic = std::panic::catch_unwind(|| run_gtk_test(|| panic!("GTK test sentinel")))
        .expect_err("GTK assertions must fail the calling test");
    assert_eq!(panic.downcast_ref::<&str>(), Some(&"GTK test sentinel"));
    let next_owner = thread::spawn(|| harness::gtk_thread(|| thread::current().id()))
        .join()
        .unwrap();
    assert_eq!(owner, next_owner, "a panic must not poison later dispatch");
}

fn init_gtk_for_test() -> bool {
    if std::env::var_os("DISPLAY").is_none() && std::env::var_os("WAYLAND_DISPLAY").is_none() {
        return false;
    }
    harness::refuse_the_desktop();
    gtk::init().expect("GTK initialization failed despite an advertised display");
    true
}

fn test_binding_ui() -> Option<BindingUi> {
    if !init_gtk_for_test() {
        return None;
    }
    // Pixel assertions inspect final states, not theme transition timing.
    gtk::Settings::default()
        .expect("GTK settings")
        .set_gtk_enable_animations(false);
    let layer_model = gtk::StringList::new(&["Base"]);
    let layer_picker = gtk::DropDown::new(Some(layer_model.clone()), gtk::Expression::NONE);
    let control_model = gtk::StringList::new(&[
        "Button",
        "Encoder",
        "Touchpad",
        "Touch button",
        "Info window",
    ]);
    let control_picker = gtk::DropDown::new(Some(control_model), gtk::Expression::NONE);
    let control_number_model = gtk::StringList::new(&["1", "2", "3", "4", "5", "6", "7", "8"]);
    let control_number_picker =
        gtk::DropDown::new(Some(control_number_model.clone()), gtk::Expression::NONE);
    let event_model = gtk::StringList::new(&["Press"]);
    let event_picker = gtk::DropDown::new(Some(event_model.clone()), gtk::Expression::NONE);
    let action_model = gtk::StringList::new(&[
        "Go to profile or page",
        "Run command",
        "Open application",
        "Shortcut",
        "Send named event",
        "More actions",
        "Play sound",
        "None",
    ]);
    let action_picker = gtk::DropDown::new(Some(action_model), gtk::Expression::NONE);
    action_picker.set_selected(7);
    let layer_target_model = gtk::StringList::new(&["Base"]);
    let layer_target_picker =
        gtk::DropDown::new(Some(layer_target_model.clone()), gtk::Expression::NONE);
    let text_entry = Entry::new();
    let application_entry = Entry::new();
    let args_view = TextView::new();
    let [ctrl_mod, alt_mod, shift_mod, super_mod] =
        ["Ctrl", "Alt", "Shift", "Super"].map(modifier_toggle);
    let layer_target_row = labeled("Destination profile or page", &layer_target_picker);
    let text_row = labeled("Command / key / shortcut key / event name", &text_entry);
    let application_row = labeled("Application executable", &application_entry);
    let args_scroller = gtk::ScrolledWindow::builder().child(&args_view).build();
    let args_row = labeled("Application arguments", &args_scroller);
    let modifier_buttons = GtkBox::new(Orientation::Horizontal, 8);
    modifier_buttons.append(&super_mod);
    modifier_buttons.append(&shift_mod);
    modifier_buttons.append(&ctrl_mod);
    modifier_buttons.append(&alt_mod);
    let modifier_row = labeled("Shortcut modifiers", &modifier_buttons);
    Some(BindingUi::new(
        layer_picker,
        layer_model,
        control_picker,
        control_number_picker,
        control_number_model,
        event_picker,
        event_model,
        action_picker,
        action_form::CoreFields {
            layer_target_model,
            layer_target_picker,
            text_entry,
            application_entry,
            args_view,
            super_mod,
            shift_mod,
            ctrl_mod,
            alt_mod,
            layer_target_row,
            text_row,
            application_row,
            args_row,
            modifier_row,
        },
        Label::new(None),
        ui::Toast::new(),
    ))
}

#[test]
fn binding_editor_hides_labeled_rows_for_inactive_controls_and_actions() {
    run_gtk_test(assert_binding_editor_hides_labeled_rows);
}

fn assert_binding_editor_hides_labeled_rows() {
    let Some(ui) = test_binding_ui() else {
        assert!(
            std::env::var_os("DISPLAY").is_none() && std::env::var_os("WAYLAND_DISPLAY").is_none(),
            "GTK initialization failed despite an advertised display session"
        );
        eprintln!("skipping GTK widget visibility test: no display session available");
        return;
    };
    let mut lifecycle = DeviceLifecycle::default();
    let fired = Rc::new(Cell::new(false));
    let callback_fired = fired.clone();
    lifecycle.polling = Some(glib::idle_add_local(move || {
        callback_fired.set(true);
        glib::ControlFlow::Continue
    }));
    let app = harness::application();
    app.register(None::<&gtk::gio::Cancellable>).unwrap();
    app_icon::register().unwrap();
    assert!(gtk::IconTheme::for_display(&gtk::gdk::Display::default().unwrap()).has_icon(APP_NAME));
    let icon = app_icon::tray_pixmap().unwrap();
    assert_eq!(
        (icon.width, icon.height, icon.data.len()),
        (64, 64, 64 * 64 * 4)
    );
    let window = ApplicationWindow::builder().application(&app).build();
    let lifecycle = Rc::new(RefCell::new(lifecycle));
    install_device_cleanup(&app, lifecycle.clone());
    let quit = gtk::gio::SimpleAction::new("quit", None);
    quit.connect_activate(glib::clone!(
        #[weak]
        app,
        move |_, _| app.quit()
    ));
    app.add_action(&quit);
    let close_preference = tray::install_close_preference(&app, true);
    window.set_widget_name("configuration");
    configure_window_close(&window, &app);
    window.present();
    // These calls must reuse the existing window, before configuration I/O
    // or worker startup. No device or user configuration is accessed here.
    build_ui(&app);
    build_ui(&app);
    assert_eq!(app.windows().len(), 1);
    assert!(lifecycle.borrow().polling.is_some());
    window.close();
    assert!(!window.is_visible());
    assert!(lifecycle.borrow().polling.is_some());
    build_ui(&app);
    assert!(window.is_visible());
    assert_eq!(app.windows().len(), 1);
    tray::apply_close_preference(&app, &close_preference, false);
    assert!(!window.hides_on_close());
    assert!(!keep_running_on_close(&app));
    tray::apply_close_preference(&app, &close_preference, true);
    assert!(window.hides_on_close());
    let preference_root =
        std::env::temp_dir().join(format!("sdeck-tray-gtk-{}", std::process::id()));
    std::fs::create_dir(&preference_root).unwrap();
    let preference_path = preference_root.join("tray.json");
    std::fs::write(&preference_path, b"malformed").unwrap();
    assert!(tray::save_close_preference(&app, &close_preference, &preference_path, false).is_err());
    assert!(keep_running_on_close(&app));
    assert!(window.hides_on_close());
    assert_eq!(std::fs::read(&preference_path).unwrap(), b"malformed");
    std::fs::remove_file(&preference_path).unwrap();
    std::fs::create_dir(preference_path.with_extension("json.tmp")).unwrap();
    assert!(tray::save_close_preference(&app, &close_preference, &preference_path, false).is_err());
    assert!(keep_running_on_close(&app));
    assert!(window.hides_on_close());
    std::fs::remove_dir(preference_path.with_extension("json.tmp")).unwrap();
    tray::save_close_preference(&app, &close_preference, &preference_path, false).unwrap();
    assert!(!keep_running_on_close(&app));
    assert!(!window.hides_on_close());
    assert!(!tray_preference::load(&preference_path).unwrap());
    tray::save_close_preference(&app, &close_preference, &preference_path, true).unwrap();
    std::fs::remove_dir_all(preference_root).unwrap();
    tray::show_about(&app);
    tray::show_about(&app);
    assert_eq!(app.windows().len(), 2);
    if let Some(directory) = std::env::var_os("STREAMDECK_TRAY_QA_DIR") {
        let directory = std::path::PathBuf::from(directory);
        std::fs::create_dir_all(&directory).unwrap();
        let settings = gtk::Settings::default().unwrap();
        let original = settings.is_gtk_application_prefer_dark_theme();
        let original_theme = settings.gtk_theme_name();
        let about = app
            .windows()
            .into_iter()
            .find(|dialog| dialog.widget_name() == "about")
            .unwrap();
        for (name, dark) in [("light", false), ("dark", true)] {
            settings.set_gtk_theme_name(Some(if dark { "Adwaita-dark" } else { "Adwaita" }));
            settings.set_gtk_application_prefer_dark_theme(dark);
            rendered_texture(&window, &about)
                .save_to_png(directory.join(format!("about-{name}.png")))
                .unwrap();
        }
        settings.set_gtk_application_prefer_dark_theme(original);
        settings.set_gtk_theme_name(original_theme.as_deref());
    }
    window.close();
    build_ui_with_visibility(&app, false);
    assert!(!window.is_visible());
    build_ui(&app);
    assert!(window.is_visible());
    assert_eq!(app.windows().len(), 2);
    for dialog in app.windows() {
        if dialog.widget_name() == "about" {
            dialog.close();
        }
    }
    let hold = app.hold();
    let (shutdown_sent, shutdown_received) = mpsc::channel();
    app.connect_shutdown(move |_| shutdown_sent.send(()).unwrap());
    let (worker_sent, worker_received) = mpsc::channel();
    let (layer_sender, layer_receiver) = mpsc::channel();
    lifecycle.borrow_mut().workers.push(LayerWorker {
        sender: layer_sender,
        stop: Default::default(),
        handle: thread::spawn(move || {
            assert!(matches!(
                layer_receiver.recv().unwrap(),
                LayerCommand::Shutdown
            ));
            worker_sent.send(()).unwrap();
        }),
    });
    let timed_out = Rc::new(Cell::new(false));
    let deadline_hit = timed_out.clone();
    let deadline_app = app.clone();
    let deadline = glib::timeout_add_local_once(Duration::from_secs(5), move || {
        deadline_hit.set(true);
        deadline_app.quit();
    });
    app.connect_activate(glib::clone!(
        #[weak]
        window,
        #[strong]
        lifecycle,
        #[strong]
        close_preference,
        move |app| {
            window.close();
            assert!(!window.is_visible());
            assert!(lifecycle.borrow().polling.is_some());
            let app = app.clone();
            let lifecycle = lifecycle.clone();
            let close_preference = close_preference.clone();
            let window = window.clone();
            glib::idle_add_local_once(move || {
                assert!(lifecycle.borrow().polling.is_some());
                tray::apply_close_preference(&app, &close_preference, false);
                build_ui(&app);
                assert!(window.is_visible());
                assert!(!window.hides_on_close());
                window.close();
            });
        }
    ));
    assert_eq!(app.run_with_args::<&str>(&[]), glib::ExitCode::SUCCESS);
    assert!(!timed_out.get(), "close must quit even with a tray hold");
    deadline.remove();
    shutdown_received
        .recv_timeout(Duration::from_secs(1))
        .unwrap();
    worker_received
        .recv_timeout(Duration::from_secs(1))
        .unwrap();
    drop(hold);
    assert!(lifecycle.borrow().polling.is_none());
    assert!(lifecycle.borrow().hid.is_none());
    while glib::MainContext::default().pending() {
        glib::MainContext::default().iteration(false);
    }
    eprintln!("GTK lifecycle cleanup executed: checked close retained polling; reopening reused window; unchecked close quit with hold and joined worker; shutdown removed polling (poll fired: {})", fired.get());
    // Quitting leaves the windows to the process's end.
    window.destroy();
    let fallback = harness::application();
    fallback.register(None::<&gtk::gio::Cancellable>).unwrap();
    let fallback_window = ApplicationWindow::builder().application(&fallback).build();
    configure_window_close(&fallback_window, &fallback);
    assert!(!fallback_window.hides_on_close());
    let fallback_hold = fallback.hold();
    let (fallback_sent, fallback_received) = mpsc::channel();
    fallback.connect_shutdown(move |_| fallback_sent.send(()).unwrap());
    let opened = fallback_window.clone();
    fallback.connect_activate(move |_| {
        opened.present();
        opened.close();
    });
    let fallback_timed_out = Rc::new(Cell::new(false));
    let expired = fallback_timed_out.clone();
    let fallback_app = fallback.clone();
    let deadline = glib::timeout_add_local_once(Duration::from_secs(5), move || {
        expired.set(true);
        fallback_app.quit();
    });
    assert_eq!(fallback.run_with_args::<&str>(&[]), glib::ExitCode::SUCCESS);
    assert!(
        !fallback_timed_out.get(),
        "unavailable tray must quit on close"
    );
    deadline.remove();
    fallback_received
        .recv_timeout(Duration::from_secs(1))
        .unwrap();
    drop(fallback_hold);
    fallback_window.destroy();
    eprintln!("GTK tray-unavailable close quit despite application hold");
    assert_shortcut_only_menu(&ui);
    ui.action_picker.set_selected(5);
    ui.update_action_visibility();
    ui.feature_editor.assert_roundtrips();
    assert!(ui.feature_editor.root.is_visible());
    assert!(!ui.layer_target_row.is_visible());
    assert!(!ui.text_row.is_visible());
    assert!(!ui.application_row.is_visible());
    assert!(!ui.args_row.is_visible());
    assert!(!ui.modifier_row.is_visible());
    assert_legacy_keys_load_without_rewriting_and_save_as_shortcuts(&ui);
    assert_unsaved_edits_are_flagged_and_shortcut_is_previewed(&ui);
    ui.control_picker.set_selected(2);
    ui.update_for_control(true);
    assert_eq!(ui.control_number_model.n_items(), 5);
    ui.control_number_picker.set_selected(0);
    assert_eq!(ui.control_number(), Some(0));
    ui.control_number_picker.set_selected(4);
    assert_eq!(ui.control_number(), Some(4));
    ui.control_number_picker.set_selected(0);

    ui.action_picker.set_selected(0);
    ui.update_action_visibility();
    assert!(ui.layer_target_row.is_visible());
    assert!(!ui.text_row.is_visible());
    assert!(!ui.application_row.is_visible());
    assert!(!ui.args_row.is_visible());
    assert!(!ui.modifier_row.is_visible());

    ui.action_picker.set_selected(2);
    ui.update_action_visibility();
    assert!(!ui.layer_target_row.is_visible());
    assert!(!ui.text_row.is_visible());
    assert!(ui.application_row.is_visible());
    assert!(ui.args_row.is_visible());
    assert!(!ui.modifier_row.is_visible());

    assert_physical_shortcut_widgets(&ui);
    shortcut_reference_tests::assert_reference_dialog();
    profile_organize_dialog_tests::assert_compact_profile_manager();
    control_feedback_tests::assert_control_feedback();
    assert_profile_tree_and_focus();
    assert_return_to_previous_profile();
    assert_binding_save_toasts();
    assert_select_control_validates_ranges_and_preserves_valid_events();
    assert_direct_button_click_selects_button_8_and_loads_existing_assignment();
    assert_direct_selection_css_is_distinct_from_live_active_state();
    let picture = Picture::new();
    set_picture_path(&picture, Some(std::path::PathBuf::from("previous.png")));
    assert!(picture.is_visible());
    set_picture_path(&picture, None);
    assert!(!picture.is_visible());
    assert!(picture.file().is_none());
    assert_gif_artwork_preview();
    assert_artwork_refresh_switch_and_reconnect();
    assert_button_text_editor();
    eprintln!("GTK artwork preview assertions executed");
    assert_summaries_refresh_for_binding_and_layer_changes(&ui);
    eprintln!("GTK assertions executed: selection, styles, summaries and refresh paths");
    assert!(ui.summaries[0].text().contains("Unassigned"));
    assert_production_layout_fits();
}

/// Opens the automatic switching popover of `profile` from its row's menu, and gives its
/// application entry, its return option and its Save changes button.
fn open_rule(
    runtime: &feature_runtime::FeatureRuntime,
    profile: &str,
) -> (Entry, gtk::CheckButton, Button) {
    runtime.rule_form().popover().popdown();
    tree_support::run(runtime, profile, "Automatic switching\u{2026}");
    let popover = runtime.rule_form().popover().clone();
    assert!(popover.is_visible(), "the popover of {profile} opens");
    let application = tree_support::entries(&popover).remove(0);
    let check =
        preview_model_tests::descendants_of::<gtk::CheckButton>(popover.upcast_ref()).remove(0);
    assert_eq!(
        check
            .child()
            .and_downcast::<Label>()
            .map(|label| label.text().to_string())
            .as_deref(),
        Some(studio::tree_menus::RETURN_OPTION_LABEL)
    );
    (application, check, tree_support::primary(&popover))
}

/// Whether the menu of `profile` offers the automatic switching at all.
fn rule_offered(runtime: &feature_runtime::FeatureRuntime, profile: &str) -> bool {
    let menu = tree_support::menu_of(runtime, profile);
    let offered = tree_support::command(&menu, "Automatic switching\u{2026}").is_sensitive();
    menu.popdown();
    offered
}

/// Chooses `profile` in the tree, as its tab was.
fn choose(runtime: &feature_runtime::FeatureRuntime, profile: &str) {
    runtime.rule_form().popover().popdown();
    tree_support::choose_profile(runtime, profile);
}

fn assert_return_to_previous_profile() {
    let (root, mut store, artwork_store, _) = artwork_fixture("profile-return");
    for name in ["Studio", "Music"] {
        if !store.layers().contains_key(name) {
            store.create(name).unwrap();
        }
    }
    store.select("Base");
    let layers = Rc::new(RefCell::new(store));
    let window = ApplicationWindow::builder()
        .default_width(DEFAULT_WIDTH)
        .default_height(DEFAULT_HEIGHT)
        .build();
    install_style(&window);
    let (output, _device) = mpsc::channel();
    let artwork = ArtworkUi {
        store: Rc::new(RefCell::new(Some(artwork_store))),
        layers: layers.clone(),
        pictures: Rc::new(RefCell::new(Vec::new())),
        output,
        last_layer: Rc::new(RefCell::new(None)),
        chooser_owners: Rc::new(RefCell::new(std::collections::BTreeMap::new())),
        selected_target: Rc::new(Cell::new(ArtworkTarget::Keypad(1))),
        text_editor: Rc::new(RefCell::new(std::rc::Weak::new())),
        info: Rc::default(),
    };
    let (requests, commands) = mpsc::channel();
    let widgets = build_widgets(window.clone(), layers.clone(), artwork, requests);
    window.set_child(Some(&widgets.root));
    window.present();
    wait_for_frame(&window);
    let runtime = &widgets.feature_runtime;
    assert_eq!(
        tree_support::profile_names(runtime),
        ["Base", "Music", "Studio"]
    );
    let saved_organization = || {
        let mut saved = None;
        while let Ok(command) = commands.try_recv() {
            if let LayerCommand::SaveProfile(_, Some(organization)) = command {
                saved = Some(organization);
            }
        }
        saved.expect("Save changes persists the organization")
    };

    // Base can never have the option; a profile needs text in the application field first.
    assert!(
        !rule_offered(runtime, "Base"),
        "Base has no application rule"
    );
    let (application, check, save) = open_rule(runtime, "Studio");
    assert_eq!(application.text(), "");
    assert!(!check.is_sensitive(), "no application, no option");
    assert!(!save.is_sensitive());
    application.set_text("ui_showcase");
    assert!(check.is_sensitive(), "text in the application enables it");
    assert!(save.is_sensitive());
    application.set_text("   ");
    assert!(!check.is_sensitive(), "blank text does not count");
    application.set_text("ui_showcase");
    check.set_active(true);
    save.emit_clicked();
    assert!(saved_organization().profile_returns_to_previous("Studio"));
    assert!(!save.is_sensitive(), "saved: nothing left to save");
    check.set_active(false);
    assert!(save.is_sensitive(), "the option alone is a change");
    check.set_active(true);
    assert!(!save.is_sensitive(), "back to the saved state");
    let (_, check, _) = open_rule(runtime, "Music");
    assert!(
        !check.is_active() && !check.is_sensitive(),
        "Music has no rule"
    );
    let (_, check, _) = open_rule(runtime, "Studio");
    assert!(check.is_active() && check.is_sensitive(), "Studio keeps it");

    // From Music, the application shows Studio; leaving it brings Music back, not Base.
    let ui_showcase = sdeck_plus::app_focus::FocusedApplication {
        window_class: "dev.streamdeck.UiShowcase".into(),
        executable: Some("ui_showcase".into()),
    };
    let other = sdeck_plus::app_focus::FocusedApplication {
        window_class: "other-app".into(),
        executable: None,
    };
    let active_profile = || {
        let layers = layers.borrow();
        let active = layers.active().to_owned();
        active
    };
    choose(runtime, "Music");
    assert_eq!(active_profile(), "Music");
    runtime.focus_changed(Ok(Some(ui_showcase.clone())));
    assert_eq!(active_profile(), "Studio");
    runtime.focus_changed(Ok(Some(other.clone())));
    assert_eq!(active_profile(), "Music", "back to where the user was");
    runtime.focus_changed(Ok(Some(sdeck_plus::app_focus::FocusedApplication {
        window_class: "another".into(),
        executable: None,
    })));
    assert_eq!(active_profile(), "Music", "and it stays there");
    // Without a previous profile (started on Base) it is Base again.
    choose(runtime, "Base");
    runtime.focus_changed(Ok(Some(ui_showcase.clone())));
    assert_eq!(active_profile(), "Studio");
    runtime.focus_changed(Err("test unavailable".into()));
    assert_eq!(active_profile(), "Base");
    // A profile the user chooses while the application is focused is kept.
    choose(runtime, "Music");
    runtime.focus_changed(Ok(Some(ui_showcase.clone())));
    assert_eq!(active_profile(), "Studio");
    choose(runtime, "Base");
    runtime.focus_changed(Ok(Some(other.clone())));
    assert_eq!(active_profile(), "Base");
    // A profile picked by hand while the application is shown is where the user is after
    // leaving, and the next visit remembers that one, not the profile of an earlier visit.
    runtime.focus_changed(Ok(Some(ui_showcase.clone())));
    assert_eq!(active_profile(), "Studio");
    choose(runtime, "Music");
    runtime.focus_changed(Ok(Some(other.clone())));
    assert_eq!(active_profile(), "Music", "the user's own choice stays");
    runtime.focus_changed(Ok(Some(ui_showcase.clone())));
    assert_eq!(active_profile(), "Studio");
    runtime.focus_changed(Ok(Some(other.clone())));
    assert_eq!(active_profile(), "Music", "remembered from this visit");
    choose(runtime, "Base");

    // Turned off, leaving goes to Base as it always did.
    let (_, check, save) = open_rule(runtime, "Studio");
    check.set_active(false);
    save.emit_clicked();
    assert!(!saved_organization().profile_returns_to_previous("Studio"));
    choose(runtime, "Music");
    runtime.focus_changed(Ok(Some(ui_showcase)));
    assert_eq!(active_profile(), "Studio");
    runtime.focus_changed(Ok(Some(other)));
    assert_eq!(active_profile(), "Base");

    // Clearing the application removes the option with it.
    let (application, check, save) = open_rule(runtime, "Studio");
    check.set_active(true);
    application.set_text("");
    assert!(!check.is_sensitive());
    save.emit_clicked();
    assert!(!saved_organization().profile_returns_to_previous("Studio"));
    window.destroy();
    std::fs::remove_dir_all(root).unwrap();
    eprintln!("GTK return-to-previous option executed: enablement, saving and focus behaviour");
}

fn assert_profile_tree_and_focus() {
    let (root, mut store, artwork_store, _) = artwork_fixture("profile-focus");
    if !store.layers().contains_key("Studio") {
        store.create("Studio").unwrap();
    }
    store.select("Base");
    let layers = Rc::new(RefCell::new(store));
    let window = ApplicationWindow::builder()
        .default_width(DEFAULT_WIDTH)
        .default_height(DEFAULT_HEIGHT)
        .build();
    install_style(&window);
    let (output, _device) = mpsc::channel();
    let artwork = ArtworkUi {
        store: Rc::new(RefCell::new(Some(artwork_store))),
        layers: layers.clone(),
        pictures: Rc::new(RefCell::new(Vec::new())),
        output,
        last_layer: Rc::new(RefCell::new(None)),
        chooser_owners: Rc::new(RefCell::new(std::collections::BTreeMap::new())),
        selected_target: Rc::new(Cell::new(ArtworkTarget::Keypad(1))),
        text_editor: Rc::new(RefCell::new(std::rc::Weak::new())),
        info: Rc::default(),
    };
    let (requests, commands) = mpsc::channel();
    let widgets = build_widgets(window.clone(), layers.clone(), artwork, requests);
    window.set_child(Some(&widgets.root));
    window.present();
    wait_for_frame(&window);
    let runtime = &widgets.feature_runtime;
    let profiles = || tree_support::profile_names(runtime);
    assert_eq!(profiles(), ["Base", "Studio"]);
    choose(runtime, "Studio");
    assert_eq!(layers.borrow().active(), "Studio");
    tree_support::run_new(runtime, "New page in Studio");
    assert_eq!(
        layers.borrow().active(),
        "Studio",
        "opening must not create a page"
    );
    tree_support::submit_name(runtime, "Studio tools");
    let studio_page = layers.borrow().active().to_owned();
    assert_ne!(studio_page, "Studio");
    assert_eq!(profiles().len(), 2, "pages must not become profiles");
    choose(runtime, "Base");
    assert_eq!(layers.borrow().active(), "Base");
    choose(runtime, "Studio");
    assert_eq!(layers.borrow().active(), studio_page, "where it was left");
    assert!(
        !rule_offered(runtime, "Base"),
        "Base must remain unconditional"
    );
    let (application, _, save) = open_rule(runtime, "Studio");
    application.set_text("ui_showcase");
    save.emit_clicked();
    assert_eq!(profiles().len(), 2, "configured profiles must stay visible");
    assert_eq!(layers.borrow().active(), studio_page);
    assert!(
        application.is_sensitive(),
        "associated profiles remain configurable"
    );
    let mut saved = None;
    while let Ok(command) = commands.try_recv() {
        if let LayerCommand::SaveProfile(snapshot, Some(organization)) = command {
            saved = Some((snapshot, organization));
        }
    }
    let (snapshot, organization) = saved.unwrap();
    assert_eq!(
        organization.profile_application("Studio"),
        Some("ui_showcase")
    );
    assert_eq!(snapshot.active(), studio_page);
    runtime.rule_form().popover().popdown();
    let focus = sdeck_plus::app_focus::FocusedApplication {
        window_class: "dev.streamdeck.UiShowcase".into(),
        executable: Some("ui_showcase".into()),
    };
    runtime.focus_changed(Ok(Some(focus.clone())));
    assert_eq!(profiles().len(), 2);
    assert_eq!(layers.borrow().active(), studio_page);
    for (rename, invalid) in [(false, false), (false, true), (true, false), (true, true)] {
        runtime.focus_changed(Ok(Some(focus.clone())));
        while commands.try_recv().is_ok() {}
        if rename {
            tree_support::run(runtime, "Studio tools", "Rename page\u{2026}");
        } else {
            tree_support::run_new(runtime, "New page in Studio");
        }
        let form = tree_support::name_form(runtime);
        if invalid {
            tree_support::entries(&form)[0].set_text("");
            tree_support::primary(&form).emit_clicked();
            assert!(form.is_visible(), "an invalid name keeps the form open");
        }
        tree_support::cancel(&form).emit_clicked();
        assert!(!form.is_visible());
        assert!(
            commands.try_recv().is_err(),
            "cancel/invalid input must not persist"
        );
        runtime.focus_changed(Ok(Some(sdeck_plus::app_focus::FocusedApplication {
            window_class: "kitty".into(),
            executable: Some("kitty".into()),
        })));
        assert_eq!(
            layers.borrow().active(),
            "Base",
            "canceled name edits must preserve automatic focus selection"
        );
    }
    runtime.focus_changed(Ok(Some(focus.clone())));
    choose(runtime, "Base");
    runtime.focus_changed(Ok(Some(focus.clone())));
    assert_eq!(
        layers.borrow().active(),
        "Base",
        "duplicate focus must preserve manual choice"
    );
    runtime.focus_changed(Ok(None));
    assert_eq!(
        profiles().len(),
        2,
        "focus changes must not remove profiles"
    );
    choose(runtime, "Studio");
    assert_eq!(
        layers.borrow().active(),
        studio_page,
        "associated profiles remain manually selectable without focus"
    );
    runtime.focus_changed(Ok(Some(sdeck_plus::app_focus::FocusedApplication {
        window_class: "unrelated-app".into(),
        executable: None,
    })));
    assert_eq!(
        layers.borrow().active(),
        studio_page,
        "unrelated focus must not discard a manually selected editing page"
    );
    widgets.binding_ui.action_picker.set_selected(4);
    widgets.binding_ui.text_entry.set_text("manual-page-save");
    commit_edits(&widgets.binding_ui);
    assert_eq!(layers.borrow().active(), studio_page);
    assert_eq!(tree_support::active_rows(runtime), ["Studio tools"]);
    let saved = commands
        .try_iter()
        .find_map(|command| match command {
            LayerCommand::SaveBinding(snapshot, _) => Some(snapshot),
            _ => None,
        })
        .unwrap();
    assert_eq!(saved.active(), studio_page);
    assert_eq!(
        saved.layers()[&studio_page].bindings[&Trigger::KeyPress(1)],
        Action::Emit("manual-page-save".into())
    );
    choose(runtime, "Base");
    runtime.execute(
        "blocked-switch".into(),
        Action::SwitchLayer(studio_page.clone()),
    );
    assert_eq!(layers.borrow().active(), studio_page);
    runtime.focus_changed(Ok(Some(focus)));
    assert_eq!(layers.borrow().active(), studio_page);
    runtime.focus_changed(Err("test unavailable".into()));
    assert_eq!(profiles().len(), 2);
    assert_eq!(layers.borrow().active(), "Base");
    let (application, _, save) = open_rule(runtime, "Studio");
    application.set_text("unsaved-app");
    runtime.focus_changed(Ok(Some(sdeck_plus::app_focus::FocusedApplication {
        window_class: "other-app".into(),
        executable: None,
    })));
    assert_eq!(
        application.text(),
        "unsaved-app",
        "focus refresh must preserve the application draft"
    );
    application.set_text("");
    save.emit_clicked();
    assert_eq!(profiles().len(), 2);
    runtime.rule_form().popover().popdown();
    tree_support::run_new(runtime, "New profile\u{2026}");
    let form = runtime.new_profile_form().popover().clone();
    tree_support::entries(&form)[0].set_text("Manual");
    tree_support::primary(&form).emit_clicked();
    assert_eq!(profiles(), ["Base", "Manual", "Studio"]);
    assert_eq!(layers.borrow().active(), "Manual");
    assert!(!form.is_visible(), "creating closes the form");
    runtime.focus_changed(Ok(None));
    assert_eq!(profiles().len(), 3);
    assert!(layers.borrow().layers().contains_key("Manual"));
    window.destroy();
    std::fs::remove_dir_all(root).unwrap();
    eprintln!("GTK profile tree executed: saved creation, grouped pages, persistent profiles, manual selection and drafts across focus changes");
}

fn assert_binding_save_toasts() {
    let (root, store, artwork_store, _) = artwork_fixture("save-toast");
    let layers = Rc::new(RefCell::new(store));
    let window = ApplicationWindow::builder()
        .default_width(DEFAULT_WIDTH)
        .default_height(DEFAULT_HEIGHT)
        .build();
    install_style(&window);
    let (artwork_output, _artwork_events) = mpsc::channel();
    let artwork = ArtworkUi {
        store: Rc::new(RefCell::new(Some(artwork_store))),
        layers: layers.clone(),
        pictures: Rc::new(RefCell::new(Vec::new())),
        output: artwork_output,
        last_layer: Rc::new(RefCell::new(None)),
        chooser_owners: Rc::new(RefCell::new(std::collections::BTreeMap::new())),
        selected_target: Rc::new(Cell::new(ArtworkTarget::Keypad(1))),
        text_editor: Rc::new(RefCell::new(std::rc::Weak::new())),
        info: Rc::default(),
    };
    let (commands, requests) = mpsc::channel();
    let (output, events) = mpsc::channel();
    let widgets = build_widgets(
        window.clone(),
        layers.clone(),
        artwork.clone(),
        commands.clone(),
    );
    let ui = widgets.binding_ui.clone();
    let toast = widgets.toast.clone();
    let viewport = widgets.root.clone();
    let runtime = widgets.feature_runtime.clone();
    let surface = toast.wrap(&viewport);
    let stage = gtk::Fixed::new();
    stage.put(&surface, 0.0, 0.0);
    surface.set_size_request(DEFAULT_WIDTH, DEFAULT_HEIGHT);
    window.set_child(Some(&stage));
    let (device, _device_requests) = mpsc::channel();
    widgets.feature_runtime.configure(
        sdeck_plus::organization::Organization::open_at(layers.borrow().root(), &layers.borrow()),
        Ok(sdeck_plus::obs::ObsConfig::default()),
        device,
        output.clone(),
    );
    key_button(&widgets.key_labels[0]).emit_clicked();
    ui.action_picker.set_selected(4);
    ui.text_entry.set_text("toast-test");
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let worker_output = output.clone();
    let worker = thread::spawn(move || feature_runtime::run_worker(requests, worker_output, stop));
    let polling = start_event_updates(
        widgets,
        events,
        layers.clone(),
        artwork,
        commands.clone(),
        output,
    );
    window.present();
    wait_for_frame(&window);
    let directory = std::env::var_os("STREAMDECK_QA_DIR").map(std::path::PathBuf::from);
    let path = layers.borrow().root().join("layers.conf");
    for scenario in 0..5 {
        let profile = scenario >= 2;
        let failed = scenario == 1 || scenario == 4;
        let metadata_path = layers.borrow().root().join("organization.json");
        let metadata_before = std::fs::read(&metadata_path).ok();
        if failed {
            std::fs::rename(&path, path.with_extension("backup")).unwrap();
            std::fs::create_dir(&path).unwrap();
            std::fs::write(path.join("sentinel"), b"keep").unwrap();
        }
        toast.root.set_reveal_child(false);
        if scenario == 1 {
            // The binding is saved already: a write that fails needs an edit to write.
            ui.text_entry.set_text("toast-test-lost");
        }
        // The profile forms open from the tree; their button is what saves.
        let press = if scenario == 2 {
            tree_support::run_new(&runtime, "New profile\u{2026}");
            let form = runtime.new_profile_form().popover().clone();
            tree_support::entries(&form)[0].set_text("Saved profile");
            Some(tree_support::primary(&form))
        } else if profile {
            let application = if scenario == 3 {
                "ui_showcase"
            } else {
                "firefox"
            };
            let (entry, _, save) = open_rule(&runtime, "Saved profile");
            entry.set_text(application);
            Some(save)
        } else {
            None
        };
        // Subscribe before clicking, then wait for the actual worker result.
        let loop_ = glib::MainLoop::new(None, false);
        let arrived = Rc::new(Cell::new(false));
        let received = arrived.clone();
        let done = loop_.clone();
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
        match &press {
            Some(button) => button.emit_clicked(),
            None => commit_edits(&ui),
        }
        assert!(
            !toast.root.reveals_child(),
            "queued saves must not report success"
        );
        if !arrived.get() {
            loop_.run();
        }
        toast.root.disconnect(signal);
        if !timed_out.get() {
            timeout.remove();
        }
        assert!(arrived.get(), "save result did not reach the toast");
        assert_eq!(toast.tone.has_css_class("feedback-error"), failed);
        if failed {
            assert_eq!(std::fs::read(path.join("sentinel")).unwrap(), b"keep");
            assert_eq!(std::fs::read(&metadata_path).ok(), metadata_before);
            std::fs::remove_dir_all(&path).unwrap();
            std::fs::rename(path.with_extension("backup"), &path).unwrap();
            if scenario == 1 {
                // The edit that failed stays pending, to be saved when its control is
                // left: typing the stored text again takes it back.
                ui.text_entry.set_text("toast-test");
            }
        } else {
            let reopened = LayerStore::open_at(layers.borrow().root()).unwrap();
            assert_eq!(
                reopened.layers()["Base"].bindings[&Trigger::KeyPress(1)],
                Action::Emit("toast-test".into())
            );
            if profile {
                assert!(reopened.layers().contains_key("Saved profile"));
                let metadata = sdeck_plus::organization::Organization::open_at(
                    layers.borrow().root(),
                    &reopened,
                )
                .unwrap();
                assert_eq!(
                    metadata.profile_application("Saved profile"),
                    if scenario == 3 {
                        Some("ui_showcase")
                    } else {
                        None
                    }
                );
            }
        }
        for (width, height) in [(1000, 700), (640, 480)] {
            surface.set_size_request(width, height);
            // Every layout gives the surface its own minimum back, which may be larger than
            // the size looked at here: that size is given in each frame, after GTK's layout.
            let clock = surface.frame_clock().unwrap();
            let target = surface.clone();
            let held = clock.connect_layout(move |_| target.allocate(width, height, -1, None));
            wait_for_frame(&surface);
            let before = (viewport.width(), viewport.height());
            let texture = rendered_texture(&window, &surface);
            assert_eq!((texture.width(), texture.height()), (width, height));
            assert_eq!((viewport.width(), viewport.height()), before);
            let bounds = toast.root.compute_bounds(&surface).unwrap();
            assert!(bounds.x() >= 0.0 && bounds.y() >= 0.0);
            assert!(bounds.x() + bounds.width() <= width as f32 + 1.0);
            assert!(bounds.y() + bounds.height() <= height as f32 + 1.0);
            if let Some(directory) = &directory {
                texture
                    .save_to_png(
                        directory.join(format!("save-result-{scenario}-{width}x{height}.png")),
                    )
                    .unwrap();
            }
            clock.disconnect(held);
            if scenario == 3 {
                // The profile forms are popovers: each shows its primary button whole.
                for (form, file) in [
                    ("new", "profile-create-panel"),
                    ("rule", "profile-save-panel"),
                ] {
                    let popover = if form == "new" {
                        tree_support::run_new(&runtime, "New profile\u{2026}");
                        runtime.new_profile_form().popover().clone()
                    } else {
                        open_rule(&runtime, "Saved profile");
                        runtime.rule_form().popover().clone()
                    };
                    assert!(popover.is_visible());
                    wait_for_frame(&popover);
                    let button = tree_support::primary(&popover);
                    let content = popover.child().unwrap();
                    let bounds = button.compute_bounds(&content).unwrap();
                    assert!(bounds.y() >= 0.0);
                    assert!(bounds.y() + bounds.height() <= content.height() as f32 + 1.0);
                    if let Some(directory) = &directory {
                        rendered_texture(&window, &popover)
                            .save_to_png(directory.join(format!("{file}-{width}x{height}.png")))
                            .unwrap();
                    }
                    popover.popdown();
                }
            }
        }
    }
    let saved = std::fs::read(&path).unwrap();
    ui.action_picker.set_selected(1);
    ui.update_action_visibility();
    ui.text_entry.set_text("");
    toast.root.set_reveal_child(false);
    commit_edits(&ui);
    // An invalid form is not an error to dismiss: it says inline what is missing, and the
    // previous binding stays active and on disk.
    assert!(
        ui.autosave.status().text().starts_with("Not saved yet: "),
        "{}",
        ui.autosave.status().text()
    );
    assert!(!toast.root.reveals_child());
    assert_eq!(std::fs::read(&path).unwrap(), saved);
    commands.send(LayerCommand::Shutdown).unwrap();
    worker.join().unwrap();
    ui.text_entry.set_text("toast-test");
    toast.root.set_reveal_child(false);
    commit_edits(&ui);
    assert!(toast.root.reveals_child());
    assert!(toast.tone.has_css_class("feedback-error"));
    assert_eq!(std::fs::read(&path).unwrap(), saved);
    ui::assert_toast_lifecycle(&toast);
    polling.remove();
    window.destroy();
    std::fs::remove_dir_all(root).unwrap();
    eprintln!("GTK save toast executed: binding and profile creation/modification, real disk success/error, reopen, validation, closed worker, timer and dismissal");
}

#[test]
fn keyboard_worker_failure_reports_layer_error_without_process_fallback() {
    struct NoProcess;
    impl sdeck_plus::layers::ProcessRunner for NoProcess {
        fn run(&mut self, _: &[String]) -> std::io::Result<()> {
            panic!("keyboard action must not execute a process");
        }
    }
    struct DeniedKeyboard;
    impl sdeck_plus::layers::KeyboardSender for DeniedKeyboard {
        fn send(&mut self, _: &sdeck_plus::keyboard::Chord) -> std::io::Result<()> {
            Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "Could not open /dev/uinput: access denied",
            ))
        }
    }
    let mut executor = sdeck_plus::layers::ActionExecutor::new(NoProcess, DeniedKeyboard);
    let (output, receiver) = mpsc::channel();
    execute_layer_action(
        &mut executor,
        &Action::Shortcut {
            modifiers: vec![],
            key: "CTRL + D".into(),
        },
        &output,
    );
    let MonitorEvent::LayerError(error) = receiver.try_recv().unwrap() else {
        panic!("expected the existing LayerError boundary");
    };
    assert!(error.contains("Could not execute layer action"));
    assert!(error.contains("/dev/uinput: access denied"));
}

#[test]
fn explicit_shutdown_ends_worker_even_with_live_channel_senders() {
    // Given: a real, lazy worker and a sender retained by UI closures.
    let (sender, receiver) = mpsc::channel();
    let retained_sender = sender.clone();
    let (output, _events) = mpsc::channel();
    let (finished, completion) = mpsc::channel();
    let worker = thread::spawn(move || {
        feature_runtime::run_worker(receiver, output, Default::default());
        finished.send(()).unwrap();
    });
    // When: close explicitly requests shutdown.
    sender.send(LayerCommand::Shutdown).unwrap();
    // Then: the executor drops before the retained sender disappears.
    completion.recv_timeout(Duration::from_secs(3)).unwrap();
    worker.join().unwrap();
    assert!(retained_sender.send(LayerCommand::Shutdown).is_err());
}

#[test]
fn worker_toggle_identity_is_independent_for_equal_actions() {
    use sdeck_plus::desktop_actions::DesktopAction;
    use sdeck_plus::features::FeatureAction;
    struct NoProcess;
    impl sdeck_plus::layers::ProcessRunner for NoProcess {
        fn run(&mut self, _: &[String]) -> std::io::Result<()> {
            panic!("toggle cannot spawn a process");
        }
    }
    struct Recorder(std::sync::Arc<Mutex<Vec<String>>>);
    impl sdeck_plus::layers::KeyboardSender for Recorder {
        fn send(&mut self, chord: &sdeck_plus::keyboard::Chord) -> std::io::Result<()> {
            self.0.lock().unwrap().push(format!("{chord:?}"));
            Ok(())
        }
    }
    // Given: equal toggle actions on two distinct physical bindings.
    let recorded = std::sync::Arc::new(Mutex::new(Vec::new()));
    let mut executor =
        sdeck_plus::layers::ActionExecutor::new(NoProcess, Recorder(recorded.clone()));
    let action = Action::Feature(FeatureAction::Desktop(DesktopAction::ShortcutToggle {
        first: "CTRL+A".into(),
        second: "CTRL+B".into(),
    }));
    let first = binding_identity("Base", &Trigger::KeyPress(1));
    let second = binding_identity("Base", &Trigger::KeyPress(2));
    let (output, events) = mpsc::channel();
    // When: both bindings are explicitly executed twice.
    for identity in [&first, &second, &first, &second] {
        execute_layer_action_for(&mut executor, None, identity, &action, &output);
        assert!(matches!(
            events.try_recv().unwrap(),
            MonitorEvent::AppEvent { name } if name == "Action dispatched."
        ));
        assert!(matches!(
            events.try_recv().unwrap(),
            MonitorEvent::ActionDispatched
        ));
        assert!(matches!(events.try_recv(), Err(mpsc::TryRecvError::Empty)));
    }
    // Then: each binding begins with the first chord and advances independently.
    let chord = |text| {
        format!(
            "{:?}",
            sdeck_plus::keyboard::parse_chord(&[], text).unwrap()
        )
    };
    assert_eq!(
        *recorded.lock().unwrap(),
        [
            chord("CTRL+A"),
            chord("CTRL+A"),
            chord("CTRL+B"),
            chord("CTRL+B")
        ]
    );
}

#[test]
fn shutdown_preserves_latest_metadata_snapshot_without_queued_effects() {
    use sdeck_plus::organization::Organization;
    // Given: a saved page snapshot followed by a queued effect, during close.
    let root = std::env::temp_dir().join(format!(
        "streamdeck-shutdown-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let mut store = LayerStore::open_at(&root).unwrap();
    let mut organization = Organization::open_at(&root, &store).unwrap();
    organization.create_page(&mut store).unwrap();
    let (sender, receiver) = mpsc::channel();
    sender
        .send(LayerCommand::Persist(
            store.clone(),
            Some(organization.clone()),
        ))
        .unwrap();
    store
        .bind(
            store.active().to_owned().as_str(),
            Trigger::KeyPress(1),
            Action::Emit("closing-save".into()),
        )
        .unwrap();
    organization.rename_page(&store, "Closing page").unwrap();
    sender
        .send(LayerCommand::SaveBinding(store, Some(organization)))
        .unwrap();
    sender
        .send(LayerCommand::Execute {
            binding_id: "cancelled".into(),
            action: Action::Emit("cancelled".into()),
        })
        .unwrap();
    sender.send(LayerCommand::Shutdown).unwrap();
    let (output, events) = mpsc::channel();
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    // When: the real worker drains shutdown state.
    feature_runtime::run_worker(receiver, output, stop);
    // Then: metadata and selected layer persist, without admitting the effect.
    let store = LayerStore::open_at(&root).unwrap();
    assert_eq!(
        Organization::open_at(&root, &store)
            .unwrap()
            .current(&store)
            .page,
        2
    );
    assert!(events.try_recv().is_err());
    assert_eq!(
        store.layers()[store.active()].bindings[&Trigger::KeyPress(1)],
        Action::Emit("closing-save".into())
    );
    std::fs::remove_dir_all(root).unwrap();
}

fn assert_shortcut_only_menu(ui: &BindingUi) {
    let model = ui.action_picker.model().unwrap();
    let labels: Vec<_> = (0..model.n_items())
        .map(|index| {
            model
                .item(index)
                .unwrap()
                .downcast::<gtk::StringObject>()
                .unwrap()
                .string()
                .to_string()
        })
        .collect();
    assert_eq!(
        labels,
        [
            "Go to profile or page",
            "Run command",
            "Open application",
            "Shortcut",
            "Send named event",
            "More actions",
            "Play sound",
            "None",
        ]
    );
    for (index, kind) in [
        ActionKind::MoveToLayer,
        ActionKind::RunCommand,
        ActionKind::OpenApplication,
        ActionKind::Shortcut,
        ActionKind::EmitLegacy,
        ActionKind::Extended,
        ActionKind::Extended,
        ActionKind::None,
    ]
    .into_iter()
    .enumerate()
    {
        ui.action_picker.set_selected(index as u32);
        assert_eq!(ui.action_kind(), kind);
        ui.update_action_visibility();
        assert_eq!(ui.layer_target_row.is_visible(), index == 0);
        assert_eq!(ui.application_row.is_visible(), index == 2);
        assert_eq!(ui.args_row.is_visible(), index == 2);
        assert_eq!(ui.modifier_row.is_visible(), index == 3);
        assert_eq!(ui.text_row.is_visible(), matches!(index, 1 | 3 | 4));
    }
}

fn assert_unsaved_edits_are_flagged_and_shortcut_is_previewed(ui: &BindingUi) {
    let root = std::env::temp_dir().join(format!(
        "streamdeck-dirty-editor-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let layers = RefCell::new(LayerStore::open_at(&root).unwrap());
    ui.layer_picker.set_selected(0);
    ui.select_control(ControlKind::Button, Some(1), true)
        .unwrap();
    ui.load_selected_binding(&layers);
    assert!(!ui.is_dirty(), "loading must leave the editor clean");
    ui.action_picker.set_selected(3);
    ui.text_entry.set_text("p");
    ui.ctrl_mod.set_active(true);
    assert!(ui.is_dirty(), "an edit that is not saved is flagged");
    assert_eq!(ui.shortcut_preview.text(), "Presses Ctrl + P");
    // Saving treats the current fields as the new baseline.
    ui.mark_clean();
    assert!(!ui.is_dirty());
    ui.text_entry.set_text("q");
    assert!(ui.is_dirty());
    // Reloading the control discards the edits and clears the flag.
    ui.load_selected_binding(&layers);
    assert!(!ui.is_dirty());
    ui.action_picker.set_selected(3);
    ui.text_entry.set_text("not-a-key");
    assert_eq!(ui.shortcut_preview.text(), "");
    assert!(!ui.shortcut_preview.is_visible());
    let _ = std::fs::remove_dir_all(&root);
}

fn assert_legacy_keys_load_without_rewriting_and_save_as_shortcuts(ui: &BindingUi) {
    let root = std::env::temp_dir().join(format!(
        "streamdeck-legacy-editor-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let store = LayerStore::open_at(&root).unwrap();
    let config = "streamdeck-layers-v1\nlayer\t42617365\nbinding\t42617365\tk:1\tkey:72657475726e\nbinding\t42617365\tk:2\tkey:58463836556e737570706f72746564\n";
    std::fs::write(root.join("layers.conf"), config).unwrap();
    drop(store);
    let layers = RefCell::new(LayerStore::open_at(&root).unwrap());
    assert!(layers.borrow().diagnostics().is_empty());
    ui.layer_picker.set_selected(0);
    for (number, key) in [(1, "return"), (2, "XF86Unsupported")] {
        // Stale checkbox state must not leak into a modifier-free legacy action.
        ui.ctrl_mod.set_active(true);
        ui.select_control(ControlKind::Button, Some(number), true)
            .unwrap();
        ui.load_selected_binding(&layers);
        assert_eq!(ui.action_kind(), ActionKind::Shortcut);
        assert_eq!(ui.text_entry.text(), key);
        assert!(ui.shortcut_modifiers().is_empty());
        assert_eq!(
            existing_action(&layers.borrow(), "Base", &Trigger::KeyPress(number)),
            Some(Action::KeyPress { key: key.into() })
        );
        assert_eq!(
            std::fs::read_to_string(root.join("layers.conf")).unwrap(),
            config
        );
        if number == 2 {
            assert!(ui.binding_from_widgets(&layers).is_err());
            assert_eq!(
                std::fs::read_to_string(root.join("layers.conf")).unwrap(),
                config
            );
        }
    }
    ui.select_control(ControlKind::Button, Some(1), true)
        .unwrap();
    ui.load_selected_binding(&layers);
    let (layer, trigger, action) = ui.binding_from_widgets(&layers).unwrap();
    assert_eq!(trigger, Trigger::KeyPress(1));
    assert_eq!(
        action,
        Action::Shortcut {
            modifiers: vec![],
            key: "ENTER".into()
        }
    );
    layers
        .borrow_mut()
        .bind(&layer, trigger, action.clone())
        .unwrap();
    layers.borrow().persist().unwrap();
    let reloaded = LayerStore::open_at(&root).unwrap();
    assert_eq!(
        existing_action(&reloaded, "Base", &Trigger::KeyPress(1)),
        Some(action)
    );
    assert_eq!(
        existing_action(&reloaded, "Base", &Trigger::KeyPress(2)),
        Some(Action::KeyPress {
            key: "XF86Unsupported".into()
        })
    );
    eprintln!("GTK legacy key inspection, unsupported-name preservation and explicit Shortcut save assertions executed");
}

fn assert_physical_shortcut_widgets(ui: &BindingUi) {
    let path = std::env::temp_dir().join(format!("streamdeck-chord-ui-{}", std::process::id()));
    let layers = RefCell::new(LayerStore::open_at(path).unwrap());
    ui.select_control(ControlKind::Button, Some(1), true)
        .unwrap();
    ui.action_picker.set_selected(3);
    ui.clear_action_fields();
    for (text, modifier, key) in [
        ("CTRL + D", "CTRL", "D"),
        ("SUPER + RETURN", "SUPER", "ENTER"),
    ] {
        ui.text_entry.set_text(text);
        let (_, _, action) = ui.binding_from_widgets(&layers).unwrap();
        assert_eq!(
            action,
            Action::Shortcut {
                modifiers: vec![modifier.into()],
                key: key.into()
            }
        );
    }
    ui.ctrl_mod.set_active(true);
    let (_, _, action) = ui.binding_from_widgets(&layers).unwrap();
    assert_eq!(
        action,
        Action::Shortcut {
            modifiers: vec!["CTRL".into(), "SUPER".into()],
            key: "ENTER".into()
        }
    );
    ui.text_entry.set_text("CTRL +");
    assert!(ui.binding_from_widgets(&layers).is_err());
    ui.clear_action_fields();
    eprintln!("GTK physical shortcut production parser assertions executed");
}

fn assert_visual_palette_contrast() {
    let dark = include_str!("ui.css");
    let light = include_str!("ui-light.css");
    for css in [dark, light] {
        let luminance = |token: &str| {
            let prefix = format!("@define-color {token} #");
            let hex = css
                .lines()
                .find_map(|line| line.strip_prefix(&prefix))
                .unwrap();
            let channel = |offset| {
                let value =
                    f64::from(u8::from_str_radix(&hex[offset..offset + 2], 16).unwrap()) / 255.0;
                if value <= 0.04045 {
                    value / 12.92
                } else {
                    ((value + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * channel(0) + 0.7152 * channel(2) + 0.0722 * channel(4)
        };
        for (foreground, background, minimum) in [
            ("desk_control_edge", "desk_field", 3.0),
            ("desk_control_edge", "desk_surface", 3.0),
            ("desk_cyan", "desk_surface", 3.0),
            ("desk_ink", "desk_surface", 4.5),
            ("desk_muted", "desk_surface", 4.5),
            ("desk_ink", "desk_selection", 4.5),
            ("desk_bg", "desk_cyan", 4.5),
            ("desk_cyan", "desk_selection", 4.5),
        ] {
            let a = luminance(foreground);
            let b = luminance(background);
            let ratio = (a.max(b) + 0.05) / (a.min(b) + 0.05);
            assert!(
                ratio >= minimum,
                "{foreground}/{background}: {ratio:.2}:1 < {minimum}:1"
            );
        }
    }
}

fn assert_production_layout_fits() {
    assert_visual_palette_contrast();
    let window = ApplicationWindow::builder()
        .default_width(DEFAULT_WIDTH)
        .default_height(DEFAULT_HEIGHT)
        .hide_on_close(true)
        .build();
    install_style(&window);
    let layers = Rc::new(RefCell::new(
        LayerStore::open_at(
            std::env::temp_dir().join(format!("streamdeck-layout-{}", std::process::id())),
        )
        .unwrap(),
    ));
    let (_, _, store, source) = artwork_fixture("shared-editor");
    let (output, _receiver) = mpsc::channel();
    let artwork = ArtworkUi {
        store: Rc::new(RefCell::new(Some(store))),
        layers: layers.clone(),
        pictures: Rc::new(RefCell::new(Vec::new())),
        output,
        last_layer: Rc::new(RefCell::new(None)),
        chooser_owners: Rc::new(RefCell::new(std::collections::BTreeMap::new())),
        selected_target: Rc::new(Cell::new(ArtworkTarget::Keypad(1))),
        text_editor: Rc::new(RefCell::new(std::rc::Weak::new())),
        info: Rc::default(),
    };
    let (sender, commands) = mpsc::channel();
    let widgets = build_widgets(window.clone(), layers.clone(), artwork.clone(), sender);
    // What follows fills and pokes the editor as code does, to lay it out: none of it is the
    // user's edit, so none of it is saved.
    let looking = widgets.binding_ui.autosave.quiet();
    let shell = widgets.root.first_child().unwrap();
    let motion = shell.settings();
    let animations = motion.is_gtk_enable_animations();
    motion.set_gtk_enable_animations(false);
    assert!(!shell.has_css_class("motion-enabled"));
    assert!(!widgets
        .help_menu
        .popover()
        .unwrap()
        .has_css_class("motion-enabled"));
    motion.set_gtk_enable_animations(true);
    assert!(shell.has_css_class("motion-enabled"));
    assert!(widgets
        .help_menu
        .popover()
        .unwrap()
        .has_css_class("motion-enabled"));
    motion.set_gtk_enable_animations(animations);
    window.set_child(Some(&widgets.root));
    let mut artwork_buttons = Vec::new();
    collect_layout_buttons(widgets.root.upcast_ref(), &mut artwork_buttons);
    assert_eq!(
        artwork_buttons
            .iter()
            .filter(|button| button_caption(button).as_deref() == Some("Image…"))
            .count(),
        2,
        "one chooser for the key and one shared by the strip and its sections, not \
             thirteen per-target rows"
    );
    let mapped = Rc::new(Cell::new(false));
    let main_loop = glib::MainLoop::new(None, false);
    let loop_on_map = main_loop.clone();
    let mapped_on_signal = mapped.clone();
    let map_signal = window.connect_map(move |_| {
        mapped_on_signal.set(true);
        loop_on_map.quit();
    });
    let loop_on_timeout = main_loop.clone();
    let timed_out = Rc::new(Cell::new(false));
    let timeout_flag = timed_out.clone();
    let timeout = glib::timeout_add_local_once(Duration::from_secs(5), move || {
        timeout_flag.set(true);
        loop_on_timeout.quit();
    });
    // GTK may update the default size after the window manager configures it.
    assert_eq!(
        (window.default_width(), window.default_height()),
        (DEFAULT_WIDTH, DEFAULT_HEIGHT)
    );
    window.set_visible(true);
    if !mapped.get() {
        main_loop.run();
    }
    window.disconnect(map_signal);
    if !timed_out.get() {
        timeout.remove();
    }
    assert!(mapped.get(), "window did not map before timeout");
    wait_for_frame(&window);
    eprintln!(
        "GTK requested initial size {}x{}; window-manager allocation {}x{}",
        DEFAULT_WIDTH,
        DEFAULT_HEIGHT,
        window.width(),
        window.height()
    );
    // Tiling window managers can override requested defaults. Exercise the
    // actual GTK client at the requested size independently of that policy.
    window.allocate(DEFAULT_WIDTH, DEFAULT_HEIGHT, -1, None);
    assert_eq!(
        (window.width(), window.height()),
        (DEFAULT_WIDTH, DEFAULT_HEIGHT)
    );
    eprintln!("GTK actual test client allocation {DEFAULT_WIDTH}x{DEFAULT_HEIGHT} executed");
    let content = widgets.root.first_child().unwrap();
    if std::env::var_os("STREAMDECK_QA_DIR").is_some() {
        let _ = rendered_pixels(&window, &widgets.root);
    }
    assert_scrollable_workspace(&widgets, &content, &artwork, "empty");
    assert_inactive_backgrounds(&window, &widgets, &content, &artwork);
    assert_compact_responsive_regions(&widgets, &content);
    assert_sidebar_hierarchy(&widgets, &content);
    assert_shared_artwork_editor(&widgets, &content, &artwork, &source);
    // The sidebar, the canvas and the step panel fit a window of about 935 px.
    let (minimum, natural, _, _) = widgets.root.measure(Orientation::Horizontal, -1);
    eprintln!("GTK production layout horizontal minimum={minimum}, natural={natural}");
    assert!(
        minimum <= 940,
        "the smallest window is about 935px wide: {minimum}"
    );
    let compact = minimum.max(960);
    widgets.root.allocate(compact, 640, -1, None);
    assert_artwork_geometry(&artwork, &content, false);
    let empty_sizes: Vec<_> = artwork
        .pictures
        .borrow()
        .iter()
        .map(|(_, picture)| {
            let surface = picture.parent().unwrap();
            (surface.width(), surface.height())
        })
        .collect();
    // Stress real models and editors with long values, not just the empty defaults.
    let long_name = "A deliberately long layer name for layout regression";
    layers.borrow_mut().create(long_name).unwrap();
    let names = layers.borrow().names();
    let ui = &widgets.binding_ui;
    assert_shortcut_only_menu(ui);
    replace_string_list(&ui.layer_model, &names);
    ui.refresh_layer_targets(&names);
    widgets.layer_picker.set_selected(1);
    ui.status.set_text(&"long-status-".repeat(60));
    ui.text_entry.set_text(&"command ".repeat(100));
    ui.application_entry
        .set_text(&"/long-executable".repeat(60));
    ui.args_view.buffer().set_text(&"argument ".repeat(100));
    // Isolated PNG payloads exercise Picture's intrinsic aspect ratios, not
    // merely the size requests of empty visible widgets. No artwork store/device writes.
    let assets = std::env::temp_dir().join(format!(
        "streamdeck-layout-images-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&assets).unwrap();
    for (index, (target, picture)) in artwork.pictures.borrow().iter().enumerate() {
        let (width, height) = match target {
            ArtworkTarget::Keypad(_) => (120, 120),
            ArtworkTarget::TouchStripBackground => (800, 100),
            ArtworkTarget::EncoderZone(_) => (200, 100),
        };
        let image =
            gtk::gdk_pixbuf::Pixbuf::new(gtk::gdk_pixbuf::Colorspace::Rgb, false, 8, width, height)
                .unwrap();
        image.fill(0x4488ffff);
        let path = assets.join(format!("target-{index}.png"));
        image.savev(&path, "png", &[]).unwrap();
        set_picture_path(picture, Some(path));
        let paintable = picture
            .paintable()
            .expect("PNG payload loaded into Picture");
        assert_eq!(paintable.intrinsic_width(), width);
        assert_eq!(paintable.intrinsic_height(), height);
        assert!(picture.is_visible());
    }
    eprintln!("GTK production image payload assertions executed: 8 keys 120x120, strip 800x100, 4 zones 200x100");
    widgets.root.allocate(compact, 640, -1, None);
    for ((_, picture), empty_size) in artwork.pictures.borrow().iter().zip(empty_sizes) {
        let surface = picture.parent().unwrap();
        assert_eq!(
            empty_size,
            (surface.width(), surface.height()),
            "loading artwork changes surface bounds"
        );
    }
    assert_scrollable_workspace(&widgets, &content, &artwork, "loaded long values");
    // Down to the smallest window the panels allow.
    let smallest = widgets.root.measure(Orientation::Horizontal, -1).0;
    let lowest = widgets.root.measure(Orientation::Vertical, smallest).0;
    for (width, height) in [(1840, 980), (1280, 720), (compact, 640), (smallest, lowest)] {
        widgets.root.allocate(width, height, -1, None);
        assert_eq!(widgets.root.width(), width);
        assert_eq!(widgets.root.height(), height);
        // Every control takes its action from the picker: the old selector is not shown.
        assert!(!widgets.binding_ui.action_picker.is_mapped());
        let sidebar = widgets.feature_runtime.sidebar_root().unwrap();
        assert!(sidebar.is_visible());
        assert_eq!(artwork.pictures.borrow().len(), 13);
        assert_artwork_geometry(&artwork, &content, true);
        assert_sidebar_geometry(&widgets, &content);
        let horizontal = widgets.scroller.hadjustment();
        let vertical = widgets.scroller.vadjustment();
        eprintln!("GTK production allocation {width}x{height}: content {}x{}, horizontal upper/page={}/{}, vertical upper/page={}/{}",
            content.width(), content.height(), horizontal.upper(), horizontal.page_size(), vertical.upper(), vertical.page_size());
        assert_horizontal_overflow_is_layout_minimum(&widgets, width);
        assert_panel_beside_preview(&widgets, &content, width);
        assert!(sidebar.compute_bounds(&content).is_some());
        for (_, picture) in artwork.pictures.borrow().iter() {
            let controls = picture.parent().unwrap();
            assert!(controls.compute_bounds(&content).is_some());
        }
        for action in 0..5 {
            ui.action_picker.set_selected(action);
            ui.update_action_visibility();
            widgets.root.allocate(width, height, -1, None);
            assert_sidebar_geometry(&widgets, &content);
            let fields = ui.text_row.parent().unwrap().parent().unwrap();
            assert_eq!(fields.is_visible(), action != 0);
            for row in [
                &ui.text_row,
                &ui.modifier_row,
                &ui.application_row,
                &ui.args_row,
            ] {
                assert_eq!(row.parent().unwrap().is_visible(), row.is_visible());
            }
            if matches!(action, 1 | 4) {
                let field = ui.text_row.compute_bounds(&content).unwrap();
                let group = fields.compute_bounds(&content).unwrap();
                assert!(
                    (field.width() - group.width()).abs() <= 1.0,
                    "standalone action field must fill its group: {field:?}, {group:?}"
                );
            }
            if matches!(action, 2 | 3) {
                let (first, second) = if action == 2 {
                    (&ui.application_row, &ui.args_row)
                } else {
                    (&ui.text_row, &ui.modifier_row)
                };
                let first = first.compute_bounds(&content).unwrap();
                let second = second.compute_bounds(&content).unwrap();
                assert!(
                    second.x() >= first.x() + first.width() + 15.0
                        || second.y() >= first.y() + first.height() + 11.0,
                    "related action fields overlap or lose their gap: {first:?}, {second:?}"
                );
                if fields.width() < 376 {
                    assert!(second.y() > first.y(), "the narrow panel stacks its fields");
                }
            }
            let (action_minimum, _, _, _) = content.measure(Orientation::Horizontal, -1);
            assert!(
                action_minimum <= DEFAULT_WIDTH,
                "action {action} has oversized editor: {action_minimum}"
            );
            eprintln!("GTK production image-backed action {action} at {width}x{height}: content {}x{}, minimum {action_minimum}, horizontal upper/page={}/{}, vertical upper/page={}/{}",
                content.width(), content.height(), horizontal.upper(), horizontal.page_size(), vertical.upper(), vertical.page_size());
            assert_horizontal_overflow_is_layout_minimum(&widgets, width);
            assert_panel_beside_preview(&widgets, &content, width);
            for row in [
                &ui.layer_target_row,
                &ui.text_row,
                &ui.application_row,
                &ui.args_row,
                &ui.modifier_row,
            ] {
                if row.is_visible() {
                    assert_reachable(row, &widgets.scroller);
                }
            }
            let mut buttons = Vec::new();
            collect_layout_buttons(&content, &mut buttons);
            for button in buttons.iter().filter(|button| !in_popover(button)) {
                assert_reachable(button, &widgets.scroller);
            }
            eprintln!("GTK production image-backed action {action} editor/button reachability assertions executed at {width}x{height}");
        }
        let mut buttons = Vec::new();
        collect_layout_buttons(&content, &mut buttons);
        assert_eq!(
            buttons
                .iter()
                .filter(|button| button_caption(button).as_deref() == Some("Image…"))
                .count(),
            2
        );
        for button in buttons.iter().filter(|button| !in_popover(button)) {
            assert_reachable(button, &widgets.scroller);
        }
        vertical.set_value(0.0);
        eprintln!("GTK production layer/editor/artwork reachability assertions executed at {width}x{height}");
    }
    eprintln!("GTK image-backed five-action sizing matrix executed, including two-axis fallback at 640x480");
    // Wide and portrait source paintables must retain their intrinsic proportions;
    // cover performs the crop in the preview, never a rewrite of the source.
    for (index, (_, picture)) in artwork.pictures.borrow().iter().enumerate() {
        let (width, height) = if index % 2 == 0 { (320, 80) } else { (80, 320) };
        let source =
            gtk::gdk_pixbuf::Pixbuf::new(gtk::gdk_pixbuf::Colorspace::Rgb, false, 8, width, height)
                .unwrap();
        source.fill(0x88cc44ff);
        picture.set_paintable(Some(&gtk::gdk::Texture::for_pixbuf(&source)));
        assert_eq!(picture.paintable().unwrap().intrinsic_width(), width);
        assert_eq!(picture.paintable().unwrap().intrinsic_height(), height);
        assert_eq!(picture.content_fit(), gtk::ContentFit::Cover);
    }
    widgets.root.allocate(640, 480, -1, None);
    assert_artwork_geometry(&artwork, &content, true);
    eprintln!("GTK wide/portrait aspect-preserving cover assertions executed");
    let loaded_bounds: Vec<_> = artwork
        .pictures
        .borrow()
        .iter()
        .map(|(_, picture)| picture.parent().unwrap().compute_bounds(&content).unwrap())
        .collect();
    for (_, picture) in artwork.pictures.borrow().iter() {
        set_picture_path(picture, None);
    }
    widgets.root.allocate(640, 480, -1, None);
    assert_artwork_geometry(&artwork, &content, false);
    for ((_, picture), before) in artwork.pictures.borrow().iter().zip(loaded_bounds) {
        let after = picture.parent().unwrap().compute_bounds(&content).unwrap();
        assert_eq!(
            before.width(),
            after.width(),
            "clearing changes surface width"
        );
        assert_eq!(
            before.height(),
            after.height(),
            "clearing changes surface height"
        );
    }
    eprintln!("GTK empty/loaded/cleared artwork geometry assertions executed");
    let command = "echo full editor text ".repeat(40);
    layers
        .borrow_mut()
        .bind(
            long_name,
            Trigger::KeyPress(8),
            Action::Command(command.clone()),
        )
        .unwrap();
    ui.refresh_summaries(&layers);
    for label in &widgets.encoder_labels {
        let knob = label.parent().unwrap().downcast::<Button>().unwrap();
        assert!(knob.has_css_class("encoder"));
        assert_eq!(knob.width(), knob.height(), "encoder must remain circular");
        assert!(
            knob.child().unwrap().is::<Label>(),
            "knobs are artwork-free"
        );
    }
    for (target, picture) in artwork.pictures.borrow().iter() {
        if matches!(target, ArtworkTarget::EncoderZone(_)) {
            let button = picture
                .parent()
                .unwrap()
                .parent()
                .unwrap()
                .downcast::<Button>()
                .unwrap();
            ui.mark_clean();
            button.emit_clicked();
            assert_eq!(ui.control_picker.selected(), 2);
            assert_eq!(ui.event_model.n_items(), 7);
        }
    }
    let button = key_button(&widgets.key_labels[7]);
    ui.mark_clean();
    button.emit_clicked();
    assert_eq!(ui.control_number_picker.selected(), 7);
    assert_eq!(ui.text_entry.text(), command);
    assert_eq!(
        ui.summaries[7].tooltip_text().unwrap(),
        ui.summaries[7].text()
    );
    eprintln!("GTK production selection and full-editor assertions executed");
    assert_scrollable_workspace(&widgets, &content, &artwork, "cleared long values");
    capture_frontend_matrix(&window, &widgets, &artwork);
    drop(looking);
    assert_feature_integration(&window, &widgets, &layers, &commands);
    window.destroy();
}

fn capture_frontend_matrix(
    window: &ApplicationWindow,
    widgets: &MonitorWidgets,
    artwork: &ArtworkUi,
) {
    let Some(directory) = std::env::var_os("STREAMDECK_QA_DIR") else {
        return;
    };
    let directory = std::path::PathBuf::from(directory);
    let settings = widgets.root.settings();
    let theme = settings.gtk_theme_name();
    let dark = settings.is_gtk_application_prefer_dark_theme();
    for (name, prefer_dark) in [("dark", true), ("light", false)] {
        settings.set_gtk_theme_name(Some(if prefer_dark {
            "Adwaita-dark"
        } else {
            "Adwaita"
        }));
        settings.set_gtk_application_prefer_dark_theme(prefer_dark);
        capture_frontend_variant(window, widgets, artwork, &directory.join(name));
    }
    settings.set_gtk_theme_name(theme.as_deref());
    settings.set_gtk_application_prefer_dark_theme(dark);
}

fn capture_frontend_variant(
    window: &ApplicationWindow,
    widgets: &MonitorWidgets,
    artwork: &ArtworkUi,
    directory: &std::path::Path,
) {
    std::fs::create_dir_all(directory).unwrap();
    let settings = widgets.root.settings();
    let animations = settings.is_gtk_enable_animations();
    settings.set_gtk_enable_animations(false);
    // GtkFixed keeps the capture child at its requested size, independently
    // of the tiling compositor's allocation of the hosting window.
    let stage = gtk::Fixed::new();
    window.set_child(gtk::Widget::NONE);
    stage.put(&widgets.root, 0.0, 0.0);
    window.set_child(Some(&stage));
    for (width, height) in [(640, 480), (1000, 700), (1280, 800), (1840, 980)] {
        widgets.root.set_size_request(width, height);
        let capture = |name: &str| {
            widgets.scroller.vadjustment().set_value(0.0);
            let texture = rendered_texture(window, &widgets.root);
            assert_eq!((texture.width(), texture.height()), (width, height));
            assert_horizontal_overflow_is_layout_minimum(widgets, width);
            texture
                .save_to_png(directory.join(format!("{width}x{height}-{name}-top.png")))
                .unwrap();
            let adjustment = widgets.scroller.vadjustment();
            if adjustment.upper() > adjustment.page_size() {
                adjustment.set_value(adjustment.upper() - adjustment.page_size());
                rendered_texture(window, &widgets.root)
                    .save_to_png(directory.join(format!("{width}x{height}-{name}-bottom.png")))
                    .unwrap();
            }
        };
        for (name, control, number, button) in [
            (
                "key-8",
                ControlKind::Button,
                Some(8),
                key_button(&widgets.key_labels[7]),
            ),
            (
                "dial-4",
                ControlKind::Encoder,
                Some(4),
                widgets.encoder_labels[3]
                    .parent()
                    .unwrap()
                    .downcast::<Button>()
                    .unwrap(),
            ),
            (
                "touchpad",
                ControlKind::Touch,
                None,
                widgets
                    .touch_status
                    .parent()
                    .unwrap()
                    .next_sibling()
                    .unwrap()
                    .downcast::<gtk::Overlay>()
                    .unwrap()
                    .child()
                    .unwrap()
                    .downcast::<Button>()
                    .unwrap(),
            ),
        ] {
            button.emit_clicked();
            let heading = descendant_with_class(&settings_region(widgets), "control-heading")
                .unwrap()
                .downcast::<Label>()
                .unwrap();
            assert_eq!(heading.text().as_str(), control_heading(control, number));
            capture(&format!("control-{name}"));
        }
        for (target, picture) in artwork.pictures.borrow().iter() {
            if let ArtworkTarget::EncoderZone(zone) = target {
                picture
                    .parent()
                    .unwrap()
                    .parent()
                    .unwrap()
                    .downcast::<Button>()
                    .unwrap()
                    .emit_clicked();
                capture(&format!("touchpad-region-{zone}"));
            }
        }
        key_button(&widgets.key_labels[7]).emit_clicked();
        for action in [0, 1, 2, 3, 4, 6] {
            widgets.binding_ui.action_picker.set_selected(action);
            widgets.binding_ui.update_action_visibility();
            capture(&if action == 6 {
                "play-sound".to_owned()
            } else {
                format!("legacy-{action}")
            });
        }
        for (index, action) in feature_editor::examples().into_iter().enumerate() {
            widgets.binding_ui.populate_action(&Action::Feature(action));
            capture(&format!("feature-{index}"));
        }
    }
    widgets.binding_ui.action_picker.set_selected(0);
    widgets.binding_ui.update_action_visibility();
    for (width, height) in [(640, 480), (1000, 700), (1280, 800), (1840, 980)] {
        widgets.root.set_size_request(width, height);
        widgets.scroller.vadjustment().set_value(0.0);
        wait_for_frame(&widgets.root);
        {
            let (name, menu) = ("help", &widgets.help_menu);
            let panel = menu.popover().unwrap();
            // Capture on a shared desktop without outside focus changes
            // dismissing the panel between its top and scrolled-end frames.
            let autohide = panel.is_autohide();
            panel.set_autohide(false);
            menu.popup();
            let texture = rendered_texture(window, &panel);
            eprintln!(
                "GTK panel {name} at {width}x{height}: {}x{}",
                panel.width(),
                panel.height()
            );
            texture
                .save_to_png(directory.join(format!("{width}x{height}-popover-{name}.png")))
                .unwrap();
            if width == 1000 && name == "organization" {
                if let Some(docs) = std::env::var_os("STREAMDECK_QA_DOCS_DIR") {
                    let docs = std::path::PathBuf::from(docs);
                    std::fs::create_dir_all(&docs).unwrap();
                    texture
                        .save_to_png(docs.join("organize-profiles-pages.png"))
                        .unwrap();
                }
            }
            assert!(panel.width() <= width, "{name} exceeds the client width");
            assert!(panel.height() <= height, "{name} exceeds the client height");
            let content = panel.child().unwrap();
            // The configuration menu is a compact button group, while
            // organization/folders/OBS wrap their longer forms in a scroller.
            if let Ok(scroller) = content
                .last_child()
                .unwrap()
                .downcast::<gtk::ScrolledWindow>()
            {
                scroller
                    .vadjustment()
                    .set_value(scroller.vadjustment().upper() - scroller.vadjustment().page_size());
            }
            rendered_texture(window, &panel)
                .save_to_png(directory.join(format!("{width}x{height}-popover-{name}-end.png")))
                .unwrap();
            panel.popdown();
            assert!(!panel.is_visible(), "popdown dismisses the panel");
            panel.set_autohide(autohide);
        }
        page_ui_tests::capture_page_workflow(window, widgets, (width, height));
    }
    eprintln!("GTK exact-size captures executed: 640x480, 1000x700, 1280x800, 1840x980, all actions, four popovers and page workflows");
    window.set_child(gtk::Widget::NONE);
    stage.remove(&widgets.root);
    widgets.root.set_size_request(-1, -1);
    window.set_child(Some(&widgets.root));
    settings.set_gtk_enable_animations(animations);
}

fn assert_feature_integration(
    window: &ApplicationWindow,
    widgets: &MonitorWidgets,
    layers: &Rc<RefCell<LayerStore>>,
    commands: &mpsc::Receiver<LayerCommand>,
) {
    use sdeck_plus::desktop_actions::{DesktopAction, MediaCommand};
    use sdeck_plus::features::FeatureAction;
    use sdeck_plus::organization::NavigationAction;
    let ui = &widgets.binding_ui;
    ui.action_picker.set_selected(5);
    ui.feature_editor.assert_roundtrips();
    let feature = FeatureAction::Desktop(DesktopAction::Media(MediaCommand::Mute));
    // Chosen afresh in the editor's own dropdowns.
    ui.action_picker.set_selected(7);
    while commands.try_recv().is_ok() {}
    ui.action_picker.set_selected(5);
    ui.feature_editor.choose_label("Mute");
    assert_eq!(ui.action_picker.selected(), 5);
    assert!(ui.feature_editor.root.is_visible());
    assert!(!ui.modifier_row.is_visible());
    let (layer, trigger, action) = ui.binding_from_widgets(layers).unwrap();
    assert_eq!(action, Action::Feature(feature));
    let mut buttons = Vec::new();
    collect_layout_buttons(widgets.root.upcast_ref(), &mut buttons);
    let find = |label: &str| {
        buttons
            .iter()
            .find(|button| button_caption(button).as_deref() == Some(label))
            .unwrap()
    };
    commit_edits(ui);
    let queued: Vec<_> = commands.try_iter().collect();
    assert!(!queued.is_empty(), "the choice is saved");
    assert!(
        queued
            .iter()
            .all(|command| matches!(command, LayerCommand::SaveBinding(_, Some(_)))),
        "saving must not execute"
    );
    assert_eq!(
        layers.borrow().binding(&layer, &trigger),
        Some(action.clone())
    );
    ui.load_selected_binding(layers);
    assert_eq!(ui.action_picker.selected(), 5);
    find("Test action").emit_clicked();
    let LayerCommand::Execute {
        binding_id,
        action: tested,
    } = commands.try_recv().unwrap()
    else {
        panic!("explicit Test action must dispatch");
    };
    assert_eq!(binding_id, binding_identity(&layer, &trigger));
    assert_eq!(tested, action);
    assert!(commands.try_recv().is_err());

    // The direct sound option uses the existing typed audio action and save path.
    ui.action_picker.set_selected(6);
    assert!(ui.feature_editor.root.is_visible());
    assert!(!ui.application_row.is_visible());
    assert!(!ui.text_row.is_visible());
    let mut sound_entries = Vec::new();
    collect_entries(ui.feature_editor.root.upcast_ref(), &mut sound_entries);
    let path = sound_entries
        .iter()
        .find(|entry| entry.placeholder_text().as_deref() == Some("/home/user/Music/track.ogg"))
        .unwrap();
    assert!(ui.binding_from_widgets(layers).is_err());
    for extension in ["wav", "mp3", "m4a", "flac", "ogg"] {
        let filename = format!("/tmp/recorded sound.{extension}");
        path.set_text(&filename);
        let expected = Action::Feature(FeatureAction::Desktop(DesktopAction::PlayAudio {
            path: filename.into(),
        }));
        assert_eq!(ui.binding_from_widgets(layers).unwrap().2, expected);
        commit_edits(ui);
        let LayerCommand::SaveBinding(snapshot, Some(_)) = commands.try_recv().unwrap() else {
            panic!("sound save must persist without executing");
        };
        // The saved binding holds the app's link; the link names the chosen file.
        let stored = &snapshot.layers()[&layer].bindings[&trigger];
        assert_ne!(stored, &expected, "the real path is not what is stored");
        assert_eq!(
            sdeck_plus::asset_links::unlink_action(snapshot.root(), stored),
            expected
        );
        assert!(commands.try_recv().is_err());
        ui.load_selected_binding(layers);
        assert_eq!(ui.action_picker.selected(), 6);
        assert_eq!(ui.binding_from_widgets(layers).unwrap().2, expected);
        find("Test action").emit_clicked();
        let LayerCommand::Execute { action, .. } = commands.try_recv().unwrap() else {
            panic!("explicit sound test must dispatch playback");
        };
        assert_eq!(action, expected);
        assert!(commands.try_recv().is_err());
    }

    // Remove deletes the binding, and the toast's Undo can bring it back.
    let removed_action = layers.borrow().binding(&layer, &trigger).unwrap();
    find("Remove").emit_clicked();
    while commands.try_recv().is_ok() {}
    assert!(layers.borrow().binding(&layer, &trigger).is_none());
    let toast = &widgets.toast;
    assert!(toast.action.is_visible());
    toast.action.emit_clicked();
    assert_eq!(
        layers.borrow().binding(&layer, &trigger),
        Some(removed_action)
    );
    assert!(matches!(
        commands.try_recv().unwrap(),
        LayerCommand::SaveBinding(..)
    ));
    assert!(!toast.root.reveals_child());
    while commands.try_recv().is_ok() {}

    let original = layers.borrow().active().to_owned();
    let keys = layers.borrow().names();
    let runtime = &widgets.feature_runtime;
    let folder_count = || {
        runtime
            .organization_snapshot()
            .folders(&layers.borrow())
            .len()
    };
    let new_page = || {
        let profile = runtime
            .organization_snapshot()
            .current(&layers.borrow())
            .profile;
        tree_support::run_new(runtime, &format!("New page in {profile}"));
        tree_support::name_form(runtime)
    };
    let previous_count = folder_count();
    let form = new_page();
    assert_eq!(
        layers.borrow().names(),
        keys,
        "prompting must not create a page"
    );
    tree_support::cancel(&form).emit_clicked();
    assert_eq!(layers.borrow().active(), original);
    assert!(commands.try_recv().is_err());
    let form = new_page();
    tree_support::primary(&form).emit_clicked();
    assert!(form.is_visible(), "invalid names keep the form open");
    assert_eq!(layers.borrow().names(), keys);
    assert!(commands.try_recv().is_err());
    tree_support::submit_name(runtime, "Audio Mix");
    let active = layers.borrow().active().to_owned();
    assert_ne!(active, original);
    let LayerCommand::Persist(snapshot, Some(metadata)) = commands.try_recv().unwrap() else {
        panic!("named page creation persists metadata without executing");
    };
    assert_eq!(metadata.current(&snapshot).page_name, "Audio Mix");
    assert_eq!(metadata.current(&snapshot).page, 2);
    assert_eq!(ui.layer_picker.selected(), layer_index(layers, &active));
    assert!(commands.try_recv().is_err());

    tree_support::run(runtime, "Audio Mix", "Rename page\u{2026}");
    let form = tree_support::name_form(runtime);
    let page_name = tree_support::entries(&form).remove(0);
    assert_eq!(page_name.text(), "Audio Mix");
    page_name.set_text("");
    tree_support::primary(&form).emit_clicked();
    assert!(form.is_visible());
    assert_eq!(layers.borrow().active(), active);
    assert!(commands.try_recv().is_err());
    page_name.set_text("Keyboard Mix");
    page_name.emit_activate();
    let LayerCommand::Persist(snapshot, Some(metadata)) = commands.try_recv().unwrap() else {
        panic!("Enter must save the valid page name from its form");
    };
    assert_eq!(metadata.current(&snapshot).page_name, "Keyboard Mix");
    assert_eq!(snapshot.active(), active);
    assert!(commands.try_recv().is_err());

    assert_eq!(folder_count(), 0);
    tree_support::run(runtime, "Keyboard Mix", "New folder on this page\u{2026}");
    tree_support::submit_name(runtime, "Studio");
    assert_eq!(
        layers.borrow().active(),
        active,
        "creating keeps the owning page selected"
    );
    assert_eq!(folder_count(), 1);
    while commands.try_recv().is_ok() {}
    tree_support::run(runtime, "Studio", "Open folder");
    let folder_key = layers.borrow().active().to_owned();
    assert_ne!(folder_key, active);
    assert_eq!(folder_count(), 0);
    tree_support::arrow(runtime, "Parent").emit_clicked();
    assert_eq!(folder_count(), 1);
    assert_eq!(
        layers.borrow().active(),
        active,
        "Parent returns to the owning page"
    );
    tree_support::arrow(runtime, "Previous").emit_clicked();
    assert_eq!(layers.borrow().active(), original);
    assert_eq!(folder_count(), previous_count);
    tree_support::arrow(runtime, "Next").emit_clicked();
    assert_eq!(layers.borrow().active(), active);
    assert_eq!(folder_count(), 1);
    // The empty page was reached by navigation: a control is chosen to link it to.
    key_button(&widgets.key_labels[0]).emit_clicked();
    while commands.try_recv().is_ok() {}
    let menu = tree_support::menu_of(runtime, "Studio");
    let (caption, link) = tree_support::commands(&menu)
        .into_iter()
        .find(|(caption, _)| caption.starts_with("Link to "))
        .expect("the folder's Link command");
    assert_eq!(caption, "Link to Key 1");
    link.emit_clicked();
    let LayerCommand::SaveBinding(snapshot, Some(_)) = commands.try_recv().unwrap() else {
        panic!("linking must save without entering the folder");
    };
    assert_eq!(snapshot.active(), active);
    assert_eq!(layers.borrow().active(), active);
    assert_eq!(
        ui.binding_from_widgets(layers).unwrap().2,
        Action::Feature(FeatureAction::Navigation(NavigationAction::OpenFolder(
            "Studio".into()
        )))
    );
    assert!(commands.try_recv().is_err());
    tree_support::run(runtime, "Studio", "Open folder");
    assert_eq!(layers.borrow().active(), folder_key);
    assert_eq!(folder_count(), 0);
    tree_support::arrow(runtime, "Parent").emit_clicked();
    while commands.try_recv().is_ok() {}
    tree_support::run(runtime, "Studio", "Delete folder\u{2026}");
    tree_support::question(runtime).response(ResponseType::Cancel);
    assert!(layers.borrow().layers().contains_key(&folder_key));
    assert_eq!(folder_count(), 1);
    assert!(commands.try_recv().is_err());
    tree_support::run(runtime, "Studio", "Delete folder\u{2026}");
    tree_support::question(runtime).response(ResponseType::Accept);
    assert!(!layers.borrow().layers().contains_key(&folder_key));
    assert_eq!(layers.borrow().active(), active);
    assert_eq!(folder_count(), 0);
    assert!(matches!(
        commands.try_recv().unwrap(),
        LayerCommand::Persist(_, Some(_))
    ));
    assert!(commands.try_recv().is_err());
    tree_support::run(runtime, "Keyboard Mix", "Delete page\u{2026}");
    tree_support::question(runtime).response(ResponseType::Cancel);
    assert!(layers.borrow().layers().contains_key(&active));
    assert!(commands.try_recv().is_err());
    tree_support::run(runtime, "Keyboard Mix", "Delete page\u{2026}");
    tree_support::question(runtime).response(ResponseType::Accept);
    assert!(!layers.borrow().layers().contains_key(&active));
    assert_eq!(layers.borrow().active(), original);
    assert!(matches!(
        commands.try_recv().unwrap(),
        LayerCommand::Persist(_, Some(_))
    ));
    assert!(commands.try_recv().is_err());
    eprintln!("GTK named-page forms, rename, local folder links, parent navigation and confirmed deletions executed");

    widgets.feature_runtime.execute(
        "timer-test".into(),
        Action::Feature(FeatureAction::Timer { seconds: 60 }),
    );
    widgets
        .feature_runtime
        .report("A separate action failed.", true);
    assert!(widgets
        .feature_runtime
        .status
        .has_css_class("feedback-error"));
    widgets.feature_runtime.report("Action completed.", false);
    assert!(widgets
        .feature_runtime
        .status
        .has_css_class("feedback-success"));
    assert!(!widgets
        .feature_runtime
        .status
        .has_css_class("feedback-error"));
    widgets.feature_runtime.status.set_text("Action queued.");
    assert!(!widgets
        .feature_runtime
        .status
        .has_css_class("feedback-success"));
    assert!(widgets.feature_runtime.timer_status.text().contains("60"));
    widgets.feature_runtime.execute(
        "timer-test".into(),
        Action::Feature(FeatureAction::CancelTimer),
    );
    assert!(!widgets.feature_runtime.timer_active());
    let complete = Rc::new(Cell::new(false));
    let loop_ = glib::MainLoop::new(None, false);
    let loop_on_completion = loop_.clone();
    let completed_signal = complete.clone();
    let signal = widgets
        .feature_runtime
        .timer_status
        .connect_label_notify(move |label| {
            if label.text() == "Timer complete." {
                completed_signal.set(true);
                loop_on_completion.quit();
            }
        });
    let timed_out = Rc::new(Cell::new(false));
    let timeout_flag = timed_out.clone();
    let loop_on_timeout = loop_.clone();
    let timeout = glib::timeout_add_local_once(Duration::from_secs(4), move || {
        timeout_flag.set(true);
        loop_on_timeout.quit();
    });
    widgets.feature_runtime.execute(
        "timer-test".into(),
        Action::Feature(FeatureAction::Timer { seconds: 1 }),
    );
    loop_.run();
    widgets.feature_runtime.timer_status.disconnect(signal);
    if !timed_out.get() {
        timeout.remove();
    }
    assert!(complete.get());
    assert!(widgets
        .feature_runtime
        .timer_status
        .has_css_class("feedback-success"));
    assert!(!widgets.feature_runtime.timer_active());
    widgets.feature_runtime.cancel_timer();
    widgets.feature_runtime.obs_form().open();
    let obs_entries = tree_support::entries(widgets.feature_runtime.obs_form().popover());
    assert_eq!(obs_entries.len(), 2);
    assert!(
        !obs_entries[1].property::<bool>("visibility"),
        "OBS password must be masked"
    );
    obs_entries[0].set_text("ws://127.0.0.1:4456");
    obs_entries[1].set_text("fixture-password");
    while commands.try_recv().is_ok() {}
    find("Test connection").emit_clicked();
    let LayerCommand::ObsProbe(config) = commands.try_recv().unwrap() else {
        panic!("connection test only probes");
    };
    assert_eq!(config.endpoint, "ws://127.0.0.1:4456");
    assert_eq!(config.password, "fixture-password");
    assert!(commands.try_recv().is_err());
    // The form takes the next request once the test has answered.
    widgets.feature_runtime.report(
        "OBS connected · Scene: Main · Recording: off · Streaming: off",
        false,
    );
    find("Save settings").emit_clicked();
    assert!(matches!(
        commands.try_recv().unwrap(),
        LayerCommand::ObsSave(_)
    ));
    assert!(commands.try_recv().is_err());
    capture_feature_states(window, widgets, layers);
    widgets.feature_runtime.execute(
        "timer-test".into(),
        Action::Feature(FeatureAction::Timer { seconds: 60 }),
    );
    window.close();
    assert!(
        widgets.feature_runtime.timer_active(),
        "closing configuration retains timer source"
    );
    widgets.feature_runtime.cancel_timer();
    assert!(!widgets.feature_runtime.timer_active());
    eprintln!("GTK feature integration: all typed roundtrips, save/reload, explicit Test dispatch, organization controls, timer completion/cancel/hide");
}

fn collect_entries(widget: &gtk::Widget, entries: &mut Vec<Entry>) {
    if let Some(entry) = widget.downcast_ref::<Entry>() {
        entries.push(entry.clone());
    }
    let mut child = widget.first_child();
    while let Some(current) = child {
        child = current.next_sibling();
        collect_entries(&current, entries);
    }
}

fn capture_feature_states(
    window: &ApplicationWindow,
    widgets: &MonitorWidgets,
    layers: &Rc<RefCell<LayerStore>>,
) {
    let Some(directory) = std::env::var_os("STREAMDECK_QA_DIR") else {
        return;
    };
    let directory = std::path::PathBuf::from(directory);
    std::fs::create_dir_all(&directory).unwrap();
    // Keep the real widgets mapped, but let their test viewport dimensions
    // be independent of a tiling window manager's native allocation.
    let stage = gtk::Fixed::new();
    window.set_child(None::<&gtk::Widget>);
    stage.put(&widgets.root, 0.0, 0.0);
    window.set_child(Some(&stage));
    for (width, height) in [(1000, 700), (1280, 800)] {
        widgets.root.set_size_request(width, height);
        let capture = |name: &str| {
            widgets.root.allocate(width, height, -1, None);
            let texture = rendered_texture(window, &widgets.root);
            assert_eq!((texture.width(), texture.height()), (width, height));
            let path = directory.join(format!("{name}-{width}x{height}.png"));
            texture.save_to_png(&path).unwrap();
        };
        widgets.binding_ui.action_picker.set_selected(0);
        widgets.binding_ui.update_action_visibility();
        capture("main-navigation");
        widgets.feature_runtime.obs_form().open();
        let popover = widgets.feature_runtime.obs_form().popover().clone();
        let texture = rendered_texture(window, &popover);
        texture
            .save_to_png(directory.join(format!("obs-settings-{width}x{height}.png")))
            .unwrap();
        popover.popdown();
        widgets.binding_ui.action_picker.set_selected(5);
        widgets.binding_ui.update_action_visibility();
        for category in 0..5 {
            widgets.binding_ui.feature_editor.select_category(category);
            capture(&format!("category-{category}-default"));
        }
        for (index, action) in feature_editor::examples().iter().enumerate() {
            widgets.binding_ui.feature_editor.populate(action);
            assert_eq!(widgets.binding_ui.feature_editor.parse().unwrap(), *action);
            capture(&format!("feature-{index:02}-populated"));
        }
        let ui = &widgets.binding_ui;
        widgets.encoder_labels[2]
            .ancestor(Button::static_type())
            .unwrap()
            .downcast::<Button>()
            .unwrap()
            .emit_clicked();
        ui.event_picker.set_selected(2);
        ui.populate_action(&Action::Feature(
            sdeck_plus::features::FeatureAction::Desktop(
                sdeck_plus::desktop_actions::DesktopAction::Media(
                    sdeck_plus::desktop_actions::MediaCommand::VolumeDown,
                ),
            ),
        ));
        assert_eq!(
            ui.binding_from_widgets(layers).unwrap().1,
            Trigger::EncoderCounterClockwise(3)
        );
        capture("encoder-counterclockwise-volume");
        ui.event_picker.set_selected(1);
        ui.populate_action(&Action::Feature(
            sdeck_plus::features::FeatureAction::Device(
                sdeck_plus::device_control::DeviceAction::AdjustBrightness(5),
            ),
        ));
        assert_eq!(
            ui.binding_from_widgets(layers).unwrap().1,
            Trigger::EncoderClockwise(3)
        );
        capture("encoder-clockwise-brightness");
        widgets
            .touch_status
            .parent()
            .unwrap()
            .next_sibling()
            .unwrap()
            .downcast::<gtk::Overlay>()
            .unwrap()
            .child()
            .unwrap()
            .downcast::<Button>()
            .unwrap()
            .emit_clicked();
        ui.event_picker.set_selected(3);
        ui.populate_action(&Action::Feature(
            sdeck_plus::features::FeatureAction::Navigation(
                sdeck_plus::organization::NavigationAction::NextPage,
            ),
        ));
        assert_eq!(
            ui.binding_from_widgets(layers).unwrap().1,
            Trigger::TouchSwipe(sdeck_plus::layers::SwipeDirection::Left)
        );
        capture("touch-swipe-navigation");
    }
    window.set_child(None::<&gtk::Widget>);
    stage.remove(&widgets.root);
    widgets.root.set_size_request(-1, -1);
    window.set_child(Some(&widgets.root));
    eprintln!(
        "GTK actual Gsk rendered feature captures saved to {}",
        directory.display()
    );
}

fn assert_shared_artwork_editor(
    widgets: &MonitorWidgets,
    content: &gtk::Widget,
    artwork: &ArtworkUi,
    source: &std::path::Path,
) {
    let picker = &widgets.target_picker;
    assert_eq!(picker.model().unwrap().n_items(), 5);
    let mut buttons = Vec::new();
    collect_layout_buttons(content, &mut buttons);
    let clear = buttons
        .iter()
        .find(|b| button_caption(b).as_deref() == Some("Clear"))
        .unwrap();
    assert!(clear.is_sensitive());
    // Key 1 is the initial target and the picker starts on entry 0: move it so
    // selecting entry 0 below is a real change.
    picker.set_selected(1);
    for (index, target) in ArtworkTarget::TOUCH.into_iter().enumerate() {
        picker.set_selected(index as u32);
        assert_eq!(artwork.selected_target.get(), target);
        let owner = artwork.capture_owner();
        picker.set_selected(((index + 1) % 5) as u32);
        // Encoder selection changes only the binding, never the image target.
        let encoder = widgets.encoder_labels[index % 4]
            .parent()
            .unwrap()
            .downcast::<Button>()
            .unwrap();
        let explicit_target = artwork.selected_target.get();
        encoder.emit_clicked();
        assert_eq!(artwork.selected_target.get(), explicit_target);
        assert_eq!(widgets.binding_ui.control_picker.selected(), 1);
        artwork.import(&owner, source).unwrap();
        assert!(artwork
            .store
            .borrow()
            .as_ref()
            .unwrap()
            .assigned_path_in_layer("Base", target)
            .is_some());
        picker.set_selected(index as u32);
        clear.emit_clicked();
        assert!(artwork
            .store
            .borrow()
            .as_ref()
            .unwrap()
            .assigned_path_in_layer("Base", target)
            .is_none());
    }
    // The same shared Clear must use the active layer, unlike a captured chooser.
    artwork.layers.borrow_mut().create("Studio").unwrap();
    picker.set_selected(0);
    let owner = artwork.capture_owner();
    artwork.layers.borrow_mut().select("Studio");
    key_button(&widgets.key_labels[7]).emit_clicked();
    assert_eq!(artwork.selected_target.get(), ArtworkTarget::Keypad(8));
    artwork.import(&owner, source).unwrap();
    // Keys do not move the picker: change entry, then return to the strip.
    picker.set_selected(1);
    picker.set_selected(0);
    assert_eq!(
        artwork.selected_target.get(),
        ArtworkTarget::TouchStripBackground
    );
    clear.emit_clicked();
    assert!(artwork
        .store
        .borrow()
        .as_ref()
        .unwrap()
        .assigned_path_in_layer("Base", ArtworkTarget::TouchStripBackground)
        .is_some());
    assert!(artwork
        .store
        .borrow()
        .as_ref()
        .unwrap()
        .assigned_path_in_layer("Studio", ArtworkTarget::TouchStripBackground)
        .is_none());
    // Restore the layer models so the existing long-value matrix stays meaningful.
    artwork
        .remove_layer(layer_index(&artwork.layers, "Studio") as usize)
        .unwrap();
    artwork.layers.borrow_mut().select("Base");
    clear.emit_clicked();
    for (target, picture) in artwork.pictures.borrow().iter() {
        match target {
            ArtworkTarget::Keypad(key) => {
                let button = key_button(&widgets.key_labels[*key as usize - 1]);
                button.emit_clicked();
                assert_eq!(artwork.selected_target.get(), *target);
                assert_eq!(
                    widgets.binding_ui.control_number_picker.selected(),
                    *key as u32 - 1
                );
            }
            ArtworkTarget::EncoderZone(zone) => {
                picture
                    .parent()
                    .unwrap()
                    .parent()
                    .unwrap()
                    .downcast::<Button>()
                    .unwrap()
                    .emit_clicked();
                assert_eq!(artwork.selected_target.get(), *target);
                assert_eq!(widgets.binding_ui.control_picker.selected(), 2);
                assert_eq!(widgets.binding_ui.control_number(), Some(*zone));
                assert_eq!(widgets.binding_ui.event_model.n_items(), 7);
                let heading = descendant_with_class(&settings_region(widgets), "control-heading")
                    .unwrap()
                    .downcast::<Label>()
                    .unwrap();
                assert_eq!(
                    heading.text().as_str(),
                    control_heading(ControlKind::Touch, Some(*zone))
                );
                key_button(&widgets.key_labels[0]).emit_clicked();
                assert_eq!(
                    heading.text().as_str(),
                    control_heading(ControlKind::Button, Some(1))
                );
            }
            ArtworkTarget::TouchStripBackground => {
                // Keys leave the picker alone: move it so entry 0 is a real change.
                picker.set_selected(1);
                picker.set_selected(
                    ArtworkTarget::TOUCH
                        .iter()
                        .position(|t| t == target)
                        .unwrap() as u32,
                );
                assert_eq!(artwork.selected_target.get(), *target);
            }
        }
    }
    eprintln!("GTK shared editor executed: all 13 assign/clear paths (keys via their buttons), key/zone/background selection, encoder independence, chooser target/layer capture and active-layer Clear");
}

fn assert_scrollable_workspace(
    widgets: &MonitorWidgets,
    content: &gtk::Widget,
    artwork: &ArtworkUi,
    phase: &str,
) {
    for action in 0..5 {
        widgets.binding_ui.action_picker.set_selected(action);
        widgets.binding_ui.update_action_visibility();
        // The three panels should fit even at the former, shorter default height.
        widgets.root.allocate(DEFAULT_WIDTH, 700, -1, None);
        let minimum = content.measure(Orientation::Vertical, DEFAULT_WIDTH - 48).0;
        let horizontal = widgets.scroller.hadjustment();
        let vertical = widgets.scroller.vadjustment();
        // Editing below the fold may have scrolled to the focused field.
        // Reset the viewport for the geometry matrix, not application state.
        vertical.set_value(0.0);
        eprintln!("GTK scrollable workspace {phase} action {action}: height-for-width(924)={minimum}, allocation={}x{}, upper/page={}/{}, {}/{}", content.width(), content.height(), horizontal.upper(), horizontal.page_size(), vertical.upper(), vertical.page_size());
        assert!(
            horizontal.upper() <= horizontal.page_size(),
            "normal width scrolls"
        );
        assert!(
            vertical.upper() <= vertical.page_size(),
            "the step panel fits beside the preview"
        );
        assert_eq!(horizontal.value(), 0.0);
        assert_eq!(vertical.value(), 0.0);
        assert_visible_bounds(content, &widgets.root);
        let editor = settings_region(widgets).compute_bounds(content).unwrap();
        let preview = device_canvas(widgets).compute_bounds(content).unwrap();
        assert!(editor.x() >= preview.x() + preview.width() - 1.0);
        assert_eq!(widgets.key_labels.len(), 8);
        for (index, label) in widgets.key_labels.iter().enumerate() {
            let button = key_button(label);
            assert!(!label.is_visible(), "key name overlay visible: {phase}");
            assert!(button
                .tooltip_text()
                .unwrap()
                .contains(&(index + 1).to_string()));
            for pressed in [true, false] {
                label.set_text(&format!(
                    "KEY {} · {}",
                    index + 1,
                    if pressed { "PRESSED" } else { "IDLE" }
                ));
                set_active(label, pressed);
                assert!(
                    !label.is_visible(),
                    "live update revealed key name: {phase}"
                );
                assert_eq!(
                    label.parent().unwrap().has_css_class("control-active"),
                    pressed
                );
            }
        }
        eprintln!("GTK hidden key overlays and live updates executed: {phase}");
        assert_eq!(widgets.encoder_labels.len(), 4);
        let selected = widgets
            .key_labels
            .iter()
            .map(key_button)
            .find(|button| button.has_css_class("control-selected"));
        for (index, label) in widgets.encoder_labels.iter().enumerate() {
            let knob = label.parent().unwrap().downcast::<Button>().unwrap();
            assert!(!label.is_visible(), "dial legend visible: {phase}");
            assert!(knob
                .tooltip_text()
                .unwrap()
                .contains(&format!("Dial {}", index + 1)));
            // The checks above poke the editor directly; treat it as saved.
            widgets.binding_ui.mark_clean();
            knob.emit_clicked();
            assert!(knob.has_css_class("control-selected"));
            label.set_text(&format!("DIAL {}\n3 ticks · +3", index + 1));
            assert!(
                !label.is_visible(),
                "rotation revealed dial legend: {phase}"
            );
            for pressed in [true, false] {
                label.set_text(&format!(
                    "DIAL {}\n{} · 3 ticks",
                    index + 1,
                    if pressed { "PRESSED" } else { "IDLE" }
                ));
                set_active(label, pressed);
                assert!(!label.is_visible(), "press revealed dial legend: {phase}");
                assert_eq!(knob.has_css_class("control-active"), pressed);
                assert!(knob.has_css_class("control-selected"));
            }
        }
        if let Some(button) = selected {
            button.emit_clicked();
        }
        eprintln!("GTK hidden dial legends, tooltip identities and selected/live surfaces executed: {phase}");
        assert_eq!(widgets.binding_ui.summaries.len(), 13);
        assert_artwork_geometry(artwork, content, phase == "loaded long values");
        let settings = sidebar_settings(widgets);
        let device = device_canvas(widgets);
        let settings_bounds = settings_region(widgets).compute_bounds(content).unwrap();
        let device_bounds = device.compute_bounds(content).unwrap();
        eprintln!(
            "GTK aligned panels {phase} action {action}: settings={}, preview={}, top={}/{}",
            settings_bounds.height(),
            device_bounds.height(),
            settings_bounds.y(),
            device_bounds.y()
        );
        assert_eq!(settings.clone().downcast::<GtkBox>().unwrap().spacing(), 10);
        assert!(settings_bounds.x() >= device_bounds.x() + device_bounds.width() - 1.0);
        let scale = preview_scale(widgets);
        assert!(
            (device_bounds.height() - 428.0 * scale).abs() <= 1.0,
            "preview card scales uniformly, never stretches: {device_bounds:?} at {scale}"
        );
        let bounds = content.compute_bounds(&widgets.root).unwrap();
        assert_eq!(bounds.y(), 0.0, "the header stays flush with the window");
        let window_width = DEFAULT_WIDTH as f32;
        assert_eq!(
            bounds.width(),
            window_width,
            "shell uses the full window width"
        );
        assert!((bounds.x() + bounds.width() / 2.0 - window_width / 2.0).abs() <= 1.0);
        assert!(
            !widgets.artwork_section.is_visible(),
            "the strip's picture controls are hidden while a key is selected"
        );
        assert!(widgets.feature_runtime.sidebar_root().unwrap().is_visible());
        // A selected key has one event and takes its action from the catalog.
        assert!(!widgets.binding_ui.action_picker.is_mapped());
        assert!(!widgets.binding_ui.event_picker.is_mapped());
    }
    eprintln!("GTK 1120x700 {phase} five-action scrollable workspace assertions executed");
}

fn assert_visible_bounds(widget: &gtk::Widget, root: &impl IsA<gtk::Widget>) {
    // Overlay scrollbars belong to their scroller, not to the content measure.
    if !widget.is_visible() || widget.is::<gtk::Scrollbar>() {
        return;
    }
    if let Some(label) = widget.downcast_ref::<Label>() {
        assert_ne!(label.text(), "LAST EVENT");
    }
    assert!(!widget.has_css_class("events-card"));
    let bounds = widget.compute_bounds(root).unwrap();
    assert!(
        bounds.x() >= -1.0 && bounds.x() + bounds.width() <= root.width() as f32 + 1.0,
        "widget {} outside client width: {bounds:?}",
        widget.type_().name()
    );
    // Internal entry/textview contents may intentionally scroll long editable text.
    if widget.is::<Entry>() || widget.is::<TextView>() || widget.is::<gtk::DropDown>() {
        return;
    }
    let mut child = widget.first_child();
    while let Some(current) = child {
        child = current.next_sibling();
        assert_visible_bounds(&current, root);
    }
}

fn rendered_pixels(window: &ApplicationWindow, widget: &impl IsA<gtk::Widget>) -> Vec<u8> {
    let widget = widget.as_ref();
    let texture = rendered_texture(window, widget);
    if let Some(directory) = std::env::var_os("STREAMDECK_QA_DIR") {
        static FRAME: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let directory = std::path::PathBuf::from(directory);
        std::fs::create_dir_all(&directory).unwrap();
        let index = FRAME.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        texture
            .save_to_png(directory.join(format!("render-{index}.png")))
            .unwrap();
    }
    let mut pixels = vec![0; widget.width() as usize * widget.height() as usize * 4];
    texture.download(&mut pixels, widget.width() as usize * 4);
    pixels
}

fn wait_for_frame(widget: &impl IsA<gtk::Widget>) {
    let clock = widget.as_ref().frame_clock().expect("mapped frame clock");
    let main_loop = glib::MainLoop::new(None, false);
    let painted = Rc::new(Cell::new(false));
    let painted_signal = painted.clone();
    let loop_on_paint = main_loop.clone();
    let baseline = clock.frame_counter();
    let signal = clock.connect_after_paint(move |clock| {
        if clock.frame_counter() > baseline {
            painted_signal.set(true);
            loop_on_paint.quit();
        }
    });
    let timed_out = Rc::new(Cell::new(false));
    let timeout_flag = timed_out.clone();
    let loop_on_timeout = main_loop.clone();
    let timeout = glib::timeout_add_local_once(Duration::from_secs(5), move || {
        timeout_flag.set(true);
        loop_on_timeout.quit();
    });
    widget.as_ref().queue_draw();
    clock.request_phase(
        gtk::gdk::FrameClockPhase::UPDATE
            | gtk::gdk::FrameClockPhase::LAYOUT
            | gtk::gdk::FrameClockPhase::PAINT
            | gtk::gdk::FrameClockPhase::AFTER_PAINT,
    );
    main_loop.run();
    clock.disconnect(signal);
    if !timed_out.get() {
        timeout.remove();
    }
    assert!(painted.get(), "GTK did not render before timeout");
}

fn rendered_texture(
    window: &impl IsA<gtk::Native>,
    widget: &impl IsA<gtk::Widget>,
) -> gtk::gdk::Texture {
    rendered_texture_with(&window.renderer().unwrap(), widget)
}

/// [`rendered_texture`] drawn by `renderer` instead of the window's own renderer.
fn rendered_texture_with(
    renderer: &gtk::gsk::Renderer,
    widget: &impl IsA<gtk::Widget>,
) -> gtk::gdk::Texture {
    let widget = widget.as_ref();
    let paintable = gtk::WidgetPaintable::new(Some(widget));
    let renderer = renderer.clone();
    let main_loop = glib::MainLoop::new(None, false);
    let captured = Rc::new(RefCell::new(None));
    let result = captured.clone();
    let done = main_loop.clone();
    let target = widget.clone();
    let capture = Rc::new(move || {
        let snapshot = gtk::Snapshot::new();
        gtk::WidgetPaintable::new(Some(&target)).snapshot(
            &snapshot,
            f64::from(target.width()),
            f64::from(target.height()),
        );
        if let Some(node) = snapshot.to_node() {
            *result.borrow_mut() = Some(renderer.render_texture(
                &node,
                Some(&gtk::graphene::Rect::new(
                    0.0,
                    0.0,
                    target.width() as f32,
                    target.height() as f32,
                )),
            ));
            done.quit();
        }
    });
    let clock = widget.frame_clock().unwrap();
    let phases = gtk::gdk::FrameClockPhase::UPDATE
        | gtk::gdk::FrameClockPhase::LAYOUT
        | gtk::gdk::FrameClockPhase::PAINT
        | gtk::gdk::FrameClockPhase::AFTER_PAINT;
    let redraw = clock.clone();
    let invalidated = paintable.connect_invalidate_contents(move |_| redraw.request_phase(phases));
    let baseline = clock.frame_counter();
    let callback = capture.clone();
    let painted = clock.connect_after_paint(move |clock| {
        if clock.frame_counter() > baseline {
            callback();
        }
    });
    let expired = Rc::new(Cell::new(false));
    let flag = expired.clone();
    let done = main_loop.clone();
    let deadline = glib::timeout_add_local_once(Duration::from_secs(10), move || {
        flag.set(true);
        done.quit();
    });
    widget.queue_draw();
    clock.request_phase(phases);
    if captured.borrow().is_none() {
        main_loop.run();
    }
    paintable.disconnect(invalidated);
    clock.disconnect(painted);
    if !expired.get() {
        deadline.remove();
    }
    assert!(
        !expired.get(),
        "GTK content was not published: {} visible={} mapped={} size={}x{}",
        widget.type_().name(),
        widget.is_visible(),
        widget.is_mapped(),
        widget.width(),
        widget.height()
    );
    let texture = captured.borrow_mut().take().expect("published GTK content");
    texture
}

fn assert_inactive_backgrounds(
    window: &ApplicationWindow,
    widgets: &MonitorWidgets,
    content: &gtk::Widget,
    artwork: &ArtworkUi,
) {
    if let Some(directory) = std::env::var_os("STREAMDECK_QA_DIR") {
        std::fs::create_dir_all(&directory).unwrap();
        rendered_texture(window, &widgets.root)
            .save_to_png(std::path::PathBuf::from(directory).join("studio-shell.png"))
            .unwrap();
    }
    let background = |widget: &gtk::Widget, x: usize, y: usize| {
        let pixels = rendered_pixels(window, widget);
        let offset = (y * widget.width() as usize + x) * 4;
        pixels[offset..offset + 4].to_vec()
    };
    let header = background(window.upcast_ref(), 5, 5);
    assert_eq!(header[3], 255);
    let device = device_canvas(widgets);
    let settings = settings_region(widgets);
    assert_eq!(
        background(&settings, 3, settings.height() as usize / 2),
        header,
        "the header and the step panel share a continuous surface"
    );
    let canvas = descendant_with_class(content, "studio-canvas").unwrap();
    let expected = background(&canvas, 3, 3);
    assert_ne!(
        expected, header,
        "the canvas contrasts with the side panels"
    );
    let chassis = device.first_child().unwrap();
    assert!(chassis.has_css_class("hardware-chassis"));
    assert_ne!(background(&chassis, 10, 100), expected);
    for (_, picture) in artwork.pictures.borrow().iter() {
        assert_eq!(picture.content_fit(), gtk::ContentFit::Cover);
    }
    let focused = key_button(&widgets.key_labels[0]);
    assert!(focused.has_css_class("control-selected"));
    // Signal-only activation does not focus like a physical button click.
    // Bring the sampled control into the viewport before comparing pixels.
    assert!(focused.grab_focus());
    window.set_focus_visible(false);
    let selected = rendered_pixels(window, &widgets.root);
    focused.remove_css_class("control-selected");
    let unselected = rendered_pixels(window, &widgets.root);
    assert!(selected != unselected, "selection remains visible");
    focused.add_css_class("control-selected");
    let idle = rendered_pixels(window, &widgets.root);
    set_active(&widgets.key_labels[0], true);
    assert!(
        idle != rendered_pixels(window, &widgets.root),
        "live state remains visible"
    );
    set_active(&widgets.key_labels[0], false);
    assert!(focused.grab_focus());
    window.set_focus_visible(false);
    let before = rendered_pixels(window, &widgets.root);
    window.set_focus_visible(true);
    let after = rendered_pixels(window, &widgets.root);
    assert!(focused
        .state_flags()
        .contains(gtk::StateFlags::FOCUS_VISIBLE));
    assert!(
        before != after,
        "keyboard focus must remain visually distinct"
    );
    window.set_focus_visible(false);
    eprintln!("GTK rendered inactive background equality and keyboard-focus distinction assertions executed");
}

/// Save what the widgets' own signals left pending (typed text), as Enter or leaving the
/// field does. Nothing is read from the form: a change no signal reported is not saved, so a
/// test that uses this proves the change reached autosave.
fn commit_edits(ui: &BindingUi) {
    ui.autosave.flush();
}

/// The store of the last binding save queued since the last call, if any. Autosave queues a
/// write for each step as it is made, so the latest one holds them all.
fn last_save(requests: &mpsc::Receiver<LayerCommand>) -> Option<LayerStore> {
    requests
        .try_iter()
        .filter_map(|command| match command {
            LayerCommand::SaveBinding(store, _) => Some(store),
            _ => None,
        })
        .last()
}

fn button_caption(button: &Button) -> Option<glib::GString> {
    button
        .label()
        .or_else(|| {
            button
                .child()
                .and_then(|child| child.downcast::<GtkBox>().ok())
                .and_then(|content| content.last_child())
                .and_then(|child| child.downcast::<Label>().ok())
                .map(|label| label.text())
        })
        // Icon-only buttons are named by the first line of their tooltip.
        .or_else(|| {
            button
                .tooltip_text()
                .map(|tip| tip.lines().next().unwrap_or_default().into())
        })
}

fn current_dialog() -> gtk::Dialog {
    gtk::Window::toplevels()
        .snapshot()
        .into_iter()
        .filter_map(|window| window.downcast::<gtk::Dialog>().ok())
        .find(|dialog| dialog.is_visible())
        .expect("the action opens a native dialog")
}

fn device_canvas(widgets: &MonitorWidgets) -> gtk::Widget {
    key_button(&widgets.key_labels[0])
        .parent()
        .unwrap()
        .parent()
        .unwrap()
}

/// Uniform presentation scale of the hardware preview, from the chassis bounds.
fn preview_scale(widgets: &MonitorWidgets) -> f32 {
    let chassis = key_button(&widgets.key_labels[0]).parent().unwrap();
    let preview = device_canvas(widgets)
        .parent()
        .unwrap()
        .downcast::<scaled_bin::ScaledBin>()
        .unwrap();
    let bounds = chassis.compute_bounds(&preview).unwrap();
    assert!((bounds.width() / 426.0 - preview.scale() as f32).abs() < 0.01);
    bounds.width() / 426.0
}

fn key_button(label: &Label) -> Button {
    label
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .downcast::<Button>()
        .unwrap()
}

/// The step panel, on the right of the deck.
fn settings_region(widgets: &MonitorWidgets) -> gtk::Widget {
    descendant_with_class(widgets.root.upcast_ref(), "studio-panel").expect("the step panel")
}

/// The chosen action's fields, under its card in step 1.
fn sidebar_settings(widgets: &MonitorWidgets) -> gtk::Widget {
    descendant_with_class(&settings_region(widgets), "step-form").expect("the action's form")
}

/// The three panels never scroll sideways as a whole: the window cannot get
/// narrower than their minimum, and the catalog never wraps under the preview instead.
fn assert_horizontal_overflow_is_layout_minimum(widgets: &MonitorWidgets, width: i32) {
    let horizontal = widgets.scroller.hadjustment();
    assert!(
        horizontal.upper() <= horizontal.page_size(),
        "the panels never scroll sideways at {width}"
    );
}

/// The step panel hugs the canvas, even while horizontally scrolled.
fn assert_panel_beside_preview(widgets: &MonitorWidgets, content: &gtk::Widget, width: i32) {
    let canvas = descendant_with_class(content, "studio-canvas")
        .unwrap()
        .compute_bounds(content)
        .unwrap();
    let panel = settings_region(widgets).compute_bounds(content).unwrap();
    assert!(
        (canvas.x() + canvas.width() - panel.x()).abs() < 1.0,
        "panel at {width}"
    );
    assert!((panel.y() - canvas.y()).abs() < 1.0);
    assert!((panel.height() - canvas.height()).abs() < 1.0);
    let sidebar = widgets
        .feature_runtime
        .sidebar_root()
        .unwrap()
        .compute_bounds(content)
        .unwrap();
    assert!(
        (sidebar.x() + sidebar.width() - canvas.x()).abs() < 1.0,
        "sidebar at {width}"
    );
    assert!((sidebar.y() - canvas.y()).abs() < 1.0);
    assert!((sidebar.height() - canvas.height()).abs() < 1.0);
}

fn descendant_with_class(root: &gtk::Widget, class: &str) -> Option<gtk::Widget> {
    if root.has_css_class(class) {
        return Some(root.clone());
    }
    let mut child = root.first_child();
    while let Some(next) = child {
        if let Some(found) = descendant_with_class(&next, class) {
            return Some(found);
        }
        child = next.next_sibling();
    }
    None
}

fn assert_compact_responsive_regions(widgets: &MonitorWidgets, content: &gtk::Widget) {
    // The smallest window the panels allow.
    let smallest = widgets.root.measure(Orientation::Horizontal, -1).0;
    let lowest = widgets.root.measure(Orientation::Vertical, smallest).0;
    for (width, height) in [(1840, 980), (1000, 700), (smallest, lowest)] {
        widgets.root.allocate(width, height, -1, None);
        let device = device_canvas(widgets).compute_bounds(content).unwrap();
        let editor = settings_region(widgets).compute_bounds(content).unwrap();
        let shell = content.compute_bounds(&widgets.root).unwrap();
        let header = content
            .first_child()
            .unwrap()
            .compute_bounds(content)
            .unwrap();
        let sidebar = widgets
            .feature_runtime
            .sidebar_root()
            .unwrap()
            .compute_bounds(content)
            .unwrap();
        let pagebar = widgets
            .feature_runtime
            .breadcrumb_root()
            .compute_bounds(content)
            .unwrap();
        assert!(header.x().abs() <= 1.0);
        assert!((header.width() - shell.width()).abs() <= 1.0);
        assert!(sidebar.x().abs() <= 1.0);
        assert_eq!(sidebar.width(), studio::sidebar::SIDEBAR_WIDTH as f32);
        assert!(sidebar.y() >= header.y() + header.height() - 1.0);
        let canvas = descendant_with_class(content, "studio-canvas")
            .unwrap()
            .compute_bounds(content)
            .unwrap();
        assert!((pagebar.x() - canvas.x()).abs() <= 1.0);
        assert!((pagebar.width() - canvas.width()).abs() <= 1.0);
        if width == 1840 {
            assert_eq!(
                shell.width(),
                SHELL_MAX_WIDTH as f32,
                "wide configuration shell stops at its maximum measure: {shell:?}"
            );
            assert!((shell.x() + shell.width() / 2.0 - width as f32 / 2.0).abs() <= 1.0);
            assert!(device.x() >= 0.0 && editor.x() >= 0.0);
        } else if width == smallest {
            assert_eq!(
                shell.width(),
                smallest as f32,
                "narrow shell uses available width"
            );
        }
        let scale = preview_scale(widgets);
        assert!((PREVIEW_MIN_SCALE as f32..=PREVIEW_MAX_SCALE as f32).contains(&scale));
        assert!(
            (device.width() - 440.0 * scale).abs() <= 1.0
                && (device.height() - 428.0 * scale).abs() <= 1.0,
            "preview scales uniformly instead of stretching: {device:?} at {scale}"
        );
        let cell = device_canvas(widgets).parent().unwrap();
        assert!(
            cell.width() as f32 - device.width() <= 64.0
                || cell.height() as f32 - device.height() <= 64.0,
            "preview must fill its region in one dimension: {device:?}, cell {}x{}",
            cell.width(),
            cell.height()
        );
        assert!(
            (280.0..=385.0).contains(&editor.width()),
            "bounded reading width: {editor:?}"
        );
        assert!(editor.x() >= device.x() + device.width() - 1.0);
        assert_horizontal_overflow_is_layout_minimum(widgets, width);
        assert_panel_beside_preview(widgets, content, width);
    }
    let previous = widgets.binding_ui.action_picker.selected();
    widgets.binding_ui.action_picker.set_selected(7);
    widgets.root.allocate(1000, 700, -1, None);
    assert!(
        sidebar_settings(widgets).height() < 428,
        "an empty form should use its natural height"
    );
    widgets.binding_ui.action_picker.set_selected(previous);
    widgets.root.allocate(1000, 700, -1, None);
    let button = ui::icon_button("go-previous-symbolic", "Previous page");
    let caption = ui::button("document-new-symbolic", "New page");
    let row = GtkBox::new(Orientation::Horizontal, 8);
    // The window may be taller than the row; measure natural button sizes.
    row.set_valign(gtk::Align::Start);
    row.append(&button);
    row.append(&caption);
    let window = gtk::Window::new();
    window.set_child(Some(&row));
    window.present();
    wait_for_frame(&window);
    assert_eq!(
        button.width(),
        button.height(),
        "icon-only hit area must be square"
    );
    // GTK sizes report the content box; compare the full 34px outer heights.
    let outer_height = |widget: &Button| widget.measure(Orientation::Vertical, -1).0;
    assert_eq!(outer_height(&button), outer_height(&caption));
    let icon = button.child().unwrap();
    let bounds = icon.compute_bounds(&button).unwrap();
    assert!((bounds.x() + bounds.width() / 2.0 - button.width() as f32 / 2.0).abs() <= 1.0);
    window.destroy();
}

fn assert_sidebar_hierarchy(widgets: &MonitorWidgets, content: &gtk::Widget) {
    // The body: the canvas, then the step panel at its right edge.
    let panel = settings_region(widgets);
    let body = panel.parent().unwrap().downcast::<GtkBox>().unwrap();
    assert_eq!(body.orientation(), Orientation::Horizontal);
    assert_eq!(body.spacing(), 0);
    assert!(body.has_css_class("configuration-grid"));
    let sidebar = body.first_child().unwrap();
    assert_eq!(
        Some(sidebar.clone()),
        widgets.feature_runtime.sidebar_root()
    );
    let canvas = sidebar.next_sibling().unwrap();
    assert!(canvas.has_css_class("studio-canvas"));
    assert_eq!(canvas.next_sibling(), Some(panel.clone()));
    assert_eq!(body.last_child(), Some(panel.clone()));
    let shell = content.clone().downcast::<GtkBox>().unwrap();
    assert_eq!(shell.spacing(), 0);
    assert_eq!(
        (
            shell.margin_top(),
            shell.margin_bottom(),
            shell.margin_start(),
            shell.margin_end()
        ),
        (0, 0, 0, 0)
    );
    let device = device_canvas(widgets).downcast::<GtkBox>().unwrap();
    assert!(device.has_css_class("card"));
    assert_eq!(device.spacing(), 4);
    for panel in [device.upcast::<gtk::Widget>(), panel] {
        assert_eq!(
            (
                panel.margin_top(),
                panel.margin_bottom(),
                panel.margin_start(),
                panel.margin_end()
            ),
            (0, 0, 0, 0)
        );
    }
    // The panels never scroll as a whole: each one scrolls inside itself.
    assert_eq!(widgets.scroller.hscrollbar_policy(), gtk::PolicyType::Never);
    assert_eq!(widgets.scroller.vscrollbar_policy(), gtk::PolicyType::Never);
    eprintln!("GTK sidebar hierarchy and spacing assertions executed");
}

fn assert_sidebar_geometry(widgets: &MonitorWidgets, content: &gtk::Widget) {
    let device = device_canvas(widgets);
    let navigation = widgets.feature_runtime.breadcrumb_root();
    let bounds = navigation.compute_bounds(content).unwrap();
    let preview = device.compute_bounds(content).unwrap();
    assert!(
        preview.y() >= bounds.y() + bounds.height() + 7.0,
        "page navigation stays above the device"
    );
    let first = device
        .first_child()
        .unwrap()
        .compute_bounds(content)
        .unwrap();
    let scale = preview_scale(widgets);
    assert!(
        (first.width() - 426.0 * scale).abs() <= 1.0
            && (first.height() - 414.0 * scale).abs() <= 1.0
    );
    assert!(
        (first.x() + first.width() / 2.0 - preview.x() - preview.width() / 2.0).abs() <= 1.0,
        "device must be horizontally centered: {first:?}, {preview:?}"
    );
    assert!(
        (first.y() + first.height() / 2.0 - preview.y() - preview.height() / 2.0).abs() <= 1.0,
        "device must be vertically centered: {first:?}, {preview:?}"
    );
    let panel = settings_region(widgets).compute_bounds(content).unwrap();
    assert!(panel.x() >= preview.x() + preview.width() - 1.0);
    eprintln!("GTK sidebar geometry assertions executed");
}

fn assert_artwork_geometry(artwork: &ArtworkUi, content: &gtk::Widget, loaded: bool) {
    let pictures = artwork.pictures.borrow();
    let strip = pictures
        .iter()
        .find(|(target, _)| *target == ArtworkTarget::TouchStripBackground)
        .unwrap()
        .1
        .parent()
        .unwrap()
        .compute_bounds(content)
        .unwrap();
    let key_bounds: Vec<_> = (1..=8)
        .map(|key| {
            pictures
                .iter()
                .find(|(target, _)| *target == ArtworkTarget::Keypad(key))
                .unwrap()
                .1
                .parent()
                .unwrap()
                .compute_bounds(content)
                .unwrap()
        })
        .collect();
    let chassis = pictures[0]
        .1
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    let front = chassis.compute_bounds(content).unwrap();
    // The preview may be scaled uniformly; hardware coordinates are unchanged.
    let scale = front.width() / 426.0;
    assert!((PREVIEW_MIN_SCALE as f32..=PREVIEW_MAX_SCALE as f32).contains(&scale));
    let close = |actual: f32, expected: f32| (actual - expected * scale).abs() <= 0.5;
    assert!(
        close(front.height(), 414.0),
        "uniform preview scale: {front:?}"
    );
    assert!((front.width() / front.height() - 774.0 / 752.0).abs() < 0.02);
    for column in 0..4 {
        assert!(close(key_bounds[column].width(), 60.0));
        assert!((key_bounds[column + 4].x() - key_bounds[column].x()).abs() <= 0.5);
        assert!(close(
            key_bounds[column + 4].y() - key_bounds[column].y(),
            67.0
        ));
        if column < 3 {
            assert!(close(
                key_bounds[column + 1].x() - key_bounds[column].x(),
                91.0
            ));
        }
    }
    let bezel = pictures
        .iter()
        .find(|(t, _)| *t == ArtworkTarget::TouchStripBackground)
        .unwrap()
        .1
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    assert!(
        bezel.has_css_class("hardware-bezel"),
        "one continuous bezel surrounds the artwork strip"
    );
    let bezel_bounds = bezel.compute_bounds(content).unwrap();
    assert!(close(bezel_bounds.width(), 374.0) && close(bezel_bounds.height(), 77.0));
    assert!(strip.x() > bezel_bounds.x() && strip.y() > bezel_bounds.y());
    assert!(strip.x() + strip.width() < bezel_bounds.x() + bezel_bounds.width());
    let rail = chassis.last_child().unwrap();
    assert!(rail.has_css_class("hardware-rail"));
    // The rail also holds each dial's legend; check the knobs themselves.
    let mut knobs = Vec::new();
    let mut child = rail.first_child();
    while let Some(current) = child {
        if current.has_css_class("encoder") {
            knobs.push(current.clone());
        }
        child = current.next_sibling();
    }
    assert_eq!(knobs.len(), 4);
    for (key, current) in key_bounds.iter().take(4).zip(&knobs) {
        let bounds = current.compute_bounds(content).unwrap();
        assert!(close(bounds.width(), 46.0) && close(bounds.height(), 46.0));
        assert!((bounds.x() + bounds.width() / 2.0 - key.x() - key.width() / 2.0).abs() <= 0.5);
    }
    for (target, picture) in pictures.iter() {
        let surface = picture.parent().unwrap();
        let bounds = surface.compute_bounds(content).unwrap();
        if *target == ArtworkTarget::Keypad(1) || *target == ArtworkTarget::EncoderZone(1) {
            eprintln!(
                "GTK artwork surface {target:?}: {}x{} loaded={loaded}",
                bounds.width(),
                bounds.height()
            );
        }
        assert!(bounds.width() > 0.0 && bounds.height() > 0.0);
        match target {
            ArtworkTarget::Keypad(_) => assert!(
                (bounds.width() - bounds.height()).abs() <= 1.0,
                "key surface must be square: {bounds:?}"
            ),
            ArtworkTarget::EncoderZone(_) => {
                assert!(
                    (bounds.height() - strip.height()).abs() <= 1.0,
                    "zone must fill strip height: {bounds:?}, strip {strip:?}"
                );
                assert!((bounds.width() * 4.0 - strip.width()).abs() <= 4.0);
            }
            ArtworkTarget::TouchStripBackground => {
                assert!((bounds.width() - bounds.height() * 8.0).abs() <= 8.0);
                let mut painted_controls = Vec::new();
                collect_layout_buttons(&surface, &mut painted_controls);
                assert!(
                    painted_controls.is_empty(),
                    "artwork controls belong outside painted strip"
                );
            }
        }
        if loaded {
            let preview = picture.compute_bounds(content).unwrap();
            assert!((preview.width() - bounds.width()).abs() <= 1.0);
            assert!((preview.height() - bounds.height()).abs() <= 1.0);
        }
    }
}

fn collect_layout_buttons(widget: &gtk::Widget, buttons: &mut Vec<Button>) {
    if let Some(button) = widget.downcast_ref::<Button>() {
        if matches!(
            button_caption(button).as_deref(),
            Some(
                "Image…"
                    | "Clear"
                    | "Undo"
                    | "Remove binding"
                    | "Remove"
                    | "Create profile"
                    | "Delete profile"
                    | "Test action"
                    | "Previous"
                    | "Next"
                    | "Parent"
                    | "New page"
                    | "Rename page"
                    | "Delete page"
                    | "Save changes"
                    | "New folder"
                    | "Save settings"
                    | "Test connection"
            )
        ) {
            buttons.push(button.clone());
        }
    }
    let mut child = widget.first_child();
    while let Some(widget) = child {
        collect_layout_buttons(&widget, buttons);
        child = widget.next_sibling();
    }
}

/// Whether the button belongs to a popover, which has a surface and a size of its own.
fn in_popover(button: &Button) -> bool {
    button.ancestor(gtk::Popover::static_type()).is_some()
}

fn assert_reachable(widget: &impl IsA<gtk::Widget>, viewport: &gtk::ScrolledWindow) {
    // A hidden control (for example the strip's picture while a key is selected) has
    // no position to reach.
    if !widget.as_ref().is_visible() {
        return;
    }
    let vertical = viewport.vadjustment();
    let horizontal = viewport.hadjustment();
    horizontal.set_value(0.0);
    vertical.set_value(0.0);
    // A control inside a region that scrolls on its own (the configuration
    // form) is reached by scrolling that region first, as a person would.
    let mut parent = widget.as_ref().parent();
    while let Some(ancestor) = parent {
        if let Some(inner) = ancestor.downcast_ref::<gtk::ScrolledWindow>() {
            if inner != viewport {
                inner.vadjustment().set_value(0.0);
                inner.allocate(inner.width(), inner.height(), -1, None);
                if let Some(bounds) = widget.compute_bounds(inner) {
                    let adjustment = inner.vadjustment();
                    adjustment.set_value(adjustment.value() + f64::from(bounds.y()));
                }
            }
        }
        parent = ancestor.parent();
    }
    viewport.queue_allocate();
    viewport.allocate(viewport.width(), viewport.height(), -1, None);
    let bounds = widget
        .compute_bounds(viewport)
        .expect("control belongs to production viewport");
    horizontal.set_value(f64::from(bounds.x()));
    vertical.set_value(f64::from(bounds.y()));
    viewport.queue_allocate();
    viewport.allocate(viewport.width(), viewport.height(), -1, None);
    let bounds = widget.compute_bounds(viewport).unwrap();
    assert!(
        bounds.x() >= 0.0 && bounds.x() + bounds.width() <= viewport.width() as f32,
        "control is horizontally clipped: {bounds:?} ({} in a {}px viewport, scrollable width {})",
        widget.type_().name(),
        viewport.width(),
        horizontal.upper()
    );
    assert!(
        bounds.y() >= -1.0 && bounds.y() + bounds.height() <= viewport.height() as f32 + 1.0,
        "control cannot be scrolled into view: {bounds:?}"
    );
}

fn artwork_fixture(
    tag: &str,
) -> (
    std::path::PathBuf,
    LayerStore,
    ArtworkStore,
    std::path::PathBuf,
) {
    let root = std::env::temp_dir().join(format!(
        "t4-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let mut layers = LayerStore::open_at(root.join("layers")).unwrap();
    layers.create("Studio").unwrap();
    let artwork = ArtworkStore::open_at_for_layer(root.join("artwork"), Some("Base")).unwrap();
    let source = root.join("source.png");
    let image =
        gtk::gdk_pixbuf::Pixbuf::new(gtk::gdk_pixbuf::Colorspace::Rgb, false, 8, 2, 2).unwrap();
    image.fill(0x4488ffff);
    image.savev(&source, "png", &[]).unwrap();
    (root, layers, artwork, source)
}

fn assert_gif_artwork_preview() {
    let (root, _, _, _) = artwork_fixture("gif-preview");
    let path = root.join("source.gif");
    // A GIF with a 2x2 canvas and a smaller first image frame.
    std::fs::write(
        &path,
        [
            0x47, 0x49, 0x46, 0x38, 0x39, 0x61, 0x02, 0x00, 0x02, 0x00, 0x80, 0x00, 0x00, 0x00,
            0x00, 0x00, 0xff, 0xff, 0xff, 0x21, 0xf9, 0x04, 0x01, 0x00, 0x00, 0x00, 0x00, 0x2c,
            0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00, 0x02, 0x02, 0x44, 0x01, 0x00,
            0x3b,
        ],
    )
    .unwrap();
    let picture = artwork_picture();
    set_picture_path(&picture, Some(path));
    assert!(picture.is_visible());
    assert!(
        picture.paintable().is_some(),
        "saved GIF artwork must decode in the app as it does on the device"
    );
    let frame = picture.paintable().unwrap();
    assert_eq!(
        (frame.intrinsic_width(), frame.intrinsic_height()),
        (2, 2),
        "the preview must show the decoded GIF, not a loading placeholder"
    );
    set_picture_path(&picture, None);
    assert!(picture.paintable().is_none());
    assert!(!picture.is_visible());
    std::fs::remove_dir_all(root).unwrap();
}

fn assert_artwork_refresh_switch_and_reconnect() {
    let (root, layers, mut store, source) = artwork_fixture("gtk");
    let jpeg_source = root.join("source.jpg");
    gtk::gdk_pixbuf::Pixbuf::from_file(&source)
        .unwrap()
        .savev(&jpeg_source, "jpeg", &[])
        .unwrap();
    let source = jpeg_source;
    for target in ArtworkTarget::ALL {
        store.assign_in_layer("Base", target, &source).unwrap();
    }
    let (output, receiver) = mpsc::channel();
    let layers = Rc::new(RefCell::new(layers));
    let artwork = ArtworkUi {
        store: Rc::new(RefCell::new(Some(store))),
        layers: layers.clone(),
        pictures: Rc::new(RefCell::new(
            ArtworkTarget::ALL
                .iter()
                .map(|target| (*target, Picture::new()))
                .collect(),
        )),
        output,
        last_layer: Rc::new(RefCell::new(None)),
        chooser_owners: Rc::new(RefCell::new(std::collections::BTreeMap::new())),
        selected_target: Rc::new(Cell::new(ArtworkTarget::Keypad(1))),
        text_editor: Rc::new(RefCell::new(std::rc::Weak::new())),
        info: Rc::default(),
    };
    artwork.refresh(false);
    assert_eq!(artwork.pictures.borrow().len(), 13);
    assert!(artwork
        .pictures
        .borrow()
        .iter()
        .all(|(_, picture)| picture.is_visible() && picture.file().is_some()));
    for (_, picture) in artwork.pictures.borrow().iter() {
        let paintable = picture
            .paintable()
            .expect("JPEG artwork must decode in GTK");
        assert_eq!(
            (paintable.intrinsic_width(), paintable.intrinsic_height()),
            (2, 2)
        );
    }
    assert!(
        matches!(receiver.try_recv().unwrap(), ArtworkCommand::Replace(commands) if commands.len() == 13)
    );
    let picker = gtk::DropDown::new(
        Some(gtk::StringList::new(&["Base", "Studio"])),
        gtk::Expression::NONE,
    );
    {
        let artwork = artwork.clone();
        let layers = layers.clone();
        picker.connect_selected_notify(move |picker| {
            select_layer(&layers, picker.selected() as usize);
            artwork.refresh(false);
        });
    }
    let base_owner = artwork.capture_owner();
    // Input-driven switching must release its mutable borrow before notify.
    let switched = layers.borrow_mut().apply_switch("Studio");
    assert!(switched);
    picker.set_selected(1);
    artwork.refresh(false);
    assert!(
        matches!(receiver.try_recv().unwrap(), ArtworkCommand::Replace(commands) if commands.len() == 9 && commands.iter().all(|command| matches!(command, ArtworkCommand::Clear { .. })))
    );
    assert!(
        receiver.try_recv().is_err(),
        "synchronous picker refresh must not duplicate the snapshot"
    );
    assert!(artwork
        .pictures
        .borrow()
        .iter()
        .all(|(_, picture)| !picture.is_visible() && picture.file().is_none()));
    artwork.import(&base_owner, &source).unwrap();
    assert!(
        receiver.try_recv().is_err(),
        "inactive chooser owner must not change active device state"
    );
    artwork.refresh(true); // Reconnect to an empty active layer.
    assert!(
        matches!(receiver.try_recv().unwrap(), ArtworkCommand::Replace(commands) if commands.len() == 9 && commands.iter().all(|command| matches!(command, ArtworkCommand::Clear { .. })))
    );
    assert!(artwork
        .pictures
        .borrow()
        .iter()
        .all(|(_, picture)| !picture.is_visible()));

    let owner = artwork.capture_owner();
    artwork.remove_layer(1).unwrap().unwrap();
    layers.borrow_mut().create("Studio").unwrap();
    layers.borrow_mut().select("Studio");
    let replacement_owner = artwork.capture_owner();
    artwork.selected_target.set(ArtworkTarget::Keypad(2));
    assert!(
        artwork.import(&owner, &source).is_err(),
        "a chooser opened before removal must reject a same-name replacement layer"
    );
    assert!(artwork
        .store
        .borrow()
        .as_ref()
        .unwrap()
        .assigned_path_in_layer("Studio", ArtworkTarget::Keypad(1))
        .is_none());
    artwork.import(&replacement_owner, &source).unwrap();
    assert!(
        artwork
            .store
            .borrow()
            .as_ref()
            .unwrap()
            .assigned_path_in_layer("Studio", ArtworkTarget::Keypad(1))
            .is_some(),
        "chooser must retain its opening target, not a later selection"
    );
    std::fs::create_dir(root.join("artwork/artwork.conf.tmp")).unwrap();
    assert!(artwork.remove_layer(1).is_err());
    let retained_owner = artwork.capture_owner();
    assert!(Rc::ptr_eq(
        &replacement_owner.incarnation,
        &retained_owner.incarnation
    ));
    eprintln!("GTK chooser incarnation assertions executed");
}

#[test]
fn invalid_layer_storage_is_rejected_without_saving_fallback() {
    let (root, _, _, _) = artwork_fixture("invalid-layers");
    let path = root.join("layers/layers.conf");
    std::fs::write(&path, "invalid original configuration").unwrap();
    let recovered = LayerStore::open_at(root.join("layers")).unwrap();
    assert!(checked_layer_store(recovered).is_err());
    assert_eq!(
        std::fs::read_to_string(path).unwrap(),
        "invalid original configuration"
    );
}

#[test]
fn successful_layer_removal_cleans_artwork_before_recreation() {
    let (_, layers, store, source) = artwork_fixture("remove-success");
    let layers = RefCell::new(layers);
    let mut artwork = Some(store);
    let key = ArtworkTarget::Keypad(1);
    assign_chooser_artwork(&layers, &mut artwork, "Base", key, &source).unwrap();
    assign_chooser_artwork(&layers, &mut artwork, "Studio", key, &source).unwrap();
    layers.borrow_mut().select("Studio");
    let snapshot = remove_layer_with_artwork(&layers, &mut artwork, 1)
        .unwrap()
        .unwrap();
    assert_eq!(snapshot.active(), "Base");
    assert!(assign_chooser_artwork(&layers, &mut artwork, "Studio", key, &source).is_err());
    layers.borrow_mut().create("Studio").unwrap();
    let store = artwork.as_ref().unwrap();
    assert!(store.assigned_path_in_layer("Studio", key).is_none());
    assert!(store.assigned_path_in_layer("Base", key).is_some());
}

#[test]
fn layer_artwork_import_clear_and_removal_guards_are_isolated() {
    let (root, layers, store, source) = artwork_fixture("ownership");
    let layers = RefCell::new(layers);
    let mut artwork = Some(store);
    let key = ArtworkTarget::Keypad(1);
    assign_chooser_artwork(&layers, &mut artwork, "Base", key, &source).unwrap();
    assign_chooser_artwork(&layers, &mut artwork, "Studio", key, &source).unwrap();
    artwork
        .as_mut()
        .unwrap()
        .clear_in_layer("Studio", key)
        .unwrap();
    assert!(artwork
        .as_ref()
        .unwrap()
        .assigned_path_in_layer("Base", key)
        .is_some());
    assert!(artwork
        .as_ref()
        .unwrap()
        .assigned_path_in_layer("Studio", key)
        .is_none());
    let before = std::fs::read(root.join("artwork/artwork.conf")).unwrap();
    assert!(remove_layer_with_artwork(&layers, &mut artwork, 0)
        .unwrap()
        .is_none());
    assert!(remove_layer_with_artwork(&layers, &mut artwork, 99)
        .unwrap()
        .is_none());
    assert_eq!(
        std::fs::read(root.join("artwork/artwork.conf")).unwrap(),
        before
    );
    assert!(remove_layer_with_artwork(&layers, &mut None, 0)
        .unwrap()
        .is_none());
    assert!(remove_layer_with_artwork(&layers, &mut None, 1).is_err());
    std::fs::create_dir(root.join("artwork/artwork.conf.tmp")).unwrap();
    assert!(remove_layer_with_artwork(&layers, &mut artwork, 1).is_err());
    assert!(layers.borrow().layers().contains_key("Studio"));
    assert_eq!(
        std::fs::read(root.join("artwork/artwork.conf")).unwrap(),
        before
    );
    // A removed chooser owner is rejected before even reading the source.
    layers.borrow_mut().remove("Studio").unwrap();
    let error = assign_chooser_artwork(
        &layers,
        &mut artwork,
        "Studio",
        key,
        &root.join("missing.png"),
    )
    .unwrap_err();
    assert!(error.contains("was removed"));
    assert_eq!(
        std::fs::read(root.join("artwork/artwork.conf")).unwrap(),
        before
    );
}

fn assert_summaries_refresh_for_binding_and_layer_changes(ui: &BindingUi) {
    let root =
        std::env::temp_dir().join(format!("streamdeck-summary-refresh-{}", std::process::id()));
    let mut store = LayerStore::open_at(&root).unwrap();
    store.create("Studio").unwrap();
    let layers = Rc::new(RefCell::new(store));
    replace_string_list(&ui.layer_model, &layers.borrow().names());
    ui.layer_picker.set_selected(0);
    {
        let ui = ui.clone();
        let layers = layers.clone();
        ui.layer_picker
            .clone()
            .connect_selected_notify(move |picker| {
                select_layer(&layers, picker.selected() as usize);
                ui.refresh_summaries(&layers);
            });
    }
    {
        let layers = layers.clone();
        ui.summaries[0].connect_label_notify(move |_| {
            // GTK property notifications are synchronous: refresh must release
            // the store borrow before updating labels.
            assert!(layers.try_borrow_mut().is_ok());
        });
    }
    ui.refresh_summaries(&layers);
    assert_eq!(ui.summaries.len(), 13);
    for label in &ui.summaries {
        assert!(label.text().contains("Unassigned"));
    }
    layers
        .borrow_mut()
        .bind(
            "Base",
            Trigger::KeyPress(1),
            Action::SwitchLayer("Studio".into()),
        )
        .unwrap();
    ui.refresh_summaries(&layers);
    assert_eq!(ui.summaries[0].text(), "Press: Go to Studio");
    layers
        .borrow_mut()
        .bind(
            "Studio",
            Trigger::EncoderClockwise(4),
            Action::Command("date".into()),
        )
        .unwrap();
    // Exercise the input-driven switch and its synchronous picker callback.
    let action = matching_action(
        &layers,
        &protocol::Event::Key {
            index: 0,
            pressed: true,
        },
    )
    .unwrap();
    let Action::SwitchLayer(target) = action else {
        panic!("expected switch")
    };
    assert!(layers.borrow_mut().apply_switch(&target));
    ui.layer_picker.set_selected(layer_index(&layers, &target));
    assert!(ui.summaries[0].text().contains("Unassigned"));
    assert!(ui.summaries[12].text().contains("CW: Run date"));
    layers
        .borrow_mut()
        .bind("Studio", Trigger::TouchTap, Action::Emit("touch".into()))
        .unwrap();
    ui.refresh_summaries(&layers);
    assert!(ui.summaries[8].text().contains("Tap: Emit touch"));
    let live_label = Label::new(Some("PRESSED"));
    set_active(&live_label, true);
    assert!(ui.summaries[8].text().contains("Tap: Emit touch"));
    assert!(!ui.summaries[8].has_css_class("control-active"));
    layers
        .borrow_mut()
        .unbind("Studio", &Trigger::EncoderClockwise(4))
        .unwrap();
    ui.refresh_summaries(&layers);
    assert!(ui.summaries[12].text().contains("CW: Unassigned"));
    layers.borrow_mut().create("Empty").unwrap();
    let names = layers.borrow().names();
    replace_string_list(&ui.layer_model, &names);
    ui.layer_picker.set_selected(layer_index(&layers, "Empty"));
    assert_eq!(layers.borrow().active(), "Empty");
    assert!(ui.summaries[0].text().contains("Unassigned"));
    let index = ui.layer_picker.selected() as usize;
    assert!(remove_selected_layer(&layers, index).is_some());
    ui.layer_model.remove(index as u32);
    ui.layer_picker.set_selected(0);
    ui.refresh_summaries(&layers);
    assert_eq!(ui.summaries[0].text(), "Press: Go to Studio");
    assert!(remove_selected_layer(&layers, 0).is_none());
    // Removing a destination also removes inbound switches from Base.
    let studio = layer_index(&layers, "Studio");
    assert!(remove_selected_layer(&layers, studio as usize).is_some());
    ui.layer_model.remove(studio);
    ui.refresh_summaries(&layers);
    assert_eq!(ui.summaries[0].text(), "Press: Unassigned");
    std::fs::remove_dir_all(root).unwrap();
}

fn assert_select_control_validates_ranges_and_preserves_valid_events() {
    let Some(ui) = test_binding_ui() else {
        eprintln!("skipping GTK select_control test because gtk::init failed");
        return;
    };

    ui.select_control(ControlKind::Encoder, Some(4), true)
        .expect("encoder 4 should be selectable");
    assert_eq!(ui.control_kind(), ControlKind::Encoder);
    assert_eq!(ui.control_number_picker.selected(), 3);
    assert_eq!(ui.event_model.n_items(), 3);
    assert_eq!(
        dropdown_value(&ui.event_model, 1).as_deref(),
        Some("Clockwise")
    );
    ui.event_picker.set_selected(1);
    ui.select_control(ControlKind::Encoder, Some(2), false)
        .expect("switching encoders should preserve a valid encoder event");
    assert_eq!(
        dropdown_value(&ui.event_model, ui.event_picker.selected()).as_deref(),
        Some("Clockwise")
    );
    ui.select_control(ControlKind::Button, Some(8), false)
        .expect("button 8 should be selectable");
    assert_eq!(ui.control_number_picker.selected(), 7);
    assert_eq!(
        dropdown_value(&ui.event_model, ui.event_picker.selected()).as_deref(),
        Some("Press")
    );
    ui.select_control(ControlKind::Touch, Some(1), false)
        .expect("the touch strip should be selectable");
    assert_eq!(ui.event_model.n_items(), 7);
    assert!(ui
        .select_control(ControlKind::Button, Some(9), true)
        .is_err());
    assert!(ui
        .select_control(ControlKind::Encoder, Some(5), true)
        .is_err());
    assert!(ui
        .select_control(ControlKind::Touch, Some(5), true)
        .is_err());
}

fn assert_direct_button_click_selects_button_8_and_loads_existing_assignment() {
    let Some(fixture) = ui_refresh_tests::fixture("direct-select", |store| {
        store
            .bind(
                "Base",
                Trigger::KeyPress(8),
                Action::Command("echo eight".into()),
            )
            .unwrap();
    }) else {
        eprintln!("skipping GTK direct-selection test because gtk::init failed");
        return;
    };
    let widgets = &fixture.widgets;
    let ui = &widgets.binding_ui;
    let button = widgets.key_widgets[7].clone().downcast::<Button>().unwrap();

    button.emit_clicked();

    assert!(button.has_css_class("control-selected"));
    assert!(!widgets.key_widgets[0].has_css_class("control-selected"));
    assert_eq!(widgets.preview.selected(), ControlRef::Key(8));
    let (_, trigger) = ui.selected_layer_and_trigger(&fixture.layers).unwrap();
    assert_eq!(trigger, Trigger::KeyPress(8));
    assert_eq!(ui.action_kind(), ActionKind::RunCommand);
    assert_eq!(ui.text_entry.text().as_str(), "echo eight");
}

fn assert_direct_selection_css_is_distinct_from_live_active_state() {
    if !init_gtk_for_test() {
        eprintln!("skipping GTK CSS state test because gtk::init failed");
        return;
    }
    let label = Label::new(Some("BUTTON 1"));
    let button = Button::new();
    let widgets = vec![button.clone().upcast::<gtk::Widget>()];

    set_active(&label, true);
    set_selected_control(&widgets, 0);

    assert!(label.has_css_class("control-active"));
    assert!(!label.has_css_class("control-selected"));
    assert!(button.has_css_class("control-selected"));
    assert!(!button.has_css_class("control-active"));
}

#[test]
fn selecting_new_layer_releases_read_borrow_before_mutating() {
    let root = std::env::temp_dir().join(format!("streamdeck-select-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let mut store = LayerStore::open_at(&root).unwrap();
    store.create("Studio").unwrap();
    let layers = RefCell::new(store);

    let snapshot = select_layer(&layers, 1).expect("new layer should be selectable");

    assert_eq!(layers.borrow().active(), "Studio");
    assert_eq!(snapshot.active(), "Studio");
    assert!(select_layer(&layers, 2).is_none());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn binding_selected_layer_releases_read_borrow_and_switches_from_base() {
    let root = std::env::temp_dir().join(format!("streamdeck-bind-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let mut store = LayerStore::open_at(&root).unwrap();
    store.create("Studio").unwrap();
    let layers = RefCell::new(store);
    let trigger = parse_trigger("k:1").expect("UI key trigger should parse");
    let action = parse_action("switch:Studio").expect("UI switch action should parse");

    let snapshot = bind_selected_layer(&layers, 0, trigger, action)
        .expect("selected Base layer should accept the binding");

    assert_eq!(snapshot.active(), "Base");
    let action = layers.borrow().matching_action(&protocol::Event::Key {
        index: 0,
        pressed: true,
    });
    assert_eq!(action, Some(Action::SwitchLayer("Studio".into())));
    let Some(Action::SwitchLayer(target)) = action else {
        panic!("pressed Base key should switch to Studio");
    };
    assert!(layers.borrow_mut().apply_switch(&target));
    assert_eq!(layers.borrow().active(), "Studio");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn matching_switch_action_releases_read_borrow_before_mutating() {
    let root = std::env::temp_dir().join(format!("streamdeck-event-switch-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let mut store = LayerStore::open_at(&root).unwrap();
    store.create("Studio").unwrap();
    store
        .bind(
            "Base",
            Trigger::KeyPress(1),
            Action::SwitchLayer("Studio".into()),
        )
        .unwrap();
    let layers = RefCell::new(store);

    let action = matching_action(
        &layers,
        &protocol::Event::Key {
            index: 0,
            pressed: true,
        },
    );
    let Some(Action::SwitchLayer(target)) = action else {
        panic!("pressed Base key should return a switch action");
    };
    assert!(layers.borrow_mut().apply_switch(&target));
    assert_eq!(layers.borrow().active(), "Studio");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn switch_layer_index_releases_borrow_before_synchronous_selection_callback() {
    let root =
        std::env::temp_dir().join(format!("streamdeck-selector-notify-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let mut store = LayerStore::open_at(&root).unwrap();
    store.create("Studio").unwrap();
    store
        .bind(
            "Base",
            Trigger::KeyPress(1),
            Action::SwitchLayer("Studio".into()),
        )
        .unwrap();
    let layers = RefCell::new(store);

    let Some(Action::SwitchLayer(target)) = matching_action(
        &layers,
        &protocol::Event::Key {
            index: 0,
            pressed: true,
        },
    ) else {
        panic!("pressed Base key should switch to Studio");
    };
    assert!(layers.borrow_mut().apply_switch(&target));

    // GTK's set_selected emits selected-notify synchronously. Model that callback
    // by selecting through the same helper only after its borrow has ended.
    let selected_index = layer_index(&layers, &target);
    assert_eq!(selected_index, 1);
    let snapshot = select_layer(&layers, selected_index as usize)
        .expect("synchronous selected-notify callback should select Studio");
    assert_eq!(layers.borrow().active(), "Studio");
    assert_eq!(snapshot.active(), "Studio");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn removing_selected_studio_releases_read_borrow_and_returns_to_base() {
    let root = std::env::temp_dir().join(format!("streamdeck-remove-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let mut store = LayerStore::open_at(&root).unwrap();
    store.create("Studio").unwrap();
    assert!(store.select("Studio"));
    let layers = RefCell::new(store);

    let snapshot =
        remove_selected_layer(&layers, 1).expect("selected Studio layer should be removed");

    assert_eq!(layers.borrow().active(), "Base");
    assert_eq!(snapshot.active(), "Base");
    assert_eq!(layers.borrow().names(), vec!["Base"]);
    assert!(layers.borrow_mut().select("Base"));
    assert!(remove_selected_layer(&layers, 0).is_none());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn transitional_trigger_parser_accepts_directional_events() {
    assert_eq!(parse_trigger("r:1:+"), Ok(Trigger::EncoderClockwise(1)));
    assert_eq!(
        parse_trigger("r:2:-"),
        Ok(Trigger::EncoderCounterClockwise(2))
    );
    assert_eq!(
        parse_trigger("swipe:left"),
        Ok(Trigger::TouchSwipe(SwipeDirection::Left))
    );
    assert_eq!(
        parse_trigger("swipe:right"),
        Ok(Trigger::TouchSwipe(SwipeDirection::Right))
    );
    assert_eq!(parse_trigger("swipe:diagonal"), Err(()));
}

#[test]
fn empty_layer_plan_clears_every_key_and_the_full_strip() {
    let root = std::env::temp_dir().join(format!("t4-empty-{}", std::process::id()));
    let store = ArtworkStore::open_at_for_layer(root, Some("Base")).unwrap();
    let commands = desired_artwork_commands(&store, "Empty");
    assert_eq!(commands.len(), 9);
    for (index, command) in commands.iter().take(8).enumerate() {
        assert!(
            matches!(command, ArtworkCommand::Clear { target: ArtworkTarget::Keypad(key) } if *key == (index + 1) as u8)
        );
    }
    assert!(matches!(
        commands[8],
        ArtworkCommand::Clear {
            target: ArtworkTarget::TouchStripBackground
        }
    ));
}

#[test]
fn an_empty_plan_clears_only_the_displays_each_model_has() {
    use sdeck_plus::device_model::{DeviceModel, CLASSIC, PLUS_XL, XL};
    let neo = DeviceModel::by_id("neo").unwrap();
    // The + XL clears its strip and the Neo its window; a Classic or XL has neither.
    for (model, display) in [
        (&PLUS_XL, true),
        (&CLASSIC, false),
        (&XL, false),
        (neo, true),
    ] {
        let root =
            std::env::temp_dir().join(format!("t7-empty-{}-{}", model.id, std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let store = ArtworkStore::open_at_for_layer_model(&root, Some("Base"), model).unwrap();
        let commands = desired_artwork_commands(&store, "Empty");
        let targets: Vec<ArtworkTarget> = commands
            .iter()
            .map(|command| match command {
                ArtworkCommand::Clear { target } => *target,
                other => panic!("{}: unexpected {other:?}", model.id),
            })
            .collect();
        let expected: Vec<ArtworkTarget> = model
            .key_numbers()
            .map(ArtworkTarget::Keypad)
            .chain(display.then_some(ArtworkTarget::TouchStripBackground))
            .collect();
        assert_eq!(targets, expected, "{}", model.id);
        let _ = std::fs::remove_dir_all(&root);
    }
}

#[test]
fn touch_strip_composition_uploads_background_before_saved_zones() {
    let root = std::env::temp_dir().join(format!("touch-artwork-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let source = root.join("source.png");
    let image =
        gtk::gdk_pixbuf::Pixbuf::new(gtk::gdk_pixbuf::Colorspace::Rgb, false, 8, 2, 2).unwrap();
    image.savev(&source, "png", &[]).unwrap();
    let mut store = ArtworkStore::open_at_for_layer(root.join("store"), Some("Base")).unwrap();
    store
        .assign_in_layer("Base", ArtworkTarget::TouchStripBackground, &source)
        .unwrap();
    store
        .assign_in_layer("Base", ArtworkTarget::EncoderZone(2), &source)
        .unwrap();

    let commands = touch_strip_commands(&store, "Base", &|_| None);
    assert!(matches!(
        commands.first(),
        Some(ArtworkCommand::Assign {
            target: ArtworkTarget::TouchStripBackground,
            ..
        })
    ));
    assert!(matches!(
        commands.get(1),
        Some(ArtworkCommand::Assign {
            target: ArtworkTarget::EncoderZone(2),
            ..
        })
    ));
    assert_eq!(commands.len(), 2);

    store
        .clear_in_layer("Base", ArtworkTarget::EncoderZone(2))
        .unwrap();
    let background_only = touch_strip_commands(&store, "Base", &|_| None);
    assert_eq!(background_only.len(), 1);
    assert!(matches!(
        background_only[0],
        ArtworkCommand::Assign {
            target: ArtworkTarget::TouchStripBackground,
            ..
        }
    ));
    store
        .assign_in_layer("Base", ArtworkTarget::EncoderZone(2), &source)
        .unwrap();
    store
        .clear_in_layer("Base", ArtworkTarget::TouchStripBackground)
        .unwrap();
    let commands = touch_strip_commands(&store, "Base", &|_| None);
    assert!(matches!(
        commands.first(),
        Some(ArtworkCommand::Clear {
            target: ArtworkTarget::TouchStripBackground
        })
    ));
    assert!(matches!(
        commands.get(1),
        Some(ArtworkCommand::Assign {
            target: ArtworkTarget::EncoderZone(2),
            ..
        })
    ));
    // A section without artwork shows a plugin's default image; one with
    // artwork keeps it.
    let plugin = root.join("plugin.png");
    let commands = touch_strip_commands(&store, "Base", &|_| Some(plugin.clone()));
    let zones: Vec<_> = commands
        .iter()
        .filter_map(|command| match command {
            ArtworkCommand::Assign {
                target: ArtworkTarget::EncoderZone(zone),
                path,
            } => Some((*zone, *path == plugin)),
            _ => None,
        })
        .collect();
    assert_eq!(zones, [(1, true), (2, false), (3, true), (4, true)]);
    std::fs::remove_dir_all(root).unwrap();
}
