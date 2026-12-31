use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::StartReads;
use crate::config::permissions::{Acting, PermissionsConfig};
use crate::lifecycle::Removal;
use crate::model::{Access, Space, Workspace, WorktreeAccess};
use crate::notifications::AlertKind;
use crate::removal::{InspectionPolicy, UnsavedWork};
use crate::scope::Caller;
use crate::stand_in::Fixture;
use crate::stand_in::machines::{Desk, DeskOnline};
use crate::stand_in::relay::{Telling, Told};
use shoal_core::test_support::repository;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::approvals::OutsideReach;
use shoal_protocol::model::WorktreeSelector;
use shoal_protocol::protocol::{Operation, SpaceMethod};
use shoal_protocol::reach::Question;
use shoal_protocol::space_names::SpaceSelector;
use shoal_selectors::Selector;

async fn spaces(manager: &Fixture) -> (Workspace, Workspace, Space) {
    let checkout = repository(manager.root.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let create =
        |name: &'static str| manager.create_workspace(&repo.id, name.into(), None, None, None);
    let (fix, docs) = (create("fix").await.unwrap(), create("docs").await.unwrap());
    let chat = manager.chat("talk", "chat", Some(&repo), None).await;
    (fix, docs, chat)
}

fn selector(workspace: &Workspace) -> SpaceSelector {
    SpaceSelector::id(&workspace.id)
}

async fn read_names(manager: &Fixture, id: &SpaceId) -> Vec<String> {
    let space = manager.spaces.space_by_id(id).await.unwrap();
    (space.accesses.iter())
        .filter(|access| access.access == Access::Read)
        .map(WorktreeAccess::name)
        .collect()
}

async fn remove(manager: &Fixture, workspace: &Workspace) {
    let unsaved = UnsavedWork::default();
    let removal = Removal::Manual {
        unsaved: &unsaved,
        inspection: InspectionPolicy::GitOnly,
        taking: None,
        for_repository: None,
        moved: None,
        lives_on: false,
    };
    (manager
        .spaces
        .remove(&**manager, &selector(workspace), removal))
    .await
    .unwrap();
}

#[tokio::test]
async fn a_space_reads_each_worktree_it_names_with_its_path() {
    let manager = Fixture::new().await;
    let (fix, docs, chat) = spaces(&manager).await;
    let read = manager
        .spaces
        .read(&*manager, &chat.id, &[selector(&fix), selector(&docs)])
        .await
        .unwrap();
    let read: Vec<_> = (read.iter())
        .map(|read| (read.name(), read.worktree.path.clone()))
        .collect();
    assert_eq!(
        read,
        [
            ("fix".into(), fix.path.clone()),
            ("docs".into(), docs.path.clone())
        ]
    );
    (manager.spaces.read(&*manager, &chat.id, &[selector(&fix)]))
        .await
        .unwrap();
    assert_eq!(read_names(&manager, &chat.id).await, ["fix", "docs"]);
    let worktree = &fix.repository.worktree.id;
    let readers = manager.spaces.readers(worktree).await.unwrap();
    assert_eq!(readers.len(), 1);
    assert_eq!(readers[0].id, chat.id);
}

#[tokio::test]
async fn a_space_reads_neither_itself_nor_a_space_without_a_worktree() {
    let manager = Fixture::new().await;
    let (fix, _, chat) = spaces(&manager).await;
    let own = [selector(&fix)];
    let error = manager
        .spaces
        .read(&*manager, &fix.id, &own)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("writes the worktree"), "{error}");
    let chat_read = [SpaceSelector::id(&chat.id)];
    let read = manager.spaces.read(&*manager, &fix.id, &chat_read);
    assert!(read.await.is_err());
    assert!(read_names(&manager, &fix.id).await.is_empty());
}

#[tokio::test]
async fn removing_a_read_workspace_ends_its_reading_tells_the_reader_and_keeps_it() {
    let manager = Fixture::new().await;
    let (fix, docs, chat) = spaces(&manager).await;
    let both = [selector(&fix), selector(&docs)];
    (manager.spaces.read(&*manager, &chat.id, &both))
        .await
        .unwrap();
    remove(&manager, &fix).await;
    assert_eq!(read_names(&manager, &chat.id).await, ["docs"]);
    let state = manager.store.state();
    let told = shoal_daemon_base::alerts::unread_of(&state, Some(&chat.id));
    let kinds: Vec<AlertKind> = (told.into_iter())
        .map(|alert| alert.resent().kind)
        .collect();
    assert_eq!(kinds, [AlertKind::ReadEnded]);
}

fn of_spaces<const N: usize>(spaces: [SpaceSelector; N]) -> StartReads {
    StartReads {
        spaces: spaces.into(),
        ..Default::default()
    }
}

#[tokio::test]
async fn a_recorded_start_reads_what_is_left_and_warns_of_a_worktree_gone_since() {
    let manager = Fixture::new().await;
    let (fix, docs, chat) = spaces(&manager).await;
    remove(&manager, &fix).await;
    let both = of_spaces([selector(&fix), selector(&docs)]);
    let daemon = manager.daemon();
    let reading = manager
        .spaces
        .read_for_start(&daemon, &chat.id, &both, Caller::root());
    let (read, warnings) = reading.await;
    let read: Vec<_> = read.unwrap().iter().map(WorktreeAccess::name).collect();
    assert_eq!(read, ["docs"]);
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains(fix.id.as_str()), "{}", warnings[0]);
}

#[tokio::test]
async fn a_start_s_checked_reads_name_each_worktree_by_its_id() {
    let manager = Fixture::new().await;
    let (fix, ..) = spaces(&manager).await;
    let by_number = SpaceSelector::parse(&Selector::from(fix.number).to_string()).unwrap();
    let checked = (manager
        .spaces
        .check_reads(&*manager, Caller::root(), &of_spaces([by_number])))
    .await
    .unwrap();
    assert_eq!(checked, of_spaces([selector(&fix)]));
}

async fn outside_read(value: Acting) -> anyhow::Result<StartReads> {
    let manager = Fixture::new().await;
    let (fix, ..) = spaces(&manager).await;
    let repo = manager.find_repository("repo").await.unwrap();
    let given = PermissionsConfig {
        read_any_space: Some(value),
        control_any_space: Some(Acting::Deny),
        ..Default::default()
    };
    let reader = manager.given_chat("reader", Some(&repo), given).await;
    let caller = Caller::of_space(reader.id);
    (manager
        .spaces
        .check_reads(&*manager, &caller, &of_spaces([selector(&fix)])))
    .await
}

#[tokio::test]
async fn a_space_reads_a_worktree_outside_its_subtree_where_read_any_space_is_direct() {
    assert!(outside_read(Acting::Direct).await.is_ok());
}

#[tokio::test]
async fn read_any_space_of_deny_keeps_a_space_s_reads_to_its_subtree() {
    let refused = outside_read(Acting::Deny).await.unwrap_err();
    assert!(
        refused.downcast_ref::<OutsideReach>().is_none(),
        "{refused:#}"
    );
}

#[tokio::test]
async fn read_any_space_of_propose_asks_to_read_a_worktree_outside_the_subtree() {
    let refused = outside_read(Acting::Propose).await.unwrap_err();
    let outside = refused.downcast_ref::<OutsideReach>();
    let questions = outside.map(|outside| (outside.asking.iter()).map(|asking| asking.question));
    assert_eq!(questions.map(Vec::from_iter), Some(vec![Question::Read]));
}

fn of_worktrees(worktrees: &[&Workspace]) -> StartReads {
    let id =
        |workspace: &&Workspace| WorktreeSelector::Id(workspace.repository.worktree.id.clone());
    StartReads {
        worktrees: worktrees.iter().map(id).collect(),
        ..Default::default()
    }
}

#[tokio::test]
async fn a_start_that_reads_a_worktree_its_space_writes_is_refused() {
    let manager = Fixture::new().await;
    let (fix, ..) = spaces(&manager).await;
    let (daemon, own) = (manager.daemon(), of_worktrees(&[&fix]));

    let read = (manager.spaces).read_all(&daemon, &fix.id, &own, Caller::root());
    let refused = read.await.unwrap_err().to_string();

    assert!(refused.contains("writes"), "{refused}");
    let state = manager.store.state();
    let worktree = &fix.repository.worktree.id;
    let access = crate::accesses::records::access(&state, &fix.id, worktree);
    assert_eq!(access, Some(Access::Write));
}

#[tokio::test]
async fn a_start_that_reads_a_worktree_keeps_the_hold_its_space_has() {
    let manager = Fixture::new().await;
    let (fix, _, chat) = spaces(&manager).await;
    let worktree = fix.repository.worktree.id.clone();
    let (daemon, held) = (manager.daemon(), of_worktrees(&[&fix]));
    let hold = Some(crate::model::WorktreeHold::default());
    (manager.spaces)
        .set_worktree_access(&*manager, &chat.id, &worktree, Access::Read, hold)
        .await
        .unwrap();

    (manager.spaces)
        .read_all(&daemon, &chat.id, &held, Caller::root())
        .await
        .unwrap();

    let accesses = crate::accesses::records::accessors(&manager.store.state(), &worktree);
    let own = accesses.iter().find(|access| access.space == chat.id);
    assert!(own.is_some_and(|own| own.hold), "{accesses:?}");
}

#[tokio::test]
async fn a_start_that_reads_a_space_on_a_machine_not_connected_is_refused_before_it_starts() {
    let manager = Fixture::supplying(crate::stand_in::CONFIG, |daemon| {
        daemon.alone();
        let desk = shoal_protocol::hub::Member::unlisted("desk".to_owned().into());
        daemon.hub = Box::new(crate::stand_in::hub::ListedOn(desk));
    })
    .await;
    let elsewhere = SpaceSelector::id(&SpaceId::from("s9".to_owned()));

    let refused = (manager.spaces)
        .check_reads(&*manager, Caller::root(), &of_spaces([elsewhere]))
        .await
        .unwrap_err();

    let message = format!("{refused:#}");
    assert!(
        message.contains("runs on machine desk, which is not connected"),
        "{message}"
    );
    let reason = crate::refusal::Reason::of(&refused);
    assert_eq!(reason, Some(crate::refusal::Reason::DroppedOut));
}

#[tokio::test]
async fn a_start_reads_a_worktree_elsewhere_only_once_its_home_gives_read_access() {
    let (told, refusing) = (Told::default(), Arc::new(AtomicBool::new(true)));
    let relay = (told.clone(), refusing.clone());
    let manager = Fixture::supplying(crate::stand_in::CONFIG, move |daemon| {
        daemon.alone();
        daemon.machines = Box::new(DeskOnline);
        daemon.relay = Box::new(Telling {
            told: relay.0.clone(),
            offline: relay.1.clone(),
        });
    })
    .await;
    let (fix, ..) = spaces(&manager).await;
    Desk::replica(&manager, &fix.repository.worktree.id).await;
    let repo = manager.find_repository("repo").await.unwrap();
    // Only the home may give this caller access to the replica.
    let given = PermissionsConfig {
        read_any_space: Some(Acting::Deny),
        control_any_space: Some(Acting::Deny),
        ..Default::default()
    };
    let outsider = Caller::of_space(manager.given_chat("outsider", Some(&repo), given).await.id);
    let reads = of_worktrees(&[&fix]);
    let check = || (manager.spaces).check_reads(&*manager, &outsider, &reads);

    let refused = check().await;
    refusing.store(false, Ordering::SeqCst);
    let given = check().await;

    assert!(refused.is_err(), "{refused:?}");
    given.unwrap();
    let told = told.lock().unwrap();
    let asked = |(machine, operation): &(String, Operation)| {
        let access = match operation {
            Operation::Space(SpaceMethod::CheckWorktreeAccess { access, .. }) => Some(*access),
            _ => None,
        };
        (machine.clone(), access)
    };
    let asked: Vec<_> = told.iter().map(asked).collect();
    assert_eq!(asked, [("desk".to_owned(), Some(Access::Read))]);
}
