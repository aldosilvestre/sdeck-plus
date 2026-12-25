use super::{action::validate_folder, View};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, Write},
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Metadata {
    version: u16,
    #[serde(deserialize_with = "unique_map")]
    pub(super) views: BTreeMap<String, View>,
    #[serde(
        default,
        deserialize_with = "unique_map",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub(super) profile_applications: BTreeMap<String, String>,
    /// Written only when some profile uses it, so other files stay as before.
    #[serde(
        default,
        rename = "return_to_previous",
        skip_serializing_if = "BTreeSet::is_empty"
    )]
    pub(super) profile_returns: BTreeSet<String>,
}

fn unique_map<'de, D, T>(deserializer: D) -> Result<BTreeMap<String, T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct UniqueMap<T>(std::marker::PhantomData<T>);
    impl<'de, T: Deserialize<'de>> serde::de::Visitor<'de> for UniqueMap<T> {
        type Value = BTreeMap<String, T>;
        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("a map of unique metadata keys")
        }
        fn visit_map<M>(self, mut map: M) -> Result<Self::Value, M::Error>
        where
            M: serde::de::MapAccess<'de>,
        {
            let mut views = BTreeMap::new();
            while let Some((key, view)) = map.next_entry::<String, T>()? {
                if views.insert(key, view).is_some() {
                    return Err(serde::de::Error::custom("duplicate metadata key"));
                }
            }
            Ok(views)
        }
    }
    deserializer.deserialize_map(UniqueMap(std::marker::PhantomData))
}

pub(super) fn load(root: &Path, layers: &crate::layers::LayerStore) -> io::Result<Metadata> {
    let path = root.join("organization.json");
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            // A dangling metadata symlink is unreadable, not a fresh install.
            match fs::symlink_metadata(&path) {
                Err(missing) if missing.kind() == io::ErrorKind::NotFound => {
                    return Ok(Metadata {
                        version: 1,
                        views: BTreeMap::new(),
                        profile_applications: BTreeMap::new(),
                        profile_returns: BTreeSet::new(),
                    });
                }
                Ok(_) => return Err(error),
                Err(other) => return Err(other),
            }
        }
        Err(error) => return Err(error),
    };
    let mut metadata: Metadata = serde_json::from_slice(&bytes)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    match metadata.version {
        1 => migrate(&mut metadata.views, layers)?,
        2 => {}
        _ => return Err(bad_metadata("unsupported organization version")),
    }
    validate(&metadata.views)?;
    validate_applications(&metadata.views, &metadata.profile_applications)?;
    validate_returns(&metadata.profile_applications, &metadata.profile_returns)?;
    Ok(metadata)
}

fn migrate(
    views: &mut BTreeMap<String, View>,
    layers: &crate::layers::LayerStore,
) -> io::Result<()> {
    let mut coordinates = BTreeSet::new();
    for view in views.values() {
        if view.parent_page.is_some()
            || !coordinates.insert((&view.profile, &view.folder, view.page))
        {
            return Err(bad_metadata("invalid legacy organization view"));
        }
    }
    let owners: BTreeMap<_, _> = views
        .iter()
        .filter(|(key, _)| layers.layers().contains_key(*key))
        .fold(BTreeMap::new(), |mut owners, (key, view)| {
            let coordinate = (view.profile.clone(), view.folder.clone());
            let entry = owners.entry(coordinate).or_insert((view.page, key.clone()));
            if view.page < entry.0 {
                *entry = (view.page, key.clone());
            }
            owners
        });
    for view in views.values_mut() {
        if !view.folder.is_empty() {
            let mut parent = view.folder.clone();
            parent.pop();
            view.parent_page = Some(
                owners
                    .get(&(view.profile.clone(), parent))
                    .ok_or_else(|| bad_metadata("legacy folder has no surviving parent page"))?
                    .1
                    .clone(),
            );
        }
    }
    Ok(())
}

pub(super) fn validate(views: &BTreeMap<String, View>) -> io::Result<()> {
    let mut coordinates = BTreeSet::new();
    for (key, view) in views {
        if key == crate::layers::DEFAULT_LAYER
            && (view.profile != crate::layers::DEFAULT_LAYER
                || !view.folder.is_empty()
                || view.page != 1)
        {
            return Err(bad_metadata("Base profile coordinates are protected"));
        }
        if !valid_name(key) || !valid_name(&view.profile) || view.page == 0 {
            return Err(bad_metadata("invalid layer key, profile, or page"));
        }
        if view
            .page_name
            .as_ref()
            .is_some_and(|name| !valid_name(name) || name.trim() != name)
        {
            return Err(bad_metadata("invalid page name"));
        }
        for name in &view.folder {
            validate_folder(name)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        }
        match &view.parent_page {
            None if view.folder.is_empty() => {}
            Some(owner) if !view.folder.is_empty() => {
                let parent = views
                    .get(owner)
                    .ok_or_else(|| bad_metadata("missing folder owner"))?;
                if parent.profile != view.profile
                    || parent.folder.len().checked_add(1) != Some(view.folder.len())
                    || !view.folder.starts_with(&parent.folder)
                {
                    return Err(bad_metadata("folder owner is outside parent scope"));
                }
            }
            Some(_) | None => return Err(bad_metadata("invalid root or folder owner")),
        }
        if !coordinates.insert((&view.profile, &view.folder, &view.parent_page, view.page)) {
            return Err(bad_metadata("duplicate organization view"));
        }
    }
    Ok(())
}

pub(super) fn valid_name(name: &str) -> bool {
    !name.trim().is_empty() && name.len() <= 64 && !name.chars().any(char::is_control)
}

fn bad_metadata(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn validate_applications(
    views: &BTreeMap<String, View>,
    applications: &BTreeMap<String, String>,
) -> io::Result<()> {
    for (profile, application) in applications {
        if profile == crate::layers::DEFAULT_LAYER
            || !views.values().any(|view| &view.profile == profile)
            || application.is_empty()
            || application.len() > 128
            || application.trim() != application
            || application.chars().any(char::is_control)
        {
            return Err(bad_metadata("invalid profile application"));
        }
    }
    Ok(())
}

fn validate_returns(
    applications: &BTreeMap<String, String>,
    returns: &BTreeSet<String>,
) -> io::Result<()> {
    if returns
        .iter()
        .all(|profile| applications.contains_key(profile))
    {
        Ok(())
    } else {
        Err(bad_metadata("invalid return to previous profile"))
    }
}

pub(super) fn persist(
    root: &Path,
    views: &BTreeMap<String, View>,
    profile_applications: &BTreeMap<String, String>,
    profile_returns: &BTreeSet<String>,
) -> io::Result<()> {
    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);
    validate(views)?;
    validate_applications(views, profile_applications)?;
    validate_returns(profile_applications, profile_returns)?;
    let bytes = serde_json::to_vec_pretty(&Metadata {
        version: 2,
        views: views.clone(),
        profile_applications: profile_applications.clone(),
        profile_returns: profile_returns.clone(),
    })
    .map_err(io::Error::other)?;
    fs::create_dir_all(root)?;
    let (temp, mut file) = loop {
        let sequence = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let temp = root.join(format!(
            ".organization.json.{}.{sequence}.tmp",
            std::process::id()
        ));
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)
        {
            Ok(file) => break (temp, file),
            // Left by a crashed run that had the same process number.
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    };
    let result = (|| {
        file.write_all(&bytes)?;
        file.sync_all()?;
        fs::rename(&temp, root.join("organization.json"))
    })();
    drop(file);
    match result {
        Ok(()) => Ok(()),
        Err(error) => {
            fs::remove_file(temp)?;
            Err(error)
        }
    }
}
