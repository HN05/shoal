use shoal_ids::execution_ids::ExecutionId;

use super::{RecordExt as _, Restorer, Saved, SavedCommand, SavedEntry, SavedSession, SavedValue};
use crate::process::identity;

pub trait SavedExt: Sized {
    fn of_entries(entries: &[SavedEntry]) -> Self;
}

impl SavedExt for Saved {
    fn of_entries(entries: &[SavedEntry]) -> Self {
        let mut saved = Self::default();
        for entry in entries {
            match &entry.value {
                SavedValue::Stopped(record) => saved.agents.push(SavedSession {
                    id: entry.execution.clone(),
                    agent: Some(record.agent.clone()),
                    stopped_at: Some(entry.saved_at),
                    cause: record.cause.clone(),
                    idle: record.between_turns(),
                    waits_in_wrapper: entry.restorer == Restorer::Wrapper
                        && waits(record.waiting.as_ref()),
                    origin: record.origin.clone(),
                }),
                // Its agent exited, so it stopped neither idle nor for a
                // reason Shoal knows.
                SavedValue::LastSession(last) => saved.sessions.push(SavedSession {
                    id: entry.execution.clone(),
                    agent: Some(last.agent.clone()),
                    stopped_at: Some(entry.saved_at),
                    cause: None,
                    idle: false,
                    waits_in_wrapper: false,
                    origin: last.origin.clone(),
                }),
                SavedValue::Command(argv) => saved.commands.push(SavedCommand {
                    id: entry.execution.clone(),
                    argv: argv.clone(),
                }),
            }
        }
        saved
    }
}

fn waits(waiting: Option<&identity::Identity>) -> bool {
    waiting.is_some_and(|wrapper| identity::alive(wrapper).unwrap_or(false))
}

pub fn pending_except(saved: &Saved, excepted: impl Fn(&ExecutionId) -> bool) -> bool {
    let agents = saved.agents.iter().map(|agent| &agent.id);
    let commands = saved.commands.iter().map(|command| &command.id);
    agents.chain(commands).any(|execution| !excepted(execution))
}
