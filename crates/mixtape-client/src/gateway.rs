//! This login's MCP gateway token: what lets its agents reach the hub's hub and remote
//! servers. mixtaped asks the hub for it with its own client token
//! (`POST /api/gateway/token`) when it is missing, and keeps it in three files under
//! [`DIR`] (folder 0700, files 0600), one per form an agent reads it in. Agents' configs
//! name these files, never the token, and no agent gets an upstream key: those stay in
//! the hub's keystore.

use std::path::{Path, PathBuf};

use mixtape_harness::mcp::GatewayRef;

use crate::fsx;

/// The folder, relative to the home.
pub const DIR: &str = ".local/state/mixtape-client/gateway";
const TOKEN: &str = "token";
const AUTH: &str = "auth";
const HEADERS: &str = "headers.json";

/// Where this login's gateway token files are, and the gateway's address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Access {
    /// `<hub>/gateway/`; a server's URL is this plus its name.
    pub base: String,
    pub dir: PathBuf,
}

impl Access {
    /// What an agent's config names for server `name`.
    #[must_use]
    pub fn reference(&self, name: &str) -> GatewayRef {
        let file = |f: &str| self.dir.join(f).to_string_lossy().into_owned();
        GatewayRef {
            url: format!("{}{name}", self.base),
            token_file: file(TOKEN),
            auth_file: file(AUTH),
            headers_file: file(HEADERS),
        }
    }
}

/// Whether the token files are all there.
#[must_use]
pub fn present(home: &Path) -> bool {
    let dir = home.join(DIR);
    [TOKEN, AUTH, HEADERS].iter().all(|f| dir.join(f).is_file())
}

/// Writes the token in its three forms, 0600 in a 0700 folder.
///
/// # Errors
/// A file can't be written, or the token isn't one the hub issues.
pub fn store(home: &Path, token: &str) -> Result<(), String> {
    let ok = token
        .strip_prefix("atg_")
        .is_some_and(|t| t.len() == 64 && t.bytes().all(|b| b.is_ascii_hexdigit()));
    if !ok {
        return Err("the hub's gateway token isn't in the expected form".to_owned());
    }
    let dir = home.join(DIR);
    let headers = serde_json::json!({ "Authorization": format!("Bearer {token}") }).to_string();
    for (name, bytes) in [
        (TOKEN, token.to_owned()),
        (AUTH, format!("Bearer {token}")),
        (HEADERS, headers),
    ] {
        fsx::write_private(&dir.join(name), bytes.as_bytes())
            .map_err(|e| format!("can't write the gateway token: {e}"))?;
    }
    Ok(())
}

/// The gateway's base address for `hub`.
#[must_use]
pub fn base(hub: &str) -> String {
    format!("{}/gateway/", hub.trim_end_matches('/'))
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use super::*;

    #[test]
    fn the_token_is_kept_private_in_three_forms() {
        let tmp = tempfile::tempdir().unwrap();
        let token = format!("atg_{}", "0".repeat(64));
        assert!(store(tmp.path(), "not-a-token").is_err());
        store(tmp.path(), &token).unwrap();
        assert!(present(tmp.path()));
        let dir = tmp.path().join(DIR);
        assert_eq!(
            std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777,
            0o700
        );
        for f in [TOKEN, AUTH, HEADERS] {
            let p = dir.join(f);
            assert_eq!(
                std::fs::metadata(&p).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        assert_eq!(
            std::fs::read_to_string(dir.join(AUTH)).unwrap(),
            format!("Bearer {token}")
        );
        let a = Access {
            base: base("https://hub.example/"),
            dir,
        };
        assert_eq!(
            a.reference("search").url,
            "https://hub.example/gateway/search"
        );
    }
}
