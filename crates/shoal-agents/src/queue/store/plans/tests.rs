use crate::forge::items::reference::ItemInput;
use crate::model::{QueueEntry, QueuedStart};
use crate::protocol::operations::{LaunchIssue, QueuedLaunch};
use crate::queue::tests::{claude, queued_in};
use crate::stand_in::Fixture;
use shoal_protocol::launches::LaunchSource;

/// A start that gives every field of its launch a queue request keeps,
/// with its caller starting it.
fn everything() -> QueuedStart {
    let launch = QueuedLaunch {
        prompt: Some("Fix the login".into()),
        mode: Some("plan".into()),
        narrowing: crate::config::permissions::PermissionChange::assigned("merge=direct")
            .unwrap()
            .set,
        model: crate::agent::ModelChoice {
            model: Some("opus".into()),
            effort: Some("high".into()),
        },
        args: vec!["--fast".into()],
        fork: Some("parent-session".into()),
        issue: Some(LaunchIssue {
            url: "https://forge.example/team/repo/issues/7".parse().unwrap(),
            title: "Fix the login".into(),
            labels: vec!["bug".into()],
        }),
        run: Some(
            "https://forge.example/team/repo/actions/runs/3"
                .parse()
                .unwrap(),
        ),
        env: Some([("PLACE".to_owned(), "beside".to_owned())].into()),
        here: true,
        source: Some(LaunchSource::Trigger {
            name: "nightly".into(),
            firing: "nightly".into(),
        }),
        ..claude()
    };
    let pr = Some("8".parse().unwrap());
    QueuedStart { launch, pr }
}

/// The plan `entry`'s record keeps, and the start the record gives back.
fn stored(fixture: &Fixture, entry: &QueueEntry) -> (serde_json::Value, QueuedStart) {
    let state = fixture.agents.store.state();
    crate::queue::store::seeds::entry(&state, entry.id.as_str(), |entry| {
        let record = serde_json::to_value(entry.queued).unwrap();
        let start = crate::queue::store::queued_start(entry.queued).unwrap();
        (record["plan"].clone(), start)
    })
    .unwrap()
}

#[tokio::test]
async fn a_launch_row_gives_back_the_start_it_keeps_in_its_columns_and_plan() {
    let fixture = Fixture::new().await;
    let workspace = fixture.workspace("work").await;
    let mut request = queued_in(&workspace, claude());
    request.start = everything();
    let daemon = &*fixture.daemon;
    let admission = fixture.agents.queue_add(daemon, request).await.unwrap();

    let (plan, start) = stored(&fixture, &admission.entry.unwrap());

    let written = serde_json::to_value(everything()).unwrap();
    assert_eq!(serde_json::to_value(start).unwrap(), written);
    let launch = &plan["launch"];
    for column in ["agent", "mode", "narrowing", "source"] {
        assert_eq!(launch.get(column), None, "{plan}");
    }
    assert_eq!(launch["issue"], "https://forge.example/team/repo/issues/7");
}

/// Plans as launches' rows keep them, which take every part of their shape.
/// A ranked launch's plan with each of the agent settings a start may
/// give.
pub(crate) fn ranked_plans() -> Vec<super::StoredStart> {
    let settings = shoal_protocol::test_support::agent_tiers::settings();
    (settings.into_iter())
        .map(|settings| {
            let plan = serde_json::json!({"launch": {"agent_settings": settings, "ranked": true}});
            serde_json::from_value(plan).unwrap()
        })
        .collect()
}

pub(crate) fn plans() -> Vec<super::StoredStart> {
    let plans = serde_json::json!([
        {
            "launch": {
                "prompt": "Fix the login", "model": {"model": "opus", "effort": "high"},
                "args": ["--fast"], "fork": "parent-session",
                "issue": "https://forge.example/team/repo/issues/7",
                "run": "https://forge.example/team/repo/actions/runs/3",
                "env": {"TERM": "xterm"}, "now": true, "here": true, "replace": true,
            },
            "pr": "12",
        },
        {"launch": {"model": {"model": "sonnet"}}},
        {"launch": {"model": {"effort": "low"}}},
        {"launch": {}},
    ]);
    serde_json::from_value(plans).unwrap()
}

#[tokio::test]
async fn a_queued_launch_in_a_recorded_space_leaves_ownership_to_its_links() {
    let fixture = Fixture::new().await;
    let workspace = fixture.workspace("work").await;
    let mut request = queued_in(&workspace, claude());
    request.start = everything();
    let daemon = &*fixture.daemon;
    fixture.agents.queue_add(daemon, request).await.unwrap();
    let other = fixture.workspace("other").await;
    (fixture
        .agents
        .queue_add(daemon, queued_in(&other, claude())))
    .await
    .unwrap();

    let issues = fixture.agents.queued_issues().await.unwrap();

    assert!(issues.is_empty(), "{issues:?}");
}

#[tokio::test]
async fn the_queue_names_the_item_each_launch_starts_on_by_its_entry() {
    use crate::queue::store::PlannedItem;
    let fixture = Fixture::new().await;
    let daemon = &*fixture.daemon;
    let pr: crate::forge::items::reference::ItemRef =
        "https://forge.example/team/repo/pull/9".parse().unwrap();
    let mut entries = Vec::new();
    for (name, pr) in [("numbered", None), ("linked", Some(pr.clone()))] {
        let workspace = fixture.workspace(name).await;
        let mut request = queued_in(&workspace, claude());
        request.start = everything();
        if let Some(pr) = pr {
            request.start.pr = Some(ItemInput::Url(pr));
        }
        let admission = fixture.agents.queue_add(daemon, request).await.unwrap();
        entries.push(admission.entry.unwrap().id);
    }

    let items = fixture.agents.queued_items().await.unwrap();

    let issue = PlannedItem::Url("https://forge.example/team/repo/issues/7".parse().unwrap());
    assert_eq!(
        items,
        [
            (entries[0].clone(), issue.clone()),
            (entries[0].clone(), PlannedItem::PrNumber(8)),
            (entries[1].clone(), issue),
            (entries[1].clone(), PlannedItem::Url(pr)),
        ]
    );
}
