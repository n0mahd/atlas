//! The gateway's use log: which machine called which tool on which server, when, and
//! whether it was let through. Never arguments, results or keys. Kept in
//! `<state>/gateway-log.jsonl` (0600), at most [`KEEP`] entries.

use std::collections::VecDeque;
use std::io::Write as _;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

/// Entries kept; the file is cut back to this many once it holds twice as many.
pub const KEEP: usize = 500;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// Unix seconds.
    pub at: u64,
    pub machine: String,
    pub server: String,
    /// The tool called, or what was asked for when there is no tool (`tools/list`).
    pub tool: String,
    pub allowed: bool,
    /// Why it was refused, in a few words; empty when allowed.
    pub reason: String,
}

#[derive(Debug)]
pub struct UseLog {
    path: PathBuf,
    inner: Mutex<(VecDeque<Entry>, usize)>,
}

/// Text from a request, made safe to store: no control characters, bounded length.
#[must_use]
pub fn clean(text: &str, max: usize) -> String {
    text.chars()
        .filter(|c| {
            !c.is_control()
                && !matches!(c, '\u{061C}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}')
        })
        .take(max)
        .collect()
}

impl UseLog {
    #[must_use]
    pub fn open(state_dir: &Path) -> Self {
        let path = state_dir.join("gateway-log.jsonl");
        let lines: Vec<Entry> = std::fs::read_to_string(&path)
            .unwrap_or_default()
            .lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect();
        let on_disk = lines.len();
        let skip = lines.len().saturating_sub(KEEP);
        Self {
            path,
            inner: Mutex::new((lines.into_iter().skip(skip).collect(), on_disk)),
        }
    }

    /// Records one use.
    pub fn record(&self, entry: Entry) {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let (entries, on_disk) = &mut *guard;
        let result = if *on_disk + 1 >= 2 * KEEP {
            entries.push_back(entry);
            while entries.len() > KEEP {
                entries.pop_front();
            }
            self.rewrite(entries).map(|()| *on_disk = entries.len())
        } else {
            let written = self.append(&entry).map(|()| *on_disk += 1);
            entries.push_back(entry);
            while entries.len() > KEEP {
                entries.pop_front();
            }
            written
        };
        if let Err(e) = result {
            tracing::warn!("couldn't write the gateway log: {e}");
        }
    }

    fn open_file(&self, append: bool) -> std::io::Result<std::fs::File> {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::OpenOptions::new()
            .create(true)
            .append(append)
            .write(true)
            .truncate(!append)
            .mode(0o600)
            .open(if append {
                self.path.clone()
            } else {
                self.path.with_extension("jsonl.tmp")
            })
    }

    fn append(&self, entry: &Entry) -> std::io::Result<()> {
        let mut line = serde_json::to_vec(entry).map_err(std::io::Error::other)?;
        line.push(b'\n');
        self.open_file(true)?.write_all(&line)
    }

    fn rewrite(&self, entries: &VecDeque<Entry>) -> std::io::Result<()> {
        let mut out = Vec::new();
        for e in entries {
            out.extend(serde_json::to_vec(e).map_err(std::io::Error::other)?);
            out.push(b'\n');
        }
        let mut f = self.open_file(false)?;
        f.write_all(&out)?;
        f.sync_all()?;
        std::fs::rename(self.path.with_extension("jsonl.tmp"), &self.path)
    }

    /// The newest `n` entries, newest first.
    #[must_use]
    pub fn recent(&self, n: usize) -> Vec<Entry> {
        let guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.0.iter().rev().take(n).cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(i: usize) -> Entry {
        Entry {
            at: i as u64,
            machine: "laptop".into(),
            server: "search".into(),
            tool: format!("t{i}"),
            allowed: true,
            reason: String::new(),
        }
    }

    #[test]
    fn the_log_is_bounded_and_survives_a_restart() {
        let tmp = tempfile::tempdir().unwrap();
        let log = UseLog::open(tmp.path());
        for i in 0..(3 * KEEP) {
            log.record(entry(i));
        }
        let recent = log.recent(3);
        assert_eq!(recent[0].tool, format!("t{}", 3 * KEEP - 1));
        let lines = std::fs::read_to_string(tmp.path().join("gateway-log.jsonl"))
            .unwrap()
            .lines()
            .count();
        assert!(lines < 2 * KEEP, "{lines} lines on disk");
        let again = UseLog::open(tmp.path());
        assert_eq!(again.recent(KEEP + 10).len(), KEEP);
        assert_eq!(again.recent(1), log.recent(1));
    }

    #[test]
    fn stored_text_is_cleaned() {
        assert_eq!(clean("a\nb\x1b[31mc", 5), "ab[31");
        assert_eq!(clean("ab\u{202E}cd", 10), "abcd");
    }
}
