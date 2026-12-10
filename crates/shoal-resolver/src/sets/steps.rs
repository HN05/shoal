//! Each step from an entity to the set one relation reaches.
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
use shoal_protocol::threads::Thread;
use shoal_selectors::{Filter, Filters, Kind, Relation, RepositoryItem, Selector, SpaceItem};

use super::graph::{self, Candidate, Graph};
use super::states;
use crate::daemon::{Daemon, Listed, RegisteredRepository, SpaceFacts};

/// What a step reads with: the daemon, as `caller`, the graph it loaded,
/// and the filters the set keeps its members by, whose states a step reads
/// from the forge only when they are named.
pub(crate) struct Stepping<'a> {
    pub daemon: &'a dyn Daemon,
    pub caller: &'a Caller,
    pub graph: &'a Graph,
    pub filters: Option<Filters>,
    /// What each source that listed only its newest members left out.
    pub partial: Mutex<Vec<String>>,
}

impl Stepping<'_> {
    /// `listed`'s members, noting that `what` holds only its newest where
    /// the listing reached its cap.
    fn members<T>(&self, listed: Listed<T>, what: impl FnOnce() -> String) -> Vec<T> {
        if !listed.complete {
            self.leave_out(format!(
                "{} lists only its newest; older ones are left out",
                what()
            ));
        }
        listed.members
    }

    /// Notes that the set lacks what `note` says.
    fn leave_out(&self, note: String) {
        let mut partial = (self.partial.lock()).unwrap_or_else(|poison| poison.into_inner());
        partial.push(note);
    }

    /// The CI runs of `registered`, of the PR numbered `pull` or of every
    /// branch.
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
        let mut named = self.filters.iter().flat_map(Filters::named);
        named.any(|filter| any.contains(&filter))
    }

    fn names_checks(&self) -> bool {
        self.names(&[Filter::Passing, Filter::Failing, Filter::Pending])
    }

    /// Whether a filter names an item's or a run's own state, which the
    /// forge reports of each.
    fn names_state(&self) -> bool {
        let mut named = self.filters.iter().flat_map(Filters::named);
        named.any(|filter| !matches!(filter, Filter::Passing | Filter::Failing | Filter::Pending))
    }

    /// The states a forge listing reads: open only where every member the
    /// filters keep is open.
    fn listed_state(&self) -> StateFilter {
        match &self.filters {
            Some(filters) if !filters.requires(Filter::Open) => StateFilter::All,
            _ => StateFilter::Open,
        }
    }
}

/// The step from the entity `from`, which `entity` is, along `relation`.
pub(crate) async fn step(
    at: &Stepping<'_>,
    relation: Relation,
    from: Selector,
    entity: &Entity,
) -> Result<Vec<Candidate>> {
    match (from, entity) {
        (Selector::Space(_), Entity::Space { id, .. }) => from_space(at, relation, id).await,
        (Selector::Machine(_), Entity::Machine { id, .. }) => from_machine(at, relation, id).await,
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

/// The alerts of the machine `id` the caller holds: those it recorded,
/// which name no machine on this one, and those that came from it.
async fn machine_alerts(at: &Stepping<'_>, id: &MemberId) -> Result<Vec<Candidate>> {
    let alerts = at.daemon.alerts().held(at.caller).await?;
    let here = at.graph.here.as_ref();
    let from_machine = |alert: &&Alert| match &alert.machine {
        Some(machine) => &machine.id == id,
        None => here == Some(id),
    };
    Ok(alerts.iter().filter(from_machine).map(alert).collect())
}

/// The alerts the space `id` sent or received that the caller holds.
async fn space_alerts(at: &Stepping<'_>, id: &SpaceId) -> Result<Vec<Candidate>> {
    let alerts = at.daemon.alerts().held(at.caller).await?;
    let about = |alert: &&Alert| {
        alert.space_id.as_ref() == Some(id)
            || alert.recipient.as_ref().is_some_and(|to| &to.id == id)
    };
    Ok(alerts.iter().filter(about).map(alert).collect())
}

/// The threads each of `spaces` numbers.
async fn threads_of(at: &Stepping<'_>, spaces: &[&SpaceFacts]) -> Result<Vec<Candidate>> {
    let mut found = Vec::new();
    for space in spaces {
        found.extend(threads(at, &space.id).await?);
    }
    Ok(found)
}

/// The spaces of the alert numbered `number`: its sender and recipient.
async fn from_alert(at: &Stepping<'_>, number: u64) -> Result<Vec<Candidate>> {
    let alerts = at.daemon.alerts().held(at.caller).await?;
    let Some(found) = alerts
        .iter()
        .find(|alert| alert.id.unsigned_abs() == number)
    else {
        return Ok(Vec::new());
    };
    let parties = [
        found.space_id.as_ref(),
        found.recipient.as_ref().map(|to| &to.id),
    ];
    let spaces = (parties.into_iter().flatten()).filter_map(|id| at.graph.space(id));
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

/// What `spaces` link, or the threads they number, for a relation that
/// passes through spaces.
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
        Relation::SubIssues => bail!("Shoal does not read an issue's sub-issues yet"),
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

/// The open PRs of `registered` whose base is the head branch of the PR
/// `url`.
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

/// The spaces owning the branch the run `url` of `registered` ran on: its
/// PR's, where it ran for one, else the workspaces on its branch, unless
/// that is a fork's.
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

/// The PR the run `url` of `registered` ran for.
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

/// The space numbering the thread `number`: the one its number names,
/// where the thread is one that space has.
async fn thread_spaces(at: &Stepping<'_>, number: ItemNumber) -> Result<Vec<Candidate>> {
    let Some(owner) = at.graph.numbered_space(number.space) else {
        return Ok(Vec::new());
    };
    let threads = listed_threads(at, owner).await?;
    let numbered = threads.iter().any(|thread| thread.number == number);
    Ok(numbered
        .then(|| graph::space_candidate(owner))
        .into_iter()
        .collect())
}

/// The spaces owning the PR `url`'s branch: those that link it as their
/// own work, and the workspaces on its head branch.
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

/// The threads the space `id` numbers that the caller reads: those another
/// machine reported of it, or those this machine lists, without the
/// threads it only takes part in.
async fn threads(at: &Stepping<'_>, id: &SpaceId) -> Result<Vec<Candidate>> {
    let Some(space) = at.graph.space(id) else {
        return Ok(Vec::new());
    };
    let threads = listed_threads(at, space).await?;
    Ok((threads.iter())
        .filter(|thread| thread.number.space == space.number)
        .map(|thread| Candidate {
            holds: states::of_thread(thread),
            ..numbered(ItemKind::Thread, thread.number)
        })
        .collect())
}

/// The threads of `space` another machine reported, or else those this
/// machine lists for the caller.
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

/// The approval requests `space` numbers, as [`threads`] reads them.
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
        selector,
        entity,
        holds: Vec::new(),
    }
}

pub(crate) fn alert(alert: &Alert) -> Candidate {
    let number = alert.id.unsigned_abs();
    Candidate {
        selector: Selector::Alert(number),
        entity: Entity::Alert { number },
        holds: vec![states::of_alert(alert.read)],
    }
}

/// The issues or PRs of `registered`'s forge in the states the named
/// filters reach.
async fn forge_items(
    at: &Stepping<'_>,
    registered: &RegisteredRepository,
    kind: ForgeKind,
) -> Result<Vec<Candidate>> {
    let items = listed(at, registered, kind).await?;
    item_candidates(at, registered, kind, items).await
}

/// The issues or PRs of `registered`'s forge, open only unless a named
/// filter reaches past them.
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

/// `items` of `registered`, with the states they match, a PR's checks
/// read only when a filter names them, from one listing of the
/// repository's runs.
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
    let number = registered.repository.number;
    Ok((items.into_iter())
        .map(|item| {
            let mut holds = states::of_item(&item);
            if kind == ForgeKind::Pr && at.names_checks() {
                holds.extend(states::of_pr_checks(&runs, item.number, item.pr.as_ref()));
            }
            graph::item_candidate(number, item.url, holds)
        })
        .collect())
}

/// How many forge reads of linked items run at once.
const CONCURRENT_READS: usize = 8;

/// The items `urls` of registered repositories, with the states the named
/// filters read from the forge, read a few at once.
async fn linked_items(at: &Stepping<'_>, urls: Vec<ItemRef>) -> Result<Vec<Candidate>> {
    let mut linked = Vec::new();
    let mut unnamed = Vec::new();
    for url in urls {
        let Some(number) = at.graph.repository_of(&url) else {
            unnamed.push(url);
            continue;
        };
        let registered = (at.graph.repository(number)).ok_or_else(|| unregistered(&url))?;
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
    Ok((linked.into_iter().zip(states))
        .map(|((registered, url), holds)| {
            graph::item_candidate(registered.repository.number, url, holds)
        })
        .collect())
}

/// The states the named filters read of `url`: its own, and a PR's checks,
/// from the runs the forge reports for it.
async fn own_states(
    at: &Stepping<'_>,
    registered: &RegisteredRepository,
    url: &ItemRef,
) -> Result<Vec<Filter>> {
    let mut holds = match at.names_state() {
        true => linked_states(at, registered, url).await?,
        false => Vec::new(),
    };
    if url.kind() == LinkKind::Pr && at.names_checks() {
        let runs = at.runs(registered, Some(url.number().get())).await?;
        holds.extend(states::of_checks(&runs));
    }
    Ok(holds)
}

/// The state the forge reports of the issue, PR or run `url`.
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

/// The PR `url` of `registered`, with where its head is.
async fn read_pull(
    at: &Stepping<'_>,
    registered: &RegisteredRepository,
    url: &ItemRef,
) -> Result<shoal_forge_types::PullRequest> {
    let id = forge_here(registered)?;
    let number = url.number().get();
    at.daemon.forge().pull(at.caller, id, number).await
}

/// The issue or PR `url` of `registered`, as its forge reports it now.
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

/// The ID of `registered`, whose forge this machine reads.
fn forge_here(
    registered: &RegisteredRepository,
) -> Result<&shoal_ids::repository_ids::RepositoryId> {
    match registered.here {
        true => Ok(&registered.repository.id),
        false => bail!(
            "{} is registered on another machine, whose forge this machine does not read",
            Selector::Repository(registered.repository.number)
        ),
    }
}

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

/// Why the alerts about an entity of `kind` cannot be listed.
fn unrecorded_subjects(kind: Kind) -> String {
    format!(
        "Shoal does not record which alerts are about {} {kind} yet",
        match kind.noun().starts_with(['a', 'e', 'i', 'o', 'u']) {
            true => "an",
            false => "a",
        }
    )
}
