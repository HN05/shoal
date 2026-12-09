//! The hub's routing of a request by the space it names: it resolves the
//! space in its directory and passes the request to the machine that has it,
//! as `docs/design/hub.md` describes.
use std::sync::Arc;

use anyhow::{Context as _, Result};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::{
    approvals::OutsideReach,
    hub::{
        Member, MemberKind,
        directory::{Directory, Keeps, Listed},
        link::Reply,
        routing::{Answered, Delivery, Forwarded, Vouched},
    },
    protocol::{Body, ErrorCode, Forwarding, Operation, Response, attaches_files},
    space_names::SpaceSelector,
    status::ReportedStatus,
};

use shoal_daemon_base::callers::reach::{Answer, Placement, Question, Stances};

use crate::{
    Hub,
    daemon::Daemon,
    log,
    refusal::{Reason, Refusal},
    routing::files_stay_here,
    session,
    streams::Answering,
    tree::reaches_in,
};

/// Where the hub sends a request for a space, once it resolved the space.
pub(crate) enum Routed {
    /// The request as it goes to the machine that has the space.
    To(Box<Passed>),
    /// The hub's own answer, as what an offline machine last reported.
    Answered(Box<Body>),
    /// No machine but the asker's has the space.
    NoSpace,
}

/// A request as the hub passes it on: to `machine`, delivered there with
/// `delivery`.
pub(crate) struct Passed {
    pub machine: Member,
    pub request: Forwarded,
    pub delivery: Delivery,
}

impl Hub {
    /// The reply to `request`, which the member `from` sends for the space
    /// `space` names: the answer of the machine that has it, a request held
    /// for that machine while it is offline, or [`Reply::NoSpace`]. A
    /// refusal is an answer, which keeps its reason.
    pub(crate) async fn route_to_space(
        &self,
        daemon: &dyn Daemon,
        from: &Member,
        space: &SpaceSelector,
        request: Forwarded,
    ) -> Result<Reply> {
        let passed = async {
            match self.resolve_route(daemon, from, space, request).await? {
                Routed::To(passed) => {
                    let Passed {
                        machine,
                        request,
                        delivery,
                    } = *passed;
                    let sent = self.send_to(daemon, from, &machine, request, delivery);
                    sent.await
                        .map_err(|error| unanswered(&machine, space, error))
                }
                Routed::Answered(body) => answered(*body),
                Routed::NoSpace => Ok(Reply::NoSpace),
            }
        };
        passed.await.or_else(|error| answered(refusal(&error)))
    }

    /// The reply to `request`, whose answer goes on, which the member `from`
    /// sends for the space `space` names on its call's stream `answering`:
    /// [`Reply::Streaming`] once the machine that has the space
    /// answers there, else as [`Self::route_to_space`] replies.
    pub(crate) async fn route_stream_to_space(
        self: &Arc<Self>,
        daemon: &Arc<dyn Daemon>,
        from: &Member,
        space: &SpaceSelector,
        request: Forwarded,
        answering: Answering,
    ) -> Result<Reply> {
        let passed = async {
            match self.resolve_route(&**daemon, from, space, request).await? {
                Routed::To(passed) => {
                    let Passed {
                        machine, request, ..
                    } = *passed;
                    let streamed = self.stream_to(daemon, &machine, request, answering).await;
                    // Refusals of the request itself come on the stream, so
                    // what fails here is reaching the machine.
                    streamed.map_err(|error| Refusal::wrap(Reason::MachineUnreachable, error))
                }
                Routed::Answered(body) => answered(*body),
                Routed::NoSpace => Ok(Reply::NoSpace),
            }
        };
        passed.await.or_else(|error| answered(refusal(&error)))
    }

    /// Where `request` from the member `from` for the space `space` names
    /// goes, as the hub's directory lists the space: to the other machine
    /// that has it, or for a removed space's record or files to the machine
    /// that keeps them. A device's goes as the user's, whatever it vouches.
    pub(crate) async fn resolve_route(
        &self,
        daemon: &dyn Daemon,
        from: &Member,
        space: &SpaceSelector,
        mut request: Forwarded,
    ) -> Result<Routed> {
        if from.kind == MemberKind::Device {
            super::from_device(&mut request)?;
        }
        let operation: Operation = serde_json::from_value(request.method.clone())
            .context("unreadable forwarded request")?;
        let directory = self.local_directory(daemon).await?;
        if let Some(body) = self
            .answer_pooled(
                daemon,
                &directory,
                space,
                (&operation, &request.caller),
                from,
            )
            .await?
        {
            return Ok(Routed::Answered(Box::new(body)));
        }
        if let Some(owner) = listed_elsewhere(&directory, &from.id, space)? {
            return to_owner(&directory, owner, space, operation, request);
        }
        let keeper =
            (operation.kept()).and_then(|keeps| kept_elsewhere(&directory, &from.id, space, keeps));
        match keeper {
            Some(machine) => to_keeper(machine, space, &operation, request),
            None => Ok(Routed::NoSpace),
        }
    }

    /// Send `request` from the member `from` to `machine` with `delivery`.
    /// A refusal while that machine is offline names the takeover of the
    /// space where the hub keeps a package of it.
    async fn send_to(
        &self,
        daemon: &dyn Daemon,
        from: &Member,
        machine: &Member,
        request: Forwarded,
        delivery: Delivery,
    ) -> Result<Reply> {
        let id = request.space.clone();
        match (
            self.pass_on(daemon, from, machine, request, delivery).await,
            id,
        ) {
            (Err(error), Some(id)) if !machine.connected => {
                Err(self.naming_takeover(daemon, &id, error).await)
            }
            (sent, _) => sent,
        }
    }

    /// `error`, the refusal of a request for the space `id` whose machine
    /// is offline, naming `shoal restore`, which takes the space over on the
    /// caller's machine, where the hub keeps a package of it.
    async fn naming_takeover(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        error: anyhow::Error,
    ) -> anyhow::Error {
        if in_transit(&error) {
            return error;
        }
        match self.kept_package(daemon, id).await {
            Ok(Some(_)) => naming_restore(error, &self.shown_space(id).await),
            Ok(None) => error,
            Err(lookup) => {
                log!("hub: could not ask for a package of space {id}: {lookup:#}");
                error
            }
        }
    }
}

/// The machine other than `asker` that `directory` lists the space `space`
/// names on, with its listing; refused when several do, as while the hub
/// renumbers one of them.
pub(crate) fn listed_elsewhere(
    directory: &Directory,
    asker: &MemberId,
    space: &SpaceSelector,
) -> Result<Option<(Member, Listed)>> {
    let mut listed = (directory.spaces.iter()).filter(|listed| {
        &listed.machine != asker && space.selects(&listed.space.id, listed.space.number)
    });
    let listed = match (listed.next(), listed.next()) {
        (Some(listed), None) => listed.clone(),
        (None, _) => return Ok(None),
        (Some(_), Some(_)) => {
            let message = format!(
                "several other machines have a space {space}; name it by the ID shoal list --json shows"
            );
            return Err(Refusal::new(Reason::NotFound, message).into());
        }
    };
    let machine = directory.machine(&listed.machine).cloned();
    Ok(machine.map(|machine| (machine, listed)))
}

/// The space `space` names among those that wait in the hub's pool, with
/// the hub's machine, which lists them.
pub(crate) fn pooled_in(directory: &Directory, space: &SpaceSelector) -> Option<(Member, Listed)> {
    let listed = (directory.pooled.iter())
        .find(|listed| space.selects(&listed.space.id, listed.space.number))?;
    let machine = directory.machine(&listed.machine)?.clone();
    Some((machine, listed.clone()))
}

/// The other machine than `asker` that keeps what `keeps` says of the
/// removed space `space` names by its ID, as `directory` lists it.
pub(crate) fn kept_elsewhere(
    directory: &Directory,
    asker: &MemberId,
    space: &SpaceSelector,
    keeps: Keeps,
) -> Option<Member> {
    let id = space.given_id()?;
    let kept = (directory.kept.iter())
        .find(|kept| &kept.space == id && kept.keeps == keeps && &kept.machine != asker);
    directory.machine(&kept?.machine).cloned()
}

/// `request`, whose method is `operation`, as it goes to the machine of
/// `owner`, which lists the space `space` names in `directory`, or the hub's
/// own answer while that machine is offline, for a request that takes what
/// it last reported.
fn to_owner(
    directory: &Directory,
    (machine, listed): (Member, Listed),
    space: &SpaceSelector,
    operation: Operation,
    request: Forwarded,
) -> Result<Routed> {
    let forwarding = operation.forwarding();
    let request = forwardable(&operation, request, space, &machine)?;
    if forwarding == Forwarding::Reported && !machine.connected {
        let reported = reported(directory, &listed, &machine, space, &request.caller)?;
        return Ok(Routed::Answered(Box::new(reported)));
    }
    let (mut method, pinned) = prepared(operation, &listed)?;
    // An item named by number alone goes only while its machine is there to
    // read the number as it is meant now.
    let delivery = match (forwarding, pinned) {
        (Forwarding::Queued, true) => Delivery::Queued,
        _ => Delivery::Now,
    };
    // A number another space there may take while it waits, never an ID.
    bind_space(&mut method, space, &listed.space.id)?;
    Ok(Routed::To(Box::new(Passed {
        request: Forwarded {
            method,
            space: Some(listed.space.id.clone()),
            ..request
        },
        machine,
        delivery,
    })))
}

/// `request`, whose method is `operation`, for what `machine` keeps of the
/// removed space `space` names by its ID.
fn to_keeper(
    machine: Member,
    space: &SpaceSelector,
    operation: &Operation,
    request: Forwarded,
) -> Result<Routed> {
    let request = forwardable(operation, request, space, &machine)?;
    Ok(Routed::To(Box::new(Passed {
        request: Forwarded {
            space: space.given_id().cloned(),
            ..request
        },
        machine,
        delivery: Delivery::Now,
    })))
}

/// `request`, whose method is `operation`, as it goes to `machine` for the
/// space `space`; refused for one that stays on the caller's machine or
/// attaches files there.
fn forwardable(
    operation: &Operation,
    request: Forwarded,
    space: &SpaceSelector,
    machine: &Member,
) -> Result<Forwarded> {
    if operation.forwarding() == Forwarding::Never {
        let message = format!(
            "space {space} runs on machine {}, and this command acts only on the machine it runs on; run it there",
            machine.name
        );
        return Err(Refusal::new(Reason::NotReady, message).into());
    }
    if attaches_files(&request.method) {
        let elsewhere = format!("space {space} runs on machine {}", machine.name);
        return Err(files_stay_here(&elsewhere));
    }
    Ok(request)
}

/// What the offline `machine` last reported of the space `space` names, as
/// `directory` lists it in `listed`. The space's process that `caller`
/// vouches for must control it, as the owning machine would check, which
/// refuses it as one the command may ask to control where its
/// `control_any_space` permission is `propose`.
fn reported(
    directory: &Directory,
    listed: &Listed,
    machine: &Member,
    space: &SpaceSelector,
    caller: &Vouched,
) -> Result<Body> {
    if let Vouched::Space(vouched) = caller {
        let id = &listed.space.id;
        let placement = Placement {
            own_subtree: reaches_in(directory, &vouched.space, id),
            ..Placement::granted(vouched.granted.as_deref(), |spaces| {
                spaces
                    .iter()
                    .any(|granted| reaches_in(directory, granted, id))
            })
        };
        let message = format!("space {space} is outside this space's scope");
        match Stances::vouched(vouched).answer(Question::Control, placement) {
            Answer::Yes => {}
            Answer::Ask(_) => {
                let asking = OutsideReach::asking(Question::Control, id.clone(), &message);
                return Ok(Body::OutsideReach(asking));
            }
            Answer::No => return Err(Refusal::new(Reason::NotFound, message).into()),
        }
    }
    Ok(Body::ReportedStatus(Box::new(ReportedStatus {
        space: listed.clone(),
        machine: machine.clone(),
        pooled: false,
    })))
}

/// The request `operation` as it goes to the machine of `listed`, and
/// whether it names every item it acts on as the hub lists it. An item the
/// caller named by number alone gets the name the hub lists it by.
fn prepared(mut operation: Operation, listed: &Listed) -> Result<(serde_json::Value, bool)> {
    operation.pin_item(&listed.space.approvals);
    let pinned = !operation.names_unpinned_item();
    Ok((serde_json::to_value(operation)?, pinned))
}

/// Name the space `selector` names in `method` by its ID `id`, in the
/// request's own space or workspace field, never in what it carries, such
/// as a workflow's inputs.
fn bind_space(
    method: &mut serde_json::Value,
    selector: &SpaceSelector,
    id: &SpaceId,
) -> Result<()> {
    let named = serde_json::to_value(selector)?;
    let bound = serde_json::to_value(SpaceSelector::id(id))?;
    let requests = method
        .as_object_mut()
        .into_iter()
        .flat_map(|request| request.values_mut());
    for fields in requests.filter_map(serde_json::Value::as_object_mut) {
        bind_fields(fields, &named, &bound);
        // A forge request's target, `{"space": {"space": ...}}`.
        if let Some(context) = fields
            .get_mut("space")
            .and_then(serde_json::Value::as_object_mut)
        {
            bind_fields(context, &named, &bound);
        }
        // An alert's target, `{"to": {"space": {"space": ...}}}`.
        if let Some(target) = (fields.get_mut("to"))
            .and_then(|to| to.get_mut("space"))
            .and_then(serde_json::Value::as_object_mut)
        {
            bind_fields(target, &named, &bound);
        }
    }
    Ok(())
}

/// Replace `named` with `bound` in the space and workspace fields of
/// `fields`.
fn bind_fields(
    fields: &mut serde_json::Map<String, serde_json::Value>,
    named: &serde_json::Value,
    bound: &serde_json::Value,
) {
    for key in ["space", "workspace"] {
        if fields.get(key) == Some(named) {
            fields.insert(key.to_owned(), bound.clone());
        }
    }
}

/// The hub's own answer `body`, as the reply that carries it.
fn answered(body: Body) -> Result<Reply> {
    let frames = frames(body)?;
    Ok(Reply::Answered(Answered { frames }))
}

/// The hub's own answer `body`, as the frames a daemon would write: pages,
/// or pieces of its JSON, where one frame cannot hold it.
pub(crate) fn frames(body: Body) -> Result<Vec<serde_json::Value>> {
    let frames = Response::new(0, body).frames()?;
    let frames = frames.into_iter().map(serde_json::to_value);
    Ok(frames.collect::<Result<_, _>>()?)
}

/// The answer to a request the hub refused with `error`, with the code of
/// its reason.
pub(crate) fn refusal(error: &anyhow::Error) -> Body {
    let code = Reason::of(error).map_or(ErrorCode::OperationFailed, Reason::code);
    Body::error(code, format!("{error:#}"))
}

/// Whether `error` is a call that never left or was never answered on its
/// way, which callers tell apart by its type, rather than a refusal.
fn in_transit(error: &anyhow::Error) -> bool {
    (error.chain()).any(|cause| cause.is::<session::Unsent>() || cause.is::<session::Unanswered>())
}

/// `error`, a refusal of a request for the offline machine's space that
/// `space` selects, with its reason, naming `shoal restore`, which takes the
/// space over.
fn naming_restore(error: anyhow::Error, space: &SpaceSelector) -> anyhow::Error {
    let reason = Reason::of(&error).unwrap_or(Reason::NotReady);
    let message = format!("{error:#}, or take it over here with shoal restore {space}");
    Refusal::new(reason, message).into()
}

/// `error`, of a request for the space `space` that `machine` runs: where
/// the machine received the request but did not answer in time, a refusal
/// saying that it may still carry it out.
fn unanswered(machine: &Member, space: &SpaceSelector, error: anyhow::Error) -> anyhow::Error {
    if !error.is::<session::Unanswered>() {
        return error;
    }
    let message = format!(
        "machine {} did not answer in time ({error:#}); the request may go on there, which shoal status {space} shows",
        machine.name
    );
    Refusal::new(Reason::MachineUnreachable, message).into()
}

#[cfg(test)]
mod tests;
