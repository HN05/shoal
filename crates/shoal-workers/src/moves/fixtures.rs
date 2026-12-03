//! What the move tests share.
use anyhow::Result;

use super::Steps;
use crate::{client::connection::CommandPaths, protocol::operations::Step};
use shoal_core::transfer::{Carrying, MoveDestination, MovePhase, MoveRecord};
use shoal_daemon::test_daemon::TestDaemon;
use shoal_protocol::removal::UnsavedWork;

/// Run the test helper `name` in a process of its own, without the
/// runner's Shoal variables, which would reach the daemon in its scope.
pub(super) async fn isolated(name: &str) {
    let root = tempfile::tempdir().unwrap();
    let output = (crate::test_support::isolated_test(root.path(), name).output())
        .await
        .unwrap();
    let printed = crate::test_support::printed(&output);
    assert!(output.status.success(), "{printed}");
}

/// Whether this process is a helper [`isolated`] runs.
pub(super) fn helper() -> bool {
    std::env::var_os("SHOAL_TEST_HELPER").is_some()
}

/// Steps no one follows, of the move the daemon's operation of this ID
/// runs.
pub(super) struct Unfollowed(pub(super) String);

impl Unfollowed {
    /// Of a move of the space `id`, which `daemon` counts as its worker's.
    pub(super) fn of(daemon: &TestDaemon, id: &shoal_ids::space_ids::SpaceId) -> Self {
        Self(shoal_daemon::test_daemon::move_worker(&daemon.manager, id))
    }
}

impl Steps for Unfollowed {
    async fn reached(&self, _step: Step) {}

    fn ensure_running(&self) -> Result<()> {
        Ok(())
    }

    fn worker(&self) -> &str {
        &self.0
    }
}

/// A daemon with a workspace whose move to `destination` wrote its package
/// and was recorded in `phase`, as its worker left it, with the paths that
/// reach the daemon.
pub(super) async fn left_move(
    daemon: &TestDaemon,
    destination: impl FnOnce(&std::path::Path) -> MoveDestination,
) -> (CommandPaths, MoveRecord, std::path::PathBuf) {
    let workspace = daemon.workspace("moving").await;
    let paths = CommandPaths::new(daemon.manager.paths.clone(), None);
    let destination = destination(&daemon.manager.paths.home);
    let (unsaved, carrying) = (UnsavedWork::default(), Carrying::Subtree);
    let ticket = shoal_ids::move_tickets::MoveTicket::generate();
    let packing = (destination.clone(), ticket.clone());
    shoal_daemon::test_daemon::export_moving(&daemon.manager, &workspace.id, packing).await;
    let phase = match destination {
        MoveDestination::Ssh(_)
        | MoveDestination::Machine(_)
        | MoveDestination::Client { .. }
        | MoveDestination::Held => MovePhase::Delivering,
        _ => MovePhase::Delivered,
    };
    let record = MoveRecord {
        space: workspace.id.clone(),
        destination,
        ticket,
        carrying,
        unsaved,
        phase,
        checkpoints: Default::default(),
        saved_before: Default::default(),
    };
    (paths, record, workspace.path.clone())
}
