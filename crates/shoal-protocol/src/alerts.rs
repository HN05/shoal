//! Alerts, the one-way notices to the user or a space's agent, and their
//! kinds.
use std::path::PathBuf;

use crate::space_names::{SpaceName, SpaceSelector};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::{SpaceId, SpaceNumber};

use shoal_states::states;

states!(AlertKind: Variants {
    ApprovalRequested => "approval_requested",
    /// A workspace's agent withdrew an approval request the user had been shown.
    ApprovalWithdrawn => "approval_withdrawn",
    /// A push the user approved failed; approving it again retries.
    PushFailed => "push_failed",
    /// A post in a thread the recipient opened, holds or linked.
    ThreadPosted => "thread_posted",
    /// A thread came to the recipient from its earlier holder.
    ThreadForwarded => "thread_forwarded",
    /// A thread the recipient opened or holds was resolved or reopened.
    ThreadResolved => "thread_resolved",
    /// A resource or simulator request found no free capacity.
    ResourceBusy => "resource_busy",
    /// A preferred port was in use.
    PortConflict => "port_conflict",
    /// An agent launched through a Shoal shortcut ended.
    AgentExited => "agent_exited",
    /// The overload monitor asked a tracked agent to stop.
    AgentStopped => "agent_stopped",
    /// A stopped agent was authorized to restore its session.
    AgentResumed => "agent_resumed",
    /// A daemon restart left a stopped agent's processes uncertain.
    RecoveryBlocked => "recovery_blocked",
    /// A move ended where no command followed it to its end: one Shoal
    /// finished after its worker went, or one that waited for the turn of
    /// the agent it stops.
    MoveFinished => "move_finished",
    /// A space moved here from another joined machine, which its agent
    /// hears as it continues here.
    SpaceMoved => "space_moved",
    /// The daemon removed or forgot a space on its own.
    SpaceRemoved => "workspace_removed",
    /// A space whose worktree the recipient read lost it here, as its
    /// removal, conversion or move does, which ended the read.
    ReadEnded => "read_ended",
    /// An agent explicitly marked its space's work finished.
    SpaceDone => "workspace_done",
    /// A space's progress came to record what blocks it.
    SpaceBlocked => "space_blocked",
    /// An automatic removal was attempted and the workspace retained, or a
    /// cleanup pass failed.
    CleanupFailed => "cleanup_failed",
    /// A removal the user asked for failed after the command returned, and
    /// the workspace stays.
    RemovalFailed => "removal_failed",
    /// Disk protection, a system shutdown or the daemon's exit could not
    /// stop a workspace's tracked executions.
    StopFailed => "stop_failed",
    /// A best-effort event hook failed.
    HookFailed => "hook_failed",
    /// The gate could not be set up to decide a request, as when no agent
    /// it can run is configured, which denied the request.
    GateUnavailable => "gate_unavailable",
    /// Text the user or a space sent.
    Message => "message",
    /// A decision on an approval request the space made.
    ApprovalDecided => "approval_decided",
    /// The findings of a review of the space's work.
    ReviewFinished => "review_finished",
    /// A space below marked its work ready for review.
    ReadyMarked => "ready_marked",
    /// An assigned PR of a space below with an agent of its own merged or
    /// closed unmerged.
    PrEnded => "pr_ended",
    /// The gate decided an approval request of a space below.
    GateDecided => "gate_decided",
    /// The agent stayed idle as long as its mode wakes it after.
    IdleWake => "idle_wake",
    /// A timer the agent set with `shoal sleep` ran out.
    WakeTimer => "wake_timer",
    /// Shoal retries a turn an API failure ended.
    TurnRetried => "turn_retried",
    /// A turn's final message the agent marked to send went unsent: a
    /// prompt the user submitted answered the turn, or sending it failed.
    ChatMessageUnsent => "chat_message_unsent",
    /// The machine's memory, CPU or disk space runs short.
    LoadWarning => "load_warning",
    /// A space's journal held more events of one high-volume kind than its
    /// bound, so retention dropped the oldest.
    JournalBounded => "journal_bounded",
    /// What blocks the space's work changed.
    BlockersChanged => "blockers_changed",
    /// Another space's work was absorbed into the space.
    SpaceAbsorbed => "space_absorbed",
    /// A space moved to another place in the tree, as `shoal reparent` asks.
    SpaceReparented => "space_reparented",
    /// The branch the space builds on changed.
    BaseChanged => "base_changed",
    /// A space's branch conflicts with another unfinished space's.
    BranchesConflict => "branches_conflict",
    /// Activity on the issues and PRs of a space below without an agent of
    /// its own, which another machine runs.
    ItemActivity => "item_activity",
    /// The daemon started an agent from the queue.
    QueueStarted => "queue_started",
    /// A queued agent could not start.
    QueueFailed => "queue_failed",
    /// Starting a space warned, as of an item it could not link.
    StartWarned => "start_warned",
    /// Two spaces off one ancestor line came to work the same issue.
    IssueShared => "issue_shared",
    /// A new chat's agent did not start, and the daemon removed the chat.
    StartFailed => "start_failed",
    /// The preparation of a workspace a start opened failed: creating its
    /// worktree, its setup or its post-setup hook.
    PreparationFailed => "preparation_failed",
    /// A seed build failed, or a new workspace could not start from it.
    SeedFailed => "seed_failed",
    /// Disk space cleanup emptied a repository's shared caches.
    CachesEmptied => "caches_emptied",
    /// Disk space cleanup deleted the files kept for a removed workspace or an
    /// removed chat.
    ResultsDeleted => "results_deleted",
    /// A forge limits the requests Shoal sends it, so polling waits.
    ForgeLimited => "forge_limited",
    /// The daemon stopped tracked work before the system shut down.
    SystemShutdown => "system_shutdown",
    /// The daemon stopped tracked work before a signal ended it.
    DaemonStopped => "daemon_stopped",
    /// The daemon handed spaces with something to do over to other
    /// machines, once the user walked away or before the machine slept.
    HandedOver => "handed_over",
    /// The sleep inhibitor `keep_awake` holds could not start or ended.
    KeepAwakeFailed => "keep_awake_failed",
    /// The daemon removed a contribution repository nothing was left of.
    RepositoryRemoved => "repository_removed",
    /// Removing or moving a repository left agents' trust entries for its
    /// old directories, or did not trust its new ones.
    TrustLeft => "trust_left",
    /// An API failure ended an agent's turn and Shoal does not retry it.
    TurnFailed => "turn_failed",
    /// An agent's hook could not report its turn state.
    StateReportFailed => "state_report_failed",
    /// The daemon's environment or the global config has a problem, such as
    /// a missing tool, found when the daemon starts or reloads its config.
    EnvironmentProblem => "environment_problem",
    /// A repository's default branch has not synced with its remote for a while.
    SyncFailed => "sync_failed",
    /// Shoal could not check for, download or install a newer release on
    /// its own.
    UpdateFailed => "update_failed",
    /// File access in a directory timed out, as under heavy memory pressure or
    /// while a macOS privacy prompt waits.
    AccessStalled => "access_stalled",
    /// A repository's runner could not register, be deleted or run a job.
    RunnerFailed => "runner_failed",
    /// The runner reran on their forges CI jobs that the machine's sleep or
    /// a shutdown cut off.
    JobsRerun => "jobs_rerun",
    /// The current config format rejects a workspace's config file, which
    /// Shoal ignores.
    ConfigIgnored => "config_ignored",
    /// Shoal could not change an issue's assignees as its links say: take
    /// back an assignee it added once no space linked the issue, or put the
    /// agent account on while an agent works it or take it off once none
    /// does.
    UnassignFailed => "unassign_failed",
    /// A lease could not be released when the agent or demo that acquired
    /// it ended, and stays held.
    ReleaseFailed => "release_failed",
    /// Shoal took back a lease an asleep agent kept, which the agent reads
    /// once it runs again.
    LeaseTaken => "lease_taken",
    /// The hub refused a machine or device, such as for another version,
    /// or this machine's link to the hub.
    HubRefused => "hub_refused",
    /// A second joined machine reported a space under an ID another
    /// machine's space has.
    SpaceConflict => "space_conflict",
    /// The hub gave a space a new number, since a space on another of its
    /// machines held its number first.
    SpaceRenumbered => "space_renumbered",
    /// The hub gave an unread alert the space sent a new number, since an
    /// alert on another of its machines took its number first.
    AlertRenumbered => "alert_renumbered",
    /// The hub dropped a request or event it held for an offline machine
    /// once it expired.
    HubExpired => "hub_expired",
    /// The hub refused an intermittent machine's package of a space, as
    /// while its disk is low.
    HubPackageRefused => "hub_package_refused",
    /// A space another machine took over changed here after the package
    /// the takeover went by, and this machine removed its copy.
    SpaceDiverged => "space_diverged",
    /// An intermittent machine, or one that announced its sleep, stayed
    /// unreachable while its spaces had work to do.
    MachineUnreachable => "machine_unreachable",
    /// A space a machine handed over as it shut down, or that the hub took
    /// over from a sleeping machine, did not continue on the machine the
    /// hub placed it on, so it stays on its own.
    HandoverFailed => "handover_failed",
    /// The hub continued spaces of a machine that slept with work to do on
    /// another machine.
    SpacesTakenOver => "spaces_taken_over",
    /// The hub's copy of a shared config file, or of a shared repository's
    /// local config, replaced an edit this machine had not sent it, which
    /// Shoal kept as a backup.
    SharedFileKept => "shared_file_kept",
    /// A repository another machine of the hub shares could not be
    /// registered here.
    SharedRepositoryFailed => "shared_repository_failed",
});

states!(Sender {
    /// The user, from a terminal outside every space.
    User => "user",
    /// A space's agent or process.
    Space => "space",
    /// Shoal itself, about an event it saw.
    Shoal => "shoal",
});

impl Sender {
    /// The sender the party `party` speaks as: the user for the root at
    /// space 0, else its space.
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
    /// The space the alert is for; none when it is for the user.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recipient: Option<Recipient>,
    /// The space that sent the alert, or else the space it is about, by
    /// its name then; kept after removal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space: Option<SpaceName>,
    /// The ID of that space, which selects it while it exists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space_id: Option<SpaceId>,
    /// That space's number while it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<SpaceNumber>,
    /// Empty when the alert is only its files.
    pub message: String,
    pub read: bool,
    /// Shoal's copies of the files attached to it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<crate::files::SentFile>,
    /// The other joined machine that keeps it: one that recorded an alert
    /// to the user, or answered a request for a space's alerts there; none
    /// for this machine's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<crate::hub::Machine>,
}

/// The selector of the alert numbered `number`: `a7`.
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
    /// Its files as a machine other than `machine`, which keeps them, sees
    /// them.
    pub fn files_kept_on(&mut self, machine: &str) {
        for file in &mut self.files {
            file.copy.kept_on(machine);
        }
    }

    /// The alert as a machine other than `machine`, which answered with
    /// it, reads it: kept there, with its files.
    pub fn kept_on(&mut self, machine: &crate::hub::Machine) {
        self.files_kept_on(&machine.name);
        self.machine.get_or_insert_with(|| machine.clone());
    }

    /// The paths of Shoal's copies of its files that this machine keeps.
    pub fn attachments(&self) -> Vec<PathBuf> {
        crate::files::paths_here(&self.files)
    }

    /// Its text as an agent reads it, after the space it names.
    pub fn text(&self) -> String {
        match self.space_label() {
            Some(space) => format!("{space}: {}", self.message),
            None => self.message.clone(),
        }
    }

    /// The space it names, by its number while it has one, since names
    /// repeat.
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
    /// Where the listing that showed `alert` was answered, for an alert to
    /// a space.
    pub fn of(alert: &Alert) -> Option<Self> {
        Some(Self {
            space: alert.recipient.as_ref()?.id.clone(),
            machine: (alert.machine.as_ref()).map(|machine| machine.id.clone()),
        })
    }
}

/// The machine that keeps the alerts a request marks read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MarkedOn {
    /// The one that has the space now, which the request goes to.
    Space(SpaceSelector),
    /// The one that answered the listing that showed them.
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

    /// Whether it is `alert`.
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
    /// Whether a follow at this cursor delivered `alert` already.
    pub fn passed(&self, alert: &Alert) -> bool {
        let delivered = match &alert.machine {
            None => self.here,
            Some(machine) => self.elsewhere.get(&machine.id).copied().unwrap_or(0),
        };
        alert.seq <= delivered
    }

    /// Move past `alert`, which the follow delivered.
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

/// Where an alert went: the alerts recorded, which their sender may
/// withdraw while unread, to the user or the spaces it reached, or passed
/// up to a coordinator on another machine.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Sent {
    /// The IDs of the alerts recorded, one for each recipient that took it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub alerts: Vec<i64>,
    /// Whether it went to the user.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub user: bool,
    /// Whether it went to the coordinator on another machine.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub passed_up: bool,
    /// The spaces it reached.
    #[serde(flatten)]
    pub reached: Reached,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Cleared {
    /// Alerts deleted, read or not.
    pub cleared: u64,
}

/// The spaces a message reached, by whether their agent receives it now or
/// once it next runs, or they have none.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Reached {
    /// The spaces whose agent runs.
    pub now: Vec<ReachedSpace>,
    /// The spaces whose agent is stopped, queued, waits for its restore or
    /// has a wrapper waiting to reattach.
    pub on_start: Vec<ReachedSpace>,
    /// The space without an agent, where the message waits for one to
    /// start; never one a message to every agent reaches.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub without_agent: Vec<ReachedSpace>,
    /// The spaces that refused the message, such as one whose unread
    /// messages are full, which the others still received.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub refused: Vec<RefusedSpace>,
}

impl Reached {
    pub fn is_empty(&self) -> bool {
        self.now.is_empty()
            && self.on_start.is_empty()
            && self.without_agent.is_empty()
            && self.refused.is_empty()
    }
}

/// A space a message reached, with whether it has a worktree, which its
/// label marks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ReachedSpace {
    #[serde(flatten)]
    pub space: Recipient,
    pub worktree: bool,
}

/// A space that refused a message, with why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RefusedSpace {
    #[serde(flatten)]
    pub space: ReachedSpace,
    pub error: String,
}

/// A space a message was sent to, by its number, ID and name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Recipient {
    pub number: SpaceNumber,
    pub id: SpaceId,
    pub name: SpaceName,
}

impl Recipient {
    /// Its number with its name, as text that names it does.
    pub fn label(&self) -> String {
        crate::space_names::label(self.number, &self.name)
    }
}
