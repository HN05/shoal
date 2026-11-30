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
    config::modes::ModeName,
    launches::{Launch, StartTarget},
    model::SpaceKind,
    protocol::AlertTarget,
    space_names::SpaceSelector,
    threads::{NewPost, ThreadNumber},
};

use crate::reason;

/// Send `write`, answering with whether the daemon accepted it.
pub(crate) async fn send(connector: &Connector, id: WriteId, write: Write) -> Msg {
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
        Write::Decide { approval, approve } => {
            let details = ProposalDecision::default();
            approvals::decide(connector, approval, approve, None, details, BTreeMap::new()).await?;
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
            });
        }
    }
    Ok(Accepted::default())
}

/// What `shoal start` would send for `start`: a worker in a workspace on
/// its branch, or a chat.
fn launch(start: Start) -> Launch {
    let mode = match start.environment {
        SpaceKind::Workspace => ModeName::DEFAULT,
        SpaceKind::Chat => ModeName::CHAT,
    };
    Launch {
        target: Some(StartTarget::Repository(start.repository.to_string())),
        branch: start.branch,
        mode: Some(mode),
        task: vec![start.task],
        ..Launch::default()
    }
}

#[cfg(test)]
mod tests;
