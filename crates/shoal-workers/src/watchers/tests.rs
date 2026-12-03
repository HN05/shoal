use super::*;
use crate::terminal::Closes;
use crate::{
    model::{Completion, Execution, Workspace},
    paths::Paths,
    protocol::{self, Body, Method, Operation, RecoveryMethod, Request, Response, WorkspaceMethod},
    state::{ExecutionState, WorkspaceState},
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::status::Inspection;
use tokio::{io::BufReader, net::UnixListener};

#[tokio::test]
async fn kept_completion_waits_for_running_and_unresolved_executions() {
    for state in [ExecutionState::Running, ExecutionState::Unknown] {
        let execution = Execution {
            narrowing: Default::default(),
            mode: None,
            model: Default::default(),
            id: "agent".into(),
            space_id: "workspace".into(),
            state,
            wrapper: None,
            child: None,
            group_id: None,
            origin: None,
            agent: None,
            stopped: None,
        };
        assert_eq!(
            inspect_lifecycle(Some(false), vec![execution]).await,
            Lifecycle::Kept {
                head: "head".into(),
                running: true,
                stopped: false,
                turn: None,
            }
        );
    }
    assert_eq!(
        inspect_lifecycle(Some(false), vec![]).await,
        Lifecycle::Kept {
            head: "head".into(),
            running: false,
            stopped: false,
            turn: None,
        }
    );
    assert_eq!(inspect_lifecycle(None, vec![]).await, Lifecycle::Active);
    // Completion cleanup closes the place only once it removes the workspace.
    assert_eq!(
        inspect_lifecycle(Some(true), vec![]).await,
        Lifecycle::Active
    );
    assert_eq!(
        inspect_with_records(Some(false), vec![], true).await,
        Lifecycle::Kept {
            head: "head".into(),
            running: false,
            stopped: true,
            turn: None,
        }
    );
}

#[test]
fn kept_completion_closes_the_place_once_the_agent_finishes_its_turn() {
    use AgentState::*;
    let completed = |running, stopped, turn| Lifecycle::Kept {
        head: "head".into(),
        running,
        stopped,
        turn,
    };
    let reports = [None, Some(Idle), Some(Working), Some(Waiting)];
    // Without hooks, the host's report decides.
    let running = completed(true, false, None);
    assert!(running.closes(Some(Idle)));
    for reported in [None, Some(Working), Some(Waiting)] {
        assert!(!running.closes(reported));
    }
    // With them, the hooks' report wins over the host's.
    for reported in reports {
        assert!(completed(true, false, Some(Idle)).closes(reported));
        assert!(!completed(true, false, Some(Working)).closes(reported));
        assert!(!completed(true, false, Some(Waiting)).closes(reported));
    }
    for reported in reports {
        assert!(completed(false, false, None).closes(reported));
        assert!(!completed(false, true, None).closes(reported));
        assert!(!completed(true, true, Some(Idle)).closes(reported));
        assert!(Lifecycle::Removed.closes(reported));
        assert!(!Lifecycle::Active.closes(reported));
    }
}

#[tokio::test]
async fn kept_completion_reads_the_hooks_turn_state() {
    let lifecycle = inspect(Some(false), vec![], false, Some(AgentState::Idle)).await;
    assert_eq!(
        lifecycle,
        Lifecycle::Kept {
            head: "head".into(),
            running: false,
            stopped: false,
            turn: Some(AgentState::Idle),
        }
    );
}

/// A host whose place reports `state` and that records each close.
struct FakeHost {
    state: Result<PlaceState, ()>,
    closed: std::sync::Mutex<Vec<String>>,
    /// Whether its places prove their own ownership, as zmx labels do.
    labelled: bool,
    /// How often the watch recorded that its exemption ended.
    exemption_ended: std::sync::atomic::AtomicUsize,
}

impl FakeHost {
    fn new(state: Result<PlaceState, ()>) -> Self {
        Self {
            state,
            closed: std::sync::Mutex::default(),
            labelled: true,
            exemption_ended: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    fn closed(&self) -> Vec<String> {
        self.closed.lock().unwrap().clone()
    }
}

impl Host for FakeHost {
    fn name(&self) -> crate::sessions::HostName {
        crate::sessions::HostName::Terminal
    }

    fn serves(&self, _: &crate::env::Environment) -> bool {
        false
    }

    fn watches(&self) -> Option<&dyn Watches> {
        Some(self)
    }

    fn closes(&self) -> Option<&dyn Closes> {
        self.labelled.then_some(self)
    }
}

impl Watches for FakeHost {
    fn place_state<'a>(
        &'a self,
        _place: &'a Watched,
        _: &'a crate::env::Environment,
    ) -> futures_util::future::BoxFuture<'a, Result<PlaceState>> {
        let state = self
            .state
            .map_err(|()| anyhow::anyhow!("the host cannot tell"));
        Box::pin(async move { state })
    }
}

impl Closes for FakeHost {
    fn close_place<'a>(
        &'a self,
        place: &'a str,
        _: &'a crate::env::Environment,
    ) -> futures_util::future::BoxFuture<'a, Result<()>> {
        self.closed.lock().unwrap().push(place.to_owned());
        Box::pin(async { Ok(()) })
    }
}

/// Watch `host`'s place, begun under the completion at `kept_at`, with a
/// daemon reporting `lifecycles` in turn, the last one from then on, for at
/// most `looks` looks; `at_removal` closes it at removal.
async fn watch_from(
    host: &FakeHost,
    kept_at: Option<&str>,
    at_removal: Option<AtRemoval>,
    lifecycles: &[Option<Lifecycle>],
    looks: usize,
) -> usize {
    let looked = std::sync::atomic::AtomicUsize::new(0);
    let next = || {
        let look = looked.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let lifecycle = lifecycles[look.min(lifecycles.len() - 1)].clone();
        async move { Ok(lifecycle) }
    };
    let watching = || looked.load(std::sync::atomic::Ordering::SeqCst) < looks;
    let place = Watched {
        id: "place-1".into(),
        workspace: "workspace".into(),
        instance: None,
    };
    let earlier = EarlierCompletion {
        head: kept_at.map(str::to_owned),
        ended: async || {
            (host.exemption_ended).fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        },
    };
    let close = async || host.close_place(&place.id, &Default::default()).await;
    let at_removal = || async move { at_removal };
    close_when_due(
        (host, &Default::default()),
        &place,
        earlier,
        at_removal,
        next,
        close,
        watching,
    )
    .await
    .unwrap();
    looked.load(std::sync::atomic::Ordering::SeqCst)
}

/// [`watch_from`] a workspace not done when the watch began, whose place
/// the daemon closes at removal.
async fn watch_fake(host: &FakeHost, lifecycles: &[Option<Lifecycle>], looks: usize) -> usize {
    watch_from(host, None, Some(AtRemoval::Daemon), lifecycles, looks).await
}

/// A kept completion at `head` while the agent runs with `turn`.
fn kept(head: &str, turn: Option<AgentState>) -> Option<Lifecycle> {
    Some(Lifecycle::Kept {
        head: head.into(),
        running: true,
        stopped: false,
        turn,
    })
}

#[tokio::test(start_paused = true)]
async fn the_watcher_closes_a_place_once_its_workspace_is_done() {
    let active = Some(Lifecycle::Active);
    let host = FakeHost::new(Ok(PlaceState::Open(None)));
    let idle = kept("head", Some(AgentState::Idle));
    assert_eq!(watch_fake(&host, &[active.clone(), idle], 5).await, 2);
    assert_eq!(host.closed(), ["place-1"]);
    let host = FakeHost::new(Ok(PlaceState::Open(Some(AgentState::Idle))));
    watch_fake(&host, &[active, kept("head", None)], 5).await;
    assert_eq!(host.closed(), ["place-1"]);
}

#[tokio::test(start_paused = true)]
async fn the_watcher_keeps_a_place_without_proof() {
    let active = Some(Lifecycle::Active);
    for (state, lifecycles) in [
        (Ok(PlaceState::Open(None)), vec![active.clone()]),
        (
            Ok(PlaceState::Open(Some(AgentState::Idle))),
            vec![active.clone(), kept("head", Some(AgentState::Working))],
        ),
        // A failed daemon or host query proves nothing.
        (Ok(PlaceState::Open(None)), vec![active, None]),
        (Err(()), vec![kept("head", Some(AgentState::Idle))]),
    ] {
        let host = FakeHost::new(state);
        assert_eq!(watch_fake(&host, &lifecycles, 3).await, 3);
        assert!(host.closed().is_empty());
    }
}

#[tokio::test(start_paused = true)]
async fn a_completion_before_the_watch_closes_nothing_until_it_changes() {
    let idle = || kept("head", Some(AgentState::Idle));
    // An agent started in a workspace already done is new work.
    let host = FakeHost::new(Ok(PlaceState::Open(None)));
    assert_eq!(
        watch_from(&host, Some("head"), Some(AtRemoval::Daemon), &[idle()], 3).await,
        3
    );
    assert!(host.closed().is_empty());
    assert_eq!(host.exemption_ended.into_inner(), 0);
    // One made after the watch began closes, even before the first look.
    let host = FakeHost::new(Ok(PlaceState::Open(None)));
    assert_eq!(watch_fake(&host, &[idle()], 3).await, 1);
    assert_eq!(host.closed(), ["place-1"]);
    // A withdrawn completion and one at another HEAD count.
    for later in [
        vec![Some(Lifecycle::Active), idle()],
        vec![kept("next", Some(AgentState::Idle))],
    ] {
        let host = FakeHost::new(Ok(PlaceState::Open(None)));
        let lifecycles: Vec<_> = [idle()].into_iter().chain(later).collect();
        watch_from(&host, Some("head"), Some(AtRemoval::Daemon), &lifecycles, 5).await;
        assert_eq!(host.closed(), ["place-1"]);
        // Recorded once, so a watcher restarted after it takes no exemption.
        assert_eq!(host.exemption_ended.into_inner(), 1);
    }
}

#[tokio::test(start_paused = true)]
async fn the_watcher_ends_once_the_host_reports_its_place_gone() {
    let host = FakeHost::new(Ok(PlaceState::Gone));
    assert_eq!(watch_fake(&host, &[kept("head", None)], 5).await, 1);
    assert!(host.closed().is_empty());
}

#[tokio::test(start_paused = true)]
async fn the_watcher_closes_at_removal_only_what_the_daemon_does_not() {
    let lifecycles = [Some(Lifecycle::Active), Some(Lifecycle::Removed)];
    let host = FakeHost::new(Ok(PlaceState::Open(Some(AgentState::Idle))));
    assert_eq!(watch_fake(&host, &lifecycles, 5).await, 2);
    assert!(host.closed().is_empty());
    // Such as a tab opened before Shoal recorded its places.
    let host = FakeHost::new(Ok(PlaceState::Open(None)));
    let looks = watch_from(&host, None, Some(AtRemoval::Watcher), &lifecycles, 5).await;
    assert_eq!(looks, 2);
    assert_eq!(host.closed(), ["place-1"]);
    // A daemon that never said leaves the place alone rather than close
    // what it may have closed already.
    let host = FakeHost::new(Ok(PlaceState::Open(None)));
    assert_eq!(watch_from(&host, None, None, &lifecycles, 5).await, 2);
    assert!(host.closed().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_daemon_absent_for_the_limit_ends_the_watch() {
    let owned = Cell::new(true);
    let mut daemon = DaemonPresence::new(|| owned.get());
    tokio::time::advance(DAEMON_ABSENCE_LIMIT * 2).await;
    assert!(daemon.seen_recently());
    owned.set(false);
    tokio::time::advance(DAEMON_ABSENCE_LIMIT - Duration::from_secs(1)).await;
    assert!(daemon.seen_recently());
    // A restarted daemon starts the limit over.
    owned.set(true);
    assert!(daemon.seen_recently());
    owned.set(false);
    tokio::time::advance(DAEMON_ABSENCE_LIMIT - Duration::from_secs(1)).await;
    assert!(daemon.seen_recently());
    tokio::time::advance(Duration::from_secs(1)).await;
    assert!(!daemon.seen_recently());
}

/// `completion` is the recorded cleanup choice.
async fn inspect_lifecycle(completion: Option<bool>, executions: Vec<Execution>) -> Lifecycle {
    inspect(completion, executions, false, None).await
}

async fn inspect_with_records(
    completion: Option<bool>,
    executions: Vec<Execution>,
    stopped: bool,
) -> Lifecycle {
    inspect(completion, executions, stopped, None).await
}

/// `turn` is the state the agent's hooks reported.
async fn inspect(
    completion: Option<bool>,
    executions: Vec<Execution>,
    stopped: bool,
    turn: Option<AgentState>,
) -> Lifecycle {
    let temp = tempfile::tempdir().unwrap();
    let paths = Paths::for_test(temp.path());
    paths.prepare().unwrap();
    let mut saved = shoal_protocol::saved::Saved::default();
    if stopped {
        saved.commands.push(shoal_protocol::saved::SavedCommand {
            id: "command".into(),
            path: "command.json".into(),
            argv: vec!["true".into()],
        });
    }
    let listener = UnixListener::bind(&paths.socket).unwrap();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut stream = BufReader::new(stream);
        let request: Request = protocol::read_buffered(&mut stream).await.unwrap();
        assert!(
            matches!(request.method, Method::Operation(Operation::Workspace(WorkspaceMethod::InspectWorkspace { workspace })) if workspace == "workspace")
        );
        let mut workspace = Workspace::new_record(
            "repo".into(),
            "workspace".into(),
            "/workspace".into(),
            crate::model::Head::Branch("topic".into()),
            WorkspaceState::Ready,
        );
        let state = shoal_protocol::test_support::states::running(turn);
        workspace.space_state = shoal_protocol::space_state::SpaceState::of(&state);
        let inspection = Inspection {
            workspace,
            completion: completion.map(|cleanup| Completion {
                head: "head".into(),
                cleanup,
                integrated: false,
                results: vec![],
                summary: None,
                error: None,
            }),
            executions,
            places: vec![],
            issues: Vec::new(),
            pr_cleanup: None,
            ports: vec![],
            resources: vec![],
            simulators: vec![],
            machine: None,
        };
        protocol::write(
            stream.get_mut(),
            &Response::new(request.id, Body::Inspection(inspection)),
        )
        .await
        .unwrap();
        // A kept workspace's lifecycle also reads what it saved.
        let (stream, _) = listener.accept().await.unwrap();
        let mut stream = BufReader::new(stream);
        let request: Request = protocol::read_buffered(&mut stream).await.unwrap();
        assert!(
            matches!(request.method, Method::Operation(Operation::Recovery(RecoveryMethod::Saved { space })) if space == "workspace")
        );
        let piece = protocol::SavedPiece(serde_json::to_string(&saved).unwrap());
        for body in [Body::SavedPieces(vec![piece]), Body::Ok] {
            let response = Response::new(request.id, body);
            protocol::write(stream.get_mut(), &response).await.unwrap();
        }
    });
    let lifecycle =
        workspace_lifecycle(&CommandPaths::new(paths, None), &SpaceId::from("workspace"))
            .await
            .unwrap();
    // Only a kept workspace's lifecycle reads what it saved.
    server.abort();
    lifecycle
}

#[test]
fn a_closing_place_is_recorded_until_its_watcher_ends() {
    let root = tempfile::tempdir().unwrap();
    let paths = crate::paths::Paths::for_test(root.path());
    let path = Marker::path(&paths, "herdr", &SpaceId::from("workspace"), "tab-1").unwrap();
    let closing = Marker::record(&paths, "herdr", &SpaceId::from("workspace"), "tab-1");
    assert!(path.exists());
    drop(closing);
    assert!(!path.exists());
    assert_eq!(
        Marker::path(&paths, "herdr", &SpaceId::from("workspace"), "a/b"),
        None
    );
    assert_eq!(
        Marker::path(&paths, "herdr", &SpaceId::from("workspace"), ""),
        None
    );
}

#[tokio::test]
async fn the_host_closes_what_the_daemon_leaves_to_it() {
    let place = Watched {
        id: "place-1".into(),
        workspace: "workspace".into(),
        instance: None,
    };
    let labelled = FakeHost::new(Ok(PlaceState::Open(None)));
    let unlabelled = FakeHost {
        labelled: false,
        ..FakeHost::new(Ok(PlaceState::Open(None)))
    };
    let watcher = Some(AtRemoval::Watcher);
    for closed in [
        PlaceClose::HostCloses,
        PlaceClose::NotRecorded,
        PlaceClose::Closed,
        PlaceClose::OwnedElsewhere,
    ] {
        close_left_to_host((&labelled, &Default::default()), &place, closed, watcher)
            .await
            .unwrap();
        // A Rex block whose creation record failed may hold another agent now.
        close_left_to_host((&unlabelled, &Default::default()), &place, closed, watcher)
            .await
            .unwrap();
    }
    assert_eq!(labelled.closed(), ["place-1", "place-1"]);
    assert!(unlabelled.closed().is_empty());
}

#[tokio::test]
async fn a_forgotten_record_of_a_place_the_daemon_closes_closes_nothing_more() {
    let place = Watched {
        id: "place-1".into(),
        workspace: "workspace".into(),
        instance: None,
    };
    // A kept completion's close reached the daemon only after removal had
    // closed and forgotten the place, or before the daemon said who closes it.
    for at_removal in [Some(AtRemoval::Daemon), None] {
        let host = FakeHost::new(Ok(PlaceState::Open(None)));
        close_left_to_host(
            (&host, &Default::default()),
            &place,
            PlaceClose::NotRecorded,
            at_removal,
        )
        .await
        .unwrap();
        assert!(host.closed().is_empty());
    }
}
