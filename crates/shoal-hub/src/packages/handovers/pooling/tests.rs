use serde_json::json;
use shoal_protocol::repository::OriginKey;
use shoal_protocol::{
    placement::snapshot::{AgentStart, Lifetime, Request},
    priority::Priority,
    rank::{CarriedRank, Tier},
};

use super::*;

fn listed(fields: serde_json::Value) -> Listed {
    let mut listed = json!({
        "machine": "laptop",
        "id": "work",
        "number": 7,
        "name": "Fix the parser",
        "parent": "lead",
        "status": "inactive",
        "reported_at": 0,
        "worktree": {"branch": "fix-parser"},
        "repository": {"origin": "git.example.com/me/repo", "name": "repo"},
    });
    let fields = fields.as_object().unwrap().clone();
    listed.as_object_mut().unwrap().extend(fields);
    serde_json::from_value(listed).unwrap()
}

fn start(origin: Option<&str>) -> PackageStart {
    PackageStart {
        request: Request {
            origin: origin.map(OriginKey::of),
            base: None,
            agent: Some(AgentStart {
                agent: Some("claude".into()),
                mode: Some("worker".into()),
                ..AgentStart::default()
            }),
            lifetime: Lifetime::Lasting,
            caller: MemberId::from(String::new()),
            parent: None,
            skipped: Vec::new(),
            origin_elsewhere: false,
            caller_only: Vec::new(),
            holding: Vec::new(),
        },
        rank: CarriedRank {
            priority: Some(Priority::URGENT),
            tier: Tier::Finishing,
            created_at: UnixTime::from_seconds(1_000),
        },
    }
}

#[test]
fn a_workspace_waits_in_the_pool_keeping_its_rank() {
    let from = MemberId::from("laptop".to_owned());
    let start = start(Some("git.example.com/me/repo"));
    let now = UnixTime::from_seconds(5_000);
    let task = pool_task(&listed(json!({})), &from, &start, now).unwrap();
    assert_eq!(task.space, SpaceId::from("work".to_owned()));
    assert_eq!(task.number.get(), 7);
    assert_eq!(task.parent, SpaceId::from("lead".to_owned()));
    assert_eq!(task.priority, Some(Priority::URGENT));
    assert_eq!(task.handover(), Some((&from, &start.rank)));
    assert_eq!(task.request, start.request);
    assert!(task.issues.is_empty());
}

#[test]
fn a_pool_task_keeps_the_identity_and_rank_of_a_space_without_a_worktree() {
    let from = MemberId::from("laptop".to_owned());
    let start = start(Some("git.example.com/me/repo"));
    let chat = listed(json!({"worktree": null}));
    let task = pool_task(&chat, &from, &start, UnixTime::from_seconds(0)).unwrap();
    assert_eq!(task.space, chat.space.id);
    assert_eq!(task.number, chat.space.number);
    assert_eq!(task.handover(), Some((&from, &start.rank)));
    assert_eq!(task.request, start.request);
}

#[test]
fn a_space_without_an_origin_goes_to_a_machine_at_once() {
    let from = MemberId::from("laptop".to_owned());
    let task = pool_task(
        &listed(json!({})),
        &from,
        &start(None),
        UnixTime::from_seconds(0),
    );
    assert!(task.is_none());
}

#[tokio::test]
async fn handover_places_a_chat_by_the_mode_the_agent_will_run() {
    use crate::packages::tests::{hub, report};
    use crate::stand_in::{StandIn, launching};
    use shoal_protocol::{hub::directory::Report, placement::snapshot::Capacity};

    let root = tempfile::tempdir().unwrap();
    let hub = hub(&root, "", &["laptop"]).await;
    report(&hub, "laptop", &["work"]).await;
    let own = hub.own_member().await.unwrap();
    let from = MemberId::from("laptop".to_owned());
    let space = SpaceId::from("work".to_owned());
    let daemon = StandIn::default();
    let place = async |mode: &str, limit: u32| {
        let room = Capacity {
            launches: launching(&["claude"]),
            max_heavy_agents: Some(limit),
            heavy_free: limit,
            light_free: true,
            ..Capacity::default()
        };
        let link = (&own, hub.links.token(&own));
        hub.capacities
            .keep(link, &Report::Whole(Vec::new()), Some(room), None);
        let mut start = start(Some("git.example.com/me/repo"));
        start.request.agent.as_mut().unwrap().mode = Some(mode.into());
        hub.place_elsewhere(&daemon, (&from, &space), &start)
            .await
            .unwrap()
    };

    assert_eq!(place("worker", 0).await, None);
    let light = place("plan", 0).await;
    assert!(matches!(light, Some(Placing::Machine(_))), "{light:?}");
    let heavy = place("worker", 1).await;
    assert!(matches!(heavy, Some(Placing::Pool(_))), "{heavy:?}");
}
