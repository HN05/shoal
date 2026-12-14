use anyhow::Result;
use shoal_core::test_support::git;
use shoal_daemon_base::{callers::Caller, events::EventKind};
use shoal_forge_types::items::link::LinkKind;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    events::{LinkEvent, SpaceEvent},
    links::{Linked, issue::Claim},
    model::{LinkedItem, Relation},
    space_names::SpaceSelector,
};

use crate::stand_in::{StandInRecords, fixture, ready_marks::Unmarked};

/// A workspace whose origin is `origin`, and the links' service over a
/// stand-in daemon with it, under the global config `config`.
struct Fixture {
    fixture: fixture::Fixture,
    id: SpaceId,
}

impl Fixture {
    async fn new(origin: &str, config: &str) -> Self {
        // Relinking a PR forgets the ready marks its space holds on it.
        let records = StandInRecords {
            ready_marks: Box::new(Unmarked),
            tree: Box::new(crate::stand_in::tree::Apart),
            ..StandInRecords::default()
        };
        let mut fixture = fixture::Fixture::over(config, records).await;
        git(&fixture.checkout, &["config", "protocol.allow", "never"]);
        fixture.origin(origin);
        let id = fixture.workspace("workspace", "fix").await.id;
        Self { fixture, id }
    }

    /// A workspace whose origin is GitHub's `team/repo`.
    async fn on_github() -> Self {
        Self::new("https://github.com/team/repo", "").await
    }

    /// A workspace whose origin is the Forgejo repository `team/repo` at
    /// `host`, which the user's token reads.
    async fn on_forgejo(host: &str) -> Self {
        let config =
            format!("[machine.forges.\"{host}\"]\ntype = \"forgejo\"\nuser_token = \"user\"\n");
        Self::new(&format!("http://{host}/team/repo"), &config).await
    }

    async fn link(
        &self,
        kind: LinkKind,
        input: &str,
        relation: Relation,
        title: Option<&str>,
    ) -> Result<Linked> {
        let selector = SpaceSelector::id(&self.id);
        let input = input.parse().unwrap();
        let title = title.map(Into::into);
        (self.fixture.links)
            .link_item(
                &self.fixture.daemon,
                &selector,
                kind,
                &input,
                relation,
                title,
                Claim::Sole,
                Caller::root(),
            )
            .await
    }

    async fn unlink(
        &self,
        relation: Relation,
        kind: Option<LinkKind>,
        input: Option<&str>,
    ) -> Result<()> {
        let selector = SpaceSelector::id(&self.id);
        let input = input.map(|input| input.parse().unwrap());
        let unlinked = (self.fixture.links).unlink_items(
            &self.fixture.daemon,
            &selector,
            relation,
            kind,
            input.as_ref(),
        );
        unlinked.await.map(drop)
    }

    fn links_of_space(&self) -> shoal_protocol::model::SpaceLinks {
        self.fixture.space_links(&self.id)
    }

    /// The link changes of `kind` the journal records, oldest first.
    async fn link_events(&self, kind: EventKind) -> Vec<LinkEvent> {
        let events = self.fixture.events(&self.id).await;
        (events.into_iter())
            .filter(|details| details.kind() == kind)
            .filter_map(|details| match details.event {
                SpaceEvent::Linked { link } | SpaceEvent::Unlinked { link } => Some(*link),
                _ => None,
            })
            .collect()
    }
}

#[tokio::test]
async fn linking_an_item_again_replaces_its_recorded_relation() {
    let fixture = Fixture::on_github().await;
    let issue = "https://github.com/team/repo/issues/40";
    let pr = "https://github.com/team/repo/pull/41";
    let report = Some("Report");
    fixture
        .link(LinkKind::Issue, "40", Relation::Opened, report)
        .await
        .unwrap();
    let follow_up = Some("Follow-up");
    fixture
        .link(LinkKind::Issue, issue, Relation::Opened, follow_up)
        .await
        .unwrap();
    fixture
        .link(LinkKind::Pr, "41", Relation::Related, None)
        .await
        .unwrap();
    fixture
        .link(LinkKind::Issue, "40", Relation::Related, report)
        .await
        .unwrap();

    let links = fixture.links_of_space();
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
    let linked = fixture.link_events(EventKind::Linked).await;
    assert_eq!(linked.len(), 3);
    assert_eq!(linked[0].relation, Relation::Opened);
    assert_eq!(linked[1].relation, Relation::Related);
    let elsewhere = "https://github.com/other/repo/issues/1";
    let refused = fixture.link(LinkKind::Issue, elsewhere, Relation::Related, report);
    assert!(refused.await.is_err());

    let pr = (Some(LinkKind::Pr), Some("41"));
    fixture.unlink(Relation::Related, pr.0, pr.1).await.unwrap();
    assert!(fixture.unlink(Relation::Related, pr.0, pr.1).await.is_err());
    fixture.unlink(Relation::Related, None, None).await.unwrap();
    assert!(fixture.unlink(Relation::Related, None, None).await.is_err());
    let links = fixture.links_of_space();
    assert!(links.related.is_empty() && links.opened.is_empty());
    let unlinked = fixture.link_events(EventKind::Unlinked).await;
    let relations: Vec<_> = unlinked.iter().map(|link| link.relation).collect();
    assert_eq!(
        relations,
        [Relation::Opened, Relation::Related, Relation::Related]
    );
}

#[tokio::test]
async fn an_assignment_replaces_the_recorded_relation_and_refuses_another() {
    let fixture = Fixture::on_github().await;
    let fix = Some("Fix");
    fixture
        .link(LinkKind::Issue, "7", Relation::Related, fix)
        .await
        .unwrap();
    fixture
        .link(LinkKind::Issue, "7", Relation::Assigned, fix)
        .await
        .unwrap();

    let links = fixture.links_of_space();
    let issue = links.issue().map(|issue| issue.url.url());
    assert_eq!(issue, Some("https://github.com/team/repo/issues/7"));
    assert!(links.related.is_empty());
    for relation in [Relation::Opened, Relation::Related] {
        let refused = fixture.link(LinkKind::Issue, "7", relation, fix);
        let refused = refused.await.unwrap_err();
        assert!(
            format!("{refused:#}").contains("linked as assigned"),
            "{refused:#}"
        );
    }
    let links = fixture.links_of_space();
    assert!(links.issue().is_some() && links.opened.is_empty() && links.related.is_empty());
}

#[tokio::test]
async fn assigned_relation_uses_the_issue_link() {
    let fixture = Fixture::on_github().await;
    let issue = "https://github.com/team/repo/issues/7";
    let fix = Some("Fix");
    fixture
        .link(LinkKind::Issue, "7", Relation::Assigned, fix)
        .await
        .unwrap();
    let links = fixture.links_of_space();
    assert_eq!(links.issue().map(|linked| linked.url.url()), Some(issue));
    assert!(links.opened.is_empty() && links.related.is_empty());
    let linked = fixture.link_events(EventKind::Linked).await;
    assert_eq!(linked[0].relation, Relation::Assigned);
    let issues = Some(LinkKind::Issue);
    fixture
        .unlink(Relation::Assigned, issues, None)
        .await
        .unwrap();
    assert!(fixture.links_of_space().issues.is_empty());
    for kind in [Some(LinkKind::Issue), None] {
        assert!(
            fixture
                .unlink(Relation::Assigned, kind, None)
                .await
                .is_err()
        );
    }
}

#[tokio::test]
async fn a_moved_worktree_takes_no_recorded_relations() {
    let mut fixture = Fixture::on_github().await;
    fixture.fixture.daemon.moved.insert(fixture.id.clone());
    let report = Some("Report");
    let linked = fixture.link(LinkKind::Issue, "40", Relation::Related, report);
    assert!(linked.await.is_err());
    assert!(fixture.unlink(Relation::Related, None, None).await.is_err());
}

/// A server for the Forgejo repository `team/repo` that shows each issue and
/// PR but number 9, titled by its kind and number, without comments or
/// reviews, which a linked item's watch reads.
fn titled_items() -> shoal_forge::test_support::Server {
    shoal_forge::test_support::Server::start(|request| {
        let path = request.line.strip_prefix("GET /api/v1/repos/team/repo/");
        if path.is_some_and(|path| path.starts_with("commits/head/status")) {
            return (
                200,
                Vec::new(),
                br#"{"total_count":0,"statuses":[]}"#.to_vec(),
            );
        }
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
            "head": {"ref": "topic", "sha": "head"}, "base": {"ref": "main"}});
        (200, Vec::new(), item.to_string().into())
    })
}

#[tokio::test]
async fn an_issue_linked_without_its_title_gets_the_forges() {
    let server = titled_items();
    let fixture = Fixture::on_forgejo(&server.host).await;
    for (input, relation) in [("5", Relation::Assigned), ("6", Relation::Related)] {
        let linked = fixture.link(LinkKind::Issue, input, relation, None);
        assert_eq!(linked.await.unwrap().title_error, None);
    }
    // An issue the forge does not show is linked without a title.
    let unread = fixture.link(LinkKind::Issue, "9", Relation::Opened, None);
    let unread = unread.await.unwrap();

    let links = fixture.links_of_space();
    assert_eq!(links.issues[0].title.as_deref(), Some("Issue 5"));
    assert_eq!(links.related[0].title.as_deref(), Some("Issue 6"));
    assert!(unread.title_error.is_some());
    assert_eq!(links.opened[0].title, None);
}

#[tokio::test]
async fn an_assigned_pr_keeps_its_title_until_it_is_unlinked() {
    let server = titled_items();
    let fixture = Fixture::on_forgejo(&server.host).await;
    let titles = || {
        let links = fixture.links_of_space();
        let titles = |items: &[LinkedItem]| -> Vec<_> {
            items.iter().map(|item| item.title.clone()).collect()
        };
        (titles(&links.prs), titles(&links.related))
    };
    for (input, relation) in [("5", Relation::Assigned), ("6", Relation::Related)] {
        let linked = fixture.link(LinkKind::Pr, input, relation, None);
        assert_eq!(linked.await.unwrap().title_error, None);
    }
    let read = (vec![Some("PR 5".into())], vec![Some("PR 6".into())]);
    assert_eq!(titles(), read);
    // A title the caller knows replaces the recorded one, and an assignment
    // records the title the forge shows in place of the related link's.
    let renamed = Some("Renamed");
    fixture
        .link(LinkKind::Pr, "5", Relation::Assigned, renamed)
        .await
        .unwrap();
    fixture
        .link(LinkKind::Pr, "6", Relation::Assigned, None)
        .await
        .unwrap();
    let assigned = vec![Some("Renamed".into()), Some("PR 6".into())];
    assert_eq!(titles(), (assigned, Vec::new()));
    // An unlinked PR takes its title with it.
    let prs = Some(LinkKind::Pr);
    fixture.unlink(Relation::Assigned, prs, None).await.unwrap();
    let state = fixture.fixture.store.state();
    let recorded = state.dump().unwrap();
    let titles = (recorded.iter()).filter(|(kind, ..)| *kind == "space_pr_titles");
    assert_eq!(titles.count(), 0);
}

#[tokio::test]
async fn assigning_a_related_pr_keeps_pending_activity_and_unlinking_discards_it() {
    use crate::wait::{cursor::cursor_record, followed::observed_item};
    use shoal_forge_types::updates::SnapshotState;

    let server = titled_items();
    let fixture = Fixture::on_forgejo(&server.host).await;
    let id = &fixture.id;
    let link = |input, relation| fixture.link(LinkKind::Pr, input, relation, Some("Fix"));
    for number in ["5", "6"] {
        link(number, Relation::Related).await.unwrap();
    }
    let urls: Vec<_> = fixture
        .links_of_space()
        .related
        .into_iter()
        .map(|item| item.url.to_string())
        .collect();
    let closed = SnapshotState::Closed;
    let read = || {
        fixture::stored(
            closed,
            serde_json::json!({"kind":"pr", "comments":{}, "checks":{}, "errors":{}}),
        )
    };
    let observations = urls.iter().map(|url| (url.clone(), read())).collect();
    let pending = fixture
        .fixture
        .record_pr_activity(id, observations)
        .await
        .unwrap();
    assert_eq!(pending.len(), 2, "{pending:?}");
    link("5", Relation::Assigned).await.unwrap();
    fixture
        .unlink(Relation::Related, Some(LinkKind::Pr), Some("6"))
        .await
        .unwrap();
    let state = fixture.fixture.store.state();
    let promoted = cursor_record(&state, id, &urls[0]).unwrap();
    assert_eq!(promoted.pending, pending[..1]);
    assert!(observed_item(&state, id, &urls[0]).is_some());
    assert!(cursor_record(&state, id, &urls[1]).is_none());
    assert!(observed_item(&state, id, &urls[1]).is_none());
}

#[tokio::test]
async fn opening_items_delivers_only_the_pr_that_already_existed() {
    use shoal_forge_types::{
        items::{item::Item, link::ItemKind},
        updates::UpdateKind,
    };
    use shoal_protocol::model::Actor;

    let server = titled_items();
    let fixture = Fixture::on_forgejo(&server.host).await;
    let (id, links, daemon) = (&fixture.id, &fixture.fixture.links, &fixture.fixture.daemon);
    daemon.agents.lock().unwrap().insert(id.clone());
    let item = |kind: ItemKind, number| -> Item {
        let path = match kind {
            ItemKind::Issue => "issues",
            ItemKind::Pr => "pulls",
        };
        serde_json::from_value(serde_json::json!({
            "kind": kind, "number": number, "title": "Fix", "state": "open", "labels": [],
            "url": format!("http://{}/team/repo/{path}/{number}", server.host),
            "pr": (kind == ItemKind::Pr).then(|| serde_json::json!({"head": "fix", "base": "main", "draft": false})),
        })).unwrap()
    };
    for created in [item(ItemKind::Issue, 5), item(ItemKind::Pr, 6)] {
        let (assigned, _) = links
            .keep_created(daemon, id, created.kind, &created, true, Actor::Agent)
            .await
            .unwrap();
        assert!(assigned);
    }
    let existing = item(ItemKind::Pr, 7);
    links
        .link_open_pull(daemon, &daemon.workspaces[0], &existing)
        .await
        .unwrap();
    let updates = links
        .agent_updates(daemon, &SpaceSelector::id(id))
        .await
        .unwrap()
        .updates;
    assert_eq!(updates.len(), 1, "{updates:?}");
    assert_eq!(updates[0].url, existing.url.to_string());
    assert_eq!(updates[0].kind, UpdateKind::Assigned, "{updates:?}");
}
