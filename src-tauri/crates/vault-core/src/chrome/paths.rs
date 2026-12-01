//! Host-independent root inputs for discovery. Platform code supplies installation paths.
//! Staging and archive identity are handled after the roots are resolved.
use super::*;

pub struct ProfileRoot {
    pub path: PathBuf,
    pub tag: &'static str,
}

#[derive(Default)]
pub struct BrowserRoots {
    pub installations: BTreeMap<&'static str, Vec<ProfileRoot>>,
    pub safari_default: Option<PathBuf>,
    pub safari_container: Option<PathBuf>,
}

impl BrowserRoots {
    pub fn add(&mut self, browser: &'static str, tag: &'static str, path: PathBuf) {
        self.installations.entry(browser).or_default().push(ProfileRoot { path, tag });
    }

    /// An override describes an isolated environment. Chromium overrides stand for Chrome,
    /// Firefox overrides stand for Firefox and Safari overrides expose only their supplied root.
    pub fn with_overrides(mut self) -> Self {
        let chrome = std::env::var_os(CHROME_USER_DATA_OVERRIDE_ENV);
        let firefox = std::env::var_os(FIREFOX_PROFILES_OVERRIDE_ENV);
        let safari = std::env::var_os(SAFARI_ROOT_OVERRIDE_ENV);
        if chrome.is_some() || firefox.is_some() || safari.is_some() {
            self.installations.retain(|key, _| *key == "chrome" && chrome.is_none());
            for (key, root) in [("chrome", chrome), ("firefox", firefox)] {
                if let Some(root) = root {
                    self.add(key, "native", root.into());
                }
            }
            self.safari_default = safari.map(PathBuf::from);
            self.safari_container = None;
        }
        self
    }
}
