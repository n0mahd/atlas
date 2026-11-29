//! Bring in a server whose config holds a key: the key moves from the agent's own file on
//! the hub's machine into the hub's keystore, and the server becomes a hub server (a
//! command, run on the hub with the key in its environment) or a remote one (reached
//! through the gateway with the key in a header).
//!
//! [`plan`] reads the server once and says exactly what will change; [`take_key`] reads it
//! again when the owner confirms, and refuses if the file changed since. The key is held
//! only in an [`atlas_keystore::Secret`]. [`without_entry`] gives the agent's file without
//! the server's entry, and [`without_key`] a copy of the file as it was with the key's
//! value taken out, which is what is kept as the copy of the old file: the key is never
//! written anywhere new.
//!
//! Formats handled: Pi and Antigravity (`mcpServers` in strict JSON) and Codex
//! (`[mcp_servers.<name>]` in TOML). Claude Code's `~/.claude.json` is never edited (Claude
//! rewrites it), and `OpenCode`'s files keep comments Atlas would lose, so those are refused
//! with the reason.

use std::collections::BTreeMap;

use atlas_core::catalog::mcp_gateway::valid_key_name;
use atlas_core::catalog::secret::{looks_secret, secret_env, secret_in_command, secret_name};
use atlas_core::kernel::HarnessKind;
use atlas_keystore::Secret;
use serde_json::{Map, Value};

/// What bringing the server in does, with no value in it.
#[derive(Clone, Debug)]
pub struct Plan {
    /// `mcp.toml`'s new table for the server, with the key as `{secret:<name>}` or `key`.
    pub entry: toml_edit::Table,
    /// `hub` or `remote`.
    pub kind: &'static str,
    /// The keystore name the key goes under (the server's name).
    pub key_name: String,
    /// Where the key is in the agent's file: `env GITHUB_TOKEN`, `header Authorization`.
    pub key_field: String,
    /// The SHA-256 of the file as read, which the confirmation carries.
    pub file_hash: String,
}

/// Why a server can't be brought in with its key, in the owner's words. Never holds a value.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct Refused(pub String);

fn refuse(m: &str) -> Refused {
    Refused(m.to_owned())
}

/// Whether Bring in can edit `kind`'s own file.
///
/// # Errors
/// Why Atlas won't edit that file, in words.
pub fn editable(kind: HarnessKind, rel: &str) -> Result<(), Refused> {
    match (kind, rel) {
        (HarnessKind::Pi, ".pi/agent/mcp.json")
        | (HarnessKind::Antigravity, ".gemini/config/mcp_config.json")
        | (HarnessKind::Codex, ".codex/config.toml") => Ok(()),
        (HarnessKind::ClaudeCode, _) => Err(refuse(
            "Atlas never edits ~/.claude.json (Claude Code rewrites it), so it can't move this key. Run `claude mcp remove` for it, then add it to Atlas with its key under Keys.",
        )),
        _ => Err(refuse(
            "Atlas can't take a key out of this agent's file without losing what else is in it. Move the key to Keys and the server to mcp.toml by hand.",
        )),
    }
}

/// One server's settings as found, values included.
struct Raw {
    command: String,
    args: Vec<String>,
    env: BTreeMap<String, String>,
    url: Option<String>,
    headers: BTreeMap<String, String>,
}

fn json_strings(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array).map_or_else(Vec::new, |a| {
        a.iter()
            .filter_map(|x| x.as_str().map(str::to_owned))
            .collect()
    })
}

fn json_map(v: Option<&Value>) -> BTreeMap<String, String> {
    v.and_then(Value::as_object)
        .map_or_else(BTreeMap::new, |o| {
            o.iter()
                .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
                .collect()
        })
}

fn raw(kind: HarnessKind, bytes: &[u8], name: &str) -> Result<Raw, Refused> {
    let gone = || refuse("That server is no longer in the agent's config. Reload the page.");
    if kind == HarnessKind::Codex {
        let text = std::str::from_utf8(bytes).map_err(|_| gone())?;
        let doc: toml::Table = toml::from_str(text).map_err(|_| gone())?;
        let t = doc
            .get("mcp_servers")
            .and_then(|s| s.get(name))
            .and_then(toml::Value::as_table)
            .ok_or_else(gone)?;
        let s = |k: &str| t.get(k).and_then(toml::Value::as_str).map(str::to_owned);
        let list = |k: &str| {
            t.get(k)
                .and_then(toml::Value::as_array)
                .map_or_else(Vec::new, |a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(str::to_owned))
                        .collect()
                })
        };
        let map = |k: &str| {
            t.get(k)
                .and_then(toml::Value::as_table)
                .map_or_else(BTreeMap::new, |m| {
                    m.iter()
                        .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
                        .collect()
                })
        };
        if t.get("bearer_token_env_var").is_some() || t.get("env_http_headers").is_some() {
            return Err(refuse(
                "This server reads its key from the agent's environment, not its file; set the key under Keys and add the server by hand.",
            ));
        }
        let mut headers = map("http_headers");
        headers.extend(map("headers"));
        return Ok(Raw {
            command: s("command").unwrap_or_default(),
            args: list("args"),
            env: map("env"),
            url: s("url"),
            headers,
        });
    }
    let doc: Map<String, Value> = serde_json::from_slice(bytes).map_err(|_| gone())?;
    let o = doc
        .get("mcpServers")
        .and_then(|s| s.get(name))
        .and_then(Value::as_object)
        .ok_or_else(gone)?;
    Ok(Raw {
        command: o
            .get("command")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        args: json_strings(o.get("args")),
        env: json_map(o.get("env")),
        url: o
            .get("url")
            .or_else(|| o.get("serverUrl"))
            .and_then(Value::as_str)
            .map(str::to_owned),
        headers: json_map(o.get("headers")),
    })
}

/// Where the key is, and the server as `mcp.toml` will hold it.
struct Found {
    entry: toml_edit::Table,
    kind: &'static str,
    key_field: String,
    value: String,
}

fn found(raw: Raw, name: &str) -> Result<Found, Refused> {
    use toml_edit::{Array, InlineTable, value};
    let mut t = toml_edit::Table::new();
    let key_name = name.to_owned();
    if let Some(url) = raw.url.filter(|_| raw.command.is_empty()) {
        if looks_secret(&url) {
            return Err(refuse(
                "Its URL holds the key, which Atlas can't move to a header. Set the key under Keys and add the server by hand.",
            ));
        }
        let secret: Vec<(&String, &String)> = raw
            .headers
            .iter()
            .filter(|(k, v)| secret_name(k) || looks_secret(v))
            .collect();
        let [(header, v)] = secret.as_slice() else {
            return Err(refuse(
                "It holds more than one key, or none Atlas can find; move it by hand.",
            ));
        };
        if raw.headers.len() > 1 {
            return Err(refuse(
                "It sends other headers too, which a remote server in Atlas doesn't have yet; move it by hand.",
            ));
        }
        let (form, value_of) = if header.eq_ignore_ascii_case("authorization") {
            match v
                .strip_prefix("Bearer ")
                .or_else(|| v.strip_prefix("bearer "))
            {
                Some(k) => ("bearer".to_owned(), k.trim().to_owned()),
                None => {
                    return Err(refuse(
                        "Its Authorization header isn't a Bearer token; move it by hand.",
                    ));
                }
            }
        } else {
            ((*header).clone(), (*v).clone())
        };
        t.insert("kind", value("remote"));
        t.insert("url", value(url.as_str()));
        t.insert("key", value(key_name.as_str()));
        if form != "bearer" {
            t.insert("header", value(form.as_str()));
        }
        return Ok(Found {
            entry: t,
            kind: "remote",
            key_field: format!("header {header}"),
            value: value_of,
        });
    }
    if raw.command.is_empty() {
        return Err(gone_refusal());
    }
    if looks_secret(&raw.command) || secret_in_command(Some(&raw.command), &raw.args) {
        return Err(refuse(
            "Its key is in its command line; Atlas moves only a key held in env. Move it by hand.",
        ));
    }
    let secret: Vec<&String> = raw
        .env
        .iter()
        .filter(|(k, v)| secret_env(k, v))
        .map(|(k, _)| k)
        .collect();
    let [env_name] = secret.as_slice() else {
        return Err(refuse(
            "It holds more than one key, or none Atlas can find; move it by hand.",
        ));
    };
    let env_name = (*env_name).clone();
    let value_of = raw.env.get(&env_name).cloned().unwrap_or_default();
    t.insert("kind", value("hub"));
    t.insert("command", value(raw.command.as_str()));
    if !raw.args.is_empty() {
        let a: Array = raw.args.iter().map(String::as_str).collect();
        t.insert("args", value(a));
    }
    let mut env = InlineTable::new();
    for (k, v) in &raw.env {
        if *k == env_name {
            env.insert(k, format!("{{secret:{key_name}}}").into());
        } else {
            env.insert(k, v.as_str().into());
        }
    }
    t.insert("env", value(env));
    Ok(Found {
        entry: t,
        kind: "hub",
        key_field: format!("env {env_name}"),
        value: value_of,
    })
}

fn gone_refusal() -> Refused {
    refuse("That server is no longer in the agent's config. Reload the page.")
}

fn hash(bytes: &[u8]) -> String {
    crate::edit::content_hash(&String::from_utf8_lossy(bytes))
}

/// What bringing server `name` in from `kind`'s file (`bytes`) would do.
///
/// # Errors
/// The file can't be edited, or the server's key isn't one Atlas can move.
pub fn plan(kind: HarnessKind, rel: &str, bytes: &[u8], name: &str) -> Result<Plan, Refused> {
    editable(kind, rel)?;
    if !valid_key_name(name) || looks_secret(name) {
        return Err(refuse(
            "Its name can't be a key name; rename it in the agent first.",
        ));
    }
    let f = found(raw(kind, bytes, name)?, name)?;
    Ok(Plan {
        entry: f.entry,
        kind: f.kind,
        key_name: name.to_owned(),
        key_field: f.key_field,
        file_hash: hash(bytes),
    })
}

/// The key, read again from `bytes`, which must be the bytes the plan was made from.
///
/// # Errors
/// The file changed since the plan, or the server no longer holds one key.
pub fn take_key(
    kind: HarnessKind,
    bytes: &[u8],
    name: &str,
    planned: &Plan,
) -> Result<Secret<String>, Refused> {
    if hash(bytes) != planned.file_hash {
        return Err(refuse(
            "The agent's file changed since you opened this page, so nothing was moved. Reload and try again.",
        ));
    }
    let f = found(raw(kind, bytes, name)?, name)?;
    Ok(Secret::new(f.value))
}

/// The agent's file without server `name`'s entry.
///
/// # Errors
/// The file isn't in the shape Atlas read it in.
pub fn without_entry(kind: HarnessKind, bytes: &[u8], name: &str) -> Result<Vec<u8>, Refused> {
    if kind == HarnessKind::Codex {
        let text = std::str::from_utf8(bytes).map_err(|_| gone_refusal())?;
        let mut doc: toml_edit::DocumentMut = text.parse().map_err(|_| gone_refusal())?;
        let servers = doc
            .get_mut("mcp_servers")
            .and_then(toml_edit::Item::as_table_like_mut)
            .ok_or_else(gone_refusal)?;
        servers.remove(name).ok_or_else(gone_refusal)?;
        return Ok(doc.to_string().into_bytes());
    }
    let mut doc: Map<String, Value> = serde_json::from_slice(bytes).map_err(|_| gone_refusal())?;
    doc.get_mut("mcpServers")
        .and_then(Value::as_object_mut)
        .and_then(|s| s.shift_remove(name))
        .ok_or_else(gone_refusal)?;
    let mut out = serde_json::to_vec_pretty(&doc).map_err(|_| gone_refusal())?;
    out.push(b'\n');
    Ok(out)
}

/// The file as it was, with every place the key's value appears replaced by a note: the
/// copy kept of the old file holds no key.
#[must_use]
pub fn without_key(bytes: &[u8], key: &Secret<String>, name: &str) -> Vec<u8> {
    // The one place the value is reached: to find it, as written plain and as JSON or
    // TOML escape it in a quoted string.
    let raw = key.expose();
    let escaped = serde_json::to_string(raw).unwrap_or_default();
    let escaped = escaped
        .strip_prefix('"')
        .and_then(|e| e.strip_suffix('"'))
        .unwrap_or_default();
    let once = replace_all(bytes, raw.as_bytes(), name);
    if escaped == raw.as_str() {
        once
    } else {
        replace_all(&once, escaped.as_bytes(), name)
    }
}

/// Whether `text` holds the key, as written or escaped.
#[must_use]
pub fn holds(text: &str, key: &Secret<String>) -> bool {
    without_key(text.as_bytes(), key, "") != text.as_bytes()
}

fn replace_all(bytes: &[u8], needle: &[u8], name: &str) -> Vec<u8> {
    let note = format!("(moved to the Atlas keystore as {name})");
    if needle.is_empty() {
        return bytes.to_vec();
    }
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i..].starts_with(needle) {
            out.extend_from_slice(note.as_bytes());
            i += needle.len();
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // Made up; not a real credential.
    const FAKE: &str = "ghp_000000000000000000000000000000000000";

    fn pi() -> String {
        format!(
            r#"{{"mcpServers": {{"github": {{"command": "github-mcp", "args": ["stdio"], "env": {{"GITHUB_TOKEN": "{FAKE}", "MODE": "read"}}}}, "notes": {{"command": "notes"}}}}}}"#
        )
    }

    #[test]
    fn a_keyed_stdio_server_becomes_a_hub_server_and_its_key_moves() {
        let bytes = pi();
        let p = plan(
            HarnessKind::Pi,
            ".pi/agent/mcp.json",
            bytes.as_bytes(),
            "github",
        )
        .unwrap();
        assert_eq!(p.kind, "hub");
        assert_eq!(p.key_field, "env GITHUB_TOKEN");
        let entry = p.entry.to_string();
        assert!(
            entry.contains("GITHUB_TOKEN = \"{secret:github}\""),
            "{entry}"
        );
        assert!(!entry.contains(FAKE) && !format!("{p:?}").contains(FAKE));

        let key = take_key(HarnessKind::Pi, bytes.as_bytes(), "github", &p).unwrap();
        assert_eq!(key.expose(), FAKE);
        let after =
            String::from_utf8(without_entry(HarnessKind::Pi, bytes.as_bytes(), "github").unwrap())
                .unwrap();
        assert!(!after.contains("github") && after.contains("notes") && !after.contains(FAKE));
        let kept = String::from_utf8(without_key(bytes.as_bytes(), &key, "github")).unwrap();
        let escaped = Secret::new("test\"key\\not-real".to_owned());
        let json = r#"{"k": "test\"key\\not-real"}"#;
        let kept_json = String::from_utf8(without_key(json.as_bytes(), &escaped, "k")).unwrap();
        assert!(!kept_json.contains("not-real"), "{kept_json}");
        assert!(!kept.contains(FAKE) && kept.contains("moved to the Atlas keystore as github"));

        // A file changed since the page was opened moves nothing.
        let changed = bytes.replace("read", "write");
        assert!(take_key(HarnessKind::Pi, changed.as_bytes(), "github", &p).is_err());
    }

    #[test]
    fn a_keyed_remote_server_becomes_a_remote_one_with_its_header() {
        let codex = format!(
            "[mcp_servers.search]\nurl = \"https://mcp.example.com/mcp\"\nhttp_headers = {{ Authorization = \"Bearer {FAKE}\" }}\n\n[mcp_servers.other]\ncommand = \"x\"\n"
        );
        let p = plan(
            HarnessKind::Codex,
            ".codex/config.toml",
            codex.as_bytes(),
            "search",
        )
        .unwrap();
        assert_eq!(p.kind, "remote");
        let entry = p.entry.to_string();
        assert!(
            entry.contains("key = \"search\"") && !entry.contains("header"),
            "{entry}"
        );
        assert_eq!(
            take_key(HarnessKind::Codex, codex.as_bytes(), "search", &p)
                .unwrap()
                .expose(),
            FAKE
        );
        let after = String::from_utf8(
            without_entry(HarnessKind::Codex, codex.as_bytes(), "search").unwrap(),
        )
        .unwrap();
        assert!(
            !after.contains(FAKE) && after.contains("[mcp_servers.other]"),
            "{after}"
        );
    }

    #[test]
    fn what_cant_be_moved_safely_is_refused_with_the_reason() {
        let claude = format!(
            r#"{{"mcpServers": {{"github": {{"command": "x", "env": {{"GITHUB_TOKEN": "{FAKE}"}}}}}}}}"#
        );
        let e = plan(
            HarnessKind::ClaudeCode,
            ".claude.json",
            claude.as_bytes(),
            "github",
        )
        .unwrap_err();
        assert!(e.0.contains("never edits ~/.claude.json") && !e.0.contains(FAKE));
        let two = format!(
            r#"{{"mcpServers": {{"gh": {{"command": "x", "env": {{"GITHUB_TOKEN": "{FAKE}", "OTHER_TOKEN": "{FAKE}"}}}}}}}}"#
        );
        assert!(plan(HarnessKind::Pi, ".pi/agent/mcp.json", two.as_bytes(), "gh").is_err());
        let in_args = format!(
            r#"{{"mcpServers": {{"gh": {{"command": "x", "args": ["--token", "{FAKE}"]}}}}}}"#
        );
        let e = plan(
            HarnessKind::Pi,
            ".pi/agent/mcp.json",
            in_args.as_bytes(),
            "gh",
        )
        .unwrap_err();
        assert!(e.0.contains("command line") && !e.0.contains(FAKE));
    }
}
