//! What placement reads of a CI job in the hub's pool, which ranks the
//! machines that may claim it, as
//! `docs/design/runner.md#the-hub-pools-the-jobs` says.
use shoal_ids::member_ids::MemberId;
use shoal_protocol::placement::snapshot::{Lifetime, Request};

/// A CI job of the repository of `origin`, which the machine `caller`
/// reported first: disposable, since nothing keeps it once it ends, and
/// heavy, as the agent queue never counts a job light. It starts no agent
/// tool.
pub(crate) fn job_request(origin: String, caller: MemberId) -> Request {
    Request {
        origin: Some(origin),
        base: None,
        agent: None,
        lifetime: Lifetime::Disposable,
        caller,
        parent: None,
        skipped: Vec::new(),
        origin_elsewhere: false,
        caller_only: Vec::new(),
    }
}
