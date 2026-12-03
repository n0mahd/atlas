//! Offline check that a release was approved by the owner's passkey.
//!
//! [`verify_release`] is the only way to get a [`VerifiedRelease`], and it always checks
//! the signature; the hub's store takes only that type. mixtaped's apply path takes an
//! [`ApplicableRelease`]: a `VerifiedRelease`, or the exact update mixtaped applied before
//! ([`already_applied`]). So an update whose signature was never checked reaches neither.
//!
//! The owner signs a release by doing an ordinary WebAuthn assertion
//! (`navigator.credentials.get`) whose challenge is the release digest. Every
//! machine checks that assertion here against the owner keys it received at
//! pairing, with no server state (WebAuthn Level 2 §7.2, minus the sign
//! counter: replay is handled by release numbers elsewhere).
//!
//! The crate is pure: no I/O, networking or async. Inputs are public, so
//! comparisons need not be constant-time, but malformed input never panics.

use base64::Engine as _;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use mixtape_core::release::{KeyAlg, Manifest, OwnerKey, Signature, SignedRelease};
use serde::Deserialize;
use sha2::{Digest, Sha256};

/// Base64url without padding on encode; padding is tolerated on decode.
const B64: GeneralPurpose = GeneralPurpose::new(
    &base64::alphabet::URL_SAFE,
    GeneralPurposeConfig::new()
        .with_encode_padding(false)
        .with_decode_padding_mode(DecodePaddingMode::Indifferent),
);

/// Authenticator data flag: user present.
const FLAG_UP: u8 = 0x01;
/// Authenticator data flag: user verified.
const FLAG_UV: u8 = 0x04;
/// rpIdHash (32) + flags (1) + signCount (4).
const AUTH_DATA_MIN_LEN: usize = 37;

/// What the assertion must have been made for.
#[derive(Clone, Copy, Debug)]
pub struct Expected<'a> {
    /// The relying party id, e.g. `mixtape.example.com`.
    pub rp_id: &'a str,
    /// The exact origin, e.g. `https://mixtape.example.com`.
    pub origin: &'a str,
    /// The raw challenge bytes (the release digest).
    pub challenge: &'a [u8],
}

/// Why an assertion was rejected.
#[derive(Clone, Debug, thiserror::Error, PartialEq, Eq)]
pub enum VerifyError {
    /// The origin or relying party to check against is empty.
    #[error("there is no hub address to check the assertion against")]
    NoHub,
    /// No owner key has the assertion's credential id.
    #[error("the assertion was made by a key that isn't an owner key")]
    UnknownKey,
    /// An input couldn't be decoded or parsed.
    #[error("malformed {0}")]
    Malformed(&'static str),
    /// `clientData.type` isn't `webauthn.get`.
    #[error("the client data isn't for an assertion")]
    WrongType,
    /// `clientData.challenge` isn't the expected challenge.
    #[error("the assertion was made for a different challenge")]
    WrongChallenge,
    /// `clientData.origin` isn't the expected origin, or the call was cross-origin.
    #[error("the assertion was made on a different origin")]
    WrongOrigin,
    /// The authenticator data's rpIdHash isn't SHA-256 of the expected rp id.
    #[error("the assertion was made for a different relying party")]
    WrongRp,
    /// The user-present flag isn't set.
    #[error("the user wasn't present")]
    NotPresent,
    /// The user-verified flag isn't set.
    #[error("the user wasn't verified")]
    NotVerified,
    /// The signature doesn't verify under the owner key.
    #[error("the signature doesn't verify")]
    BadSignature,
}

/// The fields of `CollectedClientData` that the check reads. Duplicate fields
/// are rejected by serde.
#[derive(Deserialize)]
struct ClientData {
    #[serde(rename = "type")]
    type_: String,
    challenge: String,
    origin: String,
    #[serde(rename = "crossOrigin", default)]
    cross_origin: Option<bool>,
}

/// A parsed public key, ready to verify with.
enum Key {
    Es256(p256::ecdsa::VerifyingKey),
    EdDsa(ed25519_dalek::VerifyingKey),
}

impl Key {
    fn parse(alg: KeyAlg, raw: &[u8]) -> Result<Self, VerifyError> {
        const BAD: VerifyError = VerifyError::Malformed("public key");
        match alg {
            KeyAlg::Es256 => {
                if raw.len() != 65 || raw[0] != 0x04 {
                    return Err(BAD);
                }
                p256::ecdsa::VerifyingKey::from_sec1_bytes(raw)
                    .map(Key::Es256)
                    .map_err(|_| BAD)
            }
            KeyAlg::EdDsa => {
                let bytes: &[u8; 32] = raw.try_into().map_err(|_| BAD)?;
                ed25519_dalek::VerifyingKey::from_bytes(bytes)
                    .map(Key::EdDsa)
                    .map_err(|_| BAD)
            }
        }
    }

    fn verify(&self, message: &[u8], signature: &[u8]) -> Result<(), VerifyError> {
        match self {
            Key::Es256(key) => {
                use p256::ecdsa::signature::Verifier as _;
                let sig = p256::ecdsa::Signature::from_der(signature)
                    .map_err(|_| VerifyError::Malformed("signature"))?;
                key.verify(message, &sig)
                    .map_err(|_| VerifyError::BadSignature)
            }
            Key::EdDsa(key) => {
                let bytes: &[u8; 64] = signature
                    .try_into()
                    .map_err(|_| VerifyError::Malformed("signature"))?;
                let sig = ed25519_dalek::Signature::from_bytes(bytes);
                key.verify_strict(message, &sig)
                    .map_err(|_| VerifyError::BadSignature)
            }
        }
    }
}

/// Builds an owner key from a raw credential id and raw public key bytes (65-byte
/// uncompressed SEC1 for ES256, 32 bytes for Ed25519), checking that the key is a valid
/// point.
///
/// # Errors
/// [`VerifyError::Malformed`] if the key isn't valid for `alg`.
pub fn owner_key(
    credential_id: &[u8],
    alg: KeyAlg,
    public_key: &[u8],
    name: &str,
) -> Result<OwnerKey, VerifyError> {
    Key::parse(alg, public_key)?;
    Ok(OwnerKey {
        credential_id: encode(credential_id),
        alg: alg.name().to_owned(),
        public_key: encode(public_key),
        name: name.to_owned(),
    })
}

/// Base64url-encodes bytes without padding, as [`OwnerKey`], [`Signature`] and
/// `clientData.challenge` expect.
#[must_use]
pub fn encode(bytes: &[u8]) -> String {
    B64.encode(bytes)
}

/// Decodes base64url, with or without padding.
///
/// # Errors
/// [`VerifyError::Malformed`] naming `what` if `s` isn't base64url.
fn decode(s: &str, what: &'static str) -> Result<Vec<u8>, VerifyError> {
    B64.decode(s).map_err(|_| VerifyError::Malformed(what))
}

/// Checks that `assertion` was made by one of the owner `keys`, with the user
/// present and verified, for `expected`'s relying party, origin and challenge. Keys of
/// an algorithm this build doesn't know are ignored.
///
/// The signature is checked before the contents, so a forged assertion is
/// reported as [`VerifyError::BadSignature`] whatever it claims.
///
/// # Errors
/// The first check that fails, as a [`VerifyError`].
pub fn verify(
    assertion: &Signature,
    keys: &[OwnerKey],
    expected: &Expected,
) -> Result<(), VerifyError> {
    if expected.origin.is_empty() || expected.rp_id.is_empty() {
        return Err(VerifyError::NoHub);
    }
    let credential_id = decode(&assertion.credential_id, "credential id")?;
    let (alg, owner) = keys
        .iter()
        .filter_map(|k| Some((k.key_alg()?, k)))
        .find(|(_, k)| {
            decode(&k.credential_id, "credential id").is_ok_and(|id| id == credential_id)
        })
        .ok_or(VerifyError::UnknownKey)?;
    let key = Key::parse(alg, &decode(&owner.public_key, "public key")?)?;

    let auth_data = decode(&assertion.authenticator_data, "authenticator data")?;
    let client_data_json = decode(&assertion.client_data_json, "client data")?;
    let signature = decode(&assertion.signature, "signature")?;
    if auth_data.len() < AUTH_DATA_MIN_LEN {
        return Err(VerifyError::Malformed("authenticator data"));
    }

    let mut message = Vec::with_capacity(auth_data.len() + 32);
    message.extend_from_slice(&auth_data);
    message.extend_from_slice(&Sha256::digest(&client_data_json));
    key.verify(&message, &signature)?;

    let client: ClientData = serde_json::from_slice(&client_data_json)
        .map_err(|_| VerifyError::Malformed("client data"))?;
    if client.type_ != "webauthn.get" {
        return Err(VerifyError::WrongType);
    }
    if client.challenge != encode(expected.challenge) {
        return Err(VerifyError::WrongChallenge);
    }
    if client.origin != expected.origin || client.cross_origin == Some(true) {
        return Err(VerifyError::WrongOrigin);
    }

    if auth_data[..32] != Sha256::digest(expected.rp_id.as_bytes())[..] {
        return Err(VerifyError::WrongRp);
    }
    let flags = auth_data[32];
    if flags & FLAG_UP == 0 {
        return Err(VerifyError::NotPresent);
    }
    if flags & FLAG_UV == 0 {
        return Err(VerifyError::NotVerified);
    }
    Ok(())
}

/// Converts a `COSE_Key` (CBOR, as stored by webauthn libraries) into an
/// [`OwnerKey`], for ES256 (kty 2, crv 1) and Ed25519 `EdDSA` (kty 1, crv 6). Rejects
/// anything else, including duplicate map keys and trailing bytes.
///
/// `credential_id` is base64url; it's stored without padding. `name` is the owner's name
/// for the key.
///
/// # Errors
/// [`VerifyError::Malformed`] if the id or key can't be decoded, or the key
/// isn't a valid ES256 or Ed25519 key.
pub fn owner_key_from_cose(
    credential_id: &str,
    cose: &[u8],
    name: &str,
) -> Result<OwnerKey, VerifyError> {
    use ciborium::Value;
    const BAD: VerifyError = VerifyError::Malformed("COSE key");

    let id = decode(credential_id, "credential id")?;
    let mut reader = cose;
    let value: Value = ciborium::from_reader(&mut reader).map_err(|_| BAD)?;
    if !reader.is_empty() {
        return Err(BAD);
    }
    let Value::Map(entries) = value else {
        return Err(BAD);
    };

    let mut fields: Vec<(i128, Value)> = Vec::with_capacity(entries.len());
    for (label, v) in entries {
        let Value::Integer(label) = label else {
            continue; // Text labels aren't used by the fields read here.
        };
        let label = i128::from(label);
        if fields.iter().any(|(l, _)| *l == label) {
            return Err(BAD);
        }
        fields.push((label, v));
    }
    let int = |label: i128| -> Option<i128> {
        match fields.iter().find(|(l, _)| *l == label)? {
            (_, Value::Integer(i)) => Some(i128::from(*i)),
            _ => None,
        }
    };
    let bytes = |label: i128| -> Option<&[u8]> {
        match fields.iter().find(|(l, _)| *l == label)? {
            (_, Value::Bytes(b)) => Some(b.as_slice()),
            _ => None,
        }
    };

    // COSE labels: 1 kty, 3 alg, -1 crv, -2 x, -3 y.
    let (alg, raw) = match (int(1), int(3), int(-1)) {
        (Some(2), Some(-7), Some(1)) => {
            let (x, y) = (bytes(-2).ok_or(BAD)?, bytes(-3).ok_or(BAD)?);
            if x.len() != 32 || y.len() != 32 {
                return Err(BAD);
            }
            let mut raw = Vec::with_capacity(65);
            raw.push(0x04);
            raw.extend_from_slice(x);
            raw.extend_from_slice(y);
            (KeyAlg::Es256, raw)
        }
        (Some(1), Some(-8), Some(6)) => (KeyAlg::EdDsa, bytes(-2).ok_or(BAD)?.to_vec()),
        _ => return Err(BAD),
    };
    owner_key(&id, alg, &raw, name)
}

/// The hub a signature must have been made for: its exact origin and its relying-party id.
#[derive(Clone, Copy, Debug)]
pub struct Hub<'a> {
    /// The exact origin, e.g. `https://mixtape.example.com`.
    pub origin: &'a str,
    /// The relying party id, e.g. `mixtape.example.com`.
    pub rp_id: &'a str,
}

/// An update whose passkey signature was checked, in the call that made it, against the
/// owner keys its caller passed, with its manifest read from exactly the bytes that were
/// signed.
///
/// Only [`verify_release`] makes one, and it always checks the signature: the fields are
/// private and there is no other constructor. The hub stores only these.
///
/// ```compile_fail
/// # use mixtape_core::release::{Manifest, SignedRelease};
/// fn forge(signed: SignedRelease, manifest: Manifest) -> mixtape_verify::VerifiedRelease {
///     mixtape_verify::VerifiedRelease { signed, manifest, digest: [0; 32] }
/// }
/// ```
#[derive(Clone, Debug)]
pub struct VerifiedRelease {
    signed: SignedRelease,
    manifest: Manifest,
    digest: [u8; 32],
}

impl VerifiedRelease {
    /// The release as stored and shipped: the signed bytes and their signature.
    #[must_use]
    pub fn signed(&self) -> &SignedRelease {
        &self.signed
    }

    /// The manifest, parsed from the signed bytes.
    #[must_use]
    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    #[must_use]
    pub fn number(&self) -> u64 {
        self.manifest.number
    }

    /// SHA-256 of the manifest bytes: the challenge the passkey signed.
    #[must_use]
    pub fn digest(&self) -> [u8; 32] {
        self.digest
    }

    /// [`Self::digest`] as lowercase hex.
    #[must_use]
    pub fn digest_hex(&self) -> String {
        hex(&self.digest)
    }
}

/// An update mixtaped may apply: one whose signature was checked now ([`VerifiedRelease`],
/// via `From`), or the very update mixtaped applied before ([`already_applied`]), whose
/// signature was checked then. mixtaped's apply path takes this; the hub's store doesn't.
///
/// ```compile_fail
/// # use mixtape_core::release::{Manifest, SignedRelease};
/// fn forge(signed: SignedRelease, manifest: Manifest) -> mixtape_verify::ApplicableRelease {
///     mixtape_verify::ApplicableRelease { signed, manifest, digest: [0; 32] }
/// }
/// ```
#[derive(Clone, Debug)]
pub struct ApplicableRelease {
    signed: SignedRelease,
    manifest: Manifest,
    digest: [u8; 32],
}

impl From<VerifiedRelease> for ApplicableRelease {
    fn from(v: VerifiedRelease) -> Self {
        Self {
            signed: v.signed,
            manifest: v.manifest,
            digest: v.digest,
        }
    }
}

impl ApplicableRelease {
    /// The manifest, parsed from the signed bytes.
    #[must_use]
    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    #[must_use]
    pub fn number(&self) -> u64 {
        self.manifest.number
    }

    /// SHA-256 of the manifest bytes, lowercase hex.
    #[must_use]
    pub fn digest_hex(&self) -> String {
        hex(&self.digest)
    }

    /// The release as stored and shipped.
    #[must_use]
    pub fn signed(&self) -> &SignedRelease {
        &self.signed
    }

    /// The manifest, for a caller that no longer needs the rest.
    #[must_use]
    pub fn into_manifest(self) -> Manifest {
        self.manifest
    }
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

/// Why an update was refused.
#[derive(Clone, Debug, thiserror::Error, PartialEq, Eq)]
pub enum ReleaseRefused {
    #[error("its manifest isn't base64url")]
    Encoding,
    #[error("its signature was refused: {0}")]
    Signature(VerifyError),
    #[error("its manifest isn't valid: {0}")]
    Manifest(String),
    #[error("it is labelled {label} but its manifest says {manifest}")]
    Label { label: u64, manifest: u64 },
    /// For [`already_applied`]: these aren't the bytes applied before.
    #[error("it isn't the update applied before")]
    NotApplied,
}

/// Decodes the manifest bytes; the digest is SHA-256 of them.
fn manifest_bytes(signed: &SignedRelease) -> Result<(Vec<u8>, [u8; 32]), ReleaseRefused> {
    let bytes = B64
        .decode(&signed.manifest)
        .map_err(|_| ReleaseRefused::Encoding)?;
    let digest: [u8; 32] = Sha256::digest(&bytes).into();
    Ok((bytes, digest))
}

/// Parses checked bytes and compares the label with the manifest's number.
fn parse(signed: &SignedRelease, bytes: &[u8]) -> Result<Manifest, ReleaseRefused> {
    let manifest: Manifest =
        serde_json::from_slice(bytes).map_err(|e| ReleaseRefused::Manifest(e.to_string()))?;
    if manifest.number != signed.number {
        return Err(ReleaseRefused::Label {
            label: signed.number,
            manifest: manifest.number,
        });
    }
    Ok(manifest)
}

/// Checks a signed update: the passkey signature over SHA-256 of its exact manifest
/// bytes was made by one of `keys` for `hub`. Only then are the bytes parsed and the label
/// compared with the manifest's number, so nothing unsigned is ever read as a manifest.
///
/// Nothing about the update's rules (numbers only going up, the hub named in the
/// manifest) is checked here; see `mixtape_core::release::Manifest::check`.
///
/// # Errors
/// The first check that fails.
pub fn verify_release(
    signed: SignedRelease,
    keys: &[OwnerKey],
    hub: &Hub,
) -> Result<VerifiedRelease, ReleaseRefused> {
    let (bytes, digest) = manifest_bytes(&signed)?;
    let expected = Expected {
        rp_id: hub.rp_id,
        origin: hub.origin,
        challenge: &digest,
    };
    verify(&signed.signature, keys, &expected).map_err(ReleaseRefused::Signature)?;
    let manifest = parse(&signed, &bytes)?;
    Ok(VerifiedRelease {
        signed,
        manifest,
        digest,
    })
}

/// The update mixtaped applied before, recognised by its number and the SHA-256 of its
/// manifest bytes (lowercase hex) as mixtaped stored them after checking its signature.
/// Its signature isn't checked again, because the key that signed it may since have been
/// rotated away. The result can be applied, but it isn't a [`VerifiedRelease`].
///
/// # Errors
/// [`ReleaseRefused::NotApplied`] unless the bytes are exactly the ones applied before.
pub fn already_applied(
    signed: SignedRelease,
    number: u64,
    digest_hex: &str,
) -> Result<ApplicableRelease, ReleaseRefused> {
    let (bytes, digest) = manifest_bytes(&signed)?;
    if signed.number != number || hex(&digest) != digest_hex {
        return Err(ReleaseRefused::NotApplied);
    }
    let manifest = parse(&signed, &bytes)?;
    Ok(ApplicableRelease {
        signed,
        manifest,
        digest,
    })
}
