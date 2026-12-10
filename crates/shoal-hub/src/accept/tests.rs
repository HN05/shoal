use crate::{
    identity::{Identity, KeyPair},
    members,
    stand_in::{self, StandIn},
};
use shoal_core::config::Config;
use shoal_protocol::hub::link::RefusalReason;

/// The hub, with the machine `laptop` joined, and the laptop's key.
pub(super) async fn hub_with_laptop(
    root: &tempfile::TempDir,
) -> (
    std::sync::Arc<crate::Hub>,
    shoal_protocol::hub::Member,
    Identity,
) {
    let config = "[machine.hub]\nenabled = true\nlisten = \"127.0.0.1:0\"\n";
    let hub = stand_in::hub(root, Config::from_toml(config).unwrap()).await;
    let own = hub.hub_identity().await.unwrap().public.clone();
    let identity = Identity::new(&KeyPair::generate().unwrap()).unwrap();
    let key = identity.public.clone();
    let kind = shoal_protocol::hub::MemberKind::Machine;
    let laptop = (hub.store)
        .write(move |tx| {
            let id = members::join(tx, kind, "laptop", &key)?;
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

    tokio::time::timeout(stand_in::HANG, registration.stopped())
        .await
        .unwrap();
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
