use std::collections::BTreeMap;

use shoal_protocol::rank::{Dependency, InheritedRank, QueueRank};

use super::{Placed, label};
use crate::{
    snapshot::{Entry, PINNED, Snapshot, Work},
    warmth::AwaitedWarming,
};
use shoal_ids::space_ids::SpaceId;

/// The `ranked` entries in their order, with each of the `seed_builds`
/// just ahead of the first of them that waits for its cache, at that entry's
/// priority and tier. It thus takes memory only from what that
/// entry would. A seed build that another one waits for takes that one's
/// place, ahead of it. A seed build no waiting work needs is speculative: it
/// goes after every entry, ranked last. Seed builds that share a place go in
/// the order they arrived.
pub(super) fn with_seed_builds(
    ranked: Vec<(&Entry, Placed)>,
    mut seed_builds: Vec<(&Entry, Placed)>,
    snapshot: &Snapshot,
) -> Vec<Placed> {
    seed_builds.sort_by_key(|(_, placed)| placed.arrival);
    let needs = needs(&ranked, &seed_builds);
    let order = prerequisites_first(&seed_builds);
    let mut unplaced: Vec<Option<Placed>> = Vec::new();
    for ((_, placed), need) in seed_builds.iter().zip(&needs) {
        let rank = match need {
            Some(need) => lent(need, &ranked, snapshot),
            None => placed.rank.clone(),
        };
        unplaced.push(Some(Placed {
            rank,
            ..placed.clone()
        }));
    }
    // A speculative build's place is past every entry.
    let mut ahead: BTreeMap<usize, Vec<Placed>> = BTreeMap::new();
    for seed in order {
        let at = (needs[seed].as_ref()).map_or(ranked.len(), |need| need.at);
        let placed = unplaced[seed].take();
        ahead.entry(at).or_default().extend(placed);
    }
    let speculative = ahead.remove(&ranked.len()).unwrap_or_default();
    (ranked.into_iter().enumerate())
        .flat_map(|(at, (_, placed))| {
            let seeds = ahead.remove(&at).unwrap_or_default();
            seeds.into_iter().chain([placed])
        })
        .chain(speculative)
        .collect()
}

/// The first of the ranked entries that waits for a seed build, and what
/// waits for the build itself.
#[derive(Clone)]
struct Need<'a> {
    at: usize,
    waiting: &'a Entry,
}

/// What each of `seed_builds` is needed for, directly or through the seed
/// builds that wait for it; none for a speculative one.
fn needs<'a>(
    ranked: &[(&'a Entry, Placed)],
    seed_builds: &[(&'a Entry, Placed)],
) -> Vec<Option<Need<'a>>> {
    let mut needs: Vec<Option<Need<'_>>> = (seed_builds.iter())
        .map(|(seed, _)| {
            let at = (ranked.iter()).position(|waiting| waits_for(waiting, seed))?;
            let waiting = ranked[at].0;
            Some(Need { at, waiting })
        })
        .collect();
    let mut changed = true;
    // Each pass moves some build ahead, so the passes end, a cycle included.
    while changed {
        changed = false;
        for (index, waiting) in seed_builds.iter().enumerate() {
            let Some(at) = needs[index].as_ref().map(|need| need.at) else {
                continue;
            };
            for (other, (seed, _)) in seed_builds.iter().enumerate() {
                let later = needs[other].as_ref().is_none_or(|need| need.at > at);
                if later && waits_for(waiting, seed) {
                    let waiting = waiting.0;
                    needs[other] = Some(Need { at, waiting });
                    changed = true;
                }
            }
        }
    }
    needs
}

/// The indices of `seed_builds` in their order, each after those it waits
/// for.
fn prerequisites_first(seed_builds: &[(&Entry, Placed)]) -> Vec<usize> {
    fn visit(
        index: usize,
        seed_builds: &[(&Entry, Placed)],
        seen: &mut [bool],
        to: &mut Vec<usize>,
    ) {
        if std::mem::replace(&mut seen[index], true) {
            return;
        }
        for (other, (seed, _)) in seed_builds.iter().enumerate() {
            if waits_for(&seed_builds[index], seed) {
                visit(other, seed_builds, seen, to);
            }
        }
        to.push(index);
    }
    let mut seen = vec![false; seed_builds.len()];
    let mut order = Vec::new();
    for index in 0..seed_builds.len() {
        visit(index, seed_builds, &mut seen, &mut order);
    }
    order
}

/// Whether the waiting `entry` waits for the warming `seed`.
pub(super) fn awaits(entry: &Entry, seed: &Entry, snapshot: &Snapshot) -> bool {
    warmed_by(entry, &awaited(entry, snapshot), seed)
}

fn waits_for((entry, placed): &(&Entry, Placed), seed: &Entry) -> bool {
    warmed_by(entry, &placed.awaits, seed)
}

/// Whether `seed` is one of the warmings of its repository that `entry`
/// `awaits`.
fn warmed_by(entry: &Entry, awaits: &[AwaitedWarming], seed: &Entry) -> bool {
    let Work::SeedBuild { cache } = &seed.work else {
        return false;
    };
    let repository = entry.repository.as_ref();
    let same = repository.is_some_and(|id| seed.repository.as_ref() == Some(id));
    same && awaits.iter().any(|awaited| awaited.cache == *cache)
}

/// The warmings the waiting `entry` waits for: those of a command or another
/// warming, of a CI job that no other machine may win, or of the launch of a
/// workspace whose worktree, yet to be made, starts from the caches. A launch
/// without a space is a chat's, which works in the registered checkout
/// instead. A pooled job other machines bid for too waits for no warming,
/// which helps nothing should another machine win it.
pub(super) fn awaited(entry: &Entry, snapshot: &Snapshot) -> Vec<AwaitedWarming> {
    let waits = match &entry.work {
        Work::Job { .. } => entry.scarcity <= PINNED,
        Work::Launch { space: Some(space) } => awaits_seeded_worktree(space, snapshot),
        Work::OneShot { .. } | Work::SeedBuild { .. } => true,
        Work::Launch { space: None } | Work::Restore { .. } => false,
    };
    match entry.repository.is_some() && waits {
        true => entry.awaits.clone(),
        false => Vec::new(),
    }
}

/// A pooled start's space, which this machine records only once it wins the
/// start, may be a chat's, so it needs none here.
fn awaits_seeded_worktree(space: &SpaceId, snapshot: &Snapshot) -> bool {
    (snapshot.spaces.get(space)).is_some_and(|space| space.awaits_seed)
}

fn lent(need: &Need<'_>, ranked: &[(&Entry, Placed)], snapshot: &Snapshot) -> QueueRank {
    let Need { at, waiting } = need;
    let node = waiting.agent_node();
    let from = node.map_or_else(|| waiting.name.clone(), |node| label(&node, snapshot));
    let from = Some(InheritedRank {
        from,
        dependency: Dependency::Serves,
    });
    let lender = &ranked[*at].1.rank;
    QueueRank {
        priority: lender.priority,
        priority_from: from.clone(),
        tier: lender.tier,
        tier_from: from,
        shared_areas: Vec::new(),
        last: None,
    }
}
