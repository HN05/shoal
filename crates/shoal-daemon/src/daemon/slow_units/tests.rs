use std::time::Duration;

use shoal_daemon_base::slow_record;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    profile::Tally,
    slow_units::{SlowUnit, UnitKind},
};

use crate::daemon::{scope::Caller, test_daemon::TestDaemon, workspace::NewWorkspace};

/// Keep a slow unit `subject` acting for `space` in the daemon's record.
fn keep(subject: &str, space: Option<&SpaceId>) {
    let total = Duration::from_millis(500);
    let space = space.cloned();
    let unit = SlowUnit::new(
        UnitKind::Request,
        subject.into(),
        space,
        total,
        &Tally::default(),
    );
    slow_record::keep(unit);
}

/// The subjects of `units` this test kept, newest first.
fn kept(units: &[SlowUnit]) -> Vec<&str> {
    (units.iter())
        .map(|unit| unit.subject.as_str())
        .filter(|subject| subject.starts_with("kept "))
        .collect()
}

#[tokio::test]
async fn a_scoped_caller_reads_its_scopes_slow_units_and_those_for_no_space() {
    let daemon = TestDaemon::start().await;
    let manager = &daemon.manager;
    let mut workspaces = Vec::new();
    for name in ["mine", "other"] {
        let created = manager.spaces.create_workspace_with(
            &**manager,
            &daemon.repository.id,
            name.into(),
            None,
            NewWorkspace::default(),
        );
        workspaces.push(created.await.unwrap());
    }
    let [mine, other] = &workspaces[..] else {
        unreachable!("two workspaces");
    };
    keep("kept mine", Some(&mine.id));
    keep("kept other", Some(&other.id));
    keep("kept daemon", None);

    let caller = Caller::of_space(mine.id.clone());
    let scoped = manager.slow_units(&caller, None, None).await.unwrap();
    let user = manager
        .slow_units(Caller::user(), None, None)
        .await
        .unwrap();

    assert_eq!(kept(&scoped), ["kept daemon", "kept mine"]);
    assert_eq!(kept(&user), ["kept daemon", "kept other", "kept mine"]);
}
