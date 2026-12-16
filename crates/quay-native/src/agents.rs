use anyhow::{Result, bail, ensure};
use shoal_client::{agents, connection::Connector};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    model::{AgentResume, InterruptedTurns, ResumeOutcome},
    space_names::SpaceSelector,
};

/// Cancel the turn each agent of `space` works on.
pub(crate) async fn interrupt(connector: &Connector, space: SpaceId) -> Result<()> {
    let interrupt = agents::interrupt_turns(SpaceSelector::from(space), None);
    interrupted(interrupt.send(connector).await?)
}

/// Fails where no turn ran, or with why each turn that goes on does.
fn interrupted(turns: InterruptedTurns) -> Result<()> {
    ensure!(!turns.turns.is_empty(), "no agent works on a turn there");
    let going_on: Vec<String> = (turns.turns.into_iter())
        .filter_map(|turn| Some(format!("{}: {}", turn.agent, turn.error?)))
        .collect();
    ensure!(going_on.is_empty(), "{}", going_on.join("; "));
    Ok(())
}

/// Bring back what `space` saved when its agent stopped, as `shoal resume`
/// of that space alone does. Returns the commands it found stopped and left
/// so.
pub(crate) async fn resume(connector: &Connector, space: SpaceId) -> Result<Vec<Vec<String>>> {
    let alone = AgentResume {
        alone: true,
        ..AgentResume::default()
    };
    let resume = agents::resume(SpaceSelector::from(space), alone);
    resumed(resume.send(connector).await?)
}

/// The commands a resume left stopped. Fails with the daemon's reason
/// where the space had nothing to resume.
fn resumed(outcome: ResumeOutcome) -> Result<Vec<Vec<String>>> {
    match outcome {
        ResumeOutcome::Nothing { reason } => bail!(reason),
        ResumeOutcome::Queued { commands, .. } | ResumeOutcome::Commands { commands } => {
            Ok(commands)
        }
        ResumeOutcome::Continued { .. } | ResumeOutcome::Pooled => Ok(Vec::new()),
    }
}

#[cfg(test)]
mod tests;
