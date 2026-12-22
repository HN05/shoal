# Generated from crates/shoal-rpc/openrpc.json by `shoal run generate`.
"""The public API's types."""
from __future__ import annotations

import dataclasses
import enum
from typing import Any, Callable, Dict, List, Literal, Optional, Tuple, Union

from . import _codec


class Access(str, enum.Enum):
    READ = "read"
    WRITE = "write"


class AcquirerKind(str, enum.Enum):
    USER = "user"
    AGENT = "agent"
    DEMO = "demo"


class Acting(str, enum.Enum):
    DENY = "deny"
    PROPOSE = "propose"
    DIRECT = "direct"


class ActivityState(str, enum.Enum):
    WORKING = "working"
    WAITING = "waiting"
    IDLE = "idle"
    RUNNING = "running"
    QUEUED = "queued"
    STARTING = "starting"
    FAILED = "failed"
    STOPPED = "stopped"
    UNCONFIRMED = "unconfirmed"


class Actor(str, enum.Enum):
    USER = "user"
    AGENT = "agent"


class AgentStageState(str, enum.Enum):
    NONE = "none"
    QUEUED = "queued"
    STARTING = "starting"
    FAILED = "failed"
    RUNNING = "running"
    RESTARTING = "restarting"
    UNKNOWN = "unknown"
    ASLEEP = "asleep"
    STOPPED = "stopped"


class AgentState(str, enum.Enum):
    WORKING = "working"
    WAITING = "waiting"
    IDLE = "idle"


class AlertKind(str, enum.Enum):
    APPROVAL_REQUESTED = "approval_requested"
    APPROVAL_WITHDRAWN = "approval_withdrawn"
    PUSH_FAILED = "push_failed"
    THREAD_POSTED = "thread_posted"
    THREAD_FORWARDED = "thread_forwarded"
    THREAD_RESOLVED = "thread_resolved"
    RESOURCE_BUSY = "resource_busy"
    PORT_CONFLICT = "port_conflict"
    AGENT_EXITED = "agent_exited"
    AGENT_STOPPED = "agent_stopped"
    AGENT_RESUMED = "agent_resumed"
    RECOVERY_BLOCKED = "recovery_blocked"
    MOVE_FINISHED = "move_finished"
    SPACE_MOVED = "space_moved"
    WORKSPACE_REMOVED = "workspace_removed"
    READ_ENDED = "read_ended"
    WORKSPACE_DONE = "workspace_done"
    SPACE_BLOCKED = "space_blocked"
    CLEANUP_FAILED = "cleanup_failed"
    REMOVAL_FAILED = "removal_failed"
    STOP_FAILED = "stop_failed"
    HOOK_FAILED = "hook_failed"
    GATE_UNAVAILABLE = "gate_unavailable"
    MESSAGE = "message"
    APPROVAL_DECIDED = "approval_decided"
    REVIEW_FINISHED = "review_finished"
    READY_MARKED = "ready_marked"
    PR_ENDED = "pr_ended"
    GATE_DECIDED = "gate_decided"
    IDLE_WAKE = "idle_wake"
    WAKE_TIMER = "wake_timer"
    TURN_RETRIED = "turn_retried"
    CHAT_MESSAGE_UNSENT = "chat_message_unsent"
    LOAD_WARNING = "load_warning"
    JOURNAL_BOUNDED = "journal_bounded"
    BLOCKERS_CHANGED = "blockers_changed"
    SPACE_ABSORBED = "space_absorbed"
    SPACE_REPARENTED = "space_reparented"
    BASE_CHANGED = "base_changed"
    BRANCHES_CONFLICT = "branches_conflict"
    ITEM_ACTIVITY = "item_activity"
    QUEUE_STARTED = "queue_started"
    QUEUE_FAILED = "queue_failed"
    START_WARNED = "start_warned"
    ISSUE_SHARED = "issue_shared"
    START_FAILED = "start_failed"
    PREPARATION_FAILED = "preparation_failed"
    OUTPUTS_RESET = "outputs_reset"
    DISK_OUTPUTS_RESET = "disk_outputs_reset"
    SEED_FAILED = "seed_failed"
    CACHES_EMPTIED = "caches_emptied"
    RESULTS_DELETED = "results_deleted"
    FORGE_LIMITED = "forge_limited"
    SYSTEM_SHUTDOWN = "system_shutdown"
    DAEMON_STOPPED = "daemon_stopped"
    HANDED_OVER = "handed_over"
    KEEP_AWAKE_FAILED = "keep_awake_failed"
    REPOSITORY_REMOVED = "repository_removed"
    TRUST_LEFT = "trust_left"
    TURN_FAILED = "turn_failed"
    STATE_REPORT_FAILED = "state_report_failed"
    ENVIRONMENT_PROBLEM = "environment_problem"
    SYNC_FAILED = "sync_failed"
    UPDATE_FAILED = "update_failed"
    ACCESS_STALLED = "access_stalled"
    RUNNER_FAILED = "runner_failed"
    JOBS_RERUN = "jobs_rerun"
    CONFIG_IGNORED = "config_ignored"
    UNASSIGN_FAILED = "unassign_failed"
    RELEASE_FAILED = "release_failed"
    LEASE_TAKEN = "lease_taken"
    HUB_REFUSED = "hub_refused"
    SPACE_CONFLICT = "space_conflict"
    SPACE_RENUMBERED = "space_renumbered"
    ALERT_RENUMBERED = "alert_renumbered"
    HUB_EXPIRED = "hub_expired"
    HUB_PACKAGE_REFUSED = "hub_package_refused"
    SPACE_DIVERGED = "space_diverged"
    MACHINE_UNREACHABLE = "machine_unreachable"
    HANDOVER_FAILED = "handover_failed"
    SPACES_TAKEN_OVER = "spaces_taken_over"
    SHARED_FILE_KEPT = "shared_file_kept"
    SHARED_REPOSITORY_FAILED = "shared_repository_failed"
    ROLLOUT = "rollout"
    REVERT_ENDED = "revert_ended"
    THREAD_INVITED = "thread_invited"
    PULL_OPENING_ENDED = "pull_opening_ended"
    COMMAND_ENDED = "command_ended"
    SEED_IMAGE_DIFFERS = "seed_image_differs"
    WORKTREE_REMOVED = "worktree_removed"
    COMMAND_RUNS_LONG = "command_runs_long"
    UNMERGE_ENDED = "unmerge_ended"
    MERGE_ENDED = "merge_ended"
    REVIEW_REQUESTED = "review_requested"
    REVIEW_CANCELLED = "review_cancelled"


class AlertsOfKind(str, enum.Enum):
    SPACE = "space"
    EVERY = "every"


class Allowed(str, enum.Enum):
    DENY = "deny"
    DIRECT = "direct"


class AttacherKind(str, enum.Enum):
    USER = "user"
    AGENT = "agent"


class Availability(str, enum.Enum):
    ALWAYS_ON = "always_on"
    INTERMITTENT = "intermittent"


class BlockerKind(str, enum.Enum):
    SPACE = "space"
    LAUNCH = "launch"
    ISSUE = "issue"
    PR = "pr"
    CI_RUN = "ci_run"
    SETUP = "setup"


class CheckState(str, enum.Enum):
    PENDING = "pending"
    QUEUED = "queued"
    IN_PROGRESS = "in_progress"
    WAITING = "waiting"
    REQUESTED = "requested"
    EXPECTED = "expected"
    COMPLETED = "completed"
    SUCCESS = "success"
    NEUTRAL = "neutral"
    SKIPPED = "skipped"
    WARNING = "warning"
    FAILURE = "failure"
    ERROR = "error"
    TIMED_OUT = "timed_out"
    STARTUP_FAILURE = "startup_failure"
    CANCELLED = "cancelled"
    ACTION_REQUIRED = "action_required"
    STALE = "stale"


class CheckoutState(str, enum.Enum):
    PENDING = "pending"
    CREATED = "created"


class ClaimClaim(str, enum.Enum):
    TASK = "task"
    HELD = "held"
    WAITING_THREAD = "waiting_thread"
    PR_PROPOSAL = "pr_proposal"
    PUSH_REQUEST = "push_request"
    CONVERTING = "converting"
    MERGE_RUNS = "merge_runs"
    QUEUED_AGENT = "queued_agent"
    AGENT_RUNNING = "agent_running"
    AGENT_SAVED = "agent_saved"
    ANCESTOR_COMPLETED = "ancestor_completed"
    PR_WATCH = "pr_watch"
    COMPLETED = "completed"
    ISSUE = "issue"
    COORDINATOR_RUNNING = "coordinator_running"
    RUNNING_COMMANDS = "running_commands"
    PERMITS = "permits"
    SIMULATORS = "simulators"
    CONTAINERS = "containers"


class ClassifiedReason(str, enum.Enum):
    SET = "set"
    NEW = "new"
    CONNECTED = "connected"


class CleanupReasonReason(str, enum.Enum):
    NOT_READY = "not_ready"
    HELD = "held"
    WAITING_THREAD = "waiting_thread"
    PR_PROPOSAL = "pr_proposal"
    PUSH_REQUEST = "push_request"
    QUEUED_AGENT = "queued_agent"
    AGENT_RUNNING = "agent_running"
    CONVERTING = "converting"
    MERGE_RUNS = "merge_runs"
    TASK = "task"
    PR_WATCH = "pr_watch"
    ANCESTOR_COMPLETED = "ancestor_completed"
    COMPLETED = "completed"
    ISSUE = "issue"
    RECOVERING = "recovering"
    AWAITS_RESUME = "awaits_resume"
    RUNNING_COMMANDS = "running_commands"
    PERMITS = "permits"
    SIMULATORS = "simulators"
    CONTAINERS = "containers"
    PARENT_AGENT_RUNNING = "parent_agent_running"
    SPACES_BELOW = "spaces_below"
    MISSING_DIRECTORY = "missing_directory"
    DIRTY = "dirty"
    UNPUSHED = "unpushed"
    DIRECTORY_PROCESSES = "directory_processes"
    IDLE_DISABLED = "idle_disabled"
    INSPECTION_FAILED = "inspection_failed"
    IDLE = "idle"


class CloseCause(str, enum.Enum):
    COMPLETION = "completion"
    REMOVAL = "removal"


class CodeState(str, enum.Enum):
    UNCHANGED = "unchanged"
    CHANGED = "changed"
    OUTDATED = "outdated"


class CommandStopCause(str, enum.Enum):
    PROTECTION = "protection"
    DISPLACED = "displaced"
    LONG_PAUSE = "long_pause"


class ConfigLayer(str, enum.Enum):
    BUILT_IN_DEFAULT = "built_in_default"
    SHARED_CONFIG = "shared_config"
    GLOBAL_CONFIG = "global_config"
    WORKTREE_FILE = "worktree_file"
    SHARED_REPOSITORY = "shared_repository"
    LOCAL_CONFIG = "local_config"


class ConflictPolicy(str, enum.Enum):
    AUTO = "auto"
    SUGGEST = "suggest"


class ContainerRuntime(str, enum.Enum):
    DOCKER = "docker"
    PODMAN = "podman"


class ContainerState(str, enum.Enum):
    STARTING = "starting"
    RUNNING = "running"
    STOPPING = "stopping"
    STOPPED = "stopped"
    FAILED = "failed"


class DecisionStatus(str, enum.Enum):
    PENDING = "pending"
    APPROVED = "approved"
    DENIED = "denied"
    OUTDATED = "outdated"
    WITHDRAWN = "withdrawn"


class Dependency(str, enum.Enum):
    BLOCKED = "blocked"
    PARENT = "parent"
    THREAD = "thread"
    STACKED = "stacked"
    LEASE = "lease"
    SERVES = "serves"


class DetailsKind(str, enum.Enum):
    APPROVAL = "approval"
    HELD = "held"
    OUTSIDE_REACH = "outside_reach"
    PROTOCOL_MISMATCH = "protocol_mismatch"


class DisplacingWork(str, enum.Enum):
    CI_JOB = "ci_job"
    COMMAND = "command"
    SEED_BUILD = "seed_build"
    AGENT = "agent"


class EditAuthor(str, enum.Enum):
    AGENT = "agent"
    MIXED = "mixed"
    OTHERS = "others"


class EditKind(str, enum.Enum):
    TEXT = "text"
    GENERATED = "generated"
    BINARY = "binary"
    LARGE = "large"


class EndCauseKind(str, enum.Enum):
    IDLE_SLEEP = "idle_sleep"
    MAKING_ROOM = "making_room"
    BLOCKED = "blocked"
    RATE_LIMITED = "rate_limited"
    TURN_RETRY = "turn_retry"
    PRESSURE = "pressure"
    DISK_SPACE = "disk_space"
    RESTART = "restart"
    UNRECORDED = "unrecorded"
    USER_STOP = "user_stop"
    RESTORE_CANCELLED = "restore_cancelled"
    MOVING = "moving"
    TAKEN_OVER = "taken_over"
    REPAIR = "repair"
    CONVERSION = "conversion"
    HANDOFF = "handoff"
    REMOVAL = "removal"
    SHUTDOWN = "shutdown"
    DAEMON_STOP = "daemon_stop"
    WALKED_AWAY = "walked_away"
    MACHINE_SLEEP = "machine_sleep"
    MACHINE_PAUSE = "machine_pause"
    MACHINE_DOWN = "machine_down"
    UNREPORTED = "unreported"
    SIGNAL = "signal"
    PLACE_CLOSED = "place_closed"
    OOM_KILL = "oom_kill"
    REFUSED = "refused"
    RECOVERY_DISABLED = "recovery_disabled"
    RESTORE_FAILED = "restore_failed"
    WORK_DONE = "work_done"
    RESTARTS_ELSEWHERE = "restarts_elsewhere"
    DEMO_STOP = "demo_stop"
    DEMO_REPLACED = "demo_replaced"
    JOB_RUN_FINISHED = "job_run_finished"
    JOB_UNTAKEN = "job_untaken"
    JOB_RERUN = "job_rerun"
    UNKNOWN = "unknown"


class EndingSignal(str, enum.Enum):
    SIGHUP = "SIGHUP"
    SIGTERM = "SIGTERM"
    SIGKILL = "SIGKILL"


class EntityKind(str, enum.Enum):
    SPACE = "space"
    MACHINE = "machine"
    REPOSITORY = "repository"
    ALERT = "alert"
    ITEM = "item"
    THREAD = "thread"
    APPROVAL = "approval"
    THREAD_POST = "thread_post"
    ITEM_POST = "item_post"
    REVIEW = "review"
    PR_REVIEW = "pr_review"


class EntryWaitState(str, enum.Enum):
    NEXT = "next"
    HELD = "held"
    WAITS_FOR_UPDATE = "waits_for_update"
    BLOCKED = "blocked"


class EstimateSource(str, enum.Enum):
    OWN = "own"
    FAMILY = "family"
    REPOSITORY = "repository"


class EventCause(str, enum.Enum):
    REQUESTED = "requested"
    MANUAL = "manual"
    IDLE = "idle"
    ISSUE = "issue"
    PR = "pr"
    COMPLETION = "completion"
    MISSING_DIRECTORY = "missing_directory"
    DISK_SPACE = "disk_space"
    MERGED = "merged"
    REMOVED = "removed"
    PARENT = "parent"
    REPOSITORY = "repository"
    PARENT_COMPLETION = "parent_completion"
    START_FAILED = "start_failed"
    BLOCKER = "blocker"
    ABSORBED = "absorbed"


class ExecutionState(str, enum.Enum):
    RUNNING = "running"
    STOPPING = "stopping"
    FINISHED = "finished"
    STOPPING_SURVIVORS = "stopping_survivors"
    VERIFYING = "verifying"
    UNKNOWN = "unknown"


class FailureCode(str, enum.Enum):
    """What failed: a daemon refusal's code, such as `not_found` or
    `scope_denied`, `approval_pending` or `approval_denied` for an
    approval the call waits on, `held` for a request the hub holds, or
    a code of the session itself, such as `protocol_mismatch`."""
    ALREADY_INITIALIZED = "already_initialized"
    APPROVAL_DENIED = "approval_denied"
    APPROVAL_PENDING = "approval_pending"
    DROPPED_OUT = "dropped_out"
    EXECUTION_FAILED = "execution_failed"
    EXITING = "exiting"
    HELD = "held"
    HOOK_FAILED = "hook_failed"
    INVALID_REQUEST = "invalid_request"
    INVALID_TARGET = "invalid_target"
    ISSUE_WORKED = "issue_worked"
    MACHINE_UNREACHABLE = "machine_unreachable"
    MOVE_IN_PROGRESS = "move_in_progress"
    NAME_TAKEN = "name_taken"
    NO_SUBSCRIPTION = "no_subscription"
    NOT_FOUND = "not_found"
    NOT_IMPORTED = "not_imported"
    NOT_INITIALIZED = "not_initialized"
    NOT_READY = "not_ready"
    OPERATION_FAILED = "operation_failed"
    PROTOCOL_MISMATCH = "protocol_mismatch"
    PUSH_FAILED = "push_failed"
    SCOPE_DENIED = "scope_denied"
    SETUP_FAILED = "setup_failed"
    SIGNED_OUT = "signed_out"
    STALE_REVISION = "stale_revision"
    STARTING = "starting"
    STOPPED_AGENT = "stopped_agent"
    UNCONFIRMED = "unconfirmed"
    UNPROVEN_STOP = "unproven_stop"
    UNSAVED_WORK = "unsaved_work"
    UPDATE_HELD_BY_ROLLOUT = "update_held_by_rollout"
    UPDATING = "updating"


class FileEventKind(str, enum.Enum):
    FILE_ADDED = "file_added"
    FILE_REMOVED = "file_removed"


class FileSource(str, enum.Enum):
    MESSAGE = "message"
    ADDED = "added"
    RESULT = "result"
    ALERT = "alert"
    THREAD = "thread"
    HANDOFF = "handoff"
    PASTED = "pasted"


class FindingSeverity(str, enum.Enum):
    BLOCKER = "blocker"
    SHOULD_FIX = "should_fix"
    NIT = "nit"


class GateStepState(str, enum.Enum):
    DECIDING = "deciding"
    ALLOWED = "allowed"
    UNAPPLIED = "unapplied"
    UNJUDGED = "unjudged"
    ESCALATED = "escalated"


class GateVerdict(str, enum.Enum):
    ALLOW = "allow"
    DENY = "deny"
    ESCALATE = "escalate"
    FAILED = "failed"


class HeldByReason(str, enum.Enum):
    MEMORY = "memory"
    BOOKED = "booked"
    BEHIND_BUILD = "behind_build"
    BEHIND_BOOKING = "behind_booking"
    UNESTIMATED = "unestimated"
    BEHIND_UNESTIMATED = "behind_unestimated"
    DISK = "disk"
    DISK_RECOVERY = "disk_recovery"
    ITEMS_CLAIMED = "items_claimed"
    NO_WAITING_WRAPPER = "no_waiting_wrapper"
    MAX_HEAVY_AGENTS = "max_heavy_agents"
    MAX_JOBS = "max_jobs"
    REPOSITORY_LIMIT = "repository_limit"
    PERMITS = "permits"
    READING = "reading"
    PRESSURE = "pressure"
    CPU = "cpu"
    MOVING = "moving"
    HUB = "hub"
    RESTORING_PLACE = "restoring_place"
    SEED_BUILD = "seed_build"
    RECOVERY = "recovery"
    OOM_BACKOFF = "oom_backoff"
    UPSTREAM_LIMIT = "upstream_limit"


class HoldCauseCause(str, enum.Enum):
    MEMORY = "memory"
    NATIVE_MEMORY = "native_memory"
    DISK = "disk"
    READING = "reading"


class HoldPlacer(str, enum.Enum):
    USER = "user"
    AGENT = "agent"


class HolderKind(str, enum.Enum):
    USER = "user"
    SPACE = "space"


class HostName(str, enum.Enum):
    HERDR = "herdr"
    REX = "rex"
    ZMX = "zmx"
    TMUX = "tmux"
    ZELLIJ = "zellij"
    TERMINAL = "terminal"


class IntegrationKind(str, enum.Enum):
    CLAUDE = "claude"
    CODEX = "codex"
    ACP = "acp"
    NONE = "none"


class ItemChange(str, enum.Enum):
    OPEN = "open"
    EDIT = "edit"
    COMMENT = "comment"
    EDIT_COMMENT = "edit_comment"
    CLOSE = "close"
    REOPEN = "reopen"
    MERGE = "merge"
    AUTO_MERGE = "auto_merge"
    CANCEL_AUTO_MERGE = "cancel_auto_merge"
    UPDATE = "update"
    REPLY = "reply"
    RESOLVE = "resolve"
    UNRESOLVE = "unresolve"
    REVIEW = "review"
    APPROVE = "approve"
    REQUEST_CHANGES = "request_changes"
    REACT = "react"
    UNREACT = "unreact"
    RERUN = "rerun"
    CANCEL = "cancel"


class ItemKind(str, enum.Enum):
    ISSUE = "issue"
    PR = "pr"


class ItemRole(str, enum.Enum):
    ASSIGNED = "assigned"
    OPENED = "opened"


class ItemState(str, enum.Enum):
    OPEN = "open"
    CLOSED = "closed"
    MERGED = "merged"


class JournaledSpaceEventKind(str, enum.Enum):
    CREATED = "created"
    READY = "ready"
    SETUP_FAILED = "setup_failed"
    COMPLETED = "completed"
    UNDONE = "undone"
    REMOVAL_STARTED = "removal_started"
    REMOVED = "removed"
    RETAINED = "retained"
    BRANCH_CHANGED = "branch_changed"
    REVIEW_READY = "review_ready"
    REVIEW_CLEARED = "review_cleared"
    BASE_CHANGED = "base_changed"
    PARENT_CHANGED = "parent_changed"
    LINKED = "linked"
    UNLINKED = "unlinked"
    AGENT_STATE = "agent_state"
    ITEM_CHANGED = "item_changed"
    ITEM_ACTIVITY = "item_activity"
    DEMO_STARTED = "demo_started"
    DEMO_STOPPED = "demo_stopped"
    SIMULATOR_ACQUIRED = "simulator_acquired"
    SIMULATOR_RELEASED = "simulator_released"
    RENAMED = "renamed"
    RESTORED = "restored"
    AGENT_STARTED = "agent_started"
    AGENT_STOPPED = "agent_stopped"
    AGENT_EXITED = "agent_exited"
    WAKE_FAILED = "wake_failed"
    RESTORE_FAILED = "restore_failed"
    THREAD_OPENED = "thread_opened"
    THREAD_POSTED = "thread_posted"
    THREAD_FORWARDED = "thread_forwarded"
    THREAD_RESOLVED = "thread_resolved"
    APPROVAL_REQUESTED = "approval_requested"
    APPROVAL_DECIDED = "approval_decided"
    GATE_DECIDED = "gate_decided"
    ALERT_SENT = "alert_sent"
    OUTPUTS_RESET = "outputs_reset"
    PROGRESS_CHANGED = "progress_changed"
    BLOCKER_ADDED = "blocker_added"
    BLOCKER_REMOVED = "blocker_removed"
    BLOCKER_CLEARED = "blocker_cleared"
    CHILD_CREATED = "child_created"
    CHILD_REMOVED = "child_removed"
    ABSORBED = "absorbed"
    ABSORBED_SPACE = "absorbed_space"
    CONVERTED = "converted"
    JOB_ENDED = "job_ended"
    COMMAND_RAN = "command_ran"
    NO_MERGE_RUNS = "no_merge_runs"
    CI_CANCELLED = "ci_cancelled"


class KeptKind(str, enum.Enum):
    SIMULATOR = "simulator"
    CONTAINERS = "containers"
    RESOURCE = "resource"


class KeyedKind(str, enum.Enum):
    REPOSITORY = "repository"
    SPACE = "space"
    LINK = "link"
    SESSIONS = "sessions"
    THREAD = "thread"
    APPROVAL = "approval"
    ALERT = "alert"
    LOG_ENTRY = "log_entry"
    OPEN_ITEMS = "open_items"
    OPEN_ITEM = "open_item"


class Kind(str, enum.Enum):
    SPACE = "space"
    MACHINE = "machine"
    REPOSITORY = "repository"
    ALERT = "alert"
    ISSUE = "issue"
    PR = "pr"
    CI = "ci"
    THREAD = "thread"
    APPROVAL = "approval"
    POST = "post"
    REVIEW = "review"


class LabelSource(str, enum.Enum):
    REPOSITORY = "repository"
    INHERITED = "inherited"


class Last(str, enum.Enum):
    """Work that ranks after every priority while no waiting work needs it,
    and starts only in memory nothing else takes."""
    SEED_BUILD = "seed_build"


class LaunchSourceKind(str, enum.Enum):
    MANUAL = "manual"
    TRIGGER = "trigger"


class Lifetime(str, enum.Enum):
    LEASE = "lease"
    WORKSPACE = "workspace"


class LinkKind(str, enum.Enum):
    ISSUE = "issue"
    PR = "pr"
    CI = "ci"


class ListStatus(str, enum.Enum):
    WORKING = "working"
    PROCESS_RUNNING = "process-running"
    PARENT_WORKING = "parent-working"
    NEEDS_INPUT = "needs-input"
    READY = "ready"
    STOPPED = "stopped"
    FAILED = "failed"
    STARTING = "starting"
    PREPARING = "preparing"
    RESTORING = "restoring"
    UPDATING = "updating"
    RECONCILING = "reconciling"
    STOPPING = "stopping"
    REMOVING = "removing"
    MOVING = "moving"
    QUEUED = "queued"
    BLOCKED = "blocked"
    PREPARATION_BLOCKED = "preparation-blocked"
    WAITING = "waiting"
    ASLEEP = "asleep"
    INACTIVE = "inactive"
    FINISHED = "finished"


class Load(str, enum.Enum):
    MEMORY = "memory"


class LockMode(str, enum.Enum):
    PERMIT = "permit"
    READ = "read"
    WRITE = "write"


class LogEntryEventKind(str, enum.Enum):
    CREATED = "created"
    READY = "ready"
    SETUP_FAILED = "setup_failed"
    COMPLETED = "completed"
    UNDONE = "undone"
    REMOVAL_STARTED = "removal_started"
    REMOVED = "removed"
    RETAINED = "retained"
    BRANCH_CHANGED = "branch_changed"
    REVIEW_READY = "review_ready"
    REVIEW_CLEARED = "review_cleared"
    BASE_CHANGED = "base_changed"
    PARENT_CHANGED = "parent_changed"
    LINKED = "linked"
    UNLINKED = "unlinked"
    AGENT_STATE = "agent_state"
    ITEM_CHANGED = "item_changed"
    ITEM_ACTIVITY = "item_activity"
    DEMO_STARTED = "demo_started"
    DEMO_STOPPED = "demo_stopped"
    SIMULATOR_ACQUIRED = "simulator_acquired"
    SIMULATOR_RELEASED = "simulator_released"
    RENAMED = "renamed"
    RESTORED = "restored"
    AGENT_STARTED = "agent_started"
    AGENT_STOPPED = "agent_stopped"
    AGENT_EXITED = "agent_exited"
    WAKE_FAILED = "wake_failed"
    RESTORE_FAILED = "restore_failed"
    THREAD_OPENED = "thread_opened"
    THREAD_POSTED = "thread_posted"
    THREAD_FORWARDED = "thread_forwarded"
    THREAD_RESOLVED = "thread_resolved"
    APPROVAL_REQUESTED = "approval_requested"
    APPROVAL_DECIDED = "approval_decided"
    GATE_DECIDED = "gate_decided"
    ALERT_SENT = "alert_sent"
    OUTPUTS_RESET = "outputs_reset"
    PROGRESS_CHANGED = "progress_changed"
    BLOCKER_ADDED = "blocker_added"
    BLOCKER_REMOVED = "blocker_removed"
    BLOCKER_CLEARED = "blocker_cleared"
    CHILD_CREATED = "child_created"
    CHILD_REMOVED = "child_removed"
    ABSORBED = "absorbed"
    ABSORBED_SPACE = "absorbed_space"
    CONVERTED = "converted"
    JOB_ENDED = "job_ended"
    COMMAND_RAN = "command_ran"
    NO_MERGE_RUNS = "no_merge_runs"
    CI_CANCELLED = "ci_cancelled"


class LogEntryType(str, enum.Enum):
    FILE = "file"
    SHOAL = "shoal"
    TURN = "turn"


class Measured(str, enum.Enum):
    """Whose memory a reading measured."""
    MACHINE = "machine"
    WORK = "work"


class MergeMethod(str, enum.Enum):
    MERGE = "merge"
    REBASE = "rebase"
    SQUASH = "squash"


class MilestoneChange1(str, enum.Enum):
    CLEAR = "clear"


class MissingReading(str, enum.Enum):
    """A reading admission needs and could not take."""
    MEMORY = "memory"
    WORK_MEMORY = "work_memory"
    CPU = "cpu"


class MovePhase(str, enum.Enum):
    WAITING = "waiting"
    PACKING = "packing"
    DELIVERING = "delivering"
    SETTLING = "settling"
    DELIVERED = "delivered"


class NativePressure(str, enum.Enum):
    """A memory pressure level past normal that macOS reports."""
    WARNING = "warning"
    CRITICAL = "critical"


class OfferKind(str, enum.Enum):
    SURFACE = "surface"
    CHOICES = "choices"


class Opening(str, enum.Enum):
    DENY = "deny"
    PROPOSE = "propose"
    GATE = "gate"
    DIRECT = "direct"


class OtherRepositories(str, enum.Enum):
    DENY = "deny"
    PROPOSE = "propose"
    GATE = "gate"
    DIRECT = "direct"


class Outcome(str, enum.Enum):
    """How a resolve settles a thread."""
    ANSWERED = "answered"
    DONE = "done"
    FIXED = "fixed"
    FALSE_POSITIVE = "false_positive"
    WONT_FIX = "wont_fix"
    DEFERRED = "deferred"
    DUPLICATE = "duplicate"
    WITHDRAWN = "withdrawn"


class OutcomeKind(str, enum.Enum):
    ANSWERED = "answered"
    DONE = "done"
    FIXED = "fixed"
    FALSE_POSITIVE = "false-positive"
    WONT_FIX = "wont-fix"
    DEFERRED = "deferred"
    DUPLICATE = "duplicate"
    WITHDRAWN = "withdrawn"
    CLOSED = "closed"
    DISMISSED = "dismissed"


class PermissionKey(str, enum.Enum):
    ISSUE_OPEN = "issue_open"
    PR_OPEN = "pr_open"
    ISSUE_OTHER_REPOSITORIES = "issue_other_repositories"
    MERGE = "merge"
    PUSH = "push"
    API_WRITES = "api_writes"
    DAEMON = "daemon"
    ADMIN = "admin"
    SKIP_QUEUE = "skip_queue"
    USER_HOLDS = "user_holds"
    NOTIFICATIONS = "notifications"
    DECIDE = "decide"
    CI_APPROVE = "ci_approve"
    PR_REVIEW = "pr_review"
    TRIGGERS = "triggers"
    SKILLS = "skills"
    LABELS = "labels"
    READ_ANY_SPACE = "read_any_space"
    CONTROL_ANY_SPACE = "control_any_space"
    AGENT_TOOL_CALLS = "agent_tool_calls"
    READ_STORE = "read_store"


class PermissionSource(str, enum.Enum):
    MODE = "mode"
    GIVEN = "given"
    PARENT = "parent"


class PreparationWaitFor(str, enum.Enum):
    BLOCKERS = "blockers"
    BASE = "base"
    COPY = "copy"
    DISK = "disk"
    STOPPED = "stopped"


class PresenceState(str, enum.Enum):
    PREPARING = "preparing"
    READY = "ready"
    STOPPING = "stopping"
    UPDATING = "updating"
    RECONCILING = "reconciling"
    RESTORING = "restoring"
    REMOVING = "removing"
    FAILED = "failed"
    MOVING = "moving"


class Preset(str, enum.Enum):
    SERVER = "server"
    WEB = "web"
    SIMULATOR = "simulator"


class PressureReadingSignal(str, enum.Enum):
    IN_USE = "in_use"
    FULL_STALL = "full_stall"
    CRITICAL_LEVEL = "critical_level"


class Pushes(str, enum.Enum):
    DENY = "deny"
    PROPOSE = "propose"
    GATE = "gate"
    DIRECT = "direct"


class Question(str, enum.Enum):
    READ = "read"
    CONTROL = "control"


class QueueKind(str, enum.Enum):
    LAUNCH = "launch"
    RESTORE = "restore"
    JOB = "job"
    COMMAND = "command"
    SEED_BUILD = "seed_build"


class QueueState(str, enum.Enum):
    QUEUED = "queued"
    STARTING = "starting"
    FAILED = "failed"


class ReactionName(str, enum.Enum):
    PLUS_1 = "+1"
    MINUS_1 = "-1"
    LAUGH = "laugh"
    HOORAY = "hooray"
    CONFUSED = "confused"
    HEART = "heart"
    ROCKET = "rocket"
    EYES = "eyes"


class RecipientsKind(str, enum.Enum):
    UP = "up"
    SPACE = "space"
    SPACES = "spaces"


class RecordKind(str, enum.Enum):
    REPOSITORY = "repository"
    SPACE = "space"
    LINK = "link"
    SESSIONS = "sessions"
    THREAD = "thread"
    APPROVAL = "approval"
    ALERT = "alert"
    LOG_ENTRY = "log_entry"
    OPEN_ITEMS = "open_items"
    OPEN_ITEM = "open_item"


class ReferenceTarget(str, enum.Enum):
    ENTITIES = "entities"
    CODE = "code"


class Relation(str, enum.Enum):
    ASSIGNED = "assigned"
    OPENED = "opened"
    RELATED = "related"


class ResolutionOutcome(str, enum.Enum):
    ANSWERED = "answered"
    DONE = "done"
    FIXED = "fixed"
    FALSE_POSITIVE = "false-positive"
    WONT_FIX = "wont-fix"
    DEFERRED = "deferred"
    DUPLICATE = "duplicate"
    WITHDRAWN = "withdrawn"
    CLOSED = "closed"
    DISMISSED = "dismissed"


class ResourceKind(str, enum.Enum):
    SEMAPHORE = "semaphore"
    RWLOCK = "rwlock"
    REPO = "repo"


class Resumable(str, enum.Enum):
    SAVED = "saved"
    DONE = "done"
    FAILED_LAUNCH = "failed_launch"


class ReviewState(str, enum.Enum):
    PENDING = "pending"
    FINISHED = "finished"
    CANCELLED = "cancelled"


class ReviewState2(str, enum.Enum):
    NONE = "none"
    COMMENTED = "commented"
    APPROVED = "approved"
    CHANGES_REQUESTED = "changes_requested"


class RunEnd(str, enum.Enum):
    FINISHED = "finished"
    STOPPED = "stopped"


class Sender(str, enum.Enum):
    USER = "user"
    SPACE = "space"
    SHOAL = "shoal"


class ServiceLimit(str, enum.Enum):
    RATE_LIMITED = "rate_limited"
    EXHAUSTED = "exhausted"


class SettlingOutcome(str, enum.Enum):
    FALSE_POSITIVE = "false-positive"
    WONT_FIX = "wont-fix"
    DEFERRED = "deferred"
    WITHDRAWN = "withdrawn"


class Severity(str, enum.Enum):
    BLOCKER = "blocker"
    SHOULD_FIX = "should-fix"
    NIT = "nit"


class ShoalEventKind(str, enum.Enum):
    DAEMON_STARTED = "daemon_started"
    DAEMON_STOPPED = "daemon_stopped"
    DAEMON_RESTARTED = "daemon_restarted"
    CONFIG_RELOADED = "config_reloaded"
    CLEANUP_RAN = "cleanup_ran"


class Side(str, enum.Enum):
    OPENER = "opener"
    HOLDER = "holder"


class SignalTarget(str, enum.Enum):
    WRAPPER = "wrapper"
    AGENT = "agent"


class SimulatorState(str, enum.Enum):
    CREATING = "creating"
    BOOTING = "booting"
    LEASED = "leased"
    IDLE = "idle"
    FAILED = "failed"


class Sleep(str, enum.Enum):
    TURN = "turn"
    PERMANENT = "permanent"
    MANUAL = "manual"


class SleepModeKind(str, enum.Enum):
    TURN = "turn"
    PERMANENT = "permanent"
    MANUAL = "manual"
    AWAKE = "awake"


class SnapshotState(str, enum.Enum):
    OPEN = "open"
    CLOSED = "closed"
    MERGED = "merged"
    WAITING = "waiting"
    RUNNING = "running"
    FAILED = "failed"
    FINISHED = "finished"
    CANCELLED = "cancelled"


class Source1(str, enum.Enum):
    STATE = "state"
    RECORD = "record"
    FORGE = "forge"


class SpaceStatusKind(str, enum.Enum):
    WORKSPACE = "workspace"
    CHAT = "chat"


class SpaceTask(str, enum.Enum):
    SEED_BUILD = "seed_build"
    CI_JOB = "ci_job"


class StartKind(str, enum.Enum):
    LAUNCH = "launch"
    RESTORE = "restore"


class StatusReplyKind(str, enum.Enum):
    LIVE = "live"
    REPORTED = "reported"


class StepState(str, enum.Enum):
    PENDING = "pending"
    ACTIVE = "active"
    DONE = "done"


class ThreadHoldBy(str, enum.Enum):
    USER = "user"
    SPACE = "space"
    REVIEW = "review"


class ThreadKind(str, enum.Enum):
    QUESTION = "question"
    REQUEST = "request"
    REVIEW = "review"


class ThreadState(str, enum.Enum):
    OPEN = "open"
    RESOLVED = "resolved"
    ALL = "all"


class Tier(str, enum.Enum):
    """`docs/reference/queue.md` defines each tier. The variants keep their
    order: a later tier starts first."""
    CONFLICTING = "conflicting"
    NEW = "new"
    STARTED = "started"
    FINISHING = "finishing"
    CHECKING = "checking"


class ToolCalls(str, enum.Enum):
    DENY = "deny"
    PROPOSE = "propose"
    GATE = "gate"
    DIRECT = "direct"


class Topic(str, enum.Enum):
    REPOSITORIES = "repositories"
    SPACES = "spaces"
    LINKS = "links"
    SESSIONS = "sessions"
    THREADS = "threads"
    APPROVALS = "approvals"
    ALERTS = "alerts"


class Trigger1(str, enum.Enum):
    OTHER = "other"


class TurnFailure(str, enum.Enum):
    RATE_LIMITED = "rate_limited"
    OVERLOADED = "overloaded"
    SERVER_ERROR = "server_error"
    OTHER = "other"


class Unreportable(str, enum.Enum):
    MEASURE = "measure"
    REPORT = "report"


class UpdateKind(str, enum.Enum):
    COMMENT = "comment"
    CI_COMPLETED = "ci_completed"
    MERGE_CONFLICT = "merge_conflict"
    CLOSED = "closed"
    MERGED = "merged"
    REOPENED = "reopened"
    EDITED = "edited"
    LOOKUP_FAILED = "lookup_failed"
    BASE_MERGED = "base_merged"
    ASSIGNED = "assigned"


class UpdateKind2(str, enum.Enum):
    SNAPSHOT = "snapshot"
    CHANGED = "changed"
    REMOVED = "removed"
    ENDED = "ended"


class Weight(str, enum.Enum):
    LIGHT = "light"
    HEAVY = "heavy"


class WorkdirKind(str, enum.Enum):
    WORKTREE = "worktree"
    CHECKOUT = "checkout"
    ROOT_DIR = "root_dir"


class WorkspaceState(str, enum.Enum):
    PREPARING = "preparing"
    READY = "ready"
    STOPPING = "stopping"
    REMOVING = "removing"
    RECONCILING = "reconciling"
    RESTORING = "restoring"
    UPDATING = "updating"
    FAILED = "failed"


@dataclasses.dataclass(frozen=True)
class AbsorbEvent:
    space: SpaceRef
    carried: Optional[List[str]] = None
    children: Optional[List[SpaceRef]] = None
    files: Optional[List[str]] = None
    links: Optional[List[str]] = None
    method: Optional[MergeMethod] = None
    threads: Optional[List[ItemNumber]] = None


@dataclasses.dataclass(frozen=True)
class AcquirerAgent:
    _tag = ("kind", "agent")
    space_id: SpaceId
    kind: Literal["agent"] = "agent"


@dataclasses.dataclass(frozen=True)
class AcquirerDemo:
    _tag = ("kind", "demo")
    execution_id: ExecutionId
    kind: Literal["demo"] = "demo"


@dataclasses.dataclass(frozen=True)
class AcquirerUser:
    _tag = ("kind", "user")
    kind: Literal["user"] = "user"


@dataclasses.dataclass(frozen=True)
class ActionSpecification:
    """An action a permission held back, bound to what it does, such as a
    command with its arguments: another action needs another decision."""
    action: str
    detail: Optional[str] = None
    """What the decider reads besides the action, such as a skill's diff,
    which the approval binds too."""
    repository: Optional[RepositoryId] = None
    space: Optional[SpaceId] = None
    """The space outside the requester's subtree the action reaches, by ID,
    which a `control_any_space` approval binds: a number may name another
    space later."""
    worktree: Optional[WorktreeId] = None
    """The worktree the action reaches, by ID, which a `read_any_space` or
    `control_any_space` approval binds when no space the caller reaches
    has access to it."""


@dataclasses.dataclass(frozen=True)
class AgentActivity:
    state: ActivityState
    agent: Optional[Agent] = None
    since: Optional[UnixTime] = None
    thread: Optional[ItemNumber] = None
    """The thread a running agent works for, which its edits go to."""
    turn: Optional[_codec.Wide] = None
    """The turn a running agent is in, as its space counts the turns its
    agents started; unknown until the agent reports one."""


@dataclasses.dataclass(frozen=True)
class AgentEvent:
    name: Agent
    cause: Optional[EndCause] = None
    """What stopped it, on a stop; absent where the stop's cause is not
    known, as for one a wrapper of an earlier release reported."""
    execution_id: Optional[ExecutionId] = None
    exit_code: Optional[int] = None
    mode: Optional[str] = None
    """The mode it runs in, which tells a heavy agent from a light one;
    null for an agent whose execution was gone when Shoal began keeping
    it."""
    oom_kills: Optional[_codec.Wide] = None
    source: Optional[LaunchSource] = None


@dataclasses.dataclass(frozen=True)
class AgentRestart:
    change: Optional[PermissionChange] = None
    in_place: Optional[bool] = None
    sequential: Optional[bool] = None
    """One at a time with the other sequential restarts the daemon holds,
    each at least the admission stagger after the previous start."""
    wait: Optional[bool] = None


@dataclasses.dataclass(frozen=True)
class AgentStageAsleep:
    _tag = ("state", "asleep")
    cause: EndCause
    state: Literal["asleep"] = "asleep"


@dataclasses.dataclass(frozen=True)
class AgentStageFailed:
    _tag = ("state", "failed")
    state: Literal["failed"] = "failed"


@dataclasses.dataclass(frozen=True)
class AgentStageNone:
    _tag = ("state", "none")
    state: Literal["none"] = "none"


@dataclasses.dataclass(frozen=True)
class AgentStageQueued:
    _tag = ("state", "queued")
    start: StartKind
    state: Literal["queued"] = "queued"


@dataclasses.dataclass(frozen=True)
class AgentStageRestarting:
    _tag = ("state", "restarting")
    state: Literal["restarting"] = "restarting"


@dataclasses.dataclass(frozen=True)
class AgentStageRunning:
    _tag = ("state", "running")
    state: Literal["running"] = "running"
    turn: Optional[AgentState] = None


@dataclasses.dataclass(frozen=True)
class AgentStageStarting:
    _tag = ("state", "starting")
    start: StartKind
    state: Literal["starting"] = "starting"


@dataclasses.dataclass(frozen=True)
class AgentStageStopped:
    _tag = ("state", "stopped")
    state: Literal["stopped"] = "stopped"
    cause: Optional[EndCause] = None


@dataclasses.dataclass(frozen=True)
class AgentStageUnknown:
    _tag = ("state", "unknown")
    state: Literal["unknown"] = "unknown"


@dataclasses.dataclass(frozen=True)
class AgentStateEvent:
    state: Optional[AgentState] = None


@dataclasses.dataclass(frozen=True)
class AgentStatus:
    since: UnixTime
    state: AgentState
    prompt_cache_expires_at: Optional[UnixTime] = None


@dataclasses.dataclass(frozen=True)
class Alert:
    created_at: UnixTime
    id: _codec.Wide
    """Its number, which selects it while it is unread, and which a hub
    gives again some time after it is read."""
    kind: AlertKind
    message: str
    read: bool
    sender: Sender
    seq: _codec.Wide
    """Its place in the order its machine recorded alerts in, which never
    goes back, as a renumbered or reused number may."""
    files: Optional[List[SentFile]] = None
    machine: Optional[Machine] = None
    number: Optional[SpaceNumber] = None
    recipient: Optional[AlertRecipient] = None
    references: Optional[List[Mention]] = None
    """The entities its message references with `[[selector]]`, in its
    recipient's numbering."""
    space: Optional[SpaceName] = None
    space_id: Optional[SpaceId] = None


@dataclasses.dataclass(frozen=True)
class AlertEvent:
    message: str
    alerts: Optional[List[_codec.Wide]] = None


@dataclasses.dataclass(frozen=True)
class AlertRecipient:
    """The space an alert is for: with its number and name while this machine
    keeps the space's record, and by its ID alone once the space is removed."""
    id: SpaceId
    name: Optional[SpaceName] = None
    number: Optional[SpaceNumber] = None


@dataclasses.dataclass(frozen=True)
class AlertsOfEvery:
    _tag = ("kind", "every")
    kind: Literal["every"] = "every"


@dataclasses.dataclass(frozen=True)
class AlertsOfSpace:
    _tag = ("kind", "space")
    space: SpaceSelector
    kind: Literal["space"] = "space"


@dataclasses.dataclass(frozen=True)
class Answer:
    action: str
    post: Optional[_codec.Wide] = None
    """The post whose surface it answers. A new post without one answers
    the latest surface the other side posted."""
    values: Optional[Dict[str, Any]] = None
    """A new post's values by input key; a recorded answer's whole context
    of the action, as its event carries it."""


@dataclasses.dataclass(frozen=True)
class ApprovalEvent:
    item: int
    number: str
    space_number: SpaceNumber
    status: DecisionStatus
    subject: str
    target: str


@dataclasses.dataclass(frozen=True)
class ApprovalRequest:
    active: bool
    """False for workspace grants retained after release."""
    created_at: UnixTime
    item: int
    lifetime: Lifetime
    name: str
    reason: str
    selector: str
    space_id: SpaceId
    space_number: SpaceNumber
    specification: Specification
    status: DecisionStatus
    target: Target
    decidable: Optional[bool] = None
    """Whether the caller that read the pending request may decide it, as
    the daemon checks a decision; set on each answer, never stored."""
    decided_at: Optional[UnixTime] = None
    decider: Optional[SpaceId] = None
    gate: Optional[GateStep] = None
    key: Optional[str] = None
    operation: Optional[str] = None
    """The operation pushing what the user approved, which decides the
    request once the push is done; approving again waits until it ends."""
    repository_id: Optional[RepositoryId] = None
    routed: Optional[bool] = None
    space: Optional[SpaceName] = None
    """The space's name, which the daemon records with the request; none
    before it does, and in a record made before requests kept it."""
    space_removed: Optional[bool] = None
    url: Optional[ItemRef] = None
    warnings: Optional[List[str]] = None


@dataclasses.dataclass(frozen=True)
class AskingSpace:
    question: Question
    space: SpaceId


@dataclasses.dataclass(frozen=True)
class AskingWorktree:
    question: Question
    worktree: WorktreeId


@dataclasses.dataclass(frozen=True)
class Asleep:
    """An asleep agent comes back on its own through the agent queue, unlike a
    stopped one, which waits for `shoal resume`."""
    cause: EndCause
    between_turns: Optional[bool] = None
    held: Optional[HeldBy] = None
    keeps: Optional[List[KeptLease]] = None
    oom_kills: Optional[OomBackoff] = None
    """The OOM kills of its agent since it last finished a turn, which name
    the sleep instead of its cause."""
    readings: Optional[bool] = None


@dataclasses.dataclass(frozen=True)
class AttachedFileMachine:
    attached_by: Attacher
    bytes: _codec.Wide
    created_at: UnixTime
    id: _codec.Wide
    name: str
    source: FileSource
    space: AttachedTo
    machine: str
    expires_at: Optional[UnixTime] = None
    session: Optional[SessionCopy] = None
    title: Optional[str] = None


@dataclasses.dataclass(frozen=True)
class AttachedFilePath:
    attached_by: Attacher
    bytes: _codec.Wide
    created_at: UnixTime
    id: _codec.Wide
    name: str
    source: FileSource
    space: AttachedTo
    path: str
    expires_at: Optional[UnixTime] = None
    session: Optional[SessionCopy] = None
    title: Optional[str] = None


@dataclasses.dataclass(frozen=True)
class AttachedTo:
    id: SpaceId
    name: SpaceName


@dataclasses.dataclass(frozen=True)
class AttacherAgent:
    _tag = ("kind", "agent")
    agent: Agent
    execution: ExecutionId
    kind: Literal["agent"] = "agent"
    session: Optional[AgentSessionId] = None


@dataclasses.dataclass(frozen=True)
class AttacherUser:
    _tag = ("kind", "user")
    kind: Literal["user"] = "user"


@dataclasses.dataclass(frozen=True)
class Attachment:
    path: str
    alt: Optional[str] = None


@dataclasses.dataclass(frozen=True)
class Bare:
    repository_id: Optional[RepositoryId] = None


@dataclasses.dataclass(frozen=True)
class Base:
    commit: CommitId
    reference: Optional[str] = None


@dataclasses.dataclass(frozen=True)
class BlockerEvent:
    kind: BlockerKind
    name: str
    reason: str
    target: str
    cleared: Optional[str] = None
    lookup_failed: Optional[str] = None
    step: Optional[str] = None


@dataclasses.dataclass(frozen=True)
class Capacity:
    heavy_free: int
    """The heavy agents its admission would start now: at most one while
    memory protection paces starts, and otherwise each start its count
    and disk allow. None while its memory reads anything but healthy."""
    heavy_waiting: int
    light_free: bool
    agents: Optional[List[str]] = None
    at_risk: Optional[bool] = None
    away: Optional[bool] = None
    default_agent: Optional[str] = None
    labels: Optional[Dict[str, List[Source]]] = None
    max_heavy_agents: Optional[int] = None
    """Its `max_heavy_agents` when fixed, `0` for a machine that runs no
    heavy agents; none under `dynamic`."""
    memory_free: Optional[_codec.Wide] = None
    """The bytes of memory new work may use before its warning threshold,
    beside what its running work is expected to use; none while it
    reads none."""
    modes: Optional[List[Mode]] = None
    paused: Optional[UnixTime] = None
    repositories: Optional[List[Registered]] = None


@dataclasses.dataclass(frozen=True)
class ChainedMode:
    """The mode a space's agent started in, with the values its `--permission`
    gave, in the chain of a chat without a repository from the top of its
    tree down to it, each narrowed by the one above."""
    given: PermissionsConfig
    mode: Optional[str] = None


@dataclasses.dataclass(frozen=True)
class ChangedOnBothSides:
    files: List[str]
    head: CommitId
    target: str
    target_commit: CommitId


@dataclasses.dataclass(frozen=True)
class Check:
    complete: bool
    name: str
    state: CheckState


@dataclasses.dataclass(frozen=True)
class CheckResult:
    name: str
    result: CheckState
    description: Optional[str] = None


@dataclasses.dataclass(frozen=True)
class CheckoutCreated:
    _tag = ("state", "created")
    base: Base
    git_dir: str
    """Git's per-worktree admin directory, whose owner marker verifies
    the worktree was not moved or replaced."""
    state: Literal["created"] = "created"


@dataclasses.dataclass(frozen=True)
class CheckoutPending:
    _tag = ("state", "pending")
    state: Literal["pending"] = "pending"
    base: Optional[Base] = None
    git_dir: Optional[str] = None


@dataclasses.dataclass(frozen=True)
class CheckoutSync:
    repository_id: RepositoryId
    error: Optional[str] = None
    failing_since: Optional[UnixTime] = None
    synced_at: Optional[UnixTime] = None


@dataclasses.dataclass(frozen=True)
class CiCancelEvent:
    commit: CommitId
    pr: str
    runs: List[str]


@dataclasses.dataclass(frozen=True)
class ClaimAgentRunning:
    _tag = ("claim", "agent_running")
    claim: Literal["agent_running"] = "agent_running"


@dataclasses.dataclass(frozen=True)
class ClaimAgentSaved:
    _tag = ("claim", "agent_saved")
    claim: Literal["agent_saved"] = "agent_saved"


@dataclasses.dataclass(frozen=True)
class ClaimAncestorCompleted:
    _tag = ("claim", "ancestor_completed")
    id: SpaceId
    name: SpaceName
    claim: Literal["ancestor_completed"] = "ancestor_completed"


@dataclasses.dataclass(frozen=True)
class ClaimCompleted:
    _tag = ("claim", "completed")
    claim: Literal["completed"] = "completed"


@dataclasses.dataclass(frozen=True)
class ClaimContainers:
    _tag = ("claim", "containers")
    claim: Literal["containers"] = "containers"


@dataclasses.dataclass(frozen=True)
class ClaimConverting:
    _tag = ("claim", "converting")
    claim: Literal["converting"] = "converting"


@dataclasses.dataclass(frozen=True)
class ClaimCoordinatorRunning:
    _tag = ("claim", "coordinator_running")
    claim: Literal["coordinator_running"] = "coordinator_running"


@dataclasses.dataclass(frozen=True)
class ClaimHeld:
    _tag = ("claim", "held")
    claim: Literal["held"] = "held"


@dataclasses.dataclass(frozen=True)
class ClaimIssue:
    _tag = ("claim", "issue")
    claim: Literal["issue"] = "issue"


@dataclasses.dataclass(frozen=True)
class ClaimMergeRuns:
    _tag = ("claim", "merge_runs")
    claim: Literal["merge_runs"] = "merge_runs"


@dataclasses.dataclass(frozen=True)
class ClaimPermits:
    _tag = ("claim", "permits")
    claim: Literal["permits"] = "permits"


@dataclasses.dataclass(frozen=True)
class ClaimPrProposal:
    _tag = ("claim", "pr_proposal")
    claim: Literal["pr_proposal"] = "pr_proposal"


@dataclasses.dataclass(frozen=True)
class ClaimPrWatch:
    _tag = ("claim", "pr_watch")
    claim: Literal["pr_watch"] = "pr_watch"


@dataclasses.dataclass(frozen=True)
class ClaimPushRequest:
    _tag = ("claim", "push_request")
    claim: Literal["push_request"] = "push_request"


@dataclasses.dataclass(frozen=True)
class ClaimQueuedAgent:
    _tag = ("claim", "queued_agent")
    claim: Literal["queued_agent"] = "queued_agent"


@dataclasses.dataclass(frozen=True)
class ClaimRunningCommands:
    _tag = ("claim", "running_commands")
    claim: Literal["running_commands"] = "running_commands"


@dataclasses.dataclass(frozen=True)
class ClaimSimulators:
    _tag = ("claim", "simulators")
    claim: Literal["simulators"] = "simulators"


@dataclasses.dataclass(frozen=True)
class ClaimTask:
    _tag = ("claim", "task")
    claim: Literal["task"] = "task"


@dataclasses.dataclass(frozen=True)
class ClaimWaitingThread:
    _tag = ("claim", "waiting_thread")
    claim: Literal["waiting_thread"] = "waiting_thread"


@dataclasses.dataclass(frozen=True)
class ClassifiedConnected:
    _tag = ("reason", "connected")
    availability: Availability
    percent: int
    reason: Literal["connected"] = "connected"


@dataclasses.dataclass(frozen=True)
class ClassifiedNew:
    _tag = ("reason", "new")
    availability: Availability
    reason: Literal["new"] = "new"
    battery: Optional[bool] = None


@dataclasses.dataclass(frozen=True)
class ClassifiedSet:
    _tag = ("reason", "set")
    availability: Availability
    reason: Literal["set"] = "set"


@dataclasses.dataclass(frozen=True)
class CleanupReasonAgentRunning:
    _tag = ("reason", "agent_running")
    reason: Literal["agent_running"] = "agent_running"


@dataclasses.dataclass(frozen=True)
class CleanupReasonAncestorCompleted:
    _tag = ("reason", "ancestor_completed")
    workspace: SpaceName
    reason: Literal["ancestor_completed"] = "ancestor_completed"


@dataclasses.dataclass(frozen=True)
class CleanupReasonAwaitsResume:
    _tag = ("reason", "awaits_resume")
    reason: Literal["awaits_resume"] = "awaits_resume"


@dataclasses.dataclass(frozen=True)
class CleanupReasonCompleted:
    _tag = ("reason", "completed")
    reason: Literal["completed"] = "completed"
    integrated: Optional[bool] = None


@dataclasses.dataclass(frozen=True)
class CleanupReasonContainers:
    _tag = ("reason", "containers")
    reason: Literal["containers"] = "containers"


@dataclasses.dataclass(frozen=True)
class CleanupReasonConverting:
    _tag = ("reason", "converting")
    reason: Literal["converting"] = "converting"


@dataclasses.dataclass(frozen=True)
class CleanupReasonDirectoryProcesses:
    _tag = ("reason", "directory_processes")
    processes: List[str]
    reason: Literal["directory_processes"] = "directory_processes"


@dataclasses.dataclass(frozen=True)
class CleanupReasonDirty:
    _tag = ("reason", "dirty")
    reason: Literal["dirty"] = "dirty"


@dataclasses.dataclass(frozen=True)
class CleanupReasonHeld:
    _tag = ("reason", "held")
    reason: Literal["held"] = "held"


@dataclasses.dataclass(frozen=True)
class CleanupReasonIdle:
    _tag = ("reason", "idle")
    minutes: _codec.Wide
    reason: Literal["idle"] = "idle"


@dataclasses.dataclass(frozen=True)
class CleanupReasonIdleDisabled:
    _tag = ("reason", "idle_disabled")
    reason: Literal["idle_disabled"] = "idle_disabled"


@dataclasses.dataclass(frozen=True)
class CleanupReasonInspectionFailed:
    _tag = ("reason", "inspection_failed")
    error: str
    reason: Literal["inspection_failed"] = "inspection_failed"


@dataclasses.dataclass(frozen=True)
class CleanupReasonIssue:
    _tag = ("reason", "issue")
    reason: Literal["issue"] = "issue"


@dataclasses.dataclass(frozen=True)
class CleanupReasonMergeRuns:
    _tag = ("reason", "merge_runs")
    reason: Literal["merge_runs"] = "merge_runs"


@dataclasses.dataclass(frozen=True)
class CleanupReasonMissingDirectory:
    _tag = ("reason", "missing_directory")
    reason: Literal["missing_directory"] = "missing_directory"


@dataclasses.dataclass(frozen=True)
class CleanupReasonNotReady:
    _tag = ("reason", "not_ready")
    state: WorkspaceState
    reason: Literal["not_ready"] = "not_ready"


@dataclasses.dataclass(frozen=True)
class CleanupReasonParentAgentRunning:
    _tag = ("reason", "parent_agent_running")
    reason: Literal["parent_agent_running"] = "parent_agent_running"


@dataclasses.dataclass(frozen=True)
class CleanupReasonPermits:
    _tag = ("reason", "permits")
    reason: Literal["permits"] = "permits"


@dataclasses.dataclass(frozen=True)
class CleanupReasonPrProposal:
    _tag = ("reason", "pr_proposal")
    reason: Literal["pr_proposal"] = "pr_proposal"


@dataclasses.dataclass(frozen=True)
class CleanupReasonPrWatch:
    _tag = ("reason", "pr_watch")
    reason: Literal["pr_watch"] = "pr_watch"


@dataclasses.dataclass(frozen=True)
class CleanupReasonPushRequest:
    _tag = ("reason", "push_request")
    reason: Literal["push_request"] = "push_request"


@dataclasses.dataclass(frozen=True)
class CleanupReasonQueuedAgent:
    _tag = ("reason", "queued_agent")
    reason: Literal["queued_agent"] = "queued_agent"


@dataclasses.dataclass(frozen=True)
class CleanupReasonRecovering:
    _tag = ("reason", "recovering")
    reason: Literal["recovering"] = "recovering"


@dataclasses.dataclass(frozen=True)
class CleanupReasonRunningCommands:
    _tag = ("reason", "running_commands")
    reason: Literal["running_commands"] = "running_commands"


@dataclasses.dataclass(frozen=True)
class CleanupReasonSimulators:
    _tag = ("reason", "simulators")
    reason: Literal["simulators"] = "simulators"


@dataclasses.dataclass(frozen=True)
class CleanupReasonSpacesBelow:
    _tag = ("reason", "spaces_below")
    reason: Literal["spaces_below"] = "spaces_below"


@dataclasses.dataclass(frozen=True)
class CleanupReasonTask:
    _tag = ("reason", "task")
    reason: Literal["task"] = "task"


@dataclasses.dataclass(frozen=True)
class CleanupReasonUnpushed:
    _tag = ("reason", "unpushed")
    commits: _codec.Wide
    reason: Literal["unpushed"] = "unpushed"


@dataclasses.dataclass(frozen=True)
class CleanupReasonWaitingThread:
    _tag = ("reason", "waiting_thread")
    reason: Literal["waiting_thread"] = "waiting_thread"


@dataclasses.dataclass(frozen=True)
class Cleared:
    cleared: _codec.Wide


@dataclasses.dataclass(frozen=True)
class CodeAt:
    path: str
    """The file or directory, relative to the worktree's root."""
    blob: Optional[str] = None
    lines: Optional[Lines] = None


@dataclasses.dataclass(frozen=True)
class CodeRef:
    id: _codec.Wide
    latest: CodeAt
    original: CodeAt
    space: ThreadSpace
    state: CodeState
    commit: Optional[CommitId] = None
    snippet: Optional[str] = None


@dataclasses.dataclass(frozen=True)
class CommandKeyArgv:
    argv: List[str]


@dataclasses.dataclass(frozen=True)
class CommandKeyNamed:
    named: str


@dataclasses.dataclass(frozen=True)
class CommandRanEvent:
    command: CommandKey
    duration_ms: _codec.Wide
    end: RunEnd
    peak: _codec.Wide
    estimate: Optional[Estimate] = None
    oom_killed: Optional[bool] = None
    predicted: Optional[Predicted] = None
    """The least admission counted it at while its prediction held, none
    where nothing predicted it."""
    stop: Optional[CommandStop] = None
    """What Shoal stopped it for, none where Shoal did not stop it."""


@dataclasses.dataclass(frozen=True)
class CommandStopDisplaced:
    _tag = ("cause", "displaced")
    cause: Literal["displaced"] = "displaced"
    by: Optional[Displacer] = None
    """The work that took it, none where the queue no longer names it."""


@dataclasses.dataclass(frozen=True)
class CommandStopLongPause:
    _tag = ("cause", "long_pause")
    cause: Literal["long_pause"] = "long_pause"


@dataclasses.dataclass(frozen=True)
class CommandStopProtection:
    _tag = ("cause", "protection")
    reading: PressureReading
    cause: Literal["protection"] = "protection"


@dataclasses.dataclass(frozen=True)
class Completion:
    cleanup: bool
    head: CommitId
    integrated: bool
    error: Optional[str] = None
    results: Optional[List[HandedBack]] = None
    summary: Optional[str] = None


@dataclasses.dataclass(frozen=True)
class ContainerProject:
    acquirer: Acquirer
    compose: str
    """The Compose file it started from, relative to the worktree."""
    project: str
    runtime: ContainerRuntime
    state: ContainerState
    workspace_id: SpaceId
    error: Optional[str] = None
    reason: Optional[str] = None


@dataclasses.dataclass(frozen=True)
class CopiedFrom:
    commit: CommitId
    head: CommitId
    """That checkpoint's HEAD, and the commit that keeps its files."""
    index: str
    """The tree of the index it started with, which the checkpoint does not
    keep."""
    starting_checkpoint: CheckpointNumber
    checkpoint: Optional[CheckpointNumber] = None
    workspace: Optional[WorkspaceRef] = None


@dataclasses.dataclass(frozen=True)
class Definition:
    capacity: int
    resources: Dict[str, ResourceConfig]
    reason: Optional[str] = None


@dataclasses.dataclass(frozen=True)
class DeletionPlan:
    """What deleting a label would remove, as Shoal read it. Deleting it
    reads both again and refuses when either differs."""
    label: Identified
    uses: LabelUses


@dataclasses.dataclass(frozen=True)
class Demand:
    busy_seconds: _codec.Wide
    heavy_waiting: int


@dataclasses.dataclass(frozen=True)
class DemoEvent:
    name: str
    preset: Optional[Preset] = None
    udid: Optional[str] = None


@dataclasses.dataclass(frozen=True)
class DetailsApproval:
    _tag = ("kind", "approval")
    request: ApprovalRequest
    kind: Literal["approval"] = "approval"


@dataclasses.dataclass(frozen=True)
class DetailsHeld:
    _tag = ("kind", "held")
    held: Queued
    kind: Literal["held"] = "held"


@dataclasses.dataclass(frozen=True)
class DetailsOutsideReach:
    _tag = ("kind", "outside_reach")
    asking: List[Asking]
    kind: Literal["outside_reach"] = "outside_reach"


@dataclasses.dataclass(frozen=True)
class DetailsProtocolMismatch:
    _tag = ("kind", "protocol_mismatch")
    client: str
    server: str
    kind: Literal["protocol_mismatch"] = "protocol_mismatch"


@dataclasses.dataclass(frozen=True)
class DiffSummary:
    deletions: _codec.Wide
    files_changed: _codec.Wide
    insertions: _codec.Wide


@dataclasses.dataclass(frozen=True)
class Displacer:
    """Work that took a running command's memory."""
    work: DisplacingWork
    space: Optional[SpaceRef] = None


@dataclasses.dataclass(frozen=True)
class Done:
    cleanup: bool
    head: CommitId
    integrated: bool


@dataclasses.dataclass(frozen=True)
class DuplicateApproval:
    approval: ItemNumber


@dataclasses.dataclass(frozen=True)
class DuplicateIssue:
    issue: ItemInput


@dataclasses.dataclass(frozen=True)
class Edit:
    add_assignees: List[str]
    add_labels: List[str]
    add_reviewers: List[str]
    attachments: List[Attachment]
    remove_assignees: List[str]
    remove_labels: List[str]
    remove_reviewers: List[str]
    base: Optional[BranchName] = None
    body: Optional[str] = None
    draft: Optional[bool] = None
    milestone: Optional[MilestoneChange] = None
    title: Optional[str] = None


@dataclasses.dataclass(frozen=True)
class Edit2:
    added: int
    author: EditAuthor
    kind: EditKind
    latest: CodeAt
    made_at: UnixTime
    number: int
    original: CodeAt
    removed: int
    space: ThreadSpace
    state: CodeState
    commit: Optional[CommitId] = None
    execution: Optional[ExecutionId] = None
    size: Optional[_codec.Wide] = None
    """In bytes."""
    thread: Optional[ItemNumber] = None
    turn: Optional[_codec.Wide] = None


@dataclasses.dataclass(frozen=True)
class EditDiff:
    added: int
    author: EditAuthor
    before: int
    """Counted from 0."""
    kind: EditKind
    latest: CodeAt
    made_at: UnixTime
    number: int
    original: CodeAt
    removed: int
    space: ThreadSpace
    state: CodeState
    added_lines: Optional[List[str]] = None
    commit: Optional[CommitId] = None
    cut: Optional[bool] = None
    execution: Optional[ExecutionId] = None
    removed_lines: Optional[List[str]] = None
    size: Optional[_codec.Wide] = None
    """In bytes."""
    thread: Optional[ItemNumber] = None
    turn: Optional[_codec.Wide] = None


@dataclasses.dataclass(frozen=True)
class EditEntry:
    at: UnixTime
    numbers: List[Tuple[int, int]]
    """The numbers of its edits in that space, as ranges from the first
    to the last."""
    space: ThreadSpace
    execution: Optional[ExecutionId] = None
    files: Optional[List[EntryFile]] = None
    more: Optional[MoreFiles] = None
    turn: Optional[_codec.Wide] = None


@dataclasses.dataclass(frozen=True)
class EndCauseBlocked:
    _tag = ("kind", "blocked")
    kind: Literal["blocked"] = "blocked"


@dataclasses.dataclass(frozen=True)
class EndCauseConversion:
    _tag = ("kind", "conversion")
    kind: Literal["conversion"] = "conversion"


@dataclasses.dataclass(frozen=True)
class EndCauseDaemonStop:
    _tag = ("kind", "daemon_stop")
    kind: Literal["daemon_stop"] = "daemon_stop"


@dataclasses.dataclass(frozen=True)
class EndCauseDemoReplaced:
    _tag = ("kind", "demo_replaced")
    name: str
    kind: Literal["demo_replaced"] = "demo_replaced"


@dataclasses.dataclass(frozen=True)
class EndCauseDemoStop:
    _tag = ("kind", "demo_stop")
    kind: Literal["demo_stop"] = "demo_stop"


@dataclasses.dataclass(frozen=True)
class EndCauseDiskSpace:
    _tag = ("kind", "disk_space")
    free_bytes: _codec.Wide
    path: str
    resume_gib: _codec.Wide
    stop_gib: _codec.Wide
    kind: Literal["disk_space"] = "disk_space"


@dataclasses.dataclass(frozen=True)
class EndCauseHandoff:
    _tag = ("kind", "handoff")
    kind: Literal["handoff"] = "handoff"


@dataclasses.dataclass(frozen=True)
class EndCauseIdleSleep:
    _tag = ("kind", "idle_sleep")
    kind: Literal["idle_sleep"] = "idle_sleep"


@dataclasses.dataclass(frozen=True)
class EndCauseJobRerun:
    _tag = ("kind", "job_rerun")
    cause: EndCause
    kind: Literal["job_rerun"] = "job_rerun"


@dataclasses.dataclass(frozen=True)
class EndCauseJobRunFinished:
    _tag = ("kind", "job_run_finished")
    kind: Literal["job_run_finished"] = "job_run_finished"


@dataclasses.dataclass(frozen=True)
class EndCauseJobUntaken:
    _tag = ("kind", "job_untaken")
    kind: Literal["job_untaken"] = "job_untaken"


@dataclasses.dataclass(frozen=True)
class EndCauseMachineDown:
    _tag = ("kind", "machine_down")
    kind: Literal["machine_down"] = "machine_down"


@dataclasses.dataclass(frozen=True)
class EndCauseMachinePause:
    _tag = ("kind", "machine_pause")
    kind: Literal["machine_pause"] = "machine_pause"


@dataclasses.dataclass(frozen=True)
class EndCauseMachineSleep:
    _tag = ("kind", "machine_sleep")
    kind: Literal["machine_sleep"] = "machine_sleep"


@dataclasses.dataclass(frozen=True)
class EndCauseMakingRoom:
    _tag = ("kind", "making_room")
    kind: Literal["making_room"] = "making_room"


@dataclasses.dataclass(frozen=True)
class EndCauseMoving:
    _tag = ("kind", "moving")
    kind: Literal["moving"] = "moving"


@dataclasses.dataclass(frozen=True)
class EndCauseOomKill:
    _tag = ("kind", "oom_kill")
    kind: Literal["oom_kill"] = "oom_kill"


@dataclasses.dataclass(frozen=True)
class EndCausePlaceClosed:
    _tag = ("kind", "place_closed")
    kind: Literal["place_closed"] = "place_closed"


@dataclasses.dataclass(frozen=True)
class EndCausePressure:
    _tag = ("kind", "pressure")
    load: Load
    kind: Literal["pressure"] = "pressure"
    reading: Optional[PressureReading] = None
    """The reading that passed its stop level, none for a CI job's stop."""


@dataclasses.dataclass(frozen=True)
class EndCauseRateLimited:
    _tag = ("kind", "rate_limited")
    kind: Literal["rate_limited"] = "rate_limited"


@dataclasses.dataclass(frozen=True)
class EndCauseRecoveryDisabled:
    _tag = ("kind", "recovery_disabled")
    kind: Literal["recovery_disabled"] = "recovery_disabled"


@dataclasses.dataclass(frozen=True)
class EndCauseRefused:
    _tag = ("kind", "refused")
    error: str
    kind: Literal["refused"] = "refused"


@dataclasses.dataclass(frozen=True)
class EndCauseRemoval:
    _tag = ("kind", "removal")
    kind: Literal["removal"] = "removal"


@dataclasses.dataclass(frozen=True)
class EndCauseRepair:
    _tag = ("kind", "repair")
    kind: Literal["repair"] = "repair"


@dataclasses.dataclass(frozen=True)
class EndCauseRestart:
    _tag = ("kind", "restart")
    kind: Literal["restart"] = "restart"


@dataclasses.dataclass(frozen=True)
class EndCauseRestartsElsewhere:
    _tag = ("kind", "restarts_elsewhere")
    kind: Literal["restarts_elsewhere"] = "restarts_elsewhere"


@dataclasses.dataclass(frozen=True)
class EndCauseRestoreCancelled:
    _tag = ("kind", "restore_cancelled")
    kind: Literal["restore_cancelled"] = "restore_cancelled"


@dataclasses.dataclass(frozen=True)
class EndCauseRestoreFailed:
    _tag = ("kind", "restore_failed")
    error: str
    kind: Literal["restore_failed"] = "restore_failed"


@dataclasses.dataclass(frozen=True)
class EndCauseShutdown:
    _tag = ("kind", "shutdown")
    kind: Literal["shutdown"] = "shutdown"


@dataclasses.dataclass(frozen=True)
class EndCauseSignal:
    _tag = ("kind", "signal")
    reached: SignalTarget
    signal: EndingSignal
    kind: Literal["signal"] = "signal"


@dataclasses.dataclass(frozen=True)
class EndCauseTakenOver:
    _tag = ("kind", "taken_over")
    kind: Literal["taken_over"] = "taken_over"


@dataclasses.dataclass(frozen=True)
class EndCauseTurnRetry:
    _tag = ("kind", "turn_retry")
    kind: Literal["turn_retry"] = "turn_retry"


@dataclasses.dataclass(frozen=True)
class EndCauseUnknown:
    _tag = ("kind", "unknown")
    kind: Literal["unknown"] = "unknown"


@dataclasses.dataclass(frozen=True)
class EndCauseUnrecorded:
    _tag = ("kind", "unrecorded")
    cause: EndCause
    kind: Literal["unrecorded"] = "unrecorded"


@dataclasses.dataclass(frozen=True)
class EndCauseUnreported:
    _tag = ("kind", "unreported")
    kind: Literal["unreported"] = "unreported"


@dataclasses.dataclass(frozen=True)
class EndCauseUserStop:
    _tag = ("kind", "user_stop")
    kind: Literal["user_stop"] = "user_stop"


@dataclasses.dataclass(frozen=True)
class EndCauseWalkedAway:
    _tag = ("kind", "walked_away")
    kind: Literal["walked_away"] = "walked_away"


@dataclasses.dataclass(frozen=True)
class EndCauseWorkDone:
    _tag = ("kind", "work_done")
    kind: Literal["work_done"] = "work_done"


@dataclasses.dataclass(frozen=True)
class EntityAlert:
    _tag = ("kind", "alert")
    number: _codec.Wide
    kind: Literal["alert"] = "alert"


@dataclasses.dataclass(frozen=True)
class EntityApproval:
    _tag = ("kind", "approval")
    number: ItemNumber
    kind: Literal["approval"] = "approval"


@dataclasses.dataclass(frozen=True)
class EntityItem:
    _tag = ("kind", "item")
    url: ItemRef
    kind: Literal["item"] = "item"


@dataclasses.dataclass(frozen=True)
class EntityItemPost:
    _tag = ("kind", "item_post")
    number: int
    url: ItemRef
    kind: Literal["item_post"] = "item_post"


@dataclasses.dataclass(frozen=True)
class EntityMachine:
    _tag = ("kind", "machine")
    id: MemberId
    name: str
    kind: Literal["machine"] = "machine"


@dataclasses.dataclass(frozen=True)
class EntityPrReview:
    _tag = ("kind", "pr_review")
    number: int
    url: ItemRef
    kind: Literal["pr_review"] = "pr_review"


@dataclasses.dataclass(frozen=True)
class EntityRepository:
    _tag = ("kind", "repository")
    id: RepositoryId
    name: str
    kind: Literal["repository"] = "repository"


@dataclasses.dataclass(frozen=True)
class EntityReview:
    _tag = ("kind", "review")
    number: int
    workspace: SpaceId
    kind: Literal["review"] = "review"


@dataclasses.dataclass(frozen=True)
class EntitySpace:
    _tag = ("kind", "space")
    id: SpaceId
    name: SpaceName
    kind: Literal["space"] = "space"


@dataclasses.dataclass(frozen=True)
class EntityThread:
    _tag = ("kind", "thread")
    number: ItemNumber
    kind: Literal["thread"] = "thread"


@dataclasses.dataclass(frozen=True)
class EntityThreadPost:
    _tag = ("kind", "thread_post")
    number: int
    thread: ItemNumber
    kind: Literal["thread_post"] = "thread_post"


@dataclasses.dataclass(frozen=True)
class EntryFile:
    added: int
    kind: EditKind
    path: str
    removed: int


@dataclasses.dataclass(frozen=True)
class EntryWaitBlocked:
    _tag = ("state", "blocked")
    state: Literal["blocked"] = "blocked"


@dataclasses.dataclass(frozen=True)
class EntryWaitHeld:
    _tag = ("state", "held")
    held_by: HeldBy
    state: Literal["held"] = "held"
    machine: Optional[HoldCause] = None


@dataclasses.dataclass(frozen=True)
class EntryWaitNext:
    _tag = ("state", "next")
    state: Literal["next"] = "next"


@dataclasses.dataclass(frozen=True)
class EntryWaitWaitsForUpdate:
    _tag = ("state", "waits_for_update")
    state: Literal["waits_for_update"] = "waits_for_update"


@dataclasses.dataclass(frozen=True)
class Estimate:
    memory: _codec.Wide
    """What admission counts the run at, in bytes, its margin included."""
    source: EstimateSource
    duration: Optional[ExpectedDuration] = None
    """How long a run is expected to take, none while that is unknown."""
    margin: Optional[Margin] = None
    """What `memory` adds to the central prediction for how far the
    predictions miss, none where nothing says how the estimate was made
    up, as for a recorded wait's."""


@dataclasses.dataclass(frozen=True)
class EventWorktree:
    path: str
    branch: Optional[BranchName] = None


@dataclasses.dataclass(frozen=True)
class Exclusive:
    busy_seconds: _codec.Wide
    heavy_waiting: int
    repositories: List[str]


@dataclasses.dataclass(frozen=True)
class Execution:
    id: ExecutionId
    space_id: SpaceId
    state: ExecutionState
    agent: Optional[Agent] = None
    child: Optional[Identity] = None
    effort: Optional[str] = None
    group_id: Optional[int] = None
    mode: Optional[str] = None
    model: Optional[str] = None
    narrowing: Optional[PermissionsConfig] = None
    origin: Optional[Origin] = None
    stopped: Optional[Protection] = None
    wrapper: Optional[Identity] = None


@dataclasses.dataclass(frozen=True)
class Expected:
    """The turn an interrupt is for, as the space's agent record gave it."""
    thread: ItemNumber
    """The record's `thread`, the thread the agent worked for."""
    turn: _codec.Wide
    """The record's `turn`, the turn the agent was in."""


@dataclasses.dataclass(frozen=True)
class ExpectedDuration:
    """How long a run is expected to take, as its key's runs set it: a central
    prediction and a margin from how far those predictions missed."""
    errors: EstimateSource
    """Whose prediction errors set its margin."""
    margin: _codec.Wide
    """What `seconds` adds to the central prediction for how far the
    predictions miss, in seconds."""
    seconds: _codec.Wide
    """In seconds, its margin included."""
    source: EstimateSource
    """Whose runs its central prediction reads."""


@dataclasses.dataclass(frozen=True)
class Failure:
    """A failure's `error.data`. Act on `code`, never on the message."""
    code: FailureCode
    """What failed: a daemon refusal's code, such as `not_found` or
    `scope_denied`, `approval_pending` or `approval_denied` for an
    approval the call waits on, `held` for a request the hub holds, or
    a code of the session itself, such as `protocol_mismatch`."""
    details: Optional[Details] = None


@dataclasses.dataclass(frozen=True)
class FileEvent:
    """A file event as stored: its space may be gone, so its file carries the
    space's identity in place of its record."""
    created_at: UnixTime
    file: AttachedFile
    id: _codec.Wide
    kind: FileEventKind
    space_id: SpaceId
    repository_id: Optional[RepositoryId] = None


@dataclasses.dataclass(frozen=True)
class Finding:
    review: Optional[_codec.Wide] = None
    reviewer: Optional[bool] = None
    severity: Optional[Severity] = None


@dataclasses.dataclass(frozen=True)
class Finding2:
    body: str
    attachments: Optional[List[Attachment]] = None


@dataclasses.dataclass(frozen=True)
class GateEvent:
    item: int
    number: str
    reason: str
    space_number: SpaceNumber
    subject: str
    verdict: GateVerdict
    agent: Optional[str] = None
    rule: Optional[str] = None
    session: Optional[str] = None


@dataclasses.dataclass(frozen=True)
class GateStepAllowed:
    _tag = ("state", "allowed")
    state: Literal["allowed"] = "allowed"


@dataclasses.dataclass(frozen=True)
class GateStepDeciding:
    _tag = ("state", "deciding")
    state: Literal["deciding"] = "deciding"


@dataclasses.dataclass(frozen=True)
class GateStepEscalated:
    _tag = ("state", "escalated")
    reason: str
    rule: str
    state: Literal["escalated"] = "escalated"


@dataclasses.dataclass(frozen=True)
class GateStepUnapplied:
    _tag = ("state", "unapplied")
    error: str
    state: Literal["unapplied"] = "unapplied"


@dataclasses.dataclass(frozen=True)
class GateStepUnjudged:
    _tag = ("state", "unjudged")
    reason: str
    state: Literal["unjudged"] = "unjudged"


@dataclasses.dataclass(frozen=True)
class HandedBack:
    """A file a completion handed back: the record of Shoal's copy, which tells a
    changed file from the one handed back before, and its name."""
    id: _codec.Wide
    name: str


@dataclasses.dataclass(frozen=True)
class HandedOverSession:
    agent: Agent
    integration: IntegrationKind
    session: Optional[AgentSessionId] = None


@dataclasses.dataclass(frozen=True)
class HandoffEvent:
    from_: HandedOverSession = _codec.named("from")
    to: HandedOverSession


@dataclasses.dataclass(frozen=True)
class HeldByBehindBooking:
    _tag = ("reason", "behind_booking")
    reason: Literal["behind_booking"] = "behind_booking"
    booked: Optional[UnixTime] = None
    ends: Optional[UnixTime] = None


@dataclasses.dataclass(frozen=True)
class HeldByBehindBuild:
    _tag = ("reason", "behind_build")
    reason: Literal["behind_build"] = "behind_build"


@dataclasses.dataclass(frozen=True)
class HeldByBehindUnestimated:
    _tag = ("reason", "behind_unestimated")
    reason: Literal["behind_unestimated"] = "behind_unestimated"


@dataclasses.dataclass(frozen=True)
class HeldByBooked:
    _tag = ("reason", "booked")
    left: _codec.Wide
    needed: _codec.Wide
    reason: Literal["booked"] = "booked"
    at: Optional[UnixTime] = None
    whole_machine: Optional[bool] = None


@dataclasses.dataclass(frozen=True)
class HeldByCpu:
    _tag = ("reason", "cpu")
    busy: int
    level: int
    reason: Literal["cpu"] = "cpu"


@dataclasses.dataclass(frozen=True)
class HeldByDisk:
    _tag = ("reason", "disk")
    reason: Literal["disk"] = "disk"


@dataclasses.dataclass(frozen=True)
class HeldByDiskRecovery:
    _tag = ("reason", "disk_recovery")
    reason: Literal["disk_recovery"] = "disk_recovery"


@dataclasses.dataclass(frozen=True)
class HeldByHub:
    _tag = ("reason", "hub")
    reason: Literal["hub"] = "hub"


@dataclasses.dataclass(frozen=True)
class HeldByItemsClaimed:
    _tag = ("reason", "items_claimed")
    reason: Literal["items_claimed"] = "items_claimed"


@dataclasses.dataclass(frozen=True)
class HeldByMaxHeavyAgents:
    _tag = ("reason", "max_heavy_agents")
    reason: Literal["max_heavy_agents"] = "max_heavy_agents"


@dataclasses.dataclass(frozen=True)
class HeldByMaxJobs:
    _tag = ("reason", "max_jobs")
    reason: Literal["max_jobs"] = "max_jobs"


@dataclasses.dataclass(frozen=True)
class HeldByMemory:
    _tag = ("reason", "memory")
    left: _codec.Wide
    needed: _codec.Wide
    reason: Literal["memory"] = "memory"
    whole_machine: Optional[bool] = None


@dataclasses.dataclass(frozen=True)
class HeldByMoving:
    _tag = ("reason", "moving")
    reason: Literal["moving"] = "moving"


@dataclasses.dataclass(frozen=True)
class HeldByNoWaitingWrapper:
    _tag = ("reason", "no_waiting_wrapper")
    reason: Literal["no_waiting_wrapper"] = "no_waiting_wrapper"


@dataclasses.dataclass(frozen=True)
class HeldByOomBackoff:
    _tag = ("reason", "oom_backoff")
    kills: int
    until: UnixTime
    reason: Literal["oom_backoff"] = "oom_backoff"


@dataclasses.dataclass(frozen=True)
class HeldByPermits:
    _tag = ("reason", "permits")
    reason: Literal["permits"] = "permits"


@dataclasses.dataclass(frozen=True)
class HeldByPressure:
    _tag = ("reason", "pressure")
    reason: Literal["pressure"] = "pressure"


@dataclasses.dataclass(frozen=True)
class HeldByReading:
    _tag = ("reason", "reading")
    reading: MissingReading
    reason: Literal["reading"] = "reading"


@dataclasses.dataclass(frozen=True)
class HeldByRecovery:
    _tag = ("reason", "recovery")
    reason: Literal["recovery"] = "recovery"


@dataclasses.dataclass(frozen=True)
class HeldByRepositoryLimit:
    _tag = ("reason", "repository_limit")
    reason: Literal["repository_limit"] = "repository_limit"


@dataclasses.dataclass(frozen=True)
class HeldByRestoringPlace:
    _tag = ("reason", "restoring_place")
    reason: Literal["restoring_place"] = "restoring_place"


@dataclasses.dataclass(frozen=True)
class HeldBySeedBuild:
    _tag = ("reason", "seed_build")
    reason: Literal["seed_build"] = "seed_build"


@dataclasses.dataclass(frozen=True)
class HeldByUnestimated:
    _tag = ("reason", "unestimated")
    reason: Literal["unestimated"] = "unestimated"


@dataclasses.dataclass(frozen=True)
class HeldByUpstreamLimit:
    _tag = ("reason", "upstream_limit")
    limit: ServiceLimit
    until: UnixTime
    reason: Literal["upstream_limit"] = "upstream_limit"
    model: Optional[str] = None
    next_probe: Optional[UnixTime] = None
    reported_by: Optional[str] = None
    """The other machine of the hub that reported the limit; none for
    one this machine met."""
    upstream: Optional[str] = None


@dataclasses.dataclass(frozen=True)
class HoldCauseDisk:
    _tag = ("cause", "disk")
    free: _codec.Wide
    opens: _codec.Wide
    path: str
    cause: Literal["disk"] = "disk"


@dataclasses.dataclass(frozen=True)
class HoldCauseMemory:
    _tag = ("cause", "memory")
    opens: OpenLevels
    stop: MemoryLevel
    used_percent: int
    cause: Literal["memory"] = "memory"
    full_stall_percent: Optional[int] = None
    stall_percent: Optional[int] = None


@dataclasses.dataclass(frozen=True)
class HoldCauseNativeMemory:
    _tag = ("cause", "native_memory")
    pressure: NativePressure
    cause: Literal["native_memory"] = "native_memory"


@dataclasses.dataclass(frozen=True)
class HoldCauseReading:
    _tag = ("cause", "reading")
    reading: MissingReading
    cause: Literal["reading"] = "reading"


@dataclasses.dataclass(frozen=True)
class HoldSpecification:
    hold: str


@dataclasses.dataclass(frozen=True)
class HolderSpace:
    _tag = ("kind", "space")
    id: SpaceId
    kind: Literal["space"] = "space"
    name: Optional[SpaceName] = None
    number: Optional[SpaceNumber] = None


@dataclasses.dataclass(frozen=True)
class HolderUser:
    _tag = ("kind", "user")
    kind: Literal["user"] = "user"


@dataclasses.dataclass(frozen=True)
class Identified:
    """A label with the ID the forge gave it, so a later request can tell a
    changed or replaced label from the one it read."""
    id: _codec.Wide
    label: Label


@dataclasses.dataclass(frozen=True)
class Identity:
    birth: str
    pid: int
    unique: Optional[UniqueId] = None
    """The kernel's never-reused process ID where the platform reports one,
    so the process's descendants stay attributable after it exits."""


@dataclasses.dataclass(frozen=True)
class InheritedRank:
    """The work an entry took part of its rank from. `from` is its space's
    number, or a queued launch's name."""
    dependency: Dependency
    from_: str = _codec.named("from")


@dataclasses.dataclass(frozen=True)
class Initialized:
    protocol: str
    """The public protocol the server speaks."""
    version: str
    """The Shoal release that serves it."""


@dataclasses.dataclass(frozen=True)
class InterruptedTurns:
    turns: List[TurnInterruption]


@dataclasses.dataclass(frozen=True)
class IssueAssignee:
    """The forge assignee an assigned issue stands for: the user's own login,
    with whether Shoal added it, or the agent account. Shoal takes back a
    login it added once no space links the issue."""
    account: Actor
    added: bool
    url: ItemRef


@dataclasses.dataclass(frozen=True)
class IssueSpecification:
    issue: NewIssue
    link: bool
    agent: Optional[Agent] = None
    blockers: Optional[List[ItemInput]] = None
    duplicates: Optional[List[Finding2]] = None
    follow_up: Optional[Edit] = None
    repository: Optional[str] = None
    workspace: Optional[ProposedAt] = None


@dataclasses.dataclass(frozen=True)
class IssueStatus:
    url: ItemRef
    error: Optional[str] = None
    state: Optional[ItemState] = None


@dataclasses.dataclass(frozen=True)
class Item:
    assignees: List[str]
    kind: ItemKind
    labels: List[str]
    number: _codec.Wide
    state: ItemState
    title: str
    url: ItemRef
    milestone: Optional[str] = None
    pr: Optional[PrSummary] = None


@dataclasses.dataclass(frozen=True)
class ItemActivityEvent:
    kind: LinkKind
    update: ItemActivityUpdate
    url: str


@dataclasses.dataclass(frozen=True)
class ItemActivityUpdate:
    kind: UpdateKind
    message: str


@dataclasses.dataclass(frozen=True)
class ItemEvent:
    action: ItemChange
    kind: LinkKind
    url: str


@dataclasses.dataclass(frozen=True)
class ItemNumber:
    item: int
    number: str
    space_number: SpaceNumber


@dataclasses.dataclass(frozen=True)
class JobEndedEvent:
    name: str
    reason: str
    run: str
    stopped: List[StoppedProcess]
    omitted: Optional[int] = None


@dataclasses.dataclass(frozen=True)
class JobRun:
    commit: CommitId
    trigger: Trigger
    url: ItemRef
    reference: Optional[str] = None
    workflow: Optional[str] = None


@dataclasses.dataclass(frozen=True)
class JournaledSpaceEventAbsorbed:
    _tag = ("kind", "absorbed")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    absorb: AbsorbEvent
    kind: Literal["absorbed"] = "absorbed"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class JournaledSpaceEventAbsorbedSpace:
    _tag = ("kind", "absorbed_space")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    absorb: AbsorbEvent
    kind: Literal["absorbed_space"] = "absorbed_space"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class JournaledSpaceEventAgentExited:
    _tag = ("kind", "agent_exited")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    agent: AgentEvent
    kind: Literal["agent_exited"] = "agent_exited"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class JournaledSpaceEventAgentStarted:
    _tag = ("kind", "agent_started")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    agent: AgentEvent
    kind: Literal["agent_started"] = "agent_started"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class JournaledSpaceEventAgentState:
    _tag = ("kind", "agent_state")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    agent_state: AgentStateEvent
    kind: Literal["agent_state"] = "agent_state"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class JournaledSpaceEventAgentStopped:
    _tag = ("kind", "agent_stopped")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    agent: AgentEvent
    kind: Literal["agent_stopped"] = "agent_stopped"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class JournaledSpaceEventAlertSent:
    _tag = ("kind", "alert_sent")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    alert: AlertEvent
    kind: Literal["alert_sent"] = "alert_sent"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class JournaledSpaceEventApprovalDecided:
    _tag = ("kind", "approval_decided")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    approval: ApprovalEvent
    kind: Literal["approval_decided"] = "approval_decided"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class JournaledSpaceEventApprovalRequested:
    _tag = ("kind", "approval_requested")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    approval: ApprovalEvent
    kind: Literal["approval_requested"] = "approval_requested"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class JournaledSpaceEventBaseChanged:
    _tag = ("kind", "base_changed")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    kind: Literal["base_changed"] = "base_changed"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None
    base_workspace: Optional[WorkspaceRef] = None


@dataclasses.dataclass(frozen=True)
class JournaledSpaceEventBlockerAdded:
    _tag = ("kind", "blocker_added")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    blocker: BlockerEvent
    kind: Literal["blocker_added"] = "blocker_added"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class JournaledSpaceEventBlockerCleared:
    _tag = ("kind", "blocker_cleared")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    blocker: BlockerEvent
    kind: Literal["blocker_cleared"] = "blocker_cleared"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class JournaledSpaceEventBlockerRemoved:
    _tag = ("kind", "blocker_removed")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    blocker: BlockerEvent
    kind: Literal["blocker_removed"] = "blocker_removed"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class JournaledSpaceEventBranchChanged:
    _tag = ("kind", "branch_changed")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    kind: Literal["branch_changed"] = "branch_changed"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class JournaledSpaceEventChildCreated:
    _tag = ("kind", "child_created")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    child: SpaceRef
    kind: Literal["child_created"] = "child_created"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class JournaledSpaceEventChildRemoved:
    _tag = ("kind", "child_removed")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    child: SpaceRef
    kind: Literal["child_removed"] = "child_removed"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class JournaledSpaceEventCiCancelled:
    _tag = ("kind", "ci_cancelled")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    cancel: CiCancelEvent
    kind: Literal["ci_cancelled"] = "ci_cancelled"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class JournaledSpaceEventCommandRan:
    _tag = ("kind", "command_ran")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    command: CommandRanEvent
    kind: Literal["command_ran"] = "command_ran"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class JournaledSpaceEventCompleted:
    _tag = ("kind", "completed")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    kind: Literal["completed"] = "completed"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class JournaledSpaceEventConverted:
    _tag = ("kind", "converted")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    kind: Literal["converted"] = "converted"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None
    handoff: Optional[HandoffEvent] = None


@dataclasses.dataclass(frozen=True)
class JournaledSpaceEventCreated:
    _tag = ("kind", "created")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    kind: Literal["created"] = "created"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None
    base_ref: Optional[str] = None
    base_workspace: Optional[WorkspaceRef] = None
    parent: Optional[SpaceRef] = None


@dataclasses.dataclass(frozen=True)
class JournaledSpaceEventDemoStarted:
    _tag = ("kind", "demo_started")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    demo: DemoEvent
    kind: Literal["demo_started"] = "demo_started"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class JournaledSpaceEventDemoStopped:
    _tag = ("kind", "demo_stopped")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    demo: DemoEvent
    kind: Literal["demo_stopped"] = "demo_stopped"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class JournaledSpaceEventGateDecided:
    _tag = ("kind", "gate_decided")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    gate: GateEvent
    kind: Literal["gate_decided"] = "gate_decided"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class JournaledSpaceEventItemActivity:
    _tag = ("kind", "item_activity")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    item_activity: ItemActivityEvent
    kind: Literal["item_activity"] = "item_activity"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class JournaledSpaceEventItemChanged:
    _tag = ("kind", "item_changed")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    item: ItemEvent
    kind: Literal["item_changed"] = "item_changed"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class JournaledSpaceEventJobEnded:
    _tag = ("kind", "job_ended")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    job: JobEndedEvent
    kind: Literal["job_ended"] = "job_ended"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class JournaledSpaceEventLinked:
    _tag = ("kind", "linked")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    link: LinkEvent
    kind: Literal["linked"] = "linked"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class JournaledSpaceEventNoMergeRuns:
    _tag = ("kind", "no_merge_runs")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    merge: MergeEvent
    kind: Literal["no_merge_runs"] = "no_merge_runs"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class JournaledSpaceEventOutputsReset:
    _tag = ("kind", "outputs_reset")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    bytes: _codec.Wide
    kind: Literal["outputs_reset"] = "outputs_reset"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class JournaledSpaceEventParentChanged:
    _tag = ("kind", "parent_changed")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    kind: Literal["parent_changed"] = "parent_changed"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None
    parent: Optional[SpaceRef] = None


@dataclasses.dataclass(frozen=True)
class JournaledSpaceEventProgressChanged:
    _tag = ("kind", "progress_changed")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    progress: Progress
    kind: Literal["progress_changed"] = "progress_changed"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class JournaledSpaceEventReady:
    _tag = ("kind", "ready")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    kind: Literal["ready"] = "ready"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class JournaledSpaceEventRemovalStarted:
    _tag = ("kind", "removal_started")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    kind: Literal["removal_started"] = "removal_started"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class JournaledSpaceEventRemoved:
    _tag = ("kind", "removed")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    kind: Literal["removed"] = "removed"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None
    parent: Optional[SpaceRef] = None


@dataclasses.dataclass(frozen=True)
class JournaledSpaceEventRenamed:
    _tag = ("kind", "renamed")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    kind: Literal["renamed"] = "renamed"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class JournaledSpaceEventRestoreFailed:
    _tag = ("kind", "restore_failed")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    agent: AgentEvent
    kind: Literal["restore_failed"] = "restore_failed"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class JournaledSpaceEventRestored:
    _tag = ("kind", "restored")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    kind: Literal["restored"] = "restored"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class JournaledSpaceEventRetained:
    _tag = ("kind", "retained")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    kind: Literal["retained"] = "retained"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class JournaledSpaceEventReviewCleared:
    _tag = ("kind", "review_cleared")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    review: ReviewEvent
    kind: Literal["review_cleared"] = "review_cleared"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class JournaledSpaceEventReviewReady:
    _tag = ("kind", "review_ready")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    review: ReviewEvent
    kind: Literal["review_ready"] = "review_ready"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class JournaledSpaceEventSetupFailed:
    _tag = ("kind", "setup_failed")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    kind: Literal["setup_failed"] = "setup_failed"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class JournaledSpaceEventSimulatorAcquired:
    _tag = ("kind", "simulator_acquired")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    simulator: SimulatorEvent
    kind: Literal["simulator_acquired"] = "simulator_acquired"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class JournaledSpaceEventSimulatorReleased:
    _tag = ("kind", "simulator_released")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    simulator: SimulatorEvent
    kind: Literal["simulator_released"] = "simulator_released"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class JournaledSpaceEventThreadForwarded:
    _tag = ("kind", "thread_forwarded")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    thread: ThreadEvent
    kind: Literal["thread_forwarded"] = "thread_forwarded"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class JournaledSpaceEventThreadOpened:
    _tag = ("kind", "thread_opened")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    thread: ThreadEvent
    kind: Literal["thread_opened"] = "thread_opened"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class JournaledSpaceEventThreadPosted:
    _tag = ("kind", "thread_posted")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    thread: ThreadEvent
    kind: Literal["thread_posted"] = "thread_posted"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class JournaledSpaceEventThreadResolved:
    _tag = ("kind", "thread_resolved")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    thread: ThreadEvent
    kind: Literal["thread_resolved"] = "thread_resolved"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class JournaledSpaceEventUndone:
    _tag = ("kind", "undone")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    kind: Literal["undone"] = "undone"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class JournaledSpaceEventUnlinked:
    _tag = ("kind", "unlinked")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    link: LinkEvent
    kind: Literal["unlinked"] = "unlinked"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class JournaledSpaceEventWakeFailed:
    _tag = ("kind", "wake_failed")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    kind: Literal["wake_failed"] = "wake_failed"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class KeptLease:
    kind: KeptKind
    name: Optional[str] = None
    until: Optional[UnixTime] = None


@dataclasses.dataclass(frozen=True)
class KeyedAlert:
    _tag = ("kind", "alert")
    key: RecordKey
    record: Alert
    kind: Literal["alert"] = "alert"


@dataclasses.dataclass(frozen=True)
class KeyedApproval:
    _tag = ("kind", "approval")
    key: RecordKey
    record: ApprovalRequest
    kind: Literal["approval"] = "approval"


@dataclasses.dataclass(frozen=True)
class KeyedLink:
    _tag = ("kind", "link")
    key: RecordKey
    record: Link
    kind: Literal["link"] = "link"


@dataclasses.dataclass(frozen=True)
class KeyedLogEntry:
    _tag = ("kind", "log_entry")
    key: RecordKey
    record: LogEntry
    kind: Literal["log_entry"] = "log_entry"


@dataclasses.dataclass(frozen=True)
class KeyedOpenItem:
    _tag = ("kind", "open_item")
    key: RecordKey
    record: OpenItem
    kind: Literal["open_item"] = "open_item"


@dataclasses.dataclass(frozen=True)
class KeyedOpenItems:
    _tag = ("kind", "open_items")
    key: RecordKey
    record: RepositoryItems
    kind: Literal["open_items"] = "open_items"


@dataclasses.dataclass(frozen=True)
class KeyedRepository:
    _tag = ("kind", "repository")
    key: RecordKey
    record: Repository
    kind: Literal["repository"] = "repository"


@dataclasses.dataclass(frozen=True)
class KeyedSessions:
    _tag = ("kind", "sessions")
    key: RecordKey
    record: ReportedSessions
    kind: Literal["sessions"] = "sessions"


@dataclasses.dataclass(frozen=True)
class KeyedSpace:
    _tag = ("kind", "space")
    key: RecordKey
    record: SpaceRecord
    kind: Literal["space"] = "space"


@dataclasses.dataclass(frozen=True)
class KeyedThread:
    _tag = ("kind", "thread")
    key: RecordKey
    record: Thread
    kind: Literal["thread"] = "thread"


@dataclasses.dataclass(frozen=True)
class Label:
    color: str
    """`#rrggbb`, or empty where the forge gives no color."""
    description: str
    exclusive: bool
    name: str
    source: LabelSource


@dataclasses.dataclass(frozen=True)
class LabelEdit:
    """Each field left `None` keeps the label's current value. An empty
    `description` clears it."""
    color: Optional[LabelColor] = None
    description: Optional[str] = None
    exclusive: Optional[bool] = None
    name: Optional[str] = None


@dataclasses.dataclass(frozen=True)
class LabelSpecification:
    """A change to one of the repository's own labels, which approval makes as
    the agent account while the forge has the label as the proposal read it."""
    change: ProposedLabelChange
    repository: str
    """The URL of the repository whose label changes."""
    agent: Optional[Agent] = None
    result: Optional[Label] = None
    """The label as the change leaves it; none for a deletion."""


@dataclasses.dataclass(frozen=True)
class LabelUses:
    """Open PRs include drafts."""
    open_issues: _codec.Wide
    open_prs: _codec.Wide


@dataclasses.dataclass(frozen=True)
class LaunchSourceManual:
    _tag = ("kind", "manual")
    kind: Literal["manual"] = "manual"


@dataclasses.dataclass(frozen=True)
class LaunchSourceTrigger:
    _tag = ("kind", "trigger")
    firing: FiringId
    name: str
    kind: Literal["trigger"] = "trigger"


@dataclasses.dataclass(frozen=True)
class Leftover:
    command: str
    pid: int
    started_at: UnixTime
    directory: Optional[str] = None


@dataclasses.dataclass(frozen=True)
class Lines:
    """Lines `start..end` of a file, counted from 0, as editors count them; an
    empty range is the point before line `start`. Text shows and takes them
    counted from 1, as `FIRST-LAST`."""
    end: int
    start: int


@dataclasses.dataclass(frozen=True)
class Link:
    checks: List[Check]
    id: str
    kind: LinkKind
    lookup_errors: List[LookupError]
    """What the daemon could not read when it last looked, such as CI
    checks; what it covers may be older than the rest."""
    relation: Relation
    space_id: SpaceId
    url: ItemRef
    conflict: Optional[bool] = None
    head: Optional[CommitId] = None
    state: Optional[SnapshotState] = None
    title: Optional[str] = None


@dataclasses.dataclass(frozen=True)
class LinkEvent:
    kind: LinkKind
    relation: Relation
    url: str


@dataclasses.dataclass(frozen=True)
class LinkedItem:
    kind: LinkKind
    url: str
    title: Optional[str] = None


@dataclasses.dataclass(frozen=True)
class LinkingSpace:
    relation: Relation
    space_id: SpaceId


@dataclasses.dataclass(frozen=True)
class Listed:
    id: SpaceId
    machine: MemberId
    name: SpaceName
    number: SpaceNumber
    """Its number, from the hub's one sequence across its machines."""
    parent: SpaceId
    reported_at: UnixTime
    status: ListStatus
    agent: Optional[bool] = None
    """Whether it has an agent, which receives what the spaces below it
    pass up and decides their requests."""
    approvals: Optional[List[ApprovalRequest]] = None
    awaits_activity: Optional[bool] = None
    """Whether it watches an open PR or a CI run that has not finished,
    whose activity reaches the agent it passes its activity up to."""
    chat_modes: Optional[List[ChainedMode]] = None
    """For a chat without a repository, whose permissions resolve in the
    repository of each action: its tree's modes, from the top down."""
    hidden: Optional[bool] = None
    items: Optional[List[OwnedItem]] = None
    labels: Optional[List[str]] = None
    mode: Optional[str] = None
    own_agent: Optional[bool] = None
    """Whether it has an agent of its own, running or not, which keeps the
    activity of the spaces below it from passing further up."""
    permissions: Optional[Permissions] = None
    """Its effective permissions, which narrow those of the spaces below it
    on other machines."""
    planning: Optional[ItemRef] = None
    pooled: Optional[bool] = None
    """Whether it waits in the hub's pool, which keeps its only record,
    for a machine to claim it."""
    progress: Optional[Progress] = None
    repository: Optional[RepositoryOrigin] = None
    resumable: Optional[Resumable] = None
    running: Optional[Agent] = None
    """The name of the agent that runs there, as `--agent` takes it, while
    one runs that Shoal did not stop."""
    space_state: Optional[SpaceState] = None
    """Its state, as its machine derived it; none in the tree a machine
    last knew, which lists it while the hub cannot be reached."""
    stoppable: Optional[bool] = None
    """Whether `shoal stop --all` there would stop it: it runs an
    execution, an agent's restore is queued or requested, or an agent
    launch waits to start in it."""
    task: Optional[SpaceTask] = None
    threads: Optional[List[Thread]] = None
    unfinished: Optional[UnfinishedBranch] = None
    """Its branch while it is a workspace whose work is not done, which
    other machines check their own workspaces' branches against."""
    unsent_since: Optional[UnixTime] = None
    """On an intermittent machine, which keeps its spaces' packages on the
    hub: since when it has changes the hub's package of it lacks; none
    while that package is current."""
    works: Optional[bool] = None
    """Whether its agent can still report on its own to the space above:
    it runs, its execution is recorded, or it waits in the agent queue."""
    worktree: Optional[RefWorktree] = None


@dataclasses.dataclass(frozen=True)
class Listing:
    omitted: int
    threads: List[Thread]


@dataclasses.dataclass(frozen=True)
class LogEntryEventAbsorbed:
    _tag = ("kind", "absorbed")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    absorb: AbsorbEvent
    type: Literal["event"] = "event"
    kind: Literal["absorbed"] = "absorbed"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class LogEntryEventAbsorbedSpace:
    _tag = ("kind", "absorbed_space")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    absorb: AbsorbEvent
    type: Literal["event"] = "event"
    kind: Literal["absorbed_space"] = "absorbed_space"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class LogEntryEventAgentExited:
    _tag = ("kind", "agent_exited")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    agent: AgentEvent
    type: Literal["event"] = "event"
    kind: Literal["agent_exited"] = "agent_exited"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class LogEntryEventAgentStarted:
    _tag = ("kind", "agent_started")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    agent: AgentEvent
    type: Literal["event"] = "event"
    kind: Literal["agent_started"] = "agent_started"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class LogEntryEventAgentState:
    _tag = ("kind", "agent_state")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    agent_state: AgentStateEvent
    type: Literal["event"] = "event"
    kind: Literal["agent_state"] = "agent_state"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class LogEntryEventAgentStopped:
    _tag = ("kind", "agent_stopped")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    agent: AgentEvent
    type: Literal["event"] = "event"
    kind: Literal["agent_stopped"] = "agent_stopped"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class LogEntryEventAlertSent:
    _tag = ("kind", "alert_sent")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    alert: AlertEvent
    type: Literal["event"] = "event"
    kind: Literal["alert_sent"] = "alert_sent"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class LogEntryEventApprovalDecided:
    _tag = ("kind", "approval_decided")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    approval: ApprovalEvent
    type: Literal["event"] = "event"
    kind: Literal["approval_decided"] = "approval_decided"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class LogEntryEventApprovalRequested:
    _tag = ("kind", "approval_requested")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    approval: ApprovalEvent
    type: Literal["event"] = "event"
    kind: Literal["approval_requested"] = "approval_requested"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class LogEntryEventBaseChanged:
    _tag = ("kind", "base_changed")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    type: Literal["event"] = "event"
    kind: Literal["base_changed"] = "base_changed"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None
    base_workspace: Optional[WorkspaceRef] = None


@dataclasses.dataclass(frozen=True)
class LogEntryEventBlockerAdded:
    _tag = ("kind", "blocker_added")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    blocker: BlockerEvent
    type: Literal["event"] = "event"
    kind: Literal["blocker_added"] = "blocker_added"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class LogEntryEventBlockerCleared:
    _tag = ("kind", "blocker_cleared")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    blocker: BlockerEvent
    type: Literal["event"] = "event"
    kind: Literal["blocker_cleared"] = "blocker_cleared"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class LogEntryEventBlockerRemoved:
    _tag = ("kind", "blocker_removed")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    blocker: BlockerEvent
    type: Literal["event"] = "event"
    kind: Literal["blocker_removed"] = "blocker_removed"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class LogEntryEventBranchChanged:
    _tag = ("kind", "branch_changed")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    type: Literal["event"] = "event"
    kind: Literal["branch_changed"] = "branch_changed"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class LogEntryEventChildCreated:
    _tag = ("kind", "child_created")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    child: SpaceRef
    type: Literal["event"] = "event"
    kind: Literal["child_created"] = "child_created"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class LogEntryEventChildRemoved:
    _tag = ("kind", "child_removed")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    child: SpaceRef
    type: Literal["event"] = "event"
    kind: Literal["child_removed"] = "child_removed"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class LogEntryEventCiCancelled:
    _tag = ("kind", "ci_cancelled")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    cancel: CiCancelEvent
    type: Literal["event"] = "event"
    kind: Literal["ci_cancelled"] = "ci_cancelled"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class LogEntryEventCommandRan:
    _tag = ("kind", "command_ran")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    command: CommandRanEvent
    type: Literal["event"] = "event"
    kind: Literal["command_ran"] = "command_ran"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class LogEntryEventCompleted:
    _tag = ("kind", "completed")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    type: Literal["event"] = "event"
    kind: Literal["completed"] = "completed"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class LogEntryEventConverted:
    _tag = ("kind", "converted")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    type: Literal["event"] = "event"
    kind: Literal["converted"] = "converted"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None
    handoff: Optional[HandoffEvent] = None


@dataclasses.dataclass(frozen=True)
class LogEntryEventCreated:
    _tag = ("kind", "created")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    type: Literal["event"] = "event"
    kind: Literal["created"] = "created"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None
    base_ref: Optional[str] = None
    base_workspace: Optional[WorkspaceRef] = None
    parent: Optional[SpaceRef] = None


@dataclasses.dataclass(frozen=True)
class LogEntryEventDemoStarted:
    _tag = ("kind", "demo_started")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    demo: DemoEvent
    type: Literal["event"] = "event"
    kind: Literal["demo_started"] = "demo_started"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class LogEntryEventDemoStopped:
    _tag = ("kind", "demo_stopped")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    demo: DemoEvent
    type: Literal["event"] = "event"
    kind: Literal["demo_stopped"] = "demo_stopped"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class LogEntryEventGateDecided:
    _tag = ("kind", "gate_decided")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    gate: GateEvent
    type: Literal["event"] = "event"
    kind: Literal["gate_decided"] = "gate_decided"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class LogEntryEventItemActivity:
    _tag = ("kind", "item_activity")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    item_activity: ItemActivityEvent
    type: Literal["event"] = "event"
    kind: Literal["item_activity"] = "item_activity"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class LogEntryEventItemChanged:
    _tag = ("kind", "item_changed")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    item: ItemEvent
    type: Literal["event"] = "event"
    kind: Literal["item_changed"] = "item_changed"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class LogEntryEventJobEnded:
    _tag = ("kind", "job_ended")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    job: JobEndedEvent
    type: Literal["event"] = "event"
    kind: Literal["job_ended"] = "job_ended"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class LogEntryEventLinked:
    _tag = ("kind", "linked")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    link: LinkEvent
    type: Literal["event"] = "event"
    kind: Literal["linked"] = "linked"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class LogEntryEventNoMergeRuns:
    _tag = ("kind", "no_merge_runs")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    merge: MergeEvent
    type: Literal["event"] = "event"
    kind: Literal["no_merge_runs"] = "no_merge_runs"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class LogEntryEventOutputsReset:
    _tag = ("kind", "outputs_reset")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    bytes: _codec.Wide
    type: Literal["event"] = "event"
    kind: Literal["outputs_reset"] = "outputs_reset"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class LogEntryEventParentChanged:
    _tag = ("kind", "parent_changed")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    type: Literal["event"] = "event"
    kind: Literal["parent_changed"] = "parent_changed"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None
    parent: Optional[SpaceRef] = None


@dataclasses.dataclass(frozen=True)
class LogEntryEventProgressChanged:
    _tag = ("kind", "progress_changed")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    progress: Progress
    type: Literal["event"] = "event"
    kind: Literal["progress_changed"] = "progress_changed"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class LogEntryEventReady:
    _tag = ("kind", "ready")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    type: Literal["event"] = "event"
    kind: Literal["ready"] = "ready"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class LogEntryEventRemovalStarted:
    _tag = ("kind", "removal_started")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    type: Literal["event"] = "event"
    kind: Literal["removal_started"] = "removal_started"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class LogEntryEventRemoved:
    _tag = ("kind", "removed")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    type: Literal["event"] = "event"
    kind: Literal["removed"] = "removed"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None
    parent: Optional[SpaceRef] = None


@dataclasses.dataclass(frozen=True)
class LogEntryEventRenamed:
    _tag = ("kind", "renamed")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    type: Literal["event"] = "event"
    kind: Literal["renamed"] = "renamed"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class LogEntryEventRestoreFailed:
    _tag = ("kind", "restore_failed")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    agent: AgentEvent
    type: Literal["event"] = "event"
    kind: Literal["restore_failed"] = "restore_failed"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class LogEntryEventRestored:
    _tag = ("kind", "restored")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    type: Literal["event"] = "event"
    kind: Literal["restored"] = "restored"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class LogEntryEventRetained:
    _tag = ("kind", "retained")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    type: Literal["event"] = "event"
    kind: Literal["retained"] = "retained"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class LogEntryEventReviewCleared:
    _tag = ("kind", "review_cleared")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    review: ReviewEvent
    type: Literal["event"] = "event"
    kind: Literal["review_cleared"] = "review_cleared"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class LogEntryEventReviewReady:
    _tag = ("kind", "review_ready")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    review: ReviewEvent
    type: Literal["event"] = "event"
    kind: Literal["review_ready"] = "review_ready"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class LogEntryEventSetupFailed:
    _tag = ("kind", "setup_failed")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    type: Literal["event"] = "event"
    kind: Literal["setup_failed"] = "setup_failed"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class LogEntryEventSimulatorAcquired:
    _tag = ("kind", "simulator_acquired")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    simulator: SimulatorEvent
    type: Literal["event"] = "event"
    kind: Literal["simulator_acquired"] = "simulator_acquired"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class LogEntryEventSimulatorReleased:
    _tag = ("kind", "simulator_released")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    simulator: SimulatorEvent
    type: Literal["event"] = "event"
    kind: Literal["simulator_released"] = "simulator_released"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class LogEntryEventThreadForwarded:
    _tag = ("kind", "thread_forwarded")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    thread: ThreadEvent
    type: Literal["event"] = "event"
    kind: Literal["thread_forwarded"] = "thread_forwarded"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class LogEntryEventThreadOpened:
    _tag = ("kind", "thread_opened")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    thread: ThreadEvent
    type: Literal["event"] = "event"
    kind: Literal["thread_opened"] = "thread_opened"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class LogEntryEventThreadPosted:
    _tag = ("kind", "thread_posted")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    thread: ThreadEvent
    type: Literal["event"] = "event"
    kind: Literal["thread_posted"] = "thread_posted"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class LogEntryEventThreadResolved:
    _tag = ("kind", "thread_resolved")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    thread: ThreadEvent
    type: Literal["event"] = "event"
    kind: Literal["thread_resolved"] = "thread_resolved"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class LogEntryEventUndone:
    _tag = ("kind", "undone")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    type: Literal["event"] = "event"
    kind: Literal["undone"] = "undone"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class LogEntryEventUnlinked:
    _tag = ("kind", "unlinked")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    link: LinkEvent
    type: Literal["event"] = "event"
    kind: Literal["unlinked"] = "unlinked"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class LogEntryEventWakeFailed:
    _tag = ("kind", "wake_failed")
    created_at: UnixTime
    id: _codec.Wide
    name: SpaceName
    space_id: SpaceId
    type: Literal["event"] = "event"
    kind: Literal["wake_failed"] = "wake_failed"
    cause: Optional[EventCause] = None
    error: Optional[str] = None
    repository_id: Optional[RepositoryId] = None
    worktree: Optional[EventWorktree] = None


@dataclasses.dataclass(frozen=True)
class LogEntryFile:
    _tag = ("type", "file")
    created_at: UnixTime
    file: AttachedFile
    id: _codec.Wide
    kind: FileEventKind
    space_id: SpaceId
    type: Literal["file"] = "file"
    repository_id: Optional[RepositoryId] = None


@dataclasses.dataclass(frozen=True)
class LogEntryShoal:
    _tag = ("type", "shoal")
    created_at: UnixTime
    id: _codec.Wide
    kind: ShoalEventKind
    type: Literal["shoal"] = "shoal"
    error: Optional[str] = None
    removed: Optional[List[SpaceName]] = None
    version: Optional[str] = None


@dataclasses.dataclass(frozen=True)
class LogEntryTurn:
    _tag = ("type", "turn")
    created_at: UnixTime
    id: _codec.Wide
    """The change log entry of the usage of the turn's first response of
    its main agent."""
    name: SpaceName
    space_id: SpaceId
    turn: Turn
    type: Literal["turn"] = "turn"


@dataclasses.dataclass(frozen=True)
class LookupError:
    message: str
    source: str


@dataclasses.dataclass(frozen=True)
class Machine:
    id: MemberId
    name: str


@dataclasses.dataclass(frozen=True)
class MadeForPr:
    pr: _codec.Wide


@dataclasses.dataclass(frozen=True)
class MadeForRef:
    ref: str


@dataclasses.dataclass(frozen=True)
class Margin:
    errors: EstimateSource
    memory: _codec.Wide
    """In bytes."""


@dataclasses.dataclass(frozen=True)
class MarkedAlert:
    """An alert as a request that acts on one it was shown names it: by its
    number, and its place in its machine's order, which a request sent
    before a hub gave the number again does not match."""
    id: _codec.Wide
    seq: _codec.Wide


@dataclasses.dataclass(frozen=True)
class Member:
    connected: bool
    hub: bool
    id: MemberId
    joined_at: UnixTime
    name: str
    number: MemberNumber
    """The number the hub gave it; 0 where only its ID is known."""
    availability: Optional[Classified] = None
    capacity: Optional[Capacity] = None
    exclusive: Optional[Exclusive] = None
    last_seen: Optional[UnixTime] = None
    restarting_until: Optional[UnixTime] = None
    speeds: Optional[Dict[str, int]] = None
    unreported: Optional[Unreported] = None
    version: Optional[str] = None


@dataclasses.dataclass(frozen=True)
class Members:
    """A page of what one or more selectors name: each entity once, by kind,
    then by owner, then newest first."""
    members: List[Resolved]
    total: int
    """How many the selectors name in all."""
    next: Optional[Selector] = None
    """The member after which the next page starts; none on the last."""
    partial: Optional[List[str]] = None
    """Each source that listed only its newest members, whose older
    members the set may lack."""


@dataclasses.dataclass(frozen=True)
class MemoryLevel:
    stall_percent: int
    used_percent: int


@dataclasses.dataclass(frozen=True)
class Mention:
    """The entities one `[[selector]]` in a text names, as they stood when the
    text was written. A set keeps its members of that moment."""
    selector: Query
    """What it names: in full as Shoal keeps it, and in the reader's own
    numbering as a reader receives it. A current entity, such as `.`,
    is the entity it was."""
    total: int
    """How many entities it named in all."""
    written: str
    """The key between the brackets that the text holds: the selector as
    its writer wrote it, or, in an alert that quotes posts, the whole
    selector, followed by `~2`, `~3` and so on for each other snapshot
    by that selector."""
    entities: Optional[List[Mentioned]] = None
    """The entities it named, at most [`MAX_MEMBERS`]."""


@dataclasses.dataclass(frozen=True)
class Mentioned:
    """One entity a reference names."""
    kind: Kind
    selector: Selector
    name: Optional[str] = None
    numbers: Optional[List[Selector]] = None
    """The selector each space that numbered the thread when the text was
    written gives it, for a thread."""
    state: Optional[str] = None
    """Its state when the text was written, in words, such as `working`
    or `open`."""
    url: Optional[str] = None


@dataclasses.dataclass(frozen=True)
class MergeEvent:
    commit: CommitId
    pr: Optional[str] = None


@dataclasses.dataclass(frozen=True)
class MergePush:
    reference: str
    remote: str


@dataclasses.dataclass(frozen=True)
class MergeSpecification:
    """A merge decision covers the branch at one commit, whether it pushes the
    default branch afterwards and what else that push publishes, and the
    sensitive files it warned about; later commits or another warning need a
    new one."""
    branch: BranchName
    head: CommitId
    method: MergeMethod
    changed_on_both_sides: Optional[List[str]] = None
    message: Optional[str] = None
    push: Optional[MergePush] = None
    unpushed: Optional[CommitId] = None
    """The default branch's commit when the push publishes commits of it
    besides the merge's, so other local commits need another decision;
    none otherwise, so a sync of the default branch needs none."""


@dataclasses.dataclass(frozen=True)
class MilestoneChangeSet:
    set: str


@dataclasses.dataclass(frozen=True)
class MissingSpace:
    error: str
    space: SpaceSelector


@dataclasses.dataclass(frozen=True)
class Mode:
    branch: bool
    name: str
    repository: bool
    weight: Weight
    worktree: bool
    label: Optional[str] = None


@dataclasses.dataclass(frozen=True)
class MoreFiles:
    added: _codec.Wide
    files: int
    removed: _codec.Wide


@dataclasses.dataclass(frozen=True)
class NewCodeRef:
    path: str
    """A file or directory, by absolute path, in the worktree of a space
    the caller's scope reaches, which the reference names."""
    contents: Optional[str] = None
    lines: Optional[Lines] = None


@dataclasses.dataclass(frozen=True)
class NewFile:
    """A file to attach, by absolute path."""
    path: str
    title: Optional[str] = None


@dataclasses.dataclass(frozen=True)
class NewIssue:
    assignees: List[str]
    attachments: List[Attachment]
    body: str
    labels: List[str]
    title: str
    milestone: Optional[str] = None


@dataclasses.dataclass(frozen=True)
class NewLabel:
    """`exclusive` asks for a setting explicitly; without it, a new label is
    exclusive only where its forge derives that from the name."""
    color: LabelColor
    description: str
    name: str
    exclusive: Optional[bool] = None


@dataclasses.dataclass(frozen=True)
class NewPull:
    assignees: List[str]
    attachments: List[Attachment]
    base: BranchName
    body: str
    draft: bool
    head: BranchName
    labels: List[str]
    reviewers: List[str]
    title: str
    head_repository: Optional[str] = None
    milestone: Optional[str] = None


@dataclasses.dataclass(frozen=True)
class NewStep:
    """A step of a space's plan."""
    name: str
    state: StepState


@dataclasses.dataclass(frozen=True)
class OfferChoices:
    _tag = ("kind", "choices")
    choices: List[str]
    kind: Literal["choices"] = "choices"
    reason: Optional[str] = None
    recommend: Optional[str] = None


@dataclasses.dataclass(frozen=True)
class OfferSurface:
    _tag = ("kind", "surface")
    surface: Surface
    kind: Literal["surface"] = "surface"


@dataclasses.dataclass(frozen=True)
class OomBackoff:
    kills: int
    until: Optional[UnixTime] = None


@dataclasses.dataclass(frozen=True)
class OpenItem:
    blocks: List[SpaceId]
    item: Item
    queued: List[QueuedLaunch]
    repository_id: RepositoryId
    spaces: List[LinkingSpace]


@dataclasses.dataclass(frozen=True)
class OpenLevels:
    """The levels memory must read below for admission to open: memory in
    use, some task's stall over the last minute and every task's over the
    last ten seconds."""
    full_stall_percent: int
    stall_percent: int
    used_percent: int


@dataclasses.dataclass(frozen=True)
class Origin:
    host: HostName
    data: Optional[Dict[str, str]] = None
    group: Optional[str] = None
    instance: Optional[str] = None
    """What tells the place apart from a later one under the same ID, for a
    host that reuses IDs."""
    nested: Optional[Origin] = None
    owned: Optional[bool] = None
    place: Optional[str] = None


@dataclasses.dataclass(frozen=True)
class OwnedItem:
    role: ItemRole
    url: ItemRef


@dataclasses.dataclass(frozen=True)
class PartyNumber:
    item: int
    selector: str
    space_id: SpaceId
    space_number: SpaceNumber


@dataclasses.dataclass(frozen=True)
class Permission:
    from_: PermissionSource = _codec.named("from")
    value: Opening


@dataclasses.dataclass(frozen=True)
class Permission2:
    from_: PermissionSource = _codec.named("from")
    value: OtherRepositories


@dataclasses.dataclass(frozen=True)
class Permission3:
    from_: PermissionSource = _codec.named("from")
    value: Pushes


@dataclasses.dataclass(frozen=True)
class Permission4:
    from_: PermissionSource = _codec.named("from")
    value: Acting


@dataclasses.dataclass(frozen=True)
class Permission5:
    from_: PermissionSource = _codec.named("from")
    value: Allowed


@dataclasses.dataclass(frozen=True)
class Permission6:
    from_: PermissionSource = _codec.named("from")
    value: ToolCalls


@dataclasses.dataclass(frozen=True)
class PermissionChange:
    """What `--permission` assignments change in the permissions an agent was
    given: each key `set` names takes its value, each `KEY=mode` in `dropped`
    loses the one it was given, and the rest keep theirs."""
    dropped: Optional[List[PermissionKey]] = None
    set: Optional[PermissionsConfig] = None


@dataclasses.dataclass(frozen=True)
class Permissions:
    admin: Permission4
    agent_tool_calls: Permission6
    api_writes: Permission4
    ci_approve: Permission4
    control_any_space: Permission4
    daemon: Permission4
    decide: Permission5
    issue_open: Permission
    issue_other_repositories: Permission2
    labels: Permission4
    merge: Permission
    notifications: Permission5
    pr_open: Permission
    pr_review: Permission4
    push: Permission3
    read_any_space: Permission4
    read_store: Permission4
    skills: Permission4
    skip_queue: Permission4
    triggers: Permission4
    user_holds: Permission4


@dataclasses.dataclass(frozen=True)
class PermissionsConfig:
    admin: Optional[Acting] = None
    agent_tool_calls: Optional[ToolCalls] = None
    api_writes: Optional[Acting] = None
    ci_approve: Optional[Acting] = None
    control_any_space: Optional[Acting] = None
    daemon: Optional[Acting] = None
    decide: Optional[Allowed] = None
    issue_open: Optional[Opening] = None
    issue_other_repositories: Optional[OtherRepositories] = None
    labels: Optional[Acting] = None
    merge: Optional[Opening] = None
    notifications: Optional[Allowed] = None
    pr_open: Optional[Opening] = None
    pr_review: Optional[Acting] = None
    push: Optional[Pushes] = None
    read_any_space: Optional[Acting] = None
    read_store: Optional[Acting] = None
    skills: Optional[Acting] = None
    skip_queue: Optional[Acting] = None
    triggers: Optional[Acting] = None
    user_holds: Optional[Acting] = None


@dataclasses.dataclass(frozen=True)
class PortReservation:
    env_var: str
    name: str
    port: int
    workspace_id: SpaceId
    reason: Optional[str] = None


@dataclasses.dataclass(frozen=True)
class PortSpecification:
    env: str
    on_conflict: ConflictPolicy
    range: Tuple[int, int]
    """Automatic range as `[start, end]`."""
    preferred: Optional[int] = None


@dataclasses.dataclass(frozen=True)
class Post:
    created_at: UnixTime
    id: _codec.Wide
    number: int
    """Its number in the thread, from 1, which `post3` selects."""
    sender: Sender
    text: str
    alert: Optional[MarkedAlert] = None
    amended_at: Optional[UnixTime] = None
    """When its writer last replaced its text."""
    answer: Optional[Answer] = None
    edits: Optional[List[EditDiff]] = None
    files: Optional[List[SentFile]] = None
    forwarded_to: Optional[Holder] = None
    in_chat: Optional[bool] = None
    invited: Optional[List[Holder]] = None
    """The parties it brought into the thread as participants, its text
    the note that says why."""
    reactions: Optional[List[PostReaction]] = None
    """The parties' reactions, in the order they gave them."""
    references: Optional[List[Reference]] = None
    """The entities its text names and the places in code it points at."""
    side: Optional[Side] = None
    """The side it came from; none for a participant's post, from a space
    on neither side, which leaves whose turn it is as it was."""
    space: Optional[ThreadSpace] = None
    ui: Optional[Surface] = None


@dataclasses.dataclass(frozen=True)
class PostReaction:
    """The reaction `reaction` that the party `by` gave a post."""
    by: Holder
    reaction: ReactionName


@dataclasses.dataclass(frozen=True)
class PrStatus:
    checks: List[CheckResult]
    url: ItemRef
    errors: Optional[List[str]] = None
    merge_conflicts: Optional[bool] = None
    review: Optional[ReviewState2] = None
    state: Optional[ItemState] = None
    waiting_runs: Optional[List[WaitingRun]] = None


@dataclasses.dataclass(frozen=True)
class PrSummary:
    base: BranchName
    draft: bool
    head: BranchName
    head_commit: Optional[CommitId] = None
    """The commit its head branch points to, where the listing reports it."""


@dataclasses.dataclass(frozen=True)
class Predicted:
    """The least admission counted a run at while it ran by a prediction, and
    how many earlier runs that prediction read."""
    from_: int = _codec.named("from")
    least: _codec.Wide


@dataclasses.dataclass(frozen=True)
class PreparationWaitBase:
    _tag = ("for", "base")
    space: str
    for_: Literal["base"] = _codec.named("for", default="base")


@dataclasses.dataclass(frozen=True)
class PreparationWaitBlockers:
    _tag = ("for", "blockers")
    blocked_by: List[str]
    for_: Literal["blockers"] = _codec.named("for", default="blockers")


@dataclasses.dataclass(frozen=True)
class PreparationWaitCopy:
    _tag = ("for", "copy")
    space: str
    for_: Literal["copy"] = _codec.named("for", default="copy")


@dataclasses.dataclass(frozen=True)
class PreparationWaitDisk:
    _tag = ("for", "disk")
    for_: Literal["disk"] = _codec.named("for", default="disk")


@dataclasses.dataclass(frozen=True)
class PreparationWaitStopped:
    _tag = ("for", "stopped")
    for_: Literal["stopped"] = _codec.named("for", default="stopped")


@dataclasses.dataclass(frozen=True)
class PresenceFailed:
    _tag = ("state", "failed")
    state: Literal["failed"] = "failed"


@dataclasses.dataclass(frozen=True)
class PresenceMoving:
    _tag = ("state", "moving")
    phase: MovePhase
    state: Literal["moving"] = "moving"


@dataclasses.dataclass(frozen=True)
class PresencePreparing:
    _tag = ("state", "preparing")
    state: Literal["preparing"] = "preparing"


@dataclasses.dataclass(frozen=True)
class PresenceReady:
    _tag = ("state", "ready")
    state: Literal["ready"] = "ready"


@dataclasses.dataclass(frozen=True)
class PresenceReconciling:
    _tag = ("state", "reconciling")
    state: Literal["reconciling"] = "reconciling"


@dataclasses.dataclass(frozen=True)
class PresenceRemoving:
    _tag = ("state", "removing")
    state: Literal["removing"] = "removing"


@dataclasses.dataclass(frozen=True)
class PresenceRestoring:
    _tag = ("state", "restoring")
    state: Literal["restoring"] = "restoring"


@dataclasses.dataclass(frozen=True)
class PresenceStopping:
    _tag = ("state", "stopping")
    state: Literal["stopping"] = "stopping"


@dataclasses.dataclass(frozen=True)
class PresenceUpdating:
    _tag = ("state", "updating")
    state: Literal["updating"] = "updating"


@dataclasses.dataclass(frozen=True)
class PressureReadingCriticalLevel:
    _tag = ("signal", "critical_level")
    signal: Literal["critical_level"] = "critical_level"


@dataclasses.dataclass(frozen=True)
class PressureReadingFullStall:
    _tag = ("signal", "full_stall")
    of: Measured
    threshold: int
    value: Percent
    signal: Literal["full_stall"] = "full_stall"


@dataclasses.dataclass(frozen=True)
class PressureReadingInUse:
    _tag = ("signal", "in_use")
    of: Measured
    threshold: int
    value: Percent
    signal: Literal["in_use"] = "in_use"


@dataclasses.dataclass(frozen=True)
class Profile:
    approval_lifetime: Lifetime
    device: str
    requires_approval: bool
    runtime: str
    """Empty selects the latest available compatible iOS runtime."""


@dataclasses.dataclass(frozen=True)
class Progress:
    steps: List[Step]
    updated_at: UnixTime
    blockers: Optional[List[RecordedBlocker]] = None
    current: Optional[StepNumber] = None
    status: Optional[str] = None


@dataclasses.dataclass(frozen=True)
class ProposedAt:
    commit: CommitId
    branch: Optional[BranchName] = None


@dataclasses.dataclass(frozen=True)
class ProposedLabelChangeCreate:
    create: NewLabel


@dataclasses.dataclass(frozen=True)
class ProposedLabelChangeDelete:
    delete: DeletionPlan


@dataclasses.dataclass(frozen=True)
class ProposedLabelChangeEdit:
    current: Identified
    edit: LabelEdit


@dataclasses.dataclass(frozen=True)
class ProposedLabelChangeEdit2:
    edit: ProposedLabelChangeEdit


@dataclasses.dataclass(frozen=True)
class Protection:
    cause: EndCause
    between_turns: Optional[bool] = None


@dataclasses.dataclass(frozen=True)
class ProxyRetry:
    attempt: int
    """The attempt that failed, from 1."""
    failure: TurnFailure
    next_at: UnixTime


@dataclasses.dataclass(frozen=True)
class PullSpecification:
    branch: BranchName
    """The workspace's branch the PR comes from, which a rename outdates,
    since its remote may publish it under another name."""
    commit: CommitId
    pull: NewPull
    """Boxed, so a PR proposal stays near the size of the other requests."""
    agent: Optional[Agent] = None
    follow_up: Optional[Edit] = None
    push: Optional[PushSpecification] = None


@dataclasses.dataclass(frozen=True)
class PushSpecification:
    """A push of one ref that the `push` permission held back, which approval
    runs as recorded: the commit, not whatever the branch has by then."""
    destination: str
    remote: str
    agent: Optional[Agent] = None
    commit: Optional[CommitId] = None
    replaces: Optional[str] = None
    """For a forced push or a deletion, the commit the remote ref had when
    it was requested, which it must still have, or empty when the ref
    must not exist; a push without one only fast-forwards."""
    source: Optional[BranchName] = None
    """The workspace's branch the push publishes, when it publishes the
    branch the workspace had at the request, which a change of that
    branch then outdates."""
    url: Optional[str] = None
    """The one push URL of `remote` the push goes to, when the remote has
    several and Git pushed to each on its own; none pushes wherever the
    remote does."""


@dataclasses.dataclass(frozen=True)
class QueueEntry:
    agent: Agent
    created_at: UnixTime
    id: QueueEntryId
    kind: QueueKind
    name: SpaceName
    state: QueueState
    blockers: Optional[List[str]] = None
    """What still blocks a waiting launch: workspace and queued launch
    names, issue URLs, `its setup` and `the hub's pool`."""
    command: Optional[str] = None
    error: Optional[str] = None
    estimate: Optional[Estimate] = None
    execution: Optional[ExecutionId] = None
    issue_title: Optional[str] = None
    job: Optional[QueuedJob] = None
    mode: Optional[str] = None
    narrowing: Optional[PermissionsConfig] = None
    position: Optional[int] = None
    """1-based; `None` once starting."""
    queued_by: Optional[SpaceId] = None
    rank: Optional[QueueRank] = None
    repository_id: Optional[RepositoryId] = None
    space_id: Optional[SpaceId] = None
    """The space a launch starts its agent in, or a restore's own; none for
    a chat's launch its caller records once admitted, and a CI job's."""
    wait: Optional[EntryWait] = None
    """What a waiting entry waits for; none once it starts or fails."""


@dataclasses.dataclass(frozen=True)
class QueueRank:
    priority: Priority
    tier: Tier
    last: Optional[Last] = None
    priority_from: Optional[InheritedRank] = None
    shared_areas: Optional[List[SharedArea]] = None
    tier_from: Optional[InheritedRank] = None


@dataclasses.dataclass(frozen=True)
class Queued:
    expires_at: UnixTime
    machine: MemberId
    name: str
    last_seen: Optional[UnixTime] = None


@dataclasses.dataclass(frozen=True)
class QueuedJob:
    job: WaitingJob
    run: JobRun
    default_branch: Optional[bool] = None
    lower_bound: Optional[_codec.Wide] = None
    """The bytes a run of the job needs at least, as protection stopping
    its earlier attempt on a machine of the hub showed. Every machine's
    estimate of it starts from this lower bound."""
    space_ids: Optional[List[SpaceId]] = None
    """The spaces its run is for: those that link the run's PR, workspaces
    first, or the workspace that owns the branch it ran on."""


@dataclasses.dataclass(frozen=True)
class QueuedLaunch:
    blockers: List[str]
    entry: QueueEntryId
    held_by: Optional[HeldBy] = None


@dataclasses.dataclass(frozen=True)
class ReachedSpace:
    id: SpaceId
    name: SpaceName
    number: SpaceNumber
    worktree: bool
    wakes: Optional[bool] = None
    """Whether the alert starts the turn of the space's agent, rather than
    waiting for its next activity."""


@dataclasses.dataclass(frozen=True)
class RecipientsSpace:
    _tag = ("kind", "space")
    space: SpaceSelector
    kind: Literal["space"] = "space"


@dataclasses.dataclass(frozen=True)
class RecipientsSpaces:
    _tag = ("kind", "spaces")
    spaces: List[SpaceSelector]
    kind: Literal["spaces"] = "spaces"


@dataclasses.dataclass(frozen=True)
class RecipientsUp:
    _tag = ("kind", "up")
    kind: Literal["up"] = "up"


@dataclasses.dataclass(frozen=True)
class RecordKey:
    """What names a record among those of its kind. The ID is opaque: compare
    it, never parse it."""
    id: str
    kind: RecordKind


@dataclasses.dataclass(frozen=True)
class RecordedBlocker:
    kind: BlockerKind
    name: str
    reason: str
    target: str
    lookup_failed: Optional[str] = None


@dataclasses.dataclass(frozen=True)
class RefWorktree:
    branch: Optional[BranchName] = None


@dataclasses.dataclass(frozen=True)
class ReferenceCode:
    _tag = ("target", "code")
    id: _codec.Wide
    latest: CodeAt
    original: CodeAt
    space: ThreadSpace
    state: CodeState
    target: Literal["code"] = "code"
    commit: Optional[CommitId] = None
    snippet: Optional[str] = None


@dataclasses.dataclass(frozen=True)
class ReferenceEntities:
    _tag = ("target", "entities")
    selector: Query
    """What it names: in full as Shoal keeps it, and in the reader's own
    numbering as a reader receives it. A current entity, such as `.`,
    is the entity it was."""
    total: int
    """How many entities it named in all."""
    written: str
    """The key between the brackets that the text holds: the selector as
    its writer wrote it, or, in an alert that quotes posts, the whole
    selector, followed by `~2`, `~3` and so on for each other snapshot
    by that selector."""
    target: Literal["entities"] = "entities"
    entities: Optional[List[Mentioned]] = None
    """The entities it named, at most [`MAX_MEMBERS`]."""


@dataclasses.dataclass(frozen=True)
class RefusedSpace:
    error: str
    id: SpaceId
    name: SpaceName
    number: SpaceNumber
    worktree: bool


@dataclasses.dataclass(frozen=True)
class Registered:
    origin: str
    agents: Optional[List[str]] = None
    default_agent: Optional[str] = None
    demand: Optional[Demand] = None
    modes: Optional[List[Mode]] = None
    seed_delay: Optional[SeedDelay] = None
    """How long until its seed holds the default branch's tip under the
    current settings; none where it keeps no seed or cannot tell."""


@dataclasses.dataclass(frozen=True)
class Registration:
    url: ItemRef
    error: Optional[str] = None
    workers: Optional[List[Worker]] = None


@dataclasses.dataclass(frozen=True)
class Registration2:
    error: Optional[str] = None
    head: Optional[CommitId] = None
    merged_head: Optional[CommitId] = None
    urls: Optional[List[ItemRef]] = None


@dataclasses.dataclass(frozen=True)
class ReportedSession:
    """A session an agent of a space reported. Sessions its hooks never
    reported, such as those before a `/clear`, stay unknown."""
    agent: Agent
    current: bool
    session: AgentSessionId
    continued_from: Optional[HandedOverSession] = None
    execution: Optional[ExecutionId] = None


@dataclasses.dataclass(frozen=True)
class ReportedSessions:
    sessions: List[ReportedSession]
    space_id: SpaceId


@dataclasses.dataclass(frozen=True)
class ReportedStatus:
    machine: Member
    space: Listed
    pooled: Optional[bool] = None


@dataclasses.dataclass(frozen=True)
class Repository:
    id: RepositoryId
    last_used: _codec.Wide
    """Monotonic usage counter; higher means more recently used."""
    number: RepositoryNumber
    path: str
    source: str
    workspaces_dir: str
    """`<root_dir>/<name>`: parent of this repository's workspaces and of its
    URL clone. Reserved at registration and moved only into a new
    `root_dir`."""
    contribution: Optional[bool] = None
    name: Optional[str] = None
    shared_url: Optional[str] = None


@dataclasses.dataclass(frozen=True)
class RepositoryItems:
    repository_id: RepositoryId
    error: Optional[str] = None
    read_at: Optional[UnixTime] = None


@dataclasses.dataclass(frozen=True)
class RepositoryOrigin:
    """A repository as every machine tells it: by its origin, never by the ID
    each machine gives it, with the name its machine shows."""
    name: str
    origin: Optional[str] = None
    """The key [`crate::repository::url_key`] gives its origin remote's URL,
    which `shoal move` matches repositories by; none for a checkout
    without one."""
    url: Optional[str] = None
    """The URL its origin remote is fetched from, which a machine without
    the repository clones."""


@dataclasses.dataclass(frozen=True)
class RepositoryView:
    id: RepositoryId
    path: str


@dataclasses.dataclass(frozen=True)
class ResolutionAnswered:
    _tag = ("outcome", "answered")
    by: Sender
    resolved_at: UnixTime
    outcome: Literal["answered"] = "answered"
    by_space: Optional[SpaceId] = None


@dataclasses.dataclass(frozen=True)
class ResolutionClosed:
    _tag = ("outcome", "closed")
    by: Sender
    resolved_at: UnixTime
    cause: CloseCause
    outcome: Literal["closed"] = "closed"
    by_space: Optional[SpaceId] = None


@dataclasses.dataclass(frozen=True)
class ResolutionDeferred:
    _tag = ("outcome", "deferred")
    by: Sender
    resolved_at: UnixTime
    issue: str
    outcome: Literal["deferred"] = "deferred"
    by_space: Optional[SpaceId] = None


@dataclasses.dataclass(frozen=True)
class ResolutionDismissed:
    _tag = ("outcome", "dismissed")
    by: Sender
    resolved_at: UnixTime
    login: str
    outcome: Literal["dismissed"] = "dismissed"
    by_space: Optional[SpaceId] = None


@dataclasses.dataclass(frozen=True)
class ResolutionDone:
    _tag = ("outcome", "done")
    by: Sender
    resolved_at: UnixTime
    outcome: Literal["done"] = "done"
    by_space: Optional[SpaceId] = None


@dataclasses.dataclass(frozen=True)
class ResolutionDuplicate:
    _tag = ("outcome", "duplicate")
    by: Sender
    resolved_at: UnixTime
    of: ItemNumber
    outcome: Literal["duplicate"] = "duplicate"
    by_space: Optional[SpaceId] = None


@dataclasses.dataclass(frozen=True)
class ResolutionFalsePositive:
    _tag = ("outcome", "false-positive")
    by: Sender
    resolved_at: UnixTime
    reason: str
    outcome: Literal["false-positive"] = "false-positive"
    by_space: Optional[SpaceId] = None


@dataclasses.dataclass(frozen=True)
class ResolutionFixed:
    _tag = ("outcome", "fixed")
    by: Sender
    resolved_at: UnixTime
    outcome: Literal["fixed"] = "fixed"
    by_space: Optional[SpaceId] = None


@dataclasses.dataclass(frozen=True)
class ResolutionWithdrawn:
    _tag = ("outcome", "withdrawn")
    by: Sender
    resolved_at: UnixTime
    outcome: Literal["withdrawn"] = "withdrawn"
    by_space: Optional[SpaceId] = None
    reason: Optional[str] = None


@dataclasses.dataclass(frozen=True)
class ResolutionWontFix:
    _tag = ("outcome", "wont-fix")
    by: Sender
    resolved_at: UnixTime
    reason: str
    outcome: Literal["wont-fix"] = "wont-fix"
    by_space: Optional[SpaceId] = None


@dataclasses.dataclass(frozen=True)
class Resolved:
    entity: Entity
    selector: Selector


@dataclasses.dataclass(frozen=True)
class ResourceConfig:
    approval_lifetime: Lifetime
    capacity: int
    kind: ResourceKind
    requires_approval: bool
    reason: Optional[str] = None
    repo: Optional[str] = None


@dataclasses.dataclass(frozen=True)
class ResourceLease:
    acquirer: Acquirer
    created_at: UnixTime
    id: str
    mode: LockMode
    name: str
    pool: str
    resource: str
    scope: Scope
    workspace_id: SpaceId
    reason: Optional[str] = None
    repository: Optional[RepositoryView] = None


@dataclasses.dataclass(frozen=True)
class ResourceSpecification:
    definition: Definition
    member: str
    mode: LockMode
    repository: Optional[RepositoryView] = None


@dataclasses.dataclass(frozen=True)
class ReviewEvent:
    kind: Optional[ItemKind] = None
    url: Optional[str] = None


@dataclasses.dataclass(frozen=True)
class ReviewMark:
    created_at: UnixTime
    kind: Optional[ItemKind] = None
    url: Optional[ItemRef] = None
    warnings: Optional[List[str]] = None
    """Never stored."""


@dataclasses.dataclass(frozen=True)
class ReviewStatus:
    id: _codec.Wide
    number: int
    state: ReviewState
    status: str
    unresolved: int
    reviewer: Optional[ThreadSpace] = None


@dataclasses.dataclass(frozen=True)
class RunningAgent:
    execution: ExecutionId
    restorable: bool
    space_id: SpaceId
    agent: Optional[Agent] = None
    """`None` for an execution whose wrapper is gone, which may have run an agent."""
    interrupted: Optional[bool] = None
    origin: Optional[Origin] = None
    restarted_from: Optional[List[ExecutionId]] = None
    """The executions it ran as before restarts started it in new wrappers,
    while this daemon runs."""
    state: Optional[AgentState] = None
    """The turn state the agent reported last; unknown after a daemon restart
    until it reports again."""
    stopped: Optional[Protection] = None


@dataclasses.dataclass(frozen=True)
class SecretSpecification:
    """A secret grant covers the configured source; changing the value or the
    tools it serves needs a new decision."""
    tools: List[str]
    value: Value


@dataclasses.dataclass(frozen=True)
class Sent:
    now: List[ReachedSpace]
    on_start: List[ReachedSpace]
    alerts: Optional[List[_codec.Wide]] = None
    missing: Optional[List[MissingSpace]] = None
    """Members of a set that no machine has any more, as a removal since
    the set resolved leaves them."""
    passed_up: Optional[bool] = None
    refused: Optional[List[RefusedSpace]] = None
    user: Optional[bool] = None
    without_agent: Optional[List[ReachedSpace]] = None


@dataclasses.dataclass(frozen=True)
class SentFileMachine:
    id: _codec.Wide
    name: str
    space: SpaceId
    machine: str
    title: Optional[str] = None


@dataclasses.dataclass(frozen=True)
class SentFilePath:
    id: _codec.Wide
    name: str
    space: SpaceId
    path: str
    title: Optional[str] = None


@dataclasses.dataclass(frozen=True)
class SessionCopy:
    agent: Agent
    file: str
    integration: IntegrationKind
    session: AgentSessionId
    transcript: Optional[bool] = None


@dataclasses.dataclass(frozen=True)
class SessionEnd:
    reached: SignalTarget
    signal: EndingSignal


@dataclasses.dataclass(frozen=True)
class SettlingDeferred:
    _tag = ("outcome", "deferred")
    post: _codec.Wide
    issue: str
    outcome: Literal["deferred"] = "deferred"


@dataclasses.dataclass(frozen=True)
class SettlingFalsePositive:
    _tag = ("outcome", "false-positive")
    post: _codec.Wide
    reason: str
    outcome: Literal["false-positive"] = "false-positive"


@dataclasses.dataclass(frozen=True)
class SettlingWithdrawn:
    _tag = ("outcome", "withdrawn")
    post: _codec.Wide
    outcome: Literal["withdrawn"] = "withdrawn"
    reason: Optional[str] = None


@dataclasses.dataclass(frozen=True)
class SettlingWontFix:
    _tag = ("outcome", "wont-fix")
    post: _codec.Wide
    reason: str
    outcome: Literal["wont-fix"] = "wont-fix"


@dataclasses.dataclass(frozen=True)
class SharedArea:
    """An area a launch shares. Each of `spaces` is a space's number, or its
    name when it has none."""
    area: str
    spaces: List[str]


@dataclasses.dataclass(frozen=True)
class ShoalEvent:
    created_at: UnixTime
    id: _codec.Wide
    kind: ShoalEventKind
    error: Optional[str] = None
    removed: Optional[List[SpaceName]] = None
    version: Optional[str] = None


@dataclasses.dataclass(frozen=True)
class Simulator:
    acquirer: Acquirer
    device: str
    id: str
    last_used: UnixTime
    runtime: str
    state: SimulatorState
    error: Optional[str] = None
    installed_apps: Optional[int] = None
    last_workspace_id: Optional[SpaceId] = None
    lease_name: Optional[str] = None
    reason: Optional[str] = None
    udid: Optional[str] = None
    workspace_id: Optional[SpaceId] = None


@dataclasses.dataclass(frozen=True)
class SimulatorEvent:
    device: str
    name: str
    runtime: str
    udid: Optional[str] = None


@dataclasses.dataclass(frozen=True)
class SimulatorSpecification:
    clean: bool
    profile: Profile


@dataclasses.dataclass(frozen=True)
class SleepModeAwake:
    _tag = ("kind", "awake")
    kind: Literal["awake"] = "awake"


@dataclasses.dataclass(frozen=True)
class SleepModeManual:
    _tag = ("kind", "manual")
    kind: Literal["manual"] = "manual"
    interrupt: Optional[bool] = None
    timer: Optional[WakeTimer] = None


@dataclasses.dataclass(frozen=True)
class SleepModePermanent:
    _tag = ("kind", "permanent")
    kind: Literal["permanent"] = "permanent"
    timer: Optional[WakeTimer] = None


@dataclasses.dataclass(frozen=True)
class SleepModeTurn:
    _tag = ("kind", "turn")
    kind: Literal["turn"] = "turn"
    timer: Optional[WakeTimer] = None


@dataclasses.dataclass(frozen=True)
class Slept:
    number: SpaceNumber
    space: SpaceName
    idle_wake_minutes: Optional[_codec.Wide] = None
    sleep: Optional[Sleep] = None
    wake_at: Optional[UnixTime] = None


@dataclasses.dataclass(frozen=True)
class SourceConfig:
    config: ConfigLayer


@dataclasses.dataclass(frozen=True)
class Space2At:
    disposable: bool
    id: SpaceId
    links: SpaceLinks
    name: SpaceName
    number: SpaceNumber
    """Unique among the spaces that exist; freed when it goes."""
    space_state: SpaceState
    """The worktree's own state is its `state` field."""
    started_at: UnixTime
    workdir: Workdir
    checkout: Checkout
    path: str
    repository_id: RepositoryId
    setup_skipped: bool
    state: WorkspaceState
    worktree_id: WorktreeId
    worktree_number: WorktreeNumber
    at: StartingCommit
    accesses: Optional[List[WorktreeAccess]] = None
    agent: Optional[Agent] = None
    """Its agent: the one its execution runs, else the one it saved last,
    else the one its queued launch starts; none once its saved sessions
    were discarded."""
    agent_state: Optional[AgentStatus] = None
    asleep: Optional[Asleep] = None
    children: Optional[List[SpaceRef]] = None
    completion: Optional[Completion] = None
    coordinator_state: Optional[AgentState] = None
    """In a list, the turn state its coordinator's agent reports while no
    agent of its own has started here, so that agent does its work."""
    hidden: Optional[bool] = None
    holds: Optional[List[SpaceHold]] = None
    job: Optional[QueuedJob] = None
    """The CI job the runner runs in it, where a list or status shows it."""
    labels: Optional[List[str]] = None
    mode: Optional[str] = None
    narrowing: Optional[PermissionsConfig] = None
    parent: Optional[SpaceRef] = None
    progress: Optional[Progress] = None
    restart: Optional[AgentRestart] = None
    review: Optional[List[ReviewMark]] = None
    sleep: Optional[Sleep] = None
    tmp_dir: Optional[str] = None
    usage: Optional[WorkspaceUsage] = None
    """What its processes used at the latest usage sample, where a list
    or status shows it: in a workspace, or in a CI job's task space."""
    wake_at: Optional[UnixTime] = None
    base_worktree: Optional[WrittenWorktree] = None
    """The worktree whose branch this one builds on."""
    builds_on: Optional[_codec.Wide] = None
    copied_from: Optional[CopiedFrom] = None
    error: Optional[str] = None
    latest_review: Optional[ReviewStatus] = None
    preparation_waits: Optional[PreparationWait] = None
    stacked_worktrees: Optional[List[WrittenWorktree]] = None
    """The worktrees that build on this one's branch."""


@dataclasses.dataclass(frozen=True)
class Space2Branch:
    disposable: bool
    id: SpaceId
    links: SpaceLinks
    name: SpaceName
    number: SpaceNumber
    """Unique among the spaces that exist; freed when it goes."""
    space_state: SpaceState
    """The worktree's own state is its `state` field."""
    started_at: UnixTime
    workdir: Workdir
    checkout: Checkout
    path: str
    repository_id: RepositoryId
    setup_skipped: bool
    state: WorkspaceState
    worktree_id: WorktreeId
    worktree_number: WorktreeNumber
    branch: BranchName
    accesses: Optional[List[WorktreeAccess]] = None
    agent: Optional[Agent] = None
    """Its agent: the one its execution runs, else the one it saved last,
    else the one its queued launch starts; none once its saved sessions
    were discarded."""
    agent_state: Optional[AgentStatus] = None
    asleep: Optional[Asleep] = None
    children: Optional[List[SpaceRef]] = None
    completion: Optional[Completion] = None
    coordinator_state: Optional[AgentState] = None
    """In a list, the turn state its coordinator's agent reports while no
    agent of its own has started here, so that agent does its work."""
    hidden: Optional[bool] = None
    holds: Optional[List[SpaceHold]] = None
    job: Optional[QueuedJob] = None
    """The CI job the runner runs in it, where a list or status shows it."""
    labels: Optional[List[str]] = None
    mode: Optional[str] = None
    narrowing: Optional[PermissionsConfig] = None
    parent: Optional[SpaceRef] = None
    progress: Optional[Progress] = None
    restart: Optional[AgentRestart] = None
    review: Optional[List[ReviewMark]] = None
    sleep: Optional[Sleep] = None
    tmp_dir: Optional[str] = None
    usage: Optional[WorkspaceUsage] = None
    """What its processes used at the latest usage sample, where a list
    or status shows it: in a workspace, or in a CI job's task space."""
    wake_at: Optional[UnixTime] = None
    base_worktree: Optional[WrittenWorktree] = None
    """The worktree whose branch this one builds on."""
    builds_on: Optional[_codec.Wide] = None
    copied_from: Optional[CopiedFrom] = None
    error: Optional[str] = None
    latest_review: Optional[ReviewStatus] = None
    preparation_waits: Optional[PreparationWait] = None
    stacked_worktrees: Optional[List[WrittenWorktree]] = None
    """The worktrees that build on this one's branch."""


@dataclasses.dataclass(frozen=True)
class SpaceBare:
    disposable: bool
    id: SpaceId
    links: SpaceLinks
    name: SpaceName
    number: SpaceNumber
    """Unique among the spaces that exist; freed when it goes."""
    space_state: SpaceState
    """The worktree's own state is its `state` field."""
    started_at: UnixTime
    workdir: Workdir
    accesses: Optional[List[WorktreeAccess]] = None
    agent: Optional[Agent] = None
    """Its agent: the one its execution runs, else the one it saved last,
    else the one its queued launch starts; none once its saved sessions
    were discarded."""
    agent_state: Optional[AgentStatus] = None
    asleep: Optional[Asleep] = None
    children: Optional[List[SpaceRef]] = None
    completion: Optional[Completion] = None
    coordinator_state: Optional[AgentState] = None
    """In a list, the turn state its coordinator's agent reports while no
    agent of its own has started here, so that agent does its work."""
    hidden: Optional[bool] = None
    holds: Optional[List[SpaceHold]] = None
    job: Optional[QueuedJob] = None
    """The CI job the runner runs in it, where a list or status shows it."""
    labels: Optional[List[str]] = None
    mode: Optional[str] = None
    narrowing: Optional[PermissionsConfig] = None
    parent: Optional[SpaceRef] = None
    progress: Optional[Progress] = None
    restart: Optional[AgentRestart] = None
    review: Optional[List[ReviewMark]] = None
    sleep: Optional[Sleep] = None
    task: Optional[SpaceTask] = None
    tmp_dir: Optional[str] = None
    usage: Optional[WorkspaceUsage] = None
    """What its processes used at the latest usage sample, where a list
    or status shows it: in a workspace, or in a CI job's task space."""
    wake_at: Optional[UnixTime] = None
    repository_id: Optional[RepositoryId] = None


@dataclasses.dataclass(frozen=True)
class SpaceHold:
    created_at: UnixTime
    name: str
    placed_by: HoldPlacer
    space_id: SpaceId
    reason: Optional[str] = None


@dataclasses.dataclass(frozen=True)
class SpaceLinks:
    issues: List[LinkedItem]
    opened: List[LinkedItem]
    prs: List[LinkedItem]
    related: List[LinkedItem]
    assignees: Optional[List[IssueAssignee]] = None
    subject: Optional[ItemRef] = None


@dataclasses.dataclass(frozen=True)
class SpaceRecord:
    space: Space
    agent: Optional[AgentActivity] = None


@dataclasses.dataclass(frozen=True)
class SpaceRef:
    id: SpaceId
    name: SpaceName
    worktree: Optional[RefWorktree] = None


@dataclasses.dataclass(frozen=True)
class SpaceState:
    """What only a live check shows, such as a worktree's files or the processes
    in its directory, stays outside the state."""
    agent: AgentStage
    presence: Presence
    retention: List[Claim]
    """In the order cleanup checks the claims."""
    work: Work


@dataclasses.dataclass(frozen=True)
class SpaceStatusChat:
    _tag = ("kind", "chat")
    attached_files: int
    cleanup_reason: CleanupReason
    issues: List[Registration]
    pending_approvals: int
    prs: List[PrStatus]
    unread_notifications: _codec.Wide
    waiting_threads: int
    chat: Space
    kind: Literal["chat"] = "chat"
    cleanup_at: Optional[UnixTime] = None
    completion: Optional[Completion] = None
    issue_states: Optional[List[IssueStatus]] = None
    jobs: Optional[List[Space]] = None
    """The spaces of the CI jobs running for the space's PR or branch."""
    machine: Optional[Machine] = None
    permissions: Optional[Permissions] = None
    permissions_error: Optional[str] = None
    pr_cleanup: Optional[Registration2] = None
    proxy_retry: Optional[ProxyRetry] = None
    queued_agent: Optional[QueueEntry] = None
    """The launch or restore of the space's agent while it waits in the
    queue."""
    tokens: Optional[Turn] = None
    """The latest turn whose usage the space's agents recorded."""
    turn_retry: Optional[TurnRetry] = None
    waiting_jobs: Optional[List[QueueEntry]] = None


@dataclasses.dataclass(frozen=True)
class SpaceStatusWorkspace:
    _tag = ("kind", "workspace")
    attached_files: int
    cleanup_reason: CleanupReason
    issues: List[Registration]
    pending_approvals: int
    prs: List[PrStatus]
    unread_notifications: _codec.Wide
    waiting_threads: int
    executions: List[Execution]
    leftover_count: int
    leftovers: List[Leftover]
    ports: List[PortReservation]
    resources: List[ResourceLease]
    setup_finished: bool
    simulators: List[Simulator]
    workspace: Space2
    kind: Literal["workspace"] = "workspace"
    cleanup_at: Optional[UnixTime] = None
    completion: Optional[Completion] = None
    issue_states: Optional[List[IssueStatus]] = None
    jobs: Optional[List[Space]] = None
    """The spaces of the CI jobs running for the space's PR or branch."""
    machine: Optional[Machine] = None
    permissions: Optional[Permissions] = None
    permissions_error: Optional[str] = None
    pr_cleanup: Optional[Registration2] = None
    proxy_retry: Optional[ProxyRetry] = None
    queued_agent: Optional[QueueEntry] = None
    """The launch or restore of the space's agent while it waits in the
    queue."""
    tokens: Optional[Turn] = None
    """The latest turn whose usage the space's agents recorded."""
    turn_retry: Optional[TurnRetry] = None
    waiting_jobs: Optional[List[QueueEntry]] = None
    changed_on_both_sides: Optional[ChangedOnBothSides] = None
    """Boxed to keep the response small."""
    cleanup_error: Optional[str] = None
    containers: Optional[ContainerProject] = None
    diff: Optional[DiffSummary] = None
    diff_error: Optional[str] = None
    places: Optional[List[Origin]] = None
    readers: Optional[List[SpaceRef]] = None
    sync: Optional[CheckoutSync] = None


@dataclasses.dataclass(frozen=True)
class SpaceWithWorktreeAt:
    disposable: bool
    id: SpaceId
    links: SpaceLinks
    name: SpaceName
    number: SpaceNumber
    """Unique among the spaces that exist; freed when it goes."""
    space_state: SpaceState
    """The worktree's own state is its `state` field."""
    started_at: UnixTime
    workdir: Workdir
    checkout: Checkout
    path: str
    repository_id: RepositoryId
    setup_skipped: bool
    state: WorkspaceState
    worktree_id: WorktreeId
    worktree_number: WorktreeNumber
    at: StartingCommit
    accesses: Optional[List[WorktreeAccess]] = None
    agent: Optional[Agent] = None
    """Its agent: the one its execution runs, else the one it saved last,
    else the one its queued launch starts; none once its saved sessions
    were discarded."""
    agent_state: Optional[AgentStatus] = None
    asleep: Optional[Asleep] = None
    children: Optional[List[SpaceRef]] = None
    completion: Optional[Completion] = None
    coordinator_state: Optional[AgentState] = None
    """In a list, the turn state its coordinator's agent reports while no
    agent of its own has started here, so that agent does its work."""
    hidden: Optional[bool] = None
    holds: Optional[List[SpaceHold]] = None
    job: Optional[QueuedJob] = None
    """The CI job the runner runs in it, where a list or status shows it."""
    labels: Optional[List[str]] = None
    mode: Optional[str] = None
    narrowing: Optional[PermissionsConfig] = None
    parent: Optional[SpaceRef] = None
    progress: Optional[Progress] = None
    restart: Optional[AgentRestart] = None
    review: Optional[List[ReviewMark]] = None
    sleep: Optional[Sleep] = None
    task: Optional[SpaceTask] = None
    tmp_dir: Optional[str] = None
    usage: Optional[WorkspaceUsage] = None
    """What its processes used at the latest usage sample, where a list
    or status shows it: in a workspace, or in a CI job's task space."""
    wake_at: Optional[UnixTime] = None
    base_worktree: Optional[WrittenWorktree] = None
    """The worktree whose branch this one builds on."""
    builds_on: Optional[_codec.Wide] = None
    copied_from: Optional[CopiedFrom] = None
    error: Optional[str] = None
    latest_review: Optional[ReviewStatus] = None
    preparation_waits: Optional[PreparationWait] = None
    stacked_worktrees: Optional[List[WrittenWorktree]] = None
    """The worktrees that build on this one's branch."""


@dataclasses.dataclass(frozen=True)
class SpaceWithWorktreeBranch:
    disposable: bool
    id: SpaceId
    links: SpaceLinks
    name: SpaceName
    number: SpaceNumber
    """Unique among the spaces that exist; freed when it goes."""
    space_state: SpaceState
    """The worktree's own state is its `state` field."""
    started_at: UnixTime
    workdir: Workdir
    checkout: Checkout
    path: str
    repository_id: RepositoryId
    setup_skipped: bool
    state: WorkspaceState
    worktree_id: WorktreeId
    worktree_number: WorktreeNumber
    branch: BranchName
    accesses: Optional[List[WorktreeAccess]] = None
    agent: Optional[Agent] = None
    """Its agent: the one its execution runs, else the one it saved last,
    else the one its queued launch starts; none once its saved sessions
    were discarded."""
    agent_state: Optional[AgentStatus] = None
    asleep: Optional[Asleep] = None
    children: Optional[List[SpaceRef]] = None
    completion: Optional[Completion] = None
    coordinator_state: Optional[AgentState] = None
    """In a list, the turn state its coordinator's agent reports while no
    agent of its own has started here, so that agent does its work."""
    hidden: Optional[bool] = None
    holds: Optional[List[SpaceHold]] = None
    job: Optional[QueuedJob] = None
    """The CI job the runner runs in it, where a list or status shows it."""
    labels: Optional[List[str]] = None
    mode: Optional[str] = None
    narrowing: Optional[PermissionsConfig] = None
    parent: Optional[SpaceRef] = None
    progress: Optional[Progress] = None
    restart: Optional[AgentRestart] = None
    review: Optional[List[ReviewMark]] = None
    sleep: Optional[Sleep] = None
    task: Optional[SpaceTask] = None
    tmp_dir: Optional[str] = None
    usage: Optional[WorkspaceUsage] = None
    """What its processes used at the latest usage sample, where a list
    or status shows it: in a workspace, or in a CI job's task space."""
    wake_at: Optional[UnixTime] = None
    base_worktree: Optional[WrittenWorktree] = None
    """The worktree whose branch this one builds on."""
    builds_on: Optional[_codec.Wide] = None
    copied_from: Optional[CopiedFrom] = None
    error: Optional[str] = None
    latest_review: Optional[ReviewStatus] = None
    preparation_waits: Optional[PreparationWait] = None
    stacked_worktrees: Optional[List[WrittenWorktree]] = None
    """The worktrees that build on this one's branch."""


@dataclasses.dataclass(frozen=True)
class StartingCommit:
    commit: CommitId
    made_for: Optional[MadeFor] = None


@dataclasses.dataclass(frozen=True)
class StatusReplyLive:
    _tag = ("kind", "live")
    status: SpaceStatus
    kind: Literal["live"] = "live"


@dataclasses.dataclass(frozen=True)
class StatusReplyReported:
    _tag = ("kind", "reported")
    status: ReportedStatus
    kind: Literal["reported"] = "reported"


@dataclasses.dataclass(frozen=True)
class Step:
    done: bool
    name: str
    blockers: Optional[List[RecordedBlocker]] = None


@dataclasses.dataclass(frozen=True)
class StoppedProcess:
    command: str
    pid: int


@dataclasses.dataclass(frozen=True)
class Subscribed:
    subscription: str
    """The subscription's ID on this connection, which its updates name."""


@dataclasses.dataclass(frozen=True)
class SubscriptionUpdate:
    """The params of a `shoal/subscriptions/update` notification."""
    subscription: str
    update: Update


@dataclasses.dataclass(frozen=True)
class Thread:
    created_at: UnixTime
    holder: Holder
    id: _codec.Wide
    """Its record's ID, which outlasts a change of its number."""
    item: int
    kind: ThreadKind
    name: str
    opener: Sender
    selector: str
    space: SpaceName
    space_id: SpaceId
    space_number: SpaceNumber
    edits: Optional[List[EditEntry]] = None
    finding: Optional[Finding] = None
    held: Optional[bool] = None
    holds: Optional[List[ThreadHold]] = None
    """What keeps it whatever its holders, oldest first."""
    numbers: Optional[List[PartyNumber]] = None
    """The number each space that takes part in it gives it, the canonical
    one first: the number of the space it was opened in."""
    opener_space: Optional[ThreadSpace] = None
    posts: Optional[List[Post]] = None
    resolution: Optional[Resolution] = None
    settling: Optional[Settling] = None
    """The outcome its holder proposed for a reviewer's blocker, which
    waits for the reviewer's or the user's agreement; the thread stays
    open until then."""
    working: Optional[bool] = None


@dataclasses.dataclass(frozen=True)
class ThreadEvent:
    item: int
    name: str
    number: str
    space_number: SpaceNumber
    outcome: Optional[OutcomeKind] = None
    sender: Optional[str] = None
    text: Optional[str] = None
    to: Optional[str] = None


@dataclasses.dataclass(frozen=True)
class ThreadHoldReview:
    _tag = ("by", "review")
    created_at: UnixTime
    review: _codec.Wide
    workspace: ThreadSpace
    by: Literal["review"] = "review"
    reason: Optional[str] = None


@dataclasses.dataclass(frozen=True)
class ThreadHoldSpace:
    _tag = ("by", "space")
    created_at: UnixTime
    space: ThreadSpace
    by: Literal["space"] = "space"
    reason: Optional[str] = None


@dataclasses.dataclass(frozen=True)
class ThreadHoldUser:
    _tag = ("by", "user")
    created_at: UnixTime
    by: Literal["user"] = "user"
    reason: Optional[str] = None


@dataclasses.dataclass(frozen=True)
class ThreadSpace:
    id: SpaceId
    name: Optional[SpaceName] = None
    number: Optional[SpaceNumber] = None


@dataclasses.dataclass(frozen=True)
class Tokens:
    """The tokens of one response, each counted once: the input splits into
    what the cache did not hold, what it read and what it wrote for each
    lifetime."""
    cache_read: _codec.Wide
    cache_write_1h: _codec.Wide
    cache_write_5m: _codec.Wide
    output: _codec.Wide
    """Every output token, reasoning included."""
    reasoning: _codec.Wide
    uncached: _codec.Wide


@dataclasses.dataclass(frozen=True)
class TriggerBranch:
    branch: str


@dataclasses.dataclass(frozen=True)
class TriggerPull:
    number: _codec.Wide


@dataclasses.dataclass(frozen=True)
class TriggerPull2:
    pull: TriggerPull


@dataclasses.dataclass(frozen=True)
class Turn:
    """What one turn of an agent's session used, summed from the usage
    records of its responses, its subagents' included."""
    cache_hit: bool
    """Whether its main agent's first request read the prompt cache."""
    context: _codec.Wide
    """The context its main agent's last response ended with: that
    response's input and output."""
    execution: ExecutionId
    number: int
    """Its place in its session: how many prompts its session held through
    its own, so its session's first prompt makes turn 1."""
    responses: int
    session: AgentSessionId
    tokens: Tokens
    model: Optional[str] = None
    """The model of its main agent's first response, as the tool names it."""


@dataclasses.dataclass(frozen=True)
class TurnEntry:
    """The first turn of an agent after its start, which a log derives from
    the usage of the turn's responses."""
    created_at: UnixTime
    id: _codec.Wide
    """The change log entry of the usage of the turn's first response of
    its main agent."""
    name: SpaceName
    space_id: SpaceId
    turn: Turn


@dataclasses.dataclass(frozen=True)
class TurnInterruption:
    agent: Agent
    error: Optional[str] = None


@dataclasses.dataclass(frozen=True)
class TurnRetry:
    attempt: int
    """The attempt the retry makes or made, from 1."""
    delivered: bool
    due_at: UnixTime
    failure: TurnFailure


@dataclasses.dataclass(frozen=True)
class UnfinishedBranch:
    branch: BranchName
    started_at: UnixTime
    """When its workspace was created, which tells the younger of two."""
    pr: Optional[str] = None
    stack: Optional[List[SpaceId]] = None
    """The workspaces its branch builds on, nearest first, as its machine
    records them: a done one stays in the stack until it merges."""


@dataclasses.dataclass(frozen=True)
class UniqueId:
    """Unique process IDs start over at each boot."""
    boot: str
    id: _codec.Wide


@dataclasses.dataclass(frozen=True)
class UnmergeSpecification:
    """An unmerge decision covers undoing one recorded merge of the branch: the
    commit that merged and the default branch's commit it left; another merge
    needs a new one."""
    branch: BranchName
    merge: _codec.Wide
    """The record of the merge it undoes, which tells apart merges of the
    same commit."""
    result: CommitId
    source: CommitId


@dataclasses.dataclass(frozen=True)
class Unreported:
    """Why a machine could not give the hub its capacity, so that the hub
    places nothing by it. The hub keeps it until a report with the
    machine's capacity gets through."""
    error: str
    failed: Unreportable


@dataclasses.dataclass(frozen=True)
class UpdateChanged:
    _tag = ("kind", "changed")
    record: Keyed
    kind: Literal["changed"] = "changed"


@dataclasses.dataclass(frozen=True)
class UpdateEnded:
    _tag = ("kind", "ended")
    failure: Failure
    message: str
    kind: Literal["ended"] = "ended"


@dataclasses.dataclass(frozen=True)
class UpdateRemoved:
    _tag = ("kind", "removed")
    key: RecordKey
    kind: Literal["removed"] = "removed"


@dataclasses.dataclass(frozen=True)
class UpdateSnapshot:
    _tag = ("kind", "snapshot")
    records: List[Keyed]
    resynced: bool
    kind: Literal["snapshot"] = "snapshot"


@dataclasses.dataclass(frozen=True)
class ValueCmd:
    cmd: List[str]
    on: Optional[str] = None


@dataclasses.dataclass(frozen=True)
class ValueEnv:
    env: str


@dataclasses.dataclass(frozen=True)
class WaitingJob:
    handle: str
    id: _codec.Wide
    """Grows with each job the forge queues."""
    labels: List[str]
    name: str
    run: _codec.Wide


@dataclasses.dataclass(frozen=True)
class WaitingRun:
    url: ItemRef
    workflow: Optional[str] = None


@dataclasses.dataclass(frozen=True)
class WakeTimer:
    at: UnixTime
    message: Optional[str] = None


@dataclasses.dataclass(frozen=True)
class WithWorktreeAt:
    checkout: Checkout
    path: str
    repository_id: RepositoryId
    setup_skipped: bool
    state: WorkspaceState
    worktree_id: WorktreeId
    worktree_number: WorktreeNumber
    at: StartingCommit
    base_worktree: Optional[WrittenWorktree] = None
    """The worktree whose branch this one builds on."""
    builds_on: Optional[_codec.Wide] = None
    copied_from: Optional[CopiedFrom] = None
    error: Optional[str] = None
    latest_review: Optional[ReviewStatus] = None
    preparation_waits: Optional[PreparationWait] = None
    stacked_worktrees: Optional[List[WrittenWorktree]] = None
    """The worktrees that build on this one's branch."""


@dataclasses.dataclass(frozen=True)
class WithWorktreeBranch:
    checkout: Checkout
    path: str
    repository_id: RepositoryId
    setup_skipped: bool
    state: WorkspaceState
    worktree_id: WorktreeId
    worktree_number: WorktreeNumber
    branch: BranchName
    base_worktree: Optional[WrittenWorktree] = None
    """The worktree whose branch this one builds on."""
    builds_on: Optional[_codec.Wide] = None
    copied_from: Optional[CopiedFrom] = None
    error: Optional[str] = None
    latest_review: Optional[ReviewStatus] = None
    preparation_waits: Optional[PreparationWait] = None
    stacked_worktrees: Optional[List[WrittenWorktree]] = None
    """The worktrees that build on this one's branch."""


@dataclasses.dataclass(frozen=True)
class Work:
    blocked: bool
    done: Optional[Done] = None


@dataclasses.dataclass(frozen=True)
class WorkdirCheckout:
    _tag = ("kind", "checkout")
    path: str
    kind: Literal["checkout"] = "checkout"


@dataclasses.dataclass(frozen=True)
class WorkdirRootDir:
    _tag = ("kind", "root_dir")
    path: str
    kind: Literal["root_dir"] = "root_dir"


@dataclasses.dataclass(frozen=True)
class WorkdirWorktree:
    _tag = ("kind", "worktree")
    id: WorktreeId
    number: WorktreeNumber
    path: str
    kind: Literal["worktree"] = "worktree"
    branch: Optional[BranchName] = None
    """None for a worktree at a commit."""


@dataclasses.dataclass(frozen=True)
class Worker:
    id: SpaceId
    name: SpaceName
    machine: Optional[str] = None
    number: Optional[SpaceNumber] = None
    prs: Optional[List[ItemRef]] = None


@dataclasses.dataclass(frozen=True)
class WorkspaceRef:
    id: SpaceId
    name: SpaceName
    branch: Optional[BranchName] = None


@dataclasses.dataclass(frozen=True)
class WorkspaceUsage:
    memory_bytes: _codec.Wide
    processes: int
    command_memory_bytes: Optional[_codec.Wide] = None
    """What of `memory_bytes` the space's commands hold, such as its
    `shoal run` commands and demos, with what they started."""
    cpu_percent: Optional[float] = None
    """Percent of one core used since the previous sample; absent until the
    daemon has two."""


@dataclasses.dataclass(frozen=True)
class WorktreeAccess:
    """A space's access to a worktree, and whether the space holds it, which
    keeps the worktree from cleanup."""
    access: Access
    worktree: WorktreeRef
    hold: Optional[bool] = None
    writers: Optional[List[Writer]] = None
    """The spaces with write access to the worktree, which commands about
    it name until they take a worktree."""


@dataclasses.dataclass(frozen=True)
class WorktreeRef:
    """A worktree another record refers to, with where it is and its branch."""
    id: WorktreeId
    number: WorktreeNumber
    path: str
    branch: Optional[BranchName] = None
    """None for a worktree at a commit."""


@dataclasses.dataclass(frozen=True)
class WorktreeStatus:
    executions: List[Execution]
    leftover_count: int
    leftovers: List[Leftover]
    ports: List[PortReservation]
    resources: List[ResourceLease]
    setup_finished: bool
    simulators: List[Simulator]
    workspace: Space2
    changed_on_both_sides: Optional[ChangedOnBothSides] = None
    """Boxed to keep the response small."""
    cleanup_error: Optional[str] = None
    containers: Optional[ContainerProject] = None
    diff: Optional[DiffSummary] = None
    diff_error: Optional[str] = None
    places: Optional[List[Origin]] = None
    readers: Optional[List[SpaceRef]] = None
    sync: Optional[CheckoutSync] = None


@dataclasses.dataclass(frozen=True)
class Writer:
    """A space with write access to a worktree."""
    id: SpaceId
    name: SpaceName
    number: SpaceNumber


@dataclasses.dataclass(frozen=True)
class WrittenWorktree:
    """A worktree another names, such as the base a worktree builds on, with
    the spaces that write it."""
    id: WorktreeId
    number: WorktreeNumber
    path: str
    branch: Optional[BranchName] = None
    """None for a worktree at a commit."""
    writers: Optional[List[Writer]] = None


Acquirer = Union[AcquirerUser, AcquirerAgent, AcquirerDemo]
Agent = str
AgentSessionId = str
AgentStage = Union[AgentStageNone, AgentStageQueued, AgentStageStarting, AgentStageFailed, AgentStageRunning, AgentStageRestarting, AgentStageUnknown, AgentStageAsleep, AgentStageStopped]
AlertsOf = Union[AlertsOfSpace, AlertsOfEvery]
ApprovalSelector = str
Asking = Union[AskingSpace, AskingWorktree]
AttachedFile = Union[AttachedFilePath, AttachedFileMachine]
Attacher = Union[AttacherUser, AttacherAgent]
BranchName = str
Checkout = Union[CheckoutPending, CheckoutCreated]
CheckpointNumber = _codec.Wide
Claim = Union[ClaimTask, ClaimHeld, ClaimWaitingThread, ClaimPrProposal, ClaimPushRequest, ClaimConverting, ClaimMergeRuns, ClaimQueuedAgent, ClaimAgentRunning, ClaimAgentSaved, ClaimAncestorCompleted, ClaimPrWatch, ClaimCompleted, ClaimIssue, ClaimCoordinatorRunning, ClaimRunningCommands, ClaimPermits, ClaimSimulators, ClaimContainers]
Classified = Union[ClassifiedSet, ClassifiedNew, ClassifiedConnected]
CleanupReason = Union[CleanupReasonNotReady, CleanupReasonHeld, CleanupReasonWaitingThread, CleanupReasonPrProposal, CleanupReasonPushRequest, CleanupReasonQueuedAgent, CleanupReasonAgentRunning, CleanupReasonConverting, CleanupReasonMergeRuns, CleanupReasonTask, CleanupReasonPrWatch, CleanupReasonAncestorCompleted, CleanupReasonCompleted, CleanupReasonIssue, CleanupReasonRecovering, CleanupReasonAwaitsResume, CleanupReasonRunningCommands, CleanupReasonPermits, CleanupReasonSimulators, CleanupReasonContainers, CleanupReasonParentAgentRunning, CleanupReasonSpacesBelow, CleanupReasonMissingDirectory, CleanupReasonDirty, CleanupReasonUnpushed, CleanupReasonDirectoryProcesses, CleanupReasonIdleDisabled, CleanupReasonInspectionFailed, CleanupReasonIdle]
CommandKey = Union[CommandKeyNamed, CommandKeyArgv]
CommandStop = Union[CommandStopProtection, CommandStopDisplaced, CommandStopLongPause]
CommitId = str
Current = str
Details = Union[DetailsApproval, DetailsHeld, DetailsOutsideReach, DetailsProtocolMismatch]
Duplicate = Union[DuplicateIssue, DuplicateApproval]
EditSelector = str
EndCause = Union[EndCauseIdleSleep, EndCauseMakingRoom, EndCauseBlocked, EndCauseRateLimited, EndCauseTurnRetry, EndCausePressure, EndCauseDiskSpace, EndCauseRestart, EndCauseUnrecorded, EndCauseUserStop, EndCauseRestoreCancelled, EndCauseMoving, EndCauseTakenOver, EndCauseRepair, EndCauseConversion, EndCauseHandoff, EndCauseRemoval, EndCauseShutdown, EndCauseDaemonStop, EndCauseWalkedAway, EndCauseMachineSleep, EndCauseMachinePause, EndCauseMachineDown, EndCauseUnreported, EndCauseSignal, EndCausePlaceClosed, EndCauseOomKill, EndCauseRefused, EndCauseRecoveryDisabled, EndCauseRestoreFailed, EndCauseWorkDone, EndCauseRestartsElsewhere, EndCauseDemoStop, EndCauseDemoReplaced, EndCauseJobRunFinished, EndCauseJobUntaken, EndCauseJobRerun, EndCauseUnknown]
Entity = Union[EntitySpace, EntityMachine, EntityRepository, EntityAlert, EntityItem, EntityThread, EntityApproval, EntityThreadPost, EntityItemPost, EntityReview, EntityPrReview]
EntryWait = Union[EntryWaitNext, EntryWaitHeld, EntryWaitWaitsForUpdate, EntryWaitBlocked]
ExecutionId = str
FiringId = str
GateStep = Union[GateStepDeciding, GateStepAllowed, GateStepUnapplied, GateStepUnjudged, GateStepEscalated]
HeldBy = Union[HeldByMemory, HeldByBooked, HeldByBehindBuild, HeldByBehindBooking, HeldByUnestimated, HeldByBehindUnestimated, HeldByDisk, HeldByDiskRecovery, HeldByItemsClaimed, HeldByNoWaitingWrapper, HeldByMaxHeavyAgents, HeldByMaxJobs, HeldByRepositoryLimit, HeldByPermits, HeldByReading, HeldByPressure, HeldByCpu, HeldByMoving, HeldByHub, HeldByRestoringPlace, HeldBySeedBuild, HeldByRecovery, HeldByOomBackoff, HeldByUpstreamLimit]
HoldCause = Union[HoldCauseMemory, HoldCauseNativeMemory, HoldCauseDisk, HoldCauseReading]
Holder = Union[HolderUser, HolderSpace]
ItemInput = str
ItemRef = str
JournaledSpaceEvent = Union[JournaledSpaceEventCreated, JournaledSpaceEventReady, JournaledSpaceEventSetupFailed, JournaledSpaceEventCompleted, JournaledSpaceEventUndone, JournaledSpaceEventRemovalStarted, JournaledSpaceEventRemoved, JournaledSpaceEventRetained, JournaledSpaceEventBranchChanged, JournaledSpaceEventReviewReady, JournaledSpaceEventReviewCleared, JournaledSpaceEventBaseChanged, JournaledSpaceEventParentChanged, JournaledSpaceEventLinked, JournaledSpaceEventUnlinked, JournaledSpaceEventAgentState, JournaledSpaceEventItemChanged, JournaledSpaceEventItemActivity, JournaledSpaceEventDemoStarted, JournaledSpaceEventDemoStopped, JournaledSpaceEventSimulatorAcquired, JournaledSpaceEventSimulatorReleased, JournaledSpaceEventRenamed, JournaledSpaceEventRestored, JournaledSpaceEventAgentStarted, JournaledSpaceEventAgentStopped, JournaledSpaceEventAgentExited, JournaledSpaceEventWakeFailed, JournaledSpaceEventRestoreFailed, JournaledSpaceEventThreadOpened, JournaledSpaceEventThreadPosted, JournaledSpaceEventThreadForwarded, JournaledSpaceEventThreadResolved, JournaledSpaceEventApprovalRequested, JournaledSpaceEventApprovalDecided, JournaledSpaceEventGateDecided, JournaledSpaceEventAlertSent, JournaledSpaceEventOutputsReset, JournaledSpaceEventProgressChanged, JournaledSpaceEventBlockerAdded, JournaledSpaceEventBlockerRemoved, JournaledSpaceEventBlockerCleared, JournaledSpaceEventChildCreated, JournaledSpaceEventChildRemoved, JournaledSpaceEventAbsorbed, JournaledSpaceEventAbsorbedSpace, JournaledSpaceEventConverted, JournaledSpaceEventJobEnded, JournaledSpaceEventCommandRan, JournaledSpaceEventNoMergeRuns, JournaledSpaceEventCiCancelled]
Keyed = Union[KeyedRepository, KeyedSpace, KeyedLink, KeyedSessions, KeyedThread, KeyedApproval, KeyedAlert, KeyedLogEntry, KeyedOpenItems, KeyedOpenItem]
LabelColor = str
LaunchSource = Union[LaunchSourceManual, LaunchSourceTrigger]
LogEntryEvent = Union[LogEntryEventCreated, LogEntryEventReady, LogEntryEventSetupFailed, LogEntryEventCompleted, LogEntryEventUndone, LogEntryEventRemovalStarted, LogEntryEventRemoved, LogEntryEventRetained, LogEntryEventBranchChanged, LogEntryEventReviewReady, LogEntryEventReviewCleared, LogEntryEventBaseChanged, LogEntryEventParentChanged, LogEntryEventLinked, LogEntryEventUnlinked, LogEntryEventAgentState, LogEntryEventItemChanged, LogEntryEventItemActivity, LogEntryEventDemoStarted, LogEntryEventDemoStopped, LogEntryEventSimulatorAcquired, LogEntryEventSimulatorReleased, LogEntryEventRenamed, LogEntryEventRestored, LogEntryEventAgentStarted, LogEntryEventAgentStopped, LogEntryEventAgentExited, LogEntryEventWakeFailed, LogEntryEventRestoreFailed, LogEntryEventThreadOpened, LogEntryEventThreadPosted, LogEntryEventThreadForwarded, LogEntryEventThreadResolved, LogEntryEventApprovalRequested, LogEntryEventApprovalDecided, LogEntryEventGateDecided, LogEntryEventAlertSent, LogEntryEventOutputsReset, LogEntryEventProgressChanged, LogEntryEventBlockerAdded, LogEntryEventBlockerRemoved, LogEntryEventBlockerCleared, LogEntryEventChildCreated, LogEntryEventChildRemoved, LogEntryEventAbsorbed, LogEntryEventAbsorbedSpace, LogEntryEventConverted, LogEntryEventJobEnded, LogEntryEventCommandRan, LogEntryEventNoMergeRuns, LogEntryEventCiCancelled]
LogEntry = Union[LogEntryEvent, LogEntryFile, LogEntryShoal, LogEntryTurn]
MadeFor = Union[MadeForRef, MadeForPr]
MemberId = str
MemberNumber = int
MilestoneChange = Union[MilestoneChange1, MilestoneChangeSet]
Offer = Union[OfferSurface, OfferChoices]
Percent = float
PreparationWait = Union[PreparationWaitBlockers, PreparationWaitBase, PreparationWaitCopy, PreparationWaitDisk, PreparationWaitStopped]
Presence = Union[PresencePreparing, PresenceReady, PresenceStopping, PresenceUpdating, PresenceReconciling, PresenceRestoring, PresenceRemoving, PresenceFailed, PresenceMoving]
PressureReading = Union[PressureReadingInUse, PressureReadingFullStall, PressureReadingCriticalLevel]
Priority = int
ProgressAddBlockerResult = Union[Progress, None]
ProgressRemoveBlockerResult = Union[Progress, None]
ProgressSetStatusResult = Union[Progress, None]
ProgressSetStepsResult = Union[Progress, None]
ProgressShowResult = Union[Progress, None]
ProposedLabelChange = Union[ProposedLabelChangeCreate, ProposedLabelChangeEdit2, ProposedLabelChangeDelete]
Query = str
QueueEntryId = str
Recipients = Union[RecipientsUp, RecipientsSpace, RecipientsSpaces]
Reference = Union[ReferenceEntities, ReferenceCode]
RepositoryId = str
RepositoryNumber = int
Resolution = Union[ResolutionAnswered, ResolutionDone, ResolutionFixed, ResolutionFalsePositive, ResolutionWontFix, ResolutionDeferred, ResolutionDuplicate, ResolutionWithdrawn, ResolutionClosed, ResolutionDismissed]
Scope = str
SeedDelay = _codec.Wide
Selector = str
SentFile = Union[SentFilePath, SentFileMachine]
Settling = Union[SettlingFalsePositive, SettlingWontFix, SettlingDeferred, SettlingWithdrawn]
SleepMode = Union[SleepModeTurn, SleepModePermanent, SleepModeManual, SleepModeAwake]
Source = Union[Source1, SourceConfig]
SpaceWithWorktree = Union[SpaceWithWorktreeBranch, SpaceWithWorktreeAt]
Space = Union[SpaceWithWorktree, SpaceBare]
Space2 = Union[Space2Branch, Space2At]
SpaceId = str
SpaceName = str
SpaceNumber = int
SpaceSelector = str
SpaceStatus = Union[SpaceStatusWorkspace, SpaceStatusChat]
Specification = Union[ResourceSpecification, PortSpecification, SimulatorSpecification, SecretSpecification, MergeSpecification, UnmergeSpecification, IssueSpecification, PullSpecification, PushSpecification, LabelSpecification, HoldSpecification, ActionSpecification]
StatusReply = Union[StatusReplyLive, StatusReplyReported]
StepNumber = int
Surface = Any
Target = str
ThreadHold = Union[ThreadHoldUser, ThreadHoldSpace, ThreadHoldReview]
ThreadSelector = str
ThreadsCurrentResult = Union[Thread, None]
ThreadsSwitchResult = Union[Thread, None]
Trigger = Union[Trigger1, TriggerPull2, TriggerBranch]
UnixTime = int
Update = Union[UpdateSnapshot, UpdateChanged, UpdateRemoved, UpdateEnded]
Value = Union[str, ValueEnv, ValueCmd]
WithWorktree = Union[WithWorktreeBranch, WithWorktreeAt]
Workdir = Union[WorkdirWorktree, WorkdirCheckout, WorkdirRootDir]
WorktreeId = str
WorktreeNumber = int
