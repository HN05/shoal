use std::collections::HashMap;

use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    assignments::Done, hub::directory::UnfinishedBranch, space_names::SpaceSelector,
};

use crate::{stand_in::Fixture, workspace_files::Attacher};

#[tokio::test]
async fn an_unfinished_branch_names_its_base_and_start_until_its_work_is_done() {
    let fixture = Fixture::new().await;
    let repository = fixture.repository("repo").await;
    let create = async |branch: &str| {
        (fixture.create_workspace(&repository.id, branch.into(), None, None, None))
            .await
            .unwrap()
    };
    let base = create("base").await;
    let stacked = create("stacked").await;
    let selector = SpaceSelector::id(&stacked.id);
    (fixture.spaces)
        .set_base_workspace(&*fixture, &selector, Some(base.name.to_string()))
        .await
        .unwrap();
    let id = stacked.id.clone();
    (fixture.store)
        .write(move |db| {
            let at = crate::time::UnixTime::from_seconds(2_000_000_000);
            crate::spaces::records::set_created_at(db, &id, at)
        })
        .await
        .unwrap();
    let branches = unfinished(&fixture).await;
    let branch = &branches[&stacked.id];
    assert_eq!(branch.branch.as_str(), "stacked");
    assert_eq!(branch.stack, std::slice::from_ref(&base.id));
    assert_eq!(branch.started_at.seconds(), 2_000_000_000);

    (fixture.spaces)
        .mark_space_done(&*fixture, &selector, Done::default(), &Attacher::User)
        .await
        .unwrap();
    let branches = unfinished(&fixture).await;
    assert!(!branches.contains_key(&stacked.id));
    assert!(branches.contains_key(&base.id));
}

async fn unfinished(fixture: &Fixture) -> HashMap<SpaceId, UnfinishedBranch> {
    let records = fixture.spaces.unfinished_records().await.unwrap();
    (records.into_iter())
        .map(|(workspace, branch)| (workspace.id, branch))
        .collect()
}
