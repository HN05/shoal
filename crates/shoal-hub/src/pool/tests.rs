use rusqlite::Connection;
use shoal_ids::member_ids::MemberId;
use shoal_protocol::{
    hub::pool::{PooledTask, PooledWork},
    launches::SpaceChoice,
    space_names::SpaceSelector,
    test_support::pooled_task,
};

use super::{
    claims,
    commands::{Command, tests::answer},
    decide::{self, Record},
    records::{claim, confirm, entries, granted, put, unrecorded},
};
use crate::{daemon::PooledStart, time::UnixTime};

fn database() -> Connection {
    crate::test_support::with_machines(&["laptop", "server", "desk"])
}

fn member(id: &str) -> MemberId {
    id.to_owned().into()
}

fn at(seconds: i64) -> UnixTime {
    UnixTime::from_seconds(seconds)
}

fn task() -> PooledTask {
    pooled_task("pooled", 7, "laptop", (None, 10))
}

fn hub() -> shoal_protocol::hub::Member {
    serde_json::from_value(serde_json::json!({
        "id": "desk", "number": 1, "kind": "machine", "name": "desk", "version": null,
        "joined_at": 1, "last_seen": null, "connected": true, "hub": true,
    }))
    .unwrap()
}

#[test]
fn a_former_caller_has_nothing_of_the_start_to_run_again() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    put(&tx, &member("laptop"), &task(), at(10)).unwrap();
    let claimed = claim(&tx, &task().space, &member("server"), at(20)).unwrap();
    claims::claim(&tx, &claimed.unwrap().space, claims::Work::Start);
    confirm(&tx, &task().space, &member("server"), true).unwrap();
    assert!(
        entries(&tx.state()).is_empty(),
        "the claimer records it now"
    );
    assert!(granted(&tx.state(), &member("laptop")).is_empty());
}

#[test]
fn a_grant_a_crash_left_unrecorded_is_recorded_on_restart() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    put(&tx, &member("laptop"), &task(), at(10)).unwrap();
    claim(&tx, &task().space, &member("server"), at(20)).unwrap();
    let grants = granted(&tx.state(), &member("server"));
    assert_eq!(
        grants.len(),
        1,
        "the hub keeps the grant until it is confirmed"
    );
    let claimed = claims::Step::Claimed;
    assert_eq!(decide::record(claimed, None), Record::Run);
    assert_eq!(
        decide::record(claimed, Some(PooledStart::Unqueued)),
        Record::Again
    );
    assert_eq!(
        decide::record(claimed, Some(PooledStart::Queued)),
        Record::Recorded
    );
    confirm(&tx, &task().space, &member("server"), true).unwrap();
    assert!(entries(&tx.state()).is_empty());
}

#[test]
fn a_claim_carries_the_edited_name_and_priority() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    put(&tx, &member("laptop"), &task(), at(10)).unwrap();
    let priority = Some(shoal_protocol::priority::Priority::URGENT);
    let change = shoal_protocol::protocol::SpaceChange {
        name: Some("renamed".into()),
        priority,
        ..Default::default()
    };
    answer(&tx, &hub(), &task().space, Command::Set(change)).unwrap();
    let claimed = claim(&tx, &task().space, &member("server"), at(20)).unwrap();
    let claimed = claimed.unwrap();
    assert_eq!(claimed.priority, priority);
    let PooledWork::Start { launch, .. } = claimed.work else {
        panic!("the pooled task is a start");
    };
    assert_eq!(launch.name.unwrap().as_str(), "renamed");
    assert_eq!(launch.priority, priority);
}

#[test]
fn a_space_is_unsettled_while_its_claim_may_remove_it() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    claims::claim(&tx, &task().space, claims::Work::Start);
    let steps = [
        (claims::Step::Claimed, true),
        (claims::Step::Recorded, false),
    ];
    for (step, unsettled) in steps {
        claims::set(&tx, &task().space, step);
        assert_eq!(
            super::claimed_space_unsettled(&tx.state(), &task().space),
            unsettled,
            "{step:?}"
        );
    }
}

#[test]
fn a_space_its_claimer_reported_is_the_claimer_s_before_it_confirms() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    put(&tx, &member("laptop"), &task(), at(10)).unwrap();
    claim(&tx, &task().space, &member("server"), at(20)).unwrap();
    assert_eq!(unrecorded(&tx.state()).len(), 1, "unreported, it is pooled");
    let reported = serde_json::json!({"name": "pooled", "status": "queued", "parent": shoal_ids::space_ids::SpaceId::ROOT, "reported_at": 30});
    crate::test_support::record_listed_space(&tx, "server", ("pooled", 7), &reported).unwrap();
    assert!(unrecorded(&tx.state()).is_empty());
    assert_eq!(entries(&tx.state()).len(), 1, "the hub holds the row");
}

/// A pooled copy of the space `source`, which it names by ID.
fn copying(source: &str) -> PooledTask {
    let mut copying = task();
    if let PooledWork::Start { launch, .. } = &mut copying.work {
        let source = SpaceSelector::id(&source.to_owned().into());
        launch.copy = Some(SpaceChoice::Space(source));
    }
    copying
}

/// The hub offered a copy to the server, where its source ran, and the
/// source then moved to the desk: the claim goes to the desk alone.
#[test]
fn a_copy_is_granted_only_to_the_machine_that_runs_its_source_as_it_is_claimed() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    put(&tx, &member("laptop"), &copying("source"), at(10)).unwrap();
    let reported = serde_json::json!({"name": "source", "status": "queued", "parent": shoal_ids::space_ids::SpaceId::ROOT, "reported_at": 30});
    crate::test_support::record_listed_space(&tx, "desk", ("source", 3), &reported).unwrap();
    let space = &task().space;
    assert!(
        (claim(&tx, space, &member("server"), at(20)).unwrap()).is_none(),
        "the source runs on the desk"
    );
    assert!(
        (claim(&tx, space, &member("desk"), at(20)).unwrap()).is_some(),
        "the desk runs the source"
    );
}

/// The source's own grant was confirmed to the desk, which has not
/// reported it yet: neither the pool nor the directory lists it, but the
/// desk's claim of it does.
#[test]
fn a_copy_is_granted_to_the_machine_that_claimed_its_source_before_its_first_report() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    put(&tx, &member("laptop"), &copying("source"), at(10)).unwrap();
    let source = "source".to_owned().into();
    crate::directory::claim_space(&tx, &member("desk"), &source).unwrap();
    let space = &task().space;
    assert!(
        (claim(&tx, space, &member("server"), at(20)).unwrap()).is_none(),
        "the desk claimed the source"
    );
    assert!(
        (claim(&tx, space, &member("desk"), at(20)).unwrap()).is_some(),
        "the desk claimed the source"
    );
}

/// Which of the directory's lists `state` places the space `id` in: on a
/// machine, in the pool or claimed.
fn placed(state: &shoal_store::State, id: &str) -> Vec<&'static str> {
    let directory = crate::directory::directory_in(state, &member("desk"));
    let lists = [
        (
            "spaces",
            directory
                .spaces
                .iter()
                .any(|listed| listed.space.id.as_str() == id),
        ),
        (
            "pooled",
            directory
                .pooled
                .iter()
                .any(|listed| listed.space.id.as_str() == id),
        ),
        (
            "claimed",
            directory
                .claimed
                .iter()
                .any(|claimed| claimed.space.as_str() == id),
        ),
    ];
    (lists.into_iter())
        .filter_map(|(list, holds)| holds.then_some(list))
        .collect()
}

#[test]
fn the_directory_places_a_pooled_space_at_every_step_to_its_first_report() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    let id = task().space;
    put(&tx, &member("laptop"), &task(), at(10)).unwrap();
    assert_eq!(placed(&tx.state(), id.as_str()), ["pooled"]);
    claim(&tx, &id, &member("server"), at(20)).unwrap();
    assert_eq!(placed(&tx.state(), id.as_str()), ["pooled", "claimed"]);
    confirm(&tx, &id, &member("server"), true).unwrap();
    assert_eq!(placed(&tx.state(), id.as_str()), ["claimed"]);
    let reported = serde_json::json!({"name": "pooled", "status": "queued", "parent": shoal_ids::space_ids::SpaceId::ROOT, "reported_at": 30});
    crate::test_support::record_listed_space(&tx, "server", ("pooled", 7), &reported).unwrap();
    assert_eq!(placed(&tx.state(), id.as_str()), ["spaces"]);
}

#[tokio::test]
async fn an_unreadable_task_is_logged_once_however_often_the_pool_is_read() -> anyhow::Result<()> {
    let root = tempfile::tempdir()?;
    let config = shoal_core::config::Config::from_toml("[machine.hub]\nenabled = true\n")?;
    let hub = crate::stand_in::hub(&root, config).await;
    let own = hub.own_member().await?;
    let sender = own.clone();
    (hub.store)
        .write(move |tx| {
            put(tx, &sender, &task(), at(10))?;
            claim(tx, &task().space, &sender, at(20))?;
            super::records::keep_as_release(tx, &task().space, "0.1.0");
            Ok(())
        })
        .await?;
    let log = root.path().join("hub.log");
    let _capture = shoal_daemon_base::log::capture(std::fs::File::create(&log)?);
    let daemon: std::sync::Arc<dyn crate::daemon::Daemon> =
        std::sync::Arc::new(crate::stand_in::StandIn::default());
    // Tending waits here once it has started, so only the reads below repeat.
    let _turn = hub.pool_turn.lock().await;
    let reads = async {
        for _ in 0..3 {
            assert!(hub.local_pool_entries().await?.is_empty());
            assert!(hub.granted_to(&own).await?.is_empty());
            let state = hub.store.state();
            assert!(super::records::entry_of(&state, &task().space).is_none());
        }
        anyhow::Ok(())
    };
    tokio::select! {
        biased;
        () = hub.keep_tending_pool(&daemon) => anyhow::bail!("the pool is no longer tended"),
        read = reads => read?,
    }
    let logged = std::fs::read_to_string(&log)?;
    let lines = logged.matches("left out the pooled task of space pooled: Shoal 0.1.0 wrote it");
    assert_eq!(lines.count(), 1, "{logged}");
    Ok(())
}
