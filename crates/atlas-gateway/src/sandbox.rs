//! The walls around hub-run servers (decision "Hub-run servers run walled off").
//!
//! Each `kind = "hub"` server runs in a bubblewrap sandbox. It sees the system folders
//! (`/usr`, `/etc`, …) read-only, the files its command needs read-only (the executable,
//! its install tree, a script's interpreter, paths named in its arguments), and a folder of
//! its own under the hub's state folder, writable: `home` (its `HOME`, so `npx -y` and
//! `uvx` caches persist between starts) and `work` (where it starts, emptied each start).
//! The hub's home is an empty tmpfs, `/tmp` is its own, and the hub's state folder, config,
//! knowledge, public skills and project repos are out of sight even where they sit inside
//! a folder it may read. It has its own user, PID, IPC, UTS and cgroup namespaces, no
//! capabilities, no new privileges, can't make further user namespaces and gets its own
//! session. The network stays on: servers call their APIs.
//!
//! The mechanism is found once when the hub starts ([`Isolation::detect`]). Without a
//! bubblewrap that works here the hub starts no hub-run server at all; it never runs one
//! unwalled.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

/// System folders every server reads, when they exist (a link, such as `/bin` to
/// `usr/bin`, is made again as a link).
const SYSTEM: &[&str] = &[
    "/usr", "/etc", "/bin", "/sbin", "/lib", "/lib64", "/lib32", "/opt",
];

/// The namespaces and limits every sandbox gets.
const BASE: &[&str] = &[
    "--unshare-all",
    "--share-net",
    "--unshare-user",
    "--disable-userns",
    "--die-with-parent",
    "--new-session",
    "--cap-drop",
    "ALL",
];

/// How this hub walls off its servers, found once at start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Isolation {
    /// bubblewrap at this path, checked to build a sandbox here.
    Bwrap(PathBuf),
    /// No bubblewrap where the hub looked.
    Missing,
    /// bubblewrap is there but couldn't build a sandbox (its own words, for the log).
    Broken(String),
}

impl Isolation {
    /// Finds `bwrap` on `path` (the hub's PATH) and checks that it works here.
    #[must_use]
    pub fn detect(path: &OsStr) -> Self {
        find("bwrap", path).map_or(Self::Missing, |b| Self::check(&b))
    }

    /// Checks that `bwrap` builds a sandbox here, with the same namespaces a server gets.
    #[must_use]
    pub fn check(bwrap: &Path) -> Self {
        if !bwrap.is_file() {
            return Self::Missing;
        }
        let mut args: Vec<OsString> = BASE.iter().map(OsString::from).collect();
        system_args(&mut args);
        for a in [
            "--proc", "/proc", "--dev", "/dev", "--tmpfs", "/tmp", "--", "true",
        ] {
            args.push(a.into());
        }
        let out = std::process::Command::new(bwrap)
            .args(&args)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .stdin(std::process::Stdio::null())
            .output();
        match out {
            Ok(o) if o.status.success() => Self::Bwrap(bwrap.to_path_buf()),
            Ok(o) => Self::Broken({
                let words = String::from_utf8_lossy(&o.stderr).trim().to_owned();
                if words.is_empty() {
                    format!("bwrap failed ({})", o.status)
                } else {
                    words.chars().take(300).collect()
                }
            }),
            Err(e) => Self::Broken(format!("can't run {}: {e}", bwrap.display())),
        }
    }

    /// For the hub's log at start.
    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Self::Bwrap(p) => {
                let version = std::process::Command::new(p)
                    .arg("--version")
                    .output()
                    .ok()
                    .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
                    .filter(|v| !v.is_empty())
                    .unwrap_or_else(|| "bubblewrap".to_owned());
                format!(
                    "hub-run MCP servers are walled off with {version} ({})",
                    p.display()
                )
            }
            Self::Missing => {
                "hub-run MCP servers won't start: bubblewrap (bwrap) isn't on the hub's PATH"
                    .to_owned()
            }
            Self::Broken(why) => format!(
                "hub-run MCP servers won't start: bubblewrap can't build a sandbox here: {why}"
            ),
        }
    }

    /// Why hub-run servers don't start, as the MCP page says it; None when they can.
    #[must_use]
    pub fn refusal(&self) -> Option<&'static str> {
        match self {
            Self::Bwrap(_) => None,
            Self::Missing => {
                Some("Not started: this hub can't isolate servers (install bubblewrap)")
            }
            Self::Broken(_) => {
                Some("Not started: this hub can't isolate servers (bubblewrap fails here)")
            }
        }
    }
}

/// How hub-run servers are walled off, and what they never see.
#[derive(Clone, Debug)]
pub struct Walls {
    pub isolation: Isolation,
    /// Folders and files no server sees, even inside a folder it may read: the hub's
    /// config, knowledge and public skills checkouts, projects folder and project repos.
    /// The hub's home and state folder are hidden whatever this holds.
    pub hidden: Vec<PathBuf>,
}

impl Default for Walls {
    /// Nothing found yet: no server starts.
    fn default() -> Self {
        Self {
            isolation: Isolation::Missing,
            hidden: Vec::new(),
        }
    }
}

/// The first executable file called `name` on `path`, skipping relative entries.
#[must_use]
pub fn find(name: &str, path: &OsStr) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt as _;
    std::env::split_paths(path)
        .filter(|d| d.is_absolute())
        .map(|d| d.join(name))
        .find(|p| {
            std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
}

fn in_system(p: &Path) -> bool {
    SYSTEM.iter().any(|s| p.starts_with(s))
}

/// Whether a folder is narrow enough to show a server: never the root, the hub's home or
/// a folder holding it, and at least two levels down (inside the home, or from the root
/// elsewhere), so `~/.local` and `~/.cargo` (which holds a registry token) never are.
fn narrow(dir: &Path, home: &Path) -> bool {
    if home.starts_with(dir) {
        return false;
    }
    let depth = dir.strip_prefix(home).map_or_else(
        |_| dir.components().count().saturating_sub(1),
        |rest| rest.components().count(),
    );
    depth >= 2
}

/// Places in the hub's home that hold credentials: never shown, whatever names them.
const CREDENTIALS: &[&str] = &[
    ".ssh",
    ".gnupg",
    ".pki",
    ".aws",
    ".azure",
    ".kube",
    ".docker",
    ".netrc",
    ".npmrc",
    ".pypirc",
    ".git-credentials",
    ".password-store",
    ".mozilla",
    ".cargo/credentials",
    ".cargo/credentials.toml",
    ".config/gh",
    ".config/gcloud",
    ".config/chromium",
    ".config/google-chrome",
    ".config/BraveSoftware",
    ".config/atlas",
    ".local/share/keyrings",
    ".local/state/atlas-client",
    ".claude",
    ".claude.json",
    ".codex",
    ".gemini",
    ".pi",
    ".config/opencode",
];

/// Whether `p` is, holds or sits inside a path no server sees.
fn walled(p: &Path, home: &Path, hidden: &[PathBuf]) -> bool {
    hidden
        .iter()
        .cloned()
        .chain(CREDENTIALS.iter().map(|c| home.join(c)))
        .any(|h| p.starts_with(&h) || h.starts_with(p))
}

/// One read-only mount: `from` (links resolved) shown at `at` (as the server names it).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Read {
    pub from: PathBuf,
    pub at: PathBuf,
}

/// `path` as the server may see it, read-only: never broad (the root, the hub's home or a
/// folder holding it, a folder fewer than two levels down), never a hidden or credential
/// path or one holding one, judged both as named and with its links resolved. Already
/// visible (a system folder): nothing to add.
fn showable(path: &Path, home: &Path, hidden: &[PathBuf]) -> Option<Vec<Read>> {
    let real = std::fs::canonicalize(path).ok()?;
    let dir = real.is_dir();
    for p in [path, real.as_path()] {
        if !p.is_absolute() || home.starts_with(p) || walled(p, home, hidden) {
            return None;
        }
        if dir && !in_system(p) && !narrow(p, home) {
            return None;
        }
    }
    let mut out = Vec::new();
    for at in [path, real.as_path()] {
        if !in_system(at) {
            out.push(Read {
                from: real.clone(),
                at: at.to_path_buf(),
            });
        }
    }
    Some(out)
}

/// The folder an executable came with: `<prefix>` for `<prefix>/bin/<exe>` (a node or
/// python install), else its own folder, else only the file, whichever is first showable.
fn install_tree(exe: &Path, home: &Path, hidden: &[PathBuf]) -> Vec<Read> {
    let mut candidates = Vec::new();
    if let Some(parent) = exe.parent() {
        if parent.file_name().is_some_and(|n| n == "bin")
            && let Some(prefix) = parent.parent()
        {
            candidates.push(prefix);
        }
        candidates.push(parent);
    }
    candidates.push(exe);
    candidates
        .into_iter()
        .find_map(|c| showable(c, home, hidden))
        .unwrap_or_default()
}

/// A script's interpreter from its `#!` line, found on `path` for `#!/usr/bin/env <name>`.
fn interpreter(script: &Path, path: &OsStr) -> Option<PathBuf> {
    use std::io::Read as _;
    let mut head = Vec::new();
    std::fs::File::open(script)
        .ok()?
        .take(256)
        .read_to_end(&mut head)
        .ok()?;
    let line = head.strip_prefix(b"#!")?;
    let line = line.split(|b| *b == b'\n').next()?;
    let line = std::str::from_utf8(line).ok()?;
    let mut parts = line.split_whitespace();
    let first = parts.next()?;
    if Path::new(first).file_name().is_some_and(|n| n == "env") {
        let name = parts.find(|p| !p.starts_with('-') && !p.contains('='))?;
        if name.starts_with('/') {
            Some(PathBuf::from(name))
        } else {
            find(name, path)
        }
    } else {
        Some(PathBuf::from(first))
    }
}

fn expand(home: &Path, p: &str) -> Option<PathBuf> {
    if let Some(rest) = p.strip_prefix("~/") {
        Some(home.join(rest))
    } else if p.starts_with('/') {
        Some(PathBuf::from(p))
    } else {
        None
    }
}

/// What a server may read besides the system: its executable's install tree (where it is
/// found and where its links lead), its interpreter's, and each existing path its
/// arguments name, each only if [`showable`]; an argument that isn't is simply not shown.
pub(crate) fn reads(
    exe: &Path,
    args: &[String],
    home: &Path,
    path: &OsStr,
    hidden: &[PathBuf],
) -> Vec<Read> {
    let mut files = vec![exe.to_path_buf()];
    if let Ok(real) = std::fs::canonicalize(exe) {
        if let Some(interp) = interpreter(&real, path) {
            if let Ok(r) = std::fs::canonicalize(&interp) {
                files.push(r);
            }
            files.push(interp);
        }
        files.push(real);
    }
    let mut out: Vec<Read> = files
        .iter()
        .flat_map(|f| install_tree(f, home, hidden))
        .collect();
    for a in args {
        if let Some(p) = expand(home, a)
            && let Some(r) = showable(&p, home, hidden)
        {
            out.extend(r);
        }
    }
    out.sort();
    out.dedup();
    out
}

/// The child's PATH: the hub's entries it can see (system folders and what it reads),
/// nothing else.
pub(crate) fn visible_path(path: &OsStr, reads: &[Read]) -> OsString {
    let dirs: Vec<PathBuf> = std::env::split_paths(path)
        .filter(|d| d.is_absolute() && (in_system(d) || reads.iter().any(|r| d.starts_with(&r.at))))
        .collect();
    std::env::join_paths(dirs).unwrap_or_else(|_| "/usr/bin:/bin".into())
}

fn system_args(args: &mut Vec<OsString>) {
    for s in SYSTEM {
        let p = Path::new(s);
        if let Ok(target) = std::fs::read_link(p) {
            args.extend(["--symlink".into(), target.into_os_string(), (*s).into()]);
        } else if p.is_dir() {
            args.extend(["--ro-bind".into(), (*s).into(), (*s).into()]);
        }
    }
    // `/etc/resolv.conf` often points into `/run` (systemd-resolved); without it no name
    // resolves. Only that one file is shown.
    if let Ok(real) = std::fs::canonicalize("/etc/resolv.conf")
        && !in_system(&real)
    {
        args.extend([
            "--ro-bind".into(),
            real.clone().into_os_string(),
            real.into_os_string(),
        ]);
    }
}

/// Everything one start of a server needs to be walled off.
pub(crate) struct Plan<'a> {
    /// The executable, as found on the hub's PATH (absolute).
    pub exe: &'a Path,
    pub args: &'a [String],
    /// The hub's home, which the server sees empty.
    pub home: &'a Path,
    /// The server's own `HOME`, kept between starts.
    pub own_home: &'a Path,
    /// Where it starts, emptied each start.
    pub work: &'a Path,
    /// The PATH it gets (the hub's).
    pub path: &'a OsStr,
    /// Never seen: the hub's state folder and [`Walls::hidden`].
    pub hidden: &'a [PathBuf],
}

/// bubblewrap's arguments for one start, ending with the command itself, and the PATH
/// the child gets.
pub(crate) fn bwrap_args(p: &Plan<'_>) -> (Vec<OsString>, OsString) {
    let hidden: Vec<PathBuf> = p
        .hidden
        .iter()
        .filter(|h| h.is_absolute() && !p.home.starts_with(h))
        .cloned()
        .collect();
    let reads = reads(p.exe, p.args, p.home, p.path, &hidden);
    let mut a: Vec<OsString> = BASE.iter().map(OsString::from).collect();
    system_args(&mut a);
    for x in ["--proc", "/proc", "--dev", "/dev", "--tmpfs", "/tmp"] {
        a.push(x.into());
    }
    a.extend(["--tmpfs".into(), p.home.as_os_str().to_owned()]);
    for r in &reads {
        a.extend([
            "--ro-bind".into(),
            r.from.as_os_str().to_owned(),
            r.at.as_os_str().to_owned(),
        ]);
    }
    // A hidden path inside a system folder is covered again.
    for h in &hidden {
        if !in_system(h) {
            continue;
        }
        match std::fs::metadata(h) {
            Ok(m) if m.is_dir() => a.extend(["--tmpfs".into(), h.as_os_str().to_owned()]),
            Ok(_) => a.extend([
                "--ro-bind".into(),
                "/dev/null".into(),
                h.as_os_str().to_owned(),
            ]),
            Err(_) => {}
        }
    }
    for own in [p.own_home, p.work] {
        a.extend([
            "--bind".into(),
            own.as_os_str().to_owned(),
            own.as_os_str().to_owned(),
        ]);
    }
    a.extend(["--chdir".into(), p.work.as_os_str().to_owned(), "--".into()]);
    a.push(p.exe.as_os_str().to_owned());
    a.extend(p.args.iter().map(OsString::from));
    (a, visible_path(p.path, &reads))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn broad_folders_are_never_shown() {
        let home = Path::new("/home/u");
        for (dir, ok) in [
            ("/", false),
            ("/home", false),
            ("/home/u", false),
            ("/home/u/.local", false),
            ("/home/u/.cargo", false),
            ("/home/u/.cargo/bin", true),
            ("/home/u/.local/share/mise/installs/node/22", true),
            ("/srv", false),
            ("/srv/tools", true),
        ] {
            assert_eq!(narrow(Path::new(dir), home), ok, "{dir}");
        }
    }

    fn mk(p: &Path, file: bool) {
        if file {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "x").unwrap();
        } else {
            std::fs::create_dir_all(p).unwrap();
        }
    }

    /// An argument naming something broad, hidden or a credential, or leading into one
    /// by a link, is never shown; a narrow folder or a file elsewhere is, as named.
    #[test]
    fn only_narrow_unhidden_paths_are_read() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let home = root.join("home");
        let state = home.join(".local/state/atlas-hub");
        mk(&state.join("keystore/identity.txt"), true);
        mk(&home.join(".ssh/id_test"), true);
        mk(&home.join(".config/gh/hosts.yml"), true);
        mk(&home.join("Projects/app/bin/server"), true);
        mk(&home.join("tools/x/readme"), true);
        mk(&root.join("elsewhere/lib"), false);
        std::os::unix::fs::symlink(&state, home.join("tools/into-state")).unwrap();
        std::os::unix::fs::symlink(home.join(".ssh/id_test"), root.join("elsewhere/lib/key"))
            .unwrap();
        std::os::unix::fs::symlink(home.join("tools/x"), root.join("elsewhere/lib/tools")).unwrap();
        let hidden = [state.clone(), home.join("Projects")];
        let refused = [
            "~".to_owned(),
            "/".to_owned(),
            home.parent().unwrap().display().to_string(),
            "~/.ssh".to_owned(),
            "~/.ssh/id_test".to_owned(),
            "~/.config/gh/hosts.yml".to_owned(),
            "~/.local".to_owned(),
            "~/.local/state".to_owned(),
            state.display().to_string(),
            state.join("keystore/identity.txt").display().to_string(),
            "~/tools/into-state".to_owned(),
            root.join("elsewhere/lib/key").display().to_string(),
            "~/Projects/app".to_owned(),
            "--flag".to_owned(),
            "relative/path".to_owned(),
        ];
        for a in &refused {
            let got = reads(
                Path::new("/usr/bin/true"),
                std::slice::from_ref(a),
                &home,
                OsStr::new(""),
                &hidden,
            );
            assert_eq!(got, Vec::new(), "{a} is never shown");
        }
        let got = reads(
            &home.join("Projects/app/bin/server"),
            &[
                "~/tools/x".to_owned(),
                root.join("elsewhere/lib/tools").display().to_string(),
            ],
            &home,
            OsStr::new(""),
            &hidden,
        );
        let x = home.join("tools/x");
        let link = root.join("elsewhere/lib/tools");
        assert_eq!(
            got,
            vec![
                Read {
                    from: x.clone(),
                    at: link
                },
                Read {
                    from: x.clone(),
                    at: x
                },
            ],
            "a command in a project repo isn't shown; a narrow folder is, also where a link names it"
        );
    }

    #[test]
    fn the_path_holds_only_what_the_server_sees() {
        let reads = vec![Read {
            from: PathBuf::from("/home/u/.local/share/mise/installs/node/22"),
            at: PathBuf::from("/home/u/.local/share/mise/installs/node/22"),
        }];
        let path = OsStr::new(
            "/home/u/.cargo/bin:/home/u/.local/share/mise/installs/node/22/bin:relative:/usr/bin:/bin",
        );
        assert_eq!(
            visible_path(path, &reads),
            OsStr::new("/home/u/.local/share/mise/installs/node/22/bin:/usr/bin:/bin")
        );
    }
}
