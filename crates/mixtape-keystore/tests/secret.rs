//! `Secret<T>` implements none of the traits that would let it be printed or copied.
//!
//! The compile-fail doc tests on `Secret` show the forbidden uses failing; this checks the
//! same thing as a value, so a future derive is caught by an ordinary test run too. It
//! uses the inherent-before-trait lookup rule: `Probe::<T>::IMPLS` resolves to the
//! inherent `true` only when `T` has the trait, and falls back to the blanket `false`.

use std::marker::PhantomData;

use mixtape_keystore::Secret;

macro_rules! implements {
    ($ty:ty: $tr:path) => {{
        #[allow(dead_code)]
        trait Fallback {
            const IMPLS: bool = false;
        }
        struct Probe<T: ?Sized>(PhantomData<T>);
        impl<T: ?Sized> Fallback for Probe<T> {}
        #[allow(dead_code)]
        impl<T: ?Sized + $tr> Probe<T> {
            const IMPLS: bool = true;
        }
        <Probe<$ty>>::IMPLS
    }};
}

#[test]
fn a_secret_cannot_be_printed_or_copied() {
    // The probe itself works: String has all of these.
    assert!(implements!(String: std::fmt::Debug));
    assert!(implements!(String: Clone));

    assert!(!implements!(Secret<String>: std::fmt::Debug));
    assert!(!implements!(Secret<String>: std::fmt::Display));
    assert!(!implements!(Secret<String>: Clone));
    assert!(!implements!(Secret<String>: Copy));
    assert!(!implements!(Secret<String>: Default));
    assert!(!implements!(Secret<String>: PartialEq));
}

#[test]
fn the_keystore_crate_has_no_serde() {
    // Without serde, Secret can't implement Serialize at all.
    let manifest =
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml")).unwrap();
    assert!(!manifest.contains("serde"));
}
