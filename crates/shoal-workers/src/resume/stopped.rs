use anyhow::Result;
use shoal_protocol::model::{AgentResume, ResumeOutcome};
use shoal_protocol::reach::Question;
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::transfer::StoppedExecutions;

use super::Resuming;
use crate::{
    caller::Caller,
    client::{
        connection::CommandPaths,
        output::resume::{Queued, StoppedCommands},
    },
    model::Space,
};

/// Goes on after one fails. Their spaces' stopped commands go to the restored
/// agents, or to the user when none restores outside a waiting wrapper, and
/// those of a space without one stay for `shoal resume`.
pub async fn restore(
    caller: Caller<'_>,
    stopped: &StoppedExecutions,
    resuming: &impl Resuming,
) -> Result<Queued> {
    let paths = caller.paths;
    let mut report = Queued::default();
    let listed = crate::client::spaces::list(paths, Question::Control).await?;
    for (space, executions) in stopped.iter().filter(|(_, ids)| !ids.is_empty()) {
        let Some(space) = listed.find(&SpaceSelector::id(space)) else {
            continue;
        };
        let resume = AgentResume {
            executions: executions.clone(),
            env: crate::terminal::start_environment(caller.env),
            ..AgentResume::default()
        };
        resume_one(paths, &space, resume, resuming, &mut report).await;
    }
    Ok(report)
}

pub async fn resume_one(
    paths: &CommandPaths,
    space: &Space,
    resume: AgentResume,
    resuming: &impl Resuming,
    report: &mut Queued,
) {
    let request = crate::client::agents::resume(SpaceSelector::id(&space.id), resume);
    match request.send(paths).await {
        Ok(ResumeOutcome::Queued { entries, commands }) => {
            report.queued.extend(entries);
            add_commands(resuming, report, space, commands);
        }
        Ok(ResumeOutcome::Commands { commands }) => add_commands(resuming, report, space, commands),
        // Only a resume without executions continues a turn.
        Ok(
            ResumeOutcome::Continued { .. } | ResumeOutcome::Pooled | ResumeOutcome::Nothing { .. },
        ) => {}
        Err(error) => report.failed.push(resuming.failed(&space.name, &error)),
    }
}

/// No agent receives them.
fn add_commands(
    resuming: &impl Resuming,
    report: &mut Queued,
    space: &Space,
    commands: Vec<Vec<String>>,
) {
    if commands.is_empty() {
        return;
    }
    resuming.stopped_commands(space, &commands);
    report.commands.push(StoppedCommands {
        workspace: space.name.clone(),
        commands,
        machine: None,
    });
}
