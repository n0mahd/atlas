//! Proposals waiting to reach the hub (Local Mixtape works offline): one 0600 file each in
//! `~/.local/state/mixtape-client/outbox/`, sent from the page or by the next `mixtaped run`.
//! The hub knows each by the machine's key, so sending one twice makes one proposal.

use std::path::{Path, PathBuf};

use mixtape_core::proposal::{NewProposal, Status};
use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::fsx;
use crate::http::{self, ProposalError};

/// One queued proposal and, when the hub refused it, why.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Queued {
    pub proposal: NewProposal,
    /// Seconds since the Unix epoch.
    pub queued: u64,
    /// The hub refused it for good; it stays here until the person removes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<String>,
}

/// What a flush came to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Flushed {
    pub sent: Vec<Status>,
    pub refused: Vec<(String, String)>,
    /// Why the rest are still waiting (the hub unreachable), once.
    pub later: Option<String>,
}

fn file(dir: &Path, key: &str) -> PathBuf {
    dir.join(format!("{key}.json"))
}

/// A proposal's key must be its file name too: 32 lowercase hex digits.
fn plain_key(key: &str) -> bool {
    key.len() == 32
        && key
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Puts a proposal in the queue.
///
/// # Errors
/// Its key isn't plain, or the file couldn't be written.
pub fn queue(dir: &Path, proposal: NewProposal, now: u64) -> Result<(), String> {
    if !plain_key(&proposal.key) {
        return Err("a proposal's key must be 32 lowercase hex digits".to_owned());
    }
    let q = Queued {
        proposal,
        queued: now,
        refused: None,
    };
    let bytes = serde_json::to_vec(&q).map_err(|e| e.to_string())?;
    fsx::write_private(&file(dir, &q.proposal.key), &bytes)
        .map_err(|e| format!("can't keep the proposal: {e}"))
}

/// Everything queued, oldest first.
#[must_use]
pub fn list(dir: &Path) -> Vec<Queued> {
    let mut out: Vec<Queued> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| {
            e.file_name()
                .to_str()
                .and_then(|n| n.strip_suffix(".json"))
                .is_some_and(plain_key)
        })
        .filter_map(|e| std::fs::read(e.path()).ok())
        .filter_map(|b| serde_json::from_slice(&b).ok())
        .collect();
    out.sort_by_key(|q: &Queued| q.queued);
    out
}

/// Takes a proposal out of the queue.
pub fn remove(dir: &Path, key: &str) {
    if plain_key(key) {
        let _ = std::fs::remove_file(file(dir, key));
    }
}

/// Sends every queued proposal the hub hasn't refused, oldest first; stops at the first
/// that must wait (the hub can't be reached), so the order holds.
#[must_use]
pub fn flush(dir: &Path, config: &Config) -> Flushed {
    let mut out = Flushed::default();
    for mut q in list(dir).into_iter().filter(|q| q.refused.is_none()) {
        match http::send_proposal(&config.hub, &config.token, &q.proposal) {
            Ok(status) => {
                remove(dir, &q.proposal.key);
                out.sent.push(status);
            }
            Err(ProposalError::Refused(why)) => {
                q.refused = Some(why.clone());
                if let Ok(bytes) = serde_json::to_vec(&q) {
                    let _ = fsx::write_private(&file(dir, &q.proposal.key), &bytes);
                }
                out.refused.push((q.proposal.name.clone(), why));
            }
            Err(ProposalError::Later(why)) => {
                out.later = Some(why);
                break;
            }
        }
    }
    out
}
