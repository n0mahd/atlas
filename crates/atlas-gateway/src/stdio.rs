//! Hub-run servers (`kind = "hub"`): one long-lived stdio child per server, started with
//! its keys in its environment, bridged to the gateway's Streamable HTTP.
//!
//! The hub does the MCP handshake with the child itself, once, and answers each agent's
//! `initialize` from it; every other request gets a fresh id on the way in and its own
//! id back on the way out, so any number of agents share the one child. Requests the
//! child sends to the hub (sampling, roots) are refused, and its notifications dropped:
//! the bridge answers requests and nothing else.
//!
//! A child that exits is restarted after 1 s, doubling to at most 60 s, reset once one
//! has run a minute. The supervisor starts only the servers [`Supervisor::sync`] is
//! given, and `atlas-web` gives it only those in the latest signed update.
//!
//! Every child runs inside the walls of [`crate::sandbox`], or not at all. Stopping one
//! kills its whole sandbox: bubblewrap is the hub's child, and with `--die-with-parent`
//! and its own PID namespace every process inside, a daemon included, dies with it.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use atlas_keystore::Keystore;
use serde_json::Value;
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::sync::{mpsc, oneshot, watch};

use atlas_core::catalog::mcp_gateway::EnvValue;

use crate::sandbox::{Isolation, Walls};

/// What the hub runs for one `kind = "hub"` server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HubCommand {
    pub command: String,
    pub args: Vec<String>,
    pub env: BTreeMap<String, EnvValue>,
}

const HANDSHAKE_VERSION: &str = "2025-11-25";
const CALL_TIMEOUT: Duration = Duration::from_mins(5);
const MAX_LINE: usize = 16 * 1024 * 1024;

struct Call {
    msg: Value,
    reply: oneshot::Sender<Value>,
}

/// A running server, as the gateway sees it.
#[derive(Clone)]
pub struct Handle {
    calls: mpsc::Sender<Call>,
    /// The child's `initialize` result once its handshake is done.
    init: watch::Receiver<Option<Arc<Value>>>,
}

impl std::fmt::Debug for Handle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("stdio::Handle")
    }
}

impl Handle {
    /// The child's handshake result, waiting up to `wait` for it.
    pub async fn init(&self, wait: Duration) -> Option<Arc<Value>> {
        let mut rx = self.init.clone();
        let got = tokio::time::timeout(wait, rx.wait_for(Option::is_some)).await;
        got.ok()?.ok().and_then(|v| v.clone())
    }

    /// Sends one request and waits for its answer, which carries `msg`'s own id.
    pub async fn request(&self, msg: Value) -> Option<Value> {
        let (reply, rx) = oneshot::channel();
        self.calls.send(Call { msg, reply }).await.ok()?;
        tokio::time::timeout(CALL_TIMEOUT, rx).await.ok()?.ok()
    }
}

struct Running {
    config: HubCommand,
    handle: Handle,
    task: tokio::task::JoinHandle<()>,
}

/// Checks a command just before it starts: Err says why it may not run.
pub type Guard = Arc<dyn Fn(&HubCommand) -> Result<(), String> + Send + Sync>;

/// The hub-run children, by server name.
pub struct Supervisor {
    keystore: Keystore,
    home: PathBuf,
    /// `<state>/mcp-servers`: one folder per server, its own `home` and `work`.
    folders: PathBuf,
    running: std::sync::Mutex<HashMap<String, Running>>,
    guard: std::sync::Mutex<Option<Guard>>,
    walls: std::sync::Mutex<Arc<Walls>>,
}

/// What a supervised child is started with.
#[derive(Clone)]
struct Start {
    keystore: Keystore,
    home: PathBuf,
    /// This server's own folder.
    folder: PathBuf,
    guard: Option<Guard>,
    walls: Arc<Walls>,
}

impl std::fmt::Debug for Supervisor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Supervisor")
    }
}

impl Supervisor {
    /// Children start walled off as [`Supervisor::set_walls`] says; until then, none does.
    /// Each has a folder of its own under `state_dir`.
    #[must_use]
    pub fn new(keystore: Keystore, home: PathBuf, state_dir: &std::path::Path) -> Self {
        Self {
            keystore,
            home,
            folders: state_dir.join("mcp-servers"),
            running: std::sync::Mutex::new(HashMap::new()),
            guard: std::sync::Mutex::new(None),
            walls: std::sync::Mutex::new(Arc::new(Walls::default())),
        }
    }

    /// Makes the running children match `wanted`: starts new ones, restarts changed ones
    /// and kills those no longer listed, whose folders go too. Needs a tokio runtime.
    pub fn sync(&self, wanted: &BTreeMap<String, HubCommand>) {
        let mut running = self
            .running
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        running.retain(|name, r| {
            let keep = wanted.get(name) == Some(&r.config);
            if !keep {
                // Dropping the child (kill_on_drop) when its task is aborted kills it,
                // and with it the whole sandbox.
                r.task.abort();
                tracing::info!("hub server {name} stopped");
            }
            keep
        });
        for (name, config) in wanted {
            if !running.contains_key(name) {
                running.insert(name.clone(), self.start(name, config));
            }
        }
        // The folders of servers no longer listed (their caches) go.
        let folders = self.folders.clone();
        let names: Vec<String> = wanted.keys().cloned().collect();
        tokio::task::spawn_blocking(move || {
            for e in std::fs::read_dir(&folders).into_iter().flatten().flatten() {
                let gone = e
                    .file_name()
                    .to_str()
                    .is_none_or(|n| !names.iter().any(|w| w == n));
                if gone {
                    let _ = std::fs::remove_dir_all(e.path());
                }
            }
        });
    }

    fn start(&self, name: &str, config: &HubCommand) -> Running {
        let (calls, rx) = mpsc::channel(64);
        let (init_tx, init) = watch::channel(None);
        let start = Start {
            keystore: self.keystore.clone(),
            home: self.home.clone(),
            folder: self.folders.join(name),
            guard: self
                .guard
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone(),
            walls: Arc::clone(
                &self
                    .walls
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner),
            ),
        };
        let task = tokio::spawn(supervise(
            name.to_owned(),
            config.clone(),
            start,
            rx,
            init_tx,
        ));
        Running {
            config: config.clone(),
            handle: Handle { calls, init },
            task,
        }
    }

    /// Starts again every running server whose environment uses key `key`, so a replaced
    /// key is used at once and a removed one stops them. Needs a tokio runtime.
    pub fn restart_using(&self, key: &str) {
        let mut running = self
            .running
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let using: Vec<(String, HubCommand)> = running
            .iter()
            .filter(|(_, r)| {
                r.config
                    .env
                    .values()
                    .any(|v| matches!(v, EnvValue::Secret(k) if k == key))
            })
            .map(|(n, r)| (n.clone(), r.config.clone()))
            .collect();
        for (name, config) in using {
            if let Some(old) = running.remove(&name) {
                old.task.abort();
            }
            tracing::info!("hub server {name} restarts: its key {key} changed");
            let fresh = self.start(&name, &config);
            running.insert(name, fresh);
        }
    }

    /// How children are walled off from now on: found once when the hub starts.
    pub fn set_walls(&self, walls: Walls) {
        *self
            .walls
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Arc::new(walls);
    }

    /// How children are walled off.
    #[must_use]
    pub fn isolation(&self) -> Isolation {
        self.walls
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .isolation
            .clone()
    }

    /// The check every command passes again just before it starts (the caller's rules
    /// for what the hub may run). Applies to children started from now on.
    pub fn set_guard(&self, guard: Guard) {
        *self
            .guard
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(guard);
    }

    #[must_use]
    pub fn handle(&self, name: &str) -> Option<Handle> {
        self.running
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(name)
            .map(|r| r.handle.clone())
    }
}

impl Drop for Supervisor {
    fn drop(&mut self) {
        if let Ok(running) = self.running.get_mut() {
            for r in running.values() {
                r.task.abort();
            }
        }
    }
}

/// The PATH a hub-run command gets.
fn child_path() -> std::ffi::OsString {
    std::env::var_os("PATH").unwrap_or_else(|| "/usr/local/bin:/usr/bin:/bin".into())
}

/// Where `command` resolves for a hub-run child: itself when it names a path, else the
/// first executable of that name in an absolute folder of the child's PATH. The hub
/// starts exactly this path.
#[must_use]
pub fn resolve(command: &str, home: &std::path::Path) -> Option<PathBuf> {
    if command.contains('/') {
        return Some(expand(home, command));
    }
    crate::sandbox::find(command, &child_path())
}

fn expand(home: &std::path::Path, p: &str) -> PathBuf {
    p.strip_prefix("~/")
        .map_or_else(|| PathBuf::from(p), |rest| home.join(rest))
}

/// A server's own folders, made fresh: `home` (kept between starts) and an empty `work`,
/// both 0700. The work folder is removed again when the guard drops.
struct Folders {
    home: PathBuf,
    work: PathBuf,
}

impl Folders {
    fn make(folder: &std::path::Path) -> std::io::Result<Self> {
        use std::os::unix::fs::DirBuilderExt as _;
        let home = folder.join("home");
        let work = folder.join("work");
        let _ = std::fs::remove_dir_all(&work);
        let mut b = std::fs::DirBuilder::new();
        b.recursive(true).mode(0o700);
        b.create(&home)?;
        b.create(&work)?;
        Ok(Self { home, work })
    }
}

impl Drop for Folders {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.work);
    }
}

/// The walled-off command, its environment cleared to PATH, HOME (its own folder) and the
/// server's own `env`, keys read from the keystore now. None (and a log line naming only
/// the key) when a key is missing.
fn command(
    name: &str,
    config: &HubCommand,
    start: &Start,
    folders: &Folders,
) -> Option<tokio::process::Command> {
    let (keystore, home) = (&start.keystore, &start.home);
    if let Some(guard) = &start.guard
        && let Err(why) = guard(config)
    {
        tracing::warn!("hub server {name} not started: {why}");
        return None;
    }
    let crate::sandbox::Isolation::Bwrap(bwrap) = &start.walls.isolation else {
        return None;
    };
    let Some(exe) = resolve(&config.command, home) else {
        tracing::warn!(
            "hub server {name} not started: {} isn't on the hub's PATH",
            config.command
        );
        return None;
    };
    let path = child_path();
    let mut hidden = start.walls.hidden.clone();
    if let Some(state) = start.folder.parent().and_then(std::path::Path::parent) {
        hidden.push(state.to_path_buf());
    }
    let (args, child_path) = crate::sandbox::bwrap_args(&crate::sandbox::Plan {
        exe: &exe,
        args: &config.args,
        home,
        own_home: &folders.home,
        work: &folders.work,
        path: &path,
        hidden: &hidden,
    });
    let mut cmd = tokio::process::Command::new(bwrap);
    // bubblewrap passes its own environment on, so the key is never in a command line.
    cmd.args(args)
        .env_clear()
        .env("HOME", &folders.home)
        .env("PATH", child_path)
        .current_dir(&folders.work)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        // A server's log may echo what it was sent; the hub keeps none of it.
        .stderr(Stdio::null())
        .kill_on_drop(true);
    for (k, v) in &config.env {
        match v {
            EnvValue::Plain(text) => {
                cmd.env(k, text);
            }
            EnvValue::Secret(key) => match keystore.get(key) {
                Ok(Some(secret)) => {
                    // The one place a hub-run server's key leaves the keystore.
                    cmd.env(k, secret.expose());
                }
                Ok(None) => {
                    tracing::warn!("hub server {name} waits for key {key}, which isn't stored");
                    return None;
                }
                Err(e) => {
                    tracing::warn!("hub server {name}: {e}");
                    return None;
                }
            },
        }
    }
    Some(cmd)
}

async fn supervise(
    name: String,
    config: HubCommand,
    start: Start,
    mut calls: mpsc::Receiver<Call>,
    init: watch::Sender<Option<Arc<Value>>>,
) {
    if let Some(why) = start.walls.isolation.refusal() {
        // Found once at start, so trying again won't help: say so to every caller.
        tracing::warn!("hub server {name} not started: this hub can't isolate servers");
        while let Some(c) = calls.recv().await {
            let _ = c.reply.send(crate::rpc::error(
                c.msg.get("id"),
                crate::rpc::INTERNAL,
                why,
            ));
        }
        return;
    }
    let mut backoff = Duration::from_secs(1);
    loop {
        let started = tokio::time::Instant::now();
        match Folders::make(&start.folder) {
            Ok(folders) => {
                if let Some(cmd) = command(&name, &config, &start, &folders) {
                    match run_child(&name, cmd, &mut calls, &init).await {
                        Ok(()) => tracing::warn!("hub server {name} exited"),
                        Err(e) => tracing::warn!("hub server {name}: {e}"),
                    }
                }
            }
            Err(e) => tracing::warn!("hub server {name}: can't make its folder: {e}"),
        }
        init.send_replace(None);
        if started.elapsed() >= Duration::from_mins(1) {
            backoff = Duration::from_secs(1);
        }
        // Answer callers while waiting rather than leave them hanging.
        let wait = tokio::time::sleep(backoff);
        tokio::pin!(wait);
        loop {
            tokio::select! {
                () = &mut wait => break,
                call = calls.recv() => match call {
                    Some(c) => { let _ = c.reply.send(unavailable(&c.msg)); }
                    None => return,
                },
            }
        }
        backoff = (backoff * 2).min(Duration::from_mins(1));
    }
}

fn unavailable(msg: &Value) -> Value {
    crate::rpc::error(
        msg.get("id"),
        crate::rpc::INTERNAL,
        "The server isn't running on the hub right now; try again shortly.",
    )
}

async fn write_line(stdin: &mut tokio::process::ChildStdin, v: &Value) -> std::io::Result<()> {
    let mut line = serde_json::to_vec(v).map_err(std::io::Error::other)?;
    line.push(b'\n');
    stdin.write_all(&line).await?;
    stdin.flush().await
}

/// One life of the child: handshake, then requests until it exits.
async fn run_child(
    name: &str,
    mut cmd: tokio::process::Command,
    calls: &mut mpsc::Receiver<Call>,
    init: &watch::Sender<Option<Arc<Value>>>,
) -> Result<(), String> {
    let mut child = cmd.spawn().map_err(|e| format!("can't start: {e}"))?;
    let mut stdin = child.stdin.take().ok_or("no stdin")?;
    let mut lines = BufReader::new(child.stdout.take().ok_or("no stdout")?).lines();
    tracing::info!("hub server {name} started");

    let hello = serde_json::json!({
        "jsonrpc": "2.0", "id": 0, "method": "initialize",
        "params": {
            "protocolVersion": HANDSHAKE_VERSION,
            "capabilities": {},
            "clientInfo": { "name": "atlas-gateway", "version": env!("CARGO_PKG_VERSION") }
        }
    });
    write_line(&mut stdin, &hello)
        .await
        .map_err(|e| e.to_string())?;

    let mut next_id: u64 = 1;
    let mut pending: HashMap<u64, (Value, oneshot::Sender<Value>)> = HashMap::new();
    loop {
        tokio::select! {
            line = lines.next_line() => {
                let Some(line) = line.map_err(|e| e.to_string())? else {
                    for (_, (id, reply)) in pending.drain() {
                        let _ = reply.send(unavailable(&serde_json::json!({ "id": id })));
                    }
                    let _ = child.wait().await;
                    return Ok(());
                };
                if line.len() > MAX_LINE {
                    continue;
                }
                // Lines that aren't JSON-RPC (a stray banner) are ignored.
                let Ok(mut msg) = serde_json::from_str::<Value>(&line) else { continue };
                let has_method = msg.get("method").is_some();
                let id = msg.get("id").cloned();
                match (has_method, id) {
                    // A request from the child: the hub offers none of the client features.
                    (true, Some(id)) => {
                        let no = crate::rpc::error(Some(&id), crate::rpc::METHOD_NOT_FOUND, "Not offered through the Atlas gateway.");
                        write_line(&mut stdin, &no).await.map_err(|e| e.to_string())?;
                    }
                    (false, Some(Value::Number(n))) if n.as_u64() == Some(0) && init.borrow().is_none() => {
                        let result = msg.get("result").cloned().ok_or("the server refused the handshake")?;
                        write_line(&mut stdin, &serde_json::json!({"jsonrpc":"2.0","method":"notifications/initialized"})).await.map_err(|e| e.to_string())?;
                        init.send_replace(Some(Arc::new(result)));
                    }
                    (false, Some(Value::Number(n))) => {
                        if let Some((their_id, reply)) = n.as_u64().and_then(|k| pending.remove(&k)) {
                            msg["id"] = their_id;
                            let _ = reply.send(msg);
                        }
                    }
                    _ => {}
                }
            }
            call = calls.recv(), if init.borrow().is_some() => {
                let Some(Call { mut msg, reply }) = call else { return Ok(()) };
                let their_id = msg.get("id").cloned().unwrap_or(Value::Null);
                let ours = next_id;
                next_id += 1;
                msg["id"] = Value::from(ours);
                pending.insert(ours, (their_id, reply));
                write_line(&mut stdin, &msg).await.map_err(|e| e.to_string())?;
            }
        }
    }
}
