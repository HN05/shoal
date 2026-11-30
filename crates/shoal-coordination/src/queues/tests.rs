use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_ids::member_ids::MemberId;
use shoal_protocol::alerts::{Alert, AlertKind};
use shoal_protocol::hub::alerts::AlertMarks;
use shoal_protocol::hub::directory::{RegisteredRepository, RepositoryOrigin};
use shoal_protocol::protocol::Body;

use super::*;
use crate::daemon::{PassedUp, Relay};
use crate::stand_in::Fixture;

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
    let others = vec![
        (member("fedora", true), Ok(vec![entry("away", "repo")])),
        (
            member("mac", true),
            Err("machine mac is offline".to_owned()),
        ),
    ];
    // Each machine numbers its repositories itself, so two give one ID.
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
    let queues = listing(vec![entry("near", "repo")], None, Vec::new(), &[]);
    assert_eq!(queues.entries.len(), 1);
    assert!(queues.entries[0].here && queues.entries[0].machine.is_none());
}

#[tokio::test]
async fn an_offline_machine_is_unreachable_without_being_asked() {
    // `Absent` fails the test should the hub be asked.
    let fixture = Fixture::new().await;
    let answer = other_queue(&*fixture.daemon, &member("mac", false), None).await;
    let error = answer.unwrap_err();
    assert!(error.contains("machine mac is offline"), "{error}");
}

/// Another machine that never answers.
struct Silent;

impl Relay for Silent {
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
        _: Option<&'a Caller>,
    ) -> BoxFuture<'a, Result<Body>> {
        Box::pin(std::future::pending())
    }

    fn ask_machine_or_hold<'a>(
        &'a self,
        machine: &'a Member,
        operation: Operation,
        caller: Option<&'a Caller>,
    ) -> BoxFuture<'a, Result<Body>> {
        Absent.ask_machine_or_hold(machine, operation, caller)
    }

    fn pass_up<'a>(
        &'a self,
        above: shoal_ids::space_ids::SpaceId,
        event: PassedUp<'a>,
    ) -> BoxFuture<'a, Result<()>> {
        Absent.pass_up(above, event)
    }

    fn mark_alerts_elsewhere<'a>(
        &'a self,
        machine: &'a MemberId,
        marks: AlertMarks,
    ) -> BoxFuture<'a, Result<()>> {
        Absent.mark_alerts_elsewhere(machine, marks)
    }

    fn withdraw_elsewhere<'a>(
        &'a self,
        machine: &'a MemberId,
        id: i64,
        seq: Option<i64>,
        caller: Option<&'a Caller>,
    ) -> BoxFuture<'a, Result<Alert>> {
        Absent.withdraw_elsewhere(machine, id, seq, caller)
    }
}

#[tokio::test]
async fn a_machine_that_does_not_answer_in_time_is_unreachable() {
    let fixture = Fixture::supplying(|daemon| daemon.relay = Box::new(Silent)).await;
    tokio::time::pause();
    let answer = other_queue(&*fixture.daemon, &member("fedora", true), None).await;
    let error = answer.unwrap_err();
    assert!(error.contains("fedora did not answer within 5"), "{error}");
}
