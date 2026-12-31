use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use shoal_core::config::permissions::{Acting, PermissionsConfig};
use shoal_core::test_support::repository;
use shoal_ids::{member_ids::MemberId, worktree_ids::WorktreeId};
use shoal_protocol::launches::Launch;
use shoal_protocol::model::WorktreeSelector;
use shoal_protocol::placement::snapshot::{HeldCopy, Holding};
use shoal_protocol::space_names::SpaceSelector;

use crate::model::Workspace;
use crate::replicas::{Elsewhere, Whereabouts};
use crate::scope::Caller;
use crate::stand_in::machines::{Desk, DeskOnline};
use crate::stand_in::relay::{Telling, Told};
use crate::stand_in::{CONFIG, Fixture};

fn held(machine: &str, copy: HeldCopy) -> Holding {
    Holding {
        machine: MemberId::from(machine.to_owned()),
        copy,
    }
}

fn laptop() -> MemberId {
    MemberId::from("laptop".to_owned())
}

/// A workspace on the machine `laptop`, whose hub has `desk` connected.
async fn home(relay: Option<(Told, Arc<AtomicBool>)>) -> (Fixture, Workspace) {
    let manager = Fixture::supplying(CONFIG, move |daemon| {
        daemon.alone();
        daemon.machines = Box::new(DeskOnline);
        if let Some((told, offline)) = &relay {
            daemon.relay = Box::new(Telling {
                told: told.clone(),
                offline: offline.clone(),
            });
        }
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

async fn caller(manager: &Fixture, name: &str, reads: Acting) -> Caller {
    let repo = manager.find_repository("repo").await.unwrap();
    let given = PermissionsConfig {
        read_any_space: Some(reads),
        control_any_space: Some(Acting::Deny),
        ..Default::default()
    };
    Caller::of_space(manager.given_chat(name, Some(&repo), given).await.id)
}

fn reading_worktree(fix: &Workspace) -> Launch {
    Launch {
        read_worktrees: vec![WorktreeSelector::Id(fix.repository.worktree.id.clone())],
        ..Launch::default()
    }
}

fn reading_space(fix: &Workspace) -> Launch {
    Launch {
        reads: vec![SpaceSelector::Id(fix.id.clone())],
        ..Launch::default()
    }
}

async fn holding(manager: &Fixture, launch: &Launch, caller: &Caller) -> Vec<Holding> {
    (manager.spaces)
        .holding(&**manager, launch, caller, &laptop())
        .await
}

#[tokio::test]
async fn a_home_here_ranks_this_machine_for_a_caller_that_reads_it() {
    let (manager, fix) = home(None).await;
    let reader = caller(&manager, "reader", Acting::Direct).await;

    for caller in [Caller::root(), &reader] {
        for launch in [reading_worktree(&fix), reading_space(&fix)] {
            let holding = holding(&manager, &launch, caller).await;
            assert_eq!(holding, [held("laptop", HeldCopy::Home)], "{launch:?}");
        }
    }
}

#[tokio::test]
async fn a_caller_that_may_not_read_a_worktree_here_ranks_no_machine() {
    let (manager, fix) = home(None).await;
    let outsider = caller(&manager, "outsider", Acting::Deny).await;

    for launch in [reading_worktree(&fix), reading_space(&fix)] {
        let holding = holding(&manager, &launch, &outsider).await;
        assert_eq!(holding, [], "{launch:?}");
    }
}

#[tokio::test]
async fn a_replica_here_ranks_its_home_then_this_machine_for_a_caller_that_reads_it() {
    // The home gives no answer, so only the replica's access counts.
    let unanswered = Arc::new(AtomicBool::new(true));
    let (manager, fix) = home(Some((Told::default(), unanswered))).await;
    Desk::replica(&manager, &fix.repository.worktree.id).await;
    let outsider = caller(&manager, "outsider", Acting::Deny).await;
    let launch = reading_worktree(&fix);

    let reader = holding(&manager, &launch, Caller::root()).await;
    let refused = holding(&manager, &launch, &outsider).await;

    let ranked = [
        held("desk", HeldCopy::Home),
        held("laptop", HeldCopy::Replica),
    ];
    assert_eq!(reader, ranked);
    assert_eq!(refused, []);
}

#[tokio::test]
async fn a_home_elsewhere_ranks_only_once_the_home_gives_the_caller_read_access() {
    let told = Told::default();
    let offline = Arc::new(AtomicBool::new(false));
    let (manager, _) = home(Some((told.clone(), offline.clone()))).await;
    let worktree = WorktreeId::from("elsewhere".to_owned());
    let selector = WorktreeSelector::Id(worktree.clone());
    let located = || {
        let elsewhere = Elsewhere {
            worktree: worktree.clone(),
            home: DeskOnline::member().id,
            origin: None,
            replica: None,
        };
        (&selector, Whereabouts::Elsewhere(elsewhere))
    };
    let this = laptop();
    let ranked = |caller| (manager.spaces).holding_located(&*manager, located(), caller, &this);

    let given = ranked(Caller::root()).await;
    offline.store(true, Ordering::SeqCst);
    let unanswered = ranked(Caller::root()).await;

    assert_eq!(given, [held("desk", HeldCopy::Home)]);
    assert_eq!(told.lock().unwrap().len(), 1, "{told:?}");
    assert_eq!(unanswered, []);
}
