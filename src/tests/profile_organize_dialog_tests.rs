//! New profile (the sidebar's New menu) and a profile's automatic switching (its row's menu)
//! are popovers of the tree; a new profile can be given its rule as it is created.
use super::preview_model_tests::descendants_of;
use super::tree_support;
use super::ui_refresh_tests::fixture;
use super::*;

fn new_profile(runtime: &feature_runtime::FeatureRuntime) -> gtk::Popover {
    tree_support::run_new(runtime, "New profile…");
    let form = runtime.new_profile_form().popover().clone();
    assert!(form.is_visible(), "the New profile form opens");
    form
}

fn rule_of(runtime: &feature_runtime::FeatureRuntime, profile: &str) -> gtk::Popover {
    tree_support::run(runtime, profile, "Automatic switching…");
    let form = runtime.rule_form().popover().clone();
    assert!(form.is_visible(), "the rule of {profile} opens");
    form
}

#[test]
fn a_cancelled_new_profile_leaves_everything_and_keeps_no_draft() {
    run_gtk_test(|| {
        let Some(fixture) = fixture("organize-new-cancel", |_| {}) else {
            return;
        };
        let runtime = &fixture.widgets.feature_runtime;
        let before = fixture.layers.borrow().names();
        let form = new_profile(runtime);
        assert_eq!(
            tree_support::entries(&form)[0]
                .placeholder_text()
                .as_deref(),
            Some("New profile name")
        );
        tree_support::entries(&form)[0].set_text("Draft only");
        let cancel = tree_support::cancel(&form);
        assert!(descendants_of::<Label>(cancel.upcast_ref())
            .iter()
            .any(|label| label.text() == "Esc"));
        cancel.emit_clicked();
        assert!(!form.is_visible());
        assert_eq!(fixture.layers.borrow().names(), before);
        // The discarded draft does not reappear, and creation is disabled again.
        let again = new_profile(runtime);
        assert_eq!(tree_support::entries(&again)[0].text(), "");
        assert!(!tree_support::primary(&again).is_sensitive());
        again.popdown();
    });
}

#[test]
fn a_new_profile_is_validated_while_typed_and_created_with_its_rule() {
    run_gtk_test(|| {
        let Some(fixture) = fixture("organize-new-create", |_| {}) else {
            return;
        };
        let runtime = &fixture.widgets.feature_runtime;
        let form = new_profile(runtime);
        let name = tree_support::entries(&form).remove(0);
        let application = tree_support::entries(&form).remove(1);
        let returns = descendants_of::<gtk::CheckButton>(form.upcast_ref()).remove(0);
        let create = tree_support::primary(&form);
        assert!(!create.is_sensitive(), "empty names are refused");
        assert!(tree_support::errors(&form).is_empty());
        name.set_text("Base");
        assert!(!create.is_sensitive(), "duplicates are refused");
        assert_eq!(
            tree_support::errors(&form),
            ["A profile named Base already exists."]
        );
        name.set_text("Created in the form");
        assert!(create.is_sensitive());
        assert!(tree_support::errors(&form).is_empty());
        assert!(!returns.is_sensitive(), "no application, no return option");
        application.set_text("kitty");
        returns.set_active(true);
        create.emit_clicked();
        assert!(!form.is_visible(), "creating closes the form");
        assert_eq!(fixture.layers.borrow().active(), "Created in the form");
        assert_eq!(tree_support::active_rows(runtime), ["Page 1"]);
        let organization = runtime.organization_snapshot();
        assert_eq!(
            organization.profile_application("Created in the form"),
            Some("kitty")
        );
        assert!(organization.profile_returns_to_previous("Created in the form"));
        assert_eq!(
            tree_support::row_detail(runtime, "Created in the form"),
            "Auto · kitty"
        );
    });
}

#[test]
fn the_rule_form_saves_only_a_change_and_cancel_changes_nothing() {
    run_gtk_test(|| {
        let Some(fixture) = fixture("organize-edit", |_| {}) else {
            return;
        };
        let runtime = &fixture.widgets.feature_runtime;
        let before = fixture.layers.borrow().names();
        let form = rule_of(runtime, "Studio");
        let save = tree_support::primary(&form);
        assert!(save.has_css_class("suggested-action") && !save.is_sensitive());
        tree_support::entries(&form)[0].set_text("obs");
        assert!(save.is_sensitive());
        tree_support::cancel(&form).emit_clicked();
        assert!(!form.is_visible());
        assert_eq!(
            runtime
                .organization_snapshot()
                .profile_application("Studio"),
            None
        );
        // The draft is not kept for the next opening.
        let form = rule_of(runtime, "Studio");
        assert_eq!(tree_support::entries(&form)[0].text(), "");
        assert_eq!(fixture.layers.borrow().names(), before);
        form.popdown();
    });
}

/// The profile forms end to end: the New menu and the row menu, validation, Cancel, creation
/// and deletion through the real controls, in both themes and two sizes.
pub(super) fn assert_compact_profile_manager() {
    let (root, mut store, artwork_store, _) = artwork_fixture("profile-manager");
    if !store.layers().contains_key("Studio") {
        store.create("Studio").unwrap();
    }
    let layers = Rc::new(RefCell::new(store));
    let window = ApplicationWindow::builder()
        .default_width(DEFAULT_WIDTH)
        .default_height(700)
        .build();
    install_style(&window);
    let (output, _hardware) = mpsc::channel();
    let artwork = ArtworkUi {
        store: Rc::new(RefCell::new(Some(artwork_store))),
        layers: layers.clone(),
        pictures: Rc::new(RefCell::new(Vec::new())),
        output,
        last_layer: Rc::new(RefCell::new(None)),
        chooser_owners: Rc::new(RefCell::new(Default::default())),
        selected_target: Rc::new(Cell::new(ArtworkTarget::Keypad(1))),
        text_editor: Rc::new(RefCell::new(std::rc::Weak::new())),
        info: Rc::default(),
    };
    let (sender, commands) = mpsc::channel();
    let widgets = build_widgets(window.clone(), layers.clone(), artwork, sender);
    let stage = gtk::Fixed::new();
    stage.put(&widgets.root, 0.0, 0.0);
    window.set_child(Some(&stage));
    window.present();
    wait_for_frame(&window);
    let runtime = &widgets.feature_runtime;
    let save = |popover: &gtk::Popover, name: &str| {
        if let Some(dir) = std::env::var_os("STREAMDECK_PROFILES_QA_DIR") {
            let dir = std::path::PathBuf::from(dir);
            std::fs::create_dir_all(&dir).unwrap();
            wait_for_frame(popover);
            rendered_texture(&window, popover)
                .save_to_png(dir.join(format!("{name}.png")))
                .unwrap();
        }
    };
    let settings = gtk::Settings::default().unwrap();
    let original_theme = settings.gtk_theme_name();
    let original_dark = settings.is_gtk_application_prefer_dark_theme();
    for (theme, dark) in [("light", false), ("dark", true)] {
        settings.set_gtk_theme_name(Some(if dark { "Adwaita-dark" } else { "Adwaita" }));
        settings.set_gtk_application_prefer_dark_theme(dark);
        for (width, height) in [(DEFAULT_WIDTH, 600), (DEFAULT_WIDTH, 700)] {
            widgets.root.set_size_request(width, height);
            widgets.root.allocate(width, height, -1, None);
            wait_for_frame(&window);
            let tag = format!("{theme}-{width}x{height}");
            // Given: an unsaved application in the rule form.
            let edit = rule_of(runtime, "Studio");
            save(&edit, &format!("{tag}-edit"));
            let app = tree_support::entries(&edit).remove(0);
            app.set_text("unsaved-app");
            runtime.report_profile_save("Could not save profile: storage is read-only.", true);
            save(&edit, &format!("{tag}-save-error"));
            edit.popdown();
            // When: the New form rejects a duplicate and is cancelled.
            let creation = new_profile(runtime);
            save(&creation, &format!("{tag}-new"));
            tree_support::entries(&creation)[0].set_text("Base");
            save(&creation, &format!("{tag}-invalid-new"));
            assert!(!tree_support::primary(&creation).is_sensitive() && creation.is_visible());
            tree_support::cancel(&creation).emit_clicked();
            assert!(!creation.is_visible());
            // Then: nothing was created and the stored rule is unchanged.
            assert_eq!(layers.borrow().names(), ["Base", "Studio"]);
            assert_eq!(
                runtime
                    .organization_snapshot()
                    .profile_application("Studio"),
                None
            );
        }
    }
    // Given: a valid name in the real form.
    let creation = new_profile(runtime);
    tree_support::entries(&creation)[0].set_text("Created from manager");
    // When: create using its button.
    tree_support::primary(&creation).emit_clicked();
    // Then: the form closes, the profile is shown and a real save is queued.
    assert!(!creation.is_visible());
    assert_eq!(layers.borrow().active(), "Created from manager");
    assert!(commands
        .try_iter()
        .any(|command| matches!(command, LayerCommand::SaveProfile(_, _))));
    // Deleting is the profile row's menu, which asks first.
    let delete = || tree_support::run(runtime, "Created from manager", "Delete profile…");
    delete();
    tree_support::question(runtime).response(ResponseType::Cancel);
    assert!(layers
        .borrow()
        .layers()
        .contains_key("Created from manager"));
    delete();
    tree_support::question(runtime).response(ResponseType::Accept);
    assert!(!layers
        .borrow()
        .layers()
        .contains_key("Created from manager"));
    settings.set_gtk_theme_name(original_theme.as_deref());
    settings.set_gtk_application_prefer_dark_theme(original_dark);
    window.destroy();
    std::fs::remove_dir_all(root).unwrap();
    eprintln!("GTK compact profile manager verified: tree menus, popovers, validation, cancel, creation and deletion");
}
