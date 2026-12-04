//! The hub's client API (`/api/pair`, `/api/release`, `/api/report`), kept thin.

use std::time::Duration;

use mixtape_core::distribution::{
    AddMachineRequest, MachinesListResponse, PairCodeResponse, PairRequest, PairResponse,
    RemoveMachineResponse, Report,
};
use mixtape_core::release::SignedRelease;
use reqwest::StatusCode;
use reqwest::blocking::{Client, Response};

fn client() -> Result<Client, String> {
    Client::builder()
        .timeout(Duration::from_secs(30))
        .user_agent(concat!("mixtaped/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| e.to_string())
}

fn refused(resp: Response) -> String {
    let status = resp.status();
    let text = resp.text().unwrap_or_default();
    let text = text.trim();
    if text.is_empty() {
        format!("the hub answered {status}")
    } else {
        format!("the hub answered {status}: {text}")
    }
}

/// Pairs with the hub using the owner's one-time code.
///
/// # Errors
/// The hub is unreachable or refused the code.
pub fn pair(hub: &str, request: &PairRequest) -> Result<PairResponse, String> {
    let resp = client()?
        .post(format!("{hub}/api/pair"))
        .json(request)
        .send()
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(refused(resp));
    }
    resp.json()
        .map_err(|e| format!("the hub's answer isn't valid: {e}"))
}

/// Why the hub's latest release couldn't be had.
#[derive(Debug)]
pub enum ReleaseError {
    /// The hub doesn't know this login's token: it was unpaired there.
    Unpaired,
    /// The hub is unreachable or answered something else, in words.
    Failed(String),
}

/// What `/api/release` answered.
#[derive(Debug, Default)]
pub struct Answer {
    /// The update for this machine; None when the hub has none yet.
    pub release: Option<SignedRelease>,
    /// The hub's newest update number (`X-Mixtape-Latest`); absent from older hubs.
    pub latest: Option<u64>,
    /// What the hub holds for this login's gateway token (`X-Mixtape-Gateway`):
    /// `sha256:<hex>`, `revoked` or `none`; absent from older hubs or without a gateway.
    pub gateway: Option<String>,
}

impl Answer {
    /// The answer as a pass takes it.
    #[must_use]
    pub fn fetched(asked: Result<Self, ReleaseError>) -> (crate::pass::Fetched, Self) {
        use crate::pass::Fetched;
        match asked {
            Ok(mut a) => {
                let fetched = a
                    .release
                    .take()
                    .map_or(Fetched::Nothing, |r| Fetched::Release(Box::new(r)));
                (fetched, a)
            }
            Err(ReleaseError::Unpaired) => (Fetched::Unpaired, Self::default()),
            Err(ReleaseError::Failed(e)) => (Fetched::Unreachable(e), Self::default()),
        }
    }
}

/// The update the hub has for this login, which last applied `applied`: its newest, or
/// the newest the owner's passkey signed when this login has nothing applied or is behind
/// that one (a delegated update can't be a machine's first).
///
/// # Errors
/// The hub is unreachable, refused the token, or answered something else.
pub fn release(hub: &str, token: &str, applied: Option<u64>) -> Result<Answer, ReleaseError> {
    let applied = applied.map_or_else(|| "none".to_owned(), |n| n.to_string());
    let resp = client()
        .map_err(ReleaseError::Failed)?
        .get(format!("{hub}/api/release?applied={applied}"))
        .bearer_auth(token)
        .send()
        .map_err(|e| ReleaseError::Failed(e.to_string()))?;
    let header = |name: &str| {
        resp.headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned)
    };
    let latest = header("x-mixtape-latest").and_then(|v| v.parse().ok());
    let gateway = header("x-mixtape-gateway");
    let release = match resp.status() {
        StatusCode::NO_CONTENT => None,
        StatusCode::UNAUTHORIZED => return Err(ReleaseError::Unpaired),
        s if s.is_success() => Some(
            resp.json()
                .map_err(|e| ReleaseError::Failed(format!("the hub's update isn't valid: {e}")))?,
        ),
        _ => return Err(ReleaseError::Failed(refused(resp))),
    };
    Ok(Answer {
        release,
        latest,
        gateway,
    })
}

/// The hub's `/api/source/{key}/{commit}`: the pinned trees a copy lacks, as git packs.
#[derive(Clone)]
pub struct HubTrees {
    /// The hub's origin, such as `https://hub.example.ts.net`.
    pub hub: String,
    pub token: String,
}

impl std::fmt::Debug for HubTrees {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HubTrees")
            .field("hub", &self.hub)
            .field("token", &"<hidden>")
            .finish()
    }
}

impl crate::sources::Hub for HubTrees {
    fn tree(&self, key: &str, commit: &str) -> Result<Box<dyn std::io::Read>, String> {
        use mixtape_core::release::SourceId;
        if !matches!(
            SourceId::from_key(key),
            Some(SourceId::Knowledge | SourceId::PublicSkills)
        ) {
            return Err(format!("invalid source key {key:?}"));
        }
        if mixtape_git::check_oid(commit).is_err() {
            return Err(format!("invalid commit id {commit:?}"));
        }
        // A large tree on a slow link takes longer than the other calls' 30 seconds.
        // Never follow redirects, so bearer tokens and requests stay on the paired hub.
        let client = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(30))
            .timeout(Duration::from_mins(10))
            .user_agent(concat!("mixtaped/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|e| e.to_string())?;
        let resp = client
            .get(format!("{}/api/source/{key}/{commit}", self.hub))
            .bearer_auth(&self.token)
            .send()
            .map_err(|e| e.to_string())?;
        if resp.status() != StatusCode::OK {
            return Err(refused(resp));
        }
        if resp
            .content_length()
            .is_some_and(|n| n > mixtape_git::MAX_PACK_BYTES)
        {
            return Err(format!(
                "the hub's tree pack exceeds the {} byte limit",
                mixtape_git::MAX_PACK_BYTES
            ));
        }
        Ok(Box::new(resp))
    }
}

/// Why the hub gave no gateway token.
#[derive(Debug)]
pub enum GatewayTokenError {
    /// The owner revoked this login's gateway token; it gets one again once paired again.
    Revoked,
    Failed(String),
}

/// A gateway token for this login (each call replaces the last one the hub issued).
///
/// # Errors
/// The hub is unreachable, refused, or revoked this login's gateway token.
pub fn gateway_token(hub: &str, token: &str) -> Result<String, GatewayTokenError> {
    #[derive(serde::Deserialize)]
    struct Issued {
        token: String,
    }
    let resp = client()
        .map_err(GatewayTokenError::Failed)?
        .post(format!("{hub}/api/gateway/token"))
        .bearer_auth(token)
        .send()
        .map_err(|e| GatewayTokenError::Failed(e.to_string()))?;
    match resp.status() {
        StatusCode::FORBIDDEN => Err(GatewayTokenError::Revoked),
        s if s.is_success() => resp
            .json::<Issued>()
            .map(|i| i.token)
            .map_err(|e| GatewayTokenError::Failed(format!("the hub's answer isn't valid: {e}"))),
        _ => Err(GatewayTokenError::Failed(refused(resp))),
    }
}

/// Sends a pass's report.
///
/// # Errors
/// The hub is unreachable or refused it.
pub fn report(hub: &str, token: &str, report: &Report) -> Result<(), String> {
    let resp = client()?
        .post(format!("{hub}/api/report"))
        .bearer_auth(token)
        .json(report)
        .send()
        .map_err(|e| e.to_string())?;
    if resp.status().is_success() {
        Ok(())
    } else {
        Err(refused(resp))
    }
}

/// Lists all machines and paired accounts known to the hub (admin CLI token required).
///
/// # Errors
/// The hub is unreachable or refused the CLI token.
pub fn admin_machines(hub: &str, token: &str) -> Result<MachinesListResponse, String> {
    let resp = client()?
        .get(format!("{hub}/api/admin/machines"))
        .bearer_auth(token)
        .send()
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(refused(resp));
    }
    resp.json()
        .map_err(|e| format!("the hub's answer isn't valid: {e}"))
}

/// Requests a fresh one-time pairing code and install command from the hub.
///
/// # Errors
/// The hub is unreachable or refused the CLI token.
pub fn admin_pair_code(hub: &str, token: &str) -> Result<PairCodeResponse, String> {
    let resp = client()?
        .post(format!("{hub}/api/admin/pair-code"))
        .bearer_auth(token)
        .send()
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(refused(resp));
    }
    resp.json()
        .map_err(|e| format!("the hub's answer isn't valid: {e}"))
}

/// Adds a tracked machine name on the hub.
///
/// # Errors
/// The hub is unreachable or refused the name or token.
pub fn admin_add_machine(hub: &str, token: &str, name: &str) -> Result<String, String> {
    let resp = client()?
        .post(format!("{hub}/api/admin/machines"))
        .bearer_auth(token)
        .json(&AddMachineRequest {
            name: name.to_owned(),
        })
        .send()
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(refused(resp));
    }
    let added: AddMachineRequest = resp
        .json()
        .map_err(|e| format!("the hub's answer isn't valid: {e}"))?;
    Ok(added.name)
}

/// Removes a tracked machine (and all its paired clients) or unpairs a single client id.
///
/// # Errors
/// The target has invalid path characters, or the hub is unreachable or refused the request.
pub fn admin_remove_machine(
    hub: &str,
    token: &str,
    target: &str,
) -> Result<RemoveMachineResponse, String> {
    let target = target.trim();
    if target.is_empty()
        || !target
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
    {
        return Err(format!(
            "\"{target}\" isn't a valid machine name or client id."
        ));
    }
    let resp = client()?
        .delete(format!("{hub}/api/admin/machines/{target}"))
        .bearer_auth(token)
        .send()
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(refused(resp));
    }
    resp.json()
        .map_err(|e| format!("the hub's answer isn't valid: {e}"))
}

/// Why the hub didn't take a proposal.
#[derive(Debug)]
pub enum ProposalError {
    /// The hub refused it for good (a rule it breaks, or this login is unpaired), in words.
    Refused(String),
    /// The hub couldn't be reached or is busy; try again later.
    Later(String),
}

/// Sends one proposal (Local Mixtape). The hub keeps it aside until the owner decides.
///
/// # Errors
/// Refused for good, or to be tried again later.
pub fn send_proposal(
    hub: &str,
    token: &str,
    proposal: &mixtape_core::proposal::NewProposal,
) -> Result<mixtape_core::proposal::Status, ProposalError> {
    let resp = client()
        .map_err(ProposalError::Later)?
        .post(format!("{hub}/api/proposals"))
        .bearer_auth(token)
        .json(proposal)
        .send()
        .map_err(|e| ProposalError::Later(e.to_string()))?;
    let status = resp.status();
    if status.is_success() {
        return resp
            .json()
            .map_err(|e| ProposalError::Later(format!("the hub's answer isn't valid: {e}")));
    }
    let why = refused(resp);
    if status.is_server_error() || status == StatusCode::TOO_MANY_REQUESTS {
        Err(ProposalError::Later(why))
    } else {
        Err(ProposalError::Refused(why))
    }
}

/// This login's proposals and what became of them.
///
/// # Errors
/// The hub is unreachable or refused the token.
pub fn proposals(hub: &str, token: &str) -> Result<Vec<mixtape_core::proposal::Status>, String> {
    let resp = client()?
        .get(format!("{hub}/api/proposals"))
        .bearer_auth(token)
        .send()
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(refused(resp));
    }
    resp.json()
        .map_err(|e| format!("the hub's answer isn't valid: {e}"))
}
