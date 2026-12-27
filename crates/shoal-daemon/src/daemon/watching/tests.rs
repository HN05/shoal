use shoal_core::test_support::stalls::guard;
use shoal_protocol::assignments::Done;
use shoal_protocol::files::Attacher;
use shoal_protocol::model::Space;
use shoal_protocol::protocol::Body;
use shoal_protocol::protocol::WatchMethod;
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::watches::{SavedWatch, WatchedChanges};
use shoal_selectors::Path;
use shoal_watches::observe::{Access, Found};
use tokio::task::JoinHandle;

use super::*;
use crate::daemon::answer::Answer;
use crate::daemon::scope::Caller;
use crate::daemon::scope::Scoped as _;
use crate::daemon::test_support::{
    caller_in, configure, manager, readers::workspace_beside_readers, recorded_chat, reopen,
};
use crate::model::PortRequest;
use crate::removal::{InspectionPolicy, UnsavedWork};

async fn space(manager: &Arc<Manager>, name: &str, parent: Option<&SpaceId>) -> Space {
    recorded_chat(manager, name, "chat", None, parent, Default::default()).await
}

/// The daemon as it keeps reading the watches, until it is dropped.
struct Keeping(JoinHandle<()>);

impl Keeping {
    fn of(manager: &Arc<Manager>) -> Self {
        Self(tokio::spawn(run(manager.clone())))
    }
}

impl Drop for Keeping {
    fn drop(&mut self) {
        self.0.abort();
    }
}

async fn sent(manager: &Arc<Manager>, id: &SpaceId, mut method: WatchMethod) -> Vec<SavedWatch> {
    let caller = caller_in(&SpaceSelector::id(id));
    method.scope(manager, &caller).await.unwrap();
    let answer = super::super::requests::watches::handle(manager, method, &caller).await;
    match answer.unwrap() {
        Answer::Body(Body::SavedWatches(watches)) => watches,
        _ => panic!("another answer"),
    }
}

async fn save(manager: &Arc<Manager>, id: &SpaceId, path: &str) {
    let method = WatchMethod::SaveWatches {
        space: None,
        paths: Path::parse_all(path).unwrap(),
        on: WatchedChanges::default(),
    };
    assert_eq!(sent(manager, id, method).await.len(), 1);
}

async fn listed(manager: &Arc<Manager>, id: &SpaceId) -> SavedWatch {
    let listed = sent(manager, id, WatchMethod::ListWatches { space: None }).await;
    let [watch] = <[SavedWatch; 1]>::try_from(listed).unwrap();
    watch
}

/// What the watches told the space `id` and it has not read.
fn told(manager: &Manager, id: &SpaceId) -> Vec<String> {
    let state = manager.store.state();
    (alerts::unread_of(&state, Some(id)).into_iter())
        .map(|kept| alerts::shown_alert(&state, &kept).message)
        .filter(|message| message.contains("saved watches"))
        .collect()
}

/// Wait for a commit after which `found` finds something.
async fn after_commits<T>(manager: &Manager, found: impl AsyncFn() -> Option<T>) -> T {
    let mut commits = manager.store.watch_log();
    let waited = async {
        loop {
            commits.borrow_and_update();
            if let Some(found) = found().await {
                return found;
            }
            commits.changed().await.unwrap();
        }
    };
    guard("a look at the watches", waited).await
}

/// What `path` reaches for a watch of the space `owner`.
async fn found(manager: &Arc<Manager>, owner: &SpaceId, path: &str) -> Vec<Found> {
    let wanted = Wanted {
        path: Path::parse_all(path).unwrap().remove(0),
        members: Vec::new(),
    };
    let watched = Watched(manager.clone());
    let read = watched.entities().read(owner, vec![wanted], Vec::new());
    read.await.watches.remove(0).unwrap().found
}

async fn found_names(manager: &Arc<Manager>, owner: &SpaceId, path: &str) -> Vec<String> {
    let found = found(manager, owner, path).await;
    let mut names: Vec<String> = found.into_iter().filter_map(|found| found.name).collect();
    names.sort();
    names
}

async fn baseline(manager: &Arc<Manager>, id: &SpaceId) {
    after_commits(manager, async || listed(manager, id).await.members).await;
}

async fn first_told(manager: &Arc<Manager>, id: &SpaceId) -> String {
    after_commits(manager, async || told(manager, id).pop()).await
}

async fn rename(manager: &Manager, space: &Space, name: &str) {
    let selector = SpaceSelector::id(&space.id);
    (manager.spaces.rename_space(&selector, &name.into()))
        .await
        .unwrap();
}

async fn remove(manager: &Manager, space: &Space) {
    let selector = SpaceSelector::id(&space.id);
    let removed = (manager.spaces).remove_selected(
        manager,
        &selector,
        UnsavedWork::All,
        InspectionPolicy::GitOnly,
    );
    removed.await.unwrap();
}

#[tokio::test]
async fn a_done_space_catches_up_once_its_completion_is_undone() {
    let (_root, manager) = manager().await;
    configure(&manager, "[cleanup.done]\nenabled = false\n").await;
    let lead = space(&manager, "lead", None).await;
    let work = space(&manager, "work", Some(&lead.id)).await;
    let selector = SpaceSelector::id(&lead.id);

    let keeping = Keeping::of(&manager);
    save(&manager, &lead.id, "s").await;
    baseline(&manager, &lead.id).await;
    rename(&manager, &work, "first").await;
    let message = first_told(&manager, &lead.id).await;
    assert!(message.contains("renamed: first"), "{message}");

    let done =
        (manager.spaces).mark_space_done(&*manager, &selector, Done::default(), &Attacher::User);
    done.await.unwrap();
    assert_eq!(told(&manager, &lead.id), [""; 0]);
    rename(&manager, &work, "second").await;
    drop(keeping);
    let manager = reopen(&manager).await;
    let _keeping = Keeping::of(&manager);
    rename(&manager, &work, "third").await;
    assert_eq!(told(&manager, &lead.id), [""; 0]);

    let undone = (manager.spaces).undo_space_done(&*manager, &selector);
    undone.await.unwrap();
    let message = first_told(&manager, &lead.id).await;
    assert!(
        message.starts_with("What your saved watches saw"),
        "{message}"
    );
    for name in ["first", "second", "third"] {
        let line = format!("renamed: {name}");
        assert_eq!(message.matches(&line).count(), 1, "{message}");
    }
}

#[tokio::test]
async fn a_restored_space_catches_up_with_the_watches_its_removal_kept() {
    let (_root, manager) = manager().await;
    let lead = space(&manager, "lead", None).await;
    let work = space(&manager, "work", None).await;
    let selector = SpaceSelector::id(&lead.id);

    let _keeping = Keeping::of(&manager);
    save(&manager, &lead.id, "s").await;
    baseline(&manager, &lead.id).await;
    remove(&manager, &lead).await;
    rename(&manager, &work, "first").await;

    let restored = (manager.spaces).restore_space(&*manager, &selector, None, Caller::root());
    restored.await.unwrap();
    let message = first_told(&manager, &lead.id).await;
    assert!(
        message.starts_with("What your saved watches saw"),
        "{message}"
    );
    assert!(message.contains("renamed: first"), "{message}");
}

#[tokio::test]
async fn a_set_tells_of_the_spaces_that_come_to_it_and_leave_it() {
    let (_root, manager) = manager().await;
    configure(&manager, "[cleanup.done]\nenabled = false\n").await;
    let lead = space(&manager, "lead", None).await;
    let read = async || found(&manager, &lead.id, "s:done").await;
    assert!(read().await.is_empty());

    let work = space(&manager, "work", Some(&lead.id)).await;
    let selector = SpaceSelector::id(&work.id);
    let done =
        (manager.spaces).mark_space_done(&*manager, &selector, Done::default(), &Attacher::User);
    done.await.unwrap();
    let reading = read().await;
    let [found] = reading.as_slice() else {
        panic!("one space is done");
    };
    assert_eq!(
        found.identity,
        Identity::Space {
            id: work.id.clone()
        }
    );
    assert_eq!(found.name.as_deref(), Some("work"));
}

#[tokio::test]
async fn a_watch_follows_a_space_rather_than_its_number() {
    let (_root, manager) = manager().await;
    let work = space(&manager, "work", None).await;
    let watched = Watched(manager.clone());
    let number = Root::Space(work.number);
    let identity = watched.identify(number).await.unwrap();
    assert_eq!(
        identity,
        Identity::Space {
            id: work.id.clone()
        }
    );
    assert_eq!(watched.place(&identity).await, Place::At(number));

    let gone = Identity::Space {
        id: SpaceId::from("gone".to_owned()),
    };
    assert_eq!(watched.place(&gone).await, Place::Gone);
    let machine = watched.identify(Root::ThisMachine).await.unwrap();
    assert_eq!(watched.place(&machine).await, Place::At(Root::ThisMachine));
}

#[tokio::test]
async fn a_space_saves_no_watch_of_what_it_may_not_read() {
    let (_root, manager) = manager().await;
    let hidden = space(&manager, "hidden", None).await;
    configure(
        &manager,
        "[modes.chat.permissions]\nread_any_space = 'deny'\n",
    )
    .await;
    let lead = space(&manager, "lead", None).await;
    let caller = caller_in(&SpaceSelector::id(&lead.id));
    let path = Selector::from(Root::Space(hidden.number)).to_string();
    let method = WatchMethod::SaveWatches {
        space: Some(SpaceSelector::id(&lead.id)),
        paths: Path::parse_all(&path).unwrap(),
        on: WatchedChanges::default(),
    };
    let saved = super::super::requests::watches::handle(&manager, method, &caller).await;
    assert!(saved.is_err());
    let list = WatchMethod::ListWatches { space: None };
    assert!(sent(&manager, &lead.id, list).await.is_empty());
}

#[tokio::test]
async fn a_watch_loses_a_space_its_owner_may_no_longer_read() {
    let (_root, manager) = manager().await;
    let hidden = space(&manager, "hidden", None).await;
    let lead = space(&manager, "lead", None).await;
    let child = space(&manager, "child", Some(&lead.id)).await;
    let watched = Watched(manager.clone());
    let access = async || {
        let spaces = [&hidden, &child].map(|space| Identity::Space {
            id: space.id.clone(),
        });
        let read = watched
            .entities()
            .read(&lead.id, Vec::new(), spaces.to_vec());
        read.await
            .access
            .into_iter()
            .map(|(_, access)| access)
            .collect::<Vec<_>>()
    };
    assert_eq!(access().await, [Access::Reads, Access::Reads]);
    configure(
        &manager,
        "[modes.chat.permissions]\nread_any_space = 'deny'\n",
    )
    .await;
    assert_eq!(access().await, [Access::Refused, Access::Reads]);

    for space in [&hidden, &child] {
        remove(&manager, space).await;
    }
    assert_eq!(access().await, [Access::Refused, Access::Reads]);
}

#[tokio::test]
async fn a_watch_follows_the_turns_of_no_space_that_watches_wake() {
    let (_root, manager) = manager().await;
    let lead = space(&manager, "lead", None).await;
    let peer = space(&manager, "peer", None).await;
    space(&manager, "work", None).await;
    save(&manager, &lead.id, "s:-working").await;
    save(&manager, &peer.id, "s:-working").await;

    for owner in [&lead.id, &peer.id] {
        for path in ["s:-working", "s/state"] {
            assert_eq!(found_names(&manager, owner, path).await, ["work"], "{path}");
        }
    }
    // What a turn does not change by itself stays in sight.
    assert_eq!(found_names(&manager, &lead.id, "s").await, ["peer", "work"]);
    let user = SpaceId::root();
    let every = found_names(&manager, &user, "s:-working").await;
    assert_eq!(every, ["lead", "peer", "work"]);
}

#[tokio::test]
async fn a_watched_space_stays_in_its_set_once_it_watches_itself() {
    let (_root, manager) = manager().await;
    let lead = space(&manager, "lead", None).await;
    let work = space(&manager, "work", None).await;
    let _keeping = Keeping::of(&manager);
    save(&manager, &lead.id, "s:-working").await;
    baseline(&manager, &lead.id).await;
    let listing = async || listed(&manager, &lead.id).await.members;
    assert_eq!(listing().await, Some(1));

    save(&manager, &work.id, "s").await;
    rename(&manager, &work, "renamed").await;
    let other = space(&manager, "other", None).await;
    let message = first_told(&manager, &lead.id).await;
    assert!(message.contains("other"), "{message}");
    assert!(!message.contains("renamed"), "{message}");
    assert_eq!(listing().await, Some(2));
    drop(other);
}

#[tokio::test]
async fn a_watch_of_alerts_leaves_out_those_that_watches_send() {
    let (_root, manager) = manager().await;
    let lead = space(&manager, "lead", None).await;
    let recipients = [None, Some(lead.id.clone())];
    let to = recipients.clone();
    (manager.store)
        .write(move |tx| {
            for recipient in &to {
                for kind in [AlertKind::WatchChanged, AlertKind::Message] {
                    let alert = NewAlert::shoal(kind, About::default(), "news".into());
                    alerts::insert(tx, recipient.as_ref(), &alert, false)?;
                }
            }
            Ok(())
        })
        .await
        .unwrap();
    let state = manager.store.state();
    for recipient in recipients {
        let owner = recipient.unwrap_or_else(SpaceId::root);
        let found = found(&manager, &owner, "a").await;
        assert!(!found.is_empty());
        for found in found {
            let Identity::Alert { seq } = found.identity else {
                panic!("an alert");
            };
            let every = alerts::every(&state);
            let kept = every.into_iter().find(|kept| kept.seq == seq).unwrap();
            assert_eq!(kept.kind(), AlertKind::Message);
        }
    }
}

#[tokio::test]
async fn a_machine_reports_which_of_its_spaces_watch() {
    let (_root, manager) = manager().await;
    let lead = space(&manager, "lead", None).await;
    space(&manager, "work", None).await;
    save(&manager, &lead.id, "s").await;
    let facts = shoal_hub::daemon::Summaries::space_facts(&*manager, None).await;
    let mut watching: Vec<(String, bool)> = (facts.unwrap().into_iter())
        .map(|facts| (facts.space.name.to_string(), facts.watches))
        .collect();
    watching.sort();
    assert_eq!(watching, [("lead".into(), true), ("work".into(), false)]);
}

#[tokio::test]
async fn a_watch_of_a_lease_path_reads_the_lease_and_its_value() {
    let (root, manager) = manager().await;
    let workspace = workspace_beside_readers(&manager, root.path()).await;
    let watcher = space(&manager, "lead", None).await;
    let held = manager.spaces.space_by_id(&workspace.id).await.unwrap();
    let shown = shoal_selectors::Selector::Space(held.number);
    let selector = SpaceSelector::id(&workspace.id);
    let told = async |path: &str| {
        let path = format!("{shown}/{path}");
        let found = found(&manager, &watcher.id, &path).await;
        let [found] = <[Found; 1]>::try_from(found).ok().unwrap();
        found.facts.unwrap().summary()
    };
    assert_eq!(told("ports/web").await, "");
    assert_eq!(told("ports/web/number").await, "");

    let (request, root) = (PortRequest::default(), Caller::root());
    let acquired = (manager.leases)
        .acquire_port(&*manager, &selector, "web".into(), request, root)
        .await;
    acquired.unwrap();
    let reserved = manager.leases.reserved_ports(Some(&workspace.id));
    assert_eq!(told("ports/web").await, "ports/web held");
    let expected = format!("number {}", reserved[0].port);
    assert_eq!(told("ports/web/number").await, expected);

    (manager.leases)
        .release_port(&*manager, &selector, "web".into())
        .await
        .unwrap();
    assert_eq!(told("ports/web").await, "");
    assert_eq!(told("ports/web/number").await, "");
}
