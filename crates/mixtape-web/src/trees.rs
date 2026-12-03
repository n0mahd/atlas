//! `GET /api/source/{key}/{commit}`: a paired machine fetches the tree an update pins
//! from the hub, so it needs no git remote or credentials of its own (decision 00XX).
//!
//! Security invariants:
//! - Strictly requires a valid paired machine token (`Clients::authenticate`, never
//!   unauthenticated, never a gateway or CLI admin token), behind the hub's Tailscale
//!   peer-UID login middleware.
//! - Serves ONLY commits pinned by a stored `VerifiedRelease` whose passkey signature
//!   checks out against the hub's enrolled owner keys for this hub's origin.
//! - Validates the tree (`mixtape_git::Repo::validate_tree`: file-count and total-byte
//!   caps, allowed file/symlink modes only, no absolute/`..`/`.git` paths, no symlinks
//!   escaping the tree) BEFORE packing and streaming.
//! - Bounds concurrency (`MAX_CONCURRENT_PACKS`), memory (`CHUNK * CHUNKS_AHEAD`), and
//!   streamed pack size (`MAX_PACK_BYTES`).

use std::io::Read as _;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use axum::body::{Body, Bytes};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use mixtape_core::release::{OwnerKey, SourceId};
use tokio::sync::OwnedSemaphorePermit;

use crate::release::Store;
use crate::{AppError, AppState};

/// How much of a pack the hub reads ahead of a slow machine: chunks of this size, at
/// most [`CHUNKS_AHEAD`] of them waiting, so memory stays bounded whatever the size.
const CHUNK: usize = 64 * 1024;
const CHUNKS_AHEAD: usize = 4;

/// Maximum concurrent tree-pack streams served by the hub at once, so a flood of
/// requests cannot spawn unbounded `git pack-objects` processes or exhaust blocking threads.
pub(crate) const MAX_CONCURRENT_PACKS: usize = 4;

/// The tree some stored, signature-verified update (`VerifiedRelease`) pins for `id` at
/// `commit`, newest update first. None when no verified update pins that commit for that
/// source.
#[must_use]
pub fn pinned_tree(
    store: &Store,
    keys: &[OwnerKey],
    hub: &mixtape_verify::Hub,
    id: &SourceId,
    commit: &str,
) -> Option<String> {
    if mixtape_git::check_oid(commit).is_err() || keys.is_empty() {
        return None;
    }
    let needle = commit.as_bytes();
    let now = crate::clients::now();
    let numbers = store.numbers();
    let first_owner = numbers
        .iter()
        .copied()
        .find(|n| store.get(*n).is_some_and(|r| r.signature.is_some()));
    numbers.into_iter().rev().find_map(|n| {
        let signed = store.get(n)?;
        // Cheap pre-filter on raw base64-decoded bytes (no JSON parsing) so 404 requests
        // never trigger O(N) signature verifications across old releases.
        let raw = crate::distribute::decode_b64(&signed.manifest)?;
        if !raw.windows(needle.len()).any(|w| w == needle) {
            return None;
        }
        let verified = if signed.delegated.is_some() {
            let prior = first_owner.filter(|first| *first < n)?;
            mixtape_verify::verify_release_at(&signed, hub.origin, keys, Some(prior), now).ok()?
        } else {
            mixtape_verify::verify_release(signed, keys, hub).ok()?
        };
        let manifest = verified.manifest();
        if manifest.hub != hub.origin {
            return None;
        }
        let source = manifest.source(id)?;
        (source.commit.as_str() == commit).then(|| source.tree.as_str().to_owned())
    })
}

fn refuse(status: StatusCode, msg: &'static str) -> Response {
    (status, msg).into_response()
}

enum Lookup {
    Ready(mixtape_git::Repo, String),
    Missing,
    Unsafe(String),
}

pub(crate) async fn api_source(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((key, commit)): Path<(String, String)>,
) -> Result<Response, AppError> {
    let w = s.writer.as_ref().ok_or(AppError::NotFound)?;
    let Some(client) = w.clients.authenticate(&headers) else {
        return Ok(refuse(StatusCode::UNAUTHORIZED, "Unknown client token.\n"));
    };
    if mixtape_git::check_oid(&commit).is_err() {
        return Ok(refuse(
            StatusCode::NOT_FOUND,
            "That isn't a full commit id.\n",
        ));
    }
    let id = SourceId::from_key(&key);
    let root = match &id {
        Some(SourceId::Knowledge) => Some(s.sources.knowledge.clone()),
        Some(SourceId::PublicSkills) => s.sources.public_skills.clone(),
        _ => None,
    };
    let (Some(id), Some(root)) = (id, root) else {
        return Ok(refuse(
            StatusCode::NOT_FOUND,
            "This hub has no such source.\n",
        ));
    };
    let Ok(permit) = Arc::clone(&s.tree_packs).try_acquire_owned() else {
        return Ok(refuse(
            StatusCode::SERVICE_UNAVAILABLE,
            "The hub is busy sending updates. Try again in a moment.\n",
        ));
    };
    let store = w.releases.clone();
    let keys = w.signer.owner_keys();
    let origin = w.origin().to_owned();
    let rp_id = crate::distribute::rp_id(w);
    let wanted = commit.clone();
    let found = tokio::task::spawn_blocking(move || {
        let hub = mixtape_verify::Hub {
            origin: &origin,
            rp_id: &rp_id,
        };
        let Some(tree) = pinned_tree(&store, &keys, &hub, &id, &wanted) else {
            return Lookup::Missing;
        };
        let Ok(repo) = mixtape_git::Repo::open(&root) else {
            return Lookup::Missing;
        };
        // Checked before answering, so a missing tree is a plain 404, not a cut-off pack.
        if !repo.has_tree(&tree) {
            return Lookup::Missing;
        }
        match repo.validate_tree(&tree, mixtape_git::TreeLimits::DEFAULT) {
            Ok(()) => Lookup::Ready(repo, tree),
            Err(e) => Lookup::Unsafe(e.to_string()),
        }
    })
    .await
    .map_err(|_| AppError::Internal)?;
    let (repo, tree) = match found {
        Lookup::Ready(repo, tree) => (repo, tree),
        Lookup::Missing => {
            return Ok(refuse(
                StatusCode::NOT_FOUND,
                "No update pins that commit for this source, or the hub no longer has it.\n",
            ));
        }
        Lookup::Unsafe(why) => {
            tracing::warn!("refused to serve {key} tree at {commit}: {why}");
            return Ok(refuse(
                StatusCode::UNPROCESSABLE_ENTITY,
                "The pinned tree failed safety checks and cannot be served.\n",
            ));
        }
    };
    let pack = repo
        .pack_tree(&tree, mixtape_git::MAX_PACK_BYTES)
        .map_err(|e| {
            tracing::error!("couldn't pack the {key} tree at {commit}: {e}");
            AppError::Internal
        })?;
    tracing::info!(
        "sending the {key} tree at {commit} to {} ({})",
        client.machine,
        client.user
    );
    let mut res = Body::new(PackBody::stream(pack, permit)).into_response();
    res.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/x-git-packed-objects"),
    );
    Ok(res)
}

/// A response body fed by a blocking thread reading `git pack-objects`.
struct PackBody {
    rx: tokio::sync::mpsc::Receiver<Result<Bytes, std::io::Error>>,
}

impl PackBody {
    fn stream(mut pack: mixtape_git::TreePack, permit: OwnedSemaphorePermit) -> Self {
        let (tx, rx) = tokio::sync::mpsc::channel(CHUNKS_AHEAD);
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            loop {
                let mut buf = vec![0; CHUNK];
                let sent = match pack.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        buf.truncate(n);
                        tx.blocking_send(Ok(Bytes::from(buf)))
                    }
                    Err(e) => {
                        let _ = tx.blocking_send(Err(e));
                        break;
                    }
                };
                // The machine went away: dropping the pack stops git and releases the permit.
                if sent.is_err() {
                    break;
                }
            }
        });
        Self { rx }
    }
}

impl http_body::Body for PackBody {
    type Data = Bytes;
    type Error = std::io::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<http_body::Frame<Bytes>, Self::Error>>> {
        self.rx
            .poll_recv(cx)
            .map(|chunk| chunk.map(|r| r.map(http_body::Frame::data)))
    }
}
