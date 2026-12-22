//! The format version of `touchscreen.json`: information-only touch bindings need version 4
//! (an older build cannot read a binding without an `action`), files without one keep the
//! version they always had, and a file written by a newer build is refused with a clear message
//! and never touched. Through the public library API only.

use sdeck_plus::{
    info::{InfoSource, InformationBinding},
    layers::{Action, LayerStore, SectionSpan, Trigger},
    local_artwork::ArtworkStore,
    organization::Organization,
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

static NEXT: AtomicUsize = AtomicUsize::new(0);

const OWNER: &str = "@touchscreen:1";
const NEWEST: u64 = 4;

struct Fixture(PathBuf);
impl Fixture {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "sdeck-touch-format-{}-{name}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn file(&self) -> Vec<u8> {
        fs::read(self.0.join("touchscreen.json")).unwrap()
    }
    fn text(&self) -> String {
        String::from_utf8(self.file()).unwrap()
    }
    fn json(&self) -> serde_json::Value {
        serde_json::from_slice(&self.file()).unwrap()
    }
    fn write(&self, text: &str) {
        fs::write(self.0.join("touchscreen.json"), text).unwrap();
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A store at `root` with its touch pages initialized (written as version 2).
fn stores(root: &Path) -> (LayerStore, Organization, ArtworkStore) {
    let mut layers = LayerStore::open_at(root).unwrap();
    assert!(
        layers.diagnostics().is_empty(),
        "{:?}",
        layers.diagnostics()
    );
    let organization = Organization::open_at(root, &layers).unwrap();
    let mut artwork = ArtworkStore::open_at_for_layer(root, Some(layers.active())).unwrap();
    layers
        .initialize_touchscreens(&organization, &mut artwork)
        .unwrap();
    (layers, organization, artwork)
}

fn emit(text: &str) -> Action {
    Action::Emit(text.into())
}

fn hex(text: &str) -> String {
    text.bytes().map(|byte| format!("{byte:02x}")).collect()
}

/// What this build wrote before information-only bindings: a dial with an action and a section
/// tap with an action and live information.
const WITH_ACTIONS: &str = r#"{
  "version": 2,
  "profiles": [
    {
      "name": "Base",
      "selected": 0,
      "pages": [
        {
          "owner": "@touchscreen:1",
          "bindings": [
            {
              "trigger": "b:2",
              "action": "emit:6469616c"
            },
            {
              "trigger": "ztap:1",
              "action": "emit:6b656570",
              "information": "clock"
            }
          ]
        }
      ]
    }
  ]
}"#;

fn with_actions(root: &Path) -> LayerStore {
    let (mut layers, ..) = stores(root);
    layers
        .bind("Base", Trigger::ZoneTap(1), emit("keep"))
        .unwrap();
    layers
        .set_info("Base", &Trigger::ZoneTap(1), Some(InfoSource::Clock))
        .unwrap();
    layers
        .bind("Base", Trigger::EncoderPress(2), emit("dial"))
        .unwrap();
    layers.persist().unwrap();
    layers
}

#[test]
fn an_information_only_touch_binding_is_written_as_version_4() {
    let fixture = Fixture::new("write-4");
    let mut layers = with_actions(&fixture.0);
    assert_eq!(fixture.text(), WITH_ACTIONS);
    // Information on a section whose tap has no action at all.
    layers
        .set_info("Base", &Trigger::ZonePress(3), Some(InfoSource::Cpu))
        .unwrap();
    layers.persist().unwrap();
    assert_eq!(
        fixture.json(),
        serde_json::json!({"version": 4, "profiles": [{"name": "Base", "selected": 0, "pages": [{
            "owner": OWNER,
            "bindings": [
                {"trigger": "b:2", "action": "emit:6469616c"},
                {"trigger": "ztap:1", "action": "emit:6b656570", "information": "clock"},
                {"trigger": "zpress:3", "information": "cpu"},
            ]
        }]}]})
    );
    // Read back as it was, and not changed by being written again.
    let bytes = fixture.file();
    let reopened = LayerStore::open_at(&fixture.0).unwrap();
    assert!(
        reopened.diagnostics().is_empty(),
        "{:?}",
        reopened.diagnostics()
    );
    assert_eq!(reopened.binding(OWNER, &Trigger::ZonePress(3)), None);
    assert_eq!(
        reopened.info_source(OWNER, &Trigger::ZonePress(3)),
        Some(InfoSource::Cpu)
    );
    assert_eq!(
        reopened.binding(OWNER, &Trigger::ZoneTap(1)),
        Some(emit("keep"))
    );
    reopened.persist().unwrap();
    assert_eq!(fixture.file(), bytes);
}

#[test]
fn every_kind_of_information_only_binding_is_written_as_version_4() {
    let fixture = Fixture::new("kinds");
    let (mut layers, ..) = stores(&fixture.0);
    assert_eq!(fixture.json()["version"], 2);
    layers
        .set_information(
            "Base",
            &Trigger::ZoneTap(2),
            Some(InformationBinding::ObsMeter {
                input: "Microphone".into(),
            }),
        )
        .unwrap();
    layers.persist().unwrap();
    let written = fixture.json();
    assert_eq!(written["version"], 4, "{written}");
    assert_eq!(
        written["profiles"][0]["pages"][0]["bindings"],
        serde_json::json!([{
            "trigger": "ztap:2",
            "information": format!(
                "info2:{}",
                hex(r#"{"kind":"obs_meter","input":"Microphone"}"#)
            ),
        }])
    );
    let reopened = LayerStore::open_at(&fixture.0).unwrap();
    assert!(reopened.diagnostics().is_empty());
    assert_eq!(
        reopened.information(OWNER, &Trigger::ZoneTap(2)),
        Some(InformationBinding::ObsMeter {
            input: "Microphone".into()
        })
    );
}

#[test]
fn a_file_without_an_information_only_binding_keeps_its_version_and_bytes() {
    // Actions with information: version 2, byte for byte, however often it is written.
    let fixture = Fixture::new("keep-2");
    let layers = with_actions(&fixture.0);
    layers.persist().unwrap();
    assert_eq!(fixture.text(), WITH_ACTIONS);
    let reopened = LayerStore::open_at(&fixture.0).unwrap();
    assert!(reopened.diagnostics().is_empty());
    reopened.persist().unwrap();
    assert_eq!(fixture.text(), WITH_ACTIONS);

    // A merge alone: version 3.
    let fixture = Fixture::new("keep-3");
    let mut layers = with_actions(&fixture.0);
    layers.merge_sections("Base", 2, 3).unwrap();
    layers.persist().unwrap();
    let written = fixture.json();
    assert_eq!(written["version"], 3, "{written}");
    assert_eq!(
        written["profiles"][0]["pages"][0]["merged"],
        serde_json::json!([[2, 3]])
    );
}

#[test]
fn merged_sections_with_an_information_only_binding_are_written_as_version_4() {
    let fixture = Fixture::new("merged-4");
    let mut layers = with_actions(&fixture.0);
    layers
        .set_info("Base", &Trigger::ZonePress(3), Some(InfoSource::Cpu))
        .unwrap();
    layers.merge_sections("Base", 1, 2).unwrap();
    layers.persist().unwrap();
    let written = fixture.json();
    assert_eq!(written["version"], 4, "{written}");
    let page = &written["profiles"][0]["pages"][0];
    assert_eq!(page["merged"], serde_json::json!([[1, 2]]));
    assert_eq!(
        page["bindings"][2],
        serde_json::json!({"trigger": "zpress:3", "information": "cpu"})
    );
    let reopened = LayerStore::open_at(&fixture.0).unwrap();
    assert!(
        reopened.diagnostics().is_empty(),
        "{:?}",
        reopened.diagnostics()
    );
    assert_eq!(
        reopened.merged_sections(OWNER),
        [SectionSpan { first: 1, last: 2 }]
    );
    assert_eq!(
        reopened.info_source(OWNER, &Trigger::ZonePress(3)),
        Some(InfoSource::Cpu)
    );
}

#[test]
fn removing_the_last_information_only_binding_writes_the_older_version_again() {
    let fixture = Fixture::new("back");
    let mut layers = with_actions(&fixture.0);
    layers
        .set_info("Base", &Trigger::ZonePress(3), Some(InfoSource::Cpu))
        .unwrap();
    layers.persist().unwrap();
    assert_eq!(fixture.json()["version"], 4);
    layers
        .set_info("Base", &Trigger::ZonePress(3), None)
        .unwrap();
    layers.persist().unwrap();
    assert_eq!(fixture.text(), WITH_ACTIONS);
}

/// The file of a build that already had information-only bindings but still wrote version 2.
fn version_2_with_information_only() -> String {
    format!(
        r#"{{"version":2,"profiles":[{{"name":"Base","selected":0,"pages":[{{"owner":"{OWNER}","bindings":[{{"trigger":"b:2","action":"emit:6469616c"}},{{"trigger":"ztap:1","information":"info2:{}"}},{{"trigger":"zpress:3","information":"cpu"}}]}}]}}]}}"#,
        hex(r#"{"kind":"obs_meter","input":"Microphone"}"#)
    )
}

#[test]
fn a_version_2_file_with_information_only_bindings_loads_and_is_not_rewritten_by_loading() {
    for version in [2, 3] {
        let fixture = Fixture::new("legacy-info");
        let text = version_2_with_information_only().replacen(
            "\"version\":2",
            &format!("\"version\":{version}"),
            1,
        );
        fixture.write(&text);
        let layers = LayerStore::open_at(&fixture.0).unwrap();
        assert!(
            layers.diagnostics().is_empty(),
            "version {version}: {:?}",
            layers.diagnostics()
        );
        assert_eq!(
            layers.binding(OWNER, &Trigger::EncoderPress(2)),
            Some(emit("dial"))
        );
        assert_eq!(layers.binding(OWNER, &Trigger::ZoneTap(1)), None);
        assert_eq!(
            layers.information(OWNER, &Trigger::ZoneTap(1)),
            Some(InformationBinding::ObsMeter {
                input: "Microphone".into()
            })
        );
        assert_eq!(
            layers.info_source(OWNER, &Trigger::ZonePress(3)),
            Some(InfoSource::Cpu)
        );
        // Loading changed nothing on disk and created nothing.
        assert_eq!(fixture.text(), text, "version {version}");
        assert!(!fixture.0.join("layers.conf").exists());
        assert!(!fixture.0.join("touchscreen.json.tmp").exists());

        // The next save writes the new version with the same bindings.
        layers.persist().unwrap();
        let written = fixture.json();
        assert_eq!(written["version"], 4, "version {version}");
        let mut expected: serde_json::Value = serde_json::from_str(&text).unwrap();
        expected["version"] = serde_json::json!(4);
        assert_eq!(written, expected, "version {version}");
    }
}

#[test]
fn starting_up_over_a_version_2_file_with_information_only_bindings_saves_version_4() {
    let fixture = Fixture::new("legacy-start");
    fixture.write(&version_2_with_information_only());
    let (layers, ..) = stores(&fixture.0);
    assert_eq!(
        layers.info_source(OWNER, &Trigger::ZonePress(3)),
        Some(InfoSource::Cpu)
    );
    let written = fixture.json();
    assert_eq!(written["version"], 4);
    let mut expected: serde_json::Value =
        serde_json::from_str(&version_2_with_information_only()).unwrap();
    expected["version"] = serde_json::json!(4);
    assert_eq!(written, expected);
}

fn newer_message(found: u64) -> String {
    format!(
        "touchscreen.json was written by a newer sdeck-plus (format version {found}, this build \
         reads up to {NEWEST}); update sdeck-plus to open it. The file is left untouched and \
         saving is disabled"
    )
}

#[test]
fn a_file_from_a_newer_build_is_refused_with_a_message_and_left_untouched() {
    let cases = [
        // Strict reading would reject each of these before looking at the version.
        (
            "unknown field",
            r#"{"version":9,"profiles":[],"future":true}"#,
            9,
        ),
        (
            "unknown field in a binding",
            r#"{"version":5,"profiles":[{"name":"Base","selected":0,"pages":[{"owner":"@touchscreen:1","bindings":[{"trigger":"ztap:1","gesture":"swipe"}]}]}]}"#,
            5,
        ),
        ("missing profiles", r#"{"version":6}"#, 6),
        ("wrong shape", r#"{"version":7,"profiles":"later"}"#, 7),
        // Readable as it is, yet newer.
        (
            "readable",
            r#"{"version":5,"profiles":[{"name":"Base","selected":0,"pages":[{"owner":"@touchscreen:1","bindings":[]}]}]}"#,
            5,
        ),
        (
            "beyond a byte",
            r#"{"version":4294967296,"profiles":[]}"#,
            4294967296,
        ),
        (
            "the largest",
            r#"{"version":18446744073709551615}"#,
            u64::MAX,
        ),
    ];
    for (case, text, found) in cases {
        let fixture = Fixture::new("newer");
        fixture.write(text);
        let mut layers = LayerStore::open_at(&fixture.0).unwrap();
        assert_eq!(layers.diagnostics(), [newer_message(found)], "{case}");
        assert!(layers.touchscreen_invalid(), "{case}");
        // The store stays invalid: nothing can be saved or changed on disk.
        assert!(layers.persist().is_err(), "{case}");
        let _ = layers.create("Studio");
        assert!(layers.persist().is_err(), "{case}");
        assert_eq!(fixture.file(), text.as_bytes(), "{case}");
        assert!(!fixture.0.join("layers.conf").exists(), "{case}");
        assert!(!fixture.0.join("touchscreen.json.tmp").exists(), "{case}");
    }
}

#[test]
fn the_newest_version_this_build_writes_still_loads() {
    let fixture = Fixture::new("newest");
    let text = format!(
        r#"{{"version":{NEWEST},"profiles":[{{"name":"Base","selected":0,"pages":[{{"owner":"{OWNER}","bindings":[{{"trigger":"ztap:1","information":"clock"}}]}}]}}]}}"#
    );
    fixture.write(&text);
    let layers = LayerStore::open_at(&fixture.0).unwrap();
    assert!(
        layers.diagnostics().is_empty(),
        "{:?}",
        layers.diagnostics()
    );
    assert!(!layers.touchscreen_invalid());
    assert_eq!(
        layers.info_source(OWNER, &Trigger::ZoneTap(1)),
        Some(InfoSource::Clock)
    );
    assert_eq!(fixture.text(), text);
}

#[test]
fn other_invalid_files_keep_the_generic_message_and_stay_untouched() {
    let cases = [
        (
            "version zero",
            r#"{"version":0,"profiles":[]}"#,
            "unsupported or oversized touchscreen configuration",
        ),
        (
            "unknown field in a supported version",
            r#"{"version":4,"profiles":[],"future":true}"#,
            "unknown field `future`",
        ),
        (
            "missing field in a supported version",
            r#"{"version":3}"#,
            "missing field `profiles`",
        ),
        (
            "not a number",
            r#"{"version":"9","profiles":[]}"#,
            "invalid type: string",
        ),
        ("not json", "{ not json", "key must be a string"),
    ];
    for (case, text, reason) in cases {
        let fixture = Fixture::new("generic");
        fixture.write(text);
        let mut layers = LayerStore::open_at(&fixture.0).unwrap();
        let diagnostics = layers.diagnostics().to_vec();
        assert_eq!(diagnostics.len(), 1, "{case}: {diagnostics:?}");
        assert!(
            diagnostics[0].starts_with("Invalid touchscreen configuration: ")
                && diagnostics[0].contains(reason),
            "{case}: {diagnostics:?}"
        );
        assert!(!diagnostics[0].contains("newer sdeck-plus"), "{case}");
        assert!(layers.touchscreen_invalid(), "{case}");
        assert!(layers.persist().is_err(), "{case}");
        let _ = layers.create("Studio");
        assert_eq!(fixture.file(), text.as_bytes(), "{case}");
    }
}
