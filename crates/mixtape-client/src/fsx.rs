//! Small filesystem moves that never leave a half-written file or a missing link.

use std::fs;
use std::io::{self, Write as _};
use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _, symlink};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

static COUNTER: AtomicU32 = AtomicU32::new(0);

/// A fresh hidden name next to `path`, for a temp file, link or folder.
pub fn temp_beside(path: &Path) -> io::Result<PathBuf> {
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("path has no folder"))?;
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::other("path has no name"))?
        .to_string_lossy();
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    Ok(parent.join(format!(".{name}.mixtape-{}-{n}", std::process::id())))
}

/// The name a [`temp_beside`] name was made beside, when `name` is one: what a run that
/// stopped part-way leaves (a temp file, or a folder moved aside before its swap).
#[must_use]
pub fn temp_of(name: &str) -> Option<&str> {
    let (base, tail) = name.strip_prefix('.')?.rsplit_once(".mixtape-")?;
    let (pid, n) = tail.split_once('-')?;
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    (!base.is_empty() && digits(pid) && digits(n)).then_some(base)
}

/// Writes `bytes` to `path` through a temp file in the same folder and a rename.
/// `mode` sets the permissions; None keeps an existing file's mode, or the umask's
/// default for a new file. Never writes through a link: the rename replaces the entry.
pub fn write_atomic(path: &Path, bytes: &[u8], mode: Option<u32>) -> io::Result<()> {
    let keep = fs::symlink_metadata(path)
        .ok()
        .filter(fs::Metadata::is_file)
        .map(|m| m.permissions().mode() & 0o7777);
    let tmp = temp_beside(path)?;
    let result = (|| {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(mode.unwrap_or(0o666))
            .open(&tmp)?;
        file.write_all(bytes)?;
        if let Some(m) = mode.or(keep) {
            file.set_permissions(fs::Permissions::from_mode(m))?;
        }
        file.sync_all()?;
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// A private file (0600) in a private folder (0700), for the client's config and state.
pub fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("path has no folder"))?;
    private_dir(parent)?;
    write_atomic(path, bytes, Some(0o600))
}

/// Makes `dir` if needed and leaves it open to this login only (0700).
pub fn private_dir(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
}

/// Points the link at `path` to `target` in one step: a temp link, then a rename over
/// the old one. The caller has checked that `path` is a link, or a file it means to
/// replace with one.
pub fn replace_link(path: &Path, target: &Path) -> io::Result<()> {
    let tmp = temp_beside(path)?;
    symlink(target, &tmp)?;
    fs::rename(&tmp, path).inspect_err(|_| {
        let _ = fs::remove_file(&tmp);
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temp_names_are_told_apart() {
        let made = temp_beside(Path::new("/h/.claude/skills/alpha")).unwrap();
        let name = made.file_name().unwrap().to_str().unwrap();
        assert_eq!(temp_of(name), Some("alpha"));
        assert_eq!(temp_of(".memory.mixtape-12-0"), Some("memory"));
        for not in [
            "alpha",
            ".alpha",
            ".alpha.mixtape-",
            ".alpha.mixtape-x-1",
            "..mixtape-1-2",
        ] {
            assert_eq!(temp_of(not), None, "{not}");
        }
    }
}

/// What a path something needs must be on this machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Need {
    /// Anything there (an MCP server's `requires`).
    Exists,
    /// A file an interpreter reads (`python3 x.py`).
    File,
    /// A file that runs by itself.
    Runnable,
}

/// Why `path` can't serve here, in words that follow the path ("is not on this machine"),
/// or None when it can. Links are followed. The one check for hooks' wrapped scripts and
/// MCP servers' `requires`.
#[must_use]
pub fn missing_here(path: &Path, need: Need) -> Option<&'static str> {
    let Ok(meta) = fs::metadata(path) else {
        return Some("is not on this machine");
    };
    if need != Need::Exists && !meta.is_file() {
        return Some("is not a file on this machine");
    }
    (need == Need::Runnable && meta.permissions().mode() & 0o111 == 0)
        .then_some("is not runnable on this machine")
}
