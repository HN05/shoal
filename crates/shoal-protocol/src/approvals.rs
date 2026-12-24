pub mod action;

use crate::item_numbers::ItemKind;
use crate::space_names::SpaceName;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_ids::worktree_ids::WorktreeId;
use std::{fmt, str::FromStr};

use anyhow::{Result, bail, ensure};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_refs::{BranchName, CommitId};
use shoal_states::{states, text_key};

use crate::{
    config::{
        permissions::PermissionKey,
        repo::{ConflictPolicy, Lifetime},
    },
    forge::conventions::labels::{
        Identified, Label,
        change::{LabelColor, LabelEdit, NewLabel},
        deletion::DeletionPlan,
    },
    forge::items::{
        action::Edit,
        attach::Attachment,
        create::{NewIssue, NewPull},
        reference::ItemInput,
    },
    item_numbers::ItemNumber,
    reach::Question,
    resources::{Definition, LockMode, RepositoryView, Scope},
    sim::Profile,
};

states!(DecisionStatus {
    Pending => "pending",
    Approved => "approved",
    Denied => "denied",
    Outdated => "outdated",
    Withdrawn => "withdrawn",
});

/// A space has one active request per target and name.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Target {
    Resource {
        scope: Scope,
        pool: String,
    },
    Port(String),
    Simulator,
    /// Fetching a configured secret; the daemon records the grant, never the value.
    Secret(String),
    Merge,
    Unmerge,
    /// Opening an issue a scoped caller proposed; the repository owns the
    /// request, so it outlives the workspace.
    IssueOpen,
    PrOpen,
    Push,
    /// Creating, editing or deleting one of the repository's own labels,
    /// which the request's name names.
    LabelChange,
    Hold(String),
    Action(PermissionKey),
}

pub const MERGE: &str = "branch";

impl fmt::Display for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Resource { scope, pool } => write!(f, "resource/{scope}/{pool}"),
            Self::Port(name) => write!(f, "port/{name}"),
            Self::Simulator => f.write_str("simulator"),
            Self::Secret(name) => write!(f, "secret/{name}"),
            Self::Merge => f.write_str("merge"),
            Self::Unmerge => f.write_str("unmerge"),
            Self::IssueOpen => f.write_str("issue_open"),
            Self::PrOpen => f.write_str("pr_open"),
            Self::Push => f.write_str("push"),
            Self::LabelChange => f.write_str("label"),
            Self::Hold(name) => write!(f, "hold/{name}"),
            Self::Action(key) => write!(f, "action/{key}"),
        }
    }
}

impl FromStr for Target {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> Result<Self> {
        match text {
            "simulator" => return Ok(Self::Simulator),
            "merge" => return Ok(Self::Merge),
            "unmerge" => return Ok(Self::Unmerge),
            "issue_open" => return Ok(Self::IssueOpen),
            "pr_open" => return Ok(Self::PrOpen),
            "push" => return Ok(Self::Push),
            "label" => return Ok(Self::LabelChange),
            _ => {}
        }
        if let Some(name) = text.strip_prefix("port/")
            && !name.is_empty()
        {
            return Ok(Self::Port(name.into()));
        }
        if let Some(name) = text.strip_prefix("secret/")
            && !name.is_empty()
        {
            return Ok(Self::Secret(name.into()));
        }
        if let Some(name) = text.strip_prefix("hold/")
            && !name.is_empty()
        {
            return Ok(Self::Hold(name.into()));
        }
        if let Some(key) = text.strip_prefix("action/")
            && let Some(key) = PermissionKey::ALL
                .iter()
                .find(|known| known.as_str() == key)
        {
            return Ok(Self::Action(*key));
        }
        // The scope may itself contain a slash; pool names cannot.
        if let Some((scope, pool)) = text
            .strip_prefix("resource/")
            .and_then(|rest| rest.rsplit_once('/'))
            && !pool.is_empty()
        {
            return Ok(Self::Resource {
                scope: scope.parse()?,
                pool: pool.into(),
            });
        }
        bail!("invalid approval target: {text}")
    }
}

text_key!(Target);

impl Target {
    pub fn is_proposal(&self) -> bool {
        matches!(
            self,
            Self::IssueOpen | Self::PrOpen | Self::Push | Self::LabelChange
        )
    }

    /// Whether a coordinator decides the request only while it holds a grant
    /// for the same thing. A hold grants nothing a coordinator could hold, so
    /// the nearest one decides it.
    pub fn needs_grant(&self) -> bool {
        !matches!(self, Self::Hold(_))
    }
}

/// The effective allocation settings a decision binds; a later request with
/// different settings cannot reuse the grant. Each kind keeps the JSON shape
/// its allocator has always recorded.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Specification {
    Resource(ResourceSpecification),
    Port(PortSpecification),
    Simulator(SimulatorSpecification),
    Secret(SecretSpecification),
    Merge(MergeSpecification),
    Unmerge(UnmergeSpecification),
    Issue(IssueSpecification),
    Pull(PullSpecification),
    Push(PushSpecification),
    Label(LabelSpecification),
    Hold(HoldSpecification),
    Action(ActionSpecification),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ResourceSpecification {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<RepositoryView>,
    pub definition: Definition,
    pub member: String,
    pub mode: LockMode,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PortSpecification {
    pub env: String,
    pub on_conflict: ConflictPolicy,
    pub preferred: Option<u16>,
    /// Automatic range as `[start, end]`.
    pub range: [u16; 2],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SimulatorSpecification {
    pub clean: bool,
    pub profile: Profile,
}

/// A merge decision covers the branch at one commit, whether it pushes the
/// default branch afterwards and what else that push publishes, and the
/// sensitive files it warned about; later commits or another warning need a
/// new one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MergeSpecification {
    pub branch: BranchName,
    pub head: CommitId,
    pub method: crate::forge::items::action::MergeMethod,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub push: Option<crate::model::MergePush>,
    /// The default branch's commit when the push publishes commits of it
    /// besides the merge's, so other local commits need another decision;
    /// none otherwise, so a sync of the default branch needs none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unpushed: Option<CommitId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changed_on_both_sides: Vec<String>,
}

impl MergeSpecification {
    fn subject(&self) -> String {
        let (method, branch, head) = (self.method, &self.branch, &self.head);
        let mut subject = format!("{method} {branch} at {head}");
        if let Some(message) = &self.message {
            let message = crate::model::message_subject(message);
            subject.push_str(&format!(" as \"{message}\""));
        }
        if let Some(push) = &self.push {
            subject.push_str(&format!(" and push to {}", push.remote_branch()));
        }
        subject
    }
}

/// An unmerge decision covers undoing one recorded merge of the branch: the
/// commit that merged and the default branch's commit it left; another merge
/// needs a new one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UnmergeSpecification {
    /// The record of the merge it undoes, which tells apart merges of the
    /// same commit.
    pub merge: i64,
    pub branch: BranchName,
    pub source: CommitId,
    pub result: CommitId,
}

/// A secret grant covers the configured source; changing the value or the
/// tools it serves needs a new decision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SecretSpecification {
    pub value: crate::config::value::Value,
    pub tools: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HoldSpecification {
    pub hold: String,
}

/// An action a permission held back, bound to what it does, such as a
/// command with its arguments: another action needs another decision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ActionSpecification {
    pub action: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<RepositoryId>,
    /// The space outside the requester's subtree the action reaches, by ID,
    /// which a `control_any_space` approval binds: a number may name another
    /// space later.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space: Option<SpaceId>,
    /// The worktree the action reaches, by ID, which a `read_any_space` or
    /// `control_any_space` approval binds when no space the caller reaches
    /// has access to it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<WorktreeId>,
    /// What the decider reads besides the action, such as a skill's diff,
    /// which the approval binds too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Grant {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<PermissionKey>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub read: Vec<SpaceId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub control: Vec<SpaceId>,
    /// The worktrees it reads, as a `read_any_space` approval bound to each
    /// lets it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub read_worktrees: Vec<WorktreeId>,
    /// The worktrees it controls, as a `control_any_space` approval bound
    /// to each lets it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub control_worktrees: Vec<WorktreeId>,
}

impl Grant {
    /// A grant takes a space outside the subtree only by its ID in the list of
    /// its question, never by `read_any_space` or `control_any_space` as a
    /// whole.
    pub fn takes(&self, key: PermissionKey) -> bool {
        Question::of_key(key).is_none() && self.key == Some(key)
    }

    pub fn spaces(&self, question: Question) -> &[SpaceId] {
        match question {
            Question::Read => &self.read,
            Question::Control => &self.control,
        }
    }

    pub fn spaces_mut(&mut self, question: Question) -> &mut Vec<SpaceId> {
        match question {
            Question::Read => &mut self.read,
            Question::Control => &mut self.control,
        }
    }

    /// The worktrees it lets the command take for `question`.
    pub fn worktrees(&self, question: Question) -> &[WorktreeId] {
        match question {
            Question::Read => &self.read_worktrees,
            Question::Control => &self.control_worktrees,
        }
    }

    /// Add what an approval for `question` bound to `reached` lets the
    /// command take.
    pub fn take(&mut self, question: Question, reached: Reached) {
        match (reached, question) {
            (Reached::Space { space }, Question::Read) => self.read.push(space),
            (Reached::Space { space }, Question::Control) => self.control.push(space),
            (Reached::Worktree { worktree }, Question::Read) => self.read_worktrees.push(worktree),
            (Reached::Worktree { worktree }, Question::Control) => {
                self.control_worktrees.push(worktree)
            }
        }
    }

    /// Whether it takes anything for `question`.
    pub fn takes_any(&self, question: Question) -> bool {
        !self.spaces(question).is_empty() || !self.worktrees(question).is_empty()
    }

    /// Drop what it takes for `question`.
    pub fn drop_taken(&mut self, question: Question) {
        match question {
            Question::Read => {
                self.read.clear();
                self.read_worktrees.clear();
            }
            Question::Control => {
                self.control.clear();
                self.control_worktrees.clear();
            }
        }
    }
}

impl fmt::Display for Specification {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&serde_json::to_string(self).map_err(|_| fmt::Error)?)
    }
}

/// The pending requests a decider gave space 0 to hold as it ended, and
/// the party their walk for a new decider goes on from: the one above that
/// decider as it ended, which may be space 0.
#[derive(Debug, Clone, PartialEq)]
pub struct Released {
    pub above: SpaceId,
    pub requests: Vec<ApprovalRequest>,
}

/// What the daemon records of a request's way up the tree, which never
/// leaves the daemon.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Passage {
    /// The party that acted for the requester when the request was first
    /// routed: the coordinator of a space without an agent of its own.
    /// Every later walk for a decider skips it.
    pub acting: Option<SpaceId>,
    /// From the release of its decider until it passes on, the party the
    /// walk for a new decider goes on from. The request waits for space 0
    /// meanwhile, so a daemon that starts passes it on.
    pub released_above: Option<SpaceId>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ApprovalRequest {
    /// The number the user decides it by, its space's and its own; reused
    /// once the request is deleted.
    #[serde(
        flatten,
        serialize_with = "crate::item_numbers::as_approval::serialize"
    )]
    #[schemars(schema_with = "crate::item_numbers::as_approval::schema")]
    pub number: ItemNumber,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub key: String,
    pub space_id: SpaceId,
    /// The space's name, which the daemon records with the request; none
    /// before it does, and in a record made before requests kept it.
    #[serde(default)]
    pub space: Option<SpaceName>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub space_removed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository_id: Option<RepositoryId>,
    pub target: Target,
    pub name: String,
    pub specification: Specification,
    pub lifetime: Lifetime,
    pub reason: String,
    pub status: DecisionStatus,
    pub created_at: crate::time::UnixTime,
    pub decided_at: Option<crate::time::UnixTime>,
    /// False for workspace grants retained after release.
    pub active: bool,
    /// Its place in the order requests were made, which the daemon's
    /// listing sorts its view's requests by. It never leaves the daemon.
    #[serde(skip)]
    #[schemars(skip)]
    pub order: i64,
    #[serde(skip)]
    #[schemars(skip)]
    pub passage: Passage,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub routed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decider: Option<SpaceId>,
    /// Whether the caller that read the pending request may decide it, as
    /// the daemon checks a decision; set on each answer, never stored.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub decidable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<crate::forge::items::reference::ItemRef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    /// The operation pushing what the user approved, which decides the
    /// request once the push is done; approving again waits until it ends.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operation: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gate: Option<GateStep>,
}

states!(
    GateVerdict {
        Allow => "allow",
        Deny => "deny",
        Escalate => "escalate",
        Failed => "failed",
    }
);

/// Where the gate is with a request. After [`Self::Allowed`] the approval
/// path carries the allow out; after the other ends the request takes the
/// normal route.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
pub enum GateStep {
    Deciding,
    Allowed,
    Unapplied { error: String },
    Unjudged { reason: String },
    Escalated { reason: String, rule: String },
}

states!(
    GateState {
        Deciding => "deciding",
        Allowed => "allowed",
        Unapplied => "unapplied",
        Unjudged => "unjudged",
        Escalated => "escalated",
    }
);

impl GateStep {
    pub fn state(&self) -> GateState {
        match self {
            Self::Deciding => GateState::Deciding,
            Self::Allowed => GateState::Allowed,
            Self::Unapplied { .. } => GateState::Unapplied,
            Self::Unjudged { .. } => GateState::Unjudged,
            Self::Escalated { .. } => GateState::Escalated,
        }
    }
}

impl ApprovalRequest {
    /// Whether the user decides it now: it is pending, no space above its
    /// own decides it, and the gate is neither deciding it nor carrying out
    /// its allow. A push the user approved may also still run, which only
    /// the daemon knows.
    pub fn waits_for_user(&self) -> bool {
        self.status == DecisionStatus::Pending
            && self.decider.is_none()
            && !matches!(self.gate, Some(GateStep::Deciding | GateStep::Allowed))
    }

    pub fn gate_decides(&self) -> bool {
        self.status == DecisionStatus::Pending && self.gate == Some(GateStep::Deciding)
    }

    /// Name `operation`, the push its approval started, whose end decides
    /// it. A request the gate was still deciding leaves the gate, as another
    /// party approved it: should the push fail, it waits for the user.
    pub fn start_push(&mut self, operation: String) {
        self.operation = Some(operation);
        if self.gate == Some(GateStep::Deciding) {
            let reason = "approved before the gate judged it".to_owned();
            self.gate = Some(GateStep::Unjudged { reason });
        }
    }

    /// The permissions whose value made the space ask instead of act; none
    /// for a request a grant governs. A coordinator needs each as `direct`
    /// to approve the request, and the narrowest one sends it to the gate
    /// when it is `gate`.
    pub fn governing(&self) -> Vec<PermissionKey> {
        use PermissionKey::{IssueOpen, IssueOtherRepositories, Labels, Merge, PrOpen, Push};
        match self.target {
            Target::IssueOpen
                if (self.proposed_issue()).is_some_and(|issue| issue.repository.is_some()) =>
            {
                vec![IssueOtherRepositories]
            }
            Target::IssueOpen => vec![IssueOpen],
            Target::PrOpen if self.pending_push().is_some() => vec![PrOpen, Push],
            Target::PrOpen => vec![PrOpen],
            Target::Push => vec![Push],
            Target::LabelChange => vec![Labels],
            Target::Merge | Target::Unmerge => vec![Merge, Push],
            Target::Action(key) => vec![key],
            _ => Vec::new(),
        }
    }

    /// Whether the process that made it waits for its decision itself, as
    /// an ACP agent's wrapper waits for a tool call's, so that its agent
    /// needs no message of it.
    pub fn awaited(&self) -> bool {
        self.target == Target::Action(PermissionKey::AgentToolCalls)
    }

    pub fn proposed_issue(&self) -> Option<&IssueSpecification> {
        match &self.specification {
            Specification::Issue(issue) => Some(issue),
            _ => None,
        }
    }

    pub fn proposed_pull(&self) -> Option<&PullSpecification> {
        match &self.specification {
            Specification::Pull(pull) => Some(pull),
            _ => None,
        }
    }

    pub fn proposed_label(&self) -> Option<&LabelSpecification> {
        match &self.specification {
            Specification::Label(label) => Some(label),
            _ => None,
        }
    }

    pub fn pending_push(&self) -> Option<&PushSpecification> {
        match &self.specification {
            Specification::Push(push) => Some(push),
            Specification::Pull(pull) => pull.push.as_ref(),
            _ => None,
        }
    }

    pub fn attachments(&self) -> Vec<&Attachment> {
        match &self.specification {
            Specification::Issue(issue) => issue
                .issue
                .attachments
                .iter()
                .chain(issue.duplicates.iter().flat_map(|d| &d.attachments))
                .collect(),
            Specification::Pull(pull) => pull.pull.attachments.iter().collect(),
            _ => Vec::new(),
        }
    }

    pub fn findings(&self) -> &[Finding] {
        self.proposed_issue()
            .map_or(&[], |issue| issue.duplicates.as_slice())
    }

    pub fn follow_up(&self) -> Option<&Edit> {
        match &self.specification {
            Specification::Issue(issue) => issue.follow_up.as_ref(),
            Specification::Pull(pull) => pull.follow_up.as_ref(),
            _ => None,
        }
    }

    pub fn set_follow_up(&mut self, follow_up: Option<Edit>) {
        match &mut self.specification {
            Specification::Issue(issue) => issue.follow_up = follow_up,
            Specification::Pull(pull) => pull.follow_up = follow_up,
            _ => {}
        }
    }

    pub fn finding_posted(&mut self) {
        if let Specification::Issue(issue) = &mut self.specification
            && !issue.duplicates.is_empty()
        {
            issue.duplicates.remove(0);
        }
    }

    pub fn edit(&mut self, decision: &ProposalDecision) {
        let (title, body) = match &mut self.specification {
            Specification::Issue(issue) => (&mut issue.issue.title, &mut issue.issue.body),
            Specification::Pull(pull) => (&mut pull.pull.title, &mut pull.pull.body),
            Specification::Label(label) => return label.change.edit(decision),
            _ => return,
        };
        if let Some(edited) = &decision.title {
            edited.clone_into(title);
        }
        if let Some(edited) = &decision.body {
            edited.clone_into(body);
        }
    }
}

pub const PR: &str = "branch";

pub const ISSUE: &str = "issue";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IssueSpecification {
    pub issue: NewIssue,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<String>,
    pub link: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blockers: Vec<ItemInput>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<ProposedAt>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<crate::agent::Agent>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub duplicates: Vec<Finding>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follow_up: Option<Edit>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProposedAt {
    pub branch: Option<BranchName>,
    pub commit: CommitId,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Finding {
    pub body: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Attachment>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PullSpecification {
    /// Boxed, so a PR proposal stays near the size of the other requests.
    pub pull: Box<NewPull>,
    pub commit: CommitId,
    /// The workspace's branch the PR comes from, which a rename outdates,
    /// since its remote may publish it under another name.
    pub branch: BranchName,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<crate::agent::Agent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follow_up: Option<Edit>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub push: Option<PushSpecification>,
}

/// A push of one ref that the `push` permission held back, which approval
/// runs as recorded: the commit, not whatever the branch has by then.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PushSpecification {
    pub remote: String,
    /// The one push URL of `remote` the push goes to, when the remote has
    /// several and Git pushed to each on its own; none pushes wherever the
    /// remote does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    pub destination: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<CommitId>,
    /// For a forced push or a deletion, the commit the remote ref had when
    /// it was requested, which it must still have, or empty when the ref
    /// must not exist; a push without one only fast-forwards.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replaces: Option<String>,
    /// The workspace's branch the push publishes, when it publishes the
    /// branch the workspace had at the request, which a change of that
    /// branch then outdates.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<BranchName>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<crate::agent::Agent>,
}

impl PushSpecification {
    pub fn is_same_push(&self, other: &Self) -> bool {
        self.remote == other.remote
            && self.url == other.url
            && self.destination == other.destination
            && self.commit == other.commit
            && self.replaces == other.replaces
            && self.source == other.source
    }

    pub fn target(&self) -> &str {
        self.url.as_deref().unwrap_or(&self.remote)
    }

    pub fn request_name(&self) -> String {
        match &self.url {
            Some(url) => format!("{} {url}", self.destination),
            None => self.destination.clone(),
        }
    }

    pub fn short_destination(&self) -> &str {
        self.destination
            .strip_prefix("refs/heads/")
            .unwrap_or(&self.destination)
    }

    pub fn subject(&self) -> String {
        let (destination, remote) = (self.short_destination(), self.target());
        match (&self.commit, self.replaces.as_deref()) {
            (None, _) => format!("delete {destination} on {remote}"),
            (Some(commit), None | Some("")) => {
                format!("push {destination} at {commit} to {remote}")
            }
            (Some(commit), Some(_)) => {
                format!("force-push {destination} at {commit} to {remote}")
            }
        }
    }
}

/// A change to one of the repository's own labels, which approval makes as
/// the agent account while the forge has the label as the proposal read it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LabelSpecification {
    /// The URL of the repository whose label changes.
    pub repository: String,
    pub change: ProposedLabelChange,
    /// The label as the change leaves it; none for a deletion.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Label>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<crate::agent::Agent>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProposedLabelChange {
    Create(NewLabel),
    Edit {
        current: Identified,
        edit: LabelEdit,
    },
    /// Delete the label while it and its uses are as the plan read them.
    /// The approver cannot change what it deletes.
    Delete(DeletionPlan),
}

impl ProposedLabelChange {
    /// The name of the label the change targets: the new one's, or the
    /// edited or deleted one's before the change.
    pub fn target_name(&self) -> &str {
        match self {
            Self::Create(label) => &label.name,
            Self::Edit { current, .. } => &current.label.name,
            Self::Delete(plan) => &plan.label.label.name,
        }
    }

    /// The name the change gives the label; none for a deletion.
    pub fn new_name(&self) -> Option<&str> {
        match self {
            Self::Create(label) => Some(&label.name),
            Self::Edit { current, edit } => {
                Some(edit.name.as_deref().unwrap_or(&current.label.name))
            }
            Self::Delete(_) => None,
        }
    }

    fn edit(&mut self, decision: &ProposalDecision) {
        match self {
            Self::Create(label) => {
                if let Some(name) = &decision.name {
                    name.clone_into(&mut label.name);
                }
                if let Some(color) = &decision.color {
                    label.color = color.clone();
                }
                if let Some(description) = &decision.description {
                    description.clone_into(&mut label.description);
                }
            }
            Self::Edit { edit, .. } => {
                if decision.name.is_some() {
                    edit.name.clone_from(&decision.name);
                }
                if decision.color.is_some() {
                    edit.color.clone_from(&decision.color);
                }
                if decision.description.is_some() {
                    edit.description.clone_from(&decision.description);
                }
            }
            Self::Delete(_) => {}
        }
    }

    fn subject(&self) -> String {
        match self {
            Self::Create(label) => format!("create label \"{}\"", label.name),
            Self::Edit { current, edit } => {
                let name = &current.label.name;
                match edit.name.as_ref().filter(|renamed| *renamed != name) {
                    Some(renamed) => format!("rename label \"{name}\" to \"{renamed}\""),
                    None => format!("edit label \"{name}\""),
                }
            }
            Self::Delete(plan) => format!("delete label \"{}\"", plan.label.label.name),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct ProposalDecision {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    /// A proposed label's new name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<LabelColor>,
    /// A proposed label's new description; empty clears it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duplicate_of: Option<Duplicate>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Duplicate {
    Issue(crate::forge::items::reference::ItemInput),
    Approval(ItemNumber),
}

impl ProposalDecision {
    pub fn validate(&self, target: &Target, approve: bool) -> Result<()> {
        self.check(approve)?;
        ensure!(
            self.duplicate_of.is_none() || *target == Target::IssueOpen,
            "only an issue proposal can be a duplicate"
        );
        ensure!(
            *target != Target::Push || (self.title.is_none() && self.body.is_none()),
            "a push has no title or body to edit"
        );
        ensure!(
            *target != Target::LabelChange || (self.title.is_none() && self.body.is_none()),
            "a label has no title or body to edit; give its name, color or description"
        );
        ensure!(
            *target == Target::LabelChange || !self.edits_label(),
            "only a label proposal takes a name, color or description"
        );
        Ok(())
    }

    pub fn edits_label(&self) -> bool {
        self.name.is_some() || self.color.is_some() || self.description.is_some()
    }

    pub fn check(&self, approve: bool) -> Result<()> {
        if approve {
            ensure!(
                self.reason.is_none() && self.duplicate_of.is_none(),
                "a reason or duplicate applies only when denying"
            );
            ensure!(
                self.title
                    .as_ref()
                    .is_none_or(|title| !title.trim().is_empty()),
                "the title cannot be empty"
            );
            ensure!(
                self.name
                    .as_ref()
                    .is_none_or(|name| !name.trim().is_empty()),
                "a label name cannot be empty"
            );
        } else {
            ensure!(
                self.title.is_none() && self.body.is_none() && !self.edits_label(),
                "a title, body, name, color or description applies only when approving"
            );
        }
        crate::validate::reason("denial", self.reason.as_deref())
    }
}

impl ApprovalRequest {
    pub fn space_name(&self) -> &str {
        self.space.as_deref().unwrap_or_default()
    }

    pub fn subject(&self) -> String {
        match (&self.target, &self.specification) {
            (Target::Merge, Specification::Merge(merge)) => merge.subject(),
            (Target::Unmerge, Specification::Unmerge(unmerge)) => format!(
                "undo the merge of {} at {} ({})",
                unmerge.branch, unmerge.source, unmerge.result
            ),
            (Target::IssueOpen, Specification::Issue(issue)) => {
                let title = &issue.issue.title;
                match &issue.repository {
                    Some(repository) => format!("open issue \"{title}\" in {repository}"),
                    None => format!("open issue \"{title}\""),
                }
            }
            (Target::Hold(name), _) => format!("hold the workspace as {name}"),
            (Target::PrOpen, Specification::Pull(pull)) => {
                let push = match &pull.push {
                    Some(_) => format!("push {} and ", pull.pull.head),
                    None => String::new(),
                };
                format!(
                    "{push}open PR \"{}\" from {} at {}",
                    pull.pull.title, pull.pull.head, pull.commit
                )
            }
            (Target::Push, Specification::Push(push)) => push.subject(),
            (Target::LabelChange, Specification::Label(label)) => label.change.subject(),
            (Target::Action(_), Specification::Action(action)) => action.action.clone(),
            _ => format!("{} ({})", self.access(), self.lifetime),
        }
    }

    fn access(&self) -> String {
        let (kind, name) = match &self.target {
            Target::Resource { pool, .. } => ("resource", Some(pool)),
            Target::Port(name) => ("port", Some(name)),
            Target::Secret(name) => ("secret", Some(name)),
            Target::Simulator => ("simulator", None),
            target => return target.to_string(),
        };
        let target = match name {
            Some(name) => format!("{kind} {name}"),
            None => kind.to_owned(),
        };
        if self.name == "default" || name == Some(&self.name) {
            target
        } else {
            format!("{target} \"{}\"", self.name)
        }
    }
}

#[derive(Debug)]
pub struct Undecided(pub Box<ApprovalRequest>);

impl fmt::Display for Undecided {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "approval {} for {} is {}",
            self.0.number.approval(),
            self.0.subject(),
            self.0.status
        )
    }
}

impl std::error::Error for Undecided {}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct Asking {
    pub question: Question,
    #[serde(flatten)]
    pub reached: Reached,
}

impl Asking {
    /// The space it asks for; none for a worktree.
    pub fn space(&self) -> Option<&SpaceId> {
        match &self.reached {
            Reached::Space { space } => Some(space),
            Reached::Worktree { .. } => None,
        }
    }
}

impl From<SpaceId> for Reached {
    fn from(space: SpaceId) -> Self {
        Self::Space { space }
    }
}

impl From<WorktreeId> for Reached {
    fn from(worktree: WorktreeId) -> Self {
        Self::Worktree { worktree }
    }
}

/// What an approval to read or control binds: a space, with the spaces
/// below it, or a worktree.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Reached {
    Space { space: SpaceId },
    Worktree { worktree: WorktreeId },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct OutsideReach {
    pub asking: Vec<Asking>,
    pub message: String,
}

impl fmt::Display for OutsideReach {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for OutsideReach {}

impl OutsideReach {
    pub fn asking(question: Question, reached: impl Into<Reached>, message: &str) -> Self {
        let key = question.key();
        Self {
            asking: vec![Asking {
                question,
                reached: reached.into(),
            }],
            message: format!("{message}; its {key} permission asks approval to reach it"),
        }
    }

    pub fn asked(asking: Vec<Asking>, message: &str) -> Self {
        Self {
            asking,
            message: format!("{message}; its permission asks approval to reach it"),
        }
    }

    pub fn together(checks: impl IntoIterator<Item = anyhow::Result<()>>) -> anyhow::Result<()> {
        let mut outside: Option<Self> = None;
        for refused in checks.into_iter().filter_map(Result::err) {
            let refused = refused.downcast::<Self>()?;
            match &mut outside {
                Some(all) => all.join(refused),
                None => outside = Some(refused),
            }
        }
        outside.map_or(Ok(()), |outside| Err(outside.into()))
    }

    pub fn join(&mut self, other: Self) {
        for asking in other.asking {
            if !self.asking.contains(&asking) {
                self.asking.push(asking);
            }
        }
    }

    pub fn alongside<T>(
        check: anyhow::Result<T>,
        others: impl IntoIterator<Item = anyhow::Result<()>>,
    ) -> anyhow::Result<T> {
        match check {
            Ok(value) => Self::together(others).map(|()| value),
            Err(error) => {
                Self::together(std::iter::once(Err(error)).chain(others))?;
                unreachable!("checks with a refusal among them are refused")
            }
        }
    }
}

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum ApprovalNumber {
    Full(ItemNumber),
    Own(u32),
}

impl ApprovalNumber {
    pub fn resolve(self, own: Option<SpaceNumber>) -> anyhow::Result<ItemNumber> {
        match self {
            Self::Full(number) => Ok(number),
            Self::Own(item) => ItemKind::Approval.resolve(None, item, own),
        }
    }

    pub fn full(&self) -> Option<&ItemNumber> {
        match self {
            Self::Full(number) => Some(number),
            Self::Own(_) => None,
        }
    }
}

impl From<ItemNumber> for ApprovalNumber {
    fn from(number: ItemNumber) -> Self {
        Self::Full(number)
    }
}

impl std::fmt::Display for ApprovalNumber {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Full(number) => number.approval().fmt(f),
            Self::Own(item) => ItemKind::Approval.named(None, *item).fmt(f),
        }
    }
}

impl std::str::FromStr for ApprovalNumber {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> anyhow::Result<Self> {
        Ok(match ItemKind::Approval.parse(text)? {
            (Some(space), item) => Self::Full(ItemNumber { space, item }),
            (None, item) => Self::Own(item),
        })
    }
}
