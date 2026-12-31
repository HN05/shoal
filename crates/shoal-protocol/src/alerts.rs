use std::path::PathBuf;

use crate::space_names::{SpaceName, SpaceSelector};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::{SpaceId, SpaceNumber};

use shoal_states::states;

mod waking;

states!(AlertKind: Variants {
    ApprovalRequested => "approval_requested",
    ApprovalWithdrawn => "approval_withdrawn",
    PushFailed => "push_failed",
    ThreadPosted => "thread_posted",
    ThreadForwarded => "thread_forwarded",
    ThreadResolved => "thread_resolved",
    ResourceBusy => "resource_busy",
    PortConflict => "port_conflict",
    AgentExited => "agent_exited",
    AgentStopped => "agent_stopped",
    AgentResumed => "agent_resumed",
    RecoveryBlocked => "recovery_blocked",
    MoveFinished => "move_finished",
    SpaceMoved => "space_moved",
    SpaceRemoved => "workspace_removed",
    ReadEnded => "read_ended",
    SpaceDone => "workspace_done",
    SpaceBlocked => "space_blocked",
    CleanupFailed => "cleanup_failed",
    RemovalFailed => "removal_failed",
    StopFailed => "stop_failed",
    HookFailed => "hook_failed",
    GateUnavailable => "gate_unavailable",
    Message => "message",
    ApprovalDecided => "approval_decided",
    ReviewFinished => "review_finished",
    ReadyMarked => "ready_marked",
    PrEnded => "pr_ended",
    GateDecided => "gate_decided",
    IdleWake => "idle_wake",
    WakeTimer => "wake_timer",
    TurnRetried => "turn_retried",
    ChatMessageUnsent => "chat_message_unsent",
    LoadWarning => "load_warning",
    JournalBounded => "journal_bounded",
    BlockersChanged => "blockers_changed",
    SpaceAbsorbed => "space_absorbed",
    SpaceReparented => "space_reparented",
    BaseChanged => "base_changed",
    BranchesConflict => "branches_conflict",
    ItemActivity => "item_activity",
    QueueStarted => "queue_started",
    QueueFailed => "queue_failed",
    StartWarned => "start_warned",
    IssueShared => "issue_shared",
    StartFailed => "start_failed",
    PreparationFailed => "preparation_failed",
    OutputsReset => "outputs_reset",
    DiskOutputsReset => "disk_outputs_reset",
    SeedFailed => "seed_failed",
    CachesEmptied => "caches_emptied",
    ResultsDeleted => "results_deleted",
    ForgeLimited => "forge_limited",
    SystemShutdown => "system_shutdown",
    DaemonStopped => "daemon_stopped",
    HandedOver => "handed_over",
    KeepAwakeFailed => "keep_awake_failed",
    RepositoryRemoved => "repository_removed",
    TrustLeft => "trust_left",
    TurnFailed => "turn_failed",
    StateReportFailed => "state_report_failed",
    EnvironmentProblem => "environment_problem",
    SyncFailed => "sync_failed",
    UpdateFailed => "update_failed",
    AccessStalled => "access_stalled",
    RunnerFailed => "runner_failed",
    JobsRerun => "jobs_rerun",
    ConfigIgnored => "config_ignored",
    UnassignFailed => "unassign_failed",
    ReleaseFailed => "release_failed",
    LeaseTaken => "lease_taken",
    HubRefused => "hub_refused",
    SpaceConflict => "space_conflict",
    SpaceRenumbered => "space_renumbered",
    AlertRenumbered => "alert_renumbered",
    HubExpired => "hub_expired",
    HubPackageRefused => "hub_package_refused",
    SpaceDiverged => "space_diverged",
    MachineUnreachable => "machine_unreachable",
    HandoverFailed => "handover_failed",
    SpacesTakenOver => "spaces_taken_over",
    SharedFileKept => "shared_file_kept",
    SharedRepositoryFailed => "shared_repository_failed",
    Rollout => "rollout",
    RevertEnded => "revert_ended",
    ThreadInvited => "thread_invited",
    PullOpeningEnded => "pull_opening_ended",
    CommandEnded => "command_ended",
    SeedImageDiffers => "seed_image_differs",
    WorktreeRemoved => "worktree_removed",
    CommandRunsLong => "command_runs_long",
    UnmergeEnded => "unmerge_ended",
    MergeEnded => "merge_ended",
    MergeQueueStopped => "merge_queue_stopped",
    ReviewRequested => "review_requested",
    ReviewCancelled => "review_cancelled",
    AgentSwitched => "agent_switched",
    AgentLimited => "agent_limited",
    WorktreeMerged => "worktree_merged",
    WatchChanged => "watch_changed",
    WorkStopped => "work_stopped",
    JobCutOff => "job_cut_off",
    WorktreeRenumbered => "worktree_renumbered",
    SavesKeptAside => "saves_kept_aside",
});

states!(Sender {
    User => "user",
    Space => "space",
    Shoal => "shoal",
});

impl Sender {
    pub fn of_party(party: &SpaceId) -> Self {
        match party.is_root() {
            true => Self::User,
            false => Self::Space,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Alert {
    /// Its number, which selects it while it is unread, and which a hub
    /// gives again some time after it is read.
    pub id: i64,
    /// Its place in the order its machine recorded alerts in, which never
    /// goes back, as a renumbered or reused number may.
    pub seq: i64,
    pub created_at: crate::time::UnixTime,
    pub kind: AlertKind,
    pub sender: Sender,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recipient: Option<AlertRecipient>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space: Option<SpaceName>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space_id: Option<SpaceId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<SpaceNumber>,
    pub message: String,
    /// The entities its message references with `[[selector]]`, in its
    /// recipient's numbering.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub references: Vec<crate::references::Mention>,
    pub read: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<crate::files::SentFile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<crate::hub::Machine>,
}

pub fn selector(number: i64) -> shoal_selectors::Selector {
    shoal_selectors::Selector::Alert(number.unsigned_abs())
}

/// The number of the alert `text` names where a position takes only
/// alerts: `a7`, or `7`.
pub fn parse_number(text: &str) -> anyhow::Result<i64> {
    use shoal_selectors::{Kind, Position};
    let number = Position::of(&[Kind::Alert]).parse(text)?.number();
    i64::try_from(number).map_err(|_| anyhow::anyhow!("`{text}` names no alert"))
}

impl Alert {
    pub fn recorded_on(&self, location: &crate::hub::Location) -> bool {
        match location {
            crate::hub::Location::Here => self.machine.is_none(),
            crate::hub::Location::Other(id) => self
                .machine
                .as_ref()
                .is_some_and(|machine| &machine.id == id),
        }
    }

    pub fn files_kept_on(&mut self, machine: &str) {
        for file in &mut self.files {
            file.copy.kept_on(machine);
        }
    }

    pub fn kept_on(&mut self, machine: &crate::hub::Machine) {
        self.files_kept_on(&machine.name);
        self.machine.get_or_insert_with(|| machine.clone());
    }

    pub fn attachments(&self) -> Vec<PathBuf> {
        crate::files::paths_here(&self.files)
    }

    pub fn text(&self) -> String {
        match self.space_label() {
            Some(space) => format!("{space}: {}", self.rendered_message()),
            None => self.rendered_message(),
        }
    }

    /// Its message with each entity reference in plain text.
    pub fn rendered_message(&self) -> String {
        crate::references::rendered_mentions(&self.message, &self.references)
    }

    pub fn space_label(&self) -> Option<String> {
        let name = self.space.as_ref()?;
        Some(match self.number {
            Some(number) => crate::space_names::label(number, name),
            None => name.to_string(),
        })
    }
}

/// Where a list showed an alert that a request acts on: its place in the
/// order of the machine that keeps it, and that machine, none for the one
/// the request goes to. A place alone repeats across machines.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ShownAlert {
    pub seq: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<shoal_ids::member_ids::MemberId>,
    /// The space it is for, none for the user. The request acts on it only
    /// while that space is on that machine, since another machine places
    /// its alerts in an order of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space: Option<SpaceId>,
}

impl ShownAlert {
    pub fn of(alert: &Alert) -> Self {
        Self {
            seq: alert.seq,
            machine: (alert.machine.as_ref()).map(|machine| machine.id.clone()),
            space: (alert.recipient.as_ref()).map(|recipient| recipient.id.clone()),
        }
    }
}

/// The machine that answered a listing of the space `space`'s alerts,
/// none for the one a request goes to. A request that marks what it showed
/// acts there alone, and only while the space is there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ListedOn {
    pub space: SpaceId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<shoal_ids::member_ids::MemberId>,
}

impl ListedOn {
    pub fn of(alert: &Alert) -> Option<Self> {
        Some(Self {
            space: alert.recipient.as_ref()?.id.clone(),
            machine: (alert.machine.as_ref()).map(|machine| machine.id.clone()),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MarkedOn {
    /// The machine that has this space, whoever each alert is for.
    Space(SpaceSelector),
    /// The machine that listed them, for the space whose alerts they are.
    Listed(ListedOn),
}

/// An alert as a request that acts on one it was shown names it: by its
/// number, and its place in its machine's order, which a request sent
/// before a hub gave the number again does not match.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MarkedAlert {
    pub id: i64,
    pub seq: i64,
}

impl MarkedAlert {
    pub fn of(alert: &Alert) -> Self {
        Self {
            id: alert.id,
            seq: alert.seq,
        }
    }

    pub fn is(&self, alert: &Alert) -> bool {
        self.id == alert.id && self.seq == alert.seq
    }
}

/// Where a follow of the user's alerts stands: the furthest place it
/// delivered in each machine's order of its alerts, since each machine's
/// come in their own order. Written as this machine's place, then
/// `,MACHINE=PLACE` for each other machine.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AlertCursor {
    pub here: i64,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub elsewhere: std::collections::BTreeMap<shoal_ids::member_ids::MemberId, i64>,
}

impl AlertCursor {
    pub fn passed(&self, alert: &Alert) -> bool {
        let delivered = match &alert.machine {
            None => self.here,
            Some(machine) => self.elsewhere.get(&machine.id).copied().unwrap_or(0),
        };
        alert.seq <= delivered
    }

    pub fn deliver(&mut self, alert: &Alert) {
        let delivered = match &alert.machine {
            None => &mut self.here,
            Some(machine) => self.elsewhere.entry(machine.id.clone()).or_default(),
        };
        *delivered = (*delivered).max(alert.seq);
    }
}

impl std::fmt::Display for AlertCursor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.here)?;
        for (machine, place) in &self.elsewhere {
            write!(f, ",{machine}={place}")?;
        }
        Ok(())
    }
}

impl std::str::FromStr for AlertCursor {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> anyhow::Result<Self> {
        let mut parts = text.split(',');
        let here = parts.next().unwrap_or_default().trim().parse()?;
        let mut elsewhere = std::collections::BTreeMap::new();
        for part in parts {
            let (machine, place) = (part.split_once('='))
                .ok_or_else(|| anyhow::anyhow!("{part:?} is not MACHINE=PLACE"))?;
            elsewhere.insert(machine.to_owned().into(), place.parse()?);
        }
        Ok(Self { here, elsewhere })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Sent {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub alerts: Vec<i64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub user: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub passed_up: bool,
    #[serde(flatten)]
    pub reached: Reached,
}

/// The copy of an alert that a machine keeps for the members of a set it
/// has: the number the machine `owner` gave the alert, and the delivery that
/// every request about the copy names it by.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AlertCopy {
    pub number: i64,
    pub delivery: shoal_ids::delivery_ids::DeliveryId,
    pub owner: shoal_ids::member_ids::MemberId,
}

/// Whom a withdrawal took an alert back from on one machine, and who had
/// read it, which keeps it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TakenBack {
    /// The spaces that had not read it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spaces: Vec<AlertRecipient>,
    /// Whether the user had not read it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub user: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub read_by: Vec<AlertRecipient>,
}

impl TakenBack {
    /// Whether it took the alert back from anyone.
    pub fn any(&self) -> bool {
        self.user || !self.spaces.is_empty()
    }

    /// Add whom another machine took the alert back from.
    pub fn add(&mut self, other: TakenBack) {
        self.spaces.extend(other.spaces);
        self.user |= other.user;
        self.read_by.extend(other.read_by);
    }
}

/// An alert its sender withdrew: from whom, and the machines whose members
/// may still read it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Withdrawn {
    pub id: i64,
    pub message: String,
    #[serde(flatten)]
    pub taken: TakenBack,
    /// Offline machines, which withdraw it once they connect.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub waiting: Vec<crate::hub::Machine>,
    /// Machines the withdrawal did not reach, for which it can run again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unreached: Vec<UnreachedMachine>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct UnreachedMachine {
    pub machine: crate::hub::Machine,
    pub error: String,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Cleared {
    pub cleared: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Reached {
    pub now: Vec<ReachedSpace>,
    pub on_start: Vec<ReachedSpace>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub without_agent: Vec<ReachedSpace>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub refused: Vec<RefusedSpace>,
    /// Members of a set that no machine has any more, as a removal since
    /// the set resolved leaves them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing: Vec<MissingSpace>,
}

impl Reached {
    /// Whether the alert waits for the agent of any space, or for one to
    /// start there.
    pub fn any(&self) -> bool {
        !(self.now.is_empty() && self.on_start.is_empty() && self.without_agent.is_empty())
    }

    /// Add the spaces that another machine sent the same alert to.
    pub fn add(&mut self, other: Reached) {
        self.now.extend(other.now);
        self.on_start.extend(other.on_start);
        self.without_agent.extend(other.without_agent);
        self.refused.extend(other.refused);
        self.missing.extend(other.missing);
    }

    pub fn is_empty(&self) -> bool {
        self.now.is_empty()
            && self.on_start.is_empty()
            && self.without_agent.is_empty()
            && self.refused.is_empty()
            && self.missing.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MissingSpace {
    pub space: SpaceSelector,
    pub error: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ReachedSpace {
    #[serde(flatten)]
    pub space: Recipient,
    pub worktree: bool,
    /// Whether the alert starts the turn of the space's agent, rather than
    /// waiting for its next activity.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub wakes: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RefusedSpace {
    #[serde(flatten)]
    pub space: Recipient,
    pub worktree: bool,
    pub error: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Recipient {
    pub number: SpaceNumber,
    pub id: SpaceId,
    pub name: SpaceName,
}

impl Recipient {
    pub fn label(&self) -> String {
        crate::space_names::label(self.number, &self.name)
    }
}

/// The space an alert is for: with its number and name while this machine
/// keeps the space's record, and by its ID alone once the space is removed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AlertRecipient {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<SpaceNumber>,
    pub id: SpaceId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<SpaceName>,
}

impl AlertRecipient {
    pub fn label(&self) -> String {
        match (self.number, &self.name) {
            (Some(number), Some(name)) => crate::space_names::label(number, name),
            (None, Some(name)) => name.to_string(),
            (_, None) => self.id.to_string(),
        }
    }
}
