//! Responsibilities: find the installed app beside a client and launch it invisibly.
//! Not responsible for: waiting for readiness or executing shell command strings.
//! Failure modes: sidecar launches itself recursively; spaces split paths; child keeps
//! MCP stdout open; macOS opens a visible window. Tests: below and owner_process.rs.
#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;
    #[test]
    fn launch_services_keeps_the_client_data_root_and_sandbox() {
        let spec = launch_spec(
            Path::new("/Applications/PathKeep.app/Contents/MacOS/pathkeep-worker"),
            &Default::default(),
        )
        .unwrap();
        let command = launch_command(
            &spec,
            Path::new("/tmp/archive with spaces"),
            [("PATHKEEP_PLATFORM_TEST_SANDBOX_DIR".into(), "/tmp/sandbox".into())],
        );
        let args = command.get_args().collect::<Vec<_>>();
        assert!(args.contains(&std::ffi::OsStr::new("CHB_PROJECT_ROOT=/tmp/archive with spaces")));
        assert!(
            args.contains(&std::ffi::OsStr::new("PATHKEEP_PLATFORM_TEST_SANDBOX_DIR=/tmp/sandbox"))
        );
        assert_eq!(args.last(), Some(&std::ffi::OsStr::new("--background")));
    }
}
use crate::{ErrorCode, RpcError};
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

#[derive(Debug)]
struct LaunchSpec {
    program: PathBuf,
    args: Vec<OsString>,
}
fn launch_spec(
    executable: &Path,
    environment: &vault_build::AppImageEnv,
) -> Result<LaunchSpec, RpcError> {
    if let Some(package) = environment.package_for(executable) {
        return Ok(LaunchSpec { program: package.to_owned(), args: vec!["--background".into()] });
    }
    #[cfg(target_os = "macos")]
    if let Some(bundle) = executable.ancestors().find(|p| p.extension().is_some_and(|e| e == "app"))
    {
        return Ok(LaunchSpec {
            program: "/usr/bin/open".into(),
            args: vec![
                "-n".into(),
                "-g".into(),
                "-a".into(),
                bundle.as_os_str().into(),
                "--args".into(),
                "--background".into(),
            ],
        });
    }
    let stem = executable.file_stem().and_then(|v| v.to_str()).unwrap_or_default();
    let program = if stem.starts_with("pathkeep-worker") {
        let directory = executable.parent().ok_or_else(|| {
            RpcError::new(ErrorCode::Unavailable, "worker executable has no parent directory")
        })?;
        ["pathkeep-desktop", "PathKeep", "pathkeep"].iter().map(|name| {
            let mut path = directory.join(name);
            if cfg!(windows) { path.set_extension("exe"); }
            path
        }).find(|p| p.is_file()).ok_or_else(|| RpcError::new(ErrorCode::Unavailable, "PathKeep app was not found beside pathkeep-worker; install the app and its sidecar together"))?
    } else {
        executable.to_owned()
    };
    Ok(LaunchSpec { program, args: vec!["--background".into()] })
}

fn launch_command(
    spec: &LaunchSpec,
    root: &Path,
    overrides: impl IntoIterator<Item = (OsString, OsString)>,
) -> Command {
    let mut command = Command::new(&spec.program);
    command.env("CHB_PROJECT_ROOT", root);
    #[cfg(target_os = "macos")]
    if spec.program == Path::new("/usr/bin/open") {
        let (launcher_args, app_args) = spec.args.split_at(spec.args.len() - 2);
        command.args(launcher_args);
        let variables =
            std::iter::once((OsString::from("CHB_PROJECT_ROOT"), root.as_os_str().to_owned()))
                .chain(overrides);
        for (mut name, value) in variables {
            name.push("=");
            name.push(value);
            command.arg("--env").arg(name);
        }
        command
            .arg("--stderr")
            .arg(vault_layout::path(root, vault_layout::ArtifactId::OwnerStartupLog));
        command.arg("--stdout").arg("/dev/null");
        command.args(app_args);
        return command;
    }
    command.args(&spec.args).envs(overrides);
    command
}

fn launch_overrides(mut get: impl FnMut(&str) -> Option<OsString>) -> Vec<(OsString, OsString)> {
    [
        "CHB_CHROME_USER_DATA_DIR",
        "CHB_FIREFOX_PROFILES_DIR",
        "CHB_SAFARI_ROOT",
        "CHB_AGENT_TOOLS_HOME",
        #[cfg(debug_assertions)]
        "PATHKEEP_TEST_AGENT_PREVIEW_ENTRY_DELAY_US",
        #[cfg(debug_assertions)]
        "PATHKEEP_TEST_AGENT_CAPTURE_FILE_DELAY_US",
        "PATHKEEP_TEST_AGENT_INDEX_DELAY_US",
        #[cfg(debug_assertions)]
        "PATHKEEP_TEST_AGENT_EXPORT_DELAY_US",
        "CHB_TEST_KEYRING_DIR",
        "PATHKEEP_PLATFORM_TEST_KEYRING_DIR",
        "PATHKEEP_PLATFORM_TEST_KEYRING_SERVICE",
        "PATHKEEP_PLATFORM_TEST_SCHEDULE_LABEL",
        "PATHKEEP_PLATFORM_TEST_LAUNCH_AGENTS_DIR",
        "CHB_TEST_LAUNCH_AGENTS_DIR",
        "PATHKEEP_PLATFORM_TEST_WINDOWS_USER_ID",
        "PATHKEEP_PLATFORM_TEST_SANDBOX_DIR",
        "PATHKEEP_TEST_BLOCK_NETWORK",
        "PATHKEEP_TEST_SAVE_DIR",
        // Debug builds only read it: owner tests shorten the background idle exit.
        "PATHKEEP_DEBUG_IDLE_EXIT_SECS",
    ]
    .into_iter()
    .filter_map(|name| get(name).map(|value| (name.into(), value)))
    .collect()
}

/// Spawns the app with detached standard streams; readiness is checked by Client.
pub fn launch_background(root: &Path) -> Result<(), RpcError> {
    let spec = launch_spec(&std::env::current_exe()?, &vault_build::AppImageEnv::current())?;
    // Launch Services does not inherit the client's environment. Carry only the
    // established fixture/platform overrides, as well as the explicit data root.
    let overrides = launch_overrides(|name| std::env::var_os(name));
    let mut command = launch_command(&spec, root, overrides);
    let logs = vault_layout::path(root, vault_layout::ArtifactId::Logs);
    std::fs::create_dir_all(&logs)?;
    let log = vault_layout::path(root, vault_layout::ArtifactId::OwnerStartupLog);
    // Bounded before each start; a log that cannot be trimmed is no reason not to start.
    let _ = crate::logs::cap_log(&log);
    let mut stderr = std::fs::OpenOptions::new().create(true).append(true).open(&log)?;
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(stderr.try_clone()?);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x00000008 | 0x00000200); // DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP
    }
    let mut child = command.spawn().map_err(|e| {
        RpcError::new(
            ErrorCode::Unavailable,
            format!("could not start PathKeep at {}: {e}", spec.program.display()),
        )
    })?;
    use std::io::Write;
    writeln!(stderr, "PathKeep background child pid={}", child.id())?;
    // Reap direct children without blocking the CLI on the app's lifetime.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[cfg(test)]
mod root_handoff_tests {
    use super::*;
    #[cfg(target_os = "linux")]
    #[test]
    fn appimage_owner_outlives_the_worker_mount() {
        let dir = tempfile::tempdir().unwrap();
        let mount = dir.path().join(".mount_PathKeep");
        std::fs::create_dir(&mount).unwrap();
        let worker = mount.join("pathkeep-worker");
        let desktop = mount.join("pathkeep-desktop");
        let image = dir.path().join("PathKeep Desktop.AppImage");
        for path in [&worker, &desktop, &image] {
            std::fs::write(path, []).unwrap();
        }
        for (appdir, expected) in [(None, &desktop), (Some(mount.as_path()), &image)] {
            let environment = vault_build::AppImageEnv {
                appdir: appdir.map(Into::into),
                appimage: Some(image.clone()),
            };
            let spec = launch_spec(&worker, &environment).unwrap();
            assert_eq!(&spec.program, expected);
            assert_eq!(spec.args, [OsString::from("--background")]);
        }
    }

    #[test]
    fn launch_services_carries_fixture_namespaces_as_well_as_the_root() {
        let overrides = launch_overrides(|_| Some("synthetic".into()));
        for required in [
            "CHB_AGENT_TOOLS_HOME",
            #[cfg(debug_assertions)]
            "PATHKEEP_TEST_AGENT_PREVIEW_ENTRY_DELAY_US",
            #[cfg(debug_assertions)]
            "PATHKEEP_TEST_AGENT_CAPTURE_FILE_DELAY_US",
            "PATHKEEP_TEST_AGENT_INDEX_DELAY_US",
            #[cfg(debug_assertions)]
            "PATHKEEP_TEST_AGENT_EXPORT_DELAY_US",
            "PATHKEEP_PLATFORM_TEST_KEYRING_SERVICE",
            "PATHKEEP_PLATFORM_TEST_SCHEDULE_LABEL",
            "PATHKEEP_PLATFORM_TEST_LAUNCH_AGENTS_DIR",
        ] {
            assert!(overrides.iter().any(|(name, value)| name == required && value == "synthetic"));
        }
        assert!(!overrides.iter().any(|(name, _)| name == "PATHKEEP_DISTRIBUTION"));
    }

    #[test]
    fn direct_launch_forwards_the_chosen_root_without_re_resolving_defaults() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("synthetic root with spaces");
        let spec =
            LaunchSpec { program: "fixture-desktop".into(), args: vec!["--background".into()] };
        let command = launch_command(&spec, &root, []);
        assert!(
            command
                .get_envs()
                .any(|(key, value)| key == "CHB_PROJECT_ROOT" && value == Some(root.as_os_str()))
        );
        assert_eq!(command.get_args().collect::<Vec<_>>(), [std::ffi::OsStr::new("--background")]);
    }
}
