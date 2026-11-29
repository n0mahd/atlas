//! Hooks carry their scripts (decision "A hook brought into Atlas carries its script"), over
//! HTTP against a temporary home, a real git store and a signed-in test hub: Bring in copies
//! the script and points `run.sh` at it, a command naming what can't be carried makes the
//! hook this machine's only, and Home's one-time repair brings in the script of a hook
//! brought in before.

use std::fs;
use std::os::unix::fs::{PermissionsExt as _, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use atlas_core::catalog::HookManifest;
use atlas_fs::Sources;
use atlas_web::{Access, AppState, Writer, router};
use axum::body::{Body, to_bytes};
use axum::http::{HeaderMap, Request, StatusCode, header};
use tower::ServiceExt;

const ORIGIN: &str = "https://hub.test";
const LOGIN: &str = "owner@github";
const COOKIE: &str = "__Host-atlas";
const MACHINE: &str = "test-hub";

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn executable(path: &Path) {
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn commits(dir: &Path) -> usize {
    git(dir, &["rev-list", "--count", "HEAD"])
        .trim()
        .parse()
        .unwrap()
}

struct Hub {
    _tmp: tempfile::TempDir,
    home: PathBuf,
    knowledge: PathBuf,
    app: axum::Router,
    cookie: String,
    csrf: String,
}

/// The wrapper Bring in wrote before hooks carried their scripts.
fn wrapper(command: &str) -> String {
    format!(
        "#!/bin/sh\n# Brought into Atlas from ~/.claude/settings.json (PreToolUse).\n{command}\n"
    )
}

fn manifest(command: &str) -> String {
    format!(
        "description = \"Brought in from Claude Code's ~/.claude/settings.json\"\nevent = \"pre-tool-use\"\nmatcher = \"Bash\"\nrun = \"run.sh\"\ntimeout = 10\nharnesses = [\"claude-code\"]\nreplaces = {}\n",
        toml::Value::String(command.to_owned())
    )
}

/// A home whose Claude Code settings hold `commands` as hand-made hooks, and a knowledge
/// repo holding `store` (each a hook folder name and the command its wrapper runs).
fn hub(commands: &[&str], store: &[(&str, &str)]) -> Hub {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    let knowledge = home.join("Knowledge");
    fs::create_dir_all(&knowledge).unwrap();
    git(&knowledge, &["init", "-q", "-b", "main"]);
    git(&knowledge, &["config", "user.name", "Test"]);
    git(&knowledge, &["config", "user.email", "test@example.com"]);
    write(&knowledge.join("AGENTS.md"), "# Rules\n");
    for (name, command) in store {
        write(
            &knowledge.join(format!("hooks/{name}/hook.toml")),
            &manifest(command),
        );
        let run = knowledge.join(format!("hooks/{name}/run.sh"));
        write(&run, &wrapper(command));
        executable(&run);
    }
    git(&knowledge, &["add", "-A"]);
    git(&knowledge, &["commit", "-q", "-m", "start"]);

    fs::create_dir_all(home.join(".codex")).unwrap();
    let hooks: Vec<String> = commands
        .iter()
        .map(|c| {
            format!(
                r#"{{"type":"command","command":{},"timeout":10}}"#,
                serde_json::Value::String((*c).to_owned())
            )
        })
        .collect();
    write(
        &home.join(".claude/settings.json"),
        &format!(
            r#"{{"hooks":{{"PreToolUse":[{{"matcher":"Bash","hooks":[{}]}}]}}}}"#,
            hooks.join(",")
        ),
    );
    let guard = home.join(".claude/hooks/guard.py");
    write(&guard, "import sys\nsys.exit(0)\n");
    executable(&guard);
    write(&home.join("notes/guard.json"), "{}\n");

    let sources = Sources {
        home: home.clone(),
        knowledge: knowledge.clone(),
        public_skills: None,
        projects: Vec::new(),
    };
    let writer = Writer::open(ORIGIN, &home.join("state"), Duration::from_secs(60)).unwrap();
    let cookie = writer.auth.sign_in("test-key", None);
    let mut h = HeaderMap::new();
    h.insert(
        header::COOKIE,
        format!("{COOKIE}={cookie}").parse().unwrap(),
    );
    let csrf = writer.auth.session(&h).unwrap().csrf;
    let state = AppState::new(sources, MACHINE, Vec::new(), Some(writer));
    Hub {
        _tmp: tmp,
        app: router(state, Access::new(vec![LOGIN.to_owned()])),
        home,
        knowledge,
        cookie,
        csrf,
    }
}

fn urlencode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

async fn send(hub: &Hub, req: Request<Body>) -> (StatusCode, String, String) {
    let res = hub.app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let location = res
        .headers()
        .get(header::LOCATION)
        .map_or_else(String::new, |v| v.to_str().unwrap().to_owned());
    let body = to_bytes(res.into_body(), 1 << 22).await.unwrap();
    (
        status,
        location,
        String::from_utf8_lossy(&body).into_owned(),
    )
}

async fn get(hub: &Hub, path: &str) -> String {
    let req = Request::get(path)
        .header("tailscale-user-login", LOGIN)
        .header(header::COOKIE, format!("{COOKIE}={}", hub.cookie))
        .body(Body::empty())
        .unwrap();
    let (status, _, body) = send(hub, req).await;
    assert_eq!(status, StatusCode::OK, "{path}: {body}");
    body.replace("&#39;", "'").replace("&quot;", "\"")
}

async fn post_as(
    hub: &Hub,
    path: &str,
    fields: &[(&str, &str)],
    signed_in: bool,
) -> (StatusCode, String, String) {
    let mut all = vec![("csrf", hub.csrf.as_str())];
    all.extend_from_slice(fields);
    let body: String = all
        .iter()
        .map(|(k, v)| format!("{k}={}", urlencode(v)))
        .collect::<Vec<_>>()
        .join("&");
    let mut req = Request::post(path)
        .header("tailscale-user-login", LOGIN)
        .header(header::ORIGIN, ORIGIN)
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
    if signed_in {
        req = req.header(header::COOKIE, format!("{COOKIE}={}", hub.cookie));
    }
    send(hub, req.body(Body::from(body)).unwrap()).await
}

async fn post(hub: &Hub, path: &str, fields: &[(&str, &str)]) -> (StatusCode, String, String) {
    post_as(hub, path, fields, true).await
}

/// The key of the Outside Atlas row whose command holds `marker`.
fn key_after(page: &str, marker: &str) -> String {
    let from = page
        .find(marker)
        .unwrap_or_else(|| panic!("{marker} not on the page"));
    let rest = &page[from..];
    let at = rest.find(r#"name="key" value=""#).unwrap() + r#"name="key" value=""#.len();
    let end = rest[at..].find('"').unwrap();
    rest[at..at + end].to_owned()
}

fn read_manifest(knowledge: &Path, name: &str) -> HookManifest {
    toml::from_str(&fs::read_to_string(knowledge.join(format!("hooks/{name}/hook.toml"))).unwrap())
        .unwrap()
}

/// Brings in the hook whose command holds `marker`, as `name`.
async fn bring(hub: &Hub, marker: &str, name: &str) {
    let page = get(hub, "/hooks").await;
    let key = key_after(&page, marker);
    let (status, location, body) =
        post(hub, "/import/hook", &[("key", &key), ("name", name)]).await;
    assert_eq!(status, StatusCode::SEE_OTHER, "{body}");
    assert!(location.starts_with("/hooks?done=hook"), "{location}");
}

#[tokio::test]
async fn bring_in_carries_the_script_and_calls_it_from_its_folder() {
    let command = "python3 ~/.claude/hooks/guard.py";
    let hub = hub(&[command], &[]);
    let page = get(&hub, "/hooks").await;
    assert!(
        page.contains("comes along"),
        "the row says the script comes along"
    );
    bring(&hub, "guard.py", "guard").await;
    let k = &hub.knowledge;
    let run = fs::read_to_string(k.join("hooks/guard/run.sh")).unwrap();
    assert!(
        run.ends_with("\npython3 \"$(dirname \"$0\")/guard.py\"\n"),
        "{run}"
    );
    let copy = k.join("hooks/guard/guard.py");
    assert_eq!(
        fs::read_to_string(&copy).unwrap(),
        "import sys\nsys.exit(0)\n"
    );
    assert!(
        fs::metadata(&copy).unwrap().permissions().mode() & 0o111 != 0,
        "its exec bit is kept"
    );
    let m = read_manifest(k, "guard");
    assert_eq!(m.machines, None, "it runs on every machine");
    assert_eq!(m.replaces.as_deref(), Some(command));
    assert!(git(k, &["status", "--porcelain"]).is_empty());
    assert!(git(k, &["log", "-1", "--format=%B"]).contains("Atlas-Change: hub"));

    // The copy runs from run.sh wherever the folder sits, with nothing in the home.
    let moved = hub.home.join("elsewhere");
    fs::create_dir_all(&moved).unwrap();
    for f in ["run.sh", "guard.py"] {
        fs::copy(k.join("hooks/guard").join(f), moved.join(f)).unwrap();
    }
    fs::remove_file(hub.home.join(".claude/hooks/guard.py")).unwrap();
    let ran = Command::new(moved.join("run.sh"))
        .current_dir("/")
        .output()
        .unwrap();
    assert!(ran.status.success(), "{ran:?}");

    // Home has nothing to repair or say about it.
    let home = get(&hub, "/").await;
    assert!(!home.contains("data-repair"), "{home}");
    assert!(!home.contains("runs only on"), "{home}");
}

#[tokio::test]
async fn other_paths_on_the_command_line_are_named_and_keep_it_here() {
    let hub = hub(
        &["python3 ~/.claude/hooks/guard.py --config ~/notes/guard.json"],
        &[],
    );
    let outside = get(&hub, "/hooks").await;
    assert!(
        outside.contains("This machine only: it also names ~/notes/guard.json"),
        "{outside}"
    );
    bring(&hub, "guard.py", "guard").await;
    let k = &hub.knowledge;
    assert!(
        k.join("hooks/guard/guard.py").is_file(),
        "the script still comes along"
    );
    let m = read_manifest(k, "guard");
    assert_eq!(m.machines, Some(vec![MACHINE.to_owned()]));
    let page = get(&hub, "/hooks").await;
    assert!(page.contains("Also names"), "{page}");
    assert!(page.contains("~/<wbr>notes/<wbr>guard.json"), "{page}");
    assert!(page.contains(&format!("{MACHINE} only")), "{page}");
    let home = get(&hub, "/").await;
    assert!(
        home.contains(&format!("guard runs only on {MACHINE}")),
        "{home}"
    );
}

#[tokio::test]
async fn what_cant_be_carried_keeps_the_hook_on_this_machine() {
    let elsewhere = tempfile::tempdir().unwrap();
    let outside_home = elsewhere.path().canonicalize().unwrap().join("x.py");
    write(&outside_home, "x\n");
    let shapes: Vec<(String, &str)> = vec![
        (
            "python3 ~/missing.py".into(),
            "~/missing.py is not on this machine",
        ),
        ("bash ~/hookdir".into(), "~/hookdir is a folder"),
        ("python3 ~/linked.py".into(), "~/linked.py is a link"),
        (
            format!("python3 {}", outside_home.display()),
            "is outside your home folder",
        ),
        (
            "python3 ~/.claude/hooks/guard.py | tee ~/log".into(),
            "its command can't be read for sure",
        ),
        (
            "cat ~/notes/guard.json".into(),
            "it also names ~/notes/guard.json",
        ),
    ];
    let commands: Vec<&str> = shapes.iter().map(|(c, _)| c.as_str()).collect();
    let hub = hub(&commands, &[]);
    fs::create_dir_all(hub.home.join("hookdir")).unwrap();
    symlink(
        hub.home.join(".claude/hooks/guard.py"),
        hub.home.join("linked.py"),
    )
    .unwrap();
    let page = get(&hub, "/hooks").await;
    for (i, (command, why)) in shapes.iter().enumerate() {
        assert!(page.contains(why), "{command}: {why}");
        let name = format!("shape-{i}");
        let marker = command.split_whitespace().nth(1).unwrap();
        let page = get(&hub, "/hooks").await;
        let key = key_after(&page, marker);
        let (status, _, body) = post(&hub, "/import/hook", &[("key", &key), ("name", &name)]).await;
        assert_eq!(status, StatusCode::SEE_OTHER, "{command}: {body}");
        let dir = hub.knowledge.join("hooks").join(&name);
        let m = read_manifest(&hub.knowledge, &name);
        assert_eq!(m.machines, Some(vec![MACHINE.to_owned()]), "{command}");
        let files: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(
            files.len(),
            2,
            "{command}: only hook.toml and run.sh: {files:?}"
        );
        let run = fs::read_to_string(dir.join("run.sh")).unwrap();
        assert!(run.ends_with(&format!("\n{command}\n")), "{command}: {run}");
    }
}

#[tokio::test]
async fn home_brings_in_the_script_of_a_hook_brought_in_before() {
    let old = "python3 ~/.claude/hooks/guard.py";
    let hub = hub(&[], &[("no-worktrees-in-projects", old)]);
    let home = get(&hub, "/").await;
    assert!(
        home.contains("no-worktrees-in-projects calls a script outside Atlas"),
        "{home}"
    );
    assert!(home.contains("Bring its script in"), "{home}");
    let hooks = get(&hub, "/hooks").await;
    assert!(
        hooks.contains("outside Atlas. Home offers to bring it in."),
        "{hooks}"
    );

    let k = &hub.knowledge;
    let before = commits(k);
    let (status, location, body) =
        post(&hub, "/hooks/global/no-worktrees-in-projects/script", &[]).await;
    assert_eq!(status, StatusCode::SEE_OTHER, "{body}");
    assert!(location.starts_with("/?done=script"), "{location}");
    assert_eq!(commits(k), before + 1, "one change");
    let msg = git(k, &["log", "-1", "--format=%B"]);
    assert!(
        msg.starts_with(
            "Bring no-worktrees-in-projects's script ~/.claude/hooks/guard.py into Atlas"
        ) && msg.contains("Atlas-Change: hub"),
        "{msg}"
    );
    let dir = k.join("hooks/no-worktrees-in-projects");
    assert_eq!(
        fs::read_to_string(dir.join("run.sh")).unwrap(),
        wrapper("python3 \"$(dirname \"$0\")/guard.py\"")
    );
    assert!(
        fs::metadata(dir.join("run.sh"))
            .unwrap()
            .permissions()
            .mode()
            & 0o111
            != 0
    );
    assert!(
        fs::metadata(dir.join("guard.py"))
            .unwrap()
            .permissions()
            .mode()
            & 0o111
            != 0
    );
    let m = read_manifest(k, "no-worktrees-in-projects");
    assert_eq!(
        m.replaces.as_deref(),
        Some(old),
        "the original entry is still replaced"
    );
    assert_eq!(m.machines, None);
    let home = get(&hub, "/").await;
    assert!(
        !home.contains("data-repair"),
        "the repair is one-time: {home}"
    );
}

#[tokio::test]
async fn a_script_not_on_this_machine_is_offered_this_machine_only() {
    let hub = hub(
        &[],
        &[("app-store-compliance-guard", "bash ~/.claude/hooks/gone.sh")],
    );
    let home = get(&hub, "/").await;
    assert!(home.contains("This machine only"), "{home}");
    assert!(
        home.contains("~/<wbr>.claude/<wbr>hooks/<wbr>gone.sh is not on this machine"),
        "{home}"
    );
    let (status, _, body) =
        post(&hub, "/hooks/global/app-store-compliance-guard/script", &[]).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert!(body.contains("can't be brought in"), "{body}");
    let (status, location, body) = post(
        &hub,
        "/hooks/global/app-store-compliance-guard/machine",
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER, "{body}");
    assert!(location.starts_with("/?done=machine"), "{location}");
    let m = read_manifest(&hub.knowledge, "app-store-compliance-guard");
    assert_eq!(m.machines, Some(vec![MACHINE.to_owned()]));
    let home = get(&hub, "/").await;
    assert!(!home.contains("data-repair"), "{home}");
    assert!(
        home.contains(&format!(
            "app-store-compliance-guard runs only on {MACHINE}"
        )),
        "{home}"
    );
    // Asked again, it is refused and nothing changes.
    let before = commits(&hub.knowledge);
    let (status, _, _) = post(
        &hub,
        "/hooks/global/app-store-compliance-guard/machine",
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(commits(&hub.knowledge), before);
}

#[tokio::test]
async fn the_repair_is_refused_without_a_session_on_a_dirty_store_and_for_a_link() {
    let hub = hub(
        &[],
        &[
            ("guard", "python3 ~/.claude/hooks/guard.py"),
            ("linked", "python3 ~/linked.py"),
        ],
    );
    symlink(
        hub.home.join(".claude/hooks/guard.py"),
        hub.home.join("linked.py"),
    )
    .unwrap();
    let k = &hub.knowledge;
    let before = commits(k);
    let run = fs::read_to_string(k.join("hooks/guard/run.sh")).unwrap();

    let (status, _, _) = post_as(&hub, "/hooks/global/guard/script", &[], false).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "no session");

    write(&k.join("hooks/guard/notes.txt"), "mine\n");
    let (status, _, body) = post(&hub, "/hooks/global/guard/script", &[]).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert!(body.contains("uncommitted"), "{body}");
    assert_eq!(
        fs::read_to_string(k.join("hooks/guard/run.sh")).unwrap(),
        run
    );
    assert!(!k.join("hooks/guard/guard.py").exists());
    assert_eq!(
        fs::read_to_string(k.join("hooks/guard/notes.txt")).unwrap(),
        "mine\n"
    );
    fs::remove_file(k.join("hooks/guard/notes.txt")).unwrap();

    let (status, _, body) = post(&hub, "/hooks/global/linked/script", &[]).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert!(body.contains("is a link"), "{body}");

    let (status, _, _) = post(&hub, "/hooks/myproject/guard/script", &[]).await;
    assert_eq!(status, StatusCode::CONFLICT, "only Global hooks");
    let (status, _, _) = post(&hub, "/hooks/global/nothing-here/script", &[]).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(commits(k), before, "nothing was committed");
}
