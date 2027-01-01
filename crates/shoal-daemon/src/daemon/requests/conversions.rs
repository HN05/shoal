use shoal_daemon_base::callers::reach::Need;
use std::sync::Arc;

use anyhow::Result;

use super::super::{
    Manager,
    answer::Answer,
    scope::{Caller, Scoped},
    target_checks::{Checked, Conversion, TargetCheck},
};
use crate::protocol::{Body, ConversionMethod};
use shoal_protocol::space_names::SpaceSelector;

pub(super) async fn handle(
    manager: &Arc<Manager>,
    method: ConversionMethod,
    caller: &Caller,
) -> Result<Answer> {
    Ok(Answer::Body(match method {
        ConversionMethod::Convert { space, mode, agent } => Body::AgentSwitch(Box::new(
            manager
                .spaces
                .convert(&**manager, &space, mode, agent, caller)
                .await?,
        )),
    }))
}

impl Checked for ConversionMethod {
    fn target_check(&self) -> Option<TargetCheck> {
        match self {
            Self::Convert { .. } => Some(TargetCheck::Convert(Conversion::Agent)),
        }
    }
}

impl Scoped for ConversionMethod {
    async fn scope(
        &mut self,
        _manager: &Manager,
        _caller: &Caller,
    ) -> Result<Option<&mut SpaceSelector>> {
        Ok(match self {
            ConversionMethod::Convert { space, .. } => Some(space),
        })
    }

    fn need(&self) -> Need {
        Need::Control
    }
}
