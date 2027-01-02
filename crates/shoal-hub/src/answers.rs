mod membership;

use anyhow::{Result, anyhow};
use shoal_protocol::hub::{
    Member, Overview,
    dark::Clocks,
    link::{Call, Reply},
    pool::BidOutcome,
};

use std::sync::Arc;

use shoal_core::update::Target;
use shoal_ids::member_ids::MemberId;
use shoal_schedule::placement::pool::Bid;
use tokio::sync::OwnedRwLockReadGuard;

use super::{
    directory, members,
    packages::{Continuation, Sent},
    session::{Calls, unexpected},
    streams::Answering,
};
use crate::{Hub, daemon::Daemon, pool::bids::window::Joining, time::UnixTime};

/// The daemon operation is held so an update never exits between a change and the reply that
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
            let reply = match call {
                Call::SubmitNotice { .. } => Reply::RetryNotice,
                _ => Reply::Failed { message },
            };
            return (reply, held);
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

    async fn answer_call(
        self: &Arc<Self>,
        daemon: &Arc<dyn Daemon>,
        member: &Member,
        call: Call,
        (calls, answering): (&Calls, Answering),
    ) -> Result<Reply> {
        if !self.is_hub(&**daemon) {
            return match call {
                Call::SubmitNotice { .. } => Ok(Reply::RetryNotice),
                _ => anyhow::bail!("this daemon no longer takes the hub role"),
            };
        }
        let admitted = match self.admitted_member(&member.id).await {
            Ok(admitted) => admitted,
            Err(_)
                if matches!(call, Call::SubmitNotice { .. })
                    && members::admitted(&self.store.state(), &member.id) =>
            {
                return Ok(Reply::RetryNotice);
            }
            Err(error) => return Err(error),
        };
        let member = &admitted;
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
                self.hear_staged(&member.id, version, stage).await?;
                Reply::Delivered
            }
            Call::Report {
                report,
                notice_floor,
                deferred,
                reserved,
                kept,
                present,
                capacity,
                medians,
                repositories,
                worktrees,
                sent_at,
                heard,
            } => {
                let report = report.on_hub_clock(arrived(sent_at));
                let out_of_risk = capacity.as_ref().is_some_and(|capacity| !capacity.at_risk);
                if let Some(link) = self.links.serving(&member.id, calls) {
                    self.keep_capacity((&member.id, Some(link)), &report, capacity, medians);
                    if out_of_risk {
                        self.forget_packages_out_of_risk(&member.id).await;
                    }
                }
                let held = directory::Held {
                    deferred,
                    reserved,
                    kept,
                    present,
                };
                let inventory = directory::Inventory {
                    repositories,
                    worktrees,
                };
                let held = (held, inventory);
                Reply::Reported(
                    self.record_report(&**daemon, (&member.id, report, notice_floor), held, heard)
                        .await?,
                )
            }
            Call::Unreported { unreported } => {
                if let Some(link) = self.links.serving(&member.id, calls) {
                    (self.capacities).keep_unreported((&member.id, Some(link)), unreported);
                }
                Reply::Delivered
            }
            Call::ReportAlerts { report } => {
                Reply::AlertsReported(self.record_alert_report(&member.id, report).await?)
            }
            Call::MarkAlerts { machine, marks } => {
                self.take_alert_marks(&machine, marks).await?;
                Reply::Delivered
            }
            Call::FollowAlerts => {
                let (out, _) = answering.streams(false);
                self.serve_alert_copies(member.id.clone(), out);
                Reply::Streaming
            }
            Call::ReportPolls { report } => {
                let linked = || self.links.serving(&member.id, calls).is_some();
                (self.poll_relay).report_while(member.id.clone(), report, linked);
                Reply::Delivered
            }
            Call::SharePoll { read } => {
                self.poll_relay.share(member.id.clone(), read);
                Reply::Delivered
            }
            Call::FollowPolls => {
                let (out, _) = answering.streams(false);
                self.serve_poll_news(member.id.clone(), out);
                Reply::Streaming
            }
            Call::ReportLimits { report } => {
                let linked = || self.links.serving(&member.id, calls).is_some();
                let (id, name) = (member.id.clone(), member.name.clone());
                self.limit_relay.report_while(id, name, report, linked);
                Reply::Delivered
            }
            Call::FollowLimits => {
                let (out, _) = answering.streams(false);
                self.serve_limit_news(member.id.clone(), out);
                Reply::Streaming
            }
            Call::PushRecords => {
                let streams = answering.streams(true);
                self.take_pushed_records(member.id.clone(), streams);
                Reply::Streaming
            }
            Call::FollowRecords => {
                let streams = answering.streams(true);
                self.serve_records(member.id.clone(), streams);
                Reply::Streaming
            }
            Call::FollowOpenItems { origin } => {
                let (out, _) = answering.streams(false);
                Self::serve_open_items(daemon.clone(), origin, out);
                Reply::Streaming
            }
            Call::Claim {
                space,
                ticket,
                takeover_through,
                last_issued_notice,
            } => {
                let claim = (ticket.as_ref(), takeover_through);
                let (number, notice_floor) = self
                    .record_space_claim(&member.id, &space, claim, last_issued_notice)
                    .await?;
                Reply::Claimed {
                    number,
                    notice_floor,
                }
            }
            Call::ClaimRestored { space } => {
                let (number, notice_floor) = self.record_restore_claim(&member.id, &space).await?;
                Reply::Claimed {
                    number,
                    notice_floor,
                }
            }
            Call::Pool { task } => {
                Reply::Pooled(self.record_pooled(&**daemon, &member.id, *task).await?)
            }
            Call::Offers => Reply::Offers(self.offers_for(&**daemon, &member.id).await?),
            Call::Bid {
                bid: id,
                space,
                blocker_revision,
                capacity,
                seed_delay,
            } => {
                let bid = Bid {
                    machine: member.id.clone(),
                    capacity,
                    seed_delay,
                };
                // A call its link outlived goes unheard, and the link's end
                // withdrew what came on it.
                let Some(link) = self.links.serving(&member.id, calls) else {
                    return Ok(Reply::Bid(BidOutcome::Lost));
                };
                let joining = Joining {
                    id,
                    bid,
                    revision: blocker_revision,
                    link: Some(link),
                };
                Reply::Bid(self.record_bid(&**daemon, &space, joining).await?)
            }
            Call::WithdrawBid { space, bid } => {
                let link = self.links.serving(&member.id, calls);
                let withdrawn = self.record_withdrawal((&member.id, link), &space, bid.as_ref());
                Reply::Bid(withdrawn.await?)
            }
            Call::FollowPool => {
                let (out, _) = answering.streams(false);
                self.serve_pool_changes(out);
                Reply::Streaming
            }
            Call::Confirm {
                space,
                bid,
                recorded,
            } => {
                let granted = (&member.id, bid.as_ref());
                (self.record_confirmed(&**daemon, granted, &space, recorded)).await?;
                Reply::Delivered
            }
            Call::Sent { space } => {
                self.record_sent(&member.id, &space).await?;
                Reply::Delivered
            }
            Call::ReportJobs { report } => {
                Reply::JobsMerged(self.record_job_report(&member.id, *report).await?)
            }
            Call::Unclaim { space, bid } => {
                let link = self.links.serving(&member.id, calls);
                (self.record_return((&member.id, link), &space, bid.as_ref())).await?;
                Reply::Delivered
            }
            Call::JobReran { job } => {
                self.hear_rerun(&**daemon, &member.id, &job).await?;
                Reply::Delivered
            }
            Call::JobStopped { bound } => {
                self.record_job_stopped(bound).await?;
                Reply::Delivered
            }
            Call::Grants => Reply::Pool(self.granted_to(&member.id).await?),
            Call::PoolEntries => Reply::Pool(self.local_pool_entries().await?),
            Call::Settle {
                space,
                machine,
                ticket,
            } => Reply::Settled(self.record_settled_move(&space, &machine, &ticket).await?),
            Call::Describe { description } => {
                Reply::Availability(self.describe_member(&member.id, description).await?)
            }
            Call::Directory => Reply::Directory(self.local_directory(&**daemon).await?),
            Call::Repositories => Reply::Directory(self.local_repositories(&**daemon).await?),
            Call::Place {
                mut request,
                poolable,
            } => {
                request.caller = member.id.clone();
                Reply::Placed(self.place_for(&**daemon, request, poolable).await?)
            }
            Call::OpenModes { mut request } => {
                request.caller = member.id.clone();
                Reply::Modes(self.open_modes_for(&**daemon, request).await?)
            }
            Call::Owner { space } => Reply::Owner(
                self.local_space_owner(&**daemon, &space, &member.id)
                    .await?,
            ),
            Call::FindWorktree { worktree } => {
                Reply::Worktree(self.local_worktree_home(&**daemon, &worktree).await?)
            }
            Call::Forward {
                machine,
                request,
                delivery,
            } => self
                .route_request(&**daemon, member, &machine, request, delivery)
                .await
                .map_err(super::routing::machine_error)?,
            Call::Route { space, request } => {
                (self.route_to_space(&**daemon, member, &space, request)).await?
            }
            Call::RouteStream { space, request } => {
                (self.route_stream_to_space(daemon, member, &space, request, answering)).await?
            }
            Call::Stream { machine, request } => {
                (self.route_stream(daemon, &machine, request, answering)).await?
            }
            Call::Devices { keeping } => Reply::Devices(daemon.devices().keep(keeping).await?),
            Call::ActionApproval { proposal, origin } => {
                self.route_action_approval(&**daemon, proposal, origin)
                    .await?
            }
            Call::SubmitNotice {
                member: sender,
                number,
                notice,
            } => {
                let number = number.ok_or_else(|| anyhow!("the notice awaits a restore claim"))?;
                self.submit_notice(&member.id, sender, number, notice)
                    .await?
            }
            Call::Tell { told } => self.route_told(&**daemon, &member.id, told).await?,
            Call::App {
                method,
                device,
                data,
            } => {
                let (out, _) = answering.streams(false);
                (daemon.clone().apps()).serve_app_request(method, device, data, out)?;
                Reply::Streaming
            }
            Call::Keep {
                space,
                built_at,
                start,
            } => {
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
            Call::Release { space, handover } => {
                self.hear_release(&member.id, &space, handover).await?;
                Reply::Delivered
            }
            Call::GoingDark {
                lagging,
                busy,
                sent_at,
            } => {
                let clocks = arrived(sent_at);
                let lagging = (lagging.into_iter())
                    .map(|lag| lag.on_hub_clock(clocks))
                    .collect();
                self.hear_going_dark(&member.id, (lagging, busy)).await?;
                Reply::Delivered
            }
            Call::Restarting => {
                self.hear_restarting(&member.id).await?;
                Reply::Delivered
            }
            Call::CutOff { jobs, sent_at } => {
                let clocks = arrived(sent_at);
                let jobs = (jobs.into_iter())
                    .map(|job| job.on_hub_clock(clocks))
                    .collect();
                self.hear_cut_off(&member.id, jobs).await?;
                Reply::Delivered
            }
            Call::Stay => {
                self.hear_stay(&**daemon, &member.id).await;
                Reply::Delivered
            }
            Call::MoveKept => {
                self.hear_move_kept(&member.id).await;
                Reply::Delivered
            }
            Call::Unconfirmed { spaces } => {
                Reply::Unchosen(self.keep_unchosen(&member.id, spaces).await?)
            }
            Call::PackagesLacking => {
                Reply::PackagesLacking(self.packages_lacking_of(&member.id).await?)
            }
            Call::Kept { space } => {
                Reply::Kept(self.local_kept_package(&space).await?.map(Box::new))
            }
            Call::Fetch { space } => {
                (self.serve_fetch(&member.id, &space, answering)).await?;
                Reply::Streaming
            }
            Call::Share { edits } => {
                Reply::Shared(self.take_edits(daemon, &member.id, edits).await?)
            }
            Call::Value {
                machine,
                setting,
                command,
            } => {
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
            Call::Ping => Reply::Pong,
            Call::Serve { .. }
            | Call::DeliverNotice { .. }
            | Call::RunValue { .. }
            | Call::ServeStream { .. }
            | Call::Expired { .. }
            | Call::Availability { .. }
            | Call::Named { .. }
            | Call::ReportAgain
            | Call::Retire { .. }
            | Call::RecordGrants { .. }
            | Call::Continue { .. }
            | Call::RerunCutOff { .. }
            | Call::AlertsMarked { .. }
            | Call::Stage { .. }
            | Call::StageCancelled { .. }
            | Call::Switch { .. }
            | Call::DevicesRevoked { .. }
            | Call::Shared { .. } => {
                anyhow::bail!(
                    "only the hub passes requests, expiries, availability, names, retirements, grants, hand-overs, reruns, rollouts, requests for reports, shared items and value commands to machines"
                )
            }
        })
    }
}

fn arrived(sent_at: UnixTime) -> Clocks {
    Clocks {
        sent: sent_at,
        received: UnixTime::now(),
    }
}

pub(crate) fn overview(reply: Reply) -> Result<Overview> {
    match reply {
        Reply::Members(overview) => Ok(overview),
        reply => Err(unexpected(reply)),
    }
}
