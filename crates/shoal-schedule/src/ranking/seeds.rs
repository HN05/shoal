use std::collections::HashMap;

use shoal_protocol::rank::{Dependency, InheritedRank, QueueRank};

use super::{Placed, label};
use crate::snapshot::{Entry, PINNED, Snapshot, Work};
use shoal_ids::space_ids::SpaceId;

/// The `ranked` entries in their order, with each of the `seed_builds`
/// just ahead of the first of them that waits for it, at that entry's
/// priority and tier. It thus takes memory only from what that
/// entry would. A seed build no waiting work needs goes after every entry,
/// ranked last. Seed builds go in the order they arrived.
pub(super) fn with_seed_builds(
    ranked: Vec<(&Entry, Placed)>,
    mut seed_builds: Vec<(&Entry, Placed)>,
    snapshot: &Snapshot,
) -> Vec<Placed> {
    seed_builds.sort_by_key(|(_, placed)| placed.arrival);
    let mut ahead: HashMap<usize, Vec<Placed>> = HashMap::new();
    let mut last = Vec::new();
    for (seed, placed) in seed_builds {
        let needs = (ranked.iter()).position(|(entry, _)| starts_from_seed(entry, seed, snapshot));
        match needs {
            Some(at) => {
                let rank = lent(&ranked[at], snapshot);
                ahead.entry(at).or_default().push(Placed { rank, ..placed });
            }
            None => last.push(placed),
        }
    }
    (ranked.into_iter().enumerate())
        .flat_map(|(at, (_, placed))| {
            let seeds = ahead.remove(&at).unwrap_or_default();
            seeds.into_iter().chain([placed])
        })
        .chain(last)
        .collect()
}

/// Whether the waiting `entry` starts from the seed that `seed` builds and
/// waits for that build, as [`awaits_seed`] says.
fn starts_from_seed(entry: &Entry, seed: &Entry, snapshot: &Snapshot) -> bool {
    let repository = entry.repository.as_ref();
    let same = repository.is_some_and(|id| seed.repository.as_ref() == Some(id));
    same && awaits_seed(entry, snapshot)
}

/// Whether the waiting `entry` starts from its repository's seed and waits
/// for the seed build that waits or runs, which brings it build inputs no
/// snapshot has: a CI job that no other machine may win, or the launch of
/// a workspace whose worktree, yet to be made, starts from the seed. A
/// launch without a space is a chat's, which works in the registered
/// checkout instead. A pooled job other machines bid for too waits for no
/// seed build, which helps nothing should another machine win it.
pub(super) fn awaits_seed(entry: &Entry, snapshot: &Snapshot) -> bool {
    let starts_from_seed = match &entry.work {
        Work::Job { .. } => entry.scarcity <= PINNED,
        Work::Launch { space: Some(space) } => awaits_seeded_worktree(space, snapshot),
        Work::Launch { space: None }
        | Work::Restore { .. }
        | Work::OneShot { .. }
        | Work::SeedBuild => false,
    };
    entry.repository.is_some() && starts_from_seed && entry.awaits_seed_build
}

/// Whether `space` waits for a worktree that starts from the seed. A pooled
/// start's space, which this machine records only once it wins the start,
/// may be a chat's, so it needs none here.
fn awaits_seeded_worktree(space: &SpaceId, snapshot: &Snapshot) -> bool {
    (snapshot.spaces.get(space)).is_some_and(|space| space.awaits_seed)
}

/// The rank a seed build takes from the waiting `needing` entry, ranked as
/// it is, that starts from its seed.
fn lent((needing, placed): &(&Entry, Placed), snapshot: &Snapshot) -> QueueRank {
    let node = needing.agent_node();
    let from = node.map_or_else(|| needing.name.clone(), |node| label(&node, snapshot));
    let from = Some(InheritedRank {
        from,
        dependency: Dependency::Serves,
    });
    QueueRank {
        priority: placed.rank.priority,
        priority_from: from.clone(),
        tier: placed.rank.tier,
        tier_from: from,
        shared_areas: Vec::new(),
        last: None,
    }
}
