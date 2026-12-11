use std::sync::{Arc, Mutex};

use shoal_core::config::Config;
use shoal_ids::{device_ids::DeviceId, member_ids::MemberId};
use shoal_protocol::hub::link::{Call, Reply};

use crate::{
    Hub,
    identity::{Identity, KeyPair},
    members,
    stand_in::{self, HANG, StandIn},
    test_support::answering,
};

/// The hub, with the machine `laptop` joined.
async fn hub() -> (tempfile::TempDir, Arc<Hub>, MemberId) {
    let root = tempfile::tempdir().unwrap();
    let config = "[machine.hub]\nenabled = true\nlisten = \"127.0.0.1:0\"\n";
    let hub = stand_in::hub(&root, Config::from_toml(config).unwrap()).await;
    hub.own_member().await.unwrap();
    let key = Identity::new(&KeyPair::generate().unwrap()).unwrap().public;
    let laptop = (hub.store)
        .write(move |tx| members::join(tx, "laptop", &key))
        .await
        .unwrap();
    (root, hub, laptop)
}

#[tokio::test]
async fn the_hub_tells_each_connected_machine_which_devices_went() {
    let (_root, hub, laptop) = hub().await;
    let heard = Arc::new(Mutex::new(Vec::new()));
    let link = answering({
        let heard = heard.clone();
        move |call| {
            heard.lock().unwrap().push(call);
            Reply::Delivered
        }
    });
    let registration = hub.links.register(&laptop, "laptop").unwrap();
    registration.serve_calls(link.opener.clone());
    let phone = DeviceId::generate();

    hub.tell_devices_revoked(&StandIn::default(), vec![phone.clone()]);

    let told = async {
        loop {
            if let Some(Call::DevicesRevoked { devices }) = heard.lock().unwrap().first() {
                return devices.clone();
            }
            tokio::task::yield_now().await;
        }
    };
    let devices = tokio::time::timeout(HANG, told).await.unwrap();
    assert_eq!(devices, [phone]);
}

#[tokio::test]
async fn a_machine_the_hub_cannot_tell_of_a_revocation_loses_its_link() {
    let (_root, hub, laptop) = hub().await;
    let link = answering(|_| Reply::Failed {
        message: "the link is busy".into(),
    });
    let registration = hub.links.register(&laptop, "laptop").unwrap();
    registration.serve_calls(link.opener.clone());

    hub.tell_devices_revoked(&StandIn::default(), vec![DeviceId::generate()]);

    tokio::time::timeout(HANG, registration.stopped())
        .await
        .unwrap();
}
