//! Slash commands and subagents, kept once in the knowledge repo in Claude Code's format
//! (`commands/<name>.md`, `agents/<name>.md`) and rendered for each other agent by
//! `mixtape-harness`. The file's name is its identity; the filesystem adapter parses the
//! frontmatter into the shapes here.

use std::collections::BTreeMap;

/// Which of the two a definition is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DefKind {
    Command,
    Agent,
}

impl DefKind {
    pub const ALL: [Self; 2] = [Self::Command, Self::Agent];

    /// The folder in the knowledge repo.
    #[must_use]
    pub const fn store_dir(self) -> &'static str {
        match self {
            Self::Command => "commands",
            Self::Agent => "agents",
        }
    }

    /// The word for one, as people read it.
    #[must_use]
    pub const fn noun(self) -> &'static str {
        match self {
            Self::Command => "command",
            Self::Agent => "subagent",
        }
    }

    /// The table in `mixtape/placements.toml` and the kind in a `[keep]` key.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Command => "command",
            Self::Agent => "agent",
        }
    }
}

/// One command or subagent as its store file says. Values Mixtape doesn't need are kept as
/// their keys only, so a renderer can tell what wouldn't carry over.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Definition {
    /// Every key in the frontmatter, in file order.
    pub keys: Vec<String>,
    /// String values of the frontmatter, by key (`description`, `name`, `model`,
    /// `argument-hint`, `permissionMode`, …). Lists and maps aren't here.
    pub fields: BTreeMap<String, String>,
    /// A tool list (`tools`, `allowed-tools`), as written: a comma-separated string or a
    /// YAML list, split into names.
    pub tools: BTreeMap<String, Vec<String>>,
    /// The text after the frontmatter: the command's prompt or the subagent's.
    pub body: String,
}

impl Definition {
    #[must_use]
    pub fn field(&self, key: &str) -> Option<&str> {
        self.fields
            .get(key)
            .map(String::as_str)
            .filter(|v| !v.trim().is_empty())
    }

    #[must_use]
    pub fn description(&self) -> Option<&str> {
        self.field("description")
    }

    /// What lets this run something by itself on a machine, in plain words; empty when
    /// nothing does. A Claude Code command runs each `` !`command` `` in its text before
    /// the prompt (`OpenCode` does too) and may use the tools in `allowed-tools` without
    /// asking; a subagent can use every tool its `tools` grant (all of them, the shell
    /// included, when it lists none) and `permissionMode` can stop it asking.
    #[must_use]
    pub fn runs_by_itself(&self, kind: DefKind) -> Vec<String> {
        let mut why = Vec::new();
        match kind {
            DefKind::Command => {
                let shell: Vec<&str> = self
                    .body
                    .lines()
                    .filter(|l| shell_line(l))
                    .map(str::trim)
                    .collect();
                if let Some(first) = shell.first() {
                    why.push(if shell.len() == 1 {
                        format!("runs a shell command before the prompt: {first}")
                    } else {
                        format!(
                            "runs {} shell commands before the prompt, the first: {first}",
                            shell.len()
                        )
                    });
                }
                if let Some(tools) = self.tools.get("allowed-tools").filter(|t| !t.is_empty()) {
                    why.push(format!("may use {} without asking", tools.join(", ")));
                }
            }
            DefKind::Agent => {
                match self.tools.get("tools") {
                    None => why.push("can use every tool, the shell included".to_owned()),
                    Some(t) if t.iter().any(|n| is_shell_tool(n)) => {
                        why.push(format!("can run shell commands ({})", t.join(", ")));
                    }
                    Some(_) => {}
                }
                if let Some(mode) = self.field("permissionMode")
                    && mode != "default"
                    && mode != "plan"
                {
                    why.push(format!("permissionMode {mode} lets it act without asking"));
                }
            }
        }
        why
    }
}

/// Claude Code's shell-execution syntax in a command: `` !`…` ``.
fn shell_line(line: &str) -> bool {
    line.contains("!`")
}

fn is_shell_tool(name: &str) -> bool {
    let base = name.split('(').next().unwrap_or(name).trim();
    matches!(
        base,
        "Bash" | "BashOutput" | "Shell" | "run_command" | "bash"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn def(fields: &[(&str, &str)], tools: &[(&str, &[&str])], body: &str) -> Definition {
        Definition {
            keys: fields
                .iter()
                .map(|(k, _)| (*k).to_owned())
                .chain(tools.iter().map(|(k, _)| (*k).to_owned()))
                .collect(),
            fields: fields
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
            tools: tools
                .iter()
                .map(|(k, v)| ((*k).to_owned(), v.iter().map(|s| (*s).to_owned()).collect()))
                .collect(),
            body: body.to_owned(),
        }
    }

    #[test]
    fn a_plain_command_runs_nothing_by_itself() {
        let d = def(&[("description", "Review")], &[], "Review $ARGUMENTS.\n");
        assert_eq!(d.runs_by_itself(DefKind::Command), Vec::<String>::new());
    }

    #[test]
    fn shell_lines_and_granted_tools_are_named() {
        let d = def(
            &[],
            &[("allowed-tools", &["Bash(git diff:*)"])],
            "Diff: !`git diff HEAD`\nStatus: !`git status`\n",
        );
        assert_eq!(
            d.runs_by_itself(DefKind::Command),
            [
                "runs 2 shell commands before the prompt, the first: Diff: !`git diff HEAD`",
                "may use Bash(git diff:*) without asking",
            ]
        );
    }

    #[test]
    fn a_subagent_without_a_tool_list_gets_every_tool() {
        let d = def(&[("description", "x")], &[], "");
        assert_eq!(
            d.runs_by_itself(DefKind::Agent),
            ["can use every tool, the shell included"]
        );
        let read_only = def(&[], &[("tools", &["Read", "Grep"])], "");
        assert_eq!(
            read_only.runs_by_itself(DefKind::Agent),
            Vec::<String>::new()
        );
        let shell = def(
            &[("permissionMode", "bypassPermissions")],
            &[("tools", &["Read", "Bash"])],
            "",
        );
        assert_eq!(
            shell.runs_by_itself(DefKind::Agent),
            [
                "can run shell commands (Read, Bash)",
                "permissionMode bypassPermissions lets it act without asking"
            ]
        );
    }
}
