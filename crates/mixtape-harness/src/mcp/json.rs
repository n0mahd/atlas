//! Pi (`~/.pi/agent/mcp.json`) and Antigravity (`~/.gemini/config/mcp_config.json`):
//! `{"mcpServers": {"<name>": {"command", "args", "env"}}}` in strict JSON.
//!
//! No room for a comment, so Mixtape lists the names it wrote under its own top-level key,
//! [`RECORD`], as the skill switches do for strict JSON files. A name counts as Mixtape's
//! only while it is in that list and its entry is still there; any other entry is the
//! owner's. An empty file (Antigravity makes one) reads as `{}`. The file is never
//! deleted: the harness may expect it, so with nothing left it stays as `{}`.

use std::collections::BTreeSet;

use serde_json::{Map, Value};

use super::{McpEntry, McpRender, shape, stdio_object};
use crate::{Change, FormatError};

/// Mixtape's own key: the names of the servers Mixtape wrote.
const RECORD: &str = "mixtape:mcpServers";
const KEY: &str = "mcpServers";

fn parse(current: Option<&[u8]>) -> Result<Map<String, Value>, FormatError> {
    match current {
        Some(bytes) if !bytes.iter().all(u8::is_ascii_whitespace) => {
            match serde_json::from_slice(bytes)? {
                Value::Object(map) => Ok(map),
                _ => Err(shape("the top level", "an object")),
            }
        }
        _ => Ok(Map::new()),
    }
}

fn recorded(doc: &Map<String, Value>) -> Result<BTreeSet<String>, FormatError> {
    match doc.get(RECORD) {
        None => Ok(BTreeSet::new()),
        Some(Value::Array(items)) => items
            .iter()
            .map(|v| v.as_str().map(str::to_owned))
            .collect::<Option<_>>()
            .ok_or_else(|| shape(RECORD, "a list of server names")),
        Some(_) => Err(shape(RECORD, "a list of server names")),
    }
}

pub(super) fn render(
    current: Option<&[u8]>,
    servers: &[McpEntry],
    leave: &BTreeSet<String>,
) -> Result<McpRender, FormatError> {
    let original = parse(current)?;
    let mut doc = original.clone();
    let mut entries = match doc.get(KEY) {
        None => Map::new(),
        Some(Value::Object(m)) => m.clone(),
        Some(_) => return Err(shape(KEY, "an object")),
    };
    let ours: BTreeSet<String> = recorded(&doc)?
        .into_iter()
        .filter(|n| entries.contains_key(n))
        .collect();
    let had_ours = !ours.is_empty();

    let mut kept = BTreeSet::new();
    for name in &ours {
        if let Some(s) = servers.iter().find(|s| s.name.as_str() == name) {
            // Inserting over an existing key keeps its place.
            entries.insert(name.clone(), stdio_object(s, false));
            kept.insert(name.clone());
        } else if leave.contains(name) {
            kept.insert(name.clone());
        } else {
            entries.shift_remove(name);
        }
    }
    let mut hand_made = Vec::new();
    for s in servers {
        let name = s.name.as_str();
        if ours.contains(name) {
            continue;
        }
        if entries.contains_key(name) {
            hand_made.push(name.to_owned());
        } else {
            entries.insert(name.to_owned(), stdio_object(s, false));
            kept.insert(name.to_owned());
        }
    }

    if !entries.is_empty() || (doc.contains_key(KEY) && !had_ours) {
        doc.insert(KEY.into(), Value::Object(entries));
    } else {
        doc.shift_remove(KEY);
    }
    if kept.is_empty() {
        doc.shift_remove(RECORD);
    } else {
        let list = kept.into_iter().map(Value::String).collect();
        doc.insert(RECORD.into(), Value::Array(list));
    }

    let change = if doc == original {
        Change::Unchanged
    } else {
        let mut bytes = serde_json::to_vec_pretty(&doc)?;
        bytes.push(b'\n');
        Change::Write(bytes)
    };
    Ok(McpRender { change, hand_made })
}

pub(super) fn managed(bytes: &[u8]) -> Vec<String> {
    let Ok(doc) = parse(Some(bytes)) else {
        return Vec::new();
    };
    let entries = doc.get(KEY).and_then(Value::as_object);
    recorded(&doc)
        .unwrap_or_default()
        .into_iter()
        .filter(|n| entries.is_some_and(|e| e.contains_key(n)))
        .collect()
}
