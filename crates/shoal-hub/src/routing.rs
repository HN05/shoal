use std::sync::Arc;

use anyhow::{Result, anyhow, bail};
use shoal_daemon_base::callers::reach::{Need, Placement, Stances, Target, Verdict};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::approvals::OutsideReach;
use shoal_protocol::hub::{
    Member,
    link::{Call, Reply},
    routing::{Delivery, Expired, Forwarded, Told, Vouched, VouchedSpace},
};
use shoal_protocol::protocol::Body;
use tokio::sync::OwnedRwLockReadGuard;

use super::{queue::Held, session::Calls, streams::Answering};
use crate::{
    Hub,
    daemon::Daemon,
    refusal::{Reason, Refusal},
    time::UnixTime,
};

mod spaces;
#[cfg(test)]
mod tests;

pub(crate) use spaces::{Routed, frames, kept_elsewhere, listed_elsewhere, pooled_in, refusal};

impl Hub {
    pub(super) async fn route_request(
        &self,
        daemon: &dyn Daemon,
        from: &Member,
        machine: &MemberId,
        request: Forwarded,
        delivery: Delivery,
    ) -> Result<Reply> {
        let machine = self.hub_machine(machine).await?;
        self.pass_on(daemon, from, &machine, request, delivery)
            .await
    }

    pub(super) async fn route_stream(
        self: &Arc<Self>,
        daemon: &Arc<dyn Daemon>,
        machine: &MemberId,
        request: Forwarded,
        answering: Answering,
    ) -> Result<Reply> {
        let machine = self.hub_machine(machine).await?;
        self.stream_to(daemon, &machine, request, answering).await
    }

    async fn pass_on(
        &self,
        daemon: &dyn Daemon,
        from: &Member,
        machine: &Member,
        request: Forwarded,
        delivery: Delivery,
    ) -> Result<Reply> {
        let held = Held {
            sender: from.id.clone(),
            sender_space: sender_space(&request.caller),
            summary: request.summary.clone(),
            call: Call::Serve { request },
        };
        self.send_or_hold(daemon, machine, held, delivery == Delivery::Queued)
            .await
    }

    async fn stream_to(
        self: &Arc<Self>,
        daemon: &Arc<dyn Daemon>,
        machine: &Member,
        request: Forwarded,
        answering: Answering,
    ) -> Result<Reply> {
        if machine.hub {
            self.serve_streamed(daemon, request, answering)?;
            return Ok(Reply::Streaming);
        }
        let Some(calls) = self.links.calls(&machine.id) else {
            return Err(offline(machine).into());
        };
        relay_stream(&calls, request, answering).await?;
        Ok(Reply::Streaming)
    }

    pub(super) async fn route_told(
        &self,
        daemon: &dyn Daemon,
        from: &MemberId,
        told: Told,
    ) -> Result<Reply> {
        let told = self.past_pool(told).await?;
        let machine = match told.above.is_root() {
            // The user's alert stays on the hub's machine.
            true => self.own_machine(daemon).await?,
            false => self.told_owner(daemon, &told.above).await?,
        };
        let held = Held {
            sender: from.clone(),
            sender_space: None,
            summary: match &told.about {
                Some(about) => format!("an event of space {} for the space above it", about.name),
                None => format!("a message for space {}", told.above),
            },
            call: Call::Tell { told },
        };
        self.send_or_hold(daemon, &machine, held, true).await
    }

    async fn told_owner(&self, daemon: &dyn Daemon, above: &SpaceId) -> Result<Member> {
        let own = self.own_member().await?;
        let Some(owner) = self.local_listed_owner(daemon, above, &own).await? else {
            bail!("the hub lists no space {above} to pass the event to");
        };
        Ok(owner)
    }

    pub(super) async fn send_expired(
        &self,
        daemon: &dyn Daemon,
        sender: &MemberId,
        expired: Expired,
    ) -> Result<()> {
        let machine = self.hub_machine(sender).await?;
        let held = Held {
            sender: self.own_member().await?,
            sender_space: None,
            summary: format!("the expiry of {}", expired.summary),
            call: Call::Expired { expired },
        };
        self.send_or_hold(daemon, &machine, held, true)
            .await
            .map(drop)
    }

    async fn send_or_hold(
        &self,
        daemon: &dyn Daemon,
        machine: &Member,
        held: Held,
        waits: bool,
    ) -> Result<Reply> {
        if machine.hub {
            return self.answer_hub_call(daemon, held.call).await;
        }
        if let Some(calls) = self.links.calls(&machine.id) {
            return calls.call(held.call).await;
        }
        if !waits {
            return Err(offline(machine).into());
        }
        Ok(Reply::Queued(self.hold_for(machine, held).await?))
    }

    pub(super) async fn hub_machine(&self, id: &MemberId) -> Result<Member> {
        let identity = self.hub_identity().await?;
        crate::members::find(&self.store.state(), id, &identity.public)
            .filter(|recorded| recorded.revoked_at.is_none())
            .map(|recorded| recorded.member)
            .ok_or_else(|| anyhow!("the network has no machine {id}"))
    }

    pub(super) async fn answer_hub_call(&self, daemon: &dyn Daemon, call: Call) -> Result<Reply> {
        match call {
            Call::Serve { request } => Ok(Reply::Answered(
                self.serve_forwarded(daemon, request).await?,
            )),
            Call::Tell { told } => {
                // Boxed: delivering it may pass it up through this hub again.
                Box::pin(self.deliver_told(daemon, told)).await?;
                Ok(Reply::Delivered)
            }
            Call::Expired { expired } => {
                self.hear_expired(daemon, expired).await;
                Ok(Reply::Delivered)
            }
            Call::Availability { availability } => {
                self.member.told(availability);
                Ok(Reply::Delivered)
            }
            Call::Retire { spaces } => Ok(Reply::Retired(self.retire(daemon, spaces).await)),
            Call::Restarting => {
                self.hear_hub_restarting().await?;
                Ok(Reply::Delivered)
            }
            Call::DevicesRevoked { devices } => {
                daemon.devices().hear_revoked(devices);
                Ok(Reply::Delivered)
            }
            Call::Stage { release } => {
                self.hear_stage(release)?;
                Ok(Reply::Delivered)
            }
            Call::StageCancelled { version } => {
                self.hear_stage_cancelled(&version);
                Ok(Reply::Delivered)
            }
            Call::Switch { version } => {
                self.hear_switch(&version);
                Ok(Reply::Delivered)
            }
            Call::RunValue {
                requester,
                setting,
                command,
            } => self.serve_value(&requester, &setting, &command).await,
            Call::AlertsMarked { marks } => {
                self.notifications.take_marks(marks).await?;
                Ok(Reply::Delivered)
            }
            Call::Continue {
                space,
                from,
                departure,
                claimed,
            } => {
                daemon
                    .packages()
                    .continue_handed_over(&space, &from, (departure, claimed))
                    .await?;
                Ok(Reply::Delivered)
            }
            Call::RecordGrants { start_job } => {
                // Boxed: recording runs the start, which may come back here.
                Box::pin(self.record_grants(daemon, start_job.as_ref())).await?;
                Ok(Reply::Delivered)
            }
            Call::RerunCutOff { job } => Ok(Reply::CutOffRerun(
                daemon.cut_off_jobs().rerun_cut_off(&job).await?,
            )),
            _ => bail!("a machine answers only what the hub passes it from other machines"),
        }
    }

    /// The daemon operation is held until the reply is written, so an
    /// update never exits between a change and the reply that reports it.
    pub(super) async fn answer_from_hub(
        self: Arc<Self>,
        daemon: Arc<dyn Daemon>,
        call: Call,
        (calls, answering): (Arc<Calls>, Answering),
    ) -> (Reply, Option<OwnedRwLockReadGuard<()>>) {
        let Some(operation) = self.gates.operation_unless_exiting().await else {
            let message = "this machine's daemon is restarting; try again once it is back";
            let reply = Reply::Failed {
                message: message.into(),
            };
            return (reply, None);
        };
        let answered = match call {
            Call::ServeStream { request } => {
                (self.serve_streamed(&daemon, request, answering)).map(|()| Reply::Streaming)
            }
            Call::Shared { copies } => {
                (self.take_sent(&daemon, false, copies).await).map(|()| Reply::Delivered)
            }
            Call::Named {
                member,
                name,
                revision,
            } => {
                let told = super::renaming::Named {
                    member,
                    name,
                    revision,
                };
                (self.take_name(&calls, told).await).map(|()| Reply::Delivered)
            }
            call => self.answer_hub_call(&*daemon, call).await,
        };
        (super::session::reply(answered), Some(operation))
    }
}

fn sender_space(caller: &Vouched) -> Option<SpaceId> {
    match caller {
        Vouched::Space(space) => Some(space.space.clone()),
        Vouched::User | Vouched::Device(_) => None,
    }
}

async fn relay_stream(calls: &Calls, request: Forwarded, answering: Answering) -> Result<()> {
    let duplex = super::serving::duplex(&request)?;
    let call = Call::ServeStream { request };
    let (incoming, up) = match duplex {
        true => (calls.duplex(call).await).map(|(incoming, up)| (incoming, Some(up)))?,
        false => (calls.stream(call).await?, None),
    };
    let (out, from_caller) = answering.streams(duplex);
    tokio::spawn(super::streams::relay(incoming, out));
    if let (Some(from_caller), Some(up)) = (from_caller, up) {
        tokio::spawn(super::streams::relay(from_caller, up));
    }
    Ok(())
}

pub(super) fn machine_error(error: anyhow::Error) -> anyhow::Error {
    if error.is::<crate::session::Unanswered>() {
        return error
            .context("the request's result is unknown. Check the destination before trying again");
    }
    if crate::session::never_heard(&error) {
        return error.context("the destination was unreachable. The request did not run");
    }
    error
}

/// What a request of `vouched` that needs `need` of the space `id`, named
/// `named`, may do where the space lies at `placement`: go on, answer with
/// the approval its command may ask for, or be refused as one it cannot
/// find.
pub(super) fn vouched_verdict(
    vouched: &VouchedSpace,
    need: Need,
    id: &SpaceId,
    placement: Placement,
    named: &impl std::fmt::Display,
) -> Result<Option<Body>> {
    let target = Target {
        placement,
        own: id == &vouched.space,
        reads_worktree: false,
    };
    match Stances::vouched(vouched).meets(need, target) {
        Verdict::Yes => Ok(None),
        Verdict::Ask(question, refusal) => {
            let message = refusal.reason.message(named);
            let asking = OutsideReach::asking(question, id.clone(), &message);
            Ok(Some(Body::OutsideReach(asking)))
        }
        Verdict::No(refusal) => {
            let message = refusal.reason.message(named);
            Err(Refusal::new(Reason::NotFound, message).into())
        }
    }
}

pub(super) fn offline(machine: &Member) -> Refusal {
    let offline = machine.offline(UnixTime::now());
    Refusal::new(
        Reason::NotReady,
        format!("{offline}; run this once it is back"),
    )
}

/// The machine `elsewhere` names cannot read this one's files.
pub fn files_stay_here(elsewhere: &str) -> anyhow::Error {
    let message = format!(
        "{elsewhere}, which cannot read files attached here; send it without them, or from that machine"
    );
    Refusal::new(Reason::NotReady, message).into()
}
