//! Which agents are set up for this login, by the marker paths Mixtape's own harness table
//! names (`mixtape_harness::layouts`), so the desktop keeps no second list.

use std::path::Path;

use serde::Serialize;

/// One agent found here.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Agent {
    /// The stable id (`claude-code`, `codex`, …).
    pub id: &'static str,
    /// The name shown (`Claude Code`, `Codex`, …).
    pub name: &'static str,
    /// The folder that showed it, relative to the home (`.claude`).
    pub marker: &'static str,
    /// A host that runs other agents (T3 Code, Herdr) rather than an agent.
    pub host: bool,
}

/// Every harness whose marker exists under `home`, agents first, in Mixtape's order.
#[must_use]
pub fn detect(home: &Path) -> Vec<Agent> {
    let mut found: Vec<Agent> = mixtape_harness::layouts()
        .iter()
        .filter(|l| home.join(l.marker).exists())
        .map(|l| Agent {
            id: l.kind.id(),
            name: l.kind.display_name(),
            marker: l.marker,
            host: l.kind.is_host(),
        })
        .collect();
    found.sort_by_key(|a| a.host);
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_agents_by_their_folders() {
        let home = tempfile::tempdir().unwrap();
        assert_eq!(detect(home.path()), Vec::<Agent>::new());
        std::fs::create_dir_all(home.path().join(".claude")).unwrap();
        std::fs::create_dir_all(home.path().join(".codex")).unwrap();
        std::fs::create_dir_all(home.path().join(".config/opencode")).unwrap();
        let ids: Vec<_> = detect(home.path()).iter().map(|a| a.id).collect();
        assert_eq!(ids, ["claude-code", "codex", "open-code"]);
        let names: Vec<_> = detect(home.path()).iter().map(|a| a.name).collect();
        assert_eq!(names, ["Claude Code", "Codex", "OpenCode"]);
    }

    #[test]
    fn a_shared_parent_folder_is_not_enough() {
        let home = tempfile::tempdir().unwrap();
        // Pi's marker is `~/.pi/agent`; `~/.pi` alone could be anything.
        std::fs::create_dir_all(home.path().join(".pi")).unwrap();
        assert!(detect(home.path()).iter().all(|a| a.id != "pi"));
        std::fs::create_dir_all(home.path().join(".pi/agent")).unwrap();
        assert!(detect(home.path()).iter().any(|a| a.id == "pi"));
    }
}
