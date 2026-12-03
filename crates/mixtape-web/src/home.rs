//! Home's Get started: the four things a new hub needs (a passkey, something in Mixtape, a
//! paired machine, a first update), shown as one short checklist until all four are done.
//! Then it is gone, and Home is the banner, the tiles and To review.
//!
//! Nothing is recorded: every step is read from what the hub holds, so the checklist can't
//! drift from it. Passkeys and sent updates stay, so in practice it comes back only if
//! every machine is removed, with the one step that needs doing again.
//!
//! [`get_started`] is a pure function of [`Facts`], which [`facts`] gathers.

use std::collections::BTreeSet;

use mixtape_core::kernel::Scope;
use mixtape_fs::outside::{HookOwner, NoteState};

use crate::AppState;
use crate::distribute::Waiting;
use crate::import::plural;
use crate::views::Snapshot;

/// What Get started is worked out from.
#[derive(Debug, Default)]
pub(crate) struct Facts {
    /// The hub holds a passkey, so updates can be signed.
    pub has_passkey: bool,
    pub signed_in: bool,
    /// What Mixtape holds, in words ("5 skills, 3 notes and 1 hook"); empty when nothing.
    pub held: String,
    /// What this machine has outside Mixtape that can be brought in.
    pub found: Found,
    /// Paired machines, one per name.
    pub machines: Vec<String>,
    /// The latest update sent, if any.
    pub latest: Option<u64>,
    /// Whether Send can deliver something, or why it can't.
    pub waiting: Option<Waiting>,
    /// The knowledge repo, as `~/...`, for the one-line remote hint.
    pub knowledge: String,
}

/// Outside items on this machine that Get started's second step brings in.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Found {
    pub skills: usize,
    pub notes: usize,
    pub hooks: usize,
}

impl Found {
    /// Outside skills, notes and hooks the owner hasn't decided on yet.
    #[must_use]
    pub fn of(snap: &Snapshot) -> Self {
        let o = &snap.outside;
        Self {
            skills: crate::import::outside_count(snap),
            notes: o
                .memory
                .iter()
                .flat_map(|p| &p.notes)
                .filter(|n| !n.kept && n.state == NoteState::New)
                .count(),
            hooks: o
                .hooks
                .iter()
                .filter(|h| !h.kept && h.owner == HookOwner::Owner)
                .count(),
        }
    }

    const fn total(self) -> usize {
        self.skills + self.notes + self.hooks
    }

    /// Where to bring them in: the first page that has some.
    const fn href(self) -> &'static str {
        if self.skills > 0 {
            "/skills/tidy"
        } else if self.notes > 0 {
            "/memory#outside"
        } else {
            "/hooks#outside"
        }
    }
}

/// "3 skills, 2 notes and 1 hook"; empty when all are zero.
#[must_use]
pub(crate) fn counted(skills: usize, notes: usize, hooks: usize) -> String {
    let parts: Vec<String> = [
        (skills, "skill", "skills"),
        (notes, "note", "notes"),
        (hooks, "hook", "hooks"),
    ]
    .into_iter()
    .filter(|(n, ..)| *n > 0)
    .map(|(n, one, many)| plural(n, one, many))
    .collect();
    match parts.as_slice() {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// What a step offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Offer {
    None,
    Link(&'static str, String),
    /// Send, which signs an update with one passkey tap.
    Send,
    /// Knowledge has no remote: a folded hint with the command to add one.
    Remote,
}

#[derive(Debug, Clone)]
pub struct Step {
    pub num: usize,
    pub title: &'static str,
    pub detail: String,
    pub done: bool,
    /// Something is in the way (no remote yet): the detail reads as a problem.
    pub warn: bool,
    pub offer: Offer,
    /// The first step left with an action has the one solid button.
    pub primary: bool,
}

#[derive(Debug, Clone)]
pub struct GetStarted {
    pub steps: Vec<Step>,
    pub done: usize,
    /// The first update is sent, so To review shows what is waiting again.
    pub sent: bool,
    /// Step 2 is open, so To review leaves outside items to it.
    pub bringing_in: bool,
    /// The knowledge repo, as `~/...`, for the remote hint.
    pub knowledge: String,
}

impl GetStarted {
    /// A step offers Send, so the sheet needs the passkey script's hooks.
    #[must_use]
    pub fn sends(&self) -> bool {
        self.steps.iter().any(|s| s.offer == Offer::Send)
    }
}

fn step(num: usize, title: &'static str, detail: impl Into<String>, done: bool) -> Step {
    Step {
        num,
        title,
        detail: detail.into(),
        done,
        warn: false,
        offer: Offer::None,
        primary: false,
    }
}

fn sign_in() -> Offer {
    Offer::Link("Sign in", "/signin?next=/".to_owned())
}

fn passkey(f: &Facts) -> Step {
    if f.has_passkey {
        return step(1, "Add your passkey", "Added", true);
    }
    Step {
        offer: Offer::Link("Create passkey", "/signin?next=/".to_owned()),
        ..step(
            1,
            "Add your passkey",
            "It signs every update you send",
            false,
        )
    }
}

fn bring_in(f: &Facts) -> Step {
    const TITLE: &str = "Bring in what's here";
    if !f.held.is_empty() {
        return step(2, TITLE, format!("{} in Mixtape", f.held), true);
    }
    let found = f.found;
    if found.total() > 0 {
        let words = counted(found.skills, found.notes, found.hooks);
        return Step {
            offer: Offer::Link("Bring in", found.href().to_owned()),
            ..step(2, TITLE, format!("{words} on this machine"), false)
        };
    }
    let href = if f.signed_in {
        "/skills/new"
    } else {
        "/signin?next=/skills/new"
    };
    Step {
        offer: Offer::Link("New skill", href.to_owned()),
        ..step(2, TITLE, "Nothing found on this machine", false)
    }
}

fn add_machine(f: &Facts) -> Step {
    const TITLE: &str = "Add a machine";
    match f.machines.as_slice() {
        [] => Step {
            offer: Offer::Link("Add", "/machines".to_owned()),
            ..step(3, TITLE, "Each one takes every update you send", false)
        },
        [one] => step(3, TITLE, format!("{one} paired"), true),
        many => step(3, TITLE, format!("{} machines paired", many.len()), true),
    }
}

fn first_send(f: &Facts) -> Step {
    const TITLE: &str = "Send your first update";
    if let Some(n) = f.latest {
        return step(4, TITLE, format!("Update {n} sent"), true);
    }
    match &f.waiting {
        Some(Waiting::NoRemote) => Step {
            warn: true,
            offer: Offer::Remote,
            ..step(4, TITLE, "Knowledge needs a git remote first", false)
        },
        None | Some(Waiting::Empty) => step(4, TITLE, "Nothing to send yet", false),
        Some(_) if !f.has_passkey => step(4, TITLE, "Needs your passkey", false),
        Some(_) if !f.signed_in => Step {
            offer: sign_in(),
            ..step(4, TITLE, "Sign in to send", false)
        },
        Some(_) => Step {
            offer: Offer::Send,
            ..step(4, TITLE, "One passkey tap signs it", false)
        },
    }
}

/// Get started, or None once every step is done.
#[must_use]
pub(crate) fn get_started(f: &Facts) -> Option<GetStarted> {
    let mut steps = vec![passkey(f), bring_in(f), add_machine(f), first_send(f)];
    if steps.iter().all(|s| s.done) {
        return None;
    }
    if let Some(first) = steps
        .iter_mut()
        .find(|s| !s.done && matches!(s.offer, Offer::Link(..) | Offer::Send))
    {
        first.primary = true;
    }
    Some(GetStarted {
        done: steps.iter().filter(|s| s.done).count(),
        sent: steps[3].done,
        bringing_in: !steps[1].done,
        knowledge: f.knowledge.clone(),
        steps,
    })
}

/// Paired machines, one per name (a machine can pair more than one login).
#[must_use]
pub(crate) fn machines(paired: &[String]) -> Vec<String> {
    let mut seen = BTreeSet::new();
    paired
        .iter()
        .filter(|m| seen.insert(m.to_ascii_lowercase()))
        .cloned()
        .collect()
}

/// What Mixtape holds, in words; empty when it holds nothing.
#[must_use]
pub(crate) fn held(snap: &Snapshot) -> String {
    let c = &snap.catalog;
    let notes = c.memory.iter().filter(|m| m.scope == Scope::Global).count();
    let words = counted(c.skills.len(), notes, c.hooks.len());
    let servers = c.mcp_servers.len() + c.mcp_gateway.len();
    if !words.is_empty() {
        words
    } else if servers > 0 {
        plural(servers, "MCP server", "MCP servers")
    } else if c.instructions.is_empty() {
        String::new()
    } else {
        "Instructions".to_owned()
    }
}

/// Gathers [`Facts`] for Home. None on a read-only hub, which can't sign or send.
pub(crate) fn facts(
    s: &AppState,
    snap: &Snapshot,
    signed_in: bool,
    waiting: Option<Waiting>,
) -> Option<Facts> {
    let w = s.writer.as_ref()?;
    Some(Facts {
        has_passkey: w.signer.has_keys(),
        signed_in,
        held: held(snap),
        found: Found::of(snap),
        machines: machines(&s.paired_machines()),
        latest: w.releases.numbers().last().copied(),
        waiting,
        knowledge: s.sources.display(&s.sources.knowledge),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn new_hub() -> Facts {
        Facts {
            knowledge: "~/Knowledge".to_owned(),
            waiting: Some(Waiting::Empty),
            ..Facts::default()
        }
    }

    fn details(g: &GetStarted) -> Vec<&str> {
        g.steps.iter().map(|s| s.detail.as_str()).collect()
    }

    #[test]
    fn a_new_hub_starts_with_its_passkey() {
        let g = get_started(&new_hub()).unwrap();
        assert_eq!(g.done, 0);
        assert!(g.steps[0].primary);
        assert_eq!(g.steps.iter().filter(|s| s.primary).count(), 1);
        assert!(g.bringing_in && !g.sent && !g.sends());
        assert_eq!(
            details(&g),
            [
                "It signs every update you send",
                "Nothing found on this machine",
                "Each one takes every update you send",
                "Nothing to send yet",
            ]
        );
    }

    #[test]
    fn bring_in_counts_what_is_found_and_leads_to_its_page() {
        let mut f = new_hub();
        f.has_passkey = true;
        f.signed_in = true;
        f.found = Found {
            skills: 0,
            notes: 2,
            hooks: 1,
        };
        let g = get_started(&f).unwrap();
        assert_eq!(g.steps[1].detail, "2 notes and 1 hook on this machine");
        assert_eq!(
            g.steps[1].offer,
            Offer::Link("Bring in", "/memory#outside".to_owned())
        );
        assert!(g.steps[1].primary);
        f.found.skills = 3;
        let g = get_started(&f).unwrap();
        assert_eq!(
            g.steps[1].detail,
            "3 skills, 2 notes and 1 hook on this machine"
        );
        assert_eq!(
            g.steps[1].offer,
            Offer::Link("Bring in", "/skills/tidy".to_owned())
        );
        f.held = "3 skills".to_owned();
        let g = get_started(&f).unwrap();
        assert!(g.steps[1].done && !g.bringing_in);
        assert_eq!(g.steps[1].detail, "3 skills in Mixtape");
    }

    #[test]
    fn send_needs_a_remote_a_passkey_and_a_session() {
        let mut f = new_hub();
        f.held = "1 skill".to_owned();
        f.waiting = Some(Waiting::NoRemote);
        let g = get_started(&f).unwrap();
        assert!(g.steps[3].warn && g.steps[3].offer == Offer::Remote);
        f.waiting = Some(Waiting::NeverSent);
        assert_eq!(
            get_started(&f).unwrap().steps[3].detail,
            "Needs your passkey"
        );
        f.has_passkey = true;
        let g = get_started(&f).unwrap();
        assert_eq!(g.steps[3].offer, sign_in());
        f.signed_in = true;
        let g = get_started(&f).unwrap();
        assert!(g.sends());
        // The machine step comes first, so it has the solid button; Send is plain.
        assert!(g.steps[2].primary && !g.steps[3].primary);
    }

    #[test]
    fn it_is_gone_once_every_step_is_done() {
        let f = Facts {
            has_passkey: true,
            signed_in: true,
            held: "1 skill".to_owned(),
            machines: machines(&["box".to_owned(), "BOX".to_owned()]),
            latest: Some(1),
            waiting: Some(Waiting::Changes(2)),
            ..new_hub()
        };
        assert!(get_started(&f).is_none());
        // Every machine removed: back, with only that step to do.
        let g = get_started(&Facts {
            machines: Vec::new(),
            ..f
        })
        .unwrap();
        assert_eq!(g.done, 3);
        assert!(g.sent && !g.sends());
        assert_eq!(g.steps[3].detail, "Update 1 sent");
    }

    #[test]
    fn counts_read_as_a_list() {
        assert_eq!(counted(0, 0, 0), "");
        assert_eq!(counted(1, 0, 0), "1 skill");
        assert_eq!(counted(2, 0, 3), "2 skills and 3 hooks");
        assert_eq!(counted(1, 1, 1), "1 skill, 1 note and 1 hook");
    }
}
