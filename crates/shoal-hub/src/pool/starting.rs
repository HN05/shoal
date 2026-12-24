use std::sync::Arc;

use anyhow::{Context as _, Result, anyhow};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    hub::{
        MachineSelector, Member,
        directory::Directory,
        link::{Call, Reply},
        pool::{PoolAnswer, PoolEntry},
    },
    protocol::Body,
};

use super::{bids::GrantedBy, decide};
use crate::{
    Hub,
    daemon::Daemon,
    placement::placed_machines,
    refusal::{Reason, Refusal},
    session::Calls,
};

enum Reach {
    Own,
    Link(Arc<Calls>),
}

impl Hub {
    pub(super) async fn start_pooled_now(
        &self,
        daemon: &dyn Daemon,
        directory: &Directory,
        entry: &PoolEntry,
        named: Option<(&MachineSelector, &Member)>,
    ) -> Result<Body> {
        if entry.stopped {
            return Err(stopped_refusal(entry.task.number).into());
        }
        let members = self.local_hub_overview(daemon).await?.members;
        let member = self.starting_member(directory, entry, named, &members)?;
        let reach = self.reach(member).await?;
        let space = &entry.task.space;
        let Some(task) = self
            .grant_pooled(
                space,
                (&member.id, GrantedBy::User),
                entry.task.blocker_revision(),
            )
            .await?
        else {
            let message = format!(
                "space {space} changed or left the hub's pool. Check shoal queue and try again"
            );
            return Err(Refusal::new(Reason::NotReady, message).into());
        };
        self.lose_bids(space).await;
        // The grant stands whatever the call's outcome: the machine may
        // have recorded it, and else records it as it next reads its grants.
        let job = task.job().is_some().then_some(space);
        (self.have_record_grants(daemon, reach, job).await).with_context(|| {
            format!(
                "machine {} did not start space {space} it was granted; a grant it did not give back stands, and it records it as it next reads the hub's pool",
                member.name
            )
        })?;
        Ok(Body::PooledSpace(Box::new(PoolAnswer {
            space: task.listed(&member.id, entry.pooled_at),
            previous_name: None,
            granted_to: Some(member.name.clone()),
        })))
    }

    fn starting_member<'a>(
        &self,
        directory: &Directory,
        entry: &PoolEntry,
        named: Option<(&MachineSelector, &Member)>,
        members: &'a [Member],
    ) -> Result<&'a Member> {
        let mut named =
            (named.map(|(machine, from)| named_machine(directory, machine, from))).transpose()?;
        if let Some(source) = entry.task.follows() {
            let followed = decide::followed(directory, source);
            named = decide::following_machine(&followed, named, directory)
                .map_err(|message| Refusal::new(Reason::NotReady, message))?;
        }
        let machines = placed_machines(members.iter(), entry.task.request.origin.as_ref());
        let labels = self.runner_labels.current();
        let machine = decide::starting_machine(&entry.task, &machines, (named, &labels))
            .map_err(|message| Refusal::new(Reason::NotReady, message))?;
        let member = (members.iter()).find(|member| member.id == machine);
        member.ok_or_else(|| anyhow!("the network has no machine {machine}"))
    }

    /// Refuses an offline machine before the hub grants it anything.
    async fn reach(&self, machine: &Member) -> Result<Reach> {
        if machine.hub {
            return Ok(Reach::Own);
        }
        let Some(calls) = self.link_to(&machine.id).await else {
            let message = format!(
                "machine {} is offline, so it cannot start the space now",
                machine.name
            );
            return Err(Refusal::new(Reason::NotReady, message).into());
        };
        Ok(Reach::Link(calls))
    }

    async fn have_record_grants(
        &self,
        daemon: &dyn Daemon,
        reach: Reach,
        job: Option<&SpaceId>,
    ) -> Result<()> {
        let calls = match reach {
            Reach::Own => return Box::pin(self.record_grants(daemon, job)).await,
            Reach::Link(calls) => calls,
        };
        let call = Call::RecordGrants {
            start_job: job.cloned(),
        };
        match calls.call(call).await? {
            Reply::Delivered => Ok(()),
            reply => Err(anyhow!("the machine answered with an unexpected {reply:?}")),
        }
    }

    pub(super) async fn start_job_now(&self, daemon: &dyn Daemon, space: &SpaceId) -> Result<()> {
        let jobs = daemon.pooled_jobs();
        let started = match jobs.waiting_job(space).await? {
            Some(entry) => daemon.queue().start_now(&entry).await,
            None => Ok(()),
        };
        let waiting = jobs.waiting_job(space).await?.is_some();
        let here = jobs.claimed_job(space).await?;
        decide::started_now(started, (waiting, here))
            .with_context(|| format!("starting the CI job of space {space}"))
    }
}

fn stopped_refusal(number: shoal_ids::space_ids::SpaceNumber) -> Refusal {
    let space = shoal_selectors::Selector::from(number);
    let message = format!(
        "space {space} is stopped in the hub's pool; shoal resume {space} offers it to the machines again"
    );
    Refusal::new(Reason::NotReady, message)
}

fn named_machine<'a>(
    directory: &'a Directory,
    machine: &MachineSelector,
    from: &'a Member,
) -> Result<&'a Member> {
    let named = match machine {
        MachineSelector::This => return Ok(from),
        MachineSelector::Named(named) => directory.named_machine(named),
    };
    named.map_err(|message| Refusal::new(Reason::NotFound, message).into())
}

#[cfg(test)]
mod tests;
