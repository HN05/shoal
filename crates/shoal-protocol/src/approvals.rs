//! Approval requests, which a space's agent makes to the user or its
//! coordinator, and the decisions on them.
use crate::item_numbers::ItemKind;
use crate::space_names::SpaceName;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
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
    forge::items::{
        action::Edit,
        attach::Attachment,
        create::{NewIssue, NewPull},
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
    /// The requesting agent no longer needed it.
    Withdrawn => "withdrawn",
});

/// What a decision authorizes. A space has one active request per target
/// and name.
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
    /// Merging a workspace branch into the default branch.
    Merge,
    /// Undoing a workspace branch's local merge into the default branch.
    Unmerge,
    /// Opening an issue a scoped caller proposed; the repository owns the
    /// request, so it outlives the workspace.
    IssueOpen,
    /// Opening a PR for the workspace branch at one commit.
    PrOpen,
    /// Pushing one ref to a remote at one commit, named by the ref.
    Push,
    /// A hold an agent asks to place on its own workspace, which approval
    /// places.
    Hold(String),
    /// An action a permission makes wait for approval, which lets the same
    /// action proceed once.
    Action(PermissionKey),
}

/// The name of a workspace's single merge request, and of its single
/// unmerge request.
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
    /// Whether the request proposes a forge write the user may edit before
    /// approving, rather than granting access.
    pub fn is_proposal(&self) -> bool {
        matches!(self, Self::IssueOpen | Self::PrOpen | Self::Push)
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
    Hold(HoldSpecification),
    Action(ActionSpecification),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ResourceSpecification {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<RepositoryView>,
    pub definition: Definition,
    /// The pool member the decision selects.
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
    /// How it merges, so an approved merge commit lets no squash through.
    pub method: crate::forge::items::action::MergeMethod,
    /// A squash merge's commit message, so another message needs another
    /// decision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// Where the merge pushes the default branch afterwards: the remote and
    /// the ref there, so another destination needs another decision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub push: Option<crate::model::MergePush>,
    /// The default branch's commit when the push publishes commits of it
    /// besides the merge's, so other local commits need another decision;
    /// none otherwise, so a sync of the default branch needs none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unpushed: Option<CommitId>,
    /// The sensitive files the merge brings to a default branch that changed
    /// them too, so a warning recorded after the decision needs another.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changed_on_both_sides: Vec<String>,
}

impl MergeSpecification {
    /// The merge to decide: `squash fix-login at abc1234 as "Fix login" and
    /// push to origin/main`.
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
    /// The value as [`Value::recorded`](crate::config::value::Value::recorded)
    /// keeps it.
    pub value: crate::config::value::Value,
    pub tools: Vec<String>,
}

/// A hold covers its name on the requesting workspace.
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
    /// The registered repository the action is in, in whose config a
    /// space without a repository resolves the permissions of its decision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<RepositoryId>,
    /// The space outside the requester's subtree the action reaches, by ID,
    /// which a `control_any_space` approval binds: a number may name another
    /// space later.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space: Option<SpaceId>,
}

/// What approvals let a command take without asking again, which the scope
/// token they granted carries to the command's requests.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Grant {
    /// The permission whose actions it takes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<PermissionKey>,
    /// The spaces outside the requester's subtree it reads, with the spaces
    /// below each, as a `read_any_space` approval bound to each lets it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub read: Vec<SpaceId>,
    /// The spaces outside the requester's subtree it controls, with the
    /// spaces below each, as a `control_any_space` approval bound to each
    /// lets it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub control: Vec<SpaceId>,
}

impl Grant {
    /// Whether it takes the actions `key` governs. A grant takes a space
    /// outside the subtree only by its ID in the list of its question,
    /// never by `read_any_space` or `control_any_space` as a whole.
    pub fn takes(&self, key: PermissionKey) -> bool {
        Question::of_key(key).is_none() && self.key == Some(key)
    }

    /// The spaces outside the requester's subtree it lets the command take
    /// for `question`.
    pub fn spaces(&self, question: Question) -> &[SpaceId] {
        match question {
            Question::Read => &self.read,
            Question::Control => &self.control,
        }
    }

    /// [`Self::spaces`], to change.
    pub fn spaces_mut(&mut self, question: Question) -> &mut Vec<SpaceId> {
        match question {
            Question::Read => &mut self.read,
            Question::Control => &mut self.control,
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
    /// Stable identity behind the user-facing number, carried through displayed snapshots.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub key: String,
    /// The space that made the request, a workspace or a chat.
    pub space_id: SpaceId,
    /// The space's name, which the daemon records with the request; none
    /// before it does, and in a record made before requests kept it.
    #[serde(default)]
    pub space: Option<SpaceName>,
    /// Whether the space is gone, which a proposed issue outlives.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub space_removed: bool,
    /// The repository that owns a proposed issue, which outlives the
    /// space that proposed it.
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
    /// Whether the request went up the workspace tree to find its decider.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub routed: bool,
    /// The space whose coordinating agent decides the request, the nearest
    /// above the requester with an agent; the user decides without one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decider: Option<SpaceId>,
    /// The issue or PR an approved proposal opened, or the issue a denied
    /// one duplicates; decided proposals are no longer stored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<crate::forge::items::reference::ItemRef>,
    /// What deciding a proposal could not finish, such as attaching the
    /// files of a duplicate's comment that was posted.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    /// The operation pushing what the user approved, which decides the
    /// request once the push is done; approving again waits until it ends.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operation: Option<String>,
    /// The gate's part in a request a permission of `gate` governs, which
    /// it decides before anyone else; none for any other request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gate: Option<GateStep>,
}

states!(
    /// What the gate made of a request.
    GateVerdict {
        Allow => "allow",
        Deny => "deny",
        Escalate => "escalate",
        /// No agent returned a verdict, which denied it.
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
    Unapplied {
        /// Why carrying out the allow failed.
        error: String,
    },
    /// The gate could not judge it, as an issue proposal whose space is
    /// gone, so it takes the normal route.
    Unjudged {
        reason: String,
    },
    Escalated {
        /// Why the gate passed it on.
        reason: String,
        /// The `escalate` case it quoted.
        rule: String,
    },
}

states!(
    /// Which [`GateStep`] a request is at, without what the step says.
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

    /// Whether the gate decides it now: it is pending with the gate.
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
        use PermissionKey::{IssueOpen, IssueOtherRepositories, Merge, PrOpen, Push};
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
            Target::Merge | Target::Unmerge => vec![Merge, Push],
            Target::Action(key) => vec![key],
            _ => Vec::new(),
        }
    }

    /// The proposed issue, for an issue proposal.
    pub fn proposed_issue(&self) -> Option<&IssueSpecification> {
        match &self.specification {
            Specification::Issue(issue) => Some(issue),
            _ => None,
        }
    }

    /// The proposed PR, for a PR proposal.
    pub fn proposed_pull(&self) -> Option<&PullSpecification> {
        match &self.specification {
            Specification::Pull(pull) => Some(pull),
            _ => None,
        }
    }

    /// The push approval runs: a push request's, or a PR proposal's that
    /// pushes the branch first.
    pub fn pending_push(&self) -> Option<&PushSpecification> {
        match &self.specification {
            Specification::Push(push) => Some(push),
            Specification::Pull(pull) => pull.push.as_ref(),
            _ => None,
        }
    }

    /// The files the proposal attaches, its duplicates' included.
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

    /// The findings of duplicates an issue proposal has yet to post.
    pub fn findings(&self) -> &[Finding] {
        self.proposed_issue()
            .map_or(&[], |issue| issue.duplicates.as_slice())
    }

    /// What is left to do to an item approval posted.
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

    /// Forget the first finding once it is posted.
    pub fn finding_posted(&mut self) {
        if let Specification::Issue(issue) = &mut self.specification
            && !issue.duplicates.is_empty()
        {
            issue.duplicates.remove(0);
        }
    }

    /// Apply the user's edits to the proposed title and description.
    pub fn edit(&mut self, decision: &ProposalDecision) {
        let (title, body) = match &mut self.specification {
            Specification::Issue(issue) => (&mut issue.issue.title, &mut issue.issue.body),
            Specification::Pull(pull) => (&mut pull.pull.title, &mut pull.pull.body),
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

/// The name of a workspace's single PR proposal.
pub const PR: &str = "branch";

/// The name every issue proposal shares; the repository holds any number.
pub const ISSUE: &str = "issue";

/// What `shoal issue open` was told, and where it was proposed from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IssueSpecification {
    pub issue: NewIssue,
    /// The URL of the repository the issue opens in, when it is not the
    /// workspace's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<String>,
    /// Whether approval also assigns the issue to the space.
    pub link: bool,
    /// The proposing workspace's HEAD when it proposed; `None` for a chat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<ProposedAt>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<crate::agent::Agent>,
    /// Findings of proposals the user marked as duplicates of this one,
    /// posted as comments once it is opened.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub duplicates: Vec<Finding>,
    /// What is left to do to the issue once approval posted it, such as
    /// Forgejo's labels, until it is done.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follow_up: Option<Edit>,
}

/// The proposing workspace's HEAD when it proposed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProposedAt {
    /// None for a detached HEAD, as in a workspace at a commit.
    pub branch: Option<BranchName>,
    pub commit: CommitId,
}

/// A duplicate proposal's text and files, which become a comment on what it
/// duplicates.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Finding {
    pub body: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Attachment>,
}

/// The PR `shoal pr open` would open, bound to the branch commit the user
/// approves; a newer commit outdates it.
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
    /// What is left to do to the PR once approval posted it, such as its
    /// labels and reviewers, until it is done.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follow_up: Option<Edit>,
    /// The push of the branch that approval runs before opening the PR,
    /// when the `push` permission held it back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub push: Option<PushSpecification>,
}

/// A push of one ref that the `push` permission held back, which approval
/// runs as recorded: the commit, not whatever the branch has by then.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PushSpecification {
    /// The remote the push goes to, by name or URL.
    pub remote: String,
    /// The one push URL of `remote` the push goes to, when the remote has
    /// several and Git pushed to each on its own; none pushes wherever the
    /// remote does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// The ref it updates there, such as `refs/heads/topic`.
    pub destination: String,
    /// The object it pushes; none deletes the ref.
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
    /// Whether `other` makes the same change to the same remote ref,
    /// whichever agent asked for it.
    pub fn is_same_push(&self, other: &Self) -> bool {
        self.remote == other.remote
            && self.url == other.url
            && self.destination == other.destination
            && self.commit == other.commit
            && self.replaces == other.replaces
            && self.source == other.source
    }

    /// Where the push goes: its one push URL, else the remote.
    pub fn target(&self) -> &str {
        self.url.as_deref().unwrap_or(&self.remote)
    }

    /// The name of its request, one per workspace: the ref, and the push
    /// URL when the push goes to only one of the remote's.
    pub fn request_name(&self) -> String {
        match &self.url {
            Some(url) => format!("{} {url}", self.destination),
            None => self.destination.clone(),
        }
    }

    /// The ref's short name, such as `topic` for `refs/heads/topic`.
    pub fn short_destination(&self) -> &str {
        self.destination
            .strip_prefix("refs/heads/")
            .unwrap_or(&self.destination)
    }

    /// What the push does, as the user is asked to approve it.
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

/// What the user decides about a proposal besides yes or no.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct ProposalDecision {
    /// Replaces the proposed title on approval.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Replaces the proposed description on approval.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    /// Tells the agent why its proposal was denied.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Denies an issue proposal as a duplicate and adds its finding there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duplicate_of: Option<Duplicate>,
}

/// What a denied issue proposal duplicates.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Duplicate {
    /// An issue number or URL in the same repository.
    Issue(crate::forge::items::reference::ItemInput),
    /// Another pending issue proposal, by its number.
    Approval(ItemNumber),
}

impl ProposalDecision {
    /// Refuse details that do not apply to this decision of `target`.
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
        Ok(())
    }

    /// Refuse details that do not apply to an approval or a denial of any
    /// request, before the request is known.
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
        } else {
            ensure!(
                self.title.is_none() && self.body.is_none(),
                "a title or body applies only when approving"
            );
        }
        crate::validate::reason("denial", self.reason.as_deref())
    }
}

impl ApprovalRequest {
    /// The name of the space that made it; empty when the record has none.
    pub fn space_name(&self) -> &str {
        self.space.as_deref().unwrap_or_default()
    }

    /// What the user is asked to decide: the access and how long it lasts,
    /// the branch and commit to merge, the issue or PR to open, or the hold
    /// to place.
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
            (Target::Action(_), Specification::Action(action)) => action.action.clone(),
            _ => format!("{} ({})", self.access(), self.lifetime),
        }
    }

    /// The kind and name of what the request grants access to, and the
    /// lease name when the agent chose its own.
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

/// An operation waiting for, or refused by, the user's decision on a request.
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

/// A space outside the caller's subtree that a refused request names, which
/// its command may ask approval to read or to control, as `question` says.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct Asking {
    pub question: Question,
    /// The space by ID, which the approval binds.
    pub space: SpaceId,
}

/// The refusal of the spaces outside the caller's subtree that a request
/// names, which the caller's permission for each question, `read_any_space`
/// or `control_any_space` at `propose`, lets its command ask to take.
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
    /// The refusal of the space `space`, saying `message`, whose `question`
    /// the caller's permission for it asks approval to take.
    pub fn asking(question: Question, space: SpaceId, message: &str) -> Self {
        let key = question.key();
        Self {
            asking: vec![Asking { question, space }],
            message: format!("{message}; its {key} permission asks approval to reach it"),
        }
    }

    /// The outcome of the checks of one request: their refusals of outside
    /// spaces as one, under whichever question each asks, so that its
    /// command asks for every approval before it uses any up, else another
    /// refusal, which no approval lets through.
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

    /// Add what `other` asks to this refusal, once each.
    pub fn join(&mut self, other: Self) {
        for asking in other.asking {
            if !self.asking.contains(&asking) {
                self.asking.push(asking);
            }
        }
    }

    /// The value of `check` once the `others` of its request pass too, else
    /// every refusal joined as [`Self::together`] joins them.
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

/// An approval request as a command names it: its selector, `s3/ap2`, or
/// inside a space `ap2` or a bare `2`, which name the request 2 of the
/// caller's own space.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum ApprovalNumber {
    Full(ItemNumber),
    Own(u32),
}

impl ApprovalNumber {
    /// The request's full number, given the number of the caller's space,
    /// which an own number needs.
    pub fn resolve(self, own: Option<SpaceNumber>) -> anyhow::Result<ItemNumber> {
        match self {
            Self::Full(number) => Ok(number),
            Self::Own(item) => ItemKind::Approval.resolve(None, item, own),
        }
    }

    /// Its full number, when it gives the space it is numbered in.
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
