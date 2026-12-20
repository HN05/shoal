# Generated from Shoal's pinned commands by shoal-cli's tests: rewrite it with SHOAL_WRITE_PINS=1.
from __future__ import annotations

from dataclasses import dataclass
from typing import Any, Dict, List, Literal, Optional, Tuple, Union

from . import _runtime


@dataclass(frozen=True)
class AbsorbEvent:
    space: SpaceRef
    method: Optional[MergeMethod] = _runtime.field(absent=None)
    links: Optional[List[str]] = _runtime.field(absent=None)
    files: Optional[List[str]] = _runtime.field(absent=None)
    threads: Optional[List[ItemNumber]] = _runtime.field(absent=None)
    children: Optional[List[SpaceRef]] = _runtime.field(absent=None)
    carried: Optional[List[str]] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Absorbed:
    space: SpaceRef
    into: SpaceRef
    merge: Optional[AbsorbedCode] = _runtime.field(absent=None)
    carried: Optional[List[str]] = _runtime.field(absent=None)
    discarded: Optional[bool] = _runtime.field(absent=None)
    links: SpaceLinks
    files: Optional[List[str]] = _runtime.field(absent=None)
    threads: Optional[List[ItemNumber]] = _runtime.field(absent=None)
    children: Optional[List[SpaceRef]] = _runtime.field(absent=None)
    withdrawn: Optional[List[ItemNumber]] = _runtime.field(absent=None)
    warnings: Optional[List[str]] = _runtime.field(absent=None)


@dataclass(frozen=True)
class AbsorbedCode:
    branch: BranchName
    into: BranchName
    method: MergeMethod
    commit: CommitId
    commits: Optional[List[str]] = _runtime.field(absent=None)
    updated: bool


@dataclass(frozen=True)
class AccessStall:
    directory: str
    path: str
    since: UnixTime
    reason: str


@dataclass(frozen=True)
class AcquirerAgent:
    kind: Literal["agent"]
    space_id: SpaceId


@dataclass(frozen=True)
class AcquirerDemo:
    kind: Literal["demo"]
    execution_id: ExecutionId


@dataclass(frozen=True)
class AcquirerUser:
    kind: Literal["user"]


@dataclass(frozen=True)
class ActionSpecification:
    action: str
    repository: Optional[RepositoryId] = _runtime.field(absent=None)
    space: Optional[SpaceId] = _runtime.field(absent=None)
    worktree: Optional[WorktreeId] = _runtime.field(absent=None)
    detail: Optional[str] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Agent2:
    space: SpaceName
    agent: Optional[Agent] = _runtime.field(absent=None)
    machine: Optional[str] = _runtime.field(absent=None)


@dataclass(frozen=True)
class AgentEvent:
    name: Agent
    execution_id: Optional[ExecutionId]
    mode: Optional[str]
    exit_code: Optional[int]
    oom_kills: Optional[int] = _runtime.field(absent=None)
    source: Optional[LaunchSource] = _runtime.field(absent=None)
    cause: Optional[EndCause] = _runtime.field(absent=None)


@dataclass(frozen=True)
class AgentRestart:
    wait: Optional[bool] = _runtime.field(absent=None)
    in_place: Optional[bool] = _runtime.field(absent=None)
    sequential: Optional[bool] = _runtime.field(absent=None)
    change: Optional[PermissionChange] = _runtime.field(absent=None)


@dataclass(frozen=True)
class AgentStageAsleep:
    state: Literal["asleep"]
    cause: EndCause


@dataclass(frozen=True)
class AgentStageFailed:
    state: Literal["failed"]


@dataclass(frozen=True)
class AgentStageNone:
    state: Literal["none"]


@dataclass(frozen=True)
class AgentStageQueued:
    state: Literal["queued"]
    start: StartKind


@dataclass(frozen=True)
class AgentStageRestarting:
    state: Literal["restarting"]


@dataclass(frozen=True)
class AgentStageRunning:
    state: Literal["running"]
    turn: Optional[AgentState] = _runtime.field(absent=None)


@dataclass(frozen=True)
class AgentStageStarting:
    state: Literal["starting"]
    start: StartKind


@dataclass(frozen=True)
class AgentStageStopped:
    state: Literal["stopped"]
    cause: Optional[EndCause] = _runtime.field(absent=None)


@dataclass(frozen=True)
class AgentStageUnknown:
    state: Literal["unknown"]


@dataclass(frozen=True)
class AgentStateEvent:
    state: Optional[AgentState]


@dataclass(frozen=True)
class AgentStatus:
    state: AgentState
    since: UnixTime
    prompt_cache_expires_at: Optional[UnixTime] = _runtime.field(absent=None)


@dataclass(frozen=True)
class AgentSwitch:
    space: Space2
    from_: Optional[Agent] = _runtime.field(json="from")
    to: Agent
    at_once: bool


@dataclass(frozen=True)
class Alert:
    id: int
    seq: int
    created_at: UnixTime
    kind: AlertKind
    sender: Sender
    recipient: Optional[AlertRecipient] = _runtime.field(absent=None)
    space: Optional[SpaceName] = _runtime.field(absent=None)
    space_id: Optional[SpaceId] = _runtime.field(absent=None)
    number: Optional[SpaceNumber] = _runtime.field(absent=None)
    message: str
    references: Optional[List[Mention]] = _runtime.field(absent=None)
    read: bool
    files: Optional[List[SentFile]] = _runtime.field(absent=None)
    machine: Optional[Machine] = _runtime.field(absent=None)


@dataclass(frozen=True)
class AlertEvent:
    message: str
    alerts: Optional[List[int]] = _runtime.field(absent=None)


@dataclass(frozen=True)
class AlertLine:
    from_: Party = _runtime.field(json="from")
    to: Party
    read: bool
    message: str


@dataclass(frozen=True)
class AlertRecipient:
    number: Optional[SpaceNumber] = _runtime.field(absent=None)
    id: SpaceId
    name: Optional[SpaceName] = _runtime.field(absent=None)


@dataclass(frozen=True)
class AllowedReactions:
    names: List[str]
    accepts_other_names: bool


@dataclass(frozen=True)
class Answer:
    post: Optional[int] = _runtime.field(absent=None)
    action: str
    values: Optional[Dict[str, Any]] = _runtime.field(absent=None)


@dataclass(frozen=True)
class ApprovalEvent:
    space_number: SpaceNumber
    item: int
    number: str
    target: str
    subject: str
    status: DecisionStatus


@dataclass(frozen=True)
class ApprovalLine:
    name: str
    status: DecisionStatus


@dataclass(frozen=True)
class ApprovalRequest:
    space_number: SpaceNumber
    item: int
    selector: str
    key: Optional[str] = _runtime.field(absent=None)
    space_id: SpaceId
    space: Optional[SpaceName]
    space_removed: Optional[bool] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId] = _runtime.field(absent=None)
    target: Target
    name: str
    specification: Specification
    lifetime: Lifetime
    reason: str
    status: DecisionStatus
    created_at: UnixTime
    decided_at: Optional[UnixTime]
    active: bool
    routed: Optional[bool] = _runtime.field(absent=None)
    decider: Optional[SpaceId] = _runtime.field(absent=None)
    decidable: Optional[bool] = _runtime.field(absent=None)
    url: Optional[ItemRef] = _runtime.field(absent=None)
    warnings: Optional[List[str]] = _runtime.field(absent=None)
    operation: Optional[str] = _runtime.field(absent=None)
    gate: Optional[GateStep] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Arrived:
    space: Space2
    queued: Optional[List[QueueEntry]] = _runtime.field(absent=None)
    taken_over: Optional[TakenOver] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Asleep:
    cause: EndCause
    between_turns: Optional[bool] = _runtime.field(absent=None)
    readings: Optional[bool] = _runtime.field(absent=None)
    oom_kills: Optional[OomBackoff] = _runtime.field(absent=None)
    keeps: Optional[List[KeptLease]] = _runtime.field(absent=None)
    held: Optional[HeldBy] = _runtime.field(absent=None)


@dataclass(frozen=True)
class AttachedFileMachine:
    id: int
    space: AttachedTo
    source: FileSource
    name: str
    title: Optional[str] = _runtime.field(absent=None)
    bytes: int
    created_at: UnixTime
    attached_by: Attacher
    session: Optional[SessionCopy] = _runtime.field(absent=None)
    expires_at: Optional[UnixTime] = _runtime.field(absent=None)
    machine: str


@dataclass(frozen=True)
class AttachedFilePath:
    id: int
    space: AttachedTo
    source: FileSource
    name: str
    title: Optional[str] = _runtime.field(absent=None)
    bytes: int
    created_at: UnixTime
    attached_by: Attacher
    session: Optional[SessionCopy] = _runtime.field(absent=None)
    expires_at: Optional[UnixTime] = _runtime.field(absent=None)
    path: str


@dataclass(frozen=True)
class AttachedTo:
    id: SpaceId
    name: SpaceName


@dataclass(frozen=True)
class AttacherAgent:
    kind: Literal["agent"]
    agent: Agent
    execution: ExecutionId
    session: Optional[AgentSessionId] = _runtime.field(absent=None)


@dataclass(frozen=True)
class AttacherUser:
    kind: Literal["user"]


@dataclass(frozen=True)
class Attachment:
    path: str
    alt: Optional[str]


@dataclass(frozen=True)
class AuditEntry:
    id: int
    workspace_id: SpaceId
    workspace_name: SpaceName
    repository_id: RepositoryId
    execution_id: Optional[ExecutionId]
    requested_at: UnixTime
    updated_at: UnixTime
    attempts: int
    request: SimRequest
    status: CleanRequestStatus
    action: Optional[CleanAction]
    simulator_id: Optional[str]
    udid: Optional[str]
    apps_removed: Optional[int]
    erase_completed: bool
    evicted: List[EvictedDevice]
    error: Optional[str]


@dataclass(frozen=True)
class AuthorForge:
    by: Literal["forge"]
    login: str
    user: Optional[bool] = _runtime.field(absent=None)


@dataclass(frozen=True)
class AuthorReviewer:
    by: Literal["reviewer"]
    space: ThreadSpace
    agent: Agent


@dataclass(frozen=True)
class AuthorSpace:
    by: Literal["space"]
    space: ThreadSpace


@dataclass(frozen=True)
class AuthorUser:
    by: Literal["user"]


@dataclass(frozen=True)
class AutoMerge:
    method: Optional[MergeMethod]


@dataclass(frozen=True)
class BackgroundRemoval:
    children: List[SpaceName]


@dataclass(frozen=True)
class Bare:
    repository_id: Optional[RepositoryId]


@dataclass(frozen=True)
class Base:
    commit: CommitId
    reference: Optional[str] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Bases:
    base_worktree: Optional[WrittenWorktree]
    stacked_worktrees: List[WrittenWorktree]


@dataclass(frozen=True)
class BlockerEvent:
    kind: BlockerKind
    target: str
    name: str
    reason: str
    lookup_failed: Optional[str] = _runtime.field(absent=None)
    step: Optional[str] = _runtime.field(absent=None)
    cleared: Optional[str] = _runtime.field(absent=None)


@dataclass(frozen=True)
class BlockingEntity:
    kind: Literal["entity"]
    selector: Selector


@dataclass(frozen=True)
class BlockingNamed:
    kind: Literal["named"]
    name: str


@dataclass(frozen=True)
class BranchSpace:
    id: SpaceId
    number: SpaceNumber
    name: SpaceName
    state: SpaceWork


@dataclass(frozen=True)
class CacheCleanupBusy:
    repository: str
    repository_id: RepositoryId
    outcome: Literal["busy"]
    caches: List[str]


@dataclass(frozen=True)
class CacheCleanupEmptied:
    repository: str
    repository_id: RepositoryId
    outcome: Literal["emptied"]
    caches: List[str]


@dataclass(frozen=True)
class CacheCleanupFailed:
    repository: str
    repository_id: RepositoryId
    outcome: Literal["failed"]
    error: str


@dataclass(frozen=True)
class CachePlan:
    path: str
    device: int
    inodes: Dict[str, int]


@dataclass(frozen=True)
class Caffeine:
    since: UnixTime
    level: KeepAwake
    ends: CaffeineEnd


@dataclass(frozen=True)
class CaffeineEndVariant1:
    at: UnixTime


@dataclass(frozen=True)
class CancelledRestarts:
    cancelled: List[RestartSpace]
    unrecorded: List[RestartSpace]
    failed: Optional[List[Failure]] = _runtime.field(absent=None)


@dataclass(frozen=True)
class CancelledRun:
    workspace: SpaceName
    run: str


@dataclass(frozen=True)
class Capabilities:
    forge: str
    capabilities: List[Entry3]


@dataclass(frozen=True)
class Capacity:
    repositories: Optional[List[Registered2]] = _runtime.field(absent=None)
    agents: Optional[List[str]] = _runtime.field(absent=None)
    default_agent: Optional[str] = _runtime.field(absent=None)
    modes: Optional[List[Mode]] = _runtime.field(absent=None)
    max_heavy_agents: Optional[int] = _runtime.field(absent=None)
    heavy_free: int
    light_free: bool
    memory_free: Optional[int] = _runtime.field(absent=None)
    heavy_waiting: int
    away: Optional[bool] = _runtime.field(absent=None)
    paused: Optional[UnixTime] = _runtime.field(absent=None)
    at_risk: Optional[bool] = _runtime.field(absent=None)


@dataclass(frozen=True)
class CarriedSpace:
    remote_url: Optional[str] = _runtime.field(absent=None)
    prerequisite: Optional[str]
    bundle: Optional[int] = _runtime.field(absent=None)
    record: RemovedSpace
    sessions: Sessions


@dataclass(frozen=True)
class Catalog:
    ports: PortCatalog
    simulators: SimulatorCatalog
    containers: ContainerCatalog
    resources: Catalog2
    secrets: SecretCatalog


@dataclass(frozen=True)
class Catalog2:
    pools: List[CatalogPool]


@dataclass(frozen=True)
class CatalogPool:
    name: str
    scope: Scope
    capacity: int
    reason: Optional[str]
    resources: Dict[str, ResourceConfig]


@dataclass(frozen=True)
class CatalogSecret:
    name: str
    tools: List[str]
    requires_approval: bool
    approval_lifetime: Lifetime


@dataclass(frozen=True)
class ChainedMode:
    mode: Optional[str] = _runtime.field(absent=None)
    given: PermissionsConfig


@dataclass(frozen=True)
class Changed:
    label: Label


@dataclass(frozen=True)
class ChatMarkAlert:
    kind: Literal["alert"]
    to: MarkedRecipients


@dataclass(frozen=True)
class ChatMarkPost:
    kind: Literal["post"]
    thread: ItemNumber


@dataclass(frozen=True)
class ChatMarked:
    mark: ChatMark
    replaced: Optional[ChatMark] = _runtime.field(absent=None)


@dataclass(frozen=True)
class CheckLog:
    url: str
    name: str
    job_url: Optional[str] = _runtime.field(absent=None)
    text: str
    truncated: bool
    failure: JobFailure


@dataclass(frozen=True)
class CheckResult:
    name: str
    result: CheckState
    description: Optional[str] = _runtime.field(absent=None)


@dataclass(frozen=True)
class CheckoutCreated:
    state: Literal["created"]
    base: Base
    git_dir: str


@dataclass(frozen=True)
class CheckoutPending:
    state: Literal["pending"]
    base: Optional[Base] = _runtime.field(absent=None)
    git_dir: Optional[str] = _runtime.field(absent=None)


@dataclass(frozen=True)
class CheckoutSync:
    repository_id: RepositoryId
    synced_at: Optional[UnixTime] = _runtime.field(absent=None)
    failing_since: Optional[UnixTime] = _runtime.field(absent=None)
    error: Optional[str] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Checkpoint:
    worktree_id: WorktreeId
    repository_id: RepositoryId
    number: CheckpointNumber
    name: Optional[str] = _runtime.field(absent=None)
    cause: CheckpointCause
    branch: Optional[BranchName]
    head: CommitId
    commit: CommitId
    files_omitted: bool
    created_at: UnixTime
    expires_at: UnixTime


@dataclass(frozen=True)
class ChecksFailed:
    state: Literal["failed"]
    names: List[str]


@dataclass(frozen=True)
class ChecksPassed:
    state: Literal["passed"]


@dataclass(frozen=True)
class ChecksPending:
    state: Literal["pending"]


@dataclass(frozen=True)
class ChildAt:
    id: SpaceId
    number: SpaceNumber
    name: SpaceName
    mode: Optional[str] = _runtime.field(absent=None)
    narrowing: Optional[PermissionsConfig] = _runtime.field(absent=None)
    links: SpaceLinks
    review: Optional[List[ReviewMark]] = _runtime.field(absent=None)
    holds: Optional[List[SpaceHold]] = _runtime.field(absent=None)
    agent_state: Optional[AgentStatus] = _runtime.field(absent=None)
    coordinator_state: Optional[AgentState] = _runtime.field(absent=None)
    agent: Optional[Agent] = _runtime.field(absent=None)
    progress: Optional[Progress] = _runtime.field(absent=None)
    sleep: Optional[Sleep] = _runtime.field(absent=None)
    wake_at: Optional[UnixTime] = _runtime.field(absent=None)
    asleep: Optional[Asleep] = _runtime.field(absent=None)
    restart: Optional[AgentRestart] = _runtime.field(absent=None)
    completion: Optional[Completion] = _runtime.field(absent=None)
    disposable: bool
    hidden: Optional[bool] = _runtime.field(absent=None)
    started_at: UnixTime
    tmp_dir: Optional[str] = _runtime.field(absent=None)
    parent: Optional[SpaceRef]
    children: Optional[List[SpaceRef]] = _runtime.field(absent=None)
    accesses: Optional[List[WorktreeAccess]] = _runtime.field(absent=None)
    workdir: Workdir
    space_state: SpaceState
    usage: Optional[WorkspaceUsage] = _runtime.field(absent=None)
    job: Optional[QueuedJob] = _runtime.field(absent=None)
    repository_id: RepositoryId
    worktree_id: WorktreeId
    worktree_number: WorktreeNumber
    path: str
    copied_from: Optional[CopiedFrom] = _runtime.field(absent=None)
    state: WorkspaceState
    error: Optional[str]
    checkout: Checkout
    latest_review: Optional[ReviewStatus] = _runtime.field(absent=None)
    setup_skipped: bool
    preparation_waits: Optional[PreparationWait] = _runtime.field(absent=None)
    base_worktree: Optional[WrittenWorktree] = _runtime.field(absent=None)
    builds_on: Optional[int] = _runtime.field(absent=None)
    stacked_worktrees: Optional[List[WrittenWorktree]] = _runtime.field(absent=None)
    at: StartingCommit


@dataclass(frozen=True)
class ChildBranch:
    id: SpaceId
    number: SpaceNumber
    name: SpaceName
    mode: Optional[str] = _runtime.field(absent=None)
    narrowing: Optional[PermissionsConfig] = _runtime.field(absent=None)
    links: SpaceLinks
    review: Optional[List[ReviewMark]] = _runtime.field(absent=None)
    holds: Optional[List[SpaceHold]] = _runtime.field(absent=None)
    agent_state: Optional[AgentStatus] = _runtime.field(absent=None)
    coordinator_state: Optional[AgentState] = _runtime.field(absent=None)
    agent: Optional[Agent] = _runtime.field(absent=None)
    progress: Optional[Progress] = _runtime.field(absent=None)
    sleep: Optional[Sleep] = _runtime.field(absent=None)
    wake_at: Optional[UnixTime] = _runtime.field(absent=None)
    asleep: Optional[Asleep] = _runtime.field(absent=None)
    restart: Optional[AgentRestart] = _runtime.field(absent=None)
    completion: Optional[Completion] = _runtime.field(absent=None)
    disposable: bool
    hidden: Optional[bool] = _runtime.field(absent=None)
    started_at: UnixTime
    tmp_dir: Optional[str] = _runtime.field(absent=None)
    parent: Optional[SpaceRef]
    children: Optional[List[SpaceRef]] = _runtime.field(absent=None)
    accesses: Optional[List[WorktreeAccess]] = _runtime.field(absent=None)
    workdir: Workdir
    space_state: SpaceState
    usage: Optional[WorkspaceUsage] = _runtime.field(absent=None)
    job: Optional[QueuedJob] = _runtime.field(absent=None)
    repository_id: RepositoryId
    worktree_id: WorktreeId
    worktree_number: WorktreeNumber
    path: str
    copied_from: Optional[CopiedFrom] = _runtime.field(absent=None)
    state: WorkspaceState
    error: Optional[str]
    checkout: Checkout
    latest_review: Optional[ReviewStatus] = _runtime.field(absent=None)
    setup_skipped: bool
    preparation_waits: Optional[PreparationWait] = _runtime.field(absent=None)
    base_worktree: Optional[WrittenWorktree] = _runtime.field(absent=None)
    builds_on: Optional[int] = _runtime.field(absent=None)
    stacked_worktrees: Optional[List[WrittenWorktree]] = _runtime.field(absent=None)
    branch: BranchName


@dataclass(frozen=True)
class CiActed:
    url: str
    action: CiAction
    checks: List[str]


@dataclass(frozen=True)
class CiCancelEvent:
    pr: str
    commit: CommitId
    runs: List[str]


@dataclass(frozen=True)
class ClaimAgentRunning:
    claim: Literal["agent_running"]


@dataclass(frozen=True)
class ClaimAgentSaved:
    claim: Literal["agent_saved"]


@dataclass(frozen=True)
class ClaimAncestorCompleted:
    claim: Literal["ancestor_completed"]
    id: SpaceId
    name: SpaceName


@dataclass(frozen=True)
class ClaimCompleted:
    claim: Literal["completed"]


@dataclass(frozen=True)
class ClaimContainers:
    claim: Literal["containers"]


@dataclass(frozen=True)
class ClaimConverting:
    claim: Literal["converting"]


@dataclass(frozen=True)
class ClaimCoordinatorRunning:
    claim: Literal["coordinator_running"]


@dataclass(frozen=True)
class ClaimHeld:
    claim: Literal["held"]


@dataclass(frozen=True)
class ClaimIssue:
    claim: Literal["issue"]


@dataclass(frozen=True)
class ClaimMergeRuns:
    claim: Literal["merge_runs"]


@dataclass(frozen=True)
class ClaimPermits:
    claim: Literal["permits"]


@dataclass(frozen=True)
class ClaimPrProposal:
    claim: Literal["pr_proposal"]


@dataclass(frozen=True)
class ClaimPrWatch:
    claim: Literal["pr_watch"]


@dataclass(frozen=True)
class ClaimPushRequest:
    claim: Literal["push_request"]


@dataclass(frozen=True)
class ClaimQueuedAgent:
    claim: Literal["queued_agent"]


@dataclass(frozen=True)
class ClaimRunningCommands:
    claim: Literal["running_commands"]


@dataclass(frozen=True)
class ClaimSimulators:
    claim: Literal["simulators"]


@dataclass(frozen=True)
class ClaimTask:
    claim: Literal["task"]


@dataclass(frozen=True)
class ClaimWaitingThread:
    claim: Literal["waiting_thread"]


@dataclass(frozen=True)
class ClassifiedConnected:
    availability: Availability
    reason: Literal["connected"]
    percent: int


@dataclass(frozen=True)
class ClassifiedNew:
    availability: Availability
    reason: Literal["new"]
    battery: Optional[bool]


@dataclass(frozen=True)
class ClassifiedSet:
    availability: Availability
    reason: Literal["set"]


@dataclass(frozen=True)
class Cleanup:
    reason: CleanupReason
    at: Optional[UnixTime] = _runtime.field(absent=None)
    completion: Optional[Completion] = _runtime.field(absent=None)
    pr_watch: Optional[Registration] = _runtime.field(absent=None)
    error: Optional[str] = _runtime.field(absent=None)


@dataclass(frozen=True)
class CleanupReasonAgentRunning:
    reason: Literal["agent_running"]


@dataclass(frozen=True)
class CleanupReasonAncestorCompleted:
    reason: Literal["ancestor_completed"]
    workspace: SpaceName


@dataclass(frozen=True)
class CleanupReasonAwaitsResume:
    reason: Literal["awaits_resume"]


@dataclass(frozen=True)
class CleanupReasonCompleted:
    reason: Literal["completed"]
    integrated: Optional[bool] = _runtime.field(absent=None)


@dataclass(frozen=True)
class CleanupReasonContainers:
    reason: Literal["containers"]


@dataclass(frozen=True)
class CleanupReasonConverting:
    reason: Literal["converting"]


@dataclass(frozen=True)
class CleanupReasonDirectoryProcesses:
    reason: Literal["directory_processes"]
    processes: List[str]


@dataclass(frozen=True)
class CleanupReasonDirty:
    reason: Literal["dirty"]


@dataclass(frozen=True)
class CleanupReasonHeld:
    reason: Literal["held"]


@dataclass(frozen=True)
class CleanupReasonIdle:
    reason: Literal["idle"]
    minutes: int


@dataclass(frozen=True)
class CleanupReasonIdleDisabled:
    reason: Literal["idle_disabled"]


@dataclass(frozen=True)
class CleanupReasonInspectionFailed:
    reason: Literal["inspection_failed"]
    error: str


@dataclass(frozen=True)
class CleanupReasonIssue:
    reason: Literal["issue"]


@dataclass(frozen=True)
class CleanupReasonMergeRuns:
    reason: Literal["merge_runs"]


@dataclass(frozen=True)
class CleanupReasonMissingDirectory:
    reason: Literal["missing_directory"]


@dataclass(frozen=True)
class CleanupReasonNotReady:
    reason: Literal["not_ready"]
    state: WorkspaceState


@dataclass(frozen=True)
class CleanupReasonParentAgentRunning:
    reason: Literal["parent_agent_running"]


@dataclass(frozen=True)
class CleanupReasonPermits:
    reason: Literal["permits"]


@dataclass(frozen=True)
class CleanupReasonPrProposal:
    reason: Literal["pr_proposal"]


@dataclass(frozen=True)
class CleanupReasonPrWatch:
    reason: Literal["pr_watch"]


@dataclass(frozen=True)
class CleanupReasonPushRequest:
    reason: Literal["push_request"]


@dataclass(frozen=True)
class CleanupReasonQueuedAgent:
    reason: Literal["queued_agent"]


@dataclass(frozen=True)
class CleanupReasonRecovering:
    reason: Literal["recovering"]


@dataclass(frozen=True)
class CleanupReasonRunningCommands:
    reason: Literal["running_commands"]


@dataclass(frozen=True)
class CleanupReasonSimulators:
    reason: Literal["simulators"]


@dataclass(frozen=True)
class CleanupReasonSpacesBelow:
    reason: Literal["spaces_below"]


@dataclass(frozen=True)
class CleanupReasonTask:
    reason: Literal["task"]


@dataclass(frozen=True)
class CleanupReasonUnpushed:
    reason: Literal["unpushed"]
    commits: int


@dataclass(frozen=True)
class CleanupReasonWaitingThread:
    reason: Literal["waiting_thread"]


@dataclass(frozen=True)
class Cleared:
    cleared: int


@dataclass(frozen=True)
class Client:
    id: ClientId
    approved_by: str
    approved_at: UnixTime


@dataclass(frozen=True)
class ClientDevices:
    client: Client
    devices: List[Device]


@dataclass(frozen=True)
class CodeAt:
    path: str
    lines: Optional[Lines] = _runtime.field(absent=None)
    blob: Optional[str] = _runtime.field(absent=None)


@dataclass(frozen=True)
class CodeRef:
    id: int
    space: ThreadSpace
    commit: Optional[CommitId] = _runtime.field(absent=None)
    original: CodeAt
    snippet: Optional[str] = _runtime.field(absent=None)
    latest: CodeAt
    state: CodeState


@dataclass(frozen=True)
class CommandDefinition:
    name: str
    argv: List[str]
    layer: ConfigLayer


@dataclass(frozen=True)
class CommandError:
    error: ErrorDetail


@dataclass(frozen=True)
class CommandKeyArgv:
    argv: List[str]


@dataclass(frozen=True)
class CommandKeyNamed:
    named: str


@dataclass(frozen=True)
class CommandRanEvent:
    command: CommandKey
    peak: int
    duration_ms: int
    end: RunEnd
    oom_killed: Optional[bool] = _runtime.field(absent=None)
    estimate: Optional[Estimate] = _runtime.field(absent=None)
    stop: Optional[CommandStop] = _runtime.field(absent=None)
    predicted: Optional[Predicted] = _runtime.field(absent=None)


@dataclass(frozen=True)
class CommandStopDisplaced:
    cause: Literal["displaced"]
    by: Optional[Displacer] = _runtime.field(absent=None)


@dataclass(frozen=True)
class CommandStopLongPause:
    cause: Literal["long_pause"]


@dataclass(frozen=True)
class CommandStopProtection:
    cause: Literal["protection"]
    reading: PressureReading


@dataclass(frozen=True)
class Comment:
    id: int
    post: Optional[int] = _runtime.field(absent=None)
    author: str
    created_at: str
    body: str
    reactions: Optional[List[Reaction]] = _runtime.field(absent=None)


@dataclass(frozen=True)
class CommitPart:
    series: CommitId
    base: CommitId
    lead: int
    position: int
    count: int
    subject: str
    patch_id: str


@dataclass(frozen=True)
class Completion:
    head: CommitId
    cleanup: bool
    integrated: bool
    results: Optional[List[HandedBack]] = _runtime.field(absent=None)
    summary: Optional[str] = _runtime.field(absent=None)
    error: Optional[str]


@dataclass(frozen=True)
class ConfigCheck:
    files: List[FileCheck]
    combined: Optional[Outcome] = _runtime.field(absent=None)


@dataclass(frozen=True)
class ConfigInstalled:
    name: str
    config: str
    backup: Optional[str]
    daemon_reloaded: bool


@dataclass(frozen=True)
class Configured:
    definition: List[str]
    forwarded_arguments: Optional[bool] = _runtime.field(absent=None)


@dataclass(frozen=True)
class ConflictCheck:
    workspace_id: SpaceId
    target: str
    target_commit: CommitId
    head: CommitId
    conflicts: bool
    files: List[str]
    changed_on_both_sides: List[str]


@dataclass(frozen=True)
class ContainerCatalog:
    compose: Optional[str]
    ports: List[str]
    start: ContainerStart
    runtime: Optional[ContainerRuntime]
    unavailable: Optional[str] = _runtime.field(absent=None)


@dataclass(frozen=True)
class ContainerOverview:
    projects: List[Containers]


@dataclass(frozen=True)
class ContainerProject:
    workspace_id: SpaceId
    project: str
    runtime: ContainerRuntime
    compose: str
    state: ContainerState
    acquirer: Acquirer
    reason: Optional[str]
    error: Optional[str]


@dataclass(frozen=True)
class ContainerService:
    service: str
    state: str
    ports: List[PublishedPort]


@dataclass(frozen=True)
class Containers:
    workspace_id: SpaceId
    project: str
    runtime: ContainerRuntime
    compose: str
    state: ContainerState
    acquirer: Acquirer
    reason: Optional[str]
    error: Optional[str]
    services: List[ContainerService]
    services_error: Optional[str] = _runtime.field(absent=None)


@dataclass(frozen=True)
class ContentAlertFile:
    section: Literal["alert_file"]
    files: List[SentFile]


@dataclass(frozen=True)
class ContentBlocker:
    section: Literal["blocker"]
    blockers: List[StepBlocker]


@dataclass(frozen=True)
class ContentBranch:
    section: Literal["branch"]
    branches: List[ListedBranch]


@dataclass(frozen=True)
class ContentCheckpoint:
    section: Literal["checkpoint"]
    checkpoints: List[Checkpoint]


@dataclass(frozen=True)
class ContentCleanup:
    section: Literal["cleanup"]
    reason: CleanupReason
    at: Optional[UnixTime] = _runtime.field(absent=None)
    completion: Optional[Completion] = _runtime.field(absent=None)
    pr_watch: Optional[Registration] = _runtime.field(absent=None)
    error: Optional[str] = _runtime.field(absent=None)


@dataclass(frozen=True)
class ContentCode:
    section: Literal["code"]
    references: List[CodeRef]


@dataclass(frozen=True)
class ContentCommit:
    section: Literal["commit"]
    commits: List[PrCommit]
    limit: Optional[int] = _runtime.field(absent=None)


@dataclass(frozen=True)
class ContentConfig:
    section: Literal["config"]
    global_: str = _runtime.field(json="global")
    repository: Optional[str] = _runtime.field(absent=None)
    worktree: Optional[str] = _runtime.field(absent=None)


@dataclass(frozen=True)
class ContentConflict:
    section: Literal["conflict"]
    check: Optional[ConflictCheck] = _runtime.field(absent=None)


@dataclass(frozen=True)
class ContentDiff:
    section: Literal["diff"]
    files: List[FilePatch]
    total: int
    next: Optional[str] = _runtime.field(absent=None)


@dataclass(frozen=True)
class ContentEdit:
    section: Literal["edit"]
    edits: List[Edit2]


@dataclass(frozen=True)
class ContentFile:
    section: Literal["file"]
    files: List[AttachedFile]


@dataclass(frozen=True)
class ContentJob:
    section: Literal["job"]
    jobs: List[RunJob]


@dataclass(frozen=True)
class ContentLabel:
    section: Literal["label"]
    labels: List[Label]


@dataclass(frozen=True)
class ContentLease:
    section: Literal["lease"]
    holds: List[SpaceHold]
    ports: List[PortReservation]
    resources: List[ResourceLease]
    simulators: List[Simulator]
    containers: Optional[ContainerProject] = _runtime.field(absent=None)


@dataclass(frozen=True)
class ContentLog:
    section: Literal["log"]
    entries: List[LogEntry]


@dataclass(frozen=True)
class ContentMachineLease:
    section: Literal["machine_lease"]
    simulators: Optional[List[Simulator]] = _runtime.field(absent=None)


@dataclass(frozen=True)
class ContentMachineUsage:
    section: Literal["machine_usage"]
    online: bool
    capacity: Optional[Capacity] = _runtime.field(absent=None)


@dataclass(frozen=True)
class ContentPermission:
    section: Literal["permission"]
    permissions: Optional[Permissions] = _runtime.field(absent=None)
    error: Optional[str] = _runtime.field(absent=None)


@dataclass(frozen=True)
class ContentProgress:
    section: Literal["progress"]
    progress: Optional[Progress] = _runtime.field(absent=None)


@dataclass(frozen=True)
class ContentQueue:
    section: Literal["queue"]
    entries: List[QueueEntry]


@dataclass(frozen=True)
class ContentRunLog:
    section: Literal["run_log"]
    logs: List[CheckLog]


@dataclass(frozen=True)
class ContentRunUsage:
    section: Literal["run_usage"]
    jobs: List[RunJob]


@dataclass(frozen=True)
class ContentSession:
    section: Literal["session"]
    agent: Optional[Agent] = _runtime.field(absent=None)
    mode: Optional[str] = _runtime.field(absent=None)
    turn: Optional[AgentState] = _runtime.field(absent=None)
    prompt_cache_expires_at: Optional[UnixTime] = _runtime.field(absent=None)
    sleep: Optional[Sleep] = _runtime.field(absent=None)
    wake_at: Optional[UnixTime] = _runtime.field(absent=None)
    asleep: Optional[Asleep] = _runtime.field(absent=None)
    restart: Optional[AgentRestart] = _runtime.field(absent=None)
    queued: Optional[QueueEntry] = _runtime.field(absent=None)
    turn_retry: Optional[TurnRetry] = _runtime.field(absent=None)
    proxy_retry: Optional[ProxyRetry] = _runtime.field(absent=None)
    sessions: SpaceSessions


@dataclass(frozen=True)
class ContentThreadDiff:
    section: Literal["thread_diff"]
    diffs: List[EditDiff]


@dataclass(frozen=True)
class ContentUsage:
    section: Literal["usage"]
    executions: List[Execution]
    leftovers: List[Leftover]
    leftover_count: int
    tokens: Optional[Turn] = _runtime.field(absent=None)
    jobs: Optional[List[RunningJob]] = _runtime.field(absent=None)
    waiting_jobs: Optional[List[QueueEntry]] = _runtime.field(absent=None)


@dataclass(frozen=True)
class ContinuedFromPackage:
    copy: Literal["package"]


@dataclass(frozen=True)
class ContinuedFromPushedBranch:
    copy: Literal["pushed_branch"]
    branch: BranchName
    commit: CommitId
    kept: Optional[CheckpointNumber] = _runtime.field(absent=None)


@dataclass(frozen=True)
class ContinuedFromUnchecked:
    copy: Literal["unchecked"]
    error: str


@dataclass(frozen=True)
class ConvertedAt:
    worktree: bool
    id: SpaceId
    number: SpaceNumber
    name: SpaceName
    mode: Optional[str] = _runtime.field(absent=None)
    narrowing: Optional[PermissionsConfig] = _runtime.field(absent=None)
    links: SpaceLinks
    review: Optional[List[ReviewMark]] = _runtime.field(absent=None)
    holds: Optional[List[SpaceHold]] = _runtime.field(absent=None)
    agent_state: Optional[AgentStatus] = _runtime.field(absent=None)
    coordinator_state: Optional[AgentState] = _runtime.field(absent=None)
    agent: Optional[Agent] = _runtime.field(absent=None)
    progress: Optional[Progress] = _runtime.field(absent=None)
    sleep: Optional[Sleep] = _runtime.field(absent=None)
    wake_at: Optional[UnixTime] = _runtime.field(absent=None)
    asleep: Optional[Asleep] = _runtime.field(absent=None)
    restart: Optional[AgentRestart] = _runtime.field(absent=None)
    completion: Optional[Completion] = _runtime.field(absent=None)
    disposable: bool
    hidden: Optional[bool] = _runtime.field(absent=None)
    started_at: UnixTime
    tmp_dir: Optional[str] = _runtime.field(absent=None)
    parent: Optional[SpaceRef]
    children: Optional[List[SpaceRef]] = _runtime.field(absent=None)
    accesses: Optional[List[WorktreeAccess]] = _runtime.field(absent=None)
    workdir: Workdir
    space_state: SpaceState
    usage: Optional[WorkspaceUsage] = _runtime.field(absent=None)
    job: Optional[QueuedJob] = _runtime.field(absent=None)
    repository_id: RepositoryId
    worktree_id: WorktreeId
    worktree_number: WorktreeNumber
    path: str
    copied_from: Optional[CopiedFrom] = _runtime.field(absent=None)
    state: WorkspaceState
    error: Optional[str]
    checkout: Checkout
    latest_review: Optional[ReviewStatus] = _runtime.field(absent=None)
    setup_skipped: bool
    preparation_waits: Optional[PreparationWait] = _runtime.field(absent=None)
    base_worktree: Optional[WrittenWorktree] = _runtime.field(absent=None)
    builds_on: Optional[int] = _runtime.field(absent=None)
    stacked_worktrees: Optional[List[WrittenWorktree]] = _runtime.field(absent=None)
    at: StartingCommit


@dataclass(frozen=True)
class ConvertedBranch:
    worktree: bool
    id: SpaceId
    number: SpaceNumber
    name: SpaceName
    mode: Optional[str] = _runtime.field(absent=None)
    narrowing: Optional[PermissionsConfig] = _runtime.field(absent=None)
    links: SpaceLinks
    review: Optional[List[ReviewMark]] = _runtime.field(absent=None)
    holds: Optional[List[SpaceHold]] = _runtime.field(absent=None)
    agent_state: Optional[AgentStatus] = _runtime.field(absent=None)
    coordinator_state: Optional[AgentState] = _runtime.field(absent=None)
    agent: Optional[Agent] = _runtime.field(absent=None)
    progress: Optional[Progress] = _runtime.field(absent=None)
    sleep: Optional[Sleep] = _runtime.field(absent=None)
    wake_at: Optional[UnixTime] = _runtime.field(absent=None)
    asleep: Optional[Asleep] = _runtime.field(absent=None)
    restart: Optional[AgentRestart] = _runtime.field(absent=None)
    completion: Optional[Completion] = _runtime.field(absent=None)
    disposable: bool
    hidden: Optional[bool] = _runtime.field(absent=None)
    started_at: UnixTime
    tmp_dir: Optional[str] = _runtime.field(absent=None)
    parent: Optional[SpaceRef]
    children: Optional[List[SpaceRef]] = _runtime.field(absent=None)
    accesses: Optional[List[WorktreeAccess]] = _runtime.field(absent=None)
    workdir: Workdir
    space_state: SpaceState
    usage: Optional[WorkspaceUsage] = _runtime.field(absent=None)
    job: Optional[QueuedJob] = _runtime.field(absent=None)
    repository_id: RepositoryId
    worktree_id: WorktreeId
    worktree_number: WorktreeNumber
    path: str
    copied_from: Optional[CopiedFrom] = _runtime.field(absent=None)
    state: WorkspaceState
    error: Optional[str]
    checkout: Checkout
    latest_review: Optional[ReviewStatus] = _runtime.field(absent=None)
    setup_skipped: bool
    preparation_waits: Optional[PreparationWait] = _runtime.field(absent=None)
    base_worktree: Optional[WrittenWorktree] = _runtime.field(absent=None)
    builds_on: Optional[int] = _runtime.field(absent=None)
    stacked_worktrees: Optional[List[WrittenWorktree]] = _runtime.field(absent=None)
    branch: BranchName


@dataclass(frozen=True)
class Copied:
    earlier_files: Optional[bool] = _runtime.field(absent=None)
    held_elsewhere: Optional[bool] = _runtime.field(absent=None)


@dataclass(frozen=True)
class CopiedFrom:
    workspace: Optional[WorkspaceRef]
    checkpoint: Optional[CheckpointNumber] = _runtime.field(absent=None)
    starting_checkpoint: CheckpointNumber
    head: CommitId
    commit: CommitId
    index: str


@dataclass(frozen=True)
class DaemonStatus:
    pid: int
    version: str
    uptime_secs: int
    managed: bool
    unread_notifications: int
    access_stalls: List[AccessStall]
    disk: Optional[DiskStatus] = _runtime.field(absent=None)
    cleanup_error: Optional[str] = _runtime.field(absent=None)
    hub: Optional[HubRole] = _runtime.field(absent=None)
    paused: Optional[UnixTime] = _runtime.field(absent=None)
    keep_awake: KeepAwakeState
    work_memory: WorkMemoryLimit


@dataclass(frozen=True)
class DecisionCaller:
    machine: MemberId
    name: str
    policy: Policy
    unanswered: Optional[Unanswered] = _runtime.field(absent=None)
    skipped: Optional[List[Skipped]] = _runtime.field(absent=None)
    agent: Optional[str] = _runtime.field(absent=None)
    reason: Literal["caller"]
    lifetime: Lifetime2


@dataclass(frozen=True)
class DecisionCallerHasRoom:
    machine: MemberId
    name: str
    policy: Policy
    unanswered: Optional[Unanswered] = _runtime.field(absent=None)
    skipped: Optional[List[Skipped]] = _runtime.field(absent=None)
    agent: Optional[str] = _runtime.field(absent=None)
    reason: Literal["caller_has_room"]


@dataclass(frozen=True)
class DecisionFaster:
    machine: MemberId
    name: str
    policy: Policy
    unanswered: Optional[Unanswered] = _runtime.field(absent=None)
    skipped: Optional[List[Skipped]] = _runtime.field(absent=None)
    agent: Optional[str] = _runtime.field(absent=None)
    reason: Literal["faster"]
    speed: int


@dataclass(frozen=True)
class DecisionHeavySlot:
    machine: MemberId
    name: str
    policy: Policy
    unanswered: Optional[Unanswered] = _runtime.field(absent=None)
    skipped: Optional[List[Skipped]] = _runtime.field(absent=None)
    agent: Optional[str] = _runtime.field(absent=None)
    reason: Literal["heavy_slot"]
    memory_free: Optional[int] = _runtime.field(absent=None)


@dataclass(frozen=True)
class DecisionHeavyWaiting:
    machine: MemberId
    name: str
    policy: Policy
    unanswered: Optional[Unanswered] = _runtime.field(absent=None)
    skipped: Optional[List[Skipped]] = _runtime.field(absent=None)
    agent: Optional[str] = _runtime.field(absent=None)
    reason: Literal["heavy_waiting"]
    waiting: int


@dataclass(frozen=True)
class DecisionIntermittent:
    machine: MemberId
    name: str
    policy: Policy
    unanswered: Optional[Unanswered] = _runtime.field(absent=None)
    skipped: Optional[List[Skipped]] = _runtime.field(absent=None)
    agent: Optional[str] = _runtime.field(absent=None)
    reason: Literal["intermittent"]


@dataclass(frozen=True)
class DecisionLocal:
    machine: MemberId
    name: str
    policy: Policy
    unanswered: Optional[Unanswered] = _runtime.field(absent=None)
    skipped: Optional[List[Skipped]] = _runtime.field(absent=None)
    agent: Optional[str] = _runtime.field(absent=None)
    reason: Literal["local"]


@dataclass(frozen=True)
class DecisionNoHeavyAgents:
    machine: MemberId
    name: str
    policy: Policy
    unanswered: Optional[Unanswered] = _runtime.field(absent=None)
    skipped: Optional[List[Skipped]] = _runtime.field(absent=None)
    agent: Optional[str] = _runtime.field(absent=None)
    reason: Literal["no_heavy_agents"]


@dataclass(frozen=True)
class DecisionNoHeavyWaiting:
    machine: MemberId
    name: str
    policy: Policy
    unanswered: Optional[Unanswered] = _runtime.field(absent=None)
    skipped: Optional[List[Skipped]] = _runtime.field(absent=None)
    agent: Optional[str] = _runtime.field(absent=None)
    reason: Literal["no_heavy_waiting"]
    memory_free: Optional[int] = _runtime.field(absent=None)


@dataclass(frozen=True)
class DecisionSlower:
    machine: MemberId
    name: str
    policy: Policy
    unanswered: Optional[Unanswered] = _runtime.field(absent=None)
    skipped: Optional[List[Skipped]] = _runtime.field(absent=None)
    agent: Optional[str] = _runtime.field(absent=None)
    reason: Literal["slower"]
    speed: int


@dataclass(frozen=True)
class DeferredMove:
    space: SpaceId


@dataclass(frozen=True)
class Definition:
    capacity: int
    reason: Optional[str]
    resources: Dict[str, ResourceConfig]


@dataclass(frozen=True)
class Definition2:
    path: str
    content: str


@dataclass(frozen=True)
class DeletedBranch:
    name: BranchName
    head: CommitId


@dataclass(frozen=True)
class DeletionPlan:
    label: Identified
    uses: LabelUses


@dataclass(frozen=True)
class Demand:
    busy_seconds: int
    heavy_waiting: int


@dataclass(frozen=True)
class Demo:
    cmd: List[str]
    preset: Optional[Preset] = _runtime.field(absent=None)
    open: Optional[List[str]] = _runtime.field(absent=None)
    ports: Optional[List[str]] = _runtime.field(absent=None)
    scheme: Optional[Scheme] = _runtime.field(absent=None)
    viewer: Optional[ViewerSetting] = _runtime.field(absent=None)


@dataclass(frozen=True)
class DemoEvent:
    name: str
    preset: Optional[Preset]
    udid: Optional[str]


@dataclass(frozen=True)
class DependentItem:
    url: ItemRef
    title: str
    open: bool


@dataclass(frozen=True)
class DetachedRun:
    execution_id: ExecutionId
    pid: int
    log: str
    happy_session_id: Optional[str] = _runtime.field(absent=None)
    happy_daemon_recorded: Optional[bool] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Device:
    id: DeviceId
    client: ClientId
    account: str
    grant: DeviceGrant
    name: DeviceName
    signed_in_at: UnixTime
    last_used: UnixTime


@dataclass(frozen=True)
class DeviceType:
    identifier: str
    name: str


@dataclass(frozen=True)
class DiffPage:
    files: List[FilePatch]
    total: int
    next: Optional[str] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Directory:
    path: str


@dataclass(frozen=True)
class DiscardedAgents:
    discarded: List[ExecutionId]
    launches: Optional[List[QueueEntry]] = _runtime.field(absent=None)
    skipped: Optional[List[Skipped2]] = _runtime.field(absent=None)
    failed: List[Failure]


@dataclass(frozen=True)
class Disk:
    path: str
    device: Optional[int]
    free_bytes: Optional[int]
    pressure: Pressure


@dataclass(frozen=True)
class DiskStatus:
    machine: str
    path: str
    problem: DiskProblem
    free_bytes: Optional[int]
    reopen_bytes: int
    cleanup_exhausted: bool


@dataclass(frozen=True)
class Displacer:
    work: DisplacingWork
    space: Optional[SpaceRef] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Done:
    head: CommitId
    cleanup: bool
    integrated: bool


@dataclass(frozen=True)
class Edit:
    title: Optional[str]
    body: Optional[str]
    base: Optional[BranchName]
    add_labels: List[str]
    remove_labels: List[str]
    add_reviewers: List[str]
    remove_reviewers: List[str]
    add_assignees: List[str]
    remove_assignees: List[str]
    milestone: Optional[MilestoneChange]
    draft: Optional[bool]
    attachments: List[Attachment]


@dataclass(frozen=True)
class Edit2:
    number: int
    space: ThreadSpace
    author: EditAuthor
    kind: EditKind
    made_at: UnixTime
    turn: Optional[int] = _runtime.field(absent=None)
    execution: Optional[ExecutionId] = _runtime.field(absent=None)
    thread: Optional[ItemNumber] = _runtime.field(absent=None)
    commit: Optional[CommitId] = _runtime.field(absent=None)
    original: CodeAt
    latest: CodeAt
    state: CodeState
    added: int
    removed: int
    size: Optional[int] = _runtime.field(absent=None)


@dataclass(frozen=True)
class EditDiff:
    number: int
    space: ThreadSpace
    author: EditAuthor
    kind: EditKind
    made_at: UnixTime
    turn: Optional[int] = _runtime.field(absent=None)
    execution: Optional[ExecutionId] = _runtime.field(absent=None)
    thread: Optional[ItemNumber] = _runtime.field(absent=None)
    commit: Optional[CommitId] = _runtime.field(absent=None)
    original: CodeAt
    latest: CodeAt
    state: CodeState
    added: int
    removed: int
    size: Optional[int] = _runtime.field(absent=None)
    before: int
    removed_lines: Optional[List[str]] = _runtime.field(absent=None)
    added_lines: Optional[List[str]] = _runtime.field(absent=None)
    cut: Optional[bool] = _runtime.field(absent=None)


@dataclass(frozen=True)
class EditEntry:
    at: UnixTime
    space: ThreadSpace
    turn: Optional[int] = _runtime.field(absent=None)
    execution: Optional[ExecutionId] = _runtime.field(absent=None)
    numbers: List[Tuple[int, int]]
    files: Optional[List[EntryFile]] = _runtime.field(absent=None)
    more: Optional[MoreFiles] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Edited:
    config: str
    backup: Optional[str]
    daemon_reloaded: bool


@dataclass(frozen=True)
class EndCauseBlocked:
    kind: Literal["blocked"]


@dataclass(frozen=True)
class EndCauseConversion:
    kind: Literal["conversion"]


@dataclass(frozen=True)
class EndCauseDaemonStop:
    kind: Literal["daemon_stop"]


@dataclass(frozen=True)
class EndCauseDemoReplaced:
    kind: Literal["demo_replaced"]
    name: str


@dataclass(frozen=True)
class EndCauseDemoStop:
    kind: Literal["demo_stop"]


@dataclass(frozen=True)
class EndCauseDiskSpace:
    kind: Literal["disk_space"]
    path: str
    free_bytes: int
    stop_gib: int
    resume_gib: int


@dataclass(frozen=True)
class EndCauseHandoff:
    kind: Literal["handoff"]


@dataclass(frozen=True)
class EndCauseIdleSleep:
    kind: Literal["idle_sleep"]


@dataclass(frozen=True)
class EndCauseJobRerun:
    kind: Literal["job_rerun"]
    cause: EndCause


@dataclass(frozen=True)
class EndCauseJobRunFinished:
    kind: Literal["job_run_finished"]


@dataclass(frozen=True)
class EndCauseJobUntaken:
    kind: Literal["job_untaken"]


@dataclass(frozen=True)
class EndCauseMachineDown:
    kind: Literal["machine_down"]


@dataclass(frozen=True)
class EndCauseMachinePause:
    kind: Literal["machine_pause"]


@dataclass(frozen=True)
class EndCauseMachineSleep:
    kind: Literal["machine_sleep"]


@dataclass(frozen=True)
class EndCauseMakingRoom:
    kind: Literal["making_room"]


@dataclass(frozen=True)
class EndCauseMoving:
    kind: Literal["moving"]


@dataclass(frozen=True)
class EndCauseOomKill:
    kind: Literal["oom_kill"]


@dataclass(frozen=True)
class EndCausePlaceClosed:
    kind: Literal["place_closed"]


@dataclass(frozen=True)
class EndCausePressure:
    kind: Literal["pressure"]
    load: Load
    reading: Optional[PressureReading] = _runtime.field(absent=None)


@dataclass(frozen=True)
class EndCauseRateLimited:
    kind: Literal["rate_limited"]


@dataclass(frozen=True)
class EndCauseRecoveryDisabled:
    kind: Literal["recovery_disabled"]


@dataclass(frozen=True)
class EndCauseRefused:
    kind: Literal["refused"]
    error: str


@dataclass(frozen=True)
class EndCauseRemoval:
    kind: Literal["removal"]


@dataclass(frozen=True)
class EndCauseRepair:
    kind: Literal["repair"]


@dataclass(frozen=True)
class EndCauseRestart:
    kind: Literal["restart"]


@dataclass(frozen=True)
class EndCauseRestartsElsewhere:
    kind: Literal["restarts_elsewhere"]


@dataclass(frozen=True)
class EndCauseRestoreCancelled:
    kind: Literal["restore_cancelled"]


@dataclass(frozen=True)
class EndCauseRestoreFailed:
    kind: Literal["restore_failed"]
    error: str


@dataclass(frozen=True)
class EndCauseShutdown:
    kind: Literal["shutdown"]


@dataclass(frozen=True)
class EndCauseSignal:
    kind: Literal["signal"]
    signal: EndingSignal
    reached: SignalTarget


@dataclass(frozen=True)
class EndCauseTakenOver:
    kind: Literal["taken_over"]


@dataclass(frozen=True)
class EndCauseTurnRetry:
    kind: Literal["turn_retry"]


@dataclass(frozen=True)
class EndCauseUnknown:
    kind: Literal["unknown"]


@dataclass(frozen=True)
class EndCauseUnrecorded:
    kind: Literal["unrecorded"]
    cause: EndCause


@dataclass(frozen=True)
class EndCauseUnreported:
    kind: Literal["unreported"]


@dataclass(frozen=True)
class EndCauseUserStop:
    kind: Literal["user_stop"]


@dataclass(frozen=True)
class EndCauseWalkedAway:
    kind: Literal["walked_away"]


@dataclass(frozen=True)
class EndCauseWorkDone:
    kind: Literal["work_done"]


@dataclass(frozen=True)
class Entry:
    key: str
    value: Any
    layer: ConfigLayer
    file: Optional[str] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Entry2:
    sequence: int
    at: UnixTime
    class_: EntryClass = _runtime.field(json="class")
    kind: Optional[str] = _runtime.field(absent=None)
    key: Optional[str] = _runtime.field(absent=None)
    space: Optional[SpaceId] = _runtime.field(absent=None)
    thread: Optional[int] = _runtime.field(absent=None)
    dictionary: Optional[int] = _runtime.field(absent=None)
    compressed: bool
    block: Optional[int] = _runtime.field(absent=None)
    body: Any = _runtime.field(absent=None)


@dataclass(frozen=True)
class Entry3:
    capability: Capability
    supported: bool
    hint: Optional[str] = _runtime.field(absent=None)


@dataclass(frozen=True)
class EntryFile:
    path: str
    kind: EditKind
    added: int
    removed: int


@dataclass(frozen=True)
class EntryWaitBlocked:
    state: Literal["blocked"]


@dataclass(frozen=True)
class EntryWaitHeld:
    state: Literal["held"]
    held_by: HeldBy
    machine: Optional[HoldCause] = _runtime.field(absent=None)


@dataclass(frozen=True)
class EntryWaitNext:
    state: Literal["next"]


@dataclass(frozen=True)
class EntryWaitWaitsForUpdate:
    state: Literal["waits_for_update"]


@dataclass(frozen=True)
class ErrorDetail:
    code: str
    message: str


@dataclass(frozen=True)
class Estimate:
    memory: int
    source: EstimateSource
    margin: Optional[Margin] = _runtime.field(absent=None)
    duration: Optional[ExpectedDuration] = _runtime.field(absent=None)


@dataclass(frozen=True)
class EventWorktree:
    path: str
    branch: Optional[BranchName]


@dataclass(frozen=True)
class EvictedDevice:
    id: str
    udid: Optional[str]
    installed_apps: Optional[int]


@dataclass(frozen=True)
class Exclusive:
    repositories: List[str]
    busy_seconds: int
    heavy_waiting: int


@dataclass(frozen=True)
class Executable:
    updated: bool
    previous: Optional[str] = _runtime.field(absent=None)
    version: str
    latest: Optional[str] = _runtime.field(absent=None)
    path: str
    hub_release: Optional[str] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Execution:
    id: ExecutionId
    space_id: SpaceId
    state: ExecutionState
    wrapper: Optional[Identity]
    child: Optional[Identity]
    group_id: Optional[int]
    origin: Optional[Origin] = _runtime.field(absent=None)
    agent: Optional[Agent] = _runtime.field(absent=None)
    model: Optional[str] = _runtime.field(absent=None)
    effort: Optional[str] = _runtime.field(absent=None)
    mode: Optional[str] = _runtime.field(absent=None)
    narrowing: Optional[PermissionsConfig] = _runtime.field(absent=None)
    stopped: Optional[Protection] = _runtime.field(absent=None)


@dataclass(frozen=True)
class ExpectedDuration:
    seconds: int
    margin: int
    source: EstimateSource
    errors: EstimateSource


@dataclass(frozen=True)
class FailedTests:
    names: List[str]
    unlisted: Optional[int] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Failure:
    workspace: str
    error: str


@dataclass(frozen=True)
class Fetched:
    setting: str
    machine: str
    last_at: UnixTime


@dataclass(frozen=True)
class FetchedFrom:
    setting: str
    requester: str
    last_at: UnixTime


@dataclass(frozen=True)
class FileCheckInvalid:
    layer: FileLayer
    path: str
    outcome: Literal["invalid"]
    error: str


@dataclass(frozen=True)
class FileCheckUnchecked:
    layer: FileLayer
    path: str
    outcome: Literal["unchecked"]


@dataclass(frozen=True)
class FileCheckValid:
    layer: FileLayer
    path: str
    outcome: Literal["valid"]


@dataclass(frozen=True)
class FileEvent:
    id: int
    created_at: UnixTime
    kind: FileEventKind
    space_id: SpaceId
    repository_id: Optional[RepositoryId]
    file: AttachedFile


@dataclass(frozen=True)
class FilePatch:
    path: str
    patch: str


@dataclass(frozen=True)
class Finding:
    body: str
    attachments: Optional[List[Attachment]] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Finding2:
    severity: Optional[Severity] = _runtime.field(absent=None)
    review: Optional[int] = _runtime.field(absent=None)
    reviewer: Optional[bool] = _runtime.field(absent=None)


@dataclass(frozen=True)
class FiredDropped:
    result: Literal["dropped"]
    condition: str
    item: Optional[ItemRef] = _runtime.field(absent=None)


@dataclass(frozen=True)
class FiredRan:
    result: Literal["ran"]
    run: TriggerRun


@dataclass(frozen=True)
class Forwarding:
    name: str
    machine: str
    location: str
    port: int


@dataclass(frozen=True)
class FoundSpace:
    id: SpaceId
    number: SpaceNumber
    name: SpaceName
    machine: str
    state: ListStatus
    relation: Optional[ItemRole] = _runtime.field(absent=None)


@dataclass(frozen=True)
class GateEvent:
    space_number: SpaceNumber
    item: int
    number: str
    subject: str
    verdict: GateVerdict
    reason: str
    rule: Optional[str] = _runtime.field(absent=None)
    agent: Optional[str] = _runtime.field(absent=None)
    session: Optional[str] = _runtime.field(absent=None)


@dataclass(frozen=True)
class GateStepAllowed:
    state: Literal["allowed"]


@dataclass(frozen=True)
class GateStepDeciding:
    state: Literal["deciding"]


@dataclass(frozen=True)
class GateStepEscalated:
    state: Literal["escalated"]
    reason: str
    rule: str


@dataclass(frozen=True)
class GateStepUnapplied:
    state: Literal["unapplied"]
    error: str


@dataclass(frozen=True)
class GateStepUnjudged:
    state: Literal["unjudged"]
    reason: str


@dataclass(frozen=True)
class Granted:
    space: SpaceId
    number: SpaceNumber
    name: SpaceName
    machine: str


@dataclass(frozen=True)
class Grouped:
    id: Optional[RepositoryId] = _runtime.field(absent=None)
    number: Optional[RepositoryNumber] = _runtime.field(absent=None)
    path: Optional[str] = _runtime.field(absent=None)
    source: Optional[str] = _runtime.field(absent=None)
    last_used: Optional[int] = _runtime.field(absent=None)
    name: Optional[str] = _runtime.field(absent=None)
    workspaces_dir: Optional[str] = _runtime.field(absent=None)
    contribution: Optional[bool] = _runtime.field(absent=None)
    shared_url: Optional[str] = _runtime.field(absent=None)
    elsewhere: Optional[List[RepositoryElsewhere]] = _runtime.field(absent=None)


@dataclass(frozen=True)
class HandedBack:
    id: int
    name: str


@dataclass(frozen=True)
class HandedOverSession:
    agent: Agent
    session: Optional[AgentSessionId] = _runtime.field(absent=None)
    integration: IntegrationKind


@dataclass(frozen=True)
class HandoffBrief:
    told: str
    note: Optional[str] = _runtime.field(absent=None)


@dataclass(frozen=True)
class HandoffEvent:
    from_: HandedOverSession = _runtime.field(json="from")
    to: HandedOverSession


@dataclass(frozen=True)
class HeldByBehindBooking:
    reason: Literal["behind_booking"]
    booked: Optional[UnixTime] = _runtime.field(absent=None)
    ends: Optional[UnixTime] = _runtime.field(absent=None)


@dataclass(frozen=True)
class HeldByBehindBuild:
    reason: Literal["behind_build"]


@dataclass(frozen=True)
class HeldByBehindUnestimated:
    reason: Literal["behind_unestimated"]


@dataclass(frozen=True)
class HeldByBooked:
    reason: Literal["booked"]
    needed: int
    left: int
    at: Optional[UnixTime] = _runtime.field(absent=None)
    whole_machine: Optional[bool] = _runtime.field(absent=None)


@dataclass(frozen=True)
class HeldByCpu:
    reason: Literal["cpu"]
    busy: int
    level: int


@dataclass(frozen=True)
class HeldByDisk:
    reason: Literal["disk"]


@dataclass(frozen=True)
class HeldByDiskRecovery:
    reason: Literal["disk_recovery"]


@dataclass(frozen=True)
class HeldByHub:
    reason: Literal["hub"]


@dataclass(frozen=True)
class HeldByItemsClaimed:
    reason: Literal["items_claimed"]


@dataclass(frozen=True)
class HeldByMaxHeavyAgents:
    reason: Literal["max_heavy_agents"]


@dataclass(frozen=True)
class HeldByMaxJobs:
    reason: Literal["max_jobs"]


@dataclass(frozen=True)
class HeldByMemory:
    reason: Literal["memory"]
    needed: int
    left: int
    whole_machine: Optional[bool] = _runtime.field(absent=None)


@dataclass(frozen=True)
class HeldByMoving:
    reason: Literal["moving"]


@dataclass(frozen=True)
class HeldByNoWaitingWrapper:
    reason: Literal["no_waiting_wrapper"]


@dataclass(frozen=True)
class HeldByOomBackoff:
    reason: Literal["oom_backoff"]
    kills: int
    until: UnixTime


@dataclass(frozen=True)
class HeldByPermits:
    reason: Literal["permits"]


@dataclass(frozen=True)
class HeldByPressure:
    reason: Literal["pressure"]


@dataclass(frozen=True)
class HeldByReading:
    reason: Literal["reading"]
    reading: MissingReading


@dataclass(frozen=True)
class HeldByRecovery:
    reason: Literal["recovery"]


@dataclass(frozen=True)
class HeldByRepositoryLimit:
    reason: Literal["repository_limit"]


@dataclass(frozen=True)
class HeldBySeedBuild:
    reason: Literal["seed_build"]


@dataclass(frozen=True)
class HeldByUnestimated:
    reason: Literal["unestimated"]


@dataclass(frozen=True)
class HeldByUpstreamLimit:
    reason: Literal["upstream_limit"]
    limit: ServiceLimit
    until: UnixTime
    model: Optional[str] = _runtime.field(absent=None)
    upstream: Optional[str] = _runtime.field(absent=None)
    reported_by: Optional[str] = _runtime.field(absent=None)
    next_probe: Optional[UnixTime] = _runtime.field(absent=None)


@dataclass(frozen=True)
class HeldContainers:
    kind: Literal["containers"]


@dataclass(frozen=True)
class HeldPort:
    kind: Literal["port"]
    name: str


@dataclass(frozen=True)
class HeldRepo:
    kind: Literal["repo"]
    pool: str
    name: str


@dataclass(frozen=True)
class HeldResource:
    kind: Literal["resource"]
    pool: str
    name: str


@dataclass(frozen=True)
class HeldSecret:
    kind: Literal["secret"]
    name: str


@dataclass(frozen=True)
class HeldSim:
    kind: Literal["sim"]
    name: str


@dataclass(frozen=True)
class HoldCauseDisk:
    cause: Literal["disk"]
    path: str
    free: int
    opens: int


@dataclass(frozen=True)
class HoldCauseMemory:
    cause: Literal["memory"]
    used_percent: int
    stall_percent: Optional[int] = _runtime.field(absent=None)
    full_stall_percent: Optional[int] = _runtime.field(absent=None)
    opens: OpenLevels
    stop: MemoryLevel


@dataclass(frozen=True)
class HoldCauseNativeMemory:
    cause: Literal["native_memory"]
    pressure: NativePressure


@dataclass(frozen=True)
class HoldCauseReading:
    cause: Literal["reading"]
    reading: MissingReading


@dataclass(frozen=True)
class HoldSpecification:
    hold: str


@dataclass(frozen=True)
class HolderSpace:
    kind: Literal["space"]
    id: SpaceId
    name: Optional[SpaceName] = _runtime.field(absent=None)
    number: Optional[SpaceNumber] = _runtime.field(absent=None)


@dataclass(frozen=True)
class HolderUser:
    kind: Literal["user"]


@dataclass(frozen=True)
class HubRoleHub:
    role: Literal["hub"]
    listener: Listener
    availability: Classified


@dataclass(frozen=True)
class HubRoleMember:
    role: Literal["member"]
    membership: Membership
    route: Route
    connected: bool
    problem: Optional[str] = _runtime.field(absent=None)
    availability: Optional[Classified] = _runtime.field(absent=None)


@dataclass(frozen=True)
class HubUpdate:
    running: str
    rollout: Optional[Rollout] = _runtime.field(absent=None)
    restarts: bool


@dataclass(frozen=True)
class Identified:
    id: int
    label: Label


@dataclass(frozen=True)
class Identity:
    pid: int
    birth: str
    unique: Optional[UniqueId] = _runtime.field(absent=None)


@dataclass(frozen=True)
class ImportFailure:
    file: str
    error: str


@dataclass(frozen=True)
class Imports:
    imported: List[Reopened]
    failed: List[ImportFailure]


@dataclass(frozen=True)
class Influence:
    kind: InfluenceKind
    by: ThreadSpace
    at: UnixTime
    vouched: Optional[bool] = _runtime.field(absent=None)


@dataclass(frozen=True)
class InheritedRank:
    from_: str = _runtime.field(json="from")
    dependency: Dependency


@dataclass(frozen=True)
class Installed:
    running: bool
    service_file: str
    config: str
    config_created: bool
    shell_init: str
    installed_terminal_hosts: List[HostName]
    restart_needed: bool
    path: str
    path_agents: Optional[List[str]]
    linger: Optional[bool]


@dataclass(frozen=True)
class InstructionsStatus:
    tools: List[str]
    unused: List[str]


@dataclass(frozen=True)
class Interrupted:
    interrupted: List[Agent2]
    failed: List[Failure]


@dataclass(frozen=True)
class IssueAssignee:
    url: ItemRef
    account: Actor
    added: bool


@dataclass(frozen=True)
class IssueBlockerDependency:
    blocker: ItemRef
    outcome: Literal["dependency"]


@dataclass(frozen=True)
class IssueBlockerExisting:
    blocker: ItemRef
    outcome: Literal["existing"]


@dataclass(frozen=True)
class IssueBlockerLine:
    blocker: ItemRef
    outcome: Literal["line"]
    reason: Unrecordable


@dataclass(frozen=True)
class IssueBlockerRemoved:
    blocker: ItemRef
    outcome: Literal["removed"]
    dependency: bool
    line: bool


@dataclass(frozen=True)
class IssueBlockers:
    issue: ItemRef
    blockers: List[IssueBlocker]


@dataclass(frozen=True)
class IssueDependencies:
    blocked_by: List[DependentItem]
    blocks: List[DependentItem]


@dataclass(frozen=True)
class IssueEdited:
    kind: Optional[ItemKind] = _runtime.field(absent=None)
    number: Optional[int] = _runtime.field(absent=None)
    url: Optional[ItemRef] = _runtime.field(absent=None)
    title: Optional[str] = _runtime.field(absent=None)
    state: Optional[ItemState] = _runtime.field(absent=None)
    labels: Optional[List[str]] = _runtime.field(absent=None)
    assignees: List[str] = _runtime.field(absent=[])
    milestone: Optional[str] = _runtime.field(absent=None)
    pr: Optional[PrSummary] = _runtime.field(absent=None)
    blockers: Optional[IssueBlockers] = _runtime.field(absent=None)
    sub_issues: Optional[SubIssueList] = _runtime.field(absent=None)


@dataclass(frozen=True)
class IssueLine:
    title: str
    state: ItemState
    spaces: int


@dataclass(frozen=True)
class IssueSpecification:
    issue: NewIssue
    repository: Optional[str] = _runtime.field(absent=None)
    link: bool
    blockers: Optional[List[ItemInput]] = _runtime.field(absent=None)
    workspace: Optional[ProposedAt] = _runtime.field(absent=None)
    agent: Optional[Agent] = _runtime.field(absent=None)
    duplicates: Optional[List[Finding]] = _runtime.field(absent=None)
    follow_up: Optional[Edit] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Item2:
    kind: ItemKind
    number: int
    url: ItemRef
    title: str
    state: ItemState
    labels: List[str]
    assignees: List[str]
    milestone: Optional[str]
    pr: Optional[PrSummary] = _runtime.field(absent=None)


@dataclass(frozen=True)
class ItemActivityEvent:
    kind: LinkKind
    url: str
    update: ItemActivityUpdate


@dataclass(frozen=True)
class ItemActivityUpdate:
    kind: UpdateKind
    message: str


@dataclass(frozen=True)
class ItemApproval:
    kind: Literal["approval"]
    request: ApprovalRequest


@dataclass(frozen=True)
class ItemAsleep:
    kind: Literal["asleep"]
    workspace: Space


@dataclass(frozen=True)
class ItemBlocked:
    kind: Literal["blocked"]
    workspace: Space


@dataclass(frozen=True)
class ItemChatAsleep:
    kind: Literal["chat_asleep"]
    chat: Space2


@dataclass(frozen=True)
class ItemChatBlocked:
    kind: Literal["chat_blocked"]
    chat: Space2


@dataclass(frozen=True)
class ItemChatDone:
    kind: Literal["chat_done"]
    chat: Space2


@dataclass(frozen=True)
class ItemChatNeedsInput:
    kind: Literal["chat_needs_input"]
    chat: Space2


@dataclass(frozen=True)
class ItemChatReady:
    kind: Literal["chat_ready"]
    chat: Space2
    mark: ReviewMark


@dataclass(frozen=True)
class ItemCleanup:
    kind: Literal["cleanup"]
    error: str


@dataclass(frozen=True)
class ItemDemo:
    kind: Literal["demo"]
    demo: Running2


@dataclass(frozen=True)
class ItemDisk:
    kind: Literal["disk"]
    message: str


@dataclass(frozen=True)
class ItemElsewhere:
    kind: Literal["elsewhere"]
    space: Listed
    need: Need


@dataclass(frozen=True)
class ItemEvent:
    kind: LinkKind
    url: str
    action: ItemChange


@dataclass(frozen=True)
class ItemFailed:
    kind: Literal["failed"]
    workspace: Space


@dataclass(frozen=True)
class ItemNeedsInput:
    kind: Literal["needs_input"]
    workspace: Space


@dataclass(frozen=True)
class ItemNumber:
    space_number: SpaceNumber
    item: int
    number: str


@dataclass(frozen=True)
class ItemReady:
    kind: Literal["ready"]
    workspace: Space
    mark: ReviewMark


@dataclass(frozen=True)
class ItemStartFailed:
    kind: Literal["start_failed"]
    entry: QueueEntry
    space: SpaceId
    number: SpaceNumber


@dataclass(frozen=True)
class ItemSyncFailed:
    kind: Literal["sync_failed"]
    sync: CheckoutSync


@dataclass(frozen=True)
class ItemThread:
    kind: Literal["thread"]
    thread: Thread


@dataclass(frozen=True)
class ItemUntracked:
    kind: Literal["untracked"]
    worktree: UntrackedWorktree


@dataclass(frozen=True)
class JobEndedEvent:
    name: str
    run: str
    reason: str
    stopped: List[StoppedProcess]
    omitted: Optional[int] = _runtime.field(absent=None)


@dataclass(frozen=True)
class JobFailure:
    step: Optional[str] = _runtime.field(absent=None)
    ending: Optional[JobEnding] = _runtime.field(absent=None)
    failed_tests: Optional[FailedTests] = _runtime.field(absent=None)


@dataclass(frozen=True)
class JobRun:
    url: ItemRef
    workflow: Optional[str] = _runtime.field(absent=None)
    commit: CommitId
    trigger: Trigger
    reference: Optional[str] = _runtime.field(absent=None)


@dataclass(frozen=True)
class JournaledSpaceEventAbsorbed:
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["absorbed"]
    absorb: AbsorbEvent


@dataclass(frozen=True)
class JournaledSpaceEventAbsorbedSpace:
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["absorbed_space"]
    absorb: AbsorbEvent


@dataclass(frozen=True)
class JournaledSpaceEventAgentExited:
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["agent_exited"]
    agent: AgentEvent


@dataclass(frozen=True)
class JournaledSpaceEventAgentStarted:
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["agent_started"]
    agent: AgentEvent


@dataclass(frozen=True)
class JournaledSpaceEventAgentState:
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["agent_state"]
    agent_state: AgentStateEvent


@dataclass(frozen=True)
class JournaledSpaceEventAgentStopped:
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["agent_stopped"]
    agent: AgentEvent


@dataclass(frozen=True)
class JournaledSpaceEventAlertSent:
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["alert_sent"]
    alert: AlertEvent


@dataclass(frozen=True)
class JournaledSpaceEventApprovalDecided:
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["approval_decided"]
    approval: ApprovalEvent


@dataclass(frozen=True)
class JournaledSpaceEventApprovalRequested:
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["approval_requested"]
    approval: ApprovalEvent


@dataclass(frozen=True)
class JournaledSpaceEventBaseChanged:
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["base_changed"]
    base_workspace: Optional[WorkspaceRef]


@dataclass(frozen=True)
class JournaledSpaceEventBlockerAdded:
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["blocker_added"]
    blocker: BlockerEvent


@dataclass(frozen=True)
class JournaledSpaceEventBlockerCleared:
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["blocker_cleared"]
    blocker: BlockerEvent


@dataclass(frozen=True)
class JournaledSpaceEventBlockerRemoved:
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["blocker_removed"]
    blocker: BlockerEvent


@dataclass(frozen=True)
class JournaledSpaceEventBranchChanged:
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["branch_changed"]


@dataclass(frozen=True)
class JournaledSpaceEventChildCreated:
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["child_created"]
    child: SpaceRef


@dataclass(frozen=True)
class JournaledSpaceEventChildRemoved:
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["child_removed"]
    child: SpaceRef


@dataclass(frozen=True)
class JournaledSpaceEventCiCancelled:
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["ci_cancelled"]
    cancel: CiCancelEvent


@dataclass(frozen=True)
class JournaledSpaceEventCommandRan:
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["command_ran"]
    command: CommandRanEvent


@dataclass(frozen=True)
class JournaledSpaceEventCompleted:
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["completed"]


@dataclass(frozen=True)
class JournaledSpaceEventConverted:
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["converted"]
    handoff: Optional[HandoffEvent]


@dataclass(frozen=True)
class JournaledSpaceEventCreated:
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["created"]
    base_ref: Optional[str]
    base_workspace: Optional[WorkspaceRef]
    parent: Optional[SpaceRef]


@dataclass(frozen=True)
class JournaledSpaceEventDemoStarted:
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["demo_started"]
    demo: DemoEvent


@dataclass(frozen=True)
class JournaledSpaceEventDemoStopped:
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["demo_stopped"]
    demo: DemoEvent


@dataclass(frozen=True)
class JournaledSpaceEventGateDecided:
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["gate_decided"]
    gate: GateEvent


@dataclass(frozen=True)
class JournaledSpaceEventItemActivity:
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["item_activity"]
    item_activity: ItemActivityEvent


@dataclass(frozen=True)
class JournaledSpaceEventItemChanged:
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["item_changed"]
    item: ItemEvent


@dataclass(frozen=True)
class JournaledSpaceEventJobEnded:
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["job_ended"]
    job: JobEndedEvent


@dataclass(frozen=True)
class JournaledSpaceEventLinked:
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["linked"]
    link: LinkEvent


@dataclass(frozen=True)
class JournaledSpaceEventNoMergeRuns:
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["no_merge_runs"]
    merge: MergeEvent


@dataclass(frozen=True)
class JournaledSpaceEventOutputsReset:
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["outputs_reset"]
    bytes: int


@dataclass(frozen=True)
class JournaledSpaceEventParentChanged:
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["parent_changed"]
    parent: Optional[SpaceRef]


@dataclass(frozen=True)
class JournaledSpaceEventProgressChanged:
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["progress_changed"]
    progress: Progress


@dataclass(frozen=True)
class JournaledSpaceEventReady:
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["ready"]


@dataclass(frozen=True)
class JournaledSpaceEventRemovalStarted:
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["removal_started"]


@dataclass(frozen=True)
class JournaledSpaceEventRemoved:
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["removed"]
    parent: Optional[SpaceRef]


@dataclass(frozen=True)
class JournaledSpaceEventRenamed:
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["renamed"]


@dataclass(frozen=True)
class JournaledSpaceEventRestoreFailed:
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["restore_failed"]
    agent: AgentEvent


@dataclass(frozen=True)
class JournaledSpaceEventRestored:
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["restored"]


@dataclass(frozen=True)
class JournaledSpaceEventRetained:
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["retained"]


@dataclass(frozen=True)
class JournaledSpaceEventReviewCleared:
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["review_cleared"]
    review: ReviewEvent


@dataclass(frozen=True)
class JournaledSpaceEventReviewReady:
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["review_ready"]
    review: ReviewEvent


@dataclass(frozen=True)
class JournaledSpaceEventSetupFailed:
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["setup_failed"]


@dataclass(frozen=True)
class JournaledSpaceEventSimulatorAcquired:
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["simulator_acquired"]
    simulator: SimulatorEvent


@dataclass(frozen=True)
class JournaledSpaceEventSimulatorReleased:
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["simulator_released"]
    simulator: SimulatorEvent


@dataclass(frozen=True)
class JournaledSpaceEventThreadForwarded:
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["thread_forwarded"]
    thread: ThreadEvent


@dataclass(frozen=True)
class JournaledSpaceEventThreadOpened:
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["thread_opened"]
    thread: ThreadEvent


@dataclass(frozen=True)
class JournaledSpaceEventThreadPosted:
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["thread_posted"]
    thread: ThreadEvent


@dataclass(frozen=True)
class JournaledSpaceEventThreadResolved:
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["thread_resolved"]
    thread: ThreadEvent


@dataclass(frozen=True)
class JournaledSpaceEventUndone:
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["undone"]


@dataclass(frozen=True)
class JournaledSpaceEventUnlinked:
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["unlinked"]
    link: LinkEvent


@dataclass(frozen=True)
class JournaledSpaceEventWakeFailed:
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["wake_failed"]


@dataclass(frozen=True)
class KeepAwakeState:
    configured: KeepAwake
    caffeine: Optional[Caffeine] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Kept:
    space: SpaceName
    reason: CleanupReason


@dataclass(frozen=True)
class Kept2:
    running: bool
    blocked_by: List[Work2]


@dataclass(frozen=True)
class KeptBranch:
    repository_id: RepositoryId
    repository: str
    branch: BranchName
    head: CommitId
    kept_at: UnixTime
    unpushed_commits: int
    committed_at: UnixTime
    subject: str


@dataclass(frozen=True)
class KeptLaunch:
    launch: QueuedLaunch
    pr: Optional[ItemInput] = _runtime.field(absent=None)
    blockers: Optional[List[LaunchBlocker]] = _runtime.field(absent=None)
    assignment_blockers: Optional[List[List[str]]] = _runtime.field(absent=None)
    priority: Optional[Priority] = _runtime.field(absent=None)
    failed: Optional[str] = _runtime.field(absent=None)


@dataclass(frozen=True)
class KeptLease:
    kind: KeptKind
    name: Optional[str] = _runtime.field(absent=None)
    until: Optional[UnixTime] = _runtime.field(absent=None)


@dataclass(frozen=True)
class KeptPreparation:
    worktree_id: WorktreeId
    branch: BranchName
    from_: PreparedBranch = _runtime.field(json="from")
    base: Optional[str] = _runtime.field(absent=None)
    setup_skipped: Optional[bool] = _runtime.field(absent=None)


@dataclass(frozen=True)
class KeptProgress:
    status: Optional[str]
    steps: List[PlanStep]
    blockers: List[PlanBlocker]
    issue_waits: Optional[Dict[str, List[Tuple[BlockerKind, str]]]] = _runtime.field(absent=None)
    ignored_dependencies: Optional[List[str]] = _runtime.field(absent=None)
    updated_at: UnixTime


@dataclass(frozen=True)
class KeptRun:
    command: List[str]
    key: CommandKey
    configured: Optional[Configured] = _runtime.field(absent=None)
    now: Optional[bool] = _runtime.field(absent=None)
    directory: Optional[str] = _runtime.field(absent=None)
    working_directory: str
    env: Optional[Dict[str, str]] = _runtime.field(absent=None)
    arrived_at: UnixTime


@dataclass(frozen=True)
class KeptWorktreeAt:
    checkpoint: Checkpoint
    base: Optional[Base] = _runtime.field(absent=None)
    builds_on: Optional[int] = _runtime.field(absent=None)
    setup_skipped: Optional[bool] = _runtime.field(absent=None)
    at: StartingCommit


@dataclass(frozen=True)
class KeptWorktreeBranch:
    checkpoint: Checkpoint
    base: Optional[Base] = _runtime.field(absent=None)
    builds_on: Optional[int] = _runtime.field(absent=None)
    setup_skipped: Optional[bool] = _runtime.field(absent=None)
    branch: BranchName


@dataclass(frozen=True)
class KindTime:
    kind: Kind2
    ms: float


@dataclass(frozen=True)
class Label:
    name: str
    description: str
    color: str
    exclusive: bool
    source: LabelSource


@dataclass(frozen=True)
class LabelDeletionDeleted:
    outcome: Literal["deleted"]
    repository: str
    plan: DeletionPlan


@dataclass(frozen=True)
class LabelDeletionPlanned:
    outcome: Literal["planned"]
    repository: str
    plan: DeletionPlan


@dataclass(frozen=True)
class LabelDeletionProposed:
    outcome: Literal["proposed"]
    proposed: ApprovalRequest


@dataclass(frozen=True)
class LabelEdit:
    name: Optional[str]
    color: Optional[LabelColor]
    description: Optional[str]
    exclusive: Optional[bool]


@dataclass(frozen=True)
class LabelSpecification:
    repository: str
    change: ProposedLabelChange
    result: Optional[Label] = _runtime.field(absent=None)
    agent: Optional[Agent] = _runtime.field(absent=None)


@dataclass(frozen=True)
class LabelUses:
    open_issues: int
    open_prs: int


@dataclass(frozen=True)
class LastSession:
    execution: ExecutionId
    agent: Agent
    session: Optional[AgentSessionId] = _runtime.field(absent=None)
    moved: Optional[bool] = _runtime.field(absent=None)
    copied: Optional[Copied] = _runtime.field(absent=None)
    converted: Optional[bool] = _runtime.field(absent=None)
    handoff: Optional[HandoffBrief] = _runtime.field(absent=None)
    origin: Optional[Origin] = _runtime.field(absent=None)
    stop: Optional[Stop] = _runtime.field(absent=None)
    turn: Optional[AgentState] = _runtime.field(absent=None)
    model: Optional[str] = _runtime.field(absent=None)
    effort: Optional[str] = _runtime.field(absent=None)
    mode: str
    narrowing: Optional[PermissionsConfig] = _runtime.field(absent=None)


@dataclass(frozen=True)
class LaunchBlockerVariant1:
    space: SpaceId


@dataclass(frozen=True)
class LaunchIssue:
    url: ItemRef
    title: str
    labels: Optional[List[str]] = _runtime.field(absent=None)


@dataclass(frozen=True)
class LaunchSourceManual:
    kind: Literal["manual"]


@dataclass(frozen=True)
class LaunchSourceTrigger:
    kind: Literal["trigger"]
    name: str
    firing: FiringId


@dataclass(frozen=True)
class Launched:
    space: Space2
    entry: Optional[QueueEntry] = _runtime.field(absent=None)
    warnings: Optional[List[str]] = _runtime.field(absent=None)
    start: Started2
    machine: Optional[str] = _runtime.field(absent=None)
    placement: Optional[Decision] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Leases:
    workspace: Space
    ports: PortOverview
    simulators: SimulatorOverview
    containers: ContainerOverview
    resources: Overview


@dataclass(frozen=True)
class Leases2:
    holds: List[SpaceHold]
    ports: List[PortReservation]
    resources: List[ResourceLease]
    simulators: List[Simulator]
    containers: Optional[ContainerProject] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Left:
    membership: Membership
    revoked: bool


@dataclass(frozen=True)
class Leftover:
    pid: int
    command: str
    directory: Optional[str] = _runtime.field(absent=None)
    started_at: UnixTime


@dataclass(frozen=True)
class LineAlert:
    kind: Literal["alert"]
    from_: Party = _runtime.field(json="from")
    to: Party
    read: bool
    message: str


@dataclass(frozen=True)
class LineApproval:
    kind: Literal["approval"]
    name: str
    status: DecisionStatus


@dataclass(frozen=True)
class LineCi:
    kind: Literal["ci"]
    workflow: Optional[str] = _runtime.field(absent=None)
    state: RunState
    failed_jobs: Optional[List[str]] = _runtime.field(absent=None)


@dataclass(frozen=True)
class LineIssue:
    kind: Literal["issue"]
    title: str
    state: ItemState
    spaces: int


@dataclass(frozen=True)
class LineMachine:
    kind: Literal["machine"]
    name: str
    online: bool
    agents: int
    memory_free: Optional[int] = _runtime.field(absent=None)
    paused: Optional[bool] = _runtime.field(absent=None)


@dataclass(frozen=True)
class LinePost:
    kind: Literal["post"]
    from_: Party = _runtime.field(json="from")
    text: str


@dataclass(frozen=True)
class LinePr:
    kind: Literal["pr"]
    title: str
    state: PrState


@dataclass(frozen=True)
class LineRepository:
    kind: Literal["repository"]
    name: str
    spaces: int
    open_prs: Optional[int] = _runtime.field(absent=None)
    more_prs: Optional[bool] = _runtime.field(absent=None)


@dataclass(frozen=True)
class LineReview:
    kind: Literal["review"]
    workspace: SpaceName
    status: str


@dataclass(frozen=True)
class LineSpace:
    kind: Literal["space"]
    name: SpaceName
    chat: bool
    mode: Optional[str] = _runtime.field(absent=None)
    status: ListStatus
    machine: Optional[Selector] = _runtime.field(absent=None)
    prs: Optional[List[LinkedPr]] = _runtime.field(absent=None)
    blockers: Optional[List[Blocking]] = _runtime.field(absent=None)


@dataclass(frozen=True)
class LineTask:
    kind: Literal["task"]
    name: SpaceName
    task: SpaceTask
    status: ListStatus


@dataclass(frozen=True)
class LineThread:
    kind: Literal["thread"]
    name: str
    thread: ThreadKind
    resolved: Optional[OutcomeKind] = _runtime.field(absent=None)
    waiting_on: Optional[Party] = _runtime.field(absent=None)


@dataclass(frozen=True)
class LineUnread:
    kind: Literal["unread"]
    error: str


@dataclass(frozen=True)
class Lines:
    start: int
    end: int


@dataclass(frozen=True)
class LinkEvent:
    kind: LinkKind
    url: str
    relation: Relation


@dataclass(frozen=True)
class LinkedItem:
    kind: LinkKind
    url: str
    title: Optional[str] = _runtime.field(absent=None)


@dataclass(frozen=True)
class LinkedPr:
    selector: Selector
    state: PrState


@dataclass(frozen=True)
class Listed:
    machine: MemberId
    id: SpaceId
    number: SpaceNumber
    name: SpaceName
    worktree: Optional[RefWorktree] = _runtime.field(absent=None)
    repository: Optional[RepositoryOrigin] = _runtime.field(absent=None)
    task: Optional[SpaceTask] = _runtime.field(absent=None)
    hidden: Optional[bool] = _runtime.field(absent=None)
    parent: SpaceId
    mode: Optional[str] = _runtime.field(absent=None)
    status: ListStatus
    space_state: Optional[SpaceState] = _runtime.field(absent=None)
    agent: Optional[bool] = _runtime.field(absent=None)
    running: Optional[Agent] = _runtime.field(absent=None)
    stoppable: Optional[bool] = _runtime.field(absent=None)
    works: Optional[bool] = _runtime.field(absent=None)
    awaits_activity: Optional[bool] = _runtime.field(absent=None)
    own_agent: Optional[bool] = _runtime.field(absent=None)
    resumable: Optional[Resumable2] = _runtime.field(absent=None)
    permissions: Optional[Permissions] = _runtime.field(absent=None)
    chat_modes: Optional[List[ChainedMode]] = _runtime.field(absent=None)
    progress: Optional[Progress] = _runtime.field(absent=None)
    threads: Optional[List[Thread]] = _runtime.field(absent=None)
    approvals: Optional[List[ApprovalRequest]] = _runtime.field(absent=None)
    unsent_since: Optional[UnixTime] = _runtime.field(absent=None)
    items: Optional[List[OwnedItem]] = _runtime.field(absent=None)
    planning: Optional[ItemRef] = _runtime.field(absent=None)
    unfinished: Optional[UnfinishedBranch] = _runtime.field(absent=None)
    pooled: Optional[bool] = _runtime.field(absent=None)
    reported_at: UnixTime


@dataclass(frozen=True)
class ListedBranch:
    name: BranchName
    head: CommitId
    committed_at: Optional[str] = _runtime.field(absent=None)
    protected: bool
    default: bool
    merged: Optional[bool]
    open_prs: List[int]
    space: Optional[BranchSpace] = _runtime.field(absent=None)


@dataclass(frozen=True)
class ListedCommits:
    commits: List[PrCommit]
    limit: Optional[int] = _runtime.field(absent=None)


@dataclass(frozen=True)
class ListedSpaceAt:
    controls: bool
    id: SpaceId
    number: SpaceNumber
    name: SpaceName
    mode: Optional[str] = _runtime.field(absent=None)
    narrowing: Optional[PermissionsConfig] = _runtime.field(absent=None)
    links: SpaceLinks
    review: Optional[List[ReviewMark]] = _runtime.field(absent=None)
    holds: Optional[List[SpaceHold]] = _runtime.field(absent=None)
    agent_state: Optional[AgentStatus] = _runtime.field(absent=None)
    coordinator_state: Optional[AgentState] = _runtime.field(absent=None)
    agent: Optional[Agent] = _runtime.field(absent=None)
    progress: Optional[Progress] = _runtime.field(absent=None)
    sleep: Optional[Sleep] = _runtime.field(absent=None)
    wake_at: Optional[UnixTime] = _runtime.field(absent=None)
    asleep: Optional[Asleep] = _runtime.field(absent=None)
    restart: Optional[AgentRestart] = _runtime.field(absent=None)
    completion: Optional[Completion] = _runtime.field(absent=None)
    disposable: bool
    hidden: Optional[bool] = _runtime.field(absent=None)
    started_at: UnixTime
    tmp_dir: Optional[str] = _runtime.field(absent=None)
    parent: Optional[SpaceRef]
    children: Optional[List[SpaceRef]] = _runtime.field(absent=None)
    accesses: Optional[List[WorktreeAccess]] = _runtime.field(absent=None)
    workdir: Workdir
    space_state: SpaceState
    usage: Optional[WorkspaceUsage] = _runtime.field(absent=None)
    job: Optional[QueuedJob] = _runtime.field(absent=None)
    task: Optional[SpaceTask] = _runtime.field(absent=None)
    repository_id: RepositoryId
    worktree_id: WorktreeId
    worktree_number: WorktreeNumber
    path: str
    copied_from: Optional[CopiedFrom] = _runtime.field(absent=None)
    state: WorkspaceState
    error: Optional[str]
    checkout: Checkout
    latest_review: Optional[ReviewStatus] = _runtime.field(absent=None)
    setup_skipped: bool
    preparation_waits: Optional[PreparationWait] = _runtime.field(absent=None)
    base_worktree: Optional[WrittenWorktree] = _runtime.field(absent=None)
    builds_on: Optional[int] = _runtime.field(absent=None)
    stacked_worktrees: Optional[List[WrittenWorktree]] = _runtime.field(absent=None)
    at: StartingCommit


@dataclass(frozen=True)
class ListedSpaceBranch:
    controls: bool
    id: SpaceId
    number: SpaceNumber
    name: SpaceName
    mode: Optional[str] = _runtime.field(absent=None)
    narrowing: Optional[PermissionsConfig] = _runtime.field(absent=None)
    links: SpaceLinks
    review: Optional[List[ReviewMark]] = _runtime.field(absent=None)
    holds: Optional[List[SpaceHold]] = _runtime.field(absent=None)
    agent_state: Optional[AgentStatus] = _runtime.field(absent=None)
    coordinator_state: Optional[AgentState] = _runtime.field(absent=None)
    agent: Optional[Agent] = _runtime.field(absent=None)
    progress: Optional[Progress] = _runtime.field(absent=None)
    sleep: Optional[Sleep] = _runtime.field(absent=None)
    wake_at: Optional[UnixTime] = _runtime.field(absent=None)
    asleep: Optional[Asleep] = _runtime.field(absent=None)
    restart: Optional[AgentRestart] = _runtime.field(absent=None)
    completion: Optional[Completion] = _runtime.field(absent=None)
    disposable: bool
    hidden: Optional[bool] = _runtime.field(absent=None)
    started_at: UnixTime
    tmp_dir: Optional[str] = _runtime.field(absent=None)
    parent: Optional[SpaceRef]
    children: Optional[List[SpaceRef]] = _runtime.field(absent=None)
    accesses: Optional[List[WorktreeAccess]] = _runtime.field(absent=None)
    workdir: Workdir
    space_state: SpaceState
    usage: Optional[WorkspaceUsage] = _runtime.field(absent=None)
    job: Optional[QueuedJob] = _runtime.field(absent=None)
    task: Optional[SpaceTask] = _runtime.field(absent=None)
    repository_id: RepositoryId
    worktree_id: WorktreeId
    worktree_number: WorktreeNumber
    path: str
    copied_from: Optional[CopiedFrom] = _runtime.field(absent=None)
    state: WorkspaceState
    error: Optional[str]
    checkout: Checkout
    latest_review: Optional[ReviewStatus] = _runtime.field(absent=None)
    setup_skipped: bool
    preparation_waits: Optional[PreparationWait] = _runtime.field(absent=None)
    base_worktree: Optional[WrittenWorktree] = _runtime.field(absent=None)
    builds_on: Optional[int] = _runtime.field(absent=None)
    stacked_worktrees: Optional[List[WrittenWorktree]] = _runtime.field(absent=None)
    branch: BranchName


@dataclass(frozen=True)
class ListedSpaceLinks:
    controls: bool
    id: SpaceId
    number: SpaceNumber
    name: SpaceName
    mode: Optional[str] = _runtime.field(absent=None)
    narrowing: Optional[PermissionsConfig] = _runtime.field(absent=None)
    links: SpaceLinks
    review: Optional[List[ReviewMark]] = _runtime.field(absent=None)
    holds: Optional[List[SpaceHold]] = _runtime.field(absent=None)
    agent_state: Optional[AgentStatus] = _runtime.field(absent=None)
    coordinator_state: Optional[AgentState] = _runtime.field(absent=None)
    agent: Optional[Agent] = _runtime.field(absent=None)
    progress: Optional[Progress] = _runtime.field(absent=None)
    sleep: Optional[Sleep] = _runtime.field(absent=None)
    wake_at: Optional[UnixTime] = _runtime.field(absent=None)
    asleep: Optional[Asleep] = _runtime.field(absent=None)
    restart: Optional[AgentRestart] = _runtime.field(absent=None)
    completion: Optional[Completion] = _runtime.field(absent=None)
    disposable: bool
    hidden: Optional[bool] = _runtime.field(absent=None)
    started_at: UnixTime
    tmp_dir: Optional[str] = _runtime.field(absent=None)
    parent: Optional[SpaceRef]
    children: Optional[List[SpaceRef]] = _runtime.field(absent=None)
    accesses: Optional[List[WorktreeAccess]] = _runtime.field(absent=None)
    workdir: Workdir
    space_state: SpaceState
    usage: Optional[WorkspaceUsage] = _runtime.field(absent=None)
    job: Optional[QueuedJob] = _runtime.field(absent=None)
    task: Optional[SpaceTask] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]


@dataclass(frozen=True)
class ListedSpaceMachine:
    controls: bool
    machine: MemberId
    id: SpaceId
    number: SpaceNumber
    name: SpaceName
    worktree: Optional[RefWorktree] = _runtime.field(absent=None)
    repository: Optional[RepositoryOrigin] = _runtime.field(absent=None)
    task: Optional[SpaceTask] = _runtime.field(absent=None)
    hidden: Optional[bool] = _runtime.field(absent=None)
    parent: SpaceId
    mode: Optional[str] = _runtime.field(absent=None)
    status: ListStatus
    space_state: Optional[SpaceState] = _runtime.field(absent=None)
    agent: Optional[bool] = _runtime.field(absent=None)
    running: Optional[Agent] = _runtime.field(absent=None)
    stoppable: Optional[bool] = _runtime.field(absent=None)
    works: Optional[bool] = _runtime.field(absent=None)
    awaits_activity: Optional[bool] = _runtime.field(absent=None)
    own_agent: Optional[bool] = _runtime.field(absent=None)
    resumable: Optional[Resumable2] = _runtime.field(absent=None)
    permissions: Optional[Permissions] = _runtime.field(absent=None)
    chat_modes: Optional[List[ChainedMode]] = _runtime.field(absent=None)
    progress: Optional[Progress] = _runtime.field(absent=None)
    threads: Optional[List[Thread]] = _runtime.field(absent=None)
    approvals: Optional[List[ApprovalRequest]] = _runtime.field(absent=None)
    unsent_since: Optional[UnixTime] = _runtime.field(absent=None)
    items: Optional[List[OwnedItem]] = _runtime.field(absent=None)
    planning: Optional[ItemRef] = _runtime.field(absent=None)
    unfinished: Optional[UnfinishedBranch] = _runtime.field(absent=None)
    pooled: Optional[bool] = _runtime.field(absent=None)
    reported_at: UnixTime


@dataclass(frozen=True)
class Listener:
    address: Optional[str]
    url: HubUrl
    error: Optional[str] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Listing:
    workspace: Optional[SpaceName]
    configured: Dict[str, Demo]
    running: List[Running2]


@dataclass(frozen=True)
class ListingOfAlertVariant1:
    machine: SelectedMachine
    listing: Alert


@dataclass(frozen=True)
class ListingOfArray_of_AlertVariant1:
    machine: SelectedMachine
    listing: List[Alert]


@dataclass(frozen=True)
class ListingOfLeaseListingVariant1:
    machine: SelectedMachine
    listing: LeaseListing


@dataclass(frozen=True)
class ListingOfNullable_LogEntryVariant1:
    machine: SelectedMachine
    listing: Optional[LogEntry]


@dataclass(frozen=True)
class ListingOfQueuesVariant1:
    machine: SelectedMachine
    listing: Queues


@dataclass(frozen=True)
class LocalConfig:
    path: str
    toml: Optional[str]


@dataclass(frozen=True)
class LocalConfigEdit:
    config: str
    backup: Optional[str]


@dataclass(frozen=True)
class LocationVariant1:
    other: MemberId


@dataclass(frozen=True)
class LogEntryEventAbsorbed:
    type: Literal["event"]
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["absorbed"]
    absorb: AbsorbEvent


@dataclass(frozen=True)
class LogEntryEventAbsorbedSpace:
    type: Literal["event"]
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["absorbed_space"]
    absorb: AbsorbEvent


@dataclass(frozen=True)
class LogEntryEventAgentExited:
    type: Literal["event"]
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["agent_exited"]
    agent: AgentEvent


@dataclass(frozen=True)
class LogEntryEventAgentStarted:
    type: Literal["event"]
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["agent_started"]
    agent: AgentEvent


@dataclass(frozen=True)
class LogEntryEventAgentState:
    type: Literal["event"]
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["agent_state"]
    agent_state: AgentStateEvent


@dataclass(frozen=True)
class LogEntryEventAgentStopped:
    type: Literal["event"]
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["agent_stopped"]
    agent: AgentEvent


@dataclass(frozen=True)
class LogEntryEventAlertSent:
    type: Literal["event"]
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["alert_sent"]
    alert: AlertEvent


@dataclass(frozen=True)
class LogEntryEventApprovalDecided:
    type: Literal["event"]
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["approval_decided"]
    approval: ApprovalEvent


@dataclass(frozen=True)
class LogEntryEventApprovalRequested:
    type: Literal["event"]
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["approval_requested"]
    approval: ApprovalEvent


@dataclass(frozen=True)
class LogEntryEventBaseChanged:
    type: Literal["event"]
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["base_changed"]
    base_workspace: Optional[WorkspaceRef]


@dataclass(frozen=True)
class LogEntryEventBlockerAdded:
    type: Literal["event"]
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["blocker_added"]
    blocker: BlockerEvent


@dataclass(frozen=True)
class LogEntryEventBlockerCleared:
    type: Literal["event"]
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["blocker_cleared"]
    blocker: BlockerEvent


@dataclass(frozen=True)
class LogEntryEventBlockerRemoved:
    type: Literal["event"]
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["blocker_removed"]
    blocker: BlockerEvent


@dataclass(frozen=True)
class LogEntryEventBranchChanged:
    type: Literal["event"]
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["branch_changed"]


@dataclass(frozen=True)
class LogEntryEventChildCreated:
    type: Literal["event"]
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["child_created"]
    child: SpaceRef


@dataclass(frozen=True)
class LogEntryEventChildRemoved:
    type: Literal["event"]
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["child_removed"]
    child: SpaceRef


@dataclass(frozen=True)
class LogEntryEventCiCancelled:
    type: Literal["event"]
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["ci_cancelled"]
    cancel: CiCancelEvent


@dataclass(frozen=True)
class LogEntryEventCommandRan:
    type: Literal["event"]
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["command_ran"]
    command: CommandRanEvent


@dataclass(frozen=True)
class LogEntryEventCompleted:
    type: Literal["event"]
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["completed"]


@dataclass(frozen=True)
class LogEntryEventConverted:
    type: Literal["event"]
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["converted"]
    handoff: Optional[HandoffEvent]


@dataclass(frozen=True)
class LogEntryEventCreated:
    type: Literal["event"]
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["created"]
    base_ref: Optional[str]
    base_workspace: Optional[WorkspaceRef]
    parent: Optional[SpaceRef]


@dataclass(frozen=True)
class LogEntryEventDemoStarted:
    type: Literal["event"]
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["demo_started"]
    demo: DemoEvent


@dataclass(frozen=True)
class LogEntryEventDemoStopped:
    type: Literal["event"]
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["demo_stopped"]
    demo: DemoEvent


@dataclass(frozen=True)
class LogEntryEventGateDecided:
    type: Literal["event"]
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["gate_decided"]
    gate: GateEvent


@dataclass(frozen=True)
class LogEntryEventItemActivity:
    type: Literal["event"]
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["item_activity"]
    item_activity: ItemActivityEvent


@dataclass(frozen=True)
class LogEntryEventItemChanged:
    type: Literal["event"]
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["item_changed"]
    item: ItemEvent


@dataclass(frozen=True)
class LogEntryEventJobEnded:
    type: Literal["event"]
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["job_ended"]
    job: JobEndedEvent


@dataclass(frozen=True)
class LogEntryEventLinked:
    type: Literal["event"]
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["linked"]
    link: LinkEvent


@dataclass(frozen=True)
class LogEntryEventNoMergeRuns:
    type: Literal["event"]
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["no_merge_runs"]
    merge: MergeEvent


@dataclass(frozen=True)
class LogEntryEventOutputsReset:
    type: Literal["event"]
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["outputs_reset"]
    bytes: int


@dataclass(frozen=True)
class LogEntryEventParentChanged:
    type: Literal["event"]
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["parent_changed"]
    parent: Optional[SpaceRef]


@dataclass(frozen=True)
class LogEntryEventProgressChanged:
    type: Literal["event"]
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["progress_changed"]
    progress: Progress


@dataclass(frozen=True)
class LogEntryEventReady:
    type: Literal["event"]
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["ready"]


@dataclass(frozen=True)
class LogEntryEventRemovalStarted:
    type: Literal["event"]
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["removal_started"]


@dataclass(frozen=True)
class LogEntryEventRemoved:
    type: Literal["event"]
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["removed"]
    parent: Optional[SpaceRef]


@dataclass(frozen=True)
class LogEntryEventRenamed:
    type: Literal["event"]
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["renamed"]


@dataclass(frozen=True)
class LogEntryEventRestoreFailed:
    type: Literal["event"]
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["restore_failed"]
    agent: AgentEvent


@dataclass(frozen=True)
class LogEntryEventRestored:
    type: Literal["event"]
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["restored"]


@dataclass(frozen=True)
class LogEntryEventRetained:
    type: Literal["event"]
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["retained"]


@dataclass(frozen=True)
class LogEntryEventReviewCleared:
    type: Literal["event"]
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["review_cleared"]
    review: ReviewEvent


@dataclass(frozen=True)
class LogEntryEventReviewReady:
    type: Literal["event"]
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["review_ready"]
    review: ReviewEvent


@dataclass(frozen=True)
class LogEntryEventSetupFailed:
    type: Literal["event"]
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["setup_failed"]


@dataclass(frozen=True)
class LogEntryEventSimulatorAcquired:
    type: Literal["event"]
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["simulator_acquired"]
    simulator: SimulatorEvent


@dataclass(frozen=True)
class LogEntryEventSimulatorReleased:
    type: Literal["event"]
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["simulator_released"]
    simulator: SimulatorEvent


@dataclass(frozen=True)
class LogEntryEventThreadForwarded:
    type: Literal["event"]
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["thread_forwarded"]
    thread: ThreadEvent


@dataclass(frozen=True)
class LogEntryEventThreadOpened:
    type: Literal["event"]
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["thread_opened"]
    thread: ThreadEvent


@dataclass(frozen=True)
class LogEntryEventThreadPosted:
    type: Literal["event"]
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["thread_posted"]
    thread: ThreadEvent


@dataclass(frozen=True)
class LogEntryEventThreadResolved:
    type: Literal["event"]
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["thread_resolved"]
    thread: ThreadEvent


@dataclass(frozen=True)
class LogEntryEventUndone:
    type: Literal["event"]
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["undone"]


@dataclass(frozen=True)
class LogEntryEventUnlinked:
    type: Literal["event"]
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["unlinked"]
    link: LinkEvent


@dataclass(frozen=True)
class LogEntryEventWakeFailed:
    type: Literal["event"]
    id: int
    created_at: UnixTime
    space_id: SpaceId
    worktree: Optional[EventWorktree] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]
    name: SpaceName
    cause: Optional[EventCause]
    error: Optional[str]
    kind: Literal["wake_failed"]


@dataclass(frozen=True)
class LogEntryFile:
    type: Literal["file"]
    id: int
    created_at: UnixTime
    kind: FileEventKind
    space_id: SpaceId
    repository_id: Optional[RepositoryId]
    file: AttachedFile


@dataclass(frozen=True)
class LogEntryShoal:
    type: Literal["shoal"]
    id: int
    created_at: UnixTime
    kind: ShoalEventKind
    version: Optional[str] = _runtime.field(absent=None)
    error: Optional[str] = _runtime.field(absent=None)
    removed: Optional[List[SpaceName]] = _runtime.field(absent=None)


@dataclass(frozen=True)
class LogEntryTurn:
    type: Literal["turn"]
    id: int
    created_at: UnixTime
    space_id: SpaceId
    name: SpaceName
    turn: Turn


@dataclass(frozen=True)
class LuaPath:
    path: str
    package_path: str


@dataclass(frozen=True)
class Machine:
    id: MemberId
    name: str


@dataclass(frozen=True)
class MachineEntry:
    machine: Optional[Machine] = _runtime.field(absent=None)
    here: bool
    repository: Optional[RepositoryOrigin] = _runtime.field(absent=None)
    entry: QueueEntry


@dataclass(frozen=True)
class MachineLeases:
    simulators: Optional[List[Simulator]] = _runtime.field(absent=None)


@dataclass(frozen=True)
class MachineLine:
    name: str
    online: bool
    agents: int
    memory_free: Optional[int] = _runtime.field(absent=None)
    paused: Optional[bool] = _runtime.field(absent=None)


@dataclass(frozen=True)
class MachineStage:
    member: MemberId
    name: str
    hub: bool
    stage: Stage2


@dataclass(frozen=True)
class MachineUsage:
    online: bool
    capacity: Optional[Capacity] = _runtime.field(absent=None)


@dataclass(frozen=True)
class MadeForPr:
    pr: int


@dataclass(frozen=True)
class MadeForRef:
    ref: str


@dataclass(frozen=True)
class Manifest:
    remote_url: Optional[str]
    prerequisite: Optional[str]
    bundle: Optional[int] = _runtime.field(absent=None)
    record: RemovedSpace
    sessions: Optional[Sessions] = _runtime.field(absent=None)
    session_files: Optional[List[PackagedSessionFile]] = _runtime.field(absent=None)
    copy: Optional[Copied] = _runtime.field(absent=None)
    carried: Optional[List[CarriedSpace]] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Margin:
    memory: int
    errors: EstimateSource


@dataclass(frozen=True)
class MarkedAlert:
    id: int
    seq: int


@dataclass(frozen=True)
class MarkedRecipientsAll:
    kind: Literal["all"]
    repository: Optional[str] = _runtime.field(absent=None)


@dataclass(frozen=True)
class MarkedRecipientsCoordinator:
    kind: Literal["coordinator"]
    space: Recipient


@dataclass(frozen=True)
class MarkedRecipientsCoordinatorOnAnotherMachine:
    kind: Literal["coordinator_on_another_machine"]


@dataclass(frozen=True)
class MarkedRecipientsSpace:
    kind: Literal["space"]
    space: Recipient
    machine: Optional[str] = _runtime.field(absent=None)


@dataclass(frozen=True)
class MarkedRecipientsUser:
    kind: Literal["user"]


@dataclass(frozen=True)
class Member:
    id: MemberId
    number: MemberNumber
    name: str
    version: Optional[str]
    joined_at: UnixTime
    last_seen: Optional[UnixTime]
    connected: bool
    restarting_until: Optional[UnixTime] = _runtime.field(absent=None)
    hub: bool
    availability: Optional[Classified] = _runtime.field(absent=None)
    capacity: Optional[Capacity] = _runtime.field(absent=None)
    speeds: Optional[Dict[str, int]] = _runtime.field(absent=None)
    exclusive: Optional[Exclusive] = _runtime.field(absent=None)
    unreported: Optional[Unreported] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Membership:
    member: MemberId
    number: MemberNumber
    name: str
    through: Route
    joined_at: UnixTime


@dataclass(frozen=True)
class MemoryLevel:
    used_percent: int
    stall_percent: int


@dataclass(frozen=True)
class Mention:
    written: str
    selector: Query
    entities: Optional[List[Mentioned]] = _runtime.field(absent=None)
    total: int


@dataclass(frozen=True)
class Mentioned:
    selector: Selector
    numbers: Optional[List[Selector]] = _runtime.field(absent=None)
    kind: Kind
    name: Optional[str] = _runtime.field(absent=None)
    state: Optional[str] = _runtime.field(absent=None)
    url: Optional[str] = _runtime.field(absent=None)


@dataclass(frozen=True)
class MergeEvent:
    pr: Optional[str] = _runtime.field(absent=None)
    commit: CommitId


@dataclass(frozen=True)
class MergePush:
    remote: str
    reference: str


@dataclass(frozen=True)
class MergeSpecification:
    branch: BranchName
    head: CommitId
    method: MergeMethod
    message: Optional[str] = _runtime.field(absent=None)
    push: Optional[MergePush] = _runtime.field(absent=None)
    unpushed: Optional[CommitId] = _runtime.field(absent=None)
    changed_on_both_sides: Optional[List[str]] = _runtime.field(absent=None)


@dataclass(frozen=True)
class MergedBranch:
    workspace_id: SpaceId
    repository_id: RepositoryId
    branch: BranchName
    default_branch: BranchName
    previous_commit: CommitId
    commit: CommitId
    method: MergeMethod
    updated: bool
    fast_forward: bool
    default_refresh: PulledBranch
    pushed_to: Optional[str] = _runtime.field(absent=None)


@dataclass(frozen=True)
class MilestoneChangeVariant1:
    set: str


@dataclass(frozen=True)
class Mode:
    name: str
    worktree: bool
    branch: bool
    repository: bool
    label: Optional[str] = _runtime.field(absent=None)
    weight: Weight


@dataclass(frozen=True)
class ModelChoice:
    model: Optional[str] = _runtime.field(absent=None)
    effort: Optional[str] = _runtime.field(absent=None)


@dataclass(frozen=True)
class MoreFiles:
    files: int
    added: int
    removed: int


@dataclass(frozen=True)
class MoveFailure:
    id: SpaceId
    name: SpaceName
    error: str


@dataclass(frozen=True)
class MoveReport:
    moved: List[SpaceMoved]
    failed: List[MoveFailure]


@dataclass(frozen=True)
class MovedRepository:
    repository: Repository
    from_: str = _runtime.field(json="from")
    workspace_paths: Optional[List[str]] = _runtime.field(absent=None)


@dataclass(frozen=True)
class NeedApproval:
    approval: ApprovalRequest


@dataclass(frozen=True)
class NeedStatus:
    status: ListStatus


@dataclass(frozen=True)
class NeedThread:
    thread: Thread


@dataclass(frozen=True)
class NetworkRevokedDevices:
    devices: RevokedDevices


@dataclass(frozen=True)
class NetworkRevokedMachine:
    machine: Revoked


@dataclass(frozen=True)
class NewIssue:
    title: str
    body: str
    labels: List[str]
    assignees: List[str]
    milestone: Optional[str]
    attachments: List[Attachment]


@dataclass(frozen=True)
class NewLabel:
    name: str
    color: LabelColor
    description: str
    exclusive: Optional[bool]


@dataclass(frozen=True)
class NewPull:
    title: str
    body: str
    head: BranchName
    head_repository: Optional[str] = _runtime.field(absent=None)
    base: BranchName
    draft: bool
    labels: List[str]
    reviewers: List[str]
    assignees: List[str]
    milestone: Optional[str]
    attachments: List[Attachment]


@dataclass(frozen=True)
class NotAcquired:
    acquired: bool
    code: Optional[RefusalCode] = _runtime.field(absent=None)
    message: Optional[str] = _runtime.field(absent=None)
    pool: Optional[str] = _runtime.field(absent=None)
    resource: Optional[str] = _runtime.field(absent=None)
    request: Optional[ApprovalRequest] = _runtime.field(absent=None)


@dataclass(frozen=True)
class OomBackoff:
    kills: int
    until: Optional[UnixTime] = _runtime.field(absent=None)


@dataclass(frozen=True)
class OpenLevels:
    used_percent: int
    stall_percent: int
    full_stall_percent: int


@dataclass(frozen=True)
class Opened:
    kind: ItemKind
    number: int
    url: ItemRef
    title: str
    state: ItemState
    labels: List[str]
    assignees: List[str]
    milestone: Optional[str]
    pr: Optional[PrSummary] = _runtime.field(absent=None)
    created: bool
    linked: bool
    warnings: Optional[List[str]] = _runtime.field(absent=None)
    blockers: Optional[List[IssueBlocker]] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Origin:
    host: HostName
    group: Optional[str] = _runtime.field(absent=None)
    place: Optional[str] = _runtime.field(absent=None)
    data: Optional[Dict[str, str]] = _runtime.field(absent=None)
    owned: Optional[bool] = _runtime.field(absent=None)
    instance: Optional[str] = _runtime.field(absent=None)
    nested: Optional[Origin] = _runtime.field(absent=None)


@dataclass(frozen=True)
class OutcomeInvalid:
    outcome: Literal["invalid"]
    error: str


@dataclass(frozen=True)
class OutcomeUnchecked:
    outcome: Literal["unchecked"]


@dataclass(frozen=True)
class OutcomeValid:
    outcome: Literal["valid"]


@dataclass(frozen=True)
class OutputCleanup:
    id: SpaceId
    space: SpaceName
    outcome: OutputOutcome


@dataclass(frozen=True)
class OutputOutcomeFailed:
    failed: str


@dataclass(frozen=True)
class OutputOutcomeReset:
    reset: OutputOutcomeResetReset


@dataclass(frozen=True)
class OutputOutcomeResetReset:
    bytes: int


@dataclass(frozen=True)
class OutputOutcomeSkipped:
    skipped: OutputSkip


@dataclass(frozen=True)
class OutputSkipDependencyInput:
    dependency_input: str


@dataclass(frozen=True)
class OutputSkipExecution:
    execution: str


@dataclass(frozen=True)
class OutputSkipFilesystem:
    filesystem: str


@dataclass(frozen=True)
class OutputSkipSettings:
    settings: List[str]


@dataclass(frozen=True)
class OutputSkipTracked:
    tracked: str


@dataclass(frozen=True)
class OutputTarget:
    worktree: WorktreeId
    path: str
    device: int
    outputs: List[str]


@dataclass(frozen=True)
class Overview:
    pools: List[PoolStatus]
    leases: List[ResourceLease]


@dataclass(frozen=True)
class Overview2:
    listener: Listener
    members: List[Member]
    revoked: Optional[List[RevokedMember]] = _runtime.field(absent=None)
    rollout: Optional[Rollout] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Overview3:
    line: StatusLine
    fields: Optional[SpaceFields] = _runtime.field(absent=None)
    relations: Optional[List[RelationSummary]] = _runtime.field(absent=None)
    sections: Optional[List[SectionSummary]] = _runtime.field(absent=None)
    partial: Optional[List[str]] = _runtime.field(absent=None)


@dataclass(frozen=True)
class OwnedItem:
    url: ItemRef
    role: ItemRole


@dataclass(frozen=True)
class PackagedSessionFile:
    space: SpaceId
    agent: Agent
    session: AgentSessionId
    path: str
    size: int


@dataclass(frozen=True)
class Paired:
    code: PairingCode
    expires_at: UnixTime
    join: str
    installer: str
    warnings: Optional[List[str]] = _runtime.field(absent=None)


@dataclass(frozen=True)
class PartyNumber:
    space_id: SpaceId
    space_number: SpaceNumber
    item: int
    selector: str


@dataclass(frozen=True)
class PartyShoal:
    party: Literal["shoal"]


@dataclass(frozen=True)
class PartySpace:
    party: Literal["space"]
    selector: Selector


@dataclass(frozen=True)
class PartyUnnumbered:
    party: Literal["unnumbered"]
    name: str


@dataclass(frozen=True)
class PartyUser:
    party: Literal["user"]


@dataclass(frozen=True)
class Paused:
    since: UnixTime


@dataclass(frozen=True)
class PendingAgent:
    space: SpaceName
    agent: Agent
    machine: Optional[str] = _runtime.field(absent=None)
    waits: RestartWait


@dataclass(frozen=True)
class PendingIssue:
    url: ItemRef
    unowned_since: UnixTime
    due_at: UnixTime


@dataclass(frozen=True)
class Permission:
    value: Opening
    from_: PermissionSource = _runtime.field(json="from")


@dataclass(frozen=True)
class Permission2:
    value: OtherRepositories
    from_: PermissionSource = _runtime.field(json="from")


@dataclass(frozen=True)
class Permission3:
    value: Pushes
    from_: PermissionSource = _runtime.field(json="from")


@dataclass(frozen=True)
class Permission4:
    value: Acting
    from_: PermissionSource = _runtime.field(json="from")


@dataclass(frozen=True)
class Permission5:
    value: Allowed
    from_: PermissionSource = _runtime.field(json="from")


@dataclass(frozen=True)
class Permission6:
    value: ToolCalls
    from_: PermissionSource = _runtime.field(json="from")


@dataclass(frozen=True)
class PermissionChange:
    set: Optional[PermissionsConfig] = _runtime.field(absent=None)
    dropped: Optional[List[PermissionKey]] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Permissions:
    issue_open: Permission
    pr_open: Permission
    issue_other_repositories: Permission2
    merge: Permission
    push: Permission3
    api_writes: Permission4
    daemon: Permission4
    admin: Permission4
    skip_queue: Permission4
    user_holds: Permission4
    notifications: Permission5
    decide: Permission5
    ci_approve: Permission4
    pr_review: Permission4
    triggers: Permission4
    skills: Permission4
    labels: Permission4
    read_any_space: Permission4
    control_any_space: Permission4
    agent_tool_calls: Permission6
    read_store: Permission4


@dataclass(frozen=True)
class PermissionsConfig:
    issue_open: Optional[Opening] = _runtime.field(absent=None)
    pr_open: Optional[Opening] = _runtime.field(absent=None)
    issue_other_repositories: Optional[OtherRepositories] = _runtime.field(absent=None)
    merge: Optional[Opening] = _runtime.field(absent=None)
    push: Optional[Pushes] = _runtime.field(absent=None)
    api_writes: Optional[Acting] = _runtime.field(absent=None)
    daemon: Optional[Acting] = _runtime.field(absent=None)
    admin: Optional[Acting] = _runtime.field(absent=None)
    skip_queue: Optional[Acting] = _runtime.field(absent=None)
    user_holds: Optional[Acting] = _runtime.field(absent=None)
    notifications: Optional[Allowed] = _runtime.field(absent=None)
    decide: Optional[Allowed] = _runtime.field(absent=None)
    ci_approve: Optional[Acting] = _runtime.field(absent=None)
    pr_review: Optional[Acting] = _runtime.field(absent=None)
    triggers: Optional[Acting] = _runtime.field(absent=None)
    skills: Optional[Acting] = _runtime.field(absent=None)
    labels: Optional[Acting] = _runtime.field(absent=None)
    read_any_space: Optional[Acting] = _runtime.field(absent=None)
    control_any_space: Optional[Acting] = _runtime.field(absent=None)
    agent_tool_calls: Optional[ToolCalls] = _runtime.field(absent=None)
    read_store: Optional[Acting] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Plan:
    machine: Optional[Machine]
    outputs: Dict[str, OutputTarget]
    caches: Dict[str, CachePlan]


@dataclass(frozen=True)
class PlanBlocker:
    blocker: RecordedBlocker
    step: Optional[StepRef]


@dataclass(frozen=True)
class PlanStep:
    name: str
    state: StepState
    key: Optional[str] = _runtime.field(absent=None)


@dataclass(frozen=True)
class PlannedDeletion:
    repository: str
    plan: DeletionPlan


@dataclass(frozen=True)
class PoolStatus:
    name: str
    scope: Scope
    capacity: int
    used: int
    available: int
    configuration_matches: bool
    resources: List[ResourceStatus]


@dataclass(frozen=True)
class PooledEntry:
    id: SpaceId
    number: SpaceNumber
    name: SpaceName
    repository: Optional[RepositoryOrigin] = _runtime.field(absent=None)
    task: Optional[SpaceTask] = _runtime.field(absent=None)
    blockers: Optional[List[RecordedBlocker]] = _runtime.field(absent=None)


@dataclass(frozen=True)
class PooledLaunch:
    space: PooledEntry
    placement: Optional[Unplaced] = _runtime.field(absent=None)
    warnings: Optional[List[str]] = _runtime.field(absent=None)


@dataclass(frozen=True)
class PortCatalog:
    workspace: Space
    start: int
    end: int
    on_conflict: ConflictPolicy
    configured: Dict[str, PortDefinition]


@dataclass(frozen=True)
class PortDefinition:
    requires_approval: bool
    approval_lifetime: Lifetime
    port: Optional[int]
    env: Optional[str]
    reason: Optional[str]
    on_conflict: Optional[ConflictPolicy]


@dataclass(frozen=True)
class PortOverview:
    workspace: Space
    reserved: List[PortReservation]


@dataclass(frozen=True)
class PortReservation:
    workspace_id: SpaceId
    name: str
    port: int
    env_var: str
    reason: Optional[str]


@dataclass(frozen=True)
class PortSpecification:
    env: str
    on_conflict: ConflictPolicy
    preferred: Optional[int]
    range: Tuple[int, int]


@dataclass(frozen=True)
class Post:
    id: int
    number: int
    created_at: UnixTime
    side: Optional[Side] = _runtime.field(absent=None)
    sender: Sender
    space: Optional[ThreadSpace] = _runtime.field(absent=None)
    text: str
    ui: Optional[Surface] = _runtime.field(absent=None)
    answer: Optional[Answer] = _runtime.field(absent=None)
    files: Optional[List[SentFile]] = _runtime.field(absent=None)
    references: Optional[List[Reference2]] = _runtime.field(absent=None)
    edits: Optional[List[EditDiff]] = _runtime.field(absent=None)
    in_chat: Optional[bool] = _runtime.field(absent=None)
    forwarded_to: Optional[Holder] = _runtime.field(absent=None)
    invited: Optional[List[Holder]] = _runtime.field(absent=None)
    alert: Optional[MarkedAlert] = _runtime.field(absent=None)


@dataclass(frozen=True)
class PostLine:
    from_: Party = _runtime.field(json="from")
    text: str


@dataclass(frozen=True)
class PrCommit:
    id: CommitId
    subject: str
    author: str


@dataclass(frozen=True)
class PrDetails:
    head: BranchName
    base: BranchName
    draft: bool
    merge_conflicts: Optional[bool]
    behind: Optional[int] = _runtime.field(absent=None)
    checks: List[CheckResult]
    commits: Optional[List[PrCommit]] = _runtime.field(absent=None)
    commit_limit: Optional[int] = _runtime.field(absent=None)
    waiting_runs: Optional[List[WaitingRun]] = _runtime.field(absent=None)
    review: Optional[ReviewState2]
    reviewers: Optional[List[str]] = _runtime.field(absent=None)
    auto_merge: Optional[AutoMerge]


@dataclass(frozen=True)
class PrLine:
    title: str
    state: PrState


@dataclass(frozen=True)
class PrState:
    state: Optional[ItemState] = _runtime.field(absent=None)
    draft: Optional[bool] = _runtime.field(absent=None)
    checks: Optional[Checks] = _runtime.field(absent=None)
    review: Optional[ReviewState2] = _runtime.field(absent=None)
    conflicts: Optional[bool] = _runtime.field(absent=None)
    error: Optional[str] = _runtime.field(absent=None)


@dataclass(frozen=True)
class PrSummary:
    head: BranchName
    base: BranchName
    draft: bool
    head_commit: Optional[CommitId] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Predicted:
    least: int
    from_: int = _runtime.field(json="from")


@dataclass(frozen=True)
class PreparationWaitBase:
    for_: Literal["base"] = _runtime.field(json="for")
    space: str


@dataclass(frozen=True)
class PreparationWaitBlockers:
    for_: Literal["blockers"] = _runtime.field(json="for")
    blocked_by: List[str]


@dataclass(frozen=True)
class PreparationWaitCopy:
    for_: Literal["copy"] = _runtime.field(json="for")
    space: str


@dataclass(frozen=True)
class PreparationWaitDisk:
    for_: Literal["disk"] = _runtime.field(json="for")


@dataclass(frozen=True)
class PreparationWaitStopped:
    for_: Literal["stopped"] = _runtime.field(json="for")


@dataclass(frozen=True)
class PresenceFailed:
    state: Literal["failed"]


@dataclass(frozen=True)
class PresenceMoving:
    state: Literal["moving"]
    phase: MovePhase


@dataclass(frozen=True)
class PresencePreparing:
    state: Literal["preparing"]


@dataclass(frozen=True)
class PresenceReady:
    state: Literal["ready"]


@dataclass(frozen=True)
class PresenceReconciling:
    state: Literal["reconciling"]


@dataclass(frozen=True)
class PresenceRemoving:
    state: Literal["removing"]


@dataclass(frozen=True)
class PresenceRestoring:
    state: Literal["restoring"]


@dataclass(frozen=True)
class PresenceStopping:
    state: Literal["stopping"]


@dataclass(frozen=True)
class PresenceUpdating:
    state: Literal["updating"]


@dataclass(frozen=True)
class PressureReadingCriticalLevel:
    signal: Literal["critical_level"]


@dataclass(frozen=True)
class PressureReadingFullStall:
    signal: Literal["full_stall"]
    of: Measured
    value: Percent
    threshold: int


@dataclass(frozen=True)
class PressureReadingInUse:
    signal: Literal["in_use"]
    of: Measured
    value: Percent
    threshold: int


@dataclass(frozen=True)
class Profile:
    requires_approval: bool
    approval_lifetime: Lifetime
    device: str
    runtime: str


@dataclass(frozen=True)
class Progress:
    status: Optional[str]
    steps: List[Step]
    current: Optional[StepNumber]
    blockers: Optional[List[RecordedBlocker]] = _runtime.field(absent=None)
    updated_at: UnixTime


@dataclass(frozen=True)
class Proposed:
    proposed: ApprovalRequest


@dataclass(frozen=True)
class ProposedAt:
    branch: Optional[BranchName]
    commit: CommitId


@dataclass(frozen=True)
class ProposedLabelChangeCreate:
    create: NewLabel


@dataclass(frozen=True)
class ProposedLabelChangeDelete:
    delete: DeletionPlan


@dataclass(frozen=True)
class ProposedLabelChangeEdit:
    edit: ProposedLabelChangeEditEdit


@dataclass(frozen=True)
class ProposedLabelChangeEditEdit:
    current: Identified
    edit: LabelEdit


@dataclass(frozen=True)
class Protection:
    cause: EndCause
    between_turns: Optional[bool] = _runtime.field(absent=None)


@dataclass(frozen=True)
class ProxyRetry:
    failure: TurnFailure
    attempt: int
    next_at: UnixTime


@dataclass(frozen=True)
class PublicationFailed:
    publication: Literal["failed"]
    error: str


@dataclass(frozen=True)
class PublicationPublished:
    publication: Literal["published"]
    url: str


@dataclass(frozen=True)
class PublicationSending:
    publication: Literal["sending"]
    url: str


@dataclass(frozen=True)
class PublishedPort:
    target: int
    published: int
    protocol: str


@dataclass(frozen=True)
class PullSpecification:
    pull: NewPull
    commit: CommitId
    branch: BranchName
    agent: Optional[Agent] = _runtime.field(absent=None)
    follow_up: Optional[Edit] = _runtime.field(absent=None)
    push: Optional[PushSpecification] = _runtime.field(absent=None)


@dataclass(frozen=True)
class PulledBranch:
    branch: BranchName
    repository_id: RepositoryId
    previous_commit: CommitId
    commit: CommitId
    updated: bool
    skipped: Optional[str] = _runtime.field(absent=None)


@dataclass(frozen=True)
class PushSpecification:
    remote: str
    url: Optional[str] = _runtime.field(absent=None)
    destination: str
    commit: Optional[CommitId] = _runtime.field(absent=None)
    replaces: Optional[str] = _runtime.field(absent=None)
    source: Optional[BranchName] = _runtime.field(absent=None)
    agent: Optional[Agent] = _runtime.field(absent=None)


@dataclass(frozen=True)
class PythonPath:
    path: str


@dataclass(frozen=True)
class QueueEntry:
    id: QueueEntryId
    kind: QueueKind
    repository_id: Optional[RepositoryId]
    name: SpaceName
    agent: Agent
    mode: Optional[str] = _runtime.field(absent=None)
    narrowing: Optional[PermissionsConfig] = _runtime.field(absent=None)
    issue_title: Optional[str]
    state: QueueState
    position: Optional[int]
    created_at: UnixTime
    space_id: Optional[SpaceId]
    execution: Optional[ExecutionId] = _runtime.field(absent=None)
    queued_by: Optional[SpaceId] = _runtime.field(absent=None)
    blockers: Optional[List[str]] = _runtime.field(absent=None)
    wait: Optional[EntryWait] = _runtime.field(absent=None)
    job: Optional[QueuedJob] = _runtime.field(absent=None)
    command: Optional[str] = _runtime.field(absent=None)
    estimate: Optional[Estimate] = _runtime.field(absent=None)
    rank: Optional[QueueRank] = _runtime.field(absent=None)
    error: Optional[str] = _runtime.field(absent=None)


@dataclass(frozen=True)
class QueueRank:
    priority: Priority
    priority_from: Optional[InheritedRank] = _runtime.field(absent=None)
    tier: Tier
    tier_from: Optional[InheritedRank] = _runtime.field(absent=None)
    shared_areas: Optional[List[SharedArea]] = _runtime.field(absent=None)
    last: Optional[Last] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Queued:
    queued: List[QueueEntry]
    commands: List[StoppedCommands]
    reopened: Optional[List[Reopened]] = _runtime.field(absent=None)
    continued: Optional[List[Agent2]] = _runtime.field(absent=None)
    elsewhere: Optional[List[QueuedElsewhere]] = _runtime.field(absent=None)
    pooled: Optional[List[SpaceName]] = _runtime.field(absent=None)
    skipped: Optional[List[Skipped2]] = _runtime.field(absent=None)
    failed: List[Failure]


@dataclass(frozen=True)
class Queued2:
    machine: MemberId
    name: str
    last_seen: Optional[UnixTime]
    expires_at: UnixTime


@dataclass(frozen=True)
class QueuedElsewhere:
    space: SpaceName
    machine: str
    queued: List[QueueEntry]


@dataclass(frozen=True)
class QueuedJob:
    job: WaitingJob
    run: JobRun
    space_ids: Optional[List[SpaceId]] = _runtime.field(absent=None)
    default_branch: Optional[bool] = _runtime.field(absent=None)
    lower_bound: Optional[int] = _runtime.field(absent=None)


@dataclass(frozen=True)
class QueuedLaunch:
    agent: Agent
    prompt: Optional[str]
    mode: Optional[str] = _runtime.field(absent=None)
    narrowing: Optional[PermissionsConfig] = _runtime.field(absent=None)
    model: Optional[ModelChoice] = _runtime.field(absent=None)
    args: Optional[List[str]] = _runtime.field(absent=None)
    fork: Optional[AgentSessionId] = _runtime.field(absent=None)
    issue: Optional[LaunchIssue] = _runtime.field(absent=None)
    run: Optional[ItemRef] = _runtime.field(absent=None)
    env: Optional[Dict[str, str]] = _runtime.field(absent=None)
    now: Optional[bool] = _runtime.field(absent=None)
    here: Optional[bool] = _runtime.field(absent=None)
    replace: Optional[bool] = _runtime.field(absent=None)
    source: Optional[LaunchSource] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Queues:
    disk: Optional[DiskStatus] = _runtime.field(absent=None)
    entries: List[MachineEntry]
    running: Optional[List[RunningBuild]] = _runtime.field(absent=None)
    unreachable: Optional[List[UnreachableQueue]] = _runtime.field(absent=None)
    hub_unreachable: Optional[str] = _runtime.field(absent=None)
    pooled: Optional[List[PooledEntry]] = _runtime.field(absent=None)


@dataclass(frozen=True)
class ReachedSpace:
    number: SpaceNumber
    id: SpaceId
    name: SpaceName
    worktree: bool


@dataclass(frozen=True)
class Reaction:
    content: str
    count: int
    reacted: bool


@dataclass(frozen=True)
class Reads:
    reader: Space2


@dataclass(frozen=True)
class Recipient:
    number: SpaceNumber
    id: SpaceId
    name: SpaceName


@dataclass(frozen=True)
class Record:
    agent: Agent
    cause: Optional[EndCause] = _runtime.field(absent=None)
    stage: Optional[Stage] = _runtime.field(absent=None)
    origin: Optional[Origin] = _runtime.field(absent=None)
    waiting: Optional[Identity] = _runtime.field(absent=None)
    session: Optional[AgentSessionId] = _runtime.field(absent=None)
    moved: Optional[bool] = _runtime.field(absent=None)
    copied: Optional[Copied] = _runtime.field(absent=None)
    converted: Optional[bool] = _runtime.field(absent=None)
    handoff: Optional[HandoffBrief] = _runtime.field(absent=None)
    turn: Optional[AgentState] = _runtime.field(absent=None)
    model: Optional[str] = _runtime.field(absent=None)
    effort: Optional[str] = _runtime.field(absent=None)
    mode: str
    narrowing: Optional[PermissionsConfig] = _runtime.field(absent=None)
    for_load: Optional[bool] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Record2:
    kind: str
    key: str
    record: Any


@dataclass(frozen=True)
class RecordedBlocker:
    kind: BlockerKind
    target: str
    name: str
    reason: str
    lookup_failed: Optional[str] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Recovery:
    plan: Plan
    cache_estimates: Dict[str, int]
    disks: List[Disk]


@dataclass(frozen=True)
class RefWorktree:
    branch: Optional[BranchName] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Reference:
    reference: str


@dataclass(frozen=True)
class Reference2Code:
    target: Literal["code"]
    id: int
    space: ThreadSpace
    commit: Optional[CommitId] = _runtime.field(absent=None)
    original: CodeAt
    snippet: Optional[str] = _runtime.field(absent=None)
    latest: CodeAt
    state: CodeState


@dataclass(frozen=True)
class Reference2Entities:
    target: Literal["entities"]
    written: str
    selector: Query
    entities: Optional[List[Mentioned]] = _runtime.field(absent=None)
    total: int


@dataclass(frozen=True)
class Refreshed:
    workspace: Space
    target: str
    from_: CommitId = _runtime.field(json="from")
    to: CommitId
    up_to_date: bool
    setup: bool


@dataclass(frozen=True)
class RefusedSpace:
    number: SpaceNumber
    id: SpaceId
    name: SpaceName
    worktree: bool
    error: str


@dataclass(frozen=True)
class Registered:
    registered: bool
    relation: Optional[Relation] = _runtime.field(absent=None)
    warnings: Optional[List[str]] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Registered2:
    origin: str
    agents: Optional[List[str]] = _runtime.field(absent=None)
    default_agent: Optional[str] = _runtime.field(absent=None)
    modes: Optional[List[Mode]] = _runtime.field(absent=None)
    demand: Optional[Demand] = _runtime.field(absent=None)
    seed_delay: Optional[SeedDelay] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Registration:
    urls: Optional[List[ItemRef]] = _runtime.field(absent=None)
    merged_head: Optional[CommitId] = _runtime.field(absent=None)
    head: Optional[CommitId]
    error: Optional[str]


@dataclass(frozen=True)
class RelationSummary:
    step: Kind
    total: int
    noted: Optional[int] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Released:
    released: bool


@dataclass(frozen=True)
class Releases:
    released: List[Held]


@dataclass(frozen=True)
class Reloaded:
    reloaded: bool


@dataclass(frozen=True)
class RemovalResult:
    removed: bool
    branch: Optional[BranchName]
    branch_deleted: bool
    branch_outcome: BranchOutcome
    hook_error: Optional[str]
    children: List[SpaceName]


@dataclass(frozen=True)
class Removals:
    removed: List[Removed]
    failed: List[Failure]


@dataclass(frozen=True)
class Removed:
    space: Optional[SpaceName] = _runtime.field(absent=None)
    removed: Optional[bool] = _runtime.field(absent=None)
    branch: Optional[BranchName] = _runtime.field(absent=None)
    branch_deleted: Optional[bool] = _runtime.field(absent=None)
    branch_outcome: Optional[BranchOutcome] = _runtime.field(absent=None)
    hook_error: Optional[str] = _runtime.field(absent=None)
    children: Optional[List[SpaceName]] = _runtime.field(absent=None)
    background: Optional[BackgroundRemoval] = _runtime.field(absent=None)
    holds: List[SpaceHold]
    disowned: Optional[bool] = _runtime.field(absent=None)


@dataclass(frozen=True)
class RemovedRepository:
    machine: Optional[str] = _runtime.field(absent=None)
    removed: bool
    repository_id: RepositoryId
    path: str
    workspaces_removed: int
    workspace_paths: Optional[List[str]] = _runtime.field(absent=None)


@dataclass(frozen=True)
class RemovedSpace:
    workspace_id: SpaceId
    repository_id: Optional[RepositoryId]
    name: SpaceName
    parent: SpaceRef
    links: SpaceLinks
    agents: Optional[List[StoppedAgent]] = _runtime.field(absent=None)
    last_sessions: Optional[List[LastSession]] = _runtime.field(absent=None)
    session_files: Optional[List[SessionFile]] = _runtime.field(absent=None)
    launch: Optional[KeptLaunch] = _runtime.field(absent=None)
    runs: Optional[List[KeptRun]] = _runtime.field(absent=None)
    progress: Optional[KeptProgress] = _runtime.field(absent=None)
    cause: EventCause
    removed_at: UnixTime
    expires_at: UnixTime
    mode: Optional[str] = _runtime.field(absent=None)
    narrowing: Optional[PermissionsConfig] = _runtime.field(absent=None)
    priority: Optional[Priority] = _runtime.field(absent=None)
    root_dir: Optional[str] = _runtime.field(absent=None)
    worktree: Optional[KeptWorktree] = _runtime.field(absent=None)
    preparing: Optional[KeptPreparation] = _runtime.field(absent=None)
    disposable: Optional[bool] = _runtime.field(absent=None)
    agent_started: Optional[bool] = _runtime.field(absent=None)
    worked_in: Optional[WorktreeId] = _runtime.field(absent=None)
    completed: Optional[bool] = _runtime.field(absent=None)
    held_worktrees: Optional[List[WorktreeId]] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Renamed:
    previous: str
    member: Member
    fetched_from: Optional[List[FetchedFrom]] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Reopened:
    machine: Optional[str] = _runtime.field(absent=None)
    space: Space2
    removed: RemovedSpace
    warnings: List[str]
    agents_saved: Optional[bool] = _runtime.field(absent=None)
    queued: Optional[Queued] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Reparented:
    space: SpaceRef
    from_: SpaceRef = _runtime.field(json="from")
    to: SpaceRef
    changed: bool


@dataclass(frozen=True)
class Report:
    dry_run: bool
    recovery: Optional[Recovery] = _runtime.field(absent=None)
    removed: List[str]
    removed_ids: List[SpaceId]
    retained: List[Retained]
    kept: List[Kept]
    caches: List[CacheCleanup]
    outputs: List[OutputCleanup]
    branches: List[KeptBranch]


@dataclass(frozen=True)
class ReportedSession:
    agent: Agent
    session: AgentSessionId
    execution: Optional[ExecutionId] = _runtime.field(absent=None)
    current: bool
    continued_from: Optional[HandedOverSession] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Repository:
    id: RepositoryId
    number: RepositoryNumber
    path: str
    source: str
    last_used: int
    name: Optional[str]
    workspaces_dir: str
    contribution: Optional[bool] = _runtime.field(absent=None)
    shared_url: Optional[str] = _runtime.field(absent=None)


@dataclass(frozen=True)
class RepositoryElsewhere:
    machine: str
    machine_id: str
    id: RepositoryId
    number: RepositoryNumber
    origin: Optional[str] = _runtime.field(absent=None)
    url: Optional[str] = _runtime.field(absent=None)
    name: str
    shared: Optional[bool] = _runtime.field(absent=None)


@dataclass(frozen=True)
class RepositoryLine:
    name: str
    spaces: int
    open_prs: Optional[int] = _runtime.field(absent=None)
    more_prs: Optional[bool] = _runtime.field(absent=None)


@dataclass(frozen=True)
class RepositoryOrigin:
    origin: Optional[str] = _runtime.field(absent=None)
    url: Optional[str] = _runtime.field(absent=None)
    name: str


@dataclass(frozen=True)
class RepositoryView:
    id: RepositoryId
    path: str


@dataclass(frozen=True)
class Reservation:
    holds: int
    reserves: int
    predicted_from: Optional[int] = _runtime.field(absent=None)


@dataclass(frozen=True)
class ResolutionAnswered:
    by: Sender
    by_space: Optional[SpaceId] = _runtime.field(absent=None)
    resolved_at: UnixTime
    outcome: Literal["answered"]


@dataclass(frozen=True)
class ResolutionClosed:
    by: Sender
    by_space: Optional[SpaceId] = _runtime.field(absent=None)
    resolved_at: UnixTime
    outcome: Literal["closed"]
    cause: CloseCause


@dataclass(frozen=True)
class ResolutionDeferred:
    by: Sender
    by_space: Optional[SpaceId] = _runtime.field(absent=None)
    resolved_at: UnixTime
    outcome: Literal["deferred"]
    issue: str


@dataclass(frozen=True)
class ResolutionDismissed:
    by: Sender
    by_space: Optional[SpaceId] = _runtime.field(absent=None)
    resolved_at: UnixTime
    outcome: Literal["dismissed"]
    login: str


@dataclass(frozen=True)
class ResolutionDone:
    by: Sender
    by_space: Optional[SpaceId] = _runtime.field(absent=None)
    resolved_at: UnixTime
    outcome: Literal["done"]


@dataclass(frozen=True)
class ResolutionDuplicate:
    by: Sender
    by_space: Optional[SpaceId] = _runtime.field(absent=None)
    resolved_at: UnixTime
    outcome: Literal["duplicate"]
    of: ItemNumber


@dataclass(frozen=True)
class ResolutionFalsePositive:
    by: Sender
    by_space: Optional[SpaceId] = _runtime.field(absent=None)
    resolved_at: UnixTime
    outcome: Literal["false-positive"]
    reason: str


@dataclass(frozen=True)
class ResolutionFixed:
    by: Sender
    by_space: Optional[SpaceId] = _runtime.field(absent=None)
    resolved_at: UnixTime
    outcome: Literal["fixed"]


@dataclass(frozen=True)
class ResolutionWithdrawn:
    by: Sender
    by_space: Optional[SpaceId] = _runtime.field(absent=None)
    resolved_at: UnixTime
    outcome: Literal["withdrawn"]
    reason: Optional[str] = _runtime.field(absent=None)


@dataclass(frozen=True)
class ResolutionWontFix:
    by: Sender
    by_space: Optional[SpaceId] = _runtime.field(absent=None)
    resolved_at: UnixTime
    outcome: Literal["wont-fix"]
    reason: str


@dataclass(frozen=True)
class ResourceConfig:
    requires_approval: bool
    approval_lifetime: Lifetime
    kind: ResourceKind
    repo: Optional[str] = _runtime.field(absent=None)
    capacity: int
    reason: Optional[str]


@dataclass(frozen=True)
class ResourceLease:
    repository: Optional[RepositoryView] = _runtime.field(absent=None)
    mode: LockMode
    id: str
    workspace_id: SpaceId
    scope: Scope
    pool: str
    name: str
    resource: str
    reason: Optional[str]
    created_at: UnixTime
    acquirer: Acquirer


@dataclass(frozen=True)
class ResourceSpecification:
    repository: Optional[RepositoryView] = _runtime.field(absent=None)
    definition: Definition
    member: str
    mode: LockMode


@dataclass(frozen=True)
class ResourceStatus:
    kind: ResourceKind
    readers: int
    writers: int
    read_available: bool
    write_available: bool
    name: str
    capacity: int
    used: int
    available: int


@dataclass(frozen=True)
class RestartSpace:
    space: SpaceName
    machine: Optional[str] = _runtime.field(absent=None)


@dataclass(frozen=True)
class RestartWaitLine:
    kind: Literal["line"]


@dataclass(frozen=True)
class RestartWaitProcesses:
    kind: Literal["processes"]
    issue: str


@dataclass(frozen=True)
class RestartWaitTurn:
    kind: Literal["turn"]


@dataclass(frozen=True)
class Restarted:
    restarted: List[RestartedAgent]
    pending: Optional[List[PendingAgent]] = _runtime.field(absent=None)
    failed: List[Failure]
    skipped: List[Skipped2]
    interrupted: Optional[bool] = _runtime.field(absent=None)


@dataclass(frozen=True)
class RestartedAgent:
    space: SpaceName
    agent: Optional[Agent]
    machine: Optional[str] = _runtime.field(absent=None)
    place: Optional[Origin] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Restorable:
    removed: List[RemovedSpace]


@dataclass(frozen=True)
class RestoredCheckpoint:
    workspace: Space
    checkpoint: Checkpoint
    replaced: Checkpoint


@dataclass(frozen=True)
class RestoredWorktree:
    worktree: WorktreeRef
    worker: Optional[Space2] = _runtime.field(absent=None)
    warnings: Optional[List[str]] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Resumable:
    spaces: List[ResumableSpace]


@dataclass(frozen=True)
class ResumableSpace:
    space: Space2
    saved: Optional[SavedSummary] = _runtime.field(absent=None)
    failed_launch: Optional[QueueEntry] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Retained:
    space: SpaceName
    error: str


@dataclass(frozen=True)
class Revert:
    kind: ItemKind
    number: int
    url: ItemRef
    title: str
    state: ItemState
    labels: List[str]
    assignees: List[str]
    milestone: Optional[str]
    pr: Optional[PrSummary] = _runtime.field(absent=None)
    created: bool
    linked: bool
    warnings: Optional[List[str]] = _runtime.field(absent=None)
    blockers: Optional[List[IssueBlocker]] = _runtime.field(absent=None)
    workspace: Optional[Space] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Review:
    id: int
    number: int
    workspace_id: SpaceId
    workspace: SpaceName
    workspace_number: Optional[SpaceNumber] = _runtime.field(absent=None)
    target: ReviewTarget
    author: Author
    state: ReviewState
    head: Optional[CommitId] = _runtime.field(absent=None)
    base: Optional[CommitId] = _runtime.field(absent=None)
    created_at: UnixTime
    ended_at: Optional[UnixTime] = _runtime.field(absent=None)
    summary: Optional[str] = _runtime.field(absent=None)
    verdict: Optional[Verdict] = _runtime.field(absent=None)
    threads: Optional[List[Thread]] = _runtime.field(absent=None)
    reopened: Optional[List[Thread]] = _runtime.field(absent=None)
    published: Optional[Publication] = _runtime.field(absent=None)
    influences: Optional[List[Influence]] = _runtime.field(absent=None)
    outdated: Optional[bool] = _runtime.field(absent=None)
    part: Optional[CommitPart] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Review2:
    author: str
    state: SubmittedReviewState
    submitted_at: str
    commit: Optional[CommitId] = _runtime.field(absent=None)
    body: str
    comments: Optional[List[ReviewComment]] = _runtime.field(absent=None)


@dataclass(frozen=True)
class ReviewComment:
    id: int
    post: Optional[int] = _runtime.field(absent=None)
    thread: int
    author: str
    created_at: str
    path: str
    line: Optional[int]
    body: str
    resolved: Optional[bool]
    resolver: Optional[str] = _runtime.field(absent=None)
    reactions: Optional[List[Reaction]] = _runtime.field(absent=None)


@dataclass(frozen=True)
class ReviewEvent:
    kind: Optional[ItemKind]
    url: Optional[str]


@dataclass(frozen=True)
class ReviewLine:
    workspace: SpaceName
    status: str


@dataclass(frozen=True)
class ReviewMark:
    kind: Optional[ItemKind]
    url: Optional[ItemRef]
    created_at: UnixTime
    warnings: Optional[List[str]] = _runtime.field(absent=None)


@dataclass(frozen=True)
class ReviewStatus:
    id: int
    number: int
    state: ReviewState
    status: str
    unresolved: int
    reviewer: Optional[ThreadSpace] = _runtime.field(absent=None)


@dataclass(frozen=True)
class ReviewTargetPr:
    kind: Literal["pr"]
    url: ItemRef
    head: BranchName
    base: BranchName
    publish: bool


@dataclass(frozen=True)
class ReviewTargetWorkspace:
    kind: Literal["workspace"]


@dataclass(frozen=True)
class Reviewer:
    name: str
    display_name: str
    team: bool


@dataclass(frozen=True)
class Revoked:
    member: Member
    fetched: Optional[List[Fetched]] = _runtime.field(absent=None)


@dataclass(frozen=True)
class RevokedDevices:
    client: Optional[Client] = _runtime.field(absent=None)
    devices: List[Device]


@dataclass(frozen=True)
class RevokedMember:
    id: MemberId
    number: MemberNumber
    name: str
    version: Optional[str]
    joined_at: UnixTime
    last_seen: Optional[UnixTime]
    connected: bool
    restarting_until: Optional[UnixTime] = _runtime.field(absent=None)
    hub: bool
    availability: Optional[Classified] = _runtime.field(absent=None)
    capacity: Optional[Capacity] = _runtime.field(absent=None)
    speeds: Optional[Dict[str, int]] = _runtime.field(absent=None)
    exclusive: Optional[Exclusive] = _runtime.field(absent=None)
    unreported: Optional[Unreported] = _runtime.field(absent=None)
    revoked_at: UnixTime


@dataclass(frozen=True)
class Rollout:
    target: str
    schema: Optional[int] = _runtime.field(absent=None)
    started_at: UnixTime
    machines: List[MachineStage]
    end: Optional[StageEnd] = _runtime.field(absent=None)


@dataclass(frozen=True)
class RouteCommand:
    command: List[str]


@dataclass(frozen=True)
class RouteUrl:
    url: HubUrl


@dataclass(frozen=True)
class Run:
    url: str
    branch: Optional[str] = _runtime.field(absent=None)
    workflow: Optional[str] = _runtime.field(absent=None)
    commit: Optional[CommitId] = _runtime.field(absent=None)
    pull: Optional[int] = _runtime.field(absent=None)
    state: JobState
    result: Optional[CheckState] = _runtime.field(absent=None)


@dataclass(frozen=True)
class RunActed:
    url: str
    action: CiAction
    jobs: List[str]


@dataclass(frozen=True)
class RunJob:
    id: int
    name: str
    state: JobState
    result: Optional[CheckState] = _runtime.field(absent=None)
    url: Optional[str] = _runtime.field(absent=None)
    started_at: Optional[str] = _runtime.field(absent=None)
    finished_at: Optional[str] = _runtime.field(absent=None)


@dataclass(frozen=True)
class RunLine:
    workflow: Optional[str] = _runtime.field(absent=None)
    state: RunState
    failed_jobs: Optional[List[str]] = _runtime.field(absent=None)


@dataclass(frozen=True)
class RunView:
    url: str
    branch: Optional[str] = _runtime.field(absent=None)
    workflow: Optional[str] = _runtime.field(absent=None)
    commit: Optional[CommitId] = _runtime.field(absent=None)
    pull: Optional[int] = _runtime.field(absent=None)
    state: JobState
    result: Optional[CheckState] = _runtime.field(absent=None)
    jobs: List[RunJob]
    logs: Optional[List[CheckLog]] = _runtime.field(absent=None)
    errors: Optional[List[str]] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Running:
    running: bool
    stopped_work: Optional[bool] = _runtime.field(absent=None)
    stopped_spaces: Optional[List[SpaceNumber]] = _runtime.field(absent=None)
    waited_for: Optional[List[Work2]] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Running2:
    workspace_id: SpaceId
    workspace: SpaceName
    execution_id: ExecutionId
    started_at: UnixTime
    has_run: bool
    kind: Kind3
    url: Optional[str] = _runtime.field(absent=None)
    viewer: Optional[Viewer] = _runtime.field(absent=None)
    id: str
    name: str
    preset: Optional[Preset] = _runtime.field(absent=None)
    open: Optional[List[str]] = _runtime.field(absent=None)
    scheme: Optional[Scheme] = _runtime.field(absent=None)
    viewer_command: Optional[List[str]] = _runtime.field(absent=None)
    environment: Optional[Dict[str, str]] = _runtime.field(absent=None)
    host: HostName
    group: Optional[str] = _runtime.field(absent=None)
    place: Optional[str] = _runtime.field(absent=None)
    data: Optional[Dict[str, str]] = _runtime.field(absent=None)
    owned: Optional[bool] = _runtime.field(absent=None)
    instance: Optional[str] = _runtime.field(absent=None)
    nested: Optional[Origin] = _runtime.field(absent=None)
    machine: Optional[Machine] = _runtime.field(absent=None)


@dataclass(frozen=True)
class RunningBuild:
    kind: QueueKind
    repository_id: RepositoryId
    space_id: SpaceId
    name: SpaceName
    runs: Optional[str]
    reservation: Reservation
    elsewhere: Optional[bool] = _runtime.field(absent=None)
    repository: Optional[RepositoryOrigin] = _runtime.field(absent=None)


@dataclass(frozen=True)
class RunningJob:
    name: SpaceName
    job: Optional[QueuedJob] = _runtime.field(absent=None)
    usage: Optional[WorkspaceUsage] = _runtime.field(absent=None)


@dataclass(frozen=True)
class RunsApproved:
    approved: List[str]


@dataclass(frozen=True)
class Runtime:
    identifier: str
    name: str
    isAvailable: bool
    version: Optional[str] = _runtime.field(absent=None)


@dataclass(frozen=True)
class SavedSummary:
    space: SpaceId
    agents: List[Optional[Agent]]
    commands: int
    unfinished: bool
    restorable: bool


@dataclass(frozen=True)
class Screen:
    name: str
    screen: str


@dataclass(frozen=True)
class SecretCatalog:
    secrets: List[CatalogSecret]


@dataclass(frozen=True)
class SecretGrant:
    name: str
    approval: SecretApproval


@dataclass(frozen=True)
class SecretSpecification:
    value: Value
    tools: List[str]


@dataclass(frozen=True)
class SectionSummary:
    section: Section
    summary: Summary


@dataclass(frozen=True)
class SelectedMachine:
    name: str
    location: Location
    online: bool


@dataclass(frozen=True)
class Sent:
    sent: bool


@dataclass(frozen=True)
class Sent2:
    alerts: Optional[List[int]] = _runtime.field(absent=None)
    user: Optional[bool] = _runtime.field(absent=None)
    passed_up: Optional[bool] = _runtime.field(absent=None)
    now: List[ReachedSpace]
    on_start: List[ReachedSpace]
    without_agent: Optional[List[ReachedSpace]] = _runtime.field(absent=None)
    refused: Optional[List[RefusedSpace]] = _runtime.field(absent=None)


@dataclass(frozen=True)
class SentFileMachine:
    id: int
    space: SpaceId
    name: str
    title: Optional[str] = _runtime.field(absent=None)
    machine: str


@dataclass(frozen=True)
class SentFilePath:
    id: int
    space: SpaceId
    name: str
    title: Optional[str] = _runtime.field(absent=None)
    path: str


@dataclass(frozen=True)
class SessionCopy:
    agent: Agent
    session: AgentSessionId
    integration: IntegrationKind
    file: str
    transcript: Optional[bool] = _runtime.field(absent=None)


@dataclass(frozen=True)
class SessionEnd:
    signal: EndingSignal
    reached: SignalTarget


@dataclass(frozen=True)
class SessionFile:
    agent: Agent
    session: AgentSessionId
    path: str
    size: int


@dataclass(frozen=True)
class SessionView:
    section: Section
    agent: Optional[Agent] = _runtime.field(absent=None)
    mode: Optional[str] = _runtime.field(absent=None)
    turn: Optional[AgentState] = _runtime.field(absent=None)
    prompt_cache_expires_at: Optional[UnixTime] = _runtime.field(absent=None)
    sleep: Optional[Sleep] = _runtime.field(absent=None)
    wake_at: Optional[UnixTime] = _runtime.field(absent=None)
    asleep: Optional[Asleep] = _runtime.field(absent=None)
    restart: Optional[AgentRestart] = _runtime.field(absent=None)
    queued: Optional[QueueEntry] = _runtime.field(absent=None)
    turn_retry: Optional[TurnRetry] = _runtime.field(absent=None)
    proxy_retry: Optional[ProxyRetry] = _runtime.field(absent=None)
    sessions: SpaceSessions
    places: List[Origin]
    terminal_sessions: List[TerminalSession]
    terminal_sessions_error: Optional[str] = _runtime.field(absent=None)
    transcripts: List[Transcript]
    transcripts_error: Optional[str] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Sessions:
    machine: Optional[str] = _runtime.field(absent=None)
    agents: Optional[List[StoppedAgent]] = _runtime.field(absent=None)
    last_sessions: Optional[List[LastSession]] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Sessions2:
    agent: Optional[Agent] = _runtime.field(absent=None)
    mode: Optional[str] = _runtime.field(absent=None)
    turn: Optional[AgentState] = _runtime.field(absent=None)
    prompt_cache_expires_at: Optional[UnixTime] = _runtime.field(absent=None)
    sleep: Optional[Sleep] = _runtime.field(absent=None)
    wake_at: Optional[UnixTime] = _runtime.field(absent=None)
    asleep: Optional[Asleep] = _runtime.field(absent=None)
    restart: Optional[AgentRestart] = _runtime.field(absent=None)
    queued: Optional[QueueEntry] = _runtime.field(absent=None)
    turn_retry: Optional[TurnRetry] = _runtime.field(absent=None)
    proxy_retry: Optional[ProxyRetry] = _runtime.field(absent=None)
    sessions: SpaceSessions


@dataclass(frozen=True)
class SettlingDeferred:
    post: int
    outcome: Literal["deferred"]
    issue: str


@dataclass(frozen=True)
class SettlingFalsePositive:
    post: int
    outcome: Literal["false-positive"]
    reason: str


@dataclass(frozen=True)
class SettlingWithdrawn:
    post: int
    outcome: Literal["withdrawn"]
    reason: Optional[str] = _runtime.field(absent=None)


@dataclass(frozen=True)
class SettlingWontFix:
    post: int
    outcome: Literal["wont-fix"]
    reason: str


@dataclass(frozen=True)
class SetupFinished:
    state: Literal["finished"]


@dataclass(frozen=True)
class SetupRunning:
    state: Literal["running"]


@dataclass(frozen=True)
class SetupSkipped:
    state: Literal["skipped"]


@dataclass(frozen=True)
class SetupWaiting:
    state: Literal["waiting"]
    waits: PreparationWait


@dataclass(frozen=True)
class SharedArea:
    area: str
    spaces: List[str]


@dataclass(frozen=True)
class ShoalEvent:
    id: int
    created_at: UnixTime
    kind: ShoalEventKind
    version: Optional[str] = _runtime.field(absent=None)
    error: Optional[str] = _runtime.field(absent=None)
    removed: Optional[List[SpaceName]] = _runtime.field(absent=None)


@dataclass(frozen=True)
class ShownItem:
    url: ItemRef
    kind: ItemKind
    number: Optional[int] = _runtime.field(absent=None)
    title: Optional[str] = _runtime.field(absent=None)
    state: Optional[ItemState] = _runtime.field(absent=None)
    author: Optional[str] = _runtime.field(absent=None)
    created_at: Optional[str] = _runtime.field(absent=None)
    labels: Optional[List[str]] = _runtime.field(absent=None)
    assignees: List[str] = _runtime.field(absent=[])
    milestone: Optional[str] = _runtime.field(absent=None)
    body: Optional[str] = _runtime.field(absent=None)
    pr: Optional[PrDetails] = _runtime.field(absent=None)
    comments: Optional[List[Comment]] = _runtime.field(absent=None)
    reviews: Optional[List[Review2]] = _runtime.field(absent=None)
    reactions: Optional[List[Reaction]] = _runtime.field(absent=None)
    dependencies: Optional[IssueDependencies] = _runtime.field(absent=None)
    check_logs: Optional[List[CheckLog]] = _runtime.field(absent=None)
    errors: Optional[List[str]] = _runtime.field(absent=None)
    relations: Optional[List[Relation]] = _runtime.field(absent=None)
    workers: Optional[List[Worker]] = _runtime.field(absent=None)


@dataclass(frozen=True)
class ShownReview:
    kind: str
    id: int
    number: int
    workspace_id: SpaceId
    workspace: SpaceName
    workspace_number: Optional[SpaceNumber] = _runtime.field(absent=None)
    target: ReviewTarget
    author: Author
    state: ReviewState
    head: Optional[CommitId] = _runtime.field(absent=None)
    base: Optional[CommitId] = _runtime.field(absent=None)
    created_at: UnixTime
    ended_at: Optional[UnixTime] = _runtime.field(absent=None)
    summary: Optional[str] = _runtime.field(absent=None)
    verdict: Optional[Verdict] = _runtime.field(absent=None)
    threads: Optional[List[Thread]] = _runtime.field(absent=None)
    reopened: Optional[List[Thread]] = _runtime.field(absent=None)
    published: Optional[Publication] = _runtime.field(absent=None)
    influences: Optional[List[Influence]] = _runtime.field(absent=None)
    outdated: Optional[bool] = _runtime.field(absent=None)
    part: Optional[CommitPart] = _runtime.field(absent=None)


@dataclass(frozen=True)
class ShownRunErrors:
    kind: LinkKind
    relations: Optional[List[Relation]] = _runtime.field(absent=None)
    url: str
    errors: List[str]


@dataclass(frozen=True)
class ShownRunState:
    kind: LinkKind
    relations: Optional[List[Relation]] = _runtime.field(absent=None)
    url: str
    branch: Optional[str] = _runtime.field(absent=None)
    workflow: Optional[str] = _runtime.field(absent=None)
    commit: Optional[CommitId] = _runtime.field(absent=None)
    pull: Optional[int] = _runtime.field(absent=None)
    state: JobState
    result: Optional[CheckState] = _runtime.field(absent=None)
    jobs: List[RunJob]
    logs: Optional[List[CheckLog]] = _runtime.field(absent=None)
    errors: Optional[List[str]] = _runtime.field(absent=None)


@dataclass(frozen=True)
class SimConfig:
    max_booted: int
    max_devices: int
    idle_seconds: int
    allow_any: bool
    default: Optional[str]
    profiles: Dict[str, Profile]


@dataclass(frozen=True)
class SimRequest:
    request_id: str
    clean: bool
    name: str
    profile: Optional[str]
    device: Optional[str]
    runtime: Optional[str]
    reason: Optional[str]
    queue: bool


@dataclass(frozen=True)
class Simulator:
    id: str
    udid: Optional[str]
    device: str
    runtime: str
    workspace_id: Optional[SpaceId]
    last_workspace_id: Optional[SpaceId]
    lease_name: Optional[str]
    reason: Optional[str]
    state: SimulatorState
    last_used: UnixTime
    error: Optional[str]
    installed_apps: Optional[int]
    acquirer: Acquirer


@dataclass(frozen=True)
class SimulatorCatalog:
    device_types: List[DeviceType]
    runtimes: List[Runtime]
    policy: SimConfig
    preferred: List[str]
    inventory_error: Optional[str] = _runtime.field(absent=None)


@dataclass(frozen=True)
class SimulatorEvent:
    name: str
    udid: Optional[str]
    device: str
    runtime: str


@dataclass(frozen=True)
class SimulatorOverview:
    simulators: List[Simulator]


@dataclass(frozen=True)
class SimulatorSpecification:
    clean: bool
    profile: Profile


@dataclass(frozen=True)
class Skill:
    name: str
    skill: str


@dataclass(frozen=True)
class SkillChanged:
    source: str
    name: str
    change: SkillChangeKind
    commit: Optional[str] = _runtime.field(absent=None)
    adopted: Optional[List[str]] = _runtime.field(absent=None)


@dataclass(frozen=True)
class SkillListing:
    sources: List[SourceStatus]
    skills: List[SkillStatus]


@dataclass(frozen=True)
class SkillOriginClash:
    kind: Literal["clash"]
    sources: List[str]
    built_in: bool


@dataclass(frozen=True)
class SkillOriginKeptFromUnreadableSource:
    kind: Literal["kept_from_unreadable_source"]


@dataclass(frozen=True)
class SkillOriginLocal:
    kind: Literal["local"]


@dataclass(frozen=True)
class SkillOriginShoal:
    kind: Literal["shoal"]


@dataclass(frozen=True)
class SkillOriginSource:
    kind: Literal["source"]
    source: str


@dataclass(frozen=True)
class SkillStatus:
    name: str
    origin: SkillOrigin
    tools: List[str]


@dataclass(frozen=True)
class Skipped:
    name: str
    why: SkippedBy


@dataclass(frozen=True)
class Skipped2:
    space: SpaceName
    agent: Optional[Agent]
    machine: Optional[str] = _runtime.field(absent=None)
    reason: str


@dataclass(frozen=True)
class Slept:
    space: SpaceName
    number: SpaceNumber
    sleep: Optional[Sleep]
    wake_at: Optional[UnixTime] = _runtime.field(absent=None)
    idle_wake_minutes: Optional[int]


@dataclass(frozen=True)
class SliceMemoryCap:
    bytes: Optional[int]


@dataclass(frozen=True)
class SlowStep:
    kind: Kind2
    source: str
    ms: float


@dataclass(frozen=True)
class SlowUnit:
    ended: UnixTime
    kind: UnitKind
    subject: str
    space: Optional[SpaceId] = _runtime.field(absent=None)
    total_ms: float
    kinds: List[KindTime]
    steps: List[SlowStep]


@dataclass(frozen=True)
class SourceStatus:
    name: str
    location: str
    kinds: List[ContentKind]
    last_fetch: Optional[UnixTime] = _runtime.field(absent=None)
    error: Optional[str] = _runtime.field(absent=None)
    instructions: Optional[InstructionsStatus] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Space2At:
    id: SpaceId
    number: SpaceNumber
    name: SpaceName
    mode: Optional[str] = _runtime.field(absent=None)
    narrowing: Optional[PermissionsConfig] = _runtime.field(absent=None)
    links: SpaceLinks
    review: Optional[List[ReviewMark]] = _runtime.field(absent=None)
    holds: Optional[List[SpaceHold]] = _runtime.field(absent=None)
    agent_state: Optional[AgentStatus] = _runtime.field(absent=None)
    coordinator_state: Optional[AgentState] = _runtime.field(absent=None)
    agent: Optional[Agent] = _runtime.field(absent=None)
    progress: Optional[Progress] = _runtime.field(absent=None)
    sleep: Optional[Sleep] = _runtime.field(absent=None)
    wake_at: Optional[UnixTime] = _runtime.field(absent=None)
    asleep: Optional[Asleep] = _runtime.field(absent=None)
    restart: Optional[AgentRestart] = _runtime.field(absent=None)
    completion: Optional[Completion] = _runtime.field(absent=None)
    disposable: bool
    hidden: Optional[bool] = _runtime.field(absent=None)
    started_at: UnixTime
    tmp_dir: Optional[str] = _runtime.field(absent=None)
    parent: Optional[SpaceRef]
    children: Optional[List[SpaceRef]] = _runtime.field(absent=None)
    accesses: Optional[List[WorktreeAccess]] = _runtime.field(absent=None)
    workdir: Workdir
    space_state: SpaceState
    usage: Optional[WorkspaceUsage] = _runtime.field(absent=None)
    job: Optional[QueuedJob] = _runtime.field(absent=None)
    task: Optional[SpaceTask] = _runtime.field(absent=None)
    repository_id: RepositoryId
    worktree_id: WorktreeId
    worktree_number: WorktreeNumber
    path: str
    copied_from: Optional[CopiedFrom] = _runtime.field(absent=None)
    state: WorkspaceState
    error: Optional[str]
    checkout: Checkout
    latest_review: Optional[ReviewStatus] = _runtime.field(absent=None)
    setup_skipped: bool
    preparation_waits: Optional[PreparationWait] = _runtime.field(absent=None)
    base_worktree: Optional[WrittenWorktree] = _runtime.field(absent=None)
    builds_on: Optional[int] = _runtime.field(absent=None)
    stacked_worktrees: Optional[List[WrittenWorktree]] = _runtime.field(absent=None)
    at: StartingCommit


@dataclass(frozen=True)
class Space2Branch:
    id: SpaceId
    number: SpaceNumber
    name: SpaceName
    mode: Optional[str] = _runtime.field(absent=None)
    narrowing: Optional[PermissionsConfig] = _runtime.field(absent=None)
    links: SpaceLinks
    review: Optional[List[ReviewMark]] = _runtime.field(absent=None)
    holds: Optional[List[SpaceHold]] = _runtime.field(absent=None)
    agent_state: Optional[AgentStatus] = _runtime.field(absent=None)
    coordinator_state: Optional[AgentState] = _runtime.field(absent=None)
    agent: Optional[Agent] = _runtime.field(absent=None)
    progress: Optional[Progress] = _runtime.field(absent=None)
    sleep: Optional[Sleep] = _runtime.field(absent=None)
    wake_at: Optional[UnixTime] = _runtime.field(absent=None)
    asleep: Optional[Asleep] = _runtime.field(absent=None)
    restart: Optional[AgentRestart] = _runtime.field(absent=None)
    completion: Optional[Completion] = _runtime.field(absent=None)
    disposable: bool
    hidden: Optional[bool] = _runtime.field(absent=None)
    started_at: UnixTime
    tmp_dir: Optional[str] = _runtime.field(absent=None)
    parent: Optional[SpaceRef]
    children: Optional[List[SpaceRef]] = _runtime.field(absent=None)
    accesses: Optional[List[WorktreeAccess]] = _runtime.field(absent=None)
    workdir: Workdir
    space_state: SpaceState
    usage: Optional[WorkspaceUsage] = _runtime.field(absent=None)
    job: Optional[QueuedJob] = _runtime.field(absent=None)
    task: Optional[SpaceTask] = _runtime.field(absent=None)
    repository_id: RepositoryId
    worktree_id: WorktreeId
    worktree_number: WorktreeNumber
    path: str
    copied_from: Optional[CopiedFrom] = _runtime.field(absent=None)
    state: WorkspaceState
    error: Optional[str]
    checkout: Checkout
    latest_review: Optional[ReviewStatus] = _runtime.field(absent=None)
    setup_skipped: bool
    preparation_waits: Optional[PreparationWait] = _runtime.field(absent=None)
    base_worktree: Optional[WrittenWorktree] = _runtime.field(absent=None)
    builds_on: Optional[int] = _runtime.field(absent=None)
    stacked_worktrees: Optional[List[WrittenWorktree]] = _runtime.field(absent=None)
    branch: BranchName


@dataclass(frozen=True)
class Space2Variant3:
    id: SpaceId
    number: SpaceNumber
    name: SpaceName
    mode: Optional[str] = _runtime.field(absent=None)
    narrowing: Optional[PermissionsConfig] = _runtime.field(absent=None)
    links: SpaceLinks
    review: Optional[List[ReviewMark]] = _runtime.field(absent=None)
    holds: Optional[List[SpaceHold]] = _runtime.field(absent=None)
    agent_state: Optional[AgentStatus] = _runtime.field(absent=None)
    coordinator_state: Optional[AgentState] = _runtime.field(absent=None)
    agent: Optional[Agent] = _runtime.field(absent=None)
    progress: Optional[Progress] = _runtime.field(absent=None)
    sleep: Optional[Sleep] = _runtime.field(absent=None)
    wake_at: Optional[UnixTime] = _runtime.field(absent=None)
    asleep: Optional[Asleep] = _runtime.field(absent=None)
    restart: Optional[AgentRestart] = _runtime.field(absent=None)
    completion: Optional[Completion] = _runtime.field(absent=None)
    disposable: bool
    hidden: Optional[bool] = _runtime.field(absent=None)
    started_at: UnixTime
    tmp_dir: Optional[str] = _runtime.field(absent=None)
    parent: Optional[SpaceRef]
    children: Optional[List[SpaceRef]] = _runtime.field(absent=None)
    accesses: Optional[List[WorktreeAccess]] = _runtime.field(absent=None)
    workdir: Workdir
    space_state: SpaceState
    usage: Optional[WorkspaceUsage] = _runtime.field(absent=None)
    job: Optional[QueuedJob] = _runtime.field(absent=None)
    task: Optional[SpaceTask] = _runtime.field(absent=None)
    repository_id: Optional[RepositoryId]


@dataclass(frozen=True)
class SpaceAt:
    id: SpaceId
    number: SpaceNumber
    name: SpaceName
    mode: Optional[str] = _runtime.field(absent=None)
    narrowing: Optional[PermissionsConfig] = _runtime.field(absent=None)
    links: SpaceLinks
    review: Optional[List[ReviewMark]] = _runtime.field(absent=None)
    holds: Optional[List[SpaceHold]] = _runtime.field(absent=None)
    agent_state: Optional[AgentStatus] = _runtime.field(absent=None)
    coordinator_state: Optional[AgentState] = _runtime.field(absent=None)
    agent: Optional[Agent] = _runtime.field(absent=None)
    progress: Optional[Progress] = _runtime.field(absent=None)
    sleep: Optional[Sleep] = _runtime.field(absent=None)
    wake_at: Optional[UnixTime] = _runtime.field(absent=None)
    asleep: Optional[Asleep] = _runtime.field(absent=None)
    restart: Optional[AgentRestart] = _runtime.field(absent=None)
    completion: Optional[Completion] = _runtime.field(absent=None)
    disposable: bool
    hidden: Optional[bool] = _runtime.field(absent=None)
    started_at: UnixTime
    tmp_dir: Optional[str] = _runtime.field(absent=None)
    parent: Optional[SpaceRef]
    children: Optional[List[SpaceRef]] = _runtime.field(absent=None)
    accesses: Optional[List[WorktreeAccess]] = _runtime.field(absent=None)
    workdir: Workdir
    space_state: SpaceState
    usage: Optional[WorkspaceUsage] = _runtime.field(absent=None)
    job: Optional[QueuedJob] = _runtime.field(absent=None)
    repository_id: RepositoryId
    worktree_id: WorktreeId
    worktree_number: WorktreeNumber
    path: str
    copied_from: Optional[CopiedFrom] = _runtime.field(absent=None)
    state: WorkspaceState
    error: Optional[str]
    checkout: Checkout
    latest_review: Optional[ReviewStatus] = _runtime.field(absent=None)
    setup_skipped: bool
    preparation_waits: Optional[PreparationWait] = _runtime.field(absent=None)
    base_worktree: Optional[WrittenWorktree] = _runtime.field(absent=None)
    builds_on: Optional[int] = _runtime.field(absent=None)
    stacked_worktrees: Optional[List[WrittenWorktree]] = _runtime.field(absent=None)
    at: StartingCommit


@dataclass(frozen=True)
class SpaceBranch:
    id: SpaceId
    number: SpaceNumber
    name: SpaceName
    mode: Optional[str] = _runtime.field(absent=None)
    narrowing: Optional[PermissionsConfig] = _runtime.field(absent=None)
    links: SpaceLinks
    review: Optional[List[ReviewMark]] = _runtime.field(absent=None)
    holds: Optional[List[SpaceHold]] = _runtime.field(absent=None)
    agent_state: Optional[AgentStatus] = _runtime.field(absent=None)
    coordinator_state: Optional[AgentState] = _runtime.field(absent=None)
    agent: Optional[Agent] = _runtime.field(absent=None)
    progress: Optional[Progress] = _runtime.field(absent=None)
    sleep: Optional[Sleep] = _runtime.field(absent=None)
    wake_at: Optional[UnixTime] = _runtime.field(absent=None)
    asleep: Optional[Asleep] = _runtime.field(absent=None)
    restart: Optional[AgentRestart] = _runtime.field(absent=None)
    completion: Optional[Completion] = _runtime.field(absent=None)
    disposable: bool
    hidden: Optional[bool] = _runtime.field(absent=None)
    started_at: UnixTime
    tmp_dir: Optional[str] = _runtime.field(absent=None)
    parent: Optional[SpaceRef]
    children: Optional[List[SpaceRef]] = _runtime.field(absent=None)
    accesses: Optional[List[WorktreeAccess]] = _runtime.field(absent=None)
    workdir: Workdir
    space_state: SpaceState
    usage: Optional[WorkspaceUsage] = _runtime.field(absent=None)
    job: Optional[QueuedJob] = _runtime.field(absent=None)
    repository_id: RepositoryId
    worktree_id: WorktreeId
    worktree_number: WorktreeNumber
    path: str
    copied_from: Optional[CopiedFrom] = _runtime.field(absent=None)
    state: WorkspaceState
    error: Optional[str]
    checkout: Checkout
    latest_review: Optional[ReviewStatus] = _runtime.field(absent=None)
    setup_skipped: bool
    preparation_waits: Optional[PreparationWait] = _runtime.field(absent=None)
    base_worktree: Optional[WrittenWorktree] = _runtime.field(absent=None)
    builds_on: Optional[int] = _runtime.field(absent=None)
    stacked_worktrees: Optional[List[WrittenWorktree]] = _runtime.field(absent=None)
    branch: BranchName


@dataclass(frozen=True)
class SpaceEdit:
    id: SpaceId
    number: SpaceNumber
    name: SpaceName
    previous_name: Optional[SpaceName] = _runtime.field(absent=None)
    priority: Optional[Priority] = _runtime.field(absent=None)


@dataclass(frozen=True)
class SpaceEdits:
    set: List[SpaceEdit]
    failed: List[Failure]


@dataclass(frozen=True)
class SpaceFields:
    parent: Optional[SpaceRef] = _runtime.field(absent=None)
    reads: Optional[List[WorktreeAccess]] = _runtime.field(absent=None)
    disposable: Optional[bool] = _runtime.field(absent=None)
    worktree: Optional[WorktreeFields] = _runtime.field(absent=None)


@dataclass(frozen=True)
class SpaceHold:
    space_id: SpaceId
    name: str
    reason: Optional[str]
    created_at: UnixTime
    placed_by: HoldPlacer


@dataclass(frozen=True)
class SpaceLine:
    name: SpaceName
    chat: bool
    mode: Optional[str] = _runtime.field(absent=None)
    status: ListStatus
    machine: Optional[Selector] = _runtime.field(absent=None)
    prs: Optional[List[LinkedPr]] = _runtime.field(absent=None)
    blockers: Optional[List[Blocking]] = _runtime.field(absent=None)


@dataclass(frozen=True)
class SpaceLinks:
    issues: List[LinkedItem]
    prs: List[LinkedItem]
    opened: List[LinkedItem]
    related: List[LinkedItem]
    subject: Optional[ItemRef] = _runtime.field(absent=None)
    assignees: Optional[List[IssueAssignee]] = _runtime.field(absent=None)


@dataclass(frozen=True)
class SpaceMoved:
    id: SpaceId
    name: SpaceName
    ticket: Optional[MoveTicket] = _runtime.field(absent=None)
    manifest: Optional[Manifest] = _runtime.field(absent=None)
    file: Optional[str] = _runtime.field(absent=None)
    removal: Optional[RemovalResult] = _runtime.field(absent=None)
    arrived: Optional[Arrived] = _runtime.field(absent=None)
    warnings: Optional[List[str]] = _runtime.field(absent=None)


@dataclass(frozen=True)
class SpaceRef:
    id: SpaceId
    name: SpaceName
    worktree: Optional[RefWorktree] = _runtime.field(absent=None)


@dataclass(frozen=True)
class SpaceSessions:
    sessions: List[ReportedSession]
    integrations: Dict[str, IntegrationKind]
    environments: List[Dict[str, str]]


@dataclass(frozen=True)
class SpaceState:
    presence: Presence
    agent: AgentStage
    work: Work
    retention: List[Claim]


@dataclass(frozen=True)
class SpaceStopped:
    stopped: bool
    saved: bool
    other_processes: int
    cancelled: Optional[List[QueueEntry]] = _runtime.field(absent=None)
    cancelled_run: Optional[str] = _runtime.field(absent=None)


@dataclass(frozen=True)
class SpaceUsage:
    executions: List[Execution]
    leftovers: List[Leftover]
    leftover_count: int
    tokens: Optional[Turn] = _runtime.field(absent=None)
    jobs: Optional[List[RunningJob]] = _runtime.field(absent=None)
    waiting_jobs: Optional[List[QueueEntry]] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Stage2CantRead:
    stage: Literal["cant_read"]
    state: int


@dataclass(frozen=True)
class Stage2Failed:
    stage: Literal["failed"]
    error: str


@dataclass(frozen=True)
class Stage2Runs:
    stage: Literal["runs"]


@dataclass(frozen=True)
class Stage2Staged:
    stage: Literal["staged"]


@dataclass(frozen=True)
class Stage2Staging:
    stage: Literal["staging"]


@dataclass(frozen=True)
class Stage2Upgrade:
    stage: Literal["upgrade"]


@dataclass(frozen=True)
class Stage2WontFollow:
    stage: Literal["wont_follow"]
    why: str


@dataclass(frozen=True)
class StageEndCancelled:
    end: Literal["cancelled"]
    member: MemberId
    name: str
    stage: Stage2


@dataclass(frozen=True)
class StageEndSwitch:
    end: Literal["switch"]


@dataclass(frozen=True)
class StageEndSwitched:
    end: Literal["switched"]
    at: UnixTime


@dataclass(frozen=True)
class Started2Detached:
    kind: Literal["detached"]
    execution_id: ExecutionId
    pid: int
    log: str
    happy_session_id: Optional[str] = _runtime.field(absent=None)
    happy_daemon_recorded: Optional[bool] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Started2Preparing:
    kind: Literal["preparing"]
    operation: Optional[str] = _runtime.field(absent=None)
    reused: bool


@dataclass(frozen=True)
class Started2Queued:
    kind: Literal["queued"]
    waiting: int


@dataclass(frozen=True)
class Started2Worker:
    kind: Literal["worker"]


@dataclass(frozen=True)
class StartedBeside:
    space: SpaceName
    agent: Optional[Agent] = _runtime.field(absent=None)


@dataclass(frozen=True)
class StartedRun:
    workflow: Optional[str] = _runtime.field(absent=None)
    branch: str
    url: Optional[str] = _runtime.field(absent=None)
    linked: Optional[bool] = _runtime.field(absent=None)
    warnings: Optional[List[str]] = _runtime.field(absent=None)


@dataclass(frozen=True)
class StartingCommit:
    commit: CommitId
    made_for: Optional[MadeFor] = _runtime.field(absent=None)


@dataclass(frozen=True)
class StateAt:
    sequence: int


@dataclass(frozen=True)
class Status:
    running: bool
    daemon: Optional[DaemonStatus]
    socket: str


@dataclass(frozen=True)
class StatusLine:
    selector: Selector
    line: Line


@dataclass(frozen=True)
class StatusLines:
    lines: List[StatusLine]
    total: int
    next: Optional[Selector] = _runtime.field(absent=None)
    partial: Optional[List[str]] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Step:
    name: str
    done: bool
    blockers: Optional[List[RecordedBlocker]] = _runtime.field(absent=None)


@dataclass(frozen=True)
class StepBlocker:
    step: Optional[str] = _runtime.field(absent=None)
    kind: BlockerKind
    target: str
    name: str
    reason: str
    lookup_failed: Optional[str] = _runtime.field(absent=None)


@dataclass(frozen=True)
class StepRefKey:
    key: str


@dataclass(frozen=True)
class StepRefName:
    name: str


@dataclass(frozen=True)
class Stop:
    cause: Optional[EndCause] = _runtime.field(absent=None)
    at: Optional[UnixTime] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Stopped:
    space: SpaceName
    processes: int


@dataclass(frozen=True)
class StoppedAgent:
    execution: ExecutionId
    record: Record
    stopped_at: UnixTime


@dataclass(frozen=True)
class StoppedCommands:
    workspace: SpaceName
    commands: List[List[str]]
    machine: Optional[str] = _runtime.field(absent=None)


@dataclass(frozen=True)
class StoppedProcess:
    pid: int
    command: str


@dataclass(frozen=True)
class StoppedProcesses:
    stopped: List[Stopped]
    failed: List[Failure]


@dataclass(frozen=True)
class StoppedSpaces:
    stopped: List[SpaceName]
    failed: List[Failure]
    cancelled: Optional[List[QueueEntry]] = _runtime.field(absent=None)
    cancelled_runs: Optional[List[CancelledRun]] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Stopping:
    stopping: bool
    name: Optional[str]


@dataclass(frozen=True)
class SubIssueList:
    issue: ItemRef
    sub_issues: List[ItemRef]


@dataclass(frozen=True)
class Suggested:
    workspace_id: SpaceId
    name: str
    requested_port: int
    suggested_port: int
    env_var: str
    reason: Optional[str]
    reserved: bool


@dataclass(frozen=True)
class SummaryCount:
    kind: Literal["count"]
    count: int
    noted: Optional[int] = _runtime.field(absent=None)


@dataclass(frozen=True)
class SummaryLatest:
    kind: Literal["latest"]
    entry: LogEntry


@dataclass(frozen=True)
class SummaryText:
    kind: Literal["text"]
    text: str


@dataclass(frozen=True)
class SummaryUnread:
    kind: Literal["unread"]
    error: str


@dataclass(frozen=True)
class SyncedRepository:
    repository_id: RepositoryId
    remote: Optional[str]
    default_branch: PulledBranch


@dataclass(frozen=True)
class TakenOver:
    packaged_at: UnixTime
    from_: ContinuedFrom = _runtime.field(json="from")


@dataclass(frozen=True)
class TaskLine:
    name: SpaceName
    task: SpaceTask
    status: ListStatus


@dataclass(frozen=True)
class TerminalSession:
    name: str
    agent: Optional[Agent]
    clients: int


@dataclass(frozen=True)
class Thread:
    id: int
    space_number: SpaceNumber
    item: int
    selector: str
    numbers: Optional[List[PartyNumber]] = _runtime.field(absent=None)
    space_id: SpaceId
    space: SpaceName
    kind: ThreadKind
    finding: Optional[Finding2] = _runtime.field(absent=None)
    name: str
    opener: Sender
    opener_space: Optional[ThreadSpace] = _runtime.field(absent=None)
    holder: Holder
    created_at: UnixTime
    posts: Optional[List[Post]] = _runtime.field(absent=None)
    resolution: Optional[Resolution] = _runtime.field(absent=None)
    settling: Optional[Settling] = _runtime.field(absent=None)
    working: Optional[bool] = _runtime.field(absent=None)
    held: Optional[bool] = _runtime.field(absent=None)
    edits: Optional[List[EditEntry]] = _runtime.field(absent=None)
    holds: Optional[List[ThreadHold]] = _runtime.field(absent=None)


@dataclass(frozen=True)
class ThreadEvent:
    space_number: SpaceNumber
    item: int
    number: str
    name: str
    text: Optional[str] = _runtime.field(absent=None)
    sender: Optional[str] = _runtime.field(absent=None)
    to: Optional[str] = _runtime.field(absent=None)
    outcome: Optional[OutcomeKind] = _runtime.field(absent=None)


@dataclass(frozen=True)
class ThreadHeld:
    thread: ItemNumber
    holds: List[ThreadHold]


@dataclass(frozen=True)
class ThreadHoldReview:
    reason: Optional[str] = _runtime.field(absent=None)
    created_at: UnixTime
    by: Literal["review"]
    review: int
    workspace: ThreadSpace


@dataclass(frozen=True)
class ThreadHoldSpace:
    reason: Optional[str] = _runtime.field(absent=None)
    created_at: UnixTime
    by: Literal["space"]
    space: ThreadSpace


@dataclass(frozen=True)
class ThreadHoldUser:
    reason: Optional[str] = _runtime.field(absent=None)
    created_at: UnixTime
    by: Literal["user"]


@dataclass(frozen=True)
class ThreadLine:
    name: str
    thread: ThreadKind
    resolved: Optional[OutcomeKind] = _runtime.field(absent=None)
    waiting_on: Optional[Party] = _runtime.field(absent=None)


@dataclass(frozen=True)
class ThreadSpace:
    id: SpaceId
    name: Optional[SpaceName] = _runtime.field(absent=None)
    number: Optional[SpaceNumber] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Tokens:
    uncached: int
    cache_read: int
    cache_write_5m: int
    cache_write_1h: int
    output: int
    reasoning: int


@dataclass(frozen=True)
class Transcript:
    agent: Agent
    session: AgentSessionId
    execution: Optional[ExecutionId] = _runtime.field(absent=None)
    current: bool
    continued_from: Optional[HandedOverSession] = _runtime.field(absent=None)
    path: Optional[str] = _runtime.field(absent=None)
    files: List[str]
    error: Optional[str] = _runtime.field(absent=None)


@dataclass(frozen=True)
class TriggerBranch:
    branch: str


@dataclass(frozen=True)
class TriggerPull:
    pull: TriggerPullPull


@dataclass(frozen=True)
class TriggerPullPull:
    number: int


@dataclass(frozen=True)
class TriggerRun:
    at: UnixTime
    origin: RunOrigin
    outcome: RunOutcome
    reason: Optional[str] = _runtime.field(absent=None)
    space_id: Optional[SpaceId] = _runtime.field(absent=None)
    queue_entry: Optional[QueueEntryId] = _runtime.field(absent=None)
    item: Optional[ItemRef] = _runtime.field(absent=None)


@dataclass(frozen=True)
class TriggerStatus:
    name: str
    repository: Optional[RepositoryId] = _runtime.field(absent=None)
    source: SourceKind
    paused: bool
    next_at: Optional[UnixTime] = _runtime.field(absent=None)
    last_run: Optional[TriggerRun] = _runtime.field(absent=None)
    pending: Optional[List[PendingIssue]] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Turn:
    execution: ExecutionId
    session: AgentSessionId
    number: int
    model: Optional[str] = _runtime.field(absent=None)
    responses: int
    tokens: Tokens
    cache_hit: bool
    context: int


@dataclass(frozen=True)
class TurnEntry:
    id: int
    created_at: UnixTime
    space_id: SpaceId
    name: SpaceName
    turn: Turn


@dataclass(frozen=True)
class TurnRetry:
    failure: TurnFailure
    attempt: int
    due_at: UnixTime
    delivered: bool


@dataclass(frozen=True)
class UnfinishedBranch:
    branch: BranchName
    stack: Optional[List[SpaceId]] = _runtime.field(absent=None)
    pr: Optional[str] = _runtime.field(absent=None)
    started_at: UnixTime


@dataclass(frozen=True)
class UniqueId:
    boot: str
    id: int


@dataclass(frozen=True)
class UnmergeSpecification:
    merge: int
    branch: BranchName
    source: CommitId
    result: CommitId


@dataclass(frozen=True)
class Unmerged:
    workspace_id: SpaceId
    repository_id: RepositoryId
    branch: BranchName
    default_branch: BranchName
    source: CommitId
    previous_commit: CommitId
    commit: CommitId
    replayed: int
    branch_recreated: Optional[bool] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Unpaused:
    paused_since: Optional[UnixTime] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Unplaced:
    skipped: Optional[List[Skipped]] = _runtime.field(absent=None)
    agent: Optional[str] = _runtime.field(absent=None)


@dataclass(frozen=True)
class UnreachableQueue:
    machine: Machine
    error: str


@dataclass(frozen=True)
class UnrecordableVariant1:
    kind: LinkKind


@dataclass(frozen=True)
class Unreported:
    failed: Unreportable
    error: str


@dataclass(frozen=True)
class UntrackedWorktree:
    repository_id: RepositoryId
    path: str


@dataclass(frozen=True)
class Update2:
    url: str
    kind: UpdateKind
    message: str
    delivery: Optional[str] = _runtime.field(absent=None)
    check: Optional[CheckResult] = _runtime.field(absent=None)
    workspace: Optional[str] = _runtime.field(absent=None)


@dataclass(frozen=True)
class UpdateHub:
    on: Literal["hub"]
    running: str
    rollout: Optional[Rollout] = _runtime.field(absent=None)
    restarts: bool


@dataclass(frozen=True)
class UpdateThisMachine:
    on: Literal["this_machine"]
    updated: bool
    previous: Optional[str] = _runtime.field(absent=None)
    version: str
    latest: Optional[str] = _runtime.field(absent=None)
    path: str
    hub_release: Optional[str] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Updates:
    updates: List[Update2]
    alerts: Optional[List[Alert]] = _runtime.field(absent=None)
    leftovers: Optional[List[Leftover]] = _runtime.field(absent=None)
    own_memory_rise: Optional[int] = _runtime.field(absent=None)
    timed_out: bool
    superseded: bool


@dataclass(frozen=True)
class ValueCmd:
    cmd: List[str]
    on: Optional[str] = _runtime.field(absent=None)


@dataclass(frozen=True)
class ValueEnv:
    env: str


@dataclass(frozen=True)
class Viewer:
    tool: str
    port: Optional[int] = _runtime.field(absent=None)
    url: Optional[str] = _runtime.field(absent=None)


@dataclass(frozen=True)
class WaitingJob:
    handle: str
    id: int
    run: int
    name: str
    labels: List[str]


@dataclass(frozen=True)
class WaitingRun:
    url: ItemRef
    workflow: Optional[str] = _runtime.field(absent=None)


@dataclass(frozen=True)
class WithWorktreeAt:
    repository_id: RepositoryId
    worktree_id: WorktreeId
    worktree_number: WorktreeNumber
    path: str
    copied_from: Optional[CopiedFrom] = _runtime.field(absent=None)
    state: WorkspaceState
    error: Optional[str]
    checkout: Checkout
    latest_review: Optional[ReviewStatus] = _runtime.field(absent=None)
    setup_skipped: bool
    preparation_waits: Optional[PreparationWait] = _runtime.field(absent=None)
    base_worktree: Optional[WrittenWorktree] = _runtime.field(absent=None)
    builds_on: Optional[int] = _runtime.field(absent=None)
    stacked_worktrees: Optional[List[WrittenWorktree]] = _runtime.field(absent=None)
    at: StartingCommit


@dataclass(frozen=True)
class WithWorktreeBranch:
    repository_id: RepositoryId
    worktree_id: WorktreeId
    worktree_number: WorktreeNumber
    path: str
    copied_from: Optional[CopiedFrom] = _runtime.field(absent=None)
    state: WorkspaceState
    error: Optional[str]
    checkout: Checkout
    latest_review: Optional[ReviewStatus] = _runtime.field(absent=None)
    setup_skipped: bool
    preparation_waits: Optional[PreparationWait] = _runtime.field(absent=None)
    base_worktree: Optional[WrittenWorktree] = _runtime.field(absent=None)
    builds_on: Optional[int] = _runtime.field(absent=None)
    stacked_worktrees: Optional[List[WrittenWorktree]] = _runtime.field(absent=None)
    branch: BranchName


@dataclass(frozen=True)
class Withdrawn:
    withdrawn: Completion


@dataclass(frozen=True)
class Work:
    done: Optional[Done] = _runtime.field(absent=None)
    blocked: bool


@dataclass(frozen=True)
class Work2Command:
    kind: Literal["command"]
    workspace: WorkPlace


@dataclass(frozen=True)
class Work2Operation:
    kind: Literal["operation"]
    workspace: WorkPlace
    operation: OperationKind


@dataclass(frozen=True)
class Work2Other:
    kind: Literal["other"]


@dataclass(frozen=True)
class Work2Workspace:
    kind: Literal["workspace"]
    workspace: WorkPlace
    state: WorkspaceState


@dataclass(frozen=True)
class WorkMemoryLimit:
    bytes: Optional[int]
    percent: Optional[int]
    source: MemoryLimitSource
    slice: Optional[SliceMemoryCap] = _runtime.field(absent=None)


@dataclass(frozen=True)
class WorkPlace:
    id: SpaceId
    number: SpaceNumber
    name: SpaceName


@dataclass(frozen=True)
class WorkdirCheckout:
    kind: Literal["checkout"]
    path: str


@dataclass(frozen=True)
class WorkdirRootDir:
    kind: Literal["root_dir"]
    path: str


@dataclass(frozen=True)
class WorkdirWorktree:
    kind: Literal["worktree"]
    id: WorktreeId
    number: WorktreeNumber
    path: str
    branch: Optional[BranchName] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Worker:
    id: SpaceId
    number: Optional[SpaceNumber]
    name: SpaceName
    machine: Optional[str] = _runtime.field(absent=None)
    prs: Optional[List[ItemRef]] = _runtime.field(absent=None)


@dataclass(frozen=True)
class WorkspaceOverview:
    workspace: Space
    pools: List[PoolStatus]
    leases: List[ResourceLease]


@dataclass(frozen=True)
class WorkspaceOverviewResult2Variant1:
    workspace: Space
    error: str


@dataclass(frozen=True)
class WorkspaceOverviewResult3Variant1:
    workspace: Space
    error: str


@dataclass(frozen=True)
class WorkspaceOverviewResult4Variant1:
    workspace: Space
    error: str


@dataclass(frozen=True)
class WorkspaceOverviewResult5Variant1:
    workspace: Space
    error: str


@dataclass(frozen=True)
class WorkspaceOverviewResultVariant1:
    workspace: Space
    error: str


@dataclass(frozen=True)
class WorkspaceRef:
    id: SpaceId
    name: SpaceName
    branch: Optional[BranchName]


@dataclass(frozen=True)
class WorkspaceUsage:
    cpu_percent: Optional[float] = _runtime.field(absent=None)
    memory_bytes: int
    command_memory_bytes: Optional[int] = _runtime.field(absent=None)
    processes: int


@dataclass(frozen=True)
class WorktreeAccess:
    worktree: WorktreeRef
    access: Access
    hold: Optional[bool] = _runtime.field(absent=None)
    writers: Optional[List[Writer]] = _runtime.field(absent=None)


@dataclass(frozen=True)
class WorktreeFieldsAt:
    path: str
    copied_from: Optional[CopiedFrom] = _runtime.field(absent=None)
    base_worktree: Optional[WrittenWorktree] = _runtime.field(absent=None)
    stacked_worktrees: Optional[List[WrittenWorktree]] = _runtime.field(absent=None)
    readers: Optional[List[SpaceRef]] = _runtime.field(absent=None)
    setup: Setup
    job: Optional[QueuedJob] = _runtime.field(absent=None)
    sync: Optional[CheckoutSync] = _runtime.field(absent=None)
    error: Optional[str] = _runtime.field(absent=None)
    at: StartingCommit


@dataclass(frozen=True)
class WorktreeFieldsBranch:
    path: str
    copied_from: Optional[CopiedFrom] = _runtime.field(absent=None)
    base_worktree: Optional[WrittenWorktree] = _runtime.field(absent=None)
    stacked_worktrees: Optional[List[WrittenWorktree]] = _runtime.field(absent=None)
    readers: Optional[List[SpaceRef]] = _runtime.field(absent=None)
    setup: Setup
    job: Optional[QueuedJob] = _runtime.field(absent=None)
    sync: Optional[CheckoutSync] = _runtime.field(absent=None)
    error: Optional[str] = _runtime.field(absent=None)
    branch: BranchName


@dataclass(frozen=True)
class WorktreeRef:
    id: WorktreeId
    number: WorktreeNumber
    path: str
    branch: Optional[BranchName] = _runtime.field(absent=None)


@dataclass(frozen=True)
class Writer:
    id: SpaceId
    number: SpaceNumber
    name: SpaceName


@dataclass(frozen=True)
class Written:
    path: str
    bytes: int
    content_type: Optional[str]


@dataclass(frozen=True)
class WrittenWorktree:
    id: WorktreeId
    number: WorktreeNumber
    path: str
    branch: Optional[BranchName] = _runtime.field(absent=None)
    writers: Optional[List[Writer]] = _runtime.field(absent=None)


Access = Literal["read", "write"]
Acquirer = Union[AcquirerUser, AcquirerAgent, AcquirerDemo]
Acting = Literal["deny", "propose", "direct"]
Actor = Literal["user", "agent"]
Agent = str
AgentSessionId = str
AgentStage = Union[
    AgentStageNone,
    AgentStageQueued,
    AgentStageStarting,
    AgentStageFailed,
    AgentStageRunning,
    AgentStageRestarting,
    AgentStageUnknown,
    AgentStageAsleep,
    AgentStageStopped,
]
AgentState = Literal["working", "waiting", "idle"]
AlertKind = Literal[
    "approval_requested",
    "approval_withdrawn",
    "push_failed",
    "thread_posted",
    "thread_forwarded",
    "thread_resolved",
    "resource_busy",
    "port_conflict",
    "agent_exited",
    "agent_stopped",
    "agent_resumed",
    "recovery_blocked",
    "move_finished",
    "space_moved",
    "workspace_removed",
    "read_ended",
    "workspace_done",
    "space_blocked",
    "cleanup_failed",
    "removal_failed",
    "stop_failed",
    "hook_failed",
    "gate_unavailable",
    "message",
    "approval_decided",
    "review_finished",
    "ready_marked",
    "pr_ended",
    "gate_decided",
    "idle_wake",
    "wake_timer",
    "turn_retried",
    "chat_message_unsent",
    "load_warning",
    "journal_bounded",
    "blockers_changed",
    "space_absorbed",
    "space_reparented",
    "base_changed",
    "branches_conflict",
    "item_activity",
    "queue_started",
    "queue_failed",
    "start_warned",
    "issue_shared",
    "start_failed",
    "preparation_failed",
    "outputs_reset",
    "disk_outputs_reset",
    "seed_failed",
    "caches_emptied",
    "results_deleted",
    "forge_limited",
    "system_shutdown",
    "daemon_stopped",
    "handed_over",
    "keep_awake_failed",
    "repository_removed",
    "trust_left",
    "turn_failed",
    "state_report_failed",
    "environment_problem",
    "sync_failed",
    "update_failed",
    "access_stalled",
    "runner_failed",
    "jobs_rerun",
    "config_ignored",
    "unassign_failed",
    "release_failed",
    "lease_taken",
    "hub_refused",
    "space_conflict",
    "space_renumbered",
    "alert_renumbered",
    "hub_expired",
    "hub_package_refused",
    "space_diverged",
    "machine_unreachable",
    "handover_failed",
    "spaces_taken_over",
    "shared_file_kept",
    "shared_repository_failed",
    "rollout",
    "revert_ended",
    "thread_invited",
    "pull_opening_ended",
    "command_ended",
    "seed_image_differs",
    "worktree_removed",
    "command_runs_long",
    "unmerge_ended",
]
Allowed = Literal["deny", "direct"]
AttachedFile = Union[AttachedFilePath, AttachedFileMachine]
Attacher = Union[AttacherUser, AttacherAgent]
Author = Union[AuthorReviewer, AuthorUser, AuthorSpace, AuthorForge]
Availability = Literal["always_on", "intermittent"]
BlockerKind = Literal["space", "launch", "issue", "pr", "ci_run", "setup"]
Blocking = Union[BlockingEntity, BlockingNamed]
BranchName = str
BranchOutcome = Union[
    Literal["deleted", "not_attempted", "retained_checked_out", "retained_failed", "retained"],
    str,
]
CacheCleanup = Union[CacheCleanupEmptied, CacheCleanupBusy, CacheCleanupFailed]
CaffeineEnd = Union[Literal["next_wake"], CaffeineEndVariant1]
Cancelled = Union[QueueEntry, PooledEntry]
Capability = Literal[
    "resolve_threads",
    "rerun_jobs",
    "cancel_jobs",
    "start_runs",
    "read_runs",
    "read_job_logs",
    "approve_runs",
    "reopen_prs",
    "labels",
    "exclusive_labels",
    "issue_assignees",
    "pr_assignees",
    "issue_milestones",
    "pr_milestones",
    "draft_prs",
    "attachments",
    "downloads",
    "merge_commit",
    "rebase_merge",
    "squash_merge",
    "auto_merge",
    "merge_at_head",
    "auto_merge_at_head",
    "update_by_merge",
    "update_by_rebase",
    "fork_prs",
    "forks",
    "line_comments",
    "approve_prs",
    "request_changes",
    "reactions",
    "revert_prs",
    "run_jobs",
    "meaning_search",
]
Catalogs = Union[
    Catalog,
    PortCatalog,
    SimulatorCatalog,
    ContainerCatalog,
    Catalog2,
    SecretCatalog,
]
ChatMark = Union[ChatMarkPost, ChatMarkAlert]
CheckState = Literal[
    "pending",
    "queued",
    "in_progress",
    "waiting",
    "requested",
    "expected",
    "completed",
    "success",
    "neutral",
    "skipped",
    "warning",
    "failure",
    "error",
    "timed_out",
    "startup_failure",
    "cancelled",
    "action_required",
    "stale",
]
Checkout = Union[CheckoutPending, CheckoutCreated]
CheckpointCause = Literal["manual", "agent_stopped", "restore", "removal", "start", "refresh"]
CheckpointNumber = int
Checks = Union[ChecksPassed, ChecksPending, ChecksFailed]
Child = Union[ChildBranch, ChildAt]
CiActOutcome = Union[CiActed, RunActed]
CiAction = Literal["rerun", "cancel"]
Claim = Union[
    ClaimTask,
    ClaimHeld,
    ClaimWaitingThread,
    ClaimPrProposal,
    ClaimPushRequest,
    ClaimConverting,
    ClaimMergeRuns,
    ClaimQueuedAgent,
    ClaimAgentRunning,
    ClaimAgentSaved,
    ClaimAncestorCompleted,
    ClaimPrWatch,
    ClaimCompleted,
    ClaimIssue,
    ClaimCoordinatorRunning,
    ClaimRunningCommands,
    ClaimPermits,
    ClaimSimulators,
    ClaimContainers,
]
Classified = Union[ClassifiedSet, ClassifiedNew, ClassifiedConnected]
CleanAction = Literal["create", "erase", "create_after_eviction"]
CleanRequestStatus = Literal["requested", "acquired", "busy", "failed", "interrupted"]
CleanupReason = Union[
    CleanupReasonNotReady,
    CleanupReasonHeld,
    CleanupReasonWaitingThread,
    CleanupReasonPrProposal,
    CleanupReasonPushRequest,
    CleanupReasonQueuedAgent,
    CleanupReasonAgentRunning,
    CleanupReasonConverting,
    CleanupReasonMergeRuns,
    CleanupReasonTask,
    CleanupReasonPrWatch,
    CleanupReasonAncestorCompleted,
    CleanupReasonCompleted,
    CleanupReasonIssue,
    CleanupReasonRecovering,
    CleanupReasonAwaitsResume,
    CleanupReasonRunningCommands,
    CleanupReasonPermits,
    CleanupReasonSimulators,
    CleanupReasonContainers,
    CleanupReasonParentAgentRunning,
    CleanupReasonSpacesBelow,
    CleanupReasonMissingDirectory,
    CleanupReasonDirty,
    CleanupReasonUnpushed,
    CleanupReasonDirectoryProcesses,
    CleanupReasonIdleDisabled,
    CleanupReasonInspectionFailed,
    CleanupReasonIdle,
]
ClientId = str
CloseCause = Literal["completion", "removal"]
CodeState = Literal["unchanged", "changed", "outdated"]
CommandKey = Union[CommandKeyNamed, CommandKeyArgv]
CommandStop = Union[CommandStopProtection, CommandStopDisplaced, CommandStopLongPause]
CommitId = str
ConfigEdit = Union[Edited, LocalConfigEdit]
ConfigLayer = Literal[
    "built_in_default",
    "shared_config",
    "global_config",
    "worktree_file",
    "local_config",
]
ConflictPolicy = Literal["auto", "suggest"]
ContainerRuntime = Literal["docker", "podman"]
ContainerStart = Literal["acquire", "setup"]
ContainerState = Literal["starting", "running", "stopping", "stopped", "failed"]
ContainersAcquired = Union[Containers, Suggested]
Content = Union[
    ContentProgress,
    ContentBlocker,
    ContentLog,
    ContentConflict,
    ContentEdit,
    ContentCheckpoint,
    ContentFile,
    ContentAlertFile,
    ContentLease,
    ContentSession,
    ContentUsage,
    ContentPermission,
    ContentCleanup,
    ContentDiff,
    ContentThreadDiff,
    ContentCode,
    ContentConfig,
    ContentMachineUsage,
    ContentQueue,
    ContentMachineLease,
    ContentLabel,
    ContentBranch,
    ContentCommit,
    ContentJob,
    ContentRunLog,
    ContentRunUsage,
]
ContentKind = Literal["skills", "instructions"]
ContinuedFrom = Union[ContinuedFromPackage, ContinuedFromUnchecked, ContinuedFromPushedBranch]
Conversed = Union[Thread, Item2]
Converted = Union[ConvertedBranch, ConvertedAt]
DaemonExit = Union[Kept2, Running]
DaemonInstall = Union[Installed, Definition2]
DaemonStart = Union[Installed, Running]
Decision = Union[
    DecisionLocal,
    DecisionIntermittent,
    DecisionCallerHasRoom,
    DecisionFaster,
    DecisionSlower,
    DecisionHeavySlot,
    DecisionNoHeavyAgents,
    DecisionNoHeavyWaiting,
    DecisionHeavyWaiting,
    DecisionCaller,
]
DecisionStatus = Literal["pending", "approved", "denied", "outdated", "withdrawn"]
Delivered = Union[Sent2, ChatMarked, Thread, Item2]
DemoStart = Union[Running2, NotAcquired, Forwarding]
Dependency = Literal["blocked", "parent", "thread", "stacked", "lease", "serves"]
DeviceGrant = Literal["user"]
DeviceId = str
DeviceName = str
DiskProblem = Literal[
    "low_space",
    "reading_unavailable",
    "store_write_failed",
    "reserve_unavailable",
]
DisplacingWork = Literal["ci_job", "command", "seed_build", "agent"]
Done2 = Union[Withdrawn, Completion]
Dumped = Union[Entry2, Record2, StateAt]
EditAuthor = Literal["agent", "mixed", "others"]
EditKind = Literal["text", "generated", "binary", "large"]
EndCause = Union[
    EndCauseIdleSleep,
    EndCauseMakingRoom,
    EndCauseBlocked,
    EndCauseRateLimited,
    EndCauseTurnRetry,
    EndCausePressure,
    EndCauseDiskSpace,
    EndCauseRestart,
    EndCauseUnrecorded,
    EndCauseUserStop,
    EndCauseRestoreCancelled,
    EndCauseMoving,
    EndCauseTakenOver,
    EndCauseRepair,
    EndCauseConversion,
    EndCauseHandoff,
    EndCauseRemoval,
    EndCauseShutdown,
    EndCauseDaemonStop,
    EndCauseWalkedAway,
    EndCauseMachineSleep,
    EndCauseMachinePause,
    EndCauseMachineDown,
    EndCauseUnreported,
    EndCauseSignal,
    EndCausePlaceClosed,
    EndCauseOomKill,
    EndCauseRefused,
    EndCauseRecoveryDisabled,
    EndCauseRestoreFailed,
    EndCauseWorkDone,
    EndCauseRestartsElsewhere,
    EndCauseDemoStop,
    EndCauseDemoReplaced,
    EndCauseJobRunFinished,
    EndCauseJobUntaken,
    EndCauseJobRerun,
    EndCauseUnknown,
]
EndingSignal = Literal["SIGHUP", "SIGTERM", "SIGKILL"]
EntryClass = Literal["state", "journal", "edit", "usage"]
EntryWait = Union[EntryWaitNext, EntryWaitHeld, EntryWaitWaitsForUpdate, EntryWaitBlocked]
EstimateSource = Literal["own", "family", "repository"]
EventCause = Literal[
    "requested",
    "manual",
    "idle",
    "issue",
    "pr",
    "completion",
    "missing_directory",
    "disk_space",
    "merged",
    "removed",
    "parent",
    "repository",
    "parent_completion",
    "start_failed",
    "blocker",
    "absorbed",
]
ExecutionId = str
ExecutionState = Literal[
    "running",
    "stopping",
    "finished",
    "stopping_survivors",
    "verifying",
    "unknown",
]
FileCheck = Union[FileCheckValid, FileCheckInvalid, FileCheckUnchecked]
FileEventKind = Literal["file_added", "file_removed"]
FileLayer = Literal["shared_config", "global_config", "worktree_file", "local_config"]
FileSource = Literal["message", "added", "result", "alert", "thread", "handoff", "pasted"]
Fired = Union[FiredRan, FiredDropped]
FiringId = str
GateStep = Union[
    GateStepDeciding,
    GateStepAllowed,
    GateStepUnapplied,
    GateStepUnjudged,
    GateStepEscalated,
]
GateVerdict = Literal["allow", "deny", "escalate", "failed"]
Held = Union[HeldPort, HeldSim, HeldContainers, HeldResource, HeldRepo, HeldSecret]
HeldBy = Union[
    HeldByMemory,
    HeldByBooked,
    HeldByBehindBuild,
    HeldByBehindBooking,
    HeldByUnestimated,
    HeldByBehindUnestimated,
    HeldByDisk,
    HeldByDiskRecovery,
    HeldByItemsClaimed,
    HeldByNoWaitingWrapper,
    HeldByMaxHeavyAgents,
    HeldByMaxJobs,
    HeldByRepositoryLimit,
    HeldByPermits,
    HeldByReading,
    HeldByPressure,
    HeldByCpu,
    HeldByMoving,
    HeldByHub,
    HeldBySeedBuild,
    HeldByRecovery,
    HeldByOomBackoff,
    HeldByUpstreamLimit,
]
HoldAcquired = Union[SpaceHold, ThreadHeld, NotAcquired]
HoldCause = Union[HoldCauseMemory, HoldCauseNativeMemory, HoldCauseDisk, HoldCauseReading]
HoldPlacer = Literal["user", "agent"]
Holder = Union[HolderUser, HolderSpace]
HostName = Literal["herdr", "rex", "zmx", "tmux", "zellij", "terminal"]
HubRole = Union[HubRoleHub, HubRoleMember]
HubUrl = str
InfluenceKind = Literal["message", "task", "conversion", "permissions"]
IntegrationKind = Literal["claude", "codex", "acp", "none"]
IssueBlocker = Union[
    IssueBlockerDependency,
    IssueBlockerExisting,
    IssueBlockerLine,
    IssueBlockerRemoved,
]
Item = Union[
    ItemThread,
    ItemApproval,
    ItemNeedsInput,
    ItemFailed,
    ItemStartFailed,
    ItemBlocked,
    ItemAsleep,
    ItemReady,
    ItemChatNeedsInput,
    ItemChatBlocked,
    ItemChatAsleep,
    ItemChatReady,
    ItemChatDone,
    ItemDemo,
    ItemUntracked,
    ItemDisk,
    ItemCleanup,
    ItemSyncFailed,
    ItemElsewhere,
]
ItemChange = Literal[
    "open",
    "edit",
    "comment",
    "edit_comment",
    "close",
    "reopen",
    "merge",
    "auto_merge",
    "cancel_auto_merge",
    "update",
    "reply",
    "resolve",
    "unresolve",
    "review",
    "approve",
    "request_changes",
    "react",
    "unreact",
    "rerun",
    "cancel",
]
ItemInput = str
ItemKind = Literal["issue", "pr"]
ItemOpened = Union[Opened, Proposed]
ItemRef = str
ItemRole = Literal["assigned", "opened"]
ItemState = Literal["open", "closed", "merged"]
JobEnding = Literal["reported", "cancelled", "cut_off"]
JobState = Literal["failed", "waiting", "running", "finished", "cancelled"]
JournaledSpaceEvent = Union[
    JournaledSpaceEventCreated,
    JournaledSpaceEventReady,
    JournaledSpaceEventSetupFailed,
    JournaledSpaceEventCompleted,
    JournaledSpaceEventUndone,
    JournaledSpaceEventRemovalStarted,
    JournaledSpaceEventRemoved,
    JournaledSpaceEventRetained,
    JournaledSpaceEventBranchChanged,
    JournaledSpaceEventReviewReady,
    JournaledSpaceEventReviewCleared,
    JournaledSpaceEventBaseChanged,
    JournaledSpaceEventParentChanged,
    JournaledSpaceEventLinked,
    JournaledSpaceEventUnlinked,
    JournaledSpaceEventAgentState,
    JournaledSpaceEventItemChanged,
    JournaledSpaceEventItemActivity,
    JournaledSpaceEventDemoStarted,
    JournaledSpaceEventDemoStopped,
    JournaledSpaceEventSimulatorAcquired,
    JournaledSpaceEventSimulatorReleased,
    JournaledSpaceEventRenamed,
    JournaledSpaceEventRestored,
    JournaledSpaceEventAgentStarted,
    JournaledSpaceEventAgentStopped,
    JournaledSpaceEventAgentExited,
    JournaledSpaceEventWakeFailed,
    JournaledSpaceEventRestoreFailed,
    JournaledSpaceEventThreadOpened,
    JournaledSpaceEventThreadPosted,
    JournaledSpaceEventThreadForwarded,
    JournaledSpaceEventThreadResolved,
    JournaledSpaceEventApprovalRequested,
    JournaledSpaceEventApprovalDecided,
    JournaledSpaceEventGateDecided,
    JournaledSpaceEventAlertSent,
    JournaledSpaceEventOutputsReset,
    JournaledSpaceEventProgressChanged,
    JournaledSpaceEventBlockerAdded,
    JournaledSpaceEventBlockerRemoved,
    JournaledSpaceEventBlockerCleared,
    JournaledSpaceEventChildCreated,
    JournaledSpaceEventChildRemoved,
    JournaledSpaceEventAbsorbed,
    JournaledSpaceEventAbsorbedSpace,
    JournaledSpaceEventConverted,
    JournaledSpaceEventJobEnded,
    JournaledSpaceEventCommandRan,
    JournaledSpaceEventNoMergeRuns,
    JournaledSpaceEventCiCancelled,
]
KeepAwake = Literal["off", "handover", "finish", "on"]
KeptKind = Literal["simulator", "containers", "resource"]
KeptWorktree = Union[KeptWorktreeBranch, KeptWorktreeAt]
Kind = Literal[
    "space",
    "machine",
    "repository",
    "alert",
    "issue",
    "pr",
    "ci",
    "thread",
    "approval",
    "post",
    "review",
]
Kind2 = Literal["store_queue", "store_run", "gate_wait", "gate_hold", "subprocess", "hub_call"]
Kind3 = Literal["terminal", "server", "web", "simulator"]
LabelColor = str
LabelDeletion = Union[LabelDeletionPlanned, LabelDeletionDeleted, LabelDeletionProposed]
LabelOutcome = Union[Proposed, Changed]
LabelSource = Literal["repository", "inherited"]
Last = Literal["seed_build"]
LaunchBlocker = Union[ItemRef, LaunchBlockerVariant1]
LaunchSource = Union[LaunchSourceManual, LaunchSourceTrigger]
Lifetime = Literal["lease", "workspace"]
Lifetime2 = Literal["lasting", "disposable"]
Line = Union[
    LineSpace,
    LineTask,
    LineMachine,
    LineRepository,
    LineIssue,
    LinePr,
    LineCi,
    LineThread,
    LinePost,
    LineAlert,
    LineApproval,
    LineReview,
    LineUnread,
]
LinkKind = Literal["issue", "pr", "ci"]
Linked = Union[Registered, Thread]
ListStatus = Literal[
    "working",
    "process-running",
    "parent-working",
    "needs-input",
    "ready",
    "stopped",
    "failed",
    "starting",
    "preparing",
    "restoring",
    "updating",
    "reconciling",
    "stopping",
    "removing",
    "moving",
    "queued",
    "blocked",
    "preparation-blocked",
    "waiting",
    "asleep",
    "inactive",
    "finished",
]
ListedSpace = Union[ListedSpaceMachine, ListedSpaceBranch, ListedSpaceAt, ListedSpaceLinks]
ListingOfAlert = Union[ListingOfAlertVariant1, Alert]
ListingOfArray_of_Alert = Union[ListingOfArray_of_AlertVariant1, List[Alert]]
AlertListing = Union[ListingOfArray_of_Alert, ListingOfAlert]
ListingOfQueues = Union[ListingOfQueuesVariant1, Queues]
Load = Literal["memory"]
Location = Union[Literal["here"], LocationVariant1]
LockMode = Literal["permit", "read", "write"]
LogEntry = Union[
    LogEntryEventCreated,
    LogEntryEventReady,
    LogEntryEventSetupFailed,
    LogEntryEventCompleted,
    LogEntryEventUndone,
    LogEntryEventRemovalStarted,
    LogEntryEventRemoved,
    LogEntryEventRetained,
    LogEntryEventBranchChanged,
    LogEntryEventReviewReady,
    LogEntryEventReviewCleared,
    LogEntryEventBaseChanged,
    LogEntryEventParentChanged,
    LogEntryEventLinked,
    LogEntryEventUnlinked,
    LogEntryEventAgentState,
    LogEntryEventItemChanged,
    LogEntryEventItemActivity,
    LogEntryEventDemoStarted,
    LogEntryEventDemoStopped,
    LogEntryEventSimulatorAcquired,
    LogEntryEventSimulatorReleased,
    LogEntryEventRenamed,
    LogEntryEventRestored,
    LogEntryEventAgentStarted,
    LogEntryEventAgentStopped,
    LogEntryEventAgentExited,
    LogEntryEventWakeFailed,
    LogEntryEventRestoreFailed,
    LogEntryEventThreadOpened,
    LogEntryEventThreadPosted,
    LogEntryEventThreadForwarded,
    LogEntryEventThreadResolved,
    LogEntryEventApprovalRequested,
    LogEntryEventApprovalDecided,
    LogEntryEventGateDecided,
    LogEntryEventAlertSent,
    LogEntryEventOutputsReset,
    LogEntryEventProgressChanged,
    LogEntryEventBlockerAdded,
    LogEntryEventBlockerRemoved,
    LogEntryEventBlockerCleared,
    LogEntryEventChildCreated,
    LogEntryEventChildRemoved,
    LogEntryEventAbsorbed,
    LogEntryEventAbsorbedSpace,
    LogEntryEventConverted,
    LogEntryEventJobEnded,
    LogEntryEventCommandRan,
    LogEntryEventNoMergeRuns,
    LogEntryEventCiCancelled,
    LogEntryFile,
    LogEntryShoal,
    LogEntryTurn,
]
ListingOfNullable_LogEntry = Union[ListingOfNullable_LogEntryVariant1, Optional[LogEntry]]
MadeFor = Union[MadeForRef, MadeForPr]
MarkedRecipients = Union[
    MarkedRecipientsUser,
    MarkedRecipientsCoordinator,
    MarkedRecipientsCoordinatorOnAnotherMachine,
    MarkedRecipientsSpace,
    MarkedRecipientsAll,
]
Measured = Union[Literal["machine"], Literal["work"]]
MemberId = str
MemberNumber = int
MemoryLimitSource = Literal["load", "config"]
MergeMethod = Literal["merge", "rebase", "squash"]
Merged = Union[Item2, MergedBranch]
MilestoneChange = Union[Literal["clear"], MilestoneChangeVariant1]
MissingReading = Union[Literal["memory"], Literal["work_memory"], Literal["cpu"]]
Move = Union[MoveReport, DeferredMove]
MovePhase = Literal["waiting", "packing", "delivering", "settling", "delivered"]
MoveTicket = str
NativePressure = Literal["warning", "critical"]
Need = Union[NeedThread, NeedApproval, NeedStatus]
NetworkListing = Union[Overview2, List[ClientDevices]]
NetworkRevoked = Union[NetworkRevokedMachine, NetworkRevokedDevices]
Opening = Literal["deny", "propose", "gate", "direct"]
OperationKind = Literal[
    "prepare",
    "open_pull",
    "merge",
    "unmerge",
    "push",
    "move",
    "finish_move",
    "revert",
]
OtherRepositories = Literal["deny", "propose", "gate", "direct"]
Outcome = Union[OutcomeValid, OutcomeInvalid, OutcomeUnchecked]
OutcomeKind = Literal[
    "answered",
    "done",
    "fixed",
    "false-positive",
    "wont-fix",
    "deferred",
    "duplicate",
    "withdrawn",
    "closed",
    "dismissed",
]
OutputOutcome = Union[OutputOutcomeReset, OutputOutcomeSkipped, OutputOutcomeFailed]
OutputSkip = Union[
    Literal["no_snapshot", "nothing_to_gain", "no_worktree", "not_ready"],
    OutputSkipExecution,
    OutputSkipSettings,
    OutputSkipDependencyInput,
    OutputSkipTracked,
    OutputSkipFilesystem,
]
PairingCode = str
Party = Union[PartyUser, PartyShoal, PartySpace, PartyUnnumbered]
Percent = float
PermissionKey = Literal[
    "issue_open",
    "pr_open",
    "issue_other_repositories",
    "merge",
    "push",
    "api_writes",
    "daemon",
    "admin",
    "skip_queue",
    "user_holds",
    "notifications",
    "decide",
    "ci_approve",
    "pr_review",
    "triggers",
    "skills",
    "labels",
    "read_any_space",
    "control_any_space",
    "agent_tool_calls",
    "read_store",
]
PermissionSource = Literal["mode", "given", "parent"]
Policy = Literal["local", "balanced", "external"]
PortAcquired = Union[PortReservation, Suggested]
PreparationWait = Union[
    PreparationWaitBlockers,
    PreparationWaitBase,
    PreparationWaitCopy,
    PreparationWaitDisk,
    PreparationWaitStopped,
]
PreparedBranch = Union[Literal["new"], Literal["remote"]]
Presence = Union[
    PresencePreparing,
    PresenceReady,
    PresenceStopping,
    PresenceUpdating,
    PresenceReconciling,
    PresenceRestoring,
    PresenceRemoving,
    PresenceFailed,
    PresenceMoving,
]
Preset = Literal["server", "web", "simulator"]
Pressure = Literal["unknown", "disabled", "stop", "cleanup", "warning", "reset", "clear"]
PressureReading = Union[
    PressureReadingInUse,
    PressureReadingFullStall,
    PressureReadingCriticalLevel,
]
Priority = int
ProposedLabelChange = Union[
    ProposedLabelChangeCreate,
    ProposedLabelChangeEdit,
    ProposedLabelChangeDelete,
]
Publication = Union[PublicationSending, PublicationPublished, PublicationFailed]
Pushes = Literal["deny", "propose", "gate", "direct"]
Query = str
Queue = Union[ListingOfQueues, QueueEntry, PooledEntry, Granted]
QueueEntryId = str
QueueKind = Literal["launch", "restore", "job", "command", "seed_build"]
QueueState = Literal["queued", "starting", "failed"]
Reference2 = Union[Reference2Entities, Reference2Code]
RefusalCode = Literal["resource_busy", "simulator_busy", "approval_pending", "approval_denied"]
Relation = Literal["assigned", "opened", "related"]
Removal = Union[Removals, Removed, QueueEntry]
RepositoryId = str
RepositoryNumber = int
Resolution = Union[
    ResolutionAnswered,
    ResolutionDone,
    ResolutionFixed,
    ResolutionFalsePositive,
    ResolutionWontFix,
    ResolutionDeferred,
    ResolutionDuplicate,
    ResolutionWithdrawn,
    ResolutionClosed,
    ResolutionDismissed,
]
ResourceAcquired = Union[ResourceLease, NotAcquired]
ResourceKind = Literal["semaphore", "rwlock", "repo"]
Restart = Union[Restarted, CancelledRestarts]
RestartWait = Union[RestartWaitTurn, RestartWaitLine, RestartWaitProcesses]
Resumable2 = Literal["saved", "done", "failed_launch"]
Reverted = Union[Revert, Proposed]
ReviewState = Literal["pending", "finished", "cancelled"]
ReviewState2 = Literal["none", "commented", "approved", "changes_requested"]
ReviewTarget = Union[ReviewTargetWorkspace, ReviewTargetPr]
Route = Union[RouteUrl, RouteCommand]
RunEnd = Literal["finished", "stopped"]
RunOrigin = Literal["source", "manual"]
RunOutcome = Literal[
    "started",
    "continued",
    "queued",
    "launching",
    "skipped",
    "duplicate",
    "failed",
]
RunState = Literal["queued", "running", "passed", "failed", "cancelled"]
Scheme = Literal["http", "https"]
Scope = str
SecretAcquired = Union[SecretGrant, NotAcquired]
SecretApproval = Literal["approved", "not_needed_for_caller"]
Section = Literal[
    "progress",
    "blocker",
    "log",
    "diff",
    "conflict",
    "edit",
    "checkpoint",
    "file",
    "lease",
    "session",
    "usage",
    "permission",
    "cleanup",
    "config",
    "queue",
    "label",
    "branch",
    "commit",
    "job",
    "code",
]
SeedDelay = int
Selector = str
Sender = Literal["user", "space", "shoal"]
SentFile = Union[SentFilePath, SentFileMachine]
ServiceLimit = Literal["rate_limited", "exhausted"]
Set = Optional[Union[SpaceEdit, SpaceEdits]]
Settling = Union[SettlingFalsePositive, SettlingWontFix, SettlingDeferred, SettlingWithdrawn]
Setup = Union[SetupSkipped, SetupFinished, SetupWaiting, SetupRunning]
Severity = Literal["blocker", "should-fix", "nit"]
ShoalEventKind = Literal[
    "daemon_started",
    "daemon_stopped",
    "daemon_restarted",
    "config_reloaded",
    "cleanup_ran",
]
ShownRun = Union[ShownRunState, ShownRunErrors]
Shown = Union[ShownItem, ShownRun, ShownReview]
Side = Literal["opener", "holder"]
SignalTarget = Literal["wrapper", "agent"]
SimulatorAcquired = Union[Simulator, NotAcquired]
SimulatorState = Literal["creating", "booting", "leased", "idle", "failed"]
SkillChangeKind = Literal["added", "updated", "removed", "unchanged"]
SkillOrigin = Union[
    SkillOriginShoal,
    SkillOriginSource,
    SkillOriginKeptFromUnreadableSource,
    SkillOriginLocal,
    SkillOriginClash,
]
SkippedBy = Literal[
    "no_repository",
    "no_mode",
    "no_agent",
    "undescribed",
    "away",
    "paused",
    "no_heavy_agents",
]
Sleep = Literal["turn", "permanent", "manual"]
SourceKind = Literal["timer", "webhook", "unowned_issue", "pull_request"]
Space = Union[SpaceBranch, SpaceAt]
Space2 = Union[Space2Branch, Space2At, Space2Variant3]
SpaceId = str
SpaceName = str
SpaceNumber = int
SpaceTask = Literal["seed_build", "ci_job"]
SpaceWork = Literal["active", "done", "merged"]
Specification = Union[
    ResourceSpecification,
    PortSpecification,
    SimulatorSpecification,
    SecretSpecification,
    MergeSpecification,
    UnmergeSpecification,
    IssueSpecification,
    PullSpecification,
    PushSpecification,
    LabelSpecification,
    HoldSpecification,
    ActionSpecification,
]
Stage = Literal["stopping", "stopped"]
Stage2 = Union[
    Stage2Staging,
    Stage2Staged,
    Stage2Upgrade,
    Stage2Failed,
    Stage2WontFollow,
    Stage2CantRead,
    Stage2Runs,
]
StageEnd = Union[StageEndSwitch, StageEndSwitched, StageEndCancelled]
StartKind = Literal["launch", "restore"]
Started = Union[Launched, StartedBeside, QueueEntry, Space2, Decision, PooledLaunch]
Created = Union[Child, Started]
Restored = Union[
    Reopened,
    Imports,
    DiscardedAgents,
    RestoredCheckpoint,
    List[Checkpoint],
    Restorable,
    Queued,
    StoppedCommands,
    Resumable,
    Started,
    List[RestoredWorktree],
]
Resumed = Union[Queued, StoppedCommands, Resumable, Started]
Start = Union[Started, Queued, StoppedCommands, Resumable]
Started2 = Union[Started2Preparing, Started2Worker, Started2Queued, Started2Detached]
Started3 = Union[QueueEntry, Granted]
Statuses = Union[List[FoundSpace], StatusLines, Status]
StepNumber = int
StepRef = Union[StepRefKey, StepRefName]
StepState = Literal["pending", "active", "done"]
Stop2 = Union[StoppedSpaces, StoppedProcesses, SpaceStopped, QueueEntry]
SubmittedReviewState = Literal["approved", "changes_requested", "commented", "dismissed"]
Summary = Union[SummaryCount, SummaryText, SummaryLatest, SummaryUnread]
Surface = Any
Target = str
ThreadHold = Union[ThreadHoldUser, ThreadHoldSpace, ThreadHoldReview]
ThreadKind = Literal["question", "request", "review"]
Tier = Literal["conflicting", "new", "started", "finishing", "checking"]
ToolCalls = Literal["deny", "propose", "gate", "direct"]
Trigger = Union[Literal["other"], TriggerPull, TriggerBranch]
TurnFailure = Literal["rate_limited", "overloaded", "server_error", "other"]
Unanswered = Literal["no_placer", "late", "failed"]
UnitKind = Literal["request", "answer", "refresh", "pass", "event"]
UnixTime = int
Unrecordable = Union[
    Literal["forge", "other_forge", "disabled", "plan", "cross_repository"],
    UnrecordableVariant1,
]
Unreportable = Literal["measure", "report"]
Update = Union[UpdateThisMachine, UpdateHub]
UpdateKind = Literal[
    "comment",
    "ci_completed",
    "merge_conflict",
    "closed",
    "merged",
    "reopened",
    "edited",
    "lookup_failed",
    "base_merged",
    "assigned",
]
Value = Union[str, ValueEnv, ValueCmd]
Verdict = Literal["approve", "comment", "request_changes"]
Viewed = Union[
    List[Shown],
    List[str],
    CheckLog,
    RunView,
    Thread,
    Review,
    Overview3,
    SessionView,
    Content,
]
ViewerSetting = Union[bool, List[str]]
Watched = Union[Updates, Review]
Weight = Literal["light", "heavy"]
WithWorktree = Union[WithWorktreeBranch, WithWorktreeAt]
Work2 = Union[Work2Workspace, Work2Operation, Work2Command, Work2Other]
Workdir = Union[WorkdirWorktree, WorkdirCheckout, WorkdirRootDir]
WorkspaceOverviewResult = Union[Leases, WorkspaceOverviewResultVariant1]
WorkspaceOverviewResult2 = Union[PortOverview, WorkspaceOverviewResult2Variant1]
WorkspaceOverviewResult3 = Union[SimulatorOverview, WorkspaceOverviewResult3Variant1]
WorkspaceOverviewResult4 = Union[ContainerOverview, WorkspaceOverviewResult4Variant1]
WorkspaceOverviewResult5 = Union[WorkspaceOverview, WorkspaceOverviewResult5Variant1]
LeaseListing = Union[
    Leases,
    List[WorkspaceOverviewResult],
    PortOverview,
    List[WorkspaceOverviewResult2],
    SimulatorOverview,
    List[WorkspaceOverviewResult3],
    ContainerOverview,
    List[WorkspaceOverviewResult4],
    Overview,
    List[WorkspaceOverviewResult5],
    List[SpaceHold],
    List[Space2],
]
ListingOfLeaseListing = Union[ListingOfLeaseListingVariant1, LeaseListing]
WorkspaceState = Literal[
    "preparing",
    "ready",
    "stopping",
    "removing",
    "reconciling",
    "restoring",
    "updating",
    "failed",
]
WorktreeFields = Union[WorktreeFieldsBranch, WorktreeFieldsAt]
WorktreeGoes = Union[Literal["now"], Literal["after_turn"], Literal["shortly"]]
WorktreeId = str
WorktreeNumber = int
