//! The commands stopped with a workspace's agents.
use anyhow::Result;

use shoal_core::execution::recovery::SavedCommand;
use shoal_protocol::space_names::SpaceSelector;

use super::Resuming;
use crate::{
    client::{connection::CommandPaths, output::resume::StoppedCommands},
    model::Space,
};

/// Take those of the stopped `commands` of `space` that no restore holds
/// from the daemon and report them to the user once, as `resuming` tells
/// them, without an agent to receive them.
pub async fn report_taken(
    paths: &CommandPaths,
    resuming: &impl Resuming,
    (space, commands): (&Space, &[SavedCommand]),
) -> Result<StoppedCommands> {
    let selector = SpaceSelector::id(&space.id);
    let executions = commands.iter().map(|command| command.id.clone()).collect();
    let commands = crate::client::saved::take_commands(paths, selector, executions).await?;
    let report = StoppedCommands {
        workspace: space.name.clone(),
        commands: (commands.iter())
            .map(|command| command.argv.clone())
            .collect(),
        machine: None,
    };
    resuming.stopped_commands(space, &report.commands);
    Ok(report)
}

/// The first prompt of a restored session, naming the commands stopped with it.
pub fn handoff(commands: &[SavedCommand]) -> Option<String> {
    if commands.is_empty() {
        return None;
    }
    let mut text = String::from(
        "Shoal stopped this session. These workspace commands were stopped too and were not restarted:",
    );
    for command in commands {
        text.push_str(&format!("\n- {}", crate::shell::quote(&command.argv)));
    }
    text.push_str("\nRerun the ones that are still needed.");
    Some(text)
}
