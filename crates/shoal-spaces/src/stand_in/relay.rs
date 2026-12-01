//! Requests to other machines, for the tests on a machine in no hub.
use std::path::Path;

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::hub::{Member, routing::Vouched};
use shoal_protocol::protocol::{Body, Operation};
use shoal_protocol::space_names::SpaceName;

use crate::daemon::{BelowElsewhere, Relay};
use crate::scope::Caller;

/// A machine in no hub, whose spaces have no children elsewhere.
pub(crate) struct Alone;

impl Relay for Alone {
    fn vouch<'a>(&'a self, caller: Option<&'a Caller>) -> BoxFuture<'a, Result<Vouched>> {
        Relay::vouch(&Absent, caller)
    }

    fn deliver_file<'a>(
        &'a self,
        machine: &'a Member,
        operation: Operation,
        caller: Option<&'a Caller>,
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
        caller: Option<&'a Caller>,
    ) -> BoxFuture<'a, Result<Body>> {
        Relay::ask_machine(&Absent, machine, operation, caller)
    }
}
