//! What an ACP agent's wrapper tells the daemon of its session, in the order
//! the session's messages arrive, as the hooks of other agents tell it.
use std::time::SystemTime;

use shoal_ids::agent_session_ids::AgentSessionId;
use shoal_protocol::{
    executions::FailedTurn, progress::ProgressChange, protocol::AlertTarget,
    space_names::SpaceSelector,
};
use tokio::sync::mpsc;

use crate::{
    client::connection::CommandPaths,
    protocol::TurnEnd,
    state::{AgentState, TurnFailure},
};
use shoal_protocol::references::WrittenIn;

#[derive(Debug, PartialEq)]
pub(super) enum Report {
    /// The session the agent started, which the reports after it name.
    Session(AgentSessionId),
    State(AgentState),
    /// The turn ended, leaving the agent idle, with its final message.
    TurnEnded(Option<String>),
    /// The agent answered the turn's prompt with an error.
    TurnFailed,
    Steps(ProgressChange),
    /// Tell the space's coordinator `message`.
    Alert(String),
}

/// Sends the reports it is given to the daemon, one after another.
#[derive(Clone)]
pub(super) struct Reports(mpsc::UnboundedSender<(Report, SystemTime)>);

impl Reports {
    /// Send the reports for the agent of `space`, as `paths`, in the
    /// agent's execution's scope, reach the daemon, until every sender is
    /// gone.
    pub(super) fn start(paths: CommandPaths, space: SpaceSelector) -> Self {
        let (sender, receiver) = mpsc::unbounded_channel();
        tokio::spawn(send_all(paths, space, receiver));
        Self(sender)
    }

    /// Reports that go to `receiver` instead of the daemon.
    #[cfg(test)]
    pub(super) fn to_test() -> (Self, mpsc::UnboundedReceiver<(Report, SystemTime)>) {
        let (sender, receiver) = mpsc::unbounded_channel();
        (Self(sender), receiver)
    }

    /// Report `report`, made now.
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

/// One report of the agent of `space`, running `session`, `made` when.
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
                crate::client::agents::set_state(paths, space, state, session, None, made).await?;
            }
            Report::TurnEnded(final_message) => {
                let turn_end = Some(TurnEnd {
                    prompt_cache_secs: None,
                    final_message,
                });
                let idle = AgentState::Idle;
                crate::client::agents::set_state(paths, space, idle, session, turn_end, made)
                    .await?;
            }
            Report::TurnFailed => {
                let failed = FailedTurn {
                    failure: TurnFailure::Other,
                    resets_at: None,
                };
                let turn_end = TurnEnd::default();
                crate::client::agents::report_turn_failure(
                    paths, space, failed, session, turn_end, made,
                )
                .await?;
            }
            Report::Steps(change) => {
                crate::client::progress::set(space, change)
                    .send(paths)
                    .await?;
            }
            Report::Alert(message) => {
                let written_in = WrittenIn::PlainText;
                crate::client::alerts::send(AlertTarget::Up, None, written_in, message, Vec::new())
                    .send(paths)
                    .await?;
            }
        }
        Ok(())
    }
}
