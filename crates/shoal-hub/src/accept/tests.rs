use std::time::Duration;

use crate::{
    identity::{Identity, KeyPair},
    members, presence,
    stand_in::{self, StandIn},
    time::UnixTime,
};
use shoal_core::config::Config;
use shoal_core::test_support::stalls::guard;
use shoal_protocol::hub::link::RefusalReason;

fn hub_config() -> Config {
    let config = "[machine.hub]\nenabled = true\nlisten = \"127.0.0.1:0\"\n";
    Config::from_toml(config).unwrap()
}

pub(super) async fn hub_with_laptop(
    root: &tempfile::TempDir,
) -> (
    std::sync::Arc<crate::Hub>,
    shoal_protocol::hub::Member,
    Identity,
) {
    let hub = stand_in::hub(root, hub_config()).await;
    let own = hub.hub_identity().await.unwrap().public.clone();
    let identity = Identity::new(&KeyPair::generate().unwrap()).unwrap();
    let key = identity.public.clone();
    let laptop = (hub.store)
        .write(move |tx| {
            let id = members::join(tx, "laptop", &key)?;
            Ok(members::find(&tx.state(), &id, &own).unwrap().member)
        })
        .await
        .unwrap();
    (hub, laptop, identity)
}

#[tokio::test]
async fn a_revocation_after_an_admission_read_the_member_refuses_its_link() {
    let root = tempfile::tempdir().unwrap();
    let (hub, laptop, _) = hub_with_laptop(&root).await;
    let id = laptop.id.clone();
    (hub.store)
        .write(move |tx| members::revoke(tx, &id))
        .await
        .unwrap();

    let daemon = StandIn::default();
    let registered = hub.register_link(&daemon, &laptop, "laptop");
    let Err(refused) = registered.await.unwrap() else {
        panic!("registered the link of a revoked member");
    };

    assert_eq!(refused.reason, RefusalReason::Revoked);
    assert!(hub.links.connected().is_empty());
}

#[tokio::test]
async fn a_revocation_once_an_admission_registered_the_link_ends_it() {
    let root = tempfile::tempdir().unwrap();
    let (hub, laptop, _) = hub_with_laptop(&root).await;
    let daemon = StandIn::default();
    let registered = hub.register_link(&daemon, &laptop, "laptop");
    let registration = registered.await.unwrap().unwrap();

    hub.revoke_member("laptop", None).await.unwrap();

    guard("the registration's stop", registration.stopped()).await;
}

#[tokio::test]
async fn the_end_of_the_hub_role_before_a_link_registered_refuses_it() {
    let root = tempfile::tempdir().unwrap();
    let (hub, laptop, _) = hub_with_laptop(&root).await;
    hub.config.publish(Config::default());

    let daemon = StandIn::default();
    let registered = hub.register_link(&daemon, &laptop, "laptop");
    let Err(refused) = registered.await.unwrap() else {
        panic!("registered a link once the hub role ended");
    };

    assert_eq!(refused.reason, RefusalReason::NotHub);
    assert!(hub.links.connected().is_empty());
}

#[tokio::test]
async fn an_exiting_hub_refuses_another_release_as_restarting() {
    let root = tempfile::tempdir().unwrap();
    let (hub, laptop, _) = hub_with_laptop(&root).await;
    let _held = hub.gates.hold_back(shoal_protocol::protocol::Exit::Restart);
    let opening = serde_json::json!({
        "version": "0.0.1",
        "intent": { "connect": { "member": laptop.id } },
    });

    let (mut ours, _theirs) = crate::transport::tests::pair();
    let daemon = StandIn::default();
    let handshake = hub.handshake(
        &daemon,
        &mut ours,
        shoal_protocol::protocol::VERSION,
        opening,
    );

    let Ok(Err(super::Unproven::Refused(refusal))) = handshake.await else {
        panic!("the exiting hub refused the other release with its version");
    };
    assert_eq!(refusal.reason, RefusalReason::Restarting);
}

#[tokio::test]
async fn a_machine_that_stays_away_after_the_hub_restarts_was_last_seen_at_the_hub_s_last_mark() {
    let root = tempfile::tempdir().unwrap();
    let (hub, laptop, _) = hub_with_laptop(&root).await;
    let daemon = StandIn::default();
    let registered = hub.register_link(&daemon, &laptop, "laptop");
    let registration = registered.await.unwrap().unwrap();
    let opened = UnixTime::from_seconds(1);
    let id = laptop.id.clone();
    (hub.store)
        .write(move |tx| presence::mark(tx, &id, opened))
        .await
        .unwrap();

    let before_mark = UnixTime::now();
    let marked = async {
        while last_seen(&hub, &laptop) == Some(opened) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::select! {
        () = hub.keep_marking_presence(&daemon) => panic!("the presence loop ended"),
        () = guard("the hub's next presence mark", marked) => {}
    }
    let mark = last_seen(&hub, &laptop);
    assert!(mark >= Some(before_mark), "{mark:?}");
    // The hub stops before it records the link's end.
    hub.store.shutdown().await;
    drop(registration);
    drop(hub);

    let hub = stand_in::hub(&root, hub_config()).await;
    hub.mark_presence().await.unwrap();
    let overview = hub.local_hub_overview(&daemon).await.unwrap();
    let away = (overview.members.iter()).find(|member| member.id == laptop.id);
    let away = away.unwrap();
    assert!(!away.connected);
    assert_eq!(away.last_seen, mark);
}

fn last_seen(hub: &crate::Hub, member: &shoal_protocol::hub::Member) -> Option<UnixTime> {
    let state = hub.store.state();
    members::record::stored(&state, &member.id).and_then(|stored| stored.last_seen)
}
