//! Responsibilities: prove bounded git reads reject special files and report unreadable text.
//! Not responsible for: invoking git or replacing source-filesystem operations with mocks.
//! Failure mode: invalid UTF-8 silently loses git facts.
use super::git;

#[test]
fn invalid_git_text_is_reported_as_unreadable() {
    let temp = tempfile::tempdir().unwrap();
    std::fs::create_dir(temp.path().join(".git")).unwrap();
    std::fs::write(temp.path().join(".git/HEAD"), b"ref: refs/heads/main\n").unwrap();
    std::fs::write(temp.path().join(".git/config"), [0xff, 0xfe]).unwrap();
    let (facts, issue) = git::observe(temp.path());
    assert!(facts.is_none());
    assert_eq!(issue.unwrap().code, "git_unreadable");
}

/// A repository is read in the spelling tools record a folder in. On Windows that has no `\\?\`
/// prefix, and every git file read that way looked swapped mid-read, so no repository was seen.
#[test]
fn a_repository_named_as_tools_name_it_is_read() {
    let temp = tempfile::tempdir().unwrap();
    let folder = dunce::canonicalize(temp.path()).unwrap();
    std::fs::create_dir(folder.join(".git")).unwrap();
    std::fs::write(folder.join(".git/HEAD"), b"ref: refs/heads/main\n").unwrap();
    std::fs::write(
        folder.join(".git/config"),
        b"[remote \"origin\"]\n\turl = https://example.invalid/a.git\n",
    )
    .unwrap();
    let (facts, issue) = git::observe(&folder);
    assert_eq!(issue.map(|issue| issue.code), None);
    let facts = facts.unwrap();
    assert_eq!(facts.top_level, folder.to_str().unwrap());
    assert_eq!(facts.branch.as_deref(), Some("main"));
    assert_eq!(facts.remotes, ["https://example.invalid/a.git"]);
}
