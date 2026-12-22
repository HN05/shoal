-- Generated from crates/shoal-rpc/openrpc.json by `shoal run generate`.
---@meta

---@class shoal.AbsorbEvent
---@field carried? string[]
---@field children? shoal.SpaceRef[]
---@field files? string[]
---@field links? string[]
---@field method? shoal.MergeMethod
---@field space shoal.SpaceRef
---@field threads? shoal.ItemNumber[]

---@alias shoal.Access "read"|"write"

---@alias shoal.Acquirer shoal.AcquirerUser|shoal.AcquirerAgent|shoal.AcquirerDemo

---@class shoal.AcquirerAgent
---@field kind "agent"
---@field space_id shoal.SpaceId

---@class shoal.AcquirerDemo
---@field execution_id shoal.ExecutionId
---@field kind "demo"

---@alias shoal.AcquirerKind "user"|"agent"|"demo"

---@class shoal.AcquirerUser
---@field kind "user"

---@alias shoal.Acting "deny"|"propose"|"direct"

---An action a permission held back, bound to what it does, such as a
---command with its arguments: another action needs another decision.
---@class shoal.ActionSpecification
---@field action string
---@field detail? string What the decider reads besides the action, such as a skill's diff, which the approval binds too.
---@field repository? shoal.RepositoryId
---@field space? shoal.SpaceId The space outside the requester's subtree the action reaches, by ID, which a `control_any_space` approval binds: a number may name another space later.
---@field worktree? shoal.WorktreeId The worktree the action reaches, by ID, which a `read_any_space` or `control_any_space` approval binds when no space the caller reaches has access to it.

---@alias shoal.ActivityState "working"|"waiting"|"idle"|"running"|"queued"|"starting"|"failed"|"stopped"|"unconfirmed"

---@alias shoal.Actor "user"|"agent"

---An agent name a record holds loads unchanged, so one saved before names
---were validated still loads.
---@alias shoal.Agent string

---@class shoal.AgentActivity
---@field agent? shoal.Agent
---@field since? shoal.UnixTime
---@field state shoal.ActivityState
---@field thread? shoal.ItemNumber The thread a running agent works for, which its edits go to.
---@field turn? string The turn a running agent is in, as its space counts the turns its agents started; unknown until the agent reports one.

---@class shoal.AgentEvent
---@field cause? shoal.EndCause What stopped it, on a stop; absent where the stop's cause is not known, as for one a wrapper of an earlier release reported.
---@field execution_id? shoal.ExecutionId
---@field exit_code? integer
---@field mode? string The mode it runs in, which tells a heavy agent from a light one; null for an agent whose execution was gone when Shoal began keeping it.
---@field name shoal.Agent
---@field oom_kills? string
---@field source? shoal.LaunchSource

---@class shoal.AgentRestart
---@field change? shoal.PermissionChange
---@field in_place? boolean
---@field sequential? boolean One at a time with the other sequential restarts the daemon holds, each at least the admission stagger after the previous start.
---@field wait? boolean

---@alias shoal.AgentSessionId string

---A sleep and a stop carry their cause, which [`SleepReason`] and
---[`StopCause`](super::StopCause) map onto the spec's.
---@alias shoal.AgentStage shoal.AgentStageNone|shoal.AgentStageQueued|shoal.AgentStageStarting|shoal.AgentStageFailed|shoal.AgentStageRunning|shoal.AgentStageRestarting|shoal.AgentStageUnknown|shoal.AgentStageAsleep|shoal.AgentStageStopped

---@class shoal.AgentStageAsleep
---@field cause shoal.EndCause
---@field state "asleep"

---@class shoal.AgentStageFailed
---@field state "failed"

---@class shoal.AgentStageNone
---@field state "none"

---@class shoal.AgentStageQueued
---@field start shoal.StartKind
---@field state "queued"

---@class shoal.AgentStageRestarting
---@field state "restarting"

---@class shoal.AgentStageRunning
---@field state "running"
---@field turn? shoal.AgentState

---@class shoal.AgentStageStarting
---@field start shoal.StartKind
---@field state "starting"

---@alias shoal.AgentStageState "none"|"queued"|"starting"|"failed"|"running"|"restarting"|"unknown"|"asleep"|"stopped"

---@class shoal.AgentStageStopped
---@field cause? shoal.EndCause
---@field state "stopped"

---@class shoal.AgentStageUnknown
---@field state "unknown"

---@alias shoal.AgentState "working"|"waiting"|"idle"

---@class shoal.AgentStateEvent
---@field state? shoal.AgentState

---@class shoal.AgentStatus
---@field prompt_cache_expires_at? shoal.UnixTime
---@field since shoal.UnixTime
---@field state shoal.AgentState

---@class shoal.Alert
---@field created_at shoal.UnixTime
---@field files? shoal.SentFile[]
---@field id string Its number, which selects it while it is unread, and which a hub gives again some time after it is read.
---@field kind shoal.AlertKind
---@field machine? shoal.Machine
---@field message string
---@field number? shoal.SpaceNumber
---@field read boolean
---@field recipient? shoal.AlertRecipient
---@field references? shoal.Mention[] The entities its message references with `[[selector]]`, in its recipient's numbering.
---@field sender shoal.Sender
---@field seq string Its place in the order its machine recorded alerts in, which never goes back, as a renumbered or reused number may.
---@field space? shoal.SpaceName
---@field space_id? shoal.SpaceId

---@class shoal.AlertEvent
---@field alerts? string[]
---@field message string

---@alias shoal.AlertKind "approval_requested"|"approval_withdrawn"|"push_failed"|"thread_posted"|"thread_forwarded"|"thread_resolved"|"resource_busy"|"port_conflict"|"agent_exited"|"agent_stopped"|"agent_resumed"|"recovery_blocked"|"move_finished"|"space_moved"|"workspace_removed"|"read_ended"|"workspace_done"|"space_blocked"|"cleanup_failed"|"removal_failed"|"stop_failed"|"hook_failed"|"gate_unavailable"|"message"|"approval_decided"|"review_finished"|"ready_marked"|"pr_ended"|"gate_decided"|"idle_wake"|"wake_timer"|"turn_retried"|"chat_message_unsent"|"load_warning"|"journal_bounded"|"blockers_changed"|"space_absorbed"|"space_reparented"|"base_changed"|"branches_conflict"|"item_activity"|"queue_started"|"queue_failed"|"start_warned"|"issue_shared"|"start_failed"|"preparation_failed"|"outputs_reset"|"disk_outputs_reset"|"seed_failed"|"caches_emptied"|"results_deleted"|"forge_limited"|"system_shutdown"|"daemon_stopped"|"handed_over"|"keep_awake_failed"|"repository_removed"|"trust_left"|"turn_failed"|"state_report_failed"|"environment_problem"|"sync_failed"|"update_failed"|"access_stalled"|"runner_failed"|"jobs_rerun"|"config_ignored"|"unassign_failed"|"release_failed"|"lease_taken"|"hub_refused"|"space_conflict"|"space_renumbered"|"alert_renumbered"|"hub_expired"|"hub_package_refused"|"space_diverged"|"machine_unreachable"|"handover_failed"|"spaces_taken_over"|"shared_file_kept"|"shared_repository_failed"|"rollout"|"revert_ended"|"thread_invited"|"pull_opening_ended"|"command_ended"|"seed_image_differs"|"worktree_removed"|"command_runs_long"|"unmerge_ended"|"merge_ended"|"review_requested"|"review_cancelled"

---The space an alert is for: with its number and name while this machine
---keeps the space's record, and by its ID alone once the space is removed.
---@class shoal.AlertRecipient
---@field id shoal.SpaceId
---@field name? shoal.SpaceName
---@field number? shoal.SpaceNumber

---Whose alerts a listing shows.
---@alias shoal.AlertsOf shoal.AlertsOfSpace|shoal.AlertsOfEvery

---@class shoal.AlertsOfEvery
---@field kind "every"

---@alias shoal.AlertsOfKind "space"|"every"

---@class shoal.AlertsOfSpace
---@field kind "space"
---@field space shoal.SpaceSelector

---@alias shoal.Allowed "deny"|"direct"

---@class shoal.Answer
---@field action string
---@field post? string The post whose surface it answers. A new post without one answers the latest surface the other side posted.
---@field values? table<string, any> A new post's values by input key; a recorded answer's whole context of the action, as its event carries it.

---@class shoal.ApprovalEvent
---@field item integer
---@field number string
---@field space_number shoal.SpaceNumber
---@field status shoal.DecisionStatus
---@field subject string
---@field target string

---@class shoal.ApprovalRequest
---@field active boolean False for workspace grants retained after release.
---@field created_at shoal.UnixTime
---@field decidable? boolean Whether the caller that read the pending request may decide it, as the daemon checks a decision; set on each answer, never stored.
---@field decided_at? shoal.UnixTime
---@field decider? shoal.SpaceId
---@field gate? shoal.GateStep
---@field item integer
---@field key? string
---@field lifetime shoal.Lifetime
---@field name string
---@field operation? string The operation pushing what the user approved, which decides the request once the push is done; approving again waits until it ends.
---@field reason string
---@field repository_id? shoal.RepositoryId
---@field routed? boolean
---@field selector string
---@field space? shoal.SpaceName The space's name, which the daemon records with the request; none before it does, and in a record made before requests kept it.
---@field space_id shoal.SpaceId
---@field space_number shoal.SpaceNumber
---@field space_removed? boolean
---@field specification shoal.Specification
---@field status shoal.DecisionStatus
---@field target shoal.Target
---@field url? shoal.ItemRef
---@field warnings? string[]

---An approval request's selector, such as `s12/ap4`, or `ap4` for one of the caller's own space.
---@alias shoal.ApprovalSelector string

---What an approval to read or control binds: a space, with the spaces
---below it, or a worktree.
---@alias shoal.Asking shoal.AskingSpace|shoal.AskingWorktree

---@class shoal.AskingSpace
---@field question shoal.Question
---@field space shoal.SpaceId

---@class shoal.AskingWorktree
---@field question shoal.Question
---@field worktree shoal.WorktreeId

---An asleep agent comes back on its own through the agent queue, unlike a
---stopped one, which waits for `shoal resume`.
---@class shoal.Asleep
---@field between_turns? boolean
---@field cause shoal.EndCause
---@field held? shoal.HeldBy
---@field keeps? shoal.KeptLease[]
---@field oom_kills? shoal.OomBackoff The OOM kills of its agent since it last finished a turn, which name the sleep instead of its cause.
---@field readings? boolean

---@alias shoal.AttachedFile shoal.AttachedFilePath|shoal.AttachedFileMachine

---@class shoal.AttachedFileMachine
---@field attached_by shoal.Attacher
---@field bytes string
---@field created_at shoal.UnixTime
---@field expires_at? shoal.UnixTime
---@field id string
---@field name string
---@field session? shoal.SessionCopy
---@field source shoal.FileSource
---@field space shoal.AttachedTo
---@field title? string
---@field machine string

---@class shoal.AttachedFilePath
---@field attached_by shoal.Attacher
---@field bytes string
---@field created_at shoal.UnixTime
---@field expires_at? shoal.UnixTime
---@field id string
---@field name string
---@field session? shoal.SessionCopy
---@field source shoal.FileSource
---@field space shoal.AttachedTo
---@field title? string
---@field path string

---@class shoal.AttachedTo
---@field id shoal.SpaceId
---@field name shoal.SpaceName

---@alias shoal.Attacher shoal.AttacherUser|shoal.AttacherAgent

---@class shoal.AttacherAgent
---@field agent shoal.Agent
---@field execution shoal.ExecutionId
---@field kind "agent"
---@field session? shoal.AgentSessionId

---@alias shoal.AttacherKind "user"|"agent"

---@class shoal.AttacherUser
---@field kind "user"

---@class shoal.Attachment
---@field alt? string
---@field path string

---@alias shoal.Availability "always_on"|"intermittent"

---@class shoal.Bare
---@field repository_id? shoal.RepositoryId

---@class shoal.Base
---@field commit shoal.CommitId
---@field reference? string

---@class shoal.BlockerEvent
---@field cleared? string
---@field kind shoal.BlockerKind
---@field lookup_failed? string
---@field name string
---@field reason string
---@field step? string
---@field target string

---@alias shoal.BlockerKind "space"|"launch"|"issue"|"pr"|"ci_run"|"setup"

---@alias shoal.BranchName string

---@class shoal.Capacity
---@field agents? string[]
---@field at_risk? boolean
---@field away? boolean
---@field default_agent? string
---@field heavy_free integer The heavy agents its admission would start now: at most one while memory protection paces starts, and otherwise each start its count and disk allow. None while its memory reads anything but healthy.
---@field heavy_waiting integer
---@field labels? table<string, shoal.Source[]>
---@field light_free boolean
---@field max_heavy_agents? integer Its `max_heavy_agents` when fixed, `0` for a machine that runs no heavy agents; none under `dynamic`.
---@field memory_free? string The bytes of memory new work may use before its warning threshold, beside what its running work is expected to use; none while it reads none.
---@field modes? shoal.Mode[]
---@field paused? shoal.UnixTime
---@field repositories? shoal.Registered[]

---The mode a space's agent started in, with the values its `--permission`
---gave, in the chain of a chat without a repository from the top of its
---tree down to it, each narrowed by the one above.
---@class shoal.ChainedMode
---@field given shoal.PermissionsConfig
---@field mode? string

---@class shoal.ChangedOnBothSides
---@field files string[]
---@field head shoal.CommitId
---@field target string
---@field target_commit shoal.CommitId

---@class shoal.Check
---@field complete boolean
---@field name string
---@field state shoal.CheckState

---@class shoal.CheckResult
---@field description? string
---@field name string
---@field result shoal.CheckState

---@alias shoal.CheckState "pending"|"queued"|"in_progress"|"waiting"|"requested"|"expected"|"completed"|"success"|"neutral"|"skipped"|"warning"|"failure"|"error"|"timed_out"|"startup_failure"|"cancelled"|"action_required"|"stale"

---@alias shoal.Checkout shoal.CheckoutPending|shoal.CheckoutCreated

---@class shoal.CheckoutCreated
---@field base shoal.Base
---@field git_dir string Git's per-worktree admin directory, whose owner marker verifies the worktree was not moved or replaced.
---@field state "created"

---@class shoal.CheckoutPending
---@field base? shoal.Base
---@field git_dir? string
---@field state "pending"

---@alias shoal.CheckoutState "pending"|"created"

---@class shoal.CheckoutSync
---@field error? string
---@field failing_since? shoal.UnixTime
---@field repository_id shoal.RepositoryId
---@field synced_at? shoal.UnixTime

---@alias shoal.CheckpointNumber string

---@class shoal.CiCancelEvent
---@field commit shoal.CommitId
---@field pr string
---@field runs string[]

---@alias shoal.Claim shoal.ClaimTask|shoal.ClaimHeld|shoal.ClaimWaitingThread|shoal.ClaimPrProposal|shoal.ClaimPushRequest|shoal.ClaimConverting|shoal.ClaimMergeRuns|shoal.ClaimQueuedAgent|shoal.ClaimAgentRunning|shoal.ClaimAgentSaved|shoal.ClaimAncestorCompleted|shoal.ClaimPrWatch|shoal.ClaimCompleted|shoal.ClaimIssue|shoal.ClaimCoordinatorRunning|shoal.ClaimRunningCommands|shoal.ClaimPermits|shoal.ClaimSimulators|shoal.ClaimContainers

---@class shoal.ClaimAgentRunning
---@field claim "agent_running"

---@class shoal.ClaimAgentSaved
---@field claim "agent_saved"

---@class shoal.ClaimAncestorCompleted
---@field claim "ancestor_completed"
---@field id shoal.SpaceId
---@field name shoal.SpaceName

---@alias shoal.ClaimClaim "task"|"held"|"waiting_thread"|"pr_proposal"|"push_request"|"converting"|"merge_runs"|"queued_agent"|"agent_running"|"agent_saved"|"ancestor_completed"|"pr_watch"|"completed"|"issue"|"coordinator_running"|"running_commands"|"permits"|"simulators"|"containers"

---@class shoal.ClaimCompleted
---@field claim "completed"

---@class shoal.ClaimContainers
---@field claim "containers"

---@class shoal.ClaimConverting
---@field claim "converting"

---@class shoal.ClaimCoordinatorRunning
---@field claim "coordinator_running"

---@class shoal.ClaimHeld
---@field claim "held"

---@class shoal.ClaimIssue
---@field claim "issue"

---@class shoal.ClaimMergeRuns
---@field claim "merge_runs"

---@class shoal.ClaimPermits
---@field claim "permits"

---@class shoal.ClaimPrProposal
---@field claim "pr_proposal"

---@class shoal.ClaimPrWatch
---@field claim "pr_watch"

---@class shoal.ClaimPushRequest
---@field claim "push_request"

---@class shoal.ClaimQueuedAgent
---@field claim "queued_agent"

---@class shoal.ClaimRunningCommands
---@field claim "running_commands"

---@class shoal.ClaimSimulators
---@field claim "simulators"

---@class shoal.ClaimTask
---@field claim "task"

---@class shoal.ClaimWaitingThread
---@field claim "waiting_thread"

---@alias shoal.Classified shoal.ClassifiedSet|shoal.ClassifiedNew|shoal.ClassifiedConnected

---@class shoal.ClassifiedConnected
---@field availability shoal.Availability
---@field percent integer
---@field reason "connected"

---@class shoal.ClassifiedNew
---@field availability shoal.Availability
---@field battery? boolean
---@field reason "new"

---@alias shoal.ClassifiedReason "set"|"new"|"connected"

---@class shoal.ClassifiedSet
---@field availability shoal.Availability
---@field reason "set"

---The variants go in the order the daemon checks them.
---@alias shoal.CleanupReason shoal.CleanupReasonNotReady|shoal.CleanupReasonHeld|shoal.CleanupReasonWaitingThread|shoal.CleanupReasonPrProposal|shoal.CleanupReasonPushRequest|shoal.CleanupReasonQueuedAgent|shoal.CleanupReasonAgentRunning|shoal.CleanupReasonConverting|shoal.CleanupReasonMergeRuns|shoal.CleanupReasonTask|shoal.CleanupReasonPrWatch|shoal.CleanupReasonAncestorCompleted|shoal.CleanupReasonCompleted|shoal.CleanupReasonIssue|shoal.CleanupReasonRecovering|shoal.CleanupReasonAwaitsResume|shoal.CleanupReasonRunningCommands|shoal.CleanupReasonPermits|shoal.CleanupReasonSimulators|shoal.CleanupReasonContainers|shoal.CleanupReasonParentAgentRunning|shoal.CleanupReasonSpacesBelow|shoal.CleanupReasonMissingDirectory|shoal.CleanupReasonDirty|shoal.CleanupReasonUnpushed|shoal.CleanupReasonDirectoryProcesses|shoal.CleanupReasonIdleDisabled|shoal.CleanupReasonInspectionFailed|shoal.CleanupReasonIdle

---@class shoal.CleanupReasonAgentRunning
---@field reason "agent_running"

---@class shoal.CleanupReasonAncestorCompleted
---@field reason "ancestor_completed"
---@field workspace shoal.SpaceName

---@class shoal.CleanupReasonAwaitsResume
---@field reason "awaits_resume"

---@class shoal.CleanupReasonCompleted
---@field integrated? boolean
---@field reason "completed"

---@class shoal.CleanupReasonContainers
---@field reason "containers"

---@class shoal.CleanupReasonConverting
---@field reason "converting"

---@class shoal.CleanupReasonDirectoryProcesses
---@field processes string[]
---@field reason "directory_processes"

---@class shoal.CleanupReasonDirty
---@field reason "dirty"

---@class shoal.CleanupReasonHeld
---@field reason "held"

---@class shoal.CleanupReasonIdle
---@field minutes string
---@field reason "idle"

---@class shoal.CleanupReasonIdleDisabled
---@field reason "idle_disabled"

---@class shoal.CleanupReasonInspectionFailed
---@field error string
---@field reason "inspection_failed"

---@class shoal.CleanupReasonIssue
---@field reason "issue"

---@class shoal.CleanupReasonMergeRuns
---@field reason "merge_runs"

---@class shoal.CleanupReasonMissingDirectory
---@field reason "missing_directory"

---@class shoal.CleanupReasonNotReady
---@field reason "not_ready"
---@field state shoal.WorkspaceState

---@class shoal.CleanupReasonParentAgentRunning
---@field reason "parent_agent_running"

---@class shoal.CleanupReasonPermits
---@field reason "permits"

---@class shoal.CleanupReasonPrProposal
---@field reason "pr_proposal"

---@class shoal.CleanupReasonPrWatch
---@field reason "pr_watch"

---@class shoal.CleanupReasonPushRequest
---@field reason "push_request"

---@class shoal.CleanupReasonQueuedAgent
---@field reason "queued_agent"

---@alias shoal.CleanupReasonReason "not_ready"|"held"|"waiting_thread"|"pr_proposal"|"push_request"|"queued_agent"|"agent_running"|"converting"|"merge_runs"|"task"|"pr_watch"|"ancestor_completed"|"completed"|"issue"|"recovering"|"awaits_resume"|"running_commands"|"permits"|"simulators"|"containers"|"parent_agent_running"|"spaces_below"|"missing_directory"|"dirty"|"unpushed"|"directory_processes"|"idle_disabled"|"inspection_failed"|"idle"

---@class shoal.CleanupReasonRecovering
---@field reason "recovering"

---@class shoal.CleanupReasonRunningCommands
---@field reason "running_commands"

---@class shoal.CleanupReasonSimulators
---@field reason "simulators"

---@class shoal.CleanupReasonSpacesBelow
---@field reason "spaces_below"

---@class shoal.CleanupReasonTask
---@field reason "task"

---@class shoal.CleanupReasonUnpushed
---@field commits string
---@field reason "unpushed"

---@class shoal.CleanupReasonWaitingThread
---@field reason "waiting_thread"

---@class shoal.Cleared
---@field cleared string

---@alias shoal.CloseCause "completion"|"removal"

---@class shoal.CodeAt
---@field blob? string
---@field lines? shoal.Lines
---@field path string The file or directory, relative to the worktree's root.

---@class shoal.CodeRef
---@field commit? shoal.CommitId
---@field id string
---@field latest shoal.CodeAt
---@field original shoal.CodeAt
---@field snippet? string
---@field space shoal.ThreadSpace
---@field state shoal.CodeState

---@alias shoal.CodeState "unchanged"|"changed"|"outdated"

---@alias shoal.CommandKey shoal.CommandKeyNamed|shoal.CommandKeyArgv

---@class shoal.CommandKeyArgv
---@field argv string[]

---@class shoal.CommandKeyNamed
---@field named string

---@class shoal.CommandRanEvent
---@field command shoal.CommandKey
---@field duration_ms string
---@field end shoal.RunEnd
---@field estimate? shoal.Estimate
---@field oom_killed? boolean
---@field peak string
---@field predicted? shoal.Predicted The least admission counted it at while its prediction held, none where nothing predicted it.
---@field stop? shoal.CommandStop What Shoal stopped it for, none where Shoal did not stop it.

---What Shoal stopped a command's run for.
---@alias shoal.CommandStop shoal.CommandStopProtection|shoal.CommandStopDisplaced|shoal.CommandStopLongPause

---@alias shoal.CommandStopCause "protection"|"displaced"|"long_pause"

---@class shoal.CommandStopDisplaced
---@field by? shoal.Displacer The work that took it, none where the queue no longer names it.
---@field cause "displaced"

---@class shoal.CommandStopLongPause
---@field cause "long_pause"

---@class shoal.CommandStopProtection
---@field cause "protection"
---@field reading shoal.PressureReading

---@alias shoal.CommitId string

---@class shoal.Completion
---@field cleanup boolean
---@field error? string
---@field head shoal.CommitId
---@field integrated boolean
---@field results? shoal.HandedBack[]
---@field summary? string

---@alias shoal.ConfigLayer "built_in_default"|"shared_config"|"global_config"|"worktree_file"|"shared_repository"|"local_config"

---@alias shoal.ConflictPolicy "auto"|"suggest"

---@class shoal.ContainerProject
---@field acquirer shoal.Acquirer
---@field compose string The Compose file it started from, relative to the worktree.
---@field error? string
---@field project string
---@field reason? string
---@field runtime shoal.ContainerRuntime
---@field state shoal.ContainerState
---@field workspace_id shoal.SpaceId

---@alias shoal.ContainerRuntime "docker"|"podman"

---@alias shoal.ContainerState "starting"|"running"|"stopping"|"stopped"|"failed"

---@class shoal.CopiedFrom
---@field checkpoint? shoal.CheckpointNumber
---@field commit shoal.CommitId
---@field head shoal.CommitId That checkpoint's HEAD, and the commit that keeps its files.
---@field index string The tree of the index it started with, which the checkpoint does not keep.
---@field starting_checkpoint shoal.CheckpointNumber
---@field workspace? shoal.WorkspaceRef

---@alias shoal.Current string

---@alias shoal.DecisionStatus "pending"|"approved"|"denied"|"outdated"|"withdrawn"

---@class shoal.Definition
---@field capacity integer
---@field reason? string
---@field resources table<string, shoal.ResourceConfig>

---What deleting a label would remove, as Shoal read it. Deleting it
---reads both again and refuses when either differs.
---@class shoal.DeletionPlan
---@field label shoal.Identified
---@field uses shoal.LabelUses

---@class shoal.Demand
---@field busy_seconds string
---@field heavy_waiting integer

---@class shoal.DemoEvent
---@field name string
---@field preset? shoal.Preset
---@field udid? string

---@alias shoal.Dependency "blocked"|"parent"|"thread"|"stacked"|"lease"|"serves"

---@alias shoal.Details shoal.DetailsApproval|shoal.DetailsHeld|shoal.DetailsOutsideReach|shoal.DetailsProtocolMismatch

---@class shoal.DetailsApproval
---@field kind "approval"
---@field request shoal.ApprovalRequest

---@class shoal.DetailsHeld
---@field held shoal.Queued
---@field kind "held"

---@alias shoal.DetailsKind "approval"|"held"|"outside_reach"|"protocol_mismatch"

---@class shoal.DetailsOutsideReach
---@field asking shoal.Asking[]
---@field kind "outside_reach"

---@class shoal.DetailsProtocolMismatch
---@field client string
---@field kind "protocol_mismatch"
---@field server string

---@class shoal.DiffSummary
---@field deletions string
---@field files_changed string
---@field insertions string

---Work that took a running command's memory.
---@class shoal.Displacer
---@field space? shoal.SpaceRef
---@field work shoal.DisplacingWork

---@alias shoal.DisplacingWork "ci_job"|"command"|"seed_build"|"agent"

---@class shoal.Done
---@field cleanup boolean
---@field head shoal.CommitId
---@field integrated boolean

---@alias shoal.Duplicate shoal.DuplicateIssue|shoal.DuplicateApproval

---@class shoal.DuplicateApproval
---@field approval shoal.ItemNumber

---@class shoal.DuplicateIssue
---@field issue shoal.ItemInput

---@class shoal.Edit
---@field add_assignees string[]
---@field add_labels string[]
---@field add_reviewers string[]
---@field attachments shoal.Attachment[]
---@field base? shoal.BranchName
---@field body? string
---@field draft? boolean
---@field milestone? shoal.MilestoneChange
---@field remove_assignees string[]
---@field remove_labels string[]
---@field remove_reviewers string[]
---@field title? string

---@class shoal.Edit2
---@field added integer
---@field author shoal.EditAuthor
---@field commit? shoal.CommitId
---@field execution? shoal.ExecutionId
---@field kind shoal.EditKind
---@field latest shoal.CodeAt
---@field made_at shoal.UnixTime
---@field number integer
---@field original shoal.CodeAt
---@field removed integer
---@field size? string In bytes.
---@field space shoal.ThreadSpace
---@field state shoal.CodeState
---@field thread? shoal.ItemNumber
---@field turn? string

---@alias shoal.EditAuthor "agent"|"mixed"|"others"

---@class shoal.EditDiff
---@field added integer
---@field added_lines? string[]
---@field author shoal.EditAuthor
---@field before integer Counted from 0.
---@field commit? shoal.CommitId
---@field cut? boolean
---@field execution? shoal.ExecutionId
---@field kind shoal.EditKind
---@field latest shoal.CodeAt
---@field made_at shoal.UnixTime
---@field number integer
---@field original shoal.CodeAt
---@field removed integer
---@field removed_lines? string[]
---@field size? string In bytes.
---@field space shoal.ThreadSpace
---@field state shoal.CodeState
---@field thread? shoal.ItemNumber
---@field turn? string

---@class shoal.EditEntry
---@field at shoal.UnixTime
---@field execution? shoal.ExecutionId
---@field files? shoal.EntryFile[]
---@field more? shoal.MoreFiles
---@field numbers integer[][] The numbers of its edits in that space, as ranges from the first to the last.
---@field space shoal.ThreadSpace
---@field turn? string

---@alias shoal.EditKind "text"|"generated"|"binary"|"large"

---An edit's number, such as `7` for one of the space the call names, or `3.12` for edit 12 of space 3.
---@alias shoal.EditSelector string

---@alias shoal.EndCause shoal.EndCauseIdleSleep|shoal.EndCauseMakingRoom|shoal.EndCauseBlocked|shoal.EndCauseRateLimited|shoal.EndCauseTurnRetry|shoal.EndCausePressure|shoal.EndCauseDiskSpace|shoal.EndCauseRestart|shoal.EndCauseUnrecorded|shoal.EndCauseUserStop|shoal.EndCauseRestoreCancelled|shoal.EndCauseMoving|shoal.EndCauseTakenOver|shoal.EndCauseRepair|shoal.EndCauseConversion|shoal.EndCauseHandoff|shoal.EndCauseRemoval|shoal.EndCauseShutdown|shoal.EndCauseDaemonStop|shoal.EndCauseWalkedAway|shoal.EndCauseMachineSleep|shoal.EndCauseMachinePause|shoal.EndCauseMachineDown|shoal.EndCauseUnreported|shoal.EndCauseSignal|shoal.EndCausePlaceClosed|shoal.EndCauseOomKill|shoal.EndCauseRefused|shoal.EndCauseRecoveryDisabled|shoal.EndCauseRestoreFailed|shoal.EndCauseWorkDone|shoal.EndCauseRestartsElsewhere|shoal.EndCauseDemoStop|shoal.EndCauseDemoReplaced|shoal.EndCauseJobRunFinished|shoal.EndCauseJobUntaken|shoal.EndCauseJobRerun|shoal.EndCauseUnknown

---@class shoal.EndCauseBlocked
---@field kind "blocked"

---@class shoal.EndCauseConversion
---@field kind "conversion"

---@class shoal.EndCauseDaemonStop
---@field kind "daemon_stop"

---@class shoal.EndCauseDemoReplaced
---@field kind "demo_replaced"
---@field name string

---@class shoal.EndCauseDemoStop
---@field kind "demo_stop"

---@class shoal.EndCauseDiskSpace
---@field free_bytes string
---@field kind "disk_space"
---@field path string
---@field resume_gib string
---@field stop_gib string

---@class shoal.EndCauseHandoff
---@field kind "handoff"

---@class shoal.EndCauseIdleSleep
---@field kind "idle_sleep"

---@class shoal.EndCauseJobRerun
---@field cause shoal.EndCause
---@field kind "job_rerun"

---@class shoal.EndCauseJobRunFinished
---@field kind "job_run_finished"

---@class shoal.EndCauseJobUntaken
---@field kind "job_untaken"

---@alias shoal.EndCauseKind "idle_sleep"|"making_room"|"blocked"|"rate_limited"|"turn_retry"|"pressure"|"disk_space"|"restart"|"unrecorded"|"user_stop"|"restore_cancelled"|"moving"|"taken_over"|"repair"|"conversion"|"handoff"|"removal"|"shutdown"|"daemon_stop"|"walked_away"|"machine_sleep"|"machine_pause"|"machine_down"|"unreported"|"signal"|"place_closed"|"oom_kill"|"refused"|"recovery_disabled"|"restore_failed"|"work_done"|"restarts_elsewhere"|"demo_stop"|"demo_replaced"|"job_run_finished"|"job_untaken"|"job_rerun"|"unknown"

---@class shoal.EndCauseMachineDown
---@field kind "machine_down"

---@class shoal.EndCauseMachinePause
---@field kind "machine_pause"

---@class shoal.EndCauseMachineSleep
---@field kind "machine_sleep"

---@class shoal.EndCauseMakingRoom
---@field kind "making_room"

---@class shoal.EndCauseMoving
---@field kind "moving"

---@class shoal.EndCauseOomKill
---@field kind "oom_kill"

---@class shoal.EndCausePlaceClosed
---@field kind "place_closed"

---@class shoal.EndCausePressure
---@field kind "pressure"
---@field load shoal.Load
---@field reading? shoal.PressureReading The reading that passed its stop level, none for a CI job's stop.

---@class shoal.EndCauseRateLimited
---@field kind "rate_limited"

---@class shoal.EndCauseRecoveryDisabled
---@field kind "recovery_disabled"

---@class shoal.EndCauseRefused
---@field error string
---@field kind "refused"

---@class shoal.EndCauseRemoval
---@field kind "removal"

---@class shoal.EndCauseRepair
---@field kind "repair"

---@class shoal.EndCauseRestart
---@field kind "restart"

---@class shoal.EndCauseRestartsElsewhere
---@field kind "restarts_elsewhere"

---@class shoal.EndCauseRestoreCancelled
---@field kind "restore_cancelled"

---@class shoal.EndCauseRestoreFailed
---@field error string
---@field kind "restore_failed"

---@class shoal.EndCauseShutdown
---@field kind "shutdown"

---@class shoal.EndCauseSignal
---@field kind "signal"
---@field reached shoal.SignalTarget
---@field signal shoal.EndingSignal

---@class shoal.EndCauseTakenOver
---@field kind "taken_over"

---@class shoal.EndCauseTurnRetry
---@field kind "turn_retry"

---@class shoal.EndCauseUnknown
---@field kind "unknown"

---@class shoal.EndCauseUnrecorded
---@field cause shoal.EndCause
---@field kind "unrecorded"

---@class shoal.EndCauseUnreported
---@field kind "unreported"

---@class shoal.EndCauseUserStop
---@field kind "user_stop"

---@class shoal.EndCauseWalkedAway
---@field kind "walked_away"

---@class shoal.EndCauseWorkDone
---@field kind "work_done"

---@alias shoal.EndingSignal "SIGHUP"|"SIGTERM"|"SIGKILL"

---@alias shoal.Entity shoal.EntitySpace|shoal.EntityMachine|shoal.EntityRepository|shoal.EntityAlert|shoal.EntityItem|shoal.EntityThread|shoal.EntityApproval|shoal.EntityThreadPost|shoal.EntityItemPost|shoal.EntityReview|shoal.EntityPrReview

---@class shoal.EntityAlert
---@field kind "alert"
---@field number string

---@class shoal.EntityApproval
---@field kind "approval"
---@field number shoal.ItemNumber

---@class shoal.EntityItem
---@field kind "item"
---@field url shoal.ItemRef

---@class shoal.EntityItemPost
---@field kind "item_post"
---@field number integer
---@field url shoal.ItemRef

---@alias shoal.EntityKind "space"|"machine"|"repository"|"alert"|"item"|"thread"|"approval"|"thread_post"|"item_post"|"review"|"pr_review"

---@class shoal.EntityMachine
---@field id shoal.MemberId
---@field kind "machine"
---@field name string

---@class shoal.EntityPrReview
---@field kind "pr_review"
---@field number integer
---@field url shoal.ItemRef

---@class shoal.EntityRepository
---@field id shoal.RepositoryId
---@field kind "repository"
---@field name string

---@class shoal.EntityReview
---@field kind "review"
---@field number integer
---@field workspace shoal.SpaceId

---@class shoal.EntitySpace
---@field id shoal.SpaceId
---@field kind "space"
---@field name shoal.SpaceName

---@class shoal.EntityThread
---@field kind "thread"
---@field number shoal.ItemNumber

---@class shoal.EntityThreadPost
---@field kind "thread_post"
---@field number integer
---@field thread shoal.ItemNumber

---@class shoal.EntryFile
---@field added integer
---@field kind shoal.EditKind
---@field path string
---@field removed integer

---Why a waiting entry has not started, as the last admission pass and its
---blockers say.
---@alias shoal.EntryWait shoal.EntryWaitNext|shoal.EntryWaitHeld|shoal.EntryWaitWaitsForUpdate|shoal.EntryWaitBlocked

---@class shoal.EntryWaitBlocked
---@field state "blocked"

---@class shoal.EntryWaitHeld
---@field held_by shoal.HeldBy
---@field machine? shoal.HoldCause
---@field state "held"

---@class shoal.EntryWaitNext
---@field state "next"

---@alias shoal.EntryWaitState "next"|"held"|"waits_for_update"|"blocked"

---@class shoal.EntryWaitWaitsForUpdate
---@field state "waits_for_update"

---@class shoal.Estimate
---@field duration? shoal.ExpectedDuration How long a run is expected to take, none while that is unknown.
---@field margin? shoal.Margin What `memory` adds to the central prediction for how far the predictions miss, none where nothing says how the estimate was made up, as for a recorded wait's.
---@field memory string What admission counts the run at, in bytes, its margin included.
---@field source shoal.EstimateSource

---@alias shoal.EstimateSource "own"|"family"|"repository"

---@alias shoal.EventCause "requested"|"manual"|"idle"|"issue"|"pr"|"completion"|"missing_directory"|"disk_space"|"merged"|"removed"|"parent"|"repository"|"parent_completion"|"start_failed"|"blocker"|"absorbed"

---@class shoal.EventWorktree
---@field branch? shoal.BranchName
---@field path string

---@class shoal.Exclusive
---@field busy_seconds string
---@field heavy_waiting integer
---@field repositories string[]

---@class shoal.Execution
---@field agent? shoal.Agent
---@field child? shoal.Identity
---@field effort? string
---@field group_id? integer
---@field id shoal.ExecutionId
---@field mode? string
---@field model? string
---@field narrowing? shoal.PermissionsConfig
---@field origin? shoal.Origin
---@field space_id shoal.SpaceId
---@field state shoal.ExecutionState
---@field stopped? shoal.Protection
---@field wrapper? shoal.Identity

---@alias shoal.ExecutionId string

---@alias shoal.ExecutionState "running"|"stopping"|"finished"|"stopping_survivors"|"verifying"|"unknown"

---The turn an interrupt is for, as the space's agent record gave it.
---@class shoal.Expected
---@field thread shoal.ItemNumber The record's `thread`, the thread the agent worked for.
---@field turn string The record's `turn`, the turn the agent was in.

---How long a run is expected to take, as its key's runs set it: a central
---prediction and a margin from how far those predictions missed.
---@class shoal.ExpectedDuration
---@field errors shoal.EstimateSource Whose prediction errors set its margin.
---@field margin string What `seconds` adds to the central prediction for how far the predictions miss, in seconds.
---@field seconds string In seconds, its margin included.
---@field source shoal.EstimateSource Whose runs its central prediction reads.

---A failure's `error.data`. Act on `code`, never on the message.
---@class shoal.Failure
---@field code shoal.FailureCode What failed: a daemon refusal's code, such as `not_found` or `scope_denied`, `approval_pending` or `approval_denied` for an approval the call waits on, `held` for a request the hub holds, or a code of the session itself, such as `protocol_mismatch`.
---@field details? shoal.Details

---What failed: a daemon refusal's code, such as `not_found` or
---`scope_denied`, `approval_pending` or `approval_denied` for an
---approval the call waits on, `held` for a request the hub holds, or
---a code of the session itself, such as `protocol_mismatch`.
---@alias shoal.FailureCode "already_initialized"|"approval_denied"|"approval_pending"|"dropped_out"|"execution_failed"|"exiting"|"held"|"hook_failed"|"invalid_request"|"invalid_target"|"issue_worked"|"machine_unreachable"|"move_in_progress"|"name_taken"|"no_subscription"|"not_found"|"not_imported"|"not_initialized"|"not_ready"|"operation_failed"|"protocol_mismatch"|"push_failed"|"scope_denied"|"setup_failed"|"signed_out"|"stale_revision"|"starting"|"stopped_agent"|"unconfirmed"|"unproven_stop"|"unsaved_work"|"update_held_by_rollout"|"updating"

---A file event as stored: its space may be gone, so its file carries the
---space's identity in place of its record.
---@class shoal.FileEvent
---@field created_at shoal.UnixTime
---@field file shoal.AttachedFile
---@field id string
---@field kind shoal.FileEventKind
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId

---@alias shoal.FileEventKind "file_added"|"file_removed"

---@alias shoal.FileSource "message"|"added"|"result"|"alert"|"thread"|"handoff"|"pasted"

---@class shoal.Finding
---@field review? string
---@field reviewer? boolean
---@field severity? shoal.Severity

---@class shoal.Finding2
---@field attachments? shoal.Attachment[]
---@field body string

---@alias shoal.FindingSeverity "blocker"|"should_fix"|"nit"

---@alias shoal.FiringId string

---@class shoal.GateEvent
---@field agent? string
---@field item integer
---@field number string
---@field reason string
---@field rule? string
---@field session? string
---@field space_number shoal.SpaceNumber
---@field subject string
---@field verdict shoal.GateVerdict

---Where the gate is with a request. After [`Self::Allowed`] the approval
---path carries the allow out; after the other ends the request takes the
---normal route.
---@alias shoal.GateStep shoal.GateStepDeciding|shoal.GateStepAllowed|shoal.GateStepUnapplied|shoal.GateStepUnjudged|shoal.GateStepEscalated

---@class shoal.GateStepAllowed
---@field state "allowed"

---@class shoal.GateStepDeciding
---@field state "deciding"

---@class shoal.GateStepEscalated
---@field reason string
---@field rule string
---@field state "escalated"

---@alias shoal.GateStepState "deciding"|"allowed"|"unapplied"|"unjudged"|"escalated"

---@class shoal.GateStepUnapplied
---@field error string
---@field state "unapplied"

---@class shoal.GateStepUnjudged
---@field reason string
---@field state "unjudged"

---@alias shoal.GateVerdict "allow"|"deny"|"escalate"|"failed"

---A file a completion handed back: the record of Shoal's copy, which tells a
---changed file from the one handed back before, and its name.
---@class shoal.HandedBack
---@field id string
---@field name string

---@class shoal.HandedOverSession
---@field agent shoal.Agent
---@field integration shoal.IntegrationKind
---@field session? shoal.AgentSessionId

---@class shoal.HandoffEvent
---@field from shoal.HandedOverSession
---@field to shoal.HandedOverSession

---@alias shoal.HeldBy shoal.HeldByMemory|shoal.HeldByBooked|shoal.HeldByBehindBuild|shoal.HeldByBehindBooking|shoal.HeldByUnestimated|shoal.HeldByBehindUnestimated|shoal.HeldByDisk|shoal.HeldByDiskRecovery|shoal.HeldByItemsClaimed|shoal.HeldByNoWaitingWrapper|shoal.HeldByMaxHeavyAgents|shoal.HeldByMaxJobs|shoal.HeldByRepositoryLimit|shoal.HeldByPermits|shoal.HeldByReading|shoal.HeldByPressure|shoal.HeldByCpu|shoal.HeldByMoving|shoal.HeldByHub|shoal.HeldByRestoringPlace|shoal.HeldBySeedBuild|shoal.HeldByRecovery|shoal.HeldByOomBackoff|shoal.HeldByUpstreamLimit

---@class shoal.HeldByBehindBooking
---@field booked? shoal.UnixTime
---@field ends? shoal.UnixTime
---@field reason "behind_booking"

---@class shoal.HeldByBehindBuild
---@field reason "behind_build"

---@class shoal.HeldByBehindUnestimated
---@field reason "behind_unestimated"

---@class shoal.HeldByBooked
---@field at? shoal.UnixTime
---@field left string
---@field needed string
---@field reason "booked"
---@field whole_machine? boolean

---@class shoal.HeldByCpu
---@field busy integer
---@field level integer
---@field reason "cpu"

---@class shoal.HeldByDisk
---@field reason "disk"

---@class shoal.HeldByDiskRecovery
---@field reason "disk_recovery"

---@class shoal.HeldByHub
---@field reason "hub"

---@class shoal.HeldByItemsClaimed
---@field reason "items_claimed"

---@class shoal.HeldByMaxHeavyAgents
---@field reason "max_heavy_agents"

---@class shoal.HeldByMaxJobs
---@field reason "max_jobs"

---@class shoal.HeldByMemory
---@field left string
---@field needed string
---@field reason "memory"
---@field whole_machine? boolean

---@class shoal.HeldByMoving
---@field reason "moving"

---@class shoal.HeldByNoWaitingWrapper
---@field reason "no_waiting_wrapper"

---@class shoal.HeldByOomBackoff
---@field kills integer
---@field reason "oom_backoff"
---@field until shoal.UnixTime

---@class shoal.HeldByPermits
---@field reason "permits"

---@class shoal.HeldByPressure
---@field reason "pressure"

---@class shoal.HeldByReading
---@field reading shoal.MissingReading
---@field reason "reading"

---@alias shoal.HeldByReason "memory"|"booked"|"behind_build"|"behind_booking"|"unestimated"|"behind_unestimated"|"disk"|"disk_recovery"|"items_claimed"|"no_waiting_wrapper"|"max_heavy_agents"|"max_jobs"|"repository_limit"|"permits"|"reading"|"pressure"|"cpu"|"moving"|"hub"|"restoring_place"|"seed_build"|"recovery"|"oom_backoff"|"upstream_limit"

---@class shoal.HeldByRecovery
---@field reason "recovery"

---@class shoal.HeldByRepositoryLimit
---@field reason "repository_limit"

---@class shoal.HeldByRestoringPlace
---@field reason "restoring_place"

---@class shoal.HeldBySeedBuild
---@field reason "seed_build"

---@class shoal.HeldByUnestimated
---@field reason "unestimated"

---@class shoal.HeldByUpstreamLimit
---@field limit shoal.ServiceLimit
---@field model? string
---@field next_probe? shoal.UnixTime
---@field reason "upstream_limit"
---@field reported_by? string The other machine of the hub that reported the limit; none for one this machine met.
---@field until shoal.UnixTime
---@field upstream? string

---What held every heavy start on a machine at its last admission pass.
---@alias shoal.HoldCause shoal.HoldCauseMemory|shoal.HoldCauseNativeMemory|shoal.HoldCauseDisk|shoal.HoldCauseReading

---@alias shoal.HoldCauseCause "memory"|"native_memory"|"disk"|"reading"

---@class shoal.HoldCauseDisk
---@field cause "disk"
---@field free string
---@field opens string
---@field path string

---@class shoal.HoldCauseMemory
---@field cause "memory"
---@field full_stall_percent? integer
---@field opens shoal.OpenLevels
---@field stall_percent? integer
---@field stop shoal.MemoryLevel
---@field used_percent integer

---@class shoal.HoldCauseNativeMemory
---@field cause "native_memory"
---@field pressure shoal.NativePressure

---@class shoal.HoldCauseReading
---@field cause "reading"
---@field reading shoal.MissingReading

---@alias shoal.HoldPlacer "user"|"agent"

---@class shoal.HoldSpecification
---@field hold string

---@alias shoal.Holder shoal.HolderUser|shoal.HolderSpace

---@alias shoal.HolderKind "user"|"space"

---@class shoal.HolderSpace
---@field kind "space"
---@field id shoal.SpaceId
---@field name? shoal.SpaceName
---@field number? shoal.SpaceNumber

---@class shoal.HolderUser
---@field kind "user"

---@alias shoal.HostName "herdr"|"rex"|"zmx"|"tmux"|"zellij"|"terminal"

---A label with the ID the forge gave it, so a later request can tell a
---changed or replaced label from the one it read.
---@class shoal.Identified
---@field id string
---@field label shoal.Label

---@class shoal.Identity
---@field birth string
---@field pid integer
---@field unique? shoal.UniqueId The kernel's never-reused process ID where the platform reports one, so the process's descendants stay attributable after it exits.

---The work an entry took part of its rank from. `from` is its space's
---number, or a queued launch's name.
---@class shoal.InheritedRank
---@field dependency shoal.Dependency
---@field from string

---@class shoal.Initialized
---@field protocol string The public protocol the server speaks.
---@field version string The Shoal release that serves it.

---@alias shoal.IntegrationKind "claude"|"codex"|"acp"|"none"

---@class shoal.InterruptedTurns
---@field turns shoal.TurnInterruption[]

---The forge assignee an assigned issue stands for: the user's own login,
---with whether Shoal added it, or the agent account. Shoal takes back a
---login it added once no space links the issue.
---@class shoal.IssueAssignee
---@field account shoal.Actor
---@field added boolean
---@field url shoal.ItemRef

---@class shoal.IssueSpecification
---@field agent? shoal.Agent
---@field blockers? shoal.ItemInput[]
---@field duplicates? shoal.Finding2[]
---@field follow_up? shoal.Edit
---@field issue shoal.NewIssue
---@field link boolean
---@field repository? string
---@field workspace? shoal.ProposedAt

---@class shoal.IssueStatus
---@field error? string
---@field state? shoal.ItemState
---@field url shoal.ItemRef

---@class shoal.Item
---@field assignees string[]
---@field kind shoal.ItemKind
---@field labels string[]
---@field milestone? string
---@field number string
---@field pr? shoal.PrSummary
---@field state shoal.ItemState
---@field title string
---@field url shoal.ItemRef

---@class shoal.ItemActivityEvent
---@field kind shoal.LinkKind
---@field update shoal.ItemActivityUpdate
---@field url string

---@class shoal.ItemActivityUpdate
---@field kind shoal.UpdateKind
---@field message string

---@alias shoal.ItemChange "open"|"edit"|"comment"|"edit_comment"|"close"|"reopen"|"merge"|"auto_merge"|"cancel_auto_merge"|"update"|"reply"|"resolve"|"unresolve"|"review"|"approve"|"request_changes"|"react"|"unreact"|"rerun"|"cancel"

---@class shoal.ItemEvent
---@field action shoal.ItemChange
---@field kind shoal.LinkKind
---@field url string

---@alias shoal.ItemInput string

---@alias shoal.ItemKind "issue"|"pr"

---@class shoal.ItemNumber
---@field item integer
---@field number string
---@field space_number shoal.SpaceNumber

---@alias shoal.ItemRef string

---@alias shoal.ItemRole "assigned"|"opened"

---@alias shoal.ItemState "open"|"closed"|"merged"

---@class shoal.JobEndedEvent
---@field name string
---@field omitted? integer
---@field reason string
---@field run string
---@field stopped shoal.StoppedProcess[]

---@class shoal.JobRun
---@field commit shoal.CommitId
---@field reference? string
---@field trigger shoal.Trigger
---@field url shoal.ItemRef
---@field workflow? string

---@alias shoal.JournaledSpaceEvent shoal.JournaledSpaceEventCreated|shoal.JournaledSpaceEventReady|shoal.JournaledSpaceEventSetupFailed|shoal.JournaledSpaceEventCompleted|shoal.JournaledSpaceEventUndone|shoal.JournaledSpaceEventRemovalStarted|shoal.JournaledSpaceEventRemoved|shoal.JournaledSpaceEventRetained|shoal.JournaledSpaceEventBranchChanged|shoal.JournaledSpaceEventReviewReady|shoal.JournaledSpaceEventReviewCleared|shoal.JournaledSpaceEventBaseChanged|shoal.JournaledSpaceEventParentChanged|shoal.JournaledSpaceEventLinked|shoal.JournaledSpaceEventUnlinked|shoal.JournaledSpaceEventAgentState|shoal.JournaledSpaceEventItemChanged|shoal.JournaledSpaceEventItemActivity|shoal.JournaledSpaceEventDemoStarted|shoal.JournaledSpaceEventDemoStopped|shoal.JournaledSpaceEventSimulatorAcquired|shoal.JournaledSpaceEventSimulatorReleased|shoal.JournaledSpaceEventRenamed|shoal.JournaledSpaceEventRestored|shoal.JournaledSpaceEventAgentStarted|shoal.JournaledSpaceEventAgentStopped|shoal.JournaledSpaceEventAgentExited|shoal.JournaledSpaceEventWakeFailed|shoal.JournaledSpaceEventRestoreFailed|shoal.JournaledSpaceEventThreadOpened|shoal.JournaledSpaceEventThreadPosted|shoal.JournaledSpaceEventThreadForwarded|shoal.JournaledSpaceEventThreadResolved|shoal.JournaledSpaceEventApprovalRequested|shoal.JournaledSpaceEventApprovalDecided|shoal.JournaledSpaceEventGateDecided|shoal.JournaledSpaceEventAlertSent|shoal.JournaledSpaceEventOutputsReset|shoal.JournaledSpaceEventProgressChanged|shoal.JournaledSpaceEventBlockerAdded|shoal.JournaledSpaceEventBlockerRemoved|shoal.JournaledSpaceEventBlockerCleared|shoal.JournaledSpaceEventChildCreated|shoal.JournaledSpaceEventChildRemoved|shoal.JournaledSpaceEventAbsorbed|shoal.JournaledSpaceEventAbsorbedSpace|shoal.JournaledSpaceEventConverted|shoal.JournaledSpaceEventJobEnded|shoal.JournaledSpaceEventCommandRan|shoal.JournaledSpaceEventNoMergeRuns|shoal.JournaledSpaceEventCiCancelled

---@class shoal.JournaledSpaceEventAbsorbed
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field absorb shoal.AbsorbEvent
---@field kind "absorbed"

---@class shoal.JournaledSpaceEventAbsorbedSpace
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field absorb shoal.AbsorbEvent
---@field kind "absorbed_space"

---@class shoal.JournaledSpaceEventAgentExited
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field agent shoal.AgentEvent
---@field kind "agent_exited"

---@class shoal.JournaledSpaceEventAgentStarted
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field agent shoal.AgentEvent
---@field kind "agent_started"

---@class shoal.JournaledSpaceEventAgentState
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field agent_state shoal.AgentStateEvent
---@field kind "agent_state"

---@class shoal.JournaledSpaceEventAgentStopped
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field agent shoal.AgentEvent
---@field kind "agent_stopped"

---@class shoal.JournaledSpaceEventAlertSent
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field alert shoal.AlertEvent
---@field kind "alert_sent"

---@class shoal.JournaledSpaceEventApprovalDecided
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field approval shoal.ApprovalEvent
---@field kind "approval_decided"

---@class shoal.JournaledSpaceEventApprovalRequested
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field approval shoal.ApprovalEvent
---@field kind "approval_requested"

---@class shoal.JournaledSpaceEventBaseChanged
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field base_workspace? shoal.WorkspaceRef
---@field kind "base_changed"

---@class shoal.JournaledSpaceEventBlockerAdded
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field blocker shoal.BlockerEvent
---@field kind "blocker_added"

---@class shoal.JournaledSpaceEventBlockerCleared
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field blocker shoal.BlockerEvent
---@field kind "blocker_cleared"

---@class shoal.JournaledSpaceEventBlockerRemoved
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field blocker shoal.BlockerEvent
---@field kind "blocker_removed"

---@class shoal.JournaledSpaceEventBranchChanged
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field kind "branch_changed"

---@class shoal.JournaledSpaceEventChildCreated
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field child shoal.SpaceRef
---@field kind "child_created"

---@class shoal.JournaledSpaceEventChildRemoved
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field child shoal.SpaceRef
---@field kind "child_removed"

---@class shoal.JournaledSpaceEventCiCancelled
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field cancel shoal.CiCancelEvent
---@field kind "ci_cancelled"

---@class shoal.JournaledSpaceEventCommandRan
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field command shoal.CommandRanEvent
---@field kind "command_ran"

---@class shoal.JournaledSpaceEventCompleted
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field kind "completed"

---@class shoal.JournaledSpaceEventConverted
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field handoff? shoal.HandoffEvent
---@field kind "converted"

---@class shoal.JournaledSpaceEventCreated
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field base_ref? string
---@field base_workspace? shoal.WorkspaceRef
---@field kind "created"
---@field parent? shoal.SpaceRef

---@class shoal.JournaledSpaceEventDemoStarted
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field demo shoal.DemoEvent
---@field kind "demo_started"

---@class shoal.JournaledSpaceEventDemoStopped
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field demo shoal.DemoEvent
---@field kind "demo_stopped"

---@class shoal.JournaledSpaceEventGateDecided
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field gate shoal.GateEvent
---@field kind "gate_decided"

---@class shoal.JournaledSpaceEventItemActivity
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field item_activity shoal.ItemActivityEvent
---@field kind "item_activity"

---@class shoal.JournaledSpaceEventItemChanged
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field item shoal.ItemEvent
---@field kind "item_changed"

---@class shoal.JournaledSpaceEventJobEnded
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field job shoal.JobEndedEvent
---@field kind "job_ended"

---@alias shoal.JournaledSpaceEventKind "created"|"ready"|"setup_failed"|"completed"|"undone"|"removal_started"|"removed"|"retained"|"branch_changed"|"review_ready"|"review_cleared"|"base_changed"|"parent_changed"|"linked"|"unlinked"|"agent_state"|"item_changed"|"item_activity"|"demo_started"|"demo_stopped"|"simulator_acquired"|"simulator_released"|"renamed"|"restored"|"agent_started"|"agent_stopped"|"agent_exited"|"wake_failed"|"restore_failed"|"thread_opened"|"thread_posted"|"thread_forwarded"|"thread_resolved"|"approval_requested"|"approval_decided"|"gate_decided"|"alert_sent"|"outputs_reset"|"progress_changed"|"blocker_added"|"blocker_removed"|"blocker_cleared"|"child_created"|"child_removed"|"absorbed"|"absorbed_space"|"converted"|"job_ended"|"command_ran"|"no_merge_runs"|"ci_cancelled"

---@class shoal.JournaledSpaceEventLinked
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field kind "linked"
---@field link shoal.LinkEvent

---@class shoal.JournaledSpaceEventNoMergeRuns
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field kind "no_merge_runs"
---@field merge shoal.MergeEvent

---@class shoal.JournaledSpaceEventOutputsReset
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field bytes string
---@field kind "outputs_reset"

---@class shoal.JournaledSpaceEventParentChanged
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field kind "parent_changed"
---@field parent? shoal.SpaceRef

---@class shoal.JournaledSpaceEventProgressChanged
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field kind "progress_changed"
---@field progress shoal.Progress

---@class shoal.JournaledSpaceEventReady
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field kind "ready"

---@class shoal.JournaledSpaceEventRemovalStarted
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field kind "removal_started"

---@class shoal.JournaledSpaceEventRemoved
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field kind "removed"
---@field parent? shoal.SpaceRef

---@class shoal.JournaledSpaceEventRenamed
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field kind "renamed"

---@class shoal.JournaledSpaceEventRestoreFailed
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field agent shoal.AgentEvent
---@field kind "restore_failed"

---@class shoal.JournaledSpaceEventRestored
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field kind "restored"

---@class shoal.JournaledSpaceEventRetained
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field kind "retained"

---@class shoal.JournaledSpaceEventReviewCleared
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field kind "review_cleared"
---@field review shoal.ReviewEvent

---@class shoal.JournaledSpaceEventReviewReady
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field kind "review_ready"
---@field review shoal.ReviewEvent

---@class shoal.JournaledSpaceEventSetupFailed
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field kind "setup_failed"

---@class shoal.JournaledSpaceEventSimulatorAcquired
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field kind "simulator_acquired"
---@field simulator shoal.SimulatorEvent

---@class shoal.JournaledSpaceEventSimulatorReleased
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field kind "simulator_released"
---@field simulator shoal.SimulatorEvent

---@class shoal.JournaledSpaceEventThreadForwarded
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field kind "thread_forwarded"
---@field thread shoal.ThreadEvent

---@class shoal.JournaledSpaceEventThreadOpened
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field kind "thread_opened"
---@field thread shoal.ThreadEvent

---@class shoal.JournaledSpaceEventThreadPosted
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field kind "thread_posted"
---@field thread shoal.ThreadEvent

---@class shoal.JournaledSpaceEventThreadResolved
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field kind "thread_resolved"
---@field thread shoal.ThreadEvent

---@class shoal.JournaledSpaceEventUndone
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field kind "undone"

---@class shoal.JournaledSpaceEventUnlinked
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field kind "unlinked"
---@field link shoal.LinkEvent

---@class shoal.JournaledSpaceEventWakeFailed
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field kind "wake_failed"

---@alias shoal.KeptKind "simulator"|"containers"|"resource"

---@class shoal.KeptLease
---@field kind shoal.KeptKind
---@field name? string
---@field until? shoal.UnixTime

---A record with the key that names it, so a client matches a later change
---or removal of the record, or its absence from a resynced snapshot.
---@alias shoal.Keyed shoal.KeyedRepository|shoal.KeyedSpace|shoal.KeyedLink|shoal.KeyedSessions|shoal.KeyedThread|shoal.KeyedApproval|shoal.KeyedAlert|shoal.KeyedLogEntry|shoal.KeyedOpenItems|shoal.KeyedOpenItem

---@class shoal.KeyedAlert
---@field key shoal.RecordKey
---@field kind "alert"
---@field record shoal.Alert

---@class shoal.KeyedApproval
---@field key shoal.RecordKey
---@field kind "approval"
---@field record shoal.ApprovalRequest

---@alias shoal.KeyedKind "repository"|"space"|"link"|"sessions"|"thread"|"approval"|"alert"|"log_entry"|"open_items"|"open_item"

---@class shoal.KeyedLink
---@field key shoal.RecordKey
---@field kind "link"
---@field record shoal.Link

---@class shoal.KeyedLogEntry
---@field key shoal.RecordKey
---@field kind "log_entry"
---@field record shoal.LogEntry

---@class shoal.KeyedOpenItem
---@field key shoal.RecordKey
---@field kind "open_item"
---@field record shoal.OpenItem

---@class shoal.KeyedOpenItems
---@field key shoal.RecordKey
---@field kind "open_items"
---@field record shoal.RepositoryItems

---@class shoal.KeyedRepository
---@field key shoal.RecordKey
---@field kind "repository"
---@field record shoal.Repository

---@class shoal.KeyedSessions
---@field key shoal.RecordKey
---@field kind "sessions"
---@field record shoal.ReportedSessions

---@class shoal.KeyedSpace
---@field key shoal.RecordKey
---@field kind "space"
---@field record shoal.SpaceRecord

---@class shoal.KeyedThread
---@field key shoal.RecordKey
---@field kind "thread"
---@field record shoal.Thread

---@alias shoal.Kind "space"|"machine"|"repository"|"alert"|"issue"|"pr"|"ci"|"thread"|"approval"|"post"|"review"

---@class shoal.Label
---@field color string `#rrggbb`, or empty where the forge gives no color.
---@field description string
---@field exclusive boolean
---@field name string
---@field source shoal.LabelSource

---Six lowercase hexadecimal digits.
---@alias shoal.LabelColor string

---Each field left `None` keeps the label's current value. An empty
---`description` clears it.
---@class shoal.LabelEdit
---@field color? shoal.LabelColor
---@field description? string
---@field exclusive? boolean
---@field name? string

---@alias shoal.LabelSource "repository"|"inherited"

---A change to one of the repository's own labels, which approval makes as
---the agent account while the forge has the label as the proposal read it.
---@class shoal.LabelSpecification
---@field agent? shoal.Agent
---@field change shoal.ProposedLabelChange
---@field repository string The URL of the repository whose label changes.
---@field result? shoal.Label The label as the change leaves it; none for a deletion.

---Open PRs include drafts.
---@class shoal.LabelUses
---@field open_issues string
---@field open_prs string

---Work that ranks after every priority while no waiting work needs it,
---and starts only in memory nothing else takes.
---@alias shoal.Last "seed_build"

---@alias shoal.LaunchSource shoal.LaunchSourceManual|shoal.LaunchSourceTrigger

---@alias shoal.LaunchSourceKind "manual"|"trigger"

---@class shoal.LaunchSourceManual
---@field kind "manual"

---@class shoal.LaunchSourceTrigger
---@field firing shoal.FiringId
---@field kind "trigger"
---@field name string

---@class shoal.Leftover
---@field command string
---@field directory? string
---@field pid integer
---@field started_at shoal.UnixTime

---@alias shoal.Lifetime "lease"|"workspace"

---Lines `start..end` of a file, counted from 0, as editors count them; an
---empty range is the point before line `start`. Text shows and takes them
---counted from 1, as `FIRST-LAST`.
---@class shoal.Lines
---@field end integer
---@field start integer

---@class shoal.Link
---@field checks shoal.Check[]
---@field conflict? boolean
---@field head? shoal.CommitId
---@field id string
---@field kind shoal.LinkKind
---@field lookup_errors shoal.LookupError[] What the daemon could not read when it last looked, such as CI checks; what it covers may be older than the rest.
---@field relation shoal.Relation
---@field space_id shoal.SpaceId
---@field state? shoal.SnapshotState
---@field title? string
---@field url shoal.ItemRef

---@class shoal.LinkEvent
---@field kind shoal.LinkKind
---@field relation shoal.Relation
---@field url string

---@alias shoal.LinkKind "issue"|"pr"|"ci"

---@class shoal.LinkedItem
---@field kind shoal.LinkKind
---@field title? string
---@field url string

---@class shoal.LinkingSpace
---@field relation shoal.Relation
---@field space_id shoal.SpaceId

---@alias shoal.ListStatus "working"|"process-running"|"parent-working"|"needs-input"|"ready"|"stopped"|"failed"|"starting"|"preparing"|"restoring"|"updating"|"reconciling"|"stopping"|"removing"|"moving"|"queued"|"blocked"|"preparation-blocked"|"waiting"|"asleep"|"inactive"|"finished"

---@class shoal.Listed
---@field agent? boolean Whether it has an agent, which receives what the spaces below it pass up and decides their requests.
---@field approvals? shoal.ApprovalRequest[]
---@field awaits_activity? boolean Whether it watches an open PR or a CI run that has not finished, whose activity reaches the agent it passes its activity up to.
---@field chat_modes? shoal.ChainedMode[] For a chat without a repository, whose permissions resolve in the repository of each action: its tree's modes, from the top down.
---@field hidden? boolean
---@field id shoal.SpaceId
---@field items? shoal.OwnedItem[]
---@field labels? string[]
---@field machine shoal.MemberId
---@field mode? string
---@field name shoal.SpaceName
---@field number shoal.SpaceNumber Its number, from the hub's one sequence across its machines.
---@field own_agent? boolean Whether it has an agent of its own, running or not, which keeps the activity of the spaces below it from passing further up.
---@field parent shoal.SpaceId
---@field permissions? shoal.Permissions Its effective permissions, which narrow those of the spaces below it on other machines.
---@field planning? shoal.ItemRef
---@field pooled? boolean Whether it waits in the hub's pool, which keeps its only record, for a machine to claim it.
---@field progress? shoal.Progress
---@field reported_at shoal.UnixTime
---@field repository? shoal.RepositoryOrigin
---@field resumable? shoal.Resumable
---@field running? shoal.Agent The name of the agent that runs there, as `--agent` takes it, while one runs that Shoal did not stop.
---@field space_state? shoal.SpaceState Its state, as its machine derived it; none in the tree a machine last knew, which lists it while the hub cannot be reached.
---@field status shoal.ListStatus
---@field stoppable? boolean Whether `shoal stop --all` there would stop it: it runs an execution, an agent's restore is queued or requested, or an agent launch waits to start in it.
---@field task? shoal.SpaceTask
---@field threads? shoal.Thread[]
---@field unfinished? shoal.UnfinishedBranch Its branch while it is a workspace whose work is not done, which other machines check their own workspaces' branches against.
---@field unsent_since? shoal.UnixTime On an intermittent machine, which keeps its spaces' packages on the hub: since when it has changes the hub's package of it lacks; none while that package is current.
---@field works? boolean Whether its agent can still report on its own to the space above: it runs, its execution is recorded, or it waits in the agent queue.
---@field worktree? shoal.RefWorktree

---@class shoal.Listing
---@field omitted integer
---@field threads shoal.Thread[]

---@alias shoal.Load "memory"

---@alias shoal.LockMode "permit"|"read"|"write"

---@alias shoal.LogEntry shoal.LogEntryEvent|shoal.LogEntryFile|shoal.LogEntryShoal|shoal.LogEntryTurn

---@alias shoal.LogEntryEvent shoal.LogEntryEventCreated|shoal.LogEntryEventReady|shoal.LogEntryEventSetupFailed|shoal.LogEntryEventCompleted|shoal.LogEntryEventUndone|shoal.LogEntryEventRemovalStarted|shoal.LogEntryEventRemoved|shoal.LogEntryEventRetained|shoal.LogEntryEventBranchChanged|shoal.LogEntryEventReviewReady|shoal.LogEntryEventReviewCleared|shoal.LogEntryEventBaseChanged|shoal.LogEntryEventParentChanged|shoal.LogEntryEventLinked|shoal.LogEntryEventUnlinked|shoal.LogEntryEventAgentState|shoal.LogEntryEventItemChanged|shoal.LogEntryEventItemActivity|shoal.LogEntryEventDemoStarted|shoal.LogEntryEventDemoStopped|shoal.LogEntryEventSimulatorAcquired|shoal.LogEntryEventSimulatorReleased|shoal.LogEntryEventRenamed|shoal.LogEntryEventRestored|shoal.LogEntryEventAgentStarted|shoal.LogEntryEventAgentStopped|shoal.LogEntryEventAgentExited|shoal.LogEntryEventWakeFailed|shoal.LogEntryEventRestoreFailed|shoal.LogEntryEventThreadOpened|shoal.LogEntryEventThreadPosted|shoal.LogEntryEventThreadForwarded|shoal.LogEntryEventThreadResolved|shoal.LogEntryEventApprovalRequested|shoal.LogEntryEventApprovalDecided|shoal.LogEntryEventGateDecided|shoal.LogEntryEventAlertSent|shoal.LogEntryEventOutputsReset|shoal.LogEntryEventProgressChanged|shoal.LogEntryEventBlockerAdded|shoal.LogEntryEventBlockerRemoved|shoal.LogEntryEventBlockerCleared|shoal.LogEntryEventChildCreated|shoal.LogEntryEventChildRemoved|shoal.LogEntryEventAbsorbed|shoal.LogEntryEventAbsorbedSpace|shoal.LogEntryEventConverted|shoal.LogEntryEventJobEnded|shoal.LogEntryEventCommandRan|shoal.LogEntryEventNoMergeRuns|shoal.LogEntryEventCiCancelled

---@class shoal.LogEntryEventAbsorbed
---@field type "event"
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field absorb shoal.AbsorbEvent
---@field kind "absorbed"

---@class shoal.LogEntryEventAbsorbedSpace
---@field type "event"
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field absorb shoal.AbsorbEvent
---@field kind "absorbed_space"

---@class shoal.LogEntryEventAgentExited
---@field type "event"
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field agent shoal.AgentEvent
---@field kind "agent_exited"

---@class shoal.LogEntryEventAgentStarted
---@field type "event"
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field agent shoal.AgentEvent
---@field kind "agent_started"

---@class shoal.LogEntryEventAgentState
---@field type "event"
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field agent_state shoal.AgentStateEvent
---@field kind "agent_state"

---@class shoal.LogEntryEventAgentStopped
---@field type "event"
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field agent shoal.AgentEvent
---@field kind "agent_stopped"

---@class shoal.LogEntryEventAlertSent
---@field type "event"
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field alert shoal.AlertEvent
---@field kind "alert_sent"

---@class shoal.LogEntryEventApprovalDecided
---@field type "event"
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field approval shoal.ApprovalEvent
---@field kind "approval_decided"

---@class shoal.LogEntryEventApprovalRequested
---@field type "event"
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field approval shoal.ApprovalEvent
---@field kind "approval_requested"

---@class shoal.LogEntryEventBaseChanged
---@field type "event"
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field base_workspace? shoal.WorkspaceRef
---@field kind "base_changed"

---@class shoal.LogEntryEventBlockerAdded
---@field type "event"
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field blocker shoal.BlockerEvent
---@field kind "blocker_added"

---@class shoal.LogEntryEventBlockerCleared
---@field type "event"
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field blocker shoal.BlockerEvent
---@field kind "blocker_cleared"

---@class shoal.LogEntryEventBlockerRemoved
---@field type "event"
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field blocker shoal.BlockerEvent
---@field kind "blocker_removed"

---@class shoal.LogEntryEventBranchChanged
---@field type "event"
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field kind "branch_changed"

---@class shoal.LogEntryEventChildCreated
---@field type "event"
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field child shoal.SpaceRef
---@field kind "child_created"

---@class shoal.LogEntryEventChildRemoved
---@field type "event"
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field child shoal.SpaceRef
---@field kind "child_removed"

---@class shoal.LogEntryEventCiCancelled
---@field type "event"
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field cancel shoal.CiCancelEvent
---@field kind "ci_cancelled"

---@class shoal.LogEntryEventCommandRan
---@field type "event"
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field command shoal.CommandRanEvent
---@field kind "command_ran"

---@class shoal.LogEntryEventCompleted
---@field type "event"
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field kind "completed"

---@class shoal.LogEntryEventConverted
---@field type "event"
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field handoff? shoal.HandoffEvent
---@field kind "converted"

---@class shoal.LogEntryEventCreated
---@field type "event"
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field base_ref? string
---@field base_workspace? shoal.WorkspaceRef
---@field kind "created"
---@field parent? shoal.SpaceRef

---@class shoal.LogEntryEventDemoStarted
---@field type "event"
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field demo shoal.DemoEvent
---@field kind "demo_started"

---@class shoal.LogEntryEventDemoStopped
---@field type "event"
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field demo shoal.DemoEvent
---@field kind "demo_stopped"

---@class shoal.LogEntryEventGateDecided
---@field type "event"
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field gate shoal.GateEvent
---@field kind "gate_decided"

---@class shoal.LogEntryEventItemActivity
---@field type "event"
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field item_activity shoal.ItemActivityEvent
---@field kind "item_activity"

---@class shoal.LogEntryEventItemChanged
---@field type "event"
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field item shoal.ItemEvent
---@field kind "item_changed"

---@class shoal.LogEntryEventJobEnded
---@field type "event"
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field job shoal.JobEndedEvent
---@field kind "job_ended"

---@alias shoal.LogEntryEventKind "created"|"ready"|"setup_failed"|"completed"|"undone"|"removal_started"|"removed"|"retained"|"branch_changed"|"review_ready"|"review_cleared"|"base_changed"|"parent_changed"|"linked"|"unlinked"|"agent_state"|"item_changed"|"item_activity"|"demo_started"|"demo_stopped"|"simulator_acquired"|"simulator_released"|"renamed"|"restored"|"agent_started"|"agent_stopped"|"agent_exited"|"wake_failed"|"restore_failed"|"thread_opened"|"thread_posted"|"thread_forwarded"|"thread_resolved"|"approval_requested"|"approval_decided"|"gate_decided"|"alert_sent"|"outputs_reset"|"progress_changed"|"blocker_added"|"blocker_removed"|"blocker_cleared"|"child_created"|"child_removed"|"absorbed"|"absorbed_space"|"converted"|"job_ended"|"command_ran"|"no_merge_runs"|"ci_cancelled"

---@class shoal.LogEntryEventLinked
---@field type "event"
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field kind "linked"
---@field link shoal.LinkEvent

---@class shoal.LogEntryEventNoMergeRuns
---@field type "event"
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field kind "no_merge_runs"
---@field merge shoal.MergeEvent

---@class shoal.LogEntryEventOutputsReset
---@field type "event"
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field bytes string
---@field kind "outputs_reset"

---@class shoal.LogEntryEventParentChanged
---@field type "event"
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field kind "parent_changed"
---@field parent? shoal.SpaceRef

---@class shoal.LogEntryEventProgressChanged
---@field type "event"
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field kind "progress_changed"
---@field progress shoal.Progress

---@class shoal.LogEntryEventReady
---@field type "event"
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field kind "ready"

---@class shoal.LogEntryEventRemovalStarted
---@field type "event"
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field kind "removal_started"

---@class shoal.LogEntryEventRemoved
---@field type "event"
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field kind "removed"
---@field parent? shoal.SpaceRef

---@class shoal.LogEntryEventRenamed
---@field type "event"
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field kind "renamed"

---@class shoal.LogEntryEventRestoreFailed
---@field type "event"
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field agent shoal.AgentEvent
---@field kind "restore_failed"

---@class shoal.LogEntryEventRestored
---@field type "event"
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field kind "restored"

---@class shoal.LogEntryEventRetained
---@field type "event"
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field kind "retained"

---@class shoal.LogEntryEventReviewCleared
---@field type "event"
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field kind "review_cleared"
---@field review shoal.ReviewEvent

---@class shoal.LogEntryEventReviewReady
---@field type "event"
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field kind "review_ready"
---@field review shoal.ReviewEvent

---@class shoal.LogEntryEventSetupFailed
---@field type "event"
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field kind "setup_failed"

---@class shoal.LogEntryEventSimulatorAcquired
---@field type "event"
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field kind "simulator_acquired"
---@field simulator shoal.SimulatorEvent

---@class shoal.LogEntryEventSimulatorReleased
---@field type "event"
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field kind "simulator_released"
---@field simulator shoal.SimulatorEvent

---@class shoal.LogEntryEventThreadForwarded
---@field type "event"
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field kind "thread_forwarded"
---@field thread shoal.ThreadEvent

---@class shoal.LogEntryEventThreadOpened
---@field type "event"
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field kind "thread_opened"
---@field thread shoal.ThreadEvent

---@class shoal.LogEntryEventThreadPosted
---@field type "event"
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field kind "thread_posted"
---@field thread shoal.ThreadEvent

---@class shoal.LogEntryEventThreadResolved
---@field type "event"
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field kind "thread_resolved"
---@field thread shoal.ThreadEvent

---@class shoal.LogEntryEventUndone
---@field type "event"
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field kind "undone"

---@class shoal.LogEntryEventUnlinked
---@field type "event"
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field kind "unlinked"
---@field link shoal.LinkEvent

---@class shoal.LogEntryEventWakeFailed
---@field type "event"
---@field cause? shoal.EventCause
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field name shoal.SpaceName
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId
---@field worktree? shoal.EventWorktree
---@field kind "wake_failed"

---@class shoal.LogEntryFile
---@field type "file"
---@field created_at shoal.UnixTime
---@field file shoal.AttachedFile
---@field id string
---@field kind shoal.FileEventKind
---@field repository_id? shoal.RepositoryId
---@field space_id shoal.SpaceId

---@class shoal.LogEntryShoal
---@field type "shoal"
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field kind shoal.ShoalEventKind
---@field removed? shoal.SpaceName[]
---@field version? string

---@class shoal.LogEntryTurn
---@field type "turn"
---@field created_at shoal.UnixTime
---@field id string The change log entry of the usage of the turn's first response of its main agent.
---@field name shoal.SpaceName
---@field space_id shoal.SpaceId
---@field turn shoal.Turn

---@alias shoal.LogEntryType "file"|"shoal"|"turn"

---@class shoal.LookupError
---@field message string
---@field source string

---@class shoal.Machine
---@field id shoal.MemberId
---@field name string

---@alias shoal.MadeFor shoal.MadeForRef|shoal.MadeForPr

---@class shoal.MadeForPr
---@field pr string

---@class shoal.MadeForRef
---@field ref string

---@class shoal.Margin
---@field errors shoal.EstimateSource
---@field memory string In bytes.

---An alert as a request that acts on one it was shown names it: by its
---number, and its place in its machine's order, which a request sent
---before a hub gave the number again does not match.
---@class shoal.MarkedAlert
---@field id string
---@field seq string

---Whose memory a reading measured.
---@alias shoal.Measured "machine"|"work"

---@class shoal.Member
---@field availability? shoal.Classified
---@field capacity? shoal.Capacity
---@field connected boolean
---@field exclusive? shoal.Exclusive
---@field hub boolean
---@field id shoal.MemberId
---@field joined_at shoal.UnixTime
---@field last_seen? shoal.UnixTime
---@field name string
---@field number shoal.MemberNumber The number the hub gave it; 0 where only its ID is known.
---@field restarting_until? shoal.UnixTime
---@field speeds? table<string, integer>
---@field unreported? shoal.Unreported
---@field version? string

---@alias shoal.MemberId string

---@alias shoal.MemberNumber integer

---A page of what one or more selectors name: each entity once, by kind,
---then by owner, then newest first.
---@class shoal.Members
---@field members shoal.Resolved[]
---@field next? shoal.Selector The member after which the next page starts; none on the last.
---@field partial? string[] Each source that listed only its newest members, whose older members the set may lack.
---@field total integer How many the selectors name in all.

---@class shoal.MemoryLevel
---@field stall_percent integer
---@field used_percent integer

---The entities one `[[selector]]` in a text names, as they stood when the
---text was written. A set keeps its members of that moment.
---@class shoal.Mention
---@field entities? shoal.Mentioned[] The entities it named, at most [`MAX_MEMBERS`].
---@field selector shoal.Query What it names: in full as Shoal keeps it, and in the reader's own numbering as a reader receives it. A current entity, such as `.`, is the entity it was.
---@field total integer How many entities it named in all.
---@field written string The key between the brackets that the text holds: the selector as its writer wrote it, or, in an alert that quotes posts, the whole selector, followed by `~2`, `~3` and so on for each other snapshot by that selector.

---One entity a reference names.
---@class shoal.Mentioned
---@field kind shoal.Kind
---@field name? string
---@field numbers? shoal.Selector[] The selector each space that numbered the thread when the text was written gives it, for a thread.
---@field selector shoal.Selector
---@field state? string Its state when the text was written, in words, such as `working` or `open`.
---@field url? string

---@class shoal.MergeEvent
---@field commit shoal.CommitId
---@field pr? string

---@alias shoal.MergeMethod "merge"|"rebase"|"squash"

---@class shoal.MergePush
---@field reference string
---@field remote string

---A merge decision covers the branch at one commit, whether it pushes the
---default branch afterwards and what else that push publishes, and the
---sensitive files it warned about; later commits or another warning need a
---new one.
---@class shoal.MergeSpecification
---@field branch shoal.BranchName
---@field changed_on_both_sides? string[]
---@field head shoal.CommitId
---@field message? string
---@field method shoal.MergeMethod
---@field push? shoal.MergePush
---@field unpushed? shoal.CommitId The default branch's commit when the push publishes commits of it besides the merge's, so other local commits need another decision; none otherwise, so a sync of the default branch needs none.

---@alias shoal.MilestoneChange shoal.MilestoneChange1|shoal.MilestoneChangeSet

---@alias shoal.MilestoneChange1 "clear"

---@class shoal.MilestoneChangeSet
---@field set string

---A reading admission needs and could not take.
---@alias shoal.MissingReading "memory"|"work_memory"|"cpu"

---@class shoal.MissingSpace
---@field error string
---@field space shoal.SpaceSelector

---@class shoal.Mode
---@field branch boolean
---@field label? string
---@field name string
---@field repository boolean
---@field weight shoal.Weight
---@field worktree boolean

---@class shoal.MoreFiles
---@field added string
---@field files integer
---@field removed string

---@alias shoal.MovePhase "waiting"|"packing"|"delivering"|"settling"|"delivered"

---A memory pressure level past normal that macOS reports.
---@alias shoal.NativePressure "warning"|"critical"

---@class shoal.NewCodeRef
---@field contents? string
---@field lines? shoal.Lines
---@field path string A file or directory, by absolute path, in the worktree of a space the caller's scope reaches, which the reference names.

---A file to attach, by absolute path.
---@class shoal.NewFile
---@field path string
---@field title? string

---@class shoal.NewIssue
---@field assignees string[]
---@field attachments shoal.Attachment[]
---@field body string
---@field labels string[]
---@field milestone? string
---@field title string

---`exclusive` asks for a setting explicitly; without it, a new label is
---exclusive only where its forge derives that from the name.
---@class shoal.NewLabel
---@field color shoal.LabelColor
---@field description string
---@field exclusive? boolean
---@field name string

---@class shoal.NewPull
---@field assignees string[]
---@field attachments shoal.Attachment[]
---@field base shoal.BranchName
---@field body string
---@field draft boolean
---@field head shoal.BranchName
---@field head_repository? string
---@field labels string[]
---@field milestone? string
---@field reviewers string[]
---@field title string

---A step of a space's plan.
---@class shoal.NewStep
---@field name string
---@field state shoal.StepState

---What a post offers the other side to answer.
---@alias shoal.Offer shoal.OfferSurface|shoal.OfferChoices

---@class shoal.OfferChoices
---@field choices string[]
---@field kind "choices"
---@field reason? string
---@field recommend? string

---@alias shoal.OfferKind "surface"|"choices"

---@class shoal.OfferSurface
---@field kind "surface"
---@field surface shoal.Surface

---@class shoal.OomBackoff
---@field kills integer
---@field until? shoal.UnixTime

---@class shoal.OpenItem
---@field blocks shoal.SpaceId[]
---@field item shoal.Item
---@field queued shoal.QueuedLaunch[]
---@field repository_id shoal.RepositoryId
---@field spaces shoal.LinkingSpace[]

---The levels memory must read below for admission to open: memory in
---use, some task's stall over the last minute and every task's over the
---last ten seconds.
---@class shoal.OpenLevels
---@field full_stall_percent integer
---@field stall_percent integer
---@field used_percent integer

---@alias shoal.Opening "deny"|"propose"|"gate"|"direct"

---@class shoal.Origin
---@field data? table<string, string>
---@field group? string
---@field host shoal.HostName
---@field instance? string What tells the place apart from a later one under the same ID, for a host that reuses IDs.
---@field nested? shoal.Origin
---@field owned? boolean
---@field place? string

---@alias shoal.OtherRepositories "deny"|"propose"|"gate"|"direct"

---How a resolve settles a thread.
---@alias shoal.Outcome "answered"|"done"|"fixed"|"false_positive"|"wont_fix"|"deferred"|"duplicate"|"withdrawn"

---@alias shoal.OutcomeKind "answered"|"done"|"fixed"|"false-positive"|"wont-fix"|"deferred"|"duplicate"|"withdrawn"|"closed"|"dismissed"

---@class shoal.OwnedItem
---@field role shoal.ItemRole
---@field url shoal.ItemRef

---@class shoal.PartyNumber
---@field item integer
---@field selector string
---@field space_id shoal.SpaceId
---@field space_number shoal.SpaceNumber

---A share in percent, as a reading gives it.
---@alias shoal.Percent number

---@class shoal.Permission
---@field from shoal.PermissionSource
---@field value shoal.Opening

---@class shoal.Permission2
---@field from shoal.PermissionSource
---@field value shoal.OtherRepositories

---@class shoal.Permission3
---@field from shoal.PermissionSource
---@field value shoal.Pushes

---@class shoal.Permission4
---@field from shoal.PermissionSource
---@field value shoal.Acting

---@class shoal.Permission5
---@field from shoal.PermissionSource
---@field value shoal.Allowed

---@class shoal.Permission6
---@field from shoal.PermissionSource
---@field value shoal.ToolCalls

---What `--permission` assignments change in the permissions an agent was
---given: each key `set` names takes its value, each `KEY=mode` in `dropped`
---loses the one it was given, and the rest keep theirs.
---@class shoal.PermissionChange
---@field dropped? shoal.PermissionKey[]
---@field set? shoal.PermissionsConfig

---@alias shoal.PermissionKey "issue_open"|"pr_open"|"issue_other_repositories"|"merge"|"push"|"api_writes"|"daemon"|"admin"|"skip_queue"|"user_holds"|"notifications"|"decide"|"ci_approve"|"pr_review"|"triggers"|"skills"|"labels"|"read_any_space"|"control_any_space"|"agent_tool_calls"|"read_store"

---@alias shoal.PermissionSource "mode"|"given"|"parent"

---@class shoal.Permissions
---@field admin shoal.Permission4
---@field agent_tool_calls shoal.Permission6
---@field api_writes shoal.Permission4
---@field ci_approve shoal.Permission4
---@field control_any_space shoal.Permission4
---@field daemon shoal.Permission4
---@field decide shoal.Permission5
---@field issue_open shoal.Permission
---@field issue_other_repositories shoal.Permission2
---@field labels shoal.Permission4
---@field merge shoal.Permission
---@field notifications shoal.Permission5
---@field pr_open shoal.Permission
---@field pr_review shoal.Permission4
---@field push shoal.Permission3
---@field read_any_space shoal.Permission4
---@field read_store shoal.Permission4
---@field skills shoal.Permission4
---@field skip_queue shoal.Permission4
---@field triggers shoal.Permission4
---@field user_holds shoal.Permission4

---@class shoal.PermissionsConfig
---@field admin? shoal.Acting
---@field agent_tool_calls? shoal.ToolCalls
---@field api_writes? shoal.Acting
---@field ci_approve? shoal.Acting
---@field control_any_space? shoal.Acting
---@field daemon? shoal.Acting
---@field decide? shoal.Allowed
---@field issue_open? shoal.Opening
---@field issue_other_repositories? shoal.OtherRepositories
---@field labels? shoal.Acting
---@field merge? shoal.Opening
---@field notifications? shoal.Allowed
---@field pr_open? shoal.Opening
---@field pr_review? shoal.Acting
---@field push? shoal.Pushes
---@field read_any_space? shoal.Acting
---@field read_store? shoal.Acting
---@field skills? shoal.Acting
---@field skip_queue? shoal.Acting
---@field triggers? shoal.Acting
---@field user_holds? shoal.Acting

---@class shoal.PortReservation
---@field env_var string
---@field name string
---@field port integer
---@field reason? string
---@field workspace_id shoal.SpaceId

---@class shoal.PortSpecification
---@field env string
---@field on_conflict shoal.ConflictPolicy
---@field preferred? integer
---@field range integer[] Automatic range as `[start, end]`.

---@class shoal.Post
---@field alert? shoal.MarkedAlert
---@field amended_at? shoal.UnixTime When its writer last replaced its text.
---@field answer? shoal.Answer
---@field created_at shoal.UnixTime
---@field edits? shoal.EditDiff[]
---@field files? shoal.SentFile[]
---@field forwarded_to? shoal.Holder
---@field id string
---@field in_chat? boolean
---@field invited? shoal.Holder[] The parties it brought into the thread as participants, its text the note that says why.
---@field number integer Its number in the thread, from 1, which `post3` selects.
---@field reactions? shoal.PostReaction[] The parties' reactions, in the order they gave them.
---@field references? shoal.Reference[] The entities its text names and the places in code it points at.
---@field sender shoal.Sender
---@field side? shoal.Side The side it came from; none for a participant's post, from a space on neither side, which leaves whose turn it is as it was.
---@field space? shoal.ThreadSpace
---@field text string
---@field ui? shoal.Surface

---The reaction `reaction` that the party `by` gave a post.
---@class shoal.PostReaction
---@field by shoal.Holder
---@field reaction shoal.ReactionName

---@class shoal.PrStatus
---@field checks shoal.CheckResult[]
---@field errors? string[]
---@field merge_conflicts? boolean
---@field review? shoal.ReviewState2
---@field state? shoal.ItemState
---@field url shoal.ItemRef
---@field waiting_runs? shoal.WaitingRun[]

---@class shoal.PrSummary
---@field base shoal.BranchName
---@field draft boolean
---@field head shoal.BranchName
---@field head_commit? shoal.CommitId The commit its head branch points to, where the listing reports it.

---The least admission counted a run at while it ran by a prediction, and
---how many earlier runs that prediction read.
---@class shoal.Predicted
---@field from integer
---@field least string

---@alias shoal.PreparationWait shoal.PreparationWaitBlockers|shoal.PreparationWaitBase|shoal.PreparationWaitCopy|shoal.PreparationWaitDisk|shoal.PreparationWaitStopped

---@class shoal.PreparationWaitBase
---@field for "base"
---@field space string

---@class shoal.PreparationWaitBlockers
---@field blocked_by string[]
---@field for "blockers"

---@class shoal.PreparationWaitCopy
---@field for "copy"
---@field space string

---@class shoal.PreparationWaitDisk
---@field for "disk"

---@alias shoal.PreparationWaitFor "blockers"|"base"|"copy"|"disk"|"stopped"

---@class shoal.PreparationWaitStopped
---@field for "stopped"

---A chat is ready unless a move carries it.
---@alias shoal.Presence shoal.PresencePreparing|shoal.PresenceReady|shoal.PresenceStopping|shoal.PresenceUpdating|shoal.PresenceReconciling|shoal.PresenceRestoring|shoal.PresenceRemoving|shoal.PresenceFailed|shoal.PresenceMoving

---@class shoal.PresenceFailed
---@field state "failed"

---@class shoal.PresenceMoving
---@field phase shoal.MovePhase
---@field state "moving"

---@class shoal.PresencePreparing
---@field state "preparing"

---@class shoal.PresenceReady
---@field state "ready"

---@class shoal.PresenceReconciling
---@field state "reconciling"

---@class shoal.PresenceRemoving
---@field state "removing"

---@class shoal.PresenceRestoring
---@field state "restoring"

---@alias shoal.PresenceState "preparing"|"ready"|"stopping"|"updating"|"reconciling"|"restoring"|"removing"|"failed"|"moving"

---@class shoal.PresenceStopping
---@field state "stopping"

---@class shoal.PresenceUpdating
---@field state "updating"

---@alias shoal.Preset "server"|"web"|"simulator"

---The reading that passed its stop level and made load protection stop
---work.
---@alias shoal.PressureReading shoal.PressureReadingInUse|shoal.PressureReadingFullStall|shoal.PressureReadingCriticalLevel

---@class shoal.PressureReadingCriticalLevel
---@field signal "critical_level"

---@class shoal.PressureReadingFullStall
---@field of shoal.Measured
---@field signal "full_stall"
---@field threshold integer
---@field value shoal.Percent

---@class shoal.PressureReadingInUse
---@field of shoal.Measured
---@field signal "in_use"
---@field threshold integer
---@field value shoal.Percent

---@alias shoal.PressureReadingSignal "in_use"|"full_stall"|"critical_level"

---@alias shoal.Priority integer

---@class shoal.Profile
---@field approval_lifetime shoal.Lifetime
---@field device string
---@field requires_approval boolean
---@field runtime string Empty selects the latest available compatible iOS runtime.

---@class shoal.Progress
---@field blockers? shoal.RecordedBlocker[]
---@field current? shoal.StepNumber
---@field status? string
---@field steps shoal.Step[]
---@field updated_at shoal.UnixTime

---@alias shoal.ProgressAddBlockerResult shoal.Progress|nil

---@alias shoal.ProgressRemoveBlockerResult shoal.Progress|nil

---@alias shoal.ProgressSetStatusResult shoal.Progress|nil

---@alias shoal.ProgressSetStepsResult shoal.Progress|nil

---@alias shoal.ProgressShowResult shoal.Progress|nil

---@class shoal.ProposedAt
---@field branch? shoal.BranchName
---@field commit shoal.CommitId

---@alias shoal.ProposedLabelChange shoal.ProposedLabelChangeCreate|shoal.ProposedLabelChangeEdit2|shoal.ProposedLabelChangeDelete

---@class shoal.ProposedLabelChangeCreate
---@field create shoal.NewLabel

---@class shoal.ProposedLabelChangeDelete
---@field delete shoal.DeletionPlan

---@class shoal.ProposedLabelChangeEdit
---@field current shoal.Identified
---@field edit shoal.LabelEdit

---@class shoal.ProposedLabelChangeEdit2
---@field edit shoal.ProposedLabelChangeEdit

---@class shoal.Protection
---@field between_turns? boolean
---@field cause shoal.EndCause

---@class shoal.ProxyRetry
---@field attempt integer The attempt that failed, from 1.
---@field failure shoal.TurnFailure
---@field next_at shoal.UnixTime

---@class shoal.PullSpecification
---@field agent? shoal.Agent
---@field branch shoal.BranchName The workspace's branch the PR comes from, which a rename outdates, since its remote may publish it under another name.
---@field commit shoal.CommitId
---@field follow_up? shoal.Edit
---@field pull shoal.NewPull Boxed, so a PR proposal stays near the size of the other requests.
---@field push? shoal.PushSpecification

---A push of one ref that the `push` permission held back, which approval
---runs as recorded: the commit, not whatever the branch has by then.
---@class shoal.PushSpecification
---@field agent? shoal.Agent
---@field commit? shoal.CommitId
---@field destination string
---@field remote string
---@field replaces? string For a forced push or a deletion, the commit the remote ref had when it was requested, which it must still have, or empty when the ref must not exist; a push without one only fast-forwards.
---@field source? shoal.BranchName The workspace's branch the push publishes, when it publishes the branch the workspace had at the request, which a change of that branch then outdates.
---@field url? string The one push URL of `remote` the push goes to, when the remote has several and Git pushed to each on its own; none pushes wherever the remote does.

---@alias shoal.Pushes "deny"|"propose"|"gate"|"direct"

---@alias shoal.Query string

---@alias shoal.Question "read"|"control"

---@class shoal.QueueEntry
---@field agent shoal.Agent
---@field blockers? string[] What still blocks a waiting launch: workspace and queued launch names, issue URLs, `its setup` and `the hub's pool`.
---@field command? string
---@field created_at shoal.UnixTime
---@field error? string
---@field estimate? shoal.Estimate
---@field execution? shoal.ExecutionId
---@field id shoal.QueueEntryId
---@field issue_title? string
---@field job? shoal.QueuedJob
---@field kind shoal.QueueKind
---@field mode? string
---@field name shoal.SpaceName
---@field narrowing? shoal.PermissionsConfig
---@field position? integer 1-based; `None` once starting.
---@field queued_by? shoal.SpaceId
---@field rank? shoal.QueueRank
---@field repository_id? shoal.RepositoryId
---@field space_id? shoal.SpaceId The space a launch starts its agent in, or a restore's own; none for a chat's launch its caller records once admitted, and a CI job's.
---@field state shoal.QueueState
---@field wait? shoal.EntryWait What a waiting entry waits for; none once it starts or fails.

---@alias shoal.QueueEntryId string

---@alias shoal.QueueKind "launch"|"restore"|"job"|"command"|"seed_build"

---@class shoal.QueueRank
---@field last? shoal.Last
---@field priority shoal.Priority
---@field priority_from? shoal.InheritedRank
---@field shared_areas? shoal.SharedArea[]
---@field tier shoal.Tier
---@field tier_from? shoal.InheritedRank

---@alias shoal.QueueState "queued"|"starting"|"failed"

---@class shoal.Queued
---@field expires_at shoal.UnixTime
---@field last_seen? shoal.UnixTime
---@field machine shoal.MemberId
---@field name string

---@class shoal.QueuedJob
---@field default_branch? boolean
---@field job shoal.WaitingJob
---@field lower_bound? string The bytes a run of the job needs at least, as protection stopping its earlier attempt on a machine of the hub showed. Every machine's estimate of it starts from this lower bound.
---@field run shoal.JobRun
---@field space_ids? shoal.SpaceId[] The spaces its run is for: those that link the run's PR, workspaces first, or the workspace that owns the branch it ran on.

---@class shoal.QueuedLaunch
---@field blockers string[]
---@field entry shoal.QueueEntryId
---@field held_by? shoal.HeldBy

---@class shoal.ReachedSpace
---@field id shoal.SpaceId
---@field name shoal.SpaceName
---@field number shoal.SpaceNumber
---@field wakes? boolean Whether the alert starts the turn of the space's agent, rather than waiting for its next activity.
---@field worktree boolean

---@alias shoal.ReactionName "+1"|"-1"|"laugh"|"hooray"|"confused"|"heart"|"rocket"|"eyes"

---Whom an alert goes to.
---@alias shoal.Recipients shoal.RecipientsUp|shoal.RecipientsSpace|shoal.RecipientsSpaces

---@alias shoal.RecipientsKind "up"|"space"|"spaces"

---@class shoal.RecipientsSpace
---@field kind "space"
---@field space shoal.SpaceSelector

---@class shoal.RecipientsSpaces
---@field kind "spaces"
---@field spaces shoal.SpaceSelector[]

---@class shoal.RecipientsUp
---@field kind "up"

---What names a record among those of its kind. The ID is opaque: compare
---it, never parse it.
---@class shoal.RecordKey
---@field id string
---@field kind shoal.RecordKind

---@alias shoal.RecordKind "repository"|"space"|"link"|"sessions"|"thread"|"approval"|"alert"|"log_entry"|"open_items"|"open_item"

---@class shoal.RecordedBlocker
---@field kind shoal.BlockerKind
---@field lookup_failed? string
---@field name string
---@field reason string
---@field target string

---@class shoal.RefWorktree
---@field branch? shoal.BranchName

---@alias shoal.Reference shoal.ReferenceEntities|shoal.ReferenceCode

---@class shoal.ReferenceCode
---@field target "code"
---@field commit? shoal.CommitId
---@field id string
---@field latest shoal.CodeAt
---@field original shoal.CodeAt
---@field snippet? string
---@field space shoal.ThreadSpace
---@field state shoal.CodeState

---@class shoal.ReferenceEntities
---@field target "entities"
---@field entities? shoal.Mentioned[] The entities it named, at most [`MAX_MEMBERS`].
---@field selector shoal.Query What it names: in full as Shoal keeps it, and in the reader's own numbering as a reader receives it. A current entity, such as `.`, is the entity it was.
---@field total integer How many entities it named in all.
---@field written string The key between the brackets that the text holds: the selector as its writer wrote it, or, in an alert that quotes posts, the whole selector, followed by `~2`, `~3` and so on for each other snapshot by that selector.

---@alias shoal.ReferenceTarget "entities"|"code"

---@class shoal.RefusedSpace
---@field error string
---@field id shoal.SpaceId
---@field name shoal.SpaceName
---@field number shoal.SpaceNumber
---@field worktree boolean

---@class shoal.Registered
---@field agents? string[]
---@field default_agent? string
---@field demand? shoal.Demand
---@field modes? shoal.Mode[]
---@field origin string
---@field seed_delay? shoal.SeedDelay How long until its seed holds the default branch's tip under the current settings; none where it keeps no seed or cannot tell.

---@class shoal.Registration
---@field error? string
---@field url shoal.ItemRef
---@field workers? shoal.Worker[]

---@class shoal.Registration2
---@field error? string
---@field head? shoal.CommitId
---@field merged_head? shoal.CommitId
---@field urls? shoal.ItemRef[]

---@alias shoal.Relation "assigned"|"opened"|"related"

---A session an agent of a space reported. Sessions its hooks never
---reported, such as those before a `/clear`, stay unknown.
---@class shoal.ReportedSession
---@field agent shoal.Agent
---@field continued_from? shoal.HandedOverSession
---@field current boolean
---@field execution? shoal.ExecutionId
---@field session shoal.AgentSessionId

---@class shoal.ReportedSessions
---@field sessions shoal.ReportedSession[]
---@field space_id shoal.SpaceId

---@class shoal.ReportedStatus
---@field machine shoal.Member
---@field pooled? boolean
---@field space shoal.Listed

---@class shoal.Repository
---@field contribution? boolean
---@field id shoal.RepositoryId
---@field last_used string Monotonic usage counter; higher means more recently used.
---@field name? string
---@field number shoal.RepositoryNumber
---@field path string
---@field shared_url? string
---@field source string
---@field workspaces_dir string `<root_dir>/<name>`: parent of this repository's workspaces and of its URL clone. Reserved at registration and moved only into a new `root_dir`.

---@alias shoal.RepositoryId string

---@class shoal.RepositoryItems
---@field error? string
---@field read_at? shoal.UnixTime
---@field repository_id shoal.RepositoryId

---@alias shoal.RepositoryNumber integer

---A repository as every machine tells it: by its origin, never by the ID
---each machine gives it, with the name its machine shows.
---@class shoal.RepositoryOrigin
---@field name string
---@field origin? string The key [`crate::repository::url_key`] gives its origin remote's URL, which `shoal move` matches repositories by; none for a checkout without one.
---@field url? string The URL its origin remote is fetched from, which a machine without the repository clones.

---@class shoal.RepositoryView
---@field id shoal.RepositoryId
---@field path string

---@alias shoal.Resolution shoal.ResolutionAnswered|shoal.ResolutionDone|shoal.ResolutionFixed|shoal.ResolutionFalsePositive|shoal.ResolutionWontFix|shoal.ResolutionDeferred|shoal.ResolutionDuplicate|shoal.ResolutionWithdrawn|shoal.ResolutionClosed|shoal.ResolutionDismissed

---@class shoal.ResolutionAnswered
---@field by shoal.Sender
---@field by_space? shoal.SpaceId
---@field resolved_at shoal.UnixTime
---@field outcome "answered"

---@class shoal.ResolutionClosed
---@field by shoal.Sender
---@field by_space? shoal.SpaceId
---@field resolved_at shoal.UnixTime
---@field cause shoal.CloseCause
---@field outcome "closed"

---@class shoal.ResolutionDeferred
---@field by shoal.Sender
---@field by_space? shoal.SpaceId
---@field resolved_at shoal.UnixTime
---@field issue string
---@field outcome "deferred"

---@class shoal.ResolutionDismissed
---@field by shoal.Sender
---@field by_space? shoal.SpaceId
---@field resolved_at shoal.UnixTime
---@field login string
---@field outcome "dismissed"

---@class shoal.ResolutionDone
---@field by shoal.Sender
---@field by_space? shoal.SpaceId
---@field resolved_at shoal.UnixTime
---@field outcome "done"

---@class shoal.ResolutionDuplicate
---@field by shoal.Sender
---@field by_space? shoal.SpaceId
---@field resolved_at shoal.UnixTime
---@field of shoal.ItemNumber
---@field outcome "duplicate"

---@class shoal.ResolutionFalsePositive
---@field by shoal.Sender
---@field by_space? shoal.SpaceId
---@field resolved_at shoal.UnixTime
---@field outcome "false-positive"
---@field reason string

---@class shoal.ResolutionFixed
---@field by shoal.Sender
---@field by_space? shoal.SpaceId
---@field resolved_at shoal.UnixTime
---@field outcome "fixed"

---@alias shoal.ResolutionOutcome "answered"|"done"|"fixed"|"false-positive"|"wont-fix"|"deferred"|"duplicate"|"withdrawn"|"closed"|"dismissed"

---@class shoal.ResolutionWithdrawn
---@field by shoal.Sender
---@field by_space? shoal.SpaceId
---@field resolved_at shoal.UnixTime
---@field outcome "withdrawn"
---@field reason? string

---@class shoal.ResolutionWontFix
---@field by shoal.Sender
---@field by_space? shoal.SpaceId
---@field resolved_at shoal.UnixTime
---@field outcome "wont-fix"
---@field reason string

---@class shoal.Resolved
---@field entity shoal.Entity
---@field selector shoal.Selector

---@class shoal.ResourceConfig
---@field approval_lifetime shoal.Lifetime
---@field capacity integer
---@field kind shoal.ResourceKind
---@field reason? string
---@field repo? string
---@field requires_approval boolean

---@alias shoal.ResourceKind "semaphore"|"rwlock"|"repo"

---@class shoal.ResourceLease
---@field acquirer shoal.Acquirer
---@field created_at shoal.UnixTime
---@field id string
---@field mode shoal.LockMode
---@field name string
---@field pool string
---@field reason? string
---@field repository? shoal.RepositoryView
---@field resource string
---@field scope shoal.Scope
---@field workspace_id shoal.SpaceId

---@class shoal.ResourceSpecification
---@field definition shoal.Definition
---@field member string
---@field mode shoal.LockMode
---@field repository? shoal.RepositoryView

---@alias shoal.Resumable "saved"|"done"|"failed_launch"

---@class shoal.ReviewEvent
---@field kind? shoal.ItemKind
---@field url? string

---@class shoal.ReviewMark
---@field created_at shoal.UnixTime
---@field kind? shoal.ItemKind
---@field url? shoal.ItemRef
---@field warnings? string[] Never stored.

---@alias shoal.ReviewState "pending"|"finished"|"cancelled"

---@alias shoal.ReviewState2 "none"|"commented"|"approved"|"changes_requested"

---@class shoal.ReviewStatus
---@field id string
---@field number integer
---@field reviewer? shoal.ThreadSpace
---@field state shoal.ReviewState
---@field status string
---@field unresolved integer

---@alias shoal.RunEnd "finished"|"stopped"

---@class shoal.RunningAgent
---@field agent? shoal.Agent `None` for an execution whose wrapper is gone, which may have run an agent.
---@field execution shoal.ExecutionId
---@field interrupted? boolean
---@field origin? shoal.Origin
---@field restarted_from? shoal.ExecutionId[] The executions it ran as before restarts started it in new wrappers, while this daemon runs.
---@field restorable boolean
---@field space_id shoal.SpaceId
---@field state? shoal.AgentState The turn state the agent reported last; unknown after a daemon restart until it reports again.
---@field stopped? shoal.Protection

---@alias shoal.Scope string

---A secret grant covers the configured source; changing the value or the
---tools it serves needs a new decision.
---@class shoal.SecretSpecification
---@field tools string[]
---@field value shoal.Value

---How long until a machine's seed of a repository holds the default
---branch's tip under the current settings, in whole seconds: zero for a
---current seed.
---@alias shoal.SeedDelay string

---@alias shoal.Selector string

---@alias shoal.Sender "user"|"space"|"shoal"

---@class shoal.Sent
---@field alerts? string[]
---@field missing? shoal.MissingSpace[] Members of a set that no machine has any more, as a removal since the set resolved leaves them.
---@field now shoal.ReachedSpace[]
---@field on_start shoal.ReachedSpace[]
---@field passed_up? boolean
---@field refused? shoal.RefusedSpace[]
---@field user? boolean
---@field without_agent? shoal.ReachedSpace[]

---@alias shoal.SentFile shoal.SentFilePath|shoal.SentFileMachine

---@class shoal.SentFileMachine
---@field id string
---@field name string
---@field space shoal.SpaceId
---@field title? string
---@field machine string

---@class shoal.SentFilePath
---@field id string
---@field name string
---@field space shoal.SpaceId
---@field title? string
---@field path string

---@alias shoal.ServiceLimit "rate_limited"|"exhausted"

---@class shoal.SessionCopy
---@field agent shoal.Agent
---@field file string
---@field integration shoal.IntegrationKind
---@field session shoal.AgentSessionId
---@field transcript? boolean

---@class shoal.SessionEnd
---@field reached shoal.SignalTarget
---@field signal shoal.EndingSignal

---An outcome a finding's holder proposed, and the post whose surface asks
---the reviewer to agree to it.
---@alias shoal.Settling shoal.SettlingFalsePositive|shoal.SettlingWontFix|shoal.SettlingDeferred|shoal.SettlingWithdrawn

---@class shoal.SettlingDeferred
---@field post string
---@field issue string
---@field outcome "deferred"

---@class shoal.SettlingFalsePositive
---@field post string
---@field outcome "false-positive"
---@field reason string

---@alias shoal.SettlingOutcome "false-positive"|"wont-fix"|"deferred"|"withdrawn"

---@class shoal.SettlingWithdrawn
---@field post string
---@field outcome "withdrawn"
---@field reason? string

---@class shoal.SettlingWontFix
---@field post string
---@field outcome "wont-fix"
---@field reason string

---@alias shoal.Severity "blocker"|"should-fix"|"nit"

---An area a launch shares. Each of `spaces` is a space's number, or its
---name when it has none.
---@class shoal.SharedArea
---@field area string
---@field spaces string[]

---@class shoal.ShoalEvent
---@field created_at shoal.UnixTime
---@field error? string
---@field id string
---@field kind shoal.ShoalEventKind
---@field removed? shoal.SpaceName[]
---@field version? string

---@alias shoal.ShoalEventKind "daemon_started"|"daemon_stopped"|"daemon_restarted"|"config_reloaded"|"cleanup_ran"

---@alias shoal.Side "opener"|"holder"

---@alias shoal.SignalTarget "wrapper"|"agent"

---@class shoal.Simulator
---@field acquirer shoal.Acquirer
---@field device string
---@field error? string
---@field id string
---@field installed_apps? integer
---@field last_used shoal.UnixTime
---@field last_workspace_id? shoal.SpaceId
---@field lease_name? string
---@field reason? string
---@field runtime string
---@field state shoal.SimulatorState
---@field udid? string
---@field workspace_id? shoal.SpaceId

---@class shoal.SimulatorEvent
---@field device string
---@field name string
---@field runtime string
---@field udid? string

---@class shoal.SimulatorSpecification
---@field clean boolean
---@field profile shoal.Profile

---@alias shoal.SimulatorState "creating"|"booting"|"leased"|"idle"|"failed"

---@alias shoal.Sleep "turn"|"permanent"|"manual"

---How a space's agent sleeps. A sleeping agent may also take a timer,
---which replaces its timer and sends its message when due.
---@alias shoal.SleepMode shoal.SleepModeTurn|shoal.SleepModePermanent|shoal.SleepModeManual|shoal.SleepModeAwake

---@class shoal.SleepModeAwake
---@field kind "awake"

---@alias shoal.SleepModeKind "turn"|"permanent"|"manual"|"awake"

---@class shoal.SleepModeManual
---@field interrupt? boolean
---@field kind "manual"
---@field timer? shoal.WakeTimer

---@class shoal.SleepModePermanent
---@field kind "permanent"
---@field timer? shoal.WakeTimer

---@class shoal.SleepModeTurn
---@field kind "turn"
---@field timer? shoal.WakeTimer

---@class shoal.Slept
---@field idle_wake_minutes? string
---@field number shoal.SpaceNumber
---@field sleep? shoal.Sleep
---@field space shoal.SpaceName
---@field wake_at? shoal.UnixTime

---@alias shoal.SnapshotState "open"|"closed"|"merged"|"waiting"|"running"|"failed"|"finished"|"cancelled"

---@alias shoal.Source shoal.Source1|shoal.SourceConfig

---@alias shoal.Source1 "state"|"record"|"forge"

---@class shoal.SourceConfig
---@field config shoal.ConfigLayer

---A space's JSON gives `repository_id` and its worktree's fields beside its
---own.
---@alias shoal.Space shoal.SpaceWithWorktree|shoal.SpaceBare

---A space's JSON gives `repository_id` and its worktree's fields beside its
---own.
---@alias shoal.Space2 shoal.Space2Branch|shoal.Space2At

---@class shoal.Space2At
---@field accesses? shoal.WorktreeAccess[]
---@field agent? shoal.Agent Its agent: the one its execution runs, else the one it saved last, else the one its queued launch starts; none once its saved sessions were discarded.
---@field agent_state? shoal.AgentStatus
---@field asleep? shoal.Asleep
---@field children? shoal.SpaceRef[]
---@field completion? shoal.Completion
---@field coordinator_state? shoal.AgentState In a list, the turn state its coordinator's agent reports while no agent of its own has started here, so that agent does its work.
---@field disposable boolean
---@field hidden? boolean
---@field holds? shoal.SpaceHold[]
---@field id shoal.SpaceId
---@field job? shoal.QueuedJob The CI job the runner runs in it, where a list or status shows it.
---@field labels? string[]
---@field links shoal.SpaceLinks
---@field mode? string
---@field name shoal.SpaceName
---@field narrowing? shoal.PermissionsConfig
---@field number shoal.SpaceNumber Unique among the spaces that exist; freed when it goes.
---@field parent? shoal.SpaceRef
---@field progress? shoal.Progress
---@field restart? shoal.AgentRestart
---@field review? shoal.ReviewMark[]
---@field sleep? shoal.Sleep
---@field space_state shoal.SpaceState The worktree's own state is its `state` field.
---@field started_at shoal.UnixTime
---@field tmp_dir? string
---@field usage? shoal.WorkspaceUsage What its processes used at the latest usage sample, where a list or status shows it: in a workspace, or in a CI job's task space.
---@field wake_at? shoal.UnixTime
---@field workdir shoal.Workdir
---@field base_worktree? shoal.WrittenWorktree The worktree whose branch this one builds on.
---@field builds_on? string
---@field checkout shoal.Checkout
---@field copied_from? shoal.CopiedFrom
---@field error? string
---@field latest_review? shoal.ReviewStatus
---@field path string
---@field preparation_waits? shoal.PreparationWait
---@field repository_id shoal.RepositoryId
---@field setup_skipped boolean
---@field stacked_worktrees? shoal.WrittenWorktree[] The worktrees that build on this one's branch.
---@field state shoal.WorkspaceState
---@field worktree_id shoal.WorktreeId
---@field worktree_number shoal.WorktreeNumber
---@field at shoal.StartingCommit

---@class shoal.Space2Branch
---@field accesses? shoal.WorktreeAccess[]
---@field agent? shoal.Agent Its agent: the one its execution runs, else the one it saved last, else the one its queued launch starts; none once its saved sessions were discarded.
---@field agent_state? shoal.AgentStatus
---@field asleep? shoal.Asleep
---@field children? shoal.SpaceRef[]
---@field completion? shoal.Completion
---@field coordinator_state? shoal.AgentState In a list, the turn state its coordinator's agent reports while no agent of its own has started here, so that agent does its work.
---@field disposable boolean
---@field hidden? boolean
---@field holds? shoal.SpaceHold[]
---@field id shoal.SpaceId
---@field job? shoal.QueuedJob The CI job the runner runs in it, where a list or status shows it.
---@field labels? string[]
---@field links shoal.SpaceLinks
---@field mode? string
---@field name shoal.SpaceName
---@field narrowing? shoal.PermissionsConfig
---@field number shoal.SpaceNumber Unique among the spaces that exist; freed when it goes.
---@field parent? shoal.SpaceRef
---@field progress? shoal.Progress
---@field restart? shoal.AgentRestart
---@field review? shoal.ReviewMark[]
---@field sleep? shoal.Sleep
---@field space_state shoal.SpaceState The worktree's own state is its `state` field.
---@field started_at shoal.UnixTime
---@field tmp_dir? string
---@field usage? shoal.WorkspaceUsage What its processes used at the latest usage sample, where a list or status shows it: in a workspace, or in a CI job's task space.
---@field wake_at? shoal.UnixTime
---@field workdir shoal.Workdir
---@field base_worktree? shoal.WrittenWorktree The worktree whose branch this one builds on.
---@field builds_on? string
---@field checkout shoal.Checkout
---@field copied_from? shoal.CopiedFrom
---@field error? string
---@field latest_review? shoal.ReviewStatus
---@field path string
---@field preparation_waits? shoal.PreparationWait
---@field repository_id shoal.RepositoryId
---@field setup_skipped boolean
---@field stacked_worktrees? shoal.WrittenWorktree[] The worktrees that build on this one's branch.
---@field state shoal.WorkspaceState
---@field worktree_id shoal.WorktreeId
---@field worktree_number shoal.WorktreeNumber
---@field branch shoal.BranchName

---@class shoal.SpaceBare
---@field accesses? shoal.WorktreeAccess[]
---@field agent? shoal.Agent Its agent: the one its execution runs, else the one it saved last, else the one its queued launch starts; none once its saved sessions were discarded.
---@field agent_state? shoal.AgentStatus
---@field asleep? shoal.Asleep
---@field children? shoal.SpaceRef[]
---@field completion? shoal.Completion
---@field coordinator_state? shoal.AgentState In a list, the turn state its coordinator's agent reports while no agent of its own has started here, so that agent does its work.
---@field disposable boolean
---@field hidden? boolean
---@field holds? shoal.SpaceHold[]
---@field id shoal.SpaceId
---@field job? shoal.QueuedJob The CI job the runner runs in it, where a list or status shows it.
---@field labels? string[]
---@field links shoal.SpaceLinks
---@field mode? string
---@field name shoal.SpaceName
---@field narrowing? shoal.PermissionsConfig
---@field number shoal.SpaceNumber Unique among the spaces that exist; freed when it goes.
---@field parent? shoal.SpaceRef
---@field progress? shoal.Progress
---@field restart? shoal.AgentRestart
---@field review? shoal.ReviewMark[]
---@field sleep? shoal.Sleep
---@field space_state shoal.SpaceState The worktree's own state is its `state` field.
---@field started_at shoal.UnixTime
---@field task? shoal.SpaceTask
---@field tmp_dir? string
---@field usage? shoal.WorkspaceUsage What its processes used at the latest usage sample, where a list or status shows it: in a workspace, or in a CI job's task space.
---@field wake_at? shoal.UnixTime
---@field workdir shoal.Workdir
---@field repository_id? shoal.RepositoryId

---@class shoal.SpaceHold
---@field created_at shoal.UnixTime
---@field name string
---@field placed_by shoal.HoldPlacer
---@field reason? string
---@field space_id shoal.SpaceId

---@alias shoal.SpaceId string

---@class shoal.SpaceLinks
---@field assignees? shoal.IssueAssignee[]
---@field issues shoal.LinkedItem[]
---@field opened shoal.LinkedItem[]
---@field prs shoal.LinkedItem[]
---@field related shoal.LinkedItem[]
---@field subject? shoal.ItemRef

---A name never selects a space and nothing is built from it, so names may
---repeat. A name a record holds reads as it was stored, whatever rule it
---predates.
---@alias shoal.SpaceName string

---@alias shoal.SpaceNumber integer

---@class shoal.SpaceRecord
---@field agent? shoal.AgentActivity
---@field space shoal.Space

---@class shoal.SpaceRef
---@field id shoal.SpaceId
---@field name shoal.SpaceName
---@field worktree? shoal.RefWorktree

---@alias shoal.SpaceSelector string

---What only a live check shows, such as a worktree's files or the processes
---in its directory, stays outside the state.
---@class shoal.SpaceState
---@field agent shoal.AgentStage
---@field presence shoal.Presence
---@field retention shoal.Claim[] In the order cleanup checks the claims.
---@field work shoal.Work

---@alias shoal.SpaceStatus shoal.SpaceStatusWorkspace|shoal.SpaceStatusChat

---@class shoal.SpaceStatusChat
---@field attached_files integer
---@field cleanup_at? shoal.UnixTime
---@field cleanup_reason shoal.CleanupReason
---@field completion? shoal.Completion
---@field issue_states? shoal.IssueStatus[]
---@field issues shoal.Registration[]
---@field jobs? shoal.Space[] The spaces of the CI jobs running for the space's PR or branch.
---@field machine? shoal.Machine
---@field pending_approvals integer
---@field permissions? shoal.Permissions
---@field permissions_error? string
---@field pr_cleanup? shoal.Registration2
---@field proxy_retry? shoal.ProxyRetry
---@field prs shoal.PrStatus[]
---@field queued_agent? shoal.QueueEntry The launch or restore of the space's agent while it waits in the queue.
---@field tokens? shoal.Turn The latest turn whose usage the space's agents recorded.
---@field turn_retry? shoal.TurnRetry
---@field unread_notifications string
---@field waiting_jobs? shoal.QueueEntry[]
---@field waiting_threads integer
---@field chat shoal.Space
---@field kind "chat"

---@alias shoal.SpaceStatusKind "workspace"|"chat"

---@class shoal.SpaceStatusWorkspace
---@field attached_files integer
---@field cleanup_at? shoal.UnixTime
---@field cleanup_reason shoal.CleanupReason
---@field completion? shoal.Completion
---@field issue_states? shoal.IssueStatus[]
---@field issues shoal.Registration[]
---@field jobs? shoal.Space[] The spaces of the CI jobs running for the space's PR or branch.
---@field machine? shoal.Machine
---@field pending_approvals integer
---@field permissions? shoal.Permissions
---@field permissions_error? string
---@field pr_cleanup? shoal.Registration2
---@field proxy_retry? shoal.ProxyRetry
---@field prs shoal.PrStatus[]
---@field queued_agent? shoal.QueueEntry The launch or restore of the space's agent while it waits in the queue.
---@field tokens? shoal.Turn The latest turn whose usage the space's agents recorded.
---@field turn_retry? shoal.TurnRetry
---@field unread_notifications string
---@field waiting_jobs? shoal.QueueEntry[]
---@field waiting_threads integer
---@field kind "workspace"
---@field changed_on_both_sides? shoal.ChangedOnBothSides Boxed to keep the response small.
---@field cleanup_error? string
---@field containers? shoal.ContainerProject
---@field diff? shoal.DiffSummary
---@field diff_error? string
---@field executions shoal.Execution[]
---@field leftover_count integer
---@field leftovers shoal.Leftover[]
---@field places? shoal.Origin[]
---@field ports shoal.PortReservation[]
---@field readers? shoal.SpaceRef[]
---@field resources shoal.ResourceLease[]
---@field setup_finished boolean
---@field simulators shoal.Simulator[]
---@field sync? shoal.CheckoutSync
---@field workspace shoal.Space2

---@alias shoal.SpaceTask "seed_build"|"ci_job"

---@alias shoal.SpaceWithWorktree shoal.SpaceWithWorktreeBranch|shoal.SpaceWithWorktreeAt

---@class shoal.SpaceWithWorktreeAt
---@field accesses? shoal.WorktreeAccess[]
---@field agent? shoal.Agent Its agent: the one its execution runs, else the one it saved last, else the one its queued launch starts; none once its saved sessions were discarded.
---@field agent_state? shoal.AgentStatus
---@field asleep? shoal.Asleep
---@field children? shoal.SpaceRef[]
---@field completion? shoal.Completion
---@field coordinator_state? shoal.AgentState In a list, the turn state its coordinator's agent reports while no agent of its own has started here, so that agent does its work.
---@field disposable boolean
---@field hidden? boolean
---@field holds? shoal.SpaceHold[]
---@field id shoal.SpaceId
---@field job? shoal.QueuedJob The CI job the runner runs in it, where a list or status shows it.
---@field labels? string[]
---@field links shoal.SpaceLinks
---@field mode? string
---@field name shoal.SpaceName
---@field narrowing? shoal.PermissionsConfig
---@field number shoal.SpaceNumber Unique among the spaces that exist; freed when it goes.
---@field parent? shoal.SpaceRef
---@field progress? shoal.Progress
---@field restart? shoal.AgentRestart
---@field review? shoal.ReviewMark[]
---@field sleep? shoal.Sleep
---@field space_state shoal.SpaceState The worktree's own state is its `state` field.
---@field started_at shoal.UnixTime
---@field task? shoal.SpaceTask
---@field tmp_dir? string
---@field usage? shoal.WorkspaceUsage What its processes used at the latest usage sample, where a list or status shows it: in a workspace, or in a CI job's task space.
---@field wake_at? shoal.UnixTime
---@field workdir shoal.Workdir
---@field base_worktree? shoal.WrittenWorktree The worktree whose branch this one builds on.
---@field builds_on? string
---@field checkout shoal.Checkout
---@field copied_from? shoal.CopiedFrom
---@field error? string
---@field latest_review? shoal.ReviewStatus
---@field path string
---@field preparation_waits? shoal.PreparationWait
---@field repository_id shoal.RepositoryId
---@field setup_skipped boolean
---@field stacked_worktrees? shoal.WrittenWorktree[] The worktrees that build on this one's branch.
---@field state shoal.WorkspaceState
---@field worktree_id shoal.WorktreeId
---@field worktree_number shoal.WorktreeNumber
---@field at shoal.StartingCommit

---@class shoal.SpaceWithWorktreeBranch
---@field accesses? shoal.WorktreeAccess[]
---@field agent? shoal.Agent Its agent: the one its execution runs, else the one it saved last, else the one its queued launch starts; none once its saved sessions were discarded.
---@field agent_state? shoal.AgentStatus
---@field asleep? shoal.Asleep
---@field children? shoal.SpaceRef[]
---@field completion? shoal.Completion
---@field coordinator_state? shoal.AgentState In a list, the turn state its coordinator's agent reports while no agent of its own has started here, so that agent does its work.
---@field disposable boolean
---@field hidden? boolean
---@field holds? shoal.SpaceHold[]
---@field id shoal.SpaceId
---@field job? shoal.QueuedJob The CI job the runner runs in it, where a list or status shows it.
---@field labels? string[]
---@field links shoal.SpaceLinks
---@field mode? string
---@field name shoal.SpaceName
---@field narrowing? shoal.PermissionsConfig
---@field number shoal.SpaceNumber Unique among the spaces that exist; freed when it goes.
---@field parent? shoal.SpaceRef
---@field progress? shoal.Progress
---@field restart? shoal.AgentRestart
---@field review? shoal.ReviewMark[]
---@field sleep? shoal.Sleep
---@field space_state shoal.SpaceState The worktree's own state is its `state` field.
---@field started_at shoal.UnixTime
---@field task? shoal.SpaceTask
---@field tmp_dir? string
---@field usage? shoal.WorkspaceUsage What its processes used at the latest usage sample, where a list or status shows it: in a workspace, or in a CI job's task space.
---@field wake_at? shoal.UnixTime
---@field workdir shoal.Workdir
---@field base_worktree? shoal.WrittenWorktree The worktree whose branch this one builds on.
---@field builds_on? string
---@field checkout shoal.Checkout
---@field copied_from? shoal.CopiedFrom
---@field error? string
---@field latest_review? shoal.ReviewStatus
---@field path string
---@field preparation_waits? shoal.PreparationWait
---@field repository_id shoal.RepositoryId
---@field setup_skipped boolean
---@field stacked_worktrees? shoal.WrittenWorktree[] The worktrees that build on this one's branch.
---@field state shoal.WorkspaceState
---@field worktree_id shoal.WorktreeId
---@field worktree_number shoal.WorktreeNumber
---@field branch shoal.BranchName

---The effective allocation settings a decision binds; a later request with
---different settings cannot reuse the grant. Each kind keeps the JSON shape
---its allocator has always recorded.
---@alias shoal.Specification shoal.ResourceSpecification|shoal.PortSpecification|shoal.SimulatorSpecification|shoal.SecretSpecification|shoal.MergeSpecification|shoal.UnmergeSpecification|shoal.IssueSpecification|shoal.PullSpecification|shoal.PushSpecification|shoal.LabelSpecification|shoal.HoldSpecification|shoal.ActionSpecification

---@alias shoal.StartKind "launch"|"restore"

---@class shoal.StartingCommit
---@field commit shoal.CommitId
---@field made_for? shoal.MadeFor

---A space's status, as its machine reports it now or last did.
---@alias shoal.StatusReply shoal.StatusReplyLive|shoal.StatusReplyReported

---@alias shoal.StatusReplyKind "live"|"reported"

---@class shoal.StatusReplyLive
---@field kind "live"
---@field status shoal.SpaceStatus

---@class shoal.StatusReplyReported
---@field kind "reported"
---@field status shoal.ReportedStatus

---@class shoal.Step
---@field blockers? shoal.RecordedBlocker[]
---@field done boolean
---@field name string

---A step's number in its plan, counted from 1 as `shoal progress` shows
---the steps.
---@alias shoal.StepNumber integer

---@alias shoal.StepState "pending"|"active"|"done"

---@class shoal.StoppedProcess
---@field command string
---@field pid integer

---@class shoal.Subscribed
---@field subscription string The subscription's ID on this connection, which its updates name.

---The params of a `shoal/subscriptions/update` notification.
---@class shoal.SubscriptionUpdate
---@field subscription string
---@field update shoal.Update

---One surface: an A2UI `createSurface` message that carries its
---components and initial data model, never updated after it is posted.
---It is what [`Surface::checked`] accepted, or a post's stored surface.
---@alias shoal.Surface any

---@alias shoal.Target string

---@class shoal.Thread
---@field created_at shoal.UnixTime
---@field edits? shoal.EditEntry[]
---@field finding? shoal.Finding
---@field held? boolean
---@field holder shoal.Holder
---@field holds? shoal.ThreadHold[] What keeps it whatever its holders, oldest first.
---@field id string Its record's ID, which outlasts a change of its number.
---@field item integer
---@field kind shoal.ThreadKind
---@field name string
---@field numbers? shoal.PartyNumber[] The number each space that takes part in it gives it, the canonical one first: the number of the space it was opened in.
---@field opener shoal.Sender
---@field opener_space? shoal.ThreadSpace
---@field posts? shoal.Post[]
---@field resolution? shoal.Resolution
---@field selector string
---@field settling? shoal.Settling The outcome its holder proposed for a reviewer's blocker, which waits for the reviewer's or the user's agreement; the thread stays open until then.
---@field space shoal.SpaceName
---@field space_id shoal.SpaceId
---@field space_number shoal.SpaceNumber
---@field working? boolean

---@class shoal.ThreadEvent
---@field item integer
---@field name string
---@field number string
---@field outcome? shoal.OutcomeKind
---@field sender? string
---@field space_number shoal.SpaceNumber
---@field text? string
---@field to? string

---A hold that keeps a thread whatever its holders.
---@alias shoal.ThreadHold shoal.ThreadHoldUser|shoal.ThreadHoldSpace|shoal.ThreadHoldReview

---@alias shoal.ThreadHoldBy "user"|"space"|"review"

---@class shoal.ThreadHoldReview
---@field created_at shoal.UnixTime
---@field reason? string
---@field by "review"
---@field review string
---@field workspace shoal.ThreadSpace

---@class shoal.ThreadHoldSpace
---@field created_at shoal.UnixTime
---@field reason? string
---@field by "space"
---@field space shoal.ThreadSpace

---@class shoal.ThreadHoldUser
---@field created_at shoal.UnixTime
---@field reason? string
---@field by "user"

---@alias shoal.ThreadKind "question"|"request"|"review"

---A thread's selector, such as `s12/t3`, or `t3` for a thread of the caller's own space.
---@alias shoal.ThreadSelector string

---@class shoal.ThreadSpace
---@field id shoal.SpaceId
---@field name? shoal.SpaceName
---@field number? shoal.SpaceNumber

---@alias shoal.ThreadState "open"|"resolved"|"all"

---@alias shoal.ThreadsCurrentResult shoal.Thread|nil

---@alias shoal.ThreadsSwitchResult shoal.Thread|nil

---`docs/reference/queue.md` defines each tier. The variants keep their
---order: a later tier starts first.
---@alias shoal.Tier "conflicting"|"new"|"started"|"finishing"|"checking"

---The tokens of one response, each counted once: the input splits into
---what the cache did not hold, what it read and what it wrote for each
---lifetime.
---@class shoal.Tokens
---@field cache_read string
---@field cache_write_1h string
---@field cache_write_5m string
---@field output string Every output token, reasoning included.
---@field reasoning string
---@field uncached string

---@alias shoal.ToolCalls "deny"|"propose"|"gate"|"direct"

---@alias shoal.Topic "repositories"|"spaces"|"links"|"sessions"|"threads"|"approvals"|"alerts"

---@alias shoal.Trigger shoal.Trigger1|shoal.TriggerPull2|shoal.TriggerBranch

---@alias shoal.Trigger1 "other"

---@class shoal.TriggerBranch
---@field branch string

---@class shoal.TriggerPull
---@field number string

---@class shoal.TriggerPull2
---@field pull shoal.TriggerPull

---What one turn of an agent's session used, summed from the usage
---records of its responses, its subagents' included.
---@class shoal.Turn
---@field cache_hit boolean Whether its main agent's first request read the prompt cache.
---@field context string The context its main agent's last response ended with: that response's input and output.
---@field execution shoal.ExecutionId
---@field model? string The model of its main agent's first response, as the tool names it.
---@field number integer Its place in its session: how many prompts its session held through its own, so its session's first prompt makes turn 1.
---@field responses integer
---@field session shoal.AgentSessionId
---@field tokens shoal.Tokens

---The first turn of an agent after its start, which a log derives from
---the usage of the turn's responses.
---@class shoal.TurnEntry
---@field created_at shoal.UnixTime
---@field id string The change log entry of the usage of the turn's first response of its main agent.
---@field name shoal.SpaceName
---@field space_id shoal.SpaceId
---@field turn shoal.Turn

---@alias shoal.TurnFailure "rate_limited"|"overloaded"|"server_error"|"other"

---@class shoal.TurnInterruption
---@field agent shoal.Agent
---@field error? string

---@class shoal.TurnRetry
---@field attempt integer The attempt the retry makes or made, from 1.
---@field delivered boolean
---@field due_at shoal.UnixTime
---@field failure shoal.TurnFailure

---@class shoal.UnfinishedBranch
---@field branch shoal.BranchName
---@field pr? string
---@field stack? shoal.SpaceId[] The workspaces its branch builds on, nearest first, as its machine records them: a done one stays in the stack until it merges.
---@field started_at shoal.UnixTime When its workspace was created, which tells the younger of two.

---Unique process IDs start over at each boot.
---@class shoal.UniqueId
---@field boot string
---@field id string

---@alias shoal.UnixTime integer

---An unmerge decision covers undoing one recorded merge of the branch: the
---commit that merged and the default branch's commit it left; another merge
---needs a new one.
---@class shoal.UnmergeSpecification
---@field branch shoal.BranchName
---@field merge string The record of the merge it undoes, which tells apart merges of the same commit.
---@field result shoal.CommitId
---@field source shoal.CommitId

---@alias shoal.Unreportable "measure"|"report"

---Why a machine could not give the hub its capacity, so that the hub
---places nothing by it. The hub keeps it until a report with the
---machine's capacity gets through.
---@class shoal.Unreported
---@field error string
---@field failed shoal.Unreportable

---@alias shoal.Update shoal.UpdateSnapshot|shoal.UpdateChanged|shoal.UpdateRemoved|shoal.UpdateEnded

---@class shoal.UpdateChanged
---@field kind "changed"
---@field record shoal.Keyed

---@class shoal.UpdateEnded
---@field failure shoal.Failure
---@field kind "ended"
---@field message string

---@alias shoal.UpdateKind "comment"|"ci_completed"|"merge_conflict"|"closed"|"merged"|"reopened"|"edited"|"lookup_failed"|"base_merged"|"assigned"

---@alias shoal.UpdateKind2 "snapshot"|"changed"|"removed"|"ended"

---@class shoal.UpdateRemoved
---@field key shoal.RecordKey
---@field kind "removed"

---@class shoal.UpdateSnapshot
---@field kind "snapshot"
---@field records shoal.Keyed[]
---@field resynced boolean

---A setting's value: as written, `{ env = "<variable>" }` or
---`{ cmd = ["<program>", ...] }`, which `on` runs on the machine of the hub
---it names.
---@alias shoal.Value string|shoal.ValueEnv|shoal.ValueCmd

---@class shoal.ValueCmd
---@field cmd string[]
---@field on? string

---@class shoal.ValueEnv
---@field env string

---@class shoal.WaitingJob
---@field handle string
---@field id string Grows with each job the forge queues.
---@field labels string[]
---@field name string
---@field run string

---@class shoal.WaitingRun
---@field url shoal.ItemRef
---@field workflow? string

---@class shoal.WakeTimer
---@field at shoal.UnixTime
---@field message? string

---@alias shoal.Weight "light"|"heavy"

---@alias shoal.WithWorktree shoal.WithWorktreeBranch|shoal.WithWorktreeAt

---@class shoal.WithWorktreeAt
---@field base_worktree? shoal.WrittenWorktree The worktree whose branch this one builds on.
---@field builds_on? string
---@field checkout shoal.Checkout
---@field copied_from? shoal.CopiedFrom
---@field error? string
---@field latest_review? shoal.ReviewStatus
---@field path string
---@field preparation_waits? shoal.PreparationWait
---@field repository_id shoal.RepositoryId
---@field setup_skipped boolean
---@field stacked_worktrees? shoal.WrittenWorktree[] The worktrees that build on this one's branch.
---@field state shoal.WorkspaceState
---@field worktree_id shoal.WorktreeId
---@field worktree_number shoal.WorktreeNumber
---@field at shoal.StartingCommit

---@class shoal.WithWorktreeBranch
---@field base_worktree? shoal.WrittenWorktree The worktree whose branch this one builds on.
---@field builds_on? string
---@field checkout shoal.Checkout
---@field copied_from? shoal.CopiedFrom
---@field error? string
---@field latest_review? shoal.ReviewStatus
---@field path string
---@field preparation_waits? shoal.PreparationWait
---@field repository_id shoal.RepositoryId
---@field setup_skipped boolean
---@field stacked_worktrees? shoal.WrittenWorktree[] The worktrees that build on this one's branch.
---@field state shoal.WorkspaceState
---@field worktree_id shoal.WorktreeId
---@field worktree_number shoal.WorktreeNumber
---@field branch shoal.BranchName

---@class shoal.Work
---@field blocked boolean
---@field done? shoal.Done

---@alias shoal.Workdir shoal.WorkdirWorktree|shoal.WorkdirCheckout|shoal.WorkdirRootDir

---@class shoal.WorkdirCheckout
---@field kind "checkout"
---@field path string

---@alias shoal.WorkdirKind "worktree"|"checkout"|"root_dir"

---@class shoal.WorkdirRootDir
---@field kind "root_dir"
---@field path string

---@class shoal.WorkdirWorktree
---@field kind "worktree"
---@field branch? shoal.BranchName None for a worktree at a commit.
---@field id shoal.WorktreeId
---@field number shoal.WorktreeNumber
---@field path string

---@class shoal.Worker
---@field id shoal.SpaceId
---@field machine? string
---@field name shoal.SpaceName
---@field number? shoal.SpaceNumber
---@field prs? shoal.ItemRef[]

---@class shoal.WorkspaceRef
---@field branch? shoal.BranchName
---@field id shoal.SpaceId
---@field name shoal.SpaceName

---@alias shoal.WorkspaceState "preparing"|"ready"|"stopping"|"removing"|"reconciling"|"restoring"|"updating"|"failed"

---@class shoal.WorkspaceUsage
---@field command_memory_bytes? string What of `memory_bytes` the space's commands hold, such as its `shoal run` commands and demos, with what they started.
---@field cpu_percent? number Percent of one core used since the previous sample; absent until the daemon has two.
---@field memory_bytes string
---@field processes integer

---A space's access to a worktree, and whether the space holds it, which
---keeps the worktree from cleanup.
---@class shoal.WorktreeAccess
---@field access shoal.Access
---@field hold? boolean
---@field worktree shoal.WorktreeRef
---@field writers? shoal.Writer[] The spaces with write access to the worktree, which commands about it name until they take a worktree.

---@alias shoal.WorktreeId string

---@alias shoal.WorktreeNumber integer

---A worktree another record refers to, with where it is and its branch.
---@class shoal.WorktreeRef
---@field branch? shoal.BranchName None for a worktree at a commit.
---@field id shoal.WorktreeId
---@field number shoal.WorktreeNumber
---@field path string

---@class shoal.WorktreeStatus
---@field changed_on_both_sides? shoal.ChangedOnBothSides Boxed to keep the response small.
---@field cleanup_error? string
---@field containers? shoal.ContainerProject
---@field diff? shoal.DiffSummary
---@field diff_error? string
---@field executions shoal.Execution[]
---@field leftover_count integer
---@field leftovers shoal.Leftover[]
---@field places? shoal.Origin[]
---@field ports shoal.PortReservation[]
---@field readers? shoal.SpaceRef[]
---@field resources shoal.ResourceLease[]
---@field setup_finished boolean
---@field simulators shoal.Simulator[]
---@field sync? shoal.CheckoutSync
---@field workspace shoal.Space2

---A space with write access to a worktree.
---@class shoal.Writer
---@field id shoal.SpaceId
---@field name shoal.SpaceName
---@field number shoal.SpaceNumber

---A worktree another names, such as the base a worktree builds on, with
---the spaces that write it.
---@class shoal.WrittenWorktree
---@field branch? shoal.BranchName None for a worktree at a commit.
---@field id shoal.WorktreeId
---@field number shoal.WorktreeNumber
---@field path string
---@field writers? shoal.Writer[]
