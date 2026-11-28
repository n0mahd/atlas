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
        "Delete memory fact-a in Atlas"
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
        "Delete 2 memory notes in Atlas"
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
