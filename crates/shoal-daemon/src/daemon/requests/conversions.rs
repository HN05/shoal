//! The daemon's answers to [`ConversionMethod`] requests, who may send them,
//! and what each requires of the space it acts on.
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
        ConversionMethod::ConvertAgent { space, mode, agent } => Body::AgentSwitch(Box::new(
            manager
                .spaces
                .convert_agent(&**manager, &space, mode, agent, caller)
                .await?,
        )),
    }))
}

impl Checked for ConversionMethod {
    fn target_check(&self) -> Option<TargetCheck> {
        match self {
            Self::ConvertAgent { .. } => Some(TargetCheck::Convert(Conversion::Agent)),
        }
    }
}

/// A scoped caller converts the spaces its scope reaches.
impl Scoped for ConversionMethod {
    async fn scope(
        &mut self,
        _manager: &Manager,
        _caller: &Caller,
    ) -> Result<Option<&mut SpaceSelector>> {
        Ok(match self {
            ConversionMethod::ConvertAgent { space, .. } => Some(space),
        })
    }

    fn need(&self) -> Need {
        Need::Control
    }
}
