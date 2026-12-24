use crate::daemon::scope::Caller;
use shoal_core::test_support::stalls::guard;
use shoal_store::agent_queue::EntryState;
use std::time::Duration;

use shoal_agents::queue::store::seeds;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    hub::routing::{Forwarded, Vouched, VouchedSpace},
    priority::Priority,
};

use crate::protocol::{Body, Response};
use crate::state::QueueKind;

use crate::config::permissions::{PermissionKey, PermissionsConfig};

use crate::daemon::{executions::ExecutionKind, test_daemon::TestDaemon};

#[tokio::test]
async fn concurrent_forwarded_requests_of_one_space_are_each_decided_by_their_own_vouch() {
    let daemon = TestDaemon::start().await;
    let manager = &daemon.manager;
    let workspace = daemon.workspace("here").await;
    let repository = Some(&daemon.repository.id);
    let permissions = manager
        .coordination
        .space_permissions(&**manager, &workspace.id, repository);
    let permissions = permissions.await.unwrap();
    // A space on another machine, whose permissions and priority changed
    // between two of its requests that run here at once.
    let space = SpaceId::generate();
    let vouch = |push: &str, priority| {
        let given = PermissionsConfig::assigned(&[format!("push={push}")]);
        Vouched::Space(VouchedSpace {
            space: space.clone(),
            reads_every_space: false,
            controls_every_space: false,
            permissions: permissions.given(&given.unwrap()),
            granted: None,
            read_only: false,
            priority,
            agent: None,
            chat_modes: Vec::new(),
        })
    };
    let first = manager.hub.hold_vouch(vouch("deny", Priority::LOW));
    let second = manager.hub.hold_vouch(vouch("direct", Priority::URGENT));

    let caller = |token| manager.hub.vouched_caller(token).unwrap();
    let (earlier, later) = (caller(&first.token), caller(&second.token));
    let pushing = |caller| {
        manager
            .coordination
            .refuse_denied(&**manager, caller, PermissionKey::Push, None)
    };
    assert!(pushing(&earlier).await.is_err());
    pushing(&later).await.unwrap();
    let ranking = |caller| {
        manager
            .spaces
            .given_priority(&**manager, caller, Some(Priority::NORMAL))
    };
    assert!(ranking(&earlier).await.is_err());
    ranking(&later).await.unwrap();
}

#[tokio::test]
async fn a_streamed_request_s_vouch_stands_for_its_caller_only_until_its_answer_starts() {
    let daemon = TestDaemon::start().await;
    let manager = &daemon.manager;
    let workspace = daemon.workspace("followed").await;
    // Its agent reported a session, whose files this machine has none of
    // yet, so the follow stays open.
    let execution = manager
        .agents
        .begin_execution(
            &**manager,
            workspace.id.as_str(),
            None,
            ExecutionKind::Command,
            Caller::root(),
        )
        .await
        .unwrap()
        .plan
        .id;
    let agent = shoal_protocol::executions::TrackedAgent::named("claude");
    (manager.agents.track_agent(
        &**manager,
        &execution,
        &agent,
        &workspace.id,
        &workspace.name,
        true,
        Duration::ZERO,
    ))
    .await;
    (manager
        .agents
        .seed_reported_session(&**manager, &workspace.id, &execution, "followed"))
    .await
    .unwrap();
    let repository = Some(&daemon.repository.id);
    let caller = Vouched::Space(VouchedSpace {
        space: workspace.id.clone(),
        reads_every_space: false,
        controls_every_space: false,
        permissions: manager
            .coordination
            .space_permissions(&**manager, &workspace.id, repository)
            .await
            .unwrap(),
        granted: None,
        read_only: false,
        priority: manager.spaces.space_priority(&workspace.id),
        agent: None,
        chat_modes: Vec::new(),
    });
    let request = Forwarded {
        caller,
        method: serde_json::json!({"follow_session": {"space": workspace.id}}),
        summary: "follow".into(),
        space: None,
        unheard: false,
    };
    let (asked, answering) = shoal_hub::streams::exchange();
    let mut incoming = asked.incoming();
    manager
        .hub
        .serve_streamed(
            &(manager.clone() as std::sync::Arc<dyn shoal_hub::daemon::Daemon>),
            request,
            answering,
        )
        .unwrap();
    let started = guard("the streamed answer's start", incoming.next()).await;
    let mut started_frames = shoal_protocol::protocol::FrameBuffer::default();
    started_frames.extend(&started.unwrap().unwrap());
    let started: Response = started_frames.take_value().unwrap().unwrap();
    assert!(
        matches!(started.body, Body::FollowedSession(_)),
        "{}",
        started.body.variant_name()
    );
    // The follow goes on without the vouch, which later requests of the
    // space's process bring afresh.
    assert_eq!(manager.hub.vouches_held(), 0);
}

#[tokio::test]
async fn a_request_whose_answer_goes_on_is_refused_where_answers_are_collected() {
    let daemon = TestDaemon::start().await;
    let workspace = daemon.workspace("followed").await;
    let request = Forwarded {
        caller: Vouched::User,
        method: serde_json::json!({"follow_session": {"space": workspace.id}}),
        summary: "follow".into(),
        space: None,
        unheard: false,
    };
    let refused = daemon
        .manager
        .hub
        .serve_forwarded(&*daemon.manager, request)
        .await
        .unwrap_err();
    assert!(refused.to_string().contains("stream"), "{refused:#}");
}

/// The bodies of the frames this daemon answered the forwarded `method`
/// from `caller` with.
async fn served(daemon: &TestDaemon, caller: Vouched, method: serde_json::Value) -> Vec<Body> {
    let request = Forwarded {
        caller,
        method,
        summary: "forwarded".into(),
        space: None,
        unheard: false,
    };
    let answered = daemon
        .manager
        .hub
        .serve_forwarded(&*daemon.manager, request);
    (answered.await.unwrap().frames.into_iter())
        .map(|frame| serde_json::from_value::<Response>(frame).unwrap().body)
        .collect()
}

#[tokio::test]
async fn another_machine_lists_and_cancels_this_machine_s_queue_entries() {
    let daemon = TestDaemon::start().await;
    let waiting = seeds::QueueEntry::new("waiting", QueueKind::Launch, EntryState::Queued);
    (daemon.manager.store)
        .write(move |tx| seeds::queue_entry(tx, &waiting))
        .await
        .unwrap();

    let listed = served(&daemon, Vouched::User, serde_json::json!("list_queue")).await;
    let ids: Vec<String> = (listed.iter())
        .flat_map(|body| match body {
            Body::QueueEntries(entries) => entries.iter().map(|e| e.id.to_string()).collect(),
            _ => Vec::new(),
        })
        .collect();
    assert_eq!(ids, ["waiting"]);

    let cancel = serde_json::json!({"queue_remove": {"entry": "waiting"}});
    let cancelled = served(&daemon, Vouched::User, cancel).await;
    assert!(
        matches!(cancelled.first(), Some(Body::QueueEntry(entry)) if entry.id == "waiting"),
        "{cancelled:?}"
    );
    let left = daemon.manager.coordination.visible_queue(&*daemon.manager);
    assert!(left.await.unwrap().is_empty());
}

#[tokio::test]
async fn an_agent_on_another_machine_lists_this_machine_s_skills() {
    let daemon = TestDaemon::start().await;
    let manager = &daemon.manager;
    let workspace = daemon.workspace("listing").await;
    let repository = Some(&daemon.repository.id);
    let permissions = (manager.coordination)
        .space_permissions(&**manager, &workspace.id, repository)
        .await
        .unwrap();
    std::fs::create_dir_all(manager.paths.home.join(".claude")).unwrap();
    manager.skills.install_everywhere().await;
    // A space on another machine, which this machine has no record of.
    let caller = Vouched::Space(VouchedSpace {
        space: SpaceId::generate(),
        reads_every_space: false,
        controls_every_space: false,
        permissions,
        granted: None,
        read_only: false,
        priority: Priority::NORMAL,
        agent: None,
        chat_modes: Vec::new(),
    });

    let bodies = served(&daemon, caller, serde_json::json!({"list_skills": {}})).await;
    let shoal_skill = (bodies.iter())
        .filter_map(|body| match body {
            Body::Skills(listing) => Some(listing),
            _ => None,
        })
        .flat_map(|listing| &listing.skills)
        .find(|skill| skill.name == shoal_core::skills::SHOAL.name);
    assert!(shoal_skill.is_some(), "{bodies:?}");
}
