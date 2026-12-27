use rusqlite::Connection;
use shoal_protocol::hub::worktrees::ReportedWorktree;

use super::*;

fn member(name: &str) -> MemberId {
    MemberId::from(name.to_owned())
}

fn worktree(id: &str) -> WorktreeId {
    WorktreeId::from(id.to_owned())
}

pub(super) fn homes() -> Vec<StoredHome> {
    let home = |id: &str, number, removed| StoredHome {
        member_id: member("laptop"),
        worktree_id: worktree(id),
        number: WorktreeNumber::new(number),
        origin: None,
        removed,
    };
    vec![
        StoredHome {
            origin: Some("forge.example/team/app".into()),
            ..home("tree-0", 1, false)
        },
        home("tree-1", 2, true),
    ]
}

pub(super) fn spares() -> Vec<StoredSpare> {
    vec![StoredSpare {
        number: WorktreeNumber::new(3),
        member_id: member("laptop"),
    }]
}

pub(super) fn replicas() -> Vec<StoredReplica> {
    vec![StoredReplica {
        member_id: member("laptop"),
        worktree_id: worktree("tree-2"),
        home: member("desk"),
    }]
}

fn database() -> Connection {
    crate::test_support::with_machines(&["desk", "laptop", "server"])
}

fn homes_report(homes: &[(&str, u32)]) -> WorktreesReport {
    WorktreesReport {
        homes: (homes.iter())
            .map(|(id, number)| ReportedWorktree {
                worktree: worktree(id),
                number: WorktreeNumber::new(*number),
                origin: None,
                removed: false,
            })
            .collect(),
        replicas: Vec::new(),
    }
}

fn replica_report(id: &str, home: &str) -> WorktreesReport {
    WorktreesReport {
        homes: Vec::new(),
        replicas: vec![ReportedReplica {
            worktree: worktree(id),
            home: member(home),
        }],
    }
}

/// The machines the report has report again.
fn reported(db: &mut Connection, name: &str, report: &WorktreesReport) -> Vec<String> {
    let tx = crate::test_support::write(db).unwrap();
    let stale = replace(&tx, &member(name), report);
    tx.commit().unwrap();
    stale.iter().map(ToString::to_string).collect()
}

fn answer(db: &mut Connection, name: &str) -> WorktreeNumbering {
    let tx = crate::test_support::write(db).unwrap();
    numbering_of(&tx.state(), &member(name))
}

fn numbers(db: &mut Connection, name: &str) -> Vec<(String, u32)> {
    (answer(db, name).numbers.into_iter())
        .map(|numbered| (numbered.worktree.to_string(), numbered.number.get()))
        .collect()
}

fn found(db: &mut Connection, text: &str) -> Option<(String, String)> {
    let tx = crate::test_support::write(db).unwrap();
    let found = find(&tx.state(), &text.parse().unwrap())?;
    Some((found.member.to_string(), found.worktree.to_string()))
}

#[test]
fn a_joining_machine_s_clashing_worktrees_take_new_numbers() {
    let mut db = database();
    reported(&mut db, "desk", &homes_report(&[("a", 1), ("b", 2)]));
    reported(&mut db, "laptop", &homes_report(&[("c", 1), ("d", 9)]));

    assert_eq!(numbers(&mut db, "desk"), [("a".into(), 1), ("b".into(), 2)]);
    assert_eq!(
        numbers(&mut db, "laptop"),
        [("c".into(), 6), ("d".into(), 9)]
    );
    assert_eq!(
        found(&mut db, "w6"),
        Some(("laptop".into(), "c".into())),
        "desk keeps 3 to 5 for its next worktrees"
    );
    assert_eq!(found(&mut db, "a"), Some(("desk".into(), "a".into())));
    assert_eq!(found(&mut db, "w7"), None);
}

#[test]
fn a_replica_takes_its_home_s_number() {
    let mut db = database();
    reported(&mut db, "desk", &homes_report(&[("a", 1)]));
    let stale = reported(&mut db, "laptop", &replica_report("a", "desk"));

    assert_eq!(stale, [""; 0]);
    let answer = answer(&mut db, "laptop");
    assert!(answer.homeless.is_empty());
    assert_eq!(numbers(&mut db, "laptop"), [("a".into(), 1)]);
    assert_eq!(found(&mut db, "w1"), Some(("desk".into(), "a".into())));
}

#[test]
fn a_worktree_that_leaves_its_home_leaves_its_replicas_homeless() {
    let mut db = database();
    reported(&mut db, "desk", &homes_report(&[("a", 1), ("b", 2)]));
    reported(&mut db, "laptop", &replica_report("a", "desk"));

    let kept = reported(&mut db, "desk", &homes_report(&[("a", 1)]));
    assert_eq!(kept, [""; 0], "the replicated worktree stays");
    let stale = reported(&mut db, "desk", &homes_report(&[("b", 2)]));

    assert_eq!(stale, ["laptop"]);
    assert_eq!(answer(&mut db, "laptop").homeless, [worktree("a")]);
}

#[test]
fn a_removed_worktree_keeps_its_number_and_leaves_its_replicas_homeless() {
    let mut db = database();
    let mut removed = homes_report(&[("a", 1)]);
    reported(&mut db, "desk", &removed);
    reported(&mut db, "laptop", &replica_report("a", "desk"));
    removed.homes[0].removed = true;
    let stale = reported(&mut db, "desk", &removed);

    assert_eq!(stale, ["laptop"]);
    assert_eq!(answer(&mut db, "laptop").homeless, [worktree("a")]);
    assert_eq!(numbers(&mut db, "desk"), [("a".into(), 1)]);
    assert_eq!(found(&mut db, "w1"), None);
}

#[test]
fn a_moved_worktree_leaves_the_replicas_of_its_old_home_homeless() {
    let mut db = database();
    reported(&mut db, "desk", &homes_report(&[("a", 1)]));
    reported(&mut db, "laptop", &replica_report("a", "desk"));
    let arrived = reported(&mut db, "server", &homes_report(&[("a", 1)]));
    let left = reported(&mut db, "desk", &homes_report(&[]));

    assert_eq!((arrived, left), (vec![], vec!["laptop".to_owned()]));
    assert_eq!(answer(&mut db, "laptop").homeless, [worktree("a")]);
    assert_eq!(found(&mut db, "w1"), Some(("server".into(), "a".into())));
}

#[test]
fn a_replica_of_a_machine_the_hub_has_not_heard_from_stays() {
    let mut db = database();
    reported(&mut db, "laptop", &replica_report("a", "desk"));
    assert!(answer(&mut db, "laptop").homeless.is_empty());
    reported(&mut db, "desk", &homes_report(&[("a", 1)]));
    let tx = crate::test_support::write(&mut db).unwrap();
    forget(&tx, &member("desk"));
    tx.commit().unwrap();
    assert!(answer(&mut db, "laptop").homeless.is_empty());
}
