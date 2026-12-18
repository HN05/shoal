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
    hub::packages::{Retired, Retirement},
    model::Space,
};

use super::handovers::{claims, decide::Event, records as handovers};
use super::kept::{self, Change};
use super::sending;
use crate::{
    Hub,
    daemon::Daemon,
    log, membership,
    session::{Calls, unexpected},
};

impl Hub {
    pub(crate) async fn retire_taken_over(self: Arc<Self>, member: MemberId, calls: Arc<Calls>) {
        let retiring = self.have_retired(&member, async |call| calls.call(call).await);
        if let Err(error) = retiring.await {
            log!("hub: could not have machine {member} retire the spaces taken over: {error:#}");
        }
    }

    /// The hub's answer to a machine whose move kept its spaces there.
    pub(crate) async fn hear_move_kept(self: &Arc<Self>, member: &MemberId) {
        self.retire_while_staying(member).await;
    }

    /// Has this machine retire the spaces another machine took over from
    /// it, once a move of its spaces ended with them here. While the link
    /// is down, the hub has it retire them once the link opens.
    pub async fn move_kept(&self, daemon: &dyn Daemon) {
        if self.is_hub(daemon) {
            return self.own_moves_kept.notify_one();
        }
        if membership::load(&self.store.state()).is_none() {
            return;
        }
        if let Err(error) = self.through_hub(Call::MoveKept).await {
            log!("hub: could not tell the hub that a move kept this machine's spaces: {error:#}");
        }
    }

    /// Retires the hub's own spaces taken over once a move kept them, apart
    /// from the request that ended the move, which waits for none.
    pub(crate) async fn keep_retiring_after_own_moves(&self, daemon: &dyn Daemon) {
        loop {
            self.own_moves_kept.notified().await;
            match self.own_member().await {
                Ok(own) => self.retire_own_while_staying(daemon, &own).await,
                Err(error) => log!("hub: could not read its own machine to retire: {error:#}"),
            }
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

    /// Returns the spaces that went, or that this machine no longer has. A
    /// space a move takes is not among them, and its user hears nothing,
    /// as the move's end has the hub ask again.
    pub(crate) async fn retire(&self, daemon: &dyn Daemon, spaces: Vec<SpaceId>) -> Vec<SpaceId> {
        let (found, mut retired) = found_spaces(daemon, spaces).await;
        for space in found {
            match self.retire_one(daemon, &space).await {
                Ok(Retirement::Retired(_)) => retired.push(space.id),
                Ok(Retirement::AfterMove) => {
                    log!("hub: space {} retires once its move ends", space.id)
                }
                Err(error) => {
                    let about = About::space(&space.name, &space.id);
                    let message = unretired_message(&space, &error);
                    (self.notify(daemon, about, AlertKind::SpaceConflict, message)).await;
                }
            }
        }
        retired
    }

    async fn retire_one(&self, daemon: &dyn Daemon, space: &Space) -> Result<Retirement> {
        let diverged = self.diverged(daemon, space).await;
        let retirement = daemon.packages().retire_space(space, diverged).await?;
        if let (true, Retirement::Retired(retired)) = (diverged, &retirement) {
            let about = About::space(&space.name, &space.id);
            let label = format!("{} ({})", space.name, Selector::from(space.number));
            let message = diverged_message(&label, retired);
            (self.notify(daemon, about, AlertKind::SpaceDiverged, message)).await;
        }
        Ok(retirement)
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

fn diverged_message(label: &str, retired: &Retired) -> String {
    let kept = match &retired.handed_on {
        Some(handed_on) => format!(
            "machine {} keeps that work as checkpoint {} of the space, and its agent heard of it; this machine also keeps it: {}",
            handed_on.machine, handed_on.checkpoint, retired.opens
        ),
        None => format!("this machine keeps that work: {}", retired.opens),
    };
    format!(
        "{label} changed on this machine after the package another machine took it over from, so the two diverged; this machine removed its copy, and {kept}"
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
