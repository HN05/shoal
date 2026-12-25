use std::{
    collections::{BTreeMap, HashMap},
    sync::Mutex,
    time::Duration,
};

use anyhow::{Result, anyhow};
use shoal_ids::member_ids::MemberId;
use shoal_protocol::{
    hub::{
        Member,
        availability::Availability,
        directory::Report,
        link::{Call, Reply},
        placement::{Decision, Placing, Skipped, Unanswered, Unplaced, Unreported, missing_agent},
    },
    placement::{
        Placement, Policy, Skipped as PlacementSkipped, SkippedBy,
        snapshot::{Capacity, Exclusive, Machine, Mode, Request, Snapshot},
        speeds::{Medians, Speed},
    },
    repository::OriginKey,
};
use shoal_schedule::placement::{Balanced, Local, Placer, fitting::Fits, open_modes, pool, speeds};
use tokio::{sync::watch, time::Instant};

use crate::{
    Hub,
    daemon::Daemon,
    log,
    refusal::{Reason, Refusal},
};

mod jobs;
pub(crate) use jobs::job_request;
mod placer;

pub(crate) use placer::Placers;
pub use placer::Registration;

const DESCRIBED_WITHIN: Duration = Duration::from_secs(2);

#[derive(Default)]
pub(crate) struct Capacities {
    reported: Mutex<Reported>,
    kept: watch::Sender<u64>,
}

#[derive(Default)]
struct Reported {
    capacities: OnLinks<Capacity>,
    medians: OnLinks<Medians>,
    unreported: OnLinks<Unreported>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kept {
    FirstDescription,
    Update,
}

impl Capacities {
    pub fn keep(
        &self,
        (member, link): (&MemberId, Option<u64>),
        report: &Report,
        capacity: Option<Capacity>,
        medians: Option<Medians>,
    ) -> Kept {
        let mut reported = self.reported.lock().unwrap();
        self.kept.send_modify(|kept| *kept += 1);
        let whole = matches!(report, Report::Whole(_));
        let undescribed = on_link(&reported.capacities, member, link).is_none();
        let kept = match capacity.is_some() && undescribed {
            true => Kept::FirstDescription,
            false => Kept::Update,
        };
        if capacity.is_some() {
            reported.unreported.remove(member);
        }
        replace(&mut reported.capacities, (member, link), capacity, whole);
        replace(&mut reported.medians, (member, link), medians, whole);
        kept
    }

    /// A machine whose link opened again is
    /// undescribed until its first report on it.
    pub fn of(&self, member: &MemberId, link: Option<u64>) -> Option<Capacity> {
        let reported = self.reported.lock().unwrap();
        on_link(&reported.capacities, member, link).cloned()
    }

    /// Reads any link, so a machine that went dark keeps what it last registered.
    pub fn last(&self, member: &MemberId) -> Option<Capacity> {
        let reported = self.reported.lock().unwrap();
        reported
            .capacities
            .get(member)
            .map(|(_, capacity)| capacity.clone())
    }

    pub fn keep_unreported(
        &self,
        (member, link): (&MemberId, Option<u64>),
        unreported: Unreported,
    ) {
        let mut reported = self.reported.lock().unwrap();
        reported
            .unreported
            .insert(member.clone(), (link, unreported));
    }

    pub fn unreported(&self, member: &MemberId, link: Option<u64>) -> Option<Unreported> {
        let reported = self.reported.lock().unwrap();
        on_link(&reported.unreported, member, link).cloned()
    }

    pub fn at_risk(&self, member: &MemberId) -> bool {
        let reported = self.reported.lock().unwrap();
        let capacity = reported
            .capacities
            .get(member)
            .map(|(_, capacity)| capacity);
        capacity.is_some_and(|capacity| capacity.at_risk)
    }

    pub fn watch(&self) -> watch::Receiver<u64> {
        self.kept.subscribe()
    }

    fn speeds<'a>(
        &self,
        members: impl Iterator<Item = (&'a MemberId, Option<u64>)>,
    ) -> HashMap<MemberId, BTreeMap<OriginKey, Speed>> {
        let reported = self.reported.lock().unwrap();
        let medians: Vec<(&MemberId, &Medians)> = (members)
            .filter_map(|(member, link)| Some((member, on_link(&reported.medians, member, link)?)))
            .collect();
        speeds::speeds(medians)
    }
}

type OnLinks<T> = HashMap<MemberId, (Option<u64>, T)>;

fn on_link<'a, T>(kept: &'a OnLinks<T>, member: &MemberId, link: Option<u64>) -> Option<&'a T> {
    let reported = kept.get(member).filter(|(on, _)| *on == link);
    reported.map(|(_, value)| value)
}

fn replace<T>(
    kept: &mut OnLinks<T>,
    (member, link): (&MemberId, Option<u64>),
    value: Option<T>,
    whole: bool,
) {
    match (value, whole) {
        (Some(value), _) => {
            kept.insert(member.clone(), (link, value));
        }
        (None, true) => {
            kept.remove(member);
        }
        (None, false) => {}
    }
}

impl Hub {
    /// The pool offers an undescribed machine nothing, so its first
    /// capacity on a link changes the offers.
    pub(crate) fn keep_capacity(
        &self,
        on: (&MemberId, Option<u64>),
        report: &Report,
        capacity: Option<Capacity>,
        medians: Option<Medians>,
    ) {
        if self.capacities.keep(on, report, capacity, medians) == Kept::FirstDescription {
            self.pool_changed();
        }
    }

    pub async fn place(
        &self,
        daemon: &dyn Daemon,
        request: Request,
        poolable: bool,
    ) -> Result<Option<Placing>> {
        if self.is_hub(daemon) {
            return self.place_for(daemon, request, poolable).await;
        }
        match self.through_hub(Call::Place { request, poolable }).await? {
            Reply::Placed(placing) => Ok(placing),
            reply => Err(anyhow!("the hub answered with an unexpected {reply:?}")),
        }
    }

    pub(super) async fn place_for(
        &self,
        daemon: &dyn Daemon,
        request: Request,
        poolable: bool,
    ) -> Result<Option<Placing>> {
        let skipped = request.skipped.clone();
        let eligible = |member: &Member| !skipped.contains(&member.id);
        let policy = self.config.current().machine.hub.placement;
        if !poolable || policy == Policy::Local {
            let placed = self.place_among(daemon, request, eligible).await?;
            return Ok(placed.map(Placing::Machine));
        }
        let (snapshot, members) = (self.described_snapshot(daemon, request, eligible)).await?;
        Ok(match pool::pools(&snapshot) {
            true => Some(Placing::Pool(unplaced(&snapshot, &members))),
            false => (self.placed(&snapshot, &members).await).map(Placing::Machine),
        })
    }

    pub async fn open_modes(&self, daemon: &dyn Daemon, request: Request) -> Result<Vec<Mode>> {
        if self.is_hub(daemon) {
            return self.open_modes_for(daemon, request).await;
        }
        match self.through_hub(Call::OpenModes { request }).await? {
            Reply::Modes(modes) => Ok(modes),
            reply => Err(anyhow!("the hub answered with an unexpected {reply:?}")),
        }
    }

    pub(super) async fn open_modes_for(
        &self,
        daemon: &dyn Daemon,
        request: Request,
    ) -> Result<Vec<Mode>> {
        let skipped = request.skipped.clone();
        let eligible = |member: &Member| !skipped.contains(&member.id);
        let (snapshot, _) = self.described_snapshot(daemon, request, eligible).await?;
        let policy = self.config.current().machine.hub.placement;
        Ok(open_modes(&snapshot, policy))
    }

    pub(super) async fn place_among(
        &self,
        daemon: &dyn Daemon,
        request: Request,
        eligible: impl Fn(&Member) -> bool,
    ) -> Result<Option<Decision>> {
        let (snapshot, members) = (self.described_snapshot(daemon, request, eligible)).await?;
        Ok(self.placed(&snapshot, &members).await)
    }

    async fn placed(&self, snapshot: &Snapshot, members: &[Member]) -> Option<Decision> {
        let (placement, decided) = self.rank(snapshot).await;
        log!(
            "hub: {}",
            logged(&snapshot.request, &placement, decided.0, members)
        );
        decision(placement, decided, &snapshot.request, members)
    }

    async fn described_snapshot(
        &self,
        daemon: &dyn Daemon,
        request: Request,
        eligible: impl Fn(&Member) -> bool,
    ) -> Result<(Snapshot, Vec<Member>)> {
        let mut kept = self.capacities.watch();
        let deadline = Instant::now() + DESCRIBED_WITHIN;
        loop {
            kept.borrow_and_update();
            let members = self.local_hub_overview(daemon).await?.members;
            let snapshot = Snapshot {
                request: request.clone(),
                machines: placed_machines(
                    members.iter().filter(|member| eligible(member)),
                    request.origin.as_ref(),
                ),
            };
            let undescribed = (snapshot.machines.iter()).any(|machine| machine.capacity.is_none());
            if !undescribed || !kept_by(&mut kept, deadline).await {
                return Ok((snapshot, members));
            }
        }
    }

    async fn rank(&self, snapshot: &Snapshot) -> (Placement, Decided) {
        match self.config.current().machine.hub.placement {
            Policy::Local => (Local.place(snapshot), (Policy::Local, None)),
            Policy::Balanced => (Balanced.place(snapshot), (Policy::Balanced, None)),
            Policy::External => self.place_externally(snapshot).await,
        }
    }

    async fn place_externally(&self, snapshot: &Snapshot) -> (Placement, Decided) {
        let placed = self.placers.ask(snapshot, placer::WAIT).await;
        match placed.and_then(|placement| among(placement, snapshot)) {
            Ok(placement) => (placement, (Policy::External, None)),
            Err(unanswered) => balanced_instead(snapshot, unanswered),
        }
    }

    pub fn serve_placement(&self, daemon: &dyn Daemon) -> Result<Registration> {
        if !self.is_hub(daemon) {
            let message = "the placer registers on the hub's machine, which asks it";
            return Err(Refusal::new(Reason::NotReady, message).into());
        }
        Ok(self.placers.register())
    }

    pub fn answer_placement(&self, number: u64, placement: Placement) -> Result<()> {
        if !self.placers.answer(number, placement) {
            let message = format!("the hub no longer waits for an answer to placement {number}");
            return Err(Refusal::new(Reason::NotFound, message).into());
        }
        Ok(())
    }

    pub(super) fn with_capacity(&self, members: &mut [Member]) {
        let connected = (members.iter()).filter(|member| member.connected);
        let links = connected.map(|member| (&member.id, self.links.token(&member.id)));
        let mut speeds = self.capacities.speeds(links);
        for member in members.iter_mut().filter(|member| member.connected) {
            let link = self.links.token(&member.id);
            member.capacity = self.capacities.of(&member.id, link);
            member.unreported = self.capacities.unreported(&member.id, link);
            member.speeds = speeds.remove(&member.id).unwrap_or_default();
        }
        with_exclusive(members);
    }
}

impl Hub {
    pub(crate) fn last_reported(
        &self,
        members: &[Member],
        origin: Option<&OriginKey>,
    ) -> Vec<Machine> {
        let joined = (members.iter()).map(|member| Member {
            connected: true,
            capacity: self.capacities.last(&member.id),
            ..member.clone()
        });
        placed_machines(joined.collect::<Vec<_>>().iter(), origin)
    }
}

async fn kept_by(kept: &mut watch::Receiver<u64>, deadline: Instant) -> bool {
    let changed = tokio::time::timeout_at(deadline, kept.changed()).await;
    matches!(changed, Ok(Ok(())))
}

fn with_exclusive(members: &mut [Member]) {
    let lasting: Vec<(MemberId, Capacity)> = (members.iter())
        .filter_map(|member| Some((member.id.clone(), member.capacity.clone()?)))
        .filter(|(_, capacity)| !capacity.at_risk)
        .collect();
    for member in members.iter_mut() {
        let others = (lasting.iter())
            .filter(|(id, _)| *id != member.id)
            .map(|(_, capacity)| capacity);
        member.exclusive =
            (member.capacity.as_ref()).map(|capacity| Exclusive::among(capacity, others));
    }
}

fn always_on(member: &Member) -> bool {
    (member.availability)
        .is_some_and(|classified| classified.availability == Availability::AlwaysOn)
}

type Decided = (Policy, Option<Unanswered>);

fn balanced_instead(snapshot: &Snapshot, unanswered: Unanswered) -> (Placement, Decided) {
    log!("hub: placed a start by balanced, since the external placer did not: {unanswered}");
    (
        Balanced.place(snapshot),
        (Policy::Balanced, Some(unanswered)),
    )
}

/// The chosen machine must have the repository, since placement never
/// clones one.
fn among(placement: Placement, snapshot: &Snapshot) -> Result<Placement, Unanswered> {
    let chosen = placement.chosen().map(|placed| &placed.machine);
    let fits = (snapshot.machines.iter())
        .find(|machine| Some(&machine.id) == chosen)
        .is_some_and(|machine| snapshot.request.unfit(machine).is_none());
    match fits {
        true => Ok(placement),
        false => Err(Unanswered::Failed),
    }
}

pub(crate) fn placed_machines<'a>(
    members: impl Iterator<Item = &'a Member>,
    origin: Option<&OriginKey>,
) -> Vec<Machine> {
    members
        .filter(|member| member.connected)
        .map(|member| Machine {
            id: member.id.clone(),
            name: member.name.clone(),
            always_on: always_on(member),
            capacity: member.capacity.clone(),
            speed: origin.and_then(|origin| member.speeds.get(origin).copied()),
            exclusive: member.exclusive.clone().unwrap_or_default(),
        })
        .collect()
}

fn machine_name(members: &[Member], id: &MemberId) -> String {
    let member = members.iter().find(|member| &member.id == id);
    member.map_or_else(|| id.to_string(), |member| member.name.clone())
}

fn logged(request: &Request, placement: &Placement, policy: Policy, members: &[Member]) -> String {
    let name = |id: &MemberId| machine_name(members, id);
    let start = described(request);
    let chosen = match placement.chosen() {
        Some(placed) => format!(
            "goes to machine {} ({:?})",
            name(&placed.machine),
            placed.reason
        ),
        None => "goes to no machine".to_owned(),
    };
    let skipped = logged_skips(&placement.skipped, request, members);
    format!("{start} {chosen} by {policy}; skipped: {skipped}")
}

fn logged_pooled(request: &Request, skipped: &[PlacementSkipped], members: &[Member]) -> String {
    let start = described(request);
    let skipped = logged_skips(skipped, request, members);
    format!("{start} waits in the pool; skipped: {skipped}")
}

fn described(request: &Request) -> String {
    let work = match &request.agent {
        Some(start) => match &start.agent {
            Some(agent) => format!("a start of agent {agent}"),
            None => "a start of the default agent".to_owned(),
        },
        None => "a CI job".to_owned(),
    };
    format!(
        "{work} in {}",
        request
            .origin
            .as_ref()
            .map_or("no repository", OriginKey::as_str)
    )
}

fn logged_skips(skipped: &[PlacementSkipped], request: &Request, members: &[Member]) -> String {
    let skipped: Vec<String> = (skipped.iter())
        .map(|skipped| {
            let name = machine_name(members, &skipped.machine);
            format!("{name} ({})", why(skipped, request))
        })
        .collect();
    match skipped.is_empty() {
        true => "none".to_owned(),
        false => skipped.join(", "),
    }
}

fn unplaced(snapshot: &Snapshot, members: &[Member]) -> Unplaced {
    let request = &snapshot.request;
    let skipped: Vec<PlacementSkipped> = (snapshot.machines.iter())
        .filter_map(|machine| {
            let why = request.unfit(machine)?;
            Some(PlacementSkipped {
                machine: machine.id.clone(),
                why,
            })
        })
        .collect();
    log!("hub: {}", logged_pooled(request, &skipped, members));
    Unplaced {
        skipped: named_skips(&skipped, members),
        agent: started_agent(request),
    }
}

fn named_skips(skipped: &[PlacementSkipped], members: &[Member]) -> Vec<Skipped> {
    (skipped.iter())
        .map(|skipped| Skipped {
            name: machine_name(members, &skipped.machine),
            why: skipped.why,
        })
        .collect()
}

fn started_agent(request: &Request) -> Option<String> {
    (request.agent.as_ref()).and_then(|start| start.agent.clone())
}

fn why(skipped: &PlacementSkipped, request: &Request) -> String {
    let named = (request.agent.as_ref()).and_then(|start| start.agent.as_deref());
    match (skipped.why, named) {
        (SkippedBy::NoAgent, Some(agent)) => format!("{}: {}", skipped.why, missing_agent(agent)),
        (why, _) => why.to_string(),
    }
}

fn decision(
    placement: Placement,
    (decided, unanswered): Decided,
    request: &Request,
    members: &[Member],
) -> Option<Decision> {
    let name = |id: &MemberId| machine_name(members, id);
    let chosen = placement.chosen()?;
    Some(Decision {
        machine: chosen.machine.clone(),
        name: name(&chosen.machine),
        reason: chosen.reason,
        policy: decided,
        unanswered,
        skipped: named_skips(&placement.skipped, members),
        agent: started_agent(request),
    })
}

#[cfg(test)]
mod tests;
