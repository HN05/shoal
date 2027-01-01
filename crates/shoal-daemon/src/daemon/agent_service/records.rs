use shoal_agents::daemon::{
    ApprovalRecords, DemoRecords, EditRecords, JobRecords, LeaseRecords, LinkRecords, PoolRecords,
    Records, ScopeRecords, SetupRecords, SpaceRecords, ThreadRecords, UsageRecords,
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

    fn pool(&self) -> &dyn PoolRecords {
        self
    }

    fn usage(&self) -> &dyn UsageRecords {
        self
    }
}
