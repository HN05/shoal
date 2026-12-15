use shoal_daemon_base::callers::reach::{Need, Reading};
use shoal_daemon_base::callers::{Access, Caller, Requester};
use shoal_daemon_base::forge_access::ForgeAccess;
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
    protocol::{Body, Forwarding, Operation, Response, SpaceChange, SpaceMethod, attaches_files},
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

mod blockers;

pub struct Unanswered<'a> {
    pub method: serde_json::Value,
    pub forwarding: Forwarding,
    pub caller: &'a Caller,
}

pub enum Elsewhere {
    Answered(Vec<serde_json::Value>),
    Queued(shoal_protocol::hub::routing::Queued),
    Streamed(Incoming),
    Duplex(Incoming, Outgoing),
}

impl Hub {
    pub async fn answer_elsewhere(
        &self,
        daemon: &dyn Daemon,
        forges: &ForgeAccess,
        space: &SpaceSelector,
        request: Unanswered<'_>,
    ) -> Option<Result<Elsewhere>> {
        let (forwarded, change) = match self
            .routed_request(daemon, space, request.caller, request.method)
            .await
        {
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
            _ => {
                let reply = self.route_once(daemon, space, forwarded).await;
                let Ok(Reply::BlockerRepository { space: id, origin }) = reply else {
                    return routed_reply(space, reply);
                };
                let target = SpaceSelector::id(&id);
                Some(
                    self.edit_pooled(daemon, forges, &target, &origin, request.caller, change)
                        .await,
                )
            }
        }
    }

    async fn edit_pooled(
        &self,
        daemon: &dyn Daemon,
        forges: &ForgeAccess,
        target: &SpaceSelector,
        origin: &str,
        caller: &Caller,
        change: Option<SpaceChange>,
    ) -> Result<Elsewhere> {
        let change = change.context("only a space edit resolves pooled blockers")?;
        let method = blockers::resolve(forges, change, target, origin).await?;
        let edit = self.forwarded(daemon, target, caller, method).await?;
        self.forward_routed(daemon, target, edit)
            .await
            .with_context(|| {
                format!(
                    "the hub could not reach space {target}. Check shoal status before retrying"
                )
            })?
    }

    async fn routed_request(
        &self,
        daemon: &dyn Daemon,
        space: &SpaceSelector,
        caller: &Caller,
        method: serde_json::Value,
    ) -> Result<(Forwarded, Option<SpaceChange>)> {
        let operation = {
            let state = self.store.state();
            without_caller_machine(method, |id| {
                shoal_store::agent_queue::launch_space(&state, id)
            })?
        };
        let method = serde_json::to_value(&operation)?;
        let change = match operation {
            Operation::Space(SpaceMethod::SetSpace { change, .. }) => Some(change),
            _ => None,
        };
        Ok((self.forwarded(daemon, space, caller, method).await?, change))
    }

    async fn forwarded(
        &self,
        daemon: &dyn Daemon,
        space: &SpaceSelector,
        caller: &Caller,
        method: serde_json::Value,
    ) -> Result<Forwarded> {
        let name = shoal_protocol::protocol::name_of(Ok(method.clone()));
        Ok(Forwarded {
            caller: self.vouch(daemon, caller).await?,
            method,
            summary: format!("{name} for space {space}"),
            space: space.given_id().cloned(),
            unheard: false,
        })
    }

    pub(crate) async fn forward_routed(
        &self,
        daemon: &dyn Daemon,
        space: &SpaceSelector,
        request: Forwarded,
    ) -> Option<Result<Elsewhere>> {
        routed_reply(space, self.route_once(daemon, space, request).await)
    }

    async fn route_once(
        &self,
        daemon: &dyn Daemon,
        space: &SpaceSelector,
        request: Forwarded,
    ) -> Result<Reply> {
        match self.is_hub(daemon) {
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
        }
    }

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
                Ok(Routed::BlockerRepository { .. }) => {
                    anyhow::bail!("a streamed request cannot edit blockers")
                }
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
        let before = self.store.state();
        let Some((own, directory)) = self.hub_directory(daemon).await? else {
            return Ok(None);
        };
        let listed = directory.spaces.into_iter().chain(directory.pooled);
        let claimed = directory.claimed.into_iter();
        let state = self.store.state();
        Ok(Some(SpacesAway {
            completed: directory
                .kept
                .into_iter()
                .filter(|k| {
                    k.keeps == Keeps::Completion
                        && !crate::pending_restores::pending(&before, &k.space)
                        && !crate::pending_restores::pending(&state, &k.space)
                        && (k.machine != own
                            || shoal_store::removed_spaces::completed(&state, &k.space))
                })
                .map(|k| k.space)
                .collect(),
            listed: listed.filter(|listed| listed.away_from(&own)).collect(),
            claimed: claimed.filter(|claimed| claimed.machine != own).collect(),
        }))
    }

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

    pub async fn read_listing(
        &self,
        daemon: &dyn Daemon,
        machine: &MemberId,
        operation: Operation,
        caller: &Caller,
    ) -> Result<Elsewhere> {
        let machine = Member::unlisted(machine.clone());
        let streamed = operation.forwarding() == Forwarding::Streamed;
        let request = self
            .forwarded_to(daemon, &machine, operation, caller)
            .await?;
        if streamed {
            return self
                .stream_forwarded(daemon, &machine, request, false)
                .await;
        }
        let answer = self.answer_now(daemon, &machine, request).await?;
        Ok(Elsewhere::Answered(answer))
    }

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
        answered_body(self.answer_now(daemon, machine, request).await?)
    }

    async fn answer_now(
        &self,
        daemon: &dyn Daemon,
        machine: &Member,
        request: Forwarded,
    ) -> Result<Vec<serde_json::Value>> {
        match self
            .send_forwarded(daemon, machine, request, Delivery::Now)
            .await
            .map_err(super::routing::machine_error)?
        {
            Reply::Answered(answered) => Ok(answered.frames),
            reply => Err(anyhow!("the hub answered with an unexpected {reply:?}")),
        }
    }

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

    /// The user hears nothing if a held operation expires or fails there,
    /// since it only keeps that machine in step.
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
        let machine = self.hub_machine(&machine.id).await?;
        let Some(calls) = self.links.calls(&machine.id) else {
            return Err(super::routing::offline(&machine).into());
        };
        Ok((calls, Call::ServeStream { request }))
    }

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
        let reads = scopes.reach(caller, Need::Read(Reading::Only)).await?;
        let controls = scopes.reach(caller, Need::Control).await?;
        let (reads_every_space, controls_every_space) =
            (reads.every_space(), controls.every_space());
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

fn routed_reply(space: &SpaceSelector, reply: Result<Reply>) -> Option<Result<Elsewhere>> {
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

fn without_caller_machine(
    method: serde_json::Value,
    launch_space: impl Fn(&str) -> Option<shoal_ids::space_ids::SpaceId>,
) -> Result<Operation> {
    let mut operation: Operation = serde_json::from_value(method)?;
    refuse_named_source(&operation)?;
    operation.leave_caller_machine();
    bind_queued_agents(&mut operation, launch_space);
    Ok(operation)
}

fn bind_queued_agents(
    operation: &mut Operation,
    launch_space: impl Fn(&str) -> Option<shoal_ids::space_ids::SpaceId>,
) {
    let Operation::Space(SpaceMethod::SetSpace { change, .. }) = operation else {
        return;
    };
    for target in change
        .add_blocker
        .iter_mut()
        .chain(&mut change.remove_blocker)
    {
        if let Some(space) = launch_space(target) {
            *target = space.to_string();
        }
    }
}

/// Only the machine that forwards a start vouches for its source.
pub(crate) fn refuse_named_source(operation: &Operation) -> Result<()> {
    if let Operation::Launch(launch) = operation {
        ensure!(
            launch.carried_source().is_none(),
            "only another joined machine names what made a start"
        );
    }
    Ok(())
}

fn unanswered_through_hub(space: &SpaceSelector, error: anyhow::Error) -> anyhow::Error {
    let message = format!(
        "the hub did not answer in time ({error:#}); the request may go on, which shoal status {space} shows"
    );
    Refusal::new(Reason::MachineUnreachable, message).into()
}

fn refuse_attached(method: &serde_json::Value, elsewhere: &str) -> Result<()> {
    match attaches_files(method) {
        true => Err(files_stay_here(elsewhere)),
        false => Ok(()),
    }
}

#[cfg(test)]
mod tests;
