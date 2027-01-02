use std::sync::Arc;

use anyhow::{Result, bail};
use shoal_protocol::hub::link::{Call, Reply};
use tokio::sync::OwnedRwLockReadGuard;

use crate::{Hub, daemon::Daemon, pool::imports::Continued, session::Calls, streams::Answering};

impl Hub {
    pub(crate) async fn answer_hub_call(&self, daemon: &dyn Daemon, call: Call) -> Result<Reply> {
        match call {
            Call::DeliverNotice { id, notice } => self.deliver_notice(daemon, id, notice).await,
            Call::Serve { request } => Ok(Reply::Answered(
                self.serve_forwarded(daemon, request).await?,
            )),
            Call::ActionApproval { proposal, origin } => {
                self.answer_action_approval(daemon, proposal, origin).await
            }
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
            Call::Retire { space } => Ok(Reply::Retired(self.retire(daemon, &space).await)),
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
                let continued = (from.as_str(), departure, claimed);
                Ok(match self.continue_here(daemon, &space, continued).await? {
                    Continued::Here => Reply::Delivered,
                    Continued::NoRoom => Reply::NoRoom,
                })
            }
            Call::RecordGrants { start_job } => {
                // Boxed: recording runs the start, which may come back here.
                Box::pin(self.record_grants(daemon, start_job.as_ref())).await?;
                Ok(Reply::Delivered)
            }
            Call::RerunCutOff { job } => Ok(Reply::CutOffRerun(
                daemon.cut_off_jobs().rerun_cut_off(&job).await?,
            )),
            Call::JobReran { job } => {
                daemon.cut_off_jobs().report_rerun(&job).await?;
                Ok(Reply::Delivered)
            }
            _ => bail!("a machine answers only what the hub passes it from other machines"),
        }
    }

    /// The daemon operation is held until the reply is written, so an
    /// update never exits between a change and the reply that reports it.
    pub(crate) async fn answer_from_hub(
        self: Arc<Self>,
        daemon: Arc<dyn Daemon>,
        call: Call,
        (calls, answering): (Arc<Calls>, Answering),
    ) -> (Reply, Option<OwnedRwLockReadGuard<()>>) {
        let Some(operation) = self.gates.operation_unless_exiting().await else {
            let message = "this machine's daemon is restarting; try again once it is back";
            let reply = match call {
                Call::DeliverNotice { .. } => Reply::RetryNotice,
                _ => Reply::Failed {
                    message: message.into(),
                },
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
                let told = crate::renaming::Named {
                    member,
                    name,
                    revision,
                };
                (self.take_name(&calls, told).await).map(|()| Reply::Delivered)
            }
            Call::ReportAgain => {
                self.reported.ask();
                Ok(Reply::Delivered)
            }
            call => self.answer_hub_call(&*daemon, call).await,
        };
        (crate::session::reply(answered), Some(operation))
    }
}
