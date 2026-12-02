//! The coordinators, which the base's notifications reach, for the tests
//! that tell none.
use futures_util::future::BoxFuture;
use shoal_daemon_base::{
    alerts::{NewAlert, Sent},
    notifications::{Coordinators, Source},
};

/// Coordinators no test supplies: telling one fails the test, as an
/// absent interface does.
pub(crate) struct NoCoordinators;

impl Coordinators for NoCoordinators {
    fn tell<'a>(&'a self, _: NewAlert, _: bool, _: Source) -> BoxFuture<'a, anyhow::Result<Sent>> {
        panic!("Coordinators::tell is absent: the test supplies no Coordinators")
    }
}
