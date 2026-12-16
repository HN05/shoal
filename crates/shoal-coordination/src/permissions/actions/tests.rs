//! Taking an action a permission governs: at once, after approval, or not
//! at all.
use std::sync::Arc;

use shoal_daemon_base::permitted_actions::Action;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;

use crate::{
    approvals::{DecisionStatus, Target, Undecided},
    config::permissions::PermissionKey,
    model::Space,
    scope::Caller,
    stand_in::{Fixture, callers::Unconnected, gate::Ungated},
};

async fn chat(
    fixture: &Fixture,
    name: &str,
    mode: &str,
    repository: Option<&RepositoryId>,
    parent: Option<&SpaceId>,
) -> Space {
    let chat = fixture.chat(name, mode, repository, parent).await;
    // A chat runs its agent, which decides what is routed to it.
    fixture.run_agent(&chat.id);
    chat
}

fn restart() -> Action {
    Action::new(PermissionKey::Daemon, "shoal daemon restart")
}

/// The request `result` waits for or was refused by.
fn undecided(result: anyhow::Result<()>) -> Box<crate::approvals::ApprovalRequest> {
    let error = result.unwrap_err();
    match error.downcast::<Undecided>() {
        Ok(Undecided(request)) => request,
        Err(error) => panic!("expected an approval request: {error:#}"),
    }
}

#[tokio::test]
async fn the_permission_takes_refuses_or_proposes_the_action() {
    let fixture = Arc::new(Fixture::in_no_hub(|daemon| daemon.gate = Box::new(Ungated)).await);
    let repo = fixture.repository("repo").await;
    let config = "[modes.plan.permissions]\ndaemon = 'direct'\n\
                  [modes.chat.permissions]\ndaemon = 'propose'\n";
    fixture.set_local_config(&repo, config);
    let parent = chat(&fixture, "parent", "plan", Some(&repo), None).await;
    let child = chat(&fixture, "child", "chat", Some(&repo), Some(&parent.id)).await;
    let worker = chat(&fixture, "worker", "worker", Some(&repo), None).await;

    // The user and a direct permission act at once; deny refuses.
    fixture
        .coordination
        .authorize_action(&**fixture, Caller::root(), restart())
        .await
        .unwrap();
    let direct = Caller::of_space(parent.id.clone());
    fixture
        .coordination
        .authorize_action(&**fixture, &direct, restart())
        .await
        .unwrap();
    let denying = Caller::of_space(worker.id.clone());
    let error = (fixture
        .coordination
        .authorize_action(&**fixture, &denying, restart()))
    .await
    .unwrap_err();
    assert!(error.downcast_ref::<Undecided>().is_none(), "{error:#}");
    assert!(format!("{error:#}").contains("\"deny\""), "{error:#}");

    // Propose asks the parent, which holds the key at direct; asking again
    // finds the same request.
    let proposing = Caller::of_space(child.id.clone());
    let request = undecided(
        fixture
            .coordination
            .authorize_action(&**fixture, &proposing, restart())
            .await,
    );
    assert_eq!(request.target, Target::Action(PermissionKey::Daemon));
    assert_eq!(request.status, DecisionStatus::Pending);
    let again = undecided(
        fixture
            .coordination
            .authorize_action(&**fixture, &proposing, restart())
            .await,
    );
    assert_eq!(again.key, request.key);
    let routed = fixture
        .coordination
        .show_approval(request.number)
        .await
        .unwrap();
    assert_eq!(routed.decider.as_ref(), Some(&parent.id));
    let shown = Some(routed);
    (fixture.coordination.decide_routed_approval(
        &**fixture,
        &Caller::of_space(parent.id.clone()),
        request.number,
        true,
        shown,
        Default::default(),
    ))
    .await
    .unwrap();

    // The approval lets the same action proceed once.
    (fixture
        .coordination
        .authorize_action(&**fixture, &proposing, restart()))
    .await
    .unwrap();
    let next = undecided(
        fixture
            .coordination
            .authorize_action(&**fixture, &proposing, restart())
            .await,
    );
    assert_ne!(next.key, request.key);
    assert_eq!(next.status, DecisionStatus::Pending);
}

#[tokio::test]
async fn a_request_goes_past_a_parent_without_its_key_at_direct() {
    let fixture = Arc::new(Fixture::in_no_hub(|daemon| daemon.gate = Box::new(Ungated)).await);
    let repo = fixture.repository("repo").await;
    let config = "[permissions]\ndaemon = 'propose'\n";
    fixture.set_local_config(&repo, config);
    let parent = chat(&fixture, "parent", "plan", Some(&repo), None).await;
    let child = chat(&fixture, "child", "chat", Some(&repo), Some(&parent.id)).await;
    let request = undecided(
        (fixture.coordination.authorize_action(
            &**fixture,
            &Caller::of_space(child.id.clone()),
            restart(),
        ))
        .await,
    );
    // Space 0, the user, holds the key at direct.
    let routed = fixture.coordination.show_approval(request.number).await;
    assert_eq!(routed.unwrap().decider, None);
    let parent = Caller::of_space(parent.id.clone());
    let decide = |approve| {
        fixture.coordination.decide_routed_approval(
            &**fixture,
            &parent,
            request.number,
            approve,
            None,
            Default::default(),
        )
    };
    let error = decide(true).await.unwrap_err();
    assert!(format!("{error:#}").contains("daemon"), "{error:#}");
    let error = decide(false).await.unwrap_err();
    assert!(format!("{error:#}").contains("not routed"), "{error:#}");
}

#[tokio::test]
async fn an_approved_command_takes_its_permission_s_actions_without_asking_again() {
    let fixture = Arc::new(
        Fixture::in_no_hub(|daemon| {
            daemon.gate = Box::new(Ungated);
            daemon.callers = Box::new(Unconnected);
        })
        .await,
    );
    let repo = fixture.repository("repo").await;
    let config = "[permissions]\ndaemon = 'propose'\n";
    fixture.set_local_config(&repo, config);
    let chat = chat(&fixture, "chat", "chat", Some(&repo), None).await;
    let asking = Caller::of_space(chat.id.clone());
    let command = || Action::new(PermissionKey::Daemon, "shoal daemon stop");
    let request = undecided(
        fixture
            .coordination
            .grant_action(&**fixture, &asking, command())
            .await
            .map(drop),
    );
    (fixture.coordination.decide_approval(
        &**fixture,
        request.number,
        true,
        None,
        Default::default(),
        None,
    ))
    .await
    .unwrap();
    let token = (fixture
        .coordination
        .grant_action(&**fixture, &asking, command())
        .await)
        .unwrap()
        .expect("an approval grants a token");

    // The command's own requests take the permission's actions at once,
    // as often as they come, while the space's other processes still ask.
    let granted = fixture
        .coordination
        .caller(&**fixture, &token)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(granted.space_id, chat.id);
    for _ in 0..2 {
        (fixture
            .coordination
            .authorize_action(&**fixture, &granted, restart()))
        .await
        .unwrap();
    }
    undecided(
        fixture
            .coordination
            .authorize_action(&**fixture, &asking, restart())
            .await,
    );
}

#[tokio::test]
async fn a_space_that_decides_as_the_user_decides_what_was_not_routed_to_it() {
    let fixture = Arc::new(Fixture::in_no_hub(|daemon| daemon.gate = Box::new(Ungated)).await);
    let config = "[modes.chat.permissions]\ndaemon = 'propose'\n";
    fixture.configure(config);
    let master = chat(&fixture, "master", "orchestrate", None, None).await;
    let lead = chat(&fixture, "lead", "chat", None, Some(&master.id)).await;
    let worker = chat(&fixture, "worker", "chat", None, Some(&lead.id)).await;
    let setup = || Action::new(PermissionKey::Admin, "shoal setup --skip 3");
    let request = undecided(
        fixture
            .coordination
            .authorize_action(&**fixture, &Caller::of_space(worker.id.clone()), setup())
            .await,
    );
    let routed = fixture
        .coordination
        .show_approval(request.number)
        .await
        .unwrap();
    // The lead holds admin below direct, so the request goes past it.
    assert_eq!(routed.decider.as_ref(), Some(&master.id));

    // The lead neither decides as the user nor holds admin at direct; the
    // master decides it.
    let (leading, mastering) = (
        Caller::of_space(lead.id.clone()),
        Caller::of_space(master.id.clone()),
    );
    let refused = fixture.coordination.decide_approval_as(
        &**fixture,
        &leading,
        request.number,
        true,
        None,
        Default::default(),
        None,
    );
    assert!(refused.await.is_err());
    let decided = fixture.coordination.decide_approval_as(
        &**fixture,
        &mastering,
        request.number,
        true,
        None,
        Default::default(),
        None,
    );
    assert_eq!(decided.await.unwrap().status, DecisionStatus::Approved);
    (fixture.coordination.authorize_action(
        &**fixture,
        &Caller::of_space(worker.id.clone()),
        setup(),
    ))
    .await
    .unwrap();

    // A key it only proposes goes past it to the user to approve, though
    // it may deny a request below it as the user does.
    let restart = || Action::new(PermissionKey::Daemon, "shoal daemon restart");
    let below = undecided(
        fixture
            .coordination
            .authorize_action(&**fixture, &Caller::of_space(worker.id.clone()), restart())
            .await,
    );
    let approving = fixture.coordination.decide_approval_as(
        &**fixture,
        &mastering,
        below.number,
        true,
        None,
        Default::default(),
        None,
    );
    let refused = format!("{:#}", approving.await.unwrap_err());
    assert!(refused.contains("daemon"), "{refused}");
    let denied = fixture.coordination.decide_approval_as(
        &**fixture,
        &mastering,
        below.number,
        false,
        None,
        Default::default(),
        None,
    );
    assert_eq!(denied.await.unwrap().status, DecisionStatus::Denied);

    // Its own requests stay another's to decide.
    let own = Action::new(PermissionKey::Daemon, "shoal daemon restart");
    let own = undecided(
        fixture
            .coordination
            .authorize_action(&**fixture, &mastering, own)
            .await,
    );
    assert!(
        !fixture
            .coordination
            .decides_as_user(&**fixture, &mastering, &own)
            .await
            .unwrap()
    );
}

#[tokio::test]
async fn a_shown_request_is_decidable_where_a_decision_would_be_taken() {
    let fixture = Arc::new(Fixture::in_no_hub(|daemon| daemon.gate = Box::new(Ungated)).await);
    let repo = fixture.repository("repo").await;
    fixture.configure(
        "[modes.chat.permissions]\nadmin = 'direct'\n\
         [modes.plan.permissions]\ndecide = 'direct'\n",
    );
    fixture.set_local_config(&repo, "[modes.orchestrate.permissions]\ndecide = 'deny'\n");
    let master = chat(&fixture, "master", "orchestrate", None, None).await;
    let lead = chat(&fixture, "lead", "chat", None, Some(&master.id)).await;
    let reader = chat(&fixture, "reader", "plan", None, Some(&master.id)).await;
    let in_repo = chat(&fixture, "in-repo", "worker", Some(&repo), Some(&lead.id)).await;
    let plain = chat(&fixture, "plain", "worker", None, Some(&lead.id)).await;
    let asked = async |space: &Space, action: Action| {
        let caller = Caller::of_space(space.id.clone());
        let result = fixture
            .coordination
            .authorize_action(&**fixture, &caller, action);
        let request = undecided(result.await);
        fixture
            .coordination
            .show_approval(request.number)
            .await
            .unwrap()
    };
    let setup = || Action::new(PermissionKey::Admin, "shoal setup --skip 3");
    let requests = vec![
        asked(&in_repo, setup().in_repository(repo.clone())).await,
        asked(&plain, setup()).await,
        asked(&master, restart()).await,
    ];
    assert_eq!(requests[0].decider.as_ref(), Some(&lead.id));
    assert_eq!(requests[1].decider.as_ref(), Some(&lead.id));
    let decidable = async |caller: &Caller| {
        let mut shown = requests.clone();
        (fixture
            .coordination
            .mark_decidable(&**fixture, caller, &mut shown))
        .await
        .unwrap();
        shown
            .iter()
            .map(|request| request.decidable)
            .collect::<Vec<_>>()
    };

    // The lead decides what was routed to it, though its own `decide` is
    // `deny`; the master decides as the user only where its `decide`,
    // resolved in the request's repository, is `direct`, and never its
    // own request; a space that only reads the requests, or a read-only
    // caller, decides none.
    assert_eq!(decidable(Caller::root()).await, [true, true, true]);
    let of = |space: &Space| Caller::of_space(space.id.clone());
    assert_eq!(decidable(&of(&lead)).await, [true, true, false]);
    assert_eq!(decidable(&of(&master)).await, [false, true, false]);
    assert_eq!(decidable(&of(&reader)).await, [false, false, false]);
    assert_eq!(decidable(&of(&plain)).await, [false, false, false]);
    let read_only = Caller {
        access: shoal_daemon_base::callers::Access::ReadOnly,
        ..of(&lead)
    };
    assert_eq!(decidable(&read_only).await, [false, false, false]);

    let decided = fixture.coordination.decide_approval_as(
        &**fixture,
        Caller::root(),
        requests[1].number,
        false,
        None,
        Default::default(),
        None,
    );
    let mut shown = vec![decided.await.unwrap()];
    (fixture
        .coordination
        .mark_decidable(&**fixture, Caller::root(), &mut shown))
    .await
    .unwrap();
    assert!(!shown[0].decidable, "{:?}", shown[0]);
}

#[tokio::test]
async fn a_chat_without_a_repository_takes_an_action_as_its_repository_allows() {
    let fixture = Arc::new(Fixture::in_no_hub(|_| {}).await);
    let repo = fixture.repository("repo").await;
    let config = "[modes.orchestrate.permissions]\nskip_queue = 'deny'\n";
    fixture.set_local_config(&repo, config);
    let master = chat(&fixture, "master", "orchestrate", None, None).await;
    let start = || "start the agent of worker now".to_owned();
    let mastering = Caller::of_space(master.id.clone());
    (fixture
        .coordination
        .authorize_ahead_of_queue(&**fixture, &mastering, start(), None))
    .await
    .unwrap();
    let denied = fixture.coordination.authorize_ahead_of_queue(
        &**fixture,
        &mastering,
        start(),
        Some(repo.clone()),
    );
    let error = denied.await.unwrap_err();
    assert!(error.downcast_ref::<Undecided>().is_none(), "{error:#}");
}

#[tokio::test]
async fn a_decider_without_a_repository_decides_as_the_action_s_repository_allows() {
    let fixture = Arc::new(Fixture::in_no_hub(|daemon| daemon.gate = Box::new(Ungated)).await);
    let repo = fixture.repository("repo").await;
    let config = "[modes.orchestrate.permissions]\nadmin = 'propose'\n";
    fixture.set_local_config(&repo, config);
    let master = chat(&fixture, "master", "orchestrate", None, None).await;
    let below = chat(&fixture, "below", "chat", None, Some(&master.id)).await;
    let setup = Action::new(PermissionKey::Admin, "shoal setup --skip 3").in_repository(repo);
    let request = undecided(
        fixture
            .coordination
            .authorize_action(&**fixture, &Caller::of_space(below.id.clone()), setup)
            .await,
    );
    // The repository holds the master session's admin to propose, so it
    // may only deny or pass up what its global config would let it approve.
    let mastering = Caller::of_space(master.id.clone());
    let approving = fixture.coordination.decide_approval_as(
        &**fixture,
        &mastering,
        request.number,
        true,
        None,
        Default::default(),
        None,
    );
    let refused = format!("{:#}", approving.await.unwrap_err());
    assert!(refused.contains("admin"), "{refused}");
}

fn tool_call(id: &str) -> shoal_protocol::tool_calls::ToolCall {
    let input = serde_json::json!({"command": "ls"});
    let (title, kind) = (Some("List files"), Some("execute"));
    shoal_protocol::tool_calls::ToolCall::new(id, "s1", title, kind, Some(&input))
}

#[tokio::test]
async fn a_tool_call_is_allowed_rejected_or_waits_for_its_decision() {
    use shoal_protocol::tool_calls::ToolCallVerdict;
    let fixture = Arc::new(Fixture::in_no_hub(|daemon| daemon.gate = Box::new(Ungated)).await);
    let repo = fixture.repository("repo").await;
    let config = "[modes.chat.permissions]\nagent_tool_calls = 'propose'\n\
                  [modes.worker.permissions]\nagent_tool_calls = 'deny'\n";
    fixture.set_local_config(&repo, config);
    let parent = chat(&fixture, "parent", "plan", Some(&repo), None).await;
    let child = chat(&fixture, "child", "chat", Some(&repo), Some(&parent.id)).await;
    let worker = chat(&fixture, "worker", "worker", Some(&repo), None).await;
    let ask = async |space: &Space, id: &str| {
        let (caller, call) = (Caller::of_space(space.id.clone()), tool_call(id));
        let asked = fixture
            .coordination
            .ask_tool_call(&**fixture, &caller, &call);
        asked.await.unwrap()
    };

    assert_eq!(ask(&parent, "call-1").await, ToolCallVerdict::Allow);
    assert_eq!(ask(&worker, "call-1").await, ToolCallVerdict::Reject);

    let ToolCallVerdict::Pending(request) = ask(&child, "call-1").await else {
        panic!("a proposed tool call waits for its request");
    };
    assert_eq!(
        request.target,
        Target::Action(PermissionKey::AgentToolCalls)
    );
    let ToolCallVerdict::Pending(again) = ask(&child, "call-1").await else {
        panic!("asking again finds the request pending");
    };
    assert_eq!(again.key, request.key);
    let decide = async |number, approve| {
        let decider = Caller::of_space(parent.id.clone());
        let shown = fixture.coordination.show_approval(number).await.unwrap();
        (fixture.coordination.decide_routed_approval(
            &**fixture,
            &decider,
            number,
            approve,
            Some(shown),
            Default::default(),
        ))
        .await
        .unwrap();
    };
    decide(request.number, true).await;
    assert_eq!(ask(&child, "call-1").await, ToolCallVerdict::Allow);

    let ToolCallVerdict::Pending(denied) = ask(&child, "call-2").await else {
        panic!("another call makes another request");
    };
    assert_ne!(denied.key, request.key);
    decide(denied.number, false).await;
    let shown = fixture.coordination.show_approval(denied.number).await;
    assert_eq!(shown.unwrap().status, DecisionStatus::Denied);
}
