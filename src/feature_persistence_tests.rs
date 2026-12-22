use crate::{
    desktop_actions::{DesktopAction, ScrollDirection},
    device_control::DeviceAction,
    features::FeatureAction,
    info::InfoSource,
    layers::{Action, LayerStore, PageReturn, Trigger},
    obs::ObsAction,
    organization::NavigationAction,
};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};

static NEXT_ID: AtomicUsize = AtomicUsize::new(0);

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        Self(std::env::temp_dir().join(format!(
            "streamdeck-feature-storage-{}-{}",
            std::process::id(),
            NEXT_ID.fetch_add(1, Ordering::Relaxed)
        )))
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        if self.0.exists() {
            fs::remove_dir_all(&self.0).expect("remove test fixture");
        }
    }
}

#[test]
fn key_hold_storage_reload_swap_and_unbind_preserve_independent_metadata() {
    let fixture = Fixture::new();
    let mut store = LayerStore::open_at(&fixture.0).unwrap();
    store.create("Other").unwrap();
    let tap = Trigger::KeyPress(1);
    let hold = Trigger::KeyHold(1);
    let followup = PageReturn {
        layer: "Other".into(),
        seconds: 7,
    };
    store
        .bind("Base", tap.clone(), Action::Emit("tap".into()))
        .unwrap();
    store
        .bind("Base", hold.clone(), Action::Emit("hold".into()))
        .unwrap();
    store
        .bind("Base", Trigger::KeyHold(8), Action::None)
        .unwrap();
    store
        .bind("Other", hold.clone(), Action::Emit("other".into()))
        .unwrap();
    store
        .set_return("Base", &hold, Some(followup.clone()))
        .unwrap();
    store
        .set_info("Base", &tap, Some(InfoSource::Clock))
        .unwrap();
    store.persist().unwrap();
    let original = fs::read(fixture.0.join("layers.conf")).unwrap();
    let mut loaded = LayerStore::open_at(&fixture.0).unwrap();
    assert!(loaded.diagnostics().is_empty());
    assert!(loaded.conflicts().is_empty());
    assert_eq!(
        loaded.binding("Base", &hold),
        Some(Action::Emit("hold".into()))
    );
    assert_eq!(loaded.page_return("Base", &hold), Some(followup.clone()));
    assert!(!hold.is_touchscreen());
    loaded.swap_keys("Base", 1, 8).unwrap();
    assert_eq!(
        loaded.binding("Base", &Trigger::KeyHold(8)),
        Some(Action::Emit("hold".into()))
    );
    assert_eq!(loaded.binding("Base", &hold), Some(Action::None));
    assert_eq!(
        loaded.page_return("Base", &Trigger::KeyHold(8)),
        Some(followup)
    );
    assert_eq!(loaded.page_return("Base", &hold), None);
    assert_eq!(
        loaded.info_source("Base", &Trigger::KeyPress(8)),
        Some(InfoSource::Clock)
    );
    assert_eq!(
        loaded.binding("Other", &hold),
        Some(Action::Emit("other".into()))
    );
    assert_eq!(fs::read(fixture.0.join("layers.conf")).unwrap(), original);
    loaded.unbind("Base", &Trigger::KeyHold(8)).unwrap();
    assert_eq!(loaded.page_return("Base", &Trigger::KeyHold(8)), None);
    assert_eq!(
        loaded.binding("Base", &Trigger::KeyPress(8)),
        Some(Action::Emit("tap".into()))
    );
    loaded.persist().unwrap();
    let loaded = LayerStore::open_at(&fixture.0).unwrap();
    assert_eq!(loaded.binding("Base", &Trigger::KeyHold(8)), None);
    assert_eq!(loaded.binding("Base", &hold), Some(Action::None));
}

#[test]
fn key_hold_validation_rejects_invalid_input_without_mutating_bindings_or_disk() {
    let fixture = Fixture::new();
    let mut store = LayerStore::open_at(&fixture.0).unwrap();
    store
        .bind("Base", Trigger::KeyPress(1), Action::Emit("keep".into()))
        .unwrap();
    store.persist().unwrap();
    let original = fs::read(fixture.0.join("layers.conf")).unwrap();
    let bindings = store.layers()["Base"].bindings.clone();
    for (owner, trigger, action, message) in [
        (
            "Base",
            Trigger::KeyHold(0),
            Action::None,
            "key index out of range",
        ),
        (
            "Base",
            Trigger::KeyHold(9),
            Action::None,
            "key index out of range",
        ),
        (
            "Missing",
            Trigger::KeyHold(1),
            Action::None,
            "unknown layer",
        ),
        (
            "Base",
            Trigger::KeyHold(1),
            Action::Command("".into()),
            "commands must be non-empty shell strings without NUL bytes",
        ),
        (
            "Base",
            Trigger::KeyHold(1),
            Action::Feature(FeatureAction::Touchscreen(
                crate::features::TouchscreenAction::NextPage,
            )),
            "touchscreen page actions require a touchscreen gesture",
        ),
    ] {
        let error = store.bind(owner, trigger, action).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
        assert_eq!(error.to_string(), message);
        assert_eq!(store.layers()["Base"].bindings, bindings);
        assert_eq!(fs::read(fixture.0.join("layers.conf")).unwrap(), original);
    }
}

#[test]
fn key_hold_bundle_roundtrip_retains_actions_and_returns() {
    let fixture = Fixture::new();
    let root = fixture.0.join("source");
    let mut store = LayerStore::open_at(&root).unwrap();
    store.create("Other").unwrap();
    let hold = Trigger::KeyHold(8);
    let followup = PageReturn {
        layer: "Other".into(),
        seconds: 3,
    };
    store
        .bind(
            "Base",
            Trigger::KeyPress(8),
            Action::Feature(FeatureAction::Timer { seconds: 60 }),
        )
        .unwrap();
    store
        .bind(
            "Base",
            hold.clone(),
            Action::Feature(FeatureAction::CancelTimer),
        )
        .unwrap();
    store
        .set_return("Base", &hold, Some(followup.clone()))
        .unwrap();
    store.persist().unwrap();
    let bundle = fixture.0.join("hold.sdeck-plus.json");
    crate::config_bundle::export(&root, &bundle).unwrap();
    let destination = fixture.0.join("imported");
    assert_eq!(
        crate::config_bundle::import(&bundle, &destination).unwrap(),
        None
    );
    let loaded = LayerStore::open_at(&destination).unwrap();
    assert!(loaded.conflicts().is_empty());
    assert!(loaded.diagnostics().is_empty());
    assert_eq!(loaded.binding("Base", &hold), store.binding("Base", &hold));
    assert_eq!(loaded.page_return("Base", &hold), Some(followup));
    assert_eq!(
        loaded.binding("Base", &Trigger::KeyPress(8)),
        store.binding("Base", &Trigger::KeyPress(8))
    );
}

#[test]
fn none_binding_survives_reload_and_blocks_whole_strip_fallback() {
    let fixture = Fixture::new();
    let mut store = LayerStore::open_at(&fixture.0).unwrap();
    store
        .bind("Base", Trigger::ZoneTap(2), Action::None)
        .unwrap();
    store
        .bind(
            "Base",
            Trigger::TouchTap,
            Action::Command("must not run".into()),
        )
        .unwrap();
    store.persist().unwrap();

    let reloaded = LayerStore::open_at(&fixture.0).unwrap();
    assert!(reloaded.conflicts().is_empty());
    assert_eq!(
        reloaded.matching_action(&crate::protocol::Event::TouchTap { x: 250, y: 0 }),
        Some(Action::None),
    );
}

#[test]
fn feature_bindings_survive_layer_storage_and_reload() {
    let fixture = Fixture::new();
    let mut store = LayerStore::open_at(&fixture.0).unwrap();
    let features = [
        FeatureAction::Desktop(DesktopAction::Text {
            value: "  exact text\nwith spaces  ".into(),
            enter: false,
        }),
        FeatureAction::Navigation(NavigationAction::NextPage),
        FeatureAction::Device(DeviceAction::AdjustBrightness(-5)),
        FeatureAction::Obs(ObsAction::Scene("Live camera".into())),
        FeatureAction::Timer { seconds: 60 },
        FeatureAction::Desktop(DesktopAction::PlayAudio {
            path: "/tmp/recorded sound.wav".into(),
        }),
        FeatureAction::Desktop(DesktopAction::PlayAudio {
            path: "/tmp/recorded sound.mp3".into(),
        }),
        FeatureAction::Desktop(DesktopAction::PlayAudio {
            path: "/tmp/recorded sound.m4a".into(),
        }),
    ];
    for (index, feature) in features.iter().enumerate() {
        store
            .bind(
                "Base",
                Trigger::KeyPress(u8::try_from(index + 1).unwrap()),
                Action::Feature(feature.clone()),
            )
            .unwrap();
    }
    store.persist().unwrap();

    let reloaded = LayerStore::open_at(&fixture.0).unwrap();

    assert!(reloaded.diagnostics().is_empty());
    assert_eq!(
        reloaded.layers()["Base"].bindings,
        store.layers()["Base"].bindings
    );
}

#[test]
fn page_return_survives_reload_and_follows_its_binding() {
    let fixture = Fixture::new();
    let mut store = LayerStore::open_at(&fixture.0).unwrap();
    store.create("Studio").unwrap();
    let value = PageReturn {
        layer: "Studio".into(),
        seconds: 15,
    };
    let first = Trigger::KeyPress(1);
    store
        .bind("Base", first.clone(), Action::Command("run".into()))
        .unwrap();
    store
        .set_return("Base", &first, Some(value.clone()))
        .unwrap();
    assert!(store
        .set_return("Base", &Trigger::KeyPress(2), Some(value.clone()))
        .is_err());
    for (layer, seconds) in [("Missing", 5), ("Studio", 0), ("Studio", 86_401)] {
        let invalid = PageReturn {
            layer: layer.into(),
            seconds,
        };
        assert!(store.set_return("Base", &first, Some(invalid)).is_err());
    }
    store.persist().unwrap();

    let mut reloaded = LayerStore::open_at(&fixture.0).unwrap();
    assert!(reloaded.diagnostics().is_empty());
    assert_eq!(reloaded.page_return("Base", &first), Some(value.clone()));
    reloaded.swap_keys("Base", 1, 2).unwrap();
    assert_eq!(reloaded.page_return("Base", &first), None);
    assert_eq!(
        reloaded.page_return("Base", &Trigger::KeyPress(2)),
        Some(value)
    );
    reloaded.unbind("Base", &Trigger::KeyPress(2)).unwrap();
    assert_eq!(reloaded.page_return("Base", &Trigger::KeyPress(2)), None);

    reloaded
        .bind("Base", first.clone(), Action::Command("run".into()))
        .unwrap();
    reloaded
        .set_return(
            "Base",
            &first,
            Some(PageReturn {
                layer: "Studio".into(),
                seconds: 9,
            }),
        )
        .unwrap();
    reloaded.remove("Studio").unwrap();
    assert_eq!(reloaded.page_return("Base", &first), None);
}

#[test]
fn numeric_page_return_rows_from_earlier_builds_do_not_discard_the_configuration() {
    let fixture = Fixture::new();
    let mut store = LayerStore::open_at(&fixture.0).unwrap();
    let key = Trigger::KeyPress(1);
    store
        .bind("Base", key.clone(), Action::Command("run".into()))
        .unwrap();
    store.persist().unwrap();
    let path = fixture.0.join("layers.conf");
    let mut text = fs::read_to_string(&path).unwrap();
    text.push_str("return\t42617365\tk:1\t2\t5\n");
    fs::write(&path, text).unwrap();

    let reloaded = LayerStore::open_at(&fixture.0).unwrap();

    assert!(
        reloaded.diagnostics().is_empty(),
        "{:?}",
        reloaded.diagnostics()
    );
    assert_eq!(
        reloaded.layers()["Base"].bindings[&key],
        Action::Command("run".into())
    );
    assert_eq!(reloaded.page_return("Base", &key), None);
}

#[test]
fn information_only_key_persists_without_an_action_and_does_not_dispatch_one() {
    let fixture = Fixture::new();
    let mut store = LayerStore::open_at(&fixture.0).unwrap();
    let key = Trigger::KeyPress(1);
    store
        .set_info("Base", &key, Some(InfoSource::Clock))
        .unwrap();
    store.persist().unwrap();

    let reloaded = LayerStore::open_at(&fixture.0).unwrap();
    assert!(reloaded.conflicts().is_empty());
    assert_eq!(reloaded.binding("Base", &key), None);
    assert_eq!(reloaded.info_source("Base", &key), Some(InfoSource::Clock));
    assert_eq!(
        reloaded.matching_action(&crate::protocol::Event::Key {
            index: 0,
            pressed: true,
        }),
        None
    );
}

#[test]
fn independent_information_bindings_roundtrip_on_touchscreen_pages_without_actions() {
    use crate::{
        info::InformationBinding,
        plugins::{PluginBinding, Settings},
    };
    use crate::{local_artwork::ArtworkStore, organization::Organization};

    let fixture = Fixture::new();
    let mut store = LayerStore::open_at(&fixture.0).unwrap();
    let mut organization = Organization::open_at(&fixture.0, &store).unwrap();
    let page = organization.create_page(&mut store).unwrap();
    organization.sync(&store);
    let mut artwork = ArtworkStore::open_at_for_layer(&fixture.0, Some(store.active())).unwrap();
    store
        .initialize_touchscreens(&organization, &mut artwork)
        .unwrap();
    let owner = store.touchscreen_owner(&page).unwrap().to_owned();
    let mut settings = Settings::new();
    settings.insert("zone".into(), serde_json::Value::from(4));
    let plugin = InformationBinding::Plugin {
        binding: PluginBinding::new("demo", "display", settings),
    };
    let meter = InformationBinding::ObsMeter {
        input: "Microphone".into(),
    };
    store
        .set_information(&owner, &Trigger::ZoneTap(1), Some(plugin.clone()))
        .unwrap();
    store
        .set_information(&owner, &Trigger::ZonePress(2), Some(meter.clone()))
        .unwrap();
    store.persist().unwrap();
    organization.persist().unwrap();

    let mut reloaded = LayerStore::open_at(&fixture.0).unwrap();
    let organization = Organization::open_at(&fixture.0, &reloaded).unwrap();
    let mut artwork = ArtworkStore::open_at_for_layer(&fixture.0, Some(reloaded.active())).unwrap();
    reloaded
        .initialize_touchscreens(&organization, &mut artwork)
        .unwrap();
    let owner = reloaded.touchscreen_owner(&page).unwrap();
    for (trigger, expected) in [
        (Trigger::ZoneTap(1), plugin),
        (Trigger::ZonePress(2), meter),
    ] {
        assert_eq!(reloaded.binding(owner, &trigger), None);
        assert_eq!(reloaded.information(owner, &trigger), Some(expected));
    }
}

#[test]
fn independent_plugin_values_and_named_obs_meters_persist_per_key_without_actions() {
    use crate::info::InformationBinding;
    use crate::plugins::{PluginBinding, Settings};

    let fixture = Fixture::new();
    let mut store = LayerStore::open_at(&fixture.0).unwrap();
    let settings = |zone| {
        let mut settings = Settings::new();
        settings.insert("zone".into(), serde_json::Value::from(zone));
        settings
    };
    let first = Trigger::KeyPress(1);
    let second = Trigger::KeyPress(2);
    let third = Trigger::KeyPress(3);
    let fourth = Trigger::KeyPress(4);
    for (trigger, value) in [
        (
            &first,
            InformationBinding::Plugin {
                binding: PluginBinding::new("demo", "level", settings(1)),
            },
        ),
        (
            &second,
            InformationBinding::Plugin {
                binding: PluginBinding::new("demo", "status", settings(7)),
            },
        ),
        (
            &third,
            InformationBinding::ObsMeter {
                input: "Desktop Audio".into(),
            },
        ),
        (
            &fourth,
            InformationBinding::ObsMeter {
                input: "Music".into(),
            },
        ),
    ] {
        store.set_information("Base", trigger, Some(value)).unwrap();
    }
    assert!(store
        .set_information(
            "Base",
            &Trigger::KeyPress(5),
            Some(InformationBinding::ObsMeter { input: "  ".into() }),
        )
        .is_err());
    store.persist().unwrap();

    let reloaded = LayerStore::open_at(&fixture.0).unwrap();
    assert!(reloaded.conflicts().is_empty());
    for (trigger, value) in [
        (
            &first,
            InformationBinding::Plugin {
                binding: PluginBinding::new("demo", "level", settings(1)),
            },
        ),
        (
            &second,
            InformationBinding::Plugin {
                binding: PluginBinding::new("demo", "status", settings(7)),
            },
        ),
        (
            &third,
            InformationBinding::ObsMeter {
                input: "Desktop Audio".into(),
            },
        ),
        (
            &fourth,
            InformationBinding::ObsMeter {
                input: "Music".into(),
            },
        ),
    ] {
        assert_eq!(reloaded.binding("Base", trigger), None);
        assert_eq!(reloaded.information("Base", trigger), Some(value));
    }
    assert!(reloaded.info_sources().is_empty());
    for index in 0..4 {
        assert_eq!(
            reloaded.matching_action(&crate::protocol::Event::Key {
                index,
                pressed: true,
            }),
            None
        );
    }
}

#[test]
fn live_information_survives_reload_and_follows_its_control() {
    let fixture = Fixture::new();
    let mut store = LayerStore::open_at(&fixture.0).unwrap();
    let key = Trigger::KeyPress(1);
    store
        .bind("Base", key.clone(), Action::Command("run".into()))
        .unwrap();
    store
        .set_info("Base", &key, Some(InfoSource::Volume))
        .unwrap();
    store
        .set_info("Base", &Trigger::KeyPress(2), Some(InfoSource::Clock))
        .unwrap();
    assert_eq!(store.binding("Base", &Trigger::KeyPress(2)), None);
    store
        .bind(
            "Base",
            Trigger::Rotation(1, 2),
            Action::Command("run".into()),
        )
        .unwrap();
    assert!(store
        .set_info("Base", &Trigger::Rotation(1, 2), Some(InfoSource::Clock))
        .is_err());
    store
        .bind("Base", Trigger::TouchTap, Action::Command("run".into()))
        .unwrap();
    assert!(store
        .set_info("Base", &Trigger::TouchTap, Some(InfoSource::Clock))
        .is_err());
    let section = Trigger::ZoneTap(4);
    store
        .bind("Base", section.clone(), Action::Command("run".into()))
        .unwrap();
    store
        .set_info("Base", &section, Some(InfoSource::Clock))
        .unwrap();
    assert_eq!(store.zone_info_source("Base", 4), Some(InfoSource::Clock));
    assert!(store
        .bind("Base", Trigger::ZoneTap(5), Action::Command("run".into()))
        .is_err());
    let dial = Trigger::EncoderClockwise(2);
    store
        .bind("Base", dial.clone(), Action::Command("run".into()))
        .unwrap();
    store
        .set_info("Base", &dial, Some(InfoSource::Cpu))
        .unwrap();
    assert_eq!(store.zone_info_source("Base", 2), Some(InfoSource::Cpu));
    assert_eq!(store.zone_info_source("Base", 1), None);
    store.persist().unwrap();

    let mut reloaded = LayerStore::open_at(&fixture.0).unwrap();
    assert!(reloaded.conflicts().is_empty());
    assert_eq!(reloaded.info_source("Base", &key), Some(InfoSource::Volume));
    assert_eq!(
        reloaded.info_source("Base", &Trigger::KeyPress(2)),
        Some(InfoSource::Clock)
    );
    assert_eq!(reloaded.zone_info_source("Base", 2), Some(InfoSource::Cpu));
    assert_eq!(
        reloaded.info_sources().into_iter().collect::<Vec<_>>(),
        [InfoSource::Volume, InfoSource::Clock, InfoSource::Cpu]
    );
    reloaded.swap_keys("Base", 1, 2).unwrap();
    assert_eq!(reloaded.info_source("Base", &key), Some(InfoSource::Clock));
    assert_eq!(
        reloaded.info_source("Base", &Trigger::KeyPress(2)),
        Some(InfoSource::Volume)
    );
    reloaded.unbind("Base", &Trigger::KeyPress(2)).unwrap();
    reloaded.unbind("Base", &dial).unwrap();
    assert_eq!(
        reloaded.zone_info_source("Base", 4),
        Some(InfoSource::Clock)
    );
    reloaded.unbind("Base", &Trigger::ZoneTap(4)).unwrap();
    reloaded.set_info("Base", &key, None).unwrap();
    assert!(reloaded.info_sources().is_empty());
}

#[test]
fn touch_taps_choose_their_section_before_the_whole_strip() {
    use crate::protocol::Event;
    let fixture = Fixture::new();
    let mut store = LayerStore::open_at(&fixture.0).unwrap();
    for (trigger, name) in [
        (Trigger::ZoneTap(2), "second"),
        (Trigger::ZonePress(1), "held"),
        (Trigger::TouchTap, "strip"),
    ] {
        store
            .bind("Base", trigger, Action::Command(name.into()))
            .unwrap();
    }
    let command = |event: Event| match store.matching_action(&event) {
        Some(Action::Command(name)) => Some(name),
        _ => None,
    };
    assert_eq!(
        command(Event::TouchTap { x: 250, y: 10 }).as_deref(),
        Some("second")
    );
    assert_eq!(
        command(Event::TouchTap { x: 399, y: 10 }).as_deref(),
        Some("second")
    );
    assert_eq!(
        command(Event::TouchTap { x: 450, y: 10 }).as_deref(),
        Some("strip")
    );
    assert_eq!(
        command(Event::TouchTap { x: 900, y: 10 }).as_deref(),
        Some("strip")
    );
    assert_eq!(
        command(Event::TouchPress { x: 10, y: 10 }).as_deref(),
        Some("held")
    );
    assert_eq!(command(Event::TouchPress { x: 450, y: 10 }), None);
    store.persist().unwrap();
    let reloaded = LayerStore::open_at(&fixture.0).unwrap();
    assert!(reloaded.conflicts().is_empty());
    assert_eq!(reloaded.layers()["Base"].bindings.len(), 3);
}

#[test]
fn unknown_information_rows_are_kept_as_conflicts() {
    let fixture = Fixture::new();
    fs::create_dir_all(&fixture.0).unwrap();
    fs::write(
        fixture.0.join("layers.conf"),
        concat!(
            "streamdeck-layers-v1\n",
            "layer\t42617365\n",
            "binding\t42617365\tk:1\tcommand:72756e\n",
            "info\t42617365\tk:1\tno-such-source\n"
        ),
    )
    .unwrap();

    let store = LayerStore::open_at(&fixture.0).unwrap();

    assert_eq!(store.conflicts().len(), 1);
    assert!(store.conflicts()[0].kept);
    assert_eq!(store.info_source("Base", &Trigger::KeyPress(1)), None);
    assert_eq!(store.layers()["Base"].bindings.len(), 1);
}

fn hex_of(text: &str) -> String {
    text.bytes().map(|byte| format!("{byte:02x}")).collect()
}

#[test]
fn obs_volume_and_obs_meter_are_stored_as_separate_kinds_on_the_same_source() {
    use crate::info::InformationBinding;

    let fixture = Fixture::new();
    let mut store = LayerStore::open_at(&fixture.0).unwrap();
    let meter = |input: &str| InformationBinding::ObsMeter {
        input: input.into(),
    };
    let volume = |input: &str| InformationBinding::ObsVolume {
        input: input.into(),
    };
    // Two keys on the same source, one of each, and a third source's volume.
    for (key, value) in [
        (1, meter("Music")),
        (2, volume("Music")),
        (3, volume("Desktop Audio")),
    ] {
        store
            .set_information("Base", &Trigger::KeyPress(key), Some(value))
            .unwrap();
    }
    // An unusable name is refused for the volume as it is for the meter, and stores nothing.
    for name in ["", "  ", "Mi\nc", &"x".repeat(513)] {
        assert!(store
            .set_information("Base", &Trigger::KeyPress(4), Some(volume(name)))
            .is_err());
    }
    assert_eq!(store.information("Base", &Trigger::KeyPress(4)), None);
    store.persist().unwrap();

    // The meter's row is what earlier builds wrote; the volume has its own kind.
    let text = fs::read_to_string(fixture.0.join("layers.conf")).unwrap();
    let row = |trigger: &str, json: &str| format!("info2\t42617365\t{trigger}\t{}\n", hex_of(json));
    assert!(text.contains(&row("k:1", r#"{"kind":"obs_meter","input":"Music"}"#)));
    assert!(text.contains(&row("k:2", r#"{"kind":"obs_volume","input":"Music"}"#)));
    assert!(text.contains(&row(
        "k:3",
        r#"{"kind":"obs_volume","input":"Desktop Audio"}"#
    )));

    let reloaded = LayerStore::open_at(&fixture.0).unwrap();
    assert!(
        reloaded.conflicts().is_empty(),
        "{:?}",
        reloaded.conflicts()
    );
    for (key, value) in [
        (1, meter("Music")),
        (2, volume("Music")),
        (3, volume("Desktop Audio")),
    ] {
        let trigger = Trigger::KeyPress(key);
        assert_eq!(reloaded.binding("Base", &trigger), None);
        assert_eq!(reloaded.information("Base", &trigger), Some(value));
        assert_eq!(reloaded.info_source("Base", &trigger), None);
    }
    assert!(reloaded.info_sources().is_empty());
    for index in 0..3 {
        assert_eq!(
            reloaded.matching_action(&crate::protocol::Event::Key {
                index,
                pressed: true,
            }),
            None,
            "an information-only volume runs nothing"
        );
    }
}

#[test]
fn obs_volume_survives_touchscreen_pages_and_the_neo_window_beside_a_meter() {
    use crate::{
        info::InformationBinding, local_artwork::ArtworkStore, organization::Organization,
    };

    let fixture = Fixture::new();
    let mut store = LayerStore::open_at(&fixture.0).unwrap();
    let mut organization = Organization::open_at(&fixture.0, &store).unwrap();
    let page = organization.create_page(&mut store).unwrap();
    organization.sync(&store);
    let mut artwork = ArtworkStore::open_at_for_layer(&fixture.0, Some(store.active())).unwrap();
    store
        .initialize_touchscreens(&organization, &mut artwork)
        .unwrap();
    let owner = store.touchscreen_owner(&page).unwrap().to_owned();
    let volume = InformationBinding::ObsVolume {
        input: "Microphone".into(),
    };
    let meter = InformationBinding::ObsMeter {
        input: "Microphone".into(),
    };
    store
        .set_information(&owner, &Trigger::ZoneTap(1), Some(volume.clone()))
        .unwrap();
    store
        .set_information(&owner, &Trigger::ZonePress(2), Some(meter.clone()))
        .unwrap();
    store.persist().unwrap();
    organization.persist().unwrap();

    let mut reloaded = LayerStore::open_at(&fixture.0).unwrap();
    let organization = Organization::open_at(&fixture.0, &reloaded).unwrap();
    let mut artwork = ArtworkStore::open_at_for_layer(&fixture.0, Some(reloaded.active())).unwrap();
    reloaded
        .initialize_touchscreens(&organization, &mut artwork)
        .unwrap();
    let owner = reloaded.touchscreen_owner(&page).unwrap();
    for (trigger, expected) in [
        (Trigger::ZoneTap(1), volume.clone()),
        (Trigger::ZonePress(2), meter),
    ] {
        assert_eq!(reloaded.binding(owner, &trigger), None);
        assert_eq!(reloaded.information(owner, &trigger), Some(expected));
    }

    // The Neo's information window needs its own entry, as for every other kind.
    let neo = crate::device_model::DeviceModel::by_id("neo").unwrap();
    let neo_root = fixture.0.join("neo");
    let mut neo_store = LayerStore::open_at_model(&neo_root, neo).unwrap();
    assert!(neo_store
        .set_information("Base", &Trigger::Window, Some(volume.clone()))
        .is_err());
    neo_store
        .bind("Base", Trigger::Window, Action::None)
        .and_then(|_| neo_store.set_information("Base", &Trigger::Window, Some(volume.clone())))
        .unwrap();
    neo_store.persist().unwrap();
    let reopened = LayerStore::open_at_model(&neo_root, neo).unwrap();
    assert_eq!(reopened.information("Base", &Trigger::Window), Some(volume));
}

#[test]
fn obs_volume_is_a_known_kind_while_an_unknown_information_kind_is_still_kept_verbatim() {
    let fixture = Fixture::new();
    fs::create_dir_all(&fixture.0).unwrap();
    let known = hex_of(r#"{"kind":"obs_volume","input":"Music"}"#);
    let unknown = hex_of(r#"{"kind":"obs_level","input":"Music"}"#);
    fs::write(
        fixture.0.join("layers.conf"),
        format!(
            "streamdeck-layers-v1\nlayer\t42617365\ninfo2\t42617365\tk:1\t{known}\ninfo2\t42617365\tk:2\t{unknown}\n"
        ),
    )
    .unwrap();

    let store = LayerStore::open_at(&fixture.0).unwrap();

    // The volume is loaded; only the genuinely unknown kind is a (kept) conflict.
    assert_eq!(
        store.information("Base", &Trigger::KeyPress(1)),
        Some(crate::info::InformationBinding::ObsVolume {
            input: "Music".into()
        })
    );
    assert_eq!(store.conflicts().len(), 1);
    assert!(store.conflicts()[0].kept);
    assert!(
        store.conflicts()[0].reason.contains("obs_level"),
        "{}",
        store.conflicts()[0].reason
    );
    store.persist().unwrap();
    let text = fs::read_to_string(fixture.0.join("layers.conf")).unwrap();
    assert!(
        text.contains(&format!("info2\t42617365\tk:1\t{known}\n")),
        "{text}"
    );
    assert!(
        text.contains(&format!("info2\t42617365\tk:2\t{unknown}\n")),
        "the unknown kind is written back unchanged: {text}"
    );
}

#[test]
fn explicit_obs_controls_survive_layer_storage_and_reload() {
    let fixture = Fixture::new();
    let mut store = LayerStore::open_at(&fixture.0).unwrap();
    let actions = [
        ObsAction::StartRecording,
        ObsAction::StopRecording,
        ObsAction::PauseRecording,
        ObsAction::ResumeRecording,
        ObsAction::StartStreaming,
        ObsAction::StopStreaming,
    ];
    for (index, action) in actions.iter().enumerate() {
        store
            .bind(
                "Base",
                Trigger::KeyPress(u8::try_from(index + 1).unwrap()),
                Action::Feature(FeatureAction::Obs(action.clone())),
            )
            .unwrap();
    }
    store.persist().unwrap();
    let reloaded = LayerStore::open_at(&fixture.0).unwrap();
    assert!(reloaded.diagnostics().is_empty());
    for (index, action) in actions.into_iter().enumerate() {
        assert_eq!(
            reloaded.layers()["Base"].bindings
                [&Trigger::KeyPress(u8::try_from(index + 1).unwrap())],
            Action::Feature(FeatureAction::Obs(action))
        );
    }
}

#[test]
fn obs_parity_actions_survive_layer_storage_and_reload() {
    use crate::obs::ObsMediaCommand;
    // Given every action added for parity with Elgato's OBS plugin, with each media command.
    let mut actions = vec![
        ObsAction::ToggleReplayBuffer,
        ObsAction::StartReplayBuffer,
        ObsAction::StopReplayBuffer,
        ObsAction::SaveReplayBuffer,
        ObsAction::SceneCollection("Gaming / 2".into()),
        ObsAction::ToggleStudioMode,
        ObsAction::PreviewScene("BRB".into()),
        ObsAction::TransitionToProgram,
        ObsAction::ToggleFilter {
            source: "Camera".into(),
            filter: "Color correction".into(),
        },
        ObsAction::Screenshot,
        ObsAction::Transition("Fade".into()),
        ObsAction::ChapterMarker,
    ];
    actions.extend(ObsMediaCommand::ALL.map(|command| ObsAction::Media {
        input: "Intro video".into(),
        command,
    }));
    // A Stream Deck + has eight keys, so bind them eight at a time in fresh stores.
    for chunk in actions.chunks(8) {
        let fixture = Fixture::new();
        let mut store = LayerStore::open_at(&fixture.0).unwrap();
        for (index, action) in chunk.iter().enumerate() {
            store
                .bind(
                    "Base",
                    Trigger::KeyPress(u8::try_from(index + 1).unwrap()),
                    Action::Feature(FeatureAction::Obs(action.clone())),
                )
                .unwrap();
        }
        // When they are stored and the store is opened again.
        store.persist().unwrap();
        let reloaded = LayerStore::open_at(&fixture.0).unwrap();
        // Then nothing is reported and every key holds the same action.
        assert!(reloaded.diagnostics().is_empty());
        assert!(reloaded.conflicts().is_empty());
        for (index, action) in chunk.iter().enumerate() {
            assert_eq!(
                reloaded.layers()["Base"].bindings
                    [&Trigger::KeyPress(u8::try_from(index + 1).unwrap())],
                Action::Feature(FeatureAction::Obs(action.clone())),
                "{action:?}"
            );
        }
    }
}

#[test]
fn an_invalid_obs_parity_name_is_not_stored() {
    use crate::obs::ObsMediaCommand;
    // Given a new action with an empty name.
    let fixture = Fixture::new();
    let mut store = LayerStore::open_at(&fixture.0).unwrap();
    for action in [
        ObsAction::SceneCollection(String::new()),
        ObsAction::PreviewScene(" ".into()),
        ObsAction::Transition("a\nb".into()),
        ObsAction::Media {
            input: String::new(),
            command: ObsMediaCommand::Stop,
        },
        ObsAction::ToggleFilter {
            source: "Camera".into(),
            filter: String::new(),
        },
    ] {
        // When it is bound, then it is refused and the key stays unbound.
        let error = store
            .bind(
                "Base",
                Trigger::KeyPress(1),
                Action::Feature(FeatureAction::Obs(action.clone())),
            )
            .unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput, "{action:?}");
        assert!(!store.layers()["Base"]
            .bindings
            .contains_key(&Trigger::KeyPress(1)));
    }
}

#[test]
fn audio_input_and_obs_input_volume_actions_survive_layer_storage_and_reload() {
    use crate::desktop_actions::{DesktopAction, VolumeDirection};
    let fixture = Fixture::new();
    let mut store = LayerStore::open_at(&fixture.0).unwrap();
    let actions = [
        FeatureAction::Desktop(DesktopAction::InputVolumeStep {
            direction: VolumeDirection::Up,
            percent: 5,
        }),
        FeatureAction::Desktop(DesktopAction::InputVolumeStep {
            direction: VolumeDirection::Down,
            percent: 12,
        }),
        FeatureAction::Desktop(DesktopAction::ToggleInputMute),
        FeatureAction::Desktop(DesktopAction::CycleAudioInput),
        FeatureAction::Desktop(DesktopAction::SetAudioInput {
            name: "alsa_input.usb-Mic".into(),
        }),
        FeatureAction::Obs(ObsAction::InputVolume {
            input: "Mic/Aux".into(),
            direction: VolumeDirection::Down,
            db: 3,
        }),
    ];
    for (index, action) in actions.iter().enumerate() {
        store
            .bind(
                "Base",
                Trigger::KeyPress(u8::try_from(index + 1).unwrap()),
                Action::Feature(action.clone()),
            )
            .unwrap();
    }
    store.persist().unwrap();
    let reloaded = LayerStore::open_at(&fixture.0).unwrap();
    assert!(reloaded.diagnostics().is_empty());
    for (index, action) in actions.into_iter().enumerate() {
        assert_eq!(
            reloaded.layers()["Base"].bindings
                [&Trigger::KeyPress(u8::try_from(index + 1).unwrap())],
            Action::Feature(action)
        );
    }
}

#[test]
fn previous_brightness_and_scroll_records_load_as_typed_actions() {
    let fixture = Fixture::new();
    fs::create_dir_all(&fixture.0).unwrap();
    fs::write(
        fixture.0.join("layers.conf"),
        concat!(
            "streamdeck-layers-v1\n",
            "active\t42617365\n",
            "layer\t42617365\n",
            "binding\t42617365\tk:1\tbrightness-v1:50\n",
            "binding\t42617365\tr:1:+\tscroll-v1:down:2\n"
        ),
    )
    .unwrap();

    let store = LayerStore::open_at(&fixture.0).unwrap();

    assert!(store.diagnostics().is_empty());
    assert_eq!(
        store.layers()["Base"].bindings[&Trigger::KeyPress(1)],
        Action::Feature(FeatureAction::Device(DeviceAction::Brightness(50)))
    );
    assert_eq!(
        store.layers()["Base"].bindings[&Trigger::EncoderClockwise(1)],
        Action::Feature(FeatureAction::Desktop(DesktopAction::MouseScroll {
            direction: ScrollDirection::Down,
            ticks: 2,
        }))
    );
}

#[test]
fn malformed_extended_records_are_removed_and_logged_without_blocking_startup() {
    let fixture = Fixture::new();
    fs::create_dir_all(&fixture.0).unwrap();
    fs::write(
        fixture.0.join("layers.conf"),
        concat!(
            "streamdeck-layers-v1\n",
            "layer\t42617365\n",
            "binding\t42617365\tk:1\tbrightness-v1:101\n",
            "binding\t42617365\tk:2\tcommand:72756e\n",
            "binding\t42617365\tk:2\tcommand:6f74686572\n",
            "binding\t42617365\tk:3\tswitch:6e6f7065\n",
            "binding\t6e6f7065\tk:4\tcommand:72756e\n",
            "mystery\trow\n"
        ),
    )
    .unwrap();

    let store = LayerStore::open_at(&fixture.0).unwrap();

    assert!(store.diagnostics().is_empty());
    assert_eq!(store.conflicts().len(), 5);
    let base = &store.layers()["Base"].bindings;
    assert_eq!(base.len(), 1);
    assert_eq!(base[&Trigger::KeyPress(2)], Action::Command("run".into()));
    let log = fs::read_to_string(fixture.0.join(crate::layers::CONFLICT_LOG)).unwrap();
    assert_eq!(log.lines().count(), 5);
    assert!(log.contains("control=k:1") && log.contains("reason=duplicate binding"));
    assert!(log.contains("missing target layer") && log.contains("brightness-v1:101"));
    let rewritten = LayerStore::open_at(&fixture.0).unwrap();
    assert!(rewritten.conflicts().is_empty());
    assert_eq!(rewritten.layers()["Base"].bindings.len(), 1);
}

#[test]
fn legacy_volume_bindings_resave_byte_identically_and_load_as_step_five() {
    use crate::desktop_actions::{MediaCommand, VolumeDirection};
    // Captured from the code before volume steps existed.
    const GOLDEN: &str = concat!(
        "streamdeck-layers-v1\n",
        "active\t42617365\n",
        "layer\t42617365\n",
        "binding\t42617365\tk:1\tfeature-v1:7b224465736b746f70223a7b224d65646961223a22566f6c756d655570227d7d\n",
        "binding\t42617365\tk:2\tfeature-v1:7b224465736b746f70223a7b224d65646961223a22566f6c756d65446f776e227d7d\n",
    );
    let fixture = Fixture::new();
    fs::create_dir_all(&fixture.0).unwrap();
    fs::write(fixture.0.join("layers.conf"), GOLDEN).unwrap();

    let store = LayerStore::open_at(&fixture.0).unwrap();

    assert!(store.diagnostics().is_empty());
    let step = |trigger: Trigger| match store.layers()["Base"].bindings[&trigger].clone() {
        Action::Feature(FeatureAction::Desktop(action)) => action,
        other => panic!("unexpected {other:?}"),
    };
    assert_eq!(
        step(Trigger::KeyPress(1)),
        DesktopAction::Media(MediaCommand::VolumeUp)
    );
    assert_eq!(
        step(Trigger::KeyPress(2)).volume_step(),
        Some((VolumeDirection::Down, 5))
    );
    store.persist().unwrap();
    assert_eq!(
        fs::read_to_string(fixture.0.join("layers.conf")).unwrap(),
        GOLDEN
    );

    // Binding through the editor's canonical constructor also writes the legacy bytes.
    let other = Fixture::new();
    let mut fresh = LayerStore::open_at(&other.0).unwrap();
    for (key, direction) in [(1, VolumeDirection::Up), (2, VolumeDirection::Down)] {
        fresh
            .bind(
                "Base",
                Trigger::KeyPress(key),
                Action::Feature(FeatureAction::Desktop(DesktopAction::volume(direction, 5))),
            )
            .unwrap();
    }
    fresh.persist().unwrap();
    assert_eq!(
        fs::read_to_string(other.0.join("layers.conf")).unwrap(),
        GOLDEN
    );
}

#[test]
fn custom_volume_step_survives_reload() {
    use crate::desktop_actions::VolumeDirection;
    let fixture = Fixture::new();
    let mut store = LayerStore::open_at(&fixture.0).unwrap();
    let action = Action::Feature(FeatureAction::Desktop(DesktopAction::volume(
        VolumeDirection::Up,
        37,
    )));
    store
        .bind("Base", Trigger::EncoderClockwise(1), action.clone())
        .unwrap();
    store.persist().unwrap();

    let reloaded = LayerStore::open_at(&fixture.0).unwrap();

    assert_eq!(
        reloaded.layers()["Base"].bindings[&Trigger::EncoderClockwise(1)],
        action
    );
}

#[test]
fn hand_edited_out_of_range_volume_step_is_reported_and_never_applied() {
    let fixture = Fixture::new();
    fs::create_dir_all(&fixture.0).unwrap();
    let bad = r#"{"Desktop":{"VolumeStep":{"direction":"Up","percent":101}}}"#;
    let hex: String = bad.bytes().map(|byte| format!("{byte:02x}")).collect();
    fs::write(
        fixture.0.join("layers.conf"),
        format!(
            concat!(
                "streamdeck-layers-v1\n",
                "active\t42617365\n",
                "layer\t42617365\n",
                "binding\t42617365\tk:1\tcommand:72756e\n",
                "binding\t42617365\tk:2\tfeature-v1:{}\n"
            ),
            hex
        ),
    )
    .unwrap();

    let store = LayerStore::open_at(&fixture.0).unwrap();

    assert!(!store.conflicts().is_empty() || !store.diagnostics().is_empty());
    assert_eq!(store.binding("Base", &Trigger::KeyPress(2)), None);
    assert_eq!(
        store.binding("Base", &Trigger::KeyPress(1)),
        Some(Action::Command("run".into()))
    );
}
