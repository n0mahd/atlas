//! Copilot CLI: `~/.copilot/hooks/mixtape.json`, a hook file of Mixtape's own beside the
//! owner's (Copilot reads every `*.json` there), in Copilot's shape:
//! `{"version": 1, "hooks": {Event: [{type, command, matcher, timeoutSec}]}}`.
//!
//! Mixtape uses Claude Code's event names, which Copilot accepts as aliases of its own. Its
//! docs say Claude's tool names in a matcher match only for `PreToolUse`, and the payload
//! and reply differ in places (`HARNESSES.md`), so a hook written for Claude Code isn't
//! guaranteed to behave the same; exit code 2 blocks in both. Handlers carry the same
//! `# mixtape:<name>` mark; anything else someone puts in the file is kept. Copilot doesn't
//! read `~/.claude/settings.json`, so nothing runs twice.

use mixtape_core::catalog::HookEvent;
use serde_json::{Map, Value};

use super::{ManagedHook, claude_event, command_for, managed_name};
use crate::change::{Change, FormatError, shape};
use crate::json::{finish, parse_object};

/// Copilot CLI's name for a Mixtape event: Claude Code's.
#[must_use]
pub const fn copilot_event(event: HookEvent) -> Option<&'static str> {
    claude_event(event)
}

fn handler(hook: &ManagedHook) -> Value {
    let mut h = Map::new();
    h.insert("type".into(), "command".into());
    h.insert("command".into(), command_for(hook).into());
    if let Some(m) = &hook.matcher {
        h.insert("matcher".into(), m.clone().into());
    }
    if let Some(t) = hook.timeout {
        h.insert("timeoutSec".into(), t.into());
    }
    Value::Object(h)
}

fn is_ours(h: &Value) -> bool {
    ["command", "bash"]
        .iter()
        .filter_map(|k| h.get(*k).and_then(Value::as_str))
        .any(|c| managed_name(c).is_some())
}

/// `~/.copilot/hooks/mixtape.json` with the given Mixtape hooks and whatever else is in it.
///
/// # Errors
/// [`FormatError`] when the file isn't JSON or `hooks` isn't shaped as Copilot expects;
/// the file is then left alone.
pub fn copilot_hooks(
    current: Option<&[u8]>,
    desired: &[ManagedHook],
) -> Result<Change, FormatError> {
    let original = parse_object(current)?;
    let mut doc = original.clone();
    let mut events = match doc.shift_remove("hooks") {
        None => Map::new(),
        Some(Value::Object(m)) => m,
        Some(_) => return Err(shape("hooks", "an object")),
    };
    for (event, list) in &mut events {
        let Value::Array(items) = list else {
            return Err(shape(&format!("hooks.{event}"), "a list"));
        };
        items.retain(|h| !is_ours(h));
    }
    let emptied: Vec<String> = events
        .iter()
        .filter(|(k, v)| {
            v.as_array().is_some_and(Vec::is_empty)
                && original
                    .get("hooks")
                    .and_then(|h| h.get(k.as_str()))
                    .and_then(Value::as_array)
                    .is_some_and(|a| !a.is_empty())
        })
        .map(|(k, _)| k.clone())
        .collect();
    for k in emptied {
        events.shift_remove(&k);
    }
    for hook in desired {
        let Some(event) = copilot_event(hook.event) else {
            continue;
        };
        match events
            .entry(event)
            .or_insert_with(|| Value::Array(Vec::new()))
        {
            Value::Array(items) => items.push(handler(hook)),
            _ => unreachable!("checked above"),
        }
    }
    if events.is_empty() {
        // A file that held only Mixtape's hooks goes once they do.
        if doc.len() == 1 && doc.get("version") == Some(&Value::from(1)) {
            doc.shift_remove("version");
        }
    } else {
        doc.entry("version").or_insert_with(|| Value::from(1));
        doc.insert("hooks".into(), Value::Object(events));
    }
    finish(&original, &doc)
}
