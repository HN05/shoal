//! As the hub: `shoal queue start` on a pooled start, which the hub grants
//! to a machine as a won bid, starting regardless of the limits there.
use anyhow::{Result, anyhow};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::{
    hub::{
        Member,
        directory::Directory,
        link::{Call, Reply},
        pool::{PoolAnswer, PoolEntry},
    },
    protocol::Body,
};

use super::{decide, records};
use crate::{
    Hub,
    daemon::Daemon,
    placement::placed_machines,
    refusal::{Reason, Refusal},
};

impl Hub {
    /// As the hub: grant the pooled start of `entry` to the machine `named`
    /// names, else to the one its placement ranks first, and have that
    /// machine record it now, so its agent starts at once. Refused where
    /// that machine cannot be reached, which leaves the start in the pool,
    /// and for a CI job.
    pub(super) async fn start_pooled_now(
        &self,
        daemon: &dyn Daemon,
        directory: &Directory,
        entry: &PoolEntry,
        named: Option<&str>,
    ) -> Result<Body> {
        // A machine claims a CI job for itself, by `queue start` there.
        if entry.task.job().is_some() {
            return Err(shoal_protocol::model::SpaceTask::CiJob.refusal(entry.task.number));
        }
        let members = self.local_hub_overview(daemon).await?.members;
        let named = named
            .map(|named| directory.named_machine(named))
            .transpose();
        let named = named.map_err(|message| Refusal::new(Reason::NotFound, message))?;
        let machines = placed_machines(members.iter(), entry.task.request.origin.as_deref());
        let machine =
            decide::starting_machine(&entry.task.request, &machines, named.map(|m| &m.id))
                .map_err(|message| Refusal::new(Reason::NotReady, message))?;
        let member = (members.iter()).find(|member| member.id == machine);
        let member = member.ok_or_else(|| anyhow!("the hub has no machine {machine}"))?;
        let space = &entry.task.space;
        let Some(task) = self.grant_pooled(space, &machine).await? else {
            let message = format!("space {space} left the hub's pool meanwhile");
            return Err(Refusal::new(Reason::NotReady, message).into());
        };
        self.lose_bids(space).await;
        if let Err(error) = self.have_record_grants(daemon, member).await {
            self.withdraw_grant(space, &machine).await?;
            return Err(error);
        }
        Ok(Body::PooledSpace(Box::new(PoolAnswer {
            space: task.listed(&machine, entry.pooled_at),
            previous_name: None,
        })))
    }

    /// Have `machine` record the starts the hub granted it now: the hub's
    /// own machine at once, another over its link. Refused while it is
    /// offline.
    async fn have_record_grants(&self, daemon: &dyn Daemon, machine: &Member) -> Result<()> {
        if machine.hub {
            return Box::pin(self.record_grants(daemon)).await;
        }
        let Some(calls) = self.links.calls(&machine.id) else {
            let message = format!(
                "machine {} is offline, so it cannot start the space now",
                machine.name
            );
            return Err(Refusal::new(Reason::NotReady, message).into());
        };
        match calls.call(Call::RecordGrants).await? {
            Reply::Delivered => Ok(()),
            reply => Err(anyhow!(
                "machine {} answered with an unexpected {reply:?}",
                machine.name
            )),
        }
    }

    /// Withdraw the grant of the pooled start of `space` to `machine`,
    /// which could not record it, leaving the start in the pool.
    async fn withdraw_grant(&self, space: &SpaceId, machine: &MemberId) -> Result<()> {
        let (space, machine) = (space.clone(), machine.clone());
        (self.store)
            .write(move |tx| records::withdraw(tx, &space, &machine))
            .await?;
        self.pool_changed();
        Ok(())
    }
}
