//! What the last run that changed something on this machine did, kept for Local Mixtape's
//! "Last update". Written only when a run changed something, so an idle run still writes
//! nothing (decision 0042).

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::fsx;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastUpdate {
    /// The update the run applied, or tried to.
    pub number: u64,
    /// Seconds since the Unix epoch.
    pub at: u64,
    /// The `--summary` lines: what was linked for which agents, and what of the person's
    /// was replaced or left alone.
    pub summary: Vec<String>,
    /// Every change the run made, in words.
    pub lines: Vec<String>,
    pub problems: Vec<String>,
}

impl LastUpdate {
    /// None when there is no record yet or it can't be read.
    #[must_use]
    pub fn load(path: &Path) -> Option<Self> {
        let bytes = std::fs::read(path).ok()?;
        serde_json::from_slice(&bytes).ok()
    }

    /// # Errors
    /// The file couldn't be written.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        fsx::write_private(path, &bytes).map_err(|e| format!("can't write {}: {e}", path.display()))
    }
}
