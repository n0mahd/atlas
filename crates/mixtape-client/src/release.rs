//! Deciding whether a release from the hub may be applied.

use mixtape_core::release::SignedRelease;
use mixtape_verify::{ApplicableRelease, Hub};

use crate::config::State;

/// A release that passed every check.
#[derive(Clone, Debug)]
pub struct Checked {
    /// The release, with its signature checked now or when it was first applied: the
    /// only thing the apply path takes.
    pub release: ApplicableRelease,
    /// False when this is the release already applied, being applied again.
    pub newer: bool,
}

/// The hub's origin (`scheme://host[:port]`) and its passkey relying-party id (the
/// host).
///
/// # Errors
/// Unless `hub` is an `https://` or `http://` URL with a host.
pub fn origin_and_rp(hub: &str) -> Result<(String, String), String> {
    let bad = || format!("{hub:?} isn't a hub address like https://mixtape.example.ts.net");
    let (scheme, rest) = hub.split_once("://").ok_or_else(bad)?;
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "https" && scheme != "http" {
        return Err(bad());
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.is_empty() || authority.contains('@') {
        return Err(bad());
    }
    let authority = authority.to_ascii_lowercase();
    let host = if let Some(v6) = authority.strip_prefix('[') {
        v6.split(']').next().unwrap_or_default().to_owned()
    } else {
        authority.split(':').next().unwrap_or_default().to_owned()
    };
    if host.is_empty() {
        return Err(bad());
    }
    Ok((format!("{scheme}://{authority}"), host))
}

/// Checks a release against what this login trusts.
///
/// The manifest's exact bytes must carry a passkey signature by a trusted key for this
/// hub, and its number must not go below the last applied one. The release already
/// applied (same number, same bytes) passes without a signature check, so it can be
/// applied again even if it rotated away the key that signed it.
///
/// # Errors
/// Why the release is refused, in words.
pub fn check(signed: &SignedRelease, state: &State, hub: &str) -> Result<Checked, String> {
    let (origin, rp_id) = origin_and_rp(hub)?;
    let reapplied = state
        .last_applied
        .zip(state.last_digest.as_deref())
        .and_then(|(number, digest)| {
            mixtape_verify::already_applied(signed.clone(), number, digest).ok()
        });
    let same_as_applied = reapplied.is_some();
    let release = match reapplied {
        Some(release) => release,
        None => mixtape_verify::verify_release(
            signed.clone(),
            &state.owner_keys,
            &Hub {
                origin: &origin,
                rp_id: &rp_id,
            },
        )
        .map_err(|e| e.to_string())?
        .into(),
    };
    let number = release.number();

    let newer = match state.last_applied {
        Some(applied) if number < applied => {
            return Err(format!(
                "it is older than update {applied}, which is already applied (no rollbacks)"
            ));
        }
        Some(applied) if number == applied => {
            if !same_as_applied {
                return Err(format!(
                    "it reuses the number {applied} with different contents"
                ));
            }
            false
        }
        _ => true,
    };
    let last = if newer { state.last_applied } else { None };
    release
        .manifest()
        .check(hub, last)
        .map_err(|e| e.to_string())?;
    Ok(Checked { release, newer })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The update applied before, offered again with a hub address that isn't one: refused
    /// before anything else, even though its bytes match what was applied.
    #[test]
    fn a_malformed_hub_address_is_refused_at_once() {
        use mixtape_core::release::{FORMAT, Manifest, Signature};
        use sha2::{Digest as _, Sha256};
        let hub = "mixtape.example";
        let manifest = Manifest {
            format: FORMAT,
            number: 3,
            created: 0,
            hub: hub.to_owned(),
            sources: Vec::new(),
            owner_keys: Vec::new(),
            projects: Vec::new(),
        };
        let bytes = serde_json::to_vec(&manifest).unwrap();
        let digest = Sha256::digest(&bytes);
        let signed = SignedRelease {
            number: 3,
            manifest: mixtape_verify::encode(&bytes),
            signature: Signature {
                credential_id: String::new(),
                authenticator_data: String::new(),
                client_data_json: String::new(),
                signature: String::new(),
            },
        };
        let state = State {
            owner_keys: Vec::new(),
            last_applied: Some(3),
            last_digest: Some(digest.iter().fold(String::new(), |mut s, b| {
                use std::fmt::Write as _;
                let _ = write!(s, "{b:02x}");
                s
            })),
        };
        let err = check(&signed, &state, hub).unwrap_err();
        assert!(err.contains("isn't a hub address"), "{err}");
        assert!(check(&signed, &state, "https://mixtape.example").is_err());
    }

    #[test]
    fn origins() {
        assert_eq!(
            origin_and_rp("https://Mixtape.example.ts.net/").unwrap(),
            (
                "https://mixtape.example.ts.net".to_owned(),
                "mixtape.example.ts.net".to_owned()
            )
        );
        assert_eq!(
            origin_and_rp("https://h.example:8443").unwrap(),
            ("https://h.example:8443".to_owned(), "h.example".to_owned())
        );
        for bad in ["mixtape.example", "ftp://x", "https://", "https://u@h"] {
            assert!(origin_and_rp(bad).is_err(), "{bad}");
        }
    }
}
