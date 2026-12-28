use shoal_store::State;
use std::{collections::HashMap, convert::Infallible, sync::Arc, time::Duration};

use anyhow::{Context as _, Result, anyhow};
use shoal_ids::member_ids::MemberId;
use shoal_protocol::hub::{
    availability::{
        Availability, AvailabilityReason, AvailabilitySetting, Classified, Description,
    },
    link::{Call, Reply},
};

use super::{
    members,
    presence::{self, History, KEPT, SHORT_GAP},
    session::Calls,
};
use crate::{Hub, battery, daemon::Daemon, log, time::UnixTime};

const NEW_FOR: Duration = Duration::from_secs(24 * 60 * 60);

const ALWAYS_ON_PERCENT: u64 = 95;

const MARK_EVERY: Duration = Duration::from_secs(60);

const RETRY: Duration = Duration::from_secs(30);

pub(super) fn classify(
    battery: Option<bool>,
    setting: AvailabilitySetting,
    history: &History,
    now: UnixTime,
) -> Classified {
    if let Some(availability) = setting.set() {
        return Classified {
            availability,
            reason: AvailabilityReason::Set,
        };
    }
    match history.since {
        Some(since) if now.duration_since(since) >= NEW_FOR => {
            by_history(&history.spans, since.max(now - KEPT), now)
        }
        _ => new_machine(battery),
    }
}

fn new_machine(battery: Option<bool>) -> Classified {
    let availability = match battery {
        Some(false) => Availability::AlwaysOn,
        Some(true) | None => Availability::Intermittent,
    };
    Classified {
        availability,
        reason: AvailabilityReason::New { battery },
    }
}

fn by_history(spans: &[presence::Span], window: UnixTime, now: UnixTime) -> Classified {
    let there = there_for(spans, window, now).as_secs();
    let length = now.duration_since(window).as_secs().max(1);
    let availability = match there * 100 >= length * ALWAYS_ON_PERCENT {
        true => Availability::AlwaysOn,
        false => Availability::Intermittent,
    };
    let percent = (there * 100 / length).min(100) as u8;
    Classified {
        availability,
        reason: AvailabilityReason::Connected { percent },
    }
}

fn there_for(spans: &[presence::Span], window: UnixTime, now: UnixTime) -> Duration {
    let last = spans.len().checked_sub(1);
    (spans.iter().enumerate())
        .map(|(index, span)| {
            let ongoing = Some(index) == last && now.duration_since(span.end) < SHORT_GAP;
            let end = match ongoing {
                true => now,
                false => span.end.min(now),
            };
            end.duration_since(span.start.max(window))
        })
        .sum()
}

pub(crate) fn of_member(state: &State, member: &MemberId, now: UnixTime) -> Result<Classified> {
    let (battery, setting) = (members::description(state, member))
        .with_context(|| format!("the hub has no member {member}"))?;
    let history = presence::history(state, member, now);
    Ok(classify(battery, setting, &history, now))
}

pub(super) fn of_machines(
    state: &State,
    machines: impl IntoIterator<Item = MemberId>,
    now: UnixTime,
) -> Result<HashMap<MemberId, Classified>> {
    (machines.into_iter())
        .map(|member| Ok((member.clone(), of_member(state, &member, now)?)))
        .collect()
}

impl Hub {
    pub(super) async fn keep_marking_presence(&self, daemon: &dyn Daemon) {
        let mut every = tokio::time::interval(MARK_EVERY);
        every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut reloaded = self.config.watch();
        loop {
            tokio::select! {
                _ = every.tick() => {}
                changed = reloaded.changed() => {
                    if changed.is_err() {
                        return;
                    }
                }
            }
            if !self.is_hub(daemon) {
                continue;
            }
            let marked = async {
                if let Err(error) = self.mark_presence().await {
                    log!("hub: could not record which machines are there: {error:#}");
                }
                if let Err(error) = self.mark_pushers_current().await {
                    log!(
                        "hub: could not record until when the replica held each machine: {error:#}"
                    );
                }
                self.tell_changed_availability().await;
            };
            self.slow_record.pass("hub presence", marked).await;
        }
    }

    pub(super) async fn mark_presence(&self) -> Result<()> {
        let own = self.own_member().await?;
        let description = self.own_description().await?;
        let connected = self.links.connected();
        self.store
            .write(move |tx| {
                let now = UnixTime::now();
                members::describe(tx, &own, description)?;
                for member in std::iter::once(&own).chain(&connected) {
                    presence::mark(tx, member, now)?;
                }
                presence::prune(tx, now)
            })
            .await
    }

    pub(super) async fn describe_member(
        &self,
        member: &MemberId,
        description: Description,
    ) -> Result<Classified> {
        let id = member.clone();
        let classified = self
            .store
            .write(move |tx| {
                members::describe(tx, &id, description)?;
                of_member(&tx.state(), &id, UnixTime::now())
            })
            .await?;
        self.links.told(member, classified);
        Ok(classified)
    }

    async fn tell_changed_availability(&self) {
        let described = self.links.described();
        if described.is_empty() {
            return;
        }
        let machines: Vec<MemberId> = described.keys().cloned().collect();
        let now = of_machines(&self.store.state(), machines, UnixTime::now());
        let now = match now {
            Ok(now) => now,
            Err(error) => {
                log!("hub: could not work out the machines' availability: {error:#}");
                return;
            }
        };
        for (member, (calls, told)) in described {
            let Some(&classified) = now.get(&member).filter(|now| **now != told) else {
                continue;
            };
            match tell(&calls, classified).await {
                Ok(()) => self.links.told(&member, classified),
                Err(error) => log!("hub: could not tell a machine its availability: {error:#}"),
            }
        }
    }

    pub(super) async fn own_availability(&self) -> Result<Classified> {
        let own = self.own_member().await?;
        of_member(&self.store.state(), &own, UnixTime::now())
    }

    pub(super) async fn with_availability(
        &self,
        members: &mut [shoal_protocol::hub::Member],
    ) -> Result<()> {
        let machines: Vec<MemberId> = (members.iter()).map(|member| member.id.clone()).collect();
        let mut classified = of_machines(&self.store.state(), machines, UnixTime::now())?;
        for member in members {
            member.availability = classified.remove(&member.id);
        }
        Ok(())
    }
}

impl Hub {
    pub(super) async fn keep_describing(&self, calls: &Calls) -> Infallible {
        let mut reloaded = self.config.watch();
        loop {
            let described = async {
                let description = self.own_description().await?;
                self.describe(calls, description.clone()).await?;
                anyhow::Ok(description)
            };
            let description = match self.slow_record.pass("hub description", described).await {
                Ok(description) => description,
                Err(error) => {
                    log!("hub: could not describe this machine to the hub: {error:#}");
                    tokio::time::sleep(RETRY).await;
                    continue;
                }
            };
            while self.own_description().await.ok().as_ref() == Some(&description) {
                if reloaded.changed().await.is_err() {
                    std::future::pending::<()>().await;
                }
            }
        }
    }

    pub(super) async fn own_description(&self) -> Result<Description> {
        let machine = &self.config.current().machine;
        Ok(Description {
            battery: battery::present(&self.host),
            availability: machine.availability,
            takeover_after_minutes: machine.takeover_after_minutes,
        })
    }

    async fn describe(&self, calls: &Calls, description: Description) -> Result<()> {
        match calls.call(Call::Describe { description }).await? {
            Reply::Availability(availability) => {
                self.member.told(availability);
                Ok(())
            }
            reply => Err(anyhow!("the hub answered with an unexpected {reply:?}")),
        }
    }
}

async fn tell(calls: &Arc<Calls>, availability: Classified) -> Result<()> {
    match calls.call(Call::Availability { availability }).await? {
        Reply::Delivered => Ok(()),
        reply => Err(anyhow!("the machine answered with an unexpected {reply:?}")),
    }
}

#[cfg(test)]
mod tests;
