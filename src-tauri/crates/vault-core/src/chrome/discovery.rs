//! Browser discovery helpers.
//!
//! This module turns host path heuristics into `BrowserProfile` read models.
//! It intentionally keeps discovery separate from staging/parsing so we can be
//! honest about unreadable/missing profiles without mutating or opening them.

use super::staging::profile_storage_bytes;
use super::*;
use crate::models::{BrowserAvailability, BrowserDiscoveryIssue, SelectedBrowserSource};
use std::io::{self, ErrorKind};

/// The same observation supplies the selectable profiles and any incomplete parts of the scan.
#[derive(Default)]
pub struct DiscoveredProfiles {
    pub profiles: Vec<BrowserProfile>,
    pub issues: Vec<BrowserDiscoveryIssue>,
    bindings: BTreeMap<String, ProfileBinding>,
}

struct ProfileBinding {
    path: PathBuf,
    name: String,
}

impl DiscoveredProfiles {
    /// Return every selected key in selection order, including keys absent from this scan.
    pub fn selected_sources(&self, ids: &[String]) -> Vec<SelectedBrowserSource> {
        ids.iter()
            .map(|id| {
                use BrowserAvailability::*;
                let profile = self.profiles.iter().find(|profile| &profile.profile_id == id);
                let binding = self.bindings.get(id);
                let availability = match profile {
                    Some(p) if p.history_readable => Readable,
                    Some(p) if profile_issue(p) == Some("source-permission-denied") => Denied,
                    Some(p) if p.access_issue.is_some() => Unresolved,
                    Some(_) => Missing,
                    None => match self.issue_for(id) {
                        Some(issue) if issue.code == "source-permission-denied" => Denied,
                        Some(_) => Unresolved,
                        None => binding.map_or(Unresolved, |b| b.missing_history(id)),
                    },
                };
                SelectedBrowserSource {
                    profile_id: id.clone(),
                    last_known_display_name: profile
                        .map(|p| p.profile_name.clone())
                        .or_else(|| binding.map(|b| b.name.clone())),
                    availability,
                }
            })
            .collect()
    }

    pub(crate) fn issue_for(&self, id: &str) -> Option<&BrowserDiscoveryIssue> {
        let (browser, suffix) = id.split_once(':')?;
        self.issues.iter().find(|issue| {
            if let Some(profile) = &issue.profile_id {
                return profile == id;
            }
            issue.browser_key == browser
                && match self.bindings.get(id) {
                    Some(binding) => binding.path.starts_with(&issue.root_path),
                    None => suffix.split_once('/').is_none_or(|(tag, _)| tag == issue.root_tag),
                }
        })
    }
}

impl ProfileBinding {
    fn missing_history(&self, id: &str) -> BrowserAvailability {
        use BrowserAvailability::*;
        let browser = id.split_once(':').map(|(browser, _)| browser);
        let filename = match browser {
            Some("safari") => "History.db",
            Some(key) if FIREFOX_BROWSERS.iter().any(|b| b.key == key) => "places.sqlite",
            Some(key) if CHROMIUM_BROWSERS.iter().any(|b| b.key == key) => "History",
            _ => return Unresolved,
        };
        match fs::metadata(self.path.join(filename)) {
            Err(e) if e.kind() == ErrorKind::NotFound => Missing,
            Err(e) if e.kind() == ErrorKind::PermissionDenied => Denied,
            _ => Unresolved,
        }
    }
}

fn issue_code(permission_denied: bool) -> &'static str {
    if permission_denied { "source-permission-denied" } else { "source-unreadable" }
}

fn profile_issue(profile: &BrowserProfile) -> Option<&'static str> {
    profile.access_issue.as_deref().map(|issue| {
        issue_code(matches!(
            issue,
            "source-permission-denied" | crate::browser_access::DISCOVERY_ISSUE_FULL_DISK_ACCESS
        ))
    })
}

/// Discovers supported browser profiles across the current host roots and overrides.
pub fn discover_profiles(
    vault: Option<&crate::Vault>,
    mut roots: BrowserRoots,
) -> Result<DiscoveredProfiles> {
    let bindings: BTreeMap<String, ProfileBinding> = match vault {
        Some(vault) => vault.read(vault_store::Db::Archive, |s| {
            let rows = s.query(
                "SELECT profile_key, profile_path, profile_name FROM source_profiles
                 WHERE profile_key IS NOT NULL",
                (),
                |row| {
                    let key = row.get::<String>(0)?;
                    let path = PathBuf::from(row.get::<String>(1)?);
                    Ok((key, ProfileBinding { path, name: row.get(2)? }))
                },
            )?;
            Ok(rows.into_iter().collect())
        })?,
        None => BTreeMap::new(),
    };
    let mut found = DiscoveredProfiles { bindings, ..Default::default() };
    for definition in CHROMIUM_BROWSERS {
        if let Some(installations) = roots.installations.remove(definition.key) {
            profiles_for_roots(&mut found, definition.key, installations, |root, errors| {
                discover_chromium_profiles(definition, root, errors)
            });
        }
    }
    for definition in FIREFOX_BROWSERS {
        if let Some(installations) = roots.installations.remove(definition.key) {
            profiles_for_roots(&mut found, definition.key, installations, |root, errors| {
                discover_firefox_profiles(definition, root, errors)
            });
        }
    }
    discover_safari_profiles(&mut found, roots.safari_default, roots.safari_container);
    found.profiles.sort_by(|left, right| {
        left.browser_name
            .cmp(&right.browser_name)
            .then(left.profile_name.cmp(&right.profile_name))
            .then(left.profile_id.cmp(&right.profile_id))
    });
    Ok(found)
}

/// A saved plain key reserves its original installation even while that root is absent.
fn profiles_for_roots(
    found: &mut DiscoveredProfiles,
    browser: &str,
    roots: Vec<super::paths::ProfileRoot>,
    scan: impl Fn(&Path, &mut Vec<io::Error>) -> Result<Vec<BrowserProfile>>,
) {
    let bindings = &found.bindings;
    let mut candidates = Vec::new();
    for root in &roots {
        let issue = |code: &str, profile_id| BrowserDiscoveryIssue {
            browser_key: browser.into(),
            root_path: root.path.clone(),
            root_tag: root.tag.into(),
            profile_id,
            code: code.into(),
        };
        let mut errors = Vec::new();
        let profiles = match scan(&root.path, &mut errors) {
            Ok(profiles) => profiles,
            Err(error) => {
                found.issues.push(issue(
                    issue_code(crate::browser_access::is_permission_denied(&error)),
                    None,
                ));
                continue;
            }
        };
        let codes: BTreeSet<_> = errors
            .iter()
            .map(|error| issue_code(error.kind() == ErrorKind::PermissionDenied))
            .collect();
        for code in codes {
            found.issues.push(issue(code, None));
        }
        candidates.extend(profiles.into_iter().map(|profile| (root, profile)));
    }
    // A directory can be registered in an INI and reached through a symlink or a second
    // installation. Prefer an archived route to that directory, then enumeration order.
    let bound_paths: BTreeSet<_> =
        bindings.values().map(|binding| binding.path.as_path()).collect();
    candidates.sort_by_key(|(_, profile)| !bound_paths.contains(Path::new(&profile.profile_path)));
    let mut physical = BTreeSet::new();
    candidates.retain(|(_, profile)| {
        let path = Path::new(&profile.profile_path);
        physical.insert(path.canonicalize().unwrap_or_else(|_| path.to_owned()))
    });
    let mut assigned = BTreeSet::new();
    for (root, mut profile) in candidates {
        let path = Path::new(&profile.profile_path);
        let (_, leaf) = profile.profile_id.split_once(':').expect("discovery key");
        // A relative INI registration may itself contain directories. Keeping that relative
        // path distinguishes two registrations with the same leaf inside one installation.
        let base = if profile.browser_family == "firefox" {
            firefox_ini_root(&root.path)
        } else {
            &root.path
        };
        let relative = path
            .strip_prefix(base)
            .ok()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new(leaf));
        let qualified =
            format!("{browser}:{}/{}", root.tag, relative.to_string_lossy().replace('\\', "/"));
        let owner = bindings.get(&profile.profile_id).map(|b| &b.path).filter(|bound| {
            roots.iter().any(|r| {
                bound.starts_with(if profile.browser_family == "firefox" {
                    firefox_ini_root(&r.path)
                } else {
                    &r.path
                })
            })
        });
        // A backup binds the profile folder; a direct import under this key binds the History
        // file inside it. Either names this folder as the key's owner.
        let keep_plain = owner.map_or_else(
            || {
                !assigned.contains(&profile.profile_id)
                    && bindings.get(&qualified).is_none_or(|b| path != b.path)
            },
            |bound| bound.starts_with(path),
        );
        if !keep_plain {
            profile.profile_id = qualified;
        }
        assigned.insert(profile.profile_id.clone());
        if let Some(code) = profile_issue(&profile) {
            found.issues.push(BrowserDiscoveryIssue {
                browser_key: browser.into(),
                root_path: root.path.clone(),
                root_tag: root.tag.into(),
                profile_id: Some(profile.profile_id.clone()),
                code: code.into(),
            });
        }
        found.profiles.push(profile);
    }
}

/// Discovers Chromium-family profiles for one browser definition.
fn discover_chromium_profiles(
    definition: ChromiumBrowserDefinition,
    root: &Path,
    errors: &mut Vec<io::Error>,
) -> Result<Vec<BrowserProfile>> {
    let mut profiles = Vec::new();
    if !root.try_exists()? {
        return Ok(profiles);
    }
    let chrome_version = fs::read_to_string(root.join("Last Version"))
        .ok()
        .map(|content| content.trim().to_string());
    let info_cache = read_chromium_info_cache(root).unwrap_or_default();

    if info_cache.is_empty() {
        profiles.extend(fallback_chromium_profiles(
            definition,
            root,
            chrome_version.as_deref(),
            errors,
        )?);
        return Ok(profiles);
    }

    for (raw_profile_id, details) in info_cache {
        let profile_path = root.join(&raw_profile_id);
        let history_path = profile_path.join("History");
        let favicons_path = profile_path.join("Favicons");
        let (history_exists, history_readable, access_issue) = history_access_state(&history_path);
        let favicons_exists = favicons_path.try_exists().unwrap_or(true);
        let (history_bytes, favicons_bytes, supporting_bytes) = profile_storage_bytes(
            &history_path,
            favicons_exists.then_some(favicons_path.as_path()),
        );
        profiles.push(BrowserProfile {
            profile_id: format!("{}:{}", definition.key, raw_profile_id),
            profile_name: details
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or(&raw_profile_id)
                .to_string(),
            browser_family: definition.family.to_string(),
            browser_name: definition.name.to_string(),
            user_name: details.get("user_name").and_then(Value::as_str).map(ToString::to_string),
            profile_path: profile_path.display().to_string(),
            history_path: (history_exists || access_issue.is_some())
                .then(|| history_path.display().to_string()),
            favicons_path: favicons_exists.then(|| favicons_path.display().to_string()),
            history_exists,
            history_readable,
            access_issue,
            browser_version: chrome_version.clone(),
            history_file_name: "History".to_string(),
            history_bytes,
            favicons_bytes,
            supporting_bytes,
            retention_boundary: retention_boundary_for_browser(definition.family),
        });
    }
    Ok(profiles)
}

/// Reads Chromium's `Local State` profile info cache when present.
fn read_chromium_info_cache(root: &Path) -> Result<BTreeMap<String, Value>> {
    let local_state_path = root.join("Local State");
    if !local_state_path.try_exists()? {
        return Ok(BTreeMap::new());
    }

    let local_state = fs::read_to_string(&local_state_path)
        .with_context(|| format!("reading {}", local_state_path.display()))?;
    let json: Value = serde_json::from_str(&local_state)?;
    Ok(json
        .get("profile")
        .and_then(|profile| profile.get("info_cache"))
        .and_then(Value::as_object)
        .map(|cache| {
            cache
                .iter()
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect::<BTreeMap<_, _>>()
        })
        .unwrap_or_default())
}

/// Falls back to directory scanning when Chromium `Local State` is missing or incomplete.
pub(super) fn fallback_chromium_profiles(
    definition: ChromiumBrowserDefinition,
    root: &Path,
    browser_version: Option<&str>,
    errors: &mut Vec<io::Error>,
) -> Result<Vec<BrowserProfile>> {
    let mut profiles = Vec::new();
    if let Some(profile) = direct_root_chromium_profile(definition, root, browser_version) {
        profiles.push(profile);
    }
    for profile_path in profile_directories(root, errors)? {
        let history_path = profile_path.join("History");
        let (history_exists, history_readable, access_issue) = history_access_state(&history_path);
        if !history_exists && access_issue.is_none() {
            continue;
        }

        let raw_profile_id =
            profile_path.file_name().expect("directory entry").to_string_lossy().into_owned();
        let favicons_path = profile_path.join("Favicons");
        let favicons_exists = favicons_path.try_exists().unwrap_or(true);
        let (history_bytes, favicons_bytes, supporting_bytes) = profile_storage_bytes(
            &history_path,
            favicons_exists.then_some(favicons_path.as_path()),
        );
        profiles.push(BrowserProfile {
            profile_id: format!("{}:{}", definition.key, raw_profile_id),
            profile_name: raw_profile_id.clone(),
            browser_family: definition.family.to_string(),
            browser_name: definition.name.to_string(),
            user_name: None,
            profile_path: profile_path.display().to_string(),
            history_path: Some(history_path.display().to_string()),
            favicons_path: favicons_exists.then(|| favicons_path.display().to_string()),
            history_exists,
            history_readable,
            access_issue,
            browser_version: browser_version.map(ToString::to_string),
            history_file_name: "History".to_string(),
            history_bytes,
            favicons_bytes,
            supporting_bytes,
            retention_boundary: retention_boundary_for_browser(definition.family),
        });
    }
    Ok(profiles)
}

/// Treats a browser root that directly contains `History` as one synthetic profile.
pub(super) fn direct_root_chromium_profile(
    definition: ChromiumBrowserDefinition,
    root: &Path,
    browser_version: Option<&str>,
) -> Option<BrowserProfile> {
    let history_path = root.join("History");
    let (history_exists, history_readable, access_issue) = history_access_state(&history_path);
    if !history_exists {
        return None;
    }

    let profile_name = if definition.key.starts_with("opera") { "Default" } else { "Root" };
    let profile_suffix = if definition.key.starts_with("opera") { "default" } else { "root" };
    let favicons_path = root.join("Favicons");
    let favicons_exists = favicons_path.try_exists().unwrap_or(true);
    let (history_bytes, favicons_bytes, supporting_bytes) =
        profile_storage_bytes(&history_path, favicons_exists.then_some(favicons_path.as_path()));

    Some(BrowserProfile {
        profile_id: format!("{}:{profile_suffix}", definition.key),
        profile_name: profile_name.to_string(),
        browser_family: definition.family.to_string(),
        browser_name: definition.name.to_string(),
        user_name: None,
        profile_path: root.display().to_string(),
        history_path: Some(history_path.display().to_string()),
        favicons_path: favicons_exists.then(|| favicons_path.display().to_string()),
        history_exists,
        history_readable,
        access_issue,
        browser_version: browser_version.map(ToString::to_string),
        history_file_name: "History".to_string(),
        history_bytes,
        favicons_bytes,
        supporting_bytes,
        retention_boundary: retention_boundary_for_browser(definition.family),
    })
}

/// Discovers Firefox-family profiles for one browser definition.
fn discover_firefox_profiles(
    definition: FirefoxBrowserDefinition,
    root: &Path,
    errors: &mut Vec<io::Error>,
) -> Result<Vec<BrowserProfile>> {
    let mut profiles = Vec::new();
    let mut paths = firefox_registrations(firefox_ini_root(root), errors);
    match profile_directories(root, errors) {
        Ok(dirs) => {
            for path in dirs {
                paths.entry(path).or_default();
            }
        }
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => errors.push(error),
    }
    for (profile_path, name) in paths {
        let history_path = profile_path.join("places.sqlite");
        let (history_exists, history_readable, access_issue) = history_access_state(&history_path);
        if !history_exists && access_issue.is_none() {
            continue;
        }

        let raw_profile_id =
            profile_path.file_name().expect("directory entry").to_string_lossy().into_owned();
        let (history_bytes, favicons_bytes, supporting_bytes) =
            profile_storage_bytes(&history_path, None);
        profiles.push(BrowserProfile {
            profile_id: format!("{}:{raw_profile_id}", definition.key),
            profile_name: name.unwrap_or(raw_profile_id),
            browser_family: "firefox".to_string(),
            browser_name: definition.name.to_string(),
            user_name: None,
            profile_path: profile_path.display().to_string(),
            history_path: Some(history_path.display().to_string()),
            favicons_path: None,
            history_exists,
            history_readable,
            access_issue,
            browser_version: None,
            history_file_name: "places.sqlite".to_string(),
            history_bytes,
            favicons_bytes,
            supporting_bytes,
            retention_boundary: retention_boundary_for_browser("firefox"),
        });
    }
    Ok(profiles)
}

fn firefox_ini_root(profiles: &Path) -> &Path {
    if profiles.ends_with("Profiles") { profiles.parent().unwrap_or(profiles) } else { profiles }
}

/// Relative registrations are relative to this INI, which can sit above the Profiles directory.
fn firefox_registrations(
    root: &Path,
    errors: &mut Vec<io::Error>,
) -> BTreeMap<PathBuf, Option<String>> {
    let mut paths = BTreeMap::new();
    let content = match fs::read_to_string(root.join("profiles.ini")) {
        Ok(text) => text,
        Err(error) => {
            if error.kind() != ErrorKind::NotFound {
                errors.push(error);
            }
            return paths;
        }
    };
    let mut section = false;
    let (mut path, mut name, mut relative) = (None, None, true);
    for line in content.lines().chain(std::iter::once("[]")) {
        let line = line.trim();
        if line.starts_with('[') {
            if section && let Some(registered) = path.take() {
                let dir = Path::new(registered);
                if relative && dir.is_relative() {
                    paths.insert(root.join(dir), name.map(str::to_owned));
                } else if !relative && dir.is_absolute() && dir.starts_with(root) {
                    paths.insert(dir.to_owned(), name.map(str::to_owned));
                }
            }
            section = line.starts_with("[Profile");
            (path, name, relative) = (None, None, true);
        } else if let Some(value) = line.strip_prefix("Path=") {
            path = Some(value);
        } else if let Some(value) = line.strip_prefix("Name=") {
            name = Some(value);
        } else if let Some(value) = line.strip_prefix("IsRelative=") {
            relative = value == "1";
        }
    }
    paths
}

fn discover_safari_profiles(
    found: &mut DiscoveredProfiles,
    default: Option<PathBuf>,
    container: Option<PathBuf>,
) {
    let mut names = container.as_deref().and_then(safari_profile_names).unwrap_or_default();
    let mut add =
        |dir: PathBuf, key: &str, fallback: &str, names: &mut BTreeMap<String, String>| {
            let profile =
                safari_profile(&dir, key, names.remove(key).unwrap_or_else(|| fallback.to_owned()));
            if let Some(code) = profile_issue(&profile) {
                found.issues.push(BrowserDiscoveryIssue {
                    browser_key: "safari".into(),
                    root_tag: "native".into(),
                    root_path: dir,
                    profile_id: Some(profile.profile_id.clone()),
                    code: code.into(),
                });
            }
            if key == "DefaultProfile" || profile.history_path.is_some() {
                found.profiles.push(profile);
            }
        };
    if let Some(dir) = default {
        add(dir, "DefaultProfile", "Default", &mut names);
    }
    if let Some(container) = container {
        let root = container.join("Profiles");
        let mut errors = Vec::new();
        match profile_directories(&root, &mut errors) {
            Ok(dirs) => {
                for dir in dirs {
                    let key =
                        dir.file_name().expect("profile directory").to_string_lossy().into_owned();
                    if key != "DefaultProfile" {
                        add(dir, &key, &key, &mut names);
                    }
                }
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => errors.push(error),
        }
        for error in errors {
            found.issues.push(BrowserDiscoveryIssue {
                browser_key: "safari".into(),
                root_tag: "profiles".into(),
                root_path: root.clone(),
                profile_id: None,
                code: issue_code(error.kind() == ErrorKind::PermissionDenied).into(),
            });
        }
    }
}

fn safari_profile_names(container: &Path) -> Option<BTreeMap<String, String>> {
    let db = rusqlite::Connection::open_with_flags(
        container.join("SafariTabs.db"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .ok()?;
    let mut stmt = db
        .prepare(
            "SELECT external_uuid, title FROM bookmarks
         WHERE parent=0 AND type=1 AND subtype=2
           AND title IS NOT NULL AND title!='' AND external_uuid IS NOT NULL",
        )
        .ok()?;
    stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .ok()?
        .collect::<rusqlite::Result<_>>()
        .ok()
}

fn safari_profile(safari_root: &Path, key: &str, name: String) -> BrowserProfile {
    let history_path = safari_root.join("History.db");
    let (history_exists, history_readable, access_issue) = history_access_state(&history_path);
    let (history_bytes, favicons_bytes, supporting_bytes) =
        profile_storage_bytes(&history_path, None);
    BrowserProfile {
        profile_id: if key == "DefaultProfile" {
            "safari:default".into()
        } else {
            format!("safari:{key}")
        },
        profile_name: name,
        browser_family: "safari".to_string(),
        browser_name: "Safari".to_string(),
        user_name: None,
        profile_path: safari_root.display().to_string(),
        history_path: (history_exists || access_issue.is_some())
            .then(|| history_path.display().to_string()),
        favicons_path: None,
        history_exists,
        history_readable,
        access_issue,
        browser_version: None,
        history_file_name: "History.db".to_string(),
        history_bytes,
        favicons_bytes,
        supporting_bytes,
        retention_boundary: retention_boundary_for_browser("safari"),
    }
}

/// An unreadable entry leaves a root issue and the other entries are still visited.
fn profile_directories(root: &Path, errors: &mut Vec<io::Error>) -> io::Result<Vec<PathBuf>> {
    let mut directories = Vec::new();
    for entry in fs::read_dir(root)? {
        match entry.and_then(|entry| Ok((entry.file_type()?, entry.path()))) {
            Ok((kind, path)) if kind.is_dir() => directories.push(path),
            Ok((kind, path)) if kind.is_symlink() => match fs::metadata(&path) {
                Ok(meta) if meta.is_dir() => directories.push(path),
                Err(error) if error.kind() != ErrorKind::NotFound => errors.push(error),
                _ => {}
            },
            Ok(_) => {}
            Err(error) => errors.push(error),
        }
    }
    Ok(directories)
}

/// Metadata denial keeps the expected history path available for permission guidance.
fn history_access_state(path: &Path) -> (bool, bool, Option<String>) {
    let failure = |exists, error: io::Error| {
        if error.kind() == ErrorKind::NotFound {
            return (false, false, None);
        }
        let denied = error.kind() == ErrorKind::PermissionDenied;
        let code = if denied && !crate::browser_access::full_disk_access_applies() {
            "source-permission-denied"
        } else {
            crate::browser_access::classify_history_access_core(
                denied,
                crate::browser_access::full_disk_access_applies(),
            )
        };
        (exists, false, Some(code.into()))
    };
    match fs::metadata(path) {
        Err(error) => failure(false, error),
        Ok(metadata) if !metadata.is_file() => {
            (true, false, Some("history-file-not-readable".into()))
        }
        Ok(_) => match fs::File::open(path) {
            Ok(_) => (true, true, None),
            Err(error) => failure(true, error),
        },
    }
}
