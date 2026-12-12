//! `shoal queue start` on a pooled start or CI job: the hub grants it to a
//! machine as a won bid, and that machine starts it regardless of its
//! limits.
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

use super::decide;
use crate::{
    Hub,
    daemon::Daemon,
    placement::placed_machines,
    refusal::{Reason, Refusal},
    session::Calls,
};

/// How the hub reaches the machine a start-now grants: itself, or over
/// that machine's link.
enum Reach {
    Own,
    Link(Arc<Calls>),
}

impl Hub {
    /// As the hub: grant the pooled start or CI job of `entry` to the
    /// machine `named` names, as the member that sent it reads the
    /// selector, else to the one its placement ranks first among those that
    /// take it, and have that machine record it now, so its agent or job
    /// starts at once. Refused where that machine is offline, which leaves
    /// the task in the pool.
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
        let reach = self.reach(member)?;
        let space = &entry.task.space;
        let Some(task) = self.grant_pooled(space, &member.id).await? else {
            let message = format!("space {space} left the hub's pool meanwhile");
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

    /// The connected machine among `members` that the task of `entry` goes
    /// to: the one `named` names, else the one placement picks among those
    /// that take it.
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
            let whereabouts = self.whereabouts(directory, [&entry.task]);
            let followed = decide::followed(&whereabouts, source);
            named = decide::following_machine(&followed, named, directory)
                .map_err(|message| Refusal::new(Reason::NotReady, message))?;
        }
        let machines = placed_machines(members.iter(), entry.task.request.origin.as_deref());
        let labels = self.runner_labels.current();
        let machine = decide::starting_machine(&entry.task, &machines, (named, &labels))
            .map_err(|message| Refusal::new(Reason::NotReady, message))?;
        let member = (members.iter()).find(|member| member.id == machine);
        member.ok_or_else(|| anyhow!("the network has no machine {machine}"))
    }

    /// How the hub reaches `machine` to have it record a grant; refused
    /// while it is offline, before the hub grants it anything.
    fn reach(&self, machine: &Member) -> Result<Reach> {
        if machine.hub {
            return Ok(Reach::Own);
        }
        let Some(calls) = self.links.calls(&machine.id) else {
            let message = format!(
                "machine {} is offline, so it cannot start the space now",
                machine.name
            );
            return Err(Refusal::new(Reason::NotReady, message).into());
        };
        Ok(Reach::Link(calls))
    }

    /// Have the machine `reach` reaches record the tasks the hub granted it
    /// now, and start the CI job of `job` at once.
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

    /// Start the CI job of `space`, which the hub granted this machine and
    /// this machine queued, now, whatever the limits, as
    /// [`decide::started_now`] judges the outcome.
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

/// Refuse a start now of the stopped pooled start of space `number`, which
/// waits for a resume rather than a machine.
fn stopped_refusal(number: shoal_ids::space_ids::SpaceNumber) -> Refusal {
    let space = shoal_selectors::Selector::from(number);
    let message = format!(
        "space {space} is stopped in the hub's pool; shoal resume {space} offers it to the machines again"
    );
    Refusal::new(Reason::NotReady, message)
}

/// The machine `machine` names in `directory`, where the member `from` sent
/// it: `from` itself for an empty `--machine`.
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
