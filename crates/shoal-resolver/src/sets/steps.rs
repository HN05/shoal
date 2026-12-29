use std::collections::{HashMap, hash_map::Entry};
use std::sync::Mutex;

use anyhow::{Result, bail};
use futures_util::future::{BoxFuture, FutureExt as _};
use futures_util::{StreamExt as _, TryStreamExt as _, stream};
use shoal_daemon_base::callers::Caller;
use shoal_forge_types::ci::run_action::Run;
use shoal_forge_types::items::{
    item::Item,
    link::{ItemKind as ForgeKind, LinkKind},
    list::StateFilter,
    reference::ItemRef,
};
use shoal_ids::member_ids::MemberId;
use shoal_ids::repository_ids::RepositoryNumber;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::alerts::Alert;
use shoal_protocol::entities::Entity;
use shoal_protocol::item_numbers::{ItemKind, ItemNumber};
use shoal_protocol::refusal::{Reason, Refusal};
use shoal_protocol::threads::Thread;
use shoal_selectors::{
    Filter, Kind, Reader, Relation, RepositoryItem, Selector, SpaceItem, Walk, Way,
};

use super::graph::{self, Candidate, Graph, Shared};
use super::states;
use crate::daemon::{Daemon, Listed, Numbered, RegisteredRepository, SpaceFacts};
use crate::lines::Describing;

/// A step reads the states of its filters and condition from the forge
/// only when they are named.
pub(crate) struct Stepping<'a> {
    pub daemon: &'a dyn Daemon,
    pub caller: &'a Caller,
    pub graph: &'a Graph,
    pub walk: Walk,
    pub partial: Mutex<Vec<String>>,
}

impl Stepping<'_> {
    pub(crate) fn describing(&self) -> Describing<'_> {
        Describing {
            daemon: self.daemon,
            caller: self.caller,
            graph: self.graph,
            reader: Reader::default(),
        }
    }

    fn members<T>(&self, listed: Listed<T>, what: impl FnOnce() -> String) -> Vec<T> {
        if !listed.complete {
            self.leave_out(format!(
                "{} lists only its newest; older ones are left out",
                what()
            ));
        }
        listed.members
    }

    /// The notes of sources that listed only part of their members.
    pub fn left_out(self) -> Vec<String> {
        (self.partial.into_inner()).unwrap_or_else(|poison| poison.into_inner())
    }

    pub(crate) fn leave_out(&self, note: String) {
        let mut partial = (self.partial.lock()).unwrap_or_else(|poison| poison.into_inner());
        partial.push(note);
    }

    async fn runs(&self, registered: &RegisteredRepository, pull: Option<u64>) -> Result<Vec<Run>> {
        let id = forge_here(registered)?;
        let listed = self.daemon.forge().runs(self.caller, id, pull).await?;
        let repository = Selector::Repository(registered.repository.number);
        Ok(self.members(listed, || match pull {
            Some(pull) => format!("the CI runs of {repository}/pr{pull}"),
            None => format!("the CI runs of {repository}"),
        }))
    }

    fn names(&self, any: &[Filter]) -> bool {
        self.walk.named().iter().any(|filter| any.contains(filter))
    }

    fn names_checks(&self) -> bool {
        self.names(&[Filter::Passing, Filter::Failing, Filter::Pending])
    }

    /// A PR's `queued` names its place in the merge queue, which no state
    /// the forge reports for the PR holds, unlike a CI run's.
    fn names_queue(&self) -> bool {
        self.walk.kind == Kind::Pr && self.names(&[Filter::Queued])
    }

    /// Whether a filter reads `item`'s state, or a PR's checks or place in
    /// the merge queue, from its forge.
    fn reads_forge_of(&self, item: &ItemRef) -> bool {
        let pr = item.kind() == LinkKind::Pr;
        self.reads_state() || (pr && (self.names_checks() || self.names_queue()))
    }

    /// Whether a step reads the state of each item it reaches: where a filter
    /// names one, and always for a narrowed entity, so that one that is gone
    /// is refused.
    fn reads_state(&self) -> bool {
        self.walk.way == Way::Itself || self.names_state()
    }

    fn names_state(&self) -> bool {
        let named = self.walk.named();
        let queue = self.walk.kind == Kind::Pr;
        (named.iter()).any(|filter| match filter {
            Filter::Passing | Filter::Failing | Filter::Pending => false,
            Filter::Queued => !queue,
            _ => true,
        })
    }

    /// Only open PRs are queued.
    fn listed_state(&self) -> StateFilter {
        let open = self.walk.requires(Filter::Open) || self.names_queue_only();
        match self.walk.narrows() && !open {
            true => StateFilter::All,
            false => StateFilter::Open,
        }
    }

    fn names_queue_only(&self) -> bool {
        self.walk.kind == Kind::Pr && self.walk.requires(Filter::Queued)
    }

    /// The PRs `registered`'s merge queue holds, in queue order, where a
    /// filter asks for them.
    async fn queue(&self, registered: &RegisteredRepository) -> Result<Vec<u64>> {
        match self.names_queue() {
            true => {
                self.daemon
                    .forge()
                    .queued_prs(forge_here(registered)?)
                    .await
            }
            false => Ok(Vec::new()),
        }
    }
}

pub(crate) async fn step(
    at: &Stepping<'_>,
    relation: Relation,
    from: Selector,
    entity: &Entity,
) -> Result<Vec<Candidate>> {
    match (from, entity) {
        (Selector::Space(_), Entity::Space { id, .. }) => from_space(at, relation, id).await,
        (Selector::Machine(_) | Selector::ThisMachine, Entity::Machine { id, .. }) => {
            from_machine(at, relation, id).await
        }
        (Selector::Repository(number), Entity::Repository { .. }) => {
            from_repository(at, relation, number).await
        }
        (Selector::Issue(item) | Selector::Pr(item), Entity::Item { url }) => {
            from_item(at, relation, item, url).await
        }
        (Selector::Ci(item), Entity::Item { url }) => from_run(at, relation, item, url).await,
        (Selector::Thread(_), Entity::Thread { number }) => {
            from_thread(at, relation, *number).await
        }
        (Selector::Alert(number), Entity::Alert { .. }) => from_alert(at, number).await,
        (from, _) => bail!("no step leads from {from} to its {:?}", relation.step().1),
    }
}

async fn from_machine(
    at: &Stepping<'_>,
    relation: Relation,
    id: &MemberId,
) -> Result<Vec<Candidate>> {
    let on = at.graph.on_machine(id);
    match relation {
        Relation::MachineSpaces => Ok(graph::spaces(on)),
        Relation::MachineRepositories => Ok((at.graph.registered_on(id).into_iter())
            .map(|registered| graph::repository_candidate(&registered.repository))
            .collect()),
        Relation::MachineAlerts => machine_alerts(at, id).await,
        via => via_spaces(at, via, &on).await,
    }
}

async fn machine_alerts(at: &Stepping<'_>, id: &MemberId) -> Result<Vec<Candidate>> {
    let alerts = at.daemon.alerts().held(at.caller).await?;
    let from_machine = |alert: &&Alert| match &alert.machine {
        Some(machine) => &machine.id == id,
        None => &at.graph.here == id,
    };
    Ok(numbered_alerts(alerts.iter().filter(from_machine)))
}

async fn space_alerts(at: &Stepping<'_>, id: &SpaceId) -> Result<Vec<Candidate>> {
    let alerts = at.daemon.alerts().held(at.caller).await?;
    let about = |alert: &&Alert| {
        alert.space_id.as_ref() == Some(id)
            || alert.recipient.as_ref().is_some_and(|to| &to.id == id)
    };
    Ok(numbered_alerts(alerts.iter().filter(about)))
}

async fn threads_of(at: &Stepping<'_>, spaces: &[&SpaceFacts]) -> Result<Vec<Candidate>> {
    let mut found = Vec::new();
    for space in spaces {
        found.extend(threads(at, &space.id).await?);
    }
    Ok(found)
}

async fn from_alert(at: &Stepping<'_>, number: u64) -> Result<Vec<Candidate>> {
    let alerts = at.daemon.alerts().held(at.caller).await?;
    let mut parties = Vec::new();
    for alert in alerts
        .iter()
        .filter(|alert| alert.id.unsigned_abs() == number)
    {
        let recipient = alert.recipient.as_ref().map(|to| &to.id);
        for party in [alert.space_id.as_ref(), recipient].into_iter().flatten() {
            if !parties.contains(&party) {
                parties.push(party);
            }
        }
    }
    let spaces = parties.into_iter().filter_map(|id| at.graph.space(id));
    Ok(graph::spaces(spaces.collect()))
}

async fn from_space(at: &Stepping<'_>, relation: Relation, id: &SpaceId) -> Result<Vec<Candidate>> {
    let Some(space) = at.graph.space(id) else {
        return Ok(Vec::new());
    };
    Ok(match relation {
        Relation::Children => graph::spaces(at.graph.children(id)),
        Relation::SpaceMachine => at.graph.machines_of(&[space]),
        Relation::SpaceRepository => (space.repository)
            .and_then(|number| at.graph.repository(number))
            .map(|registered| graph::repository_candidate(&registered.repository))
            .into_iter()
            .collect(),
        Relation::SpaceThreads => threads(at, id).await?,
        Relation::SpaceApprovals => approvals(at, space).await?,
        Relation::SpaceAlerts => space_alerts(at, id).await?,
        via => via_spaces(at, via, &[space]).await?,
    })
}

async fn via_spaces(
    at: &Stepping<'_>,
    relation: Relation,
    spaces: &[&SpaceFacts],
) -> Result<Vec<Candidate>> {
    let kind = match relation.step().1 {
        Kind::Pr => LinkKind::Pr,
        Kind::Issue => LinkKind::Issue,
        Kind::Ci => LinkKind::Ci,
        Kind::Thread => return threads_of(at, spaces).await,
        Kind::Machine => return Ok(at.graph.machines_of(spaces)),
        _ => bail!("{relation:?} passes through no spaces"),
    };
    linked_items(at, at.graph.linked(spaces, kind)).await
}

async fn from_repository(
    at: &Stepping<'_>,
    relation: Relation,
    number: RepositoryNumber,
) -> Result<Vec<Candidate>> {
    let spaces = at.graph.in_repository(number);
    let Some(registered) = at.graph.repository(number) else {
        return Ok(Vec::new());
    };
    Ok(match relation {
        Relation::RepositorySpaces => graph::spaces(spaces),
        Relation::RepositoryMachines => (registered.machines.iter())
            .filter_map(|id| at.graph.machine(id))
            .map(graph::machine_candidate)
            .collect(),
        Relation::RepositoryPrs => forge_items(at, registered, ForgeKind::Pr).await?,
        Relation::RepositoryIssues => forge_items(at, registered, ForgeKind::Issue).await?,
        Relation::RepositoryRuns => runs_of(number, at.runs(registered, None).await?)?,
        Relation::RepositoryAlerts => bail!(unrecorded_subjects(Kind::Repository)),
        via => via_spaces(at, via, &spaces).await?,
    })
}

async fn from_item(
    at: &Stepping<'_>,
    relation: Relation,
    item: RepositoryItem,
    url: &ItemRef,
) -> Result<Vec<Candidate>> {
    let repository = item
        .repository
        .and_then(|number| at.graph.repository(number));
    Ok(match relation {
        Relation::IssueRepository | Relation::PrRepository => (repository.into_iter())
            .map(|registered| graph::repository_candidate(&registered.repository))
            .collect(),
        Relation::IssueSpaces => graph::spaces(at.graph.owning(url)),
        Relation::IssueMachines => at.graph.machines_of(&at.graph.owning(url)),
        Relation::PrSpaces => graph::spaces(pr_spaces(at, repository, url).await?),
        Relation::PrMachines => at.graph.machines_of(&pr_spaces(at, repository, url).await?),
        Relation::PrRuns => {
            let registered = repository.ok_or_else(|| unregistered(url))?;
            let runs = at.runs(registered, Some(url.number().get())).await?;
            runs_of(registered.repository.number, runs)?
        }
        Relation::StackedPrs => {
            stacked_prs(at, repository.ok_or_else(|| unregistered(url))?, url).await?
        }
        Relation::ClosingPrs | Relation::ClosedIssues => {
            bail!("Shoal does not read which PRs close which issues yet")
        }
        Relation::SubIssues => {
            let registered = repository.ok_or_else(|| unregistered(url))?;
            let id = forge_here(registered)?;
            let number = url.number().get();
            let children = at.daemon.forge().sub_issues(at.caller, id, number).await?;
            linked_items(at, children).await?
        }
        Relation::ReviewThreads => bail!("a PR's review threads are no entities Shoal numbers yet"),
        Relation::IssueAlerts | Relation::PrAlerts => bail!(unrecorded_subjects(url_kind(url))),
        other => bail!("no step {other:?} from an issue or PR"),
    })
}

async fn from_run(
    at: &Stepping<'_>,
    relation: Relation,
    item: RepositoryItem,
    url: &ItemRef,
) -> Result<Vec<Candidate>> {
    let repository = item
        .repository
        .and_then(|number| at.graph.repository(number));
    Ok(match relation {
        Relation::RunRepository => (repository.into_iter())
            .map(|registered| graph::repository_candidate(&registered.repository))
            .collect(),
        Relation::RunSpaces => {
            run_spaces(at, repository.ok_or_else(|| unregistered(url))?, url).await?
        }
        Relation::RunPr => run_pr(at, repository.ok_or_else(|| unregistered(url))?, url).await?,
        Relation::RunMachines => {
            bail!("Shoal does not record which machines ran a CI run's jobs yet")
        }
        Relation::RunAlerts => bail!(unrecorded_subjects(Kind::Ci)),
        other => bail!("no step {other:?} from a CI run"),
    })
}

/// `candidate`, a named entity, with the states it is in. One that is gone
/// or whose states cannot be read is refused rather than left out, so that
/// an empty set says that the entity is in another state.
pub(crate) async fn itself(at: &Stepping<'_>, candidate: &Candidate) -> Result<Vec<Candidate>> {
    if at.walk.named().is_empty() {
        return Ok(vec![candidate.clone()]);
    }
    let selector = candidate.selector;
    let holds = match &candidate.entity {
        Entity::Space { id, .. } => {
            let Some(space) = at.graph.space(id) else {
                match at.graph.partial.as_slice() {
                    [] => return Err(unlisted(selector)),
                    partial => bail!("the state of {selector} is unknown: {}", partial.join("; ")),
                }
            };
            return Ok(graph::spaces(vec![space]));
        }
        Entity::Machine { id, .. } => {
            let machine = at.graph.machine(id).ok_or_else(|| unlisted(selector))?;
            return Ok(vec![graph::machine_candidate(machine)]);
        }
        Entity::Item { url } => {
            let (Selector::Issue(item) | Selector::Pr(item) | Selector::Ci(item)) = selector else {
                bail!("{selector} names no issue, PR or CI run");
            };
            forge_here(registered_of(at, item, url)?)?;
            return linked_items(at, vec![url.clone()]).await;
        }
        Entity::Thread { number } => {
            states::of_thread(&at.describing().read_thread(*number).await?)
        }
        Entity::Alert { number } => {
            let alerts = at.daemon.alerts().held(at.caller).await?;
            let held = (alerts.iter()).find(|alert| alert.id.unsigned_abs() == *number);
            vec![states::of_alert(
                held.ok_or_else(|| unlisted(selector))?.read,
            )]
        }
        Entity::Review { workspace, number } => {
            let reviews = at.daemon.reviews();
            match reviews.numbered(at.caller, workspace, *number).await? {
                Numbered::Here(review) => vec![states::of_review(review.state)],
                Numbered::Absent => return Err(unlisted(selector)),
                Numbered::Elsewhere => {
                    bail!(
                        "another machine keeps {selector}, whose state this machine does not read"
                    )
                }
            }
        }
        Entity::PrReview { .. } => bail!("Shoal does not read the state of a forge's review yet"),
        Entity::Repository { .. }
        | Entity::Approval { .. }
        | Entity::ThreadPost { .. }
        | Entity::ItemPost { .. } => Vec::new(),
    };
    Ok(vec![Candidate {
        holds,
        ..candidate.clone()
    }])
}

fn unlisted(selector: Selector) -> anyhow::Error {
    Refusal::new(Reason::NotFound, format!("{selector} is gone")).into()
}

/// The parent of `candidate` in its kind's hierarchy: a space's parent
/// space, an issue's parent issues, and the open PR whose head branch a
/// PR's base is.
pub(crate) async fn parents(at: &Stepping<'_>, candidate: &Candidate) -> Result<Vec<Candidate>> {
    match (candidate.selector, &candidate.entity) {
        (Selector::Space(_), Entity::Space { id, .. }) => Ok(parent_space(at, id)),
        (Selector::Issue(item), Entity::Item { url }) => {
            let registered = registered_of(at, item, url)?;
            let id = forge_here(registered)?;
            let number = url.number().get();
            let parents = at
                .daemon
                .forge()
                .parent_issues(at.caller, id, number)
                .await?;
            linked_items(at, parents).await
        }
        (Selector::Pr(item), Entity::Item { url }) => {
            base_pr(at, registered_of(at, item, url)?, url).await
        }
        (from, _) => bail!("{from} has no hierarchy to go up"),
    }
}

fn parent_space(at: &Stepping<'_>, id: &SpaceId) -> Vec<Candidate> {
    let parent = (at.graph.space(id)).and_then(|space| at.graph.space(&space.parent));
    graph::spaces(parent.into_iter().collect())
}

fn registered_of<'a>(
    at: &'a Stepping<'_>,
    item: RepositoryItem,
    url: &ItemRef,
) -> Result<&'a RegisteredRepository> {
    (item.repository)
        .and_then(|number| at.graph.repository(number))
        .ok_or_else(|| unregistered(url))
}

/// The open PRs of this repository whose head branch the PR `url` bases on.
async fn base_pr(
    at: &Stepping<'_>,
    registered: &RegisteredRepository,
    url: &ItemRef,
) -> Result<Vec<Candidate>> {
    let base = read_pull(at, registered, url).await?.base;
    let open = listed(at, registered, ForgeKind::Pr).await?;
    let mut bases = Vec::new();
    for item in open {
        let heads_base = item.pr.as_ref().is_some_and(|pr| pr.head == base);
        // A fork's head branch is no branch of this repository, whatever
        // its name.
        if heads_base && !read_pull(at, registered, &item.url).await?.fork {
            bases.push(item);
        }
    }
    item_candidates(at, registered, ForgeKind::Pr, bases).await
}

async fn stacked_prs(
    at: &Stepping<'_>,
    registered: &RegisteredRepository,
    url: &ItemRef,
) -> Result<Vec<Candidate>> {
    let pull = read_pull(at, registered, url).await?;
    // A PR of this repository bases on a branch of it, never on a fork's.
    if pull.fork {
        return Ok(Vec::new());
    }
    let head = pull.head;
    let open = listed(at, registered, ForgeKind::Pr).await?;
    let stacked = |item: &Item| item.pr.as_ref().is_some_and(|pr| pr.base == head);
    let stacked = open.into_iter().filter(stacked).collect();
    item_candidates(at, registered, ForgeKind::Pr, stacked).await
}

async fn run_spaces(
    at: &Stepping<'_>,
    registered: &RegisteredRepository,
    url: &ItemRef,
) -> Result<Vec<Candidate>> {
    let run = read_run(at, registered, url).await?;
    if let Some(pull) = run.pull {
        let pr = ItemRef::numbered(url.repository(), LinkKind::Pr, pull.get())?;
        return Ok(graph::spaces(pr_spaces(at, Some(registered), &pr).await?));
    }
    // A fork's branch is no branch of this repository's workspaces.
    if run.fork {
        return Ok(Vec::new());
    }
    let number = registered.repository.number;
    Ok(match &run.branch {
        Some(branch) => graph::spaces(at.graph.on_branch(number, branch)),
        None => Vec::new(),
    })
}

async fn run_pr(
    at: &Stepping<'_>,
    registered: &RegisteredRepository,
    url: &ItemRef,
) -> Result<Vec<Candidate>> {
    let Some(pull) = read_run(at, registered, url).await?.pull else {
        return Ok(Vec::new());
    };
    let pr = ItemRef::numbered(url.repository(), LinkKind::Pr, pull.get())?;
    linked_items(at, vec![pr]).await
}

async fn from_thread(
    at: &Stepping<'_>,
    relation: Relation,
    number: ItemNumber,
) -> Result<Vec<Candidate>> {
    match relation {
        Relation::ThreadSpaces => thread_spaces(at, number).await,
        Relation::ThreadAlerts => bail!(unrecorded_subjects(Kind::Thread)),
        other => bail!("no step {other:?} from a thread"),
    }
}

async fn thread_spaces(at: &Stepping<'_>, number: ItemNumber) -> Result<Vec<Candidate>> {
    let Some(owner) = at.graph.numbered_space(number.space) else {
        return Ok(Vec::new());
    };
    let threads = listed_threads(at, owner).await?;
    let Some(thread) = threads.iter().find(|thread| thread.number == number) else {
        return Ok(Vec::new());
    };
    Ok(numbering_spaces(at, thread, owner))
}

/// The spaces the caller reads that number `thread`, which `owner` lists:
/// `owner` alone when the thread names no others.
fn numbering_spaces<'a>(
    at: &'a Stepping<'_>,
    thread: &Thread,
    owner: &'a SpaceFacts,
) -> Vec<Candidate> {
    let mut spaces: Vec<&SpaceFacts> = (thread.numbers.iter())
        .filter_map(|party| at.graph.space(&party.space_id))
        .collect();
    if spaces.is_empty() {
        spaces.push(owner);
    }
    graph::spaces(spaces)
}

async fn pr_spaces<'a>(
    at: &'a Stepping<'_>,
    repository: Option<&RegisteredRepository>,
    url: &ItemRef,
) -> Result<Vec<&'a SpaceFacts>> {
    let mut spaces = at.graph.owning(url);
    let Some(registered) = repository.filter(|registered| registered.here) else {
        return Ok(spaces);
    };
    let pull = read_pull(at, registered, url).await?;
    // A fork's head branch is no branch of this repository's workspaces,
    // whatever its name.
    if pull.fork {
        return Ok(spaces);
    }
    let number = registered.repository.number;
    for space in at.graph.on_branch(number, pull.head.as_str()) {
        if !spaces.iter().any(|seen| seen.id == space.id) {
            spaces.push(space);
        }
    }
    Ok(spaces)
}

async fn threads(at: &Stepping<'_>, id: &SpaceId) -> Result<Vec<Candidate>> {
    let Some(space) = at.graph.space(id) else {
        return Ok(Vec::new());
    };
    let threads = listed_threads(at, space).await?;
    Ok((threads.iter())
        .filter(|thread| thread.number.space == space.number)
        .map(|thread| Candidate {
            holds: states::of_thread(thread),
            shared: Some(Shared::Thread(thread.canonical())),
            ..numbered(ItemKind::Thread, thread.number)
        })
        .collect())
}

async fn listed_threads(at: &Stepping<'_>, space: &SpaceFacts) -> Result<Vec<Thread>> {
    match &space.reported {
        Some(reported) => Ok(reported.threads.clone()),
        None => {
            let listed = at.daemon.numbered_items().threads(at.caller, &space.id);
            let threads = Selector::Space(space.number);
            Ok(at.members(listed.await?, || format!("the threads of {threads}")))
        }
    }
}

async fn approvals(at: &Stepping<'_>, space: &SpaceFacts) -> Result<Vec<Candidate>> {
    let requests = match &space.reported {
        Some(reported) => reported.approvals.clone(),
        None => at.daemon.numbered_items().approvals(&space.id).await?,
    };
    Ok((requests.iter())
        .filter(|request| request.number.space == space.number)
        .map(|request| numbered(ItemKind::Approval, request.number))
        .collect())
}

fn numbered(kind: ItemKind, number: ItemNumber) -> Candidate {
    let item = SpaceItem {
        space: Some(number.space),
        number: number.item,
    };
    let (selector, entity) = match kind {
        ItemKind::Thread => (Selector::Thread(item), Entity::Thread { number }),
        ItemKind::Approval => (Selector::Approval(item), Entity::Approval { number }),
    };
    Candidate {
        shared: None,
        queue_position: None,
        selector,
        entity,
        holds: Vec::new(),
    }
}

/// Each number `alerts` have, once however many recipients have the alert,
/// which is read once each of them read it.
pub(crate) fn numbered_alerts<'a>(alerts: impl Iterator<Item = &'a Alert>) -> Vec<Candidate> {
    let mut numbered: Vec<(u64, bool)> = Vec::new();
    let mut places = std::collections::HashMap::new();
    for alert in alerts {
        let number = alert.id.unsigned_abs();
        let place = *places.entry(number).or_insert(numbered.len());
        match numbered.get_mut(place) {
            Some((_, read)) => *read &= alert.read,
            None => numbered.push((number, alert.read)),
        }
    }
    (numbered.into_iter())
        .map(|(number, read)| Candidate {
            selector: Selector::Alert(number),
            entity: Entity::Alert { number },
            holds: vec![states::of_alert(read)],
            shared: None,
            queue_position: None,
        })
        .collect()
}

async fn forge_items(
    at: &Stepping<'_>,
    registered: &RegisteredRepository,
    kind: ForgeKind,
) -> Result<Vec<Candidate>> {
    let items = listed(at, registered, kind).await?;
    item_candidates(at, registered, kind, items).await
}

async fn listed(
    at: &Stepping<'_>,
    registered: &RegisteredRepository,
    kind: ForgeKind,
) -> Result<Vec<Item>> {
    let id = forge_here(registered)?;
    let state = at.listed_state();
    let listed = at.daemon.forge().items(at.caller, id, kind, state).await?;
    let repository = Selector::Repository(registered.repository.number);
    Ok(at.members(listed, || {
        format!("the {}s of {repository}", kind_noun(kind))
    }))
}

async fn item_candidates(
    at: &Stepping<'_>,
    registered: &RegisteredRepository,
    kind: ForgeKind,
    items: Vec<Item>,
) -> Result<Vec<Candidate>> {
    let runs = match kind == ForgeKind::Pr && at.names_checks() {
        true => at.runs(registered, None).await?,
        false => Vec::new(),
    };
    let queue = match kind == ForgeKind::Pr {
        true => at.queue(registered).await?,
        false => Vec::new(),
    };
    let number = registered.repository.number;
    Ok((items.into_iter())
        .map(|item| {
            let mut holds = states::of_item(&item);
            if kind == ForgeKind::Pr && at.names_checks() {
                holds.extend(states::of_pr_checks(&runs, item.number, item.pr.as_ref()));
            }
            let pr = item.number;
            queued(graph::item_candidate(number, item.url, holds), &queue, pr)
        })
        .collect())
}

/// The candidate for the PR `number`, marked `queued` at its place where
/// `queue` holds it.
fn queued(candidate: Candidate, queue: &[u64], number: u64) -> Candidate {
    let Some(position) = queue.iter().position(|queued| *queued == number) else {
        return candidate;
    };
    let mut holds = candidate.holds;
    holds.push(Filter::Queued);
    Candidate {
        holds,
        queue_position: Some(position),
        ..candidate
    }
}

const CONCURRENT_READS: usize = 8;

async fn linked_items(at: &Stepping<'_>, urls: Vec<ItemRef>) -> Result<Vec<Candidate>> {
    let mut linked = Vec::new();
    let mut unnamed = Vec::new();
    for url in urls {
        let Some(number) = at.graph.repository_of(&url) else {
            unnamed.push(url);
            continue;
        };
        let registered = (at.graph.repository(number)).ok_or_else(|| unregistered(&url))?;
        if !registered.here && at.reads_forge_of(&url) {
            at.leave_out(format!(
                "{}, so the set leaves out {url}, whose state a filter reads",
                ReadElsewhere(number)
            ));
            continue;
        }
        linked.push((registered, url));
    }
    if !unnamed.is_empty() {
        let urls: Vec<String> = unnamed.iter().map(ToString::to_string).collect();
        at.leave_out(format!(
            "a selector names no item of a repository no machine registers, so the set leaves out {}",
            urls.join(", ")
        ));
    }
    // Boxed, each read is a `Send` future the daemon's tasks can hold.
    let reads: Vec<BoxFuture<'_, Result<Vec<Filter>>>> = (linked.iter())
        .map(|(registered, url)| own_states(at, registered, url).boxed())
        .collect();
    let states: Vec<Vec<Filter>> = stream::iter(reads)
        .buffered(CONCURRENT_READS)
        .try_collect()
        .await?;
    let candidates = (linked.into_iter().zip(states))
        .map(|((registered, url), holds)| {
            let candidate = graph::item_candidate(registered.repository.number, url, holds);
            (registered, candidate)
        })
        .collect();
    queued_linked(at, candidates).await
}

/// Each linked PR marked where its repository's merge queue holds it, which
/// reads each repository's queue once.
async fn queued_linked(
    at: &Stepping<'_>,
    linked: Vec<(&RegisteredRepository, Candidate)>,
) -> Result<Vec<Candidate>> {
    let mut queues: HashMap<RepositoryNumber, Vec<u64>> = HashMap::new();
    let mut candidates = Vec::new();
    for (registered, candidate) in linked {
        let Selector::Pr(pr) = candidate.selector else {
            candidates.push(candidate);
            continue;
        };
        let queue = match queues.entry(registered.repository.number) {
            Entry::Occupied(known) => known.into_mut(),
            Entry::Vacant(unread) => unread.insert(at.queue(registered).await?),
        };
        candidates.push(queued(candidate, queue, pr.number));
    }
    Ok(candidates)
}

async fn own_states(
    at: &Stepping<'_>,
    registered: &RegisteredRepository,
    url: &ItemRef,
) -> Result<Vec<Filter>> {
    let mut holds = match at.reads_state() {
        true => linked_states(at, registered, url).await?,
        false => Vec::new(),
    };
    if url.kind() == LinkKind::Pr && at.names_checks() {
        let runs = at.runs(registered, Some(url.number().get())).await?;
        holds.extend(states::of_checks(&runs));
    }
    Ok(holds)
}

async fn linked_states(
    at: &Stepping<'_>,
    registered: &RegisteredRepository,
    url: &ItemRef,
) -> Result<Vec<Filter>> {
    Ok(match url.kind() {
        LinkKind::Ci => vec![states::of_run(&read_run(at, registered, url).await?)],
        _ => states::of_item(&read_item(at, registered, url).await?),
    })
}

async fn read_pull(
    at: &Stepping<'_>,
    registered: &RegisteredRepository,
    url: &ItemRef,
) -> Result<shoal_forge_types::PullRequest> {
    let id = forge_here(registered)?;
    let number = url.number().get();
    at.daemon.forge().pull(at.caller, id, number).await
}

async fn read_item(
    at: &Stepping<'_>,
    registered: &RegisteredRepository,
    url: &ItemRef,
) -> Result<Item> {
    let kind = match url.kind() {
        LinkKind::Pr => ForgeKind::Pr,
        _ => ForgeKind::Issue,
    };
    let id = forge_here(registered)?;
    let number = url.number().get();
    at.daemon.forge().item(at.caller, id, kind, number).await
}

async fn read_run(
    at: &Stepping<'_>,
    registered: &RegisteredRepository,
    url: &ItemRef,
) -> Result<shoal_forge_types::ci::run_action::Run> {
    let id = forge_here(registered)?;
    let number = url.number().get();
    at.daemon.forge().run(at.caller, id, number).await
}

fn runs_of(
    number: RepositoryNumber,
    runs: Vec<shoal_forge_types::ci::run_action::Run>,
) -> Result<Vec<Candidate>> {
    let mut found = Vec::new();
    for run in runs {
        let url = ItemRef::parse_kind(LinkKind::Ci, &run.url)?;
        found.push(graph::item_candidate(
            number,
            url,
            vec![states::of_run(&run)],
        ));
    }
    Ok(found)
}

fn forge_here(
    registered: &RegisteredRepository,
) -> Result<&shoal_ids::repository_ids::RepositoryId> {
    match registered.here {
        true => Ok(&registered.repository.id),
        false => Err(ReadElsewhere(registered.repository.number).into()),
    }
}

/// A step needs the forge of a repository that only other machines
/// register.
#[derive(Debug)]
pub(crate) struct ReadElsewhere(RepositoryNumber);

impl std::fmt::Display for ReadElsewhere {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} is registered on another machine, whose forge this machine does not read",
            Selector::Repository(self.0)
        )
    }
}

impl std::error::Error for ReadElsewhere {}

fn kind_noun(kind: ForgeKind) -> &'static str {
    match kind {
        ForgeKind::Issue => "issue",
        ForgeKind::Pr => "PR",
    }
}

fn unregistered(url: &ItemRef) -> anyhow::Error {
    anyhow::anyhow!("{url} is of no repository registered here or on the hub")
}

fn url_kind(url: &ItemRef) -> Kind {
    match url.kind() {
        LinkKind::Issue => Kind::Issue,
        LinkKind::Pr => Kind::Pr,
        LinkKind::Ci => Kind::Ci,
    }
}

fn unrecorded_subjects(kind: Kind) -> String {
    format!(
        "Shoal does not record which alerts are about {} {kind} yet",
        match kind.noun().starts_with(['a', 'e', 'i', 'o', 'u']) {
            true => "an",
            false => "a",
        }
    )
}
