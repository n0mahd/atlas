//! Carries out a plan. Each step re-checks what it is about to touch, so a folder or
//! file that appeared since planning is never replaced.

use std::fs;
use std::io;
use std::os::unix::fs::symlink;
use std::path::Path;

use crate::fsx;
use crate::plan::{Action, Before, Plan};

/// Whether the file still holds what the plan read.
fn unchanged(path: &Path, before: &Before) -> io::Result<bool> {
    match before {
        Before::Unchecked => Ok(true),
        Before::Missing => match fs::symlink_metadata(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(true),
            Err(e) => Err(e),
            Ok(_) => Ok(false),
        },
        Before::Bytes(bytes) => match fs::symlink_metadata(path) {
            Ok(m) if m.is_file() => Ok(fs::read(path)? == *bytes),
            Ok(_) => Ok(false),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e),
        },
    }
}

/// Writes `bytes` to a new file `to`, with `of`'s permissions; never replaces one.
fn keep_copy(of: &Path, to: &Path, bytes: &[u8]) -> io::Result<()> {
    use std::io::Write as _;
    use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
    if fs::symlink_metadata(to).is_ok() {
        return Ok(());
    }
    let mode = fs::metadata(of).map_or(0o600, |m| m.permissions().mode() & 0o777);
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(to)?;
    file.write_all(bytes)?;
    file.sync_all()
}

fn is_link(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
}

fn step(action: &Action) -> io::Result<()> {
    let changed = || io::Error::other("it changed since the plan was made");
    let moved = || {
        io::Error::other(
            "it changed since the plan was made, so nothing was written; the next run plans again",
        )
    };
    match action {
        Action::CreateDir(dir) => fs::create_dir_all(dir),
        Action::CreateLink { path, target } => symlink(target, path),
        Action::ReplaceLink { path, to, .. } => {
            if !is_link(path) {
                return Err(changed());
            }
            fsx::replace_link(path, to)
        }
        Action::RemoveLink { path, .. } => {
            if !is_link(path) {
                return Err(changed());
            }
            fs::remove_file(path)
        }
        Action::WriteFile {
            path,
            bytes,
            before,
            ..
        } => {
            if !unchanged(path, before)? {
                return Err(moved());
            }
            match fs::symlink_metadata(path) {
                Ok(m) if !m.is_file() => Err(changed()),
                Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
                _ => fsx::write_atomic(path, bytes, None),
            }
        }
        Action::RemoveFile { path, before, .. } => {
            if !fs::symlink_metadata(path).is_ok_and(|m| m.is_file()) {
                return Err(changed());
            }
            if !unchanged(path, before)? {
                return Err(moved());
            }
            fs::remove_file(path)
        }
        Action::KeepCopy { of, to, bytes } => {
            if !unchanged(of, &Before::Bytes(bytes.clone()))? {
                return Err(moved());
            }
            keep_copy(of, to, bytes)
        }
        // Only an empty real folder: `remove_dir` refuses one with anything in it.
        Action::RemoveDir { path, .. } => {
            if !fs::symlink_metadata(path).is_ok_and(|m| m.is_dir()) {
                return Err(changed());
            }
            fs::remove_dir(path)
        }
    }
}

/// Applies every action in order. Returns the actions carried out, and what failed in
/// words.
#[must_use]
pub fn apply<'a>(plan: &'a Plan, home: &Path) -> (Vec<&'a Action>, Vec<String>) {
    let mut done = Vec::new();
    let mut failed = Vec::new();
    for action in &plan.actions {
        match step(action) {
            Ok(()) => done.push(action),
            Err(e) => failed.push(format!("couldn't {}: {e}", action.describe(home))),
        }
    }
    (done, failed)
}
