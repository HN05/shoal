use std::collections::BTreeMap;

use anyhow::Result;
use quay_core::{
    Msg,
    starts::StartOf,
    writes::{Accepted, Start, Write, WriteId},
};
use shoal_client::{alerts, approvals, connection::Connector, launches, spaces, threads};
use shoal_protocol::{
    approvals::ProposalDecision,
    launches::Launch,
    protocol::{AlertTarget, LaunchAnswer},
    space_names::SpaceSelector,
    threads::{Answer, NewPost, ThreadNumber},
};

use tokio::sync::mpsc;

use crate::{agents, reason, removing, starting};
use shoal_protocol::references::WrittenIn;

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
            let posted = threads::post(
                connector,
                thread,
                None,
                post,
                attachments,
                code,
                changes,
                None,
                WrittenIn::HERE,
            );
            posted.await?;
        }
        Write::Pick(pick) => {
            let answer = Answer {
                post: Some(pick.post),
                action: pick.action,
                ..Answer::default()
            };
            threads::answer(connector, ThreadNumber::Full(pick.thread), answer, None).await?;
        }
        Write::ReadAlerts(marked) => alerts::mark_shown_read(connector, &marked).await?,
        Write::Decide { shown, approve } => {
            let (number, shown) = (shown.number(), Box::new(shown.request().clone()));
            let details = ProposalDecision::default();
            let decided = approvals::decide(
                connector,
                number.into(),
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
        Write::Interrupt { space } => agents::interrupt(connector, space).await?,
        Write::Resume { space } => {
            return Ok(Accepted {
                stopped_commands: agents::resume(connector, space).await?,
                ..Accepted::default()
            });
        }
        Write::Message { space, text } => {
            let to = AlertTarget::Space {
                space: SpaceSelector::from(space),
            };
            // The user's message, which the agent answers at once.
            alerts::send(to, None, WrittenIn::HERE, text, Vec::new(), true)
                .send(connector)
                .await?;
        }
        Write::Remove {
            space,
            unsaved,
            pooled,
        } => removing::remove(connector, space, unsaved, pooled).await?,
        Write::Rename { space, name } => {
            spaces::set_space(
                SpaceSelector::from(space),
                shoal_protocol::protocol::SpaceChange::name(name),
            )
            .send(connector)
            .await?;
        }
        Write::Start(start) => {
            let created = match launches::launch(connector, launch(start)).await? {
                LaunchAnswer::Launched(launched) => launched.space.id,
                LaunchAnswer::Pooled(pooled) => pooled.space.id,
            };
            return Ok(Accepted {
                created: Some(created),
                ..Accepted::default()
            });
        }
    }
    Ok(Accepted::default())
}

/// The start the daemon is asked for. One without a task leaves the task
/// to the item it starts on.
fn launch(start: Start) -> Launch {
    let of = StartOf {
        repository: start.repository,
        item: start.item.map(|titled| titled.item),
    };
    Launch {
        branch: start.branch,
        task: Some(start.task)
            .filter(|task| !task.is_empty())
            .into_iter()
            .collect(),
        mode: start.mode,
        agent: start.agent,
        ..starting::launch_on(&of)
    }
}

#[cfg(test)]
mod tests;
