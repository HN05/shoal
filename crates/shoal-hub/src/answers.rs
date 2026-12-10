//! What the hub answers, to its members' calls and to its own machine's
//! callers alike.
use anyhow::{Result, anyhow};
use shoal_protocol::hub::{
    Member, MemberKind, Overview, Revoked,
    dark::Clocks,
    link::{Call, Reply},
    pairing::Pairing,
};

use std::sync::Arc;

use shoal_core::update::Target;
use shoal_ids::member_ids::MemberId;
use shoal_schedule::placement::pool::Bid;
use tokio::sync::OwnedRwLockReadGuard;

use super::{
    alerts, directory, members,
    packages::{self, Continuation, Sent},
    session::{Calls, unexpected},
    streams::Answering,
};
use crate::{
    Hub,
    daemon::Daemon,
    refusal::{Reason, Refusal},
    time::UnixTime,
};

/// What an answer holds until its reply is written. It holds the daemon
/// operation, so an update never exits between a change and the reply that
/// reports it. When the call revoked the caller's own credential, it also
/// holds the end of its link until the member has read that reply.
pub(super) struct Held {
    _operation: Option<OwnedRwLockReadGuard<()>>,
    ends: Option<(Arc<Hub>, MemberId)>,
}

impl Drop for Held {
    fn drop(&mut self) {
        if let Some((hub, member)) = self.ends.take() {
            hub.links.stop(&member);
        }
    }
}

impl Hub {
    /// The hub's reply to `member`'s `call` on the link whose calls are
    /// `calls`, with what it holds until the reply is written. A stream
    /// that answers the call goes on `answering`.
    pub(super) async fn answer_member(
        self: &Arc<Self>,
        daemon: &Arc<dyn Daemon>,
        member: &Member,
        call: Call,
        (calls, answering): (&Calls, Answering),
    ) -> (Reply, Held) {
        let Some(operation) = self.gates.operation_unless_exiting().await else {
            let message = "the hub's daemon is restarting; try again once it is back".into();
            let held = Held {
                _operation: None,
                ends: None,
            };
            return (Reply::Failed { message }, held);
        };
        let answered = self.answer_call(daemon, member, call, (calls, answering));
        let reply = super::session::reply(answered.await);
        let revoked_itself = match &reply {
            Reply::Left => true,
            Reply::Revoked(revoked) => revoked.member.id == member.id,
            _ => false,
        };
        let held = Held {
            _operation: Some(operation),
            ends: revoked_itself.then(|| (self.clone(), member.id.clone())),
        };
        (reply, held)
    }

    /// The hub's reply to `member`'s `call`, refused once the hub revoked
    /// the member, whose link may still be closing. A stream it asks for
    /// goes on `answering`.
    async fn answer_call(
        self: &Arc<Self>,
        daemon: &Arc<dyn Daemon>,
        member: &Member,
        call: Call,
        (calls, answering): (&Calls, Answering),
    ) -> Result<Reply> {
        self.ensure_hub(&**daemon)?;
        // As the hub records it now, under a name a rename may have changed.
        let member = &self.admitted_member(&member.id).await?;
        Ok(match call {
            Call::Pair => Reply::Pairing(self.issue_pairing(&**daemon).await?),
            Call::Members => Reply::Members(self.local_hub_overview(&**daemon).await?),
            Call::Revoke { member: selector } => {
                Reply::Revoked(self.revoke_member(&selector, Some(&member.id)).await?)
            }
            Call::Rename {
                member: selector,
                name,
            } => Reply::Renamed(self.rename_member(&selector, &name).await?),
            Call::Leave => {
                self.release_member(&member.id).await?;
                Reply::Left
            }
            Call::Update { version } => Reply::Updated(self.roll_out(Target::of(version)).await?),
            Call::Staged { version, stage } => {
                ensure_machine(member)?;
                self.hear_staged(&member.id, version, stage).await?;
                Reply::Delivered
            }
            Call::Report {
                report,
                reserved,
                kept,
                present,
                capacity,
                medians,
                repositories,
                sent_at,
                heard,
            } => {
                ensure_machine(member)?;
                let report = report.on_hub_clock(arrived(sent_at));
                let out_of_risk = capacity.as_ref().is_some_and(|capacity| !capacity.at_risk);
                // A report from a link another replaced describes nothing.
                if let Some(link) = self.links.serving(&member.id, calls) {
                    self.capacities
                        .keep((&member.id, Some(link)), &report, capacity, medians);
                    if out_of_risk {
                        self.forget_packages_out_of_risk(&member.id).await;
                    }
                }
                let held = directory::Held {
                    reserved,
                    kept,
                    present,
                };
                let held = (held, repositories);
                Reply::Reported(
                    self.record_report(&**daemon, (&member.id, report), held, heard)
                        .await?,
                )
            }
            Call::Unreported { unreported } => {
                ensure_machine(member)?;
                if let Some(link) = self.links.serving(&member.id, calls) {
                    (self.capacities).keep_unreported((&member.id, Some(link)), unreported);
                }
                Reply::Delivered
            }
            Call::ReportAlerts { report } => {
                ensure_machine(member)?;
                Reply::AlertsReported(self.record_alert_report(&member.id, report).await?)
            }
            Call::MarkAlerts { machine, marks } => {
                ensure_machine(member)?;
                self.take_alert_marks(&machine, marks).await?;
                Reply::Delivered
            }
            Call::FollowAlerts => {
                let (out, _) = answering.streams(false);
                self.serve_alert_copies(member.id.clone(), out);
                Reply::Streaming
            }
            Call::ReportPolls { report } => {
                ensure_machine(member)?;
                // Only the link that serves the member now speaks for it.
                let linked = || self.links.serving(&member.id, calls).is_some();
                (self.poll_relay).report_while(member.id.clone(), report, linked);
                Reply::Delivered
            }
            Call::SharePoll { read } => {
                ensure_machine(member)?;
                self.poll_relay.share(member.id.clone(), read);
                Reply::Delivered
            }
            Call::FollowPolls => {
                ensure_machine(member)?;
                let (out, _) = answering.streams(false);
                self.serve_poll_news(member.id.clone(), out);
                Reply::Streaming
            }
            Call::ReportLimits { report } => {
                ensure_machine(member)?;
                // Only the link that serves the member now speaks for it.
                let linked = || self.links.serving(&member.id, calls).is_some();
                let (id, name) = (member.id.clone(), member.name.clone());
                self.limit_relay.report_while(id, name, report, linked);
                Reply::Delivered
            }
            Call::FollowLimits => {
                ensure_machine(member)?;
                let (out, _) = answering.streams(false);
                self.serve_limit_news(member.id.clone(), out);
                Reply::Streaming
            }
            Call::FollowOpenItems { origin } => {
                ensure_machine(member)?;
                let (out, _) = answering.streams(false);
                Self::serve_open_items(daemon.clone(), origin, out);
                Reply::Streaming
            }
            Call::Claim {
                space,
                ticket,
                takeover,
            } => {
                ensure_machine(member)?;
                let claim = (ticket.as_ref(), takeover);
                Reply::Claimed(self.record_space_claim(&member.id, &space, claim).await?)
            }
            Call::ClaimRestored { space } => {
                ensure_machine(member)?;
                Reply::Claimed(self.record_restore_claim(&member.id, &space).await?)
            }
            Call::Pool { task } => {
                ensure_machine(member)?;
                Reply::Pooled(self.record_pooled(&**daemon, &member.id, *task).await?)
            }
            Call::Claimable => {
                ensure_machine(member)?;
                Reply::Claimable(self.claimable_for(&**daemon, &member.id).await?)
            }
            Call::ClaimTask { space } => {
                ensure_machine(member)?;
                let claimed = self.record_task_claim(&member.id, &space).await?;
                Reply::TaskClaimed(claimed.map(Box::new))
            }
            Call::Offers => {
                ensure_machine(member)?;
                Reply::Offers(self.offers_for(&**daemon, &member.id).await?)
            }
            Call::Bid {
                space,
                capacity,
                displaces,
            } => {
                ensure_machine(member)?;
                let bid = Bid {
                    machine: member.id.clone(),
                    capacity,
                    displaces,
                };
                let bid = self.record_bid(&**daemon, &space, bid);
                Reply::Bid(bid.await?)
            }
            Call::FollowPool => {
                ensure_machine(member)?;
                let (out, _) = answering.streams(false);
                self.serve_pool_changes(out);
                Reply::Streaming
            }
            Call::Confirm { space, recorded } => {
                ensure_machine(member)?;
                (self.record_confirmed(&**daemon, &member.id, &space, recorded)).await?;
                Reply::Delivered
            }
            Call::Sent { space } => {
                ensure_machine(member)?;
                self.record_sent(&member.id, &space).await?;
                Reply::Delivered
            }
            Call::ReportJobs { report } => {
                ensure_machine(member)?;
                Reply::JobsMerged(self.record_job_report(&member.id, *report).await?)
            }
            Call::Unclaim { space } => {
                ensure_machine(member)?;
                self.record_unclaim(&member.id, &space).await?;
                Reply::Delivered
            }
            Call::Grants => {
                ensure_machine(member)?;
                Reply::Pool(self.granted_to(&member.id).await?)
            }
            Call::PoolEntries => Reply::Pool(self.local_pool_entries().await?),
            Call::Settle {
                space,
                machine,
                ticket,
            } => {
                ensure_machine(member)?;
                Reply::Settled(self.record_settled_move(&space, &machine, &ticket).await?)
            }
            Call::Describe { description } => {
                ensure_machine(member)?;
                Reply::Availability(self.describe_member(&member.id, description).await?)
            }
            Call::Directory => Reply::Directory(self.local_directory(&**daemon).await?),
            Call::Repositories => Reply::Directory(self.local_repositories(&**daemon).await?),
            Call::Place {
                mut request,
                poolable,
            } => {
                ensure_machine(member)?;
                request.caller = member.id.clone();
                Reply::Placed(self.place_for(&**daemon, request, poolable).await?)
            }
            Call::OpenModes { mut request } => {
                ensure_machine(member)?;
                request.caller = member.id.clone();
                Reply::Modes(self.open_modes_for(&**daemon, request).await?)
            }
            Call::Owner { space } => Reply::Owner(
                self.local_space_owner(&**daemon, &space, &member.id)
                    .await?,
            ),
            Call::Forward {
                machine,
                request,
                delivery,
            } => (self.route_request(&**daemon, member, &machine, request, delivery)).await?,
            Call::Route { space, request } => {
                (self.route_to_space(&**daemon, member, &space, request)).await?
            }
            Call::RouteStream { space, request } => {
                (self.route_stream_to_space(daemon, member, &space, request, answering)).await?
            }
            Call::Stream { machine, request } => {
                (self.route_stream(daemon, member, &machine, request, answering)).await?
            }
            Call::Tell { told } => {
                ensure_machine(member)?;
                self.route_told(&**daemon, &member.id, told).await?
            }
            Call::App { method, data } => {
                let (out, _) = answering.streams(false);
                (daemon.clone().apps()).serve_app_request(member, method, data, out)?;
                Reply::Streaming
            }
            Call::Keep {
                space,
                built_at,
                start,
            } => {
                ensure_machine(member)?;
                let sent = Sent {
                    member: member.id.clone(),
                    space,
                    built_at,
                    arrived_at: UnixTime::now(),
                    continuation: Continuation { start },
                    handed_over: false,
                };
                self.keep_package(&**daemon, sent, answering).await?;
                Reply::Streaming
            }
            Call::HandOver {
                space,
                built_at,
                start,
            } => {
                ensure_machine(member)?;
                let sent = Sent {
                    member: member.id.clone(),
                    space,
                    built_at,
                    arrived_at: UnixTime::now(),
                    continuation: Continuation { start: Some(start) },
                    handed_over: true,
                };
                self.take_handover(daemon, sent, answering).await?;
                Reply::Streaming
            }
            Call::Release { space } => {
                ensure_machine(member)?;
                self.hear_release(&member.id, &space).await?;
                Reply::Delivered
            }
            Call::GoingDark {
                lagging,
                busy,
                sent_at,
            } => {
                ensure_machine(member)?;
                let clocks = arrived(sent_at);
                let lagging = (lagging.into_iter())
                    .map(|lag| lag.on_hub_clock(clocks))
                    .collect();
                self.hear_going_dark(&member.id, (lagging, busy)).await?;
                Reply::Delivered
            }
            Call::Restarting => {
                ensure_machine(member)?;
                self.hear_restarting(&member.id).await?;
                Reply::Delivered
            }
            Call::CutOff { jobs, sent_at } => {
                ensure_machine(member)?;
                let clocks = arrived(sent_at);
                let jobs = (jobs.into_iter())
                    .map(|job| job.on_hub_clock(clocks))
                    .collect();
                self.hear_cut_off(&member.id, jobs).await?;
                Reply::Delivered
            }
            Call::Stay => {
                ensure_machine(member)?;
                self.hear_stay(&**daemon, &member.id).await;
                Reply::Delivered
            }
            Call::Unconfirmed { spaces } => {
                ensure_machine(member)?;
                Reply::Unchosen(self.keep_unchosen(&member.id, spaces).await?)
            }
            Call::PackagesLacking => {
                ensure_machine(member)?;
                Reply::PackagesLacking(self.packages_lacking_of(&member.id).await?)
            }
            Call::Kept { space } => {
                ensure_machine(member)?;
                Reply::Kept(self.local_kept_package(&space).await?.map(Box::new))
            }
            Call::Fetch { space } => {
                ensure_machine(member)?;
                (self.serve_fetch(&member.id, &space, answering)).await?;
                Reply::Streaming
            }
            Call::Share { edits } => {
                ensure_machine(member)?;
                Reply::Shared(self.take_edits(daemon, &member.id, edits).await?)
            }
            Call::Value {
                machine,
                setting,
                command,
            } => {
                ensure_machine(member)?;
                let from = super::values::Requester {
                    id: &member.id,
                    name: &member.name,
                };
                let asked = super::values::Asked {
                    machine: &machine,
                    setting: &setting,
                    command: &command,
                };
                self.route_value(from, asked).await?
            }
            // The link answers a ping itself.
            Call::Ping => Reply::Pong,
            Call::Serve { .. }
            | Call::RunValue { .. }
            | Call::ServeStream { .. }
            | Call::Expired { .. }
            | Call::Availability { .. }
            | Call::Named { .. }
            | Call::Retire { .. }
            | Call::RecordGrants
            | Call::Continue { .. }
            | Call::RerunCutOff { .. }
            | Call::AlertsMarked { .. }
            | Call::Stage { .. }
            | Call::StageCancelled { .. }
            | Call::Switch { .. }
            | Call::Shared { .. } => {
                anyhow::bail!(
                    "only the hub passes requests, expiries, availability, names, retirements, grants, hand-overs, reruns, rollouts, shared items and value commands to machines"
                )
            }
        })
    }

    /// Refuse a member's call once this daemon no longer takes the hub
    /// role, whose links are then closing.
    fn ensure_hub(&self, daemon: &dyn Daemon) -> Result<()> {
        anyhow::ensure!(
            self.is_hub(daemon,),
            "this daemon no longer takes the hub role"
        );
        Ok(())
    }

    /// The member `id`, refused once the hub revoked it.
    async fn admitted_member(&self, id: &MemberId) -> Result<Member> {
        let own = self.hub_identity().await?.public.clone();
        match members::find(&self.store.state(), id, &own) {
            Some(recorded) if recorded.revoked_at.is_none() => Ok(recorded.member),
            _ => Err(anyhow!("the hub revoked this machine's credential")),
        }
    }

    /// The listener and members of this daemon as the hub.
    pub(super) async fn local_hub_overview(&self, daemon: &dyn Daemon) -> Result<Overview> {
        self.own_member().await?;
        let own = self.hub_identity().await?.public.clone();
        let now = UnixTime::now();
        let state = self.store.state();
        let (mut members, revoked) = (
            members::list(&state, &own),
            members::revoked(&state, &own, now),
        );
        let connected = self.links.connected();
        for member in &mut members {
            member.connected = member.hub || connected.contains(&member.id);
            if member.hub {
                member.version = Some(env!("CARGO_PKG_VERSION").into());
                member.last_seen = None;
            }
        }
        self.with_availability(&mut members).await?;
        self.with_capacity(&mut members);
        Ok(Overview {
            listener: self.hub_listener(daemon),
            members,
            revoked,
            rollout: crate::rollouts::recorded(&self.store.state()),
        })
    }

    /// Revoke the credential of the member `selector` names, and end its link.
    /// The `caller`'s own link ends only once it has read the reply. The reply
    /// names the settings the member fetched from other machines.
    pub(super) async fn revoke_member(
        &self,
        selector: &str,
        caller: Option<&MemberId>,
    ) -> Result<Revoked> {
        let own = self.hub_identity().await?.public.clone();
        let selector = selector.to_owned();
        let (revoked, follow_ups) = self
            .store
            .write(move |tx| {
                let member = members::select(&tx.state(), &selector, &own)?;
                if member.hub {
                    return Err(Refusal::new(
                        Reason::NotReady,
                        "the hub's own machine holds no credential; set [machine.hub] enabled = false to end the hub role",
                    )
                    .into());
                }
                members::revoke(tx, &member.id)?;
                directory::forget(tx, &member.id)?;
                alerts::forget(tx, &member.id)?;
                super::queue::forget(tx, &member.id)?;
                let follow_ups = crate::packages::handovers::claims::forget(tx, &member.id)?;
                packages::forget_dark(tx, &member.id)?;
                packages::revoked(tx, &member.id)?;
                super::pool::forget(tx, &member.id)?;
                let fetched = super::value_fetches::of(&tx.state(), &member.id);
                Ok((Revoked { member, fetched }, follow_ups))
            })
            .await?;
        self.follow_up(follow_ups);
        if caller != Some(&revoked.member.id) {
            self.links.stop(&revoked.member.id);
        }
        self.alerts_dropped(&revoked.member.id);
        self.limit_relay.forget(&revoked.member.id);
        self.delete_ended_packages().await;
        Ok(revoked)
    }

    /// Revoke the credential of `member`, which leaves: its link stays
    /// open for the reply, and the member then closes it.
    async fn release_member(&self, id: &MemberId) -> Result<()> {
        let member = id.clone();
        let follow_ups = self
            .store
            .write(move |tx| {
                members::revoke(tx, &member)?;
                directory::forget(tx, &member)?;
                alerts::forget(tx, &member)?;
                super::queue::forget(tx, &member)?;
                let follow_ups = crate::packages::handovers::claims::forget(tx, &member)?;
                packages::forget_dark(tx, &member)?;
                packages::revoked(tx, &member)?;
                Ok(follow_ups)
            })
            .await?;
        self.follow_up(follow_ups);
        self.alerts_dropped(id);
        self.limit_relay.forget(id);
        self.delete_ended_packages().await;
        Ok(())
    }

    /// A pairing code, from the hub itself or through this machine's link.
    pub async fn hub_pairing(&self, daemon: &dyn Daemon) -> Result<Pairing> {
        if self.is_hub(daemon) {
            return self.issue_pairing(daemon).await;
        }
        match self.through_hub(Call::Pair).await? {
            Reply::Pairing(pairing) => Ok(pairing),
            reply => Err(unexpected(reply)),
        }
    }

    /// Revoke the member `selector` names, on the hub itself or through
    /// this machine's link.
    pub async fn revoke_hub_member(
        &self,
        daemon: &dyn Daemon,
        selector: String,
    ) -> Result<Revoked> {
        if self.is_hub(daemon) {
            return self.revoke_member(&selector, None).await;
        }
        match self.through_hub(Call::Revoke { member: selector }).await? {
            Reply::Revoked(revoked) => Ok(revoked),
            reply => Err(unexpected(reply)),
        }
    }
}

/// The clocks of a call a machine sent at `sent_at` by its own clock,
/// which arrives now by the hub's.
fn arrived(sent_at: UnixTime) -> Clocks {
    Clocks {
        sent: sent_at,
        received: UnixTime::now(),
    }
}

/// Refuse a call only a machine makes, such as a report of its spaces or
/// an event one passes up, from a device.
fn ensure_machine(member: &Member) -> Result<()> {
    anyhow::ensure!(
        member.kind == MemberKind::Machine,
        "only a machine reports, claims, keeps and passes up spaces, shares files and asks for values at the hub"
    );
    Ok(())
}

/// The overview a [`Call::Members`] reply carries.
pub(crate) fn overview(reply: Reply) -> Result<Overview> {
    match reply {
        Reply::Members(overview) => Ok(overview),
        reply => Err(unexpected(reply)),
    }
}
