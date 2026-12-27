use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use shoal_hub::test_support::{Linked, join_stand_in};
use shoal_protocol::{
    hub::{
        link::{Call, Reply},
        routing::Answered,
    },
    item_numbers::ItemNumber,
    protocol::{ErrorCode, Request, SpaceMethod},
};

use super::*;
use crate::daemon::test_daemon::TestDaemon;

#[test]
fn a_space_s_process_acts_in_its_own_space_and_the_user_in_the_one_it_names() {
    let named = SpaceSelector::Number(4.into());
    let token = ScopeToken::generate();
    let acting = Target::Acting(&named);
    assert_eq!(target_space(acting, Some(&token)), None);
    assert_eq!(target_space(acting, None), Some(named));
}

#[test]
fn an_item_is_in_the_space_its_number_begins_with() {
    let number = ItemNumber {
        space: 5.into(),
        item: 2,
    };
    let space = target_space(Target::Item(&number), Some(&ScopeToken::generate()));
    assert_eq!(space, Some(SpaceSelector::Number(5.into())));
}

#[tokio::test]
async fn a_token_this_daemon_does_not_know_vouches_for_no_one() {
    let daemon = TestDaemon::start().await;
    let manager = &daemon.manager;
    let workspace = daemon.workspace("here").await;
    let token = daemon.scope_token(&workspace).await;
    let known = sent_by(manager, Some(&token), None).await.unwrap();
    assert_eq!(known.map(|caller| caller.space_id), Some(workspace.id));
    let unknown = ScopeToken::generate();
    assert!(
        sent_by(manager, Some(&unknown), None)
            .await
            .unwrap()
            .is_none()
    );
    // The user's request carries no token and goes as the user's.
    let user = sent_by(manager, None, None).await.unwrap();
    assert!(user.is_some_and(|caller| caller.space_id.is_root()));
    // A device's request goes as the device the gateway vouched for.
    let phone = VouchedDevice {
        id: "phone".to_owned().into(),
        grant: shoal_protocol::devices::DeviceGrant::User,
    };
    let device = sent_by(manager, None, Some(&phone)).await.unwrap();
    assert_eq!(device.and_then(|caller| caller.device), Some(phone));
}

/// How many calls of each kind a stand-in for the hub answered.
#[derive(Default)]
struct Asked {
    directory: AtomicUsize,
    route: AtomicUsize,
}

/// Join the daemon as the machine `laptop` to a stand-in for the hub, which
/// routes each request for a space with `routed` and counts the calls.
async fn join_routing(daemon: &TestDaemon, routed: Reply) -> (Linked, Arc<Asked>) {
    let asked = Arc::new(Asked::default());
    let counted = asked.clone();
    let answer = move |call| match call {
        Call::Directory => {
            counted.directory.fetch_add(1, Ordering::SeqCst);
            Reply::Directory(Default::default())
        }
        Call::Route { .. } => {
            counted.route.fetch_add(1, Ordering::SeqCst);
            routed.clone()
        }
        _ => Reply::Left,
    };
    let link = join_stand_in(&daemon.manager.hub, "laptop", answer).await;
    (link, asked)
}

/// The answer the daemon gives the status of space 90.
async fn status_of_away(daemon: &TestDaemon) -> Body {
    let mut stream = daemon.raw().await;
    let status = SpaceMethod::SpaceStatus {
        space: SpaceSelector::Number(90.into()),
    };
    let request = Request::new(Operation::Space(status));
    protocol::write(&mut stream, &request).await.unwrap();
    let response: Response = protocol::read(&mut stream).await.unwrap();
    response.body
}

#[tokio::test]
async fn a_request_for_another_machine_s_space_goes_to_the_hub_in_one_call() {
    let daemon = TestDaemon::start().await;
    let frames = vec![serde_json::to_value(Response::new(1, Body::Ok)).unwrap()];
    let (_link, asked) = join_routing(&daemon, Reply::Answered(Answered { frames })).await;
    let body = status_of_away(&daemon).await;
    assert!(matches!(body, Body::Ok), "{body:?}");
    assert_eq!(asked.route.load(Ordering::SeqCst), 1);
    assert_eq!(asked.directory.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_space_no_machine_has_is_refused_here_after_one_call() {
    let daemon = TestDaemon::start().await;
    let (_link, asked) = join_routing(&daemon, Reply::NoSpace).await;
    let body = status_of_away(&daemon).await;
    let Body::Error { code, message } = body else {
        panic!("a space no machine has is answered: {body:?}");
    };
    assert_eq!(
        (code, message.as_str()),
        (ErrorCode::NotFound, "no space s90")
    );
    assert_eq!(asked.route.load(Ordering::SeqCst), 1);
}

/// Join the daemon as the machine `laptop` to a stand-in for the hub whose
/// pool holds a CI job in space 12, run for no space of this machine, and
/// which answers each routed request with `Ok`, counting them.
async fn join_with_pooled_job(daemon: &TestDaemon) -> (Linked, Arc<Asked>) {
    let mut task = shoal_protocol::test_support::pooled_task("job", 12, "laptop", (None, 10));
    let job = serde_json::json!({
        "job": {"handle": "h1", "id": 1, "run": 1, "name": "rust", "labels": ["shoal"]},
        "run": {"url": "https://forge.example/team/repo/actions/runs/1", "commit": "abc", "trigger": "other"},
    });
    task.work = shoal_protocol::hub::pool::PooledWork::CiJob {
        job: Box::new(serde_json::from_value(job).unwrap()),
    };
    let entry = shoal_protocol::hub::pool::PoolEntry {
        task,
        pooled_at: shoal_protocol::time::UnixTime::from_seconds(10),
        grant: None,
        stopped: false,
    };
    let asked = Arc::new(Asked::default());
    let counted = asked.clone();
    let frames = vec![serde_json::to_value(Response::new(1, Body::Ok)).unwrap()];
    let answer = move |call| match call {
        Call::Directory => Reply::Directory(Default::default()),
        Call::PoolEntries => Reply::Pool(vec![entry.clone()]),
        Call::Route { .. } => {
            counted.route.fetch_add(1, Ordering::SeqCst);
            Reply::Answered(Answered {
                frames: frames.clone(),
            })
        }
        _ => Reply::Left,
    };
    let link = join_stand_in(&daemon.manager.hub, "laptop", answer).await;
    (link, asked)
}

/// The answer the daemon gives a start now of pooled space 12 under `scope`.
async fn start_pooled_job(daemon: &TestDaemon, scope: Option<ScopeToken>) -> Body {
    let mut stream = daemon.raw().await;
    let grant = protocol::QueueMethod::GrantPooled {
        space: SpaceSelector::Number(12.into()),
        machine: None,
    };
    let request = Request {
        scope,
        ..Request::new(Operation::Queue(grant))
    };
    protocol::write(&mut stream, &request).await.unwrap();
    let response: Response = protocol::read(&mut stream).await.unwrap();
    response.body
}

#[tokio::test]
async fn a_pooled_job_s_start_now_is_refused_here_to_a_scope_that_reaches_none_of_its_run() {
    let daemon = TestDaemon::start().await;
    let (_link, asked) = join_with_pooled_job(&daemon).await;
    let workspace = daemon.workspace("here").await;
    let token = daemon.scope_token(&workspace).await;
    let body = start_pooled_job(&daemon, Some(token)).await;
    let Body::Error { message, .. } = body else {
        panic!("a job outside the scope is refused: {body:?}");
    };
    assert!(message.contains("outside this space's scope"), "{message}");
    assert_eq!(
        asked.route.load(Ordering::SeqCst),
        0,
        "the hub never hears it"
    );
    // The user reaches every job, so the hub answers the user's start.
    let body = start_pooled_job(&daemon, None).await;
    assert!(matches!(body, Body::Ok), "{body:?}");
    assert_eq!(asked.route.load(Ordering::SeqCst), 1);
}

async fn pooled_edit(forge: &str) -> protocol::SpaceChange {
    use crate::daemon::test_support::global_config;
    use shoal_ids::space_ids::SpaceId;
    use shoal_protocol::priority::Priority;

    let daemon = TestDaemon::start().await;
    daemon.manager.publish_config(global_config(&format!(
        "[machine.forges.\"code.example\"]\ntype = \"{forge}\"\n"
    )));
    let id = SpaceId::generate();
    let target = SpaceSelector::id(&id);
    let (sent, mut edits) = tokio::sync::mpsc::unbounded_channel();
    let answer = move |call| match call {
        Call::Directory => Reply::Directory(Default::default()),
        Call::Route {
            space: SpaceSelector::Number(_),
            ..
        } => Reply::BlockerRepository {
            space: id.clone(),
            origin: "https://code.example/team/app.git".into(),
        },
        Call::Route { space, request } => {
            sent.send((space, request)).unwrap();
            let frames = vec![serde_json::to_value(Response::new(1, Body::Ok)).unwrap()];
            Reply::Answered(Answered { frames })
        }
        _ => Reply::Left,
    };
    let _link = join_stand_in(&daemon.manager.hub, "laptop", answer).await;
    let mut stream = daemon.raw().await;
    let edit = SpaceMethod::SetSpace {
        space: SpaceSelector::Number(119.into()),
        change: protocol::SpaceChange {
            labels: Default::default(),
            add_blocker: vec!["pr3".into(), "ci42".into(), "s5".into()],
            remove_blocker: vec!["i3".into()],
            reason: Some("Waiting for the API".into()),
            priority: Some(Priority::URGENT),
            name: Some("New name".into()),
            agent_settings: Default::default(),
        },
    };
    protocol::write(&mut stream, &Request::new(Operation::Space(edit)))
        .await
        .unwrap();
    let response: Response = protocol::read(&mut stream).await.unwrap();
    assert!(matches!(response.body, Body::Ok), "{response:?}");
    let (route, request) = edits.try_recv().unwrap();
    assert_eq!(route, target);
    assert_eq!(request.space.as_ref(), target.given_id());
    let Operation::Space(SpaceMethod::SetSpace { space, change }) =
        serde_json::from_value(request.method).unwrap()
    else {
        panic!("expected a space edit")
    };
    assert_eq!(space, target);
    assert_eq!(change.priority, Some(Priority::URGENT));
    assert_eq!(change.name.as_ref().unwrap().as_str(), "New name");
    assert_eq!(change.reason.as_deref(), Some("Waiting for the API"));
    change
}

#[tokio::test]
async fn a_pooled_edit_uses_the_configured_gitlab_routes() {
    let edit = pooled_edit("gitlab").await;
    assert_eq!(
        edit.remove_blocker,
        ["https://code.example/team/app/-/issues/3"]
    );
    assert_eq!(
        edit.add_blocker,
        [
            "https://code.example/team/app/-/merge_requests/3",
            "https://code.example/team/app/-/pipelines/42",
            "s5"
        ]
    );
}

#[tokio::test]
async fn a_pooled_edit_uses_the_configured_github_enterprise_routes() {
    let edit = pooled_edit("github").await;
    assert_eq!(
        edit.remove_blocker,
        ["https://code.example/team/app/issues/3"]
    );
    assert_eq!(
        edit.add_blocker,
        [
            "https://code.example/team/app/pull/3",
            "https://code.example/team/app/actions/runs/42",
            "s5"
        ]
    );
}

#[tokio::test]
async fn a_machine_listing_cannot_forward_an_action_or_escape_to_another_space() {
    use shoal_protocol::{hub::Location, protocol::PortMethod};

    let daemon = TestDaemon::start().await;
    let (_link, asked) = join_routing(&daemon, Reply::NoSpace).await;
    let space = SpaceSelector::Number(90.into());
    for (method, expected) in [
        (
            PortMethod::PortRelease {
                workspace: space.clone(),
                name: "web".into(),
            },
            "cannot name the machine",
        ),
        (PortMethod::PortOverview { workspace: space }, "90"),
    ] {
        let request = Request {
            listing_on: Some(Location::Here),
            ..Request::new(method)
        };
        let mut stream = daemon.raw().await;
        protocol::write(&mut stream, &request).await.unwrap();
        let response: Response = protocol::read(&mut stream).await.unwrap();
        let error = response.body.into_result().unwrap_err().to_string();
        assert!(error.contains(expected), "{error}");
    }
    assert_eq!(asked.route.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_worktree_setup_lookup_goes_to_the_machine_its_request_names() {
    use shoal_protocol::{hub::Location, model::WorktreeSelector};

    let daemon = TestDaemon::start().await;
    let forwarded = Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = forwarded.clone();
    let frames = vec![serde_json::to_value(Response::new(1, Body::Ok)).unwrap()];
    let answer = move |call| match call {
        Call::Forward {
            machine, request, ..
        } => {
            seen.lock().unwrap().push((machine, request.method));
            Reply::Answered(Answered {
                frames: frames.clone(),
            })
        }
        _ => Reply::Left,
    };
    let _link = join_stand_in(&daemon.manager.hub, "laptop", answer).await;
    let desktop = shoal_ids::member_ids::MemberId::from("desktop".to_owned());
    let setup = SpaceMethod::WorktreeSetup {
        worktree: WorktreeSelector::Number(12.into()),
    };
    let request = Request {
        listing_on: Some(Location::Other(desktop.clone())),
        ..Request::new(setup)
    };
    let mut stream = daemon.raw().await;
    protocol::write(&mut stream, &request).await.unwrap();
    let response: Response = protocol::read(&mut stream).await.unwrap();
    assert!(matches!(response.body, Body::Ok), "{:?}", response.body);
    let forwarded = forwarded.lock().unwrap();
    let [(machine, method)] = forwarded.as_slice() else {
        panic!("the lookup is forwarded once: {forwarded:?}");
    };
    assert_eq!(machine, &desktop);
    assert_eq!(
        method,
        &serde_json::json!({"worktree_setup": {"worktree": {"number": 12}}})
    );
}
