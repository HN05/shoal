use crate::daemon::scope::Caller;
use anyhow::Result;
use shoal_protocol::repository::OriginKey;
use shoal_store::agent_queue::EntryState;
use std::sync::{Arc, Mutex};

use shoal_agents::queue::store::seeds;
use shoal_hub::test_support::{Linked, join_stand_in};
use shoal_protocol::hub::{
    Member,
    directory::{Directory, Listed, ListedRepository, RegisteredRepository, RepositoryOrigin},
    link::{Call, Reply},
    routing::Answered,
};

use crate::{
    daemon::{
        Manager,
        agent_service::tests::queue::launch_in,
        answer::Answer,
        test_support::{global_config, manager, repository},
    },
    model::{DiskProblem, DiskStatus, MachineEntry, QueueEntry, QueueTarget, Queues},
    protocol::{Body, ErrorCode, QueueMethod, Response, RetryStart},
    refusal::Reason,
    state::QueueKind,
};

/// A failed launch the user restores through the queue, not only in their
/// own terminal, is their interaction with its agent.
#[tokio::test]
async fn the_users_restore_of_a_failed_launch_engages_them() {
    let (temp, manager) = manager().await;
    manager.publish_config(global_config("[machine]\nmax_heavy_agents = 1\n"));
    let path = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(path.to_str().unwrap().into(), None, None);
    let repo = repo.await.unwrap();
    let workspace = manager.create_workspace(&repo.id, "work".into(), None, None, None);
    let workspace = workspace.await.unwrap();
    let request = launch_in(&workspace, false);
    let entry = manager
        .agents
        .queue_add(&*manager, request)
        .await
        .unwrap()
        .entry
        .unwrap();
    (manager
        .agents
        .fail_queue_entry(&*manager, &entry.id, "gone"))
    .await
    .unwrap();

    let retry = QueueMethod::QueueRetry {
        entry: entry.id.clone(),
        start: RetryStart::Queued,
    };
    super::handle(&manager, retry, Caller::root())
        .await
        .map(drop)
        .unwrap();

    let interactions = manager.agents.interactions();
    assert!(interactions.contains_key(&workspace.id));
}

/// A machine of the hub, `connected` or offline.
fn member(id: &str, connected: bool) -> Member {
    serde_json::from_value(serde_json::json!({
        "id": id,
        "number": 0,
        "kind": "machine",
        "name": id,
        "version": null,
        "joined_at": 0,
        "last_seen": null,
        "connected": connected,
        "hub": false,
    }))
    .unwrap()
}

/// Join `manager` as the machine `laptop` to a stand-in for the hub that
/// lists `fedora`, which runs space s70 `away`, registers the repository
/// `shoal` and answers each request forwarded to it with `fedora`, and
/// `mac`, which is offline. It keeps each forwarded request in `forwarded`.
#[expect(
    clippy::wildcard_enum_match_arm,
    reason = "the stand-in leaves every other call unanswered"
)]
async fn join_with_fedora(
    manager: &Manager,
    fedora: Body,
) -> (Linked, Arc<Mutex<Vec<serde_json::Value>>>) {
    let forwarded = Arc::new(Mutex::new(Vec::new()));
    let kept = forwarded.clone();
    let frame = serde_json::to_value(Response::new(1, fedora)).unwrap();
    let repository = ListedRepository {
        machine: "fedora".into(),
        repository: RegisteredRepository {
            id: "shoal".into(),
            number: 1.into(),
            repository: RepositoryOrigin {
                origin: Some(OriginKey::of("example.com/shoal")),
                url: None,
                name: "shoal".into(),
            },
            shared: false,
        },
    };
    let directory = Directory {
        machines: vec![
            member("laptop", true),
            member("fedora", true),
            member("mac", false),
        ],
        spaces: vec![on_fedora("away", 70)],
        repositories: vec![repository],
        ..Default::default()
    };
    let answer = move |call| match call {
        Call::Repositories | Call::Directory => Reply::Directory(directory.clone()),
        Call::Forward {
            machine, request, ..
        } if machine == "fedora" => {
            kept.lock().unwrap().push(request.method);
            let frames = vec![frame.clone()];
            Reply::Answered(Answered { frames })
        }
        _ => Reply::Left,
    };
    let link = join_stand_in(&manager.hub, "laptop", answer).await;
    (link, forwarded)
}

/// The space `id`, numbered `number`, as fedora reports it to the hub.
fn on_fedora(id: &str, number: u32) -> Listed {
    serde_json::from_value(serde_json::json!({
        "machine": "fedora", "id": id, "number": number, "name": id, "status": "working",
        "parent": shoal_ids::space_ids::SpaceId::ROOT, "reported_at": 0,
    }))
    .unwrap()
}

/// A launch waiting first in its machine's queue, of the repository `repository`.
fn waiting(id: &str, repository: &str) -> QueueEntry {
    serde_json::from_value(serde_json::json!({
        "id": id,
        "kind": "launch",
        "repository_id": repository,
        "name": id,
        "agent": "claude",
        "issue_title": null,
        "state": "queued",
        "position": 1,
        "created_at": 0,
        "space_id": null,
    }))
    .unwrap()
}

#[expect(
    clippy::wildcard_enum_match_arm,
    reason = "any other body is not the queue's"
)]
async fn listed_queues(manager: &Arc<Manager>, method: QueueMethod) -> Queues {
    let answer = super::handle(manager, method, Caller::root());
    let Answer::Pages(pages) = answer.await.unwrap() else {
        panic!("the queue is not listed in pages");
    };
    let parts = (pages.unwrap().into_iter()).flat_map(|page| match page {
        Body::QueuesEverywhere(parts) => parts,
        body => panic!("not a page of the queue: {body:?}"),
    });
    Queues::from_parts(parts.collect())
}

#[tokio::test]
async fn the_queue_lists_every_machine_s_entries_with_their_machines_and_positions() {
    let (_temp, manager) = manager().await;
    let near = seeds::QueueEntry::new("near", QueueKind::Launch, EntryState::Queued);
    (manager.store.write(move |tx| seeds::queue_entry(tx, &near)))
        .await
        .unwrap();
    let fedora = Body::QueueEntries(vec![waiting("away", "shoal")]);
    let (_link, forwarded) = join_with_fedora(&manager, fedora).await;

    let queues = listed_queues(&manager, QueueMethod::ListQueueEverywhere).await;
    let listed: Vec<_> = (queues.entries.iter())
        .map(|listed| {
            let machine = listed.machine.as_ref().map(|machine| machine.name.clone());
            let name = (listed.repository.as_ref()).map(|repository| repository.name.clone());
            (
                listed.entry.id.to_string(),
                machine,
                listed.entry.position,
                name,
            )
        })
        .collect();
    let laptop = Some("laptop".to_owned());
    let (fedora, shoal) = (Some("fedora".to_owned()), Some("shoal".to_owned()));
    assert_eq!(
        listed,
        [
            ("near".to_owned(), laptop, Some(1), None),
            ("away".to_owned(), fedora, Some(1), shoal),
        ]
    );
    let unreachable: Vec<_> = (queues.unreachable.iter())
        .map(|queue| queue.machine.name.as_str())
        .collect();
    assert_eq!(unreachable, ["mac"]);
    assert_eq!(
        *forwarded.lock().unwrap(),
        [serde_json::json!("list_queue")]
    );
}

#[tokio::test]
async fn a_cancel_of_another_machine_s_entry_goes_to_that_machine() {
    let (_temp, manager) = manager().await;
    let cancelled = Body::QueueEntry(waiting("away", "shoal"));
    let (_link, forwarded) = join_with_fedora(&manager, cancelled).await;

    let cancel = QueueMethod::QueueRemove {
        entry: "away".into(),
        machine: Some("fedora".into()),
    };
    let answer = super::handle(&manager, cancel, Caller::root())
        .await
        .unwrap();
    let Answer::Body(Body::QueueEntry(entry)) = answer else {
        panic!("the cancel is not answered with its entry");
    };
    assert_eq!(entry.id, "away");
    // Fedora takes the entry for its own.
    assert_eq!(
        *forwarded.lock().unwrap(),
        [serde_json::json!({"queue_remove": {"entry": "away"}})]
    );
}

fn disk(machine: &str) -> DiskStatus {
    DiskStatus {
        machine: machine.into(),
        path: "/home".into(),
        problem: DiskProblem::LowSpace,
        free_bytes: Some(0),
        reopen_bytes: 1024,
        cleanup_exhausted: true,
    }
}

#[tokio::test]
async fn selecting_one_queue_keeps_its_repository_origins_and_disk_report() {
    use shoal_protocol::hub::Location;

    let (_temp, manager) = manager().await;
    manager.disk_status.send_replace(Some(disk("laptop")));
    let fedora = Queues {
        disk: Some(disk("fedora")),
        entries: vec![MachineEntry {
            machine: None,
            here: true,
            repository: None,
            entry: waiting("away", "shoal"),
        }],
        ..Queues::default()
    };
    let reply = Body::QueuesEverywhere(fedora.into_parts());
    let (_link, forwarded) = join_with_fedora(&manager, reply).await;
    let list = |location| listed_queues(&manager, QueueMethod::ListMachineQueue(location));
    let remote = list(Location::Other("fedora".into())).await;
    assert_eq!(remote.entries.len(), 1);
    assert_eq!(remote.entries[0].repository.as_ref().unwrap().name, "shoal");
    assert_eq!(remote.disk, Some(disk("fedora")));
    assert!(remote.unreachable.is_empty(), "{remote:?}");
    let local = list(Location::Here).await;
    assert!(local.entries.is_empty(), "{local:?}");
    assert_eq!(local.disk, Some(disk("laptop")));
    let error = manager
        .coordination
        .machine_queue(&*manager, Caller::root(), Location::Other("mac".into()))
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("offline"), "{error}");
    assert_eq!(
        *forwarded.lock().unwrap(),
        [serde_json::json!({"list_machine_queue": "here"})]
    );
}

/// The entry `id` of `kind` waiting in fedora's queue for the space `away`.
fn waiting_in_away(id: &str, kind: &str) -> QueueEntry {
    let mut entry = waiting(id, "shoal");
    entry.kind = serde_json::from_value(serde_json::json!(kind)).unwrap();
    entry.space_id = Some("away".into());
    entry
}

async fn target(manager: &Arc<Manager>, selector: &str, caller: &Caller) -> Result<QueueTarget> {
    let method = QueueMethod::QueueTarget {
        selector: selector.into(),
    };
    let Answer::Body(body) = super::handle(manager, method, caller).await? else {
        panic!("the target is not answered with a body");
    };
    QueueTarget::try_from(body)
}

#[tokio::test]
async fn a_command_that_left_after_listing_never_names_another_machines_command() {
    use shoal_agents::queue::{
        AgentQueue, Serving,
        state::{Measured, MeasuredKind},
    };
    use shoal_protocol::runs::CommandKey;

    let (temp, manager) = manager().await;
    let path = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "work".into(), None, None, None)
        .await
        .unwrap();
    manager.agents.suspend_queue(true).await;
    let measured = || Measured {
        kind: MeasuredKind::Command(CommandKey::Named("test".into())),
        estimate: None,
        per_job: None,
        needs: Default::default(),
        exclusive: Vec::new(),
    };
    let serving = Serving {
        space: workspace.id,
        queued_after: 0,
    };
    let local = manager.agents.agent_queue().request_measured(
        &repo.id,
        Some(serving),
        measured(),
        true,
        |_| {},
    );
    let peer = AgentQueue::default();
    let remote = peer.request_measured(&repo.id, None, measured(), false, |_| {});
    let away = waiting_in_away(remote.id().as_str(), "command");
    let (_link, _) = join_with_fedora(&manager, Body::QueueEntries(vec![away])).await;

    let queues = listed_queues(&manager, QueueMethod::ListQueueEverywhere).await;
    let [here, there] = queues.entries.as_slice() else {
        panic!("expected a local and a remote command");
    };
    assert!(here.here && !there.here);
    let named = target(&manager, there.entry.id.as_str(), Caller::root())
        .await
        .unwrap();
    assert_eq!(named, QueueTarget::Entry(Box::new(there.clone())));

    drop(local);
    let refused = target(&manager, here.entry.id.as_str(), Caller::root())
        .await
        .unwrap_err();
    assert_eq!(Reason::of(&refused), Some(Reason::NotFound));
    assert_eq!(
        target(&manager, there.entry.id.as_str(), Caller::root())
            .await
            .unwrap(),
        named
    );
}

#[tokio::test]
async fn a_space_of_another_machine_names_its_agent_entry_there() {
    let (_temp, manager) = manager().await;
    let entries = vec![
        waiting_in_away("tests", "command"),
        waiting_in_away("restore", "restore"),
    ];
    let (_link, _) = join_with_fedora(&manager, Body::QueueEntries(entries)).await;

    let named = target(&manager, "s70", Caller::root()).await.unwrap();

    let QueueTarget::Entry(listed) = named else {
        panic!("s70 names no entry: {named:?}");
    };
    assert_eq!(listed.entry.id, "restore");
    let machine = listed.elsewhere().map(|machine| machine.name.as_str());
    assert_eq!(machine, Some("fedora"));
}

#[tokio::test]
async fn a_space_with_several_commands_elsewhere_is_ambiguous() {
    let (_temp, manager) = manager().await;
    let entries = vec![
        waiting_in_away("tests", "command"),
        waiting_in_away("lint", "command"),
    ];
    let (_link, _) = join_with_fedora(&manager, Body::QueueEntries(entries)).await;

    let refused = target(&manager, "s70", Caller::root()).await.unwrap_err();

    let refused = format!("{refused:#}");
    assert!(
        refused.contains("space s70 has several entries"),
        "{refused}"
    );
}

/// A space's own process does not start or cancel its own agent, so its
/// space names none of its own launches for it.
#[tokio::test]
async fn a_space_names_its_launch_here_within_the_caller_s_scope() {
    let (temp, manager) = manager().await;
    let path = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(path.to_str().unwrap().into(), None, None);
    let repo = repo.await.unwrap();
    let workspace = manager.create_workspace(&repo.id, "work".into(), None, None, None);
    let workspace = workspace.await.unwrap();
    let mut launch = seeds::QueueEntry::new("launch", QueueKind::Launch, EntryState::Queued);
    launch.space = Some(workspace.id.clone());
    (manager
        .store
        .write(move |tx| seeds::queue_entry(tx, &launch)))
    .await
    .unwrap();
    let selector = shoal_selectors::Selector::from(workspace.number).to_string();

    let named = target(&manager, &selector, Caller::root()).await.unwrap();
    let QueueTarget::Entry(listed) = named else {
        panic!("{selector} names no entry: {named:?}");
    };
    assert_eq!(listed.entry.id, "launch");
    assert!(listed.here);

    let own = Caller::of_space(workspace.id.clone());
    let refused = target(&manager, &selector, &own).await.unwrap_err();
    let refused = format!("{refused:#}");
    assert!(refused.contains("is not in the agent queue"), "{refused}");
}

#[tokio::test]
async fn a_selector_that_names_nothing_waiting_is_refused() {
    let (_temp, manager) = manager().await;
    let (_link, _) = join_with_fedora(&manager, Body::QueueEntries(Vec::new())).await;
    // A picked entry that left the queue is named by its ID, which names
    // no space either.
    let gone = "0b5c3d64-8f53-4ad9-9a3c-2f3e7c1f8a01";

    for selector in ["s70", "s999", gone] {
        let refused = target(&manager, selector, Caller::root())
            .await
            .unwrap_err();
        assert_eq!(Reason::of(&refused), Some(Reason::NotFound), "{selector}");
        let refused = format!("{refused:#}");
        assert!(refused.contains("is not in the agent queue"), "{refused}");
    }
}

async fn start_on_fedora(code: ErrorCode) -> anyhow::Error {
    let (_temp, manager) = manager().await;
    let answer = Body::error(code, "e1 is not in the agent queue");
    let (_link, _) = join_with_fedora(&manager, answer).await;
    let method = QueueMethod::QueueStart {
        entry: "e1".into(),
        here: false,
        machine: Some("fedora".into()),
    };
    let Err(refused) = super::handle(&manager, method, Caller::root()).await else {
        panic!("fedora's refusal answered the start");
    };
    refused
}

/// `shoal queue start` follows the work of an entry its machine refuses as
/// absent, as when the machine gave a CI job back to the hub's pool.
#[tokio::test]
async fn an_entry_absent_on_its_machine_is_refused_as_absent_here() {
    let refused = start_on_fedora(ErrorCode::NotFound).await;

    assert_eq!(Reason::of(&refused), Some(Reason::NotFound));
    let refused = format!("{refused:#}");
    assert!(refused.contains("machine fedora"), "{refused}");
    assert!(
        refused.contains("e1 is not in the agent queue"),
        "{refused}"
    );

    let failed = start_on_fedora(ErrorCode::OperationFailed).await;
    assert_eq!(Reason::of(&failed), None);
}
