use anyhow::Result;
use shoal_daemon_base::callers::reach::Question;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::alerts::Alert;
use shoal_protocol::approvals::{ApprovalRequest, DecisionStatus};
use shoal_protocol::entities::Candidate;
use shoal_protocol::model::{LinkedItem, Repository, Space, SpaceLinks};
use shoal_protocol::protocol::AlertsFor;
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::threads::{Thread, ThreadState};
use shoal_selectors::{Kind, RepositoryItem, Selector, SpaceItem};

use super::{Manager, scope::Caller};

/// How many of the caller's unread alerts complete, the newest.
const ALERTS: u32 = 100;

/// How long the repository's origin may take to read, well within the
/// completion's limit; a later origin completes every linked item.
const ORIGIN_READ: std::time::Duration = std::time::Duration::from_millis(100);

/// What a selector being typed asks for: entities of `kinds` after
/// `owner`, else in the context of the space `context`, whose items are
/// those of the registered repository `repository` where the command
/// names one.
pub(crate) struct Asked<'a> {
    pub kinds: &'a [Kind],
    pub owner: Option<Selector>,
    pub context: Option<&'a SpaceId>,
    pub repository: Option<RepositoryId>,
}

/// What the daemon holds of what the caller reads, which candidates come
/// from: the spaces and repositories, the origin URL of the repository
/// that numbers items, the threads and approval requests of the space that
/// numbers them, and the caller's unread alerts.
#[derive(Default)]
pub(crate) struct Held {
    pub spaces: Vec<Space>,
    pub repositories: Vec<Repository>,
    /// None where the checkout names no origin, or did not answer in time.
    pub origin: Option<String>,
    pub threads: Vec<Thread>,
    pub approvals: Vec<ApprovalRequest>,
    pub alerts: Vec<Alert>,
}

/// Where the items asked for are numbered: the space numbering threads
/// and approval requests and the repository numbering issues, PRs and CI
/// runs. An owner names one; without one, the context space and its
/// repository number them.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Numbering {
    pub space: Option<Space>,
    pub repository: Option<RepositoryId>,
}

impl Manager {
    /// The entities that complete what `asked` asks for, from the view and
    /// the records this machine keeps, without asking the forge or the hub.
    pub(crate) async fn selector_candidates(
        &self,
        caller: &Caller,
        asked: Asked<'_>,
    ) -> Result<Vec<Candidate>> {
        let spaces = self.shown_spaces(caller, Question::Read).await?;
        let repositories = self.repositories.list();
        let numbering = numbering(&spaces, &repositories, &asked);
        let numbered = (numbering.space.as_ref()).map(|space| SpaceSelector::id(&space.id));
        let wants = |kind| asked.kinds.contains(&kind);
        let source = (repositories.iter())
            .find(|repository| Some(&repository.id) == numbering.repository.as_ref())
            .map(|repository| repository.source.clone());
        let mut held = Held {
            spaces,
            repositories,
            ..Held::default()
        };
        if let Some(source) = source.filter(|_| asked.kinds.iter().any(numbers_items)) {
            held.origin = origin_in_time(&source).await;
        }
        if let Some(space) = numbered.as_ref().filter(|_| wants(Kind::Thread)) {
            held.threads = self.readable_threads(caller, space).await?;
        }
        if let Some(space) = numbered.as_ref().filter(|_| wants(Kind::Approval)) {
            held.approvals = self.shown_approvals(Some(space)).await?;
        }
        if wants(Kind::Alert) && asked.owner.is_none() {
            held.alerts = self.unread_alerts(caller).await?;
        }
        Ok(candidates(&held, &numbering, &asked))
    }
}

impl Manager {
    /// The open threads `space` takes part in that `caller` reads: without
    /// a pending review's comments, which stay with the spaces that read
    /// them.
    async fn readable_threads(
        &self,
        caller: &Caller,
        space: &SpaceSelector,
    ) -> Result<Vec<Thread>> {
        let mut readable = Vec::new();
        for thread in self.shown_threads(Some(space), ThreadState::Open).await? {
            if (self.coordination)
                .reads_held(self, caller, &thread)
                .await?
            {
                readable.push(thread);
            }
        }
        Ok(readable)
    }

    /// The newest of `caller`'s unread alerts.
    async fn unread_alerts(&self, caller: &Caller) -> Result<Vec<Alert>> {
        let kept = self.shown_alerts().await?;
        let unread = (AlertsFor::Every, true, ALERTS);
        (self.coordination)
            .listed_alerts(self, caller, unread, None, kept)
            .await
    }
}

/// The origin URL of the checkout `source`, or none where it names none or
/// does not answer within [`ORIGIN_READ`].
async fn origin_in_time(source: &str) -> Option<String> {
    let origins = shoal_git::origins();
    let origin = tokio::time::timeout(ORIGIN_READ, origins.source_url(source)).await;
    origin.ok().and_then(Result::ok).flatten()
}

/// Where `asked`'s items are numbered, among the `spaces` the caller
/// reads and the `repositories` registered here.
pub(crate) fn numbering(spaces: &[Space], repositories: &[Repository], asked: &Asked) -> Numbering {
    let space = |found: Option<&Space>| found.filter(|space| !space.hidden).cloned();
    match asked.owner {
        None => {
            let context = asked.context;
            let space = space(spaces.iter().find(|space| Some(&space.id) == context));
            let repository =
                (asked.repository.clone()).or_else(|| space.as_ref()?.repository_id().cloned());
            Numbering { space, repository }
        }
        Some(Selector::Space(number)) => Numbering {
            space: space(spaces.iter().find(|space| space.number == number)),
            repository: None,
        },
        Some(Selector::Repository(number)) => Numbering {
            space: None,
            repository: (repositories.iter())
                .find(|repository| repository.number == number)
                .map(|repository| repository.id.clone()),
        },
        Some(_) => Numbering::default(),
    }
}

/// The entities of `held` that complete `asked`, each by its selector as
/// the caller types it: with the owner it typed, else without one.
pub(crate) fn candidates(held: &Held, numbering: &Numbering, asked: &Asked) -> Vec<Candidate> {
    let mut found: Vec<Candidate> = (asked.kinds.iter())
        .flat_map(|kind| of_kind(held, numbering, asked.owner, *kind))
        .collect();
    found.sort_by_key(|candidate| candidate.selector);
    found.dedup_by_key(|candidate| candidate.selector);
    found
}

fn of_kind(
    held: &Held,
    numbering: &Numbering,
    owner: Option<Selector>,
    kind: Kind,
) -> Vec<Candidate> {
    let alone = owner.is_none();
    match kind {
        Kind::Space if alone => (held.spaces.iter())
            .filter(|space| !space.hidden)
            .map(|space| candidate(Selector::Space(space.number), space.name.to_string()))
            .collect(),
        Kind::Repository if alone => (held.repositories.iter())
            .map(|repository| {
                let name = repository.display_name().to_owned();
                candidate(Selector::Repository(repository.number), name)
            })
            .collect(),
        Kind::Alert if alone => (once_each(&held.alerts).into_iter())
            .map(|alert| candidate(Selector::Alert(alert.id.unsigned_abs()), alert_line(alert)))
            .collect(),
        Kind::Issue | Kind::Pr | Kind::Ci => match &numbering.repository {
            Some(repository) => items(held, repository, owner, kind),
            None => Vec::new(),
        },
        Kind::Thread | Kind::Approval => match &numbering.space {
            Some(space) => numbered_in(held, space, kind),
            None => Vec::new(),
        },
        Kind::Space | Kind::Repository | Kind::Alert => Vec::new(),
        Kind::Machine | Kind::Post | Kind::Review => Vec::new(),
    }
}

fn candidate(selector: Selector, name: String) -> Candidate {
    Candidate { selector, name }
}

/// `alerts` without the repeats of one that several recipients have.
fn once_each(alerts: &[Alert]) -> Vec<&Alert> {
    let mut seen = std::collections::HashSet::new();
    let once = alerts.iter().filter(|alert| seen.insert(alert.id));
    once.collect()
}

fn alert_line(alert: &Alert) -> String {
    alert.message.lines().next().unwrap_or_default().to_owned()
}

/// Whether the forge numbers entities of `kind` in a repository.
fn numbers_items(kind: &Kind) -> bool {
    matches!(kind, Kind::Issue | Kind::Pr | Kind::Ci)
}

/// The issues, PRs or CI runs of `kind` that the spaces of `repository`
/// link, of its origin where it is known, since a space may also link
/// another repository's.
fn items(
    held: &Held,
    repository: &RepositoryId,
    owner: Option<Selector>,
    kind: Kind,
) -> Vec<Candidate> {
    let spaces: Vec<&Space> = (held.spaces.iter())
        .filter(|space| space.repository_id() == Some(repository))
        .collect();
    let number = owner.and_then(|owner| match owner {
        Selector::Repository(number) => Some(number),
        _ => None,
    });
    (spaces.iter())
        .flat_map(|space| linked(&space.links))
        .filter(|item| item.kind().selector_kind() == kind)
        .filter(|item| (held.origin.as_deref()).is_none_or(|origin| item.in_repository(origin)))
        .map(|item| item_candidate(item, number))
        .collect()
}

fn linked(links: &SpaceLinks) -> impl Iterator<Item = &LinkedItem> {
    (links.issues.iter())
        .chain(&links.prs)
        .chain(&links.opened)
        .chain(&links.related)
}

fn item_candidate(
    item: &LinkedItem,
    repository: Option<shoal_ids::repository_ids::RepositoryNumber>,
) -> Candidate {
    let number = RepositoryItem {
        repository,
        number: item.url.number().get(),
    };
    let name = (item.title.clone()).unwrap_or_else(|| item.url.url().to_owned());
    candidate(item.kind().item_selector(number), name)
}

/// The open threads or pending approval requests `space` numbers, with
/// its number, which a thread or approval request needs wherever the
/// command runs.
fn numbered_in(held: &Held, space: &Space, kind: Kind) -> Vec<Candidate> {
    let item = |number: u32| SpaceItem {
        space: Some(space.number),
        number,
    };
    match kind {
        Kind::Thread => (held.threads.iter())
            .filter_map(|thread| {
                let number = thread.number_of(&space.id).or_else(|| {
                    let canonical = thread.canonical();
                    (canonical.space == space.number).then_some(canonical)
                })?;
                let selector = Selector::Thread(item(number.item));
                Some(candidate(selector, thread.name.clone()))
            })
            .collect(),
        _ => (held.approvals.iter())
            .filter(|request| request.status == DecisionStatus::Pending)
            .filter(|request| request.number.space == space.number)
            .map(|request| {
                let selector = Selector::Approval(item(request.number.item));
                candidate(selector, request.name.clone())
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests;
