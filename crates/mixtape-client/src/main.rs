//! mixtaped: keeps one login's harnesses in step with the owner's signed releases.
//!
//! Runs as the login (a systemd user timer, or a launchd agent on macOS), never as root,
//! and never runs anything it receives. What it prints calls releases "updates" and
//! harnesses "agents", as the hub's pages do.

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use mixtape_client::clock::{self, Clock};
use mixtape_client::config::{self as client_config, CliConfig, Config, Paths, State};
use mixtape_client::pass::{self, Fetched};
use mixtape_client::{http, release, ssh};
use mixtape_core::distribution::PairRequest;

const USAGE: &str = "\
usage:
  mixtaped pair <hub-url> <code> [--machine NAME] [--adopt DIR]... [--memory-store DIR]
                                                  pair this login with the hub; --adopt lets
                                                  mixtaped take over links an older script made
                                                  into DIR (such as ~/Knowledge);
                                                  --memory-store names your own checkout of
                                                  the knowledge repo for memory links
  mixtaped run [--dry-run | --summary]              apply the latest signed update; --dry-run
                                                  shows what would change, --summary says
                                                  what changed in two or three lines
  mixtaped status                                   show the pairing and the pending plan
  mixtaped sandbox-paths                            the ReadWritePaths= lines the Linux service
                                                  needs for folders outside the home
  mixtaped ui [--print]                             open Local Mixtape, this machine's page, in
                                                  the browser; --print shows its address
  mixtaped auth <hub-url> <token>                   save a CLI token from Settings → CLI tokens
  mixtaped pair-code                                get a one-time install command from the hub
  mixtaped machines [list]                          list machines on the hub
  mixtaped machines add <you@host>                  install and pair mixtaped over SSH from here
  mixtaped machines track <name>                    add an unpaired machine name to the hub
  mixtaped machines remove <name-or-id>             remove a machine or unpair a client id";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = home().and_then(|home| {
        let paths = Paths::new(&home);
        match args
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .as_slice()
        {
            ["pair", hub, code, rest @ ..] => {
                let mut machine = None;
                let mut adopt = Vec::new();
                let mut memory_store = None;
                let mut opts = rest.iter();
                loop {
                    match (opts.next(), opts.next()) {
                        (None, _) => break,
                        (Some(&"--machine"), Some(name)) => machine = Some(*name),
                        (Some(&"--adopt"), Some(dir)) => adopt.push((*dir).to_owned()),
                        (Some(&"--memory-store"), Some(dir)) => {
                            memory_store = Some((*dir).to_owned());
                        }
                        _ => return Err(USAGE.to_owned()),
                    }
                }
                pair(&paths, hub, code, machine, adopt, memory_store)
            }
            ["run"] => run(&paths, Mode::Full),
            ["run", "--dry-run"] => run(&paths, Mode::DryRun),
            ["run", "--summary"] => run(&paths, Mode::Summary),
            ["status"] => status(&paths),
            ["sandbox-paths"] => sandbox_paths(&paths),
            ["ui"] => ui(&paths, mixtape_client::ui::Open::Browser),
            ["ui", "--print"] => ui(&paths, mixtape_client::ui::Open::Print),
            ["auth", hub, token] => auth(&paths, hub, token),
            ["pair-code"] => pair_code(&paths),
            ["machines"] | ["machines", "list"] => machines_list(&paths),
            ["machines", "add", target] => machines_add(&paths, target),
            ["machines", "track", name] => machines_track(&paths, name),
            ["machines", "remove", target] => machines_remove(&paths, target),
            ["-h" | "--help" | "help"] => {
                println!("{USAGE}");
                Ok(ExitCode::SUCCESS)
            }
            _ => Err(USAGE.to_owned()),
        }
    });
    match result {
        Ok(code) => code,
        Err(e) => {
            eprintln!("mixtaped: {e}");
            ExitCode::FAILURE
        }
    }
}

fn home() -> Result<PathBuf, String> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|h| h.is_absolute())
        .ok_or_else(|| "HOME isn't set to an absolute path".to_owned())
}

/// This machine's short name. Linux keeps it in a file; macOS has neither file, so ask
/// `hostname -s` and lowercase it (`MacBook-Air` is `macbook-air` on the tailnet).
fn hostname() -> String {
    ["/proc/sys/kernel/hostname", "/etc/hostname"]
        .iter()
        .find_map(|f| std::fs::read_to_string(f).ok())
        .or_else(|| {
            std::process::Command::new("hostname")
                .arg("-s")
                .output()
                .ok()
                .filter(|o| o.status.success())
                .and_then(|o| String::from_utf8(o.stdout).ok())
                .map(|s| s.to_lowercase())
        })
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "unknown".to_owned())
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// The wall clock, asking whether it is synchronized before a delegated update is taken
/// (`mixtape_client::clock`). `MIXTAPE_SKIP_CLOCK_SYNC_CHECK` (any value) skips asking, for
/// a machine that keeps time some way the kernel doesn't report.
fn clock() -> Clock {
    let mut clock = Clock::system();
    if std::env::var_os("MIXTAPE_SKIP_CLOCK_SYNC_CHECK").is_some() {
        clock.synchronized = clock::unknown;
    }
    clock
}

fn pair(
    paths: &Paths,
    hub: &str,
    code: &str,
    machine: Option<&str>,
    adopt_dirs: Vec<String>,
    memory_store: Option<String>,
) -> Result<ExitCode, String> {
    let (origin, _) = release::origin_and_rp(hub)?;
    let request = PairRequest {
        code: code.to_owned(),
        hub: origin.clone(),
        machine: machine.map_or_else(hostname, str::to_owned),
        user: std::env::var("USER").unwrap_or_else(|_| "unknown".to_owned()),
    };
    let resp = http::pair(&origin, &request)?;
    if release::origin_and_rp(&resp.hub)?.0 != origin {
        return Err(format!(
            "the hub calls itself {}, not {origin}; pair using that address",
            resp.hub
        ));
    }
    if resp.owner_keys.is_empty() {
        return Err("the hub has no owner passkey yet, so no update could be trusted".to_owned());
    }
    // Folders to take over: those given now, plus any from an earlier pairing, whose
    // project roots and memory store are kept too.
    let earlier = Config::load(&paths.config).ok();
    let mut adopt = earlier.as_ref().map_or_else(Vec::new, |c| c.adopt.clone());
    for dir in adopt_dirs {
        if !adopt.contains(&dir) {
            adopt.push(dir);
        }
    }
    let client_token = resp.token.clone();
    Config {
        hub: resp.hub,
        client_id: resp.client_id,
        token: resp.token,
        machine: request.machine.clone(),
        adopt,
        project_roots: earlier
            .as_ref()
            .map_or_else(mixtape_client::config::default_project_roots, |c| {
                c.project_roots.clone()
            }),
        memory_store: memory_store.or_else(|| earlier.and_then(|c| c.memory_store)),
    }
    .save(&paths.config)?;
    State {
        owner_keys: resp.owner_keys,
        ..State::default()
    }
    .save(&paths.state)?;
    // Mint this machine's gateway token while the hub is reachable so the built-in
    // `mixtape` MCP server is wired automatically on the first pass.
    if let Ok(gw_token) = http::gateway_token(&origin, &client_token)
        && let Err(e) = mixtape_client::gateway::store(&paths.home, &gw_token)
    {
        eprintln!("note: {e}");
    }
    println!(
        "Paired {} ({}) with {origin}.",
        request.machine, request.user
    );
    Ok(ExitCode::SUCCESS)
}

fn trees(config: &Config) -> http::HubTrees {
    http::HubTrees {
        hub: config.hub.clone(),
        token: config.token.clone(),
    }
}

fn fetch(config: &Config) -> Fetched {
    match http::release(&config.hub, &config.token) {
        Ok(Some(r)) => Fetched::Release(Box::new(r)),
        Ok(None) => Fetched::Nothing,
        Err(http::ReleaseError::Unpaired) => Fetched::Unpaired,
        Err(http::ReleaseError::Failed(e)) => Fetched::Unreachable(e),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Full,
    DryRun,
    /// Applies like `Full` but prints the pass's two or three summary lines, and leaves
    /// out the things it left alone (`mixtaped status` lists them).
    Summary,
}

fn run(paths: &Paths, mode: Mode) -> Result<ExitCode, String> {
    let dry_run = mode == Mode::DryRun;
    let config = Config::load(&paths.config)?;
    let state = State::load(&paths.state)?;
    let fetched = fetch(&config);
    let reachable = !matches!(fetched, Fetched::Unreachable(_) | Fetched::Unpaired);
    if !dry_run
        && reachable
        && !mixtape_client::gateway::present(&paths.home)
        && let Ok(gw_token) = http::gateway_token(&config.hub, &config.token)
    {
        let _ = mixtape_client::gateway::store(&paths.home, &gw_token);
    }
    let pass = pass::run_with(
        paths,
        &config,
        &state,
        fetched,
        &trees(&config),
        dry_run,
        clock(),
    );
    let summary = mode == Mode::Summary;
    let lines = if summary { &pass.summary } else { &pass.lines };
    for line in lines {
        println!("{line}");
    }
    // The timer's run prints standing problems only when they change; every report
    // still carries them all. A look (--dry-run) or the install's --summary says them all.
    match (mode, pass::said(paths, &pass.problems, dry_run)) {
        (Mode::Full, pass::Said::Unchanged) => {}
        (Mode::Full, pass::Said::Cleared) => println!("Problems cleared."),
        _ => {
            for p in &pass.problems {
                if !(summary && pass.left_alone.contains(p)) {
                    eprintln!("problem: {p}");
                }
            }
        }
    }
    if !dry_run {
        if pass.state != state {
            pass.state.save(&paths.state)?;
        }
        if let Some(number) = pass.changed {
            let last = mixtape_client::last::LastUpdate {
                number,
                at: now(),
                summary: pass.summary.clone(),
                lines: pass.lines.clone(),
                problems: pass.problems.clone(),
            };
            if let Err(e) = last.save(&paths.last_update) {
                eprintln!("problem: {e}");
            }
        }
        if reachable && let Err(e) = http::report(&config.hub, &config.token, &pass.report) {
            eprintln!("problem: couldn't send the report: {e}");
        }
        // Proposals made in Local Mixtape while the hub couldn't be reached go now.
        if reachable {
            let flushed = mixtape_client::outbox::flush(&paths.outbox, &config);
            for s in &flushed.sent {
                println!("Sent the proposal {} {} to the hub.", s.kind.word(), s.name);
            }
            for (name, why) in &flushed.refused {
                eprintln!("problem: the hub refused the proposal {name}: {why}");
            }
        }
    }
    Ok(if pass.failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    })
}

fn status(paths: &Paths) -> Result<ExitCode, String> {
    let config = Config::load(&paths.config)?;
    let state = State::load(&paths.state)?;
    println!("Hub: {}", config.hub);
    println!("Machine: {}", config.machine);
    println!(
        "Last applied update: {}",
        state
            .last_applied
            .map_or_else(|| "none".to_owned(), |n| n.to_string())
    );
    let names: Vec<&str> = state.owner_keys.iter().map(|k| k.name.as_str()).collect();
    println!("Trusted passkeys: {}", names.join(", "));
    for note in sandbox_notes(paths, &config) {
        println!("Note: {note}");
    }
    println!("Plan for the hub's latest update:");
    let pass = pass::run_with(
        paths,
        &config,
        &state,
        fetch(&config),
        &trees(&config),
        true,
        clock(),
    );
    for line in &pass.lines {
        println!("  {line}");
    }
    for p in &pass.problems {
        println!("  problem: {p}");
    }
    Ok(ExitCode::SUCCESS)
}

/// The systemd user unit the install script writes, when there is one.
fn installed_unit(paths: &Paths) -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| paths.home.join(".config"))
        .join("systemd/user/mixtaped.service")
}

/// What `mixtaped status` says about folders outside the home that the installed service
/// can't write to (its sandbox keeps them read-only unless the unit names them).
fn sandbox_notes(paths: &Paths, config: &Config) -> Vec<String> {
    if !cfg!(target_os = "linux") {
        return Vec::new();
    }
    let Ok(unit) = std::fs::read_to_string(installed_unit(paths)) else {
        return Vec::new();
    };
    let named: Vec<&str> = unit.lines().map(str::trim).collect();
    config
        .outside_home_writes(&paths.home)
        .into_iter()
        .filter_map(|folder| match folder {
            Ok(dir) if named.contains(&client_config::unit_line(&dir).as_str()) => None,
            Ok(dir) => Some(format!(
                "{dir} is outside your home, and the mixtaped service can't write there (ProtectSystem=strict). Run the hub's install command again, or add `{}` under [Service] in ~/.config/systemd/user/mixtaped.service and run `systemctl --user daemon-reload`.",
                client_config::unit_line(&dir)
            )),
            Err(why) => Some(format!(
                "{why}, so the mixtaped service can't be let write there; move that folder somewhere plainer or into your home."
            )),
        })
        .collect()
}

/// The `ReadWritePaths=` lines the service needs, one per line, for the install script to
/// add to the unit; a folder that can't be named safely is said on stderr instead.
fn sandbox_paths(paths: &Paths) -> Result<ExitCode, String> {
    let config = Config::load(&paths.config)?;
    for folder in config.outside_home_writes(&paths.home) {
        match folder {
            Ok(dir) => println!("{}", client_config::unit_line(&dir)),
            Err(why) => eprintln!(
                "note: {why}, so the mixtaped service can't write there; move that folder somewhere plainer or into your home."
            ),
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn ui(paths: &Paths, open: mixtape_client::ui::Open) -> Result<ExitCode, String> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute());
    mixtape_client::ui::run(paths, open, runtime.as_deref())?;
    Ok(ExitCode::SUCCESS)
}

fn auth(paths: &Paths, hub: &str, token: &str) -> Result<ExitCode, String> {
    let (origin, _) = release::origin_and_rp(hub)?;
    let token = token.trim();
    let list = http::admin_machines(&origin, token)?;
    CliConfig {
        hub: origin.clone(),
        token: token.to_owned(),
    }
    .save(&paths.cli)?;
    println!(
        "Saved CLI token for {origin} (hub: {}, {} machines).",
        list.hub,
        list.machines.len()
    );
    Ok(ExitCode::SUCCESS)
}

fn pair_code(paths: &Paths) -> Result<ExitCode, String> {
    let cli = CliConfig::load(&paths.cli)?;
    let resp = http::admin_pair_code(&cli.hub, &cli.token)?;
    println!(
        "On the machine, as the account Mixtape should manage (works once, for {} minutes):\n\n  {}\n\nOr from here over SSH:\n\n  ssh you@machine '{}'",
        resp.ttl_seconds / 60,
        resp.command,
        resp.command
    );
    Ok(ExitCode::SUCCESS)
}

fn machines_list(paths: &Paths) -> Result<ExitCode, String> {
    let cli = CliConfig::load(&paths.cli)?;
    let resp = http::admin_machines(&cli.hub, &cli.token)?;
    let latest = resp.latest_release;
    for m in &resp.machines {
        if m.hub {
            println!("{}  [hub]", m.name);
        } else if m.clients.is_empty() {
            println!("{}  (not paired yet)", m.name);
        } else {
            println!("{}  ({} paired)", m.name, m.clients.len());
        }
        for c in &m.clients {
            let status = match (c.release, latest) {
                (_, None) => "no update yet".to_owned(),
                (Some(a), Some(l)) if a >= l => format!("update {a}, up to date"),
                (Some(a), Some(l)) => format!("update {a}, {} behind", l - a),
                (None, Some(_)) => "hasn't applied an update".to_owned(),
            };
            println!("  {}  id={}  {}", c.user, c.id, status);
            for p in &c.problems {
                println!("    problem: {p}");
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn machines_add(paths: &Paths, target: &str) -> Result<ExitCode, String> {
    let cli = CliConfig::load(&paths.cli)?;
    let target = ssh::Target::parse(target)?;
    let resp = http::admin_pair_code(&cli.hub, &cli.token)?;
    let (resp_origin, _) = release::origin_and_rp(&resp.origin)?;
    if resp_origin != cli.hub {
        return Err(format!(
            "the hub answered with origin {resp_origin}, not {}; refusing to run install",
            cli.hub
        ));
    }
    eprintln!("Installing mixtaped on {target} over SSH…");
    ssh::install_over_ssh(&cli.hub, &resp.code, &target)?;
    println!(
        "\nInstalled and paired on {target}. Run `mixtaped machines` to check its status once it reports."
    );
    Ok(ExitCode::SUCCESS)
}

fn machines_track(paths: &Paths, name: &str) -> Result<ExitCode, String> {
    let cli = CliConfig::load(&paths.cli)?;
    let added = http::admin_add_machine(&cli.hub, &cli.token, name)?;
    println!("Added {added} to the hub's machine list.");
    Ok(ExitCode::SUCCESS)
}

fn machines_remove(paths: &Paths, target: &str) -> Result<ExitCode, String> {
    let cli = CliConfig::load(&paths.cli)?;
    let res = http::admin_remove_machine(&cli.hub, &cli.token, target)?;
    if res.removed_machine && res.removed_clients > 0 {
        println!(
            "Removed {target} and unpaired {} client(s). Their tokens no longer work.",
            res.removed_clients
        );
    } else if res.removed_machine {
        println!("Removed {target} from the hub's machine list.");
    } else {
        println!(
            "Unpaired {} client(s) matching {target}. Their tokens no longer work.",
            res.removed_clients
        );
    }
    Ok(ExitCode::SUCCESS)
}
