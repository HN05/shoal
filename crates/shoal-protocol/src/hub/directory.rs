//! The hub's directory of every joined machine's spaces. It lists each space
//! ID under one machine, the first to report it.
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
    space_names::SpaceName,
    threads::Thread,
    time::UnixTime,
};

mod selection;

pub use selection::Offered;

/// A space as the machine that owns it reports it to the hub.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SpaceSummary {
    pub id: SpaceId,
    /// Its number, from the hub's one sequence across its machines.
    pub number: SpaceNumber,
    pub name: SpaceName,
    /// The worktree it owns; none for a space without one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<RefWorktree>,
    /// Its repository; none for a chat without one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<RepositoryOrigin>,
    /// The task its machine records it for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<crate::model::SpaceTask>,
    /// Whether lists, the inbox and pickers leave it out.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    /// The space above it, which may run on another machine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<SpaceId>,
    /// The mode its latest agent started in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<ModeName>,
    /// What lists show it doing.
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
    /// Whether it has an agent of its own, running or not, which keeps the
    /// activity of the spaces below it from passing further up.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub own_agent: bool,
    /// What `shoal resume` brings back in it; none when nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resumable: Option<Resumable>,
    /// Its effective permissions, which narrow those of the spaces below it
    /// on other machines.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permissions: Option<crate::config::permissions::Permissions>,
    /// For a chat without a repository, whose permissions resolve in the
    /// repository of each action: its tree's modes, from the top down.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub chat_modes: Vec<crate::hub::routing::ChainedMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<Progress>,
    /// The open threads numbered in it that have a post.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub threads: Vec<Thread>,
    /// Its pending approval requests.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub approvals: Vec<ApprovalRequest>,
    /// On an intermittent machine, which keeps its spaces' packages on the
    /// hub: since when it has changes the hub's package of it lacks; none
    /// while that package is current.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unsent_since: Option<UnixTime>,
    /// The issues and PRs it links as assigned or opened, done or not.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<OwnedItem>,
    /// Its branch while it is a workspace whose work is not done, which
    /// other machines check their own workspaces' branches against.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unfinished: Option<Box<UnfinishedBranch>>,
    /// Whether it waits in the hub's pool, which keeps its only record,
    /// for a machine to claim it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pooled: bool,
}

/// The branch of a workspace whose work is not done, as
/// [conflicts between spaces](../../../../docs/design/git.md#conflicts-between-spaces)
/// reads it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct UnfinishedBranch {
    pub branch: BranchName,
    /// The workspaces its branch builds on, nearest first, as its machine
    /// records them: a done one stays in the stack until it merges.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stack: Vec<SpaceId>,
    /// The URL of its assigned PR, else of a PR it opened.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr: Option<String>,
    /// When its workspace was created, which tells the younger of two.
    pub started_at: UnixTime,
}

impl SpaceSummary {
    /// The issues it works: those it is assigned, while its work is not
    /// done.
    pub fn worked_issues(&self) -> impl Iterator<Item = &ItemRef> {
        let done = (self.space_state.as_ref()).is_some_and(|state| state.work.done.is_some());
        self.assigned(LinkKind::Issue).filter(move |_| !done)
    }

    /// Its assigned PRs.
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
    /// The key [`crate::repository::url_key`] gives its origin remote's URL,
    /// which `shoal move` matches repositories by; none for a checkout
    /// without one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    /// The URL its origin remote is fetched from, which a machine without
    /// the repository clones.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    pub name: String,
}

/// A repository a machine registers, as it reports it to the hub.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RegisteredRepository {
    /// The ID its machine gives it, which a request there names it by.
    pub id: RepositoryId,
    /// Its number: in a machine's report, the one the machine gives it; in
    /// the hub's directory, the one the hub gave it.
    pub number: RepositoryNumber,
    #[serde(flatten)]
    pub repository: RepositoryOrigin,
    /// Whether it is shared with the hub's other machines.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shared: bool,
}

/// A repository in the hub's directory, as its machine last reported it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ListedRepository {
    /// The machine that registers it.
    pub machine: MemberId,
    #[serde(flatten)]
    pub repository: RegisteredRepository,
}

/// What a machine reports of its spaces.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Report {
    /// Every space it has, which replaces what the hub had for it, as a
    /// machine sends once its link opens.
    Whole(Vec<SpaceSummary>),
    /// What changed since its last report.
    Changes {
        changed: Vec<SpaceSummary>,
        removed: Vec<SpaceId>,
    },
}

impl Report {
    /// This report with since when each space has unsent changes on the
    /// hub's clock, as `clocks` carry it over.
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

/// A space in the hub's directory, as its machine last reported it.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Listed {
    /// The machine that owns it.
    pub machine: MemberId,
    #[serde(flatten)]
    pub space: SpaceSummary,
    pub reported_at: UnixTime,
}

/// The machine that owns a space, with the number the directory lists the
/// space with.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SpaceOwner {
    pub machine: Member,
    pub number: SpaceNumber,
    /// Whether its machine last reported the space [moved
    /// away](crate::space_state::Presence::moved_away), so it ends there.
    pub moved_away: bool,
}

/// A space ID a second machine reports while another owns it. The hub
/// lists and routes to the owner's space only, until it ends there.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Conflict {
    pub space: SpaceId,
    /// The name of the copy.
    pub name: SpaceName,
    pub owner: MemberId,
    /// The machine whose copy the hub leaves out.
    pub copy: MemberId,
    pub since: UnixTime,
}

shoal_states::states! {
    /// What `shoal resume` brings back in a space, as its machine reports
    /// it.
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
    /// What a machine keeps of a removed space, which a request for it
    /// reaches there.
    Keeps: Variants {
        /// Its removal record, which a move of it reads.
        Record => "record",
        /// Its attached files.
        Files => "files",
    }
}

/// A removed space of which a machine keeps what `keeps` says.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Kept {
    pub space: SpaceId,
    pub machine: MemberId,
    pub keeps: Keeps,
}

/// The removed spaces a machine keeps something of, as it reports them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct KeptRemoved {
    /// Those whose removal record it keeps.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub records: Vec<SpaceId>,
    /// Those whose attached files it keeps.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<SpaceId>,
}

impl KeptRemoved {
    /// Whether it lists no space.
    pub fn is_empty(&self) -> bool {
        self.records.is_empty() && self.files.is_empty()
    }

    /// The spaces it lists of which the machine keeps what `keeps` says.
    pub fn of(&self, keeps: Keeps) -> &[SpaceId] {
        match keeps {
            Keeps::Record => &self.records,
            Keeps::Files => &self.files,
        }
    }
}

/// The hub's directory: its machines, every space and repository they
/// reported, the space IDs two of them report, and the removed spaces
/// whose records or files they keep.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct Directory {
    /// The joined machines, the hub's own among them, with when each was
    /// last seen.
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
                own_agent: space.own_agent,
                resumable: space.resumable,
                permissions: space.permissions,
                chat_modes: space.chat_modes.clone(),
                progress: space.progress.clone(),
                threads: Vec::new(),
                approvals: Vec::new(),
                unsent_since: space.unsent_since,
                items: space.items.clone(),
                unfinished: space.unfinished.clone(),
                pooled: space.pooled,
            },
            reported_at: self.reported_at,
        }
    }
}

impl Directory {
    /// The spaces that a list, the inbox or a picker showing `hidden`
    /// shows, then those that wait in the hub's pool.
    pub fn shown_spaces(&self, hidden: HiddenSpaces) -> impl Iterator<Item = &Listed> {
        (self.spaces.iter())
            .filter(move |listed| hidden.shows(listed.space.hidden))
            .chain(&self.pooled)
    }

    /// Every space of the tree: the machines' spaces, then those that wait
    /// in the hub's pool.
    pub fn tree_spaces(&self) -> impl Iterator<Item = &Listed> {
        self.spaces.iter().chain(&self.pooled)
    }

    /// The machine `id`.
    pub fn machine(&self, id: &MemberId) -> Option<&Member> {
        self.machines.iter().find(|machine| &machine.id == id)
    }

    /// The machine `named` names, by its ID, its selector or number, or a name only one
    /// machine has, whatever devices are named; else why none is.
    pub fn named_machine(&self, named: &str) -> Result<&Member, String> {
        let machines =
            || (self.machines.iter()).filter(|member| member.kind == super::MemberKind::Machine);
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
}

/// What a machine's callers see of the hub's directory: the spaces of the
/// other machines that they see, and this machine's ID at the hub.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct HubView {
    pub machine: MemberId,
    #[serde(flatten)]
    pub directory: Directory,
    /// This machine's spaces whose parent runs on another machine, each
    /// with that parent, which the directory's other spaces leave out.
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
    /// One of this machine's spaces and its parent on another machine.
    BelowElsewhere(SpaceId, SpaceId),
    /// A space that waits in the hub's pool.
    Pooled(Listed),
}

impl HubView {
    /// The view in pieces, this machine's ID first.
    pub fn into_parts(self) -> Vec<ViewPart> {
        let Directory {
            machines,
            spaces,
            conflicts,
            repositories: _,
            // A view leaves them out.
            kept: _,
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
                ViewPart::Thread(thread) => asking(&mut directory, &thread.space_id)?
                    .threads
                    .push(*thread),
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

/// `listed` as parts: the space, then each of its threads and approval
/// requests.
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

/// The space `id` that a thread or request follows: the last one
/// `directory` took.
fn asking<'a>(directory: &'a mut Directory, id: &SpaceId) -> anyhow::Result<&'a mut SpaceSummary> {
    match directory.spaces.last_mut() {
        Some(listed) if &listed.space.id == id => Ok(&mut listed.space),
        _ => anyhow::bail!("a hub view sends a thread or request after its space {id}"),
    }
}

#[cfg(test)]
mod tests;
