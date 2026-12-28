//! Drive the preparation worker against a daemon with a queued warming.
use super::{Caller, Reporter, prepare};
use crate::client::{operations, preparation, queue, spaces, workspaces};
use shoal_core::test_support::{commit, install_test_script, repository, stalls::guard};
use shoal_daemon::test_daemon::{
    STARTED_QUEUED, TestDaemon, configure, fake, preparation_under_way,
};
use shoal_ids::{queue_entry_ids::QueueEntryId, space_ids::SpaceId};
use shoal_protocol::{
    protocol::{
        SpaceChange,
        operations::{LaunchRequest, OperationRef, StartedWorkspace, WorkspaceStart},
        timing,
    },
    space_names::SpaceSelector,
    state::{QueueState, WorkspaceState},
};

enum Completion {
    Start,
    Warmed,
    Retry,
    Cancel,
}

#[tokio::test]
async fn queue_start_releases_a_seed_wait_past_the_request_timeout() {
    seed_wait(Completion::Start).await;
}

#[tokio::test]
async fn a_warming_finishing_past_the_request_timeout_releases_the_preparation() {
    seed_wait(Completion::Warmed).await;
}

#[tokio::test]
async fn cancelling_creation_ends_the_seed_wait_before_setup() {
    seed_wait(Completion::Cancel).await;
}

#[tokio::test]
async fn a_retry_waits_for_the_seed_after_a_cancelled_creation_failed() {
    seed_wait(Completion::Retry).await;
}

async fn retry_after_failure(caller: Caller<'_>, operation: String) -> String {
    use shoal_protocol::protocol::operations::{
        Failure,
        preparation::{PreparationEvent, PreparationStep},
    };

    let worker = fake::take(&operation);
    let step = async |event| {
        operations::step_preparation(caller.paths, worker.order.id.clone(), event)
            .await
            .unwrap()
            .step()
    };
    assert_eq!(
        step(PreparationEvent::Begun).await,
        Some(PreparationStep::Create)
    );
    operations::cancel(caller.paths, OperationRef::here(operation))
        .await
        .unwrap();
    let failure = PreparationEvent::Failed {
        step: PreparationStep::Create,
        failure: Failure::WorktreeFailed {
            message: "Git failed before seeding".into(),
        },
    };
    assert_eq!(step(failure).await, None);
    let spec = worker.order.spec.clone();
    worker.exit(0);
    operations::start(caller.paths, spec, None).await.unwrap()
}

async fn start(daemon: &TestDaemon, caller: Caller<'_>) -> (StartedWorkspace, SpaceId) {
    let manager = &daemon.manager;
    configure(
        manager,
        "[machine]\nmax_heavy_agents = 10\n\
         [machine.overload.memory]\nenabled = false\n\
         [machine.overload.disk]\nenabled = false\n\
         [agents.profiles.probe]\ncommand = ['sh']\n",
    )
    .await;
    let checkout = repository(&manager.paths.home, "seeded");
    install_test_script(checkout.join("seed.sh"), "#!/bin/sh\nmkdir -p out\n");
    install_test_script(checkout.join("setup.sh"), "#!/bin/sh\necho setup >> ran\n");
    std::fs::write(
        checkout.join(".shoal.toml"),
        "setup.command = 'setup.sh'\nsetup.caches = ['out']\n[caches.out]\naccess = 'copy'\nwarm = ['./seed.sh']\npaths = ['out']\n",
    ).unwrap();
    for file in ["seed.sh", "setup.sh", ".shoal.toml"] {
        commit(&checkout, file);
    }
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let other = manager
        .create_workspace(&repo.id, "other".into(), Some("HEAD".into()), None, None)
        .await
        .unwrap();
    let mut new =
        preparation::NewWorkspace::new(repo.id.into(), WorkspaceStart::Name("child".into()));
    new.agent = Some(Box::new(LaunchRequest::new(Some("probe".parse().unwrap()))));
    let started = preparation::start(caller.paths, new, None).await.unwrap();
    (started, other.id)
}

async fn check_blocker(
    other: &SpaceId,
    caller: Caller<'_>,
    space: &SpaceSelector,
    id: &QueueEntryId,
) {
    let change = async |change| {
        spaces::set_space(space.clone(), change)
            .send(caller.paths)
            .await
            .unwrap();
    };
    change(SpaceChange {
        add_blocker: vec![other.to_string()],
        ..Default::default()
    })
    .await;
    let refused = queue::start(caller.paths, id.to_string(), None)
        .await
        .unwrap_err();
    assert!(refused.to_string().contains("cannot skip"), "{refused:#}");
    change(SpaceChange {
        remove_blocker: vec![other.to_string()],
        ..Default::default()
    })
    .await;
}

fn starts(entry: &QueueEntryId) -> usize {
    STARTED_QUEUED
        .lock()
        .unwrap()
        .iter()
        .filter(|(id, _)| id == entry)
        .count()
}

async fn seed_wait(completion: Completion) {
    let daemon = TestDaemon::start().await;
    let manager = &*daemon.manager;
    let caller = Caller::of(&manager.paths);
    let (started, other) = start(&daemon, caller).await;
    let workspace = started.workspace;
    let space = SpaceSelector::id(&workspace.id);
    let entry = started.entry.unwrap().id;
    let operation = started.operation.unwrap();
    let operation = match completion {
        Completion::Retry => retry_after_failure(caller, operation).await,
        _ => operation,
    };
    let worker = fake::take(&operation);
    let reporter = Reporter {
        paths: caller.paths,
        id: &worker.order.id,
        cancelled: tokio::sync::watch::channel(false).1,
    };
    let warming = manager.repositories.refresh_seeds(manager);
    tokio::pin!(warming);
    let queued = async {
        while manager.agents.agent_queue().waiting_oneshots().is_empty() {
            tokio::task::yield_now().await;
        }
    };
    tokio::select! {
        () = &mut warming => panic!("the warming did not wait for admission"),
        () = guard("the queued warming", queued) => {}
    }
    let mut preparing = Box::pin(prepare(caller, space.clone(), None, &reporter));
    let waiting = async {
        while manager
            .repositories
            .prepares_for_seed_build(&workspace.id)
            .is_empty()
        {
            tokio::task::yield_now().await;
        }
    };
    tokio::select! {
        result = &mut preparing => panic!("worker ended before its seed wait: {result:?}"),
        () = guard("the live seed wait", waiting) => {}
    }

    // Poll the worker beyond the ordinary deadline while the warming still waits.
    tokio::time::pause();
    tokio::time::advance(timing::REQUEST_TIMEOUT * 2).await;
    tokio::time::resume();
    let listed = tokio::select! {
        biased;
        result = &mut preparing => panic!("worker ended during creation: {result:?}"),
        entries = queue::entries(caller.paths) => entries.unwrap()
    };
    let launch = listed.iter().find(|queued| queued.id == entry).unwrap();
    assert_eq!(launch.blockers, ["its setup, which waits for a seed build"]);
    assert_eq!(launch.setup_hold, None);
    assert!(preparation_under_way(&manager.store.state(), &workspace.id).unwrap());
    let inspect = async || {
        workspaces::inspect(space.clone())
            .send(caller.paths)
            .await
            .unwrap()
            .workspace
    };
    assert!(inspect().await.checkout.is_pending());
    assert_eq!(starts(&entry), 0);
    let start_now = async || {
        queue::start(caller.paths, entry.to_string(), None)
            .await
            .unwrap()
    };
    match completion {
        Completion::Start => {
            check_blocker(&other, caller, &space, &entry).await;
            assert!(!manager.agents.asked_at_once(&workspace.id));
            assert_eq!(start_now().await.state, QueueState::Queued);
        }
        Completion::Warmed | Completion::Retry => {
            manager.agents.dispatch_queue(manager).await.unwrap();
            guard("the warming", warming).await;
            assert!(!manager.agents.asked_at_once(&workspace.id));
        }
        Completion::Cancel => operations::cancel(caller.paths, OperationRef::here(operation))
            .await
            .unwrap(),
    }
    guard("the preparation worker", preparing).await.unwrap();
    worker.exit(0);
    assert!(!preparation_under_way(&manager.store.state(), &workspace.id).unwrap());
    let created = inspect().await;
    assert!(!created.checkout.is_pending());
    let ran = created.path.join("ran");
    if matches!(completion, Completion::Cancel) {
        assert!(!ran.exists());
        assert_eq!(starts(&entry), 0);
        let refused = queue::start(caller.paths, entry.to_string(), None)
            .await
            .unwrap_err();
        assert!(refused.to_string().contains("retry it with"), "{refused:#}");
        return;
    }
    assert_eq!(created.state, WorkspaceState::Ready);
    assert_eq!(std::fs::read_to_string(ran).unwrap(), "setup\n");
    if matches!(completion, Completion::Start) {
        assert_eq!(starts(&entry), 1);
    }
    manager.agents.dispatch_queue(manager).await.unwrap();
    assert_eq!(starts(&entry), 1);
    assert_eq!(start_now().await.state, QueueState::Starting);
    assert_eq!(starts(&entry), 1);
}
