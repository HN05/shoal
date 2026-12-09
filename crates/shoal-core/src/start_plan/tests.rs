use crate::protocol::operations::QueuedLaunch;
use shoal_protocol::space_names::SpaceSelector;

fn claude() -> QueuedLaunch {
    QueuedLaunch::new("claude".into())
}

#[test]
fn a_queued_launch_keeps_its_model_arguments_fork_issue_and_place() {
    use crate::{
        agent::ModelChoice, model::Workspace, protocol::operations::LaunchIssue,
        state::WorkspaceState,
    };
    let child = Workspace::new_record(
        "repo".into(),
        "child".into(),
        "/work/child".into(),
        crate::model::Head::Branch("child".into()),
        WorkspaceState::Ready,
    );
    let model = ModelChoice {
        model: Some("opus".into()),
        effort: Some("high".into()),
    };
    let launch = QueuedLaunch {
        model: model.clone(),
        args: vec!["Take the child part".into()],
        fork: Some("parent-session".into()),
        issue: Some(LaunchIssue {
            url: "https://forge.example/team/project/issues/7"
                .parse()
                .unwrap(),
            title: "Split the API".into(),
            labels: Vec::new(),
        }),
        env: Some([("PLACE".to_owned(), "beside".to_owned())].into()),
        ..claude()
    };
    let request = super::queued_agent_request(&child, launch, None, &Default::default());
    assert_eq!(request.space, SpaceSelector::id(&child.id));
    assert_eq!(request.env["PLACE"], "beside");
    let start = request.start;
    assert_eq!(start.launch.env, None);
    assert_eq!(start.launch.model, model);
    assert_eq!(start.launch.args, ["Take the child part"]);
    assert_eq!(start.launch.fork, Some("parent-session".into()));
    assert_eq!(
        start
            .launch
            .issue
            .map(|issue| issue.url.to_string())
            .as_deref(),
        Some("https://forge.example/team/project/issues/7")
    );

    let request = super::queued_agent_request(&child, claude(), None, &Default::default());
    assert_eq!(
        request.env,
        crate::terminal::detached_start_environment(None, &Default::default())
    );

    let pr = "https://forge.example/team/project/pulls/8";
    let request = super::queued_agent_request(
        &child,
        claude(),
        Some(pr.parse().unwrap()),
        &Default::default(),
    );
    assert_eq!(
        request.start.pr.map(|pr| pr.to_string()).as_deref(),
        Some(pr)
    );
}

#[test]
fn a_place_plan_reads_and_writes_back_unchanged() {
    let planned = r#"{"space":"19d40cc0-b385-4221-a22c-bc3daa9f5ea7","queue_entry":"entry","handoff":{"preparation":"operation"}}"#;
    let plan: super::PlacePlan = serde_json::from_str(planned).expect("the place plan parses");
    assert_eq!(plan.queue_entry, Some("entry".into()));
    let preparation = plan
        .handoff
        .as_ref()
        .and_then(|handoff| handoff.preparation.as_deref());
    assert_eq!(preparation, Some("operation"));
    assert_eq!(serde_json::to_string(&plan).unwrap(), planned);
}

#[test]
fn a_creation_at_a_commit_is_settled_and_opens_at_its_base() {
    let creation = super::Creation {
        base: Some("v1.2".into()),
        at_commit: true,
        ..Default::default()
    };
    assert!(!creation.unsettled());
    let opening = creation.opening().unwrap();
    assert_eq!(
        opening.start,
        crate::protocol::operations::WorkspaceStart::Commit
    );
    assert_eq!(opening.base.as_deref(), Some("v1.2"));
}
