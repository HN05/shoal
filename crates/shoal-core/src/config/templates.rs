//! Plain-text templates: substitute known fields once, never evaluate their values.
use std::collections::BTreeMap;

use anyhow::{Context, Result};

use crate::{
    config::{Settings, modes},
    model::{Access, ChatHome, Head, MadeFor, Workspace, WorktreeAccess},
    subject::{IssueFields, Subject},
};

use crate::placeholders::render;

const WORKSPACE_FACTS: &str = include_str!("templates/facts/workspace.md");
const COMMIT_WORKSPACE_FACTS: &str = include_str!("templates/facts/commit_workspace.md");
const FORK_PULL_WORKSPACE_FACTS: &str = include_str!("templates/facts/fork_pull_workspace.md");
const CHECKOUT_FACTS: &str = include_str!("templates/facts/checkout.md");
const CHECKOUT_BEFORE_WORKTREE_FACTS: &str =
    include_str!("templates/facts/checkout_before_worktree.md");
const ROOT_FACTS: &str = include_str!("templates/facts/root.md");
const SPACE_RULES: &str = include_str!("templates/space_rules.md");
/// What the agent of a space in a repository's checkout whose mode works in a
/// worktree is told after the space rules, until it adds that worktree.
const WORKTREE_RULE: &str = include_str!("templates/worktree_rule.md");
const COMMANDS_RULE: &str = include_str!("templates/commands_rule.md");

/// Whether a rule's text repeats the opening of the facts of a space, as a
/// copy of an earlier worker template does, although every launch already
/// receives them.
pub(crate) fn repeats_guidance(template: &str) -> bool {
    let openings = [
        WORKSPACE_FACTS,
        COMMIT_WORKSPACE_FACTS,
        FORK_PULL_WORKSPACE_FACTS,
        CHECKOUT_FACTS,
        CHECKOUT_BEFORE_WORKTREE_FACTS,
        ROOT_FACTS,
    ]
    .map(|facts| facts.lines().next().unwrap_or_default());
    template.lines().any(|line| openings.contains(&line.trim()))
}

/// Chat `instructions` sent as an agent's first message, which starts a turn
/// before the user speaks: followed by the chat's `opening` task when it has
/// one, otherwise by a request to wait for the user.
pub fn chat_first_message(instructions: &str, opening: Option<&str>) -> Option<String> {
    let instructions = instructions.trim_end();
    let next =
        opening.unwrap_or("Reply only that you are ready, then wait for the user's first message.");
    match (instructions.is_empty(), opening) {
        (true, None) => None,
        (true, Some(opening)) => Some(opening.to_owned()),
        (false, _) => Some(format!("{instructions}\n\n{next}")),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delivery {
    /// Hooks deliver it during a turn and start the next turn with it.
    Pushed,
    /// The wrapper sends it as the next prompt, once the running turn ends.
    Prompted,
    Watched,
}

impl Delivery {
    fn description(self) -> &'static str {
        match self {
            Self::Pushed => {
                "Shoal delivers the comments, reviews, CI results and merge conflicts of \
                 watched PRs to you as context after tool calls, and starts your next turn \
                 with them after you end one."
            }
            Self::Prompted => {
                "Shoal sends you the comments, reviews, CI results and merge conflicts of \
                 watched PRs as messages: at once while you are idle, and after your turn \
                 ends while you work."
            }
            Self::Watched => {
                "`shoal watch pr` waits for the comments, reviews, CI results and merge \
                 conflicts of watched PRs and reports them; a timeout means no update."
            }
        }
    }
}

#[derive(Clone, Copy)]
pub enum Place<'a> {
    Workspace {
        workspace: &'a Workspace,
        delivery: Delivery,
    },
    Chat {
        repo: Option<&'a str>,
        home: ChatHome<'a>,
        delivery: Delivery,
        accesses: &'a [WorktreeAccess],
    },
}

impl<'a> Place<'a> {
    /// Its accesses to worktrees other than the one its agent works in.
    fn accesses_elsewhere(self) -> Vec<&'a WorktreeAccess> {
        match self {
            Self::Workspace { workspace, .. } => workspace.accesses_elsewhere().collect(),
            Self::Chat { accesses, .. } => accesses.iter().collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Brief {
    pub system: String,
    /// The subject, then the mode's instructions; `None` without a subject,
    /// as for a restored session, which has it already.
    pub first_message: Option<String>,
}

pub fn brief(
    settings: &Settings,
    mode: &modes::ModeName,
    place: Place<'_>,
    subject: Option<&Subject>,
) -> Result<Brief> {
    let resolved = modes::get(&settings.modes, mode)?;
    let fields = Fields::new(
        (settings, mode),
        place,
        subject.and_then(|subject| subject.issue.as_ref()),
    );
    let first_message =
        subject.map(|subject| subject.first_message(&fields.render(&resolved.instructions)));
    Ok(Brief {
        system: system_text(settings, mode, place, &fields)?,
        first_message,
    })
}

pub(crate) fn system(
    settings: &Settings,
    mode: &modes::ModeName,
    place: Place<'_>,
    issue: Option<&IssueFields>,
) -> Result<String> {
    let fields = Fields::new((settings, mode), place, issue);
    system_text(settings, mode, place, &fields)
}

fn system_text(
    settings: &Settings,
    mode: &modes::ModeName,
    place: Place<'_>,
    fields: &Fields,
) -> Result<String> {
    let resolved = modes::get(&settings.modes, mode)?;
    let mut system = vec![facts(place, resolved).to_owned(), SPACE_RULES.to_owned()];
    if adds_its_worktree(place, resolved) {
        system.push(WORKTREE_RULE.to_owned());
    }
    if let Place::Workspace { .. } = place {
        system.push(commands_rule(settings));
    }
    for name in &resolved.rules {
        let rule = settings
            .rules
            .get(name)
            .with_context(|| format!("modes.{mode} names rule {name}, which no config defines"))?;
        system.push(rule.text.clone());
    }
    // After the fields, which a path must not fill in.
    let reads = reads_fact(&place.accesses_elsewhere());
    Ok(join(
        [fields.render(&join(system))].into_iter().chain(reads),
    ))
}

fn reads_fact(accesses: &[&WorktreeAccess]) -> Option<String> {
    let reads: Vec<&WorktreeAccess> = (accesses.iter().copied())
        .filter(|access| access.access == Access::Read)
        .collect();
    if reads.is_empty() {
        return None;
    }
    let listed: Vec<String> = (reads.iter())
        .map(|read| format!("- {}", read.described()))
        .collect();
    Some(format!(
        "This space reads the worktrees of other spaces:\n{}\n\
         Read their files there and change nothing: each space's own agent works in it. \
         Shoal commands reach each one with `--space` and the selector of a space that writes it.",
        listed.join("\n")
    ))
}

fn commands_rule(settings: &Settings) -> String {
    let agents = crate::ai::default_commands();
    let configured: Vec<String> = (settings.commands.keys())
        .filter(|name| !agents.contains_key(*name))
        .map(|name| format!("`{name}`"))
        .collect();
    match configured.is_empty() {
        true => COMMANDS_RULE.to_owned(),
        false => format!(
            "{}\nThis repository's commands: {}.",
            COMMANDS_RULE.trim_end(),
            configured.join(", ")
        ),
    }
}

/// Whether the agent at `place` in `mode` is in a repository's checkout, and
/// adds the worktree its mode works in once it knows the work.
fn adds_its_worktree(place: Place<'_>, mode: &modes::Mode) -> bool {
    let in_checkout = matches!(
        place,
        Place::Chat {
            home: ChatHome::Checkout(_),
            ..
        }
    );
    in_checkout && mode.worktree.works_in_one()
}

fn facts(place: Place<'_>, mode: &modes::Mode) -> &'static str {
    if adds_its_worktree(place, mode) {
        return CHECKOUT_BEFORE_WORKTREE_FACTS;
    }
    match place {
        Place::Workspace { workspace, .. } => match fork_pull(workspace) {
            Some(_) => FORK_PULL_WORKSPACE_FACTS,
            None if workspace.branch().is_some() => WORKSPACE_FACTS,
            None => COMMIT_WORKSPACE_FACTS,
        },
        Place::Chat { home, .. } => match home {
            ChatHome::Checkout(_) => CHECKOUT_FACTS,
            ChatHome::Root(_) => ROOT_FACTS,
        },
    }
}

fn join(parts: impl IntoIterator<Item = String>) -> String {
    parts
        .into_iter()
        .map(|part| part.trim_end().to_owned())
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

struct Fields(Vec<(&'static str, String)>);

impl Fields {
    fn new(
        (settings, mode): (&Settings, &modes::ModeName),
        place: Place<'_>,
        issue: Option<&IssueFields>,
    ) -> Self {
        let mut fields = match place {
            Place::Workspace {
                workspace,
                delivery,
            } => vec![
                ("{workspace}", workspace.directory_name().to_owned()),
                (
                    "{branch}",
                    workspace
                        .branch()
                        .map(ToString::to_string)
                        .unwrap_or_default(),
                ),
                ("{head}", head_label(workspace)),
                ("{path}", workspace.path.to_string_lossy().into_owned()),
                ("{updates}", delivery.description().to_owned()),
                (
                    "{pull}",
                    fork_pull(workspace)
                        .map(|pull| pull.to_string())
                        .unwrap_or_default(),
                ),
                (
                    "{pr}",
                    fork_pull(workspace)
                        .map(|pull| pull.selector().to_string())
                        .unwrap_or_default(),
                ),
            ],
            Place::Chat {
                repo,
                home,
                delivery,
                ..
            } => {
                let mut fields = vec![
                    ("{path}", home.path().to_string_lossy().into_owned()),
                    ("{updates}", delivery.description().to_owned()),
                ];
                fields.extend(repo.map(|repo| ("{repo}", repo.to_owned())));
                fields
            }
        };
        if let Some(issue) = issue {
            fields.extend([
                ("{issue.number}", issue.number.to_string()),
                ("{issue.title}", issue.title.clone()),
                ("{issue.url}", issue.url.clone()),
            ]);
        }
        fields.push(("{relabel}", relabel(&settings.modes, mode)));
        Self(fields)
    }

    fn render(&self, text: &str) -> String {
        let fields: Vec<_> = (self.0.iter())
            .map(|(key, value)| (*key, value.as_str()))
            .collect();
        render(text, &fields)
    }
}

fn fork_pull(workspace: &Workspace) -> Option<crate::forge::numbers::PullNumber> {
    match workspace.at()?.made_for {
        Some(MadeFor::Pr(number)) => Some(number),
        _ => None,
    }
}

fn head_label(workspace: &Workspace) -> String {
    match &workspace.head {
        Head::Branch(branch) => format!("on branch {branch}"),
        Head::Commit(at) => format!("at commit {}", at.label()),
    }
}

/// The sentence that has an agent in `mode`, once it settles an issue's
/// plan, swap the label of its own mode among `modes` for that of the mode
/// that carries the plan out; empty while no mode has a label.
fn relabel(modes: &BTreeMap<String, modes::Mode>, mode: &modes::ModeName) -> String {
    let own = modes
        .get(mode.as_str())
        .and_then(|mode| mode.label.as_deref());
    let others: Vec<_> = (modes.iter())
        .filter(|(name, _)| *name != mode.as_str())
        .filter_map(|(name, mode)| Some(format!("`{}` for `{name}`", mode.label.as_deref()?)))
        .collect();
    let carrying = format!(
        "the label of the mode that should carry out the plan: {}",
        others.join(", ")
    );
    match (own, others.is_empty()) {
        (None, true) => String::new(),
        (Some(own), true) => format!(" Then remove its `{own}` label."),
        (Some(own), false) => format!(" Then replace its `{own}` label with {carrying}."),
        (None, false) => format!(" Then add {carrying}."),
    }
}

#[cfg(test)]
mod tests;
