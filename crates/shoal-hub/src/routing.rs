//! The hub's routing of what one machine sends another.
use std::sync::Arc;

use anyhow::{Context as _, Result, anyhow, bail};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::hub::{
    Member, MemberKind,
    link::{Call, Reply},
    routing::{Delivery, Expired, Forwarded, Told, Vouched},
};
use shoal_protocol::protocol::{LaunchMethod, Operation};
use tokio::sync::OwnedRwLockReadGuard;

use super::{queue::Held, session::Calls, streams::Answering};
use crate::{
    Hub,
    daemon::Daemon,
    refusal::{Reason, Refusal},
    time::UnixTime,
};

mod spaces;

pub(crate) use spaces::{Routed, frames, kept_elsewhere, listed_elsewhere, pooled_in, refusal};

impl Hub {
    /// The answer to `request`, which the member `from` forwards to the
    /// machine `machine`: a device's goes as the user's, whatever it
    /// vouches.
    pub(super) async fn route_request(
        &self,
        daemon: &dyn Daemon,
        from: &Member,
        machine: &MemberId,
        mut request: Forwarded,
        delivery: Delivery,
    ) -> Result<Reply> {
        let machine = match from.kind {
            MemberKind::Device => {
                from_device(&mut request)?;
                self.device_target(daemon, machine, &mut request).await?
            }
            MemberKind::Machine => machine.clone(),
        };
        let machine = self.hub_machine(daemon, &machine).await?;
        self.pass_on(daemon, from, &machine, request, delivery)
            .await
    }

    /// The machine a device's `request` goes to: for a launch, the one it
    /// names, which it then names no longer, else `[machine.hub]
    /// default_machine`, else `machine`, the one the device sent it to.
    async fn device_target(
        &self,
        daemon: &dyn Daemon,
        machine: &MemberId,
        request: &mut Forwarded,
    ) -> Result<MemberId> {
        let default = self
            .hub_settings(daemon)
            .and_then(|hub| hub.default_machine);
        let Some(named) = launch_machine(&mut request.method, default)? else {
            return Ok(machine.clone());
        };
        Ok(self.named_machine(daemon, &named).await?.machine.id)
    }

    /// Answer `request`, which the member `from` forwards to the machine
    /// `machine` and whose answer goes on, on the stream of `from`'s call,
    /// `answering`: the hub's own machine writes it there, and any other's
    /// comes from its link and is relayed, with what `from` writes on a
    /// duplex stream relayed the other way. A device's goes as the user's,
    /// whatever it vouches.
    pub(super) async fn route_stream(
        self: &Arc<Self>,
        daemon: &Arc<dyn Daemon>,
        from: &Member,
        machine: &MemberId,
        mut request: Forwarded,
        answering: Answering,
    ) -> Result<Reply> {
        if from.kind == MemberKind::Device {
            from_device(&mut request)?;
        }
        let machine = self.hub_machine(&**daemon, machine).await?;
        self.stream_to(daemon, &machine, request, answering).await
    }

    /// Send `request` from the member `from` to `machine` with `delivery`.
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

    /// Have `machine` answer `request` on the call's stream `answering`.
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

    /// The answer to `told`, which the member `from` passes up the tree to
    /// the machine of the space it is for.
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

    /// The machine that has the space `above`, to which a told event goes.
    async fn told_owner(&self, daemon: &dyn Daemon, above: &SpaceId) -> Result<Member> {
        let own = self.own_member().await?;
        let Some(owner) = self.local_space_owner(daemon, above, &own).await? else {
            bail!("the hub lists no space {above} to pass the event to");
        };
        Ok(owner.machine)
    }

    /// Tell the machine `sender` what expired: answered at once for the
    /// hub's own machine, held while it is offline.
    pub(super) async fn send_expired(
        &self,
        daemon: &dyn Daemon,
        sender: &MemberId,
        expired: Expired,
    ) -> Result<()> {
        let machine = self.hub_machine(daemon, sender).await?;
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

    /// Send `held`'s call to `machine`, which answers it here when it is
    /// the hub's own machine, and hold it while that machine is offline
    /// when `waits`, or else refuse it.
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

    /// The member `id`, a machine the hub records.
    pub(super) async fn hub_machine(&self, daemon: &dyn Daemon, id: &MemberId) -> Result<Member> {
        let members = self.local_hub_overview(daemon).await?.members;
        (members.into_iter())
            .find(|member| &member.id == id && member.kind == MemberKind::Machine)
            .ok_or_else(|| anyhow!("the network has no machine {id}"))
    }

    /// This machine's answer to `call`, which the hub passes it, or which the
    /// hub's own machine answers itself. Such a call carries a forwarded
    /// request or an event for one of its spaces, or the expiry of what it
    /// sent. It may also tell the machine its availability, the spaces it
    /// retires, a space it continues, a CI job to rerun that another
    /// machine cut off, or that the hub restarts.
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
            Call::RecordGrants => {
                // Boxed: recording runs the start, which may come back here.
                Box::pin(self.record_grants(daemon)).await?;
                Ok(Reply::Delivered)
            }
            Call::RerunCutOff { job } => Ok(Reply::CutOffRerun(
                daemon.cut_off_jobs().rerun_cut_off(&job).await?,
            )),
            _ => bail!("a machine answers only what the hub passes it from other machines"),
        }
    }

    /// The answer a machine's daemon gives its link to the hub's `call`. It
    /// comes with the daemon operation, held until the reply is written, so an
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

/// The space whose process `caller` is, which hears of a held request that
/// expires; none for the user's.
fn sender_space(caller: &Vouched) -> Option<SpaceId> {
    match caller {
        Vouched::Space(space) => Some(space.space.clone()),
        Vouched::User => None,
    }
}

/// `request` from a device, which goes as the user's, whatever it vouches.
/// Refuses a start whose source the device names.
pub(crate) fn from_device(request: &mut Forwarded) -> Result<()> {
    request.caller = Vouched::User;
    let operation: Operation =
        serde_json::from_value(request.method.clone()).context("unreadable forwarded request")?;
    crate::forwarding::refuse_named_source(&operation)
}

/// The machine the launch `method` names, or a round of its settling or the
/// read of the modes it starts in, which go where the launch would, taken
/// from it, else `default`; none for any other request.
fn launch_machine(
    method: &mut serde_json::Value,
    default: Option<String>,
) -> Result<Option<String>> {
    let Ok(Operation::Launch(mut launching)) = serde_json::from_value::<Operation>(method.clone())
    else {
        return Ok(None);
    };
    let launch = match &mut launching {
        LaunchMethod::Launch { launch }
        | LaunchMethod::Settle { launch, .. }
        | LaunchMethod::LaunchModes { launch } => launch,
        // It goes to the machine of the workspace it enters.
        LaunchMethod::ReceiveSession { .. } | LaunchMethod::Entering { .. } => return Ok(None),
    };
    let named = launch.machine.take().or(default);
    *method = serde_json::to_value(Operation::Launch(launching))?;
    Ok(named)
}

/// Ask the machine whose link `calls` serves for the stream that answers
/// `request`, and relay it to the caller's stream `answering`. On a duplex
/// stream, what the caller writes is relayed back.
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

/// The refusal of a request for an offline machine's space, naming the
/// machine and when the hub last saw it.
pub(super) fn offline(machine: &Member) -> Refusal {
    let offline = machine.offline(UnixTime::now());
    Refusal::new(
        Reason::NotReady,
        format!("{offline}; run this once it is back"),
    )
}

/// The refusal of files attached here on what goes to `elsewhere`, which
/// names where it runs, as "machine desk": that machine cannot read this
/// one's files.
pub fn files_stay_here(elsewhere: &str) -> anyhow::Error {
    let message = format!(
        "{elsewhere}, which cannot read files attached here; send it without them, or from that machine"
    );
    Refusal::new(Reason::NotReady, message).into()
}

#[cfg(test)]
mod tests;
