use std::sync::{Arc, Mutex};

use shoal_core::config::Config;
use shoal_ids::member_ids::MemberNumber;
use shoal_protocol::hub::FetchedFrom;

use super::*;
use crate::{
    identity::{Identity, KeyPair},
    stand_in::{self, StandIn},
    test_support::{answering, linked},
};

/// The hub, named `shoal-test-hub` whatever the host's name, with the
/// machine `laptop` and the device `phone` joined.
async fn hub() -> (tempfile::TempDir, Arc<Hub>) {
    let root = tempfile::tempdir().unwrap();
    let config = "[machine.hub]\nenabled = true\nlisten = \"127.0.0.1:0\"\n";
    let hub = stand_in::hub(&root, Config::from_toml(config).unwrap()).await;
    let own = hub.own_member().await.unwrap();
    (hub.store)
        .write(move |tx| members::rename(tx, &own, "shoal-test-hub"))
        .await
        .unwrap();
    for (kind, name) in [
        (MemberKind::Machine, "laptop"),
        (MemberKind::Device, "phone"),
    ] {
        let key = Identity::new(&KeyPair::generate().unwrap()).unwrap().public;
        (hub.store)
            .write(move |tx| members::join(tx, kind, name, &key).map(drop))
            .await
            .unwrap();
    }
    (root, hub)
}

/// The hub's members, as the hub lists them.
async fn listed(hub: &Hub) -> Vec<Member> {
    let own = hub.hub_identity().await.unwrap().public.clone();
    (hub.store)
        .read(move |tx| members::list(tx, &own))
        .await
        .unwrap()
}

async fn named(hub: &Hub, name: &str) -> Member {
    let members = listed(hub).await;
    (members.into_iter())
        .find(|member| member.name == name)
        .unwrap()
}

/// Why the hub refuses to rename `selector` to `name`.
async fn refused(hub: &Arc<Hub>, selector: &str, name: &str) -> String {
    let error = hub.rename_member(selector, name).await.unwrap_err();
    format!("{error:#}")
}

#[test]
fn a_name_is_one_short_line_that_reads_as_no_number() {
    assert_eq!(checked_name("  desk  ").unwrap(), "desk");
    let longest = "é".repeat(MAX_NAME_CHARS);
    assert_eq!(checked_name(&longest).unwrap(), longest);
    for (name, refusal) in [
        ("", "empty"),
        ("   ", "empty"),
        ("desk\nlaptop", "control"),
        (&*"é".repeat(MAX_NAME_CHARS + 1), "at most"),
        ("42", "digits"),
        ("m2", "selector"),
    ] {
        let error = checked_name(name).unwrap_err().to_string();
        assert!(error.contains(refusal), "{name:?}: {error}");
    }
}

#[tokio::test]
async fn renaming_changes_the_name_the_hub_lists_and_selects() {
    let (_root, hub) = hub().await;
    let laptop = named(&hub, "laptop").await;

    let renamed = hub.rename_member("laptop", "desk").await.unwrap();

    assert_eq!(renamed.previous, "laptop");
    assert_eq!(
        (renamed.member.id.clone(), renamed.member.name),
        (laptop.id.clone(), "desk".into())
    );
    assert_eq!(named(&hub, "desk").await.id, laptop.id);
    let own = hub.hub_identity().await.unwrap().public.clone();
    let selected = (hub.store).read(move |tx| members::select(tx, "desk", &own));
    assert_eq!(selected.await.unwrap().id, laptop.id);
}

#[tokio::test]
async fn the_hub_renames_its_own_machine_and_devices() {
    let (_root, hub) = hub().await;
    let own = hub.own_member().await.unwrap();

    hub.rename_member(own.as_str(), "hub").await.unwrap();
    hub.rename_member("phone", "tablet").await.unwrap();

    let members = listed(&hub).await;
    let names: Vec<_> = members.iter().map(|member| member.name.as_str()).collect();
    assert_eq!(names, ["hub", "laptop", "tablet"]);
    assert!(members[0].hub);
}

#[tokio::test]
async fn renaming_refuses_a_name_that_would_select_another_member() {
    let (_root, hub) = hub().await;
    let phone = named(&hub, "phone").await;

    for (name, refusal) in [
        ("phone", "another machine or device"),
        (phone.id.as_str(), "a member's ID"),
        ("7", "digits"),
    ] {
        let error = refused(&hub, "laptop", name).await;
        assert!(error.contains(refusal), "{name}: {error}");
    }
    // Its own name is no other member's.
    hub.rename_member("laptop", "laptop").await.unwrap();
    assert_eq!(named(&hub, "laptop").await.name, "laptop");
}

#[tokio::test]
async fn renaming_a_machine_names_the_settings_others_fetched_from_it() {
    let (_root, hub) = hub().await;
    let laptop = named(&hub, "laptop").await;
    let own = hub.own_member().await.unwrap();
    let daemon: Arc<dyn Daemon> = Arc::new(StandIn::default());
    let call = Call::Value {
        machine: own.to_string(),
        setting: "machine.proxies.gateway.key".into(),
        command: vec!["printf".into(), "sk-hub".into()],
    };
    let link = linked();
    let (_, answering) = crate::streams::exchange();
    hub.answer_member(&daemon, &laptop, call, (&link.opener, answering))
        .await;

    let renamed = hub.rename_member(own.as_str(), "hub").await.unwrap();

    let fetched: Vec<_> = (renamed.fetched_from.iter())
        .map(
            |FetchedFrom {
                 setting, requester, ..
             }| (setting.as_str(), requester.as_str()),
        )
        .collect();
    assert_eq!(fetched, [("machine.proxies.gateway.key", "laptop")]);
    let renamed = hub.rename_member("laptop", "desk").await.unwrap();
    assert!(renamed.fetched_from.is_empty());
}

#[tokio::test]
async fn the_hub_tells_a_connected_machine_its_new_name() {
    let (_root, hub) = hub().await;
    let laptop = named(&hub, "laptop").await;
    let heard = Arc::new(Mutex::new(Vec::new()));
    let link = answering({
        let heard = heard.clone();
        move |call| {
            heard.lock().unwrap().push(call);
            Reply::Delivered
        }
    });
    let registration = hub.links.register(&laptop.id, "laptop").unwrap();
    registration.serve_calls(link.opener.clone());

    hub.rename_member("laptop", "desk").await.unwrap();

    let heard = heard.lock().unwrap();
    let [Call::Named { member, name, .. }] = heard.as_slice() else {
        panic!("expected one name, not {heard:?}");
    };
    assert_eq!((member, name.as_str()), (&laptop.id, "desk"));
}

/// A machine joined to a stand-in hub as `laptop`, with its link.
async fn joined_machine() -> (tempfile::TempDir, Arc<Hub>, crate::test_support::Linked) {
    let root = tempfile::tempdir().unwrap();
    let machine = stand_in::hub(&root, Config::default()).await;
    let link = crate::test_support::join_stand_in(&machine, "laptop", |_| Reply::Delivered).await;
    (root, machine, link)
}

/// Have `machine` answer the hub's name `name` of `revision` on `calls`.
async fn told(machine: &Arc<Hub>, calls: &Arc<Calls>, name: &str, revision: u64) {
    let call = Call::Named {
        member: MemberId::from("laptop".to_owned()),
        name: name.into(),
        revision,
    };
    let daemon: Arc<dyn Daemon> = Arc::new(StandIn::default());
    let (reply, _) = (machine.clone())
        .answer_from_hub(daemon, call, (calls.clone(), crate::streams::exchange().1))
        .await;
    assert!(matches!(reply, Reply::Delivered), "{reply:?}");
}

async fn own_name(machine: &Hub) -> String {
    let joined = machine.store.read(|db| membership::load(db)).await.unwrap();
    joined.unwrap().membership.name
}

#[tokio::test]
async fn a_joined_machine_keeps_the_newest_name_its_link_brings() {
    let (_root, machine, link) = joined_machine().await;

    told(&machine, &link.opener, "desk", 2).await;
    assert_eq!(own_name(&machine).await, "desk");
    // An older call that finishes late changes nothing.
    told(&machine, &link.opener, "laptop", 1).await;
    assert_eq!(own_name(&machine).await, "desk");
}

#[tokio::test]
async fn a_joined_machine_ignores_a_name_from_a_link_another_replaced() {
    let (_root, machine, old) = joined_machine().await;
    // A reconnect: the welcome of the new link gave the newest name.
    let new = linked();
    crate::test_support::serve_welcomed(&machine, new.opener.clone()).await;

    told(&machine, &old.opener, "desk", 9).await;
    assert_eq!(own_name(&machine).await, "laptop");
    told(&machine, &new.opener, "studio", 1).await;
    assert_eq!(own_name(&machine).await, "studio");
}

#[tokio::test]
async fn a_name_from_a_replaced_link_written_after_the_new_welcome_changes_nothing() {
    let (_root, machine, link) = joined_machine().await;
    let old = machine.member.link_of(&link.opener).unwrap();
    // The new link's welcome lands after the old link's call checked that
    // its link was open, and before its write.
    let new = machine.member.next_link();
    let member = MemberId::from("laptop".to_owned());
    (machine.store)
        .write(move |tx| {
            membership::welcomed(tx, &member, MemberNumber::default(), "studio", new)?;
            membership::named(tx, &member, "desk", old, 9)
        })
        .await
        .unwrap();

    assert_eq!(own_name(&machine).await, "studio");
}

#[tokio::test]
async fn a_machine_renamed_while_it_connects_hears_its_name_once_served() {
    let (_root, hub) = hub().await;
    let welcomed = named(&hub, "laptop").await;
    let heard = Arc::new(Mutex::new(Vec::new()));
    let link = answering({
        let heard = heard.clone();
        move |call| {
            heard.lock().unwrap().push(call);
            Reply::Delivered
        }
    });
    // Renamed after its welcome, before its link served the hub's calls.
    hub.rename_member("laptop", "desk").await.unwrap();
    let registration = hub.links.register(&welcomed.id, "laptop").unwrap();
    registration.serve_calls(link.opener.clone());

    hub.clone().tell_name_since_welcome(welcomed.clone()).await;
    let mut current = welcomed.clone();
    current.name = "desk".into();
    hub.clone().tell_name_since_welcome(current).await;

    let heard = heard.lock().unwrap();
    let [Call::Named { member, name, .. }] = heard.as_slice() else {
        panic!("expected one name, not {heard:?}");
    };
    assert_eq!((member, name.as_str()), (&welcomed.id, "desk"));
}

#[tokio::test]
async fn a_machine_hears_concurrent_renames_in_the_order_the_hub_records_them() {
    let (_root, hub) = hub().await;
    let welcomed = named(&hub, "laptop").await;
    let heard = Arc::new(Mutex::new(Vec::new()));
    let link = answering({
        let heard = heard.clone();
        move |call| {
            if let Call::Named { name, .. } = call {
                heard.lock().unwrap().push(name);
            }
            Reply::Delivered
        }
    });
    let registration = hub.links.register(&welcomed.id, "laptop").unwrap();
    registration.serve_calls(link.opener.clone());

    let id = welcomed.id.clone();
    let renames = ["desk", "studio", "attic"].map(|name| hub.rename_member(id.as_str(), name));
    let welcome = hub.clone().tell_name_since_welcome(welcomed);
    let (renamed, ()) = tokio::join!(futures_util::future::join_all(renames), welcome);
    renamed.into_iter().collect::<Result<Vec<_>>>().unwrap();

    let members = listed(&hub).await;
    let recorded = members.iter().find(|member| member.id == id).unwrap();
    let heard = heard.lock().unwrap();
    assert_eq!(heard.last(), Some(&recorded.name), "heard {heard:?}");
}

#[tokio::test]
async fn the_hub_tells_a_machine_its_name_again_until_it_keeps_it() {
    let (_root, hub) = hub().await;
    let laptop = named(&hub, "laptop").await;
    let (heard, mut hearing) = tokio::sync::mpsc::unbounded_channel();
    let calls = std::sync::atomic::AtomicUsize::new(0);
    // The machine cannot keep the first name it hears, as with a full disk.
    let link = answering(move |call| {
        let Call::Named { name, .. } = call else {
            return Reply::Delivered;
        };
        heard.send(name).unwrap();
        match calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed) {
            0 => Reply::Failed {
                message: "the disk is full".into(),
            },
            _ => Reply::Delivered,
        }
    });
    let registration = hub.links.register(&laptop.id, "laptop").unwrap();
    registration.serve_calls(link.opener.clone());

    hub.rename_member("laptop", "desk").await.unwrap();

    let mut names = Vec::new();
    for _ in 0..2 {
        let name = tokio::time::timeout(stand_in::HANG, hearing.recv()).await;
        names.push(name.unwrap().unwrap());
    }
    assert_eq!(names, ["desk", "desk"]);
}

#[tokio::test]
async fn telling_a_name_is_tried_again_while_its_claim_cannot_be_recorded() {
    let (_root, hub) = hub().await;
    let laptop = named(&hub, "laptop").await;
    let link = answering(|_| Reply::Delivered);
    let registration = hub.links.register(&laptop.id, "laptop").unwrap();
    registration.serve_calls(link.opener.clone());
    // As when the store fails to write.
    let moved = |from: &'static str, to: &'static str| {
        let sql = format!("ALTER TABLE {from} RENAME TO {to}");
        (hub.store).write(move |tx| Ok(tx.execute_batch(&sql)?))
    };
    moved("claims", "claims_away").await.unwrap();

    let failed = hub.told_recorded_name(&laptop.id).await;
    moved("claims_away", "claims").await.unwrap();
    let recovered = hub.told_recorded_name(&laptop.id).await;

    assert_eq!((failed, recovered), (false, true));
}
