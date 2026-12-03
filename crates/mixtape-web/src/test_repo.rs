//! A throwaway git repo for tests that run a change without the router.

use std::path::Path;
use std::process::Command;

/// Runs git in `dir`, ignoring any git environment of the test runner.
pub(crate) fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(dir)
        .args(args)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// A repo on `main` with its own identity, holding `files` in one commit.
pub(crate) fn repo(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    git(p, &["init", "--quiet", "--initial-branch=main"]);
    git(p, &["config", "commit.gpgsign", "false"]);
    git(p, &["config", "user.name", "Test"]);
    git(p, &["config", "user.email", "test@example.invalid"]);
    std::fs::write(p.join("AGENTS.md"), "# Rules\n").unwrap();
    for (rel, text) in files {
        let path = p.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    git(p, &["add", "-A"]);
    git(p, &["commit", "--quiet", "-m", "start"]);
    dir
}
