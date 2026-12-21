use crate::daemon::conversions::to_workspace::WorkspaceConversion;
use crate::daemon::scope::Access;
use crate::{
    daemon::{
        Manager,
        scope::Caller,
        test_support::{chat, manager, repository},
    },
    model::Repository,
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
        head: shoal_spaces::workspace::added::AddedHead::Branch {
            branch: "fix-login".into(),
            base: None,
        },
        issue: None,
        claim: Default::default(),
        path: None,
        git_profile: None,
        options: Default::default(),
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

/// An agent adds worktrees for the spaces its scope reaches, its own and
/// those below it, and is refused one outside, which the refusal names.
#[tokio::test]
async fn an_agent_adds_worktrees_for_the_spaces_its_scope_reaches() {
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
        device: None,
    };
    manager
        .agents
        .executions()
        .issue_scope("lead".into(), caller)
        .await;

    for (chat, allowed) in [(&lead, true), (&talk, true), (&other, false)] {
        let mut convert = crate::protocol::WorkspaceMethod::AddWorktree {
            space: Some(SpaceSelector::id(&chat.id)),
            repository: None,
            directory: None,
            start: crate::protocol::WorktreeStart::Branch {
                branch: Some("fix-login".into()),
                base: None,
            },
            path: None,
            git_profile: None,
            issue: None,
            claim: Default::default(),
            options: Default::default(),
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
async fn a_stopped_chat_is_resumed_before_it_converts() {
    let (root, manager) = manager().await;
    let repo = registered(root.path(), &manager).await;
    let talk = chat(&manager, "talk", "worker", Some(&repo), None).await;
    manager.agents.end_executions(&*manager, &talk.id).await;

    let refused = refusal(&manager, SpaceSelector::id(&talk.id), Caller::root()).await;

    assert!(refused.contains("is stopped"), "{refused}");
}

#[tokio::test]
async fn a_chat_in_a_heavy_mode_cannot_open_a_worktree_on_a_light_only_hub() {
    let (root, manager) = manager().await;
    crate::daemon::test_support::configure(
        &manager,
        "[machine]\nmax_heavy_agents = 0\n[machine.hub]\nenabled = true\n",
    )
    .await;
    let repo = registered(root.path(), &manager).await;
    let talk = chat(&manager, "talk", "worker", Some(&repo), None).await;
    crate::daemon::test_support::report_session(&manager, &talk.id, "s1").await;
    let before = manager.spaces.reported_sessions(&talk.id).await.unwrap();
    let id = talk.id.clone();
    manager
        .store
        .write(move |db| {
            shoal_links::issue::details::link(db, &id, "http://127.0.0.1:1/team/repo/issues/1");
            Ok(())
        })
        .await
        .unwrap();
    let selector = SpaceSelector::id(&talk.id);
    let caller = Caller::of_space(talk.id.clone());

    let refused = refusal(&manager, selector.clone(), &caller).await;

    assert!(refused.contains("max_heavy_agents"), "{refused}");
    let kept = manager.spaces.space(&selector).await.unwrap();
    assert_eq!(kept.id, talk.id);
    assert_eq!(kept.mode, talk.mode);
    assert_eq!(kept.links.issues.len(), 1);
    let sessions = manager.spaces.reported_sessions(&talk.id).await.unwrap();
    assert_eq!(sessions[0].session.as_str(), "s1");
    assert_eq!(sessions, before);
    assert!(kept.worktree().is_none());
    assert!(!manager.spaces.converting(&talk.id).await.unwrap());
    assert!(!repo.workspaces_dir.join("fix-login").exists());
}
