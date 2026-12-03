//! The MCP servers an agent already has in its own config, that Mixtape didn't write: the
//! "Outside Mixtape" list on the hub's MCP page, and what "Bring in" copies into `mcp.toml`.
//!
//! Read only. A server whose config holds a key or token (an env value, a header, a
//! password in its URL, a credential argument; see `mixtape_core::catalog::secret`) is
//! marked [`Found::key_held`] and keeps only its env names: its values never leave this
//! function, so no page, log or report can show them.

use std::collections::BTreeMap;

use mixtape_core::catalog::secret::{
    key_like_name, looks_secret, mask_command, secret_env, secret_in_command, secret_name,
};
use mixtape_core::kernel::HarnessKind;
use serde_json::{Map, Value};
use toml_edit::{DocumentMut, Item};

use crate::jsonc;

/// Where each agent keeps its own MCP servers, relative to the home. Claude Code's user
/// servers are in `~/.claude.json`, which Mixtape only ever reads.
pub const OUTSIDE_FILES: [(HarnessKind, &str); 9] = [
    (HarnessKind::ClaudeCode, ".claude.json"),
    (HarnessKind::Codex, ".codex/config.toml"),
    (HarnessKind::OpenCode, ".config/opencode/opencode.jsonc"),
    (HarnessKind::OpenCode, ".config/opencode/opencode.json"),
    (HarnessKind::Pi, ".pi/agent/mcp.json"),
    (HarnessKind::Antigravity, ".gemini/config/mcp_config.json"),
    (HarnessKind::Amp, ".config/amp/settings.json"),
    (HarnessKind::Muse, ".config/muse/settings.json"),
    (HarnessKind::Grok, ".grok/config.toml"),
];

/// One server found in an agent's own config.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub name: String,
    /// It reaches a URL rather than starting a command (arrives with the gateway).
    pub remote: bool,
    /// Its config holds a key or token: it stays on its machine and keeps no values here.
    pub key_held: bool,
    /// Empty when `key_held` or `remote`.
    pub command: String,
    /// Empty when `key_held` or `remote`.
    pub args: Vec<String>,
    /// Name to value; values are empty when `key_held`.
    pub env: BTreeMap<String, String>,
    /// For display: the command line with any secret argument hidden.
    pub shown: String,
}

fn strings(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array).map_or_else(Vec::new, |a| {
        a.iter()
            .map(|x| x.as_str().map_or_else(|| x.to_string(), str::to_owned))
            .collect()
    })
}

fn string_map(v: Option<&Value>) -> BTreeMap<String, String> {
    v.and_then(Value::as_object)
        .map_or_else(BTreeMap::new, |o| {
            o.iter()
                .map(|(k, v)| {
                    (
                        k.clone(),
                        v.as_str().map_or_else(|| v.to_string(), str::to_owned),
                    )
                })
                .collect()
        })
}

/// Builds a [`Found`], deciding `key_held` and dropping values when it is.
fn found(
    name: &str,
    command: String,
    args: Vec<String>,
    env: BTreeMap<String, String>,
    url: Option<&str>,
    headers: &BTreeMap<String, String>,
    needs_token: bool,
) -> Found {
    let key_held = needs_token
        || looks_secret(&command)
        || secret_in_command(Some(&command), &args)
        || env.iter().any(|(k, v)| secret_env(k, v))
        || headers
            .iter()
            .any(|(k, v)| secret_name(k) || looks_secret(v))
        || url.is_some_and(looks_secret);
    let remote = url.is_some() && command.is_empty();
    let mut shown = std::iter::once(command.clone())
        .chain(mask_command(Some(&command), &args))
        .collect::<Vec<_>>()
        .join(" ");
    if remote {
        "a remote server".clone_into(&mut shown);
    }
    if key_held {
        return Found {
            name: name.to_owned(),
            remote,
            key_held,
            command: String::new(),
            args: Vec::new(),
            // A name that is itself key-like isn't shown either.
            env: env
                .into_keys()
                .filter(|k| !key_like_name(k))
                .map(|k| (k, String::new()))
                .collect(),
            shown: if remote {
                shown
            } else {
                command_only(&command)
            },
        };
    }
    Found {
        name: name.to_owned(),
        remote,
        key_held,
        command: if remote { String::new() } else { command },
        args: if remote { Vec::new() } else { args },
        env,
        shown,
    }
}

/// A key-held server's command, without arguments: arguments may carry the key.
fn command_only(command: &str) -> String {
    if looks_secret(command) {
        String::new()
    } else {
        command.to_owned()
    }
}

/// `{"<name>": {command, args, env, url, headers, type}}` as Claude Code, Pi, Antigravity,
/// Amp and Muse write it.
fn from_json_map(map: &Map<String, Value>, skip: &[String]) -> Vec<Found> {
    map.iter()
        .filter(|(n, _)| !skip.contains(n))
        .filter_map(|(name, v)| {
            let o = v.as_object()?;
            let command = o
                .get("command")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let url = o
                .get("url")
                .or_else(|| o.get("serverUrl"))
                .or_else(|| o.get("httpUrl"))
                .and_then(Value::as_str);
            Some(found(
                name,
                command,
                strings(o.get("args")),
                string_map(o.get("env")),
                url,
                &string_map(o.get("headers")),
                false,
            ))
        })
        .collect()
}

fn parse_json(bytes: &[u8]) -> Option<Map<String, Value>> {
    match serde_json::from_slice(bytes).ok()? {
        Value::Object(m) => Some(m),
        _ => None,
    }
}

fn names_listed(doc: &Map<String, Value>, key: &str) -> Vec<String> {
    strings(doc.get(key))
}

/// The servers in `bytes`, read as `kind`'s file at `file` (one of [`OUTSIDE_FILES`]),
/// leaving out the ones Mixtape wrote. A file that can't be read gives none.
#[must_use]
pub fn outside_servers(kind: HarnessKind, file: &str, bytes: &[u8]) -> Vec<Found> {
    match kind {
        HarnessKind::Codex | HarnessKind::Grok => toml_servers(bytes),
        HarnessKind::OpenCode => opencode_servers(bytes),
        HarnessKind::Amp => parse_json(bytes)
            .and_then(|d| d.get("amp.mcpServers").and_then(Value::as_object).cloned())
            .map_or_else(Vec::new, |m| from_json_map(&m, &[])),
        _ => {
            let Some(doc) = parse_json(bytes) else {
                return Vec::new();
            };
            let skip = if file.ends_with(".claude.json") {
                Vec::new()
            } else {
                names_listed(&doc, "mixtape:mcpServers")
            };
            doc.get("mcpServers")
                .and_then(Value::as_object)
                .map_or_else(Vec::new, |m| from_json_map(m, &skip))
        }
    }
}

/// `[mcp_servers.<name>]` tables (Codex, Grok Build), without Mixtape's marked ones.
fn toml_servers(bytes: &[u8]) -> Vec<Found> {
    let Some(doc) = std::str::from_utf8(bytes)
        .ok()
        .and_then(|t| t.parse::<DocumentMut>().ok())
    else {
        return Vec::new();
    };
    let ours = super::codex::managed(bytes);
    let Some(table) = doc.get("mcp_servers").and_then(Item::as_table_like) else {
        return Vec::new();
    };
    let s = |i: Option<&Item>| i.and_then(Item::as_str).map(str::to_owned);
    let list = |i: Option<&Item>| -> Vec<String> {
        i.and_then(Item::as_array).map_or_else(Vec::new, |a| {
            a.iter()
                .map(|v| v.as_str().map_or_else(|| v.to_string(), str::to_owned))
                .collect()
        })
    };
    let map = |i: Option<&Item>| -> BTreeMap<String, String> {
        i.and_then(Item::as_table_like)
            .map_or_else(BTreeMap::new, |t| {
                t.iter()
                    .map(|(k, v)| {
                        let v = v
                            .as_str()
                            .map_or_else(|| v.to_string().trim().to_owned(), str::to_owned);
                        (k.to_owned(), v)
                    })
                    .collect()
            })
    };
    table
        .iter()
        .filter(|(name, _)| !ours.iter().any(|o| o == name))
        .filter_map(|(name, item)| {
            let t = item.as_table_like()?;
            let mut headers = map(t.get("http_headers"));
            headers.extend(map(t.get("headers")));
            let needs_token = t.get("bearer_token_env_var").is_some()
                || t.get("bearer_token").is_some()
                || t.get("env_http_headers").is_some();
            Some(found(
                name,
                s(t.get("command")).unwrap_or_default(),
                list(t.get("args")),
                map(t.get("env")),
                s(t.get("url")).as_deref(),
                &headers,
                needs_token,
            ))
        })
        .collect()
}

/// `"mcp": {"<name>": {type, command: [...], environment, url, headers}}` in an `OpenCode`
/// config (JSONC), without Mixtape's marked entries.
fn opencode_servers(bytes: &[u8]) -> Vec<Found> {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return Vec::new();
    };
    let ours = super::opencode::managed(bytes);
    let Some(doc) = serde_json::from_str::<Value>(&jsonc::strip(text)).ok() else {
        return Vec::new();
    };
    let Some(mcp) = doc.get("mcp").and_then(Value::as_object) else {
        return Vec::new();
    };
    mcp.iter()
        .filter(|(n, _)| !ours.contains(n))
        .filter_map(|(name, v)| {
            let o = v.as_object()?;
            let mut cmd = strings(o.get("command"));
            let command = if cmd.is_empty() {
                String::new()
            } else {
                cmd.remove(0)
            };
            Some(found(
                name,
                command,
                cmd,
                string_map(o.get("environment")),
                o.get("url").and_then(Value::as_str),
                &string_map(o.get("headers")),
                false,
            ))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // Every value here is made up; none is a real credential.
    const FAKE: &str = "ghp_000000000000000000000000000000000000";

    #[test]
    fn claude_json_servers_with_and_without_keys() {
        let text = format!(
            r#"{{"numStartups": 1, "mcpServers": {{
  "browser": {{"type": "stdio", "command": "npx", "args": ["@playwright/mcp"], "env": {{"LEVEL": "info"}}}},
  "github": {{"command": "gh-mcp", "env": {{"GITHUB_TOKEN": "{FAKE}"}}}},
  "remote": {{"type": "http", "url": "https://example.invalid/mcp", "headers": {{"Authorization": "Bearer x"}}}}
}}}}"#
        );
        let got = outside_servers(HarnessKind::ClaudeCode, ".claude.json", text.as_bytes());
        assert_eq!(got.len(), 3);
        assert_eq!(got[0].name, "browser");
        assert!(!got[0].key_held && got[0].shown == "npx @playwright/mcp");
        assert_eq!(got[0].env["LEVEL"], "info");
        assert!(got[1].key_held && got[1].env["GITHUB_TOKEN"].is_empty());
        assert!(got[2].remote && got[2].key_held);
        assert!(!format!("{got:?}").contains(FAKE));
    }

    #[test]
    fn a_key_pasted_as_an_env_name_is_held_and_not_kept() {
        let text =
            format!(r#"{{"mcpServers": {{"x": {{"command": "x", "env": {{"{FAKE}": "1"}}}}}}}}"#);
        let got = outside_servers(HarnessKind::ClaudeCode, ".claude.json", text.as_bytes());
        assert!(got[0].key_held && got[0].env.is_empty());
        assert!(!format!("{got:?}").contains(FAKE));
    }

    #[test]
    fn codex_tables_skip_mixtape_marked_ones() {
        let text = format!(
            "[mcp_servers.docs]\ncommand = \"docs-mcp\"\nargs = [\"--api-key\", \"{FAKE}\"]\n\n[mcp_servers.plain]\ncommand = \"plain\"\n\n[mcp_servers.ours] # mixtape:ours\ncommand = \"x\"\n\n[mcp_servers.web]\nurl = \"https://example.invalid\"\nbearer_token_env_var = \"WEB_TOKEN\"\n"
        );
        let got = outside_servers(HarnessKind::Codex, ".codex/config.toml", text.as_bytes());
        let names: Vec<&str> = got.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["docs", "plain", "web"]);
        assert!(got[0].key_held && got[0].args.is_empty() && got[0].shown == "docs-mcp");
        assert!(!got[1].key_held);
        assert!(got[2].remote && got[2].key_held);
        assert!(!format!("{got:?}").contains(FAKE));
    }

    #[test]
    fn opencode_jsonc_and_strict_json_lists() {
        let text = "{\n  // mine\n  \"mcp\": {\n    \"docs\": {\"type\": \"local\", \"command\": [\"docs-mcp\", \"--stdio\"]},\n    \"ours\": {\"type\":\"local\",\"command\":[\"x\"],\"enabled\":true}, // mixtape:ours\n  },\n}\n";
        let got = outside_servers(HarnessKind::OpenCode, "opencode.jsonc", text.as_bytes());
        assert_eq!(got.len(), 1);
        assert_eq!(
            (got[0].command.as_str(), got[0].args.clone()),
            ("docs-mcp", vec!["--stdio".to_owned()])
        );
        let pi = br#"{"mcpServers": {"a": {"command": "a"}, "b": {"command": "b"}}, "mixtape:mcpServers": ["b"]}"#;
        let got = outside_servers(HarnessKind::Pi, ".pi/agent/mcp.json", pi);
        assert_eq!(got.len(), 1);
        let amp = br#"{"amp.mcpServers": {"x": {"command": "x", "env": {"API_KEY": "v"}}}}"#;
        let got = outside_servers(HarnessKind::Amp, "settings.json", amp);
        assert!(got[0].key_held);
        assert_eq!(outside_servers(HarnessKind::Pi, "x", b"not json").len(), 0);
    }
}
