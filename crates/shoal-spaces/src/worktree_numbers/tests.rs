use rusqlite::Connection;
use shoal_protocol::hub::worktrees::NumberedWorktree;
use shoal_store::test_support::{migrated_with, seeds, write_with};

use super::*;
use crate::model::Access;
use crate::replicas::records::{StoredReplica, record_replica};
use crate::worktree_removals::records::{RemovedWorktree, RemovedWorktreeWriter};

fn database() -> Connection {
    migrated_with(crate::migrations::TESTED).unwrap()
}

fn write(db: &mut Connection) -> Write<'_> {
    write_with(db, crate::migrations::TESTED).unwrap()
}

/// The worktree of a new space, with that space.
fn seeded(tx: &Write<'_>, name: &str) -> (WorktreeId, SpaceId) {
    let space = seeds::ready_workspace(tx, "repo", name, name).unwrap().id;
    let worktree = shoal_store::spaces::worktree_of(&tx.state(), &space).unwrap();
    (worktree, space)
}

fn removed(tx: &Write<'_>, id: &str, number: u32) -> WorktreeId {
    let removed: RemovedWorktree = serde_json::from_value(serde_json::json!({
        "worktree_id": id, "number": number, "repository_id": "repo", "checkpoint": 3,
        "branch": "topic", "removed_at": 20, "expires_at": 200,
    }))
    .unwrap();
    tx.put(&RemovedWorktreeWriter::new(), removed);
    WorktreeId::from(id.to_owned())
}

fn numbering(numbers: &[(&WorktreeId, u32)], spares: &[u32]) -> WorktreeNumbering {
    WorktreeNumbering {
        spares: spares.iter().copied().map(WorktreeNumber::new).collect(),
        numbers: (numbers.iter())
            .map(|(worktree, number)| NumberedWorktree {
                worktree: (*worktree).clone(),
                number: WorktreeNumber::new(*number),
            })
            .collect(),
        homeless: Vec::new(),
    }
}

fn number_of(tx: &Write<'_>, worktree: &WorktreeId) -> u32 {
    let number = shoal_store::spaces::worktree_number(&tx.state(), worktree);
    number.unwrap().get()
}

#[test]
fn a_removed_worktree_keeps_its_number_for_its_restore() {
    let mut db = database();
    let tx = write(&mut db);
    let gone = removed(&tx, "gone", 1);
    let state = tx.state();

    assert_eq!(number_for(&state, &gone, None), 1);
    assert_eq!(number_for(&state, &WorktreeId::generate(), None), 2);
}

#[test]
fn an_arriving_worktree_keeps_its_number_while_none_here_holds_it() {
    let mut db = database();
    let tx = write(&mut db);
    let (here, _) = seeded(&tx, "work");
    let held = number_of(&tx, &here);
    let arriving = |number| {
        let carried = Some(WorktreeNumber::new(number));
        number_for(&tx.state(), &WorktreeId::generate(), carried).get()
    };

    assert_eq!(arriving(held + 7), held + 7);
    assert_ne!(arriving(held), held);
}

#[test]
fn the_hub_s_numbers_replace_those_here_and_name_the_spaces_to_tell() {
    let mut db = database();
    let tx = write(&mut db);
    let (work, space) = seeded(&tx, "work");
    let (other, reader) = seeded(&tx, "other");
    let gone = removed(&tx, "gone", 30);
    crate::accesses::records::grant(&tx, &space, &work, Access::Write, None);
    crate::accesses::records::grant(&tx, &reader, &work, Access::Read, None);
    let before = number_of(&tx, &work);
    let kept = number_of(&tx, &other);
    let answer = numbering(&[(&work, 12), (&other, kept), (&gone, 31)], &[13, 14]);

    let mut renumbered = take(&tx, &answer);

    renumbered.sort_by_key(|renumbered| renumbered.to);
    renumbered[0].spaces.sort();
    let mut told = vec![space, reader];
    told.sort();
    let number = WorktreeNumber::new;
    let expected = [
        Renumbered {
            from: number(before),
            to: number(12),
            spaces: told,
        },
        Renumbered {
            from: number(30),
            to: number(31),
            spaces: Vec::new(),
        },
    ];
    assert_eq!(renumbered, expected);
    assert_eq!(number_of(&tx, &work), 12);
    let new = WorktreeId::generate();
    assert_eq!(number_for(&tx.state(), &gone, None), 31);
    assert_eq!(number_for(&tx.state(), &new, None), 13);
    forget_spares(&tx);
    let free = (1..).find(|number| *number != kept).unwrap();
    assert_eq!(number_for(&tx.state(), &new, None), free);
}

#[test]
fn a_machine_reports_its_worktrees_apart_from_its_replicas() {
    let mut db = database();
    let tx = write(&mut db);
    let (home, _) = seeded(&tx, "work");
    let (copy, _) = seeded(&tx, "copy");
    removed(&tx, "gone", 30);
    let replica: StoredReplica = serde_json::from_value(serde_json::json!({
        "worktree_id": copy, "home": "desk", "head": "a".repeat(40), "files": "b".repeat(40),
    }))
    .unwrap();
    record_replica(&tx, replica);

    let report = report(&tx.state());

    let homes: Vec<_> = (report.homes.iter())
        .map(|home| (home.worktree.as_str(), home.removed))
        .collect();
    assert_eq!(homes, [(home.as_str(), false), ("gone", true)]);
    let replicas: Vec<_> = (report.replicas.iter())
        .map(|replica| (&replica.worktree, replica.home.as_str()))
        .collect();
    assert_eq!(replicas, [(&copy, "desk")]);
}
