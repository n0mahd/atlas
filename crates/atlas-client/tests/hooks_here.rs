//! A hook runs on a machine only where it can: atlasd skips one whose wrapped script isn't
//! on the machine or can't run there (and says so), and one limited to other machines
//! (silently) (decision "A hook brought into Atlas carries its script").

mod common;

use std::fmt::Write as _;
use std::fs;
use std::os::unix::fs::PermissionsExt as _;

use atlas_core::kernel::HarnessKind;
use common::{Key, World, signed, write};

fn hook(command: &str, machines: Option<&str>) -> (String, String) {
    let mut toml = "description = \"Wrapped\"\nevent = \"pre-tool-use\"\nmatcher = \"Bash\"\nrun = \"run.sh\"\n".to_owned();
    if let Some(m) = machines {
        let _ = writeln!(toml, "machines = [\"{m}\"]");
    }
    (
        toml,
        format!("#!/bin/sh\n# Brought into Atlas.\n{command}\n"),
    )
}

/// Runs one update holding the hook `wrapped` and the plain `guard`; returns the pass's
/// problems and Claude Code's settings.
fn run(w: &mut World, key: &Key) -> (Vec<String>, String, u32) {
    let release = signed(&w.manifest(1, &[key]), key);
    let pass = w.run(&release, false);
    assert!(!pass.failed, "{:?}", pass.problems);
    let settings = fs::read_to_string(w.home().join(".claude/settings.json")).unwrap_or_default();
    let managed = pass
        .report
        .harnesses
        .iter()
        .find(|r| r.kind == HarnessKind::ClaudeCode)
        .map_or(0, |r| r.hooks_managed);
    assert_eq!(
        pass.report.problems, pass.problems,
        "the report carries them"
    );
    (pass.problems, settings, managed)
}

fn world(command: &str, machines: Option<&str>) -> (World, Key) {
    let key = Key::new(1, "Laptop");
    let (toml, script) = hook(command, machines);
    let w = World::with(
        &key,
        &[
            ("hooks/wrapped/hook.toml", &toml),
            ("hooks/wrapped/run.sh", &script),
        ],
    );
    (w, key)
}

#[test]
fn a_wrapped_script_missing_here_skips_the_hook_and_says_so() {
    let (mut w, key) = world("python3 ~/.claude/hooks/guard.py", None);
    let (problems, settings, managed) = run(&mut w, &key);
    assert!(
        problems.contains(
            &"hook wrapped skipped here: ~/.claude/hooks/guard.py is not on this machine"
                .to_owned()
        ),
        "{problems:?}"
    );
    assert!(!settings.contains("atlas:wrapped"), "{settings}");
    assert!(
        settings.contains("atlas:guard"),
        "the other hook still goes in"
    );
    assert_eq!(managed, 1);

    // Once the script is on the machine, the next pass installs it.
    write(&w.home().join(".claude/hooks/guard.py"), "print(1)\n");
    let (problems, settings, managed) = run(&mut w, &key);
    assert!(
        !problems.iter().any(|p| p.contains("hook wrapped")),
        "{problems:?}"
    );
    assert!(settings.contains("atlas:wrapped"), "{settings}");
    assert_eq!(managed, 2);
}

#[test]
fn a_wrapped_script_that_cant_run_here_skips_the_hook() {
    let (mut w, key) = world("~/bin/guard", None);
    let tool = w.home().join("bin/guard");
    write(&tool, "#!/bin/sh\nexit 0\n");
    fs::set_permissions(&tool, fs::Permissions::from_mode(0o644)).unwrap();
    let (problems, settings, _) = run(&mut w, &key);
    assert!(
        problems.contains(
            &"hook wrapped skipped here: ~/bin/guard is not runnable on this machine".to_owned()
        ),
        "{problems:?}"
    );
    assert!(!settings.contains("atlas:wrapped"), "{settings}");

    // A folder where the script should be isn't a script either.
    let (mut w, key) = world("python3 ~/bin", None);
    fs::create_dir_all(w.home().join("bin")).unwrap();
    let (problems, _, _) = run(&mut w, &key);
    assert!(
        problems
            .contains(&"hook wrapped skipped here: ~/bin is not a file on this machine".to_owned()),
        "{problems:?}"
    );
}

#[test]
fn a_hook_for_other_machines_is_left_out_silently() {
    let (mut w, key) = world("echo hi", Some("other-machine"));
    let (problems, settings, managed) = run(&mut w, &key);
    assert!(
        !problems.iter().any(|p| p.contains("wrapped")),
        "{problems:?}"
    );
    assert!(!settings.contains("atlas:wrapped"), "{settings}");
    assert_eq!(managed, 1);

    // Its own machine (by the name it was paired under, ignoring case) gets it.
    let (mut w, key) = world("echo hi", Some("BOX"));
    let (_, settings, managed) = run(&mut w, &key);
    assert!(settings.contains("atlas:wrapped"), "{settings}");
    assert_eq!(managed, 2);
}

#[test]
fn a_hook_calling_its_own_copy_needs_nothing_from_the_machine() {
    let key = Key::new(1, "Laptop");
    let (toml, script) = hook("python3 \"$(dirname \"$0\")/guard.py\"", None);
    let mut w = World::with(
        &key,
        &[
            ("hooks/wrapped/hook.toml", &toml),
            ("hooks/wrapped/run.sh", &script),
            ("hooks/wrapped/guard.py", "print(1)\n"),
        ],
    );
    let (problems, settings, managed) = run(&mut w, &key);
    assert!(
        !problems.iter().any(|p| p.contains("wrapped")),
        "{problems:?}"
    );
    assert!(settings.contains("atlas:wrapped"), "{settings}");
    assert_eq!(managed, 2);
}
