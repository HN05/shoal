//! A machine's side of a request for a space another joined machine owns,
//! which it forwards there through the hub.
use shoal_daemon_base::callers::reach::Question;
use shoal_daemon_base::callers::{Access, Caller, Requester};
use std::sync::Arc;

use anyhow::{Context as _, Result, anyhow, ensure};
use shoal_ids::member_ids::MemberId;
use shoal_protocol::files::Attacher;
use shoal_protocol::{
    hub::{
        Member,
        directory::{Keeps, Listed, SpacesAway},
        link::{Call, Reply},
        routing::{Delivery, Forwarded, Vouched, VouchedSpace},
    },
    protocol::{Body, Forwarding, Operation, Response, attaches_files},
    space_names::SpaceSelector,
};

use super::{
    session::{self, Calls},
    streams::{Incoming, Outgoing},
};
use crate::{
    Hub,
    daemon::Daemon,
    log,
    refusal::{Reason, Refusal},
    routing::{
        Routed, files_stay_here, frames, kept_elsewhere, listed_elsewhere, pooled_in, refusal,
    },
};

/// A request for a space this machine has none of, as its caller sent it.
pub struct Unanswered<'a> {
    pub method: serde_json::Value,
    pub forwarding: Forwarding,
    pub caller: &'a Caller,
}

/// How another machine answered a forwarded request.
pub enum Elsewhere {
    /// The frames its daemon wrote, or the hub's own answer, as a refusal or
    /// what an offline machine last reported of the space.
    Answered(Vec<serde_json::Value>),
    /// The hub holds it until the machine connects.
    Queued(shoal_protocol::hub::routing::Queued),
    /// The frames its daemon writes come on this stream.
    Streamed(Incoming),
    /// Its daemon's answer comes on this duplex stream, followed by the
    /// bytes its connection carries, and the caller's go on its writer.
    Duplex(Incoming, Outgoing),
}

impl Hub {
    /// The answer to `request`, which named `space` that this machine does
    /// not have, from the machine the hub routes it to. Returns none when no
    /// other machine has it, or when the hub cannot be asked for an answer
    /// that comes at once, so the request's handling here stands.
    pub async fn answer_elsewhere(
        &self,
        daemon: &dyn Daemon,
        space: &SpaceSelector,
        request: Unanswered<'_>,
    ) -> Option<Result<Elsewhere>> {
        let forwarded = match self.routed_request(daemon, space, &request).await {
            Ok(forwarded) => forwarded,
            Err(error) => return Some(Err(error)),
        };
        match request.forwarding {
            Forwarding::Streamed | Forwarding::Duplex => {
                let duplex = request.forwarding == Forwarding::Duplex;
                let streamed = self.stream_routed(daemon, space, forwarded, duplex).await;
                // A follow its client opens again, as after the hub
                // restarted, waits for the hub to answer.
                streamed
                    .map_err(|error| Refusal::wrap(Reason::MachineUnreachable, error))
                    .transpose()
            }
            _ => self.forward_routed(daemon, space, forwarded).await,
        }
    }

    /// `request` for the space `space` names as it goes to the hub, which
    /// routes it, vouching for its caller and without what belongs to this
    /// machine.
    async fn routed_request(
        &self,
        daemon: &dyn Daemon,
        space: &SpaceSelector,
        request: &Unanswered<'_>,
    ) -> Result<Forwarded> {
        let method = without_caller_machine(request.method.clone())?;
        let name = shoal_protocol::protocol::name_of(Ok(method.clone()));
        Ok(Forwarded {
            caller: self.vouch(daemon, request.caller).await?,
            method,
            summary: format!("{name} for space {space}"),
            space: space.given_id().cloned(),
            unheard: false,
        })
    }

    /// The answer to `request` for the space `space` names, which the hub
    /// routes: this daemon's own routing on the hub, else this machine's link
    /// to it. None when no other machine has the space, or the hub cannot be
    /// asked.
    pub(crate) async fn forward_routed(
        &self,
        daemon: &dyn Daemon,
        space: &SpaceSelector,
        request: Forwarded,
    ) -> Option<Result<Elsewhere>> {
        let reply = match self.is_hub(daemon) {
            true => match self.own_machine(daemon).await {
                Ok(own) => self.route_to_space(daemon, &own, space, request).await,
                Err(error) => Err(error),
            },
            false => {
                let call = Call::Route {
                    space: space.clone(),
                    request,
                };
                self.through_hub(call).await
            }
        };
        match reply {
            Ok(Reply::Answered(answered)) => Some(Ok(Elsewhere::Answered(answered.frames))),
            Ok(Reply::Queued(queued)) => Some(Ok(Elsewhere::Queued(queued))),
            Ok(Reply::NoSpace) => None,
            Ok(reply) => Some(Err(anyhow!(
                "the hub answered with an unexpected {reply:?}"
            ))),
            Err(error) if error.is::<session::Unanswered>() => {
                Some(Err(unanswered_through_hub(space, error)))
            }
            Err(error) => {
                log!("hub: could not route a request for space {space}: {error:#}");
                None
            }
        }
    }

    /// What answers `request`, whose answer goes on, for the space `space`
    /// names, which the hub routes: the stream the machine that has the
    /// space writes it on, on a duplex stream when `duplex`, or the hub's
    /// own refusal. None when no other machine has the space; it fails while
    /// the hub or that machine cannot be reached.
    async fn stream_routed(
        &self,
        daemon: &dyn Daemon,
        space: &SpaceSelector,
        request: Forwarded,
        duplex: bool,
    ) -> Result<Option<Elsewhere>> {
        if !self.is_hub(daemon) {
            return self.stream_through_hub(space, request, duplex).await;
        }
        let own = self.own_machine(daemon).await?;
        Ok(
            match self.resolve_route(daemon, &own, space, request).await {
                Err(refused) => Some(Elsewhere::Answered(frames(refusal(&refused))?)),
                Ok(Routed::Answered(body)) => Some(Elsewhere::Answered(frames(*body)?)),
                Ok(Routed::NoSpace) => None,
                Ok(Routed::To(passed)) => {
                    let (machine, request) = (passed.machine, passed.request);
                    Some(
                        self.stream_forwarded(daemon, &machine, request, duplex)
                            .await?,
                    )
                }
            },
        )
    }

    /// What answers `request` for the space `space` names, as the hub
    /// routes it from this machine's link, on a stream this machine opens
    /// there, a duplex one when `duplex`.
    async fn stream_through_hub(
        &self,
        space: &SpaceSelector,
        request: Forwarded,
        duplex: bool,
    ) -> Result<Option<Elsewhere>> {
        let calls = self.hub_calls().await?;
        let call = Call::RouteStream {
            space: space.clone(),
            request,
        };
        Ok(match calls.exchange(call).await? {
            (Reply::Streaming, asked) if duplex => {
                let (incoming, outgoing) = asked.duplex();
                Some(Elsewhere::Duplex(incoming, outgoing))
            }
            (Reply::Streaming, asked) => Some(Elsewhere::Streamed(asked.incoming())),
            (Reply::Answered(answered), _) => Some(Elsewhere::Answered(answered.frames)),
            (Reply::NoSpace, _) => None,
            (reply, _) => {
                return Err(anyhow!(
                    "the hub answered a stream with an unexpected {reply:?}"
                ));
            }
        })
    }

    /// The other joined machine whose space `selector` names, as the hub's
    /// directory lists it, or the hub's machine for a space that waits in
    /// its pool; none on a machine in no hub.
    pub async fn machine_of(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
    ) -> Result<Option<(Member, Listed)>> {
        let Some((own, directory)) = self.hub_directory(daemon).await? else {
            return Ok(None);
        };
        match listed_elsewhere(&directory, &own, selector)? {
            Some(found) => Ok(Some(found)),
            None => Ok(pooled_in(&directory, selector)),
        }
    }

    /// The spaces of the other joined machines and of the hub's pool, and
    /// those other machines claim before they report them, as the hub's
    /// directory lists them; none on a machine in no hub.
    pub async fn spaces_away(&self, daemon: &dyn Daemon) -> Result<Option<SpacesAway>> {
        let Some((own, directory)) = self.hub_directory(daemon).await? else {
            return Ok(None);
        };
        let listed = directory.spaces.into_iter().chain(directory.pooled);
        let claimed = directory.claimed.into_iter();
        Ok(Some(SpacesAway {
            listed: listed.filter(|listed| listed.away_from(&own)).collect(),
            claimed: claimed.filter(|claimed| claimed.machine != own).collect(),
        }))
    }

    /// The other joined machine that keeps what `keeps` says of the removed
    /// space `selector` names by its ID, as the hub's directory lists it.
    pub async fn keeper_of(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        keeps: Keeps,
    ) -> Result<Option<Member>> {
        if selector.given_id().is_none() {
            return Ok(None);
        }
        let Some((own, directory)) = self.hub_directory(daemon).await? else {
            return Ok(None);
        };
        Ok(kept_elsewhere(&directory, &own, selector, keeps))
    }

    /// The answer the joined machine `machine` gives `operation` from
    /// `caller`, as [`Self::ask_machine`]; it fails at once while the hub
    /// lists no such machine.
    pub async fn ask_member(
        &self,
        daemon: &dyn Daemon,
        machine: &MemberId,
        operation: Operation,
        caller: &Caller,
    ) -> Result<Body> {
        let directory = self.hub_directory(daemon).await?;
        let member = (directory.as_ref())
            .and_then(|(_, directory)| directory.machine(machine).cloned())
            .ok_or_else(|| anyhow!("the hub lists no machine {machine}"))?;
        self.ask_machine(daemon, &member, operation, caller).await
    }

    /// The answer `machine` gives `operation` from `caller`, which this
    /// machine forwards there through the hub, leaving out what belongs to
    /// this machine; it fails at once while that machine is offline.
    pub async fn ask_machine(
        &self,
        daemon: &dyn Daemon,
        machine: &Member,
        operation: Operation,
        caller: &Caller,
    ) -> Result<Body> {
        let request = self
            .forwarded_to(daemon, machine, operation, caller)
            .await?;
        match self
            .send_forwarded(daemon, machine, request, Delivery::Now)
            .await?
        {
            Reply::Answered(answered) => answered_body(answered.frames),
            reply => Err(anyhow!("the hub answered with an unexpected {reply:?}")),
        }
    }

    /// The answer `machine` gives `operation` from `caller`, which this
    /// machine forwards there through the hub, leaving out what belongs to
    /// this machine; it fails with [`Queued`] while the hub holds it for
    /// that machine, which is offline, as messages and decisions wait.
    ///
    /// [`Queued`]: shoal_protocol::hub::routing::Queued
    pub async fn ask_machine_or_hold(
        &self,
        daemon: &dyn Daemon,
        machine: &Member,
        operation: Operation,
        caller: &Caller,
    ) -> Result<Body> {
        let request = self
            .forwarded_to(daemon, machine, operation, caller)
            .await?;
        match self
            .send_forwarded(daemon, machine, request, Delivery::Queued)
            .await?
        {
            Reply::Answered(answered) => answered_body(answered.frames),
            Reply::Queued(queued) => Err(queued.into()),
            reply => Err(anyhow!("the hub answered with an unexpected {reply:?}")),
        }
    }

    /// Have `machine` carry out `operation` for the user, through the hub. The
    /// hub holds it while that machine is offline, and this machine's outbox
    /// keeps it while the hub cannot be reached. An error that machine answers
    /// fails it; one held or kept succeeds. The user hears nothing if a held
    /// one expires or fails there, since it only keeps that machine in step.
    pub async fn tell_machine(
        &self,
        daemon: &dyn Daemon,
        machine: &Member,
        operation: Operation,
    ) -> Result<()> {
        let request = Forwarded {
            unheard: true,
            ..self
                .forwarded_to(daemon, machine, operation, Caller::root())
                .await?
        };
        let reply = if self.is_hub(daemon) {
            let own = self.own_machine(daemon).await?;
            let routed = self.route_request(daemon, &own, &machine.id, request, Delivery::Queued);
            Some(routed.await?)
        } else {
            let call = Call::Forward {
                machine: machine.id.clone(),
                request,
                delivery: Delivery::Queued,
            };
            self.call_or_hold(call).await?
        };
        match reply {
            Some(Reply::Answered(answered)) => answered_body(answered.frames).map(drop),
            Some(Reply::Queued(_)) | None => Ok(()),
            Some(reply) => Err(anyhow!("the hub answered with an unexpected {reply:?}")),
        }
    }

    /// The duplex stream `machine` answers `operation` from `caller` on,
    /// which this machine forwards there through the hub, with the stream
    /// that carries what this machine writes there; it fails at once while
    /// that machine is offline.
    pub async fn open_duplex(
        &self,
        daemon: &dyn Daemon,
        machine: &Member,
        operation: Operation,
        caller: &Caller,
    ) -> Result<(Incoming, Outgoing)> {
        let request = self
            .forwarded_to(daemon, machine, operation, caller)
            .await?;
        match self
            .stream_forwarded(daemon, machine, request, true)
            .await?
        {
            Elsewhere::Duplex(incoming, outgoing) => Ok((incoming, outgoing)),
            _ => Err(anyhow!("the hub opened no duplex stream")),
        }
    }

    /// `operation` from `caller` as this machine forwards it to `machine`,
    /// without what belongs to this machine.
    async fn forwarded_to(
        &self,
        daemon: &dyn Daemon,
        machine: &Member,
        mut operation: Operation,
        caller: &Caller,
    ) -> Result<Forwarded> {
        operation.leave_caller_machine();
        let method = serde_json::to_value(operation)?;
        refuse_attached(&method, &format!("machine {}", machine.name))?;
        let name = shoal_protocol::protocol::name_of(Ok(method.clone()));
        Ok(Forwarded {
            caller: self.vouch(daemon, caller).await?,
            method,
            summary: format!("{name} on machine {}", machine.name),
            space: None,
            unheard: false,
        })
    }

    /// Send `request` to `machine` through the hub: this daemon's own
    /// routing on the hub, else this machine's link to it.
    pub(super) async fn send_forwarded(
        &self,
        daemon: &dyn Daemon,
        machine: &Member,
        request: Forwarded,
        delivery: Delivery,
    ) -> Result<Reply> {
        if self.is_hub(daemon) {
            let own = self.own_machine(daemon).await?;
            return (self.route_request(daemon, &own, &machine.id, request, delivery)).await;
        }
        let call = Call::Forward {
            machine: machine.id.clone(),
            request,
            delivery,
        };
        self.through_hub(call).await
    }

    /// The stream `machine` answers `request` on, through the hub, which
    /// also carries what the caller writes when `duplex`.
    async fn stream_forwarded(
        &self,
        daemon: &dyn Daemon,
        machine: &Member,
        request: Forwarded,
        duplex: bool,
    ) -> Result<Elsewhere> {
        let (calls, call) = self.stream_route(daemon, machine, request).await?;
        Ok(match duplex {
            true => {
                let (incoming, outgoing) = calls.duplex(call).await?;
                Elsewhere::Duplex(incoming, outgoing)
            }
            false => Elsewhere::Streamed(calls.stream(call).await?),
        })
    }

    /// The link a stream that answers `request` goes on, with the call
    /// that asks `machine` for it: from the hub, the
    /// link to that machine; else, this machine's link to the hub, which
    /// passes it on. Either fails at once while that machine is offline.
    async fn stream_route(
        &self,
        daemon: &dyn Daemon,
        machine: &Member,
        request: Forwarded,
    ) -> Result<(Arc<Calls>, Call)> {
        if !self.is_hub(daemon) {
            let machine = machine.id.clone();
            let call = Call::Stream { machine, request };
            return Ok((self.hub_calls().await?, call));
        }
        let machine = self.hub_machine(daemon, &machine.id).await?;
        let Some(calls) = self.links.calls(&machine.id) else {
            return Err(super::routing::offline(&machine).into());
        };
        Ok((calls, Call::ServeStream { request }))
    }

    /// What this machine vouches for `caller`: the user, a device, or a
    /// space's process with whether it reads and controls every space and
    /// its effective permissions.
    pub async fn vouch(&self, daemon: &dyn Daemon, caller: &Caller) -> Result<Vouched> {
        if let Some(device) = &caller.device {
            return Ok(Vouched::Device(device.clone()));
        }
        // The root, whose processes carry no token, is vouched for as the
        // user.
        if !caller.carries_token() {
            return Ok(Vouched::User);
        }
        let scopes = daemon.scopes();
        let reads_every_space = scopes.reach_root(caller, Question::Read).await?.is_none();
        let controls_every_space = (scopes.reach_root(caller, Question::Control).await?).is_none();
        let space = daemon.spaces().space(&caller.space_id).await?;
        let repository = space.repository_id();
        let permissions = daemon
            .permissions()
            .caller_permissions(caller, repository)
            .await?;
        let chat_modes = daemon.permissions().chat_modes(&space).await?;
        let priority = daemon.spaces().priority(&caller.space_id).await?;
        let agent = match daemon.agents().attacher(caller).await {
            Attacher::User => None,
            agent @ Attacher::Agent { .. } => Some(agent),
        };
        Ok(Vouched::Space(VouchedSpace {
            space: caller.space_id.clone(),
            reads_every_space,
            controls_every_space,
            permissions,
            granted: caller.granted.clone().map(Box::new),
            // A review's or answer's run writes only on its own machine.
            read_only: caller.access != Access::Full,
            priority,
            agent,
            chat_modes,
        }))
    }
}

/// The answer `frames` carry, what another machine's daemon wrote after any
/// it sent while it still prepared it: one body, a list's pages joined,
/// which a closing `Ok` ends, each page first joined from the frames it
/// took, such as pieces of its JSON; its refusal as an error.
pub(crate) fn answered_body(frames: Vec<serde_json::Value>) -> Result<Body> {
    let mut answered: Option<Body> = None;
    let mut taking: Option<Body> = None;
    for frame in frames {
        let response: Response = serde_json::from_value(frame)?;
        if matches!(response.body, Body::Keepalive) {
            continue;
        }
        let body = match taking.take() {
            Some(mut started) => {
                started.extend(response.body)?;
                started
            }
            None => response.body,
        };
        if response.more {
            taking = Some(body);
            continue;
        }
        match (&mut answered, body.joined()?) {
            (Some(_), Body::Ok) => break,
            (Some(answered), page) => answered.extend(page)?,
            (None, body) => answered = Some(body),
        }
    }
    answered
        .context("the other machine's daemon closed the request unanswered")?
        .into_result()
}

/// A client's request `method` as this machine vouches for it: without
/// what belongs to this machine, such as an environment, which another
/// machine has its own of. Refuses a start whose source the client names.
fn without_caller_machine(method: serde_json::Value) -> Result<serde_json::Value> {
    let mut operation: Operation = serde_json::from_value(method)?;
    refuse_named_source(&operation)?;
    operation.leave_caller_machine();
    Ok(serde_json::to_value(operation)?)
}

/// Refuses a start whose source the client that sent `operation`
/// names: only the machine that forwards a start vouches for its source.
pub(crate) fn refuse_named_source(operation: &Operation) -> Result<()> {
    if let Operation::Launch(launch) = operation {
        ensure!(
            launch.carried_source().is_none(),
            "only another joined machine names what made a start"
        );
    }
    Ok(())
}

/// `error`, of a request for the space `space` that the hub received but
/// did not answer in time: a refusal saying that it may still go on.
fn unanswered_through_hub(space: &SpaceSelector, error: anyhow::Error) -> anyhow::Error {
    let message = format!(
        "the hub did not answer in time ({error:#}); the request may go on, which shoal status {space} shows"
    );
    Refusal::new(Reason::MachineUnreachable, message).into()
}

/// Refuse the request `method` when it attaches files, as
/// [`files_stay_here`] refuses them.
fn refuse_attached(method: &serde_json::Value, elsewhere: &str) -> Result<()> {
    match attaches_files(method) {
        true => Err(files_stay_here(elsewhere)),
        false => Ok(()),
    }
}

#[cfg(test)]
mod tests;
