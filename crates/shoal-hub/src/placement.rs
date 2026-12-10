//! Where a new space starts among the hub's machines.
use std::{
    collections::{BTreeMap, HashMap},
    sync::Mutex,
    time::Duration,
};

use anyhow::{Result, anyhow};
use shoal_ids::member_ids::MemberId;
use shoal_protocol::{
    hub::{
        Member, MemberKind,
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

/// How long a placement waits for the connected machines that have not
/// reported their capacity since their link opened.
const DESCRIBED_WITHIN: Duration = Duration::from_secs(2);

/// The capacity and the medians of runs each machine last reported, and
/// why it last said it could not report its capacity, each with the link it
/// came on, none for the hub's own machine, which has no link.
#[derive(Default)]
pub(crate) struct Capacities {
    reported: Mutex<Reported>,
    /// Counts the reports kept, for those who wait for one.
    kept: watch::Sender<u64>,
}

#[derive(Default)]
struct Reported {
    capacities: OnLinks<Capacity>,
    medians: OnLinks<Medians>,
    unreported: OnLinks<Unreported>,
}

impl Capacities {
    /// Keep `capacity` and `medians` as what the machine `member` reported
    /// with `report` on its link `link`: a whole report, which a machine
    /// sends as its link opens, replaces what the hub had, so one that has
    /// not measured since has none; a report of changes without them keeps
    /// them. A report with a capacity drops why the machine could not send
    /// one.
    pub fn keep(
        &self,
        (member, link): (&MemberId, Option<u64>),
        report: &Report,
        capacity: Option<Capacity>,
        medians: Option<Medians>,
    ) {
        let mut reported = self.reported.lock().unwrap();
        self.kept.send_modify(|kept| *kept += 1);
        let whole = matches!(report, Report::Whole(_));
        if capacity.is_some() {
            reported.unreported.remove(member);
        }
        replace(&mut reported.capacities, (member, link), capacity, whole);
        replace(&mut reported.medians, (member, link), medians, whole);
    }

    /// What the machine `member` reported last on its link `link`, none
    /// before it reported there. So a machine whose link opened again is
    /// undescribed until its first report on it.
    pub fn of(&self, member: &MemberId, link: Option<u64>) -> Option<Capacity> {
        let reported = self.reported.lock().unwrap();
        on_link(&reported.capacities, member, link).cloned()
    }

    /// What the machine `member` reported last, on whichever link, so a
    /// machine that went dark keeps what it last registered.
    pub fn last(&self, member: &MemberId) -> Option<Capacity> {
        let reported = self.reported.lock().unwrap();
        reported
            .capacities
            .get(member)
            .map(|(_, capacity)| capacity.clone())
    }

    /// Keep `unreported` as why the machine `member` could not report its
    /// capacity on its link `link`, until a report with one gets through.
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

    /// Why the machine `member` last said on its link `link` that it could
    /// not report its capacity, none once a report with one got through.
    pub fn unreported(&self, member: &MemberId, link: Option<u64>) -> Option<Unreported> {
        let reported = self.reported.lock().unwrap();
        on_link(&reported.unreported, member, link).cloned()
    }

    /// Whether the machine `member` said it was at risk in its last report,
    /// on whichever link.
    pub fn at_risk(&self, member: &MemberId) -> bool {
        let reported = self.reported.lock().unwrap();
        let capacity = reported
            .capacities
            .get(member)
            .map(|(_, capacity)| capacity);
        capacity.is_some_and(|capacity| capacity.at_risk)
    }

    /// Changes as each report is kept.
    pub fn watch(&self) -> watch::Receiver<u64> {
        self.kept.subscribe()
    }

    /// The speeds per repository of the machines `members` name, from the
    /// medians each reported on its link, compared among them alone.
    fn speeds<'a>(
        &self,
        members: impl Iterator<Item = (&'a MemberId, Option<u64>)>,
    ) -> HashMap<MemberId, BTreeMap<String, Speed>> {
        let reported = self.reported.lock().unwrap();
        let medians: Vec<(&MemberId, &Medians)> = (members)
            .filter_map(|(member, link)| Some((member, on_link(&reported.medians, member, link)?)))
            .collect();
        speeds::speeds(medians)
    }
}

/// What each machine reported, with the link it reported it on.
type OnLinks<T> = HashMap<MemberId, (Option<u64>, T)>;

/// What `member` reported in `kept` on its link `link`, none from another.
fn on_link<'a, T>(kept: &'a OnLinks<T>, member: &MemberId, link: Option<u64>) -> Option<&'a T> {
    let reported = kept.get(member).filter(|(on, _)| *on == link);
    reported.map(|(_, value)| value)
}

/// Keep `value` as what `member` reported in `kept` on its link; without
/// one, a `whole` report forgets what it had.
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
    /// Where a start of `request`, made on this machine, goes among the
    /// hub's machines, as the hub decides, to its pool only where it is
    /// `poolable`; none where no machine can take it. It fails while the
    /// hub cannot be asked.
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

    /// As the hub: where a start of `request` goes among the connected
    /// machines: to the pool where it is `poolable` and pools there, else
    /// where the configured policy places it.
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
        Ok(match pool::waits_unplaced(&snapshot) {
            true => Some(Placing::Pool(unplaced(&snapshot, &members))),
            false => (self.placed(&snapshot, &members).await).map(Placing::Machine),
        })
    }

    /// The modes a start of `request` whose caller picks its mode may run
    /// in on the connected machines that fit it, none but those it skips.
    pub async fn open_modes(&self, daemon: &dyn Daemon, request: Request) -> Result<Vec<Mode>> {
        if self.is_hub(daemon) {
            return self.open_modes_for(daemon, request).await;
        }
        match self.through_hub(Call::OpenModes { request }).await? {
            Reply::Modes(modes) => Ok(modes),
            reply => Err(anyhow!("the hub answered with an unexpected {reply:?}")),
        }
    }

    /// As the hub: [`Self::open_modes`].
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

    /// As the hub: where a start of `request` goes among the connected
    /// machines that are `eligible`, by the configured policy.
    pub(super) async fn place_among(
        &self,
        daemon: &dyn Daemon,
        request: Request,
        eligible: impl Fn(&Member) -> bool,
    ) -> Result<Option<Decision>> {
        let (snapshot, members) = (self.described_snapshot(daemon, request, eligible)).await?;
        Ok(self.placed(&snapshot, &members).await)
    }

    /// Where the configured policy places the start of `snapshot`, naming
    /// the machines among `members`, which the hub's log records; none
    /// without a machine to go to.
    async fn placed(&self, snapshot: &Snapshot, members: &[Member]) -> Option<Decision> {
        let (placement, decided) = self.rank(snapshot).await;
        log!(
            "hub: {}",
            logged(&snapshot.request, &placement, decided.0, members)
        );
        decision(placement, decided, &snapshot.request, members)
    }

    /// The snapshot of `request` among the connected machines that are
    /// `eligible`, with the hub's members, once each of those machines has
    /// reported its capacity, or [`DESCRIBED_WITHIN`] passed.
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
                    request.origin.as_deref(),
                ),
            };
            let undescribed = (snapshot.machines.iter()).any(|machine| machine.capacity.is_none());
            if !undescribed || !kept_by(&mut kept, deadline).await {
                return Ok((snapshot, members));
            }
        }
    }

    /// The placement of `snapshot` by the configured policy, with the
    /// policy that made it and why the placer an `external` one asks did
    /// not, where it did not.
    async fn rank(&self, snapshot: &Snapshot) -> (Placement, Decided) {
        match self.config.current().machine.hub.placement {
            Policy::Local => (Local.place(snapshot), (Policy::Local, None)),
            Policy::Balanced => (Balanced.place(snapshot), (Policy::Balanced, None)),
            Policy::External => self.place_externally(snapshot).await,
        }
    }

    /// The registered placer's placement of `snapshot`, else the
    /// `balanced` one.
    async fn place_externally(&self, snapshot: &Snapshot) -> (Placement, Decided) {
        let placed = self.placers.ask(snapshot, placer::WAIT).await;
        match placed.and_then(|placement| among(placement, snapshot)) {
            Ok(placement) => (placement, (Policy::External, None)),
            Err(unanswered) => balanced_instead(snapshot, unanswered),
        }
    }

    /// Register the caller as the placer an `external` policy asks, in
    /// place of the one before, for as long as it keeps the registration;
    /// refused off the hub's machine, which asks it.
    pub fn serve_placement(&self, daemon: &dyn Daemon) -> Result<Registration> {
        if !self.is_hub(daemon) {
            let message = "the placer registers on the hub's machine, which asks it";
            return Err(Refusal::new(Reason::NotReady, message).into());
        }
        Ok(self.placers.register())
    }

    /// Take `placement` as the placer's answer to the snapshot `number`;
    /// refused once the hub no longer waits for it.
    pub fn answer_placement(&self, number: u64, placement: Placement) -> Result<()> {
        if !self.placers.answer(number, placement) {
            let message = format!("the hub no longer waits for an answer to placement {number}");
            return Err(Refusal::new(Reason::NotFound, message).into());
        }
        Ok(())
    }

    /// Give each connected machine among `members` the capacity it last
    /// reported, why it could not report one, its speeds against the other
    /// connected machines, and the repositories it alone serves by those
    /// reports. Read their availability first.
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
    /// Every joined machine among `members`, connected or not, as placement
    /// reads it for a start in the repository of `origin`, by what each
    /// last reported on whichever link.
    pub(crate) fn last_reported(&self, members: &[Member], origin: Option<&str>) -> Vec<Machine> {
        let joined = (members.iter()).map(|member| Member {
            connected: true,
            capacity: self.capacities.last(&member.id),
            ..member.clone()
        });
        placed_machines(joined.collect::<Vec<_>>().iter(), origin)
    }
}

/// Whether a report is kept by `deadline`, as `kept` watches them.
async fn kept_by(kept: &mut watch::Receiver<u64>, deadline: Instant) -> bool {
    let changed = tokio::time::timeout_at(deadline, kept.changed()).await;
    matches!(changed, Ok(Ok(())))
}

/// Give each machine among `members` with a capacity the repositories it
/// alone serves beside the other `always_on` machines with one.
fn with_exclusive(members: &mut [Member]) {
    let always_on: Vec<(MemberId, Capacity)> = (members.iter())
        .filter(|member| always_on(member))
        .filter_map(|member| Some((member.id.clone(), member.capacity.clone()?)))
        .collect();
    for member in members.iter_mut() {
        let others = (always_on.iter())
            .filter(|(id, _)| *id != member.id)
            .map(|(_, capacity)| capacity);
        member.exclusive =
            (member.capacity.as_ref()).map(|capacity| Exclusive::among(capacity, others));
    }
}

/// Whether `member` is a machine classified `always_on`.
fn always_on(member: &Member) -> bool {
    (member.availability)
        .is_some_and(|classified| classified.availability == Availability::AlwaysOn)
}

/// The policy that made a placement, and why the placer an `external` one
/// asks did not, where it did not.
type Decided = (Policy, Option<Unanswered>);

/// The `balanced` placement of `snapshot`, which the hub's log records, in
/// place of the external placer's, which left it `unanswered`.
fn balanced_instead(snapshot: &Snapshot, unanswered: Unanswered) -> (Placement, Decided) {
    log!("hub: placed a start by balanced, since the external placer did not: {unanswered}");
    (
        Balanced.place(snapshot),
        (Policy::Balanced, Some(unanswered)),
    )
}

/// `placement`, where it chooses a machine of `snapshot` the start can go
/// to, which has its repository and agent tool, since placement never
/// clones a repository; else the placer that made it failed.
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

/// The connected machines among `members`, as placement reads them for a
/// start in the repository of `origin`.
pub(crate) fn placed_machines<'a>(
    members: impl Iterator<Item = &'a Member>,
    origin: Option<&str>,
) -> Vec<Machine> {
    members
        .filter(|member| member.kind == MemberKind::Machine && member.connected)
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

/// The name of the machine `id` among `members`, its ID where they lack it.
fn machine_name(members: &[Member], id: &MemberId) -> String {
    let member = members.iter().find(|member| &member.id == id);
    member.map_or_else(|| id.to_string(), |member| member.name.clone())
}

/// What the hub's log records of `placement` of a start of `request`, which
/// `policy` made: where it sends the start and why, and why it skips each
/// machine it skips, naming the machines among `members`.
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

/// What the hub's log records of a start of `request` that waits in its
/// pool, skipping `skipped` among `members`.
fn logged_pooled(request: &Request, skipped: &[PlacementSkipped], members: &[Member]) -> String {
    let start = described(request);
    let skipped = logged_skips(skipped, request, members);
    format!("{start} waits in the pool; skipped: {skipped}")
}

/// How the hub's log names the work of `request`.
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
        request.origin.as_deref().unwrap_or("no repository")
    )
}

/// Each of `skipped` with why a start of `request` skipped it, naming the
/// machines among `members`; `none` without one.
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

/// The start of `snapshot`, which waits in the hub's pool, with each
/// connected machine it cannot go to, naming the machines among `members`,
/// which the hub's log records.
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

/// Each of `skipped`, named as among `members`.
fn named_skips(skipped: &[PlacementSkipped], members: &[Member]) -> Vec<Skipped> {
    (skipped.iter())
        .map(|skipped| Skipped {
            name: machine_name(members, &skipped.machine),
            why: skipped.why,
        })
        .collect()
}

/// The agent a start of `request` names, none for one that takes each
/// machine's default, and for work that launches none.
fn started_agent(request: &Request) -> Option<String> {
    (request.agent.as_ref()).and_then(|start| start.agent.clone())
}

/// Why the log says a start of `request` skipped a machine: what `skipped`
/// records, and for `no_agent` the agent tool the start names, which that
/// machine lacks.
fn why(skipped: &PlacementSkipped, request: &Request) -> String {
    let named = (request.agent.as_ref()).and_then(|start| start.agent.as_deref());
    match (skipped.why, named) {
        (SkippedBy::NoAgent, Some(agent)) => format!("{}: {}", skipped.why, missing_agent(agent)),
        (why, _) => why.to_string(),
    }
}

/// The decision `placement` of a start of `request` makes, which the policy
/// `decided` made, after the placer it names left it `unanswered`, naming
/// the machines by their names among `members`; none without a machine to
/// go to.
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
