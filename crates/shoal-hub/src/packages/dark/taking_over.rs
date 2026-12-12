//! Taking a dark machine's spaces with work over once it has stayed away.
use shoal_selectors::Selector;
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::Duration,
};

use anyhow::Result;
use shoal_daemon_base::{alerts::About, log::elapsed};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::{
    alerts::AlertKind,
    hub::{
        dark::TakeoverAfter,
        directory::{Directory, Listed},
        packages::{Departure, PackageStart},
        placement::Placing,
    },
};

use super::super::{Continuation, drops};
use super::silence::{Listening, Moment};
use crate::{
    Hub, daemon::Daemon, kept_messages, log, members, packages::handovers::decide::Event, queue,
    time::UnixTime,
};
use shoal_store::{State, Write};

/// How much older than the notice a space's oldest change its package
/// lacks may be for the hub to take the space over from that package.
const LAG_LIMIT: Duration = Duration::from_secs(15 * 60);

/// Why the spaces this takes over leave their machine.
const WENT_DARK: Departure = Departure::WentDark;

/// How often the hub looks for spaces to take over, besides when it holds
/// a new update.
const LOOK_EVERY: Duration = Duration::from_secs(60);

/// A space that goes to another machine, placed by its start.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Takeover {
    pub start: PackageStart,
    pub space: SpaceId,
}

/// A dark machine: since when, how long the hub waits for it to come
/// back, since when the packages of its spaces lack changes, none for an
/// unknown lag, of those that lack any, the spaces that had something to
/// do before its shutdown's stop, and those whose takeover the hub tried.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct DarkMachine {
    pub member: MemberId,
    pub dark_at: UnixTime,
    pub wait: Duration,
    pub lags: HashMap<SpaceId, Option<UnixTime>>,
    pub busy: HashSet<SpaceId>,
    pub tried: HashSet<SpaceId>,
}

/// The dark machines the store records, each with the wait it last
/// reported, else the default one.
pub(super) fn dark_machines(state: &State) -> Vec<DarkMachine> {
    let dark = super::dark(members::record::all(state));
    (dark.into_iter())
        .map(|dark| dark_machine(state, dark))
        .collect()
}

/// The machine `dark`, with what the store records of its spaces.
fn dark_machine(state: &State, dark: super::Dark) -> DarkMachine {
    let wait = (dark.takeover_after_minutes)
        .map_or_else(TakeoverAfter::default, TakeoverAfter::from_minutes);
    DarkMachine {
        lags: super::lags_of(state, &dark.member),
        busy: super::busy_of(state, &dark.member),
        tried: super::tried_of(state, &dark.member),
        member: dark.member,
        dark_at: dark.dark_at,
        wait: wait.duration(),
    }
}

/// Those of `dark` that have stayed away their wait by `now`, their links
/// still down, as `connected` lists those up.
pub(super) fn due(
    dark: Vec<DarkMachine>,
    connected: &HashSet<MemberId>,
    now: UnixTime,
) -> Vec<DarkMachine> {
    (dark.into_iter())
        .filter(|machine| !connected.contains(&machine.member))
        .filter(|machine| now.duration_since(machine.dark_at) >= machine.wait)
        .collect()
}

/// The spaces of the machines dark their wait by `now`, their links down
/// as `connected` says, that go to other machines, each with its machine
/// and the label the user knows it by, recorded as tried. One
/// transaction reads what decides them, the directory's spaces included,
/// and records the tries, so a machine that came back or a report that
/// arrived meanwhile counts.
fn try_takeovers(
    tx: &Write<'_>,
    connected: &HashSet<MemberId>,
    now: UnixTime,
) -> Result<Vec<(DarkMachine, Takeover, String)>> {
    let directory = Directory {
        spaces: crate::directory::listed_spaces(&tx.state()),
        ..Directory::default()
    };
    let mut taking = Vec::new();
    for machine in due(dark_machines(&tx.state()), connected, now) {
        let kept = kept_starts(&tx.state(), &machine.member)?;
        let held = drops::held(&tx.state(), &machine.member, machine.dark_at)?.spaces;
        let takeovers = movable(&directory, &machine, &kept, &held);
        let ids: Vec<SpaceId> = (takeovers.iter())
            .map(|takeover| takeover.space.clone())
            .collect();
        super::record_tried(tx, &machine.member, &ids);
        for takeover in takeovers {
            let label = label(&directory, &takeover.space);
            taking.push((machine.clone(), takeover, label));
        }
    }
    Ok(taking)
}

impl Hub {
    /// Take dark machines' spaces over as they become due, every
    /// [`LOOK_EVERY`], whenever the hub holds a new update and whenever a
    /// machine reports its capacity, which may make room for a space no
    /// machine could take, while this daemon is the hub, until it stops.
    pub(crate) async fn keep_taking_over_dark_machines(self: &Arc<Self>, daemon: &Arc<dyn Daemon>) {
        let mut every = tokio::time::interval(LOOK_EVERY);
        every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut reported = self.capacities.watch();
        let mut listening = None;
        loop {
            tokio::select! {
                _ = every.tick() => {}
                () = self.dark.look.notified() => {}
                changed = reported.changed() => {
                    if changed.is_err() {
                        return;
                    }
                }
            }
            if !self.is_hub(&**daemon) {
                listening = None;
                continue;
            }
            let looked = Listening::looks(listening, UnixTime::now());
            listening = Some(looked);
            let taken = self.take_over_dark_machines(daemon, looked.moment());
            if let Err(error) = self.slow_record.pass("hub dark machines", taken).await {
                log!("hub: could not look for dark machines' spaces: {error:#}");
            }
        }
    }

    /// Start taking over, in the background, each space of a machine that
    /// has been dark its wait at `moment` that is due and not tried yet,
    /// counting as dark first each machine whose silence counts as going
    /// dark.
    async fn take_over_dark_machines(
        self: &Arc<Self>,
        daemon: &Arc<dyn Daemon>,
        moment: Moment,
    ) -> Result<()> {
        self.darken_silent_machines(&**daemon, moment).await?;
        let now = moment.now;
        let connected = self.links.connected();
        let dark = dark_machines(&self.store.state());
        if due(dark, &connected, now).is_empty() {
            return Ok(());
        }
        let taking = (self.store)
            .write(move |tx| try_takeovers(tx, &connected, now))
            .await?;
        for (machine, takeover, label) in taking {
            let (hub, daemon) = (self.clone(), daemon.clone());
            tokio::spawn(async move {
                let from = (&machine.member, machine.dark_at);
                hub.take_over_space(&*daemon, from, (takeover, label)).await
            });
        }
        Ok(())
    }

    /// Move the space `takeover` names, of the machine `from`, dark since
    /// `dark_at`, that the user knows by `label`, to the machine placement
    /// chooses, telling the user where it went; one that does not go stays
    /// on `from`. A space whose task waits in the pool goes once a machine
    /// wins it, as a hand-over the hub carries on. A space no machine can
    /// take waits for the next look.
    async fn take_over_space(
        &self,
        daemon: &dyn Daemon,
        (from, dark_at): (&MemberId, UnixTime),
        (takeover, label): (Takeover, String),
    ) {
        let id = &takeover.space;
        let placed = self.place_elsewhere(daemon, (from, id), &takeover.start);
        let decision = match placed.await {
            Ok(Some(Placing::Machine(decision))) => decision,
            Ok(Some(Placing::Pool(_))) => return self.take_over_through_pool(from, id).await,
            // The placement's log line says why.
            Ok(None) => return self.try_again(from, vec![id.clone()]).await,
            Err(error) => return log!("hub: could not place space {id}: {error:#}"),
        };
        let continuing = (WENT_DARK, false);
        let continued = self.ask_to_continue(daemon, id, (from, &decision.machine), continuing);
        if let Err(error) = continued.await {
            log!("hub: space {id} of dark machine {from} did not continue: {error:#}");
            let failed = (from, &decision.machine);
            let message = (self.failed_message(daemon, id, failed, WENT_DARK, &error)).await;
            (self.notify(
                daemon,
                About::named(None),
                AlertKind::HandoverFailed,
                message,
            ))
            .await;
            return;
        }
        let to = (&decision.machine, decision.name.as_str());
        self.tell_taken_over(daemon, id, (from, dark_at), to, &label)
            .await;
    }

    /// Record that the hub takes the space `id` over from the dark machine
    /// `from` through its pool, where it waits for a machine to win it: the
    /// hub continues it as a hand-over it carries on.
    async fn take_over_through_pool(&self, from: &MemberId, id: &SpaceId) {
        let taken = self.record_handover((from, id), Event::TakenOver).await;
        if let Err(error) = taken {
            log!("hub: could not take space {id} over through the pool: {error:#}");
            self.try_again(from, vec![id.clone()]).await;
        }
    }

    /// As the hub: hold for `to` what it held for the space `id`, which `to`
    /// took over through the pool from the dark machine `from`, and tell
    /// the user where it went.
    pub(in crate::packages) async fn took_over(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        (from, to): (&MemberId, &MemberId),
    ) {
        let dark_at = (dark_machines(&self.store.state()).into_iter())
            .find(|machine| &machine.member == from)
            .map_or_else(UnixTime::now, |machine| machine.dark_at);
        let name = self.member_name(daemon, to).await;
        let label = self.shown_space(id).await.to_string();
        (self.tell_taken_over(daemon, id, (from, dark_at), (to, &name), &label)).await;
    }

    /// Hold for `to`, named `name`, what the hub held for the space `id`,
    /// which the user knows by `label` and which `to` took over from the
    /// machine `from`, dark since `dark_at`, and tell the user where it went.
    async fn tell_taken_over(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        (from, dark_at): (&MemberId, UnixTime),
        (to, name): (&MemberId, &str),
        label: &str,
    ) {
        self.redirect_held(daemon, id, (from, to)).await;
        let away = UnixTime::now().duration_since(dark_at);
        let message = (self.taken_over_message(daemon, (from, away), &[label], name)).await;
        (self.notify(
            daemon,
            About::named(None),
            AlertKind::SpacesTakenOver,
            message,
        ))
        .await;
    }

    /// Have the next look try the spaces `ids` of `from` again, which no
    /// machine could take.
    async fn try_again(&self, from: &MemberId, ids: Vec<SpaceId>) {
        let member = from.clone();
        let forgot = (self.store).write(move |tx| {
            super::forget_tried(tx, &member, &ids);
            Ok(())
        });
        if let Err(error) = forgot.await {
            log!("hub: could not try the spaces of dark machine {from} again: {error:#}");
        }
    }

    /// Hold for `to` what the hub held for the space `id` on `from`, which `to`
    /// took over, and deliver it there. The hub's own machine has no link, so
    /// it delivers it here.
    async fn redirect_held(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        (from, to): (&MemberId, &MemberId),
    ) {
        let (space, from_id, to_id) = (id.clone(), from.clone(), to.clone());
        let moved = self
            .store
            .write(move |tx| queue::redirect(tx, &space, &from_id, &to_id));
        if let Err(error) = moved.await {
            return log!("hub: could not pass on what it held for space {id}: {error:#}");
        }
        match self.own_member().await {
            Ok(own) if &own == to => self.deliver_held_here(daemon).await,
            _ => self.wake_delivery(to),
        }
    }

    /// What the user reads of the spaces `went`, which the hub took over
    /// from the machine `from`, dark for `away`, to the machine named
    /// `to`.
    async fn taken_over_message(
        &self,
        daemon: &dyn Daemon,
        (from, away): (&MemberId, Duration),
        went: &[&str],
        to: &str,
    ) -> String {
        let from = self.member_name(daemon, from).await;
        format!(
            "Machine {from} has been away for {} while its spaces had work to do, so {} continue on machine {to}; {from} removes its copies once it is back",
            elapsed(away),
            went.join(", "),
        )
    }
}

/// How the user knows the space `id`: by its name and number as
/// `directory` lists it, else its ID.
fn label(directory: &Directory, id: &SpaceId) -> String {
    (directory.spaces.iter())
        .find(|listed| &listed.space.id == id)
        .map_or_else(
            || id.to_string(),
            |listed| {
                format!(
                    "{} ({})",
                    listed.space.name,
                    Selector::from(listed.space.number)
                )
            },
        )
}

/// The spaces of `machine` in `directory` that go to another machine:
/// those with something to do, by its last report, its notice or an update
/// `held` for one, whose packages, as `kept`, are current enough, which
/// have a start and which the hub did not try to take over. A space its
/// machine reported moved away runs elsewhere and stays.
pub(super) fn movable(
    directory: &Directory,
    machine: &DarkMachine,
    kept: &HashMap<SpaceId, Continuation>,
    held: &HashSet<SpaceId>,
) -> Vec<Takeover> {
    let listed: HashMap<&SpaceId, &Listed> = (directory.spaces.iter())
        .filter(|listed| listed.machine == machine.member && !listed.space.moved_away())
        .map(|listed| (&listed.space.id, listed))
        .collect();
    let mut takeovers = Vec::new();
    for (id, continuation) in kept {
        let Some(listed) = listed.get(id) else {
            continue;
        };
        let busy = machine.busy.contains(id) || drops::had_work(listed, held);
        let untried = !machine.tried.contains(id);
        if let (true, true, true, Some(start)) = (
            busy,
            current_enough(machine, id),
            untried,
            continuation.start.clone(),
        ) {
            takeovers.push(Takeover {
                start,
                space: id.clone(),
            });
        }
    }
    takeovers.sort_by(|one, other| one.space.cmp(&other.space));
    takeovers
}

/// Whether the package of the space `id` of `machine` is current, or
/// lacked only changes from less than [`LAG_LIMIT`] before the notice.
fn current_enough(machine: &DarkMachine, id: &SpaceId) -> bool {
    match machine.lags.get(id) {
        None => true,
        Some(None) => false,
        Some(Some(since)) => machine.dark_at.duration_since(*since) < LAG_LIMIT,
    }
}

/// The start the hub keeps with each package `member` sent.
fn kept_starts(state: &State, member: &MemberId) -> Result<HashMap<SpaceId, Continuation>> {
    let mut kept = HashMap::new();
    for recorded in super::super::kept::of_member(state, member)? {
        let (id, package) = (recorded.space, recorded.package);
        // A start this release no longer reads is lost: the space restarts
        // without one.
        let start = (package.start).and_then(|start| match kept_messages::take(&start) {
            Ok(start) => Some(start),
            Err(error) => {
                log!("hub: the start kept with the package of {id}: {error:#}");
                None
            }
        });
        kept.insert(id, Continuation { start });
    }
    Ok(kept)
}

#[cfg(test)]
mod tests;
