use crate::cli::{context::CommandContext, leaf::Prints};
use crate::client::output::starts::Started;
use anyhow::{Context as _, Result, bail};
use shoal_selectors::Selector;

use crate::{
    model::{QueueEntry, Space},
    state::QueueState,
};
use std::borrow::Cow;

use shoal_protocol::hub::placement::{Decision, Skipped, Unanswered, missing_agent};
use shoal_protocol::placement::{Reason, SkippedBy, snapshot::Lifetime};
use shoal_protocol::protocol::{self as launches, Launched, PooledLaunch};

pub(in crate::cli::commands) fn report_started<C: Prints<Started>>(
    ctx: &CommandContext<C>,
    launched: Launched,
) -> Result<i32> {
    let space = &launched.space;
    let text: String = match &launched.start {
        launches::Started::Queued { waiting } => {
            let entry = (launched.entry.as_ref())
                .context("the daemon queued the chat's agent without an entry")?;
            match entry.state {
                QueueState::Queued => queued(space, entry, *waiting),
                QueueState::Starting | QueueState::Failed => {
                    format!(
                        "Starting chat {}, {}",
                        Selector::from(space.number),
                        space.name
                    )
                }
            }
        }
        launches::Started::Detached(run) => format!(
            "Started chat {}; its output goes to {}",
            space.name,
            run.log.display()
        ),
        launches::Started::Preparing { .. } | launches::Started::Worker => {
            bail!("the daemon started the chat's agent in no chat")
        }
    };
    ctx.emit(&text, Started::Launched(launched))?;
    Ok(0)
}

fn queued(space: &Space, entry: &QueueEntry, waiting: usize) -> String {
    format!(
        "Queued chat {}, {} at position {} of {waiting}{}",
        Selector::from(space.number),
        space.name,
        entry.position.unwrap_or(waiting),
        crate::client::output::queue::blocked_by(entry)
    )
}

pub(in crate::cli::commands) fn report_queued_in<C: Prints<Started>>(
    ctx: &CommandContext<C>,
    name: Option<&str>,
    entry: &QueueEntry,
) -> Result<i32> {
    let text = crate::client::output::queue::queued_in(name, entry);
    ctx.emit(&text, Started::Queued(entry.clone()))?;
    Ok(0)
}

pub(in crate::cli::commands) fn report_placement<C: Prints<Started>>(
    ctx: &CommandContext<C>,
    decision: &Decision,
) -> Result<()> {
    let text = placement_text(
        placed(decision),
        &decision.skipped,
        decision.agent.as_deref(),
    );
    ctx.emit(&text, Started::Placement(decision.clone()))
}

pub(in crate::cli::commands) fn report_pooled<C: Prints<Started>>(
    ctx: &CommandContext<C>,
    pooled: PooledLaunch,
) -> Result<i32> {
    crate::cli::commands::links::print_warnings(&pooled.warnings);
    let space = &pooled.space;
    let first = format!(
        "Space {} {} {UNPLACED}",
        Selector::from(space.number),
        space.name
    );
    let text = match &pooled.placement {
        Some(pool) => placement_text(first, &pool.skipped, pool.agent.as_deref()),
        None => first,
    };
    ctx.emit(&text, Started::Pooled(pooled))?;
    Ok(0)
}

/// `first`, then a line for each machine of `skipped`, which cannot launch
/// `agent` where it says so.
fn placement_text(first: String, skipped: &[Skipped], agent: Option<&str>) -> String {
    std::iter::once(first)
        .chain(skipped.iter().map(|skipped| {
            let why = skipped_why(skipped.why, agent);
            format!("Skipped machine {}: {why}", skipped.name)
        }))
        .collect::<Vec<_>>()
        .join("\n")
}

const UNPLACED: &str = "waits in the hub's pool for a machine to claim it";

fn placed(decision: &Decision) -> String {
    let unanswered =
        (decision.unanswered).map(|unanswered| format!(", as {}", unanswered_why(unanswered)));
    format!(
        "Placed on machine {} by {}{}: {}",
        decision.name,
        decision.policy,
        unanswered.unwrap_or_default(),
        reason(decision.reason)
    )
}

fn reason(reason: Reason) -> String {
    let memory = |memory: Option<u64>| {
        memory.map_or_else(String::new, |memory| {
            format!(", {} memory free", crate::cli::ui::size_label(memory))
        })
    };
    match reason {
        Reason::Local => "placement is local".into(),
        Reason::Intermittent => "intermittent, takes disposable work".into(),
        Reason::CallerHasRoom => "the machine it was made on has room".into(),
        Reason::WorktreeHome => "home of a worktree the start uses".into(),
        Reason::WorktreeReplica => "has a replica of a worktree the start uses".into(),
        Reason::Faster { speed } => {
            format!("faster than the others at its repository, {speed}% of their speed")
        }
        Reason::Slower { speed } => {
            format!("slower than the others at its repository, {speed}% of their speed")
        }
        Reason::HeavySlot { memory_free } => {
            format!("heavy slot free{}", memory(memory_free))
        }
        Reason::NoHeavyAgents => "runs no heavy agents".into(),
        Reason::NoHeavyWaiting { memory_free } => {
            format!("no heavy agents waiting{}", memory(memory_free))
        }
        Reason::HeavyWaiting { waiting } => format!("{waiting} heavy agents waiting"),
        Reason::Caller {
            lifetime: Lifetime::Lasting,
        } => "no machine that is not at risk has room".into(),
        Reason::Caller {
            lifetime: Lifetime::Disposable,
        } => "no other machine has room".into(),
    }
}

fn unanswered_why(unanswered: Unanswered) -> &'static str {
    match unanswered {
        Unanswered::NoPlacer => "no placer is registered",
        Unanswered::Late => "the placer did not answer in time",
        Unanswered::Failed => "the placer chose no machine the start can go to",
    }
}

fn skipped_why(why: SkippedBy, agent: Option<&str>) -> Cow<'static, str> {
    Cow::Borrowed(match why {
        SkippedBy::NoRepository => "repository not registered; `shoal repo add` there registers it",
        SkippedBy::NoMode => {
            "its config lacks the start's mode: the one it names, else one its labels select, else the default"
        }
        SkippedBy::NoAgent => match agent {
            Some(agent) => return Cow::Owned(missing_agent(agent)),
            None => "cannot launch the agent there",
        },
        SkippedBy::Undescribed => "has not described itself yet",
        SkippedBy::Away => "its user is away; it starts nothing new until they return",
        SkippedBy::Paused => "paused; it starts nothing new until `shoal unpause` there",
        SkippedBy::NoHeavyAgents => {
            "runs no heavy agents, since its `machine.max_heavy_agents` is 0"
        }
    })
}
