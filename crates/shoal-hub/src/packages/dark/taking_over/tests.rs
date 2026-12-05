use serde_json::json;
use shoal_protocol::hub::{
    availability::{AvailabilitySetting, Description},
    link::Call,
    routing::HeldOutcome,
};
use shoal_schedule::placement::snapshot::{AgentStart, Lifetime};

use super::*;

fn id(id: &str) -> SpaceId {
    SpaceId::from(id.to_owned())
}

fn listed(machine: &str, id: &str, fields: serde_json::Value) -> Listed {
    let mut space = json!({
        "machine": machine,
        "id": id,
        "number": 1,
        "name": id,
        "status": "inactive",
        "reported_at": 0,
    });
    space
        .as_object_mut()
        .unwrap()
        .extend(fields.as_object().unwrap().clone());
    serde_json::from_value(space).unwrap()
}

/// The fields of a listed space whose running agent reports `turn`.
fn turn(turn: &str) -> serde_json::Value {
    json!({"space_state": {
        "presence": {"state": "ready"}, "agent": {"state": "running", "turn": turn},
        "work": {"blocked": false}, "retention": [],
    }})
}

fn start(mode: &str) -> Request {
    Request {
        origin: None,
        base: None,
        agent: Some(AgentStart {
            agent: Some("claude".into()),
            mode: Some(mode.into()),
            ..AgentStart::default()
        }),
        lifetime: Lifetime::Lasting,
        caller: MemberId::from(String::new()),
        parent: None,
        skipped: Vec::new(),
        origin_elsewhere: false,
    }
}

/// A package kept for each of `spaces`, with a start, or for a chat the
/// workspace whose worktree it runs in.
fn kept(spaces: &[(&str, Option<&str>)]) -> HashMap<SpaceId, Continuation> {
    (spaces.iter())
        .map(|(space, within)| {
            let continuation = Continuation {
                start: Some(start(space)),
                within: within.map(id),
            };
            (id(space), continuation)
        })
        .collect()
}

fn dark_machine(lags: &[(&str, Option<UnixTime>)]) -> DarkMachine {
    DarkMachine {
        member: MemberId::from("laptop".to_owned()),
        dark_at: UnixTime::from_seconds(10_000),
        wait: TakeoverAfter::default().duration(),
        busy: HashSet::new(),
        tried: HashSet::new(),
        lags: (lags.iter())
            .map(|(space, since)| (id(space), *since))
            .collect(),
    }
}

/// The spaces of each group that goes, in order.
fn moved(groups: Vec<Group>) -> Vec<Vec<String>> {
    (groups.into_iter())
        .map(|group| group.spaces.iter().map(|id| id.to_string()).collect())
        .collect()
}

#[test]
fn a_space_with_work_goes_and_an_idle_one_stays_until_an_update_waits_for_it() {
    let directory = Directory {
        spaces: vec![
            listed("laptop", "working", turn("working")),
            listed("laptop", "queued", json!({"status": "queued"})),
            listed("laptop", "idle", turn("idle")),
            listed("laptop", "told", turn("idle")),
            listed("desk", "elsewhere", turn("working")),
        ],
        ..Directory::default()
    };
    let kept = kept(&[
        ("working", None),
        ("queued", None),
        ("idle", None),
        ("told", None),
        ("elsewhere", None),
    ]);
    let held = HashSet::from([id("told")]);
    let groups = movable(&directory, &dark_machine(&[]), &kept, &held);
    assert_eq!(moved(groups), [["queued"], ["told"], ["working"]]);
}

#[test]
fn a_space_busy_before_a_shutdown_goes_though_its_last_report_shows_it_stopped() {
    let directory = Directory {
        spaces: vec![
            listed("laptop", "talk", json!({"status": "stopped"})),
            listed("laptop", "idle", json!({"status": "stopped"})),
        ],
        ..Directory::default()
    };
    let kept = kept(&[("talk", None), ("idle", None)]);
    let mut shut_down = dark_machine(&[]);
    shut_down.busy.insert(id("talk"));
    let groups = movable(&directory, &shut_down, &kept, &HashSet::new());
    assert_eq!(moved(groups), [["talk"]]);
}

#[test]
fn a_package_that_lags_too_far_or_by_an_unknown_time_keeps_its_space() {
    let dark_at = dark_machine(&[]).dark_at;
    let directory = Directory {
        spaces: ["current", "behind", "far", "unknown"]
            .map(|space| listed("laptop", space, turn("working")))
            .to_vec(),
        ..Directory::default()
    };
    let kept = kept(&[
        ("current", None),
        ("behind", None),
        ("far", None),
        ("unknown", None),
    ]);
    let lags = dark_machine(&[
        ("behind", Some(dark_at - Duration::from_secs(14 * 60))),
        ("far", Some(dark_at - LAG_LIMIT)),
        ("unknown", None),
    ]);
    let groups = movable(&directory, &lags, &kept, &HashSet::new());
    assert_eq!(moved(groups), [["behind"], ["current"]]);
}

#[test]
fn a_chat_in_a_worktree_goes_after_its_workspace_and_only_with_it() {
    let directory = Directory {
        spaces: vec![
            listed("laptop", "fix", json!({"worktree": {}})),
            listed("laptop", "fix-chat", turn("working")),
            listed("laptop", "plan", {
                let mut fields = turn("working");
                fields["worktree"] = json!({});
                fields
            }),
            listed("laptop", "plan-chat", json!({})),
        ],
        ..Directory::default()
    };
    let kept = kept(&[
        ("fix", None),
        ("fix-chat", Some("fix")),
        ("plan", None),
        ("plan-chat", Some("plan")),
    ]);
    // The chat's work takes its workspace along.
    let groups = movable(&directory, &dark_machine(&[]), &kept, &HashSet::new());
    assert_eq!(moved(groups), [["fix", "fix-chat"], ["plan", "plan-chat"]]);
    // A chat whose package lags too far keeps its workspace too.
    let lagging = dark_machine(&[("plan-chat", None)]);
    let groups = movable(&directory, &lagging, &kept, &HashSet::new());
    assert_eq!(moved(groups), [["fix", "fix-chat"]]);
}

#[test]
fn a_space_without_a_start_or_a_package_stays() {
    let directory = Directory {
        spaces: ["started", "unstarted", "unkept"]
            .map(|space| listed("laptop", space, turn("working")))
            .to_vec(),
        ..Directory::default()
    };
    let mut kept = kept(&[("started", None), ("unstarted", None)]);
    kept.get_mut(&id("unstarted")).unwrap().start = None;
    let groups = movable(&directory, &dark_machine(&[]), &kept, &HashSet::new());
    assert_eq!(moved(groups), [["started"]]);
}

#[tokio::test]
async fn what_a_takeover_passes_to_the_hub_s_own_machine_is_delivered_there() {
    let root = tempfile::tempdir().unwrap();
    let hub = crate::packages::tests::hub(&root, "", &["laptop"]).await;
    let own = hub.own_member().await.unwrap();
    let told = json!({
        "above": "plan", "for_user": false, "delivery": "approved",
        "record": {"alert": {"kind": "approval_decided", "message": "approved"}},
    });
    let call = Call::Tell {
        told: serde_json::from_value(told).unwrap(),
    };
    let held = crate::queue::Held {
        sender: MemberId::from("laptop".to_owned()),
        sender_space: None,
        call,
        summary: "a message".to_owned(),
    };
    let now = UnixTime::now();
    (hub.store)
        .write(move |tx| {
            let laptop = MemberId::from("laptop".to_owned());
            crate::queue::push(tx, &laptop, &held, now, now + Duration::from_secs(60))
        })
        .await
        .unwrap();
    let laptop = MemberId::from("laptop".to_owned());
    let daemon =
        (crate::stand_in::StandIn::default().without_spaces()).telling_user(&hub.notifications);
    (hub.redirect_held(&daemon, &id("plan"), (&laptop, &own))).await;
    // The call moved to the hub's own machine and was answered there, which
    // refused it; the sender, asleep, is held word of the refusal.
    let held: Vec<(MemberId, String)> = (hub.store)
        .read(move |tx| {
            let mut rows = tx.prepare("SELECT member_id, call FROM hub_queue ORDER BY seq")?;
            let rows = rows.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
        .await
        .unwrap();
    let [(to, call)] = &held[..] else {
        panic!("the hub held {} calls", held.len());
    };
    assert_eq!(*to, laptop);
    let Call::Expired { expired } = crate::test_support::kept_message(call) else {
        panic!("the hub held another call for the sender");
    };
    assert!(
        matches!(expired.outcome, HeldOutcome::Refused { .. }),
        "{:?}",
        expired.outcome
    );
}

#[test]
fn a_group_the_hub_tried_to_take_over_stays_while_its_machine_is_dark() {
    let directory = Directory {
        spaces: vec![
            listed("laptop", "fix", turn("working")),
            listed("laptop", "talk", turn("idle")),
            listed("laptop", "plan", turn("working")),
        ],
        ..Directory::default()
    };
    let kept = kept(&[("fix", None), ("talk", Some("fix")), ("plan", None)]);
    let mut machine = dark_machine(&[]);
    machine.tried.insert(id("talk"));
    let groups = movable(&directory, &machine, &kept, &HashSet::new());
    assert_eq!(moved(groups), [["plan"]]);
}

/// The spaces the hub records it tried to take over from the dark
/// machine `member`.
async fn tried(hub: &Hub, member: &MemberId) -> HashSet<SpaceId> {
    let dark = hub.store.read(dark_machines).await.unwrap();
    (dark.into_iter())
        .find(|machine| &machine.member == member)
        .map(|machine| machine.tried)
        .unwrap_or_default()
}

#[tokio::test]
async fn a_tried_takeover_outlasts_a_restart_until_no_machine_could_take_the_space() {
    let root = tempfile::tempdir().unwrap();
    let hub = crate::packages::tests::hub(&root, "", &["desk"]).await;
    let desk = MemberId::from("desk".to_owned());
    let member = desk.clone();
    (hub.store)
        .write(move |tx| {
            super::super::record(tx, &member, UnixTime::from_seconds(10_000), (&[], &[]))?;
            record_tried(tx, &member, &[id("fix"), id("talk")])
        })
        .await
        .unwrap();
    drop(hub);
    let config = shoal_core::config::Config::default();
    let hub = crate::stand_in::hub(&root, config).await;
    assert_eq!(tried(&hub, &desk).await, [id("fix"), id("talk")].into());
    hub.try_again(&desk, vec![id("fix")]).await;
    assert_eq!(tried(&hub, &desk).await, [id("talk")].into());
    hub.hear_back(&desk).await;
    let left: i64 = (hub.store)
        .read(|tx| Ok(tx.query_row("SELECT COUNT(*) FROM hub_dark_tried", [], |row| row.get(0))?))
        .await
        .unwrap();
    assert_eq!(left, 0);
}

#[tokio::test]
async fn a_dark_machine_is_due_once_it_stayed_away_the_wait_it_reported() {
    let root = tempfile::tempdir().unwrap();
    let hub = crate::packages::tests::hub(&root, "", &["laptop", "desk"]).await;
    let (laptop, desk) = (
        MemberId::from("laptop".to_owned()),
        MemberId::from("desk".to_owned()),
    );
    let description = Description {
        battery: true,
        availability: AvailabilitySetting::Intermittent,
        takeover_after_minutes: TakeoverAfter::from_minutes(30),
    };
    hub.describe_member(&laptop, description).await.unwrap();
    // Both went dark at one moment, which the waits count from.
    let dark_at = UnixTime::from_seconds(10_000);
    let dark_ones = [laptop.clone(), desk.clone()];
    (hub.store)
        .write(move |tx| {
            for member in &dark_ones {
                super::super::record(tx, member, dark_at, (&[], &[]))?;
            }
            Ok(())
        })
        .await
        .unwrap();
    let dark = hub.store.read(dark_machines).await.unwrap();
    let due_after = |minutes: u64, connected: &[&MemberId]| {
        let connected = connected.iter().map(|member| (*member).clone()).collect();
        let now = dark_at + Duration::from_secs(minutes * 60);
        let due = due(dark.clone(), &connected, now).into_iter();
        let mut due: Vec<String> = due.map(|machine| machine.member.to_string()).collect();
        due.sort();
        due
    };
    // The desk never said how long to wait for it, so the hub waits 15
    // minutes.
    assert_eq!(due_after(14, &[]), Vec::<String>::new());
    assert_eq!(due_after(15, &[]), ["desk"]);
    assert_eq!(due_after(29, &[]), ["desk"]);
    assert_eq!(due_after(30, &[]), ["desk", "laptop"]);
    // A machine whose link opened again is due no more.
    assert_eq!(due_after(30, &[&laptop]), ["desk"]);
    hub.hear_back(&laptop).await;
    let dark = hub.store.read(dark_machines).await.unwrap();
    assert_eq!(dark.len(), 1);
}
