use shoal_protocol::{assignments::Done, space_names::SpaceSelector};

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
        .set_base_workspace(&selector, Some(base.name.to_string()))
        .await
        .unwrap();
    let id = stacked.id.clone();
    (fixture.store)
        .write(move |db| {
            db.execute(
                "UPDATE spaces SET created_at=?2 WHERE id=?1",
                (&id, 2_000_000_000),
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let branches = fixture.spaces.unfinished_branches().await.unwrap();
    let branch = &branches[&stacked.id];
    assert_eq!(branch.branch.as_str(), "stacked");
    assert_eq!(branch.stack, std::slice::from_ref(&base.id));
    assert_eq!(branch.started_at.seconds(), 2_000_000_000);

    (fixture.spaces)
        .mark_space_done(&*fixture, &selector, Done::default(), &Attacher::User)
        .await
        .unwrap();
    let branches = fixture.spaces.unfinished_branches().await.unwrap();
    assert!(!branches.contains_key(&stacked.id));
    assert!(branches.contains_key(&base.id));
}
