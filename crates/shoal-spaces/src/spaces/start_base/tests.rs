use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::space_names::SpaceSelector;

use super::*;
use crate::chats::StartedWith;
use crate::model::Space;
use crate::protocol::{CreationOptions, WorktreeStart};
use crate::scope::Caller;
use crate::stand_in::{Fixture, git};
use crate::start_plan::Planned;
use crate::workspace::added::AddedWorktree;

pub(super) fn start_bases() -> Vec<StoredStartBase> {
    let bases = serde_json::json!([
        {"space_id": "space-0", "base": "release"},
        {"space_id": "space-1", "base": "space-0"},
    ]);
    serde_json::from_value(bases).unwrap()
}

async fn started_on(manager: &Fixture, repository: &RepositoryId, base: &str) -> Space {
    let new = crate::chats::NewSpaceRecord {
        pooled: None,
        priority: None,
        disposable: false,
        name: "work".into(),
        agent: "claude".into(),
        mode: "worker".into(),
        narrowing: Default::default(),
        origin: None,
        parent: SpaceId::root(),
    };
    let with = StartedWith {
        worktree: Planned::Left {
            base: Some(base.into()),
        },
        ..Default::default()
    };
    let space = (manager.spaces)
        .record_started_chat(&**manager, Some(repository.into()), new, with)
        .await
        .unwrap();
    manager.run_agent(&space.id).await;
    space
}

async fn add(
    manager: &Fixture,
    space: &SpaceId,
    branch: &str,
    base: Option<&str>,
) -> Result<String> {
    let added = AddedWorktree {
        repository: None,
        sent_from: None,
        linked_from: None,
        start: WorktreeStart::Branch {
            branch: Some(branch.into()),
            base: base.map(str::to_owned),
        },
        path: None,
        git_profile: None,
        issue: None,
        options: CreationOptions::default(),
    };
    let selector = SpaceSelector::id(space);
    let started = (manager.spaces)
        .add_worktree_for(
            &manager.daemon(),
            Some(&selector),
            added,
            None,
            Caller::root(),
        )
        .await?;
    let checkout = &started.workspace.checkout;
    Ok(checkout.base_ref().unwrap_or_default().to_owned())
}

#[tokio::test]
async fn a_worktree_builds_on_the_base_its_spaces_start_recorded() {
    let manager = Fixture::new().await;
    let repository = manager.repository("repo").await;
    git(&repository.path, &["branch", "release"]);
    git(&repository.path, &["branch", "other"]);

    let space = started_on(&manager, &repository.id, "release").await;
    assert_eq!(
        add(&manager, &space.id, "first", None).await.unwrap(),
        "refs/heads/release"
    );

    let space = started_on(&manager, &repository.id, "release").await;
    assert_eq!(
        add(&manager, &space.id, "second", Some("other"))
            .await
            .unwrap(),
        "refs/heads/other"
    );
}

#[tokio::test]
async fn a_recorded_base_nothing_can_build_on_asks_for_another() {
    let manager = Fixture::new().await;
    let repository = manager.repository("repo").await;
    let chat = manager.chat("talk", "chat", Some(&repository), None).await;
    for (base, why) in [
        ("release", "release is not a commit"),
        (chat.id.as_str(), "has no branch yet"),
    ] {
        let space = started_on(&manager, &repository.id, base).await;
        let refused = add(&manager, &space.id, "part", None).await.unwrap_err();
        let refused = format!("{refused:#}");
        assert!(refused.contains(why), "{refused}");
        assert!(refused.contains("pass --base"), "{refused}");
    }
}
