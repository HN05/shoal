use std::sync::Arc;

use shoal_protocol::change_log::{EntryQuery, Sequence};

use crate::{
    config::permissions::{Acting, PermissionKey, PermissionsConfig},
    daemon::{
        Manager,
        approvals::{Target, Undecided},
        scope::{Caller, Scoped},
        test_support::{chat, given_chat, manager},
    },
    protocol::DaemonMethod,
};

fn change_log() -> DaemonMethod {
    DaemonMethod::ChangeLog(EntryQuery {
        after: Sequence::START,
        space: None,
        class: None,
        limit: 10,
    })
}

/// Each request that reads the store, `shoal daemon dump` with each of its
/// outputs.
fn store_readings() -> [DaemonMethod; 3] {
    [
        change_log(),
        DaemonMethod::ChangeLogRecords,
        DaemonMethod::CopyStore {
            destination: "/tmp/copy.db".into(),
        },
    ]
}

/// The process of a worker chat whose given permissions hold `read_store`.
async fn reading_store(manager: &Arc<Manager>, read_store: Acting) -> Caller {
    let given = PermissionsConfig {
        read_store: Some(read_store),
        ..Default::default()
    };
    let space = given_chat(manager, "talk", "worker", None, None, given).await;
    Caller::of_space(space.id)
}

#[tokio::test]
async fn read_store_direct_lets_an_agent_read_the_store() {
    let (_temp, manager) = manager().await;
    let caller = reading_store(&manager, Acting::Direct).await;

    for mut method in store_readings() {
        method.scope(&manager, &caller).await.unwrap();
    }
}

#[tokio::test]
async fn a_worker_reads_the_store_without_asking_by_default() {
    let (_temp, manager) = manager().await;
    let space = given_chat(
        &manager,
        "talk",
        "worker",
        None,
        None,
        PermissionsConfig::default(),
    )
    .await;
    let caller = Caller::of_space(space.id);

    for mut method in store_readings() {
        method.scope(&manager, &caller).await.unwrap();
    }
}

#[tokio::test]
async fn read_store_propose_asks_to_read_the_store() {
    let (_temp, manager) = manager().await;
    let caller = reading_store(&manager, Acting::Propose).await;

    for mut method in store_readings() {
        let error = method.scope(&manager, &caller).await.unwrap_err();
        let Ok(Undecided(request)) = error.downcast::<Undecided>() else {
            panic!("expected an approval request for {method:?}");
        };
        assert_eq!(request.target, Target::Action(PermissionKey::ReadStore));
    }
}

#[tokio::test]
async fn read_store_deny_refuses_to_read_the_store_naming_the_permission() {
    let (_temp, manager) = manager().await;
    let caller = reading_store(&manager, Acting::Deny).await;

    for mut method in store_readings() {
        let refused = method.scope(&manager, &caller).await.unwrap_err();
        assert!(refused.to_string().contains("read_store"), "{refused:#}");
    }
}

#[tokio::test]
async fn the_user_reads_the_store() {
    let (_temp, manager) = manager().await;

    for mut method in store_readings() {
        method.scope(&manager, Caller::root()).await.unwrap();
    }
}

#[tokio::test]
async fn a_scoped_caller_reads_the_slow_record() {
    let (_temp, manager) = manager().await;
    let space = chat(&manager, "talk", "worker", None, None).await;
    let scoped = Caller::of_space(space.id.clone());
    let mut slow = DaemonMethod::SlowUnits {
        since: None,
        machine: None,
    };

    slow.scope(&manager, &scoped).await.unwrap();
}
