use crate::daemon::scope::Access;
use shoal_core::test_support::stalls::guard;
use shoal_protocol::references::WrittenIn;
use shoal_protocol::threads::ThreadOpening;
use std::{fs, path::Path, sync::Arc};

use crate::{
    daemon::{
        Manager,
        events::{EventItem, EventKind},
        notifications::AlertKind,
        scope::Caller,
        test_support::{assert_no_cleanup_outcome, chat, manager, repository},
        workspace_files::Attacher,
    },
    model::{Access as WorktreeAccess, LinkedItem, Relation, Workspace},
    protocol::RemovalMethod,
    state::WorkspaceState,
    test_support::{commit, git},
};
use shoal_protocol::{
    absorb::Absorb,
    assignments::Done,
    files::NewFile,
    space_names::SpaceSelector,
    threads::{NewPost, ThreadKind, ThreadNumber, ThreadState},
};

const ISSUE: &str = "https://github.com/owner/repo/issues/7";

/// A workspace `parent`, `worker` below it with a commit of its own, and
/// `leaf` below `worker`, built on its branch.
struct Tree {
    _temp: tempfile::TempDir,
    manager: Arc<Manager>,
    parent: Workspace,
    worker: Workspace,
    leaf: Workspace,
}

async fn tree() -> Tree {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let parent = manager
        .create_workspace(&repo.id, "parent".into(), None, None, None)
        .await
        .unwrap();
    let worker = child(&manager, &parent, "worker", None).await;
    let leaf = child(&manager, &worker, "leaf", Some("worker")).await;
    fs::write(worker.path.join("feature"), "feature\n").unwrap();
    commit(&worker.path, "feature");
    Tree {
        _temp: temp,
        manager,
        parent,
        worker,
        leaf,
    }
}

async fn child(manager: &Manager, parent: &Workspace, name: &str, base: Option<&str>) -> Workspace {
    let parent = SpaceSelector::id(&parent.id);
    let base = base.map(str::to_owned);
    (manager
        .spaces
        .create_child(manager, &parent, name.into(), base, Default::default()))
    .await
    .unwrap()
}

fn absorb(space: &Workspace) -> Absorb {
    Absorb {
        space: SpaceSelector::id(&space.id),
        into: None,
        force: false,
    }
}

async fn done(manager: &Manager, space: &shoal_ids::space_ids::SpaceId) {
    finish(manager, space, false).await;
}

async fn finish(manager: &Manager, space: &shoal_ids::space_ids::SpaceId, cleanup: bool) {
    let done = Done {
        cleanup,
        integrated: false,
        keep_demos: false,
        results: Vec::new(),
        summary: None,
    };
    manager
        .spaces
        .mark_space_done(manager, &SpaceSelector::id(space), done, &Attacher::User)
        .await
        .unwrap();
}

fn head(path: &Path) -> String {
    git(path, &["rev-parse", "HEAD"]).trim().to_owned()
}

fn status(path: &Path) -> String {
    git(path, &["status", "--porcelain"])
}

/// The space's access to the worktree of `workspace`, and whether it holds it.
async fn access_to(
    manager: &Manager,
    space: &shoal_ids::space_ids::SpaceId,
    workspace: &Workspace,
) -> Option<(WorktreeAccess, bool)> {
    let space = manager.spaces.space_by_id(space).await.unwrap();
    (space.accesses.iter())
        .find(|access| access.worktree.id == workspace.repository.worktree.id)
        .map(|access| (access.access, access.hold.is_some()))
}

/// The kinds of the events the space `id` recorded, oldest first.
async fn event_kinds(manager: &Manager, id: &shoal_ids::space_ids::SpaceId) -> Vec<EventKind> {
    let events = manager.space_events(None, 500).await.unwrap();
    (events.iter())
        .filter_map(|item| match item {
            EventItem::Event(event) if event.details.space_id == *id => Some(event.details.kind()),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn a_done_workspace_moves_its_worktree_and_records_to_its_parent_and_no_code() {
    let Tree {
        _temp,
        manager,
        parent,
        worker,
        leaf,
    } = tree().await;
    fs::write(worker.path.join("notes"), "unsaved notes\n").unwrap();
    fs::write(parent.path.join("draft"), "the parent's own draft\n").unwrap();
    let related = LinkedItem {
        url: ISSUE.parse().unwrap(),
        title: Some("Related issue".into()),
    };
    (manager
        .links
        .record_items(&worker.id, vec![(Relation::Related, related)]))
    .await
    .unwrap();
    let report = worker.path.join("report.md");
    fs::write(&report, "findings\n").unwrap();
    let attached = NewFile::from(report.clone());
    (manager.spaces.add_attached_files(
        &*manager,
        &SpaceSelector::id(&worker.id),
        vec![attached],
        &Attacher::User,
    ))
    .await
    .unwrap();
    fs::remove_file(&report).unwrap();
    done(&manager, &worker.id).await;
    let heads = (head(&parent.path), head(&worker.path));

    let absorbed = manager
        .spaces
        .absorb_space(&manager.daemon(), &absorb(&worker), Caller::root())
        .await
        .unwrap();

    assert_eq!(absorbed.into.id, parent.id);
    assert_eq!(absorbed.worktrees.len(), 1, "{:?}", absorbed.worktrees);
    assert_eq!(absorbed.files, ["report.md"]);
    let files = manager
        .spaces
        .attached_files(&SpaceSelector::id(&parent.id))
        .await
        .unwrap();
    assert_eq!(files.len(), 1);
    let id = parent.id.clone();
    let links = (manager.store)
        .write(move |db| shoal_links::linked::space_links(&db.state(), &id))
        .await
        .unwrap();
    assert_eq!(links.related.len(), 1);
    assert_eq!(absorbed.children.len(), 1);
    let leaf = manager.spaces.workspace_by_id(&leaf.id).await.unwrap();
    assert_eq!(
        leaf.parent.as_ref().map(|above| &above.id),
        Some(&parent.id)
    );
    drop(manager.gates.quiesce().await);
    assert!(manager.spaces.workspace_by_id(&worker.id).await.is_err());
    // The worktree outlives the space that worked there.
    assert_eq!((head(&parent.path), head(&worker.path)), heads);
    assert_eq!(status(&worker.path), "?? notes\n");
    assert_eq!(status(&parent.path), "?? draft\n");
    let access = access_to(&manager, &parent.id, &worker).await;
    assert_eq!(access, Some((WorktreeAccess::Write, true)));
    let taker = manager.spaces.workspace_by_id(&parent.id).await.unwrap();
    assert_eq!(taker.path, parent.path, "it works where it worked");
    let leaf = manager.spaces.workspace_by_id(&leaf.id).await.unwrap();
    let base = leaf.base_worktree.as_ref().map(|base| &base.worktree.id);
    assert_eq!(base, Some(&worker.repository.worktree.id));
    let worker_events = event_kinds(&manager, &worker.id).await;
    assert!(
        worker_events.contains(&EventKind::Absorbed),
        "{worker_events:?}"
    );
    assert!(
        worker_events.contains(&EventKind::Removed),
        "{worker_events:?}"
    );
    let parent_events = event_kinds(&manager, &parent.id).await;
    assert!(
        parent_events.contains(&EventKind::AbsorbedSpace),
        "{parent_events:?}"
    );
}

#[tokio::test]
async fn completion_cleanup_leaves_a_space_whose_absorb_is_under_way() {
    let Tree {
        _temp,
        manager,
        parent,
        worker,
        ..
    } = tree().await;
    let related = LinkedItem {
        url: "https://github.com/owner/repo/pull/8".parse().unwrap(),
        title: Some("Related PR".into()),
    };
    (manager
        .links
        .record_items(&worker.id, vec![(Relation::Related, related)]))
    .await
    .unwrap();
    finish(&manager, &worker.id, true).await;
    // The absorb links the PR to the parent after it moved the worktree and
    // before it removes the space.
    let relinking = (manager.spaces.claims)
        .space_items([&parent.id])
        .await
        .unwrap();
    let request = absorb(&worker);
    let daemon = manager.daemon();
    let absorbing = manager
        .spaces
        .absorb_space(&daemon, &request, Caller::root());
    tokio::pin!(absorbing);
    tokio::select! {
        ended = &mut absorbing => panic!("the absorb did not wait to relink: {ended:?}"),
        () = guard("the relink's wait", manager.spaces.claims.refused.notified()) => {}
    }
    let access = access_to(&manager, &parent.id, &worker).await;
    assert_eq!(access, Some((WorktreeAccess::Write, true)));

    guard("the sweep", manager.spaces.sweep_completed(&*manager))
        .await
        .unwrap();

    assert!(manager.spaces.workspace_by_id(&worker.id).await.is_ok());
    assert_no_cleanup_outcome(&manager).await;
    drop(relinking);
    let absorbed = guard("the absorb", absorbing).await.unwrap();
    assert_eq!(absorbed.links.related.len(), 1);
    drop(manager.gates.quiesce().await);
    assert!(manager.spaces.workspace_by_id(&worker.id).await.is_err());
    assert_eq!(status(&worker.path), "");
}

#[tokio::test]
async fn a_forced_absorb_takes_the_open_threads_of_a_space_that_is_not_done() {
    let Tree {
        _temp,
        manager,
        parent,
        worker,
        ..
    } = tree().await;
    let screenshot = worker.path.join("choices.png");
    fs::write(&screenshot, "png").unwrap();
    let caller = crate::daemon::test_support::caller_in(&SpaceSelector::id(&worker.id));
    let thread = manager
        .coordination
        .open_thread(
            &*manager,
            &caller,
            ThreadOpening::named("Which database?"),
            Some(ThreadKind::Question),
            None,
            &WrittenIn::HERE,
        )
        .await
        .unwrap();
    let post = NewPost {
        text: "Which database?".into(),
        ..NewPost::default()
    };
    let attached = vec![NewFile::from(screenshot)];
    let number = ThreadNumber::Full(thread.number);
    (manager.coordination.post_to_thread(
        &*manager,
        &caller,
        number,
        post,
        attached,
        Vec::new(),
        Vec::new(),
        &WrittenIn::HERE,
    ))
    .await
    .unwrap();
    let parent_head = head(&parent.path);

    let refused = manager
        .spaces
        .absorb_space(&manager.daemon(), &absorb(&worker), Caller::root())
        .await;
    let error = format!("{:#}", refused.unwrap_err());
    assert!(error.contains("not done"), "{error}");
    assert_eq!(head(&parent.path), parent_head);

    let request = Absorb {
        force: true,
        ..absorb(&worker)
    };
    let absorbed = manager
        .spaces
        .absorb_space(&manager.daemon(), &request, Caller::root())
        .await
        .unwrap();

    assert_eq!(absorbed.threads.len(), 1);
    let listing = manager
        .coordination
        .threads(
            &*manager,
            Caller::root(),
            Some(&SpaceSelector::id(&parent.id)),
            ThreadState::Open,
            false,
        )
        .await
        .unwrap();
    assert_eq!(listing.threads.len(), 1);
    // The absorbing space opened it from now on.
    assert_eq!(listing.threads[0].opener_id(), Some(&parent.id));
    let files = manager
        .spaces
        .attached_files(&SpaceSelector::id(&parent.id))
        .await
        .unwrap();
    // Its holder hears of its new number.
    let notifications = manager.notifications.list(true, 50).await.unwrap();
    let moved: Vec<_> = (notifications.iter())
        .filter(|notification| notification.kind == AlertKind::ThreadResolved)
        .collect();
    assert_eq!(moved.len(), 1, "{moved:?}");
    let number = listing.threads[0].number.thread().to_string();
    assert!(moved[0].message.contains(&number), "{}", moved[0].message);
    let sent: Vec<_> = listing.threads[0].posts[0]
        .files
        .iter()
        .map(|file| file.id)
        .collect();
    assert_eq!(sent, files.iter().map(|file| file.id).collect::<Vec<_>>());
    assert_eq!(head(&parent.path), parent_head);
}

#[tokio::test]
async fn refusals_fire_before_anything_changes() {
    let Tree {
        _temp,
        manager,
        parent,
        worker,
        leaf,
    } = tree().await;
    done(&manager, &worker.id).await;
    let into = |space: &Workspace| Absorb {
        into: Some(SpaceSelector::id(&space.id)),
        ..absorb(&worker)
    };
    let below = manager
        .spaces
        .absorb_space(&manager.daemon(), &into(&leaf), Caller::root())
        .await
        .unwrap_err();
    assert!(format!("{below:#}").contains("--into"), "{below:#}");

    // Another lifecycle operation under way in the target.
    let reserved = (manager
        .spaces
        .reserve_lifecycle(&worker.id, WorkspaceState::Stopping))
    .await
    .unwrap();
    let busy = manager
        .spaces
        .absorb_space(&manager.daemon(), &absorb(&worker), Caller::root())
        .await;
    assert!(busy.is_err());
    (manager.spaces.release_lifecycle(reserved, None))
        .await
        .unwrap();

    let leaf = manager.spaces.workspace_by_id(&leaf.id).await.unwrap();
    assert_eq!(leaf.parent.map(|above| above.id), Some(worker.id.clone()));
    assert_eq!(access_to(&manager, &parent.id, &worker).await, None);
}

#[tokio::test]
async fn a_scoped_caller_absorbs_only_the_spaces_below_its_own() {
    let Tree {
        _temp,
        manager,
        parent,
        worker,
        leaf,
    } = tree().await;
    let scoped = Caller {
        space_id: worker.id.clone(),
        execution: None,
        granted: None,
        access: Access::Full,
        vouched: None,
        device: None,
    };
    (manager.agents.executions())
        .issue_scope("scope".into(), scoped)
        .await;
    for (target, allowed) in [(&leaf, true), (&worker, false), (&parent, false)] {
        let mut method = RemovalMethod::AbsorbSpace(Box::new(absorb(target)));
        let authorized =
            crate::daemon::scope::authorize(&manager, Some(&"scope".into()), &mut method).await;
        assert_eq!(authorized.is_ok(), allowed, "{}", target.name);
    }
}

#[tokio::test]
async fn a_chat_of_another_repository_takes_a_worktree_with_its_unsaved_work() {
    let Tree {
        _temp,
        manager,
        parent,
        ..
    } = tree().await;
    let detached = manager
        .spaces
        .create_commit_workspace(
            &*manager,
            parent.repository_id().into(),
            (parent.id.clone(), Caller::root()),
            shoal_protocol::protocol::CommitStart::Revision(None),
            Default::default(),
        )
        .await
        .unwrap();
    fs::write(detached.path.join("probe"), "probe\n").unwrap();
    commit(&detached.path, "probe");
    fs::write(detached.path.join("notes"), "unsaved\n").unwrap();
    let before = head(&detached.path);
    let other = repository(_temp.path(), "other");
    let other = (manager.repositories)
        .register(other.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let chat = chat(&manager, "coordinator", "chat", Some(&other), None).await;
    let request = Absorb {
        into: Some(SpaceSelector::id(&chat.id)),
        force: true,
        ..absorb(&detached)
    };

    manager
        .spaces
        .absorb_space(&manager.daemon(), &request, Caller::root())
        .await
        .unwrap();

    drop(manager.gates.quiesce().await);
    assert!(manager.spaces.workspace_by_id(&detached.id).await.is_err());
    let access = access_to(&manager, &chat.id, &detached).await;
    assert_eq!(access, Some((WorktreeAccess::Write, true)));
    assert_eq!(head(&detached.path), before);
    assert_eq!(status(&detached.path), "?? notes\n");
    let chat = manager.spaces.space_by_id(&chat.id).await.unwrap();
    assert!(chat.worktree().is_none(), "it does not work there");
}

#[tokio::test]
async fn a_reader_of_the_absorbed_worktree_keeps_reading_it() {
    let Tree {
        _temp,
        manager,
        worker,
        ..
    } = tree().await;
    let reader = manager
        .start_reader(
            &SpaceSelector::id(&worker.id),
            "reader".into(),
            "claude".into(),
            None,
        )
        .await
        .unwrap();
    done(&manager, &worker.id).await;

    manager
        .spaces
        .absorb_space(&manager.daemon(), &absorb(&worker), Caller::root())
        .await
        .unwrap();

    drop(manager.gates.quiesce().await);
    let access = access_to(&manager, &reader.id, &worker).await;
    assert_eq!(access.map(|(access, _)| access), Some(WorktreeAccess::Read));
}

#[tokio::test]
async fn a_workspace_stacked_on_the_absorbed_branch_stays_there() {
    let Tree {
        _temp,
        manager,
        parent,
        worker,
        ..
    } = tree().await;
    // A sibling, not below it, built on its branch.
    let sibling = child(&manager, &parent, "sibling", Some("worker")).await;
    done(&manager, &worker.id).await;

    manager
        .spaces
        .absorb_space(&manager.daemon(), &absorb(&worker), Caller::root())
        .await
        .unwrap();

    let sibling = manager.spaces.workspace_by_id(&sibling.id).await.unwrap();
    let base = sibling.base_worktree.as_ref().map(|base| &base.worktree.id);
    assert_eq!(base, Some(&worker.repository.worktree.id));
    assert_eq!(
        sibling.parent.as_ref().map(|above| &above.id),
        Some(&parent.id)
    );
}
