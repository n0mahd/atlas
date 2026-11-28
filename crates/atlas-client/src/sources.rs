//! Local copies of a release's sources, at `<sources>/<key>`, each checked out at the
//! pinned commit only once its tree matches the release. The git remotes are untrusted
//! storage; the pinned tree is what counts. A copy's files are read-only between checkouts
//! (`atlas_git::Repo::checkout_detached`), and anything changed or added in one on this
//! machine is kept ([`crate::keep`]) before the copy is reset.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use atlas_core::release::{Manifest, Source, SourceId};
use atlas_fs::library::{MAX_BYTES, read_tree};
use atlas_git::Repo;

use crate::display;
use crate::keep::Keeper;

/// The folder name of a source's local copy.
#[must_use]
pub fn key(id: &SourceId) -> String {
    match id {
        SourceId::Knowledge => "knowledge".to_owned(),
        SourceId::PublicSkills => "public-skills".to_owned(),
        SourceId::Project(slug) => format!("project-{slug}"),
    }
}

fn label(id: &SourceId) -> String {
    match id {
        SourceId::Knowledge => "the knowledge repo".to_owned(),
        SourceId::PublicSkills => "the public skills repo".to_owned(),
        SourceId::Project(slug) => format!("project {slug}"),
    }
}

/// Skills, instructions and hooks come from these; the others are fetched for later.
fn feeds_home(id: &SourceId) -> bool {
    matches!(id, SourceId::Knowledge | SourceId::PublicSkills)
}

/// The local copies that are ready to use, and what went wrong with the others.
#[derive(Clone, Debug, Default)]
pub struct Copies {
    pub dirs: BTreeMap<SourceId, PathBuf>,
    pub problems: Vec<String>,
    /// Files changed or added in a copy on this machine, kept before the copy was reset:
    /// each original and where its copy is.
    pub kept: Vec<(PathBuf, PathBuf)>,
}

fn fetch_and_check(source: &Source, dir: &Path) -> Result<Repo, String> {
    let fail = |e: atlas_git::GitError| format!("couldn't fetch {}: {e}", label(&source.id));
    let repo = Repo::clone_or_open(&source.remote, dir).map_err(fail)?;
    repo.fetch_commit(source.commit.as_str()).map_err(fail)?;
    let tree = repo.tree_of(source.commit.as_str()).map_err(fail)?;
    if tree != source.tree.as_str() {
        return Err(format!(
            "{} at commit {} has tree {tree}, but the update pins {}; not using it",
            label(&source.id),
            source.commit.as_str(),
            source.tree
        ));
    }
    Ok(repo)
}

/// Keeps every path in the copy at `dir` that `git status` named (`changes`), through
/// `keeper`, before the checkout discards them. Paths that are gone (deleted) hold nothing
/// to keep. Anything a copy can't carry (a link, an unreadable or too big file) refuses,
/// so nothing is reset.
fn keep_changes(
    dir: &Path,
    changes: &[String],
    keeper: &Keeper,
    home: &Path,
) -> Result<Vec<(PathBuf, PathBuf)>, String> {
    let mut kept = Vec::new();
    for rel in changes {
        let path = dir.join(rel);
        let shown = display(home, &path);
        let copy = match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("{shown} can't be read ({e})")),
            Ok(m) if m.is_file() => {
                let bytes = read_bounded(&path).map_err(|e| format!("{shown} {e}"))?;
                keeper.file(&path, &bytes)
            }
            Ok(m) if m.is_dir() => read_tree(&path)
                .map_err(|e| e.to_string())
                .and_then(|tree| keeper.folder(&path, &tree)),
            Ok(_) => Err("it is a link or a special file, which a copy can't carry".to_owned()),
        }
        .map_err(|e| format!("{shown} couldn't be kept ({e})"))?;
        kept.push((path, copy));
    }
    Ok(kept)
}

fn read_bounded(path: &Path) -> Result<Vec<u8>, String> {
    let m = fs::symlink_metadata(path).map_err(|e| format!("can't be read ({e})"))?;
    if m.len() > MAX_BYTES {
        return Err("is too big to keep a copy of".to_owned());
    }
    fs::read(path).map_err(|e| format!("can't be read ({e})"))
}

/// Checks out a fetched copy at the source's commit, keeping first whatever was changed or
/// added in it on this machine.
fn check_out(
    source: &Source,
    repo: &Repo,
    dir: &Path,
    keeper: &Keeper,
    kept: &mut Vec<(PathBuf, PathBuf)>,
) -> Result<(), String> {
    let home = keeper.home().to_path_buf();
    repo.checkout_detached(source.commit.as_str(), |changes| {
        kept.extend(keep_changes(dir, changes, keeper, &home)?);
        Ok(())
    })
    .map_err(|e| format!("couldn't check out {}: {e}", label(&source.id)))
}

/// Fetches every source and checks its tree before checking any of them out, so a
/// release whose knowledge or public skills don't match leaves every copy as it was.
/// Whatever was changed or added in a copy is kept through `keeper` before that copy is
/// reset ([`Copies::kept`]); if it can't be, the copy stays as it is.
///
/// # Errors
/// The knowledge or public skills source couldn't be fetched, doesn't match or couldn't
/// be checked out: the whole release is refused. A project source that fails is only a
/// problem.
pub fn sync(manifest: &Manifest, sources_dir: &Path, keeper: &Keeper) -> Result<Copies, String> {
    let mut copies = Copies::default();
    let mut ready = Vec::new();
    for source in &manifest.sources {
        let dir = sources_dir.join(key(&source.id));
        match fetch_and_check(source, &dir) {
            Ok(repo) => ready.push((source, repo, dir)),
            Err(e) if feeds_home(&source.id) => return Err(e),
            Err(e) => copies.problems.push(e),
        }
    }
    for (source, repo, dir) in ready {
        match check_out(source, &repo, &dir, keeper, &mut copies.kept) {
            Ok(()) => {
                copies.dirs.insert(source.id.clone(), dir);
            }
            Err(e) if feeds_home(&source.id) => return Err(e),
            Err(e) => copies.problems.push(e),
        }
    }
    Ok(copies)
}

/// For a dry run: the copies as they stand. A copy that skills, instructions and hooks
/// come from and that isn't here yet is fetched and checked out first (it is Atlas's own,
/// and no agent reads it before a real run links it), so the plan is the whole first run.
/// Notes each copy that isn't at the release's commit yet, and each fetched.
#[must_use]
pub fn existing(manifest: &Manifest, sources_dir: &Path, keeper: &Keeper) -> (Copies, Vec<String>) {
    let mut copies = Copies::default();
    let mut notes = Vec::new();
    for source in &manifest.sources {
        let dir = sources_dir.join(key(&source.id));
        if Repo::open(&dir).is_err() {
            if !feeds_home(&source.id) || dir.join(".git").exists() {
                notes.push(format!(
                    "{} has no local copy yet; a real run fetches it first",
                    label(&source.id)
                ));
                continue;
            }
            let fetched = fetch_and_check(source, &dir)
                .and_then(|repo| check_out(source, &repo, &dir, keeper, &mut copies.kept));
            match fetched {
                Ok(()) => {
                    notes.push(format!(
                        "fetched {} to plan from; agents use it only once a real run links it",
                        label(&source.id)
                    ));
                    copies.dirs.insert(source.id.clone(), dir);
                }
                Err(e) => copies.problems.push(e),
            }
            continue;
        }
        let Ok(repo) = Repo::open(&dir) else { continue };
        if repo.head().map(|(c, _)| c).ok().as_deref() != Some(source.commit.as_str()) {
            notes.push(format!(
                "the local copy of {} isn't at this update's commit yet; this plan uses it as it stands",
                label(&source.id)
            ));
        }
        copies.dirs.insert(source.id.clone(), dir);
    }
    (copies, notes)
}
