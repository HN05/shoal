use shoal_ids::member_ids::MemberId;
use shoal_protocol::placement::snapshot::{Lifetime, Request};

/// Disposable, since nothing keeps a job once it ends, and heavy, as the
/// agent queue never counts a job light.
pub(crate) fn job_request(
    origin: shoal_protocol::repository::OriginKey,
    caller: MemberId,
) -> Request {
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
        holding: Vec::new(),
    }
}
