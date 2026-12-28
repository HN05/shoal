//! Reports go in the order the session's messages arrive, as the hooks of other
//! agents send theirs.
use std::time::SystemTime;

use shoal_ids::agent_session_ids::AgentSessionId;
use shoal_protocol::{progress::ProgressChange, protocol::AlertTarget, space_names::SpaceSelector};
use shoal_retry::Delays;
use tokio::sync::mpsc;

use super::answers::daemon_retries;
use crate::{
    client::connection::CommandPaths,
    protocol::{AgentMethod, RemoteError, TurnEnd},
    state::{AgentState, TurnFailure},
    wrapper_requests,
};
use shoal_protocol::references::WrittenIn;

#[derive(Debug, PartialEq)]
pub(super) enum Report {
    /// The reports after it name it.
    Session(AgentSessionId),
    State(AgentState),
    TurnEnded(Option<String>),
    TurnFailed,
    Steps(ProgressChange),
    Alert(String),
}

/// Sends the reports one after another.
#[derive(Clone)]
pub(super) struct Reports(mpsc::UnboundedSender<(Report, SystemTime)>);

impl Reports {
    /// Sends until every sender is gone.
    pub(super) fn start(paths: CommandPaths, space: SpaceSelector) -> Self {
        let (sender, receiver) = mpsc::unbounded_channel();
        tokio::spawn(send_all(paths, space, receiver));
        Self(sender)
    }

    #[cfg(test)]
    pub(super) fn to_test() -> (Self, mpsc::UnboundedReceiver<(Report, SystemTime)>) {
        let (sender, receiver) = mpsc::unbounded_channel();
        (Self(sender), receiver)
    }

    pub(super) fn send(&self, report: Report) {
        // Once the sending task is gone, nothing hears the agent anyway.
        let _ = self.0.send((report, SystemTime::now()));
    }
}

async fn send_all(
    paths: CommandPaths,
    space: SpaceSelector,
    mut reports: mpsc::UnboundedReceiver<(Report, SystemTime)>,
) {
    let mut session = None;
    while let Some((report, made)) = reports.recv().await {
        if let Report::Session(id) = report {
            session = Some(id);
            continue;
        }
        let sending = Sending {
            paths: &paths,
            space: &space,
            session: session.clone(),
            made,
        };
        if let Err(error) = sending.send(report).await {
            eprintln!("shoal: cannot report the agent's session to the daemon: {error:#}");
        }
    }
}

struct Sending<'a> {
    paths: &'a CommandPaths,
    space: &'a SpaceSelector,
    session: Option<AgentSessionId>,
    made: SystemTime,
}

impl Sending<'_> {
    async fn send(self, report: Report) -> anyhow::Result<()> {
        let Self {
            paths,
            space,
            session,
            made,
        } = self;
        let space = space.clone();
        let made = Some(made);
        match report {
            Report::Session(_) => {}
            Report::State(state) => {
                send_turn(paths, || AgentMethod::SetAgentState {
                    workspace: space.clone(),
                    state,
                    session: session.clone(),
                    turn_end: None,
                    made,
                })
                .await?;
            }
            Report::TurnEnded(final_message) => {
                send_turn(paths, || AgentMethod::SetAgentState {
                    workspace: space.clone(),
                    state: AgentState::Idle,
                    session: session.clone(),
                    turn_end: Some(TurnEnd {
                        prompt_cache_secs: None,
                        final_message: final_message.clone(),
                        interrupted: false,
                    }),
                    made,
                })
                .await?;
            }
            Report::TurnFailed => {
                send_turn(paths, || AgentMethod::ReportTurnFailure {
                    workspace: space.clone(),
                    failure: TurnFailure::Other,
                    resets_at: None,
                    session: session.clone(),
                    execution: None,
                    turn_end: TurnEnd::default(),
                    made,
                })
                .await?;
            }
            Report::Steps(change) => {
                crate::client::progress::set(space, change)
                    .send(paths)
                    .await?;
            }
            Report::Alert(message) => {
                let written_in = WrittenIn::PlainText;
                let sent = crate::client::alerts::send(
                    AlertTarget::Up,
                    None,
                    written_in,
                    message,
                    Vec::new(),
                    false,
                );
                sent.send(paths).await?;
            }
        }
        Ok(())
    }
}

/// Tries until a daemon answers. It learns of the turn no other way, and
/// neither a restart nor an upgrade of the daemon ends the agent.
async fn send_turn(paths: &CommandPaths, report: impl Fn() -> AgentMethod) -> anyhow::Result<()> {
    let mut delays = Delays::new(daemon_retries());
    loop {
        match wrapper_requests::send(paths, report()).await {
            Err(error) if !error.is::<RemoteError>() => tokio::time::sleep(delays.take()).await,
            answered => return answered,
        }
    }
}

#[cfg(test)]
mod tests;
