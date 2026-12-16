//! Requests to other machines, for the tests.
use std::path::Path;
use std::sync::{Arc, Mutex};

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_ids::checkpoint_numbers::CheckpointNumber;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::hub::{Member, routing::Vouched};
use shoal_protocol::model::{Checkpoint, CheckpointCause, SentCheckpoint};
use shoal_protocol::protocol::{Body, Operation, RecoveryMethod};
use shoal_protocol::space_names::SpaceName;
use shoal_protocol::time::UnixTime;

use crate::daemon::{BelowElsewhere, Relay};
use crate::scope::Caller;

/// A machine in no hub, whose spaces have no children elsewhere.
pub(crate) struct Alone;

impl Relay for Alone {
    fn vouch<'a>(&'a self, caller: &'a Caller) -> BoxFuture<'a, Result<Vouched>> {
        Relay::vouch(&Absent, caller)
    }

    fn deliver_file<'a>(
        &'a self,
        machine: &'a Member,
        operation: Operation,
        caller: &'a Caller,
        file: &'a Path,
    ) -> BoxFuture<'a, Result<Body>> {
        Relay::deliver_file(&Absent, machine, operation, caller, file)
    }

    fn fetch_package<'a>(&'a self, id: &'a SpaceId, file: &'a Path) -> BoxFuture<'a, Result<()>> {
        Relay::fetch_package(&Absent, id, file)
    }

    fn tell_machine<'a>(
        &'a self,
        machine: &'a Member,
        operation: Operation,
    ) -> BoxFuture<'a, Result<()>> {
        Relay::tell_machine(&Absent, machine, operation)
    }

    fn files_stay_here(&self, elsewhere: &str) -> anyhow::Error {
        Relay::files_stay_here(&Absent, elsewhere)
    }

    fn never_sent(&self, error: &anyhow::Error) -> bool {
        Relay::never_sent(&Absent, error)
    }

    fn remove_children_elsewhere<'a>(
        &'a self,
        _: &'a SpaceId,
        _: BelowElsewhere<'a>,
    ) -> BoxFuture<'a, Result<Vec<SpaceName>>> {
        Box::pin(async { Ok(Default::default()) })
    }

    fn ask_machine<'a>(
        &'a self,
        machine: &'a Member,
        operation: Operation,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Body>> {
        Relay::ask_machine(&Absent, machine, operation, caller)
    }
}

/// The operations told to other machines, each with the machine's name.
pub(crate) type Told = Arc<Mutex<Vec<(String, Operation)>>>;

/// A relay that records what it tells other machines.
pub(crate) struct Telling(pub(crate) Told);

impl Relay for Telling {
    fn vouch<'a>(&'a self, caller: &'a Caller) -> BoxFuture<'a, Result<Vouched>> {
        Alone.vouch(caller)
    }

    fn deliver_file<'a>(
        &'a self,
        machine: &'a Member,
        operation: Operation,
        caller: &'a Caller,
        file: &'a Path,
    ) -> BoxFuture<'a, Result<Body>> {
        Alone.deliver_file(machine, operation, caller, file)
    }

    fn fetch_package<'a>(&'a self, id: &'a SpaceId, file: &'a Path) -> BoxFuture<'a, Result<()>> {
        Alone.fetch_package(id, file)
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
        Alone.files_stay_here(elsewhere)
    }

    fn never_sent(&self, error: &anyhow::Error) -> bool {
        Alone.never_sent(error)
    }

    fn remove_children_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
        below: BelowElsewhere<'a>,
    ) -> BoxFuture<'a, Result<Vec<SpaceName>>> {
        Alone.remove_children_elsewhere(id, below)
    }

    fn ask_machine<'a>(
        &'a self,
        machine: &'a Member,
        operation: Operation,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Body>> {
        Alone.ask_machine(machine, operation, caller)
    }
}

/// The checkpoints delivered to other machines, each with the machine's
/// name and the bundle's bytes.
pub(crate) type Delivered = Arc<Mutex<Vec<(String, SentCheckpoint, Vec<u8>)>>>;

/// A relay whose other machines keep each checkpoint delivered to them as
/// their checkpoint 7, and that records it.
pub(crate) struct KeepingCheckpoints(pub(crate) Delivered);

impl Relay for KeepingCheckpoints {
    fn vouch<'a>(&'a self, caller: &'a Caller) -> BoxFuture<'a, Result<Vouched>> {
        Alone.vouch(caller)
    }

    fn deliver_file<'a>(
        &'a self,
        machine: &'a Member,
        operation: Operation,
        caller: &'a Caller,
        file: &'a Path,
    ) -> BoxFuture<'a, Result<Body>> {
        let Operation::Recovery(RecoveryMethod::ReceiveCheckpoint { sent, .. }) = operation else {
            return Alone.deliver_file(machine, operation, caller, file);
        };
        Box::pin(async move {
            let bytes = std::fs::read(file)?;
            let kept = Checkpoint {
                worktree_id: WorktreeId::from("worktree elsewhere".to_owned()),
                repository_id: RepositoryId::from("repository elsewhere".to_owned()),
                number: CheckpointNumber::new(7),
                name: Some("From machine here".to_owned()),
                cause: CheckpointCause::Manual,
                branch: sent.branch.clone(),
                head: sent.head.clone(),
                commit: sent.commit.clone(),
                files_omitted: sent.files_omitted,
                created_at: UnixTime::from_seconds(0),
                expires_at: UnixTime::from_seconds(0),
            };
            let delivered = (machine.name.clone(), sent, bytes);
            self.0.lock().unwrap().push(delivered);
            Ok(Body::Checkpoint(kept))
        })
    }

    fn fetch_package<'a>(&'a self, id: &'a SpaceId, file: &'a Path) -> BoxFuture<'a, Result<()>> {
        Alone.fetch_package(id, file)
    }

    fn tell_machine<'a>(
        &'a self,
        machine: &'a Member,
        operation: Operation,
    ) -> BoxFuture<'a, Result<()>> {
        Alone.tell_machine(machine, operation)
    }

    fn files_stay_here(&self, elsewhere: &str) -> anyhow::Error {
        Alone.files_stay_here(elsewhere)
    }

    fn never_sent(&self, error: &anyhow::Error) -> bool {
        Alone.never_sent(error)
    }

    fn remove_children_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
        below: BelowElsewhere<'a>,
    ) -> BoxFuture<'a, Result<Vec<SpaceName>>> {
        Alone.remove_children_elsewhere(id, below)
    }

    fn ask_machine<'a>(
        &'a self,
        machine: &'a Member,
        operation: Operation,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Body>> {
        Alone.ask_machine(machine, operation, caller)
    }
}
