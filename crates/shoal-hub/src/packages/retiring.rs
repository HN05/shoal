use shoal_selectors::Selector;
use shoal_store::Write;
use std::sync::Arc;

use crate::follow_ups::FollowUps;
use anyhow::Result;
use shoal_daemon_base::alerts::About;
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::{
    alerts::AlertKind,
    hub::link::{Call, Reply},
    model::Space,
};

use super::handovers::{claims, decide::Event, records as handovers};
use super::kept::{self, Change};
use super::sending;
use crate::{
    Hub,
    daemon::Daemon,
    log,
    session::{Calls, unexpected},
};

impl Hub {
    pub(crate) async fn retire_taken_over(self: Arc<Self>, member: MemberId, calls: Arc<Calls>) {
        let retiring = self.have_retired(&member, async |call| calls.call(call).await);
        if let Err(error) = retiring.await {
            log!("hub: could not have machine {member} retire the spaces taken over: {error:#}");
        }
    }

    pub(super) async fn retire_own(&self, daemon: &dyn Daemon, own: &MemberId) {
        let retiring =
            self.have_retired(own, async |call| self.answer_hub_call(daemon, call).await);
        if let Err(error) = retiring.await {
            log!("hub: could not retire its own spaces taken over: {error:#}");
        }
    }

    async fn have_retired(
        &self,
        member: &MemberId,
        ask: impl AsyncFnOnce(Call) -> Result<Reply>,
    ) -> Result<()> {
        let spaces = claims::taken_from(&self.store.state(), member)?;
        if spaces.is_empty() {
            return Ok(());
        }
        let retired = match ask(Call::Retire { spaces }).await? {
            Reply::Retired(retired) => retired,
            reply => return Err(unexpected(reply)),
        };
        let member = member.clone();
        let follow_ups = (self.store)
            .write(move |tx| forget_retired(tx, &member, &retired))
            .await?;
        self.follow_up(follow_ups);
        self.delete_ended_packages().await;
        Ok(())
    }

    pub(crate) async fn retire(&self, daemon: &dyn Daemon, spaces: Vec<SpaceId>) -> Vec<SpaceId> {
        let (found, mut retired) = found_spaces(daemon, spaces).await;
        for space in found {
            match self.retire_one(daemon, &space).await {
                Ok(()) => retired.push(space.id),
                Err(error) => {
                    let about = About::space(&space.name, &space.id);
                    let message = unretired_message(&space, &error);
                    (self.notify(daemon, about, AlertKind::SpaceConflict, message)).await;
                }
            }
        }
        retired
    }

    async fn retire_one(&self, daemon: &dyn Daemon, space: &Space) -> Result<()> {
        let diverged = self.diverged(daemon, space).await;
        let opens = daemon.packages().retire_space(space).await?;
        if diverged {
            let about = About::space(&space.name, &space.id);
            let message = diverged_message(space, &opens);
            (self.notify(daemon, about, AlertKind::SpaceDiverged, message)).await;
        }
        Ok(())
    }

    async fn diverged(&self, daemon: &dyn Daemon, space: &Space) -> bool {
        let sent = sending::sent_state(&self.store.state(), &space.id);
        match (sent, daemon.packages().package_state(space).await) {
            (Ok(Some(sent)), Ok(now)) => sent != now,
            _ => true,
        }
    }
}

/// A space this machine cannot read is in neither, for the hub to name again.
async fn found_spaces(daemon: &dyn Daemon, ids: Vec<SpaceId>) -> (Vec<Space>, Vec<SpaceId>) {
    let (mut found, mut gone) = (Vec::new(), Vec::new());
    for id in ids {
        match daemon.spaces().find_space(&id).await {
            Ok(Some(space)) => found.push(space),
            Ok(None) => gone.push(id),
            Err(error) => {
                log!("hub: could not read space {id}, which another machine took over: {error:#}")
            }
        }
    }
    (found, gone)
}

fn diverged_message(space: &Space, opens: &str) -> String {
    let (name, number) = (&space.name, space.number);
    format!(
        "{name} ({number}) changed on this machine after the package another machine took it over from, so the two diverged; this machine removed its copy, keeping that work: {opens}",
        number = Selector::from(number)
    )
}

fn unretired_message(space: &Space, error: &anyhow::Error) -> String {
    let (name, number) = (&space.name, space.number);
    format!(
        "{name} ({number}) runs here and on the machine that took it over, since this machine could not remove its copy: {error:#}; shoal rm {number} here removes it, keeping a checkpoint",
        number = Selector::from(number)
    )
}

fn forget_retired(tx: &Write<'_>, member: &MemberId, retired: &[SpaceId]) -> Result<FollowUps> {
    let mut follow_ups = FollowUps::default();
    for space in retired {
        let (_, forgot) = handovers::change(tx, (member, space), Event::Retired)?;
        follow_ups = follow_ups.and(forgot);
        kept::change(tx, space, Change::Retired(member))?;
    }
    Ok(follow_ups)
}

#[cfg(test)]
mod tests;
