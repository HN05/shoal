//! No space with a coordinator, so every event reaches the user.
use futures_util::future::BoxFuture;
use shoal_daemon_base::alerts::{NewAlert, Sent};
use shoal_daemon_base::notifications::{Coordinators, Source};

/// No space above any other has an agent.
pub(super) struct Uncoordinated;

impl Coordinators for Uncoordinated {
    fn tell<'a>(&'a self, _: NewAlert, _: bool, _: Source) -> BoxFuture<'a, Option<Sent>> {
        Box::pin(async { None })
    }
}
