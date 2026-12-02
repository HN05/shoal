//! A heavy start that no machine of the hub starts now waits in the hub's
//! pool: this machine records its space behind a `placement` blocker, and
//! the hub keeps the start as another machine would run it, until a machine
//! claims it. See `docs/design/hub.md#the-pool`.
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::Result;
use shoal_protocol::hub::pool::{PooledTask, PooledWork};
use shoal_protocol::launches::{Carried, Launch, Pooled, PooledRole, PooledSpace};
use shoal_protocol::protocol::Launched;
use shoal_schedule::placement::snapshot::Request;

use crate::{git::clone_base, log, scope::Caller};

/// A start that waits in the pool: the launch as the machine that claims it
/// runs it, and its profile as placement reads it.
pub(super) struct PoolPlan {
    launch: Launch,
    request: Request,
}

/// Whether a start may wait unplaced: one that skips the queue goes to its
/// machine at once, and so does a copy or a fork, whose files and session
/// only this machine has. Its destination already kept the starts that need
/// this machine here.
pub fn poolable(launch: &Launch) -> bool {
    !launch.now && launch.copy.is_none() && launch.fork.is_none()
}

impl Spaces {
    /// The plan of `launch`, which placement found no machine to start now,
    /// once this machine records it waiting; none where another machine
    /// could not start it from what the hub keeps, as for a base only this
    /// machine has, so it goes where placement put it.
    pub(super) async fn pool_plan(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        request: Request,
        caller: &Caller,
    ) -> Result<Option<PoolPlan>> {
        if !poolable(launch) {
            return Ok(None);
        }
        let mut carried = launch.clone();
        self.forwarded_spaces(daemon, &mut carried, caller).await?;
        let Some(repository) = self.found_repository(daemon, &carried, caller).await? else {
            return Ok(None);
        };
        let origin = crate::repository::remote_url_from_source(&repository.source).await?;
        let Some(origin) = origin else {
            return Ok(None);
        };
        let mut base_branch = None;
        if let Some(base) = &carried.base {
            let Some(found) = clone_base::for_clone(&repository.path, base).await? else {
                return Ok(None);
            };
            (carried.base, base_branch) = (Some(found.base), Some(found.branch));
        }
        super::elsewhere::unname_repository(&mut carried);
        // The claimer starts its agent detached.
        carried.here = false;
        carried.forwarded = Some(Carried {
            origin: Some(origin),
            base_branch,
            ..Carried::default()
        });
        Ok(Some(PoolPlan {
            launch: carried,
            request,
        }))
    }

    /// Keep the start of `plan`, which `launched` recorded here waiting, in
    /// the hub's pool for `caller`, which `launched` then reports. Where the
    /// call never reached the hub, the start goes on here, as with no hub,
    /// and says why. Where the hub may have kept it, the start waits, and
    /// goes on here once the pool turns out not to list it.
    pub(super) async fn pool_recorded(
        &self,
        daemon: &dyn Daemon,
        plan: Box<PoolPlan>,
        launched: &mut Launched,
        caller: &Caller,
    ) {
        let space = &launched.space;
        let PoolPlan { launch, request } = *plan;
        let pooled = async {
            let mut launch = launch;
            launch.pooled = Some(Pooled {
                space: Some(PooledSpace {
                    id: space.id.clone(),
                    number: space.number,
                }),
                role: PooledRole::Claimed,
            });
            let task = PooledTask {
                space: space.id.clone(),
                number: space.number,
                name: space.name.clone(),
                request,
                pinned: None,
                priority: launch.priority,
                queued_at: crate::time::UnixTime::now(),
                work: PooledWork::Start {
                    launch: Box::new(launch),
                    caller: daemon.relay().vouch(caller).await?,
                },
            };
            daemon.machines().pool_task(task).await
        };
        let error = match pooled.await {
            Ok(()) => {
                launched.unplaced = true;
                return;
            }
            Err(error) => error,
        };
        if !daemon.relay().never_sent(&error) {
            let warning = format!(
                "the hub did not confirm it keeps the start for a machine to claim, so it starts on this machine unless the hub lists it within a minute: {error:#}"
            );
            log!("{warning}");
            launched.unplaced = true;
            return launched.warnings.push(warning);
        }
        launched.placement = None;
        let warning = format!(
            "the hub did not keep the start for a machine to claim, so it starts on this machine: {error:#}"
        );
        log!("{warning}");
        launched.warnings.push(warning);
        if let Err(error) = daemon.queue().start_unplaced(&space.id).await {
            log!("space {} still waits for a machine: {error:#}", space.id);
        }
    }
}

/// The role of a launch this machine records waiting in the pool.
pub(super) fn waiting() -> Pooled {
    Pooled {
        space: None,
        role: PooledRole::Waits,
    }
}

#[cfg(test)]
mod tests;
