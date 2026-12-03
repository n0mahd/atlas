//! Local copies of a release's sources, at `<sources>/<key>`, each checked out at the
//! pinned commit only once its tree matches the release. The git remotes are untrusted
//! storage; the pinned tree is what counts. A copy's files are read-only between checkouts
//! (`mixtape_git::Repo::checkout_detached`), and anything changed or added in one on this
//! machine is kept ([`crate::keep`]) before the copy is reset.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use std::os::unix::fs::PermissionsExt as _;

use mixtape_core::release::{Source, SourceId};
use mixtape_fs::library::{MAX_BYTES, read_tree};
use mixtape_git::{Content, LocalChange, Recovered, Repo};
use mixtape_verify::ApplicableRelease;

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
    /// Worth saying: an interrupted run's copy put back, what a dry run would keep.
    pub notes: Vec<String>,
    /// Files changed or added in a copy on this machine, kept before the copy was reset:
    /// each original and where its copy is. Kept even when a later copy refuses.
    pub kept: Vec<(PathBuf, PathBuf)>,
    /// Why the update can't be applied: the knowledge or public skills copy couldn't be
    /// fetched, checked or brought to its commit.
    pub refused: Option<String>,
}

fn fetch_and_check(source: &Source, dir: &Path) -> Result<Repo, String> {
    let fail = |e: mixtape_git::GitError| format!("couldn't fetch {}: {e}", label(&source.id));
    let repo = Repo::clone_or_open(&source.remote, dir).map_err(|e| match e {
        // Part of it was removed by hand (its folders are read-only, so `rm -rf` alone
        // stops half way): say how to finish, and the next run fetches it again.
        mixtape_git::GitError::NotARepo(_) if dir.exists() => format!(
            "the local copy of {} at {} is only partly there; finish removing it with \
             `chmod -R u+w {d} && rm -rf {d}` and the next run fetches it again",
            label(&source.id),
            dir.display(),
            d = dir.display()
        ),
        e => fail(e),
    })?;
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

/// Keeps every [`LocalChange`] of the copy at `dir` through `keeper`, under its path in
/// the copy, before the checkout removes the old tree. Anything a copy can't carry (a
/// link, a file over the library limits, an entry that vanished) refuses, naming it, so
/// nothing is reset.
fn keep_changes(
    dir: &Path,
    changes: &[LocalChange],
    keeper: &Keeper,
) -> Result<Vec<(PathBuf, PathBuf)>, String> {
    let home = keeper.home();
    let mut kept = Vec::new();
    for change in changes {
        let original = dir.join(&change.path);
        let shown = display(home, &original);
        let copy = match &change.content {
            Content::InGit {
                bytes, executable, ..
            } => keeper.file(&original, bytes, *executable),
            Content::OnDisk(at) => match fs::symlink_metadata(at) {
                Ok(m) if m.is_file() => read_bounded(at).and_then(|bytes| {
                    keeper.file(&original, &bytes, m.permissions().mode() & 0o111 != 0)
                }),
                Ok(m) if m.is_dir() => read_tree(at)
                    .map_err(|e| e.to_string())
                    .and_then(|tree| keeper.folder(&original, &tree)),
                Ok(_) => {
                    let folder = original
                        .parent()
                        .map_or_else(String::new, |p| display(home, p));
                    return Err(format!(
                        "{shown} is a link or a special file, which mixtaped can't keep a copy \
                         of: remove it (`chmod u+w {folder} && rm {shown}`) and the next run \
                         updates the copy (Mixtape's copies are read-only, so nothing should be \
                         installed in them)"
                    ));
                }
                Err(e) => Err(format!("it was listed but can't be read ({e})")),
            },
        }
        .map_err(|e| format!("{shown} couldn't be kept ({e}); move it out of Mixtape's copy to let mixtaped update it"))?;
        kept.push((original, copy));
    }
    Ok(kept)
}

fn read_bounded(path: &Path) -> Result<Vec<u8>, String> {
    let m = fs::symlink_metadata(path).map_err(|e| format!("it can't be read ({e})"))?;
    if m.len() > MAX_BYTES {
        return Err("it is too big to keep a copy of".to_owned());
    }
    fs::read(path).map_err(|e| format!("it can't be read ({e})"))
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
    repo.checkout_detached(source.commit.as_str(), |changes| {
        kept.extend(keep_changes(dir, changes, keeper)?);
        Ok(())
    })
    .map_err(|e| format!("couldn't check out {}: {e}", label(&source.id)))
}

/// What putting back interrupted updates found, for the pass.
#[derive(Debug, Default)]
pub struct Recovery {
    /// Said this pass.
    pub lines: Vec<String>,
    /// Sent to the hub with every report while it lasts (said once, the first time).
    pub standing: Vec<String>,
    /// Saves an interrupted checkout's new tree held, kept: each original and its copy.
    pub kept: Vec<(PathBuf, PathBuf)>,
}

/// Puts back every copy an interrupted update left aside in `sources_dir`
/// (`.<key>.mixtape-<pid>-<n>`), before anything else in a pass, whether or not the hub can
/// be reached, keeping through `keeper` whatever an unfinished new tree held. An old tree
/// left for the owner is reported with every report and said once: a marker beside it
/// (`<tree>.reported`) records that it was, and goes when the tree does.
#[must_use]
pub fn recover_all(sources_dir: &Path, keeper: &Keeper) -> Recovery {
    let mut out = Recovery::default();
    let mut keys = std::collections::BTreeSet::new();
    for entry in fs::read_dir(sources_dir).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let Some(rest) = name.strip_prefix('.') else {
            continue;
        };
        if let Some(tree) = rest
            .strip_suffix(".reported")
            .map(|t| sources_dir.join(format!(".{t}")))
        {
            if fs::symlink_metadata(&tree).is_err() {
                let _ = fs::remove_file(entry.path());
            }
            continue;
        }
        if let Some((key, _)) = rest.rsplit_once(".mixtape-") {
            keys.insert(key.to_owned());
        }
    }
    for key in keys {
        let dir = sources_dir.join(&key);
        let found = Repo::recover(&dir, |changes| {
            out.kept.extend(keep_changes(&dir, changes, keeper)?);
            Ok(())
        });
        for r in found {
            match r {
                Recovered::PutBack(_) => out.lines.push(format!(
                    "put back Mixtape's copy {} that an interrupted update had moved aside",
                    dir.display()
                )),
                Recovered::Undone(_) => out.lines.push(format!(
                    "undid an interrupted update of Mixtape's copy {}; it is as it was before",
                    dir.display()
                )),
                Recovered::Left(tree) => standing(
                    &mut out,
                    &tree,
                    &format!(
                        "an interrupted update left Mixtape's old copy at '{t}'. What it held was \
                         kept, but something may have been saved there since: look, then remove \
                         it with `chmod -R u+w '{t}' && rm -rf '{t}'`",
                        t = tree.display()
                    ),
                ),
                Recovered::Unkept(tree) => standing(
                    &mut out,
                    &tree,
                    &format!(
                        "an update that failed left a new copy at '{t}' holding something saved \
                         there that mixtaped couldn't keep: look, keep what you need, then remove it \
                         with `chmod -R u+w '{t}' && rm -rf '{t}'`",
                        t = tree.display()
                    ),
                ),
                Recovered::Failed(tree, why) => standing(
                    &mut out,
                    &tree,
                    &format!(
                        "an interrupted update left Mixtape's copy at '{t}', and it couldn't be put \
                         back ({why}). Look, then remove it with `chmod -R u+w '{t}' && rm -rf '{t}'`",
                        t = tree.display()
                    ),
                ),
            }
        }
    }
    out
}

/// Reports `what` about the tree at `tree` with every report, and says it the first time.
fn standing(out: &mut Recovery, tree: &Path, what: &str) {
    let mut marker = tree.as_os_str().to_owned();
    marker.push(".reported");
    let marker = PathBuf::from(marker);
    if fs::symlink_metadata(&marker).is_err() {
        out.lines.push(what.to_owned());
        let _ = fs::write(&marker, "");
    }
    out.standing.push(what.to_owned());
}

/// Fetches every source and checks its tree before checking any of them out, so a
/// release whose knowledge or public skills don't match leaves every copy as it was.
/// Whatever was changed or added in a copy is kept through `keeper` before that copy is
/// reset ([`Copies::kept`]); if it can't be, the copy stays as it is. When the knowledge
/// or public skills copy can't be used, [`Copies::refused`] says why and the update must
/// not be applied; what was kept on the way is still listed.
///
/// It takes only an [`ApplicableRelease`], so nothing fetches or checks out an update whose
/// signature wasn't checked. A plain [`SignedRelease`](mixtape_core::release::SignedRelease)
/// doesn't compile here:
///
/// ```compile_fail
/// # use mixtape_core::release::SignedRelease;
/// fn apply_unchecked(
///     signed: &SignedRelease,
///     dir: &std::path::Path,
///     keeper: &mixtape_client::keep::Keeper,
/// ) {
///     let _ = mixtape_client::sources::sync(signed, dir, keeper);
/// }
/// ```
///
/// and nor does a bare [`Manifest`](mixtape_core::release::Manifest):
///
/// ```compile_fail
/// # use mixtape_core::release::Manifest;
/// fn apply_unchecked(
///     manifest: &Manifest,
///     dir: &std::path::Path,
///     keeper: &mixtape_client::keep::Keeper,
/// ) {
///     let _ = mixtape_client::sources::sync(manifest, dir, keeper);
/// }
/// ```
///
/// What compiles is the output of the check:
///
/// ```no_run
/// # use mixtape_core::release::SignedRelease;
/// fn apply(
///     signed: &SignedRelease,
///     state: &mixtape_client::config::State,
///     dir: &std::path::Path,
///     keeper: &mixtape_client::keep::Keeper,
/// ) {
///     if let Ok(checked) = mixtape_client::release::check(signed, state, "https://hub.example") {
///         let _ = mixtape_client::sources::sync(&checked.release, dir, keeper);
///     }
/// }
/// ```
#[must_use]
pub fn sync(release: &ApplicableRelease, sources_dir: &Path, keeper: &Keeper) -> Copies {
    let manifest = release.manifest();
    let mut copies = Copies::default();
    let mut ready = Vec::new();
    for source in &manifest.sources {
        let dir = sources_dir.join(key(&source.id));
        match fetch_and_check(source, &dir) {
            Ok(repo) => ready.push((source, repo, dir)),
            Err(e) if feeds_home(&source.id) => {
                copies.refused = Some(e);
                return copies;
            }
            Err(e) => copies.problems.push(e),
        }
    }
    for (source, repo, dir) in ready {
        match check_out(source, &repo, &dir, keeper, &mut copies.kept) {
            Ok(()) => {
                copies.dirs.insert(source.id.clone(), dir);
            }
            Err(e) if feeds_home(&source.id) => {
                copies.refused = Some(e);
                return copies;
            }
            Err(e) => copies.problems.push(e),
        }
    }
    copies
}

/// For a dry run: the copies as they stand. A copy that skills, instructions and hooks
/// come from and that isn't here yet is fetched and checked out first (it is Mixtape's own,
/// and no agent reads it before a real run links it), so the plan is the whole first run.
/// Notes each copy that isn't at the release's commit yet, each fetched, and what a real
/// run would keep from each before updating it.
#[must_use]
pub fn existing(
    release: &ApplicableRelease,
    sources_dir: &Path,
    keeper: &Keeper,
) -> (Copies, Vec<String>) {
    let manifest = release.manifest();
    let mut copies = Copies::default();
    let mut notes = Vec::new();
    for source in &manifest.sources {
        let dir = sources_dir.join(key(&source.id));
        if let Ok(repo) = Repo::open(&dir) {
            if repo.head().map(|(c, _)| c).ok().as_deref() != Some(source.commit.as_str()) {
                notes.push(format!(
                    "the local copy of {} isn't at this update's commit yet; this plan uses it as it stands",
                    label(&source.id)
                ));
            }
            if let Ok(changes) = repo.local_changes(Some(source.commit.as_str()))
                && !changes.is_empty()
            {
                let names: Vec<String> = changes
                    .iter()
                    .map(|c| c.path.to_string_lossy().into_owned())
                    .collect();
                notes.push(format!(
                    "would keep {} edited on this machine in Mixtape's copy of {} before updating it: {}",
                    if names.len() == 1 { "1 file".to_owned() } else { format!("{} files", names.len()) },
                    label(&source.id),
                    names.join(", ")
                ));
            }
            copies.dirs.insert(source.id.clone(), dir);
            continue;
        }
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
    }
    (copies, notes)
}
