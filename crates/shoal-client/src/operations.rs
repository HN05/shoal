use std::collections::BTreeMap;

use anyhow::Result;
use tokio::io::BufReader;

use crate::connection::Stream;

use crate::connection::{self, Daemon};
use shoal_protocol::forge::items::{create::PullOptions, reference::ItemInput};
use shoal_protocol::links::approved_push::{ApprovedPushAction, ApprovedPushEvent};
use shoal_protocol::links::pull_opening::{PullOpeningAction, PullOpeningEvent};
use shoal_protocol::links::revert::{RevertAction, RevertEvent};
use shoal_protocol::protocol::{
    Body, OperationMethod, Responses,
    operations::merge::{MergeAction, MergeEvent},
    operations::preparation::{PreparationAction, PreparationEvent},
    operations::unmerge::UnmergeStepped,
    operations::{Ended, OperationEvent, OperationRef, OperationSpec, Report, Started},
};
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::transfer::{DeferredMove, MoveOrder};

#[derive(Debug, Clone)]
pub enum Followed<E = Ended> {
    Event(OperationEvent),
    /// How it ended; nothing follows.
    Ended(E),
}

pub struct Following {
    stream: Responses<BufReader<Stream>>,
}

impl Following {
    /// Follow `operation` from its `after`th event, failing at once when
    /// the daemon refuses.
    pub async fn open(daemon: &impl Daemon, operation: OperationRef, after: u64) -> Result<Self> {
        let method = OperationMethod::FollowOperation { operation, after };
        let (stream, body) = connection::open_buffered(daemon, method).await?;
        <()>::try_from(body)?;
        Ok(Self {
            stream: Responses::new(stream),
        })
    }

    /// The next event, or the operation's end. Cancelling it, as
    /// `tokio::select!` does, loses no event. A daemon that goes away ends
    /// following with an error.
    pub async fn next(&mut self) -> Result<Followed> {
        let response = match self.stream.next().await {
            Err(error) if connection::stream_closed(&error) => {
                anyhow::bail!("lost the daemon while following the operation, which continues")
            }
            response => response?,
        };
        match response.body.into_result()? {
            Body::OperationEvent(event) => Ok(Followed::Event(event)),
            Body::OperationEnded(ended) => Ok(Followed::Ended(ended)),
            body => Err(body.unexpected("OperationEvent")),
        }
    }
}

pub enum MoveStarted {
    Following(String, Box<Following>),
    /// It starts once the turn of the agent it would stop ends.
    AfterTurn(DeferredMove),
}

impl Following {
    /// Start the move `order` with `env` on the machine of its spaces and
    /// follow it from its start, returning its ID with it, unless it waits
    /// for the turn of the agent it would stop.
    pub async fn start_move(
        daemon: &impl Daemon,
        order: MoveOrder,
        env: BTreeMap<String, String>,
    ) -> Result<MoveStarted> {
        let method = OperationMethod::StartMove {
            order: Box::new(order),
            env: Some(env),
        };
        let (stream, body) = connection::open_buffered(daemon, method).await?;
        if let Body::MoveAfterTurn(deferred) = body {
            return Ok(MoveStarted::AfterTurn(deferred));
        }
        let Started { id } = Started::try_from(body)?;
        let stream = Responses::new(stream);
        Ok(MoveStarted::Following(id, Box::new(Self { stream })))
    }
}

pub fn move_request(order: MoveOrder) -> connection::Prepared<Started> {
    connection::Prepared::new(OperationMethod::StartMove {
        order: Box::new(order),
        env: None,
    })
}

/// Start `spec` with `env`, returning the started operation's ID to follow.
/// Without `env`, it runs in the daemon's environment.
pub async fn start(
    daemon: &impl Daemon,
    spec: OperationSpec,
    env: Option<BTreeMap<String, String>>,
) -> Result<String> {
    let Started { id } = start_request(spec, env).send(daemon).await?;
    Ok(id)
}

pub fn start_request(
    spec: OperationSpec,
    env: Option<BTreeMap<String, String>>,
) -> connection::Prepared<Started> {
    connection::Prepared::new(OperationMethod::StartOperation { spec, env })
}

/// Revert the merged PR `pr`, else `space`'s linked PR, from `space`, its
/// worker running in `env`, answering with the operation to follow.
pub fn start_revert(
    space: SpaceSelector,
    pr: Option<ItemInput>,
    options: PullOptions,
    env: Option<BTreeMap<String, String>>,
) -> connection::Prepared<Started> {
    connection::Prepared::new(OperationMethod::StartRevert {
        space,
        pr,
        options,
        env,
    })
}

/// From the worker `worker` of the revert `revert`: report `event`, what
/// its last step did, and return the step it takes next.
pub async fn step_revert(
    daemon: &impl Daemon,
    (revert, worker): (i64, String),
    event: RevertEvent,
) -> Result<RevertAction> {
    let method = OperationMethod::StepRevert {
        revert,
        worker,
        event,
    };
    connection::request(daemon, method).await
}

/// Push the branch of `workspace` and open its PR with `options`, its
/// worker running in `env`, answering with the operation to follow.
pub fn start_pull_opening(
    workspace: SpaceSelector,
    options: PullOptions,
    env: Option<BTreeMap<String, String>>,
) -> connection::Prepared<Started> {
    connection::Prepared::new(OperationMethod::StartPullOpening {
        workspace,
        options,
        env,
    })
}

/// From the worker `worker` of the PR opening `opening`: report `event`,
/// what its last step did, and return the step it takes next.
pub async fn step_pull_opening(
    daemon: &impl Daemon,
    (opening, worker): (i64, String),
    event: PullOpeningEvent,
) -> Result<PullOpeningAction> {
    let method = OperationMethod::StepPullOpening {
        opening,
        worker,
        event,
    };
    connection::request(daemon, method).await
}

/// From the worker `worker` of the approved push `push`: report `event`,
/// what its push did, and return the step it takes next.
pub async fn step_approved_push(
    daemon: &impl Daemon,
    (push, worker): (i64, String),
    event: ApprovedPushEvent,
) -> Result<ApprovedPushAction> {
    let method = OperationMethod::StepApprovedPush {
        push,
        worker,
        event,
    };
    connection::request(daemon, method).await
}

/// From the worker `worker` of a workspace's preparation: report `event`,
/// how its last step went, and return the step it takes next.
pub async fn step_preparation(
    daemon: &impl Daemon,
    worker: String,
    event: PreparationEvent,
) -> Result<PreparationAction> {
    let method = OperationMethod::StepPreparation { worker, event };
    connection::request(daemon, method).await
}

/// From the worker `worker` of a workspace's unmerge: have the daemon take
/// the step the unmerge stands at, and return whether it goes on.
pub async fn step_unmerge(daemon: &impl Daemon, worker: String) -> Result<UnmergeStepped> {
    connection::request(daemon, OperationMethod::StepUnmerge { worker }).await
}

/// From the worker `worker` of a local merge: report `event`, how its last
/// step went, and return the step it takes next.
pub async fn step_merge(
    daemon: &impl Daemon,
    worker: String,
    event: MergeEvent,
) -> Result<MergeAction> {
    let method = OperationMethod::StepMerge { worker, event };
    connection::request(daemon, method).await
}

pub async fn cancel(daemon: &impl Daemon, operation: OperationRef) -> Result<()> {
    connection::request(daemon, OperationMethod::CancelOperation { operation }).await
}

pub async fn report(daemon: &impl Daemon, id: String, report: Report) -> Result<()> {
    connection::request(daemon, OperationMethod::ReportProgress { id, report }).await
}

#[cfg(test)]
mod tests;
