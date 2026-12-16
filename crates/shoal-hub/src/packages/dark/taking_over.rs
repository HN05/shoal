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
    Hub, daemon::Daemon, kept_messages, log, members, packages::handovers::claims, queue,
    time::UnixTime,
};
use shoal_store::{State, Write};

const WENT_DARK: Departure = Departure::WentDark;

const LOOK_EVERY: Duration = Duration::from_secs(60);

/// A space that goes to another machine, placed by its start, with what its
/// package lacks and whether it has a worktree, whose work a returning
/// machine hands on.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Takeover {
    pub start: PackageStart,
    pub space: SpaceId,
    pub lacking: Lacking,
    pub worktree: bool,
}

/// What a dark machine's package of a space lacks of the space's work.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Lacking {
    /// The package is current.
    Nothing,
    /// The changes the machine made since then.
    Since(UnixTime),
    /// Changes the machine made since a time it did not report.
    Unknown,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct DarkMachine {
    pub member: MemberId,
    pub dark_at: UnixTime,
    pub wait: Duration,
    pub lags: HashMap<SpaceId, Option<UnixTime>>,
    pub busy: HashSet<SpaceId>,
    pub tried: HashSet<SpaceId>,
}

pub(super) fn dark_machines(state: &State) -> Vec<DarkMachine> {
    let dark = super::dark(members::record::all(state));
    (dark.into_iter())
        .map(|dark| dark_machine(state, dark))
        .collect()
}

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

/// One transaction reads what decides them, the directory's spaces included,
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
    /// A machine's capacity report may make room for a space no machine
    /// could take.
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
            let message = (self.failed_message(id, failed, WENT_DARK, &error)).await;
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
        let went = Went {
            label: &label,
            lacking: takeover.lacking,
            worktree: takeover.worktree,
        };
        (self.tell_taken_over(daemon, id, (from, dark_at), to, &went)).await;
    }

    /// Record that the hub takes the space `id` over from the dark machine
    /// `from` through its pool, where it waits for a machine to win it: the
    /// hub continues it as a hand-over it carries on.
    async fn take_over_through_pool(&self, from: &MemberId, id: &SpaceId) {
        if let Err(error) = self.record_pooled_takeover(from, id).await {
            log!("hub: could not take space {id} over through the pool: {error:#}");
            self.try_again(from, vec![id.clone()]).await;
        }
    }

    /// Record, in one write with the link of `from` it reads, that the hub
    /// takes the space `id` over from `from` through its pool.
    async fn record_pooled_takeover(&self, from: &MemberId, id: &SpaceId) -> Result<()> {
        let run = self.claims.run().as_str().to_owned();
        let own = self.own_member().await?;
        let (from, id) = (from.clone(), id.clone());
        let follow_ups = (self.store)
            .write(move |tx| {
                let connected = claims::Connected {
                    run: &run,
                    own: &own,
                };
                claims::record_pooled_takeover(tx, (&from, &id), connected)
            })
            .await?;
        self.follow_up(follow_ups);
        Ok(())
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
        let dark = (dark_machines(&self.store.state()).into_iter())
            .find(|machine| &machine.member == from);
        let dark_at = (dark.as_ref()).map_or_else(UnixTime::now, |machine| machine.dark_at);
        let lacking = (dark.as_ref()).map_or(Lacking::Nothing, |machine| lacking(machine, id));
        let name = self.member_name(to).await;
        let label = self.shown_space(id).await.to_string();
        let went = Went {
            label: &label,
            lacking,
            worktree: has_worktree(&self.store.state(), id),
        };
        (self.tell_taken_over(daemon, id, (from, dark_at), (to, &name), &went)).await;
    }

    /// Hold for `to`, named `name`, what the hub held for the space `id`,
    /// which the user knows by `label` and which `to` took over from the
    /// machine `from`, dark since `dark_at`, as `went` says, and tell the
    /// user where it went.
    async fn tell_taken_over(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        (from, dark_at): (&MemberId, UnixTime),
        (to, name): (&MemberId, &str),
        went: &Went<'_>,
    ) {
        self.redirect_held(daemon, id, (from, to)).await;
        let from_name = self.member_name(from).await;
        let away = Away {
            machine: &from_name,
            dark_at,
            now: UnixTime::now(),
        };
        let message = taken_over_message(&away, went, name);
        (self.notify(
            daemon,
            About::named(None),
            AlertKind::SpacesTakenOver,
            message,
        ))
        .await;
    }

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

    /// The hub's own machine has no link, so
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
}

struct Away<'a> {
    machine: &'a str,
    dark_at: UnixTime,
    now: UnixTime,
}

/// The space the user knows as `label`, which went to another machine from
/// a package that lacks what `lacking` says, with or without a `worktree`.
struct Went<'a> {
    label: &'a str,
    lacking: Lacking,
    worktree: bool,
}

/// What the user reads of the space `went`, which the hub took over from
/// the machine `away` names to the machine named `to`.
fn taken_over_message(away: &Away<'_>, went: &Went<'_>, to: &str) -> String {
    let (from, label) = (away.machine, went.label);
    let stays = match went.worktree {
        true => format!("which {from} sends to {to} as a checkpoint of the space once it is back"),
        false => format!("which stay on {from}"),
    };
    let lacks = match went.lacking {
        Lacking::Nothing => String::new(),
        Lacking::Since(since) => format!(
            "; its package lacks the changes {from} made in its last {} before it went dark, {stays}",
            elapsed(away.dark_at.duration_since(since)),
        ),
        Lacking::Unknown => {
            format!("; its package lacks changes {from} made before it went dark, {stays}")
        }
    };
    format!(
        "Machine {from} has been away for {} while its spaces had work to do, so {label} continues on machine {to}{lacks}; {from} removes its copies once it is back",
        elapsed(away.now.duration_since(away.dark_at)),
    )
}

/// Whether the directory lists the space `id` with a worktree; false for
/// one it no longer lists.
fn has_worktree(state: &State, id: &SpaceId) -> bool {
    (crate::directory::listed_spaces(state).into_iter())
        .find(|listed| &listed.space.id == id)
        .is_some_and(|listed| listed.space.worktree.is_some())
}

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

/// The spaces of `machine` in `directory` that go to another machine,
/// whatever their packages, as `kept`, lack: those with something to do,
/// by its last report, its notice or an update `held` for one, which have a
/// start and which the hub did not try to take over. A space its machine
/// reported moved away runs elsewhere and stays.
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
        if let (true, true, Some(start)) = (busy, untried, continuation.start.clone()) {
            takeovers.push(Takeover {
                start,
                space: id.clone(),
                lacking: lacking(machine, id),
                worktree: listed.space.worktree.is_some(),
            });
        }
    }
    takeovers.sort_by(|one, other| one.space.cmp(&other.space));
    takeovers
}

/// What the package of the space `id` of `machine` lacks, as the machine
/// reported going dark.
fn lacking(machine: &DarkMachine, id: &SpaceId) -> Lacking {
    match machine.lags.get(id) {
        None => Lacking::Nothing,
        Some(None) => Lacking::Unknown,
        Some(Some(since)) => Lacking::Since(*since),
    }
}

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
