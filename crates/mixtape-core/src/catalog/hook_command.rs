//! Reading a hook's command line: which file it runs and which other local paths it names
//! (decision "A hook brought into Mixtape carries its script").
//!
//! A harness runs a hook's command with `sh -c`, so the words are read as `sh` would read
//! them: quotes, `\`, `~/` at the start of a word, `$HOME`. Anything this reader can't be
//! sure of (other variables, globs, command substitution, joined commands once a path is
//! involved, a relative path, an option it doesn't know) is reported as [`CommandLine::unclear`]
//! and never guessed at: such a hook is not carried to other machines.
//!
//! A line is cut into simple commands at `|`, `&&`, `;` and the like, and each one's program
//! is found past `NAME=value`, `env`, `exec`, `command`, `nohup`, `nice` and `timeout`, so
//! every script a line runs is found ([`CommandLine::scripts`]), not only the first.

use std::fmt::Write as _;
use std::ops::Range;

/// How a script brought into a hook's folder is called from `run.sh`: by a path relative
/// to `run.sh` itself, so it works wherever Mixtape's copy sits.
pub const OWN_FOLDER: &str = "\"$(dirname \"$0\")/";

/// Stands for an expanded `~` or `$HOME` inside a word's text.
const HOME: char = '\u{1}';
/// Stands for [`OWN_FOLDER`].
const OWN: char = '\u{2}';
/// Stands for any other `$` expansion.
const VAR: char = '\u{3}';

/// Where a path a command names lives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PathAt {
    /// Under the home folder: the part after `~/` (empty for the home itself).
    Home(String),
    /// An absolute path.
    Absolute(String),
    /// A file in the hook's own folder, called through [`OWN_FOLDER`].
    Own(String),
}

impl PathAt {
    /// As the owner would write it: `~/x`, `/x`, or the file name for one in the folder.
    #[must_use]
    pub fn shown(&self) -> String {
        match self {
            Self::Home(rest) if rest.is_empty() => "~".to_owned(),
            Self::Home(rest) => format!("~/{rest}"),
            Self::Absolute(p) => p.clone(),
            Self::Own(f) => f.clone(),
        }
    }
}

/// The file a command runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Script {
    pub path: PathAt,
    /// Called by an interpreter (`python3 x.py`): it needs to be readable, not runnable.
    pub interpreter: bool,
    /// The byte range of its word in the command, for [`CommandLine::rewrite`].
    pub span: Range<usize>,
}

/// What one command line runs and names.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CommandLine {
    /// The local files it runs, one per simple command that runs one, in order.
    pub scripts: Vec<Script>,
    /// Other local paths it names, as shown (`~/x`, `/x`, `./x`), in order. Collected even
    /// when the line is unclear, so a check page can list them.
    pub also: Vec<String>,
    /// The paths in `also` that resolve (`~/x`, `/x`), for a machine to look for.
    pub also_at: Vec<PathAt>,
    /// Why the line can't be read with confidence.
    pub unclear: Option<String>,
}

impl CommandLine {
    /// The script, when the line runs exactly one.
    #[must_use]
    pub fn script(&self) -> Option<&Script> {
        match self.scripts.as_slice() {
            [one] => Some(one),
            _ => None,
        }
    }

    /// The scripts it runs from outside the hook's own folder.
    pub fn scripts_outside(&self) -> impl Iterator<Item = &Script> {
        self.scripts
            .iter()
            .filter(|s| !matches!(s.path, PathAt::Own(_)))
    }

    /// Every local path outside the hook's own folder the line names: scripts first.
    #[must_use]
    pub fn outside(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for s in self.scripts_outside() {
            let p = s.path.shown();
            if !out.contains(&p) {
                out.push(p);
            }
        }
        for p in &self.also {
            if !out.contains(p) {
                out.push(p.clone());
            }
        }
        out
    }

    /// The command with its script's word replaced by `"$(dirname "$0")/<file>"`.
    /// `file` must be a plain file name ([`plain_file_name`]).
    #[must_use]
    pub fn rewrite(&self, command: &str, file: &str) -> Option<String> {
        let s = self.script()?;
        if !plain_file_name(file) || command.get(s.span.clone()).is_none() {
            return None;
        }
        let mut out = String::with_capacity(command.len() + OWN_FOLDER.len());
        out.push_str(&command[..s.span.start]);
        let _ = write!(out, "{OWN_FOLDER}{file}\"");
        out.push_str(&command[s.span.end..]);
        Some(out)
    }
}

/// A file name safe to put in a hook's folder and in `run.sh` unquoted: letters, digits,
/// `.`, `_` and `-`, not starting with `.`, at most 100 bytes.
#[must_use]
pub fn plain_file_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 100
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// The one command of a script that only wraps a command (what Bring in writes): a `sh` or
/// `bash` shebang, comments and blank lines, and exactly one other line. None for any other
/// script.
#[must_use]
pub fn wrapper_line(script: &str) -> Option<&str> {
    let mut lines = script.lines();
    let shebang = lines.next()?.trim_end();
    let shells = [
        "#!/bin/sh",
        "#!/bin/bash",
        "#!/usr/bin/env sh",
        "#!/usr/bin/env bash",
    ];
    if !shells.contains(&shebang) {
        return None;
    }
    let mut found = None;
    for line in lines {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        if found.is_some() || t.ends_with('\\') {
            return None;
        }
        found = Some(t);
    }
    found
}

// ---------------------------------------------------------------- words

#[derive(Clone, Debug, Default)]
struct Word {
    /// The word as `sh` would pass it, with [`HOME`], [`OWN`] and [`VAR`] markers.
    text: String,
    span: Range<usize>,
    glob: bool,
    subst: bool,
}

#[derive(Clone, Debug)]
enum Tok {
    Word(Word),
    Op(String),
}

const OPERATORS: &[u8] = b"\n|&;<>()`";

/// Cuts a command into words and operators as `sh` would. Err: unbalanced quotes.
fn lex(command: &str) -> Result<Vec<Tok>, &'static str> {
    let bytes = command.as_bytes();
    let mut toks = Vec::new();
    let mut i = 0;
    let mut word: Option<Word> = None;
    while i < bytes.len() {
        let c = bytes[i];
        if matches!(c, b' ' | b'\t') {
            flush(&mut word, &mut toks, i);
            i += 1;
            continue;
        }
        if c == b'#' && word.is_none() {
            break;
        }
        if OPERATORS.contains(&c) {
            i = operator(bytes, i, &mut word, &mut toks);
            continue;
        }
        // `sh` expands `~` at the start of a word, and after the `=` or a `:` of an
        // assignment (`PYTHONPATH=~/a:~/b`); anywhere else it stays a `~`.
        let tilde_expands = word.as_ref().is_none_or(|w| {
            w.span.start + w.text.len() == i
                && is_assignment(&w.text)
                && (w.text.ends_with('=') || w.text.ends_with(':'))
        });
        let w = word.get_or_insert_with(|| Word {
            span: i..i,
            ..Word::default()
        });
        i = match c {
            b'\'' => {
                let end = command[i + 1..].find('\'').ok_or("a quote isn't closed")?;
                w.text.push_str(&command[i + 1..i + 1 + end]);
                i + end + 2
            }
            b'"' => double_quoted(command, i, w)?,
            b'\\' => match command[i + 1..].chars().next() {
                Some(ch) => {
                    w.text.push(ch);
                    i + 1 + ch.len_utf8()
                }
                None => i + 1,
            },
            b'$' => dollar(command, i, w),
            b'~' => {
                let next = bytes.get(i + 1);
                let ends = next.is_none_or(|b| matches!(b, b'/' | b' ' | b'\t' | b':'));
                w.text.push(if tilde_expands && ends { HOME } else { '~' });
                i + 1
            }
            _ => {
                if matches!(c, b'*' | b'?' | b'[') {
                    w.glob = true;
                }
                let ch = command[i..].chars().next().unwrap_or_default();
                w.text.push(ch);
                i + ch.len_utf8()
            }
        };
    }
    flush(&mut word, &mut toks, i.min(bytes.len()));
    Ok(toks)
}

fn flush(word: &mut Option<Word>, toks: &mut Vec<Tok>, end: usize) {
    if let Some(mut w) = word.take() {
        w.span.end = end;
        toks.push(Tok::Word(w));
    }
}

/// Reads a run of operator characters at `i`. A word of digits right before a redirection
/// is its descriptor (`2>`). Returns where reading goes on.
fn operator(bytes: &[u8], mut i: usize, word: &mut Option<Word>, toks: &mut Vec<Tok>) -> usize {
    let mut op = String::new();
    if matches!(bytes[i], b'<' | b'>')
        && let Some(w) = word.as_ref()
        && !w.text.is_empty()
        && w.text.bytes().all(|b| b.is_ascii_digit())
        && w.span.start + w.text.len() == i
    {
        op.push_str(&w.text);
        *word = None;
    }
    flush(word, toks, i);
    while i < bytes.len() && OPERATORS.contains(&bytes[i]) {
        op.push(char::from(bytes[i]));
        i += 1;
    }
    toks.push(Tok::Op(op));
    i
}

/// Reads a double-quoted part at `i` (the opening quote) into `w`, [`OWN_FOLDER`]
/// included. Returns where reading goes on.
fn double_quoted(command: &str, mut i: usize, w: &mut Word) -> Result<usize, &'static str> {
    let bytes = command.as_bytes();
    if w.text.is_empty() && command[i..].starts_with(OWN_FOLDER) {
        w.text.push(OWN);
        w.text.push('/');
        i += OWN_FOLDER.len();
    } else {
        i += 1;
    }
    loop {
        let Some(&b) = bytes.get(i) else {
            return Err("a quote isn't closed");
        };
        match b {
            b'"' => return Ok(i + 1),
            b'\\' if matches!(bytes.get(i + 1), Some(b'"' | b'\\' | b'$' | b'`')) => {
                w.text.push(char::from(bytes[i + 1]));
                i += 2;
            }
            b'$' => i = dollar(command, i, w),
            b'`' => {
                w.subst = true;
                w.text.push(VAR);
                i += 1;
            }
            _ => {
                let ch = command[i..].chars().next().unwrap_or_default();
                w.text.push(ch);
                i += ch.len_utf8();
            }
        }
    }
}

/// Reads a `$` expansion at `i`; returns where reading goes on.
fn dollar(command: &str, i: usize, w: &mut Word) -> usize {
    let rest = &command[i + 1..];
    for (form, len) in [("{HOME}", 6), ("HOME", 4)] {
        if let Some(after) = rest.strip_prefix(form) {
            let ends = after
                .chars()
                .next()
                .is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_'));
            if ends {
                w.text.push(HOME);
                return i + 1 + len;
            }
        }
    }
    if rest.starts_with('(') {
        w.subst = true;
    }
    w.text.push(VAR);
    // A name, `{...}` or one special character.
    if let Some(inner) = rest.strip_prefix('{') {
        return inner.find('}').map_or(command.len(), |e| i + 2 + e + 1);
    }
    let name = rest
        .bytes()
        .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
        .count();
    // No name: one special character (`$?`, `$1`), which may be any character at all.
    let step = if name > 0 {
        name
    } else {
        rest.chars().next().map_or(0, char::len_utf8)
    };
    i + 1 + step
}

// ---------------------------------------------------------------- paths

/// A path a piece of a word names.
enum Named {
    At(PathAt),
    /// `./x` or `../x`: relative to wherever the agent runs.
    Relative(String),
    /// Something path-like this reader won't resolve, and why.
    Unsure(String, &'static str),
}

fn shown(text: &str) -> String {
    text.replace(HOME, "~").replace(OWN, ".").replace(VAR, "$…")
}

const DEVICES: [&str; 4] = ["/dev/null", "/dev/stdin", "/dev/stdout", "/dev/stderr"];

/// The path a whole piece names, if it names one.
fn named(piece: &str) -> Option<Named> {
    let piece = piece.strip_prefix('@').unwrap_or(piece);
    if piece.is_empty() || DEVICES.contains(&piece) {
        return None;
    }
    let climbs = piece.split('/').any(|p| p == "..");
    let first = piece.chars().next()?;
    if piece.contains(VAR) {
        return piece
            .contains('/')
            .then(|| Named::Unsure(shown(piece), "a variable in a path"));
    }
    if piece[first.len_utf8()..].contains([HOME, OWN]) {
        return Some(Named::Unsure(shown(piece), "a home path inside a word"));
    }
    match first {
        HOME => {
            let rest = piece[HOME.len_utf8()..].trim_start_matches('/');
            if piece.len() > HOME.len_utf8() && !piece[HOME.len_utf8()..].starts_with('/') {
                return None;
            }
            if climbs {
                return Some(Named::Unsure(shown(piece), "`..` in a path"));
            }
            Some(Named::At(PathAt::Home(rest.to_owned())))
        }
        OWN => {
            let file = piece[OWN.len_utf8()..].trim_start_matches('/');
            if plain_file_name(file) {
                Some(Named::At(PathAt::Own(file.to_owned())))
            } else {
                Some(Named::Unsure(shown(piece), "an odd file name"))
            }
        }
        '/' if climbs => Some(Named::Unsure(piece.to_owned(), "`..` in a path")),
        '/' => Some(Named::At(PathAt::Absolute(piece.to_owned()))),
        '~' => Some(Named::Unsure(
            piece.to_owned(),
            "a ~ the shell won't expand",
        )),
        // A bare `.` is more often a filter (`jq .`) than a folder.
        '.' if piece.starts_with("./") || piece.starts_with("../") => {
            Some(Named::Relative(piece.to_owned()))
        }
        _ => None,
    }
}

/// The paths a word names: the whole word, or each part of it split at `=`, `,` and `:`
/// (`--config=~/x`, `PYTHONPATH=~/a:~/b`), never inside a URL.
fn paths_in(text: &str) -> Vec<Named> {
    if text.contains("://") {
        return Vec::new();
    }
    let whole = named(text);
    if let Some(n @ (Named::At(_) | Named::Relative(_))) = whole {
        return vec![n];
    }
    let parts: Vec<Named> = if text.contains(['=', ',', ':']) {
        text.split(['=', ',', ':']).filter_map(named).collect()
    } else {
        Vec::new()
    };
    if !parts.is_empty() {
        return parts;
    }
    if whole.is_some() {
        return whole.into_iter().collect();
    }
    // A quoted string of several words (`sh -c "python3 ~/x.py"`) may name paths inside;
    // they can't be resolved word by word.
    let inside = text.contains([' ', '\t'])
        && text
            .split_whitespace()
            .any(|w| w.starts_with(['/', HOME, '~']) || w.starts_with("./"));
    if inside {
        return vec![Named::Unsure(shown(text), "paths inside a quoted string")];
    }
    Vec::new()
}

// ---------------------------------------------------------------- programs

/// How an interpreter takes a script: the subcommand it needs first (`uv run`), the
/// options it may have before the script that take no value, and those that take one.
struct Interpreter {
    sub: Option<&'static [&'static str]>,
    flags: &'static [&'static str],
    valued: &'static [&'static str],
}

/// The interpreter named by a word's last `/`-part, if it is one.
fn interpreter(base: &str) -> Option<Interpreter> {
    const PYTHON: &[&str] = &["-u", "-B", "-I", "-E", "-s", "-S", "-O", "-OO", "-q"];
    const SHELL: &[&str] = &["-e", "-u", "-x", "-eu", "-ue", "-ex", "-xe", "-eux", "-l"];
    const NODE: &[&str] = &["--no-warnings", "--enable-source-maps"];
    const DENO: &[&str] = &[
        "-A",
        "-q",
        "--quiet",
        "--allow-all",
        "--allow-read",
        "--allow-env",
        "--allow-run",
        "--allow-net",
        "--allow-write",
        "--no-prompt",
    ];
    const UV: &[&str] = &[
        "--script",
        "-q",
        "--quiet",
        "--no-project",
        "--isolated",
        "--frozen",
        "--offline",
    ];
    const RUN: &[&str] = &["run"];
    let python = base == "python"
        || base
            .strip_prefix("python")
            .is_some_and(|v| !v.is_empty() && v.chars().all(|c| c.is_ascii_digit() || c == '.'));
    let (sub, flags, valued): (
        Option<&'static [&'static str]>,
        &'static [&'static str],
        &'static [&'static str],
    ) = match base {
        _ if python => (None, PYTHON, &["-W", "-X"]),
        "sh" | "bash" | "zsh" | "dash" | "ksh" => (None, SHELL, &[]),
        "node" => (None, NODE, &[]),
        "ruby" | "perl" => (None, &["-w"], &[]),
        "deno" => (Some(RUN), DENO, &[]),
        "uv" => (Some(RUN), UV, &["--with", "--python", "-p"]),
        // `bun run x.ts` and `bun x.ts` both run the file.
        "bun" => (None, &["run"], &[]),
        _ => return None,
    };
    Some(Interpreter { sub, flags, valued })
}

/// Where programs that come with the system live: such a program isn't a script to carry,
/// and an interpreter there isn't a local path.
const SYSTEM: [&str; 4] = ["/usr/", "/bin/", "/sbin/", "/opt/"];

fn system_path(text: &str) -> bool {
    SYSTEM.iter().any(|p| text.starts_with(p))
}

fn last_part(text: &str) -> &str {
    text.rsplit('/').next().unwrap_or(text)
}

fn is_assignment(text: &str) -> bool {
    text.split_once('=').is_some_and(|(name, _)| {
        !name.is_empty()
            && !name.starts_with(|c: char| c.is_ascii_digit())
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

/// What a redirection does with the word after it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Redirect {
    /// `>`, `>>`, `2>`, `&>`: a file the line writes, which needn't exist yet.
    Out,
    /// `<`: a file the line reads.
    In,
    /// `<<<`: a string, though it may name a path.
    Here,
}

/// The kind of a redirection operator (after any descriptor digits), if it is one whose
/// target is the next word.
fn redirect(op: &str) -> Option<Redirect> {
    match op.trim_start_matches(|c: char| c.is_ascii_digit()) {
        ">" | ">>" | ">|" | "&>" | "&>>" | ">&" => Some(Redirect::Out),
        "<" | "<&" => Some(Redirect::In),
        "<<<" => Some(Redirect::Here),
        _ => None,
    }
}

/// Whether a redirection and its target are harmless: to `/dev/null`, or `2>&1`.
fn harmless_redirect(op: &str, next: Option<&Tok>) -> bool {
    if let ("&>" | "&>>", Some(Tok::Word(w))) = (op, next) {
        return w.text == "/dev/null";
    }
    let fd = op.trim_end_matches(['>', '&']);
    if !fd.chars().all(|c| c.is_ascii_digit()) || fd.len() > 1 {
        return false;
    }
    let kind = &op[fd.len()..];
    match (kind, next) {
        (">" | ">>", Some(Tok::Word(w))) => w.text == "/dev/null",
        (">&", Some(Tok::Word(w))) => {
            w.text.len() == 1 && w.text.bytes().all(|b| b.is_ascii_digit())
        }
        _ => false,
    }
}

/// What a reading has found so far.
struct Reader<'a> {
    words: Vec<&'a Word>,
    out: CommandLine,
}

impl Reader<'_> {
    fn note(&mut self, why: String) {
        if self.out.unclear.is_none() {
            self.out.unclear = Some(why);
        }
    }

    fn add(&mut self, named: Named) {
        let shown = match named {
            Named::At(p) => {
                let shown = p.shown();
                if !self.out.also_at.contains(&p) {
                    self.out.also_at.push(p);
                }
                shown
            }
            Named::Relative(p) => {
                self.note(format!("{p} is relative to wherever the agent runs"));
                p
            }
            Named::Unsure(p, why) => {
                self.note(format!("{why} ({p})"));
                p
            }
        };
        if !self.out.also.contains(&shown) {
            self.out.also.push(shown);
        }
    }

    /// The paths named by the words from `from` on.
    fn args(&mut self, from: usize) {
        for k in from..self.words.len() {
            let w = self.words[k];
            if w.subst {
                self.note("a command inside the command".to_owned());
            }
            for n in paths_in(&w.text) {
                self.add(n);
            }
            if w.glob && w.text.contains(['/', HOME]) {
                self.note(format!("a pattern ({})", shown(&w.text)));
            }
        }
    }

    /// Skips `NAME=value` words (noting the paths in them) and `env`/`exec` before the
    /// program; returns the program's word.
    fn prefix(&mut self) -> usize {
        let mut at = 0;
        loop {
            while self.words.get(at).is_some_and(|w| is_assignment(&w.text)) {
                let value = self.words[at].text.split_once('=').map_or("", |(_, v)| v);
                for n in paths_in(value) {
                    self.add(n);
                }
                at += 1;
            }
            let Some(w) = self.words.get(at) else {
                return at;
            };
            let base = last_part(&w.text);
            let named_so = w.text == base || system_path(&w.text);
            if !named_so
                || !matches!(
                    base,
                    "env" | "exec" | "command" | "nohup" | "nice" | "timeout"
                )
            {
                return at;
            }
            at += 1;
            at = match base {
                "nice" => self.nice(at),
                "timeout" => self.timeout(at),
                _ => at,
            };
            if self.words.get(at).is_some_and(|w| w.text.starts_with('-')) {
                self.note(format!("an option to {base}"));
                return at;
            }
        }
    }

    /// Past `nice`'s `-n N` or `-N`.
    fn nice(&self, at: usize) -> usize {
        match self.words.get(at).map(|w| w.text.as_str()) {
            Some("-n") => at + 2,
            Some(t)
                if t.len() > 1
                    && t.starts_with('-')
                    && t[1..].bytes().all(|b| b.is_ascii_digit()) =>
            {
                at + 1
            }
            _ => at,
        }
    }

    /// Past `timeout`'s options and its duration (`timeout -k 5 10 cmd`).
    fn timeout(&mut self, mut at: usize) -> usize {
        loop {
            match self.words.get(at).map(|w| w.text.as_str()) {
                Some("-s" | "-k" | "--signal" | "--kill-after") => at += 2,
                Some("--foreground" | "--preserve-status" | "-v" | "--verbose") => at += 1,
                Some(t) if t.starts_with("--signal=") || t.starts_with("--kill-after=") => at += 1,
                _ => break,
            }
        }
        let duration = |t: &str| {
            let n = t.trim_end_matches(['s', 'm', 'h', 'd']);
            !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit() || b == b'.')
        };
        if self.words.get(at).is_some_and(|w| duration(&w.text)) {
            at + 1
        } else {
            self.note("timeout without a duration Mixtape can read".to_owned());
            at
        }
    }

    /// After an interpreter at `at`: the script's word if it names one, and where its
    /// arguments start.
    fn interpreted(&mut self, at: usize, how: &Interpreter) -> (Option<usize>, usize) {
        let mut j = at + 1;
        if let Some(sub) = how.sub {
            if !self
                .words
                .get(j)
                .is_some_and(|w| sub.contains(&w.text.as_str()))
            {
                // `uv pip ...`, `deno fmt ...`: not running a file.
                return (None, j);
            }
            j += 1;
        }
        while let Some(w) = self.words.get(j) {
            if how.flags.contains(&w.text.as_str()) {
                j += 1;
            } else if how.valued.contains(&w.text.as_str()) {
                // `-W ignore`, `--with requests`: a value that may itself name a path.
                if let Some(v) = self.words.get(j + 1) {
                    for n in paths_in(&v.text) {
                        self.add(n);
                    }
                }
                j += 2;
            } else {
                break;
            }
        }
        let Some(w) = self.words.get(j) else {
            return (None, j);
        };
        match named(&w.text) {
            Some(Named::At(_)) => return (Some(j), j + 1),
            Some(Named::Relative(p)) => {
                self.note(format!("{p} is relative to wherever the agent runs"));
            }
            Some(Named::Unsure(p, why)) => self.note(format!("{why} ({p})")),
            None if w.text.starts_with('-') => {
                // `python3 -m x`, `node -e '...'`: fine while no path is named.
                self.unknown_option(j);
            }
            None if w.text.contains(['/', '.']) => {
                let p = shown(&w.text);
                self.note(format!("{p} is relative to wherever the agent runs"));
            }
            None => {}
        }
        (None, j)
    }

    /// An option this reader doesn't know matters only once a path follows it.
    fn unknown_option(&mut self, j: usize) {
        let named_after = self.words[j..]
            .iter()
            .any(|w| !paths_in(&w.text).is_empty());
        if named_after {
            let o = shown(&self.words[j].text);
            self.note(format!("an option Mixtape doesn't know ({o})"));
        }
    }

    /// Who runs, from the program's word at `at`: the script's word if a file is run, by
    /// an interpreter or not, and where its arguments start.
    fn program(&mut self, at: usize) -> (Option<usize>, bool, usize) {
        let program = self.words[at];
        if program.subst || program.text.starts_with(VAR) {
            self.note(format!(
                "the program is a variable ({})",
                shown(&program.text)
            ));
            return (None, false, at + 1);
        }
        if let Some(how) = interpreter(last_part(&program.text)) {
            // An interpreter outside the system's folders (`~/.local/bin/uv`, a venv) is
            // itself a local path.
            if !system_path(&program.text)
                && let Some(n @ Named::At(_)) = named(&program.text)
            {
                self.add(n);
            }
            let (script, args) = self.interpreted(at, &how);
            return (script, true, args);
        }
        if system_path(&program.text) {
            // `/usr/bin/jq`: a program that comes with the system, not a script to carry.
            return (None, false, at + 1);
        }
        match named(&program.text) {
            Some(Named::At(_)) => return (Some(at), false, at + 1),
            Some(Named::Relative(p)) => {
                self.note(format!("{p} is relative to wherever the agent runs"));
            }
            Some(Named::Unsure(p, why)) => self.note(format!("{why} ({p})")),
            None if program.text.contains('/') => {
                let p = shown(&program.text);
                self.note(format!("{p} is relative to wherever the agent runs"));
            }
            None => {}
        }
        (None, false, at + 1)
    }
}

/// Reads one command line. See the module's notes for what counts as unclear.
#[must_use]
pub fn read(command: &str) -> CommandLine {
    let toks = match lex(command) {
        Ok(t) => t,
        Err(why) => {
            return CommandLine {
                unclear: Some(why.to_owned()),
                ..CommandLine::default()
            };
        }
    };
    // Simple commands: the words between operators (harmless redirects aside).
    let mut joined = false;
    let mut heredoc = false;
    let mut simple: Vec<Vec<&Word>> = vec![Vec::new()];
    let mut targets: Vec<(Redirect, &Word)> = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        match &toks[i] {
            Tok::Word(w) => simple.last_mut().unwrap_or_else(|| unreachable!()).push(w),
            Tok::Op(op) if harmless_redirect(op, toks.get(i + 1)) => i += 1,
            Tok::Op(op) => {
                // The word after a redirection is its target, never a program.
                if let (Some(kind), Some(Tok::Word(w))) = (redirect(op), toks.get(i + 1)) {
                    targets.push((kind, w));
                    i += 1;
                } else if matches!(
                    op.trim_start_matches(|c: char| c.is_ascii_digit()),
                    "<<" | "<<-"
                ) {
                    heredoc = true;
                    i += 1;
                } else {
                    joined = true;
                    simple.push(Vec::new());
                }
            }
        }
        i += 1;
    }
    let mut out = CommandLine::default();
    for words in simple.into_iter().filter(|w| !w.is_empty()) {
        let mut r = Reader { words, out };
        r.simple();
        out = r.out;
    }
    let mut r = Reader {
        words: Vec::new(),
        out,
    };
    if heredoc {
        r.note("a here-document (<<EOF), whose lines a one-line command can't hold".to_owned());
    }
    for (kind, w) in targets {
        r.target(kind, w);
    }
    let mut out = r.out;
    if joined && (!out.scripts.is_empty() || !out.also.is_empty()) && out.unclear.is_none() {
        out.unclear = Some("it joins commands (|, &&, ;)".to_owned());
    }
    out
}

impl Reader<'_> {
    /// Records a redirection's target: a path the line names, never a program. A file it
    /// reads must be there; one it writes, or a string, needn't be.
    fn target(&mut self, kind: Redirect, w: &Word) {
        if w.subst {
            self.note("a command inside the command".to_owned());
        }
        for n in paths_in(&w.text) {
            match (kind, n) {
                (Redirect::Out | Redirect::Here, Named::At(p)) => {
                    let shown = p.shown();
                    if !self.out.also.contains(&shown) {
                        self.out.also.push(shown);
                    }
                }
                (_, n) => self.add(n),
            }
        }
    }

    /// Reads one simple command into `out`.
    fn simple(&mut self) {
        let at = self.prefix();
        let (script_at, by_interpreter, args_from) = if at < self.words.len() {
            self.program(at)
        } else {
            (None, false, at)
        };
        if let Some(k) = script_at {
            let w = self.words[k];
            if w.glob {
                // A pattern isn't a file Mixtape can carry or look for: named, and unclear.
                self.note(format!("a pattern ({})", shown(&w.text)));
                for n in paths_in(&w.text) {
                    self.add(n);
                }
            } else if let Some(Named::At(path)) = named(&w.text) {
                self.out.scripts.push(Script {
                    path,
                    interpreter: by_interpreter,
                    span: w.span.clone(),
                });
            }
        }
        self.args(args_from);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One line per shape: `command ⟹ script ; other paths ; ok|unclear`, where the
    /// script is `by:<path>` (an interpreter runs it), `run:<path>` (it runs itself) or `-`.
    const SHAPES: &str = r#"
python3 ~/.claude/hooks/no-worktrees-in-projects.py ⟹ by:~/.claude/hooks/no-worktrees-in-projects.py ; - ; ok
bash ~/.claude/hooks/app-store-compliance-guard.sh ⟹ by:~/.claude/hooks/app-store-compliance-guard.sh ; - ; ok
python3 "$HOME/.claude/hooks/a b.py" --flag='x' ⟹ by:~/.claude/hooks/a b.py ; - ; ok
python3 "${HOME}"/x.py ⟹ by:~/x.py ; - ; ok
~/.claude/hooks/guard.sh ⟹ run:~/.claude/hooks/guard.sh ; - ; ok
/home/u/bin/guard ⟹ run:/home/u/bin/guard ; - ; ok
FOO=1 python3 ~/x.py ⟹ by:~/x.py ; - ; ok
env FOO=1 BAR=2 python3 -u ~/x.py ⟹ by:~/x.py ; - ; ok
PYTHONPATH=~/lib python3 ~/x.py ⟹ by:~/x.py ; ~/lib ; ok
uv run ~/hooks/x.py ⟹ by:~/hooks/x.py ; - ; ok
uv run --script ~/hooks/x.py --verbose ⟹ by:~/hooks/x.py ; - ; ok
/usr/bin/python3 ~/x.py ⟹ by:~/x.py ; - ; ok
deno run -A ~/x.ts ⟹ by:~/x.ts ; - ; ok
bun run ~/x.ts ⟹ by:~/x.ts ; - ; ok
node ~/x.js 2>/dev/null ⟹ by:~/x.js ; - ; ok
python3 ~/x.py >/dev/null 2>&1 ⟹ by:~/x.py ; - ; ok
exec python3 ~/x.py ⟹ by:~/x.py ; - ; ok
python3 ~/x.py --config ~/.config/x.json ⟹ by:~/x.py ; ~/.config/x.json ; ok
python3 ~/x.py --config=$HOME/.config/x.json ⟹ by:~/x.py ; ~/.config/x.json ; ok
python3 ~/x.py --log /tmp/x.log ⟹ by:~/x.py ; /tmp/x.log ; ok
python3 ~/x.py --url https://example.com/a/b ⟹ by:~/x.py ; - ; ok
python3 ~/x.py --root "$HOME" ⟹ by:~/x.py ; ~ ; ok
python3 "$(dirname "$0")/x.py" ⟹ by:x.py ; - ; ok
echo done ⟹ - ; - ; ok
jq -r .tool_input.command ⟹ - ; - ; ok
echo '{"ok":true}' && exit 0 ⟹ - ; - ; ok
python3 -c 'print(1)' ⟹ - ; - ; ok
python3 ~/x.py | tee ~/log ⟹ by:~/x.py ; ~/log ; unclear
cd ~/proj && make ⟹ - ; ~/proj ; unclear
python3 ~/x.py; echo done ⟹ by:~/x.py ; - ; unclear
python3 x.py ⟹ - ; - ; unclear
./guard.sh ⟹ - ; - ; unclear
python3 "~/x.py" ⟹ - ; ~/x.py ; unclear
python3 ~/x.py --config=~/c.json ⟹ by:~/x.py ; ~/c.json ; unclear
python3 $HOOKS/x.py ⟹ - ; $…/x.py ; unclear
$CLAUDE_PROJECT_DIR/.claude/hooks/x.sh ⟹ - ; - ; unclear
python3 ~/hooks/*.py ⟹ - ; ~/hooks/*.py ; unclear
python3 ~/x.py $(cat ~/y) ⟹ by:~/x.py ; ~/y ; unclear
python3 ~/../etc/x.py ⟹ - ; ~/../etc/x.py ; unclear
sh -c "python3 ~/x.py" ⟹ - ; python3 ~/x.py ; unclear
python3 -X dev ~/x.py ⟹ by:~/x.py ; - ; ok
python3 -W ignore ~/.claude/hooks/x.py ⟹ by:~/.claude/hooks/x.py ; - ; ok
uv run --with requests ~/.claude/hooks/x.py ⟹ by:~/.claude/hooks/x.py ; - ; ok
timeout 10 python3 ~/.claude/hooks/x.py ⟹ by:~/.claude/hooks/x.py ; - ; ok
timeout -k 5 10s python3 ~/x.py ⟹ by:~/x.py ; - ; ok
timeout python3 ~/x.py ⟹ by:~/x.py ; - ; unclear
command python3 ~/.claude/hooks/x.py ⟹ by:~/.claude/hooks/x.py ; - ; ok
nohup nice -n 5 python3 ~/x.py ⟹ by:~/x.py ; - ; ok
python3 -Z ~/x.py ⟹ - ; ~/x.py ; unclear
jq -c . | python3 ~/.claude/hooks/x.py ⟹ by:~/.claude/hooks/x.py ; - ; unclear
python3 ~/a.py && python3 ~/b.py ⟹ by:~/a.py, by:~/b.py ; - ; unclear
cd ~/.claude/hooks && python3 x.py ⟹ - ; ~/.claude/hooks ; unclear
echo $é ⟹ - ; - ; ok
python3 ~/x.py "price: $€" ⟹ by:~/x.py ; - ; ok
/home/u/.venv/bin/python ~/x.py ⟹ by:~/x.py ; /home/u/.venv/bin/python ; ok
~/.venv/bin/python ~/x.py ⟹ by:~/x.py ; ~/.venv/bin/python ; ok
/usr/bin/jq -r . ⟹ - ; - ; ok
/opt/tool/bin/guard ⟹ - ; - ; ok
python3 ~/x.py >> ~/.claude/hook.log ⟹ by:~/x.py ; ~/.claude/hook.log ; ok
python3 "$(dirname "$0")/x.py" 2>>~/.claude/hook.err ⟹ by:x.py ; ~/.claude/hook.err ; ok
python3 ~/x.py < ~/.claude/in.json ⟹ by:~/x.py ; ~/.claude/in.json ; ok
python3 ~/x.py &>/dev/null ⟹ by:~/x.py ; - ; ok
python3 ~/x.py <<< '{}' ⟹ by:~/x.py ; - ; ok
python3 ~/x.py <<<~/in.json ⟹ by:~/x.py ; ~/in.json ; ok
python3 ~/x.py 2>&1 | tee ~/log ⟹ by:~/x.py ; ~/log ; unclear
python3 ~/x.py <<EOF ⟹ by:~/x.py ; - ; unclear
python3 'unclosed ⟹ - ; - ; unclear
"#;

    #[test]
    fn real_shapes_read_as_sh_would() {
        for row in SHAPES.lines().filter(|l| !l.is_empty()) {
            let (command, want) = row.split_once(" ⟹ ").unwrap();
            let want: Vec<&str> = want.split(" ; ").collect();
            let got = read(command);
            let script = if got.scripts.is_empty() {
                "-".to_owned()
            } else {
                got.scripts
                    .iter()
                    .map(|s| {
                        let how = if s.interpreter { "by" } else { "run" };
                        format!("{how}:{}", s.path.shown())
                    })
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            let also = if got.also.is_empty() {
                "-".to_owned()
            } else {
                got.also.join(", ")
            };
            let unclear = if got.unclear.is_some() {
                "unclear"
            } else {
                "ok"
            };
            assert_eq!(
                [script.as_str(), also.as_str(), unclear],
                [want[0], want[1], want[2]],
                "{command}: {got:?}"
            );
        }
    }

    /// Whatever text a hook's command holds, reading it never panics.
    #[test]
    fn any_text_reads_without_a_panic() {
        const PIECES: &[&str] = &[
            "$",
            "$(",
            "${",
            "}",
            "~",
            "~/",
            "\"",
            "'",
            "\\",
            "`",
            "|",
            "&",
            ";",
            "<",
            ">",
            "(",
            ")",
            " ",
            "\t",
            "\n",
            "=",
            ":",
            ",",
            "/",
            "*",
            "?",
            "[",
            "#",
            "é",
            "€",
            "𝄞",
            "\u{1}",
            "\u{2}",
            "\u{3}",
            "python3",
            "HOME",
            "$HOME",
            "\"$(dirname \"$0\")/",
            "x.py",
            "-W",
            "timeout",
            "10",
            "env",
            "nice",
            "-n",
            "uv",
            "run",
            "2>&1",
            "/dev/null",
            "ä",
            "中",
            "\u{200f}",
            "\u{0}",
        ];
        let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for _ in 0..20_000 {
            let len = next() % 12;
            let mut line = String::new();
            for _ in 0..len {
                let k = usize::try_from(next() % PIECES.len() as u64).unwrap_or(0);
                line.push_str(PIECES[k]);
            }
            let got = read(&line);
            for s in &got.scripts {
                assert!(line.get(s.span.clone()).is_some(), "{line:?}");
            }
            let _ = got.script().map(|_| got.rewrite(&line, "x.py"));
        }
        // Every char after `$`, one by one.
        for c in (0..0x11_0000u32).step_by(97).filter_map(char::from_u32) {
            let _ = read(&format!("echo ${c} \"${c}\""));
        }
    }

    /// A file a line writes needn't be on a machine; one it reads must.
    #[test]
    fn a_redirect_target_is_a_path_not_a_program() {
        let out = read("python3 ~/x.py >> ~/.claude/hook.log");
        assert_eq!(out.scripts.len(), 1);
        assert_eq!(out.also, vec!["~/.claude/hook.log".to_owned()]);
        assert!(out.also_at.is_empty(), "a log needn't exist: {out:?}");
        let inp = read("python3 ~/x.py < ~/.claude/in.json");
        assert_eq!(inp.also_at, vec![PathAt::Home(".claude/in.json".into())]);
        let doc = read("python3 ~/x.py <<-'EOF'");
        assert!(
            doc.unclear
                .as_deref()
                .is_some_and(|w| w.contains("here-document")),
            "{doc:?}"
        );
        let null = read("python3 ~/x.py &>/dev/null");
        assert!(null.also.is_empty() && null.unclear.is_none(), "{null:?}");
    }

    #[test]
    fn a_script_is_rewritten_to_its_copy_in_the_folder() {
        let c = "FOO=1 python3 \"$HOME/.claude/hooks/a b.py\" --x 2>/dev/null";
        let got = read(c).rewrite(c, "a-b.py").unwrap();
        assert_eq!(
            got,
            "FOO=1 python3 \"$(dirname \"$0\")/a-b.py\" --x 2>/dev/null"
        );
        let again = read(&got);
        assert_eq!(again.script().unwrap().path, PathAt::Own("a-b.py".into()));
        assert!(again.unclear.is_none() && again.also.is_empty());
        assert!(read(c).rewrite(c, "../x").is_none());
    }

    #[test]
    fn only_a_one_line_wrapper_has_a_wrapper_line() {
        let w = "#!/bin/sh\n# Brought into Mixtape from ~/.claude/settings.json (PreToolUse).\npython3 ~/.claude/hooks/x.py\n";
        assert_eq!(wrapper_line(w), Some("python3 ~/.claude/hooks/x.py"));
        assert_eq!(wrapper_line("#!/bin/sh\nexit 0\n"), Some("exit 0"));
        assert_eq!(wrapper_line("#!/bin/sh\nset -e\nexit 0\n"), None);
        assert_eq!(wrapper_line("#!/usr/bin/env python3\nprint(1)\n"), None);
        assert_eq!(wrapper_line("#!/bin/sh\npython3 \\\n  x.py\n"), None);
        assert_eq!(wrapper_line(""), None);
    }

    #[test]
    fn outside_lists_the_script_then_other_paths() {
        let c = read("python3 ~/x.py --config ~/c.json");
        assert_eq!(
            c.outside(),
            vec!["~/x.py".to_owned(), "~/c.json".to_owned()]
        );
        let own = read("python3 \"$(dirname \"$0\")/x.py\" ~/c.json");
        assert_eq!(own.outside(), vec!["~/c.json".to_owned()]);
    }
}
