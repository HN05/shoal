//! Answering a request for a space this machine does not have, through the
//! hub, which routes it to the machine that has the space, as
//! `docs/design/hub.md` describes. A request another machine forwarded here
//! is never forwarded again.

mod listings;
mod written;

use anyhow::Result;
use shoal_protocol::{
    devices::VouchedDevice,
    protocol::{self, Body, Forwarding, Operation, Response, Target},
    scope_tokens::ScopeToken,
    space_names::SpaceSelector,
};
use tokio::net::UnixStream;

use super::{
    Manager, Server,
    answer::{self, OperationGuard},
    hub_service::{Elsewhere, Unanswered},
    relayed::Relayed,
    scope::Caller,
};
use crate::refusal::Refusal;

/// Where a request goes before this machine handles it.
pub(super) enum Routed {
    /// This machine handles it: it has the space the request targets, or
    /// the request targets none another machine could have.
    Here,
    /// The hub has no other machine with the space it targets, so this
    /// machine handles it without asking the hub again.
    NoMachine,
    /// Another machine's answer, through the hub, or why it has none.
    Elsewhere(Result<Elsewhere>),
}

/// Where `operation` goes: through the hub, which finds the machine that
/// has the space it targets, when this machine has none of that space. A
/// request whose scope token this machine does not know stays, for its
/// scope check to refuse.
pub(super) async fn route(
    manager: &Manager,
    routing: Option<&Routing<'_>>,
    operation: &Operation,
    listing_on: Option<&shoal_protocol::hub::Location>,
) -> Routed {
    let Some(routing) = routing else {
        return Routed::Here;
    };
    if let Some(location) = listing_on {
        return listings::route(manager, routing, operation, location).await;
    }
    let Some(target) = operation.target() else {
        return Routed::Here;
    };
    let Some(space) = target_space(target, routing.scope) else {
        return Routed::Here;
    };
    if !manager.hub.reaches_other_machines(manager) {
        return Routed::Here;
    }
    if matches!(target, Target::Record(_)) && manager.spaces.keeps_record(&space) {
        return Routed::Here;
    }
    // One this machine cannot read is left to its handler's refusal.
    if manager.spaces.holds_space(&space).await.unwrap_or(true) {
        return Routed::Here;
    }
    let Ok(Some(caller)) = routing.caller(manager).await else {
        return Routed::Here;
    };
    let checked = super::requests::checked_before_routing(manager, &caller, operation);
    if let Err(error) = checked.await {
        return Routed::Elsewhere(Err(error));
    }
    match ask_elsewhere(manager, routing, &space, &caller).await {
        Some(answered) => Routed::Elsewhere(answered),
        None => Routed::NoMachine,
    }
}

/// The space `target` is in, for a request from `scope`; none where a
/// space's process acts in its own.
fn target_space(target: Target<'_>, scope: Option<&ScopeToken>) -> Option<SpaceSelector> {
    match target {
        Target::Space(space)
        | Target::Files(space)
        | Target::Removable(space)
        | Target::Record(space) => Some(space.clone()),
        Target::Item(number) => Some(SpaceSelector::Number(number.space)),
        Target::Acting(_) if scope.is_some() => None,
        Target::Acting(space) => Some(space.clone()),
    }
}

/// The answer the machine the hub routes `routing`'s request for `space` to
/// gives `caller`; none when no other machine has the space.
async fn ask_elsewhere(
    manager: &Manager,
    routing: &Routing<'_>,
    space: &SpaceSelector,
    caller: &Caller,
) -> Option<Result<Elsewhere>> {
    let method = match written::resolved_here(manager, caller, &routing.method).await {
        Ok(method) => method,
        Err(error) => return Some(Err(error)),
    };
    let unanswered = Unanswered {
        method,
        forwarding: routing.forwarding,
        caller,
    };
    (manager.hub)
        .answer_elsewhere(manager, &manager.forges, space, unanswered)
        .await
}

/// What a request for a space elsewhere goes on with: its method as its
/// caller sent it, before its scope narrowed it, and its scope token or the
/// device the gateway vouched for.
pub(super) struct Routing<'a> {
    method: serde_json::Value,
    forwarding: Forwarding,
    scope: Option<&'a ScopeToken>,
    device: Option<VouchedDevice>,
}

impl<'a> Routing<'a> {
    /// How `operation`, sent under `scope` or by `device`, goes to another
    /// machine; none for a request another machine forwarded here.
    pub(super) fn of(
        server: &Server,
        operation: &Operation,
        scope: Option<&'a ScopeToken>,
        device: Option<VouchedDevice>,
    ) -> Result<Option<Self>> {
        if scope.is_some_and(|token| server.manager.hub.vouched_caller(token).is_some()) {
            return Ok(None);
        }
        Ok(Some(Self {
            method: serde_json::to_value(operation)?,
            forwarding: operation.forwarding(),
            scope,
            device,
        }))
    }

    async fn caller(&self, manager: &Manager) -> Result<Option<Caller>> {
        sent_by(manager, self.scope, self.device.as_ref()).await
    }
}

/// The caller that sent a request: `device`, else the one `scope` stands
/// for, the user's without one; none for a token this daemon does not
/// know, such as an expired one.
async fn sent_by(
    manager: &Manager,
    scope: Option<&ScopeToken>,
    device: Option<&VouchedDevice>,
) -> Result<Option<Caller>> {
    match (device, scope) {
        (Some(device), _) => Ok(Some(Caller::device(device.clone()))),
        (None, Some(token)) => manager.coordination.caller(manager, token).await,
        (None, None) => Ok(Some(Caller::root().clone())),
    }
}

/// A request that failed here, which another machine may answer instead.
pub(super) struct Failed<'a> {
    pub error: &'a anyhow::Error,
    /// The answer it got here.
    pub refused: Body,
    /// How it goes to another machine; none once the hub was asked.
    pub routing: Option<Routing<'a>>,
    /// Its caller, when its scope accepted it.
    pub caller: Option<Caller>,
    /// The daemon operation it holds while it is answered.
    pub operation: OperationGuard,
}

/// Answer the request `request_id`, which failed with `error`, from the
/// machine that has the space `error` names when another one does, else
/// with `refused`, the answer it got here.
pub(super) async fn answer(
    mut stream: UnixStream,
    server: &Server,
    request_id: u64,
    failed: Failed<'_>,
) -> Result<()> {
    let Failed {
        error,
        refused,
        routing,
        caller,
        operation,
    } = failed;
    let (Some(routing), Some(space)) = (routing, Refusal::absent_space(error)) else {
        return reply(&mut stream, request_id, refused).await;
    };
    let caller = match caller {
        Some(caller) => caller,
        None => match routing.caller(&server.manager).await? {
            Some(caller) => caller,
            // A token this daemon does not know vouches for no one.
            None => return reply(&mut stream, request_id, refused).await,
        },
    };
    match ask_elsewhere(&server.manager, &routing, space, &caller).await {
        None => reply(&mut stream, request_id, refused).await,
        Some(answered) => {
            let request = (request_id, routing.scope);
            write(stream, server, request, answered, operation).await
        }
    }
}

/// Write `answered`, another machine's answer to the request `request_id`
/// sent under `scope`, or why it has none. The request holds `operation`
/// while its answer is written.
pub(super) async fn write(
    mut stream: UnixStream,
    server: &Server,
    (request_id, scope): (u64, Option<&ScopeToken>),
    answered: Result<Elsewhere>,
    operation: OperationGuard,
) -> Result<()> {
    match answered {
        Err(error) => reply(&mut stream, request_id, answer::failure(&error)).await,
        Ok(Elsewhere::Queued(queued)) => reply(&mut stream, request_id, Body::Queued(queued)).await,
        Ok(Elsewhere::Answered(frames)) => relay(&mut stream, request_id, frames).await,
        Ok(Elsewhere::Streamed(incoming)) => {
            // It goes on, so it holds no operation, which would hold off a
            // restart meanwhile, but while it writes.
            drop(operation);
            let relayed = Relayed {
                manager: &server.manager,
                request_id,
                scope,
                held: false,
            };
            let (mut reader, mut writer) = stream.into_split();
            relayed.relay(&mut reader, &mut writer, incoming).await
        }
        Ok(Elsewhere::Duplex(incoming, outgoing)) => {
            drop(operation);
            let relayed = Relayed {
                manager: &server.manager,
                request_id,
                scope,
                held: false,
            };
            relayed.relay_duplex(stream, incoming, outgoing).await
        }
    }
}

async fn reply(
    stream: &mut (impl tokio::io::AsyncWrite + Unpin),
    request_id: u64,
    body: Body,
) -> Result<()> {
    shoal_daemon_base::frames::write_frames(stream, Response::new(request_id, body)).await
}

/// Write the frames another machine's daemon answered with, as the answer
/// to `request_id`.
async fn relay(
    stream: &mut UnixStream,
    request_id: u64,
    frames: Vec<serde_json::Value>,
) -> Result<()> {
    for mut frame in frames {
        frame["id"] = request_id.into();
        protocol::write(stream, &frame).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
