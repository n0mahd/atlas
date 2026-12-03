//! `Secret<T>`: a value that can't be printed, serialised or copied by accident.

use zeroize::Zeroize;

/// A secret such as an MCP key. It has no `Debug`, `Display`, `Serialize` or `Clone`, so
/// it can't end up in a log line, a page, a JSON body or a second copy by accident, and
/// its memory is zeroed when it's dropped. The value is reached only through
/// [`Secret::expose`], at the one place it's handed on (an upstream request header, a
/// hub-run server's environment, a backup bundle).
///
/// It can be made and read:
///
/// ```
/// use mixtape_keystore::Secret;
/// let key = Secret::new(String::from("test-key-not-real-0001"));
/// assert_eq!(key.expose().len(), 22);
/// ```
///
/// It can't be formatted for debugging:
///
/// ```compile_fail
/// use mixtape_keystore::Secret;
/// let key = Secret::new(String::from("test-key-not-real-0001"));
/// let _ = format!("{key:?}");
/// ```
///
/// or for display:
///
/// ```compile_fail
/// use mixtape_keystore::Secret;
/// let key = Secret::new(String::from("test-key-not-real-0001"));
/// let _ = format!("{key}");
/// ```
///
/// or cloned:
///
/// ```compile_fail
/// use mixtape_keystore::Secret;
/// let key = Secret::new(String::from("test-key-not-real-0001"));
/// let _copy = key.clone();
/// ```
///
/// and it doesn't implement `serde::Serialize` (this crate doesn't depend on serde at
/// all; `crates/mixtape-keystore/tests/secret.rs` checks the trait list).
#[allow(
    missing_debug_implementations,
    reason = "a Secret must never be printed, not even redacted by a derive"
)]
pub struct Secret<T: Zeroize>(T);

impl<T: Zeroize> Secret<T> {
    /// Wraps a value. Wrap it where it is first read, so no plain copy lives on.
    pub fn new(value: T) -> Self {
        Self(value)
    }

    /// The value itself. Call this only where the secret leaves the hub's control for
    /// its purpose; every call site is listed by a test in `mixtape-gateway`.
    #[must_use]
    pub fn expose(&self) -> &T {
        &self.0
    }
}

impl<T: Zeroize> Drop for Secret<T> {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}
