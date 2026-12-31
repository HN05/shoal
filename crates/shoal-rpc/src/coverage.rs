//! Which of the daemon's requests the public API covers. One exhaustive
//! match decides each request's coverage, so a new request fails to compile
//! until its entry says whether a public method sends it. See the
//! [apps design](../../../docs/design/apps.md#coverage).
use shoal_protocol::protocol::{
    AgentMethod, AlertMethod, AppMethod, ApprovalMethod, AssignmentMethod, BranchMethod,
    ChatMethod, CiMethod, ConfigMethod, ContainerMethod, ConversionMethod, DaemonMethod,
    DemoMethod, DeviceMethod, DiffMethod, EditMethod, ExecutionMethod, FileMethod, HubMethod,
    ItemMethod, LaunchMethod, MachineMethod, MergingMethod, Method, Operation, OperationMethod,
    OverviewMethod, PermissionMethod, PlaceMethod, PortMethod, QueueMethod, RecoveryMethod,
    RemovalMethod, RepositoryMethod, ResourceMethod, ReviewMethod, SecretMethod, SimulatorMethod,
    SpaceMethod, SubscriptionMethod, ThreadMethod, TriggerMethod, WatchMethod, WorkspaceMethod,
};

use Coverage::{Excluded, Exposed, Planned};

/// Whether a public method sends a daemon request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Coverage {
    /// The public methods that send it.
    Exposed(&'static [&'static str]),
    /// No public method sends it yet, though one may.
    Planned,
    /// No public method will send it, for this reason.
    Excluded(&'static str),
}

/// A daemon request, by its Rust path, such as `ThreadMethod::Post`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Request {
    pub name: &'static str,
    pub coverage: Coverage,
}

const HOOKS: &str = "the agent hooks and wrapper that Shoal runs with each agent send it";
const WORKERS: &str = "Shoal's own workers send it while they start, set up or run a space";
const TERMINALS: &str = "it needs a terminal host or carries a terminal stream";
const DAEMONS: &str = "one daemon sends it to another, as a move or the hub does";
const CONNECTION: &str = "it manages the CLI's connection, not a request a client makes";
const SUPERVISION: &str = "the CLI sends it to ask the user for approval of its own command";
const SCOPES: &str = "it mints or revokes scope tokens, which a client receives instead";
const GATEWAY: &str = "only the gateway sends it, for the devices it serves";

/// Every daemon request with its coverage, in the order [`of`] matches them.
pub fn requests() -> impl Iterator<Item = Request> {
    (METHODS.iter().chain(OPERATIONS)).copied()
}

/// Declares [`of`], whose match the compiler checks for every request
/// outside an operation, and [`METHODS`], which lists the same entries.
macro_rules! methods {
    ($($variant:ident => $coverage:expr,)*) => {
        /// The coverage of `method`.
        pub fn of(method: &Method) -> Coverage {
            match method {
                Method::Operation(operation) => of_operation(operation),
                $(Method::$variant { .. } => $coverage,)*
            }
        }

        const METHODS: &[Request] = &[
            $(Request {
                name: concat!("Method::", stringify!($variant)),
                coverage: $coverage,
            },)*
        ];
    };
}

methods! {
    Reattach => Excluded(CONNECTION),
    Exit => Excluded(CONNECTION),
    HubLink => Excluded(DAEMONS),
}

/// Declares [`of_operation`], whose match the compiler checks for every
/// request, and [`OPERATIONS`], which lists the same entries.
macro_rules! coverage {
    ($($operation:ident($method:ident) { $($request:ident => $coverage:expr,)* })*) => {
        fn of_operation(operation: &Operation) -> Coverage {
            match operation {
                $(Operation::$operation(method) => match method {
                    $($method::$request { .. } => $coverage,)*
                },)*
            }
        }

        const OPERATIONS: &[Request] = &[
            $($(Request {
                name: concat!(stringify!($method), "::", stringify!($request)),
                coverage: $coverage,
            },)*)*
        ];
    };
}

coverage! {
    Daemon(DaemonMethod) {
        Status => Exposed(&["shoal/daemon/status"]),
        ReloadConfig => Exposed(&["shoal/config/reload"]),
        SlowUnits => Exposed(&["shoal/daemon/slow_units"]),
        ChangeLog => Exposed(&["shoal/daemon/change_log"]),
        ChangeLogRecords => Exposed(&["shoal/daemon/records"]),
        CopyStore => Excluded(DAEMONS),
    }
    Repository(RepositoryMethod) {
        ListRepositories => Planned,
        RepositoriesElsewhere => Planned,
        RepositoryListing => Exposed(&["shoal/repositories/list"]),
        RegisterRepository => Exposed(&["shoal/repositories/add"]),
        RegisterContribution => Planned,
        WorktreeRepository => Exposed(&["shoal/repositories/worktree_owner"]),
        HoldContribution => Excluded(CONNECTION),
        RenameRepository => Exposed(&["shoal/repositories/rename"]),
        ShareRepository => Exposed(&["shoal/repositories/share", "shoal/repositories/unshare"]),
        LocalConfigPath => Exposed(&["shoal/repositories/config"]),
        EditLocalConfig => Exposed(&["shoal/repositories/edit_config"]),
        RemoveRepository => Planned,
        PreviewRepositoryRemoval => Planned,
        PlanRepositoryMoves => Planned,
        MoveRepositories => Planned,
        SyncRepository => Exposed(&["shoal/repositories/sync"]),
        FailingSyncs => Exposed(&["shoal/repositories/failing_syncs"]),
        ListBranches => Planned,
        KeptBranches => Exposed(&["shoal/branches/kept"]),
        DeleteKeptBranches => Exposed(&["shoal/branches/delete_kept"]),
        KeepRepositoryAgentEnvironment => Excluded(WORKERS),
        ReceiveCommits => Excluded(DAEMONS),
    }
    Workspace(WorkspaceMethod) {
        OpenBranch => Planned,
        CreateWorkspace => Planned,
        ReopenWorkspace => Planned,
        CreateChild => Planned,
        AddWorktree => Planned,
        OpenPullHead => Planned,
        RenameBranch => Exposed(&["shoal/branches/rename"]),
        CreateBranch => Exposed(&["shoal/branches/create"]),
        UntrackedWorktrees => Planned,
        CheckBaseWorkspace => Planned,
        SetBaseWorkspace => Exposed(&["shoal/branches/set_base", "shoal/branches/clear_base"]),
        InspectWorkspace => Exposed(&["shoal/branches/base"]),
        CopyOrigin => Planned,
        VerifyWorkspace => Planned,
        FastForwardWorkspace => Planned,
        RevertMerge => Planned,
        RefreshWorkspace => Planned,
        KeepAgentEnvironment => Excluded(WORKERS),
        CreatePendingWorktree => Excluded(WORKERS),
        WorkspaceHook => Excluded(WORKERS),
    }
    Space(SpaceMethod) {
        ListSpaces => Exposed(&["shoal/spaces/list"]),
        JudgeSpaces => Planned,
        ListSpacesEverywhere => Planned,
        FindSpaces => Planned,
        LocateSpace => Planned,
        FindWorktree => Planned,
        WorktreeSetup => Planned,
        CheckWorktreeAccess => Planned,
        Resolve => Exposed(&["shoal/spaces/resolve"]),
        ContainingWorktree => Planned,
        ResolveCurrent => Exposed(&["shoal/spaces/resolve_current"]),
        ResolveSet => Exposed(&["shoal/spaces/resolve_set"]),
        StatusLines => Planned,
        SelectorCandidates => Planned,
        SelectSpaces => Planned,
        SetWorktreeAccess => Exposed(&["shoal/worktrees/read", "shoal/worktrees/write"]),
        ReleaseWorktree => Exposed(&["shoal/worktrees/release"]),
        ListWorktrees => Exposed(&["shoal/worktrees/list"]),
        SendReplica => Excluded(DAEMONS),
        SyncWorktree => Excluded(DAEMONS),
        TakeSyncAnswer => Excluded(DAEMONS),
        WorktreeChanged => Excluded(DAEMONS),
        AwaitSynced => Excluded(DAEMONS),
        ChangeDirectory => Planned,
        EnterWorktree => Excluded(TERMINALS),
        SetSpace => Exposed(&["shoal/spaces/set"]),
        ReparentSpace => Exposed(&["shoal/spaces/reparent"]),
        IssueScope => Excluded(SCOPES),
        RevokeScope => Excluded(SCOPES),
        SpaceEnvironment => Excluded(WORKERS),
        SpaceStatus => Exposed(&["shoal/spaces/status"]),
        EnterSpace => Excluded(TERMINALS),
        SpaceSessions => Planned,
        FollowSession => Planned,
        FollowSessionEvents => Planned,
        ReadSessionPage => Planned,
        ReadSessionBody => Planned,
        ReadSessionFile => Planned,
        AttachSession => Excluded(TERMINALS),
        WatchSpaceEvents => Planned,
        SpaceLog => Exposed(&["shoal/log/read"]),
    }
    Place(PlaceMethod) {
        SpacePlaces => Excluded(TERMINALS),
        RecordOwnedPlace => Excluded(TERMINALS),
        OwnedPlaces => Excluded(TERMINALS),
        CloseOwnedPlace => Excluded(TERMINALS),
        PlaceOwnership => Excluded(TERMINALS),
        WatchPlace => Excluded(TERMINALS),
        UnwatchPlace => Excluded(TERMINALS),
    }
    Permission(PermissionMethod) {
        LaunchPermissions => Excluded(WORKERS),
        HeldPermissions => Exposed(&["shoal/permissions/held"]),
    }
    Config(ConfigMethod) {
        EditLabels => Planned,
        TrackedConfig => Planned,
        LayeredConfig => Planned,
        ConfigValue => Planned,
        AgentAbilities => Exposed(&["shoal/config/agent_abilities"]),
        NamedCommand => Exposed(&["shoal/config/command"]),
        Commands => Exposed(&["shoal/config/commands"]),
        Report => Exposed(&["shoal/config/show"]),
        ConfigFiles => Exposed(&["shoal/config/files"]),
        Demos => Exposed(&["shoal/demos/configured"]),
        InstalledAgents => Exposed(&["shoal/config/installed_agents"]),
    }
    Diff(DiffMethod) {
        DiffBase => Exposed(&["shoal/diffs/base"]),
        Conflicts => Exposed(&["shoal/diffs/conflicts"]),
        Diff => Planned,
        PullDiff => Planned,
    }
    Merging(MergingMethod) {
        MergePath => Planned,
        PreviewMerge => Planned,
        MergeWorktrees => Planned,
    }
    Removal(RemovalMethod) {
        StopTargets => Exposed(&["shoal/spaces/stop_targets"]),
        StopSpace => Exposed(&["shoal/spaces/stop"]),
        CheckStop => Exposed(&["shoal/spaces/check_stop"]),
        StopProcesses => Exposed(&["shoal/spaces/stop_processes"]),
        CheckRemoval => Exposed(&["shoal/spaces/plan_removal"]),
        RemoveSpace => Exposed(&["shoal/spaces/remove"]),
        StartRemoval => Exposed(&["shoal/spaces/remove"]),
        AbsorbSpace => Planned,
        Cleanup => Planned,
        RemovedSpaces => Exposed(&["shoal/spaces/removed"]),
        RemovedSpace => Exposed(&["shoal/spaces/removed_space"]),
        LocateRemovedSpace => Planned,
        RestoreSpace => Planned,
        RemoveWorktree => Exposed(&["shoal/worktrees/remove"]),
        RestoreWorktree => Planned,
        DropRestoredSessions => Excluded(WORKERS),
        ExportRemovedSpace => Excluded(DAEMONS),
        CopySpace => Excluded(DAEMONS),
        ExportMovingSpace => Excluded(DAEMONS),
        EndMovedSpace => Excluded(DAEMONS),
        AbandonMove => Excluded(DAEMONS),
        ImportPackage => Excluded(DAEMONS),
        DeliverMove => Excluded(DAEMONS),
        DeliverCopy => Excluded(DAEMONS),
        ReadHeldPackage => Excluded(DAEMONS),
        ReleaseHeldMove => Excluded(DAEMONS),
        SettleMove => Excluded(DAEMONS),
        TakenRecords => Excluded(DAEMONS),
        DeliverRemovedSpace => Excluded(DAEMONS),
        SettleRemovedMove => Excluded(DAEMONS),
        ReceiveMove => Excluded(DAEMONS),
    }
    Recovery(RecoveryMethod) {
        Checkpoint => Exposed(&["shoal/checkpoints/take"]),
        Checkpoints => Exposed(&["shoal/checkpoints/list"]),
        RestoreCheckpoint => Exposed(&["shoal/checkpoints/restore"]),
        Saved => Excluded(WORKERS),
        ClaimSaved => Excluded(WORKERS),
        ReleaseSaved => Excluded(WORKERS),
        TakeCommands => Excluded(WORKERS),
        SavedSummaries => Excluded(WORKERS),
        Reconcile => Excluded(WORKERS),
        ReceiveCheckpoint => Excluded(DAEMONS),
    }
    Execution(ExecutionMethod) {
        Execute => Excluded(WORKERS),
        CheckMerge => Excluded(WORKERS),
        SessionSignalled => Excluded(WORKERS),
    }
    Assignment(AssignmentMethod) {
        MarkDone => Exposed(&["shoal/assignments/done"]),
        UndoDone => Exposed(&["shoal/assignments/undo_done"]),
        MarkReady => Exposed(&["shoal/assignments/ready"]),
        ClearReady => Exposed(&["shoal/assignments/unready"]),
        DiscardStoppedAgent => Planned,
        ChangeStoppedPermissions => Planned,
    }
    Agent(AgentMethod) {
        SetAgentState => Excluded(HOOKS),
        SetProgress => Exposed(&[
            "shoal/progress/set_status",
            "shoal/progress/set_steps",
            "shoal/progress/add_blocker",
            "shoal/progress/remove_blocker",
        ]),
        Progress => Exposed(&["shoal/progress/show"]),
        Sleep => Exposed(&["shoal/sleep/set"]),
        StartWokenTurn => Excluded(HOOKS),
        ReportTurnFailure => Excluded(HOOKS),
        ReportSubagent => Excluded(HOOKS),
        ReportSubagentRequest => Excluded(HOOKS),
        ReportWakeEnd => Excluded(HOOKS),
        ReportProxyRetry => Excluded(HOOKS),
        ReportUpstreamReset => Excluded(HOOKS),
        ReportUpstreamLimit => Excluded(HOOKS),
        ReportUpstreamAnswered => Excluded(HOOKS),
        ReportJobContainers => Excluded(HOOKS),
        ReportInput => Excluded(HOOKS),
        ReportTyping => Excluded(HOOKS),
        ReportAttach => Excluded(HOOKS),
        AwaitAgentWake => Excluded(HOOKS),
        ListAgents => Exposed(&["shoal/agents/list"]),
        SpaceAgents => Exposed(&["shoal/agents/running"]),
        CheckInterrupt => Excluded(HOOKS),
        InterruptTurns => Exposed(&["shoal/agents/interrupt"]),
        RestartAgent => Exposed(&["shoal/agents/restart"]),
        CancelRestart => Exposed(&["shoal/agents/cancel_restart"]),
        ResumeAgent => Exposed(&["shoal/agents/resume"]),
        AgentSession => Exposed(&["shoal/agents/session"]),
        AgentUpdates => Excluded(HOOKS),
        WaitAgentUpdates => Excluded(HOOKS),
        UpdatesWaiting => Excluded(HOOKS),
        GitCredential => Excluded(HOOKS),
        AcknowledgePrUpdates => Excluded(HOOKS),
    }
    Chat(ChatMethod) {
        ChatRoot => Planned,
    }
    Conversion(ConversionMethod) {
        Convert => Planned,
    }
    Launch(LaunchMethod) {
        Launch => Planned,
        Settle => Planned,
        LaunchModes => Planned,
        ReceiveSession => Excluded(DAEMONS),
    }
    Queue(QueueMethod) {
        QueueAgent => Planned,
        ListQueue => Planned,
        ListQueueEverywhere => Planned,
        ListMachineQueue => Planned,
        QueuedPlan => Excluded(WORKERS),
        QueueTarget => Planned,
        OpenStart => Excluded(WORKERS),
        QueueRemove => Planned,
        QueueStart => Planned,
        QueueClaim => Excluded(WORKERS),
        StartedLaunch => Excluded(WORKERS),
        QueueHold => Planned,
        RestoreHere => Excluded(TERMINALS),
        AwaitPlace => Excluded(WORKERS),
        QueueAttach => Excluded(TERMINALS),
        QueueFail => Excluded(WORKERS),
        QueueRetry => Planned,
        AdmitCommand => Excluded(WORKERS),
        CancelPooled => Excluded(DAEMONS),
        BlockerDone => Excluded(DAEMONS),
        GrantPooled => Excluded(DAEMONS),
        HandRun => Planned,
        FollowRun => Planned,
        EndRun => Excluded(WORKERS),
    }
    Overview(OverviewMethod) {
        ViewLabels => Exposed(&["shoal/views/labels"]),
        ViewRows => Exposed(&["shoal/views/rows"]),
        ViewOverview => Exposed(&["shoal/views/overview"]),
        ViewSection => Exposed(&["shoal/views/read_section"]),
        ReadSpaceSections => Excluded(DAEMONS),
        ReadSpaceSection => Excluded(DAEMONS),
        AwaitCommit => Planned,
    }
    Demo(DemoMethod) {
        ListDemos => Exposed(&["shoal/demos/list"]),
        ReadDemoScreen => Exposed(&["shoal/demos/screen"]),
        SendDemoKeys => Exposed(&["shoal/demos/send_keys"]),
        StopDemos => Exposed(&["shoal/demos/stop"]),
        StartDemo => Exposed(&["shoal/demos/start"]),
        RecordDemoPlace => Excluded(TERMINALS),
        FailDemoStart => Excluded(WORKERS),
        OpenDemoStream => Excluded(TERMINALS),
    }
    File(FileMethod) {
        ListFiles => Exposed(&["shoal/files/list", "shoal/files/copy"]),
        ReadFile => Exposed(&["shoal/files/list", "shoal/files/copy"]),
        FileRecord => Exposed(&["shoal/files/copy"]),
        FetchedDirectory => Exposed(&["shoal/files/list"]),
        AddFiles => Exposed(&["shoal/files/add"]),
        AddFilesFrom => Exposed(&["shoal/files/add_from"]),
        ReceiveFile => Excluded(DAEMONS),
        UploadFile => Planned,
        RemoveFiles => Exposed(&["shoal/files/remove"]),
    }
    Item(ItemMethod) {
        LinkItem => Exposed(&["shoal/items/link"]),
        RelinkSpace => Planned,
        UnlinkItems => Exposed(&["shoal/items/unlink"]),
        SetPr => Planned,
        PrWait => Planned,
        WatchItems => Planned,
        CheckOpenPull => Planned,
        OpenPull => Planned,
        RevertPull => Planned,
        OpenIssue => Exposed(&["shoal/issues/open"]),
        EditIssueBlockers => Exposed(&["shoal/issues/edit_blockers"]),
        EditSubIssues => Exposed(&["shoal/issues/edit_sub_issues"]),
        MergeWarning => Planned,
        ItemAction => Exposed(&[
            "shoal/items/close",
            "shoal/items/reopen",
            "shoal/items/edit",
            "shoal/items/react",
            "shoal/prs/update",
            "shoal/prs/review",
        ]),
        ListItems => Exposed(&["shoal/items/list"]),
        Labels => Exposed(&["shoal/labels/list"]),
        ChangeLabel => Exposed(&["shoal/labels/create", "shoal/labels/edit"]),
        DeleteLabel => Exposed(&["shoal/labels/plan_deletion", "shoal/labels/delete"]),
        Reviewers => Exposed(&["shoal/prs/reviewers"]),
        ViewItems => Exposed(&["shoal/items/view"]),
        ForgeApi => Exposed(&["shoal/forge/api"]),
        ForgeDownload => Exposed(&["shoal/forge/download"]),
        Capabilities => Exposed(&["shoal/forge/capabilities"]),
        Reactions => Exposed(&["shoal/forge/reactions"]),
        ReviewThread => Exposed(&["shoal/prs/review_thread"]),
        NumberKind => Planned,
        IssueDetails => Planned,
        IssueBlockers => Planned,
        PullRequest => Planned,
        SelectItems => Planned,
    }
    Ci(CiMethod) {
        CheckLog => Exposed(&["shoal/ci/check_log"]),
        CiAction => Exposed(&["shoal/ci/act_on_checks"]),
        CiRunAction => Exposed(&["shoal/ci/act_on_run"]),
        ViewCiRun => Exposed(&["shoal/ci/run"]),
        CiRunJobs => Exposed(&["shoal/ci/jobs"]),
        CiRunJobLog => Exposed(&["shoal/ci/job_log"]),
        ListCiRuns => Exposed(&["shoal/ci/list"]),
        ApproveCiRuns => Exposed(&["shoal/ci/approve"]),
        StartCiRun => Exposed(&["shoal/ci/start"]),
    }
    Branch(BranchMethod) {
        ListForgeBranches => Exposed(&["shoal/branches/list"]),
        PlanMergedBranchDeletion => Exposed(&["shoal/branches/plan_merged_deletion"]),
        DeleteForgeBranches => Exposed(&["shoal/branches/delete", "shoal/branches/delete_merged"]),
    }
    Alert(AlertMethod) {
        ListAlerts => Exposed(&["shoal/alerts/list"]),
        MarkAlertsRead => Exposed(&["shoal/alerts/list"]),
        ClearAlerts => Exposed(&["shoal/alerts/clear"]),
        WatchAlerts => Planned,
        SendAlert => Exposed(&["shoal/alerts/send"]),
        AlertInChat => Excluded(HOOKS),
        SendCopy => Excluded(DAEMONS),
        WithdrawCopy => Excluded(DAEMONS),
        ReturnCopy => Excluded(DAEMONS),
        WithdrawAlert => Exposed(&["shoal/alerts/withdraw"]),
    }
    Operations(OperationMethod) {
        StartOperation => Planned,
        FollowOperation => Exposed(&[
            "shoal/approvals/approve",
            "shoal/prs/open",
            "shoal/prs/revert",
        ]),
        CancelOperation => Planned,
        StartWorkspace => Planned,
        StartChild => Planned,
        ReportProgress => Excluded(WORKERS),
        StartMove => Planned,
        StartRevert => Exposed(&["shoal/prs/revert"]),
        StepRevert => Excluded(WORKERS),
        StartPullOpening => Exposed(&["shoal/prs/open"]),
        StepPullOpening => Excluded(WORKERS),
        StepApprovedPush => Excluded(WORKERS),
        StepPreparation => Excluded(WORKERS),
        StepMerge => Excluded(WORKERS),
        StepUnmerge => Excluded(WORKERS),
    }
    Thread(ThreadMethod) {
        OpenThread => Exposed(&["shoal/threads/open"]),
        OpenComment => Planned,
        Post => Exposed(&["shoal/threads/post"]),
        AmendPost => Planned,
        ReactToPost => Exposed(&["shoal/threads/react"]),
        PostInChat => Excluded(HOOKS),
        RepliedInChat => Excluded(HOOKS),
        ForwardThread => Exposed(&["shoal/threads/forward"]),
        InviteToThread => Exposed(&["shoal/threads/invite"]),
        HoldThread => Exposed(&["shoal/threads/hold"]),
        ReleaseThread => Exposed(&["shoal/threads/release"]),
        ResolveThread => Exposed(&["shoal/threads/resolve", "shoal/threads/reopen"]),
        ListThreads => Exposed(&["shoal/threads/list", "shoal/threads/inbox"]),
        ShowThread => Exposed(&["shoal/threads/show"]),
        AnsweredOffer => Planned,
        LinkThread => Exposed(&["shoal/threads/link"]),
        UnlinkThread => Exposed(&["shoal/threads/unlink"]),
        SwitchThread => Exposed(&["shoal/threads/switch"]),
        CurrentThread => Exposed(&["shoal/threads/current"]),
        AddEdits => Exposed(&["shoal/threads/add_edits"]),
        RemoveEdits => Exposed(&["shoal/threads/remove_edits"]),
        AwaitPost => Exposed(&["shoal/threads/await_post"]),
    }
    Edit(EditMethod) {
        RecordEdit => Excluded(HOOKS),
        CheckWrites => Excluded(HOOKS),
        ListEdits => Exposed(&["shoal/edits/list"]),
        EditDiffs => Exposed(&["shoal/edits/diffs"]),
        ClaimEdits => Exposed(&["shoal/edits/claim"]),
        ReportEdits => Excluded(HOOKS),
        UnclaimEdits => Exposed(&["shoal/edits/unclaim"]),
    }
    Review(ReviewMethod) {
        RequestReview => Exposed(&["shoal/reviews/request"]),
        PendingReviews => Exposed(&["shoal/reviews/pending"]),
        SubmitReview => Exposed(&["shoal/reviews/submit"]),
        CancelReview => Exposed(&["shoal/reviews/cancel"]),
        PublishReview => Exposed(&["shoal/reviews/publish"]),
        ListReviews => Exposed(&["shoal/reviews/list"]),
        ShowReview => Exposed(&["shoal/reviews/show"]),
        AwaitReview => Exposed(&["shoal/reviews/await"]),
        VouchReview => Exposed(&["shoal/reviews/vouch"]),
    }
    Approval(ApprovalMethod) {
        ListApprovals => Exposed(&["shoal/approvals/list"]),
        ShowApproval => Exposed(&["shoal/approvals/show", "shoal/approvals/withdraw"]),
        DecideApproval => Exposed(&["shoal/approvals/approve", "shoal/approvals/deny"]),
        EscalateApproval => Exposed(&["shoal/approvals/escalate"]),
        WithdrawApproval => Exposed(&["shoal/approvals/withdraw"]),
        RequestPush => Excluded(HOOKS),
        AuthorizeAction => Excluded(SUPERVISION),
        AskToolCall => Excluded(HOOKS),
        AuthorizeReach => Excluded(SUPERVISION),
        PassOnMoved => Excluded(DAEMONS),
    }
    Port(PortMethod) {
        PortAcquire => Exposed(&["shoal/leases/acquire_port"]),
        PortRelease => Exposed(&["shoal/leases/release_port"]),
        PortOverview => Exposed(&["shoal/leases/ports"]),
        PortCatalog => Exposed(&["shoal/leases/port_catalog"]),
    }
    Secret(SecretMethod) {
        SecretAcquire => Exposed(&["shoal/leases/acquire_secret"]),
        SecretRelease => Exposed(&["shoal/leases/release_secret"]),
        SecretCatalog => Exposed(&["shoal/leases/secret_catalog"]),
    }
    Resource(ResourceMethod) {
        ResourceAcquire => Exposed(&["shoal/leases/acquire_resource"]),
        ResourceRelease => Exposed(&["shoal/leases/release_resource"]),
        ResourceOverview => Exposed(&["shoal/leases/resources"]),
        ResourceCatalog => Exposed(&["shoal/leases/resource_catalog"]),
    }
    Simulator(SimulatorMethod) {
        SimCatalog => Exposed(&["shoal/leases/simulator_catalog"]),
        SimOverview => Exposed(&["shoal/leases/simulators"]),
        SimList => Exposed(&["shoal/leases/simulator_devices"]),
        SimAcquire => Exposed(&["shoal/leases/acquire_simulator"]),
        SimRelease => Exposed(&["shoal/leases/release_simulator"]),
        SimHistory => Exposed(&["shoal/leases/simulator_history"]),
    }
    Container(ContainerMethod) {
        ContainerCatalog => Exposed(&["shoal/leases/container_catalog"]),
        ContainerOverview => Exposed(&["shoal/leases/containers"]),
        ContainerAcquire => Exposed(&["shoal/leases/acquire_containers"]),
        ContainerRelease => Exposed(&["shoal/leases/release_containers"]),
        ContainerSetUp => Excluded(WORKERS),
        ContainerAgentStart => Excluded(WORKERS),
    }
    Subscription(SubscriptionMethod) {
        Subscribe => Exposed(&["shoal/subscriptions/subscribe"]),
    }
    Trigger(TriggerMethod) {
        ListTriggers => Exposed(&["shoal/triggers/list"]),
        PauseTrigger => Exposed(&["shoal/triggers/pause", "shoal/triggers/resume"]),
        RunTrigger => Exposed(&["shoal/triggers/run"]),
    }
    Watch(WatchMethod) {
        SaveWatches => Planned,
        EndWatches => Planned,
        ListWatches => Planned,
    }
    Hub(HubMethod) {
        PairHub => Exposed(&["shoal/network/pair"]),
        JoinHub => Exposed(&["shoal/network/join"]),
        LeaveHub => Exposed(&["shoal/network/leave"]),
        HubMembers => Exposed(&["shoal/network/members"]),
        UpdateHub => Planned,
        Revoke => Exposed(&["shoal/network/revoke"]),
        RenameHubMember => Exposed(&["shoal/network/rename"]),
        ServePlacement => Excluded(DAEMONS),
        AnswerPlacement => Excluded(DAEMONS),
    }
    App(AppMethod) {
        ReadAppConfig => Planned,
        ReadAppEntry => Planned,
        ListAppEntries => Planned,
        WriteAppEntry => Planned,
        DeleteAppEntry => Planned,
        WatchAppEntries => Planned,
    }
    Machine(MachineMethod) {
        CleanMachine => Planned,
        SelectMachine => Planned,
        PauseMachine => Exposed(&["shoal/machines/pause"]),
        UnpauseMachine => Exposed(&["shoal/machines/unpause"]),
        CaffeinateMachine => Exposed(&["shoal/machines/caffeinate"]),
        ReadKeepAwake => Exposed(&["shoal/machines/keep_awake_level"]),
        ListSkills => Exposed(&["shoal/skills/list"]),
        ChangeSkill => Exposed(&["shoal/skills/add", "shoal/skills/remove"]),
    }
    Device(DeviceMethod) {
        GatewayClient => Excluded(GATEWAY),
        ApproveClient => Planned,
        SignInDevice => Planned,
        RenewDevice => Planned,
        RenewConnection => Excluded(GATEWAY),
        SignOutDevice => Planned,
        ListDevices => Exposed(&["shoal/network/devices"]),
        RevokeDevices => Exposed(&["shoal/network/revoke_all_devices"]),
    }
}

#[cfg(test)]
mod tests;
