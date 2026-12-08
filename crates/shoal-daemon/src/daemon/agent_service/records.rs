//! What the agents read and write of other subsystems' records in their own
//! transactions, which the daemon implements in one module per subsystem.
use shoal_agents::daemon::{
    ApprovalRecords, DemoRecords, EditRecords, JobRecords, LeaseRecords, LinkRecords, PoolRecords,
    Records, RepositoryRecords, ScopeRecords, SetupRecords, SpaceRecords, ThreadRecords,
};

pub(crate) struct AgentRecords;

impl Records for AgentRecords {
    fn spaces(&self) -> &dyn SpaceRecords {
        self
    }

    fn setups(&self) -> &dyn SetupRecords {
        self
    }

    fn links(&self) -> &dyn LinkRecords {
        self
    }

    fn demos(&self) -> &dyn DemoRecords {
        self
    }

    fn leases(&self) -> &dyn LeaseRecords {
        self
    }

    fn jobs(&self) -> &dyn JobRecords {
        self
    }

    fn edits(&self) -> &dyn EditRecords {
        self
    }

    fn scope(&self) -> &dyn ScopeRecords {
        self
    }

    fn approvals(&self) -> &dyn ApprovalRecords {
        self
    }

    fn threads(&self) -> &dyn ThreadRecords {
        self
    }

    fn repositories(&self) -> &dyn RepositoryRecords {
        self
    }

    fn pool(&self) -> &dyn PoolRecords {
        self
    }
}
