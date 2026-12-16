use crate::daemon::scope::Access;
use tokio::net::UnixStream;

use super::super::super::answer;
use super::*;
use crate::protocol::Response;
use shoal_protocol::space_names::SpaceSelector;

#[tokio::test]
async fn item_waits_close_unanswered_while_an_update_restarts_the_daemon() {
    use tokio::io::AsyncReadExt;
    let (root, manager) = crate::daemon::test_support::manager().await;
    let path = crate::daemon::test_support::repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "wait".into(), None, None, None)
        .await
        .unwrap();
    manager
        .coordination
        .send_space_message(
            &*manager,
            Caller::root(),
            &SpaceSelector::id(&workspace.id),
            "Rebase onto main".into(),
            Vec::new(),
        )
        .await
        .unwrap();
    let wait = |manager: Arc<Manager>| {
        let (client, stream) = UnixStream::pair().unwrap();
        let workspace = workspace.id.clone();
        let served = tokio::spawn(async move {
            let updates = pr_updates(
                manager.clone(),
                SpaceSelector::from(workspace.as_str()),
                Some(60),
            );
            answer::answer_wait(stream, 5, &manager, updates).await
        });
        (client, served)
    };
    let update = manager.gates.quiesce().await;
    let (mut client, served) = wait(manager.clone());
    served.await.unwrap().unwrap();
    let mut sent = Vec::new();
    client.read_to_end(&mut sent).await.unwrap();
    assert!(sent.is_empty(), "{}", String::from_utf8_lossy(&sent));
    drop(update);
    // The message stays pending for the wait on the replacement daemon.
    let (client, served) = wait(manager);
    served.await.unwrap().unwrap();
    let response: Response = protocol::read(&mut tokio::io::BufReader::new(client))
        .await
        .unwrap();
    let Body::PrUpdates(updates) = response.body else {
        panic!("expected item updates");
    };
    assert_eq!(updates.alerts[0].message, "Rebase onto main");
}

/// A Forgejo where PR 7 was opened by the review account's login and PR 8
/// by someone else, which accepts every review.
fn reviewed_forge() -> shoal_forge::test_support::Server {
    shoal_forge::test_support::Server::start(|request| {
        let pull = |number: u64, author: &str| {
            serde_json::json!({
                "number": number, "title": "Fix", "state": "open", "user": {"login": author},
                "head": {"ref": "topic", "sha": "b".repeat(40)}, "base": {"ref": "main"},
            })
        };
        let path = request.line.split_whitespace().nth(1).unwrap_or_default();
        let body = match path {
            "/api/v1/user" => serde_json::json!({"login": "reviewer"}),
            "/api/v1/repos/team/repo/pulls/7" => pull(7, "reviewer"),
            "/api/v1/repos/team/repo/pulls/8" => pull(8, "someone"),
            _ if request.line.starts_with("POST") => serde_json::json!({"id": 1}),
            _ => serde_json::json!([]),
        };
        (200, Vec::new(), body.to_string().into())
    })
}

/// The `pr review --approve` of PR `number` from the chat `id`.
fn approval(id: &shoal_ids::space_ids::SpaceId, number: &str) -> ItemMethod {
    use crate::forge::items::review::{NewReview, ReviewVerdict};
    ItemMethod::ItemAction {
        target: ItemContext::space(SpaceSelector::id(id)).into(),
        kind: crate::forge::items::link::ItemKind::Pr,
        item: Some(number.parse().unwrap()),
        action: Action::Review(NewReview {
            verdict: ReviewVerdict::Approve,
            body: "Looks right".into(),
            comments: Vec::new(),
            commit: None,
            of: None,
        }),
        confirmed: None,
    }
}

#[tokio::test]
async fn agents_approve_prs_as_the_review_account_as_pr_review_allows() {
    use crate::daemon::{approvals::Undecided, test_support};

    let (root, manager) = test_support::manager().await;
    let path = test_support::repository(root.path(), "repo");
    let server = reviewed_forge();
    let host = &server.host;
    let origin = format!("http://{host}/team/repo");
    test_support::git(&path, &["remote", "add", "origin", &origin]);
    let repo = manager
        .repositories
        .register(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let forge =
        format!("[machine.forges.\"{host}\"]\ntype = \"forgejo\"\nagent_token = \"agent\"\n");
    let direct = "[modes.plan.permissions]\npr_review = \"direct\"\n\
                  [modes.worker.permissions]\npr_review = \"deny\"\n";
    test_support::configure(&manager, &format!("{forge}{direct}")).await;
    let reviewing = test_support::chat(&manager, "reviewing", "plan", Some(&repo), None).await;
    let proposing = test_support::chat(&manager, "proposing", "chat", Some(&repo), None).await;
    let denied = test_support::chat(&manager, "denied", "worker", Some(&repo), None).await;
    let caller = |id: &shoal_ids::space_ids::SpaceId| Caller {
        space_id: id.clone(),
        execution: None,
        granted: None,
        access: Access::Full,
        vouched: None,
        device: None,
    };
    let approve = async |id, number| {
        let mut method = approval(id, number);
        method.scope(&manager, &caller(id)).await?;
        handle(&manager, method, &caller(id)).await
    };
    let posted = || {
        (server.received().into_iter())
            .filter(|request| request.line.starts_with("POST"))
            .map(|request| request.header("Authorization").map(str::to_owned))
            .collect::<Vec<_>>()
    };

    // A denied space is refused for that, before anything is read.
    let refused = format!("{:#}", approve(&denied.id, "8").await.err().unwrap());
    assert!(
        refused.contains("pr_review permission is \"deny\""),
        "{refused}"
    );
    assert!(server.received().is_empty());

    // Without a review_token nothing is sent.
    let refused = format!("{:#}", approve(&reviewing.id, "8").await.err().unwrap());
    assert!(refused.contains("review_token"), "{refused}");
    assert!(server.received().is_empty());

    let review = "review_token = \"review\"\n";
    test_support::configure(&manager, &format!("{forge}{review}{direct}")).await;
    // The review account opened PR 7, so its approval is refused unsent.
    let refused = format!("{:#}", approve(&reviewing.id, "7").await.err().unwrap());
    assert!(refused.contains("review_token"), "{refused}");
    assert!(posted().is_empty());

    // Proposing asks approval before posting.
    let proposed = approve(&proposing.id, "8").await.err().unwrap();
    let Ok(Undecided(request)) = proposed.downcast::<Undecided>() else {
        panic!("expected an approval request");
    };
    let key = crate::config::permissions::PermissionKey::PrReview;
    assert_eq!(
        request.target,
        crate::daemon::approvals::Target::Action(key)
    );
    assert!(request.name.contains(&"b".repeat(40)), "{}", request.name);
    assert!(posted().is_empty());

    // Once approved, the same review is posted as the review account, as
    // a direct permission posts it at once.
    let decision = manager.coordination.decide_approval_as(
        &*manager,
        Caller::root(),
        request.number,
        true,
        None,
        Default::default(),
        None,
    );
    decision.await.unwrap();
    approve(&proposing.id, "8").await.unwrap();
    approve(&reviewing.id, "8").await.unwrap();
    let review = Some("token review".to_owned());
    assert_eq!(posted(), [review.clone(), review]);
}

/// A caller views the items of a space outside its subtree as its
/// `read_any_space` permission allows, and links none there, which names
/// who controls that space instead.
#[tokio::test]
async fn a_caller_views_the_items_of_a_space_it_reads_and_links_none() {
    use crate::daemon::test_support::readers::{
        NARROW, READING, allowed, refusal, workspace_beside_readers,
    };
    use crate::forge::items::{link::Selection, reference::ItemInput};
    use crate::protocol::ItemContext;
    let (temp, manager) = crate::daemon::test_support::manager().await;
    let top = workspace_beside_readers(&manager, temp.path()).await;
    let context = || ItemContext::space(SpaceSelector::id(&top.id)).into();
    let view = || ItemMethod::ViewItems {
        target: context(),
        selection: Selection::default(),
        comments: false,
    };
    let select = || ItemMethod::SelectItems {
        target: context(),
        selection: Selection::default(),
        elsewhere: false,
    };
    let link = ItemMethod::LinkItem {
        space: SpaceSelector::id(&top.id),
        kind: crate::forge::items::link::LinkKind::Issue,
        item: ItemInput::Number(1),
        relation: crate::model::Relation::Related,
        title: None,
        claim: Default::default(),
    };
    assert!(allowed(&manager, READING, view()).await);
    assert!(allowed(&manager, READING, select()).await);
    assert!(!allowed(&manager, NARROW, view()).await);
    assert!(!allowed(&manager, NARROW, select()).await);
    let refused = refusal(&manager, READING, link).await.unwrap();
    assert!(refused.contains("the user coordinates it"), "{refused}");
}
