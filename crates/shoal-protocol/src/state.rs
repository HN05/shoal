use shoal_states::states;

states!(WorkspaceState: Variants {
    Preparing => "preparing",
    Ready => "ready",
    Stopping => "stopping",
    Removing => "removing",
    Reconciling => "reconciling",
    Restoring => "restoring",
    Updating => "updating",
    Failed => "failed",
});

impl WorkspaceState {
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

    pub fn accepts_links(self) -> bool {
        matches!(self, Self::Ready | Self::Preparing | Self::Failed)
    }
}

states!(ExecutionState: Variants {
    Running => "running",
    Stopping => "stopping",
    Finished => "finished",
    StoppingSurvivors => "stopping_survivors",
    Verifying => "verifying",
    Unknown => "unknown",
});

impl ExecutionState {
    pub fn connected(self) -> bool {
        self != Self::Unknown
    }

    pub fn completing(self) -> bool {
        matches!(
            self,
            Self::Finished | Self::StoppingSurvivors | Self::Verifying
        )
    }
}
states!(QueueState {
    Queued => "queued",
    Starting => "starting",
    Failed => "failed",
});
states!(QueueKind {
    Launch => "launch",
    Restore => "restore",
    Job => "job",
    Command => "command",
    SeedBuild => "seed_build",
});

impl QueueKind {
    pub fn starts_session(self) -> bool {
        matches!(self, Self::Launch | Self::Restore)
    }
}
states!(SpaceOperationKind {
    ToWorkspace => "to_workspace",
    ToChat => "to_chat",
    ToAgent => "to_agent",
    ToDirectory => "to_directory",
    Move => "move",
    Preparation => "preparation",
    Unmerge => "unmerge",
    Merge => "merge",
});
states!(RepositoryOperationKind {
    Move => "move",
    Removal => "removal",
});

impl SpaceOperationKind {
    pub fn converts(self) -> bool {
        match self {
            Self::ToWorkspace | Self::ToChat | Self::ToAgent | Self::ToDirectory => true,
            Self::Move | Self::Preparation | Self::Merge | Self::Unmerge => false,
        }
    }
}
states!(BlockerKind {
    Space => "space",
    Launch => "launch",
    Issue => "issue",
    Pr => "pr",
    CiRun => "ci_run",
    Setup => "setup",
});
states!(AgentState: ValueEnum {
    Working => "working",
    Waiting => "waiting",
    Idle => "idle",
});
states!(
    Sleep {
        Turn => "turn",
        Permanent => "permanent",
        Manual => "manual",
    }
);
states!(TurnFailure {
    RateLimited => "rate_limited",
    Overloaded => "overloaded",
    ServerError => "server_error",
    Other => "other",
});

impl TurnFailure {
    pub fn retryable(self) -> bool {
        self != Self::Other
    }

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
