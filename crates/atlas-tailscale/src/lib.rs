//! Who a request to the hub is from, when `tailscale serve` fronts the hub's Unix socket.
//!
//! `tailscale serve` deletes any `Tailscale-User-Login` a client sent and sets the login
//! of the tailnet peer it is proxying for. That header is the only identity a backend
//! gets over a Unix socket: the peer's address arrives only as `X-Forwarded-For`, another
//! header. So the header is worth exactly as much as the guarantee that tailscaled put it
//! there. Any process that can open the socket can send the same bytes.
//!
//! What tells them apart is the kernel, not the request: the socket reports the user id
//! of the process that connected (`SO_PEERCRED`), which a process can't fake. tailscaled
//! runs as root and the hub as its own user, so [`Serve`] believes the header only on a
//! connection from tailscaled's user (`documents/decisions.md`, "The login header counts
//! only on tailscaled's connections").
//!
//! Tailscale's `WhoIs` isn't used: it answers for whatever address it is given, and here
//! that address would come from a header too. tailscaled already runs `WhoIs` on the real
//! connection when it sets the login.

use axum::extract::connect_info::Connected;
use axum::http::HeaderMap;
use axum::serve::IncomingStream;
use tokio::net::UnixListener;

/// The header `tailscale serve` puts the peer's login in, such as `user@github`.
pub const LOGIN_HEADER: &str = "tailscale-user-login";

/// The header `tailscale serve` sets on a request that came in through Funnel, from the
/// public internet rather than the tailnet.
pub const FUNNEL_HEADER: &str = "tailscale-funnel-request";

/// The process at the other end of a connection to the hub's socket, as the kernel
/// reports it. Serve the router with
/// `into_make_service_with_connect_info::<Peer>()` so every request carries one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Peer {
    uid: Option<u32>,
}

impl Peer {
    /// A peer running as `uid`, for tests that hand a router a request directly.
    #[must_use]
    pub fn with_uid(uid: u32) -> Self {
        Self { uid: Some(uid) }
    }

    /// The connecting process's user id, if the kernel reported it.
    #[must_use]
    pub fn uid(&self) -> Option<u32> {
        self.uid
    }
}

impl Connected<IncomingStream<'_, UnixListener>> for Peer {
    fn connect_info(stream: IncomingStream<'_, UnixListener>) -> Self {
        Self {
            uid: stream.io().peer_cred().ok().map(|c| c.uid()),
        }
    }
}

/// Which connections may say who a request is from: those made by the user tailscaled
/// runs as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Serve {
    uid: u32,
}

/// Why a request has no login.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// The connection didn't come from tailscaled's user (or its user is unknown).
    NotTailscaled { uid: Option<u32> },
    /// tailscaled sent no login: the peer is a tagged device, came through Funnel, or
    /// the header isn't text.
    NoLogin,
    /// The request carries more than one login, so none of them can be believed.
    SeveralLogins,
    /// The request came in through Funnel, from outside the tailnet.
    Funnel,
}

impl Serve {
    /// tailscaled's user in the Tailscale packages: root.
    pub const DEFAULT_UID: u32 = 0;

    /// Believes connections from `uid`, the user tailscaled runs as.
    #[must_use]
    pub fn new(uid: u32) -> Self {
        Self { uid }
    }

    /// The user id whose connections are believed.
    #[must_use]
    pub fn uid(&self) -> u32 {
        self.uid
    }

    /// The Tailscale login on a request, provided the connection came from tailscaled.
    ///
    /// # Errors
    /// [`Refused`] says why there is no login to go by.
    pub fn login<'a>(
        &self,
        peer: Option<&Peer>,
        headers: &'a HeaderMap,
    ) -> Result<&'a str, Refused> {
        let uid = peer.and_then(Peer::uid);
        if uid != Some(self.uid) {
            return Err(Refused::NotTailscaled { uid });
        }
        if headers.contains_key(FUNNEL_HEADER) {
            return Err(Refused::Funnel);
        }
        let mut logins = headers.get_all(LOGIN_HEADER).iter();
        let login = logins.next().ok_or(Refused::NoLogin)?;
        if logins.next().is_some() {
            return Err(Refused::SeveralLogins);
        }
        login.to_str().map_err(|_| Refused::NoLogin)
    }
}

impl Default for Serve {
    fn default() -> Self {
        Self::new(Self::DEFAULT_UID)
    }
}
