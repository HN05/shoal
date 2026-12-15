use shoal_ids::space_ids::SpaceNumber;
use shoal_protocol::hub::directory::{Claimed, SpacesAway};
use shoal_protocol::progress::Blocker;

use super::*;

/// Queue `name` blocked by `blockers`.
async fn add_blocked(fixture: &Fixture, name: &str, blockers: Vec<Blocker>) -> QueueEntry {
    let request = QueueRequest {
        blockers,
        ..request(fixture, name, false).await
    };
    let admission = fixture.agents.queue_add(&*fixture.daemon, request).await;
    let admission = admission.unwrap();
    assert!(!admitted(&admission), "{name} waits for its blockers");
    admission.entry.unwrap()
}

async fn entry(fixture: &Fixture, id: &QueueEntryId) -> QueueEntry {
    (fixture.agents.queue_entries(&*fixture.daemon))
        .await
        .unwrap()
        .into_iter()
        .find(|entry| &entry.id == id)
        .unwrap()
}

async fn space(fixture: &Fixture, name: &str) -> Blocker {
    Blocker::Space(queued(fixture, name).await)
}

#[tokio::test]
async fn a_launch_blocker_survives_removal_of_the_workspace_it_opens() {
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 1);
    let daemon = &*fixture.daemon;
    let opened = fixture.workspace("first").await;
    let first = fixture
        .agents
        .queue_add(daemon, launch_in(&opened, false))
        .await;
    let first = first.unwrap().entry.unwrap();
    let second = add_blocked(&fixture, "second", vec![space(&fixture, "first").await]).await;
    assert_eq!(second.blockers, ["first"]);

    (fixture.agents)
        .queue_attach(daemon, &first.id, &SpaceSelector::id(&opened.id))
        .await
        .unwrap();
    assert_eq!(entry(&fixture, &second.id).await.blockers, ["first"]);
    fixture.remove(&opened.id).await;
    dispatch(&fixture).await;
    assert!(!started(&second.id));
}

#[tokio::test]
async fn blockers_name_existing_work_other_than_the_launch() {
    let fixture = Fixture::new().await;
    fixture
        .configure("[machine]\nmax_heavy_agents = 1000\n[machine.overload.disk]\nenabled = false");
    let daemon = &*fixture.daemon;
    let repo = fixture.repository().await;
    // A selector names a space by a UUID.
    let workspace = async |name| {
        let id = SpaceId::generate();
        (fixture.workspace_with_id(&repo, id.as_str(), name)).await
    };
    let blockers = [
        space(&fixture, "missing").await,
        space(&fixture, "self").await,
    ];
    let own = workspace("self").await;
    for blocker in blockers {
        let request = QueueRequest {
            blockers: vec![blocker],
            ..launch_in(&own, false)
        };
        fixture.agents.queue_add(daemon, request).await.unwrap_err();
    }
    assert!(live(&fixture).await.is_empty());
    // The CLI checks them before any prompt.
    let repository = Some(own.repository_id());
    let check = async |name| {
        let blockers = vec![space(&fixture, name).await];
        fixture
            .agents
            .check_blockers(daemon, repository, blockers)
            .await
    };
    check("missing").await.unwrap_err();
    workspace("present").await;
    check("present").await.unwrap();
    // Starting now cannot wait for work that is not done.
    let request = QueueRequest {
        blockers: vec![space(&fixture, "present").await],
        ..request(&fixture, "now", true).await
    };
    fixture.agents.queue_add(daemon, request).await.unwrap_err();
}

#[tokio::test]
async fn a_missing_space_still_blocks_a_chat_without_a_repository() {
    let fixture = Fixture::new().await;
    let space = crate::state::BlockerKind::Space;
    let cleared = (fixture.agents)
        .cleared_locally(&*fixture.daemon, None, space, "removed-space-id")
        .await
        .unwrap();
    assert_eq!(cleared, None);
}

#[tokio::test]
async fn the_blockers_of_waiting_launches_are_read_with_the_workspace_each_opens() {
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 1);
    add(&fixture, "first").await;
    let second = add_blocked(&fixture, "second", vec![space(&fixture, "first").await]).await;

    let read = fixture
        .agents
        .store
        .write(|db| Ok(crate::queue::blockers::waiting_on(&db.state())));
    let read = read.await.unwrap();
    let waiting: Vec<_> = (read.iter())
        .map(|blocker| (&blocker.entry, blocker.space.as_ref()))
        .collect();
    assert_eq!(waiting, [(&second.id, second.space())]);
    assert!(second.space().is_some());
}

#[tokio::test]
async fn a_chat_without_a_repository_waits_for_a_space_of_any_repository() {
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 1000);
    let repo = fixture.repository().await;
    let id = SpaceId::generate();
    let blocking = (fixture.workspace_with_id(&repo, id.as_str(), "blocking")).await;
    let chat = fixture.stopped_chat("master", "chat", None).await;
    let request = QueueRequest {
        name: "master".into(),
        start: QueuedStart {
            launch: claude(),
            pr: None,
        },
        env: BTreeMap::from([("HERDR_ENV".into(), "1".into())]),
        space: SpaceSelector::id(&chat),
        blockers: vec![Blocker::Space(blocking.id.to_string())],
    };
    let admission = fixture.agents.queue_add(&*fixture.daemon, request).await;
    let waiting = admission.unwrap().entry.unwrap();
    assert_eq!(waiting.blockers, [format!("blocking ({})", blocking.id)]);
    let missing = vec![space(&fixture, "missing").await];
    (fixture
        .agents
        .check_blockers(&*fixture.daemon, None, missing))
    .await
    .unwrap_err();

    fixture.remove(&blocking.id).await;
    dispatch(&fixture).await;
    assert!(!started(&waiting.id));
}

/// List `listed` in the hub's directory, as the spaces of other machines
/// and of the hub's pool.
pub(super) fn list_elsewhere(
    fixture: &Fixture,
    listed: Vec<shoal_protocol::hub::directory::Listed>,
) {
    *fixture.recorded.spaces_away.lock().unwrap() = Some(SpacesAway {
        completed: Vec::new(),
        listed,
        claimed: Vec::new(),
    });
}

#[tokio::test]
async fn a_launch_waits_for_a_space_another_machine_claimed_before_its_first_report() {
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 1000);
    let claimed = Claimed {
        machine: "desk".to_owned().into(),
        space: SpaceId::generate(),
        number: Some(SpaceNumber::new(9)),
    };
    *fixture.recorded.spaces_away.lock().unwrap() = Some(SpacesAway {
        completed: Vec::new(),
        listed: Vec::new(),
        claimed: vec![claimed.clone()],
    });
    let blocked = add_blocked(&fixture, "blocked", vec![Blocker::Space("s9".into())]).await;
    dispatch(&fixture).await;
    assert!(!started(&blocked.id));
    fixture
        .recorded
        .spaces_away
        .lock()
        .unwrap()
        .as_mut()
        .unwrap()
        .completed
        .push(claimed.space);
    dispatch(&fixture).await;
    assert!(started(&blocked.id));
}

#[tokio::test]
async fn a_launch_waits_for_a_space_of_another_machine_until_the_directory_lists_it_done() {
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 1000);
    let working = crate::queue::blockers::elsewhere::tests::listed("desk work", false, false);
    let id = working.space.id.clone();
    let mut done = working.clone();
    done.space.space_state = crate::queue::blockers::elsewhere::tests::listed("", false, true)
        .space
        .space_state;
    list_elsewhere(&fixture, vec![working]);
    let blocked = add_blocked(&fixture, "blocked", vec![Blocker::Space(id.to_string())]).await;
    assert_eq!(blocked.blockers, [format!("desk work ({})", id)]);

    // While the hub cannot be asked, the space still blocks.
    (fixture.recorded.hub_out_of_reach).store(true, std::sync::atomic::Ordering::SeqCst);
    list_elsewhere(&fixture, vec![done]);
    dispatch(&fixture).await;
    assert!(!started(&blocked.id));
    (fixture.recorded.hub_out_of_reach).store(false, std::sync::atomic::Ordering::SeqCst);
    dispatch(&fixture).await;
    assert!(started(&blocked.id));
}

#[tokio::test]
async fn a_launch_waits_for_a_space_of_another_machine_listed_done_until_its_machine_confirms() {
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 1000);
    let done = crate::queue::blockers::elsewhere::tests::listed("desk work", false, true);
    let id = done.space.id.clone();
    list_elsewhere(&fixture, vec![done]);
    fixture
        .recorded
        .moved_past_done
        .lock()
        .unwrap()
        .insert(id.clone());
    let blocked = add_blocked(&fixture, "blocked", vec![Blocker::Space(id.to_string())]).await;
    dispatch(&fixture).await;
    assert!(!started(&blocked.id), "a commit followed its completion");
    fixture.recorded.moved_past_done.lock().unwrap().remove(&id);
    dispatch(&fixture).await;
    assert!(started(&blocked.id));
}

#[tokio::test]
async fn a_launch_takes_a_space_another_machine_runs_by_its_number() {
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 1000);
    let working = crate::queue::blockers::elsewhere::tests::listed("desk work", false, false);
    let id = working.space.id.clone();
    let number = shoal_selectors::Selector::from(working.space.number).to_string();
    list_elsewhere(&fixture, vec![working]);
    let blocked = add_blocked(&fixture, "blocked", vec![Blocker::Space(number)]).await;
    let reused = crate::queue::blockers::elsewhere::tests::listed("other", false, true);
    list_elsewhere(&fixture, vec![reused]);
    dispatch(&fixture).await;
    assert!(!started(&blocked.id));
    fixture
        .recorded
        .spaces_away
        .lock()
        .unwrap()
        .as_mut()
        .unwrap()
        .completed
        .push(id);
    dispatch(&fixture).await;
    assert!(started(&blocked.id));
}

#[tokio::test]
async fn a_space_neither_here_nor_in_the_directory_blocks_nothing() {
    let fixture = Fixture::new().await;
    list_elsewhere(&fixture, Vec::new());
    let missing = vec![Blocker::Space(SpaceId::generate().to_string())];
    (fixture
        .agents
        .check_blockers(&*fixture.daemon, None, missing))
    .await
    .unwrap_err();
}

#[tokio::test]
async fn a_handed_over_launch_waits_for_its_blocker_on_another_machine() -> Result<()> {
    use crate::queue::Readiness;
    use shoal_protocol::protocol::RetryStart;

    let source = Fixture::new().await;
    let working = crate::queue::blockers::elsewhere::tests::listed("base", false, false);
    let blocker = working.space.id.clone();
    source
        .workspace_with_id(&source.repository().await, blocker.as_str(), "base")
        .await;
    let launch = add_blocked(
        &source,
        "waiting",
        vec![Blocker::Space(blocker.to_string())],
    )
    .await;
    let id = launch.space().unwrap();
    let handing = source.agents.spaces_to_hand_over(&*source.daemon).await?;
    assert_eq!(handing, [id.clone()].into());
    let kept = source.agents.unstarted_launch(id).await?.unwrap();
    assert_eq!(kept.failed, None);

    let destination = Fixture::new().await;
    limit_globally(&destination, 1);
    let daemon = &*destination.daemon;
    let agents = &destination.agents;
    destination.workspace("waiting").await;
    list_elsewhere(&destination, vec![working]);
    agents.keep_carried_launch(id, kept).await?;
    let carried = agents.failed_launch_of(id).await?.unwrap();
    let queued = agents
        .retry_failed_launch(daemon, &carried.id, RetryStart::Queued)
        .await?;
    assert_eq!(queued.blockers, [format!("base ({})", blocker)]);
    dispatch(&destination).await;
    assert_eq!(
        entry(&destination, &queued.id).await.state,
        QueueState::Queued
    );
    assert_eq!(
        agents.opening_readiness(daemon, id).await?,
        Some(Readiness::Waiting(vec!["base".into()]))
    );

    list_elsewhere(&destination, Vec::new());
    dispatch(&destination).await;
    assert_eq!(
        entry(&destination, &queued.id).await.state,
        QueueState::Queued
    );
    Ok(())
}
