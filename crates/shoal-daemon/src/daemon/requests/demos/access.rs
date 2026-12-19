use anyhow::Result;
use shoal_daemon_base::callers::reach::{Need, Reading};
use shoal_protocol::{demos::DemoUse, protocol::DemoMethod, space_names::SpaceSelector};

use crate::daemon::{
    Manager,
    scope::{Caller, Scoped},
    target_checks::{Checked, TargetCheck},
};

impl Checked for DemoMethod {
    fn target_check(&self) -> Option<TargetCheck> {
        match self {
            Self::RecordDemoPlace { .. }
            | Self::FailDemoStart { .. }
            | Self::StopDemos { .. }
            | Self::OpenDemoStream { .. } => Some(TargetCheck::Space),
            Self::ReadDemoScreen { .. } | Self::SendDemoKeys { .. } => Some(TargetCheck::Workspace),
            Self::StartDemo { .. } => Some(TargetCheck::ReadyWorkspace),
            Self::ListDemos { .. } => None,
        }
    }
}

impl Scoped for DemoMethod {
    async fn scope(&mut self, _: &Manager, caller: &Caller) -> Result<Option<&mut SpaceSelector>> {
        Ok(match self {
            DemoMethod::ListDemos { workspace, .. } => Some(caller.own_by_default(workspace)),
            DemoMethod::ReadDemoScreen { workspace, .. }
            | DemoMethod::SendDemoKeys { workspace, .. }
            | DemoMethod::StartDemo { workspace, .. }
            | DemoMethod::RecordDemoPlace { workspace, .. }
            | DemoMethod::FailDemoStart { workspace, .. }
            | DemoMethod::StopDemos { workspace, .. }
            | DemoMethod::OpenDemoStream { workspace, .. } => Some(workspace),
        })
    }

    fn need(&self) -> Need {
        match self {
            DemoMethod::ListDemos {
                purpose: DemoUse::Watch,
                ..
            }
            | DemoMethod::ReadDemoScreen { .. } => Need::Read(Reading::Only),
            DemoMethod::ListDemos {
                purpose: DemoUse::Operate,
                ..
            }
            | DemoMethod::SendDemoKeys { .. }
            | DemoMethod::StartDemo { .. }
            | DemoMethod::RecordDemoPlace { .. }
            | DemoMethod::FailDemoStart { .. }
            | DemoMethod::StopDemos { .. }
            | DemoMethod::OpenDemoStream { .. } => Need::Control,
        }
    }
}
