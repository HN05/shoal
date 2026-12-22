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

/// Optional context: a terminal, closed or unreadable stdin gives none and
/// still delivers.
fn hook_input() -> String {
    let mut input = String::new();
    if !std::io::IsTerminal::is_terminal(&std::io::stdin()) {
        let _ = std::io::Read::read_to_string(&mut std::io::stdin(), &mut input);
    }
    input
}

/// A prompt Shoal submitted for the user, or one the agent tool of
/// `integration` queued itself, is not the user's.
fn user_prompt(input: &str, integration: IntegrationKind) -> Option<String> {
    let input = serde_json::from_str::<serde_json::Value>(input).ok()?;
    if input["hook_event_name"] != "UserPromptSubmit" {
        return None;
    }
    let prompt = input["prompt"].as_str()?;
    let queued_itself = agents::integration(integration).queued_itself(prompt);
    (!crate::terminal::submitted_by_shoal(prompt) && !queued_itself).then(|| prompt.to_owned())
}

/// The reply answers the posts the space's agents made there.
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

/// The hook reports the turn before it acknowledges what it delivers.
fn starts_turn(input: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(input)
        .is_ok_and(|input| input["hook_event_name"] == "UserPromptSubmit")
}

/// A wake prompt carries the updates Shoal started the turn with.
fn wake_prompt(input: &str) -> Option<String> {
    let input = serde_json::from_str::<serde_json::Value>(input).ok()?;
    if input["hook_event_name"] != "UserPromptSubmit" {
        return None;
    }
    let prompt = input["prompt"].as_str()?;
    crate::terminal::submitted_by_shoal(prompt).then(|| prompt.to_owned())
}

/// Leftovers and the memory rise come along, since no wake prompt carries them.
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

/// Matches whole lines, so an entry that begins another one's text does not
/// count as carried.
fn carries_entry(prompt: &str, entry: &str) -> bool {
    prompt.match_indices(entry).any(|(at, _)| {
        let (before, after) = (&prompt[..at], &prompt[at + entry.len()..]);
        (before.is_empty() || before.ends_with('\n'))
            && (after.is_empty() || after.starts_with('\n'))
    })
}

/// The state hook that reports it too runs beside this one, in no set order: an
/// idle stop between the acknowledgement and that report would end the turn
/// that read the alerts, which then restore no one. A daemon that does not
/// answer by `deadline` still has the hook deliver.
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

/// An agent's alerts arrive in its chat's inbox when it runs under one outside
/// any workspace scope, otherwise in its workspace's.
#[derive(Clone)]
pub(crate) struct Inbox {
    space: SpaceSelector,
    kind: &'static str,
}

impl Inbox {
    pub(crate) fn of(space: &crate::model::ExecutionSpace) -> Self {
        Self {
            space: SpaceSelector::id(&space.id),
            kind: match space.worktree {
                Some(_) => "workspace",
                None => "chat",
            },
        }
    }

    pub(crate) fn of_home(home: AgentHome<'_>) -> Self {
        Self {
            space: SpaceSelector::id(home.id()),
            kind: match home {
                AgentHome::Workspace(_) => "workspace",
                AgentHome::Chat { .. } => "chat",
            },
        }
    }

    /// After a daemon restart, the inbox is found once the daemon knows the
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

    /// Counts alerts and updates whether or not they settled.
    pub(crate) async fn waiting(&self, paths: &CommandPaths) -> Result<bool> {
        agent_updates::waiting(paths, self.space.clone()).await
    }

    pub(crate) async fn updates(&self, paths: &CommandPaths) -> Result<Updates> {
        agent_updates::updates(paths, self.space.clone()).await
    }

    pub(crate) async fn next(&self, paths: &CommandPaths, restarted: bool) -> Result<Updates> {
        agent_updates::await_updates(paths, &self.space, restarted).await
    }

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

    /// The prompt holds the updates' alerts and item activity, without the keys
    /// a terminal would take from them, as many as fit in
    /// [`WAKE_PROMPT_BYTES`], with the agent's memory rise. None without alerts
    /// or activity. The prompt's hook delivers the rest and acknowledges them
    /// all.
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

    /// The wake prompt a new session opens with: [`Self::wake_prompt`] of the
    /// alerts in `updates`, without their item activity, since the launch's
    /// registration restarts the space's watches from what its items hold.
    pub(crate) fn opening_prompt(&self, updates: &Updates) -> Option<String> {
        let alerts = Updates {
            alerts: updates.alerts.clone(),
            updates: Vec::new(),
            leftovers: Vec::new(),
            own_memory_rise: None,
            timed_out: false,
            superseded: false,
        };
        self.wake_prompt(&alerts)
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

/// Entries past it reach the agent as hook context; a terminal paste or a
/// command-line argument of Linux's 128 KiB limit cannot hold all of them.
const WAKE_PROMPT_BYTES: usize = 16 * 1024;

fn memory_rise_notice(rise: ByteCount) -> String {
    format!(
        "Your own processes held {} more memory during your last tool call, as a build or test run directly does. Run builds and tests through `shoal run <name>` (`shoal run` lists the configured ones) or `shoal run -- <command>`: those wait until their memory is free, so the builds on this machine take turns.",
        shoal_protocol::queue::holds::size_label(rise.0)
    )
}

/// Claude Code's and Codex's hook input names a subagent with `agent_id`.
fn from_subagent(input: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(input)
        .is_ok_and(|input| input.get("agent_id").is_some_and(|id| !id.is_null()))
}

fn deliveries(updates: &Updates) -> Vec<String> {
    (updates.updates.iter())
        .map(|update| update.delivery.clone())
        .collect()
}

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
