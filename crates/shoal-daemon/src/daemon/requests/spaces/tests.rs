use crate::daemon::scope::Caller;
use shoal_protocol::transcripts::{FollowStart, ReadTo};

use crate::{
    daemon::{
        space_service::tests::spaces_sessions::agent,
        test_support::{manager, repository},
    },
    protocol::SpaceMethod,
};

/// Whether a follow of a workspace's reported session, `again` or not and
/// from an offset the app holds, records the user's interaction with it.
async fn follow_engages(again: bool) -> bool {
    let (temp, manager) = manager().await;
    let path = repository(temp.path(), "repo");
    let repo = (manager.repositories)
        .register(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "work".into(), None, None, None)
        .await
        .unwrap();
    agent(&manager, &workspace, "claude", "followed")
        .await
        .unwrap();
    let held = ReadTo {
        offset: 12,
        size: 12,
    };
    let follow = SpaceMethod::FollowSession {
        space: manager.named("work").await,
        session: None,
        start: FollowStart {
            from: [("-work/followed.jsonl".into(), held)].into(),
            tail: None,
        },
        again,
    };
    super::handle(&manager, follow, Caller::root(), None)
        .await
        .map(drop)
        .unwrap();
    let interactions = manager.agents.interactions().await.unwrap();
    interactions.contains_key(&workspace.id)
}

#[tokio::test]
async fn a_first_follow_from_offsets_the_app_holds_engages_the_user() {
    assert!(follow_engages(false).await);
}

#[tokio::test]
async fn a_follow_that_follows_again_on_its_own_does_not_engage_the_user() {
    assert!(!follow_engages(true).await);
}

/// A caller reads the sessions of a workspace and a chat outside its subtree
/// as its `read_any_space` permission allows, and attaches to none there.
#[tokio::test]
async fn a_caller_reads_the_sessions_of_every_space_it_reads_and_attaches_to_none() {
    use crate::daemon::test_support::{
        chat,
        readers::{NARROW, READING, allowed, workspace_beside_readers},
    };
    use shoal_protocol::space_names::SpaceSelector;
    let (temp, manager) = manager().await;
    let top = workspace_beside_readers(&manager, temp.path()).await;
    let aside = chat(&manager, "aside", "chat", None, None).await;
    for space in [&top.id, &aside.id] {
        let read = || SpaceMethod::ReadSessionFile {
            space: SpaceSelector::id(space),
            session: "session".into(),
            file: "transcript.jsonl".into(),
            offset: 0,
            length: 1,
        };
        assert!(allowed(&manager, READING, read()).await);
        assert!(!allowed(&manager, NARROW, read()).await);
        let attach = SpaceMethod::AttachSession {
            space: SpaceSelector::id(space),
            viewer: Default::default(),
        };
        assert!(!allowed(&manager, READING, attach).await);
    }
}
