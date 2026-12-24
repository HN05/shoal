use std::collections::HashMap;

use shoal_ids::queue_entry_ids::QueueEntryId;

use super::{
    Action, Before, Build, Decision, Hold, Machine, ONE_CORE, Stand, Tokens, giving_way, needs,
};

/// The memory a build needs to start or go on, and what is left for it.
#[derive(Debug, Clone, Copy)]
pub(super) struct Room {
    needs: u64,
    left: u64,
    /// How far memory is past where builds still start.
    past_start: u64,
}

impl Room {
    pub(super) fn fits(self) -> bool {
        self.short() == 0
    }

    fn short(self) -> u64 {
        (self.needs.saturating_sub(self.left)).max(self.past_start)
    }

    fn hold(self) -> Hold {
        Hold::Memory {
            needs: self.needs,
            left: self.left,
        }
    }
}

/// The room for `build` beside the others of `builds`.
pub(super) fn room(machine: &Machine, builds: &[Build], build: &Build) -> Room {
    let others = (builds.iter()).filter(|other| other.running() && other.id != build.id);
    let others = others.map(|other| (other.takes(), other.grows()));
    let own = (build.takes(), build.growth.unwrap_or(0));
    let returns = match build.stand {
        Stand::Frozen { swapped, .. } => swapped,
        Stand::Running {
            holds,
            tokens: Tokens::Withheld { held, .. },
            ..
        } => held.saturating_sub(holds),
        _ => 0,
    };
    Room {
        needs: needs(others.chain([own])).saturating_add(returns),
        left: machine.limit.saturating_sub(machine.settles_at()),
        past_start: match build.frozen() {
            true => 0,
            false => (machine.settles_at().saturating_add(1)).saturating_sub(machine.start_below),
        },
    }
}

/// Start every build in the order that has room beside those before it, or
/// thaw or give tokens back to one, whose use has to show before the next.
pub(super) fn next(machine: &Machine, builds: &[Build]) -> Decision {
    let mut builds = builds.to_vec();
    let mut starts = Vec::new();
    let mut held = HashMap::new();
    for place in 0..builds.len() {
        if waits_for_readings(machine, &builds) {
            break;
        }
        match step(machine, &builds, place) {
            Ok(None) => {}
            Ok(Some(actions)) if actions == [Action::Start(builds[place].id.clone())] => {
                starts.extend(actions);
                builds[place].started();
            }
            Ok(Some(actions)) if starts.is_empty() => {
                return held_by_settling(&builds, actions).with(held);
            }
            Ok(Some(_)) => break,
            Err(hold) => {
                held.insert(builds[place].id.clone(), hold);
            }
        }
    }
    held_by_settling(&builds, starts).with(held)
}

/// Whether the readings lack something the next start depends on.
fn waits_for_readings(machine: &Machine, builds: &[Build]) -> bool {
    let stopping = (builds.iter()).any(|build| build.stand == Stand::Stopping);
    let present = builds.iter().any(Build::present);
    machine.settling || stopping || (present && !machine.response_known)
}

/// What lets the build at `place` start or go on, nothing where it runs, or
/// what holds it.
fn step(machine: &Machine, builds: &[Build], place: usize) -> Result<Option<Vec<Action>>, Hold> {
    let build = &builds[place];
    match build.stand {
        Stand::Running {
            tokens: Tokens::Withheld { .. },
            ..
        } => Ok(room(machine, builds, build)
            .fits()
            .then(|| vec![Action::ReturnTokens(build.id.clone())])),
        Stand::Running { .. } | Stand::Stopping => Ok(None),
        Stand::Waiting | Stand::Frozen { .. } => weigh(machine, builds, place).map(Some),
    }
}

/// How the build at `place` starts or goes on, or what holds it. Where only
/// work behind it holds what it needs, that work gives way.
fn weigh(machine: &Machine, builds: &[Build], place: usize) -> Result<Vec<Action>, Hold> {
    let build = &builds[place];
    let alone = !(builds.iter()).any(|other| other.present() && other.id != build.id);
    let goes_on = match build.frozen() {
        true => Action::Thaw(build.id.clone()),
        false => Action::Start(build.id.clone()),
    };
    let first = place == 0;
    let mut giving: Vec<&Build> = (builds[place + 1..].iter())
        .filter(|other| other.present() && (first || other.band < build.band))
        .collect();
    giving.reverse();
    if let Some(held) = killed_for_more_than_is_left(machine, build).filter(|_| first || alone) {
        return room_after_a_kill(machine, build, held, &giving);
    }
    if alone {
        return Ok(vec![goes_on]);
    }
    let unforetold = |build: &Build| build.growth.is_none();
    if build.waiting() && (unforetold(build) || builds.iter().any(|b| b.running() && unforetold(b)))
    {
        return Err(Hold::Settling);
    }
    let room = room(machine, builds, build);
    if room.fits() {
        let running = builds.iter().filter(|other| other.running());
        let to_show = running.filter_map(|other| other.to_show);
        let busy = to_show.fold(machine.busy, u64::saturating_add);
        let core_left = busy.saturating_add(ONE_CORE) <= machine.may_keep_busy;
        let takes_cpu = giving.iter().any(|other| other.running());
        return match build.frozen() || core_left || takes_cpu {
            true => Ok(vec![goes_on]),
            false => Err(Hold::Cpu),
        };
    }
    let could_free: u64 = giving.iter().map(|other| other.resident()).sum();
    if first && could_free == 0 {
        return Ok(vec![goes_on]);
    }
    if giving.is_empty() || (could_free < room.short() && !first) {
        return Err(room.hold());
    }
    let short = room.short().min(could_free);
    let actions = giving_way::free_from(machine, &giving, short, false);
    match actions.is_empty() {
        true => Err(room.hold()),
        false => Ok(actions),
    }
}

/// How `build` gets the room for the `held` bytes the kernel killed it at:
/// from the builds of `giving`, the last first, or from other work, where
/// that is enough. It fails where the whole machine is too small.
fn room_after_a_kill(
    machine: &Machine,
    build: &Build,
    held: u64,
    giving: &[&Build],
) -> Result<Vec<Action>, Hold> {
    // Frozen builds keep their swap until they stop.
    let in_swap: u64 = giving.iter().map(|other| other.swapped()).sum();
    let in_ram: u64 = giving.iter().map(|other| other.resident()).sum();
    let whole_machine = (machine.limit.saturating_add(machine.free_swap)).saturating_add(in_swap);
    let others_stay = machine.settles_at().saturating_sub(in_ram);
    if held > whole_machine {
        return Ok(vec![Action::FailTooLarge(build.id.clone())]);
    }
    let fits_beside = |stays: u64| stays.saturating_add(held) <= whole_machine;
    match giving.first() {
        Some(last) if fits_beside(others_stay) => Ok(vec![Action::Stop(last.id.clone())]),
        _ if machine.others > 0 && fits_beside(others_stay.saturating_sub(machine.others)) => {
            Ok(vec![Action::FreeOutside])
        }
        _ => Err(Hold::Memory {
            needs: held,
            left: whole_machine.saturating_sub(others_stay),
        }),
    }
}

/// The most `build` held when the kernel killed it, where it would again.
fn killed_for_more_than_is_left(machine: &Machine, build: &Build) -> Option<u64> {
    let held = match (build.stand, build.before) {
        (Stand::Waiting, Before::Killed { held }) => held,
        _ => return None,
    };
    let reaches = machine.settles_at().saturating_add(held);
    (reaches > machine.limit.saturating_add(machine.free_swap)).then_some(held)
}

/// `actions`, with every waiting build held until they show.
pub(super) fn held_by_settling(builds: &[Build], actions: Vec<Action>) -> Decision {
    let starts = |build: &Build| actions.contains(&Action::Start(build.id.clone()));
    let held = (builds.iter())
        .filter(|build| build.waiting() && !starts(build))
        .map(|build| (build.id.clone(), Hold::Settling))
        .collect();
    Decision { actions, held }
}

impl Build {
    /// It starts now: nothing it uses shows yet.
    fn started(&mut self) {
        self.stand = Stand::Running {
            holds: 0,
            tokens: Tokens::None,
            stalled: false,
        };
    }
}

impl Decision {
    /// `self`, with what holds the builds that were weighed.
    fn with(mut self, weighed: HashMap<QueueEntryId, Hold>) -> Self {
        self.held.extend(weighed);
        self
    }
}
