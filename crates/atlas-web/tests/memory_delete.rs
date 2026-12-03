//! Deleting memory files (single and bulk) over HTTP against a temporary git store.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use atlas_fs::Sources;
use atlas_web::{Access, AppState, Writer, router};
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode, header};
use tower::ServiceExt;

const ORIGIN: &str = "https://hub.test";
const LOGIN: &str = "owner@github";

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

fn repo(dir: &Path, files: &[(&str, &str)]) {
    fs::create_dir_all(dir).unwrap();
    git(dir, &["init", "-q", "-b", "main"]);
    git(dir, &["config", "user.name", "Test"]);
    git(dir, &["config", "user.email", "test@example.com"]);
    for (rel, text) in files {
        write(&dir.join(rel), text);
    }
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", "start"]);
}

struct Hub {
    _tmp: tempfile::TempDir,
    knowledge: PathBuf,
    app: axum::Router,
    cookie: String,
    csrf: String,
}

fn hub() -> Hub {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    let knowledge = home.join("Knowledge");
    repo(
        &knowledge,
        &[
            ("AGENTS.md", "# Rules\n"),
            ("memory/index.md", "# Index\n"),
            (
                "memory/fact-a.md",
                "---\nname: fact-a\ndescription: First fact\nmetadata:\n  type: user\n---\nA.\n",
            ),
            (
                "memory/fact-b.md",
                "---\nname: fact-b\ndescription: Second fact\nmetadata:\n  type: feedback\n---\nB.\n",
            ),
            (
                "memory/hosts/laptop/disk.md",
                "---\nname: disk\ndescription: Laptop disk\nmetadata:\n  type: reference\n  host: laptop\n---\nNVMe.\n",
            ),
        ],
    );
    let sources = Sources {
        home: home.clone(),
        knowledge: knowledge.clone(),
        public_skills: None,
        projects: Vec::new(),
    };
    let writer = Writer::open(ORIGIN, &home.join("state"), Duration::from_mins(30)).unwrap();
    let (cookie, csrf) = writer.test_session();
    let state = AppState::new(sources, "test-hub", Vec::new(), Some(writer));
    let app = router(state, Access::new(vec![LOGIN.to_owned()]));
    Hub {
        _tmp: tmp,
        knowledge,
        app,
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

fn get(hub: &Hub, path: &str, signed_in: bool) -> Request<Body> {
    let mut req = Request::get(path).header("tailscale-user-login", LOGIN);
    if signed_in {
        req = req.header(header::COOKIE, &hub.cookie);
    }
    req.body(Body::empty()).unwrap()
}

fn post(hub: &Hub, path: &str, fields: &[(&str, &str)], signed_in: bool) -> Request<Body> {
    let body: String = fields
        .iter()
        .map(|(k, v)| format!("{k}={}", urlencode(v)))
        .collect::<Vec<_>>()
        .join("&");
    let mut req = Request::post(path)
        .header("tailscale-user-login", LOGIN)
        .header(header::ORIGIN, ORIGIN)
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
    if signed_in {
        req = req.header(header::COOKIE, &hub.cookie);
    }
    req.body(Body::from(body)).unwrap()
}

#[tokio::test]
async fn deleting_a_single_memory_note_commits_its_removal() {
    let hub = hub();
    let (status, _, page) = send(&hub, get(&hub, "/memory/fact-a", true)).await;
    assert_eq!(status, StatusCode::OK);
    assert!(page.contains("/memory/fact-a/delete"), "{page}");

    // Unauthenticated posts are refused.
    let (status, ..) = send(
        &hub,
        post(
            &hub,
            "/memory/fact-a/delete",
            &[("csrf", &hub.csrf), ("file", "memory/fact-a.md")],
            false,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(hub.knowledge.join("memory/fact-a.md").exists());

    // Signed-in delete removes the file in one Knowledge commit.
    let (status, location, _) = send(
        &hub,
        post(
            &hub,
            "/memory/fact-a/delete",
            &[("csrf", &hub.csrf), ("file", "memory/fact-a.md")],
            true,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert!(location.starts_with("/memory?saved="), "{location}");
    assert!(!hub.knowledge.join("memory/fact-a.md").exists());
    assert!(hub.knowledge.join("memory/fact-b.md").exists());
    assert_eq!(
        git(&hub.knowledge, &["log", "-1", "--format=%s"]).trim(),
        "Delete memory fact-a in Mixtape"
    );
    assert_eq!(
        git(
            &hub.knowledge,
            &["show", "--name-only", "--format=", "HEAD"]
        )
        .trim(),
        "memory/fact-a.md"
    );
}

#[tokio::test]
async fn bulk_delete_confirms_then_removes_all_selected_in_one_commit() {
    let hub = hub();
    let (status, _, page) = send(&hub, get(&hub, "/memory?select=1", true)).await;
    assert_eq!(status, StatusCode::OK);
    assert!(page.contains(r#"action="/memory/bulk""#));
    assert!(page.contains(r#"value="memory/fact-a.md""#));
    assert!(page.contains(r#"value="memory/hosts/laptop/disk.md""#));
    assert!(page.contains(r#"data-fold="memory-atlas""#));

    // First post without confirmed=1 redirects to /memory/confirm.
    let (status, location, _) = send(
        &hub,
        post(
            &hub,
            "/memory/bulk",
            &[
                ("csrf", &hub.csrf),
                ("action", "delete"),
                ("f", "memory/fact-a.md"),
                ("f", "memory/hosts/laptop/disk.md"),
                ("back", "/memory"),
            ],
            true,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert!(location.starts_with("/memory/confirm?"), "{location}");
    assert!(hub.knowledge.join("memory/fact-a.md").exists());

    // Confirmation page lists both notes.
    let (status, _, confirm_page) = send(&hub, get(&hub, &location, true)).await;
    assert_eq!(status, StatusCode::OK);
    assert!(confirm_page.contains("Delete 2 notes?"), "{confirm_page}");
    assert!(confirm_page.contains("memory/fact-a.md"));
    assert!(confirm_page.contains("memory/hosts/laptop/disk.md"));

    // Confirmed post deletes both in one commit.
    let (status, location, _) = send(
        &hub,
        post(
            &hub,
            "/memory/bulk",
            &[
                ("csrf", &hub.csrf),
                ("action", "delete"),
                ("f", "memory/fact-a.md"),
                ("f", "memory/hosts/laptop/disk.md"),
                ("back", "/memory"),
                ("confirmed", "1"),
            ],
            true,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert!(location.starts_with("/memory?saved="), "{location}");
    assert!(!hub.knowledge.join("memory/fact-a.md").exists());
    assert!(!hub.knowledge.join("memory/hosts/laptop/disk.md").exists());
    assert!(hub.knowledge.join("memory/fact-b.md").exists());
    assert_eq!(
        git(&hub.knowledge, &["log", "-1", "--format=%s"]).trim(),
        "Delete 2 memory notes in Mixtape"
    );

    // Refuses index.md and files outside memory/.
    let (status, ..) = send(
        &hub,
        post(
            &hub,
            "/memory/bulk",
            &[
                ("csrf", &hub.csrf),
                ("action", "delete"),
                ("f", "memory/index.md"),
                ("confirmed", "1"),
            ],
            true,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(hub.knowledge.join("memory/index.md").exists());
}

fn commits(dir: &Path) -> usize {
    git(dir, &["rev-list", "--count", "HEAD"])
        .trim()
        .parse()
        .unwrap()
}

/// A note git ignores has no history, so deleting it could never be undone: refused.
#[tokio::test]
async fn a_note_git_ignores_is_never_deleted() {
    let hub = hub();
    write(&hub.knowledge.join(".gitignore"), "memory/private.md\n");
    git(&hub.knowledge, &["add", ".gitignore"]);
    git(&hub.knowledge, &["commit", "-q", "-m", "ignore"]);
    write(
        &hub.knowledge.join("memory/private.md"),
        "---\nname: private\ndescription: Kept out of git\n---\nOnly here.\n",
    );
    let (status, _, page) = send(&hub, get(&hub, "/memory/private", true)).await;
    assert_eq!(status, StatusCode::OK, "{page}");
    let before = commits(&hub.knowledge);

    let (status, _, body) = send(
        &hub,
        post(
            &hub,
            "/memory/private/delete",
            &[("csrf", &hub.csrf), ("file", "memory/private.md")],
            true,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    let (status, _, body) = send(
        &hub,
        post(
            &hub,
            "/memory/bulk",
            &[
                ("csrf", &hub.csrf),
                ("action", "delete"),
                ("f", "memory/fact-a.md"),
                ("f", "memory/private.md"),
                ("confirmed", "1"),
            ],
            true,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert!(hub.knowledge.join("memory/private.md").exists());
    assert!(
        hub.knowledge.join("memory/fact-a.md").exists(),
        "a bulk delete is all or nothing"
    );
    assert_eq!(commits(&hub.knowledge), before);
}

/// Without a session, without the CSRF token, or from another site, nothing is deleted.
#[tokio::test]
async fn deletes_need_a_session_csrf_and_this_origin() {
    let hub = hub();
    let one = [("csrf", hub.csrf.as_str()), ("file", "memory/fact-a.md")];
    let bulk = [
        ("csrf", hub.csrf.as_str()),
        ("action", "delete"),
        ("f", "memory/fact-a.md"),
        ("confirmed", "1"),
    ];
    let cross = |path: &str, fields: &[(&str, &str)]| {
        let mut req = post(&hub, path, fields, true);
        req.headers_mut()
            .insert(header::ORIGIN, "https://evil.test".parse().unwrap());
        req
    };
    for req in [
        post(&hub, "/memory/fact-a/delete", &one, false),
        post(&hub, "/memory/fact-a/delete", &one[1..], true),
        cross("/memory/fact-a/delete", &one),
        post(&hub, "/memory/bulk", &bulk, false),
        post(&hub, "/memory/bulk", &bulk[1..], true),
        cross("/memory/bulk", &bulk),
    ] {
        let (status, _, body) = send(&hub, req).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    }
    assert!(hub.knowledge.join("memory/fact-a.md").exists());
}

/// Names and paths from the form or the URL can only pick a note Atlas lists, never a
/// file elsewhere, an index, or something reached through a link.
#[tokio::test]
async fn crafted_names_and_links_delete_nothing() {
    let hub = hub();
    let outside = hub.knowledge.parent().unwrap().join("outside");
    write(
        &outside.join("secret.md"),
        "---\nname: secret\ndescription: Not Atlas's\n---\nKeep.\n",
    );
    std::os::unix::fs::symlink(
        outside.join("secret.md"),
        hub.knowledge.join("memory/linked.md"),
    )
    .unwrap();
    std::os::unix::fs::symlink(&outside, hub.knowledge.join("memory/hosts/elsewhere")).unwrap();
    git(&hub.knowledge, &["add", "-A"]);
    git(&hub.knowledge, &["commit", "-q", "-m", "links"]);
    let before = commits(&hub.knowledge);

    for (path, file) in [
        ("/memory/fact-a/delete", "memory/../AGENTS.md"),
        ("/memory/fact-a/delete", "/etc/hostname"),
        ("/memory/fact-a/delete", "memory/fact-b.md"),
        ("/memory/..%2FAGENTS/delete", ""),
        ("/memory/index/delete", "memory/index.md"),
        ("/memory/linked/delete", "memory/linked.md"),
        ("/memory/secret/delete", "memory/hosts/elsewhere/secret.md"),
    ] {
        let (status, _, body) = send(
            &hub,
            post(&hub, path, &[("csrf", &hub.csrf), ("file", file)], true),
        )
        .await;
        assert!(status.is_client_error(), "{path} {file}: {status} {body}");
    }
    for f in [
        "AGENTS.md",
        "memory/../AGENTS.md",
        "/etc/hostname",
        "memory/index.md",
        "memory/linked.md",
        "memory/hosts/elsewhere/secret.md",
        "memory%2Ffact-a.md",
    ] {
        let (status, _, body) = send(
            &hub,
            post(
                &hub,
                "/memory/bulk",
                &[
                    ("csrf", &hub.csrf),
                    ("action", "delete"),
                    ("f", f),
                    ("confirmed", "1"),
                ],
                true,
            ),
        )
        .await;
        assert!(status.is_client_error(), "{f}: {status} {body}");
    }
    assert_eq!(commits(&hub.knowledge), before);
    assert!(outside.join("secret.md").exists());
    assert!(hub.knowledge.join("memory/fact-b.md").exists());
    assert!(hub.knowledge.join("AGENTS.md").exists());
    assert!(hub.knowledge.join("memory/index.md").exists());
    assert!(
        fs::symlink_metadata(hub.knowledge.join("memory/linked.md")).is_ok(),
        "the link itself stays"
    );
}

/// The confirm page lists exactly what the confirmed post then deletes, and nothing is
/// deleted before that post.
#[tokio::test]
async fn bulk_confirm_lists_exactly_what_it_deletes() {
    let hub = hub();
    let (status, location, _) = send(
        &hub,
        post(
            &hub,
            "/memory/bulk",
            &[
                ("csrf", &hub.csrf),
                ("action", "delete"),
                ("f", "memory/fact-b.md"),
                ("f", "memory/fact-b.md"),
                ("back", "https://evil.test/"),
            ],
            true,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    let (_, _, page) = send(&hub, get(&hub, &location, true)).await;
    assert!(page.contains("Delete 1 note?"), "{page}");
    assert_eq!(page.matches(r#"name="f""#).count(), 1, "{page}");
    assert!(page.contains(r#"value="memory/fact-b.md""#), "{page}");
    assert!(!page.contains("evil.test"), "{page}");
    assert!(hub.knowledge.join("memory/fact-b.md").exists());
}

/// A note edited by hand since the page was opened (not committed yet) is refused, so
/// the edit isn't lost; one already gone is refused too, and nothing else is touched.
#[tokio::test]
async fn a_note_changed_underneath_is_not_deleted() {
    let hub = hub();
    let before = commits(&hub.knowledge);
    let edited = "---\nname: fact-a\ndescription: First fact\n---\nEdited by hand.\n";
    git(&hub.knowledge, &["rm", "-q", "memory/fact-b.md"]);
    git(&hub.knowledge, &["commit", "-q", "-m", "gone by hand"]);
    fs::write(hub.knowledge.join("memory/fact-a.md"), edited).unwrap();
    let (status, _, body) = send(
        &hub,
        post(
            &hub,
            "/memory/fact-a/delete",
            &[("csrf", &hub.csrf), ("file", "memory/fact-a.md")],
            true,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert!(body.contains("uncommitted"), "{body}");
    assert_eq!(
        fs::read_to_string(hub.knowledge.join("memory/fact-a.md")).unwrap(),
        edited
    );
    let (status, _, body) = send(
        &hub,
        post(
            &hub,
            "/memory/bulk",
            &[
                ("csrf", &hub.csrf),
                ("action", "delete"),
                ("f", "memory/hosts/laptop/disk.md"),
                ("f", "memory/fact-b.md"),
                ("confirmed", "1"),
            ],
            true,
        ),
    )
    .await;
    assert!(status.is_client_error(), "{status} {body}");
    assert!(hub.knowledge.join("memory/hosts/laptop/disk.md").exists());
    assert_eq!(commits(&hub.knowledge), before + 1);
}
