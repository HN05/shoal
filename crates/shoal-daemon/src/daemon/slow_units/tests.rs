use std::{sync::Arc, time::Duration};

use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    hub::routing::VouchedSpace,
    profile::Tally,
    slow_units::{SlowUnit, UnitKind},
};

use crate::daemon::{Manager, scope::Caller, test_daemon::TestDaemon, workspace::NewWorkspace};

/// Keep a slow unit `subject` acting for `space` in `manager`'s record.
fn keep(manager: &Manager, subject: &str, space: Option<&SpaceId>) {
    let total = Duration::from_millis(500);
    let space = space.cloned();
    let unit = SlowUnit::new(
        UnitKind::Request,
        subject.into(),
        space,
        total,
        &Tally::default(),
    );
    manager.slow_record.keep(unit);
}

/// The subjects of `units` this test kept, newest first.
fn kept(units: &[SlowUnit]) -> Vec<&str> {
    (units.iter())
        .map(|unit| unit.subject.as_str())
        .filter(|subject| subject.starts_with("kept "))
        .collect()
}

/// The workspaces `mine` and `other`, with a slow unit kept for each and
/// one for no space.
async fn two_workspaces_with_slow_units(daemon: &TestDaemon) -> [SpaceId; 2] {
    let manager = &daemon.manager;
    let mut ids = Vec::new();
    for name in ["mine", "other"] {
        let created = manager.spaces.create_workspace_with(
            &**manager,
            &daemon.repository.id,
            name.into(),
            None,
            NewWorkspace::default(),
        );
        let id = created.await.unwrap().id;
        keep(manager, &format!("kept {name}"), Some(&id));
        ids.push(id);
    }
    keep(manager, "kept daemon", None);
    ids.try_into().unwrap()
}

/// A process of the space `id` that another machine vouches for, as a
/// request `--machine` forwards here carries it.
async fn vouched_for(manager: &Manager, id: &SpaceId) -> Caller {
    let permissions = (manager.coordination)
        .space_permissions(manager, id, None)
        .await
        .unwrap();
    let vouched = VouchedSpace {
        space: id.clone(),
        reads_every_space: false,
        controls_every_space: false,
        permissions,
        granted: None,
        read_only: false,
        priority: shoal_protocol::priority::Priority::NORMAL,
        agent: None,
        chat_modes: Vec::new(),
    };
    Caller {
        vouched: Some(Arc::new(vouched)),
        device: None,
        ..Caller::of_space(id.clone())
    }
}

#[tokio::test]
async fn a_scoped_caller_reads_its_scopes_slow_units_and_those_for_no_space() {
    let daemon = TestDaemon::start().await;
    let manager = &daemon.manager;
    let [mine, _] = two_workspaces_with_slow_units(&daemon).await;

    let caller = Caller::of_space(mine);
    let scoped = manager.slow_units(&caller, None, None).await.unwrap();
    let user = manager
        .slow_units(Caller::root(), None, None)
        .await
        .unwrap();

    assert_eq!(kept(&scoped), ["kept daemon", "kept mine"]);
    assert_eq!(kept(&user), ["kept daemon", "kept other", "kept mine"]);
}

#[tokio::test]
async fn a_caller_another_machine_vouches_for_reads_only_its_scopes_slow_units() {
    let daemon = TestDaemon::start().await;
    let manager = &daemon.manager;
    let [mine, _] = two_workspaces_with_slow_units(&daemon).await;

    let caller = vouched_for(manager, &mine).await;
    let forwarded = manager.slow_units(&caller, None, None).await.unwrap();

    assert_eq!(kept(&forwarded), ["kept daemon", "kept mine"]);
}
