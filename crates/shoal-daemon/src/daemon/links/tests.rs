use super::*;
use crate::daemon::scope::Caller;
use crate::{daemon::Manager, forge::items::link::LinkKind, model::Relation};
use crate::{
    daemon::test_support::{git, manager, repository},
    model::LinkedItem,
};
use shoal_daemon_base::events::EventKind;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::events::{EventItem, LinkEvent};
use shoal_protocol::links::Linked;
use shoal_protocol::space_names::SpaceSelector;

async fn workspace_with_origin() -> (tempfile::TempDir, std::sync::Arc<Manager>, SpaceId) {
    let (root, manager) = manager().await;
    let path = repository(root.path(), "repo");
    git(&path, &["config", "protocol.allow", "never"]);
    let repo = manager
        .repositories
        .register(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(
            &repo.id,
            "relations".into(),
            Some("HEAD".into()),
            None,
            None,
        )
        .await
        .unwrap();
    git(
        &path,
        &["remote", "add", "origin", "https://github.com/team/repo"],
    );
    (root, manager, workspace.id)
}

async fn link_events(manager: &Manager, kind: EventKind) -> Vec<LinkEvent> {
    manager
        .space_events(None, 100)
        .await
        .unwrap()
        .into_iter()
        .filter_map(|item| match item {
            EventItem::Event(event) if event.details.kind() == kind => match event.details.event {
                shoal_protocol::events::SpaceEvent::Linked { link }
                | shoal_protocol::events::SpaceEvent::Unlinked { link } => Some(*link),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn linking_an_item_again_replaces_its_recorded_relation() {
    let (_root, manager, id) = workspace_with_origin().await;
    let issue = "https://github.com/team/repo/issues/40";
    let pr = "https://github.com/team/repo/pull/41";
    manager
        .links
        .link_item(
            &*manager,
            &SpaceSelector::id(&id),
            LinkKind::Issue,
            &"40".parse().unwrap(),
            Relation::Opened,
            Some("Report".into()),
            shoal_protocol::links::issue::Claim::Sole,
            Caller::root(),
        )
        .await
        .unwrap();
    manager
        .links
        .link_item(
            &*manager,
            &SpaceSelector::id(&id),
            LinkKind::Issue,
            &issue.parse().unwrap(),
            Relation::Opened,
            Some("Follow-up".into()),
            shoal_protocol::links::issue::Claim::Sole,
            Caller::root(),
        )
        .await
        .unwrap();
    manager
        .links
        .link_item(
            &*manager,
            &SpaceSelector::id(&id),
            LinkKind::Pr,
            &"41".parse().unwrap(),
            Relation::Related,
            None,
            shoal_protocol::links::issue::Claim::Sole,
            Caller::root(),
        )
        .await
        .unwrap();
    manager
        .links
        .link_item(
            &*manager,
            &SpaceSelector::id(&id),
            LinkKind::Issue,
            &"40".parse().unwrap(),
            Relation::Related,
            Some("Report".into()),
            shoal_protocol::links::issue::Claim::Sole,
            Caller::root(),
        )
        .await
        .unwrap();

    let links = manager.spaces.workspace_by_id(&id).await.unwrap().links;
    assert!(links.issues.is_empty());
    assert!(links.prs.is_empty());
    assert!(links.opened.is_empty());
    assert_eq!(
        links.related[1],
        LinkedItem {
            url: issue.parse().unwrap(),
            title: Some("Report".into()),
        }
    );
    let related: Vec<_> = links.related.iter().map(|item| item.url.url()).collect();
    assert_eq!(related, [pr, issue]);
    let linked = link_events(&manager, EventKind::Linked).await;
    assert_eq!(linked.len(), 3);
    assert_eq!(linked[0].relation, Relation::Opened);
    assert_eq!(linked[1].relation, Relation::Related);
    assert!(
        manager
            .links
            .link_item(
                &*manager,
                &SpaceSelector::id(&id),
                LinkKind::Issue,
                &"https://github.com/other/repo/issues/1".parse().unwrap(),
                Relation::Related,
                Some("Report".into()),
                shoal_protocol::links::issue::Claim::Sole,
                Caller::root()
            )
            .await
            .is_err()
    );

    manager
        .links
        .unlink_items(
            &*manager,
            &SpaceSelector::id(&id),
            Relation::Related,
            Some(LinkKind::Pr),
            Some(&"41".parse().unwrap()),
        )
        .await
        .unwrap();
    assert!(
        manager
            .links
            .unlink_items(
                &*manager,
                &SpaceSelector::id(&id),
                Relation::Related,
                Some(LinkKind::Pr),
                Some(&"41".parse().unwrap())
            )
            .await
            .is_err()
    );
    manager
        .links
        .unlink_items(
            &*manager,
            &SpaceSelector::id(&id),
            Relation::Related,
            None,
            None,
        )
        .await
        .unwrap();
    assert!(
        manager
            .links
            .unlink_items(
                &*manager,
                &SpaceSelector::id(&id),
                Relation::Related,
                None,
                None
            )
            .await
            .is_err()
    );
    let links = manager.spaces.workspace_by_id(&id).await.unwrap().links;
    assert!(links.related.is_empty() && links.opened.is_empty());
    let unlinked = link_events(&manager, EventKind::Unlinked).await;
    let relations: Vec<_> = unlinked.iter().map(|link| link.relation).collect();
    assert_eq!(
        relations,
        [Relation::Opened, Relation::Related, Relation::Related]
    );
}

async fn link_issue(manager: &Manager, id: &SpaceId, relation: Relation) -> Result<Linked> {
    let input = "7".parse().unwrap();
    let title = Some("Fix".into());
    (manager.links.link_item(
        manager,
        &SpaceSelector::id(id),
        LinkKind::Issue,
        &input,
        relation,
        title,
        shoal_protocol::links::issue::Claim::Sole,
        Caller::root(),
    ))
    .await
}

#[tokio::test]
async fn an_assignment_replaces_the_recorded_relation_and_refuses_another() {
    let (_root, manager, id) = workspace_with_origin().await;
    link_issue(&manager, &id, Relation::Related).await.unwrap();
    link_issue(&manager, &id, Relation::Assigned).await.unwrap();

    let links = manager.spaces.workspace_by_id(&id).await.unwrap().links;
    let issue = links.issue().map(|issue| issue.url.url());
    assert_eq!(issue, Some("https://github.com/team/repo/issues/7"));
    assert!(links.related.is_empty());
    for relation in [Relation::Opened, Relation::Related] {
        let refused = link_issue(&manager, &id, relation).await.unwrap_err();
        assert!(
            format!("{refused:#}").contains("linked as assigned"),
            "{refused:#}"
        );
    }
    let links = manager.spaces.workspace_by_id(&id).await.unwrap().links;
    assert!(links.issue().is_some() && links.opened.is_empty() && links.related.is_empty());
}

#[tokio::test]
async fn assigned_relation_uses_the_issue_link() {
    let (_root, manager, id) = workspace_with_origin().await;
    let issue = "https://github.com/team/repo/issues/7";
    manager
        .links
        .link_item(
            &*manager,
            &SpaceSelector::id(&id),
            LinkKind::Issue,
            &"7".parse().unwrap(),
            Relation::Assigned,
            Some("Fix".into()),
            shoal_protocol::links::issue::Claim::Sole,
            Caller::root(),
        )
        .await
        .unwrap();
    let links = manager.spaces.workspace_by_id(&id).await.unwrap().links;
    assert_eq!(links.issue().map(|linked| linked.url.url()), Some(issue));
    assert!(links.opened.is_empty() && links.related.is_empty());
    assert_eq!(
        link_events(&manager, EventKind::Linked).await[0].relation,
        Relation::Assigned
    );
    manager
        .links
        .unlink_items(
            &*manager,
            &SpaceSelector::id(&id),
            Relation::Assigned,
            Some(LinkKind::Issue),
            None,
        )
        .await
        .unwrap();
    assert!(
        (manager
            .spaces
            .workspace_by_id(&id)
            .await
            .unwrap()
            .links
            .issues)
            .is_empty()
    );
    for kind in [Some(LinkKind::Issue), None] {
        let unlinked = manager
            .links
            .unlink_items(
                &*manager,
                &SpaceSelector::id(&id),
                Relation::Assigned,
                kind,
                None,
            )
            .await;
        assert!(unlinked.is_err());
    }
}

#[tokio::test]
async fn a_moved_worktree_takes_no_recorded_relations() {
    let (_root, manager, id) = workspace_with_origin().await;
    let path = manager
        .spaces
        .workspace_by_id(&id)
        .await
        .unwrap()
        .worktree
        .path;
    std::fs::remove_dir_all(&path).unwrap();
    assert!(
        manager
            .links
            .link_item(
                &*manager,
                &SpaceSelector::id(&id),
                LinkKind::Issue,
                &"40".parse().unwrap(),
                Relation::Related,
                Some("Report".into()),
                shoal_protocol::links::issue::Claim::Sole,
                Caller::root()
            )
            .await
            .is_err()
    );
    assert!(
        manager
            .links
            .unlink_items(
                &*manager,
                &SpaceSelector::id(&id),
                Relation::Related,
                None,
                None
            )
            .await
            .is_err()
    );
}

/// A server for the Forgejo repository `team/repo` that shows each issue and
/// PR but number 9, titled by its kind and number, without comments or
/// reviews, which a linked item's watch reads.
fn titled_items() -> shoal_forge::test_support::Server {
    shoal_forge::test_support::Server::start(|request| {
        let path = request.line.strip_prefix("GET /api/v1/repos/team/repo/");
        let item = path.and_then(|path| {
            (path.strip_prefix("issues/").map(|rest| ("Issue", rest)))
                .or_else(|| path.strip_prefix("pulls/").map(|rest| ("PR", rest)))
        });
        let Some((kind, rest)) = item.filter(|(_, rest)| *rest != "9") else {
            return (404, Vec::new(), Vec::new());
        };
        let Ok(number) = rest.parse::<u64>() else {
            return (200, Vec::new(), b"[]".to_vec());
        };
        let item = serde_json::json!({"number": number,
            "title": format!("{kind} {number}"), "state": "open", "merged": false,
            "head": {"ref": "topic"}, "base": {"ref": "main"}});
        (200, Vec::new(), item.to_string().into())
    })
}

/// A workspace whose origin is the Forgejo repository `team/repo` at
/// `host`, which the user's token reads.
async fn forge_workspace(host: &str) -> (tempfile::TempDir, std::sync::Arc<Manager>, SpaceId) {
    // Pins are this process's, which parallel tests replace; an answer stays.
    crate::forge::hosts::learn(host, crate::forge::backends::ForgeKind::Forgejo);
    let (root, manager) = manager().await;
    crate::daemon::test_support::configure(
        &manager,
        &format!("[machine.forges.\"{host}\"]\ntype = \"forgejo\"\nuser_token = \"user\"\n"),
    )
    .await;
    let path = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "titles".into(), None, None, None)
        .await
        .unwrap();
    git(
        &path,
        &[
            "remote",
            "add",
            "origin",
            &format!("http://{host}/team/repo"),
        ],
    );
    (root, manager, workspace.id)
}

#[tokio::test]
async fn an_issue_linked_without_its_title_gets_the_forges() {
    let server = titled_items();
    let (_root, manager, id) = forge_workspace(&server.host).await;
    let selector = SpaceSelector::id(&id);
    let link = |input: &str, relation| {
        let input = input.parse().unwrap();
        let (manager, selector) = (&manager, &selector);
        async move {
            (manager.links.link_item(
                &**manager,
                selector,
                LinkKind::Issue,
                &input,
                relation,
                None,
                shoal_protocol::links::issue::Claim::Sole,
                Caller::root(),
            ))
            .await
        }
    };
    for (input, relation) in [("5", Relation::Assigned), ("6", Relation::Related)] {
        assert_eq!(link(input, relation).await.unwrap().title_error, None);
    }
    // An issue the forge does not show is linked without a title.
    let unread = link("9", Relation::Opened).await.unwrap();

    let links = manager.spaces.workspace_by_id(&id).await.unwrap().links;
    assert_eq!(links.issues[0].title.as_deref(), Some("Issue 5"));
    assert_eq!(links.related[0].title.as_deref(), Some("Issue 6"));
    assert!(unread.title_error.is_some());
    assert_eq!(links.opened[0].title, None);
}

#[tokio::test]
async fn an_assigned_pr_keeps_its_title_until_it_is_unlinked() {
    let server = titled_items();
    let (_root, manager, id) = forge_workspace(&server.host).await;
    let selector = SpaceSelector::id(&id);
    let link = |input: &str, relation, title: Option<&str>| {
        let (input, title) = (input.parse().unwrap(), title.map(Into::into));
        let (manager, selector) = (&manager, &selector);
        async move {
            (manager.links.link_item(
                &**manager,
                selector,
                LinkKind::Pr,
                &input,
                relation,
                title,
                shoal_protocol::links::issue::Claim::Sole,
                Caller::root(),
            ))
            .await
        }
    };
    let titles = async || {
        let links = manager.spaces.workspace_by_id(&id).await.unwrap().links;
        let titles = |items: &[LinkedItem]| -> Vec<_> {
            items.iter().map(|item| item.title.clone()).collect()
        };
        (titles(&links.prs), titles(&links.related))
    };
    for (input, relation) in [("5", Relation::Assigned), ("6", Relation::Related)] {
        assert_eq!(link(input, relation, None).await.unwrap().title_error, None);
    }
    let read = (vec![Some("PR 5".into())], vec![Some("PR 6".into())]);
    assert_eq!(titles().await, read);
    // A title the caller knows replaces the recorded one, and an assignment
    // records the title the forge shows in place of the related link's.
    link("5", Relation::Assigned, Some("Renamed"))
        .await
        .unwrap();
    link("6", Relation::Assigned, None).await.unwrap();
    let assigned = vec![Some("Renamed".into()), Some("PR 6".into())];
    assert_eq!(titles().await, (assigned, Vec::new()));
    // An unlinked PR takes its title with it.
    let unlink = manager.links.unlink_items(
        &*manager,
        &selector,
        Relation::Assigned,
        Some(LinkKind::Pr),
        None,
    );
    unlink.await.unwrap();
    let recorded: i64 = (manager.store)
        .read(|tx| Ok(tx.query_row("SELECT COUNT(*) FROM space_pr_titles", [], |row| row.get(0))?))
        .await
        .unwrap();
    assert_eq!(recorded, 0);
}
