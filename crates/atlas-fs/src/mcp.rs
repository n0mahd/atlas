//! Reads `mcp.toml` (the shapes and rules are `atlas_core::catalog::mcp`'s). Shared by the
//! hub's catalog and atlasd, so both judge a server the same way.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use atlas_core::catalog::mcp::{LocalServer, MCP_VERSION, McpError, McpServerDef};
use atlas_core::catalog::secret::looks_secret;

/// Puts `…` in place of every value of `table` (strings, numbers and dates), every quoted
/// part that isn't a plain field name, and every secret-looking word in a parser's message,
/// so a problem never repeats what the file holds: the toml crate's messages can quote the
/// value they choked on.
fn scrub(message: &str, table: &toml::Value) -> String {
    fn scalars(v: &toml::Value, out: &mut Vec<String>) {
        match v {
            toml::Value::String(s) => out.push(s.clone()),
            toml::Value::Integer(i) => out.push(i.to_string()),
            toml::Value::Float(f) => out.extend([f.to_string(), v.to_string()]),
            toml::Value::Datetime(d) => out.push(d.to_string()),
            toml::Value::Boolean(_) => {}
            toml::Value::Array(a) => a.iter().for_each(|x| scalars(x, out)),
            toml::Value::Table(t) => t.values().for_each(|x| scalars(x, out)),
        }
    }
    let mut values = Vec::new();
    scalars(table, &mut values);
    // Longest first, so a value inside another is replaced as part of the longer one.
    values.sort_by_key(|v| std::cmp::Reverse(v.len()));
    let mut out = message.to_owned();
    for v in values.iter().filter(|v| v.len() >= 3) {
        out = out.replace(v.as_str(), "…");
    }
    // Inside backticks only a field name stays (`argz`, `command`).
    let out: String = out
        .split('`')
        .enumerate()
        .map(|(i, part)| {
            let field = !part.is_empty()
                && part.len() <= 32
                && part.chars().all(|c| c.is_ascii_lowercase() || c == '_');
            if i % 2 == 1 && !field && part != "…" {
                "…"
            } else {
                part
            }
        })
        .collect::<Vec<_>>()
        .join("`");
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

/// Where the file stops being TOML, without the text there (it may be a key).
fn at_line(text: &str, span: Option<std::ops::Range<usize>>) -> String {
    let at = span.map_or(0, |s| s.start).min(text.len());
    let before = &text[..text.floor_char_boundary(at)];
    let line = before.matches('\n').count() + 1;
    let column = before.rsplit('\n').next().map_or(0, |l| l.chars().count()) + 1;
    format!("not valid TOML at line {line}, column {column}")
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
        toml::from_str(text).map_err(|e| McpFileError(at_line(text, e.span())))?;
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
                    McpError::Invalid(m) => scrub(&m, value),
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

/// The folders a server may not run files from, as the hub knows them: its own checkout,
/// the knowledge folder by its usual name, and where atlasd keeps its copies on a machine.
#[must_use]
pub fn repo_roots(sources: &crate::Sources) -> Vec<PathBuf> {
    vec![
        sources.knowledge.clone(),
        sources.home.join("Knowledge"),
        sources.home.join(".local/share/atlas/sources"),
    ]
}

/// Whether any of `paths` lies in one of `roots`. Case doesn't count (a file system may not
/// tell `Knowledge` from `knowledge`), and links are followed as far as a path exists, so
/// a link elsewhere that leads into a root counts as inside it.
#[must_use]
pub fn runs_from(paths: &[String], roots: &[PathBuf]) -> bool {
    let roots: Vec<String> = roots
        .iter()
        .flat_map(|r| [folded(r), folded(&resolved(r))])
        .collect();
    paths.iter().any(|p| {
        let p = Path::new(p);
        [folded(p), folded(&resolved(p))].iter().any(|p| {
            roots
                .iter()
                .any(|r| p == r || p.starts_with(&format!("{r}/")))
        })
    })
}

/// `path` with its longest existing part resolved (links followed) and the rest kept.
fn resolved(path: &Path) -> PathBuf {
    let mut rest = Vec::new();
    let mut at = path;
    loop {
        if let Ok(real) = std::fs::canonicalize(at) {
            return rest.iter().rev().fold(real, |p, part| p.join(part));
        }
        match (at.file_name(), at.parent()) {
            (Some(name), Some(parent)) => {
                rest.push(name);
                at = parent;
            }
            _ => return path.to_path_buf(),
        }
    }
}

/// A path written one way: `.` and repeated `/` dropped, no trailing `/`, lower case.
fn folded(path: &Path) -> String {
    let p: PathBuf = path.components().collect();
    p.to_string_lossy().to_lowercase()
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
        assert!(msg("Bad_Name").contains("its name must be lowercase"));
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
        assert!(e.starts_with("not valid TOML at line 2, column"), "{e}");
    }

    #[test]
    fn numbers_are_never_repeated_and_count_as_keys_under_a_credential_name() {
        // Made-up numbers in places a password or PIN would go.
        let text = "version = 1\n[servers.a]\nkind = \"local\"\ncommand = \"x\"\nenv = { DB_PASSWORD = 48213977 }\n\n[servers.b]\nkind = \"local\"\ncommand = \"x\"\nargs = [\"--pin\", 731904]\n\n[servers.c]\nkind = \"local\"\ncommand = \"x\"\ntimeout = 2026-11-29T10:00:00Z\n";
        let list = parse_mcp(text).unwrap();
        assert_eq!(list.problems.len(), 3, "{:?}", list.problems);
        for (_, message) in &list.problems {
            for v in ["48213977", "731904", "2026-11-29"] {
                assert!(!message.contains(v), "{message}");
            }
        }
        assert!(holds_key(
            "version = 1\n[servers.a]\ncommand = \"x\"\nenv = { DB_PASSWORD = 48213977 }\n"
        ));
        assert!(holds_key(
            "version = 1\n[servers.a]\ncommand = \"x\"\nargs = [\"--password\", 48213977]\n"
        ));
        assert!(!holds_key(
            "version = 1\n[servers.a]\ncommand = \"x\"\nargs = [\"--port\", 9222]\n"
        ));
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

/// Whether `mcp.toml`'s text holds anything that looks like a key or token, in any server
/// (gateway kinds and broken ones included) or anywhere else in the file. A file that isn't
/// TOML is judged line by line.
#[must_use]
pub fn holds_key(text: &str) -> bool {
    use atlas_core::catalog::secret::{secret_env, secret_in_args, secret_name};
    /// A string or a number as text (a PIN or password can be written as a number).
    fn plain(v: &toml::Value) -> Option<String> {
        match v {
            toml::Value::String(s) => Some(s.clone()),
            toml::Value::Integer(_) | toml::Value::Float(_) => Some(v.to_string()),
            _ => None,
        }
    }
    fn walk(v: &toml::Value) -> bool {
        match v {
            toml::Value::String(s) => looks_secret(s),
            toml::Value::Array(a) => {
                let args: Vec<String> = a.iter().filter_map(plain).collect();
                secret_in_args(&args) || a.iter().any(walk)
            }
            toml::Value::Table(t) => t.iter().any(|(k, v)| {
                looks_secret(k)
                    || v.as_str().is_some_and(|s| secret_env(k, s))
                    || (v.is_integer() || v.is_float()) && secret_name(k)
                    || walk(v)
            }),
            _ => false,
        }
    }
    match toml::from_str::<toml::Table>(text) {
        Ok(t) => walk(&toml::Value::Table(t)),
        Err(_) => text.lines().any(looks_secret),
    }
}

// ---------------------------------------------------------------- servers outside Atlas

/// A server an agent on this machine has in its own config, that Atlas didn't write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutsideServer {
    pub kind: atlas_core::kernel::HarnessKind,
    /// The file it was found in, with the home as `~`.
    pub file: String,
    pub found: atlas_harness::mcp::Found,
}

/// Bigger agent config files are skipped (Claude Code's `~/.claude.json` grows with use).
const MAX_AGENT_FILE: u64 = 16 * 1024 * 1024;

/// Every MCP server the agents of the login at `home` have in their own configs, leaving
/// out the ones Atlas wrote. Read only; a missing or unreadable file gives none.
#[must_use]
pub fn scan_outside(home: &std::path::Path) -> Vec<OutsideServer> {
    let mut out = Vec::new();
    for (kind, rel) in atlas_harness::mcp::OUTSIDE_FILES {
        let path = home.join(rel);
        let small =
            std::fs::metadata(&path).is_ok_and(|m| m.is_file() && m.len() <= MAX_AGENT_FILE);
        let Some(bytes) = small.then(|| std::fs::read(&path).ok()).flatten() else {
            continue;
        };
        for found in atlas_harness::mcp::outside_servers(kind, rel, &bytes) {
            out.push(OutsideServer {
                kind,
                file: format!("~/{rel}"),
                found,
            });
        }
    }
    out
}

// ---------------------------------------------------------------- editing mcp.toml

/// One server as the MCP page's form gives it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServerInput {
    pub description: String,
    pub command: String,
    pub args: Vec<String>,
    pub env: std::collections::BTreeMap<String, String>,
    pub requires: Vec<String>,
    pub harnesses: Option<atlas_core::catalog::mcp::HarnessFilter>,
}

/// Why an edit of `mcp.toml` was refused, in the owner's words. Never holds a value.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct EditRefused(pub String);

fn filter_item(f: &atlas_core::catalog::mcp::HarnessFilter) -> toml_edit::Item {
    use atlas_core::catalog::mcp::HarnessFilter;
    let (key, list) = match f {
        HarnessFilter::Only(l) => ("only", l),
        HarnessFilter::Except(l) => ("except", l),
    };
    let arr: toml_edit::Array = list.iter().map(|k| k.id()).collect();
    let mut t = toml_edit::InlineTable::new();
    t.insert(key, arr.into());
    toml_edit::value(t)
}

fn server_table(input: &ServerInput) -> toml_edit::Table {
    use toml_edit::{Array, InlineTable, value};
    let mut t = toml_edit::Table::new();
    if !input.description.is_empty() {
        t.insert("description", value(input.description.as_str()));
    }
    t.insert("kind", value("local"));
    t.insert("command", value(input.command.as_str()));
    if !input.args.is_empty() {
        let a: Array = input.args.iter().map(String::as_str).collect();
        t.insert("args", value(a));
    }
    if !input.env.is_empty() {
        let mut e = InlineTable::new();
        for (k, v) in &input.env {
            e.insert(k, v.as_str().into());
        }
        t.insert("env", value(e));
    }
    if !input.requires.is_empty() {
        let a: Array = input.requires.iter().map(String::as_str).collect();
        t.insert("requires", value(a));
    }
    if let Some(f) = &input.harnesses {
        t.insert("harnesses", filter_item(f));
    }
    t
}

/// Checks one server as atlasd will, before anything is written.
///
/// # Errors
/// The name isn't a slug, a value looks like a key, or the server is otherwise invalid.
pub fn check_server(name: &str, input: &ServerInput) -> Result<(), EditRefused> {
    let def = McpServerDef {
        kind: atlas_core::catalog::mcp::McpKind::Local,
        command: input.command.clone(),
        args: input.args.clone(),
        env: input.env.clone(),
        requires: input.requires.clone(),
        harnesses: input.harnesses.clone(),
        description: (!input.description.is_empty()).then(|| input.description.clone()),
    };
    LocalServer::new(name, def)
        .map(|_| ())
        .map_err(|e| match e {
            McpError::Secret(_) => EditRefused(atlas_core::catalog::secret::REFUSAL.to_owned()),
            other => EditRefused(format!("{}: {other}", shown_name(name))),
        })
}

fn doc_of(text: &str) -> Result<toml_edit::DocumentMut, EditRefused> {
    let text = if text.trim().is_empty() {
        "version = 1\n"
    } else {
        text
    };
    text.parse::<toml_edit::DocumentMut>().map_err(|e| {
        EditRefused(format!(
            "mcp.toml isn't valid TOML, so Atlas won't change it: {}",
            at_line(text, e.span())
        ))
    })
}

/// `text` with server `name` set to `input` (added at the end, or replaced in place), and
/// `old` removed when the server was renamed. Comments elsewhere stay.
///
/// # Errors
/// The server is refused by [`check_server`], or `text` isn't TOML Atlas can edit.
pub fn set_server(
    text: &str,
    old: Option<&str>,
    name: &str,
    input: &ServerInput,
) -> Result<String, EditRefused> {
    check_server(name, input)?;
    let mut doc = doc_of(text)?;
    if doc.get("servers").is_none() {
        let mut t = toml_edit::Table::new();
        t.set_implicit(true);
        doc.insert("servers", toml_edit::Item::Table(t));
    }
    let servers = doc
        .get_mut("servers")
        .and_then(toml_edit::Item::as_table_mut)
        .ok_or_else(|| {
            EditRefused("`servers` in mcp.toml isn't a table, so Atlas won't change it.".to_owned())
        })?;
    if old != Some(name) && servers.contains_key(name) {
        return Err(EditRefused(format!(
            "A server named {name} is already in mcp.toml."
        )));
    }
    let mut table = server_table(input);
    let at = old
        .and_then(|o| servers.get(o))
        .and_then(toml_edit::Item::as_table)
        .map(|t| (t.position(), t.decor().clone()));
    if let Some(o) = old {
        servers.remove(o);
    }
    if let Some((position, decor)) = at {
        table.set_position(position);
        *table.decor_mut() = decor;
    }
    servers.insert(name, toml_edit::Item::Table(table));
    let out = doc.to_string();
    // The whole file must still read as atlasd reads it, with this server valid.
    let list =
        parse_mcp(&out).map_err(|e| EditRefused(format!("mcp.toml wouldn't be valid: {e}")))?;
    if !list.servers.iter().any(|s| s.name.as_str() == name) {
        return Err(EditRefused(format!(
            "{name} wouldn't be valid in mcp.toml."
        )));
    }
    Ok(out)
}

/// `text` without server `name`.
///
/// # Errors
/// `text` isn't TOML Atlas can edit, or has no such server.
pub fn remove_server(text: &str, name: &str) -> Result<String, EditRefused> {
    let mut doc = doc_of(text)?;
    let removed = doc
        .get_mut("servers")
        .and_then(toml_edit::Item::as_table_mut)
        .and_then(|s| s.remove(name));
    if removed.is_none() {
        return Err(EditRefused(format!(
            "mcp.toml has no server named {}.",
            shown_name(name)
        )));
    }
    Ok(doc.to_string())
}

#[cfg(test)]
mod edit_tests {
    use super::*;

    fn input(command: &str) -> ServerInput {
        ServerInput {
            command: command.to_owned(),
            ..ServerInput::default()
        }
    }

    #[test]
    fn set_adds_replaces_renames_and_keeps_comments() {
        let start = "# My servers\nversion = 1\n\n# the browser\n[servers.browser]\nkind = \"local\"\ncommand = \"npx\"\n";
        let mut i = input("node");
        i.args = vec!["server.js".into()];
        i.env.insert("LEVEL".into(), "info".into());
        let added = set_server(start, None, "notes", &i).unwrap();
        assert!(added.starts_with("# My servers\n"), "{added}");
        assert!(added.contains("[servers.notes]\nkind = \"local\"\ncommand = \"node\"\nargs = [\"server.js\"]\nenv = { LEVEL = \"info\" }\n"), "{added}");
        let edited = set_server(&added, Some("browser"), "web", &input("npx")).unwrap();
        assert!(edited.contains("# the browser\n[servers.web]"), "{edited}");
        assert!(!edited.contains("servers.browser"), "{edited}");
        assert_eq!(
            set_server(&edited, None, "web", &input("x")).unwrap_err().0,
            "A server named web is already in mcp.toml."
        );
        let removed = remove_server(&edited, "notes").unwrap();
        assert!(!removed.contains("notes"), "{removed}");
        assert!(
            set_server("", None, "a", &input("a"))
                .unwrap()
                .starts_with("version = 1\n")
        );
    }

    #[test]
    fn a_key_is_refused_with_the_plain_sentence_and_never_repeated() {
        // Made up; not a real credential.
        let fake = "ghp_000000000000000000000000000000000000";
        let mut i = input("gh");
        i.env.insert("GITHUB_TOKEN".into(), fake.into());
        let e = set_server("version = 1\n", None, "gh", &i).unwrap_err();
        assert_eq!(
            e.0,
            "This looks like a key or token. Atlas doesn't hold keys yet, so it can't go in mcp.toml."
        );
        let mut i = input("gh");
        i.args = vec!["--token".into(), "abc123".into()];
        assert!(
            set_server("version = 1\n", None, "gh", &i)
                .unwrap_err()
                .0
                .starts_with("This looks like a key")
        );
        let i = input(fake);
        assert!(
            !set_server("version = 1\n", None, "gh", &i)
                .unwrap_err()
                .0
                .contains(fake)
        );
    }
}

#[cfg(test)]
mod roots_tests {
    use super::*;

    #[test]
    fn case_and_links_dont_hide_a_root() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("Knowledge");
        std::fs::create_dir_all(root.join("bin")).unwrap();
        std::fs::create_dir_all(t.path().join("elsewhere")).unwrap();
        std::os::unix::fs::symlink(&root, t.path().join("elsewhere/k")).unwrap();
        let roots = vec![root.clone()];
        let at = |p: &str| vec![t.path().join(p).to_string_lossy().into_owned()];
        assert!(runs_from(&at("Knowledge/bin/x.js"), &roots));
        assert!(runs_from(&at("knowledge/bin/x.js"), &roots));
        assert!(runs_from(&at("KNOWLEDGE/./bin//x.js"), &roots));
        assert!(runs_from(&at("elsewhere/k/bin/x.js"), &roots));
        assert!(runs_from(&at("Knowledge"), &roots));
        assert!(!runs_from(&at("Knowledge-old/x.js"), &roots));
        assert!(!runs_from(&at("elsewhere/x.js"), &roots));
    }
}
