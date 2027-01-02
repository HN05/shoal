use std::{collections::HashSet, path::Path};

use anyhow::{Result, bail};
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    hub::packages::{Departure, PackageStart, Retirement},
    model::{RemovedSpace, Space},
};

use crate::daemon::Packages;

pub(super) struct Continues(pub Option<std::sync::Arc<std::sync::Mutex<Vec<SpaceId>>>>);

/// Writes no package, so a send fails once it began.
pub(super) struct Unchanged(pub &'static str);

impl Packages for Unchanged {
    fn package_state<'a>(&'a self, _: &'a Space) -> BoxFuture<'a, Result<String>> {
        Box::pin(async { Ok(self.0.to_owned()) })
    }

    fn carried_preparations<'a>(
        &'a self,
        _: &'a [Space],
    ) -> BoxFuture<'a, Result<HashSet<SpaceId>>> {
        Box::pin(async { Ok(HashSet::new()) })
    }

    fn write_package<'a>(
        &'a self,
        space: &'a Space,
        _: &'a Path,
    ) -> BoxFuture<'a, Result<RemovedSpace>> {
        Box::pin(async move { bail!("the stand-in daemon packages no space {}", space.id) })
    }

    fn retire_space<'a>(
        &'a self,
        space: &'a Space,
        changed: bool,
    ) -> BoxFuture<'a, Result<shoal_protocol::hub::packages::Retirement>> {
        Absent.retire_space(space, changed)
    }

    fn discard_cut_off_pooled<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<()>> {
        Absent.discard_cut_off_pooled(id)
    }

    fn package_start<'a>(
        &'a self,
        space: &'a Space,
        packaged: &'a RemovedSpace,
    ) -> BoxFuture<'a, Result<PackageStart>> {
        Absent.package_start(space, packaged)
    }

    fn continue_handed_over<'a>(
        &'a self,
        id: &'a SpaceId,
        name: &'a str,
        departure: (Departure, bool),
    ) -> BoxFuture<'a, Result<()>> {
        Absent.continue_handed_over(id, name, departure)
    }
}

impl Packages for Continues {
    fn package_state<'a>(&'a self, space: &'a Space) -> BoxFuture<'a, Result<String>> {
        Absent.package_state(space)
    }

    fn carried_preparations<'a>(
        &'a self,
        _: &'a [Space],
    ) -> BoxFuture<'a, Result<HashSet<SpaceId>>> {
        Box::pin(async { Ok(HashSet::new()) })
    }

    fn write_package<'a>(
        &'a self,
        space: &'a Space,
        file: &'a Path,
    ) -> BoxFuture<'a, Result<RemovedSpace>> {
        Absent.write_package(space, file)
    }

    fn retire_space<'a>(
        &'a self,
        space: &'a Space,
        changed: bool,
    ) -> BoxFuture<'a, Result<Retirement>> {
        Absent.retire_space(space, changed)
    }

    fn discard_cut_off_pooled<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<()>> {
        Absent.discard_cut_off_pooled(id)
    }

    fn package_start<'a>(
        &'a self,
        space: &'a Space,
        packaged: &'a RemovedSpace,
    ) -> BoxFuture<'a, Result<PackageStart>> {
        Absent.package_start(space, packaged)
    }

    fn continue_handed_over<'a>(
        &'a self,
        id: &'a SpaceId,
        _: &'a str,
        _: (Departure, bool),
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let Some(continued) = &self.0 else {
                bail!("the stand-in daemon continues no spaces")
            };
            continued.lock().unwrap().push(id.clone());
            Ok(())
        })
    }
}

/// Spaces that a move under way takes.
pub(super) struct Moving;

impl Packages for Moving {
    fn package_state<'a>(&'a self, _: &'a Space) -> BoxFuture<'a, Result<String>> {
        Box::pin(async { Ok(String::new()) })
    }

    fn carried_preparations<'a>(
        &'a self,
        _: &'a [Space],
    ) -> BoxFuture<'a, Result<HashSet<SpaceId>>> {
        Box::pin(async { Ok(HashSet::new()) })
    }

    fn write_package<'a>(
        &'a self,
        space: &'a Space,
        file: &'a Path,
    ) -> BoxFuture<'a, Result<RemovedSpace>> {
        Absent.write_package(space, file)
    }

    fn retire_space<'a>(&'a self, _: &'a Space, _: bool) -> BoxFuture<'a, Result<Retirement>> {
        Box::pin(async { Ok(Retirement::AfterMove) })
    }

    fn discard_cut_off_pooled<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<()>> {
        Absent.discard_cut_off_pooled(id)
    }

    fn package_start<'a>(
        &'a self,
        space: &'a Space,
        packaged: &'a RemovedSpace,
    ) -> BoxFuture<'a, Result<PackageStart>> {
        Absent.package_start(space, packaged)
    }

    fn continue_handed_over<'a>(
        &'a self,
        id: &'a SpaceId,
        from: &'a str,
        how: (Departure, bool),
    ) -> BoxFuture<'a, Result<()>> {
        Absent.continue_handed_over(id, from, how)
    }
}
