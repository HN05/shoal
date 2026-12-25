//! What resolving a selector reads of the subsystems that own each kind's
//! records.
use std::path::Path;

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::callers::Caller;
use shoal_daemon_base::callers::reach::Question;
use shoal_forge_types::PullRequest;
use shoal_forge_types::activity::status::PrStatus;
use shoal_forge_types::ci::run_action::Run;
use shoal_forge_types::ci::run_view::RunFilter;
use shoal_forge_types::ci::run_view::RunJob;
use shoal_forge_types::items::item::Item;
use shoal_forge_types::items::link::ItemKind as ForgeKind;
use shoal_forge_types::items::list::{Search, StateFilter};
use shoal_forge_types::items::reference::ItemInput;
use shoal_forge_types::items::{link::LinkKind, reference::ItemRef};
use shoal_ids::member_ids::{MemberId, MemberNumber};
use shoal_ids::repository_ids::{RepositoryId, RepositoryNumber};
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_protocol::alerts::Alert;
use shoal_protocol::approvals::ApprovalRequest;
use shoal_protocol::hub::Member;
use shoal_protocol::hub::directory::HubView;
use shoal_protocol::item_numbers::{ItemKind, ItemNumber};
use shoal_protocol::model::{Located, Space, Workspace};
use shoal_protocol::placement::snapshot::Capacity;
use shoal_protocol::protocol::{ItemContext, RepoTarget, RunsOf};
use shoal_protocol::refusal::Reason;
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::status_lines::QueuePlace;
use shoal_protocol::threads::{Thread, ThreadNumber, ThreadState};
use shoal_resolver::daemon::{
    Alerts, Daemon, Forge, FoundMachine, FoundRepository, FoundSpace, Listed, Machines, Measured,
    Numbered, NumberedItems, Place, Reach, Reached, RegisteredRepository, Repositories, Reviews,
    SpaceFacts, Spaces, TaskFacts,
};

use super::Manager;

mod facts;

impl Daemon for Manager {
    fn spaces(&self) -> &dyn Spaces {
        self
    }
    fn reach(&self) -> &dyn Reach {
        self
    }
    fn machines(&self) -> &dyn Machines {
        self
    }
    fn repositories(&self) -> &dyn Repositories {
        self
    }
    fn numbered_items(&self) -> &dyn NumberedItems {
        self
    }
    fn alerts(&self) -> &dyn Alerts {
        self
    }
    fn reviews(&self) -> &dyn Reviews {
        self
    }
    fn forge(&self) -> &dyn Forge {
        self
    }
}

/// What `found` gave, or none where it refused what it looked for as
/// absent.
fn unless_absent<T>(found: Result<T>) -> Result<Option<T>> {
    match found {
        Ok(found) => Ok(Some(found)),
        Err(error) if Reason::of(&error) == Some(Reason::NotFound) => Ok(None),
        Err(error) => Err(error),
    }
}

/// A space found here or on another machine; one there has no
/// repository of this machine's.
fn found_space(located: Located) -> FoundSpace {
    match located {
        Located::Here(space) => FoundSpace {
            repository: space.repository_id().cloned(),
            id: space.id,
            number: space.number,
            name: space.name,
        },
        Located::Elsewhere { space, .. } => FoundSpace {
            id: space.space.id,
            number: space.space.number,
            name: space.space.name,
            repository: None,
        },
    }
}

fn measured(capacity: Option<&Capacity>) -> Measured {
    Measured {
        memory_free: capacity.and_then(|capacity| capacity.memory_free),
        paused: capacity.is_some_and(|capacity| capacity.paused.is_some()),
    }
}

fn found_machine(member: Member) -> FoundMachine {
    let place = match member.is_alone() {
        true => Place::Alone,
        false => Place::Network {
            number: member.number,
            reported: measured(member.capacity.as_ref()),
        },
    };
    FoundMachine {
        id: member.id,
        name: member.name,
        online: member.connected,
        place,
    }
}

/// The hub's view `asked` gave, and why it gave none where the hub could
/// not be asked.
fn reached(asked: Result<Option<HubView>>) -> (Option<HubView>, Option<String>) {
    match asked {
        Ok(view) => (view, None),
        Err(error) => (None, Some(format!("{error:#}"))),
    }
}

/// The repository `id` of this machine, as a request names it.
fn checkout(id: &RepositoryId) -> RepoTarget {
    RepoTarget::from(ItemContext::Checkout(id.clone()))
}

impl Manager {
    /// Every space `caller` reads here, and those the hub lists on the
    /// other machines; only this machine's while the hub cannot be asked.
    async fn readable_spaces(&self, caller: &Caller) -> Result<Reached<SpaceFacts>> {
        let here = (self.spaces)
            .listed_spaces(self, caller, Question::Read)
            .await?;
        let (view, unreachable) = reached(self.hub.hub_view(self, caller, Question::Read).await);
        let repositories = self.repositories.list();
        let own = self.own_machine().await?;
        // A hidden task space, such as a seed build's, is in no set, as in
        // no listing.
        let state = self.store.state();
        let mut found: Vec<SpaceFacts> = (here.iter())
            .filter(|space| !space.hidden)
            .filter_map(|space| facts::here(&state, space, &own, &repositories))
            .collect();
        found.extend(view.iter().flat_map(facts::listed));
        Ok(Reached {
            members: found,
            unreachable,
        })
    }

    /// This machine's ID among the machines that selectors number, which
    /// holds while the hub cannot be reached.
    async fn own_machine(&self) -> Result<MemberId> {
        self.hub.selectable_here(self).await
    }

    async fn registered_repositories(&self) -> Result<Reached<RegisteredRepository>> {
        // All at once and in time, so a stalled checkout delays no set and
        // leaves only its own origin unknown.
        let repositories = self.repositories.list();
        let origins = shoal_git::origins();
        let reads =
            (repositories.iter()).map(|repository| origins.source_url_in_time(&repository.source));
        let urls = futures_util::future::join_all(reads).await;
        let local: Vec<_> = repositories.into_iter().zip(urls).collect();
        let (view, unreachable) = reached(self.hub.repositories_view(self).await);
        let own = self.own_machine().await?;
        let listed = (view.as_ref()).map_or(&[][..], |view| &view.directory.repositories);
        Ok(Reached {
            members: facts::registered(local, &own, listed),
            unreachable,
        })
    }

    async fn located_space(&self, selector: SpaceSelector) -> Result<Option<FoundSpace>> {
        let located = unless_absent(self.spaces.space_anywhere(self, &selector).await)?;
        Ok(located.map(found_space))
    }

    /// The task's space `selector` names, here or on another machine.
    async fn task_space(&self, selector: SpaceSelector) -> Result<Option<TaskFacts>> {
        let located = self.spaces.space_with_task_anywhere(self, &selector).await;
        Ok(match unless_absent(located)? {
            Some(Located::Here(space)) if space.task().is_some() => {
                let queued = self.agents.queue_entries(self).await?;
                let running = self.agents.running_builds(self).await?;
                facts::task_here(&space, &queued, &running)
            }
            Some(Located::Elsewhere { space, .. }) => facts::task_elsewhere(&space),
            Some(Located::Here(_)) | None => None,
        })
    }

    async fn found_repository(
        &self,
        selector: shoal_protocol::repository::Selector,
    ) -> Result<Option<FoundRepository>> {
        let repository = unless_absent(self.repositories.repository(selector).await)?;
        Ok(repository.map(|repository| FoundRepository {
            name: repository.display_name().to_owned(),
            id: repository.id,
            number: repository.number,
        }))
    }
}

impl Spaces for Manager {
    fn readable<'a>(&'a self, caller: &'a Caller) -> BoxFuture<'a, Result<Reached<SpaceFacts>>> {
        Box::pin(self.readable_spaces(caller))
    }

    fn numbered(&self, number: SpaceNumber) -> BoxFuture<'_, Result<Option<FoundSpace>>> {
        Box::pin(self.located_space(SpaceSelector::Number(number)))
    }

    fn space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<FoundSpace>>> {
        Box::pin(self.located_space(SpaceSelector::id(id)))
    }

    fn facts<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<SpaceFacts>>> {
        Box::pin(async move {
            let found = self.spaces.space(&SpaceSelector::id(id)).await;
            let Some(space) = unless_absent(found)? else {
                return Ok(None);
            };
            let own = self.own_machine().await?;
            let repositories = self.repositories.list();
            let state = self.store.state();
            Ok(facts::here(&state, &space, &own, &repositories))
        })
    }

    fn task(&self, number: SpaceNumber) -> BoxFuture<'_, Result<Option<TaskFacts>>> {
        Box::pin(self.task_space(SpaceSelector::Number(number)))
    }

    fn at_directory<'a>(
        &'a self,
        directory: &'a Path,
    ) -> BoxFuture<'a, Result<Option<FoundSpace>>> {
        Box::pin(async move {
            let spaces = (self.spaces)
                .listed_spaces(self, Caller::root(), Question::Read)
                .await?;
            let workspaces: Vec<_> = spaces.iter().filter_map(Space::to_workspace).collect();
            let Some(workspace) = Workspace::innermost(&workspaces, directory) else {
                return Ok(None);
            };
            let space = spaces.into_iter().find(|space| space.id == workspace.id);
            Ok(space.map(|space| found_space(Located::Here(Box::new(space)))))
        })
    }
}

impl Reach for Manager {
    fn ensure_reads<'a>(
        &'a self,
        caller: &'a Caller,
        id: &'a SpaceId,
        message: String,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin((self.coordination).ensure_reaches_named(
            self,
            caller,
            id,
            message,
            Question::Read,
        ))
    }
}

impl Machines for Manager {
    fn numbered(&self, number: MemberNumber) -> BoxFuture<'_, Result<Option<FoundMachine>>> {
        Box::pin(async move {
            let named = self
                .hub
                .named_machine(self, &number.get().to_string())
                .await;
            Ok(unless_absent(named)?.map(|named| found_machine(named.machine)))
        })
    }

    fn here(&self) -> BoxFuture<'_, Result<MemberId>> {
        Box::pin(self.own_machine())
    }

    fn machines(&self) -> BoxFuture<'_, Result<Vec<FoundMachine>>> {
        Box::pin(async move {
            let machines = self.hub.selectable_machines(self).await?;
            Ok(machines.into_iter().map(found_machine).collect())
        })
    }

    fn measure(&self) -> BoxFuture<'_, Result<Measured>> {
        Box::pin(async move {
            let capacity = self.agents.queue_room(self).await?;
            Ok(measured(Some(&capacity)))
        })
    }
}

impl Repositories for Manager {
    fn registered(&self) -> BoxFuture<'_, Result<Reached<RegisteredRepository>>> {
        Box::pin(self.registered_repositories())
    }

    fn numbered(&self, number: RepositoryNumber) -> BoxFuture<'_, Result<Option<FoundRepository>>> {
        let selector = shoal_protocol::repository::Selector::from(number.get().to_string());
        Box::pin(self.found_repository(selector))
    }

    fn at_directory<'a>(
        &'a self,
        directory: &'a Path,
    ) -> BoxFuture<'a, Result<Option<FoundRepository>>> {
        let repositories = self.repositories.list();
        let holding = (repositories.into_iter())
            .filter(|repository| directory.starts_with(&repository.path))
            .max_by_key(|repository| repository.path.components().count());
        Box::pin(async move {
            match holding {
                Some(repository) => self.repository(&repository.id).await,
                None => Ok(None),
            }
        })
    }

    fn repository<'a>(
        &'a self,
        id: &'a RepositoryId,
    ) -> BoxFuture<'a, Result<Option<FoundRepository>>> {
        let selector = shoal_protocol::repository::Selector::Id(id.clone());
        Box::pin(self.found_repository(selector))
    }

    fn item_at<'a>(
        &'a self,
        origin: &'a str,
        kind: LinkKind,
        number: u64,
    ) -> BoxFuture<'a, Result<ItemRef>> {
        Box::pin(async move {
            let forge = self.forges.forge(origin).await?;
            ItemRef::numbered(&forge, kind, number)
        })
    }

    fn item<'a>(
        &'a self,
        id: &'a RepositoryId,
        kind: LinkKind,
        number: u64,
    ) -> BoxFuture<'a, Result<ItemRef>> {
        Box::pin(async move {
            let repository = self.repositories.repository(id.clone()).await?;
            let forge = (self.links)
                .guarded_forge(
                    &repository.path,
                    "a selector of an item needs an origin remote",
                )
                .await?;
            ItemRef::numbered(&forge, kind, number)
        })
    }
}

impl NumberedItems for Manager {
    fn readable_kind<'a>(
        &'a self,
        caller: &'a Caller,
        number: ItemNumber,
    ) -> BoxFuture<'a, Result<Option<ItemKind>>> {
        Box::pin(self.coordination.readable_item_kind(self, caller, number))
    }

    fn threads<'a>(
        &'a self,
        caller: &'a Caller,
        id: &'a SpaceId,
    ) -> BoxFuture<'a, Result<Listed<Thread>>> {
        Box::pin(async move {
            let space = SpaceSelector::id(id);
            let listing = (self.coordination)
                .threads(self, caller, Some(&space), ThreadState::All, false)
                .await?;
            Ok(Listed {
                complete: listing.omitted == 0,
                members: listing.threads,
            })
        })
    }

    fn thread<'a>(
        &'a self,
        caller: &'a Caller,
        number: ItemNumber,
    ) -> BoxFuture<'a, Result<Thread>> {
        let number = ThreadNumber::Full(number);
        Box::pin(self.coordination.readable_thread(self, caller, number))
    }

    fn approvals<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Vec<ApprovalRequest>>> {
        Box::pin(async move {
            let space = SpaceSelector::id(id);
            self.coordination
                .approval_requests(self, Some(&space))
                .await
        })
    }

    fn approval(&self, number: ItemNumber) -> BoxFuture<'_, Result<ApprovalRequest>> {
        Box::pin(self.coordination.show_approval(number))
    }
}

impl Reviews for Manager {
    fn numbered<'a>(
        &'a self,
        caller: &'a Caller,
        space: &'a SpaceId,
        number: u32,
    ) -> BoxFuture<'a, Result<Numbered>> {
        Box::pin(async move {
            if !self.spaces.holds_space(&SpaceSelector::id(space)).await? {
                return Ok(Numbered::Elsewhere);
            }
            let Some(id) = self.reviews.numbered(space.clone(), number).await? else {
                return Ok(Numbered::Absent);
            };
            let review = self.reviews.review(self, id).await?;
            let seen = super::requests::reviews::seen_by(self, caller, review).await?;
            Ok(Numbered::Here(Box::new(seen)))
        })
    }
}

impl Alerts for Manager {
    fn holds<'a>(&'a self, caller: &'a Caller, number: u64) -> BoxFuture<'a, Result<bool>> {
        Box::pin(async move {
            let every = shoal_protocol::protocol::AlertsFor::Every;
            let alerts = (self.coordination)
                .alerts_for(self, caller, every, false, u32::MAX)
                .await?;
            Ok(alerts.iter().any(|alert| alert.id.unsigned_abs() == number))
        })
    }

    fn held<'a>(&'a self, caller: &'a Caller) -> BoxFuture<'a, Result<Vec<Alert>>> {
        let every = shoal_protocol::protocol::AlertsFor::Every;
        Box::pin((self.coordination).alerts_for(self, caller, every, false, u32::MAX))
    }
}

impl Forge for Manager {
    fn items<'a>(
        &'a self,
        caller: &'a Caller,
        id: &'a RepositoryId,
        kind: ForgeKind,
        state: StateFilter,
    ) -> BoxFuture<'a, Result<Listed<Item>>> {
        Box::pin(async move {
            let search = Search {
                state,
                ..Search::every_open()
            };
            let items = (self.links)
                .list_items(self, &checkout(id), kind, &search, caller)
                .await?;
            Ok(Listed {
                complete: items.len() < search.limit,
                members: items,
            })
        })
    }

    fn item<'a>(
        &'a self,
        caller: &'a Caller,
        id: &'a RepositoryId,
        kind: ForgeKind,
        number: u64,
    ) -> BoxFuture<'a, Result<Item>> {
        Box::pin(async move {
            (self.links)
                .read_item(self, &checkout(id), kind, number, caller)
                .await
        })
    }

    fn pull<'a>(
        &'a self,
        caller: &'a Caller,
        id: &'a RepositoryId,
        number: u64,
    ) -> BoxFuture<'a, Result<PullRequest>> {
        Box::pin(async move {
            let context = ItemContext::Checkout(id.clone());
            let item = ItemInput::Number(number);
            (self.links)
                .pull_request(self, &context, &item, caller)
                .await
        })
    }

    fn runs<'a>(
        &'a self,
        caller: &'a Caller,
        id: &'a RepositoryId,
        pull: Option<u64>,
    ) -> BoxFuture<'a, Result<Listed<Run>>> {
        Box::pin(async move {
            let of = match pull {
                Some(number) => RunsOf::Pull(ItemInput::Number(number)),
                None => RunsOf::EveryBranch,
            };
            let filter = RunFilter {
                branch: None,
                workflow: None,
                commit: None,
                limit: shoal_forge::ci::run_view::MAX_RUNS,
            };
            let limit = filter.limit;
            let runs = (self.links)
                .list_ci_runs(self, &checkout(id), of, filter, caller)
                .await?;
            Ok(Listed {
                complete: runs.len() < limit,
                members: runs,
            })
        })
    }

    fn run<'a>(
        &'a self,
        caller: &'a Caller,
        id: &'a RepositoryId,
        number: u64,
    ) -> BoxFuture<'a, Result<Run>> {
        Box::pin(async move {
            let input = ItemInput::Number(number);
            (self.links)
                .view_ci_run(self, &checkout(id), input, caller)
                .await
        })
    }

    fn run_jobs<'a>(
        &'a self,
        caller: &'a Caller,
        id: &'a RepositoryId,
        number: u64,
    ) -> BoxFuture<'a, Result<Vec<RunJob>>> {
        Box::pin(async move {
            let input = ItemInput::Number(number);
            (self.links)
                .ci_run_jobs(self, &checkout(id), input, caller)
                .await
        })
    }

    fn sub_issues<'a>(
        &'a self,
        caller: &'a Caller,
        id: &'a RepositoryId,
        number: u64,
    ) -> BoxFuture<'a, Result<Vec<ItemRef>>> {
        Box::pin(async move {
            (self.links)
                .sub_issues(self, &checkout(id), number, caller)
                .await
        })
    }

    fn parent_issues<'a>(
        &'a self,
        caller: &'a Caller,
        id: &'a RepositoryId,
        number: u64,
    ) -> BoxFuture<'a, Result<Vec<ItemRef>>> {
        Box::pin(async move {
            (self.links)
                .parent_issues(self, &checkout(id), number, caller)
                .await
        })
    }

    fn pr_status<'a>(
        &'a self,
        caller: &'a Caller,
        id: &'a RepositoryId,
        number: u64,
    ) -> BoxFuture<'a, Result<PrStatus>> {
        Box::pin(async move {
            let context = ItemContext::Checkout(id.clone());
            let item = ItemInput::Number(number);
            (self.links).pr_status(self, &context, &item, caller).await
        })
    }

    fn queued_prs<'a>(&'a self, id: &'a RepositoryId) -> BoxFuture<'a, Result<Vec<u64>>> {
        Box::pin(self.links.queued_pulls(self, id))
    }

    fn pr_queue_place<'a>(
        &'a self,
        id: &'a RepositoryId,
        item: &'a Item,
    ) -> BoxFuture<'a, Result<Option<QueuePlace>>> {
        Box::pin(self.links.pull_queue_place(self, id, item))
    }
}
