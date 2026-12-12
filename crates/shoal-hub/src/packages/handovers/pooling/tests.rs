use serde_json::json;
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
            origin: origin.map(str::to_owned),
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
    assert_eq!(task.parent, Some(SpaceId::from("lead".to_owned())));
    assert_eq!(task.priority, Some(Priority::URGENT));
    assert_eq!(task.handover(), Some((&from, &start.rank)));
    assert_eq!(task.request, start.request);
    assert!(task.issues.is_empty());
}

#[test]
fn a_chat_goes_to_a_machine_at_once() {
    let from = MemberId::from("laptop".to_owned());
    let start = start(Some("git.example.com/me/repo"));
    let chat = listed(json!({"worktree": null}));
    assert!(pool_task(&chat, &from, &start, UnixTime::from_seconds(0)).is_none());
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
