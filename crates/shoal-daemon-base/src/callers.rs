pub mod reach;
mod requester;

pub use requester::Requester;

use crate::config::permissions::PermissionKey;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::approvals::Grant;
use shoal_protocol::devices::VouchedDevice;
use shoal_protocol::executions::ExecutionKind;
use shoal_protocol::hub::routing::VouchedSpace;
use shoal_protocol::space_names::SpaceSelector;
use std::sync::{Arc, LazyLock};

#[derive(Debug, Clone)]
pub struct Caller {
    pub space_id: SpaceId,
    pub execution: Option<ScopedExecution>,
    pub granted: Option<Grant>,
    pub access: Access,
    pub vouched: Option<Arc<VouchedSpace>>,
    pub device: Option<VouchedDevice>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    Full,
    ReadOnly,
}

#[derive(Debug, Clone)]
pub struct ScopedExecution {
    pub id: ExecutionId,
    pub kind: ExecutionKind,
    pub agent_execution: Option<ExecutionId>,
}

impl Caller {
    pub fn of_space(space_id: SpaceId) -> Self {
        Self {
            space_id,
            execution: None,
            granted: None,
            access: Access::Full,
            vouched: None,
            device: None,
        }
    }

    pub fn device(device: VouchedDevice) -> Self {
        Self {
            device: Some(device),
            ..Self::of_space(SpaceId::root())
        }
    }

    pub fn vouched_for(vouched: VouchedSpace) -> Self {
        Self {
            space_id: vouched.space.clone(),
            execution: None,
            granted: vouched.granted.as_deref().cloned(),
            access: match vouched.read_only {
                true => Access::ReadOnly,
                false => Access::Full,
            },
            vouched: Some(Arc::new(vouched)),
            device: None,
        }
    }

    pub fn root() -> &'static Self {
        static ROOT: LazyLock<Caller> = LazyLock::new(|| Caller::of_space(SpaceId::root()));
        &ROOT
    }

    pub fn restores_in(&self, id: &SpaceId) -> bool {
        self.space_id != *id
    }

    pub fn execution_id(&self) -> Option<&ExecutionId> {
        self.execution.as_ref().map(|execution| &execution.id)
    }

    pub fn kind(&self) -> Option<ExecutionKind> {
        self.execution.as_ref().map(|execution| execution.kind)
    }

    pub fn takes_granted(&self, key: PermissionKey) -> bool {
        self.granted.as_ref().is_some_and(|grant| grant.takes(key))
    }

    pub fn granted_spaces(&self, question: reach::Question) -> &[SpaceId] {
        (self.granted.as_ref()).map_or(&[], |grant| grant.spaces(question))
    }

    pub fn granted_roots(&self, question: reach::Question) -> impl Iterator<Item = &SpaceId> {
        let read = match question {
            reach::Question::Read => self.granted_spaces(reach::Question::Read),
            reach::Question::Control => &[],
        };
        read.iter()
            .chain(self.granted_spaces(reach::Question::Control))
    }

    pub fn names_vouched_own(&self, selector: &SpaceSelector) -> bool {
        self.vouched.is_some() && selector.given_id() == Some(&self.space_id)
    }

    pub fn own_by_default<'a>(
        &self,
        workspace: &'a mut Option<SpaceSelector>,
    ) -> &'a mut SpaceSelector {
        workspace.get_or_insert_with(|| SpaceSelector::id(&self.space_id))
    }
}
