use shoal_protocol::hub::directory::{Directory, HubView, Listed};

use crate::scope::Caller;
use crate::stand_in::{Fixture, hub::Viewing};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::ReadWorktree;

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

/// A reader sees the worktrees it reads outside its scope, and a read
/// space removed since its relation was read leaves the listing whole.
#[tokio::test]
async fn a_reader_s_listing_leaves_out_a_read_space_removed_meanwhile() {
    let fixture = Fixture::in_no_hub(|_| {}).await;
    let read = fixture.workspace("audit", None).await;
    let reader = fixture.chat("reader", "chat", None, None).await;
    let worktree = |id: SpaceId, name: &str| ReadWorktree {
        id,
        number: shoal_ids::space_ids::SpaceNumber::new(99),
        name: name.into(),
        path: read.path.clone(),
    };
    fixture.reads(&reader.id, worktree(read.id.clone(), "audit"));
    fixture.reads(
        &reader.id,
        worktree(SpaceId::from("gone".to_owned()), "gone"),
    );
    let caller = Caller::of_space(reader.id.clone());
    let seen = (fixture.coordination)
        .visible_spaces(&*fixture.daemon, &caller)
        .await
        .unwrap();
    let seen: Vec<_> = seen.iter().map(|space| &space.id).collect();
    assert_eq!(seen, [&reader.id, &read.id]);
}
