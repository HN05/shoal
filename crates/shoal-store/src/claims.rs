//! The claims that order conflicting work, which core keeps since the
//! records of other schemas refer to them, and which `shoal-daemon-base`
//! alone writes. `docs/design/daemon.md` says how claims order work.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::Key;
use crate::kinds::Index;

crate::stored_record! {
    /// A claim a daemon run holds: what it orders, its mode and its
    /// subjects, which it took all at once.
    pub ClaimsKind(StoredClaim) kind claims {
        const INDEXES: &'static [Index<StoredClaim>] = &[BY_KIND];

        fn key(claim: &StoredClaim) -> Key {
            key(claim.id)
        }
    }
    schema = crate::CORE;
    writer = pub ClaimsWriter;
    samples = tests::claims();
}

/// The claims of each kind.
pub const BY_KIND: Index<StoredClaim> = Index {
    name: "by_kind",
    key: |claim| Some(Key::new(claim.kind.as_str())),
};

/// The key of the claim `id`, which a record that its release clears
/// names.
pub fn key(id: ClaimId) -> Key {
    Key::new(id.0.to_string())
}

/// A claim as the store keeps it, with the daemon run that took it, which
/// the next run releases at startup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StoredClaim {
    pub id: ClaimId,
    pub kind: ClaimKind,
    pub mode: ClaimMode,
    pub subjects: Vec<String>,
    pub daemon_run: String,
}

shoal_states::states! {
    /// What a claim orders, which says what its subjects name.
    ClaimKind: Variants {
        /// A space's linked items, links, completion and polls against its
        /// cleanup, by space ID.
        SpaceItems => "space_items",
        /// A space's lifecycle against its permit hooks: a hook claims it
        /// exclusively, an operation shared, by space ID.
        SpaceResources => "space_resources",
        /// Announcing an approval request against withdrawing it, by the
        /// request's key.
        Announcement => "announcement",
        /// Changing an issue's assignees on its forge, by the issue's URL.
        IssueAssignees => "issue_assignees",
        /// Changing the dependencies that record blockers on an issue's
        /// forge, with what Shoal records of them, by the issue's URL.
        IssueDependencies => "issue_dependencies",
        /// Changing the sections that list blockers in an issue's or PR's
        /// body, with what Shoal records of them, by the item's identity.
        BlockerSections => "blocker_sections",
        /// Rewriting an issue's or PR's body, from its read to its write, so
        /// no rewrite loses another's, by the item's identity.
        ItemBody => "item_body",
        /// Reopening a removed space's record here against moving it to
        /// another machine, by space ID.
        RemovalRecord => "removal_record",
        /// Creating a workspace's worktree from its seed, which removal and
        /// setup wait for, by worktree ID.
        Creation => "creation",
        /// Registering, moving and removing repositories against what
        /// relies on the registered ones, under one subject.
        Registry => "registry",
        /// Firing triggers and the triggers' passes, so a trigger never
        /// fires twice for one time, under one subject.
        TriggerFiring => "trigger_firing",
        /// Rerunning the CI jobs Shoal ended and handing those cut off to
        /// the hub, so no job reruns twice, under one subject.
        JobReruns => "job_reruns",
        /// Claiming an admitted CI job, from its workspace's creation to
        /// its runner's launch, by queue entry ID.
        JobClaim => "job_claim",
        /// A pause's stop of this machine's work and hand-over of its
        /// spaces, which refuses an unpause, under one subject.
        PauseStop => "pause_stop",
        /// Pausing or unpausing this machine against the other, so an
        /// unpause never resumes admission under a new pause, under one
        /// subject.
        PauseChange => "pause_change",
        /// Recording a space's agent state report, with what it changes,
        /// against its other reports, by space ID.
        ReportOrder => "report_order",
        /// Closing a terminal place against moving its ownership to
        /// another space, by the place's host, server and ID.
        Place => "place",
        /// Admitting an agent to a space, until it is tracked, against
        /// recording the space's conversion, by space ID.
        AgentAdmission => "agent_admission",
        /// The agent queue's admission against what changes its entries,
        /// under one subject.
        QueueAdmission => "queue_admission",
        /// A review request's handoff to its reviewer, from the plan read
        /// to the reviewer's message, against another request of the same
        /// work, by the reviewed workspace's ID or the PR's URL.
        ReviewRequest => "review_request",
        /// Deciding on a space's restart, by a request or the daemon, by
        /// space ID.
        RestartDecision => "restart_decision",
        /// Carrying out the restart recorded for a space, until it ends,
        /// by space ID.
        RestartAction => "restart_action",
        /// Joining a hub against leaving it, under one subject.
        Membership => "membership",
        /// Renaming a member of the hub against telling the member its
        /// name, until it answers, by member ID.
        MemberName => "member_name",
        /// Delivering what the hub holds for a member, so a call a delivery
        /// finds sent was sent by an earlier daemon run, by member ID.
        HubDelivery => "hub_delivery",
        /// A machine's round of a kind of shared item, which compares its
        /// items with the hub's copies and takes them, by the kind's name.
        SharedRound => "shared_round",
        /// Uploading a package of a space to the hub, so a package built
        /// later arrives later, by space ID.
        PackageUpload => "package_upload",
        /// Carrying out a step of an operation its subsystem records, whose
        /// record names the claim, by the operation's subject.
        OperationStep => "operation_step",
        /// Restoring what an execution saved for `shoal resume`, from the
        /// restore's claim until its agent starts, by execution ID.
        SavedWork => "saved_work",
        /// Removing a CI job's containers, from reading its record to
        /// recording what the removal left, by the job's space ID.
        JobContainers => "job_containers",
    }
}

shoal_states::states! {
    /// Whether a claim shares its subjects with other shared claims.
    ClaimMode {
        Shared => "shared",
        Exclusive => "exclusive",
    }
}

impl ClaimMode {
    /// Whether a claim of this mode conflicts with one held in `held`.
    pub fn conflicts_with(self, held: ClaimMode) -> bool {
        self == ClaimMode::Exclusive || held == ClaimMode::Exclusive
    }
}

/// A recorded claim's ID, which a record that the claim's release clears
/// keeps as its number.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    serde::Serialize,
    serde::Deserialize,
    schemars::JsonSchema,
)]
#[serde(transparent)]
pub struct ClaimId(i64);

impl ClaimId {
    /// The claim numbered `id`, as the kind's ID sequence gave it.
    pub const fn new(id: i64) -> Self {
        Self(id)
    }

    /// The claim `id`, which a test names without recording it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn for_test(id: i64) -> Self {
        Self(id)
    }
}

/// The claim's ID as a record that its release clears names it.
impl From<ClaimId> for i64 {
    fn from(claim: ClaimId) -> Self {
        claim.0
    }
}

impl rusqlite::ToSql for ClaimId {
    fn to_sql(&self) -> rusqlite::Result<rusqlite::types::ToSqlOutput<'_>> {
        self.0.to_sql()
    }
}

/// A column that references a claim, which its row reads back to release it.
impl rusqlite::types::FromSql for ClaimId {
    fn column_result(value: rusqlite::types::ValueRef<'_>) -> rusqlite::types::FromSqlResult<Self> {
        i64::column_result(value).map(Self)
    }
}

#[cfg(test)]
mod tests;
