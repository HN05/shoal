//! How the request a picker offers spaces for judges each of them: this
//! machine's spaces by the check the request declares, and the other joined
//! machines' by each machine's own daemon.
use crate::Spaces;
use crate::daemon::Daemon;
use std::collections::HashMap;

use anyhow::{Result, bail};
use futures_util::future::join_all;
use shoal_daemon_base::callers::reach::{Need, Question, Reach};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    hub::{Member, directory::HubView},
    model::{Offer, Space, SpaceOffer},
    protocol::{Body, Operation, SpaceMethod},
};

use crate::{
    log,
    scope::Caller,
    target_checks::{Facts, TargetCheck, Verdict},
};

impl Spaces {
    pub async fn offers_here(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        acting: &Operation,
    ) -> Result<Vec<SpaceOffer>> {
        let spaces = self.listed_spaces(daemon, caller, Question::Read).await?;
        Ok(self.judged_here(daemon, caller, acting, &spaces).await)
    }

    /// With the facts its check reads of them. A space for which the
    /// caller does not answer yes to the question the request asks of its
    /// target is one the request lacks.
    pub async fn judged_here(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        acting: &Operation,
        spaces: &[Space],
    ) -> Vec<SpaceOffer> {
        let check = daemon.operations().target_check(acting);
        let facts = match check {
            Some(check) => self.facts(daemon, caller, check, spaces).await,
            None => Facts::default(),
        };
        let need = daemon.operations().need(acting);
        let reach = (daemon.coordination())
            .reach(daemon.coordination_daemon(), caller, need)
            .await
            .unwrap_or_else(|error| {
                log!("a picker's spaces stay offered whatever the caller reaches: {error:#}");
                every_space(need, caller)
            });
        judged(check, spaces, &facts, &reach)
    }

    /// The daemon of each connected machine judges its own. A machine that
    /// is offline or cannot be asked judges none of its spaces.
    pub async fn offers_elsewhere(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        acting: &Operation,
        view: &HubView,
    ) -> HashMap<SpaceId, Offer> {
        let asked =
            (judging_machines(view)).map(|machine| self.judged_by(daemon, machine, acting, caller));
        let mut offers = HashMap::new();
        for answer in join_all(asked).await {
            match answer {
                Ok(judged) => offers.extend(judged.into_iter().map(|o| (o.space, o.offer))),
                Err(error) => log!("a machine's spaces stay unjudged for a picker: {error:#}"),
            }
        }
        offers
    }

    async fn judged_by(
        &self,
        daemon: &dyn Daemon,
        machine: &Member,
        acting: &Operation,
        caller: &Caller,
    ) -> Result<Vec<SpaceOffer>> {
        let acting = Box::new(serde_json::from_value(serde_json::to_value(acting)?)?);
        let judging = Operation::Space(SpaceMethod::JudgeSpaces { acting });
        match daemon.relay().ask_machine(machine, judging, caller).await? {
            Body::SpaceOffers(offers) => Ok(offers),
            other => bail!(
                "machine {} judged spaces with {}",
                machine.name,
                other.variant_name()
            ),
        }
    }
}

fn judging_machines(view: &HubView) -> impl Iterator<Item = &Member> {
    (view.directory.machines.iter()).filter(|machine| {
        machine.connected
            && machine.id != view.machine
            && (view.directory.spaces.iter()).any(|listed| listed.machine == machine.id)
    })
}

/// Every space for `need`, as for a caller whose reach could not be read.
fn every_space(need: Need, caller: &Caller) -> Reach {
    Reach {
        need,
        own: caller.space_id.clone(),
        root: None,
        granted: Vec::new(),
        within: None,
        read_worktrees: Vec::new(),
        confined: false,
    }
}

/// Whether the caller meets the need for `space`. Every space listed for a
/// caller that only reads is one it reads.
fn takes(reach: &Reach, space: &SpaceId) -> bool {
    matches!(reach.need, Need::Read(_)) || reach.takes(space)
}

pub fn judged(
    check: Option<TargetCheck>,
    spaces: &[Space],
    facts: &Facts,
    reach: &Reach,
) -> Vec<SpaceOffer> {
    (spaces.iter())
        .map(|space| SpaceOffer {
            space: space.id.clone(),
            offer: match takes(reach, &space.id) {
                true => offer(check, space, facts),
                false => Offer::Lacking,
            },
        })
        .collect()
}

/// A request that names no space takes any.
fn offer(check: Option<TargetCheck>, space: &Space, facts: &Facts) -> Offer {
    match check.map(|check| facts.judge(check, space)) {
        None | Some(Verdict::Accepted | Verdict::CheckEffects | Verdict::Wait(_)) => {
            Offer::Accepted
        }
        Some(Verdict::Refused(_, error)) => Offer::Refused {
            reason: format!("{error:#}"),
        },
        Some(Verdict::Lacking(_) | Verdict::Needs(_)) => Offer::Lacking,
    }
}

#[cfg(test)]
mod tests;
