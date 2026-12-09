use super::*;
use shoal_protocol::model::Checkout;
use shoal_protocol::test_support;
use shoal_selectors::Selector;

fn ready() -> Workspace {
    test_support::workspace("api", "repo", "api-branch", "/work/api".as_ref())
}

#[test]
fn a_ready_workspace_gives_its_branch() {
    let space = test_support::space(&ready());
    assert_eq!(
        base_branch(Some(space)),
        BaseBranch::Ready("api-branch".into())
    );
}

#[test]
fn a_workspace_without_its_worktree_waits() {
    let mut pending = ready();
    pending.checkout = Checkout::UNRECORDED;
    let space = test_support::space(&pending);
    assert_eq!(
        base_branch(Some(space)),
        BaseBranch::Waiting("api-branch".into())
    );
}

#[test]
fn a_chat_waits_until_it_becomes_a_workspace() {
    let chat = test_support::chat("notes", Some("repo"), "chat", "/repo".as_ref());
    assert_eq!(base_branch(Some(chat)), BaseBranch::Waiting("notes".into()));
}

#[test]
fn a_removed_space_is_gone() {
    assert_eq!(base_branch(None), BaseBranch::Gone);
}

mod named {
    use super::*;
    use crate::refusal::Reason;
    use crate::stand_in::Fixture;

    #[tokio::test]
    async fn a_space_of_another_repository_is_refused() {
        let manager = Fixture::new().await;
        let (repo, other) = (
            manager.repository("repo").await,
            manager.repository("other").await,
        );
        let api = manager
            .create_workspace(&other.id, "api".into(), None, None, None)
            .await
            .unwrap();
        let refused = (manager.spaces)
            .named_base(&repo.id, &Selector::from(api.number).to_string())
            .await
            .unwrap_err();
        assert!(
            format!("{refused:#}").contains("another repository"),
            "{refused:#}"
        );
        manager.store.shutdown().await;
    }

    #[tokio::test]
    async fn a_number_that_selects_no_space_is_not_found() {
        let manager = Fixture::new().await;
        let repo = manager.repository("repo").await;
        let refused = manager
            .spaces
            .named_base(&repo.id, "999")
            .await
            .unwrap_err();
        assert_eq!(Reason::of(&refused), Some(Reason::NotFound), "{refused:#}");
        assert_eq!(
            manager.spaces.named_base(&repo.id, "main").await.unwrap(),
            NamedBase::Ref("main".into())
        );
        manager.store.shutdown().await;
    }
}

mod start_on {
    use super::*;
    use crate::model::EventCause;
    use crate::stand_in::Fixture;
    use crate::workspace::{NewWorkspace, stack};

    /// `api`, ready, and `ui`, still to get its worktree from `api`'s
    /// branch.
    async fn pending_on_a_base_space(manager: &Fixture) -> (Workspace, Workspace) {
        let repo = manager.repository("repo").await;
        let api = manager
            .create_workspace(&repo.id, "api".into(), None, None, None)
            .await
            .unwrap();
        let new = NewWorkspace {
            pending: true,
            ..Default::default()
        };
        let base = Some(Selector::from(api.number).to_string());
        let ui = (manager.spaces)
            .create_workspace_with(&**manager, &repo.id, "ui".into(), base, new)
            .await
            .unwrap();
        (api, ui)
    }

    async fn base_of(manager: &Fixture, id: &SpaceId) -> Option<SpaceId> {
        let workspace = manager.spaces.workspace_by_id(id).await.unwrap();
        workspace
            .base_workspace
            .as_ref()
            .map(|base| base.id.clone())
    }

    #[tokio::test]
    async fn a_pending_workspace_stacks_on_its_base_space() {
        let manager = Fixture::new().await;
        let (api, ui) = pending_on_a_base_space(&manager).await;
        assert_eq!(base_of(&manager, &ui.id).await, None);
        manager.spaces.start_on_base_space(&ui).await.unwrap();
        assert_eq!(
            manager.spaces.pending_base_space(&ui.id).await.unwrap(),
            None
        );
        assert_eq!(base_of(&manager, &ui.id).await, Some(api.id));
        manager.store.shutdown().await;
    }

    #[tokio::test]
    async fn a_pending_workspace_stacks_on_the_owner_of_a_branch_made_after_its_record() {
        let manager = Fixture::new().await;
        let repo = manager.repository("repo").await;
        let new = NewWorkspace {
            pending: true,
            ..Default::default()
        };
        let ui = (manager.spaces)
            .create_workspace_with(&*manager, &repo.id, "ui".into(), Some("api".into()), new)
            .await
            .unwrap();
        assert_eq!(base_of(&manager, &ui.id).await, None);
        let api = manager
            .create_workspace(&repo.id, "api".into(), None, None, None)
            .await
            .unwrap();
        manager
            .spaces
            .settle_pending_base(&*manager, &ui)
            .await
            .unwrap();
        assert_eq!(base_of(&manager, &ui.id).await, Some(api.id));
        manager.store.shutdown().await;
    }

    #[tokio::test]
    async fn a_base_space_that_builds_on_the_workspace_takes_no_stack() {
        let manager = Fixture::new().await;
        let (api, ui) = pending_on_a_base_space(&manager).await;
        let (stacked, on) = (api.id.clone(), ui.id.clone());
        (manager.store)
            .write(move |tx| stack::stack_on(tx, &stacked, &on, EventCause::Manual))
            .await
            .unwrap();
        manager.spaces.start_on_base_space(&ui).await.unwrap();
        assert_eq!(
            manager.spaces.pending_base_space(&ui.id).await.unwrap(),
            None
        );
        assert_eq!(base_of(&manager, &ui.id).await, None);
        assert_eq!(base_of(&manager, &api.id).await, Some(ui.id));
        manager.store.shutdown().await;
    }
}
