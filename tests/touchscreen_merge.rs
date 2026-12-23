//! Merged touch sections in `touchscreen.json` and the `LayerStore` merge API
//! (odd/tasks/plugin-presets.md S4, S10, S11), through the public library API.

use sdeck_plus::{
    config_bundle,
    device_model::{DeviceModel, NEO, PLUS, PLUS_XL},
    info::InfoSource,
    layers::{Action, LayerStore, MergeLoss, PageReturn, SectionSpan, Trigger},
    local_artwork::{ArtworkStore, ArtworkTarget},
    organization::Organization,
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

static NEXT: AtomicUsize = AtomicUsize::new(0);

struct Fixture(PathBuf);
impl Fixture {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "sdeck-touch-merge-{}-{name}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn file(&self) -> Vec<u8> {
        fs::read(self.0.join("touchscreen.json")).unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Stores of `model` at `root` with initialized touch pages.
fn stores(root: &Path, model: &'static DeviceModel) -> (LayerStore, Organization, ArtworkStore) {
    let mut layers = LayerStore::open_at_model(root, model).unwrap();
    assert!(
        layers.diagnostics().is_empty(),
        "{:?}",
        layers.diagnostics()
    );
    let organization = Organization::open_at(root, &layers).unwrap();
    let mut artwork =
        ArtworkStore::open_at_for_layer_model(root, Some(layers.active()), model).unwrap();
    layers
        .initialize_touchscreens(&organization, &mut artwork)
        .unwrap();
    (layers, organization, artwork)
}

fn emit(text: &str) -> Action {
    Action::Emit(text.into())
}

/// The file this build wrote before merged sections existed, for one page
/// with a dial binding and a section tap with live information.
const VERSION_2: &str = r#"{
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

fn version_2_page(root: &Path) -> (LayerStore, Organization, ArtworkStore) {
    let (mut layers, organization, artwork) = stores(root, &PLUS);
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
    (layers, organization, artwork)
}

#[test]
fn without_merges_the_file_stays_version_2_byte_for_byte() {
    let fixture = Fixture::new("v2");
    let (layers, ..) = version_2_page(&fixture.0);
    assert_eq!(String::from_utf8(fixture.file()).unwrap(), VERSION_2);
    let reopened = LayerStore::open_at(&fixture.0).unwrap();
    assert!(reopened.diagnostics().is_empty());
    reopened.persist().unwrap();
    assert_eq!(String::from_utf8(fixture.file()).unwrap(), VERSION_2);
    drop(layers);
}

#[test]
fn a_pending_version_1_file_is_still_written_as_version_1() {
    let fixture = Fixture::new("v1");
    let document = br#"{"version":1,"profiles":[{"name":"Base","selected":0,"pages":[{"owner":"@touchscreen:1","bindings":[]}]}]}"#;
    fs::write(fixture.0.join("touchscreen.json"), document).unwrap();
    let mut layers = LayerStore::open_at(&fixture.0).unwrap();
    assert!(
        layers.diagnostics().is_empty(),
        "{:?}",
        layers.diagnostics()
    );
    layers
        .bind("@touchscreen:1", Trigger::ZoneTap(1), emit("keep"))
        .unwrap();
    layers.persist().unwrap();
    let written: serde_json::Value = serde_json::from_slice(&fixture.file()).unwrap();
    assert_eq!(
        written,
        serde_json::json!({"version":1,"profiles":[{"name":"Base","selected":0,"pages":[
            {"owner":"@touchscreen:1","bindings":[{"trigger":"ztap:1","action":"emit:6b656570"}]}
        ]}]})
    );
}

fn span(first: u8, last: u8) -> SectionSpan {
    SectionSpan { first, last }
}

fn json(fixture: &Fixture) -> serde_json::Value {
    serde_json::from_slice(&fixture.file()).unwrap()
}

fn picture(root: &Path) -> PathBuf {
    use gtk::gdk_pixbuf::{Colorspace, Pixbuf};
    let path = root.join("picture.png");
    let image = Pixbuf::new(Colorspace::Rgb, false, 8, 8, 8).unwrap();
    image.fill(0x336699ff);
    image.savev(&path, "png", &[]).unwrap();
    path
}

#[test]
fn merges_are_written_as_version_3_and_read_back() {
    let fixture = Fixture::new("v3");
    let (mut layers, organization, _artwork) = stores(&fixture.0, &PLUS_XL);
    let first = layers.touchscreen_owner("Base").unwrap().to_owned();
    let second = layers.create_touchscreen_page("Base").unwrap();
    // Given in any order, kept sorted.
    layers.merge_sections("Base", 4, 6).unwrap();
    layers.merge_sections("Base", 1, 2).unwrap();
    assert_eq!(layers.merged_sections("Base"), [span(1, 2), span(4, 6)]);
    assert_eq!(layers.merged_sections(&second), [span(1, 2), span(4, 6)]);
    assert!(layers.merged_sections(&first).is_empty());
    assert_eq!(layers.merged_section("Base", 5), Some(span(4, 6)));
    assert_eq!(layers.merged_section("Base", 3), None);
    layers.persist().unwrap();
    organization.persist().unwrap();
    let written = json(&fixture);
    assert_eq!(written["version"], 3);
    let pages = &written["profiles"][0]["pages"];
    assert_eq!(pages[0]["owner"], first.as_str());
    assert!(pages[0].get("merged").is_none(), "{written}");
    assert_eq!(pages[1]["merged"], serde_json::json!([[1, 2], [4, 6]]));
    let bytes = fixture.file();
    let (mut reopened, ..) = stores(&fixture.0, &PLUS_XL);
    assert_eq!(reopened.merged_sections(&second), [span(1, 2), span(4, 6)]);
    assert!(reopened.merged_sections(&first).is_empty());
    reopened.persist().unwrap();
    assert_eq!(fixture.file(), bytes);
    // Without merges the file is version 2 again.
    reopened.split_section(&second, 1).unwrap();
    reopened.split_section(&second, 4).unwrap();
    reopened.persist().unwrap();
    assert_eq!(json(&fixture)["version"], 2);
    assert!(!String::from_utf8(fixture.file())
        .unwrap()
        .contains("merged"));
}

#[test]
fn merging_then_splitting_writes_the_same_version_2_bytes_again() {
    let fixture = Fixture::new("round");
    let (mut layers, ..) = version_2_page(&fixture.0);
    layers.merge_sections("Base", 1, 4).unwrap();
    layers.persist().unwrap();
    assert_eq!(json(&fixture)["version"], 3);
    assert_eq!(
        json(&fixture)["profiles"][0]["pages"][0]["merged"],
        serde_json::json!([[1, 4]])
    );
    assert_eq!(layers.split_section("Base", 1).unwrap(), span(1, 4));
    layers.persist().unwrap();
    assert_eq!(String::from_utf8(fixture.file()).unwrap(), VERSION_2);
}

#[test]
fn versions_1_to_3_load() {
    for (version, merged) in [(1, None), (2, None), (3, Some("[[2,3]]")), (3, None)] {
        let fixture = Fixture::new("versions");
        let merged = merged
            .map(|spans| format!(r#""merged":{spans},"#))
            .unwrap_or_default();
        let document = format!(
            r#"{{"version":{version},"profiles":[{{"name":"Base","selected":0,"pages":[{{"owner":"@touchscreen:1",{merged}"bindings":[{{"trigger":"ztap:2","action":"none"}}]}}]}}]}}"#
        );
        fs::write(fixture.0.join("touchscreen.json"), &document).unwrap();
        let layers = LayerStore::open_at(&fixture.0).unwrap();
        assert!(
            layers.diagnostics().is_empty(),
            "version {version}: {:?}",
            layers.diagnostics()
        );
        let expected: &[SectionSpan] = if merged.is_empty() {
            &[]
        } else {
            &[SectionSpan { first: 2, last: 3 }]
        };
        assert_eq!(layers.merged_sections("@touchscreen:1"), expected);
        assert_eq!(
            layers.binding("@touchscreen:1", &Trigger::ZoneTap(2)),
            Some(Action::None)
        );
    }
}

/// A one-page document of `version` with `spans` and `bindings`.
fn document(version: u8, spans: &str, bindings: &str) -> String {
    format!(
        r#"{{"version":{version},"profiles":[{{"name":"Base","selected":0,"pages":[{{"owner":"@touchscreen:1","merged":{spans},"bindings":[{bindings}]}}]}}]}}"#
    )
}

#[test]
fn invalid_merges_keep_the_file_and_disable_writes() {
    let plus = &PLUS;
    let two = "a merged touch section needs at least two sections";
    let range = "touch section out of range";
    let overlap = "merged touch sections overlap";
    let cases: [(&str, &'static DeviceModel, String, &str); 11] = [
        ("one section", plus, document(3, "[[2,2]]", ""), two),
        ("reversed", plus, document(3, "[[3,2]]", ""), two),
        ("section zero", plus, document(3, "[[0,2]]", ""), range),
        ("past the last", plus, document(3, "[[3,5]]", ""), range),
        ("overlap", plus, document(3, "[[1,2],[2,3]]", ""), overlap),
        ("duplicate", plus, document(3, "[[1,2],[1,2]]", ""), overlap),
        (
            "malformed",
            plus,
            document(3, "[[1]]", ""),
            "invalid length 1",
        ),
        (
            "older version",
            plus,
            document(2, "[[1,2]]", ""),
            "merged touch sections need touchscreen configuration version 3",
        ),
        (
            "absorbed tap",
            plus,
            document(3, "[[1,3]]", r#"{"trigger":"ztap:2","action":"none"}"#),
            "touch section 2 is merged into touch section 1",
        ),
        (
            "absorbed press",
            plus,
            document(3, "[[1,3]]", r#"{"trigger":"zpress:3","action":"none"}"#),
            "touch section 3 is merged into touch section 1",
        ),
        (
            "no touch sections",
            &NEO,
            document(3, "[[1,2]]", ""),
            "this device has no touch sections to merge",
        ),
    ];
    for (case, model, text, reason) in cases {
        let fixture = Fixture::new("invalid");
        fs::write(fixture.0.join("touchscreen.json"), &text).unwrap();
        let mut layers = LayerStore::open_at_model(&fixture.0, model).unwrap();
        assert!(
            layers.diagnostics().iter().any(|line| line
                .starts_with("Invalid touchscreen configuration: ")
                && line.contains(reason)),
            "{case}: {:?}",
            layers.diagnostics()
        );
        assert!(layers.persist().is_err(), "{case}");
        assert!(
            layers.merge_sections("@touchscreen:1", 1, 2).is_err(),
            "{case}"
        );
        assert!(layers.split_section("@touchscreen:1", 1).is_err(), "{case}");
        assert_eq!(fixture.file(), text.as_bytes(), "{case}");
        assert!(!fixture.0.join("layers.conf").exists(), "{case}");
    }
}

#[test]
fn merging_reports_then_removes_what_the_absorbed_sections_held() {
    let fixture = Fixture::new("loss");
    let (mut layers, _organization, mut artwork) = stores(&fixture.0, &PLUS);
    let owner = layers.touchscreen_owner("Base").unwrap().to_owned();
    layers.create("Studio").unwrap();
    for (trigger, text) in [
        (Trigger::ZoneTap(1), "first"),
        (Trigger::ZonePress(1), "first hold"),
        (Trigger::ZoneTap(2), "lost tap"),
        (Trigger::ZonePress(3), "lost press"),
        (Trigger::ZoneTap(4), "outside"),
        (Trigger::EncoderPress(2), "dial"),
        (Trigger::EncoderClockwise(3), "turn"),
    ] {
        layers.bind("Base", trigger, emit(text)).unwrap();
    }
    layers
        .set_info("Base", &Trigger::ZonePress(3), Some(InfoSource::Clock))
        .unwrap();
    let back = PageReturn {
        layer: "Studio".into(),
        seconds: 5,
    };
    layers
        .set_return("Base", &Trigger::ZoneTap(2), Some(back.clone()))
        .unwrap();
    let image = picture(&fixture.0);
    for section in [1, 3] {
        artwork
            .assign_in_layer(&owner, ArtworkTarget::EncoderZone(section), &image)
            .unwrap();
    }
    let state = format!("{layers:?}");
    let loss = layers.merge_loss("Base", 1, 3, &artwork).unwrap();
    assert_eq!(
        loss,
        MergeLoss {
            owner: owner.clone(),
            bindings: vec![Trigger::ZoneTap(2), Trigger::ZonePress(3)],
            artwork: vec![3],
        }
    );
    assert!(!loss.is_empty());
    assert_eq!(loss.sections(), [2, 3]);
    assert_eq!(format!("{layers:?}"), state, "asking changes nothing");
    assert!(layers.merge_loss("Base", 3, 4, &artwork).unwrap().bindings == [Trigger::ZoneTap(4)]);
    let removed = layers.merge_sections("Base", 1, 3).unwrap();
    let summary: Vec<_> = removed
        .iter()
        .map(|item| {
            (
                item.layer.as_str(),
                item.trigger.clone(),
                item.action.clone(),
                item.page_return.clone(),
                item.info,
            )
        })
        .collect();
    assert_eq!(
        summary,
        [
            (
                owner.as_str(),
                Trigger::ZoneTap(2),
                emit("lost tap"),
                Some(back),
                None
            ),
            (
                owner.as_str(),
                Trigger::ZonePress(3),
                emit("lost press"),
                None,
                Some(InfoSource::Clock)
            ),
        ]
    );
    assert_eq!(
        artwork
            .clear_sections_in_layer(&owner, &[3, 5])
            .unwrap_err()
            .to_string(),
        "touch section out of range"
    );
    assert!(artwork
        .assigned_path_in_layer(&owner, ArtworkTarget::EncoderZone(3))
        .is_some());
    artwork
        .clear_sections_in_layer(&owner, &loss.artwork)
        .unwrap();
    layers.persist().unwrap();
    let check = |layers: &LayerStore, artwork: &ArtworkStore| {
        assert_eq!(layers.merged_sections("Base"), [span(1, 3)]);
        for (trigger, expected) in [
            (Trigger::ZoneTap(1), Some(emit("first"))),
            (Trigger::ZonePress(1), Some(emit("first hold"))),
            (Trigger::ZoneTap(2), None),
            (Trigger::ZonePress(3), None),
            (Trigger::ZoneTap(4), Some(emit("outside"))),
            (Trigger::EncoderPress(2), Some(emit("dial"))),
            (Trigger::EncoderClockwise(3), Some(emit("turn"))),
        ] {
            assert_eq!(layers.binding("Base", &trigger), expected, "{trigger:?}");
        }
        assert_eq!(layers.info_source("Base", &Trigger::ZonePress(3)), None);
        assert_eq!(layers.page_return("Base", &Trigger::ZoneTap(2)), None);
        assert!(artwork
            .assigned_path_in_layer(&owner, ArtworkTarget::EncoderZone(1))
            .is_some());
        assert!(artwork
            .assigned_path_in_layer(&owner, ArtworkTarget::EncoderZone(3))
            .is_none());
    };
    check(&layers, &artwork);
    let (reopened, _, artwork) = stores(&fixture.0, &PLUS);
    check(&reopened, &artwork);
    assert!(reopened
        .merge_loss("Base", 1, 4, &artwork)
        .unwrap()
        .bindings
        .contains(&Trigger::ZoneTap(4)));
}

#[test]
fn a_merge_that_takes_nothing_reports_an_empty_loss() {
    let fixture = Fixture::new("empty-loss");
    let (mut layers, _organization, artwork) = stores(&fixture.0, &PLUS);
    layers
        .bind("Base", Trigger::ZoneTap(2), emit("first"))
        .unwrap();
    layers
        .bind("Base", Trigger::EncoderPress(3), emit("dial"))
        .unwrap();
    let loss = layers.merge_loss("Base", 2, 4, &artwork).unwrap();
    assert!(loss.is_empty());
    assert!(loss.sections().is_empty());
    assert!(layers.merge_sections("Base", 2, 4).unwrap().is_empty());
}

#[test]
fn splitting_keeps_the_merged_bindings_and_picture_on_the_first_section() {
    let fixture = Fixture::new("split");
    let (mut layers, _organization, mut artwork) = stores(&fixture.0, &PLUS);
    let owner = layers.touchscreen_owner("Base").unwrap().to_owned();
    layers.merge_sections("Base", 2, 4).unwrap();
    layers
        .bind("Base", Trigger::ZoneTap(2), emit("tap"))
        .unwrap();
    layers
        .bind("Base", Trigger::ZonePress(2), emit("hold"))
        .unwrap();
    layers
        .set_info("Base", &Trigger::ZoneTap(2), Some(InfoSource::Clock))
        .unwrap();
    let image = artwork
        .assign_in_layer(&owner, ArtworkTarget::EncoderZone(2), picture(&fixture.0))
        .unwrap();
    layers.persist().unwrap();
    let disk = fixture.file();
    let state = format!("{layers:?}");
    for (section, message) in [
        (3, "no merge starts at touch section 3"),
        (1, "no merge starts at touch section 1"),
    ] {
        assert_eq!(
            layers
                .split_section("Base", section)
                .unwrap_err()
                .to_string(),
            message
        );
        assert_eq!(format!("{layers:?}"), state);
    }
    assert_eq!(layers.split_section("Base", 2).unwrap(), span(2, 4));
    assert!(layers.merged_sections("Base").is_empty());
    assert_eq!(fixture.file(), disk, "splitting is in memory until saved");
    layers.persist().unwrap();
    let (reopened, _, artwork) = stores(&fixture.0, &PLUS);
    assert!(reopened.merged_sections("Base").is_empty());
    assert_eq!(
        reopened.binding("Base", &Trigger::ZoneTap(2)),
        Some(emit("tap"))
    );
    assert_eq!(
        reopened.binding("Base", &Trigger::ZonePress(2)),
        Some(emit("hold"))
    );
    assert_eq!(
        reopened.info_source("Base", &Trigger::ZoneTap(2)),
        Some(InfoSource::Clock)
    );
    assert_eq!(
        artwork.assigned_path_in_layer(&owner, ArtworkTarget::EncoderZone(2)),
        Some(image)
    );
    for section in [3, 4] {
        assert_eq!(reopened.binding("Base", &Trigger::ZoneTap(section)), None);
    }
}

#[test]
fn binding_a_section_inside_a_merge_is_rejected() {
    let fixture = Fixture::new("absorbed");
    let (mut layers, ..) = stores(&fixture.0, &PLUS);
    layers.merge_sections("Base", 1, 3).unwrap();
    layers.persist().unwrap();
    let removed = {
        let mut copy = layers.clone();
        copy.split_section("Base", 1).unwrap();
        copy.bind("Base", Trigger::ZoneTap(2), emit("lost"))
            .unwrap();
        copy.merge_sections("Base", 1, 3).unwrap()
    };
    for (trigger, message) in [
        (
            Trigger::ZoneTap(2),
            "touch section 2 is merged into touch section 1",
        ),
        (
            Trigger::ZonePress(3),
            "touch section 3 is merged into touch section 1",
        ),
    ] {
        let state = format!("{layers:?}");
        let disk = fixture.file();
        assert_eq!(
            layers
                .bind("Base", trigger, emit("no"))
                .unwrap_err()
                .to_string(),
            message
        );
        assert_eq!(format!("{layers:?}"), state);
        assert_eq!(fixture.file(), disk);
    }
    // Undoing a removal cannot put a binding back inside a merge either.
    let state = format!("{layers:?}");
    assert!(layers.restore_removed(&removed).is_err());
    assert_eq!(format!("{layers:?}"), state);
    layers
        .bind("Base", Trigger::ZoneTap(1), emit("merged"))
        .unwrap();
    layers
        .bind("Base", Trigger::ZonePress(4), emit("outside"))
        .unwrap();
    layers
        .bind("Base", Trigger::EncoderPress(2), emit("dial"))
        .unwrap();
    layers
        .bind("Base", Trigger::EncoderCounterClockwise(3), emit("turn"))
        .unwrap();
}

#[test]
fn merge_requests_are_checked_without_changing_anything() {
    let fixture = Fixture::new("requests");
    let (mut layers, _organization, artwork) = stores(&fixture.0, &PLUS);
    layers.merge_sections("Base", 2, 3).unwrap();
    let state = format!("{layers:?}");
    for (first, last, message) in [
        (2, 2, "a merged touch section needs at least two sections"),
        (3, 1, "a merged touch section needs at least two sections"),
        (0, 2, "touch section out of range"),
        (3, 5, "touch section out of range"),
        (1, 2, "the sections overlap another merged section"),
        (3, 4, "the sections overlap another merged section"),
    ] {
        for error in [
            layers
                .merge_loss("Base", first, last, &artwork)
                .unwrap_err(),
            layers.merge_sections("Base", first, last).unwrap_err(),
        ] {
            assert_eq!(error.to_string(), message, "{first}-{last}");
        }
        assert_eq!(format!("{layers:?}"), state);
    }
    assert_eq!(
        layers
            .merge_sections("Missing", 1, 2)
            .unwrap_err()
            .to_string(),
        "unknown touchscreen page"
    );
    // A wider merge takes in the merges it covers.
    layers.merge_sections("Base", 1, 4).unwrap();
    assert_eq!(layers.merged_sections("Base"), [span(1, 4)]);
    layers.merge_sections("Base", 1, 4).unwrap();
    assert_eq!(layers.merged_sections("Base"), [span(1, 4)]);

    let neo = Fixture::new("neo");
    let mut layers = LayerStore::open_at_model(&neo.0, &NEO).unwrap();
    assert_eq!(
        layers.merge_sections("Base", 1, 2).unwrap_err().to_string(),
        "this device has no touch sections to merge"
    );
}

#[test]
fn merging_waits_for_a_pending_dial_migration() {
    let fixture = Fixture::new("pending");
    fs::write(
        fixture.0.join("touchscreen.json"),
        br#"{"version":1,"profiles":[{"name":"Base","selected":0,"pages":[{"owner":"@touchscreen:1","bindings":[]}]}]}"#,
    )
    .unwrap();
    let mut layers = LayerStore::open_at(&fixture.0).unwrap();
    assert!(layers.diagnostics().is_empty());
    let state = format!("{layers:?}");
    assert!(layers.merge_sections("@touchscreen:1", 1, 2).is_err());
    assert_eq!(format!("{layers:?}"), state);
    let organization = Organization::open_at(&fixture.0, &layers).unwrap();
    let mut artwork = ArtworkStore::open_at_for_layer(&fixture.0, Some("Base")).unwrap();
    layers
        .initialize_touchscreens(&organization, &mut artwork)
        .unwrap();
    layers.merge_sections("@touchscreen:1", 1, 2).unwrap();
    layers.persist().unwrap();
    assert_eq!(json(&fixture)["version"], 3);
}

#[test]
fn a_failed_save_of_a_merge_changes_neither_file() {
    let fixture = Fixture::new("paired");
    let (mut layers, ..) = version_2_page(&fixture.0);
    let old_layers = fs::read(fixture.0.join("layers.conf")).unwrap();
    layers.create("Studio").unwrap();
    layers.merge_sections("Base", 1, 2).unwrap();
    fs::create_dir(fixture.0.join("touchscreen.json.tmp")).unwrap();
    assert!(layers.persist().is_err());
    assert_eq!(fs::read(fixture.0.join("layers.conf")).unwrap(), old_layers);
    assert_eq!(String::from_utf8(fixture.file()).unwrap(), VERSION_2);
    fs::remove_dir(fixture.0.join("touchscreen.json.tmp")).unwrap();
    layers.persist().unwrap();
    let reopened = LayerStore::open_at(&fixture.0).unwrap();
    assert!(reopened.names().contains(&"Studio".to_owned()));
    assert_eq!(reopened.merged_sections("@touchscreen:1"), [span(1, 2)]);
}

#[test]
fn bundles_carry_merged_sections_unchanged() {
    let fixture = Fixture::new("bundle");
    let source = fixture.0.join("source");
    fs::create_dir(&source).unwrap();
    let (mut layers, organization, _artwork) = stores(&source, &PLUS);
    let second = layers.create_touchscreen_page("Base").unwrap();
    layers.merge_sections("Base", 2, 4).unwrap();
    layers
        .bind("Base", Trigger::ZoneTap(2), emit("merged"))
        .unwrap();
    layers.persist().unwrap();
    organization.persist().unwrap();
    let original = fs::read(source.join("touchscreen.json")).unwrap();
    assert!(String::from_utf8_lossy(&original).contains("\"version\": 3"));
    let bundle = fixture.0.join("merged.sdeck-plus.json");
    config_bundle::export(&source, &bundle).unwrap();
    let exported: serde_json::Value = serde_json::from_slice(&fs::read(&bundle).unwrap()).unwrap();
    let entry = exported["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["path"] == "touchscreen.json")
        .unwrap();
    assert_eq!(entry["data"].as_str().unwrap().as_bytes(), original);
    let target = fixture.0.join("target");
    config_bundle::import(&bundle, &target).unwrap();
    assert_eq!(fs::read(target.join("touchscreen.json")).unwrap(), original);
    let (restored, ..) = stores(&target, &PLUS);
    assert_eq!(restored.merged_sections(&second), [span(2, 4)]);
    assert_eq!(
        restored.binding(&second, &Trigger::ZoneTap(2)),
        Some(emit("merged"))
    );
    assert_eq!(fs::read(target.join("touchscreen.json")).unwrap(), original);
}

#[test]
fn merge_documents_at_the_edges_load_or_are_refused() {
    let plus = &PLUS;
    let cases: [(&str, &'static DeviceModel, String, bool); 16] = [
        ("+ XL, all six", &PLUS_XL, document(3, "[[1,6]]", ""), true),
        (
            "+ XL, past six",
            &PLUS_XL,
            document(3, "[[1,7]]", ""),
            false,
        ),
        ("+, all four", plus, document(3, "[[1,4]]", ""), true),
        (
            "two side by side",
            plus,
            document(3, "[[1,2],[3,4]]", ""),
            true,
        ),
        ("unsorted", plus, document(3, "[[3,4],[1,2]]", ""), true),
        ("negative", plus, document(3, "[[-1,2]]", ""), false),
        ("past a byte", plus, document(3, "[[1,300]]", ""), false),
        ("three numbers", plus, document(3, "[[1,2,3]]", ""), false),
        (
            "version 1 with a merge",
            plus,
            document(1, "[[1,2]]", ""),
            false,
        ),
        ("version 1, none", plus, document(1, "[]", ""), true),
        ("version 2, none", plus, document(2, "[]", ""), true),
        ("version 4, none", plus, document(4, "[]", ""), true),
        (
            "version 4 with a merge",
            plus,
            document(4, "[[1,2]]", ""),
            true,
        ),
        ("version 5", plus, document(5, "[]", ""), false),
        (
            "a dial under a merge",
            plus,
            document(3, "[[1,3]]", r#"{"trigger":"b:2","action":"none"}"#),
            true,
        ),
        (
            "an absorbed tap with information",
            plus,
            document(
                3,
                "[[1,2]]",
                r#"{"trigger":"ztap:2","action":"none","information":"clock"}"#,
            ),
            false,
        ),
    ];
    for (case, model, text, valid) in cases {
        let fixture = Fixture::new("edges");
        fs::write(fixture.0.join("touchscreen.json"), &text).unwrap();
        let mut layers = LayerStore::open_at_model(&fixture.0, model).unwrap();
        assert_eq!(
            layers.diagnostics().is_empty(),
            valid,
            "{case}: {:?}",
            layers.diagnostics()
        );
        if !valid {
            assert!(layers.persist().is_err(), "{case}");
            // Other edits cannot write either.
            let _ = layers.create("Studio");
            assert!(layers.persist().is_err(), "{case}");
            assert_eq!(fixture.file(), text.as_bytes(), "{case}");
            assert!(!fixture.0.join("layers.conf").exists(), "{case}");
        }
    }
}

#[test]
fn an_invalid_merge_on_a_later_page_keeps_the_whole_file() {
    let fixture = Fixture::new("second-page");
    let text = r#"{"version":3,"profiles":[{"name":"Base","selected":0,"pages":[{"owner":"@touchscreen:1","merged":[[1,2]],"bindings":[]},{"owner":"@touchscreen:2","merged":[[2,2]],"bindings":[]}]}]}"#;
    fs::write(fixture.0.join("touchscreen.json"), text).unwrap();
    let layers = LayerStore::open_at(&fixture.0).unwrap();
    assert!(
        layers
            .diagnostics()
            .iter()
            .any(|line| line.contains("a merged touch section needs at least two sections")),
        "{:?}",
        layers.diagnostics()
    );
    assert!(layers.persist().is_err());
    assert_eq!(fixture.file(), text.as_bytes());
}

#[test]
fn merging_by_keypad_page_takes_only_the_absorbed_taps_and_holds() {
    let fixture = Fixture::new("absorbed-only");
    let (mut layers, ..) = stores(&fixture.0, &PLUS);
    for (trigger, text) in [
        (Trigger::ZoneTap(1), "first"),
        (Trigger::ZonePress(1), "first hold"),
        (Trigger::ZoneTap(2), "lost tap"),
        (Trigger::ZonePress(3), "lost hold"),
        (Trigger::EncoderPress(2), "dial"),
        (Trigger::EncoderClockwise(3), "turn"),
        (Trigger::ZoneTap(4), "outside"),
    ] {
        layers.bind("Base", trigger, emit(text)).unwrap();
    }
    layers
        .set_info("Base", &Trigger::ZoneTap(2), Some(InfoSource::Clock))
        .unwrap();
    let removed = layers.merge_sections("Base", 1, 3).unwrap();
    assert_eq!(
        removed
            .iter()
            .map(|item| item.trigger.clone())
            .collect::<Vec<_>>(),
        [Trigger::ZoneTap(2), Trigger::ZonePress(3)]
    );
    for trigger in [
        Trigger::ZoneTap(1),
        Trigger::ZonePress(1),
        Trigger::EncoderPress(2),
        Trigger::EncoderClockwise(3),
        Trigger::ZoneTap(4),
    ] {
        assert!(layers.binding("Base", &trigger).is_some(), "{trigger:?}");
    }
    for trigger in [Trigger::ZoneTap(2), Trigger::ZonePress(3)] {
        assert_eq!(layers.binding("Base", &trigger), None, "{trigger:?}");
    }
    // Nothing goes back inside the merge, by keypad page or by touch page.
    assert!(layers.restore_removed(&removed).is_err());
    assert!(layers
        .set_info("Base", &Trigger::ZoneTap(2), Some(InfoSource::Clock))
        .is_err());
    let owner = layers.touchscreen_owner("Base").unwrap().to_owned();
    assert!(layers
        .bind(&owner, Trigger::ZoneTap(3), emit("no"))
        .is_err());
    layers.persist().unwrap();
    let (reopened, ..) = stores(&fixture.0, &PLUS);
    assert_eq!(reopened.merged_sections("Base"), [span(1, 3)]);

    // Splitting by keypad page keeps the first section's tap and hold.
    let mut split = reopened.clone();
    split.split_section("Base", 1).unwrap();
    assert_eq!(
        split.binding("Base", &Trigger::ZoneTap(1)),
        Some(emit("first"))
    );
    assert_eq!(
        split.binding("Base", &Trigger::ZonePress(1)),
        Some(emit("first hold"))
    );
    split.persist().unwrap();
    assert_eq!(json(&fixture)["version"], 2);

    // Refused requests change nothing.
    let mut layers = reopened;
    let state = format!("{layers:?}");
    assert!(layers.merge_sections("Base", 3, 4).is_err());
    assert!(layers.merge_sections("Base", 2, 2).is_err());
    assert!(layers.merge_sections("Base", 1, 5).is_err());
    assert!(layers.merge_sections("Missing", 1, 2).is_err());
    assert!(layers.split_section("Base", 2).is_err());
    assert_eq!(format!("{layers:?}"), state);
    // A wider merge takes the narrower one in.
    assert!(layers.merge_sections("Base", 1, 4).unwrap().len() == 1);
    assert_eq!(layers.merged_sections("Base"), [span(1, 4)]);
}

#[test]
fn a_bundle_with_merges_replaces_an_older_configuration_and_a_bad_one_is_refused() {
    let fixture = Fixture::new("bundle-older");
    let source = fixture.0.join("source");
    fs::create_dir(&source).unwrap();
    let (mut layers, organization, _artwork) = stores(&source, &PLUS);
    layers.merge_sections("Base", 1, 2).unwrap();
    layers
        .bind("Base", Trigger::ZoneTap(1), emit("merged"))
        .unwrap();
    layers.persist().unwrap();
    organization.persist().unwrap();
    let original = fs::read(source.join("touchscreen.json")).unwrap();
    let bundle = fixture.0.join("merged.sdeck-plus.json");
    config_bundle::export(&source, &bundle).unwrap();

    // A configuration written without merges takes the bundle's as it is.
    let target = fixture.0.join("target");
    fs::create_dir(&target).unwrap();
    let (mut older, organization, _artwork) = stores(&target, &PLUS);
    older
        .bind("Base", Trigger::ZoneTap(2), emit("old"))
        .unwrap();
    older.persist().unwrap();
    organization.persist().unwrap();
    assert!(
        String::from_utf8(fs::read(target.join("touchscreen.json")).unwrap())
            .unwrap()
            .contains("\"version\": 2")
    );
    config_bundle::import(&bundle, &target).unwrap();
    assert_eq!(fs::read(target.join("touchscreen.json")).unwrap(), original);

    // A bundle whose merge takes in a bound section is refused untouched.
    let mut edited: serde_json::Value =
        serde_json::from_slice(&fs::read(&bundle).unwrap()).unwrap();
    for entry in edited["files"].as_array_mut().unwrap() {
        if entry["path"] == "touchscreen.json" {
            entry["data"] = serde_json::Value::String(document(
                3,
                "[[1,2]]",
                r#"{"trigger":"ztap:2","action":"none"}"#,
            ));
        }
    }
    let bad = fixture.0.join("bad.sdeck-plus.json");
    fs::write(&bad, serde_json::to_vec(&edited).unwrap()).unwrap();
    let untouched = fixture.0.join("untouched");
    fs::create_dir(&untouched).unwrap();
    let (layers, organization, _artwork) = stores(&untouched, &PLUS);
    layers.persist().unwrap();
    organization.persist().unwrap();
    let before = fs::read(untouched.join("touchscreen.json")).unwrap();
    let error = config_bundle::import(&bad, &untouched).unwrap_err();
    assert_eq!(
        error.to_string(),
        "invalid or recovered layer configuration"
    );
    assert_eq!(
        fs::read(untouched.join("touchscreen.json")).unwrap(),
        before
    );
}
