//! Whether a delegated update may turn a global skill on for an agent, or change the
//! projects it is used in (decision "Optimistic background updates and live skill
//! placement toggles").
//!
//! Turning something on widens what agents read, so it is routine only for a skill the
//! last applied tree already held and that is plain text in every home it has: each of
//! its files, as it will be, would pass as a routine change by itself
//! ([`super::check_routine_path`]: mode `100644`, no code or executable extension, no
//! shebang, strict `SKILL.md` frontmatter with no hooks, no file an agent starts by
//! itself, nothing an existing hook names, zero scanner flags). A skill removed from every
//! home turns nothing on. Project skills, slash commands and subagents always need a tap.

use std::collections::BTreeMap;

use mixtape_core::kernel::Slug;
use mixtape_core::release::SourceId;
use mixtape_git::Repo;

use super::{HookReferences, check_routine_path, collect_hook_references};

/// What the routine check of Knowledge's `placements.toml` may read of the public skills
/// repo, whose skills share the `[global.<name>]` entries with Knowledge's own.
#[derive(Clone, Copy, Debug, Default)]
pub enum PublicSkillsTrees<'a> {
    /// Unknown here: no global skill may be turned on (the safe default).
    #[default]
    Unknown,
    /// The update carries no public skills repo.
    NotInUpdate,
    /// The repo with its last applied tree and the update's tree.
    Trees {
        repo: &'a Repo,
        old_tree: &'a str,
        new_tree: &'a str,
    },
}

/// A global skill whose placement the update widens.
pub(super) struct TurnedOn {
    pub slug: Slug,
    /// "re-enables a switched-off agent" or "changes only-projects".
    pub what: &'static str,
}

type TreeMap = BTreeMap<String, (String, String)>;

/// One repo's two trees, as the routine check reads them.
pub(super) struct Home<'a> {
    pub repo: &'a Repo,
    pub source: &'a SourceId,
    pub old_map: &'a TreeMap,
    pub new_map: &'a TreeMap,
    pub hook_refs: &'a HookReferences,
}

/// Why the skill named `slug` can't be turned on under delegation, or `None` when it can.
///
/// # Errors
/// When a tree or a blob can't be read from git (fail-closed).
pub(super) fn judge(
    knowledge: &Home<'_>,
    public: PublicSkillsTrees<'_>,
    slug: &Slug,
) -> Result<Option<String>, String> {
    let mut verdicts = vec![look(knowledge, &format!("skills/{slug}/"))?];
    match public {
        PublicSkillsTrees::Unknown => {
            return Ok(Some(
                "the public skills repo can't be checked here".to_owned(),
            ));
        }
        PublicSkillsTrees::NotInUpdate => {}
        PublicSkillsTrees::Trees {
            repo,
            old_tree,
            new_tree,
        } => {
            let old_map = tree_map(repo, old_tree)?;
            let new_map = if new_tree == old_tree {
                old_map.clone()
            } else {
                tree_map(repo, new_tree)?
            };
            let hook_refs = collect_hook_references(repo, &old_map);
            let home = Home {
                repo,
                source: &SourceId::PublicSkills,
                old_map: &old_map,
                new_map: &new_map,
                hook_refs: &hook_refs,
            };
            verdicts.push(look(&home, &format!("{slug}/"))?);
        }
    }
    if let Some(why) = verdicts.iter().find_map(|v| match v {
        Look::Refused(why) => Some(why.clone()),
        _ => None,
    }) {
        return Ok(Some(why));
    }
    let present = verdicts.iter().any(|v| matches!(v, Look::Clean));
    let was = verdicts
        .iter()
        .any(|v| matches!(v, Look::Clean | Look::Gone));
    Ok((!present && !was).then(|| "no such skill in the last applied update".to_owned()))
}

enum Look {
    /// Neither tree has it.
    Absent,
    /// The last applied tree had it; the update removes it.
    Gone,
    /// Both trees have it and every file of it is plain text.
    Clean,
    /// It can't be turned on, and why.
    Refused(String),
}

fn look(home: &Home<'_>, prefix: &str) -> Result<Look, String> {
    let had = home.old_map.keys().any(|p| p.starts_with(prefix));
    let files: Vec<(&String, &(String, String))> = home
        .new_map
        .iter()
        .filter(|(p, _)| p.starts_with(prefix))
        .collect();
    if files.is_empty() {
        return Ok(if had { Look::Gone } else { Look::Absent });
    }
    if !had {
        return Ok(Look::Refused(
            "it is new in this update, not one the last update held".to_owned(),
        ));
    }
    let mut why = Vec::new();
    let mut ignored = Vec::new();
    for (path, entry) in files {
        check_routine_path(
            home.repo,
            home.source,
            path,
            home.old_map,
            Some(entry),
            home.hook_refs,
            &mut why,
            &mut ignored,
        )?;
    }
    Ok(if why.is_empty() {
        Look::Clean
    } else {
        Look::Refused(format!(
            "it isn't plain text ({})",
            why.iter()
                .map(|r| r.trim_end_matches(" (requires a passkey tap)"))
                .collect::<Vec<_>>()
                .join("; ")
        ))
    })
}

fn tree_map(repo: &Repo, tree: &str) -> Result<TreeMap, String> {
    Ok(repo
        .list_tree(tree)
        .map_err(|e| format!("couldn't read the public skills tree: {e}"))?
        .into_iter()
        .map(|(mode, oid, path)| (path, (mode, oid)))
        .collect())
}
