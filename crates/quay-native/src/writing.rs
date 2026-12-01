//! Sending a write to the daemon, as the client operation it names.
use std::collections::BTreeMap;

use anyhow::Result;
use quay_core::{
    Msg,
    writes::{Accepted, Start, Write, WriteId},
};
use shoal_client::{alerts, approvals, connection::Connector, launches, spaces, threads};
use shoal_protocol::{
    approvals::ProposalDecision,
    launches::{Launch, StartTarget},
    protocol::AlertTarget,
    space_names::SpaceSelector,
    threads::{NewPost, ThreadNumber},
};

use tokio::sync::mpsc;

use crate::reason;

/// Send each write `queued` receives, one after another in the order the
/// user made them, reporting each answer to `messages`.
pub(crate) async fn send_in_order(
    connector: Connector,
    mut queued: mpsc::UnboundedReceiver<(WriteId, Write)>,
    messages: mpsc::UnboundedSender<Msg>,
) {
    while let Some((id, write)) = queued.recv().await {
        if messages.send(send(&connector, id, write).await).is_err() {
            return;
        }
    }
}

/// Send `write`, answering with whether the daemon accepted it.
async fn send(connector: &Connector, id: WriteId, write: Write) -> Msg {
    match accepted(connector, write).await {
        Ok(accepted) => Msg::WriteAccepted { id, accepted },
        Err(error) => Msg::WriteRefused {
            id,
            reason: reason(&error),
        },
    }
}

async fn accepted(connector: &Connector, write: Write) -> Result<Accepted> {
    match write {
        Write::Answer { thread, text } => {
            let post = NewPost {
                text,
                ..NewPost::default()
            };
            let (attachments, code, changes) = (Vec::new(), Vec::new(), Vec::new());
            let thread = ThreadNumber::Full(thread);
            threads::post(connector, thread, post, attachments, code, changes, None).await?;
        }
        Write::Decide { shown, approve } => {
            let (number, shown) = (shown.number(), Box::new(shown.request().clone()));
            let details = ProposalDecision::default();
            let decided = approvals::decide(
                connector,
                number,
                approve,
                Some(shown),
                details,
                BTreeMap::new(),
            )
            .await?;
            return Ok(Accepted {
                started: decided.operation.is_some(),
                ..Accepted::default()
            });
        }
        Write::Message { space, text } => {
            let to = AlertTarget::Space {
                space: SpaceSelector::from(space),
            };
            alerts::send(to, None, text, Vec::new())
                .send(connector)
                .await?;
        }
        Write::Rename { space, name } => {
            spaces::rename_space(SpaceSelector::from(space), name)
                .send(connector)
                .await?;
        }
        Write::Start(start) => {
            let launched = launches::launch(connector, launch(start)).await?;
            return Ok(Accepted {
                created: Some(launched.space.id),
                ..Accepted::default()
            });
        }
    }
    Ok(Accepted::default())
}

/// What `shoal start <repository> [--branch <branch>] -- <task>` sends. It
/// stays on this machine: the local daemon's subscription reports only its
/// own spaces, so Quay could not show a space placement put elsewhere.
fn launch(start: Start) -> Launch {
    Launch {
        target: Some(StartTarget::Repository(start.repository.to_string())),
        branch: start.branch,
        task: vec![start.task],
        needs_this_machine: true,
        ..Launch::default()
    }
}

#[cfg(test)]
mod tests;
