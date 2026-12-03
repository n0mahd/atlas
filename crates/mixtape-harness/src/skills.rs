//! Skill links: a harness's skills folder holds one entry per skill, and Mixtape's are
//! symlinks into the roots it manages. Planning is pure: the caller reads the folder,
//! this decides, the caller applies the operations.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

/// What sits at `<skills folder>/<name>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entry {
    /// A symlink whose target exists. The target is as read from the link: relative
    /// targets are resolved against the skills folder.
    Link(PathBuf),
    /// A symlink whose target is missing.
    BrokenLink(PathBuf),
    /// A real folder, such as a skill the user installed by hand.
    Dir,
    /// A real folder that was fingerprinted (the caller does that only when it has a
    /// desired skill's name): `mixtape_fs::library::Tree::digest` of its files, present only
    /// when it holds nothing but plain files and folders.
    DirDigest(String),
    /// A regular file or anything else that isn't a link.
    File,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SkillOp {
    CreateLink {
        name: String,
        target: PathBuf,
    },
    ReplaceLink {
        name: String,
        from: PathBuf,
        to: PathBuf,
    },
    RemoveLink {
        name: String,
        target: PathBuf,
    },
    /// Replace a real folder that is an exact copy of the skill's source with the link.
    /// `digest` is what the folder held when planned; the caller checks it again just
    /// before removing anything.
    AdoptDir {
        name: String,
        target: PathBuf,
        digest: String,
    },
}

/// An entry Mixtape wanted to place but won't, because it isn't Mixtape's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SkillConflict {
    /// A real folder or file has the skill's name.
    NotALink { name: String },
    /// A link with the skill's name points outside Mixtape's roots.
    ForeignLink { name: String, target: PathBuf },
    /// The desired source isn't inside a managed root, so Mixtape couldn't recognise
    /// the link as its own later.
    SourceOutsideRoots { name: String, source: PathBuf },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SkillPlan {
    pub ops: Vec<SkillOp>,
    pub conflicts: Vec<SkillConflict>,
}

/// The operations that make `folder` hold exactly the desired Mixtape skills.
///
/// Only links pointing into one of `managed_roots` are ever replaced or removed.
/// Real folders, files and links elsewhere stay; when one has a desired skill's name
/// it is reported as a conflict instead.
#[must_use]
pub fn plan_skill_links(
    folder: &Path,
    current: &BTreeMap<String, Entry>,
    desired: &BTreeMap<String, PathBuf>,
    managed_roots: &[PathBuf],
) -> SkillPlan {
    plan_skill_links_adopting(folder, current, desired, &BTreeMap::new(), managed_roots)
}

/// [`plan_skill_links`], except that a real folder at a desired skill's name whose
/// [`Entry::DirDigest`] equals `source_digests[name]` (an exact copy of the source) is
/// replaced by the link, when the source is in a managed root. A folder with any other
/// contents stays a conflict.
#[must_use]
pub fn plan_skill_links_adopting(
    folder: &Path,
    current: &BTreeMap<String, Entry>,
    desired: &BTreeMap<String, PathBuf>,
    source_digests: &BTreeMap<String, String>,
    managed_roots: &[PathBuf],
) -> SkillPlan {
    let managed = |p: &Path| managed_roots.iter().any(|r| p.starts_with(normalize(r)));
    let mut plan = SkillPlan::default();

    for (name, entry) in current {
        let target = match entry {
            Entry::Link(t) | Entry::BrokenLink(t) => normalize(&folder.join(t)),
            Entry::DirDigest(digest) => {
                match desired.get(name).map(|s| normalize(s)) {
                    Some(source)
                        if managed(&source)
                            && source_digests.get(name).is_some_and(|d| d == digest) =>
                    {
                        plan.ops.push(SkillOp::AdoptDir {
                            name: name.clone(),
                            target: source,
                            digest: digest.clone(),
                        });
                    }
                    Some(_) => plan
                        .conflicts
                        .push(SkillConflict::NotALink { name: name.clone() }),
                    None => {}
                }
                continue;
            }
            Entry::Dir | Entry::File => {
                if desired.contains_key(name) {
                    plan.conflicts
                        .push(SkillConflict::NotALink { name: name.clone() });
                }
                continue;
            }
        };
        if !managed(&target) {
            if desired.contains_key(name) {
                plan.conflicts.push(SkillConflict::ForeignLink {
                    name: name.clone(),
                    target,
                });
            }
            continue;
        }
        match desired.get(name).map(|s| normalize(s)) {
            Some(source) if !managed(&source) => {}
            Some(source) if source == target => {}
            Some(source) => plan.ops.push(SkillOp::ReplaceLink {
                name: name.clone(),
                from: target,
                to: source,
            }),
            None => plan.ops.push(SkillOp::RemoveLink {
                name: name.clone(),
                target,
            }),
        }
    }

    for (name, source) in desired {
        let source = normalize(source);
        if !managed(&source) {
            plan.conflicts.push(SkillConflict::SourceOutsideRoots {
                name: name.clone(),
                source,
            });
        } else if !current.contains_key(name) {
            plan.ops.push(SkillOp::CreateLink {
                name: name.clone(),
                target: source,
            });
        }
    }
    plan
}

/// Resolves `.` and `..` without touching the filesystem.
pub(crate) fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_resolves_dots() {
        assert_eq!(normalize(Path::new("/a/b/./../c")), PathBuf::from("/a/c"));
    }
}

/// Whether a path inside a skill's folder (its parts, from the folder down) is something an
/// agent starts by itself when the folder sits in its skills folder: a plugin manifest
/// (`.claude-plugin/…`), MCP servers (`.mcp.json`) or hooks (`hooks/hooks.json`). Case is
/// ignored, as some disks do. Machines don't install a skill holding one.
#[must_use]
pub fn starts_by_itself(parts: &[&str]) -> bool {
    match parts {
        [first, ..] if first.eq_ignore_ascii_case(".claude-plugin") => true,
        [file] => file.eq_ignore_ascii_case(".mcp.json"),
        [dir, file] => dir.eq_ignore_ascii_case("hooks") && file.eq_ignore_ascii_case("hooks.json"),
        _ => false,
    }
}

#[cfg(test)]
mod starts_tests {
    use super::starts_by_itself;

    #[test]
    fn plugin_files_in_a_skill_folder() {
        for p in [
            &[".claude-plugin", "plugin.json"][..],
            &[".Claude-Plugin"],
            &[".mcp.json"],
            &[".MCP.json"],
            &["hooks", "hooks.json"],
            &["Hooks", "HOOKS.json"],
        ] {
            assert!(starts_by_itself(p), "{p:?}");
        }
        for p in [
            &["SKILL.md"][..],
            &["scripts", ".mcp.json"],
            &["hooks", "x.sh"],
            &["mcp.json"],
        ] {
            assert!(!starts_by_itself(p), "{p:?}");
        }
    }
}
