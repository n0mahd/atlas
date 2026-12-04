//! The time a pass runs at, and whether this machine's clock can be trusted to judge a
//! delegation's expiry.
//!
//! A delegated update ([`mixtape_verify::TrustLevel::Delegated`]) is accepted only until its
//! delegation expires, judged by this machine's wall clock. A machine with no real-time
//! clock (a Raspberry Pi) can boot with a stale time and would take an expired delegation
//! as live. So when the clock says it isn't synchronized yet, a pass refuses delegated
//! updates and still takes owner-signed ones (whose signature doesn't expire).
//!
//! On Linux the kernel's own flag answers, through `timedatectl` (`NTPSynchronized`, the
//! kernel's `STA_UNSYNC` bit, the same whichever of systemd-timesyncd, chrony or ntpd keeps
//! time). Where nothing answers (macOS, a container without systemd), the clock is taken
//! as it is, as before: only a clock known to be unsynchronized refuses.

/// When a pass runs, and how to ask whether the clock is synchronized. Asked only when a
/// new delegated update arrives, so an idle pass runs no program.
#[derive(Clone, Copy, Debug)]
pub struct Clock {
    /// Unix seconds.
    pub now: u64,
    /// `Some(false)`: known not to be synchronized. `None`: nothing could tell.
    pub synchronized: fn() -> Option<bool>,
}

impl Clock {
    /// A pass at `now` that never asks (tests, previews): the clock is taken as it is.
    #[must_use]
    pub fn at(now: u64) -> Self {
        Self {
            now,
            synchronized: unknown,
        }
    }

    /// The machine's wall clock, asking [`synchronized`].
    #[must_use]
    pub fn system() -> Self {
        Self {
            now: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs()),
            synchronized,
        }
    }
}

/// Nothing tells whether the clock is synchronized.
#[must_use]
pub fn unknown() -> Option<bool> {
    None
}

/// Whether the kernel says the clock is synchronized (Linux, `timedatectl`). None where
/// nothing can tell.
#[must_use]
pub fn synchronized() -> Option<bool> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let out = std::process::Command::new("timedatectl")
        .args(["show", "--property=NTPSynchronized", "--value"])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success())?;
    parse(&String::from_utf8_lossy(&out.stdout))
}

/// `timedatectl show --property=NTPSynchronized --value`'s answer.
fn parse(text: &str) -> Option<bool> {
    match text.trim() {
        "yes" => Some(true),
        "no" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_timedatectls_answer() {
        assert_eq!(parse("yes\n"), Some(true));
        assert_eq!(parse("no\n"), Some(false));
        assert_eq!(parse(""), None);
        assert_eq!(parse("NTPSynchronized=yes"), None);
    }

    #[test]
    fn a_test_clock_never_asks() {
        assert_eq!((Clock::at(5).synchronized)(), None);
    }
}
