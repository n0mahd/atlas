//! The Distribution context. Phase 1 only observes: what each harness on a machine
//! currently sees, and whether that came from Mixtape.

use crate::catalog::SkillHome;
use crate::kernel::{HarnessKind, Slug};

/// What one entry in a harness's skills folder is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstalledSkill {
    /// A link to a skill in the store.
    FromMixtape { home: SkillHome, name: Slug },
    /// A real folder, or a link somewhere Mixtape doesn't manage.
    Outside { name: String, detail: String },
    /// A link whose target is gone.
    Broken { name: String, target: String },
}

impl InstalledSkill {
    #[must_use]
    pub fn name(&self) -> &str {
        match self {
            Self::FromMixtape { name, .. } => name.as_str(),
            Self::Outside { name, .. } | Self::Broken { name, .. } => name,
        }
    }
}

#[derive(Clone, Debug)]
pub struct SkillDir {
    /// Display path (home shown as `~`).
    pub path: String,
    pub exists: bool,
    pub entries: Vec<InstalledSkill>,
}

/// How a harness's instruction file relates to the global instructions in the store.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstructionLink {
    Missing,
    /// A symlink to the store's file.
    Linked,
    /// Its own file that imports the store's file (`@path`).
    Imports,
    /// Its own file, unrelated to the store.
    Separate,
}

#[derive(Clone, Debug)]
pub struct InstructionView {
    pub path: String,
    pub link: InstructionLink,
}

/// A hook found in a harness's own config, not defined in Mixtape.
#[derive(Clone, Debug)]
pub struct FoundHook {
    pub event: String,
    pub matcher: Option<String>,
    pub command: String,
    pub timeout: Option<u64>,
}

#[derive(Clone, Debug)]
pub struct HarnessView {
    pub kind: HarnessKind,
    /// Whether the harness looks installed for this login.
    pub present: bool,
    pub skill_dirs: Vec<SkillDir>,
    pub instructions: Vec<InstructionView>,
    pub hook_config: Option<String>,
    pub hooks: Vec<FoundHook>,
}

impl HarnessView {
    /// Every skill name this harness can see, across its folders.
    pub fn skill_names(&self) -> impl Iterator<Item = &str> {
        self.skill_dirs
            .iter()
            .flat_map(|d| d.entries.iter().map(InstalledSkill::name))
    }

    #[must_use]
    pub fn sees(&self, name: &str) -> bool {
        self.skill_names().any(|n| n == name)
    }
}

/// What one harness reads inside one project repo on this machine.
#[derive(Clone, Debug)]
pub struct ProjectHarness {
    pub kind: HarnessKind,
    /// Skill names it can load from the repo's skill folders.
    pub skills: Vec<String>,
    /// The instruction file it reads in the repo root, if any.
    pub instructions: Option<String>,
}

#[derive(Clone, Debug)]
pub struct ProjectView {
    pub project: Slug,
    pub harnesses: Vec<ProjectHarness>,
}

// ---------------------------------------------------------------- hub ↔ client messages

/// A client asks to pair, with the one-time code the owner got from the hub.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PairRequest {
    pub code: String,
    /// The hub address the client was given, so a mismatch is refused before the code
    /// is used up.
    #[serde(default)]
    pub hub: String,
    /// The machine's name, such as its hostname.
    pub machine: String,
    /// The OS account the client runs as.
    pub user: String,
    /// The token this login was paired with before, when it pairs again with the same
    /// hub: proof that it is that client, so the hub replaces that one entry and no other.
    /// Never sent to another hub.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replaces: Option<String>,
}

/// The hub's answer: the client's own token, and the owner keys it should trust for
/// release signatures from now on (until a signed release changes them).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PairResponse {
    pub client_id: String,
    pub token: String,
    pub hub: String,
    pub owner_keys: Vec<crate::release::OwnerKey>,
    /// The machine name the hub knows this client by: the one asked for, or `<name>-2`
    /// and so on when another machine already has it. Absent from older hubs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
    /// The hub's newest update number, so a machine pairing again can tell whether the
    /// updates it applied are still the hub's (absent: none, or an older hub).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest_release: Option<u64>,
}

/// How one harness looks on a client after it applied a release.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct HarnessReport {
    pub kind: HarnessKind,
    pub present: bool,
    pub skills_from_mixtape: u32,
    pub skills_outside: u32,
    pub broken: u32,
    /// `linked`, `imports`, `separate` or `missing`.
    pub instructions: String,
    pub hooks_managed: u32,
    /// Subagent definitions linked from Mixtape's copies (Claude Code only so far). Absent
    /// in reports from older clients.
    #[serde(default)]
    pub agents_from_mixtape: u32,
    /// MCP servers Mixtape wrote into the harness's own MCP config. Absent in reports from
    /// older clients.
    #[serde(default)]
    pub mcp_from_mixtape: u32,
    /// The names of those servers, for the MCP page's grid. Absent from older clients.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mcp_servers: Vec<String>,
    /// Mixtape servers the owner also set up by hand in this harness, so they show as a
    /// problem on the MCP page. Names only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mcp_by_hand: Vec<String>,
}

/// What one outside skill entry is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OutsideKind {
    /// A real folder of its own.
    Folder,
    /// A link to a folder Mixtape doesn't manage.
    Link,
    /// A link whose target is gone.
    Broken,
}

/// A skill in an agent's folder on a machine that isn't Mixtape's, so the hub can show
/// what each machine has outside Mixtape (decision 0027).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct OutsideSkill {
    pub name: String,
    /// The entry's path, home shown as `~`.
    pub path: String,
    pub kind: OutsideKind,
    /// For a link: where it points, as written in it (home shown as `~`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// `Tree::exact_digest` of the folder (through a link too), when it holds only plain
    /// files and folders within the limits: equal digests are the same skill.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub digest: Option<String>,
}

/// A copy mixtaped kept of a file or folder before it replaced or removed it, because
/// what took its place doesn't hold the same bytes. Copying it back restores it.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct KeptCopy {
    /// What was replaced or removed, home shown as `~`.
    pub original: String,
    /// Where the copy is, home shown as `~`.
    pub copy: String,
}

/// What a client tells the hub after each run.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Report {
    /// The release now applied, if any.
    pub release: Option<u64>,
    /// Seconds since the Unix epoch.
    pub at: u64,
    pub harnesses: Vec<HarnessReport>,
    /// Things the client couldn't do, in words.
    pub problems: Vec<String>,
    /// MCP servers this machine skipped: a `requires` path is missing, or it was refused.
    /// Names only; absent from older clients.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mcp_skipped: Vec<String>,
    /// Skills seen in the agents' home folders that aren't Mixtape's, at most a few hundred.
    /// Absent in reports from older clients.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outside: Vec<OutsideSkill>,
    /// Copies kept this run of what mixtaped replaced or removed, at most
    /// [`MAX_KEPT_EDITS`]. Absent in reports from older clients.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kept: Vec<KeptCopy>,
    /// Files changed or added on this machine inside Mixtape's local copies that mixtaped kept
    /// before updating a copy in the last seven days and still holds (at most
    /// [`MAX_KEPT_EDITS`], newest first). Absent in reports from older clients.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kept_edits: Vec<KeptCopy>,
    /// What the person turned off on this machine only (Local Mixtape). Absent in reports
    /// from older clients.
    #[serde(default, skip_serializing_if = "Overrides::is_empty")]
    pub overrides: Overrides,
}

/// Machine-only overrides: things turned off on one machine, kept in that machine's
/// `~/.config/mixtape/overrides.toml` and never in git. They can only turn something off,
/// so nothing runs on a machine that didn't arrive in a signed update.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Overrides {
    /// Skills mixtaped doesn't link on this machine, by name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skills_off: Vec<String>,
    /// Hooks mixtaped doesn't install on this machine, by name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hooks_off: Vec<String>,
}

impl Overrides {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.skills_off.is_empty() && self.hooks_off.is_empty()
    }
}

/// At most this many of [`Report::kept`] and of [`Report::kept_edits`] are sent.
pub const MAX_KEPT_EDITS: usize = 50;

// ---------------------------------------------------------------- hub ↔ admin CLI messages

/// One paired OS account on a machine, as returned by the hub's admin API.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ClientSummary {
    pub id: String,
    pub user: String,
    pub paired: u64,
    pub last_seen: Option<u64>,
    pub release: Option<u64>,
    #[serde(default)]
    pub problems: Vec<String>,
}

/// One machine known to the hub, paired or not.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MachineSummary {
    pub name: String,
    pub hub: bool,
    pub clients: Vec<ClientSummary>,
}

/// The hub's machine inventory for `mixtaped machines`.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MachinesListResponse {
    pub hub: String,
    pub origin: String,
    pub latest_release: Option<u64>,
    pub machines: Vec<MachineSummary>,
}

/// A fresh one-time pairing code and install command from the hub.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PairCodeResponse {
    pub origin: String,
    pub code: String,
    pub command: String,
    pub ttl_seconds: u64,
}

/// Request to add a tracked machine name on the hub.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AddMachineRequest {
    pub name: String,
}

/// What removing a machine or client id deleted on the hub.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RemoveMachineResponse {
    pub removed_machine: bool,
    pub removed_clients: usize,
}
