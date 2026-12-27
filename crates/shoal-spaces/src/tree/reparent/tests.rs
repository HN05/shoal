use crate::daemon::Hub;
use crate::scope::Caller;
use crate::stand_in::machines::Desk;
use crate::stand_in::relay::{Telling, Told};
use crate::stand_in::{Fixture, hub::Alone};
use anyhow::Result;
use backon::ExponentialBuilder;
use futures_util::future::BoxFuture;
use shoal_core::launches::SpaceRepository;
use shoal_core::repository::ChildRepository;
use shoal_core::test_support::repository;
use shoal_core::test_support::stalls::guard;
use shoal_daemon_base::alerts::AlertKind;
use shoal_daemon_base::approval_requests::ApprovalRequestExt as _;
use shoal_daemon_base::callers::reach::Question;
use shoal_daemon_base::signals::Wake;
use shoal_ids::space_ids::SpaceId;
use shoal_ids::space_ids::SpaceNumber;
use shoal_protocol::approvals::{ActionSpecification, ApprovalRequest, Specification};
use shoal_protocol::config::repo::Lifetime;
use shoal_protocol::hub::Member;
use shoal_protocol::hub::directory::{HubView, Listed};
use shoal_protocol::hub::notices::Notice;
use shoal_protocol::hub::packages::KeptPackage;
use shoal_protocol::hub::worktrees::WorktreeHome;
use shoal_protocol::model::{SpaceRef, WorktreeSelector};
use shoal_protocol::protocol::{ApprovalMethod, Operation};
use shoal_store::test_support::refusals::{self, Refusal};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::model::Workspace;
use shoal_protocol::space_names::SpaceSelector;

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
    assert_eq!(moved.from.id, root.id);
    assert_eq!(moved.to.id, other.id);
    assert_eq!(parent_of(&manager, &middle.id).await, Some(other.id));
    assert_eq!(parent_of(&manager, &leaf.id).await, Some(middle.id));
}

fn told(manager: &Fixture, recipient: Option<&SpaceId>) -> Vec<(AlertKind, Option<SpaceId>)> {
    let state = manager.store.state();
    let kept = shoal_daemon_base::alerts::unread_of(&state, recipient);
    let resent = kept.into_iter().map(|alert| alert.resent());
    resent.map(|alert| (alert.kind, alert.about.id)).collect()
}

#[tokio::test]
async fn a_move_tells_its_agent_and_each_coordinator_once_but_the_party_that_moved_it() {
    let manager = Fixture::new().await;
    let [root, middle, _, other] = tree(&manager).await;
    for running in [&root, &middle, &other] {
        manager.run_agent(&running.id).await;
    }

    (manager.spaces)
        .reparent(&*manager, &middle.id, &other.id, &root.id)
        .await
        .unwrap();

    let reparented = AlertKind::SpaceReparented;
    assert_eq!(told(&manager, Some(&middle.id)), [(reparented, None)]);
    assert_eq!(
        told(&manager, Some(&other.id)),
        [(reparented, Some(middle.id))]
    );
    assert_eq!(told(&manager, Some(&root.id)), []);
    assert_eq!(told(&manager, None), []);
}

#[tokio::test]
async fn a_move_whose_alert_the_store_refuses_leaves_the_space_where_it_was() {
    let manager = Fixture::new().await;
    let [root, middle, _, other] = tree(&manager).await;
    (Refusal::of(&["alerts"], "the disk is full"))
        .impose_in(&manager.store)
        .await
        .unwrap();

    let refused = (manager.spaces)
        .reparent(&*manager, &middle.id, &other.id, &SpaceId::root())
        .await;

    refusals::lift_in(&manager.store).await.unwrap();
    assert!(refused.is_err());
    assert_eq!(parent_of(&manager, &middle.id).await, Some(root.id));
    assert_eq!(told(&manager, None), []);
}

fn waiting(manager: &Fixture) -> Vec<SpaceId> {
    let all = super::passing_on::all(&manager.store.state());
    all.into_iter().map(|passing| passing.space_id).collect()
}

/// A pending request of `space` that `decider` holds.
async fn held_request(manager: &Fixture, space: &SpaceId, decider: &SpaceId) {
    let specification = Specification::Action(ActionSpecification::named("keep"));
    let mut request = ApprovalRequest::new(
        space,
        "action/admin".parse().unwrap(),
        "keep",
        specification,
        Lifetime::Workspace,
        Some("a test asks"),
    );
    (request.key, request.decider, request.routed) = ("keep".into(), Some(decider.clone()), true);
    (manager.store)
        .write(move |tx| shoal_coordination::test_support::save_request(tx, &request))
        .await
        .unwrap();
}

async fn decider_of_request(manager: &Fixture) -> Option<SpaceId> {
    let coordination = crate::daemon::Daemon::coordination(&**manager);
    let request = coordination.approval_by_key("keep").await.unwrap();
    request.expect("the request stays pending").decider
}

#[tokio::test]
async fn a_move_keeps_the_work_on_its_requests_until_a_start_passes_them_on() {
    let (manager, [root, middle, leaf, other], told) =
        joined_with_desk(Below::Desk, listed(true)).await;
    held_request(&manager, &leaf.id, &root.id).await;
    let wanted = (manager.spaces.parent_link(&*manager, other.id.clone()))
        .await
        .unwrap();
    let held = [
        manager.spaces.space_removals.clone(),
        manager.spaces.completed_owners.clone(),
    ];
    let alerting = manager.spaces.alerting(&*manager).await;
    let moving = middle.id.clone();
    let user = SpaceId::root();
    // The daemon stops at the commit, before what follows the move.
    let (_, _lost) = (manager.store)
        .write(move |tx| super::reparent(tx, &alerting, &moving, (&wanted, &held), &user))
        .await
        .unwrap();
    assert_eq!(waiting(&manager), std::slice::from_ref(&middle.id));
    assert_eq!(decider_of_request(&manager).await, Some(root.id.clone()));

    let left = manager.spaces.pass_on_recorded(&*manager).await;

    assert!(!left);
    assert_ne!(decider_of_request(&manager).await, Some(root.id));
    assert_eq!(moves_told(&told), [("desk".to_owned(), middle.id)]);
    assert!(waiting(&manager).is_empty());
}

#[tokio::test]
async fn a_move_the_hub_has_not_listed_passes_nothing_on_and_keeps_its_work() {
    let (manager, [root, middle, leaf, other], told) =
        joined_with_desk(Below::Desk, listed(false)).await;
    held_request(&manager, &leaf.id, &root.id).await;

    (manager.spaces)
        .reparent(&*manager, &middle.id, &other.id, &SpaceId::root())
        .await
        .unwrap();

    assert_eq!(decider_of_request(&manager).await, Some(root.id));
    assert_eq!(moves_told(&told), []);
    assert_eq!(waiting(&manager), std::slice::from_ref(&middle.id));
    assert!(manager.spaces.pass_on_recorded(&*manager).await);
}

#[tokio::test]
async fn a_hub_that_cannot_list_the_machines_below_passes_nothing_on_and_keeps_its_work() {
    let (manager, [root, middle, leaf, other], told) =
        joined_with_desk(Below::Unreadable, listed(true)).await;
    held_request(&manager, &leaf.id, &root.id).await;

    (manager.spaces)
        .reparent(&*manager, &middle.id, &other.id, &SpaceId::root())
        .await
        .unwrap();

    assert_eq!(decider_of_request(&manager).await, Some(root.id));
    assert_eq!(moves_told(&told), []);
    assert_eq!(waiting(&manager), std::slice::from_ref(&middle.id));
}

#[tokio::test]
async fn work_that_an_offline_machine_has_not_run_waits_until_it_answers() {
    let offline = Arc::new(AtomicBool::new(true));
    let (manager, [_, middle, _, other], told) =
        joined_with(Below::Desk, listed(true), offline.clone()).await;
    (manager.spaces)
        .reparent(&*manager, &middle.id, &other.id, &SpaceId::root())
        .await
        .unwrap();
    assert_eq!(moves_told(&told), []);
    assert_eq!(waiting(&manager), std::slice::from_ref(&middle.id));

    offline.store(false, Ordering::SeqCst);
    let left = manager.spaces.pass_on_recorded(&*manager).await;

    assert!(!left);
    assert_eq!(moves_told(&told), [("desk".to_owned(), middle.id)]);
    assert!(waiting(&manager).is_empty());
}

/// Wait for the moves' work to end, as the loop that `retries` paces runs
/// it.
async fn passed_on(manager: &Fixture) {
    guard("the moves' work", async {
        while !waiting(manager).is_empty() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
}

fn keep_passing_on(manager: &Fixture, retries: ExponentialBuilder) -> tokio::task::JoinHandle<()> {
    let stand_in = manager.daemon.clone();
    tokio::spawn(async move {
        stand_in
            .spaces
            .keep_passing_on_with(&*stand_in, retries)
            .await
    })
}

#[tokio::test]
async fn kept_work_runs_again_after_a_delay_once_the_hub_lists_the_move() {
    let hub_lists = listed(false);
    let (manager, [_, middle, _, other], told) =
        joined_with_desk(Below::Desk, hub_lists.clone()).await;
    (manager.spaces)
        .reparent(&*manager, &middle.id, &other.id, &SpaceId::root())
        .await
        .unwrap();
    let quick = ExponentialBuilder::new().with_min_delay(Duration::from_millis(10));
    let passing = keep_passing_on(&manager, quick.with_max_delay(Duration::from_millis(20)));
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(waiting(&manager), std::slice::from_ref(&middle.id));

    hub_lists.lists.store(true, Ordering::SeqCst);
    passed_on(&manager).await;

    assert_eq!(moves_told(&told), [("desk".to_owned(), middle.id)]);
    passing.abort();
}

#[tokio::test]
async fn a_wake_runs_kept_work_before_its_delay_ends() {
    let hub_lists = listed(false);
    let (manager, [_, middle, _, other], told) =
        joined_with_desk(Below::Desk, hub_lists.clone()).await;
    let hourly = ExponentialBuilder::new().with_min_delay(Duration::from_secs(60 * 60));
    let passing = keep_passing_on(&manager, hourly);
    (manager.spaces)
        .reparent(&*manager, &middle.id, &other.id, &SpaceId::root())
        .await
        .unwrap();
    assert_eq!(waiting(&manager), std::slice::from_ref(&middle.id));

    hub_lists.lists.store(true, Ordering::SeqCst);
    manager.spaces.signals.wake(Wake::MovedRequests.into());
    passed_on(&manager).await;

    assert_eq!(moves_told(&told), [("desk".to_owned(), middle.id)]);
    passing.abort();
}

/// Wait until a machine has asked the hub `times` in all.
async fn asked(listing: &Listing, times: usize) {
    guard(format!("the hub asked {times} times"), async {
        while listing.asked.load(Ordering::SeqCst) < times {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
}

#[tokio::test]
async fn a_wake_starts_the_delay_of_kept_work_over() {
    let hub_lists = listed(false);
    let (manager, [_, middle, _, other], _) =
        joined_with_desk(Below::Desk, hub_lists.clone()).await;
    // A first delay of 20 ms, then one of an hour.
    let growing = ExponentialBuilder::new()
        .with_min_delay(Duration::from_millis(20))
        .with_factor(180_000.0)
        .with_max_delay(Duration::from_secs(2 * 60 * 60));
    let passing = keep_passing_on(&manager, growing);
    (manager.spaces)
        .reparent(&*manager, &middle.id, &other.id, &SpaceId::root())
        .await
        .unwrap();
    // The move's own try, the woken one, and one after the first delay.
    asked(&hub_lists, 3).await;

    manager.spaces.signals.wake(Wake::MovedRequests.into());

    asked(&hub_lists, 5).await;
    assert_eq!(waiting(&manager), std::slice::from_ref(&middle.id));
    passing.abort();
}

#[tokio::test]
async fn space_0_as_the_parent_makes_the_space_top_level() {
    let manager = Fixture::new().await;
    let [_, middle, ..] = tree(&manager).await;

    let moved = (manager.spaces)
        .reparent(&*manager, &middle.id, &SpaceId::root(), &SpaceId::root())
        .await
        .unwrap();

    assert_eq!(moved.to.id, SpaceId::root());
    assert_eq!(parent_of(&manager, &middle.id).await, Some(SpaceId::root()));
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
    assert_eq!(told(&manager, None), []);
    assert_eq!(told(&manager, Some(&middle.id)), []);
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
    assert_eq!(parent_of(&manager, &root.id).await, Some(SpaceId::root()));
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

struct Far {
    far: SpaceRef,
    refused: Arc<Mutex<Option<SpaceId>>>,
    below: Below,
    listed: Arc<Listing>,
}

/// Where the hub lists the spaces below the moved one.
#[derive(Clone, Copy)]
enum Below {
    Here,
    Desk,
    Unreadable,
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
    fn reported_now(&self) -> BoxFuture<'_, bool> {
        Alone.reported_now()
    }

    fn worktree_home<'a>(
        &'a self,
        selector: &'a WorktreeSelector,
    ) -> BoxFuture<'a, Result<Option<WorktreeHome>>> {
        Alone.worktree_home(selector)
    }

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
        let below = matches!(self.below, Below::Desk);
        Box::pin(async move { Ok(below) })
    }

    fn machines_below<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, Result<Vec<Member>>> {
        let below = self.below;
        Box::pin(async move {
            match below {
                Below::Here => Ok(Vec::new()),
                Below::Desk => Ok(vec![Desk::member()]),
                Below::Unreadable => anyhow::bail!("the hub link is down"),
            }
        })
    }

    fn ensure_parent_elsewhere<'a>(
        &'a self,
        space: Option<&'a SpaceId>,
        repository: ChildRepository<'a>,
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
        self.listed.asked.fetch_add(1, Ordering::SeqCst);
        let listed = self.listed.lists.load(Ordering::SeqCst);
        Box::pin(async move { listed })
    }

    fn report_removals<'a>(&'a self, ids: &'a [SpaceId]) -> BoxFuture<'a, Result<()>> {
        Alone.report_removals(ids)
    }

    fn kept_number<'a>(
        &'a self,
        id: &'a SpaceId,
        number: SpaceNumber,
    ) -> BoxFuture<'a, Result<SpaceNumber>> {
        Alone.kept_number(id, number)
    }

    fn reopened_number<'a>(
        &'a self,
        id: &'a SpaceId,
        number: SpaceNumber,
    ) -> BoxFuture<'a, Result<SpaceNumber>> {
        Alone.reopened_number(id, number)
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

    fn claim_restored<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<()>> {
        Alone.claim_restored(id)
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
            below: Below::Here,
            listed: listed(true),
        });
    })
    .await;
    let spaces = tree(&manager).await;
    *refusing.lock().unwrap() = refused(&spaces);
    (manager, spaces)
}

#[tokio::test]
async fn a_space_moves_below_a_parent_on_another_machine_as_the_hub_lists_it() {
    let told = Arc::new(Mutex::new(Vec::new()));
    let notices = told.clone();
    let manager = Fixture::supplying(crate::stand_in::CONFIG, move |supplied| {
        supplied.alone();
        supplied.notices = notices.clone();
    })
    .await;
    let [_, middle, leaf, _] = tree(&manager).await;
    let far = Far::far();
    let parent = crate::tree::Parent {
        id: far.id.clone(),
        elsewhere: Some(shoal_store::parent_records::ListedParent::of(&far)),
    };
    let held = [
        manager.spaces.space_removals.clone(),
        manager.spaces.completed_owners.clone(),
    ];
    let (id, alerting) = (middle.id.clone(), manager.spaces.alerting(&*manager).await);

    let (moved, link) = (manager.spaces.store)
        .write(move |tx| {
            let root = SpaceId::root();
            let (moved, _) = super::reparent(tx, &alerting, &id, (&parent, &held), &root)?;
            let link = shoal_store::parent_records::link(&tx.state(), &id).cloned();
            Ok((moved, link))
        })
        .await
        .unwrap();

    assert_eq!(moved.to, far);
    let link = link.expect("the space links its parent elsewhere");
    assert_eq!(link.parent_id, far.id);
    assert_eq!(link.elsewhere.map(|listed| listed.name), Some(far.name));
    assert_eq!(parent_of(&manager, &leaf.id).await, Some(middle.id.clone()));
    let passed_up: Vec<_> = (told.lock().unwrap().iter())
        .filter_map(|notice| match notice {
            Notice::Event { told, .. } => Some((told.above.clone(), told.about.clone()?.space)),
            Notice::Threads { .. } => None,
        })
        .collect();
    assert_eq!(passed_up, [(far.id, middle.id)]);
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

/// Whether the hub lists where the moved space went, and how often a
/// machine asked.
#[derive(Default)]
struct Listing {
    lists: AtomicBool,
    asked: AtomicUsize,
}

fn listed(lists: bool) -> Arc<Listing> {
    Arc::new(Listing {
        lists: AtomicBool::new(lists),
        ..Listing::default()
    })
}

async fn joined_with_desk(below: Below, listed: Arc<Listing>) -> (Fixture, [Workspace; 4], Told) {
    joined_with(below, listed, Arc::default()).await
}

async fn joined_with(
    below: Below,
    listed: Arc<Listing>,
    offline: Arc<AtomicBool>,
) -> (Fixture, [Workspace; 4], Told) {
    let told = Told::default();
    let telling = told.clone();
    let manager = Fixture::supplying(crate::stand_in::CONFIG, move |supplied| {
        supplied.alone();
        supplied.hub = Box::new(Far {
            far: Far::far(),
            refused: Arc::default(),
            below,
            listed: listed.clone(),
        });
        supplied.machines = Box::new(Desk);
        supplied.relay = Box::new(Telling {
            told: telling.clone(),
            offline: offline.clone(),
        });
    })
    .await;
    let spaces = tree(&manager).await;
    (manager, spaces, told)
}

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
    let (manager, [_, middle, _, other], told) = joined_with_desk(Below::Desk, listed(true)).await;

    (manager.spaces)
        .reparent(&*manager, &middle.id, &other.id, &SpaceId::root())
        .await
        .unwrap();

    assert_eq!(moves_told(&told), [("desk".to_owned(), middle.id)]);
}

#[tokio::test]
async fn a_move_with_nothing_below_it_elsewhere_tells_no_machine() {
    let (manager, [_, middle, _, other], told) = joined_with_desk(Below::Here, listed(true)).await;

    (manager.spaces)
        .reparent(&*manager, &middle.id, &other.id, &SpaceId::root())
        .await
        .unwrap();

    assert_eq!(moves_told(&told), []);
}
