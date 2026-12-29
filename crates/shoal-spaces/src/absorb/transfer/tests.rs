use shoal_core::test_support::repository;
use shoal_protocol::space_names::SpaceSelector;

use super::*;
use crate::model::Workspace;
use crate::stand_in::Fixture;
use crate::state::WorkspaceState;

fn hold(reason: &str) -> Option<WorktreeHold> {
    Some(WorktreeHold {
        reason: Some(reason.into()),
    })
}

#[test]
fn the_absorbing_space_keeps_the_wider_access_and_either_hold() {
    use Access::{Read, Write};
    let cases = [
        (None, (Read, None), (Read, None)),
        (None, (Write, hold("theirs")), (Write, hold("theirs"))),
        (Some((Read, None)), (Read, None), (Read, None)),
        (Some((Read, None)), (Write, None), (Write, None)),
        (
            Some((Write, None)),
            (Read, hold("theirs")),
            (Write, hold("theirs")),
        ),
        (
            Some((Read, hold("own"))),
            (Write, hold("theirs")),
            (Write, hold("own")),
        ),
    ];
    for (own, given, expected) in cases {
        let shown = format!("{own:?} and {given:?}");
        assert_eq!(joined(own, given), expected, "{shown}");
    }
}

struct Tree {
    manager: Fixture,
    parent: Workspace,
    worker: Workspace,
    leaf: Workspace,
}

impl Tree {
    async fn new() -> Self {
        let manager = Fixture::new().await;
        let checkout = repository(manager.root.path(), "repo");
        let repo = manager
            .register_repository(checkout.to_str().unwrap().into(), None, None)
            .await
            .unwrap();
        let parent = manager
            .create_workspace(&repo.id, "parent".into(), None, None, None)
            .await
            .unwrap();
        let worker = child(&manager, &parent, "worker").await;
        let leaf = child(&manager, &worker, "leaf").await;
        Self {
            manager,
            parent,
            worker,
            leaf,
        }
    }

    async fn transfer(&self, forced: bool) -> Result<Transferred> {
        let parties = Parties {
            target: self.manager.spaces.space_by_id(&self.worker.id).await?,
            into: self.manager.spaces.space_by_id(&self.parent.id).await?,
            forced,
        };
        self.manager.spaces.transfer(&parties).await
    }

    fn parents_access(&self) -> Option<Access> {
        let state = self.manager.spaces.store.state();
        records::access(&state, &self.parent.id, &self.worker.repository.worktree.id)
    }

    async fn leafs_parent(&self) -> SpaceId {
        let leaf = self.manager.spaces.space_by_id(&self.leaf.id).await;
        leaf.unwrap().parent.unwrap().id
    }

    async fn assert_unchanged(&self) {
        assert_eq!(self.parents_access(), None);
        assert_eq!(self.leafs_parent().await, self.worker.id);
    }
}

async fn child(manager: &Fixture, parent: &Workspace, name: &str) -> Workspace {
    let parent = SpaceSelector::id(&parent.id);
    (manager
        .spaces
        .create_child(&**manager, &parent, name.into(), None, Default::default()))
    .await
    .unwrap()
}

#[tokio::test]
async fn accesses_and_children_move_together() {
    let tree = Tree::new().await;

    let moved = tree.transfer(true).await.unwrap();

    let [worktree] = &moved.worktrees[..] else {
        panic!("{:?}", moved.worktrees)
    };
    assert_eq!(worktree.worktree.id, tree.worker.repository.worktree.id);
    assert_eq!(worktree.access, Access::Write);
    assert!(worktree.hold.is_some());
    assert_eq!(tree.parents_access(), Some(Access::Write));
    let children: Vec<&SpaceId> = moved.children.iter().map(|child| &child.id).collect();
    assert_eq!(children, [&tree.leaf.id]);
    assert_eq!(tree.leafs_parent().await, tree.parent.id);
    let removals = &tree.manager.spaces.space_removals;
    assert!(removals.removes(&tree.worker.id));
    drop(moved);
    assert!(!removals.reserved(&tree.worker.id));
}

#[tokio::test]
async fn a_refused_transfer_changes_nothing() {
    let tree = Tree::new().await;
    let spaces = &tree.manager.spaces;

    let undone = tree.transfer(false).await.err().unwrap();
    assert!(undone.to_string().contains("not done"), "{undone:#}");
    tree.assert_unchanged().await;

    let stopping = WorkspaceState::Stopping;
    let reserved = spaces.reserve_lifecycle(&tree.worker.id, stopping).await;
    let busy = tree.transfer(true).await.err().unwrap();
    assert!(busy.to_string().contains("stopping"), "{busy:#}");
    tree.assert_unchanged().await;
    (spaces.release_lifecycle(reserved.unwrap(), None))
        .await
        .unwrap();

    // Found by the child's move, after the accesses were granted.
    let removal = spaces.space_removals.reserve(&tree.leaf.id).unwrap();
    let held = tree.transfer(true).await.err().unwrap();
    assert!(held.to_string().contains("removal"), "{held:#}");
    tree.assert_unchanged().await;
    drop(removal);
    tree.transfer(true).await.unwrap();
}

/// Only accepted parties stop the absorbed space's agent, so what the transfer
/// would refuse has to refuse them.
#[tokio::test]
async fn a_forced_absorb_is_refused_before_its_agent_stops() {
    let tree = Tree::new().await;
    let (manager, spaces) = (&tree.manager, &tree.manager.spaces);
    let (worker, leafs) = (tree.worker.id.clone(), &tree.leaf.repository.worktree.id);
    let held = leafs.clone();
    (spaces.store)
        .write(move |tx| {
            records::grant(tx, &worker, &held, Access::Write, None);
            Ok(())
        })
        .await
        .unwrap();
    let request = shoal_protocol::absorb::Absorb {
        space: SpaceSelector::id(&tree.worker.id),
        into: Some(SpaceSelector::id(&tree.parent.id)),
        force: true,
    };
    let refusal = async || {
        let parties = spaces.absorb_parties(&**manager, &request, crate::scope::Caller::root());
        parties.await.err().map(|error| format!("{error:#}"))
    };

    let stopping = WorkspaceState::Stopping;
    let reserved = spaces.reserve_lifecycle(&tree.leaf.id, stopping).await;
    let busy = refusal().await.unwrap();
    assert!(busy.contains("stopping"), "{busy}");
    (spaces.release_lifecycle(reserved.unwrap(), None))
        .await
        .unwrap();

    for id in [&tree.parent.id, &tree.leaf.id] {
        let removal = spaces.space_removals.reserve(id).unwrap();
        let held = refusal().await.unwrap();
        assert!(held.contains("removal"), "{held}");
        drop(removal);
    }
    assert_eq!(refusal().await, None);
}
