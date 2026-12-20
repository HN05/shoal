//! What agent hooks deliver: `shoal internal deliver` and `shoal internal
//! wake`. An ACP agent's wrapper sends the same updates as prompts.
use crate::{agents, agents::AgentHome, ai::IntegrationKind, caller::Caller};
use anyhow::{Context as _, Result, bail};
use shoal_protocol::reach::Question;
use shoal_protocol::{
    alerts::{Alert, MarkedAlert, Sender},
    byte_counts::ByteCount,
    forge::updates::Update,
    links::Updates,
    space_names::SpaceSelector,
};

use crate::client::{
    agent_updates,
    connection::CommandPaths,
    output::alerts::{hanging_indent, shown},
};

/// Agent hooks run after every tool call, so a hook prints nothing without
/// alerts or item updates and reports failures without blocking the agent:
/// it gives up on a daemon that does not answer in time, such as one waiting
/// to restart with an update, and the next call delivers instead. A
/// subagent's tool calls run the same hooks, but its context goes back to the
/// agent only as its report, so the agent's own next call delivers them.
pub async fn deliver(caller: Caller<'_>, integration: IntegrationKind) -> Result<i32> {
    let input = hook_input();
    if from_subagent(&input) {
        return Ok(0);
    }
    let deadline = tokio::time::Instant::now() + crate::agents::hooks::MESSAGE_DAEMON_LIMIT;
    if let Some(prompt) = user_prompt(&input, integration)
        && let Err(error) = report_reply(caller, prompt, deadline).await
    {
        eprintln!("shoal: the reply in the chat was not reported: {error:#}");
    }
    if let Err(error) = deliver_to_hook(caller, &input, deadline).await {
        eprintln!("shoal: alerts unavailable: {error:#}");
    }
    Ok(0)
}

/// The event the agent passes its hook on stdin. It is optional context:
/// a terminal, closed or unreadable stdin gives none and still delivers.
fn hook_input() -> String {
    let mut input = String::new();
    if !std::io::IsTerminal::is_terminal(&std::io::stdin()) {
        let _ = std::io::Read::read_to_string(&mut std::io::stdin(), &mut input);
    }
    input
}

/// The prompt the user submitted, when hook `input` is one, rather than
/// one Shoal submitted for them or the agent tool of `integration` queued
/// itself.
fn user_prompt(input: &str, integration: IntegrationKind) -> Option<String> {
    let input = serde_json::from_str::<serde_json::Value>(input).ok()?;
    if input["hook_event_name"] != "UserPromptSubmit" {
        return None;
    }
    let prompt = input["prompt"].as_str()?;
    let queued_itself = agents::integration(integration).queued_itself(prompt);
    (!crate::terminal::submitted_by_shoal(prompt) && !queued_itself).then(|| prompt.to_owned())
}

/// Tell the daemon that the user replied `prompt` in the agent's
/// conversation, which answers the posts the space's agents made there.
async fn report_reply(
    caller: Caller<'_>,
    prompt: String,
    deadline: tokio::time::Instant,
) -> Result<()> {
    let paths = caller.paths;
    let reply = async {
        let inbox = Inbox::current(caller).await?;
        crate::client::threads::replied_in_chat(paths, inbox.space, Some(prompt)).await
    };
    tokio::time::timeout_at(deadline, reply)
        .await
        .context("the daemon did not answer in time")?
}

async fn deliver_to_hook(
    caller: Caller<'_>,
    input: &str,
    deadline: tokio::time::Instant,
) -> Result<()> {
    let paths = caller.paths;
    let (inbox, updates) = tokio::time::timeout_at(deadline, hook_updates(caller))
        .await
        .context("the daemon did not answer in time")??;
    if updates.updates.is_empty()
        && updates.alerts.is_empty()
        && updates.leftovers.is_empty()
        && updates.own_memory_rise.is_none()
    {
        return Ok(());
    }
    if starts_turn(input) && !prompt_turn_starts(paths, &inbox, deadline).await {
        return Ok(());
    }
    let context = match wake_prompt(input) {
        Some(prompt) => inbox.hook_context(&uncarried(&updates, &prompt)),
        None => inbox.hook_context(&updates),
    };
    if !context.is_empty() {
        shoal_core::outln!("{}", super::output(input, &context));
        shoal_core::stdout::flush()?;
    }
    // The output and the prompt reach the agent, so a late acknowledgement
    // loses nothing.
    tokio::time::timeout_at(deadline, inbox.acknowledge(paths, &updates))
        .await
        .context("the daemon did not acknowledge the delivery in time")?
}

/// Whether hook `input` is the prompt that starts the agent's turn, which
/// the hook reports before it acknowledges what it delivers.
fn starts_turn(input: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(input)
        .is_ok_and(|input| input["hook_event_name"] == "UserPromptSubmit")
}

/// The prompt hook `input` submits when it is a wake prompt, which carries
/// updates Shoal started the turn with.
fn wake_prompt(input: &str) -> Option<String> {
    let input = serde_json::from_str::<serde_json::Value>(input).ok()?;
    if input["hook_event_name"] != "UserPromptSubmit" {
        return None;
    }
    let prompt = input["prompt"].as_str()?;
    crate::terminal::submitted_by_shoal(prompt).then(|| prompt.to_owned())
}

/// The alerts and item activity of `updates` that the wake prompt `prompt`
/// does not carry, with its leftovers and memory rise, which no wake prompt
/// carries.
fn uncarried(updates: &Updates, prompt: &str) -> Updates {
    let carries = |entry: String| carries_entry(prompt, &crate::terminal::typable(&entry));
    Updates {
        alerts: (updates.alerts.iter())
            .filter(|alert| !carries(alert_entry(alert)))
            .cloned()
            .collect(),
        updates: (updates.updates.iter())
            .filter(|update| !carries(update_entry(update)))
            .cloned()
            .collect(),
        leftovers: updates.leftovers.clone(),
        own_memory_rise: updates.own_memory_rise,
        timed_out: updates.timed_out,
        superseded: updates.superseded,
    }
}

/// Whether `prompt` holds `entry` as whole lines, so an entry that begins
/// another one's text does not count as carried.
fn carries_entry(prompt: &str, entry: &str) -> bool {
    prompt.match_indices(entry).any(|(at, _)| {
        let (before, after) = (&prompt[..at], &prompt[at + entry.len()..]);
        (before.is_empty() || before.ends_with('\n'))
            && (after.is_empty() || after.starts_with('\n'))
    })
}

/// Report the turn a prompt starts before its hook acknowledges the alerts
/// it delivers. The state hook that reports it too runs beside this one, in
/// no set order: an idle stop between the acknowledgement and that report
/// would end the turn that read the alerts, which then restore no one. A
/// daemon that does not answer by `deadline` still has the hook deliver.
async fn prompt_turn_starts(
    paths: &CommandPaths,
    inbox: &Inbox,
    deadline: tokio::time::Instant,
) -> bool {
    (tokio::time::timeout_at(deadline, turn_starts(paths, inbox)).await).unwrap_or(true)
}

/// Report the turn a hook starts, before it delivers its updates: a wake
/// hook's, after which Claude Code fires no hook, or a prompt's. Without the
/// report, an idle stop could end the turn that took the update meant to
/// restore it.
///
/// Returns whether to deliver the updates. When a stop of the agent came
/// first, they stay unread for its restore. A failed report still delivers,
/// since without the turn the agent would stay idle.
pub(crate) async fn turn_starts(paths: &CommandPaths, inbox: &Inbox) -> bool {
    crate::client::agents::start_woken_turn(paths, inbox.space.clone())
        .await
        .unwrap_or_else(|error| {
            eprintln!("shoal: the hook's turn was not reported: {error:#}");
            true
        })
}

async fn hook_updates(caller: Caller<'_>) -> Result<(Inbox, Updates)> {
    let paths = caller.paths;
    let inbox = Inbox::current(caller).await?;
    let updates = inbox.updates(paths).await?;
    Ok((inbox, updates))
}

/// Where an agent's alerts arrive: its chat's, when it runs under one
/// outside any workspace scope, otherwise its workspace's.
#[derive(Clone)]
pub(crate) struct Inbox {
    /// The workspace or chat whose inbox this is.
    space: SpaceSelector,
    /// What the hook's text calls the space: `workspace` or `chat`.
    kind: &'static str,
}

impl Inbox {
    /// The inbox of the agent that runs in `space`.
    pub(crate) fn of(space: &crate::model::ExecutionSpace) -> Self {
        Self {
            space: SpaceSelector::id(&space.id),
            kind: match space.worktree {
                Some(_) => "workspace",
                None => "chat",
            },
        }
    }

    /// The inbox of the agent that runs in `home`.
    pub(crate) fn of_home(home: AgentHome<'_>) -> Self {
        Self {
            space: SpaceSelector::id(home.id()),
            kind: match home {
                AgentHome::Workspace(_) => "workspace",
                AgentHome::Chat { .. } => "chat",
            },
        }
    }

    /// The inbox a wake hook waits on: the one `space` names, else the
    /// current one. After a daemon restart, found once the daemon knows the
    /// agent's scope again, as the wait itself is.
    async fn waited_for(
        caller: Caller<'_>,
        space: Option<&SpaceSelector>,
        restarted: bool,
    ) -> Result<Self> {
        let paths = caller.paths;
        let find = || async move {
            match space {
                Some(space) => Self::named(paths, space).await,
                None => Self::current(caller).await,
            }
        };
        if restarted {
            crate::client::connection::after_restart(find).await
        } else {
            find().await
        }
    }

    /// The inbox of the workspace or running chat `space` names.
    async fn named(paths: &CommandPaths, space: &SpaceSelector) -> Result<Self> {
        match crate::client::spaces::present_space(paths, space, Question::Control).await? {
            Some(space) => Ok(Self {
                kind: match space.worktree() {
                    Some(_) => "workspace",
                    None => "chat",
                },
                space: SpaceSelector::id(&space.id),
            }),
            None => bail!("no workspace or running chat {space}"),
        }
    }

    /// The inbox of the agent's own chat, else of its own workspace.
    async fn current(caller: Caller<'_>) -> Result<Self> {
        if let Some(chat) = crate::env::own_chat(caller.env) {
            return Ok(Self {
                space: SpaceSelector::Id(chat),
                kind: "chat",
            });
        }
        Ok(Self {
            space: super::own_workspace(caller).await?,
            kind: "workspace",
        })
    }

    /// Whether alerts that wake the agent or item updates wait for it,
    /// settled or not.
    pub(crate) async fn waiting(&self, paths: &CommandPaths) -> Result<bool> {
        agent_updates::waiting(paths, self.space.clone()).await
    }

    /// Unread alerts and queued item updates, without waiting.
    pub(crate) async fn updates(&self, paths: &CommandPaths) -> Result<Updates> {
        agent_updates::updates(paths, self.space.clone()).await
    }

    /// The next alerts or item updates, waiting for them; `restarted` says
    /// the daemon restarted before this wait began.
    pub(crate) async fn next(&self, paths: &CommandPaths, restarted: bool) -> Result<Updates> {
        agent_updates::await_updates(paths, &self.space, restarted).await
    }

    /// What an agent hook tells the agent about `updates`.
    pub(crate) fn hook_context(&self, updates: &Updates) -> String {
        let mut parts = vec![hook_context(&self.alerts_heading(), self.kind, updates)];
        if !updates.leftovers.is_empty() {
            let now = crate::time::UnixTime::now();
            parts.push(leftovers::notice(self.kind, &updates.leftovers, now));
        }
        parts.extend(updates.own_memory_rise.map(memory_rise_notice));
        parts.retain(|part| !part.is_empty());
        parts.join("\n")
    }

    /// The prompt that starts the turn Shoal wakes the agent for with
    /// `updates`: their alerts and item activity, without the keys a
    /// terminal would take from them, as many as fit in [`WAKE_PROMPT_BYTES`],
    /// and the agent's memory rise. None without alerts or activity. The prompt's hook delivers the rest and
    /// acknowledges them all.
    pub(crate) fn wake_prompt(&self, updates: &Updates) -> Option<String> {
        let total = updates.alerts.len() + updates.updates.len();
        if total == 0 {
            return None;
        }
        let mut room = WAKE_PROMPT_BYTES;
        let mut fits = |entry: String| {
            let size = crate::terminal::typable(&entry).len() + 1;
            let fits = size <= room;
            if fits {
                room -= size;
            }
            fits
        };
        let carried = Updates {
            alerts: (updates.alerts.iter())
                .filter(|alert| fits(alert_entry(alert)))
                .cloned()
                .collect(),
            updates: (updates.updates.iter())
                .filter(|update| fits(update_entry(update)))
                .cloned()
                .collect(),
            leftovers: Vec::new(),
            own_memory_rise: None,
            timed_out: false,
            superseded: false,
        };
        let heading = crate::terminal::WAKE_HEADING;
        let listed = hook_context(&self.alerts_heading(), self.kind, &carried);
        let mut prompt = format!("{heading}\n{}", crate::terminal::typable(&listed));
        // Reading the updates told the memory rise, so the hook gets none.
        if let Some(rise) = updates.own_memory_rise {
            prompt.push_str(&format!("\n{}", memory_rise_notice(rise)));
        }
        let left = total - carried.alerts.len() - carried.updates.len();
        match left {
            0 => {}
            1 => prompt.push_str("\n1 more update follows in this prompt's hook context."),
            _ => prompt.push_str(&format!(
                "\n{left} more updates follow in this prompt's hook context."
            )),
        }
        Some(prompt)
    }

    fn alerts_heading(&self) -> String {
        format!("New Shoal alerts for this {}:", self.kind)
    }

    /// Shown once: the alerts, updates and leftovers a hook printed do not
    /// come back.
    pub(crate) async fn acknowledge(&self, paths: &CommandPaths, updates: &Updates) -> Result<()> {
        let messages = updates.alerts.iter().map(MarkedAlert::of).collect();
        let (deliveries, leftovers) = (deliveries(updates), leftover_pids(updates));
        agent_updates::acknowledge(paths, self.space.clone(), deliveries, messages, leftovers).await
    }
}

/// What an agent hook tells the agent about `updates`, its alerts under
/// `heading` and the activity on the items of its `space`, a workspace or
/// chat.
fn hook_context(heading: &str, space: &str, updates: &Updates) -> String {
    let mut lines = Vec::new();
    if !updates.alerts.is_empty() {
        lines.push(heading.to_owned());
        lines.extend(updates.alerts.iter().map(alert_entry));
    }
    if !updates.updates.is_empty() {
        lines.push(format!("New activity on this {space}'s issues and PRs:"));
        lines.extend(updates.updates.iter().map(update_entry));
    }
    lines.join("\n")
}

fn alert_entry(alert: &Alert) -> String {
    let sender = match alert.sender {
        Sender::User => "the user",
        Sender::Space => "a space",
        Sender::Shoal => "Shoal",
    };
    let line = format!("{} from {sender}: {}", alert.kind, shown(alert));
    format!("- {}", hanging_indent(&line, "  "))
}

fn update_entry(update: &Update) -> String {
    format!("- {update}")
}

/// How long a wake prompt grows at most. Entries past it reach the agent
/// as hook context, which a terminal paste or a command-line argument of
/// Linux's 128 KiB limit cannot hold all of.
const WAKE_PROMPT_BYTES: usize = 16 * 1024;

/// What the hook tells an agent whose own memory rose by `rise` during
/// its last tool call, as a build or test it ran directly makes it.
fn memory_rise_notice(rise: ByteCount) -> String {
    format!(
        "Your own processes held {} more memory during your last tool call, as a build or test run directly does. Run builds and tests through `shoal run <name>` (`shoal run` lists the configured ones) or `shoal run -- <command>`: those wait until their memory is free, so the builds on this machine take turns.",
        shoal_protocol::queue::holds::size_label(rise.0)
    )
}

/// Whether the hook input names the subagent whose tool call ran the hook,
/// as Claude Code's and Codex's `agent_id` do.
fn from_subagent(input: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(input)
        .is_ok_and(|input| input.get("agent_id").is_some_and(|id| !id.is_null()))
}

/// The deliveries of the item updates `updates` tells about.
fn deliveries(updates: &Updates) -> Vec<String> {
    (updates.updates.iter())
        .map(|update| update.delivery.clone())
        .collect()
}

/// The PIDs of the leftovers `updates` tells about.
fn leftover_pids(updates: &Updates) -> Vec<u32> {
    updates
        .leftovers
        .iter()
        .map(|leftover| leftover.pid)
        .collect()
}

mod leftovers;
#[cfg(test)]
mod tests;
mod wake;

pub use wake::wake;
