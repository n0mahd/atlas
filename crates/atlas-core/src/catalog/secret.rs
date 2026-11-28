//! Telling a key or token apart from an ordinary value, so none ever goes in git.
//!
//! Atlas holds no keys until the keystore arrives with the gateway. Every MCP value Atlas
//! reads or writes (`mcp.toml` on the hub and on each machine, the page that edits it, and
//! servers found in an agent's own config) passes through here, and a value that looks
//! secret is refused or hidden. Callers never echo the value: they name the field (an env
//! name, "an argument") and use [`REFUSAL`].
//!
//! It errs on the side of "secret": a false alarm costs the owner a rename, a miss puts a
//! key in git.

/// What the owner reads when a value is refused.
pub const REFUSAL: &str =
    "This looks like a key or token. Atlas doesn't hold keys yet, so it can't go in mcp.toml.";

/// Prefixes of well-known key and token formats.
const PREFIXES: [&str; 18] = [
    "sk-",
    "sk_live_",
    "sk_test_",
    "rk_live_",
    "pk_live_",
    "ghp_",
    "gho_",
    "ghu_",
    "ghs_",
    "ghr_",
    "github_pat_",
    "glpat-",
    "xox",
    "AKIA",
    "ASIA",
    "AIza",
    "key-",
    "ya29.",
];

/// Words in a name (env variable, header, flag) that say its value is a credential.
const NAME_HINTS: [&str; 10] = [
    "KEY",
    "TOKEN",
    "SECRET",
    "PASSWORD",
    "PASSWD",
    "PASS",
    "AUTH",
    "CREDENTIAL",
    "COOKIE",
    "SESSION",
];

/// Whether a name (env variable, header, command-line flag) says its value is a key.
/// `API_KEY`, `x-api-key`, `--auth-token`, `Authorization` all do.
#[must_use]
pub fn secret_name(name: &str) -> bool {
    let upper = name.trim_start_matches('-').to_ascii_uppercase();
    NAME_HINTS.iter().any(|h| upper.contains(h))
}

/// A value that is plainly a path, not a credential (`~/.config/x/key.pem` is where a key
/// lives, not the key).
fn is_path(value: &str) -> bool {
    value.starts_with('/') || value.starts_with("~/") || value.starts_with("$HOME/")
}

/// Long and random-looking: letters and digits mixed, no spaces, slashes or dots.
fn high_entropy(value: &str) -> bool {
    let len = value.chars().count();
    if len < 20 || value.contains(['/', '.', ' ', ':']) {
        return false;
    }
    if !value
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "-_+=".contains(c))
    {
        return false;
    }
    let digit = value.chars().any(|c| c.is_ascii_digit());
    let lower = value.chars().any(|c| c.is_ascii_lowercase());
    let upper = value.chars().any(|c| c.is_ascii_uppercase());
    digit && (lower || upper) && ((lower && upper) || len >= 32)
}

/// `scheme://user:password@host`: a password in a URL.
fn url_userinfo(value: &str) -> bool {
    let Some((_, rest)) = value.split_once("://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    authority
        .split_once('@')
        .is_some_and(|(user, _)| !user.is_empty())
}

/// Whether a value on its own looks like a key or token: a known prefix, a `Bearer` or
/// `Basic` credential, a password in a URL, an Atlas `{secret:...}` reference, or a long
/// random-looking string. Also checks each `=`-separated part, so `--token=ghp_…` counts.
#[must_use]
pub fn looks_secret(value: &str) -> bool {
    let v = value.trim();
    if v.is_empty() {
        return false;
    }
    if v.contains("{secret:") || url_userinfo(v) {
        return true;
    }
    let lower = v.to_ascii_lowercase();
    if lower.contains("bearer ") || lower.starts_with("basic ") || lower.starts_with("token ") {
        return true;
    }
    let part_secret = |p: &str| {
        PREFIXES
            .iter()
            .any(|x| p.starts_with(x) && p.len() > x.len() + 6)
            || high_entropy(p)
    };
    part_secret(v) || v.split('=').skip(1).any(part_secret)
}

/// Whether an env entry holds a key: a secret-looking value, or a credential name with a
/// value that isn't a path.
#[must_use]
pub fn secret_env(name: &str, value: &str) -> bool {
    looks_secret(value) || (secret_name(name) && !value.trim().is_empty() && !is_path(value))
}

/// Whether a command line holds a key: any argument that looks secret, the value after a
/// credential flag (`--api-key VALUE`), or a credential flag's `=value`.
#[must_use]
pub fn secret_in_args(args: &[String]) -> bool {
    let mut after_flag = false;
    for a in args {
        if looks_secret(a) {
            return true;
        }
        if after_flag && !a.starts_with('-') && !is_path(a) {
            return true;
        }
        after_flag = false;
        if let Some(flag) = a.strip_prefix('-') {
            match flag.split_once('=') {
                Some((name, value)) => {
                    if secret_name(name) && !value.is_empty() && !is_path(value) {
                        return true;
                    }
                }
                None => after_flag = secret_name(flag),
            }
        }
    }
    false
}

/// What is shown in place of a hidden value.
pub const HIDDEN: &str = "••••";

/// The arguments with every secret one replaced by [`HIDDEN`]: secret-looking values, the
/// value after a credential flag, and a credential flag's `=value`.
#[must_use]
pub fn mask_args(args: &[String]) -> Vec<String> {
    let mut out = Vec::with_capacity(args.len());
    let mut after_flag = false;
    for a in args {
        let hide = looks_secret(a) || (after_flag && !a.starts_with('-') && !is_path(a));
        after_flag = false;
        if hide {
            out.push(HIDDEN.to_owned());
            continue;
        }
        match a.strip_prefix('-').map(|f| f.split_once('=')) {
            Some(Some((name, value))) if secret_name(name) && !is_path(value) => {
                out.push(format!("-{name}={HIDDEN}"));
            }
            Some(None) => {
                after_flag = secret_name(a.trim_start_matches('-'));
                out.push(a.clone());
            }
            _ => out.push(a.clone()),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    // Test values are made up and shaped like the real formats; none is a real credential.
    #[test]
    fn known_shapes_are_secret() {
        for v in [
            "sk-test0000000000000000",
            "ghp_000000000000000000000000000000000000",
            "github_pat_00000000000000000000",
            "xoxb-0000000000-000000000000",
            "AKIA0000000000000000",
            "key-00000000000000000000",
            "Bearer abc",
            "https://me:hunter2@example.invalid/x",
            "{secret:github}",
            "Zx8Qw3Lp0Rt7Yv2Nm5Kb9Hc4",
            "a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6",
            "--token=ghp_000000000000000000000000000000000000",
        ] {
            assert!(looks_secret(v), "{v}");
        }
    }

    #[test]
    fn ordinary_values_are_not() {
        for v in [
            "0",
            "mcp",
            "@playwright/mcp",
            "--cdp-endpoint",
            "http://127.0.0.1:9222",
            "~/.local/bin/cua-driver",
            "/home/u/.config/x",
            "https://example.invalid/mcp",
            "skills",
            "keyboard",
            "CUA_TELEMETRY_ENABLED",
            "development",
            "sk-",
        ] {
            assert!(!looks_secret(v), "{v}");
        }
    }

    #[test]
    fn masked_args_keep_the_shape() {
        assert_eq!(
            mask_args(&args(&[
                "mcp",
                "--api-key",
                "abc",
                "--token=xyz",
                "--port",
                "80"
            ])),
            ["mcp", "--api-key", HIDDEN, "--token=••••", "--port", "80"]
        );
    }

    #[test]
    fn env_by_name_and_value() {
        assert!(secret_env("GITHUB_TOKEN", "abc"));
        assert!(secret_env("OPENAI_API_KEY", "x"));
        assert!(secret_env(
            "PLAIN",
            "ghp_000000000000000000000000000000000000"
        ));
        assert!(!secret_env("API_KEY_FILE", "~/.config/key.pem"));
        assert!(!secret_env("TOKEN_LIMIT", ""));
        assert!(!secret_env("CUA_TELEMETRY_ENABLED", "0"));
    }

    #[test]
    fn flags_and_their_values() {
        assert!(secret_in_args(&args(&["--api-key", "abc123"])));
        assert!(secret_in_args(&args(&["--token=abc123"])));
        assert!(secret_in_args(&args(&["-H", "Authorization: Bearer abc"])));
        assert!(!secret_in_args(&args(&["--api-key-file", "~/k.pem"])));
        assert!(!secret_in_args(&args(&[
            "mcp",
            "--cdp-endpoint",
            "http://127.0.0.1:9222"
        ])));
        assert!(!secret_in_args(&args(&["--auth", "--verbose"])));
    }
}
