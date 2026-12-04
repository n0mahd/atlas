//! What should be installed for this login, read from the local copies: global skills,
//! where each goes (`mixtape/placements.toml`), the global instructions, the global hooks,
//! slash commands, subagents and the MCP servers.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use mixtape_core::catalog::hook_command::{self, PathAt};
use mixtape_core::catalog::mcp::LocalServer;
use mixtape_core::catalog::mcp_gateway::GatewayServer;
use mixtape_core::catalog::{
    ClaudeAgentsMd, DefKind, Definition, HookManifest, MCP_FILE, PLACEMENTS_FILE, Placement,
    Placements,
};
use mixtape_core::distribution::{ProblemKind, ReportedProblem};
use mixtape_core::kernel::{HarnessKind, Slug};
use mixtape_fs::library::LibraryError;
use mixtape_harness::hooks::ManagedHook;

const MAX_HOOK_TOML: u64 = 64 * 1024;

/// The servers in `mcp.toml`.
#[derive(Clone, Debug, Default)]
pub struct McpDesired {
    pub servers: Vec<LocalServer>,
    /// Hub and remote servers, reached through the hub's gateway.
    pub gateway: Vec<GatewayServer>,
    /// Servers whose definition is broken: what Mixtape wrote for them stays as it is.
    pub skipped: BTreeSet<String>,
    /// This login's gateway token files and the gateway's address, when mixtaped has a
    /// token. Without one, the gateway entries Mixtape wrote before stay as they are.
    pub access: Option<crate::gateway::Access>,
    /// This machine's name, which a gateway server's `machines` list is matched against.
    pub machine: String,
}

/// One hook and the harnesses it is limited to (None: all that have its event).
#[derive(Clone, Debug)]
pub struct HookSpec {
    pub hook: ManagedHook,
    pub harnesses: Option<Vec<HarnessKind>>,
    /// The machines it is limited to (`machines` in `hook.toml`). None: every machine.
    pub machines: Option<Vec<String>>,
    /// What its one-line `run.sh` needs from outside its folder.
    pub needs: Needs,
}

/// What a wrapper `run.sh` (one command line) needs from outside the hook's folder.
#[derive(Clone, Debug, Default)]
pub struct Needs {
    /// Every file it runs from outside the folder.
    pub scripts: Vec<Wrapped>,
    /// Other local paths it names.
    pub paths: Vec<PathAt>,
    /// Why Mixtape can't tell all it needs, when the line names local paths it can't read
    /// for sure.
    pub unsure: Option<String>,
}

/// A file a wrapper `run.sh` runs from outside the hook's folder.
#[derive(Clone, Debug)]
pub struct Wrapped {
    pub path: PathAt,
    /// Run by an interpreter (`python3 x.py`), so it need only be a file.
    pub interpreter: bool,
}

/// Where a path a command names is on this machine; None for one in the hook's folder.
fn resolve(home: &Path, path: &PathAt) -> Option<PathBuf> {
    match path {
        PathAt::Home(rest) => Some(home.join(rest)),
        PathAt::Absolute(p) => Some(PathBuf::from(p)),
        PathAt::Own(_) => None,
    }
}

/// A slash command or subagent in the knowledge copy.
#[derive(Clone, Debug)]
pub struct Def {
    /// Its file in the knowledge copy.
    pub path: PathBuf,
    pub def: Definition,
}

#[derive(Clone, Debug, Default)]
pub struct Desired {
    /// Skill name → its folder in a local copy.
    pub skills: BTreeMap<String, PathBuf>,
    /// Where each skill goes. Only exceptions are listed.
    pub placements: Placements,
    /// `mixtape/placements.toml` couldn't be read. No skill link or switch changes then, so
    /// a typo can't strip every skill; the reason is in `problems`.
    pub placements_invalid: bool,
    /// The global `AGENTS.md` in the knowledge copy.
    pub instructions: Option<PathBuf>,
    /// The owner's choice for when Claude Code reads a project's `AGENTS.md`; `None`
    /// leaves Claude Code's setting as it is.
    pub claude_agents_md: Option<ClaudeAgentsMd>,
    pub hooks: Vec<HookSpec>,
    /// Slash commands, by name (the file's stem).
    pub commands: BTreeMap<String, Def>,
    /// Subagents, by name (the file's stem).
    pub agents: BTreeMap<String, Def>,
    /// None when `mcp.toml` as a whole can't be read: Mixtape's MCP entries then stay as
    /// they are. No file is an empty list.
    pub mcp: Option<McpDesired>,
    pub problems: Vec<String>,
    /// The kinds of those of `problems` whose kind is known (a skill skipped).
    pub typed: Vec<ReportedProblem>,
}

impl Desired {
    /// Where a global skill goes; the default when it isn't listed or isn't a valid name.
    #[must_use]
    pub fn placement(&self, name: &str) -> Placement {
        Slug::new(name)
            .ok()
            .and_then(|s| self.placements.global.get(&s).cloned())
            .unwrap_or_default()
    }

    /// The commands or the subagents.
    #[must_use]
    pub const fn defs(&self, kind: DefKind) -> &BTreeMap<String, Def> {
        match kind {
            DefKind::Command => &self.commands,
            DefKind::Agent => &self.agents,
        }
    }

    /// Where a command or subagent goes; the default when it isn't listed.
    #[must_use]
    pub fn def_placement(&self, kind: DefKind, name: &str) -> Placement {
        Slug::new(name).map_or_else(
            |_| Placement::default(),
            |s| self.placements.of_def(kind, &s).clone(),
        )
    }

    /// Keeps only the hooks that can run on this machine (`machine`, the name it was
    /// paired under). A hook limited to other machines goes silently. One whose wrapper
    /// runs a file that is missing or can't run here goes with a line saying so (returned);
    /// so does a hook meant for every machine whose line names a path missing here, or
    /// names paths Mixtape can't read for sure.
    pub fn keep_what_runs_here(&mut self, home: &Path, machine: &str) -> Vec<ReportedProblem> {
        let mut skipped = Vec::new();
        self.hooks.retain(|h| {
            if h.machines.as_ref().is_some_and(|m| {
                !m.iter()
                    .any(|x| x.trim().eq_ignore_ascii_case(machine.trim()))
            }) {
                return false;
            }
            match missing_here(home, h) {
                None => true,
                Some(why) => {
                    skipped.push(ReportedProblem {
                        kind: ProblemKind::HookSkipped {
                            name: h.hook.name.to_string(),
                        },
                        text: format!("hook {} skipped here: {why}", h.hook.name),
                    });
                    false
                }
            }
        });
        skipped
    }

    /// The hooks one harness should get.
    #[must_use]
    pub fn hooks_for(&self, kind: HarnessKind) -> Vec<ManagedHook> {
        self.hooks
            .iter()
            .filter(|h| h.harnesses.as_ref().is_none_or(|l| l.contains(&kind)))
            .map(|h| h.hook.clone())
            .collect()
    }
}

/// Folders under `dir` (in the repo or checkout at `repo`) that hold a `SKILL.md`, by
/// name. Names that aren't slugs are reported and skipped.
pub(crate) fn skills_in(
    dir: &Path,
    repo: &Path,
    problems: &mut Vec<ReportedProblem>,
) -> BTreeMap<String, PathBuf> {
    let mut skipped = |name: &str, text: String| {
        problems.push(ReportedProblem {
            kind: ProblemKind::SkillSkipped {
                name: name.to_owned(),
            },
            text,
        });
    };
    let mut out = BTreeMap::new();
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let path = entry.path();
        if name.starts_with('.') {
            continue;
        }
        let link = fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_symlink());
        let has_entry = fs::symlink_metadata(path.join("SKILL.md")).is_ok();
        if !link && (!mixtape_fs::library::is_real_dir(&path) || !has_entry) {
            // Not a skill at all (a stray file or a folder without SKILL.md).
            continue;
        }
        // The installable rule (mixtape-fs): a real folder whose links all stay inside it,
        // or lead to a plain file elsewhere in the same repo.
        if let Err(why) = mixtape_fs::library::installable_folder(&path, "SKILL.md", Some(repo)) {
            skipped(&name, format!("skill {name} skipped: {why}"));
            continue;
        }
        if Slug::new(name.as_str()).is_err() {
            skipped(
                &name,
                format!("skill folder {name:?} skipped: its name isn't lowercase-with-hyphens"),
            );
            continue;
        }
        if name == mixtape_harness::mcp::CLAUDE_PLUGIN {
            skipped(
                &name,
                format!(
                    "skill {name} skipped: the name is kept for Mixtape's MCP plugin in Claude Code"
                ),
            );
            continue;
        }
        out.insert(name, path);
    }
    out
}

/// Regular `<name>.md` files directly under `dir`, by stem: each must pass the
/// installable rule for text (`mixtape_fs::library::installable_text`: no link out, UTF-8,
/// bounded), match the bytes pinned by the update, and parse. Hidden files are skipped;
/// links, other names, unpinned bytes and files that don't parse are reported and skipped.
fn defs_in(
    dir: &Path,
    kind: DefKind,
    committed: &Committed,
    problems: &mut Vec<String>,
) -> BTreeMap<String, Def> {
    let noun = kind.noun();
    let store_dir = kind.store_dir();
    let mut out = BTreeMap::new();
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let Some(stem) = name.strip_suffix(".md") else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        let text = match mixtape_fs::library::installable_text(&path, dir) {
            Ok(text) => text,
            Err(why) => {
                problems.push(format!("{noun} {name} skipped: {why}"));
                continue;
            }
        };
        if Slug::new(stem).is_err() {
            problems.push(format!(
                "{noun} {name} skipped: its name isn't lowercase-with-hyphens"
            ));
            continue;
        }
        // A command or subagent is what the agent reads as its instructions: held to the
        // pinned bytes.
        if let Err(why) = committed.check(
            &format!("{store_dir}/{name}"),
            text.as_bytes(),
            mixtape_fs::library::MAX_DEFINITION,
        ) {
            problems.push(format!("{noun} {name} skipped: {why}"));
            continue;
        }
        match mixtape_harness::commands::parse(&text) {
            Ok(def) => {
                out.insert(stem.to_owned(), Def { path, def });
            }
            Err(why) => problems.push(format!("{noun} {name} skipped: {why}")),
        }
    }
    out
}

#[cfg(unix)]
fn is_executable(meta: &fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    meta.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
fn is_executable(_: &fs::Metadata) -> bool {
    true
}

fn hook(dir: &Path, name: &str, committed: &Committed) -> Result<HookSpec, String> {
    let slug = Slug::new(name).map_err(|e| e.to_string())?;
    let file = dir.join("hook.toml");
    mixtape_fs::library::installable_file(&file, dir)
        .map_err(|why| format!("its hook.toml: {why}"))?;
    if fs::metadata(&file).map_or(true, |m| m.len() > MAX_HOOK_TOML) {
        return Err("hook.toml is larger than 64 KiB".to_owned());
    }
    let text = fs::read_to_string(&file).map_err(|e| e.to_string())?;
    committed.check(
        &format!("hooks/{name}/hook.toml"),
        text.as_bytes(),
        MAX_HOOK_TOML,
    )?;
    let manifest: HookManifest = toml::from_str(&text).map_err(|e| e.message().to_owned())?;
    let run = manifest.run.as_str();
    if run.is_empty() || run.contains('/') || run.starts_with('.') {
        return Err(format!(
            "`run = {run:?}` must name a file in the hook's folder"
        ));
    }
    let script = dir.join(run);
    let Ok(meta) = fs::symlink_metadata(&script) else {
        return Err(format!("its script {run} is missing"));
    };
    if meta.file_type().is_symlink() {
        return Err("its script is a link, so machines will skip this hook".to_owned());
    }
    if !meta.is_file() {
        return Err(format!("its script {run} is missing"));
    }
    // What runs must be exactly what the update shows: no file in the folder may point
    // elsewhere, even inside it, since a change there wouldn't look like a change to this
    // hook (the strict form of the installable rule in mixtape_fs::library).
    if let Some(link) = mixtape_fs::library::links_in(dir)?.first() {
        return Err(format!(
            "its folder holds a link ({}), so machines will skip this hook",
            link.display()
        ));
    }
    // The script and every file beside it (a helper it reads or sources) hold the bytes the
    // update pins.
    let mut needs = Needs::default();
    let mut own: Vec<String> = Vec::new();
    for entry in fs::read_dir(dir).map_err(|e| e.to_string())?.flatten() {
        let Ok(file) = entry.file_name().into_string() else {
            return Err("its folder holds a file name that isn't UTF-8".to_owned());
        };
        if file == "hook.toml" || !entry.file_type().is_ok_and(|t| t.is_file()) {
            continue;
        }
        let bytes = fs::read(entry.path()).map_err(|e| e.to_string())?;
        committed.check(
            &format!("hooks/{name}/{file}"),
            &bytes,
            mixtape_fs::library::MAX_BYTES,
        )?;
        if file == run {
            (needs, own) = wrapper_needs(&bytes);
        }
    }
    if !is_executable(&meta) {
        return Err(format!(
            "its script {run} isn't executable (mark it with chmod +x and commit)"
        ));
    }
    // A wrapper calling its own copy needs that copy in the folder.
    if let Some(gone) = own
        .iter()
        .find(|f| !fs::symlink_metadata(dir.join(f)).is_ok_and(|m| m.is_file()))
    {
        return Err(format!("its {run} calls {gone}, which isn't in its folder"));
    }
    if manifest.machines.as_ref().is_some_and(Vec::is_empty) {
        return Err("its machines list is empty, so it would run on no machine".to_owned());
    }
    Ok(HookSpec {
        hook: ManagedHook {
            name: slug,
            event: manifest.event,
            matcher: manifest.matcher,
            script: script.to_string_lossy().into_owned(),
            timeout: manifest.timeout,
            replaces: manifest.replaces,
        },
        harnesses: manifest.harnesses,
        machines: manifest.machines,
        needs,
    })
}

/// What a one-line wrapper script needs from outside its folder, and the files of its own
/// folder it calls. Nothing for any other script.
fn wrapper_needs(script: &[u8]) -> (Needs, Vec<String>) {
    let Some(line) = std::str::from_utf8(script)
        .ok()
        .and_then(hook_command::wrapper_line)
    else {
        return (Needs::default(), Vec::new());
    };
    let read = hook_command::read(line);
    let mut needs = Needs {
        unsure: read.unclear.clone().filter(|_| !read.outside().is_empty()),
        paths: read.also_at.clone(),
        scripts: Vec::new(),
    };
    let mut own = Vec::new();
    for s in read.scripts {
        match s.path {
            PathAt::Own(f) => own.push(f),
            path => needs.scripts.push(Wrapped {
                path,
                interpreter: s.interpreter,
            }),
        }
    }
    (needs, own)
}

/// Why a hook can't run on this machine, if it can't: a file its wrapper runs is missing
/// or not runnable; or, for a hook meant for every machine, a path its line names is
/// missing, or Mixtape can't tell what it needs.
fn missing_here(home: &Path, h: &HookSpec) -> Option<String> {
    for w in &h.needs.scripts {
        let at = resolve(home, &w.path)?;
        let need = if w.interpreter {
            crate::fsx::Need::File
        } else {
            crate::fsx::Need::Runnable
        };
        if let Some(why) = crate::fsx::missing_here(&at, need) {
            return Some(format!("{} {why}", w.path.shown()));
        }
    }
    if h.machines.is_some() {
        // Limited to machines the owner chose, this one among them: its other paths are
        // the owner's to keep there (a log file may not exist yet).
        return None;
    }
    if let Some(why) = &h.needs.unsure {
        return Some(format!(
            "Mixtape can't tell what its command needs ({why}); limit it with machines in hook.toml"
        ));
    }
    h.needs.paths.iter().find_map(|p| {
        let at = resolve(home, p)?;
        crate::fsx::missing_here(&at, crate::fsx::Need::Exists)
            .map(|why| format!("{} {why}", p.shown()))
    })
}

/// The commit a copy is checked out at, when it is a git checkout (every copy mixtaped
/// makes is), so files that run can be held to the exact bytes the update pins.
struct Committed(Option<(mixtape_git::Repo, String)>);

impl Committed {
    fn of(dir: &Path) -> Self {
        Self(
            mixtape_git::Repo::open(dir)
                .ok()
                .and_then(|r| r.head().ok().map(|(commit, _)| (r, commit))),
        )
    }

    /// Ok when `bytes` (read from `rel` on disk) are exactly what the commit holds there.
    /// A copy that isn't a checkout at a commit can't be held to it, so it fails.
    fn check(&self, rel: &str, bytes: &[u8], max: u64) -> Result<(), String> {
        let Some((repo, commit)) = &self.0 else {
            return Err(format!(
                "{rel} can't be checked against the update (its copy isn't a git checkout at a commit), so this machine refuses it"
            ));
        };
        match repo.file_at(commit, rel, max) {
            Ok(Some(blob)) if blob == bytes => Ok(()),
            _ => Err(format!(
                "{rel} on disk isn't exactly what the update pins, so this machine refuses it"
            )),
        }
    }
}

/// A name at the top of the knowledge copy that is `want` in another case, which a disk
/// that ignores case would read as `want`.
fn case_variant(knowledge: &Path, want: &str) -> Option<String> {
    fs::read_dir(knowledge)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .find(|n| n != want && n.eq_ignore_ascii_case(want))
}

/// `mcp.toml` in the knowledge copy. Each bad server is reported and skipped.
fn mcp(knowledge: &Path, problems: &mut Vec<String>) -> Option<McpDesired> {
    if case_variant(knowledge, MCP_FILE).is_some() {
        problems.push(
            "the update holds a file named like mcp.toml in another case, so this machine refuses MCP servers; they stay as they are"
                .to_owned(),
        );
        return None;
    }
    let file = knowledge.join(MCP_FILE);
    let meta = match fs::symlink_metadata(&file) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(McpDesired::default()),
        Err(e) => {
            problems.push(format!(
                "mcp.toml can't be read ({e}); MCP servers left as they are"
            ));
            return None;
        }
        Ok(m) => m,
    };
    if meta.file_type().is_symlink() {
        // What runs must be what the owner checked: a link could point anywhere.
        problems.push(
            "mcp.toml is a link, so this machine refuses it; MCP servers left as they are"
                .to_owned(),
        );
        return None;
    }
    if !meta.is_file() || meta.len() > mixtape_core::catalog::mcp::MCP_MAX_BYTES {
        problems
            .push("mcp.toml isn't a regular file of at most 256 KiB, so this machine refuses it; MCP servers left as they are".to_owned());
        return None;
    }
    let text = match fs::read_to_string(&file)
        .map_err(|e| e.to_string())
        .and_then(|t| {
            Committed::of(knowledge)
                .check(
                    MCP_FILE,
                    t.as_bytes(),
                    mixtape_core::catalog::mcp::MCP_MAX_BYTES,
                )
                .map(|()| t)
        }) {
        Ok(t) => t,
        Err(e) => {
            problems.push(format!(
                "mcp.toml was refused ({e}); MCP servers left as they are"
            ));
            return None;
        }
    };
    match mixtape_fs::mcp::parse_mcp(&text) {
        Ok(list) => {
            for (name, message) in list.problems {
                problems.push(format!("MCP server {name} skipped: {message}"));
            }
            Some(McpDesired {
                servers: list.servers,
                gateway: list.gateway,
                skipped: list.skipped,
                access: None,
                machine: String::new(),
            })
        }
        Err(e) => {
            problems.push(format!(
                "mcp.toml isn't valid ({e}); MCP servers left as they are"
            ));
            None
        }
    }
}

/// Reads the desired state from the knowledge copy and the public skills copy.
/// Knowledge wins when both have a skill of the same name.
#[must_use]
pub fn read(knowledge: Option<&Path>, public_skills: Option<&Path>) -> Desired {
    let mut d = Desired::default();
    let mut typed = Vec::new();
    let private = knowledge.map_or_else(BTreeMap::new, |k| {
        skills_in(&k.join("skills"), k, &mut typed)
    });
    let public = public_skills.map(|p| (p, skills_in(p, p, &mut typed)));
    d.problems.extend(typed.iter().map(|p| p.text.clone()));
    d.typed = typed;
    if let Some((_, public)) = public {
        for (name, path) in public {
            if private.contains_key(&name) {
                d.problems.push(format!(
                    "skill {name} is in both the knowledge repo and the public skills repo; using the knowledge repo's"
                ));
            } else {
                d.skills.insert(name, path);
            }
        }
    }
    d.skills.extend(private);

    let Some(knowledge) = knowledge else {
        return d;
    };
    // One reader for the whole file, skills and instructions alike: only a missing file
    // means the defaults; anything else wrong changes no skill link, switch or setting.
    match mixtape_fs::library::read_placements(knowledge) {
        Ok((placements, _)) => {
            d.claude_agents_md = placements.instructions.claude_reads_agents_md;
            d.placements = placements;
        }
        Err(e) => {
            d.placements_invalid = true;
            let why = match e {
                LibraryError::Invalid(_) | LibraryError::Symlink(_) => e.to_string(),
                other => format!("{PLACEMENTS_FILE} can't be read: {other}"),
            };
            d.problems.push(format!(
                "{why}; no skill, command or subagent links, switches or Claude Code setting change until it is fixed"
            ));
        }
    }
    let agents = knowledge.join("AGENTS.md");
    if fs::symlink_metadata(&agents).is_ok_and(|m| m.is_file()) {
        d.instructions = Some(agents);
    }
    let committed = Committed::of(knowledge);
    d.commands = defs_in(
        &knowledge.join(DefKind::Command.store_dir()),
        DefKind::Command,
        &committed,
        &mut d.problems,
    );
    d.agents = defs_in(
        &knowledge.join(DefKind::Agent.store_dir()),
        DefKind::Agent,
        &committed,
        &mut d.problems,
    );
    d.mcp = mcp(knowledge, &mut d.problems);
    let hooks_dir = knowledge.join("hooks");
    if case_variant(knowledge, "hooks").is_some() {
        d.problems.push(
            "the update holds a folder named like hooks in another case, so machines will skip every hook"
                .to_owned(),
        );
        return d;
    }
    if fs::symlink_metadata(&hooks_dir).is_ok_and(|m| m.file_type().is_symlink()) {
        d.problems
            .push("the hooks folder is a link, so machines will skip every hook".to_owned());
        return d;
    }
    let mut entries: Vec<_> = Vec::new();
    for entry in fs::read_dir(&hooks_dir).into_iter().flatten().flatten() {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        match fs::symlink_metadata(entry.path()) {
            Ok(m) if m.file_type().is_symlink() => d.problems.push(format!(
                "hook {name} skipped: its folder is a link, so machines will skip this hook"
            )),
            Ok(m) if m.is_dir() => entries.push(name),
            _ => {}
        }
    }
    entries.sort();
    for name in entries {
        match hook(&hooks_dir.join(&name), &name, &committed) {
            Ok(spec) => d.hooks.push(spec),
            Err(e) => d.problems.push(format!("hook {name} skipped: {e}")),
        }
    }
    d
}
