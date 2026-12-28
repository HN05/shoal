use std::sync::Arc;

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::notifications::Coordinators;
use shoal_forge::ci::runner::JobCommand;
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_runner::daemon::{
    Agents, Assignments, Blockers, Daemon, Executions, Hub, JobContainers, JobPlace, JobWrapper,
    Launches, Leases, Links, Messages, Permissions, Queue, Repositories, ReviewRequests, Settings,
    Spaces, Stops, Usage, Workspaces,
};

use super::{LAUNCHED, admit_and_claim, alerts, fixture, job, runner_exits, the_admitted_job};
use crate::daemon::{Manager, notifications::AlertKind};

/// The daemon, except that whether one space's job runs cannot be told, as
/// when a dead mount keeps its processes from stopping.
struct Stuck {
    manager: Arc<Manager>,
    space: SpaceId,
}

impl Stuck {
    fn daemon(&self) -> &dyn Daemon {
        &*self.manager
    }
}

impl Executions for Stuck {
    fn job_execution_runs<'a>(
        &'a self,
        place: &'a JobPlace,
        id: &'a ExecutionId,
    ) -> BoxFuture<'a, Result<bool>> {
        if place.space == self.space {
            return Box::pin(async { anyhow::bail!("its processes did not stop") });
        }
        self.daemon().executions().job_execution_runs(place, id)
    }

    fn space_execution<'a>(
        &'a self,
        id: &'a SpaceId,
    ) -> BoxFuture<'a, Result<Option<ExecutionId>>> {
        self.daemon().executions().space_execution(id)
    }

    fn execution_recorded<'a>(&'a self, id: &'a ExecutionId) -> BoxFuture<'a, Result<bool>> {
        self.daemon().executions().execution_recorded(id)
    }

    fn space_has_executions<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<bool>> {
        self.daemon().executions().space_has_executions(id)
    }

    fn launch_job_command<'a>(
        &'a self,
        place: &'a JobPlace,
        wrapper: JobWrapper,
        command: JobCommand,
    ) -> BoxFuture<'a, Result<ExecutionId>> {
        (self.daemon().executions()).launch_job_command(place, wrapper, command)
    }
}

impl Daemon for Stuck {
    fn repositories(&self) -> &dyn Repositories {
        self.daemon().repositories()
    }

    fn settings(&self) -> &dyn Settings {
        self.daemon().settings()
    }

    fn queue(&self) -> &dyn Queue {
        self.daemon().queue()
    }

    fn agents(&self) -> &dyn Agents {
        self.daemon().agents()
    }

    fn messages(&self) -> &dyn Messages {
        self.daemon().messages()
    }

    fn launches(self: Arc<Self>) -> Arc<dyn Launches> {
        let daemon: Arc<dyn Daemon> = self.manager.clone();
        daemon.launches()
    }

    fn review_requests(self: Arc<Self>) -> Arc<dyn ReviewRequests> {
        let daemon: Arc<dyn Daemon> = self.manager.clone();
        daemon.review_requests()
    }

    fn permissions(&self) -> &dyn Permissions {
        self.daemon().permissions()
    }

    fn spaces(&self) -> &dyn Spaces {
        self.daemon().spaces()
    }

    fn assignments(&self) -> &dyn Assignments {
        self.daemon().assignments()
    }

    fn blockers(&self) -> &dyn Blockers {
        self.daemon().blockers()
    }

    fn usage(&self) -> &dyn Usage {
        self.daemon().usage()
    }

    fn executions(&self) -> &dyn Executions {
        self
    }

    fn stops(&self) -> &dyn Stops {
        self.daemon().stops()
    }

    fn workspaces(&self) -> &dyn Workspaces {
        self.daemon().workspaces()
    }

    fn leases(&self) -> &dyn Leases {
        self.daemon().leases()
    }

    fn job_containers(&self) -> &dyn JobContainers {
        self.daemon().job_containers()
    }

    fn hub(&self) -> &dyn Hub {
        self.daemon().hub()
    }

    fn links(&self) -> &dyn Links {
        self.daemon().links()
    }

    fn coordinators(&self) -> &dyn Coordinators {
        self.daemon().coordinators()
    }
}

/// A job whose end cannot be read keeps its claim and its slot, and each
/// pass still ends the other jobs and claims those admission admitted.
#[tokio::test]
async fn a_job_that_cannot_end_holds_back_no_other_job_and_is_told_once() {
    let fixture = fixture(vec![job("h1", 4, 1)], "").await;
    let manager = &fixture.manager;
    admit_and_claim(manager).await;
    fixture.waiting.lock().unwrap().push(job("h2", 5, 1));
    admit_and_claim(manager).await;
    let claimed = manager.runner.claimed_jobs().await.unwrap();
    let [stuck, ended] = &claimed[..] else {
        panic!("{claimed:?}");
    };
    runner_exits(manager, &stuck.space_id).await;
    runner_exits(manager, &ended.space_id).await;
    fixture.waiting.lock().unwrap().push(job("h3", 7, 1));
    let daemon: Arc<dyn Daemon> = Arc::new(Stuck {
        manager: manager.clone(),
        space: stuck.space_id.clone(),
    });
    let claimed_ids = || async {
        let claimed = manager.runner.claimed_jobs().await.unwrap();
        claimed.into_iter().map(|job| job.id).collect::<Vec<_>>()
    };

    shoal_runner::jobs::pass(&manager.runner, &daemon).await;
    assert_eq!(claimed_ids().await, std::slice::from_ref(&stuck.id));
    let waiting = the_admitted_job(manager).await;
    shoal_runner::jobs::pass(&manager.runner, &daemon).await;
    drop(manager.gates.quiesce().await);

    let ids = claimed_ids().await;
    assert_eq!(ids, [stuck.id.clone(), waiting.id.clone()]);
    let told = alerts(manager, AlertKind::RunnerFailed).await;
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains("its processes did not stop"), "{told:?}");
    assert!(told[0].contains(&stuck.space_id.to_string()), "{told:?}");
    for job in manager.runner.claimed_jobs().await.unwrap() {
        LAUNCHED.lock().unwrap().remove(&job.space_id);
    }
}
