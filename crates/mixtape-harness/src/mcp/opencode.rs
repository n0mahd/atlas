//! `OpenCode`: `"mcp": {"<name>": {"type": "local", "command": [...], "environment": {...},
//! "enabled": true}}` in `~/.config/opencode/opencode.jsonc`.
//!
//! Only the `.jsonc` file is written: `OpenCode` rewrites a global `opencode.json` with
//! `JSON.stringify` when it saves settings, which would drop Mixtape's marks. Edited in
//! place with [`crate::jsonc`], so the owner's comments stay; each Mixtape entry is one line
//! ending with the comment `// mixtape:<name>`, as the skill switches mark theirs. A file
//! Mixtape creates starts with [`SKELETON`] and goes again once only that is left.

use std::collections::BTreeSet;

use serde_json::{Map, Value as Json};

use super::{McpEntry, McpRender, shape};
use crate::jsonc::{self, Member, NewMember, Object, indent_unit};
use crate::switches::OPENCODE_SKELETON;
use crate::{Change, FormatError};

/// What a file Mixtape creates holds before any entry.
const SKELETON: &str = "// Mixtape made this file for the OpenCode settings it manages, \
and deletes it once nothing else is in it.\n{\n  \"$schema\": \"https://opencode.ai/config.json\"\n}\n";

const KEY: &str = "mcp";

fn note(name: &str) -> String {
    format!("// mixtape:{name}")
}

/// The member's text Mixtape writes for `s`: one line.
fn body(s: &McpEntry) -> String {
    if let Some(g) = &s.gateway {
        let o = serde_json::json!({
            "type": "remote",
            "url": g.url,
            "headers": { "Authorization": format!("Bearer {{file:{}}}", g.token_file) },
            "enabled": true,
        });
        return format!("{}: {o}", Json::from(s.name.as_str()));
    }
    let mut o = Map::new();
    o.insert("type".into(), "local".into());
    let command: Vec<Json> = std::iter::once(&s.command)
        .chain(&s.args)
        .map(|a| Json::from(a.as_str()))
        .collect();
    o.insert("command".into(), Json::Array(command));
    if !s.env.is_empty() {
        let env = s
            .env
            .iter()
            .map(|(k, v)| (k.clone(), Json::from(v.as_str())))
            .collect();
        o.insert("environment".into(), Json::Object(env));
    }
    o.insert("enabled".into(), true.into());
    format!("{}: {}", Json::from(s.name.as_str()), Json::Object(o))
}

fn is_ours(text: &str, m: &Member) -> bool {
    m.value.as_object().is_some() && m.note(text) == Some(note(&m.key).as_str())
}

/// The root object and, if present, `mcp` with its member index.
type Located<'v> = (&'v Object, Option<(usize, &'v Object)>);

fn locate(root: &jsonc::Value) -> Result<Located<'_>, FormatError> {
    let root = root
        .as_object()
        .ok_or_else(|| shape("the top level", "an object"))?;
    let mcp = root
        .position(KEY)
        .map(|i| {
            root.members[i]
                .value
                .as_object()
                .map(|o| (i, o))
                .ok_or_else(|| shape(KEY, "an object"))
        })
        .transpose()?;
    Ok((root, mcp))
}

/// Removes the first Mixtape entry that shouldn't stay as it is. False when there is none.
fn remove_one(
    text: &mut String,
    servers: &[McpEntry],
    leave: &BTreeSet<String>,
) -> Result<bool, FormatError> {
    let parsed = jsonc::parse(text)?;
    let (_, mcp) = locate(&parsed)?;
    let Some((_, mcp)) = mcp else {
        return Ok(false);
    };
    let mut seen = BTreeSet::new();
    let stale = mcp.members.iter().position(|m| {
        if !is_ours(text, m) {
            return false;
        }
        let first = seen.insert(m.key.as_str());
        match servers.iter().find(|s| s.name.as_str() == m.key) {
            Some(s) => !first || text[m.start..m.value.end] != body(s),
            None => !first || !leave.contains(&m.key),
        }
    });
    match stale {
        Some(i) => {
            *text = jsonc::remove_member(text, mcp, i);
            Ok(true)
        }
        None => Ok(false),
    }
}

pub(super) fn render(
    current: Option<&[u8]>,
    servers: &[McpEntry],
    leave: &BTreeSet<String>,
) -> Result<McpRender, FormatError> {
    let original = match current {
        Some(bytes) if !bytes.iter().all(u8::is_ascii_whitespace) => {
            std::str::from_utf8(bytes)?.to_owned()
        }
        _ => SKELETON.to_owned(),
    };
    let mut text = original.clone();
    let mut removed = false;
    while remove_one(&mut text, servers, leave)? {
        removed = true;
    }
    if removed {
        let parsed = jsonc::parse(&text)?;
        if let (root, Some((i, mcp))) = locate(&parsed)?
            && mcp.is_bare(&text)
        {
            text = jsonc::remove_member(&text, root, i);
        }
    }

    let parsed = jsonc::parse(&text)?;
    let (root, mcp) = locate(&parsed)?;
    let mut hand_made = Vec::new();
    let mut missing = Vec::new();
    for s in servers {
        match mcp.and_then(|(_, o)| o.get(s.name.as_str())) {
            Some(m) if is_ours(&text, m) => {}
            Some(_) => hand_made.push(s.name.as_str().to_owned()),
            None => missing.push(s),
        }
    }
    if !missing.is_empty() {
        text = if let Some((_, o)) = mcp {
            let items: Vec<NewMember> = missing
                .iter()
                .map(|s| NewMember {
                    body: body(s),
                    note: Some(note(s.name.as_str())),
                })
                .collect();
            jsonc::append_members(&text, o, &items)
        } else {
            let unit = indent_unit(&text);
            let lines: Vec<String> = missing
                .iter()
                .enumerate()
                .map(|(k, s)| {
                    let comma = if k + 1 < missing.len() { "," } else { "" };
                    format!("{unit}{}{comma} {}", body(s), note(s.name.as_str()))
                })
                .collect();
            let member = format!("\"{KEY}\": {{\n{}\n}}", lines.join("\n"));
            jsonc::append_members(
                &text,
                root,
                &[NewMember {
                    body: member,
                    note: None,
                }],
            )
        };
    }

    let change = if text == original {
        Change::Unchanged
    } else if text == SKELETON || text == OPENCODE_SKELETON {
        Change::Remove
    } else {
        Change::Write(text.into_bytes())
    };
    Ok(McpRender { change, hand_made })
}

fn names(bytes: &[u8], only_ours: bool) -> Vec<String> {
    let Some(text) = std::str::from_utf8(bytes).ok() else {
        return Vec::new();
    };
    let Ok(parsed) = jsonc::parse(text) else {
        return Vec::new();
    };
    let Ok((_, Some((_, mcp)))) = locate(&parsed) else {
        return Vec::new();
    };
    mcp.members
        .iter()
        .filter(|m| !only_ours || is_ours(text, m))
        .map(|m| m.key.clone())
        .collect()
}

pub(super) fn managed(bytes: &[u8]) -> Vec<String> {
    names(bytes, true)
}

pub(super) fn all(bytes: &[u8]) -> Vec<String> {
    names(bytes, false)
}
