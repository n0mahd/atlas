//! Bringing something found on this machine into Mixtape (Local Mixtape): the item is
//! read with the hub's rules into a proposal, which waits in the outbox until the hub
//! answers.

use std::fs;
use std::os::unix::fs::PermissionsExt as _;

use base64::Engine as _;
use mixtape_client::config::{Config, Paths};
use mixtape_client::{bring, outbox};
use mixtape_core::proposal::Kind;

fn home() -> (tempfile::TempDir, Paths) {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    fs::create_dir_all(home.join(".claude/skills/scratchpad/scripts")).unwrap();
    fs::write(
        home.join(".claude/skills/scratchpad/SKILL.md"),
        "---\nname: scratchpad\ndescription: mine\n---\nNotes.\n",
    )
    .unwrap();
    let script = home.join(".claude/skills/scratchpad/scripts/run.sh");
    fs::write(&script, "#!/bin/sh\necho hi\n").unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(home.join(".claude/skills/scratchpad/.env"), "TOKEN=x\n").unwrap();
    let paths = Paths::new(&home);
    (tmp, paths)
}

#[test]
fn a_skill_folder_becomes_a_proposal_and_waits_for_the_hub() {
    let (_tmp, paths) = home();
    let p = bring::proposal_for(&paths, "skill:~/.claude/skills/scratchpad").unwrap();
    assert_eq!(p.kind, Kind::Skill);
    assert_eq!(p.name, "scratchpad");
    assert_eq!(p.found, "~/.claude/skills/scratchpad");
    let files: Vec<(&str, bool)> = p
        .files
        .iter()
        .map(|f| (f.path.as_str(), f.executable))
        .collect();
    assert_eq!(
        files,
        [("SKILL.md", false), ("scripts/run.sh", true)],
        "hidden files stay behind"
    );
    let script = base64::engine::general_purpose::STANDARD
        .decode(&p.files[1].content)
        .unwrap();
    assert_eq!(script, b"#!/bin/sh\necho hi\n");
    assert!(
        paths
            .home
            .join(".claude/skills/scratchpad/SKILL.md")
            .is_file(),
        "nothing on the machine moves"
    );

    let key = p.key.clone();
    outbox::queue(&paths.outbox, p, 100).unwrap();
    let mode = fs::metadata(paths.outbox.join(format!("{key}.json")))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
    assert_eq!(outbox::list(&paths.outbox).len(), 1);

    // The hub can't be reached: it stays, to go with the next run.
    let config = Config {
        hub: "http://127.0.0.1:9".into(),
        client_id: "c".into(),
        token: "t".into(),
        machine: "box".into(),
        adopt: Vec::new(),
        project_roots: Vec::new(),
        memory_store: None,
    };
    let flushed = outbox::flush(&paths.outbox, &config);
    assert!(flushed.sent.is_empty() && flushed.refused.is_empty());
    assert!(flushed.later.is_some());
    assert_eq!(outbox::list(&paths.outbox).len(), 1);

    outbox::remove(&paths.outbox, &key);
    assert_eq!(outbox::list(&paths.outbox).len(), 0);
}

#[test]
fn only_what_the_scan_found_can_be_brought_in() {
    let (_tmp, paths) = home();
    for key in [
        "skill:~/.claude/skills/nothing-here",
        "skill:/etc",
        "skill:~/.claude/skills/../../.ssh",
        "hook:~/.claude/settings.json#0000",
        "note:anything",
        "",
    ] {
        assert!(bring::proposal_for(&paths, key).is_err(), "{key}");
    }
}
