use shoal_daemon_base::callers::Access;
use shoal_daemon_base::callers::Caller;
use shoal_forge_types::items::{
    action::Action,
    review::{NewReview, ReviewVerdict},
};

use super::*;

#[test]
fn a_scoped_verdict_is_the_space_s_own_post_and_the_user_s_is_not() {
    let approval = Action::Review(NewReview {
        verdict: ReviewVerdict::Approve,
        body: "Looks right".into(),
        comments: Vec::new(),
        commit: None,
        of: None,
    });
    let posted = || vec!["review-1".to_owned()];
    let scoped = Caller {
        space_id: "space".into(),
        execution: None,
        granted: None,
        access: Access::Full,
        vouched: None,
        device: None,
    };
    assert_eq!(own_posts(&approval, &scoped, posted()), posted());
    assert!(own_posts(&approval, Caller::root(), posted()).is_empty());
}

#[tokio::test]
async fn a_merge_naming_no_method_takes_the_configured_one() {
    use shoal_forge_types::items::action::MergeMethod;
    let root = tempfile::tempdir().unwrap();
    let repo: shoal_protocol::model::Repository = serde_json::from_value(serde_json::json!({
        "id": "repo",
        "path": root.path(),
        "source": root.path(),
        "number": 1, "last_used": 0,
        "workspaces_dir": root.path(),
    }))
    .unwrap();
    let daemon = crate::stand_in::StandIn {
        repositories: vec![repo.clone()],
        config: Some(shoal_core::test_support::global_config(
            "[merge]\nmethod = \"squash\"\n",
        )),
        repository_files: [(repo.id.clone(), "[merge]\nmethod = \"rebase\"\n".into())].into(),
        ..Default::default()
    };
    let merge = |method| Action::Merge {
        method,
        message: None,
        delete_branch: false,
        head: None,
    };
    let method = async |place: Option<&Place>, mut action| {
        configure_merge(&daemon, place, &mut action).await.unwrap();
        match action {
            Action::Merge { method, .. } => method,
            other => panic!("not a merge: {other:?}"),
        }
    };
    let checkout = Place::Checkout(repo);
    assert_eq!(
        method(Some(&checkout), merge(None)).await,
        Some(MergeMethod::Rebase)
    );
    // Another repository than the request's own takes the global config's.
    assert_eq!(method(None, merge(None)).await, Some(MergeMethod::Squash));
    assert_eq!(
        method(Some(&checkout), merge(Some(MergeMethod::Merge))).await,
        Some(MergeMethod::Merge)
    );
}

#[tokio::test]
async fn a_workspace_being_removed_opens_nothing_and_keeps_late_items_unlinked() {
    use shoal_forge_types::items::{
        create::{NewIssue, PullOptions},
        item::{Item, ItemState},
        link::ItemKind,
    };
    use shoal_protocol::{
        events::SpaceEvent, model::Actor, protocol::ItemContext, space_names::SpaceSelector,
        state::WorkspaceState,
    };

    use crate::stand_in::fixture::Fixture;

    let mut fixture = Fixture::new("").await;
    let id = fixture.workspace("workspace", "topic").await.id;
    let item = |number: u64| Item {
        kind: ItemKind::Issue,
        number,
        url: format!("https://forge.example/team/repo/issues/{number}")
            .parse()
            .unwrap(),
        title: "Follow-up".into(),
        state: ItemState::Open,
        labels: Vec::new(),
        assignees: Vec::new(),
        milestone: None,
        pr: None,
    };
    let keep = async |fixture: &Fixture, item: Item| {
        let (links, daemon) = (&fixture.links, &fixture.daemon);
        (links.keep_created(daemon, &id, ItemKind::Issue, &item, true, Actor::User)).await
    };

    // A link failing for another reason still fails, after the record.
    keep(&fixture, item(1)).await.unwrap_err();
    assert_eq!(fixture.space_links(&id).opened.len(), 1);

    let removed = id.clone();
    let removing = move |tx: &shoal_store::Write<'_>| {
        shoal_store::test_support::lifecycles::put_workspace(tx, &removed, WorkspaceState::Removing)
    };
    fixture.store.write(removing).await.unwrap();
    fixture.daemon.workspaces[0].state = WorkspaceState::Removing;
    // Refused before the forge is consulted: the repository has no origin.
    let issue = NewIssue {
        title: "Follow-up".into(),
        ..NewIssue::default()
    };
    // Naming its own repository as the one it acts in changes nothing.
    let contexts = [
        ItemContext::space(SpaceSelector::id(&id)),
        ItemContext::Space {
            space: SpaceSelector::id(&id),
            repository: Some("repo".into()),
        },
    ];
    let (links, daemon) = (&fixture.links, &fixture.daemon);
    for context in contexts {
        let target = context.into();
        let opened = links.open_issue(
            daemon,
            &target,
            issue.clone(),
            Default::default(),
            Caller::root(),
        );
        let error = opened.await.unwrap_err();
        assert!(
            format!("{error:#}").contains("cannot accept an issue"),
            "{error:#}"
        );
    }
    let selector = SpaceSelector::id(&id);
    let opened = links.open_pull(
        daemon,
        &selector,
        PullOptions::default(),
        false,
        None,
        Caller::root(),
    );
    let error = opened.await.unwrap_err();
    assert!(
        format!("{error:#}").contains("cannot accept a PR"),
        "{error:#}"
    );

    // An item created after the check but before removal reserved the
    // workspace keeps its creation event and comes back with a warning.
    let (linked, warning) = keep(&fixture, item(2)).await.unwrap();
    assert!(!linked);
    assert!(!warning.is_empty());
    assert_eq!(fixture.space_links(&id).opened.len(), 1);
    let events = fixture.events(&id).await;
    let created = (events.iter())
        .filter(|details| matches!(details.event, SpaceEvent::ItemChanged { .. }))
        .count();
    assert_eq!(created, 2);
}
