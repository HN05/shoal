use shoal_leases::containers::records::{self, Recorded};
use shoal_protocol::acquirers::Acquirer;
use shoal_protocol::containers::{ContainerProject, ContainerRuntime, ContainerState};
use shoal_protocol::sections::Content;
use shoal_selectors::Section;

use super::*;
use crate::daemon::scope::sender;
use crate::daemon::test_support::{
    lease_simulator, manager,
    readers::{NARROW, READING, workspace_beside_readers},
};

/// The paths of the simulators the process holding `token` reads of this
/// machine, by space.
async fn read_as(manager: &Manager, token: &str) -> Vec<String> {
    let caller = sender(manager, Some(&token.into()), None).await.unwrap();
    let reads = LeaseReads::new(manager, &caller);
    let leases = reads.machine(Some(LeaseKind::Sims), Services::Listed).await;
    (leases.unwrap().spaces.iter())
        .flat_map(|held| {
            let paths = held.leases.each().map(|lease| lease.path());
            paths.map(|path| format!("{}/{path}", held.space))
        })
        .collect()
}

#[tokio::test]
async fn a_machine_lists_the_leases_of_the_spaces_its_caller_reads() {
    let (root, manager) = manager().await;
    let workspace = workspace_beside_readers(&manager, root.path()).await;
    for name in ["default", "tests"] {
        lease_simulator(&manager, &workspace.id, (name, None), Acquirer::User).await;
    }
    let shown = manager.shown_spaces(Caller::root(), Question::Read).await;
    let shown = shown.unwrap();
    let held = shown.iter().find(|space| space.id == workspace.id).unwrap();
    let selector = Selector::Space(held.number);
    let mut read = read_as(&manager, READING).await;
    read.sort();
    let path = |name: &str| format!("{selector}/sims/{name}");
    assert_eq!(read, [path("default"), path("tests")]);
    assert_eq!(read_as(&manager, NARROW).await, Vec::<String>::new());
}

#[tokio::test]
async fn a_space_holds_only_its_own_leases() {
    let (root, manager) = manager().await;
    let workspace = workspace_beside_readers(&manager, root.path()).await;
    lease_simulator(&manager, &workspace.id, ("tests", None), Acquirer::User).await;
    let caller = Caller::root();
    let shown = manager.shown_spaces(caller, Question::Read).await.unwrap();
    for space in &shown {
        let reads = LeaseReads::new(&manager, caller);
        let leases = reads.space(space, None, Services::Skipped).await.unwrap();
        let expected = usize::from(space.id == workspace.id);
        assert_eq!(leases.held(), expected, "{}", space.name);
    }
}

#[tokio::test]
async fn a_watch_reads_containers_without_asking_for_their_services() {
    let (root, manager) = manager().await;
    let workspace = workspace_beside_readers(&manager, root.path()).await;
    let recorded = Recorded {
        project: ContainerProject {
            workspace_id: workspace.id.clone(),
            project: "shoal-top".into(),
            runtime: ContainerRuntime::Docker,
            compose: "compose.yaml".into(),
            state: ContainerState::Starting,
            acquirer: Acquirer::User,
            reason: None,
            error: None,
        },
        for_agent: false,
    };
    (manager.store)
        .write(move |tx| records::record_starting(tx, &recorded))
        .await
        .unwrap();
    let caller = Caller::root();
    let space = manager.spaces.space_by_id(&workspace.id).await.unwrap();
    let selector = Selector::Space(space.number);
    for section in [Section::Leases, Section::Containers] {
        let read = super::super::section(&manager, caller, selector, section, None).await;
        let Content::Leases(leases) = read.unwrap() else {
            panic!("another section");
        };
        assert!(leases.containers.unwrap().services.is_none(), "{section}");
    }
    let reads = LeaseReads::new(&manager, caller);
    let machine = reads.machine(Some(LeaseKind::Containers), Services::Skipped);
    let [held] = <[SpaceLeases; 1]>::try_from(machine.await.unwrap().spaces).unwrap();
    assert!(held.leases.containers.unwrap().services.is_none());
}
