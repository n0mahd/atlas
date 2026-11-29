//! Reading a hook's command line: which file it runs and which other local paths it names
//! (decision "A hook brought into Atlas carries its script").
//!
//! A harness runs a hook's command with `sh -c`, so the words are read as `sh` would read
//! them: quotes, `\`, `~/` at the start of a word, `$HOME`. Anything this reader can't be
//! sure of (other variables, globs, command substitution, joined commands once a path is
//! involved, a relative path, an option it doesn't know) is reported as [`CommandLine::unclear`]
//! and never guessed at: such a hook is not carried to other machines.

use std::fmt::Write as _;
use std::ops::Range;

/// How a script brought into a hook's folder is called from `run.sh`: by a path relative
/// to `run.sh` itself, so it works wherever Atlas's copy sits.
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
    /// The local file it runs, when it runs one.
    pub script: Option<Script>,
    /// Other local paths it names, as shown (`~/x`, `/x`, `./x`), in order. Collected even
    /// when the line is unclear, so a check page can list them.
    pub also: Vec<String>,
    /// Why the line can't be read with confidence.
    pub unclear: Option<String>,
}

impl CommandLine {
    /// Every local path outside the hook's own folder the line names: the script first.
    #[must_use]
    pub fn outside(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .script
            .iter()
            .filter(|s| !matches!(s.path, PathAt::Own(_)))
            .map(|s| s.path.shown())
            .collect();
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
        let s = self.script.as_ref()?;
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
    i + 1 + name.max(usize::from(!rest.is_empty()))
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
        '.' if piece == "."
            || piece == ".."
            || piece.starts_with("./")
            || piece.starts_with("../") =>
        {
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

/// An interpreter's name (from a word's last `/`-part), its subcommand if it needs one,
/// and the options it may have before the script that take no value.
fn interpreter(base: &str) -> Option<(Option<&'static [&'static str]>, &'static [&'static str])> {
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
    Some(match base {
        _ if python => (None, PYTHON),
        "sh" | "bash" | "zsh" | "dash" | "ksh" => (None, SHELL),
        "node" => (None, NODE),
        "ruby" | "perl" => (None, &["-w"]),
        "deno" => (Some(RUN), DENO),
        "uv" => (Some(RUN), UV),
        // `bun run x.ts` and `bun x.ts` both run the file.
        "bun" => (None, &["run"]),
        _ => return None,
    })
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

/// Whether a redirection and its target are harmless: to `/dev/null`, or `2>&1`.
fn harmless_redirect(op: &str, next: Option<&Tok>) -> bool {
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
            Named::At(p) => p.shown(),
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
            let named_so = w.text == base || w.text.starts_with('/');
            if !(named_so && matches!(base, "env" | "exec")) {
                return at;
            }
            at += 1;
            if self.words.get(at).is_some_and(|w| w.text.starts_with('-')) {
                self.note(format!("an option to {base}"));
                return at;
            }
        }
    }

    /// After an interpreter at `at`: the script's word if it names one, and where its
    /// arguments start.
    fn interpreted(
        &mut self,
        at: usize,
        sub: Option<&[&str]>,
        flags: &[&str],
    ) -> (Option<usize>, usize) {
        let mut j = at + 1;
        if let Some(sub) = sub {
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
        while self
            .words
            .get(j)
            .is_some_and(|w| flags.contains(&w.text.as_str()))
        {
            j += 1;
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
            self.note(format!("an option Atlas doesn't know ({o})"));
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
        if let Some((sub, flags)) = interpreter(last_part(&program.text)) {
            // An interpreter in the home (`~/.local/bin/uv`) is itself a local path.
            if let Some(Named::At(p @ PathAt::Home(_))) = named(&program.text) {
                self.out.also.push(p.shown());
            }
            let (script, args) = self.interpreted(at, sub, flags);
            return (script, true, args);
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
    let mut joined = false;
    let mut words: Vec<&Word> = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        match &toks[i] {
            Tok::Word(w) => words.push(w),
            Tok::Op(op) if harmless_redirect(op, toks.get(i + 1)) => i += 1,
            Tok::Op(_) => joined = true,
        }
        i += 1;
    }
    let mut r = Reader {
        words,
        out: CommandLine::default(),
    };
    let at = r.prefix();
    let (script_at, by_interpreter, args_from) = if at < r.words.len() {
        r.program(at)
    } else {
        (None, false, at)
    };
    if let Some(k) = script_at {
        let w = r.words[k];
        if w.glob {
            r.note(format!("a pattern ({})", shown(&w.text)));
        } else if let Some(Named::At(path)) = named(&w.text) {
            r.out.script = Some(Script {
                path,
                interpreter: by_interpreter,
                span: w.span.clone(),
            });
        }
    }
    r.args(args_from);
    if joined && (r.out.script.is_some() || !r.out.also.is_empty()) {
        r.note("it joins commands (|, &&, ;)".to_owned());
    }
    r.out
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
python3 ~/hooks/*.py ⟹ - ; - ; unclear
python3 ~/x.py $(cat ~/y) ⟹ by:~/x.py ; ~/y ; unclear
python3 ~/../etc/x.py ⟹ - ; ~/../etc/x.py ; unclear
sh -c "python3 ~/x.py" ⟹ - ; python3 ~/x.py ; unclear
python3 -X dev ~/x.py ⟹ - ; ~/x.py ; unclear
python3 'unclosed ⟹ - ; - ; unclear
"#;

    #[test]
    fn real_shapes_read_as_sh_would() {
        for row in SHAPES.lines().filter(|l| !l.is_empty()) {
            let (command, want) = row.split_once(" ⟹ ").unwrap();
            let want: Vec<&str> = want.split(" ; ").collect();
            let got = read(command);
            let script = got.script.as_ref().map_or_else(
                || "-".to_owned(),
                |s| {
                    let how = if s.interpreter { "by" } else { "run" };
                    format!("{how}:{}", s.path.shown())
                },
            );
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

    #[test]
    fn a_script_is_rewritten_to_its_copy_in_the_folder() {
        let c = "FOO=1 python3 \"$HOME/.claude/hooks/a b.py\" --x 2>/dev/null";
        let got = read(c).rewrite(c, "a-b.py").unwrap();
        assert_eq!(
            got,
            "FOO=1 python3 \"$(dirname \"$0\")/a-b.py\" --x 2>/dev/null"
        );
        let again = read(&got);
        assert_eq!(again.script.unwrap().path, PathAt::Own("a-b.py".into()));
        assert!(again.unclear.is_none() && again.also.is_empty());
        assert!(read(c).rewrite(c, "../x").is_none());
    }

    #[test]
    fn only_a_one_line_wrapper_has_a_wrapper_line() {
        let w = "#!/bin/sh\n# Brought into Atlas from ~/.claude/settings.json (PreToolUse).\npython3 ~/.claude/hooks/x.py\n";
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
