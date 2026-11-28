//! The plan for one login: which links and files each present harness needs. Reading
//! the current state happens here; deciding is `atlas-harness`'s pure functions.

mod mcp;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use atlas_core::kernel::HarnessKind;
use atlas_harness::hooks::{ManagedHook, antigravity_hooks, claude_settings, codex_hooks};
use atlas_harness::instructions::{
    InstructionAction, InstructionConflict, InstructionFile, plan_claude_md, plan_instruction_link,
};
use atlas_harness::skills::{Entry, SkillConflict, SkillOp, plan_skill_links};
use atlas_harness::{Change, Layout, layouts};

use crate::desired::Desired;
use crate::display;

const MAX_FILE: u64 = 1024 * 1024;

/// One change on disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    CreateDir(PathBuf),
    CreateLink {
        path: PathBuf,
        target: PathBuf,
    },
    ReplaceLink {
        path: PathBuf,
        from: PathBuf,
        to: PathBuf,
    },
    RemoveLink {
        path: PathBuf,
        target: PathBuf,
    },
    WriteFile {
        path: PathBuf,
        bytes: Vec<u8>,
        why: &'static str,
        /// What the file must still hold when the step runs.
        before: Before,
        /// What the write does to entries, named for a dry run ("adds notes; removes
        /// cua"). Empty when there is nothing to name.
        detail: String,
    },
    RemoveFile {
        path: PathBuf,
        why: &'static str,
        before: Before,
    },
    /// Before Atlas first edits an agent's own config file, a copy of it as it was,
    /// written once next to it and never overwritten.
    KeepCopy {
        of: PathBuf,
        to: PathBuf,
        bytes: Vec<u8>,
    },
    /// Removes an empty folder Atlas made.
    RemoveDir {
        path: PathBuf,
        why: &'static str,
    },
}

impl Action {
    /// The change in plain words.
    #[must_use]
    pub fn describe(&self, home: &Path) -> String {
        let d = |p: &Path| display(home, p);
        match self {
            Self::CreateDir(p) => format!("create folder {}", d(p)),
            Self::CreateLink { path, target } => format!("link {} → {}", d(path), d(target)),
            Self::ReplaceLink { path, from, to } => {
                format!("repoint {} from {} to {}", d(path), d(from), d(to))
            }
            Self::RemoveLink { path, target } => {
                format!("remove link {} (it pointed at {})", d(path), d(target))
            }
            Self::WriteFile {
                path, why, detail, ..
            } => {
                if detail.is_empty() {
                    format!("write {} ({why})", d(path))
                } else {
                    format!("write {} ({why}: {detail})", d(path))
                }
            }
            Self::RemoveFile { path, why, .. } => format!("remove {} ({why})", d(path)),
            Self::KeepCopy { of, to, .. } => {
                format!(
                    "keep a copy of {} at {} before Atlas first changes it",
                    d(of),
                    d(to)
                )
            }
            Self::RemoveDir { path, why } => format!("remove folder {} ({why})", d(path)),
        }
    }
}

/// What a file must still hold when a step runs, so a change made after planning is
/// never written over: the step fails, and the next run plans again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Before {
    /// Not checked (links, instruction imports and hooks).
    Unchecked,
    /// The file must not exist.
    Missing,
    /// The file must hold exactly these bytes.
    Bytes(Vec<u8>),
}

impl Before {
    /// What the plan read: the file's bytes, or that there was none.
    #[must_use]
    pub fn of(current: Option<&[u8]>) -> Self {
        current.map_or(Self::Missing, |b| Self::Bytes(b.to_vec()))
    }
}

#[derive(Clone, Debug, Default)]
pub struct Plan {
    pub actions: Vec<Action>,
    /// Things Atlas wanted to change but won't, because they aren't its own.
    pub conflicts: Vec<String>,
    /// What the MCP part found, for the report.
    pub mcp: McpNotes,
}

/// MCP servers skipped on this machine and set up by hand, by name, for the report.
#[derive(Clone, Debug, Default)]
pub struct McpNotes {
    pub skipped: BTreeSet<String>,
    pub by_hand: BTreeMap<HarnessKind, BTreeSet<String>>,
}

impl Plan {
    fn ensure_dir(&mut self, dir: &Path) {
        let planned = self
            .actions
            .iter()
            .any(|a| matches!(a, Action::CreateDir(d) if d == dir));
        if !planned && fs::symlink_metadata(dir).is_err() {
            self.actions.push(Action::CreateDir(dir.to_path_buf()));
        }
    }
}

/// Why a harness config file wasn't read.
enum ConfigError {
    Link,
    NotSmallFile,
    Io(io::Error),
}

impl ConfigError {
    fn describe(&self, shown: &str) -> String {
        match self {
            Self::Link => format!("{shown} is a link; Atlas doesn't write through it"),
            Self::NotSmallFile => format!("{shown} isn't a small regular file; left alone"),
            Self::Io(e) => format!("can't read {shown}: {e}"),
        }
    }
}

/// A harness config file's bytes, None when it is missing. Links, folders and files over
/// 1 MiB aren't read.
fn read_config(path: &Path) -> Result<Option<Vec<u8>>, ConfigError> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(ConfigError::Io(e)),
        Ok(m) if m.file_type().is_symlink() => Err(ConfigError::Link),
        Ok(m) if !m.is_file() || m.len() > MAX_FILE => Err(ConfigError::NotSmallFile),
        Ok(_) => fs::read(path).map(Some).map_err(ConfigError::Io),
    }
}

/// The file Atlas writes a harness's hooks to. Grok Build reads a folder of hook files,
/// so Atlas keeps its own, `atlas.json`, beside the owner's.
#[must_use]
pub fn hook_file(kind: HarnessKind, config: &Path) -> PathBuf {
    if kind == HarnessKind::Grok {
        config.join("atlas.json")
    } else {
        config.to_path_buf()
    }
}

/// The harnesses set up for this login. T3 Code reads the others' files.
#[must_use]
pub fn present(home: &Path) -> Vec<&'static Layout> {
    layouts()
        .iter()
        .filter(|l| l.kind != HarnessKind::T3 && home.join(l.marker).exists())
        .collect()
}

/// Plans every present harness: skill and subagent links, instruction files and hook
/// configs.
#[must_use]
pub fn plan(home: &Path, desired: &Desired, managed_roots: &[PathBuf]) -> Plan {
    let mut plan = Plan::default();
    let harnesses = present(home);
    // Each harness needs the links in one folder it reads. A harness that already reads a
    // folder getting them (OpenCode reads Claude's and Codex's) gets nothing more, and a
    // harness's other folders are left alone, or it would see every skill twice (Codex
    // reads both ~/.agents/skills and ~/.codex/skills).
    let mut linked: BTreeSet<&str> = BTreeSet::new();
    for layout in &harnesses {
        if layout.skill_dirs.iter().any(|d| linked.contains(d)) {
            continue;
        }
        if let Some(dir) = layout.skill_dirs.first() {
            linked.insert(dir);
            link_dir(
                &mut plan,
                home,
                &home.join(dir),
                &desired.skills,
                managed_roots,
                "skill",
            );
        }
    }
    let claude = harnesses.iter().any(|l| l.kind == HarnessKind::ClaudeCode);
    for layout in &harnesses {
        // Subagents: only Claude Code's format is known so far (HARNESSES.md).
        if let Some(dir) = layout.agent_dir {
            link_dir(
                &mut plan,
                home,
                &home.join(dir),
                &desired.agents,
                managed_roots,
                "subagent",
            );
        }
        if let Some(store) = &desired.instructions {
            for file in layout.instruction_files {
                instruction(
                    &mut plan,
                    home,
                    layout.kind,
                    &home.join(file),
                    store,
                    managed_roots,
                );
            }
        }
        if let Some(config) = layout.hook_config {
            let mut wanted = desired.hooks_for(layout.kind);
            if layout.kind == HarnessKind::Grok && claude {
                // Grok Build also runs ~/.claude/settings.json's hooks, so only hooks Claude's
                // copy doesn't carry go in its own file; the rest would run twice.
                let via_claude = desired.hooks_for(HarnessKind::ClaudeCode);
                wanted.retain(|h| !via_claude.iter().any(|c| c.name == h.name));
            }
            hooks(
                &mut plan,
                home,
                layout.kind,
                &hook_file(layout.kind, &home.join(config)),
                &wanted,
            );
        }
    }
    if let Some(servers) = &desired.mcp {
        mcp::plan(&mut plan, home, &harnesses, servers, managed_roots);
    }
    plan
}

fn read_entries(dir: &Path) -> io::Result<BTreeMap<String, Entry>> {
    let mut out = BTreeMap::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)?;
        let item = if meta.file_type().is_symlink() {
            let target = fs::read_link(&path)?;
            if fs::metadata(&path).is_ok() {
                Entry::Link(target)
            } else {
                Entry::BrokenLink(target)
            }
        } else if meta.is_dir() {
            Entry::Dir
        } else {
            Entry::File
        };
        out.insert(name, item);
    }
    Ok(out)
}

/// Links `wanted` (entry name → source) into `dir` by the skill-link rules; `noun` says
/// what they are in the conflicts.
fn link_dir(
    plan: &mut Plan,
    home: &Path,
    dir: &Path,
    wanted: &BTreeMap<String, PathBuf>,
    roots: &[PathBuf],
    noun: &str,
) {
    let shown = display(home, dir);
    let current = match fs::symlink_metadata(dir) {
        Ok(m) if m.file_type().is_symlink() => {
            plan.conflicts.push(format!(
                "{shown} is a link to another folder; Atlas leaves it and its {noun}s alone"
            ));
            return;
        }
        Ok(m) if !m.is_dir() => {
            plan.conflicts
                .push(format!("{shown} isn't a folder; Atlas leaves it alone"));
            return;
        }
        Ok(_) => match read_entries(dir) {
            Ok(entries) => entries,
            Err(e) => {
                plan.conflicts.push(format!("can't read {shown}: {e}"));
                return;
            }
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            if !wanted.is_empty() {
                plan.ensure_dir(dir);
            }
            BTreeMap::new()
        }
        Err(e) => {
            plan.conflicts.push(format!("can't read {shown}: {e}"));
            return;
        }
    };
    let skills = plan_skill_links(dir, &current, wanted, roots);
    for op in skills.ops {
        plan.actions.push(match op {
            SkillOp::CreateLink { name, target } => Action::CreateLink {
                path: dir.join(name),
                target,
            },
            SkillOp::ReplaceLink { name, from, to } => Action::ReplaceLink {
                path: dir.join(name),
                from,
                to,
            },
            SkillOp::RemoveLink { name, target } => Action::RemoveLink {
                path: dir.join(name),
                target,
            },
        });
    }
    for c in skills.conflicts {
        plan.conflicts.push(match c {
            SkillConflict::NotALink { name } => format!(
                "{shown}/{name} is your own folder or file, so Atlas didn't link its {noun} {name} there"
            ),
            SkillConflict::ForeignLink { name, target } => format!(
                "{shown}/{name} links to {}, which Atlas doesn't manage, so it was left alone",
                display(home, &target)
            ),
            SkillConflict::SourceOutsideRoots { name, source } => format!(
                "{noun} {name} at {} is outside Atlas's folders, so it wasn't linked",
                display(home, &source)
            ),
        });
    }
}

/// What sits at an instruction file's path, or why Atlas won't touch it.
fn read_instruction(file: &Path) -> Result<InstructionFile, String> {
    match fs::symlink_metadata(file) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(InstructionFile::Missing),
        Err(e) => Err(e.to_string()),
        Ok(m) if m.file_type().is_symlink() => fs::read_link(file)
            .map(InstructionFile::Link)
            .map_err(|e| e.to_string()),
        Ok(m) if !m.is_file() => Err("it isn't a regular file".to_owned()),
        Ok(m) if m.len() > MAX_FILE => Err("it is larger than 1 MiB".to_owned()),
        Ok(_) => fs::read_to_string(file)
            .map(InstructionFile::File)
            .map_err(|e| e.to_string()),
    }
}

fn instruction(
    plan: &mut Plan,
    home: &Path,
    kind: HarnessKind,
    file: &Path,
    store: &Path,
    roots: &[PathBuf],
) {
    let shown = display(home, file);
    let current = match read_instruction(file) {
        Ok(c) => c,
        Err(e) => {
            plan.conflicts.push(format!("{shown} was left alone: {e}"));
            return;
        }
    };
    let action = if kind == HarnessKind::ClaudeCode {
        plan_claude_md(file, &current, store, roots, home)
    } else {
        plan_instruction_link(file, &current, store, roots)
    };
    let parent = file.parent().unwrap_or(home);
    match action {
        InstructionAction::Keep => {}
        InstructionAction::CreateLink { target } => {
            plan.ensure_dir(parent);
            plan.actions.push(Action::CreateLink {
                path: file.to_path_buf(),
                target,
            });
        }
        InstructionAction::ReplaceLink { from, to } => plan.actions.push(Action::ReplaceLink {
            path: file.to_path_buf(),
            from,
            to,
        }),
        InstructionAction::Write(bytes) => {
            plan.ensure_dir(parent);
            plan.actions.push(Action::WriteFile {
                path: file.to_path_buf(),
                bytes,
                why: "add the import of the global instructions",
                before: Before::Unchecked,
                detail: String::new(),
            });
        }
        InstructionAction::Conflict(c) => plan.conflicts.push(match c {
            InstructionConflict::UserFile => format!(
                "{shown} is your own file, so Atlas didn't link the global instructions there"
            ),
            InstructionConflict::ForeignLink { target } => format!(
                "{shown} links to {}, which Atlas doesn't manage, so it was left alone",
                display(home, &target)
            ),
            InstructionConflict::UnimportablePath => format!(
                "{shown}: the global instructions' path has a space, so Claude Code can't import it"
            ),
        }),
    }
}

fn hooks(plan: &mut Plan, home: &Path, kind: HarnessKind, config: &Path, wanted: &[ManagedHook]) {
    // Atlas writes hooks only in these formats; other harnesses' hook files are only read.
    // Grok Build's hook files use Claude Code's shape.
    let render = match kind {
        HarnessKind::ClaudeCode | HarnessKind::Grok => claude_settings,
        HarnessKind::Codex => codex_hooks,
        HarnessKind::Antigravity => antigravity_hooks,
        _ => return,
    };
    let shown = display(home, config);
    let current = match read_config(config) {
        Ok(c) => c,
        Err(ConfigError::Link) => {
            if !wanted.is_empty() {
                plan.conflicts.push(format!(
                    "{shown} is a link; Atlas doesn't write hooks through it"
                ));
            }
            return;
        }
        Err(e) => {
            plan.conflicts.push(e.describe(&shown));
            return;
        }
    };
    match render(current.as_deref(), wanted) {
        Ok(Change::Unchanged) => {}
        Ok(Change::Write(bytes)) => {
            plan.ensure_dir(config.parent().unwrap_or(home));
            plan.actions.push(Action::WriteFile {
                path: config.to_path_buf(),
                bytes,
                why: "update Atlas's hooks",
                before: Before::Unchecked,
                detail: String::new(),
            });
        }
        Ok(Change::Remove) => plan.actions.push(Action::RemoveFile {
            path: config.to_path_buf(),
            why: "Atlas's hooks were all it held",
            before: Before::Unchecked,
        }),
        Err(e) => plan.conflicts.push(format!("{shown} was left alone: {e}")),
    }
}
