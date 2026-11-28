//! Reads `mcp.toml` (the shapes and rules are `atlas_core::catalog::mcp`'s). Shared by the
//! hub's catalog and atlasd, so both judge a server the same way.

use std::collections::BTreeSet;

use atlas_core::catalog::mcp::{LocalServer, MCP_VERSION, McpError, McpServerDef};
use atlas_core::catalog::secret::looks_secret;

/// Puts `…` in place of every value of `table` (and every secret-looking word) in a
/// parser's message, so a problem never repeats what the file holds: the toml crate's
/// messages can quote the value they choked on.
fn scrub(message: &str, table: Option<&toml::Value>) -> String {
    fn strings<'v>(v: &'v toml::Value, out: &mut Vec<&'v str>) {
        match v {
            toml::Value::String(s) => out.push(s),
            toml::Value::Array(a) => a.iter().for_each(|x| strings(x, out)),
            toml::Value::Table(t) => t.values().for_each(|x| strings(x, out)),
            _ => {}
        }
    }
    let mut values = Vec::new();
    if let Some(t) = table {
        strings(t, &mut values);
    }
    // Longest first, so a value inside another is replaced as part of the longer one.
    values.sort_by_key(|v| std::cmp::Reverse(v.len()));
    let mut out = message.to_owned();
    for v in values.into_iter().filter(|v| v.len() >= 3) {
        out = out.replace(v, "…");
    }
    out.split(' ')
        .map(|w| {
            if looks_secret(w.trim_matches(|c: char| "\"'`,;()".contains(c))) {
                "…"
            } else {
                w
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// A server's name as it may be shown: a name that itself looks like a key isn't.
fn shown_name(name: &str) -> String {
    if looks_secret(name) {
        "(a name that looks like a key)".to_owned()
    } else {
        name.to_owned()
    }
}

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
        toml::from_str(text).map_err(|e| McpFileError(scrub(e.message(), None)))?;
    if let Some(key) = table.keys().find(|k| *k != "version" && *k != "servers") {
        return Err(McpFileError(format!(
            "unknown key `{}`; expected `version` and `servers`",
            shown_name(key)
        )));
    }
    match table.get("version") {
        Some(toml::Value::Integer(MCP_VERSION)) => {}
        Some(_) => {
            return Err(McpFileError(format!(
                "this version isn't one this Atlas reads (expected {MCP_VERSION})"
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
                // Atlas's own messages name fields, never values; a parser's may quote one.
                let message = match e {
                    McpError::Invalid(m) => scrub(&m, Some(value)),
                    other => other.to_string(),
                };
                out.problems.push((shown_name(name), message));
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
        assert!(
            msg("leaky").contains("env TOKEN: This looks like a key or token."),
            "{}",
            msg("leaky")
        );
        assert!(msg("typo").contains("argz"), "{}", msg("typo"));
        assert!(msg("Bad_Name").contains("invalid name"));
    }

    /// Made-up values shaped like credentials; none is real.
    const FAKE: [&str; 4] = [
        "ghp_000000000000000000000000000000000000",
        "made-up-password-value",
        "Zx8Qw3Lp0Rt7Yv2Nm5Kb9Hc4",
        "sk-test0000000000000000",
    ];

    #[test]
    fn no_problem_ever_repeats_a_value() {
        let text = format!(
            r#"version = 1
[servers.a]
kind = "local"
command = "x"
args = "{0}"

[servers.b]
kind = "local"
command = "x"
env = {{ GITHUB_TOKEN = "{1}" }}

[servers.c]
kind = "local"
command = "x"
args = ["--api-key", "{2}"]

[servers.d]
kind = "local"
command = "x"
timeout = "{3}"
"#,
            FAKE[0], FAKE[1], FAKE[2], FAKE[3]
        );
        let list = parse_mcp(&text).unwrap();
        assert_eq!(list.servers.len(), 0);
        assert_eq!(list.problems.len(), 4, "{:?}", list.problems);
        for (name, message) in &list.problems {
            for v in FAKE {
                assert!(
                    !message.contains(v) && !name.contains(v),
                    "{name}: {message}"
                );
            }
        }
        let broken = format!("version = 1\nservers = {{ a = {} }}\n", FAKE[0]);
        let e = parse_mcp(&broken).unwrap_err().to_string();
        assert!(!e.contains(FAKE[0]), "{e}");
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
