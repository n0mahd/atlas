//! Gemini CLI: Claude Code's `hooks → event → [matcher group]` shape under `hooks` in
//! `~/.gemini/settings.json`, with its own event names, Gemini's tool names in a matcher
//! and `timeout` in milliseconds.
//!
//! The file allows comments, which Gemini keeps when it rewrites it, so Mixtape edits it in
//! place ([`crate::jsonc`]): each Mixtape hook is one matcher group of its own, found by the
//! `# mixtape:<name>` mark on its handler, and only those groups (or a Mixtape handler
//! inside an owner's group) are added or removed. Gemini reads the file with comments but
//! refuses a trailing comma, so Mixtape never leaves one. Hand-made hooks aren't brought in
//! for Gemini, so [`ManagedHook::replaces`] isn't used here.

use std::collections::BTreeSet;

use mixtape_core::catalog::HookEvent;
use serde_json::{Map, Value};

use super::{ManagedHook, command_for, managed_name};
use crate::change::{Change, FormatError, shape};
use crate::jsonc::{self, Member, NewMember, Object, indent_unit};

/// Gemini CLI's name for a Mixtape event, as its `hooks migrate --from-claude` maps
/// Claude Code's.
#[must_use]
pub const fn gemini_event(event: HookEvent) -> Option<&'static str> {
    Some(match event {
        HookEvent::SessionStart => "SessionStart",
        HookEvent::UserPrompt => "BeforeAgent",
        HookEvent::PreToolUse => "BeforeTool",
        HookEvent::PostToolUse => "AfterTool",
        HookEvent::Stop => "AfterAgent",
    })
}

/// Claude Code's tool names and Gemini's. Gemini's own `TOOL_NAME_MAPPING` (0.71.1) has
/// `grep` and `ls` for the last two, which are no tool of Gemini's: its tools are named
/// `GREP_TOOL_NAME = "grep_search"` and `LS_TOOL_NAME = "list_directory"` in the same bundle.
const TOOL_NAMES: [(&str, &str); 7] = [
    ("Edit", "replace"),
    ("Bash", "run_shell_command"),
    ("Read", "read_file"),
    ("Write", "write_file"),
    ("Glob", "glob"),
    ("Grep", "grep_search"),
    ("LS", "list_directory"),
];

/// A matcher written with Claude Code's tool names, in Gemini's: each name replaced where
/// it stands as a whole word, as Gemini's own migration does.
#[must_use]
pub fn gemini_matcher(matcher: &str) -> String {
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut out = matcher.to_owned();
    for (claude, gemini) in TOOL_NAMES {
        let mut next = String::with_capacity(out.len());
        let mut rest = out.as_str();
        while let Some(at) = rest.find(claude) {
            let before = rest[..at].chars().next_back();
            let after = rest[at + claude.len()..].chars().next();
            next.push_str(&rest[..at]);
            if before.is_some_and(word) || after.is_some_and(word) {
                next.push_str(claude);
            } else {
                next.push_str(gemini);
            }
            rest = &rest[at + claude.len()..];
        }
        next.push_str(rest);
        out = next;
    }
    out
}

fn group(hook: &ManagedHook) -> Value {
    let mut h = Map::new();
    h.insert("type".into(), "command".into());
    h.insert("command".into(), command_for(hook).into());
    if let Some(t) = hook.timeout {
        h.insert("timeout".into(), (u64::from(t) * 1000).into());
    }
    let mut g = Map::new();
    if let Some(m) = &hook.matcher {
        g.insert("matcher".into(), gemini_matcher(m).into());
    }
    g.insert("hooks".into(), Value::Array(vec![Value::Object(h)]));
    Value::Object(g)
}

fn handler_name(h: &Value) -> Option<&str> {
    h.get("command")
        .and_then(Value::as_str)
        .and_then(managed_name)
}

fn root_of(parsed: &jsonc::Value) -> Result<&Object, FormatError> {
    parsed
        .as_object()
        .ok_or_else(|| shape("the top level", "an object"))
}

/// `hooks`, checked for shape: its index in the root and the object.
fn hooks_of(root: &Object) -> Result<Option<(usize, &Object)>, FormatError> {
    root.position("hooks")
        .map(|i| {
            root.members[i]
                .value
                .as_object()
                .map(|o| (i, o))
                .ok_or_else(|| shape("hooks", "an object"))
        })
        .transpose()
}

fn event_list(m: &Member) -> Result<&Object, FormatError> {
    m.value
        .as_array()
        .ok_or_else(|| shape(&format!("hooks.{}", m.key), "a list"))
}

/// One edit to make before looking again.
enum Edit {
    /// Remove group `item` of event `event` (indexes into `hooks`).
    Group { event: usize, item: usize },
    /// Remove handler `handler` from the group's own `hooks` list.
    Handler {
        event: usize,
        item: usize,
        handler: usize,
    },
}

/// The first Mixtape entry that shouldn't stay, given the groups wanted per event. `kept`
/// collects the wanted groups found in place.
fn next_edit(
    text: &str,
    hooks: &Object,
    wanted: &[(&'static str, Value)],
    kept: &mut BTreeSet<usize>,
) -> Result<Option<Edit>, FormatError> {
    kept.clear();
    for (e, member) in hooks.members.iter().enumerate() {
        let list = event_list(member)?;
        for (i, item) in list.members.iter().enumerate() {
            let Some(value) = jsonc::value_of(text, item.start, &item.value) else {
                continue;
            };
            let handlers = value.get("hooks").and_then(Value::as_array);
            let managed: Vec<usize> = handlers
                .into_iter()
                .flatten()
                .enumerate()
                .filter(|(_, h)| handler_name(h).is_some())
                .map(|(k, _)| k)
                .collect();
            if managed.is_empty() {
                continue;
            }
            if handlers.is_some_and(|h| h.len() == 1) {
                let at = wanted.iter().enumerate().position(|(w, (ev, g))| {
                    *ev == member.key && *g == value && !kept.contains(&w)
                });
                match at {
                    Some(w) => {
                        kept.insert(w);
                    }
                    None => return Ok(Some(Edit::Group { event: e, item: i })),
                }
            } else {
                return Ok(Some(Edit::Handler {
                    event: e,
                    item: i,
                    handler: managed[0],
                }));
            }
        }
    }
    Ok(None)
}

fn apply(text: &str, edit: &Edit) -> Result<String, FormatError> {
    let parsed = jsonc::parse(text)?;
    let root = root_of(&parsed)?;
    let (h, hooks) = hooks_of(root)?.expect("an edit implies hooks");
    let mut out = match *edit {
        Edit::Group { event, item } => {
            let list = event_list(&hooks.members[event])?;
            jsonc::remove_member(text, list, item)
        }
        Edit::Handler {
            event,
            item,
            handler,
        } => {
            let list = event_list(&hooks.members[event])?;
            let group = list.members[item]
                .value
                .as_object()
                .ok_or_else(|| shape("a hook group", "an object"))?;
            let inner = group
                .get("hooks")
                .and_then(|m| m.value.as_array())
                .ok_or_else(|| shape("a hook group's hooks", "a list"))?;
            jsonc::remove_member(text, inner, handler)
        }
    };
    // An event list, then `hooks`, that Mixtape's removal left empty goes.
    if let Edit::Group { event, .. } = *edit {
        let parsed = jsonc::parse(&out)?;
        let root = root_of(&parsed)?;
        if let Some((_, hooks)) = hooks_of(root)? {
            let list = event_list(&hooks.members[event])?;
            if list.is_bare(&out) {
                out = jsonc::remove_member(&out, hooks, event);
                let parsed = jsonc::parse(&out)?;
                let root = root_of(&parsed)?;
                if let Some((_, hooks)) = hooks_of(root)?
                    && hooks.is_bare(&out)
                {
                    out = jsonc::remove_member(&out, root, h);
                }
            }
        }
    }
    Ok(out)
}

/// `value` as JSON lines indented from column 0 by `unit`.
fn pretty(value: &Value, unit: &str) -> String {
    let two = serde_json::to_string_pretty(value).expect("a JSON value serialises");
    two.lines()
        .map(|l| {
            let body = l.trim_start_matches(' ');
            format!("{}{body}", unit.repeat((l.len() - body.len()) / 2))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn add(text: &str, event: &str, group: &Value) -> Result<String, FormatError> {
    let parsed = jsonc::parse(text)?;
    let root = root_of(&parsed)?;
    let unit = indent_unit(text);
    let quoted = |s: &str| Value::from(s).to_string();
    let Some((_, hooks)) = hooks_of(root)? else {
        let mut events = Map::new();
        events.insert(event.to_owned(), Value::Array(vec![group.clone()]));
        let body = format!(
            "{}: {}",
            quoted("hooks"),
            pretty(&Value::Object(events), &unit)
        );
        return Ok(jsonc::append_members(
            text,
            root,
            &[NewMember { body, note: None }],
        ));
    };
    match hooks.get(event) {
        Some(m) => Ok(jsonc::append_members(
            text,
            event_list(m)?,
            &[NewMember {
                body: pretty(group, &unit),
                note: None,
            }],
        )),
        None => Ok(jsonc::append_members(
            text,
            hooks,
            &[NewMember {
                body: format!(
                    "{}: {}",
                    quoted(event),
                    pretty(&Value::Array(vec![group.clone()]), &unit)
                ),
                note: None,
            }],
        )),
    }
}

/// `~/.gemini/settings.json` with the given Mixtape hooks and nothing else of Mixtape's.
///
/// # Errors
/// [`FormatError`] when the file isn't JSON with comments or `hooks` isn't shaped as
/// Gemini expects; the file is then left alone.
pub fn gemini_settings(
    current: Option<&[u8]>,
    desired: &[ManagedHook],
) -> Result<Change, FormatError> {
    let original = match current {
        Some(bytes) => std::str::from_utf8(bytes)
            .map_err(|_| shape("the file", "UTF-8 text"))?
            .to_owned(),
        None => String::new(),
    };
    let blank = original.trim().is_empty();
    let mut text = if blank {
        "{}\n".to_owned()
    } else {
        original.clone()
    };
    let wanted: Vec<(&'static str, Value)> = desired
        .iter()
        .filter_map(|h| Some((gemini_event(h.event)?, group(h))))
        .collect();

    let mut kept = BTreeSet::new();
    loop {
        let parsed = jsonc::parse(&text)?;
        let root = root_of(&parsed)?;
        let Some((_, hooks)) = hooks_of(root)? else {
            kept.clear();
            break;
        };
        match next_edit(&text, hooks, &wanted, &mut kept)? {
            Some(edit) => text = apply(&text, &edit)?,
            None => break,
        }
    }
    for (w, (event, group)) in wanted.iter().enumerate() {
        if !kept.contains(&w) {
            text = add(&text, event, group)?;
        }
    }

    let parsed = jsonc::parse(&text)?;
    let bare = root_of(&parsed)?.is_bare(&text);
    if (blank && bare) || text == original {
        return Ok(Change::Unchanged);
    }
    if bare {
        return Ok(Change::Remove);
    }
    Ok(Change::Write(text.into_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matchers_take_geminis_tool_names_word_by_word() {
        assert_eq!(gemini_matcher("Bash"), "run_shell_command");
        assert_eq!(gemini_matcher("Edit|Write"), "replace|write_file");
        assert_eq!(gemini_matcher("mcp__.*"), "mcp__.*");
        assert_eq!(gemini_matcher("Bashful|LSP"), "Bashful|LSP");
        assert_eq!(gemini_matcher("Grep|LS"), "grep_search|list_directory");
        assert_eq!(gemini_matcher("Read.*"), "read_file.*");
    }
}
