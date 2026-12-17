//! Responsibilities: suggest known local source roots without changing process configuration.
//! Not responsible for: scanning projects, reading credentials or inferring cloud history.

use std::{
    env,
    ffi::OsString,
    path::{Path, PathBuf},
};

use crate::model::{Harness, SourceRoot};

/// Uses documented homes and overrides; absent defaults are omitted while explicit
/// overrides remain visible so discovery can report a missing configured source.
pub fn default_sources() -> Vec<SourceRoot> {
    locations(false)
}

/// Includes absent defaults so the picker can explain where presence was checked.
pub fn known_sources() -> Vec<SourceRoot> {
    locations(true)
}

/// An explicit empty override disables discovery on this installation.
pub(crate) enum ToolsHome {
    Isolated(PathBuf),
    Native { home: PathBuf, desktop_base: PathBuf },
}

impl ToolsHome {
    pub(crate) fn resolve() -> Option<Self> {
        match env::var_os("CHB_AGENT_TOOLS_HOME") {
            Some(path) => (!path.is_empty()).then(|| Self::Isolated(path.into())),
            None => directories::BaseDirs::new().map(|base| {
                #[cfg(any(target_os = "macos", target_os = "windows"))]
                let desktop_base = base.data_dir();
                #[cfg(not(any(target_os = "macos", target_os = "windows")))]
                let desktop_base = base.config_dir();
                Self::Native {
                    home: base.home_dir().to_owned(),
                    desktop_base: desktop_base.to_owned(),
                }
            }),
        }
    }
}

fn locations(include_missing: bool) -> Vec<SourceRoot> {
    match ToolsHome::resolve() {
        Some(ToolsHome::Native { home, desktop_base }) => {
            sources_under(&home, &desktop_base, include_missing, |name| {
                environment_path(name, &home)
            })
        }
        Some(ToolsHome::Isolated(home)) => sources_under(&home, &home, include_missing, |_| None),
        None => Vec::new(),
    }
}

/// The CLI and the owner use the same layout. Only the native environment adds
/// alternative or supplemental roots to it.
fn sources_under(
    home: &Path,
    desktop_base: &Path,
    include_missing: bool,
    tool_setting: impl Fn(&str) -> Option<PathBuf>,
) -> Vec<SourceRoot> {
    let mut sources = Vec::new();
    for (harness, folder, variable) in [
        (Harness::ClaudeCode, ".claude", "CLAUDE_CONFIG_DIR"),
        (Harness::Codex, ".codex", "CODEX_HOME"),
        (Harness::Pi, ".pi/agent", "PI_CODING_AGENT_DIR"),
        (Harness::Deepseek, ".dsh", "DSH_HOME"),
    ] {
        let configured = tool_setting(variable);
        let keep_missing = include_missing || configured.is_some();
        let root = configured.unwrap_or_else(|| home.join(folder));
        append(&mut sources, harness, &root, keep_missing);
        match harness {
            Harness::Codex => {
                if let Some(path) = tool_setting("CODEX_SQLITE_HOME") {
                    append(&mut sources, harness, &path, true);
                }
            }
            Harness::Pi => {
                // The agent-root reader already enters sessions. Preserve one
                // source identity if both overrides name that same directory.
                if let Some(path) = tool_setting("PI_CODING_AGENT_SESSION_DIR")
                    && !same_location(&path, &root.join("sessions"))
                {
                    append(&mut sources, harness, &path, true);
                }
            }
            _ => {}
        }
    }
    #[cfg(windows)]
    let devin_base = tool_setting("APPDATA").unwrap_or_else(|| desktop_base.to_owned());
    #[cfg(not(windows))]
    let devin_base = tool_setting("XDG_DATA_HOME").unwrap_or_else(|| home.join(".local/share"));
    append(&mut sources, Harness::Devin, &devin_base.join("devin/cli"), include_missing);
    for name in ["antigravity", "antigravity-cli", "antigravity-ide", "antigravity-backup"] {
        append(
            &mut sources,
            Harness::Antigravity,
            &home.join(".gemini").join(name),
            include_missing,
        );
    }
    let mut app = claude_app_folders(desktop_base, &tool_setting).into_iter();
    if let Some(folder) = app.next() {
        append(&mut sources, Harness::ClaudeCode, &folder, include_missing);
    }
    // A store package's copy is listed only when the app was installed that way.
    for folder in app.filter(|folder| folder.is_dir()) {
        append(&mut sources, Harness::ClaudeCode, &folder, false);
    }
    sources
}

/// One of the folders where Claude keeps conversations by default on this computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ClaudeFolder {
    /// Claude Code's own folder (`~/.claude`, or `CLAUDE_CONFIG_DIR`).
    Home,
    /// The Claude app's folder, or a Windows store package's copy of it.
    App,
}

impl ClaudeFolder {
    /// How the inventory names it to the preview.
    pub(crate) fn wire(self) -> &'static str {
        match self {
            Self::Home => "claude-home",
            Self::App => "claude-app",
        }
    }
}

/// Which of Claude's default folders `path` is. They exist before anything is kept in them:
/// Claude Code makes its folder on first launch (settings synced from another computer make one
/// too) and the app makes its own for its data, and conversations go in only once someone uses
/// Claude Code or Cowork. Until then there is nothing to back up, which is not a layout
/// PathKeep failed to read; a folder someone picked is still expected to hold conversations.
pub(crate) fn claude_default_folder(path: &Path) -> Option<ClaudeFolder> {
    let (home, apps) = match ToolsHome::resolve()? {
        ToolsHome::Native { home, desktop_base } => (
            environment_path("CLAUDE_CONFIG_DIR", &home).unwrap_or_else(|| home.join(".claude")),
            claude_app_folders(&desktop_base, |name| environment_path(name, &home)),
        ),
        ToolsHome::Isolated(home) => (home.join(".claude"), claude_app_folders(&home, |_| None)),
    };
    if apps.iter().any(|folder| same_location(folder, path)) {
        Some(ClaudeFolder::App)
    } else {
        same_location(&home, path).then_some(ClaudeFolder::Home)
    }
}

/// The Claude app's folder, then each Windows store package's copy of it.
fn claude_app_folders(
    desktop_base: &Path,
    tool_setting: impl Fn(&str) -> Option<PathBuf>,
) -> Vec<PathBuf> {
    let desktop = desktop_base.join("Claude");
    #[cfg(any(windows, test))]
    if let Some(local) = tool_setting("LOCALAPPDATA") {
        let packages = local.join("Packages");
        let stores = ["Claude_pzs8sxrjxfjjc", "AnthropicPBC.Claude_fnn82j28hfe8t"]
            .map(|family| packages.join(family).join("LocalCache/Roaming/Claude"));
        return std::iter::once(desktop).chain(stores).collect();
    }
    #[cfg(not(any(windows, test)))]
    let _ = tool_setting;
    vec![desktop]
}

fn environment_path(variable: &str, home: &Path) -> Option<PathBuf> {
    let value = env::var_os(variable)?;
    if value.is_empty() {
        return None;
    }
    // DeepSeek documents a blank override as absent. Other harnesses receive
    // their exact native path value, including significant whitespace.
    if variable == "DSH_HOME" && value.to_str().is_some_and(|value| value.trim().is_empty()) {
        return None;
    }
    Some(expand_home(value, home))
}

fn expand_home(value: OsString, home: &Path) -> PathBuf {
    match value.to_str() {
        Some("~") => home.to_path_buf(),
        Some(value) if value.starts_with("~/") || value.starts_with("~\\") => {
            home.join(&value[2..])
        }
        _ => PathBuf::from(value),
    }
}

fn append(sources: &mut Vec<SourceRoot>, harness: Harness, root: &Path, keep_missing: bool) {
    // Rebuilt from its parts, so a folder written as `.pi/agent` reads as
    // `.pi\agent` on Windows, the way people see it everywhere else.
    let root: PathBuf = root.components().collect();
    if !keep_missing && !root.exists() {
        return;
    }
    if sources.iter().any(|source| source.harness == harness && same_location(&source.root, &root))
    {
        return;
    }
    sources.push(SourceRoot { harness, root });
}

fn same_location(left: &Path, right: &Path) -> bool {
    match (left.canonicalize(), right.canonicalize()) {
        (Ok(left), Ok(right)) => left == right,
        _ => left == right,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Exercise native override precedence without asking the OS for the
    /// account's roaming, XDG or Claude Desktop location on the test host.
    #[test]
    fn native_settings_use_the_supplied_home_and_desktop_base() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().join("home");
        let desktop = temp.path().join("application-data");
        let tool_dirs = temp.path().join("native-settings");
        #[cfg(windows)]
        let packages = tool_dirs.join("LOCALAPPDATA/Packages");
        #[cfg(windows)]
        for family in ["Claude_pzs8sxrjxfjjc", "AnthropicPBC.Claude_fnn82j28hfe8t"] {
            std::fs::create_dir_all(packages.join(family).join("LocalCache/Roaming/Claude"))
                .unwrap();
        }
        let roots = sources_under(&home, &desktop, true, |variable| Some(tool_dirs.join(variable)));
        let expected = [
            (Harness::ClaudeCode, tool_dirs.join("CLAUDE_CONFIG_DIR")),
            (Harness::Codex, tool_dirs.join("CODEX_HOME")),
            (Harness::Codex, tool_dirs.join("CODEX_SQLITE_HOME")),
            (Harness::Pi, tool_dirs.join("PI_CODING_AGENT_DIR")),
            (Harness::Pi, tool_dirs.join("PI_CODING_AGENT_SESSION_DIR")),
            (Harness::Deepseek, tool_dirs.join("DSH_HOME")),
            #[cfg(windows)]
            (Harness::Devin, tool_dirs.join("APPDATA/devin/cli")),
            #[cfg(not(windows))]
            (Harness::Devin, tool_dirs.join("XDG_DATA_HOME/devin/cli")),
            (Harness::Antigravity, home.join(".gemini/antigravity")),
            (Harness::Antigravity, home.join(".gemini/antigravity-cli")),
            (Harness::Antigravity, home.join(".gemini/antigravity-ide")),
            (Harness::Antigravity, home.join(".gemini/antigravity-backup")),
            (Harness::ClaudeCode, desktop.join("Claude")),
            #[cfg(windows)]
            (Harness::ClaudeCode, packages.join("Claude_pzs8sxrjxfjjc/LocalCache/Roaming/Claude")),
            #[cfg(windows)]
            (
                Harness::ClaudeCode,
                packages.join("AnthropicPBC.Claude_fnn82j28hfe8t/LocalCache/Roaming/Claude"),
            ),
        ];
        assert_eq!(roots.into_iter().map(|r| (r.harness, r.root)).collect::<Vec<_>>(), expected);
        let defaults = sources_under(&home, &desktop, true, |_| None);
        assert_eq!(
            defaults.into_iter().map(|r| r.root).collect::<Vec<_>>(),
            [
                home.join(".claude"),
                home.join(".codex"),
                home.join(".pi/agent"),
                home.join(".dsh"),
                #[cfg(windows)]
                desktop.join("devin/cli"),
                #[cfg(not(windows))]
                home.join(".local/share/devin/cli"),
                home.join(".gemini/antigravity"),
                home.join(".gemini/antigravity-cli"),
                home.join(".gemini/antigravity-ide"),
                home.join(".gemini/antigravity-backup"),
                desktop.join("Claude"),
            ]
        );
    }

    #[test]
    fn packaged_claude_bodies_need_their_own_grant() {
        use crate::{
            Archive,
            capture::{BackupOptions, directory_handle, directory_identity, preview},
        };
        use std::fs;
        for pfn in ["AnthropicPBC.Claude_fnn82j28hfe8t", "Claude_pzs8sxrjxfjjc"] {
            let tmp = tempfile::tempdir().unwrap();
            let home = tmp.path().join("home");
            let local = tmp.path().join("Local");
            let roaming = tmp.path().join("Roaming");
            let cli = home.join(".claude");
            let package = local.join("Packages").join(pfn).join("LocalCache/Roaming/Claude");
            let transcript = cli.join("projects/project/cli.jsonl");
            let body = package.join("local-agent-mode-sessions/account/org/local_task/audit.jsonl");
            for (path, record) in [
                (
                    &transcript,
                    serde_json::json!({"type":"user","uuid":"u","sessionId":"cli","message":{"role":"user","content":"cli"}}),
                ),
                (
                    &body,
                    serde_json::json!({"type":"assistant","session_id":"cowork","uuid":"a","message":{"role":"assistant","content":"packaged"},"_audit_timestamp":"2026-11-11T00:00:01Z"}),
                ),
            ] {
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, format!("{record}\n")).unwrap();
            }
            let roots = sources_under(&home, &roaming, false, |key| {
                (key == "LOCALAPPDATA").then(|| local.clone())
            });
            let plan = preview(&roots).unwrap();
            assert_eq!(plan.sources.len(), 2, "{pfn}: {:?}", plan.sources);
            let archive = Archive::create_unencrypted(&tmp.path().join("archive")).unwrap();
            for (selected, expected) in [(&cli, 1), (&package, 2)] {
                let source = roots.iter().find(|r| &r.root == selected).unwrap();
                let path = source.root.canonicalize().unwrap();
                let grant = directory_identity(&directory_handle(&path).unwrap()).unwrap();
                archive
                    .backup(
                        std::slice::from_ref(source),
                        &BackupOptions {
                            approved_directories: Some([(path, grant)].into()),
                            ..Default::default()
                        },
                    )
                    .unwrap();
                let count = archive
                    .store
                    .read(vault_store::Db::AgentHistoryEvidence, |s| {
                        s.query_one(
                            "SELECT count(*) FROM ah_sources WHERE latest_revision_id IS NOT NULL",
                            (),
                            |r| Ok(r.get::<i64>(0)?),
                        )
                    })
                    .unwrap();
                assert_eq!(count, expected);
            }
        }
    }
}
