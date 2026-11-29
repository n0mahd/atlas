//! MCP servers, listed once in the knowledge repo's `mcp.toml` (phase 4, slice 1).
//!
//! ```toml
//! version = 1
//! [servers.cua-driver]
//! kind = "local"                          # slice 1: only local (stdio) servers
//! command = "~/.local/bin/cua-driver"
//! args = ["mcp"]
//! env = { CUA_TELEMETRY_ENABLED = "0" }
//! requires = ["~/.local/bin/cua-driver"]  # skipped on machines missing a path
//! harnesses = { only = ["claude-code", "codex"] }  # or { except = [...] }
//! description = "Desktop automation"
//! ```
//!
//! A local server starts on a machine only because it arrived in a signed update
//! (decision 0009): the pinned knowledge tree carries this file. Each server is checked on
//! its own, so one bad entry is reported and skipped while the rest still apply. Parsing
//! the TOML happens in the adapters (atlas-fs); this module holds the shapes and the rules.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use super::secret::{REFUSAL, key_like_name, looks_secret, secret_env, secret_in_args};
use crate::kernel::{HarnessKind, Slug};

/// The file's path inside the knowledge repo.
pub const MCP_FILE: &str = "mcp.toml";

/// The largest `mcp.toml` Atlas reads, on the hub's check before sending and on every
/// machine alike, so a machine never runs servers the owner wasn't shown.
pub const MCP_MAX_BYTES: u64 = 256 * 1024;

/// The only `version` this Atlas reads.
pub const MCP_VERSION: i64 = 1;

/// Where a server runs. Only `local` is handled until the gateway arrives.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum McpKind {
    /// A stdio server each machine starts itself.
    Local,
    /// A server the hub runs behind its gateway.
    Hub,
    /// A remote server reached through the gateway.
    Remote,
}

/// Which harnesses get a server.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HarnessFilter {
    Only(BTreeSet<HarnessKind>),
    Except(BTreeSet<HarnessKind>),
}

/// One `[servers.<name>]` table, as written.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct McpServerDef {
    pub kind: McpKind,
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// Paths that must exist on a machine for the server to be set up there.
    #[serde(default)]
    pub requires: Vec<String>,
    pub harnesses: Option<HarnessFilter>,
    pub description: Option<String>,
}

/// A checked local server. Paths may still start with `~/` or `$HOME/`; see
/// [`expand_home`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalServer {
    pub name: Slug,
    pub command: String,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub requires: Vec<String>,
    pub harnesses: Option<HarnessFilter>,
    pub description: Option<String>,
}

/// Why one server was skipped.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum McpError {
    #[error("kind = \"{0}\" arrives with the gateway; only local servers are set up for now")]
    NotYet(&'static str),
    #[error("{0}")]
    Invalid(String),
    /// A value looks like a key or token. Names the field (an env name, "an argument"),
    /// never the value.
    #[error("{0}: {REFUSAL}")]
    Secret(String),
}

impl McpKind {
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Hub => "hub",
            Self::Remote => "remote",
        }
    }
}

/// Whether any `/`- or `=`-separated part of a value is `..`.
fn climbs(value: &str) -> bool {
    pieces(value).any(|piece| piece.split(['/', '\\']).any(|p| p == ".."))
}

/// What a value is cut into to find the paths in it: whitespace, `=`, `:`, `;`, `,` and
/// quotes, so `--root=~/x`, `PYTHONPATH=~/a:~/b` and `sh -c "exec ~/x"` each give `~/x`.
fn pieces(value: &str) -> impl Iterator<Item = &str> {
    value
        .split(|c: char| c.is_whitespace() || "=:;,\"'`()".contains(c))
        .filter(|p| !p.is_empty())
}

/// Text an agent fills in when it starts a server (`${VAR}`, `{env:VAR}`, `{file:path}`):
/// what would run then isn't what the owner was shown.
fn filled_in(value: &str) -> bool {
    value.contains("${") || value.contains("{env:") || value.contains("{file:")
}

fn is_env_name(k: &str) -> bool {
    let mut chars = k.chars();
    k.len() <= 128
        && chars
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

impl LocalServer {
    /// Checks one server.
    ///
    /// # Errors
    /// The name isn't a slug, the kind isn't `local`, a value is empty or holds a NUL or
    /// a `{secret:...}` reference, an env name isn't a shell name, or a `requires` path
    /// isn't absolute or under the home.
    pub fn new(name: &str, def: McpServerDef) -> Result<Self, McpError> {
        // Errors name the field, never what it holds: a value may be a key.
        let name = Slug::new(name).map_err(|_| {
            McpError::Invalid(
                "its name must be lowercase a-z, 0-9 and single hyphens, up to 64 characters"
                    .to_owned(),
            )
        })?;
        if looks_secret(name.as_str()) {
            return Err(McpError::Secret("its name".to_owned()));
        }
        if def.kind != McpKind::Local {
            return Err(McpError::NotYet(def.kind.id()));
        }
        if def.command.trim().is_empty() {
            return Err(McpError::Invalid("`command` is empty".to_owned()));
        }
        // A command is a name looked up on the machine's PATH or a path written in full,
        // never one relative to wherever the agent happens to start it.
        if def.command.contains('/')
            && !(def.command.starts_with('/')
                || def.command.starts_with("~/")
                || def.command.starts_with("$HOME/"))
        {
            return Err(McpError::Invalid(
                "`command` must be a name on the machine's PATH or a full path (/…, ~/… or $HOME/…)"
                    .to_owned(),
            ));
        }
        // Env names first: a name that is itself key-like must not be quoted below.
        if def.env.keys().any(|k| !is_env_name(k)) {
            return Err(McpError::Invalid(
                "an env name must be letters, digits and _, not starting with a digit, up to 128 characters"
                    .to_owned(),
            ));
        }
        if def.env.keys().any(|k| key_like_name(k)) {
            return Err(McpError::Secret("an env name".to_owned()));
        }
        if looks_secret(&def.command) {
            return Err(McpError::Secret("its command".to_owned()));
        }
        if secret_in_args(&def.args) {
            return Err(McpError::Secret("an argument".to_owned()));
        }
        if let Some((k, _)) = def.env.iter().find(|(k, v)| secret_env(k, v)) {
            return Err(McpError::Secret(format!("env {k}")));
        }
        if def.requires.iter().any(|r| looks_secret(r)) {
            return Err(McpError::Secret("a requires path".to_owned()));
        }
        if def.description.as_deref().is_some_and(looks_secret) {
            return Err(McpError::Secret("its description".to_owned()));
        }
        let all = std::iter::once(&def.command)
            .chain(&def.args)
            .chain(def.env.values())
            .chain(&def.requires);
        if all.clone().any(|s| s.contains('\0')) {
            return Err(McpError::Invalid(
                "a value holds a NUL character".to_owned(),
            ));
        }
        if std::iter::once(&def.command)
            .chain(&def.args)
            .chain(def.env.values())
            .any(|v| filled_in(v))
        {
            return Err(McpError::Invalid(
                "a value uses `${…}`, `{env:…}` or `{file:…}`, which the agent fills in when it starts the server; write the value out in full".to_owned(),
            ));
        }
        // A path that climbs with `..` could end anywhere; only paths written out in full.
        if all.into_iter().any(|s| climbs(s)) {
            return Err(McpError::Invalid(
                "a path holds a `..` part; write the path out in full".to_owned(),
            ));
        }
        if def
            .requires
            .iter()
            .any(|r| !(r.starts_with('/') || r.starts_with("~/") || r.starts_with("$HOME/")))
        {
            return Err(McpError::Invalid(
                "a requires path must be absolute or start with ~/ or $HOME/".to_owned(),
            ));
        }
        Ok(Self {
            name,
            command: def.command,
            args: def.args,
            env: def.env,
            requires: def.requires,
            harnesses: def.harnesses,
            description: def.description,
        })
    }

    /// Whether `kind` should get this server.
    #[must_use]
    pub fn wants(&self, kind: HarnessKind) -> bool {
        match &self.harnesses {
            None => true,
            Some(HarnessFilter::Only(l)) => l.contains(&kind),
            Some(HarnessFilter::Except(l)) => !l.contains(&kind),
        }
    }
}

/// What MCP servers may not run from: every path named anywhere in the command, the
/// arguments and the env values, once expanded with `home`, for a caller to test against
/// the repo folders it knows. `--root=~/x`, `PYTHONPATH=~/a:~/b` and `sh -c "exec ~/x"`
/// all count. A command named on the PATH can't be followed this way.
#[must_use]
pub fn paths_named(server: &LocalServer, home: &str) -> Vec<String> {
    paths_in(
        std::iter::once(&server.command)
            .chain(&server.args)
            .chain(server.env.values())
            .map(String::as_str),
        home,
    )
}

/// [`paths_named`] for values not yet checked as a server (the hub's review of a file).
#[must_use]
pub fn paths_in<'v>(values: impl IntoIterator<Item = &'v str>, home: &str) -> Vec<String> {
    values
        .into_iter()
        .flat_map(pieces)
        .map(|v| expand_home(v, home))
        .filter(|v| v.starts_with('/'))
        .collect()
}

/// `~/rest` or `$HOME/rest` (or exactly `~` / `$HOME`) with the login's home put in front.
/// Nothing else is expanded.
#[must_use]
pub fn expand_home(value: &str, home: &str) -> String {
    let home = home.trim_end_matches('/');
    for prefix in ["~", "$HOME"] {
        if value == prefix {
            return home.to_owned();
        }
        if let Some(rest) = value.strip_prefix(prefix).and_then(|r| r.strip_prefix('/')) {
            return format!("{home}/{rest}");
        }
    }
    value.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn def(command: &str) -> McpServerDef {
        McpServerDef {
            kind: McpKind::Local,
            command: command.to_owned(),
            args: Vec::new(),
            env: BTreeMap::new(),
            requires: Vec::new(),
            harnesses: None,
            description: None,
        }
    }

    #[test]
    fn only_a_leading_home_is_expanded() {
        let h = "/home/u";
        assert_eq!(expand_home("~/.local/bin/x", h), "/home/u/.local/bin/x");
        assert_eq!(expand_home("$HOME/bin", h), "/home/u/bin");
        assert_eq!(expand_home("~", h), "/home/u");
        assert_eq!(expand_home("~other/x", h), "~other/x");
        assert_eq!(expand_home("$HOMEDIR/x", h), "$HOMEDIR/x");
        assert_eq!(expand_home("a/~/b", h), "a/~/b");
        assert_eq!(expand_home("--dir=~/x", h), "--dir=~/x");
    }

    #[test]
    fn secrets_and_other_kinds_are_refused() {
        let mut d = def("x");
        d.env.insert("KEY".into(), "{secret:api}".into());
        assert_eq!(
            LocalServer::new("x", d),
            Err(McpError::Secret("env KEY".to_owned()))
        );
        // A made-up key shaped as a valid name is refused by field, not quoted.
        assert_eq!(
            LocalServer::new("k3j4h5g6f7d8s9a0q1w2e3r4", def("x")),
            Err(McpError::Secret("its name".to_owned()))
        );
        let mut d = def("x");
        d.kind = McpKind::Hub;
        assert!(
            LocalServer::new("x", d)
                .unwrap_err()
                .to_string()
                .contains("arrives with the gateway")
        );
    }

    #[test]
    fn names_env_and_requires_are_checked() {
        assert!(LocalServer::new("Bad Name", def("x")).is_err());
        assert!(LocalServer::new("x", def(" ")).is_err());
        let mut d = def("x");
        d.env.insert("1X".into(), "v".into());
        assert!(LocalServer::new("x", d).is_err());
        let mut d = def("x");
        d.requires.push("bin/x".into());
        assert!(LocalServer::new("x", d).is_err());
        let mut d = def("x");
        d.requires.push("$HOME/bin/x".into());
        assert!(LocalServer::new("x", d).is_ok());
    }

    #[test]
    fn refusals_name_the_field_never_the_value() {
        // Made up; shaped like a pasted base64 key.
        let pasted = "QWxhZGRpbjpvcGVuIHNlc2FtZQ";
        let mut d = def("x");
        d.env.insert(pasted.into(), String::new());
        let e = LocalServer::new("x", d).unwrap_err().to_string();
        assert!(e.starts_with("an env name: This looks like a key"), "{e}");
        let mut d = def("x");
        d.requires.push(format!("bin/{pasted}"));
        let e = LocalServer::new("x", d).unwrap_err().to_string();
        assert!(!e.contains(pasted), "{e}");
        let e = LocalServer::new(pasted, def("x")).unwrap_err().to_string();
        assert!(!e.contains(pasted), "{e}");
        let mut d = def("x");
        d.env.insert(format!("{pasted}=="), String::new());
        let e = LocalServer::new("x", d).unwrap_err().to_string();
        assert!(!e.contains(pasted), "{e}");
    }

    #[test]
    fn a_command_is_a_name_or_a_full_path() {
        for c in ["mcp/server.sh", "./server.sh", "node_modules/.bin/x"] {
            assert!(LocalServer::new("x", def(c)).is_err(), "{c}");
        }
        for c in ["npx", "/usr/bin/x", "~/bin/x", "$HOME/bin/x"] {
            assert!(LocalServer::new("x", def(c)).is_ok(), "{c}");
        }
    }

    #[test]
    fn paths_that_climb_are_refused() {
        for v in ["~/a/../Knowledge/x.sh", "..", "--root=../x", "a/.."] {
            let mut d = def("x");
            d.args.push(v.into());
            assert!(LocalServer::new("x", d).is_err(), "{v}");
        }
        assert!(LocalServer::new("x", def("~/.local/bin/x..y")).is_ok());
        let mut d = def("sh");
        d.args = vec!["-c".into(), "exec ~/a/../b".into()];
        assert!(LocalServer::new("x", d).is_err());
    }

    #[test]
    fn values_an_agent_fills_in_are_refused() {
        for v in [
            "${HOME}/x.js",
            "{env:HOME}/x.js",
            "{file:~/k}",
            "--root=${X}",
        ] {
            let mut d = def("node");
            d.args.push(v.into());
            assert!(LocalServer::new("x", d).is_err(), "{v}");
            let mut d = def("node");
            d.env.insert("NODE_OPTIONS".into(), v.into());
            assert!(LocalServer::new("x", d).is_err(), "{v}");
        }
        assert!(LocalServer::new("x", def("${HOME}/bin/x")).is_err());
    }

    #[test]
    fn every_path_in_args_and_env_is_named() {
        let mut d = def("sh");
        d.args = vec!["-c".into(), "exec ~/K/x --root=$HOME/a".into()];
        d.env.insert("PYTHONPATH".into(), "~/p:/opt/q".into());
        d.env
            .insert("NODE_OPTIONS".into(), "--require '~/r.js'".into());
        let s = LocalServer::new("x", d).unwrap();
        let got = paths_named(&s, "/home/u");
        for want in [
            "/home/u/K/x",
            "/home/u/a",
            "/home/u/p",
            "/opt/q",
            "/home/u/r.js",
        ] {
            assert!(got.iter().any(|p| p == want), "{want}: {got:?}");
        }
    }

    #[test]
    fn harness_filters() {
        let mut d = def("x");
        d.harnesses = Some(HarnessFilter::Except(BTreeSet::from([HarnessKind::Pi])));
        let s = LocalServer::new("x", d).unwrap();
        assert!(s.wants(HarnessKind::Codex) && !s.wants(HarnessKind::Pi));
    }
}
