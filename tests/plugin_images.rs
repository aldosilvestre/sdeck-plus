//! Public-API tests for plugin default images: the manifest `image` fields (plugin and action),
//! their path and size checks at discovery, and `PluginRegistry::image`. Nothing is executed.

use sdeck_plus::plugins::{
    stage, CancelToken, PluginError, PluginManifest, PluginRegistry, PluginSource, StageError,
    StageOptions, MAX_IMAGE_BYTES,
};
use serde_json::{json, Value};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

struct Root(PathBuf);

impl Root {
    fn new() -> Self {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("sdeck-images-{}-{n}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn dir(&self) -> PathBuf {
        self.0.join("demo")
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn manifest(plugin_image: Option<&str>, action_image: Option<&str>) -> Value {
    let mut own = json!({"id": "own", "name": "Own", "controls": ["key"]});
    if let Some(image) = action_image {
        own["image"] = json!(image);
    }
    let mut value = json!({
        "id": "demo", "version": "1.0.0", "protocol_version": 1, "name": "Demo",
        "executable": "run",
        "actions": [own, {"id": "plain", "name": "Plain", "controls": ["key", "touch"]}]
    });
    if let Some(image) = plugin_image {
        value["image"] = json!(image);
    }
    value
}

/// Writes the plugin folder with `files` (relative path, bytes) and scans it.
fn install(root: &Root, manifest: &Value, files: &[(&str, Vec<u8>)]) -> PluginRegistry {
    let dir = root.dir();
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("manifest.json"), manifest.to_string()).unwrap();
    let run = dir.join("run");
    fs::write(&run, "#!/bin/sh\nexit 1\n").unwrap();
    fs::set_permissions(&run, fs::Permissions::from_mode(0o755)).unwrap();
    for (name, bytes) in files {
        let path = dir.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
    PluginRegistry::open(&root.0)
}

fn parse(value: &Value) -> Result<PluginManifest, PluginError> {
    PluginManifest::parse(value.to_string().as_bytes())
}

fn problem(registry: &PluginRegistry) -> String {
    assert!(registry.plugin("demo").is_none(), "plugin must not load");
    let problems = registry.problems();
    assert_eq!(problems.len(), 1, "{problems:?}");
    problems[0].error.to_string()
}

#[test]
fn the_image_limit_is_four_mebibytes() {
    assert_eq!(MAX_IMAGE_BYTES, 4 * 1024 * 1024);
}

#[test]
fn a_manifest_without_images_behaves_as_before() {
    let parsed = parse(&manifest(None, None)).unwrap();
    assert_eq!(parsed.image, None);
    assert_eq!(parsed.image_for("own"), None);
    assert_eq!(parsed.image_for("plain"), None);
    let text = serde_json::to_string(&parsed).unwrap();
    assert!(!text.contains("image"), "{text}");

    let root = Root::new();
    let mut registry = install(&root, &manifest(None, None), &[]);
    registry.set_enabled("demo", true).unwrap();
    assert_eq!(registry.image("demo", "own"), None);
}

#[test]
fn an_action_image_wins_and_other_actions_fall_back_to_the_plugin_image() {
    let parsed = parse(&manifest(Some("images/plugin.svg"), Some("own.PNG"))).unwrap();
    assert_eq!(parsed.image_for("own"), Some("own.PNG"));
    assert_eq!(parsed.image_for("plain"), Some("images/plugin.svg"));
    assert_eq!(parsed.image_for("missing"), None);

    let action_only = parse(&manifest(None, Some("own.jpeg"))).unwrap();
    assert_eq!(action_only.image_for("own"), Some("own.jpeg"));
    assert_eq!(action_only.image_for("plain"), None);
}

#[test]
fn unsafe_or_unsupported_image_paths_reject_the_manifest() {
    for bad in [
        "../outside.png",
        "/abs/image.png",
        "./image.png",
        "images/../image.png",
        "",
        "image.gif",
        "image",
        "image.png.txt",
    ] {
        for value in [manifest(Some(bad), None), manifest(None, Some(bad))] {
            let error = parse(&value).expect_err(bad);
            assert!(
                matches!(&error, PluginError::InvalidManifest(m) if m.contains("image")),
                "{bad}: {error}"
            );
        }
    }
    for good in ["a.png", "a.jpg", "a.JPEG", "dir/a.svg"] {
        parse(&manifest(Some(good), Some(good))).expect(good);
    }
}

#[test]
fn the_registry_gives_the_image_only_for_an_enabled_plugin() {
    let root = Root::new();
    let files = [
        ("images/plugin.png", b"png".to_vec()),
        ("own.svg", b"<svg/>".to_vec()),
    ];
    let mut registry = install(
        &root,
        &manifest(Some("images/plugin.png"), Some("own.svg")),
        &files,
    );
    assert!(registry.problems().is_empty(), "{:?}", registry.problems());
    assert_eq!(registry.image("demo", "own"), None, "disabled");

    registry.set_enabled("demo", true).unwrap();
    let base = fs::canonicalize(root.dir()).unwrap();
    assert_eq!(registry.image("demo", "own"), Some(base.join("own.svg")));
    assert_eq!(
        registry.image("demo", "plain"),
        Some(base.join("images/plugin.png"))
    );
    assert_eq!(registry.image("demo", "unknown"), None);
    assert_eq!(registry.image("other", "own"), None);

    registry.set_enabled("demo", false).unwrap();
    assert_eq!(registry.image("demo", "plain"), None);
}

#[test]
fn a_missing_image_file_is_a_problem() {
    let root = Root::new();
    let registry = install(&root, &manifest(Some("gone.png"), None), &[]);
    let error = problem(&registry);
    assert!(error.contains("gone.png"), "{error}");
}

#[test]
fn an_image_that_is_a_directory_is_a_problem() {
    let root = Root::new();
    fs::create_dir_all(root.dir().join("folder.png")).unwrap();
    let registry = install(&root, &manifest(None, Some("folder.png")), &[]);
    let error = problem(&registry);
    assert!(error.contains("folder.png"), "{error}");
}

#[test]
fn an_image_symlink_leaving_the_plugin_directory_is_a_problem() {
    let root = Root::new();
    let outside = root.0.join("outside.png");
    fs::write(&outside, b"png").unwrap();
    fs::create_dir_all(root.dir()).unwrap();
    std::os::unix::fs::symlink(&outside, root.dir().join("link.png")).unwrap();
    let registry = install(&root, &manifest(Some("link.png"), None), &[]);
    let error = problem(&registry);
    assert!(error.contains("outside the plugin directory"), "{error}");
}

#[test]
fn an_image_over_the_limit_is_a_problem_and_one_at_the_limit_loads() {
    let root = Root::new();
    let limit = MAX_IMAGE_BYTES as usize;
    let registry = install(
        &root,
        &manifest(Some("big.png"), None),
        &[("big.png", vec![0; limit + 1])],
    );
    let error = problem(&registry);
    assert!(
        error.contains("big.png") && error.contains(&MAX_IMAGE_BYTES.to_string()),
        "{error}"
    );

    let root = Root::new();
    let registry = install(
        &root,
        &manifest(Some("big.png"), None),
        &[("big.png", vec![0; limit])],
    );
    assert!(registry.problems().is_empty(), "{:?}", registry.problems());
    assert!(registry.plugin("demo").is_some());
}

#[test]
fn staging_a_project_checks_its_images() {
    let root = Root::new();
    let project = root.0.join("project");
    fs::create_dir_all(&project).unwrap();
    fs::write(
        project.join("manifest.json"),
        manifest(Some("gone.svg"), None).to_string(),
    )
    .unwrap();
    fs::write(project.join("run"), "#!/bin/sh\nexit 1\n").unwrap();
    fs::set_permissions(project.join("run"), fs::Permissions::from_mode(0o755)).unwrap();
    let tmp = root.0.join("tmp");
    fs::create_dir_all(&tmp).unwrap();
    let options = StageOptions::new().temp_dir(tmp);
    let Err(error) = stage(
        &PluginSource::Folder(project.clone()),
        &options,
        &CancelToken::new(),
    ) else {
        panic!("a missing image must refuse the plugin");
    };
    assert!(
        matches!(&error, StageError::Invalid(problems) if problems.iter().any(|p| p.contains("gone.svg"))),
        "{error:?}"
    );

    fs::write(project.join("gone.svg"), b"<svg/>").unwrap();
    stage(
        &PluginSource::Folder(project),
        &options,
        &CancelToken::new(),
    )
    .unwrap();
}

#[test]
fn the_registry_rechecks_an_image_replaced_after_the_scan() {
    let root = Root::new();
    let mut registry = install(
        &root,
        &manifest(Some("plugin.png"), None),
        &[("plugin.png", b"png".to_vec())],
    );
    registry.set_enabled("demo", true).unwrap();
    assert!(registry.image("demo", "plain").is_some());

    let outside = root.0.join("outside.png");
    fs::write(&outside, b"png").unwrap();
    fs::remove_file(root.dir().join("plugin.png")).unwrap();
    std::os::unix::fs::symlink(&outside, root.dir().join("plugin.png")).unwrap();
    assert_eq!(registry.image("demo", "plain"), None);
}
