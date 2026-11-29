//! MCP servers in an update: each one in `mcp.toml` that is new or changed runs by itself
//! on every machine, so the owner sees it before signing, like a hook. A removed server
//! needs no look.
//!
//! Values that look like keys are never shown: an env value or argument that
//! `atlas_core::catalog::secret` flags reads as `••••`, and fields Atlas doesn't know are
//! named, not shown. Such a server is refused by every machine anyway.

use std::path::Path;

use atlas_core::catalog::MCP_FILE;
use atlas_core::catalog::mcp::{MCP_MAX_BYTES, expand_home};
use atlas_core::catalog::secret::{HIDDEN, looks_secret, mask_args, secret_env};
use atlas_fs::Sources;
use atlas_git::Repo;

use super::{DiffLine, LINK, is_link, line_diff};

/// Where atlasd keeps its copy of the knowledge repo on a machine, under the home.
const MACHINE_COPY: &str = ".local/share/atlas/sources/knowledge";

/// A server that is new or changed in this update.
#[derive(Clone, Debug, Default)]
pub(crate) struct McpChange {
    pub name: String,
    pub new: bool,
    pub description: String,
    /// New servers: what it runs and with what, as label and value.
    pub facts: Vec<(String, String)>,
    /// Changed servers: the change, one line per setting.
    pub diff: Vec<DiffLine>,
    /// Why machines will skip or refuse it, in words.
    pub notes: Vec<String>,
}

fn strings(v: Option<&toml::Value>) -> Vec<String> {
    v.and_then(toml::Value::as_array)
        .map_or_else(Vec::new, |a| {
            a.iter()
                .map(|x| x.as_str().map_or_else(|| x.to_string(), str::to_owned))
                .collect()
        })
}

fn text(v: Option<&toml::Value>) -> String {
    match v {
        Some(toml::Value::String(s)) => s.clone(),
        Some(other) => other.to_string(),
        None => String::new(),
    }
}

/// "Every agent", "Only codex, pi", "All except antigravity".
fn agents(v: Option<&toml::Value>) -> String {
    let Some(t) = v.and_then(toml::Value::as_table) else {
        return "Every agent".to_owned();
    };
    let list = |k: &str| strings(t.get(k)).join(", ");
    if t.contains_key("only") {
        format!("Only {}", list("only"))
    } else if t.contains_key("except") {
        format!("All except {}", list("except"))
    } else {
        "(not understood)".to_owned()
    }
}

/// The server's settings as label and value, secrets hidden, in a fixed order.
/// A value in quotes, with quotes, backslashes, line breaks and every control or
/// direction-changing character written as an escape, so what shows is what runs.
pub(crate) fn quoted(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for c in value.chars() {
        let bidi = matches!(c, '\u{200E}' | '\u{200F}' | '\u{061C}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}');
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() || bidi => {
                use std::fmt::Write as _;
                let _ = write!(out, "\\u{{{:04X}}}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Whether the agent fills the value in itself (`${VAR}`, `{env:…}`, `{file:…}`).
fn filled_in(value: &str) -> bool {
    value.contains("${") || value.contains("{env:") || value.contains("{file:")
}

/// A value as shown: quoted, and marked when the agent fills it in.
fn shown(value: &str) -> String {
    if filled_in(value) {
        format!("{} (filled in by the agent)", quoted(value))
    } else {
        quoted(value)
    }
}

fn facts(t: &toml::Table) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let kind = text(t.get("kind"));
    if kind != "local" {
        out.push(("Kind".to_owned(), kind));
    }
    out.push(("Runs".to_owned(), shown(&text(t.get("command")))));
    let args = mask_args(&strings(t.get("args")));
    if !args.is_empty() {
        let list: Vec<String> = args
            .iter()
            .map(|a| {
                if a.contains(HIDDEN) {
                    a.clone()
                } else {
                    shown(a)
                }
            })
            .collect();
        out.push(("Args".to_owned(), list.join(", ")));
    }
    if let Some(env) = t.get("env").and_then(toml::Value::as_table) {
        for (k, v) in env {
            let value = text(Some(v));
            let (name, value) = if secret_env(k, &value) {
                (
                    if looks_secret(k) {
                        HIDDEN.to_owned()
                    } else {
                        quoted(k)
                    },
                    HIDDEN.to_owned(),
                )
            } else {
                (quoted(k), shown(&value))
            };
            out.push(("Env".to_owned(), format!("{name} = {value}")));
        }
    }
    let needs = strings(t.get("requires"));
    if !needs.is_empty() {
        out.push(("Needs".to_owned(), needs.join(", ")));
    }
    out.push(("Agents".to_owned(), agents(t.get("harnesses"))));
    for key in t.keys() {
        let known = [
            "kind",
            "command",
            "args",
            "env",
            "requires",
            "harnesses",
            "description",
        ];
        if !known.contains(&key.as_str()) {
            out.push(("Also".to_owned(), format!("{key} (not shown)")));
        }
    }
    out
}

fn as_lines(f: &[(String, String)]) -> String {
    f.iter()
        .map(|(k, v)| format!("{}: {v}", k.to_lowercase()))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Servers in `mcp.toml` at `commit`: None when there is no such file; Err when it can't be
/// read (too large or git failed), which needs a look.
fn read_mcp(repo: &Repo, commit: &str) -> Result<Option<Vec<u8>>, String> {
    match repo.file_at(commit, MCP_FILE, MCP_MAX_BYTES) {
        Ok(found) => Ok(found),
        Err(atlas_git::GitError::TooLarge(_, size)) => Err(format!(
            "mcp.toml is {size} bytes, over the 256 KiB a machine reads, so your machines will refuse it."
        )),
        Err(e) => Err(format!(
            "mcp.toml couldn't be read here ({e}), so it can't be shown; check it before sending."
        )),
    }
}

fn servers(repo: &Repo, commit: &str) -> Option<toml::Table> {
    let bytes = read_mcp(repo, commit).ok()??;
    let table: toml::Table = toml::from_str(std::str::from_utf8(&bytes).ok()?).ok()?;
    match table.get("servers") {
        Some(toml::Value::Table(t)) => Some(t.clone()),
        _ => Some(toml::Table::new()),
    }
}

/// The path inside the repo that `value` names, read as a machine would (`~` is the home,
/// and atlasd's copy or the hub's own checkout is the repo).
fn in_repo(expanded: &str, sources: &Sources) -> Option<String> {
    let path = Path::new(expanded);
    let copies = [sources.knowledge.clone(), sources.home.join(MACHINE_COPY)];
    copies.iter().find_map(|root| {
        path.strip_prefix(root)
            .ok()
            .map(|rest| rest.to_string_lossy().into_owned())
    })
}

/// Whether the command or an argument reaches into the repo through a link at `commit`.
fn through_link(repo: &Repo, commit: &str, t: &toml::Table, sources: &Sources) -> bool {
    let home = sources.home.to_string_lossy();
    let mut values = vec![text(t.get("command"))];
    values.extend(strings(t.get("args")));
    values.iter().any(|v| {
        let expanded = expand_home(v, &home);
        let Some(rel) = in_repo(&expanded, sources) else {
            return false;
        };
        let mut at = String::new();
        rel.split('/').filter(|p| !p.is_empty()).any(|part| {
            if !at.is_empty() {
                at.push('/');
            }
            at.push_str(part);
            repo.mode_at(commit, &at).ok().flatten().as_deref() == Some(LINK)
        })
    })
}

/// The servers `head` adds or changes against `base` (none: every server is new).
pub(crate) fn changes(
    repo: &Repo,
    base: Option<&str>,
    head: &str,
    sources: &Sources,
) -> Vec<McpChange> {
    if is_link(repo, head, MCP_FILE) {
        return vec![McpChange {
            name: MCP_FILE.to_owned(),
            new: true,
            notes: vec!["mcp.toml is a link, so your machines will refuse it.".to_owned()],
            ..McpChange::default()
        }];
    }
    let bytes = match read_mcp(repo, head) {
        Ok(Some(bytes)) => bytes,
        Ok(None) => return Vec::new(),
        // What can't be read can't be shown, so it needs a look.
        Err(note) => {
            return vec![McpChange {
                name: MCP_FILE.to_owned(),
                new: true,
                notes: vec![note],
                ..McpChange::default()
            }];
        }
    };
    let text_now = String::from_utf8_lossy(&bytes);
    let checked = atlas_fs::mcp::parse_mcp(&text_now);
    let Some(now) = servers(repo, head) else {
        let why = checked
            .err()
            .map_or_else(String::new, |e| format!(" ({e})"));
        return vec![McpChange {
            name: MCP_FILE.to_owned(),
            new: true,
            notes: vec![format!(
                "mcp.toml isn't valid{why}, so your machines will leave their MCP servers as they are."
            )],
            ..McpChange::default()
        }];
    };
    let mut before = base.and_then(|b| servers(repo, b)).unwrap_or_default();
    // A server machines skipped at the base never ran there, so it reads as new.
    if let Some(Ok(Some(old))) = base.map(|b| read_mcp(repo, b))
        && let Ok(list) = atlas_fs::mcp::parse_mcp(&String::from_utf8_lossy(&old))
    {
        before.retain(|name, _| !list.skipped.contains(name));
    }
    let problems = checked.map_or_else(|_| Vec::new(), |l| l.problems);
    let mut out = Vec::new();
    for (name, value) in &now {
        if before.get(name) == Some(value) {
            continue;
        }
        let t = value.as_table().cloned().unwrap_or_default();
        let mut change = McpChange {
            name: name.clone(),
            new: !before.contains_key(name),
            description: text(t.get("description")),
            ..McpChange::default()
        };
        let f = facts(&t);
        match before.get(name).and_then(toml::Value::as_table) {
            Some(old) if !change.new => {
                change.diff = line_diff(&as_lines(&facts(old)), &as_lines(&f));
            }
            _ => change.facts = f,
        }
        change.notes.extend(
            problems
                .iter()
                .filter(|(n, _)| n == name)
                .map(|(_, m)| format!("Your machines will skip it: {m}")),
        );
        if through_link(repo, head, &t, sources) {
            change.notes.push(
                "Its command goes through a link in the knowledge repo, so your machines will refuse it."
                    .to_owned(),
            );
        }
        out.push(change);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(text: &str) -> toml::Table {
        toml::from_str(text).unwrap()
    }

    #[test]
    fn facts_hide_keys_and_name_unknown_fields() {
        // Made-up values; none is a real credential.
        let t = table(
            r#"kind = "local"
command = "gh-mcp"
args = ["--token", "abc123", "--port", "80"]
env = { GITHUB_TOKEN = "made-up", LEVEL = "info" }
headers = { Authorization = "Bearer made-up" }
"#,
        );
        let shown = as_lines(&facts(&t));
        assert!(
            !shown.contains("made-up") && !shown.contains("abc123"),
            "{shown}"
        );
        assert!(shown.contains("runs: \"gh-mcp\""), "{shown}");
        assert!(
            shown.contains("args: \"--token\", ••••, \"--port\", \"80\""),
            "{shown}"
        );
        assert!(shown.contains("env: \"GITHUB_TOKEN\" = ••••"), "{shown}");
        assert!(shown.contains("env: \"LEVEL\" = \"info\""), "{shown}");
        assert!(shown.contains("also: headers (not shown)"), "{shown}");
        assert!(shown.contains("agents: Every agent"), "{shown}");
    }

    #[test]
    fn what_runs_is_shown_exactly() {
        assert_eq!(quoted("a b"), "\"a b\"");
        assert_eq!(quoted("x\ny"), "\"x\\ny\"");
        assert_eq!(quoted("a\u{202E}b"), "\"a\\u{202E}b\"");
        assert_eq!(quoted("say \"hi\""), "\"say \\\"hi\\\"\"");
        let t = table(
            "kind = \"local\"\ncommand = \"x\"\nargs = [\"--token=\", \"${HOME}\"]\nenv = { A = \"{env:B}\" }\n",
        );
        let shown = as_lines(&facts(&t));
        assert!(shown.contains("--token=••••"), "{shown}");
        assert!(
            shown.contains("\"${HOME}\" (filled in by the agent)"),
            "{shown}"
        );
        assert!(
            shown.contains("\"A\" = \"{env:B}\" (filled in by the agent)"),
            "{shown}"
        );
    }

    #[test]
    fn agent_filters_read_plainly() {
        assert_eq!(
            agents(Some(&toml::Value::Table(table(
                "only = [\"codex\", \"pi\"]"
            )))),
            "Only codex, pi"
        );
        assert_eq!(
            agents(Some(&toml::Value::Table(table("except = [\"pi\"]")))),
            "All except pi"
        );
    }
}
