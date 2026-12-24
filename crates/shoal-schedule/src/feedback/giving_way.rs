use super::{Action, Build, Decision, Machine, Stand, reserve, starting};

/// Stop the builds frozen for too long. The first goes on as soon as it can
/// instead.
pub(super) fn frozen_too_long(builds: &[Build]) -> Vec<Action> {
    let too_long = |build: &&Build| matches!(build.stand, Stand::Frozen { too_long: true, .. });
    let behind = builds.iter().skip(1).filter(too_long);
    behind.map(|build| Action::Stop(build.id.clone())).collect()
}

/// Free `over` bytes from the builds behind the first, the last in the order
/// first: what swap takes in time, else by stopping them.
pub(super) fn past_the_limit(machine: &Machine, builds: &[Build], over: u64) -> Decision {
    let behind = behind_the_first(builds);
    let mut actions = free_from(machine, &behind, over, first_is_stalled(builds));
    if actions.is_empty() && !stopping(builds) {
        actions.extend(the_first_alone(machine, builds, over));
    }
    starting::held_by_settling(builds, actions)
}

/// Keep the running builds' growth within the room left, by withholding
/// tokens and then freezing, the last in the order first.
pub(super) fn before_the_limit(machine: &Machine, builds: &[Build]) -> Vec<Action> {
    let short =
        |builds: &[Build]| machine.settles_at().saturating_add(reserve(builds)) > machine.limit;
    if machine.settling || !short(builds) || first_is_stalled(builds) {
        return Vec::new();
    }
    let behind = behind_the_first(builds);
    let sheds = behind.iter().find(|build| build.jobs_to_withhold());
    if let Some(build) = sheds {
        return vec![Action::WithholdTokens(build.id.clone())];
    }
    let running = behind.iter().find(|build| build.running());
    running
        .map(|build| Action::Freeze(build.id.clone()))
        .into_iter()
        .collect()
}

/// The first may wait for a lock that a frozen build holds. Thaw the frozen
/// builds that have room and stop the others, one at a time.
pub(super) fn for_a_stalled_first(machine: &Machine, builds: &[Build]) -> Vec<Action> {
    if machine.settling || !first_is_stalled(builds) {
        return Vec::new();
    }
    let mut frozen = builds.iter().filter(|build| build.frozen());
    let thaws = (frozen.clone()).find(|build| starting::room(machine, builds, build).fits());
    let action = thaws
        .map(|build| Action::Thaw(build.id.clone()))
        .or_else(|| {
            let last = frozen.next_back()?;
            Some(Action::Stop(last.id.clone()))
        });
    action.into_iter().collect()
}

/// Free `bytes` from `giving`, the first to give way first: move them to swap
/// where it takes them all in time and may freeze, else stop builds.
pub(super) fn free_from(
    machine: &Machine,
    giving: &[&Build],
    bytes: u64,
    keep_running: bool,
) -> Vec<Action> {
    let to_swap = match keep_running {
        true => None,
        false => swapping(machine, giving, bytes),
    };
    // The first may wait for a lock that a swapped-out build holds.
    let swap_takes = match keep_running {
        true => 0,
        false => machine.free_swap,
    };
    to_swap.unwrap_or_else(|| stopping_enough(giving, bytes, swap_takes))
}

fn swapping(machine: &Machine, giving: &[&Build], bytes: u64) -> Option<Vec<Action>> {
    let takes = (machine.free_swap.min(machine.swaps_in_time)).saturating_sub(machine.freeing);
    if takes < bytes {
        return None;
    }
    let mut left = bytes;
    let mut actions = Vec::new();
    for build in giving {
        if left == 0 {
            break;
        }
        let moved = build.moves_to_swap(machine.pause_frees).min(left);
        if moved == 0 {
            continue;
        }
        if build.running() {
            actions.push(Action::Freeze(build.id.clone()));
        }
        actions.push(Action::Swap(build.id.clone(), moved));
        left -= moved;
    }
    (left == 0).then_some(actions)
}

/// Stop the builds of `giving` that hold RAM until it covers `bytes`. Where
/// all of them fall short by more than `swap_takes`, a swapped-out one makes
/// room in swap.
fn stopping_enough(giving: &[&Build], bytes: u64, swap_takes: u64) -> Vec<Action> {
    let in_ram = giving.iter().filter(|build| build.resident() > 0);
    let mut stops = Vec::new();
    let mut freed: u64 = 0;
    for build in in_ram {
        if freed >= bytes {
            break;
        }
        freed = freed.saturating_add(build.resident());
        stops.push(Action::Stop(build.id.clone()));
    }
    if bytes.saturating_sub(freed) > swap_takes {
        let swapped_out = giving.iter().find(|build| build.resident() == 0);
        stops.extend(swapped_out.map(|build| Action::Stop(build.id.clone())));
    }
    stops
}

/// The first runs with nothing behind it to give way, `over` past the limit.
fn the_first_alone(machine: &Machine, builds: &[Build], over: u64) -> Option<Action> {
    let first = builds.first().filter(|build| build.present());
    if let Some(first) = first.filter(|first| first.jobs_to_withhold()) {
        return Some(Action::WithholdTokens(first.id.clone()));
    }
    if machine.settling {
        return None;
    }
    if over <= machine.free_swap {
        let first = first.filter(|first| first.frozen())?;
        return Some(Action::Thaw(first.id.clone()));
    }
    match first {
        Some(first) if first.resident() > machine.limit.saturating_add(machine.free_swap) => {
            Some(Action::FailTooLarge(first.id.clone()))
        }
        _ => (machine.others > 0).then_some(Action::FreeOutside),
    }
}

/// The builds that may give way to the first in the order, the last first. A
/// first that waits protects none of them.
fn behind_the_first(builds: &[Build]) -> Vec<&Build> {
    let behind = builds.iter().skip(1).rev();
    behind.filter(|build| build.present()).collect()
}

fn first_is_stalled(builds: &[Build]) -> bool {
    builds.first().is_some_and(Build::stalled)
}

fn stopping(builds: &[Build]) -> bool {
    (builds.iter()).any(|build| matches!(build.stand, Stand::Stopping))
}
