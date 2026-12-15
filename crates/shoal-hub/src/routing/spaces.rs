use std::sync::Arc;

use anyhow::{Context as _, Result};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::{
    approvals::OutsideReach,
    hub::{
        Member,
        directory::{Directory, Keeps, Listed},
        link::Reply,
        routing::{Answered, Delivery, Forwarded, Vouched},
    },
    protocol::{
        Body, ErrorCode, Forwarding, Operation, Response, SpaceMethod, Target, attaches_files,
    },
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

pub(crate) enum Routed {
    To(Box<Passed>),
    Answered(Box<Body>),
    BlockerRepository { space: SpaceId, origin: String },
    NoSpace,
}

pub(crate) struct Passed {
    pub machine: Member,
    pub request: Forwarded,
    pub delivery: Delivery,
}

impl Hub {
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
                Routed::BlockerRepository { space, origin } => {
                    Ok(Reply::BlockerRepository { space, origin })
                }
                Routed::NoSpace => Ok(Reply::NoSpace),
            }
        };
        passed.await.or_else(|error| answered(refusal(&error)))
    }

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
                Routed::BlockerRepository { space, origin } => {
                    Ok(Reply::BlockerRepository { space, origin })
                }
                Routed::NoSpace => Ok(Reply::NoSpace),
            }
        };
        passed.await.or_else(|error| answered(refusal(&error)))
    }

    pub(crate) async fn resolve_route(
        &self,
        daemon: &dyn Daemon,
        from: &Member,
        space: &SpaceSelector,
        request: Forwarded,
    ) -> Result<Routed> {
        let operation: Operation = serde_json::from_value(request.method.clone())
            .context("unreadable forwarded request")?;
        // A report lists a space and spends its spare in one write. Reading
        // the holder first leaves no moment when neither read finds it.
        let holder = self.number_holder(space);
        let directory = self.local_directory(daemon).await?;
        if let Operation::Space(SpaceMethod::SetSpace { .. }) = &operation
            && let Some((machine, id)) = edit_owner(&directory, space)
        {
            return to_claimant(machine, id, space, request);
        }
        if let Some(routed) = self
            .answer_pooled(
                daemon,
                &directory,
                space,
                (&operation, &request.caller),
                from,
            )
            .await?
        {
            return Ok(routed);
        }
        if !matches!(operation.target(), Some(Target::Record(_)))
            && let Some(owner) = listed_elsewhere(&directory, &from.id, space)?
        {
            return to_owner(&directory, owner, space, operation, request);
        }
        match unlisted_machine(&directory, &from.id, (space, holder.as_ref()), &operation) {
            Some(machine) => to_machine(machine, space, &operation, request),
            None => Ok(Routed::NoSpace),
        }
    }

    fn number_holder(&self, space: &SpaceSelector) -> Option<MemberId> {
        let SpaceSelector::Number(number) = space else {
            return None;
        };
        crate::directory::number_holder(&self.store.state(), *number).cloned()
    }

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

/// Several machines may list the number while the hub renumbers one of
/// them.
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

pub(crate) fn pooled_in(directory: &Directory, space: &SpaceSelector) -> Option<(Member, Listed)> {
    let listed = (directory.pooled.iter())
        .find(|listed| space.selects(&listed.space.id, listed.space.number))?;
    let machine = directory.machine(&listed.machine)?.clone();
    Some((machine, listed.clone()))
}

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

fn edit_owner<'a>(
    directory: &'a Directory,
    space: &SpaceSelector,
) -> Option<(&'a Member, &'a SpaceId)> {
    let pooled = directory
        .pooled
        .iter()
        .find(|entry| space.selects(&entry.space.id, entry.space.number));
    let claim = directory.claimed.iter().find(|claim| {
        claim.selected_by(space) || pooled.is_some_and(|entry| entry.space.id == claim.space)
    })?;
    Some((directory.machine(&claim.machine)?, &claim.space))
}

fn to_claimant(
    machine: &Member,
    id: &SpaceId,
    space: &SpaceSelector,
    mut request: Forwarded,
) -> Result<Routed> {
    bind_space(&mut request.method, space, id)?;
    request.space = Some(id.clone());
    Ok(Routed::To(Box::new(Passed {
        machine: machine.clone(),
        request,
        delivery: Delivery::Now,
    })))
}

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

/// The other machine than `asker` that has the space `space` names though
/// `directory` lists it nowhere: `holder`, which holds its number, or for a
/// removed space the one keeping what `operation` reads of it.
fn unlisted_machine(
    directory: &Directory,
    asker: &MemberId,
    (space, holder): (&SpaceSelector, Option<&MemberId>),
    operation: &Operation,
) -> Option<Member> {
    let held = holder.and_then(|holder| held_elsewhere(directory, asker, holder));
    held.or_else(|| {
        (operation.kept()).and_then(|keeps| kept_elsewhere(directory, asker, space, keeps))
    })
}

fn held_elsewhere(directory: &Directory, asker: &MemberId, holder: &MemberId) -> Option<Member> {
    let machine = directory.machine(holder)?;
    (holder != asker && machine.connected).then(|| machine.clone())
}

fn to_machine(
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

fn prepared(mut operation: Operation, listed: &Listed) -> Result<(serde_json::Value, bool)> {
    operation.pin_item(&listed.space.approvals);
    let pinned = !operation.names_unpinned_item();
    Ok((serde_json::to_value(operation)?, pinned))
}

/// Only the request's own space or workspace field changes, never what it
/// carries, such as a workflow's inputs.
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

fn answered(body: Body) -> Result<Reply> {
    let frames = frames(body)?;
    Ok(Reply::Answered(Answered { frames }))
}

pub(crate) fn frames(body: Body) -> Result<Vec<serde_json::Value>> {
    let frames = Response::new(0, body).frames()?;
    let frames = frames.into_iter().map(serde_json::to_value);
    Ok(frames.collect::<Result<_, _>>()?)
}

pub(crate) fn refusal(error: &anyhow::Error) -> Body {
    let code = Reason::of(error).map_or(ErrorCode::OperationFailed, Reason::code);
    Body::error(code, format!("{error:#}"))
}

/// Callers tell these apart from a refusal by the error's type.
fn in_transit(error: &anyhow::Error) -> bool {
    (error.chain()).any(|cause| cause.is::<session::Unsent>() || cause.is::<session::Unanswered>())
}

fn naming_restore(error: anyhow::Error, space: &SpaceSelector) -> anyhow::Error {
    let reason = Reason::of(&error).unwrap_or(Reason::NotReady);
    let message = format!("{error:#}, or take it over here with shoal restore {space}");
    Refusal::new(reason, message).into()
}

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
