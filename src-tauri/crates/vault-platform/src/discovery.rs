//! Locate supported browser installations for snapshot, backup and Doctor.
//! Parsing and profile identity belong to vault-core.
#[cfg(not(target_os = "windows"))]
use anyhow::Context;
use anyhow::Result;
use std::path::Path;
use vault_core::chrome::{BrowserRoots, DiscoveredProfiles, browser_keys};

/// Resolve the current host only when a caller needs a discovery observation.
pub fn discover_browser_profiles(vault: Option<&vault_core::Vault>) -> Result<DiscoveredProfiles> {
    #[cfg(target_os = "windows")]
    let roots = windows_roots(
        std::env::var_os("LOCALAPPDATA").as_deref().map(Path::new),
        std::env::var_os("APPDATA").as_deref().map(Path::new),
    )?;
    #[cfg(not(target_os = "windows"))]
    let home = directories::UserDirs::new().context("resolving home directory")?;
    #[cfg(target_os = "macos")]
    let roots = macos_roots(home.home_dir());
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let roots =
        linux_roots(home.home_dir(), std::env::var_os("XDG_CONFIG_HOME").as_deref().map(Path::new));
    vault_core::discover_profiles(vault, roots.with_overrides())
}

/// Run a manual or due-only backup with the same resolver used for source selection.
pub fn run_backup(
    vault: &vault_core::Vault,
    interval: Option<std::time::Duration>,
) -> Result<vault_core::BackupReport> {
    vault_core::run_backup_with_progress(
        vault,
        interval,
        || discover_browser_profiles(Some(vault)),
        |_| {},
    )
}

#[cfg(any(test, not(any(target_os = "windows", target_os = "macos"))))]
fn linux_roots(home: &Path, xdg_config: Option<&Path>) -> BrowserRoots {
    let mut roots = BrowserRoots::default();
    for key in browser_keys() {
        for relative in relative_paths(key).1 {
            let tag = if relative.starts_with(".var/app/") {
                "flatpak"
            } else if relative.starts_with("snap/") {
                "snap"
            } else {
                "native"
            };
            roots.add(key, tag, home.join(relative));
        }
    }
    let config = xdg_config
        .filter(|dir| dir.is_absolute())
        .map(Path::to_owned)
        .unwrap_or_else(|| home.join(".config"));
    roots.add("firefox", "xdg", config.join("mozilla/firefox"));
    roots
}

#[cfg(any(test, target_os = "macos"))]
fn macos_roots(home: &Path) -> BrowserRoots {
    let mut roots = BrowserRoots {
        safari_default: Some(home.join("Library/Safari")),
        safari_container: Some(
            home.join("Library/Containers/com.apple.Safari/Data/Library/Safari"),
        ),
        ..Default::default()
    };
    for key in browser_keys() {
        for relative in relative_paths(key).0 {
            roots.add(key, "native", home.join(relative));
        }
    }
    roots
}

#[cfg(any(test, target_os = "windows"))]
fn windows_roots(local: Option<&Path>, roaming: Option<&Path>) -> Result<BrowserRoots> {
    anyhow::ensure!(local.is_some() || roaming.is_some(), "reading LOCALAPPDATA or APPDATA");
    let mut roots = BrowserRoots::default();
    for key in browser_keys() {
        for relative in relative_paths(key).2 {
            for (tag, base) in [("local", local), ("roaming", roaming)] {
                if let Some(base) = base {
                    roots.add(key, tag, base.join(relative));
                }
            }
        }
    }
    if let Some(local) = local {
        let package = local.join("Packages/Mozilla.Firefox_n80bbvh6b1yt2");
        roots.add("firefox", "msix", package.join("LocalCache/Roaming/Mozilla/Firefox/Profiles"));
    }
    Ok(roots)
}

type RelativePaths = (Vec<&'static str>, Vec<&'static str>, Vec<&'static str>);

fn relative_paths(browser_key: &str) -> RelativePaths {
    match browser_key {
        "chrome" => (
            vec!["Library/Application Support/Google/Chrome"],
            vec![".config/google-chrome", ".var/app/com.google.Chrome/config/google-chrome"],
            vec!["Google/Chrome/User Data"],
        ),
        "chromium" => (
            vec!["Library/Application Support/Chromium"],
            vec![
                ".config/chromium",
                ".var/app/org.chromium.Chromium/config/chromium",
                "snap/chromium/common/chromium",
            ],
            vec!["Chromium/User Data"],
        ),
        "edge" => (
            vec!["Library/Application Support/Microsoft Edge"],
            vec![".config/microsoft-edge", ".var/app/com.microsoft.Edge/config/microsoft-edge"],
            vec!["Microsoft/Edge/User Data"],
        ),
        "edge-dev" => (
            vec!["Library/Application Support/Microsoft Edge Dev"],
            vec![".config/microsoft-edge-dev"],
            vec!["Microsoft/Edge Dev/User Data"],
        ),
        "brave" => (
            vec!["Library/Application Support/BraveSoftware/Brave-Browser"],
            vec![
                ".config/BraveSoftware/Brave-Browser",
                ".var/app/com.brave.Browser/config/BraveSoftware/Brave-Browser",
            ],
            vec!["BraveSoftware/Brave-Browser/User Data"],
        ),
        "vivaldi" => (
            vec!["Library/Application Support/Vivaldi"],
            vec![".config/vivaldi"],
            vec!["Vivaldi/User Data"],
        ),
        "arc" => (
            vec!["Library/Application Support/Arc/User Data"],
            vec![".config/Arc/User Data"],
            vec!["Packages/TheBrowserCompany.Arc_ttt1ap7aakyb4/LocalCache/Local/Arc/User Data"],
        ),
        "atlas" => (
            vec!["Library/Application Support/com.openai.atlas/browser-data/host"],
            Vec::new(),
            Vec::new(),
        ),
        "comet" => (vec!["Library/Application Support/Comet"], Vec::new(), Vec::new()),
        "opera" => (
            vec!["Library/Application Support/com.operasoftware.Opera"],
            vec![".config/opera"],
            vec!["Opera Software/Opera Stable"],
        ),
        "opera-gx" => (
            vec!["Library/Application Support/com.operasoftware.OperaGX"],
            vec![".config/opera-gx"],
            vec!["Opera Software/Opera GX Stable"],
        ),
        "firefox" => (
            vec!["Library/Application Support/Firefox/Profiles"],
            vec![
                ".mozilla/firefox",
                ".var/app/org.mozilla.firefox/.mozilla/firefox",
                "snap/firefox/common/.mozilla/firefox",
            ],
            vec!["Mozilla/Firefox/Profiles"],
        ),
        "librewolf" => (
            vec!["Library/Application Support/LibreWolf/Profiles"],
            vec![".librewolf", ".var/app/io.gitlab.librewolf-community/.librewolf"],
            vec!["librewolf/Profiles"],
        ),
        "floorp" => (
            vec!["Library/Application Support/Floorp/Profiles"],
            vec![".floorp"],
            vec!["Floorp/Profiles"],
        ),
        "waterfox" => {
            (vec!["Library/Application Support/Waterfox/Profiles"], vec![".waterfox"], Vec::new())
        }
        _ => (Vec::new(), Vec::new(), Vec::new()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_two_browsers_share_a_default_profile_root() {
        // A shared root would archive one profile under several browser names. Compare paths
        // case-insensitively for macOS and Windows.
        let roots: Vec<_> = browser_keys().map(|key| (key, relative_paths(key))).collect();
        for platform in 0..3 {
            let mut seen = std::collections::BTreeMap::new();
            for (key, per_platform) in &roots {
                let paths = match platform {
                    0 => &per_platform.0,
                    1 => &per_platform.1,
                    _ => &per_platform.2,
                };
                for path in paths {
                    if let Some(other) = seen.insert(path.to_ascii_lowercase(), *key) {
                        panic!("{key} and {other} share the profile root {path}");
                    }
                }
            }
        }
    }

    #[test]
    fn platform_roots_keep_msix_registration_beside_its_profiles_directory() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir
            .path()
            .join("Packages/Mozilla.Firefox_n80bbvh6b1yt2/LocalCache/Roaming/Mozilla/Firefox");
        std::fs::create_dir_all(root.join("Profiles/work")).unwrap();
        std::fs::write(root.join("Profiles/work/places.sqlite"), []).unwrap();
        std::fs::write(
            root.join("profiles.ini"),
            "[Profile0]\nName=Work\nIsRelative=1\nPath=Profiles/work\n",
        )
        .unwrap();
        let found =
            vault_core::discover_profiles(None, windows_roots(Some(dir.path()), None).unwrap())
                .unwrap();
        assert_eq!(found.profiles.len(), 1);
        assert_eq!(found.profiles[0].profile_name, "Work");
        assert_eq!(
            macos_roots(dir.path()).safari_default.unwrap(),
            dir.path().join("Library/Safari")
        );
        assert!(
            linux_roots(dir.path(), Some(Path::new("relative"))).installations["firefox"]
                .iter()
                .any(|r| r.path == dir.path().join(".config/mozilla/firefox"))
        );
    }
}
