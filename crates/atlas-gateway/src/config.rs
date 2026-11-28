//! The servers the gateway serves: `kind = "remote"` and `kind = "hub"` entries of
//! `mcp.toml`, read only from the copy pinned by the latest signed update (the caller
//! hands over those bytes; see `atlas-web`'s `gateway` module).
//!
//! ```toml
//! [servers.search]
//! kind = "remote"
//! url = "https://mcp.example.com/mcp"
//! key = "search"                 # a keystore name
//! header = "bearer"              # Authorization: Bearer <key> (the default), or a header name such as "X-Api-Key"
//! tools = ["search", "fetch"]    # optional: only these tools (all when absent)
//! machines = ["laptop"]          # optional: only these machines (all paired machines when absent)
//!
//! [servers.github]
//! kind = "hub"                   # a stdio command the hub runs
//! command = "/usr/local/bin/github-mcp-server"
//! args = ["stdio"]
//! env = { GITHUB_TOKEN = "{secret:github}" }
//! ```
//!
//! `kind = "local"` entries are atlasd's and are skipped here. A bad entry is reported
//! and skipped; the others still load.

use std::collections::{BTreeMap, BTreeSet};

/// How the key is added to an upstream request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyHeader {
    /// `Authorization: Bearer <key>`.
    Bearer,
    /// `<name>: <key>`, such as `X-Api-Key`.
    Named(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Remote {
    pub url: String,
    /// The keystore name of the key, if the server takes one.
    pub key: Option<String>,
    pub header: KeyHeader,
}

/// An environment value for a hub-run command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EnvValue {
    Plain(String),
    /// `{secret:<name>}`: read from the keystore when the command starts.
    Secret(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HubCommand {
    pub command: String,
    pub args: Vec<String>,
    pub env: BTreeMap<String, EnvValue>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    Remote(Remote),
    Hub(HubCommand),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Server {
    pub name: String,
    pub kind: Kind,
    /// Only these tools, when set.
    pub tools: Option<BTreeSet<String>>,
    /// Only these machines (lowercase), when set.
    pub machines: Option<BTreeSet<String>>,
    pub description: Option<String>,
}

impl Server {
    #[must_use]
    pub fn allows_tool(&self, tool: &str) -> bool {
        self.tools.as_ref().is_none_or(|t| t.contains(tool))
    }

    #[must_use]
    pub fn allows_machine(&self, machine: &str) -> bool {
        self.machines
            .as_ref()
            .is_none_or(|m| m.contains(&machine.to_ascii_lowercase()))
    }

    /// The keystore names this server uses.
    #[must_use]
    pub fn key_names(&self) -> Vec<String> {
        match &self.kind {
            Kind::Remote(r) => r.key.iter().cloned().collect(),
            Kind::Hub(h) => h
                .env
                .values()
                .filter_map(|v| match v {
                    EnvValue::Secret(n) => Some(n.clone()),
                    EnvValue::Plain(_) => None,
                })
                .collect(),
        }
    }
}

/// A server name: it's also a URL path segment.
#[must_use]
pub fn valid_server_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn is_header_name(h: &str) -> bool {
    const RESERVED: &[&str] = &[
        "host",
        "content-length",
        "content-type",
        "transfer-encoding",
        "connection",
        "cookie",
        "accept",
        "mcp-session-id",
        "mcp-protocol-version",
        "last-event-id",
    ];
    !h.is_empty()
        && h.len() <= 64
        && h.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        && !RESERVED.contains(&h.to_ascii_lowercase().as_str())
}

/// `https://…`, or `http://` to this machine only (a server on the hub itself).
fn checked_url(url: &str) -> Result<String, String> {
    let (scheme, rest) = url
        .split_once("://")
        .ok_or_else(|| "`url` must start with https://".to_owned())?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.is_empty() || authority.contains('@') {
        return Err("`url` needs a host and no user name or password".to_owned());
    }
    if url.contains("{secret:") {
        return Err("`url` can't hold a key; name it in `key` instead".to_owned());
    }
    let host = authority
        .rsplit_once(':')
        .map_or(authority, |(h, _)| h)
        .to_ascii_lowercase();
    match scheme.to_ascii_lowercase().as_str() {
        "https" => Ok(url.to_owned()),
        "http" if matches!(host.as_str(), "localhost" | "127.0.0.1" | "[::1]") => {
            Ok(url.to_owned())
        }
        _ => Err("`url` must be https (http only to this machine)".to_owned()),
    }
}

fn strings(v: Option<&toml::Value>, what: &str) -> Result<Option<Vec<String>>, String> {
    let Some(v) = v else { return Ok(None) };
    let arr = v
        .as_array()
        .ok_or_else(|| format!("`{what}` must be a list of strings"))?;
    arr.iter()
        .map(|x| {
            x.as_str()
                .map(str::to_owned)
                .ok_or_else(|| format!("`{what}` must be a list of strings"))
        })
        .collect::<Result<Vec<_>, _>>()
        .map(Some)
}

fn string(t: &toml::Table, key: &str) -> Result<Option<String>, String> {
    match t.get(key) {
        None => Ok(None),
        Some(v) => v
            .as_str()
            .map(|s| Some(s.to_owned()))
            .ok_or_else(|| format!("`{key}` must be a string")),
    }
}

fn secret_ref(value: &str) -> Option<&str> {
    value.strip_prefix("{secret:")?.strip_suffix('}')
}

const REMOTE_KEYS: &[&str] = &[
    "kind",
    "url",
    "key",
    "header",
    "tools",
    "machines",
    "description",
    "harnesses",
];
const HUB_KEYS: &[&str] = &[
    "kind",
    "command",
    "args",
    "env",
    "tools",
    "machines",
    "description",
    "harnesses",
];

fn server(name: &str, t: &toml::Table) -> Result<Option<Server>, String> {
    let kind = string(t, "kind")?.ok_or_else(|| "`kind` is missing".to_owned())?;
    let allowed = match kind.as_str() {
        "local" => return Ok(None),
        "remote" => REMOTE_KEYS,
        "hub" => HUB_KEYS,
        other => return Err(format!("kind = {other:?} isn't local, hub or remote")),
    };
    if !valid_server_name(name) {
        return Err("a server name is letters, digits, - and _".to_owned());
    }
    if let Some(bad) = t.keys().find(|k| !allowed.contains(&k.as_str())) {
        return Err(format!("`{bad}` isn't a {kind} server setting"));
    }
    let tools = strings(t.get("tools"), "tools")?.map(|v| v.into_iter().collect());
    let machines = strings(t.get("machines"), "machines")?
        .map(|v| v.into_iter().map(|m| m.to_ascii_lowercase()).collect());
    let description = string(t, "description")?;
    let kind = if kind == "remote" {
        let url = checked_url(&string(t, "url")?.ok_or("`url` is missing")?)?;
        let key = string(t, "key")?;
        if let Some(k) = &key
            && !atlas_keystore::valid_name(k)
        {
            return Err(format!("`key` {k:?} isn't a keystore name"));
        }
        let header = match string(t, "header")?.as_deref() {
            None | Some("bearer") => KeyHeader::Bearer,
            Some(h) if is_header_name(h) => KeyHeader::Named(h.to_owned()),
            Some(h) => return Err(format!("`header` {h:?} isn't \"bearer\" or a header name")),
        };
        Kind::Remote(Remote { url, key, header })
    } else {
        let command = string(t, "command")?
            .filter(|c| !c.trim().is_empty())
            .ok_or("`command` is missing")?;
        let args = strings(t.get("args"), "args")?.unwrap_or_default();
        if command.contains("{secret:") || args.iter().any(|a| a.contains("{secret:")) {
            return Err(
                "keys go in `env` as \"{secret:<name>}\", never in `command` or `args`".to_owned(),
            );
        }
        let mut env = BTreeMap::new();
        if let Some(v) = t.get("env") {
            let table = v.as_table().ok_or("`env` must be a table")?;
            for (k, v) in table {
                let ok_name = k.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
                    && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
                if !ok_name {
                    return Err(format!("env name {k:?} isn't a shell name"));
                }
                let v = v
                    .as_str()
                    .ok_or_else(|| format!("env {k} must be a string"))?;
                let value = match secret_ref(v) {
                    Some(n) if atlas_keystore::valid_name(n) => EnvValue::Secret(n.to_owned()),
                    Some(_) => return Err(format!("env {k} names a key that isn't valid")),
                    None if v.contains("{secret:") => {
                        return Err(format!(
                            "env {k}: a key must be the whole value, \"{{secret:<name>}}\""
                        ));
                    }
                    None => EnvValue::Plain(v.to_owned()),
                };
                env.insert(k.clone(), value);
            }
        }
        Kind::Hub(HubCommand { command, args, env })
    };
    Ok(Some(Server {
        name: name.to_owned(),
        kind,
        tools,
        machines,
        description,
    }))
}

/// The hub and remote servers in `mcp.toml`'s bytes, and a sentence per entry skipped.
#[must_use]
pub fn parse(bytes: &[u8]) -> (Vec<Server>, Vec<String>) {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return (Vec::new(), vec!["mcp.toml isn't UTF-8".to_owned()]);
    };
    let doc: toml::Table = match toml::from_str(text) {
        Ok(d) => d,
        Err(e) => return (Vec::new(), vec![format!("mcp.toml isn't valid TOML: {e}")]),
    };
    let Some(servers) = doc.get("servers").and_then(toml::Value::as_table) else {
        return (Vec::new(), Vec::new());
    };
    let mut out = Vec::new();
    let mut problems = Vec::new();
    for (name, v) in servers {
        let Some(t) = v.as_table() else {
            problems.push(format!("{name}: must be a table"));
            continue;
        };
        match server(name, t) {
            Ok(Some(s)) => out.push(s),
            Ok(None) => {}
            Err(e) => problems.push(format!("{name}: {e}")),
        }
    }
    (out, problems)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_and_hub_entries_load_and_local_ones_are_left_to_atlasd() {
        let (servers, problems) = parse(
            br#"
version = 1
[servers.files]
kind = "local"
command = "files-mcp"

[servers.search]
kind = "remote"
url = "https://mcp.example.com/mcp"
key = "search"
tools = ["search"]
machines = ["Laptop"]

[servers.notes]
kind = "remote"
url = "http://127.0.0.1:9000/mcp"
key = "notes"
header = "X-Api-Key"

[servers.github]
kind = "hub"
command = "/usr/bin/github-mcp"
args = ["stdio"]
env = { TOKEN = "{secret:github}", MODE = "read" }
"#,
        );
        assert_eq!(problems, Vec::<String>::new());
        let names: Vec<_> = servers.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["github", "notes", "search"]);
        let search = &servers[2];
        assert!(search.allows_tool("search") && !search.allows_tool("delete"));
        assert!(search.allows_machine("laptop") && !search.allows_machine("desk"));
        assert_eq!(search.key_names(), ["search"]);
        assert!(
            matches!(&servers[1].kind, Kind::Remote(r) if r.header == KeyHeader::Named("X-Api-Key".into()))
        );
        assert_eq!(servers[0].key_names(), ["github"]);
    }

    #[test]
    fn unsafe_entries_are_skipped_with_a_reason() {
        let (servers, problems) = parse(
            br#"
[servers.a]
kind = "remote"
url = "http://example.com/mcp"
[servers.b]
kind = "remote"
url = "https://user:pw@example.com/"
[servers.c]
kind = "hub"
command = "x"
args = ["--token={secret:t}"]
[servers.d]
kind = "hub"
command = "x"
env = { T = "Bearer {secret:t}" }
[servers.e]
kind = "remote"
url = "https://example.com/?k={secret:t}"
[servers.f]
kind = "remote"
url = "https://example.com/"
header = "Host"
[servers.g]
kind = "remote"
url = "https://example.com/"
surprise = 1
[servers.ok]
kind = "remote"
url = "https://example.com/"
"#,
        );
        assert_eq!(servers.len(), 1);
        assert_eq!(problems.len(), 7, "{problems:?}");
    }
}
