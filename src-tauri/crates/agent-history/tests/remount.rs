//! Exercise saved approval and incremental reads across real macOS mounts.
//! Only disposable images hold tool files. The archive stays on the host.
#![cfg(target_os = "macos")]

#[allow(dead_code)]
mod support;

use agent_history::{
    Archive, Harness, SourceRoot,
    capture::{BackupOptions, directory_handle, directory_identity},
};
use std::{
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
    time::Duration,
};

fn image(base: &Path, name: &str) -> PathBuf {
    let path = base.join(format!("{name}.sparseimage"));
    let result = Command::new("hdiutil")
        .args(["create", "-type", "SPARSE", "-size", "128m", "-fs", "APFS", "-volname", name])
        .arg(&path)
        .output()
        .unwrap();
    assert!(result.status.success(), "creating {name}: {result:?}");
    path
}

struct Mount(PathBuf);

impl Mount {
    fn attach(image: &Path, at: &Path) -> Self {
        fs::create_dir_all(at).unwrap();
        let result = Command::new("hdiutil")
            .arg("attach")
            .arg(image)
            .args(["-nobrowse", "-mountpoint"])
            .arg(at)
            .output()
            .unwrap();
        assert!(result.status.success(), "mounting {image:?}: {result:?}");
        Self(at.to_owned())
    }
}

impl Drop for Mount {
    fn drop(&mut self) {
        let detach = |flags: &[&str]| {
            Command::new("hdiutil").arg("detach").arg(&self.0).args(flags).output()
        };
        if !detach(&[]).is_ok_and(|r| r.status.success()) {
            let result = detach(&["-force"]);
            if !result.is_ok_and(|r| r.status.success()) && !std::thread::panicking() {
                panic!("could not detach {:?}", self.0);
            }
        }
    }
}

#[test]
fn remount_keeps_approval_and_skips_old_bytes_but_another_folder_is_refused() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let archive = Arc::new(Archive::create_unencrypted(&base.join("archive")).unwrap());
    let original = image(&base, "original");
    let other = image(&base, "other");
    let at = base.join("mounted");
    let mounted = Mount::attach(&original, &at);
    let source = SourceRoot { harness: Harness::Pi, root: at.join("tool") };
    let old = support::fixtures::pi(&source.root, "/synthetic", "old", &"original ".repeat(8192));
    let old_size = fs::metadata(old).unwrap().len();
    let before = fs::metadata(&source.root).unwrap();
    let approved = directory_identity(&directory_handle(&source.root).unwrap()).unwrap();
    let backup = || {
        let lease = archive
            .reserve_backup(BackupOptions {
                approved_directories: Some([(source.root.clone(), approved.clone())].into()),
                read_git: false,
                ..Default::default()
            })
            .unwrap();
        let report = lease
            .execute(archive.start_backup_run().unwrap(), std::slice::from_ref(&source), vec![])
            .unwrap();
        (report, lease.source_bytes_read())
    };
    // The first read must be old enough to establish reusable file facts.
    std::thread::sleep(Duration::from_millis(2100));
    assert_eq!(backup().0.captured, 1);
    drop(mounted);

    let _first = Mount::attach(&image(&base, "first"), &base.join("one"));
    let _second = Mount::attach(&image(&base, "second"), &base.join("two"));
    let remounted = Mount::attach(&original, &at);
    let after = fs::metadata(&source.root).unwrap();
    assert_ne!(
        before.dev(),
        after.dev(),
        "macOS reused the device number; no renumbering exercised"
    );
    let new = support::fixtures::pi(&source.root, "/synthetic", "new", "after remount");
    let (saved, read) = backup();
    assert_eq!(saved.status, "complete", "{:?}", saved.issues);
    assert_eq!((saved.captured, saved.unchanged), (1, 1));
    assert!(read >= fs::metadata(new).unwrap().len() && read < old_size, "read {read} bytes");
    drop(remounted);

    let _replacement = Mount::attach(&other, &at);
    support::fixtures::pi(&source.root, "/synthetic", "other", "unapproved");
    let different = fs::metadata(&source.root).unwrap();
    assert_ne!(
        (after.ino(), after.created().unwrap()),
        (different.ino(), different.created().unwrap())
    );
    let (refused, read) = backup();
    assert!(refused.issues.iter().any(|issue| issue.code == "root_changed"));
    assert_eq!(read, 0);
}
