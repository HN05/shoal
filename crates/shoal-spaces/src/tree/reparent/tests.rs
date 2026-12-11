use crate::daemon::{BelowElsewhere, Hub, Machines, Relay};
use crate::scope::Caller;
use crate::stand_in::{Fixture, hub::Alone, machines, relay};
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_core::launches::SpaceRepository;
use shoal_core::test_support::repository;
use shoal_daemon_base::callers::reach::Question;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_ids::space_ids::SpaceNumber;
use shoal_protocol::hub::Machine;
use shoal_protocol::hub::Member;
use shoal_protocol::hub::directory::{HubView, Listed};
use shoal_protocol::hub::packages::KeptPackage;
use shoal_protocol::hub::placement::Placing;
use shoal_protocol::hub::pool::PooledTask;
use shoal_protocol::hub::routing::Vouched;
use shoal_protocol::model::SpaceRef;
use shoal_protocol::placement::snapshot::{Mode, Request};
use shoal_protocol::protocol::{ApprovalMethod, Body, Operation};
use shoal_protocol::space_names::SpaceName;
use std::path::Path;
use std::sync::{Arc, Mutex};

use crate::model::Workspace;
use shoal_protocol::space_names::SpaceSelector;

/// A workspace `root`, `middle` below it and `leaf` below `middle`, and a
/// top-level workspace `other`.
async fn tree(manager: &Fixture) -> [Workspace; 4] {
    let checkout = repository(manager.root.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let root = manager
        .create_workspace(&repo.id, "root".into(), None, None, None)
        .await
        .unwrap();
    let other = manager
        .create_workspace(&repo.id, "other".into(), None, None, None)
        .await
        .unwrap();
    let middle = child(manager, &root, "middle").await;
    let leaf = child(manager, &middle, "leaf").await;
    [root, middle, leaf, other]
}

async fn child(manager: &Fixture, parent: &Workspace, name: &str) -> Workspace {
    let parent = SpaceSelector::id(&parent.id);
    (manager
        .spaces
        .create_child(&**manager, &parent, name.into(), None, Default::default()))
    .await
    .unwrap()
}

async fn parent_of(manager: &Fixture, id: &SpaceId) -> Option<SpaceId> {
    let workspace = manager.spaces.workspace_by_id(id).await.unwrap();
    workspace.parent.map(|parent| parent.id)
}

#[tokio::test]
async fn a_space_moves_below_another_with_the_spaces_below_it() {
    let manager = Fixture::new().await;
    let [root, middle, leaf, other] = tree(&manager).await;

    let moved = (manager.spaces)
        .reparent(&*manager, &middle.id, &other.id, &SpaceId::root())
        .await
        .unwrap();

    assert!(moved.changed);
    assert_eq!(moved.from.map(|from| from.id), Some(root.id));
    assert_eq!(moved.to.map(|to| to.id), Some(other.id.clone()));
    assert_eq!(parent_of(&manager, &middle.id).await, Some(other.id));
    assert_eq!(parent_of(&manager, &leaf.id).await, Some(middle.id));
}

#[tokio::test]
async fn space_0_as_the_parent_makes_the_space_top_level() {
    let manager = Fixture::new().await;
    let [_, middle, ..] = tree(&manager).await;

    let moved = (manager.spaces)
        .reparent(&*manager, &middle.id, &SpaceId::root(), &SpaceId::root())
        .await
        .unwrap();

    assert_eq!(moved.to, None);
    assert_eq!(parent_of(&manager, &middle.id).await, None);
}

#[tokio::test]
async fn a_space_already_below_the_parent_stays_unchanged() {
    let manager = Fixture::new().await;
    let [root, middle, ..] = tree(&manager).await;

    let moved = (manager.spaces)
        .reparent(&*manager, &middle.id, &root.id, &SpaceId::root())
        .await
        .unwrap();

    assert!(!moved.changed);
    assert_eq!(parent_of(&manager, &middle.id).await, Some(root.id));
}

#[tokio::test]
async fn a_space_never_goes_below_itself_or_a_space_below_it() {
    let manager = Fixture::new().await;
    let [root, middle, leaf, _] = tree(&manager).await;

    for below in [&root, &middle, &leaf] {
        let refused = (manager.spaces)
            .reparent(&*manager, &root.id, &below.id, &SpaceId::root())
            .await;
        assert!(refused.is_err(), "{} took its own ancestor", below.name);
    }
    assert_eq!(parent_of(&manager, &root.id).await, None);
}

#[tokio::test]
async fn a_removal_of_the_new_parent_refuses_the_move() {
    let manager = Fixture::new().await;
    let [root, middle, _, other] = tree(&manager).await;
    let _removing = manager.spaces.space_removals.reserve(&other.id).unwrap();

    let refused = (manager.spaces)
        .reparent(&*manager, &middle.id, &other.id, &SpaceId::root())
        .await
        .expect_err("a removal holds the new parent");

    let refusal = refused.to_string();
    assert!(refusal.contains("removal"), "{refusal}");
    assert_eq!(parent_of(&manager, &middle.id).await, Some(root.id));
}

#[tokio::test]
async fn a_move_of_the_space_refuses_the_reparent() {
    let manager = Fixture::new().await;
    let [root, middle, _, other] = tree(&manager).await;
    let moving = middle.id.clone();
    (manager.spaces.store)
        .write(move |tx| crate::spaces::export::records::tests::moving(tx, &moving))
        .await
        .unwrap();

    let refused = (manager.spaces)
        .reparent(&*manager, &middle.id, &other.id, &SpaceId::root())
        .await
        .expect_err("a move holds the space");

    let refusal = refused.to_string();
    assert!(refusal.contains("move"), "{refusal}");
    assert_eq!(parent_of(&manager, &middle.id).await, Some(root.id));
}

#[tokio::test]
async fn a_space_moved_out_survives_its_old_parent_s_removal() {
    let manager = Fixture::new().await;
    let [root, middle, leaf, other] = tree(&manager).await;
    (manager.spaces)
        .reparent(&*manager, &middle.id, &other.id, &SpaceId::root())
        .await
        .unwrap();

    let snapshot = (manager.spaces)
        .cleanup_snapshot(&*manager, &root.id)
        .await
        .unwrap()
        .unwrap();
    (manager.spaces)
        .remove_for_disk_space(&*manager, &SpaceSelector::id(&root.id), snapshot)
        .await
        .unwrap();

    assert!(manager.spaces.find_space(&root.id).await.unwrap().is_none());
    for kept in [&middle, &leaf] {
        let found = manager.spaces.find_space(&kept.id).await.unwrap();
        assert!(found.is_some(), "{} went with its old parent", kept.name);
    }
}

/// A hub whose one space elsewhere is `far`, a chat without a repository
/// on another machine, which takes any space but `refused`. With
/// `below`, every space has a space below it elsewhere. It lists each
/// report at once.
struct Far {
    far: SpaceRef,
    refused: Arc<Mutex<Option<SpaceId>>>,
    below: bool,
}

impl Far {
    fn far() -> SpaceRef {
        SpaceRef {
            id: SpaceId::from("far"),
            name: "Plan the release".into(),
            worktree: None,
        }
    }
}

impl Hub for Far {
    fn coordinator_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, bool> {
        Alone.coordinator_elsewhere(id)
    }

    fn children_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Vec<SpaceRef>>> {
        Alone.children_elsewhere(id)
    }

    fn descendants_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
    ) -> BoxFuture<'a, Result<Vec<SpaceRef>>> {
        Alone.descendants_elsewhere(id)
    }

    fn below_elsewhere<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, Result<bool>> {
        let below = self.below;
        Box::pin(async move { Ok(below) })
    }

    fn ensure_parent_elsewhere<'a>(
        &'a self,
        space: Option<&'a SpaceId>,
        repository: Option<&'a RepositoryId>,
        parent: &'a SpaceId,
    ) -> BoxFuture<'a, Result<()>> {
        if *parent != self.far.id {
            return Alone.ensure_parent_elsewhere(space, repository, parent);
        }
        let refused = space.is_some() && space == self.refused.lock().unwrap().as_ref();
        Box::pin(async move {
            anyhow::ensure!(!refused, "parent far is below the space it would take");
            Ok(())
        })
    }

    fn hub_view<'a>(
        &'a self,
        caller: &'a Caller,
        question: Question,
    ) -> BoxFuture<'a, Result<Option<HubView>>> {
        Alone.hub_view(caller, question)
    }

    fn answered_in<'a>(
        &'a self,
        caller: &'a Caller,
        view: &'a HubView,
        question: Question,
    ) -> BoxFuture<'a, Result<std::collections::HashSet<SpaceId>>> {
        Alone.answered_in(caller, view, question)
    }

    fn kept_package<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<KeptPackage>>> {
        Alone.kept_package(id)
    }

    fn listed<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, bool> {
        Box::pin(async { true })
    }

    fn kept_number<'a>(
        &'a self,
        id: &'a SpaceId,
        number: SpaceNumber,
    ) -> BoxFuture<'a, Result<SpaceNumber>> {
        Alone.kept_number(id, number)
    }

    fn waiting_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, usize> {
        Alone.waiting_elsewhere(id)
    }

    fn machine_of<'a>(
        &'a self,
        selector: &'a SpaceSelector,
    ) -> BoxFuture<'a, Result<Option<(Member, Listed)>>> {
        Alone.machine_of(selector)
    }

    fn record_keeper<'a>(
        &'a self,
        selector: &'a SpaceSelector,
    ) -> BoxFuture<'a, Result<Option<Member>>> {
        Alone.record_keeper(selector)
    }

    fn origin_url_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
    ) -> BoxFuture<'a, Result<Option<String>>> {
        Alone.origin_url_elsewhere(id)
    }

    fn parent_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<SpaceRef>>> {
        Alone.parent_elsewhere(id)
    }

    fn refuse_live_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<()>> {
        Alone.refuse_live_elsewhere(id)
    }

    fn repository_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
    ) -> BoxFuture<'a, Result<SpaceRepository>> {
        Alone.repository_elsewhere(id)
    }

    fn space_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Option<SpaceRef>> {
        let listed = (*id == self.far.id).then(|| self.far.clone());
        Box::pin(async move { listed })
    }

    fn reached_through_elsewhere<'a>(&'a self, root: &'a SpaceId) -> BoxFuture<'a, Vec<SpaceId>> {
        Alone.reached_through_elsewhere(root)
    }

    fn reaches_elsewhere<'a>(
        &'a self,
        caller: &'a Caller,
        id: &'a SpaceId,
        question: Question,
    ) -> BoxFuture<'a, Result<bool>> {
        Alone.reaches_elsewhere(caller, id, question)
    }
}

async fn with_far(
    refused: impl Fn(&[Workspace; 4]) -> Option<SpaceId>,
) -> (Fixture, [Workspace; 4]) {
    // The hub is supplied before the spaces exist, so it reads the space
    // it refuses once the test names it.
    let refusing = Arc::new(Mutex::new(None::<SpaceId>));
    let held = refusing.clone();
    let manager = Fixture::supplying(crate::stand_in::CONFIG, move |supplied| {
        supplied.alone();
        supplied.hub = Box::new(Far {
            far: Far::far(),
            refused: held.clone(),
            below: false,
        });
    })
    .await;
    let spaces = tree(&manager).await;
    *refusing.lock().unwrap() = refused(&spaces);
    (manager, spaces)
}

#[tokio::test]
async fn a_space_moves_below_a_parent_on_another_machine_as_the_hub_lists_it() {
    let manager = Fixture::new().await;
    let [_, middle, leaf, _] = tree(&manager).await;
    let far = Far::far();
    // The parent as `Spaces::reparent` links it, with what the hub lists.
    let parent = crate::tree::Parent {
        id: far.id.clone(),
        elsewhere: Some(shoal_store::parent_records::ListedParent::of(&far)),
    };
    let held = [
        manager.spaces.space_removals.clone(),
        manager.spaces.completed_owners.clone(),
    ];
    let id = middle.id.clone();

    let (moved, link) = (manager.spaces.store)
        .write(move |tx| {
            let (moved, _) = super::reparent(tx, &id, Some(&parent), &held, SpaceId::root())?;
            let link = shoal_store::parent_records::link(&tx.state(), &id).cloned();
            Ok((moved, link))
        })
        .await
        .unwrap();

    assert_eq!(moved.to, Some(far.clone()));
    let link = link.expect("the space links its parent elsewhere");
    assert_eq!(link.parent_id, far.id);
    assert_eq!(link.elsewhere.map(|listed| listed.name), Some(far.name));
    assert_eq!(parent_of(&manager, &leaf.id).await, Some(middle.id));
}

#[tokio::test]
async fn a_parent_elsewhere_that_refuses_the_space_leaves_it_where_it_was() {
    let (manager, [root, middle, ..]) = with_far(|[_, middle, ..]| Some(middle.id.clone())).await;

    let refused = (manager.spaces)
        .reparent(&*manager, &middle.id, &Far::far().id, &SpaceId::root())
        .await
        .expect_err("the hub's listing puts far below the space");

    let refusal = refused.to_string();
    assert!(refusal.contains("below the space"), "{refusal}");
    assert_eq!(parent_of(&manager, &middle.id).await, Some(root.id));
}

/// One other machine, `desk`, joined to the hub.
struct Desk;

impl Desk {
    fn member() -> Member {
        Member::unlisted(shoal_ids::member_ids::MemberId::from("desk".to_owned()))
    }
}

impl Machines for Desk {
    fn machine_name(&self) -> BoxFuture<'_, String> {
        machines::Alone.machine_name()
    }

    fn other_machines(&self) -> BoxFuture<'_, Vec<Member>> {
        Box::pin(async { vec![Desk::member()] })
    }

    fn named_machine<'a>(&'a self, named: &'a str) -> BoxFuture<'a, Result<(Member, bool)>> {
        machines::Alone.named_machine(named)
    }

    fn joined_machines(&self) -> BoxFuture<'_, Result<Vec<Member>>> {
        machines::Alone.joined_machines()
    }

    fn place_start(
        &self,
        request: Request,
        poolable: bool,
    ) -> BoxFuture<'_, Result<Option<Placing>>> {
        machines::Alone.place_start(request, poolable)
    }

    fn open_modes(&self, request: Request) -> BoxFuture<'_, Result<Vec<Mode>>> {
        machines::Alone.open_modes(request)
    }

    fn pool_task(&self, task: PooledTask) -> BoxFuture<'_, Result<SpaceNumber>> {
        machines::Alone.pool_task(task)
    }

    fn this_machine(&self) -> BoxFuture<'_, Result<Option<Machine>>> {
        machines::Alone.this_machine()
    }
}

/// The operations told to other machines, each with the machine's name.
type Told = Arc<Mutex<Vec<(String, Operation)>>>;

/// A relay that records what it tells other machines.
struct Telling(Told);

impl Relay for Telling {
    fn vouch<'a>(&'a self, caller: &'a Caller) -> BoxFuture<'a, Result<Vouched>> {
        relay::Alone.vouch(caller)
    }

    fn deliver_file<'a>(
        &'a self,
        machine: &'a Member,
        operation: Operation,
        caller: &'a Caller,
        file: &'a Path,
    ) -> BoxFuture<'a, Result<Body>> {
        relay::Alone.deliver_file(machine, operation, caller, file)
    }

    fn fetch_package<'a>(&'a self, id: &'a SpaceId, file: &'a Path) -> BoxFuture<'a, Result<()>> {
        relay::Alone.fetch_package(id, file)
    }

    fn tell_machine<'a>(
        &'a self,
        machine: &'a Member,
        operation: Operation,
    ) -> BoxFuture<'a, Result<()>> {
        self.0
            .lock()
            .unwrap()
            .push((machine.name.clone(), operation));
        Box::pin(async { Ok(()) })
    }

    fn files_stay_here(&self, elsewhere: &str) -> anyhow::Error {
        relay::Alone.files_stay_here(elsewhere)
    }

    fn never_sent(&self, error: &anyhow::Error) -> bool {
        relay::Alone.never_sent(error)
    }

    fn remove_children_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
        below: BelowElsewhere<'a>,
    ) -> BoxFuture<'a, Result<Vec<SpaceName>>> {
        relay::Alone.remove_children_elsewhere(id, below)
    }

    fn ask_machine<'a>(
        &'a self,
        machine: &'a Member,
        operation: Operation,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Body>> {
        relay::Alone.ask_machine(machine, operation, caller)
    }
}

/// The tree of [`tree`] on a machine joined with `desk`, whose hub lists
/// a space below each space elsewhere as `below` says, and what the
/// machine tells `desk`.
async fn joined_with_desk(below: bool) -> (Fixture, [Workspace; 4], Told) {
    let told = Told::default();
    let telling = told.clone();
    let manager = Fixture::supplying(crate::stand_in::CONFIG, move |supplied| {
        supplied.alone();
        supplied.hub = Box::new(Far {
            far: Far::far(),
            refused: Arc::default(),
            below,
        });
        supplied.machines = Box::new(Desk);
        supplied.relay = Box::new(Telling(telling.clone()));
    })
    .await;
    let spaces = tree(&manager).await;
    (manager, spaces, told)
}

/// The spaces each pass_on_moved request among `told` names, with the
/// machine told.
fn moves_told(told: &Told) -> Vec<(String, SpaceId)> {
    (told.lock().unwrap().iter())
        .filter_map(|(machine, operation)| match operation {
            Operation::Approval(ApprovalMethod::PassOnMoved { moved }) => {
                Some((machine.clone(), moved.clone()))
            }
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn a_move_with_a_space_below_it_elsewhere_tells_the_other_machines() {
    let (manager, [_, middle, _, other], told) = joined_with_desk(true).await;

    (manager.spaces)
        .reparent(&*manager, &middle.id, &other.id, &SpaceId::root())
        .await
        .unwrap();

    assert_eq!(moves_told(&told), [("desk".to_owned(), middle.id)]);
}

#[tokio::test]
async fn a_move_with_nothing_below_it_elsewhere_tells_no_machine() {
    let (manager, [_, middle, _, other], told) = joined_with_desk(false).await;

    (manager.spaces)
        .reparent(&*manager, &middle.id, &other.id, &SpaceId::root())
        .await
        .unwrap();

    assert_eq!(moves_told(&told), []);
}
