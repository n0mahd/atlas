//! Client-side cryptographic scope enforcement for delegated releases.
//!
//! `mixtaped` never trusts the hub's word that a delegated update is routine. Before
//! checking out any copy or touching any harness for a [`TrustLevel::Delegated`] release,
//! this module independently verifies:
//!
//! 1. Trusted owner keys are unchanged (`manifest.owner_keys == state.owner_keys`).
//! 2. Registered project remotes are unchanged (`manifest.projects == state.last_projects`).
//! 3. No new source repository is introduced (every source already has a previously applied
//!    tree at `refs/mixtape/applied^{tree}` and was present in `state.last_sources`).
//! 4. Every added, modified, deleted, or mode-changed path between the previously applied
//!    tree and the newly fetched verified tree passes [`mixtape_fs::review::routine_diff_reasons`]:
//!    no `hooks/`, no `mcp.toml`, no skill auto-start files, no executable (`100755`) files,
//!    no symlinks (`120000`), no `commands/` or `agents/` that fail to parse or can run by
//!    themselves, no frontmatter hooks, no file over 1 MiB, and zero content-scanner flags.
//!
//! If any check fails, the entire release is refused without modifying any harness, copy,
//! or client state.

use mixtape_core::release::{Manifest, Source, SourceId};
use mixtape_git::Repo;

use crate::config::State;

fn source_label(id: &SourceId) -> String {
    match id {
        SourceId::Knowledge => "the knowledge repo".to_owned(),
        SourceId::PublicSkills => "the public skills repo".to_owned(),
        SourceId::Project(slug) => format!("project {slug}"),
    }
}

/// Checks manifest-level invariants for a delegated release before fetching or applying
/// anything.
///
/// # Errors
/// Plain-English explanation of why the update requires an owner passkey tap.
pub fn check_manifest(manifest: &Manifest, state: &State) -> Result<(), String> {
    if state.last_applied.is_none() {
        return Err(
            "the first update on this machine must be signed with an owner passkey, not a delegation"
                .to_owned(),
        );
    }
    if manifest.owner_keys != state.owner_keys {
        return Err(
            "delegated updates cannot add, remove, or modify trusted owner passkeys; tap your passkey on the hub to send this update"
                .to_owned(),
        );
    }
    if manifest.projects != state.last_projects {
        return Err(
            "delegated updates cannot add, remove, or repoint project remotes; tap your passkey on the hub to send this update"
                .to_owned(),
        );
    }
    if !state.last_sources.is_empty() {
        for source in &manifest.sources {
            if !state.last_sources.contains(&source.id) {
                return Err(format!(
                    "delegated updates cannot introduce a new source repo ({}); tap your passkey on the hub to send this update",
                    source_label(&source.id)
                ));
            }
        }
    }
    Ok(())
}

/// Compares a newly fetched, tree-hash-verified source tree against its previously applied
/// tree (`refs/mixtape/applied^{tree}`) and refuses any change outside routine scope.
///
/// # Errors
/// Plain-English explanation listing every non-routine change that requires an owner
/// passkey tap.
pub fn check_source_tree(repo: &Repo, source: &Source) -> Result<(), String> {
    let old_tree = repo
        .applied_tree()
        .map_err(|e| {
            format!(
                "couldn't read previously applied tree for {}: {e}",
                source_label(&source.id)
            )
        })?
        .ok_or_else(|| {
            format!(
                "delegated updates cannot introduce a new source repo ({}) without a previously applied tree; tap your passkey on the hub to send this update",
                source_label(&source.id)
            )
        })?;

    let reasons =
        mixtape_fs::review::routine_diff_reasons(repo, &source.id, &old_tree, source.tree.as_str())
            .map_err(|e| {
                format!(
                    "couldn't verify routine scope for {}: {e}",
                    source_label(&source.id)
                )
            })?;

    if !reasons.is_empty() {
        return Err(format!(
            "this delegated update goes outside routine sync scope and needs an owner passkey tap: {}",
            reasons.join("; ")
        ));
    }
    Ok(())
}
