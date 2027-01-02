//! The threads numbered in a space that goes on on another machine, which
//! its package carries there, as `docs/design/moves.md` describes. Packages
//! refuse other versions, so the shape needs no compatibility.
use std::collections::{BTreeMap, BTreeSet, HashMap};

use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_store::thread_numbers::{ThreadNumber, ThreadNumberWriter};
use shoal_store::{State, Write, kind_ids};

use super::holds::{self, Keeper, StoredThreadHold};
use super::stored::{self, StoredPost, StoredThread};
use super::{delivery, party_numbers, post_files, records};
use crate::code::records::StoredCode;
use crate::daemon::Records;
use crate::follow_ups::FollowUps;
use shoal_protocol::hub::notices::PartyState;
use shoal_protocol::threads::CloseCause;

#[derive(Serialize, Deserialize)]
struct CarriedThread {
    number: u32,
    thread: StoredThread,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    holders: Vec<SpaceId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    holds: Vec<StoredThreadHold>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    posts: Vec<CarriedPost>,
}

#[derive(Serialize, Deserialize)]
struct CarriedPost {
    post: StoredPost,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    code: Vec<StoredCode>,
    /// By the IDs their records have where the post was packed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    files: Vec<i64>,
}

#[derive(Debug, Default)]
pub struct Packed {
    pub threads: Vec<serde_json::Value>,
    /// The posts with an attached file the package does not carry.
    pub posts_losing_files: usize,
    /// The other spaces whose end or return closes or reopens the threads.
    pub parties: BTreeSet<SpaceId>,
}

/// The records of the files attached to the posts that [`pack`] gives.
pub fn posted_files(state: &State, space: &SpaceId) -> BTreeSet<i64> {
    (records::ids_of_space(state, space).into_iter())
        .filter(|id| stored::get(state, *id).is_some_and(|thread| !thread.held))
        .flat_map(|id| stored::posts(state, id))
        .flat_map(|post| post_files::ids(state, post.id))
        .collect()
}

/// The threads numbered in `space`, whose posts keep those of their files
/// whose records are in `files`. Their links, the numbers other spaces
/// gave them and the edits made for them stay, since those belong to spaces
/// and worktrees of this machine, and so do the reviews of their findings
/// and the comments of a pending review, which goes with its review.
pub fn pack(state: &State, space: &SpaceId, files: &BTreeSet<i64>) -> Result<Packed> {
    let mut packed = Packed::default();
    for id in records::ids_of_space(state, space) {
        let thread = stored::read(state, id)?;
        if thread.held {
            continue;
        }
        let number = shoal_store::thread_numbers::get(state, id)
            .context("a thread's record outlived its number")?
            .number;
        packed
            .parties
            .extend(parties(&thread).filter(|party| party != space));
        let posts = stored::posts(state, id);
        packed.posts_losing_files += (posts.iter())
            .filter(|post| {
                let attached = post_files::of_posts(state, &[post.id]);
                (attached.into_values().flatten()).any(|file| !files.contains(&file.id))
            })
            .count();
        let carried = CarriedThread {
            number,
            holders: stored::holders(state, id),
            holds: (holds::of_thread(state, id).into_iter())
                .filter(|hold| !matches!(hold.keeper, Keeper::Review { .. }))
                .cloned()
                .collect(),
            posts: (posts.into_iter())
                .map(|post| CarriedPost {
                    code: crate::code::records::of_post(state, post.id),
                    files: (post_files::ids(state, post.id).into_iter())
                        .filter(|file| files.contains(file))
                        .collect(),
                    post: post.clone(),
                })
                .collect(),
            thread: StoredThread {
                review_id: None,
                ..thread
            },
        };
        packed.threads.push(serde_json::to_value(carried)?);
    }
    Ok(packed)
}

fn parties(thread: &StoredThread) -> impl Iterator<Item = SpaceId> + '_ {
    let resolver =
        (thread.resolution.as_ref()).and_then(|resolution| resolution.resolver_id.clone());
    [
        Some(thread.holder_id.clone()),
        thread.opener_id.clone(),
        resolver,
    ]
    .into_iter()
    .flatten()
    .filter_map(SpaceId::unless_root)
}

/// What the package's threads refer to, as it is here.
#[derive(Debug, Clone, Copy)]
pub struct Arrived<'a> {
    pub repositories: Repositories<'a>,
    /// The record here of each attached file the package carried, by the ID
    /// of its record there.
    pub files: &'a BTreeMap<i64, i64>,
}

/// Where the package's repository is here, for the code its posts point at.
#[derive(Debug, Clone, Copy)]
pub struct Repositories<'a> {
    pub there: Option<&'a RepositoryId>,
    pub here: Option<&'a RepositoryId>,
}

/// Records the threads `pack` gave of `space`, which arrives as removed:
/// its restore numbers them, as it numbers the threads that outlived a
/// removal here. They replace any threads numbered in it that this machine
/// kept from an earlier stay, which the package's are newer than.
pub fn unpack(
    tx: &Write<'_>,
    space: &SpaceId,
    threads: &[serde_json::Value],
    arrived: Arrived<'_>,
) -> Result<()> {
    let stale = records::ids_of_space(&tx.state(), space);
    records::delete(tx, &stale)?;
    for carried in threads {
        let carried: CarriedThread =
            serde_json::from_value(carried.clone()).context("read a thread the package carries")?;
        record(tx, space, carried, arrived)?;
    }
    Ok(())
}

fn record(
    tx: &Write<'_>,
    space: &SpaceId,
    carried: CarriedThread,
    arrived: Arrived<'_>,
) -> Result<()> {
    let id = put_unnumbered(tx, carried.number);
    stored::put(
        tx,
        StoredThread {
            id,
            space_id: space.clone(),
            ..carried.thread
        },
    );
    for holder in &carried.holders {
        stored::add_holder(tx, id, holder);
    }
    let state = tx.state();
    for hold in carried.holds {
        let keeper = arrived_keeper(&state, space, hold.keeper);
        let hold = StoredThreadHold {
            thread_id: id,
            keeper,
            ..hold
        };
        holds::put(tx, hold);
    }
    let mut post_ids = HashMap::new();
    for carried in &carried.posts {
        post_ids.insert(carried.post.id, stored::next_post_id(tx));
    }
    for carried in carried.posts {
        let post = post_ids[&carried.post.id];
        stored::put_post(
            tx,
            StoredPost {
                id: post,
                thread_id: id,
                answer: (carried.post.answer)
                    .map(|answer| answer.answering(|from| post_ids.get(&from).copied())),
                alert_id: None,
                alert_seq: None,
                ..carried.post
            },
        );
        let files: Vec<i64> = (carried.files.iter())
            .filter_map(|file| arrived.files.get(file).copied())
            .collect();
        post_files::set(tx, post, &files);
        for code in carried.code {
            let repository = here(tx, code.repository(), arrived.repositories);
            if let Some(repository) = repository {
                crate::code::records::put_carried(tx, post, code, repository);
            }
        }
    }
    Ok(())
}

/// Unnumbered until the restore of its space numbers it.
fn put_unnumbered(tx: &Write<'_>, number: u32) -> i64 {
    let writer = ThreadNumberWriter::new();
    let id = kind_ids::next(tx, &writer);
    let numbered = ThreadNumber {
        id,
        space_number: None,
        number,
    };
    tx.put(&writer, numbered);
    id
}

fn arrived_keeper(state: &State, space: &SpaceId, keeper: Keeper) -> Keeper {
    match keeper {
        Keeper::Space { space_id } | Keeper::Elsewhere { space_id } if space_id == *space => {
            Keeper::Space { space_id }
        }
        Keeper::Space { space_id } | Keeper::Elsewhere { space_id } => {
            Keeper::party(state, &space_id)
        }
        Keeper::User | Keeper::Review { .. } => keeper,
    }
}

/// The repository here that `there` names: the package's own, or one with
/// the same ID; none leaves out the code that points into it.
fn here(
    tx: &Write<'_>,
    there: &RepositoryId,
    repositories: Repositories<'_>,
) -> Option<RepositoryId> {
    if repositories.there == Some(there) {
        return repositories.here.cloned();
    }
    let state = tx.state();
    shoal_store::repositories::repository(&state, there).map(|_| there.clone())
}

/// Brings the threads of `space` that `party` takes part in to where its
/// `state` leaves them, which a thread that opened while it worked follows:
/// open while it works, else closed for its completion or its removal,
/// whichever came first.
pub fn catch_up(
    tx: &Write<'_>,
    outside: &dyn Records,
    (space, party): (&SpaceId, &SpaceId),
    state: PartyState,
) -> Result<FollowUps> {
    let end = match state {
        PartyState::Working => None,
        PartyState::Finished | PartyState::Removed { finished: true } => {
            Some(CloseCause::Completion)
        }
        PartyState::Removed { finished: false } => Some(CloseCause::Removal),
    };
    super::closing::follow_party(tx, outside, (space, party), end)
}

/// `space` goes on on another machine, whose package carries the threads
/// numbered in it, so this machine deletes them without a closing post. The
/// threads of spaces here that it took part in stay open, with the space
/// as a party of another machine: it gives up the numbers it gave them,
/// and its holds stay as another machine's.
pub fn leave(tx: &Write<'_>, space: &SpaceId) -> Result<FollowUps> {
    let numbered = records::ids_of_space(&tx.state(), space);
    records::delete(tx, &numbered)?;
    party_numbers::forget_space(tx, space);
    holds::move_elsewhere(tx, space);
    Ok(delivery::changed())
}

#[cfg(test)]
mod tests;
