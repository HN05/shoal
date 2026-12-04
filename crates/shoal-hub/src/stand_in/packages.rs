//! Packages this machine continues none of.
use std::path::Path;

use anyhow::{Result, bail};
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    hub::packages::Departure,
    model::{RemovedSpace, Space},
};
use shoal_schedule::placement::snapshot::Request;

use crate::daemon::Packages;

/// A machine that cannot continue a space handed over to it.
pub(super) struct ContinuesNone;

impl Packages for ContinuesNone {
    fn package_state<'a>(&'a self, space: &'a Space) -> BoxFuture<'a, Result<String>> {
        Absent.package_state(space)
    }

    fn write_package<'a>(
        &'a self,
        space: &'a Space,
        file: &'a Path,
    ) -> BoxFuture<'a, Result<RemovedSpace>> {
        Absent.write_package(space, file)
    }

    fn retire_space<'a>(&'a self, space: &'a Space) -> BoxFuture<'a, Result<String>> {
        Absent.retire_space(space)
    }

    fn discard_cut_off_pooled<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<()>> {
        Absent.discard_cut_off_pooled(id)
    }

    fn package_start<'a>(
        &'a self,
        space: &'a Space,
        packaged: &'a RemovedSpace,
    ) -> BoxFuture<'a, Result<Request>> {
        Absent.package_start(space, packaged)
    }

    fn continue_handed_over<'a>(
        &'a self,
        _: &'a SpaceId,
        _: &'a str,
        _: (Departure, bool),
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { bail!("the stand-in daemon continues no spaces") })
    }
}
