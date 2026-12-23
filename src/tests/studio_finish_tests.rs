//! The finishing guarantees of the guided window (odd/tasks/guided-workspace.md T8: S2, S3,
//! S6): one name per control on the deck and in the step panel, a section's two events as
//! segments, the quick starts of an empty page on every model, and a setup help that names only
//! what the window has. Real windows over scratch roots; nothing reads or writes real data.
use super::accessible_name;
use super::preview_model_tests::{descendants_of, model_fixture, ModelFixture};
use super::studio_step_panel_tests::{
    card_name, choose, choose_segment, click_control, label_texts, one, open_step, root, run_until,
    segments, status, steps, with_class,
};
use super::*;
use sdeck_plus::{
    binding_editor::EventKind,
    desktop_actions::{DesktopAction, MediaCommand},
    device_model::{DeviceModel, NEO, PLUS, PLUS_XL},
    features::FeatureAction,
    organization::Organization,
    preview_layout::ControlRef,
};

/// Every control the deck of `model` offers.
fn controls(model: &DeviceModel) -> Vec<ControlRef> {
    let mut found: Vec<ControlRef> = model.key_numbers().map(ControlRef::Key).collect();
    if model.has_touch() {
        found.push(ControlRef::Strip);
        found.extend(model.zone_numbers().map(ControlRef::Zone));
    }
    found.extend(model.dial_numbers().map(ControlRef::Dial));
    found.extend(model.touch_button_numbers().map(ControlRef::TouchButton));
    if model.has_info_window() {
        found.push(ControlRef::Window);
    }
    if model.has_keypad_background() {
        found.push(ControlRef::Background);
    }
    found
}

fn name_of(control: ControlRef) -> String {
    match control {
        ControlRef::Key(number) => format!("Key {number}"),
        ControlRef::Dial(number) => format!("Dial {number}"),
        ControlRef::Zone(number) => format!("Touch section {number}"),
        ControlRef::TouchButton(number) => format!("Touch button {number}"),
        ControlRef::Strip => "Touch strip".into(),
        ControlRef::Window => "Info window".into(),
        ControlRef::Background => "Background".into(),
    }
}

#[test]
fn every_control_has_one_name_on_the_deck_and_in_the_panel() {
    run_gtk_test(|| {
        for model in DeviceModel::connectable() {
            let Some(f) = model_fixture("finish-names", model, |_, _| {}) else {
                return;
            };
            for control in controls(model) {
                let name = name_of(control);
                click_control(&f, control);
                let title = label_texts(&one(&f, "step-caption-title"));
                assert_eq!(
                    title,
                    std::slice::from_ref(&name),
                    "{} {control:?}",
                    model.id
                );
                let button = f.widgets.preview.control(control).unwrap();
                if let Err(actual) = accessible_name::label(&button, &name) {
                    panic!("{} {control:?}: the deck says {actual:?}", model.id);
                }
                if matches!(control, ControlRef::Key(_) | ControlRef::Dial(_)) {
                    let tooltip = button.tooltip_text().unwrap_or_default();
                    assert!(
                        tooltip.starts_with(&format!("{name} \u{b7} ")),
                        "{} {control:?}: {tooltip:?}",
                        model.id
                    );
                }
            }
        }
    });
}

/// The events shown as segments, with the chosen one.
fn shown_events(f: &ModelFixture) -> (Vec<String>, Vec<String>) {
    let shown: Vec<_> = segments(f)
        .into_iter()
        .filter(|(_, button)| button.is_mapped())
        .collect();
    let chosen = shown
        .iter()
        .filter(|(_, button)| button.is_active())
        .map(|(text, _)| text.clone())
        .collect();
    (shown.into_iter().map(|(text, _)| text).collect(), chosen)
}

fn events_drop_down(f: &ModelFixture) -> bool {
    with_class(&root(f), "event-dropdown")
        .iter()
        .any(|dropdown| dropdown.is_mapped())
}

#[test]
fn a_touch_section_takes_tap_and_hold_as_segments_and_the_strip_every_gesture() {
    run_gtk_test(|| {
        for model in [&PLUS, &PLUS_XL] {
            let Some(f) = model_fixture("finish-section-events", model, |_, _| {}) else {
                return;
            };
            let binding =
                |trigger: &Trigger| f.layers.borrow().binding("Base", trigger).map(|_| ());
            // A gesture only the whole strip has is chosen first: a section must not keep it.
            click_control(&f, ControlRef::Strip);
            wait_for_frame(&f.window);
            assert!(events_drop_down(&f), "{}: seven events", model.id);
            choose_segment(&f, "Swipe left");
            click_control(&f, ControlRef::Zone(2));
            wait_for_frame(&f.window);
            let (shown, chosen) = shown_events(&f);
            assert_eq!(shown, ["Tap", "Hold"], "{}", model.id);
            assert_eq!(chosen, ["Tap"], "{}", model.id);
            assert!(!events_drop_down(&f), "{}: two segments fit", model.id);
            assert_eq!(f.widgets.binding_ui.event_kind(), EventKind::TouchTap);
            choose(&f, "Play / pause");
            assert_eq!(binding(&Trigger::ZoneTap(2)), Some(()), "{}", model.id);
            assert_eq!(
                binding(&Trigger::TouchSwipe(
                    sdeck_plus::layers::SwipeDirection::Left
                )),
                None,
                "{}: the strip's swipe is untouched",
                model.id
            );
            // Hold is kept from one section to the next, as it is kept from the strip.
            choose_segment(&f, "Hold");
            click_control(&f, ControlRef::Zone(3));
            wait_for_frame(&f.window);
            assert_eq!(shown_events(&f).1, ["Hold"], "{}", model.id);
            click_control(&f, ControlRef::Strip);
            wait_for_frame(&f.window);
            assert_eq!(f.widgets.binding_ui.event_kind(), EventKind::TouchPress);
            click_control(&f, ControlRef::Zone(1));
            wait_for_frame(&f.window);
            assert_eq!(shown_events(&f).1, ["Hold"], "{}", model.id);
        }
    });
}

/// The window as at startup: its organization is loaded, so the tree and the guide are live.
fn configured(model: &'static DeviceModel, tag: &str) -> Option<ModelFixture> {
    let f = model_fixture(tag, model, |_, _| {})?;
    let organization = {
        let layers = f.layers.borrow();
        Organization::open_at(layers.root(), &layers).unwrap()
    };
    let (device, _device_requests) = mpsc::channel();
    let (events, _events) = mpsc::channel();
    f.widgets.feature_runtime.configure(
        Ok(organization),
        Ok(sdeck_plus::obs::ObsConfig::default()),
        device,
        events,
    );
    wait_for_frame(&f.window);
    Some(f)
}

/// The guide's quick start captioned `caption`, shown as a pill or in its menu.
fn quick_start(f: &ModelFixture, caption: &str) -> Button {
    descendants_of::<Button>(&f.widgets.feature_runtime.guide_root())
        .into_iter()
        .find(|button| {
            button.has_css_class("page-guide-choice")
                && button.tooltip_text().as_deref() == Some(caption)
        })
        .unwrap_or_else(|| panic!("the {caption} quick start"))
}

#[test]
fn the_quick_starts_of_an_empty_page_work_on_every_model() {
    run_gtk_test(|| {
        for model in DeviceModel::connectable() {
            for (caption, command) in [
                ("Play / pause", Some(MediaCommand::PlayPause)),
                ("Mute", Some(MediaCommand::Mute)),
                ("Switch scene", None),
            ] {
                let Some(f) = configured(model, "finish-quick") else {
                    return;
                };
                let what = format!("{} {caption}", model.id);
                let guide = f.widgets.feature_runtime.guide_root();
                assert!(guide.is_visible(), "{what}: an empty page is guided");
                // The key is already chosen with another step open: the quick start still
                // leaves the user at the action.
                click_control(&f, ControlRef::Key(1));
                open_step(&f, "How it looks");
                quick_start(&f, caption).emit_clicked();
                wait_for_frame(&f.window);
                assert_eq!(f.widgets.binding_ui.control_number(), Some(1), "{what}");
                assert_eq!(
                    label_texts(&one(&f, "step-caption-title")),
                    ["Key 1"],
                    "{what}"
                );
                assert!(
                    steps(&f).contains(&("What it does".to_owned(), true)),
                    "{what}: {:?}",
                    steps(&f)
                );
                assert_eq!(card_name(&f).as_deref(), Some(caption), "{what}");
                let stored = f.layers.borrow().binding("Base", &Trigger::KeyPress(1));
                match command {
                    Some(command) => {
                        assert_eq!(
                            stored,
                            Some(Action::Feature(FeatureAction::Desktop(
                                DesktopAction::Media(command)
                            ))),
                            "{what}"
                        );
                        assert!(!guide.is_visible(), "{what}: the page is not empty");
                    }
                    // A scene needs its name: nothing is stored until it is typed.
                    None => {
                        assert_eq!(stored, None, "{what}");
                        run_until("the missing scene to be said", || {
                            status(&f).starts_with("Not saved yet")
                        });
                        assert!(guide.is_visible(), "{what}: the page is still empty");
                    }
                }
            }
        }
    });
}

/// What the window names: visible texts, tooltips and button captions.
fn named_by_the_window(f: &ModelFixture) -> Vec<String> {
    let mut names = label_texts(&root(f));
    for widget in descendants_of::<gtk::Widget>(&root(f)) {
        if let Some(tooltip) = widget.tooltip_text() {
            names.push(tooltip.to_string());
        }
        if let Some(button) = widget.downcast_ref::<Button>() {
            names.extend(button_caption(button).map(|caption| caption.to_string()));
        }
    }
    names
}

#[test]
fn the_setup_help_names_only_places_and_buttons_the_window_has() {
    run_gtk_test(|| {
        for model in [&PLUS, &NEO] {
            let Some(f) = configured(model, "finish-help") else {
                return;
            };
            click_control(&f, ControlRef::Key(1));
            let help =
                label_texts(f.widgets._configuration_menu.help_for_test().upcast_ref()).join("\n");
            let window = named_by_the_window(&f);
            let mut names = vec![
                "Profiles and pages",
                "New\u{2026}",
                "Automatic switching",
                "Plugins",
                "Add plugin",
                "Update plugins",
                "OBS Studio",
                "Current",
                "What it does",
                "How it looks",
                "When it runs",
                "Hold 2 seconds",
                "Remove",
                "Undo",
                "Test action",
            ];
            if model.has_touch() {
                names.extend(["Touch page", "Swipe left", "Swipe right"]);
            }
            for name in names {
                assert!(help.contains(name), "{}: the help omits {name}", model.id);
                // The strip's gestures show once the strip is chosen.
                if name.starts_with("Swipe") {
                    click_control(&f, ControlRef::Strip);
                    assert!(segments(&f).iter().any(|(text, _)| text == name), "{name}");
                } else {
                    assert!(
                        window.iter().any(|shown| shown == name),
                        "{}: the window has no {name}",
                        model.id
                    );
                }
            }
            // Old words of the interface that is gone.
            for old in [
                "on the preview",
                "library",
                "toolbar",
                "Save binding",
                "tabs",
            ] {
                assert!(!help.contains(old), "{}: {old:?} in {help}", model.id);
            }
        }
    });
}

#[test]
fn the_shortcut_field_says_the_modifier_buttons_add_the_modifiers() {
    run_gtk_test(|| {
        let Some(f) = model_fixture("finish-modifiers", &PLUS, |_, _| {}) else {
            return;
        };
        click_control(&f, ControlRef::Key(1));
        choose(&f, "Shortcut");
        assert_eq!(
            f.widgets.binding_ui.text_entry.tooltip_text().as_deref(),
            Some("Type a full chord or one key; the modifier buttons add modifiers without duplicates. Win/Windows/Meta = SUPER; Enter/Return are aliases.")
        );
        assert_eq!(
            action_form::guidance(ActionKind::Shortcut),
            "Type a key or full chord. The modifier buttons add modifiers."
        );
    });
}

/// Opt-in pictures (STREAMDECK_FINISH_QA_DIR) of what this file checks, dark and light.
#[test]
fn finishing_captures_when_explicitly_requested() {
    run_gtk_test(|| {
        let Some(directory) = std::env::var_os("STREAMDECK_FINISH_QA_DIR") else {
            return;
        };
        let directory = std::path::PathBuf::from(directory);
        std::fs::create_dir_all(&directory).unwrap();
        let settings = gtk::Settings::default().unwrap();
        let keep = |f: &ModelFixture, name: &str| {
            for (theme, dark) in [("dark", true), ("light", false)] {
                settings.set_gtk_application_prefer_dark_theme(dark);
                for _ in 0..4 {
                    wait_for_frame(&f.window);
                }
                rendered_texture(&f.window, &f.window)
                    .save_to_png(directory.join(format!("{name}-{theme}.png")))
                    .unwrap();
            }
        };
        let Some(f) = configured(&PLUS, "finish-shot-plus") else {
            return;
        };
        keep(&f, "empty-page-plus");
        click_control(&f, ControlRef::Key(1));
        choose(&f, "Play / pause");
        open_step(&f, "When it runs");
        keep(&f, "step-three-base");
        let runtime = &f.widgets.feature_runtime;
        super::tree_support::run_new(runtime, "New profile\u{2026}");
        let form = runtime.new_profile_form().popover().clone();
        super::tree_support::entries(&form)[0].set_text("Studio");
        super::tree_support::entries(&form)[1].set_text("obs");
        super::tree_support::primary(&form).emit_clicked();
        click_control(&f, ControlRef::Key(2));
        choose(&f, "Mute");
        open_step(&f, "When it runs");
        keep(&f, "step-three-rule");
        click_control(&f, ControlRef::Zone(2));
        open_step(&f, "What it does");
        keep(&f, "section-events");
        click_control(&f, ControlRef::Strip);
        keep(&f, "strip-events");
        let menu = &f.widgets._configuration_menu;
        menu.button().popup();
        let popover = menu.button().popover().unwrap();
        let help = descendants_of::<Button>(popover.upcast_ref())
            .into_iter()
            .find(|button| {
                label_texts(button.upcast_ref())
                    .iter()
                    .any(|text| text == "Help")
            })
            .expect("the Help row");
        help.emit_clicked();
        for (theme, dark) in [("dark", true), ("light", false)] {
            settings.set_gtk_application_prefer_dark_theme(dark);
            for _ in 0..4 {
                wait_for_frame(&popover);
            }
            rendered_texture(&f.window, &popover)
                .save_to_png(directory.join(format!("help-{theme}.png")))
                .unwrap();
        }
        menu.button().popdown();
        let Some(neo) = configured(&NEO, "finish-shot-neo") else {
            return;
        };
        keep(&neo, "empty-page-neo");
    });
}
