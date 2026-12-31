//! Trees below a space without a repository, which takes children in every
//! repository and whose scope reaches every space.
use crate::daemon::approvals::ApprovalRequestExt;
use crate::daemon::scope::{Access, Caller};
use crate::{
    daemon::{
        Manager,
        approvals::{ApprovalRequest, Specification, Target},
        test_support::{caller_in, chat, manager, repository, save_last_session},
    },
    model::{Repository, Space, Workspace},
    protocol::{AgentMethod, AlertMethod, AlertTarget, ItemContext, ItemMethod, SpaceMethod},
    state::AgentState,
};
use shoal_daemon_base::callers::reach::{Need, Question, Reading};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::config::repo::Lifetime;
use shoal_protocol::references::WrittenIn;
use shoal_protocol::space_names::SpaceSelector;
use shoal_selectors::Selector;

/// Register a repository for each of `names`.
async fn repositories(
    temp: &tempfile::TempDir,
    manager: &Manager,
    names: &[&str],
) -> Vec<Repository> {
    let mut repos = Vec::new();
    for name in names {
        let checkout = repository(temp.path(), name);
        repos.push(
            manager
                .repositories
                .register(checkout.to_str().unwrap().into(), None, None)
                .await
                .unwrap(),
        );
    }
    repos
}

/// Start the master session `name`, a space without a repository.
async fn outside(manager: &std::sync::Arc<Manager>, name: &str) -> Space {
    chat(manager, name, "orchestrate", None, None).await
}

/// Create the workspace `name` of `repository` below `parent` when given,
/// with a working agent.
async fn worked(
    manager: &Manager,
    repository: &Repository,
    name: &str,
    parent: Option<&SpaceId>,
) -> Workspace {
    let workspace = manager
        .spaces
        .create_workspace_below(
            manager,
            repository.id.clone().into(),
            name.into(),
            None,
            Default::default(),
            shoal_ids::space_ids::SpaceId::or_root(parent),
        )
        .await
        .unwrap();
    manager
        .agents
        .set_agent_state(
            manager,
            &SpaceSelector::id(&workspace.id),
            AgentState::Working,
            None,
            None,
        )
        .await
        .unwrap();
    workspace
}

/// Request the secret `secret` for `workspace` and route it, returning
/// its decider.
async fn decider(manager: &Manager, workspace: &Workspace, secret: &str) -> Option<SpaceId> {
    let requested = manager
        .coordination
        .request_approval(ApprovalRequest::new(
            &workspace.id,
            Target::Secret(secret.into()),
            "default",
            Specification::Secret(shoal_protocol::approvals::SecretSpecification {
                value: shoal_protocol::config::value::Value::Cmd {
                    cmd: vec!["token-source".into()],
                    on: None,
                },
                tools: vec![],
            }),
            Lifetime::Workspace,
            Some("Publish the package"),
        ))
        .await
        .unwrap()
        .unwrap();
    (manager.coordination)
        .notify_approval(manager, &requested)
        .await;
    let routed = manager
        .coordination
        .approval_request(requested.number)
        .await
        .unwrap();
    routed.unwrap().decider
}

#[tokio::test]
async fn activity_reaches_a_chat_without_a_repository_only_from_below_it() {
    let (temp, manager) = manager().await;
    let repos = repositories(&temp, &manager, &["repo", "other"]).await;
    let master = outside(&manager, "master").await;
    let below = worked(&manager, &repos[1], "below", Some(&master.id)).await;
    let user = worked(&manager, &repos[0], "user", None).await;
    assert_eq!(
        decider(&manager, &below, "first").await,
        Some(master.id.clone())
    );
    assert_eq!(decider(&manager, &user, "second").await, None);

    // Its hooks receive what the space below it sends, and acknowledge it.
    manager
        .coordination
        .send_alert(
            &*manager,
            &caller_in(&SpaceSelector::id(&below.id)),
            AlertTarget::Up,
            crate::daemon::alerts::Outgoing::text("done".into()),
        )
        .await
        .unwrap();
    let delivered = manager
        .links
        .agent_updates(&*manager, &SpaceSelector::id(&master.id))
        .await
        .unwrap();
    let last = delivered.alerts.last().map(|alert| alert.text());
    let done = format!("{} below: done", Selector::from(below.number));
    assert_eq!(last, Some(done), "{delivered:?}");
    let deliveries = (delivered.updates.iter())
        .map(|update| update.delivery.clone())
        .collect();
    let messages = (delivered.alerts.iter())
        .map(shoal_protocol::alerts::MarkedAlert::of)
        .collect();
    let master_selector = SpaceSelector::id(&master.id);
    (manager.links)
        .acknowledge_pr_updates(&*manager, &master_selector, deliveries)
        .await
        .unwrap();
    (manager.agents)
        .mark_agent_messages_delivered(&*manager, &master_selector, messages)
        .await
        .unwrap();
    let again = manager
        .links
        .agent_updates(&*manager, &SpaceSelector::id(&master.id))
        .await
        .unwrap();
    assert!(again.alerts.is_empty(), "{again:?}");
}

#[tokio::test]
async fn a_message_to_a_set_with_files_reaches_a_chat_without_a_repository() {
    let (temp, manager) = manager().await;
    let repos = repositories(&temp, &manager, &["repo"]).await;
    let master = outside(&manager, "master").await;
    let talk = manager
        .start_chat(
            repos[0].id.clone().into(),
            "talk".into(),
            "claude".into(),
            None,
        )
        .await
        .unwrap();
    let report = temp.path().join("report.md");
    std::fs::write(&report, "Plan").unwrap();
    let send = |attachments| {
        let to = crate::protocol::AlertTarget::Spaces {
            spaces: vec![SpaceSelector::id(&master.id), SpaceSelector::id(&talk.id)],
        };
        let outgoing = crate::daemon::alerts::Outgoing {
            attachments,
            ..crate::daemon::alerts::Outgoing::text("Note".into())
        };
        manager
            .coordination
            .send_alert(&*manager, Caller::root(), to, outgoing)
    };
    let reached = send(vec![report.into()]).await.unwrap();
    let names = crate::daemon::test_support::names;
    assert_eq!(names(&reached.reached.now), ["master", talk.name.as_str()]);
    let reached = send(Vec::new()).await.unwrap();
    assert_eq!(names(&reached.reached.now), ["master", talk.name.as_str()]);
}

#[tokio::test]
async fn a_chat_without_a_repository_copies_a_workspace_of_any_repository() {
    let (temp, manager) = manager().await;
    let repos = repositories(&temp, &manager, &["repo", "other"]).await;
    let master = outside(&manager, "master").await;
    let user = worked(&manager, &repos[1], "user", None).await;
    let caller = Caller {
        space_id: master.id.clone(),
        execution: None,
        granted: None,
        access: Access::Full,
        vouched: None,
        device: None,
    };
    let mut source = crate::protocol::CopySource {
        workspace: SpaceSelector::id(&user.id),
        checkpoint: None,
    };
    manager
        .coordination
        .copy_within(&*manager, &caller, &mut source)
        .await
        .unwrap();
    assert_eq!(source.workspace, SpaceSelector::id(&user.id));
}

#[tokio::test]
async fn the_scope_of_a_chat_without_a_repository_reaches_every_space_it_may_change() {
    let (temp, manager) = manager().await;
    let repos = repositories(&temp, &manager, &["repo", "other"]).await;
    let master = outside(&manager, "master").await;
    let user = worked(&manager, &repos[1], "user", None).await;
    let chat = manager
        .start_chat(
            repos[0].id.clone().into(),
            "planning".into(),
            "claude".into(),
            None,
        )
        .await
        .unwrap();
    let message = || AlertMethod::SendAlert {
        from: None,
        to: AlertTarget::Space {
            space: SpaceSelector::id(&user.id),
        },
        message: "Rebase onto main".into(),
        attachments: Vec::new(),
        written_in: WrittenIn::HERE,
        wake: false,
    };
    let token = manager.spaces.chat_scope(&master.id).await.unwrap();
    let mut method = message();
    crate::daemon::scope::authorize(&manager, Some(&token), &mut method)
        .await
        .unwrap();
    let AlertMethod::SendAlert {
        from: None,
        to: AlertTarget::Space { space },
        ..
    } = method
    else {
        unreachable!("the method stays an alert to the space");
    };
    assert_eq!(space, SpaceSelector::id(&user.id));
    // A chat of a repository reaches only its own tree.
    let scoped = manager.spaces.chat_scope(&chat.id).await.unwrap();
    let refused = crate::daemon::scope::authorize(&manager, Some(&scoped), &mut message()).await;
    assert!(refused.is_err());

    // It lists every space and repository.
    let caller = manager
        .coordination
        .caller(&*manager, &token)
        .await
        .unwrap()
        .unwrap();
    let listed = manager
        .coordination
        .visible_spaces(&*manager, &caller, Need::ReadControlled(Reading::Only))
        .await
        .unwrap();
    assert_eq!(listed.len(), 3);
    let visible = manager
        .coordination
        .visible_repositories(&*manager, &caller)
        .await
        .unwrap();
    assert_eq!(visible.len(), 2);
    let mut workspaces = SpaceMethod::ListSpaces {
        question: Question::Control,
    };
    crate::daemon::scope::authorize(&manager, Some(&token), &mut workspaces)
        .await
        .unwrap();

    // It reads the items of any registered repository from its checkout, as
    // its agent account, and changes them as its own space acting there.
    let details = |repository: &Repository| ItemMethod::IssueDetails {
        context: ItemContext::Checkout(repository.id.clone()),
        item: "7".parse().unwrap(),
        closed: false,
    };
    crate::daemon::scope::authorize(&manager, Some(&token), &mut details(&repos[1]))
        .await
        .unwrap();
    let mut own = details(&repos[0]);
    let reading = crate::daemon::scope::authorize(&manager, Some(&scoped), &mut own).await;
    assert!(reading.is_err());
    let mut close = ItemMethod::ItemAction {
        target: ItemContext::Checkout(repos[1].id.clone()).into(),
        kind: crate::forge::items::link::ItemKind::Issue,
        item: Some("7".parse().unwrap()),
        action: crate::forge::items::action::Action::Close,
        confirmed: None,
    };
    crate::daemon::scope::authorize(&manager, Some(&token), &mut close)
        .await
        .unwrap();
    let ItemMethod::ItemAction { target, .. } = close else {
        unreachable!("the method stays an item action");
    };
    let Some(ItemContext::Space {
        space: acting,
        repository: Some(repository),
    }) = target.context
    else {
        panic!("expected the chat acting in the checkout: {target:?}");
    };
    assert_eq!(
        (acting, repository),
        (SpaceSelector::id(&master.id), repos[1].id.clone())
    );

    // It resumes the agent of any space it reaches.
    save_last_session(&manager, &user.id).await;
    let mut resume = AgentMethod::ResumeAgent {
        space: SpaceSelector::id(&user.id),
        resume: crate::model::AgentResume {
            executions: [format!("stopped-{}", user.id).into()].into(),
            ..Default::default()
        },
    };
    crate::daemon::scope::authorize(&manager, Some(&token), &mut resume)
        .await
        .unwrap();

    // What the scope keeps from every agent stays the user's.
    let mut merge = ItemMethod::ItemAction {
        target: ItemContext::space(SpaceSelector::id(&master.id)).into(),
        kind: crate::forge::items::link::ItemKind::Pr,
        item: Some("1".parse().unwrap()),
        action: crate::forge::items::action::Action::CancelAutoMerge,
        confirmed: None,
    };
    let merging = crate::daemon::scope::authorize(&manager, Some(&token), &mut merge).await;
    assert!(merging.is_err());
    // A master session reads the user's notifications.
    let mut notifications = AlertMethod::ListAlerts {
        recorded_on: None,
        to: crate::protocol::AlertsFor::User,
        unread_only: true,
        limit: 10,
    };
    let reading = crate::daemon::scope::authorize(&manager, Some(&token), &mut notifications).await;
    reading.unwrap();
}
