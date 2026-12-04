//! Where the client keeps its files, its pairing (`client.toml`) and its trust state
//! (`state.json`).

use std::fmt;
use std::path::{Path, PathBuf};

use mixtape_core::release::{OwnerKey, ProjectRef, Source};
use serde::{Deserialize, Serialize};

use crate::fsx;

/// How to pair, for every message that says this login isn't paired.
pub const HOW_TO_PAIR: &str = "To pair, choose Pair on the hub's Machines page and run the command it shows on this machine, or run `mixtaped pair <hub-url> <code>`.";

/// Why the pairing or trust file can't be read: a missing one means this login was never
/// paired (or is missing one of the two files), which deserves plain words naming the
/// missing path rather than bare "No such file or directory".
fn unpaired(path: &Path, e: &std::io::Error) -> String {
    if e.kind() == std::io::ErrorKind::NotFound {
        format!(
            "this login isn't paired with a hub yet. Missing {}. {HOW_TO_PAIR}",
            path.display()
        )
    } else {
        format!("can't read {}: {e}", path.display())
    }
}

/// Every path the client uses, derived from the login's home folder.
#[derive(Clone, Debug)]
pub struct Paths {
    pub home: PathBuf,
    /// `~/.config/mixtape/client.toml`
    pub config: PathBuf,
    /// `~/.config/mixtape/cli.toml`
    pub cli: PathBuf,
    /// `~/.local/state/mixtape-client/state.json`
    pub state: PathBuf,
    /// `~/.local/share/mixtape/sources`: one local copy per release source.
    pub sources: PathBuf,
    /// `~/.local/state/mixtape-client/replaced`: copies of what mixtaped replaced or removed
    /// when what took its place doesn't hold the same bytes, by UTC date ([`crate::keep`]).
    pub replaced: PathBuf,
    /// `~/.local/state/mixtape-client/last-update.json`: what the last run that changed
    /// something did, for Local Mixtape ([`crate::last`]).
    pub last_update: PathBuf,
    /// `~/.local/state/mixtape-client/ui`: Local Mixtape's address while it runs ([`crate::ui`]).
    pub ui: PathBuf,
    /// `~/.local/state/mixtape-client/outbox`: proposals waiting to reach the hub
    /// ([`crate::outbox`]).
    pub outbox: PathBuf,
    /// `~/.config/mixtape/overrides.toml`: what is turned off on this machine only
    /// ([`crate::overrides`]).
    pub overrides: PathBuf,
    /// `~/.cache/mixtape-client/preview`: checkouts of an update not applied yet, to show
    /// what it would change ([`crate::preview`]).
    pub preview: PathBuf,
}

impl Paths {
    #[must_use]
    pub fn new(home: &Path) -> Self {
        Self {
            home: home.to_path_buf(),
            config: home.join(".config/mixtape/client.toml"),
            cli: home.join(".config/mixtape/cli.toml"),
            state: home.join(".local/state/mixtape-client/state.json"),
            sources: home.join(".local/share/mixtape/sources"),
            replaced: home.join(".local/state/mixtape-client/replaced"),
            last_update: home.join(".local/state/mixtape-client/last-update.json"),
            ui: home.join(".local/state/mixtape-client/ui"),
            outbox: home.join(".local/state/mixtape-client/outbox"),
            overrides: home.join(".config/mixtape/overrides.toml"),
            preview: home.join(".cache/mixtape-client/preview"),
        }
    }
}

/// Admin CLI credentials for managing machines on a remote hub (`~/.config/mixtape/cli.toml`).
/// Kept separate from `client.toml` so ordinary sync logins stay unprivileged.
#[derive(Clone, Serialize, Deserialize)]
pub struct CliConfig {
    /// The hub's origin, such as `https://hub.example.ts.net:7443`.
    pub hub: String,
    pub token: String,
}

impl fmt::Debug for CliConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CliConfig")
            .field("hub", &self.hub)
            .field("token", &"<hidden>")
            .finish()
    }
}

impl CliConfig {
    /// # Errors
    /// The file is missing or isn't valid TOML.
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| {
            format!(
                "can't read {}: {e}. Create a CLI token in Settings → CLI tokens, then run `mixtaped auth <hub-url> <token>`.",
                path.display()
            )
        })?;
        toml::from_str(&text).map_err(|e| format!("{} isn't valid: {e}", path.display()))
    }

    /// # Errors
    /// The file couldn't be written.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        let text = toml::to_string(self).map_err(|e| e.to_string())?;
        fsx::write_private(path, text.as_bytes())
            .map_err(|e| format!("can't write {}: {e}", path.display()))
    }
}

/// What pairing gave this login. The token is a secret, so `Debug` hides it.
#[derive(Clone, Serialize, Deserialize)]
pub struct Config {
    /// The hub's origin, such as `https://mixtape.example.ts.net`.
    pub hub: String,
    pub client_id: String,
    pub token: String,
    pub machine: String,
    /// Folders that older setups linked skills to (such as `~/Knowledge/skills`).
    /// Links into them count as Mixtape's, so mixtaped may repoint them. `~/` is the home.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub adopt: Vec<String>,
    /// Folders whose direct children are the owner's project checkouts. `~/` is the home.
    #[serde(default = "default_project_roots")]
    pub project_roots: Vec<String>,
    /// The owner's own checkout of the knowledge repo (such as `~/Knowledge`), which
    /// Claude Code's per-repo memory folders link into, so new notes reach git through the
    /// owner's sync. Unset: the first `adopt` folder inside such a checkout.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_store: Option<String>,
}

/// Where project checkouts are looked for unless `client.toml` says otherwise.
#[must_use]
pub fn default_project_roots() -> Vec<String> {
    vec!["~/Projects".to_owned()]
}

/// `~/` is the home; anything else must be absolute.
fn expand(home: &Path, path: &str) -> Option<PathBuf> {
    let p = match path.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None if path == "~" => home.to_path_buf(),
        None => PathBuf::from(path),
    };
    p.is_absolute().then_some(p)
}

impl fmt::Debug for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Config")
            .field("hub", &self.hub)
            .field("client_id", &self.client_id)
            .field("token", &"<hidden>")
            .field("machine", &self.machine)
            .field("adopt", &self.adopt)
            .field("project_roots", &self.project_roots)
            .field("memory_store", &self.memory_store)
            .finish()
    }
}

impl Config {
    /// The `adopt` folders as absolute paths.
    #[must_use]
    pub fn adopt_roots(&self, home: &Path) -> Vec<PathBuf> {
        self.adopt.iter().filter_map(|a| expand(home, a)).collect()
    }

    /// The `project_roots` folders as absolute paths.
    #[must_use]
    pub fn project_root_paths(&self, home: &Path) -> Vec<PathBuf> {
        self.project_roots
            .iter()
            .filter_map(|a| expand(home, a))
            .collect()
    }

    /// `memory_store` as an absolute path.
    #[must_use]
    pub fn memory_store_path(&self, home: &Path) -> Option<PathBuf> {
        self.memory_store.as_deref().and_then(|m| expand(home, m))
    }

    /// # Errors
    /// The file is missing or isn't a valid config.
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| unpaired(path, &e))?;
        toml::from_str(&text).map_err(|e| format!("{} isn't valid: {e}", path.display()))
    }

    /// # Errors
    /// The file couldn't be written.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        let text = toml::to_string(self).map_err(|e| e.to_string())?;
        fsx::write_private(path, text.as_bytes())
            .map_err(|e| format!("can't write {}: {e}", path.display()))
    }
}

/// What the client trusts and has applied. Changes only after a release applied.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    /// Keys whose signatures this login accepts.
    pub owner_keys: Vec<OwnerKey>,
    pub last_applied: Option<u64>,
    /// SHA-256 (hex) of the last applied manifest, so the same release can be applied
    /// again to fix drift even after it rotated away the key that signed it.
    #[serde(default)]
    pub last_digest: Option<String>,
    /// Projects from the last applied owner-signed release, so a delegated update cannot
    /// add, remove, or repoint project remotes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub last_projects: Vec<ProjectRef>,
    /// Sources from the last applied owner-signed release, so a delegated update cannot
    /// introduce a new source repo, drop one, or alter a source's remote or metadata.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub last_sources: Vec<Source>,
    /// Client-side delegation revocation epoch (Unix seconds). Advanced monotonically
    /// whenever an owner-signed release carries `delegations_not_before`; any delegated
    /// release whose delegation was issued before this timestamp is rejected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delegations_not_before: Option<u64>,
}

impl State {
    /// # Errors
    /// The file is missing or isn't valid.
    pub fn load(path: &Path) -> Result<Self, String> {
        let bytes = std::fs::read(path).map_err(|e| unpaired(path, &e))?;
        serde_json::from_slice(&bytes).map_err(|e| format!("{} isn't valid: {e}", path.display()))
    }

    /// # Errors
    /// The file couldn't be written.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        let mut bytes = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        bytes.push(b'\n');
        fsx::write_private(path, &bytes).map_err(|e| format!("can't write {}: {e}", path.display()))
    }
}
