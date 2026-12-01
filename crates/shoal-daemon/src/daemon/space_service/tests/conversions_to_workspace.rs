use crate::daemon::conversions::to_workspace::WorkspaceConversion;
use crate::daemon::scope::Access;
use crate::{
    config::modes::ModeName,
    daemon::{
        Manager,
        scope::Caller,
        test_support::{chat, manager, repository},
    },
    model::Repository,
    protocol::ConversionMethod,
};
use shoal_protocol::space_names::SpaceSelector;

async fn registered(root: &std::path::Path, manager: &Manager) -> Repository {
    let path = repository(root, "repo");
    manager
        .repositories
        .register(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap()
}

fn conversion() -> WorkspaceConversion {
    WorkspaceConversion {
        branch: "fix-login".into(),
        issue: None,
        claim: Default::default(),
        base: None,
        options: Default::default(),
        mode: ModeName::DEFAULT,
        agent: Default::default(),
    }
}

/// The refusal of converting the space `selector` names for `caller`.
async fn refusal(
    manager: &std::sync::Arc<Manager>,
    selector: SpaceSelector,
    caller: &Caller,
) -> String {
    let refused = manager
        .spaces
        .convert_to_workspace(&manager.daemon(), &selector, conversion(), None, caller)
        .await
        .unwrap_err();
    format!("{refused:#}")
}

/// An agent converts the spaces its scope reaches, its own and those below
/// it, and is refused one outside, which the refusal names.
#[tokio::test]
async fn an_agent_converts_the_spaces_its_scope_reaches() {
    let (root, manager) = manager().await;
    let repo = registered(root.path(), &manager).await;
    let lead = chat(&manager, "lead", "chat", Some(&repo), None).await;
    let talk = chat(&manager, "talk", "worker", Some(&repo), Some(&lead.id)).await;
    let other = chat(&manager, "other", "worker", Some(&repo), None).await;
    let caller = Caller {
        space_id: lead.id.clone(),
        execution: None,
        granted: None,
        access: Access::Full,
        vouched: None,
    };
    manager
        .agents
        .executions()
        .issue_scope("lead".into(), caller)
        .await;

    for (chat, allowed) in [(&lead, true), (&talk, true), (&other, false)] {
        let mut convert = ConversionMethod::ConvertToWorkspace {
            chat: SpaceSelector::id(&chat.id),
            branch: "fix-login".into(),
            issue: None,
            claim: Default::default(),
            base: None,
            options: Default::default(),
            mode: None,
            agent: Default::default(),
            env: None,
        };
        let authorized =
            crate::daemon::scope::authorize(&manager, Some(&"lead".into()), &mut convert).await;
        match authorized {
            Ok(_) => assert!(allowed, "{}", chat.name),
            Err(error) => {
                assert!(!allowed, "{}: {error:#}", chat.name);
                assert!(
                    format!("{error:#}").contains("outside this space's scope"),
                    "{error:#}"
                );
            }
        }
    }
}

#[tokio::test]
async fn a_chat_in_a_workspaces_worktree_stays_a_chat() {
    let (root, manager) = manager().await;
    let repo = registered(root.path(), &manager).await;
    let workspace = manager
        .create_workspace(&repo.id, "worker".into(), None, None, None)
        .await
        .unwrap();
    let inside = manager
        .start_chat_in_workspace(
            &SpaceSelector::id(&workspace.id),
            "inside".into(),
            "claude".into(),
            None,
        )
        .await
        .unwrap();

    let refused = refusal(&manager, SpaceSelector::id(&inside.id), Caller::root()).await;

    assert!(refused.contains("worktree of worker"), "{refused}");
}

#[tokio::test]
async fn a_stopped_chat_is_resumed_before_it_converts() {
    let (root, manager) = manager().await;
    let repo = registered(root.path(), &manager).await;
    let talk = chat(&manager, "talk", "worker", Some(&repo), None).await;
    manager.agents.end_executions(&*manager, &talk.id).await;

    let refused = refusal(&manager, SpaceSelector::id(&talk.id), Caller::root()).await;

    assert!(refused.contains("is stopped"), "{refused}");
}
