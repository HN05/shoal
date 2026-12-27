//! The worktrees each machine reports: one number for each across the hub,
//! the machine that is its home, and the machines with replicas of it.
use std::collections::BTreeSet;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::member_ids::MemberId;
use shoal_ids::worktree_ids::{WorktreeId, WorktreeNumber};
use shoal_protocol::hub::worktrees::{
    NumberedWorktree, ReportedReplica, WorktreeNumbering, WorktreesReport,
};
use shoal_protocol::model::WorktreeSelector;
use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::{Key, State, Write};

use crate::members::record::HubMemberKind;

mod numbering;

shoal_store::stored_record! {
    /// A worktree of the machine that is its home. Two machines have it while
    /// a move brings it from one to the other, with one number.
    pub(crate) HomeKind(StoredHome) kind hub_worktrees {
        const REFERENCES: &'static [Reference<StoredHome>] = &[Reference::kind::<HubMemberKind>(
            "member",
            |home| Some(Key::new(home.member_id.as_str())),
            OnRemove::Refuse,
        )];
        const INDEXES: &'static [Index<StoredHome>] = &[HOMES_OF];

        fn key(home: &StoredHome) -> Key {
            on_member(&home.member_id, &home.worktree_id)
        }
    }
    schema = crate::SCHEMA;
    writer = HomeWriter;
    samples = tests::homes();
}

shoal_store::stored_record! {
    /// A number the hub keeps for a machine's next worktree. Every machine
    /// that reported its worktrees has some.
    pub(crate) SpareKind(StoredSpare) kind hub_worktree_spares {
        const REFERENCES: &'static [Reference<StoredSpare>] = &[Reference::kind::<HubMemberKind>(
            "member",
            |spare| Some(Key::new(spare.member_id.as_str())),
            OnRemove::Refuse,
        )];
        const INDEXES: &'static [Index<StoredSpare>] = &[SPARES_OF];

        fn key(spare: &StoredSpare) -> Key {
            Key::new(spare.number.get().to_string())
        }
    }
    schema = crate::SCHEMA;
    writer = SpareWriter;
    samples = tests::spares();
}

shoal_store::stored_record! {
    pub(crate) ReplicaKind(StoredReplica) kind hub_worktree_replicas {
        const REFERENCES: &'static [Reference<StoredReplica>] = &[Reference::kind::<HubMemberKind>(
            "member",
            |replica| Some(Key::new(replica.member_id.as_str())),
            OnRemove::Refuse,
        )];
        const INDEXES: &'static [Index<StoredReplica>] = &[REPLICAS_OF];

        fn key(replica: &StoredReplica) -> Key {
            on_member(&replica.member_id, &replica.worktree_id)
        }
    }
    schema = crate::SCHEMA;
    writer = ReplicaWriter;
    samples = tests::replicas();
}

const HOMES_OF: Index<StoredHome> = Index {
    name: "by_member",
    key: |home| Some(Key::new(home.member_id.as_str())),
};

const SPARES_OF: Index<StoredSpare> = Index {
    name: "by_member",
    key: |spare| Some(Key::new(spare.member_id.as_str())),
};

const REPLICAS_OF: Index<StoredReplica> = Index {
    name: "by_member",
    key: |replica| Some(Key::new(replica.member_id.as_str())),
};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredHome {
    member_id: MemberId,
    worktree_id: WorktreeId,
    number: WorktreeNumber,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    origin: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    removed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredSpare {
    number: WorktreeNumber,
    member_id: MemberId,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredReplica {
    member_id: MemberId,
    worktree_id: WorktreeId,
    home: MemberId,
}

/// Where the hub lists a worktree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Found {
    pub(crate) member: MemberId,
    pub(crate) worktree: WorktreeId,
    pub(crate) number: WorktreeNumber,
    pub(crate) origin: Option<String>,
}

fn on_member(member: &MemberId, worktree: &WorktreeId) -> Key {
    Key::of(&[member.as_str(), worktree.as_str()])
}

/// Records `report` in place of what the hub had for `member`, and returns
/// the other machines whose replicas it gives another number or leaves
/// without their home.
pub(super) fn replace(
    tx: &Write<'_>,
    member: &MemberId,
    report: &WorktreesReport,
) -> BTreeSet<MemberId> {
    let before = tx.state();
    let numbered = numbering::number(&held(&before, member), member, &report.homes);
    delete_rows(tx, member);
    for (reported, number) in report.homes.iter().zip(numbered.numbers) {
        let home = StoredHome {
            member_id: member.clone(),
            worktree_id: reported.worktree.clone(),
            number,
            origin: reported.origin.clone(),
            removed: reported.removed,
        };
        tx.put(&HomeWriter::new(), home);
    }
    for number in numbered.spares {
        let member_id = member.clone();
        tx.put(&SpareWriter::new(), StoredSpare { number, member_id });
    }
    for ReportedReplica { worktree, home } in &report.replicas {
        let replica = StoredReplica {
            member_id: member.clone(),
            worktree_id: worktree.clone(),
            home: home.clone(),
        };
        tx.put(&ReplicaWriter::new(), replica);
    }
    let after = tx.state();
    (after.all::<ReplicaKind>())
        .filter(|replica| replica.member_id != *member)
        .filter(|replica| standing(&before, replica) != standing(&after, replica))
        .map(|replica| replica.member_id.clone())
        .collect()
}

pub(super) fn forget(tx: &Write<'_>, member: &MemberId) {
    delete_rows(tx, member);
}

/// What the hub tells `member` about its worktrees.
pub(super) fn numbering_of(state: &State, member: &MemberId) -> WorktreeNumbering {
    let mut numbering = WorktreeNumbering {
        spares: (state.find::<SpareKind>(&SPARES_OF, &Key::new(member.as_str())))
            .map(|spare| spare.number)
            .collect(),
        numbers: homes_of(state, member)
            .map(|home| NumberedWorktree {
                worktree: home.worktree_id.clone(),
                number: home.number,
            })
            .collect(),
        homeless: Vec::new(),
    };
    for replica in state.find::<ReplicaKind>(&REPLICAS_OF, &Key::new(member.as_str())) {
        let worktree = replica.worktree_id.clone();
        match standing(state, replica) {
            Standing::At(number) => {
                let numbered = NumberedWorktree { worktree, number };
                numbering.numbers.push(numbered);
            }
            Standing::Homeless => numbering.homeless.push(worktree),
            Standing::Unknown => {}
        }
    }
    numbering.spares.sort();
    numbering.numbers.sort_by_key(|numbered| numbered.number);
    numbering.homeless.sort();
    numbering
}

/// The home of the worktree `selector` names, unless only a removal record
/// holds it.
pub(crate) fn find(state: &State, selector: &WorktreeSelector) -> Option<Found> {
    let home = (state.all::<HomeKind>())
        .filter(|home| !home.removed)
        .find(|home| match selector {
            WorktreeSelector::Number(number) => home.number == *number,
            WorktreeSelector::Id(id) => home.worktree_id == *id,
        })?;
    Some(Found {
        member: home.member_id.clone(),
        worktree: home.worktree_id.clone(),
        number: home.number,
        origin: home.origin.clone(),
    })
}

/// How a replica stands to the home it was made from.
#[derive(Debug, PartialEq, Eq)]
enum Standing {
    At(WorktreeNumber),
    /// Its home reported without the worktree, which went.
    Homeless,
    /// Its home has not reported its worktrees to this hub.
    Unknown,
}

fn standing(state: &State, replica: &StoredReplica) -> Standing {
    let home = state.get::<HomeKind>(&on_member(&replica.home, &replica.worktree_id));
    match home {
        Some(home) if !home.removed => Standing::At(home.number),
        _ if has_reported(state, &replica.home) => Standing::Homeless,
        _ => Standing::Unknown,
    }
}

fn has_reported(state: &State, member: &MemberId) -> bool {
    let mut spares = state.find::<SpareKind>(&SPARES_OF, &Key::new(member.as_str()));
    spares.next().is_some()
}

fn homes_of<'s>(state: &'s State, member: &MemberId) -> impl Iterator<Item = &'s StoredHome> {
    state.find::<HomeKind>(&HOMES_OF, &Key::new(member.as_str()))
}

fn held(state: &State, member: &MemberId) -> numbering::Held {
    let mut held = numbering::Held::default();
    for home in state.all::<HomeKind>() {
        let numbers = match home.member_id == *member {
            true => &mut held.given,
            false => &mut held.elsewhere,
        };
        numbers.insert(home.worktree_id.clone(), home.number);
    }
    held.spares = (state.all::<SpareKind>())
        .map(|spare| (spare.number, spare.member_id.clone()))
        .collect();
    held
}

fn delete_rows(tx: &Write<'_>, member: &MemberId) {
    let state = tx.state();
    let of = Key::new(member.as_str());
    for home in homes_of(&state, member) {
        let key = on_member(member, &home.worktree_id);
        tx.remove(&HomeWriter::new(), &key);
    }
    for spare in state.find::<SpareKind>(&SPARES_OF, &of) {
        let key = Key::new(spare.number.get().to_string());
        tx.remove(&SpareWriter::new(), &key);
    }
    for replica in state.find::<ReplicaKind>(&REPLICAS_OF, &of) {
        let key = on_member(member, &replica.worktree_id);
        tx.remove(&ReplicaWriter::new(), &key);
    }
}

#[cfg(test)]
mod tests;
