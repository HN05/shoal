use shoal_protocol::hub::directory::{Directory, HubView, Listed};

use crate::scope::Caller;
use crate::stand_in::{Fixture, hub::Viewing};

fn pooled(id: &str) -> Listed {
    serde_json::from_value(serde_json::json!({
        "machine": "hub", "id": id, "number": 7, "name": id, "status": "queued",
        "pooled": true, "parent": null, "reported_at": 0,
    }))
    .unwrap()
}

/// The repositories a caller sees elsewhere carry none of the pool's
/// spaces, which a scoped caller reaches only by its scope.
#[tokio::test]
async fn the_repositories_elsewhere_list_no_pooled_space() {
    let view = HubView {
        machine: "laptop".to_owned().into(),
        directory: Directory {
            pooled: vec![pooled("pooled")],
            ..Directory::default()
        },
        below_elsewhere: Vec::new(),
    };
    let fixture = Fixture::supplying(|daemon| daemon.hub = Box::new(Viewing(view))).await;
    let seen = (fixture.coordination)
        .visible_repositories_elsewhere(&*fixture.daemon, Caller::root())
        .await
        .unwrap()
        .unwrap();
    assert!(seen.directory.pooled.is_empty());
}
