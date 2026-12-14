//! A heavy start that no machine of the hub starts now waits in the hub's
//! pool. This machine names and numbers its space and sends the start to
//! the hub, keeping nothing of it: the pool's row is its only record until
//! a machine claims it. See `docs/design/hub.md#the-pool`.
use crate::Spaces;
use crate::daemon::Daemon;
use crate::starts::StartIssue;
use anyhow::Result;
use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_protocol::hub::{
    directory::RepositoryOrigin,
    pool::{PooledTask, PooledWork},
};
use shoal_protocol::launches::{Carried, Launch, LaunchSource};
use shoal_protocol::placement::snapshot::Request;
use shoal_protocol::protocol::PooledLaunch;
use shoal_protocol::space_names::{SpaceName, SpaceSelector};

use super::blockers::AgentWork;
use crate::{
    git::clone_base,
    log,
    model::Repository,
    scope::{Caller, Requester},
};

mod by_id;

/// A start that waits in the pool: the launch as the machine that claims it
/// runs it, its profile as placement reads it, and the repository it starts
/// in, by its origin.
pub(super) struct PoolPlan {
    launch: Launch,
    request: Request,
    repository: Repository,
    origin: String,
}

/// What became of a start sent to the pool.
pub(super) enum Pooling {
    /// The pool keeps it.
    Pooled(Box<PooledLaunch>),
    /// The call never reached the hub, so it starts on this machine, as
    /// with no hub, for the reason given.
    Here(String),
}

/// Whether placement may leave a start unplaced: one that skips the queue
/// goes to its machine at once, and so does a copy or a fork, whose files
/// and session only this machine has. Its destination already kept the
/// starts that need this machine here, and sent a copy of a pooled space
/// to the pool after that space.
pub fn poolable(launch: &Launch) -> bool {
    !launch.now && launch.copy.is_none() && launch.fork.is_none()
}

impl Spaces {
    /// The plan of `launch`, which waits in the pool for a machine to claim
    /// it, carrying its `source` to the claimer; none where another machine
    /// could not start it from what the hub keeps, as for a base only this
    /// machine has, so it goes where placement put it.
    pub(super) async fn pool_plan(
        &self,
        daemon: &dyn Daemon,
        (launch, source): (&Launch, &LaunchSource),
        request: Request,
        caller: &Caller,
    ) -> Result<Option<PoolPlan>> {
        let mut carried = launch.clone();
        self.forwarded_spaces(daemon, &mut carried, caller).await?;
        self.copy_by_id(daemon, &mut carried).await?;
        let Some(repository) = self.found_repository(daemon, &carried, caller).await? else {
            return Ok(None);
        };
        let origin = shoal_git::origins().source_url(&repository.source).await?;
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
        carried.item_labels = (launch.mode.is_none())
            .then(|| request.agent.as_ref().map(|agent| agent.labels.clone()))
            .flatten();
        carried.forwarded = Some(Carried {
            origin: Some(origin.clone()),
            base_branch,
            source: Some(source.clone()),
            ..Carried::default()
        });
        Ok(Some(PoolPlan {
            launch: carried,
            request,
            repository,
            origin,
        }))
    }

    /// Send the start of `plan`, made of `launch`, to the hub's pool for
    /// `caller`, once its issue's claim lets a new space take it. Where the
    /// call never reached the hub, the start goes on here, as with no hub.
    /// Any other failure fails the start, which the hub may have kept.
    pub(super) async fn pool_start(
        &self,
        daemon: &dyn Daemon,
        plan: Box<PoolPlan>,
        launch: &Launch,
        caller: &Caller,
    ) -> Result<Pooling> {
        let task = self.pooled_task(daemon, *plan, launch, caller).await?;
        let space = task.space.clone();
        let pooled = task.clone();
        match daemon.machines().pool_task(task).await {
            Ok(number) => {
                let mut task = pooled;
                task.number = number;
                Ok(Pooling::Pooled(Box::new(PooledLaunch {
                    space: shoal_protocol::model::PooledEntry {
                        blockers: task.blockers(),
                        id: task.space,
                        number: task.number,
                        name: task.name,
                        repository: task.repository,
                        task: None,
                    },
                    placement: None,
                    warnings: Vec::new(),
                })))
            }
            Err(error) if daemon.relay().never_sent(&error) => {
                let warning = format!(
                    "the hub did not keep the start for a machine to claim, so it starts on this machine: {error:#}"
                );
                log!("{warning}");
                Ok(Pooling::Here(warning))
            }
            Err(error) => Err(error.context(format!(
                "the hub may keep the start in its pool as space {space}, which shoal list shows"
            ))),
        }
    }

    /// The task the pool keeps of `plan`, made of `launch`: a new space
    /// named and below its parent as `caller` starts it, working its
    /// issue, which no other space may work unless its claim shares it,
    /// and waiting for what holds its agent, each named as every machine
    /// reads it.
    async fn pooled_task(
        &self,
        daemon: &dyn Daemon,
        PoolPlan {
            mut launch,
            request,
            repository,
            origin,
        }: PoolPlan,
        named: &Launch,
        caller: &Caller,
    ) -> Result<PooledTask> {
        let (issue, planning) = self
            .pooled_issue(daemon, named, &repository, caller)
            .await?;
        let parent = self.pooled_parent(daemon, &launch, caller).await?;
        launch.parent = Some(SpaceSelector::id(&parent));
        if let Some(issue) = issue.as_ref().filter(|issue| issue.assign) {
            (daemon.links())
                .check_new_issue_claim(&issue.url, &parent, named.claim)
                .await?;
        }
        if let Some(url) = &planning {
            daemon
                .links()
                .check_new_plan(url, &parent, named.claim)
                .await?;
        }
        let work = AgentWork::on(Some(&repository.id), issue.as_ref());
        let blockers = self
            .launch_blockers(daemon, &launch, work, caller)
            .await?
            .all();
        launch.blockers = self.blockers_by_id(daemon, blockers).await?;
        let title = issue.as_ref().and_then(|issue| issue.title.as_deref());
        let name = pooled_name(named, title)?;
        // The claimer records the space under the name the pool lists, and
        // at the priority its caller may give, which the claim vouches for.
        launch.name = Some(name.clone());
        launch.priority = (self.given_priority(daemon, caller, launch.priority)).await?;
        Ok(PooledTask {
            space: SpaceId::generate(),
            number: SpaceNumber::default(),
            name,
            parent,
            repository: Some(RepositoryOrigin {
                origin: Some(shoal_protocol::repository::url_key(&origin)),
                url: Some(origin),
                name: repository.display_name().to_owned(),
            }),
            planning,
            issues: issue
                .into_iter()
                .filter(|issue| issue.assign)
                .map(|issue| issue.url)
                .collect(),
            request,
            priority: launch.priority,
            queued_at: crate::time::UnixTime::now(),
            work: PooledWork::Start {
                edits: Box::default(),
                launch: Box::new(launch),
                caller: daemon.relay().vouch(caller).await?,
            },
            assignees: Vec::new(),
        })
    }

    /// The space `launch` goes below, as its start would confine it for
    /// `caller`: the caller's own space when it names none.
    async fn pooled_parent(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        caller: &Caller,
    ) -> Result<SpaceId> {
        let mut parent = launch.parent.clone();
        if !caller.controls_every_space() {
            (daemon.coordination())
                .parent_below(daemon.coordination_daemon(), caller, &mut parent)
                .await?;
        }
        self.parent_space_id(daemon, parent.as_ref()).await
    }

    /// The issue `launch` starts on, with its title, as `caller` reads it
    /// in `repository`. One it cannot read is taken by its URL where the
    /// start's shape takes it so, as a start here does.
    async fn pooled_issue(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        repository: &Repository,
        caller: &Caller,
    ) -> Result<(Option<StartIssue>, Option<ItemRef>)> {
        let Some(issue) = shoal_core::launches::named_issue(launch)? else {
            return Ok((None, None));
        };
        let shape = self.launch_shape(daemon, launch, caller).await?;
        let by_url = shape.takes_unread_issue(launch);
        let read = self.launch_issue(daemon, &issue, (&repository.id, by_url), caller);
        let mut read = read.await?;
        read.assign = shape.implements(daemon, &repository.id).await?;
        let planning = (!read.assign && shape.mode == crate::config::modes::ModeName::PLAN)
            .then(|| read.url.clone());
        Ok((Some(read), planning))
    }
}

/// The name of a pooled start's space: the one `launch` names, which reads
/// as the request sent it and so is checked as a new space's is, else its
/// issue's `title`, else its branch.
fn pooled_name(launch: &Launch, title: Option<&str>) -> Result<SpaceName> {
    if let Some(name) = &launch.name {
        return name.checked();
    }
    let text = title.or(launch.branch.as_deref()).unwrap_or("start");
    Ok(SpaceName::derive(text, "start"))
}

#[cfg(test)]
mod tests;
