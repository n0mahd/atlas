//! Deciding whether a release from the hub may be applied.

use atlas_core::release::SignedRelease;
use atlas_verify::{Applied, Hub, ReleaseRefused, VerifiedRelease};

use crate::config::State;

/// A release that passed every check.
#[derive(Clone, Debug)]
pub struct Checked {
    /// The release, with its signature checked: the only thing the apply path takes.
    pub release: VerifiedRelease,
    /// False when this is the release already applied, being applied again.
    pub newer: bool,
}

/// The hub's origin (`scheme://host[:port]`) and its passkey relying-party id (the
/// host).
///
/// # Errors
/// Unless `hub` is an `https://` or `http://` URL with a host.
pub fn origin_and_rp(hub: &str) -> Result<(String, String), String> {
    let bad = || format!("{hub:?} isn't a hub address like https://atlas.example.ts.net");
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
    // A hub address that isn't one only matters once a signature has to be checked
    // against it; nothing can verify for an empty origin.
    let (origin, rp_id, bad_hub) = match origin_and_rp(hub) {
        Ok((origin, rp_id)) => (origin, rp_id, None),
        Err(e) => (String::new(), String::new(), Some(e)),
    };
    let applied = state
        .last_applied
        .zip(state.last_digest.as_deref())
        .map(|(number, digest)| Applied { number, digest });
    let release = atlas_verify::verify_release(
        signed.clone(),
        &state.owner_keys,
        &Hub {
            origin: &origin,
            rp_id: &rp_id,
        },
        applied,
    )
    .map_err(|e| match (e, bad_hub) {
        (ReleaseRefused::Signature(_), Some(bad)) => bad,
        (e, _) => e.to_string(),
    })?;
    let number = release.number();
    let same_as_applied = state.last_applied == Some(number)
        && state.last_digest.as_deref() == Some(release.digest_hex().as_str());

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

    #[test]
    fn origins() {
        assert_eq!(
            origin_and_rp("https://Atlas.example.ts.net/").unwrap(),
            (
                "https://atlas.example.ts.net".to_owned(),
                "atlas.example.ts.net".to_owned()
            )
        );
        assert_eq!(
            origin_and_rp("https://h.example:8443").unwrap(),
            ("https://h.example:8443".to_owned(), "h.example".to_owned())
        );
        for bad in ["atlas.example", "ftp://x", "https://", "https://u@h"] {
            assert!(origin_and_rp(bad).is_err(), "{bad}");
        }
    }
}
