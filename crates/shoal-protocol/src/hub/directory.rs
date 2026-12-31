//! The hub's directory lists each space ID under one machine, the first to
//! report it.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{
    member_ids::{MemberId, MemberNumber},
    repository_ids::{RepositoryId, RepositoryNumber},
    space_ids::{SpaceId, SpaceNumber},
};
use shoal_refs::BranchName;

use super::Member;
use crate::{
    approvals::ApprovalRequest,
    config::modes::ModeName,
    forge::items::{link::LinkKind, reference::ItemRef},
    list_status::ListStatus,
    model::{HiddenSpaces, ItemRole, OwnedItem, RefWorktree},
    progress::Progress,
    space_names::{SpaceName, SpaceSelector},
    threads::Thread,
    time::UnixTime,
};

mod selection;

pub use selection::Offered;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SpaceSummary {
    #[serde(default, skip_serializing_if = "crate::labels::Labels::is_empty")]
    #[schemars(with = "Vec<String>")]
    pub labels: crate::labels::Labels,
    pub id: SpaceId,
    /// Its number, from the hub's one sequence across its machines.
    pub number: SpaceNumber,
    pub name: SpaceName,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<RefWorktree>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<RepositoryOrigin>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<crate::model::SpaceTask>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    pub parent: SpaceId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<ModeName>,
    pub status: ListStatus,
    /// Its state, as its machine derived it; none in the tree a machine
    /// last knew, which lists it while the hub cannot be reached.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space_state: Option<crate::space_state::SpaceState>,
    /// Whether it has an agent, which receives what the spaces below it
    /// pass up and decides their requests.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub agent: bool,
    /// The name of the agent that runs there, as `--agent` takes it, while
    /// one runs that Shoal did not stop.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub running: Option<crate::agent::Agent>,
    /// Whether `shoal stop --all` there would stop it: it runs an
    /// execution, an agent's restore is queued or requested, or an agent
    /// launch waits to start in it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stoppable: bool,
    /// Whether its agent can still report on its own to the space above:
    /// it runs, its execution is recorded, or it waits in the agent queue.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub works: bool,
    /// Whether it watches an open PR or a CI run that has not finished,
    /// whose activity reaches the agent it passes its activity up to.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub awaits_activity: bool,
    /// Whether it has saved watches, whose alerts start turns of its agent.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub watches: bool,
    /// Whether it has an agent of its own, running or not, which keeps the
    /// activity of the spaces below it from passing further up.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub own_agent: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resumable: Option<Resumable>,
    /// Its effective permissions, which narrow those of the spaces below it
    /// on other machines.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permissions: Option<crate::config::permissions::Permissions>,
    /// For a space without a repository, whose permissions resolve in the
    /// repository of each action: its tree's modes, from the top down.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub chat_modes: Vec<crate::hub::routing::ChainedMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<Progress>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub threads: Vec<Thread>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub approvals: Vec<ApprovalRequest>,
    /// On an intermittent machine, which keeps its spaces' packages on the
    /// hub: since when it has changes the hub's package of it lacks; none
    /// while that package is current.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unsent_since: Option<UnixTime>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<OwnedItem>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub planning: Option<ItemRef>,
    /// Its branch while it is a workspace whose work is not done, which
    /// other machines check their own workspaces' branches against.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unfinished: Option<Box<UnfinishedBranch>>,
    /// Whether it waits in the hub's pool, which keeps its only record,
    /// for a machine to claim it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pooled: bool,
    /// The priority set on it, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<crate::priority::Priority>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct UnfinishedBranch {
    pub branch: BranchName,
    /// The workspaces its branch builds on, nearest first, as its machine
    /// records them: a done one stays in the stack until it merges.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stack: Vec<SpaceId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr: Option<String>,
    /// When its workspace was created, which tells the younger of two.
    pub started_at: UnixTime,
}

impl SpaceSummary {
    /// Whether its machine last reported it [moved
    /// away](crate::space_state::Presence::moved_away).
    pub fn moved_away(&self) -> bool {
        (self.space_state.as_ref()).is_some_and(|state| state.presence.moved_away())
    }

    pub fn worked_issues(&self) -> impl Iterator<Item = &ItemRef> {
        let done = (self.space_state.as_ref()).is_some_and(|state| state.work.done.is_some());
        self.assigned(LinkKind::Issue).filter(move |_| !done)
    }

    pub fn assigned_prs(&self) -> impl Iterator<Item = &ItemRef> {
        self.assigned(LinkKind::Pr)
    }

    fn assigned(&self, kind: LinkKind) -> impl Iterator<Item = &ItemRef> {
        (self.items.iter())
            .filter(move |item| item.role == ItemRole::Assigned && item.url.kind() == kind)
            .map(|item| &item.url)
    }
}

/// A repository as every machine tells it: by its origin, never by the ID
/// each machine gives it, with the name its machine shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RepositoryOrigin {
    /// The key of the origin its machine recorded, which `shoal move` matches
    /// repositories by; none for a checkout without one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<crate::repository::OriginKey>,
    /// The URL its origin remote is fetched from, which a machine without
    /// the repository clones.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RegisteredRepository {
    pub id: RepositoryId,
    /// Its number: in a machine's report, the one the machine gives it; in
    /// the hub's directory, the one the hub gave it.
    pub number: RepositoryNumber,
    #[serde(flatten)]
    pub repository: RepositoryOrigin,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shared: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ListedRepository {
    pub machine: MemberId,
    #[serde(flatten)]
    pub repository: RegisteredRepository,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Report {
    /// Every space it has, which replaces what the hub had for it, as a
    /// machine sends once its link opens.
    Whole(Vec<SpaceSummary>),
    Changes {
        changed: Vec<SpaceSummary>,
        removed: Vec<SpaceId>,
    },
}

impl Report {
    pub fn on_hub_clock(mut self, clocks: super::dark::Clocks) -> Self {
        let summaries = match &mut self {
            Self::Whole(summaries) => summaries,
            Self::Changes { changed, .. } => changed,
        };
        for summary in summaries {
            summary.unsent_since = summary.unsent_since.map(|since| clocks.on_hub(since));
        }
        self
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Listed {
    pub machine: MemberId,
    #[serde(flatten)]
    pub space: SpaceSummary,
    pub reported_at: UnixTime,
}

/// A space a machine claimed that none of its reports lists yet, such as
/// a pooled start the machine recorded before its first report.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Claimed {
    pub machine: MemberId,
    pub space: SpaceId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<SpaceNumber>,
}

impl Claimed {
    /// Whether `selector` names the space, by its ID or by the number the
    /// hub keeps for it.
    pub fn selected_by(&self, selector: &SpaceSelector) -> bool {
        match self.number {
            Some(number) => selector.selects(&self.space, number),
            None => selector.given_id() == Some(&self.space),
        }
    }
}

/// The spaces that go on away from one machine, as the hub's directory
/// lists them: on other machines or in its pool, and claimed by other
/// machines that have yet to report them.
#[derive(Debug, Clone, Default)]
pub struct SpacesAway {
    pub completed: Vec<SpaceId>,
    pub listed: Vec<Listed>,
    pub claimed: Vec<Claimed>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SpaceOwner {
    pub machine: Member,
    pub space: SpaceSelector,
    pub moved_away: bool,
}

/// A space ID a second machine reports while another owns it. The hub
/// lists and routes to the owner's space only, until it ends there.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Conflict {
    pub space: SpaceId,
    pub name: SpaceName,
    pub owner: MemberId,
    pub copy: MemberId,
    pub since: UnixTime,
}

shoal_states::states! {
    Resumable: Variants {
        /// Stopped work or last sessions, its assignment not done, which
        /// `shoal resume --all` resumes.
        Saved => "saved",
        /// Stopped work or last sessions of a space whose assignment is
        /// done, which a resume takes only for a space named or picked.
        Done => "done",
        /// Only a launch that failed to start, which a resume queues again
        /// only for a space named or picked.
        FailedLaunch => "failed_launch",
    }
}

shoal_states::states! {
    Keeps: Variants {
        Record => "record",
        Files => "files",
        Completion => "completion",
        PendingRestore => "pending_restore",
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Kept {
    pub space: SpaceId,
    pub machine: MemberId,
    pub keeps: Keeps,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct KeptRemoved {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub restored: Vec<SpaceId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub completed: Vec<SpaceId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub records: Vec<SpaceId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<SpaceId>,
}

impl KeptRemoved {
    pub fn is_empty(&self) -> bool {
        self.restored.is_empty()
            && self.completed.is_empty()
            && self.records.is_empty()
            && self.files.is_empty()
    }

    pub fn of(&self, keeps: Keeps) -> &[SpaceId] {
        match keeps {
            Keeps::Record => &self.records,
            Keeps::Files => &self.files,
            Keeps::Completion => &self.completed,
            Keeps::PendingRestore => &self.restored,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct Directory {
    pub machines: Vec<Member>,
    pub spaces: Vec<Listed>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conflicts: Vec<Conflict>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub repositories: Vec<ListedRepository>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kept: Vec<Kept>,
    /// The spaces that wait in the hub's pool, which no machine records
    /// yet, each listed under the hub's machine.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pooled: Vec<Listed>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub claimed: Vec<Claimed>,
}

impl Directory {
    /// The machine that claims the space `selector` names while no report
    /// lists it yet.
    pub fn claimant(&self, selector: &SpaceSelector) -> Option<&MemberId> {
        (self.claimed.iter())
            .find(|claimed| claimed.selected_by(selector))
            .map(|claimed| &claimed.machine)
    }
}

impl Listed {
    /// Whether it goes on away from the machine `here`: another machine
    /// has it, or it waits in the hub's pool, which the hub's machine lists
    /// but does not run.
    pub fn away_from(&self, here: &MemberId) -> bool {
        self.space.pooled || &self.machine != here
    }

    /// The space without its threads and approval requests, which it
    /// never copies.
    pub fn without_requests(&self) -> Self {
        let space = &self.space;
        Self {
            machine: self.machine.clone(),
            space: SpaceSummary {
                labels: space.labels.clone(),
                id: space.id.clone(),
                number: space.number,
                name: space.name.clone(),
                worktree: space.worktree.clone(),
                repository: space.repository.clone(),
                task: space.task,
                hidden: space.hidden,
                parent: space.parent.clone(),
                mode: space.mode.clone(),
                status: space.status,
                space_state: space.space_state.clone(),
                agent: space.agent,
                running: space.running.clone(),
                stoppable: space.stoppable,
                works: space.works,
                awaits_activity: space.awaits_activity,
                watches: space.watches,
                own_agent: space.own_agent,
                resumable: space.resumable,
                permissions: space.permissions,
                chat_modes: space.chat_modes.clone(),
                progress: space.progress.clone(),
                threads: Vec::new(),
                approvals: Vec::new(),
                unsent_since: space.unsent_since,
                planning: space.planning.clone(),
                items: space.items.clone(),
                unfinished: space.unfinished.clone(),
                pooled: space.pooled,
                priority: space.priority,
            },
            reported_at: self.reported_at,
        }
    }
}

impl Directory {
    pub fn shown_spaces(&self, hidden: HiddenSpaces) -> impl Iterator<Item = &Listed> {
        (self.spaces.iter())
            .filter(move |listed| hidden.shows(listed.space.hidden))
            .chain(&self.pooled)
    }

    pub fn tree_spaces(&self) -> impl Iterator<Item = &Listed> {
        self.spaces.iter().chain(&self.pooled)
    }

    pub fn machine(&self, id: &MemberId) -> Option<&Member> {
        self.machines.iter().find(|machine| &machine.id == id)
    }

    pub fn named_machine(&self, named: &str) -> Result<&Member, String> {
        named_member(&self.machines, named)
    }
}

/// The member of `machines` that `named` names by its ID, its number or its
/// name.
pub fn named_member<'a>(machines: &'a [Member], named: &str) -> Result<&'a Member, String> {
    let machines = || machines.iter();
    let unknown = || format!("the network has no machine {named}; shoal network ls lists them");
    if let Some(machine) = machines().find(|machine| machine.id.as_str() == named) {
        return Ok(machine);
    }
    if let Some(digits) = shoal_selectors::Kind::Machine.digits(named) {
        let number = digits.parse::<MemberNumber>().ok();
        return machines()
            .find(|machine| Some(machine.number) == number)
            .ok_or_else(unknown);
    }
    let mut found = machines().filter(|machine| machine.name == named);
    match (found.next(), found.next()) {
        (Some(machine), None) => Ok(machine),
        (Some(_), Some(_)) => Err(format!(
            "several machines are named {named}; name one by the number shoal network ls shows"
        )),
        (None, _) => Err(unknown()),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct HubView {
    pub machine: MemberId,
    #[serde(flatten)]
    pub directory: Directory,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub below_elsewhere: Vec<(SpaceId, SpaceId)>,
}

/// A piece of a [`HubView`], which a response carries in pages, since the
/// spaces of every machine may not fit in one frame, nor one space's
/// threads and approval requests.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[expect(clippy::large_enum_variant, reason = "a view holds a few spaces")]
pub enum ViewPart {
    /// This machine's ID at the hub, which comes first.
    Here(MemberId),
    Machine(Member),
    /// A space without its threads and approval requests, which follow
    /// it.
    Space(Listed),
    Thread(Box<Thread>),
    Approval(ApprovalRequest),
    Conflict(Conflict),
    BelowElsewhere(SpaceId, SpaceId),
    Pooled(Listed),
}

impl HubView {
    pub fn into_parts(self) -> Vec<ViewPart> {
        let Directory {
            machines,
            spaces,
            conflicts,
            repositories: _,
            // A view leaves them out.
            kept: _,
            claimed: _,
            pooled,
        } = self.directory;
        let below = self.below_elsewhere.into_iter();
        (std::iter::once(ViewPart::Here(self.machine)))
            .chain(machines.into_iter().map(ViewPart::Machine))
            .chain(spaces.into_iter().flat_map(space_parts))
            .chain(conflicts.into_iter().map(ViewPart::Conflict))
            .chain(below.map(|(space, parent)| ViewPart::BelowElsewhere(space, parent)))
            .chain(pooled.into_iter().map(ViewPart::Pooled))
            .collect()
    }

    /// The view `parts` hold, in the order [`Self::into_parts`] gives them;
    /// none for no parts, from a machine that takes no part in a hub.
    pub fn from_parts(parts: Vec<ViewPart>) -> anyhow::Result<Option<Self>> {
        let mut parts = parts.into_iter();
        let machine = match parts.next() {
            None => return Ok(None),
            Some(ViewPart::Here(machine)) => machine,
            Some(_) => anyhow::bail!("a hub view starts with this machine's ID"),
        };
        let mut directory = Directory::default();
        let mut below_elsewhere = Vec::new();
        for part in parts {
            match part {
                ViewPart::Here(_) => anyhow::bail!("a hub view names this machine once"),
                ViewPart::Machine(member) => directory.machines.push(member),
                ViewPart::Space(listed) => directory.spaces.push(listed),
                ViewPart::Thread(thread) => {
                    numbering(&mut directory, &thread)?.threads.push(*thread)
                }
                ViewPart::Approval(request) => asking(&mut directory, &request.space_id)?
                    .approvals
                    .push(request),
                ViewPart::Conflict(conflict) => directory.conflicts.push(conflict),
                ViewPart::BelowElsewhere(space, parent) => below_elsewhere.push((space, parent)),
                ViewPart::Pooled(listed) => directory.pooled.push(listed),
            }
        }
        Ok(Some(Self {
            machine,
            directory,
            below_elsewhere,
        }))
    }
}

fn space_parts(mut listed: Listed) -> Vec<ViewPart> {
    let threads = std::mem::take(&mut listed.space.threads);
    let approvals = std::mem::take(&mut listed.space.approvals);
    (std::iter::once(ViewPart::Space(listed)))
        .chain(
            threads
                .into_iter()
                .map(|thread| ViewPart::Thread(Box::new(thread))),
        )
        .chain(approvals.into_iter().map(ViewPart::Approval))
        .collect()
}

/// The space `id` that a request follows: the last one `directory` took.
fn asking<'a>(directory: &'a mut Directory, id: &SpaceId) -> anyhow::Result<&'a mut SpaceSummary> {
    match directory.spaces.last_mut() {
        Some(listed) if &listed.space.id == id => Ok(&mut listed.space),
        _ => anyhow::bail!("a hub view sends a request after its space {id}"),
    }
}

/// The space that `thread` follows: the last one `directory` took, which
/// numbers it, since a machine reports a thread under each of its spaces
/// that does.
fn numbering<'a>(
    directory: &'a mut Directory,
    thread: &crate::threads::Thread,
) -> anyhow::Result<&'a mut SpaceSummary> {
    match directory.spaces.last_mut() {
        Some(listed)
            if thread.space_id == listed.space.id
                || thread.number_of(&listed.space.id).is_some() =>
        {
            Ok(&mut listed.space)
        }
        _ => anyhow::bail!(
            "a hub view sends thread {} after a space that numbers it",
            thread.number.thread()
        ),
    }
}

#[cfg(test)]
mod tests;
