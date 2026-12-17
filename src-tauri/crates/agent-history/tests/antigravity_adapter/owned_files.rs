//! Responsibilities: prove capture respects owner directory and symlink boundaries.
//! Not responsible for: running a native agent or reading personal conversations.

use super::*;
use agent_history::adapters::adapter;

#[test]
fn captures_installed_and_log_named_files_inside_owned_directories() {
    let tmp = tempdir().unwrap();
    let root = SourceRoot { harness: Harness::Antigravity, root: tmp.path().join("tool") };
    let files = [
        ".venv/manifest",
        "node_modules/diagram.svg",
        "__pycache__/entry",
        ".system_generated/tasks/agent.log",
        ".DS_Store",
    ];
    for entry in files {
        write(&root.root, &format!("brain/{MAIN}/{entry}"), b"owned");
    }
    write(&root.root, &format!("browser_recordings/{MAIN}/node_modules/frame.jpg"), b"frame");
    write(&root.root, &format!("brain/{MAIN}/.git/config"), b"skip");
    write(&root.root, "logs/runtime.log", b"skip");
    let a = Archive::create_unencrypted(&tmp.path().join("archive")).unwrap();
    a.backup(&[root], &Default::default()).unwrap();
    let stored = a.list_sources(&SourceQuery::default()).unwrap().items;
    for file in files {
        assert!(
            stored.iter().any(|f| f.relative_path == format!("brain/{MAIN}/{file}")),
            "missing {file}"
        );
    }
    assert!(stored.iter().any(|f| f.relative_path.ends_with("node_modules/frame.jpg")));
    assert!(
        !stored
            .iter()
            .any(|f| f.relative_path.contains(".git/") || f.relative_path == "logs/runtime.log")
    );
}

#[cfg(unix)]
#[test]
fn reports_symlinks_at_each_owned_directory_boundary() {
    use std::os::unix::fs::symlink;
    let tmp = tempdir().unwrap();
    let root = SourceRoot { harness: Harness::Antigravity, root: tmp.path().join("tool") };
    let target = tmp.path().join("outside");
    fs::create_dir(&target).unwrap();
    write(&target, "outside.txt", b"outside");
    for rel in
        ["conversations".into(), format!("brain/{MAIN}"), format!("browser_recordings/{CHILD}")]
    {
        let p = root.root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        symlink(&target, p).unwrap();
    }
    let mut issues = vec![];
    adapter(root.harness)
        .discover(&root, &mut |_| panic!("followed a symlink"), &mut issues)
        .unwrap();
    assert_eq!(issues.iter().filter(|d| d.code == "symlink_skipped").count(), 3);
}
