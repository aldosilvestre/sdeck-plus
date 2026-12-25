use super::*;
use crate::keyboard::Chord;
use std::{
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};
static TEMP_ID: AtomicUsize = AtomicUsize::new(0);
fn temp() -> PathBuf {
    let p = std::env::temp_dir().join(format!(
        "streamdeck-layers-{}-{}",
        std::process::id(),
        TEMP_ID.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}
#[test]
fn a_multi_action_key_name_error_names_its_step() {
    use crate::features::{FeatureAction, MultiStep};
    let root = temp();
    let mut store = LayerStore::open_at(&root).unwrap();
    let unknown = || Action::KeyPress {
        key: "XF86Unsupported".into(),
    };
    let multi = Action::Feature(FeatureAction::Multi {
        steps: vec![
            MultiStep::Action(Action::Command("x".into())),
            MultiStep::Wait { milliseconds: 100 },
            MultiStep::Action(unknown()),
        ],
    });
    let error = store
        .bind(DEFAULT_LAYER, Trigger::KeyPress(1), multi)
        .unwrap_err();
    assert!(
        error
            .to_string()
            .starts_with("Step 3: Unsupported physical key"),
        "{error}"
    );
    assert_eq!(store.binding(DEFAULT_LAYER, &Trigger::KeyPress(1)), None);
    // A plain binding keeps its message as it was.
    let error = store
        .bind(DEFAULT_LAYER, Trigger::KeyPress(1), unknown())
        .unwrap_err();
    assert!(
        error.to_string().starts_with("Unsupported physical key"),
        "{error}"
    );
    let _ = fs::remove_dir_all(root);
}

#[test]
fn swap_keys_exchanges_actions_only_in_memory_and_selected_layer() {
    let root = temp();
    let mut store = LayerStore::open_at(&root).unwrap();
    store.create("Other").unwrap();
    for (layer, trigger, action) in [
        ("Base", Trigger::KeyPress(1), Action::Emit("first".into())),
        (
            "Base",
            Trigger::KeyPress(8),
            Action::Command("echo second".into()),
        ),
        ("Base", Trigger::KeyPress(3), Action::Emit("keep".into())),
        (
            "Base",
            Trigger::EncoderPress(1),
            Action::Emit("encoder".into()),
        ),
        ("Other", Trigger::KeyPress(1), Action::Emit("other".into())),
    ] {
        store.bind(layer, trigger, action).unwrap();
    }
    store.persist().unwrap();
    let original = store.layers()["Base"].bindings.clone();
    let other = store.layers()["Other"].bindings.clone();
    let persisted = fs::read(root.join("layers.conf")).unwrap();
    store.select("Other");

    store.swap_keys("Base", 1, 8).unwrap();

    let mut expected = original.clone();
    expected.insert(
        Trigger::KeyPress(1),
        original[&Trigger::KeyPress(8)].clone(),
    );
    expected.insert(
        Trigger::KeyPress(8),
        original[&Trigger::KeyPress(1)].clone(),
    );
    assert_eq!(store.layers()["Base"].bindings, expected);
    assert_eq!(store.layers()["Other"].bindings, other);
    assert_eq!(store.active(), "Other");
    assert_eq!(fs::read(root.join("layers.conf")).unwrap(), persisted);
    assert_eq!(
        LayerStore::open_at(&root).unwrap().layers()["Base"].bindings,
        original
    );
    store.persist().unwrap();
    assert_eq!(
        LayerStore::open_at(&root).unwrap().layers()["Base"].bindings,
        expected
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn swap_keys_moves_empty_bindings_and_validates_before_self_swap() {
    let root = temp();
    let mut store = LayerStore::open_at(&root).unwrap();
    let action = Action::Emit("move".into());
    store
        .bind("Base", Trigger::KeyPress(1), action.clone())
        .unwrap();
    store.swap_keys("Base", 1, 2).unwrap();
    assert!(!store.layers()["Base"]
        .bindings
        .contains_key(&Trigger::KeyPress(1)));
    assert_eq!(
        store.layers()["Base"].bindings.get(&Trigger::KeyPress(2)),
        Some(&action)
    );
    store.swap_keys("Base", 1, 2).unwrap();
    assert_eq!(
        store.layers()["Base"].bindings.get(&Trigger::KeyPress(1)),
        Some(&action)
    );
    let before = store.layers()["Base"].bindings.clone();
    for (first, second) in [(1, 1), (8, 8), (3, 4)] {
        store.swap_keys("Base", first, second).unwrap();
        assert_eq!(store.layers()["Base"].bindings, before);
    }
    for (layer, first, second) in [
        ("Base", 0, 1),
        ("Base", 1, 9),
        ("Base", 9, 1),
        ("Base", 1, 0),
        ("Base", 0, 0),
        ("Base", 9, 9),
        ("missing", 1, 2),
        ("missing", 1, 1),
    ] {
        assert_eq!(
            store.swap_keys(layer, first, second).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(store.layers()["Base"].bindings, before);
    }
    assert!(!root.join("layers.conf").exists());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn persistence_selector_switch_and_safe_removal() {
    let p = temp();
    let mut s = LayerStore::open_at(&p).unwrap();
    s.create("work").unwrap();
    s.bind(
        "Base",
        Trigger::KeyPress(1),
        Action::SwitchLayer("work".into()),
    )
    .unwrap();
    assert!(!s.select("missing"));
    assert_eq!(
        s.matching_action(&Event::Key {
            index: 0,
            pressed: false
        }),
        None
    );
    let action = s.matching_action(&Event::Key {
        index: 0,
        pressed: true,
    });
    assert_eq!(action, Some(Action::SwitchLayer("work".into())));
    let Some(Action::SwitchLayer(target)) = action else {
        panic!("Base key binding should switch to the named layer");
    };
    assert!(s.apply_switch(&target));
    assert_eq!(s.active(), "work");
    s.persist().unwrap();
    drop(s);
    let mut s = LayerStore::open_at(&p).unwrap();
    assert_eq!(s.active(), "work");
    assert!(s.remove("work").unwrap());
    assert_eq!(s.active(), "Base");
    assert_eq!(
        s.matching_action(&Event::Key {
            index: 0,
            pressed: true
        }),
        None
    );
    let _ = fs::remove_dir_all(p);
}

#[test]
fn launch_arguments_persist_losslessly_for_empty_and_space_values() {
    let cases = vec![
        ("zero", Vec::<String>::new()),
        ("one-empty", vec![String::new()]),
        (
            "mixed",
            vec![String::new(), " leading".into(), "trailing ".into()],
        ),
    ];
    for (name, args) in cases {
        let p = temp();
        let mut s = LayerStore::open_at(&p).unwrap();
        s.bind(
            "Base",
            Trigger::KeyPress(1),
            Action::Launch {
                executable: PathBuf::from(format!("/bin/{name}")),
                args: args.clone(),
            },
        )
        .unwrap();
        s.persist().unwrap();
        drop(s);

        let s = LayerStore::open_at(&p).unwrap();
        assert_eq!(
            s.layers()["Base"].bindings.get(&Trigger::KeyPress(1)),
            Some(&Action::Launch {
                executable: PathBuf::from(format!("/bin/{name}")),
                args,
            })
        );
        let _ = fs::remove_dir_all(p);
    }
}

#[test]
fn legacy_launch_records_decode_unchanged() {
    let action = decode_action(&format!(
        "launch:{}:{}",
        hex(b"/bin/echo"),
        [hex(b"one"), hex(b"two")].join(",")
    ))
    .unwrap();
    assert_eq!(
        action,
        Action::Launch {
            executable: PathBuf::from("/bin/echo"),
            args: vec!["one".into(), "two".into()],
        }
    );
    assert_eq!(
        decode_action(&format!("launch:{}:", hex(b"/bin/echo"))).unwrap(),
        Action::Launch {
            executable: PathBuf::from("/bin/echo"),
            args: Vec::new(),
        }
    );
}

#[test]
fn unbind_removes_one_binding_and_persists_without_touching_exact_rotation() {
    let p = temp();
    let mut s = LayerStore::open_at(&p).unwrap();
    s.create("work").unwrap();
    s.bind("work", Trigger::KeyPress(1), Action::Command("date".into()))
        .unwrap();
    s.bind(
        "work",
        Trigger::Rotation(1, 2),
        Action::Emit("legacy-exact".into()),
    )
    .unwrap();

    assert!(s.unbind("work", &Trigger::KeyPress(1)).unwrap());
    assert!(!s.unbind("work", &Trigger::KeyPress(1)).unwrap());
    assert!(s.unbind("missing", &Trigger::KeyPress(1)).is_err());
    assert!(s.unbind("work", &Trigger::KeyPress(9)).is_err());
    s.persist().unwrap();
    drop(s);

    let s = LayerStore::open_at(&p).unwrap();
    assert_eq!(s.layers()["work"].bindings.get(&Trigger::KeyPress(1)), None);
    assert_eq!(
        s.layers()["work"].bindings.get(&Trigger::Rotation(1, 2)),
        Some(&Action::Emit("legacy-exact".into()))
    );
    let _ = fs::remove_dir_all(p);
}

#[test]
fn directional_encoder_and_swipe_triggers_are_resolved_deterministically() {
    let p = temp();
    let mut store = LayerStore::open_at(&p).unwrap();
    store
        .bind(
            "Base",
            Trigger::EncoderClockwise(1),
            Action::Emit("clockwise-any".into()),
        )
        .unwrap();
    store
        .bind(
            "Base",
            Trigger::EncoderCounterClockwise(2),
            Action::Emit("counter-any".into()),
        )
        .unwrap();
    store
        .bind(
            "Base",
            Trigger::Rotation(1, 1),
            Action::Emit("clockwise-exact".into()),
        )
        .unwrap();
    store
        .bind(
            "Base",
            Trigger::TouchSwipe(SwipeDirection::Right),
            Action::Emit("swipe-right".into()),
        )
        .unwrap();
    store
        .bind(
            "Base",
            Trigger::TouchSwipe(SwipeDirection::Left),
            Action::Emit("swipe-left".into()),
        )
        .unwrap();
    store
        .bind(
            "Base",
            Trigger::TouchSwipe(SwipeDirection::Up),
            Action::Emit("swipe-up".into()),
        )
        .unwrap();
    store
        .bind(
            "Base",
            Trigger::TouchSwipe(SwipeDirection::Down),
            Action::Emit("swipe-down".into()),
        )
        .unwrap();
    store
        .bind(
            "Base",
            Trigger::TouchFlick,
            Action::Emit("generic-flick".into()),
        )
        .unwrap();

    assert_eq!(
        store.matching_action(&Event::Rotation { index: 0, ticks: 1 }),
        Some(Action::Emit("clockwise-exact".into()))
    );
    assert_eq!(
        store.matching_action(&Event::Rotation { index: 0, ticks: 7 }),
        Some(Action::Emit("clockwise-any".into()))
    );
    assert_eq!(
        store.matching_action(&Event::Rotation {
            index: 1,
            ticks: -9,
        }),
        Some(Action::Emit("counter-any".into()))
    );
    assert_eq!(
        store.matching_action(&Event::Rotation { index: 0, ticks: 0 }),
        None
    );
    assert_eq!(
        store.matching_action(&Event::Rotation { index: 9, ticks: 7 }),
        None
    );
    assert_eq!(
        store.matching_action(&Event::EncoderButton {
            index: 0,
            pressed: false,
        }),
        None
    );
    assert_eq!(
        store.matching_action(&Event::TouchFlick {
            start_x: 10,
            start_y: 10,
            end_x: 20,
            end_y: 12,
        }),
        Some(Action::Emit("swipe-right".into()))
    );
    assert_eq!(
        store.matching_action(&Event::TouchFlick {
            start_x: 20,
            start_y: 10,
            end_x: 10,
            end_y: 12,
        }),
        Some(Action::Emit("swipe-left".into()))
    );
    assert_eq!(
        store.matching_action(&Event::TouchFlick {
            start_x: 10,
            start_y: 20,
            end_x: 12,
            end_y: 10,
        }),
        Some(Action::Emit("swipe-up".into()))
    );
    assert_eq!(
        store.matching_action(&Event::TouchFlick {
            start_x: 10,
            start_y: 10,
            end_x: 12,
            end_y: 20,
        }),
        Some(Action::Emit("swipe-down".into()))
    );
    assert_eq!(
        store.matching_action(&Event::TouchFlick {
            start_x: 10,
            start_y: 10,
            end_x: 20,
            end_y: 20,
        }),
        Some(Action::Emit("swipe-right".into()))
    );
    assert_eq!(
        store.matching_action(&Event::TouchFlick {
            start_x: 10,
            start_y: 10,
            end_x: 10,
            end_y: 10,
        }),
        Some(Action::Emit("generic-flick".into()))
    );
    let _ = fs::remove_dir_all(p);
}

#[test]
fn directional_triggers_persist_and_layers_stay_isolated() {
    let p = temp();
    let mut store = LayerStore::open_at(&p).unwrap();
    store.create("Studio").unwrap();
    store
        .bind(
            "Base",
            Trigger::KeyPress(1),
            Action::SwitchLayer("Studio".into()),
        )
        .unwrap();
    store
        .bind(
            "Studio",
            Trigger::EncoderClockwise(1),
            Action::Emit("studio-clockwise".into()),
        )
        .unwrap();
    store
        .bind(
            "Studio",
            Trigger::TouchSwipe(SwipeDirection::Left),
            Action::Emit("studio-left".into()),
        )
        .unwrap();
    store.persist().unwrap();

    let mut store = LayerStore::open_at(&p).unwrap();
    assert_eq!(
        store.matching_action(&Event::Rotation { index: 0, ticks: 3 }),
        None
    );
    let Some(Action::SwitchLayer(target)) = store.matching_action(&Event::Key {
        index: 0,
        pressed: true,
    }) else {
        panic!("Base key should select the independently configured Studio layer");
    };
    assert!(store.apply_switch(&target));
    assert_eq!(store.active(), "Studio");
    assert_eq!(
        store.matching_action(&Event::Rotation { index: 0, ticks: 3 }),
        Some(Action::Emit("studio-clockwise".into()))
    );
    assert_eq!(
        store.matching_action(&Event::TouchFlick {
            start_x: 40,
            start_y: 10,
            end_x: 10,
            end_y: 30,
        }),
        Some(Action::Emit("studio-left".into()))
    );
    let _ = fs::remove_dir_all(p);
}

#[test]
fn rejects_incompatible_directional_trigger_indices() {
    assert!(validate_trigger(&PLUS, &Trigger::EncoderClockwise(0)).is_err());
    assert!(validate_trigger(&PLUS, &Trigger::EncoderCounterClockwise(5)).is_err());
    assert!(decode_trigger(&PLUS, "r:1:+").is_ok());
    assert!(decode_trigger(&PLUS, "r:1:-").is_ok());
    assert!(decode_trigger(&PLUS, "swipe:left").is_ok());
    assert!(decode_trigger(&PLUS, "swipe:diagonal").is_err());
    for row in ["b:x", "r:x:+", "r:x:-", "r:x:2"] {
        assert_eq!(
            decode_trigger(&PLUS, row),
            Err("invalid dial".into()),
            "{row}"
        );
    }
}

#[test]
fn event_capabilities_match_only_their_typed_trigger() {
    let p = temp();
    let mut store = LayerStore::open_at(&p).unwrap();
    let cases = [
        (
            Trigger::KeyPress(1),
            Event::Key {
                index: 0,
                pressed: true,
            },
            Some(Action::Emit("key-press".into())),
        ),
        (
            Trigger::EncoderPress(1),
            Event::EncoderButton {
                index: 0,
                pressed: true,
            },
            Some(Action::Emit("encoder-press".into())),
        ),
        (
            Trigger::Rotation(1, 2),
            Event::Rotation { index: 0, ticks: 2 },
            Some(Action::Emit("rotation-positive".into())),
        ),
        (
            Trigger::Rotation(1, -2),
            Event::Rotation {
                index: 0,
                ticks: -2,
            },
            Some(Action::Emit("rotation-negative".into())),
        ),
        (
            Trigger::TouchTap,
            Event::TouchTap { x: 10, y: 20 },
            Some(Action::Emit("touch-tap".into())),
        ),
        (
            Trigger::TouchPress,
            Event::TouchPress { x: 10, y: 20 },
            Some(Action::Emit("touch-press".into())),
        ),
        (
            Trigger::TouchFlick,
            Event::TouchFlick {
                start_x: 10,
                start_y: 20,
                end_x: 30,
                end_y: 40,
            },
            Some(Action::Emit("touch-flick".into())),
        ),
    ];

    for (trigger, _, action) in &cases {
        store
            .bind("Base", trigger.clone(), action.clone().unwrap())
            .unwrap();
    }

    for (trigger, event, expected) in &cases {
        match trigger {
            // A tap or hold names its touch section first, then the strip.
            Trigger::TouchTap | Trigger::TouchPress => {
                assert!(Trigger::event_triggers(&PLUS, event).contains(trigger));
            }
            Trigger::TouchFlick => {}
            _ => assert_eq!(Trigger::from_event(event), Some(trigger.clone())),
        }
        assert_eq!(store.matching_action(event), expected.clone());
    }

    let non_triggers = [
        Event::Key {
            index: 0,
            pressed: false,
        },
        Event::EncoderButton {
            index: 0,
            pressed: false,
        },
    ];
    for event in &non_triggers {
        assert_eq!(Trigger::from_event(event), None);
        assert_eq!(store.matching_action(event), None);
    }

    assert_eq!(
        store.matching_action(&Event::EncoderButton {
            index: 0,
            pressed: true,
        }),
        Some(Action::Emit("encoder-press".into()))
    );
    assert_ne!(
        Trigger::from_event(&Event::Rotation { index: 0, ticks: 2 }),
        Trigger::from_event(&Event::EncoderButton {
            index: 0,
            pressed: true,
        })
    );
    let _ = fs::remove_dir_all(p);
}

#[test]
fn invalid_config_and_actions_are_rejected_safely() {
    let p = temp();
    fs::write(p.join("layers.conf"), "bad\n").unwrap();
    let mut s = LayerStore::open_at(&p).unwrap();
    assert_eq!(s.active(), "Base");
    assert!(!s.diagnostics().is_empty());
    assert!(decode_trigger(&PLUS, "k:9").is_err());
    assert!(decode_action("switch:6e6f7065").is_ok());
    assert!(s
        .bind("Base", Trigger::KeyPress(1), Action::Emit("\n".into()))
        .is_err());
    let _ = fs::remove_dir_all(p);
}
#[test]
fn migrates_legacy_default_layer_and_references_to_base() {
    let p = temp();
    let config = concat!(
        "streamdeck-layers-v1\n",
        "active\t64656661756c74\n",
        "layer\t64656661756c74\n",
        "layer\t576f726b\n",
        "binding\t64656661756c74\tk:1\tswitch:576f726b\n",
        "binding\t576f726b\tk:2\tswitch:64656661756c74\n",
    );
    fs::write(p.join("layers.conf"), config).unwrap();

    let mut store = LayerStore::open_at(&p).unwrap();
    assert_eq!(store.active(), "Base");
    assert_eq!(store.names(), vec!["Base", "Work"]);
    assert_eq!(
        store.matching_action(&Event::Key {
            index: 0,
            pressed: true,
        }),
        Some(Action::SwitchLayer("Work".into()))
    );
    store.apply_switch("Work");
    assert_eq!(
        store.matching_action(&Event::Key {
            index: 1,
            pressed: true,
        }),
        Some(Action::SwitchLayer("Base".into()))
    );
    store.persist().unwrap();
    let persisted = fs::read_to_string(p.join("layers.conf")).unwrap();
    assert!(!persisted.contains("64656661756c74"));
    assert_eq!(LayerStore::open_at(&p).unwrap().active(), "Work");
    let _ = fs::remove_dir_all(p);
}
#[test]
fn launches_with_argv_without_shell() {
    let args = vec!["a;touch /tmp/nope".to_string()];
    let mut command = Command::new("/usr/bin/printf");
    command.args(&args);
    assert_eq!(
        command.get_args().collect::<Vec<_>>(),
        vec![std::ffi::OsStr::new(&args[0])]
    );
}

#[test]
fn persists_command_key_and_shortcut_actions() {
    let p = temp();
    let mut store = LayerStore::open_at(&p).unwrap();
    store
        .bind(
            "Base",
            Trigger::KeyPress(1),
            Action::Command("notify-send hi".into()),
        )
        .unwrap();
    store
        .bind(
            "Base",
            Trigger::KeyPress(2),
            Action::KeyPress { key: "A".into() },
        )
        .unwrap();
    store
        .bind(
            "Base",
            Trigger::KeyPress(3),
            Action::Shortcut {
                modifiers: vec!["SUPER".into(), "SHIFT".into()],
                key: "S".into(),
            },
        )
        .unwrap();
    store.persist().unwrap();

    let store = LayerStore::open_at(&p).unwrap();
    assert_eq!(
        store.matching_action(&Event::Key {
            index: 0,
            pressed: true
        }),
        Some(Action::Command("notify-send hi".into()))
    );
    assert_eq!(
        store.matching_action(&Event::Key {
            index: 1,
            pressed: true
        }),
        Some(Action::KeyPress { key: "A".into() })
    );
    assert_eq!(
        store.matching_action(&Event::Key {
            index: 2,
            pressed: true
        }),
        Some(Action::Shortcut {
            modifiers: vec!["SHIFT".into(), "SUPER".into()],
            key: "S".into(),
        })
    );
    let _ = fs::remove_dir_all(p);
}

#[test]
fn none_does_not_send_keys_or_start_a_process() {
    let mut executor = ActionExecutor::new(
        MockRunner {
            next_error: Some("must not run".into()),
            ..Default::default()
        },
        MockKeyboard {
            fail: true,
            ..Default::default()
        },
    );
    executor.execute(&Action::None).unwrap();
    assert!(executor.process.argv.is_empty());
    assert!(executor.keyboard.events.is_empty());
}

#[test]
fn executor_routes_keyboard_events_and_preserves_process_argv() {
    let mut executor = ActionExecutor::new(MockRunner::default(), MockKeyboard::default());
    executor
        .execute(&Action::Launch {
            executable: "/usr/bin/printf".into(),
            args: vec!["a;touch /tmp/nope".into(), "".into(), " leading ".into()],
        })
        .unwrap();
    executor
        .execute(&Action::Command("echo $HOME; true".into()))
        .unwrap();
    executor
        .execute(&Action::KeyPress { key: "A".into() })
        .unwrap();
    executor
        .execute(&Action::Shortcut {
            modifiers: vec![],
            key: "CTRL + D".into(),
        })
        .unwrap();
    executor
        .execute(&Action::Shortcut {
            modifiers: vec![],
            key: "SUPER + RETURN".into(),
        })
        .unwrap();
    executor
        .execute(&Action::Shortcut {
            modifiers: vec!["SHIFT".into(), "CTRL".into()],
            key: "SUPER + RETURN".into(),
        })
        .unwrap();
    assert_eq!(
        executor.process.argv,
        vec![
            vec!["/usr/bin/printf", "a;touch /tmp/nope", "", " leading "],
            vec!["/bin/sh", "-c", "echo $HOME; true"],
        ]
    );
    use crate::keyboard::Event::{Key, Sync};
    let down = |code| Key {
        code,
        pressed: true,
    };
    let up = |code| Key {
        code,
        pressed: false,
    };
    assert_eq!(
        executor.keyboard.events,
        vec![
            Sync,
            down(30),
            Sync,
            up(30),
            Sync,
            Sync,
            down(29),
            Sync,
            down(32),
            Sync,
            up(32),
            Sync,
            up(29),
            Sync,
            down(125),
            Sync,
            down(28),
            Sync,
            up(28),
            Sync,
            up(125),
            Sync,
            down(29),
            down(42),
            down(125),
            Sync,
            down(28),
            Sync,
            up(28),
            Sync,
            up(125),
            up(42),
            up(29),
            Sync,
        ]
    );
}

#[test]
fn legacy_key_records_and_modifier_free_shortcuts_keep_physical_triggers() {
    let trigger = decode_trigger(&PLUS, "k:8").unwrap();
    assert_eq!(trigger, Trigger::KeyPress(8));
    assert_eq!(encode_trigger(&trigger), "k:8");
    for key in ["return", "XF86Unsupported"] {
        let record = format!("key:{}", hex(key.as_bytes()));
        let action = decode_action(&record).unwrap();
        assert_eq!(action, Action::KeyPress { key: key.into() });
        assert_eq!(encode_action(&action).unwrap(), record);
    }
    let action = normalize_keyboard_action(Action::Shortcut {
        modifiers: vec![],
        key: "return".into(),
    })
    .unwrap();
    assert_eq!(encode_action(&action).unwrap(), "shortcut::454e544552");
    assert_eq!(
        decode_action(&encode_action(&action).unwrap()).unwrap(),
        action
    );
    let mut executor = ActionExecutor::new(MockRunner::default(), MockKeyboard::default());
    executor
        .execute(&Action::KeyPress {
            key: "return".into(),
        })
        .unwrap();
    executor.execute(&action).unwrap();
    assert!(executor.process.argv.is_empty());
    assert_eq!(executor.keyboard.events.len(), 12);
    assert_eq!(executor.keyboard.events[..6], executor.keyboard.events[6..]);
}

#[test]
fn unsupported_legacy_names_load_without_overwrite_and_fail_without_process() {
    let p = temp();
    let config = format!(
        "{VERSION}\nlayer\t{}\nbinding\t{}\tk:1\tkey:{}\nbinding\t{}\tk:2\tshortcut:{}:{}\n",
        hex(b"Base"),
        hex(b"Base"),
        hex(b"XF86Unsupported"),
        hex(b"Base"),
        hex(b"CONTROL"),
        hex(b"LegacyName")
    );
    fs::write(p.join("layers.conf"), &config).unwrap();
    let mut store = LayerStore::open_at(&p).unwrap();
    assert!(store.diagnostics().is_empty());
    let legacy = store.layers()["Base"].bindings.clone();
    assert!(store
        .bind(
            "Base",
            Trigger::KeyPress(1),
            Action::KeyPress {
                key: "unknown-new-key".into()
            },
        )
        .is_err());
    assert_eq!(store.layers()["Base"].bindings, legacy);
    let mut executor = ActionExecutor::new(MockRunner::default(), MockKeyboard::default());
    for action in store.layers()["Base"].bindings.values() {
        let error = executor.execute(action).unwrap_err().to_string();
        assert!(error.contains("Unsupported physical key"));
        assert!(error.contains("use ASCII"));
    }
    assert!(executor.process.argv.is_empty());
    assert!(executor.keyboard.events.is_empty());
    assert_eq!(fs::read_to_string(p.join("layers.conf")).unwrap(), config);
    store.persist().unwrap();
    assert_eq!(
        fs::read_to_string(p.join("layers.conf")).unwrap(),
        config.replacen(
            &format!("{VERSION}\n"),
            &format!("{VERSION}\nactive\t{}\n", hex(b"Base")),
            1
        )
    );
    let _ = fs::remove_dir_all(p);
}

#[test]
fn keyboard_failure_has_no_process_fallback() {
    let mut executor = ActionExecutor::new(
        MockRunner::default(),
        MockKeyboard {
            fail: true,
            ..Default::default()
        },
    );
    let error = executor
        .execute(&Action::Shortcut {
            modifiers: vec![],
            key: "SUPER + RETURN".into(),
        })
        .unwrap_err();
    assert!(error.to_string().contains("uinput access denied"));
    assert!(executor.process.argv.is_empty());
    assert!(executor.execute(&Action::Emit("internal".into())).is_err());
    assert!(executor
        .execute(&Action::SwitchLayer("Base".into()))
        .is_err());
    assert!(executor.process.argv.is_empty());
}

#[derive(Default)]
struct MockKeyboard {
    events: Vec<crate::keyboard::Event>,
    fail: bool,
}
impl crate::keyboard::EventSink for MockKeyboard {
    fn emit(&mut self, event: crate::keyboard::Event) -> io::Result<()> {
        self.events.push(event);
        Ok(())
    }
    fn invalidate(&mut self) {}
}
impl KeyboardSender for MockKeyboard {
    fn send(&mut self, chord: &Chord) -> io::Result<()> {
        if self.fail {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "uinput access denied",
            ));
        }
        crate::keyboard::emit_chord(self, chord)
    }
}

#[test]
fn rejects_malformed_new_keys_and_accepts_modifier_aliases() {
    assert!(validate_action(&Action::KeyPress { key: "A,B".into() }).is_err());
    assert!(validate_action(&Action::Shortcut {
        modifiers: vec!["SUPER;exec".into()],
        key: "S".into(),
    })
    .is_err());
    assert!(normalize_keyboard_action(Action::Shortcut {
        modifiers: vec!["META".into()],
        key: "S".into(),
    })
    .is_ok());
    assert!(normalize_keyboard_action(Action::KeyPress {
        key: "unknown".into()
    })
    .is_err());
    assert!(normalize_keyboard_action(Action::Shortcut {
        modifiers: vec!["HYPER".into()],
        key: "S".into()
    })
    .is_err());
    assert!(validate_action(&Action::Shortcut {
        modifiers: vec!["SUPER".into(), "SHIFT".into()],
        key: "S".into(),
    })
    .is_ok());
}

#[test]
fn reports_process_nonzero_as_action_failure() {
    let runner = MockRunner {
        next_error: Some("exit status: 2".into()),
        ..Default::default()
    };
    let mut executor = ActionExecutor::new(runner, MockKeyboard::default());
    let err = executor
        .execute(&Action::Command("false".into()))
        .expect_err("nonzero process status should be reported");
    assert!(err.to_string().contains("exit status: 2"));
}

#[derive(Default)]
struct MockRunner {
    argv: Vec<Vec<String>>,
    next_error: Option<String>,
}

impl ProcessRunner for MockRunner {
    fn run(&mut self, argv: &[String]) -> io::Result<()> {
        self.argv.push(argv.to_vec());
        match self.next_error.take() {
            Some(error) => Err(io::Error::other(error)),
            None => Ok(()),
        }
    }
}
