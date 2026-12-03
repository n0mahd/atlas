//! What every Local Mixtape page shares: the rail, the running head and the address every
//! link starts with.

use super::Ui;

/// One entry in the rail.
#[derive(Clone, Debug)]
pub(crate) struct Nav {
    pub stripe: &'static str,
    pub href: String,
    pub label: &'static str,
    pub icon: &'static str,
    pub active: bool,
}

/// The frame around a page.
#[derive(Clone, Debug)]
pub(crate) struct Frame {
    /// Every link starts with this: `/<secret>/`.
    pub base: String,
    pub csrf: String,
    pub title: String,
    /// The running head: "Local Mixtape · laptop".
    pub folio: String,
    pub totals: String,
    pub nav: Vec<Nav>,
    /// The hub this machine is paired with, for the foot of the rail.
    pub hub: String,
    pub notice: String,
    /// Where the page's back button goes, on a detail page.
    pub back: Option<String>,
}

const MACHINE_ICON: &str = r#"<svg class="nav-icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect width="20" height="14" x="2" y="3" rx="2"/><line x1="8" x2="16" y1="21" y2="21"/><line x1="12" x2="12" y1="17" y2="21"/></svg>"#;
const PROPOSALS_ICON: &str = r#"<svg class="nav-icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m22 2-7 20-4-9-9-4Z"/><path d="M22 2 11 13"/></svg>"#;
const PROJECTS_ICON: &str = r#"<svg class="nav-icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M20 20a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.69-.9L9.6 3.9A2 2 0 0 0 7.93 3H4a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2Z"/></svg>"#;
const OFF_ICON: &str = r#"<svg class="nav-icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect width="20" height="12" x="2" y="6" rx="6"/><circle cx="8" cy="12" r="2"/></svg>"#;

impl Frame {
    pub(crate) fn new(ui: &Ui, section: &str, title: impl Into<String>) -> Self {
        let base = ui.gate.base();
        let nav = [
            ("mcp", "", "This machine", MACHINE_ICON, "machine"),
            (
                "memory",
                "proposals",
                "Proposals",
                PROPOSALS_ICON,
                "proposals",
            ),
            ("hooks", "off", "Off here", OFF_ICON, "off"),
            ("skills", "projects", "Projects", PROJECTS_ICON, "projects"),
        ]
        .into_iter()
        .map(|(stripe, path, label, icon, id)| Nav {
            stripe,
            href: format!("{base}{path}"),
            label,
            icon,
            active: section == id,
        })
        .collect();
        Self {
            csrf: ui.gate.csrf().to_owned(),
            title: title.into(),
            folio: "Local Mixtape".to_owned(),
            totals: String::new(),
            nav,
            hub: String::new(),
            notice: String::new(),
            back: None,
            base,
        }
    }

    /// Names this machine in the running head and its hub at the foot of the rail.
    pub(crate) fn set_machine(&mut self, config: &crate::config::Config) {
        self.folio = format!("Local Mixtape · {}", config.machine);
        self.hub = config
            .hub
            .split_once("://")
            .map_or_else(|| config.hub.clone(), |(_, host)| host.to_owned());
    }
}
