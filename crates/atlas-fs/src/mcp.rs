//! Reads `mcp.toml` (the shapes and rules are `atlas_core::catalog::mcp`'s). Shared by the
//! hub's catalog and atlasd, so both judge a server the same way.

use std::collections::BTreeSet;

use atlas_core::catalog::mcp::{LocalServer, MCP_VERSION, McpError, McpServerDef};

/// What `mcp.toml` gave.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct McpList {
    pub servers: Vec<LocalServer>,
    /// Names of the servers that were skipped (a name that isn't a slug is kept as
    /// written), so a reader can leave what it set up for them before alone.
    pub skipped: BTreeSet<String>,
    /// `(server name or "" for the whole file, message)`.
    pub problems: Vec<(String, String)>,
}

/// The whole file can't be used: not TOML, a key Atlas doesn't know, or another version.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct McpFileError(pub String);

/// Parses `mcp.toml`. Each server is checked on its own: a bad one is listed in
/// `skipped` and `problems`, and the rest still count.
///
/// # Errors
/// The file as a whole isn't usable.
pub fn parse_mcp(text: &str) -> Result<McpList, McpFileError> {
    let table: toml::Table =
        toml::from_str(text).map_err(|e| McpFileError(e.message().to_owned()))?;
    if let Some(key) = table.keys().find(|k| *k != "version" && *k != "servers") {
        return Err(McpFileError(format!(
            "unknown key `{key}`; expected `version` and `servers`"
        )));
    }
    match table.get("version") {
        Some(toml::Value::Integer(MCP_VERSION)) => {}
        Some(v) => {
            return Err(McpFileError(format!(
                "version {v} isn't one this Atlas reads (expected {MCP_VERSION})"
            )));
        }
        None => return Err(McpFileError("`version = 1` is missing".to_owned())),
    }
    let servers = match table.get("servers") {
        None => return Ok(McpList::default()),
        Some(toml::Value::Table(t)) => t,
        Some(_) => return Err(McpFileError("`servers` must be a table".to_owned())),
    };
    let mut out = McpList::default();
    for (name, value) in servers {
        match server(name, value) {
            Ok(s) => out.servers.push(s),
            Err(e) => {
                out.skipped.insert(name.clone());
                out.problems.push((name.clone(), e.to_string()));
            }
        }
    }
    Ok(out)
}

fn server(name: &str, value: &toml::Value) -> Result<LocalServer, McpError> {
    let Some(table) = value.as_table() else {
        return Err(McpError::Invalid("must be a table".to_owned()));
    };
    // A gateway kind says so before its other fields (which slice 1 doesn't know) do.
    match table.get("kind").and_then(toml::Value::as_str) {
        Some("hub") => return Err(McpError::NotYet("hub")),
        Some("remote") => return Err(McpError::NotYet("remote")),
        _ => {}
    }
    let def: McpServerDef = value
        .clone()
        .try_into()
        .map_err(|e: toml::de::Error| McpError::Invalid(e.message().to_owned()))?;
    LocalServer::new(name, def)
}

#[cfg(test)]
mod tests {
    use atlas_core::kernel::HarnessKind;

    use super::*;

    const GOOD: &str = r#"
version = 1
[servers.cua-driver]
kind = "local"
command = "~/.local/bin/cua-driver"
args = ["mcp"]
env = { CUA_TELEMETRY_ENABLED = "0" }
requires = ["~/.local/bin/cua-driver"]
harnesses = { only = ["claude-code", "codex"] }
description = "Desktop automation"

[servers.Bad_Name]
kind = "local"
command = "x"

[servers.later]
kind = "hub"
url = "https://example.invalid/mcp"

[servers.leaky]
kind = "local"
command = "x"
env = { TOKEN = "{secret:github}" }

[servers.typo]
kind = "local"
command = "x"
argz = ["y"]
"#;

    #[test]
    fn good_servers_apply_and_bad_ones_are_reported() {
        let list = parse_mcp(GOOD).unwrap();
        assert_eq!(list.servers.len(), 1);
        let s = &list.servers[0];
        assert_eq!(s.name.as_str(), "cua-driver");
        assert_eq!(s.args, ["mcp"]);
        assert!(s.wants(HarnessKind::Codex) && !s.wants(HarnessKind::Pi));
        assert_eq!(
            list.skipped.iter().map(String::as_str).collect::<Vec<_>>(),
            ["Bad_Name", "later", "leaky", "typo"]
        );
        let msg = |n: &str| {
            list.problems
                .iter()
                .find(|(name, _)| name == n)
                .map(|(_, m)| m.clone())
                .unwrap()
        };
        assert!(
            msg("later").contains("arrives with the gateway"),
            "{}",
            msg("later")
        );
        assert!(msg("leaky").contains("secrets arrive with the gateway"));
        assert!(msg("typo").contains("argz"), "{}", msg("typo"));
        assert!(msg("Bad_Name").contains("invalid name"));
    }

    #[test]
    fn the_whole_file_is_refused_when_its_frame_is_wrong() {
        for text in [
            "servers = {}",
            "version = 2",
            "version = 1\nserver = {}",
            "version = 1\nservers = 3",
            "not toml",
        ] {
            assert!(parse_mcp(text).is_err(), "{text}");
        }
        assert_eq!(parse_mcp("version = 1").unwrap(), McpList::default());
    }
}
