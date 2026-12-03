//! A list of skill names that are off, in a settings file that allows comments: Gemini
//! CLI's `skills.disabled` in `~/.gemini/settings.json` and Copilot CLI's
//! `disabledSkills` in `~/.copilot/settings.json`.
//!
//! Both agents rewrite the file themselves when a skill is switched in their own UI, and
//! neither keeps a comment on a list item where it was (Gemini moves it to another item,
//! Copilot drops every comment), so a `// mixtape:` mark can't say which names are Mixtape's.
//! Mixtape lists them under its own top-level key instead, which both keep, as for Pi. The
//! file is edited in place ([`crate::jsonc`]), so the owner's comments and layout stay.
//! A name counts as Mixtape's only while it is in that list and in the agent's list too.

use std::collections::BTreeSet;

use crate::change::shape;
use crate::jsonc::{self, Member, NewMember, Object, indent_unit};
use crate::{Change, FormatError};

/// Where one agent keeps the names.
pub(super) struct Listed {
    /// Keys from the top level down to the list.
    pub path: &'static [&'static str],
    /// Mixtape's own top-level key: the names it put in the list.
    pub record: &'static str,
    /// The agent matches names in any letter case (both do: Gemini's `setDisabledSkills`
    /// lowercases them, and Copilot says so in its help).
    pub any_case: bool,
}

pub(super) const GEMINI: Listed = Listed {
    path: &["skills", "disabled"],
    record: "mixtape:skills",
    any_case: true,
};

pub(super) const COPILOT: Listed = Listed {
    path: &["disabledSkills"],
    record: "mixtape:disabledSkills",
    any_case: true,
};

fn quoted(s: &str) -> String {
    serde_json::Value::from(s).to_string()
}

fn child<'o>(o: &'o Object, key: &str) -> Option<(usize, &'o Member)> {
    o.position(key).map(|i| (i, &o.members[i]))
}

/// The strings of an array member, or a shape error naming `at`.
fn strings(m: &Member, at: &str) -> Result<Vec<String>, FormatError> {
    let list = m
        .value
        .as_array()
        .ok_or_else(|| shape(at, "a list of skill names"))?;
    list.members
        .iter()
        .map(|i| i.value.as_str().map(str::to_owned))
        .collect::<Option<_>>()
        .ok_or_else(|| shape(at, "a list of skill names"))
}

/// What the file holds now: the agent's list and Mixtape's record.
struct Found {
    list: Vec<String>,
    record: Vec<String>,
}

fn read(spec: &Listed, text: &str) -> Result<Found, FormatError> {
    let parsed = jsonc::parse(text)?;
    let root = parsed
        .as_object()
        .ok_or_else(|| shape("the top level", "an object"))?;
    let mut at = root;
    let mut list = Vec::new();
    for (depth, key) in spec.path.iter().enumerate() {
        let Some((_, m)) = child(at, key) else { break };
        let shown = spec.path[..=depth].join(".");
        if depth + 1 == spec.path.len() {
            list = strings(m, &shown)?;
        } else {
            at = m
                .value
                .as_object()
                .ok_or_else(|| shape(&shown, "an object"))?;
        }
    }
    let record = match child(root, spec.record) {
        Some((_, m)) => strings(m, spec.record)?,
        None => Vec::new(),
    };
    Ok(Found { list, record })
}

/// The objects along `spec.path` that exist, and the list if it does, re-parsed from
/// `text`. Positions are member indexes.
fn walk<'v>(spec: &Listed, root: &'v Object) -> (Vec<(usize, &'v Object)>, Option<usize>) {
    let mut chain = Vec::new();
    let mut at = root;
    for (depth, key) in spec.path.iter().enumerate() {
        let Some((i, m)) = child(at, key) else {
            return (chain, None);
        };
        if depth + 1 == spec.path.len() {
            return (chain, Some(i));
        }
        let Some(o) = m.value.as_object() else {
            return (chain, None);
        };
        chain.push((i, o));
        at = o;
    }
    (chain, None)
}

/// `"<key>": <value>` laid out over lines from column 0 with the file's indent step: the
/// rest of `path` as nested objects around a list holding `name`.
fn nested(path: &[&str], name: &str, unit: &str) -> String {
    let (key, rest) = path.split_first().expect("a path");
    if rest.is_empty() {
        return format!("{}: [\n{unit}{}\n]", quoted(key), quoted(name));
    }
    let inner = nested(rest, name, unit)
        .lines()
        .map(|l| format!("{unit}{l}"))
        .collect::<Vec<_>>()
        .join("\n");
    format!("{}: {{\n{inner}\n}}", quoted(key))
}

fn root_of(parsed: &jsonc::Value) -> Result<&Object, FormatError> {
    parsed
        .as_object()
        .ok_or_else(|| shape("the top level", "an object"))
}

/// Adds `name` to the list, making the list (and the objects above it) when missing.
fn add(spec: &Listed, text: &str, name: &str) -> Result<String, FormatError> {
    let parsed = jsonc::parse(text)?;
    let root = root_of(&parsed)?;
    let (chain, list) = walk(spec, root);
    let unit = indent_unit(text);
    if let Some(i) = list {
        let holder = chain.last().map_or(root, |(_, o)| o);
        let array = holder.members[i]
            .value
            .as_array()
            .ok_or_else(|| shape(&spec.path.join("."), "a list of skill names"))?;
        return Ok(jsonc::append_members(
            text,
            array,
            &[NewMember {
                body: quoted(name),
                note: None,
            }],
        ));
    }
    let holder = chain.last().map_or(root, |(_, o)| o);
    let body = nested(&spec.path[chain.len()..], name, &unit);
    Ok(jsonc::append_members(
        text,
        holder,
        &[NewMember { body, note: None }],
    ))
}

/// Removes the last item that is exactly `name`, and the list and the objects above it
/// when that leaves them empty.
fn remove(spec: &Listed, text: &str, name: &str) -> Result<String, FormatError> {
    let parsed = jsonc::parse(text)?;
    let root = root_of(&parsed)?;
    let (chain, Some(i)) = walk(spec, root) else {
        return Ok(text.to_owned());
    };
    let holder = chain.last().map_or(root, |(_, o)| o);
    let Some(array) = holder.members[i].value.as_array() else {
        return Ok(text.to_owned());
    };
    let Some(at) = array
        .members
        .iter()
        .rposition(|m| m.value.as_str() == Some(name))
    else {
        return Ok(text.to_owned());
    };
    let mut out = jsonc::remove_member(text, array, at);
    // Containers Mixtape's removal left empty go, innermost first.
    for depth in (0..spec.path.len()).rev() {
        let parsed = jsonc::parse(&out)?;
        let root = root_of(&parsed)?;
        let (chain, list) = walk(spec, root);
        let (holder, index, value) = if depth + 1 == spec.path.len() {
            let Some(i) = list else { break };
            let holder = chain.last().map_or(root, |(_, o)| o);
            (holder, i, holder.members[i].value.as_array())
        } else {
            let Some(&(i, o)) = chain.get(depth) else {
                break;
            };
            let holder = if depth == 0 { root } else { chain[depth - 1].1 };
            (holder, i, Some(o))
        };
        match value {
            Some(v) if v.is_bare(&out) => out = jsonc::remove_member(&out, holder, index),
            _ => break,
        }
    }
    Ok(out)
}

/// Writes Mixtape's record: the names it put in the list, or no key when there are none.
fn set_record(spec: &Listed, text: &str, names: &BTreeSet<String>) -> Result<String, FormatError> {
    let parsed = jsonc::parse(text)?;
    let root = root_of(&parsed)?;
    let mut out = match root.position(spec.record) {
        Some(i) => jsonc::remove_member(text, root, i),
        None => text.to_owned(),
    };
    if !names.is_empty() {
        let parsed = jsonc::parse(&out)?;
        let root = root_of(&parsed)?;
        let list = names
            .iter()
            .map(|n| quoted(n))
            .collect::<Vec<_>>()
            .join(", ");
        out = jsonc::append_members(
            &out,
            root,
            &[NewMember {
                body: format!("{}: [{list}]", quoted(spec.record)),
                note: None,
            }],
        );
    }
    Ok(out)
}

pub(super) fn render(
    spec: &Listed,
    current: Option<&[u8]>,
    off: &BTreeSet<String>,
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
    let found = read(spec, &text)?;
    let same = |a: &str, b: &str| {
        if spec.any_case {
            a.eq_ignore_ascii_case(b)
        } else {
            a == b
        }
    };
    let ours: BTreeSet<String> = found
        .record
        .iter()
        .filter(|n| found.list.iter().any(|e| e == *n))
        .cloned()
        .collect();
    let mut kept = BTreeSet::new();
    for name in &ours {
        if off.contains(name) {
            kept.insert(name.clone());
        } else {
            text = remove(spec, &text, name)?;
        }
    }
    for name in off {
        if !ours.contains(name) && !found.list.iter().any(|e| same(e, name)) {
            text = add(spec, &text, name)?;
            kept.insert(name.clone());
        }
    }
    let recorded: BTreeSet<String> = found.record.iter().cloned().collect();
    if kept != recorded {
        text = set_record(spec, &text, &kept)?;
    }

    if blank {
        let parsed = jsonc::parse(&text)?;
        if root_of(&parsed)?.is_bare(&text) {
            return Ok(Change::Unchanged);
        }
    } else if text == original {
        return Ok(Change::Unchanged);
    }
    let parsed = jsonc::parse(&text)?;
    if root_of(&parsed)?.is_bare(&text) {
        return Ok(Change::Remove);
    }
    Ok(Change::Write(text.into_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &[&str]) -> BTreeSet<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    fn run(spec: &Listed, text: &str, off: &[&str]) -> String {
        match render(spec, Some(text.as_bytes()), &names(off)).unwrap() {
            Change::Write(b) => String::from_utf8(b).unwrap(),
            Change::Unchanged => text.to_owned(),
            Change::Remove => String::new(),
        }
    }

    #[test]
    fn a_new_file_gets_the_nested_list_and_the_record() {
        let Change::Write(b) = render(&GEMINI, None, &names(&["pdf"])).unwrap() else {
            panic!()
        };
        let text = String::from_utf8(b).unwrap();
        assert_eq!(
            text,
            "{\n  \"skills\": {\n    \"disabled\": [\n      \"pdf\"\n    ]\n  },\n  \"mixtape:skills\": [\"pdf\"]\n}\n"
        );
        assert_eq!(
            render(&GEMINI, Some(text.as_bytes()), &names(&[])).unwrap(),
            Change::Remove
        );
    }

    #[test]
    fn nothing_off_and_no_file_writes_nothing() {
        assert_eq!(
            render(&COPILOT, None, &BTreeSet::new()).unwrap(),
            Change::Unchanged
        );
    }

    #[test]
    fn an_owner_entry_in_another_case_is_the_owners() {
        let text = "{\n  \"disabledSkills\": [\"PDF\"]\n}\n";
        assert_eq!(run(&COPILOT, text, &["pdf"]), text);
        let gemini = "{\n  \"skills\": {\"disabled\": [\"PDF\"]}\n}\n";
        assert_eq!(run(&GEMINI, gemini, &["pdf"]), gemini);
    }

    #[test]
    fn a_list_of_something_else_is_refused() {
        let text = "{\"disabledSkills\": \"pdf\"}";
        assert!(render(&COPILOT, Some(text.as_bytes()), &names(&["x"])).is_err());
    }
}
