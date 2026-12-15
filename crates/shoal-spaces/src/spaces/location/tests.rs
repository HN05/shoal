use crate::model::Workspace;
use crate::refusal::Reason;
use crate::scope::Caller;
use crate::stand_in::Fixture;
use shoal_daemon_base::callers::reach::Question;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::{HiddenSpaces, Located};
use shoal_protocol::space_names::SpaceSelector;

/// Config under which a space's process reads only its own subtree.
const READS_SUBTREE: &str = "[permissions]\nread_any_space = 'deny'\n";

/// A registered repository's workspace `name` of each of `names`.
async fn workspaces<const N: usize>(manager: &Fixture, names: [&str; N]) -> [Workspace; N] {
    let repo = manager.repository("repo").await;
    let mut workspaces = Vec::new();
    for name in names {
        let base = Some("HEAD".into());
        let workspace = manager.create_workspace(&repo.id, name.into(), base, None, None);
        workspaces.push(workspace.await.unwrap());
    }
    workspaces.try_into().unwrap()
}

#[tokio::test]
async fn a_space_here_is_located_here_and_one_outside_the_caller_s_scope_is_not() {
    let manager = &Fixture::new().await;
    let [own, other] = workspaces(manager, ["own", "other"]).await;
    let selector = SpaceSelector::id(&other.id);
    let located = manager
        .spaces
        .locate_space(&**manager, Caller::root(), &selector)
        .await
        .unwrap();
    assert!(matches!(&located, Located::Here(space) if space.id == other.id));
    // A sibling is outside the scope of a process that reads only its
    // subtree.
    crate::stand_in::configure(manager, READS_SUBTREE).await;
    let caller = Caller::of_space(own.id.clone());
    let refused = manager
        .spaces
        .locate_space(&**manager, &caller, &selector)
        .await;
    assert_eq!(Reason::of(&refused.unwrap_err()), Some(Reason::NotFound));
}

#[tokio::test]
async fn a_space_no_machine_has_is_refused_as_not_found() {
    let manager = Fixture::new().await;
    let unknown = SpaceSelector::Number(99.into());
    let refused = manager
        .spaces
        .locate_space(&*manager, Caller::root(), &unknown)
        .await;
    assert_eq!(Reason::of(&refused.unwrap_err()), Some(Reason::NotFound));
}

#[tokio::test]
async fn a_stop_s_selection_takes_the_spaces_below_after_the_one_above_only_when_asked() {
    let manager = &Fixture::new().await;
    // A space beside it stays out.
    let [top, child, _aside] = workspaces(manager, ["top", "child", "aside"]).await;
    let (below, above) = (child.id.clone(), top.id.clone());
    (manager.store)
        .write(move |tx| crate::tree::set_parent(tx, &below, &crate::tree::Parent::by_id(above)))
        .await
        .unwrap();
    let selected = [SpaceSelector::id(&top.id)];
    let ids = |located: Vec<Located>| -> Vec<_> {
        (located.iter())
            .map(|located| located.id().clone())
            .collect()
    };
    // Named twice, by ID and number, it is taken once.
    let twice = [
        SpaceSelector::id(&top.id),
        SpaceSelector::Number(top.number),
    ];
    let alone = manager
        .spaces
        .select_spaces(&**manager, Caller::root(), &twice, &[], false)
        .await
        .unwrap();
    assert_eq!(ids(alone), std::slice::from_ref(&top.id));
    let tree = manager
        .spaces
        .select_spaces(&**manager, Caller::root(), &selected, &[], true)
        .await
        .unwrap();
    assert_eq!(ids(tree), [top.id.clone(), child.id.clone()]);
}

#[tokio::test]
async fn a_reader_reaches_neither_the_workspace_it_reads_nor_itself_on_its_machine() {
    let manager = &Fixture::new().await;
    let [home] = workspaces(manager, ["home"]).await;
    let chat = manager
        .reader_of(&SpaceSelector::id(&home.id), "reader")
        .await
        .unwrap();
    let caller = Caller::of_space(chat.id.clone());
    let reached = manager
        .spaces
        .reached_here(&**manager, &caller)
        .await
        .unwrap();
    let ids: Vec<_> = (reached.iter())
        .map(|located| located.id().clone())
        .collect();
    assert!(
        !ids.contains(&home.id) && !ids.contains(&chat.id),
        "{ids:?}"
    );
}

#[tokio::test]
async fn this_machine_s_spaces_need_no_hub() {
    let manager = &Fixture::new().await;
    let [space] = workspaces(manager, ["space"]).await;
    let this = [shoal_protocol::hub::MachineSelector::This];
    let selected = manager
        .spaces
        .select_spaces(&**manager, Caller::root(), &[], &this, false)
        .await
        .unwrap();
    assert!(
        matches!(selected.as_slice(), [Located::Here(here)] if here.id == space.id),
        "{selected:?}"
    );
}

/// The IDs of the spaces of this machine that a listing showing `hidden`
/// gives `caller`.
async fn listed_here(manager: &Fixture, caller: &Caller, hidden: HiddenSpaces) -> Vec<SpaceId> {
    let everywhere = manager
        .spaces
        .spaces_everywhere(&**manager, caller, Some(hidden), Question::Read, None)
        .await
        .unwrap();
    everywhere
        .here
        .iter()
        .map(|space| space.id.clone())
        .collect()
}

#[tokio::test]
async fn a_listing_of_hidden_spaces_adds_the_built_in_spaces_where_the_scope_reaches_space_0() {
    let manager = &Fixture::new().await;
    let [own] = workspaces(manager, ["own"]).await;
    let left = listed_here(manager, Caller::root(), HiddenSpaces::Left).await;
    assert_eq!(left, std::slice::from_ref(&own.id));
    let shown = (manager.spaces)
        .spaces_everywhere(
            &**manager,
            Caller::root(),
            Some(HiddenSpaces::Shown),
            Question::Read,
            None,
        )
        .await
        .unwrap();
    for built_in in [SpaceId::root(), SpaceId::system()] {
        let found = shown.here.iter().find(|space| space.id == built_in);
        assert!(found.is_some_and(|found| found.hidden), "{:?}", shown.here);
    }
    // A workspace's process that reads only its subtree lists only its own
    // space.
    crate::stand_in::configure(manager, READS_SUBTREE).await;
    let scoped = Caller::of_space(own.id.clone());
    let shown = listed_here(manager, &scoped, HiddenSpaces::Shown).await;
    assert_eq!(shown, [own.id]);
}

/// Another machine's space, with a thread waiting for its holder.
fn listed_asking(id: &str) -> serde_json::Value {
    serde_json::json!({
        "machine": "laptop", "id": id, "number": 1, "name": id,
        "status": "needs-input", "parent": shoal_ids::space_ids::SpaceId::ROOT, "reported_at": 0,
        "threads": [{
            "id": 1, "space_number": 1, "item": 1, "space_id": id, "space": id,
            "kind": "question", "name": "Which database?", "opener": "space",
            "holder": {"kind": "user"}, "created_at": 0,
        }],
    })
}

/// A listing keeps what waits to be answered or decided only in the other
/// machines' spaces the caller controls, which it reads in the rest.
#[test]
fn a_listing_keeps_the_threads_of_only_the_spaces_the_caller_controls() {
    let mut view: shoal_protocol::hub::directory::HubView =
        serde_json::from_value(serde_json::json!({
            "machine": "desk",
            "machines": [],
            "spaces": [listed_asking("controlled"), listed_asking("read")],
        }))
        .unwrap();
    let controlled = [SpaceId::from("controlled".to_owned())].into();
    super::asking_only_where_controlled(&mut view, &controlled);
    let threads: Vec<(String, usize)> = (view.directory.spaces.iter())
        .map(|listed| (listed.space.id.to_string(), listed.space.threads.len()))
        .collect();
    assert_eq!(
        threads,
        [("controlled".to_owned(), 1), ("read".to_owned(), 0)]
    );
}

/// A listing whose other machine's spaces no daemon judged, with `own`
/// controlled and `read` only read.
fn unjudged_listing() -> shoal_protocol::model::Everywhere {
    let view = serde_json::from_value(serde_json::json!({
        "machine": "desk",
        "machines": [],
        "spaces": [listed_asking("own"), listed_asking("read")],
    }))
    .unwrap();
    shoal_protocol::model::Everywhere {
        elsewhere: Some(view),
        controlled: [SpaceId::from("own".to_owned())].into(),
        ..Default::default()
    }
}

/// A control command's picker leaves out another machine's space no daemon
/// judged that the caller only reads, and a read command's offers it.
#[test]
fn an_unjudged_space_the_caller_only_reads_is_lacking_for_control() {
    use shoal_daemon_base::callers::reach::Need;
    use shoal_protocol::model::Offer;
    let mut control = unjudged_listing();
    super::lacking_where_unjudged(&mut control, Need::Control);
    let read_id = SpaceId::from("read".to_owned());
    assert_eq!(control.offers.get(&read_id), Some(&Offer::Lacking));
    assert_eq!(control.offers.get(&SpaceId::from("own".to_owned())), None);
    let mut read = unjudged_listing();
    super::lacking_where_unjudged(
        &mut read,
        shoal_daemon_base::callers::reach::Need::Read(
            shoal_daemon_base::callers::reach::Reading::Only,
        ),
    );
    assert!(read.offers.is_empty(), "{:?}", read.offers);
}
