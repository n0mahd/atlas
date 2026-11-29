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
pub const REFUSAL: &str = "This looks like a key or token, so it can't go in mcp.toml. Set it as a key on the MCP page and name it as {secret:<name>} in a hub or remote server.";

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
/// credential. A name is cut into words (`GITHUB_API_TOKEN`, `x-api-key`, `apiKey`) and a
/// word must be one of these, so `--keyboard-layout` or `GIT_AUTHOR_NAME` don't count.
const STRONG_WORDS: [&str; 33] = [
    "KEY",
    "KEYS",
    "APIKEY",
    "ACCESSKEY",
    "SECRETKEY",
    "PRIVATEKEY",
    "TOKEN",
    "TOKENS",
    "AUTHTOKEN",
    "ACCESSTOKEN",
    "APITOKEN",
    "SECRET",
    "SECRETS",
    "PASSWORD",
    "PASSWORDS",
    "PASSWD",
    "PASS",
    "PWD",
    "PW",
    "PIN",
    "PASSPHRASE",
    "CRED",
    "CREDS",
    "CREDENTIAL",
    "CREDENTIALS",
    "BEARER",
    "AUTHORIZATION",
    "SIGNATURE",
    "SIG",
    "WEBHOOK",
    "HEADERS",
    "PAT",
    "OTP",
];

/// Endings that make a run-together word a credential name (`DBPASSWORD`, `GHTOKEN`).
const STRONG_ENDINGS: [&str; 5] = ["PASSWORD", "PASSWD", "SECRET", "TOKEN", "APIKEY"];

/// Words that name a credential only sometimes: `--auth none`, `--session default` and
/// `--cookies-from-browser chrome` set a mode. A plain word after them isn't a key.
const WEAK_WORDS: [&str; 6] = ["AUTH", "SESSION", "COOKIE", "COOKIES", "PRIVATE", "SID"];

/// Short flags whose next argument is usually a key or password (`-k`, `-p`).
const SHORT_FLAGS: [&str; 2] = ["-k", "-p"];

/// Commands for which `-p` is something else (a package, a Python version, a port).
const P_NOT_PASSWORD: [&str; 11] = [
    "npx", "uvx", "uv", "docker", "podman", "nerdctl", "pnpm", "pnpx", "bunx", "pipx", "node",
];

/// Characters a value is split on before each part is judged.
const SPLIT: [char; 9] = ['/', '?', '&', '=', ':', ',', ';', ' ', '#'];

/// How strongly a name says its value is a credential.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Hint {
    Strong,
    Weak,
}

/// The words of a name, upper case: split on anything not a letter or digit, and where a
/// lower-case letter meets an upper-case one (`apiKey`).
fn words(name: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut word = String::new();
    let mut prev_lower = false;
    for c in name.chars() {
        if !c.is_ascii_alphanumeric() {
            if !word.is_empty() {
                out.push(std::mem::take(&mut word));
            }
            prev_lower = false;
            continue;
        }
        if c.is_ascii_uppercase() && prev_lower && !word.is_empty() {
            out.push(std::mem::take(&mut word));
        }
        prev_lower = c.is_ascii_lowercase();
        word.push(c.to_ascii_uppercase());
    }
    if !word.is_empty() {
        out.push(word);
    }
    out
}

fn hint(name: &str) -> Option<Hint> {
    let words = words(name);
    if words.iter().any(|w| {
        STRONG_WORDS.contains(&w.as_str()) || STRONG_ENDINGS.iter().any(|e| w.ends_with(e))
    }) {
        Some(Hint::Strong)
    } else if words.iter().any(|w| WEAK_WORDS.contains(&w.as_str())) {
        Some(Hint::Weak)
    } else {
        None
    }
}

/// Whether a name (env variable, header, command-line flag, URL parameter) says its value
/// is a key. `API_KEY`, `x-api-key`, `--auth-token`, `Authorization`, `DB_PW` all do;
/// `--keyboard-layout` and `NODE_TLS_REJECT_UNAUTHORIZED` don't.
#[must_use]
pub fn secret_name(name: &str) -> bool {
    hint(name).is_some()
}

/// A plain word (`none`, `default`, `chrome`): a mode, not a key.
fn plain_word(value: &str) -> bool {
    let v = value.trim();
    !v.is_empty()
        && v.len() <= 20
        && v.chars()
            .all(|c| c.is_ascii_alphabetic() || c == '-' || c == '_')
        && !v.chars().skip(1).any(|c| c.is_ascii_uppercase())
}

/// Whether a value under a credential name is where a key lives rather than the key: a
/// path under the home, or an absolute one with a `.` or several parts, none of them
/// random-looking (`/run/secrets/db`, `/etc/ssl/x.pem`; not `/hunter2`).
fn path_shaped(value: &str) -> bool {
    let random = |seg: &str| {
        let chars: Vec<char> = seg.chars().collect();
        let humps = chars
            .windows(2)
            .filter(|w| w[0].is_ascii_lowercase() && w[1].is_ascii_uppercase())
            .count();
        let (digit, lower, upper) = classes(seg);
        humps >= 2 || (digit && lower && upper && seg.len() >= 6)
    };
    if value.starts_with("~/") || value.starts_with("$HOME/") {
        return true;
    }
    if !is_path(value) {
        return false;
    }
    let segs: Vec<&str> = value.split('/').filter(|s| !s.is_empty()).collect();
    (value.contains('.') || segs.len() >= 2) && !segs.iter().any(|s| random(s))
}

/// Whether `value` under the name `name` is a credential: a credential name with a
/// literal value that isn't a path (or, under a weak name, isn't a plain word).
fn secret_pair(name: &str, value: &str) -> bool {
    match hint(name) {
        None => false,
        Some(_) if value.trim().is_empty() || path_shaped(value.trim()) => false,
        Some(Hint::Weak) => !plain_word(value),
        Some(Hint::Strong) => true,
    }
}

/// A part of a `/`-separated value that looks random rather than named: 12 characters or
/// more mixing upper and lower case, with a digit or at 16 characters or more.
fn random_segment(value: &str) -> bool {
    value.split('/').any(|seg| {
        let (digit, lower, upper) = classes(seg);
        seg.len() >= 12
            && seg
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "+=_-".contains(c))
            && lower
            && upper
            && (digit || seg.len() >= 16)
    })
}

/// A value that is plainly a path, not a credential (`~/.config/x/key.pem` is where a key
/// lives, not the key). One starting with `/` counts only when it doesn't look like base64
/// (no `+` or `=`, no random-looking part), since a base64 key can start with `/` too.
fn is_path(value: &str) -> bool {
    if value.starts_with("~/") || value.starts_with("$HOME/") {
        return true;
    }
    value.starts_with('/') && !value.contains(['+', '=']) && !random_segment(value)
}

fn classes(value: &str) -> (bool, bool, bool) {
    (
        value.chars().any(|c| c.is_ascii_digit()),
        value.chars().any(|c| c.is_ascii_lowercase()),
        value.chars().any(|c| c.is_ascii_uppercase()),
    )
}

/// Long and random-looking: letters and digits mixed, nothing but key characters; or
/// lowercase letters and digits only, 20 characters or more, with at least four of each.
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
    if digit && (lower || upper) && ((lower && upper) || len >= 32) {
        return true;
    }
    let digits = token.chars().filter(char::is_ascii_digit).count();
    let letters = token.chars().filter(char::is_ascii_lowercase).count();
    token
        .chars()
        .all(|c| c.is_ascii_digit() || c.is_ascii_lowercase())
        && digits >= 4
        && letters >= 4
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

/// Base64 of 24 characters or more, `/` and `+` included (a leading `/` too), that isn't a
/// path under the home or a dotted name.
fn base64_blob(value: &str) -> bool {
    if value.len() < 24
        || value.starts_with("~/")
        || value.starts_with("$HOME/")
        || value.contains('.')
        || is_path(value)
    {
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

/// A UUID (`8-4-4-4-12` hex): an id, not a key, unless a credential name says so.
fn uuid(token: &str) -> bool {
    let parts: Vec<&str> = token.split('-').collect();
    parts.len() == 5
        && parts
            .iter()
            .zip([8, 4, 4, 4, 12])
            .all(|(p, n)| p.len() == n && p.chars().all(|c| c.is_ascii_hexdigit()))
}

/// One token on its own.
fn token_secret(token: &str) -> bool {
    let t = token.trim_matches(|c: char| "\"'`()[]{}<>".contains(c));
    !t.is_empty() && !uuid(t) && (known_prefix(t) || jwt(t) || long_hex(t) || high_entropy(t))
}

/// `value` without content digests and commit ids (`@sha256:<hex>`, `sha256:<hex>`,
/// `repo@<hex>`), which are hex by nature and name what runs, not who may run it.
fn without_digests(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    loop {
        let at = ["sha256:", "sha512:", "@"]
            .iter()
            .filter_map(|m| rest.find(m).map(|i| (i, m.len())))
            .min();
        let Some((i, len)) = at else {
            out.push_str(rest);
            return out;
        };
        out.push_str(&rest[..i + len]);
        let after = &rest[i + len..];
        let hex = after.chars().take_while(char::is_ascii_hexdigit).count();
        rest = if hex >= 7 { &after[hex..] } else { after };
    }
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

/// A URL query parameter or `name=value` pair whose name says it is a credential. Spaces
/// around `=` don't matter.
fn named_pairs(value: &str) -> bool {
    let mut tight = value.to_owned();
    while tight.contains(" =") || tight.contains("= ") {
        tight = tight.replace(" =", "=").replace("= ", "=");
    }
    tight
        .split(['?', '&', ';', ' ', ','])
        .filter_map(|p| p.split_once('='))
        .any(|(k, v)| {
            let k = k.rsplit(['/', ':']).next().unwrap_or(k);
            let v = v.trim_matches(|c: char| "\"'`".contains(c));
            secret_pair(k, v)
        })
}

/// `Name: value` (a header), judged by the name.
fn header(value: &str) -> bool {
    value.split_once(':').is_some_and(|(name, v)| {
        let name = name.trim();
        !name.is_empty()
            && !name.contains(['/', ' '])
            && !v.starts_with("//")
            && secret_pair(name, v)
    })
}

/// A PEM private key (`-----BEGIN … PRIVATE KEY-----`).
fn pem(value: &str) -> bool {
    value.contains("-----BEGIN") && value.contains("PRIVATE KEY")
}

/// Whether a value on its own looks like a key or token: a known prefix, a JWT, long hex,
/// base64 or random-looking text in any part of it; a PEM private key; a `Bearer` or
/// `Basic` credential; credentials in a URL; a webhook URL; an Atlas `{secret:...}`
/// reference; or a header, query parameter or `name=value` whose name says it is a
/// credential. Content digests and UUIDs on their own don't count.
#[must_use]
pub fn looks_secret(value: &str) -> bool {
    // Any whitespace separates pieces, not only spaces: a key on its own line counts.
    let spaced: String = value
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .collect();
    let v = without_digests(spaced.trim());
    let v = v.as_str();
    if v.is_empty() {
        return false;
    }
    let lower = v.to_ascii_lowercase();
    if v.contains("{secret:")
        || pem(v)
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
    key_like_name(name) || looks_secret(value) || secret_pair(name, value)
}

/// The flag a value follows, and so how the value is judged.
#[derive(Clone, Copy, PartialEq, Eq)]
enum After {
    Nothing,
    /// `-k`, `-p` or a flag named for a credential: the value is the credential (a plain
    /// number counts too, except after `-p`, which is a port as often as a password).
    Credential {
        port_like: bool,
        weak: bool,
    },
    /// `-u`: `user:password`.
    User,
    /// A bare `Bearer`, `Basic` or `Token`: the token comes next.
    Scheme,
}

/// How a command line is read: whether `-p` may be a password for this command.
#[derive(Clone, Copy)]
struct Line {
    p_password: bool,
}

impl Line {
    fn of(command: Option<&str>) -> Self {
        let base = command.map_or("", |c| c.rsplit('/').next().unwrap_or(c));
        Self {
            p_password: !P_NOT_PASSWORD.contains(&base),
        }
    }

    fn after(self, a: &str) -> After {
        let lower = a.to_ascii_lowercase();
        let scheme = |v: &str| matches!(v.trim(), "bearer" | "basic" | "token");
        if a == "-u" || a == "--user" {
            After::User
        } else if scheme(&lower) || lower.split_once(':').is_some_and(|(_, v)| scheme(v)) {
            After::Scheme
        } else if SHORT_FLAGS.contains(&a) && (a != "-p" || self.p_password) {
            After::Credential {
                port_like: a == "-p",
                weak: false,
            }
        } else if a.starts_with("--") && !a.contains('=') {
            match hint(a) {
                Some(h) => After::Credential {
                    port_like: false,
                    weak: h == Hint::Weak,
                },
                None => After::Nothing,
            }
        } else {
            After::Nothing
        }
    }

    /// A value written onto its flag (`-kVALUE`, `-k=VALUE`, `-uuser:pw`, `--user=user:pw`,
    /// `--token=VALUE`): where the value starts, when it is a credential. An empty
    /// `--token=` holds nothing.
    fn attached(self, a: &str) -> Option<usize> {
        if let Some((name, value)) = a.split_once('=')
            && name.starts_with("--")
        {
            let secret = if name == "--user" {
                value.split_once(':').is_some_and(|(_, pw)| !pw.is_empty())
            } else {
                secret_pair(name, value)
            };
            return secret.then_some(name.len() + 1);
        }
        if a.starts_with("--") || a.len() < 3 {
            return None;
        }
        // Two bytes may end inside a wide first character (an em dash, a quote mark).
        let (Some(flag), Some(rest)) = (a.get(..2), a.get(2..)) else {
            return None;
        };
        let start = if rest.starts_with('=') { 3 } else { 2 };
        let value = &a[start..];
        let secret = match flag {
            "-k" => value.len() >= 4 && !is_path(value),
            "-p" => {
                self.p_password
                    && value.len() >= 4
                    && !is_path(value)
                    && !value.chars().all(|c| c.is_ascii_digit())
            }
            "-u" => value.split_once(':').is_some_and(|(_, pw)| !pw.is_empty()),
            _ => false,
        };
        secret.then_some(start)
    }
}

/// Whether the value following `flag` is one to hide.
fn hides(flag: After, a: &str) -> bool {
    match flag {
        After::Nothing => false,
        _ if a.starts_with('-') => false,
        After::Credential { port_like, weak } => {
            !path_shaped(a)
                && (!port_like || !a.chars().all(|c| c.is_ascii_digit()))
                && (!weak || !plain_word(a))
        }
        After::User => a.split_once(':').is_some_and(|(_, pw)| !pw.is_empty()),
        After::Scheme => !a.trim().is_empty(),
    }
}

/// Whether a command line holds a key: any argument that looks secret, the value after a
/// credential flag (`--api-key VALUE`, `-k VALUE`, `-u user:pass`, `Bearer TOKEN`), or one
/// written onto its flag (`--token=VALUE`, `-kVALUE`). `-p` counts unless the command uses
/// it for something else (`npx`, `uvx`, `docker`, …); without a command it counts.
#[must_use]
pub fn secret_in_command(command: Option<&str>, args: &[String]) -> bool {
    let line = Line::of(command);
    let mut flag = After::Nothing;
    for a in args {
        if looks_secret(a) || hides(flag, a) || line.attached(a).is_some() {
            return true;
        }
        flag = line.after(a);
    }
    false
}

/// [`secret_in_command`] without knowing the command.
#[must_use]
pub fn secret_in_args(args: &[String]) -> bool {
    secret_in_command(None, args)
}

/// The arguments with every secret one replaced by [`HIDDEN`]: secret-looking values, the
/// value after a credential flag, and a value written onto its flag (the flag stays).
#[must_use]
pub fn mask_command(command: Option<&str>, args: &[String]) -> Vec<String> {
    let line = Line::of(command);
    let mut out = Vec::with_capacity(args.len());
    let mut flag = After::Nothing;
    for a in args {
        if hides(flag, a) {
            flag = After::Nothing;
            out.push(HIDDEN.to_owned());
            continue;
        }
        match line.attached(a) {
            Some(start) => out.push(format!("{}{HIDDEN}", &a[..start])),
            None if looks_secret(a) => out.push(HIDDEN.to_owned()),
            None => out.push(a.clone()),
        }
        flag = line.after(a);
    }
    out
}

/// [`mask_command`] without knowing the command.
#[must_use]
pub fn mask_args(args: &[String]) -> Vec<String> {
    mask_command(None, args)
}

// ---------------------------------------------------------------- hook commands

/// Hides values that look like credentials in a command line before it's shown:
/// `NAME=value` where the name mentions a key, token, secret or password, the word after
/// `Bearer`, and long opaque strings.
#[must_use]
pub fn mask_secrets(command: &str) -> String {
    const HINTS: [&str; 6] = ["KEY", "TOKEN", "SECRET", "PASSWORD", "PASS", "AUTH"];
    let mut out = Vec::new();
    let mut after_bearer = false;
    for word in command.split(' ') {
        let bare = word.trim_matches(['"', '\'']);
        let masked = if after_bearer && !bare.is_empty() {
            Some(HIDDEN.to_owned())
        } else if let Some((name, value)) = bare.split_once('=')
            && !value.is_empty()
            && HINTS.iter().any(|h| name.to_uppercase().contains(h))
        {
            Some(format!("{name}={HIDDEN}"))
        } else if bare.len() >= 24
            && bare
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_+/=.".contains(c))
            && bare.chars().any(|c| c.is_ascii_digit())
            && bare.chars().any(|c| c.is_ascii_alphabetic())
            && !bare.contains('/')
        {
            Some(HIDDEN.to_owned())
        } else {
            None
        };
        after_bearer = bare.eq_ignore_ascii_case("bearer");
        out.push(masked.unwrap_or_else(|| word.to_owned()));
    }
    out.join(" ")
}

/// Whether a script's text holds a key, token or password (decision "A hook brought into
/// Atlas carries its script"): the one detector for whole scripts Bring in would put in
/// git. It looks for the shapes keys come in, in any language: a known token prefix
/// ([`PREFIXES`]) with enough after it, a Slack webhook, a private key block, a password in
/// a URL (`//user:pw@`), a Telegram bot token, a literal after `Bearer`, and a literal
/// assigned to a secret-named key (`API_KEY = "…"`, `"token": "…"`, `PASSWORD=…`,
/// `const token = '…'`). It leaves alone references (`$TOKEN`, `os.environ[…]`,
/// `process.env.X`), `None`/`null`/empty values, numbers, plain words, hex digests and
/// UUIDs, so ordinary code (`key=len`, `max_tokens=1024`, `password=None`) is carried.
#[must_use]
pub fn secret_in_script(text: &str) -> bool {
    secret_line(text).is_some()
}

/// The first line (counting from 1) of a script that [`secret_in_script`] finds a secret
/// on, so a refusal can say where without repeating the line.
#[must_use]
pub fn secret_line(text: &str) -> Option<usize> {
    let pem = text.contains("PRIVATE KEY-----");
    // In a shell script, `$name` inside double quotes is an expansion, not a literal.
    let shell = text.lines().next().is_some_and(|l| {
        l.starts_with("#!")
            && ["sh", "bash", "zsh", "dash", "ksh"]
                .iter()
                .any(|s| l.split(['/', ' ']).any(|w| w == *s))
    });
    text.lines()
        .position(|l| (pem && l.contains("-----BEGIN")) || secret_in_line(l, shell))
        .map(|i| i + 1)
}

fn secret_in_line(line: &str, shell: bool) -> bool {
    line.contains("hooks.slack.com/services/")
        || password_in_url(line)
        || bot_token(line)
        || bearer_literal(line)
        || token_words(line).any(known_token)
        || assigned_literal(line, shell)
}

/// Runs of characters a token is made of.
fn token_words(line: &str) -> impl Iterator<Item = &str> {
    line.split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.')))
        .filter(|w| !w.is_empty())
}

/// A word starting with a known key prefix and holding enough after it to be a key.
fn known_token(word: &str) -> bool {
    let word = word.trim_end_matches('.');
    PREFIXES.iter().any(|p| {
        word.strip_prefix(p).is_some_and(|rest| {
            (rest.len() >= 10 && rest.bytes().any(|b| b.is_ascii_digit()))
                || (matches!(*p, "AKIA" | "ASIA")
                    && rest.len() == 16
                    && rest
                        .bytes()
                        .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit()))
        })
    })
}

/// `scheme://user:password@host` with a literal password.
fn password_in_url(line: &str) -> bool {
    line.match_indices("://").any(|(i, _)| {
        let rest = &line[i + 3..];
        let end = rest
            .find(|c: char| c.is_whitespace() || matches!(c, '/' | '"' | '\'' | '?' | '#' | '`'))
            .unwrap_or(rest.len());
        rest[..end].rsplit_once('@').is_some_and(|(info, _)| {
            info.split_once(':')
                .is_some_and(|(_, pw)| !pw.is_empty() && !pw.starts_with(['$', '{', '<', '%']))
        })
    })
}

/// A Telegram bot token: 8 to 10 digits, `:`, then 30 or more token characters.
fn bot_token(line: &str) -> bool {
    let b = line.as_bytes();
    line.match_indices(':').any(|(i, _)| {
        let digits = b[..i]
            .iter()
            .rev()
            .take_while(|c| c.is_ascii_digit())
            .count();
        let before_ok = i == digits || !b[i - digits - 1].is_ascii_alphanumeric();
        let after = b[i + 1..]
            .iter()
            .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
            .count();
        (8..=10).contains(&digits) && before_ok && after >= 30
    })
}

/// A literal right after the word `Bearer` (not `$TOKEN`, `{token}` or a closing quote).
fn bearer_literal(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    lower.match_indices("bearer").any(|(i, w)| {
        let rest = &line[i + w.len()..];
        if !rest.starts_with([' ', '\t']) {
            return false;
        }
        let value: String = rest
            .trim_start()
            .chars()
            .take_while(|c| !c.is_whitespace() && !matches!(c, '"' | '\'' | '`' | ','))
            .collect();
        value.len() >= 6 && !value.starts_with(['$', '{', '<', '%', '+'])
    })
}

/// Whether a shell would expand `$name` in `v` (a `$` before a letter or `_`, not the
/// second `$` of `$$`).
fn expands_a_name(v: &str) -> bool {
    let b = v.as_bytes();
    (0..b.len()).any(|i| {
        b[i] == b'$'
            && b.get(i + 1)
                .is_some_and(|c| c.is_ascii_alphabetic() || *c == b'_')
            && (i == 0 || b[i - 1] != b'$')
    })
}

/// Whether a value assigned to a secret-named key is a literal key rather than a
/// reference, a placeholder or ordinary data. `quote` is the quote it sat in, if any;
/// `shell` says the script is a shell script.
fn literal_value(value: &str, quote: Option<char>, shell: bool) -> bool {
    let v = value.trim();
    let lower = v.to_ascii_lowercase();
    // An expansion (`$X`, `${X}`, `$(…)`, and in a shell script `"…$name…"`), a template,
    // or a regular expression (`^…`, `[^`, `(?`, `)?`, an escaped quote) isn't a literal
    // key. A `$` elsewhere is just a character (`Pa$$w0rd`, `Summer2024$`).
    let reference = v.starts_with(['$', '{', '<', '%', '@', '^'])
        || v.contains("${")
        || v.contains("$(")
        || (shell && quote != Some('\'') && expands_a_name(v))
        || v.contains("{{")
        || ["[^", "(?", ")?", "\\\""].iter().any(|r| v.contains(r))
        || (quote.is_none() && v.contains(['.', '(', '[', '{']));
    let plain = v.len() < 6
        || v.chars().any(char::is_whitespace)
        || v.bytes()
            .all(|b| b.is_ascii_lowercase() || matches!(b, b'_' | b'.'))
        || v.bytes().all(|b| b.is_ascii_digit() || b == b'.')
        || matches!(
            lower.as_str(),
            "none" | "null" | "nil" | "true" | "false" | "undefined"
        );
    let digest = v.len() >= 32 && v.bytes().all(|b| b.is_ascii_hexdigit());
    let uuid = v.len() == 36
        && v.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        });
    !(reference || plain || digest || uuid)
}

/// Whether `name` says its value is a credential, for an assignment in a script: a strong
/// name, but not one of the short words that alone usually mean something else: `key`
/// (`sorted(xs, key=len)`), `pat` (a pattern; `github_pat` still counts), `pin`, `sig`,
/// `headers`.
fn secret_key_name(name: &str) -> bool {
    const ALONE: [&str; 6] = ["KEY", "KEYS", "HEADERS", "PAT", "PIN", "SIG"];
    let words = words(name);
    hint(name) == Some(Hint::Strong)
        && !matches!(words.as_slice(), [w] if ALONE.contains(&w.as_str()))
}

/// The value after an assignment operator at `at` (`=`, `:=` or `:`), if `line` holds a
/// literal there: quoted, or unquoted and written shell-style (`NAME=value`).
fn literal_after(line: &str, at: usize, op: usize, shell_style: bool, shell: bool) -> bool {
    let b = line.as_bytes();
    let mut k = at + op;
    while matches!(b.get(k), Some(b' ' | b'\t')) {
        k += 1;
    }
    let rest = &line[k.min(line.len())..];
    match rest.chars().next() {
        Some(q @ ('"' | '\'' | '`')) => {
            let inner = &rest[1..];
            let end = inner.find(q).unwrap_or(inner.len());
            literal_value(&inner[..end], Some(q), shell)
        }
        Some(_) if shell_style => {
            let end = rest
                .find(|c: char| c.is_whitespace() || matches!(c, ',' | ')' | ';' | '}'))
                .unwrap_or(rest.len());
            literal_value(&rest[..end], None, shell)
        }
        _ => false,
    }
}

/// `name = "literal"`, `name: 'literal'`, `"name": "literal"` or `NAME=literal`, where the
/// name says its value is a credential (`API_KEY`, `token`, `aws_secret_access_key`).
fn assigned_literal(line: &str, shell: bool) -> bool {
    let b = line.as_bytes();
    let ident = |c: u8| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-');
    let mut i = 0;
    while i < b.len() {
        if !ident(b[i]) {
            i += 1;
            continue;
        }
        let start = i;
        while i < b.len() && ident(b[i]) {
            i += 1;
        }
        let mut j = i;
        if matches!(b.get(j), Some(b'"' | b'\'')) {
            j += 1;
        }
        let spaced = matches!(b.get(j), Some(b' ' | b'\t'));
        while matches!(b.get(j), Some(b' ' | b'\t')) {
            j += 1;
        }
        let op = match (b.get(j), b.get(j + 1)) {
            (Some(b'='), Some(b'=')) | (Some(b':'), Some(b':')) => 0,
            (Some(b':'), Some(b'=')) => 2,
            (Some(b'=' | b':'), _) => 1,
            _ => 0,
        };
        if op == 0 || !secret_key_name(&line[start..i]) {
            continue;
        }
        let shell_style = !spaced && b.get(j) == Some(&b'=');
        if literal_after(line, j, op, shell_style, shell) {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn a_wide_first_character_is_judged_not_split() {
        for a in ["—headless", "-€x", "“x”", "＄HOME", "日本語"] {
            assert!(!secret_in_args(&args(&[a])), "{a}");
            assert!(!secret_in_command(Some("npx"), &args(&[a])), "{a}");
            let _ = looks_secret(a);
        }
    }

    #[test]
    fn a_key_on_its_own_line_counts() {
        assert!(looks_secret(
            "notes\nghp_000000000000000000000000000000000000"
        ));
        assert!(looks_secret("a\tsk-test0000000000000000"));
        assert!(looks_secret("x\u{a0}sk-test0000000000000000"));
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
            // A base64 key can start with `/`.
            "/K7MDENGbPxRfiCYEXAMPLEKEYwJalrXUtnFEMIab",
            "/abc+def/ghiJKL012mnoPQR345stu=",
            "-----BEGIN RSA PRIVATE KEY-----\nMIIEowIBAAKCAQEAabc\n-----END RSA PRIVATE KEY-----",
            "Password = hunter2",
            "k3j4h5g6f7d8s9a0q1w2e3r4",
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
            "/usr/local/lib/node_modules/server/index.js",
            "/opt/homebrew/bin/server",
            "verbose-logging-enabled",
            "playwright-mcp-server-v2",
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
                "--token=",
                "--port",
                "80",
                "-k",
                HIDDEN
            ]
        );
    }

    /// Real servers and flags that hold no key: none may be refused.
    #[test]
    fn real_servers_pass() {
        let cases: &[(&str, &[&str])] = &[
            (
                "npx",
                &[
                    "-y",
                    "@modelcontextprotocol/server-filesystem",
                    "~/Documents",
                ],
            ),
            ("uvx", &["mcp-server-git", "--repository", "~/code/x"]),
            (
                "docker",
                &[
                    "run",
                    "-i",
                    "--rm",
                    "-e",
                    "GITHUB_PERSONAL_ACCESS_TOKEN",
                    "ghcr.io/x/y@sha256:0a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f9",
                ],
            ),
            (
                "npx",
                &[
                    "@playwright/mcp@latest",
                    "--cdp-endpoint",
                    "http://127.0.0.1:9222",
                ],
            ),
            ("node", &["/usr/lib/x/server.js"]),
            (
                "npx",
                &[
                    "-p",
                    "@modelcontextprotocol/server-everything",
                    "mcp-server-everything",
                ],
            ),
            ("uvx", &["-p", "3.12", "mcp-server-x"]),
            ("docker", &["run", "-i", "--rm", "-p", "8080:8080", "img"]),
            ("x", &["--keyboard-layout", "us"]),
            ("x", &["--auth", "none"]),
            ("x", &["--session", "default"]),
            ("x", &["--design", "y"]),
            ("x", &["--cookies-from-browser", "chrome"]),
            ("npx", &["x", "--oauth-callback-port", "3334"]),
            (
                "npx",
                &["x", "--workspace", "0f8fad5b-d9cb-469f-a165-70867728950e"],
            ),
            (
                "uvx",
                &[
                    "--from",
                    "git+https://github.com/org/repo@0a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d",
                    "srv",
                ],
            ),
            ("x", &["--passive"]),
            ("uvx", &["mcp-server-fetch", "--user-agent=MyAgent/1.0"]),
        ];
        for (command, list) in cases {
            assert!(
                !secret_in_command(Some(command), &args(list)),
                "{command} {list:?}"
            );
        }
        for (name, value) in [
            ("GIT_AUTHOR_NAME", "Atlas Bot"),
            ("NODE_TLS_REJECT_UNAUTHORIZED", "0"),
            ("AWS_PROFILE", "default"),
            ("KUBECONFIG", "~/.kube/config"),
        ] {
            assert!(!secret_env(name, value), "{name}");
        }
    }

    #[test]
    fn attached_and_scoped_values() {
        for a in [
            &["-k=abc123"][..],
            &["-kabc123"],
            &["-pabc123"],
            &["-uadmin:hunter2"],
            &["--user=admin:hunter2"],
            &["--auth", "Zx8Qw3Lp"],
            &["--api-key", "ABCD1234EFGH5678IJKL90"],
            &["--license-key", "0f8fad5b-d9cb-469f-a165-70867728950e"],
            &["-H", "Authorization:   Bearer", "abc"],
        ] {
            assert!(secret_in_args(&args(a)), "{a:?}");
        }
        // `-p` is a password for a database client, not for npx.
        assert!(secret_in_command(Some("mysql"), &args(&["-p", "hunter2"])));
        assert!(!secret_in_command(
            Some("/usr/bin/npx"),
            &args(&["-p", "hunter2"])
        ));
        assert!(!secret_in_args(&args(&["-p3000"])));
        assert_eq!(
            mask_args(&args(&["-kabc123", "--user=admin:pw", "--token="])),
            ["-k••••", "--user=••••", "--token="]
        );
        assert!(secret_env(
            "API_TOKEN",
            "0f8fad5b-d9cb-469f-a165-70867728950e"
        ));
        assert!(!looks_secret("0f8fad5b-d9cb-469f-a165-70867728950e"));
        // Under a credential name, a key that starts with `/` isn't a path.
        assert!(secret_env(
            "AWS_SECRET_ACCESS_KEY",
            "/K7MDENG/bPxRfiCY/EXAMPLEKEY/wJalrXUtnF"
        ));
        assert!(secret_env("DB_PASSWORD", "/hunter2"));
        assert!(secret_in_args(&args(&["--password", "/hunter2"])));
        assert!(!secret_env("DB_PASSWORD_FILE", "/run/secrets/db"));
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
        assert!(secret_env(
            "AWS_SECRET_ACCESS_KEY",
            "/K7MDENG/bPxRfiCYEXAMPLEKEYwJalrXUtnFEMIab"
        ));
        assert!(!secret_env("KEY_FILE", "/etc/ssl/private/server.pem"));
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
            &["--password", "48213977"],
            &["-u", "admin:hunter2"],
            &["-H", "Authorization: Bearer", "abc"],
            &["Bearer", "abc"],
            &["--api-key", "/K7MDENGbPxRfiCYEXAMPLEKEYwJalrXUtnFEMIab"],
        ] {
            assert!(secret_in_args(&args(a)), "{a:?}");
        }
        for a in [
            &["--api-key-file", "~/k.pem"][..],
            &["mcp", "--cdp-endpoint", "http://127.0.0.1:9222"],
            &["--auth", "--verbose"],
            &["--port", "9222"],
            &["-p", "9222"],
            &["-u", "admin"],
            &["--key-file", "/etc/ssl/private/server.pem"],
            &["--stdio"],
        ] {
            assert!(!secret_in_args(&args(a)), "{a:?}");
        }
    }
    /// Keys as they sit in scripts are found; ordinary code isn't taken for one.
    #[test]
    fn a_scripts_secrets_are_found_and_its_code_is_not() {
        // Built here, so no token-shaped literal sits in the source.
        let webhook = format!(
            "URL = \"https://hooks.slack.com/{}/T0000/B0000/XXXXXXXXXXXXXXXXXXXXXXXX\"\n",
            "services"
        );
        let slack = format!(
            "const token = '{}-123456789012-1234567890123-AbCdEfGhIjKlMnOpQrStUvWx';\n",
            "xoxb"
        );
        let secrets: Vec<&str> = vec![
            "import os\nAPI_KEY = \"abc123def456\"\n",
            "PASSWORD = 'hunter2hunter2'\n",
            webhook.as_str(),
            "aws_secret_access_key = \"wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY\"\n",
            "cfg = {\"api_key\":\"sk-ant-api03-abcdefghijklmnopqrstuvwxyz0123456789\"}\n",
            "cfg = {\"token\": \"ghp_abcdefghijklmnop1234567890\"}\n",
            "#!/bin/sh\nexport OPENAI_API_KEY=sk-proj-abc\n",
            "#!/bin/sh\ncurl https://user:s3cretpw@example.com/x\n",
            "\theaders['Authorization'] = 'Bearer abcdef'\n",
            slack.as_str(),
            "KEY = '''-----BEGIN RSA PRIVATE KEY-----\nMIIEowIBAAKCAQEA/x+y\n-----END RSA PRIVATE KEY-----'''\n",
            "BOT = \"123456789:AAHdqTcvCH1vGWJxfSeofSAs0K5PALDsaw\"\n",
            "#!/bin/sh\ncurl -s -H \"Authorization: Bearer ghp_abcdefghijklmnop1234567890\" https://x\n",
            "aws_access_key_id: AKIAIOSFODNN7EXAMPLE\n",
        ];
        for text in &secrets {
            assert!(secret_in_script(text), "missed: {text:?}");
        }
        assert!(secret_in_script("github_pat = \"x9y8z7w6v5\"\n"));
        // A `$` that isn't an expansion is part of the password.
        assert!(secret_in_script("password = \"Pa$$w0rd!23\"\n"));
        assert!(secret_in_script("db_pass = 'Summer2024$'\n"));
        assert!(secret_in_script("#!/bin/sh\nDB_PASSWORD='Pa$word99'\n"));
        // In a shell script, `$name` in double quotes is an expansion.
        assert!(!secret_in_script("#!/bin/sh\nDB_PASSWORD=\"$PREFIX-99\"\n"));
        assert_eq!(
            secret_line("import os\n\nAPI_KEY = \"abc123def456\"\n"),
            Some(3)
        );
        assert_eq!(
            secret_line("x = 1\nKEY = \"-----BEGIN RSA PRIVATE KEY-----\nabc\n\"\n"),
            Some(2)
        );
        assert_eq!(secret_line("print(1)\n"), None);
        let ordinary = [
            "import sys\nitems = sorted(sys.argv, key=len)\n",
            "resp = client.messages.create(model=m, max_tokens=1024)\n",
            "def login(user, password=None):\n    pass\n",
            "#!/bin/sh\ncurl --token=$TOKEN https://x\n",
            "SESSION = '550e8400-e29b-41d4-a716-446655440000'\n",
            "def handle_pre_tool_use_event_v2():\n    return check_dangerous_commands_v2\n",
            "EXPECTED = 'e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855'\n",
            "token = os.environ[\"API_TOKEN\"]\n",
            "const token = process.env.SLACK_TOKEN;\n",
            "password = getpass.getpass('Password: ')\n",
            "api_key = \"\"\n",
            "TOKEN_FIELD = \"access_token\"\n",
            "if token == \"expected-value\":\n    pass\n",
            "headers = {\"Authorization\": f\"Bearer {token}\"}\n",
            "curl -H \"Authorization: Bearer $GITHUB_TOKEN\" https://api.github.com\n",
            "git clone https://github.com/owner/repo\n",
            "print(f'{user}:{count}')\n",
            "author = \"Jane Doe 2024\"\n",
            "d[key] = \"x1y2z3w4\"\n",
            // From a real hook script: a pattern, not a personal access token.
            "    scoped=0; pat=\"(@[^/\\\"]+/)?$base\"\n",
            "PATTERN=\"(?i)^ab[0-9]{4}$\"\n",
            "token_re = \"^[A-Za-z0-9_]{20,}$\"\n",
        ];
        for text in ordinary {
            assert!(!secret_in_script(text), "flagged: {text:?}");
        }
    }
}
