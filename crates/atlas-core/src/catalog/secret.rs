//! Telling a key or token apart from an ordinary value, so none ever goes in git.
//!
//! Atlas holds no keys until the keystore arrives with the gateway. Every MCP value Atlas
//! reads or writes (`mcp.toml` on the hub and on each machine, the page that edits it, and
//! servers found in an agent's own config) passes through here, and a value that looks
//! secret is refused or hidden. Callers never echo the value: they name the field (an env
//! name, "an argument") and use [`REFUSAL`].
//!
//! A value is split into tokens on URL and header punctuation and each token is judged on
//! its own; `Name: value` pairs, URL query parameters and `--flag=value` are judged by the
//! name too. It errs on the side of "secret": a false alarm costs the owner a rename, a
//! miss puts a key in git.

/// What the owner reads when a value is refused.
pub const REFUSAL: &str =
    "This looks like a key or token. Atlas doesn't hold keys yet, so it can't go in mcp.toml.";

/// What is shown in place of a hidden value.
pub const HIDDEN: &str = "••••";

/// Prefixes of well-known key and token formats.
const PREFIXES: [&str; 20] = [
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
    "npm_",
    "hf_",
];

/// Words in a name (env variable, header, flag, URL parameter) that say its value is a
/// credential. Matched anywhere in the name, ignoring case.
const NAME_HINTS: [&str; 17] = [
    "KEY",
    "TOKEN",
    "SECRET",
    "PASSWORD",
    "PASSWD",
    "PASS",
    "PW",
    "AUTH",
    "CRED",
    "BEARER",
    "SESSION",
    "COOKIE",
    "SIGNATURE",
    "SIG",
    "WEBHOOK",
    "HEADERS",
    "PRIVATE",
];

/// Short flags whose next argument is usually a key or password (`-k`, `-p`).
const SHORT_FLAGS: [&str; 2] = ["-k", "-p"];

/// Characters a value is split on before each part is judged.
const SPLIT: [char; 9] = ['/', '?', '&', '=', ':', ',', ';', ' ', '#'];

/// Whether a name (env variable, header, command-line flag, URL parameter) says its value
/// is a key. `API_KEY`, `x-api-key`, `--auth-token`, `Authorization`, `DB_PW` all do.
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

fn classes(value: &str) -> (bool, bool, bool) {
    (
        value.chars().any(|c| c.is_ascii_digit()),
        value.chars().any(|c| c.is_ascii_lowercase()),
        value.chars().any(|c| c.is_ascii_uppercase()),
    )
}

/// Long and random-looking: letters and digits mixed, nothing but key characters.
fn high_entropy(token: &str) -> bool {
    let len = token.chars().count();
    if len < 20
        || !token
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_+=.".contains(c))
    {
        return false;
    }
    let (digit, lower, upper) = classes(token);
    digit && (lower || upper) && ((lower && upper) || len >= 32)
}

/// Hexadecimal of 20 characters or more (a hash-shaped key).
fn long_hex(token: &str) -> bool {
    token.len() >= 20
        && token.chars().all(|c| c.is_ascii_hexdigit())
        && token.chars().any(|c| c.is_ascii_digit())
}

/// A JSON web token: three base64url parts, the first a JSON header.
fn jwt(token: &str) -> bool {
    let parts: Vec<&str> = token.split('.').collect();
    parts.len() == 3
        && token.starts_with("eyJ")
        && parts.iter().all(|p| {
            p.len() >= 4
                && p.chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        })
}

/// Base64 of 24 characters or more, `/` and `+` included, that isn't a path.
fn base64_blob(value: &str) -> bool {
    if value.len() < 24 || is_path(value) || value.starts_with('.') {
        return false;
    }
    if !value
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "+/=_-".contains(c))
    {
        return false;
    }
    let (digit, lower, upper) = classes(value);
    digit && lower && upper
}

fn known_prefix(token: &str) -> bool {
    PREFIXES
        .iter()
        .any(|x| token.starts_with(x) && token.len() > x.len() + 6)
}

/// One token on its own.
fn token_secret(token: &str) -> bool {
    let t = token.trim_matches(|c: char| "\"'`()[]{}<>".contains(c));
    !t.is_empty() && (known_prefix(t) || jwt(t) || long_hex(t) || high_entropy(t))
}

/// `scheme://user:password@host`: credentials in a URL.
fn url_userinfo(value: &str) -> bool {
    let Some((_, rest)) = value.split_once("://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    authority
        .split_once('@')
        .is_some_and(|(user, _)| !user.is_empty())
}

/// A URL query parameter or `name=value` pair whose name says it is a credential.
fn named_pairs(value: &str) -> bool {
    value
        .split(['?', '&', ';', ' ', ','])
        .filter_map(|p| p.split_once('='))
        .any(|(k, v)| {
            let k = k.rsplit(['/', ':']).next().unwrap_or(k);
            secret_name(k) && !v.trim().is_empty()
        })
}

/// `Name: value` (a header), judged by the name.
fn header(value: &str) -> bool {
    value.split_once(':').is_some_and(|(name, v)| {
        let name = name.trim();
        !name.is_empty()
            && !name.contains(['/', ' '])
            && !v.starts_with("//")
            && secret_name(name)
            && !v.trim().is_empty()
    })
}

/// Whether a value on its own looks like a key or token: a known prefix, a JWT, long hex,
/// base64 or random-looking text in any part of it; a `Bearer` or `Basic` credential;
/// credentials in a URL; a webhook URL; an Atlas `{secret:...}` reference; or a header,
/// query parameter or `name=value` whose name says it is a credential.
#[must_use]
pub fn looks_secret(value: &str) -> bool {
    let v = value.trim();
    if v.is_empty() {
        return false;
    }
    let lower = v.to_ascii_lowercase();
    if v.contains("{secret:")
        || url_userinfo(v)
        || lower.contains("bearer ")
        || lower.contains("basic ")
        || lower.starts_with("token ")
        || lower.contains("webhook")
        || lower.contains("://hooks.")
        || header(v)
        || named_pairs(v)
        || base64_blob(v)
    {
        return true;
    }
    if is_path(v) {
        // Folder names are often long and numbered: in a path only key shapes count.
        return v.split(SPLIT).any(|t| known_prefix(t) || jwt(t));
    }
    v.split(SPLIT).any(token_secret)
}

/// Whether an env variable's name is itself key-like: a secret-looking value, or long
/// mixed-case text without `_` (names are `UPPER_SNAKE` by habit; a pasted key isn't).
#[must_use]
pub fn key_like_name(name: &str) -> bool {
    let (_, lower, upper) = classes(name);
    looks_secret(name) || (name.len() >= 16 && lower && upper && !name.contains('_'))
}

/// Whether an env entry holds a key: a name that is itself key-like, a secret-looking
/// value, or a credential name with a literal value that isn't a path.
#[must_use]
pub fn secret_env(name: &str, value: &str) -> bool {
    key_like_name(name)
        || looks_secret(value)
        || (secret_name(name) && !value.trim().is_empty() && !is_path(value))
}

/// Whether `a` is a flag whose next argument is its value and a credential.
fn credential_flag(a: &str) -> bool {
    SHORT_FLAGS.contains(&a) || (a.starts_with('-') && !a.contains('=') && secret_name(a))
}

/// Whether the value following a credential flag is one to hide: anything but another flag,
/// a path or a plain number (`-p 9222`).
fn hides_after_flag(a: &str) -> bool {
    !a.starts_with('-') && !is_path(a) && !a.chars().all(|c| c.is_ascii_digit())
}

/// Whether a command line holds a key: any argument that looks secret, the value after a
/// credential flag (`--api-key VALUE`, `-k VALUE`), or a credential flag's `=value`.
#[must_use]
pub fn secret_in_args(args: &[String]) -> bool {
    let mut after_flag = false;
    for a in args {
        if looks_secret(a) || (after_flag && hides_after_flag(a)) {
            return true;
        }
        if let Some((name, value)) = a.strip_prefix('-').and_then(|f| f.split_once('='))
            && secret_name(name)
            && !is_path(value)
            && !value.is_empty()
        {
            return true;
        }
        after_flag = credential_flag(a);
    }
    false
}

/// The arguments with every secret one replaced by [`HIDDEN`]: secret-looking values, the
/// value after a credential flag, and a credential flag's `=value` (even an empty one).
#[must_use]
pub fn mask_args(args: &[String]) -> Vec<String> {
    let mut out = Vec::with_capacity(args.len());
    let mut after_flag = false;
    for a in args {
        if after_flag && hides_after_flag(a) {
            after_flag = false;
            out.push(HIDDEN.to_owned());
            continue;
        }
        match a.strip_prefix('-').and_then(|f| f.split_once('=')) {
            Some((name, value)) if secret_name(name) && !is_path(value) => {
                out.push(format!("-{name}={HIDDEN}"));
            }
            _ if looks_secret(a) => out.push(HIDDEN.to_owned()),
            _ => out.push(a.clone()),
        }
        after_flag = credential_flag(a);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    // Every value here is made up and only shaped like the real formats.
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
            // Headers, judged by the name.
            "x-api-key: sk-ant-api00-000000000000",
            "X-API-Key: 0a1b2c3d4e5f0a1b2c3d4e",
            "Authorization: Basic QWxhZGRpbjpvcGVuIHNlc2FtZQ==",
            // Keys in URLs.
            "https://mcp.example.invalid/mcp/sk-ak-00000000000000/sse",
            "https://example.invalid/mcp?api_key=00000000-0000-4000-8000-000000000000&profile=x",
            "https://example.invalid/?password=hunter2",
            "https://hooks.example.invalid/services/T000/B000/XXXX",
            "https://example.invalid/api/webhooks/123/abc",
            // Other shapes.
            "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxIn0.c2lnbmF0dXJlMDA",
            "QWxhZGRpbjpvcGVu/IHNlc2Ft+ZQ00==",
            "0a1b2c3d4e5f0a1b2c3d4e",
            "token:ghp_000000000000000000000000000000000000",
            "/home/u/keys/sk-test0000000000000000.txt",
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
            "--port",
            "9222",
            "http://127.0.0.1:9222",
            "~/.local/bin/cua-driver",
            "/home/u/.config/x",
            "https://example.invalid/mcp",
            "https://example.invalid/mcp?profile=work&verbose=1",
            "skills",
            "CUA_TELEMETRY_ENABLED",
            "development",
            "sk-",
            "Desktop automation",
            "Playwright over CDP: the machine's own browser",
            "node_modules/.bin/server.js",
            "/home/u/worlds/desktop-w0-2942060-1795924099423/bin/docs-mcp",
            "~/cache/0a1b2c3d4e5f0a1b2c3d4e5f0a1b2c3d4e5f0a1b/x",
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
                "--token=",
                "--port",
                "80",
                "-k",
                "abc"
            ])),
            [
                "mcp",
                "--api-key",
                HIDDEN,
                "--token=••••",
                "--token=••••",
                "--port",
                "80",
                "-k",
                HIDDEN
            ]
        );
    }

    #[test]
    fn env_by_name_and_value() {
        assert!(secret_env("GITHUB_TOKEN", "abc"));
        assert!(secret_env("OPENAI_API_KEY", "x"));
        assert!(secret_env("DB_PW", "hunter2"));
        assert!(secret_env("MY_CREDS", "hunter2"));
        assert!(secret_env("HEADERS", "x"));
        assert!(secret_env(
            "PLAIN",
            "ghp_000000000000000000000000000000000000"
        ));
        assert!(
            secret_env("QWxhZGRpbjpvcGVuIHNlc2FtZQ", ""),
            "a key pasted as a name"
        );
        assert!(
            key_like_name("QWxhZGRpbjpvcGVuIHNlcmFtZQ"),
            "mixed case, no digit"
        );
        assert!(!key_like_name("CUA_TELEMETRY_ENABLED"));
        assert!(!key_like_name("Path"));
        assert!(!secret_env("API_KEY_FILE", "~/.config/key.pem"));
        assert!(!secret_env("TOKEN_LIMIT", ""));
        assert!(!secret_env("CUA_TELEMETRY_ENABLED", "0"));
        assert!(!secret_env("LEVEL", "info"));
    }

    #[test]
    fn flags_and_their_values() {
        for a in [
            &["--api-key", "abc123"][..],
            &["--token=abc123"],
            &["-H", "Authorization: Bearer abc"],
            &["-H", "x-api-key: abc"],
            &["-k", "abc123"],
            &["-p", "hunter2"],
            &["--key-file-contents", "abc"],
        ] {
            assert!(secret_in_args(&args(a)), "{a:?}");
        }
        for a in [
            &["--api-key-file", "~/k.pem"][..],
            &["mcp", "--cdp-endpoint", "http://127.0.0.1:9222"],
            &["--auth", "--verbose"],
            &["--port", "9222"],
            &["-p", "9222"],
            &["--stdio"],
        ] {
            assert!(!secret_in_args(&args(a)), "{a:?}");
        }
    }
}
