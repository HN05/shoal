use super::{Identity, Lineage, alive, lineage, platform};
use crate::protocol::timing;
use anyhow::Result;
use shoal_ids::execution_ids::ExecutionId;
#[cfg(target_os = "linux")]
pub(super) use visibility::settle;
#[cfg(test)]
pub(super) use visibility::visibility_with;
pub(super) use visibility::{Visibility, visibility};

mod visibility;

pub(super) struct Observed {
    pub(super) lineage: Lineage,
    pub(super) evidence: Evidence,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Marks {
    pub(super) execution: Option<ExecutionId>,
    pub(super) space: Option<String>,
    pub(super) oneshot: Option<String>,
    pub(super) cache_claim: Option<String>,
    pub(super) hook: bool,
}

const SHOAL_PREFIX: &str = "SHOAL_";

#[derive(Clone, Copy)]
pub(super) enum Marker {
    Execution,
    Space,
    OneShot,
    CacheClaim,
}

impl Marks {
    fn read<'a>(environment: impl Iterator<Item = &'a [u8]>) -> Self {
        let shoal: Vec<_> = environment
            .filter(|entry| entry.starts_with(SHOAL_PREFIX.as_bytes()))
            .collect();
        let value = |variable: &str| {
            debug_assert!(variable.starts_with(SHOAL_PREFIX));
            let prefix = format!("{variable}=");
            shoal
                .iter()
                .find_map(|entry| entry.strip_prefix(prefix.as_bytes()))
                .and_then(|value| std::str::from_utf8(value).ok())
                .map(str::to_owned)
        };
        Self {
            execution: value(crate::env::EXECUTION_ID).map(ExecutionId::from),
            space: value(crate::env::SPACE),
            oneshot: value(crate::env::ONESHOT_RUN),
            cache_claim: value(crate::env::CACHE_CLAIM),
            hook: value(crate::env::HOOK).is_some(),
        }
    }

    pub(super) fn get(&self, marker: Marker) -> Option<&str> {
        match marker {
            Marker::Execution => self.execution.as_ref().map(ExecutionId::as_str),
            Marker::Space => self.space.as_deref(),
            Marker::OneShot => self.oneshot.as_deref(),
            Marker::CacheClaim => self.cache_claim.as_deref(),
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        let Self {
            execution,
            space,
            oneshot,
            cache_claim,
            hook: _,
        } = self;
        execution.is_none() && space.is_none() && oneshot.is_none() && cache_claim.is_none()
    }
}

pub(super) enum Evidence {
    Marked(Marks),
    Unmarked,
    Unreadable,
    /// Settled empty, which a platform binary's hidden environment also reads as.
    Hidden,
    /// A setuid program this user started, whose environment came from the
    /// parent that started it. It runs as another user, so it is never
    /// reported or stopped itself.
    Elevated,
}

impl Evidence {
    pub(super) fn read<'a>(environment: impl Iterator<Item = &'a [u8]>) -> Self {
        let marks = Marks::read(environment);
        if marks.is_empty() {
            Self::Unmarked
        } else {
            Self::Marked(marks)
        }
    }
}

/// Whether `identity` was started with `variable` set. An environment that
/// cannot be read counts as without it.
pub(crate) fn started_with(identity: &Identity, variable: &str) -> bool {
    let prefix = format!("{variable}=");
    let deadline = std::time::Instant::now() + timing::PROCESS_SETTLE_TIMEOUT;
    matches!(
        visibility(identity, deadline),
        Ok(Visibility::Environment(environment))
            if environment.iter().any(|entry| entry.starts_with(prefix.as_bytes()))
    )
}

pub(super) fn observe(pid: u32, deadline: std::time::Instant) -> Result<Option<Observed>> {
    observe_with(pid, deadline, platform::hides_environment)
}

pub(super) fn observe_with(
    pid: u32,
    deadline: std::time::Instant,
    hides: impl FnOnce(u32) -> bool,
) -> Result<Option<Observed>> {
    let Some(lineage) = lineage(pid)? else {
        return Ok(None);
    };
    let evidence = match visibility(&lineage.identity, deadline)? {
        Visibility::Empty if hides(pid) => {
            // A process that exited fails the check as if it hid its
            // environment.
            if !alive(&lineage.identity)? {
                return Ok(None);
            }
            Evidence::Hidden
        }
        Visibility::Environment(environment) => {
            Evidence::read(environment.iter().map(Vec::as_slice))
        }
        Visibility::Empty => Evidence::Unmarked,
        Visibility::Unreadable => Evidence::Unreadable,
        Visibility::Gone => return Ok(None),
    };
    Ok(Some(Observed { lineage, evidence }))
}

#[cfg(target_os = "macos")]
pub(super) fn observe_elevated(pid: u32) -> Result<Option<Observed>> {
    Ok(platform::elevated_lineage(pid)?.map(|lineage| Observed {
        lineage,
        evidence: Evidence::Elevated,
    }))
}

/// Whether the process's own environment, read rather than hidden, lacks
/// the execution's marker: a process started without it, such as a demo,
/// no longer belongs to the execution, nor do its descendants.
pub(super) fn left_execution(
    identity: &Identity,
    execution: &ExecutionId,
    deadline: std::time::Instant,
) -> Result<bool> {
    Ok(observe(identity.pid, deadline)?.is_some_and(|observed| {
        observed.lineage.identity == *identity
            && match &observed.evidence {
                Evidence::Unmarked => true,
                Evidence::Marked(marks) => marks.get(Marker::Execution) != Some(execution.as_str()),
                _ => false,
            }
    }))
}
