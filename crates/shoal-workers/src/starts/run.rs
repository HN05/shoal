//! Running here the agent of a recorded space's starting launch.
use anyhow::{Context as _, Result};

use super::{Starting, enter_workspace, in_space::InSpace};
use crate::launch::{LaunchOptions, ModelRequest, Opening, SessionOrigin};
use crate::{
    agent::Agent,
    agents::HomeRecords,
    caller::Caller,
    client::output::view::Shown,
    client::{connection::CommandPaths, queue::Hold},
    config::modes::ModeName,
    forge::items::{
        link::{LinkKind, Selection},
        reference::{ItemInput, ItemRef},
    },
    hosting,
    model::QueuedStart,
    protocol::{ItemContext, operations::QueuedLaunch},
    subject::Subject,
    terminal::{Owner, PlaceName},
};
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_protocol::scope_tokens::ScopeToken;
use shoal_protocol::space_names::SpaceSelector;

/// Run here the agent of the starting launch `entry`, which this process
/// holds, in the space it names. The place it runs in is named as
/// `place_name` says. A failed start fails the entry.
pub async fn run_entry(
    starting: &impl Starting,
    entry: &QueueEntryId,
    place_name: Option<PlaceName>,
) -> Result<i32> {
    let _hold = Hold::start(starting.caller().paths, entry).await;
    let mut scope = SpaceScope { held: None };
    let started = start_entry(starting, entry, place_name, &mut scope).await;
    // The space's scope reaches its entry, which the starter's may no
    // longer, so the failure is reported before the scope is revoked.
    if let Err(error) = &started {
        crate::queued_starts::fail(scope.paths(starting), entry, error).await;
    }
    scope.leave().await;
    started
}

/// Start the agent of the starting launch `entry` as [`run_entry`] does,
/// once the daemon opened the space for it. When this process is scoped, it
/// runs in the `scope` this process issues for the space.
async fn start_entry(
    starting: &impl Starting,
    entry: &QueueEntryId,
    place_name: Option<PlaceName>,
    scope: &mut SpaceScope,
) -> Result<i32> {
    let queued = crate::client::queue::open_start(starting.caller().paths, entry.clone()).await?;
    let start = queued.start;
    let space = (queued.entry.space()).context("the starting launch names no space")?;
    let space = crate::homes::records(starting.caller().paths, &SpaceSelector::id(space)).await?;
    host(starting, &space, place_name, Some(&start.launch.agent)).await?;
    *scope = SpaceScope::issue(starting, &space).await?;
    let paths = scope.paths(starting);
    let in_space = InSpace { starting, paths };
    launch_in(&in_space, space, entry, start).await
}

/// Launch the agent of `start` in `space`, taking the slot of `entry`.
async fn launch_in(
    starting: &impl Starting,
    space: HomeRecords,
    entry: &QueueEntryId,
    mut start: QueuedStart,
) -> Result<i32> {
    let item = start_item(starting, &space, &start).await?;
    let subject = Subject::for_start(item, start.launch.prompt.take());
    self::launch(starting, space, (start.launch, entry), subject).await
}

/// Host `space` in the place this process runs in, named as `place_name`
/// says, for `agent`, else for a shell, which enters a workspace once the
/// agent ends.
pub async fn host(
    starting: &impl Starting,
    space: &HomeRecords,
    place_name: Option<PlaceName>,
    agent: Option<&Agent>,
) -> Result<()> {
    let label = place_label(space, place_name);
    let runs_agent = agent.is_some();
    match space {
        HomeRecords::Workspace(workspace) => {
            let owner = Owner::Workspace(&workspace.id);
            hosting::host_space(starting.caller(), owner, runs_agent, &label).await?;
            enter_workspace(starting, workspace, agent).await
        }
        HomeRecords::Chat { chat, .. } => {
            hosting::host_space(starting.caller(), Owner::Chat(&chat.id), runs_agent, &label).await
        }
    }
}

/// The label of the place hosting `space`, named as `place_name` says: a
/// workspace's from its branch and name, a chat's its name.
fn place_label(space: &HomeRecords, place_name: Option<PlaceName>) -> String {
    match space {
        HomeRecords::Workspace(workspace) => {
            let (branch, name) = (workspace.branch_or_name(), workspace.name.as_str());
            place_name.map_or_else(|| name.to_owned(), |place| place.render(branch, name))
        }
        HomeRecords::Chat { chat, .. } => chat.name.to_string(),
    }
}

async fn start_item(
    starting: &impl Starting,
    space: &HomeRecords,
    start: &QueuedStart,
) -> Result<Option<Subject>> {
    let space = SpaceSelector::id(space.home()?.id());
    let paths = starting.caller().paths;
    let launch = &start.launch;
    if let Some(issue) = &launch.issue {
        return issue_subject(paths, space, &issue.url).await.map(Some);
    }
    if let Some(run) = &launch.run {
        let (target, input) = (ItemContext::space(space).into(), run.clone().into());
        let view = crate::client::views::run_with_jobs(paths, &target, &input).await?;
        return Subject::run(run, &view).map(Some);
    }
    if let Some(pr) = &start.pr {
        let subject = item_subject(paths, space, LinkKind::Pr, pr.clone());
        return subject.await.map(Some);
    }
    Ok(None)
}

/// The first issue `links` assign to `space`, as the subject of its agent,
/// which a launch on it starts on too; none without one.
pub async fn first_issue_subject(
    paths: &CommandPaths,
    space: SpaceSelector,
    links: &crate::model::SpaceLinks,
) -> Result<Option<Subject>> {
    let Some(issue) = links.issues.first() else {
        return Ok(None);
    };
    issue_subject(paths, space, &issue.url).await.map(Some)
}

/// The issue `issue` as the subject of an agent of `space`, read as `shoal
/// view` reads it there, open or closed, since the work goes on whatever
/// the issue's state.
pub async fn issue_subject(
    paths: &CommandPaths,
    space: SpaceSelector,
    issue: &ItemRef,
) -> Result<Subject> {
    item_subject(paths, space, LinkKind::Issue, issue.clone().into()).await
}

/// The `kind` item `item` names as the subject of an agent of `space`, with
/// its comments and reviews, read as `shoal view` reads it there.
async fn item_subject(
    paths: &CommandPaths,
    space: SpaceSelector,
    kind: LinkKind,
    item: ItemInput,
) -> Result<Subject> {
    let target = ItemContext::space(space).into();
    let selection = Selection {
        kind: Some(kind),
        input: Some(item),
    };
    let shown = crate::client::views::read(paths, target, selection, true).await?;
    let view = (shown.into_iter())
        .find_map(|shown| match shown {
            Shown::Item(item) => Some(item.view),
            Shown::Run(_) | Shown::Review(_) => None,
        })
        .context("the view read returned no item")?;
    Subject::item(&view)
}

/// Launch the agent of `launch` in `space`, starting on `subject`, taking
/// the slot of `entry`.
async fn launch(
    starting: &impl Starting,
    space: HomeRecords,
    (launch, entry): (QueuedLaunch, &QueueEntryId),
    subject: Option<Subject>,
) -> Result<i32> {
    let QueuedLaunch {
        agent,
        mode,
        narrowing,
        model,
        args,
        fork,
        ..
    } = launch;
    let opening = Opening::New {
        mode: mode.unwrap_or(ModeName::DEFAULT),
        subject,
        note: None,
    };
    let options = LaunchOptions {
        origin: fork.map_or(SessionOrigin::New, SessionOrigin::Fork),
        model: ModelRequest::Override(model),
        narrowing,
        ..Default::default()
    };
    let caller = starting.caller();
    let in_slot = caller.launch.clone().in_slot_of(entry.clone());
    let caller = Caller {
        launch: &in_slot,
        ..caller
    };
    crate::launch::launch_agent(caller, starting, agent, space, opening, args, options).await
}

/// The scope a scoped process issues itself for the space whose agent it
/// runs, which that agent outlasts the scope it inherited with, and the
/// client that acts in it.
struct SpaceScope {
    held: Option<(SpaceSelector, ScopeToken, CommandPaths)>,
}

impl SpaceScope {
    /// Issue a scope for `space`, when the process `starting` is scoped.
    async fn issue(starting: &impl Starting, space: &HomeRecords) -> Result<Self> {
        let paths = starting.caller().paths;
        if !paths.is_scoped() {
            return Ok(Self { held: None });
        }
        let space = SpaceSelector::id(space.home()?.id());
        let token = crate::client::spaces::issue_scope(space.clone())
            .send(paths)
            .await?;
        let in_space = paths.in_space_scope(token.clone());
        Ok(Self {
            held: Some((space, token, in_space)),
        })
    }

    /// The client of what the start does from now on: in the space's scope
    /// where this holds one, else the one `starting` inherited.
    fn paths<'a>(&'a self, starting: &'a impl Starting) -> &'a CommandPaths {
        match &self.held {
            Some((_, _, paths)) => paths,
            None => starting.caller().paths,
        }
    }

    /// Revoke the scope, once the start ended. A token it cannot revoke
    /// goes with the space, as when its removal ended its agent.
    async fn leave(self) {
        if let Some((space, token, paths)) = self.held {
            let _ = crate::client::spaces::revoke_scope(space, token)
                .send(&paths)
                .await;
        }
    }
}
