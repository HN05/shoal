use std::sync::Arc;

use anyhow::Result;
use shoal_daemon_base::alerts::About;
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::{alerts::AlertKind, hub::packages::Departure};
use shoal_store::Write;

use super::decide::{self, Event, Step};
use super::records::{self, HandoverState};
use crate::follow_ups::FollowUps;
use crate::{
    Hub,
    daemon::Daemon,
    directory, log,
    members::{self, record::OpenLink},
};

impl Hub {
    /// The hand-overs end in the
    /// write that answers, so a release that reaches the hub later is
    /// refused.
    pub(crate) async fn keep_unchosen(
        &self,
        member: &MemberId,
        spaces: Vec<SpaceId>,
    ) -> Result<Vec<SpaceId>> {
        let member = member.clone();
        let (unchosen, follow_ups) = (self.store)
            .write(move |tx| {
                let (mut unchosen, mut follow_ups) = (Vec::new(), FollowUps::default());
                for space in spaces {
                    let (own, kept) = keep_if_unchosen(tx, &member, &space)?;
                    follow_ups = follow_ups.and(kept);
                    if own {
                        unchosen.push(space);
                    }
                }
                Ok((unchosen, follow_ups))
            })
            .await?;
        self.follow_up(follow_ups);
        Ok(unchosen)
    }

    pub(crate) async fn hear_stay(self: &Arc<Self>, daemon: &dyn Daemon, member: &MemberId) {
        self.hear_back(member).await;
        if let Err(error) = self.record_back(daemon, member, None).await {
            log!("hub: could not record that machine {member} stays: {error:#}");
        }
        self.retire_while_staying(member).await;
    }

    pub(crate) async fn record_back(
        &self,
        daemon: &dyn Daemon,
        member: &MemberId,
        link: Option<OpenLink>,
    ) -> Result<()> {
        let id = member.clone();
        let (stay, follow_ups) = (self.store)
            .write(move |tx| {
                match link {
                    Some(link) => members::links::opened(tx, &id, link)?,
                    None => members::links::set_leaving(tx, &id, false)?,
                }
                keep_spaces(tx, &id)
            })
            .await?;
        self.follow_up(follow_ups);
        for (space, departure) in stay {
            (self.tell_kept_space_stays(daemon, &space, (member, departure))).await;
        }
        Ok(())
    }

    pub(in crate::packages) async fn record_leaving(
        &self,
        member: &MemberId,
        leaving: bool,
    ) -> Result<()> {
        let member = member.clone();
        (self.store)
            .write(move |tx| members::links::set_leaving(tx, &member, leaving))
            .await
    }

    pub(in crate::packages) fn is_leaving(&self, member: &MemberId) -> bool {
        members::links::is_leaving(&self.store.state(), member)
    }

    pub(in crate::packages) async fn retire_own_while_staying(
        &self,
        daemon: &dyn Daemon,
        own: &MemberId,
    ) {
        if !self.is_leaving(own) {
            self.retire_own(daemon, own).await;
        }
    }

    pub(in crate::packages) async fn retire_while_staying(self: &Arc<Self>, member: &MemberId) {
        if self.is_leaving(member) {
            return;
        }
        if let Some(calls) = self.links.calls(member) {
            tokio::spawn((self.clone()).retire_taken_over(member.clone(), calls));
        }
    }

    async fn tell_kept_space_stays(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        (from, departure): (&MemberId, Departure),
    ) {
        let from = self.member_name(from).await;
        let space = self.shown_space(id).await;
        let left = match departure {
            Departure::HandedOver => format!("which machine {from} handed over"),
            Departure::WentDark => format!("which the hub took over from machine {from}"),
        };
        let message = format!(
            "Space {space}, {left}, waited on the hub for a machine that can launch its agent; {from} is back, where shoal resume {space} continues it"
        );
        let about = About::named(None);
        (self.notify(daemon, about, AlertKind::HandoverFailed, message)).await;
    }
}

fn keep_if_unchosen(
    tx: &Write<'_>,
    member: &MemberId,
    space: &SpaceId,
) -> Result<(bool, FollowUps)> {
    let recorded = records::of_space(&tx.state(), member, space)?;
    let standing = recorded.as_ref().map(|recorded| &recorded.standing);
    let listed_here = directory::owner(&tx.state(), space).as_ref() == Some(member);
    let own = decide::unchosen(standing, listed_here);
    let follow_ups = match recorded {
        Some(_) => records::change(tx, (member, space), Event::Back)?.1,
        None => FollowUps::default(),
    };
    Ok((own, follow_ups))
}

fn keep_spaces(
    tx: &Write<'_>,
    member: &MemberId,
) -> Result<(Vec<(SpaceId, Departure)>, FollowUps)> {
    let (mut stay, mut follow_ups) = (Vec::new(), FollowUps::default());
    for recorded in records::of_member(&tx.state(), member)? {
        let handover = &recorded.standing.handover;
        let (step, back) = records::change(tx, (member, &handover.space), Event::Back)?;
        follow_ups = follow_ups.and(back);
        if step == Step::Finish && recorded.standing.state == HandoverState::Released {
            stay.push((handover.space.clone(), handover.departure()));
        }
    }
    Ok((stay, follow_ups))
}
