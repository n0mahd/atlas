//! Carrying the file a hook's command runs into the hook's folder in Atlas (decision "A
//! hook brought into Atlas carries its script"). Used by Bring in and by the one-time
//! repair of hooks brought in before, so both check the file the same way.

use std::io::Read as _;
use std::path::{Path, PathBuf};

use atlas_core::catalog::hook_command::{self, PathAt, plain_file_name};

use crate::library::TreeFile;

/// The largest script Atlas copies into a hook's folder.
pub const SCRIPT_MAX: u64 = 256 * 1024;

/// What a hook's folder gets from its command.
#[derive(Clone, Debug)]
pub struct Carry {
    /// The command `run.sh` runs: the original, or with its script pointed at the copy.
    pub command: String,
    /// The copy of the script, to sit beside `run.sh`.
    pub file: Option<TreeFile>,
    /// Why the hook can run on this machine only, in a few words; None when it can run
    /// anywhere.
    pub machine_only: Option<String>,
    /// Other local paths the command names, as shown (`~/x`).
    pub also: Vec<String>,
    /// The script it runs from outside its folder, as shown, carried or not.
    pub script: Option<String>,
}

/// Reads `command` and, when it runs a file in the home folder that Atlas can copy, copies
/// it and points the command at the copy. Anything it can't carry makes the hook this
/// machine's only, never a guess.
#[must_use]
pub fn carry(home: &Path, command: &str) -> Carry {
    let read = hook_command::read(command);
    let mut out = Carry {
        command: command.to_owned(),
        file: None,
        machine_only: None,
        also: read.also.clone(),
        script: read
            .script
            .as_ref()
            .filter(|s| !matches!(s.path, PathAt::Own(_)))
            .map(|s| s.path.shown()),
    };
    if let Some(why) = &read.unclear {
        out.machine_only = Some(format!("its command can't be read for sure: {why}"));
        return out;
    }
    if let Some(script) = read
        .script
        .as_ref()
        .filter(|s| !matches!(s.path, PathAt::Own(_)))
    {
        match read_script(home, &script.path) {
            Ok(file) => {
                let name = file.rel.to_string_lossy().into_owned();
                let Some(c) = read.rewrite(command, &name) else {
                    out.machine_only = Some("its command can't be rewritten".to_owned());
                    return out;
                };
                out.command = c;
                out.file = Some(file);
            }
            Err(why) => {
                out.machine_only = Some(why);
                return out;
            }
        }
    }
    if !read.also.is_empty() {
        out.machine_only = Some(format!("it also names {}", read.also.join(", ")));
    }
    out
}

/// Where a path a command names is on this machine.
fn resolve(home: &Path, path: &PathAt) -> Option<PathBuf> {
    match path {
        PathAt::Home(rest) => Some(home.join(rest)),
        PathAt::Absolute(p) => Some(PathBuf::from(p)),
        PathAt::Own(_) => None,
    }
}

/// Copies the script at `path` for a hook's folder: a regular file (not a link, not a
/// folder) inside the home folder, text, at most [`SCRIPT_MAX`]; its execute bit kept.
/// The copy is named after the file ([`copy_name`]).
///
/// # Errors
/// Why it can't be copied, in a few words naming the path.
pub fn read_script(home: &Path, path: &PathAt) -> Result<TreeFile, String> {
    let shown = path.shown();
    let at = resolve(home, path).ok_or_else(|| format!("{shown} is already in its folder"))?;
    let meta =
        std::fs::symlink_metadata(&at).map_err(|_| format!("{shown} is not on this machine"))?;
    if meta.file_type().is_symlink() {
        return Err(format!("{shown} is a link"));
    }
    if meta.is_dir() {
        return Err(format!("{shown} is a folder"));
    }
    if !meta.is_file() {
        return Err(format!("{shown} isn't a plain file"));
    }
    let real_home = std::fs::canonicalize(home).unwrap_or_else(|_| home.to_path_buf());
    let real = std::fs::canonicalize(&at).map_err(|_| format!("{shown} is not on this machine"))?;
    if !real.starts_with(&real_home) {
        return Err(format!("{shown} is outside your home folder"));
    }
    if meta.len() > SCRIPT_MAX {
        return Err(format!("{shown} is larger than 256 KB"));
    }
    let mut bytes = Vec::new();
    std::fs::File::open(&real)
        .and_then(|f| f.take(SCRIPT_MAX + 1).read_to_end(&mut bytes))
        .map_err(|_| format!("{shown} can't be read"))?;
    if bytes.len() as u64 > SCRIPT_MAX {
        return Err(format!("{shown} is larger than 256 KB"));
    }
    if bytes.contains(&0) || std::str::from_utf8(&bytes).is_err() {
        return Err(format!("{shown} isn't text"));
    }
    let base = real
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("script");
    Ok(TreeFile {
        rel: PathBuf::from(copy_name(base)),
        bytes,
        executable: executable(&meta),
    })
}

#[cfg(unix)]
fn executable(meta: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    meta.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
fn executable(_: &std::fs::Metadata) -> bool {
    false
}

/// The name a copied script gets in a hook's folder: its own name when that is plain and
/// isn't `run.sh` or `hook.toml`, else a plain form of it.
#[must_use]
pub fn copy_name(base: &str) -> String {
    let mut name: String = base
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '-'
            }
        })
        .collect();
    name = name.trim_start_matches(['.', '-']).to_owned();
    name.truncate(80);
    if name.is_empty() {
        "script".clone_into(&mut name);
    }
    if ["run.sh", "hook.toml"]
        .iter()
        .any(|n| name.eq_ignore_ascii_case(n))
    {
        name = format!("wrapped-{name}");
    }
    debug_assert!(plain_file_name(&name));
    name
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_names_are_plain_and_never_clash() {
        assert_eq!(copy_name("no-worktrees.py"), "no-worktrees.py");
        assert_eq!(copy_name("a b.py"), "a-b.py");
        assert_eq!(copy_name(".hidden.sh"), "hidden.sh");
        assert_eq!(copy_name("run.sh"), "wrapped-run.sh");
        assert_eq!(copy_name("Hook.toml"), "wrapped-Hook.toml");
        assert_eq!(copy_name("..."), "script");
    }

    #[cfg(unix)]
    #[test]
    fn a_script_in_the_home_is_carried_and_others_are_not() {
        use std::os::unix::fs::PermissionsExt as _;
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        std::fs::create_dir_all(home.join(".claude/hooks")).unwrap();
        let script = home.join(".claude/hooks/guard.py");
        std::fs::write(&script, "print('ok')\n").unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();

        let c = carry(&home, "python3 ~/.claude/hooks/guard.py");
        assert_eq!(c.command, "python3 \"$(dirname \"$0\")/guard.py\"");
        let file = c.file.unwrap();
        assert_eq!(file.rel, PathBuf::from("guard.py"));
        assert!(file.executable);
        assert!(c.machine_only.is_none(), "{:?}", c.machine_only);

        let c = carry(
            &home,
            "python3 ~/.claude/hooks/guard.py --config ~/.config/x.json",
        );
        assert!(c.file.is_some());
        assert_eq!(c.also, vec!["~/.config/x.json".to_owned()]);
        assert_eq!(
            c.machine_only.as_deref(),
            Some("it also names ~/.config/x.json")
        );

        let refused = |command: &str| carry(&home, command).machine_only.unwrap();
        assert_eq!(
            refused("python3 ~/gone.py"),
            "~/gone.py is not on this machine"
        );
        assert_eq!(refused("bash ~/.claude"), "~/.claude is a folder");
        std::os::unix::fs::symlink(&script, home.join("link.py")).unwrap();
        assert_eq!(refused("python3 ~/link.py"), "~/link.py is a link");
        let outside = tmp.path().join("elsewhere.py");
        std::fs::write(&outside, "x\n").unwrap();
        assert_eq!(
            refused(&format!("python3 {}", outside.display())),
            format!("{} is outside your home folder", outside.display())
        );
        std::fs::write(home.join("big.py"), vec![b'a'; 300 * 1024]).unwrap();
        assert_eq!(
            refused("python3 ~/big.py"),
            "~/big.py is larger than 256 KB"
        );
        std::fs::write(home.join("bin.py"), [0u8, 1, 2]).unwrap();
        assert_eq!(refused("python3 ~/bin.py"), "~/bin.py isn't text");
        assert!(
            refused("python3 ~/x.py | tee ~/log").starts_with("its command can't be read for sure")
        );

        let plain = carry(&home, "echo done");
        assert!(plain.file.is_none() && plain.machine_only.is_none());
        assert_eq!(plain.command, "echo done");
    }
}
