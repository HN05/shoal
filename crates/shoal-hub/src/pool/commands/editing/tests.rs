use super::*;
use crate::pool::{
    commands::{
        Command,
        tests::{answer, hub},
    },
    records,
};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::repository::OriginKey;
use shoal_protocol::{
    hub::directory::{Claimed, RepositoryOrigin},
    priority::Priority,
    protocol::Body,
    test_support::pooled_task,
    time::UnixTime,
};

const FIRST: &str = "https://forge.example/team/app/issues/4626";
const NEXT: &str = "https://forge.example/team/app/issues/4630";

fn start() -> PooledTask {
    let mut task = pooled_task("target", 119, "desk", (None, 10));
    task.repository = Some(RepositoryOrigin {
        name: "app".into(),
        url: Some("https://forge.example/team/app.git".into()),
        origin: Some(OriginKey::of("forge.example/team/app")),
    });
    let PooledWork::Start { launch, .. } = &mut task.work else {
        unreachable!()
    };
    launch.blockers.push(FIRST.into());
    launch.base = Some("next".into());
    task
}

fn replacement() -> SpaceChange {
    SpaceChange {
        labels: Default::default(),
        add_blocker: vec![NEXT.into(), NEXT.into()],
        remove_blocker: vec![FIRST.into(), FIRST.into()],
        reason: Some("Waiting for the API".into()),
        name: Some("New name".into()),
        priority: Some(Priority::URGENT),
        agent_settings: Default::default(),
    }
}

#[test]
fn a_replacement_survives_a_lost_grant_reply_and_excludes_a_racing_edit() {
    let mut db = crate::test_support::with_machines(&["desk", "laptop"]);
    let tx = crate::test_support::write(&mut db).unwrap();
    let task = start();
    let now = UnixTime::from_seconds(20);
    let laptop = MemberId::from("laptop".to_owned());
    records::put(&tx, &hub().id, &task, now).unwrap();
    let before = tx.state();
    let set = |change| answer(&tx, &hub(), &task.space, Command::Set(change));
    set(replacement()).unwrap();
    assert_eq!(
        records::entry_of(&before, &task.space)
            .unwrap()
            .task
            .blocker_revision(),
        0
    );
    assert!(
        records::claim_at(&tx, &task.space, (&laptop, None), 0, now)
            .unwrap()
            .is_none()
    );
    let granted = records::claim_at(&tx, &task.space, (&laptop, None), 1, now)
        .unwrap()
        .unwrap();
    let edit = SpaceChange {
        remove_blocker: vec![NEXT.into()],
        ..Default::default()
    };
    assert!(set(edit).is_err());
    records::put(&tx, &hub().id, &task, now).unwrap();
    let recovered = records::granted(&tx.state(), &laptop).remove(0).task;
    assert_eq!(
        serde_json::to_value(&granted).unwrap(),
        serde_json::to_value(&recovered).unwrap()
    );
    assert_eq!(recovered.space, task.space);
    assert_eq!(recovered.number, task.number);
    assert_eq!(recovered.parent, task.parent);
    assert_eq!(recovered.name.as_str(), "New name");
    assert_eq!(recovered.priority, Some(Priority::URGENT));
    let PooledWork::Start { launch, edits, .. } = recovered.work else {
        unreachable!()
    };
    assert_eq!(launch.blockers, [NEXT]);
    assert_eq!(launch.base.as_deref(), Some("next"));
    assert_eq!(edits.reasons[NEXT], "Waiting for the API");
    assert_eq!(edits.ignored_dependencies, [FIRST.to_owned()].into());
}

#[test]
fn invalid_blockers_leave_the_whole_start_unchanged() {
    let mut db = crate::test_support::with_machines(&["desk"]);
    let tx = crate::test_support::write(&mut db).unwrap();
    let task = start();
    records::put(&tx, &hub().id, &task, UnixTime::EPOCH).unwrap();
    for (add, remove) in [
        ("s119", FIRST),
        ("s404", FIRST),
        (NEXT, "https://forge.example/team/app/issues/777"),
    ] {
        let change = SpaceChange {
            add_blocker: vec![add.into()],
            remove_blocker: vec![remove.into()],
            ..replacement()
        };
        let result = answer(&tx, &hub(), &task.space, Command::Set(change));
        assert!(result.is_err(), "{result:?}");
        let after = records::entry_of(&tx.state(), &task.space).unwrap().task;
        assert_eq!(
            serde_json::to_value(&after).unwrap(),
            serde_json::to_value(&task).unwrap()
        );
    }
}

#[test]
fn a_stopped_start_can_drop_its_last_blocker_without_resuming() {
    let mut db = crate::test_support::with_machines(&["desk"]);
    let tx = crate::test_support::write(&mut db).unwrap();
    let task = start();
    records::put(&tx, &hub().id, &task, UnixTime::EPOCH).unwrap();
    let run = |command| answer(&tx, &hub(), &task.space, command).unwrap();
    run(Command::Stop);
    run(Command::Set(SpaceChange {
        remove_blocker: vec![FIRST.into()],
        ..Default::default()
    }));
    let bid =
        || records::claim_at(&tx, &task.space, (&hub().id, None), 1, UnixTime::EPOCH).unwrap();
    assert!(bid().is_none());
    run(Command::Resume);
    let PooledWork::Start { launch, .. } = bid().unwrap().work else {
        unreachable!()
    };
    assert!(launch.blockers.is_empty(), "{:?}", launch.blockers);
}

#[test]
fn a_chat_can_wait_for_remote_pooled_and_unreported_spaces_by_id() {
    let mut directory = Directory::default();
    let desk = MemberId::from("desk".to_owned());
    let laptop = MemberId::from("laptop".to_owned());
    let listed = |number, machine| {
        let task = pooled_task(SpaceId::generate().as_str(), number, "desk", (None, 10));
        task.listed(machine, UnixTime::EPOCH)
    };
    let mut remote = listed(1, &laptop);
    remote.space.pooled = false;
    let pooled = listed(2, &desk);
    let claimed = Claimed {
        space: SpaceId::generate(),
        machine: laptop,
        number: Some(3.into()),
    };
    let expected = [&remote.space.id, &pooled.space.id, &claimed.space].map(ToString::to_string);
    directory.spaces.push(remote);
    directory.pooled.push(pooled);
    directory.claimed.push(claimed);
    let mut task = start();
    let PooledWork::Start { launch, .. } = &mut task.work else {
        unreachable!()
    };
    launch.mode = Some("chat".into());
    let change = SpaceChange {
        labels: Default::default(),
        add_blocker: vec!["s1".into(), "s2".into(), "s3".into()],
        ..replacement()
    };
    let updated = apply(task, change, &directory).unwrap();
    let PooledWork::Start { launch, .. } = &updated.work else {
        unreachable!()
    };
    assert_eq!(launch.blockers, expected);
    assert!(updated.follows().is_none());
    let remove = SpaceChange {
        remove_blocker: expected.into(),
        ..Default::default()
    };
    let updated = apply(updated, remove, &Directory::default()).unwrap();
    let PooledWork::Start { launch, .. } = updated.work else {
        unreachable!()
    };
    assert!(launch.blockers.is_empty(), "{:?}", launch.blockers);
}

#[test]
fn repeated_additions_change_the_reason_without_duplicating_pr_or_ci_waits() {
    let change = |reason: &str| SpaceChange {
        labels: Default::default(),
        add_blocker: vec![
            "https://forge.example/team/app/pulls/17".into(),
            "https://forge.example/team/app/actions/runs/42".into(),
        ],
        reason: Some(reason.into()),
        ..Default::default()
    };
    let directory = Directory::default();
    let task = apply(start(), change("Old reason"), &directory).unwrap();
    let task = apply(task, change("New reason"), &directory).unwrap();
    let PooledWork::Start { launch, edits, .. } = task.work else {
        unreachable!()
    };
    assert_eq!(launch.blockers.len(), 3, "{:?}", launch.blockers);
    assert_eq!(launch.blockers[0], FIRST);
    assert_eq!(
        edits.reasons["https://forge.example/team/app/pulls/17"],
        "New reason"
    );
    assert_eq!(
        edits.reasons["https://forge.example/team/app/actions/runs/42"],
        "New reason"
    );
}

#[test]
fn status_and_progress_show_the_replacement_while_dependents_wait_on_the_same_space() {
    let mut db = crate::test_support::with_machines(&["desk"]);
    let tx = crate::test_support::write(&mut db).unwrap();
    let mut task = start();
    task.space = SpaceId::generate();
    let mut dependent = pooled_task("dependent", 120, "desk", (None, 20));
    let PooledWork::Start { launch, .. } = &mut dependent.work else {
        unreachable!()
    };
    launch.blockers.push(task.space.to_string());
    for start in [&task, &dependent] {
        records::put(&tx, &hub().id, start, UnixTime::EPOCH).unwrap();
    }
    let read = |space| {
        let Body::Progress(progress) = answer(&tx, &hub(), space, Command::Progress).unwrap()
        else {
            unreachable!()
        };
        progress.unwrap()
    };
    let before = read(&task.space);
    assert_eq!(before.blockers[0].target, FIRST);
    answer(&tx, &hub(), &task.space, Command::Set(replacement())).unwrap();
    let after = read(&task.space);
    assert_eq!(after.blockers.len(), 1, "{after:?}");
    assert_eq!(after.blockers[0].target, NEXT);
    assert_eq!(after.blockers[0].reason, "Waiting for the API");
    let Body::ReportedStatus(status) = answer(&tx, &hub(), &task.space, Command::Status).unwrap()
    else {
        unreachable!()
    };
    assert_eq!(status.space.space.progress, Some(after));
    assert_eq!(
        read(&dependent.space).blockers[0].target,
        task.space.as_str()
    );
}

#[test]
fn numbered_blockers_use_the_start_origin_even_with_an_assigned_issue() {
    let mut task = start();
    for (add, remove) in [(NEXT, "i4626"), ("pr3", FIRST)] {
        let edit = Command::Set(SpaceChange {
            add_blocker: vec![add.into()],
            remove_blocker: vec![remove.into()],
            ..Default::default()
        });
        let Some(crate::routing::Routed::BlockerRepository { space, origin }) =
            blocker_repository(&task, &edit).unwrap()
        else {
            panic!("missing repository for {add} and {remove}")
        };
        assert_eq!(space, task.space);
        assert_eq!(origin, "https://forge.example/team/app.git");
        task.issues.push(FIRST.parse().unwrap());
    }
    assert!(
        blocker_repository(&task, &Command::Set(replacement()))
            .unwrap()
            .is_none()
    );
}

#[test]
fn removing_a_pooled_start_keeps_its_id_until_explicit_release() {
    let mut db = crate::test_support::with_machines(&["desk"]);
    let tx = crate::test_support::write(&mut db).unwrap();
    let mut first = start();
    first.space = SpaceId::generate();
    let mut dependent = pooled_task("dependent", 120, "desk", (None, 20));
    let PooledWork::Start { launch, .. } = &mut dependent.work else {
        unreachable!()
    };
    launch.blockers.push(first.space.to_string());
    for task in [&first, &dependent] {
        records::put(&tx, &hub().id, task, UnixTime::EPOCH).unwrap();
    }
    let remove = Command::Remove {
        answer: super::super::Removed::Result,
        alone: true,
    };
    answer(&tx, &hub(), &first.space, remove).unwrap();
    let query = |command| answer(&tx, &hub(), &dependent.space, command).unwrap();
    let Body::Progress(Some(progress)) = query(Command::Progress) else {
        unreachable!()
    };
    let label = &progress.blockers[0].name;
    assert!(
        label.contains(&format!("shoal set s120 --remove-blocker {}", first.space)),
        "{label}"
    );
    let Body::ReportedStatus(status) = query(Command::Status) else {
        unreachable!()
    };
    assert_eq!(status.space.space.progress, Some(progress));
    query(Command::Set(SpaceChange {
        remove_blocker: vec![first.space.to_string()],
        ..Default::default()
    }));
    assert!(matches!(query(Command::Progress), Body::Progress(None)));
}
