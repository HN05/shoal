use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_daemon_base::callers::reach::Question;
use shoal_ids::member_ids::MemberId;
use shoal_protocol::alerts::AlertKind;
use shoal_protocol::approvals::action::{ActionDecision, ActionProposal};
use shoal_protocol::hub::alerts::AlertMarks;
use shoal_protocol::hub::directory::{RegisteredRepository, RepositoryOrigin};
use shoal_protocol::protocol::Body;

use super::*;
use shoal_ids::space_ids::SpaceId;

use crate::daemon::Relay;
use crate::stand_in::{Fixture, hub::Alone};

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

fn entry(id: &str, repository: &str) -> QueueEntry {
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

fn registered(machine: &str, id: &str, origin: &str) -> ListedRepository {
    ListedRepository {
        machine: machine.into(),
        repository: RegisteredRepository {
            id: id.into(),
            number: 1.into(),
            repository: RepositoryOrigin {
                origin: Some(origin.into()),
                url: None,
                name: origin.into(),
            },
            shared: false,
        },
    }
}

#[test]
fn this_machine_s_entries_come_first_and_others_name_their_repository_by_origin() {
    let laptop = Machine::from(&member("laptop", true));
    let repositories = [
        registered("mac", "repo", "example.com/other"),
        registered("fedora", "repo", "example.com/shoal"),
    ];
    let fedora = Queues {
        entries: listing(vec![entry("away", "repo")], None, Vec::new()).entries,
        ..Queues::default()
    };
    let others = vec![
        (
            member("fedora", true),
            Ok(named_after(&member("fedora", true), fedora, &repositories)),
        ),
        (
            member("mac", true),
            Err("machine mac is offline".to_owned()),
        ),
    ];
    let queues = listing(vec![entry("near", "repo")], Some(laptop.clone()), others);
    let listed: Vec<_> = (queues.entries.iter())
        .map(|listed| {
            let machine = listed.machine.as_ref().map(|machine| machine.name.as_str());
            let origin = (listed.repository.as_ref()).and_then(|repo| repo.origin.as_deref());
            (listed.entry.id.to_string(), machine, listed.here, origin)
        })
        .collect();
    assert_eq!(
        listed,
        [
            ("near".to_owned(), Some("laptop"), true, None),
            (
                "away".to_owned(),
                Some("fedora"),
                false,
                Some("example.com/shoal")
            ),
        ]
    );
    let unreachable: Vec<_> = (queues.unreachable.iter())
        .map(|queue| (queue.machine.name.as_str(), queue.error.as_str()))
        .collect();
    assert_eq!(unreachable, [("mac", "machine mac is offline")]);
}

#[test]
fn a_machine_in_no_hub_lists_its_own_entries_without_a_machine() {
    let queues = listing(vec![entry("near", "repo")], None, Vec::new());
    assert_eq!(queues.entries.len(), 1);
    assert!(queues.entries[0].here && queues.entries[0].machine.is_none());
}

#[tokio::test]
async fn an_offline_machine_is_unreachable_without_being_asked() {
    let fixture = Fixture::new().await;
    let answer = other_queue(&*fixture.daemon, &member("mac", false), Caller::root(), &[]).await;
    let error = answer.unwrap_err();
    assert!(error.contains("machine mac is offline"), "{error}");
}

struct Silent;

impl Relay for Silent {
    fn action_decision_elsewhere(
        &self,
        proposal: ActionProposal,
    ) -> BoxFuture<'_, Result<ActionDecision>> {
        Absent.action_decision_elsewhere(proposal)
    }

    fn message_elsewhere<'a>(
        &'a self,
        id: &'a shoal_ids::space_ids::SpaceId,
        kind: AlertKind,
        message: String,
    ) -> BoxFuture<'a, Result<()>> {
        Absent.message_elsewhere(id, kind, message)
    }

    fn ask_machine<'a>(
        &'a self,
        _: &'a Member,
        _: Operation,
        _: &'a Caller,
    ) -> BoxFuture<'a, Result<Body>> {
        Box::pin(std::future::pending())
    }

    fn ask_machine_or_hold<'a>(
        &'a self,
        machine: &'a Member,
        operation: Operation,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Body>> {
        Absent.ask_machine_or_hold(machine, operation, caller)
    }

    fn mark_alerts_elsewhere<'a>(
        &'a self,
        machine: &'a MemberId,
        marks: AlertMarks,
    ) -> BoxFuture<'a, Result<()>> {
        Absent.mark_alerts_elsewhere(machine, marks)
    }

    fn ask_member<'a>(
        &'a self,
        machine: &'a MemberId,
        operation: Operation,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Body>> {
        Absent.ask_member(machine, operation, caller)
    }
}

#[tokio::test]
async fn a_machine_that_does_not_answer_in_time_is_unreachable() {
    let fixture = Fixture::supplying(|daemon| daemon.relay = Box::new(Silent)).await;
    tokio::time::pause();
    let answer = other_queue(
        &*fixture.daemon,
        &member("fedora", true),
        Caller::root(),
        &[],
    )
    .await;
    let error = answer.unwrap_err();
    assert!(error.contains("fedora did not answer within 5"), "{error}");
}

struct SilentHub;

impl crate::daemon::Hub for SilentHub {
    fn vouched_caller(&self, token: &shoal_protocol::scope_tokens::ScopeToken) -> Option<Caller> {
        Alone.vouched_caller(token)
    }

    fn runs_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, bool> {
        Alone.runs_elsewhere(id)
    }

    fn ancestors_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Vec<SpaceId>> {
        Alone.ancestors_elsewhere(id)
    }

    fn reached_through_elsewhere<'a>(&'a self, root: &'a SpaceId) -> BoxFuture<'a, Vec<SpaceId>> {
        Alone.reached_through_elsewhere(root)
    }

    fn reaches_elsewhere<'a>(
        &'a self,
        caller: &'a Caller,
        id: &'a SpaceId,
        question: Question,
    ) -> BoxFuture<'a, Result<bool>> {
        Alone.reaches_elsewhere(caller, id, question)
    }

    fn deciders_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
        online: bool,
    ) -> BoxFuture<'a, Vec<SpaceId>> {
        Alone.deciders_elsewhere(id, online)
    }

    fn deciders_from_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
        online: bool,
    ) -> BoxFuture<'a, Vec<SpaceId>> {
        Alone.deciders_from_elsewhere(id, online)
    }

    fn permissions_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
        repository: Option<&'a shoal_ids::repository_ids::RepositoryId>,
    ) -> BoxFuture<'a, Result<Option<shoal_protocol::config::permissions::Permissions>>> {
        Alone.permissions_elsewhere(id, repository)
    }

    fn space_permissions_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
        repository: Option<&'a shoal_ids::repository_ids::RepositoryId>,
    ) -> BoxFuture<'a, Result<Option<shoal_protocol::config::permissions::Permissions>>> {
        Alone.space_permissions_elsewhere(id, repository)
    }

    fn reported_above<'a>(
        &'a self,
        id: &'a SpaceId,
    ) -> BoxFuture<'a, Result<Option<crate::daemon::Reported>>> {
        Alone.reported_above(id)
    }

    fn repositories_view(&self) -> BoxFuture<'_, Result<Option<HubView>>> {
        Box::pin(std::future::pending())
    }
}

#[tokio::test]
async fn a_hub_that_does_not_name_its_machines_in_time_is_unreachable() {
    let fixture = Fixture::supplying(|daemon| daemon.hub = Box::new(SilentHub)).await;
    tokio::time::pause();
    let error = hub_view(&*fixture.daemon).await.unwrap_err();
    assert!(error.contains("hub did not answer within 5"), "{error}");
}

#[tokio::test]
async fn without_the_hub_the_listing_keeps_this_machine_s_entries() {
    let fixture = Fixture::new().await;
    let queues = without_hub(
        &*fixture.daemon,
        vec![entry("near", "repo")],
        "the hub is down".into(),
    );
    assert!(queues.entries[0].here);
    assert_eq!(queues.hub_unreachable.as_deref(), Some("the hub is down"));
}

#[test]
fn a_stopped_pooled_start_waits_out_of_the_queue() {
    let entry = |space: &str, stopped| shoal_protocol::hub::pool::PoolEntry {
        task: shoal_protocol::test_support::pooled_task(space, 7, "laptop", (None, 10)),
        pooled_at: UnixTime::from_seconds(10),
        grant: None,
        stopped,
    };
    let hub = MemberId::from("hub".to_owned());
    let listed = vec![
        entry("waiting", false).listed(&hub),
        entry("stopped", true).listed(&hub),
    ];
    let pooled = pooled_entries(listed);
    let ids: Vec<&str> = pooled.iter().map(|entry| entry.id.as_str()).collect();
    assert_eq!(ids, ["waiting"]);
}

struct OneBuild;

impl crate::daemon::Queue for OneBuild {
    fn queue_entries(&self) -> BoxFuture<'_, Result<Vec<QueueEntry>>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn running_builds(&self) -> BoxFuture<'_, Result<Vec<shoal_protocol::model::RunningBuild>>> {
        let build = serde_json::from_value(serde_json::json!({
            "kind": "command", "repository_id": "repo", "space_id": "work",
            "name": "work", "runs": "test",
            "reservation": {"holds": 1024, "reserves": 2048, "counted_at": {"by": "estimate"}},
        }));
        Box::pin(async move { Ok(vec![build.unwrap()]) })
    }

    fn memory_account(&self) -> Option<shoal_protocol::model::MemoryAccount> {
        Some(account())
    }

    fn machine_use(&self) -> Vec<shoal_protocol::model::UseStep> {
        Vec::new()
    }

    fn launch_parents(
        &self,
        _: &[QueueEntry],
    ) -> std::collections::HashMap<shoal_ids::queue_entry_ids::QueueEntryId, SpaceId> {
        std::collections::HashMap::new()
    }

    fn started_launch<'a>(
        &'a self,
        entry: &'a shoal_ids::queue_entry_ids::QueueEntryId,
    ) -> BoxFuture<'a, Result<Option<SpaceId>>> {
        Absent.started_launch(entry)
    }
}

fn account() -> shoal_protocol::model::MemoryAccount {
    serde_json::from_value(serde_json::json!({
        "at": 0, "total": 64, "available": 21, "warning_percent": 80,
        "below_warning": 51, "swap_covered": 0, "outside_margin": 0,
        "unused": 8, "bookings": {
            "starting_agents": 1, "agent_start": 2, "jobs": 0, "builds": 6, "margins": 1,
        },
        "left": 0, "short": 1,
    }))
    .unwrap()
}

#[tokio::test]
async fn this_machine_s_listing_holds_its_running_builds_and_memory() {
    let fixture = Fixture::supplying(|daemon| daemon.queue = Box::new(OneBuild)).await;
    let queues = (fixture.coordination)
        .machine_queue(&*fixture.daemon, Caller::root(), Location::Here)
        .await
        .unwrap();
    let runs: Vec<_> = queues
        .running
        .iter()
        .map(|build| build.runs.as_deref())
        .collect();
    assert_eq!(runs, [Some("test")]);
    let loads: Vec<_> = (queues.loads.iter())
        .map(|load| (load.here, load.memory))
        .collect();
    assert_eq!(loads, [(true, Some(account()))]);
}

#[test]
fn another_machine_s_builds_and_memory_name_that_machine() {
    let fedora = member("fedora", true);
    let build = serde_json::from_value(serde_json::json!({
        "kind": "command", "repository_id": "repo", "space_id": "work",
        "name": "work", "runs": "test",
        "reservation": {"holds": 1024, "reserves": 2048, "counted_at": {"by": "estimate"}},
    }));
    let listed = Queues {
        running: vec![build.unwrap()],
        loads: vec![MachineLoad {
            machine: None,
            here: true,
            memory: Some(account()),
            used: Vec::new(),
        }],
        ..Queues::default()
    };
    let repositories = [registered("fedora", "repo", "example.com/shoal")];
    let queues = named_after(&fedora, listed, &repositories);
    let build = &queues.running[0];
    let origin = (build.repository.as_ref()).and_then(|repo| repo.origin.as_deref());
    assert_eq!(
        (build.machine.as_ref().map(|machine| &*machine.name), origin),
        (Some("fedora"), Some("example.com/shoal"))
    );
    let load = &queues.loads[0];
    assert_eq!(
        (
            load.machine.as_ref().map(|machine| &*machine.name),
            load.here
        ),
        (Some("fedora"), false)
    );
}
