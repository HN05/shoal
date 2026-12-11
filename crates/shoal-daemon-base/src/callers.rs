//! Who sends the daemon a request: the space, and the tracked execution if
//! any, that its scope token belongs to. A request without a token comes
//! from the root, the caller at space 0, as does a device's, which carries
//! the device.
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

/// The space and optional tracked execution a scope token belongs to.
#[derive(Debug, Clone)]
pub struct Caller {
    pub space_id: SpaceId,
    pub execution: Option<ScopedExecution>,
    /// What approvals let this caller's command take, which the requests
    /// that command sends take without asking again: the actions of a
    /// permission, and the spaces outside its subtree it reads and controls.
    pub granted: Option<Grant>,
    /// What it may change of what its scope reaches.
    pub access: Access,
    /// What another machine vouches for this caller, a process of a space
    /// there, with the request it forwarded: what it reads and controls, and
    /// its permissions, which decide that request and no other.
    pub vouched: Option<Arc<VouchedSpace>>,
    /// The device it is, which acts as the user, as the gateway, or the
    /// machine that forwarded its request, vouches.
    pub device: Option<VouchedDevice>,
}

/// What a caller may change of what its scope reaches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// What its scope and permissions allow.
    Full,
    /// Nothing: it only reads, as the gate's runs do, and is refused every
    /// request that would change anything.
    ReadOnly,
}

#[derive(Debug, Clone)]
pub struct ScopedExecution {
    pub id: ExecutionId,
    pub kind: ExecutionKind,
    /// The agent execution whose process tree registered this one, as a
    /// command an agent runs with `shoal run`.
    pub agent_execution: Option<ExecutionId>,
}

impl Caller {
    /// A process of the space `space_id` that work the daemon carries out
    /// later acts for, such as a queued launch, with that space's scope
    /// and no execution of its own.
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

    /// The device `device`, which acts as the user.
    pub fn device(device: VouchedDevice) -> Self {
        Self {
            device: Some(device),
            ..Self::of_space(SpaceId::root())
        }
    }

    /// A process of the space `vouched` names, which another machine runs
    /// and vouches for.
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

    /// The root, the caller at space 0, which the user's own process, such
    /// as their terminal, acts as by sending its requests without a scope
    /// token. Its scope reaches every space.
    pub fn root() -> &'static Self {
        static ROOT: LazyLock<Caller> = LazyLock::new(|| Caller::of_space(SpaceId::root()));
        &ROOT
    }

    /// Whether it may restore the stopped agents of the space `id`, which
    /// its scope reaches: those of the spaces below its own, as a resume
    /// may, never those of its own.
    pub fn restores_in(&self, id: &SpaceId) -> bool {
        self.space_id != *id
    }

    pub fn execution_id(&self) -> Option<&ExecutionId> {
        self.execution.as_ref().map(|execution| &execution.id)
    }

    pub fn kind(&self) -> Option<ExecutionKind> {
        self.execution.as_ref().map(|execution| execution.kind)
    }

    /// Whether an approval of its command lets it take the actions `key`
    /// governs without asking again.
    pub fn takes_granted(&self, key: PermissionKey) -> bool {
        self.granted.as_ref().is_some_and(|grant| grant.takes(key))
    }

    /// The spaces outside its subtree that approvals of its command let it
    /// take for `question`, with the spaces below each.
    pub fn granted_spaces(&self, question: reach::Question) -> &[SpaceId] {
        (self.granted.as_ref()).map_or(&[], |grant| grant.spaces(question))
    }

    /// The spaces outside its subtree whose subtrees approvals of its
    /// command let it take for `question`: those granted for it, and for a
    /// read those granted for control, which reading follows.
    pub fn granted_roots(&self, question: reach::Question) -> impl Iterator<Item = &SpaceId> {
        let read = match question {
            reach::Question::Read => self.granted_spaces(reach::Question::Read),
            reach::Question::Control => &[],
        };
        read.iter()
            .chain(self.granted_spaces(reach::Question::Control))
    }

    /// Whether `selector` names this caller's own space where another
    /// machine vouches for it, which this machine has none of.
    pub fn names_vouched_own(&self, selector: &SpaceSelector) -> bool {
        self.vouched.is_some() && selector.given_id() == Some(&self.space_id)
    }

    /// The space an optional filter names, which defaults to the caller's
    /// own.
    pub fn own_by_default<'a>(
        &self,
        workspace: &'a mut Option<SpaceSelector>,
    ) -> &'a mut SpaceSelector {
        workspace.get_or_insert_with(|| SpaceSelector::id(&self.space_id))
    }
}
