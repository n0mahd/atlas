//! `mixtape-hub keystore …`: keys and their offline backup, from a shell on the hub.
//!
//! Keys and passphrases are read from the terminal without echo, or as one line of
//! standard input when it isn't a terminal (scripts, tests). They are never taken as
//! arguments, which other users could see in the process list.

use std::io::{BufRead as _, IsTerminal as _, Write as _};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::Path;

use mixtape_keystore::{BackupTo, Keystore, RestoreWith, Secret};

pub const USAGE: &str = "       mixtape-hub keystore list              the names of the stored MCP keys
       mixtape-hub keystore set <name>        store or replace a key (typed, never shown)
       mixtape-hub keystore remove <name>     delete a key
       mixtape-hub keystore export <file> [--to <age1…>]
                                            back up every key, encrypted to a passphrase or an age recipient
       mixtape-hub keystore restore <file> [--identity <file>]
                                            put the keys from a backup into this hub's keystore";

/// One line from the terminal without echo, or from standard input.
fn read_secret(prompt: &str) -> Result<Secret<String>, String> {
    if std::io::stdin().is_terminal() {
        rpassword::prompt_password(prompt)
            .map(Secret::new)
            .map_err(|e| format!("couldn't read from the terminal: {e}"))
    } else {
        let mut line = String::with_capacity(1024);
        std::io::stdin()
            .lock()
            .read_line(&mut line)
            .map_err(|e| format!("couldn't read standard input: {e}"))?;
        let end = line.trim_end_matches(['\n', '\r']).len();
        line.truncate(end);
        Ok(Secret::new(line))
    }
}

/// A new backup passphrase, asked twice on a terminal.
fn new_passphrase() -> Result<Secret<String>, String> {
    let first = read_secret("Backup passphrase: ")?;
    if std::io::stdin().is_terminal() {
        let again = read_secret("Again: ")?;
        if first.expose() != again.expose() {
            return Err("the passphrases differ; nothing was written".to_owned());
        }
    }
    Ok(first)
}

fn flag<'a>(args: &'a [String], name: &str) -> Result<Option<&'a str>, String> {
    match args {
        [] => Ok(None),
        [f, v] if f == name => Ok(Some(v)),
        _ => Err(format!("expected {name} <value> or nothing\n{USAGE}")),
    }
}

/// Runs `mixtape-hub keystore <args>` against the hub's state folder.
///
/// # Errors
/// A sentence for the owner.
pub fn run(state_dir: &Path, args: &[String]) -> Result<(), String> {
    let ks = Keystore::open(state_dir).map_err(|e| e.to_string())?;
    match args {
        [cmd] if cmd == "list" => {
            for name in ks.names().map_err(|e| e.to_string())? {
                println!("{name}");
            }
        }
        [cmd, name] if cmd == "set" => {
            if !mixtape_keystore::valid_name(name) {
                return Err(mixtape_keystore::KeystoreError::BadName.to_string());
            }
            let value = read_secret(&format!("Key for {name}: "))?;
            let replaced = ks.has(name);
            ks.set(name, &value).map_err(|e| e.to_string())?;
            println!(
                "{} {name}. It is never shown again.",
                if replaced { "Replaced" } else { "Stored" }
            );
        }
        [cmd, name] if cmd == "remove" => {
            if ks.remove(name).map_err(|e| e.to_string())? {
                println!("Removed {name}.");
            } else {
                return Err(format!("there is no key named {name}"));
            }
        }
        [cmd, file, rest @ ..] if cmd == "export" => {
            let to = match flag(rest, "--to")? {
                Some(r) => BackupTo::Recipient(r.to_owned()),
                None => BackupTo::Passphrase(new_passphrase()?),
            };
            let (bundle, count) = ks.export(&to).map_err(|e| e.to_string())?;
            let mut f = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(file)
                .map_err(|e| format!("can't create {file} (it must not exist yet): {e}"))?;
            f.write_all(&bundle)
                .and_then(|()| f.sync_all())
                .map_err(|e| format!("can't write {file}: {e}"))?;
            println!(
                "Wrote {count} key{} to {file}, encrypted. Keep it off this machine.",
                if count == 1 { "" } else { "s" }
            );
        }
        [cmd, file, rest @ ..] if cmd == "restore" => {
            let with = match flag(rest, "--identity")? {
                Some(path) => RestoreWith::Identity(Secret::new(
                    std::fs::read_to_string(path).map_err(|e| format!("can't read {path}: {e}"))?,
                )),
                None => RestoreWith::Passphrase(read_secret("Backup passphrase: ")?),
            };
            let bundle = std::fs::read(file).map_err(|e| format!("can't read {file}: {e}"))?;
            let names = ks.restore(&bundle, &with).map_err(|e| e.to_string())?;
            println!(
                "Restored {} key{}: {}",
                names.len(),
                if names.len() == 1 { "" } else { "s" },
                names.join(", ")
            );
        }
        _ => return Err(format!("unknown keystore command\n{USAGE}")),
    }
    Ok(())
}
