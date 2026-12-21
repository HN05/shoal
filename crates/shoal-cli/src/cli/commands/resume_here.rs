//! What a terminal that restored an agent's place after a restart resumes
//! there: Shoal carries out the agent's queued restore in that place, or
//! says why it does not.
use anyhow::Result;
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::queue::restore_here::Declined;
use shoal_protocol::space_names::SpaceName;
use shoal_selectors::Selector;
use shoal_workers::resume_here::{self, Outcome};

use crate::cli::{context::Context, ui};

pub(in crate::cli::commands) async fn run(ctx: &Context, execution: &ExecutionId) -> Result<i32> {
    eprintln!(
        "Shoal restores the agent that ran here once the agent queue admits it. Press Ctrl-C to leave the restore to the queue."
    );
    let outcome = resume_here::carry(ctx.caller(), execution).await?;
    eprintln!("{}", explanation(&outcome));
    if let Outcome::Declined {
        reason: Declined::Stopped,
        space: Some(space),
    } = outcome
    {
        if ui::offer(ctx, "Resume it here?")? {
            return Err(resume_here::resume_stopped(ctx.caller(), &space, execution));
        }
        eprintln!(
            "Resume it later with shoal resume {}.",
            Selector::from(space.number)
        );
    }
    Ok(0)
}

/// Why the place restores no agent, as `outcome` says.
fn explanation(outcome: &Outcome) -> String {
    match outcome {
        Outcome::NoPlace => {
            "Shoal restores no agent here: this terminal is not a place of a terminal host.".into()
        }
        Outcome::StillRunning => "Shoal restores no agent here: it still records the agent's earlier run. shoal status lists where the agent runs.".into(),
        Outcome::Declined { reason, space } => {
            let shown = space.as_deref().map(|space| (Selector::from(space.number), &space.name));
            declined(*reason, shown)
        }
    }
}

/// Why the place restores no agent of `space`, which the caller may not
/// read, for `reason`.
fn declined(reason: Declined, space: Option<(Selector, &SpaceName)>) -> String {
    match (reason, space) {
        (Declined::Stopped, Some((number, name))) => {
            format!("The agent of {number} {name} is stopped.")
        }
        (Declined::Stopped, None) => {
            "The agent that ran here is stopped. shoal resume restores it.".into()
        }
        (Declined::Elsewhere, Some((number, name))) => format!(
            "The agent of {number} {name} restores in another place. Show it with shoal attach {number}."
        ),
        (Declined::Elsewhere, None) => "The agent that ran here restores in another place.".into(),
        (Declined::Gone, _) => "Shoal restores no agent here: nothing of its run remains.".into(),
    }
}

#[cfg(test)]
mod tests;
