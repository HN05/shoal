use shoal_core::config::permissions::{Acting, PermissionsConfig};
use shoal_core::test_support::repository;
use shoal_ids::member_ids::MemberId;
use shoal_protocol::model::SentReplica;

use super::*;
use crate::model::Workspace;
use crate::replicas::records::{StoredReplica, record_replica};
use crate::stand_in::{CONFIG, Fixture, machines::Desk};

async fn home() -> (Fixture, Workspace) {
    let manager = Fixture::supplying(CONFIG, |daemon| {
        daemon.alone();
        daemon.machines = Box::new(Desk);
    })
    .await;
    let checkout = repository(manager.root.path(), "repo");
    let repo = (manager.register_repository(checkout.to_str().unwrap().into(), None, None))
        .await
        .unwrap();
    let fix = (manager.create_workspace(&repo.id, "fix".into(), None, None, None))
        .await
        .unwrap();
    (manager, fix)
}

/// A space that reads every worktree and controls none but its own.
async fn reader(manager: &Fixture) -> Caller {
    let repo = manager.find_repository("repo").await.unwrap();
    let given = PermissionsConfig {
        read_any_space: Some(Acting::Direct),
        control_any_space: Some(Acting::Deny),
        ..Default::default()
    };
    Caller::of_space(manager.given_chat("reader", Some(&repo), given).await.id)
}

/// What the home answers the machine `desk`, which has the replica already.
async fn asked_by_desk(
    manager: &Fixture,
    worktree: &WorktreeId,
    access: AskedAccess,
    caller: &Caller,
) -> Result<SentReplica> {
    let asked = AskedReplica::OfWorktree {
        worktree: worktree.clone(),
        access,
    };
    let held = std::slice::from_ref(worktree);
    let desk = MemberId::from("desk".to_owned());
    (manager.spaces)
        .send_replica(&**manager, &asked, (&desk, held), caller)
        .await
}

/// Records `worktree` as a replica of one whose home is `desk`, in `state`.
async fn as_replica(manager: &Fixture, worktree: &WorktreeId, state: WorkspaceState) {
    let replica: StoredReplica = serde_json::from_value(serde_json::json!({
        "worktree_id": worktree, "home": "desk", "head": "a".repeat(40), "files": "b".repeat(40),
    }))
    .unwrap();
    let id = worktree.clone();
    (manager.store)
        .write(move |tx| {
            record_replica(tx, replica);
            crate::spaces::records::update_worktree(tx, &id, |row| row.state = state);
            Ok(())
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn the_home_gives_the_widest_access_the_caller_has() {
    let (manager, fix) = home().await;
    let worktree = &fix.repository.worktree.id;
    let reader = reader(&manager).await;

    let mut given = Vec::new();
    for caller in [Caller::root(), &reader] {
        let sent = asked_by_desk(&manager, worktree, AskedAccess::Widest, caller).await;
        given.push(sent.unwrap().access);
    }

    assert_eq!(given, [Access::Write, Access::Read]);
}

#[tokio::test]
async fn the_home_refuses_write_access_to_a_caller_that_only_reads() {
    let (manager, fix) = home().await;
    let worktree = &fix.repository.worktree.id;
    let reader = reader(&manager).await;
    let asked = |access, hold| AskedAccess::Exactly { access, hold };

    let reads = asked_by_desk(&manager, worktree, asked(Access::Read, false), &reader).await;
    let holds = asked_by_desk(&manager, worktree, asked(Access::Read, true), &reader).await;
    let writes = asked_by_desk(&manager, worktree, asked(Access::Write, false), &reader).await;

    assert_eq!(reads.unwrap().access, Access::Read);
    assert!(holds.is_err() && writes.is_err());
}

#[tokio::test]
async fn a_space_gets_access_to_a_replica_whose_setup_still_runs() {
    let (manager, fix) = home().await;
    let worktree = fix.repository.worktree.id.clone();
    let reader = reader(&manager).await;
    as_replica(&manager, &worktree, WorkspaceState::Preparing).await;
    let selector = WorktreeSelector::Id(worktree);

    let given = (manager.spaces)
        .give_worktree_access(
            &manager.daemon(),
            &reader.space_id,
            &selector,
            (Access::Read, None),
            &reader,
        )
        .await
        .unwrap();

    assert_eq!(given.accessor.id, reader.space_id);
    assert_eq!(given.accessor.access, Access::Read);
}

#[tokio::test]
async fn a_replica_whose_creation_failed_is_not_entered() {
    let (manager, fix) = home().await;
    let worktree = fix.repository.worktree.id.clone();
    as_replica(&manager, &worktree, WorkspaceState::Failed).await;
    let id = worktree.clone();
    (manager.store)
        .write(move |tx| {
            crate::spaces::records::update_worktree(tx, &id, |row| {
                row.checkout = StoredCheckout::Pending {
                    base: None,
                    git_dir: None,
                };
                row.record.error = Some("no space left".to_owned());
            });
            Ok(())
        })
        .await
        .unwrap();

    let entered = (manager.spaces)
        .enter_worktree(
            &manager.daemon(),
            Caller::root(),
            &WorktreeSelector::Id(worktree),
        )
        .await;

    let refusal = format!("{:#}", entered.unwrap_err());
    assert!(refusal.contains("was not made: no space left"), "{refusal}");
}

fn elsewhere(worktree: &WorktreeId) -> Elsewhere {
    Elsewhere {
        worktree: worktree.clone(),
        home: MemberId::from("desk".to_owned()),
        origin: None,
        replica: None,
    }
}

#[tokio::test]
async fn the_home_lets_a_caller_that_only_reads_start_a_reader_and_no_writer() {
    let (manager, fix) = home().await;
    let named = WorktreeSelector::Id(fix.repository.worktree.id.clone());
    let reader = reader(&manager).await;
    let check = |access| (manager.spaces).check_home_access(&*manager, &reader, &named, access);

    check(Access::Read).await.unwrap();
    assert!(check(Access::Write).await.is_err());
}

#[tokio::test]
async fn the_home_lets_a_start_elsewhere_write_a_worktree_a_space_here_works_in() {
    let (manager, fix) = home().await;
    let named = WorktreeSelector::Id(fix.repository.worktree.id.clone());
    let spaces = &manager.spaces;

    let elsewhere = spaces.check_home_access(&*manager, Caller::root(), &named, Access::Write);
    elsewhere.await.unwrap();
    let here = spaces.check_writes(&*manager, Caller::root(), &named).await;
    let refused = here.unwrap_err().to_string();
    assert!(refused.contains("one space working in it"), "{refused}");
}

#[tokio::test]
async fn a_worktree_whose_home_is_offline_is_refused_without_naming_the_machine() {
    let (manager, fix) = home().await;
    let reader = reader(&manager).await;
    let mut desk = Desk::member();
    desk.connected = false;
    let from = elsewhere(&fix.repository.worktree.id);

    let given =
        (manager.spaces).ensure_home_gives(&*manager, &reader, (&from, &desk), Access::Read);
    let refused = given.await.unwrap_err().to_string();

    assert!(refused.contains("not connected"), "{refused}");
    assert!(!refused.contains("desk"), "{refused}");
}
