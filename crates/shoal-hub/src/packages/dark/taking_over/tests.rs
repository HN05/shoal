use serde_json::json;
use shoal_protocol::{
    hub::{
        availability::{AvailabilitySetting, Description},
        link::Call,
        routing::HeldOutcome,
    },
    placement::snapshot::{AgentStart, Lifetime, Request},
};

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
        "parent": shoal_ids::space_ids::SpaceId::ROOT, "reported_at": 0,
    });
    space
        .as_object_mut()
        .unwrap()
        .extend(fields.as_object().unwrap().clone());
    serde_json::from_value(space).unwrap()
}

fn turn(turn: &str) -> serde_json::Value {
    json!({"space_state": {
        "presence": {"state": "ready"}, "agent": {"state": "running", "turn": turn},
        "work": {"blocked": false}, "retention": [],
    }})
}

fn start(mode: &str) -> PackageStart {
    PackageStart::new_space(Request {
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
        caller_only: Vec::new(),
        holding: Vec::new(),
    })
}

fn kept(spaces: &[&str]) -> HashMap<SpaceId, Continuation> {
    (spaces.iter())
        .map(|space| {
            let continuation = Continuation {
                start: Some(start(space)),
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

fn moved(takeovers: Vec<Takeover>) -> Vec<String> {
    (takeovers.into_iter())
        .map(|takeover| takeover.space.to_string())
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
    let kept = kept(&["working", "queued", "idle", "told", "elsewhere"]);
    let held = HashSet::from([id("told")]);
    let takeovers = movable(&directory, &dark_machine(&[]), &kept, &held);
    assert_eq!(moved(takeovers), ["queued", "told", "working"]);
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
    let kept = kept(&["talk", "idle"]);
    let mut shut_down = dark_machine(&[]);
    shut_down.busy.insert(id("talk"));
    let takeovers = movable(&directory, &shut_down, &kept, &HashSet::new());
    assert_eq!(moved(takeovers), ["talk"]);
}

#[test]
fn a_space_goes_whatever_its_package_lacks_and_says_what_that_is() {
    let dark_at = dark_machine(&[]).dark_at;
    let since = dark_at - Duration::from_secs(3 * 60 * 60);
    let directory = Directory {
        spaces: ["current", "behind", "unknown"]
            .map(|space| listed("laptop", space, turn("working")))
            .to_vec(),
        ..Directory::default()
    };
    let kept = kept(&["current", "behind", "unknown"]);
    let lags = dark_machine(&[("behind", Some(since)), ("unknown", None)]);
    let lacking: Vec<(String, Lacking)> = (movable(&directory, &lags, &kept, &HashSet::new()))
        .into_iter()
        .map(|takeover| (takeover.space.to_string(), takeover.lacking))
        .collect();
    let expected = [
        ("behind", Lacking::Since(since)),
        ("current", Lacking::Nothing),
        ("unknown", Lacking::Unknown),
    ]
    .map(|(space, lacking)| (space.to_owned(), lacking));
    assert_eq!(lacking, expected);
}

#[test]
fn the_takeover_alert_names_how_much_of_its_work_the_package_lacks() {
    let dark_at = UnixTime::from_seconds(10_000);
    let away = Away {
        machine: "laptop",
        dark_at,
        now: dark_at + Duration::from_secs(60 * 60),
    };
    let alert = |lacking, worktree| {
        let went = Went {
            label: "plan (s3)",
            lacking,
            worktree,
        };
        taken_over_message(&away, &went, "desk")
    };
    let current = alert(Lacking::Nothing, true);
    assert!(!current.contains("lacks"), "{current}");
    let since = alert(Lacking::Since(dark_at - Duration::from_secs(20 * 60)), true);
    assert!(since.contains("last 20m"), "{since}");
    assert!(since.contains("as a checkpoint"), "{since}");
    let unknown = alert(Lacking::Unknown, true);
    assert!(unknown.contains("lacks changes laptop made"), "{unknown}");
}

#[test]
fn a_chat_s_takeover_alert_promises_no_checkpoint_of_its_lacking_work() {
    let dark_at = UnixTime::from_seconds(10_000);
    let away = Away {
        machine: "laptop",
        dark_at,
        now: dark_at + Duration::from_secs(60 * 60),
    };
    let went = Went {
        label: "plan (s3)",
        lacking: Lacking::Unknown,
        worktree: false,
    };
    let chat = taken_over_message(&away, &went, "desk");
    assert!(chat.contains("which stay on laptop"), "{chat}");
    assert!(!chat.contains("checkpoint"), "{chat}");
}

#[test]
fn a_space_without_a_start_or_a_package_stays() {
    let directory = Directory {
        spaces: ["started", "unstarted", "unkept"]
            .map(|space| listed("laptop", space, turn("working")))
            .to_vec(),
        ..Directory::default()
    };
    let mut kept = kept(&["started", "unstarted"]);
    kept.get_mut(&id("unstarted")).unwrap().start = None;
    let takeovers = movable(&directory, &dark_machine(&[]), &kept, &HashSet::new());
    assert_eq!(moved(takeovers), ["started"]);
}

#[test]
fn a_space_its_machine_moved_away_stays() {
    let moved_away = json!({"space_state": {
        "presence": {"state": "moving", "phase": "delivered"},
        "agent": {"state": "running", "turn": "working"},
        "work": {"blocked": false}, "retention": [],
    }});
    let directory = Directory {
        spaces: vec![
            listed("laptop", "working", turn("working")),
            listed("laptop", "moved", moved_away),
        ],
        ..Directory::default()
    };
    let kept = kept(&["working", "moved"]);
    let takeovers = movable(&directory, &dark_machine(&[]), &kept, &HashSet::new());
    assert_eq!(moved(takeovers), ["working"]);
}

#[tokio::test]
async fn what_a_takeover_passes_to_the_hub_s_own_machine_is_delivered_there() {
    let root = tempfile::tempdir().unwrap();
    let hub = crate::packages::tests::hub(&root, "", &["laptop"]).await;
    let own = hub.own_member().await.unwrap();
    let told = json!({
        "above": "plan", "for_user": false, "delivery": "approved",
        "record": {"alert": {"kind": "approval_decided", "message": "approved", "wakes": true}},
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
    let claimer = own.clone();
    (hub.store)
        .write(move |tx| crate::directory::claim_space(tx, &claimer, &id("plan")))
        .await
        .unwrap();
    let daemon =
        (crate::stand_in::StandIn::default().without_spaces()).telling_user(&hub.notifications);
    hub.deliver_held_here(&daemon).await;
    let held = crate::test_support::held_calls(&hub.store.state());
    let [(to, call)] = &held[..] else {
        panic!("the hub held {} calls", held.len());
    };
    assert_eq!(*to, laptop);
    let Call::Expired { expired } = call.clone() else {
        panic!("the hub held another call for the sender");
    };
    assert!(
        matches!(expired.outcome, HeldOutcome::Refused { .. }),
        "{:?}",
        expired.outcome
    );
}

#[test]
fn a_space_the_hub_tried_to_take_over_stays_while_its_machine_is_dark() {
    let directory = Directory {
        spaces: vec![
            listed("laptop", "fix", turn("working")),
            listed("laptop", "talk", turn("idle")),
            listed("laptop", "plan", turn("working")),
        ],
        ..Directory::default()
    };
    let kept = kept(&["fix", "talk", "plan"]);
    let mut machine = dark_machine(&[]);
    machine.tried.insert(id("talk"));
    let takeovers = movable(&directory, &machine, &kept, &HashSet::new());
    assert_eq!(moved(takeovers), ["fix", "plan"]);
}

async fn tried(hub: &Hub, member: &MemberId) -> HashSet<SpaceId> {
    let dark = dark_machines(&hub.store.state());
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
            super::super::record_tried(tx, &member, &[id("fix"), id("talk")]);
            Ok(())
        })
        .await
        .unwrap();
    hub.store.shutdown().await;
    drop(hub);
    let config = shoal_core::config::Config::default();
    let hub = crate::stand_in::hub(&root, config).await;
    assert_eq!(tried(&hub, &desk).await, [id("fix"), id("talk")].into());
    hub.try_again(&desk, vec![id("fix")]).await;
    assert_eq!(tried(&hub, &desk).await, [id("talk")].into());
    hub.hear_back(&desk).await;
    let left = hub.store.state().all::<super::super::TriedKind>().count();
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
    let dark = dark_machines(&hub.store.state());
    let due_after = |minutes: u64, connected: &[&MemberId]| {
        let connected = connected.iter().map(|member| (*member).clone()).collect();
        let now = dark_at + Duration::from_secs(minutes * 60);
        let due = due(dark.clone(), &connected, now).into_iter();
        let mut due: Vec<String> = due.map(|machine| machine.member.to_string()).collect();
        due.sort();
        due
    };
    assert_eq!(due_after(14, &[]), Vec::<String>::new());
    assert_eq!(due_after(15, &[]), ["desk"]);
    assert_eq!(due_after(29, &[]), ["desk"]);
    assert_eq!(due_after(30, &[]), ["desk", "laptop"]);
    assert_eq!(due_after(30, &[&laptop]), ["desk"]);
    hub.hear_back(&laptop).await;
    let dark = dark_machines(&hub.store.state());
    assert_eq!(dark.len(), 1);
}
