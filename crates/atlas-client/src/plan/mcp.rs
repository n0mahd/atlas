//! MCP servers: each present harness's own MCP file, and for Claude Code the plugin folder
//! Atlas owns (the MCP slice 1 decision, 00XX). Deciding is `atlas_harness::mcp`'s; this reads the files.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use atlas_core::catalog::mcp::{LocalServer, expand_home};
use atlas_core::kernel::HarnessKind;
use atlas_harness::mcp::{
    CLAUDE_PLUGIN_DIR, ClaudePlugin, Known, McpEntry, PLUGIN_FILES, claude_plugin,
    claude_user_servers, fingerprint, is_atlas_plugin, managed_servers, mcp_config,
    opencode_servers, render_mcp_known,
};
use atlas_harness::{Change, Layout};

use super::{Action, Before, ConfigError, Plan, read_config};

/// atlasd's record of the Codex servers it wrote, under the home: Codex drops Atlas's
/// comment marks when it rewrites its config, so the record says which tables are Atlas's.
pub(crate) const CODEX_RECORD: &str = ".local/state/atlas-client/codex-mcp.json";

/// The record as read; a missing or unreadable one is empty.
fn read_known(home: &Path) -> (Option<Vec<u8>>, Known) {
    let bytes = read_config(&home.join(CODEX_RECORD)).ok().flatten();
    let known = bytes
        .as_deref()
        .and_then(|b| serde_json::from_slice(b).ok())
        .unwrap_or_default();
    (bytes, known)
}

/// The record after this run: each server Atlas now has in the file, with what it wrote
/// before (a few, in case a write failed) and what it writes now.
fn next_known(
    old: &Known,
    entries: &[McpEntry],
    hand_made: &[String],
    leave: &BTreeSet<String>,
) -> Known {
    let mut next = Known::new();
    for e in entries
        .iter()
        .filter(|e| !hand_made.iter().any(|h| h == e.name.as_str()))
    {
        let now = fingerprint(e);
        let mut fps = old.get(e.name.as_str()).cloned().unwrap_or_default();
        fps.remove(&now);
        let mut fps: BTreeSet<String> = fps.into_iter().take(3).collect();
        fps.insert(now);
        next.insert(e.name.to_string(), fps);
    }
    for name in leave {
        if let Some(fps) = old.get(name) {
            next.insert(name.clone(), fps.clone());
        }
    }
    next
}

/// The name of the copy kept beside an agent's config before Atlas first edits it.
pub(crate) const BACKUP_SUFFIX: &str = ".atlas-backup";

/// "adds notes; removes cua", from the names Atlas had in a file and will have after.
fn detail(before: &[String], after: &[String], edits_in_place: bool) -> String {
    let list = |names: Vec<&String>| {
        names
            .iter()
            .map(|n| n.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let added: Vec<&String> = after.iter().filter(|n| !before.contains(n)).collect();
    let removed: Vec<&String> = before.iter().filter(|n| !after.contains(n)).collect();
    let mut parts = Vec::new();
    if edits_in_place {
        parts.push("edits the file in place".to_owned());
    }
    if !added.is_empty() {
        parts.push(format!("adds {}", list(added)));
    }
    if !removed.is_empty() {
        parts.push(format!("removes {}", list(removed)));
    }
    parts.join("; ")
}
use crate::desired::McpDesired;
use crate::display;

/// Claude Code's own config, read only for servers set up there by hand.
const CLAUDE_JSON: &str = ".claude.json";
/// `OpenCode`'s other global config, read only for the same reason.
const OPENCODE_JSON: &str = ".config/opencode/opencode.json";

/// The server with `~/` and `$HOME/` expanded to this login's home.
fn resolve(s: &LocalServer, home: &str) -> McpEntry {
    McpEntry {
        name: s.name.clone(),
        command: expand_home(&s.command, home),
        args: s.args.iter().map(|a| expand_home(a, home)).collect(),
        env: s
            .env
            .iter()
            .map(|(k, v)| (k.clone(), expand_home(v, home)))
            .collect(),
    }
}

/// Whether `path` lies inside one of `roots` and passes through a link on the way there.
fn through_link(path: &Path, roots: &[PathBuf]) -> bool {
    if !path.is_absolute() {
        return false;
    }
    roots.iter().any(|root| {
        let Ok(rest) = path.strip_prefix(root) else {
            return false;
        };
        let mut at = root.clone();
        rest.components().any(|c| {
            at.push(c);
            fs::symlink_metadata(&at).is_ok_and(|m| m.file_type().is_symlink())
        })
    })
}

/// Plans every present harness's MCP file.
pub(super) fn plan(
    plan: &mut Plan,
    home: &Path,
    harnesses: &[&Layout],
    desired: &McpDesired,
    roots: &[PathBuf],
) {
    let home_str = home.to_string_lossy();
    let usable: Vec<&LocalServer> = desired
        .servers
        .iter()
        .filter(|s| {
            // A server whose `requires` path is missing here isn't set up on this machine.
            let missing = s
                .requires
                .iter()
                .find(|r| !Path::new(&expand_home(r, &home_str)).exists());
            if let Some(r) = missing {
                plan.conflicts.push(format!(
                    "MCP server {} isn't set up on this machine: {r} is missing",
                    s.name
                ));
                plan.mcp.skipped.insert(s.name.to_string());
                return false;
            }
            // What runs must be what the owner checked: a path into Atlas's copies that
            // goes through a link could run anything.
            let resolved = resolve(s, &home_str);
            let linked = std::iter::once(&resolved.command)
                .chain(&resolved.args)
                .any(|p| through_link(Path::new(p), roots));
            if linked {
                plan.conflicts.push(format!(
                    "MCP server {} refused: its command goes through a link inside Atlas's copies, so this machine won't run it",
                    s.name
                ));
                plan.mcp.skipped.insert(s.name.to_string());
                return false;
            }
            true
        })
        .collect();
    for layout in harnesses {
        let kind = layout.kind;
        let Some(file) = mcp_config(kind) else {
            continue;
        };
        let entries: Vec<McpEntry> = usable
            .iter()
            .filter(|s| s.wants(kind))
            .map(|s| resolve(s, &home_str))
            .collect();
        if kind == HarnessKind::ClaudeCode {
            claude(plan, home, &entries);
        } else {
            harness_file(
                plan,
                home,
                kind,
                &home.join(file),
                entries,
                &desired.skipped,
            );
        }
    }
}

fn harness_file(
    plan: &mut Plan,
    home: &Path,
    kind: HarnessKind,
    config: &Path,
    mut entries: Vec<McpEntry>,
    leave: &BTreeSet<String>,
) {
    let shown = display(home, config);
    if kind == HarnessKind::OpenCode {
        // OpenCode merges its `.json` with the `.jsonc` Atlas writes; a server the owner
        // set up there stays theirs.
        let other = home.join(OPENCODE_JSON);
        if let Ok(Some(bytes)) = read_config(&other) {
            let theirs = opencode_servers(&bytes);
            entries.retain(|e| {
                let by_hand = theirs.iter().any(|n| n == e.name.as_str());
                if by_hand {
                    plan.conflicts
                        .push(by_hand_message(e.name.as_str(), &display(home, &other)));
                    plan.mcp
                        .by_hand
                        .entry(kind)
                        .or_default()
                        .insert(e.name.to_string());
                }
                !by_hand
            });
        }
    }
    let current = match read_config(config) {
        Ok(c) => c,
        Err(ConfigError::Link) if entries.is_empty() => return,
        Err(e) => {
            plan.conflicts.push(e.describe(&shown));
            return;
        }
    };
    let (record_bytes, known) = if kind == HarnessKind::Codex {
        read_known(home)
    } else {
        (None, Known::new())
    };
    match render_mcp_known(kind, current.as_deref(), &entries, leave, &known) {
        Ok(out) => {
            if kind == HarnessKind::Codex {
                let next = next_known(&known, &entries, &out.hand_made, leave);
                if next != known {
                    let path = home.join(CODEX_RECORD);
                    plan.ensure_dir(path.parent().unwrap_or(home));
                    let mut bytes = serde_json::to_vec_pretty(&next).unwrap_or_default();
                    bytes.push(b'\n');
                    plan.actions.push(Action::WriteFile {
                        path,
                        bytes,
                        why: "remember which Codex MCP servers are Atlas's",
                        before: Before::of(record_bytes.as_deref()),
                        detail: String::new(),
                    });
                }
            }
            for name in out.hand_made {
                plan.conflicts.push(by_hand_message(&name, &shown));
                plan.mcp.by_hand.entry(kind).or_default().insert(name);
            }
            match out.change {
                Change::Unchanged => {}
                Change::Write(bytes) => {
                    let had = current
                        .as_deref()
                        .map_or_else(Vec::new, |b| managed_servers(kind, b));
                    let detail = detail(&had, &managed_servers(kind, &bytes), current.is_some());
                    plan.ensure_dir(config.parent().unwrap_or(home));
                    // The owner's file as it was, once, before Atlas's first edit of it.
                    let mut backup = config.as_os_str().to_owned();
                    backup.push(BACKUP_SUFFIX);
                    let backup = PathBuf::from(backup);
                    if let Some(now) = &current
                        && fs::symlink_metadata(&backup).is_err()
                    {
                        plan.actions.push(Action::KeepCopy {
                            of: config.to_path_buf(),
                            to: backup,
                            bytes: now.clone(),
                        });
                    }
                    plan.actions.push(Action::WriteFile {
                        path: config.to_path_buf(),
                        bytes,
                        why: "update Atlas's MCP servers",
                        before: Before::of(current.as_deref()),
                        detail,
                    });
                }
                Change::Remove => plan.actions.push(Action::RemoveFile {
                    path: config.to_path_buf(),
                    why: "Atlas made it for its MCP servers and nothing else is in it",
                    before: Before::of(current.as_deref()),
                }),
            }
        }
        Err(e) => plan.conflicts.push(format!("{shown} was left alone: {e}")),
    }
}

fn by_hand_message(name: &str, shown: &str) -> String {
    format!(
        "MCP server {name} is set up by hand in {shown}, so Atlas left it alone; remove it there to let Atlas manage it"
    )
}

/// What the plugin folder holds now, if it is Atlas's: (manifest, `.mcp.json`, only
/// Atlas's files in it). Err: it isn't Atlas's, in words.
type PluginNow = (Option<Vec<u8>>, Option<Vec<u8>>, bool);

fn names_in(dir: &Path) -> io::Result<BTreeSet<String>> {
    fs::read_dir(dir)?
        .map(|e| e.map(|e| e.file_name().to_string_lossy().into_owned()))
        .collect()
}

fn read_plugin(dir: &Path) -> Result<PluginNow, String> {
    match fs::symlink_metadata(dir) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok((None, None, true)),
        Err(e) => return Err(format!("can't be read: {e}")),
        Ok(m) if !m.is_dir() => return Err("isn't a folder Atlas made".to_owned()),
        Ok(_) => {}
    }
    let not_ours = || "isn't Atlas's (no Atlas plugin.json in it)".to_owned();
    let manifest_dir = dir.join(".claude-plugin");
    if !fs::symlink_metadata(&manifest_dir).is_ok_and(|m| m.is_dir()) {
        return Err(not_ours());
    }
    let manifest = match read_config(&dir.join(PLUGIN_FILES[0])) {
        Ok(Some(b)) if is_atlas_plugin(&b) => b,
        Ok(_) | Err(_) => return Err(not_ours()),
    };
    let servers = read_config(&dir.join(PLUGIN_FILES[1])).map_err(|e| match e {
        ConfigError::Io(e) => format!("can't be read: {e}"),
        _ => ".mcp.json in it isn't a small regular file".to_owned(),
    })?;
    let top = names_in(dir).map_err(|e| format!("can't be read: {e}"))?;
    let inner = names_in(&manifest_dir).map_err(|e| format!("can't be read: {e}"))?;
    let only_ours = top
        .iter()
        .all(|n| n == ".claude-plugin" || n == ".mcp.json")
        && inner.iter().all(|n| n == "plugin.json");
    Ok((Some(manifest), servers, only_ours))
}

/// Claude Code: the plugin folder, plus a check of `~/.claude.json` (never written).
fn claude(plan: &mut Plan, home: &Path, entries: &[McpEntry]) {
    let dir = home.join(CLAUDE_PLUGIN_DIR);
    let shown = display(home, &dir);
    if let Some(skills) = dir.parent()
        && fs::symlink_metadata(skills).is_ok_and(|m| m.file_type().is_symlink())
    {
        if !entries.is_empty() {
            plan.conflicts.push(format!(
                "{} is a link to another folder, so Atlas didn't add its MCP plugin there",
                display(home, skills)
            ));
        }
        return;
    }
    let (manifest, servers, only_ours) = match read_plugin(&dir) {
        Ok(now) => now,
        Err(why) => {
            if !entries.is_empty() {
                plan.conflicts.push(format!(
                    "{shown} {why}, so Atlas didn't write Claude Code's MCP servers there"
                ));
            }
            return;
        }
    };
    if let Ok(Some(bytes)) = read_config(&home.join(CLAUDE_JSON)) {
        let theirs = claude_user_servers(&bytes);
        for e in entries.iter().filter(|e| theirs.contains(e.name.as_str())) {
            plan.conflicts.push(format!(
                "{} is also set up by hand in Claude Code; remove it there to avoid duplicates",
                e.name
            ));
            plan.mcp
                .by_hand
                .entry(HarnessKind::ClaudeCode)
                .or_default()
                .insert(e.name.to_string());
        }
    }
    let why = "Atlas's MCP plugin for Claude Code";
    match claude_plugin(manifest.as_deref(), servers.as_deref(), entries) {
        Ok(ClaudePlugin::Unchanged) => {}
        Ok(ClaudePlugin::Write {
            manifest: new_manifest,
            servers: new_servers,
        }) => {
            plan.ensure_dir(&dir.join(".claude-plugin"));
            let had = servers
                .as_deref()
                .map_or_else(Vec::new, |b| managed_servers(HarnessKind::ClaudeCode, b));
            let now = new_servers.as_deref().map_or_else(
                || had.clone(),
                |b| managed_servers(HarnessKind::ClaudeCode, b),
            );
            let olds = [manifest.clone(), servers.clone()];
            for ((rel, bytes), old) in PLUGIN_FILES
                .iter()
                .zip([new_manifest, new_servers])
                .zip(olds)
            {
                if let Some(bytes) = bytes {
                    let detail = if *rel == PLUGIN_FILES[1] {
                        detail(&had, &now, false)
                    } else {
                        String::new()
                    };
                    plan.actions.push(Action::WriteFile {
                        path: dir.join(rel),
                        bytes,
                        why,
                        before: Before::of(old.as_deref()),
                        detail,
                    });
                }
            }
        }
        Ok(ClaudePlugin::Remove) if !only_ours => plan.conflicts.push(format!(
            "{shown} holds files Atlas didn't write, so it was left in place"
        )),
        Ok(ClaudePlugin::Remove) => {
            let why = "no MCP server is meant for Claude Code";
            if servers.is_some() {
                plan.actions.push(Action::RemoveFile {
                    path: dir.join(PLUGIN_FILES[1]),
                    why,
                    before: Before::of(servers.as_deref()),
                });
            }
            plan.actions.push(Action::RemoveFile {
                path: dir.join(PLUGIN_FILES[0]),
                why,
                before: Before::of(manifest.as_deref()),
            });
            plan.actions.push(Action::RemoveDir {
                path: dir.join(".claude-plugin"),
                why,
            });
            plan.actions.push(Action::RemoveDir { path: dir, why });
        }
        Err(e) => plan.conflicts.push(format!("{shown} was left alone: {e}")),
    }
}
