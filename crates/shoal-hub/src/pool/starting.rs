//! As the hub: `shoal queue start` on a pooled start, which the hub grants
//! to a machine as a won bid, starting regardless of the limits there.
use std::sync::Arc;

use anyhow::{Context as _, Result, anyhow};
use shoal_protocol::{
    hub::{
        MachineSelector, Member, MemberKind,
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
    /// As the hub: grant the pooled start of `entry` to the machine `named`
    /// names, as the member that sent it reads the selector, else to the
    /// one its placement ranks first, and have that machine record it now,
    /// so its agent starts at once. Refused for a CI job, and where that
    /// machine is offline, which leaves the start in the pool.
    pub(super) async fn start_pooled_now(
        &self,
        daemon: &dyn Daemon,
        directory: &Directory,
        entry: &PoolEntry,
        named: Option<(&MachineSelector, &Member)>,
    ) -> Result<Body> {
        // A machine claims a CI job for itself, by `queue start` there.
        if entry.task.job().is_some() {
            return Err(shoal_protocol::model::SpaceTask::CiJob.refusal(entry.task.number));
        }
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
        (self.have_record_grants(daemon, reach).await).with_context(|| {
            format!(
                "machine {} did not confirm the start of space {space} it was granted, which it records as it next reads the hub's pool",
                member.name
            )
        })?;
        Ok(Body::PooledSpace(Box::new(PoolAnswer {
            space: task.listed(&member.id, entry.pooled_at),
            previous_name: None,
            granted_to: Some(member.name.clone()),
        })))
    }

    /// The connected machine among `members` that the start of `entry`
    /// goes to: the one `named` names, else the one placement picks.
    fn starting_member<'a>(
        &self,
        directory: &Directory,
        entry: &PoolEntry,
        named: Option<(&MachineSelector, &Member)>,
        members: &'a [Member],
    ) -> Result<&'a Member> {
        let named =
            (named.map(|(machine, from)| named_machine(directory, machine, from))).transpose()?;
        let machines = placed_machines(members.iter(), entry.task.request.origin.as_deref());
        let machine = decide::starting_machine(&entry.task.request, &machines, named)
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

    /// Have the machine `reach` reaches record the starts the hub granted
    /// it now.
    async fn have_record_grants(&self, daemon: &dyn Daemon, reach: Reach) -> Result<()> {
        let calls = match reach {
            Reach::Own => return Box::pin(self.record_grants(daemon)).await,
            Reach::Link(calls) => calls,
        };
        match calls.call(Call::RecordGrants).await? {
            Reply::Delivered => Ok(()),
            reply => Err(anyhow!("the machine answered with an unexpected {reply:?}")),
        }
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
/// it: `from` itself for an empty `--machine`, which a device cannot name.
fn named_machine<'a>(
    directory: &'a Directory,
    machine: &MachineSelector,
    from: &'a Member,
) -> Result<&'a Member> {
    let named = match machine {
        MachineSelector::This if from.kind == MemberKind::Machine => return Ok(from),
        MachineSelector::This => Err(format!(
            "{} is no machine, so --machine needs a machine's name",
            from.name
        )),
        MachineSelector::Named(named) => directory.named_machine(named),
    };
    named.map_err(|message| Refusal::new(Reason::NotFound, message).into())
}

#[cfg(test)]
mod tests;
