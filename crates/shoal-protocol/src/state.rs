//! Shoal enums whose persisted and wire spellings remain stable.
use shoal_states::states;

states!(WorkspaceState: Variants {
    Preparing => "preparing",
    Ready => "ready",
    Stopping => "stopping",
    Removing => "removing",
    Reconciling => "reconciling",
    /// Returning to a checkpoint.
    Restoring => "restoring",
    /// Fast-forwarding to its branch's pushed head.
    Updating => "updating",
    Failed => "failed",
});

impl WorkspaceState {
    /// Lifecycle operations interrupted when the daemon stops.
    pub fn transient() -> impl Iterator<Item = Self> {
        Self::ALL.iter().copied().filter(|state| match state {
            Self::Preparing
            | Self::Stopping
            | Self::Removing
            | Self::Reconciling
            | Self::Restoring
            | Self::Updating => true,
            Self::Ready | Self::Failed => false,
        })
    }

    /// A lifecycle operation that returns the workspace to ready or failed
    /// once it ends, which a command's start waits out. Removal never
    /// returns it, and setup, which may wait for other work first, takes as
    /// long as the repository's own command.
    pub fn passes(self) -> bool {
        matches!(
            self,
            Self::Stopping | Self::Reconciling | Self::Restoring | Self::Updating
        )
    }

    /// A workspace being stopped, removed, reconciled, restored or updated
    /// takes no link changes.
    pub fn accepts_links(self) -> bool {
        matches!(self, Self::Ready | Self::Preparing | Self::Failed)
    }
}

states!(ExecutionState: Variants {
    /// Its wrapper reports for it, and its command runs or waits to.
    Running => "running",
    /// The daemon asked its wrapper to stop, for the request recorded
    /// beside it.
    Stopping => "stopping",
    /// Its wrapper reported its exit, which the daemon has not begun to
    /// record.
    Finished => "finished",
    /// Stopping the processes its exited command left behind.
    StoppingSurvivors => "stopping_survivors",
    /// Scanning for processes it left behind, before its end is recorded.
    Verifying => "verifying",
    /// No wrapper reports for it, and the daemon cannot tell whether it
    /// runs.
    Unknown => "unknown",
});

impl ExecutionState {
    /// Whether a wrapper reports for the execution: every phase but
    /// unknown.
    pub fn connected(self) -> bool {
        self != Self::Unknown
    }

    /// Whether its wrapper reported its exit, which the daemon records.
    pub fn completing(self) -> bool {
        matches!(
            self,
            Self::Finished | Self::StoppingSurvivors | Self::Verifying
        )
    }
}
states!(QueueState {
    /// Waiting for a heavy slot.
    Queued => "queued",
    /// Admitted to a slot; its agent has not registered yet.
    Starting => "starting",
    /// A launch whose start failed, kept on its space until `shoal
    /// restore` queues it again, a new launch there replaces it or the
    /// space goes; nothing admits it.
    Failed => "failed",
});
states!(QueueKind {
    /// A new agent that `shoal start` plans.
    Launch => "launch",
    /// A protection-stopped agent's automatic restore in its own workspace.
    Restore => "restore",
    /// A CI job waiting in the forge's queue for this machine's runner.
    Job => "job",
    /// A `shoal run` command waiting for memory; the queue keeps it in
    /// memory alone.
    Command => "command",
    /// A repository's seed build waiting for memory; the queue keeps it in
    /// memory alone.
    SeedBuild => "seed_build",
});

impl QueueKind {
    /// Whether starting the entry starts an agent's session, which a user
    /// can attach.
    pub fn starts_session(self) -> bool {
        matches!(self, Self::Launch | Self::Restore)
    }
}
states!(SpaceOperationKind {
    /// A chat becomes a workspace.
    ToWorkspace => "to_workspace",
    /// A workspace becomes a chat.
    ToChat => "to_chat",
    /// Another agent tool takes the space's work over.
    ToAgent => "to_agent",
    /// The space moves to another machine or a file.
    Move => "move",
});
states!(RepositoryOperationKind {
    /// The repository's directory moves into another root.
    Move => "move",
    /// The repository is removed, with its spaces and files.
    Removal => "removal",
});

impl SpaceOperationKind {
    /// Whether it converts the space, into another kind of space or to
    /// another agent tool.
    pub fn converts(self) -> bool {
        match self {
            Self::ToWorkspace | Self::ToChat | Self::ToAgent => true,
            Self::Move => false,
        }
    }
}
states!(BlockerKind {
    /// A space, by ID.
    Space => "space",
    /// A queued launch, by entry ID, until it opens its workspace.
    Launch => "launch",
    /// An issue, by URL.
    Issue => "issue",
    /// A PR, by URL.
    Pr => "pr",
    /// A CI run, by URL.
    CiRun => "ci_run",
    /// The setup of the workspace a launch opens, by ID, after it failed,
    /// until a preparation there gets past its post-setup hook.
    Setup => "setup",
    /// A machine of the hub, by the ID of the space a pooled start runs in,
    /// until a machine claims the start.
    Placement => "placement",
});
states!(AgentState: ValueEnum {
    /// The agent is working on a turn.
    Working => "working",
    /// The agent stopped mid-turn for the user, such as a permission prompt.
    Waiting => "waiting",
    /// The agent finished its turn.
    Idle => "idle",
});
states!(
    /// How long a space's agent sleeps: while it does, Shoal does not wake
    /// it for having stayed idle, though updates and messages still do.
    Sleep {
        /// Until its next turn starts.
        Turn => "turn",
        /// Until `shoal sleep --undo`.
        Permanent => "permanent",
    }
);
states!(TurnFailure {
    /// The API refused the request for a rate or usage limit.
    RateLimited => "rate_limited",
    /// The API was overloaded.
    Overloaded => "overloaded",
    /// The API failed on its side.
    ServerError => "server_error",
    /// Any other error, such as authentication or an invalid request.
    Other => "other",
});

impl TurnFailure {
    /// Whether the same turn may succeed once the API recovers.
    pub fn retryable(self) -> bool {
        self != Self::Other
    }

    /// The failure as the user reads it.
    pub fn describe(self) -> &'static str {
        match self {
            Self::RateLimited => "rate limited",
            Self::Overloaded => "API overloaded",
            Self::ServerError => "API server error",
            Self::Other => "API error",
        }
    }
}

#[cfg(all(test, feature = "rusqlite"))]
mod tests;
