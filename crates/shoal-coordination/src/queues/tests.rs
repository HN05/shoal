use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_daemon_base::callers::reach::Question;
use shoal_ids::member_ids::MemberId;
use shoal_protocol::alerts::AlertKind;
use shoal_protocol::approvals::action::{ActionDecision, ActionProposal};
use shoal_protocol::hub::alerts::AlertMarks;
use shoal_protocol::hub::directory::{RegisteredRepository, RepositoryOrigin};
use shoal_protocol::model::QueueTarget;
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
                origin: Some(shoal_protocol::repository::OriginKey::stored(origin)),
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
    let others = vec![
        (member("fedora", true), Ok(vec![entry("away", "repo")])),
        (
            member("mac", true),
            Err("machine mac is offline".to_owned()),
        ),
    ];
    let repositories = [
        registered("mac", "repo", "example.com/other"),
        registered("fedora", "repo", "example.com/shoal"),
    ];
    let queues = listing(
        vec![entry("near", "repo")],
        Some(laptop.clone()),
        others,
        &repositories,
    );
    let listed: Vec<_> = (queues.entries.iter())
        .map(|listed| {
            let machine = listed.machine.as_ref().map(|machine| machine.name.as_str());
            let origin = (listed.repository.as_ref())
                .and_then(|repo| repo.origin.as_ref())
                .map(|origin| origin.as_str());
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
    let queues = listing(vec![entry("near", "repo")], None, Vec::new(), &[]);
    assert_eq!(queues.entries.len(), 1);
    assert!(queues.entries[0].here && queues.entries[0].machine.is_none());
}

#[tokio::test]
async fn an_offline_machine_is_unreachable_without_being_asked() {
    let fixture = Fixture::new().await;
    let answer = other_queue(&*fixture.daemon, &member("mac", false), Caller::root()).await;
    let error = answer.unwrap_err();
    assert!(error.contains("machine mac is offline"), "{error}");
}

/// A relay that answers every question to another machine with
/// `QueueEntries` of its entries, or never answers without them.
struct Answering(Option<Vec<QueueEntry>>);

impl Relay for Answering {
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
        match self.0.clone() {
            Some(entries) => Box::pin(async { Ok(Body::QueueEntries(entries)) }),
            None => Box::pin(std::future::pending()),
        }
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
    let fixture = Fixture::supplying(|daemon| daemon.relay = Box::new(Answering(None))).await;
    tokio::time::pause();
    let answer = other_queue(&*fixture.daemon, &member("fedora", true), Caller::root()).await;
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

    fn ancestors_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Vec<SpaceId>>> {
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
    ) -> BoxFuture<'a, Result<Vec<SpaceId>>> {
        Alone.deciders_elsewhere(id, online)
    }

    fn deciders_from_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
        online: bool,
    ) -> BoxFuture<'a, Result<Vec<SpaceId>>> {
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

#[test]
fn without_the_hub_the_listing_keeps_this_machine_s_entries() {
    let queues = without_hub(vec![entry("near", "repo")], "the hub is down".into());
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

fn pool_bid(machine: &str, repository: &str) -> shoal_protocol::model::PoolBid {
    let bid = serde_json::json!({
        "machine": {"id": machine, "name": machine}, "kind": "job",
        "space_id": "ci", "number": 154, "name": "ci", "job": "musl-tests",
        "reserves": {"job": {"memory": 4096}}, "repository_id": repository,
    });
    serde_json::from_value(bid).unwrap()
}

/// A machine with one running build and a bid, open until `bid_ends` once that
/// is set.
#[derive(Default)]
struct OneBuild {
    bid_ends: std::sync::Arc<std::sync::OnceLock<tokio::time::Instant>>,
}

impl crate::daemon::Queue for OneBuild {
    fn queue_entries(&self) -> BoxFuture<'_, Result<Vec<QueueEntry>>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn job_entries(&self) -> Result<Vec<QueueEntry>> {
        Ok(Vec::new())
    }

    fn running_builds(&self) -> BoxFuture<'_, Result<Vec<shoal_protocol::model::RunningBuild>>> {
        let build = shoal_protocol::model::RunningBuild {
            kind: shoal_protocol::state::QueueKind::Command,
            repository_id: "repo".into(),
            space_id: "work".into(),
            name: "work".parse().unwrap(),
            runs: Some("test".into()),
            has_process: true,
            reservation: shoal_protocol::model::Reservation {
                holds: shoal_protocol::byte_counts::ByteCount(1024),
                reserves: shoal_protocol::byte_counts::ByteCount(2048),
                predicted_from: None,
            },
            elsewhere: false,
            repository: None,
        };
        Box::pin(async move { Ok(vec![build]) })
    }

    fn pool_bids(&self) -> BoxFuture<'_, Result<Vec<shoal_protocol::model::PoolBid>>> {
        let open = (self.bid_ends.get()).is_none_or(|ends| tokio::time::Instant::now() < *ends);
        let bids = open.then(|| pool_bid("laptop", "repo"));
        Box::pin(async move { Ok(bids.into_iter().collect()) })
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

#[tokio::test]
async fn this_machine_s_listing_holds_its_running_builds() {
    let fixture = Fixture::supplying(|daemon| daemon.queue = Box::new(OneBuild::default())).await;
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
}

#[tokio::test]
async fn this_machine_s_bids_list_when_the_hub_cannot_answer() {
    let fixture = Fixture::supplying(|daemon| {
        daemon.queue = Box::new(OneBuild::default());
        daemon.hub = Box::new(crate::stand_in::hub::Unreadable);
    })
    .await;
    let (coordination, daemon) = (&fixture.coordination, &*fixture.daemon);
    let here = coordination.machine_queue(daemon, Caller::root(), Location::Here);
    assert_eq!(here.await.unwrap().bids, [pool_bid("laptop", "repo")]);
    let everywhere = coordination.queues_everywhere(daemon, Caller::root());
    let everywhere = everywhere.await.unwrap();
    assert!(everywhere.hub_unreachable.is_some());
    assert_eq!(everywhere.bids, [pool_bid("laptop", "repo")]);
}

#[tokio::test]
async fn a_bid_that_held_work_back_is_listed_though_it_ended_while_the_hub_kept_silent() {
    let queue = OneBuild::default();
    let bid_ends = queue.bid_ends.clone();
    let fixture = Fixture::supplying(|daemon| {
        daemon.queue = Box::new(queue);
        daemon.hub = Box::new(SilentHub);
    })
    .await;
    tokio::time::pause();
    let ends = tokio::time::Instant::now() + std::time::Duration::from_secs(3);
    bid_ends.set(ends).unwrap();
    let (coordination, daemon) = (&fixture.coordination, &*fixture.daemon);
    let everywhere = coordination.queues_everywhere(daemon, Caller::root());
    let everywhere = everywhere.await.unwrap();
    assert!(everywhere.hub_unreachable.is_some());
    assert_eq!(everywhere.bids, [pool_bid("laptop", "repo")]);
}

/// The restore of the asleep agent of `space`, which waits for an update.
fn asleep(id: &str, space: &str) -> QueueEntry {
    let mut restore = entry(id, "repo");
    restore.kind = shoal_protocol::state::QueueKind::Restore;
    restore.space_id = Some(space.into());
    restore.position = None;
    restore.wait = Some(shoal_protocol::model::EntryWait::WaitsForUpdate);
    restore
}

/// A command queued in `space`.
fn command(id: &str, space: &str) -> QueueEntry {
    let mut command = entry(id, "repo");
    command.kind = shoal_protocol::state::QueueKind::Command;
    command.space_id = Some(space.into());
    command
}

#[test]
fn listings_leave_out_restores_that_wait_for_updates_on_every_machine() {
    let others = vec![(
        member("fedora", true),
        Ok(vec![asleep("away", "far"), entry("launch", "repo")]),
    )];
    let here = vec![asleep("restore", "near"), command("tests", "near")];
    let queues = listed(listing(here, None, others, &[]));
    let ids: Vec<_> = (queues.entries.iter())
        .map(|listed| listed.entry.id.to_string())
        .collect();
    assert_eq!(ids, ["tests", "launch"]);
}

struct AsleepOnly;

impl crate::daemon::Queue for AsleepOnly {
    fn queue_entries(&self) -> BoxFuture<'_, Result<Vec<QueueEntry>>> {
        Box::pin(async { Ok(vec![asleep("restore", "near")]) })
    }

    fn job_entries(&self) -> Result<Vec<QueueEntry>> {
        Ok(Vec::new())
    }

    fn running_builds(&self) -> BoxFuture<'_, Result<Vec<shoal_protocol::model::RunningBuild>>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn pool_bids(&self) -> BoxFuture<'_, Result<Vec<shoal_protocol::model::PoolBid>>> {
        Box::pin(async { Ok(Vec::new()) })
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

/// A hub of this machine, laptop, and fedora, whose queue holds the
/// restore `away` of an asleep agent and a command in its space.
fn with_fedora(daemon: &mut crate::stand_in::Supplied) {
    let view = HubView {
        machine: "laptop".to_owned().into(),
        directory: shoal_protocol::hub::directory::Directory {
            machines: vec![member("laptop", true), member("fedora", true)],
            ..Default::default()
        },
        below_elsewhere: Vec::new(),
    };
    daemon.queue = Box::new(AsleepOnly);
    daemon.hub = Box::new(crate::stand_in::hub::Viewing(view));
    let fedora = vec![asleep("away", "far"), command("tests", "far")];
    daemon.relay = Box::new(Answering(Some(fedora)));
}

#[tokio::test]
async fn an_asleep_agents_restore_is_unlisted_but_named_by_its_id_on_any_machine() {
    let fixture = Fixture::supplying(with_fedora).await;
    let (coordination, daemon) = (&fixture.coordination, &*fixture.daemon);
    let here = coordination.machine_queue(daemon, Caller::root(), Location::Here);
    assert!(here.await.unwrap().entries.is_empty());
    assert!(coordination.listed_queue(daemon).await.unwrap().is_empty());
    let everywhere = coordination.queues_everywhere(daemon, Caller::root());
    let listed: Vec<_> = (everywhere.await.unwrap().entries.iter())
        .map(|listed| listed.entry.id.to_string())
        .collect();
    assert_eq!(listed, ["tests"]);

    for id in ["restore", "away"] {
        let target = coordination.queue_target(daemon, Caller::root(), id);
        let Ok(QueueTarget::Entry(target)) = target.await else {
            panic!("the restore {id} is not named by its ID");
        };
        assert_eq!(target.entry.id.to_string(), id);
    }
}
